//! The ends of the jobs, which the pages show as popups: a view -> the event broker -> its API, as static/js/pt_notify.js uses it
use std::io::{BufRead, BufReader};
use std::time::{Duration, Instant};

use crate::common::*;
use crate::status::Runner;

const API: &str = "!/event-broker/v1";

/// A browser with a token
struct Page {
    web: Web,
    topic: String,
    kind: String,
    group: String,
}

/// The broker needs some moments after the start of the server
#[track_caller]
fn ready(web: &Web, path: &str, data: &Value) -> R {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let answer = web.post(&format!("{API}{path}"), data.clone());
        if answer.status != 503 || Instant::now() > deadline {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[track_caller]
fn created(web: &Web, path: &str, data: &Value) -> Value {
    ready(web, path, data).is(201).json()
}

impl Page {
    fn new(web: Web) -> Page {
        Self::of(web, &uuid())
    }
    fn of(mut web: Web, browser: &str) -> Page {
        let access = web.post("/event/token/", json!({"browser": browser})).ok().json();
        web.headers.push(("Authorization", format!("Bearer {}", access["token"].as_str().unwrap())));
        let group = created(&web, "/consumer-groups", &json!({"client_agent": "test"}));
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        Page { topic: text(&access["topic"]), kind: text(&access["type"]), group: text(&group["id"]), web }
    }
    fn join(&self) -> Value {
        let interest = json!({"topic": self.topic, "types": [self.kind], "ownership_filter": "entire_tenant"});
        let data = json!({"consumer_group": self.group, "client_agent": "test", "session_timeout": "PT20S", "interests": [interest]});
        created(&self.web, "/subscriptions", &data)
    }
    fn seek(&self, member: &Value, from: &str) {
        let positions = json!({&self.topic: [{"partition": 0, "value": from}]});
        let path = format!("/subscriptions/{}:seek", member["id"].as_str().unwrap());
        ready(&self.web, &path, &json!({"topology_version": member["topology_version"], "positions": positions})).ok();
    }
    fn listen(&self, member: &Value) -> Stream {
        let answer = self.web.open(&format!("{API}/events:sse?subscription={}", member["id"].as_str().unwrap()));
        assert_eq!(answer.headers()["x-accel-buffering"], "no");
        assert_eq!((answer.status().as_u16(), &answer.headers()["content-type"]), (200, &"text/event-stream".parse().unwrap()));
        Stream(BufReader::new(answer))
    }
    /// All that a page does
    fn events(&self, from: &str) -> Stream {
        let member = self.join();
        self.seek(&member, from);
        self.listen(&member)
    }
}

struct Stream(BufReader<reqwest::blocking::Response>);

impl Stream {
    /// None: the server has closed the connection
    fn frame(&mut self) -> Option<Value> {
        loop {
            let mut line = String::new();
            if self.0.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if let Some(data) = line.strip_prefix("data:").filter(|d| !d.trim().is_empty()) {
                return Some(serde_json::from_str(data).unwrap());
            }
        }
    }
    #[track_caller]
    fn event(&mut self) -> Value {
        for _ in 0..5 {
            let frame = self.frame().unwrap();
            if frame["kind"] == "event" {
                return frame["payload"].clone();
            }
        }
        panic!("no event");
    }
    #[track_caller]
    fn ended(&mut self) -> Value {
        self.event()["data"].clone()
    }
}

fn runner(t: &T) -> impl Fn(&str, Value) + '_ {
    let session = uuid();
    move |job: &str, fields: Value| {
        let data = json!({"session": session, "title": "My job", "begin": time(-60)});
        t.post(&format!("/job/{job}/heartbeat"), merge(data, fields)).ok();
    }
}

#[test]
fn the_end_of_a_job() {
    let r = Runner::new();
    let page = Page::new(r.t.browser());
    let mut stream = page.events("latest");
    r.beat(json!({"suite_name": "disk"})).ok();
    r.upload(json!({"suite_name": "disk", "job_title": "Two\nlines", "tests": [
        {"tag": "a", "group": "disk", "scores": [1]}, {"tag": "b", "group": "disk", "scores": [1], "errors": ["x"]}]}))
        .ok();
    r.beat(json!({"status": "COMPLETED"})).ok();
    let first = stream.event();
    eq!(
        pick(&first["data"], "job_id project_id title suite status tests errors duration"),
        [r.id(), r.t.project, "Two\nlines", "disk", "COMPLETED", 2, 1, 3600]
    );

    // The client repeats its last report if it gets no answer, and an old report can come after it. Neither is an end
    r.beat(json!({"status": "COMPLETED"})).ok();
    r.beat(json!({})).ok();
    // The next run of the same job is
    let again = Runner { session: uuid(), ..r };
    again.beat(json!({})).ok();
    again.beat(json!({"status": "ABORTED"})).ok();
    let next = stream.event();
    eq!(pick(&next["data"], "job_id status"), [again.id(), "ABORTED"]);

    // A page that was hidden begins at the time of its last event, and gets this event again
    let mut back = Page::new(again.t.browser()).events(&format!("at:{}", first["sequence_time"].as_str().unwrap()));
    eq!([&back.event()["id"], &back.event()["id"]], [&first["id"], &next["id"]]);
}

/// Other services find the events by these names, and the types of PerfTracker have the vendor "pt"
#[test]
fn the_types_of_an_event() {
    let t = T::new();
    let page = Page::new(t.browser());
    let mut stream = page.events("latest");
    t.upload(json!({"begin": time(-60), "end": time(0)})).ok();
    let event = stream.event();
    let types = [&page.topic, &page.kind, event["type"].as_str().unwrap(), event["subject_type"].as_str().unwrap()];
    let ended = "gts.cf.core.events.event.v1~pt.perftracker.core.job_ended.v0~";
    assert_eq!(types, ["gts.cf.core.events.topic.v1~pt.perftracker.core.jobs.v1", ended, ended, "gts.pt.perftracker.core.job.v0~"]);
    eq!(pick(&event, "source subject"), ["perftracker", t.last("jobmodel").to_string()]);
    // The properties of the type, no more and no less
    let names: Vec<_> = event["data"].as_object().unwrap().keys().cloned().collect();
    eq!(names, ["job_id", "project_id", "title", "suite", "status", "tests", "errors", "duration"]);
}

#[test]
fn which_jobs_are_news() {
    let t = T::new();
    t.add_project("Other");
    let mut all = Page::new(t.browser()).events("latest");
    // Old results
    t.upload(json!({})).ok();
    // A client without heartbeats: its upload is the end, and an edit of the job is not
    let whole = json!({"uuid": uuid(), "job_title": "Whole", "begin": time(-60), "end": time(0)});
    t.upload(whole.clone()).ok();
    t.upload(whole).ok();
    // A job can begin with its last report
    let (beat, job) = (runner(&t), uuid());
    beat(&job, json!({"title": "Short", "status": "CANCELLED"}));
    // The server gives up a job that is silent
    let silent = uuid();
    beat(&silent, json!({"title": "Silent", "can_stop": true}));
    t.exec(&format!("UPDATE perftracker_jobmodel SET heartbeat = {} WHERE title = 'Silent'", quote(&time(-600))));
    t.post(&format!("/job/{}/stop", t.last("jobmodel")), json!({})).ok();
    t.upload(json!({"project_name": "Other", "job_title": "Elsewhere", "begin": time(-60), "end": time(0)})).ok();
    let mut got: Vec<_> = (0..4).map(|_| pick(&all.ended(), "title status")).collect();
    got.sort_by_key(Value::to_string);
    eq!(got, [["Elsewhere", "COMPLETED"], ["Short", "CANCELLED"], ["Silent", "CANCELLED"], ["Whole", "COMPLETED"]]);
}

#[test]
fn two_tabs_of_a_browser() {
    let t = T::new();
    let page = Page::new(t.browser());
    let first = page.join();
    page.seek(&first, "latest");
    let mut streams = vec![page.listen(&first)];
    let second = page.join();
    if second["assigned"] != json!([]) {
        page.seek(&second, "latest");
    }
    streams.push(page.listen(&second));
    let end = |title: &str| t.upload(json!({"job_title": title, "begin": time(-60), "end": time(0)})).ok();
    end("One");
    // One of the tabs gets it. When this tab closes, the other one goes on
    let members = [&first, &second];
    let now = |m: &Value| page.web.get(&format!("{API}/subscriptions/{}", m["id"].as_str().unwrap())).ok().json();
    let state = members.map(now);
    let owner = state.iter().position(|m| m["assigned"] != json!([])).unwrap_or_else(|| panic!("{first} {second} {state:?}"));
    let one = streams[owner].event();
    eq!(one["data"]["title"], "One");
    page.web.delete(&format!("{API}/subscriptions/{}", members[owner]["id"].as_str().unwrap())).is(204);
    end("Two");
    // The broker closes its connection, and the tab opens the next one with its new partition
    while let Some(frame) = streams[1 - owner].frame() {
        assert_ne!(frame["kind"], "event");
    }
    let member = now(members[1 - owner]);
    page.seek(&member, &format!("at:{}", one["sequence_time"].as_str().unwrap()));
    let mut stream = page.listen(&member);
    eq!([&stream.ended()["title"], &stream.ended()["title"]], ["One", "Two"]);
}

#[test]
fn what_a_token_of_a_page_can_do() {
    let t = T::new();
    t.get("/event/token/").is(405);
    for body in ["{}", r#"{"browser": "x"}"#, "[]"] {
        t.post("/event/token/", body).is(400);
    }
    t.post("/event/token/", Body::Raw(b"{}".to_vec(), "text/plain")).is(400); // other sites can send it
    for path in ["topics", "event-types", "subscriptions", "consumer-groups"] {
        t.get(&format!("{API}/{path}")).is(401);
    }
    t.post(&format!("{API}/events"), json!({})).is(401);

    let browser = uuid();
    let page = Page::of(t.browser(), &browser);
    let member = page.join();
    // Another person can't make a token, or change one
    let token = page.web.headers.iter().find(|(name, _)| *name == "Authorization").unwrap().1.clone();
    let (start, sign) = token.split_at(token.len() - 10);
    let reversed: String = sign.chars().rev().collect();
    for wrong in [
        format!("{start}{reversed}"),
        start.into(),
        token.replacen("ptp~", "ptp~x", 1),
        token.replacen("ptp~", "", 1),
        "Bearer ptp~".into(),
    ] {
        let mut web = t.browser();
        web.headers.push(("Authorization", wrong));
        web.post(&format!("{API}/consumer-groups"), json!({"client_agent": "test"})).is(401);
    }
    // Only to read
    for path in ["/events", "/events:batch", "/producers"] {
        page.web.post(&format!("{API}{path}"), json!({})).is(403);
    }
    for path in ["/topics", "/event-types", "/subscriptions", "/consumer-groups"] {
        page.web.get(&format!("{API}{path}")).is(403);
    }
    page.web.get("!/types-registry/v1/entities").is(403);
    page.web.post("!/types-registry/v1/entities", json!({})).is(403);
    page.web.get("!/service-discovery/v1/gears").is(403);
    // And not for PerfTracker itself, where a token is another service
    page.web.get("/job/").is(403);
    page.web.post("/event/token/", json!({"browser": browser})).is(403);

    // The group of another browser, or of a user of the same browser
    t.add_user("bob", json!({}));
    let bob = t.browser();
    bob.sign_in("bob", PASSWORD).ok();
    let path = format!("{API}/subscriptions/{}", member["id"].as_str().unwrap());
    for other in [Page::new(t.browser()), Page::of(bob, &browser)] {
        other.web.delete(&path).is(403);
        let stolen = Page { group: page.group.clone(), ..other };
        let interest = json!({"topic": stolen.topic, "types": [stolen.kind], "ownership_filter": "entire_tenant"});
        let data = json!({"consumer_group": stolen.group, "client_agent": "test", "interests": [interest]});
        stolen.web.post(&format!("{API}/subscriptions"), data).is(403);
    }
    // The same browser with a new token
    Page::of(t.browser(), &browser).web.delete(&path).is(204);
}

#[test]
fn without_visitors() {
    let t = T::with(&[("allow_anonymous", "false")]);
    t.post("/event/token/", json!({"browser": uuid()})).is(401);
}

#[test]
fn a_restart_of_the_server() {
    let mut t = T::new();
    let browser = uuid();
    let end = |t: &T, title: &str| t.upload(json!({"job_title": title, "begin": time(-60), "end": time(0)})).ok();
    let mut stream = Page::of(t.browser(), &browser).events("latest");
    end(&t, "Before");
    let before = stream.event();
    end(&t, "Missed");
    eq!(stream.ended()["title"], "Missed");
    drop(stream);
    // A killed server can leave the queue of the broker locked, and then the next event comes a minute later
    t.terminate();
    t.start(&[]);
    end(&t, "After");
    let mut stream = Page::of(t.browser(), &browser).events(&format!("at:{}", before["sequence_time"].as_str().unwrap()));
    let titles = [(); 3].map(|()| stream.ended()["title"].clone());
    eq!(titles, ["Before", "Missed", "After"]);
}

#[test]
fn an_open_page_does_not_hold_the_server() {
    let mut t = T::new();
    let mut stream = Page::new(t.browser()).events("latest");
    let time = t.terminate();
    while stream.frame().is_some() {}
    assert!(time < Duration::from_secs(10), "{time:?}");
}

/// The real pages with the real static/js/pt_notify.js. It needs Node.js and `npm ci` in tests/ui
#[test]
fn the_popups_of_real_pages() {
    let t = T::new();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/ui/live.js");
    let done =
        std::process::Command::new("node").args([script, &t.base, &t.project.to_string()]).output().expect("this test needs Node.js");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    assert!(done.status.success() && text(&done.stdout) == "ok\n", "{}{}", text(&done.stdout), text(&done.stderr));
}
