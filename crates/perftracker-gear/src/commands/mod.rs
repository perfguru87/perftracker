//! The commands of the server. They have the names, the arguments and the messages of `manage.py` of PerfTracker 0.5
mod database;
mod fixtures;
mod make;
mod migrate;
mod users;

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use serde_json::Value;
use toolkit_db::secure::{AccessScope, DbConn};
use toolkit_security::constants::DEFAULT_TENANT_ID;

use crate::app::Config;
use crate::connect::Site;
use crate::db::Q;
use crate::{artifact, py};

pub use fixtures::load as load_fixtures;
pub use migrate::before_server;

#[derive(Subcommand)]
#[command(rename_all = "snake_case")]
pub enum Command {
    /// Applies the migrations, or reverts them: `migrate perftracker 0067`, `migrate perftracker zero`
    Migrate(migrate::Migrate),
    /// Shows all migrations, and which of them are applied
    Showmigrations(migrate::Show),
    /// Prints the SQL of a migration
    Sqlmigrate(migrate::Sql),
    /// Writes a migration for the changes of models.json
    Makemigrations(make::MakeMigrations),
    /// Creates a user with all permissions
    Createsuperuser(users::CreateSuperuser),
    /// Changes the password of a user
    Changepassword(users::ChangePassword),
    /// Deletes the expired sessions
    Clearsessions,
    /// Deletes the content types of the models that do not exist any more
    RemoveStaleContenttypes(users::RemoveStale),
    /// Writes the data of the database as JSON
    Dumpdata(fixtures::Dump),
    /// Reads the files that dumpdata wrote, also the ones of PerfTracker 0.5
    Loaddata(fixtures::Load),
    /// Deletes all data, and keeps the tables
    Flush(database::Flush),
    /// Prints the SQL of flush
    Sqlflush,
    /// Prints the SQL that sets the next ids of the tables
    Sqlsequencereset(database::Apps),
    /// Prints the entities (Rust) for the tables of the database
    Inspectdb(database::Inspect),
    /// Opens the console of the database, psql or sqlite3
    Dbshell(database::Shell),
    /// The tables for the cache of Django. This server keeps its cache in the memory
    Createcachetable,
    /// Checks the settings, and with --database also the tables
    Check(Check),
    /// Prints the settings that differ from the default ones
    Diffsettings(DiffSettings),
    /// Copies the static files to the folder `static_root`, for a web server
    Collectstatic(CollectStatic),
    /// Prints where a static file is
    Findstatic(FindStatic),
    /// Deletes the logs of the tests that are older than their time to live (90 days by default). The server also does it by
    /// itself when new logs come
    PtArtifactsGc(ArtifactsGc),
    #[command(hide = true)]
    Shell(Other),
    #[command(hide = true)]
    Test(Other),
    #[command(hide = true)]
    Sendtestemail(Other),
    #[command(hide = true)]
    Makemessages(Other),
    #[command(hide = true)]
    Compilemessages(Other),
    #[command(hide = true)]
    Squashmigrations(Other),
    #[command(hide = true)]
    Optimizemigration(Other),
    #[command(hide = true)]
    Startapp(Other),
    #[command(hide = true)]
    Startproject(Other),
}

#[derive(clap::Args)]
pub struct Other {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
    _args: Vec<String>,
}

#[derive(clap::Args)]
pub struct Check {
    /// Also checks the settings that matter for a public server
    #[arg(long)]
    deploy: bool,
    /// Also connects to the database
    #[arg(long)]
    database: bool,
}

#[derive(clap::Args)]
pub struct DiffSettings {
    /// Also shows the settings with the default values
    #[arg(long)]
    all: bool,
}

#[derive(clap::Args)]
pub struct CollectStatic {
    /// Does not ask anything
    #[arg(long, visible_alias = "no-input")]
    noinput: bool,
    /// Deletes the other files of the folder first
    #[arg(short, long)]
    clear: bool,
    /// Only says what would be done
    #[arg(short = 'n', long)]
    dry_run: bool,
}

#[derive(clap::Args)]
pub struct FindStatic {
    #[arg(required = true)]
    files: Vec<String>,
}

#[derive(clap::Args)]
pub struct ArtifactsGc {
    /// Deletes all expired artifacts, not only the logs of the tests
    #[arg(long)]
    all: bool,
}

