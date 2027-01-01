//! The benchmark pt-bench: the command of the server, and the REST API of the gear
use std::time::{Duration, Instant};

use crate::common::*;

const TOKEN: &str = "the-token-of-the-benchmark";
const OTHER_TOKEN: &str = "a-token-for-other-things";

/// A short run of one test
const QUICK: [&str; 8] = ["-e", "spin", "-w", "1", "-t", "0.1", "--no-noise", "-q"];

fn bench(t: &T, args: &[&str]) -> String {
    t.run(&[&["bench"], args].concat())
}

#[test]
fn the_server_is_the_benchmark_too() {
    let t = T::new();
    let version = bench(&t, &["version"]);
    assert!(version.starts_with("pt-bench ") && version.contains("(benchmark 1.") && version.contains("miniz_oxide 0.9.1"), "{version}");
    let list = bench(&t, &["list"]);
    for id in ["environment", "cpu", "memory", "os", "storage", "gzip", "rsa-decrypt", "copy-1m", "pipe-switch", "sync-write"] {
        assert!(list.contains(id), "no {id} in {list}");
    }
    let info: Value = serde_json::from_str(&bench(&t, &["info", "-f", "json"])).unwrap();
    assert!(info["cpus"].as_u64().unwrap() > 0 && info["memory_bytes"].as_u64().unwrap() > 0, "{info}");

    let report: Value = serde_json::from_str(&bench(&t, &[&QUICK[..], &["-f", "json"]].concat())).unwrap();
    eq!(pick(&report["groups"][0], "id title workers"), ["cpu", "CPU", [1]]);
    let test = &report["groups"][0]["tests"][0];
    eq!(pick(test, "id unit"), ["spin", "M iter/s"]);
    eq!(test["results"][0]["status"], "ok");
    assert!(test["results"][0]["score"].as_f64().unwrap() > 0.0, "{test}");
    // One test of ten is not the score of the group
    eq!(report["groups"][0]["geomeans"], [{"workers": 1}]);
    eq!(report["noise"], null);

    let text = bench(&t, &["-e", "spin,syscall", "-w", "1,2", "-t", "0.1", "--noise-seconds", "1"]);
    for part in [
        "ENVIRONMENT",
        "BACKGROUND NOISE, 1 s",
        "The environment is ",
        "1 thread",
        "2 threads",
        "speedup",
        "OPERATING SYSTEM",
        "SCORES",
        "The run took",
    ] {
        assert!(text.contains(part), "no {part:?} in:\n{text}");
    }
    let csv = bench(&t, &[&QUICK[..], &["-f", "csv"]].concat());
    assert!(
        csv.starts_with("group,test,title,unit,workers,status,score,") && csv.lines().nth(1).unwrap().starts_with("cpu,spin,"),
        "{csv}"
    );

    let (is_ok, out, errors) = t.try_run(&["bench", "-e", "no-such-test"], &[]);
    assert!(!is_ok && out.is_empty() && errors.contains("has no test 'no-such-test'"), "{out}{errors}");
}

#[test]
fn the_results_go_to_perftracker() {
    let t = T::new();
    let out = t.home().join("report.json");
    let args = [
        &["bench"],
        &QUICK[..],
        &["-g", "cpu", "-o", out.to_str().unwrap(), "-f", "json", "--pt-url", &t.base, "--pt-project", "Test project"],
    ]
    .concat();
    let (is_ok, stdout, errors) = t.try_run(&args, &[]);
    assert!(is_ok && stdout.is_empty(), "{stdout}{errors}");
    assert!(std::fs::read_to_string(out).unwrap().contains("\"spin\""));
    let jobs = t.sql("SELECT title, suite_name, suite_ver, tests_total, tests_completed FROM perftracker_jobmodel");
    let job = only(&jobs);
    assert!(job[0].as_str().unwrap().starts_with("pt-bench of "), "{job}");
    eq!(job.as_array().unwrap()[1..], ["pt-bench", "1.0", 1, 1]);
    let tests = t.sql("SELECT tag, \"group\", category, metrics, status FROM perftracker_testmodel");
    eq!(tests, [["spin: loop of register operations", "CPU", "1 thread", "M iter/s", "SUCCESS"]]);
    eq!(t.count("envnodemodel"), 1);

    let args = [&["bench"], &QUICK[..], &["--pt-url", &t.base, "--pt-project", "No project"]].concat();
    let (is_ok, _, errors) = t.try_run(&args, &[]);
    assert!(!is_ok && errors.contains("PerfTracker has no project 'No project'. It has: Test project"), "{errors}");
    eq!(t.count("jobmodel"), 1);
}

