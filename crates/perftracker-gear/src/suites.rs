//! The verdicts: what a job says about the product, and what the runs of its suite say together.
//!
//! - A line is a test with all its points on the X axis. It has an answer to each check, see `CLIENT` and the next ones.
//! - A group of tests has the worst answers of its lines, and a job has the worst ones of its groups: the strip.
//! - A suite is a name with a profile and a host: the results of another profile or of another computer can't be compared. The
//!   title of a job is not a part of it, people write there what is special in this run.
//!
//! The page of a suite is about the name alone: what the suite is and can run with, its latest jobs and its tests. The verdicts on it
//! are the ones of one environment, and lead to the other ones.
//!
//! Only main runs are compared, see `Suite::main`: a short check with few of the tests says little. A run that has ended early
//! can be a main one: a long run that broke knows more than a short one that did not.
//!
//! - Where more workers give nothing more is not a problem by itself, each product has such a place. It is told next to the
//!   verdicts, see `scaling`, also if the suite expects nothing.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::Duration;
use sea_orm::{ColumnTrait, Condition, FromQueryResult, JsonValue, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::contract::{self, Check, Confirmation, Dimension, LoadExpectation, Measure, Op, ProblemTest, SuiteInfo, Verdict};
use crate::db::{Q, all_of, in_select, int4, is_any};
use crate::entity::{artifact, job, test};
use crate::error::{Error, Res};
use crate::growth;
use crate::job as jobs;
use crate::limits::heavy;
use crate::py::{self, J, Time, time_drf};
use crate::results::{self, Family};
use crate::rules::{ERRORS_ALLOWED, Rules};
use crate::{env_node as env, hosts, obj, problem as problems, project as projects};

// The checks, in the order of the strip
const ENV: usize = Check::Environment as usize;
const BACKGROUND: usize = Check::BackgroundLoad as usize;
const CLIENT: usize = Check::Client as usize;
const ERRORS: usize = Check::Errors as usize;
const VOLUME: usize = Check::Volume as usize;
const WORKERS: usize = Check::Workers as usize;
const CONNECTIONS: usize = Check::Connections as usize;
const NOISE: usize = Check::Noise as usize;
const CUSTOM: usize = Check::Custom as usize;
const CHECKS: usize = Check::ALL.len();

// The answers
const PROVED: Verdict = Verdict::Proved;
const DISPROVED: Verdict = Verdict::Disproved;
const NOT_VALID: Verdict = Verdict::NotValid;
const UNSURE: Verdict = Verdict::Unsure;
const NOT_MEASURED: Verdict = Verdict::NotMeasured;
const NONE: Verdict = Verdict::NoAnswer;

/// The answers that a person can confirm or ignore
const BAD: [Verdict; 4] = [DISPROVED, NOT_VALID, UNSURE, NOT_MEASURED];
/// Two amounts of data are the same up to this part: a measured one is never exact
const SAME_VOLUME: f64 = 0.1;
/// So many charts are in the text of a new problem
const NAMED: usize = 10;

/// So many last results tell how a line ends, and so many places are told
const FEW: usize = 3;
/// Without an expectation, a request that is slower than at the start by so many % is not a problem, but nobody can say that it is fine
const SLOWER: f64 = 20.0;
/// More workers may lower the rate by this part, two runs of the same product differ by that much
const LOWER: f64 = 0.1;
/// So many workers must give two times the rate of one, or the suite has to say why not
const MANY: i64 = 8;
const TWICE: f64 = 2.0;
/// A guard is near its bound from this part of it
const NEAR: f64 = 0.8;
/// A line whose typical result is so far from its trend is steady, and one with so much jumps: its results can't be trusted
const STEADY: f64 = 0.1;
const JUMPY: f64 = 0.2;
/// With less results of a line nobody can be sure that it jumps
const SURE: usize = 5;
/// A result just over the bound of the suite, up to so many times, is too close to say
const OVER: f64 = 1.2;
/// A shorter load says little, in seconds
const SHORT: f64 = 3.0;
/// So many charts of the background load are in the evidence
const BUSY: usize = 3;
/// The main runs that are compared, and all runs in the table of a suite
const HISTORY: usize = 8;
/// So many runs after a job are looked at to know its difference between runs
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
/// The results of one check of the load on the chart of an opened row
const MAX_POINTS: usize = 200;
/// A problem that comes and goes so many times is unstable
const FLIPS: usize = 3;
/// With less runs nothing is typical
const TYPICAL_RUNS: usize = 3;
const CACHE: usize = 300;
const PER_PAGE: usize = 50;
/// So many latest jobs are on the page of a suite and of each its test, and are looked through for a test
const LAST: usize = 5;
const LOOKED: usize = 20;
/// So many command lines of a test are shown: a test with much data has one for each size
const COMMANDS: usize = 5;
pub const MAX_JOBS: usize = 25;

type Answers = [Verdict; CHECKS];
/// A test of a job: its group, tag, description and command line
type Known = (String, String, String, String);
/// The number of the errors of each test of a job, by the group and the tag
type Errors = HashMap<(String, String), i64>;

/// One expectation of a line, and what the run says about it
#[derive(Clone)]
struct Fact {
    check: usize,
    /// What is expected
    what: String,
    /// What is measured
    real: String,
    /// The same for a list of problems, where nobody sees `what`
    text: String,
    answer: Verdict,
    /// The suite says it. If not, it is a default of the server
    own: bool,
    /// Its name in the code of the suite, see `perftrackerlib.code`: the page shows how it is configured
    rule: String,
    /// Which one it is, if the same rule says several things about a line
    part: String,
    because: String,
    /// How far it is out of what is expected, as a part of the expected value. Infinite if no difference between runs can excuse it
    excess: f64,
    /// The place on the X axis
    at: Option<String>,
    /// More to show: a measured thing of the load, or the background load before the tests
    load: J,
    background_load: J,
}

impl Fact {
    fn new(check: usize, answer: Verdict, what: impl Into<String>, real: impl Into<String>) -> Self {
        let real = real.into();
        Fact {
            check,
            what: what.into(),
            text: real.clone(),
            real,
            answer,
            own: false,
            rule: String::new(),
            part: String::new(),
            because: String::new(),
            excess: 0.0,
            at: None,
            load: J::Null,
            background_load: J::Null,
        }
    }
    fn own(mut self, because: String) -> Self {
        (self.own, self.because) = (true, because);
        self
    }
    fn part(mut self, part: impl Into<String>) -> Self {
        self.part = part.into();
        self
    }
    /// What a decision about it has, see `problems::reason`. It has no bounds and no results, so it is the same in the next runs
    fn reason(&self) -> String {
        let name = match self.load.get("what").as_str() {
            Some(what) => what.to_owned(),
            None if self.rule.is_empty() => self.what.clone(),
            None => [self.rule.as_str(), self.part.as_str()].join(" ").trim().to_owned(),
        };
        problems::reason(self.check, Some(&name))
    }
    fn at(mut self, at: &str, excess: f64) -> Self {
        (self.at, self.excess) = (Some(at.to_owned()).filter(|a| !a.is_empty()), excess);
        self
    }
}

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
    /// All places with a result, also with a failed one: the name, and the number if the X axis has numbers
    places: Vec<(String, Option<f64>)>,
    /// The same points by the numbers of the X axis
    numbers: Vec<(f64, f64)>,
    broken: Option<Broken>,
    facts: Vec<Fact>,
    /// What is wrong in words, by the check
    texts: [String; CHECKS],
    /// How far the worst point is out of what is expected, as a part of the expected value
    excess: [f64; CHECKS],
    load: Vec<J>,
    /// The places of the results that are out of the zone and are not a problem, because the line came back
    glitches: Vec<String>,
    /// How far a typical result is from the trend of the line, as a part of it, see `growth::scatter`
    variation: Option<f64>,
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
    Some(if unit.contains("in db") { VOLUME } else { clients(&unit).unwrap_or(VOLUME) })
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

/// How the API tells the answers
fn letters(answers: &Answers) -> String {
    answers.iter().map(|a| a.letter()).collect()
}

fn worst(answers: impl Iterator<Item = Verdict>) -> Verdict {
    answers.min().unwrap_or(NONE)
}

/// A number for a person: 4 digits are enough
fn short(value: f64) -> String {
    let digits = if value == 0.0 { 0.0 } else { value.abs().log10().floor() + 1.0 };
    let round = 10f64.powf((4.0 - digits).max(0.0));
    let rounded = (value * round).round() / round;
    rounded.to_string()
}

/// Of some verdicts of the load: (how many are proved, disproved, not measured)
fn of_counts((proved, disproved, not_measured): (usize, usize, usize)) -> Verdict {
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
        first: LoadExpectation,
        counts: (usize, usize, usize),
        worst: Option<(f64, String, i32)>,
        /// The numbers of the results where it is measured, and the ones of them where it is not as expected
        known: Vec<usize>,
        failed: Vec<usize>,
        near: i64,
        points: Vec<J>,
    }
    let mut ret: Vec<Load> = vec![];
    for (at, (cell, x)) in line.iter().zip(x).enumerate() {
        let id = cell.as_ref().map_or(0, |c| c.id);
        let list = cell.as_ref().and_then(|c| c.expectations.as_ref());
        for e in contract::stored_list::<LoadExpectation>(list) {
            let is_same = |l: &Load| {
                let f = &l.first;
                f.what == e.what && f.op == e.op && f.bound == e.bound && f.guard == e.guard && f.unsure == e.unsure
            };
            let n = ret.iter().position(is_same).unwrap_or(ret.len());
            if n == ret.len() {
                ret.push(Load { first: e.clone(), counts: (0, 0, 0), worst: None, known: vec![], failed: vec![], near: 0, points: vec![] });
            }
            let load = &mut ret[n];
            let failed = e.verdict == DISPROVED;
            match e.verdict {
                PROVED => {
                    load.counts.0 += 1;
                    load.known.push(at);
                }
                DISPROVED => {
                    load.counts.1 += 1;
                    load.known.push(at);
                    load.failed.push(at);
                }
                _ => load.counts.2 += 1,
            }
            if let Some(number) = &e.value {
                let value = number.as_f64().unwrap_or_default();
                if load.points.len() < MAX_POINTS {
                    let shown = J::from(&JsonValue::Number(number.clone()));
                    load.points.push(J::List(vec![x.as_str().into(), shown, i64::from(id).into(), i64::from(failed).into()]));
                }
                let bound = e.bound.as_f64().unwrap_or_default();
                load.near += i64::from(e.op.is_upper() && bound > 0.0 && value >= bound * NEAR);
                // How bad it is: far on the wrong side of the bound, and on any side of it for '='
                let bad = |value: f64| match e.op {
                    op if op.is_upper() => value,
                    op if op.is_lower() => -value,
                    _ => (value - bound).abs(),
                };
                if load.worst.as_ref().is_none_or(|w| bad(value) > bad(w.0)) {
                    // A suite can explain the value there: which container is at its limit
                    load.first.because.clone_from(&e.because);
                    load.worst = Some((value, x.clone(), id));
                }
            }
        }
    }
    let json = |l: Load| {
        // One moment over a bound is a glitch as in a chart. But a deadlock or a lost row must never be there
        let is_exact = l.first.op == Op::Equal;
        let is_glitch = !l.first.guard && !is_exact && l.known.len() > 1 && growth::without_glitches(&l.known, &l.failed).is_empty();
        let counts = if is_glitch { (l.counts.0 + l.counts.1, 0, l.counts.2) } else { l.counts };
        let answer = of_counts(counts);
        let answer = if l.first.unsure && l.first.guard && answer == DISPROVED { UNSURE } else { answer };
        obj! {
            "what" => &l.first.what, "op" => l.first.op.text(), "bound" => J::from(&JsonValue::Number(l.first.bound.clone())),
            "unit" => &l.first.unit, "because" => &l.first.because, "guard" => l.first.guard, "unsure" => l.first.guard && l.first.unsure,
            "value" => l.worst.as_ref().map(|w| w.0), "test" => l.worst.as_ref().map(|w| i64::from(w.2)), "at" => l.worst.map(|w| w.1),
            "answer" => answer.letter().to_string(), "failed" => l.failed.len() as i64, "of" => l.known.len() as i64,
            "near" => l.near, "points" => J::List(l.points),
        }
    };
    ret.into_iter().map(json).collect()
}

/// The page of a suite has no charts of the load
fn without_points(load: &J) -> J {
    let mut load = load.clone();
    if let J::Dict(load) = &mut load {
        load.set("points", J::List(vec![]));
    }
    load
}

/// 3 digits are enough for a measured number: '4.45 times', '0.82%'
fn brief(value: f64) -> String {
    let digits = if value == 0.0 { 1.0 } else { value.abs().log10().floor() + 1.0 };
    let round = 10f64.powf((3.0 - digits).clamp(0.0, 4.0));
    ((value * round).round() / round).to_string()
}

/// A measured number with its unit: '28.3 MB per second', '0.82%', '5 iops'
fn measured(value: f64, unit: &str) -> String {
    if let Some(rest) = unit.strip_prefix("bytes").filter(|_| value.abs() >= 1000.0) {
        let (size, name) = [(1e12, "TB"), (1e9, "GB"), (1e6, "MB"), (1e3, "KB")]
            .into_iter()
            .find(|(size, _)| value.abs() >= *size)
            .unwrap_or((1.0, "bytes"));
        return format!("{} {name}{rest}", brief(value / size));
    }
    match unit {
        "" => brief(value),
        "%" => format!("{}%", brief(value)),
        _ => format!("{} {unit}", brief(value)),
    }
}

/// '1 worker', '8 workers'
fn plural(n: f64, unit: &str) -> String {
    let one = unit.trim_end_matches('s');
    format!("{} {one}{}", short(n), if n == 1.0 { "" } else { "s" })
}

/// ' ms, p95' after a number
fn unit_of(metrics: &str) -> String {
    if metrics.is_empty() { String::new() } else { format!(" {metrics}") }
}

/// Is it a number of connections: open ones, or failed ones if less is better
fn counts_connections(metrics: &str) -> bool {
    !is_rate(metrics) && metrics.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["connection", "connections"].contains(&w))
}

