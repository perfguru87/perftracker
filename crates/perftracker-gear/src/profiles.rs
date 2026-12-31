//! The three profiles of a job. A change in any of them can change the results, so a comparison shows what differs:
//!
//! - the environment: the profile of the limits, and the computers, the virtual machines and the containers with what they have
//! - the deployment: the parts of the product, how many instances of each run, in which mode, and on which nodes
//! - the configuration: the settings of each part, as the suite has read them from the running software or from its files
//!
//! The environment is in `env_profile` of the job and in its nodes, the deployment is in `deployment` of the job, and each
//! configuration is a row of `job_config`: it can have thousands of settings, and the lists of the jobs must not load them.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use sea_orm::{ColumnTrait, Order};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::contract::{self, Config, Deployment, Setting};
use crate::db::{Q, Set, all_of};
use crate::dbtypes::Uuid;
use crate::entity::job_config::{ActiveModel, Column, Entity, Model};
use crate::entity::{env_node, env_node_type, job};
use crate::error::Res;
use crate::py::J;
use crate::{env_node as env, job as jobs, results};

/// A section of a comparison shows at most so many differences, and says how many more there are
const MAX_ROWS: usize = 300;

/// The same settings have the same one: the order, and where a value comes from, do not count
pub fn fingerprint(settings: &[Setting]) -> String {
    let mut lines: Vec<String> = settings.iter().map(|s| format!("{}\u{0}{}\u{0}{}\n", s.name, s.value, s.unit)).collect();
    lines.sort_unstable();
    let mut hash = Sha256::new();
    lines.iter().for_each(|line| hash.update(line.as_bytes()));
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Replaces the configurations of the job
pub async fn replace<R: DBRunner>(q: Q<'_, R>, job: i32, configs: Vec<Config>) -> Res<()> {
    q.delete::<Entity>(all_of().add(Column::JobId.eq(job))).await?;
    for config in configs {
        let changed = config.settings.iter().filter(|s| s.is_default == Some(false)).count();
        let am = ActiveModel {
            component: Set(config.component),
            name: Set(config.name),
            source: Set(config.source),
            node: Set(config.node.as_deref().and_then(Uuid::try_parse)),
            file: Set(config.file.as_deref().and_then(Uuid::try_parse)),
            fingerprint: Set(fingerprint(&config.settings)),
            total: Set(config.settings.len() as i32),
            changed: Set(changed as i32),
            settings: Set(serde_json::to_value(&config.settings).unwrap_or_default()),
            job_id: Set(job),
            ..Default::default()
        };
        q.insert::<Entity>(am).await?;
    }
    Ok(())
}

pub async fn of_jobs<R: DBRunner>(q: Q<'_, R>, jobs: &[i32]) -> Res<HashMap<i32, Vec<Model>>> {
    let mut ret: HashMap<i32, Vec<Model>> = HashMap::new();
    for part in jobs.chunks(1000) {
        let cond = all_of().add(Column::JobId.is_in(part.iter().copied()));
        for config in q.all::<Entity>(cond, &[(Column::Id, Order::Asc)]).await? {
            ret.entry(config.job_id).or_default().push(config);
        }
    }
    Ok(ret)
}

fn settings_of(config: &Model) -> Vec<Setting> {
    serde_json::from_value(config.settings.clone()).unwrap_or_default()
}

fn config_value(config: &Model, with_settings: bool) -> Value {
    let mut ret = json!({
        "id": config.id, "component": config.component, "name": config.name, "source": config.source,
        "node": config.node.map(|u| u.to_string()), "file": config.file.map(|u| u.to_string()),
        "fingerprint": config.fingerprint, "total": config.total, "changed": config.changed,
        // Does the suite know which settings are the defaults?
        "knows_defaults": config.settings.as_array().is_some_and(|l| l.iter().any(|s| s.get("default").is_some())),
    });
    if with_settings {
        ret["settings"] = config.settings.clone();
    }
    ret
}

/// For the page of a job: what each configuration is, without its settings
pub async fn summary_json<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<J> {
    let configs = of_jobs(q, &[job]).await?.remove(&job).unwrap_or_default();
    Ok(J::from(&Value::Array(configs.iter().map(|c| config_value(c, false)).collect())))
}

/// All configurations of a job with their settings
pub async fn configs_json<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<J> {
    let configs = of_jobs(q, &[job]).await?.remove(&job).unwrap_or_default();
    Ok(J::from(&Value::Array(configs.iter().map(|c| config_value(c, true)).collect())))
}

/// In the form of an upload, for another server
pub async fn upload_json<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<J> {
    let configs = of_jobs(q, &[job]).await?.remove(&job).unwrap_or_default();
    let list = configs.iter().map(|c| {
        let mut config = json!({"component": c.component, "name": c.name, "source": c.source, "settings": c.settings});
        if let Some(node) = c.node {
            config["node"] = node.to_string().into();
        }
        if let Some(file) = c.file {
            config["file"] = file.to_string().into();
        }
        config
    });
    Ok(J::from(&Value::Array(list.collect())))
}

pub fn deployment_of(job: &job::Model) -> Option<Deployment> {
    job.deployment.as_ref().and_then(contract::stored)
}

/// The name of the deployment, empty if the suite has not described one
pub fn deployment_name(stored: Option<&Value>) -> &str {
    stored.and_then(|d| d["name"].as_str()).unwrap_or_default()
}

// The differences ###

/// What a job says about one of its profiles: the facts about its things, in the order to show them
#[derive(Default)]
struct Facts {
    /// false if the job says nothing about this profile at all
    known: bool,
    order: Vec<(String, String)>,
    values: HashMap<(String, String), String>,
    things: HashSet<String>,
}

impl Facts {
    fn thing(&mut self, what: &str) {
        self.known = true;
        self.things.insert(what.to_owned());
    }
    /// An empty value is no fact
    fn add(&mut self, what: &str, field: &str, value: impl Into<String>) {
        let value = value.into();
        self.thing(what);
        if value.trim().is_empty() {
            return;
        }
        let key = (what.to_owned(), field.to_owned());
        if self.values.insert(key.clone(), value.trim().to_owned()).is_none() {
            self.order.push(key);
        }
    }
}

/// `whole`: a job that does not have a thing really has none, a container for example. Otherwise the suite could simply not read
/// it, as a configuration, and nobody knows if it differs
fn differences(jobs: &[Facts], whole: bool) -> Value {
    let mut keys: Vec<&(String, String)> = vec![];
    let mut seen: HashSet<&(String, String)> = HashSet::new();
    let mut things: Vec<&String> = vec![];
    for facts in jobs {
        for key in &facts.order {
            if seen.insert(key) {
                keys.push(key);
            }
            if !things.contains(&&key.0) {
                things.push(&key.0);
            }
        }
    }
    // The facts of one thing are together, as the first job has them
    keys.sort_by_key(|key| things.iter().position(|t| **t == key.0));
    let known: Vec<bool> = jobs.iter().map(|f| f.known).collect();
    let mut rows = vec![];
    let mut total = 0;
    let mut add = |row: Value| {
        total += 1;
        if rows.len() < MAX_ROWS {
            rows.push(row);
        }
    };
    if whole {
        for thing in &things {
            let has: Vec<bool> = jobs.iter().map(|f| f.things.contains(*thing)).collect();
            let knowing = has.iter().zip(&known).filter(|(_, known)| **known);
            if knowing.clone().any(|(has, _)| *has) && knowing.clone().any(|(has, _)| !*has) {
                let values: Vec<Value> =
                    has.iter().zip(&known).map(|(has, known)| if *has && *known { "yes".into() } else { Value::Null }).collect();
                let unknown: Vec<usize> = known.iter().enumerate().filter(|(_, known)| !**known).map(|(n, _)| n).collect();
                add(json!({"what": thing, "field": "", "values": values, "unknown": unknown}));
            }
        }
    }
    for key in keys {
        // None: the job does not know this thing
        let cells: Vec<Option<Option<&String>>> =
            jobs.iter().map(|f| (f.known && f.things.contains(&key.0)).then(|| f.values.get(key))).collect();
        let mut distinct: Vec<Option<&String>> = cells.iter().flatten().copied().collect();
        distinct.sort_unstable();
        distinct.dedup();
        if distinct.len() > 1 {
            let unknown: Vec<usize> = cells.iter().enumerate().filter(|(_, c)| c.is_none()).map(|(n, _)| n).collect();
            let values: Vec<Value> = cells.iter().map(|c| c.flatten().map_or(Value::Null, |v| v.as_str().into())).collect();
            add(json!({"what": key.0, "field": key.1, "values": values, "unknown": unknown}));
        }
    }
    json!({"known": known, "rows": rows, "more": total - rows.len()})
}

fn amount(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

static PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([\w.-]+)=(\[[^\]]*\]|[^,]*)").expect("a pattern"));

/// "profile=small, workers=[1, 8]" is a fact for each name, any other text is one fact
fn params(facts: &mut Facts, what: &str, text: &str) {
    let found: Vec<_> = PARAM.captures_iter(text).collect();
    let rest = PARAM.replace_all(text, "");
    if found.is_empty() || rest.chars().any(|c| c != ',' && !c.is_whitespace()) {
        facts.add(what, "Parameters", text);
        return;
    }
    for param in found {
        facts.add(what, &format!("Parameter: {}", &param[1]), &param[2]);
    }
}

struct Tree<'a> {
    app: &'a App,
    nodes: &'a [env_node::Model],
    types: &'a HashMap<i32, String>,
}

