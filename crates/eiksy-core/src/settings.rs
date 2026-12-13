//! Non-secret application settings compatible with the legacy Go JSON format.
//! Passwords, tokens and secret-presence flags are intentionally not modelled.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowLayout {
    #[serde(default)] pub sidebar_width: u16,
    #[serde(default)] pub assistant_width: u16,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    #[serde(default)] pub width: u32,
    #[serde(default)] pub height: u32,
    #[serde(default)] pub x: i32,
    #[serde(default)] pub y: i32,
    #[serde(default)] pub maximized: bool,
    #[serde(default)] pub saved: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortForwardRule {
    #[serde(default)] pub local_port: String,
    #[serde(default)] pub remote_host: String,
    #[serde(default)] pub remote_port: String,
    #[serde(default)] pub host_id: String,
    #[serde(default)] pub enabled: bool,
}
/// Only fields safe to keep in ordinary application configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)] pub theme: String,
    #[serde(default)] pub default_protocol: String,
    #[serde(default)] pub window_layout: WindowLayout,
    #[serde(default)] pub window_state: WindowState,
    #[serde(default)] pub prompt_before_ai: bool,
    #[serde(default)] pub allow_cloud_models: bool,
    #[serde(default)] pub port_forward_rules: Vec<PortForwardRule>,
    #[serde(default)] pub ssh_config_auto_loaded: bool,
    #[serde(default)] pub vault_address: String,
    #[serde(default)] pub vault_mount_point: String,
    #[serde(default)] pub vault_auto_renew_token: bool,
    #[serde(default)] pub vault_auth_method: String,
    #[serde(default)] pub vault_login: String,
    #[serde(default)] pub vault_provider: String,
    #[serde(default)] pub keepass_database_path: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_settings_drop_secret_values_and_presence_flags() {
        let json = r#"{"theme":"dark","defaultProtocol":"ssh","windowLayout":{"sidebarWidth":300,"assistantWidth":360},"promptBeforeAi":true,"allowCloudModels":false,"vaultAddress":"https://vault.example.net","vaultToken":"never-import-this","vaultPassword":"never-import-this","keepassPassword":"never-import-this","hasVaultToken":true,"aiState":{"messages":[]}}"#;
        let settings: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.window_layout.sidebar_width, 300);
        assert!(!settings.allow_cloud_models);
        let serialized = serde_json::to_string(&settings).unwrap();
        assert!(!serialized.contains("never-import-this"));
        assert!(!serialized.contains("vaultToken"));
        assert!(!serialized.contains("hasVaultToken"));
    }
}
