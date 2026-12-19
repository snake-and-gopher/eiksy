//! Platform-neutral adapter contract for RFC 4462 GSSAPI authentication.
//!
//! Concrete Unix GSS-API and Windows SSPI providers implement
//! `PlatformGssapiProvider`. The adapter owns the offered mechanism list and
//! rejects a server-selected mechanism that was not offered before invoking a
//! platform API.

use std::future::Future;

use russh::{GssapiStep, SendError};

/// Errors exposed by the isolated GSSAPI adapter.
///
/// Provider errors must be sanitized: they must not contain credentials,
/// ticket material, or raw security-context buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GssapiProviderError {
    NoMechanismsOffered,
    UnsupportedMechanism,
    Provider(String),
    Transport(String),
}

impl std::fmt::Display for GssapiProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoMechanismsOffered => write!(f, "no GSSAPI mechanisms were offered"),
            Self::UnsupportedMechanism => {
                write!(f, "server selected a GSSAPI mechanism that was not offered")
            }
            Self::Provider(_) => write!(f, "platform GSSAPI provider failed"),
            Self::Transport(_) => write!(f, "SSH transport rejected the GSSAPI exchange"),
        }
    }
}

impl std::error::Error for GssapiProviderError {}

impl From<SendError> for GssapiProviderError {
    fn from(error: SendError) -> Self {
        Self::Transport(format!("{error:?}"))
    }
}

/// One platform security-context implementation.
///
/// Implementations must use the current logon identity/credential cache,
/// request integrity protection, and leave delegation disabled unless a
/// separately reviewed policy explicitly enables it.
pub trait PlatformGssapiProvider: Send {
    fn step(
        &mut self,
        input_token: Option<Vec<u8>>,
        selected_mechanism: Option<Vec<u8>>,
        input_token: Option<Vec<u8>>,
        mic_data: Vec<u8>,
    ) -> impl Future<Output = Result<GssapiStep, GssapiProviderError>> + Send;
}

/// Validates mechanism negotiation before handing tokens to a platform API.
pub struct RusshGssapiAuthenticator<P> {
    provider: P,
    offered_mechanisms: Vec<Vec<u8>>,
}

impl<P> RusshGssapiAuthenticator<P> {
    pub fn new(provider: P, offered_mechanisms: Vec<Vec<u8>>) -> Result<Self, GssapiProviderError> {
        if offered_mechanisms.is_empty()
            || offered_mechanisms
                .iter()
                .any(|mechanism| mechanism.is_empty())
        {
            return Err(GssapiProviderError::NoMechanismsOffered);
        }

        Ok(Self {
            provider,
            offered_mechanisms,
        })
    }

    pub fn into_provider(self) -> P {
        self.provider
    }
}

impl<P: PlatformGssapiProvider> russh::GssapiAuthenticator for RusshGssapiAuthenticator<P> {
    type Error = GssapiProviderError;

    fn gssapi_step(
        &mut self,
        selected_mechanism: Option<Vec<u8>>,
        input_token: Option<Vec<u8>>,
        mic_data: Vec<u8>,
    ) -> impl Future<Output = Result<GssapiStep, Self::Error>> + Send {
        async move {
            if let Some(selected) = selected_mechanism {
                if !self
                    .offered_mechanisms
                    .iter()
                    .any(|offered| offered == &selected)
                {
                    return Err(GssapiProviderError::UnsupportedMechanism);
                }
            }

            self.provider
                .step(selected_mechanism, input_token, mic_data)
                .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::GssapiAuthenticator;

    struct FakeProvider {
        calls: usize,
    }

    impl PlatformGssapiProvider for FakeProvider {
        async fn step(
            &mut self,
            _selected_mechanism: Option<Vec<u8>>,
            _input_token: Option<Vec<u8>>,
            _mic_data: Vec<u8>,
        ) -> Result<GssapiStep, GssapiProviderError> {
            self.calls += 1;
            Ok(GssapiStep::Continue { token: vec![0x01] })
        }
    }

    #[tokio::test]
    async fn rejects_unoffered_server_mechanism_before_provider_call() {
        let provider = FakeProvider { calls: 0 };
        let mut authenticator =
            RusshGssapiAuthenticator::new(provider, vec![vec![0x2a, 0x03]]).unwrap();

        let result = authenticator
            .gssapi_step(Some(vec![0x2a, 0x04]), None, Vec::new())
            .await;

        assert_eq!(result, Err(GssapiProviderError::UnsupportedMechanism));
        assert_eq!(authenticator.provider.calls, 0);
    }

    #[tokio::test]
    async fn forwards_negotiated_exchange_to_provider() {
        let provider = FakeProvider { calls: 0 };
        let mut authenticator =
            RusshGssapiAuthenticator::new(provider, vec![vec![0x2a, 0x03]]).unwrap();

        let result = authenticator
            .gssapi_step(Some(vec![0x2a, 0x03]), None, vec![0x55])
            .await
            .unwrap();

        assert_eq!(result, GssapiStep::Continue { token: vec![0x01] });
        assert_eq!(authenticator.provider.calls, 1);
    }

    #[test]
    fn refuses_empty_mechanism_advertisement() {
        assert!(matches!(
            RusshGssapiAuthenticator::new(FakeProvider { calls: 0 }, Vec::new()),
            Err(GssapiProviderError::NoMechanismsOffered)
        ));
        assert!(matches!(
            RusshGssapiAuthenticator::new(FakeProvider { calls: 0 }, vec![Vec::new()]),
            Err(GssapiProviderError::NoMechanismsOffered)
        ));
    }
}
