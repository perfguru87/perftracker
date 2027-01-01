//! The types of the API. The REST API sends them as JSON with the same names
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The target that is measured when a request names none
pub const DEFAULT_TARGET: &str = "environment";

/// An implementation of an algorithm. Its version is fixed, so two builds of one benchmark version do the same work
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Algorithm {
    /// What it does: 'gzip', 'rsa'
    pub name: String,
    /// The crate that does it
    pub implementation: String,
    pub version: String,
}

/// What exactly measures
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct VersionInfo {
    pub name: String,
    /// The version of the program
    pub version: String,
    /// The version of the benchmark. It changes only when the tests, their data or the scores change: the results of one
    /// benchmark version can be compared
    pub benchmark: String,
    /// What it was built for, like `x86_64-unknown-linux-gnu`
    pub target: String,
    /// The compiler
    pub rustc: String,
    /// 'release', or 'debug': the results of a debug build mean nothing
    pub profile: String,
    pub algorithms: Vec<Algorithm>,
}

/// A test of the list
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct TestInfo {
    pub id: String,
    pub title: String,
    /// The unit of the score, higher is better
    pub unit: String,
    /// Its weight in the geometric mean of the group. 0: the test is only shown
    pub weight: f64,
    /// The score that counts as 1.00 in the geometric mean
    pub nominal: f64,
    /// Can it run on this computer?
    pub supported: bool,
    /// Why not, or what is special
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Tests that measure one thing
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct GroupInfo {
    pub id: String,
    pub title: String,
    /// The numbers of workers of a run that sets none
    pub default_workers: Vec<u32>,
    /// What a worker is: a thread, a queue of requests
    pub worker_title: String,
    pub tests: Vec<TestInfo>,
}

/// Something that can be measured: an environment, later a database or a server
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct TargetInfo {
    pub id: String,
    pub title: String,
    pub groups: Vec<GroupInfo>,
}

/// Everything that this pt-bench can measure
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Catalog {
    pub targets: Vec<TargetInfo>,
}

fn default_target() -> String {
    DEFAULT_TARGET.to_owned()
}

fn default_seconds() -> f64 {
    5.0
}

fn default_iterations() -> u32 {
    1
}

fn default_storage_bytes() -> u64 {
    2 << 30
}

/// What to run. Everything has a default, so `{}` is the complete benchmark of the environment
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct RunSpec {
    #[serde(default = "default_target")]
    pub target: String,
    /// Only these groups. Empty: all
    #[serde(default)]
    pub groups: Vec<String>,
    /// Only these tests. Empty: all of the selected groups
    #[serde(default)]
    pub tests: Vec<String>,
    /// Not these tests
    #[serde(default)]
    pub skip_tests: Vec<String>,
    /// The numbers of workers of the CPU, memory and OS tests. Empty: 1 and 32
    #[serde(default)]
    pub workers: Vec<u32>,
    /// The numbers of workers of the storage tests. Empty: 1 and 32
    #[serde(default)]
    pub storage_workers: Vec<u32>,
    /// How long one measurement takes
    #[serde(default = "default_seconds")]
    pub seconds: f64,
    /// How many times a measurement is repeated. The score is the mean
    #[serde(default = "default_iterations")]
    pub iterations: u32,
    /// How long to listen to the background noise before the tests. 0: do not listen
    #[serde(default = "default_seconds")]
    pub noise_seconds: f64,
    /// Wait up to this time until the environment is quiet. 0: start anyway
    #[serde(default)]
    pub wait_quiet_seconds: f64,
    /// The size of all files of the storage tests together
    #[serde(default = "default_storage_bytes")]
    pub storage_bytes: u64,
}

impl Default for RunSpec {
    fn default() -> Self {
        Self {
            target: default_target(),
            groups: vec![],
            tests: vec![],
            skip_tests: vec![],
            workers: vec![],
            storage_workers: vec![],
            seconds: default_seconds(),
            iterations: default_iterations(),
            noise_seconds: default_seconds(),
            wait_quiet_seconds: 0.0,
            storage_bytes: default_storage_bytes(),
        }
    }
}

/// Where the tests run
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Environment {
    pub hostname: String,
    /// The name and the version of the operating system
    pub os: String,
    pub kernel: String,
    /// The architecture of the CPU
    pub arch: String,
    pub cpu_model: String,
    /// The CPUs that this process may use
    pub cpus: u32,
    pub cpus_logical: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus_physical: Option<u32>,
    pub memory_bytes: u64,
    pub memory_available_bytes: u64,
    pub swap_bytes: u64,
    /// The hypervisor, if the computer is a virtual machine
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtualization: Option<String>,
    /// 'docker', 'kubernetes' and so on, if it is a container
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// The folder of the files of the tests
    pub work_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_dir_filesystem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_dir_free_bytes: Option<u64>,
}

/// What the other programs did in one interval
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct NoiseSample {
    /// The length of the interval
    pub seconds: f64,
    /// The used part of all CPUs
    pub cpu_busy_pct: f64,
    pub disk_read_bytes_per_sec: f64,
    pub disk_write_bytes_per_sec: f64,
}

/// A process that used the CPU while pt-bench listened
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct ProcessLoad {
    pub name: String,
    pub pid: u32,
    /// Of one CPU: 200 is two busy CPUs
    pub cpu_pct: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NoiseVerdict {
    /// Nothing disturbs the tests
    Quiet,
    /// Something runs. The results can be a little lower
    Noisy,
    /// The environment is in use. The results are not about it alone
    Busy,
}

impl NoiseVerdict {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Noisy => "noisy",
            Self::Busy => "busy",
        }
    }
}

