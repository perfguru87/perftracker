//! What a suite expects from the load of a test, and what the run has said about it.
//!
//! A suite sends `expectations` of a test: `[{"what": "Disk requests: database: reads", "op": "<", "bound": 500, "unit": "iops",
//! "because": "the order is read from the cache", "guard": false, "value": 12.5, "verdict": "proved"}]`. The suite measures and
//! decides, the server stores and counts.
//!
//! A guard is about the test itself: the client, the environment. A test with a disproved guard is not valid: its result says
//! nothing about the product.
use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::{Dict, J};

const MAX: usize = 50;
const MAX_WHAT: usize = 200;
const MAX_UNIT: usize = 40;
const MAX_BECAUSE: usize = 500;
const OPS: [&str; 5] = ["<", "<=", ">", ">=", "="];
pub const PROVED: &str = "proved";
pub const DISPROVED: &str = "disproved";
pub const NOT_MEASURED: &str = "not_measured";

fn finite(value: Option<&J>) -> Option<J> {
    match value? {
        J::Int(i) => Some(J::Int(*i)),
        J::Float(f) if f.is_finite() => Some(J::Float(*f)),
        _ => None,
    }
}

fn text(tag: &str, item: &Dict, key: &str, max: usize) -> Res<String> {
    match item.get(key) {
        None | Some(J::Null) => Ok(String::new()),
        Some(J::Str(s)) if s.chars().count() <= max => Ok(s.trim().to_owned()),
        Some(_) => suspicious(format!("{tag}: '{key}' of an expectation must be a text of {max} characters or less")),
    }
}

fn one(tag: &str, item: &J) -> Res<J> {
    let J::Dict(item) = item else {
        return suspicious(format!("{tag}: an expectation must be an object like {{'what': 'CPU: client', 'op': '<', 'bound': 70}}"));
    };
    let what = text(tag, item, "what", MAX_WHAT)?;
    if what.is_empty() {
        return suspicious(format!("{tag}: an expectation must say 'what' it is about"));
    }
    let op = match item.get("op") {
        Some(J::Str(op)) if OPS.contains(&op.as_str()) => op.clone(),
        _ => return suspicious(format!("{tag}: 'op' of the expectation '{what}' must be one of: < <= > >= =")),
    };
    let Some(bound) = finite(item.get("bound")) else {
        return suspicious(format!("{tag}: 'bound' of the expectation '{what}' must be a number"));
    };
    let value = match item.get("value") {
        None | Some(J::Null) => J::Null,
        value => match finite(value) {
            Some(value) => value,
            None => return suspicious(format!("{tag}: 'value' of the expectation '{what}' must be a number or null")),
        },
    };
    let guard = match item.get("guard") {
        None | Some(J::Null) => false,
        Some(J::Bool(guard)) => *guard,
        Some(_) => return suspicious(format!("{tag}: 'guard' of the expectation '{what}' must be true or false")),
    };
    let verdict = match item.get("verdict") {
        None | Some(J::Null) => NOT_MEASURED,
        Some(J::Str(v)) if v == PROVED => PROVED,
        Some(J::Str(v)) if v == DISPROVED => DISPROVED,
        Some(J::Str(v)) if v == NOT_MEASURED => NOT_MEASURED,
        Some(_) => {
            return suspicious(format!(
                "{tag}: 'verdict' of the expectation '{what}' must be one of: {PROVED}, {DISPROVED}, {NOT_MEASURED}"
            ));
        }
    };
    if verdict != NOT_MEASURED && value.is_null() {
        return suspicious(format!("{tag}: the expectation '{what}' is {verdict}, so it must have the measured 'value'"));
    }
    Ok(obj! {
        "what" => what, "op" => op, "bound" => bound, "unit" => text(tag, item, "unit", MAX_UNIT)?,
        "because" => text(tag, item, "because", MAX_BECAUSE)?, "guard" => guard, "value" => value, "verdict" => verdict,
    })
}

/// The checked `expectations` of a test, with all fields. None if the suite expects nothing
pub fn parse(tag: &str, value: Option<&J>) -> Res<Option<J>> {
    let list = match value {
        None | Some(J::Null) => return Ok(None),
        Some(J::List(list)) => list,
        Some(_) => return suspicious(format!("{tag}: 'expectations' must be a list")),
    };
    if list.len() > MAX {
        return suspicious(format!("{tag}: 'expectations' can have {MAX} items or less"));
    }
    let checked = list.iter().map(|item| one(tag, item)).collect::<Res<Vec<_>>>()?;
    Ok((!checked.is_empty()).then_some(J::List(checked)))
}

/// What the expectations of some tests say together
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Counts {
    /// Expectations about the product, in the valid tests
    pub proved: i64,
    pub disproved: i64,
    /// Also the guards without a measured value
    pub not_measured: i64,
    /// Tests with a disproved guard
    pub not_valid: i64,
}

impl Counts {
    /// Of the stored `expectations` of one test
    pub fn of(expectations: Option<&serde_json::Value>) -> Self {
        let mut c = Counts::default();
        let items: Vec<(bool, &str)> = expectations
            .and_then(|e| e.as_array())
            .map(|list| {
                list.iter().map(|e| (e["guard"].as_bool().unwrap_or(false), e["verdict"].as_str().unwrap_or(NOT_MEASURED))).collect()
            })
            .unwrap_or_default();
        if items.iter().any(|(guard, verdict)| *guard && *verdict == DISPROVED) {
            // Its result says nothing about the product, so its other expectations are not counted
            c.not_valid = 1;
            return c;
        }
        for (guard, verdict) in items {
            match verdict {
                PROVED if !guard => c.proved += 1,
                DISPROVED => c.disproved += 1,
                PROVED => {}
                _ => c.not_measured += 1,
            }
        }
        c
    }

