//! The tokens of the pages: with one, a browser reads the events about the jobs from the API of the event broker.
//!
//! The gateway knows only the tokens of the `AuthN` resolver, and a browser has a session of Django or nothing at all. So
//! `PerfTracker` signs a short-lived token for the page, and the plugin here accepts it. All other tokens go to the next plugin,
//! the one of the installation. The scope of the token lets it only read events: see `route_policies` in the config.
use std::sync::{Arc, OnceLock};

use authn_resolver_sdk::{
    AuthNResolverPluginBackend, AuthNResolverPluginSpecV1, AuthenticationOutcome, AuthenticationRequest, AuthenticationResult, CachePolicy,
    ClientCredentialsOutcome, ClientCredentialsRequest, Rejection, RejectionReason, WireSecurityContext,
};
use serde::{Deserialize, Serialize};
use toolkit::client_hub::{ClientHub, ClientScope};
use toolkit::gts::PluginV1;
use toolkit::gts_publication::GtsPublicationInputs;
use toolkit::plugins::bind_plugin_instances;
use toolkit::{Gear, GearCtx};
use toolkit_canonical_errors::CanonicalError;
use toolkit_security::{PlatformSecurityContext, SecurityContext};
use types_registry_sdk::GtsId;
use uuid::Uuid;

use crate::django;

pub const SCOPE: &str = "events:read";
/// Seconds. The page asks for a new one in time
pub const LIFETIME: i64 = 600;
const PREFIX: &str = "ptp~";
const SALT: &str = "perftracker.page_token";
const INSTANCE: &str = "pt.perftracker.page_token.plugin.v1";

#[derive(Serialize, Deserialize)]
struct Claims {
    subject: Uuid,
    tenant: Uuid,
    /// Unix time
    end: i64,
}

/// The subject owns the consumer group at the broker. The visitors have no user, so each of their browsers is a subject
pub fn create(secret: &str, subject: Uuid, tenant: Uuid) -> anyhow::Result<String> {
    let claims = Claims { subject, tenant, end: chrono::Utc::now().timestamp() + LIFETIME };
    // A token of the header "Authorization" can't have a colon
    Ok(format!("{PREFIX}{}", django::sign(secret.as_bytes(), SALT, &serde_json::to_vec(&claims)?).replace(':', "~")))
}

fn check(secret: &str, token: &str) -> Option<Claims> {
    let data = django::unsign(secret.as_bytes(), SALT, &token.strip_prefix(PREFIX)?.replace('~', ":"))?;
    serde_json::from_slice::<Claims>(&data).ok().filter(|c| c.end > chrono::Utc::now().timestamp())
}

/// It must not work for the API of `PerfTracker`, where a token means another service
pub fn is_of_page(ctx: &SecurityContext) -> bool {
    ctx.token_scopes().iter().any(|s| s == SCOPE) && !ctx.token_scopes().iter().any(|s| s == "*")
}

#[derive(Clone, Deserialize, toolkit_macros::ExpandVars)]
#[serde(deny_unknown_fields)]
struct Config {
    vendor: String,
    /// The resolver takes the plugin with the smallest number
    priority: i16,
    /// The one of the gear `perftracker`
    #[expand_vars]
    secret_key: String,
    /// The instance of the plugin that checks all other tokens
    next: String,
}

/// The same without the variables, which are not needed to announce the plugin
#[derive(Deserialize)]
struct Announcement {
    vendor: String,
    priority: i16,
}

struct Service {
    config: Config,
    hub: Arc<ClientHub>,
}

impl Service {
    fn next(&self) -> Result<Arc<dyn AuthNResolverPluginBackend>, CanonicalError> {
        self.hub.get_scoped(&ClientScope::gts_id(&self.config.next)).map_err(|e| {
            tracing::error!("no plugin '{}', see 'next' of the gear 'perftracker-page-token': {e}", self.config.next);
            CanonicalError::internal("the next AuthN plugin is not found").create()
        })
    }
}

