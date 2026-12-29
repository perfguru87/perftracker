//! The verdicts: what a job says about the product, and what the runs of its suite say together.
//!
//! - A line is a test with all its points on the X axis. It has an answer to each check, see `CLIENT` and the next ones.
//! - A group of tests has the worst answers of its lines, and a job has the worst ones of its groups: the strip.
//! - A suite is a name with a profile and a host: the results of another profile or of another computer can't be compared. The
//!   title of a job is not a part of it, people write there what is special in this run.
//!
//! Only main runs are compared, see `Suite::main`: a short check with few of the tests says little. A run that has ended early
//! can be a main one: a long run that broke knows more than a short one that did not.
//!
//! - Where more workers give nothing more is not a problem by itself, each product has such a place. It is told next to the
//!   verdicts, see `scaling`, also if the suite expects nothing.
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::Duration;
use sea_orm::{ColumnTrait, FromQueryResult, JsonValue, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::{Q, all_of, int4};
use crate::entity::{env_node, job};
use crate::error::{Error, Res};
use crate::growth;
use crate::job as jobs;
use crate::limits::heavy;
use crate::py::{self, J, Time, time_drf};
use crate::results::{self, Family};
use crate::{env_node as env, expectations, hosts, obj, problem as problems, project as projects};

/// The checks, in the order of the strip
const CLIENT: usize = 0;
const ERRORS: usize = 1;
const START: usize = 2;
const DATA: usize = 3;
const WORKERS: usize = 4;
const CONNECTIONS: usize = 5;
const LIMITS: usize = 6;
const CHECKS: usize = 7;

/// The answers
const PROVED: u8 = b'p';
const DISPROVED: u8 = b'd';
/// A check of the test itself has failed, for example the client was at its limit: the result says nothing about the product
const NOT_VALID: u8 = b'n';
/// Not as expected, but by less than the noise of the line
const UNSURE: u8 = b'u';
const NOT_MEASURED: u8 = b'm';
/// The suite does not say what it expects
const NONE: u8 = b'e';
/// From the worst one
const ORDER: [u8; 6] = [DISPROVED, NOT_VALID, UNSURE, PROVED, NOT_MEASURED, NONE];

/// So many first points of a line are its start, the other ones say how it scales
const FEW: usize = 3;
/// The main runs that are compared, and all runs in the table of a suite
const HISTORY: usize = 8;
/// So many runs after a job are looked at to know its noise
const LATER: usize = 4;
const RUNS: usize = 30;
/// The biggest run is looked for in the latest ones, so that a suite can become smaller
const LATEST: usize = 10;
/// A main run has at least such a part of the tests of the biggest one: 1/3
const MAIN_PART: i64 = 3;
/// More workers must give at least such a gain, or the product has stopped to scale
const GAIN: f64 = 1.25;
/// And there must be so many times more of them: nobody expects much from 9 workers instead of 8
const MORE: i64 = 2;
/// So many results that can't be trusted make a line unsure: 1 of 3. The other results of the line still say enough with less
const NOT_VALID_PART: usize = 3;
/// A moment that is bad for so many charts, and such a part of all of them, is about the computer: 3%
const MOMENT: usize = 3;
const MOMENT_PART: f64 = 0.03;
/// The failed results of one check of the load that the evidence shows
const MAX_POINTS: usize = 50;
/// A problem that comes and goes so many times is a noise
const FLIPS: usize = 3;
/// With less runs nothing is typical
const TYPICAL_RUNS: usize = 3;
const CACHE: usize = 300;
const PER_PAGE: usize = 50;
pub const MAX_JOBS: usize = 25;

type Answers = [u8; CHECKS];

/// A test with all its points in one job
pub struct Line {
    group: String,
    /// The name of the test without the number of workers, and this number with its unit. 0: there is no number
    title: String,
    number: i64,
    clients: String,
    tag: String,
    metrics: String,
    less_better: bool,
    /// What the X axis is about: a check, or None if it has no numbers
    axis: Option<usize>,
    unit: String,
    answers: Answers,
    /// The suite expects something from the product here. The guards are about the test itself
    expects: bool,
    /// Its results are compared with a number, and not only with the shape of the chart. A bound on the load of the CPU or the
    /// disk is not such a number
    has_limit: bool,
    expected: String,
    points: Vec<(String, f64)>,
    /// The same points by the numbers of the X axis
    numbers: Vec<(f64, f64)>,
    broken: Option<Broken>,
    /// What is wrong in words, by the check
    texts: [String; CHECKS],
    /// How far the worst point is out of what is expected, as a part of the expected value
    excess: [f64; CHECKS],
    load: Vec<J>,
    /// The places of the results that are out of the zone and are not a problem, because the line came back
    glitches: Vec<String>,
}

/// The results of a line after the run broke, see `results::mark_broken`
struct Broken {
    /// The id of the first one, and its place on the X axis
    first: i32,
    at: String,
    count: usize,
}

/// By the id of a job: when its results have arrived, and its lines
pub type Cache = HashMap<i32, (Time, std::sync::Arc<Vec<Line>>)>;

/// '1000 events' is an amount of data, '64 workers' and '64 connections' are clients. A time is like the data: both grow
fn axis(family: &Family) -> Option<usize> {
    family.numbers.as_ref()?;
    let unit = family.x_unit.to_lowercase();
    Some(if unit.contains("in db") { DATA } else { clients(&unit).unwrap_or(DATA) })
}

fn clients(unit: &str) -> Option<usize> {
    let word = |list: &[&str]| unit.split(|c: char| !c.is_alphanumeric()).any(|w| list.contains(&w.trim_end_matches('s')));
    if word(&["connection", "session", "stream"]) {
        Some(CONNECTIONS)
    } else if word(&["worker", "thread", "client", "user", "proce", "processe"]) {
        Some(WORKERS)
    } else {
        None
    }
}

fn worst(answers: impl Iterator<Item = u8>) -> u8 {
    answers.min_by_key(|a| ORDER.iter().position(|o| o == a)).unwrap_or(NONE)
}

/// A number for a person: 4 digits are enough
fn short(value: f64) -> String {
    let digits = if value == 0.0 { 0.0 } else { value.abs().log10().floor() + 1.0 };
    let round = 10f64.powf((4.0 - digits).max(0.0));
    let rounded = (value * round).round() / round;
    rounded.to_string()
}

fn of_points(points: &[usize], scores: &[Option<f64>], not_valid: &[bool], out: &[usize]) -> u8 {
    if points.iter().any(|n| out.contains(n)) {
        DISPROVED
    } else if points.iter().any(|n| scores[*n].is_some()) {
        PROVED
    } else if points.iter().any(|n| not_valid[*n]) {
        NOT_VALID
    } else if points.is_empty() {
        NONE
    } else {
        NOT_MEASURED
    }
}

/// Of some verdicts of the load: (how many are proved, disproved, not measured)
fn of_counts((proved, disproved, not_measured): (usize, usize, usize)) -> u8 {
    match (proved, disproved, not_measured) {
        (_, 1.., _) => DISPROVED,
        (1.., ..) => PROVED,
        (_, _, 1..) => NOT_MEASURED,
        _ => NONE,
    }
}

/// The same expectation at all points of a line, with the worst value of them
fn load_of(line: &[Option<results::Cell>], x: &[String]) -> Vec<J> {
    struct Load {
        first: JsonValue,
        guard: bool,
        counts: (usize, usize, usize),
        worst: Option<(f64, String, i32)>,
        /// The numbers of the results where it is measured, and the ones of them where it is not as expected
        known: Vec<usize>,
        failed: Vec<usize>,
        points: Vec<J>,
    }
    let mut ret: Vec<Load> = vec![];
    for (at, (cell, x)) in line.iter().zip(x).enumerate() {
        let id = cell.as_ref().map_or(0, |c| c.id);
        let list = cell.as_ref().and_then(|c| c.expectations.as_ref()).and_then(|e| e.as_array());
        for e in list.into_iter().flatten() {
            let n = ret.iter().position(|l| ["what", "op", "bound", "guard"].iter().all(|k| l.first[*k] == e[*k])).unwrap_or(ret.len());
            if n == ret.len() {
                ret.push(Load {
                    first: e.clone(),
                    guard: e["guard"].as_bool() == Some(true),
                    counts: (0, 0, 0),
                    worst: None,
                    known: vec![],
                    failed: vec![],
                    points: vec![],
                });
            }
            let load = &mut ret[n];
            match e["verdict"].as_str() {
                Some(expectations::PROVED) => {
                    load.counts.0 += 1;
                    load.known.push(at);
                }
                Some(expectations::DISPROVED) => {
                    load.counts.1 += 1;
                    load.known.push(at);
                    load.failed.push(at);
                    if load.points.len() < MAX_POINTS {
                        load.points.push(J::List(vec![x.as_str().into(), J::from(&e["value"]), i64::from(id).into()]));
                    }
                }
                _ => load.counts.2 += 1,
            }
            if let Some(value) = e["value"].as_f64() {
                let bound = e["bound"].as_f64().unwrap_or_default();
                // How bad it is: far on the wrong side of the bound, and on any side of it for '='
                let bad = |value: f64| match e["op"].as_str() {
                    Some(op) if op.starts_with('<') => value,
                    Some(op) if op.starts_with('>') => -value,
                    _ => (value - bound).abs(),
                };
                if load.worst.as_ref().is_none_or(|w| bad(value) > bad(w.0)) {
                    load.worst = Some((value, x.clone(), id));
                }
            }
        }
    }
    let json = |l: Load| {
        // One moment over a bound is a glitch as in a chart. But a deadlock or a lost row must never be there
        let is_exact = l.first["op"].as_str() == Some("=");
        let is_glitch = !l.guard && !is_exact && l.known.len() > 1 && growth::without_glitches(&l.known, &l.failed).is_empty();
        let counts = if is_glitch { (l.counts.0 + l.counts.1, 0, l.counts.2) } else { l.counts };
        obj! {
            "what" => J::from(&l.first["what"]), "op" => J::from(&l.first["op"]), "bound" => J::from(&l.first["bound"]),
            "unit" => J::from(&l.first["unit"]), "because" => J::from(&l.first["because"]), "guard" => l.guard,
            "value" => l.worst.as_ref().map(|w| w.0), "test" => l.worst.as_ref().map(|w| i64::from(w.2)), "at" => l.worst.map(|w| w.1),
            "answer" => (of_counts(counts) as char).to_string(), "failed" => l.failed.len() as i64, "of" => l.known.len() as i64,
            "points" => J::List(l.points),
        }
    };
    ret.into_iter().map(json).collect()
}

/// None if the job has no results of this line
fn line_of(family: &Family, n: usize, speedup: &J) -> Option<Line> {
    let flavour = &family.flavours[n];
    let cells = &flavour.cells[0];
    let known: Vec<usize> = (0..cells.len()).filter(|n| cells[*n].is_some()).collect();
    if known.is_empty() {
        return None;
    }
    let scores = results::scores(cells);
    let not_valid: Vec<bool> = cells.iter().map(|c| c.as_ref().is_some_and(|c| !c.not_valid.is_empty())).collect();
    let bad_cells: Vec<bool> = cells.iter().map(|c| c.as_ref().is_some_and(|c| c.is_bad() && !c.broken)).collect();
    let numbers = |j: &J| -> Vec<usize> { j.as_list().into_iter().flatten().filter_map(|n| usize::try_from(n.as_int()?).ok()).collect() };
    let at = |n: usize| if family.x[n].is_empty() { String::new() } else { format!(" at {}", family.x[n]) };
    let unit = if family.metrics.is_empty() { String::new() } else { format!(" {}", family.metrics) };
    let mut answers = [NONE; CHECKS];
    let mut texts: [String; CHECKS] = Default::default();
    let mut excess = [0.0f64; CHECKS];

    let load = load_of(cells, &family.x);
    for (check, guard) in [(CLIENT, true), (LIMITS, false)] {
        let own: Vec<&J> = load.iter().filter(|l| l.get("guard").is_true() == guard).collect();
        let count = |a: &str| own.iter().filter(|l| l.get("answer").as_str() == Some(a)).count();
        answers[check] = of_counts((count("p"), count("d"), count("m")));
        if let Some(l) = own.iter().find(|l| l.get("answer").as_str() == Some("d")) {
            let text = |k: &str| l.get(k).as_str().unwrap_or_default().to_owned();
            let unit = Some(text("unit")).filter(|u| !u.is_empty()).map(|u| format!(" {u}")).unwrap_or_default();
            let (value, bound) = (py::number(l.get("value")), py::number(l.get("bound")));
            texts[check] = format!("{} is {}{unit}, expected {} {}{unit}", text("what"), short(value), text("op"), short(bound));
        }
    }
    let unusable = not_valid.iter().filter(|n| **n).count();
    if unusable * NOT_VALID_PART >= known.len() {
        answers[CLIENT] = NOT_VALID;
    } else if answers[CLIENT] == DISPROVED {
        answers[CLIENT] = PROVED;
        texts[CLIENT].clear();
    }
    let errors: i64 = cells.iter().flatten().filter(|c| !c.broken).map(|c| i64::from(c.errors.max(i32::from(c.failed)))).sum();
    let broken: Vec<(i32, usize)> = known.iter().filter_map(|n| cells[*n].as_ref().filter(|c| c.broken).map(|c| (c.id, *n))).collect();
    answers[ERRORS] = if errors > 0 {
        DISPROVED
    } else if broken.len() == known.len() {
        NOT_MEASURED
    } else {
        PROVED
    };
    if errors > 0 {
        let points = bad_cells.iter().filter(|b| **b).count();
        texts[ERRORS] = format!("{errors} error{} in {points} of {} results", if errors == 1 { "" } else { "s" }, known.len());
    }

    let axis = axis(family);
    let expected = &flavour.expected[0];
    let zone = growth::check(expected, family.less_better, family.numbers.as_deref(), &scores, &bad_cells);
    let is_expected = !zone.is_null() && zone.get("growth").as_str() != Some(growth::NO_JUMP);
    let glitches = numbers(zone.get("tolerated")).into_iter().map(|n| family.x[n].clone()).collect();
    if !zone.is_null() {
        let out = numbers(zone.get("out"));
        let limit = |side: &str, n: usize| zone.get(side).as_list().and_then(|l| l.get(n)).filter(|v| !v.is_null()).map(py::number);
        // How far a point is out of the zone, and the border of it
        let far = |n: usize| -> Option<(f64, String)> {
            let value = scores[n]?;
            let part = |by: f64, of: f64| if of == 0.0 { f64::INFINITY } else { by / of.abs() };
            match (limit("low", n), limit("high", n)) {
                (_, Some(high)) if value > high => Some((part(value - high, high), format!("at most {}", short(high)))),
                (Some(low), _) if value < low => Some((part(low - value, low), format!("at least {}", short(low)))),
                _ => None,
            }
        };
        let (start, rest) = known.split_at(if axis.is_some() { known.len().min(FEW) } else { known.len() });
        for (check, points) in [(START, start), (axis.unwrap_or(START), rest)] {
            // Without an expectation only the jump is known
            if (check == START && points.is_empty()) || (!is_expected && !points.iter().any(|n| out.contains(n))) {
                continue;
            }
            answers[check] = of_points(points, &scores, &not_valid, &out);
            let bad: Vec<usize> = points.iter().copied().filter(|n| out.contains(n)).collect();
            let found = bad.iter().filter_map(|n| Some((far(*n)?, *n))).max_by(|a, b| a.0.0.total_cmp(&b.0.0));
            if let Some(((by, border), n)) = found {
                excess[check] = by;
                let more =
                    if bad.len() > 1 { format!(". {} of {} points are out of the zone", bad.len(), points.len()) } else { String::new() };
                // The line that fits the points can go below zero, and such a limit says nothing to a person
                let expected = if limit("high", n).is_some_and(|high| high <= 0.0) {
                    "above the expected zone".to_owned()
                } else {
                    format!("expected {border}")
                };
                let more = if is_expected {
                    more
                } else {
                    ". The suite expects nothing from this chart, but the results before it were steady".to_owned()
                };
                texts[check] = format!("{}{unit}{}, {expected}{more}", short(scores[n].unwrap_or_default()), at(n));
            }
        }
    }
    let gain = speedup.as_list().and_then(|l| l.first()).filter(|s| !s.is_null());
    if let Some(gain) = gain {
        let check = clients(&family.unit).unwrap_or(WORKERS);
        let (out, times) = (numbers(gain.get("out")), py::number(gain.get("times")));
        let one = family.flavours.iter().find(|f| f.number == 1).map(|f| results::scores(&f.cells[0])).unwrap_or_default();
        answers[check] = worst([answers[check], of_points(&known, &scores, &not_valid, &out)].into_iter());
        let real = |n: usize| {
            let (one, own) = (one.get(n).copied().flatten()?, scores[n]?);
            Some(if family.less_better { one / own } else { own / one }).filter(|r| r.is_finite() && *r > 0.0)
        };
        if let Some((real, n)) = out.iter().filter_map(|n| Some((real(*n)?, *n))).min_by(|a, b| a.0.total_cmp(&b.0)) {
            let by = times / real - 1.0;
            if by > excess[check] {
                excess[check] = by;
                texts[check] = format!("{} times better than with one{}, expected at least {} times", short(real), at(n), short(times));
            }
        }
    }
    let mut text = vec![];
    if is_expected {
        text.push(format!("{}, within {}%", expected.growth, short(py::number(zone.get("threshold")))));
        if let Some(limit) = expected.limit {
            text.push(format!("at {} {}{unit}", if family.less_better { "most" } else { "least" }, short(limit)));
        }
    }
    if let Some(gain) = gain {
        text.push(format!("{} times better than with one", short(py::number(gain.get("times")))));
    }
    Some(Line {
        group: family.group.clone(),
        title: family.title.clone(),
        number: flavour.number,
        clients: family.unit.clone(),
        tag: flavour.tag.clone(),
        metrics: family.metrics.clone(),
        less_better: family.less_better,
        axis,
        unit: family.x_unit.clone(),
        answers,
        expects: is_expected || gain.is_some() || load.iter().any(|l| !l.get("guard").is_true()),
        has_limit: expected.has_limit() || gain.is_some(),
        expected: text.join("; "),
        points: known.iter().filter_map(|n| Some((family.x[*n].clone(), scores[*n]?))).collect(),
        numbers: known.iter().filter_map(|n| Some((family.numbers.as_ref()?[*n], scores[*n]?))).collect(),
        broken: broken.iter().min().map(|(first, n)| Broken { first: *first, at: family.x[*n].clone(), count: broken.len() }),
        texts,
        excess,
        load,
        glitches,
    })
}

/// The results of a job that has ended do not change, so its tests are read only once
async fn lines<R: DBRunner>(app: &App, q: Q<'_, R>, job: &job::Model) -> Res<std::sync::Arc<Vec<Line>>> {
    let known = app.suites.lock().ok().and_then(|c| c.get(&job.id).filter(|c| c.0 == job.upload).map(|c| c.1.clone()));
    if let Some(known) = known {
        return Ok(known);
    }
    let families = results::families(app, q, std::slice::from_ref(job), 0, false).await?;
    let found: Vec<Line> = heavy(|| {
        let of_family = |f: &Family| -> Vec<Line> { f.speedups().iter().enumerate().filter_map(|(n, s)| line_of(f, n, s)).collect() };
        families.iter().flat_map(of_family).collect()
    });
    let found = std::sync::Arc::new(found);
    if let Ok(mut cache) = app.suites.lock() {
        if cache.len() >= CACHE {
            cache.clear();
        }
        cache.insert(job.id, (job.upload, found.clone()));
    }
    Ok(found)
}

type Key<'a> = (&'a str, &'a str, &'a str, bool);

