//! What a suite uploads: a job with its environment and its tests.
//!
//! A line of `fields!` is everything about a field: its name, its description and limits in the schema, its type in the code, and
//! how it is read. The suites have sent their results for many years, so the readers take more than the schema describes: a number
//! in a text, "None" instead of null, a JSON in a text. `uploads.json` of the tests has all such forms. The inner objects are
//! newer. The server takes them only as their schemas say, see `contract.rs`.
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde_json::{Value, json};

use crate::contract::{
    self, BackgroundLoad, Config, Contract, Deployment, Expected, Link, LoadExpectation, PlannedTest, Profile, Speedup, Style, SuiteInfo,
    TestRules, Volume,
};
use crate::dbtypes::Uuid;
use crate::drf::Validator;
use crate::error::{Error, Res, suspicious};
use crate::py::{self, Dict, J, Parsed, PtJson, Time};
use crate::test::{int32, new_uuid};
use crate::{dashboards, expectations, growth, note, rules};

/// The old suites send them instead of null
const NOTHING: [&str; 2] = ["None", "null"];
const UUID: &str = "^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$";

/// `name: type = reader`. The reader gets the object and the name of the field
macro_rules! fields {
    ($(#[$meta:meta])* $struct:ident from $from:ty { $($(#[$field_meta:meta])* $field:ident: $type:ty = $reader:expr,)* }) => {
        #[derive(Debug, Clone, JsonSchema)]
        $(#[$meta])*
        pub struct $struct { $($(#[$field_meta])* pub $field: $type,)* }
        impl $struct {
            fn read(from: $from) -> Res<Self> {
                $(let $field = ($reader)(from, stringify!($field))?;)*
                Ok(Self { $($field,)* })
            }
        }
    };
}

/// A fixed list without titles and descriptions
macro_rules! codes {
    ($(#[$meta:meta])* $name:ident { $($value:ident $code:literal,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, JsonSchema)]
        pub enum $name { $(#[serde(rename = $code)] $value,)* }
        impl $name {
            pub const ALL: [$name; [$($code),*].len()] = [$($name::$value),*];
            pub const fn code(self) -> &'static str {
                match self { $($name::$value => $code,)* }
            }
            fn of(code: &str) -> Option<Self> {
                Self::ALL.into_iter().find(|v| v.code() == code)
            }
        }
    };
}

codes! {
    Status {
        NotTested "NOTTESTED",
        Skipped "SKIPPED",
        InProgress "INPROGRESS",
        Success "SUCCESS",
        Failed "FAILED",
    }
}

codes! {
    // The charts of the load of the environment that a suite can select for the page of its job
    EnvChart {
        Cpu "cpu",
        Ram "ram",
        Disk "disk",
        Net "net",
        Api "api",
    }
}

// Readers ###

fn text(j: &PtJson, key: &str) -> Res<String> {
    Ok(j.str(key))
}

fn required(j: &PtJson, key: &str) -> Res<String> {
    j.required_str(key)
}

fn flag(j: &PtJson, key: &str) -> Res<bool> {
    Ok(j.bool(key).unwrap_or(false))
}

fn dict(j: &PtJson, key: &str) -> Res<J> {
    j.dict(key)
}

fn time(j: &PtJson, key: &str) -> Res<Option<Time>> {
    j.datetime_tz(key)
}

/// A null and an absent field are not the same: an upload that adds something to a job keeps what it does not send
fn given<T>(read: impl Fn(&PtJson, &str) -> Res<T>) -> impl Fn(&PtJson, &str) -> Res<Option<T>> {
    move |j, key| if j.data.has(key) { read(j, key).map(Some) } else { Ok(None) }
}

/// A number, or a list of messages
fn count(j: &PtJson, key: &str) -> Res<i32> {
    match j.data.get(key) {
        None => Ok(0),
        Some(J::Int(n)) => int32(i64::try_from(*n).unwrap_or(i64::MAX)),
        Some(_) => Ok(j.list(key)?.map_or(0, |l| match l {
            J::List(l) => l.len(),
            J::Dict(d) => d.0.len(),
            J::Str(s) => py::len(&s),
            _ => 0,
        }) as i32),
    }
}

/// One note or a list of them. The same note twice is one note
fn notes(j: &PtJson, key: &str) -> Res<Vec<String>> {
    let list = match j.data.get(key) {
        None | Some(J::Null) => return Ok(vec![]),
        Some(J::Str(text)) => vec![text.as_str()],
        Some(value) => match value.as_list().and_then(|l| l.iter().map(J::as_str).collect::<Option<Vec<_>>>()) {
            Some(list) => list,
            None => return suspicious(format!("{}: '{key}' must be a list of texts", j.name)),
        },
    };
    let mut ret: Vec<String> = vec![];
    for text in list {
        let text = py::storable(text).trim().to_owned();
        if py::len(&text) > note::TEXT_MAX {
            return suspicious(format!("{}: a note is longer than {} characters", j.name, note::TEXT_MAX));
        }
        if !text.is_empty() && !ret.contains(&text) {
            ret.push(text);
        }
    }
    if ret.len() > note::PER_UPLOAD {
        return suspicious(format!("{}: '{key}' can have up to {} notes", j.name, note::PER_UPLOAD));
    }
    Ok(ret)
}

/// A checked object. None if there is none, or if it is empty
fn part<T: contract::Upload>(j: &PtJson, key: &str) -> Res<Option<T>> {
    match j.data.get(key) {
        None | Some(J::Null) => Ok(None),
        Some(J::Dict(d)) if d.0.is_empty() => Ok(None),
        Some(value) => contract::read(&format!("{}: '{key}'", j.name), value).map(Some),
    }
}

/// `['CPU', 'ram', 'api']`: None if the suite has not selected the charts
fn env_charts(j: &PtJson, key: &str) -> Res<Option<Vec<EnvChart>>> {
    let Some(charts) = j.data.get(key).filter(|c| c.is_true()) else { return Ok(None) };
    let names = charts.as_list().and_then(|l| l.iter().map(|c| c.as_str().map(|c| c.trim().to_lowercase())).collect::<Option<Vec<_>>>());
    let Some(names) = names else {
        return suspicious("job json: 'env_charts' must be a list like ['cpu', 'ram', 'disk', 'api']");
    };
    let (mut ret, mut unknown) = (vec![], vec![]);
    for name in names {
        match EnvChart::of(&name) {
            Some(chart) if !ret.contains(&chart) => ret.push(chart),
            None if !unknown.contains(&name) => unknown.push(name),
            _ => {}
        }
    }
    if !unknown.is_empty() {
        let known = EnvChart::ALL.map(EnvChart::code).join(", ");
        return suspicious(format!("job json: unknown 'env_charts': {}. The server has: {known}", unknown.join(", ")));
    }
    Ok(Some(ret))
}

/// The size of the data in the tested product. The suite decides what to measure. A heartbeat has it too
pub fn volume(value: Option<&J>) -> Res<Option<Volume>> {
    let Some(value) = value.filter(|v| v.is_true()) else { return Ok(None) };
    let mut ret: Volume = contract::read("'volume'", value)?;
    let empty = Dict::default();
    let at = match PtJson::new(value.as_dict().unwrap_or(&empty), "volume json").datetime("at")? {
        None => py::now(),
        Some(Parsed::Aware(t)) => t.into(),
        Some(Parsed::Naive(t)) => return suspicious(format!("'at' datetime object must include timezone: {t}")),
    };
    ret.at = Some(py::time_iso(&at, 'T'));
    Ok(Some(ret))
}

fn deployment(j: &PtJson, key: &str) -> Res<Option<Deployment>> {
    if !j.data.get(key).is_some_and(J::is_true) {
        return Ok(None);
    }
    let found: Option<Deployment> = part(j, key)?;
    match found.as_ref().and_then(Deployment::problem) {
        Some(problem) => suspicious(format!("job json: 'deployment': {problem}")),
        None => Ok(found),
    }
}

fn configs(j: &PtJson, key: &str) -> Res<Vec<Config>> {
    let Some(given) = j.data.get(key).filter(|c| c.is_true()) else { return Ok(vec![]) };
    let Some(given) = given.as_list() else { return suspicious("job json: 'configs' must be a list") };
    if given.len() > contract::MAX_CONFIGS {
        return suspicious(format!("job json: 'configs' has more than {} configurations", contract::MAX_CONFIGS));
    }
    let found: Vec<Config> = given.iter().map(|c| contract::read("job json: 'configs'", c)).collect::<Res<_>>()?;
    let mut names = BTreeSet::new();
    for config in &found {
        if !names.insert((&config.component, &config.name)) {
            return suspicious(format!("job json: 'configs': '{}' of '{}' is there twice", config.name, config.component));
        }
        let mut settings = BTreeSet::new();
        if let Some(twice) = config.settings.iter().find(|s| !settings.insert(&s.name)) {
            return suspicious(format!("job json: 'configs': '{}' of '{}' has '{}' twice", config.name, config.component, twice.name));
        }
    }
    Ok(found)
}

fn planned_tests(j: &PtJson, key: &str) -> Res<Vec<PlannedTest>> {
    let Some(planned) = j.data.get(key).filter(|p| p.is_true()) else { return Ok(vec![]) };
    let Some(planned) = planned.as_list() else { return suspicious("job json: 'planned_tests' must be a list") };
    let read = |p: &J| match p.as_dict().filter(|d| d.get("group").is_some_and(|g| !g.is_true())) {
        None => contract::read("job json: 'planned_tests'", p),
        Some(d) => {
            let mut d = d.clone();
            d.set("group", J::Null);
            contract::read("job json: 'planned_tests'", &J::Dict(d))
        }
    };
    planned.iter().map(read).collect()
}

fn links(j: &PtJson, key: &str) -> Res<J> {
    match j.data.get(key) {
        None | Some(J::Null) => Ok(J::Dict(Dict::default())),
        Some(J::Str(s)) if s.is_empty() => Ok(J::Dict(Dict::default())),
        Some(J::Str(s)) if !s.starts_with('{') => Ok(J::Dict(Dict(vec![(s.clone(), J::from(s))]))),
        Some(J::Str(_) | J::Dict(_)) => j.dict(key),
        Some(_) => suspicious("job json: 'links' must be an object: {'link name': 'link url'}"),
    }
}

fn moment(j: &PtJson, key: &str) -> Res<Time> {
    match j.datetime_tz(key)? {
        Some(time) => Ok(time),
        None => suspicious("job json: 'begin' and 'end' must be datetimes like 2024-04-30T10:00:00+00:00"),
    }
}

/// 0 for a null or an empty text
fn seq_num(j: &PtJson, key: &str) -> Res<i32> {
    let v = j.data.get(key).unwrap_or(&J::Null);
    if !v.is_true() {
        return Ok(0);
    }
    let n = match v {
        J::Str(s) => py::parse_int(s),
        J::Int(_) | J::Bool(_) | J::Float(_) => j.int(key)?,
        _ => None,
    };
    int32(n.ok_or_else(|| Error::Value(format!("Field '{key}' expected a number but got {}.", v.repr())))?)
}

fn status(j: &PtJson, key: &str) -> Res<Status> {
    let status = j.str_or(key, Status::Success.code());
    Status::of(&status).ok_or_else(|| {
        let known = J::from(Status::ALL.map(Status::code).to_vec()).repr();
        Error::Suspicious(format!("invalid 'status' value '{status}', must be one of: {known}"))
    })
}

fn is_failed(j: &PtJson) -> bool {
    j.str("status") == Status::Failed.code()
}

/// Of a failed test it means nothing
fn score(j: &PtJson, key: &str) -> Res<Option<f64>> {
    if is_failed(j) {
        return Ok(None);
    }
    match j.float(key)? {
        Some(score) if score.is_nan() || score.abs() > 1e100 => suspicious(format!("{}: '{key}' must be a number", j.name)),
        score => Ok(score),
    }
}

/// Empty if there is a `score`
fn scores(j: &PtJson, key: &str) -> Res<Vec<J>> {
    if score(j, "score")?.is_some() { Ok(vec![]) } else { j.numbers(key, !is_failed(j)) }
}

/// A node has the readers of its own: they collect all errors of the node
type Node<'a, 'b> = &'a mut Validator<'b>;

const MAX_SOFTWARE: usize = 32;
const MAX_DEPTH: usize = 100;

fn short(v: Node, key: &str) -> Res<String> {
    Ok(v.optional(key, 128).unwrap_or_default())
}

fn number(v: Node, key: &str) -> Res<Option<i32>> {
    Ok(v.int(key))
}

/// The suites that do not tell the reads from the writes send one limit for both
fn one_of_iops(v: Node, key: &str) -> Res<Option<i32>> {
    number(v, if v.data.has(key) { key } else { "disk_iops" })
}

/// The names of the installed software
fn software(v: Node, key: &str) -> Res<J> {
    let given = match v.data.get(key) {
        None => return Ok(J::Dict(Dict::default())),
        Some(J::Dict(d)) => d,
        Some(J::Null) => {
            v.error(key, "This field may not be null.", "null");
            return Ok(J::Null);
        }
        Some(_) => {
            v.error(key, "Expected a dictionary of items.", "not_a_dict");
            return Ok(J::Null);
        }
    };
    let mut ret = Dict::default();
    for (name, value) in &given.0 {
        match value {
            J::Str(_) | J::Int(_) | J::Float(_)
                if py::len(&value.to_text()) <= 128 && py::is_storable(&value.to_text()) && py::is_storable(name) =>
            {
                ret.set(name, value.to_text().trim());
            }
            _ => {
                v.error(key, "a version must be a string of at most 128 characters", "invalid");
                return Ok(J::Null);
            }
        }
    }
    if ret.0.len() > MAX_SOFTWARE || ret.0.iter().any(|(name, _)| py::len(name) > 128) {
        v.error(key, &format!("at most {MAX_SOFTWARE} names of at most 128 characters"), "invalid");
    }
    Ok(J::Dict(ret))
}

// Types ###

fields! {
    /// A part of the environment
    NodeUpload from Node<'_, '_> {
        #[schemars(with = "String", regex(pattern = UUID))]
        uuid: Uuid = |v: Node, key: &str| Ok::<_, Error>(v.uuid(key).unwrap_or_default()),
        #[schemars(length(min = 1, max = 128))]
        name: String = |v: Node, key: &str| Ok::<_, Error>(v.required(key, 128)),
        /// 'Host', 'KVM VM' and so on
        #[schemars(length(max = 64))]
        node_type: Option<String> = |v: Node, key: &str| Ok::<_, Error>(v.data.get(key).filter(|t| !t.is_null()).map(J::to_text)),
        #[schemars(with = "Option<String>", length(max = 128), extend("type" = "string"))]
        version: String = short,
        #[schemars(with = "Option<String>", length(max = 32), extend("type" = "string"))]
        ip: String = |v: Node, key: &str| Ok::<_, Error>(v.optional(key, 32).unwrap_or_default()),
        #[schemars(with = "Option<String>", length(max = 256), extend("type" = "string"))]
        hostname: String = |v: Node, key: &str| Ok::<_, Error>(v.optional(key, 256).unwrap_or_default()),
        #[schemars(length(max = 512))]
        params: Option<String> = |v: Node, key: &str| Ok::<_, Error>(v.nullable(key, 512)),
        /// The uuid of the host in the Test Infrastructure
        #[schemars(with = "Option<String>")]
        hw_uuid: Option<Uuid> = |v: Node, key: &str| Ok::<_, Error>(v.data.get(key).and_then(J::as_str).and_then(Uuid::try_parse)),
        cpus: Option<i32> = number,
        #[schemars(length(max = 128))]
        cpus_topology: Option<String> = |v: Node, key: &str| Ok::<_, Error>(v.nullable(key, 128)),
        ram_mb: Option<i32> = number,
        disk_gb: Option<i32> = number,
        /// The limit of the reads and of the writes each, in operations per second
        disk_iops: Option<i32> = number,
        /// The limit of the reads, `disk_iops` if it is not there. Of a host it is what its disk can do
        disk_read_iops: Option<i32> = |v: Node, key: &str| one_of_iops(v, key),
        /// The limit of the writes, `disk_iops` if it is not there. Of a host it is what its disk can do
        disk_write_iops: Option<i32> = |v: Node, key: &str| one_of_iops(v, key),
        disk_mbps: Option<i32> = number,
        #[schemars(with = "Option<String>", length(max = 512), extend("type" = "string"))]
        links: String = |v: Node, key: &str| Ok::<_, Error>(v.optional(key, 512).unwrap_or_default()),
        /// {"name": "version"}
        #[schemars(with = "Option<Value>", extend(
            "type" = "object", "maxProperties" = MAX_SOFTWARE, "propertyNames" = json!({"maxLength": 128}),
            "additionalProperties" = json!({"type": ["string", "number"], "maxLength": 128})
        ))]
        software: J = software,
        /// The nodes inside of it
        #[schemars(with = "Option<Vec<Value>>", extend("type" = "array", "items" = json!({"type": "object"})))]
        children: Vec<NodeUpload> = |_: Node, _: &str| Ok::<_, Error>(vec![]), // `of()` reads them
    }
}

impl NodeUpload {
    fn of(data: &Dict, depth: usize) -> Res<Self> {
        let own = || {
            let mut own = data.clone();
            own.remove("children");
            J::Dict(own).repr()
        };
        if !data.has("uuid") {
            return suspicious(format!("'uuid' is not set in: {}", own()));
        }
        let children = match data.get("children") {
            None => &vec![],
            Some(J::List(l)) if depth < MAX_DEPTH => l,
            Some(_) => return Err(Error::Value("'children' of a node must be a list".into())),
        };
        let mut v = Validator::new(data);
        let mut ret = Self::read(&mut v)?;
        if let Err(e) = v.finish() {
            return suspicious(format!("{e}, original json: {}", own()));
        }
        // One number for both only if it is true for both
        ret.disk_iops = ret.disk_read_iops.filter(|_| ret.disk_read_iops == ret.disk_write_iops);
        for child in children {
            let J::Dict(child) = child else { return Err(Error::Value("a child of a node must be an object".into())) };
            ret.children.push(Self::of(child, depth + 1)?);
        }
        Ok(ret)
    }
}

/// The registry of the types has no recursive schemas, so two levels are described. The deeper ones are the same
struct Tree;

impl JsonSchema for Tree {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Tree".into()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut ret = NodeUpload::json_schema(generator);
        let mut inner = ret.clone();
        inner.insert("description".into(), "A node inside of another one. The deeper levels are the same, they are not described".into());
        if let Some(items) = ret.pointer_mut("/properties/children/items") {
            *items = inner.to_value();
        }
        ret
    }
}

fields! {
    /// The result of a test, as a suite uploads it. The server ignores the fields that it does not know
    #[schemars(title = "Test", extend(
        "if" = json!({"properties": {"status": {"const": "FAILED"}}, "required": ["status"]}),
        "else" = json!({"anyOf": [
            {"required": ["score"], "properties": {"score": {"type": "number"}}},
            {"required": ["scores"], "properties": {"scores": {"type": "array", "minItems": 1}}}
        ]})
    ))]
    TestUpload from &PtJson<'_> {
        /// A test with a known uuid replaces the old one
        #[schemars(with = "Option<String>", regex(pattern = UUID), extend("type" = "string"))]
        uuid: Uuid = |j: &PtJson, _: &str| uuid_of(j.data),
        /// Its place in the job
        #[schemars(range(min = 0))]
        seq_num: Option<i32> = given(seq_num),
        /// The name. The tests with one tag and different categories are lines of one chart
        #[schemars(length(min = 1, max = 512), extend("not" = json!({"enum": NOTHING})))]
        tag: String = required,
        /// The name of the group of tests
        #[schemars(with = "Option<String>", length(max = 128))]
        group: String = text,
        /// The name of the line in the chart, or the place on the X axis
        #[schemars(with = "Option<String>", length(max = 128))]
        category: String = text,
        /// What the test does
        #[schemars(with = "Option<String>")]
        description: String = text,
        /// The program that was executed
        #[schemars(with = "Option<String>", length(max = 128))]
        binary: String = text,
        /// The command that repeats the test
        #[schemars(with = "Option<String>")]
        cmdline: String = text,
        /// By default SUCCESS
        #[schemars(with = "Option<Status>")]
        status: Status = status,
        /// One result, instead of `scores`
        #[schemars(range(min = -1e100, max = 1e100))]
        score: Option<f64> = score,
        /// The results. A failed test can have none
        #[schemars(with = "Option<Vec<f64>>", inner(range(min = -1e100, max = 1e100)))]
        scores: Vec<J> = scores,
        /// The deviations of the results
        #[schemars(with = "Option<Vec<f64>>", inner(range(min = -1e100, max = 1e100)))]
        deviations: Vec<J> = |j: &PtJson, key: &str| j.numbers(key, false),
        /// The number of measured samples, by default the number of the results
        #[schemars(range(min = 0))]
        samples: Option<i32> = |j: &PtJson, key: &str| j.int(key)?.map(int32).transpose(),
        /// The number of operations
        #[schemars(with = "Option<i32>", range(min = 0))]
        loops: i32 = |j: &PtJson, key: &str| int32(j.int(key)?.unwrap_or(0)),
        /// The unit of the results, by default loops/sec
        #[schemars(with = "Option<String>", length(max = 64))]
        metrics: String = |j: &PtJson, key: &str| Ok::<_, Error>(j.str_or(key, "loops/sec")),
        /// Is a lower result better?
        #[schemars(with = "Option<bool>")]
        less_better: bool = flag,
        /// With a time zone
        #[schemars(with = "Option<String>", extend("format" = "date-time"))]
        begin: Option<Time> = time,
        /// With a time zone
        #[schemars(with = "Option<String>", extend("format" = "date-time"))]
        end: Option<Time> = time,
        /// By default the time between the begin and the end
        #[schemars(range(min = 0, max = 8e13))]
        duration_sec: Option<f64> = |j: &PtJson, key: &str| j.float(key),
        /// The number of errors, or their texts
        #[schemars(with = "Option<Value>", extend("type" = ["integer", "array", "null"], "minimum" = 0, "maximum" = i32::MAX))]
        errors: i32 = count,
        /// The number of warnings, or their texts
        #[schemars(with = "Option<Value>", extend("type" = ["integer", "array", "null"], "minimum" = 0, "maximum" = i32::MAX))]
        warnings: i32 = count,
        /// {"name": "address"}
        #[schemars(with = "Option<Value>", extend("type" = ["object", "null"]))]
        links: J = dict,
        /// Any other facts
        #[schemars(with = "Option<Value>", extend("type" = ["object", "null"]))]
        attribs: J = dict,
        #[schemars(with = "Option<Link<Expected>>")]
        expected: Expected = |j: &PtJson, key: &str| growth::parse(&j.name, j.data.get(key)),
        /// What the suite expects from the load
        #[schemars(with = "Option<Vec<Link<LoadExpectation>>>", length(max = expectations::MAX))]
        expectations: Option<Vec<LoadExpectation>> = |j: &PtJson, key: &str| expectations::parse(&j.name, j.data.get(key)),
        #[schemars(with = "Option<Link<TestRules>>")]
        rules: Option<TestRules> = |j: &PtJson, key: &str| rules::parse(&j.name, j.data.get(key)),
        speedup: Option<Speedup> = part,
        background_load: Option<BackgroundLoad> = |j: &PtJson, key: &str| rules::parse_background_load(&j.name, j.data.get(key)),
        style: Option<Style> = |j: &PtJson, key: &str| Ok::<_, Error>(part(j, key)?.filter(|s| *s != Style::default())),
        /// What the suite has to say about this result, Markdown. A new upload replaces the notes of the suite, and keeps the ones of people
        #[schemars(with = "Option<Vec<String>>", length(max = note::PER_UPLOAD), inner(length(max = note::TEXT_MAX)))]
        notes: Option<Vec<String>> = given(notes),
    }
}

