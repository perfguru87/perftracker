//! The command line of pt-bench. The program `pt-bench` is only this, and `perftracker-server bench` is the same
mod args;
mod live;
mod remote;
mod upload;

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use pt_bench_core::models::{Catalog, Environment, NoiseReport, Report, VersionInfo};
use pt_bench_core::render::{csv, perftracker, text};
use pt_bench_core::{BenchError, Cancel, RunOptions, Silent};
use pt_bench_sdk::PtBenchClient;

pub use args::{BenchArgs, Command, Format};

/// For `--version`
#[must_use]
pub fn short_version() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        let version = pt_bench_core::version();
        format!("{} (benchmark {})", version.version, version.benchmark)
    })
}

/// Runs the command, prints its error, and gives the exit code of the program: 0, 1 for an error, 130 for a cancelled run
#[must_use]
pub fn main(args: BenchArgs) -> ExitCode {
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.downcast_ref::<BenchError>().is_some_and(|e| matches!(e, BenchError::Cancelled)) => {
            eprintln!("pt-bench: the run was cancelled");
            ExitCode::from(130)
        }
        Err(error) => {
            eprintln!("pt-bench: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Where a command gets its answers: this computer, or a server
enum Source {
    Local,
    Remote(Arc<dyn PtBenchClient>),
}

/// Waits for the calls of a server. The program has no other use for an async runtime
fn wait<T>(call: impl Future<Output = Result<T, pt_bench_sdk::PtBenchError>>) -> Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    Ok(runtime.block_on(call)?)
}

impl Source {
    fn of(args: &BenchArgs) -> Result<Self> {
        match &args.server {
            None => Ok(Self::Local),
            Some(url) => Ok(Self::Remote(Arc::new(pt_bench_sdk::RestClient::new(url, args.token.clone())?))),
        }
    }

    fn version(&self) -> Result<VersionInfo> {
        match self {
            Self::Local => Ok(pt_bench_core::version()),
            Self::Remote(client) => wait(client.version()),
        }
    }

    fn catalog(&self) -> Result<Catalog> {
        match self {
            Self::Local => Ok(pt_bench_core::catalog()),
            Self::Remote(client) => wait(client.catalog()),
        }
    }

    fn environment(&self, args: &BenchArgs) -> Result<Environment> {
        match self {
            Self::Local => Ok(pt_bench_core::environment(&args.dir.clone().unwrap_or_else(std::env::temp_dir))),
            Self::Remote(client) => wait(client.environment()),
        }
    }

    fn noise(&self, seconds: f64, cancel: &Cancel, show: bool) -> Result<NoiseReport> {
        match self {
            Self::Local => {
                if show {
                    print!("{}", text::listening(seconds));
                }
                let report = pt_bench_core::noise::listen(seconds, cancel, &mut |sample| {
                    if show {
                        print!("{}", text::noise_sample(sample));
                        _ = std::io::stdout().flush();
                    }
                })?;
                if show {
                    print!("{}", text::noise_verdict(&report));
                }
                Ok(report)
            }
            Self::Remote(client) => {
                let report = wait(client.listen(pt_bench_sdk::NoiseRequest { seconds }))?;
                if show {
                    print!("{}", text::noise(&report));
                }
                Ok(report)
            }
        }
    }
}

/// Ctrl-C stops the run in a clean way: the tests end and their files are removed. The second Ctrl-C ends the program at once
fn cancel_on_ctrl_c(cancel: &Cancel) {
    let cancel = cancel.clone();
    let watch = move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        runtime.block_on(async {
            if tokio::signal::ctrl_c().await.is_ok() {
                eprintln!("\npt-bench: stopping, the files of the tests are removed");
                cancel.cancel();
                if tokio::signal::ctrl_c().await.is_ok() {
                    std::process::exit(130);
                }
            }
        });
    };
    // Without the thread Ctrl-C ends the program as always
    _ = std::thread::Builder::new().name("pt-bench-signals".into()).spawn(watch);
}

fn json<T: serde::Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

/// The report in the format of the request
fn document(report: &Report, args: &BenchArgs) -> Result<String> {
    Ok(match args.format {
        Format::Text => text::report(report),
        Format::Json => json(report)?,
        Format::Csv => csv::report(report),
        Format::Perftracker => json(&perftracker::job(report, &upload::meta(args)))?,
    })
}

fn execute(args: &BenchArgs) -> Result<()> {
    let source = Source::of(args)?;
    let cancel = Cancel::default();
    if matches!(args.command, None | Some(Command::Run | Command::Noise)) && args.server.is_none() {
        cancel_on_ctrl_c(&cancel);
    }
    let as_json = args.format == Format::Json;
    match args.command.clone().unwrap_or(Command::Run) {
        Command::Version => {
            let version = source.version()?;
            print!("{}", if as_json { json(&version)? } else { text::version_details(&version) });
        }
        Command::List => {
            let catalog = source.catalog()?;
            print!("{}", if as_json { json(&catalog)? } else { text::catalog(&catalog) });
        }
        Command::Info => {
            let environment = source.environment(args)?;
            print!("{}", if as_json { json(&environment)? } else { text::version(&source.version()?) + &text::environment(&environment) });
        }
        Command::Noise => {
            let seconds = if args.no_noise { bail!("'noise' with '--no-noise' has nothing to do") } else { args.spec()?.noise_seconds };
            let report = source.noise(seconds, &cancel, !as_json)?;
            if as_json {
                print!("{}", json(&report)?);
            }
        }
        Command::Run => {
            let spec = args.spec()?;
            pt_bench_core::check(&spec)?;
            // The live view takes the standard output if no document goes there
            let document_to_stdout = args.output.is_none() && args.format != Format::Text;
            let view = live::View::new(args.quiet, document_to_stdout);
            let report = match &source {
                Source::Local => {
                    let options = RunOptions { work_dir: args.dir.clone() };
                    if args.quiet {
                        pt_bench_core::run(&spec, &options, &Silent, &cancel)?
                    } else {
                        pt_bench_core::run(&spec, &options, &view, &cancel)?
                    }
                }
                Source::Remote(client) => {
                    if args.dir.is_some() {
                        view.note("--dir is not used: the configuration of the server says where its files go");
                    }
                    remote::run(client.as_ref(), spec, &view)?
                }
            };
            match &args.output {
                Some(path) => {
                    std::fs::write(path, document(&report, args)?).with_context(|| format!("cannot write {}", path.display()))?;
                    view.note(&format!("The report is in {}", path.display()));
                }
                // Only the live view was the text, and a quiet or a remote run has shown none
                None if args.format != Format::Text || args.quiet || matches!(source, Source::Remote(_)) => {
                    print!("{}", document(&report, args)?)
                }
                None => {}
            }
            if let Some(url) = &args.pt_url {
                let link = upload::send(url, args, &report)?;
                view.note(&format!("The results are in PerfTracker: {link}"));
            }
        }
    }
    Ok(())
}
