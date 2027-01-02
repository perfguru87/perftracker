//! The results of some jobs side by side, in a compact form for the charts and the tables.
//!
//! Family  : the tests that differ only by the number of workers, threads, etc: 'Submit events, 1 worker' and
//!           'Submit events, 8 workers'
//! Flavour : one of them, a line of a chart. It has the same tag in all jobs
//! X axis  : the categories of the tests
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use sea_orm::{ColumnTrait, Condition, FromQueryResult, Order, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::contract::Expected;
use crate::db::{Q, all_of, in_select, int4, is_any};
use crate::entity::{env_node, job, test};
use crate::error::Res;
use crate::expectations::{self, Counts};
use crate::growth;
use crate::job::{self as jobs, Planned};
use crate::limits::heavy;
use crate::py::{self, Dict, J, Time, time_json};
use crate::rules::Rules;
use crate::server_log::LogErrors;
use crate::{grafana, obj};

const HISTORY_JOBS: u64 = 16;

// 'in DB' is a part of the name: '400 tenants in DB' is how much data the tested system had
static FLAVOUR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(\d+)[ -]?(?:(worker|thread|client|user|connection|process|stream|tenant)s?|(processe)s)\b(?: in DB\b)?")
        .expect("regex")
});
/// The size of the data in a tag: '100000 events in DB'
static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(\d+) ([a-z][a-z ]*? in DB)\b").expect("regex"));
static NUMERIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^\s*(-?\d+(?:\.\d+)?)\s*(.*?)\s*$").expect("regex"));

#[derive(Debug, PartialEq)]
struct Tag {
    title: String,
    name: String,
    number: i64,
    unit: String,
}

/// 'Deliver events, 8 workers, rate' -> 'Deliver events, rate', '8 workers', 8, 'worker'
/// 'Search, 1000 events in DB' -> 'Search', '1000 events in DB', 1000, 'events in DB'
fn split_tag(tag: &str) -> Tag {
    static EMPTY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\s*\)|\[\s*\]").expect("regex"));
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*([,;:])(\s*[,;:])+").expect("regex"));
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("regex"));
    let flavour = FLAVOUR.captures(tag);
    let is_size = flavour.is_none();
    let Some(found) = flavour.or_else(|| SIZE.captures(tag)) else {
        return Tag { title: tag.into(), name: String::new(), number: 0, unit: String::new() };
    };
    let all = found.get(0).map_or(0..0, |m| m.range());
    let title = format!("{}{}", &tag[..all.start], &tag[all.end..]);
    let title = EMPTY.replace_all(&title, "");
    let title = MARKS.replace_all(&title, "$1"); // what was around the flavour
    let title = SPACES.replace_all(&title, " ");
    let unit = found.get(2).or_else(|| found.get(3)).map_or("", |m| m.as_str());
    Tag {
        title: title.trim_matches([' ', ',', ';', ':', '-']).into(),
        name: tag[all].into(),
        number: py::parse_int(&found[1]).unwrap_or(0),
        unit: if is_size { unit.into() } else { unit.to_lowercase() },
    }
}

struct XAxis {
    categories: Vec<String>,
    numbers: Option<Vec<f64>>,
    unit: String,
}

/// The sorted categories, their numbers and the unit. '2000 events' -> 2000, 'events'
fn x_axis(all: Vec<String>) -> XAxis {
    let mut seen = std::collections::HashSet::new();
    let categories: Vec<String> = all.into_iter().filter(|c| seen.insert(c.clone())).collect();
    let parsed: Option<Vec<(f64, String)>> =
        categories.iter().map(|c| NUMERIC.captures(c).and_then(|p| Some((py::parse_float(&p[1])?, p[2].to_owned())))).collect();
    if let Some(parsed) = parsed.filter(|p| !p.is_empty()) {
        // '1 event' and '2 events' have the same unit
        let same_unit = parsed.iter().all(|p| p.1.trim_end_matches('s') == parsed[0].1.trim_end_matches('s'));
        let mut order: Vec<usize> = (0..parsed.len()).collect();
        order.sort_by(|a, b| parsed[*a].0.total_cmp(&parsed[*b].0));
        if same_unit && order.windows(2).all(|w| parsed[w[0]].0 != parsed[w[1]].0) {
            let longest = parsed.iter().map(|p| p.1.as_str()).reduce(|a, b| if py::len(b) > py::len(a) { b } else { a }).unwrap_or("");
            return XAxis {
                categories: order.iter().map(|n| categories[*n].clone()).collect(),
                numbers: Some(order.iter().map(|n| parsed[*n].0).collect()),
                unit: longest.trim_matches([' ', '-', ',']).into(),
            };
        }
    }
    XAxis { categories, numbers: None, unit: String::new() }
}

