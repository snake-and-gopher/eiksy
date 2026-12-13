//! Native session and connection-history models.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A saved connection profile. Authentication material is deliberately absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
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
    pub secret_ref: Option<String>,
    pub options: BTreeMap<String, String>,
    pub last_launched_at: Option<String>,
}

/// Recent connection history, containing metadata only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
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
        let json = r#"{"id":"prod-1","name":"Production","protocolId":"ssh","host":"example.net","port":22,"username":"deploy","password":"must-not-be-stored"}"#;
        assert!(serde_json::from_str::<SessionProfile>(json).is_err());
    }
}
