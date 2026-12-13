//! Native, non-secret application settings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowLayout {
    pub sidebar_width: u16,
    pub assistant_width: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub maximized: bool,
    pub saved: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PortForwardRule {
    pub local_port: String,
    pub remote_host: String,
    pub remote_port: String,
    pub host_id: String,
    pub enabled: bool,
}

/// Settings safe to persist in the ordinary workspace document.
/// Credentials and secret material belong in the dedicated secure-storage service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AppSettings {
    pub theme: String,
    pub default_protocol: String,
    pub window_layout: WindowLayout,
    pub window_state: WindowState,
    pub prompt_before_ai: bool,
    pub allow_cloud_models: bool,
    pub port_forward_rules: Vec<PortForwardRule>,
    pub ssh_config_auto_loaded: bool,
    pub vault_address: String,
    pub vault_mount_point: String,
    pub vault_auto_renew_token: bool,
    pub vault_auth_method: String,
    pub vault_login: String,
    pub vault_provider: String,
    pub keepass_database_path: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            default_protocol: "ssh".into(),
            window_layout: WindowLayout {
                sidebar_width: 300,
                assistant_width: 360,
            },
            window_state: WindowState::default(),
            prompt_before_ai: true,
            allow_cloud_models: false,
            port_forward_rules: Vec::new(),
            ssh_config_auto_loaded: false,
            vault_address: String::new(),
            vault_mount_point: "secret".into(),
            vault_auto_renew_token: false,
            vault_auth_method: "token".into(),
            vault_login: String::new(),
            vault_provider: "vault".into(),
            keepass_database_path: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_installation_has_product_defaults() {
        let settings = AppSettings::default();
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.default_protocol, "ssh");
        assert_eq!(settings.window_layout.sidebar_width, 300);
        assert_eq!(settings.window_layout.assistant_width, 360);
        assert_eq!(settings.vault_mount_point, "secret");
        assert_eq!(settings.vault_provider, "vault");
        assert_eq!(settings.vault_auth_method, "token");
    }

    #[test]
    fn rejects_unrecognized_or_secret_fields() {
        let json = r#"{"theme":"dark","vaultToken":"must-not-be-accepted","password":"must-not-be-accepted"}"#;
        assert!(serde_json::from_str::<AppSettings>(json).is_err());
    }
}
