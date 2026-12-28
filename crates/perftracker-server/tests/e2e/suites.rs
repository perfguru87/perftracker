//! The verdicts of the jobs, and the page of the suites
use crate::common::*;

const FLAT: [f64; 6] = [100.0; 6];
const SLOW: [f64; 6] = [100.0, 100.0, 100.0, 100.0, 100.0, 160.0];

struct S {
    t: T,
    hour: std::cell::Cell<i64>,
}

impl S {
    fn new() -> S {
        let t = T::new();
        t.login();
        S { t, hour: std::cell::Cell::new(100) }
    }
    /// A run of the suite an hour after the one before it: a line of six points that must stay flat, the lower the better
    fn run(&self, version: &str, values: [f64; 6], more: Value) -> i64 {
        let end = |hours: i64| time(-3600 * hours).replace(' ', "T");
        let hour = self.hour.replace(self.hour.get() - 1);
        let tests: Vec<Value> = values.iter().enumerate().map(|(n, v)| {
            json!({"tag": "Read", "group": "Orders", "category": format!("{} events", 1000 * (n + 1)), "metrics": "ms", "less_better": true,
                   "scores": [v], "expected": {"growth": "flat", "threshold": 10, "tolerance": 0}})
        }).collect();
        let env = json!([{"name": "lab-1", "uuid": "11111111-2222-3333-4444-555555555555", "cpus": 8, "ram_mb": 16384}]);
        let job = json!({"suite_name": "orders", "job_title": format!("Run {version}"), "product_name": "shop", "product_ver": version,
                         "begin": end(hour), "end": end(hour - 1), "env_nodes": env, "tests": tests});
        self.t.job(merge(job, more))
    }
    fn verdict(&self, job: i64) -> Value {
        self.t.json(&format!("/verdicts/?jobs={job}"))[job.to_string()].clone()
    }
    fn problem(&self, job: i64, keys: &str) -> Value {
        pick(only(&self.verdict(job)["problems"]), keys)
    }
}

#[test]
fn a_new_problem_of_a_job() {
    let s = S::new();
    let first = s.run("1", FLAT, json!({}));
    s.run("2", FLAT, json!({}));
    let last = s.run("3", SLOW, json!({}));
    // Client, Errors, Start, Data, Concurrency, Connections, Limits
    eq!(pick(&s.verdict(first), "strip problems to_decide lines expects"), ["epppeee", [], 0, 1, 1]);
    let v = s.verdict(last);
    eq!(pick(&v, "strip to_decide suite groups"), ["eppdeee", 1, first, [{"group": "Orders", "strip": "eppdeee", "lines": 1}]]);
    eq!(
        s.problem(last, "check answer kind tag tags history open problem noise"),
        [3, "d", "new", "Read", ["Read"], "dpp", true, null, null]
    );
    eq!(s.problem(last, "since")[0], {"job": last, "ver": "3"});
    let text = s.problem(last, "text")[0].as_str().unwrap().to_owned();
    assert!(text.starts_with("160 ms at 6000 events, expected at most "), "{text}");
    // The older job does not know what has happened after it
    eq!(s.verdict(first)["runs"], [first]);
    eq!(s.t.json("/verdicts/?jobs=999999"), {});
    s.t.get("/verdicts/?jobs=x").is(400);
}

#[test]
fn a_typical_problem() {
    let s = S::new();
    for (version, values) in [("1", FLAT), ("2", SLOW), ("3", SLOW)] {
        s.run(version, values, json!({}));
    }
    let last = s.run("4", SLOW, json!({}));
    eq!(s.problem(last, "kind history"), ["typical", "dddp"]);
    let fixed = [s.run("5", FLAT, json!({})), s.run("6", FLAT, json!({}))][1];
    // The verdicts of a good job do not read the older ones, but the page of the suite does
    eq!(s.verdict(fixed)["problems"], []);
    let suite = s.t.json("/suite/")["suites"][0].clone();
    eq!(pick(only(&suite["report"]["problems"]), "kind history answer"), ["fixed", "ppdddp", "p"]);
}

