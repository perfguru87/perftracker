use std::collections::BTreeSet;
use std::fmt::Write;

use anyhow::{Context, Result, bail};
use sea_orm::{ConnectionTrait, DatabaseConnection, Statement, TransactionTrait};

use super::confirm;
use crate::connect::{Place, Site};
use crate::dbtypes::is_sqlite;
use crate::{migrations, rows, schema};

#[derive(clap::Args)]
pub struct Flush {
    #[arg(long, visible_alias = "no-input")]
    noinput: bool,
}

#[derive(clap::Args)]
pub struct Apps {
    #[arg(required = true)]
    apps: Vec<String>,
}

#[derive(clap::Args)]
pub struct Inspect {
    /// All tables by default
    tables: Vec<String>,
}

#[derive(clap::Args)]
pub struct Shell {
    /// For psql or sqlite3: `dbshell -- -c 'SELECT 1'`
    #[arg(last = true)]
    args: Vec<String>,
}

struct Column {
    name: String,
    kind: String,
    null: bool,
    key: bool,
}

async fn table_names(db: &DatabaseConnection) -> Result<Vec<String>> {
    let sql = if is_sqlite() {
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
    } else {
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = current_schema() AND table_type = 'BASE TABLE' ORDER BY 1"
    };
    let rows = db.query_all_raw(Statement::from_string(db.get_database_backend(), sql)).await?;
    rows.iter().map(|r| Ok(r.try_get_by_index(0)?)).collect()
}

async fn columns(db: &DatabaseConnection, table: &str) -> Result<Vec<Column>> {
    let sql = if is_sqlite() {
        "SELECT name, lower(type), \"notnull\" = 0, pk > 0 FROM pragma_table_info($1) ORDER BY cid"
    } else {
        "SELECT c.column_name::text, c.data_type::text, c.is_nullable = 'YES', EXISTS (
            SELECT 1 FROM information_schema.table_constraints t JOIN information_schema.key_column_usage k
                ON k.constraint_name = t.constraint_name AND k.table_schema = t.table_schema AND k.table_name = t.table_name
            WHERE t.constraint_type = 'PRIMARY KEY' AND t.table_schema = c.table_schema AND t.table_name = c.table_name
                AND k.column_name = c.column_name)
         FROM information_schema.columns c WHERE c.table_schema = current_schema() AND c.table_name = $1 ORDER BY c.ordinal_position"
    };
    let rows = db.query_all_raw(Statement::from_sql_and_values(db.get_database_backend(), sql, [table.into()])).await?;
    rows.iter()
        .map(|r| {
            Ok(Column {
                name: r.try_get_by_index(0)?,
                kind: r.try_get_by_index(1)?,
                null: r.try_get_by_index(2)?,
                key: r.try_get_by_index(3)?,
            })
        })
        .collect()
}

/// How the tables differ from the code
pub async fn differences(db: &DatabaseConnection) -> Result<Vec<String>> {
    let mut ret = vec![];
    for table in rows::TABLES {
        let real: BTreeSet<_> = columns(db, table).await?.into_iter().map(|c| c.name).collect();
        let code: BTreeSet<_> = rows::columns(table)?.into_iter().map(str::to_owned).collect();
        ret.extend(code.difference(&real).map(|c| format!("{table}.{c} is only in the code")));
        ret.extend(real.difference(&code).map(|c| format!("{table}.{c} is only in the database")));
    }
    Ok(ret)
}

/// The tables with the data. The migrations and the tenants stay
fn data_tables() -> Vec<&'static str> {
    rows::TABLES.iter().copied().filter(|t| *t != "perftracker_tenant").collect()
}

fn flush_sql() -> Vec<String> {
    let tables = data_tables();
    if !is_sqlite() {
        let list: Vec<_> = tables.iter().map(|t| format!("\"{t}\"")).collect();
        return vec![format!("TRUNCATE {} RESTART IDENTITY;", list.join(", "))];
    }
    let names: Vec<_> = tables.iter().map(|t| format!("'{t}'")).collect();
    let mut ret: Vec<_> = tables.iter().map(|t| format!("DELETE FROM \"{t}\";")).collect();
    ret.push(format!("UPDATE \"sqlite_sequence\" SET \"seq\" = 0 WHERE \"name\" IN ({});", names.join(", ")));
    ret
}

pub fn print_flush() -> Result<()> {
    println!("BEGIN;\n{}\nCOMMIT;", flush_sql().join("\n"));
    Ok(())
}

pub async fn flush(site: &Site, args: &Flush) -> Result<()> {
    let place = match &site.place {
        Place::Postgres { host, dbname, .. } => format!("'{dbname}' on {host}"),
        Place::Sqlite(path) => format!("'{}'", path.display()),
    };
    let question = format!(
        "You have requested a flush of the database.\nThis will IRREVERSIBLY DESTROY all data currently in the database {place},\nand return each \
         table to an empty state.\nAre you sure you want to do this?"
    );
    confirm(args.noinput, &question)?;
    let db = site.locked().await?;
    let tx = db.begin().await?;
    for sql in flush_sql() {
        tx.execute_unprepared(&sql).await?;
    }
    // The migrations have added it
    tx.execute_unprepared(
        "INSERT INTO perftracker_projectmodel (name, description, nav_prio, nav_visible) \
         VALUES ('Default project', 'Default PerfTracker project', 100, true)",
    )
    .await?;
    tx.commit().await?;
    migrations::create_permissions(&db).await
}

