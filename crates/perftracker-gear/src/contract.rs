//! The contract between the suites, the server and the pages, as types of Rust. Each of them is a type of the Global Type System.
//!
//! These types are the only place where a field, its limits and its meaning are written:
//! - the JSON Schemas are made from them, see `gts.rs`. The files in `schemas` are a copy for the other languages
//! - `read()` checks an upload with the schema and returns the type, so a parser has no checks of its own
//! - what is stored, and what the API returns, is written from the same type
//!
//! A comment of a field is its description in the schema. After a change run
//! `UPDATE_SCHEMAS=1 cargo test -p perftracker-gear --lib gts`, it writes the files.
use std::collections::BTreeMap;

use jsonschema::Validator;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Number, Value, json};

use crate::error::{Res, suspicious};
use crate::export;
use crate::gts;
use crate::py::{self, J};

/// A type of the Global Type System
pub trait Contract: JsonSchema {
    const ID: &'static str;
    /// The type that it is derived from
    const PARENT: Option<&'static str> = None;
}

/// A type that a suite uploads, or a part of one
pub trait Upload: JsonSchema + Serialize + DeserializeOwned {
    /// For the text of an error
    const EXAMPLE: &'static str;
    fn validator() -> &'static Validator;

    fn json(&self) -> J {
        J::from(&serde_json::to_value(self).unwrap_or_default())
    }
}

macro_rules! upload {
    // It has no own type in the registry: the type around it describes it
    ($name:ident, $example:expr) => {
        impl Upload for $name {
            const EXAMPLE: &'static str = $example;
            fn validator() -> &'static Validator {
                static VALIDATOR: std::sync::LazyLock<Validator> = std::sync::LazyLock::new(gts::reader::<$name>);
                &VALIDATOR
            }
        }
    };
    ($name:ident, $id:expr, $parent:expr, $example:expr) => {
        impl Contract for $name {
            const ID: &'static str = $id;
            const PARENT: Option<&'static str> = $parent;
        }
        upload!($name, $example);
    };
}

/// A type that another one refers to
pub struct Link<T>(std::marker::PhantomData<T>);

impl<T: Contract> JsonSchema for Link<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::ID.into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"$ref": format!("{}{}", gts::URI, T::ID)})
    }
}

/// A JSON has no such numbers, but the parser of the uploads takes them as Python does. They would become null
fn is_finite(value: &J) -> bool {
    match value {
        J::Float(f) => f.is_finite(),
        J::List(l) => l.iter().all(is_finite),
        J::Dict(d) => d.0.iter().all(|(_, v)| is_finite(v)),
        _ => true,
    }
}

/// Not every text can be in the database
fn is_storable(value: &J) -> bool {
    match value {
        J::Str(s) => py::is_storable(s),
        J::List(l) => l.iter().all(is_storable),
        J::Dict(d) => d.0.iter().all(|(k, v)| py::is_storable(k) && is_storable(v)),
        _ => true,
    }
}

/// Checks the value with the schema of the type. `name` is what the upload calls it: "MyTest: 'rules'"
pub fn read<T: Upload>(name: &str, value: &J) -> Res<T> {
    const MAX_ERROR: usize = 300;
    let wrong = |what: &str| suspicious(format!("{name}: {}. It must be like {}", py::cut(what, MAX_ERROR), T::EXAMPLE));
    if !is_finite(value) {
        return wrong("infinity and NaN are not allowed");
    }
    if !is_storable(value) {
        return wrong("it has characters that can't be stored");
    }
    let value = Value::from(value);
    if let Err(e) = T::validator().validate(&value) {
        let at = e.instance_path().to_string();
        let at = at.trim_start_matches('/');
        return wrong(&if at.is_empty() { e.to_string() } else { format!("'{at}': {e}") });
    }
    T::deserialize(&value).or_else(|e| wrong(&e.to_string()))
}

/// For a column of the database
pub fn column<T: Serialize>(value: &Option<T>) -> Res<Option<Value>> {
    value.as_ref().map(serde_json::to_value).transpose().map_err(|e| crate::error::Error::Value(e.to_string()))
}

/// What `read()` has checked before, from the database. Nothing if somebody has changed it by hand to something else
pub fn stored<T: Upload>(value: &Value) -> Option<T> {
    T::deserialize(value).ok()
}

/// All items of a stored list
pub fn stored_list<T: Upload>(value: Option<&Value>) -> impl Iterator<Item = T> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(stored)
}

/// null is the same as no field
fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// 50.0 is an integer in JSON Schema. The schema has checked the limits
fn whole<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.map(|n| n as u8))
}

/// A text without the spaces around it
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(or_default::<D, String>(d)?.trim().to_owned())
}

// Words ###
// The version 1 of a fixed list is frozen: a value can be added, but not changed or removed

/// A value of a fixed list: how the uploads and the API name it, how the pages name it, and what it means
pub struct Word {
    pub code: &'static str,
    pub title: &'static str,
    pub about: &'static str,
}

