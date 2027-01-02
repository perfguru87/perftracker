//! The migrations of the database, `migrations/<app>/<name>.sql`. The ones before `perftracker_rust/0001_tenants` come from
//! the Python server, the next ones are written by `makemigrations`, see `commands/make.rs`.
//!
//! The table `django_migrations` says which of them are applied: a database of the Python server continues from where it is.
//!
//! The runner of the toolkit is not used: it always begins a transaction, and a table of `SQLite` can't be rebuilt in it
//! while the foreign keys are on.
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, Statement, TransactionTrait};

use crate::dbtypes::Time;
use crate::schema;

struct File {
    path: &'static str,
    text: &'static str,
}

macro_rules! migration {
    ($path:literal) => {
        File { path: $path, text: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/migrations/", $path, ".sql")) }
    };
}

/// In the order of the application
const FILES: &[File] = include!("migrations/list.rs");

pub struct Migration {
    pub app: &'static str,
    pub name: &'static str,
    /// (app, name)
    pub depends: Vec<(&'static str, &'static str)>,
    /// The key is the header of the section, like `up: sqlite`
    sections: HashMap<&'static str, &'static str>,
}

impl Migration {
    fn parse(file: &File) -> Migration {
        let (app, name) = file.path.split_once('/').expect("app/name");
        let (head, body) = file.text.split_once("\n--- ").expect("a section");
        let depends = head.lines().next().and_then(|l| l.strip_prefix("-- depends:")).expect("the first line");
        let sections = body.split("\n--- ").map(|s| s.split_once('\n').unwrap_or((s, ""))).collect();
        Migration { app, name, depends: depends.split_whitespace().filter_map(|d| d.split_once('.')).collect(), sections }
    }
    pub fn key(&self) -> (&'static str, &'static str) {
        (self.app, self.name)
    }
    /// None if the migration can't be reverted
    pub fn sql(&self, backend: DbBackend, up: bool) -> Option<&'static str> {
        let direction = if up { "up" } else { "down" };
        let kind = if backend == DbBackend::Sqlite { "sqlite" } else { "postgres" };
        self.sections.get(format!("{direction}: {kind}").as_str()).or_else(|| self.sections.get(direction)).copied()
    }
}

pub fn all() -> &'static [Migration] {
    static ALL: LazyLock<Vec<Migration>> = LazyLock::new(|| FILES.iter().map(Migration::parse).collect());
    &ALL
}

pub fn apps() -> Vec<&'static str> {
    let mut ret: Vec<_> = all().iter().map(|m| m.app).collect();
    ret.sort_unstable();
    ret.dedup();
    ret
}

/// Finds a migration of the app by the beginning of its name, like `0063`
pub fn find(app: &str, prefix: &str) -> Result<&'static Migration> {
    let found: Vec<_> = all().iter().filter(|m| m.app == app && m.name.starts_with(prefix)).collect();
    match found[..] {
        [one] => Ok(one),
        [] => bail!("Cannot find a migration matching '{prefix}' from app '{app}'."),
        _ => match found.iter().find(|m| m.name == prefix) {
            Some(exact) => Ok(exact),
            None => {
                let names: Vec<_> = found.iter().map(|m| m.name).collect();
                bail!("More than one migration matches '{prefix}' in app '{app}': {}. Please be more specific.", names.join(", "))
            }
        },
    }
}

pub type Applied = HashSet<(String, String)>;

async fn has_table(db: &impl ConnectionTrait, table: &str) -> Result<bool> {
    let sql = if db.get_database_backend() == DbBackend::Sqlite {
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = $1"
    } else {
        "SELECT 1 FROM information_schema.tables WHERE table_schema = current_schema() AND table_name = $1"
    };
    Ok(db.query_one_raw(Statement::from_sql_and_values(db.get_database_backend(), sql, [table.into()])).await?.is_some())
}

pub async fn applied(db: &impl ConnectionTrait) -> Result<Applied> {
    if !has_table(db, "django_migrations").await? {
        return Ok(Applied::new());
    }
    let rows = db.query_all_raw(Statement::from_string(db.get_database_backend(), "SELECT app, name FROM django_migrations")).await?;
    rows.iter().map(|r| Ok((r.try_get_by_index(0)?, r.try_get_by_index(1)?))).collect()
}

