use super::{work, Result, Shared};
use futures_util::TryStreamExt;
use mongodb::bson::{Bson, Document};
use mysql::prelude::Queryable;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::State;
use tokio_postgres::{config::SslMode, SimpleQueryMessage};
use zeroize::Zeroizing;

const CONNECT: &str = "Connection failed. Check URI, TLS, credentials and database.";
const LIMIT: usize = 500;
const PG_TREE: &str = "SELECT table_schema, table_name, column_name FROM information_schema.columns WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY 1,2,ordinal_position";
const MYSQL_TREE: &str = "SELECT table_schema, table_name, column_name FROM information_schema.columns WHERE table_schema=DATABASE() ORDER BY 1,2,ordinal_position";

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Engine {
    PostgreSQL,
    MySQL,
    MongoDB,
}

#[derive(Default, Serialize)]
pub struct Grid {
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    affected: u64,
    truncated: bool,
    #[serde(skip)]
    bytes: usize,
}
impl Grid {
    fn push(&mut self, row: Vec<Option<String>>, tree: bool) {
        self.bytes += row.iter().flatten().map(String::len).sum::<usize>() + row.len() * 8;
        if self.rows.len() >= if tree { 50000 } else { LIMIT } || self.bytes > 4 * 1024 * 1024 {
            self.truncated = true;
        } else if !self.truncated {
            self.rows.push(row)
        }
    }
}

#[tauri::command]
pub async fn ask_database(
    state: State<'_, Shared>,
    engine: Engine,
    question: String,
    context: String,
    analyze: bool,
) -> Result<String> {
    let name = match engine {
        Engine::PostgreSQL => "PostgreSQL",
        Engine::MySQL => "MySQL",
        Engine::MongoDB => "MongoDB",
    };
    let request = work(&state, move |d| {
        eiksy_core::agent::database_assistance(&d.app, name, question, context, analyze)
    })
    .await?;
    tauri::async_runtime::spawn_blocking(request)
        .await
        .map_err(|_| "AI worker failed")?
}

const PROFILES: &str = "database:profiles-v1";

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    id: String,
    name: String,
    engine: Engine,
    tls: bool,
    jump: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Record {
    profile: Profile,
    uri: String,
}
impl Drop for Record {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.uri);
    }
}
fn records(d: &super::Desktop) -> Result<Vec<Record>> {
    match d.app.storage.get_secret(PROFILES).map_err(super::msg)? {
        None => Ok(Vec::new()),
        Some(data) => {
            serde_json::from_slice(&data).map_err(|_| "Invalid database profile store".into())
        }
    }
}
fn persist(d: &mut super::Desktop, items: &[Record]) -> Result<()> {
    let data = Zeroizing::new(serde_json::to_vec(items).map_err(|_| "Cannot encode profiles")?);
    d.app
        .storage
        .set_secret(PROFILES, &data)
        .map_err(super::msg)
}

#[tauri::command]
pub async fn database_profiles(state: State<'_, Shared>) -> Result<Vec<Profile>> {
    work(&state, |d| {
        Ok(records(d)?.iter().map(|r| r.profile.clone()).collect())
    })
    .await
}
#[tauri::command]
pub async fn database_save(
    state: State<'_, Shared>,
    mut profile: Profile,
    uri: String,
) -> Result<Profile> {
    work(&state, move |d| {
        let mut items = records(d)?;
        if uri.trim().is_empty() {
            return Err("Enter the connection URI".into());
        }
        profile.name = profile.name.trim().to_owned();
        if profile.name.is_empty() || profile.name.len() > 128 {
            return Err("Enter a database name".into());
        }
        if let Some(id) = &profile.jump {
            if !d
                .app
                .workspace
                .document()
                .sessions
                .iter()
                .any(|p| &p.id == id)
            {
                return Err("Missing SSH profile".into());
            }
            endpoint(profile.engine, &uri)?;
        }
        let create = profile.id.is_empty();
        if create {
            profile.id = format!(
                "db-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(super::msg)?
                    .as_nanos()
            );
        }
        let item = Record {
            profile: profile.clone(),
            uri,
        };
        if create {
            items.push(item);
        } else {
            let slot = items
                .iter_mut()
                .find(|r| r.profile.id == profile.id)
                .ok_or("Database profile removed")?;
            *slot = item;
        }
        persist(d, &items)?;
        Ok(profile)
    })
    .await
}
#[tauri::command]
pub async fn database_remove(state: State<'_, Shared>, id: String) -> Result<()> {
    work(&state, move |d| {
        let mut items = records(d)?;
        items.retain(|r| r.profile.id != id);
        persist(d, &items)
    })
    .await
}

