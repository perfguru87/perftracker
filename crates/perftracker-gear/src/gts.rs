//! The types of the Global Type System: what a suite uploads, and the words of the domain: verdicts and their confirmations, checks, measures, problems.
//!
//! The schemas are made from the types of Rust in `contract.rs` and `job_upload.rs`. `schemas` has a copy of all types, and `instances.json` with all values of the fixed lists, for
//! the other languages. The types go to the registry of the types, and `/api/v1.0/schema/` gives all of them to the suites.
//!
//! - Our own types have the vendor `pt`. `cf` belongs to Constructor Fabric. `registration_policy` in the config allows ours.
//! - All types have the version 0: they still change, and the registry accepts any change of such a type.
//! - The registry takes no instance with the version 0, and no instance of such a type. So it gets only the types, and the values
//!   of the fixed lists are only in `/api/v1.0/schema/`. The topic of the events and the plugin of the page tokens
//!   must be in the registry, so they have the version 1.
//! - The registry refuses `if` in a type with a parent, because it can't compare the two. `anyOf` says the same.
//! - The server also takes what the old suites send, for example a number in a text, see `job_upload.rs`. The schemas do not
//!   describe that.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};
use toolkit::gts_publication::GtsPublicationInputs;
use types_registry_sdk::GtsId;

use crate::contract::{
    self, CheckType, Config, ConfirmationType, Contract, Deployment, Expectation, Expected, LoadExpectation, Manifest, MeasureType,
    Problem, ProblemKindType, Profile, SuiteInfo, TestRules, VerdictType,
};
use crate::job_upload::{JobUpload, TestUpload};
use crate::obj;
use crate::py::J;

pub const URI: &str = "gts://";

/// The names of the files and the schemas that are made from the types of Rust
fn generated() -> Vec<(&'static str, Value)> {
    vec![
        ("check", schema_of::<CheckType>()),
        ("config", schema_of::<Config>()),
        ("confirmation", schema_of::<ConfirmationType>()),
        ("deployment", schema_of::<Deployment>()),
        ("expectation", schema_of::<Expectation>()),
        ("expectation_growth", schema_of::<Expected>()),
        ("expectation_load", schema_of::<LoadExpectation>()),
        ("expectation_rules", schema_of::<TestRules>()),
        ("job", schema_of::<JobUpload>()),
        ("job_export", schema_of::<Manifest>()),
        ("measure", schema_of::<MeasureType>()),
        ("problem", schema_of::<Problem>()),
        ("problem_kind", schema_of::<ProblemKindType>()),
        ("profile", schema_of::<Profile>()),
        ("suite", schema_of::<SuiteInfo>()),
        ("test", schema_of::<TestUpload>()),
        ("verdict", schema_of::<VerdictType>()),
    ]
}

/// `double`, `int64` and others are names of Rust, not formats of JSON Schema
fn without_formats(value: &mut Value) {
    if let Value::Object(fields) = value {
        if fields.contains_key("type")
            && fields.get("format").is_some_and(|f| ["double", "int32", "int64", "uint", "uint8"].iter().any(|name| f == name))
        {
            // The type of the code has these limits
            if fields.shift_remove("format").is_some_and(|f| f == "int32") {
                fields.entry("minimum").or_insert(i32::MIN.into());
                fields.entry("maximum").or_insert(i32::MAX.into());
            }
        }
        fields.values_mut().for_each(without_formats);
    } else if let Value::Array(items) = value {
        items.iter_mut().for_each(without_formats);
    }
}

fn body_of<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft07().with(|s| s.inline_subschemas = true);
    let mut body = settings.into_generator().into_root_schema_for::<T>().to_value();
    without_formats(&mut body);
    body
}

/// Checks what the server reads. It takes more forms of a time than the schema promises, so its own code reads the times
pub fn reader<T: JsonSchema>() -> jsonschema::Validator {
    jsonschema::options().should_validate_formats(false).build(&body_of::<T>()).expect("the schema of a type")
}

