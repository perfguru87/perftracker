use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::{Args, Subcommand, ValueEnum};
use pt_bench_core::models::RunSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// A report for people
    Text,
    /// The whole report with every sample
    Json,
    /// A line for every result
    Csv,
    /// A job that a PerfTracker server takes
    Perftracker,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Runs the tests and prints the report, this is the default
    Run,
    /// Lists the targets, their groups and tests
    List,
    /// Only listens to the background noise of the environment
    Noise,
    /// Shows the environment
    Info,
    /// Shows the version of the benchmark and of its algorithms
    Version,
}

/// The options of pt-bench
#[derive(Debug, Clone, Args)]
pub struct BenchArgs {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// What to measure
    #[arg(long, global = true, default_value = pt_bench_core::models::DEFAULT_TARGET)]
    pub target: String,
    /// Only these groups: cpu, memory, os, storage
    #[arg(short, long = "group", global = true, value_name = "GROUP", value_delimiter = ',')]
    pub groups: Vec<String>,
    /// Only these tests, see 'list'
    #[arg(short = 'e', long = "test", global = true, value_name = "TEST", value_delimiter = ',')]
    pub tests: Vec<String>,
    /// Not these tests
    #[arg(long = "skip-test", global = true, value_name = "TEST", value_delimiter = ',')]
    pub skip_tests: Vec<String>,
    /// The numbers of workers of the CPU, memory and OS tests [default: 1 and 32]
    #[arg(short, long, global = true, value_name = "N", value_delimiter = ',')]
    pub workers: Vec<u32>,
    /// The numbers of workers of the storage tests [default: 1 and 32]
    #[arg(long, global = true, value_name = "N", value_delimiter = ',')]
    pub storage_workers: Vec<u32>,
    /// The seconds of one measurement [default: 5]
    #[arg(short = 't', long, global = true, value_name = "SEC")]
    pub seconds: Option<f64>,
    /// How many times every measurement is repeated. With more than one the report has the deviations
    #[arg(short, long, global = true, value_name = "N", default_value_t = 1)]
    pub iterations: u32,
    /// A short run to try: 1 second per measurement, 2 seconds of listening, 256 MiB of files. Its scores are less exact
    #[arg(long, global = true)]
    pub quick: bool,

    /// How long to listen to the background noise before the tests [default: 5]
    #[arg(long, global = true, value_name = "SEC")]
    pub noise_seconds: Option<f64>,
    /// Do not listen to the background noise
    #[arg(long, global = true, conflicts_with = "noise_seconds")]
    pub no_noise: bool,
    /// Wait up to so many seconds until the environment is quiet, then start anyway
    #[arg(long, global = true, value_name = "SEC", default_value_t = 0.0)]
    pub wait_quiet: f64,

    /// The folder for the files of the storage and file tests: put it on the storage that you want to measure
    /// [default: the temporary folder of the system]
    #[arg(short, long, global = true, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// The size of all files of the storage tests together, like 512M or 16G [default: 2G]
    #[arg(long, global = true, value_name = "SIZE", value_parser = parse_size)]
    pub storage_size: Option<u64>,

    /// What the standard output gets. With another format than 'text' the progress goes to the standard error
    #[arg(short, long, global = true, value_enum, default_value_t = Format::Text)]
    pub format: Format,
    /// Write the report to this file, in the format of --format
    #[arg(short, long, global = true, value_name = "FILE")]
    pub output: Option<PathBuf>,
    /// Do not show the progress
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Run on this server instead of this computer, through the REST API of its gear 'pt-bench': http://host:8000
    #[arg(long, global = true, value_name = "URL")]
    pub server: Option<String>,
    /// The token for --server and --pt-url
    #[arg(long, global = true, env = "PT_BENCH_TOKEN", hide_env_values = true, value_name = "TOKEN")]
    pub token: Option<String>,

    /// Upload the results to this PerfTracker server: http://host:8000
    #[arg(long, global = true, value_name = "URL")]
    pub pt_url: Option<String>,
    /// The project of PerfTracker that gets the results. It must exist
    #[arg(long, global = true, value_name = "NAME", default_value = "Default project")]
    pub pt_project: String,
    /// The title of the job in PerfTracker [default: 'pt-bench of <host>']
    #[arg(long, global = true, value_name = "TITLE")]
    pub pt_title: Option<String>,
    /// The regression tag of the job in PerfTracker
    #[arg(long, global = true, value_name = "TAG")]
    pub pt_regression_tag: Option<String>,
}