fn is_applied(applied: &Applied, key: (&str, &str)) -> bool {
    applied.contains(&(key.0.to_owned(), key.1.to_owned()))
}

/// What has to be done: (the migration, true to apply it or false to revert it)
pub type Plan = Vec<(&'static Migration, bool)>;

pub enum Target {
    /// Everything
    Latest,
    /// The last one of the app
    App(String),
    Migration(&'static Migration),
    /// No migrations of the app
    Zero(String),
}

pub fn plan(applied: &Applied, target: &Target) -> Plan {
    let forward = |wanted: &HashSet<(&str, &str)>| -> Plan {
        all().iter().filter(|m| wanted.contains(&m.key()) && !is_applied(applied, m.key())).map(|m| (m, true)).collect()
    };
    // The migrations and everything they need
    let closure = |start: Vec<&'static Migration>| {
        let mut wanted: HashSet<_> = start.iter().map(|m| m.key()).collect();
        for m in all().iter().rev() {
            if wanted.contains(&m.key()) {
                wanted.extend(m.depends.iter().copied());
            }
        }
        wanted
    };
    // The migrations and everything that needs them
    let backward = |start: Vec<&'static Migration>| -> Plan {
        let mut wanted: HashSet<_> = start.iter().map(|m| m.key()).collect();
        for m in all() {
            if m.depends.iter().any(|d| wanted.contains(d)) {
                wanted.insert(m.key());
            }
        }
        all().iter().rev().filter(|m| wanted.contains(&m.key()) && is_applied(applied, m.key())).map(|m| (m, false)).collect()
    };
    match target {
        Target::Latest => forward(&all().iter().map(Migration::key).collect()),
        Target::App(app) => forward(&closure(all().iter().filter(|m| m.app == app).collect())),
        Target::Zero(app) => backward(all().iter().filter(|m| m.app == app).collect()),
        Target::Migration(m) if is_applied(applied, m.key()) => {
            backward(all().iter().filter(|c| c.app == m.app && c.depends.contains(&m.key())).collect())
        }
        Target::Migration(m) => forward(&closure(vec![m])),
    }
}

async fn record(db: &DatabaseTransaction, m: &Migration, up: bool) -> Result<()> {
    let (sql, mut values) = if up {
        ("INSERT INTO django_migrations (app, name, applied) VALUES ($1, $2, $3)", vec![m.app.into(), m.name.into()])
    } else {
        ("DELETE FROM django_migrations WHERE app = $1 AND name = $2", vec![m.app.into(), m.name.into()])
    };
    if up {
        values.push(Time::now().into());
    }
    db.execute_raw(Statement::from_sql_and_values(db.get_database_backend(), sql, values)).await?;
    Ok(())
}

/// `db` must be a connection of `connect::raw()`: the only one of its pool, and without the foreign keys in `SQLite`.
/// `fake` only changes the records
pub async fn run(db: &DatabaseConnection, plan: &Plan, fake: bool, log: &mut (dyn FnMut(&str) + Send)) -> Result<()> {
    let backend = db.get_database_backend();
    if let Some((m, _)) = plan.iter().find(|(m, up)| !fake && m.sql(backend, *up).is_none()) {
        bail!("Migration {}.{} can't be reverted", m.app, m.name);
    }
    let id = if backend == DbBackend::Sqlite {
        "integer NOT NULL PRIMARY KEY AUTOINCREMENT"
    } else {
        "integer NOT NULL PRIMARY KEY GENERATED BY DEFAULT AS IDENTITY"
    };
    let time = if backend == DbBackend::Sqlite { "datetime" } else { "timestamp with time zone" };
    if !has_table(db, "django_migrations").await? {
        db.execute_unprepared(&format!(
            r#"CREATE TABLE "django_migrations" ("id" {id}, "app" varchar(255) NOT NULL, "name" varchar(255) NOT NULL, "applied" {time} NOT NULL)"#
        ))
        .await?;
    }
    for (m, up) in plan {
        let what = format!("{}.{}", m.app, m.name);
        let tx = db.begin().await?;
        let sql = m.sql(backend, *up).unwrap_or("");
        if !fake && !sql.trim().is_empty() {
            tx.execute_unprepared(sql).await.with_context(|| format!("the migration {what}"))?;
            if backend == DbBackend::Sqlite {
                let broken = tx.query_all_raw(Statement::from_string(backend, "PRAGMA foreign_key_check")).await?;
                if let Some(row) = broken.first() {
                    bail!("the migration {what}: the table {} has a wrong foreign key", row.try_get_by_index::<String>(0)?);
                }
            }
        }
        record(&tx, m, *up).await?;
        tx.commit().await?;
        log(&format!("  {} {what}... {}", if *up { "Applying" } else { "Unapplying" }, if fake { "FAKED" } else { "OK" }));
    }
    Ok(())
}

