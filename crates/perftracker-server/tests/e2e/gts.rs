//! The types of the Global Type System. The server does not start if the registry refuses one of them
use crate::common::*;

const CORE: &str = "gts.pt.perftracker.core.";

pub fn validator(t: &T, id: &str) -> jsonschema::Validator {
    let schema = t.get(&format!("!/api/v1.0/schema/{CORE}{id}?bundle=1")).ok().json();
    jsonschema::options().should_validate_formats(true).build(&schema).unwrap()
}

#[track_caller]
pub fn check(schema: &jsonschema::Validator, value: &Value) {
    let errors: Vec<String> = schema.iter_errors(value).map(|e| format!("{}: {e}", e.instance_path())).collect();
    assert!(errors.is_empty(), "{errors:?}: {value}");
}

#[test]
fn types() {
    let t = T::new();
    let all = t.get("!/api/v1.0/schema/").ok().json();
    let kinds = |kind: &str| all.as_array().unwrap().iter().filter(|d| d["kind"] == kind).count();
    // 2 types and the topic are of the events
    eq!([kinds("type"), kinds("instance")], [17, 23]);
    for d in all.as_array().unwrap() {
        let id = d["id"].as_str().unwrap();
        let document = t.get(&format!("!/api/v1.0/schema/{id}")).ok().json();
        eq!(document["title"], d["title"]);
        eq!(
            if d["kind"] == "type" { &document["$id"] } else { &document["id"] },
            if d["kind"] == "type" { format!("gts://{id}") } else { id.into() }
        );
    }
    t.get(&format!("!/api/v1.0/schema/{CORE}nothing.v0~")).is(404);
    t.get("!/api/v1.0/schema/job").is(404);
}

/// What the real client has sent, see `runner.rs`
#[test]
fn uploads_of_the_client() {
    let t = T::new();
    let (job, test) = (validator(&t, "job.v0~"), validator(&t, "test.v0~"));
    let all: Vec<Value> = serde_json::from_str(include_str!("perftrackerlib.json")).unwrap();
    let mut jobs = 0;
    for r in all.iter().filter(|r| r["status"] == 200) {
        let Ok(body) = serde_json::from_str::<Value>(r["body"].as_str().unwrap_or("")) else { continue };
        if r["method"] == "POST" && r["path"].as_str().unwrap().ends_with("/job/") {
            jobs += 1;
            check(&job, &body);
        }
        body["tests"].as_array().into_iter().flatten().for_each(|b| check(&test, b));
    }
    assert!(jobs > 2, "{jobs}");
}