// Resolve only the destination here. The remote SSH host performs DNS lookup.
fn endpoint(engine: Engine, uri: &str) -> Result<(url::Url, String, u16)> {
    let url = url::Url::parse(uri).map_err(|_| "Enter a single-host database URI")?;
    let default = match (engine, url.scheme()) {
        (Engine::PostgreSQL, "postgres" | "postgresql") => 5432,
        (Engine::MySQL, "mysql") => 3306,
        (Engine::MongoDB, "mongodb") => 27017,
        _ => {
            return Err(
                "SSH requires a single-host URI matching the selected engine (no SRV)".into(),
            )
        }
    };
    let host = match url.host().ok_or("Missing database host")? {
        url::Host::Ipv6(ip) => ip.to_string(),
        h => h.to_string(),
    };
    if host.contains([',', '%'])
        || url.query_pairs().any(|(k, _)| {
            matches!(
                k.to_ascii_lowercase().as_str(),
                "host"
                    | "hostaddr"
                    | "port"
                    | "socket"
                    | "directconnection"
                    | "loadbalanced"
                    | "proxyhost"
                    | "proxyport"
            )
        })
    {
        return Err("SSH requires one TCP host without routing overrides".into());
    }
    let port = url.port().unwrap_or(default);
    if port == 0 {
        return Err("Invalid database port".into());
    }
    Ok((url, host, port))
}
fn local_uri(engine: Engine, mut url: url::Url, port: u16) -> Result<String> {
    url.set_port(Some(port)).map_err(|_| CONNECT)?;
    match engine {
        Engine::PostgreSQL => {
            // libpq hostaddr controls TCP while host remains the certificate name.
            url.query_pairs_mut().append_pair("hostaddr", "127.0.0.1");
        }
        Engine::MySQL | Engine::MongoDB => {
            url.set_host(Some("127.0.0.1")).map_err(|_| CONNECT)?;
            if matches!(engine, Engine::MongoDB) {
                url.query_pairs_mut()
                    .append_pair("directConnection", "true");
            }
        }
    }
    Ok(url.into())
}

#[tauri::command]
pub async fn execute_database(
    state: State<'_, Shared>,
    id: String,
    query: Option<String>,
) -> Result<Vec<Grid>> {
    let mut record = work(&state, move |d| {
        records(d)?
            .into_iter()
            .find(|r| r.profile.id == id)
            .ok_or_else(|| "Database profile removed".into())
    })
    .await?;
    let profile = &record.profile;
    let Some(jump) = &profile.jump else {
        return run_database(
            profile.engine,
            std::mem::take(&mut record.uri),
            query,
            profile.tls,
        )
        .await;
    };
    let (url, host, port) = endpoint(profile.engine, &record.uri)?;
    let (guard, local) =
        super::forwarding::Rule::database(state.inner(), jump.clone(), (host, port))?;
    let uri = local_uri(profile.engine, url, local)?;
    let result = run_database(profile.engine, uri, query, profile.tls).await;
    if result.is_err() {
        if let Some(error) = guard.error.lock().ok().and_then(|e| e.clone()) {
            return Err(format!(
                "SSH jump host: {error}. Verify its key in Sessions."
            ));
        }
    }
    result
}