macro_rules! words {
    ($(#[$meta:meta])* $name:ident { $($value:ident $code:literal $title:literal $about:literal,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum $name { $(#[serde(rename = $code)] $value,)* }
        impl $name {
            pub const ALL: [$name; [$($code),*].len()] = [$($name::$value),*];
            pub const fn word(self) -> Word {
                match self { $($name::$value => Word { code: $code, title: $title, about: $about },)* }
            }
        }
    };
}

words! {
    // From the worst one. A group of tests has the worst verdict of its tests
    Verdict {
        Disproved "disproved" "Fail" "The run is valid, and it does not agree with the expectation",
        NotValid "not_valid" "Warning" "A check of the test itself has failed, for example the load client was at its limit, or the results jump too much. The result says nothing about the product",
        Unsure "unsure" "Unsure" "The suite does not say what is fine here, or the result is too close to the bound",
        Proved "proved" "OK" "The run agrees with the expectation",
        NotMeasured "not_measured" "Not measured" "The run has no data for it",
        NoAnswer "no_answer" "No answer" "The tests can't answer it",
    }
}

words! {
    // In the order of the pages: `answers` of the API has a letter for each of them
    Check {
        Environment "environment" "Test env" "The environment had free resources, so the results are about the product",
        BackgroundLoad "background_load" "Background load" "No leftover or background work was running before each test",
        Client "client" "Load client" "The load client had room, so the results are about the product",
        Errors "errors" "Errors" "Almost no requests fail",
        Volume "volume" "Volume scale" "It is not slower than allowed with more data",
        Workers "workers" "Concurrency" "More workers give the gain that they should",
        Connections "connections" "Connections" "It holds the open connections without a failed one",
        Noise "noise" "Noise" "The results follow a smooth trend and do not jump up and down. Growth is not noise",
        Custom "custom" "Custom check" "The load of the product, for example its disk, is as the suite expects",
    }
}

words! {
    Measure {
        Rate "rate" "Rate" "How many operations are done in a second",
        Latency "latency" "Latency" "How long an operation takes",
        Errors "errors" "Errors" "How many operations have failed",
        OpenConnections "open_connections" "Open connections" "How many connections are open at the same time",
        FailedConnections "failed_connections" "Failed connections" "How many connections could not be opened, or were lost",
    }
}

words! {
    ProblemKind {
        Problem "problem" "Problem" "A person has confirmed the verdict: the product, the suite, its tests or the environment must be fixed",
        Rerun "rerun" "Needs rerun" "The result is not reliable, the tests must run again. PerfTracker closes it after a newer job where they pass",
    }
}

words! {
    // The status of a problem. A verdict has the one of its problem. Without a problem nobody has confirmed the verdict yet
    Confirmation {
        Open "open" "Open" "It waits: the problem is not fixed, or the tests have not run again",
        Closed "closed" "Closed" "It is fixed, or the tests have passed. If the next job has it again, somebody has to confirm it again",
        Ignored "ignored" "Ignored" "It is not a problem, the result is fine. It is not in the list of the problems, and the next jobs with it do not wait for a person",
    }
}

impl Verdict {
    /// How `answers` of the API names it
    pub const fn letter(self) -> char {
        match self {
            Verdict::Disproved => 'd',
            Verdict::NotValid => 'n',
            Verdict::Unsure => 'u',
            Verdict::Proved => 'p',
            Verdict::NotMeasured => 'm',
            Verdict::NoAnswer => 'e',
        }
    }
    pub fn of(letter: char) -> Option<Self> {
        Verdict::ALL.into_iter().find(|v| v.letter() == letter)
    }
}

impl Measure {
    /// The words in the names of the tests that mean it
    pub const fn names(self) -> &'static [&'static str] {
        match self {
            Measure::Rate => &["rate", "throughput"],
            Measure::Latency => &["latency", "time", "duration"],
            Measure::Errors => &["errors", "failures"],
            Measure::OpenConnections => &["open connections", "connections"],
            Measure::FailedConnections => &["failed connections"],
        }
    }
    const fn less_better(self) -> bool {
        matches!(self, Measure::Latency | Measure::Errors | Measure::FailedConnections)
    }
    pub fn of(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        Measure::ALL.into_iter().find(|m| m.names().contains(&name.as_str()))
    }
}