#[derive(FromQueryResult)]
struct Row {
    id: i32,
    job_id: i32,
    seq_num: i32,
    tag: String,
    group: String,
    category: String,
    metrics: String,
    less_better: bool,
    expected: String,
    threshold: Option<f64>,
    strict: bool,
    tolerance: Option<f64>,
    score_limit: Option<f64>,
    style: Option<sea_orm::JsonValue>,
    speedup: Option<sea_orm::JsonValue>,
    expectations: Option<sea_orm::JsonValue>,
    rules: Option<sea_orm::JsonValue>,
    background_load: Option<sea_orm::JsonValue>,
    loops: Option<i32>,
    avg_score: Option<f64>,
    avg_dev: Option<f64>,
    errors: i32,
    status: String,
    links: String,
    begin: Option<Time>,
    end: Option<Time>,
}

async fn rows<R: DBRunner>(q: Q<'_, R>, cond: Condition) -> Res<Vec<Row>> {
    use test::Column as T;
    q.models::<test::Entity, _>(cond, |s| {
        s.columns([
            T::Id,
            T::JobId,
            T::SeqNum,
            T::Tag,
            T::Group,
            T::Category,
            T::Metrics,
            T::LessBetter,
            T::Expected,
            T::Threshold,
            T::Strict,
            T::Tolerance,
            T::ScoreLimit,
            T::Style,
            T::Speedup,
            T::Expectations,
            T::Rules,
            T::BackgroundLoad,
            T::Loops,
            T::AvgScore,
            T::AvgDev,
            T::Errors,
            T::Status,
            T::Links,
            T::Begin,
            T::End,
        ])
        .into_model()
    })
    .await
}

/// The result of one test in one job
#[derive(Debug, Clone)]
pub struct Cell {
    pub id: i32,
    /// None if it is not known: JSON and Excel have no infinite numbers
    pub score: Option<f64>,
    /// In %
    pub deviation: Option<f64>,
    pub errors: i32,
    pub failed: bool,
    log_errors: Option<i64>,
    /// What the expectations of the suite about the load of this test say, see `expectations`
    pub verdicts: Counts,
    /// The guards that the test has failed. With one, the result says nothing about the product
    pub not_valid: Vec<String>,
    /// As the suite has sent them
    pub expectations: Option<sea_orm::JsonValue>,
    /// If the environment was quiet before the test, see `rules::parse_background_load`
    pub background_load: Option<sea_orm::JsonValue>,
    /// The number of the requests, 0 if it is not known
    pub loops: i32,
    /// How long the test ran, in seconds. None if it is not known
    pub seconds: Option<f64>,
    /// It is one of the results after the run broke, see `mark_broken`
    pub broken: bool,
}