/// What pt-bench heard before the tests
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct NoiseReport {
    pub seconds: f64,
    pub samples: Vec<NoiseSample>,
    pub cpu_busy_pct: f64,
    pub disk_read_bytes_per_sec: f64,
    pub disk_write_bytes_per_sec: f64,
    /// Of 1, 5 and 15 minutes. Windows has none
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_average: Option<Vec<f64>>,
    /// How much the time of one fixed piece of work varies, in percent of its shortest time. It shows the noise that the
    /// counters of the system do not see, like a neighbor of a virtual machine
    pub cpu_jitter_pct: f64,
    pub top_processes: Vec<ProcessLoad>,
    pub verdict: NoiseVerdict,
    /// Why the verdict is not 'quiet'
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Failed,
    /// It cannot run here: the reason is in the message
    Skipped,
}

/// The result of a test with one number of workers
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Measurement {
    pub workers: u32,
    pub status: Status,
    /// The mean of the samples, in the unit of the test
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// The score of every iteration
    #[serde(default)]
    pub samples: Vec<f64>,
    /// The largest distance of a sample from the mean, in percent. Only with several iterations
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviation_pct: Option<f64>,
    /// The measured time of all iterations
    pub duration_sec: f64,
    pub started_at: String,
    pub finished_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The results of a test
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct TestReport {
    pub id: String,
    pub title: String,
    pub unit: String,
    pub weight: f64,
    pub nominal: f64,
    /// What the test really used, when it depends on the computer: the size of a buffer and so on
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// One for every number of workers
    pub results: Vec<Measurement>,
}

/// The weighted geometric mean of the scores of a group, each divided by its nominal score
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct GeoMean {
    pub workers: u32,
    /// Nothing if a test with a weight has no score: the mean of the rest cannot be compared
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// The results of a group
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct GroupReport {
    pub id: String,
    pub title: String,
    pub worker_title: String,
    pub workers: Vec<u32>,
    pub tests: Vec<TestReport>,
    /// One for every number of workers. Empty if only some tests of the group were selected
    pub geomeans: Vec<GeoMean>,
    /// Why the group did not run
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

/// Everything about a run
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Report {
    pub version: VersionInfo,
    pub spec: RunSpec,
    pub target: String,
    pub environment: Environment,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<NoiseReport>,
    pub groups: Vec<GroupReport>,
    /// What makes the results less trustworthy
    pub warnings: Vec<String>,
    pub started_at: String,
    pub finished_at: String,
    pub duration_sec: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Another run has to end first
    Queued,
    Running,
    Finished,
    Failed,
    Cancelled,
}

impl RunState {
    /// Does it change no more?
    #[must_use]
    pub const fn is_final(self) -> bool {
        matches!(self, Self::Finished | Self::Failed | Self::Cancelled)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// How far a run is
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Progress {
    /// The measurements that are done
    pub done: u32,
    pub total: u32,
    /// What runs now
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

/// A run of the benchmark inside of a server
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct Run {
    pub id: String,
    pub state: RunState,
    pub spec: RunSpec,
    pub progress: Progress,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When the run is finished. A list of runs has no reports
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
}

/// How long to listen to the background noise
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct NoiseRequest {
    #[serde(default = "default_seconds")]
    pub seconds: f64,
}

impl Default for NoiseRequest {
    fn default() -> Self {
        Self { seconds: default_seconds() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_request_is_the_default_run() {
        let spec: RunSpec = serde_json::from_str("{}").unwrap();
        assert_eq!(spec, RunSpec::default());
        assert_eq!(spec.target, DEFAULT_TARGET);
        assert!(spec.seconds > 0.0 && spec.iterations == 1);
    }

    #[test]
    fn the_states_have_stable_names() {
        assert_eq!(serde_json::to_string(&RunState::Cancelled).unwrap(), "\"cancelled\"");
        assert_eq!(serde_json::to_string(&NoiseVerdict::Quiet).unwrap(), "\"quiet\"");
        assert!(RunState::Failed.is_final() && !RunState::Queued.is_final());
    }
}