fn schema_of<T: Contract>() -> Value {
    let mut body = body_of::<T>();
    let fields = body.as_object_mut().expect("the schema of a type");
    let mut ret = Map::new();
    ret.insert("$id".into(), format!("{URI}{}", T::ID).into());
    for name in ["$schema", "title", "description"] {
        ret.extend(fields.shift_remove_entry(name));
    }
    match T::PARENT {
        Some(parent) => {
            ret.insert("type".into(), "object".into());
            ret.insert("allOf".into(), json!([{"$ref": format!("{URI}{parent}")}, body]));
        }
        None => ret.append(fields),
    }
    ret.into()
}

/// By the identifier
static DOCUMENTS: LazyLock<BTreeMap<String, Value>> = LazyLock::new(|| {
    let types = generated().into_iter().map(|(_, schema)| schema);
    types.chain(contract::instances()).map(|d| (id_of(&d).to_owned(), d)).collect()
});

/// The events. The registry has them from `events.rs`, so they are not in the publication
static EVENTS: LazyLock<BTreeMap<String, Value>> =
    LazyLock::new(|| crate::events::documents().into_iter().map(|d| (id_of(&d).to_owned(), d)).collect());

fn id_of(document: &Value) -> &str {
    let id = document["$id"].as_str().and_then(|id| id.strip_prefix(URI)).or_else(|| document["id"].as_str());
    id.expect("the identifier of a document")
}

fn is_type(id: &str) -> bool {
    id.ends_with('~')
}

/// For the registry of the types. It refuses the instances of the version 0
pub fn publication(_: &GtsPublicationInputs<'_>) -> anyhow::Result<Vec<(GtsId, Value)>> {
    DOCUMENTS.iter().filter(|(id, _)| is_type(id)).map(|(id, d)| Ok((GtsId::try_new(id)?, d.clone()))).collect()
}

pub fn list_json() -> J {
    let list = DOCUMENTS.iter().chain(EVENTS.iter()).map(|(id, d)| {
        obj! {
            "id" => id, "kind" => if is_type(id) { "type" } else { "instance" }, "title" => d["title"].as_str(),
            "description" => d["description"].as_str(),
        }
    });
    J::List(list.collect())
}

pub fn get(id: &str) -> Option<&'static Value> {
    DOCUMENTS.get(id).or_else(|| EVENTS.get(id))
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