/// The types of the lists, and how a value of a list is published
macro_rules! word_types {
    ($($(#[$meta:meta])* $name:ident of $list:ident $kind:literal { $($(#[$field_meta:meta])* $field:ident: $type:ty = $value:expr,)* })*) => {
        $(
            #[derive(Serialize, JsonSchema)]
            $(#[$meta])*
            #[serde(deny_unknown_fields)]
            pub struct $name {
                /// The GTS identifier
                id: String,
                /// How the uploads and the API name it
                #[schemars(regex(pattern = "^[a-z][a-z_]*$"))]
                code: &'static str,
                /// How the pages name it
                title: &'static str,
                /// What it means
                description: &'static str,
                $($(#[$field_meta])* $field: $type,)*
            }
            impl Contract for $name {
                const ID: &'static str = concat!("gts.pt.perftracker.core.", $kind, ".v0~");
            }
            impl From<$list> for $name {
                fn from(value: $list) -> Self {
                    let Word { code, title, about } = value.word();
                    let id = format!("{}pt.perftracker.{}.{code}.v0", Self::ID, $kind);
                    $name { id, code, title, description: about, $($field: $value(value),)* }
                }
            }
        )*
        /// All values of the lists, for the registry
        pub fn instances() -> Vec<Value> {
            let mut ret = vec![];
            $(ret.extend($list::ALL.map(|v| serde_json::to_value($name::from(v)).expect("a word")));)*
            ret
        }
    };
}

word_types! {
    /// What a run says about an expectation, or about a check of a job
    #[schemars(title = "Verdict")]
    VerdictType of Verdict "verdict" {
        /// How the answers of the API name it: `answers` of a test has a letter for each check
        #[schemars(regex(pattern = "^[a-z]$"))]
        letter: String = |v: Verdict| v.letter().to_string(),
        /// 0 is the worst one. A group of tests has the worst verdict of its tests
        rank: usize = |v| v as usize,
    }
    /// A question that every job answers. The checks have the same order on all pages
    #[schemars(title = "Check")]
    CheckType of Check "check" {
        /// Its place in `answers`. The `reason` of a problem has it too
        number: usize = |v| v as usize,
    }
    /// What a chart shows. The name of a test ends with it: 'Create an order, latency'
    #[schemars(title = "Measure")]
    MeasureType of Measure "measure" {
        /// The words in the names of the tests that mean it
        #[schemars(length(min = 1))]
        names: &'static [&'static str] = Measure::names,
        /// Is a lower value better?
        less_better: bool = Measure::less_better,
    }
    /// What has to be done about a verdict. It is the `kind` of a problem
    #[schemars(title = "Kind of a problem")]
    ProblemKindType of ProblemKind "problem_kind" {}
    /// What a person says about a verdict, next to the verdict itself. It is the `status` of a problem
    #[schemars(title = "Confirmation")]
    ConfirmationType of Confirmation "confirmation" {}
}

// Problems ###

/// A result of a test that a problem is about
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProblemTest {
    /// The number of the job
    pub job: i32,
    #[schemars(length(max = 128))]
    pub group: String,
    /// The name of the test
    #[schemars(length(max = 512))]
    pub tag: String,
    /// The expectation that it is about: the number of its check and its name, '4:expected'. Only the number is the whole check, and
    /// nothing is the whole chart
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 256))]
    pub reason: Option<String>,
}

/// A confirmed verdict, or a request to run some tests again. `GET /api/v1.0/{project}/problem/{id}` returns it
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Problem")]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub id: i32,
    /// The number of the project
    pub project: i32,
    pub kind: ProblemKind,
    /// A request to run again is never 'ignored'
    pub status: Confirmation,
    #[schemars(length(max = 512))]
    pub title: String,
    /// Markdown
    pub description: String,
    /// Addresses in the issue trackers
    pub links: Vec<String>,
    /// Who has made it
    pub author: String,
    #[schemars(extend("format" = "date-time"))]
    pub created: String,
    #[schemars(extend("format" = "date-time"))]
    pub updated: String,
    /// The results that it is about, the newest job first
    pub tests: Vec<ProblemTest>,
}

impl Contract for Problem {
    const ID: &'static str = "gts.pt.perftracker.core.problem.v0~";
}

// Uploads ###

/// The limits that the tests ran with. Each suite has its own profiles
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Profile")]
pub struct Profile {
    /// The runs with different profiles are not compared
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub name: String,
    /// The limits in words: '2 vCPU and 8 GB'
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 512))]
    pub about: String,
}
upload!(Profile, "gts.pt.perftracker.core.profile.v0~", None, "{'name': 'small', 'about': '2 vCPU and 8 GB'}");

/// How the instances of a component work together
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// One instance
    #[default]
    Single,
    /// Equal instances that do not know each other, behind a balancer
    Replicated,
    /// One instance takes the writes, the others copy it and can answer reads
    PrimaryReplica,
    /// The instances agree with each other, and each of them takes writes
    Cluster,
    /// Each instance, or each group of them, has a part of the data
    Sharded,
}

impl Mode {
    pub const fn title(self) -> &'static str {
        match self {
            Mode::Single => "single",
            Mode::Replicated => "replicated",
            Mode::PrimaryReplica => "primary and replicas",
            Mode::Cluster => "cluster",
            Mode::Sharded => "sharded",
        }
    }
}

fn one() -> u32 {
    1
}

const UUID: &str = "^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$";

/// A part of the tested product, or the load client
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Component {
    /// What it does: 'server', 'database', 'cache', 'balancer', 'client'. A deployment has each role once
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub role: String,
    /// The software: 'PostgreSQL'
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 128))]
    pub name: String,
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 128))]
    pub version: String,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Mode>")]
    pub mode: Mode,
    /// How many instances run, with the replicas and the shards
    #[serde(default = "one")]
    #[schemars(range(min = 1, max = 100_000))]
    pub instances: u32,
    /// Somebody else runs it, a service of a cloud for example. The suite does not know its limits and its configuration
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<bool>")]
    pub managed: bool,
    /// The uuids of the nodes of the environment that it runs on
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<String>>", length(max = 256), inner(regex(pattern = UUID)))]
    pub nodes: Vec<String>,
    /// The roles that it sends its requests to
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<String>>", length(max = 64), inner(length(min = 1, max = 64)))]
    pub uses: Vec<String>,
    /// More about it in words: 'synchronous replication, 2 availability zones'
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 512))]
    pub about: String,
}

/// How the tested product is laid out: its parts, how many of each run, and where
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Deployment")]
pub struct Deployment {
    /// 'single-node', '3 servers and a database cluster'. The runs with different deployments are not compared
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub name: String,
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 512))]
    pub about: String,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<Component>>", length(max = 64))]
    pub components: Vec<Component>,
}
upload!(
    Deployment,
    "gts.pt.perftracker.core.deployment.v0~",
    None,
    "{'name': 'single-node', 'components': [{'role': 'server', 'uses': ['database']}, {'role': 'database', 'name': 'PostgreSQL', \
     'version': '16.4', 'mode': 'primary_replica', 'instances': 3}]}"
);