/// The schema and the server accept and refuse the same
#[test]
fn uploads() {
    let t = T::new();
    let schema = validator(&t, "job.v0~");
    let compare = |fields: Value, is_right: bool| {
        let job = merge(
            json!({"uuid": uuid(), "project_name": "Test project", "job_title": "My job", "begin": "2024-04-30T10:00:00+00:00",
                   "end": "2024-04-30T11:00:00+00:00", "tests": []}),
            fields,
        );
        assert_eq!(schema.is_valid(&job), is_right, "the schema: {job}");
        t.post("/job/", job).is(if is_right { 200 } else { 400 });
    };
    let node = || json!({"uuid": uuid(), "name": "mac"});
    for fields in [
        json!({}),
        json!({"job_title": null, "title": "Other"}),
        json!({"env_profile": {"name": "small", "about": "2 vCPU"}, "env_charts": ["cpu", "api"], "dashboards": ["my-product"]}),
        json!({"env_profile": null, "env_charts": null, "dashboards": null, "volume": null, "planned_tests": null, "links": null}),
        json!({"links": {"CI": "https://ci.example.com/1"}, "author": "me", "something": "new"}),
        json!({"volume": {"at": "2024-04-30T10:00:00+00:00", "values": [{"name": "Tasks", "value": 1000}, {"name": "Size", "value": "1.5", "unit": "GB"}]}}),
        json!({"planned_tests": [{"tag": "read", "group": "disk", "categories": ["1", "2"]}]}),
        json!({"env_nodes": [merge(node(), json!({"cpus": 8, "ram_mb": 32768, "software": {"PostgreSQL": "18"}, "children": [node()]}))]}),
    ] {
        compare(fields, true);
    }
    for fields in [
        json!({"project_name": null}),
        json!({"job_title": null}),
        json!({"begin": null}),
        json!({"end": "yesterday"}),
        json!({"env_profile": {"about": "2 vCPU"}}),
        json!({"env_profile": {"name": "x".repeat(65)}}),
        json!({"env_charts": ["gpu"]}),
        json!({"dashboards": ["a b"]}),
        json!({"volume": {"values": []}}),
        json!({"volume": {"values": [{"name": "Tasks", "value": null}]}}),
        json!({"planned_tests": [{"tag": "read"}]}),
        json!({"env_nodes": [{"name": "mac"}]}),
        json!({"env_nodes": ["mac"]}),
    ] {
        compare(fields, false);
    }

    let test = |fields: Value| json!({"tests": [merge(json!({"tag": "read", "scores": [1, 2.5]}), fields)]});
    for fields in [
        json!({}),
        json!({"scores": null, "score": 5}),
        json!({"status": "FAILED", "scores": []}),
        json!({"group": "disk", "category": "1", "metrics": "ms", "less_better": true, "errors": ["a", "b"], "warnings": 1, "loops": 10}),
        json!({"begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T10:00:05Z", "duration_sec": 5, "attribs": {"a": 1}, "links": {}}),
        json!({"expected": {"growth": "flat", "threshold": 10}, "rules": {"errors_allowed": 1}, "speedup": {"8": 4, "64": 12.5}}),
        json!({"expectations": [{"what": "CPU: client", "op": "<", "bound": 70, "guard": true, "value": 12, "verdict": "proved"}]}),
        json!({"background_load": {"quiet": true, "wait": 0.8, "after": "write", "limit": {"cpu": 0.3, "disk": 6000000}, "samples": [[0, 1.5, 4]]}}),
        json!({"style": {"line": "dashed", "shading": false, "shading_color": "#1767ab", "background_transparency": 50, "new": 1}}),
        json!({"expected": null, "expectations": null, "rules": null, "speedup": null, "background_load": null, "style": null}),
    ] {
        compare(test(fields), true);
    }
    for fields in [
        json!({"tag": null}),
        json!({"scores": null}),
        json!({"scores": []}),
        json!({"scores": ["1"]}),
        json!({"status": "OK"}),
        json!({"expected": {"growth": "up"}}),
        json!({"expectations": {}}),
        json!({"rules": {"faster": 1}}),
        json!({"speedup": {"1": 1}}),
        json!({"speedup": {"8": 0}}),
        json!({"background_load": {"loud": true}}),
        json!({"background_load": {"samples": [[0, 1]]}}),
        json!({"background_load": {"limit": {"cpu": 1}}}),
        json!({"style": {"line": "wavy"}}),
        json!({"style": {"background": "red"}}),
    ] {
        compare(test(fields), false);
    }
}

/// The API returns the same types as it takes, with all fields
#[test]
fn responses() {
    let t = T::new();
    let load = json!({"what": "CPU: client", "op": "<", "bound": 70});
    let test = json!({"tag": "read", "scores": [1, 2.5], "expected": {"growth": "flat", "strict": null, "limit": 5}, "expectations": [load],
                      "rules": {"slower": {"500000": 60}, "scaling": null, "errors_allowed": 1}});
    t.upload(json!({"uuid": uuid(), "env_profile": {"name": " small "}, "tests": [test]})).ok();
    let job = t.one("SELECT id FROM perftracker_jobmodel");
    let profile = t.json(&format!("/job/{job}"))["env_profile"].clone();
    check(&validator(&t, "profile.v0~"), &profile);
    eq!(profile, json!({"name": "small", "about": ""}));
    let test = t.json(&format!("/job/{job}/group/0/test/{}", t.one("SELECT id FROM perftracker_testmodel")));
    for (field, id, value) in [
        ("expected", "growth", json!({"growth": "flat", "threshold": null, "limit": 5.0})),
        ("rules", "rules", json!({"slower": {"500000": 60}, "errors_allowed": 1.0})),
        (
            "expectations",
            "load",
            json!([{"what": "CPU: client", "op": "<", "bound": 70, "unit": "", "because": "", "guard": false, "value": null,
                    "verdict": "not_measured"}]),
        ),
    ] {
        eq!(test[field], value);
        let one = if value.is_array() { &test[field][0] } else { &test[field] };
        check(&validator(&t, &format!("expectation.v0~pt.perftracker.expectation.{id}.v0~")), one);
    }
}

