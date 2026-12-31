//! /comparison/: the comparisons, their tests, tables, labels and the analysis of the charts
use crate::common::*;

struct C {
    t: T,
    jobs: [i64; 2],
    id: i64,
    path: String,
}

fn two_jobs(t: &T) -> [i64; 2] {
    [(10, vec![]), (20, vec![json!({"tag": "hash", "group": "cpu", "scores": [7]})])].map(|(score, more)| {
        let mut tests: Vec<_> = [1, 2]
            .iter()
            .map(|n| json!({"tag": "read", "group": "disk", "category": format!("{n} threads"), "scores": [score * n]}))
            .collect();
        tests.extend(more);
        t.job(json!({"suite_ver": score.to_string(), "tests": tests}))
    })
}

fn new() -> C {
    let t = T::new();
    t.login();
    let jobs = two_jobs(&t);
    let id = t.post("/comparison/", json!({"title": "My comparison", "jobs": jobs})).ok().json()["id"].as_i64().unwrap();
    C { t, jobs, id, path: format!("/comparison/{id}") }
}

#[test]
fn get() {
    let C { t, jobs, id, path } = new();
    let data = t.json(&path);
    eq!(pick(&data, "id title deleted baseline suite_ver tests_total"), [id, "My comparison", false, null, "10, 20", [2, 3]]);
    eq!(each(&data["jobs"], "id"), jobs);
    t.get(&format!("~{path}")).ok();
}

#[test]
fn types() {
    let C { t, jobs, .. } = new();
    let types =
        json!({"charts_type": "Bar charts", "tables_type": "Hide all tables", "tests_type": "All tests", "values_type": "Max values"});
    let good = json!({"title": "c", "jobs": jobs, "baseline": jobs[1]});
    let id = t.post("/comparison/", merge(good.clone(), types.clone())).ok().json()["id"].clone();
    let data = t.json(&format!("/comparison/{id}"));
    eq!(data["baseline"], jobs[1]);
    for key in types.as_object().unwrap().keys() {
        assert!(data[key].as_i64().unwrap() > 0, "{key}: {data}"); // 0 is the default
        t.post("/comparison/", merge(good.clone(), json!({key: "nope"}))).is(400).has("Unknown type: nope");
    }
    for name in ["Auto", "No charts", "XY-line", "XY-line + trend", "Bar charts", "Bar + trend"] {
        let id = t.post("/comparison/", merge(good.clone(), json!({"charts_type": name}))).ok().json()["id"].clone();
        t.get(&format!("~/comparison/{id}")).ok();
    }
}

#[test]
fn wrong_requests() {
    let C { t, jobs, path, .. } = new();
    let long = "x".repeat(513);
    for (method, path) in [("post", "/comparison/"), ("put", &path)] {
        t.all(
            400,
            method,
            path,
            [
                json!({"jobs": jobs}),
                json!({"title": "c"}),
                json!({"title": "c", "jobs": jobs[0]}),
                json!({"title": "c", "jobs": [1_000_000]}),
                json!({"title": "c", "jobs": ["x"]}),
                json!({"title": "c", "jobs": [null]}),
                json!({"title": "c", "jobs": [jobs[0]], "baseline": jobs[1]}),
                json!(1),
                json!({"title": 5, "jobs": jobs}),
                json!({"title": long, "jobs": jobs}),
                json!({"title": "a\0", "jobs": jobs}),
            ],
        );
        t.send(method, path, "not json").is(400);
        t.send(method, path, b"\xff".as_slice()).is(400);
    }
    t.put(&path, Body::Raw(json!({"title": "c", "jobs": jobs}).to_string().into(), "text/plain")).is(400);
    eq!(t.sql("SELECT title FROM perftracker_comparisonmodel"), [["My comparison"]]);
    t.post(&path, json!({})).is(501);
    for method in ["get", "put", "patch", "delete"] {
        t.send(method, "/comparison/999", json!({})).is(404);
    }
    for path in ["group/", "tables", "group/0/section/1", "group/0/test/", "group/0/test/1"] {
        t.get(&format!("/comparison/999/{path}")).is(404);
    }
    t.get("/comparison/999/group/0/section/1/properties").is(400);
}

