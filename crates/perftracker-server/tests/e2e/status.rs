//! What a running client sends: heartbeats, live results, the plan. And what the pages show from it
use crate::common::*;

pub struct Runner {
    pub t: T,
    pub uuid: String,
    pub session: String,
}

impl Runner {
    pub fn new() -> Runner {
        Runner { t: T::new(), uuid: uuid(), session: uuid() }
    }
    pub fn beat(&self, fields: Value) -> R {
        let data = json!({"session": self.session, "title": "My job", "suite_ver": "1", "begin": "2024-04-30T10:00:00+00:00"});
        self.t.post(&format!("/job/{}/heartbeat", self.uuid), merge(data, fields))
    }
    /// The status of the only job, the same in the list and in the polling
    pub fn status(&self) -> Value {
        let rows = self.t.rows("/job/");
        let job = only(&rows);
        let polled = self.t.json(&format!("/job/status/?ids={}", job["id"]))["jobs"].clone();
        // A second can pass between the two requests
        let (first, second) = (&job["status"], &only(&polled)["status"]);
        let age = |status: &Value| status["heartbeat_age"].as_i64();
        assert_eq!(age(second).is_some(), age(first).is_some());
        assert!(age(second).zip(age(first)).is_none_or(|(b, a)| (0..=1).contains(&(b - a))), "{first} {second}");
        eq!(merge(second.clone(), json!({"heartbeat_age": first["heartbeat_age"]})), first);
        job["status"].clone()
    }
    pub fn silence(&self, seconds: i64) {
        self.t.exec(&format!("UPDATE perftracker_jobmodel SET heartbeat = {}", quote(&time(-seconds))));
    }
    pub fn upload(&self, fields: Value) -> R {
        self.t.upload(merge(json!({"uuid": self.uuid}), fields))
    }
    pub fn patch(&self, tests: Value) -> R {
        self.t.patch(&format!("/job/{}", self.uuid), json!({"tests": tests}))
    }
    pub fn id(&self) -> i64 {
        self.t.last("jobmodel")
    }
}

fn a_test(category: &str, fields: Value) -> Value {
    merge(json!({"uuid": uuid::Uuid::new_v4(), "tag": "latency", "group": "disk", "category": category, "scores": [1]}), fields)
}

fn tests(tag: &str, categories: &[&str]) -> Value {
    categories.iter().enumerate().map(|(n, c)| json!({"tag": tag, "group": "disk", "scores": [n + 1], "category": c})).collect()
}

#[test]
fn a_heartbeat_creates_the_job() {
    let r = Runner::new();
    let answer = r.beat(json!({"progress_done": 1, "progress_total": 4, "eta": 30, "cmdline": "x".repeat(5000)})).ok().json();
    eq!(answer, {"id": r.id()});
    eq!(r.status(), {"name": "RUNNING", "message": "", "heartbeat_age": 0, "percent": 25, "done": 1, "total": 4, "eta": 30, "current_test": null, "can_stop": false, "stop_by": null,
                     "can_pause": false, "pause_by": null});
    let job = r.t.json(&format!("/job/{}", r.id()));
    eq!(pick(&job, "title uuid tests_total"), ["My job", r.uuid, 0]);
    r.t.get(&format!("~/job/{}", r.id())).ok();
}

#[test]
fn numbers_of_the_new_tests() {
    let r = Runner::new();
    r.beat(json!({})).ok();
    let known = a_test("known", json!({"seq_num": 5}));
    r.patch(json!([known, a_test("a", json!({})), a_test("own", json!({"seq_num": 20})), a_test("b", json!({}))])).ok();
    let mut moved = known;
    moved["seq_num"] = json!(30);
    r.patch(json!([a_test("c", json!({})), moved, a_test("d", json!({}))])).ok();
    eq!(
        r.t.sql("SELECT category, seq_num FROM perftracker_testmodel ORDER BY seq_num"),
        [["a", 6], ["own", 20], ["b", 21], ["c", 22], ["known", 30], ["d", 31]]
    );
}