/// What one line of a chart says about each check
struct Facts<'a> {
    family: &'a Family,
    n: usize,
    flavour: &'a results::Flavour,
    cells: &'a [Option<results::Cell>],
    rules: &'a Rules,
    /// The places with a result
    known: Vec<usize>,
    scores: Vec<Option<f64>>,
    /// What the X axis is about
    main: Option<usize>,
    load: Vec<J>,
    /// None if the line has too few results, or if a jump says nothing about them
    scatter: Option<growth::Scatter>,
    ret: Vec<Fact>,
}

impl<'a> Facts<'a> {
    fn add(&mut self, fact: Fact) {
        self.ret.push(fact);
    }
    /// Gives the name to all facts that `find` adds
    fn named(&mut self, rule: &str, find: impl FnOnce(&mut Self)) {
        let first = self.ret.len();
        find(self);
        self.ret[first..].iter_mut().for_each(|f| rule.clone_into(&mut f.rule));
    }
    fn valid(&self) -> Vec<usize> {
        self.known.iter().copied().filter(|n| self.scores[*n].is_some()).collect()
    }
    fn answer(&self, check: usize) -> Verdict {
        worst(self.ret.iter().filter(|f| f.check == check).map(|f| f.answer))
    }

    /// The load client and the environment: a third of the results with a failed guard is too much. A value next to its bound is no proof
    fn guards(&mut self) {
        let all = self.known.len();
        for check in [CLIENT, ENV] {
            let own: Vec<J> = self.load.iter().filter(|l| check_of_load(l) == check && l.get("guard").is_true()).cloned().collect();
            if own.is_empty() {
                continue;
            }
            let count = |l: &J, key: &str| l.get(key).as_int().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
            let mut facts: Vec<(usize, Fact)> = vec![];
            for load in &own {
                let (failed, near) = (count(load, "failed"), count(load, "near"));
                let is_soft = load.get("unsure").is_true();
                let answer = match load.get("answer").as_str() {
                    Some("m") => NOT_MEASURED,
                    // The results are valid. One of them is enough, because each value is about a whole test
                    _ if is_soft => {
                        if failed > 0 {
                            UNSURE
                        } else {
                            PROVED
                        }
                    }
                    _ if failed * NOT_VALID_PART >= all => NOT_VALID,
                    _ if near * NOT_VALID_PART >= all => UNSURE,
                    _ => PROVED,
                };
                facts.push((if is_soft { 0 } else { failed }, load_fact(check, answer, load)));
            }
            // Different guards can fail in different results
            let is_bad = |cell: &results::Cell| {
                let mut list = contract::stored_list::<LoadExpectation>(cell.expectations.as_ref());
                list.any(|e| e.is_not_valid() && check_of(e.guard, &e.what) == check)
            };
            let bad = self.cells.iter().flatten().filter(|c| is_bad(c)).count();
            if bad * NOT_VALID_PART >= all
                && facts.iter().all(|f| f.1.answer != NOT_VALID)
                && let Some((_, fact)) = facts.iter_mut().max_by_key(|f| f.0)
            {
                fact.answer = NOT_VALID;
            }
            self.ret.extend(facts.into_iter().map(|f| f.1));
            let seconds = median(self.cells.iter().flatten().filter_map(|c| c.seconds).collect());
            if let Some(seconds) = seconds.filter(|s| *s < SHORT) {
                let what = format!("The load runs for {SHORT} seconds or more");
                self.add(Fact::new(check, UNSURE, what, format!("{} s, it is too short to measure the load", short(seconds))));
            }
        }
    }

    fn errors(&mut self) {
        let allowed = self.rules.errors_allowed.unwrap_or(ERRORS_ALLOWED);
        let of = |c: &results::Cell| i64::from(c.errors.max(i32::from(c.failed)));
        let cells: Vec<(&results::Cell, usize)> =
            self.known.iter().filter_map(|n| Some((self.cells[*n].as_ref().filter(|c| !c.broken)?, *n))).collect();
        let what = if allowed == 0.0 { "No request fails".to_owned() } else { format!("At most {}% of the requests fail", short(allowed)) };
        if cells.is_empty() {
            return self.add(Fact::new(ERRORS, NOT_MEASURED, what, "All results are after the moment when the run broke"));
        }
        let errors: i64 = cells.iter().map(|c| of(c.0)).sum();
        let bad: Vec<&(&results::Cell, usize)> = cells.iter().filter(|c| of(c.0) > 0).collect();
        // A step without the number of its requests can't tell the part of the failed ones
        let has_loops = |c: &results::Cell| c.loops >= LOOPS;
        let requests: i64 = cells.iter().map(|c| i64::from(c.0.loops)).sum();
        let is_over = |errors: i64, loops: i64| errors as f64 * 100.0 > allowed * loops as f64 * (1.0 + 1e-9);
        let is_known = bad.iter().all(|c| has_loops(c.0));
        let answer = if errors == 0 {
            PROVED
        } else if !is_known || allowed == 0.0 || bad.iter().any(|c| c.0.failed || of(c.0) > 1 && is_over(of(c.0), c.0.loops.into())) {
            DISPROVED
        } else if !is_over(errors, requests) {
            PROVED
        } else if errors == 1 {
            UNSURE
        } else {
            DISPROVED
        };
        let of_requests = if is_known && requests > 0 && !bad.is_empty() {
            format!(", {}% of {requests} requests", short(errors as f64 * 100.0 / requests as f64))
        } else {
            String::new()
        };
        let s = if errors == 1 { "" } else { "s" };
        let mut real = match errors {
            0 => format!("No errors in {}", plural(cells.len() as f64, "result")),
            _ => format!("{errors} error{s} in {} of {} results{of_requests}", bad.len(), cells.len()),
        };
        if answer == UNSURE {
            real += ". One failure of so few requests can be a chance";
        }
        let first = bad.first().map(|c| self.family.x[c.1].clone()).unwrap_or_default();
        let because = self.rules.because("errors_allowed");
        let mut fact = Fact::new(ERRORS, answer, what, real).at(&first, f64::INFINITY);
        fact.own = self.rules.errors_allowed.is_some();
        fact.because = because;
        self.add(fact);
    }

    /// The shape of the line. The expected zone comes from its own points
    fn shape(&mut self) {
        let (family, expected) = (self.family, &self.flavour.expected[0]);
        let zone = family.shape(self.n, 0);
        if zone.is_null() {
            return;
        }
        let is_expected = zone.get("growth").as_str() != Some(growth::NO_JUMP);
        let out = numbers(zone.get("out"));
        let check = if expected.growth == "zero" && !counts_connections(&family.metrics) { ERRORS } else { self.main.unwrap_or(CUSTOM) };
        let unit = unit_of(&family.metrics);
        let limit = |side: &str, n: usize| zone.get(side).as_list().and_then(|l| l.get(n)).filter(|v| !v.is_null()).map(py::number);
        // How far a point is out of the zone, and the border of it
        let far = |n: usize| -> Option<(f64, String)> {
            let value = self.scores[n]?;
            let part = |by: f64, of: f64| if of == 0.0 { f64::INFINITY } else { by / of.abs() };
            match (limit("low", n), limit("high", n)) {
                (_, Some(high)) if value > high => Some((part(value - high, high), format!("at most {}", short(high)))),
                (Some(low), _) if value < low => Some((part(low - value, low), format!("at least {}", short(low)))),
                _ => None,
            }
        };
        let what = if is_expected { self.shape_text(&zone) } else { "The last result is not far worse than the ones before it".to_owned() };
        let found = out.iter().filter_map(|n| Some((far(*n)?, *n))).max_by(|a, b| a.0.0.total_cmp(&b.0.0));
        let fact = if let Some(((by, border), n)) = found {
            let more = if !is_expected {
                ". The suite expects nothing from this chart, but the results before it were steady".to_owned()
            } else if out.len() > 1 {
                format!(". {} of {} points are out of the zone", out.len(), self.known.len())
            } else {
                String::new()
            };
            // The line that fits the points can go below zero, and such a limit says nothing to a person
            let expected = if limit("high", n).is_some_and(|high| high <= 0.0) {
                "above the expected zone".to_owned()
            } else {
                format!("expected {border}")
            };
            let at = if family.x[n].is_empty() { String::new() } else { format!(" at {}", family.x[n]) };
            let mut real = format!("{}{unit}{at}, {expected}{more}", short(self.scores[n].unwrap_or_default()));
            let mut answer = self.excused_at(DISPROVED, &out, &mut real);
            if is_expected {
                answer = self.excused_by_scatter(answer, by, out.len(), &mut real);
            }
            Fact::new(check, answer, what, real).at(&family.x[n], by)
        } else {
            let values: Vec<f64> = self.valid().iter().filter_map(|n| self.scores[*n]).collect();
            if !is_expected {
                return;
            }
            let glitches = numbers(zone.get("tolerated")).len();
            let came_back = match glitches {
                0 => String::new(),
                1 => ". One result is out of the zone, but the line came back".to_owned(),
                n => format!(". {n} results are out of the zone, but the line came back"),
            };
            match (values.iter().copied().reduce(f64::min), values.iter().copied().reduce(f64::max)) {
                (Some(low), Some(high)) if low == high => Fact::new(check, PROVED, what, format!("{}{unit}", short(low))),
                (Some(low), Some(high)) => Fact::new(check, PROVED, what, format!("{} to {}{unit}{came_back}", short(low), short(high))),
                _ => Fact::new(check, NOT_MEASURED, what, "No result"),
            }
        };
        self.add(if is_expected { fact.own(String::new()) } else { fact });
    }

    fn shape_text(&self, zone: &J) -> String {
        let (expected, unit) = (&self.flavour.expected[0], unit_of(&self.family.metrics));
        let border = |t: &str| format!("{}{unit}", t.split_once('-').map_or("", |t| t.1));
        let text = match expected.growth.as_str() {
            "flat" => "It stays flat".to_owned(),
            "linear-growing" => "It grows evenly".to_owned(),
            "linear-stick" => "It is flat, then it grows evenly".to_owned(),
            "zero" => "It is always 0".to_owned(),
            t if t.starts_with("below-") => format!("At most {}", border(t)),
            t => format!("At least {}", border(t)),
        };
        let threshold = py::number(zone.get("threshold"));
        let within = if threshold > 0.0 { format!(", within {}%", short(threshold)) } else { String::new() };
        let side = if self.family.less_better { "most" } else { "least" };
        text + &within + &expected.limit.map(|l| format!(", and is at {side} {}{unit}", short(l))).unwrap_or_default()
    }

    /// How far the results are from a smooth trend. A line that only gets slower has none of it
    fn find_scatter(&mut self) {
        let family = self.family;
        let is_own = self.rules.variation.is_some();
        if !is_own && (!self.is_speed() || self.flavour.expected[0].growth == "zero") {
            return;
        }
        let Some(numbers1) = family.numbers.as_deref() else { return };
        let is_valid = |n: &usize| self.cells[*n].as_ref().is_some_and(|c| c.not_valid.is_empty());
        let points: Vec<(f64, f64)> =
            self.valid().into_iter().filter(is_valid).filter_map(|n| Some((numbers1[n], self.scores[n]?))).collect();
        self.scatter = growth::scatter(&points);
    }

    /// Is it a rate or a latency
    fn is_speed(&self) -> bool {
        let family = self.family;
        family.less_better && !counts_connections(&family.metrics) || is_rate(&family.metrics)
    }

    fn variation(&mut self) {
        let Some(found) = &self.scatter else { return };
        let (value, count) = (found.typical, found.count);
        let own = self.rules.variation.map(|percent| percent / 100.0);
        let answer = match own {
            _ if value <= own.unwrap_or(STEADY) * (1.0 + 1e-9) => PROVED,
            _ if count < SURE => UNSURE,
            Some(bound) if value > bound * OVER => DISPROVED,
            None if value > JUMPY => NOT_VALID,
            _ => UNSURE,
        };
        let percent = |v: f64| brief(v * 100.0);
        let what = format!("A typical result is within {}% of the trend", percent(own.unwrap_or(STEADY)));
        let few = if answer == UNSURE && count < SURE { format!(". It needs {SURE} results to be sure") } else { String::new() };
        let real = format!("{}% from the trend, in {}{few}", percent(value), plural(count as f64, "result"));
        let at = self.family.numbers.as_ref().and_then(|x| x.iter().position(|x| *x == found.worst)).map(|n| self.family.x[n].clone());
        let mut fact = Fact::new(NOISE, answer, what, real).at(&at.unwrap_or_default(), value);
        if own.is_some() {
            fact = fact.own(self.rules.because("variation"));
        }
        self.add(fact);
    }

    /// A line that jumps can leave its zone by chance. A small distance says nothing then, but a big one is real. It is not a chance
    /// if most of the results are out
    fn excused_by_scatter(&self, answer: Verdict, excess: f64, out: usize, real: &mut String) -> Verdict {
        let Some(found) = self.scatter.as_ref().filter(|s| s.typical > STEADY) else { return answer };
        if answer == DISPROVED && excess <= found.typical && out * 2 <= self.known.len() {
            real.push_str(&format!(". The results jump by {}%, so it can be a chance", brief(found.typical * 100.0)));
            return UNSURE;
        }
        answer
    }

