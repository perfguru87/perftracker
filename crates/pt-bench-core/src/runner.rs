//! Runs what a request asks for, and builds the report
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use pt_bench_sdk::models::{
    Environment, GeoMean, GroupReport, Measurement, NoiseReport, NoiseSample, NoiseVerdict, Report, RunSpec, Status, TestReport,
    VersionInfo,
};

use crate::error::BenchError;
use crate::harness::{self, Timing};
use crate::score::{deviation_pct, mean, weighted_geomean};
use crate::target::{self, Group, Target};
use crate::workload::{Context, MIB, Shared, Workload};
use crate::{noise, system, version};

/// Stops a run from another thread
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What the caller of a run decides, and a request cannot
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// The files of the tests go to a new folder inside of this one. By default it is the temporary folder of the system
    pub work_dir: Option<PathBuf>,
}

/// What happens during a run, in this order
pub enum Event<'a> {
    Started {
        version: &'a VersionInfo,
        environment: &'a Environment,
    },
    /// The run listens to the background noise now
    Listening {
        seconds: f64,
    },
    NoiseSample(&'a NoiseSample),
    Noise(&'a NoiseReport),
    /// The report has no tests yet
    GroupStarted(&'a GroupReport),
    /// The report has no results yet
    TestStarted(&'a TestReport),
    Measured {
        test: &'a TestReport,
        measurement: &'a Measurement,
        done: u32,
        total: u32,
    },
    TestFinished(&'a TestReport),
    GroupFinished(&'a GroupReport),
    Finished(&'a Report),
}

pub trait Observer {
    fn on(&self, event: &Event<'_>);
}

/// An observer that ignores everything
pub struct Silent;

impl Observer for Silent {
    fn on(&self, _: &Event<'_>) {}
}

struct PlannedGroup {
    group: Group,
    /// The selected tests of the group
    tests: Vec<usize>,
    workers: Vec<u32>,
}

struct Plan {
    target: Box<dyn Target>,
    groups: Vec<PlannedGroup>,
}

impl Plan {
    fn measurements(&self) -> u32 {
        self.groups.iter().map(|g| (g.tests.len() * g.workers.len()) as u32).sum()
    }
}

fn invalid<T>(text: String) -> Result<T, BenchError> {
    Err(BenchError::Invalid(text))
}

fn check_range(name: &str, value: f64, min: f64, max: f64) -> Result<(), BenchError> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(())
    } else {
        invalid(format!("'{name}' must be from {min} to {max}, and not {value}"))
    }
}

/// The numbers of workers of one list of a request
const MAX_WORKER_COUNTS: usize = 16;
const MAX_WORKERS: u32 = 4096;

fn plan(spec: &RunSpec) -> Result<Plan, BenchError> {
    check_range("seconds", spec.seconds, 0.05, 3600.0)?;
    check_range("iterations", f64::from(spec.iterations), 1.0, 1000.0)?;
    if spec.noise_seconds != 0.0 {
        check_range("noise_seconds", spec.noise_seconds, 0.25, 3600.0)?;
    }
    check_range("wait_quiet_seconds", spec.wait_quiet_seconds, 0.0, 86400.0)?;
    if spec.storage_bytes < 16 * MIB {
        return invalid(format!("'storage_bytes' must be at least {}, and not {}", 16 * MIB, spec.storage_bytes));
    }
    for (name, workers) in [("workers", &spec.workers), ("storage_workers", &spec.storage_workers)] {
        if workers.len() > MAX_WORKER_COUNTS || workers.iter().any(|n| !(1..=MAX_WORKERS).contains(n)) {
            return invalid(format!("'{name}' can have up to {MAX_WORKER_COUNTS} numbers from 1 to {MAX_WORKERS}"));
        }
    }

    let targets = target::targets();
    let known = |names: Vec<&str>| names.join(", ");
    let Some(at) = targets.iter().position(|t| t.id() == spec.target) else {
        return invalid(format!("there is no target '{}'. There is: {}", spec.target, known(targets.iter().map(|t| t.id()).collect())));
    };
    let target = targets.into_iter().nth(at).expect("the position is from this list");
    let groups = target.groups();
    if let Some(unknown) = spec.groups.iter().find(|name| !groups.iter().any(|g| g.id == name.as_str())) {
        return invalid(format!(
            "the target '{}' has no group '{unknown}'. It has: {}",
            spec.target,
            known(groups.iter().map(|g| g.id).collect())
        ));
    }
    // A test is named 'gzip' or 'cpu/gzip'
    let is =
        |group: &Group, test: &dyn Workload, name: &String| *name == test.def().id || *name == format!("{}/{}", group.id, test.def().id);
    for name in spec.tests.iter().chain(&spec.skip_tests) {
        if !groups.iter().any(|g| g.tests.iter().any(|t| is(g, t.as_ref(), name))) {
            let all = groups.iter().flat_map(|g| &g.tests).map(|t| t.def().id).collect();
            return invalid(format!("the target '{}' has no test '{name}'. It has: {}", spec.target, known(all)));
        }
    }

    let cpus = target::cpus();
    let mut planned = vec![];
    for group in groups {
        if !spec.groups.is_empty() && !spec.groups.iter().any(|name| name == group.id) {
            continue;
        }
        let selected = |test: &dyn Workload| {
            (spec.tests.is_empty() || spec.tests.iter().any(|name| is(&group, test, name)))
                && !spec.skip_tests.iter().any(|name| is(&group, test, name))
        };
        let tests: Vec<usize> = (0..group.tests.len()).filter(|n| selected(group.tests[*n].as_ref())).collect();
        if !tests.is_empty() {
            let workers = group.scaling.workers(spec, cpus);
            planned.push(PlannedGroup { group, tests, workers });
        }
    }
    if planned.is_empty() {
        return invalid("the request selects no test".into());
    }
    Ok(Plan { target, groups: planned })
}

/// Tells whether the request can run, without running it
pub fn check(spec: &RunSpec) -> Result<(), BenchError> {
    plan(spec).map(|_| ())
}

/// The number of measurements of a request: tests with one number of workers
pub fn plan_size(spec: &RunSpec) -> Result<u32, BenchError> {
    plan(spec).map(|plan| plan.measurements())
}

/// The folder of a run. It is removed with everything in it when the run ends
struct WorkDir(PathBuf);

impl WorkDir {
    fn create(base: &Path) -> Result<Self, BenchError> {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let path = base.join(format!("pt-bench-{}-{unique:08x}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| BenchError::failed(&format!("cannot create the folder {}", path.display()), e))?;
        Ok(Self(path))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false)
}

/// Listens to the noise. With a time to wait it listens again until the environment is quiet, or the time is over
fn listen(spec: &RunSpec, observer: &dyn Observer, cancel: &Cancel) -> Result<Option<NoiseReport>, BenchError> {
    if spec.noise_seconds == 0.0 {
        return Ok(None);
    }
    let deadline = Instant::now() + Duration::from_secs_f64(spec.wait_quiet_seconds);
    loop {
        observer.on(&Event::Listening { seconds: spec.noise_seconds });
        let report = noise::listen(spec.noise_seconds, cancel, &mut |sample| observer.on(&Event::NoiseSample(sample)))?;
        observer.on(&Event::Noise(&report));
        if report.verdict == NoiseVerdict::Quiet || Instant::now() >= deadline {
            return Ok(Some(report));
        }
    }
}

struct Runner<'a> {
    spec: &'a RunSpec,
    observer: &'a dyn Observer,
    cancel: &'a Cancel,
    done: u32,
    total: u32,
}

impl Runner<'_> {
    /// One test with one number of workers. An error is only a cancelled run: a test that fails is a result
    fn measure(
        &self,
        group: &Group,
        test: &dyn Workload,
        cx: &Context<'_>,
        workers: u32,
        report: &mut TestReport,
    ) -> Result<Measurement, BenchError> {
        let started_at = now();
        let per = test.def().per;
        let run = || {
            let task = test.prepare(cx, workers)?;
            let timing = Timing {
                warmup: Duration::from_secs_f64(group.warmup_sec.min(self.spec.seconds)),
                measure: Duration::from_secs_f64(self.spec.seconds),
            };
            let (mut samples, mut seconds) = (vec![], 0.0);
            for _ in 0..self.spec.iterations {
                let rate = harness::measure(task.as_ref(), timing, self.cancel)?;
                task.settle()?;
                samples.push(rate.per_sec / per);
                seconds += rate.seconds;
            }
            Ok((samples, seconds, task.params()))
        };
        let mut measurement = Measurement {
            workers,
            status: Status::Failed,
            score: None,
            samples: vec![],
            deviation_pct: None,
            duration_sec: 0.0,
            started_at,
            finished_at: String::new(),
            message: None,
        };
        match run() {
            Ok((samples, seconds, params)) => {
                report.params.extend(params);
                measurement.duration_sec = seconds;
                match mean(&samples).filter(|score| *score > 0.0 && score.is_finite()) {
                    Some(score) => {
                        measurement.status = Status::Ok;
                        measurement.score = Some(score);
                        measurement.deviation_pct = deviation_pct(&samples);
                        measurement.samples = samples;
                    }
                    None => measurement.message = Some("the test did no work in the measured time".into()),
                }
            }
            Err(BenchError::Cancelled) => return Err(BenchError::Cancelled),
            Err(BenchError::Unsupported(reason)) => {
                measurement.status = Status::Skipped;
                measurement.message = Some(reason);
            }
            Err(error) => measurement.message = Some(error.to_string()),
        }
        measurement.finished_at = now();
        Ok(measurement)
    }

    fn group(
        &mut self,
        planned: &PlannedGroup,
        environment: &Environment,
        work_dir: &Path,
        warnings: &Mutex<Vec<String>>,
    ) -> Result<GroupReport, BenchError> {
        let group = &planned.group;
        let mut report = GroupReport {
            id: group.id.into(),
            title: group.title.into(),
            worker_title: group.scaling.worker_title().into(),
            workers: planned.workers.clone(),
            tests: vec![],
            geomeans: vec![],
            skipped: None,
        };
        self.observer.on(&Event::GroupStarted(&report));
        // What the tests share lives until the end of the group
        let shared = Shared::default();
        let cx = Context {
            spec: self.spec,
            environment,
            work_dir,
            max_workers: planned.workers.iter().copied().max().unwrap_or(1),
            shared: &shared,
            cancel: self.cancel,
            warnings,
        };
        for test in planned.tests.iter().map(|n| group.tests[*n].as_ref()) {
            let def = test.def();
            let mut result = TestReport {
                id: def.id.into(),
                title: def.title.into(),
                unit: def.unit.into(),
                weight: def.weight,
                nominal: def.nominal,
                params: Default::default(),
                results: vec![],
            };
            self.observer.on(&Event::TestStarted(&result));
            for workers in &planned.workers {
                let measurement = match test.unsupported() {
                    None => self.measure(group, test, &cx, *workers, &mut result)?,
                    Some(reason) => {
                        let at = now();
                        Measurement {
                            workers: *workers,
                            status: Status::Skipped,
                            score: None,
                            samples: vec![],
                            deviation_pct: None,
                            duration_sec: 0.0,
                            started_at: at.clone(),
                            finished_at: at,
                            message: Some(reason),
                        }
                    }
                };
                self.done += 1;
                self.observer.on(&Event::Measured { test: &result, measurement: &measurement, done: self.done, total: self.total });
                result.results.push(measurement);
            }
            self.observer.on(&Event::TestFinished(&result));
            report.tests.push(result);
        }
        report.geomeans =
            planned.workers.iter().map(|workers| GeoMean { workers: *workers, value: geomean(group, &report.tests, *workers) }).collect();
        self.observer.on(&Event::GroupFinished(&report));
        Ok(report)
    }
}

/// The mean of a group with one number of workers. Every test of the group that has a weight must have a score, also the ones
/// that the request did not select: a mean of other tests cannot be compared with the mean of all
fn geomean(group: &Group, tests: &[TestReport], workers: u32) -> Option<f64> {
    let mut values = vec![];
    for def in group.tests.iter().map(|t| t.def()).filter(|def| def.weight > 0.0) {
        let result = tests.iter().find(|t| t.id == def.id)?.results.iter().find(|r| r.workers == workers)?;
        values.push((result.score? / def.nominal, def.weight));
    }
    weighted_geomean(&values)
}

/// Runs the request and gives the report. The observer sees what happens meanwhile. An error is a request that cannot run, or
/// a cancelled run: the tests that fail are in the report
pub fn run(spec: &RunSpec, options: &RunOptions, observer: &dyn Observer, cancel: &Cancel) -> Result<Report, BenchError> {
    let plan = plan(spec)?;
    let (started_at, begin) = (now(), Instant::now());
    let base = options.work_dir.clone().unwrap_or_else(std::env::temp_dir);
    let work_dir = WorkDir::create(&base)?;
    let environment = system::environment(&work_dir.0);
    let version = version();
    let warnings = Mutex::new(vec![]);
    if cfg!(debug_assertions) {
        warnings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("this is a debug build: its scores are several times lower than the real ones".to_owned());
    }
    observer.on(&Event::Started { version: &version, environment: &environment });

    let noise = listen(spec, observer, cancel)?;
    if let Some(noise) = noise.as_ref().filter(|n| n.verdict != NoiseVerdict::Quiet) {
        let text = format!("the environment was {} before the tests: {}", noise.verdict.as_str(), noise.reasons.join("; "));
        warnings.lock().unwrap_or_else(PoisonError::into_inner).push(text);
    }

    let mut runner = Runner { spec, observer, cancel, done: 0, total: plan.measurements() };
    let mut groups = vec![];
    for planned in &plan.groups {
        groups.push(runner.group(planned, &environment, &work_dir.0, &warnings)?);
    }
    let report = Report {
        version,
        spec: spec.clone(),
        target: plan.target.id().into(),
        environment,
        noise,
        groups,
        warnings: warnings.into_inner().unwrap_or_else(PoisonError::into_inner),
        started_at,
        finished_at: now(),
        duration_sec: begin.elapsed().as_secs_f64(),
    };
    observer.on(&Event::Finished(&report));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn quick() -> RunSpec {
        RunSpec {
            seconds: 0.05,
            noise_seconds: 0.0,
            workers: vec![1, 2],
            storage_workers: vec![1, 2],
            storage_bytes: 16 * MIB,
            ..RunSpec::default()
        }
    }

    fn message(spec: &RunSpec) -> String {
        match check(spec) {
            Err(BenchError::Invalid(text)) => text,
            other => panic!("the request must be invalid: {other:?}"),
        }
    }

    #[test]
    fn a_request_is_checked_before_it_runs() {
        check(&RunSpec::default()).unwrap();
        assert!(message(&RunSpec { target: "database".into(), ..quick() }).contains("There is: environment"));
        assert!(message(&RunSpec { groups: vec!["gpu".into()], ..quick() }).contains("It has: cpu, memory, os, storage"));
        assert!(message(&RunSpec { tests: vec!["zip".into()], ..quick() }).contains("no test 'zip'"));
        assert!(message(&RunSpec { skip_tests: vec!["cpu/zip".into()], ..quick() }).contains("no test 'cpu/zip'"));
        assert!(message(&RunSpec { groups: vec!["cpu".into()], tests: vec!["files".into()], ..quick() }).contains("selects no test"));
        assert!(message(&RunSpec { seconds: 0.0, ..quick() }).contains("'seconds'"));
        assert!(message(&RunSpec { seconds: f64::NAN, ..quick() }).contains("'seconds'"));
        assert!(message(&RunSpec { iterations: 0, ..quick() }).contains("'iterations'"));
        assert!(message(&RunSpec { workers: vec![0], ..quick() }).contains("'workers'"));
        assert!(message(&RunSpec { storage_workers: vec![5000], ..quick() }).contains("'storage_workers'"));
        assert!(message(&RunSpec { noise_seconds: 0.1, ..quick() }).contains("'noise_seconds'"));
        assert!(message(&RunSpec { storage_bytes: 1, ..quick() }).contains("'storage_bytes'"));
    }

    #[test]
    fn the_plan_has_every_test_with_every_number_of_workers() {
        let catalog = target::catalog();
        let tests = |group: &str| catalog.targets[0].groups.iter().find(|g| g.id == group).unwrap().tests.len() as u32;
        let all = tests("cpu") + tests("memory") + tests("os") + tests("storage");
        assert_eq!(plan_size(&quick()).unwrap(), all * 2);
        assert_eq!(plan_size(&RunSpec { groups: vec!["memory".into()], workers: vec![1, 2, 4], ..quick() }).unwrap(), tests("memory") * 3);
        assert_eq!(plan_size(&RunSpec { tests: vec!["gzip".into(), "os/files".into()], ..quick() }).unwrap(), 4);
        assert_eq!(
            plan_size(&RunSpec { groups: vec!["cpu".into()], skip_tests: vec!["gzip".into()], ..quick() }).unwrap(),
            (tests("cpu") - 1) * 2
        );
    }

    #[derive(Default)]
    struct Log(RefCell<Vec<String>>);

    impl Observer for Log {
        fn on(&self, event: &Event<'_>) {
            self.0.borrow_mut().push(match event {
                Event::Started { .. } => "started".into(),
                Event::Listening { .. } => "listening".into(),
                Event::NoiseSample(_) => "sample".into(),
                Event::Noise(_) => "noise".into(),
                Event::GroupStarted(group) => format!("group {}", group.id),
                Event::TestStarted(test) => format!("test {}", test.id),
                Event::Measured { measurement, done, total, .. } => format!("measured {} {done}/{total}", measurement.workers),
                Event::TestFinished(test) => format!("end of {}", test.id),
                Event::GroupFinished(group) => format!("end of {}", group.id),
                Event::Finished(_) => "finished".into(),
            });
        }
    }

    #[test]
    fn a_run_reports_what_it_does() {
        let dir = tempfile::tempdir().unwrap();
        let spec = RunSpec { tests: vec!["spin".into(), "copy-4k".into()], noise_seconds: 0.25, ..quick() };
        let log = Log::default();
        let report = run(&spec, &RunOptions { work_dir: Some(dir.path().into()) }, &log, &Cancel::default()).unwrap();
        let expected = [
            "started",
            "listening",
            "sample",
            "noise",
            "group cpu",
            "test spin",
            "measured 1 1/4",
            "measured 2 2/4",
            "end of spin",
            "end of cpu",
            "group memory",
            "test copy-4k",
            "measured 1 3/4",
            "measured 2 4/4",
            "end of copy-4k",
            "end of memory",
            "finished",
        ];
        assert_eq!(*log.0.borrow(), expected);
        assert_eq!(report.groups.len(), 2);
        assert!(report.noise.is_some() && report.target == "environment");
        let spin = &report.groups[0].tests[0];
        assert!(spin.results.iter().all(|r| r.status == Status::Ok && r.score.is_some_and(|s| s > 0.0)), "{spin:?}");
        // Only a part of the group ran, so it has no mean
        assert!(report.groups[0].geomeans.iter().all(|g| g.value.is_none()));
        // The folder of the run is gone
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_cancelled_run_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = Cancel::default();
        cancel.cancel();
        let result = run(&quick(), &RunOptions { work_dir: Some(dir.path().into()) }, &Silent, &cancel);
        assert!(matches!(result, Err(BenchError::Cancelled)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_mean_needs_all_weighted_tests_of_the_group() {
        let groups = crate::environment::EnvironmentTarget.groups();
        let cpu = &groups[0];
        let result = |score: Option<f64>| Measurement {
            workers: 1,
            status: if score.is_some() { Status::Ok } else { Status::Skipped },
            score,
            samples: vec![],
            deviation_pct: None,
            duration_sec: 1.0,
            started_at: String::new(),
            finished_at: String::new(),
            message: None,
        };
        // Every test has its nominal score, so the mean is 1. The test without a weight has no score
        let mut tests: Vec<TestReport> = cpu
            .tests
            .iter()
            .map(|t| t.def())
            .map(|def| TestReport {
                id: def.id.into(),
                title: def.title.into(),
                unit: def.unit.into(),
                weight: def.weight,
                nominal: def.nominal,
                params: Default::default(),
                results: vec![result((def.weight > 0.0).then_some(def.nominal))],
            })
            .collect();
        assert!((geomean(cpu, &tests, 1).unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(geomean(cpu, &tests, 2), None);
        // Twice the score in a test with the weight 1 of 6.5
        tests.iter_mut().find(|t| t.id == "gzip").unwrap().results[0].score = Some(40.0);
        let total: f64 = cpu.tests.iter().map(|t| t.def().weight).sum();
        assert!((geomean(cpu, &tests, 1).unwrap() - 2.0_f64.powf(1.0 / total)).abs() < 1e-12);
        tests.retain(|t| t.id != "json");
        assert_eq!(geomean(cpu, &tests, 1), None);
    }
}
