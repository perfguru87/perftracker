//! What a suite says about a test in numbers that do not depend on the points of its chart, and what it has measured before the
//! test starts.
//!
//! `rules` of a test: `{"slower": {"500000": 60, "1000000": 130}, "scaling": {"until": 8, "efficiency": 0.5},
//! "connections": {"hold": 50000}, "errors_allowed": 0.01, "dimension": "connections", "because": {"slower": "the index gets
//! deeper"}}`. All of them are optional.
//!
//! `noise` of a test: `{"quiet": true, "wait": 0.8, "after": "Create an order", "limit": {"cpu": 0.3, "disk": 6000000},
//! "samples": [[0, 1.5, 40000000], [0.5, 0.1, 900000]]}`. A sample is the time in seconds since the test before has ended, the
//! CPU cores and the bytes per second of the disk. `quiet` is null if it was not measured.
use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::{self, Dict, J};

const MAX_VOLUMES: usize = 20;
const MAX_SLOWER: f64 = 1_000_000.0;
const MAX_NUMBER: f64 = 1e12;
const MAX_BECAUSE: usize = 500;
const MAX_SAMPLES: usize = 200;
const MAX_TAG: usize = 512;
/// In % of the requests, if the suite does not say it
pub const ERRORS_ALLOWED: f64 = 0.01;
const NAMES: [&str; 6] = ["slower", "scaling", "connections", "errors_allowed", "dimension", "because"];
const REASONS: [&str; 4] = ["slower", "scaling", "connections", "errors_allowed"];
pub const DATA: &str = "data";
pub const WORKERS: &str = "workers";
pub const CONNECTIONS: &str = "connections";

/// The rules of one test, from the database
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    /// (the place on the X axis, how much slower than at the start a request may be there, in %), by the place
    pub slower: Vec<(f64, f64)>,
    /// (up to so many workers, each one gives at least this part of a single one)
    pub scaling: Option<(f64, f64)>,
    /// So many connections must be open without a failed one
    pub hold: Option<f64>,
    pub errors_allowed: Option<f64>,
    /// What the X axis is about, if its unit does not tell it
    pub dimension: Option<String>,
    because: BTreeMap<String, String>,
}

impl Rules {
    pub fn of(value: Option<&Value>) -> Self {
        let Some(value) = value else { return Self::default() };
        let number = |v: &Value| v.as_f64().filter(|n| n.is_finite());
        let mut slower: Vec<(f64, f64)> = value["slower"]
            .as_object()
            .map(|o| o.iter().filter_map(|(at, percent)| Some((at.parse().ok()?, number(percent)?))).collect())
            .unwrap_or_default();
        slower.sort_by(|a, b| a.0.total_cmp(&b.0));
        let scaling = &value["scaling"];
        let because = value["because"].as_object().into_iter().flatten();
        Rules {
            slower,
            scaling: number(&scaling["until"]).zip(number(&scaling["efficiency"])),
            hold: number(&value["connections"]["hold"]),
            errors_allowed: number(&value["errors_allowed"]),
            dimension: value["dimension"].as_str().map(str::to_owned),
            because: because.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect(),
        }
    }
    pub fn because(&self, name: &str) -> String {
        self.because.get(name).cloned().unwrap_or_default()
    }
    /// How many times better than one worker so many of them must be
    pub fn gain(&self, workers: f64) -> Option<f64> {
        let (until, efficiency) = self.scaling?;
        Some(workers.min(until) * efficiency).filter(|g| *g > 0.0)
    }
}

fn number(value: &J, least: f64, most: f64) -> Option<f64> {
    if !matches!(value, J::Int(_) | J::Float(_)) {
        return None;
    }
    Some(py::number(value)).filter(|n| (least..=most).contains(n))
}

fn only(tag: &str, name: &str, data: &Dict, known: &[&str]) -> Res<()> {
    match data.0.iter().find(|(k, _)| !known.contains(&k.as_str())) {
        Some((key, _)) => suspicious(format!("{tag}: '{name}' can't have '{key}', it can have: {}", known.join(", "))),
        None => Ok(()),
    }
}

fn dict<'a>(tag: &str, name: &str, value: &'a J) -> Res<&'a Dict> {
    match value {
        J::Dict(d) => Ok(d),
        _ => suspicious(format!("{tag}: '{name}' must be an object")),
    }
}