impl Contract for TestUpload {
    const ID: &'static str = "gts.pt.perftracker.core.test.v0~";
}

fn uuid_of(data: &Dict) -> Res<Uuid> {
    match data.get("uuid") {
        None => Ok(new_uuid()),
        Some(u) => u.as_str().and_then(py::valid_uuid).ok_or_else(|| Error::Validation(format!("Invalid test uuid: '{}'", u.to_text()))),
    }
}

impl TestUpload {
    pub fn of(data: &Dict) -> Res<Self> {
        let mut j = PtJson::new(data, "test json");
        j.name = j.required_str("tag")?; // the errors of the other fields say it
        Self::read(&j)
    }

    /// The results: of `score`, or of `scores`
    pub fn results(&self) -> Vec<J> {
        self.score.map_or_else(|| self.scores.clone(), |score| vec![J::Float(score)])
    }
}

pub fn groups(tests: &[TestUpload]) -> BTreeSet<String> {
    tests.iter().map(|t| t.group.clone()).collect()
}

fields! {
    /// The results of a run, as a suite uploads them. The server ignores the fields that it does not know
    #[schemars(title = "Job", extend("anyOf" = json!([
        {"required": ["job_title"], "properties": {"job_title": {"type": "string", "minLength": 1, "not": {"enum": NOTHING}}}},
        {"required": ["title"], "properties": {"title": {"type": "string", "minLength": 1, "not": {"enum": NOTHING}}}}
    ])))]
    JobUpload from &PtJson<'_> {
        /// An upload with a known uuid replaces the job, or adds to it, see `append`
        #[schemars(with = "Option<String>", regex(pattern = UUID), extend("type" = "string"))]
        uuid: Option<Uuid> = |j: &PtJson, key: &str| j.uuid(key),
        /// The project must exist
        #[schemars(length(min = 1), extend("not" = json!({"enum": NOTHING})))]
        project_name: String = required,
        /// The title
        #[schemars(with = "Option<String>", length(max = 512))]
        job_title: String = text,
        /// The title, if there is no `job_title`
        #[schemars(with = "Option<String>", length(max = 512))]
        title: String = |j: &PtJson, key: &str| if j.str("job_title").is_empty() { required(j, key) } else { text(j, key) },
        /// The command that repeats the run
        #[schemars(with = "Option<String>", length(max = 1024))]
        cmdline: String = text,
        /// The name of the suite
        #[schemars(with = "Option<String>", length(max = 128))]
        suite_name: String = text,
        /// The version of the suite
        #[schemars(with = "Option<String>", length(max = 128))]
        suite_ver: String = text,
        /// The version of the library that has sent the job: perftracker-lib, or your own client
        #[schemars(length(max = 64))]
        lib_ver: Option<String> = given(text),
        /// What the suite is, and everything that it can run with
        #[schemars(with = "Option<Link<SuiteInfo>>")]
        suite_info: Option<Option<SuiteInfo>> = given(|j: &PtJson, key: &str| if j.data.get(key).is_some_and(J::is_true) { part(j, key) } else { Ok(None) }),
        /// Who has started it
        #[schemars(length(max = 128))]
        author: Option<String> = given(text),
        /// The tested product
        #[schemars(with = "Option<String>", length(max = 128))]
        product_name: String = text,
        /// Its version
        #[schemars(with = "Option<String>", length(max = 128))]
        product_ver: String = text,
        /// With a time zone
        #[schemars(with = "String", extend("format" = "date-time"))]
        begin: Time = moment,
        /// With a time zone
        #[schemars(with = "String", extend("format" = "date-time"))]
        end: Time = moment,
        /// Add these tests to the ones that the job has
        #[schemars(with = "Option<bool>")]
        append: bool = flag,
        /// Only a person has changed the job, it was not run again
        #[schemars(with = "Option<bool>")]
        is_edited: bool = flag,
        /// The jobs with one tag make a regression
        #[schemars(with = "Option<String>")]
        regression_tag: Option<Option<String>> =
            given(|j: &PtJson, key: &str| Ok(j.data.get(key).filter(|t| !t.is_null()).map(J::to_text))),
        /// {"name": "address"}, or one address
        #[schemars(with = "Option<Value>", extend("type" = ["object", "string", "null"]))]
        links: J = links,
        #[schemars(with = "Option<Link<Profile>>")]
        env_profile: Option<Option<Profile>> = given(|j: &PtJson, key: &str| if j.data.get(key).is_some_and(J::is_true) { part(j, key) } else { Ok(None) }),
        #[schemars(with = "Option<Link<Deployment>>")]
        deployment: Option<Option<Deployment>> = given(deployment),
        /// The settings of the components. A list replaces all configurations that the job has
        #[schemars(with = "Option<Vec<Link<Config>>>", length(max = contract::MAX_CONFIGS))]
        configs: Option<Vec<Config>> = given(configs),
        /// The charts of the environment on the page of the job
        #[schemars(with = "Option<Vec<EnvChart>>")]
        env_charts: Option<Option<Vec<EnvChart>>> = given(env_charts),
        /// The computers, the virtual machines and the containers
        #[schemars(with = "Option<Vec<Tree>>")]
        env_nodes: Vec<NodeUpload> = |j: &PtJson, key: &str| j.objects(key)?.iter().map(|n| NodeUpload::of(n, 0)).collect::<Res<Vec<_>>>(),
        /// The uids of its dashboards in Grafana
        #[schemars(with = "Option<Vec<String>>", length(max = dashboards::MAX_PER_JOB), inner(regex(pattern = dashboards::UID)))]
        dashboards: Option<Option<Vec<String>>> = given(|j: &PtJson, key: &str| dashboards::parse_uids(j.data.get(key))),
        #[schemars(with = "Option<Volume>")]
        volume: Option<Option<Volume>> = given(|j: &PtJson, key: &str| volume(j.data.get(key))),
        /// What the suite has to say about this run, Markdown. A new upload replaces the notes of the suite, and keeps the ones of people
        #[schemars(with = "Option<Vec<String>>", length(max = note::PER_UPLOAD), inner(length(max = note::TEXT_MAX)))]
        notes: Option<Vec<String>> = given(notes),
        /// What the run is going to do, for its progress
        #[schemars(with = "Option<Vec<PlannedTest>>")]
        planned_tests: Option<Vec<PlannedTest>> = given(planned_tests),
        /// The results
        #[schemars(with = "Option<Vec<Link<TestUpload>>>")]
        tests: Vec<TestUpload> = |j: &PtJson, key: &str| {
            j.objects(key)?.iter().filter(|t| !t.0.is_empty()).map(TestUpload::of).collect::<Res<Vec<_>>>()
        },
    }
}

impl Contract for JobUpload {
    const ID: &'static str = "gts.pt.perftracker.core.job.v0~";
}

impl JobUpload {
    pub fn of(data: &Dict) -> Res<Self> {
        Self::read(&PtJson::new(data, "job json"))
    }
}
