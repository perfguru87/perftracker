//! /note/
use crate::common::*;

fn upload(more: Value) -> Value {
    let test = |tag: &str, category: &str| json!({"tag": tag, "group": "disk", "category": category, "scores": [1]});
    merge(json!({"suite_name": "Disks", "tests": [test("read", "1 GB"), test("read", "2 GB"), test("write", "1 GB")]}), more)
}

fn add(t: &T, fields: Value) -> R {
    t.post("/note/", merge(json!({"text": "Cold cache"}), fields))
}

fn texts(t: &T, query: &str) -> Value {
    each(&t.json(&format!("/note/?{query}"))["notes"], "text")
}

#[test]
fn a_suite_a_job_and_a_test() {
    let t = T::new();
    t.login();
    let job = t.job(upload(json!({})));
    let suite = add(&t, json!({"suite": "Disks", "text": " Runs **each** night "})).ok().json();
    eq!(pick(&suite, "suite job tag text author source"), ["Disks", null, "", "Runs **each** night", "admin", "person"]);
    let own = add(&t, json!({"job": job, "text": "Slow day"})).ok().json();
    eq!(pick(&own, "suite job tag"), ["Disks", job, ""]);
    let line = json!({"job": job, "group": "disk", "tag": "read"});
    add(&t, merge(line.clone(), json!({"text": "All points", "source": "model"}))).ok();
    let point = add(&t, merge(line, json!({"text": "One point", "category": "2 GB"}))).ok().json();
    eq!(pick(&point, "job group tag category"), [job, "disk", "read", "2 GB"]);

    eq!(texts(&t, ""), ["One point", "All points", "Slow day", "Runs **each** night"]);
    eq!(texts(&t, "suite=Disks"), ["Runs **each** night"]);
    eq!(texts(&t, "suite=Disks&with_jobs=1").as_array().unwrap().len(), 4);
    eq!(texts(&t, "suite=Other&with_jobs=1"), []);
    eq!(texts(&t, &format!("jobs={job}")), ["One point", "All points", "Slow day"]);
    eq!(texts(&t, &format!("jobs={job}&tag=read&category=2%20GB")), ["One point"]);
    eq!(texts(&t, "source=model"), ["All points"]);
    eq!(texts(&t, "search=slow"), ["Slow day"]);
    let page = t.json("/note/?per_page=3&page=2");
    eq!(pick(&page, "count page pages"), [4, 2, 2]);
    eq!(each(&page["notes"], "text"), ["Runs **each** night"]);

    let path = format!("/note/{}", own["id"]);
    eq!(t.patch(&path, json!({"text": "Fast day", "job": 5, "author": "x"})).ok().json()["text"], "Fast day");
    eq!(pick(&t.json(&path), "text job author"), ["Fast day", job, "admin"]);
    t.patch(&path, json!({"text": " "})).is(400);
    t.delete(&path).ok();
    t.get(&path).is(404);
    t.delete(&path).is(404);
    eq!(t.count("notemodel"), 3);
}

#[test]
fn the_place_must_exist() {
    let t = T::new();
    let job = t.job(upload(json!({})));
    for (fields, why) in [
        (json!({}), "either 'suite' or 'job'"),
        (json!({"suite": "Disks", "job": job}), "either 'suite' or 'job'"),
        (json!({"suite": "Discs"}), "no jobs of the suite"),
        (json!({"job": job + 1}), "doesn't exist"),
        (json!({"job": "x"}), "the number of a job"),
        (json!({"job": job, "group": "disk"}), "need the 'tag'"),
        (json!({"job": job, "group": "disk", "tag": "reed"}), "no such test"),
        (json!({"job": job, "group": "disk", "tag": "read", "category": "3 GB"}), "no such test"),
        (json!({"suite": "Disks", "tag": "read"}), "needs its 'job'"),
        (json!({"job": job, "text": ""}), "'text' is empty"),
        (json!({"job": job, "text": 5}), "must be a string"),
        (json!({"job": job, "text": "x".repeat(10_001)}), "longer than 10000"),
        (json!({"job": job, "source": "robot"}), "one of: person, model, suite"),
    ] {
        add(&t, fields).is(400).has(why);
    }
    eq!(t.count("notemodel"), 0);
}

#[test]
fn to_change_a_note_needs_a_login() {
    let t = T::new();
    let job = t.job(upload(json!({})));
    let note = add(&t, json!({"job": job})).ok().json();
    eq!(note["author"], "");
    let path = format!("/note/{}", note["id"]);
    t.patch(&path, json!({"text": "x"})).is(401);
    t.delete(&path).is(401);
    eq!(t.json(&path)["text"], "Cold cache");
}

#[test]
fn projects_are_apart() {
    let t = T::new();
    let (_, other) = t.add_project("Other project");
    let job = t.job(upload(json!({})));
    let note = add(&t, json!({"job": job})).ok().json();
    let path = |project: i64, rest: &str| format!("!/api/v1.0/{project}/note/{rest}");
    eq!(t.json(&path(other, ""))["count"], 0);
    t.get(&path(other, &note["id"].to_string())).is(404);
    t.post(&path(other, ""), json!({"job": job, "text": "x"})).is(400);
    t.post(&path(other, ""), json!({"suite": "Disks", "text": "x"})).is(400);
    eq!(t.json(&path(0, ""))["count"], 1);
}

/// A suite sends its notes again with each upload. The ones of people stay
#[test]
fn notes_from_the_suite() {
    let t = T::new();
    let job = uuid();
    let send = |more: Value| t.job(merge(upload(more), json!({"uuid": job})));
    let test = |category: &str, more: Value| merge(json!({"tag": "read", "group": "disk", "category": category, "scores": [1]}), more);
    let id = send(
        json!({"notes": ["New database", "New database", " "], "tests": [test("1 GB", json!({"notes": "Cold"})), test("2 GB", json!({}))]}),
    );
    add(&t, json!({"job": id, "text": "By a person"})).ok();
    let all = |t: &T| t.json(&format!("/note/?jobs={id}"))["notes"].clone();
    let rows = |t: &T| {
        let mut ret: Vec<_> = all(t).as_array().unwrap().iter().map(|n| pick(n, "text source category").to_string()).collect();
        ret.sort();
        ret
    };
    let person = r#"["By a person","person",""]"#;
    eq!(rows(&t), [person, r#"["Cold","suite","1 GB"]"#, r#"["New database","suite",""]"#]);
    let first = all(&t).as_array().unwrap().iter().find(|n| n["text"] == "New database").unwrap()["id"].clone();
    // The same note is still the same row, the other one is replaced
    send(json!({"notes": ["New database"], "tests": [test("1 GB", json!({"notes": ["Warm"]}))]}));
    eq!(rows(&t), [person, r#"["New database","suite",""]"#, r#"["Warm","suite","1 GB"]"#]);
    assert!(all(&t).as_array().unwrap().iter().any(|n| n["id"] == first));
    // An upload that adds tests keeps what it does not tell
    send(json!({"append": true, "tests": [test("2 GB", json!({"notes": ["More"]}))]}));
    eq!(rows(&t).len(), 4);
    send(json!({}));
    eq!(rows(&t), [person]);
    t.upload(upload(json!({"notes": [5]}))).is(400).has("must be a list of texts");
    t.upload(upload(json!({"notes": (0..21).map(|n| n.to_string()).collect::<Vec<_>>()}))).is(400).has("up to 20 notes");
}
