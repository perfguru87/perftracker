//! The runs of the server: one measures, the next ones wait, the last ended ones stay with their reports
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use pt_bench_core::models::{Catalog, Environment, NoiseReport, Progress, Run, RunSpec, RunState, VersionInfo};
use pt_bench_core::{BenchError, Cancel, Event, Observer, RunOptions};
use pt_bench_sdk::PtBenchError;

use crate::config::Config;

struct Entry {
    run: Run,
    cancel: Cancel,
}

#[derive(Default)]
struct State {
    /// The oldest first
    runs: VecDeque<Entry>,
    /// The thread that measures gets the ids of the runs from here. It starts with the first run
    worker: Option<Sender<String>>,
}

pub struct Service {
    config: Config,
    state: Mutex<State>,
    me: Weak<Self>,
}

fn invalid(error: BenchError) -> PtBenchError {
    match error {
        BenchError::Invalid(text) | BenchError::Unsupported(text) => PtBenchError::Invalid(text),
        other => PtBenchError::Internal(other.to_string()),
    }
}

/// A task of the server that blocks a thread, like the listening
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, PtBenchError> + Send + 'static) -> Result<T, PtBenchError> {
    tokio::task::spawn_blocking(work).await.map_err(|e| PtBenchError::Internal(format!("a task of pt-bench has failed: {e}")))?
}

