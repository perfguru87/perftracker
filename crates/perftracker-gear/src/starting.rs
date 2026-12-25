//! The answer to every request while the server is not ready
use axum::response::IntoResponse;
use http::{HeaderValue, StatusCode, header};
use toolkit::api::OpenApiRegistry;
use toolkit::contracts::SystemCapability;
use toolkit::{Gear, GearCtx, RestApiCapability};

/// The gateway opens the port first, and adds the addresses of `PerfTracker` some moments later. In between it answers
/// 404, and a test suite takes it for "the server is too old for this request": it does not send the status of its job
/// or its output any more.
///
/// The gears of the system are ready before the port knows their addresses, so this one closes the gap. Then
/// `routes::register()` puts the page 404 in its place
#[toolkit::gear(name = "perftracker-starting", capabilities = [system, rest])]
#[derive(Default)]
pub struct Starting;

#[async_trait::async_trait]
impl Gear for Starting {
    async fn init(&self, _: &GearCtx) -> anyhow::Result<()> {
        Ok(())
    }
}

impl SystemCapability for Starting {}

impl RestApiCapability for Starting {
    fn register_rest(&self, _: &GearCtx, router: axum::Router, _: &dyn OpenApiRegistry) -> anyhow::Result<axum::Router> {
        Ok(router.fallback(async || {
            let wait = [(header::RETRY_AFTER, HeaderValue::from_static("1"))];
            (StatusCode::SERVICE_UNAVAILABLE, wait, "PerfTracker is starting, try again in a second\n").into_response()
        }))
    }
}
