//! The suites have sent their results for many years, some of them with odd values: a number in a text, "None" instead of null.
//! `uploads.json` has what the server did with each of them before the uploads got their types in `contract.rs`: the status, the
//! error, or the fields that are not as in the plain job. `UPDATE_UPLOADS=1` writes the file, then look at its changes.
use crate::common::*;

const JOB: &str =
    r#""title": "T", "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T11:00:00+00:00", "project_name": "Test project""#;
const TEST: &str = r#""tag": "read", "scores": [1, 2.5]"#;
const NODE: &str = r#""uuid": "4c7a2c54-0d6f-11ef-9c2a-0242ac120002", "name": "mac""#;

/// The fields of a job. A later field replaces the same one of `JOB`
const JOBS: &str = r#"
"title": ""
"title": null
"title": "None"
"title": 5
"title": 1.0
"title": true
"title": ["a"]
"title": " T "
"job_title": "J"
"job_title": null
"job_title": "null"
"job_title": 7, "title": null
"title": "a\u0000b"
"project_name": 5
"project_name": "None"
"project_name": "Nothing"
"uuid": "0B7A2C54-0D6F-11EF-9C2A-0242AC120002"
"uuid": "0b7a2c540d6f11ef9c2a0242ac120002"
"uuid": "x"
"uuid": 5
"cmdline": 5, "suite_name": null, "suite_ver": 1.10, "author": false, "product_name": {"a": 1}, "product_ver": "null"
"cmdline": "a", "suite_name": "b", "suite_ver": "c", "author": "d", "product_name": "e", "product_ver": "f"
"begin": "2024-04-30 10:00:00+02:00", "end": "2024-04-30T10:00:00Z"
"begin": "2024-04-30T10:00:00"
"begin": "2024-04-30"
"begin": "2024-13-30T10:00:00+00:00"
"begin": 5
"begin": null
"end": "None"
"end": ""
"append": 1
"append": "yes", "is_edited": "no"
"append": 0.0, "is_edited": 1.0
"append": {}, "is_edited": []
"links": ""
"links": "http://a/1"
"links": "{\"a\": \"b\"}"
"links": "{broken"
"links": {"a": 1, "b": null}
"links": 5
"links": "None"
"links": false
"regression_tag": null
"regression_tag": ""
"regression_tag": "None"
"regression_tag": 5
"regression_tag": "nightly"
"env_charts": []
"env_charts": ""
"env_charts": "None"
"env_charts": {}
"env_charts": 0
"env_charts": [" CPU", "api ", "cpu"]
"env_charts": ["cpu", null]
"env_charts": ["gpu", "tpu"]
"env_profile": {}
"env_profile": ""
"env_profile": "None"
"env_profile": {"name": " small ", "about": null}
"env_profile": {"name": "a\u0000b"}
"dashboards": []
"dashboards": ""
"dashboards": ["b", "a", "b"]
"dashboards": ["a b"]
"dashboards": [5]
"dashboards": "a"
"dashboards": {"a": 1}
"dashboards": ["1","2","3","4","5","6","7","8","9","10","11","12","13","14","15","16","17","18","19","20","21"]
"volume": {}
"volume": []
"volume": "x"
"volume": {"values": [{"name": "Tasks", "value": 5}], "at": "2024-04-30T10:00:00+02:00"}
"volume": {"values": [{"name": " Tasks ", "value": " 5 ", "unit": " x "}], "at": "2024-04-30 10:00:00Z", "new": 1}
"volume": {"values": [{"name": "Tasks", "value": 5.0, "unit": null, "new": 1}], "at": "2024-04-30T10:00:00.5Z"}
"volume": {"values": [{"name": "Tasks", "value": 12345678901234567890}], "at": "2024-04-30T10:00:00Z"}
"volume": {"values": [{"name": "Tasks", "value": NaN}]}
"volume": {"values": [{"name": "Tasks", "value": true}]}
"volume": {"values": [{"name": "Tasks", "value": " "}]}
"volume": {"values": [{"name": " ", "value": 1}]}
"volume": {"values": [{"name": 5, "value": 1}]}
"volume": {"values": [{"name": "Tasks", "value": 1, "unit": 5}]}
"volume": {"values": [{"name": "Tasks", "value": 1}], "at": "2024-04-30T10:00:00"}
"volume": {"values": [{"name": "Tasks", "value": 1}], "at": "now"}
"volume": {"values": [{"name": "Tasks", "value": 1}], "at": 5}
"volume": {"values": {"name": "Tasks", "value": 1}}
"planned_tests": ""
"planned_tests": {}
"planned_tests": [{"tag": "a", "group": null, "categories": []}, {"tag": "b", "group": "g", "categories": ["", "1"], "new": 1}]
"planned_tests": [{"tag": "", "categories": []}]
"planned_tests": [{"tag": "a", "group": 0, "categories": []}]
"planned_tests": [{"tag": "a", "categories": null}]
"planned_tests": [{"tag": 5, "categories": []}]
"planned_tests": [{"tag": " a ", "group": " ", "categories": [" 1 "]}]
"tests": null
"tests": ""
"tests": "None"
"tests": "[]"
"tests": "[{\"tag\": \"t\", \"score\": 1}]"
"tests": [{}]
"tests": {}
"env_nodes": null
"env_nodes": "None"
"env_nodes": "[]"
"env_nodes": {}
"#;

