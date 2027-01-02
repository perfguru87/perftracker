//! The storage tests: random and sequential reads and writes of files, past the cache of the system, and writes that wait
//! until the data is durable.
//!
//! The group makes its files once. Every worker has files of its own; with fewer workers than files a worker uses several.
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::data::Rng;
use crate::error::BenchError;
use crate::sys::{self, AlignedBuf};
use crate::workload::{Context, KIB, MIB, Pulse, Task, TestDef, Workload};

pub fn tests() -> Vec<Box<dyn Workload>> {
    use Kind::{RandomRead, RandomWrite, SequentialRead, SequentialWrite, SyncWrite};
    let test = |id, title, unit, per, weight, nominal, kind| -> Box<dyn Workload> {
        Box::new(Io { def: TestDef { id, title, unit, per, weight, nominal }, kind })
    };
    vec![
        test("random-read", "random reads of 4 KiB", "ops/s", 1.0, 1.0, 5000.0, RandomRead),
        test("sequential-read", "sequential reads of 1 MiB", "MiB/s", MIB as f64, 0.5, 500.0, SequentialRead),
        test("random-write", "random writes of 4 KiB", "ops/s", 1.0, 1.0, 5000.0, RandomWrite),
        // Storage that maps the blocks on its own, like thin volumes and SSDs, can be slower after the random writes
        test("sequential-reread", "sequential reads after random writes", "MiB/s", MIB as f64, 0.5, 500.0, SequentialRead),
        test("sequential-write", "sequential writes of 1 MiB", "MiB/s", MIB as f64, 0.5, 500.0, SequentialWrite),
        test("sync-write", "writes of 4 KiB, each made durable", "syncs/s", 1.0, 1.0, 500.0, SyncWrite),
    ]
}

/// The smallest file that a worker can use
const SMALLEST_FILE: u64 = 4 * MIB;
const SMALL_BLOCK: usize = 4 * KIB as usize;
const LARGE_BLOCK: usize = MIB as usize;

/// The files of the group
pub struct StorageFiles {
    dir: PathBuf,
    paths: Vec<PathBuf>,
    file_bytes: u64,
}

impl StorageFiles {
    /// Writes `count` files that have `total` bytes together. Their content does not repeat, so storage that compresses or
    /// deduplicates has real work
    pub fn create(cx: &Context<'_>, count: u32, total: u64) -> Result<Self, BenchError> {
        let file_bytes = total / u64::from(count) / MIB * MIB;
        if file_bytes < SMALLEST_FILE {
            return Err(BenchError::Unsupported(format!(
                "{count} workers need files of at least {} MiB together, the run has {} MiB",
                u64::from(count) * SMALLEST_FILE / MIB,
                total / MIB
            )));
        }
        if let Some(free) = cx.environment.work_dir_free_bytes.filter(|free| *free < file_bytes * u64::from(count) + 64 * MIB) {
            return Err(BenchError::Unsupported(format!(
                "the files need {} MiB, and {} has {} MiB free",
                file_bytes * u64::from(count) / MIB,
                cx.environment.work_dir,
                free / MIB
            )));
        }
        let dir = cx.work_dir.join("storage");
        std::fs::create_dir_all(&dir)?;
        // The files are removed if something fails on the way
        let mut files = Self { dir, paths: vec![], file_bytes };
        let mut rng = Rng::new(0x73_746F_7261_6765);
        let mut block = AlignedBuf::new(LARGE_BLOCK);
        for n in 0..count {
            let path = files.dir.join(format!("data-{n}"));
            File::create(&path)?;
            files.paths.push(path.clone());
            // Written past the cache of the system, where it can be: a file that stays in the cache is read from the memory
            let (file, _) = sys::open_direct(&path)?;
            for at in 0..file_bytes / MIB {
                if cx.cancel.is_cancelled() {
                    return Err(BenchError::Cancelled);
                }
                rng.fill(&mut block);
                sys::write_at(&file, &block, at * MIB)?;
            }
            file.sync_all()?;
        }
        Ok(files)
    }
}