    /// How much slower a request is than at the start of the same run
    fn slower(&mut self) {
        let family = self.family;
        let Some(numbers1) = family.numbers.as_deref() else { return };
        let check = self.main.unwrap_or(VOLUME);
        let place = |x: f64| format!("{} {}", short(x), family.x_unit).trim().to_owned();
        let unit = unit_of(&family.metrics);
        let text = |c: &growth::Change| {
            let by = c.slower.round();
            let change = if by >= 0.0 { format!("{}% slower", short(by)) } else { format!("{}% faster", short(-by)) };
            format!("{change}, from {} to {}{unit}", short(c.start), short(c.value))
        };
        let valid = self.valid();
        let Some(last) = valid.last().map(|n| numbers1[*n]) else { return };
        if self.rules.slower.is_empty() {
            // Only a hint: the suite knows how much is fine
            let is_known = self.ret.iter().any(|f| f.check == check);
            if check != VOLUME || is_known || !self.is_speed() || valid.len() <= FEW {
                return;
            }
            if let Some(c) = growth::change(family.less_better, numbers1, &self.scores, last) {
                let is_fine = c.slower <= SLOWER;
                let more = if is_fine { "" } else { ". The suite does not say how much slower it may be" };
                let what = format!("Without an expectation, at most {SLOWER}% slower than at the start is OK");
                let real = format!("{} at {}{more}", text(&c), place(last));
                self.add(Fact::new(check, if is_fine { PROVED } else { UNSURE }, what, real).at(&family.x[c.at], 0.0).part("default"));
            }
            return;
        }
        let because = self.rules.because("slower");
        let mut is_bad = false;
        for (at, percent) in self.rules.slower.clone() {
            let what = format!("At {} a request is at most {}% slower than at the start", place(at), short(percent));
            let fact = match growth::change(family.less_better, numbers1, &self.scores, at) {
                None if last < at => {
                    // It can be too slow before the place already
                    match growth::change(family.less_better, numbers1, &self.scores, last).filter(|c| c.slower > percent + growth::CLOSE) {
                        Some(c) => {
                            let mut real = format!("{} already at {}", text(&c), place(last));
                            let answer = self.excused_at(DISPROVED, &[c.at], &mut real);
                            Fact::new(check, answer, what, real).at(&family.x[c.at], (c.slower - percent) / 100.0)
                        }
                        None => Fact::new(check, NONE, what, format!("Not reached, the last result is at {}", place(last))),
                    }
                }
                None => Fact::new(check, NOT_MEASURED, what, "Too few results"),
                Some(c) => {
                    let over = c.slower - percent;
                    let answer = if over <= 1e-6 {
                        PROVED
                    } else if over <= growth::CLOSE {
                        UNSURE
                    } else {
                        DISPROVED
                    };
                    let mut real = text(&c);
                    let answer = self.excused_at(answer, &[c.at], &mut real);
                    let answer = self.excused_by_scatter(answer, over / 100.0, 1, &mut real);
                    let mut fact = Fact::new(check, answer, what, real).at(&family.x[c.at], over / 100.0);
                    fact.text = format!("{} at {}, expected at most {}% slower", text(&c), place(at), short(percent));
                    fact
                }
            };
            is_bad |= fact.answer == DISPROVED;
            self.add(fact.own(because.clone()).part(place(at)));
        }
        let zone = growth::stairs(J::Null, &self.rules.slower, family.less_better, numbers1, &self.scores);
        let out = numbers(zone.get("out"));
        if let Some(first) = out.first().filter(|_| !is_bad) {
            let real = format!("{} between these places are slower than that", plural(out.len() as f64, "result"));
            self.add(
                Fact::new(check, UNSURE, "It is not slower on the way to them", real)
                    .at(&family.x[*first], 0.0)
                    .own(because)
                    .part("between"),
            );
        }
    }

    /// How many times more a line gives than another one, at the places that both have: a typical place, or the last ones if it is
    /// less there
    fn gain(&self, other: &results::Flavour) -> Option<(f64, usize)> {
        let other = results::scores(&other.cells[0]);
        let real: Vec<(f64, usize)> = self
            .valid()
            .into_iter()
            .filter_map(|n| {
                let (one, own) = (other.get(n).copied().flatten()?, self.scores[n]?);
                Some((if self.family.less_better { one / own } else { own / one }, n)).filter(|r| r.0.is_finite() && r.0 > 0.0)
            })
            .collect();
        let middle = |list: &[(f64, usize)]| {
            let mut list = list.to_vec();
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            list.get(list.len() / 2).copied()
        };
        let (all, last) = (middle(&real)?, middle(&real[real.len().saturating_sub(FEW)..])?);
        Some(if last.0 < all.0 { last } else { all })
    }

    /// An answer that is only about the product: a full load client explains less gain
    fn excused(&self, answer: Verdict, real: &mut String) -> Verdict {
        if answer == DISPROVED && [CLIENT, ENV].iter().any(|c| self.answer(*c) == NOT_VALID) {
            real.push_str(". The load client or the environment was at its limit, so it says little about the product");
            return UNSURE;
        }
        answer
    }

    /// The same for some places of the line: they are out of the range, but the client or the environment was at its limit at all of them
    fn excused_at(&self, answer: Verdict, points: &[usize], real: &mut String) -> Verdict {
        let is_valid = |n: &usize| self.cells[*n].as_ref().is_some_and(|c| c.not_valid.is_empty());
        if answer == DISPROVED && !points.iter().any(is_valid) {
            real.push_str(". The load client or the environment was at its limit there, so it says little about the product");
            return UNSURE;
        }
        answer
    }

    /// What more workers give. They are other lines of the same chart
    fn workers(&mut self, speedup: &J) {
        let family = self.family;
        let Some(check) = clients(&family.unit.to_lowercase()) else {
            // Tests that differ by something else can have a gain too
            return self.speedup(WORKERS, speedup);
        };
        self.speedup(check, speedup);
        let number = self.flavour.number;
        if check != WORKERS || number < 2 || !is_rate(&family.metrics) || family.less_better {
            return;
        }
        let name = |n: i64| plural(n as f64, &family.unit);
        let before = family.flavours.iter().filter(|f| (1..number).contains(&f.number));
        let least = before.filter_map(|f| Some((self.gain(f)?, f.number))).min_by(|a, b| a.0.0.total_cmp(&b.0.0));
        if let Some(((gain, n), other)) = least {
            let mut real = format!("With {} it is {} times the rate with {}", name(number), brief(gain), name(other));
            let mut answer = self.excused(if gain < 1.0 - LOWER { DISPROVED } else { PROVED }, &mut real);
            // One bad place must not decide, and the suite has not asked for this rule
            if answer == DISPROVED && self.valid().len() < FEW {
                real.push_str(&format!(". It needs {FEW} results to be sure"));
                answer = UNSURE;
            }
            let what = format!("More {}s do not lower the rate by more than {}%", family.unit, LOWER * 100.0);
            self.add(Fact::new(check, answer, what, real).at(&family.x[n], 1.0 / gain - 1.0).part("lower"));
        }
        // The first line with many workers says if the product scales at all
        let is_first = !family.flavours.iter().any(|f| (MANY..number).contains(&f.number));
        let one = family.flavours.iter().find(|f| f.number == 1);
        if speedup_of(speedup).is_none()
            && number >= MANY
            && is_first
            && let Some((gain, n)) = one.and_then(|one| self.gain(one)).filter(|g| g.0 < TWICE)
        {
            let what = format!("Without a formula, {} give at least {TWICE} times the rate of one", name(number));
            let real = format!("{} times. The suite does not say what is expected", brief(gain));
            self.add(Fact::new(check, UNSURE, what, real).at(&family.x[n], 0.0).part("default"));
        }
    }

    fn speedup(&mut self, check: usize, speedup: &J) {
        let family = self.family;
        let Some(gain) = speedup_of(speedup) else { return };
        let (out, times) = (numbers(gain.get("out")), py::number(gain.get("times")));
        let what = format!(
            "{} give at least {} times the {} of one",
            plural(self.flavour.number as f64, &family.unit),
            short(times),
            if family.less_better { "speed" } else { "rate" }
        );
        let one = family.flavours.iter().find(|f| f.number == 1);
        let fact = match one.and_then(|one| self.gain(one)) {
            None => Fact::new(check, NOT_MEASURED, what, "There are no results at the same places to compare"),
            Some((real, n)) => {
                let answer = if real < times * (1.0 - LOWER) {
                    DISPROVED
                } else if real < times * (1.0 - 1e-9) || !out.is_empty() {
                    UNSURE
                } else {
                    PROVED
                };
                let mut text = format!("{} times", brief(real));
                if answer != PROVED && !out.is_empty() {
                    text += &format!(", and less than expected in {} of {} results", out.len(), self.known.len());
                }
                let answer = self.excused(answer, &mut text);
                let mut fact = Fact::new(check, answer, what, text.clone()).at(&family.x[n], times / real - 1.0);
                fact.text = format!("{text} the result of one, expected at least {} times", short(times));
                fact
            }
        };
        self.add(fact.own(self.rules.because("scaling")));
    }

    /// The same if the number of the workers is on the X axis
    fn workers_on_axis(&mut self) {
        let family = self.family;
        let Some(numbers1) = family.numbers.as_deref().filter(|_| self.main == Some(WORKERS) && is_rate(&family.metrics)) else { return };
        let rates: Vec<(f64, f64, usize)> = self.valid().iter().filter_map(|n| Some((numbers1[*n], self.scores[*n]?, *n))).collect();
        let Some(one) = rates.first().copied().filter(|r| r.0 == 1.0 && r.1 > 0.0) else { return };
        if self.rules.scaling.is_some() {
            let part = |r: &(f64, f64, usize)| Some((r.1 / one.1 / self.rules.gain(r.0)?, *r));
            let Some((real, at)) = rates[1..].iter().filter_map(part).min_by(|a, b| a.0.total_cmp(&b.0)) else { return };
            let need = self.rules.gain(at.0).unwrap_or_default();
            let what = format!("{} give at least {} times the rate of one", plural(at.0, &family.x_unit), short(need));
            let mut text = format!("{} times", brief(at.1 / one.1));
            let answer = if real >= 1.0 - 1e-9 {
                PROVED
            } else if real >= 1.0 - LOWER {
                UNSURE
            } else {
                DISPROVED
            };
            let answer = self.excused(answer, &mut text);
            self.add(Fact::new(WORKERS, answer, what, text).at(&family.x[at.2], 1.0 / real - 1.0).own(self.rules.because("scaling")));
        } else if self.flavour.expected[0].growth.is_empty() {
            let mut best = one;
            let mut least: Option<(f64, (f64, f64, usize), f64)> = None;
            for r in &rates[1..] {
                if least.is_none_or(|l| r.1 / best.1 < l.0) {
                    least = Some((r.1 / best.1, *r, best.0));
                }
                if r.1 > best.1 {
                    best = *r;
                }
            }
            let Some((gain, at, other)) = least else { return };
            let what = format!("More {} do not lower the rate by more than {}%", family.x_unit, LOWER * 100.0);
            let mut real = format!("With {} it is {} times the rate with {}", short(at.0), brief(gain), short(other));
            let answer = self.excused(if gain < 1.0 - LOWER { DISPROVED } else { PROVED }, &mut real);
            self.add(Fact::new(WORKERS, answer, what, real).at(&family.x[at.2], 1.0 / gain - 1.0).part("lower"));
        }
    }

    fn connections(&mut self) {
        let family = self.family;
        let is_count = counts_connections(&family.metrics);
        let valid = self.valid();
        if is_count && family.less_better {
            let failed = valid.iter().filter_map(|n| Some((self.scores[*n]?, *n))).filter(|s| s.0 > 0.0);
            let fact = match failed.max_by(|a, b| a.0.total_cmp(&b.0)) {
                Some((most, n)) => {
                    let text = format!("{} failed at {}", short(most), family.x[n]);
                    Fact::new(CONNECTIONS, DISPROVED, "No connection fails", text).at(&family.x[n], f64::INFINITY)
                }
                None if valid.is_empty() => return,
                None => Fact::new(CONNECTIONS, PROVED, "No connection fails", "None failed"),
            };
            return self.add(fact);
        }
        let on_axis = axis(family) == Some(CONNECTIONS);
        if !is_count && !on_axis && self.rules.hold.is_none() {
            return;
        }
        // The most open connections without an error, and the first place with one
        let count = |n: usize| if is_count { self.scores[n] } else { family.numbers.as_ref().filter(|_| on_axis).map(|x| x[n]) };
        let held = |n: usize| -> Option<f64> { count(n) };
        let is_bad = |n: usize| self.cells[n].as_ref().is_some_and(|c| c.is_bad() && !c.broken);
        let hold = self.rules.hold;
        let first = self.known.iter().copied().find(|n| is_bad(*n));
        let good = self.known.iter().copied().take_while(|n| Some(*n) != first).filter_map(held).reduce(f64::max);
        let most = short(good.unwrap_or(0.0));
        let what = match hold {
            Some(hold) => format!("{} connections stay open, none fails", short(hold)),
            None => "No connection fails".to_owned(),
        };
        let is_held = hold.is_some_and(|h| good.is_some_and(|g| g >= h));
        let fact = if let Some(first) = first.filter(|_| !is_held) {
            let errors = self.cells[first].as_ref().map_or(0, |c| c.errors.max(1));
            let text = format!("{most} open, then {errors} failed at {}", family.x[first]);
            Fact::new(CONNECTIONS, DISPROVED, what, text).at(&family.x[first], f64::INFINITY)
        } else if is_held {
            Fact::new(CONNECTIONS, PROVED, what, format!("{most} open, none failed"))
        } else if good.is_none() {
            Fact::new(CONNECTIONS, NOT_MEASURED, what, "The number of the open connections is not known")
        } else if hold.is_some() {
            Fact::new(CONNECTIONS, UNSURE, what, format!("None failed, but the run has only {most}"))
        } else {
            Fact::new(CONNECTIONS, UNSURE, what, format!("None of {most} failed. The suite does not say how many it must hold"))
        };
        let because = self.rules.because("connections");
        self.add(if hold.is_some() { fact.own(because) } else { fact });
    }

