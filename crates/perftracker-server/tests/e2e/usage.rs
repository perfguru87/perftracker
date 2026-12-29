//! /job/<id>/usage/: the load of the environment of a job, which the server reads from the metrics
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use crate::common::*;

const BEGIN: i64 = 1_714_471_200;

/// A server like VictoriaMetrics: it remembers the queries, and answers with these series
struct Metrics {
    url: String,
    asked: Arc<Mutex<Vec<Value>>>,
}

fn decode(text: &str) -> String {
    let (mut bytes, mut rest) = (vec![], text.as_bytes());
    while let Some((&byte, tail)) = rest.split_first() {
        let hex = tail.get(..2).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).filter(|_| byte == b'%');
        bytes.push(hex.unwrap_or(if byte == b'+' { b' ' } else { byte }));
        rest = if hex.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8(bytes).unwrap()
}

impl Metrics {
    /// `series` is {name of a container, or "" for a query without names: [[time, value], ...]}
    fn new(series: Value) -> Metrics {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, mut head, mut size) = (BufReader::new(stream.unwrap()), vec![], 0);
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head.push(line);
                }
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let mut form: Value = body.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), decode(v))).collect();
                form["path"] = json!(head[0].split(' ').nth(1));
                let named = form["query"].as_str().unwrap().contains("by (name)");
                let result: Vec<Value> = series
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(name, _)| named != name.is_empty())
                    .map(|(name, values)| json!({"metric": if named { json!({"name": name}) } else { json!({}) }, "values": values}))
                    .collect();
                seen.lock().unwrap().push(form);
                let answer = json!({"status": "success", "data": {"resultType": "matrix", "result": result}}).to_string();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                stream.get_mut().write_all((head + &answer).as_bytes()).unwrap();
            }
        });
        Metrics { url, asked }
    }
    fn asked(&self) -> Vec<Value> {
        self.asked.lock().unwrap().clone()
    }
}

/// Uploads a job of 10 minutes with a container in a virtual machine, and returns its id and its usage
fn usage(t: &T, fields: Value) -> (i64, Value) {
    let container = json!({"name": "perf_server", "uuid": uuid(), "node_type": "Docker container", "cpus": 2});
    let nodes = json!([{"name": "vm", "uuid": uuid(), "node_type": "Docker VM", "children": [container]}]);
    let job = json!({"env_nodes": nodes, "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T10:10:00+00:00"});
    let id = t.job(merge(job, fields));
    (id, t.json(&format!("/job/{id}/usage/")))
}