/// The server with two tokens: one may use the benchmark, and one may not
fn with_tokens(env: &[(&str, &str)]) -> (T, Web, Web) {
    let mut t = T::new();
    let config = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/perftracker.yaml")).unwrap();
    let identity = |scope: &str| {
        format!(
            "identity: {{ subject_id: \"{}\", subject_tenant_id: \"00000000-df51-5b42-9538-d2b56b7ee953\", token_scopes: [\"{scope}\"] }}",
            uuid()
        )
    };
    let tokens = format!(
        "tokens:\n        - {{ token: \"{TOKEN}\", {} }}\n        - {{ token: \"{OTHER_TOKEN}\", {} }}",
        identity("bench"),
        identity("types")
    );
    assert!(config.contains("tokens: []"));
    let file = t.home().join("with-tokens.yaml");
    std::fs::write(&file, config.replace("tokens: []", &tokens)).unwrap();
    let dir = t.home().join("bench");
    std::fs::create_dir(&dir).unwrap();
    let settings = [
        ("PERFTRACKER_CONFIG", file.to_str().unwrap()),
        ("PT_BENCH_DIR", dir.to_str().unwrap()),
        ("APP__GEARS__PT-BENCH__CONFIG__MAX_SECONDS", "2"),
    ];
    t.start(&[&settings[..], env].concat());
    let with = |token: &str| {
        let mut web = t.browser();
        web.headers.push(("Authorization", format!("Bearer {token}")));
        web
    };
    let (bench, other) = (with(TOKEN), with(OTHER_TOKEN));
    (t, bench, other)
}

#[test]
fn the_api_needs_a_token_with_the_scope() {
    let (t, bench, other) = with_tokens(&[]);
    let spec = json!({"tests": ["spin"], "workers": [1], "seconds": 0.1, "noise_seconds": 0});
    for (method, path) in [
        ("get", "version"),
        ("get", "catalog"),
        ("get", "environment"),
        ("get", "runs"),
        ("post", "runs"),
        ("post", "noise"),
        ("get", "runs/x"),
        ("post", "runs/x/cancel"),
    ] {
        let path = format!("!/pt-bench/v1/{path}");
        let body = if method == "post" { Body::from(spec.clone()) } else { Body::from(()) };
        t.send(method, &path, body).is(401);
        let body = if method == "post" { Body::from(spec.clone()) } else { Body::from(()) };
        other.send(method, &path, body).is(403);
    }
    eq!(bench.json("!/pt-bench/v1/runs"), []);
    // A server that has the benchmark off
    let (_t, bench, _) = with_tokens(&[("APP__GEARS__PT-BENCH__CONFIG__ENABLED", "false")]);
    assert!(matches!(bench.get("!/pt-bench/v1/version").status, 403 | 404));
    assert!(matches!(bench.post("!/pt-bench/v1/runs", spec).status, 403 | 404));
}