    /// Did the work of one test go into the next one
    fn background_load(&mut self) {
        let all: Vec<(J, usize)> =
            self.known.iter().filter_map(|n| Some((J::from(self.cells[*n].as_ref()?.background_load.as_ref()?), *n))).collect();
        if all.is_empty() {
            return;
        }
        let what = "The system is quiet before each test starts";
        let known: Vec<&(J, usize)> = all.iter().filter(|n| !n.0.get("quiet").is_null()).collect();
        if known.is_empty() {
            return self.add(Fact::new(BACKGROUND, NOT_MEASURED, what, "The CPU and the disk were not measured between the tests"));
        }
        let wait = |n: &(J, usize)| py::number(n.0.get("wait"));
        let mut bad: Vec<&(J, usize)> = known.iter().copied().filter(|n| !n.0.get("quiet").is_true()).collect();
        bad.sort_by(|a, b| wait(b).total_cmp(&wait(a)));
        let typical = median(known.iter().map(|n| wait(n)).collect()).unwrap_or_default();
        let most = known.iter().map(|n| wait(n)).fold(0.0, f64::max);
        let mut fact = if let Some(first) = bad.first() {
            let after = first.0.get("after").as_str().filter(|a| !a.is_empty()).map(|a| format!(" after \"{a}\"")).unwrap_or_default();
            let place = &self.family.x[first.1];
            let at = if place.is_empty() { String::new() } else { format!(", at {place}") };
            let real = format!("Not quiet in {} of {} tests, after a wait of {} s{after}{at}", bad.len(), known.len(), short(wait(first)));
            let answer = if bad.len() * NOT_VALID_PART >= known.len() {
                NOT_VALID
            } else if bad.len() > 1 {
                UNSURE
            } else {
                PROVED
            };
            Fact::new(BACKGROUND, answer, what, real).at(place, 0.0)
        } else {
            Fact::new(BACKGROUND, PROVED, what, format!("Quiet after {} s, the longest wait was {} s", short(typical), short(most)))
        };
        let has_chart = |n: &&&(J, usize)| n.0.get("samples").as_list().is_some_and(|l| l.len() > 1);
        let evidence = bad.iter().filter(has_chart).take(BUSY).map(|(background_load, n)| {
            let mut background_load = background_load.clone();
            if let J::Dict(background_load) = &mut background_load {
                background_load.set("at", self.family.x[*n].as_str());
                background_load.set("test", self.cells[*n].as_ref().map(|c| c.id));
            }
            background_load
        });
        fact.background_load = J::List(evidence.collect());
        self.add(fact);
    }
}

/// A result with fewer requests has no useful part of the failed ones
const LOOPS: i32 = 100;

fn numbers(j: &J) -> Vec<usize> {
    j.as_list().into_iter().flatten().filter_map(|n| usize::try_from(n.as_int()?).ok()).collect()
}

/// `{"times": 4, "out": [...]}` of the only job
fn speedup_of(speedup: &J) -> Option<&J> {
    speedup.as_list().and_then(|l| l.first()).filter(|s| !s.is_null())
}

/// perftrackerlib calls the free part of a resource around a container at its limit so, and it says this before the container
const FREE_AT_LIMIT: &str = "Free while a limit is reached: ";
const HELD_BACK: &str = "a limit that is reached while the computer around it has much left holds the product back";

/// A limit that holds the product back. The name of the metric and its bound do not tell this rule, so it has its own words
fn limit_fact(check: usize, answer: Verdict, load: &J) -> Option<Fact> {
    let text = |k: &str| load.get(k).as_str().unwrap_or_default().to_owned();
    let what = text("what");
    let resource = what.strip_prefix(FREE_AT_LIMIT).filter(|_| load.get("unsure").is_true() && !load.get("value").is_null())?;
    let count = |k: &str| load.get(k).as_int().unwrap_or(0);
    let (failed, of, at) = (count("failed"), count("of"), text("at"));
    let real = match failed {
        0 => format!("Not held back in {of} of {of} results"),
        _ if at.is_empty() => format!("Held back in {failed} of {of} results"),
        _ => format!("Held back in {failed} of {of} results, for example at {at}"),
    };
    let mut fact = Fact::new(check, answer, format!("The {resource} limit does not hold the product back"), real).at(&at, f64::INFINITY);
    if failed > 0 {
        fact.text = format!("The {resource} limit holds the product back in {failed} of {of} results");
    }
    fact.load = load.clone();
    fact.rule = format!("expect: {what}");
    let because = text("because");
    let container = because.strip_prefix(HELD_BACK).map_or(because.as_str(), |s| s.trim_start_matches(['.', ' ']));
    Some(fact.own(container.to_owned()))
}

/// One measured thing of the load in words
fn load_fact(check: usize, answer: Verdict, load: &J) -> Fact {
    if let Some(fact) = limit_fact(check, answer, load) {
        return fact;
    }
    let text = |k: &str| load.get(k).as_str().unwrap_or_default().to_owned();
    let (what, op, unit) = (text("what"), text("op"), text("unit"));
    let bound = measured(py::number(load.get("bound")), &unit);
    let expected = format!("{what} {op} {bound}");
    let count = |k: &str| load.get(k).as_int().unwrap_or(0);
    let at = text("at");
    if load.get("value").is_null() {
        let mut fact = Fact::new(check, answer, expected, "Not measured").own(text("because"));
        fact.load = load.clone();
        fact.rule = format!("expect: {what}");
        return fact;
    }
    let value = measured(py::number(load.get("value")), &unit);
    let place = if at.is_empty() { String::new() } else { format!(" at {at}") };
    let failed = match count("failed") {
        0 => String::new(),
        n => format!(". Out of the bound in {n} of {} results", count("of")),
    };
    let side = match (failed.is_empty(), op.as_bytes().first()) {
        (true, Some(b'<')) => "At most ",
        (true, Some(b'>')) => "At least ",
        (true, _) => "Always ",
        _ => "",
    };
    let place = if op == "=" && failed.is_empty() { String::new() } else { place };
    let near = if answer == UNSURE && !load.get("unsure").is_true() { ". It is too close to the bound" } else { "" };
    let mut fact = Fact::new(check, answer, expected, format!("{side}{value}{place}{failed}{near}")).at(&at, f64::INFINITY);
    fact.text = format!("{what} is {value}, expected {op} {bound}");
    fact.load = load.clone();
    fact.rule = format!("expect: {what}");
    fact.own(text("because"))
}

/// None if the job has no results of this line
fn line_of(family: &Family, n: usize, speedup: &J) -> Option<Line> {
    let flavour = &family.flavours[n];
    let cells = &flavour.cells[0];
    let known: Vec<usize> = (0..cells.len()).filter(|n| cells[*n].is_some()).collect();
    if known.is_empty() {
        return None;
    }
    let rules = &flavour.rules[0];
    let axis = axis(family);
    let main = match rules.dimension {
        _ if counts_connections(&family.metrics) => Some(CONNECTIONS),
        Some(Dimension::Connections) => Some(CONNECTIONS),
        Some(Dimension::Workers) => Some(WORKERS),
        Some(Dimension::Data) => Some(VOLUME),
        _ => axis,
    };
    let mut facts = Facts {
        family,
        n,
        flavour,
        cells,
        rules,
        known: known.clone(),
        scores: results::scores(cells),
        main,
        load: load_of(cells, &family.x),
        scatter: None,
        ret: vec![],
    };
    facts.find_scatter();
    facts.guards();
    facts.named("errors_allowed", Facts::errors);
    facts.named("expected", Facts::shape);
    facts.named("slower", Facts::slower);
    facts.named("scaling", |f| {
        f.workers(speedup);
        f.workers_on_axis();
    });
    facts.named("connections", Facts::connections);
    facts.named("quiet", Facts::background_load);
    facts.named("variation", Facts::variation);
    let own: Vec<J> = facts.load.iter().filter(|l| [CUSTOM, ERRORS].contains(&check_of_load(l))).cloned().collect();
    for load in &own {
        let answer = load.get("answer").as_str().and_then(|a| Verdict::of(a.chars().next()?)).unwrap_or(NONE);
        facts.add(load_fact(check_of_load(load), answer, load));
    }
    let variation = facts.scatter.map(|s| s.typical);
    let (scores, load, facts) = (facts.scores, facts.load, facts.ret);

    let mut answers = [NONE; CHECKS];
    let mut texts: [String; CHECKS] = Default::default();
    let mut excess = [0.0f64; CHECKS];
    for check in 0..CHECKS {
        let own = || facts.iter().filter(|f| f.check == check);
        answers[check] = worst(own().map(|f| f.answer));
        let is_bad = [DISPROVED, NOT_VALID, UNSURE].contains(&answers[check]);
        let found = own().filter(|f| is_bad && f.answer == answers[check]).max_by(|a, b| a.excess.total_cmp(&b.excess));
        if let Some(found) = found {
            (texts[check], excess[check]) = (found.text.clone(), found.excess);
        }
    }
    let expected = &flavour.expected[0];
    let own = |f: &&Fact| f.own && ![CLIENT, ENV].contains(&f.check);
    let broken: Vec<(i32, usize)> = known.iter().filter_map(|n| cells[*n].as_ref().filter(|c| c.broken).map(|c| (c.id, *n))).collect();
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
        expects: facts.iter().any(|f| own(&f)),
        has_limit: expected.has_limit() || speedup_of(speedup).is_some() || !rules.slower.is_empty() || rules.hold.is_some(),
        expected: facts.iter().filter(own).filter(|f| f.load.is_null()).map(|f| f.what.as_str()).collect::<Vec<_>>().join("; "),
        points: known.iter().filter_map(|n| Some((family.x[*n].clone(), scores[*n]?))).collect(),
        places: known.iter().map(|n| (family.x[*n].clone(), family.numbers.as_ref().map(|x| x[*n]))).collect(),
        numbers: known.iter().filter_map(|n| Some((family.numbers.as_ref()?[*n], scores[*n]?))).collect(),
        broken: broken.iter().min().map(|(first, n)| Broken { first: *first, at: family.x[*n].clone(), count: broken.len() }),
        glitches: numbers(family.zone(n, 0).get("tolerated")).into_iter().map(|n| family.x[n].clone()).collect(),
        texts,
        excess,
        load,
        facts,
        variation,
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
fn operation(name: &str) -> String {
    let parts: Vec<&str> = name.split(", ").filter(|p| Measure::of(p).is_none()).collect();
    if parts.is_empty() { name.to_owned() } else { parts.join(", ") }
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
    deployment: Option<JsonValue>,
    status: String,
    end: Option<Time>,
    tests_total: i32,
}

struct Suite {
    project: i32,
    name: String,
    profile: J,
    /// The name of the deployment, empty if no run has described one
    deployment: String,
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
    fn profile_name(&self) -> String {
        self.profile.get("name").as_str().unwrap_or_default().to_owned()
    }
    fn json(&self, projects: &HashMap<i32, J>) -> J {
        let last = self.runs.first();
        obj! {
            "id" => self.id(), "project" => projects.get(&self.project).cloned().unwrap_or_default(), "name" => &self.name,
            "title" => last.map(|r| r.title.clone()), "profile" => self.profile.clone(), "deployment" => &self.deployment, "host" => &self.host, "host_id" => self.host_id,
            "about" => &self.about, "runs" => self.runs.len() as i64, "main" => self.main().len() as i64,
            "last" => last.and_then(|r| r.end.as_ref()).map(time_drf), "last_job" => last.map(|r| r.id),
            "status" => last.map(|r| obj! {"name" => if jobs::ALIVE.contains(&r.status.as_str()) { jobs::STALE } else { &r.status }}),
        }
    }
}

fn about(node: &env::Root) -> String {
    let cpus = node.cpus.filter(|n| *n > 0).map(|n| format!("{n} CPU{}", if n == 1 { "" } else { "s" }));
    let ram = node.ram_mb.filter(|n| *n > 0).map(|n| format!("{} GB", (f64::from(n) / 1024.0).round()));
    [cpus, ram].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// The jobs that have ended: a job that has not says nothing yet. The few that run are found on their own, so the database can
/// count the suites from an index, without the rows of the jobs
fn ended<R: DBRunner>(q: Q<'_, R>, project: i64) -> Condition {
    use job::Column as C;
    let edge = py::now() - Duration::seconds(jobs::STALE_SEC);
    let alive = q.select::<job::Entity>(C::Id, all_of().add(C::Status.is_in(jobs::ALIVE)).add(C::Heartbeat.gt(edge)));
    let cond =
        all_of().add(C::Deleted.eq(false)).add(C::End.is_not_null()).add(sea_orm::sea_query::ExprTrait::not(in_select(C::Id, alive)));
    if project != 0 { cond.add(C::ProjectId.eq(int4(project))) } else { cond }
}

/// The project and the name of a suite. The jobs of a suite without a name have the same title
type Name = (i32, String);

/// All jobs of these suites
fn of_names(names: &BTreeSet<Name>) -> Condition {
    use job::Column as C;
    let mut projects: BTreeMap<i32, Vec<&str>> = BTreeMap::new();
    names.iter().for_each(|(project, name)| projects.entry(*project).or_default().push(name));
    let mut any = Condition::any();
    for (project, names) in projects {
        let by_title = all_of().add(C::SuiteName.eq("")).add(C::Title.is_in(names.iter().copied()));
        any = any.add(all_of().add(C::ProjectId.eq(project)).add(Condition::any().add(C::SuiteName.is_in(names)).add(by_title)));
    }
    any
}

/// The suites of these jobs in all their environments. Reading the suites of a whole tenant costs much more
async fn of_jobs<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, ids: impl IntoIterator<Item = i32>) -> Res<Vec<Suite>> {
    use job::Column as C;
    let found: Vec<(i32, String, String)> =
        q.columns::<job::Entity, _>(all_of().add(is_any(C::Id, ids)), |s| s.columns([C::ProjectId, C::SuiteName, C::Title])).await?;
    let names = found.into_iter().map(|(project, suite, title)| (project, if suite.is_empty() { title } else { suite })).collect();
    all(app, q, project, Some(&names)).await
}

/// The suites on this page, the one with the newest job first, and the number of all suites
async fn page_of<R: DBRunner>(q: Q<'_, R>, project: i64, page: usize) -> Res<(BTreeSet<Name>, usize)> {
    use job::Column as C;
    let mut newest: HashMap<Name, (Option<Time>, i32)> = HashMap::new();
    for (name, cond) in [(C::SuiteName, C::SuiteName.ne("")), (C::Title, C::SuiteName.eq(""))] {
        let rows: Vec<(i32, String, Option<Time>, i32)> = q
            .columns::<job::Entity, _>(ended(q, project).add(cond), |s| {
                s.columns([C::ProjectId, name])
                    .column_as(C::End.max(), "newest_end")
                    .column_as(C::Id.max(), "newest_id")
                    .group_by(C::ProjectId)
                    .group_by(name)
            })
            .await?;
        for (project, name, end, id) in rows {
            let last = newest.entry((project, name)).or_insert((end, id));
            *last = (*last).max((end, id));
        }
    }
    let total = newest.len();
    let mut names: Vec<_> = newest.into_iter().map(|(name, last)| (std::cmp::Reverse(last), name)).collect();
    names.sort_unstable();
    Ok((names.into_iter().skip(page.saturating_sub(1).saturating_mul(PER_PAGE)).take(PER_PAGE).map(|n| n.1).collect(), total))
}

/// The jobs of the suite that have not ended, the newest first, and if each of them is in the same environment
async fn running<R: DBRunner>(app: &App, q: Q<'_, R>, suite: &Suite) -> Res<Vec<(bool, job::Model)>> {
    use job::Column as C;
    let edge = py::now() - Duration::seconds(jobs::STALE_SEC);
    // The running jobs of a tenant are few, and the jobs of a suite are many. With both in one query PostgreSQL can choose to read
    // all jobs of the project, so the suite is checked here
    let alive = all_of().add(C::Status.is_in(jobs::ALIVE)).add(C::Heartbeat.gt(edge));
    let found: Vec<(i32, i32, String, String)> =
        q.columns::<job::Entity, _>(alive, |s| s.columns([C::Id, C::ProjectId, C::SuiteName, C::Title])).await?;
    let is_of_suite =
        |project: i32, name: &str, title: &str| project == suite.project && suite.name == if name.is_empty() { title } else { name };
    let ids: Vec<i32> = found.into_iter().filter(|(_, project, name, title)| is_of_suite(*project, name, title)).map(|f| f.0).collect();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let alive = all_of().add(is_any(C::Id, ids)).add(C::Deleted.eq(false));
    let is_same = |s: &Suite| {
        // The first run that describes its deployment belongs to the runs that did not, see `group`
        let deployment = s.deployment == suite.deployment || suite.deployment.is_empty();
        s.profile_name() == suite.profile_name() && s.host == suite.host && deployment
    };
    let mut ret = vec![];
    for other in group(app, q, alive).await?.iter() {
        for run in &other.runs {
            ret.push((is_same(other), load(q, run.id).await?));
        }
    }
    ret.sort_by_key(|(_, j)| std::cmp::Reverse(j.id));
    Ok(ret)
}

/// The suites with the jobs that have ended, the one with the newest job first: only the ones with these names, or all
async fn all<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, only: Option<&BTreeSet<Name>>) -> Res<Vec<Suite>> {
    let mut cond = ended(q, project);
    if let Some(names) = only {
        if names.is_empty() {
            return Ok(vec![]);
        }
        cond = cond.add(of_names(names));
    }
    group(app, q, cond).await
}