/// `all` is the whole configuration of the process
pub async fn run(command: Command, all: &Value) -> Result<()> {
    let instead = match command {
        Command::Shell(_) => Some("There is no Python here. Use 'dbshell' for SQL, or the REST API: /api/docs"),
        Command::Test(_) => Some("The tests are in the repository: make test, cargo test"),
        Command::Sendtestemail(_) => Some("This server sends no emails"),
        Command::Makemessages(_) | Command::Compilemessages(_) => Some("PerfTracker has no translations"),
        Command::Squashmigrations(_) | Command::Optimizemigration(_) => {
            Some("The migrations are SQL files in crates/perftracker-gear/migrations, edit them by hand")
        }
        Command::Startapp(_) | Command::Startproject(_) => Some("It makes Python files. Use 'cargo new' for a new crate"),
        _ => None,
    };
    if let Some(text) = instead {
        bail!("{text}");
    }
    if let Command::Makemigrations(args) = &command {
        return make::make_migrations(args).await; // it needs no database
    }
    let site = Site::new(all.clone())?;
    match command {
        Command::Migrate(args) => migrate::migrate(&site, args).await,
        Command::Showmigrations(args) => migrate::show(&site, args).await,
        Command::Sqlmigrate(args) => migrate::sql(&args),
        Command::Createsuperuser(args) => users::create_superuser(&site, args).await,
        Command::Changepassword(args) => users::change_password(&site, args).await,
        Command::Clearsessions => users::clear_sessions(&site).await,
        Command::RemoveStaleContenttypes(args) => users::remove_stale(&site, &args).await,
        Command::Dumpdata(args) => fixtures::dump(&site, args).await,
        Command::Loaddata(args) => fixtures::load(&site, &args.files).await,
        Command::Flush(args) => database::flush(&site, &args).await,
        Command::Sqlflush => database::print_flush(),
        Command::Sqlsequencereset(args) => database::print_sequences(&args),
        Command::Inspectdb(args) => database::inspect(&site, &args).await,
        Command::Dbshell(args) => database::shell(&site, &args),
        Command::Createcachetable => {
            println!("Nothing to do: the cache is in the memory of the server");
            Ok(())
        }
        Command::Check(args) => check(&site, &args).await,
        Command::Diffsettings(args) => diff_settings(&site.config, args.all),
        Command::Collectstatic(args) => collect_static(&site.config, &args),
        Command::Findstatic(args) => find_static(&site.config, &args.files),
        Command::PtArtifactsGc(args) => artifacts_gc(&site, args.all).await,
        _ => bail!("the command is unknown"),
    }
}

/// The commands see the rows of all tenants. New rows belong to the default one
fn everything<'a>(conn: &'a DbConn<'a>, scope: &'a AccessScope) -> Q<'a, DbConn<'a>> {
    Q { run: conn, scope, tenant: DEFAULT_TENANT_ID }
}

fn ask(question: &str) -> Result<String> {
    print!("{question}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line)? == 0 {
        bail!("Operation cancelled.");
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Asks if nobody has said `--noinput`
fn confirm(noinput: bool, question: &str) -> Result<()> {
    if noinput {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        bail!("There is no terminal to ask for a confirmation, use --noinput");
    }
    if ask(&format!("{question}\n\nType 'yes' to continue, or 'no' to cancel: "))? != "yes" {
        bail!("Operation cancelled.");
    }
    Ok(())
}

async fn check(site: &Site, args: &Check) -> Result<()> {
    let config = &site.config;
    let mut errors = vec![];
    let mut warnings = vec![];
    if config.secret_key.is_empty() {
        errors.push("The setting 'secret_key' (SECRET_KEY) must not be empty".to_owned());
    }
    if !Path::new(&config.static_dir).join("js/pt_new.js").is_file() {
        errors.push(format!("The folder 'static_dir' (STATIC_DIR) has no static files: {}", config.static_dir));
    }
    if let Some((re, _)) = &config.env_node_display_name_re
        && let Err(e) = regex::Regex::new(re)
    {
        errors.push(format!("The setting 'env_node_display_name_re' is wrong: {e}"));
    }
    if !config.artifacts_dir.is_empty() && !Path::new(&config.artifacts_dir).is_dir() {
        warnings.push(format!("The folder 'artifacts_dir' (ARTIFACTS_DIR) doesn't exist: {}", config.artifacts_dir));
    }
    errors.extend(config.ldap.problem());
    if args.deploy {
        if config.ldap.is_on() && !config.ldap.is_encrypted() {
            warnings.push(
                "The passwords go to the directory without encryption: use ldaps:// in AUTH_LDAP_SERVER_URI, or AUTH_LDAP_START_TLS=true"
                    .into(),
            );
        }
        if config.secret_key.len() < 50 {
            warnings.push("The setting 'secret_key' (SECRET_KEY) has less than 50 characters".into());
        }
        if crate::security::list(&config.allowed_hosts).iter().any(|h| h == "*") {
            warnings.push("ALLOWED_HOSTS allows any host".into());
        }
    }
    if args.database {
        let db = site.raw().await?;
        let pending = crate::migrations::plan(&crate::migrations::applied(&db).await?, &crate::migrations::Target::Latest).len();
        if pending > 0 {
            errors.push(format!("{pending} migrations are not applied, run 'migrate'"));
        } else {
            errors.extend(database::differences(&db).await?);
        }
    }
    for (kind, list) in [("ERRORS", &errors), ("WARNINGS", &warnings)] {
        if !list.is_empty() {
            eprintln!("{kind}:\n{}\n", list.join("\n"));
        }
    }
    let count = errors.len() + warnings.len();
    if !errors.is_empty() {
        bail!("System check identified {count} issue{}", if count == 1 { "" } else { "s" });
    }
    println!("System check identified {} issues.", if count == 0 { "no".into() } else { count.to_string() });
    Ok(())
}

fn diff_settings(config: &Config, all: bool) -> Result<()> {
    let mut current = serde_json::to_value(config)?;
    let default = serde_json::to_value(Config::default())?;
    if !config.secret_key.is_empty() {
        current["secret_key"] = "********".into();
    }
    if !config.ldap.bind_password.is_empty() {
        current["ldap"]["bind_password"] = "********".into();
    }
    for (key, value) in current.as_object().context("the settings must be a map")? {
        let same = default.get(key) == Some(value);
        if all || !same {
            println!("{key} = {value}{}", if all && !same { "  ###" } else { "" });
        }
    }
    Ok(())
}

fn files_of(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut ret = vec![];
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).with_context(|| format!("can't read {}", dir.display()))? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                dirs.push(entry.path());
            } else {
                ret.push(entry.path());
            }
        }
    }
    ret.sort();
    Ok(ret)
}

