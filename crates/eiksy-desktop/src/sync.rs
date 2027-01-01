//! Portable SSH directory. No authentication data or host trust crosses devices.
use super::{msg, work, Result, SessionProfile, Shared};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{json, Value};
use std::{io::Read, time::Duration};
use tauri::{Manager, State};
use zeroize::Zeroizing;
const HEADER: &str = "EIKSY1.";
const LIMIT: usize = 2 * 1024 * 1024;
const KEY: &str = "sync:webdav-v1";

fn crypt(password: &str, data: &str, seal: bool) -> Result<String> {
    if password.chars().count() < 12 || password.len() > 1024 {
        return Err("Use a sync passphrase of at least 12 characters.".into());
    }
    if data.len() > LIMIT {
        return Err("Archive exceeds 2 MiB.".into());
    }
    let mut prefix = [0u8; 28];
    let invalid = "Wrong passphrase or damaged .eiksy file.";
    let mut buf = if seal {
        SystemRandom::new()
            .fill(&mut prefix)
            .map_err(|_| "Randomness unavailable")?;
        data.as_bytes().to_vec()
    } else {
        let bytes = STANDARD
            .decode(data.strip_prefix(HEADER).ok_or(invalid)?)
            .map_err(|_| invalid)?;
        if bytes.len() < 44 {
            return Err(invalid.into());
        }
        prefix.copy_from_slice(&bytes[..28]);
        bytes[28..].to_vec()
    };
    let mut raw = Zeroizing::new([0u8; 32]);
    let params = argon2::Params::new(32768, 3, 1, Some(32)).map_err(msg)?;
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(password.as_bytes(), &prefix[..16], &mut *raw)
        .map_err(msg)?;
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &*raw).map_err(|_| invalid)?,
    );
    let nonce = aead::Nonce::try_assume_unique_for_key(&prefix[16..]).map_err(|_| invalid)?;
    let aad = aead::Aad::from(HEADER.as_bytes());
    if seal {
        key.seal_in_place_append_tag(nonce, aad, &mut buf)
            .map_err(|_| invalid)?;
        let out = format!("{HEADER}{}", STANDARD.encode([&prefix[..], &buf].concat()));
        if out.len() > LIMIT {
            return Err("Archive exceeds 2 MiB.".into());
        }
        Ok(out)
    } else {
        let plain = key
            .open_in_place(nonce, aad, &mut buf)
            .map_err(|_| invalid)?;
        String::from_utf8(plain.to_vec()).map_err(|_| invalid.into())
    }
}
fn field<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key].as_str().ok_or_else(|| format!("Missing {key}"))
}
fn dav(data: &Value, put: bool) -> Result<Value> {
    use reqwest::{blocking::Client, redirect::Policy, Url};
    let url = Url::parse(field(data, "url")?).map_err(|_| "Invalid WebDAV URL")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
        || !url.path().ends_with(".eiksy")
    {
        return Err("Enter an HTTPS URL ending in .eiksy, without embedded credentials.".into());
    }
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "HTTP client unavailable")?;
    let req = if put {
        let tag = field(data, "etag")?;
        let body = crypt(field(data, "pass")?, field(data, "text")?, true)?;
        let req = client
            .put(url)
            .header("Content-Type", "application/octet-stream")
            .body(body);
        if tag.is_empty() {
            req.header("If-None-Match", "*")
        } else {
            req.header("If-Match", tag)
        }
    } else {
        client.get(url).header("Cache-Control", "no-cache")
    };
    let response = req
        .basic_auth(field(data, "user")?, Some(field(data, "password")?))
        .send()
        .map_err(|_| "WebDAV unavailable. Check network and TLS.")?;
    match response.status().as_u16() {
        404 if !put => return Ok(Value::Null),
        412 => return Err("Remote file changed. Sync again.".into()),
        200..=204 => {}
        status => return Err(format!("WebDAV HTTP {status}")),
    }
    if put {
        return Ok(Value::Null);
    }
    let tag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let mut body = String::new();
    response
        .take((LIMIT + 1) as u64)
        .read_to_string(&mut body)
        .map_err(|_| "Cannot read archive")?;
    Ok(json!({"etag":tag,"text":crypt(field(data,"pass")?,&body,false)?}))
}