fn key(l: &Line) -> Key<'_> {
    (&l.group, &l.tag, &l.metrics, l.less_better)
}

fn index(lines: &[Line]) -> HashMap<Key<'_>, &Line> {
    lines.iter().map(|l| (key(l), l)).collect()
}

/// How far a typical point of a line is from the same point of another run, as a part of it. Not the change of the whole line:
/// points that go up and down would hide each other there
fn spread(line: &Line, old: &Line) -> Option<f64> {
    let old: HashMap<&str, f64> = old.points.iter().map(|p| (p.0.as_str(), p.1)).collect();
    let mut all: Vec<f64> = line
        .points
        .iter()
        .filter_map(|(x, y)| Some((y / old.get(x.as_str()).filter(|o| **o != 0.0)? - 1.0).abs()))
        .filter(|r| r.is_finite())
        .collect();
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}

/// How many times the points of a line are bigger than in another run, the median. None if they have no common points
fn ratio(new: &Line, old: &Line) -> Option<f64> {
    let old: HashMap<&str, f64> = old.points.iter().map(|(x, y)| (x.as_str(), *y)).collect();
    let mut all: Vec<f64> =
        new.points.iter().filter_map(|(x, y)| Some(y / old.get(x.as_str()).filter(|o| **o > 0.0)?)).filter(|r| r.is_finite()).collect();
    all.sort_by(f64::total_cmp);
    let half = all.len() / 2;
    match all.len() {
        0 => None,
        n if n % 2 == 1 => Some(all[half]),
        _ => Some(f64::midpoint(all[half - 1], all[half])),
    }
}