const TESTS: &str = r##"
"tag": null
"tag": ""
"tag": "None"
"tag": 5
"tag": " a "
"uuid": null
"uuid": ""
"uuid": "x"
"uuid": 5
"seq_num": 7
"seq_num": "7"
"seq_num": " 7 "
"seq_num": 7.9
"seq_num": true
"seq_num": null
"seq_num": ""
"seq_num": "None"
"seq_num": [1]
"seq_num": -1
"seq_num": 2147483648
"group": 5, "category": 8, "description": false, "binary": 1.5, "cmdline": ["a"], "metrics": 5
"group": null, "category": null, "description": null, "binary": null, "cmdline": null, "metrics": null
"group": "None", "category": "null", "metrics": "None"
"metrics": ""
"status": null
"status": ""
"status": "None"
"status": "failed"
"status": "SKIPPED"
"status": 5
"score": 5
"score": "5.5"
"score": true
"score": "x"
"score": [1]
"score": "None"
"score": 1e101
"score": NaN
"score": "NaN"
"scores": null
"scores": []
"scores": "[1, 2]"
"scores": "None"
"scores": "x"
"scores": 5
"scores": {"a": 1}
"scores": ["1"]
"scores": [true]
"scores": [1e101]
"scores": [Infinity]
"scores": [0, -1.0, 1e-300]
"status": "FAILED", "scores": null
"status": "FAILED", "scores": []
"status": "FAILED", "score": "x"
"status": "FAILED", "score": 5
"status": "FAILED", "score": 5, "scores": ["x"]
"deviations": null
"deviations": []
"deviations": [0.5]
"deviations": [1, 2, 3]
"deviations": "[1]"
"deviations": ["x"]
"deviations": 5
"links": null, "attribs": null
"links": {"a": 1}, "attribs": {"a": [1, null]}
"links": "{\"a\": 1}", "attribs": "None"
"links": "http://a"
"links": []
"attribs": ""
"attribs": "[1]"
"less_better": 1
"less_better": "true"
"less_better": "TRUE"
"less_better": "None"
"less_better": [1]
"begin": "2024-04-30T10:00:00Z", "end": "2024-04-30T10:00:05Z"
"begin": "2024-04-30T10:00:00Z"
"begin": "2024-04-30T10:00:00"
"begin": "x"
"begin": 5
"begin": null, "end": "None"
"loops": 5.9
"loops": "5"
"loops": "5.9"
"loops": -5
"loops": null
"loops": 1e30
"loops": NaN
"loops": [1]
"samples": 0
"samples": "9"
"samples": null
"samples": false
"samples": 99999999999
"errors": 5, "warnings": -5
"errors": ["a", "b"], "warnings": {"a": 1}
"errors": "[1, 2, 3]", "warnings": "{\"a\": 1}"
"errors": null, "warnings": "None"
"errors": "\"abc\""
"errors": "abc"
"errors": 1.5
"errors": true
"errors": 99999999999
"duration_sec": 5.9
"duration_sec": "5"
"duration_sec": 0, "begin": "2024-04-30T10:00:00Z", "end": "2024-04-30T10:00:05Z"
"duration_sec": -5
"duration_sec": "x"
"duration_sec": NaN
"duration_sec": 1e20
"duration_sec": null
"expected": {"growth": "flat"}
"expected": {}
"expected": "flat"
"expected": "None"
"expectations": []
"expectations": "None"
"rules": {}
"rules": "None"
"speedup": {}
"speedup": null
"speedup": {"8": 4, "2": 1.5}
"speedup": {"08": 4}
"speedup": {"1": 4}
"speedup": {"8": 0}
"speedup": {"8": "4"}
"speedup": {"8": NaN}
"speedup": {"8": 1000001}
"speedup": {"1234567890": 1}
"speedup": {"999999999": 1000000}
"speedup": []
"speedup": "None"
"style": {}
"style": null
"style": {"line": null}
"style": {"line": "dashed", "shading": false, "shading_color": "#1767AB", "shading_transparency": 0, "background": "#000000", "background_transparency": 100, "new": 1}
"style": {"background": "#000000", "line": "solid"}
"style": {"line": "Dashed"}
"style": {"shading": 1}
"style": {"shading_color": "red"}
"style": {"shading_color": "#1767ab\n"}
"style": {"shading_transparency": 50.0}
"style": {"shading_transparency": 101}
"style": {"shading_transparency": "5"}
"style": []
"style": "None"
"background_load": {}
"background_load": null
"background_load": {"quiet": null, "wait": null, "after": null, "limit": null, "samples": null}
"background_load": {"quiet": true, "wait": 5, "after": " a ", "limit": {"cpu": 1, "disk": 2.5, "new": 1}, "samples": [[0, 1, 2.5], []]}
"background_load": {"quiet": true, "wait": 5, "after": " a ", "limit": {"cpu": 1, "disk": 2.5, "new": 1}, "samples": [[0, 1, 2.5], [1, 2, 3]]}
"background_load": {"quiet": 0}
"background_load": {"wait": -0.1}
"background_load": {"wait": 1e13}
"background_load": {"wait": "5"}
"background_load": {"limit": {}}
"background_load": {"limit": {"cpu": 1, "disk": null}}
"background_load": {"limit": {"cpu": 1, "disk": Infinity}}
"background_load": {"samples": [[1, 2, 3, 4]]}
"background_load": {"samples": [[1, 2, -3]]}
"background_load": {"samples": [[1, 2, NaN]]}
"background_load": {"new": 1}
"background_load": []
"background_load": "None"
"new": 1
"##;