fn collect_static(config: &Config, args: &CollectStatic) -> Result<()> {
    if config.static_root.is_empty() {
        bail!("Set 'static_root' (STATIC_ROOT), the folder for the static files");
    }
    let (from, to) = (Path::new(&config.static_dir), Path::new(&config.static_root));
    let files = files_of(from)?;
    if to.exists() && from.canonicalize()? == to.canonicalize()? {
        bail!("'static_root' is the same folder as 'static_dir'");
    }
    if args.clear && to.exists() {
        confirm(args.noinput || args.dry_run, &format!("This will DELETE ALL FILES in '{}'!\nAre you sure?", to.display()))?;
        for file in files_of(to)? {
            if args.dry_run {
                println!("Pretending to delete '{}'", file.display());
            } else {
                std::fs::remove_file(file)?;
            }
        }
    }
    let (mut copied, mut same) = (0, 0);
    for file in files {
        let target = to.join(file.strip_prefix(from)?);
        let (old, new) = (std::fs::metadata(&target), std::fs::metadata(&file)?);
        if old.is_ok_and(|old| old.len() == new.len() && matches!((old.modified(), new.modified()), (Ok(a), Ok(b)) if a >= b)) {
            same += 1;
            continue;
        }
        copied += 1;
        if args.dry_run {
            println!("Pretending to copy '{}'", file.display());
            continue;
        }
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // The web server must never see a half of a file
        let part = target.with_extension("part");
        std::fs::write(&part, std::fs::read(&file)?)
            .and_then(|()| std::fs::rename(&part, &target))
            .with_context(|| format!("can't write {}", target.display()))?;
    }
    let s = if copied == 1 { "" } else { "s" };
    let unmodified = if same > 0 { format!(", {same} unmodified") } else { String::new() };
    println!("\n{copied} static file{s} copied to '{}'{unmodified}.", to.display());
    Ok(())
}

fn find_static(config: &Config, files: &[String]) -> Result<()> {
    let mut missing = vec![];
    for name in files {
        let path = Path::new(&config.static_dir).join(name);
        if path.exists() {
            println!("Found '{name}' here:\n  {}", std::path::absolute(path)?.display());
        } else {
            missing.push(format!("No matching file found for '{name}'."));
        }
    }
    if !missing.is_empty() {
        bail!("{}", missing.join("\n"));
    }
    Ok(())
}

async fn artifacts_gc(site: &Site, all: bool) -> Result<()> {
    if site.config.artifacts_dir.is_empty() {
        bail!("Artifacts management is not configured, set the 'artifacts_dir' setting (ARTIFACTS_DIR)");
    }
    let (db, scope) = (site.secure().await?, AccessScope::allow_all());
    let conn = db.conn()?;
    let count = artifact::delete_expired(everything(&conn, &scope), Path::new(&site.config.artifacts_dir), !all, None).await?;
    println!("deleted {count} expired artifacts");
    Ok(())
}

/// For the messages: a time of the database in the time zone of the server
fn show_time(time: &py::Time) -> String {
    py::local(time).format("%Y-%m-%d %H:%M:%S").to_string()
}
