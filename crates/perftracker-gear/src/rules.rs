//! What a suite says about a test in numbers that do not depend on the points of its chart, and what it has measured before the
//! test starts.
//!
//! `rules` of a test: `{"slower": {"500000": 60, "1000000": 130}, "scaling": {"until": 8, "efficiency": 0.5},
//! "connections": {"hold": 50000}, "errors_allowed": 0.01, "variation": 15, "dimension": "connections", "because": {"slower": "the index gets
//! deeper"}}`. All of them are optional.
//!
//! `background_load` of a test: `{"quiet": true, "wait": 0.8, "after": "Create an order", "limit": {"cpu": 0.3, "disk": 6000000},
//! "samples": [[0, 1.5, 40000000], [0.5, 0.1, 900000]]}`. A sample is the time in seconds since the test before has ended, the
//! CPU cores and the bytes per second of the disk. `quiet` is null if it was not measured.
use serde_json::Value;

use crate::contract::{self, BackgroundLoad, Dimension, Reasons, TestRules};
use crate::error::Res;
use crate::py::J;

/// In % of the requests, if the suite does not say it
pub const ERRORS_ALLOWED: f64 = 0.01;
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
    /// A typical result may be so many % away from the trend of its line
    pub variation: Option<f64>,
    pub dimension: Option<Dimension>,
    because: Reasons,
}

impl Rules {
    pub fn of(value: Option<&Value>) -> Self {
        let Some(rules) = value.and_then(contract::stored::<TestRules>) else { return Self::default() };
        let places = rules.slower.into_iter().flatten();
        let mut slower: Vec<(f64, f64)> = places.filter_map(|(at, percent)| Some((at.parse().ok()?, percent.as_f64()?))).collect();
        slower.sort_by(|a, b| a.0.total_cmp(&b.0));
        Rules {
            slower,
            scaling: rules.scaling.map(|s| (s.until, s.efficiency)),
            hold: rules.connections.map(|c| c.hold),
            errors_allowed: rules.errors_allowed,
            variation: rules.variation,
            dimension: rules.dimension,
            because: rules.because.unwrap_or_default(),
        }
    }
    pub fn because(&self, name: &str) -> String {
        let because = &self.because;
        match name {
            "slower" => because.slower.clone(),
            "scaling" => because.scaling.clone(),
            "connections" => because.connections.clone(),
            "errors_allowed" => because.errors_allowed.clone(),
            "variation" => because.variation.clone(),
            _ => String::new(),
        }
    }
    /// How many times better than one worker so many of them must be
    pub fn gain(&self, workers: f64) -> Option<f64> {
        let (until, efficiency) = self.scaling?;
        Some(workers.min(until) * efficiency).filter(|g| *g > 0.0)
    }
}

/// The checked `rules` of a test. None if there are no rules
pub fn parse(tag: &str, value: Option<&J>) -> Res<Option<TestRules>> {
    let rules: TestRules = match value {
        None | Some(J::Null) => return Ok(None),
        Some(value) => contract::read(&format!("{tag}: 'rules'"), value)?,
    };
    Ok((rules != TestRules::default()).then_some(rules))
}

/// The checked `background_load` of a test
pub fn parse_background_load(tag: &str, value: Option<&J>) -> Res<Option<BackgroundLoad>> {
    value.filter(|v| !v.is_null()).map(|v| contract::read(&format!("{tag}: 'background_load'"), v)).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::Upload;

    fn j(text: &str) -> J {
        J::from(&serde_json::from_str::<Value>(text).unwrap())
    }

    #[test]
    fn rules() {
        assert_eq!(parse("t", None).unwrap(), None);
        assert_eq!(parse("t", Some(&j("{}"))).unwrap(), None);
        assert_eq!(parse("t", Some(&j(r#"{"slower": null}"#))).unwrap(), None);
        let all = r#"{"slower": {"1000000": 130, "500000": 60}, "scaling": {"until": 8, "efficiency": 0.5}, "connections": {"hold": 50000},
            "errors_allowed": 0, "variation": 15, "dimension": "connections", "because": {"slower": "the index gets deeper", "variation": "small numbers"}}"#;
        assert!(parse("t", Some(&j(all))).unwrap().is_some());
        let rules = Rules::of(Some(&serde_json::from_str(all).unwrap()));
        assert_eq!(rules.slower, [(500_000.0, 60.0), (1_000_000.0, 130.0)]);
        assert_eq!([1.0, 2.0, 8.0, 64.0].map(|n| rules.gain(n)), [Some(0.5), Some(1.0), Some(4.0), Some(4.0)]);
        assert_eq!((rules.hold, rules.errors_allowed, rules.variation), (Some(50_000.0), Some(0.0), Some(15.0)));
        assert_eq!(rules.because("variation"), "small numbers");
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
            r#"{"variation": 0}"#,
            r#"{"variation": 1001}"#,
            r#"{"variation": "15"}"#,
            r#"{"dimension": "time"}"#,
            r#"{"because": {"flat": "x"}}"#,
            r#"{"because": {"slower": 1}}"#,
        ] {
            assert!(parse("t", Some(&j(text))).is_err(), "{text}");
        }
    }

    #[test]
    fn background_load() {
        assert_eq!(parse_background_load("t", None).unwrap(), None);
        let all = r#"{"quiet": false, "wait": 30, "after": "Create", "limit": {"cpu": 0.3, "disk": 6000000}, "samples": [[0, 1.5, 4e7]]}"#;
        let short = parse_background_load("t", Some(&j(r#"{"quiet": null}"#))).unwrap().unwrap().json();
        assert_eq!(short, j(r#"{"quiet": null, "wait": null, "after": "", "limit": null, "samples": []}"#));
        assert!(parse_background_load("t", Some(&j(all))).unwrap().is_some());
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
            assert!(parse_background_load("t", Some(&j(text))).is_err(), "{text}");
        }
        let many = format!(r#"{{"samples": [{}]}}"#, vec!["[0, 0, 0]"; 201].join(","));
        assert!(parse_background_load("t", Some(&j(&many))).is_err());
    }
}
