use crate::error::PtBenchError;
use crate::models::{Catalog, Environment, NoiseReport, NoiseRequest, Run, RunSpec, VersionInfo};

/// The API of pt-bench. It is the same inside of the server and through REST
#[async_trait::async_trait]
pub trait PtBenchClient: Send + Sync {
    async fn version(&self) -> Result<VersionInfo, PtBenchError>;

    /// The targets, their groups and tests
    async fn catalog(&self) -> Result<Catalog, PtBenchError>;

    /// Where the tests would run
    async fn environment(&self) -> Result<Environment, PtBenchError>;

    /// Listens to the background noise, and answers when it is done
    async fn listen(&self, request: NoiseRequest) -> Result<NoiseReport, PtBenchError>;

    /// Starts a run in the background. One run measures at a time, the next ones wait
    async fn start_run(&self, spec: RunSpec) -> Result<Run, PtBenchError>;

    /// The last runs without their reports, the newest first
    async fn list_runs(&self) -> Result<Vec<Run>, PtBenchError>;

    /// A run, with its report when it is finished
    async fn get_run(&self, id: &str) -> Result<Run, PtBenchError>;

    /// Stops a run that waits or runs. A run that has ended stays as it is
    async fn cancel_run(&self, id: &str) -> Result<Run, PtBenchError>;

    /// The report of a finished run as a text
    async fn report_text(&self, id: &str) -> Result<String, PtBenchError>;
}