fn rule(tag: &str, name: &str, value: &J) -> Res<J> {
    Ok(match name {
        "slower" => {
            let data = dict(tag, name, value)?;
            let is_place = |k: &str| k.parse::<f64>().is_ok_and(|n| n.is_finite() && n > 0.0);
            if data.0.is_empty()
                || data.0.len() > MAX_VOLUMES
                || !data.0.iter().all(|(k, v)| is_place(k) && number(v, 0.0, MAX_SLOWER).is_some())
            {
                return suspicious(format!(
                    "{tag}: 'slower' must be like {{'500000': 60, '1000000': 130}}: a place on the X axis, and by how many percents a \
                     request may be slower there than at the start"
                ));
            }
            value.clone()
        }
        "scaling" => {
            let data = dict(tag, name, value)?;
            only(tag, name, data, &["until", "efficiency"])?;
            let until = number(value.get("until"), 1.0, MAX_NUMBER);
            let Some((until, efficiency)) = until.zip(number(value.get("efficiency"), 0.0, 1000.0).filter(|e| *e > 0.0)) else {
                return suspicious(format!(
                    "{tag}: 'scaling' must be like {{'until': 8, 'efficiency': 0.5}}: each of up to 8 workers gives a half of a single one"
                ));
            };
            obj! {"until" => until, "efficiency" => efficiency}
        }
        "connections" => {
            let data = dict(tag, name, value)?;
            only(tag, name, data, &["hold"])?;
            let Some(hold) = number(value.get("hold"), 1.0, MAX_NUMBER) else {
                return suspicious(format!("{tag}: 'connections' must be like {{'hold': 50000}}: so many connections must stay open"));
            };
            obj! {"hold" => hold}
        }
        "errors_allowed" => match number(value, 0.0, 100.0) {
            Some(percent) => percent.into(),
            None => return suspicious(format!("{tag}: 'errors_allowed' must be a number of percents from 0 to 100")),
        },
        "dimension" => match value.as_str().filter(|d| [DATA, WORKERS, CONNECTIONS].contains(d)) {
            Some(dimension) => dimension.into(),
            None => return suspicious(format!("{tag}: 'dimension' must be one of: {DATA}, {WORKERS}, {CONNECTIONS}")),
        },
        _ => {
            let data = dict(tag, name, value)?;
            only(tag, name, data, &REASONS)?;
            if !data.0.iter().all(|(_, v)| v.as_str().is_some_and(|t| t.chars().count() <= MAX_BECAUSE)) {
                return suspicious(format!("{tag}: 'because' must have texts of {MAX_BECAUSE} characters or less"));
            }
            value.clone()
        }
    })
}

/// The checked `rules` of a test. None if there are no rules
pub fn parse(tag: &str, value: Option<&J>) -> Res<Option<J>> {
    let data = match value {
        None | Some(J::Null) => return Ok(None),
        Some(value) => dict(tag, "rules", value)?,
    };
    only(tag, "rules", data, &NAMES)?;
    let mut ret = Dict::default();
    for (name, value) in data.0.iter().filter(|(_, v)| !v.is_null()) {
        ret.set(name, rule(tag, name, value)?);
    }
    Ok((!ret.0.is_empty()).then_some(J::Dict(ret)))
}

