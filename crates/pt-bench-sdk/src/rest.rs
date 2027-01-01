use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api::PtBenchClient;
use crate::error::PtBenchError;
use crate::models::{Catalog, Environment, NoiseReport, NoiseRequest, Run, RunSpec, VersionInfo};
use crate::paths;

/// The longest time that the server listens to the noise, plus a reserve
const TIMEOUT: Duration = Duration::from_secs(120);

/// The client of the REST API of a server with the gear `pt-bench`
#[derive(Debug, Clone)]
pub struct RestClient {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
}

impl RestClient {
    /// `base` is the address of the server, like `http://bench-host:8000`
    pub fn new(base: &str, token: Option<String>) -> Result<Self, PtBenchError> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build().map_err(|e| PtBenchError::Transport(e.to_string()))?;
        Ok(Self { http, base: base.trim_end_matches('/').to_owned(), token: token.filter(|t| !t.is_empty()) })
    }

    async fn send<B: Serialize + Sync>(&self, method: Method, path: &str, body: Option<&B>) -> Result<String, PtBenchError> {
        let url = format!("{}{path}", self.base);
        let mut request = self.http.request(method, &url);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let answer = request.send().await.map_err(|e| PtBenchError::Transport(format!("{url}: {}", chain(&e))))?;
        let status = answer.status();
        let text = answer.text().await.map_err(|e| PtBenchError::Transport(format!("{url}: {}", chain(&e))))?;
        if status.is_success() { Ok(text) } else { Err(error_of(status, &text)) }
    }

    async fn call<T: DeserializeOwned, B: Serialize + Sync>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, PtBenchError> {
        let text = self.send(method, path, body).await?;
        serde_json::from_str(&text).map_err(|e| PtBenchError::Transport(format!("{path}: the answer is not understood: {e}")))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, PtBenchError> {
        self.call(Method::GET, path, None::<&()>).await
    }
}

/// An error of reqwest hides its reason in the sources
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(e) = source {
        text = format!("{text}: {e}");
        source = e.source();
    }
    text
}

/// The servers answer with a problem of RFC 9457. What exactly is wrong is in the violations of its context
fn error_of(status: StatusCode, body: &str) -> PtBenchError {
    let problem: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let violations =
        ["field_violations", "quota_violations", "precondition_violations"].iter().filter_map(|kind| problem["context"][kind].as_array());
    let reasons: Vec<&str> = violations.flatten().filter_map(|violation| violation["description"].as_str()).collect();
    let said = ["detail", "title"].iter().find_map(|key| problem[*key].as_str().filter(|text| !text.is_empty()));
    let text = match (reasons.is_empty(), said) {
        (false, _) => reasons.join("; "),
        (true, Some(text)) => text.to_owned(),
        (true, None) => "the server gives no reason".to_owned(),
    };
    match status {
        StatusCode::NOT_FOUND => PtBenchError::NotFound(text),
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => PtBenchError::Invalid(text),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::CONFLICT => PtBenchError::Busy(text),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => PtBenchError::Denied(format!("{text} ({status})")),
        _ => PtBenchError::Internal(format!("{text} ({status})")),
    }
}

#[async_trait::async_trait]
impl PtBenchClient for RestClient {
    async fn version(&self) -> Result<VersionInfo, PtBenchError> {
        self.get(paths::VERSION).await
    }

    async fn catalog(&self) -> Result<Catalog, PtBenchError> {
        self.get(paths::CATALOG).await
    }

    async fn environment(&self) -> Result<Environment, PtBenchError> {
        self.get(paths::ENVIRONMENT).await
    }

    async fn listen(&self, request: NoiseRequest) -> Result<NoiseReport, PtBenchError> {
        self.call(Method::POST, paths::NOISE, Some(&request)).await
    }

    async fn start_run(&self, spec: RunSpec) -> Result<Run, PtBenchError> {
        self.call(Method::POST, paths::RUNS, Some(&spec)).await
    }

    async fn list_runs(&self) -> Result<Vec<Run>, PtBenchError> {
        self.get(paths::RUNS).await
    }

    async fn get_run(&self, id: &str) -> Result<Run, PtBenchError> {
        self.get(&paths::run(id)).await
    }

    async fn cancel_run(&self, id: &str) -> Result<Run, PtBenchError> {
        self.call(Method::POST, &paths::run_cancel(id), None::<&()>).await
    }

    async fn report_text(&self, id: &str) -> Result<String, PtBenchError> {
        self.send(Method::GET, &paths::run_report(id), None::<&()>).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_becomes_an_error() {
        let body = r#"{"title": "Not Found", "detail": "No run with id: 1", "status": 404}"#;
        assert_eq!(error_of(StatusCode::NOT_FOUND, body), PtBenchError::NotFound("No run with id: 1".into()));
        assert_eq!(error_of(StatusCode::UNAUTHORIZED, ""), PtBenchError::Denied("the server gives no reason (401 Unauthorized)".into()));
        assert!(matches!(error_of(StatusCode::TOO_MANY_REQUESTS, "{}"), PtBenchError::Busy(_)));
        let body = r#"{"detail": "Request validation failed", "context": {"field_violations": [{"field": "request", "description": "'seconds' is too large"}]}}"#;
        assert_eq!(error_of(StatusCode::BAD_REQUEST, body), PtBenchError::Invalid("'seconds' is too large".into()));
    }
}