impl Service {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { config, state: Mutex::default(), me: me.clone() })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn version() -> VersionInfo {
        pt_bench_core::version()
    }

    pub fn catalog() -> Catalog {
        pt_bench_core::catalog()
    }

    pub async fn environment(&self) -> Result<Environment, PtBenchError> {
        let dir = self.config.work_dir().unwrap_or_else(std::env::temp_dir);
        blocking(move || Ok(pt_bench_core::environment(&dir))).await
    }

    pub async fn listen(&self, seconds: f64) -> Result<NoiseReport, PtBenchError> {
        if seconds > self.config.max_noise_seconds {
            return Err(PtBenchError::Invalid(format!(
                "'seconds' is {seconds}, and this server allows up to {}",
                self.config.max_noise_seconds
            )));
        }
        if self.state().runs.iter().any(|entry| entry.run.state == RunState::Running) {
            return Err(PtBenchError::Busy(
                "a run measures now, and its load is not the background noise. Its report has the noise before it".into(),
            ));
        }
        blocking(move || pt_bench_core::noise::listen(seconds, &Cancel::default(), &mut |_| {}).map_err(invalid)).await
    }

    /// Puts the run into the queue. It measures when the runs before it are done
    pub fn start(&self, spec: RunSpec, who: &str) -> Result<Run, PtBenchError> {
        self.config.check(&spec)?;
        let total = pt_bench_core::plan_size(&spec).map_err(invalid)?;
        let run = Run {
            id: uuid::Uuid::new_v4().to_string(),
            state: RunState::Queued,
            spec,
            progress: Progress { done: 0, total, current: None },
            created_at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
            error: None,
            report: None,
        };
        let mut state = self.state();
        let waiting = state.runs.iter().filter(|entry| entry.run.state == RunState::Queued).count();
        if waiting >= self.config.max_queued_runs {
            return Err(PtBenchError::Busy(format!("{waiting} runs wait already, and this server allows no more. Try later")));
        }
        let sent = match &state.worker {
            Some(worker) => worker.send(run.id.clone()).is_ok(),
            None => false,
        };
        if !sent {
            let (sender, receiver) = channel();
            let me = self.me.clone();
            std::thread::Builder::new()
                .name("pt-bench-runs".into())
                .spawn(move || Self::measure_all(&me, &receiver))
                .map_err(|e| PtBenchError::Internal(format!("cannot start the thread of the runs: {e}")))?;
            _ = sender.send(run.id.clone());
            state.worker = Some(sender);
        }
        tracing::info!(run = %run.id, by = who, measurements = total, "a run of pt-bench is queued");
        state.runs.push_back(Entry { run: run.clone(), cancel: Cancel::default() });
        Ok(run)
    }

    /// The thread of the runs. It ends with the service
    fn measure_all(me: &Weak<Self>, queue: &Receiver<String>) {
        while let Ok(id) = queue.recv() {
            let Some(service) = me.upgrade() else { return };
            service.measure(&id);
        }
    }

    fn measure(&self, id: &str) {
        let (spec, cancel) = {
            let mut state = self.state();
            // A run that was cancelled in the queue stays cancelled
            let Some(entry) = state.runs.iter_mut().find(|entry| entry.run.id == id && entry.run.state == RunState::Queued) else { return };
            entry.run.state = RunState::Running;
            (entry.run.spec.clone(), entry.cancel.clone())
        };
        tracing::info!(run = id, "a run of pt-bench measures");
        let options = RunOptions { work_dir: self.config.work_dir() };
        let tracker = Tracker { service: self, id };
        // A panic must not end the thread: the next runs need it
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pt_bench_core::run(&spec, &options, &tracker, &cancel)));
        let mut state = self.state();
        if let Some(entry) = state.runs.iter_mut().find(|entry| entry.run.id == id) {
            entry.run.progress.current = None;
            match result {
                Ok(Ok(report)) => {
                    entry.run.progress.done = entry.run.progress.total;
                    (entry.run.state, entry.run.report) = (RunState::Finished, Some(report));
                }
                Ok(Err(BenchError::Cancelled)) => entry.run.state = RunState::Cancelled,
                Ok(Err(error)) => (entry.run.state, entry.run.error) = (RunState::Failed, Some(error.to_string())),
                Err(_) => {
                    (entry.run.state, entry.run.error) =
                        (RunState::Failed, Some("the benchmark has panicked, see the log of the server".into()))
                }
            }
            tracing::info!(
                run = id,
                state = entry.run.state.as_str(),
                error = entry.run.error.as_deref().unwrap_or(""),
                "a run of pt-bench has ended"
            );
        }
        self.forget_old(&mut state);
    }

    /// Only the last ended runs stay
    fn forget_old(&self, state: &mut State) {
        let mut extra = state.runs.iter().filter(|entry| entry.run.state.is_final()).count().saturating_sub(self.config.kept_runs);
        state.runs.retain(|entry| {
            let forget = extra > 0 && entry.run.state.is_final();
            extra -= usize::from(forget);
            !forget
        });
    }

    /// The newest first, without the reports
    pub fn list(&self) -> Vec<Run> {
        self.state().runs.iter().rev().map(|entry| Run { report: None, ..entry.run.clone() }).collect()
    }

    pub fn get(&self, id: &str) -> Result<Run, PtBenchError> {
        let state = self.state();
        state
            .runs
            .iter()
            .find(|entry| entry.run.id == id)
            .map(|entry| entry.run.clone())
            .ok_or_else(|| PtBenchError::NotFound(id.to_owned()))
    }

    pub fn cancel(&self, id: &str, who: &str) -> Result<Run, PtBenchError> {
        let mut state = self.state();
        let entry = state.runs.iter_mut().find(|entry| entry.run.id == id).ok_or_else(|| PtBenchError::NotFound(id.to_owned()))?;
        match entry.run.state {
            RunState::Queued => entry.run.state = RunState::Cancelled,
            // The run sees it soon, and then it is cancelled
            RunState::Running => entry.cancel.cancel(),
            _ => return Ok(entry.run.clone()),
        }
        tracing::info!(run = id, by = who, "a run of pt-bench is cancelled");
        let run = entry.run.clone();
        self.forget_old(&mut state);
        Ok(run)
    }

    /// When the server stops: nothing measures on, and the files of the tests are removed
    pub fn cancel_all(&self) {
        for entry in &mut self.state().runs {
            match entry.run.state {
                RunState::Queued => entry.run.state = RunState::Cancelled,
                RunState::Running => entry.cancel.cancel(),
                _ => {}
            }
        }
    }

    pub fn report_text(&self, id: &str) -> Result<String, PtBenchError> {
        let run = self.get(id)?;
        match &run.report {
            Some(report) => Ok(pt_bench_core::render::text::report(report)),
            None => Err(PtBenchError::Invalid(format!("the run {id} is {}, it has no report", run.state.as_str()))),
        }
    }
}

/// Writes down how far the run is
struct Tracker<'a> {
    service: &'a Service,
    id: &'a str,
}