    pub fn add(&mut self, other: Counts) {
        self.proved += other.proved;
        self.disproved += other.disproved;
        self.not_measured += other.not_measured;
        self.not_valid += other.not_valid;
    }

    pub fn is_empty(&self) -> bool {
        *self == Counts::default()
    }

    pub fn json(&self) -> J {
        obj! {"proved" => self.proved, "disproved" => self.disproved, "not_measured" => self.not_measured, "not_valid" => self.not_valid}
    }
}

/// The guards that a test has failed, as a text for a person: 'CPU: client 93 %, expected < 70 %'
pub fn failed_guards(expectations: Option<&serde_json::Value>) -> Vec<String> {
    let Some(list) = expectations.and_then(|e| e.as_array()) else {
        return vec![];
    };
    let failed = list.iter().filter(|e| e["guard"].as_bool() == Some(true) && e["verdict"].as_str() == Some(DISPROVED));
    failed
        .map(|e| {
            let unit = e["unit"].as_str().filter(|u| !u.is_empty()).map(|u| format!(" {u}")).unwrap_or_default();
            let what = e["what"].as_str().unwrap_or_default();
            format!("{what} {}{unit}, expected {} {}{unit}", e["value"], e["op"].as_str().unwrap_or_default(), e["bound"])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(text: &str) -> J {
        J::from(&serde_json::from_str::<serde_json::Value>(text).unwrap())
    }

    #[test]
    fn parses() {
        assert_eq!(parse("t", None).unwrap(), None);
        assert_eq!(parse("t", Some(&J::Null)).unwrap(), None);
        assert_eq!(parse("t", Some(&j("[]"))).unwrap(), None);
        // The fields that are not given get their defaults
        let short = parse("t", Some(&j(r#"[{"what": " CPU: client ", "op": "<", "bound": 70}]"#))).unwrap().unwrap();
        let all = r#"[{"what": "CPU: client", "op": "<", "bound": 70, "unit": "", "because": "", "guard": false, "value": null, "verdict": "not_measured"}]"#;
        assert_eq!(short, j(all));
        let full = r#"[{"what": "Cache: cache hits", "op": ">=", "bound": 99.5, "unit": "%", "because": "it fits the memory", "guard": true, "value": 99, "verdict": "disproved"}]"#;
        assert_eq!(parse("t", Some(&j(full))).unwrap().unwrap(), j(full));
    }

    #[test]
    fn refuses() {
        let wrong = [
            r#"{}"#,
            r#"["CPU"]"#,
            r#"[{"op": "<", "bound": 1}]"#,
            r#"[{"what": "", "op": "<", "bound": 1}]"#,
            r#"[{"what": "a", "op": "!=", "bound": 1}]"#,
            r#"[{"what": "a", "op": "<"}]"#,
            r#"[{"what": "a", "op": "<", "bound": "1"}]"#,
            r#"[{"what": "a", "op": "<", "bound": 1, "value": "2"}]"#,
            r#"[{"what": "a", "op": "<", "bound": 1, "guard": 1}]"#,
            r#"[{"what": "a", "op": "<", "bound": 1, "verdict": "ok"}]"#,
            r#"[{"what": "a", "op": "<", "bound": 1, "verdict": "proved"}]"#,
            r#"[{"what": "a", "op": "<", "bound": 1, "unit": 5}]"#,
        ];
        for text in wrong {
            assert!(parse("t", Some(&j(text))).is_err(), "{text}");
        }
        let long = format!(r#"[{{"what": "{}", "op": "<", "bound": 1}}]"#, "a".repeat(MAX_WHAT + 1));
        assert!(parse("t", Some(&j(&long))).is_err());
        let many = format!("[{}]", vec![r#"{"what": "a", "op": "<", "bound": 1}"#; MAX + 1].join(","));
        assert!(parse("t", Some(&j(&many))).is_err());
        let max = format!("[{}]", vec![r#"{"what": "a", "op": "<", "bound": 1}"#; MAX].join(","));
        assert!(parse("t", Some(&j(&max))).is_ok());
    }

    #[test]
    fn counts() {
        let of = |text: &str| Counts::of(Some(&serde_json::from_str(text).unwrap()));
        assert!(Counts::of(None).is_empty());
        let item = |guard: bool, verdict: &str| {
            format!(r#"{{"what": "a", "op": "<", "bound": 1, "unit": "%", "value": 2, "guard": {guard}, "verdict": "{verdict}"}}"#)
        };
        let list = |items: &[String]| format!("[{}]", items.join(","));
        let mixed = of(&list(&[
            item(false, PROVED),
            item(false, DISPROVED),
            item(false, NOT_MEASURED),
            item(true, PROVED),
            item(true, NOT_MEASURED),
        ]));
        assert_eq!(mixed, Counts { proved: 1, disproved: 1, not_measured: 2, not_valid: 0 });
        // A failed guard: the other expectations of the test say nothing
        let not_valid = list(&[item(false, PROVED), item(false, DISPROVED), item(true, DISPROVED)]);
        assert_eq!(of(&not_valid), Counts { proved: 0, disproved: 0, not_measured: 0, not_valid: 1 });
        let mut sum = mixed;
        sum.add(of(&not_valid));
        assert_eq!(sum.json(), j(r#"{"proved": 1, "disproved": 1, "not_measured": 2, "not_valid": 1}"#));
        assert_eq!(failed_guards(Some(&serde_json::from_str(&not_valid).unwrap())), ["a 2 %, expected < 1 %"]);
        assert!(failed_guards(None).is_empty());
    }
}