impl Tree<'_> {
    fn kind(&self, node: &env_node::Model) -> &str {
        node.node_type_id.and_then(|id| self.types.get(&id)).map_or("Node", String::as_str)
    }

    /// The names of the nodes for the comparison: {id: 'Host / VM / server'}. A computer and a virtual machine have another
    /// name in every place, so the only one of its kind is named after the kind, and its name is a fact
    fn names(&self) -> BTreeMap<i32, (String, bool)> {
        let mut ret: BTreeMap<i32, (String, bool)> = BTreeMap::new();
        let parents: HashSet<i32> = self.nodes.iter().filter_map(|n| n.parent_id).collect();
        // A parent is always older than its children
        for node in self.nodes {
            let alike = self.nodes.iter().filter(|n| n.parent_id == node.parent_id && self.kind(n) == self.kind(node)).count();
            let by_kind = alike == 1 && (node.parent_id.is_none() || parents.contains(&node.id));
            let own = if by_kind { self.kind(node).to_owned() } else { results::host_name(self.app, node) };
            let name = match node.parent_id.and_then(|p| ret.get(&p)) {
                Some((parent, _)) => format!("{parent} / {own}"),
                None => own,
            };
            ret.insert(node.id, (name, by_kind));
        }
        ret
    }

    fn facts(&self, job: &job::Model) -> Facts {
        let mut facts = Facts::default();
        let profile = jobs::env_profile(job, self.nodes);
        if let Some(name) = profile.get("name").as_str() {
            facts.add("Profile", "Name", name);
            facts.add("Profile", "About", profile.get("about").as_str().unwrap_or_default());
        } else if !self.nodes.is_empty() {
            facts.thing("Profile");
        }
        let names = self.names();
        for node in self.nodes {
            let Some((what, by_kind)) = names.get(&node.id) else { continue };
            facts.thing(what);
            if *by_kind {
                facts.add(what, "Name", results::host_name(self.app, node));
            } else {
                facts.add(what, "Type", self.kind(node));
            }
            facts.add(what, "System", &node.version);
            facts.add(what, "CPUs", node.cpus.filter(|c| *c > 0).map(|c| c.to_string()).unwrap_or_default());
            facts.add(what, "CPU", node.cpus_topology.as_deref().unwrap_or_default());
            facts.add(
                what,
                "RAM",
                node.ram_mb.filter(|r| *r > 0).map(|r| format!("{} GB", amount(f64::from(r) / 1024.0))).unwrap_or_default(),
            );
            facts.add(what, "Disk", node.disk_gb.filter(|d| *d > 0).map(|d| format!("{d} GB")).unwrap_or_default());
            let iops = |l: Option<i32>| l.map(|l| l.to_string()).unwrap_or_default();
            if node.disk_read_iops == node.disk_write_iops {
                facts.add(what, "Disk limit, iops", iops(node.disk_read_iops));
            } else {
                facts.add(what, "Disk limit, read iops", iops(node.disk_read_iops));
                facts.add(what, "Disk limit, write iops", iops(node.disk_write_iops));
            }
            facts.add(what, "Disk limit, MB/sec", node.disk_mbps.map(|l| l.to_string()).unwrap_or_default());
            if let Some(software) = node.software.as_object() {
                for (name, version) in software {
                    let version = version.as_str().map_or_else(|| version.to_string(), str::to_owned);
                    facts.add(what, &format!("Software: {name}"), if version.is_empty() { "yes".into() } else { version });
                }
            }
            // The profile has its own fact
            let text = node.params.as_deref().unwrap_or_default();
            let text = match text.strip_prefix("profile=") {
                Some(rest) if node.parent_id.is_none() => rest.split_once(',').map_or("", |(_, rest)| rest),
                _ => text,
            };
            params(&mut facts, what, text.trim());
        }
        facts
    }
}