impl Observer for Tracker<'_> {
    fn on(&self, event: &Event<'_>) {
        let (done, current) = match event {
            Event::Listening { .. } => (None, "listens to the background noise".to_owned()),
            Event::GroupStarted(group) => (None, format!("prepares the group '{}'", group.id)),
            Event::TestStarted(test) => (None, test.id.clone()),
            Event::Measured { test, done, .. } => (Some(*done), test.id.clone()),
            _ => return,
        };
        let mut state = self.service.state();
        if let Some(entry) = state.runs.iter_mut().find(|entry| entry.run.id == self.id) {
            entry.run.progress.done = done.unwrap_or(entry.run.progress.done);
            entry.run.progress.current = Some(current);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn quick(tests: &[&str]) -> RunSpec {
        RunSpec {
            tests: tests.iter().map(|t| (*t).to_owned()).collect(),
            workers: vec![1],
            seconds: 0.1,
            noise_seconds: 0.0,
            ..RunSpec::default()
        }
    }

    fn service(config: Config) -> (Arc<Service>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Service::new(Config { work_dir: dir.path().to_string_lossy().into_owned(), ..config }), dir)
    }

    fn wait_end(service: &Service, id: &str) -> Run {
        let begin = Instant::now();
        loop {
            let run = service.get(id).unwrap();
            if run.state.is_final() {
                return run;
            }
            assert!(begin.elapsed() < Duration::from_secs(60), "the run {id} does not end: {:?}", run.progress);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_run_measures_and_keeps_its_report() {
        let (service, dir) = service(Config::default());
        let run = service.start(quick(&["spin", "syscall"]), "test").unwrap();
        assert_eq!((run.state, run.progress.total, run.progress.done), (RunState::Queued, 2, 0));
        let run = wait_end(&service, &run.id);
        assert_eq!((run.state, &run.error, run.progress.done, &run.progress.current), (RunState::Finished, &None, 2, &None));
        let report = run.report.unwrap();
        assert_eq!(report.groups.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["cpu", "os"]);
        let text = service.report_text(&run.id).unwrap();
        assert!(text.contains("spin") && text.contains("SCORES"), "{text}");
        // The list has no reports, and the folder of the run is gone
        assert!(matches!(service.list().as_slice(), [one] if one.id == run.id && one.report.is_none()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_runs_measure_one_after_another_and_can_be_cancelled() {
        let (service, _dir) = service(Config { max_queued_runs: 2, ..Config::default() });
        let long = RunSpec { seconds: 30.0, ..quick(&["spin"]) };
        let first = service.start(long.clone(), "test").unwrap();
        let second = service.start(long.clone(), "test").unwrap();
        let third = service.start(quick(&["spin"]), "test").unwrap();
        let begin = Instant::now();
        while service.get(&first.id).unwrap().state != RunState::Running {
            assert!(begin.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(10));
        }
        // Two wait, and that is the limit of this server
        assert_eq!(service.get(&second.id).unwrap().state, RunState::Queued);
        assert!(matches!(service.start(long, "test"), Err(PtBenchError::Busy(_))));
        assert_eq!(
            service.list().iter().map(|run| run.id.clone()).collect::<Vec<_>>(),
            [third.id.clone(), second.id.clone(), first.id.clone()]
        );

        assert_eq!(service.cancel(&second.id, "test").unwrap().state, RunState::Cancelled);
        service.cancel(&first.id, "test").unwrap();
        assert_eq!(wait_end(&service, &first.id).state, RunState::Cancelled);
        assert_eq!(wait_end(&service, &third.id).state, RunState::Finished);
        assert_eq!(service.get(&second.id).unwrap().state, RunState::Cancelled);
        // An ended run stays as it is
        assert_eq!(service.cancel(&third.id, "test").unwrap().state, RunState::Finished);
        assert!(matches!(service.report_text(&first.id), Err(PtBenchError::Invalid(_))));
    }

    #[test]
    fn a_wrong_request_does_not_start() {
        let (service, _dir) = service(Config { max_seconds: 5.0, kept_runs: 1, ..Config::default() });
        assert!(matches!(service.start(quick(&["no-such-test"]), "test"), Err(PtBenchError::Invalid(_))));
        assert!(matches!(service.start(RunSpec { seconds: 6.0, ..quick(&["spin"]) }, "test"), Err(PtBenchError::Invalid(_))));
        assert!(matches!(service.get("nothing"), Err(PtBenchError::NotFound(_))));
        assert!(matches!(service.cancel("nothing", "test"), Err(PtBenchError::NotFound(_))));
        assert!(service.list().is_empty());
        // Only the last ended run stays
        let first = service.start(quick(&["spin"]), "test").unwrap();
        let second = service.start(quick(&["spin"]), "test").unwrap();
        wait_end(&service, &second.id);
        assert!(matches!(service.get(&first.id), Err(PtBenchError::NotFound(_))));
        assert_eq!(service.list().len(), 1);
    }

    #[tokio::test]
    async fn it_listens_within_the_limit() {
        let (service, _dir) = service(Config { max_noise_seconds: 2.0, ..Config::default() });
        assert!(matches!(service.listen(3.0).await, Err(PtBenchError::Invalid(_))));
        assert!(matches!(service.listen(0.0).await, Err(PtBenchError::Invalid(_))));
        let noise = service.listen(1.0).await.unwrap();
        assert!(!noise.samples.is_empty());
        assert!(service.environment().await.unwrap().cpus > 0);
    }
}
