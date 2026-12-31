//! Who sends a request, and which rows they can see: the user -> the tenant -> the policy -> the scope of the queries.
//!
//! A browser has the session of Django, another service has a token for the `AuthN` resolver, a test suite has nothing.
//!
//! A server without users, see `users` of the settings, has one user in one tenant instead: everybody who can open it.
use std::sync::Arc;

use authn_resolver_sdk::bearer::{BearerFailure, authenticate_bearer};
use authz_resolver_sdk::pep::{EnforcerError, ResourceType};
use http::{Method, header};
use sea_orm::{ColumnTrait, Condition};
use secrecy::SecretString;
use tenant_resolver_sdk::{TenantId, TenantResolverError};
use toolkit_security::constants::{DEFAULT_SUBJECT_ID, DEFAULT_TENANT_ID};
use toolkit_security::{AccessScope, SecurityContext, pep_properties};
use uuid::Uuid;

use crate::app::App;
use crate::db::Q;
use crate::django;
use crate::entity::tenant;
use crate::error::{Error, Res};
use crate::page_token;
use crate::security;
use crate::web::{Req, Resp, User};

const RESULTS: ResourceType = ResourceType::from_static("gts.cf.perftracker.core.results.v0~", &[pep_properties::OWNER_TENANT_ID]);

pub struct Identity {
    pub user: Option<User>,
    pub tenant: Uuid,
    pub scope: Arc<AccessScope>,
}

fn refuse<T>(status: u16, message: &str) -> Res<T> {
    Err(Error::Resp(Box::new(Resp::message(status, message))))
}

fn context(subject: Uuid) -> Res<SecurityContext> {
    let ret = SecurityContext::builder().subject_id(subject).subject_tenant_id(DEFAULT_TENANT_ID).build();
    ret.map_err(|e| Error::Internal(anyhow::anyhow!("no security context: {e}")))
}

async fn who(app: &App, req: &Req) -> Res<(Option<User>, SecurityContext)> {
    let bearer = req.header(header::AUTHORIZATION).split_once(' ').filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer"));
    if let Some((_, token)) = bearer {
        return match authenticate_bearer(app.authn.as_ref(), &SecretString::from(token.trim().to_owned())).await {
            Ok(ctx) if page_token::is_of_page(&ctx) => refuse(403, "The token is only for the events"),
            Ok(ctx) if !app.has_users() => {
                // Nobody has to remove an old token, but the data of another tenant must not get here
                if ctx.subject_tenant_id() != DEFAULT_TENANT_ID {
                    return refuse(403, "The users and the tenants are turned off on this server, see 'users' in its settings");
                }
                Ok((Some(User::local()), context(DEFAULT_SUBJECT_ID)?))
            }
            Ok(ctx) => Ok((Some(User { name: ctx.subject_id().to_string(), id: None, is_staff: false, is_superuser: false }), ctx)),
            Err(BearerFailure::Rejected(_)) => refuse(401, "The token is not valid"),
            Err(e) => {
                tracing::error!("can't check a token: {e}");
                refuse(503, "Can't check the token now")
            }
        };
    }
    if !app.has_users() {
        // A page of another site can send a request too, with the browser of the user. It can do only what a test suite does
        let user = security::is_own_host(app, req).then(User::local);
        return Ok((user, context(DEFAULT_SUBJECT_ID)?));
    }
    if let Some(key) = req.cookie(django::SESSION_COOKIE).filter(|k| !k.is_empty()) {
        let conn = app.db.conn()?;
        let scope = AccessScope::allow_all(); // the tables of the users have no tenant
        let q = Q { run: &conn, scope: &scope, tenant: DEFAULT_TENANT_ID };
        if let Some(session) = django::load_session(q, &app.config.secret_key, &key).await?
            && let Some(user) = django::session_user(q, &app.config.secret_key, &session).await?
        {
            let subject = Uuid::new_v5(&DEFAULT_TENANT_ID, format!("user:{}", user.id).as_bytes());
            let user = User { name: user.username, id: Some(user.id), is_staff: user.is_staff, is_superuser: user.is_superuser };
            return Ok((Some(user), context(subject)?));
        }
    }
    Ok((None, context(DEFAULT_SUBJECT_ID)?))
}

/// The resolver must know the tenant, and it must have a row in this database
async fn check_tenant(app: &App, ctx: &SecurityContext) -> Res<()> {
    let id = ctx.subject_tenant_id();
    if app.known_tenants.read().is_ok_and(|known| known.contains(&id)) {
        return Ok(());
    }
    match app.tenants.get_tenant(ctx, TenantId(id)).await {
        Ok(_) => {}
        Err(TenantResolverError::TenantNotFound { .. } | TenantResolverError::Unauthorized) => return refuse(403, "The tenant is unknown"),
        Err(e) => return Err(Error::Internal(anyhow::anyhow!("can't resolve the tenant {id}: {e}"))),
    }
    let conn = app.db.conn()?;
    let scope = AccessScope::for_tenant(id);
    let q = Q { run: &conn, scope: &scope, tenant: id };
    if q.count::<tenant::Entity>(Condition::all().add(tenant::Column::Id.eq(id))).await? == 0 {
        return refuse(403, "The tenant is unknown");
    }
    if let Ok(mut known) = app.known_tenants.write() {
        known.insert(id);
    }
    Ok(())
}

/// `auth` is true for the page that signs users in: it must work when the anonymous access is off
pub async fn identify(app: &App, req: &Req, auth: bool) -> Res<Identity> {
    let (user, ctx) = who(app, req).await?;
    if user.is_none() && !app.config.allow_anonymous && !auth {
        return refuse(401, "Sign in to use PerfTracker");
    }
    check_tenant(app, &ctx).await?;
    // Every tool of MCP sends its own request, which is checked again. A token of a page can only read
    let is_read =
        matches!(req.method, Method::GET | Method::HEAD | Method::OPTIONS) || req.path == "/mcp" || req.path.ends_with("/event/token/");
    let action = if is_read { "read" } else { "write" };
    let scope = match app.enforcer.access_scope(&ctx, &RESULTS, action, None).await {
        Ok(scope) => scope,
        Err(EnforcerError::AccessDenied(_)) => return refuse(403, "The policy does not allow it"),
        Err(e) => return Err(Error::Internal(anyhow::anyhow!("no decision of the policy: {e}"))),
    };
    Ok(Identity { user, tenant: ctx.subject_tenant_id(), scope: Arc::new(scope) })
}
