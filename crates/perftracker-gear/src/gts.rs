//! The types of the Global Type System: what a suite uploads, and the words of the domain: verdicts, checks, measures, decisions.
//!
//! `schemas` has a JSON Schema for each type, and `instances.json` with all values of the fixed lists. They go to the registry
//! of the types, and `/api/v1.0/schema/` gives them to the suites.
//!
//! - Our own types have the vendor `pt`. `cf` belongs to Constructor Fabric. `registration_policy` in the config allows ours.
//! - The formats have the version 0: they still change. The registry accepts any change of such a type. A new revision of `v1~`
//!   must accept all that the old one did, or the server does not start: then make `v2~`.
//! - An instance can't belong to a type with the version 0, so the fixed lists have the version 1.
//! - The registry refuses `if` in a type with a parent, because it can't compare the two. `anyOf` says the same.
//! - The schemas only describe the uploads. The parsers check them, and they also take what the old suites send, for example a
//!   number in a text. The tests compare both.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde_json::{Map, Value};
use toolkit::gts_publication::GtsPublicationInputs;
use types_registry_sdk::GtsId;

use crate::obj;
use crate::py::J;

const URI: &str = "gts://";

macro_rules! files {
    ($($name:literal)*) => { [$(include_str!(concat!("../schemas/", $name, ".json"))),*] };
}

/// By the identifier
static DOCUMENTS: LazyLock<BTreeMap<String, Value>> = LazyLock::new(|| {
    let types = files! {
        "check" "decision" "expectation" "expectation_growth" "expectation_load" "expectation_rules" "job" "job_export" "measure"
        "profile" "test" "verdict"
    };
    let types = types.iter().map(|text| serde_json::from_str::<Value>(text).expect("a schema"));
    let instances: Vec<Value> = serde_json::from_str(include_str!("../schemas/instances.json")).expect("instances.json");
    types.chain(instances).map(|d| (id_of(&d).to_owned(), d)).collect()
});

fn id_of(document: &Value) -> &str {
    let id = document["$id"].as_str().and_then(|id| id.strip_prefix(URI)).or_else(|| document["id"].as_str());
    id.expect("the identifier of a document")
}

fn is_type(id: &str) -> bool {
    id.ends_with('~')
}

/// For the registry of the types
pub fn publication(_: &GtsPublicationInputs<'_>) -> anyhow::Result<Vec<(GtsId, Value)>> {
    DOCUMENTS.iter().map(|(id, d)| Ok((GtsId::try_new(id)?, d.clone()))).collect()
}

pub fn list_json() -> J {
    let list = DOCUMENTS.iter().map(|(id, d)| {
        obj! {
            "id" => id, "kind" => if is_type(id) { "type" } else { "instance" }, "title" => d["title"].as_str(),
            "description" => d["description"].as_str(),
        }
    });
    J::List(list.collect())
}

pub fn get(id: &str) -> Option<&'static Value> {
    DOCUMENTS.get(id)
}

/// Where a type is in the `definitions` of a bundle: `~` is special in such an address
fn place(id: &str) -> String {
    format!("#/definitions/{}", id.replace('~', "~0"))
}

/// Points the references to the `definitions` of the bundle. `root` is where this document is there. `used` gets the other types
fn relink(value: &Value, root: &str, used: &mut Vec<String>) -> Value {
    match value {
        Value::Object(fields) => {
            let link = |(name, value): (&String, &Value)| {
                let value = match value.as_str().filter(|_| name == "$ref") {
                    Some(to) => match to.strip_prefix(URI) {
                        Some(id) => {
                            used.push(id.to_owned());
                            place(id).into()
                        }
                        None => format!("{root}{}", to.trim_start_matches('#')).into(),
                    },
                    None => relink(value, root, used),
                };
                (name.clone(), value)
            };
            fields.iter().map(link).collect::<Map<_, _>>().into()
        }
        Value::Array(items) => items.iter().map(|v| relink(v, root, used)).collect(),
        other => other.clone(),
    }
}