impl Cell {
    pub fn is_bad(&self) -> bool {
        self.failed || self.errors > 0
    }
    fn new(t: &Row, log_errors: Option<i64>) -> Self {
        let score = t.avg_score.filter(|s| s.is_finite() && (t.status == "SUCCESS" || *s != 0.0));
        let deviation = match (score, t.avg_dev) {
            (Some(score), Some(dev)) if score != 0.0 && dev != 0.0 => Some(py::round_to(100.0 * (dev / score).abs(), 2)),
            _ => None,
        };
        let deviation = deviation.filter(|d| d.is_finite());
        let (verdicts, not_valid) = (Counts::of(t.expectations.as_ref()), expectations::failed_guards(t.expectations.as_ref()));
        Cell {
            id: t.id,
            score,
            deviation,
            errors: t.errors,
            failed: t.status == "FAILED",
            log_errors,
            verdicts,
            not_valid,
            expectations: t.expectations.clone(),
            background_load: t.background_load.clone(),
            loops: t.loops.unwrap_or(0),
            seconds: t.begin.zip(t.end).map(|(b, e)| (e - b).num_milliseconds() as f64 / 1000.0).filter(|s| *s > 0.0),
            broken: false,
        }
    }
    fn json(&self) -> J {
        J::List(vec![
            self.id.into(),
            self.score.into(),
            self.deviation.map_or(J::Int(0), J::Float),
            self.errors.into(),
            i32::from(self.failed).into(),
            self.log_errors.into(),
            if self.verdicts.is_empty() { J::Null } else { self.verdicts.json() },
            self.not_valid.clone().into(),
        ])
    }
}

fn job_info(app: &App, job: &job::Model, env: &[env_node::Model]) -> J {
    let text = |t: &Option<String>| t.clone().unwrap_or_default();
    obj! {
        "id" => job.id, "title" => &job.title, "project" => job.project_id, "status" => jobs::status_json(job),
        "suite_name" => &job.suite_name, "suite_ver" => &job.suite_ver, "lib_ver" => &job.lib_ver, "product_name" => text(&job.product_name),
        "product_ver" => text(&job.product_ver), "end" => job.end.as_ref().map(time_json), "upload" => time_json(&job.upload),
        "duration" => jobs::duration(job), "tests_total" => job.tests_total, "tests_errors" => job.tests_errors,
        "env" => env.iter().map(|e| host_name(app, e)).collect::<Vec<_>>(),
        "params" => env.iter().filter_map(|e| e.params.as_deref()).filter(|p| !p.is_empty()).map(J::from).collect::<Vec<_>>(),
        "env_profile" => jobs::env_profile(job, env), "cmdline" => text(&job.cmdline),
        "deployment" => crate::profiles::deployment_name(job.deployment.as_ref()),
    }
}

pub fn host_name(app: &App, node: &env_node::Model) -> String {
    shown_name(app, &node.name)
}

pub fn shown_name(app: &App, node: &str) -> String {
    let name = app.display_name(node);
    if name.is_empty() { node.to_owned() } else { name }
}

/// The tests of the job that have been executed, the newest first
pub async fn test_log<R: DBRunner>(app: &App, q: Q<'_, R>, job: &job::Model) -> Res<J> {
    let logs = LogErrors::load(app, q, std::iter::once(job)).await?;
    let cond = all_of().add(test::Column::JobId.eq(job.id)).add(test::Column::End.is_not_null()).add(test::Column::Status.is_not_in([
        "NOTTESTED",
        "INPROGRESS",
        "SKIPPED",
    ]));
    let mut tests = rows(q, cond).await?;
    tests.sort_by_key(|t| std::cmp::Reverse((t.end, t.id)));
    let json = tests.iter().map(|t| {
        let cell = Cell::new(t, logs.count(job, t.begin, t.end));
        obj! {
            "id" => t.id, "tag" => &t.tag, "group" => &t.group, "category" => &t.category, "metrics" => &t.metrics, "score" => cell.score,
            "status" => &t.status, "errors" => t.errors, "log_errors" => cell.log_errors, "begin" => t.begin.as_ref().map(time_json),
            "end" => t.end.as_ref().map(time_json),
        }
    });
    Ok(J::List(json.collect()))
}

