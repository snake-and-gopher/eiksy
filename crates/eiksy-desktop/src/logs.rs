//! Read-only log queries. Only explicitly saved sources go into the vault.
use super::{connect_ssh_profile, msg, work, Result, Shared};
use reqwest::{
    blocking::Client,
    header::{HeaderValue, AUTHORIZATION},
    redirect::Policy,
    Url,
};
use serde_json::{json, Value};
use std::{io::Read, time::Duration};
use tauri::State;
use zeroize::Zeroizing;

const LIMIT: u64 = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(12);

#[tauri::command]
pub async fn read_syslog(
    state: State<'_, Shared>,
    session: String,
    source: String,
) -> Result<String> {
    let connection = work(&state, move |d| {
        let id = &d.tabs.get(&session).ok_or("Session closed")?.0;
        let profiles = &d.app.workspace.document().sessions;
        let profile = profiles
            .iter()
            .find(|p| &p.id == id)
            .ok_or("Profile removed")?;
        connect_ssh_profile(
            profile,
            profiles,
            &d.app.storage,
            &d.app.known_hosts,
            TIMEOUT,
            TIMEOUT,
        )
        .map_err(msg)
    })
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        let output = eiksy_core::ssh_exec::read_system_log(&connection, &source).map_err(msg)?;
        if output.status != Some(0) {
            return Err("Cannot read this log. Check file access and the selected source.".into());
        }
        if output.truncated {
            return Err("Journal output exceeded 32 KiB. Try a syslog file.".into());
        }
        Ok(output.stdout)
    })
    .await
    .map_err(|_| "Log worker failed")?
}

fn endpoint(base: &str, index: &str) -> Result<Url> {
    let mut url = Url::parse(base).map_err(|_| "Enter an Elasticsearch URL")?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Use HTTPS without embedded credentials, query or fragment. HTTP is limited to localhost.".into());
    }
    if index.is_empty()
        || index.len() > 255
        || !index
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_.*".contains(&c))
        || matches!(index, "." | "..")
    {
        return Err("Enter a single index or pattern such as logs-*".into());
    }
    url.path_segments_mut()
        .map_err(|_| "Invalid URL")?
        .pop_if_empty()
        .push(index)
        .push("_search");
    Ok(url)
}

fn search(
    base: String,
    index: String,
    token: Zeroizing<String>,
    minutes: u32,
    query: String,
) -> Result<Value> {
    let url = endpoint(&base, &index)?;
    if !matches!(minutes, 15 | 60 | 1440 | 10080) || query.len() > 1024 {
        return Err("Invalid range or query".into());
    }
    let mut filters =
        vec![json!({"range":{"@timestamp":{"gte":format!("now-{minutes}m"),"lte":"now"}}})];
    if !query.trim().is_empty() {
        filters.push(json!({"match_phrase":{"message":query}}));
    }
    let body = json!({"size":200,"timeout":"8s","track_total_hits":false,
        "_source":["@timestamp","host.name","log.level","service.name","message"],
        "sort":[{"@timestamp":"desc"}],"query":{"bool":{"filter":filters}}});
    let mut request = Client::builder()
        .redirect(Policy::none())
        .timeout(TIMEOUT)
        .build()
        .map_err(|_| "Cannot initialize HTTP client")?
        .post(url)
        .json(&body);
    if !token.is_empty() {
        let mut header = HeaderValue::from_str(&format!("ApiKey {}", token.as_str()))
            .map_err(|_| "Invalid API key")?;
        header.set_sensitive(true);
        request = request.header(AUTHORIZATION, header);
    }
    let response = request
        .send()
        .map_err(|_| "Cannot reach Elasticsearch. Check endpoint, TLS and timeout.")?;
    if !response.status().is_success() {
        return Err(format!("Elasticsearch HTTP {}", response.status().as_u16()));
    }
    let mut data = Vec::new();
    response
        .take(LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Incomplete response")?;
    if data.len() as u64 > LIMIT {
        return Err("Response exceeds 2 MiB. Narrow the search.".into());
    }
    let data: Value = serde_json::from_slice(&data).map_err(|_| "Expected Elasticsearch JSON")?;
    if data["timed_out"] == true || data["_shards"]["failed"].as_u64().unwrap_or(0) > 0 {
        return Err("Search timed out or some shards failed. Narrow the search.".into());
    }
    let hits = data["hits"]["hits"]
        .as_array()
        .ok_or("Missing Elasticsearch hits")?;
    Ok(Value::Array(
        hits.iter()
            .take(200)
            .map(|h| h["_source"].clone())
            .collect(),
    ))
}

const SOURCES: &str = "logs:sources-v1";

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Source {
    Ssh {
        profile: String,
        path: String,
    },
    Elk {
        base: String,
        index: String,
        minutes: u32,
    },
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    source: Source,
    token: String,
}
impl Drop for Saved {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.token);
    }
}
type Sources = std::collections::BTreeMap<String, Saved>;

fn sources(d: &super::Desktop) -> Result<Sources> {
    match d.app.storage.get_secret(SOURCES).map_err(msg)? {
        Some(bytes) => {
            serde_json::from_slice(&bytes).map_err(|_| "Invalid log source store".into())
        }
        None => Ok(Sources::new()),
    }
}

fn key_for(items: &Sources, name: &str, base: &str, index: &str) -> Result<Zeroizing<String>> {
    let item = items.get(name).ok_or("Source no longer saved")?;
    match &item.source {
        Source::Elk {
            base: b, index: i, ..
        } if b == base && i == index => Ok(Zeroizing::new(item.token.clone())),
        _ => Err("Saved credentials cannot be used for a different source".into()),
    }
}