fn deployment_facts(job: &job::Model, nodes: &[env_node::Model], names: &BTreeMap<i32, (String, bool)>) -> Facts {
    let mut facts = Facts::default();
    let Some(deployment) = deployment_of(job) else { return facts };
    facts.add("Deployment", "Name", &deployment.name);
    facts.add("Deployment", "About", &deployment.about);
    for c in &deployment.components {
        let what = &c.role;
        facts.thing(what);
        facts.add(what, "Software", &c.name);
        facts.add(what, "Version", &c.version);
        facts.add(what, "Mode", c.mode.title());
        facts.add(what, "Instances", c.instances.to_string());
        facts.add(what, "Managed by somebody else", if c.managed { "yes" } else { "" });
        facts.add(what, "Uses", c.uses.join(", "));
        let mut places: Vec<String> = c
            .nodes
            .iter()
            .map(|uuid| {
                let node = Uuid::try_parse(uuid).and_then(|uuid| nodes.iter().find(|n| n.uuid == uuid));
                node.and_then(|n| names.get(&n.id)).map_or_else(|| "a node that the job does not have".to_owned(), |(name, _)| name.clone())
            })
            .collect();
        places.sort_unstable();
        facts.add(what, "Runs on", places.join(", "));
        facts.add(what, "About", &c.about);
    }
    facts
}