impl Drop for StorageFiles {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    RandomRead,
    RandomWrite,
    SequentialRead,
    SequentialWrite,
    SyncWrite,
}

struct Io {
    def: TestDef,
    kind: Kind,
}

struct IoTask {
    kind: Kind,
    files: Arc<StorageFiles>,
    workers: usize,
    direct: bool,
}

impl IoTask {
    fn open(path: &Path) -> Result<(File, bool), BenchError> {
        sys::open_direct(path).map_err(|e| BenchError::failed(&format!("cannot open {}", path.display()), e))
    }
}

impl Task for IoTask {
    fn threads(&self) -> usize {
        self.workers
    }

    fn run(&self, thread: usize, pulse: &Pulse<'_>) -> Result<(), BenchError> {
        // The files of this worker
        let mut files = vec![];
        for path in self.files.paths.iter().skip(thread).step_by(self.workers) {
            files.push(Self::open(path)?.0);
        }
        let failed = |e: std::io::Error| BenchError::failed("the I/O of a storage test", e);
        let block = if matches!(self.kind, Kind::SequentialRead | Kind::SequentialWrite) { LARGE_BLOCK } else { SMALL_BLOCK };
        let blocks = self.files.file_bytes / block as u64;
        let mut rng = Rng::new(0x69_6F ^ thread as u64);
        let mut buf = AlignedBuf::new(block);
        rng.fill(&mut buf);
        let (mut file, mut at) = (0, 0_u64);
        while pulse.running() {
            match self.kind {
                Kind::RandomRead | Kind::RandomWrite => {
                    let file = &files[rng.below(files.len() as u64) as usize];
                    let offset = rng.below(blocks) * block as u64;
                    if self.kind == Kind::RandomRead {
                        sys::read_at(file, &mut buf, offset).map_err(failed)?;
                    } else {
                        // Every write has other bytes
                        buf[..8].copy_from_slice(&rng.next().to_le_bytes());
                        sys::write_at(file, &buf, offset).map_err(failed)?;
                    }
                    pulse.add(1);
                }
                Kind::SequentialRead | Kind::SequentialWrite | Kind::SyncWrite => {
                    if at == blocks {
                        (file, at) = ((file + 1) % files.len(), 0);
                    }
                    let offset = at * block as u64;
                    at += 1;
                    match self.kind {
                        Kind::SequentialRead => sys::read_at(&files[file], &mut buf, offset).map_err(failed)?,
                        _ => {
                            buf[..8].copy_from_slice(&rng.next().to_le_bytes());
                            sys::write_at(&files[file], &buf, offset).map_err(failed)?;
                        }
                    }
                    if self.kind == Kind::SyncWrite {
                        files[file].sync_data().map_err(failed)?;
                        pulse.add(1);
                    } else {
                        pulse.add(block as u64);
                    }
                }
            }
        }
        Ok(())
    }

    /// The written data goes to the storage before the next test begins
    fn settle(&self) -> Result<(), BenchError> {
        if matches!(self.kind, Kind::RandomWrite | Kind::SequentialWrite) {
            for path in &self.files.paths {
                File::open(path)?.sync_all()?;
            }
        }
        Ok(())
    }

    fn params(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("files".to_owned(), self.files.paths.len().to_string()),
            ("file_mib".to_owned(), (self.files.file_bytes / MIB).to_string()),
            ("direct_io".to_owned(), if self.direct { "yes" } else { "no" }.to_owned()),
        ])
    }
}

impl Workload for Io {
    fn def(&self) -> TestDef {
        self.def
    }

    fn prepare(&self, cx: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError> {
        let files = cx.shared.get_or_create(|| StorageFiles::create(cx, cx.max_workers, cx.spec.storage_bytes))?;
        let direct = IoTask::open(&files.paths[0])?.1;
        if !direct {
            cx.warn(format!(
                "storage: {} cannot be used past the cache of the system, so the tests measure the memory too",
                cx.environment.work_dir
            ));
        }
        Ok(Box::new(IoTask { kind: self.kind, files, workers: workers as usize, direct }))
    }
}
