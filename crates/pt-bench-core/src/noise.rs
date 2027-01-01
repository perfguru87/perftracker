//! Listens to the environment before the tests: what the other programs do with the CPUs and the disks, and how evenly this
//! program gets the CPU. A result from a busy environment tells more about its neighbors than about it.
use std::collections::HashSet;
use std::hint::black_box;
use std::time::{Duration, Instant};

use pt_bench_sdk::models::{NoiseReport, NoiseSample, NoiseVerdict, ProcessLoad};
use sysinfo::{DiskRefreshKind, Disks, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::error::BenchError;
use crate::runner::Cancel;
use crate::score::mean;
use crate::target::cpus;

/// The length of an interval. The counters of the CPUs need at least 0.2 s between two looks
const INTERVAL: f64 = 1.0;
const SHORTEST_INTERVAL: f64 = 0.25;

/// The limits of the verdicts
const CPU_NOISY_PCT: f64 = 5.0;
const CPU_BUSY_PCT: f64 = 25.0;
/// So many busy CPUs disturb at least the tests with one worker for every CPU
const CPUS_NOISY: f64 = 1.0;
const DISK_NOISY: f64 = 5.0 * 1048576.0;
const DISK_BUSY: f64 = 50.0 * 1048576.0;
const JITTER_NOISY_PCT: f64 = 5.0;
const JITTER_BUSY_PCT: f64 = 25.0;

/// The processes of the report: the ones that use the most CPU, if it is at least 1 % of one CPU
const TOP: usize = 5;

/// Listens for `seconds`, then measures the jitter for a half second more. `on_sample` gets every interval at once
pub fn listen(seconds: f64, cancel: &Cancel, on_sample: &mut dyn FnMut(&NoiseSample)) -> Result<NoiseReport, BenchError> {
    if !(SHORTEST_INTERVAL..=3600.0).contains(&seconds) {
        return Err(BenchError::Invalid(format!("the time to listen must be from {SHORTEST_INTERVAL} to 3600 seconds, and not {seconds}")));
    }
    let intervals = (seconds / INTERVAL).round().max(1.0) as usize;
    let interval = Duration::from_secs_f64(seconds / intervals as f64);

    let mut system = System::new();
    let mut disks = Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing().with_io_usage());
    let processes = ProcessRefreshKind::nothing().with_cpu();
    system.refresh_cpu_usage();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, processes);
    let begin = Instant::now();
    let mut samples = vec![];
    for _ in 0..intervals {
        let start = Instant::now();
        while start.elapsed() < interval {
            if cancel.is_cancelled() {
                return Err(BenchError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(20).min(interval.saturating_sub(start.elapsed())));
        }
        system.refresh_cpu_usage();
        disks.refresh_specifics(false, DiskRefreshKind::nothing().with_io_usage());
        let passed = start.elapsed().as_secs_f64();
        let (read, written) = disk_bytes(&disks);
        let sample = NoiseSample {
            seconds: passed,
            cpu_busy_pct: f64::from(system.global_cpu_usage()).clamp(0.0, 100.0),
            disk_read_bytes_per_sec: read as f64 / passed,
            disk_write_bytes_per_sec: written as f64 / passed,
        };
        on_sample(&sample);
        samples.push(sample);
    }
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, processes);
    let listened = begin.elapsed().as_secs_f64();
    let own = sysinfo::get_current_pid().ok();
    let mut top: Vec<ProcessLoad> = system
        .processes()
        .iter()
        .filter(|(pid, process)| Some(**pid) != own && process.cpu_usage() >= 1.0 && process.thread_kind().is_none())
        .map(|(pid, process)| ProcessLoad {
            name: process.name().to_string_lossy().into_owned(),
            pid: pid.as_u32(),
            cpu_pct: f64::from(process.cpu_usage()),
        })
        .collect();
    top.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
    top.truncate(TOP);

    let load = System::load_average();
    // Windows has no load average, and gives zeros
    let load_average = (cfg!(unix)).then(|| vec![load.one, load.five, load.fifteen]);
    let of = |value: fn(&NoiseSample) -> f64| mean(&samples.iter().map(value).collect::<Vec<_>>()).unwrap_or(0.0);
    let mut report = NoiseReport {
        seconds: listened,
        cpu_busy_pct: of(|s| s.cpu_busy_pct),
        disk_read_bytes_per_sec: of(|s| s.disk_read_bytes_per_sec),
        disk_write_bytes_per_sec: of(|s| s.disk_write_bytes_per_sec),
        samples,
        load_average,
        cpu_jitter_pct: jitter_pct(cancel)?,
        top_processes: top,
        verdict: NoiseVerdict::Quiet,
        reasons: vec![],
    };
    (report.verdict, report.reasons) = judge(&report, cpus());
    Ok(report)
}

/// The bytes that all disks have read and written since the last look. Several volumes of one device report the same
/// counters, they count once
fn disk_bytes(disks: &Disks) -> (u64, u64) {
    let mut seen = HashSet::new();
    let (mut read, mut written) = (0, 0);
    for disk in disks.list() {
        let usage = disk.usage();
        if seen.insert(disk.name().to_owned()) && seen.insert(format!("{}/{}", usage.total_read_bytes, usage.total_written_bytes).into()) {
            read += usage.read_bytes;
            written += usage.written_bytes;
        }
    }
    (read, written)
}