#[test]
fn the_noise_belongs_to_a_job() {
    let s = S::new();
    // Nobody knows the noise: there is no other run of this version, so a small problem is a problem
    let small = [100.0, 100.0, 100.0, 100.0, 100.0, 113.0];
    s.run("1", FLAT, json!({}));
    let job = s.run("2", small, json!({}));
    eq!(pick(&s.verdict(job), "strip noise"), ["eppdeee", {"jobs": [], "typical": null, "worst": null, "worst_tag": null, "exact": true}]);
    // The same version again: the points go up and down by a quarter, and that is more than the problem
    let again = s.run("2", [80.0, 125.0, 80.0, 125.0, 80.0, 125.0], json!({}));
    let v = s.verdict(job);
    eq!(pick(&v, "strip to_decide"), ["eppueee", 0]);
    eq!(v["noise"]["jobs"], [again]);
    assert!((0.2..=0.25).contains(&v["noise"]["typical"].as_f64().unwrap()), "{v}");
    eq!(s.problem(job, "kind answer open"), ["noise", "u", false]);
    // For a comparison: the noise of each line
    let lines = s.t.json(&format!("/verdicts/?noise=1&jobs={job}"))[job.to_string()]["lines_noise"].clone();
    eq!([&only(&lines)[0], &only(&lines)[1]], ["Orders", "Read"]);
    // A big problem is still a problem
    let big = s.run("2", SLOW, json!({}));
    eq!(s.verdict(big)["strip"], "eppdeee");
}

#[test]
fn the_noise_needs_the_same_environment_and_product() {
    let s = S::new();
    let job = s.run("2", SLOW, json!({}));
    let env = |name: &str| json!([{"name": name, "uuid": uuid(), "cpus": 8, "ram_mb": 16384}]);
    s.run("2", FLAT, json!({"env_nodes": env("lab-2")}));
    s.run("2", FLAT, json!({"env_profile": {"name": "large", "cpus": 8}}));
    s.run("2", FLAT, json!({"product_name": "another"}));
    s.run("2", FLAT, json!({"suite_name": "another"}));
    s.run("3", FLAT, json!({}));
    eq!(s.verdict(job)["noise"]["jobs"], []);
    let same = s.run("2", FLAT, json!({}));
    eq!(s.verdict(job)["noise"]["jobs"], [same]);
    // Each profile and each host is a suite of its own
    eq!(s.t.json("/suite/")["total"], 4);
    eq!(s.t.json("/suite/?search=lab-2")["total"], 1);
    eq!(s.t.json("/suite/?search=orders%20large")["total"], 1);
}

#[test]
fn the_noise_of_code_that_is_not_committed_excuses_nothing() {
    let s = S::new();
    let job = s.run("ab12+changes", [100.0, 100.0, 100.0, 100.0, 100.0, 113.0], json!({}));
    let again = s.run("ab12+changes", [80.0, 125.0, 80.0, 125.0, 80.0, 125.0], json!({}));
    let v = s.verdict(job);
    eq!([&v["strip"], &v["noise"]["jobs"], &v["noise"]["exact"]], [json!("eppdeee"), json!([again]), json!(false)]);
    eq!(s.t.json(&format!("/verdicts/?noise=1&jobs={job}"))[job.to_string()]["lines_noise"], []);
}

#[test]
fn one_odd_run_is_not_the_noise() {
    let s = S::new();
    let job = s.run("1", FLAT, json!({}));
    for level in [101.0, 102.0, 300.0] {
        s.run("1", [level; 6], json!({}));
    }
    let noise = s.t.json(&format!("/verdicts/?noise=1&jobs={job}"))[job.to_string()]["noise"].clone();
    assert!(noise["worst"].as_f64().unwrap() < 0.03, "{noise}");
    // A run without a common test tells nothing about the noise
    let other = json!([{"tag": "Write", "group": "Orders", "scores": [1]}]);
    let alone = s.run("2", FLAT, json!({}));
    s.run("2", FLAT, json!({"tests": other}));
    eq!(s.t.json(&format!("/verdicts/?noise=1&jobs={alone}"))[alone.to_string()]["noise"]["jobs"], []);
}