impl Deployment {
    /// What the schema can't say
    pub fn problem(&self) -> Option<String> {
        let mut roles = std::collections::BTreeSet::new();
        if let Some(twice) = self.components.iter().find(|c| !roles.insert(c.role.as_str())) {
            return Some(format!("the role '{}' is there twice", twice.role));
        }
        let unknown = self.components.iter().flat_map(|c| c.uses.iter().map(move |u| (c, u))).find(|(_, u)| !roles.contains(u.as_str()));
        unknown.map(|(c, role)| format!("'{}' uses '{role}', but there is no component with this role", c.role))
    }
}

/// The limits of a container in one of the profiles of a suite. No limit: the container can use everything
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContainerLimits {
    /// 'server', 'database'
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub cpus: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub memory_gb: Option<f64>,
    /// For the reads and for the writes each
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub disk_iops: Option<f64>,
    /// For the reads, if the writes have another limit. Then there is no `disk_iops`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub disk_read_iops: Option<f64>,
    /// For the writes, if the reads have another limit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub disk_write_iops: Option<f64>,
    /// 10^6 bytes per second, for the reads and for the writes each
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub disk_mbps: Option<f64>,
    /// Somebody else starts it, not the suite
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "std::ops::Not::not")]
    #[schemars(with = "Option<bool>")]
    pub external: bool,
}

/// A profile of the limits that a suite can run with
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KnownProfile {
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub name: String,
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 512))]
    pub about: String,
    /// The suite runs with it if nobody selects another one
    #[serde(default, rename = "default", deserialize_with = "or_default")]
    #[schemars(with = "Option<bool>")]
    pub is_default: bool,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<ContainerLimits>>", length(max = 64))]
    pub containers: Vec<ContainerLimits>,
}

/// An option of the command line of a suite
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CommandOption {
    /// '-n, --number'
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 128), regex(pattern = r"\S"))]
    pub flags: String,
    /// The name of its value: 'NUMBER'. A flag has no value
    #[serde(default, deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    #[schemars(with = "Option<String>", length(max = 64))]
    pub value: String,
    /// The value without the option. A secret must not be here: the suite sends '***' instead
    #[serde(default, rename = "default", deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    #[schemars(with = "Option<String>", length(max = 512))]
    pub default_value: String,
    /// All values that it can have, if the suite has a list of them
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Option<Vec<String>>", length(max = 100), inner(length(max = 512)))]
    pub choices: Vec<String>,
    #[serde(default, deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    #[schemars(with = "Option<String>", length(max = 2048))]
    pub help: String,
    /// The part of the help that it is in: 'PerfTracker options'
    #[serde(default, deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    #[schemars(with = "Option<String>", length(max = 64))]
    pub group: String,
}

/// What a suite is, and everything that it can run with. A job has the one of its suite at the time of the run
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Suite")]
pub struct SuiteInfo {
    /// What the suite tests, in words
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 4096))]
    pub description: String,
    /// The page with the source code of the suite
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 1024), regex(pattern = r"^(https?://\S+)?$"))]
    pub source_url: String,
    /// The options of its command line
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<CommandOption>>", length(max = 300))]
    pub options: Vec<CommandOption>,
    /// All profiles of the limits that it has. A job has the name of the one that it ran with
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<KnownProfile>>", length(max = 64))]
    pub profiles: Vec<KnownProfile>,
    /// All deployments of the product that it can test
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<Deployment>>", length(max = 64))]
    pub deployments: Vec<Deployment>,
}
upload!(
    SuiteInfo,
    "gts.pt.perftracker.core.suite.v0~",
    None,
    "{'description': 'Tests of the shop', 'source_url': 'https://git.example.com/shop', 'options': [{'flags': '--batch', 'default': '100'}], \
     'profiles': [{'name': 'small', 'containers': [{'name': 'server', 'cpus': 2}]}], 'deployments': [{'name': 'single-node'}]}"
);

/// A text, a number or a flag, as a text
fn scalar<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s.trim().to_owned(),
        Value::Null => String::new(),
        Value::Bool(b) => if b { "true" } else { "false" }.to_owned(),
        other => other.to_string(),
    })
}

/// A setting of a configuration
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Setting {
    /// 'shared_buffers'. The settings of a file with sections have the names of the sections before: 'server.http.port'
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 256), regex(pattern = r"\S"))]
    pub name: String,
    /// A secret must not be here: the suite sends '***' instead
    #[serde(default, deserialize_with = "scalar")]
    #[schemars(with = "Value", extend("type" = ["string", "number", "boolean", "null"], "maxLength" = 4096))]
    pub value: String,
    /// 'MB', '8kB', 'ms'
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 32))]
    pub unit: String,
    /// true if it is the value that the software has without any configuration, false if somebody has set it
    #[serde(default, rename = "default", skip_serializing_if = "Option::is_none")]
    pub is_default: Option<bool>,
    /// Where the value comes from: 'configuration file', 'command line', 'environment variable'
    #[serde(default, deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    #[schemars(with = "Option<String>", length(max = 128))]
    pub origin: String,
}