/// Checks the values of a type as another program does it
#[cfg(test)]
pub fn validator(id: &str) -> Option<jsonschema::Validator> {
    jsonschema::options().should_validate_formats(true).build(&bundle(id)?).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::contract::{Check, Confirmation, Measure, ProblemKind, Verdict};
    use crate::error::Res;
    use crate::{expectations, growth, rules, schema};

    const CORE: &str = "gts.pt.perftracker.core.";

    fn validator(id: &str) -> jsonschema::Validator {
        super::validator(&format!("{CORE}{id}")).unwrap()
    }

    /// The files are the same as the types. `UPDATE_SCHEMAS=1` writes them
    #[test]
    fn files() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
        let mut names = BTreeSet::new();
        for (name, value) in generated().into_iter().chain([("instances", contract::instances().into())]) {
            let (name, text) = (format!("{name}.json"), serde_json::to_string_pretty(&value).unwrap() + "\n");
            if std::env::var_os("UPDATE_SCHEMAS").is_some() {
                std::fs::write(folder.join(&name), &text).unwrap();
            }
            let old = std::fs::read_to_string(folder.join(&name)).unwrap_or_default();
            assert!(old == text, "schemas/{name} is old: run UPDATE_SCHEMAS=1 cargo test -p perftracker-gear --lib gts");
            names.insert(name);
        }
        let found = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, found);
    }

    #[test]
    fn documents() {
        assert_eq!(DOCUMENTS.len(), 17 + 6 + 9 + 5 + 2 + 3);
        for (id, document) in DOCUMENTS.iter() {
            assert!(GtsId::try_new(id).is_ok(), "{id}");
            if is_type(id) {
                let bundle = bundle(id).unwrap();
                assert!(jsonschema::validator_for(&bundle).is_ok(), "{id}");
                assert!(!bundle.to_string().contains(URI), "{id}");
            } else {
                let kind = id.split_once(".v0~").unwrap().0.strip_prefix(CORE).unwrap();
                assert!(validator(&format!("{kind}.v0~")).is_valid(document), "{id}");
                assert!(id.ends_with(&format!(".{}.v0", document["code"].as_str().unwrap())), "{id}");
            }
        }
        assert!(get("gts.pt.perftracker.core.nothing.v0~").is_none());
        assert!(bundle("gts.pt.perftracker.core.nothing.v0~").is_none());
    }

    #[test]
    fn words() {
        let letters: String = Verdict::ALL.iter().map(|v| v.letter()).collect();
        assert_eq!(letters, "dnupme"); // from the worst one, the pages have the same letters
        assert_eq!(Measure::of("Open connections"), Some(Measure::OpenConnections));
        assert_eq!(Measure::of("orders"), None);
        assert_eq!(serde_json::to_value(Verdict::NotValid).unwrap(), Verdict::NotValid.word().code);
    }

    /// The pages have the same words
    #[test]
    fn pages() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../static/js/pt_new.js");
        let script = std::fs::read_to_string(file).unwrap();
        let line = |name: &str| script.lines().skip_while(|l| !l.starts_with(name)).take(9).collect::<String>();
        let checks: Vec<String> = Check::ALL.iter().map(|c| format!("['{}', ", c.word().title)).collect();
        let places: Vec<_> = checks.iter().map(|c| line("const CHECKS = ").find(c)).collect();
        assert!(places.iter().all(Option::is_some) && places.is_sorted(), "{checks:?} {places:?}");
        for v in Verdict::ALL {
            assert!(
                line("const ANSWER = ").contains(&format!("{}: ['{}'", v.letter(), v.word().title.to_lowercase().replace("ok", "OK"))),
                "{v:?}"
            );
        }
        for k in ProblemKind::ALL {
            assert!(line("const KIND = ").contains(&format!("{}: '{}'", k.word().code, k.word().title)), "{k:?}");
        }
        for c in Confirmation::ALL {
            assert!(line("const CONFIRMED = ").contains(&format!("{}: ['", c.word().code)), "{c:?}");
        }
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
                item(json!({"guard": true, "unsure": true, "value": 75, "verdict": "disproved"})),
                item(json!({"unsure": null})),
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
                item(json!({"unsure": 1})),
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
    fn profiles() {
        compare(
            "profile.v0~",
            |v| contract::read::<Profile>("t", v).map(|_| true),
            &[
                json!({"name": "small"}),
                json!({"name": " small ", "about": null}),
                json!({"name": "a".repeat(64), "about": "b".repeat(512)}),
            ],
            &[
                json!("small"),
                json!({}),
                json!({"name": " "}),
                json!({"name": 5}),
                json!({"name": "a".repeat(65)}),
                json!({"name": "a", "about": 1}),
            ],
        );
        let profile: Profile = contract::read("t", &J::from(&json!({"name": " small ", "about": null, "new": 1}))).unwrap();
        assert_eq!(serde_json::to_value(profile).unwrap(), json!({"name": "small", "about": ""}));
        let infinite = contract::read::<Expected>("t", &obj! {"growth" => "flat", "limit" => f64::INFINITY});
        assert!(format!("{:?}", infinite.unwrap_err()).contains("infinity"));
        let wrong = contract::read::<Expected>("MyTest: 'expected'", &obj! {"growth" => "flat", "threshold" => 1001});
        let text = format!("{:?}", wrong.unwrap_err());
        assert!(
            text.contains("MyTest: 'expected': 'threshold': 1001 is greater than the maximum of 1000. It must be like {'growth'"),
            "{text}"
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
                json!({"slower": {"500000": 60, "0.5": 0, "1e+16": 5}, "scaling": {"until": 8, "efficiency": 0.5}, "connections": {"hold": 50000},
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