#[test]
fn a_decided_problem_does_not_wait() {
    let s = S::new();
    s.run("1", FLAT, json!({}));
    let job = s.run("2", SLOW, json!({}));
    let waiting = || s.t.json("/home/summary/")["undecided"].clone();
    eq!(waiting(), [{"job": job, "project": s.t.project, "charts": 1}]);
    let tests = json!([{"job": job, "group": "Orders", "tag": "Read"}]);
    s.t.post("/problem/", json!({"kind": "bug", "title": "Slow read", "description": "", "links": [], "tests": tests})).ok();
    let id = s.t.last("problemmodel");
    eq!(s.verdict(job)["to_decide"], 0);
    let decided = json!({"id": id, "project": s.t.project, "kind": "bug", "status": "open", "title": "Slow read"});
    eq!(s.problem(job, "open problem"), [false, decided]);
    eq!(waiting(), []);
    // The bug is open, so nobody decides about the next run again. After it is closed, somebody has to
    let next = s.run("3", SLOW, json!({}));
    eq!(s.problem(next, "open problem"), [false, decided]);
    s.t.patch(&format!("/problem/{id}"), json!({"status": "closed"})).ok();
    eq!(s.problem(next, "open problem"), [true, null]);
    eq!(waiting(), [{"job": next, "project": s.t.project, "charts": 1}]);
}

#[test]
fn a_busy_client_and_errors() {
    let s = S::new();
    let test = |more: Value| merge(json!({"tag": "Read", "group": "Orders", "category": "1000 events", "scores": [100]}), more);
    let load = |guard: bool, value: i64| json!([{"what": "CPU: client", "op": "<", "bound": 70, "unit": "%", "because": "it is small", "guard": guard, "value": value, "verdict": if value < 70 { "proved" } else { "disproved" }}]);
    let job = |tests: Value| s.verdict(s.run("1", FLAT, json!({"tests": tests})))["strip"].clone();
    eq!(job(json!([test(json!({"expectations": load(true, 40)}))])), "ppeeeee");
    eq!(job(json!([test(json!({"expectations": load(true, 90)}))])), "npeeeee");
    eq!(job(json!([test(json!({"expectations": load(false, 90)}))])), "epeeeed");
    eq!(job(json!([test(json!({"errors": 2}))])), "edeeeee");
}

#[test]
fn workers_and_connections() {
    let s = S::new();
    let line = |unit: &str, values: [i64; 5]| -> Value {
        values
            .iter()
            .zip([1, 8, 16, 32, 64])
            .map(|(v, n)| {
                json!({"tag": "Rate", "group": "Orders", "category": format!("{n} {unit}"), "scores": [v], "metrics": "rps",
                                                                  "expected": {"growth": "flat", "threshold": 10, "tolerance": 0}})
            })
            .collect()
    };
    let job = |tests: Value| s.verdict(s.run("1", FLAT, json!({"tests": tests})))["strip"].clone();
    eq!(job(line("connections", [100, 100, 100, 100, 50])), "eppeede");
    eq!(job(line("workers", [100, 100, 100, 100, 50])), "eppedee");
    // The number of workers is in the name of the test, and the gain is expected
    let gain = |many: i64| {
        json!([1, 8].map(
            |n| json!({"tag": format!("Rate, {n} worker{}", if n == 1 { "" } else { "s" }), "group": "Orders", "category": "1000 events",
                                                       "scores": [if n == 1 { 100 } else { many }], "metrics": "rps", "speedup": {"8": 4}})
        ))
    };
    eq!(job(gain(500)), "epeepee");
    eq!(job(gain(200)), "epeedee");
}

#[test]
fn the_page_of_a_suite() {
    let s = S::new();
    let first = s.run("1", FLAT, json!({}));
    let full = s.run("2", SLOW, json!({}));
    // It has ended early, so the verdicts are from the run before it
    let early = s.run("3", FLAT, json!({}));
    s.t.exec(&format!("UPDATE perftracker_jobmodel SET status = 'ABORTED' WHERE id = {early}"));
    let large = s.run("2", FLAT, json!({"env_profile": {"name": "large", "cpus": 8}}));
    let d = s.t.json(&format!("/suite/{first}"));
    eq!(pick(&d, "id name host about runs full last_job"), [first, "orders", "lab-1", "8 CPUs, 16 GB", 3, 2, early]);
    eq!(d["job"]["id"], full);
    eq!(pick(only(&d["others"]), "id job"), [large, large]);
    eq!(each(&d["history"], "id"), [early, full, first]);
    eq!(each(&d["history"], "full"), [false, true, true]);
    eq!(
        pick(only(&d["lines"]), "group tag expects answers history values from to points"),
        ["Orders", "Read", true, "eppdeee", ["eppdeee", "epppeee"], [160.0, 100.0], "1000 events", "6000 events", 6]
    );
    s.t.get("/suite/999999").is(404);
    for page in ["~/suite/".to_owned(), format!("~/suite/{first}")] {
        s.t.get(&page).ok();
    }
}