/// Adds the content types and the permissions of the models, as Django does after the migrations.
/// The admin site and the groups of users refer to them
pub async fn create_permissions(db: &DatabaseConnection) -> Result<()> {
    let backend = db.get_database_backend();
    let done = applied(db).await?;
    if all().iter().filter(|m| matches!(m.app, "auth" | "contenttypes")).any(|m| !is_applied(&done, m.key())) {
        return Ok(()); // there are no tables for them
    }
    let tx = db.begin().await?;
    for m in schema::models() {
        let key = || vec![m.app.as_str().into(), m.model.as_str().into()];
        let insert = "INSERT INTO django_content_type (app_label, model) VALUES ($1, $2) ON CONFLICT DO NOTHING";
        tx.execute_raw(Statement::from_sql_and_values(backend, insert, key())).await?;
        for action in ["add", "change", "delete", "view"] {
            let mut values = key();
            values.push(format!("Can {action} {}", m.verbose).into());
            values.push(format!("{action}_{}", m.model).into());
            let insert = "INSERT INTO auth_permission (content_type_id, name, codename) \
                          SELECT id, $3, $4 FROM django_content_type WHERE app_label = $1 AND model = $2 ON CONFLICT DO NOTHING";
            tx.execute_raw(Statement::from_sql_and_values(backend, insert, values)).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(keys: &[&Migration]) -> Applied {
        keys.iter().map(|m| (m.app.to_owned(), m.name.to_owned())).collect()
    }

    #[test]
    fn every_migration_is_after_its_dependencies() {
        let mut seen = HashSet::new();
        for m in all() {
            assert!(m.depends.iter().all(|d| seen.contains(d)), "{}.{}", m.app, m.name);
            assert!(seen.insert(m.key()), "{} is twice", m.name);
            for backend in [DbBackend::Postgres, DbBackend::Sqlite] {
                assert!(m.sql(backend, true).is_some(), "{}", m.name);
            }
        }
    }

    #[test]
    fn plans() {
        let everything = done(&all().iter().collect::<Vec<_>>());
        assert_eq!(plan(&Applied::new(), &Target::Latest).len(), all().len());
        assert!(plan(&everything, &Target::Latest).is_empty());
        let names = |p: Plan| p.iter().map(|(m, up)| format!("{}{}", if *up { "+" } else { "-" }, m.name)).collect::<Vec<_>>();
        let back = plan(&everything, &Target::Migration(find("perftracker", "0067").unwrap()));
        let expected = [
            "-0023_problem_confirmation",
            "-0023_jobs_autovacuum",
            "-0022_order_of_checks",
            "-0021_env_node_disk_reads_and_writes",
            "-0020_notes",
            "-0019_tenant_indexes",
            "-0018_test_background_load",
            "-0017_job_suite_info",
            "-0016_job_profiles",
            "-0015_test_rules",
            "-0014_problem_reason",
            "-0013_test_limit",
            "-0012_test_expectations",
            "-0011_test_tolerance",
            "-0010_chart_settings",
            "-0009_test_style_speedup",
            "-0008_test_strict",
            "-0007_job_volume",
            "-0006_test_expected",
            "-0005_job_pause",
            "-0004_job_stop",
            "-0072_run_lock",
            "-0003_job_env_profile",
            "-0002_dashboard_tenants",
            "-0071_dashboards",
            "-0070_job_env_charts",
            "-0001_tenants",
            "-0069_job_output",
            "-0068_artifact_kind",
        ];
        assert_eq!(names(back), expected);
        assert_eq!(names(plan(&Applied::new(), &Target::App("contenttypes".into()))), ["+0001_initial", "+0002_remove_content_type_name"]);
        assert!(find("perftracker", "0028").is_err()); // there are two of them
    }
}
