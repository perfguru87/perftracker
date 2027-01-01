//! /job/.../export/, /import/ and /transfer/: a job moves from one server to another one with all its data
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::*;
use crate::dashboards::Grafana;

const PARTS: [&str; 6] = ["results", "client_logs", "server_logs", "output", "files", "metrics"];

#[derive(Default)]
struct Store {
    /// What it exports, and what it has got: {the query: the data}
    data: Vec<u8>,
    asked: Vec<String>,
    /// It answers so to an import
    refuses: bool,
    /// It forgets what is older than its retention period
    forgets: bool,
}

/// A server like `VictoriaMetrics`, with the metrics of one run
struct Metrics {
    url: String,
    store: Arc<Mutex<Store>>,
}

impl Metrics {
    fn new(data: &[u8]) -> Metrics {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let store = Arc::new(Mutex::new(Store { data: data.to_vec(), ..Default::default() }));
        let shared = store.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, mut head, mut size, mut is_chunked) = (BufReader::new(stream.unwrap()), String::new(), 0, false);
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse().unwrap();
                    }
                    is_chunked |= line.to_lowercase().trim() == "transfer-encoding: chunked";
                    if line.trim().is_empty() {
                        break;
                    }
                    head += &line;
                }
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                while is_chunked {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    let mut piece = vec![0; usize::from_str_radix(line.trim(), 16).unwrap() + 2];
                    stream.read_exact(&mut piece).unwrap();
                    body.extend(&piece[..piece.len() - 2]);
                    is_chunked = piece.len() > 2;
                }
                let path = head.split(' ').nth(1).unwrap().to_owned();
                let mut store = shared.lock().unwrap();
                let form = if path.contains("/import/") { String::new() } else { String::from_utf8_lossy(&body).into_owned() };
                store.asked.push(format!("{path} {form}").trim().to_owned());
                let has = !store.data.is_empty();
                let (status, answer) = match path.split('?').next().unwrap() {
                    "/api/v1/query" => {
                        (200, json!({"data": {"result": if has { json!([{"value": [1, "1000"]}]) } else { json!([]) }}}).to_string())
                    }
                    "/api/v1/status/tsdb" => (200, json!({"data": {"totalSeries": if has { 10 } else { 0 }}}).to_string()),
                    "/api/v1/export/native" => (200, String::from_utf8(store.data.clone()).unwrap()),
                    "/api/v1/import/native" if store.refuses => (400, "no space left".into()),
                    "/api/v1/import/native" => {
                        if !store.forgets {
                            store.data = body;
                        }
                        (204, String::new())
                    }
                    _ => (200, String::new()),
                };
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
                _ = stream.get_mut().write_all((head + &answer).as_bytes());
            }
        });
        Metrics { url, store }
    }
    fn change<R>(&self, f: impl FnOnce(&mut Store) -> R) -> R {
        f(&mut self.store.lock().unwrap())
    }
    fn asked(&self, path: &str) -> Vec<String> {
        self.change(|s| s.asked.iter().filter(|a| a.starts_with(path)).cloned().collect())
    }
}

