//! The target 'environment': the computer, the virtual machine or the container where the program runs, with its operating
//! system
pub mod cpu;
mod memory;
mod os;
mod storage;

use crate::target::{Group, Scaling, Target};

pub struct EnvironmentTarget;

impl Target for EnvironmentTarget {
    fn id(&self) -> &'static str {
        pt_bench_sdk::models::DEFAULT_TARGET
    }

    fn title(&self) -> &'static str {
        "the computer, virtual machine or container, and its operating system"
    }

    fn groups(&self) -> Vec<Group> {
        vec![
            Group { id: "cpu", title: "CPU", scaling: Scaling::Cpus, warmup_sec: 0.3, tests: cpu::tests() },
            Group { id: "memory", title: "Memory", scaling: Scaling::Cpus, warmup_sec: 0.3, tests: memory::tests() },
            Group { id: "os", title: "Operating system", scaling: Scaling::Cpus, warmup_sec: 0.3, tests: os::tests() },
            // The first seconds of I/O are often faster or slower than the rest: caches of the device, a journal that fills
            Group { id: "storage", title: "Storage", scaling: Scaling::Queue, warmup_sec: 2.0, tests: storage::tests() },
        ]
    }
}