/// The settings that a component ran with. A component can have several: its file, its command line, its kernel
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Configuration")]
pub struct Config {
    /// The role of the component in the deployment: 'database'
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub component: String,
    /// 'PostgreSQL settings', 'server.yaml', 'Container'. A component has each name once
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 128), regex(pattern = r"\S"))]
    pub name: String,
    /// How the suite has read it: 'pg_settings', 'docker inspect', the path of a file
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 256))]
    pub source: String,
    /// The uuid of the node of the environment that it was read from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = UUID))]
    pub node: Option<String>,
    /// The uuid of the artifact with the whole file
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = UUID))]
    pub file: Option<String>,
    #[schemars(length(max = 5000))]
    pub settings: Vec<Setting>,
}
upload!(
    Config,
    "gts.pt.perftracker.core.config.v0~",
    None,
    "{'component': 'database', 'name': 'PostgreSQL settings', 'source': 'pg_settings', 'settings': [{'name': 'shared_buffers', \
     'value': '16384', 'unit': '8kB', 'default': false}]}"
);

/// At most so many configurations in a job
pub const MAX_CONFIGS: usize = 64;

/// What a suite expects from a test. The derived types say how it is written
#[derive(JsonSchema)]
#[schemars(title = "Expectation")]
pub struct Expectation {}

impl Contract for Expectation {
    const ID: &'static str = "gts.pt.perftracker.core.expectation.v0~";
}

const EXPECTATION: Option<&str> = Some(Expectation::ID);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Op {
    #[serde(rename = "<")]
    Less,
    #[serde(rename = "<=")]
    AtMost,
    #[serde(rename = ">")]
    More,
    #[serde(rename = ">=")]
    AtLeast,
    #[serde(rename = "=")]
    Equal,
}

impl Op {
    pub fn text(self) -> &'static str {
        match self {
            Op::Less => "<",
            Op::AtMost => "<=",
            Op::More => ">",
            Op::AtLeast => ">=",
            Op::Equal => "=",
        }
    }
    /// A big value is the wrong one
    pub fn is_upper(self) -> bool {
        matches!(self, Op::Less | Op::AtMost)
    }
    pub fn is_lower(self) -> bool {
        matches!(self, Op::More | Op::AtLeast)
    }
}

/// What the suite expects from the load of the tested system during a test, and what the run has said about it
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Expectation of a load", extend("anyOf" = json!([
    // Only a measured value can be proved or disproved. The registry refuses `if` in a type with a parent
    {"properties": {"verdict": {"enum": ["not_measured", null]}}},
    {"properties": {"value": {"type": "number"}}, "required": ["value"]}
])))]
pub struct LoadExpectation {
    /// The panel and the series: 'Disk requests: database: reads'
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 200), regex(pattern = r"\S"))]
    pub what: String,
    pub op: Op,
    /// In the unit of the series
    pub bound: Number,
    /// The unit of the bound and of the value
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 40))]
    pub unit: String,
    /// The reason. If the expectation is disproved, it says what is wrong in the model of the author
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 500))]
    pub because: String,
    /// Is it about the test itself, not about the product? A test with a disproved guard is not valid
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<bool>")]
    pub guard: bool,
    /// Only for a guard: if it is disproved, the test is still valid, and the answer is unsure. For example, a container is at
    /// its limit while the computer around it has much left
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "std::ops::Not::not")]
    #[schemars(with = "Option<bool>")]
    pub unsure: bool,
    /// What was measured, null if nothing was
    #[serde(default)]
    pub value: Option<Number>,
    /// The `code` of a verdict
    #[serde(default = "not_measured", deserialize_with = "verdict")]
    #[schemars(with = "Option<String>", extend("enum" = json!(["proved", "disproved", "not_measured", null])))]
    pub verdict: Verdict,
}
upload!(
    LoadExpectation,
    "gts.pt.perftracker.core.expectation.v0~pt.perftracker.expectation.load.v0~",
    EXPECTATION,
    "{'what': 'CPU: client', 'op': '<', 'bound': 70}, op is one of < <= > >= =, and a proved or disproved one has the measured 'value'"
);

impl LoadExpectation {
    /// A disproved guard that makes the test not valid
    pub fn is_not_valid(&self) -> bool {
        self.guard && !self.unsure && self.verdict == Verdict::Disproved
    }
    /// A disproved guard that only makes the answer unsure
    pub fn is_doubt(&self) -> bool {
        self.guard && self.unsure && self.verdict == Verdict::Disproved
    }
}

fn not_measured() -> Verdict {
    Verdict::NotMeasured
}

fn verdict<'de, D: Deserializer<'de>>(d: D) -> Result<Verdict, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or(Verdict::NotMeasured))
}

/// How the values of a chart should change along its X axis, or the level that they must keep
// The growth is empty if the suite expects nothing
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Expectation of a shape or a level")]
pub struct Expected {
    /// A shape: flat, linear-growing or linear-stick (flat, then linear). A level: zero, below-X or above-X
    #[schemars(length(max = 64), regex(pattern = r"^(flat|linear-growing|linear-stick|zero|(below|above)-(-?[0-9]+(\.[0-9]+)?))$"))]
    pub growth: String,
    /// How far from the expected value a point can be, in %
    #[serde(default)]
    #[schemars(range(min = 0, max = 1000))]
    pub threshold: Option<f64>,
    /// Is a point that is better than expected a problem too?
    #[serde(default, deserialize_with = "or_default", skip_serializing_if = "std::ops::Not::not")]
    #[schemars(with = "Option<bool>")]
    pub strict: bool,
    /// How many points of a line can be out of the zone, in %. 0 is to report every point out of it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 100))]
    pub tolerance: Option<f64>,
    /// The worst result that is still fine, in the units of the test. The zone is made of the points of the chart itself, so
    /// without a limit a result can be as expected and very slow
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}
upload!(
    Expected,
    "gts.pt.perftracker.core.expectation.v0~pt.perftracker.expectation.growth.v0~",
    EXPECTATION,
    "{'growth': 'flat', 'threshold': 20}, where the growth is flat, linear-growing, linear-stick, zero, below-X or above-X"
);