#[test]
fn the_current_test() {
    let r = Runner::new();
    let current = json!({"tag": "Read", "group": "Disk", "category": "1 thread", "cmdline": "fio\0 -x", "description": null,
                         "begin": "2024-04-30T10:00:05+00:00", "unknown": 1});
    r.beat(json!({"current_test": current})).ok();
    eq!(r.status()["current_test"], {"tag": "Read", "group": "Disk", "category": "1 thread", "cmdline": "fio -x", "description": "",
                                     "begin": "2024-04-30T10:00:05+00:00"});
    for wrong in [json!("Read"), json!({}), json!({"tag": "Read", "begin": "2024-04-30T10:00:05"})] {
        r.beat(json!({"current_test": wrong})).is(400);
    }
    r.beat(json!({})).ok(); // between the tests
    eq!(r.status()["current_test"], null);
    r.beat(json!({"current_test": current})).ok();
    r.beat(json!({"current_test": current, "status": "COMPLETED"})).ok();
    eq!(r.status()["current_test"], null);
}

#[test]
fn a_silent_job_is_stale() {
    let r = Runner::new();
    r.beat(json!({"eta": 30})).ok();
    r.silence(13);
    eq!(r.status()["name"], "RUNNING");
    r.silence(15);
    eq!(pick(&r.status(), "name eta"), ["STALE", null]);
    r.beat(json!({})).ok();
    eq!(r.status()["name"], "RUNNING");
}

/// The menu shows how many jobs run now: a job that does not report any more does not count
#[test]
fn the_number_of_running_jobs() {
    let r = Runner::new();
    let running = |r: &Runner| r.t.json("/job/status/")["running"].clone();
    eq!(running(&r), 0);
    r.beat(json!({})).ok();
    eq!(running(&r), 1);
    r.silence(15);
    eq!(running(&r), 0);
    r.beat(json!({})).ok();
    eq!(running(&r), 1);
    r.beat(json!({"status": "COMPLETED"})).ok();
    eq!(running(&r), 0);
}

#[test]
fn the_end() {
    let mut r = Runner::new();
    for status in ["COMPLETED", "ABORTED", "CANCELLED"] {
        r.session = uuid();
        r.beat(json!({})).ok();
        eq!(r.status()["name"], "RUNNING");
        r.beat(json!({"status": status, "status_msg": "why"})).ok();
        r.silence(1000);
        r.beat(json!({})).ok(); // late
        eq!(pick(&r.status(), "name message"), [status, "why"]);
    }
}

/// The answer to the next heartbeat tells the client to stop
#[test]
fn stop_a_job() {
    let mut r = Runner::new();
    let stop = |r: &Runner| r.t.post(&format!("/job/{}/stop", r.id()), json!({}));
    let asked = |a: R| a.ok().json()["stop"].clone();
    eq!(asked(r.beat(json!({"can_stop": true}))), null);
    eq!(pick(&r.status(), "can_stop stop_by"), [true, null]);
    // Everybody can stop a job, also without a login
    let guest = Runner::new();
    guest.beat(json!({"can_stop": true})).ok();
    stop(&guest).ok();
    eq!(guest.status()["stop_by"], "somebody");
    eq!(asked(guest.beat(json!({"can_stop": true}))), {"by": "somebody"});
    r.t.login();
    r.t.get(&format!("/job/{}/stop", r.id())).is(405);
    r.t.post("/job/999999/stop", json!({})).is(404);
    stop(&r).ok();
    let by = r.status()["stop_by"].clone();
    assert!(by.as_str().is_some_and(|b| !b.is_empty()), "{by}");
    eq!(r.status()["name"], "RUNNING"); // it runs until the client ends it
    // A job that waits for a lock too, and every heartbeat says it until the end
    eq!(asked(r.beat(json!({"can_stop": true, "status": "WAITING"}))), {"by": by});
    eq!(asked(r.beat(json!({"can_stop": true}))), {"by": by});
    eq!(asked(r.beat(json!({"status": "CANCELLED"}))), null);
    eq!(pick(&r.status(), "name can_stop stop_by"), ["CANCELLED", false, null]);
    stop(&r).is(409).has("already ended");
    // The next run of the same job is not stopped
    r.session = uuid();
    eq!(asked(r.beat(json!({"can_stop": true}))), null);
    eq!(pick(&r.status(), "name stop_by"), ["RUNNING", null]);
}