/// The next id of each table is after the last one
fn sequences<'a>(tables: impl Iterator<Item = &'a str>) -> Vec<String> {
    if is_sqlite() {
        return vec![]; // SQLite does it by itself
    }
    tables
        .filter(|t| rows::columns(t).is_ok_and(|c| c.contains(&"id")) && *t != "perftracker_tenant")
        .map(|t| {
            format!(
                "SELECT setval(pg_get_serial_sequence('\"{t}\"','id'), coalesce(max(\"id\"), 1), max(\"id\") IS NOT null) FROM \"{t}\";"
            )
        })
        .collect()
}

pub fn print_sequences(args: &Apps) -> Result<()> {
    let mut tables = vec![];
    for app in &args.apps {
        let models: Vec<_> = schema::models().iter().filter(|m| m.app == *app).collect();
        if models.is_empty() {
            bail!("No installed app with label '{app}'.");
        }
        for m in models {
            tables.push(m.table.as_str());
            tables.extend(m.many.iter().map(|many| many.table.as_str()));
        }
    }
    let sql = sequences(tables.into_iter());
    if sql.is_empty() {
        println!("No sequences found.");
    } else {
        println!("BEGIN;\n{}\nCOMMIT;", sql.join("\n"));
    }
    Ok(())
}

pub async fn reset_sequences(site: &Site) -> Result<()> {
    let sql = sequences(rows::TABLES.iter().copied());
    if !sql.is_empty() {
        site.raw().await?.execute_unprepared(&sql.join("\n")).await?;
    }
    Ok(())
}

fn rust_type(kind: &str) -> &'static str {
    match kind.split('(').next().unwrap_or("").trim() {
        "integer" => "i32",
        "smallint" | "smallint unsigned" => "i16",
        "bigint" => "i64",
        "boolean" | "bool" => "bool",
        "double precision" | "real" => "f64",
        "timestamp with time zone" | "datetime" => "crate::dbtypes::Time",
        "uuid" | "char" => "crate::dbtypes::Uuid",
        "json" | "jsonb" => "Json",
        "bytea" | "blob" => "Vec<u8>",
        _ => "String",
    }
}

pub async fn inspect(site: &Site, args: &Inspect) -> Result<()> {
    let db = site.raw().await?;
    let all = table_names(&db).await?;
    if let Some(name) = args.tables.iter().find(|t| !all.contains(t)) {
        bail!("The table '{name}' doesn't exist");
    }
    println!("// Written by 'inspectdb'. Check the types, and put it to entity.rs");
    for table in all.iter().filter(|t| args.tables.is_empty() || args.tables.contains(t)) {
        let columns = columns(&db, table).await?;
        let has_tenant = columns.iter().any(|c| c.name == "tenant_id");
        let scope = if has_tenant { "tenant_col = \"tenant_id\", no_resource, no_owner, no_type" } else { "unrestricted" };
        let mut fields = String::new();
        for c in &columns {
            if c.key {
                fields += "        #[sea_orm(primary_key)]\n";
            }
            let kind = if c.name == "tenant_id" { "Uuid" } else { rust_type(&c.kind) };
            let kind = if c.null && !c.key { format!("Option<{kind}>") } else { kind.to_owned() };
            let name = if ["type", "ref", "use", "match", "mod", "fn"].contains(&c.name.as_str()) {
                format!("r#{}", c.name)
            } else {
                c.name.clone()
            };
            _ = writeln!(fields, "        pub {name}: {kind},");
        }
        println!(
            "\npub mod {table} {{
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = \"{table}\")]
    #[secure({scope})]
    pub struct Model {{
{fields}    }}

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {{}}

    impl ActiveModelBehavior for ActiveModel {{}}
}}"
        );
    }
    Ok(())
}

pub fn shell(site: &Site, args: &Shell) -> Result<()> {
    let mut command = match &site.place {
        Place::Sqlite(path) => {
            let mut c = std::process::Command::new("sqlite3");
            c.arg(path);
            c
        }
        Place::Postgres { host, port, user, password, dbname } => {
            let mut c = std::process::Command::new("psql");
            // Other users of the computer can see the arguments of a process, but not its variables
            c.env("PGPASSWORD", password).args(["-h", host, "-p", &port.to_string(), "-U", user, dbname]);
            c
        }
    };
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.args(&args.args).status().with_context(|| format!("can't start '{name}', is it installed?"))?;
    if !status.success() {
        bail!("'{name}' has failed: {status}");
    }
    Ok(())
}
