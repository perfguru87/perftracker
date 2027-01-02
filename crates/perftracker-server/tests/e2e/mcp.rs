//! /mcp
use crate::common::*;
use crate::status::Runner;

fn ask(web: &Web, method: &str, params: Value) -> Value {
    let answer = web.post("!/mcp", json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})).ok().json();
    eq!(pick(&answer, "jsonrpc id"), ["2.0", 7]);
    answer
}

/// What a tool answers, or the text of its error
pub fn call(web: &Web, tool: &str, args: Value) -> Result<Value, String> {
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
        let changes =
            ["change_api", "create_problem", "add_note", "pause_job", "resume_job", "stop_job"].contains(&tool["name"].as_str().unwrap());
        eq!(tool["annotations"]["readOnlyHint"], !changes);
    }
    let create = tools.as_array().unwrap().iter().find(|t| t["name"] == "create_problem").unwrap();
    eq!(create["inputSchema"]["properties"]["kind"]["enum"], ["problem", "rerun"]);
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
    old.post("!/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})).is(400).has("-32022");
}

/// The version without `initialize`: each request says its version, and the headers repeat the body
#[test]
fn protocol_2026() {
    const VERSION: &str = "2026-07-28";
    let t = T::new();
    let send = |method: &str, name: Option<&'static str>, header: &str, more: Value| {
        let meta = json!({"io.modelcontextprotocol/protocolVersion": VERSION, "io.modelcontextprotocol/clientCapabilities": {}});
        let mut web = t.browser();
        web.headers.push(("MCP-Protocol-Version", VERSION.into()));
        web.headers.push(("Mcp-Method", header.into()));
        web.headers.extend(name.map(|n| ("Mcp-Name", n.into())));
        web.post("!/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": merge(json!({"_meta": meta}), more)}))
    };
    let about = send("server/discover", None, "server/discover", json!({})).ok().json()["result"].clone();
    eq!(about["supportedVersions"][0], VERSION);
    eq!(about["resultType"], "complete");
    let tools = send("tools/list", None, "tools/list", json!({})).ok().json()["result"].clone();
    assert!(tools["ttlMs"].is_number() && tools["tools"].as_array().unwrap().len() > 20, "{tools}");
    let projects = json!({"name": "list_projects", "arguments": {}});
    send("tools/call", Some("list_projects"), "tools/call", projects.clone()).ok().has("Test project");
    send("tools/call", Some("get_job"), "tools/call", projects).is(400).has("-32020");
    send("tools/list", None, "tools/call", json!({})).is(400).has("-32020");
    send("nope", None, "nope", json!({})).is(404).has("-32601");
}

#[test]
fn discovery() {
    let mut t = T::new();
    t.start(&[("allow_anonymous", "false")]);
    let web = t.browser();
    let catalog = web.get("!/.well-known/ai-catalog.json").ok().json();
    let url = catalog["entries"][0]["url"].as_str().unwrap().to_owned();
    assert!(url.ends_with("/mcp/server-card"), "{url}");
    let card = web.get("!/mcp/server-card").ok().json();
    eq!(card["version"], env!("CARGO_PKG_VERSION"));
    eq!(card["remotes"][0]["type"], "streamable-http");
    assert!(card["remotes"][0]["url"].as_str().unwrap().ends_with("/mcp"));
    web.get("~/guide/").is(401);
}

#[test]
fn whole_api() {
    let t = T::new();
    let (a, b) = (run(&t, "Before", [100, 100, 5]), run(&t, "After", [120, 110, 5]));
    // Every address of the API is there, except the login and the files
    let found = call(&t, "list_api", json!({})).unwrap()["operations"].clone();
    let found = found.as_array().unwrap();
    let has = |method: &str, end: &str| found.iter().any(|o| o["method"] == method && o["path"].as_str().unwrap().ends_with(end));
    assert!(has("GET", "/verdicts/") && has("PATCH", "/job/{job_id}") && has("GET", "/hw_lock/timeline/"), "{found:?}");
    assert!(!found.iter().any(|o| o["path"].as_str().unwrap().contains("/auth")), "{found:?}");
    let part = call(&t, "list_api", json!({"search": "comparison"})).unwrap()["operations"].as_array().unwrap().len();
    assert!(part > 0 && part < found.len());

    // Nothing else is left out: a new address of the API must be there too
    let all = t.get("!/openapi.json").ok().json()["paths"].clone();
    let mut hidden = vec![];
    for (path, methods) in all.as_object().unwrap().iter().filter(|(path, _)| path.starts_with("/api/")) {
        let path = path.replace("{api_ver}", "v1.0");
        for method in methods.as_object().unwrap().keys().map(|m| m.to_uppercase()) {
            if !found.iter().any(|o| o["method"] == method.as_str() && o["path"] == path.as_str()) {
                hidden.push(format!("{method} {}", path.trim_start_matches("/api/v1.0/")));
            }
        }
    }
    hidden.sort();
    eq!(
        hidden,
        [
            "GET auth",
            "GET {project_id}/transfer/{transfer_id}/file",
            "POST auth",
            "POST {project_id}/artifact/{artifact_id}",
            "PUT {project_id}/transfer/{transfer_id}"
        ]
    );

    let read = |path: &str, query: Value| call(&t, "read_api", json!({"path": path, "query": query}));
    eq!(each(&read("/api/v1.0/0/results/", json!({"jobs": format!("{a},{b}")})).unwrap()["data"]["jobs"], "id"), [a, b]);
    for path in ["/admin/", "/api/v1.0/0/auth", "http://evil.com/", "/api/v1.0/../admin/", "/mcp"] {
        assert!(read(path, json!({})).unwrap_err().contains("There is no address"), "{path}");
    }
    assert!(read("/api/v1.0/0/job/999999", json!({})).is_err());

    let job = format!("/api/v1.0/0/job/{a}");
    let change = json!({"method": "PATCH", "path": job, "body": {"title": "New title"}});
    assert!(call(&t, "change_api", change.clone()).unwrap_err().contains("needs a user"));
    eq!(call(&t, "get_job", json!({"job_id": a})).unwrap()["title"], "Before");
    t.login();
    call(&t, "change_api", change).unwrap();
    eq!(call(&t, "get_job", json!({"job_id": a})).unwrap()["title"], "New title");
    assert!(call(&t, "change_api", json!({"method": "GET", "path": job})).is_err());
}