/// The request is in the database: a restart of the server, an upload and another request do not lose it
#[test]
fn a_stop_is_not_lost() {
    let mut r = Runner::new();
    r.beat(json!({"can_stop": true})).ok();
    r.t.login();
    let stop = format!("/job/{}/stop", r.id());
    r.t.post(&stop, json!({})).ok();
    r.t.post(&stop, json!({})).ok();
    r.upload(json!({"append": true})).ok();
    r.patch(json!([a_test("a", json!({}))])).ok();
    r.t.start(&[]);
    assert!(r.beat(json!({"can_stop": true})).ok().json()["stop"].is_object());
    // The suite has ended on its own before it got the request: this status stays, with the results
    r.beat(json!({"status": "COMPLETED"})).ok();
    eq!(pick(&r.status(), "name stop_by"), ["COMPLETED", null]);
    eq!(r.t.json(&format!("/job/{}", r.id()))["tests_total"], 2);
}

/// Only this job stops, and the next one gets its lock when the suite has ended
#[test]
fn stop_the_job_that_has_a_lock() {
    let r = Runner::new();
    let (first, second) = (uuid(), uuid());
    let (one, two) = (uuid(), uuid());
    let beat = |job: &str, session: &str, status: &str| {
        let data = json!({"session": session, "title": job, "can_stop": true, "status": status});
        r.t.post(&format!("/job/{job}/heartbeat"), data).ok().json()
    };
    let lock = |job: &str| r.t.post(&format!("/job/{job}/lock"), json!({"scope": "host", "key": "h1"})).ok().json()["acquired"].clone();
    let id = beat(&first, &one, "RUNNING")["id"].clone();
    beat(&second, &two, "WAITING");
    eq!([lock(&first), lock(&second)], [true, false]);
    r.t.login();
    r.t.post(&format!("/job/{id}/stop"), json!({})).ok();
    assert!(beat(&first, &one, "RUNNING")["stop"].is_object());
    eq!(beat(&second, &two, "WAITING")["stop"], null);
    eq!(lock(&second), false); // the suite still cleans up
    beat(&first, &one, "CANCELLED");
    eq!(lock(&second), true);
}

/// Delete hides a job, it does not stop its suite
#[test]
fn delete_a_running_job() {
    let r = Runner::new();
    r.beat(json!({"can_stop": true})).ok();
    r.t.login();
    let job = format!("/job/{}", r.id());
    r.t.patch(&job, json!({"deleted": true})).ok();
    eq!(r.t.rows("/job/"), []);
    eq!(r.beat(json!({"can_stop": true})).ok().json()["stop"], null);
    r.t.post(&format!("{job}/stop"), json!({})).is(404);
    r.t.patch(&job, json!({"deleted": false})).ok();
    r.t.post(&format!("{job}/stop"), json!({})).ok();
    assert!(r.beat(json!({"can_stop": true})).ok().json()["stop"].is_object());
}

/// The answers to the heartbeats have `pause` until the job is resumed
#[test]
fn pause_and_resume_a_job() {
    let mut r = Runner::new();
    let ask = |r: &Runner, what: &str| r.t.post(&format!("/job/{}/{what}", r.id()), json!({}));
    let beat = |r: &Runner, status: &str| {
        r.beat(json!({"can_pause": true, "can_stop": true, "status": status, "eta": 9})).ok().json()["pause"].clone()
    };
    eq!(beat(&r, "RUNNING"), null);
    r.t.post(&format!("/job/{}/lock", r.uuid), json!({"scope": "host", "key": "h1"})).ok();
    ask(&r, "pause").is(401);
    r.t.login();
    r.t.get(&format!("/job/{}/pause", r.id())).is(405);
    r.t.post("/job/999999/resume", json!({})).is(404);
    ask(&r, "resume").ok(); // nothing to do
    ask(&r, "pause").ok();
    let by = r.status()["pause_by"].clone();
    assert!(by.is_string(), "{by}");
    eq!(r.status()["name"], "RUNNING"); // until the test ends
    eq!(beat(&r, "RUNNING"), {"by": by});
    // Paused: the job is counted as running, has its lock, and no estimate of the end
    eq!(beat(&r, "PAUSED"), {"by": by});
    eq!(pick(&r.status(), "name eta can_pause can_stop pause_by"), ["PAUSED", null, true, true, by]);
    eq!(pick(&r.t.json("/job/status/"), "running waiting"), [1, 0]);
    eq!(r.t.count("runlockmodel"), 1);
    eq!(r.t.json("!/api/v1.0/0/home/summary/")["running"], 1);
    // The server forgets nothing in a restart. A silent job can be resumed, and cannot be paused
    r.t.start(&[]);
    r.silence(20);
    eq!(pick(&r.status(), "name pause_by"), ["STALE", by]);
    ask(&r, "pause").is(409).has("does not report");
    eq!(beat(&r, "PAUSED"), {"by": by});
    ask(&r, "resume").ok();
    eq!(pick(&r.status(), "name pause_by"), ["PAUSED", null]); // until the next heartbeat
    eq!(beat(&r, "PAUSED"), null);
    eq!(beat(&r, "RUNNING"), null);
    // The next run of a paused job is not paused
    ask(&r, "pause").ok();
    beat(&r, "COMPLETED");
    ask(&r, "resume").is(409).has("already ended");
    r.session = uuid();
    eq!(beat(&r, "RUNNING"), null);
    eq!(r.status()["pause_by"], null);
}

