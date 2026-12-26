//! /mcp
use crate::common::*;
use crate::status::Runner;

fn ask(web: &Web, method: &str, params: Value) -> Value {
    let answer = web.post("!/mcp", json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})).ok().json();
    eq!(pick(&answer, "jsonrpc id"), ["2.0", 7]);
    answer
}

/// What a tool answers, or the text of its error
fn call(web: &Web, tool: &str, args: Value) -> Result<Value, String> {
    let result = ask(web, "tools/call", json!({"name": tool, "arguments": args}))["result"].clone();
    let text = result["content"][0]["text"].as_str().unwrap().to_owned();
    if result["isError"] == true { Err(text) } else { Ok(serde_json::from_str(&text).unwrap()) }
}

fn run(t: &T, title: &str, scores: [i32; 3]) -> i64 {
    let test = |tag: &str, less: bool, score: i32| json!({"tag": tag, "group": "disk", "category": "10 files", "scores": [score], "less_better": less, "metrics": "ms"});
    let mut tests = vec![test("read", true, scores[0]), test("write", false, scores[1]), test("sync", false, scores[2])];
    tests[2]["errors"] = json!(2);
    tests[0]["attribs"] = json!({"depth": "4"});
    t.job(json!({"job_title": title, "suite_name": "fs", "tests": tests}))
}