async fn run_database(
    engine: Engine,
    uri: String,
    query: Option<String>,
    tls: bool,
) -> Result<Vec<Grid>> {
    let uri = Zeroizing::new(uri);
    if query.as_ref().is_some_and(|q| q.trim().is_empty()) {
        return Err("Empty query".into());
    }
    match engine {
        Engine::PostgreSQL => pg(&uri, query, tls).await,
        Engine::MySQL => tauri::async_runtime::spawn_blocking(move || my(&uri, query, tls))
            .await
            .map_err(|_| "MySQL worker failed")?,
        Engine::MongoDB => mongo(&uri, query, tls).await,
    }
}

fn pg_error(err: tokio_postgres::Error) -> String {
    err.as_db_error()
        .map(|e| e.message().to_owned())
        .unwrap_or_else(|| "PostgreSQL response failed".into())
}
async fn pg(uri: &str, query: Option<String>, tls: bool) -> Result<Vec<Grid>> {
    let mut cfg = uri.parse::<tokio_postgres::Config>().map_err(|_| CONNECT)?;
    cfg.connect_timeout(Duration::from_secs(10))
        .ssl_mode(if tls {
            SslMode::Require
        } else {
            SslMode::Disable
        });
    let connector = native_tls::TlsConnector::new().map_err(|_| CONNECT)?;
    let (client, connection) = cfg
        .connect(postgres_native_tls::MakeTlsConnector::new(connector))
        .await
        .map_err(|_| CONNECT)?;
    tauri::async_runtime::spawn(async move {
        let _ = connection.await;
    });
    let stream = client
        .simple_query_raw(query.as_deref().unwrap_or(PG_TREE))
        .await
        .map_err(pg_error)?;
    futures_util::pin_mut!(stream);
    let mut results = Vec::new();
    let mut grid = Grid::default();
    while let Some(msg) = stream.try_next().await.map_err(pg_error)? {
        match msg {
            SimpleQueryMessage::RowDescription(cols) => {
                grid.columns = cols.iter().map(|c| c.name().to_owned()).collect()
            }
            SimpleQueryMessage::Row(row) => grid.push(
                (0..row.len())
                    .map(|i| row.get(i).map(String::from))
                    .collect(),
                query.is_none(),
            ),
            SimpleQueryMessage::CommandComplete(n) => {
                grid.affected = n;
                results.push(std::mem::take(&mut grid));
            }
            _ => {}
        }
    }
    Ok(results)
}

fn my_error(err: mysql::Error) -> String {
    match err {
        mysql::Error::MySqlError(e) => e.message,
        _ => "MySQL response failed".into(),
    }
}
fn my(uri: &str, query: Option<String>, tls: bool) -> Result<Vec<Grid>> {
    let opts = mysql::OptsBuilder::from_opts(mysql::Opts::from_url(uri).map_err(|_| CONNECT)?)
        .prefer_socket(false)
        .tcp_connect_timeout(Some(Duration::from_secs(10)))
        .ssl_opts(tls.then(mysql::SslOpts::default));
    let mut conn = mysql::Conn::new(opts).map_err(|_| CONNECT)?;
    let mut result = conn
        .query_iter(query.as_deref().unwrap_or(MYSQL_TREE))
        .map_err(my_error)?;
    let mut results = Vec::new();
    while let Some(mut set) = result.iter() {
        let mut grid = Grid {
            columns: set
                .columns()
                .as_ref()
                .iter()
                .map(|c| c.name_str().into_owned())
                .collect(),
            affected: set.affected_rows(),
            ..Default::default()
        };
        for row in &mut set {
            grid.push(
                row.map_err(my_error)?
                    .unwrap()
                    .into_iter()
                    .map(|v| match v {
                        mysql::Value::NULL => None,
                        mysql::Value::Bytes(b) => Some(String::from_utf8_lossy(&b).into_owned()),
                        other => Some(other.as_sql(false)),
                    })
                    .collect(),
                query.is_none(),
            );
        }
        results.push(grid);
    }
    Ok(results)
}