const NODES: &str = r#"
"new": 1
"uuid": "4C7A2C54-0D6F-11EF-9C2A-0242AC120002"
"uuid": "x"
"uuid": null
"name": null
"name": ""
"name": " mac "
"name": 5
"name": true
"name": "None"
"name": "a\u0000b"
"version": 5, "ip": 1.5, "hostname": " h ", "params": "p", "cpus_topology": "t", "links": "l"
"version": "", "ip": "", "hostname": "", "params": "", "cpus_topology": "", "links": ""
"version": null
"params": null, "cpus_topology": null, "cpus": null, "node_type": null, "hw_uuid": null
"links": {"a": 1}
"ip": "123456789012345678901234567890123"
"cpus": "8", "ram_mb": 8.0, "disk_gb": " 8 ", "disk_iops": -8, "disk_mbps": "8.00"
"cpus": 8.5
"cpus": ""
"cpus": true
"cpus": 2147483648
"cpus": -2147483649, "name": null
"node_type": "Host"
"node_type": 5
"node_type": ""
"node_type": ["a"]
"hw_uuid": "x"
"hw_uuid": 5
"software": null
"software": {}
"software": {"a": " 1 ", "b": 1, "c": 1.5}
"software": {"a": null}
"software": {"a": true}
"software": []
"children": null
"children": []
"children": {}
"children": [5]
"children": [{"name": "a"}]
"children": [{"uuid": "5c7a2c54-0d6f-11ef-9c2a-0242ac120002", "name": "vm", "cpus": "2", "children": [{"uuid": "6c7a2c54-0d6f-11ef-9c2a-0242ac120002", "name": "container"}]}]
"children": [{"uuid": "5c7a2c54-0d6f-11ef-9c2a-0242ac120002"}]
"#;

