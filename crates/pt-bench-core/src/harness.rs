//! Runs a task for a fixed time and counts its work.
//!
//! The threads count what they do in counters of their own. The harness reads the counters at the begin and at the end of the
//! measured time, while all threads still work: so a thread that starts or stops a little later than the others changes
//! nothing, and no thread measures time.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::error::BenchError;
use crate::runner::Cancel;
use crate::workload::{Pulse, Slot, Task};

/// How often the harness looks whether the run is cancelled or a thread has failed
const TICK: Duration = Duration::from_millis(20);

/// The threads of a task have deep calls in some algorithms
const STACK: usize = 4 << 20;

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// The task runs so long before the measurement begins
    pub warmup: Duration,
    pub measure: Duration,
}

/// The counted work of a second, and the measured time
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    pub per_sec: f64,
    pub seconds: f64,
}

struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = self.changed.wait(open).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }
}

pub fn measure(task: &dyn Task, timing: Timing, cancel: &Cancel) -> Result<Rate, BenchError> {
    let threads = task.threads();
    let running = AtomicBool::new(true);
    let slots: Vec<Slot> = (0..threads).map(|_| Slot::default()).collect();
    let gate = Gate { open: Mutex::new(false), changed: Condvar::new() };
    let alive = AtomicUsize::new(threads);
    let failure: Mutex<Option<BenchError>> = Mutex::new(None);
    let fail = |error: BenchError| {
        failure.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(error);
        running.store(false, Ordering::Relaxed);
    };
    let total = || slots.iter().map(|s| s.0.load(Ordering::Relaxed)).sum::<u64>();
    // Sleeps, false if the measurement has to end before the time
    let sleep = |time: Duration| {
        let end = Instant::now() + time;
        loop {
            if cancel.is_cancelled() || !running.load(Ordering::Relaxed) || alive.load(Ordering::Relaxed) == 0 {
                return false;
            }
            let now = Instant::now();
            if now >= end {
                return true;
            }
            std::thread::sleep(TICK.min(end - now));
        }
    };

    let mut rate = None;
    std::thread::scope(|scope| {
        let (gate, running, alive, fail) = (&gate, &running, &alive, &fail);
        for (thread, slot) in slots.iter().enumerate() {
            let work = move || {
                gate.wait();
                let pulse = Pulse { running, slot };
                match catch_unwind(AssertUnwindSafe(|| task.run(thread, &pulse))) {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => fail(error),
                    Err(_) => fail(BenchError::Failed(format!("the thread {thread} of the test panicked"))),
                }
                alive.fetch_sub(1, Ordering::Relaxed);
            };
            let spawned = std::thread::Builder::new().name(format!("pt-bench-{thread}")).stack_size(STACK).spawn_scoped(scope, work);
            if let Err(error) = spawned {
                alive.fetch_sub(threads - thread, Ordering::Relaxed);
                fail(BenchError::failed(&format!("cannot start the thread {thread} of {threads}"), error));
                break;
            }
        }
        gate.open();
        if sleep(timing.warmup) {
            let (count, begin) = (total(), Instant::now());
            let complete = sleep(timing.measure);
            let (count, seconds) = (total() - count, begin.elapsed().as_secs_f64());
            if complete && seconds > 0.0 {
                rate = Some(Rate { per_sec: count as f64 / seconds, seconds });
            }
        }
        running.store(false, Ordering::Relaxed);
    });

    if let Some(error) = failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
        return Err(error);
    }
    if cancel.is_cancelled() {
        return Err(BenchError::Cancelled);
    }
    rate.ok_or_else(|| BenchError::Failed("the threads of the test ended before the time".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ticker {
        threads: usize,
        fail_in: Option<usize>,
    }

    impl Task for Ticker {
        fn threads(&self) -> usize {
            self.threads
        }

        fn run(&self, thread: usize, pulse: &Pulse<'_>) -> Result<(), BenchError> {
            if self.fail_in == Some(thread) {
                return Err(BenchError::Failed("broken".into()));
            }
            while pulse.running() {
                std::thread::sleep(Duration::from_millis(1));
                pulse.add(1);
            }
            Ok(())
        }
    }

    fn timing() -> Timing {
        Timing { warmup: Duration::from_millis(20), measure: Duration::from_millis(200) }
    }

    #[test]
    fn it_counts_the_work_of_all_threads() {
        let rate = measure(&Ticker { threads: 4, fail_in: None }, timing(), &Cancel::default()).unwrap();
        // A thread makes at most 1000 ticks in a second, and a busy computer makes fewer
        assert!(rate.per_sec > 400.0 && rate.per_sec <= 4000.0 * 1.05, "{rate:?}");
        assert!(rate.seconds >= 0.2 && rate.seconds < 0.4, "{rate:?}");
    }

    #[test]
    fn a_failed_thread_stops_the_others() {
        let begin = Instant::now();
        let error = measure(&Ticker { threads: 3, fail_in: Some(1) }, timing(), &Cancel::default()).unwrap_err();
        assert!(matches!(error, BenchError::Failed(text) if text == "broken"));
        assert!(begin.elapsed() < Duration::from_millis(150));
    }

    #[test]
    fn a_cancelled_run_gives_no_result() {
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(matches!(measure(&Ticker { threads: 2, fail_in: None }, timing(), &cancel), Err(BenchError::Cancelled)));
    }

    struct Panics;

    impl Task for Panics {
        fn threads(&self) -> usize {
            1
        }

        fn run(&self, _: usize, _: &Pulse<'_>) -> Result<(), BenchError> {
            panic!("a bug of a test");
        }
    }

    #[test]
    fn a_panic_of_a_test_is_an_error_of_the_test() {
        assert!(matches!(measure(&Panics, timing(), &Cancel::default()), Err(BenchError::Failed(_))));
    }
}
