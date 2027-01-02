use std::path::PathBuf;

use pt_bench_core::models::RunSpec;
use pt_bench_sdk::PtBenchError;
use serde::Deserialize;

/// The section `pt-bench` of the configuration of the server. A request can never go over these limits
#[derive(Debug, Clone, Deserialize, toolkit_macros::ExpandVars)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// False: the gear has no routes, and nothing can start a run
    pub enabled: bool,
    /// The files of the storage and file tests go to a new folder inside of this one. Empty: the temporary folder of the system
    #[expand_vars]
    pub work_dir: String,
    /// The longest measurement, in seconds
    pub max_seconds: f64,
    pub max_iterations: u32,
    /// The largest number of workers of a test
    pub max_workers: u32,
    /// The largest size of the files of the storage tests, in bytes
    pub max_storage_bytes: u64,
    /// The longest listening to the background noise, in seconds
    pub max_noise_seconds: f64,
    /// The longest wait for a quiet environment, in seconds
    pub max_wait_quiet_seconds: f64,
    /// How many runs can wait for the one that measures
    pub max_queued_runs: usize,
    /// How many ended runs stay in the memory with their reports
    pub kept_runs: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            work_dir: String::new(),
            max_seconds: 60.0,
            max_iterations: 10,
            max_workers: 256,
            max_storage_bytes: 16 << 30,
            max_noise_seconds: 60.0,
            max_wait_quiet_seconds: 600.0,
            max_queued_runs: 4,
            kept_runs: 20,
        }
    }
}

impl Config {
    pub fn work_dir(&self) -> Option<PathBuf> {
        Some(self.work_dir.trim()).filter(|dir| !dir.is_empty()).map(PathBuf::from)
    }

    /// Does the request stay inside of the limits of the server?
    pub fn check(&self, spec: &RunSpec) -> Result<(), PtBenchError> {
        let over = |what: &str, value: f64, limit: f64| {
            Err(PtBenchError::Invalid(format!("'{what}' is {value}, and this server allows up to {limit}")))
        };
        if spec.seconds > self.max_seconds {
            return over("seconds", spec.seconds, self.max_seconds);
        }
        if spec.iterations > self.max_iterations {
            return over("iterations", f64::from(spec.iterations), f64::from(self.max_iterations));
        }
        if let Some(workers) = spec.workers.iter().chain(&spec.storage_workers).find(|workers| **workers > self.max_workers) {
            return over("workers", f64::from(*workers), f64::from(self.max_workers));
        }
        if spec.storage_bytes > self.max_storage_bytes {
            return over("storage_bytes", spec.storage_bytes as f64, self.max_storage_bytes as f64);
        }
        if spec.noise_seconds > self.max_noise_seconds {
            return over("noise_seconds", spec.noise_seconds, self.max_noise_seconds);
        }
        if spec.wait_quiet_seconds > self.max_wait_quiet_seconds {
            return over("wait_quiet_seconds", spec.wait_quiet_seconds, self.max_wait_quiet_seconds);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_run_is_inside_of_the_default_limits() {
        assert!(Config::default().check(&RunSpec::default()).is_ok());
        assert_eq!(Config::default().work_dir(), None);
        assert_eq!(Config { work_dir: " /data ".into(), ..Config::default() }.work_dir(), Some(PathBuf::from("/data")));
    }

    #[test]
    fn a_request_cannot_go_over_a_limit() {
        let config = Config { max_seconds: 10.0, max_workers: 8, max_storage_bytes: 1 << 30, ..Config::default() };
        let refused =
            |spec: RunSpec| matches!(config.check(&spec), Err(PtBenchError::Invalid(text)) if text.contains("this server allows"));
        assert!(refused(RunSpec { seconds: 11.0, ..RunSpec::default() }));
        assert!(refused(RunSpec { iterations: 11, ..RunSpec::default() }));
        assert!(refused(RunSpec { workers: vec![1, 9], ..RunSpec::default() }));
        assert!(refused(RunSpec { storage_workers: vec![64], ..RunSpec::default() }));
        assert!(refused(RunSpec { storage_bytes: 2 << 30, ..RunSpec::default() }));
        assert!(refused(RunSpec { noise_seconds: 61.0, ..RunSpec::default() }));
        assert!(refused(RunSpec { wait_quiet_seconds: 601.0, ..RunSpec::default() }));
        assert!(config.check(&RunSpec { seconds: 10.0, workers: vec![8], storage_bytes: 1 << 30, ..RunSpec::default() }).is_ok());
    }
}
