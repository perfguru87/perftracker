//! The metrics of `django_prometheus`, with the same names and labels: the dashboards of PerfTracker 0.5 use them
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

const SECONDS: [f64; 16] = [0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1.0, 2.5, 5.0, 7.5, 10.0, 25.0, 50.0, 75.0];
const UNNAMED: &str = "<unnamed view>";
const METHODS: [&str; 9] = ["GET", "HEAD", "POST", "PUT", "DELETE", "TRACE", "OPTIONS", "CONNECT", "PATCH"];

/// 0, 1, 2, 4... 2^29, like `PowersOf(2, 30)`
fn bytes() -> Vec<f64> {
    std::iter::once(0.0).chain((0..30).map(|n| f64::from(1u32 << n))).collect()
}

/// The client of Python writes numbers like Go does: 1.048576e+06. The limits are labels, so their texts must be the same
fn number(value: f64) -> String {
    let text = format!("{value:?}");
    match text.find('.') {
        Some(dot) if value > 0.0 && dot > 6 => {
            let digits = format!("{}.{}{}", &text[..1], &text[1..dot], &text[dot + 1..]);
            format!("{}e+0{}", digits.trim_end_matches(['0', '.']), dot - 1)
        }
        _ => text,
    }
}

struct Histogram {
    limits: Vec<f64>,
    counts: Vec<u64>,
    count: u64,
    sum: f64,
}

impl Histogram {
    fn new(limits: Vec<f64>) -> Self {
        Histogram { counts: vec![0; limits.len()], limits, count: 0, sum: 0.0 }
    }
    fn add(&mut self, value: f64) {
        for (count, limit) in self.counts.iter_mut().zip(&self.limits) {
            *count += u64::from(value <= *limit);
        }
        self.count += 1;
        self.sum += value;
    }
    fn write(&self, out: &mut String, name: &str, labels: &str) {
        let sep = if labels.is_empty() { "" } else { "," };
        for (count, le) in self.counts.iter().zip(&self.limits) {
            _ = writeln!(out, "{name}_bucket{{{labels}{sep}le=\"{}\"}} {count}", number(*le));
        }
        _ = writeln!(out, "{name}_bucket{{{labels}{sep}le=\"+Inf\"}} {}", self.count);
        let labels = if labels.is_empty() { String::new() } else { format!("{{{labels}}}") };
        _ = writeln!(out, "{name}_count{labels} {}\n{name}_sum{labels} {}", self.count, number(self.sum));
    }
}

/// What is known about a request when its answer is ready
pub struct Record<'a> {
    /// Empty: no view has this address
    pub view: &'a str,
    pub method: &'a str,
    pub ajax: bool,
    pub request_bytes: usize,
    pub status: u16,
    /// None: the answer is a stream
    pub response_bytes: Option<usize>,
    /// The class of the exception in Python
    pub exception: Option<&'static str>,
    pub template: Option<&'a str>,
    pub time: Duration,
}

type Counters = BTreeMap<String, u64>;

struct State {
    requests: u64,
    ajax: u64,
    streams: u64,
    latency: Histogram,
    request_bytes: Histogram,
    response_bytes: Histogram,
    /// The keys are the labels
    by_method: Counters,
    by_transport: Counters,
    by_view: Counters,
    by_status: Counters,
    by_status_view: Counters,
    by_charset: Counters,
    by_template: Counters,
    exceptions: Counters,
    exceptions_by_view: Counters,
    latency_by_view: BTreeMap<String, Histogram>,
}

pub struct Metrics(Mutex<State>);

impl Default for Metrics {
    fn default() -> Self {
        Metrics(Mutex::new(State {
            requests: 0,
            ajax: 0,
            streams: 0,
            latency: Histogram::new(SECONDS.into()),
            request_bytes: Histogram::new(bytes()),
            response_bytes: Histogram::new(bytes()),
            by_method: Counters::new(),
            by_transport: Counters::new(),
            by_view: Counters::new(),
            by_status: Counters::new(),
            by_status_view: Counters::new(),
            by_charset: Counters::new(),
            by_template: Counters::new(),
            exceptions: Counters::new(),
            exceptions_by_view: Counters::new(),
            latency_by_view: BTreeMap::new(),
        }))
    }
}

fn add(counters: &mut Counters, labels: String) {
    *counters.entry(labels).or_default() += 1;
}

