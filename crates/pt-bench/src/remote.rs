//! A run on a server, through the REST API of its gear
use std::time::Duration;

use anyhow::{Result, bail};
use pt_bench_core::BenchError;
use pt_bench_core::models::{Report, RunSpec, RunState};
use pt_bench_sdk::PtBenchClient;

use crate::live::View;

/// How often the state of the run is asked
const POLL: Duration = Duration::from_secs(1);

/// Starts the run, waits until it ends, and gives its report
pub fn run(client: &dyn PtBenchClient, spec: RunSpec, view: &View) -> Result<Report> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let mut run = client.start_run(spec).await?;
        view.note(&format!("The run {} has started on the server", run.id));
        let mut shown = String::new();
        while !run.state.is_final() {
            let line = match (&run.state, &run.progress.current) {
                (RunState::Queued, _) => "waits for another run".to_owned(),
                (_, Some(current)) => format!("{} of {}: {current}", run.progress.done, run.progress.total),
                (_, None) => format!("{} of {}", run.progress.done, run.progress.total),
            };
            if line != shown {
                view.note(&format!("  {line}"));
                shown = line;
            }
            tokio::select! {
                () = tokio::time::sleep(POLL) => {}
                // Ctrl-C stops the run on the server too: nobody waits for it anymore
                _ = tokio::signal::ctrl_c() => {
                    client.cancel_run(&run.id).await?;
                    return Err(BenchError::Cancelled.into());
                }
            }
            run = client.get_run(&run.id).await?;
        }
        match (run.state, run.report) {
            (RunState::Finished, Some(report)) => Ok(report),
            (state, _) => {
                bail!("the run {} is {}: {}", run.id, state.as_str(), run.error.unwrap_or_else(|| "the server gives no reason".into()))
            }
        }
    })
}