/// The suites with the jobs that match the condition
async fn group<R: DBRunner>(app: &App, q: Q<'_, R>, cond: Condition) -> Res<Vec<Suite>> {
    use job::Column as C;
    let mut runs: Vec<Run> = q
        .models::<job::Entity, _>(cond, |s| {
            s.columns([C::Id, C::ProjectId, C::SuiteName, C::Title, C::EnvProfile, C::Deployment, C::Status, C::End, C::TestsTotal])
                .into_model()
        })
        .await?;
    runs.sort_by_key(|r| std::cmp::Reverse((r.end, r.id)));
    let ids: Vec<i32> = runs.iter().map(|r| r.id).collect();
    let nodes = env::roots_of_jobs(q, &ids).await?;
    let known: HashMap<i32, String> = hosts::visible(q, 0).await?.into_iter().map(|h| (h.id, h.name)).collect();
    let mut ret: Vec<Suite> = vec![];
    let mut places: HashMap<(i32, String, String, String, String), usize> = HashMap::new();
    let mut without: Vec<Suite> = vec![];
    // The older runs of a suite have no deployment. They belong to the only one that its newer runs have: a suite that begins
    // to describe its deployment keeps its history. With two deployments nobody knows, and they stay a row of their own
    let name_of = |run: &Run| if run.suite_name.is_empty() { run.title.clone() } else { run.suite_name.clone() };
    let mut deployments: HashMap<(i32, String), BTreeSet<String>> = HashMap::new();
    for run in &runs {
        let name = crate::profiles::deployment_name(run.deployment.as_ref());
        if !name.is_empty() {
            deployments.entry((run.project_id, name_of(run))).or_default().insert(name.to_owned());
        }
    }
    for run in runs {
        let own = nodes.get(&run.id).map_or(&[][..], Vec::as_slice);
        let profile = jobs::profile_of(run.env_profile.as_ref(), own.iter().map(|n| n.params.as_deref()));
        let described = deployments.get(&(run.project_id, name_of(&run)));
        let deployment = match crate::profiles::deployment_name(run.deployment.as_ref()) {
            "" => described.filter(|names| names.len() == 1).and_then(|names| names.first().cloned()).unwrap_or_default(),
            name => name.to_owned(),
        };
        let host_id = own.first().and_then(|n| n.hw_node_id).filter(|id| known.contains_key(id));
        let names: Vec<String> = own
            .iter()
            .map(|n| n.hw_node_id.and_then(|id| known.get(&id).cloned()).unwrap_or_else(|| results::shown_name(app, &n.name)))
            .collect();
        let name = name_of(&run);
        let suite = Suite {
            deployment,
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
        let place = (
            suite.project,
            suite.name.clone(),
            suite.profile.get("name").as_str().unwrap_or_default().to_owned(),
            suite.deployment.clone(),
            suite.host.clone(),
        );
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

/// A job with the runs before it, the newest first, and later runs that are only for its difference between runs
struct Runs {
    list: Vec<Run1>,
    later: Vec<Run1>,
}

/// The difference between runs of one job: how much its lines differ from other main runs of the same suite, environment and version of the
/// product. Nothing has changed between them, so a problem that is smaller than that can be a chance
struct RunDifference<'a> {
    lines: HashMap<Key<'a>, f64>,
    /// The runs it is measured with. Without them it is not known
    peers: Vec<i32>,
    /// The product was built from committed code. If not, its code can differ between the runs with the same version, and a part
    /// of the difference can be a change of the product: it is only shown, and no problem is excused with it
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

impl<'a> RunDifference<'a> {
    fn of(job: &job::Model, own: &'a [Line], others: &[&Run1]) -> Self {
        let mut ret = RunDifference { lines: HashMap::new(), peers: vec![], is_exact: !has_changes(job) };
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
        // The typical difference from the other runs, so that one odd run does not make everything a difference
        for (key, mut all) in found {
            all.sort_by(f64::total_cmp);
            ret.lines.insert(key, all[all.len() / 2]);
        }
        ret
    }
    /// The answers of a line. A small problem in a line with a big difference between runs is not a problem yet
    fn judge(&self, line: &Line) -> Answers {
        let mut ret = line.answers;
        if let Some(run_difference) = self.lines.get(&key(line)).filter(|_| self.is_exact) {
            for check in [VOLUME, WORKERS, CONNECTIONS, CUSTOM] {
                if ret[check] == DISPROVED && line.excess[check] <= *run_difference {
                    ret[check] = UNSURE;
                }
            }
        }
        ret
    }
    /// The same for the list of the problems. A line that is unsure without this difference only needs more data or an expectation: this is
    /// not a problem of the product
    fn problems(&self, line: &Line) -> Answers {
        let mut ret = self.judge(line);
        (0..CHECKS).filter(|c| line.answers[*c] == UNSURE).for_each(|c| ret[c] = NONE);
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
fn kind(history: &[Option<Verdict>]) -> &'static str {
    // A run that has not checked it is neither good nor bad
    let known: Vec<bool> =
        history.iter().flatten().filter(|a| [PROVED, DISPROVED, UNSURE].contains(a)).map(|a| [DISPROVED, UNSURE].contains(a)).collect();
    let Some(now) = history.first().copied().flatten() else { return "" };
    let count = known.iter().filter(|b| **b).count();
    if now == NOT_VALID {
        "not_valid"
    } else if known.windows(2).filter(|w| w[0] != w[1]).count() >= FLIPS || now == UNSURE {
        "unstable"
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

/// The check that a measured thing belongs to. perftrackerlib begins the errors that are not failed requests with `Errors: `:
/// lines in the logs, and containers that stopped
fn check_of_load(load: &J) -> usize {
    check_of(load.get("guard").is_true(), load.get("what").as_str().unwrap_or_default())
}

fn check_of(is_guard: bool, what: &str) -> usize {
    let what = what.to_lowercase();
    if !is_guard {
        if what.starts_with("errors: ") { ERRORS } else { CUSTOM }
    } else if what.contains("client") {
        CLIENT
    } else {
        ENV
    }
}

/// What the runs of a suite say about the newest of them
struct Report<'a> {
    runs: &'a [Run1],
    /// Of each run
    run_difference: Vec<RunDifference<'a>>,
    /// Of the lines of the newest run
    answers: Vec<Answers>,
    decided: problems::Decisions,
}

/// What people have said about one expectation, or about the same one of several lines
#[derive(Default)]
struct Said<'a> {
    /// None: a part of it still waits, or nobody has said anything
    confirmation: Option<Confirmation>,
    problem: Option<&'a problems::Decision>,
    /// The tests must run again. It does not change the confirmation
    rerun: Option<&'a problems::Decision>,
}

impl<'a> Said<'a> {
    /// An open problem of one line is enough. But all lines must be closed or ignored, so that nobody misses the one that is not
    fn of(all: &[Said<'a>]) -> Self {
        let find = |c: Confirmation| all.iter().find(|s| s.confirmation == Some(c));
        let is_decided = all.iter().all(|s| s.confirmation.is_some());
        let found = find(Confirmation::Open)
            .or_else(|| find(Confirmation::Closed).filter(|_| is_decided))
            .or_else(|| find(Confirmation::Ignored).filter(|_| is_decided));
        // A request that waits is before the ones that are closed
        let rerun = all.iter().filter_map(|s| s.rerun).max_by_key(|d| d.confirmation() == Confirmation::Open);
        Said { confirmation: found.and_then(|s| s.confirmation), problem: found.and_then(|s| s.problem), rerun }
    }
}

impl<'a> Report<'a> {
    async fn new<R: DBRunner>(q: Q<'_, R>, runs: &'a Runs) -> Res<Report<'a>> {
        Self::with(q, runs, &[DISPROVED, NOT_VALID]).await
    }
    /// What is decided about tests with these answers is read too
    async fn with<R: DBRunner>(q: Q<'_, R>, runs: &'a Runs, bad: &[Verdict]) -> Res<Report<'a>> {
        let everything: Vec<&Run1> = runs.list.iter().chain(&runs.later).collect();
        let runs = runs.list.as_slice();
        let run_difference: Vec<RunDifference> = runs.iter().map(|r| RunDifference::of(&r.0, &r.1, &everything)).collect();
        let answers: Vec<Answers> = runs.first().map(|r| r.1.iter().map(|l| run_difference[0].judge(l)).collect()).unwrap_or_default();
        let decided =
            match runs.first().filter(|r| answers.iter().flatten().any(|a| bad.contains(a)) || r.1.iter().any(|l| l.broken.is_some())) {
                Some((job, _)) => problems::decisions(q, job.id, job.project_id).await?,
                None => HashMap::new(),
            };
        Ok(Report { runs, run_difference, answers, decided })
    }
    fn lines(&self) -> &'a [Line] {
        self.runs.first().map_or(&[], |r| r.1.as_slice())
    }
    /// What is decided about one expectation of a line, about its check, or about the whole line, the most important one first
    fn decisions(&self, line: &Line, check: usize, one: Option<String>) -> impl Iterator<Item = &problems::Decision> {
        let all = problems::reason(check, None);
        let list = self.decided.get(&(line.group.clone(), line.tag.clone()));
        let covers = move |r: &String| r.is_empty() || *r == all || Some(r) == one.as_ref();
        list.into_iter().flatten().filter(move |(r, _)| covers(r)).map(|(_, d)| d)
    }
    /// What is decided about a check of a line, or only about one measured thing of it
    fn decision_about(&self, line: &Line, check: usize, what: Option<&str>) -> Option<&problems::Decision> {
        self.decisions(line, check, what.map(|w| problems::reason(check, Some(w)))).next()
    }
    /// What is decided about a problem of a line. If it fails several expectations of the check, somebody has to decide about each of them
    fn decision(&self, line: &Line, check: usize) -> Option<&problems::Decision> {
        if let Some(found) = self.decision_about(line, check, None) {
            return Some(found);
        }
        let failed = line.facts.iter().filter(|f| f.check == check && f.answer == line.answers[check]);
        let all: Option<Vec<_>> = failed.map(|f| self.decisions(line, check, Some(f.reason())).next()).collect();
        all?.first().copied()
    }
    fn said(&self, line: &Line, fact: &Fact) -> Said<'_> {
        let find = |is_rerun: bool| self.decisions(line, fact.check, Some(fact.reason())).find(|d| d.is_rerun() == is_rerun);
        let problem = find(false);
        Said { confirmation: problem.map(problems::Decision::confirmation), problem, rerun: find(true) }
    }
    /// The answer of an expectation of a line. The difference between the runs can excuse it
    fn answer_of(&self, n: usize, fact: &Fact) -> Verdict {
        if fact.answer == DISPROVED && self.answers[n][fact.check] == UNSURE { UNSURE } else { fact.answer }
    }
    /// What the pages show for each check of some lines: the letter of the answer, or what people have said about it. 'o' is an open
    /// problem, 'c' is a closed one, 'i' is ignored. While a part of the expectations waits for a person, it is the worst answer of this part
    fn shown(&self, own: &[usize], answers: &Answers) -> String {
        let show = |check: usize| {
            let facts = own.iter().flat_map(|n| self.lines()[*n].facts.iter().map(move |f| (*n, f))).filter(|(_, f)| f.check == check);
            let bad: Vec<(Verdict, Said)> = facts
                .map(|(n, f)| (self.answer_of(n, f), n, f))
                .filter(|(a, ..)| BAD.contains(a))
                .map(|(a, n, f)| (a, self.said(&self.lines()[n], f)))
                .collect();
            let has = |c: Confirmation| bad.iter().any(|(_, s)| s.confirmation == Some(c));
            let waits = bad.iter().filter(|(_, s)| s.confirmation.is_none()).map(|(a, _)| *a).min();
            match waits {
                _ if has(Confirmation::Open) => 'o',
                Some(answer) => answer.letter(),
                None if has(Confirmation::Closed) => 'c',
                None if has(Confirmation::Ignored) => 'i',
                None => answers[check].letter(),
            }
        };
        (0..CHECKS).map(show).collect()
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
        (0..CHECKS).map(|c| worst(answers.iter().map(|a| a[c])).letter()).collect()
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
            "tags" => vec![line.tag.clone()], "run_difference" => J::Null, "history" => history.collect::<String>(),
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
                let check = check_of_load(load);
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
        ret.sort_by_key(|c| (c.check != CUSTOM, std::cmp::Reverse(c.lines.len())));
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
                "open" => ![CLIENT, ENV].contains(&c.check) && decided.iter().any(Option::is_none),
                "problem" => decided.iter().find_map(|d| *d).map(problems::Decision::json),
            }
        };
        ret.into_iter().map(json).collect()
    }
    /// How much the lines of the job jump: a typical one, and the worst one. Null if no line has enough results
    fn variation(&self) -> J {
        let mut all: Vec<(f64, &Line)> = self.lines().iter().filter_map(|l| Some((l.variation?, l))).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some((worst, line)) = all.last() else { return J::Null };
        obj! {"typical" => all[all.len() / 2].0, "worst" => *worst, "worst_tag" => &line.tag, "lines" => all.len() as i64}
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
    /// The tests of a line are about one operation, together with the ones for its rate, latency and other numbers of workers
    fn operations(lines: &[Line]) -> Vec<((String, String), Vec<usize>)> {
        let mut ret: Vec<((String, String), Vec<usize>)> = vec![];
        let mut places: HashMap<(String, String), usize> = HashMap::new();
        for (n, line) in lines.iter().enumerate() {
            let key = (operation(&line.group), operation(&line.title));
            let place = *places.entry(key.clone()).or_insert_with(|| {
                ret.push((key, vec![]));
                ret.len() - 1
            });
            ret[place].1.push(n);
        }
        ret
    }
    /// The expectations of some lines. The same one of many lines is told once, with the worst of its answers
    fn facts(&self, own: &[usize]) -> Vec<J> {
        struct Found<'a> {
            fact: &'a Fact,
            answer: Verdict,
            line: &'a Line,
            is_by_chance: bool,
            lines: i64,
            bad: i64,
            /// The lines with the answers that a person can confirm, and what is said about them
            tests: Vec<&'a Line>,
            said: Vec<Said<'a>>,
        }
        let mut found: Vec<Found> = vec![];
        let place = |a: Verdict| a as usize;
        for n in own {
            let line = &self.lines()[*n];
            for fact in &line.facts {
                let answer = self.answer_of(*n, fact);
                let is_by_chance = answer != fact.answer;
                let is_bad = i64::from([DISPROVED, NOT_VALID, UNSURE].contains(&answer));
                let at = found.iter().position(|f| (f.fact.check, f.fact.own, &f.fact.what) == (fact.check, fact.own, &fact.what));
                match at.map(|at| &mut found[at]) {
                    Some(f) => {
                        (f.lines, f.bad) = (f.lines + 1, f.bad + is_bad);
                        let is_worse = place(answer) < place(f.answer) || answer == f.answer && fact.excess > f.fact.excess;
                        if is_worse {
                            (f.fact, f.answer, f.line, f.is_by_chance) = (fact, answer, line, is_by_chance);
                        }
                    }
                    None => found.push(Found { fact, answer, line, is_by_chance, lines: 1, bad: is_bad, tests: vec![], said: vec![] }),
                }
                if BAD.contains(&answer) {
                    let n = at.unwrap_or(found.len() - 1);
                    found[n].tests.push(line);
                    found[n].said.push(self.said(line, fact));
                }
            }
        }
        found.sort_by_key(|f| f.fact.check);
        let json = |f: Found| {
            let said = Said::of(&f.said);
            let tests = f.tests.iter().map(|l| J::List(vec![l.group.as_str().into(), l.tag.as_str().into()])).collect();
            let more = if f.is_by_chance { ". It is less than the difference between the runs" } else { "" };
            obj! {
                "check" => f.fact.check as i64, "what" => &f.fact.what, "real" => format!("{}{more}", f.fact.real),
                "answer" => f.answer.letter().to_string(), "own" => f.fact.own, "rule" => &f.fact.rule, "because" => &f.fact.because, "at" => f.fact.at.clone(),
                "group" => &f.line.group, "tag" => &f.line.tag, "metrics" => &f.line.metrics, "lines" => f.lines, "bad" => f.bad,
                "load" => f.fact.load.clone(), "background_load" => f.fact.background_load.clone(), "reason" => f.fact.reason(),
                "tests" => J::List(tests), "confirmation" => said.confirmation.map(|c| c.word().code),
                "problem" => said.problem.map(problems::Decision::json), "rerun" => said.rerun.map(problems::Decision::json),
            }
        };
        found.into_iter().map(json).collect()
    }
    /// The page of a suite: its tests, each with its expectations, its command lines, and the latest jobs that have it.
    /// `known` are the tests of the job in their order, `jobs` are the latest ones of the suite in any environment, the newest first
    fn tests(&self, known: &[Known], jobs: &[(job::Model, Errors)]) -> J {
        let own = self.lines();
        let answers = |id: i32, key: &(String, String)| {
            let n = self.runs.iter().position(|r| r.0.id == id)?;
            let lines = &self.runs[n].1;
            let mut found = Self::operations(lines).into_iter().filter(|(k, _)| k == key);
            let same: Vec<Answers> = found.next()?.1.iter().map(|n1| self.run_difference[n].judge(&lines[*n1])).collect();
            Some(letters(&std::array::from_fn(|c| worst(same.iter().map(|a| a[c])))))
        };
        let row = |(key, lines): ((String, String), Vec<usize>)| {
            let tags: HashSet<(&str, &str)> = lines.iter().map(|n| (own[*n].group.as_str(), own[*n].tag.as_str())).collect();
            let same: Vec<&Known> = known.iter().filter(|k| tags.contains(&(k.0.as_str(), k.1.as_str()))).collect();
            let mut texts: Vec<&str> = vec![];
            let mut commands: Vec<&str> = vec![];
            for (_, _, about, cmdline) in same {
                for (list, text) in [(&mut texts, about.trim()), (&mut commands, cmdline.trim())] {
                    if !text.is_empty() && !list.contains(&text) {
                        list.push(text);
                    }
                }
            }
            let count = commands.len();
            commands.truncate(COMMANDS);
            let of_job = |(job, errors): &(job::Model, Errors)| {
                let found: Vec<i64> = errors.iter().filter(|e| tags.contains(&(e.0.0.as_str(), e.0.1.as_str()))).map(|e| *e.1).collect();
                (!found.is_empty()).then(|| {
                    obj! {"id" => job.id, "end" => job.end.as_ref().map(time_drf), "product_ver" => job.product_ver.clone(),
                    "errors" => found.iter().sum::<i64>(), "answers" => answers(job.id, &key)}
                })
            };
            let facts: Vec<J> = self
                .facts(&lines)
                .iter()
                .map(|f| {
                    let mut f = f.clone();
                    if let J::Dict(fact) = &mut f {
                        // The words say it, and the page of the job has the charts
                        let no = ["load", "background_load", "at", "metrics", "reason", "tests", "confirmation", "problem", "rerun"];
                        fact.0.retain(|(key, _)| !no.contains(&key.as_str()));
                    }
                    f
                })
                .collect();
            obj! {
                "group" => &key.0, "title" => &key.1, "about" => texts.first().copied().unwrap_or_default(),
                "commands" => commands.iter().map(|c| J::from(*c)).collect::<Vec<_>>(), "commands_total" => count as i64,
                "charts" => lines.len() as i64, "facts" => J::List(facts), "jobs" => jobs.iter().filter_map(of_job).take(LAST).collect::<Vec<_>>(),
            }
        };
        J::List(Self::operations(own).into_iter().map(row).collect())
    }
    /// The page of a job: a row for each operation, with its answers, all its expectations, and what is wrong
    fn table(&self) -> J {
        let old: Vec<HashMap<(String, String), Answers>> = self
            .runs
            .iter()
            .zip(&self.run_difference)
            .map(|((_, lines), run_difference)| {
                let answers = |own: Vec<usize>| {
                    let all: Vec<Answers> = own.iter().map(|n| run_difference.problems(&lines[*n])).collect();
                    std::array::from_fn(|c| worst(all.iter().map(|a| a[c])))
                };
                Self::operations(lines).into_iter().map(|(key, own)| (key, answers(own))).collect()
            })
            .collect();
        let row = |(key, own): ((String, String), Vec<usize>)| {
            let all = self.lines();
            let answers: Answers = std::array::from_fn(|c| worst(own.iter().map(|n| self.answers[*n][c])));
            let problem = |check: usize| {
                let answer = answers[check];
                let bad: Vec<usize> = own.iter().copied().filter(|n| self.answers[*n][check] == answer).collect();
                let first = bad.iter().copied().max_by(|a, b| all[*a].excess[check].total_cmp(&all[*b].excess[check]).then(b.cmp(a)))?;
                let decided: Vec<_> = bad.iter().map(|n| self.decision(&all[*n], check)).collect();
                let history: Vec<Option<Verdict>> = old.iter().map(|r| r.get(&key).map(|a| a[check])).collect();
                let is_bad = |h: &Option<Verdict>| *h == Some(answer);
                let streak = history.iter().take_while(|h| is_bad(h) || h.is_none_or(|a| [NOT_MEASURED, NONE, NOT_VALID].contains(&a)));
                let since = history[..streak.count()].iter().rposition(is_bad).and_then(|n| self.runs.get(n));
                Some(obj! {
                    "check" => check as i64, "answer" => answer.letter().to_string(), "reason" => problems::reason(check, None),
                    "text" => &all[first].texts[check], "tag" => &all[first].tag, "kind" => kind(&history),
                    "tests" => bad.iter().map(|n| J::List(vec![all[*n].group.as_str().into(), all[*n].tag.as_str().into()])).collect::<Vec<_>>(),
                    "since" => since.map(|r| obj! {"job" => r.0.id, "ver" => r.0.product_ver.clone()}),
                    "open" => answer == DISPROVED && decided.iter().any(Option::is_none),
                    "problem" => decided.iter().find_map(|d| *d).map(problems::Decision::json),
                })
            };
            let bad = (0..CHECKS).filter(|c| [DISPROVED, NOT_VALID].contains(&answers[*c])).filter_map(problem);
            let mut tests: Vec<(&str, &str, &str)> = vec![];
            for line in own.iter().map(|n| &all[*n]) {
                let test = (line.group.as_str(), line.title.as_str(), line.metrics.as_str());
                if !tests.contains(&test) {
                    tests.push(test);
                }
            }
            obj! {
                "group" => &key.0, "title" => &key.1, "answers" => letters(&answers), "shown" => self.shown(&own, &answers),
                "charts" => J::List(tests.iter().map(|(g, t, m)| J::List(vec![(*g).into(), (*t).into(), (*m).into()])).collect()),
                "facts" => J::List(self.facts(&own)), "problems" => J::List(bad.collect()),
                "variation" => own.iter().filter_map(|n| Some(J::List(vec![all[*n].group.as_str().into(), all[*n].tag.as_str().into(), all[*n].variation?.into()]))).collect::<Vec<_>>(),
            }
        };
        obj! {
            "rows" => J::List(Self::operations(self.lines()).into_iter().map(row).collect()), "broken" => self.broken_json(),
            "to_decide" => self.open() as i64, "moments" => J::List(self.moments()), "variation" => self.variation(), "runs" => self.runs.iter().map(|r| r.0.id).collect::<Vec<_>>(),
        }
    }
    fn json(&self) -> J {
        let groups = self.groups();
        let mut problems: Vec<J> = self.broken_json().into_iter().collect();
        // By the run and the group
        let old: Vec<HashMap<&str, Answers>> = self
            .runs
            .iter()
            .zip(&self.run_difference)
            .map(|((_, lines), run_difference)| {
                let mut found: HashMap<&str, Answers> = HashMap::new();
                for line in lines.iter() {
                    let own = run_difference.problems(line);
                    let all = found.entry(&line.group).or_insert([NONE; CHECKS]);
                    (0..CHECKS).for_each(|c| all[c] = worst([all[c], own[c]].into_iter()));
                }
                found
            })
            .collect();
        let answers: Vec<Answers> =
            self.run_difference.first().map(|n| self.lines().iter().map(|l| n.problems(l)).collect()).unwrap_or_default();
        for (group, lines) in &groups {
            for check in 0..CHECKS {
                let now = worst(lines.iter().map(|n| answers[*n][check]));
                let history: Vec<Option<Verdict>> = old.iter().map(|r| r.get(group).map(|a| a[check])).collect();
                let kind = kind(&history);
                // That the client was busy is said once, and not for each check that it makes not valid
                if kind.is_empty()
                    || (kind == "unstable" && now == PROVED)
                    || (now == NOT_VALID && ![CLIENT, ENV, BACKGROUND, NOISE].contains(&check))
                {
                    continue;
                }
                let own: Vec<usize> = lines.iter().copied().filter(|n| answers[*n][check] == now && now != PROVED).collect();
                let all = self.lines();
                let first = own.iter().copied().max_by(|a, b| all[*a].excess[check].total_cmp(&all[*b].excess[check]).then(b.cmp(a)));
                let decision = own.iter().find_map(|n| self.decision(&all[*n], check));
                let is_open = now == DISPROVED && own.iter().any(|n| self.decision(&all[*n], check).is_none());
                // The oldest run of the same answers without a break
                let is_same = |a: Verdict| (a == PROVED) == (now == PROVED);
                let says = |h: &Option<Verdict>| h.filter(|a| ![NOT_MEASURED, NONE].contains(a));
                let streak = history.iter().take_while(|h| says(h).is_none_or(is_same)).count();
                let same = history[..streak].iter().rposition(|h| says(h).is_some()).map_or(0, |n| n + 1);
                let text = |a: &Option<Verdict>| a.map_or("-".to_owned(), |a| a.letter().to_string());
                problems.push(obj! {
                    "group" => *group, "check" => check as i64, "reason" => problems::reason(check, None), "answer" => now.letter().to_string(), "kind" => kind,
                    "tag" => first.map(|n| all[n].tag.clone()), "text" => first.map(|n| all[n].texts[check].clone()),
                    "tags" => own.iter().map(|n| all[*n].tag.clone()).collect::<Vec<_>>(),
                    "run_difference" => first.filter(|_| (VOLUME..=CONNECTIONS).contains(&check)).and_then(|n| self.run_difference[0].lines.get(&key(&all[n])).copied()),
                    "history" => history.iter().map(text).collect::<String>(),
                    "since" => self.runs.get(same.saturating_sub(1)).map(|r| obj! {"job" => r.0.id, "ver" => r.0.product_ver.clone()}),
                    "open" => is_open, "problem" => decision.map(problems::Decision::json),
                });
            }
        }
        // The new ones first, and the ones that nobody has decided about before the other ones
        let rank = |p: &J| {
            let place = ["broken", "new", "first", "typical", "not_valid", "unstable", "fixed"]
                .iter()
                .position(|k| p.get("kind").as_str() == Some(k));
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
            "causes" => J::List(self.causes()), "moments" => J::List(self.moments()), "variation" => self.variation(), "run_difference" => self.run_difference.first().map(RunDifference::json),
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
        // A new run of the same version tells how big the difference was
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

/// The verdicts of some jobs: `{"7": {...}}`. A job that has not ended or that has no results has none. With the difference
/// between runs of each line for a comparison, and the job is read with its older ones then, also if it has no problem
pub async fn verdicts<R: DBRunner>(app: &App, q: Q<'_, R>, ids: &[i64], with_difference: bool) -> Res<J> {
    let suites = of_jobs(app, q, 0, ids.iter().map(|id| int4(*id))).await?;
    let mut ret = crate::py::Dict::default();
    for id in ids {
        let Some(suite) = suites.iter().find(|s| s.runs.iter().any(|r| i64::from(r.id) == *id && r.tests_total > 0)) else { continue };
        let job = load(q, i32::try_from(*id).map_err(|_| Error::Http404)?).await?;
        let runs = runs_of(app, q, Some(suite), job, with_difference).await?;
        let report = Report::new(q, &runs).await?;
        let J::Dict(mut found) = report.json() else { continue };
        if with_difference {
            let list = report.run_difference.first().filter(|n| n.is_exact).into_iter().flat_map(|n| &n.lines);
            found.set("lines_run_difference", J::List(list.map(|(k, v)| J::List(vec![k.0.into(), k.1.into(), (*v).into()])).collect()));
        }
        found.set("suite", suite.id());
        ret.set(&id.to_string(), J::Dict(found));
    }
    Ok(J::Dict(ret))
}

/// The table of the tests of a job: `Report::rows`. A job that runs or that has no suite has it too, only without the runs before
pub async fn summary<R: DBRunner>(app: &App, q: Q<'_, R>, id: i64) -> Res<J> {
    let suites = of_jobs(app, q, 0, [int4(id)]).await?;
    let suite = suites.iter().find(|s| s.runs.iter().any(|r| i64::from(r.id) == id && r.tests_total > 0));
    let job = load(q, i32::try_from(id).map_err(|_| Error::Http404)?).await?;
    let runs = runs_of(app, q, suite, job, false).await?;
    Ok(Report::with(q, &runs, &BAD).await?.table())
}

/// Every letter of Markdown in a text of a suite or of a person stays as it is
fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || "[]`*".contains(c) { ' ' } else { c }).collect::<String>().trim().to_owned()
}