#[test]
fn put_patch_delete_restore() {
    let C { t, jobs, path, .. } = new();
    let third = t.job(json!({}));
    let reversed = [jobs[1], jobs[0]];
    t.put(&path, json!({"title": "New", "jobs": reversed, "baseline": jobs[0]})).ok();
    let shown = || {
        let data = t.json(&path);
        json!([data["title"], each(&data["jobs"], "id"), data["baseline"], data["deleted"]])
    };
    eq!(shown(), ["New", reversed, jobs[0], false]);
    t.patch(&path, json!({"baseline": third})).is(400);
    t.patch(&path, json!({"jobs": [third, jobs[1]]})).ok();
    eq!(shown(), ["New", [third, jobs[1]], null, false]);
    eq!(each(&t.rows(&format!("/comparison/?job={third}")), "id"), [t.last("comparisonmodel")]);
    t.delete(&path).ok();
    eq!(t.rows("/comparison/"), []);
    t.patch(&path, json!({"title": "Renamed"})).ok();
    eq!(shown()[3], true);
    t.patch(&path, json!({"deleted": false})).ok();
    eq!(shown(), ["Renamed", [third, jobs[1]], null, false]);
}

#[test]
fn all_projects() {
    let C { t, jobs, .. } = new();
    t.post("!/api/v1.0/0/comparison/", json!({"title": "c", "jobs": jobs})).ok();
    eq!(t.sql("SELECT DISTINCT project_id FROM perftracker_comparisonmodel"), [[t.project]]);
    t.post("!/api/v1.0/0/comparison/", json!({"title": "c", "jobs": []})).is(400);
}

#[test]
fn the_jobs_are_gone() {
    let C { t, jobs, path, .. } = new();
    for job in jobs {
        t.form(&format!("!/admin/perftracker/jobmodel/{job}/delete/"), &[("post", "yes")]).is(302);
    }
    eq!(t.count("jobmodel"), 0);
    t.patch(&path, json!({"jobs": []})).is(400);
    t.patch(&path, json!({"title": "New"})).ok();
    t.patch(&path, json!({"deleted": true})).ok();
    eq!(pick(&t.json(&path), "title deleted"), ["New", true]);
    t.patch(&path, json!({"deleted": false})).ok();
    let labels = format!("{path}/group/0/section/7/properties");
    t.get(&labels).is(400);
    t.put(&labels, json!({"7": {}})).is(400);
}

#[test]
fn deleted_is_only_marked() {
    let C { t, jobs, id, .. } = new();
    let uuid = t.uuid_of("jobmodel", jobs[0]);
    let state =
        || t.sql(&format!("SELECT CASE WHEN deleted THEN 1 ELSE 0 END, tests_total FROM perftracker_jobmodel WHERE id = {}", jobs[0]));
    t.patch(&format!("/job/{}", jobs[0]), json!({"deleted": true})).ok();
    eq!(each(&t.rows("/job/"), "id"), [jobs[1]]);
    eq!(t.count("testmodel"), 5);
    // The comparison still has the job
    let results = t.json(&format!("/results/?jobs={},{}&comparison={id}", jobs[0], jobs[1]));
    eq!(each(&results["jobs"], "id"), jobs);
    // New results of a running job do not restore it, a new upload of the whole job does
    let tests = json!([{"tag": "read", "group": "disk", "scores": [1]}]);
    t.upload(json!({"uuid": uuid, "append": true, "tests": tests})).ok();
    eq!(state(), [[1, 3]]);
    t.upload(json!({"uuid": uuid, "tests": tests})).ok();
    eq!(state(), [[0, 1]]);
}