/// The schema of a type with all types that it needs: any validator of JSON Schema can use it, without the registry
pub fn bundle(id: &str) -> Option<Value> {
    let mut left = vec![];
    let mut ret = relink(get(id)?, "#", &mut left);
    let mut definitions = match ret.get("definitions") {
        Some(Value::Object(own)) => own.clone(),
        _ => Map::new(),
    };
    while let Some(id) = left.pop() {
        if !definitions.contains_key(&id) {
            let mut other = relink(get(&id)?, &place(&id), &mut left);
            // An identifier inside of a schema changes the meaning of the references in it
            other.as_object_mut()?.retain(|name, _| name != "$id" && name != "$schema");
            definitions.insert(id, other);
        }
    }
    let fields = ret.as_object_mut()?;
    fields.remove("$id");
    if !definitions.is_empty() {
        fields.insert("definitions".into(), definitions.into());
    }
    Some(ret)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::json;

    use super::*;
    use crate::error::Res;
    use crate::{expectations, growth, problem, rules, schema, suites};

    const CORE: &str = "gts.pt.perftracker.core.";

    fn instances(kind: &str) -> Vec<&'static Value> {
        let prefix = format!("{CORE}{kind}.v1~");
        DOCUMENTS.iter().filter(|(id, _)| id.starts_with(&prefix) && !is_type(id)).map(|(_, d)| d).collect()
    }

    fn sorted(kind: &str, key: &str) -> Vec<&'static Value> {
        let mut all = instances(kind);
        all.sort_by_key(|d| d[key].as_i64());
        all
    }

    fn codes(kind: &str) -> BTreeSet<&'static str> {
        instances(kind).iter().filter_map(|d| d["code"].as_str()).collect()
    }

    fn validator(id: &str) -> jsonschema::Validator {
        let schema = bundle(&format!("{CORE}{id}")).unwrap();
        jsonschema::options().should_validate_formats(true).build(&schema).unwrap()
    }

    #[test]
    fn documents() {
        assert_eq!(DOCUMENTS.len(), 12 + 6 + 8 + 5 + 3);
        for (id, document) in DOCUMENTS.iter() {
            assert!(GtsId::try_new(id).is_ok(), "{id}");
            if is_type(id) {
                let bundle = bundle(id).unwrap();
                assert!(jsonschema::validator_for(&bundle).is_ok(), "{id}");
                assert!(!bundle.to_string().contains(URI), "{id}");
            } else {
                let kind = id.split_once(".v1~").unwrap().0.strip_prefix(CORE).unwrap();
                assert!(validator(&format!("{kind}.v1~")).is_valid(document), "{id}");
                assert!(id.ends_with(&format!(".{}.v1", document["code"].as_str().unwrap())), "{id}");
            }
        }
        assert!(get("gts.pt.perftracker.core.nothing.v1~").is_none());
        assert!(bundle("gts.pt.perftracker.core.nothing.v1~").is_none());
    }

    /// The fixed lists are the same as in the code
    #[test]
    fn words() {
        let letters: String = sorted("verdict", "rank").iter().filter_map(|d| d["letter"].as_str()).collect();
        assert_eq!(letters.as_bytes(), suites::ORDER);
        for code in [expectations::PROVED, expectations::DISPROVED, expectations::NOT_MEASURED] {
            assert!(codes("verdict").contains(code), "{code}");
        }
        let numbers: Vec<_> = sorted("check", "number").iter().map(|d| d["number"].as_u64()).collect();
        assert_eq!(numbers, (0..suites::CHECKS as u64).map(Some).collect::<Vec<_>>());
        assert_eq!(codes("decision"), problem::KINDS.iter().map(|k| k.0).collect());
        let names: BTreeSet<_> =
            instances("measure").iter().flat_map(|d| d["names"].as_array().unwrap()).filter_map(Value::as_str).collect();
        assert_eq!(names, suites::MEASURES.into_iter().collect());
    }

    /// The longest texts are the same as in the database
    #[test]
    fn lengths() {
        for (id, model) in [("job.v0~", "perftracker.jobmodel"), ("test.v0~", "perftracker.testmodel")] {
            let document = get(&format!("{CORE}{id}")).unwrap();
            for (name, field) in document["properties"].as_object().unwrap() {
                let name = if name == "job_title" { "title" } else { name };
                let max = schema::model(model).unwrap().field(name).and_then(|f| f.max_length);
                if field["type"].as_array().is_some_and(|t| t.contains(&json!("string"))) && field.get("enum").is_none() && name != "links"
                {
                    assert_eq!(field["maxLength"].as_u64(), max.map(|m| m as u64), "{id} {name}");
                }
            }
        }
    }

    /// A schema and its parser accept and refuse the same
    fn compare(id: &str, parse: impl Fn(&J) -> Res<bool>, right: &[Value], wrong: &[Value]) {
        let schema = validator(id);
        for (values, is_right) in [(right, true), (wrong, false)] {
            for value in values {
                assert_eq!(parse(&J::from(value)).is_ok(), is_right, "the parser, {id}: {value}");
                assert_eq!(schema.is_valid(value), is_right, "the schema, {id}: {value}");
            }
        }
    }

    #[test]
    fn loads() {
        let item = |fields: Value| {
            let mut ret = json!({"what": "CPU: client", "op": "<", "bound": 70});
            ret.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            ret
        };
        let long = |n: usize| "a".repeat(n);
        compare(
            "expectation.v0~pt.perftracker.expectation.load.v0~",
            |v| expectations::parse("t", Some(&J::List(vec![v.clone()]))).map(|v| v.is_some()),
            &[
                item(json!({})),
                item(json!({"unit": "%", "because": "it has room", "guard": true, "value": 12.5, "verdict": "proved"})),
                item(json!({"unit": null, "because": null, "guard": null, "value": null, "verdict": null})),
                item(json!({"op": ">=", "value": 3, "verdict": "disproved", "something": "new"})),
                item(json!({"what": long(200), "unit": long(40), "because": long(500)})),
            ],
            &[
                json!("CPU"),
                json!({"op": "<", "bound": 1}),
                json!({"what": "a", "op": "<"}),
                item(json!({"what": " "})),
                item(json!({"what": long(201)})),
                item(json!({"unit": long(41)})),
                item(json!({"because": long(501)})),
                item(json!({"op": "!="})),
                item(json!({"bound": "1"})),
                item(json!({"value": "1"})),
                item(json!({"guard": 1})),
                item(json!({"verdict": "unsure"})),
                item(json!({"verdict": "proved"})),
                item(json!({"verdict": "disproved", "value": null})),
            ],
        );
    }

    #[test]
    fn shapes() {
        compare(
            "expectation.v0~pt.perftracker.expectation.growth.v0~",
            |v| growth::parse("t", Some(v)).map(|e| !e.growth.is_empty()),
            &[
                json!({"growth": "flat"}),
                json!({"growth": "linear-growing", "threshold": 0, "strict": true, "tolerance": 100, "limit": -5.5}),
                json!({"growth": "linear-stick", "threshold": 1000, "strict": null, "tolerance": null, "limit": null}),
                json!({"growth": "zero"}),
                json!({"growth": "below-20"}),
                json!({"growth": "above--4000.5"}),
            ],
            &[
                json!({"threshold": 5}),
                json!({"growth": "growing"}),
                json!({"growth": "below-"}),
                json!({"growth": "below-1."}),
                json!({"growth": "flat", "threshold": 1001}),
                json!({"growth": "flat", "threshold": "5"}),
                json!({"growth": "flat", "strict": 1}),
                json!({"growth": "flat", "tolerance": 101}),
                json!({"growth": "flat", "limit": "5"}),
            ],
        );
    }

    #[test]
    fn numbers() {
        compare(
            "expectation.v0~pt.perftracker.expectation.rules.v0~",
            |v| rules::parse("t", Some(v)).map(|v| v.is_some()),
            &[
                json!({}),
                json!({"slower": null, "scaling": null, "connections": null, "errors_allowed": null, "dimension": null, "because": null}),
                json!({"slower": {"500000": 60, "0.5": 0}, "scaling": {"until": 8, "efficiency": 0.5}, "connections": {"hold": 50000},
                       "errors_allowed": 0, "dimension": "workers", "because": {"slower": "the index gets deeper"}}),
            ],
            &[
                json!({"faster": 1}),
                json!({"slower": {}}),
                json!({"slower": {"a": 1}}),
                json!({"slower": {"0": 1}}),
                json!({"slower": {"5": -1}}),
                json!({"slower": {"5": "1"}}),
                json!({"scaling": {"until": 8}}),
                json!({"scaling": {"until": 0, "efficiency": 1}}),
                json!({"scaling": {"until": 8, "efficiency": 0}}),
                json!({"scaling": {"until": 8, "efficiency": 1, "more": 1}}),
                json!({"connections": {"hold": 0}}),
                json!({"errors_allowed": 101}),
                json!({"dimension": "time"}),
                json!({"because": {"dimension": "x"}}),
                json!({"because": {"slower": 5}}),
            ],
        );
    }
}