/// The parts of a job and of a test that have no own type: a downloaded job has them as they were uploaded, with all fields
#[test]
fn parts() {
    let t = T::new();
    let background_load =
        json!({"quiet": true, "wait": 5.0, "after": "write", "limit": {"cpu": 0.5, "disk": 1.0}, "samples": [[0, 1, 2.5]]});
    let test = json!({"background_load": background_load, "style": {"line": "dotted", "shading_transparency": 50}, "speedup": {"8": 4, "64": 12.5}});
    let volume = json!({"at": "2024-04-30T10:00:00+00:00", "values": [{"name": "Tasks", "value": 5, "unit": ""}, {"name": "Size", "value": "1.5", "unit": "GB"}]});
    let planned = json!([{"tag": "read", "group": "", "categories": ["1"]}]);
    let node = json!({"uuid": uuid(), "name": "host", "version": "1", "ip": "::1", "hostname": "h", "params": "p", "cpus": 8, "cpus_topology": "t",
                      "ram_mb": 5, "disk_gb": 6, "disk_iops": 7, "disk_mbps": 8, "links": "l", "software": {"PostgreSQL": "18"}});
    let child = json!({"uuid": uuid(), "name": "vm", "children": [{"uuid": uuid(), "name": "container"}]});
    let job = json!({"volume": volume, "planned_tests": planned, "env_charts": ["api", "cpu"], "dashboards": ["b", "a"],
                     "env_nodes": [merge(node.clone(), json!({"node_type": "Host", "children": [child]}))],
                     "tests": [merge(json!({"tag": "read", "scores": [1]}), test.clone())]});
    t.upload(job.clone()).ok();
    let saved = t.json(&format!("~/job/{}?as_json=1", t.one("SELECT id FROM perftracker_jobmodel")));
    for name in ["volume", "planned_tests", "env_charts", "dashboards"] {
        assert_eq!(saved[name], job[name], "{name}");
    }
    for (name, value) in test.as_object().unwrap() {
        assert_eq!(saved["tests"][0][name], *value, "{name}");
    }
    let nodes = saved["env_nodes"].as_array().unwrap();
    for (name, value) in node.as_object().unwrap() {
        assert_eq!(nodes[0][name], *value, "{name}");
    }
    let tree: Vec<_> = nodes.iter().map(|n| (&n["name"], nodes.iter().find(|p| p["id"] == n["parent"]).map(|p| &p["name"]))).collect();
    assert_eq!(tree, [(&json!("host"), None), (&json!("vm"), Some(&json!("host"))), (&json!("container"), Some(&json!("vm")))]);
}

/// A wrong upload says which test and which field is wrong, and how to write it. Nothing is saved
#[test]
fn errors() {
    let t = T::new();
    for (fields, words) in [
        (json!({"expected": {"growth": "flat", "threshold": 1001}}), ["read: 'expected'", "'threshold'", "1001", "'growth': 'flat'"]),
        (json!({"rules": {"scaling": {"until": "8", "efficiency": 1}}}), ["read: 'rules'", "'scaling/until'", "number", "'hold': 50000"]),
        (json!({"rules": {"faster": 1}}), ["read: 'rules'", "faster", "", "'slower'"]),
        (json!({"expectations": [{"what": "CPU", "op": "!=", "bound": 1}]}), ["read: 'expectations'", "'op'", "!=", "< <= > >= ="]),
        (
            json!({"expectations": [{"what": "CPU", "op": "<", "bound": 1, "verdict": "proved"}]}),
            ["read: 'expectations'", "", "", "has the measured 'value'"],
        ),
    ] {
        let r = t.upload(json!({"uuid": uuid(), "tests": [merge(json!({"tag": "read", "scores": [1]}), fields)]})).is(400);
        for word in words {
            assert!(r.text().contains(word), "{word}: {}", r.text());
        }
    }
    let r = t.upload(json!({"uuid": uuid(), "env_profile": {"name": "x".repeat(1000)}})).is(400);
    assert!(r.text().contains("'env_profile'") && r.text().len() < 600, "{}", r.text());
    eq!([t.count("jobmodel"), t.count("testmodel")], [0, 0]);
}
