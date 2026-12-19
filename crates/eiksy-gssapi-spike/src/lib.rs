//! Compile-time probe for the GSSAPI extension point exposed by russh.
//!
//! This crate contains experimental platform providers and is not used by the
//! production SSH transport. Its purpose is to pin and validate the GSSAPI API
//! contract before any provider is integrated into the core.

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