#[derive(serde::Deserialize)]
struct Row {
    id: String,
    name: String,
    host: String,
    user: String,
    port: u16,
}
fn apply(d: &mut super::Desktop, rows: Vec<Row>) -> Result<()> {
    let mut sessions = d.app.workspace.document().sessions.clone();
    for row in rows {
        if row.port == 0
            || [&row.id, &row.name, &row.host, &row.user]
                .iter()
                .any(|v| v.trim().is_empty() || v.len() > 256 || v.chars().any(char::is_control))
            || row.host.contains('/')
            || row
                .host
                .chars()
                .chain(row.user.chars())
                .any(char::is_whitespace)
        {
            return Err("Invalid SSH profile".into());
        }
        if let Some(p) = sessions.iter_mut().find(|p| p.id == row.id) {
            if p.host != row.host || p.port != row.port || p.username != row.user {
                return Err("Endpoint conflict. Local credentials kept.".into());
            }
            p.name = row.name;
        } else {
            sessions.push(SessionProfile {
                id: row.id,
                name: row.name,
                host: row.host,
                username: row.user,
                port: row.port,
                protocol_id: "ssh".into(),
                ..Default::default()
            });
        }
    }
    let settings = d.app.workspace.document().settings.clone();
    d.app.workspace.replace(sessions, settings).map_err(msg)
}
#[tauri::command]
pub async fn sync_request(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    action: String,
    data: Value,
) -> Result<Value> {
    if matches!(action.as_str(), "load" | "save" | "apply") {
        return work(&state, move |d| {
            if d.app.storage.state() != eiksy_core::vault::SecureStorageState::Unlocked {
                return Err("Unlock the vault to sync.".into());
            }
            match action.as_str() {
                "load" => match d.app.storage.get_secret(KEY).map_err(msg)? {
                    Some(bytes) => serde_json::from_slice(&bytes).map_err(msg),
                    None => Ok(Value::Null),
                },
                "save" => {
                    let bytes = Zeroizing::new(serde_json::to_vec(&data).map_err(msg)?);
                    d.app.storage.set_secret(KEY, &bytes).map_err(msg)?;
                    Ok(Value::Null)
                }
                _ => {
                    apply(d, serde_json::from_value(data).map_err(msg)?)?;
                    Ok(Value::Null)
                }
            }
        })
        .await;
    }
    tauri::async_runtime::spawn_blocking(move || match action.as_str() {
        "pull" | "push" => dav(&data, action == "push"),
        "export" => {
            let body = crypt(field(&data, "pass")?, field(&data, "text")?, true)?;
            let dir = app.path().download_dir().map_err(msg)?;
            Ok(json!(super::download::save(
                &dir,
                "sessions.eiksy",
                body.as_bytes()
            )
            .map_err(msg)?))
        }
        "import" => Ok(Value::String(crypt(
            field(&data, "pass")?,
            field(&data, "text")?,
            false,
        )?)),
        _ => Err("Unknown sync operation".into()),
    })
    .await
    .map_err(msg)?
}

#[cfg(test)]
mod tests {
    use super::crypt;
    #[test]
    fn reads_android_archive() {
        let archive =
            "EIKSY1.QcX4+IUdlejrE8v/N7RibXNUfNfvAngr+Y9/mcAA4kppDzDAfisv6IKu4UjtHP/i00qn8pME18g=";
        let pass = "test sync 🔑 2027";
        assert_eq!(crypt(pass, archive, false).unwrap(), "Москва");
        assert!(crypt(pass, &archive.replace("QcX", "RcX"), false).is_err());
        assert!(crypt("another password", archive, false).is_err());
    }
}
