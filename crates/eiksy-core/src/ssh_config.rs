//! Parser for the portable, commonly used subset of OpenSSH client config.
//!
//! Parsing is separate from transport execution. ProxyJump and GSSAPI settings
//! are surfaced as import metadata; the transport must support a capability
//! before attempting to use it.

use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SshConfigEntry {
    pub alias: String,
    pub hostname: Option<String>,
    pub username: Option<String>,
    pub port: Option<u16>,
    pub identities_only: Option<bool>,
    pub identity_files: Vec<PathBuf>,
    pub proxy_jump: Option<String>,
    pub gssapi_authentication: Option<bool>,
}

#[derive(Clone, Debug, Default)]
struct Directives {
    values: BTreeMap<String, Vec<String>>,
}

impl Directives {
    fn insert_first(&mut self, key: &str, value: String) {
        self.values
            .entry(key.to_ascii_lowercase())
            .or_insert_with(|| vec![value]);
    }

    fn append(&mut self, key: &str, value: String) {
        self.values
            .entry(key.to_ascii_lowercase())
            .or_default()
            .push(value);
    }

    fn first(&self, key: &str) -> Option<&str> {
        self.values.get(key)?.first().map(String::as_str)
    }
}

#[derive(Clone, Debug)]
struct HostBlock {
    patterns: Vec<String>,
    directives: Directives,
}

