use anyhow::{Result, bail};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::Value;

use crate::connect::Site;
use crate::dbtypes::{Time, is_sqlite};
use crate::migrations::{self, Migration, Target};

#[derive(clap::Args)]
pub struct Migrate {
    app: Option<String>,
    /// The beginning of the name is enough. All later migrations are reverted. `zero` reverts all of the app
    migration: Option<String>,
    /// Only marks the migrations as applied or not applied
    #[arg(long)]
    fake: bool,
    /// Only shows what would be done
    #[arg(long)]
    plan: bool,
    /// Fails if some migrations are not applied, and applies nothing
    #[arg(long)]
    check: bool,
    #[arg(long, visible_alias = "no-input", hide = true)]
    noinput: bool,
}

#[derive(clap::Args)]
pub struct Show {
    apps: Vec<String>,
    /// The migrations by apps, this is the default
    #[arg(short, long, conflicts_with = "plan")]
    list: bool,
    /// The migrations in the order of the application
    #[arg(short, long)]
    plan: bool,
    /// Also shows the times and the dependencies
    #[arg(short = 'd', long)]
    details: bool,
}

#[derive(clap::Args)]
pub struct Sql {
    app: String,
    migration: String,
    /// The SQL that reverts it
    #[arg(long)]
    backwards: bool,
}

fn check_app(app: &str) -> Result<()> {
    if !migrations::apps().contains(&app) {
        bail!("No installed app with label '{app}'.");
    }
    Ok(())
}

pub async fn migrate(site: &Site, args: Migrate) -> Result<()> {
    let target = match (args.app, args.migration) {
        (None, _) => Target::Latest,
        (Some(app), name) => {
            check_app(&app)?;
            match name.as_deref() {
                None => Target::App(app),
                Some("zero") => Target::Zero(app),
                Some(name) => Target::Migration(migrations::find(&app, name)?),
            }
        }
    };
    let db = site.locked().await?;
    let plan = migrations::plan(&migrations::applied(&db).await?, &target);
    if args.plan || args.check {
        println!("Planned operations:");
        for (m, up) in &plan {
            println!("{}.{}{}", m.app, m.name, if *up { "" } else { " (revert)" });
        }
        if plan.is_empty() {
            println!("  No planned migration operations.");
        }
        if args.check && !plan.is_empty() {
            bail!("{} migrations are not applied", plan.len());
        }
        return Ok(());
    }
    println!("Operations to perform:");
    match &target {
        Target::Latest => println!("  Apply all migrations: {}", migrations::apps().join(", ")),
        Target::App(app) => println!("  Apply all migrations: {app}"),
        Target::Zero(app) => println!("  Unapply all migrations: {app}"),
        Target::Migration(m) => println!("  Target specific migration: {}, from {}", m.name, m.app),
    }
    println!("Running migrations:");
    if plan.is_empty() {
        println!("  No migrations to apply.");
    }
    migrations::run(&db, &plan, args.fake, &mut |line| println!("{line}")).await?;
    migrations::create_permissions(&db).await
}

/// Several servers can start at the same time: the first one changes the tables, the others wait for it
pub async fn before_server(all: &Value) -> Result<()> {
    let site = Site::new(all.clone())?;
    let db = site.locked().await?;
    let applied = migrations::applied(&db).await?;
    let known: Vec<_> = migrations::all().iter().map(Migration::key).collect();
    let apps = migrations::apps();
    for (app, name) in &applied {
        if apps.contains(&app.as_str()) && !known.contains(&(app, name)) {
            eprintln!("WARNING: the database has the migration {app}.{name}, which this version does not know. Update the server");
        }
    }
    let plan = migrations::plan(&applied, &Target::Latest);
    if !plan.is_empty() {
        migrations::run(&db, &plan, false, &mut |line| println!("{line}")).await?;
        migrations::create_permissions(&db).await?;
    }
    db.close().await?;
    Ok(())
}

pub async fn show(site: &Site, args: Show) -> Result<()> {
    for app in &args.apps {
        check_app(app)?;
    }
    let db = site.raw().await?;
    let done = migrations::applied(&db).await?;
    let is_done = |m: &Migration| done.contains(&(m.app.to_owned(), m.name.to_owned()));
    let mut times = std::collections::HashMap::new();
    if args.details && !done.is_empty() {
        let sql = Statement::from_string(db.get_database_backend(), "SELECT app, name, applied FROM django_migrations");
        for row in db.query_all_raw(sql).await? {
            let key: (String, String) = (row.try_get_by_index(0)?, row.try_get_by_index(1)?);
            times.insert(key, row.try_get_by_index::<Time>(2)?);
        }
    }
    let wanted = |app: &str| args.apps.is_empty() || args.apps.iter().any(|a| a == app);
    if args.plan {
        for m in migrations::all().iter().filter(|m| wanted(m.app)) {
            let depends: Vec<_> = m.depends.iter().map(|(app, name)| format!("{app}.{name}")).collect();
            let depends = if args.details && !depends.is_empty() { format!(" ... ({})", depends.join(", ")) } else { String::new() };
            println!("[{}]  {}.{}{depends}", if is_done(m) { "X" } else { " " }, m.app, m.name);
        }
        return Ok(());
    }
    for app in migrations::apps().into_iter().filter(|a| wanted(a)) {
        println!("{app}");
        for m in migrations::all().iter().filter(|m| m.app == app) {
            let time = times.get(&(m.app.to_owned(), m.name.to_owned()));
            let time = time.map_or_else(String::new, |t| format!(" (applied at {})", super::show_time(t)));
            println!(" [{}] {}{time}", if is_done(m) { "X" } else { " " }, m.name);
        }
    }
    Ok(())
}

pub fn sql(args: &Sql) -> Result<()> {
    check_app(&args.app)?;
    let m = migrations::find(&args.app, &args.migration)?;
    let backend = if is_sqlite() { DbBackend::Sqlite } else { DbBackend::Postgres };
    match m.sql(backend, !args.backwards) {
        Some(sql) => println!("BEGIN;\n{}\nCOMMIT;", sql.trim()),
        None => bail!("Migration {}.{} can't be reverted", m.app, m.name),
    }
    Ok(())
}