impl Metrics {
    pub fn add(&self, r: &Record<'_>) {
        let method = if METHODS.contains(&r.method) { r.method } else { "<invalid method>" };
        let view = if r.view.is_empty() { UNNAMED } else { r.view };
        let secs = r.time.as_secs_f64();
        let mut guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let s = &mut *guard;
        s.requests += 1;
        s.ajax += u64::from(r.ajax);
        s.latency.add(secs);
        s.request_bytes.add(r.request_bytes as f64);
        add(&mut s.by_method, format!("method=\"{method}\""));
        add(&mut s.by_transport, "transport=\"http\"".into());
        if !r.view.is_empty() {
            add(&mut s.by_view, format!("method=\"{method}\",transport=\"http\",view=\"{view}\""));
        }
        add(&mut s.by_status, format!("status=\"{}\"", r.status));
        add(&mut s.by_status_view, format!("method=\"{method}\",status=\"{}\",view=\"{view}\"", r.status));
        add(&mut s.by_charset, "charset=\"utf-8\"".into());
        match r.response_bytes {
            Some(size) => s.response_bytes.add(size as f64),
            None => s.streams += 1,
        }
        if let Some(name) = r.template {
            add(&mut s.by_template, format!("templatename=\"{name}\""));
        }
        if let Some(name) = r.exception {
            add(&mut s.exceptions, format!("type=\"{name}\""));
            add(&mut s.exceptions_by_view, format!("view=\"{view}\""));
        }
        s.latency_by_view.entry(format!("method=\"{method}\",view=\"{view}\"")).or_insert_with(|| Histogram::new(SECONDS.into())).add(secs);
    }

    pub fn text(&self) -> String {
        let guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let s = &*guard;
        let mut out = String::new();
        let head = |out: &mut String, name: &str, kind: &str, help: &str| {
            _ = writeln!(out, "# HELP django_http_{name} {help}\n# TYPE django_http_{name} {kind}");
        };
        for (name, value, help) in [
            ("requests_before_middlewares_total", s.requests, "Total count of requests before middlewares run."),
            ("responses_before_middlewares_total", s.requests, "Total count of responses before middlewares run."),
            (
                "requests_unknown_latency_including_middlewares_total",
                0,
                "Count of requests for which the latency was unknown (when computing django_http_requests_latency_including_middlewares_seconds).",
            ),
            ("requests_unknown_latency_total", 0, "Count of requests for which the latency was unknown."),
            ("ajax_requests_total", s.ajax, "Count of AJAX requests."),
            ("responses_streaming_total", s.streams, "Count of streaming responses."),
        ] {
            head(&mut out, name, "counter", help);
            _ = writeln!(out, "django_http_{name} {value}");
        }
        for (name, counters, help) in [
            ("requests_total_by_method_total", &s.by_method, "Count of requests by method."),
            ("requests_total_by_transport_total", &s.by_transport, "Count of requests by transport."),
            ("requests_total_by_view_transport_method_total", &s.by_view, "Count of requests by view, transport, method."),
            ("responses_total_by_status_total", &s.by_status, "Count of responses by status."),
            ("responses_total_by_status_view_method_total", &s.by_status_view, "Count of responses by status, view, method."),
            ("responses_total_by_charset_total", &s.by_charset, "Count of responses by charset."),
            ("responses_total_by_templatename_total", &s.by_template, "Count of responses by template name."),
            ("exceptions_total_by_type_total", &s.exceptions, "Count of exceptions by object type."),
            ("exceptions_total_by_view_total", &s.exceptions_by_view, "Count of exceptions by view."),
        ] {
            if counters.is_empty() {
                continue; // like the client of Python
            }
            head(&mut out, name, "counter", help);
            for (labels, count) in counters {
                _ = writeln!(out, "django_http_{name}{{{labels}}} {count}");
            }
        }
        for (name, histogram, help) in [
            (
                "requests_latency_including_middlewares_seconds",
                &s.latency,
                "Histogram of requests processing time (including middleware processing time).",
            ),
            ("requests_body_total_bytes", &s.request_bytes, "Histogram of requests by body size."),
            ("responses_body_total_bytes", &s.response_bytes, "Histogram of responses by body size."),
        ] {
            head(&mut out, name, "histogram", help);
            histogram.write(&mut out, &format!("django_http_{name}"), "");
        }
        let name = "requests_latency_seconds_by_view_method";
        head(&mut out, name, "histogram", "Histogram of request processing time labelled by view.");
        for (labels, histogram) in &s.latency_by_view {
            histogram.write(&mut out, &format!("django_http_{name}"), labels);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        for (value, text) in
            [(0.0, "0.0"), (0.025, "0.025"), (524_288.0, "524288.0"), (1_048_576.0, "1.048576e+06"), (536_870_912.0, "5.36870912e+08")]
        {
            assert_eq!(number(value), text);
        }
    }
}
