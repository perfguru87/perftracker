//! What a test is for the engine
use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use pt_bench_sdk::models::{Environment, RunSpec, TestInfo};

use crate::error::BenchError;
use crate::runner::Cancel;

pub const KIB: u64 = 1 << 10;
pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;

/// The fixed facts of a test
#[derive(Debug, Clone, Copy)]
pub struct TestDef {
    pub id: &'static str,
    pub title: &'static str,
    /// The unit of the score
    pub unit: &'static str,
    /// How many counted pieces of work make one unit: 1048576 if the task counts bytes and the unit is MiB/s
    pub per: f64,
    /// The weight in the geometric mean of the group. 0 for a test that cannot run everywhere: every computer must have
    /// the same tests in its mean
    pub weight: f64,
    /// The score of one worker that counts as 1.00 in the geometric mean. It is a round number of the size that a server
    /// of the 2020s gives, so the scores of different units get a similar scale. It never follows a real computer
    pub nominal: f64,
}

/// A test. It only prepares the work, `harness` runs it
pub trait Workload: Send + Sync {
    fn def(&self) -> TestDef;

    /// Why the test cannot run on this computer at all
    fn unsupported(&self) -> Option<String> {
        None
    }

    /// Builds everything that the workers need. Its time is not measured
    fn prepare(&self, cx: &Context<'_>, workers: u32) -> Result<Box<dyn Task>, BenchError>;
}

pub fn info(test: &dyn Workload) -> TestInfo {
    let def = test.def();
    let note = test.unsupported();
    TestInfo {
        id: def.id.into(),
        title: def.title.into(),
        unit: def.unit.into(),
        weight: def.weight,
        nominal: def.nominal,
        supported: note.is_none(),
        note,
    }
}

/// The prepared work of a test with one number of workers
pub trait Task: Send + Sync {
    /// How many threads run it. A worker of a ping-pong test is two threads
    fn threads(&self) -> usize;

    /// The loop of one thread. It works while `pulse.running()`, and counts what it has done with `pulse.add()` at least
    /// every few milliseconds: the harness reads the counters while the threads run
    fn run(&self, thread: usize, pulse: &Pulse<'_>) -> Result<(), BenchError>;

    /// After a measurement, not measured: a test that writes files makes them durable here
    fn settle(&self) -> Result<(), BenchError> {
        Ok(())
    }

    /// What the task really uses, when it depends on the computer
    fn params(&self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
}

/// The counter of a thread on a cache line of its own, so the threads do not disturb each other
#[repr(align(128))]
#[derive(Default)]
pub struct Slot(pub AtomicU64);

/// What a thread of a task gets from the harness
pub struct Pulse<'a> {
    pub(crate) running: &'a AtomicBool,
    pub(crate) slot: &'a Slot,
}

impl Pulse<'_> {
    /// False when the time is over
    #[inline]
    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Counts `n` pieces of work
    #[inline]
    pub fn add(&self, n: u64) {
        self.slot.0.fetch_add(n, Ordering::Relaxed);
    }
}

/// What the tests of a group share, like the files of the storage tests. It lives as long as the group runs
#[derive(Default)]
pub struct Shared(Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>);

impl Shared {
    /// The value of this type. `create` makes it at the first call
    pub fn get_or_create<T: Any + Send + Sync>(&self, create: impl FnOnce() -> Result<T, BenchError>) -> Result<Arc<T>, BenchError> {
        let mut values = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = values.get(&TypeId::of::<T>()).and_then(|v| v.clone().downcast::<T>().ok()) {
            return Ok(found);
        }
        let value = Arc::new(create()?);
        values.insert(TypeId::of::<T>(), value.clone());
        Ok(value)
    }
}

/// What a test knows about the run
pub struct Context<'a> {
    pub spec: &'a RunSpec,
    pub environment: &'a Environment,
    /// A folder of this run. It is removed at the end
    pub work_dir: &'a Path,
    /// The largest number of workers that the group gets in this run
    pub max_workers: u32,
    pub shared: &'a Shared,
    pub cancel: &'a Cancel,
    pub(crate) warnings: &'a Mutex<Vec<String>>,
}

impl Context<'_> {
    /// Tells the reader of the report that a result is less trustworthy. The same text is kept once
    pub fn warn(&self, text: String) {
        let mut warnings = self.warnings.lock().unwrap_or_else(PoisonError::into_inner);
        if !warnings.contains(&text) {
            warnings.push(text);
        }
    }

    /// A test may take the half of the free memory, the rest is for the system
    pub fn need_memory(&self, bytes: u64) -> Result<(), BenchError> {
        let free = self.environment.memory_available_bytes;
        if free > 0 && bytes > free / 2 {
            return Err(BenchError::Unsupported(format!(
                "it needs {} MiB of memory, and {} MiB are free: a test may take the half",
                bytes / MIB,
                free / MIB
            )));
        }
        Ok(())
    }
}

/// The state of every thread, made in `prepare`. A thread takes its own at the start, and drops it at its end: a dropped pipe
/// or socket wakes the other side
pub struct Seats<T>(Vec<Mutex<Option<T>>>);

impl<T> Seats<T> {
    pub fn new(states: impl IntoIterator<Item = T>) -> Self {
        Self(states.into_iter().map(|s| Mutex::new(Some(s))).collect())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn take(&self, thread: usize) -> Result<Seat<'_, T>, BenchError> {
        let seat = self.0.get(thread).ok_or_else(|| BenchError::Failed(format!("there is no thread {thread}")))?;
        let state = seat.lock().unwrap_or_else(PoisonError::into_inner).take();
        let state = state.ok_or_else(|| BenchError::Failed(format!("the thread {thread} runs twice")))?;
        Ok(Seat { state: Some(state), home: seat, keep: true })
    }
}

/// The state of a thread while it runs. It goes back at the end, for the next iteration
pub struct Seat<'a, T> {
    state: Option<T>,
    home: &'a Mutex<Option<T>>,
    keep: bool,
}

impl<T> Seat<'_, T> {
    /// The state is used up: the next iteration cannot run with it
    pub fn spend(&mut self) {
        self.keep = false;
    }
}

impl<T> std::ops::Deref for Seat<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.state.as_ref().expect("the state is there until the drop")
    }
}

impl<T> std::ops::DerefMut for Seat<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.state.as_mut().expect("the state is there until the drop")
    }
}

impl<T> Drop for Seat<'_, T> {
    fn drop(&mut self) {
        let state = self.state.take();
        if self.keep && !std::thread::panicking() {
            *self.home.lock().unwrap_or_else(PoisonError::into_inner) = state;
        }
    }
}