/// Each of up to `until` workers gives at least this part of a single one
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scaling {
    /// The number of workers
    #[schemars(range(min = 1, max = 1e12))]
    pub until: f64,
    /// 0.5 is a half of a single worker
    #[schemars(range(max = 1000), extend("exclusiveMinimum" = 0))]
    pub efficiency: f64,
}

/// So many connections must stay open without a failed one
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// The number of connections
    #[schemars(range(min = 1, max = 1e12))]
    pub hold: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    Data,
    Workers,
    Connections,
}

/// The reasons, by the name of the rule
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reasons {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(max = 500))]
    pub slower: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(max = 500))]
    pub scaling: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(max = 500))]
    pub connections: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(max = 500))]
    pub errors_allowed: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(length(max = 500))]
    pub variation: String,
}

/// What the suite expects in numbers that do not depend on the points of the chart
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Expectations in numbers")]
#[serde(deny_unknown_fields)]
pub struct TestRules {
    /// By how many % a request may be slower than at the start, by the place on the X axis: {"1000000": 130}
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend(
        "minProperties" = 1,
        "maxProperties" = 20,
        "propertyNames" = json!({"pattern": r"^([0-9]*[1-9][0-9]*(\.[0-9]*)?|[0-9]*\.[0-9]*[1-9][0-9]*)([eE][+-]?[0-9]{1,2})?$"}),
        "additionalProperties" = json!({"type": "number", "minimum": 0, "maximum": 1_000_000})
    ))]
    pub slower: Option<BTreeMap<String, Number>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaling: Option<Scaling>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections: Option<Hold>,
    /// In % of the requests
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 100))]
    pub errors_allowed: Option<f64>,
    /// By how many % a typical result may be away from the trend of its line
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(max = 1000), extend("exclusiveMinimum" = 0))]
    pub variation: Option<f64>,
    /// What the X axis is about, if its unit does not tell it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimension: Option<Dimension>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<Reasons>,
}
upload!(
    TestRules,
    "gts.pt.perftracker.core.expectation.v0~pt.perftracker.expectation.rules.v0~",
    EXPECTATION,
    "{'slower': {'500000': 60, '1000000': 130}, 'scaling': {'until': 8, 'efficiency': 0.5}, 'connections': {'hold': 50000}, \
     'errors_allowed': 0.01, 'variation': 15, 'dimension': 'workers', 'because': {'slower': 'the index gets deeper'}}, all of them are optional"
);

/// How many times better than one worker so many of them must be: {"8": 4}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(extend(
    "maxProperties" = 100,
    "propertyNames" = json!({"pattern": "^([2-9]|[1-9][0-9]{1,8})$"}),
    "additionalProperties" = json!({"type": "number", "exclusiveMinimum": 0, "maximum": 1_000_000})
))]
pub struct Speedup(pub BTreeMap<String, Number>);
upload!(Speedup, "{'8': 4, '64': 12}: numbers of workers from 2, and how many times better than one worker");

/// The load that is still quiet
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QuietLimit {
    /// In cores
    #[schemars(range(min = 0))]
    pub cpu: f64,
    /// In bytes per second
    #[schemars(range(min = 0))]
    pub disk: f64,
}

/// What the environment did before the test
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackgroundLoad {
    /// Null if it was not measured
    #[serde(default)]
    pub quiet: Option<bool>,
    /// How long the suite has waited, in seconds
    #[serde(default)]
    #[schemars(range(min = 0, max = 1e12))]
    pub wait: Option<f64>,
    /// The test before
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<String>", length(max = 512))]
    pub after: String,
    #[serde(default)]
    pub limit: Option<QuietLimit>,
    /// [seconds since the test before, CPU cores, bytes per second of the disk]
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<Vec<[f64; 3]>>", length(max = 200), extend(
        "items" = json!({"type": "array", "items": {"type": "number", "minimum": 0}, "minItems": 3, "maxItems": 3})
    ))]
    pub samples: Vec<[Number; 3]>,
}
upload!(
    BackgroundLoad,
    "{'quiet': true, 'wait': 0.8, 'after': 'Create an order', 'limit': {'cpu': 0.3, 'disk': 5000000}, 'samples': [[0, 1.5, 40000000]]}, \
     where a sample is [seconds, CPU cores, bytes per second of the disk]"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Solid,
    Dashed,
    Dotted,
}