#[test]
fn series() {
    let metrics = Metrics::new(json!({
        "perf_server": [[BEGIN, "0.5"], [BEGIN + 10, "1.23456"], [BEGIN + 600, "NaN"]],
        "perftracker_db": [[BEGIN, "3"]],
        "": [[BEGIN + 5, "7"]],
    }));
    let t = T::with(&[("metrics_url", &metrics.url)]);
    let (_, usage) = usage(&t, json!({"links": {"Grafana": "http://grafana/d/perf-run?var-run=r1&from=1&to=2"}}));
    eq!(pick(&usage, "begin end step"), [BEGIN, BEGIN + 600, 5]);
    eq!(usage.get("message"), null);
    // A value for each step, the gaps are null. A container that is not a node of the job is not returned
    eq!(usage["nodes"].as_object().unwrap().keys().collect::<Vec<_>>(), ["perf_server"]);
    let node = usage["nodes"]["perf_server"].as_object().unwrap();
    eq!(node.keys().collect::<Vec<_>>(), ["cpu", "ram", "rd", "wr", "rdb", "wrb", "rx", "tx", "thr"]);
    let cpu = node["cpu"].as_array().unwrap();
    eq!((cpu.len(), &cpu[..3], &cpu[120]), [json!(121), json!([0.5, null, 1.235]), json!(null)]);
    eq!(usage["vm"]["cpu"].as_array().unwrap()[..2], [null, 7.0]);
    eq!(usage["host"]["ram"][1], 7.0);
    eq!(pick(&usage["vm"], "cpu ram"), [usage["host"]["cpu"], usage["host"]["ram"]]);
    // The disk of the virtual machine and of the host, and the requests of the tests to the API
    eq!([&usage["vm"]["wr"][1], &usage["host"]["rd"][1]], [7.0, 7.0]);
    eq!(usage["api"]["req"].as_array().unwrap()[..3], [null, 7.0, null]);
    eq!(usage["api"]["err"].as_array().unwrap()[..3], [null, 7.0, null]);
    eq!(usage["api"].get("log"), null); // the job has no server log
    // The run is the one of the links to Grafana
    let asked = metrics.asked();
    eq!(asked.len(), 19);
    let errors = r#"sum(increase_pure(k6_http_reqs{run="r1",status=~"5.."}[5s])) / 5"#;
    assert!(asked.iter().any(|q| q["query"] == errors), "{asked:?}");
    for query in &asked {
        eq!(pick(query, "path start end step"), ["/api/v1/query_range", BEGIN.to_string(), (BEGIN + 600).to_string(), "5"]);
        assert!(query["query"].as_str().unwrap().contains(r#"{run="r1""#), "{query}");
    }
}

#[test]
fn run_of_a_job_without_links() {
    let metrics = Metrics::new(json!({}));
    let t = T::with(&[("metrics_url", &metrics.url)]);
    let (id, usage) = usage(&t, json!({}));
    let run = format!(r#"{{run="{}""#, &t.uuid_of("jobmodel", id)[..8]);
    assert!(metrics.asked().iter().all(|q| q["query"].as_str().unwrap().contains(&run)), "{run}");
    eq!(pick(&usage, "nodes vm host api"), [{}, {}, {}, {}]);
    eq!(usage.get("message"), null);
}

#[test]
fn unsafe_run_and_a_job_without_time() {
    let metrics = Metrics::new(json!({}));
    let t = T::with(&[("metrics_url", &metrics.url)]);
    let (_, unsafe_run) = usage(&t, json!({"links": {"Grafana": "http://grafana/d/perf-run?var-run=r1\"} or up{x=\""}}));
    eq!(pick(&unsafe_run, "nodes message"), [{}, "The job has no metrics"]);
    let (_, no_time) = usage(&t, json!({"end": "2024-04-30T10:00:00+00:00"}));
    eq!(pick(&no_time, "begin end step message"), [BEGIN, BEGIN, 1, "The job has no metrics"]);
    eq!(metrics.asked(), []);
}

#[test]
fn metrics_are_down() {
    // Nothing listens on the port of a closed socket
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let t = T::with(&[("metrics_url", &format!("http://127.0.0.1:{port}"))]);
    eq!(pick(&usage(&t, json!({})).1, "nodes vm host message"), [{}, {}, {}, "The metrics are not available"]);
    t.wait_log("can't read the metrics of the job");
}

#[test]
fn no_metrics_server_and_no_job() {
    let t = T::new();
    eq!(pick(&usage(&t, json!({})).1, "nodes message"), [{}, "The server has no address of the metrics"]);
    t.get("/job/12345/usage/").is(404);
}

#[test]
fn load_during_tests() {
    let metrics = Metrics::new(json!({"perf_server": [[BEGIN + 41, "0.5"]], "": [[BEGIN + 41, "7"]]}));
    let t = T::with(&[("metrics_url", &metrics.url)]);
    let test = |n: i64| {
        let time = |s: i64| format!("2024-04-30T10:00:{s:02}+00:00");
        json!({"uuid": uuid(), "seq_num": n, "tag": format!("test {n}"), "group": "g", "scores": [1], "begin": time(n * 10), "end": time(n * 10 + 10)})
    };
    let (id, _) = usage(&t, json!({"tests": [test(1), test(3)]}));
    let ids: Vec<i64> = t.json(&format!("/job/{id}/log/"))["tests"].as_array().unwrap().iter().map(|t| t["id"].as_i64().unwrap()).collect();
    let (first, last) = (*ids.iter().min().unwrap(), *ids.iter().max().unwrap());
    let before = metrics.asked().len();
    let load = t.json(&format!("/job/{id}/usage/?tests={last},{first},99999"));
    // In the order of the request, without the tests of other jobs. The fake server has a value only for the time of the last test
    eq!(load["tests"], [last, first]);
    eq!(load["nodes"]["perf_server"]["cpu"], [0.5, null]);
    eq!(pick(&load["vm"], "cpu ram"), [[7.0, null], [7.0, null]]);
    eq!(load["api"]["err"], [7.0, null]);
    let asked = metrics.asked();
    // One point at the end of the test, for all its time
    eq!(asked.len(), before + 38);
    let end = json!((BEGIN + 41).to_string());
    let last = asked[before..].iter().find(|q| q["end"] == end).unwrap();
    eq!(pick(last, "start step"), [end, "11"]);
    t.get(&format!("/job/{id}/usage/?tests=x")).is(400);
}