async fn mongo(uri: &str, query: Option<String>, tls: bool) -> Result<Vec<Grid>> {
    let mut opts = mongodb::options::ClientOptions::parse(uri)
        .await
        .map_err(|_| CONNECT)?;
    opts.server_selection_timeout = Some(Duration::from_secs(10));
    opts.tls = Some(if tls {
        mongodb::options::Tls::Enabled(Default::default())
    } else {
        mongodb::options::Tls::Disabled
    });
    let client = mongodb::Client::with_options(opts).map_err(|_| CONNECT)?;
    let db = client
        .default_database()
        .ok_or("Include a database in the MongoDB URI")?;
    let mut grid = Grid::default();
    if let Some(q) = query {
        let cmd: Document =
            serde_json::from_str(&q).map_err(|_| "Enter a MongoDB command as Extended JSON")?;
        let response = db.run_command(cmd).await.map_err(|e| match *e.kind {
            mongodb::error::ErrorKind::Command(ref c) => c.message.clone(),
            _ => "MongoDB command failed".into(),
        })?;
        if let Ok(cursor) = response.get_document("cursor") {
            grid.columns.push("Document".into());
            let batch = cursor
                .get_array("firstBatch")
                .or_else(|_| cursor.get_array("nextBatch"))
                .map_err(|_| "Invalid MongoDB cursor")?;
            for document in batch {
                grid.push(
                    vec![Some(document.clone().into_relaxed_extjson().to_string())],
                    false,
                );
            }
            grid.truncated |= cursor.get_i64("id").unwrap_or(0) != 0;
        } else {
            grid.columns.push("Command response".into());
            grid.push(
                vec![Some(
                    Bson::Document(response).into_relaxed_extjson().to_string(),
                )],
                false,
            );
        }
    } else {
        let mut names = db.list_collection_names().await.map_err(|_| CONNECT)?;
        names.sort();
        for name in names {
            grid.push(vec![Some(db.name().into()), Some(name)], true);
        }
    }
    Ok(vec![grid])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_uses_loopback_and_preserves_postgres_identity() {
        let (url, host, port) = endpoint(
            Engine::PostgreSQL,
            "postgresql://user:p%40ss@db.internal:5433/shop?application_name=eiksy",
        )
        .unwrap();
        assert_eq!((host.as_str(), port), ("db.internal", 5433));
        let cfg = local_uri(Engine::PostgreSQL, url, 32001)
            .unwrap()
            .parse::<tokio_postgres::Config>()
            .unwrap();
        assert_eq!(cfg.get_hostaddrs(), &[std::net::Ipv4Addr::LOCALHOST]);
        assert_eq!(cfg.get_ports(), &[32001]);
        assert_eq!(cfg.get_password(), Some(b"p@ss".as_slice()));
        assert!(
            matches!(&cfg.get_hosts()[0],tokio_postgres::config::Host::Tcp(name) if name=="db.internal")
        );
    }

    #[test]
    fn jump_disallows_alternate_routes() {
        for uri in [
            "postgresql://host/db?hostaddr=10.0.0.1",
            "postgresql://host,other/db",
            "postgresql://host/db?%68ost=other",
        ] {
            assert!(endpoint(Engine::PostgreSQL, uri).is_err());
        }
        assert!(endpoint(Engine::MongoDB, "mongodb+srv://cluster/db").is_err());
        assert!(endpoint(Engine::MySQL, "mysql://host/db?socket=/tmp/other").is_err());
        let (url, _, port) =
            endpoint(Engine::MongoDB, "mongodb://store/shop?authSource=admin").unwrap();
        assert_eq!(port, 27017);
        assert_eq!(
            local_uri(Engine::MongoDB, url, 32999).unwrap(),
            "mongodb://127.0.0.1:32999/shop?authSource=admin&directConnection=true"
        );
        let (url, _, port) = endpoint(Engine::MySQL, "mysql://store/shop").unwrap();
        assert_eq!(port, 3306);
        let opts = mysql::Opts::from_url(&local_uri(Engine::MySQL, url, 32999).unwrap()).unwrap();
        assert_eq!(opts.get_tcp_port(), 32999);
        assert_eq!(opts.get_ip_or_hostname().to_string(), "127.0.0.1");
    }

    #[test]
    #[ignore = "requires an isolated workspace with a trusted SSH profile and disposable database"]
    fn live_jump() {
        let app = super::super::AppWorkspace::open().unwrap();
        let shared = std::sync::Arc::new(std::sync::Mutex::new(super::super::Desktop::new(app)));
        let profile = std::env::var("EIKSY_TEST_JUMP").unwrap();
        let uri = std::env::var("EIKSY_TEST_URI").unwrap();
        let (url, host, port) = endpoint(Engine::PostgreSQL, &uri).unwrap();
        let (guard, local) =
            super::super::forwarding::Rule::database(&shared, profile, (host, port)).unwrap();
        let result = tauri::async_runtime::block_on(run_database(
            Engine::PostgreSQL,
            local_uri(Engine::PostgreSQL, url, local).unwrap(),
            Some("SELECT 42".into()),
            false,
        ));
        assert!(
            result.is_ok(),
            "{:?} {:?}",
            result.as_ref().err(),
            guard.error.lock().unwrap()
        );
        assert_eq!(result.unwrap()[0].rows[0][0].as_deref(), Some("42"));
    }

    #[test]
    fn bounds_results_without_losing_nulls() {
        let mut grid = Grid::default();
        for _ in 0..=LIMIT {
            grid.push(vec![None, Some("NULL".into())], false)
        }
        assert!(grid.truncated);
        assert_eq!(grid.rows.len(), LIMIT);
        assert_ne!(grid.rows[0][0], grid.rows[0][1]);
    }

    #[test]
    #[ignore = "requires a disposable database with EIKSY_TEST_ENGINE and EIKSY_TEST_URI"]
    fn live_crud() {
        let engine = match std::env::var("EIKSY_TEST_ENGINE").unwrap().as_str() {
            "pg" => Engine::PostgreSQL,
            "mysql" => Engine::MySQL,
            "mongo" => Engine::MongoDB,
            _ => panic!("unknown engine"),
        };
        let uri = std::env::var("EIKSY_TEST_URI").unwrap();
        let run = |sql: &str, mongo: &str| {
            let query = if matches!(engine, Engine::MongoDB) {
                mongo
            } else {
                sql
            };
            tauri::async_runtime::block_on(run_database(
                engine,
                uri.clone(),
                Some(query.into()),
                false,
            ))
            .unwrap()
            .remove(0)
        };
        run(
            "CREATE TABLE eiksy_test (v int)",
            r#"{"create":"eiksy_test"}"#,
        );
        let tree =
            tauri::async_runtime::block_on(run_database(engine, uri.clone(), None, false)).unwrap();
        assert!(tree[0]
            .rows
            .iter()
            .any(|r| r[1].as_deref() == Some("eiksy_test")));
        run(
            "INSERT INTO eiksy_test VALUES (1)",
            r#"{"insert":"eiksy_test","documents":[{"v":1}]}"#,
        );
        run(
            "UPDATE eiksy_test SET v=42",
            r#"{"update":"eiksy_test","updates":[{"q":{},"u":{"$set":{"v":42}}}]}"#,
        );
        let data = run(
            "SELECT v FROM eiksy_test",
            r#"{"find":"eiksy_test","filter":{},"projection":{"_id":0}}"#,
        );
        assert!(data.rows[0][0].as_ref().unwrap().contains("42"));
        run(
            "DELETE FROM eiksy_test",
            r#"{"delete":"eiksy_test","deletes":[{"q":{},"limit":0}]}"#,
        );
        let empty = run(
            "SELECT v FROM eiksy_test",
            r#"{"find":"eiksy_test","filter":{}}"#,
        );
        assert!(empty.rows.is_empty());
        run("DROP TABLE eiksy_test", r#"{"drop":"eiksy_test"}"#);
    }
}
