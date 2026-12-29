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
use crate::server_log::LogErrors;
use crate::{env_node, grafana, job, py, test};

/// A chart of the page is about this wide, in pixels
const POINTS: i64 = 120;
const TIMEOUT: Duration = Duration::from_secs(5);
/// The load during so many tests can be asked with one request, and is read at the same time
pub const MAX_TESTS: usize = 60;
const AT_ONCE: usize = 6;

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
const VM: [(&str, &str); 4] = [
    ("cpu", r#"sum(rate(node_cpu_seconds_total{%s,mode!~"idle|iowait"}))"#),
    ("ram", "sum(node_memory_MemTotal_bytes{%s}) - sum(node_memory_MemAvailable_bytes{%s})"),
    ("rd", "sum(rate(node_disk_reads_completed_total{%s}))"),
    ("wr", "sum(rate(node_disk_writes_completed_total{%s}))"),
];
/// The computer, by the test suite itself
const HOST: [(&str, &str); 4] = [
    ("cpu", r#"sum(rate(perf_host_cpu_seconds_total{%s,mode=~"user|system"}))"#),
    ("ram", "sum(perf_host_memory_used_bytes{%s})"),
    ("rd", r#"sum(rate(perf_host_disk_requests_total{%s,direction="read"}))"#),
    ("wr", r#"sum(rate(perf_host_disk_requests_total{%s,direction="written"}))"#),
];
/// The requests of the tests to the API of the tested product, per second, by the load tool: k6 sends them. A short test
/// is over before its first sample, so its counter appears with its last value. `rate()` can't see this growth, and
/// `increase_pure()` counts it from zero
const API: [(&str, &str); 2] = [
    ("req", "sum(increase_pure(k6_http_reqs{%s}[$step])) / $step"),
    ("err", r#"sum(increase_pure(k6_http_reqs{%s,status=~"5.."}[$step])) / $step"#),
];

static SAFE_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.:-]{1,64}$").unwrap());
pub static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| reqwest::Client::builder().timeout(TIMEOUT).build().unwrap_or_default());

/// The value of the label `run` of the metrics of the job: it is in the links to Grafana, or the start of the uuid
pub fn run_of(job: &Model) -> Option<String> {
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

/// The requests without an error are known: there is no series of the errors until the first one
fn no_errors(api: &mut Dict) {
    let Some(J::List(requests)) = api.get("req") else { return };
    let errors = match api.get("err") {
        Some(J::List(errors)) => errors.clone(),
        _ => vec![J::Null; requests.len()],
    };
    let zero = |(r, e): (&J, J)| if e.is_null() && !r.is_null() { J::Int(0) } else { e };
    let errors: Vec<J> = requests.iter().zip(errors).map(zero).collect();
    api.set("err", errors);
}

/// The series of all queries: nodes {name: {cpu, ram, ...}}, vm {cpu, ram, rd, wr}, host {the same}, api {req, err}
async fn read(url: &str, run: &str, names: &HashSet<String>, begin: i64, end: i64, step: i64) -> Result<[Dict; 4], String> {
    let label = format!("run=\"{run}\"");
    let all = CONTAINERS.iter().chain(&VM).chain(&HOST).chain(&API);
    let text = |q: &str| q.replace("%s", &label).replace("[$step]", &format!("[{step}s]")).replace("$step", &step.to_string());
    let asked = all.map(|(_, q)| text(q)).map(|q| async move { query(url, &q, begin, end, step).await });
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
    let (vm, host, mut api) = (total(&VM), total(&HOST), total(&API));
    no_errors(&mut api);
    Ok([Dict(nodes.into_iter().map(|(name, series)| (name, series.into())).collect()), vm, host, api])
}

/// The number of the errors in the server logs of the job in each step, None if the job has no log
async fn log_errors<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model, begin: i64, end: i64, step: i64) -> Res<Option<J>> {
    let errors = LogErrors::load(app, q, std::iter::once(job)).await?;
    let Some(logs) = errors.times(job) else { return Ok(None) };
    let mut counts = vec![0_i64; ((end - begin) / step + 1) as usize];
    for time in logs.iter().flatten() {
        // Milliseconds, the step of an error is the one of its second and its part
        let n = (*time - begin * 1000).div_euclid(step * 1000);
        if let Some(count) = usize::try_from(n).ok().and_then(|n| counts.get_mut(n)) {
            *count += 1;
        }
    }
    Ok(Some(J::from(counts)))
}

/// Lists of one value for each test become lists with a value for each of the tests: `parts` is in the order of the tests
fn joined(parts: &[Dict]) -> Dict {
    let mut ret = Dict::default();
    for key in parts.iter().flat_map(|p| p.0.iter().map(|(key, _)| key)) {
        if ret.get(key).is_some() {
            continue;
        }
        let first = |part: &Dict| match part.get(key) {
            Some(J::List(values)) => values.first().cloned().unwrap_or(J::Null),
            _ => J::Null,
        };
        ret.set(key, J::List(parts.iter().map(first).collect()));
    }
    ret
}

/// The load during some tests of the job, and not over its time: {tests: [ids], nodes, vm, host, api} as in `job_usage`,
/// but the series have one value for each test, the average of its time. The memory is the one at the end of the test
pub async fn tests_usage<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model, ids: &[i64]) -> Res<J> {
    let ids: Vec<i32> = ids.iter().filter_map(|id| i32::try_from(*id).ok()).collect();
    let mut found = test::by_ids(q, job.id, &ids).await?;
    found.retain(|t| t.begin.is_some() && t.end > t.begin);
    found.sort_by_key(|t| ids.iter().position(|id| *id == t.id));
    let mut ret = Dict::default();
    ret.set("tests", J::from(found.iter().map(|t| i64::from(t.id)).collect::<Vec<_>>()));
    let url = &app.config.metrics_url;
    let mut parts: Vec<[Dict; 4]> = vec![];
    if let Some(run) = run_of(job).filter(|_| !url.is_empty()) {
        let nodes = env_node::of_jobs(q, &[job.id], false).await?.remove(&job.id).unwrap_or_default();
        let names: HashSet<String> = nodes.into_iter().map(|n| n.name).collect();
        // One point at the end of a test, and its step is the time of the test: `rate()` then covers exactly this time
        let times = found.iter().filter_map(|t| Some((t.begin?.timestamp(), t.end?.timestamp() + 1)));
        let times: Vec<(i64, i64)> = times.map(|(begin, end)| (end, end - begin)).collect();
        for some in times.chunks(AT_ONCE) {
            match futures_util::future::try_join_all(some.iter().map(|(end, step)| read(url, &run, &names, *end, *end, *step))).await {
                Ok(more) => parts.extend(more),
                Err(e) => {
                    tracing::warn!(job = job.id, url, "can't read the metrics of the tests: {e}");
                    ret.set("message", "The metrics are not available");
                    parts.clear();
                    break;
                }
            }
        }
    } else {
        ret.set("message", "The job has no metrics");
    }
    let of = |n: usize| parts.iter().map(|p| p[n].clone()).collect::<Vec<_>>();
    // A node can be missing in some of the tests, then it has no values there
    let mut nodes = Dict::default();
    for (name, _) in of(0).iter().flat_map(|p| p.0.iter()) {
        if nodes.get(name).is_none() {
            let one = |p: &Dict| if let Some(J::Dict(node)) = p.get(name) { node.clone() } else { Dict::default() };
            nodes.set(name, joined(&of(0).iter().map(one).collect::<Vec<_>>()));
        }
    }
    ret.set("nodes", nodes);
    for (key, n) in [("vm", 1), ("host", 2), ("api", 3)] {
        ret.set(key, joined(&of(n)));
    }
    Ok(J::Dict(ret))
}

/// {begin, end, step: seconds, nodes: {name: {cpu, ram, ...}}, vm: {cpu, ram, rd, wr}, host: {the same},
/// api: {req, err, log}}, the series are lists with a value for each step. Without the metrics there are no nodes, and
/// `message` says why.
///
/// api: the requests of the tests per second, the ones with an answer 5xx per second, and the number of the errors
/// in the server log during each step. `log` comes from the log of the job, so it does not need the metrics
pub async fn job_usage<R: DBRunner>(app: &App, q: Q<'_, R>, job: &Model) -> Res<J> {
    let live = job::BEGUN.contains(&job::status(job).name.as_str());
    let begin = job.begin.map_or(0, |t| t.timestamp());
    let end = if live { Some(py::now()) } else { job.end }.map_or(begin, |t| t.timestamp());
    let step = ((end - begin + POINTS - 1) / POINTS).max(1);
    let log = if end > begin && job.begin.is_some() { log_errors(app, q, job, begin, end, step).await? } else { None };
    let answer = |[nodes, vm, host, mut api]: [Dict; 4], message: Option<&str>| {
        if let Some(log) = log.clone() {
            api.set("log", log);
        }
        let mut ret = Dict::default();
        for (key, value) in [("begin", begin.into()), ("end", end.into()), ("step", J::from(step))] {
            ret.set(key, value);
        }
        for (key, value) in [("nodes", nodes), ("vm", vm), ("host", host), ("api", api)] {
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
    fn requests_without_errors() {
        let mut api = Dict::default();
        api.set("req", J::from(vec![Some(50.0), None, Some(60.0)]));
        no_errors(&mut api);
        assert_eq!(api.get("err"), Some(&J::List(vec![J::Int(0), J::Null, J::Int(0)])));
        api.set("err", J::from(vec![None, None, Some(2.0)]));
        no_errors(&mut api);
        assert_eq!(api.get("err"), Some(&J::List(vec![J::Int(0), J::Null, J::Float(2.0)])));
        let mut none = Dict::default();
        no_errors(&mut none);
        assert_eq!(none, Dict::default());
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
