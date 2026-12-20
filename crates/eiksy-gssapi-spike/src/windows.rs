//! Kerberos initiator using the current Windows logon session through SSPI.
//! The Kerberos package is selected explicitly; Negotiate/NTLM are not used.

use std::{
    ptr,
    sync::{Arc, Mutex},
};

use russh::GssapiStep;
use windows_sys::Win32::{
    Foundation::{SEC_E_OK, SEC_I_CONTINUE_NEEDED},
    Security::{
        Authentication::Identity::{
            AcquireCredentialsHandleW, DeleteSecurityContext, FreeCredentialsHandle,
            InitializeSecurityContextW, MakeSignature, QueryContextAttributesW, SecBuffer,
            SecBufferDesc, SecPkgContext_Sizes, ISC_REQ_INTEGRITY, ISC_REQ_MUTUAL_AUTH,
            ISC_REQ_REPLAY_DETECT, ISC_REQ_SEQUENCE_DETECT, ISC_RET_DELEGATE,
            ISC_RET_FORWARD_CREDENTIALS, ISC_RET_INTEGRITY, ISC_RET_MUTUAL_AUTH, SECBUFFER_DATA,
            SECBUFFER_TOKEN, SECBUFFER_VERSION, SECPKG_ATTR_SIZES, SECPKG_CRED_OUTBOUND,
            SECURITY_NATIVE_DREP,
        },
        Credentials::SecHandle,
    },
};

use crate::{GssapiProviderError, PlatformGssapiProvider};

const KERBEROS_V5_DER_OID: &[u8] = &[
    0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02,
];
const MAX_TOKEN_SIZE: usize = 1024 * 1024;

fn failed() -> GssapiProviderError {
    GssapiProviderError::Provider("Windows Kerberos context failed".into())
}

fn service_name(host: &str) -> Result<Vec<u16>, GssapiProviderError> {
    if host.is_empty()
        || host
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '\0' | '@' | '/' | '\\'))
    {
        return Err(failed());
    }
    Ok(format!("host/{host}")
        .encode_utf16()
        .chain(Some(0))
        .collect())
}

fn invalid_handle() -> SecHandle {
    SecHandle {
        dwLower: usize::MAX,
        dwUpper: usize::MAX,
    }
}

fn valid_handle(handle: &SecHandle) -> bool {
    handle.dwLower != usize::MAX && handle.dwUpper != usize::MAX
}

struct Context {
    target: Vec<u16>,
    credentials: SecHandle,
    context: SecHandle,
    complete: bool,
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: Handles are owned exclusively by this object and freed once.
        unsafe {
            if valid_handle(&self.context) {
                DeleteSecurityContext(&self.context);
            }
            if valid_handle(&self.credentials) {
                FreeCredentialsHandle(&self.credentials);
            }
        }
    }
}

fn buffer(bytes: &mut [u8], kind: u32) -> SecBuffer {
    SecBuffer {
        cbBuffer: bytes.len() as u32,
        BufferType: kind,
        pvBuffer: bytes.as_mut_ptr().cast(),
    }
}

fn descriptor(buffers: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc {
        ulVersion: SECBUFFER_VERSION,
        cBuffers: buffers.len() as u32,
        pBuffers: buffers.as_mut_ptr(),
    }
}

impl Context {
    fn acquire(&mut self) -> Result<(), GssapiProviderError> {
        let package: Vec<u16> = "Kerberos".encode_utf16().chain(Some(0)).collect();
        let mut expiry = 0;
        // SAFETY: Null principal, auth data and logon ID request the current
        // logon identity. All output pointers refer to initialized storage.
        let status = unsafe {
            AcquireCredentialsHandleW(
                ptr::null(),
                package.as_ptr(),
                SECPKG_CRED_OUTBOUND,
                ptr::null(),
                ptr::null(),
                None,
                ptr::null(),
                &mut self.credentials,
                &mut expiry,
            )
        };
        if status != SEC_E_OK || !valid_handle(&self.credentials) {
            return Err(failed());
        }
        Ok(())
    }

