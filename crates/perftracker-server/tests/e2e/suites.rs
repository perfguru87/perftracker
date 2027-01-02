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
    // Test env, Background load, Load client, Errors, Volume scale, Concurrency, Connections, Noise, Custom check
    eq!(pick(&s.verdict(first), "strip problems to_decide lines expects"), ["eeeppeepe", [], 0, 1, 1]);
    let v = s.verdict(last);
    eq!(pick(&v, "strip to_decide suite groups"), ["eeepdeepe", 1, first, [{"group": "Orders", "strip": "eeepdeepe", "lines": 1}]]);
    eq!(
        s.problem(last, "check answer kind tag tags history open problem run_difference"),
        [4, "d", "new", "Read", ["Read"], "dpp", true, null, null]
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
fn the_run_difference_belongs_to_a_job() {
    let s = S::new();
    // Nobody knows the difference between runs: there is no other run of this version, so a small problem is a problem
    let small = [100.0, 100.0, 100.0, 100.0, 100.0, 113.0];
    s.run("1", FLAT, json!({}));
    let job = s.run("2", small, json!({}));
    eq!(pick(&s.verdict(job), "strip run_difference"), ["eeepdeepe", {"jobs": [], "typical": null, "worst": null, "worst_tag": null, "exact": true}]);
    // The same version again: the points go up and down by a quarter, and that is more than the problem
    let again = s.run("2", [80.0, 125.0, 80.0, 125.0, 80.0, 125.0], json!({}));
    let v = s.verdict(job);
    eq!(pick(&v, "strip to_decide"), ["eeepueepe", 0]);
    eq!(v["run_difference"]["jobs"], [again]);
    assert!((0.2..=0.25).contains(&v["run_difference"]["typical"].as_f64().unwrap()), "{v}");
    eq!(s.problem(job, "kind answer open"), ["unstable", "u", false]);
    // For a comparison: the difference between runs of each line
    let lines = s.t.json(&format!("/verdicts/?run_difference=1&jobs={job}"))[job.to_string()]["lines_run_difference"].clone();
    eq!([&only(&lines)[0], &only(&lines)[1]], ["Orders", "Read"]);
    // A big problem is still a problem
    let big = s.run("2", SLOW, json!({}));
    eq!(s.verdict(big)["strip"], "eeepdeepe");
}

#[test]
fn the_run_difference_needs_the_same_environment_and_product() {
    let s = S::new();
    let job = s.run("2", SLOW, json!({}));
    let env = |name: &str| json!([{"name": name, "uuid": uuid(), "cpus": 8, "ram_mb": 16384}]);
    s.run("2", FLAT, json!({"env_nodes": env("lab-2")}));
    s.run("2", FLAT, json!({"env_profile": {"name": "large", "cpus": 8}}));
    s.run("2", FLAT, json!({"product_name": "another"}));
    s.run("2", FLAT, json!({"suite_name": "another"}));
    s.run("3", FLAT, json!({}));
    eq!(s.verdict(job)["run_difference"]["jobs"], []);
    let same = s.run("2", FLAT, json!({}));
    eq!(s.verdict(job)["run_difference"]["jobs"], [same]);
    // A suite is one row with all its profiles and hosts
    let all = s.t.json("/suite/");
    eq!(all["total"], 2);
    eq!(pick(&all["suites"][0], "name environments jobs hosts"), ["orders", 3, 6, ["lab-1", "lab-2"]]);
    eq!(s.t.json("/suite/?search=another")["total"], 1);
    // All words are about the same environment
    eq!(s.t.json("/suite/?search=lab-2%20large")["total"], 0);
    eq!(s.t.json("/suite/?search=lab-2")["total"], 1);
    eq!(s.t.json("/suite/?search=orders%20large")["total"], 1);
}

#[test]
fn the_run_difference_of_code_that_is_not_committed_excuses_nothing() {
    let s = S::new();
    let job = s.run("ab12+changes", [100.0, 100.0, 100.0, 100.0, 100.0, 113.0], json!({}));
    let again = s.run("ab12+changes", [80.0, 125.0, 80.0, 125.0, 80.0, 125.0], json!({}));
    let v = s.verdict(job);
    eq!([&v["strip"], &v["run_difference"]["jobs"], &v["run_difference"]["exact"]], [json!("eeepdeepe"), json!([again]), json!(false)]);
    eq!(s.t.json(&format!("/verdicts/?run_difference=1&jobs={job}"))[job.to_string()]["lines_run_difference"], []);
}

#[test]
fn one_odd_run_is_not_the_run_difference() {
    let s = S::new();
    let job = s.run("1", FLAT, json!({}));
    for level in [101.0, 102.0, 300.0] {
        s.run("1", [level; 6], json!({}));
    }
    let found = s.t.json(&format!("/verdicts/?run_difference=1&jobs={job}"))[job.to_string()]["run_difference"].clone();
    assert!(found["worst"].as_f64().unwrap() < 0.03, "{found}");
    // A run without a common test tells nothing about the difference
    let other = json!([{"tag": "Write", "group": "Orders", "scores": [1]}]);
    let alone = s.run("2", FLAT, json!({}));
    s.run("2", FLAT, json!({"tests": other}));
    eq!(s.t.json(&format!("/verdicts/?run_difference=1&jobs={alone}"))[alone.to_string()]["run_difference"]["jobs"], []);
}

#[test]
fn a_decided_problem_does_not_wait() {
    let s = S::new();
    s.run("1", FLAT, json!({}));
    let job = s.run("2", SLOW, json!({}));
    let waiting = || s.t.json("/home/summary/")["undecided"].clone();
    eq!(waiting(), [{"job": job, "project": s.t.project, "charts": 1}]);
    let tests = json!([{"job": job, "group": "Orders", "tag": "Read"}]);
    s.t.post("/problem/", json!({"kind": "problem", "title": "Slow read", "description": "", "links": [], "tests": tests})).ok();
    let id = s.t.last("problemmodel");
    eq!(s.verdict(job)["to_decide"], 0);
    let decided = json!({"id": id, "project": s.t.project, "kind": "problem", "status": "open", "title": "Slow read"});
    eq!(s.problem(job, "open problem"), [false, decided]);
    eq!(waiting(), []);
    // The problem is open, so nobody decides about the next run again. After it is closed, somebody has to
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
    eq!(job(json!([test(json!({"expectations": load(true, 40)}))])), "eeppeeeee");
    eq!(job(json!([test(json!({"expectations": load(true, 90)}))])), "eenpeeeee");
    eq!(job(json!([test(json!({"expectations": load(false, 90)}))])), "eeepeeeed");
    // The errors that are not failed requests are in the column of the errors
    let log = |lines: i64| json!([{"what": "Errors: lines in the logs of the tested system", "op": "=", "bound": 0, "unit": "", "because": "", "guard": false, "value": lines, "verdict": if lines == 0 { "proved" } else { "disproved" }}]);
    eq!(job(json!([test(json!({"expectations": log(0)}))])), "eeepeeeee");
    eq!(job(json!([test(json!({"expectations": log(2)}))])), "eeedeeeee");
    // Too close to the bound, so it is no proof
    eq!(job(json!([test(json!({"expectations": load(true, 60)}))])), "eeupeeeee");
    eq!(job(json!([test(json!({"errors": 2}))])), "eeedeeeee");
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
    eq!(job(line("connections", [100, 100, 100, 100, 50])), "eeepeedpe");
    eq!(job(line("workers", [100, 100, 100, 100, 50])), "eeepedepe");
    // The number of workers is in the name of the test, and the gain is expected
    let gain = |many: i64| {
        json!([1, 8].map(
            |n| json!({"tag": format!("Rate, {n} worker{}", if n == 1 { "" } else { "s" }), "group": "Orders", "category": "1000 events",
                                                       "scores": [if n == 1 { 100 } else { many }], "metrics": "rps", "speedup": {"8": 4}})
        ))
    };
    eq!(job(gain(500)), "eeepepeee");
    eq!(job(gain(200)), "eeepedeee");
}

#[test]
fn the_page_of_a_suite() {
    let s = S::new();
    let first = s.run("1", FLAT, json!({}));
    let full = s.run("2", SLOW, json!({}));
    // A short check does not say how the product behaves with much data
    let short = s.run(
        "3",
        FLAT,
        json!({"tests": [{"tag": "Read", "group": "Orders", "category": "1000 events", "metrics": "ms", "scores": [100]}]}),
    );
    // It has ended early, but it has almost all tests
    let early = s.run("3", SLOW, json!({}));
    s.t.exec(&format!("UPDATE perftracker_jobmodel SET status = 'ABORTED' WHERE id = {early}"));
    let large = s.run("2", FLAT, json!({"env_profile": {"name": "large", "cpus": 8}}));
    let d = s.t.json(&format!("/suite/{first}"));
    eq!(pick(&d, "id name host about runs main last_job"), [first, "orders", "lab-1", "8 CPUs, 16 GB", 4, 3, early]);
    eq!(pick(&d["job"], "id"), [early]);
    eq!(d["job"]["status"]["name"], "ABORTED");
    eq!(pick(only(&d["others"]), "id job"), [large, large]);
    eq!(each(&d["history"], "id"), [early, short, full, first]);
    eq!(each(&d["history"], "main"), [true, false, true, true]);
    eq!(
        pick(only(&d["lines"]), "group tag expects answers history values from to points"),
        [
            "Orders",
            "Read",
            true,
            "eeepdeepe",
            ["eeepdeepe", "eeepdeepe", "eeeppeepe"],
            [160.0, 160.0, 100.0],
            "1000 events",
            "6000 events",
            6
        ]
    );
    s.t.get("/suite/999999").is(404);
    for page in ["~/suite/".to_owned(), format!("~/suite/{first}")] {
        s.t.get(&page).ok();
    }
}

/// The suite tells what it is with each job. The page of it takes the newest answer
#[test]
fn what_a_suite_is_and_can_run_with() {
    let s = S::new();
    let old = s.run("1", FLAT, json!({"env_profile": {"name": "tiny", "about": "It is gone"}}));
    let d = s.t.json(&format!("/suite/{old}"))["suite"].clone();
    eq!(pick(&d, "description lib_ver described_by options"), ["", "", null, []]);
    eq!(pick(only(&d["profiles"]), "name told jobs last_job"), ["tiny", false, 1, old]);
    let info = json!({
        "description": "Tests of the orders", "source_url": "https://git.example.com/orders",
        "options": [{"flags": "--batch", "value": "N", "default": "100", "help": "Rows"}],
        "profiles": [{"name": "small", "default": true, "containers": [{"name": "server", "cpus": 2}]}, {"name": "large"}],
        "deployments": [{"name": "single-node", "components": [{"role": "server", "name": "Shop"}]}],
    });
    let more = json!({"suite_ver": "3", "lib_ver": "0.28.0", "suite_info": info, "env_profile": {"name": "small"}, "deployment": {"name": "single-node"}});
    let new = s.run("2", SLOW, more);
    let job = s.t.json(&format!("/job/{new}"));
    eq!(pick(&job, "lib_ver suite_ver"), ["0.28.0", "3"]);
    eq!(job["suite_info"]["profiles"][0]["containers"][0]["name"], "server");
    let page = s.t.json(&format!("/suite/{new}"));
    let d = &page["suite"];
    eq!(
        pick(d, "description source_url suite_ver lib_ver described_by code_job"),
        ["Tests of the orders", "https://git.example.com/orders", "3", "0.28.0", new, null]
    );
    eq!(d["options"][0]["flags"], "--batch");
    let rows: Vec<_> = d["profiles"].as_array().unwrap().iter().map(|p| pick(p, "name jobs last_job")).collect();
    eq!(rows, [["small", json!(1), json!(new)], ["large", json!(0), json!(null)], ["tiny", json!(1), json!(old)]]);
    eq!(pick(only(&d["deployments"]), "name jobs"), ["single-node", 2]);
    eq!((page["jobs"].clone(), each(&page["last_jobs"], "id")), [2, [new, old]]);
    // The tests, with the expectations of the suite and of PerfTracker
    let test = only(&page["tests"]);
    eq!(pick(test, "group title charts"), ["Orders", "Read", 1]);
    eq!(each(&test["jobs"], "id"), [new, old]);
    let facts = test["facts"].as_array().unwrap();
    assert!(facts.iter().any(|f| f["own"] == true) && facts.iter().any(|f| f["own"] == false), "{facts:?}");
    let row = s.t.json("/suite/")["suites"][0].clone();
    eq!(pick(&row, "id description suite_ver lib_ver jobs environments"), [new, "Tests of the orders", "3", "0.28.0", 2, 2]);
}

#[test]
fn the_version_of_the_library_differs() {
    let s = S::new();
    let a = s.run("1", FLAT, json!({"lib_ver": "0.28.0"}));
    let b = s.run("2", FLAT, json!({"lib_ver": "0.29.0"}));
    let c = s.run("3", FLAT, json!({}));
    let of = |jobs: &[i64]| {
        let ids: Vec<String> = jobs.iter().map(i64::to_string).collect();
        let found = s.t.json(&format!("/results/?jobs={}", ids.join(",")));
        let rows = found["profiles"]["environment"]["rows"].as_array().unwrap().iter().filter(|r| r["what"] == "perftracker-lib").cloned();
        (each(&found["jobs"], "lib_ver"), rows.collect::<Vec<_>>())
    };
    let (versions, rows) = of(&[a, b, c]);
    eq!(versions, ["0.28.0", "0.29.0", ""]);
    eq!(pick(&rows[0], "field values"), ["Version", ["0.28.0", "0.29.0", null]]);
    eq!(of(&[a, c]).1, []);
}

/// Another deployment is another environment of a suite. The runs from before the suite described its deployment stay with it
#[test]
fn a_deployment_is_a_part_of_a_suite() {
    let s = S::new();
    let old = s.run("1", FLAT, json!({}));
    let single = s.run("2", FLAT, json!({"deployment": {"name": "single-node"}}));
    let d = s.t.json(&format!("/suite/{old}"));
    eq!(pick(&d, "id deployment runs last_job"), [old, "single-node", 2, single]);
    eq!(d["others"], []);
    let cluster = s.run("3", FLAT, json!({"deployment": {"name": "cluster"}}));
    let d = s.t.json(&format!("/suite/{single}"));
    eq!(pick(&d, "deployment runs last_job"), ["single-node", 1, single]);
    eq!(each(&d["others"], "deployment"), ["cluster", ""]);
    eq!(pick(&s.t.json(&format!("/suite/{cluster}")), "deployment runs"), ["cluster", 1]);
}

/// Lines of three points, one after another as the suite runs them. `bad` says which results have errors, by the point and the line
fn grid(lines: usize, bad: impl Fn(usize, usize) -> bool) -> Value {
    let one = |x: usize, n: usize| {
        json!({"tag": format!("Read {n}"), "group": format!("G{n}"), "category": format!("{} events", 1000 * (x + 1)), "metrics": "ms",
               "less_better": true, "scores": [if bad(x, n) { 0 } else { 100 }], "errors": i32::from(bad(x, n)),
               "expected": {"growth": "flat"}, "seq_num": x * lines + n})
    };
    (0..3).flat_map(|x| (0..lines).map(move |n| (x, n))).map(|(x, n)| one(x, n)).collect()
}

#[test]
fn a_run_that_broke_is_one_problem() {
    let s = S::new();
    // The server has died at the last point, in the test 2
    let job = s.run("1", FLAT, json!({"tests": grid(12, |x, n| x == 2 && n >= 2)}));
    let v = s.verdict(job);
    eq!(pick(&v, "strip to_decide lines"), ["eeedpeepe", 1, 12]);
    eq!(
        pick(only(&v["problems"]), "kind group tag text open"),
        ["broken", "G2", "Read 2", "from this test, at 3000 events, 10 results have errors, in 10 charts", true]
    );
    eq!(v["groups"][5]["strip"], "eeeppeeee");
    eq!(s.t.json("/home/summary/")["undecided"], [{"job": job, "project": s.t.project, "charts": 1}]);
    // The zero of a broken result is not a slow one, and it is still in the data
    let line = s.t.json(&format!("/results/?jobs={job}"))["groups"][5]["flavours"][0].clone();
    eq!([&line["expected"][0]["out"], &line["expected"][0]["tolerated"], &line["cells"][0][2][3]], [json!([]), json!([]), json!(1)]);
    // The decision about the first test is about all of them
    let tests = json!([{"job": job, "group": "G2", "tag": "Read 2"}]);
    s.t.post("/problem/", json!({"kind": "problem", "title": "It dies", "description": "", "links": [], "tests": tests})).ok();
    eq!(s.verdict(job)["to_decide"], 0);
    // A few lines with errors are problems of their operations, and so are errors in the middle of a run. One is decided already
    eq!(s.verdict(s.run("2", FLAT, json!({"tests": grid(12, |x, n| x == 2 && n >= 9)})))["to_decide"], 3);
    eq!(s.verdict(s.run("3", FLAT, json!({"tests": grid(12, |x, _| x == 1)})))["to_decide"], 11);
}

#[test]
fn where_more_workers_stop_to_help() {
    let s = S::new();
    let test = |name: &str, workers: i64, score: f64, more: Value| {
        merge(
            json!({"tag": format!("{name}, {workers} worker{}", if workers == 1 { "" } else { "s" }), "group": name, "category": "1000 events",
                     "scores": [score], "metrics": "tasks/sec"}),
            more,
        )
    };
    let time = |workers: i64, score: f64| test("Create, latency", workers, score, json!({"metrics": "ms", "less_better": true}));
    let tests = json!([
        test("Create, rate", 1, 100.0, json!({})),
        test("Create, rate", 8, 500.0, json!({})),
        test("Create, rate", 64, 550.0, json!({})),
        time(1, 1.0),
        time(8, 2.0),
        time(64, 12.0),
        test("Read, rate", 1, 100.0, json!({})),
        test("Read, rate", 8, 700.0, json!({})),
        test("Read, rate", 64, 4000.0, json!({})),
    ]);
    let v = s.verdict(s.run("1", FLAT, json!({"tests": tests})));
    // It is told, but it is not a problem that waits for a decision
    eq!(pick(&v, "strip to_decide limits"), ["eeepepeee", 0, 0]);
    eq!(v["scaling"]["tests"], 2);
    eq!(pick(&v["scaling"]["usual"], "from to unit tests gain latency"), [8, 64, "worker", 1, 1.1, 6.0]);
    eq!(pick(only(&v["scaling"]["stops"]), "title from to"), ["Create, rate", 8, 64]);
    eq!(s.verdict(s.run("1", FLAT, json!({})))["scaling"], null);
}

#[test]
fn a_limit_of_the_suite() {
    let s = S::new();
    let job = |limit: Value| {
        let one = |x: i64| {
            json!({"tag": "Read", "group": "Orders", "category": format!("{x} events"), "metrics": "ms", "less_better": true,
                                  "scores": [22000], "expected": {"growth": "flat", "limit": limit}})
        };
        s.verdict(s.run("1", FLAT, json!({"tests": [one(1000), one(2000), one(3000)]})))
    };
    eq!(pick(&job(Value::Null), "strip limits"), ["eeeppeepe", 0]);
    let v = job(json!(50));
    eq!(pick(&v, "strip limits"), ["eeepdeepe", 1]);
    eq!(only(&v["problems"])["text"], "22000 ms at 3000 events, expected at most 50. 3 of 3 points are out of the zone");
}

#[test]
fn the_worst_load_is_told() {
    let s = S::new();
    let job = |op: &str, bound: i64, values: [i64; 3]| {
        let is_fine = |v: i64| if op == "=" { v == bound } else { (v > bound) == (op == ">") };
        let one = |(n, v): (usize, i64)| {
            let load = json!({"what": "Temporary files", "op": op, "bound": bound, "unit": "B/s", "value": v,
                              "verdict": if is_fine(v) { "proved" } else { "disproved" }});
            json!({"tag": "Read", "group": "Orders", "category": format!("{} events", 1000 * (n + 1)), "scores": [5], "expectations": [load]})
        };
        let tests: Vec<Value> = values.into_iter().enumerate().map(one).collect();
        only(&s.verdict(s.run("1", FLAT, json!({"tests": tests})))["problems"])["text"].clone()
    };
    eq!(job("=", 0, [0, 28, 3]), "Temporary files is 28 B/s, expected = 0 B/s");
    eq!(job("<", 10, [5, 28, 30]), "Temporary files is 30 B/s, expected < 10 B/s");
    eq!(job(">", 10, [50, 8, 3]), "Temporary files is 3 B/s, expected > 10 B/s");
}

/// The load of the results of one line, with the bound 50 for the CPU of the product, or of the client if it is a guard
fn load(values: &[f64], is_guard: bool, op: &str) -> Value {
    let tests = values.iter().enumerate().flat_map(|(n, v)| {
        let is_fine = if op == "=" { *v == 50.0 } else { *v < 50.0 };
        let item = json!({"what": "CPU", "op": op, "bound": 50, "unit": "%", "because": "it is small", "guard": is_guard, "value": v,
                          "verdict": if is_fine { "proved" } else { "disproved" }});
        ["Read", "Write"].map(|tag| {
            json!({"tag": tag, "group": format!("{tag} group"), "category": format!("{} events", 1000 * (n + 1)), "scores": [100],
                   "expectations": [item]})
        })
    });
    json!({"tests": tests.collect::<Vec<_>>()})
}

/// A container is at its limit while the computer around it has much left: the results are valid, and the answer is unsure
#[test]
fn a_limit_that_holds_the_product_back() {
    let s = S::new();
    let job = |ver: &str, values: [i64; 4]| {
        let tests = values.iter().enumerate().map(|(n, v)| {
            let item = json!({"what": "Free while a limit is reached: CPU", "op": "<=", "bound": 40, "unit": "%", "guard": true, "unsure": true,
                              "because": format!("a limit that is reached while the computer around it has much left holds the product back. server, {v}% free"), "value": v, "verdict": if *v > 40 { "disproved" } else { "proved" }});
            json!({"tag": "Read", "group": "Read group", "category": format!("{} events", 1000 * (n + 1)), "scores": [100], "expectations": [item]})
        });
        let id = s.run(ver, FLAT, json!({"tests": tests.collect::<Vec<_>>()}));
        (id, s.t.json(&format!("/verdicts/{id}/summary/"))["rows"][0].clone())
    };
    let (id, row) = job("1", [0, 75, 0, 60]);
    eq!(row["answers"].as_str().unwrap().chars().next(), Some('u'));
    let fact = row["facts"].as_array().unwrap().iter().find(|f| f["check"] == 0 && f["answer"] == "u").unwrap().clone();
    eq!(
        pick(&fact, "what real because"),
        ["The CPU limit does not hold the product back", "Held back in 2 of 4 results, for example at 2000 events", "server, 75% free"]
    );
    // It is no failed check of the load, and no result is left out
    eq!(s.verdict(id)["causes"], []);
    let cells = s.t.json(&format!("/results/?jobs={id}"));
    assert!(!cells.to_string().contains("expected <= 40"), "{cells}");
    // 38% is close to 40%, but this rule has no gray zone
    let (_, row) = job("2", [0, 38, 38, 38]);
    assert!(row["facts"].as_array().unwrap().iter().all(|f| f["check"] != 0 || f["load"].is_null() || f["answer"] == "p"), "{row}");
}

#[test]
fn one_cause_of_many_problems_with_its_evidence() {
    let s = S::new();
    let job = s.run("1", FLAT, load(&[10.0, 60.0, 70.0, 20.0], false, "<"));
    let v = s.verdict(job);
    let cause = only(&v["causes"]).clone();
    eq!(
        pick(&cause, "check what op bound because failed of value at bad open problem"),
        [8, "CPU", "<", 50, "it is small", 4, 8, 70, "3000 events", 2, true, null]
    );
    eq!(
        cause["lines"].as_array().unwrap().iter().map(|l| l.as_array().unwrap()[..6].to_vec()).collect::<Vec<_>>(),
        [json!(["Read group", "Read", 2, 4, 70, "3000 events"]), json!(["Write group", "Write", 2, 4, 70, "3000 events"])]
    );
    // The page of the job: each test with its expectations and with the failed results
    let table = s.t.json(&format!("/verdicts/{job}/summary/"));
    eq!(each(&table["rows"], "title"), ["Read", "Write"]);
    let row = table["rows"][0].clone();
    eq!(row["answers"], "eeeppeepd");
    let fact = row["facts"].as_array().unwrap().iter().find(|f| f["check"] == 8).unwrap().clone();
    eq!(pick(&fact, "check what answer own because at tag"), [8, "CPU < 50%", "d", true, "it is small", "3000 events", "Read"]);
    eq!(fact["real"], "70% at 3000 events. Out of the bound in 2 of 4 results");
    // All results are there for its chart, and the failed ones have a mark
    let points = fact["load"]["points"].as_array().unwrap().clone();
    eq!(points.iter().map(|p| p[3].as_i64().unwrap()).collect::<Vec<_>>(), [0, 1, 1, 0]);
    eq!([&points[1][0], &points[2][1]], [&json!("2000 events"), &json!(70.0)]);
    assert!(points[0][2].as_i64().unwrap() > 0);
    eq!(pick(only(&row["problems"]), "check reason kind open tests"), [8, "8", "first", true, [["Read group", "Read"]]]);
    s.t.get("/verdicts/999999/summary/").is(404);
}

#[test]
fn a_decision_covers_only_its_reason() {
    let s = S::new();
    // The same chart is slow, and its load is out of two bounds
    let item = |what: &str| json!({"what": what, "op": "<", "bound": 50, "value": 90, "verdict": "disproved"});
    let run = || {
        let tests = SLOW.iter().enumerate().map(|(n, v)| {
            json!({"tag": "Read", "group": "Orders", "category": format!("{} events", 1000 * (n + 1)), "less_better": true, "scores": [v],
                   "expected": {"growth": "flat"}, "expectations": [item("CPU"), item("Disk")]})
        });
        s.run("1", FLAT, json!({"tests": tests.collect::<Vec<_>>()}))
    };
    let job = run();
    let open = |job: i64| {
        let v = s.verdict(job);
        let causes = v["causes"].as_array().unwrap().iter().map(|c| (c["what"].clone(), c["open"].clone())).collect::<Vec<_>>();
        let checks =
            v["problems"].as_array().unwrap().iter().filter(|p| p["answer"] == "d").map(|p| (p["check"].clone(), p["open"].clone()));
        json!([v["to_decide"], causes, checks.collect::<Vec<_>>()])
    };
    let before = open(job);
    eq!(before[0], 1);
    eq!(before[1], [["CPU", true], ["Disk", true]]);
    let decide = |reason: &str| {
        let tests = json!([{"job": job, "group": "Orders", "tag": "Read", "reason": reason}]);
        let made = s.t.post("/problem/", json!({"kind": "problem", "title": format!("About {reason}"), "tests": tests})).ok().json();
        // An empty reason is not told
        eq!(made["tests"][0]["reason"], if reason.is_empty() { Value::Null } else { json!(reason) });
        made["id"].clone()
    };
    let cpu = decide("8:CPU");
    let after = open(job);
    eq!(after[0], 1);
    eq!(after[1], [["CPU", false], ["Disk", true]]);
    eq!(after[2], before[2]); // the slow chart and the other bound still wait
    // The next run too
    eq!(open(run())[1], after[1]);
    decide("8:Disk");
    let limits = |v: &Value| v[2].as_array().unwrap().iter().find(|p| p[0] == 8).unwrap()[1].clone();
    eq!([limits(&open(job)), open(job)[0].clone()], [false, 1]);
    // An empty reason is the whole chart, as before
    decide("");
    eq!(open(job)[0], 0);
    // Detached by the reason, and all of them without one
    let path = format!("/problem/{cpu}");
    let test = |reason: Value| merge(json!({"job": job, "group": "Orders", "tag": "Read"}), reason);
    let add = |reason: &str| {
        s.t.patch(&path, json!({"add_tests": [test(json!({"reason": reason}))]})).ok().json()["tests"].as_array().unwrap().len()
    };
    eq!([add("3"), add("3"), add("2")], [2, 2, 3]);
    let left = |t: Value| s.t.patch(&path, json!({"remove_tests": [t]})).ok().json()["tests"].as_array().unwrap().len();
    eq!([left(test(json!({"reason": "3"}))), left(test(json!({})))], [2, 0]);
    s.t.patch(&path, json!({"add_tests": [test(json!({"reason": "x".repeat(257)}))]})).is(400);
}

#[test]
fn one_moment_over_a_bound_is_a_glitch() {
    let s = S::new();
    let strip = |values: &[f64], is_guard: bool, op: &str| {
        s.verdict(s.run("1", FLAT, load(values, is_guard, op)))["strip"].as_str().unwrap().to_owned()
    };
    eq!(strip(&[10.0, 60.0, 10.0, 20.0], false, "<"), "eeeppeepp");
    eq!(strip(&[10.0, 10.0, 10.0, 60.0], false, "<"), "eeeppeepd"); // it has not come back
    eq!(strip(&[50.0, 51.0, 50.0, 50.0], false, "="), "eeeppeepd"); // such a thing must never be there
    // The client at its limit is only about the client: one of four results is fine, two are a warning. The line has its own answer
    eq!(strip(&[10.0, 60.0, 10.0, 20.0], true, "<"), "peeppeepe");
    eq!(strip(&[10.0, 60.0, 10.0, 60.0], true, "<"), "neeppeeee");
}

#[test]
fn the_expected_range_does_not_depend_on_the_environment() {
    let s = S::new();
    // The value of the client in each result, its bound is 50
    let run = |scores: [f64; 6], client: [i64; 6]| {
        let tests: Vec<Value> = (0..6).map(|n| {
            let guard = json!({"what": "CPU: client", "op": "<", "bound": 50, "unit": "%", "because": "", "guard": true, "value": client[n],
                               "verdict": if client[n] < 50 { "proved" } else { "disproved" }});
            json!({"tag": "Write", "group": "Orders", "category": format!("{} events", 1000 * (n + 1)), "metrics": "ms", "less_better": true,
                   "scores": [scores[n]], "expected": {"growth": "flat", "threshold": 10, "tolerance": 0}, "expectations": [guard]})
        }).collect();
        let job = s.t.job(json!({"suite_name": "env", "tests": tests}));
        let results = s.t.json(&format!("/results/?jobs={job}"));
        let zone = results["groups"][0]["flavours"][0]["expected"][0].clone();
        // Load client, Errors, Volume scale
        (s.verdict(job)["strip"].as_str().unwrap()[2..5].to_owned(), zone["high"][0].as_f64().map(f64::round), zone["out"].clone())
    };
    // At its limit in all results: the line still has its range and its answer
    eq!(run(FLAT, [90; 6]), ("npp".to_owned(), Some(110.0), json!([])));
    // The range is the same without it
    eq!(run(FLAT, [10; 6]), ("ppp".to_owned(), Some(110.0), json!([])));
    // A result out of the range is a fail, but nobody knows if the client was at its limit there
    eq!(run(SLOW, [10; 6]), ("ppd".to_owned(), Some(110.0), json!([5])));
    eq!(run(SLOW, [10, 10, 10, 10, 10, 90]), ("ppu".to_owned(), Some(110.0), json!([5])));
}

#[test]
fn a_moment_that_is_bad_for_many_charts() {
    let s = S::new();
    let job = |bad: usize| {
        let tests = (0..4).flat_map(|line| {
            (0..6).map(move |n| {
                let score = if n == 3 && line < bad { 900.0 } else { 100.0 };
                json!({"tag": format!("Read {line}, all"), "group": "Orders", "category": format!("{n}000 events"), "less_better": true,
                       "scores": [score], "expected": {"growth": "flat"}})
            })
        });
        s.verdict(s.run("1", FLAT, json!({"tests": tests.collect::<Vec<_>>()})))
    };
    let v = job(3);
    eq!(pick(&v, "strip problems moments"), ["eeeppeepe", [], [{"at": "3000 events", "unit": "events", "lines": 3}]]);
    eq!(job(2)["moments"], []);
}

#[test]
fn a_jump_that_the_suite_does_not_expect() {
    let s = S::new();
    let tests = [100.0, 101.0, 99.0, 100.0, 100.0, 410.0].iter().enumerate().map(
        |(n, v)| json!({"tag": "Read", "group": "Orders", "category": format!("{}000 events", n + 1), "less_better": true, "scores": [v]}),
    );
    let v = s.verdict(s.run("1", FLAT, json!({"tests": tests.collect::<Vec<_>>()})));
    eq!(pick(&v, "strip expects to_decide"), ["eeepdeepe", 0, 1]);
    let text = v["problems"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("410 loops/sec at 6000 events, expected at most ") && text.contains("The suite expects nothing"), "{text}");
}

/// Results of one line at 100, 200, 300... orders, with some rules
fn growing(tag: &str, metrics: &str, values: &[f64], rules: Value) -> Vec<Value> {
    let one = |(n, v): (usize, &f64)| {
        json!({"tag": tag, "group": "Orders", "category": format!("{} orders", 100 * (n + 1)), "metrics": metrics, "less_better": metrics == "ms",
               "scores": [v], "rules": rules, "loops": 20000})
    };
    values.iter().enumerate().map(one).collect()
}

/// The answer to a check and what is said about it
fn told(table: &Value, check: usize) -> Value {
    let row = only(&table["rows"]).clone();
    let facts: Vec<Value> =
        row["facts"].as_array().unwrap().iter().filter(|f| f["check"] == check).map(|f| pick(f, "what real answer own")).collect();
    json!([&row["answers"].as_str().unwrap()[check..=check], facts])
}

impl S {
    fn table(&self, tests: Vec<Value>) -> Value {
        // Each version is another product, so no run says how big the difference between runs is
        let job = self.run(uuid().as_str(), FLAT, json!({"tests": tests}));
        self.t.json(&format!("/verdicts/{job}/summary/"))
    }
}

#[test]
fn each_expectation_has_the_name_of_its_rule() {
    let s = S::new();
    let load = json!({"what": "Locks: deadlocks", "op": "=", "bound": 0, "unit": "", "because": "", "guard": false, "value": 0, "verdict": "proved"});
    let rules = json!({"slower": {"500": 60}, "errors_allowed": 0});
    let mut tests = growing("Read, 1 worker", "rps", &FLAT, rules.clone());
    tests.extend(growing("Read, 8 workers", "rps", &FLAT, rules));
    for test in &mut tests {
        test["expected"] = json!({"growth": "flat"});
        test["speedup"] = json!({"8": 1});
        test["expectations"] = json!([load]);
    }
    let table = s.table(tests);
    let facts = only(&table["rows"])["facts"].as_array().unwrap().clone();
    let mut names: Vec<_> = facts.iter().filter(|f| f["own"] == true).map(|f| f["rule"].as_str().unwrap()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, ["errors_allowed", "expect: Locks: deadlocks", "expected", "scaling", "slower"]);
}

#[test]
fn how_much_slower_with_more_data() {
    let s = S::new();
    let time = [4.0, 4.0, 4.0, 5.0, 6.0, 6.0, 6.0, 7.0, 8.0, 8.0];
    let rules = |slower: Value| json!({"slower": slower, "because": {"slower": "the index gets deeper"}});
    let at = |slower: Value| told(&s.table(growing("Read, latency", "ms", &time, rules(slower))), 4);
    let what = |place: i64, percent: i64| format!("At {place} orders a request is at most {percent}% slower than at the start");
    eq!(
        at(json!({"500": 60, "1000": 130})),
        ["p", [[what(500, 60), "50% slower, from 4 to 6 ms", "p", true], [what(1000, 130), "100% slower, from 4 to 8 ms", "p", true]]]
    );
    eq!(at(json!({"1000": 95})), ["u", [[what(1000, 95), "100% slower, from 4 to 8 ms", "u", true]]]);
    eq!(at(json!({"1000": 80})), ["d", [[what(1000, 80), "100% slower, from 4 to 8 ms", "d", true]]]);
    eq!(at(json!({"2000": 80})), ["d", [[what(2000, 80), "100% slower, from 4 to 8 ms already at 1000 orders", "d", true]]]);
    eq!(at(json!({"2000": 300})), ["e", [[what(2000, 300), "Not reached, the last result is at 1000 orders", "e", true]]]);
    // A rate that is two times lower is as slow as a time that is two times higher, and both are one row
    let rate = time.map(|t| 1000.0 / t);
    let both = [
        growing("Read, latency", "ms", &time, rules(json!({"1000": 80}))),
        growing("Read, rate", "rps", &rate, rules(json!({"1000": 80}))),
    ];
    let table = s.table(both.concat());
    let row = only(&table["rows"]);
    eq!(pick(row, "title group charts"), ["Read", "Orders", [["Orders", "Read, latency", "ms"], ["Orders", "Read, rate", "rps"]]]);
    eq!(
        pick(row["facts"].as_array().unwrap().iter().find(|f| f["check"] == 4).unwrap(), "check answer lines bad because"),
        [4, "d", 2, 2, "the index gets deeper"]
    );
    // Without an expectation it is only a hint, and nobody has to decide about it
    let table = s.table(growing("Read, latency", "ms", &time, Value::Null));
    eq!(told(&table, 4)[0], "u");
    eq!([&table["to_decide"], &only(&table["rows"])["problems"]], [&json!(0), &json!([])]);
    eq!(told(&s.table(growing("Read, latency", "ms", &[4.0; 5], Value::Null)), 4)[0], "p");
    eq!(told(&s.table(growing("Read, latency", "ms", &[4.0; 3], Value::Null)), 4)[0], "e");
    // The zone for the chart is a staircase
    let job = s.run("1", FLAT, json!({"tests": growing("Read, latency", "ms", &time, rules(json!({"200": 50, "900": 80})))}));
    let expected = s.t.json(&format!("/results/?jobs={job}"))["groups"][0]["flavours"][0]["expected"][0].clone();
    eq!(pick(&expected, "growth out slower"), ["slower", [8], [[200.0, 50.0], [900.0, 80.0]]]);
    eq!(expected["high"], [6.0, 6.0, 7.2, 7.2, 7.2, 7.2, 7.2, 7.2, 7.2, null]);
    let bad = json!({"tests": growing("Read", "ms", &time, json!({"slower": {"x": 1}}))});
    s.t.post("/job/", merge(json!({"uuid": uuid(), "job_title": "x"}), bad)).is(400);
}

#[test]
fn a_formula_for_more_workers() {
    let s = S::new();
    let table = |rates: [f64; 3], rules: Value| {
        let one = |(n, rate): (i64, f64)| {
            growing(&format!("Read, {n} worker{}, rate", if n == 1 { "" } else { "s" }), "rps", &[rate; 3], rules.clone())
        };
        told(&s.table([1, 8, 64].into_iter().zip(rates).flat_map(one).collect()), 5)
    };
    let rule = json!({"scaling": {"until": 8, "efficiency": 0.5}});
    let answers = |t: Value| t[1].as_array().unwrap().iter().map(|f| f[2].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let fine = table([100.0, 450.0, 500.0], rule.clone());
    eq!(fine[0], "p");
    eq!(fine[1][0], ["8 workers give at least 4 times the rate of one", "4.5 times", "p", true]);
    eq!(table([100.0, 380.0, 500.0], rule.clone())[0], "u");
    eq!(table([100.0, 300.0, 500.0], rule.clone())[0], "d");
    // More workers must not make it slower, whatever the suite says
    let fall = table([100.0, 900.0, 500.0], rule);
    eq!([&fall[0], &fall[1][1][1]], [&json!("d"), &json!("With 64 workers it is 0.556 times the rate with 8 workers")]);
    // Without a formula
    eq!(answers(table([100.0, 300.0, 310.0], Value::Null)), ["p"]);
    eq!(table([100.0, 150.0, 160.0], Value::Null)[0], "u");
    eq!(table([100.0, 300.0, 200.0], Value::Null)[0], "d");
}

#[test]
fn the_allowed_errors() {
    let s = S::new();
    let errors = |loops: i64, errors: [i64; 2], rules: Value| {
        let tests = errors.into_iter().enumerate().map(|(n, e)| {
            json!({"tag": "Read", "group": "Orders", "category": format!("{n}00 orders"), "scores": [5], "loops": loops, "errors": e, "rules": rules})
        });
        told(&s.table(tests.collect()), 3)
    };
    eq!(errors(5000, [0, 0], Value::Null), ["p", [["At most 0.01% of the requests fail", "No errors in 2 results", "p", false]]]);
    eq!(errors(20000, [1, 1], Value::Null)[0], "p");
    eq!(errors(1000, [0, 1], Value::Null)[0], "u");
    eq!(errors(1000, [1, 1], Value::Null)[0], "d");
    eq!(errors(20000, [0, 40], Value::Null)[1][0][1], "40 errors in 1 of 2 results, 0.1% of 40000 requests");
    eq!(errors(0, [0, 1], Value::Null)[0], "d");
    eq!(errors(20000, [0, 40], json!({"errors_allowed": 1}))[0], "p");
    eq!(
        errors(20000, [0, 1], json!({"errors_allowed": 0})),
        ["d", [["No request fails", "1 error in 1 of 2 results, 0.0025% of 40000 requests", "d", true]]]
    );
}

#[test]
fn open_connections() {
    let s = S::new();
    let open = |failed: usize, rules: Value| {
        let tests = (1..=4).map(|n| {
            json!({"tag": "Connect, open connections", "group": "Orders", "category": format!("{n}00 shops"), "metrics": "connections",
                   "scores": [n * 1000], "errors": if n > failed { 5 } else { 0 }, "rules": rules})
        });
        told(&s.table(tests.collect()), 6)
    };
    let hold = |n: i64| json!({"connections": {"hold": n}});
    eq!(open(4, hold(4000)), ["p", [["4000 connections stay open, none fails", "4000 open, none failed", "p", true]]]);
    eq!(open(3, hold(3000))[0], "p"); // it broke after the promised number
    eq!(open(2, hold(3000))[1][0][1], "2000 open, then 5 failed at 300 shops");
    eq!(open(2, hold(3000))[0], "d");
    eq!(open(4, hold(9000))[0], "u");
    eq!(open(4, Value::Null)[0], "u");
    eq!(open(3, Value::Null)[0], "d");
    // The connections are what grows, so the latency belongs to this column too
    let rules = json!({"dimension": "connections", "slower": {"400": 50}});
    let table = s.table(growing("Connect, latency", "ms", &[1.0, 1.0, 1.0, 5.0], rules));
    eq!(only(&table["rows"])["answers"], "eeepeedpe");
}

#[test]
fn the_background_load_between_the_tests() {
    let s = S::new();
    let background_load = |quiet: Value, wait: f64| json!({"quiet": quiet, "wait": wait, "after": "Write", "limit": {"cpu": 0.2, "disk": 5e6}, "samples": [[0, 2, 1e8], [wait, 1, 5e7]]});
    let of = |list: Vec<Value>| {
        let tests = list.into_iter().enumerate().map(
            |(n, background_load)| json!({"tag": "Read", "group": "Orders", "category": format!("{n}00 orders"), "scores": [5], "background_load": background_load}),
        );
        s.table(tests.collect())
    };
    let fine = || background_load(json!(true), 0.5);
    let bad = || background_load(json!(false), 30.0);
    eq!(
        told(&of(vec![fine(), fine()]), 1),
        ["p", [["The system is quiet before each test starts", "Quiet after 0.5 s, the longest wait was 0.5 s", "p", false]]]
    );
    let table = of(vec![fine(), bad()]);
    eq!(told(&table, 1)[1][0][1], "Not quiet in 1 of 2 tests, after a wait of 30 s after \"Write\", at 100 orders");
    let row = only(&table["rows"]);
    eq!([&row["answers"], &row["problems"][0]["open"]], [&json!("enepeeeee"), &json!(false)]);
    let fact = row["facts"].as_array().unwrap().iter().find(|f| f["check"] == 1).unwrap();
    let chart = only(&fact["background_load"]).clone();
    eq!(pick(&chart, "after at samples"), ["Write", "100 orders", [[0, 2, 1e8], [30.0, 1, 5e7]]]);
    eq!(told(&of(vec![fine(), fine(), fine(), bad()]), 1)[0], "p"); // one of many
    eq!(told(&of(vec![background_load(Value::Null, 0.0)]), 1)[0], "m");
    eq!(told(&of(vec![Value::Null]), 1)[0], "e");
}

#[test]
fn a_running_job_is_in_the_trends() {
    let s = S::new();
    let first = s.run("1", FLAT, json!({}));
    let last = s.run("2", SLOW, json!({}));
    let now = s.run("3", SLOW, json!({}));
    let other = s.run("3", SLOW, json!({"env_profile": {"name": "large"}}));
    let stranger = s.run("3", SLOW, json!({"suite_name": "stranger"}));
    let alive = |status: &str, age: i64| {
        let (beat, jobs) = (time(-age), format!("{now}, {other}, {stranger}"));
        s.t.exec(&format!(
            "UPDATE perftracker_jobmodel SET status = '{status}', heartbeat = '{beat}', progress_done = 3, progress_total = 12 WHERE id IN ({jobs})"
        ));
        s.t.json(&format!("/suite/{first}"))
    };
    let d = alive("RUNNING", 0);
    // The one with another profile is of another environment
    eq!(each(&d["trend"], "id"), [now, last, first]);
    eq!(each(&d["trend"], "running"), [true, false, false]);
    // The card with the jobs is about all environments
    eq!((each(&d["running"], "id"), each(&d["last_jobs"], "id")), (json!([other, now]), json!([last, first])));
    eq!(pick(&d["running"][0], "profile"), ["large"]);
    eq!(each(&d["trend"], "answers"), [["eeepdeepe"], ["eeepdeepe"], ["eeeppeepe"]]);
    eq!(d["trend"][0]["status"]["percent"], 25);
    // It says nothing about the suite yet
    eq!((each(&d["history"], "id"), d["job"]["id"].clone()), (json!([last, first]), json!(last)));
    // A job that waits has no tests, and a job without reports has ended
    let waits = alive("WAITING", 0);
    eq!((each(&waits["trend"], "id"), each(&waits["running"], "id")), (json!([last, first]), json!([other, now])));
    let silent = alive("RUNNING", 60);
    eq!((each(&silent["trend"], "running"), silent["running"].clone()), (json!([false, false, false]), json!([])));
}

#[test]
fn the_running_jobs_of_a_suite_without_a_name() {
    let s = S::new();
    // Such jobs are of one suite if they have the same title
    let one = |suite: &str, title: &str| s.run("1", FLAT, json!({"suite_name": suite, "job_title": title}));
    let ended = one("", "Disk");
    let now = one("", "Disk");
    let named = one("Disk", "Nightly");
    let others = [one("", "Network"), one("Network", "Disk")];
    let deleted = one("", "Disk");
    s.t.exec(&format!(
        "UPDATE perftracker_jobmodel SET status = 'RUNNING', heartbeat = '{}' WHERE id IN ({now}, {named}, {}, {}, {deleted})",
        time(0),
        others[0],
        others[1]
    ));
    s.t.exec(&format!("UPDATE perftracker_jobmodel SET deleted = true WHERE id = {deleted}"));
    let d = s.t.json(&format!("/suite/{ended}"));
    eq!(each(&d["running"], "id"), [named, now]);
    eq!(each(&d["last_jobs"], "id"), [ended]);
}

#[test]
fn the_page_of_suites_without_a_search() {
    let s = S::new();
    let one = |suite: &str, title: &str| s.run("1", FLAT, json!({"suite_name": suite, "job_title": title}));
    let first = one("disk", "Disk 1");
    // A job without the name of a suite belongs to the suite that is named as its title
    let nameless = one("", "disk");
    let other = one("", "Only a title");
    let last = one("disk", "Disk 2");
    let page = s.t.json("/suite/?page=1&search=");
    eq!(page["total"], 2);
    eq!(each(&page["suites"], "name"), ["disk", "Only a title"]);
    eq!(each(&page["suites"], "id"), [first, other]);
    eq!(each(&page["suites"], "runs"), [3, 1]);
    // The search reads all suites, and must say the same
    eq!(s.t.json("/suite/?page=1&search=lab-1"), page);
    eq!(s.t.json("/suite/?page=2")["suites"], []);
    eq!(s.t.json("/suite/?page=2")["total"], 2);
    for job in [first, nameless, last] {
        eq!([&s.verdict(job)["suite"], &s.t.json(&format!("/suite/{job}"))["id"]], [first, first]);
    }
    s.t.get("/suite/999999").is(404);
    // A deleted job is in no suite
    s.t.patch(&format!("/job/{other}"), json!({"deleted": true})).ok();
    eq!(s.t.json("/suite/?page=1")["total"], 1);
}

/// Growth is the trend of a line, and noise is the distance of its results from this trend
#[test]
fn noise_is_not_degradation() {
    let s = S::new();
    let of = |values: &[f64], rules: Value| {
        let table = s.table(growing("Read, latency", "ms", values, rules));
        let row = only(&table["rows"]).clone();
        (told(&table, 7), told(&table, 4)[0].clone(), row, table)
    };
    let typical = |percent: &str, n: usize| format!("{percent}% from the trend, in {n} results");
    let within = |percent: i64| format!("A typical result is within {percent}% of the trend");
    // It becomes five times slower, but it is steady
    let (found, volume, row, table) = of(&[10.0, 20.0, 30.0, 40.0, 50.0, 60.0], Value::Null);
    eq!([found, volume], [["p", [[within(10), typical("0", 6), "p", false]]], "u"]);
    eq!(row["variation"], [["Orders", "Read, latency", 0.0]]);
    eq!(table["variation"], {"typical": 0.0, "worst": 0.0, "worst_tag": "Read, latency", "lines": 1});
    // It does not become slower, but it jumps
    let jumps = [10.0, 14.0, 10.0, 14.0, 10.0, 14.0, 10.0, 14.0];
    let (found, volume, row, table) = of(&jumps, Value::Null);
    eq!(found, ["n", [[within(10), typical("28.6", 8), "n", false]]]);
    assert!(volume != "d", "{volume}");
    // It is a warning about the results: nobody has to decide about it
    eq!([&row["problems"][0]["check"], &row["problems"][0]["answer"], &table["to_decide"]], [&json!(7), &json!("n"), &json!(0)]);
    // One bad result is a glitch, also in a short line
    eq!(of(&[10.0, 10.0, 50.0, 10.0, 10.0], Value::Null).0[0], "p");
    // With three results there is a number, but nobody can be sure. Two results have no trend
    eq!(
        of(&[10.0, 15.0, 10.0], Value::Null).0,
        ["u", [[within(10), format!("{}. It needs 5 results to be sure", typical("50", 3)), "u", false]]]
    );
    eq!(of(&[10.0, 15.0], Value::Null).0[0], "e");
    // The suite knows how much is normal for this test. More than that is a problem of the product
    let rule = |percent: i64| json!({"variation": percent, "because": {"variation": "the cache is warm"}});
    eq!(of(&jumps, rule(40)).0, ["p", [[within(40), typical("28.6", 8), "p", true]]]);
    eq!(of(&jumps, rule(25)).0[0], "u");
    let (found, _, row, table) = of(&jumps, rule(15));
    eq!([&found[0], &table["to_decide"]], [&json!("d"), &json!(1)]);
    let fact = row["facts"].as_array().unwrap().iter().find(|f| f["check"] == 7).unwrap();
    eq!(pick(fact, "own rule because"), [true, "variation", "the cache is warm"]);
    // The places are ten times further each time: a smooth curve is not a jump
    let curve = |n: i64, v: f64| json!({"tag": "Read", "group": "Orders", "category": format!("{n} orders"), "metrics": "ms", "less_better": true, "scores": [v]});
    let decades = [(1000, 3.0), (10_000, 4.0), (100_000, 5.0), (1_000_000, 6.0), (10_000_000, 7.0)];
    eq!(told(&s.table(decades.iter().map(|(n, v)| curve(*n, *v)).collect()), 7)[0], "p");
    // A number of failed connections has no trend
    eq!(told(&s.table(growing("Connect", "failed connections", &[0.0, 4.0, 0.0, 5.0, 0.0], Value::Null)), 7)[0], "e");
    for bad in [json!(0), json!("15"), json!(1001)] {
        s.t.post("/job/", json!({"uuid": uuid(), "job_title": "x", "tests": growing("Read", "ms", &FLAT, json!({"variation": bad}))}))
            .is(400);
    }
}

/// A line that jumps leaves its zone by chance, but a big change is real
#[test]
fn a_small_change_of_a_line_that_jumps() {
    let s = S::new();
    let volume =
        |values: &[f64], percent: i64| told(&s.table(growing("Read, latency", "ms", values, json!({"slower": {"800": percent}}))), 4);
    let (steady, jumps) = ([10.0, 10.0, 10.0, 10.5, 11.0, 12.0, 12.0, 12.0], [10.0, 14.0, 10.0, 14.0, 10.0, 14.0, 12.0, 15.0]);
    eq!(volume(&steady, 5)[0], "d");
    let found = volume(&jumps, 20);
    eq!(found[0], "u");
    let text = found[1][0][1].as_str().unwrap().to_owned();
    assert!(text.contains("The results jump by ") && text.ends_with("so it can be a chance"), "{text}");
    eq!(volume(&jumps.map(|v| if v > 14.0 || v == 12.0 { v * 5.0 } else { v }), 20)[0], "d");
}

/// The noise is known as soon as a line has three results, the job does not need to end
#[test]
fn the_noise_of_a_running_job() {
    let s = S::new();
    let id = uuid();
    let send = |n: usize| {
        let values = [10.0, 14.0, 10.0, 14.0, 10.0, 14.0];
        s.t.upload(json!({"uuid": id, "suite_name": "orders", "begin": time(-60), "tests": growing("Read, latency", "ms", &values[..n], Value::Null)})).ok();
        told(&s.t.json(&format!("/verdicts/{}/summary/", s.t.last("jobmodel"))), 7)[0].clone()
    };
    eq!([2, 3, 6].map(send), ["e", "u", "n"]);
}

/// The row of the only test in the summary of a job
fn only_row(s: &S, job: i64) -> Value {
    only(&s.t.json(&format!("/verdicts/{job}/summary/"))["rows"]).clone()
}

/// The expectation that the line stays flat
fn flat_of(s: &S, job: i64) -> Value {
    only_row(s, job)["facts"].as_array().unwrap().iter().find(|f| f["reason"] == "4:expected").unwrap().clone()
}

#[test]
fn a_person_confirms_or_ignores_a_verdict() {
    let s = S::new();
    s.run("1", FLAT, json!({}));
    let job = s.run("2", SLOW, json!({}));
    let fact = flat_of(&s, job);
    eq!(pick(&fact, "answer confirmation problem rerun tests"), ["d", null, null, null, [["Orders", "Read"]]]);
    let shown = |job: i64| only_row(&s, job)["shown"].clone();
    eq!(shown(job), "eeepdeepe");
    eq!(shown(job), only_row(&s, job)["answers"]);

    // The title and the text are from the verdict
    let tests = |job: i64| json!([{"job": job, "group": "Orders", "tag": "Read", "reason": "4:expected"}]);
    let made = s.t.post("/problem/", json!({"tests": tests(job)})).ok().json();
    eq!(pick(&made, "kind status tests"), ["problem", "open", tests(job)]);
    let (title, text) = (made["title"].as_str().unwrap(), made["description"].as_str().unwrap());
    assert!(title.starts_with("Read: Volume scale: "), "{title}");
    let link = format!("[#{job}](/{}/job/{job}) Run 2", s.t.project);
    for part in
        ["**Verdict:** Fail", "**Measured:** 160 ms at 6000 events", &link, "**Target:** shop, 2", "**Suite:** orders", "lab-1", "- Read"]
    {
        assert!(text.contains(part), "{part}: {text}");
    }
    let path = format!("/problem/{}", made["id"]);
    let state = |job: i64| json!([flat_of(&s, job)["confirmation"], shown(job), s.verdict(job)["to_decide"]]);
    eq!(state(job), ["open", "eeepoeepe", 0]);
    eq!(flat_of(&s, job)["problem"]["id"], made["id"]);

    // It is open, so the next job has the same problem. It is closed there, and then a newer job waits for a person again
    let next = s.run("3", SLOW, json!({}));
    eq!(state(next), ["open", "eeepoeepe", 0]);
    s.t.patch(&path, json!({"status": "closed", "add_tests": tests(next)})).ok();
    eq!([state(job), state(next)], [["closed", "eeepceepe", 0], ["closed", "eeepceepe", 0]]);
    let last = s.run("4", SLOW, json!({}));
    eq!(state(last), [null, "eeepdeepe", 1]);

    // Ignored is for the next jobs too. The verdict itself is the same
    s.t.patch(&path, json!({"status": "ignored", "add_tests": tests(last)})).ok();
    eq!([state(last), state(s.run("5", SLOW, json!({})))], [["ignored", "eeepieepe", 0], ["ignored", "eeepieepe", 0]]);
    eq!(flat_of(&s, last)["answer"], "d");

    // A new problem about nothing has no title
    s.t.post("/problem/", json!({"tests": [{"job": job, "group": "Orders", "tag": "Nothing"}]})).is(400);
    s.t.post("/problem/", json!({})).is(400);
}

#[test]
fn a_request_to_run_again_is_closed_when_the_test_has_passed() {
    let s = S::new();
    let job = s.run("1", SLOW, json!({}));
    let ask = |job: i64| {
        let tests = json!([{"job": job, "group": "Orders", "tag": "Read", "reason": "4:expected"}]);
        s.t.post("/problem/", json!({"kind": "rerun", "tests": tests})).ok().json()["id"].clone()
    };
    let id = ask(job);
    let request = || s.t.json(&format!("/problem/{id}"));
    eq!(pick(&flat_of(&s, job), "confirmation problem"), [null, null]); // it is not a confirmation
    eq!(pick(&flat_of(&s, job)["rerun"], "id status"), [id, "open"]);

    // Nothing of it is the same test under the same conditions
    let host = json!([{"name": "lab-2", "uuid": "21111111-2222-3333-4444-555555555555"}]);
    let part: Vec<Value> = (1..4)
        .map(|n| {
            json!({"tag": "Read", "group": "Orders", "category": format!("{} events", 1000 * n), "metrics": "ms", "less_better": true,
                   "scores": [100], "expected": {"growth": "flat", "threshold": 10, "tolerance": 0}})
        })
        .collect();
    let old = |hours: i64| time(-3600 * hours).replace(' ', "T");
    for (why, values, more) in [
        ("it fails again", SLOW, json!({})),
        ("another computer", FLAT, json!({"env_nodes": host})),
        ("no computer", FLAT, json!({"env_nodes": []})),
        ("another suite", FLAT, json!({"suite_name": "payments"})),
        ("another product", FLAT, json!({"product_name": "bank"})),
        ("less data", FLAT, json!({"tests": part})),
        ("an older run", FLAT, json!({"begin": old(300), "end": old(299)})),
        ("another test", FLAT, json!({"tests": [{"tag": "Write", "group": "Orders", "scores": [1]}]})),
    ] {
        s.run("2", values, more);
        assert_eq!(request()["status"], "open", "{why}");
    }

    // The versions of the product and of the suite can be new
    let last = s.run("3", FLAT, json!({"suite_ver": "9"}));
    let closed = request();
    eq!(closed["status"], "closed");
    let text = closed["description"].as_str().unwrap();
    assert!(text.contains("**Closed by PerfTracker:**") && text.contains(&format!("[#{last}](/{}/job/{last})", s.t.project)), "{text}");
    eq!(flat_of(&s, job)["rerun"]["status"], "closed");

    // All tests of a request must pass
    let two = json!([{"job": job, "group": "Orders", "tag": "Read"}, {"job": job, "group": "Orders", "tag": "Gone"}]);
    let id = s.t.post("/problem/", json!({"kind": "rerun", "title": "Both", "tests": two})).ok().json()["id"].clone();
    s.run("4", FLAT, json!({}));
    eq!(s.t.json(&format!("/problem/{id}"))["status"], "open");
}
