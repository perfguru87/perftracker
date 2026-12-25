//! The load of the environment of a job: CPU, memory, disk and network of each of its nodes while the job ran.
//!
//! A test suite sends the metrics of its containers, of their virtual machine and of the host to VictoriaMetrics, with
//! the label `run`. Grafana shows them in the dashboard 'Performance: environment'. The page of a job shows the same
//! series in its card Environment, next to the limits of the nodes, so they are read from the same place: `metrics_url`
use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use toolkit_db::secure::DBRunner;

use crate::app::App;
use crate::db::Q;
use crate::entity::job::Model;
use crate::error::Res;
use crate::py::{Dict, J};
use crate::{env_node, grafana, job, py};

/// A chart of the page is about this wide, in pixels
const POINTS: i64 = 120;
const TIMEOUT: Duration = Duration::from_secs(5);

/// A series of each container: its name is the label `name`. `rate()` without a window is `MetricsQL`: the window is the
/// step of the chart, but never shorter than the interval between the samples.
///
/// cpu: cores, ram: bytes, rd and wr: requests per second, the next four: bytes per second, thr: the part of the time
/// when the container wanted more CPU than its limit allows
const CONTAINERS: [(&str, &str); 9] = [
    ("cpu", "sum by (name) (rate(container_cpu_usage_seconds_total{%s}))"),
    ("ram", "sum by (name) (container_memory_working_set_bytes{%s})"),
    ("rd", "sum by (name) (rate(container_fs_reads_total{%s}))"),
    ("wr", "sum by (name) (rate(container_fs_writes_total{%s}))"),
    ("rdb", "sum by (name) (rate(container_fs_reads_bytes_total{%s}))"),
    ("wrb", "sum by (name) (rate(container_fs_writes_bytes_total{%s}))"),
    ("rx", "sum by (name) (rate(container_network_receive_bytes_total{%s}))"),
    ("tx", "sum by (name) (rate(container_network_transmit_bytes_total{%s}))"),
    (
        "thr",
        "sum by (name) (rate(container_cpu_cfs_throttled_periods_total{%s})) / sum by (name) (rate(container_cpu_cfs_periods_total{%s}))",
    ),
];
/// The virtual machine of the containers, by `node_exporter` in it
const VM: [(&str, &str); 2] = [
    ("cpu", r#"sum(rate(node_cpu_seconds_total{%s,mode!~"idle|iowait"}))"#),
    ("ram", "sum(node_memory_MemTotal_bytes{%s}) - sum(node_memory_MemAvailable_bytes{%s})"),
];
/// The computer, by the test suite itself
const HOST: [(&str, &str); 2] =
    [("cpu", r#"sum(rate(perf_host_cpu_seconds_total{%s,mode=~"user|system"}))"#), ("ram", "sum(perf_host_memory_used_bytes{%s})")];

static SAFE_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.:-]{1,64}$").unwrap());
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| reqwest::Client::builder().timeout(TIMEOUT).build().unwrap_or_default());

/// The value of the label `run` of the metrics of the job: it is in the links to Grafana, or the start of the uuid
fn run_of(job: &Model) -> Option<String> {
    let run = grafana::run(job).unwrap_or_else(|| py::cut(&job.uuid.to_string(), 8).to_owned());
    SAFE_RUN.is_match(&run).then_some(run)
}

/// `float('%.4g' % value)`
fn short(value: f64) -> f64 {
    format!("{value:.3e}").parse().unwrap_or(value)
}

/// The answer of `query_range` as (name of the container, or "": a value or null for each step)
fn series(answer: &[u8], begin: i64, end: i64, step: i64) -> Option<Vec<(String, J)>> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let count = ((end - begin) / step + 1) as usize;
    let mut ret = vec![];
    for one in answer.get("data")?.get("result")?.as_array()? {
        let mut values = vec![J::Null; count];
        for point in one.get("values")?.as_array()? {
            let time = point.get(0)?.as_f64()?;
            let value: f64 = point.get(1)?.as_str()?.trim().parse().ok()?;
            let n = ((time - begin as f64) / step as f64).round();
            if n >= 0.0 && (n as usize) < count && value.is_finite() {
                values[n as usize] = J::Float(short(value));
            }
        }
        let name = one.get("metric")?.get("name").and_then(|n| n.as_str()).unwrap_or("");
        ret.push((name.to_owned(), J::List(values)));
    }
    Some(ret)
}