#[async_trait::async_trait]
impl AuthNResolverPluginBackend for Service {
    async fn authenticate(
        &self,
        ctx: PlatformSecurityContext,
        req: AuthenticationRequest,
    ) -> Result<AuthenticationOutcome, CanonicalError> {
        let token = req.bearer_token.expose_secret();
        if !token.starts_with(PREFIX) {
            return self.next()?.authenticate(ctx, req).await;
        }
        Ok(match check(&self.config.secret_key, token) {
            Some(claims) => AuthenticationOutcome::Authenticated(AuthenticationResult::new(
                WireSecurityContext::new(claims.subject, claims.tenant, vec![SCOPE.to_owned()]),
                CachePolicy::NoStore,
            )),
            None => AuthenticationOutcome::Rejected(Rejection::new(RejectionReason::Invalid)),
        })
    }

    async fn exchange_client_credentials(
        &self,
        ctx: PlatformSecurityContext,
        req: ClientCredentialsRequest,
    ) -> Result<ClientCredentialsOutcome, CanonicalError> {
        self.next()?.exchange_client_credentials(ctx, req).await
    }
}

/// The plugin of the `AuthN` resolver
#[toolkit::gear(name = "perftracker-page-token", gts_publication(entities = Self::instance))]
#[derive(Default)]
pub struct PageToken {
    service: OnceLock<Arc<dyn AuthNResolverPluginBackend>>,
}

impl PageToken {
    fn instance(inputs: &GtsPublicationInputs<'_>) -> anyhow::Result<Vec<(GtsId, serde_json::Value)>> {
        let config: Announcement = inputs.config()?;
        let (id, document) = PluginV1::<AuthNResolverPluginSpecV1>::build_registration(INSTANCE, config.vendor, config.priority)?;
        Ok(vec![(GtsId::try_new(id.as_ref())?, document)])
    }
}

#[async_trait::async_trait]
impl Gear for PageToken {
    async fn init(&self, ctx: &GearCtx) -> anyhow::Result<()> {
        let config: Config = ctx.config_expanded()?;
        anyhow::ensure!(!config.secret_key.is_empty(), "set 'secret_key' of the gear 'perftracker-page-token'");
        anyhow::ensure!(!config.next.contains(INSTANCE), "'next' of the gear 'perftracker-page-token' is this plugin itself");
        tracing::info!(vendor = %config.vendor, priority = config.priority, next = %config.next, "the tokens of the pages are on");
        let hub = ctx.client_hub();
        let service: Arc<dyn AuthNResolverPluginBackend> = Arc::new(Service { config, hub: hub.clone() });
        self.service.set(service.clone()).map_err(|_| anyhow::anyhow!("the gear is already initialized"))?;
        bind_plugin_instances::<AuthNResolverPluginSpecV1, _>(&hub, ctx.gts_publication_manifest()?.documents(), &service)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let (subject, tenant) = (Uuid::new_v4(), Uuid::new_v4());
        let token = create("key", subject, tenant).unwrap();
        assert!(token.chars().all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c)), "{token}");
        let claims = check("key", &token).unwrap();
        assert_eq!((claims.subject, claims.tenant), (subject, tenant));
        assert!(check("other", &token).is_none());
        assert!(check("key", &token[PREFIX.len()..]).is_none());
        assert!(check("key", &format!("{token}a")).is_none());
        let old = serde_json::to_vec(&Claims { subject, tenant, end: chrono::Utc::now().timestamp() - 1 }).unwrap();
        assert!(check("key", &format!("{PREFIX}{}", django::sign(b"key", SALT, &old).replace(':', "~"))).is_none());
        // A session of Django has the same key, but another salt
        let session = django::sign(b"key", "django.contrib.sessions.SessionStore", &old).replace(':', "~");
        assert!(check("key", &format!("{PREFIX}{session}")).is_none());
    }
}
