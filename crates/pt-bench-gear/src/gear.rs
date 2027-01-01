use std::sync::{Arc, OnceLock};

use pt_bench_sdk::PtBenchClient;
use toolkit::api::OpenApiRegistry;
use toolkit::{Gear, GearCtx, RestApiCapability};

use crate::client::LocalClient;
use crate::config::Config;
use crate::routes;
use crate::service::Service;

/// The benchmark of the environment of the server, through REST and for the other gears
#[toolkit::gear(name = "pt-bench", capabilities = [rest])]
#[derive(Default)]
pub struct PtBench {
    service: OnceLock<Arc<Service>>,
    enabled: OnceLock<bool>,
}

#[async_trait::async_trait]
impl Gear for PtBench {
    async fn init(&self, ctx: &GearCtx) -> anyhow::Result<()> {
        let config: Config = ctx.config_expanded_or_default()?;
        if let Some(dir) = config.work_dir() {
            anyhow::ensure!(dir.is_dir(), "'work_dir' of the gear 'pt-bench' is not a folder: {}", dir.display());
        }
        _ = self.enabled.set(config.enabled);
        let service = Service::new(config);
        self.service.set(service.clone()).map_err(|_| anyhow::anyhow!("the gear is already initialized"))?;
        ctx.client_hub().register::<dyn PtBenchClient>(Arc::new(LocalClient(service.clone())));
        // A server that stops does not measure on
        let stop = ctx.cancellation_token().clone();
        tokio::spawn(async move {
            stop.cancelled().await;
            service.cancel_all();
        });
        Ok(())
    }
}

impl RestApiCapability for PtBench {
    fn register_rest(&self, _ctx: &GearCtx, router: axum::Router, openapi: &dyn OpenApiRegistry) -> anyhow::Result<axum::Router> {
        let service = self.service.get().ok_or_else(|| anyhow::anyhow!("the gear is not initialized"))?;
        if self.enabled.get() == Some(&false) {
            tracing::info!("pt-bench is off in the configuration, it has no routes");
            return Ok(router);
        }
        Ok(routes::register(router, openapi, service.clone()))
    }
}
