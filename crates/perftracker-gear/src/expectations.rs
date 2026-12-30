//! What a suite expects from the load of a test, and what the run has said about it.
//!
//! A suite sends `expectations` of a test: `[{"what": "Disk requests: database: reads", "op": "<", "bound": 500, "unit": "iops",
//! "because": "the order is read from the cache", "guard": false, "value": 12.5, "verdict": "proved"}]`. The suite measures and
//! decides, the server stores and counts.
//!
//! A guard is about the test itself: the client, the environment. A test with a disproved guard is not valid: its result says
//! nothing about the product.
use crate::contract::{self, LoadExpectation, Verdict};
use crate::error::{Res, suspicious};
use crate::obj;
use crate::py::J;

pub const MAX: usize = 50;

/// The checked `expectations` of a test, with all fields. None if the suite expects nothing
pub fn parse(tag: &str, value: Option<&J>) -> Res<Option<Vec<LoadExpectation>>> {
    let list = match value {
        None | Some(J::Null) => return Ok(None),
        Some(J::List(list)) => list,
        Some(_) => return suspicious(format!("{tag}: 'expectations' must be a list")),
    };
    if list.len() > MAX {
        return suspicious(format!("{tag}: 'expectations' can have {MAX} items or less"));
    }
    let name = format!("{tag}: 'expectations'");
    let checked = list.iter().map(|item| contract::read(&name, item)).collect::<Res<Vec<_>>>()?;
    Ok((!checked.is_empty()).then_some(checked))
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
        let items: Vec<LoadExpectation> = contract::stored_list(expectations).collect();
        if items.iter().any(LoadExpectation::is_not_valid) {
            // Its result says nothing about the product, so its other expectations are not counted
            c.not_valid = 1;
            return c;
        }
        for e in items.iter().filter(|e| !e.is_doubt()) {
            match e.verdict {
                Verdict::Proved if !e.guard => c.proved += 1,
                Verdict::Disproved => c.disproved += 1,
                Verdict::Proved => {}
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
    let failed = contract::stored_list::<LoadExpectation>(expectations).filter(LoadExpectation::is_not_valid);
    failed
        .map(|e| {
            let unit = if e.unit.is_empty() { String::new() } else { format!(" {}", e.unit) };
            let value = e.value.map(|v| v.to_string()).unwrap_or_default();
            format!("{} {value}{unit}, expected {} {}{unit}", e.what, e.op.text(), e.bound)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(list: &[LoadExpectation]) -> J {
        J::from(&serde_json::to_value(list).unwrap())
    }

    const PROVED: &str = Verdict::Proved.word().code;
    const DISPROVED: &str = Verdict::Disproved.word().code;
    const NOT_MEASURED: &str = Verdict::NotMeasured.word().code;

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
        assert_eq!(json(&short), j(all));
        let full = r#"[{"what": "Cache: cache hits", "op": ">=", "bound": 99.5, "unit": "%", "because": "it fits the memory", "guard": true, "value": 99, "verdict": "disproved"}]"#;
        assert_eq!(json(&parse("t", Some(&j(full))).unwrap().unwrap()), j(full));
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
        let long = format!(r#"[{{"what": "{}", "op": "<", "bound": 1}}]"#, "a".repeat(201));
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
        // A guard that only makes the answer unsure: the test is valid, and its other expectations count
        let doubt = item(true, DISPROVED).replace("\"guard\"", "\"unsure\": true, \"guard\"");
        let doubtful = list(&[item(false, PROVED), item(false, DISPROVED), doubt]);
        assert_eq!(of(&doubtful), Counts { proved: 1, disproved: 1, not_measured: 0, not_valid: 0 });
        assert!(failed_guards(Some(&serde_json::from_str(&doubtful).unwrap())).is_empty());
    }
}