/// The title and the description of a new problem about these results, from the verdicts of their newest job. None if the job has no such
/// results
pub async fn describe<R: DBRunner>(app: &App, q: Q<'_, R>, tests: &[ProblemTest]) -> Res<Option<(String, String)>> {
    let Some(id) = tests.iter().map(|t| t.job).max() else { return Ok(None) };
    let Some(job) = q.get::<job::Entity>(id.into()).await? else { return Ok(None) };
    let suites = of_jobs(app, q, 0, [id]).await?;
    let suite = suites.iter().find(|s| s.runs.iter().any(|r| r.id == id));
    let runs = runs_of(app, q, suite, job, false).await?;
    let report = Report::new(q, &runs).await?;
    let (job, lines) = (&runs.list[0].0, report.lines());
    let about = |l: &Line| tests.iter().filter(|t| (t.job, &t.group, &t.tag) == (id, &l.group, &l.tag)).collect::<Vec<_>>();
    let own: Vec<usize> = (0..lines.len()).filter(|n| !about(&lines[*n]).is_empty()).collect();
    let Some(first) = own.first().map(|n| &lines[*n]) else { return Ok(None) };

    // What is wrong with them: only what the request is about
    let covers = |f: &J| {
        let (reason, check) = (f.get("reason").as_str().unwrap_or_default(), f.get("check").to_text());
        tests.iter().any(|t| t.reason.as_deref().is_none_or(|r| r == reason || r == check))
    };
    let verdict = |f: &J| f.get("answer").as_str().and_then(|a| Verdict::of(a.chars().next()?)).unwrap_or(NONE);
    let mut facts: Vec<J> = report.facts(&own);
    facts.retain(|f| covers(f) && BAD.contains(&verdict(f)));
    facts.sort_by_key(|f| verdict(f));
    let text = |f: &J, key: &str| plain(f.get(key).as_str().unwrap_or_default());
    let check = |f: &J| f.get("check").as_int().and_then(|n| Check::ALL.get(usize::try_from(n).ok()?)).map_or("", |c| c.word().title);
    // The load client has its name in its expectations already
    let named = |f: &J| {
        let what = text(f, "what");
        if what.to_lowercase().starts_with(&check(f).to_lowercase()) { what } else { format!("{}: {what}", check(f)) }
    };
    let more = if facts.len() > 1 { format!(", and {} more", facts.len() - 1) } else { String::new() };
    let title = match facts.first() {
        Some(f) => format!("{}: {}{more}", first.title, named(f)),
        None => first.title.clone(),
    };

    let mut parts: Vec<String> = vec![];
    for f in &facts {
        let because = Some(text(f, "because")).filter(|b| !b.is_empty()).map(|b| format!("\n**Why:** {b}")).unwrap_or_default();
        parts.push(format!(
            "**Verdict:** {}\n**Expected:** {}\n**Measured:** {}{because}",
            verdict(f).word().title,
            named(f),
            text(f, "real")
        ));
    }
    let mut job_lines = vec![format!("**Job:** [#{id}](/{}/job/{id}) {}", job.project_id, plain(&job.title))];
    let with =
        |name: &str, version: &str| [name, version].iter().filter(|t| !t.is_empty()).map(|t| plain(t)).collect::<Vec<_>>().join(", ");
    for (name, value) in [
        ("Target", with(job.product_name.as_deref().unwrap_or_default(), job.product_ver.as_deref().unwrap_or_default())),
        ("Suite", with(&job.suite_name, &job.suite_ver)),
        ("Environment", suite.map(|s| with(&s.host, &s.about)).unwrap_or_default()),
        ("Infra profile", suite.map(|s| plain(&s.profile_name())).unwrap_or_default()),
        ("Deployment", suite.map(|s| plain(&s.deployment)).unwrap_or_default()),
    ] {
        if !value.is_empty() {
            job_lines.push(format!("**{name}:** {value}"));
        }
    }
    parts.push(job_lines.join("\n"));
    let mut names: Vec<String> = own.iter().take(NAMED).map(|n| format!("- {}", plain(&lines[*n].tag))).collect();
    if own.len() > NAMED {
        names.push(format!("- and {} more", own.len() - NAMED));
    }
    parts.push("**Charts:**".to_owned());
    parts.push(names.join("\n"));
    Ok(Some((py::cut(&title, 512).to_owned(), parts.join("\n\n"))))
}

