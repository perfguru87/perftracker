//! The addresses of the REST API
pub const BASE: &str = "/pt-bench/v1";
pub const VERSION: &str = "/pt-bench/v1/version";
pub const CATALOG: &str = "/pt-bench/v1/catalog";
pub const ENVIRONMENT: &str = "/pt-bench/v1/environment";
pub const NOISE: &str = "/pt-bench/v1/noise";
pub const RUNS: &str = "/pt-bench/v1/runs";

#[must_use]
pub fn run(id: &str) -> String {
    format!("{RUNS}/{id}")
}

/// The report as a text, like the program prints it
#[must_use]
pub fn run_report(id: &str) -> String {
    format!("{RUNS}/{id}/report")
}

#[must_use]
pub fn run_cancel(id: &str) -> String {
    format!("{RUNS}/{id}/cancel")
}