fn median(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}

/// Is it an amount of work per second: 'tasks/sec', 'MB/s', 'rps'
fn is_rate(metrics: &str) -> bool {
    let metrics = metrics.to_lowercase();
    ["/s", "per s"].iter().any(|w| metrics.contains(w))
        || metrics.split(|c: char| !c.is_alphanumeric()).any(|w| ["rps", "qps", "tps", "iops", "ops"].contains(&w))
}

/// 'Create a task, rate' and 'Create a task, latency' are the same operation
fn operation(name: &str) -> &str {
    match name.rsplit_once(", ") {
        Some((head, "rate" | "throughput" | "latency" | "time" | "duration")) => head,
        _ => name,
    }
}

/// The results of one test by the number of its workers. They are in the names of the tests, or on the X axis. At other places
/// of the X axis the results can be other ones, so only the places that all lines have are used
fn by_clients(lines: &[&Line]) -> Vec<(i64, f64)> {
    if let [line] = lines
        && matches!(line.axis, Some(WORKERS | CONNECTIONS))
    {
        return line.numbers.iter().map(|(x, y)| (*x as i64, *y)).collect();
    }
    let lines: Vec<&&Line> = lines.iter().filter(|l| l.number > 0 && clients(&l.clients.to_lowercase()).is_some()).collect();
    let points: Vec<HashMap<&str, f64>> = lines.iter().map(|l| l.points.iter().map(|p| (p.0.as_str(), p.1)).collect()).collect();
    let is_common = |x: &str| points.iter().all(|p| p.contains_key(x));
    let value = |l: &Line| median(l.points.iter().filter(|p| is_common(&p.0)).map(|p| p.1).collect());
    lines.iter().filter_map(|l| Some((l.number, value(l)?))).collect()
}

/// The number of workers after which more of them give almost nothing: (its place, the gain of the most workers against it)
fn stops_at(rates: &[(i64, f64)]) -> Option<(usize, f64)> {
    let (most, last) = *rates.last()?;
    let is_end = |n: usize| {
        let (workers, rate) = rates[n];
        workers > 0 && rate > 0.0 && workers.saturating_mul(MORE) <= most && rates[n + 1..].iter().all(|r| r.1 < rate * GAIN)
    };
    (0..rates.len()).find(|n| is_end(*n)).map(|n| (n, last / rates[n].1))
}

