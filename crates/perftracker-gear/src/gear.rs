use std::sync::{Arc, OnceLock};

use authn_resolver_sdk::AuthNResolverApi;
use authz_resolver_sdk::pep::PolicyEnforcer;
use sea_orm_migration::MigrationTrait;
use tenant_resolver_sdk::TenantResolverClient;
use toolkit::api::OpenApiRegistry;
use toolkit::{DatabaseCapability, Gear, GearCtx, RestApiCapability};
use toolkit_db::DBProvider;

use crate::app::{App, Config};
use crate::{dbtypes, events, metrics, py, routes, security, templates};

/// The results of performance tests: the API of the test suites, and the pages for people
#[toolkit::gear(name = "perftracker", deps = [authn_resolver, authz_resolver, event_broker, tenant_resolver], capabilities = [db, rest], gts_publication(crates = [crate], entities = crate::gts::publication))]
#[derive(Default)]
pub struct PerfTracker {
    app: OnceLock<Arc<App>>,
}

#[async_trait::async_trait]
impl Gear for PerfTracker {
    async fn init(&self, ctx: &GearCtx) -> anyhow::Result<()> {
        let config: Config = ctx.config_expanded_or_default()?;
        anyhow::ensure!(!config.secret_key.is_empty(), "set 'secret_key' of the gear 'perftracker', it signs the sessions of the users");
        if let Some(problem) = config.ldap.problem() {
            anyhow::bail!("{problem}");
        }
        anyhow::ensure!(config.host_booking().is_some(), "'host_booking' must be true or false, and not '{}'", config.host_booking);
        if let Some(problem) = config.users_problem() {
            anyhow::bail!("{problem}");
        }
        py::set_time_zone(&config.time_zone)?;
        let display_name_re = match &config.env_node_display_name_re {
            Some((re, replacement)) => Some((regex::Regex::new(re)?, replacement.clone())),
            None => None,
        };
        let db = ctx.db_required()?.db();
        dbtypes::set_sqlite(db.backend() == sea_orm::DbBackend::Sqlite);
        let hub = ctx.client_hub();
        let app = App {
            db: DBProvider::new(db),
            enforcer: PolicyEnforcer::from_hub(hub.clone()),
            authn: hub.get::<dyn AuthNResolverApi>()?,
            tenants: hub.get::<dyn TenantResolverClient>()?,
            known_tenants: Default::default(),
            display_name_re,
            allowed_hosts: security::list(&config.allowed_hosts),
            trusted_origins: security::list(&config.csrf_trusted_origins),
            metrics: metrics::Metrics::default(),
            templates: templates::Templates::new()?,
            regressions: Default::default(),
            suites: Default::default(),
            grafana: Default::default(),
            next_gc: Default::default(),
            bodies: Default::default(),
            transfers: Default::default(),
            logins: Default::default(),
            contact: Default::default(),
            events: events::Events::new(hub.clone()),
            config,
        };
        self.app.set(Arc::new(app)).map_err(|_| anyhow::anyhow!("the gear is already initialized"))
    }
}

impl DatabaseCapability for PerfTracker {
    /// `migrations.rs` has them, and they are applied before the server starts: see there why
    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        vec![]
    }
}

impl RestApiCapability for PerfTracker {
    fn register_rest(&self, ctx: &GearCtx, router: axum::Router, openapi: &dyn OpenApiRegistry) -> anyhow::Result<axum::Router> {
        let app = self.app.get().ok_or_else(|| anyhow::anyhow!("the gear is not initialized"))?;
        // The broker is a dependency, so its routes are here already
        let stop = ctx.cancellation_token().clone();
        let router = router.layer(axum::middleware::from_fn(move |request: axum::extract::Request, next: axum::middleware::Next| {
            let stop = stop.clone().cancelled_owned();
            let is_stream = request.uri().path().ends_with("/events:sse");
            async move {
                let answer = next.run(request).await;
                if is_stream { events::end_with(answer, stop) } else { answer }
            }
        }));
        Ok(routes::register(router, openapi, app.clone()))
    }
}
