//! What can be measured. A new target is a new implementation of `Target` in the list of `targets`
use pt_bench_sdk::models::{Catalog, GroupInfo, RunSpec, TargetInfo};

use crate::workload::{self, Workload};

/// How the numbers of workers of a group are chosen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scaling {
    /// The work needs the CPU: 1 worker, and one for every CPU. `workers` of the request
    Cpus,
    /// The work waits for a device: 1 worker, and a queue of requests. `storage_workers` of the request
    Queue,
}

/// The workers of a queue when the request has none
const QUEUE: u32 = 32;
/// The workers of the tests of the CPU, the memory and the system, next to one worker
const MANY: u32 = 32;

impl Scaling {
    /// The same numbers on every computer, so two reports have the same columns. A computer with fewer CPUs shows with
    /// them what it does under more work than it has CPUs
    pub fn default_workers(self, _cpus: u32) -> Vec<u32> {
        let many = match self {
            Self::Cpus => MANY,
            Self::Queue => QUEUE,
        };
        vec![1, many]
    }

    /// The numbers of the request, without repeats, or the default ones
    pub fn workers(self, spec: &RunSpec, cpus: u32) -> Vec<u32> {
        let asked = match self {
            Self::Cpus => &spec.workers,
            Self::Queue => &spec.storage_workers,
        };
        let mut workers = vec![];
        for n in asked {
            if !workers.contains(n) {
                workers.push(*n);
            }
        }
        if workers.is_empty() { self.default_workers(cpus) } else { workers }
    }

    pub const fn worker_title(self) -> &'static str {
        match self {
            Self::Cpus => "thread",
            Self::Queue => "I/O thread",
        }
    }
}

pub struct Group {
    pub id: &'static str,
    pub title: &'static str,
    pub scaling: Scaling,
    /// A task runs so long before its measurement begins, but not longer than the measurement
    pub warmup_sec: f64,
    pub tests: Vec<Box<dyn Workload>>,
}

pub trait Target: Send + Sync {
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn groups(&self) -> Vec<Group>;
}

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(crate::environment::EnvironmentTarget)]
}

/// The CPUs that this process may use
pub fn cpus() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

/// Everything that can be measured here
#[must_use]
pub fn catalog() -> Catalog {
    let cpus = cpus();
    let group = |group: &Group| GroupInfo {
        id: group.id.into(),
        title: group.title.into(),
        default_workers: group.scaling.default_workers(cpus),
        worker_title: group.scaling.worker_title().into(),
        tests: group.tests.iter().map(|t| workload::info(t.as_ref())).collect(),
    };
    let target = |target: &dyn Target| TargetInfo {
        id: target.id().into(),
        title: target.title().into(),
        groups: target.groups().iter().map(group).collect(),
    };
    Catalog { targets: targets().iter().map(|t| target(t.as_ref())).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_has_the_groups_of_the_environment() {
        let catalog = catalog();
        let environment = &catalog.targets[0];
        assert_eq!(environment.id, "environment");
        let groups: Vec<&str> = environment.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(groups, ["cpu", "memory", "os", "storage"]);
        let mut ids: Vec<&str> = environment.groups.iter().flat_map(|g| &g.tests).map(|t| t.id.as_str()).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "a test id must be unique in its target");
        for test in environment.groups.iter().flat_map(|g| &g.tests) {
            assert!(test.nominal > 0.0 && test.weight >= 0.0 && !test.unit.is_empty(), "{test:?}");
            // A test that cannot run everywhere must not be in the mean
            assert!(test.supported || test.weight == 0.0, "{test:?}");
        }
    }

    #[test]
    fn the_workers_come_from_the_request() {
        let mut spec = RunSpec::default();
        // The same on a small and on a large computer
        assert_eq!(Scaling::Cpus.workers(&spec, 8), [1, 32]);
        assert_eq!(Scaling::Cpus.workers(&spec, 1), [1, 32]);
        assert_eq!(Scaling::Queue.workers(&spec, 8), [1, 32]);
        spec.workers = vec![2, 4, 2];
        spec.storage_workers = vec![16];
        assert_eq!(Scaling::Cpus.workers(&spec, 8), [2, 4]);
        assert_eq!(Scaling::Queue.workers(&spec, 8), [16]);
    }
}