/// The checked `noise` of a test
pub fn parse_noise(tag: &str, value: Option<&J>) -> Res<Option<J>> {
    let value = match value {
        None | Some(J::Null) => return Ok(None),
        Some(value) => value,
    };
    let data = dict(tag, "noise", value)?;
    only(tag, "noise", data, &["quiet", "wait", "after", "limit", "samples"])?;
    let quiet = match value.get("quiet") {
        J::Null => None,
        J::Bool(quiet) => Some(*quiet),
        _ => return suspicious(format!("{tag}: 'quiet' of the noise must be true, false or null")),
    };
    let wait = match value.get("wait") {
        J::Null => None,
        wait => match number(wait, 0.0, MAX_NUMBER) {
            Some(wait) => Some(wait),
            None => return suspicious(format!("{tag}: 'wait' of the noise must be a number of seconds")),
        },
    };
    let after = match value.get("after") {
        J::Null => "",
        J::Str(after) if after.chars().count() <= MAX_TAG => after,
        _ => return suspicious(format!("{tag}: 'after' of the noise must be the name of the test before")),
    };
    let limit = value.get("limit");
    let of_limit = |name: &str| number(limit.get(name), 0.0, f64::MAX);
    let limit = match limit {
        J::Null => J::Null,
        J::Dict(_) if of_limit("cpu").is_some() && of_limit("disk").is_some() => {
            obj! {"cpu" => of_limit("cpu"), "disk" => of_limit("disk")}
        }
        _ => return suspicious(format!("{tag}: 'limit' of the noise must be like {{'cpu': 0.3, 'disk': 5000000}}")),
    };
    let samples = match value.get("samples") {
        J::Null => vec![],
        J::List(l) if l.len() <= MAX_SAMPLES => l.clone(),
        _ => return suspicious(format!("{tag}: 'samples' of the noise must be a list of {MAX_SAMPLES} items or less")),
    };
    let is_sample = |s: &J| s.as_list().is_some_and(|l| l.len() == 3 && l.iter().all(|n| number(n, 0.0, f64::MAX).is_some()));
    if !samples.iter().all(is_sample) {
        return suspicious(format!("{tag}: a sample of the noise must be [seconds, CPU cores, bytes per second of the disk]"));
    }
    Ok(Some(obj! {"quiet" => quiet, "wait" => wait, "after" => after, "limit" => limit, "samples" => samples}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(text: &str) -> J {
        J::from(&serde_json::from_str::<Value>(text).unwrap())
    }

    #[test]
    fn rules() {
        assert_eq!(parse("t", None).unwrap(), None);
        assert_eq!(parse("t", Some(&j("{}"))).unwrap(), None);
        assert_eq!(parse("t", Some(&j(r#"{"slower": null}"#))).unwrap(), None);
        let all = r#"{"slower": {"1000000": 130, "500000": 60}, "scaling": {"until": 8, "efficiency": 0.5}, "connections": {"hold": 50000},
            "errors_allowed": 0, "dimension": "connections", "because": {"slower": "the index gets deeper"}}"#;
        assert!(parse("t", Some(&j(all))).unwrap().is_some());
        let rules = Rules::of(Some(&serde_json::from_str(all).unwrap()));
        assert_eq!(rules.slower, [(500_000.0, 60.0), (1_000_000.0, 130.0)]);
        assert_eq!([1.0, 2.0, 8.0, 64.0].map(|n| rules.gain(n)), [Some(0.5), Some(1.0), Some(4.0), Some(4.0)]);
        assert_eq!((rules.hold, rules.errors_allowed), (Some(50_000.0), Some(0.0)));
        assert_eq!((rules.because("slower").as_str(), rules.because("scaling").as_str()), ("the index gets deeper", ""));
        assert_eq!(Rules::of(None), Rules::default());
        for text in [
            "[]",
            r#"{"faster": 1}"#,
            r#"{"slower": {}}"#,
            r#"{"slower": {"x": 60}}"#,
            r#"{"slower": {"0": 60}}"#,
            r#"{"slower": {"500": -1}}"#,
            r#"{"slower": {"500": "60"}}"#,
            r#"{"scaling": {"until": 8}}"#,
            r#"{"scaling": {"until": 0, "efficiency": 1}}"#,
            r#"{"scaling": {"until": 8, "efficiency": 0}}"#,
            r#"{"scaling": {"until": 8, "efficiency": 1, "more": 1}}"#,
            r#"{"connections": {}}"#,
            r#"{"connections": 5}"#,
            r#"{"errors_allowed": 101}"#,
            r#"{"dimension": "time"}"#,
            r#"{"because": {"flat": "x"}}"#,
            r#"{"because": {"slower": 1}}"#,
        ] {
            assert!(parse("t", Some(&j(text))).is_err(), "{text}");
        }
    }

    #[test]
    fn noise() {
        assert_eq!(parse_noise("t", None).unwrap(), None);
        let all = r#"{"quiet": false, "wait": 30, "after": "Create", "limit": {"cpu": 0.3, "disk": 6000000}, "samples": [[0, 1.5, 4e7]]}"#;
        let short = parse_noise("t", Some(&j(r#"{"quiet": null}"#))).unwrap().unwrap();
        assert_eq!(short, j(r#"{"quiet": null, "wait": null, "after": "", "limit": null, "samples": []}"#));
        assert!(parse_noise("t", Some(&j(all))).unwrap().is_some());
        for text in [
            "true",
            r#"{"quiet": 1}"#,
            r#"{"wait": -1}"#,
            r#"{"after": 5}"#,
            r#"{"limit": {"cpu": 1}}"#,
            r#"{"samples": [[1, 2]]}"#,
            r#"{"samples": [[1, 2, "3"]]}"#,
            r#"{"loud": true}"#,
        ] {
            assert!(parse_noise("t", Some(&j(text))).is_err(), "{text}");
        }
        let many = format!(r#"{{"samples": [{}]}}"#, vec!["[0, 0, 0]"; MAX_SAMPLES + 1].join(","));
        assert!(parse_noise("t", Some(&j(&many))).is_err());
    }
}
