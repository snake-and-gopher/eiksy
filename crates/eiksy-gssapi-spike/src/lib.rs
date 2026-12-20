//! Platform credential providers for the russh GSSAPI authentication hook.
//!
//! Linux GSSAPI and Windows SSPI share an explicit Kerberos mechanism contract.

/// A platform authenticator must implement russh's GSSAPI state-machine hook.
///
/// Keep the platform-provider contract independent of the core runtime.
pub fn require_gssapi_authenticator<T: russh::GssapiAuthenticator>() {}

pub mod provider;

#[cfg(target_os = "linux")]
pub mod linux;

pub use provider::{GssapiProviderError, PlatformGssapiProvider, RusshGssapiAuthenticator};

#[cfg(target_os = "linux")]
pub use linux::LinuxGssapiProvider;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::WindowsGssapiProvider;
