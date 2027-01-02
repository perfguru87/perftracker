//! The engine of pt-bench.
//!
//! A *target* is what can be measured: the environment now, a database or a REST API server later. It has *groups* of
//! *tests*. A test prepares a *task*, and `harness` runs the task with a number of workers for a fixed time and counts its
//! work. `runner` goes through the plan of a run and builds the report, so a new target needs only its tests.
//!
//! Nothing here prints or uses the network: the CLI and the gear get the events of a run and the report.
mod data;
mod environment;
mod error;
mod harness;
pub mod noise;
pub mod render;
mod runner;
mod score;
mod sys;
mod system;
mod target;
mod version;
mod workload;

pub use error::BenchError;
pub use pt_bench_sdk::models;
pub use runner::{Cancel, Event, Observer, RunOptions, Silent, check, plan_size, run};
pub use system::environment;
pub use target::catalog;
pub use version::{BENCHMARK_VERSION, version};