#[test]
fn stop_a_paused_job() {
    let r = Runner::new();
    let beat = || r.beat(json!({"can_pause": true, "can_stop": true, "status": "PAUSED"})).ok().json();
    beat();
    r.t.login();
    for what in ["pause", "stop"] {
        r.t.post(&format!("/job/{}/{what}", r.id()), json!({})).ok();
    }
    let answer = beat();
    assert!(answer["stop"].is_object() && answer["pause"].is_null(), "{answer}");
    r.t.post(&format!("/job/{}/pause", r.id()), json!({})).is(409).has("stopping");
}

#[test]
fn pause_a_job_of_an_old_client() {
    let r = Runner::new();
    r.beat(json!({"can_stop": true})).ok();
    r.t.login();
    r.t.post(&format!("/job/{}/pause", r.id()), json!({})).is(409).has("0.16.0");
    eq!(r.beat(json!({})).ok().json()["pause"], null);
}

#[test]
fn stop_a_job_of_an_old_client() {
    let r = Runner::new();
    r.beat(json!({})).ok();
    r.t.login();
    eq!(r.status()["can_stop"], false);
    r.t.post(&format!("/job/{}/stop", r.id()), json!({})).is(409).has("0.15.0");
    eq!(r.beat(json!({})).ok().json()["stop"], null);
}

#[test]
fn stop_a_silent_job() {
    let r = Runner::new();
    r.beat(json!({"can_stop": true})).ok();
    r.t.post(&format!("/job/{}/lock", r.uuid), json!({"scope": "host", "key": "h1"})).ok();
    r.t.login();
    r.silence(20);
    eq!(pick(&r.status(), "name can_stop"), ["STALE", true]);
    r.t.post(&format!("/job/{}/stop", r.id()), json!({})).ok();
    eq!(r.status()["name"], "CANCELLED");
    assert!(r.status()["message"].as_str().unwrap().starts_with("Stopped by "));
    eq!(r.t.count("runlockmodel"), 0);
    // The client was only cut off: it comes back, and stops
    assert!(r.beat(json!({"can_stop": true})).ok().json()["stop"].is_object());
    eq!(r.status()["name"], "CANCELLED");
}

#[test]
fn uploads_keep_the_status() {
    let r = Runner::new();
    r.beat(json!({"progress_done": 1, "progress_total": 2})).ok();
    r.upload(json!({"append": true})).ok().has("appended");
    r.upload(json!({})).ok().has("updated");
    let job = || pick(&r.t.json(&format!("/job/{}", r.id())), "tests_total duration end");
    let before = job();
    eq!([&before[0], &before[1]], [1, 3600]);
    r.beat(json!({"status": "COMPLETED"})).ok();
    eq!(r.status()["name"], "COMPLETED");
    eq!(job(), before);
}

#[test]
fn a_client_without_heartbeats() {
    let r = Runner::new();
    r.upload(json!({})).ok();
    eq!(pick(&r.status(), "name heartbeat_age"), ["COMPLETED", null]);
}

