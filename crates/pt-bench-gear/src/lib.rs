//! The gear `pt-bench`: the benchmark runs inside of the server, and the REST API starts it and gives its reports.
//!
//! A run loads the whole computer, so every route needs a token, the limits of a run and the folder of its files come only
//! from the configuration of the server, and one run measures at a time.
mod client;
mod config;
mod dto;
mod error;
mod gear;
mod handlers;
mod routes;
mod service;

pub use config::Config;
pub use gear::PtBench;
pub use pt_bench_sdk::{PtBenchClient, PtBenchError};
