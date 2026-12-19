//! Compile-time probe for the GSSAPI extension point exposed by russh.
//!
//! This crate deliberately does not implement a platform authenticator and is
//! not used by the production SSH transport. Its purpose is to pin the API
//! contract in CI while the Unix Kerberos and Windows SSPI providers are
//! evaluated independently.

/// A platform authenticator must implement russh's GSSAPI state-machine hook.
///
/// Keeping this bound in a standalone crate prevents experimental SSH
/// dependencies from leaking into the production core before the transport
/// migration is approved.
pub fn require_gssapi_authenticator<T: russh::GssapiAuthenticator>() {}

pub mod provider;

#[cfg(target_os = "linux")]
pub mod linux;

pub use provider::{GssapiProviderError, PlatformGssapiProvider, RusshGssapiAuthenticator};

#[cfg(target_os = "linux")]
pub use linux::LinuxGssapiProvider;