#[test]
fn a_run_through_the_api() {
    let (t, bench, _) = with_tokens(&[]);
    let version = bench.json("!/pt-bench/v1/version");
    eq!(pick(&version, "name benchmark"), ["pt-bench", "1.0"]);
    assert!(version["algorithms"].as_array().unwrap().iter().any(|a| a["name"] == "rsa" && a["version"] == "0.10.0"), "{version}");
    let catalog = bench.json("!/pt-bench/v1/catalog");
    eq!(each(&catalog["targets"], "id"), ["environment"]);
    eq!(each(&catalog["targets"][0]["groups"], "id"), ["cpu", "memory", "os", "storage"]);
    let environment = bench.json("!/pt-bench/v1/environment");
    assert!(environment["cpus"].as_u64().unwrap() > 0, "{environment}");
    assert!(environment["work_dir"].as_str().unwrap().ends_with("bench"), "{environment}");
    let noise = bench.post("!/pt-bench/v1/noise", json!({"seconds": 1})).ok().json();
    assert!(
        ["quiet", "noisy", "busy"].contains(&noise["verdict"].as_str().unwrap()) && !noise["samples"].as_array().unwrap().is_empty(),
        "{noise}"
    );

    // What the server refuses
    bench.post("!/pt-bench/v1/runs", json!({"tests": ["no-such-test"], "seconds": 1})).is(400).has("has no test 'no-such-test'");
    bench.post("!/pt-bench/v1/runs", json!({"seconds": 3})).is(400).has("this server allows up to 2");
    bench.post("!/pt-bench/v1/noise", json!({"seconds": 61})).is(400);
    bench.get("!/pt-bench/v1/runs/nothing").is(404);
    bench.get("!/pt-bench/v1/runs/nothing/report").is(404);
    bench.post("!/pt-bench/v1/runs/nothing/cancel", ()).is(404);

    let spec = json!({"tests": ["spin", "files"], "workers": [1], "seconds": 0.1, "noise_seconds": 0});
    let run = bench.post("!/pt-bench/v1/runs", spec.clone()).is(202).json();
    eq!(pick(&run, "state progress"), ["queued", {"done": 0, "total": 2}]);
    eq!(pick(&run["spec"], "tests workers seconds target"), [["spin", "files"], [1], 0.1, "environment"]);
    let path = format!("!/pt-bench/v1/runs/{}", run["id"].as_str().unwrap());
    let begin = Instant::now();
    let done = loop {
        let now = bench.json(&path);
        if !["queued", "running"].contains(&now["state"].as_str().unwrap()) {
            break now;
        }
        assert!(begin.elapsed() < Duration::from_secs(60), "the run does not end: {now}");
        std::thread::sleep(Duration::from_millis(50));
    };
    eq!(pick(&done, "state progress"), ["finished", {"done": 2, "total": 2}]);
    eq!(each(&done["report"]["groups"], "id"), ["cpu", "os"]);
    eq!(done["report"]["groups"][1]["tests"][0]["results"][0]["status"], "ok");
    let text = bench.get(&format!("{path}/report")).ok();
    assert!(text.header("content-type").starts_with("text/plain"));
    text.has("OPERATING SYSTEM").has("create and remove small files").has("SCORES");
    // The list has no reports, and the files of the run are removed
    let list = bench.json("!/pt-bench/v1/runs");
    eq!(pick(only(&list), "id state report"), [run["id"], "finished", null]);
    eq!(std::fs::read_dir(t.home().join("bench")).unwrap().count(), 0);
    eq!(bench.post(&format!("{path}/cancel"), ()).ok().json()["state"], "finished");

    // A long run is stopped
    let long = bench
        .post("!/pt-bench/v1/runs", json!({"tests": ["spin"], "workers": [1], "seconds": 2, "iterations": 10, "noise_seconds": 0}))
        .is(202)
        .json();
    let path = format!("!/pt-bench/v1/runs/{}", long["id"].as_str().unwrap());
    bench.post(&format!("{path}/cancel"), ()).ok();
    let begin = Instant::now();
    while bench.json(&path)["state"] != "cancelled" {
        assert!(begin.elapsed() < Duration::from_secs(30), "the run is not cancelled: {}", bench.json(&path));
        std::thread::sleep(Duration::from_millis(50));
    }
    bench.get(&format!("{path}/report")).is(400).has("it has no report");

    // The program pt-bench can use the server, and the document of the API has the routes
    let args = ["bench", "--server", &t.base, "--token", TOKEN, "-e", "spin", "-w", "1", "-t", "0.1", "--no-noise", "-f", "csv"];
    let (is_ok, out, errors) = t.try_run(&args, &[]);
    assert!(is_ok && out.lines().nth(1).unwrap().starts_with("cpu,spin,"), "{out}{errors}");
    let (is_ok, _, errors) = t.try_run(&["bench", "--server", &t.base, "--token", "wrong", "list"], &[]);
    assert!(!is_ok && errors.contains("401"), "{errors}");
    let api = t.json("!/openapi.json");
    assert!(api["paths"]["/pt-bench/v1/runs/{id}/report"]["get"]["operationId"] == "pt_bench.report_text", "{}", api["paths"]);
}