/// Where the tests stop to scale. Null if no test has different numbers of workers
fn scaling(lines: &[Line]) -> J {
    struct Stop<'a> {
        line: &'a Line,
        from: i64,
        to: i64,
        gain: f64,
        latency: Option<f64>,
    }
    let mut tests: BTreeMap<(&str, &str, &str, bool), Vec<&Line>> = BTreeMap::new();
    for line in lines {
        tests.entry((&line.group, &line.title, &line.metrics, line.less_better)).or_default().push(line);
    }
    let mut count = 0;
    let mut stops: Vec<Stop> = vec![];
    for ((group, title, metrics, less_better), own) in &tests {
        let rates = by_clients(own);
        if *less_better || !is_rate(metrics) || rates.len() < 2 {
            continue;
        }
        count += 1;
        let Some((n, gain)) = stops_at(&rates) else { continue };
        let (from, to) = (rates[n].0, rates[rates.len() - 1].0);
        let is_pair = |k: &(&str, &str, &str, bool)| k.3 && operation(k.0) == operation(group) && operation(k.1) == operation(title);
        let latency = tests.iter().find(|(k, _)| is_pair(k)).and_then(|(_, pair)| {
            let times = by_clients(pair);
            let of = |workers: i64| times.iter().find(|t| t.0 == workers).map(|t| t.1).filter(|t| *t > 0.0);
            Some(of(to)? / of(from)?)
        });
        let line = own.iter().rev().find(|l| l.number == to).unwrap_or(&own[0]);
        stops.push(Stop { line, from, to, gain, latency });
    }
    if count == 0 {
        return J::Null;
    }
    stops.sort_by(|a, b| a.gain.total_cmp(&b.gain));
    // The most usual place, for one sentence about the whole job
    let mut places: HashMap<(i64, i64, &str), usize> = HashMap::new();
    stops.iter().for_each(|s| *places.entry((s.from, s.to, word(s.line))).or_default() += 1);
    let usual = places.into_iter().max_by_key(|((from, to, _), n)| (*n, std::cmp::Reverse((*from, *to)))).map(|((from, to, unit), n)| {
        let own = || stops.iter().filter(|s| (s.from, s.to, word(s.line)) == (from, to, unit));
        obj! {
            "from" => from, "to" => to, "unit" => unit, "tests" => n as i64, "gain" => median(own().map(|s| s.gain).collect()),
            "latency" => median(own().filter_map(|s| s.latency).collect()),
        }
    });
    let list = stops.iter().map(|s| {
        obj! {
            "group" => &s.line.group, "title" => &s.line.title, "tag" => &s.line.tag, "from" => s.from, "to" => s.to, "gain" => s.gain,
            "latency" => s.latency, "unit" => word(s.line),
        }
    });
    obj! {"tests" => i64::from(count), "usual" => usual, "stops" => J::List(list.collect())}
}

/// 'worker' or 'connection'
fn word(line: &Line) -> &str {
    let unit = if line.number > 0 { &line.clients } else { &line.unit };
    unit.trim_end_matches('s')
}

#[derive(FromQueryResult)]
struct Run {
    id: i32,
    project_id: i32,
    suite_name: String,
    title: String,
    env_profile: Option<JsonValue>,
    status: String,
    end: Option<Time>,
    tests_total: i32,
}

struct Suite {
    project: i32,
    name: String,
    profile: J,
    host: String,
    host_id: Option<i32>,
    /// The computer in short: '16 CPUs, 64 GB'
    about: String,
    /// The newest first
    runs: Vec<Run>,
}

impl Suite {
    /// The id of the first job is the number of the suite in the address of its page: it stays the same after new runs
    fn id(&self) -> i32 {
        self.runs.iter().map(|r| r.id).min().unwrap_or_default()
    }
    /// The runs to take the verdicts from, the newest first. They have enough tests to say how the product behaves with much data. A run
    /// that ended early counts too: its tests are real, and the results after a break are not used
    fn main(&self) -> Vec<i32> {
        let has_tests = |r: &&Run| r.tests_total > 0;
        let most = self.runs.iter().filter(has_tests).take(LATEST).map(|r| r.tests_total).max().unwrap_or(0);
        let is_big = |r: &&Run| i64::from(r.tests_total) * MAIN_PART >= i64::from(most);
        self.runs.iter().filter(has_tests).filter(is_big).map(|r| r.id).collect()
    }
    fn json(&self, projects: &HashMap<i32, J>) -> J {
        let last = self.runs.first();
        obj! {
            "id" => self.id(), "project" => projects.get(&self.project).cloned().unwrap_or_default(), "name" => &self.name,
            "title" => last.map(|r| r.title.clone()), "profile" => self.profile.clone(), "host" => &self.host, "host_id" => self.host_id,
            "about" => &self.about, "runs" => self.runs.len() as i64, "main" => self.main().len() as i64,
            "last" => last.and_then(|r| r.end.as_ref()).map(time_drf), "last_job" => last.map(|r| r.id),
            "status" => last.map(|r| obj! {"name" => if jobs::ALIVE.contains(&r.status.as_str()) { jobs::STALE } else { &r.status }}),
        }
    }
}

fn about(node: &env_node::Model) -> String {
    let cpus = node.cpus.filter(|n| *n > 0).map(|n| format!("{n} CPU{}", if n == 1 { "" } else { "s" }));
    let ram = node.ram_mb.filter(|n| *n > 0).map(|n| format!("{} GB", (f64::from(n) / 1024.0).round()));
    [cpus, ram].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// All suites with the jobs that have ended, the one with the newest job first
async fn all<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64) -> Res<Vec<Suite>> {
    use job::Column as C;
    let mut cond = all_of().add(C::Deleted.eq(false)).add(C::End.is_not_null());
    // A job that has not ended says nothing yet
    let edge = py::now() - Duration::seconds(jobs::STALE_SEC);
    cond =
        cond.add(sea_orm::Condition::any().add(C::Status.is_not_in(jobs::ALIVE)).add(C::Heartbeat.is_null()).add(C::Heartbeat.lte(edge)));
    if project != 0 {
        cond = cond.add(C::ProjectId.eq(int4(project)));
    }
    let mut runs: Vec<Run> = q
        .models::<job::Entity, _>(cond, |s| {
            s.columns([C::Id, C::ProjectId, C::SuiteName, C::Title, C::EnvProfile, C::Status, C::End, C::TestsTotal]).into_model()
        })
        .await?;
    runs.sort_by_key(|r| std::cmp::Reverse((r.end, r.id)));
    let ids: Vec<i32> = runs.iter().map(|r| r.id).collect();
    let nodes = env::of_jobs(q, &ids, true).await?;
    let known: HashMap<i32, String> = hosts::visible(q, 0).await?.into_iter().map(|h| (h.id, h.name)).collect();
    let mut ret: Vec<Suite> = vec![];
    let mut places: HashMap<(i32, String, String, String), usize> = HashMap::new();
    let mut without: Vec<Suite> = vec![];
    for run in runs {
        let own = nodes.get(&run.id).map_or(&[][..], Vec::as_slice);
        let profile = jobs::profile_of(run.env_profile.as_ref(), own);
        let host_id = own.first().and_then(|n| n.hw_node_id).filter(|id| known.contains_key(id));
        let names: Vec<String> =
            own.iter().map(|n| n.hw_node_id.and_then(|id| known.get(&id).cloned()).unwrap_or_else(|| results::host_name(app, n))).collect();
        let name = if run.suite_name.is_empty() { run.title.clone() } else { run.suite_name.clone() };
        let suite = Suite {
            project: run.project_id,
            name,
            host: names.join(", "),
            host_id: host_id.filter(|_| own.len() == 1),
            about: own.first().map(about).unwrap_or_default(),
            profile,
            runs: vec![],
        };
        if own.is_empty() {
            // It has ended before it could say where it runs
            match without.iter_mut().find(|s| s.project == suite.project && s.name == suite.name) {
                Some(s) => s.runs.push(run),
                None => without.push(Suite { runs: vec![run], ..suite }),
            }
            continue;
        }
        let place =
            (suite.project, suite.name.clone(), suite.profile.get("name").as_str().unwrap_or_default().to_owned(), suite.host.clone());
        let n = *places.entry(place).or_insert_with(|| {
            ret.push(suite);
            ret.len() - 1
        });
        ret[n].runs.push(run);
    }
    // They make a row only if the suite has no other one, or if they have results
    without.retain(|w| !w.main().is_empty() || !ret.iter().any(|s| s.project == w.project && s.name == w.name));
    ret.extend(without);
    ret.sort_by_key(|s| std::cmp::Reverse(s.runs.first().map(|r| (r.end, r.id))));
    Ok(ret)
}

