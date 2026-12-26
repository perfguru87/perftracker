//! The dashboards that the test suites upload, and `PerfTracker` puts into Grafana
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use crate::common::*;

const TIME: &str = "&from=1714471200000&to=1714474800000";

#[derive(Default)]
pub struct State {
    /// {uid: {dashboard, meta}}
    pub boards: serde_json::Map<String, Value>,
    folders: Vec<String>,
    asked: Vec<String>,
    /// It answers with this status to everything
    error: Option<u16>,
}

/// A server like Grafana
pub struct Grafana {
    pub url: String,
    state: Arc<Mutex<State>>,
}

fn answer(state: &mut State, method: &str, path: &str, data: &Value) -> (u16, Value) {
    state.asked.push(format!("{method} {path}"));
    if let Some(error) = state.error {
        return (error, json!({"message": "refused"}));
    }
    match (method, path) {
        ("POST", "/folders") => {
            let uid = data["uid"].as_str().unwrap().to_owned();
            let status = if state.folders.contains(&uid) { 412 } else { 200 };
            state.folders.push(uid);
            (status, json!({}))
        }
        ("POST", "/dashboards/db") => {
            let (board, folder) = (&data["dashboard"], data["folderUid"].as_str().unwrap());
            assert!(data["overwrite"] == true && board.get("id").is_none(), "{data}");
            assert!(folder == "mine" || state.folders.iter().any(|f| f == folder), "{data}");
            state.boards.insert(board["uid"].as_str().unwrap().into(), json!({"dashboard": board, "meta": {"folderUid": folder}}));
            (200, json!({}))
        }
        _ => {
            let uid = path.strip_prefix("/dashboards/uid/").unwrap();
            let found = if method == "DELETE" { state.boards.remove(uid) } else { state.boards.get(uid).cloned() };
            found.map_or((404, json!({"message": "Dashboard not found"})), |b| (200, b))
        }
    }
}

impl Grafana {
    pub fn new() -> Grafana {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/grafana/", listener.local_addr().unwrap());
        let state: Arc<Mutex<State>> = Arc::default();
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, mut head, mut size) = (BufReader::new(stream.unwrap()), String::new(), 0);
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head += &line;
                }
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let first: Vec<&str> = head.split(' ').take(2).collect();
                let path = first[1].strip_prefix("/grafana/api").unwrap();
                let data = serde_json::from_slice(&body).unwrap_or_default();
                // admin:secret
                let is_admin = head.contains("Basic YWRtaW46c2VjcmV0");
                let (status, body) = if is_admin { answer(&mut shared.lock().unwrap(), first[0], path, &data) } else { (401, json!({})) };
                let body = body.to_string();
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.get_mut().write_all((head + &body).as_bytes()).unwrap();
            }
        });
        Grafana { url, state }
    }
    fn server(&self) -> T {
        T::with(&[("grafana_url", &self.url), ("grafana_password", "secret")])
    }
    pub fn change<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }
    pub fn board(&self, uid: &str) -> Value {
        self.change(|s| s.boards.get(uid).cloned().unwrap_or_default())
    }
}

fn board(uid: &str, fields: Value) -> Value {
    merge(json!({"uid": uid, "title": "My product", "panels": []}), fields)
}

#[track_caller]
fn put(t: &T, uid: &str, fields: Value) -> Value {
    t.post("/dashboard/", json!({"dashboard": board(uid, fields)})).ok().json()
}

fn links(t: &T, job: i64) -> Value {
    t.json(&format!("/job/{job}"))["dashboards"].clone()
}

