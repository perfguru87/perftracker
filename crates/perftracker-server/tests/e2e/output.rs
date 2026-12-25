//! /job/.../output/: what a suite prints
use crate::common::*;

fn new(env: &[(&str, &str)]) -> (T, String, String) {
    let (t, uuid) = (T::with(env), uuid());
    let id =
        t.post(&format!("/job/{uuid}/heartbeat"), json!({"session": crate::common::uuid(), "title": "My job"})).ok().json()["id"].clone();
    (t, format!("/job/{uuid}/output"), format!("/job/{id}/output/"))
}

fn append(t: &T, path: &str, first: i64, chunks: &[(&str, &str)]) -> R {
    let chunks: Value =
        chunks.iter().map(|(stream, text)| json!({"stream": stream, "time": "2024-04-30T10:00:01+00:00", "text": text})).collect();
    t.post(path, json!({"first": first, "chunks": chunks}))
}

fn texts(t: &T, path: &str) -> Value {
    t.json(path)["chunks"].as_array().unwrap().iter().map(|c| c[3].clone()).collect()
}

#[test]
fn append_and_read() {
    let (t, write, read) = new(&[]);
    eq!(t.json(&read), {"chunks": [], "next": -1, "more": false, "skipped": false, "size": 0, "full": false});
    eq!(append(&t, &write, 0, &[("stdout", "one\n"), ("stderr", "bad\0\n")]).ok().json(), {"next": 2, "full": false});
    // The answer of the previous request was lost, and the client has one more chunk now
    eq!(append(&t, &write, 0, &[("stdout", "one\n"), ("stderr", "bad\0\n"), ("stdout", "two\n")]).ok().json(), {"next": 3, "full": false});
    let chunks: Vec<_> = t.json(&read)["chunks"].as_array().unwrap().iter().map(|c| json!([c[0], c[1], c[3]])).collect();
    eq!(chunks, [[0, "stdout", "one\n"], [1, "stderr", "bad\n"], [2, "stdout", "two\n"]]);
    eq!(pick(&t.json(&format!("{read}?after=0")), "next more size"), [2, false, 12]);
    eq!(texts(&t, &format!("{read}?after=0")), ["bad\n", "two\n"]);
    eq!(pick(&t.json(&format!("{read}?after=2")), "chunks next"), [[], 2]);
    eq!(t.get(&format!("{read}?download=1")).ok().text(), "one\nbad\ntwo\n");
    eq!(t.get(&format!("{read}?download=1&stream=stderr")).ok().text(), "bad\n");
}

#[test]
fn tail() {
    let (t, write, read) = new(&[]);
    let lines: Vec<_> = (0..10).map(|n| format!("{n}\n")).collect();
    append(&t, &write, 0, &lines.iter().map(|l| ("stdout", l.as_str())).collect::<Vec<_>>()).ok();
    eq!(texts(&t, &format!("{read}?tail=3")), ["7\n", "8\n", "9\n"]);
    eq!(pick(&t.json(&format!("{read}?tail=3")), "skipped next"), [true, 9]);
    eq!(t.json(&format!("{read}?tail=50"))["skipped"], false);
}

#[test]
fn limit() {
    let (t, write, read) = new(&[("job_output_max_chars", "6")]);
    eq!(append(&t, &write, 0, &[("stdout", "one\n"), ("stdout", "two\n"), ("stdout", "three\n")]).ok().json(), {"next": 3, "full": true});
    eq!(append(&t, &write, 3, &[("stdout", "four\n")]).ok().json(), {"next": 4, "full": true});
    eq!(texts(&t, &read), ["one\n", "two\n"]);
    eq!(t.json(&read)["full"], true);
}

#[test]
fn wrong_requests_and_a_deleted_job() {
    let (t, write, read) = new(&[]);
    append(&t, &format!("/job/{}/output", uuid()), 0, &[("stdout", "x")]).is(404);
    append(&t, &write, 0, &[("other", "x")]).is(400);
    append(&t, &write, -1, &[("stdout", "x")]).is(400);
    t.get(&write).is(405);
    t.get("/job/999999/output/").is(404);
    t.get(&format!("{read}?stream=other")).is(400);
    append(&t, &write, 0, &[("stdout", "x")]).ok();
    t.login();
    t.form(&format!("!/admin/perftracker/jobmodel/{}/delete/", t.last("jobmodel")), &[("post", "yes")]).is(302);
    eq!(t.count("joboutputmodel"), 0);
}