pub struct Flavour {
    name: String,
    pub tag: String,
    grafana: Vec<String>,
    /// What the latest test of each job expects
    pub expected: Vec<Expected>,
    /// How to draw the chart, see `contract::Style`: of the latest test that says it
    style: Option<sea_orm::JsonValue>,
    /// The number of workers, threads, etc. of this line
    pub number: i64,
    /// What the latest test of each job expects from the lines with more workers, see `contract::Speedup`
    speedup: Vec<Option<sea_orm::JsonValue>>,
    /// The numbers that the suite expects from this line in each job
    pub rules: Vec<Rules>,
    /// By the category, in the order of the tests, for each job
    tests: Vec<Vec<(String, Cell)>>,
    /// [job][category of the X axis]
    pub cells: Vec<Vec<Option<Cell>>>,
}

pub struct Family {
    pub title: String,
    pub group: String,
    pub metrics: String,
    pub less_better: bool,
    pub unit: String,
    pub flavours: Vec<Flavour>,
    pub x: Vec<String>,
    pub numbers: Option<Vec<f64>>,
    pub x_unit: String,
}

/// So many lines must end with errors: a few of them can be a problem of their operation
const BREAK_LINES: usize = 10;
/// Such a part of the results after the break has errors
const BREAK_PART: f64 = 0.8;
/// So many good results in a row mean that the run was alive
const BREAK_GAP: usize = 5;

/// Where the run broke: from this result to the end most of them have errors. `bad` are the results in the order of the run
fn break_at(bad: &[bool]) -> Option<usize> {
    let (mut found, mut count, mut good) = (None, 0, 0);
    for (n, is_bad) in bad.iter().enumerate().rev() {
        if !is_bad {
            good += 1;
            if good > BREAK_GAP {
                break;
            }
            continue;
        }
        (count, good) = (count + 1, 0);
        if count as f64 >= BREAK_PART * (bad.len() - n) as f64 {
            found = Some(n);
        }
    }
    found
}

/// A server that has died gives errors in all tests after that. This is one problem and not a hundred of them, and these results
/// say nothing about the speed
fn mark_broken(families: &mut [Family], job: usize) {
    let lines = families.iter().flat_map(|f| &f.flavours).enumerate();
    let mut all: Vec<(i32, bool, usize)> =
        lines.flat_map(|(n, f)| f.cells[job].iter().flatten().map(move |c| (c.id, c.is_bad(), n))).collect();
    all.sort_unstable();
    let Some(at) = break_at(&all.iter().map(|c| c.1).collect::<Vec<_>>()) else { return };
    let lines: HashSet<usize> = all[at..].iter().filter(|c| c.1).map(|c| c.2).collect();
    if lines.len() < BREAK_LINES {
        return;
    }
    let first = all[at].0;
    let cells = families.iter_mut().flat_map(|f| &mut f.flavours).flat_map(|f| f.cells[job].iter_mut().flatten());
    cells.filter(|c| c.id >= first && c.is_bad()).for_each(|c| c.broken = true);
}

/// None is a point without a result. The checks of the test itself, such as a client at its limit, do not matter here: the
/// expected range is about the results only, and the page shows these checks separately
pub fn scores(line: &[Option<Cell>]) -> Vec<Option<f64>> {
    line.iter().map(|c| c.as_ref().filter(|c| !c.failed && !c.broken).and_then(|c| c.score)).collect()
}

/// What the expectations of the results of a line say together
fn verdicts(line: &[Option<Cell>]) -> Counts {
    let mut all = Counts::default();
    line.iter().flatten().for_each(|c| all.add(c.verdicts));
    all
}

