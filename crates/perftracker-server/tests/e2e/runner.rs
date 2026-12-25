//! The requests of the real client, perftrackerlib 0.2.1. They were recorded once: the suites are in Python, the server is not.
use crate::common::*;

/// Sends the requests up to the end of this step
fn replay(t: &T, step: &str) {
    let all: Vec<Value> = serde_json::from_str(include_str!("perftrackerlib.json")).unwrap();
    let mut is_it = false;
    for r in &all {
        if let Some(name) = r["step"].as_str() {
            is_it = name == step;
            continue;
        }
        if !is_it {
            continue;
        }
        let text = |key: &str| r[key].as_str().unwrap_or("");
        let path = text("path").replace("/api/v1.0/1/", &format!("{}/", t.api));
        let bytes = match text("hex") {
            "" => text("body")
                .replace("Default project", "Test project")
                .replace("\"project_id\": 1,", &format!("\"project_id\": {},", t.project))
                .into_bytes(),
            hex => (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect(),
        };
        let kind: &'static str = text("type").to_owned().leak();
        // The client sends its results without a type
        let body = if bytes.is_empty() { Body::Nothing } else { Body::Raw(bytes, kind) };
        t.send(text("method"), &format!("!{path}"), body).is(r["status"].as_u64().unwrap() as u16);
    }
}

fn last_job(t: &T) -> Value {
    t.json(&format!("/job/{}", t.last("jobmodel")))
}

#[test]
fn a_suite_with_heartbeats() {
    let t = T::new();
    replay(&t, "run");
    let job = last_job(&t);
    eq!(
        pick(&job, "title suite_name suite_ver product_name product_ver cmdline tests_total tests_errors"),
        ["My job", "Suite", "1", "App", "2", "suite.py", 2, 1]
    );
    eq!(pick(&job["status"], "name percent"), ["COMPLETED", 25]);
    eq!(serde_json::from_str::<Value>(job["links"].as_str().unwrap()).unwrap(), {"CI": "https://ci.example.com/1"});
    eq!(t.sql("SELECT tag, category, avg_score FROM perftracker_testmodel ORDER BY seq_num"), [["read", "1 thread", 2], ["write", "", 5]]);
    replay(&t, "abort");
    eq!(pick(&last_job(&t)["status"], "name message"), ["ABORTED", "why"]);
}

#[test]
fn nodes_plan_and_append() {
    let t = T::new();
    replay(&t, "nodes");
    let node = only(&last_job(&t)["env_node"]).clone();
    let child = only(&node["children"]);
    let shown = |n: &Value| json!([n["name"], n["node_type"]["name"], n["cpus"], n["ram_mb"]]);
    eq!([shown(&node), shown(child)], [["s1", "Host", 8, 32768], ["vm1", "KVM VM", 2, 4096]]);
    let plan = t.one("SELECT CAST(planned_tests AS text) FROM perftracker_jobmodel");
    eq!(serde_json::from_str::<Value>(plan.as_str().unwrap()).unwrap(), [{"tag": "read", "group": "disk", "categories": ["1", "2", "3"]}]);
    replay(&t, "append");
    eq!(t.sql("SELECT tag FROM perftracker_testmodel ORDER BY tag"), [["hash"], ["read"]]);
    replay(&t, "refused");
    eq!(t.count("jobmodel"), 1);
}

#[test]
fn a_file() {
    let t = T::new();
    replay(&t, "nodes");
    replay(&t, "artifact");
    let file = only(&last_job(&t)["artifacts"]).clone();
    eq!(pick(&file, "filename description"), ["my.log", "New"]);
    eq!(t.get(&format!("/artifact_content/{}", file["uuid"].as_str().unwrap())).ok().text(), "line\n".repeat(1000));
}
