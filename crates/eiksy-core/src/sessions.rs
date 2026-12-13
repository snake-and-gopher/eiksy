//! Secret-free session metadata compatible with the legacy Go JSON format.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A saved connection profile. Authentication material is deliberately absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub protocol_id: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub secret_ref: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
    #[serde(default)]
    pub last_launched_at: Option<String>,
}

/// Recent connection history, containing metadata only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub profile_id: String,
    #[serde(default)]
    pub profile_name: String,
    #[serde(default)]
    pub launched_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_profile_drops_secret_values_and_presence_flags() {
        let json = r#"{"id":"prod-1","name":"Production","protocolId":"ssh","host":"example.net","port":22,"username":"deploy","hasPassword":true,"hasKeyPassphrase":true,"password":"must-not-be-imported","keyPassphrase":"must-not-be-imported"}"#;
        let profile: SessionProfile = serde_json::from_str(json).unwrap();
        assert_eq!(profile.id, "prod-1");
        assert_eq!(profile.port, 22);

        let serialized = serde_json::to_string(&profile).unwrap();
        assert!(!serialized.contains("must-not-be-imported"));
        assert!(!serialized.contains("hasPassword"));
        assert!(!serialized.contains("hasKeyPassphrase"));
    }
}
