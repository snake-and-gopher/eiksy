//! Shared, UI-independent Eiksy contracts and application capabilities.
//!
//! This crate must remain independent of terminal and desktop presentation
//! frameworks. Security-sensitive operations are exposed through explicit
//! application services as the Go implementation is migrated.

/// Errors returned by Eiksy core and application services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EiksyError {
    /// An input or configuration value failed validation.
    InvalidInput(String),
    /// A capability has not been migrated to the Rust runtime yet.
    NotAvailable(&'static str),
}

impl std::fmt::Display for EiksyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(message) => write!(formatter, "invalid input: {message}"),
            Self::NotAvailable(capability) => {
                write!(formatter, "{capability} is not available in the Rust runtime yet")
            }
        }
    }
}

impl std::error::Error for EiksyError {}

/// Result type used by Eiksy core and application services.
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