fn config_facts(configs: &[Model], same: &HashSet<(String, String)>) -> Facts {
    let mut facts = Facts::default();
    for config in configs {
        let what = format!("{}: {}", config.component, config.name);
        facts.thing(&what);
        if same.contains(&(config.component.clone(), config.name.clone())) {
            continue;
        }
        for setting in settings_of(config) {
            let value = format!("{} {}", setting.value, setting.unit);
            // An empty value is a value too
            facts.add(&what, &setting.name, if value.trim().is_empty() { "(empty)".to_owned() } else { value });
        }
    }
    facts
}

/// The library measures and checks, so another version of it can change the numbers. A job of an old one does not tell it
fn versions(list: &[job::Model]) -> Option<Value> {
    let known: HashSet<&str> = list.iter().map(|j| j.lib_ver.as_str()).filter(|v| !v.is_empty()).collect();
    (known.len() > 1).then(|| {
        let values: Vec<Value> = list.iter().map(|j| if j.lib_ver.is_empty() { Value::Null } else { j.lib_ver.as_str().into() }).collect();
        let unknown: Vec<usize> = list.iter().enumerate().filter(|(_, j)| j.lib_ver.is_empty()).map(|(n, _)| n).collect();
        json!({"what": "perftracker-lib", "field": "Version", "values": values, "unknown": unknown})
    })
}