/// '512M', '16G', '4096K', or a number of bytes
fn parse_size(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let (digits, shift) = match text.chars().last().map(|c| c.to_ascii_uppercase()) {
        Some('K') => (&text[..text.len() - 1], 10),
        Some('M') => (&text[..text.len() - 1], 20),
        Some('G') => (&text[..text.len() - 1], 30),
        Some('T') => (&text[..text.len() - 1], 40),
        _ => (text, 0),
    };
    let number: u64 = digits.trim().parse().map_err(|_| format!("'{text}' is not a size like 512M, 16G or 1073741824"))?;
    number.checked_mul(1 << shift).ok_or_else(|| format!("'{text}' is too large"))
}

impl BenchArgs {
    /// The request that the options describe
    pub fn spec(&self) -> Result<RunSpec> {
        let default = RunSpec::default();
        let (seconds, noise, storage) =
            if self.quick { (1.0, 2.0, 256 << 20) } else { (default.seconds, default.noise_seconds, default.storage_bytes) };
        if self.target != default.target && self.server.is_none() && !pt_bench_core::catalog().targets.iter().any(|t| t.id == self.target) {
            bail!("there is no target '{}', see 'list'", self.target);
        }
        Ok(RunSpec {
            target: self.target.clone(),
            groups: self.groups.clone(),
            tests: self.tests.clone(),
            skip_tests: self.skip_tests.clone(),
            workers: self.workers.clone(),
            storage_workers: self.storage_workers.clone(),
            seconds: self.seconds.unwrap_or(seconds),
            iterations: self.iterations,
            noise_seconds: if self.no_noise { 0.0 } else { self.noise_seconds.unwrap_or(noise) },
            wait_quiet_seconds: self.wait_quiet,
            storage_bytes: self.storage_size.unwrap_or(storage),
        })
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        bench: BenchArgs,
    }

    fn parse(line: &str) -> BenchArgs {
        Cli::try_parse_from(std::iter::once("pt-bench").chain(line.split_whitespace())).unwrap_or_else(|e| panic!("{e}")).bench
    }

    #[test]
    fn no_options_are_the_default_run() {
        let args = parse("");
        assert!(args.command.is_none());
        assert_eq!(args.spec().unwrap(), RunSpec::default());
    }

    #[test]
    fn the_options_make_the_request() {
        let spec = parse(
            "-g cpu,memory -e gzip --test md5 --skip-test json -w 1,4,8 --storage-workers 16 -t 2.5 -i 3 --no-noise --storage-size 512M",
        )
        .spec()
        .unwrap();
        assert_eq!(spec.groups, ["cpu", "memory"]);
        assert_eq!((spec.tests, spec.skip_tests), (vec!["gzip".to_owned(), "md5".to_owned()], vec!["json".to_owned()]));
        assert_eq!((spec.workers, spec.storage_workers), (vec![1, 4, 8], vec![16]));
        assert_eq!((spec.seconds, spec.iterations, spec.noise_seconds, spec.storage_bytes), (2.5, 3, 0.0, 512 << 20));
        let quick = parse("--quick").spec().unwrap();
        assert_eq!((quick.seconds, quick.noise_seconds, quick.storage_bytes), (1.0, 2.0, 256 << 20));
        // An explicit option is stronger than --quick
        assert_eq!(parse("--quick -t 3 --wait-quiet 60").spec().unwrap().seconds, 3.0);
    }

    #[test]
    fn the_options_work_before_and_after_a_command() {
        let args = parse("noise --noise-seconds 2 --format json");
        assert!(matches!(args.command, Some(Command::Noise)));
        assert_eq!((args.spec().unwrap().noise_seconds, args.format), (2.0, Format::Json));
        assert!(matches!(parse("--format csv run -o out.csv").output, Some(path) if path.ends_with("out.csv")));
        assert!(Cli::try_parse_from(["pt-bench", "--no-noise", "--noise-seconds", "3"]).is_err());
        assert!(Cli::try_parse_from(["pt-bench", "--target", "moon"]).unwrap().bench.spec().is_err());
    }

    #[test]
    fn a_size_has_a_unit() {
        assert_eq!(parse_size("512M"), Ok(512 << 20));
        assert_eq!(parse_size("16g"), Ok(16 << 30));
        assert_eq!(parse_size("4096K"), Ok(4096 << 10));
        assert_eq!(parse_size("1048576"), Ok(1 << 20));
        assert!(parse_size("big").is_err() && parse_size("").is_err() && parse_size("99999999999T").is_err());
    }
}
