//! Where the database is, and the connections for the migrations and the commands. The server itself uses the pool of the toolkit
use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection};
use serde::Deserialize;
use serde_json::{Value, json};
use toolkit::var_expand::{ExpandVars, expand_env_vars};
use toolkit_db::DBProvider;

use crate::app::Config;
use crate::dbtypes;
use crate::error::Error;

const GEAR: &str = "/gears/perftracker/database";
/// Only one server at a time changes the tables. `PostgreSQL` has no such lock for anybody else
const MIGRATION_LOCK: i64 = 0x7065_7266_7472_6163;

/// The part of the settings of the toolkit that says where the database is
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Settings {
    engine: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
    dbname: Option<String>,
    path: Option<PathBuf>,
    dsn: Option<String>,
}

pub enum Place {
    Postgres { host: String, port: u16, user: String, password: String, dbname: String },
    Sqlite(PathBuf),
}

/// The settings that the commands need
pub struct Site {
    pub place: Place,
    pub config: Config,
    /// The settings of the toolkit for the same database
    db: Value,
}

/// The variables of the image: `DB_HOST`, `DB_PORT`, `DB_USER`, `DB_NAME`. `DATABASE_FILE` is a file of
/// `SQLite` instead of the server. `gears` are the settings of the gears
pub fn apply_env(gears: &mut HashMap<String, Value>, sqlite: Option<PathBuf>) -> Result<()> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let gear = gears.entry("perftracker".into()).or_insert_with(|| json!({}));
    let gear = gear.as_object_mut().context("the settings of the gear perftracker must be a map")?;
    if let Some(path) = sqlite.or_else(|| var("DATABASE_FILE").map(Into::into)) {
        let path = std::path::absolute(&path)?;
        // A transaction takes the lock for writing when it begins. If it did it later, it could fail in the middle
        let params = json!({"WAL": "true", "busy_timeout": "30000", "transaction_mode": "immediate"});
        gear.insert("database".into(), json!({"engine": "sqlite", "path": path, "params": params, "pool": {"max_conns": 8}}));
        return Ok(());
    }
    let db = gear.entry("database").or_insert_with(|| json!({}));
    let db = db.as_object_mut().context("the settings of the database must be a map")?;
    for (name, key) in [("DB_HOST", "host"), ("DB_USER", "user"), ("DB_NAME", "dbname")] {
        if let Some(value) = var(name) {
            db.insert(key.into(), value.into());
        }
    }
    if let Some(port) = var("DB_PORT") {
        db.insert("port".into(), port.parse::<u16>().context("DB_PORT must be a number")?.into());
    }
    Ok(())
}

/// Everything except letters and digits becomes `%XX`
fn percent(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// An empty database in the memory
pub async fn memory() -> Result<DatabaseConnection> {
    let mut options = ConnectOptions::new("sqlite::memory:");
    options.max_connections(1).min_connections(1).sqlx_logging(false).map_sqlx_sqlite_opts(|o| o.foreign_keys(false));
    Ok(Database::connect(options).await?)
}

impl Site {
    /// `all` is the configuration of the process, after `apply_env()`
    pub fn new(all: Value) -> Result<Site> {
        let gear = all.pointer(GEAR).cloned().unwrap_or_default();
        let server = gear.get("server").and_then(Value::as_str).unwrap_or("");
        let mut merged = all.pointer(&format!("/database/servers/{server}")).cloned().unwrap_or_else(|| json!({}));
        if let (Some(merged), Some(gear)) = (merged.as_object_mut(), gear.as_object()) {
            merged.extend(gear.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
        }
        let s: Settings = serde_json::from_value(merged.clone()).context("the settings of the database")?;
        if s.dsn.is_some() {
            bail!("set 'host', 'port', 'user', 'password' and 'dbname' of the database instead of 'dsn'");
        }
        let place = match (s.engine.as_deref(), s.path) {
            (Some("sqlite"), Some(path)) => Place::Sqlite(path),
            (Some("sqlite"), None) => bail!("set 'path' of the SQLite database"),
            _ => Place::Postgres {
                host: s.host.unwrap_or_else(|| "localhost".into()),
                port: s.port.unwrap_or(5432),
                user: s.user.context("set 'user' of the database")?,
                password: expand_env_vars(s.password.as_deref().unwrap_or(""))?,
                dbname: s.dbname.context("set 'dbname' of the database")?,
            },
        };
        if let (Some(merged), Place::Postgres { password, .. }) = (merged.as_object_mut(), &place) {
            merged.remove("server");
            merged.insert("password".into(), password.as_str().into());
        }
        dbtypes::set_sqlite(matches!(place, Place::Sqlite(_)));
        let config = all.pointer("/gears/perftracker/config").cloned().unwrap_or_else(|| json!({}));
        let mut config: Config = serde_json::from_value(config).context("the settings of the gear perftracker")?;
        config.expand_vars()?;
        crate::py::set_time_zone(&config.time_zone)?;
        Ok(Site { place, config, db: merged })
    }

    /// One connection, which is not limited by the secure ORM. `SQLite` does not check the foreign keys in it: a migration
    /// makes a new table instead of the old one
    pub async fn raw(&self) -> Result<DatabaseConnection> {
        let url = match &self.place {
            Place::Postgres { host, port, user, password, dbname } => {
                format!("postgres://{}:{}@{host}:{port}/{}", percent(user), percent(password), percent(dbname))
            }
            Place::Sqlite(path) => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
                }
                "sqlite::memory:".into() // the options below have the path, so it needs no escaping
            }
        };
        let mut options = ConnectOptions::new(url);
        options.max_connections(1).min_connections(1).sqlx_logging(false);
        if let Place::Sqlite(path) = &self.place {
            let path = path.clone();
            options.map_sqlx_sqlite_opts(move |o| {
                o.in_memory(false)
                    .shared_cache(false)
                    .filename(&path)
                    .create_if_missing(true)
                    .foreign_keys(false)
                    .busy_timeout(std::time::Duration::from_secs(30))
            });
        }
        Database::connect(options).await.context("can't connect to the database")
    }

    /// A raw connection, and nobody else can change the tables until it is closed
    pub async fn locked(&self) -> Result<DatabaseConnection> {
        let db = self.raw().await?;
        if !dbtypes::is_sqlite() {
            db.execute_unprepared(&format!("SELECT pg_advisory_lock({MIGRATION_LOCK})")).await?;
        }
        Ok(db)
    }

    /// The pool with the secure ORM, the same as the server has
    pub async fn secure(&self) -> Result<DBProvider<Error>> {
        Ok(DBProvider::new(toolkit_db::build_db(serde_json::from_value(self.db.clone())?, None).await?))
    }
}
