use std::sync::Arc;

use pt_bench_core::models::{Catalog, Environment, NoiseReport, NoiseRequest, Run, RunSpec, VersionInfo};
use pt_bench_sdk::{PtBenchClient, PtBenchError};

use crate::service::Service;

/// The client for the other gears of the server: the same API as REST has, without the network
pub struct LocalClient(pub Arc<Service>);

/// The name of the caller in the log, when another gear calls
const GEAR: &str = "a gear";

#[async_trait::async_trait]
impl PtBenchClient for LocalClient {
    async fn version(&self) -> Result<VersionInfo, PtBenchError> {
        Ok(Service::version())
    }

    async fn catalog(&self) -> Result<Catalog, PtBenchError> {
        Ok(Service::catalog())
    }

    async fn environment(&self) -> Result<Environment, PtBenchError> {
        self.0.environment().await
    }

    async fn listen(&self, request: NoiseRequest) -> Result<NoiseReport, PtBenchError> {
        self.0.listen(request.seconds).await
    }

    async fn start_run(&self, spec: RunSpec) -> Result<Run, PtBenchError> {
        self.0.start(spec, GEAR)
    }

    async fn list_runs(&self) -> Result<Vec<Run>, PtBenchError> {
        Ok(self.0.list())
    }

    async fn get_run(&self, id: &str) -> Result<Run, PtBenchError> {
        self.0.get(id)
    }

    async fn cancel_run(&self, id: &str) -> Result<Run, PtBenchError> {
        self.0.cancel(id, GEAR)
    }

    async fn report_text(&self, id: &str) -> Result<String, PtBenchError> {
        self.0.report_text(id)
    }
}