/// Does one piece of work many times, and tells how much longer it takes on average than at the best time, in percent. On a
/// quiet computer every time is the same. A program that takes the CPU away, or a neighbor of a virtual machine, makes some
/// of them longer
fn jitter_pct(cancel: &Cancel) -> Result<f64, BenchError> {
    const PIECE: Duration = Duration::from_millis(2);
    const PIECES: usize = 250;
    let work = |loops: u64| {
        let mut x = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..loops {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
        }
        black_box(x);
    };
    // The CPU gets to its full speed, and the work gets the size of a piece
    let mut loops = 1 << 16;
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(100) {
        let start = Instant::now();
        work(loops);
        let took = start.elapsed();
        if took < PIECE / 2 {
            loops *= 2;
        }
    }
    let mut times = Vec::with_capacity(PIECES);
    for _ in 0..PIECES {
        if cancel.is_cancelled() {
            return Err(BenchError::Cancelled);
        }
        let start = Instant::now();
        work(loops);
        times.push(start.elapsed().as_secs_f64());
    }
    let best = times.iter().copied().fold(f64::INFINITY, f64::min);
    let average = mean(&times).unwrap_or(best);
    Ok(if best > 0.0 { ((average - best) / best * 100.0).max(0.0) } else { 0.0 })
}

/// The verdict and its reasons
fn judge(report: &NoiseReport, cpus: u32) -> (NoiseVerdict, Vec<String>) {
    let mut verdict = NoiseVerdict::Quiet;
    let mut reasons = vec![];
    let mut raise = |to: NoiseVerdict, reason: String| {
        verdict = verdict.max(to);
        reasons.push(reason);
    };
    let busy_cpus = report.cpu_busy_pct * f64::from(cpus) / 100.0;
    let cpu = format!("other programs use {:.1} % of the CPUs, that is {busy_cpus:.1} of {cpus}", report.cpu_busy_pct);
    if report.cpu_busy_pct >= CPU_BUSY_PCT {
        raise(NoiseVerdict::Busy, cpu);
    } else if report.cpu_busy_pct >= CPU_NOISY_PCT || busy_cpus >= CPUS_NOISY {
        raise(NoiseVerdict::Noisy, cpu);
    }
    let disk = report.disk_read_bytes_per_sec + report.disk_write_bytes_per_sec;
    let text = format!("other programs read and write {:.1} MiB/s on the disks", disk / 1048576.0);
    if disk >= DISK_BUSY {
        raise(NoiseVerdict::Busy, text);
    } else if disk >= DISK_NOISY {
        raise(NoiseVerdict::Noisy, text);
    }
    let text = format!("the same work takes {:.1} % longer on average than at its best time", report.cpu_jitter_pct);
    if report.cpu_jitter_pct >= JITTER_BUSY_PCT {
        raise(NoiseVerdict::Busy, text);
    } else if report.cpu_jitter_pct >= JITTER_NOISY_PCT {
        raise(NoiseVerdict::Noisy, text);
    }
    (verdict, reasons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(cpu: f64, disk_mib: f64, jitter: f64) -> NoiseReport {
        NoiseReport {
            seconds: 5.0,
            samples: vec![],
            cpu_busy_pct: cpu,
            disk_read_bytes_per_sec: disk_mib * 1048576.0,
            disk_write_bytes_per_sec: 0.0,
            load_average: None,
            cpu_jitter_pct: jitter,
            top_processes: vec![],
            verdict: NoiseVerdict::Quiet,
            reasons: vec![],
        }
    }

    #[test]
    fn the_verdict_follows_the_worst_sign() {
        assert_eq!(judge(&report(0.5, 0.1, 0.4), 8), (NoiseVerdict::Quiet, vec![]));
        assert_eq!(judge(&report(6.0, 0.0, 0.0), 8).0, NoiseVerdict::Noisy);
        // 2 % of 64 CPUs are more than one busy CPU
        assert_eq!(judge(&report(2.0, 0.0, 0.0), 64).0, NoiseVerdict::Noisy);
        assert_eq!(judge(&report(2.0, 0.0, 0.0), 8).0, NoiseVerdict::Quiet);
        assert_eq!(judge(&report(30.0, 0.0, 0.0), 8).0, NoiseVerdict::Busy);
        assert_eq!(judge(&report(0.0, 6.0, 0.0), 8).0, NoiseVerdict::Noisy);
        assert_eq!(judge(&report(0.0, 60.0, 0.0), 8).0, NoiseVerdict::Busy);
        assert_eq!(judge(&report(0.0, 0.0, 7.0), 8).0, NoiseVerdict::Noisy);
        let (verdict, reasons) = judge(&report(6.0, 60.0, 30.0), 8);
        assert_eq!((verdict, reasons.len()), (NoiseVerdict::Busy, 3));
    }

    #[test]
    fn it_listens_to_this_computer() {
        let mut heard = 0;
        let report = listen(0.5, &Cancel::default(), &mut |_| heard += 1).unwrap();
        assert_eq!((heard, report.samples.len()), (1, 1));
        assert!((0.0..=100.0).contains(&report.cpu_busy_pct) && report.cpu_jitter_pct >= 0.0, "{report:?}");
        assert!(report.seconds >= 0.5);
        assert!(matches!(listen(0.0, &Cancel::default(), &mut |_| {}), Err(BenchError::Invalid(_))));
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(matches!(listen(1.0, &cancel, &mut |_| {}), Err(BenchError::Cancelled)));
    }
}