#[test]
fn tests_side_by_side() {
    let C { t, jobs, path, .. } = new();
    let mut groups: Vec<_> = find1(r#""tag":\s*"(\w+)""#, &t.get(&format!("{path}/group/")).ok().text());
    groups.sort();
    eq!(groups, ["cpu", "disk"]);
    let all = t.json(&format!("{path}/group/0/test/"));
    eq!(each(&all, "recordsTotal"), [5, 5]); // in the whole database
    eq!([all[0]["data"].as_array().unwrap().len(), all[1]["data"].as_array().unwrap().len()], [2, 3]);

    let id = |cond: &str| t.one(&format!("SELECT id FROM perftracker_testmodel WHERE {cond}"));
    let tests = t.json(&format!("{path}/group/0/test/{}", id(&format!("job_id = {} AND category = '2 threads'", jobs[0]))));
    eq!(
        [pick(&tests[0], "job category avg_score"), pick(&tests[1], "job category avg_score")],
        [[jobs[0], "2 threads", 20], [jobs[1], "2 threads", 40]]
    );
    let tests = t.json(&format!("{path}/group/0/test/{}", id("tag = 'hash'")));
    eq!([tests[0].get("tag"), tests[1].get("tag")], [null, "hash"]);
    eq!(t.json(&format!("{path}/group/0/test/1000000")), []);
}

#[test]
fn tables() {
    let C { t, jobs, path, .. } = new();
    // The pages load the tables on demand, also the ones that the comparison hides
    t.put(&path, json!({"title": "c", "jobs": jobs, "tables_type": "Hide all tables"})).ok();
    let tables = t.json(&format!("{path}/tables"));
    let mut rows = json!({});
    for (section, table) in tables.as_object().unwrap() {
        for row in table["table_data"].as_array().unwrap() {
            rows[row[3].as_str().unwrap()] = json!([row[4], row[7]]);
        }
        eq!(t.json(&format!("{path}/group/0/section/{section}")), {section: table});
    }
    eq!(pick(&json!({"1": rows["1 threads"], "2": rows["2 threads"]}), "1 2"), [[10, 20], [20, 40]]);
}

#[test]
fn labels_of_a_chart() {
    let C { t, jobs, path, .. } = new();
    let properties = |path: &str| format!("{path}/group/0/section/7/properties");
    let url = properties(&path);
    eq!(t.json(&url), {});
    let data = json!({"serie": [[1, 2], [2, 4]], "less_better": 0, "chart_is_ok": "True", "function_type": "Linear", "outliers": "Many", "deviation": "False"});
    t.put(&url, json!({"7": data})).ok();
    eq!(t.json(&url), {"7": {"function_type": 2, "outliers": 2, "deviation": 0, "anomaly": null, "chart_is_ok": 1}});
    // The labels of another comparison are its own
    let other = t.post("/comparison/", json!({"title": "c", "jobs": [jobs[1], jobs[0]]})).ok().json()["id"].clone();
    let other = properties(&format!("/comparison/{other}"));
    let label = |url: &str, is_ok: &str| t.put(url, json!({"7": {"serie": [[1, 2]], "less_better": 0, "chart_is_ok": is_ok}})).ok();
    label(&other, "False");
    eq!([&t.json(&url)["7"]["chart_is_ok"], &t.json(&other)["7"]["chart_is_ok"]], [1, 0]);
    label(&url, "False");
    eq!(t.count("traindatamodel"), 2);
}

#[test]
fn wrong_labels() {
    let C { t, path, .. } = new();
    let url = format!("{path}/group/0/section/7/properties");
    let good = json!({"serie": [[1, 2]], "less_better": 0, "chart_is_ok": "True"});
    let with = |fields: Value| json!({"7": merge(good.clone(), fields)});
    t.all(
        400,
        "put",
        &url,
        [
            json!({"7": {}}),
            with(json!({"serie": "x"})),
            with(json!({"serie": [["a", "b"]]})),
            json!({"7": {"serie": [[1, 2]], "less_better": 0}}),
            with(json!({"chart_is_ok": "maybe"})),
            json!(1),
            json!({}),
            json!({"7": 1}),
            with(json!({"serie": [{"x": 1}]})),
        ],
    );
    t.put(&url, "not json").is(400);
    t.put(&url, b"\xff".as_slice()).is(400);
    eq!(t.count("traindatamodel"), 0);
}

#[test]
fn analyze() {
    let C { t, path, .. } = new();
    let url = format!("{path}/analyze");
    let points = |f: fn(f64) -> f64| (1..9).map(|n| json!([n, f(f64::from(n))])).collect::<Value>();
    let result = t.post(&url, json!({"1": points(|n| 2.0 * n), "2": points(|n| 100.0 / n)})).ok().json();
    eq!([&result["1"]["type"], &result["2"]["type"], &result["1"]["incline"], &result["1"]["confidence"]], ["lin", "hyp", 2, "high"]);
    assert!(result["2"]["incline"].as_f64().unwrap() < 0.0);
    t.all(
        400,
        "post",
        &url,
        [
            json!(1),
            json!({}),
            json!({"1": []}),
            json!({"1": 5}),
            json!({"1": [[1, 2]]}),
            json!({"1": [["a", "b"]]}),
            json!({"1": [[1]]}),
            json!({"1": [1, 2]}),
            json!({"1": [{"x": 1}]}),
        ],
    );
    t.post(&url, "not json").is(400);
    t.post(&url, b"\xff".as_slice()).is(400);
}

#[test]
fn pages_of_the_list() {
    let t = T::new();
    for title in ["a", "b", "c"] {
        t.add("comparisonmodel", json!({"project_id": t.project, "title": title, "_job_ids": "[]"}));
    }
    eq!(each(&t.rows("/comparison/?order[0][column]=1&order[0][dir]=asc&start=1&length=1"), "title"), ["b"]);
    eq!(t.rows("/comparison/").as_array().unwrap().len(), 3);
}

#[test]
fn search_and_order_of_the_list() {
    let t = T::new();
    let job = |suite: &str, host: &str, errors: &[i64]| {
        let tests: Vec<Value> =
            errors.iter().enumerate().map(|(n, e)| json!({"tag": format!("t{n}"), "scores": [1], "errors": e})).collect();
        t.job(json!({"suite_name": suite, "env_nodes": [{"name": host, "uuid": uuid()}], "tests": tests}))
    };
    let (a, b, c) = (job("disk", "lab-1", &[0]), job("disk", "lab-2", &[1, 2]), job("net", "lab-2", &[0, 0, 1]));
    let compare = |title: &str, jobs: &[i64]| t.post("/comparison/", json!({"title": title, "jobs": jobs})).ok().json()["id"].clone();
    compare("one", &[a, b]);
    compare("two", &[b, c]);
    let id = compare("three", &[c]);
    let found = |more: &str| each(&t.rows(&format!("/comparison/?start=0&length=50&order[0][column]=1&order[0][dir]=asc&{more}")), "title");
    eq!(found("q="), ["one", "two", "three"]);
    eq!(found("q=TH"), ["three"]);
    eq!(found("q=disk"), ["one", "two"]);
    eq!(found("q=disk%20net"), ["two"]);
    eq!(found("q=lab-1"), ["one"]);
    eq!(found(&format!("q=%23{b}%20two")), ["two"]);
    eq!(found(&format!("q=%23{id}%20three")), ["three"]);
    let page = t.json("/comparison/?start=0&length=1&q=disk");
    eq!(pick(&page, "recordsTotal recordsFiltered"), [3, 2]);
    let sorted = |column: i64, dir: &str| each(&t.rows(&format!("/comparison/?order[0][column]={column}&order[0][dir]={dir}")), "title");
    eq!(sorted(7, "asc"), ["one", "two", "three"]); // the smallest job has 1, 2 and 3 tests
    eq!(sorted(7, "desc"), ["three", "two", "one"]);
    eq!(sorted(8, "asc")[0], "three"); // 1 test with errors, the others have 2 and 3
    eq!(sorted(8, "desc")[0], "two");
}

#[test]
fn metrics_of_the_comparisons() {
    let t = T::new();
    let job = |run: &str| {
        let links = if run.is_empty() { json!({}) } else { json!({"Grafana": format!("http://grafana/d/perf-run?var-run={run}")}) };
        t.job(json!({"links": links}))
    };
    let compare = |title: &str, jobs: &[i64]| t.post("/comparison/", json!({"title": title, "jobs": jobs})).ok().json()["id"].clone();
    let id = compare("A \"quoted\" \\ title\n", &[job("r1"), job("r2")]);
    compare("No runs", &[job("")]);
    eq!(
        t.get("!/metrics/comparisons").ok().text(),
        format!("perf_comparison{{id=\"{id}\",title=\"#{id} A 'quoted' / title\",runs=\"comparison-{id}|r1|r2\"}} 1\n")
    );
}