async fn load<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<job::Model> {
    q.get::<job::Entity>(id.into()).await?.ok_or(Error::Http404)
}

type Run1 = (job::Model, std::sync::Arc<Vec<Line>>);

/// A job with the runs before it, the newest first, and later runs that are only for its noise
struct Runs {
    list: Vec<Run1>,
    later: Vec<Run1>,
}

/// The noise of one job: how much its lines differ from other main runs of the same suite, environment and version of the
/// product. Nothing has changed between them, so a problem that is smaller than that can be a chance
struct Noise<'a> {
    lines: HashMap<Key<'a>, f64>,
    /// The runs it is measured with. Without them it is not known
    peers: Vec<i32>,
    /// The product was built from committed code. If not, its code can differ between the runs with the same version, and a part
    /// of the noise can be a change of the product: it is only shown, and no problem is excused with it
    is_exact: bool,
}

/// The library adds it to the commit if the files of the product have changes that are not committed
fn has_changes(job: &job::Model) -> bool {
    job.product_ver.as_deref().is_some_and(|v| v.ends_with("+changes"))
}

/// The same product: its name and version. A job that does not tell the version can't be compared
fn is_same_product(a: &job::Model, b: &job::Model) -> bool {
    let version = |j: &job::Model| j.product_ver.clone().filter(|v| !v.is_empty());
    version(a).is_some() && version(a) == version(b) && a.product_name == b.product_name
}

impl<'a> Noise<'a> {
    fn of(job: &job::Model, own: &'a [Line], others: &[&Run1]) -> Self {
        let mut ret = Noise { lines: HashMap::new(), peers: vec![], is_exact: !has_changes(job) };
        let mut found: HashMap<Key<'a>, Vec<f64>> = HashMap::new();
        for (other, lines) in others.iter().filter(|o| o.0.id != job.id && is_same_product(job, &o.0)) {
            let old = index(lines);
            let mut is_peer = false;
            for line in own {
                if let Some(spread) = old.get(&key(line)).and_then(|old| spread(line, old)) {
                    found.entry(key(line)).or_default().push(spread);
                    is_peer = true;
                }
            }
            if is_peer {
                ret.peers.push(other.id);
            }
        }
        // The typical difference from the other runs, so that one odd run does not make everything a noise
        for (key, mut all) in found {
            all.sort_by(f64::total_cmp);
            ret.lines.insert(key, all[all.len() / 2]);
        }
        ret
    }
    /// The answers of a line. A small problem in a line with a big noise is not a problem yet
    fn judge(&self, line: &Line) -> Answers {
        let mut ret = line.answers;
        if let Some(noise) = self.lines.get(&key(line)).filter(|_| self.is_exact) {
            for check in [START, DATA, WORKERS, CONNECTIONS] {
                if ret[check] == DISPROVED && line.excess[check] <= *noise {
                    ret[check] = UNSURE;
                }
            }
        }
        ret
    }
    fn json(&self) -> J {
        let mut all: Vec<(f64, &str)> = self.lines.iter().map(|(k, v)| (*v, k.1)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
        obj! {
            "jobs" => self.peers.clone(), "typical" => all.get(all.len() / 2).map(|a| a.0), "worst" => all.last().map(|a| a.0),
            "worst_tag" => all.last().map(|a| a.1), "exact" => self.is_exact,
        }
    }
}

/// How often a problem is there. The answers are from the newest run, None is a run without this group
fn kind(history: &[Option<u8>]) -> &'static str {
    // A run that has not checked it is neither good nor bad
    let known: Vec<bool> =
        history.iter().flatten().filter(|a| [PROVED, DISPROVED, UNSURE].contains(a)).map(|a| [DISPROVED, UNSURE].contains(a)).collect();
    let Some(now) = history.first().copied().flatten() else { return "" };
    let count = known.iter().filter(|b| **b).count();
    if now == NOT_VALID {
        "not_valid"
    } else if known.windows(2).filter(|w| w[0] != w[1]).count() >= FLIPS || now == UNSURE {
        "noise"
    } else if now == DISPROVED {
        if known.len() < 2 {
            "first"
        } else if count == known.len() || known.len() >= TYPICAL_RUNS && count * 2 >= known.len() {
            "typical"
        } else {
            "new"
        }
    } else if now == PROVED && known.len() > 2 && !known[1] && count > 0 {
        "fixed"
    } else {
        ""
    }
}

/// The check that a measured thing belongs to
fn check_of(load: &J) -> usize {
    if load.get("guard").is_true() { CLIENT } else { LIMITS }
}

/// What the runs of a suite say about the newest of them
struct Report<'a> {
    runs: &'a [Run1],
    /// Of each run
    noise: Vec<Noise<'a>>,
    /// Of the lines of the newest run
    answers: Vec<Answers>,
    decided: problems::Decisions,
}