#[test]
fn upload() {
    let grafana = Grafana::new();
    let t = grafana.server();
    let first = put(&t, "my-product", json!({"id": 5, "version": 7}));
    eq!(pick(&first, "uid title changed in_grafana message url"), ["my-product", "My product", true, true, "", "/grafana/d/my-product"]);
    // The server on Python has the same hash
    eq!(first["hash"], "ad5214f5a1baaaa6bcc46513381a0c80081908993ea31625548b44c0ee0b2d2f");
    eq!(grafana.board("my-product"), {"dashboard": board("my-product", json!({})), "meta": {"folderUid": "perftracker-suites"}});
    // The same one is not sent again, its number in the Grafana of the author does not matter
    grafana.change(|s| s.asked.clear());
    eq!(put(&t, "my-product", json!({"id": 6})), merge(first.clone(), json!({"changed": false})));
    eq!(grafana.change(|s| s.asked.clone()), ["GET /dashboards/uid/my-product"]);
    // A new version replaces the old one, and stays in the folder where a person has moved it
    grafana.change(|s| s.boards["my-product"]["meta"]["folderUid"] = json!("mine"));
    let second = put(&t, "my-product", json!({"title": "New"}));
    eq!(pick(&second, "changed in_grafana title"), [true, true, "New"]);
    assert_ne!(second["hash"], first["hash"]);
    eq!(grafana.board("my-product"), {"dashboard": board("my-product", json!({"title": "New"})), "meta": {"folderUid": "mine"}});
    // Grafana has lost it
    grafana.change(|s| s.boards.clear());
    eq!(put(&t, "my-product", json!({"title": "New"}))["in_grafana"], true);
    assert!(!grafana.board("my-product").is_null());
    eq!(pick(only(&t.json("/dashboard/")["dashboards"]), "uid title in_grafana"), ["my-product", "New", true]);
    eq!(t.json("/dashboard/my-product")["dashboard"], board("my-product", json!({"title": "New"})));
    t.get("/dashboard/unknown").is(404);
}

#[test]
fn wrong_uploads() {
    let t = T::new();
    let wrong = [
        json!(null),
        json!([]),
        json!({}),
        json!({"uid": "a"}),
        json!({"title": "a"}),
        board("a b", json!({})),
        board("a\n", json!({})),
        board(&"a".repeat(41), json!({})),
        board("a", json!({"uid": 1})),
        board("a", json!({"title": " "})),
        board("a", json!({"title": "a".repeat(201)})),
        board("a", json!({"title": "a\0"})),
        board("perf-run", json!({})),
        board("a", json!({"x": "x".repeat(1 << 20)})),
    ];
    t.all(400, "POST", "/dashboard/", wrong.map(|w| json!({"dashboard": w})));
    // Another site can't send it with the browser of a user
    t.post("/dashboard/", Body::Raw(json!({"dashboard": board("a", json!({}))}).to_string().into(), "text/plain")).is(400);
    t.put("/dashboard/", json!({})).is(405);
    eq!(t.count("dashboardmodel"), 0);
    for n in 0..200 {
        t.add("dashboardmodel", json!({"uid": format!("d{n}"), "title": "a", "content": "{}", "hash": "", "pushed": "", "error": ""}));
    }
    t.post("/dashboard/", json!({"dashboard": board("one-more", json!({}))})).is(400).has("200 dashboards");
    eq!(put(&t, "d7", json!({}))["changed"], true); // a new version of a known one
}

/// A dashboard that `PerfTracker` has not made is never replaced
#[test]
fn foreign_dashboards() {
    let grafana = Grafana::new();
    let t = grafana.server();
    for meta in [json!({"provisioned": true, "folderUid": "perftracker-suites"}), json!({"folderUid": "team"}), json!({"folderUid": ""})] {
        let foreign = json!({"dashboard": {"title": "Foreign"}, "meta": meta});
        grafana.change(|s| s.boards.insert("my-product".into(), foreign.clone()));
        let answer = put(&t, "my-product", json!({}));
        eq!(pick(&answer, "in_grafana url"), [false, ""]);
        assert!(answer["message"].as_str().unwrap().contains("another dashboard"), "{answer}");
        eq!(grafana.board("my-product"), foreign);
    }
}