/// Parse host aliases from OpenSSH configuration text.
///
/// This function does not read files, expand shell commands, or follow Include
/// directives. The caller owns file access and path expansion policy.
pub fn parse_openssh_config(input: &str) -> Vec<SshConfigEntry> {
    let mut global = Directives::default();
    let mut blocks: Vec<HostBlock> = Vec::new();
    let mut current: Option<usize> = None;
    let mut ignore_until_host = false;

    for raw_line in input.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = split_directive(line);
        if key.eq_ignore_ascii_case("Host") {
            current = None;
            ignore_until_host = true;
            let patterns = split_words(value);
            if !patterns.is_empty() {
                blocks.push(HostBlock {
                    patterns,
                    directives: Directives::default(),
                });
                current = Some(blocks.len() - 1);
                ignore_until_host = false;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("Match") {
            current = None;
            ignore_until_host = true;
            continue;
        }
        if key.eq_ignore_ascii_case("Include") || ignore_until_host || value.is_empty() {
            continue;
        }
        let key = key.to_ascii_lowercase();
        if let Some(index) = current {
            add_directive(&mut blocks[index].directives, &key, value);
        } else {
            add_directive(&mut global, &key, value);
        }
    }

    let mut aliases = Vec::new();
    for pattern in blocks.iter().flat_map(|block| block.patterns.iter()) {
        if !pattern.starts_with('!')
            && !pattern.contains('*')
            && !pattern.contains('?')
            && !aliases.contains(pattern)
        {
            aliases.push(pattern.clone());
        }
    }

    aliases
        .into_iter()
        .map(|alias| {
            let mut effective = global.clone();
            for block in &blocks {
                if block_matches(&block.patterns, &alias) {
                    merge_first_values(&mut effective, &block.directives);
                }
            }
            entry_from_directives(alias, effective)
        })
        .collect()
}

fn add_directive(directives: &mut Directives, key: &str, raw_value: &str) {
    let value = unquote(raw_value.trim());
    if key.eq_ignore_ascii_case("IdentityFile") {
        directives.append(key, value);
    } else {
        directives.insert_first(key, value);
    }
}

fn merge_first_values(target: &mut Directives, source: &Directives) {
    for (key, values) in &source.values {
        if key == "identityfile" {
            target
                .values
                .entry(key.clone())
                .or_default()
                .extend(values.iter().cloned());
        } else if let Some(value) = values.first() {
            target.insert_first(key, value.clone());
        }
    }
}

fn entry_from_directives(alias: String, directives: Directives) -> SshConfigEntry {
    let port = directives
        .first("port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0);
    let gssapi_authentication = directives
        .first("gssapiauthentication")
        .and_then(parse_bool);
    SshConfigEntry {
        alias,
        hostname: directives.first("hostname").map(str::to_owned),
        username: directives.first("user").map(str::to_owned),
        port,
        identities_only: directives.first("identitiesonly").and_then(parse_bool),
        identity_files: directives
            .values
            .get("identityfile")
            .into_iter()
            .flatten()
            .map(PathBuf::from)
            .collect(),
        proxy_jump: directives.first("proxyjump").map(str::to_owned),
        gssapi_authentication,
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "yes" | "true" | "on" => Some(true),
        "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

fn split_directive(line: &str) -> (&str, &str) {
    let split = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let rest = line[split..].trim_start();
    (
        &line[..split],
        rest.strip_prefix('=').unwrap_or(rest).trim(),
    )
}

fn split_words(value: &str) -> Vec<String> {
    value
        .split_whitespace()
        .map(unquote)
        .filter(|word| !word.is_empty())
        .collect()
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        return value[1..value.len() - 1].to_owned();
    }
    value.to_owned()
}

fn strip_comment(line: &str) -> &str {
    line.split_once('#').map_or(line, |(before, _)| before)
}

fn block_matches(patterns: &[String], alias: &str) -> bool {
    let mut positive_match = false;
    for pattern in patterns {
        let (negative, pattern) = pattern
            .strip_prefix('!')
            .map_or((false, pattern.as_str()), |value| (true, value));
        if wildcard_match(pattern, alias) {
            if negative {
                return false;
            }
            positive_match = true;
        }
    }
    positive_match
}

fn wildcard_match(pattern: &str, value: &str) -> bool {
    let pattern = pattern.as_bytes();
    let value = value.as_bytes();
    let (mut p, mut v, mut star, mut retry) = (0, 0, None, 0);
    while v < value.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p].eq_ignore_ascii_case(&value[v])) {
            p += 1;
            v += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star = Some(p);
            p += 1;
            retry = v;
        } else if let Some(star_index) = star {
            p = star_index + 1;
            retry += 1;
            v = retry;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_common_host_settings_and_preserves_alias() {
        let entries = parse_openssh_config(
            r#"
Host production
  HostName prod.example.net
  User deploy
  Port 2222
  IdentityFile ~/.ssh/prod_ed25519
  ProxyJump bastion
  GSSAPIAuthentication yes
"#,
        );
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.alias, "production");
        assert_eq!(entry.hostname.as_deref(), Some("prod.example.net"));
        assert_eq!(entry.username.as_deref(), Some("deploy"));
        assert_eq!(entry.port, Some(2222));
        assert_eq!(entry.proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(entry.gssapi_authentication, Some(true));
        assert_eq!(
            entry.identity_files,
            vec![PathBuf::from("~/.ssh/prod_ed25519")]
        );
    }

    #[test]
    fn wildcard_blocks_apply_to_concrete_aliases_and_negations_exclude() {
        let entries = parse_openssh_config(
            r#"
Host prod-a
Host *
  User default-user
Host prod-*
  User deploy
Host !prod-test prod-*
  Port 2200
Host prod-test
  HostName test.example.net
"#,
        );
        let prod = entries
            .iter()
            .find(|entry| entry.alias == "prod-a")
            .unwrap();
        assert_eq!(prod.username.as_deref(), Some("default-user"));
        assert_eq!(prod.port, Some(2200));
        let test = entries
            .iter()
            .find(|entry| entry.alias == "prod-test")
            .unwrap();
        assert_eq!(test.username.as_deref(), Some("default-user"));
        assert_eq!(test.port, None);
    }

    #[test]
    fn first_scalar_value_wins_but_identity_files_accumulate() {
        let entries = parse_openssh_config(
            r#"
Host node
  User first
  User second
  IdentityFile first.key
  IdentityFile second.key
"#,
        );
        assert_eq!(entries[0].username.as_deref(), Some("first"));
        assert_eq!(entries[0].identity_files.len(), 2);
    }
}

#[test]
fn malformed_sections_do_not_leak_into_other_aliases() {
    let entries = parse_openssh_config("Host first\nHost\n User wrong\nHost = second\n IdentityFile ~/.ssh/a=b\nMatch\n Port 2222\nHost third\n User ok");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].username, None);
    assert_eq!(
        entries[1].identity_files,
        vec![std::path::PathBuf::from("~/.ssh/a=b")]
    );
    assert_eq!(entries[1].port, None);
    assert_eq!(entries[2].username.as_deref(), Some("ok"));
}
