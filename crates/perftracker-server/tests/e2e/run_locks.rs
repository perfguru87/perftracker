//! /job/.../lock: one job at a time runs on a host, or runs a suite
use crate::common::*;

struct Job<'a> {
    t: &'a T,
    uuid: String,
    session: String,
}

impl<'a> Job<'a> {
    fn new(t: &'a T, title: &str) -> Job<'a> {
        let job = Job { t, uuid: uuid(), session: uuid() };
        job.beat(json!({"title": title})).ok();
        job
    }
    fn beat(&self, fields: Value) -> R {
        self.t.post(&format!("/job/{}/heartbeat", self.uuid), merge(json!({"session": self.session, "title": "x"}), fields))
    }
    fn ask(&self, scope: &str, key: &str) -> Value {
        self.t.post(&format!("/job/{}/lock", self.uuid), json!({"scope": scope, "key": key, "name": "mac"})).ok().json()
    }
    fn id(&self) -> Value {
        self.t.one(&format!("SELECT id FROM perftracker_jobmodel WHERE title = {}", quote(&self.title())))
    }
    fn title(&self) -> String {
        self.t
            .one(&format!("SELECT title FROM perftracker_jobmodel WHERE heartbeat_session = {}", self.session_sql()))
            .as_str()
            .unwrap()
            .into()
    }
    fn session_sql(&self) -> String {
        // SQLite keeps a uuid as 32 hex digits
        if self.t.is_postgres() { quote(&self.session) } else { quote(&self.session.replace('-', "")) }
    }
}

#[test]
fn one_job_has_the_lock_and_the_other_ones_wait() {
    let t = T::new();
    let (first, second) = (Job::new(&t, "First"), Job::new(&t, "Second"));
    eq!(first.ask("host", "h1"), {"acquired": true, "holder": null, "message": ""});
    // The job that has the lock can ask again
    eq!(first.ask("host", "h1")["acquired"], true);
    let answer = second.ask("host", "h1");
    eq!(pick(&answer, "acquired message"), [false, format!("Waiting for the host mac: job #{} 'First' runs there", first.id())]);
    eq!(pick(&answer["holder"], "job_id job_uuid title"), [first.id(), first.uuid, "First"]);
    // Another host and a suite with the same key are other locks
    eq!(second.ask("host", "h2")["acquired"], true);
    eq!(second.ask("suite", "h1")["acquired"], true);
    eq!(t.count("runlockmodel"), 3);

    eq!(t.delete(&format!("/job/{}/lock", first.uuid)).ok().json(), {"released": 1});
    eq!(second.ask("host", "h1")["acquired"], true);
    eq!(first.ask("host", "h1")["acquired"], false);
}

#[test]
fn the_end_of_a_job_releases_its_locks() {
    let t = T::new();
    let (first, second) = (Job::new(&t, "First"), Job::new(&t, "Second"));
    first.ask("host", "h1");
    first.ask("suite", "s1");
    first.beat(json!({"status": "COMPLETED"})).ok();
    eq!(t.count("runlockmodel"), 0);
    eq!(second.ask("host", "h1")["acquired"], true);
}

#[test]
fn a_silent_job_loses_the_lock_and_a_job_that_reports_keeps_it() {
    let t = T::new();
    let (first, second) = (Job::new(&t, "First"), Job::new(&t, "Second"));
    first.ask("host", "h1");
    let silence = |seconds: i64| t.exec(&format!("UPDATE perftracker_runlockmodel SET heartbeat = {}", quote(&time(-seconds))));
    silence(59);
    eq!(second.ask("host", "h1")["acquired"], false);
    silence(61);
    // A heartbeat of the job renews the lock
    first.beat(json!({})).ok();
    eq!(second.ask("host", "h1")["acquired"], false);
    silence(61);
    eq!(second.ask("host", "h1")["acquired"], true);
    eq!(first.ask("host", "h1")["acquired"], false);
}

#[test]
fn a_waiting_job_is_shown_as_waiting() {
    let t = T::new();
    let (first, second) = (Job::new(&t, "First"), Job::new(&t, "Second"));
    first.ask("host", "h1");
    let message = second.ask("host", "h1")["message"].clone();
    second.beat(json!({"status": "WAITING", "status_msg": message})).ok();
    let status = t.json(&format!("/job/status/?ids={}", second.id()));
    eq!(pick(&status, "running waiting"), [1, 1]);
    eq!(pick(&only(&status["jobs"])["status"], "name message"), ["WAITING", message]);
    t.exec(&format!("UPDATE perftracker_jobmodel SET heartbeat = {}", quote(&time(-15))));
    eq!(only(&t.json(&format!("/job/status/?ids={}", second.id()))["jobs"])["status"]["name"], "STALE");
}

#[test]
fn wrong_requests() {
    let t = T::new();
    let job = Job::new(&t, "First");
    let path = format!("/job/{}/lock", job.uuid);
    t.post(&format!("/job/{}/lock", uuid()), json!({"scope": "host", "key": "h1"})).is(404);
    t.all(
        400,
        "POST",
        &path,
        [json!({"scope": "rack", "key": "h1"}), json!({"scope": "host"}), json!({"scope": "host", "key": "x".repeat(256)}), json!([])],
    );
    t.get(&path).is(405);
    t.post("/job/x/lock", json!({})).is(404);
    // The name is the key if there is none
    let other = Job::new(&t, "Second");
    t.post(&path, json!({"scope": "suite", "key": "s1"})).ok();
    let answer = t.post(&format!("/job/{}/lock", other.uuid), json!({"scope": "suite", "key": "s1"})).ok().json();
    eq!(answer["message"], format!("Waiting for the suite s1: job #{} 'First' runs there", job.id()));
}
