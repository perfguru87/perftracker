//! The metrics of a run in `VictoriaMetrics`: how much there is of them, and how they move to another server.
//!
//! All metrics of a run have the label `run`. The native format keeps every sample as it is
use std::time::Duration;

use bytes::Bytes;
use http::header;
use tokio::sync::mpsc;

use crate::app::App;
use crate::usage::HTTP;

const QUERY: Duration = Duration::from_secs(60);
const MOVE: Duration = Duration::from_secs(4 * 3600);
/// A suite can end its last metrics a bit later than its last test
const MARGIN: i64 = 3600;
/// The samples of a long run are counted only in some places
const PLACES: i64 = 8;
const PLACE: i64 = 300;
const MAX_DAYS: usize = 10;

type Done<T> = Result<T, String>;

/// A run and its time, in seconds
#[derive(Debug, Clone)]
pub struct Run {
    pub name: String,
    pub begin: i64,
    pub end: i64,
}

/// About how many samples and series a run has
#[derive(Debug, Clone, Copy, Default)]
pub struct Amount {
    pub samples: f64,
    pub series: f64,
}

impl Amount {
    /// In a zip file. The numbers are from runs of 3 minutes, half an hour and 3 hours
    pub fn packed(self) -> u64 {
        (0.95 * self.samples + 22.0 * self.series) as u64
    }
    /// In the native format
    pub fn native(self) -> u64 {
        (0.9 * self.samples + 305.0 * self.series) as u64
    }
}

impl Run {
    fn days(&self) -> std::ops::RangeInclusive<i64> {
        self.begin / 86400..=self.end / 86400
    }
    fn matcher(&self) -> String {
        format!("{{run=\"{}\"}}", self.name) // the name is checked by usage::run_of()
    }
}

fn explain(e: reqwest::Error) -> String {
    format!("VictoriaMetrics does not answer: {:#}", anyhow::Error::new(e.without_url()))
}

async fn send(app: &App, path: &str, form: &[(&str, String)], timeout: Duration) -> Done<reqwest::Response> {
    let body = form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    let request = HTTP
        .post(format!("{}{path}", app.config.metrics_url.trim_end_matches('/')))
        .timeout(timeout)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body);
    check(request.send().await.map_err(explain)?).await
}

async fn check(answer: reqwest::Response) -> Done<reqwest::Response> {
    let status = answer.status();
    if status.is_success() {
        return Ok(answer);
    }
    let text = answer.text().await.unwrap_or_default();
    Err(format!("VictoriaMetrics has answered {}: {}", status.as_u16(), crate::py::cut(text.trim(), 300)))
}

async fn json(app: &App, path: &str, form: &[(&str, String)]) -> Done<serde_json::Value> {
    let answer = send(app, path, form, QUERY).await?.bytes().await.map_err(explain)?;
    serde_json::from_slice(&answer).map_err(|e| format!("VictoriaMetrics has sent something else: {e}"))
}

pub async fn amount(app: &App, run: &Run) -> Done<Amount> {
    let length = run.end - run.begin;
    let (places, window): (Vec<i64>, i64) = if length <= PLACES * PLACE {
        (vec![run.end + 60], length + 120)
    } else {
        ((0..PLACES).map(|n| run.begin + length * (2 * n + 1) / (2 * PLACES) + PLACE / 2).collect(), PLACE)
    };
    let mut samples = 0.0;
    for time in &places {
        let query = format!("sum(count_over_time({}[{window}s]))", run.matcher());
        let found = json(app, "/api/v1/query", &[("query", query), ("time", time.to_string())]).await?;
        samples += found["data"]["result"][0]["value"][1].as_str().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    }
    if places.len() > 1 {
        samples *= length as f64 / (PLACES * PLACE) as f64;
    }
    let mut series = 0.0;
    for day in run.days().take(MAX_DAYS) {
        series += series_of(app, run, day).await?;
    }
    Ok(Amount { samples, series })
}

/// How many series the run has on this day. It comes from the index, so it is fast
async fn series_of(app: &App, run: &Run, day: i64) -> Done<f64> {
    let date = chrono::DateTime::from_timestamp(day * 86400, 0).unwrap_or_default().format("%Y-%m-%d").to_string();
    let found = json(app, "/api/v1/status/tsdb", &[("match[]", run.matcher()), ("date", date), ("topN", "1".into())]).await?;
    Ok(found["data"]["totalSeries"].as_f64().unwrap_or(0.0))
}

/// Are there any metrics of the run at this time?
pub async fn has(app: &App, run: &Run) -> Done<bool> {
    // The newest days first: the older ones can be out of the retention period
    for day in run.days().rev().take(MAX_DAYS) {
        if series_of(app, run, day).await? > 0.0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The metrics of the run in the native format, in pieces
pub async fn export(app: &App, run: &Run) -> Done<reqwest::Response> {
    let form = [("match[]", run.matcher()), ("start", (run.begin - MARGIN).to_string()), ("end", (run.end + MARGIN).to_string())];
    send(app, "/api/v1/export/native", &form, MOVE).await
}

/// Every series gets the label of this run, so a wrong file can't change the metrics of another one
pub async fn import(app: &App, run: &Run, pieces: mpsc::Receiver<std::io::Result<Bytes>>) -> Done<()> {
    let label = form_urlencoded::Serializer::new(String::new()).append_pair("extra_label", &format!("run={}", run.name)).finish();
    let url = format!("{}/api/v1/import/native?{label}", app.config.metrics_url.trim_end_matches('/'));
    let body = reqwest::Body::wrap_stream(tokio_stream::wrappers::ReceiverStream::new(pieces));
    check(HTTP.post(url).timeout(MOVE).body(body).send().await.map_err(explain)?).await?;
    // The new metrics are in the past. Without this the charts could stay empty for some time
    for path in ["/internal/force_flush", "/internal/resetRollupResultCache"] {
        if let Err(e) = send(app, path, &[], QUERY).await {
            tracing::info!("{path}: {e}");
        }
    }
    Ok(())
}