async fn query(url: &str, query: &str, begin: i64, end: i64, step: i64) -> Result<Vec<(String, J)>, String> {
    let form = form_urlencoded::Serializer::new(String::new())
        .append_pair("query", query)
        .append_pair("start", &begin.to_string())
        .append_pair("end", &end.to_string())
        .append_pair("step", &step.to_string())
        .finish();
    let request = HTTP
        .post(format!("{}/api/v1/query_range", url.trim_end_matches('/')))
        .header(http::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form);
    let answer = async { request.send().await?.error_for_status()?.bytes().await };
    let answer = answer.await.map_err(|e| format!("{e:#}"))?;
    series(&answer, begin, end, step).ok_or_else(|| "the answer is not the one of query_range".to_owned())
}

/// The series of all queries: nodes {name: {cpu, ram, ...}}, vm {cpu, ram}, host {cpu, ram}
async fn read(url: &str, run: &str, names: &HashSet<String>, begin: i64, end: i64, step: i64) -> Result<[Dict; 3], String> {
    let label = format!("run=\"{run}\"");
    let all = CONTAINERS.iter().chain(&VM).chain(&HOST);
    let asked = all.map(|(_, q)| q.replace("%s", &label)).map(|q| async move { query(url, &q, begin, end, step).await });
    let mut answers = futures_util::future::try_join_all(asked).await?.into_iter();
    let mut nodes: Vec<(String, Dict)> = vec![];
    for ((key, _), answer) in CONTAINERS.iter().zip(&mut answers) {
        for (name, values) in answer.into_iter().filter(|(name, _)| names.contains(name)) {
            let n = nodes.iter().position(|(node, _)| *node == name).unwrap_or_else(|| {
                nodes.push((name, Dict::default()));
                nodes.len() - 1
            });
            nodes[n].1.set(key, values);
        }
    }
    let mut total = |queries: &[(&str, &str)]| {
        let mut ret = Dict::default();
        for ((key, _), answer) in queries.iter().zip(&mut answers) {
            if let Some((_, values)) = answer.into_iter().find(|(name, _)| name.is_empty()) {
                ret.set(key, values);
            }
        }
        ret
    };
    let (vm, host) = (total(&VM), total(&HOST));
    Ok([Dict(nodes.into_iter().map(|(name, series)| (name, series.into())).collect()), vm, host])
}

/// {begin, end, step: seconds, nodes: {name: {cpu, ram, ...}}, vm: {cpu, ram}, host: {cpu, ram}}, the series are lists
/// with a value for each step. Without the metrics there are no nodes, and `message` says why
pub async fn job_usage<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model) -> Res<J> {
    let live = job::status(job).name == job::RUNNING;
    let begin = job.begin.map_or(0, |t| t.timestamp());
    let end = if live { Some(py::now()) } else { job.end }.map_or(begin, |t| t.timestamp());
    let step = ((end - begin + POINTS - 1) / POINTS).max(1);
    let answer = |[nodes, vm, host]: [Dict; 3], message: Option<&str>| {
        let mut ret = Dict::default();
        for (key, value) in [("begin", begin.into()), ("end", end.into()), ("step", J::from(step))] {
            ret.set(key, value);
        }
        for (key, value) in [("nodes", nodes), ("vm", vm), ("host", host)] {
            ret.set(key, value);
        }
        if let Some(message) = message {
            ret.set("message", message);
        }
        Ok(J::Dict(ret))
    };
    let url = &app.config.metrics_url;
    let Some(run) = run_of(job).filter(|_| end > begin && job.begin.is_some()) else {
        return answer(Default::default(), Some("The job has no metrics"));
    };
    if url.is_empty() {
        return answer(Default::default(), Some("The server has no address of the metrics"));
    }
    let nodes = env_node::of_jobs(q, &[job.id], false).await?.remove(&job.id).unwrap_or_default();
    let names: HashSet<String> = nodes.into_iter().map(|n| n.name).collect();
    match read(url, &run, &names, begin, end, step).await {
        Ok(parts) => answer(parts, None),
        Err(e) => {
            tracing::warn!(job = job.id, url, "can't read the metrics of the job: {e}");
            answer(Default::default(), Some("The metrics are not available"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!([short(1.23456), short(0.5), short(123456.0), short(0.000123456), short(0.0)], [1.235, 0.5, 123500.0, 0.0001235, 0.0]);
    }

    #[test]
    fn answer() {
        let text = r#"{"data": {"result": [{"metric": {"name": "db"}, "values": [[100, "1"], [110.2, "2.5"], [130, "NaN"], [900, "3"]]},
                                             {"metric": {}, "values": [[120, "7"]]}]}}"#;
        let expected = vec![
            ("db".to_owned(), J::from(vec![Some(1.0), Some(2.5), None, None])),
            (String::new(), J::from(vec![None, None, Some(7.0), None])),
        ];
        assert_eq!(series(text.as_bytes(), 100, 130, 10), Some(expected));
        assert_eq!(series(br#"{"status": "error"}"#, 100, 130, 10), None);
        assert_eq!(series(b"<html>", 100, 130, 10), None);
    }
}
