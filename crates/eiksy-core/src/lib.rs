//! Shared, UI-independent Eiksy contracts and application capabilities.
pub mod agent;
pub mod app;
pub mod master_password;
pub mod operation;
pub mod ssh_exec;
pub mod persistence;
pub mod profile_credentials;
pub mod runtime_host;
pub mod runtime_sessions;
pub mod runtime_sftp;
pub mod secure_storage;
pub mod sessions;
pub mod settings;
pub mod sftp;
pub mod ssh_auth;
pub mod ssh_config;
pub mod ssh_connection;
#[cfg(any(target_os = "linux", windows))]
mod ssh_gssapi;
pub mod ssh_profiles;
pub mod ssh_shell;
pub mod ssh_transport;
pub mod ssh_tunnel;
pub mod vault;

/// Errors returned by Eiksy core and application services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EiksyError {
    InvalidInput(String),
    NotAvailable(&'static str),
}
impl std::fmt::Display for EiksyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(message) => write!(formatter, "invalid input: {message}"),
            Self::NotAvailable(capability) => write!(
                formatter,
                "{capability} is not available in the Rust runtime yet"
            ),
        }
    }
}
impl std::error::Error for EiksyError {}
pub type Result<T> = std::result::Result<T, EiksyError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_have_user_facing_messages() {
        assert_eq!(
            EiksyError::InvalidInput("empty host".into()).to_string(),
            "invalid input: empty host"
        );
        assert_eq!(
            EiksyError::NotAvailable("SSH").to_string(),
            "SSH is not available in the Rust runtime yet"
        );
    }
}
