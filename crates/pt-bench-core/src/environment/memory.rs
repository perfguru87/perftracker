//! The memory tests: copies of blocks that fit into different caches, and random accesses to a large region
use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::data::Rng;
use crate::environment::cpu::each;
use crate::error::BenchError;
use crate::workload::{Context, GIB, KIB, MIB, Pulse, Task, TestDef, Workload};

pub fn tests() -> Vec<Box<dyn Workload>> {
    vec![
        Box::new(Copy { id: "copy-4k", title: "copy of 4 KiB blocks", size: 4 * KIB, nominal: 20.0 }),
        Box::new(Copy { id: "copy-1m", title: "copy of 1 MiB blocks", size: MIB, nominal: 10.0 }),
        Box::new(Copy { id: "copy-32m", title: "copy of 32 MiB blocks", size: 32 * MIB, nominal: 5.0 }),
        Box::new(RandomAccess),
    ]
}

/// Copies a block to another place. Small blocks stay in the cache of the CPU, large ones go through the memory
struct Copy {
    id: &'static str,
    title: &'static str,
    size: u64,
    nominal: f64,
}

impl Workload for Copy {
    fn def(&self) -> TestDef {
        TestDef { id: self.id, title: self.title, unit: "GiB/s", per: GIB as f64, weight: 1.0, nominal: self.nominal }
    }

    fn prepare(&self, cx: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        cx.need_memory(self.size * 2 * u64::from(workers))?;
        let size = self.size as usize;
        // So many copies between two looks at the clock of the harness: about 256 KiB
        let batch = (256 * KIB as usize / size).max(1);
        Ok(each(workers, move |thread, pulse| {
            let mut from = vec![0_u8; size];
            Rng::new(thread as u64).fill(&mut from);
            let mut to = vec![1_u8; size];
            while pulse.running() {
                for _ in 0..batch {
                    to.copy_from_slice(black_box(&from));
                    black_box(&mut to);
                }
                pulse.add((size * batch) as u64);
            }
            Ok(())
        }))
    }
}

/// Reads and writes single bytes at random places of a region that is much larger than the caches: every access is a miss
/// of the cache and of the TLB
struct RandomAccess;

const REGION: u64 = 512 * MIB;
const SMALLEST_REGION: u64 = 64 * MIB;

struct RandomTask {
    region: Box<[AtomicU8]>,
    workers: usize,
}

impl Task for RandomTask {
    fn threads(&self) -> usize {
        self.workers
    }

    fn run(&self, thread: usize, pulse: &Pulse<'_>) -> Result<(), BenchError> {
        const BATCH: u64 = 4096;
        let mask = self.region.len() as u64 - 1;
        let mut rng = Rng::new(0x7261_6E64_6F6D ^ thread as u64);
        let mut sum = 0_u8;
        while pulse.running() {
            for _ in 0..BATCH {
                let r = rng.next();
                let cell = &self.region[(r & mask) as usize];
                // The threads share the region, so the cells are atomic. A relaxed access is an ordinary read or write
                if r >> 63 == 0 {
                    sum = sum.wrapping_add(cell.load(Ordering::Relaxed));
                } else {
                    cell.store((r >> 32) as u8, Ordering::Relaxed);
                }
            }
            black_box(sum);
            pulse.add(BATCH);
        }
        Ok(())
    }

    fn params(&self) -> BTreeMap<String, String> {
        BTreeMap::from([("region_mib".to_owned(), (self.region.len() as u64 / MIB).to_string())])
    }
}

impl Workload for RandomAccess {
    fn def(&self) -> TestDef {
        TestDef { id: "random-access", title: "random reads and writes in 512 MiB", unit: "M ops/s", per: 1e6, weight: 1.0, nominal: 20.0 }
    }

    fn prepare(&self, cx: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        // A small computer gets a smaller region, the report tells it
        let mut size = REGION;
        while size > SMALLEST_REGION && cx.need_memory(size).is_err() {
            size /= 2;
        }
        cx.need_memory(size)?;
        if size < REGION {
            cx.warn(format!(
                "random-access: only {} MiB of memory instead of {} MiB, the scores are higher than with the full region",
                size / MIB,
                REGION / MIB
            ));
        }
        let mut bytes = vec![0_u8; size as usize];
        // Every page gets its own content: the system can neither share nor compress them
        Rng::new(size).fill(&mut bytes);
        let bytes = Box::into_raw(bytes.into_boxed_slice());
        // SAFETY: AtomicU8 has the size, the alignment and the bit patterns of u8, and the box is not used as bytes anymore
        let region = unsafe { Box::from_raw(bytes as *mut [AtomicU8]) };
        Ok(Box::new(RandomTask { region, workers: workers as usize }))
    }
}