#[tauri::command]
pub async fn log_sources(state: State<'_, Shared>) -> Result<Value> {
    work(&state,|d|{
        let items=sources(d)?;
        Ok(Value::Array(items.iter().map(|(name,item)|json!({"name":name,"source":item.source,"hasKey":!item.token.is_empty()})).collect()))
    }).await
}

#[tauri::command]
pub async fn change_log_source(
    state: State<'_, Shared>,
    name: String,
    source: Option<Source>,
    token: String,
) -> Result<()> {
    let token = Zeroizing::new(token);
    work(&state, move |d| {
        let mut items = sources(d)?;
        if let Some(source) = source {
            if name.trim().is_empty()
                || name.len() > 100
                || name.chars().any(char::is_control)
                || items.len() >= 50
                || items.contains_key(&name)
            {
                return Err("Use a unique name (100 bytes max, 50 sources max).".into());
            }
            match &source {
                Source::Ssh { profile, path } => {
                    if !token.is_empty()
                        || !matches!(path.as_str(), "syslog" | "messages" | "journal")
                        || !d
                            .app
                            .workspace
                            .document()
                            .sessions
                            .iter()
                            .any(|p| p.id == *profile)
                    {
                        return Err("Invalid SSH source".into());
                    }
                }
                Source::Elk {
                    base,
                    index,
                    minutes,
                } => {
                    endpoint(base, index)?;
                    if base.len() > 2048
                        || token.len() > 4096
                        || !matches!(*minutes, 15 | 60 | 1440 | 10080)
                    {
                        return Err("Invalid Elasticsearch source".into());
                    }
                }
            }
            items.insert(
                name,
                Saved {
                    source,
                    token: token.to_string(),
                },
            );
        } else if items.remove(&name).is_none() {
            return Err("Source no longer saved".into());
        }
        let data = Zeroizing::new(serde_json::to_vec(&items).map_err(msg)?);
        d.app.storage.set_secret(SOURCES, &data).map_err(msg)
    })
    .await
}

#[tauri::command]
pub async fn analyze_logs(
    state: State<'_, Shared>,
    question: String,
    context: String,
    provider: eiksy_core::agent::ProviderConfig,
) -> Result<String> {
    let request = work(&state, move |d| {
        eiksy_core::agent::log_assistance(&d.app, provider, question, context)
    })
    .await?;
    tauri::async_runtime::spawn_blocking(request)
        .await
        .map_err(|_| "AI worker failed")?
}

#[tauri::command]
pub async fn search_elastic(
    state: State<'_, Shared>,
    saved: Option<String>,
    base: String,
    index: String,
    token: String,
    minutes: u32,
    query: String,
) -> Result<Value> {
    let mut token = Zeroizing::new(token);
    if let Some(name) = saved {
        let (b, i) = (base.clone(), index.clone());
        token = work(&state, move |d| key_for(&sources(d)?, &name, &b, &i)).await?;
    }
    tauri::async_runtime::spawn_blocking(move || search(base, index, token, minutes, query))
        .await
        .map_err(|_| "Search worker failed")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_keys_are_bound_to_the_endpoint_and_index() {
        let mut items = Sources::new();
        items.insert(
            "prod".into(),
            Saved {
                source: Source::Elk {
                    base: "https://es.example".into(),
                    index: "logs-*".into(),
                    minutes: 15,
                },
                token: "test-key".into(),
            },
        );
        assert!(key_for(&items, "prod", "https://other.example", "logs-*").is_err());
        assert!(key_for(&items, "prod", "https://es.example", "other").is_err());
        assert_eq!(
            key_for(&items, "prod", "https://es.example", "logs-*")
                .unwrap()
                .as_str(),
            "test-key"
        );
    }
    #[test]
    fn restrict_search_endpoint() {
        assert_eq!(
            endpoint("https://example.org/elastic/", "logs-*")
                .unwrap()
                .path(),
            "/elastic/logs-*/_search"
        );
        for bad in [
            "http://example.org",
            "file:///tmp",
            "https://u:p@example.org",
            "https://example.org?q=a",
        ] {
            assert!(endpoint(bad, "logs-*").is_err());
        }
        for bad in ["", "..", "foo/_delete_by_query", "x?y", "a,b"] {
            assert!(endpoint("https://example.org", bad).is_err());
        }
    }
    #[test]
    fn query_local_fixture() {
        use std::{io::Write, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(TIMEOUT)).unwrap();
            let mut bytes = Vec::new();
            let mut buf = [0; 2048];
            loop {
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&bytes);
                if let Some((headers, body)) = text.split_once("\r\n\r\n") {
                    if let Ok(value) = serde_json::from_str::<Value>(body) {
                        assert!(headers.starts_with("POST /logs-*/_search "));
                        assert!(headers.contains("ApiKey fixture"));
                        assert_eq!(
                            value["query"]["bool"]["filter"][1]["match_phrase"]["message"],
                            "disk"
                        );
                        break;
                    }
                }
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}",
                json!({"hits":{"hits":[{"_source":{"message":"disk full"}}]}})
            )
            .unwrap();
        });
        let result = search(
            url,
            "logs-*".into(),
            Zeroizing::new("fixture".into()),
            15,
            "disk".into(),
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result[0]["message"], "disk full");
    }
}
