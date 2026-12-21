//! Convert imported OpenSSH entries into native profiles and resolve jump routes.
//!
//! Imported credentials are never copied. An explicit GSSAPI setting selects
//! Kerberos. IdentityFile selects file authentication, with no key bytes in JSON.
use crate::{
    sessions::{SessionProfile, SshAuthenticationMethod},
    ssh_config::{parse_openssh_config, SshConfigEntry},
};
use std::collections::{HashMap, HashSet};

pub(crate) const AUTH_OVERRIDE: &str = "ssh.authentication_override";
pub const PROXY_JUMP_OPTION: &str = "ssh.proxy_jump";
pub const CONFIG_MANAGED_OPTION: &str = "ssh.config_managed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshRouteError {
    MissingProfile(String),
    InvalidJumpSpecification,
    MultipleJumpHostsUnsupported,
    Cycle(String),
}

impl std::fmt::Display for SshRouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingProfile(alias) => {
                write!(
                    f,
                    "ProxyJump refers to an unknown imported profile: {alias}"
                )
            }
            Self::InvalidJumpSpecification => {
                write!(f, "ProxyJump must reference one imported host alias")
            }
            Self::MultipleJumpHostsUnsupported => {
                write!(f, "comma-separated ProxyJump chains are not supported yet")
            }
            Self::Cycle(alias) => write!(f, "ProxyJump cycle detected at profile: {alias}"),
        }
    }
}

impl std::error::Error for SshRouteError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshRoutePlan {
    /// Connection order, including the destination as the final profile.
    pub profile_ids: Vec<String>,
}

/// Map concrete OpenSSH Host aliases to native profiles. IdentityFile paths
/// and ProxyJump are retained as metadata; private-key bytes are never read.
pub fn import_openssh_profiles(input: &str) -> Vec<SessionProfile> {
    parse_openssh_config(input)
        .into_iter()
        .map(profile_from_entry)
        .collect()
}

fn profile_from_entry(entry: SshConfigEntry) -> SessionProfile {
    let alias = entry.alias;
    let host = entry.hostname.unwrap_or_else(|| alias.clone());
    let mut options = std::collections::BTreeMap::new();
    options.insert(CONFIG_MANAGED_OPTION.to_owned(), "true".to_owned());

    if let Some(proxy_jump) = entry.proxy_jump {
        options.insert(PROXY_JUMP_OPTION.to_owned(), proxy_jump);
    }
    if let Some(enabled) = entry.gssapi_authentication {
        options.insert("ssh.gssapi_authentication".to_owned(), enabled.to_string());
    }
    if entry.identities_only == Some(true) {
        options.insert("ssh.identities_only".into(), "true".into());
    }
    if entry
        .identity_files
        .iter()
        .any(|p| p.to_string_lossy().eq_ignore_ascii_case("none"))
    {
        options.insert("ssh.no_default_keys".into(), "true".into());
    }
    for (index, path) in entry
        .identity_files
        .into_iter()
        .filter(|path| {
            !path.as_os_str().is_empty() && !path.to_string_lossy().eq_ignore_ascii_case("none")
        })
        .enumerate()
    {
        options.insert(
            format!("ssh.identity_file.{index}"),
            path.to_string_lossy().into_owned(),
        );
    }

    SessionProfile {
        id: alias.clone(),
        name: alias,
        protocol_id: "ssh".to_owned(),
        host,
        port: entry.port.unwrap_or(22),
        username: entry.username.unwrap_or_default(),
        authentication_method: if entry.gssapi_authentication == Some(true) {
            SshAuthenticationMethod::Gssapi
        } else if options.contains_key("ssh.identity_file.0") {
            SshAuthenticationMethod::PrivateKey
        } else {
            SshAuthenticationMethod::Agent
        },
        options,
        ..SessionProfile::default()
    }
}