impl Family {
    /// Where the points of a line must be because of its shape, see `expected`. Null if it is not known
    pub fn shape(&self, n: usize, job: usize) -> J {
        let (flavour, line) = (&self.flavours[n], &self.flavours[n].cells[job]);
        let errors: Vec<bool> = line.iter().map(|c| c.as_ref().is_some_and(|c| c.is_bad() && !c.broken)).collect();
        growth::check(&flavour.expected[job], self.less_better, self.numbers.as_deref(), &scores(line), &errors)
    }
    /// The same with how much slower they may become
    pub fn zone(&self, n: usize, job: usize) -> J {
        let (flavour, scores) = (&self.flavours[n], scores(&self.flavours[n].cells[job]));
        let zone = self.shape(n, job);
        match self.numbers.as_deref().filter(|_| !flavour.rules[job].slower.is_empty()) {
            Some(numbers) => growth::stairs(zone, &flavour.rules[job].slower, self.less_better, numbers, &scores),
            None => zone,
        }
    }
    /// For each line and each job: how much better than the line of one worker it must be, and the points where it is not. Null
    /// if the suite expects nothing
    pub fn speedups(&self) -> Vec<J> {
        let one = self.flavours.iter().find(|f| f.number == 1);
        let of = |f: &Flavour, job: usize| -> Option<J> {
            let one = one.filter(|_| f.number > 1)?;
            // The test with these workers knows it best, but any test of the chart can say it
            let number = f.number.to_string();
            let said = |f: &Flavour| f.speedup[job].as_ref()?.get(&number)?.as_f64();
            // A formula is about the rate: more workers do not have to make one request faster
            let by_rule = || self.flavours.iter().filter(|_| !self.less_better).find_map(|r| r.rules[job].gain(f.number as f64));
            let times = said(f).or_else(|| self.flavours.iter().find_map(said)).or_else(by_rule)?;
            let (one, own) = (scores(&one.cells[job]), scores(&f.cells[job]));
            let known: Vec<usize> = (0..own.len()).filter(|n| one.get(*n).is_some_and(Option::is_some) && own[*n].is_some()).collect();
            let out = growth::without_glitches(&known, &growth::slower(times, self.less_better, &one, &own));
            let out: Vec<i64> = out.into_iter().map(|n| n as i64).collect();
            Some(obj! {"times" => times, "out" => out})
        };
        self.flavours.iter().map(|f| J::List((0..f.cells.len()).map(|job| of(f, job).unwrap_or_default()).collect())).collect()
    }
}

struct Building {
    family: Family,
    flavours: BTreeMap<i64, Flavour>,
}