/// How the page draws the line. A newer client can send more fields, they are ignored
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Style {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shading: Option<bool>,
    // The page puts a color into a style, so nothing else is allowed
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub shading_color: Option<String>,
    /// In %
    #[serde(default, deserialize_with = "whole", skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 100))]
    pub shading_transparency: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub background: Option<String>,
    /// In %
    #[serde(default, deserialize_with = "whole", skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0, max = 100))]
    pub background_transparency: Option<u8>,
}
upload!(
    Style,
    "{'line': 'dashed', 'shading': false, 'shading_color': '#1767ab', 'shading_transparency': 50}, where the line is solid, dashed or dotted"
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Size {
    Number(Number),
    Text(
        #[serde(deserialize_with = "text")]
        #[schemars(length(max = 64), regex(pattern = r"\S"))]
        String,
    ),
}

/// A size
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VolumeValue {
    /// Of what
    #[serde(deserialize_with = "text")]
    #[schemars(length(max = 64), regex(pattern = r"\S"))]
    pub name: String,
    pub value: Size,
    /// The unit
    #[serde(default, deserialize_with = "text")]
    #[schemars(with = "Option<String>", length(max = 64))]
    pub unit: String,
}

/// The size of the data in the product, as the suite has measured it
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Volume {
    /// With a time zone, by default now
    #[serde(default)]
    #[schemars(extend("format" = "date-time"))]
    pub at: Option<String>,
    #[schemars(length(min = 1, max = 32))]
    pub values: Vec<VolumeValue>,
}
upload!(
    Volume,
    "{'at': '2026-01-31T10:00:00+00:00', 'values': [{'name': 'Database size', 'value': 1.5, 'unit': 'GB'}]}, with at most 32 values"
);

/// The lines of a chart
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlannedTest {
    /// The tag of the tests
    #[schemars(length(min = 1))]
    pub tag: String,
    /// Their group
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<String>")]
    pub group: String,
    /// Their categories
    pub categories: Vec<String>,
}
upload!(PlannedTest, "{'tag': 'Create an order, latency', 'group': 'orders', 'categories': ['1', '8']}");

// Export ###

/// metrics.native
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportedRun {
    /// The name of the run
    pub run: String,
    /// Unix time
    pub begin: i64,
    /// Unix time
    pub end: i64,
}

/// A log or another file
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportedFile {
    /// In the zip file
    pub path: String,
    #[schemars(extend("enum" = ["client_logs", "server_logs", "files"]))]
    pub part: String,
    pub uuid: String,
    pub filename: String,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<String>")]
    pub description: String,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<String>")]
    pub mime: String,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<String>")]
    pub kind: String,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<bool>")]
    pub inline: bool,
    #[serde(default, deserialize_with = "or_default")]
    #[schemars(with = "Option<bool>")]
    pub compression: bool,
    #[serde(default)]
    pub ttl_days: Option<i64>,
    /// The uuids of the job, the tests and the nodes that have it
    pub links: Vec<String>,
}

/// manifest.json of an exported job: what the file has
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "Export of a job")]
pub struct Manifest {
    #[schemars(extend("const" = export::FORMAT))]
    pub format: String,
    /// An older server refuses a newer version
    #[schemars(range(min = 1))]
    pub version: i64,
    /// The version of the server that has made it
    #[serde(default)]
    pub server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String", extend("format" = "date-time"))]
    pub exported: Option<String>,
    /// The number of the job there
    #[serde(default)]
    pub job: i64,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    #[schemars(extend("items" = json!({"type": "string", "enum": export::PARTS})))]
    pub parts: Vec<String>,
    /// Is there output.jsonl?
    #[serde(default)]
    pub output: bool,
    /// metrics.native. Null if there are none
    #[serde(default)]
    pub metrics: Option<ExportedRun>,
    /// The files of the dashboards
    #[serde(default)]
    pub dashboards: Vec<String>,
    /// The logs and the other files
    #[serde(default)]
    pub files: Vec<ExportedFile>,
}
upload!(
    Manifest,
    "gts.pt.perftracker.core.job_export.v0~",
    None,
    "{'format': 'perftracker-job', 'version': 1, 'parts': ['results'], 'files': []}"
);

#[cfg(test)]
mod tests {
    use super::*;

    fn j(value: Value) -> J {
        J::from(&value)
    }

    /// What was stored can be read again, and says the same
    #[track_caller]
    fn same<T: Upload + PartialEq + std::fmt::Debug>(value: Value) -> T {
        let ret: T = stored(&value).unwrap();
        assert_eq!(serde_json::to_value(&ret).unwrap(), value);
        assert_eq!(read::<T>("t", &j(value)).unwrap(), ret);
        ret
    }

    /// From the database of 1.0.0-alpha.21, before these types
    #[test]
    fn stored_before() {
        assert_eq!(same::<Profile>(json!({"name": "small", "about": ""})).name, "small");
        let list = json!([
            {"what": "CPU: client", "op": "<", "bound": 70, "unit": "%", "because": "", "guard": true, "value": 12, "verdict": "proved"},
            {"what": "Disk: reads", "op": "<=", "bound": 500.5, "unit": "", "because": "the cache", "guard": false, "value": 700, "verdict": "disproved"},
            {"what": "Locks", "op": "=", "bound": 0, "unit": "", "because": "", "guard": false, "value": null, "verdict": "not_measured"}
        ]);
        let verdicts: Vec<_> = list.as_array().unwrap().iter().map(|e| same::<LoadExpectation>(e.clone()).verdict).collect();
        assert_eq!(verdicts, [Verdict::Proved, Verdict::Disproved, Verdict::NotMeasured]);
        let rules: TestRules = same(json!({"slower": {"1000000": 130, "500000": 60.5}, "scaling": {"until": 8.0, "efficiency": 0.5},
            "connections": {"hold": 50000.0}, "errors_allowed": 0.0, "dimension": "workers", "because": {"slower": "the index gets deeper"}}));
        assert_eq!((rules.dimension, rules.slower.map(|s| s.len())), (Some(Dimension::Workers), Some(2)));
    }