#[test]
fn grafana_is_down() {
    let grafana = Grafana::new();
    let t = grafana.server();
    grafana.change(|s| s.error = Some(503));
    let answer = put(&t, "my-product", json!({})); // the suite goes on
    eq!(pick(&answer, "changed in_grafana url message"), [true, false, "", "Grafana has answered 503: refused"]);
    let job = t.job(json!({"dashboards": ["my-product"]}));
    // The page has started a check. It works when Grafana is back
    grafana.change(|s| s.error = None);
    eq!(links(&t, job), []);
    let is_there = || t.json("/dashboard/my-product")["in_grafana"] == true;
    assert!((0..100).any(|_| is_there() || (std::thread::sleep(std::time::Duration::from_millis(50)), false).1), "{}", t.log());
    eq!(only(&links(&t, job))["title"], "My product");
    // And the next page does not check it again
    let asked = grafana.change(|s| s.asked.len());
    links(&t, job);
    std::thread::sleep(std::time::Duration::from_millis(200));
    eq!(grafana.change(|s| s.asked.len()), asked);
    // Nobody listens there
    let t = T::with(&[("grafana_url", "http://127.0.0.1:1")]);
    let answer = put(&t, "my-product", json!({}));
    assert!(answer["message"].as_str().unwrap().starts_with("Grafana does not answer: "), "{answer}");
}

/// Grafana locks the user after several wrong passwords, so they are not repeated
#[test]
fn wrong_password() {
    let grafana = Grafana::new();
    let t = grafana.server();
    grafana.change(|s| s.error = Some(401));
    for _ in 0..3 {
        let answer = put(&t, "my-product", json!({}));
        assert!(answer["message"].as_str().unwrap().contains("GRAFANA_PASSWORD"), "{answer}");
    }
    eq!(grafana.change(|s| s.asked.len()), 1);
}

#[test]
fn no_grafana() {
    let t = T::new();
    eq!(pick(&put(&t, "my-product", json!({})), "changed in_grafana url message"), [true, false, "", ""]);
    eq!(links(&t, t.job(json!({"dashboards": ["my-product"]}))), []);
}

#[test]
fn links_of_a_job() {
    let grafana = Grafana::new();
    let t = grafana.server();
    put(&t, "my-product", json!({}));
    let job = json!({"dashboards": ["my-product", "unknown", "my-product"], "links": {"Grafana": "http://g/d/perf-run?var-run=r1"}});
    let job = t.job(merge(json!({"begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T11:00:00+00:00"}), job));
    eq!(links(&t, job), [{"uid": "my-product", "title": "My product", "url": format!("/grafana/d/my-product?var-run=r1{TIME}")}]);
    eq!(t.json(&format!("~/job/{job}?as_json=1"))["dashboards"], ["my-product", "unknown"]);
    // Without other links the run is the begin of the uuid. The time of a running job goes on
    let running = uuid();
    let report = json!({"status": "RUNNING", "session": uuid(), "job_title": "x", "title": "x"});
    let id = t.post(&format!("/job/{running}/heartbeat"), report).ok().json()["id"].as_i64().unwrap();
    t.upload(json!({"uuid": running, "append": true, "dashboards": ["my-product"], "begin": "2024-04-30T10:00:00+00:00"}));
    let url = format!("/grafana/d/my-product?var-run={}&from=1714471200000&to=now&refresh=10s", &running[..8]);
    eq!(only(&links(&t, id))["url"], url);
}

#[test]
fn dashboards_of_a_job() {
    let t = T::new();
    let uuid = uuid();
    let saved = |fields: Value| {
        t.upload(merge(json!({"uuid": uuid}), fields));
        t.json(&format!("~/job/{}?as_json=1", t.last("jobmodel")))["dashboards"].clone()
    };
    eq!(saved(json!({"dashboards": ["a"]})), ["a"]);
    eq!(saved(json!({"append": true, "tests": []})), ["a"]); // new results keep them
    eq!(saved(json!({"is_edited": true})), ["a"]);
    eq!(saved(json!({})), null);
    let many = vec!["a"; 21];
    for wrong in [json!("a"), json!(["a b"]), json!([1]), json!([""]), json!(many), json!({"a": 1})] {
        t.upload(json!({"dashboards": wrong})).is(400);
    }
}