impl<'a> Report<'a> {
    async fn new<R: DBRunner>(q: Q<'_, R>, runs: &'a Runs) -> Res<Report<'a>> {
        let everything: Vec<&Run1> = runs.list.iter().chain(&runs.later).collect();
        let runs = runs.list.as_slice();
        let noise: Vec<Noise> = runs.iter().map(|r| Noise::of(&r.0, &r.1, &everything)).collect();
        let answers: Vec<Answers> = runs.first().map(|r| r.1.iter().map(|l| noise[0].judge(l)).collect()).unwrap_or_default();
        let decided =
            match runs.first().filter(|r| answers.iter().any(|a| a.contains(&DISPROVED)) || r.1.iter().any(|l| l.broken.is_some())) {
                Some((job, _)) => problems::decisions(q, job.id, job.project_id).await?,
                None => HashMap::new(),
            };
        Ok(Report { runs, noise, answers, decided })
    }
    fn lines(&self) -> &'a [Line] {
        self.runs.first().map_or(&[], |r| r.1.as_slice())
    }
    /// What is decided about a check of a line, or only about one measured thing of it
    fn decision_about(&self, line: &Line, check: usize, what: Option<&str>) -> Option<&problems::Decision> {
        let list = self.decided.get(&(line.group.clone(), line.tag.clone()))?;
        let (all, one) = (problems::reason(check, None), what.map(|w| problems::reason(check, Some(w))));
        list.iter().find(|(r, _)| r.is_empty() || *r == all || Some(r) == one.as_ref()).map(|(_, d)| d)
    }
    /// What is decided about a problem of a line. If the load is out of some bounds, somebody has to decide about each of them
    fn decision(&self, line: &Line, check: usize) -> Option<&problems::Decision> {
        if let Some(found) = self.decision_about(line, check, None) {
            return Some(found);
        }
        let failed = line.load.iter().filter(|l| check == check_of(l) && l.get("answer").as_str() == Some("d"));
        let all: Option<Vec<_>> = failed.map(|l| self.decision_about(line, check, l.get("what").as_str())).collect();
        all?.first().copied()
    }
    /// For a table with one place for it: nothing while one of the problems of the line waits
    fn line_decision(&self, line: &Line, answers: &Answers) -> Option<&problems::Decision> {
        let bad = (0..CHECKS).filter(|c| answers[*c] == DISPROVED).map(|c| self.decision(line, c));
        bad.collect::<Option<Vec<_>>>()?.first().copied()
    }
    /// Is there a problem of this line that nobody has decided about
    fn is_open(&self, line: &Line, answers: &Answers) -> bool {
        (0..CHECKS).any(|c| answers[c] == DISPROVED && self.decision(line, c).is_none())
    }
    /// The lines with a problem that nobody has decided about. All lines of a run that broke are one problem
    fn open(&self) -> usize {
        let first = self.broken().map(|b| key(b.0));
        let is_open = |l: &Line, a: &Answers| self.is_open(l, a) || (first == Some(key(l)) && self.decision(l, ERRORS).is_none());
        self.lines().iter().zip(&self.answers).filter(|(l, a)| is_open(l, a)).count()
    }
    fn strip(answers: &[Answers]) -> String {
        (0..CHECKS).map(|c| worst(answers.iter().map(|a| a[c])) as char).collect()
    }
    /// Of a whole job
    fn job_strip(lines: &[Line], answers: &[Answers]) -> String {
        let mut ret = Self::strip(answers);
        if lines.iter().any(|l| l.broken.is_some()) {
            ret.replace_range(ERRORS..=ERRORS, "d");
        }
        ret
    }
    /// The line with the first result after the run broke
    fn broken(&self) -> Option<(&'a Line, &'a Broken)> {
        self.lines().iter().filter_map(|l| Some((l, l.broken.as_ref()?))).min_by_key(|(_, b)| b.first)
    }
    /// One problem for all lines, and the test where it began has the decision about it
    fn broken_json(&self) -> Option<J> {
        let (line, first) = self.broken()?;
        let all = || self.lines().iter().filter_map(|l| l.broken.as_ref());
        let place = if first.at.is_empty() { String::new() } else { format!(", at {}", first.at) };
        let count = all().map(|b| b.count).sum::<usize>();
        let text = format!("from this test{place}, {count} results have errors, in {} charts", all().count());
        let decision = self.decision(line, ERRORS);
        let history = self.runs.iter().map(|r| if r.1.iter().any(|l| l.broken.is_some()) { 'd' } else { 'p' });
        Some(obj! {
            "group" => &line.group, "check" => ERRORS as i64, "reason" => problems::reason(ERRORS, None), "answer" => "d", "kind" => "broken", "tag" => &line.tag, "text" => text,
            "tags" => vec![line.tag.clone()], "noise" => J::Null, "history" => history.collect::<String>(),
            "since" => self.runs.first().map(|r| obj! {"job" => r.0.id, "ver" => r.0.product_ver.clone()}),
            "open" => decision.is_none(), "problem" => decision.map(problems::Decision::json),
        })
    }
    /// The groups in the order of the job, with the numbers of their lines
    fn groups(&self) -> Vec<(&'a str, Vec<usize>)> {
        let mut ret: Vec<(&str, Vec<usize>)> = vec![];
        for (n, line) in self.lines().iter().enumerate() {
            match ret.iter_mut().find(|g| g.0 == line.group) {
                Some(g) => g.1.push(n),
                None => ret.push((&line.group, vec![n])),
            }
        }
        ret
    }
    /// The failed checks of the load, each one with all charts where it has failed. One reason can be behind a hundred of charts
    fn causes(&self) -> Vec<J> {
        struct Cause<'a> {
            first: &'a J,
            check: usize,
            lines: Vec<(f64, usize, &'a J)>,
            failed: i64,
            of: i64,
        }
        let mut ret: Vec<Cause> = vec![];
        for (n, line) in self.lines().iter().enumerate() {
            for load in line.load.iter().filter(|l| l.get("answer").as_str() == Some("d")) {
                let check = check_of(load);
                let (value, bound) = (py::number(load.get("value")), py::number(load.get("bound")));
                let far = (value - bound).abs();
                let count = |k: &str| load.get(k).as_int().and_then(|n| i64::try_from(n).ok()).unwrap_or_default();
                let same = |c: &Cause| ["what", "op", "bound", "guard"].iter().all(|k| c.first.get(k) == load.get(k));
                if let Some(cause) = ret.iter_mut().find(|c| same(c)) {
                    cause.lines.push((far, n, load));
                    cause.failed += count("failed");
                    cause.of += count("of");
                } else {
                    ret.push(Cause { first: load, check, lines: vec![(far, n, load)], failed: count("failed"), of: count("of") });
                }
            }
        }
        ret.sort_by_key(|c| (c.check != LIMITS, std::cmp::Reverse(c.lines.len())));
        let json = |mut c: Cause| {
            let all = self.lines();
            c.lines.sort_by(|a, b| b.0.total_cmp(&a.0));
            let is_bad = |l: &&(f64, usize, &J)| [DISPROVED, NOT_VALID].contains(&self.answers[l.1][c.check]);
            let (_, worst, load) = c.lines[0];
            let line = |l: &(f64, usize, &J)| {
                let known = ["failed", "of", "value", "at", "test"].map(|k| l.2.get(k).clone());
                J::List([all[l.1].group.as_str().into(), all[l.1].tag.as_str().into()].into_iter().chain(known).collect())
            };
            let what = c.first.get("what").as_str();
            let decided: Vec<_> = c.lines.iter().map(|l| self.decision_about(&all[l.1], c.check, what)).collect();
            obj! {
                "reason" => problems::reason(c.check, what), "check" => c.check as i64, "what" => c.first.get("what").clone(), "op" => c.first.get("op").clone(),
                "bound" => c.first.get("bound").clone(), "unit" => c.first.get("unit").clone(), "because" => c.first.get("because").clone(),
                "failed" => c.failed, "of" => c.of, "value" => load.get("value").clone(), "at" => load.get("at").clone(),
                "test" => load.get("test").clone(), "tag" => all[worst].tag.clone(), "group" => all[worst].group.clone(),
                "lines" => c.lines.iter().map(line).collect::<Vec<_>>(),
                // The charts where so many results have failed that the answer is not OK
                "bad" => c.lines.iter().filter(is_bad).count() as i64,
                "open" => c.check == LIMITS && decided.iter().any(Option::is_none),
                "problem" => decided.iter().find_map(|d| *d).map(problems::Decision::json),
            }
        };
        ret.into_iter().map(json).collect()
    }
    /// The places of the X axis where many charts were bad for one result only: `[[place, unit, charts], ...]`
    fn moments(&self) -> Vec<J> {
        let mut count: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for line in self.lines() {
            line.glitches.iter().for_each(|x| *count.entry((x, &line.unit)).or_default() += 1);
        }
        let least = MOMENT.max((self.lines().iter().filter(|l| l.expects).count() as f64 * MOMENT_PART).ceil() as usize);
        let mut found: Vec<_> = count.into_iter().filter(|c| c.1 >= least).collect();
        found.sort_by_key(|c| std::cmp::Reverse(c.1));
        found.into_iter().take(FEW).map(|((x, unit), n)| obj! {"at" => x, "unit" => unit, "lines" => n as i64}).collect()
    }
    /// All that is known about one check of one group: what each of its lines says, and what was measured for that
    fn why(&self, check: usize, group: &str) -> J {
        let lines = self.lines().iter().zip(&self.answers).filter(|(l, _)| l.group == group);
        let json = |(line, answers): (&Line, &Answers)| {
            let load = line.load.iter().filter(|l| check == check_of(l));
            obj! {
                "tag" => line.tag.clone(), "answer" => (answers[check] as char).to_string(), "text" => line.texts[check].clone(),
                "expected" => line.expected.clone(), "results" => line.points.len() as i64, "glitches" => line.glitches.clone(),
                "noise" => self.noise[0].lines.get(&key(line)).copied(), "load" => J::List(load.cloned().collect()),
            }
        };
        obj! {"check" => check as i64, "group" => group, "lines" => J::List(lines.map(json).collect())}
    }
    fn json(&self) -> J {
        let groups = self.groups();
        let mut problems: Vec<J> = self.broken_json().into_iter().collect();
        // By the run and the group
        let old: Vec<HashMap<&str, Answers>> = self
            .runs
            .iter()
            .zip(&self.noise)
            .map(|((_, lines), noise)| {
                let mut found: HashMap<&str, Answers> = HashMap::new();
                for line in lines.iter() {
                    let own = noise.judge(line);
                    let all = found.entry(&line.group).or_insert([NONE; CHECKS]);
                    (0..CHECKS).for_each(|c| all[c] = worst([all[c], own[c]].into_iter()));
                }
                found
            })
            .collect();
        for (group, lines) in &groups {
            for check in 0..CHECKS {
                let now = worst(lines.iter().map(|n| self.answers[*n][check]));
                let history: Vec<Option<u8>> = old.iter().map(|r| r.get(group).map(|a| a[check])).collect();
                let kind = kind(&history);
                // That the client was busy is said once, and not for each check that it makes not valid
                if kind.is_empty() || (kind == "noise" && now == PROVED) || (now == NOT_VALID && check != CLIENT) {
                    continue;
                }
                let own: Vec<usize> = lines.iter().copied().filter(|n| self.answers[*n][check] == now && now != PROVED).collect();
                let all = self.lines();
                let first = own.iter().copied().max_by(|a, b| all[*a].excess[check].total_cmp(&all[*b].excess[check]).then(b.cmp(a)));
                let decision = own.iter().find_map(|n| self.decision(&all[*n], check));
                let is_open = now == DISPROVED && own.iter().any(|n| self.decision(&all[*n], check).is_none());
                // The oldest run of the same answers without a break
                let is_same = |a: u8| (a == PROVED) == (now == PROVED);
                let says = |h: &Option<u8>| h.filter(|a| ![NOT_MEASURED, NONE].contains(a));
                let streak = history.iter().take_while(|h| says(h).is_none_or(is_same)).count();
                let same = history[..streak].iter().rposition(|h| says(h).is_some()).map_or(0, |n| n + 1);
                let text = |a: &Option<u8>| a.map_or("-".to_owned(), |a| (a as char).to_string());
                problems.push(obj! {
                    "group" => *group, "check" => check as i64, "reason" => problems::reason(check, None), "answer" => (now as char).to_string(), "kind" => kind,
                    "tag" => first.map(|n| all[n].tag.clone()), "text" => first.map(|n| all[n].texts[check].clone()),
                    "tags" => own.iter().map(|n| all[*n].tag.clone()).collect::<Vec<_>>(),
                    "noise" => first.filter(|_| (START..=CONNECTIONS).contains(&check)).and_then(|n| self.noise[0].lines.get(&key(&all[n])).copied()),
                    "history" => history.iter().map(text).collect::<String>(),
                    "since" => self.runs.get(same.saturating_sub(1)).map(|r| obj! {"job" => r.0.id, "ver" => r.0.product_ver.clone()}),
                    "open" => is_open, "problem" => decision.map(problems::Decision::json),
                });
            }
        }
        // The new ones first, and the ones that nobody has decided about before the other ones
        let rank = |p: &J| {
            let place =
                ["broken", "new", "first", "typical", "not_valid", "noise", "fixed"].iter().position(|k| p.get("kind").as_str() == Some(k));
            (!p.get("open").is_true(), place)
        };
        problems.sort_by_key(rank);
        let groups = groups.iter().map(|(group, lines)| {
            let own: Vec<Answers> = lines.iter().map(|n| self.answers[*n]).collect();
            obj! {"group" => *group, "strip" => Self::strip(&own), "lines" => lines.len() as i64}
        });
        obj! {
            "strip" => Self::job_strip(self.lines(), &self.answers), "groups" => J::List(groups.collect()), "problems" => J::List(problems),
            "to_decide" => self.open() as i64, "lines" => self.lines().len() as i64,
            "expects" => self.lines().iter().filter(|l| l.expects).count() as i64,
            "limits" => self.lines().iter().filter(|l| l.has_limit).count() as i64, "scaling" => scaling(self.lines()),
            "causes" => J::List(self.causes()), "moments" => J::List(self.moments()), "noise" => self.noise.first().map(Noise::json),
            "runs" => self.runs.iter().map(|r| r.0.id).collect::<Vec<_>>(),
        }
    }
}