/// Refresh imported aliases without overriding manually owned profiles or
/// silently retargeting saved passwords/private keys to a new endpoint.
pub fn merge_imported_profiles(
    existing: &[SessionProfile],
    imported: Vec<SessionProfile>,
) -> (Vec<SessionProfile>, usize) {
    let mut merged = existing.to_vec();
    let mut conflicts = 0;
    for incoming in imported {
        let Some(current) = merged.iter_mut().find(|profile| profile.id == incoming.id) else {
            merged.push(incoming);
            continue;
        };
        let same_endpoint = current.host == incoming.host
            && current.port == incoming.port
            && current.username == incoming.username;
        let managed = current
            .options
            .get(CONFIG_MANAGED_OPTION)
            .map(String::as_str)
            == Some("true");
        let has_secrets =
            current.secret_ref.is_some() || current.private_key_passphrase_ref.is_some();
        if !managed || (has_secrets && !same_endpoint) {
            if !same_endpoint {
                conflicts += 1;
            }
            continue;
        }
        // A stored passphrase belongs to the original file, even on an unchanged host.
        if current.private_key_passphrase_ref.is_some()
            && current.secret_ref.is_none()
            && !current
                .options
                .iter()
                .filter(|(k, _)| k.starts_with("ssh.identity_file."))
                .eq(incoming
                    .options
                    .iter()
                    .filter(|(k, _)| k.starts_with("ssh.identity_file.")))
        {
            conflicts += 1;
            continue;
        }
        // Older documents have no override flag. Only follow config changes
        // when the method still matches the previous import.
        let previous_default = if current
            .options
            .get("ssh.gssapi_authentication")
            .is_some_and(|v| v == "true")
        {
            SshAuthenticationMethod::Gssapi
        } else {
            SshAuthenticationMethod::Agent
        };
        if !has_secrets && !current.options.contains_key(AUTH_OVERRIDE) {
            if current.authentication_method == previous_default
                || (current.authentication_method == SshAuthenticationMethod::PrivateKey
                    && current.options.contains_key("ssh.identity_file.0"))
            {
                current.authentication_method = incoming.authentication_method;
            } else {
                current.options.insert(AUTH_OVERRIDE.into(), "true".into());
            }
        }
        current.host = incoming.host;
        current.port = incoming.port;
        current.username = incoming.username;
        // Preserve explicit authentication, credential references, name,
        // history, groups, favorites and any unrelated application options.
        current.options.retain(|key, _| {
            key != PROXY_JUMP_OPTION
                && key != "ssh.gssapi_authentication"
                && key != "ssh.identities_only"
                && key != "ssh.no_default_keys"
                && !key.starts_with("ssh.identity_file.")
        });
        current.options.extend(incoming.options);
    }
    (merged, conflicts)
}

/// Resolve ProxyJump aliases in connection order and reject missing aliases or cycles.
/// This is a route plan only; it does not itself establish forwarding tunnels.
pub fn resolve_ssh_route(
    destination: &SessionProfile,
    profiles: &[SessionProfile],
) -> Result<SshRoutePlan, SshRouteError> {
    let by_id: HashMap<&str, &SessionProfile> = profiles
        .iter()
        .map(|profile| (profile.id.as_str(), profile))
        .collect();
    let mut visiting = HashSet::new();
    let mut route = Vec::new();
    append_route(destination, &by_id, &mut visiting, &mut route)?;
    Ok(SshRoutePlan { profile_ids: route })
}