/// Has the new run of a line all places of the old one? The size of the whole product counts if the X axis is not about the data
fn is_same_volume(new: (&job::Model, &Line), old: (&job::Model, &Line)) -> bool {
    let is_near = |a: f64, b: f64| (a - b).abs() <= SAME_VOLUME * a.abs().max(b.abs());
    let has_place = |(name, number): &(String, Option<f64>)| {
        new.1.places.iter().any(|(n, x)| n == name || x.zip(*number).is_some_and(|(a, b)| is_near(a, b)))
    };
    if !old.1.places.iter().all(has_place) {
        return false;
    }
    if old.1.axis == Some(VOLUME) {
        return true;
    }
    // The numbers of the things in the database. Its size in bytes depends on how long ago it was cleaned
    let counts = |job: &job::Model| -> HashMap<String, f64> {
        let volume = job.volume.as_ref().and_then(contract::stored::<contract::Volume>);
        let all = volume.map(|v| v.values).unwrap_or_default().into_iter().filter(|v| v.unit.is_empty());
        all.map(|v| (v.name.clone(), py::number(J::from(&json_of(&v)).get("value")))).collect()
    };
    let (new, old) = (counts(new.0), counts(old.0));
    old.iter().all(|(name, value)| new.get(name).is_none_or(|n| is_near(*n, *value)))
}

/// Does nothing fail of what the request is about, and does something pass: an expectation that is not there any more proves nothing
fn has_passed(line: &Line, reason: Option<&str>) -> bool {
    let covers = |f: &&Fact| reason.is_none_or(|r| r == f.reason() || r == problems::reason(f.check, None));
    let own = || line.facts.iter().filter(covers);
    line.broken.is_none() && own().any(|f| f.answer == PROVED) && !own().any(|f| BAD.contains(&f.answer))
}

/// A job has ended: closes the requests to run tests again that it answers. It is newer, it has the same product, suite and
/// computer, and the same tests with the same amount of data have passed. The versions do not matter: a new one can have the fix
pub async fn answer_reruns<R: DBRunner>(app: &App, q: Q<'_, R>, id: i32) -> Res<Vec<i32>> {
    let job = load(q, id).await?;
    let waiting = problems::reruns(q, job.project_id, id).await?;
    if waiting.is_empty() || job.deleted || jobs::ALIVE.contains(&jobs::status(&job).name.as_str()) {
        return Ok(vec![]);
    }
    let ids: BTreeSet<i32> = waiting.iter().flat_map(|r| &r.tests).map(|t| t.job).chain([id]).collect();
    let suites = of_jobs(app, q, 0, ids).await?;
    let suite = |id: i32| suites.iter().find(|s| s.runs.iter().any(|r| r.id == id));
    // Nobody knows if two unknown computers are the same
    let Some(own) = suite(id).filter(|s| !s.host.is_empty()) else { return Ok(vec![]) };
    let new = lines(app, q, &job).await?;
    let mut closed = vec![];
    for rerun in waiting {
        let mut is_answered = true;
        for t in &rerun.tests {
            let same = suite(t.job).is_some_and(|s| (s.project, &s.name, &s.host) == (own.project, &own.name, &own.host));
            let line = new.iter().find(|l| (&l.group, &l.tag) == (&t.group, &t.tag)).filter(|l| same && has_passed(l, t.reason.as_deref()));
            let Some(line) = line else {
                is_answered = false;
                break;
            };
            let old_job = load(q, t.job).await?;
            let old = lines(app, q, &old_job).await?;
            let old = old.iter().find(|l| (&l.group, &l.tag) == (&t.group, &t.tag));
            let is_newer = job.begin > old_job.begin && job.product_name == old_job.product_name;
            if !is_newer || !old.is_some_and(|old| is_same_volume((&job, line), (&old_job, old))) {
                is_answered = false;
                break;
            }
        }
        if is_answered {
            let text = format!("**Closed by PerfTracker:** the tests have passed in the job [#{id}](/{}/job/{id})", job.project_id);
            problems::close_rerun(q, rerun.id, &text).await?;
            closed.push(rerun.id);
        }
    }
    Ok(closed)
}

/// For the home page: (charts with a problem that nobody has decided about, all charts) of each job
pub async fn undecided<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, jobs: &[job::Model]) -> Res<Vec<(usize, usize)>> {
    let suites = of_jobs(app, q, project, jobs.iter().map(|j| j.id)).await?;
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

/// A suite in all its environments, the one with the newest job first
fn by_name(found: Vec<Suite>) -> Vec<Vec<Suite>> {
    let mut ret: Vec<Vec<Suite>> = vec![];
    let mut places: HashMap<(i32, String), usize> = HashMap::new();
    for suite in found {
        let place = *places.entry((suite.project, suite.name.clone())).or_insert_with(|| {
            ret.push(vec![]);
            ret.len() - 1
        });
        ret[place].push(suite);
    }
    ret
}

/// What the environments of a suite have, each one once
fn names(same: &[Suite], of: fn(&Suite) -> String) -> Vec<J> {
    let mut seen = HashSet::new();
    same.iter().map(of).filter(|n| !n.is_empty() && seen.insert(n.clone())).map(J::from).collect()
}

/// A row is a suite. Its verdicts, its profile and its host are the ones of the environment with the newest job
pub async fn list_json<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, page: usize, search: &str) -> Res<J> {
    let words = search.to_lowercase();
    let text = |s: &Suite| format!("{} {} {} {}", s.name, s.profile.get("name").as_str().unwrap_or_default(), s.deployment, s.host);
    let (found, total) = if words.trim().is_empty() {
        let (names, total) = page_of(q, project, page).await?;
        (by_name(all(app, q, project, Some(&names)).await?), total)
    } else {
        let mut found = by_name(all(app, q, project, None).await?);
        // All words are about the same environment
        found.retain(|all| all.iter().map(|s| text(s).to_lowercase()).any(|t| words.split_whitespace().all(|w| t.contains(w))));
        let total = found.len();
        (found.into_iter().skip(page.saturating_sub(1).saturating_mul(PER_PAGE)).take(PER_PAGE).collect(), total)
    };
    let projects = projects::all_json(q).await?;
    let mut ret = vec![];
    for same in &found {
        let suite = &same[0];
        let mut row = suite.json(&projects);
        if let J::Dict(row) = &mut row {
            row.set("profiles", names(same, Suite::profile_name));
            row.set("deployments", names(same, |s| s.deployment.clone()));
            row.set("hosts", names(same, |s| s.host.clone()));
            row.set("environments", same.len() as i64);
            row.set("jobs", same.iter().map(|s| s.runs.len() as i64).sum::<i64>());
            let info = info_of(q, same.iter().flat_map(|s| s.runs.iter().map(|r| r.id)).collect()).await?;
            row.set("description", info.as_ref().map(|j| described(j).description).unwrap_or_default());
            if let Some(last) = suite.runs.first() {
                let job = load(q, last.id).await?;
                row.set("suite_ver", &job.suite_ver);
                row.set("lib_ver", &job.lib_ver);
            }
            if let Some(id) = suite.main().first() {
                let runs = runs_of(app, q, Some(suite), load(q, *id).await?, true).await?;
                row.set("report", Report::new(q, &runs).await?.json());
                row.set("job", job_json(&runs.list[0].0));
            }
        }
        ret.push(row);
    }
    Ok(obj! {"suites" => J::List(ret), "total" => total as i64, "per_page" => PER_PAGE as i64})
}

