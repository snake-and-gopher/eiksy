//! Linux initiator backed by the system GSS-API implementation (MIT Kerberos or Heimdal).
//!
//! The provider deliberately passes no explicit credential handle to
//! `gss_init_sec_context`: the GSS implementation resolves the current
//! process credentials using its configured default credential cache. The
//! cache is never opened, parsed, copied, or persisted by this crate.

use std::sync::{Arc, Mutex};

use libgssapi::{
    context::{ClientCtx, CtxFlags, SecurityContext},
    name::Name,
    oid::{GSS_MECH_KRB5, GSS_NT_HOSTBASED_SERVICE},
};
use russh::GssapiStep;

use crate::{GssapiProviderError, PlatformGssapiProvider};

// RFC 4462 carries mechanism OIDs as complete DER-encoded ASN.1 OBJECT
// IDENTIFIER values. libgssapi's GSS_MECH_KRB5 constant contains only the
// OID value octets, without the DER tag and length.
const KERBEROS_V5_DER_OID: &[u8] = &[
    0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02,
];

/// Linux GSSAPI provider for the Kerberos V5 mechanism.
///
/// `host` must be the canonical SSH server hostname used to construct the
/// `host@hostname` service principal. The caller should use the same
/// canonical hostname for SSH host-key verification.
pub struct LinuxGssapiProvider {
    context: Arc<Mutex<ClientCtx>>,
}

impl LinuxGssapiProvider {
    /// Create a provider using the current process's default GSS credentials.
    ///
    /// This only imports the target service name. Credential acquisition is
    /// deferred until the first exchange step and is performed by the system
    /// GSS-API implementation.
    pub fn new(host: &str) -> Result<Self, GssapiProviderError> {
        if host.trim().is_empty() || host.contains('@') {
            return Err(GssapiProviderError::Provider(
                "invalid SSH service hostname".to_owned(),
            ));
        }

        let service_name = format!("host@{host}");
        let target =
            Name::new(service_name.as_bytes(), Some(GSS_NT_HOSTBASED_SERVICE)).map_err(|_| {
                GssapiProviderError::Provider("could not import SSH service name".to_owned())
            })?;

        let context = ClientCtx::new(
            None,
            target,
            CtxFlags::GSS_C_MUTUAL_FLAG
                | CtxFlags::GSS_C_INTEG_FLAG
                | CtxFlags::GSS_C_REPLAY_FLAG
                | CtxFlags::GSS_C_SEQUENCE_FLAG,
            Some(GSS_MECH_KRB5),
        );

        Ok(Self {
            context: Arc::new(Mutex::new(context)),
        })
    }

    /// Return the only mechanism this provider can negotiate: Kerberos V5.
    /// The value is DER-encoded as required by RFC 4462 and russh.
    pub fn offered_mechanisms() -> Vec<Vec<u8>> {
        vec![KERBEROS_V5_DER_OID.to_vec()]
    }
}

impl PlatformGssapiProvider for LinuxGssapiProvider {
    fn step(
        &mut self,
        selected_mechanism: Option<Vec<u8>>,
        input_token: Option<Vec<u8>>,
        mic_data: Vec<u8>,
    ) -> impl std::future::Future<Output = Result<GssapiStep, GssapiProviderError>> + Send {
        let context = Arc::clone(&self.context);

        async move {
            if let Some(selected) = selected_mechanism {
                if selected.as_slice() != KERBEROS_V5_DER_OID {
                    return Err(GssapiProviderError::UnsupportedMechanism);
                }
            }

            tokio::task::spawn_blocking(move || {
                let mut context = context.lock().map_err(|_| {
                    GssapiProviderError::Provider("GSSAPI context lock was poisoned".to_owned())
                })?;

                let output_token = context
                    .step(input_token.as_deref(), None)
                    .map_err(|_| {
                        GssapiProviderError::Provider("GSSAPI context step failed".to_owned())
                    })?
                    .map(|token| token.to_vec());

                if context.is_complete() {
                    let mic = if mic_data.is_empty() {
                        None
                    } else {
                        Some(
                            context
                                .get_mic(&mic_data)
                                .map_err(|_| {
                                    GssapiProviderError::Provider(
                                        "GSSAPI MIC generation failed".to_owned(),
                                    )
                                })?
                                .to_vec(),
                        )
                    };

                    Ok(GssapiStep::Complete {
                        token: output_token,
                        mic,
                    })
                } else {
                    Ok(GssapiStep::Continue {
                        token: output_token.unwrap_or_default(),
                    })
                }
            })
            .await
            .map_err(|_| GssapiProviderError::Provider("GSSAPI worker task failed".to_owned()))?
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertises_der_encoded_kerberos_v5_oid() {
        assert_eq!(
            LinuxGssapiProvider::offered_mechanisms(),
            vec![vec![
                0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02
            ]]
        );
    }

    #[test]
    fn rejects_invalid_service_hostnames() {
        assert!(LinuxGssapiProvider::new("").is_err());
        assert!(LinuxGssapiProvider::new("host@realm").is_err());
    }

    #[test]
    fn creates_provider_without_opening_a_credential_cache() {
        // Name import and context allocation do not acquire credentials.
        assert!(LinuxGssapiProvider::new("server.example.test").is_ok());
    }
}