/// `cmp` is the id of the saved comparison of these jobs, for the links to Grafana. 0 if there is none
pub async fn families<R: DBRunner>(app: &App, q: Q<'_, R>, jobs: &[job::Model], cmp: i32, with_logs: bool) -> Res<Vec<Family>> {
    let logs = if with_logs { Some(LogErrors::load(app, q, jobs.iter()).await?) } else { None };
    let comparison = if cmp != 0 { grafana::comparison_filter(cmp, jobs) } else { String::new() };
    let mut list: Vec<Building> = vec![];
    type Key = (String, String, String, bool, String, Option<String>);
    let mut index: HashMap<Key, usize> = HashMap::new();
    for (n, job) in jobs.iter().enumerate() {
        let mut tests = rows(q, all_of().add(test::Column::JobId.eq(job.id))).await?;
        tests.sort_by_key(|t| (t.seq_num, t.id));
        // Where the categories of the flavours of this job are
        let mut known: HashMap<(usize, i64, String), usize> = HashMap::new();
        heavy(|| {
            for t in tests {
                let mut tag = split_tag(&t.tag);
                let mut key: Key = (t.group.clone(), tag.title.clone(), t.metrics.clone(), t.less_better, tag.unit.clone(), None);
                let mut found = index.get(&key).copied();
                if found.is_some_and(|f| list[f].flavours.get(&tag.number).is_some_and(|f| f.tag != t.tag)) {
                    // Another test looks the same without the number, e.g. 'Read, 8 threads' and 'Read 8 threads'
                    key.5 = Some(t.tag.clone());
                    tag.title.clone_from(&t.tag);
                    found = index.get(&key).copied();
                }
                let found = found.unwrap_or_else(|| {
                    let title = [&tag.title, &t.group, &tag.name].into_iter().find(|t| !t.is_empty()).cloned().unwrap_or_default();
                    let family = Family {
                        title,
                        group: t.group.clone(),
                        metrics: t.metrics.clone(),
                        less_better: t.less_better,
                        unit: tag.unit.clone(),
                        flavours: vec![],
                        x: vec![],
                        numbers: None,
                        x_unit: String::new(),
                    };
                    list.push(Building { family, flavours: BTreeMap::new() });
                    index.insert(key, list.len() - 1);
                    list.len() - 1
                });
                let place = known.entry((found, tag.number, t.category.clone()));
                let flavour = list[found].flavours.entry(tag.number).or_insert_with(|| Flavour {
                    name: tag.name.clone(),
                    tag: t.tag.clone(),
                    grafana: vec![String::new(); jobs.len()],
                    expected: vec![Expected::default(); jobs.len()],
                    style: None,
                    number: tag.number,
                    speedup: vec![None; jobs.len()],
                    rules: vec![Rules::default(); jobs.len()],
                    tests: jobs.iter().map(|_| vec![]).collect(),
                    cells: vec![],
                });
                let cell = Cell::new(&t, logs.as_ref().and_then(|l| l.count(job, t.begin, t.end)));
                flavour.expected[n] =
                    Expected { growth: t.expected, threshold: t.threshold, strict: t.strict, tolerance: t.tolerance, limit: t.score_limit };
                flavour.style = t.style.or(flavour.style.take());
                flavour.speedup[n] = t.speedup;
                flavour.rules[n] = Rules::of(t.rules.as_ref());
                let own = &mut flavour.tests[n];
                match place {
                    Entry::Occupied(place) => own[*place.get()].1 = cell,
                    Entry::Vacant(place) => {
                        place.insert(own.len());
                        own.push((t.category, cell));
                    }
                }
                if flavour.grafana[n].is_empty() {
                    flavour.grafana[n] = grafana::chart_url(&t.links, &comparison);
                }
            }
        });
    }

    let mut planned = vec![];
    for job in jobs {
        planned.push(Planned::load(q, job).await?);
    }
    let build = |b: Building| {
        let mut family = b.family;
        let mut flavours: Vec<Flavour> = b.flavours.into_values().collect();
        let mut categories: Vec<String> = flavours.iter().flat_map(|f| f.tests.iter().flatten()).map(|(c, _)| c.clone()).collect();
        // The charts of a running job have the X axis of the whole run from the beginning, before its first result too
        for f in &flavours {
            for (planned, tests) in planned.iter().zip(&f.tests) {
                let tested: Vec<&str> = tests.iter().map(|(c, _)| c.as_str()).collect();
                categories.extend(planned.categories(&family.group, &f.tag, &tested));
            }
        }
        let x = x_axis(categories);
        for f in &mut flavours {
            let line = |tests: Vec<(String, Cell)>| {
                let mut tests: HashMap<String, Cell> = tests.into_iter().collect();
                x.categories.iter().map(|c| tests.remove(c)).collect()
            };
            f.cells = std::mem::take(&mut f.tests).into_iter().map(line).collect();
        }
        family.flavours = flavours;
        (family.x, family.numbers, family.x_unit) = (x.categories, x.numbers, x.unit);
        family
    };
    Ok(heavy(|| {
        let mut families: Vec<Family> = list.into_iter().map(build).collect();
        (0..jobs.len()).for_each(|job| mark_broken(&mut families, job));
        families
    }))
}