#[test]
fn sort_by_status() {
    let mut r = Runner::new();
    r.t.upload(json!({})).ok();
    r.beat(json!({})).ok();
    r.uuid = uuid();
    r.beat(json!({"status": "ABORTED"})).ok();
    let rows = r.t.rows("/job/?order[0][column]=2&order[0][dir]=desc");
    eq!(each(&each(&rows, "status"), "name"), ["RUNNING", "COMPLETED", "ABORTED"]);
}

/// The size of the data in the tested product: the latest one that the suite has sent stays
#[test]
fn volume_of_the_data() {
    let r = Runner::new();
    let volume = || r.t.json(&format!("/job/{}", r.id()))["volume"].clone();
    r.beat(json!({})).ok();
    eq!(volume(), null);
    let sent = json!({"at": "2026-01-31T12:00:00+02:00", "values": [
        {"name": "Database size", "value": 1.25, "unit": "GB"}, {"name": " Tasks ", "value": 40000}, {"name": "Tenants", "value": 0}, {"name": "Storage", "value": "PostgreSQL"}]});
    let seen = json!({"at": "2026-01-31T10:00:00+00:00", "values": [
        {"name": "Database size", "value": 1.25, "unit": "GB"}, {"name": "Tasks", "value": 40000, "unit": ""}, {"name": "Tenants", "value": 0, "unit": ""},
        {"name": "Storage", "value": "PostgreSQL", "unit": ""}]});
    r.beat(json!({"volume": sent})).ok();
    eq!(volume(), seen);
    eq!(r.t.json(&format!("/job/status/?ids={}", r.id()))["jobs"][0]["volume"], seen);
    // An upload of some results, and the heartbeats without it
    r.patch(json!([a_test("a", json!({}))])).ok();
    r.beat(json!({"volume": null})).ok();
    r.beat(json!({"status": "COMPLETED"})).ok();
    eq!(volume(), seen);
    // The time is not required
    r.beat(json!({"session": uuid(), "volume": {"values": [{"name": "Tasks", "value": 7}]}})).ok();
    eq!(volume()["values"], [{"name": "Tasks", "value": 7, "unit": ""}]);
    assert!(volume()["at"].as_str().unwrap().ends_with("+00:00"));
    // The upload of a client without heartbeats has it too
    r.upload(json!({"volume": sent})).ok();
    eq!(volume(), seen);
}

