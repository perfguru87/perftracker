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
    eq!(pick(&t.json(&path), fields), ["Slow disk", "Since May", "problem", "open", "admin", links, [test(job, 1)]]);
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

/// A bug is a problem now, and an accepted result is an ignored problem
#[test]
fn the_old_kinds_are_not_known() {
    let t = new();
    for kind in ["bug", "expected", "accept"] {
        problem(&t, json!({"kind": kind})).is(400).has("problem, rerun");
    }
}

#[test]
fn a_deleted_problem_of_a_verdict_is_ignored() {
    let t = new();
    let job = job(&t);
    let make = |fields: Value| format!("/problem/{}", problem(&t, fields).ok().json()["id"]);
    let listed = |query: &str| t.json(&format!("/problem/?{query}"))["problems"].as_array().unwrap().len();
    let path = make(json!({"tests": [test(job, 1)]}));
    let id = t.json(&path)["id"].clone();
    eq!(t.delete(&path).ok().json(), {"id": id, "deleted": true, "ignored": true});
    // What a person has said about the results stays, but the list does not show it
    eq!(pick(&t.json(&path), "status tests"), ["ignored", [test(job, 1)]]);
    eq!(["status=all", "status=open", "status=closed", "status=ignored", "status=any"].map(listed), [0, 0, 0, 1, 1]);
    eq!(t.json("/problem/")["counts"]["all"], 0);
    eq!(t.patch(&path, json!({"status": "open"})).ok().json()["status"], "open");
    eq!(listed("status=open"), 1);
    // A request to run again and a problem without tests say nothing about a verdict
    let rerun = make(json!({"kind": "rerun", "tests": [test(job, 1)]}));
    for path in [&rerun, &make(json!({}))] {
        eq!(t.delete(path).ok().json()["ignored"], false);
        t.get(path).is(404);
        t.delete(path).is(404);
    }
    // And it can't be ignored
    problem(&t, json!({"kind": "rerun", "status": "ignored"})).is(400);
    let rerun = make(json!({"kind": "rerun", "tests": [test(job, 1)]}));
    t.patch(&rerun, json!({"status": "ignored"})).is(400);
    t.patch(&path, json!({"status": "ignored"})).ok();
    t.patch(&path, json!({"kind": "rerun"})).is(400);
    // Only a user deletes
    t.browser().delete(&format!("!{}{path}", t.api)).is(401);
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
    for (method, path) in [("put", path.as_str()), ("put", "/problem/"), ("delete", "/problem/")] {
        t.send(method, path, json!({})).is(405);
    }
    t.get("/problem/999").is(404);
    t.patch("/problem/999", json!({"title": "x"})).is(404);
}

#[test]
fn list() {
    let t = new();
    for n in 0..5 {
        problem(&t, json!({"title": format!("Problem {n}"), "status": if n % 2 == 1 { "closed" } else { "open" }, "kind": if n == 4 { "rerun" } else { "problem" },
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