/// The second upload of a job that has everything
const SECOND: &str = r#"
"new": 1
"append": true
"is_edited": true
"append": true, "is_edited": true
"append": true, "env_charts": null, "env_profile": null, "volume": null, "dashboards": null, "planned_tests": null, "author": null
"is_edited": true, "env_charts": null, "env_profile": null, "volume": null, "dashboards": null, "planned_tests": null, "author": null
"append": true, "regression_tag": "second"
"append": true, "regression_tag": null
"append": true, "author": "you", "env_nodes": [], "end": "2024-04-30T12:00:00+00:00"
"#;
const FIRST: &str = r#""env_charts": ["cpu"], "env_profile": {"name": "small"}, "dashboards": ["a"], "author": "me", "regression_tag": "first",
    "volume": {"at": "2024-04-30T10:00:00Z", "values": [{"name": "Tasks", "value": 5}]}, "planned_tests": [{"tag": "a", "categories": []}],
    "env_nodes": [{"uuid": "4c7a2c54-0d6f-11ef-9c2a-0242ac120002", "name": "mac"}], "tests": [{"tag": "read", "score": 5}]"#;

/// Without the numbers and the times that are not the same in another run
fn clean(value: &mut Value) {
    match value {
        Value::Object(o) => {
            for name in ["id", "upload", "heartbeat", "project", "regression_linked", "parent", "job"] {
                o.remove(name);
            }
            if o.contains_key("tag") || o.contains_key("tests") {
                o.remove("uuid");
            }
            if let Some(tag) = o.get("regression_original").map(|r| r["tag"].clone()) {
                o.insert("regression_original".into(), tag);
            }
            // The volume without a time was measured now
            if o.get("at").and_then(Value::as_str).is_some_and(|at| !at.starts_with("2024")) {
                o.insert("at".into(), "now".into());
            }
            o.values_mut().for_each(clean);
        }
        Value::Array(a) => a.iter_mut().for_each(clean),
        // The databases write a very big number differently: 12345678901234567000 and 1.2345678901234567e+19
        Value::Number(n) if n.as_i64().is_none() => *value = json!(n.as_f64()),
        _ => {}
    }
}

fn send(t: &T, fields: &str) -> R {
    t.post("/job/", Body::Raw(format!("{{{fields}}}").into_bytes(), "application/json"))
}

/// What is not the same as in the plain job. Of the lists of the tests and nodes, only their only item
fn changes(new: &Value, plain: &Value) -> Value {
    let Some(new) = new.as_object() else { return new.clone() };
    let mut ret = serde_json::Map::new();
    for (name, value) in new {
        let old = &plain[name];
        let one = |v: &Value| v.as_array().filter(|a| a.len() == 1).map(|a| a[0].clone());
        if value != old {
            let value = match (one(value), one(old)) {
                (Some(new), Some(old)) if name == "tests" || name == "env_nodes" => json!([changes(&new, &old)]),
                _ => value.clone(),
            };
            ret.insert(name.clone(), value);
        }
    }
    ret.into()
}

