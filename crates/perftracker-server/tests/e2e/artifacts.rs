//! /artifact/ and /artifact_content/, the logs of the servers and their errors
use std::io::Write as _;

use crate::common::*;

fn send(t: &T, uuid: &str, name: &str, data: Option<&[u8]>, fields: &[(&str, &str)]) -> R {
    let mut all = vec![("filename".to_owned(), name.to_owned())];
    all.extend(fields.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    t.post(&format!("/artifact/{uuid}"), Body::File(all, data.map(|d| ("file", name.to_owned(), d.to_vec()))))
}

fn new() -> (T, String) {
    let t = T::new();
    t.login();
    (t, uuid())
}

fn pack(data: &[u8]) -> Vec<u8> {
    let mut e = bzip2::write::BzEncoder::new(vec![], bzip2::Compression::best());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn content(t: &T, uuid: &str) -> R {
    t.get(&format!("~/artifact_content/{uuid}"))
}

#[test]
fn get_and_change() {
    let (t, id) = new();
    eq!(send(&t, &id, "a.txt", Some(b"text"), &[("description", "My file"), ("ttl_days", "5")]).ok().json()["uuid"], id);
    let path = format!("/artifact/{id}");
    eq!(
        pick(&t.json(&path), "uuid filename description mime size ttl_days deleted links"),
        [id, "a.txt", "My file", "text/plain", 4, 5, false, []]
    );
    // The clients use the API, the pages use the last one
    for path in [format!("/artifact_content/{id}"), format!("!/api/v1.0/0/artifact_content/{id}"), format!("~/artifact_content/{id}")] {
        eq!(t.get(&path).ok().text(), "text");
    }
    t.patch(&path, json!({"description": "New", "inline": true})).ok();
    send(&t, &id, "b.txt", None, &[]).ok(); // the client changes it with POST
    eq!(pick(&t.json(&path), "filename description inline size"), ["b.txt", "New", true, 4]);
    send(&t, &id, "b.txt", Some(b"new text"), &[]).ok();
    eq!(content(&t, &id).ok().text(), "new text");
    t.delete(&path).ok();
    eq!(t.json(&path)["deleted"], true);
    eq!(t.json("!/api/v1.0/0/artifact/"), []);
    content(&t, &id).is(410);
    send(&t, &id, "b.txt", Some(b"again"), &[]).ok();
    eq!(content(&t, &id).ok().text(), "again");
    eq!(pick(&t.json(&path), "size deleted"), [5, false]);
}

#[test]
fn links() {
    let (t, id) = new();
    let job = t.job(json!({}));
    let (path, uuid) = (format!("/artifact/{id}"), t.uuid_of("jobmodel", job));
    send(&t, &id, "a.txt", Some(b"text"), &[]).ok();
    let shown = || json!([each(&t.json(&format!("/job/{job}"))["artifacts"], "filename"), t.json(&path)["links"]]);
    eq!(shown(), [[], []]);
    for _ in 0..2 {
        t.patch(&path, json!({"linked_uuids": [uuid]})).ok();
        eq!(shown(), [["a.txt"], [uuid]]);
    }
    for _ in 0..2 {
        t.patch(&path, json!({"unlinked_uuids": [uuid]})).ok();
        eq!(shown(), [[], []]);
    }
    // The client sends a form with a JSON in it. The old link is restored
    let list = json!([uuid]).to_string();
    send(&t, &id, "a.txt", None, &[("linked_uuids", &list)]).ok();
    eq!(shown()[0], ["a.txt"]);
    send(&t, &id, "a.txt", None, &[("unlinked_uuids", &list)]).ok();
    eq!(shown()[0], []);
    t.all(400, "patch", &path, [json!({"linked_uuids": ["bad"]}), json!({"unlinked_uuids": ["bad"]})]);
}

#[test]
fn the_list() {
    let (t, id) = new();
    let job = t.job(json!({}));
    send(&t, &id, "free.txt", Some(b"x"), &[]).ok();
    for (name, uuid) in [("job.txt", t.uuid_of("jobmodel", job)), ("test.txt", t.uuid_of("testmodel", t.last("testmodel")))] {
        send(&t, &crate::common::uuid(), name, Some(b"x"), &[("linked_uuids", &json!([uuid]).to_string())]).ok();
    }
    let (other, _) = t.add_project("Other project");
    for (api, names) in
        [("", json!(["test.txt", "job.txt"])), (&other, json!([])), ("!/api/v1.0/0", json!(["test.txt", "job.txt", "free.txt"]))]
    {
        same(each(&t.json(&format!("{api}/artifact/")), "filename"), names, api);
    }
    eq!(each(&t.json("!/api/v1.0/0/artifact/?start=1&length=1"), "filename"), ["job.txt"]);
    for query in ["start=-1", "start=x"] {
        t.get(&format!("/artifact/?{query}")).is(400);
    }
}

#[test]
fn packed_files() {
    let (mut t, id) = new();
    let data = vec![b'0'; 3_000_000];
    let packed = pack(&data);
    send(&t, &id, "a.log", Some(&packed), &[("compression", "True")]).ok();
    assert!(content(&t, &id).ok().bytes() == data);
    send(&t, &id, "a.log", Some(b"not packed"), &[("compression", "True")]).ok();
    content(&t, &id).is(500);
    send(&t, &id, "a.log", Some(&packed), &[("compression", "False")]).ok();
    let page = content(&t, &id).ok();
    eq!(page.header("content-length"), packed.len().to_string());
    assert!(page.bytes() == packed);
    // A small file can unpack to a huge one, so the answer breaks off
    send(&t, &id, "a.log", Some(&packed), &[("compression", "True")]).ok();
    t.start(&[("artifacts_max_unpacked_size", "1000000")]);
    assert!(content(&t, &id).body.is_none());
}

#[test]
fn headers_of_the_files() {
    let (t, id) = new();
    send(&t, &id, "report.html", Some(b"<script></script>"), &[("inline", "true")]).ok();
    let page = content(&t, &id).ok();
    eq!(
        [page.header("content-type"), page.header("content-disposition"), page.header("x-content-type-options")],
        ["text/html", "inline", "nosniff"]
    );
    let policy = page.header("content-security-policy");
    assert!(policy.starts_with("sandbox") && !policy.contains("allow-same-origin"), "{policy}");
    for name in ["my report.xlsx", "report.docx"] {
        let id = uuid();
        send(&t, &id, name, Some(b"x"), &[]).ok(); // long types
        eq!(content(&t, &id).ok().header("content-disposition"), format!("attachment; filename=\"{name}\""));
    }
}

#[test]
fn wrong_requests() {
    let (mut t, id) = new();
    let path = format!("/artifact/{id}");
    for method in ["get", "patch", "delete"] {
        t.send(method, &path, json!({})).is(404);
    }
    t.get(&format!("/artifact_content/{id}")).is(404);
    content(&t, &id).is(404);
    for path in ["/artifact/abc", "/artifact_content/abc"] {
        t.get(path).is(400);
    }
    send(&t, &id, "a.txt", None, &[]).is(400); // no file
    send(&t, &id, "a.txt", Some(b"x"), &[("description", &"x".repeat(257))]).is(400);
    send(&t, &id, "a.txt", Some(b"x"), &[("linked_uuids", r#"["bad"]"#)]).is(400);
    send(&t, &id, "a.log", Some(b"x"), &[("kind", "other")]).is(400);
    eq!(t.count("artifactmetamodel"), 0);
    send(&t, &id, "a.txt", Some(b"text"), &[]).ok(); // the same uuid after an error
    t.put(&path, json!({})).is(405);
    t.delete("/artifact/").is(405);
    t.patch(&path, "x").is(400);
    // The client understands this status, and goes on without the files
    t.start(&[("ARTIFACTS_DIR", "")]);
    for path in ["/artifact/", &path, &format!("/artifact_content/{id}")] {
        t.get(path).is(501);
    }
}

#[test]
fn logs_of_a_test() {
    let (mut t, _) = new();
    let job = t.job(json!({}));
    let test = t.last("testmodel");
    let linked = json!([t.uuid_of("testmodel", test)]).to_string();
    for (name, kind) in [("k6.log", "client_log"), ("server.log", "server_log"), ("report.txt", "")] {
        send(&t, &uuid(), name, Some(b"ERROR"), &[("kind", kind), ("linked_uuids", &linked)]).ok();
    }
    let logs = t.json(&format!("/job/{job}/group/0/test/{test}"))["logs"].clone();
    eq!([each(&logs, "kind"), each(&logs, "filename")], [["server_log", "client_log"], ["server.log", "k6.log"]]);
    eq!(
        t.sql("SELECT filename, ttl_days FROM perftracker_artifactmetamodel ORDER BY filename"),
        [["k6.log", 90], ["report.txt", 180], ["server.log", 90]]
    );
    // Only the logs of the jobs are counted
    let counted = "SELECT count(*) FROM perftracker_artifactlogerrorsmodel e JOIN perftracker_artifactmetamodel a ON a.id = e.artifact_id WHERE a.kind <> ''";
    eq!(t.one(counted), 0);
    let ttl = |t: &T, fields: &[(&str, &str)]| {
        let id = uuid();
        send(t, &id, "k6.log", Some(b"x"), fields).ok();
        t.json(&format!("/artifact/{id}"))["ttl_days"].clone()
    };
    eq!(ttl(&t, &[("kind", "client_log"), ("ttl_days", "7")]), 7);
    t.start(&[("artifacts_log_ttl_days", "30")]);
    eq!(ttl(&t, &[("kind", "client_log")]), 30);
}

#[test]
fn expired_logs_are_deleted() {
    let (mut t, _) = new();
    let old = uuid();
    for (id, name, kind) in [(&old, "old.log", "server_log"), (&uuid(), "new.log", "client_log"), (&uuid(), "old.txt", "")] {
        send(&t, id, name, Some(b"x"), &[("kind", kind)]).ok();
    }
    let expire = |t: &T, name: &str| {
        t.exec(&format!("UPDATE perftracker_artifactmetamodel SET expires_dt = {} WHERE filename LIKE '{name}%'", quote(&time(-24 * 3600))))
    };
    let deleted = |t: &T| t.sql("SELECT filename FROM perftracker_artifactmetamodel WHERE deleted ORDER BY filename");
    expire(&t, "old");
    t.start(&[]); // it has not cleaned anything yet
    send(&t, &uuid(), "next.log", Some(b"x"), &[("kind", "server_log")]).ok(); // a new log starts the cleanup
    eq!(deleted(&t), [["old.log"]]);
    expire(&t, "new");
    send(&t, &uuid(), "next.log", Some(b"x"), &[("kind", "server_log")]).ok(); // but not more often than once an hour
    eq!(deleted(&t), [["old.log"]]);
    content(&t, &old).is(410);
    eq!(t.run(&["pt_artifacts_gc"]), "deleted 1 expired artifacts\n");
    eq!(deleted(&t), [["new.log"], ["old.log"]]);
    t.run(&["pt_artifacts_gc", "--all"]);
    eq!(deleted(&t), [["new.log"], ["old.log"], ["old.txt"]]);
}

const LOG: &str = "2024-04-30T09:59:59.9Z ERROR before the job
2024-04-30T10:00:10Z ERROR first test
\x1b[31m2024-04-30 12:00:11,500+02:00 [error]\x1b[0m first test, another time zone
2024-04-30 10:00:12 FATAL no time zone, it is UTC
2024-04-30T10:00:13Z WARN not an error, though it has the word ERROR
2024-04-30T10:30:00Z ERROR between the tests
2024-13-45T10:30:00Z ERROR wrong time
ERROR no time";
const SECOND: &[u8] = b"2024-04-30T10:05:01Z ERROR second test";

/// A job with two tests, and its log
struct Logs {
    t: T,
    job: i64,
    linked: String,
}

impl Logs {
    fn new() -> Logs {
        let (t, _) = new();
        let test = |tag: &str, minute: i32| {
            json!({"tag": tag, "group": "disk", "scores": [1], "begin": format!("2024-04-30T10:0{minute}:00+00:00"),
                                                   "end": format!("2024-04-30T10:0{minute}:59+00:00")})
        };
        let job = t.job(json!({"tests": [test("first", 0), test("second", 5)]}));
        let linked = json!([t.uuid_of("jobmodel", job)]).to_string();
        Logs { t, job, linked }
    }
    fn attach(&self, uuid: &str, name: &str, data: &[u8], compression: &str) {
        send(&self.t, uuid, name, Some(data), &[("linked_uuids", &self.linked), ("compression", compression)]).ok();
    }
    /// The errors of the job in the list, in the status, and of its two tests
    fn counts(&self) -> Value {
        let (t, job) = (&self.t, self.job);
        let row = t.rows("/job/?with_logs=1&start=0&length=10")[0]["log_errors"].clone();
        eq!(t.json(&format!("/job/{job}"))["log_errors"], row);
        let status = t.json(&format!("/job/status/?ids={job}"))["jobs"][0]["log_errors"].clone();
        let results = t.json(&format!("/results/?jobs={job}"));
        eq!(results["jobs"][0]["log_errors"], row); // the table of the jobs of a comparison
        let groups = &results["groups"];
        let tests = [0, 1].map(|n| groups[n]["flavours"][0]["cells"][0][0][5].clone());
        json!([row, status, tests[0], tests[1]])
    }
}

/// The chart of the API on the page of a job marks the moments with errors in the server log
#[test]
fn usage_has_the_errors_by_time() {
    let logs = Logs::new();
    let usage = || logs.t.json(&format!("/job/{}/usage/", logs.job));
    eq!(usage()["api"], {});
    logs.attach(&uuid(), "server.log", LOG.as_bytes(), "False");
    let found = usage();
    let (begin, step) = (found["begin"].as_i64().unwrap(), found["step"].as_i64().unwrap());
    let log: Vec<i64> = found["api"]["log"].as_array().unwrap().iter().map(|n| n.as_i64().unwrap()).collect();
    eq!(log.len() as i64, (found["end"].as_i64().unwrap() - begin) / step + 1);
    // 2024-04-30T10:00:10Z, the first error of the job
    assert!(log[((1_714_471_210 - begin) / step) as usize] >= 1, "{log:?}");
    eq!(log.iter().sum::<i64>(), logs.counts()[0]);
}

#[test]
fn errors_in_a_log() {
    let mut logs = Logs::new();
    eq!(logs.counts(), [null, null, null, null]);
    assert!(logs.t.rows("/job/?start=0&length=10")[0].get("log_errors").is_none());
    let id = uuid();
    logs.attach(&id, "server.log", LOG.as_bytes(), "False");
    eq!(logs.t.count("artifactlogerrorsmodel"), 1); // before anybody opens a page
    eq!(logs.counts(), [4, 4, 3, 0]);
    logs.attach(&id, "server.log", &pack(LOG.as_bytes()), "True");
    eq!(logs.counts(), [4, 4, 3, 0]);
    logs.attach(&uuid(), "other.log", SECOND, "False");
    eq!(logs.counts(), [5, 5, 3, 1]);
    logs.attach(&id, "server.log", SECOND, "False"); // instead of the first one
    eq!(logs.counts(), [2, 2, 0, 2]);
    logs.attach(&uuid(), "image.png", b"ERROR", "False");
    eq!(logs.t.count("artifactlogerrorsmodel"), 2);
    logs.t.start(&[("ARTIFACTS_DIR", "")]);
    eq!(logs.counts(), [null, null, null, null]);
}

#[test]
fn a_log_that_can_not_be_read() {
    let logs = Logs::new();
    logs.attach(&uuid(), "server.log", b"not bz2", "True");
    eq!(logs.counts(), [null, null, null, null]);
}

/// The view 'Test log' of the page of a job. tests/ui/page.js has the same fields
#[test]
fn errors_in_the_log_of_the_tests() {
    let logs = Logs::new();
    let t = &logs.t;
    let log = |job: i64| t.json(&format!("/job/{job}/log/"))["tests"].clone();
    eq!(each(&log(logs.job), "log_errors"), [null, null]);
    logs.attach(&uuid(), "server.log", LOG.as_bytes(), "False");
    eq!([each(&log(logs.job), "tag"), each(&log(logs.job), "log_errors")], [["second", "first"], [0, 3]]);
    let job = t.job(json!({"tests": [{"tag": "broken", "group": "disk", "category": "1 thread", "metrics": "MB/s", "scores": [0], "errors": 2, "status": "FAILED",
                                      "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T10:00:30+00:00"}]}));
    eq!(log(job), [{"id": t.last("testmodel"), "tag": "broken", "group": "disk", "category": "1 thread", "metrics": "MB/s", "score": null, "status": "FAILED",
                    "errors": 2, "log_errors": null, "begin": "2024-04-30T10:00:00Z", "end": "2024-04-30T10:00:30Z"}]);
}
