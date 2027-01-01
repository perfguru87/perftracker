//! Sends a report to a PerfTracker server as a job
use std::time::Duration;

use anyhow::{Context, Result, bail};
use pt_bench_core::models::Report;
use pt_bench_core::render::perftracker::{self, JobMeta};

use crate::args::BenchArgs;

pub fn meta(args: &BenchArgs) -> JobMeta {
    JobMeta {
        project: args.pt_project.clone(),
        title: args.pt_title.clone(),
        regression_tag: args.pt_regression_tag.clone(),
        cmdline: without_token(std::env::args()),
    }
}

/// The command line of the job. Everybody who sees the job sees it, so it has no token
fn without_token(args: impl Iterator<Item = String>) -> String {
    let hidden = args.scan(false, |hide, arg| {
        let is_value = std::mem::replace(hide, arg == "--token");
        Some(if is_value {
            "***".to_owned()
        } else if arg.starts_with("--token=") {
            "--token=***".to_owned()
        } else {
            arg
        })
    });
    hidden.collect::<Vec<_>>().join(" ")
}

/// Uploads the job, and gives the address of the project
pub fn send(url: &str, args: &BenchArgs, report: &Report) -> Result<String> {
    let url = url.trim_end_matches('/');
    let job = perftracker::job(report, &meta(args));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(60)).build()?;
        let with_token = |request: reqwest::RequestBuilder| match &args.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        let projects = format!("{url}/api/v1.0/0/project/");
        let answer = with_token(http.get(&projects)).send().await.with_context(|| format!("cannot reach PerfTracker at {url}"))?;
        if !answer.status().is_success() {
            bail!("PerfTracker answered {} to {projects}", answer.status());
        }
        let list: serde_json::Value = answer.json().await.with_context(|| format!("{projects} is not a list of projects"))?;
        let names = || list.as_array().into_iter().flatten().filter_map(|p| p["name"].as_str()).collect::<Vec<_>>().join(", ");
        let Some(id) = list.as_array().into_iter().flatten().find(|p| p["name"] == args.pt_project.as_str()).and_then(|p| p["id"].as_i64())
        else {
            bail!("PerfTracker has no project '{}'. It has: {}", args.pt_project, names());
        };
        let answer = with_token(http.post(format!("{url}/api/v1.0/{id}/job/"))).json(&job).send().await?;
        let status = answer.status();
        if !status.is_success() {
            bail!("PerfTracker did not take the job, it answered {status}: {}", answer.text().await.unwrap_or_default());
        }
        Ok(format!("{url}/{id}/job/"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_of_a_job_has_no_token() {
        let line = |args: &[&str]| without_token(args.iter().map(|a| (*a).to_owned()));
        assert_eq!(line(&["pt-bench", "--token", "secret", "-q"]), "pt-bench --token *** -q");
        assert_eq!(line(&["pt-bench", "--token=secret", "--pt-url", "http://pt"]), "pt-bench --token=*** --pt-url http://pt");
        assert_eq!(line(&["pt-bench", "--quick"]), "pt-bench --quick");
    }
}