    /// The same for the parts of a test and of a job
    #[test]
    fn stored_parts_before() {
        same::<Speedup>(json!({"2": 1.5, "8": 4}));
        same::<BackgroundLoad>(json!({"quiet": null, "wait": null, "after": "", "limit": null, "samples": []}));
        let background_load: BackgroundLoad =
            same(json!({"quiet": true, "wait": 5.0, "after": " a ", "limit": {"cpu": 1.0, "disk": 2.5}, "samples": [[0, 1, 2.5]]}));
        assert_eq!(background_load.samples[0].each_ref().map(ToString::to_string), ["0", "1", "2.5"]);
        same::<Style>(json!({"line": "dashed", "shading": false, "shading_color": "#1767AB", "shading_transparency": 0,
            "background": "#000000", "background_transparency": 100}));
        same::<Volume>(json!({"at": "2024-04-30T08:00:00+00:00", "values": [{"name": "Tasks", "value": 5, "unit": ""},
            {"name": "Size", "value": 5.0, "unit": "GB"}, {"name": "Version", "value": "18", "unit": ""}]}));
        same::<PlannedTest>(json!({"tag": " a ", "group": "", "categories": ["", " 1 "]}));
    }

    #[test]
    fn whole_numbers() {
        let style = |v: Value| read::<Style>("t", &j(json!({"shading_transparency": v}))).ok().map(|s| s.shading_transparency);
        assert_eq!(
            [json!(50.0), json!(0), json!(100), json!(null)].map(style),
            [Some(Some(50)), Some(Some(0)), Some(Some(100)), Some(None)]
        );
        assert_eq!([json!(50.5), json!(-1), json!(101), json!(256), json!("5")].map(style), [None; 5]);
    }

    /// Somebody can change a row in the admin site. One wrong item does not hide the other ones
    #[test]
    fn stored_by_hand() {
        let good = json!({"what": "a", "op": "<", "bound": 1});
        let list = json!([good, {"what": "a"}, 5, null, good]);
        assert_eq!(stored_list::<LoadExpectation>(Some(&list)).count(), 2);
        assert_eq!(stored_list::<LoadExpectation>(Some(&json!({"a": 1}))).count(), 0);
        assert_eq!(stored_list::<LoadExpectation>(None).count(), 0);
        assert_eq!(stored::<TestRules>(&json!({"slower": 5})), None);
    }

    #[test]
    fn numbers_stay_as_they_are() {
        // A whole number does not get a point, and a number that no f64 can hold exactly is not changed
        let big = 9_007_199_254_740_993_i64;
        let load = read::<LoadExpectation>("t", &j(json!({"what": "a", "op": ">", "bound": 70, "value": big}))).unwrap();
        assert_eq!((load.bound.to_string(), load.value.unwrap().to_string()), ("70".to_owned(), big.to_string()));
        for wrong in [f64::NAN, f64::INFINITY] {
            let inside = crate::obj! {"what" => "a", "op" => "<", "bound" => 1, "value" => wrong};
            assert!(read::<LoadExpectation>("t", &inside).is_err(), "{wrong}");
            let deep = crate::obj! {"scaling" => crate::obj! {"until" => wrong, "efficiency" => 1}};
            assert!(read::<TestRules>("t", &deep).is_err(), "{wrong}");
        }
    }

    #[test]
    fn optional_fields() {
        let short: Expected = read("t", &j(json!({"growth": "flat", "strict": null}))).unwrap();
        assert_eq!(serde_json::to_value(&short).unwrap(), json!({"growth": "flat", "threshold": null}));
        let full = json!({"growth": "below-5", "threshold": 1.5, "strict": true, "tolerance": 0.0, "limit": -1.0});
        same::<Expected>(full);
        assert_eq!(serde_json::to_value(TestRules::default()).unwrap(), json!({}));
    }

    /// The published values never change: uploads, stored rows and other programs have them
    #[test]
    fn published_words() {
        let codes = |list: &[Word]| list.iter().map(|w| w.code).collect::<Vec<_>>().join(" ");
        assert_eq!(codes(&Verdict::ALL.map(Verdict::word)), "disproved not_valid unsure proved not_measured no_answer");
        assert_eq!(
            codes(&Check::ALL.map(Check::word)),
            "environment background_load client errors volume workers connections noise custom"
        );
        assert_eq!(codes(&Measure::ALL.map(Measure::word)), "rate latency errors open_connections failed_connections");
        assert_eq!(codes(&ProblemKind::ALL.map(ProblemKind::word)), "problem rerun");
        assert_eq!(codes(&Confirmation::ALL.map(Confirmation::word)), "open closed ignored");
        for v in Verdict::ALL {
            assert_eq!((Verdict::of(v.letter()), serde_json::to_value(v).unwrap()), (Some(v), json!(v.word().code)));
        }
        assert_eq!(Verdict::of('-'), None);
        let all: Vec<_> = Measure::ALL.iter().flat_map(|m| m.names()).collect();
        assert!(all.iter().all(|n| Measure::of(&n.to_uppercase()).is_some_and(|m| m.names().contains(n))));
        for op in [Op::Less, Op::AtMost, Op::More, Op::AtLeast, Op::Equal] {
            assert_eq!(serde_json::to_value(op).unwrap(), op.text());
        }
    }
}
