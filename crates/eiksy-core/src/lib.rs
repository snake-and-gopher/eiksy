//! Shared, UI-independent Eiksy contracts and application capabilities.
pub mod migration;
pub mod settings;
pub mod sessions;

/// Errors returned by Eiksy core and application services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EiksyError {
    InvalidInput(String),
    NotAvailable(&'static str),
}
impl std::fmt::Display for EiksyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput(message) => write!(f, "invalid input: {message}"),
            Self::NotAvailable(capability) => write!(f, "{capability} is not available in the Rust runtime yet"),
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
        assert_eq!(EiksyError::InvalidInput("empty host".into()).to_string(), "invalid input: empty host");
        assert_eq!(EiksyError::NotAvailable("SSH").to_string(), "SSH is not available in the Rust runtime yet");
    }
}