/// The newest job that says what its suite is. The jobs of a library before 0.28.0 do not
async fn info_of<R: DBRunner>(q: Q<'_, R>, ids: Vec<i32>) -> Res<Option<job::Model>> {
    let cond = all_of().add(is_any(job::Column::Id, ids)).add(job::Column::SuiteInfo.is_not_null());
    q.first::<job::Entity>(cond, job::Column::Id, Order::Desc).await
}

fn described(job: &job::Model) -> SuiteInfo {
    job.suite_info.clone().and_then(|j| serde_json::from_value(j).ok()).unwrap_or_default()
}

/// What the suite is, and all that it can run with: {description, source_url, options, profiles, deployments, ...}. The jobs of
/// an older library do not tell it, then the profiles and the deployments are the ones that its jobs had
fn about_json(same: &[&Suite], last: &[job::Model], info: Option<&job::Model>, code_job: Option<i32>) -> J {
    let known = info.map(described).unwrap_or_default();
    let mut profiles: Vec<(String, J)> = known.profiles.iter().map(|p| (p.name.clone(), J::from(&json_of(p)))).collect();
    let mut deployments: Vec<(String, J)> = known.deployments.iter().map(|d| (d.name.clone(), J::from(&json_of(d)))).collect();
    for job in last {
        for (value, list) in [(&job.env_profile, &mut profiles), (&job.deployment, &mut deployments)] {
            let Some(value) = value else { continue };
            let name = value.get("name").and_then(JsonValue::as_str).unwrap_or_default();
            if !name.is_empty() && !list.iter().any(|(n, _)| n == name) {
                let mut row = J::from(value);
                if let J::Dict(row) = &mut row {
                    row.set("told", false);
                }
                list.push((name.to_owned(), row));
            }
        }
    }
    let newest = last.first();
    obj! {
        "description" => known.description, "source_url" => known.source_url, "described_by" => info.map(|j| j.id),
        "suite_ver" => newest.map(|j| j.suite_ver.clone()), "lib_ver" => newest.map(|j| j.lib_ver.clone()), "code_job" => code_job,
        "options" => J::from(&json_of(&known.options)), "profiles" => with_jobs(same, profiles, Suite::profile_name),
        "deployments" => with_jobs(same, deployments, |s| s.deployment.clone()),
    }
}

/// Adds to each profile, or to each deployment, the number of its jobs and the newest one
fn with_jobs(same: &[&Suite], mut list: Vec<(String, J)>, of: fn(&Suite) -> String) -> J {
    for name in same.iter().map(|s| of(s)) {
        if !name.is_empty() && !list.iter().any(|(n, _)| *n == name) {
            let row = obj! {"name" => &name, "told" => false};
            list.push((name, row));
        }
    }
    let row = |(name, mut row): (String, J)| {
        let runs = || same.iter().filter(|s| of(s) == name).flat_map(|s| s.runs.iter());
        if let J::Dict(row) = &mut row {
            row.set("jobs", runs().count() as i64);
            row.set("last_job", runs().max_by_key(|r| (r.end, r.id)).map(|r| r.id));
        }
        row
    };
    J::List(list.into_iter().map(row).collect())
}

/// The newest of these jobs that has the source code of the suite
async fn code_of<R: DBRunner>(q: Q<'_, R>, jobs: &[job::Model]) -> Res<Option<i32>> {
    let uuids: Vec<_> = jobs.iter().map(|j| j.uuid).collect();
    let cond = all_of().add(artifact::Column::Kind.eq(crate::artifact::SOURCE)).add(artifact::Column::Deleted.eq(false));
    let found: HashSet<_> = crate::artifact::linked(q, &uuids, cond).await?.into_iter().map(|f| f.0).collect();
    Ok(jobs.iter().find(|j| found.contains(&j.uuid)).map(|j| j.id))
}

fn json_of<T: serde::Serialize>(value: &T) -> JsonValue {
    serde_json::to_value(value).unwrap_or_default()
}

/// The tests of a job in their order, the same ones once
async fn known_tests<R: DBRunner>(q: Q<'_, R>, id: i32) -> Res<Vec<Known>> {
    use test::Column as C;
    let mut found: Vec<(i32, String, String, String, String)> = q
        .columns::<test::Entity, _>(all_of().add(C::JobId.eq(id)), |s| s.columns([C::SeqNum, C::Group, C::Tag, C::Description, C::Cmdline]))
        .await?;
    found.sort_by_key(|t| t.0);
    let mut seen = HashSet::new();
    Ok(found.into_iter().map(|t| (t.1, t.2, t.3, t.4)).filter(|t| seen.insert(t.clone())).collect())
}

/// The tests of these jobs with their errors, for each job
async fn errors_of<R: DBRunner>(q: Q<'_, R>, jobs: Vec<job::Model>) -> Res<Vec<(job::Model, Errors)>> {
    use test::Column as C;
    let ids = jobs.iter().map(|j| j.id);
    let rows: Vec<(i32, String, String, i64)> = q
        .columns::<test::Entity, _>(all_of().add(C::JobId.is_in(ids)), |s| {
            // A sum of integers is a bigint in both databases
            s.columns([C::JobId, C::Group, C::Tag])
                .column_as(C::Errors.sum(), "all_errors")
                .group_by(C::JobId)
                .group_by(C::Group)
                .group_by(C::Tag)
        })
        .await?;
    let mut found: HashMap<i32, Errors> = HashMap::new();
    for (id, group, tag, errors) in rows {
        found.entry(id).or_default().insert((group, tag), errors);
    }
    Ok(jobs.into_iter().map(|j| (found.remove(&j.id).unwrap_or_default(), j)).map(|(e, j)| (j, e)).collect())
}

/// The suite of a job, and the same suite with other profiles and on other hosts
async fn find<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, id: i64) -> Res<(Suite, Vec<Suite>)> {
    let mut found = of_jobs(app, q, project, [int4(id)]).await?;
    let n = found.iter().position(|s| s.runs.iter().any(|r| i64::from(r.id) == id)).ok_or(Error::Http404)?;
    let suite = found.remove(n);
    found.retain(|s| s.project == suite.project && s.name == suite.name);
    Ok((suite, found))
}

pub async fn name<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, id: i64) -> Res<(i32, String)> {
    let (suite, _) = find(app, q, project, id).await?;
    Ok((suite.id(), suite.name))
}

/// A job in the trends of its suite: how far it is, and the answers of each of its tests
fn trend_json(job: &job::Model, lines: &[Line], run_difference: &RunDifference<'_>, is_running: bool) -> J {
    let answers = Report::operations(lines).into_iter().map(|(_, own)| {
        let own: Vec<Answers> = own.iter().map(|n| run_difference.judge(&lines[*n])).collect();
        J::from(letters(&std::array::from_fn(|c| worst(own.iter().map(|a| a[c])))))
    });
    let answers = J::List(answers.collect());
    let mut row = job_json(job);
    if let J::Dict(row) = &mut row {
        row.set("running", is_running);
        row.set("answers", answers);
    }
    row
}

/// Everything about one suite
pub async fn json<R: DBRunner>(app: &App, q: Q<'_, R>, project: i64, id: i64) -> Res<J> {
    let (suite, others) = find(app, q, project, id).await?;
    let J::Dict(mut ret) = suite.json(&projects::all_json(q).await?) else { return Err(Error::Http404) };
    let other = |s: &Suite| {
        obj! {
            "id" => s.id(), "profile" => s.profile.clone(), "deployment" => &s.deployment, "host" => &s.host, "about" => &s.about, "runs" => s.runs.len() as i64,
            "job" => s.main().first().copied(),
        }
    };
    ret.set("others", J::List(others.iter().map(other).collect()));
    let same: Vec<&Suite> = std::iter::once(&suite).chain(&others).collect();
    let mut ids: Vec<(Option<Time>, i32)> = same.iter().flat_map(|s| s.runs.iter().map(|r| (r.end, r.id))).collect();
    ids.sort_by(|a, b| b.cmp(a));
    let mut looked = vec![];
    for (_, id) in ids.iter().take(LOOKED) {
        looked.push(load(q, *id).await?);
    }
    let info = info_of(q, ids.iter().map(|i| i.1).collect()).await?;
    let code = code_of(q, &looked).await?;
    ret.set("suite", about_json(&same, &looked, info.as_ref(), code));
    ret.set("jobs", ids.len() as i64);
    let last = |job: &job::Model| {
        let mut row = job_json(job);
        if let J::Dict(row) = &mut row {
            row.set("profile", job.env_profile.as_ref().and_then(|p| p.get("name")).map(J::from));
            row.set("deployment", crate::profiles::deployment_name(job.deployment.as_ref()));
            row.set("lib_ver", &job.lib_ver);
            row.set("suite_ver", &job.suite_ver);
        }
        row
    };
    ret.set("last_jobs", J::List(looked.iter().take(LAST).map(last).collect()));
    let alive = running(app, q, &suite).await?;
    ret.set("running", J::List(alive.iter().map(|(_, job)| last(job)).collect()));
    ret.set("tests", J::List(vec![]));
    let main = suite.main();
    let mut list = vec![];
    for run in suite.runs.iter().take(RUNS) {
        let J::Dict(mut row) = job_json(&load(q, run.id).await?) else { continue };
        row.set("main", main.contains(&run.id));
        list.push(J::Dict(row));
    }
    let mut now = vec![];
    // A job that waits for its hosts has no tests yet
    for (_, job) in alive.into_iter().filter(|(is_same, job)| *is_same && jobs::BEGUN.contains(&job.status.as_str())) {
        let own = lines(app, q, &job).await?;
        now.push((job, own));
    }
    // The newest first. Nobody knows yet how big the difference between runs is while it goes on, so it is compared with the ones before
    let trend_now =
        |old: &[&Run1]| -> Vec<J> { now.iter().map(|(job, own)| trend_json(job, own, &RunDifference::of(job, own, old), true)).collect() };
    let Some(id) = main.first() else {
        ret.set("history", J::List(list));
        ret.set("trend", J::List(trend_now(&[])));
        return Ok(J::Dict(ret));
    };
    let runs = runs_of(app, q, Some(&suite), load(q, *id).await?, true).await?;
    let report = Report::new(q, &runs).await?;
    let mut trend = trend_now(&runs.list.iter().collect::<Vec<_>>());
    trend.extend(
        runs.list
            .iter()
            .zip(&report.run_difference)
            .take(LAST)
            .map(|((job, own), run_difference)| trend_json(job, own, run_difference, false)),
    );
    ret.set("trend", J::List(trend));
    for ((job, own), run_difference) in runs.list.iter().zip(&report.run_difference) {
        let answers: Vec<Answers> = own.iter().map(|l| run_difference.judge(l)).collect();
        if let Some(J::Dict(row)) = list.iter_mut().find(|r| r.get("id").as_int() == Some(job.id.into())) {
            row.set("strip", Report::job_strip(own, &answers));
            row.set("run_difference", run_difference.json());
        }
    }
    let indexes: Vec<_> = runs.list.iter().map(|r| index(&r.1)).collect();
    let rows = report.lines().iter().zip(&report.answers).map(|(line, answers)| {
        let text = letters;
        let old = |n: usize| indexes[n].get(&key(line)).copied();
        let history = (0..indexes.len()).map(|n| J::from(old(n).map(|l| text(&report.run_difference[n].judge(l))))).collect();
        let values = (0..indexes.len()).map(|n| J::from(old(n).and_then(|l| l.points.last()).map(|p| p.1))).collect();
        obj! {
            "group" => &line.group, "tag" => &line.tag, "metrics" => &line.metrics, "less_better" => line.less_better,
            "axis" => line.axis.map(|a| a as i64), "unit" => &line.unit, "answers" => text(answers), "expects" => line.expects,
            "expected" => &line.expected, "from" => line.points.first().map(|p| p.0.clone()), "to" => line.points.last().map(|p| p.0.clone()),
            "points" => line.points.len() as i64, "texts" => line.texts.to_vec(), "load" => J::List(line.load.iter().map(without_points).collect()),
            "history" => J::List(history), "values" => J::List(values), "variation" => line.variation, "run_difference" => report.run_difference[0].lines.get(&key(line)).copied(),
            "problem" => report.line_decision(line, answers).map(problems::Decision::json),
            "ratio" => (indexes.len() > 1).then(|| old(1)).flatten().and_then(|old| ratio(line, old)),
        }
    });
    ret.set("lines", J::List(rows.collect()));
    ret.set("history", J::List(list));
    ret.set("job", job_json(&runs.list[0].0));
    ret.set("report", report.json());
    let known = known_tests(q, *id).await?;
    let errors = errors_of(q, looked).await?;
    ret.set("tests", report.tests(&known, &errors));
    Ok(J::Dict(ret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let of = |text: &str| kind(&text.chars().map(Verdict::of).collect::<Vec<_>>());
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
        assert_eq!(of("dpdpdppp"), "unstable");
        assert_eq!(of("up"), "unstable");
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
        assert_eq!(worst("pdneu".chars().filter_map(Verdict::of)), DISPROVED);
        assert_eq!(worst("peum".chars().filter_map(Verdict::of)), UNSURE);
        assert_eq!(worst("epm".chars().filter_map(Verdict::of)), PROVED);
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
            ["Create a task, rate", "Create a task, latency", "Create, fast", "Create, rate, 5% of all", "Rate"].map(operation),
            ["Create a task", "Create a task", "Create, fast", "Create, 5% of all", "Rate"]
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
