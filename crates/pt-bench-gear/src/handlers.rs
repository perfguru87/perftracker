use std::sync::Arc;

use axum::extract::Path;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use toolkit::api::canonical_prelude::*;
use toolkit_security::SecurityContext;

use crate::dto::{CatalogDto, EnvironmentDto, NoiseReportDto, NoiseRequestDto, RunDto, RunSpecDto, VersionDto};
use crate::error::canonical;
use crate::service::Service;

type State = Extension<Arc<Service>>;

/// Who has asked, for the log
fn who(cx: &SecurityContext) -> String {
    cx.subject_id().to_string()
}

pub async fn version() -> ApiResult<Json<VersionDto>> {
    Ok(Json(VersionDto(Service::version())))
}

pub async fn catalog() -> ApiResult<Json<CatalogDto>> {
    Ok(Json(CatalogDto(Service::catalog())))
}

pub async fn environment(Extension(service): State) -> ApiResult<Json<EnvironmentDto>> {
    service.environment().await.map(|e| Json(EnvironmentDto(e))).map_err(canonical)
}

pub async fn listen(Extension(service): State, Json(request): Json<NoiseRequestDto>) -> ApiResult<Json<NoiseReportDto>> {
    service.listen(request.0.seconds).await.map(|n| Json(NoiseReportDto(n))).map_err(canonical)
}

pub async fn start_run(
    Extension(service): State,
    Extension(cx): Extension<SecurityContext>,
    Json(spec): Json<RunSpecDto>,
) -> ApiResult<(StatusCode, Json<RunDto>)> {
    service.start(spec.0, &who(&cx)).map(|run| (StatusCode::ACCEPTED, Json(RunDto(run)))).map_err(canonical)
}

pub async fn list_runs(Extension(service): State) -> ApiResult<Json<Vec<RunDto>>> {
    Ok(Json(service.list().into_iter().map(RunDto).collect()))
}

pub async fn get_run(Extension(service): State, Path(id): Path<String>) -> ApiResult<Json<RunDto>> {
    service.get(&id).map(|run| Json(RunDto(run))).map_err(canonical)
}

pub async fn cancel_run(
    Extension(service): State,
    Extension(cx): Extension<SecurityContext>,
    Path(id): Path<String>,
) -> ApiResult<Json<RunDto>> {
    service.cancel(&id, &who(&cx)).map(|run| Json(RunDto(run))).map_err(canonical)
}

pub async fn report_text(Extension(service): State, Path(id): Path<String>) -> ApiResult<impl IntoResponse> {
    service.report_text(&id).map(|text| ([(CONTENT_TYPE, "text/plain; charset=utf-8")], text)).map_err(canonical)
}