/// Waits for the end of an export or an import
#[track_caller]
fn wait(t: &T, transfer: &Value) -> Value {
    let (path, begin) = (format!("/transfer/{}", transfer["uuid"].as_str().unwrap()), Instant::now());
    loop {
        let now = t.json(&path);
        if !["running", "uploading"].contains(&now["state"].as_str().unwrap()) {
            return now;
        }
        assert!(begin.elapsed() < Duration::from_secs(30), "{now}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
fn export(t: &T, job: i64, body: Value) -> Vec<u8> {
    let done = wait(t, &t.post(&format!("/job/{job}/export/"), body).ok().json());
    eq!(pick(&done, "state message"), ["done", ""]);
    let file = t.get(&format!("/transfer/{}/file", done["uuid"].as_str().unwrap())).ok();
    eq!(file.header("content-type"), "application/zip");
    assert!(file.header("content-disposition").contains(".zip"));
    assert_eq!(file.header("content-length"), done["size"].to_string());
    file.bytes().to_vec()
}

fn begin(t: &T, file: &[u8], fields: Value) -> Value {
    t.post("/import/", merge(json!({"name": "job.zip", "size": file.len()}), fields)).ok().json()
}

fn part(t: &T, transfer: &Value, offset: usize, data: &[u8]) -> R {
    t.put(
        &format!("/transfer/{}?offset={offset}", transfer["uuid"].as_str().unwrap()),
        Body::Raw(data.to_vec(), "application/octet-stream"),
    )
}

/// Sends the file in small parts, as the page does
#[track_caller]
fn import(t: &T, file: &[u8], fields: Value) -> Value {
    let transfer = begin(t, file, fields);
    for (n, data) in file.chunks(1000).enumerate() {
        part(t, &transfer, n * 1000, data).ok();
    }
    wait(t, &transfer)
}

fn send(t: &T, name: &str, data: &[u8], link: &str, kind: &str) -> String {
    let id = uuid();
    let fields = [("filename", name), ("kind", kind), ("linked_uuids", &json!([link]).to_string()), ("description", "About it")];
    let fields = fields.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec();
    t.post(&format!("/artifact/{id}"), Body::File(fields, Some(("file", name.into(), data.to_vec())))).ok();
    id
}

fn board(title: &str) -> Value {
    json!({"dashboard": {"uid": "my-product", "title": title, "panels": []}})
}

fn unzip(file: &[u8]) -> zip::ZipArchive<std::io::Cursor<Vec<u8>>> {
    zip::ZipArchive::new(std::io::Cursor::new(file.to_vec())).unwrap()
}

fn entry(file: &[u8], name: &str) -> String {
    let mut text = String::new();
    unzip(file).by_name(name).unwrap().read_to_string(&mut text).unwrap();
    text
}

/// The file with some of its entries changed
fn change(file: &[u8], name: &str, edit: impl Fn(Value) -> Value) -> Vec<u8> {
    let mut old = unzip(file);
    let mut new = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for n in 0..old.len() {
        let mut data = vec![];
        let mut entry = old.by_index(n).unwrap();
        entry.read_to_end(&mut data).unwrap();
        let path = entry.name().unwrap().into_owned();
        if path == name {
            data = edit(serde_json::from_slice(&data).unwrap()).to_string().into();
        }
        new.start_file(path, zip::write::SimpleFileOptions::default()).unwrap();
        new.write_all(&data).unwrap();
    }
    new.finish().unwrap().into_inner()
}

struct Job {
    id: i64,
    uuid: String,
    test: String,
    /// The uuids of: the client log, the server log, the whole log, the configuration of the database, the picture
    files: [String; 6],
}

const PICTURE: &[u8] = b"\x89PNG\x00\xff\xfe";

/// A job with everything that a job can have
fn full(t: &T) -> Job {
    t.post("/dashboard/", board("Mine")).ok();
    let (job, test, node, vm) = (uuid(), uuid(), uuid(), uuid());
    t.post(
        &format!("/job/{job}/heartbeat"),
        json!({"session": uuid(), "title": "My job", "status": "COMPLETED", "status_msg": "All good"}),
    )
    .ok();
    t.post(&format!("/job/{job}/output"), json!({"first": 0, "chunks": [{"stream": "stdout", "time": "2024-04-30T10:00:01+00:00", "text": "one\n"}, {"stream": "stderr", "text": "журнал\n"}]})).ok();
    let grafana = "http://localhost:8032/grafana/d";
    let id = t.job(json!({
        "uuid": job, "regression_tag": "nightly", "suite_name": "suite", "suite_ver": "1", "product_name": "db", "product_ver": "2", "author": "me", "cmdline": "run",
        "links": {"Grafana": format!("{grafana}/perf-run?orgId=1&var-run=run-1"), "Mine": format!("{grafana}/my-product/mine?var-run=run-1"), "Wiki": "http://wiki/d/my-product?x=1"},
        "dashboards": ["my-product"], "env_profile": {"name": "small", "about": "2 CPU"}, "volume": {"at": "2024-04-30T10:00:00+00:00", "values": [{"name": "Rows", "value": 5}]},
        "env_nodes": [{"name": "vm", "uuid": vm, "node_type": "Docker VM", "cpus": 8,
            "children": [{"name": "pg", "uuid": node, "node_type": "Docker container", "cpus": 2, "software": {"PostgreSQL": "18"}}]}],
        "tests": [
            {"uuid": test, "tag": "latency", "group": "disk", "category": "1 GB", "scores": [1, 2, 3], "deviations": [0.1, 0.2, 0.3], "errors": 2, "loops": 5, "duration_sec": 7, "attribs": {"a": 1}, "less_better": true, "expected": {"growth": "linear-stick", "strict": true},
             "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T10:10:00+00:00", "links": {"Grafana: this chart by data size": format!("{grafana}/perf-chart?var-run=run-1")}},
            {"uuid": uuid(), "tag": "broken", "group": "disk", "category": "2 GB", "status": "FAILED"},
        ],
    }));
    let files = [
        send(t, "k6.log", b"client", &test, "client_log"),
        send(t, "server.log", b"server", &test, "server_log"),
        send(t, "whole.log", b"2024-04-30T10:00:01Z ERROR it is broken\n", &job, ""),
        send(t, "postgresql.conf", b"fsync = on", &node, ""),
        send(t, "picture.png", PICTURE, &job, ""),
        send(t, "code.json", b"{}", &job, "source"),
    ];
    Job { id, uuid: job, test, files }
}

/// The JSON of a job without what must differ on another server
fn comparable(t: &T, job: i64) -> Value {
    fn clean(v: Value) -> Value {
        const OWN: [&str; 13] = [
            "id",
            "job",
            "upload",
            "project",
            "first_job",
            "last_job",
            "heartbeat",
            "heartbeat_session",
            "parent",
            "node_type",
            "links",
            "dashboards",
            "hw_node",
        ];
        match v {
            Value::Object(o) => o.into_iter().filter(|(k, _)| !OWN.contains(&k.as_str())).map(|(k, v)| (k, clean(v))).collect(),
            Value::Array(a) => a.into_iter().map(clean).collect(),
            v => v,
        }
    }
    clean(t.json(&format!("~/job/{job}?as_json=1")))
}

fn part_of(state: &Value, key: &str) -> Value {
    state["parts"].as_array().unwrap().iter().find(|p| p["key"] == key).cloned().unwrap_or_default()
}

#[test]
fn a_job_moves_to_another_server() {
    let (vm_a, vm_b) = (Metrics::new(b"the samples of the run"), Metrics::new(b""));
    let (grafana_a, grafana_b) = (Grafana::new(), Grafana::new());
    let a = T::with(&[("metrics_url", &vm_a.url), ("grafana_url", &grafana_a.url), ("grafana_password", "secret")]);
    let b = T::with(&[("metrics_url", &vm_b.url), ("grafana_url", &grafana_b.url), ("grafana_password", "secret")]);
    b.job(json!({})); // the ids are not the same there
    let job = full(&a);

    let sizes = a.json(&format!("/job/{}/export/", job.id));
    eq!(
        sizes["parts"].as_array().unwrap().iter().map(|p| json!([p["key"], p["count"]])).collect::<Vec<_>>(),
        [["results", 2], ["client_logs", 1], ["server_logs", 2], ["output", 1], ["files", 3]]
    );
    eq!(pick(&sizes, "live max_size"), [false, 4_294_967_296_i64]);
    assert!(a.json(&format!("/job/{}/export/?metrics=1", job.id))["size"].as_i64().unwrap() > 0);

    let file = export(&a, job.id, json!({}));
    let mut names: Vec<_> = unzip(&file).file_names().map(|name| name.unwrap().into_owned()).collect();
    names.sort();
    eq!(
        names,
        [
            "dashboards/my-product.json",
            "files/0001-postgresql.conf",
            "files/0002-picture.png",
            "files/0003-code.json",
            "job.json",
            "logs/client/0001-k6.log",
            "logs/server/0001-server.log",
            "logs/server/0002-whole.log",
            "manifest.json",
            "metrics.native",
            "output.jsonl"
        ]
    );
    assert!(vm_a.asked("/api/v1/export/native")[0].contains("run-1"));
    crate::gts::check(&crate::gts::validator(&a, "job_export.v0~"), &serde_json::from_str(&entry(&file, "manifest.json")).unwrap());

    let done = import(&b, &file, json!({}));
    eq!(pick(&done, "state message"), ["done", ""]);
    eq!(
        done["parts"].as_array().unwrap().iter().map(|p| json!([p["key"], p["state"], p["note"]])).collect::<Vec<_>>(),
        PARTS.map(|p| json!([p, "done", ""]))
    );
    let id = done["job"].as_i64().unwrap();
    assert_ne!(id, job.id);

    // Results, environment
    eq!(comparable(&b, id), comparable(&a, job.id));
    let (there, here) = (a.json(&format!("/job/{}", job.id)), b.json(&format!("/job/{id}")));
    let tree = |j: &Value| {
        let vm = only(&j["env_node"]).clone();
        let pg = only(&vm["children"]).clone();
        json!([vm["node_type"]["name"], pg["node_type"]["name"], pg["software"], each(&pg["files"], "filename")])
    };
    eq!(tree(&here), tree(&there));
    eq!(tree(&here), ["Docker VM", "Docker container", {"PostgreSQL": "18"}, ["postgresql.conf"]]);
    eq!(pick(&here["status"], "name message"), ["COMPLETED", "All good"]);
    eq!(here["log_errors"], there["log_errors"]);
    eq!(here["log_errors"], 1);
    // Files
    for (file, data) in
        job.files.iter().zip([b"client", b"server", &b"2024-04-30T10:00:01Z ERROR it is broken\n"[..], b"fsync = on", PICTURE, b"{}"])
    {
        assert_eq!(b.get(&format!("/artifact_content/{file}")).ok().bytes(), data);
        eq!(
            pick(&b.json(&format!("/artifact/{file}")), "filename description mime kind links"),
            pick(&a.json(&format!("/artifact/{file}")), "filename description mime kind links")
        );
    }
    // Output
    let output = |t: &T, id: i64| t.json(&format!("/job/{id}/output/"))["chunks"].clone();
    eq!(output(&b, id), output(&a, job.id));
    // Metrics
    assert_eq!(vm_b.change(|s| s.data.clone()), b"the samples of the run");
    assert!(vm_b.asked("/api/v1/import/native")[0].contains("extra_label=run%3Drun-1"));

    // The dashboard is a version of its own, and the links open the Grafana of this server
    let uid = here["dashboards"][0]["uid"].as_str().unwrap().to_owned();
    assert!(uid.starts_with("my-product-") && uid.len() == 19, "{uid}");
    assert!(grafana_b.board(&uid)["dashboard"]["title"].as_str().unwrap().starts_with("Mine ("));
    let links = b.json(&format!("~/job/{id}?as_json=1"));
    let of = |text: &Value| serde_json::from_str::<Value>(text.as_str().unwrap()).unwrap();
    eq!(of(&links["links"]), {
        "Grafana": format!("{}/grafana/d/perf-run?orgId=1&var-run=run-1", b.base), "Mine": format!("{}/grafana/d/{uid}/mine?var-run=run-1", b.base),
        "Wiki": "http://wiki/d/my-product?x=1"});
    eq!(of(&links["tests"][0]["links"]), {"Grafana: this chart by data size": format!("{}/grafana/d/perf-chart?var-run=run-1", b.base)});

    // From there it goes further, and back to the first server, where nothing changes
    let again = export(&b, id, json!({}));
    assert!(entry(&again, "manifest.json").contains(&uid));
    let back = import(&a, &again, json!({}));
    eq!(pick(&back, "state job"), ["confirm", job.id]);
}

#[test]
fn the_same_job_again() {
    let (vm_a, vm_b) = (Metrics::new(b"samples"), Metrics::new(b""));
    let a = T::with(&[("metrics_url", &vm_a.url)]);
    let b = T::with(&[("metrics_url", &vm_b.url)]);
    let job = full(&a);
    let file = export(&a, job.id, json!({}));
    // Something is missing after the first import
    vm_b.change(|s| s.refuses = true);
    let first = import(&b, &file, json!({"title": "  Of a friend "}));
    eq!(first["state"], "done");
    eq!(part_of(&first, "metrics")["state"], "skipped");
    assert!(part_of(&first, "metrics")["note"].as_str().unwrap().contains("no space left"));
    let id = first["job"].as_i64().unwrap();
    eq!(b.json(&format!("/job/{id}"))["title"], "Of a friend");
    b.exec("DELETE FROM perftracker_joboutputmodel");
    vm_b.change(|s| s.refuses = false);

    // The user must allow it
    let second = import(&b, &file, json!({}));
    eq!(pick(&second, "state job"), ["confirm", id]);
    eq!(b.json(&format!("/job/{id}"))["title"], "Of a friend");
    let path = format!("/transfer/{}", second["uuid"].as_str().unwrap());
    b.post(&path, Body::Form(vec![])).is(400); // another site can send a form
    let second = wait(&b, &b.post(&path, json!({})).ok().json());
    eq!(pick(&second, "state job"), ["done", id]);
    eq!(part_of(&second, "metrics")["state"], "done");
    assert_eq!(vm_b.change(|s| s.data.clone()), b"samples");
    eq!(b.json(&format!("/job/{id}"))["title"], "My job");
    eq!(b.json(&format!("/job/{id}/output/"))["chunks"].as_array().unwrap().len(), 2);
    eq!([b.count("artifactmetamodel"), b.count("jobmodel"), b.count("testmodel")], [6, 1, 2]);
    b.post(&path, json!({})).is(409);

    // The metrics are not sent twice
    vm_b.change(|s| s.asked.clear());
    let third = import(&b, &file, json!({}));
    let third = wait(&b, &b.post(&format!("/transfer/{}", third["uuid"].as_str().unwrap()), json!({})).ok().json());
    eq!(pick(&part_of(&third, "metrics"), "state note"), ["skipped", "This server has them already"]);
    eq!(vm_b.asked("/api/v1/import/native"), []);
}

#[test]
fn selected_parts() {
    let vm = Metrics::new(b"samples");
    let a = T::with(&[("metrics_url", &vm.url)]);
    let job = full(&a);
    let file = export(&a, job.id, json!({"parts": ["client_logs"]}));
    let mut names: Vec<_> = unzip(&file).file_names().map(|name| name.unwrap().into_owned()).collect();
    names.sort();
    eq!(names, ["job.json", "logs/client/0001-k6.log", "manifest.json"]);
    // The server has neither metrics nor files
    let b = T::with(&[("artifacts_dir", "")]);
    let done = import(&b, &export(&a, job.id, json!({})), json!({}));
    eq!(done["state"], "done");
    for part in ["client_logs", "server_logs", "files", "metrics"] {
        eq!(part_of(&done, part)["state"], "skipped");
    }
    let done = import(&T::new(), &file, json!({}));
    eq!(each(&done["parts"], "key"), ["results", "client_logs"]);
    for parts in [json!("all"), json!(["other"]), json!([1])] {
        a.post(&format!("/job/{}/export/", job.id), json!({"parts": parts})).is(400);
    }
    a.post(&format!("/job/{}/export/", job.id), Body::Form(vec![])).is(400);
    a.post("/job/999/export/", json!({})).is(404);
    a.get("/job/999/export/").is(404);
}

#[test]
fn metrics_that_are_too_old() {
    let (vm_a, vm_b) = (Metrics::new(b"samples"), Metrics::new(b""));
    let a = T::with(&[("metrics_url", &vm_a.url)]);
    let file = export(&a, full(&a).id, json!({"parts": ["metrics"]}));
    vm_b.change(|s| s.forgets = true);
    let done = import(&T::with(&[("metrics_url", &vm_b.url)]), &file, json!({}));
    assert!(part_of(&done, "metrics")["note"].as_str().unwrap().contains("retention period"), "{done}");
}

#[test]
fn a_running_job() {
    let a = T::new();
    let job = uuid();
    let id = a.post(&format!("/job/{job}/heartbeat"), json!({"session": uuid(), "title": "Now"})).ok().json()["id"].as_i64().unwrap();
    eq!(a.json(&format!("/job/{id}/export/"))["live"], true);
    let file = export(&a, id, json!({}));
    let b = T::new();
    let done = import(&b, &file, json!({}));
    eq!(done["state"], "done");
    let status = b.json(&format!("/job/{}", done["job"]))["status"].clone();
    eq!(status["name"], "CANCELLED");
    assert!(status["message"].as_str().unwrap().contains("still running"));
    // Its own server does not replace it while it runs
    let refused = import(&a, &file, json!({}));
    eq!(refused["state"], "failed");
    assert!(refused["message"].as_str().unwrap().contains("is running on this server"));
}

#[test]
fn a_file_with_results_only() {
    let (a, b) = (T::new(), T::new());
    let job = full(&a);
    let json = a.get(&format!("~/job/{}?as_json=1", job.id)).ok().bytes().to_vec();
    let done = import(&b, &json, json!({"title": "From a file"}));
    eq!(pick(&done, "state message"), ["done", ""]);
    eq!(each(&b.rows("/job/"), "title"), ["From a file"]);
    eq!(b.uuid_of("jobmodel", done["job"].as_i64().unwrap()), job.uuid);
    eq!(b.uuid_of("testmodel", b.last("testmodel") - 1), job.test);
    eq!(import(&b, &json, json!({}))["state"], "confirm");
}

#[test]
fn a_project_of_the_file() {
    let a = T::new();
    let file = export(&a, full(&a).id, json!({"parts": []}));
    // On the list of the jobs of all projects
    let send = |t: &T| {
        let transfer = t.post("!/api/v1.0/0/import/", json!({"name": "a.zip", "size": file.len()})).ok().json();
        part(t, &transfer, 0, &file).ok();
        wait(t, &transfer)
    };
    let b = T::new();
    b.add_project("Other");
    let done = send(&b);
    eq!(b.json(&format!("/job/{}", done["job"]))["project"]["name"], "Test project");
    let c = T::new();
    c.exec("UPDATE perftracker_projectmodel SET name = 'New'");
    let failed = send(&c);
    eq!(failed["state"], "failed");
    assert!(failed["message"].as_str().unwrap().contains("Project 'Test project' doesn't exist"), "{failed}");
}

#[test]
fn wrong_files() {
    let t = T::new();
    let job = full(&t);
    let good = export(&t, job.id, json!({}));
    let b = T::new();
    let mut other = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    other.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
    let other = other.finish().unwrap().into_inner();
    for (file, message) in [
        (b"not a json".to_vec(), "can't read the JSON"),
        (b"[]".to_vec(), "must have a JSON object"),
        (b"{}".to_vec(), "no valid 'uuid'"),
        (good[..good.len() / 2].to_vec(), "can't read the zip file"),
        (other, "is not an export of PerfTracker"),
        (change(&good, "manifest.json", |m| merge(m, json!({"version": 99}))), "newer PerfTracker"),
        (change(&good, "manifest.json", |m| merge(m, json!({"format": "x"}))), "is not an export of PerfTracker"),
        (change(&good, "manifest.json", |m| merge(m, json!({"output": "yes"}))), "manifest.json: 'output'"),
        (change(&good, "manifest.json", |m| merge(m, json!({"files": [{"path": "files/1"}]}))), "manifest.json: 'files/0'"),
        (change(&good, "job.json", |j| merge(j, json!({"tests": [{"uuid": uuid()}]}))), "'tag'"),
    ] {
        let failed = import(&b, &file, json!({}));
        eq!(failed["state"], "failed");
        assert!(failed["message"].as_str().unwrap().contains(message), "{message}: {failed}");
    }
    eq!([b.count("jobmodel"), b.count("artifactmetamodel")], [0, 0]);
    // The names in the file are only data
    let wrong = change(&good, "manifest.json", |mut m| {
        for f in m["files"].as_array_mut().unwrap() {
            f["uuid"] = json!("../../../../etc/passwd");
        }
        m
    });
    eq!(import(&b, &wrong, json!({}))["state"], "done");
    eq!(b.count("artifactmetamodel"), 0);
}

#[test]
fn parts_of_a_file() {
    let t = T::with(&[("transfer_max_size", "3000")]);
    let file = json!({"uuid": uuid(), "project_name": "x", "title": "In parts", "tests": [], "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T11:00:00+00:00"}).to_string();
    let (file, half) = (file.as_bytes(), file.len() / 2);
    let transfer = begin(&t, file, json!({}));
    eq!(pick(&transfer, "state size expected"), ["uploading", 0, file.len()]);
    eq!(part(&t, &transfer, 0, &file[..half]).ok().json()["size"], half);
    // The answer was lost: the same part again
    eq!(part(&t, &transfer, 0, &file[..half]).ok().json()["size"], half);
    part(&t, &transfer, half + 1, &file[half + 1..]).is(409);
    part(&t, &transfer, half, &[file, file].concat()).is(409);
    t.get(&format!("/transfer/{}/file", transfer["uuid"].as_str().unwrap())).is(409);
    part(&t, &transfer, half, &file[half..]).ok();
    eq!(wait(&t, &transfer)["state"], "done");
    // Limits
    for size in [json!(0), json!(-1), json!("1"), json!(null)] {
        t.post("/import/", json!({"size": size})).is(400);
    }
    t.post("/import/", json!({"size": 3001})).is(413).has("larger than");
    let job = full(&t);
    let failed = wait(&t, &t.post(&format!("/job/{}/export/", job.id), json!({})).ok().json());
    eq!(failed["state"], "failed");
    assert!(failed["message"].as_str().unwrap().contains("without the data of Grafana"), "{failed}");
}

#[test]
fn cancel_and_too_many() {
    let t = T::new();
    let all: Vec<Value> = (0..8).map(|_| begin(&t, b"12345", json!({}))).collect();
    t.post("/import/", json!({"size": 5})).is(429);
    let path = format!("/transfer/{}", all[0]["uuid"].as_str().unwrap());
    t.delete(&path).ok();
    t.get(&path).is(404);
    t.get(&format!("/transfer/{}", uuid())).is(404);
    t.post("/import/", json!({"size": 5})).ok();
}

/// The file is from 1.0.0-alpha.21, the last version before the types of `contract.rs`. The JSON has what it said about the job
#[test]
fn a_file_of_an_older_version() {
    let old: Value = serde_json::from_str(include_str!("export_alpha21.json")).unwrap();
    let file = include_bytes!("export_alpha21.zip").as_slice();
    let t = T::new();
    let done = import(&t, file, json!({"project": t.project}));
    eq!(pick(&done, "state message"), ["done", ""]);
    eq!(part_of(&done, "client_logs")["note"], "");
    eq!(t.count("artifactmetamodel"), 1);
    let job = done["job"].as_i64().unwrap();
    let sent: Value = serde_json::from_str(&entry(file, "job.json")).unwrap();
    let schema = crate::gts::validator(&t, "job.v0~");
    let exported = export(&t, job, json!({}));
    crate::gts::check(&schema, &serde_json::from_str(&entry(&exported, "job.json")).unwrap());
    let now = t.json(&format!("~/job/{job}?as_json=1"));
    eq!(now["env_profile"], sent["env_profile"]);
    for (now, sent) in now["tests"].as_array().unwrap().iter().zip(sent["tests"].as_array().unwrap()) {
        eq!(pick(now, "tag expected expectations rules"), pick(sent, "tag expected expectations rules"));
    }
    // The ids are not the same here, and the others are newer than the file
    const SKIP: [&str; 11] = ["test", "job", "id", "rule", "unsure", "shown", "reason", "tests", "confirmation", "problem", "rerun"];
    fn clean(v: &Value) -> Value {
        match v {
            Value::Object(o) => o.iter().filter(|(k, _)| !SKIP.contains(&k.as_str())).map(|(k, v)| (k.clone(), clean(v))).collect(),
            // A point: the place, the value, the id of the test, is it out of the bound?
            Value::Array(a) if a.len() == 4 && a[0].is_string() && a[2].is_i64() => json!([a[0], a[1], a[3]]),
            Value::Array(a) => a.iter().map(clean).collect(),
            v => v.clone(),
        }
    }
    eq!(clean(&t.json(&format!("/verdicts/{job}/summary/"))), clean(&old["summary"]));
    eq!(clean(&t.json(&format!("/verdicts/?jobs={job}"))[job.to_string()]), clean(&old["verdicts"]));
}

/// Only the format and the version are required, and a later version may add fields
#[test]
fn short_and_long_manifests() {
    let good = include_bytes!("export_alpha21.zip").as_slice();
    let count = |manifest: Value| {
        let t = T::new();
        let done = import(&t, &change(good, "manifest.json", |_| manifest.clone()), json!({"project": t.project}));
        eq!(done["state"], "done");
        t.count("artifactmetamodel")
    };
    eq!(count(json!({"format": "perftracker-job", "version": 1})), 0);
    let file = json!({"path": "logs/client/0001-k6.log", "part": "client_logs", "uuid": uuid(), "filename": "k6.log", "links": []});
    let nulls = json!({"description": null, "mime": null, "kind": null, "inline": null, "compression": null, "ttl_days": null, "new": 1});
    let parts = json!({"format": "perftracker-job", "version": 1, "parts": ["results", "client_logs"], "metrics": null, "new": {"a": 1}});
    eq!(count(merge(parts.clone(), json!({"files": [merge(file.clone(), nulls)]}))), 1);
    // A file of an unknown kind, or without a valid uuid, is left out
    let odd = [merge(file.clone(), json!({"kind": "virus"})), merge(file, json!({"uuid": "x"}))];
    eq!(count(merge(parts, json!({"files": odd}))), 0);
}

/// The deployment and the configurations are a part of what a job says, so they are in the file
#[test]
fn the_deployment_and_the_configurations_move_too() {
    let (a, b) = (T::new(), T::new());
    let node = uuid();
    let deployment = json!({"name": "database with replicas", "about": "one zone", "components": [
        {"role": "server", "name": "Shop", "uses": ["database"]},
        {"role": "database", "name": "PostgreSQL", "version": "16.4", "mode": "primary_replica", "instances": 3, "nodes": [node]},
    ]});
    let settings = json!([{"name": "shared_buffers", "value": "32768", "unit": "8kB", "default": false, "origin": "configuration file"},
                          {"name": "fsync", "value": "on", "default": true}]);
    let job = a.job(json!({
        "env_nodes": [{"name": "lab-1", "uuid": node, "node_type": "Host"}], "deployment": deployment,
        "configs": [{"component": "database", "name": "PostgreSQL settings", "source": "pg_settings", "node": node, "settings": settings}],
    }));
    let done = import(&b, &export(&a, job, json!({})), json!({}));
    eq!(done["state"], "done");
    let id = done["job"].as_i64().unwrap();
    let (was, now) = (a.json(&format!("/job/{job}")), b.json(&format!("/job/{id}")));
    eq!(now["deployment"], was["deployment"]);
    eq!(now["deployment"]["components"][1]["instances"], 3);
    eq!(
        pick(&now["configs"][0], "component name fingerprint total changed"),
        pick(&was["configs"][0], "component name fingerprint total changed")
    );
    eq!(each(&b.json(&format!("/job/{id}/configs/"))[0]["settings"], "name"), ["shared_buffers", "fsync"]);
}