    fn exchange(
        &mut self,
        input: Option<Vec<u8>>,
        mut mic_data: Vec<u8>,
    ) -> Result<GssapiStep, GssapiProviderError> {
        if self.complete || input.as_ref().is_some_and(|v| v.len() > MAX_TOKEN_SIZE) {
            return Err(failed());
        }
        if !valid_handle(&self.credentials) {
            self.acquire()?;
        }

        let mut input = input;
        let mut input_buffer = input.as_mut().map(|bytes| [buffer(bytes, SECBUFFER_TOKEN)]);
        let input_desc = input_buffer.as_mut().map(|buffers| descriptor(buffers));
        let mut output = vec![0; MAX_TOKEN_SIZE];
        let mut output_buffers = [buffer(&mut output, SECBUFFER_TOKEN)];
        let mut output_desc = descriptor(&mut output_buffers);
        let mut attributes = 0;
        let mut expiry = 0;
        let context = ptr::addr_of_mut!(self.context);
        let previous_context = if valid_handle(&self.context) {
            context.cast_const()
        } else {
            ptr::null()
        };
        // SAFETY: Every descriptor references a live caller-owned buffer.
        // The same owned security handle is updated on subsequent steps.
        // No ALLOCATE_MEMORY, DELEGATE or FORWARD_CREDENTIALS flags are set.
        let status = unsafe {
            InitializeSecurityContextW(
                &self.credentials,
                previous_context,
                self.target.as_ptr(),
                ISC_REQ_MUTUAL_AUTH
                    | ISC_REQ_INTEGRITY
                    | ISC_REQ_REPLAY_DETECT
                    | ISC_REQ_SEQUENCE_DETECT,
                0,
                SECURITY_NATIVE_DREP,
                input_desc.as_ref().map_or(ptr::null(), ptr::from_ref),
                0,
                context,
                &mut output_desc,
                &mut attributes,
                &mut expiry,
            )
        };
        if !valid_handle(&self.context)
            || attributes & (ISC_RET_DELEGATE | ISC_RET_FORWARD_CREDENTIALS) != 0
            || output_buffers[0].cbBuffer as usize > output.len()
            || (output_buffers[0].cbBuffer != 0
                && output_buffers[0].pvBuffer != output.as_mut_ptr().cast())
        {
            return Err(failed());
        }
        output.truncate(output_buffers[0].cbBuffer as usize);

        match status {
            SEC_I_CONTINUE_NEEDED => Ok(GssapiStep::Continue { token: output }),
            SEC_E_OK => {
                let required = ISC_RET_MUTUAL_AUTH | ISC_RET_INTEGRITY;
                if attributes & required != required {
                    return Err(failed());
                }
                self.complete = true;
                let mic = if mic_data.is_empty() {
                    None
                } else {
                    Some(self.sign(&mut mic_data)?)
                };
                Ok(GssapiStep::Complete {
                    token: (!output.is_empty()).then_some(output),
                    mic,
                })
            }
            _ => Err(failed()),
        }
    }

    fn sign(&mut self, data: &mut [u8]) -> Result<Vec<u8>, GssapiProviderError> {
        if data.len() > MAX_TOKEN_SIZE {
            return Err(failed());
        }
        let mut sizes = SecPkgContext_Sizes {
            cbMaxToken: 0,
            cbMaxSignature: 0,
            cbBlockSize: 0,
            cbSecurityTrailer: 0,
        };
        // SAFETY: The completed context is valid and sizes is writable.
        let status = unsafe {
            QueryContextAttributesW(
                &self.context,
                SECPKG_ATTR_SIZES,
                ptr::from_mut(&mut sizes).cast(),
            )
        };
        if status != SEC_E_OK
            || sizes.cbMaxSignature == 0
            || sizes.cbMaxSignature as usize > MAX_TOKEN_SIZE
        {
            return Err(failed());
        }
        let mut signature = vec![0; sizes.cbMaxSignature as usize];
        let mut buffers = [
            buffer(data, SECBUFFER_DATA),
            buffer(&mut signature, SECBUFFER_TOKEN),
        ];
        let desc = descriptor(&mut buffers);
        // SAFETY: The data and signature buffers remain live for this native
        // call; the first (and only) MIC uses the initial message sequence.
        let status = unsafe { MakeSignature(&self.context, 0, &desc, 0) };
        if status != SEC_E_OK
            || buffers[1].cbBuffer == 0
            || buffers[1].cbBuffer as usize > signature.len()
            || buffers[1].pvBuffer != signature.as_mut_ptr().cast()
        {
            return Err(failed());
        }
        signature.truncate(buffers[1].cbBuffer as usize);
        Ok(signature)
    }
}

pub struct WindowsGssapiProvider {
    context: Arc<Mutex<Context>>,
}

impl WindowsGssapiProvider {
    pub fn new(host: &str) -> Result<Self, GssapiProviderError> {
        Ok(Self {
            context: Arc::new(Mutex::new(Context {
                target: service_name(host)?,
                credentials: invalid_handle(),
                context: invalid_handle(),
                complete: false,
            })),
        })
    }

    pub fn offered_mechanisms() -> Vec<Vec<u8>> {
        vec![KERBEROS_V5_DER_OID.to_vec()]
    }
}

impl PlatformGssapiProvider for WindowsGssapiProvider {
    async fn step(
        &mut self,
        selected_mechanism: Option<Vec<u8>>,
        input_token: Option<Vec<u8>>,
        mic_data: Vec<u8>,
    ) -> Result<GssapiStep, GssapiProviderError> {
        if selected_mechanism
            .as_deref()
            .is_some_and(|oid| oid != KERBEROS_V5_DER_OID)
        {
            return Err(GssapiProviderError::UnsupportedMechanism);
        }
        let context = Arc::clone(&self.context);
        tokio::task::spawn_blocking(move || {
            context
                .lock()
                .map_err(|_| failed())?
                .exchange(input_token, mic_data)
        })
        .await
        .map_err(|_| failed())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_uses_host_service_principal_without_resolving_dns() {
        let target = service_name("server.example.test").unwrap();
        assert_eq!(target.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&target[..target.len() - 1]).unwrap(),
            "host/server.example.test"
        );
        for invalid in ["", "name@realm", "bad/server", "bad\0server"] {
            assert!(service_name(invalid).is_err());
        }
    }

    #[test]
    fn provider_constructs_without_requesting_credentials() {
        let provider = WindowsGssapiProvider::new("server.example.test").unwrap();
        let context = provider.context.lock().unwrap();
        assert!(!valid_handle(&context.credentials));
        assert!(!valid_handle(&context.context));
        assert_eq!(
            WindowsGssapiProvider::offered_mechanisms(),
            vec![KERBEROS_V5_DER_OID.to_vec()]
        );
    }
}
