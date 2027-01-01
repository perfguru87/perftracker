//! pt-bench: measures the environment where it runs
use std::process::ExitCode;

use clap::Parser;
use mimalloc::MiMalloc;

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

/// The benchmark of PerfTracker. Without a command it runs all tests of the environment and prints the report
#[derive(Parser)]
#[command(name = "pt-bench", version = pt_bench_cli::short_version())]
struct Cli {
    #[command(flatten)]
    bench: pt_bench_cli::BenchArgs,
}

fn main() -> ExitCode {
    pt_bench_cli::main(Cli::parse().bench)
}
