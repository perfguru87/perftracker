//! PerfTracker on top of gears-rust
mod registered_gears;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use mimalloc::MiMalloc;
use perftracker::{commands, connect};
use toolkit::bootstrap::{AppConfig, run_server};

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

/// The server of PerfTracker and its commands
#[derive(Parser)]
#[command(name = "perftracker-server", version)]
struct Cli {
    /// The configuration file (YAML), `config/perftracker.yaml` by default. The variables `APP__...` override it
    #[arg(short, long, env = "PERFTRACKER_CONFIG")]
    config: Option<PathBuf>,
    /// Listens on this port instead of the one from the configuration
    #[arg(short, long)]
    port: Option<u16>,
    /// Uses this file of `SQLite` instead of the database from the configuration, like the variable `DATABASE_FILE`
    #[arg(long, value_name = "FILE")]
    sqlite: Option<PathBuf>,
    /// -v: debug messages, -vv: all messages
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Updates the tables and starts the server, this is the default
    Run,
    /// The same, on another address: 8000, 0.0.0.0:8000
    Runserver { addrport: Option<String> },
    /// Starts the server with a new temporary database, which has the data of the fixtures
    Testserver {
        #[arg(required = true)]
        fixtures: Vec<String>,
        #[arg(long)]
        addrport: Option<String>,
    },
    /// Prints the configuration and exits. It has the secrets
    PrintConfig,
    /// Measures this computer with the benchmark pt-bench, without the server: bench --help
    Bench(Box<pt_bench_cli::BenchArgs>),
    #[command(flatten)]
    Manage(commands::Command),
}

/// `addr` is a port, or an address with a port
fn set_address(config: &mut AppConfig, addr: &str) -> Result<()> {
    let gateway = config.gears.entry("api-gateway".into()).or_insert_with(|| serde_json::json!({}));
    let addr = if addr.contains(':') {
        addr.to_owned()
    } else {
        addr.parse::<u16>().with_context(|| format!("'{addr}' is not a valid port number or address:port pair."))?;
        let old = gateway.pointer("/config/bind_addr").and_then(|a| a.as_str()).unwrap_or("127.0.0.1:0");
        let host = old.rsplit_once(':').context("the 'bind_addr' of api-gateway has no port")?.0;
        format!("{host}:{addr}")
    };
    let gateway = gateway.as_object_mut().context("the settings of api-gateway must be a map")?;
    let settings = gateway.entry("config").or_insert_with(|| serde_json::json!({}));
    settings.as_object_mut().context("the config of api-gateway must be a map")?.insert("bind_addr".into(), addr.into());
    Ok(())
}

async fn serve(config: AppConfig) -> Result<()> {
    commands::before_server(&serde_json::to_value(&config)?).await?;
    run_server(config).await
}

/// One CPU gives one thread by default. With several ones a long request does not stop the others: the system shares the CPU
const MIN_THREADS: usize = 4;

fn main() -> Result<ExitCode> {
    let mut cli = Cli::parse();
    // The benchmark needs no configuration, no database and no runtime: their threads would be noise for it
    if let Some(Command::Bench(args)) = cli.command.take_if(|command| matches!(command, Command::Bench(_))) {
        return Ok(pt_bench_cli::main(*args));
    }
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        runtime.worker_threads(std::thread::available_parallelism().map_or(1, usize::from).max(MIN_THREADS));
    }
    runtime.enable_all().build()?.block_on(run(cli))?;
    Ok(ExitCode::SUCCESS)
}

async fn run(cli: Cli) -> Result<()> {
    let path = cli.config.or_else(|| Some(PathBuf::from("config/perftracker.yaml")).filter(|p| p.is_file()));
    let mut config = AppConfig::load_or_default(path.as_ref())?;
    config.apply_cli_overrides(cli.verbose);
    if let Some(port) = cli.port {
        set_address(&mut config, &port.to_string())?;
    }
    let command = cli.command.unwrap_or(Command::Run);
    if !matches!(command, Command::Testserver { .. }) {
        connect::apply_env(&mut config.gears, cli.sqlite)?;
    }
    match command {
        Command::Run => serve(config).await,
        Command::Runserver { addrport } => {
            if let Some(addr) = addrport {
                set_address(&mut config, &addr)?;
            }
            serve(config).await
        }
        Command::Testserver { fixtures, addrport } => {
            if let Some(addr) = addrport {
                set_address(&mut config, &addr)?;
            }
            let dir = tempfile::tempdir()?;
            connect::apply_env(&mut config.gears, Some(dir.path().join("test.sqlite3")))?;
            let all = serde_json::to_value(&config)?;
            commands::before_server(&all).await?;
            commands::load_fixtures(&connect::Site::new(all)?, &fixtures).await?;
            run_server(config).await
        }
        Command::PrintConfig => {
            println!("{}", config.to_yaml()?);
            Ok(())
        }
        Command::Bench(_) => unreachable!("main has run the benchmark"),
        Command::Manage(command) => commands::run(command, &serde_json::to_value(&config)?).await,
    }
}