/// A job with the main runs of its suite before it, the newest first. The older runs say if a problem is new, so without a
/// problem they are read only if `always`
async fn runs_of<R: DBRunner>(app: &App, q: Q<'_, R>, suite: Option<&Suite>, job: job::Model, always: bool) -> Res<Runs> {
    let own = lines(app, q, &job).await?;
    let is_bad = own.iter().any(|l| l.broken.is_some() || l.answers.iter().any(|a| [DISPROVED, NOT_VALID].contains(a)));
    let id = job.id;
    let same: Vec<i32> = suite.map(|s| s.runs.iter().take_while(|r| r.id != id).map(|r| r.id).collect()).unwrap_or_default();
    let mut ret = Runs { list: vec![(job, own)], later: vec![] };
    if let Some(suite) = suite.filter(|_| is_bad || always) {
        let place = suite.runs.iter().position(|r| r.id == id).unwrap_or(0);
        let older: HashSet<i32> = suite.runs[place..].iter().map(|r| r.id).filter(|r| *r != id).collect();
        for id in suite.main().into_iter().filter(|id| older.contains(id)).take(HISTORY - 1) {
            let job = load(q, id).await?;
            let own = lines(app, q, &job).await?;
            ret.list.push((job, own));
        }
        // A new run of the same version tells how big the noise was
        for id in suite.main().into_iter().filter(|id| same.contains(id)).rev().take(LATER) {
            let job = load(q, id).await?;
            if is_same_product(&job, &ret.list[0].0) {
                let own = lines(app, q, &job).await?;
                ret.later.push((job, own));
            }
        }
    }
    Ok(ret)
}

/// The verdicts of some jobs: `{"7": {...}}`. A job that has not ended or that has no results has none. With the noise
/// of each line for a comparison, and the job is read with its older ones then, also if it has no problem
pub async fn verdicts<R: DBRunner>(app: &App, q: Q<'_, R>, ids: &[i64], with_noise: bool) -> Res<J> {
    let suites = all(app, q, 0).await?;
    let mut ret = crate::py::Dict::default();
    for id in ids {
        let Some(suite) = suites.iter().find(|s| s.runs.iter().any(|r| i64::from(r.id) == *id && r.tests_total > 0)) else { continue };
        let job = load(q, i32::try_from(*id).map_err(|_| Error::Http404)?).await?;
        let runs = runs_of(app, q, Some(suite), job, with_noise).await?;
        let report = Report::new(q, &runs).await?;
        let J::Dict(mut found) = report.json() else { continue };
        if with_noise {
            let list = report.noise.first().filter(|n| n.is_exact).into_iter().flat_map(|n| &n.lines);
            found.set("lines_noise", J::List(list.map(|(k, v)| J::List(vec![k.0.into(), k.1.into(), (*v).into()])).collect()));
        }
        found.set("suite", suite.id());
        ret.set(&id.to_string(), J::Dict(found));
    }
    Ok(J::Dict(ret))
}

/// Why a group of tests of a job has its answer to a check: `Report::why`
pub async fn why<R: DBRunner>(app: &App, q: Q<'_, R>, id: i64, check: i64, group: &str) -> Res<J> {
    let check = usize::try_from(check).ok().filter(|c| *c < CHECKS).ok_or(Error::Http404)?;
    let suites = all(app, q, 0).await?;
    let suite = suites.iter().find(|s| s.runs.iter().any(|r| i64::from(r.id) == id && r.tests_total > 0)).ok_or(Error::Http404)?;
    let job = load(q, i32::try_from(id).map_err(|_| Error::Http404)?).await?;
    let runs = runs_of(app, q, Some(suite), job, false).await?;
    Ok(Report::new(q, &runs).await?.why(check, group))
}

/// For the home page: (charts with a problem that nobody has decided about, all charts) of each job
pub async fn undecided<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, jobs: &[job::Model]) -> Res<Vec<(usize, usize)>> {
    let suites = if jobs.is_empty() { vec![] } else { all(app, q, project).await? };
    let mut ret = vec![];
    for job in jobs {
        let suite = suites.iter().find(|s| s.runs.iter().any(|r| r.id == job.id));
        let runs = runs_of(app, q, suite, job.clone(), false).await?;
        let report = Report::new(q, &runs).await?;
        ret.push((report.open(), report.lines().len()));
    }
    Ok(ret)
}

fn job_json(job: &job::Model) -> J {
    obj! {
        "id" => job.id, "project" => job.project_id, "title" => &job.title, "status" => jobs::status_json(job),
        "product_ver" => job.product_ver.clone(), "begin" => job.begin.as_ref().map(time_drf), "end" => job.end.as_ref().map(time_drf),
        "duration" => jobs::duration(job), "tests_total" => job.tests_total, "tests_errors" => job.tests_errors,
    }
}

