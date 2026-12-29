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
    eq!([kinds("type"), kinds("instance")], [12, 22]);
    for d in all.as_array().unwrap() {
        let id = d["id"].as_str().unwrap();
        let document = t.get(&format!("!/api/v1.0/schema/{id}")).ok().json();
        eq!(document["title"], d["title"]);
        eq!(
            if d["kind"] == "type" { &document["$id"] } else { &document["id"] },
            if d["kind"] == "type" { format!("gts://{id}") } else { id.into() }
        );
    }
    t.get(&format!("!/api/v1.0/schema/{CORE}nothing.v1~")).is(404);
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
        json!({"noise": {"quiet": true, "wait": 0.8, "after": "write", "limit": {"cpu": 0.3, "disk": 6000000}, "samples": [[0, 1.5, 4]]}}),
        json!({"style": {"line": "dashed", "shading": false, "shading_color": "#1767ab", "background_transparency": 50, "new": 1}}),
        json!({"expected": null, "expectations": null, "rules": null, "speedup": null, "noise": null, "style": null}),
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
        json!({"noise": {"loud": true}}),
        json!({"noise": {"samples": [[0, 1]]}}),
        json!({"noise": {"limit": {"cpu": 1}}}),
        json!({"style": {"line": "wavy"}}),
        json!({"style": {"background": "red"}}),
    ] {
        compare(test(fields), false);
    }
}