/// What differs between the jobs in each of the three profiles. `values` of a row has a value for each job, null where the
/// job does not have it. `unknown` are the numbers of the jobs that say nothing about it
pub async fn compare<R: DBRunner>(app: &App, q: Q<'_, R>, list: &[job::Model]) -> Res<J> {
    let ids: Vec<i32> = list.iter().map(|j| j.id).collect();
    let nodes = env::of_jobs(q, &ids, false).await?;
    let types: HashMap<i32, String> = q.all::<env_node_type::Entity>(all_of(), &[]).await?.into_iter().map(|t| (t.id, t.name)).collect();
    let configs = of_jobs(q, &ids).await?;
    // The configurations that all jobs have with the same settings need no look inside
    let mut prints: HashMap<(String, String), HashSet<&str>> = HashMap::new();
    for config in configs.values().flatten() {
        prints.entry((config.component.clone(), config.name.clone())).or_default().insert(&config.fingerprint);
    }
    let same: HashSet<(String, String)> = prints.into_iter().filter(|(_, prints)| prints.len() == 1).map(|(key, _)| key).collect();

    let (mut environment, mut deployment, mut configuration) = (vec![], vec![], vec![]);
    for job in list {
        let own = nodes.get(&job.id).map_or(&[][..], Vec::as_slice);
        let tree = Tree { app, nodes: own, types: &types };
        environment.push(tree.facts(job));
        deployment.push(deployment_facts(job, own, &tree.names()));
        configuration.push(config_facts(configs.get(&job.id).map_or(&[][..], Vec::as_slice), &same));
    }
    let mut environment = differences(&environment, true);
    if let (Some(row), Some(rows)) = (versions(list), environment["rows"].as_array_mut()) {
        rows.insert(0, row);
    }
    Ok(J::from(&json!({
        "environment": environment,
        "deployment": differences(&deployment, true),
        "configuration": differences(&configuration, false),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(name: &str, value: &str, unit: &str) -> Setting {
        Setting { name: name.into(), value: value.into(), unit: unit.into(), is_default: None, origin: String::new() }
    }

    #[test]
    fn fingerprints() {
        let (a, b) = (setting("a", "1", "MB"), setting("b", "2", ""));
        let print = fingerprint(&[a.clone(), b.clone()]);
        assert_eq!(print.len(), 64);
        assert_eq!(print, fingerprint(&[b.clone(), a.clone()]), "the order does not count");
        let noted = Setting { is_default: Some(false), origin: "command line".into(), ..a.clone() };
        assert_eq!(print, fingerprint(&[noted, b.clone()]), "where a value comes from does not count");
        assert_ne!(print, fingerprint(&[setting("a", "1", "GB"), b.clone()]));
        assert_ne!(print, fingerprint(&[setting("a", "1", ""), setting("MB", "", ""), b]), "the parts of a setting are apart");
    }

    fn facts(list: &[(&str, &str, &str)]) -> Facts {
        let mut ret = Facts { known: true, ..Default::default() };
        list.iter().for_each(|(what, field, value)| ret.add(what, field, *value));
        ret
    }

    #[test]
    fn rows_of_differences() {
        let a = facts(&[("Host", "CPUs", "8"), ("Host", "RAM", "16 GB"), ("server", "RAM", "2 GB")]);
        let b = facts(&[("Host", "CPUs", "8"), ("Host", "RAM", "32 GB"), ("database", "RAM", "4 GB")]);
        let found = differences(&[a, b, Facts::default()], true);
        assert_eq!(found["known"], json!([true, true, false]));
        assert_eq!(
            found["rows"],
            json!([
                {"what": "server", "field": "", "values": ["yes", null, null], "unknown": [2]},
                {"what": "database", "field": "", "values": [null, "yes", null], "unknown": [2]},
                {"what": "Host", "field": "RAM", "values": ["16 GB", "32 GB", null], "unknown": [2]},
            ])
        );
        assert_eq!(found["more"], 0);
    }

    /// A job without a configuration of the database says nothing about it. One that has it without a setting says that it is not set
    #[test]
    fn configurations_that_were_not_read() {
        let a = facts(&[("database: settings", "work_mem", "4 MB"), ("database: settings", "jit", "on")]);
        let b = facts(&[("database: settings", "work_mem", "64 MB")]);
        let c = facts(&[("server: file", "port", "80")]);
        let found = differences(&[a, b, c], false);
        assert_eq!(
            found["rows"],
            json!([
                {"what": "database: settings", "field": "work_mem", "values": ["4 MB", "64 MB", null], "unknown": [2]},
                {"what": "database: settings", "field": "jit", "values": ["on", null, null], "unknown": [2]},
            ])
        );
    }

    #[test]
    fn many_differences() {
        let many = |value: &str| {
            let mut ret = Facts::default();
            (0..MAX_ROWS + 5).for_each(|n| ret.add("x", &n.to_string(), value));
            ret
        };
        let found = differences(&[many("1"), many("2")], false);
        assert_eq!((found["rows"].as_array().unwrap().len(), &found["more"]), (MAX_ROWS, &json!(5)));
    }

    #[test]
    fn parameters() {
        let mut found = Facts::default();
        params(&mut found, "Host", "batch=100, workers=[1, 8]");
        params(&mut found, "server", "0.5 CPU, 2 GB RAM");
        params(&mut found, "vm", "driver=vz");
        let value = |what: &str, field: &str| found.values.get(&(what.to_owned(), field.to_owned())).cloned();
        assert_eq!(value("Host", "Parameter: workers").as_deref(), Some("[1, 8]"));
        assert_eq!(value("Host", "Parameter: batch").as_deref(), Some("100"));
        assert_eq!(value("server", "Parameters").as_deref(), Some("0.5 CPU, 2 GB RAM"));
        assert_eq!(value("vm", "Parameter: driver").as_deref(), Some("vz"));
    }
}