fn append_route(
    profile: &SessionProfile,
    by_id: &HashMap<&str, &SessionProfile>,
    visiting: &mut HashSet<String>,
    route: &mut Vec<String>,
) -> Result<(), SshRouteError> {
    if !visiting.insert(profile.id.clone()) {
        return Err(SshRouteError::Cycle(profile.id.clone()));
    }

    if let Some(raw_jump) = profile.options.get(PROXY_JUMP_OPTION) {
        let jump = raw_jump.trim();
        if !jump.is_empty() && !jump.eq_ignore_ascii_case("none") {
            if jump.contains(',') {
                return Err(SshRouteError::MultipleJumpHostsUnsupported);
            }
            if jump.contains('@') || jump.contains(':') || jump.chars().any(char::is_whitespace) {
                return Err(SshRouteError::InvalidJumpSpecification);
            }
            let jump_profile = by_id
                .get(jump)
                .copied()
                .ok_or_else(|| SshRouteError::MissingProfile(jump.to_owned()))?;
            append_route(jump_profile, by_id, visiting, route)?;
        }
    }

    visiting.remove(&profile.id);
    if !route.iter().any(|id| id == &profile.id) {
        route.push(profile.id.clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str, jump: Option<&str>) -> SessionProfile {
        let mut profile = SessionProfile {
            id: id.to_owned(),
            protocol_id: "ssh".to_owned(),
            host: format!("{id}.example.net"),
            port: 22,
            username: "operator".to_owned(),
            ..SessionProfile::default()
        };
        if let Some(jump) = jump {
            profile
                .options
                .insert(PROXY_JUMP_OPTION.to_owned(), jump.to_owned());
        }
        profile
    }

    #[test]
    fn refresh_tracks_kerberos_unless_authentication_was_selected_manually() {
        let initial = import_openssh_profiles("Host prod");
        let enabled = import_openssh_profiles("Host prod\n GSSAPIAuthentication yes");
        let (updated, _) = merge_imported_profiles(&initial, enabled.clone());
        assert_eq!(
            updated[0].authentication_method,
            SshAuthenticationMethod::Gssapi
        );
        let (mut reverted, _) = merge_imported_profiles(&updated, initial);
        assert_eq!(
            reverted[0].authentication_method,
            SshAuthenticationMethod::Agent
        );
        reverted[0]
            .options
            .insert(AUTH_OVERRIDE.into(), "true".into());
        let (manual, _) = merge_imported_profiles(&reverted, enabled);
        assert_eq!(
            manual[0].authentication_method,
            SshAuthenticationMethod::Agent
        );
    }

    #[test]
    fn refresh_preserves_manually_owned_profiles_and_stored_credentials() {
        let mut old =
            import_openssh_profiles("Host prod\n HostName old.example.net\n User deploy\n")
                .remove(0);
        old.authentication_method = SshAuthenticationMethod::Password;
        old.secret_ref = Some("ssh:prod:password".into());
        let imported =
            import_openssh_profiles("Host prod\n HostName new.example.net\n User deploy\n");
        let (merged, conflicts) = merge_imported_profiles(&[old.clone()], imported);
        assert_eq!(merged, vec![old]);
        assert_eq!(conflicts, 1);

        let manual = profile("prod", None);
        let imported = import_openssh_profiles("Host prod\n HostName new.example.net\n");
        let (merged, conflicts) = merge_imported_profiles(&[manual.clone()], imported);
        assert_eq!(merged, vec![manual]);
        assert_eq!(conflicts, 1);
    }

    #[test]
    fn refresh_updates_managed_non_secret_profile_and_preserves_user_metadata() {
        let mut old = import_openssh_profiles(
            "Host prod\n HostName old.example.net\n User deploy\n ProxyJump old-jump\n",
        )
        .remove(0);
        old.authentication_method = SshAuthenticationMethod::Gssapi;
        old.favorite = true;
        old.name = "My server".into();
        let incoming =
            import_openssh_profiles("Host prod\n HostName new.example.net\n User deploy\n");
        let (merged, conflicts) = merge_imported_profiles(&[old], incoming);
        assert_eq!(conflicts, 0);
        assert_eq!(merged[0].host, "new.example.net");
        assert!(!merged[0].options.contains_key(PROXY_JUMP_OPTION));
        assert!(merged[0].favorite);
        assert_eq!(merged[0].name, "My server");
        assert_eq!(
            merged[0].authentication_method,
            SshAuthenticationMethod::Gssapi
        );
    }

    #[test]
    fn imports_aliases_without_copying_identity_material() {
        let profiles = import_openssh_profiles(
            "Host prod\n HostName prod.example.net\n User deploy\n Port 2222\n IdentityFile ~/.ssh/prod_key\n ProxyJump bastion\n",
        );
        assert_eq!(profiles.len(), 1);
        let imported = &profiles[0];
        assert_eq!(imported.id, "prod");
        assert_eq!(imported.host, "prod.example.net");
        assert_eq!(imported.username, "deploy");
        assert_eq!(imported.port, 2222);
        assert_eq!(
            imported.authentication_method,
            SshAuthenticationMethod::PrivateKey
        );
        assert_eq!(
            imported.options.get(PROXY_JUMP_OPTION).map(String::as_str),
            Some("bastion")
        );
        assert_eq!(
            imported
                .options
                .get("ssh.identity_file.0")
                .map(String::as_str),
            Some("~/.ssh/prod_key")
        );
        assert!(imported.secret_ref.is_none());
    }

    #[test]
    fn explicit_gssapi_import_selects_kerberos_without_secrets() {
        let profiles = import_openssh_profiles(
            "Host kerberos\n HostName ssh.example.test\n User operator\n GSSAPIAuthentication yes\nHost agent\n GSSAPIAuthentication no\n",
        );
        assert_eq!(
            profiles[0].authentication_method,
            SshAuthenticationMethod::Gssapi
        );
        assert!(profiles[0].secret_ref.is_none());
        assert!(profiles[0].private_key_passphrase_ref.is_none());
        assert_eq!(
            profiles[1].authentication_method,
            SshAuthenticationMethod::Agent
        );
    }

    #[test]
    fn resolves_jump_chain_in_connection_order() {
        let bastion = profile("bastion", None);
        let inner = profile("inner", Some("bastion"));
        let target = profile("target", Some("inner"));
        let route = resolve_ssh_route(&target, &[bastion, inner, target.clone()]).unwrap();
        assert_eq!(
            route.profile_ids,
            vec![
                "bastion".to_owned(),
                "inner".to_owned(),
                "target".to_owned()
            ]
        );
    }

    #[test]
    fn rejects_missing_jump_profile() {
        let target = profile("target", Some("missing"));
        assert_eq!(
            resolve_ssh_route(&target, std::slice::from_ref(&target)),
            Err(SshRouteError::MissingProfile("missing".to_owned()))
        );
    }

    #[test]
    fn rejects_proxy_jump_cycles() {
        let first = profile("first", Some("second"));
        let second = profile("second", Some("first"));
        assert!(matches!(
            resolve_ssh_route(&first, &[first.clone(), second]),
            Err(SshRouteError::Cycle(_))
        ));
    }

    #[test]
    fn rejects_unsupported_jump_syntax() {
        let target = profile("target", Some("user@bastion:2222"));
        assert_eq!(
            resolve_ssh_route(&target, std::slice::from_ref(&target)),
            Err(SshRouteError::InvalidJumpSpecification)
        );
        let target = profile("target", Some("first,second"));
        assert_eq!(
            resolve_ssh_route(&target, std::slice::from_ref(&target)),
            Err(SshRouteError::MultipleJumpHostsUnsupported)
        );
    }
}

#[test]
fn upgrades_legacy_identity_import_and_preserves_manual_agent() {
    let incoming = import_openssh_profiles("Host box\n IdentityFile ~/.ssh/box");
    let mut old = incoming.clone();
    old[0].authentication_method = SshAuthenticationMethod::Agent;
    let (updated, _) = merge_imported_profiles(&old, incoming.clone());
    assert_eq!(updated, incoming);
    old[0].options.insert(AUTH_OVERRIDE.into(), "true".into());
    assert_eq!(merge_imported_profiles(&old, incoming.clone()).0, old);
    let plain = import_openssh_profiles("Host box");
    assert_eq!(merge_imported_profiles(&incoming, plain.clone()).0, plain);
}