#[test]
fn odd_uploads() {
    let t = T::new();
    let fetch = |uuid: &str| {
        let id = t.one(&format!(
            "SELECT id FROM perftracker_jobmodel WHERE uuid = '{}'",
            if t.is_postgres() { uuid.into() } else { uuid.replace('-', "") }
        ));
        let mut job = t.json(&format!("~/job/{id}?as_json=1"));
        clean(&mut job);
        job
    };
    let outcome = |r: R, uuid: &str, plain: &Value| {
        if r.status != 200 {
            return json!({"status": r.status, "error": r.text().replace(uuid, "UUID")});
        }
        // The case has its own uuid
        if t.count("jobmodel") > 0 && !r.text().is_empty() { changes(&fetch(uuid), plain) } else { Value::Null }
    };
    let id = uuid();
    let job = format!("\"uuid\": \"{id}\", {JOB}");
    send(&t, &format!("{job}, \"tests\": [{{{TEST}}}], \"env_nodes\": [{{{NODE}}}]")).ok();
    let plain = fetch(&id);
    let schema = crate::gts::validator(&t, "job.v0~");
    // What the published schema accepts, but the server does not
    let mut broken = vec![];
    let mut found = serde_json::Map::new();
    let lines = |text: &'static str| text.lines().filter(|l| !l.is_empty());
    let list = lines(JOBS).map(|l| ("job", l)).chain(lines(TESTS).map(|l| ("test", l))).chain(lines(NODES).map(|l| ("node", l)));
    for (kind, line) in list {
        let own = |kind_: &str| if kind == kind_ { format!(", {line}") } else { String::new() };
        let id = if line.contains("0B7A") || line.contains("0b7a") { "0b7a2c54-0d6f-11ef-9c2a-0242ac120002".to_owned() } else { uuid() };
        let body = format!(
            "\"uuid\": \"{id}\", {JOB}, \"tests\": [{{{TEST}{}}}], \"env_nodes\": [{{{NODE}{}}}]{}",
            own("test"),
            own("node"),
            own("job")
        );
        let r = send(&t, &body);
        let is_right = serde_json::from_str(&format!("{{{body}}}")).is_ok_and(|v| schema.is_valid(&v));
        if is_right && r.status != 200 {
            broken.push(line);
        }
        found.insert(format!("{kind}: {line}"), outcome(r, &id, &plain));
    }
    for line in lines(SECOND) {
        let id = uuid();
        send(&t, &format!("\"uuid\": \"{id}\", {JOB}, {FIRST}")).ok();
        let first = fetch(&id);
        let r = send(&t, &format!("\"uuid\": \"{id}\", {JOB}, \"tests\": [{{\"tag\": \"write\", \"score\": 1}}], {line}"));
        found.insert(format!("second: {line}"), outcome(r, &id, &first));
    }
    // A schema does not know the projects, a JSON inside of a text, and which characters the database can't store
    broken.retain(|line| !["\\u0000", r#""project_name": "Nothing""#, "{broken"].iter().any(|known| line.contains(known)));
    assert!(broken.is_empty(), "the schema accepts what the server refuses: {broken:#?}");
    let found = Value::Object(found);
    if std::env::var_os("UPDATE_UPLOADS").is_some() {
        std::fs::write("tests/e2e/uploads.json", serde_json::to_string_pretty(&found).unwrap() + "\n").unwrap();
        return;
    }
    let old: Value = serde_json::from_str(include_str!("uploads.json")).unwrap();
    let (old, found) = (old.as_object().unwrap(), found.as_object().unwrap());
    let wrong: Vec<String> = found
        .iter()
        .filter(|(line, new)| old.get(*line) != Some(new))
        .map(|(line, new)| format!("{line}\n     got: {new}\nexpected: {}", old.get(line).unwrap_or(&Value::Null)))
        .collect();
    assert!(wrong.is_empty() && old.len() == found.len(), "{} are not as before:\n{}", wrong.len(), wrong.join("\n"));
}