/// Each type of the server is there, with a schema that a validator can use
#[test]
fn types() {
    let t = T::new();
    let all = call(&t, "list_types", json!({})).unwrap();
    eq!(all["types"], t.get("!/api/v1.0/schema/").ok().json());
    for d in all["types"].as_array().unwrap() {
        let found = call(&t, "get_type", json!({"type_id": d["id"]})).unwrap();
        eq!(found["type"]["title"], d["title"]);
        if d["kind"] == "type" {
            jsonschema::options().build(&found["type"]).unwrap_or_else(|e| panic!("{}: {e}", d["id"]));
        }
    }
    let job = "gts.pt.perftracker.core.job.v0~";
    eq!(each(&call(&t, "list_types", json!({"search": "JOB.V0~", "kind": "type"})).unwrap()["types"], "id"), [job]);
    let short = call(&t, "get_type", json!({"type_id": format!("gts://{job}"), "with_references": false})).unwrap();
    eq!(short["type"]["$id"], format!("gts://{job}"));
    assert!(call(&t, "list_types", json!({"search": "job_ended"})).unwrap()["total"] == 1);
    for id in ["gts.pt.perftracker.core.nothing.v1~", "../0/job/1", ""] {
        assert!(call(&t, "get_type", json!({"type_id": id})).unwrap_err().contains("no type"), "{id}");
    }
}

#[test]
fn verdicts() {
    let t = T::new();
    let job = run(&t, "One", [1, 2, 3]);
    let bad = call(&t, "get_job_summary", json!({"job_id": job})).unwrap();
    eq!(pick(&bad, "tests_in_job total"), [3, 1]); // 'sync' has errors
    let all = call(&t, "get_job_summary", json!({"job_id": job, "only_problems": false})).unwrap();
    eq!(all["total"], 3);
    assert!(all["tests"][0]["answers"].is_object());
    assert!(call(&t, "get_verdicts", json!({"job_ids": [job]})).unwrap()["jobs"][job.to_string()].is_object());
    let suites = call(&t, "list_suites", json!({})).unwrap();
    eq!(pick(&suites["suites"][0], "name last_job"), ["fs", job]);
    let suite = call(&t, "get_suite", json!({"job_id": job})).unwrap();
    eq!(pick(&suite, "name jobs"), ["fs", 1]);
    eq!((suite["tests"].as_array().unwrap().len(), suite["tests"][0]["last_job"].clone()), (3, job));
    assert!(suite["suite"].is_object());
    assert!(call(&t, "get_job_load", json!({"job_id": job})).is_ok());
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
        ("add_note", json!({"job_id": id, "text": "Slow disk"})),
    ] {
        assert!(call(&r.t, tool, args).unwrap_err().contains("needs a user"), "{tool}");
    }
    eq!([r.t.count("problemmodel"), r.t.count("notemodel")], [0, 0]);
    r.t.login();
    eq!(call(&r.t, "create_problem", problem).unwrap()["author"], "admin");
    eq!(call(&r.t, "list_problems", json!({"job_id": id, "status": "open"})).unwrap()["problems"].as_array().unwrap().len(), 1);
    // The title of a request is from the results, and it can't be ignored
    let again = json!({"project_id": project, "kind": "rerun", "tests": [{"job": id, "group": "g", "tag": "x"}]});
    call(&r.t, "create_problem", merge(again.clone(), json!({"title": "Again", "status": "ignored"}))).unwrap_err();
    eq!(pick(&call(&r.t, "create_problem", merge(again, json!({"title": "Again"}))).unwrap(), "kind status"), ["rerun", "open"]);
    eq!(call(&r.t, "list_problems", json!({"kind": "rerun"})).unwrap()["counts"]["open"], 1);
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