pub async fn list_json<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, page: usize, search: &str) -> Res<J> {
    let mut found = all(app, q, project).await?;
    let words = search.to_lowercase();
    let text = |s: &Suite| format!("{} {} {}", s.name, s.profile.get("name").as_str().unwrap_or_default(), s.host).to_lowercase();
    found.retain(|s| words.split_whitespace().all(|w| text(s).contains(w)));
    let total = found.len();
    let projects = projects::all_json(q).await?;
    let mut ret = vec![];
    for suite in found.iter().skip(page.saturating_sub(1).saturating_mul(PER_PAGE)).take(PER_PAGE) {
        let mut row = suite.json(&projects);
        if let (J::Dict(row), Some(id)) = (&mut row, suite.main().first()) {
            let runs = runs_of(app, q, Some(suite), load(q, *id).await?, true).await?;
            row.set("report", Report::new(q, &runs).await?.json());
            row.set("job", job_json(&runs.list[0].0));
        }
        ret.push(row);
    }
    Ok(obj! {"suites" => J::List(ret), "total" => total as i64, "per_page" => PER_PAGE as i64})
}

/// The suite of a job, and the same suite with other profiles and on other hosts
async fn find<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, id: i64) -> Res<(Suite, Vec<Suite>)> {
    let mut found = all(app, q, project).await?;
    let n = found.iter().position(|s| s.runs.iter().any(|r| i64::from(r.id) == id)).ok_or(Error::Http404)?;
    let suite = found.remove(n);
    found.retain(|s| s.project == suite.project && s.name == suite.name);
    Ok((suite, found))
}

pub async fn name<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, id: i64) -> Res<(i32, String)> {
    let (suite, _) = find(app, q, project, id).await?;
    Ok((suite.id(), suite.name))
}

/// Everything about one suite
pub async fn json<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, id: i64) -> Res<J> {
    let (suite, others) = find(app, q, project, id).await?;
    let J::Dict(mut ret) = suite.json(&projects::all_json(q).await?) else { return Err(Error::Http404) };
    let other = |s: &Suite| {
        obj! {
            "id" => s.id(), "profile" => s.profile.clone(), "host" => &s.host, "about" => &s.about, "runs" => s.runs.len() as i64,
            "job" => s.main().first().copied(),
        }
    };
    ret.set("others", J::List(others.iter().map(other).collect()));
    let main = suite.main();
    let mut list = vec![];
    for run in suite.runs.iter().take(RUNS) {
        let J::Dict(mut row) = job_json(&load(q, run.id).await?) else { continue };
        row.set("main", main.contains(&run.id));
        list.push(J::Dict(row));
    }
    let Some(id) = main.first() else {
        ret.set("history", J::List(list));
        return Ok(J::Dict(ret));
    };
    let runs = runs_of(app, q, Some(&suite), load(q, *id).await?, true).await?;
    let report = Report::new(q, &runs).await?;
    for ((job, own), noise) in runs.list.iter().zip(&report.noise) {
        let answers: Vec<Answers> = own.iter().map(|l| noise.judge(l)).collect();
        if let Some(J::Dict(row)) = list.iter_mut().find(|r| r.get("id").as_int() == Some(job.id.into())) {
            row.set("strip", Report::job_strip(own, &answers));
            row.set("noise", noise.json());
        }
    }
    let indexes: Vec<_> = runs.list.iter().map(|r| index(&r.1)).collect();
    let rows = report.lines().iter().zip(&report.answers).map(|(line, answers)| {
        let text = |a: &Answers| String::from_utf8_lossy(a).into_owned();
        let old = |n: usize| indexes[n].get(&key(line)).copied();
        let history = (0..indexes.len()).map(|n| J::from(old(n).map(|l| text(&report.noise[n].judge(l))))).collect();
        let values = (0..indexes.len()).map(|n| J::from(old(n).and_then(|l| l.points.last()).map(|p| p.1))).collect();
        obj! {
            "group" => &line.group, "tag" => &line.tag, "metrics" => &line.metrics, "less_better" => line.less_better,
            "axis" => line.axis.map(|a| a as i64), "unit" => &line.unit, "answers" => text(answers), "expects" => line.expects,
            "expected" => &line.expected, "from" => line.points.first().map(|p| p.0.clone()), "to" => line.points.last().map(|p| p.0.clone()),
            "points" => line.points.len() as i64, "texts" => line.texts.to_vec(), "load" => J::List(line.load.clone()),
            "history" => J::List(history), "values" => J::List(values), "noise" => report.noise[0].lines.get(&key(line)).copied(),
            "problem" => report.line_decision(line, answers).map(problems::Decision::json),
            "ratio" => (indexes.len() > 1).then(|| old(1)).flatten().and_then(|old| ratio(line, old)),
        }
    });
    ret.set("lines", J::List(rows.collect()));
    ret.set("history", J::List(list));
    ret.set("job", job_json(&runs.list[0].0));
    ret.set("report", report.json());
    Ok(J::Dict(ret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let of = |text: &str| kind(&text.bytes().map(|b| Some(b).filter(|b| *b != b'-')).collect::<Vec<_>>());
        // The newest run is the first
        assert_eq!(of("dppppppp"), "new");
        assert_eq!(of("ddpppppp"), "new");
        assert_eq!(of("dddpdddd"), "typical");
        assert_eq!(of("ddpp"), "typical");
        assert_eq!(of("dp"), "new");
        assert_eq!(of("d"), "first");
        assert_eq!(of("d--"), "first");
        // It has never been good
        assert_eq!(of("dd"), "typical");
        assert_eq!(of("dpdpdppp"), "noise");
        assert_eq!(of("up"), "noise");
        assert_eq!(of("ndd"), "not_valid");
        assert_eq!(of("ppd"), "fixed");
        assert_eq!(of("pd"), "");
        assert_eq!(of("pppp"), "");
        assert_eq!(of("eeee"), "");
        // The older run has not checked it
        assert_eq!(of("de"), "first");
        assert_eq!(of("dmp"), "new");
        // A run with a busy client says nothing about the product
        assert_eq!(of("dnp"), "new");
        assert_eq!(kind(&[]), "");
    }

    #[test]
    fn worst_answers() {
        assert_eq!(worst(b"pdneu".iter().copied()), DISPROVED);
        assert_eq!(worst(b"peum".iter().copied()), UNSURE);
        assert_eq!(worst(b"epm".iter().copied()), PROVED);
        assert_eq!(worst([].into_iter()), NONE);
    }

    #[test]
    fn where_it_stops_to_scale() {
        let at = |rates: &[(i64, f64)]| stops_at(rates).map(|(n, gain)| (rates[n].0, (gain * 100.0).round() / 100.0));
        assert_eq!(at(&[(1, 180.0), (8, 869.0), (64, 988.0)]), Some((8, 1.14)));
        assert_eq!(at(&[(1, 7833.0), (8, 31403.0), (64, 61605.0)]), None);
        // It falls after its best, and it has never scaled
        assert_eq!(at(&[(1, 100.0), (8, 500.0), (16, 510.0), (64, 300.0)]), Some((8, 0.6)));
        assert_eq!(at(&[(1, 100.0), (8, 90.0)]), Some((1, 0.9)));
        // One more worker says nothing, and neither does a result of zero
        assert_eq!(at(&[(1, 100.0), (8, 800.0), (9, 810.0)]), None);
        assert_eq!(at(&[(1, 0.0), (8, 0.0)]), None);
        assert_eq!(at(&[]), None);
    }

    #[test]
    fn names_of_tests() {
        assert_eq!(
            ["Create a task, rate", "Create a task, latency", "Create, fast"].map(operation),
            ["Create a task", "Create a task", "Create, fast"]
        );
        assert!(["tasks/sec", "MB/s", "requests per second", "RPS"].iter().all(|m| is_rate(m)));
        assert!(["ms, p95", "connections", "%", ""].iter().all(|m| !is_rate(m)));
    }

    #[test]
    fn units() {
        assert_eq!(clients("workers"), Some(WORKERS));
        assert_eq!(clients("processes"), Some(WORKERS));
        assert_eq!(clients("open connections"), Some(CONNECTIONS));
        assert_eq!(clients("events"), None);
        assert_eq!(clients(""), None);
    }

    #[test]
    fn short_numbers() {
        assert_eq!([0.0, 7.0, 7.4449, 1234.567, 981_353.3, 0.012_345].map(short), ["0", "7", "7.445", "1235", "981353", "0.01235"]);
    }
}