pub async fn json<R: DBRunner>(app: &App, q: Q<'_, R>, jobs: &[job::Model], cmp: i32) -> Res<J> {
    let groups = families(app, q, jobs, cmp, true).await?;
    let ids: Vec<i32> = jobs.iter().map(|j| j.id).collect();
    let env = crate::env_node::of_jobs(q, &ids, true).await?;
    // For each job: what all its expectations say, and the number of its lines that expect nothing
    let mut totals = vec![(Counts::default(), 0i64); jobs.len()];
    let groups = groups.into_iter().map(|f| {
        let speedups = f.speedups();
        let zones: Vec<J> = (0..f.flavours.len()).map(|n| J::List((0..jobs.len()).map(|job| f.zone(n, job)).collect())).collect();
        let flavours = f.flavours.into_iter().zip(speedups).zip(zones).map(|((v, speedup), expected)| {
            let counts: Vec<Counts> = v.cells.iter().map(|line| verdicts(line)).collect();
            for (n, counts) in counts.iter().enumerate() {
                let has_results = v.cells[n].iter().any(Option::is_some);
                let expects = !v.expected[n].growth.is_empty()
                    || !v.rules[n].slower.is_empty()
                    || matches!(&speedup, J::List(l) if l.get(n).is_some_and(|s| !s.is_null()))
                    || !counts.is_empty();
                totals[n].0.add(*counts);
                totals[n].1 += i64::from(has_results && !expects);
            }
            let cells = v.cells.iter().map(|line| J::List(line.iter().map(|c| c.as_ref().map(Cell::json).into()).collect())).collect();
            obj! {
                "name" => v.name, "tag" => v.tag, "grafana" => v.grafana, "style" => v.style.as_ref().map(J::from),
                "cells" => J::List(cells), "expected" => expected, "speedup" => speedup,
                "expectations" => counts.iter().map(Counts::json).collect::<Vec<_>>(),
            }
        });
        let flavours = J::List(flavours.collect());
        obj! {
            "title" => f.title, "group" => f.group, "metrics" => f.metrics, "less_better" => f.less_better, "unit" => f.unit,
            "flavours" => flavours, "x" => f.x, "numbers" => f.numbers, "x_unit" => f.x_unit,
        }
    });
    let groups = J::List(heavy(|| groups.collect()));
    let info = jobs.iter().zip(&totals).map(|(j, (counts, no_expectation))| {
        let mut info = job_info(app, j, env.get(&j.id).map_or(&[], Vec::as_slice));
        if let (J::Dict(info), J::Dict(mut counts)) = (&mut info, counts.json()) {
            counts.set("no_expectation", *no_expectation);
            info.set("expectations", J::Dict(counts));
        }
        info
    });
    let info = info.collect();
    let info = crate::server_log::add_log_errors(app, q, jobs, info).await?;
    // One job has nothing to differ from
    let profiles = if jobs.len() > 1 { crate::profiles::compare(app, q, jobs).await? } else { J::Null };
    Ok(obj! {"jobs" => J::List(info), "groups" => groups, "profiles" => profiles})
}

