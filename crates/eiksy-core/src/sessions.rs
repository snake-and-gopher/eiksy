//! Native session and connection-history models.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// SSH authentication mechanism. Secret values are never represented here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthenticationMethod {
    /// Delegate authentication to the local SSH agent.
    #[default]
    Agent,
    /// Resolve the password from the Rust encrypted secret store.
    Password,
    /// Resolve a private key and optional passphrase from the secret store.
    PrivateKey,
    /// Use the current operating-system Kerberos credentials via GSSAPI.
    Gssapi,
}

/// A saved connection profile. Authentication material is deliberately absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SessionProfile {
    pub id: String,
    pub name: String,
    pub group: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub protocol_id: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Opaque identifier in the Rust secure store; never a credential value.
    pub secret_ref: Option<String>,
    /// Optional opaque identifier for a private-key passphrase.
    pub private_key_passphrase_ref: Option<String>,
    pub authentication_method: SshAuthenticationMethod,
    pub options: BTreeMap<String, String>,
    pub last_launched_at: Option<String>,
}

/// Recent connection history, containing metadata only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HistoryEntry {
    pub profile_id: String,
    pub profile_name: String,
    pub launched_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_profile_rejects_inline_credentials() {
        let json = r#"{"id":"prod-1","name":"Production","protocol_id":"ssh","host":"example.net","port":22,"username":"deploy","password":"must-not-be-stored"}"#;
        assert!(serde_json::from_str::<SessionProfile>(json).is_err());
    }

    #[test]
    fn authentication_configuration_contains_only_secret_references() {
        let profile = SessionProfile {
            authentication_method: SshAuthenticationMethod::PrivateKey,
            secret_ref: Some("ssh:prod:key".into()),
            private_key_passphrase_ref: Some("ssh:prod:key-passphrase".into()),
            ..SessionProfile::default()
        };
        let json = serde_json::to_string(&profile).unwrap();
        assert!(json.contains("ssh:prod:key"));
        assert!(!json.contains("private key material"));
        assert!(!json.contains("password value"));
    }

    #[test]
    fn gssapi_profile_contains_no_secret_references() {
        let profile = SessionProfile {
            authentication_method: SshAuthenticationMethod::Gssapi,
            ..SessionProfile::default()
        };
        let json = serde_json::to_string(&profile).unwrap();
        assert!(json.contains("\"authentication_method\":\"gssapi\""));
        assert!(profile.secret_ref.is_none());
        assert!(profile.private_key_passphrase_ref.is_none());
    }

    #[test]
    fn old_rust_profiles_default_to_agent_authentication() {
        let profile: SessionProfile = serde_json::from_str(
            r#"{"id":"local","protocol_id":"ssh","host":"localhost","port":22}"#,
        )
        .unwrap();
        assert_eq!(
            profile.authentication_method,
            SshAuthenticationMethod::Agent
        );
    }
}