#[test]
fn wrong_heartbeats() {
    let mut r = Runner::new();
    let value = |v: Value| json!({"volume": {"values": [v]}});
    let many: Vec<_> = (0..33).map(|n| json!({"name": format!("n{n}"), "value": n})).collect();
    for wrong in [
        json!({"volume": 5}),
        json!({"volume": {"values": []}}),
        json!({"volume": {"values": many}}),
        json!({"volume": {"at": "2024-04-30T10:00:00", "values": [{"name": "a", "value": 1}]}}),
        value(json!({"value": 1})),
        value(json!({"name": "a"})),
        value(json!({"name": "a", "value": true})),
        value(json!({"name": "a", "value": [1]})),
        value(json!({"name": "a".repeat(65), "value": 1})),
        value(json!({"name": "a", "value": 1, "unit": 5})),
        json!({"session": null}),
        json!({"status": "STALE"}),
        json!({"progress_total": -1}),
        json!({"progress_done": "x"}),
        json!({"title": ""}),
        json!({"begin": "2024-04-30T10:00:00"}),
    ] {
        r.beat(wrong).is(400);
    }
    let path = format!("/job/{}/heartbeat", r.uuid);
    for eta in ["NaN", "Infinity"] {
        r.t.post(&path, format!(r#"{{"session": "{}", "title": "My job", "eta": {eta}}}"#, r.session).as_str()).is(400);
    }
    for body in ["not json", "[]", "1"] {
        r.t.post(&path, body).is(400);
        r.t.patch(&format!("/job/{}", r.uuid), body).is(400);
    }
    r.t.post(&path, b"\xff".as_slice()).is(400);
    r.t.get(&path).is(405);
    r.t.get("/job/status/?ids=x").is(400);
    eq!(r.t.count("jobmodel"), 0);
    r.t.post(&format!("!/api/v1.0/0{path}"), json!({"session": r.session, "title": "x"})).is(404);
    r.uuid = "-".repeat(36);
    r.beat(json!({})).is(400).has("is not valid");
    r.patch(json!([])).is(400).has("is not valid");
}

#[test]
fn live_results() {
    let r = Runner::new();
    let (first, second) = (a_test("1", json!({})), a_test("2", json!({"errors": 1})));
    r.patch(json!([first])).is(404);
    r.beat(json!({"begin": time(-300).replace(' ', "T")})).ok();
    eq!(r.patch(json!([first])).ok().json(), {"id": r.id()});
    r.patch(json!([second])).ok();
    r.patch(json!([merge(first.clone(), json!({"scores": [7, 9]}))])).ok();
    r.patch(json!([])).ok();
    eq!(
        r.t.sql("SELECT seq_num, category, avg_score, scores FROM perftracker_testmodel ORDER BY seq_num"),
        [[1, "1", 8, "[7, 9]"], [2, "2", 1, "[1]"]]
    );
    eq!(r.t.sql("SELECT tests_total, tests_completed, tests_errors, testcases_total, testcases_errors, regression_original_id FROM perftracker_jobmodel"),
        [[2, 2, 1, 1, 1, null]]);
    let polled = r.t.json(&format!("/job/status/?ids={}", r.id()))["jobs"].clone();
    let duration = only(&polled)["duration"].as_f64().unwrap();
    assert!((295.0..320.0).contains(&duration), "{duration}");
    r.t.get(&format!("~/job/{}", r.id())).ok();
    // The upload is the final word
    r.upload(json!({"tests": [first]})).ok().has("updated");
    let job = r.t.json(&format!("/job/{}", r.id()));
    eq!(pick(&job, "tests_total tests_errors duration"), [1, 0, 3600]);
    eq!(r.t.sql("SELECT scores FROM perftracker_testmodel"), [["[1]"]]);
}

#[test]
fn live_expectations() {
    // The suite knows the load of a test only after its round: the result comes first, the verdict later
    let r = Runner::new();
    let e = |value: Value, verdict: &str| json!([{"what": "Disk reads", "op": "<", "bound": 500, "unit": "iops", "because": "it is cached", "guard": false, "value": value, "verdict": verdict}]);
    r.beat(json!({})).ok();
    let test = a_test("1", json!({}));
    r.patch(json!([merge(test.clone(), json!({"expectations": e(Value::Null, "not_measured")}))])).ok();
    let counts = |r: &Runner| r.t.json(&format!("/results/?jobs={}", r.id()))["jobs"][0]["expectations"].clone();
    eq!(counts(&r), {"proved": 0, "disproved": 0, "not_measured": 1, "not_valid": 0, "no_expectation": 0});
    r.patch(json!([merge(test.clone(), json!({"expectations": e(json!(12.5), "proved")}))])).ok();
    eq!(counts(&r), {"proved": 1, "disproved": 0, "not_measured": 0, "not_valid": 0, "no_expectation": 0});
    eq!(r.t.sql("SELECT count(*) FROM perftracker_testmodel"), [[1]]);
}

#[test]
fn live_results_of_an_uploaded_job() {
    let r = Runner::new();
    r.upload(json!({})).ok();
    let job = || pick(&r.t.json(&format!("/job/{}", r.id())), "end duration upload tests_total");
    let before = job();
    let added = a_test("new", json!({}));
    r.patch(json!([added])).ok();
    let after = job();
    eq!([&after[0], &after[1], &after[3]], [before[0], before[1], 2]);
    assert!(after[2].as_str() > before[2].as_str(), "{after} {before}");
    // The same tests again in the upload of the client that appends
    r.upload(json!({"append": true, "tests": [added]})).ok().has("appended");
    eq!(job()[3], 2);
}

#[test]
fn wrong_live_results() {
    let r = Runner::new();
    r.upload(json!({})).ok();
    let (other, good) = (a_test("x", json!({})), a_test("good", json!({})));
    r.t.upload(json!({"tests": [other]})).ok();
    for wrong in [
        json!({"tag": "no uuid"}),
        json!("x"),
        a_test("1", json!({"scores": ["x"]})),
        a_test("1", json!({"scores": null})),
        other,
        a_test("1", json!({"status": "X"})),
        merge(good.clone(), json!({"uuid": uuid()})),
        merge(good.clone(), json!({"uuid": "x"})),
    ] {
        r.patch(json!([good, wrong])).is(400);
    }
    r.patch(Value::Null).is(400);
    eq!(r.t.count("testmodel"), 2); // all or nothing
    r.t.get(&format!("/job/{}", r.uuid)).is(405);
    let (api, _) = r.t.add_project("Other project");
    r.t.patch(&format!("{api}/job/{}", r.uuid), json!({"tests": [good]})).is(404);
}

#[test]
fn a_whole_run() {
    let r = Runner::new();
    let (first, second) = (a_test("read", json!({})), a_test("write", json!({})));
    let id = r.beat(json!({"progress_done": 0, "progress_total": 2, "current_test": {"tag": "read"}})).ok().json()["id"].clone();
    eq!(r.status()["current_test"]["tag"], "read");
    r.patch(json!([first])).ok();
    r.beat(json!({"progress_done": 1, "progress_total": 2})).ok();
    eq!(pick(&r.status(), "name percent"), ["RUNNING", 50]);
    r.upload(json!({"tests": [first, second]})).ok().has(&format!("job {id} has been updated"));
    r.beat(json!({"status": "COMPLETED", "progress_done": 2, "progress_total": 2})).ok();
    eq!(pick(&r.status(), "name percent"), ["COMPLETED", 100]);
    eq!(each(&r.t.rows("/job/"), "tests_total"), [2]);
}

#[test]
fn uuid_in_upper_case() {
    let mut r = Runner::new();
    r.beat(json!({})).ok();
    r.uuid = r.uuid.to_uppercase();
    r.beat(json!({})).ok();
    r.patch(json!([a_test("read", json!({}))])).ok();
    eq!(each(&r.t.rows("/job/"), "tests_total"), [1]);
}

#[test]
fn texts_that_are_not_unicode() {
    let r = Runner::new();
    let body = format!(r#"{{"session": "{}", "title": "My \ud800job", "current_test": {{"tag": "read\udfff\u0000"}}}}"#, r.session);
    r.t.post(&format!("/job/{}/heartbeat", r.uuid), body.as_str()).ok();
    eq!(each(&r.t.rows("/job/"), "title"), ["My ?job"]);
    eq!(r.status()["current_test"]["tag"], "read?");
}

/// The X axis of the first chart of a job: the names, and the numbers
fn axis(t: &T, id: i64) -> (Value, Value) {
    let family = t.json(&format!("/results/?jobs={id}"))["groups"][0].clone();
    (family["x"].clone(), family["numbers"].clone())
}

#[test]
fn the_plan_is_on_the_x_axis() {
    let r = Runner::new();
    r.beat(json!({})).ok();
    let plan = ["0 events", "2000 events", "4000 events"];
    let chart = |tag: &str, done: &[&str], plan: &[&str]| {
        r.upload(json!({"tests": tests(tag, done), "planned_tests": [{"tag": "Reads", "group": "disk", "categories": plan},
                                                                     {"tag": "Not started", "group": "cpu", "categories": plan}]}))
            .ok();
        axis(&r.t, r.id())
    };
    eq!(chart("Reads", &["0 events"], &plan).1, [0, 2000, 4000]);
    eq!(chart("Reads", &["0 events", "3000 events"], &plan).1, [0, 2000, 3000, 4000]); // a test out of the plan
    eq!(chart("Writes", &["0 events"], &plan).0, ["0 events"]);
    eq!(chart("Reads", &["small"], &["small", "medium", "large"]).0, ["small", "medium", "large"]);
    chart("Reads", &["0 events"], &plan);
    r.upload(json!({"append": true, "tests": []})).ok(); // like the dialog 'Edit'
    r.silence(1000);
    eq!(axis(&r.t, r.id()).1, [0, 2000, 4000]); // it can come back
    r.beat(json!({"status": "CANCELLED"})).ok();
    eq!(axis(&r.t, r.id()).0, ["0 events"]);
    r.upload(json!({})).ok();
    eq!(r.t.one("SELECT CAST(planned_tests AS text) FROM perftracker_jobmodel"), "[]");
}

#[test]
fn the_x_axis_of_the_previous_run() {
    let mut r = Runner::new();
    let mut run = |numbers: &[i32], status: &str, fields: Value| {
        r.uuid = uuid();
        r.beat(json!({"status": status})).ok();
        let tests: Value =
            numbers.iter().map(|n| json!({"tag": "Reads", "group": "disk", "scores": [1], "category": format!("{n} events")})).collect();
        r.upload(merge(json!({"tests": tests, "suite_name": "s", "cmdline": "suite.py --quick"}), fields)).ok();
        let names = axis(&r.t, r.id()).0;
        names.as_array().unwrap().iter().map(|x| x.as_str().unwrap().trim_end_matches(" events").parse().unwrap()).collect::<Vec<i32>>()
    };
    let (running, sizes) = ("RUNNING", [0, 10, 20, 30, 40]);
    eq!(run(&[0], running, json!({})), [0]); // the first run
    run(&sizes, "COMPLETED", json!({}));
    run(&[0, 10], "CANCELLED", json!({}));
    eq!(run(&[0], running, json!({})), sizes);
    eq!(run(&[0], "COMPLETED", json!({"suite_name": "ended"})), [0]);
    eq!(run(&[0, 5], running, json!({})), [0, 5]); // the previous run was different
    for other in [json!({"cmdline": "suite.py"}), json!({"cmdline": ""}), json!({"suite_name": "other"})] {
        eq!(run(&[0], running, other), [0]);
    }
    let plan = json!({"planned_tests": [{"tag": "Reads", "group": "disk", "categories": ["0 events", "50 events"]}]});
    eq!(run(&[0], running, plan), [0, 50]);
}

/// The running job has not come to the test that is compared, but this test is in its plan
#[test]
fn the_x_axis_of_a_comparison() {
    let r = Runner::new();
    let ended = r.t.job(json!({"tests": tests("Reads", &["0 events", "10 events"])}));
    r.beat(json!({})).ok();
    let plan: Value =
        ["Writes", "Reads"].iter().map(|tag| json!({"tag": tag, "group": "disk", "categories": ["0 events", "50 events"]})).collect();
    r.upload(json!({"planned_tests": plan, "tests": tests("Writes", &["0 events"])})).ok();
    let axis = || {
        let groups = r.t.json(&format!("/results/?jobs={ended},{}", r.id()))["groups"].clone();
        groups
            .as_array()
            .unwrap()
            .iter()
            .map(|g| (g["title"].as_str().unwrap().to_owned(), g["numbers"].clone()))
            .collect::<serde_json::Map<_, _>>()
    };
    eq!(axis(), {"Reads": [0, 10, 50], "Writes": [0, 50]});
    r.beat(json!({"status": "CANCELLED"})).ok();
    eq!(axis(), {"Reads": [0, 10], "Writes": [0]});
}

#[test]
fn the_first_upload_and_heartbeats_at_the_same_time() {
    let r = Runner::new();
    if !r.t.is_postgres() {
        return; // SQLite has one writer at a time
    }
    std::thread::scope(|s| {
        for n in 0..6 {
            let r = &r;
            s.spawn(move || if n % 2 == 0 { r.upload(json!({})).ok() } else { r.beat(json!({})).ok() });
        }
    });
    eq!(r.t.count("jobmodel"), 1);
    eq!(r.t.count("testmodel"), 1);
}

/// While another upload is creating the job, a heartbeat does not wait for it
#[test]
fn a_heartbeat_of_a_job_that_is_being_created() {
    use sea_orm::{ConnectionTrait, TransactionTrait};
    let r = Runner::new();
    if !r.t.is_postgres() {
        return;
    }
    let key = uuid::Uuid::parse_str(&r.uuid).unwrap().as_u128() % (1 << 63);
    let lock = r.t.block_on(async {
        let lock = r.t.db().begin().await.unwrap();
        lock.execute_unprepared(&format!("SELECT pg_advisory_xact_lock({key})")).await.unwrap();
        lock
    });
    eq!(r.beat(json!({})).ok().json(), {"id": null});
    std::thread::scope(|s| {
        let upload = s.spawn(|| r.upload(json!({})).ok());
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!upload.is_finished());
        r.t.block_on(lock.commit()).unwrap();
    });
    eq!(r.t.count("jobmodel"), 1);
}
