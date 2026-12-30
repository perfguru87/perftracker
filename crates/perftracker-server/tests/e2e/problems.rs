//! /problem/
use crate::common::*;

fn new() -> T {
    let t = T::new();
    t.login();
    t
}

fn job(t: &T) -> i64 {
    t.job(json!({"tests": [{"tag": "write, 1 workers", "group": "disk", "scores": [1]}, {"tag": "write, 8 workers", "group": "disk", "scores": [8]}]}))
}

fn test(job: i64, workers: i32) -> Value {
    json!({"job": job, "group": "disk", "tag": format!("write, {workers} workers")})
}

fn problem(t: &T, fields: Value) -> R {
    t.post("/problem/", merge(json!({"title": "Slow disk"}), fields))
}

#[test]
fn create_and_change() {
    let t = new();
    let job = job(&t);
    let links = json!(["https://github.com/org/repo/issues/1"]);
    let created = problem(&t, json!({"links": links, "tests": [test(job, 1)], "description": "Since May"})).ok().json();
    let path = format!("/problem/{}", created["id"]);
    let fields = "title description kind status author links tests";
    eq!(pick(&t.json(&path), fields), ["Slow disk", "Since May", "bug", "open", "admin", links, [test(job, 1)]]);
    eq!(t.patch(&path, json!({"add_tests": [test(job, 8)]})).ok().json()["tests"].as_array().unwrap().len(), 2);
    let changed = t.patch(&path, json!({"status": "closed", "remove_tests": [test(job, 1)]})).ok().json();
    eq!(pick(&changed, "title status tests"), ["Slow disk", "closed", [test(job, 8)]]);
    // Only the given fields change
    t.patch(&path, json!({"links": ["http://a/"]})).ok();
    eq!(
        pick(&t.patch(&path, json!({"tests": [test(job, 1)]})).ok().json(), "status links tests"),
        ["closed", ["http://a/"], [test(job, 1)]]
    );
}

/// The button is `Accept`, but the scripts and the stored problems have the old word
#[test]
fn an_accepted_result_is_still_expected_in_the_api() {
    let t = new();
    let job = job(&t);
    let id = problem(&t, json!({"kind": "expected", "tests": [test(job, 1)]})).ok().json()["id"].clone();
    eq!(t.json(&format!("/problem/{id}"))["kind"], "expected");
    eq!(t.get("/problem/?kind=expected").ok().json()["problems"][0]["id"], id);
    t.post("/problem/", json!({"title": "Slow disk", "kind": "accept"})).is(400);
}

#[test]
fn two_projects() {
    let t = new();
    let (other, id) = t.add_project("Other project");
    let jobs = [job(&t), job(&t)];
    t.exec(&format!("UPDATE perftracker_jobmodel SET project_id = {id} WHERE id = {}", jobs[1]));
    let tests = json!([test(jobs[1], 1), test(jobs[0], 1)]);
    let created = problem(&t, json!({"tests": tests})).ok().json();
    eq!(created["tests"], tests);
    let path = format!("/problem/{}", created["id"]);
    // Each job shows it, but the list of the other project does not
    for api in [&t.api, &format!("/api/v1.0/{id}")] {
        eq!(each(&t.json(&format!("!{api}/problem/?jobs={}", jobs[1]))["problems"], "id"), [created["id"]]);
    }
    eq!(t.json(&format!("{other}/problem/"))["counts"]["all"], 0);
    t.get(&format!("{other}{path}")).is(404);
    // The page attaches a test to a problem of any project so
    t.get(&format!("!/api/v1.0/0{path}")).ok();
    eq!(t.patch(&format!("!/api/v1.0/0{path}"), json!({"remove_tests": [tests[0]]})).ok().json()["tests"], [tests[1]]);
    t.post("!/api/v1.0/0/problem/", json!({"title": "x"})).is(404);
}

#[test]
fn wrong_requests() {
    let t = new();
    let job = job(&t);
    let many: Vec<_> = (0..21).map(|n| format!("https://a.b/{n}")).collect();
    for wrong in [
        json!({"title": " "}),
        json!({"title": 1}),
        json!({"title": "x".repeat(513)}),
        json!({"kind": "x"}),
        json!({"status": "x"}),
        json!({"links": "x"}),
        json!({"links": ["javascript:alert(1)"]}),
        json!({"links": many}),
        json!({"tests": [{"job": 0, "tag": "x"}]}),
        json!({"tests": [1]}),
        json!({"links": ["http://a/\0"]}),
        json!({"tests": [{"job": job, "tag": "a\0"}]}),
    ] {
        problem(&t, wrong).is(400);
    }
    for body in [r#"{"title": "a\ud800"}"#, r#"{"title": "a", "links": ["http://a/\ud800"]}"#] {
        t.post("/problem/", body).is(400);
    }
    t.post("/problem/", Body::Raw(br#"{"title": "x"}"#.to_vec(), "text/plain")).is(400);
    t.get("/problem/?page=x").is(400);
    eq!(t.json("/problem/")["counts"]["all"], 0);
    let path = format!("/problem/{}", problem(&t, json!({})).ok().json()["id"]);
    t.patch(&path, "not json").is(400);
    t.all(
        400,
        "patch",
        &path,
        [json!([]), json!({"status": "x"}), json!({"title": ""}), json!({"tests": "x"}), json!({"add_tests": [{"job": 0, "tag": "x"}]})],
    );
    eq!(t.json(&path)["title"], "Slow disk");
    for (method, path) in [("put", path.as_str()), ("delete", &path), ("put", "/problem/"), ("delete", "/problem/")] {
        t.send(method, path, json!({})).is(405);
    }
    t.get("/problem/999").is(404);
    t.patch("/problem/999", json!({"title": "x"})).is(404);
}

#[test]
fn list() {
    let t = new();
    for n in 0..5 {
        problem(&t, json!({"title": format!("Problem {n}"), "status": if n % 2 == 1 { "closed" } else { "open" }, "kind": if n == 4 { "rerun" } else { "bug" },
                           "links": [format!("https://jira.example.com/browse/AUD-{n}")]})).ok();
    }
    eq!(t.json("/problem/")["counts"], {"open": 3, "closed": 2, "all": 5});
    for (query, found) in [
        ("status=closed", vec![3, 1]),
        ("kind=rerun", vec![4]),
        ("search=AUD-2", vec![2]),
        ("search=problem+3", vec![3]),
        ("per_page=2&page=2", vec![2, 1]),
        ("per_page=2&page=99", vec![0]),
        ("search=nothing", vec![]),
    ] {
        let titles: Vec<_> = found.iter().map(|n| format!("Problem {n}")).collect();
        same(each(&t.json(&format!("/problem/?{query}"))["problems"], "title"), json!(titles), query);
    }
}