#[test]
fn links_of_a_comparison() {
    let grafana = Grafana::new();
    let t = grafana.server();
    t.login();
    put(&t, "each", json!({"title": "Each"}));
    put(&t, "both", json!({"title": "Both", "templating": {"list": [{"name": "run"}, {"name": "comparison"}]}}));
    let time = json!({"begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T11:00:00+00:00"});
    let jobs = [json!(["each", "both"]), json!(["both"]), json!(null)]
        .into_iter()
        .enumerate()
        .map(|(n, d)| t.job(merge(time.clone(), json!({"dashboards": d, "links": {"Grafana": format!("http://g/?var-run=r{n}")}}))));
    let jobs: Vec<i64> = jobs.collect();
    let cmp = t.post("/comparison/", json!({"title": "c", "jobs": jobs})).ok().json()["id"].as_i64().unwrap();
    let links = |count: usize, more: &str| {
        let ids: Vec<String> = jobs[..count].iter().map(ToString::to_string).collect();
        t.json(&format!("/results/?jobs={}{more}", ids.join(","))).get("dashboards").cloned()
    };
    let saved = format!("&comparison={cmp}");
    let found = links(3, &saved).unwrap();
    eq!(found[0], {"uid": "each", "title": "Each", "url": "", "jobs": [format!("/grafana/d/each?var-run=r0{TIME}"), "", ""]});
    eq!(found[1]["url"], format!("/grafana/d/both?var-run=r0&var-comparison=comparison-{cmp}%7Cr0%7Cr1%7Cr2{TIME}"));
    eq!(found[1]["jobs"], [format!("/grafana/d/both?var-run=r0{TIME}"), format!("/grafana/d/both?var-run=r1{TIME}"), ""]);
    // Grafana knows only the saved comparison. The page of a job has no comparison
    eq!(each(&links(2, &saved).unwrap(), "url"), ["", ""]);
    eq!(links(3, ""), null);
}

#[test]
fn delete() {
    const PATH: &str = "!/admin/perftracker/dashboardmodel/";
    let grafana = Grafana::new();
    let t = grafana.server();
    for uid in ["one", "two", "three"] {
        put(&t, uid, json!({}));
    }
    t.delete("/dashboard/one").is(401);
    t.login();
    t.delete("/dashboard/one").ok();
    t.delete("/dashboard/one").is(404);
    eq!(grafana.change(|s| s.boards.keys().cloned().collect::<Vec<_>>()), ["three", "two"]);
    // The admin site
    t.get(PATH).ok().has("two").has("My product").hasnt("dashboardmodel/add/");
    let ids = t.sql("SELECT id FROM perftracker_dashboardmodel ORDER BY uid DESC");
    let (two, three) = (ids[0][0].to_string(), ids[1][0].to_string());
    t.get(&format!("{PATH}{two}/change/")).ok().has("View Dashboard: My product (two)").hasnt("name=\"_save\"");
    t.form(&format!("{PATH}{two}/change/"), &[("title", "x")]).is(403);
    t.get(&format!("{PATH}add/")).is(403);
    t.form(&format!("{PATH}{two}/delete/"), &[("post", "yes")]).is(302);
    eq!(grafana.change(|s| s.boards.keys().cloned().collect::<Vec<_>>()), ["three"]);
    t.form(PATH, &[("action", "delete_selected"), ("_selected_action", &three), ("post", "yes")]).is(302);
    eq!((grafana.change(|s| s.boards.len()), t.count("dashboardmodel")), [0, 0]);
}

#[test]
fn tenants() {
    let t = T::new();
    put(&t, "a", json!({}));
    let other = if t.is_postgres() { "'11111111-1111-1111-1111-111111111111'" } else { "X'11111111111111111111111111111111'" };
    t.exec(&format!("UPDATE perftracker_dashboardmodel SET tenant_id = {other}"));
    eq!(t.json("/dashboard/"), {"dashboards": []});
    t.get("/dashboard/a").is(404);
    // The uid is free for this tenant
    eq!(put(&t, "a", json!({"title": "Mine"}))["changed"], true);
    eq!(t.sql("SELECT title FROM perftracker_dashboardmodel ORDER BY title"), [["Mine"], ["My product"]]);
}
