//! /regression/, and the link between a job and its regression
use crate::common::*;

fn new() -> (T, [i64; 3], i64) {
    let t = T::new();
    t.login();
    let jobs = [1, 2, 3].map(|day| t.job(json!({"regression_tag": "v2", "end": format!("2024-05-0{day}T10:00:00+00:00")})));
    let id = t.last("regressionmodel");
    (t, jobs, id)
}

fn link(t: &T, job: i64, link: bool) -> R {
    t.patch(&format!("/job/{job}"), json!({"job_id": job, "link": link}))
}

/// The number of the jobs, the first one, and the last one
fn summary(t: &T) -> Value {
    let rows = t.rows("/regression/");
    let row = only(&rows);
    json!([row["jobs"], row["first_job"]["id"], row["last_job"]["id"]])
}

#[test]
fn list_and_get() {
    let (t, jobs, id) = new();
    eq!(pick(&t.rows("/regression/")[0], "id tag title project"), [id, "v2", "Test project regression", {"id": t.project, "name": "Test project"}]);
    eq!(summary(&t), [3, jobs[0], jobs[2]]);
    t.add("regressionmodel", json!({"title": "Nightly", "tag": "n", "project_id": t.project}));
    eq!(each(&t.rows("/regression/?search[value]=night"), "title"), ["Nightly"]);
    t.exec("UPDATE perftracker_regressionmodel SET deleted = true WHERE tag = 'n'");
    eq!(each(&t.rows("/regression/"), "tag"), ["v2"]);
    let data = t.json(&format!("/regression/{id}"));
    eq!(pick(&data, "tag jobs"), ["v2", 3]);
    eq!(each(&data["jobs_list"], "id"), [jobs[2], jobs[1], jobs[0]]);
    eq!(t.json("/regression/999999"), []);
    t.get(&format!("~/regression/{id}")).ok();
}

#[test]
fn unlink_and_link() {
    let (t, jobs, id) = new();
    link(&t, jobs[2], false).ok();
    eq!(summary(&t), [2, jobs[0], jobs[1]]);
    // The page of the regression still shows the job, so that the user can link it again
    eq!(each(&t.json(&format!("/regression/{id}"))["jobs_list"], "is_linked"), [false, true, true]);
    link(&t, jobs[2], true).ok();
    eq!(summary(&t), [3, jobs[0], jobs[2]]);
    link(&t, jobs[2], true).is(400).has("already been in this status");
    let path = format!("/job/{}", jobs[0]);
    t.patch(&path, "not json").is(400);
    t.all(400, "patch", &path, [json!({"job_id": jobs[0]}), json!({"link": false}), json!({"job_id": 1_000_000, "link": false})]);
    eq!(summary(&t)[0], 3);
}

#[test]
fn deleted_jobs() {
    let (t, jobs, _) = new();
    t.delete(&format!("/job/{}", jobs[0])).ok(); // only marked
    eq!(summary(&t), [2, jobs[1], jobs[2]]);
    let delete = |id: i64| t.form(&format!("!/admin/perftracker/jobmodel/{id}/delete/"), &[("post", "yes")]).is(302);
    delete(jobs[2]);
    eq!(summary(&t), [1, jobs[1], jobs[1]]);
    delete(jobs[1]);
    eq!(summary(&t), [0, null, null]);
}

#[test]
fn an_edit_keeps_the_regression_and_the_author() {
    let t = T::new();
    t.login();
    let id = t.job(json!({"regression_tag": "r", "author": "me"}));
    let path = format!("/job/{id}");
    let edit = |title: &str| {
        t.put(&path, merge(t.json(&path), json!({"is_edited": true, "append": true, "project_name": "Test project", "title": title}))).ok();
        t.sql("SELECT j.title, j.author, j.tests_total, r.tag FROM perftracker_jobmodel j LEFT JOIN perftracker_regressionmodel r ON r.id = j.regression_linked_id")
    };
    eq!(edit("New"), [["New", "me", 1, "r"]]);
    link(&t, id, false).ok();
    eq!(edit("Newer"), [["Newer", "me", 1, null]]);
    let uuid = t.uuid_of("jobmodel", id);
    t.upload(json!({"uuid": uuid, "regression_tag": "new"})).ok();
    eq!(t.sql("SELECT tag, jobs FROM perftracker_regressionmodel ORDER BY id"), [["r", 0], ["new", 1]]);
}

#[test]
fn a_degraded_regression_is_on_the_home_page() {
    let t = T::new();
    let run = |n: i64, score: i32| {
        let end = |hours: i64| time(-3600 * hours).replace(' ', "T");
        t.job(json!({"begin": end(n + 1), "end": end(n), "regression_tag": "v2", "tests": [{"tag": "latency", "group": "disk", "scores": [score]}]}))
    };
    let attention = || {
        let d = t.json("/home/summary/");
        json!([d["regressions"], d["degraded"], d["attention"][0]["critical"], d["attention"][0]["kind"]])
    };
    for (n, score) in [(9, 100), (8, 100), (7, 80)] {
        run(n, score);
    }
    eq!(attention(), [1, 1, false, "Regression"]);
    run(1, 10);
    eq!(attention(), [1, 1, true, "Regression"]);
}