/// The scores of the tests with the same tags as these ones, in the latest jobs of the same suite and in the given jobs
pub async fn history<R: DBRunner>(q: Q<'_, R>, tests: &[i64], jobs: &[i64]) -> Res<J> {
    use test::Column as T;
    let cond = all_of().add(T::Id.is_in(tests.iter().map(|id| int4(*id))));
    let samples = q.all::<test::Entity>(cond, &[(T::Id, Order::Asc)]).await?;
    let nothing = || Ok(obj! {"jobs" => J::List(vec![]), "tags" => Dict::default()});
    let Some(sample) = samples.first() else { return nothing() };
    let Some(job) = q.get::<job::Entity>(sample.job_id.into()).await? else { return nothing() };
    let tags: BTreeSet<&String> =
        samples.iter().filter(|t| (&t.group, &t.metrics) == (&sample.group, &sample.metrics)).map(|t| &t.tag).collect();
    let same_suite = all_of()
        .add(job::Column::Deleted.eq(false))
        .add(job::Column::ProjectId.eq(job.project_id))
        .add(job::Column::SuiteName.eq(&job.suite_name));
    let own = || {
        all_of()
            .add(T::Group.eq(&sample.group))
            .add(T::Metrics.eq(&sample.metrics))
            .add(T::Tag.is_in(tags.iter().map(|t| t.as_str())))
            .add(in_select(T::JobId, q.select::<job::Entity>(job::Column::Id, same_suite.clone())))
    };
    let ids_of = |cond: Condition, limit: u64| {
        q.columns::<test::Entity, (i32,)>(cond, move |s| {
            use sea_orm::QueryOrder;
            s.column(T::JobId).distinct().order_by(T::JobId, Order::Desc).limit(limit)
        })
    };
    let mut ids: BTreeSet<i32> = ids_of(own(), HISTORY_JOBS).await?.into_iter().map(|r| r.0).collect();
    ids.extend(ids_of(own().add(T::JobId.is_in(jobs.iter().map(|id| int4(*id)))), 1000).await?.into_iter().map(|r| r.0));
    let index: HashMap<i32, usize> = ids.iter().enumerate().map(|(n, id)| (*id, n)).collect();

    let mut ret: BTreeMap<&str, Vec<(String, Vec<J>)>> = tags.iter().map(|t| (t.as_str(), vec![])).collect();
    let mut found = rows(q, own().add(T::JobId.is_in(ids.iter().copied()))).await?;
    found.sort_by_key(|t| t.id);
    let mut known: HashMap<(&str, &str), usize> = HashMap::new();
    heavy(|| {
        for t in &found {
            let Some(categories) = ret.get_mut(t.tag.as_str()) else { continue };
            let n = *known.entry((&t.tag, &t.category)).or_insert_with(|| {
                categories.push((t.category.clone(), vec![J::Null; ids.len()]));
                categories.len() - 1
            });
            let cell = Cell::new(t, None);
            categories[n].1[index[&t.job_id]] = cell.score.filter(|_| !cell.failed).into();
        }
    });
    let cond = all_of().add(is_any(job::Column::Id, ids.iter().copied()));
    let list = q.all::<job::Entity>(cond, &[(job::Column::Id, Order::Asc)]).await?;
    let list = list
        .iter()
        .map(|j| obj! {"id" => j.id, "title" => &j.title, "product_ver" => j.product_ver.clone(), "end" => j.end.as_ref().map(time_json)});
    let tags = ret.into_iter().map(|(tag, c)| (tag.to_owned(), J::Dict(Dict(c.into_iter().map(|(c, s)| (c, J::List(s))).collect()))));
    Ok(obj! {"jobs" => J::List(list.collect()), "tags" => J::Dict(Dict(tags.collect()))})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(tag: &str) -> (String, String, i64, String) {
        let t = split_tag(tag);
        (t.title, t.name, t.number, t.unit)
    }

    #[test]
    fn the_run_broke() {
        let at = |text: &str| break_at(&text.bytes().map(|b| b == b'x').collect::<Vec<_>>());
        assert_eq!(at("....xxxx"), Some(4));
        assert_eq!(at("....xxx.xx"), Some(4)); // a result or two can be good
        assert_eq!(at("..x......xxxxxxxxxxxxxxxxxxxxxxxxxxxx"), Some(9)); // an earlier error is another problem
        assert_eq!(at("xxx......"), None); // it is alive again
        assert_eq!(at("x.x.x.x.x."), None);
        assert_eq!(at("xxxx"), Some(0));
        assert_eq!(at(""), None);
    }

    #[test]
    fn tags() {
        for (tag, title, name, number, unit) in [
            ("Deliver events, 8 workers, rate", "Deliver events, rate", "8 workers", 8, "worker"),
            ("Connect, 400 tenants in DB", "Connect", "400 tenants in DB", 400, "tenant"),
            ("Fork (2 processes)", "Fork", "2 processes", 2, "processe"),
            ("Fork 1 process", "Fork", "1 process", 1, "process"),
            ("16-thread read", "read", "16-thread", 16, "thread"),
            ("Read 4KB", "Read 4KB", "", 0, ""),
        ] {
            assert_eq!(split(tag), (title.into(), name.into(), number, unit.into()), "{tag}");
        }
    }

    #[test]
    fn axis() {
        let get = |c: &[&str]| {
            let x = x_axis(c.iter().map(|c| (*c).to_owned()).collect());
            (x.categories, x.numbers, x.unit)
        };
        assert_eq!(
            get(&["2000 events", "1 event", "1 event"]),
            (vec!["1 event".into(), "2000 events".into()], Some(vec![1.0, 2000.0]), "events".into())
        );
        assert_eq!(get(&["b", "1"]), (vec!["b".into(), "1".into()], None, String::new()));
        assert_eq!(get(&["1 a", "2 b"]).1, None);
        assert_eq!(get(&["1", "1.0"]).1, None);
        assert_eq!(get(&[]).1, None);
    }
}