#[test]
fn protocol() {
    let t = T::new();
    let hello = |version: &str| ask(&t, "initialize", json!({"protocolVersion": version, "capabilities": {}}))["result"].clone();
    eq!(hello("2025-06-18")["protocolVersion"], "2025-06-18");
    eq!(hello("1999-01-01")["protocolVersion"], "2025-11-25");
    eq!(pick(&hello("2025-06-18")["serverInfo"], "name version"), ["perftracker", env!("CARGO_PKG_VERSION")]);
    eq!(ask(&t, "ping", json!({}))["result"], {});
    eq!(ask(&t, "resources/list", json!({}))["error"]["code"], -32601);
    eq!(ask(&t, "tools/call", json!({"name": "nope"}))["error"]["code"], -32602);
    let tools = ask(&t, "tools/list", json!({}))["result"]["tools"].clone();
    for tool in tools.as_array().unwrap() {
        assert!(tool["description"].is_string() && tool["inputSchema"]["type"] == "object", "{tool}");
        let changes = ["create_problem", "pause_job", "resume_job", "stop_job"].contains(&tool["name"].as_str().unwrap());
        eq!(tool["annotations"]["readOnlyHint"], !changes);
    }
    // A notification has no answer
    let r = t.post("!/mcp", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is(202);
    eq!(r.text(), "");
    t.get("!/mcp").is(405);
    t.post("!/mcp", Body::Raw(b"{".to_vec(), "application/json")).is(400).has("-32700");
    t.post("!/mcp", json!([])).is(400).has("-32600");
    t.post("!/mcp", Body::Raw(b"{}".to_vec(), "text/plain")).is(415);
    // Another site can't use the browser of a user
    let mut other = t.browser();
    other.headers.push(("Origin", "http://evil.com".into()));
    other.post("!/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})).is(403);
    let mut old = t.browser();
    old.headers.push(("MCP-Protocol-Version", "1999-01-01".into()));
    old.post("!/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})).is(400);
}

#[test]
fn jobs_and_results() {
    let t = T::new();
    let (a, b) = (run(&t, "Before", [100, 100, 5]), run(&t, "After the change", [120, 110, 5]));
    let jobs = call(&t, "list_jobs", json!({})).unwrap();
    eq!(each(&jobs["jobs"], "id"), [b, a]); // the newest is the first
    eq!(pick(&jobs["jobs"][0], "title suite_name status tests_total project"), ["After the change", "fs", "COMPLETED", 3, "Test project"]);
    eq!(each(&call(&t, "list_jobs", json!({"search": "before"})).unwrap()["jobs"], "id"), [a]);
    eq!(call(&t, "list_jobs", json!({"suite": "x"})).unwrap()["total"], 0);
    eq!(pick(&call(&t, "get_job", json!({"job_id": a})).unwrap(), "id title"), [a, "Before"]);
    assert!(call(&t, "get_job", json!({"job_id": 999})).unwrap_err().contains("exist"));

    let results = |more: Value| call(&t, "get_results", merge(json!({"job_ids": [a, b]}), more)).unwrap();
    let all = results(json!({}));
    eq!(each(&all["jobs"], "id"), [a, b]);
    eq!(all["total"], 3);
    let of = |tag: &str| all["tests"].as_array().unwrap().iter().find(|r| r["test"] == tag).unwrap().clone();
    eq!(pick(&of("read"), "group x metrics less_better"), ["disk", "10 files", "ms", true]);
    eq!(pick(&of("read")["results"][0], "job_id score change_percent"), [a, 100, null]);
    eq!(pick(&of("read")["results"][1], "job_id score change_percent worse"), [b, 120, 20.0, true]);
    eq!(pick(&of("write")["results"][1], "change_percent worse"), [10.0, false]);
    eq!(of("sync")["results"][0]["errors"], 2);
    // The first one is the baseline, in any order
    let other = call(&t, "get_results", json!({"job_ids": [b, a], "search": "WRITE disk"})).unwrap();
    eq!(pick(&other["tests"][0]["results"][1], "job_id change_percent worse"), [a, -9.1, true]);
    eq!(each(&results(json!({"worse_by_percent": 5}))["tests"], "test"), ["read"]);
    eq!(results(json!({"worse_by_percent": 21}))["total"], 0);
    eq!(each(&results(json!({"errors_only": true}))["tests"], "test"), ["sync"]);
    let page = results(json!({"limit": 1, "offset": 2}));
    eq!([page["total"].clone(), json!(page["tests"].as_array().unwrap().len())], [3, 1]);
    assert!(call(&t, "get_results", json!({"job_ids": [a, 999]})).unwrap_err().contains("999"));
    assert!(call(&t, "get_results", json!({})).unwrap_err().contains("'job_ids' is required"));

    let test = of("read")["results"][1]["test_id"].clone();
    eq!(pick(&call(&t, "get_test", json!({"test_id": test})).unwrap(), "tag scores attribs"), ["read", [120], {"depth": "4"}]);
    let history = call(&t, "get_test_history", json!({"test_id": test})).unwrap();
    eq!(history["scores_by_test_and_x"]["read"]["10 files"], [100, 120]);
    for tool in ["get_test", "get_test_history"] {
        assert!(call(&t, tool, json!({"test_id": 999999})).unwrap_err().contains("exist"));
    }
}

#[test]
fn other_lists() {
    let t = T::new();
    let job = run(&t, "One", [1, 2, 3]);
    t.add_host("perf-1", json!({}));
    eq!(each(&call(&t, "list_projects", json!({})).unwrap()["projects"], "name"), ["Test project"]);
    eq!(each(&call(&t, "list_hosts", json!({})).unwrap()["hosts"], "name"), ["perf-1"]);
    t.post("/comparison/", json!({"title": "Two runs", "jobs": [job]})).ok();
    eq!(each(&call(&t, "list_comparisons", json!({"job_id": job})).unwrap()["comparisons"], "title"), ["Two runs"]);
    eq!(call(&t, "list_comparisons", json!({"job_id": job + 1})).unwrap()["total"], 0);
    let text: String = (0..150).map(|n| format!("line {n}\n")).collect();
    let output = json!({"first": 0, "chunks": [{"stream": "stdout", "time": "2024-04-30T10:00:01+00:00", "text": text}]});
    t.post(&format!("/job/{}/output", t.uuid_of("jobmodel", job)), output).ok();
    let output = call(&t, "get_job_output", json!({"job_id": job, "lines": 2})).unwrap();
    eq!(output, {"output": "line 148\nline 149", "is_complete": false});
}

#[test]
fn changes_need_a_user() {
    let mut r = Runner::new();
    r.beat(json!({"can_pause": true, "can_stop": true})).ok();
    let id = r.id();
    let project = call(&r.t, "list_projects", json!({})).unwrap()["projects"][0]["id"].clone();
    let problem = json!({"project_id": project, "title": "Slow", "tests": [{"job": id, "group": "g", "tag": "x"}]});
    for (tool, args) in [
        ("pause_job", json!({"job_id": id})),
        ("resume_job", json!({"job_id": id})),
        ("stop_job", json!({"job_id": id})),
        ("create_problem", problem.clone()),
    ] {
        assert!(call(&r.t, tool, args).unwrap_err().contains("needs a user"), "{tool}");
    }
    eq!(r.t.count("problemmodel"), 0);
    r.t.login();
    eq!(call(&r.t, "create_problem", problem).unwrap()["author"], "admin");
    eq!(call(&r.t, "list_problems", json!({"job_id": id, "status": "open"})).unwrap()["problems"].as_array().unwrap().len(), 1);
    assert!(call(&r.t, "pause_job", json!({"job_id": id})).unwrap()["status"]["pause_by"].is_string());
    assert!(r.beat(json!({"can_pause": true})).ok().json()["pause"].is_object());
    call(&r.t, "resume_job", json!({"job_id": id})).unwrap();
    eq!(r.beat(json!({"can_pause": true})).ok().json()["pause"], null);
    call(&r.t, "stop_job", json!({"job_id": id})).unwrap_err(); // this client can't be stopped
    assert!(call(&r.t, "stop_job", json!({"job_id": 999})).unwrap_err().contains("doesn't exist"));
    // Without the anonymous access, nothing works without a user
    r.t.start(&[("allow_anonymous", "false")]);
    r.t.browser().post("!/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).is(401);
}
