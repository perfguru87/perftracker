//! The report as a text. The pieces are public: a program that shows a run while it goes prints them one by one, and gets
//! the same text as `report` gives at the end
use std::fmt::Write;

use pt_bench_sdk::models::{
    Catalog, Environment, GroupReport, Measurement, NoiseReport, NoiseSample, NoiseVerdict, Report, Status, TestReport, VersionInfo,
};

const GIB: f64 = 1_073_741_824.0;
const MIB: f64 = 1_048_576.0;

/// The widths of the columns of the results
const ID: usize = 18;
const TITLE: usize = 37;
const UNIT: usize = 10;
const CELL: usize = 16;

/// A score with four digits that mean something
#[must_use]
pub fn number(value: f64) -> String {
    match value.abs() {
        v if v >= 1000.0 => format!("{value:.0}"),
        v if v >= 100.0 => format!("{value:.1}"),
        v if v >= 10.0 => format!("{value:.2}"),
        _ => format!("{value:.3}"),
    }
}

fn plural(count: u32, what: &str) -> String {
    if count == 1 { format!("1 {what}") } else { format!("{count} {what}s") }
}

/// What measures: one line
#[must_use]
pub fn version(version: &VersionInfo) -> String {
    let debug = if version.profile == "release" { "" } else { ", DEBUG BUILD" };
    format!("{} {} (benchmark {}, {}, {}{debug})\n", version.name, version.version, version.benchmark, version.target, version.rustc)
}

/// The version with the implementations of the algorithms
#[must_use]
pub fn version_details(info: &VersionInfo) -> String {
    let mut out = version(info);
    out.push_str("\nALGORITHMS\n");
    for algorithm in &info.algorithms {
        _ = writeln!(out, "  {:<24}{} {}", algorithm.name, algorithm.implementation, algorithm.version);
    }
    out
}

#[must_use]
pub fn environment(env: &Environment) -> String {
    let mut out = String::from("\nENVIRONMENT\n");
    let mut line = |name: &str, value: String| _ = writeln!(out, "  {name:<14}{value}");
    line("Host", env.hostname.clone());
    line("System", if env.kernel.is_empty() { env.os.clone() } else { format!("{}, kernel {}", env.os, env.kernel) });
    let cores = env.cpus_physical.map_or_else(String::new, |cores| format!(", {}", plural(cores, "core")));
    let usable = if env.cpus == env.cpus_logical { String::new() } else { format!(", {} of them for this program", env.cpus) };
    line("CPU", format!("{}, {}{cores}{usable}, {}", env.cpu_model, plural(env.cpus_logical, "logical CPU"), env.arch));
    line(
        "Memory",
        format!(
            "{:.1} GiB, {:.1} GiB free, {:.1} GiB of swap",
            env.memory_bytes as f64 / GIB,
            env.memory_available_bytes as f64 / GIB,
            env.swap_bytes as f64 / GIB
        ),
    );
    let layers: Vec<String> = [
        env.virtualization.as_ref().map(|name| format!("a virtual machine of {name}")),
        env.container.as_ref().map(|name| format!("a container of {name}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    line("Kind", if layers.is_empty() { "no hypervisor or container was found".into() } else { layers.join(", ") });
    let disk = match (&env.work_dir_filesystem, env.work_dir_free_bytes) {
        (Some(filesystem), Some(free)) => format!(" ({filesystem}, {:.1} GiB free)", free as f64 / GIB),
        _ => String::new(),
    };
    line("Work folder", format!("{}{disk}", env.work_dir));
    out
}

/// The head of the table of the noise
#[must_use]
pub fn listening(seconds: f64) -> String {
    format!(
        "\nBACKGROUND NOISE, {} s\n{:>14}{:>14}{:>14}\n",
        number(seconds).trim_end_matches('0').trim_end_matches('.'),
        "CPUs busy",
        "disks read",
        "disks write"
    )
}

#[must_use]
pub fn noise_sample(sample: &NoiseSample) -> String {
    format!(
        "{:>12} %{:>8} MiB/s{:>8} MiB/s\n",
        format!("{:.1}", sample.cpu_busy_pct),
        format!("{:.1}", sample.disk_read_bytes_per_sec / MIB),
        format!("{:.1}", sample.disk_write_bytes_per_sec / MIB)
    )
}

/// What the listening has found
#[must_use]
pub fn noise_verdict(noise: &NoiseReport) -> String {
    let mut out = String::new();
    let load = noise.load_average.as_ref().map_or_else(String::new, |load| {
        format!(", load average {}", load.iter().map(|l| format!("{l:.2}")).collect::<Vec<_>>().join(" "))
    });
    _ = writeln!(out, "  Jitter of the CPU time {:.1} %{load}", noise.cpu_jitter_pct);
    if !noise.top_processes.is_empty() {
        let top: Vec<String> = noise.top_processes.iter().map(|p| format!("{} {:.0} %", p.name, p.cpu_pct)).collect();
        _ = writeln!(out, "  Most active: {}", top.join(", "));
    }
    match noise.verdict {
        NoiseVerdict::Quiet => out.push_str("  The environment is quiet.\n"),
        NoiseVerdict::Noisy => out.push_str("  The environment is NOISY, the scores can be lower than they should be:\n"),
        NoiseVerdict::Busy => out.push_str("  The environment is BUSY, the scores tell little about it:\n"),
    }
    for reason in &noise.reasons {
        _ = writeln!(out, "    - {reason}");
    }
    out
}

#[must_use]
pub fn noise(noise: &NoiseReport) -> String {
    let mut out = listening(noise.seconds.round());
    noise.samples.iter().for_each(|sample| out.push_str(&noise_sample(sample)));
    out + &noise_verdict(noise)
}

fn workers_title(group: &GroupReport, workers: u32) -> String {
    plural(workers, &group.worker_title)
}

/// The head of the table of a group
#[must_use]
pub fn group_head(group: &GroupReport) -> String {
    let mut out = format!("\n{:<width$}", group.title.to_uppercase(), width = 2 + ID + TITLE + UNIT);
    for workers in &group.workers {
        _ = write!(out, "{:>CELL$}", workers_title(group, *workers));
    }
    if group.workers.len() > 1 {
        _ = write!(out, "{:>10}", "speedup");
    }
    out + "\n"
}

/// The begin of the line of a test, without the results
#[must_use]
pub fn test_label(test: &TestReport) -> String {
    format!("  {:<ID$}{:<TITLE$}{:<UNIT$}", test.id, test.title, test.unit)
}

/// One result of the line
#[must_use]
pub fn cell(measurement: &Measurement) -> String {
    let text = match (measurement.status, measurement.score) {
        (Status::Ok, Some(score)) => match measurement.deviation_pct {
            Some(deviation) => format!("{} ±{deviation:.0}%", number(score)),
            None => number(score),
        },
        (Status::Skipped, _) => "-".into(),
        _ => "FAILED".into(),
    };
    format!("{text:>CELL$}")
}

/// The end of the line of a test: how much more the last number of workers does than the first one, and what went wrong
#[must_use]
pub fn test_tail(test: &TestReport) -> String {
    let mut out = String::new();
    if let [first, .., last] = test.results.as_slice()
        && let (Some(one), Some(many)) = (first.score, last.score)
    {
        _ = write!(out, "{:>10}", format!("x{}", number(many / one)));
    }
    out.push('\n');
    let mut told: Vec<&str> = vec![];
    for result in &test.results {
        if let Some(message) = result.message.as_deref().filter(|m| !told.contains(m)) {
            _ = writeln!(out, "  {:<ID$}! {message}", "");
            told.push(message);
        }
    }
    out
}

#[must_use]
pub fn test(test: &TestReport) -> String {
    test_label(test) + &test.results.iter().map(cell).collect::<String>() + &test_tail(test)
}

/// The means of the groups
#[must_use]
pub fn scores(groups: &[GroupReport]) -> String {
    let mut out = String::from("\nSCORES, the weighted geometric means of the groups: 1.00 is the nominal computer of the benchmark\n");
    for group in groups {
        _ = write!(out, "  {:<18}", group.title);
        if group.geomeans.iter().all(|mean| mean.value.is_none()) {
            out.push_str("no score, it needs all tests of the group\n");
            continue;
        }
        for mean in &group.geomeans {
            let value = mean.value.map_or_else(|| "-".into(), number);
            _ = write!(out, "{:<28}", format!("{}: {value}", workers_title(group, mean.workers)));
        }
        out = out.trim_end().to_owned() + "\n";
    }
    out
}

/// The warnings, and how long the run took
#[must_use]
pub fn end(report: &Report) -> String {
    let mut out = String::new();
    if !report.warnings.is_empty() {
        out.push_str("\nWARNINGS\n");
        for warning in &report.warnings {
            _ = writeln!(out, "  - {warning}");
        }
    }
    _ = writeln!(out, "\nThe run took {:.0} s, from {} to {}", report.duration_sec, report.started_at, report.finished_at);
    out
}

/// The whole report
#[must_use]
pub fn report(report: &Report) -> String {
    let mut out = version(&report.version) + &environment(&report.environment);
    if let Some(heard) = &report.noise {
        out.push_str(&noise(heard));
    }
    for group in &report.groups {
        out.push_str(&group_head(group));
        group.tests.iter().for_each(|t| out.push_str(&test(t)));
    }
    out + &scores(&report.groups) + &end(report)
}

/// Everything that can be measured
#[must_use]
pub fn catalog(catalog: &Catalog) -> String {
    let mut out = String::new();
    for target in &catalog.targets {
        _ = writeln!(out, "TARGET {}: {}", target.id, target.title);
        for group in &target.groups {
            let workers: Vec<String> = group.default_workers.iter().map(u32::to_string).collect();
            _ = writeln!(out, "\n  {} ({}), by default with {} {}s", group.id, group.title, workers.join(" and "), group.worker_title);
            for test in &group.tests {
                let note = match (&test.note, test.weight == 0.0) {
                    (Some(note), _) => format!("  [not here: {note}]"),
                    (None, true) => "  [not in the score]".into(),
                    (None, false) => String::new(),
                };
                _ = writeln!(out, "    {:<ID$}{:<TITLE$}{:<UNIT$}{note}", test.id, test.title, test.unit);
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use pt_bench_sdk::models::{GeoMean, RunSpec};

    use super::*;

    pub fn sample_report() -> Report {
        let result = |workers, score: Option<f64>, message: Option<&str>| Measurement {
            workers,
            status: match (score, message) {
                (Some(_), _) => Status::Ok,
                (None, Some(m)) if m.starts_with("only") => Status::Skipped,
                _ => Status::Failed,
            },
            score,
            samples: score.into_iter().collect(),
            deviation_pct: None,
            duration_sec: 5.0,
            started_at: "2026-12-31T10:00:00.000+01:00".into(),
            finished_at: "2026-12-31T10:00:05.000+01:00".into(),
            message: message.map(str::to_owned),
        };
        let test = |id: &str, title: &str, unit: &str, results| TestReport {
            id: id.into(),
            title: title.into(),
            unit: unit.into(),
            weight: 1.0,
            nominal: 20.0,
            params: Default::default(),
            results,
        };
        Report {
            version: crate::version(),
            spec: RunSpec::default(),
            target: "environment".into(),
            environment: Environment {
                hostname: "box".into(),
                os: "Linux (Debian GNU/Linux 13)".into(),
                kernel: "6.12.0".into(),
                arch: "x86_64".into(),
                cpu_model: "Some CPU".into(),
                cpus: 8,
                cpus_logical: 16,
                cpus_physical: Some(8),
                memory_bytes: 32 << 30,
                memory_available_bytes: 30 << 30,
                swap_bytes: 0,
                virtualization: Some("KVM".into()),
                container: None,
                work_dir: "/tmp/pt-bench-1".into(),
                work_dir_filesystem: Some("ext4".into()),
                work_dir_free_bytes: Some(100 << 30),
            },
            noise: Some(NoiseReport {
                seconds: 1.0,
                samples: vec![NoiseSample {
                    seconds: 1.0,
                    cpu_busy_pct: 31.25,
                    disk_read_bytes_per_sec: 0.0,
                    disk_write_bytes_per_sec: 3.0 * MIB,
                }],
                cpu_busy_pct: 31.25,
                disk_read_bytes_per_sec: 0.0,
                disk_write_bytes_per_sec: 3.0 * MIB,
                load_average: Some(vec![2.5, 1.0, 0.5]),
                cpu_jitter_pct: 1.26,
                top_processes: vec![pt_bench_sdk::models::ProcessLoad { name: "cc1".into(), pid: 7, cpu_pct: 250.0 }],
                verdict: NoiseVerdict::Busy,
                reasons: vec!["other programs use 31.2 % of the CPUs, that is 2.5 of 8".into()],
            }),
            groups: vec![GroupReport {
                id: "cpu".into(),
                title: "CPU".into(),
                worker_title: "thread".into(),
                workers: vec![1, 8],
                tests: vec![
                    test("gzip", "gzip -9 of 16 MiB of text", "MiB/s", vec![result(1, Some(25.5), None), result(8, Some(190.123), None)]),
                    test(
                        "vector",
                        "wide vectors, 512 bits",
                        "M ops/s",
                        vec![result(1, None, Some("only newer CPUs have these instructions")); 2],
                    ),
                    test(
                        "json",
                        "parsing of a 64 KiB JSON document",
                        "MiB/s",
                        vec![result(1, Some(1234.56), None), result(8, None, Some("broken"))],
                    ),
                ],
                geomeans: vec![GeoMean { workers: 1, value: Some(1.275) }, GeoMean { workers: 8, value: None }],
                skipped: None,
            }],
            warnings: vec!["the environment was busy before the tests".into()],
            started_at: "2026-12-31T10:00:00.000+01:00".into(),
            finished_at: "2026-12-31T10:01:00.000+01:00".into(),
            duration_sec: 60.2,
        }
    }

    #[test]
    fn a_number_has_four_digits() {
        let texts: Vec<String> = [12650.4, 812.44, 25.5, 1.2751, 0.0123].into_iter().map(number).collect();
        assert_eq!(texts, ["12650", "812.4", "25.50", "1.275", "0.012"]);
    }

    #[test]
    fn the_report_is_a_readable_text() {
        let text = report(&sample_report());
        let expected = "
ENVIRONMENT
  Host          box
  System        Linux (Debian GNU/Linux 13), kernel 6.12.0
  CPU           Some CPU, 16 logical CPUs, 8 cores, 8 of them for this program, x86_64
  Memory        32.0 GiB, 30.0 GiB free, 0.0 GiB of swap
  Kind          a virtual machine of KVM
  Work folder   /tmp/pt-bench-1 (ext4, 100.0 GiB free)

BACKGROUND NOISE, 1 s
     CPUs busy    disks read   disks write
        31.2 %     0.0 MiB/s     3.0 MiB/s
  Jitter of the CPU time 1.3 %, load average 2.50 1.00 0.50
  Most active: cc1 250 %
  The environment is BUSY, the scores tell little about it:
    - other programs use 31.2 % of the CPUs, that is 2.5 of 8

CPU                                                                        1 thread       8 threads   speedup
  gzip              gzip -9 of 16 MiB of text            MiB/s                25.50           190.1    x7.456
  vector            wide vectors, 512 bits               M ops/s                  -               -
                    ! only newer CPUs have these instructions
  json              parsing of a 64 KiB JSON document    MiB/s                 1235          FAILED
                    ! broken

SCORES, the weighted geometric means of the groups: 1.00 is the nominal computer of the benchmark
  CPU               1 thread: 1.275             8 threads: -

WARNINGS
  - the environment was busy before the tests

The run took 60 s, from 2026-12-31T10:00:00.000+01:00 to 2026-12-31T10:01:00.000+01:00
";
        let (first, rest) = text.split_once('\n').unwrap();
        assert!(first.starts_with("pt-bench ") && first.contains("(benchmark 1.0, "), "{first}");
        assert_eq!(rest, expected, "\n{rest}");
    }

    #[test]
    fn a_report_with_iterations_shows_the_deviation() {
        let mut report = sample_report();
        report.groups[0].tests[0].results[0].deviation_pct = Some(2.6);
        assert!(test(&report.groups[0].tests[0]).contains("     25.50 ±3%"));
    }

    #[test]
    fn the_catalog_lists_the_tests() {
        let text = catalog(&crate::catalog());
        assert!(text.starts_with("TARGET environment: "), "{text}");
        assert!(text.contains("\n  storage (Storage), by default with 1 and 32 I/O threads\n"), "{text}");
        assert!(text.contains("    gzip              gzip -9 of 16 MiB of text            MiB/s"), "{text}");
        assert!(text.contains("    json              parsing of a 64 KiB JSON document    MiB/s"), "{text}");
    }
}
