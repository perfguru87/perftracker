use std::sync::Arc;

use axum::{Extension, Router};
use pt_bench_sdk::paths;
use toolkit::api::OpenApiRegistry;
use toolkit::api::canonical_prelude::StatusCode;
use toolkit::api::operation_builder::{CORE_GLOBAL_BASE_LICENSE_FEATURE, LicenseFeature, OperationBuilder};

use crate::dto::{CatalogDto, EnvironmentDto, NoiseReportDto, NoiseRequestDto, RunDto, RunSpecDto, VersionDto};
use crate::handlers;
use crate::service::Service;

const TAG: &str = "pt-bench";

struct License;

impl AsRef<str> for License {
    fn as_ref(&self) -> &'static str {
        CORE_GLOBAL_BASE_LICENSE_FEATURE
    }
}

impl LicenseFeature for License {}

/// Every route needs a token: a run takes all CPUs, the memory and the storage of the server for minutes
pub fn register(host: Router, openapi: &dyn OpenApiRegistry, service: Arc<Service>) -> Router {
    let mut router = Router::new();
    let id = "The id of the run";

    router = OperationBuilder::get(paths::VERSION)
        .operation_id("pt_bench.version")
        .summary("The version of the benchmark")
        .description("The version of the program, the version of the benchmark that says which scores can be compared, and the versions of the algorithms.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .handler(handlers::version)
        .json_response_with_schema::<VersionDto>(openapi, StatusCode::OK, "The version")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::get(paths::CATALOG)
        .operation_id("pt_bench.catalog")
        .summary("The targets, their groups and tests")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .handler(handlers::catalog)
        .json_response_with_schema::<CatalogDto>(openapi, StatusCode::OK, "The catalog")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::get(paths::ENVIRONMENT)
        .operation_id("pt_bench.environment")
        .summary("The environment of the server")
        .description("The computer, virtual machine or container where the tests would run, and the storage of their files.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .handler(handlers::environment)
        .json_response_with_schema::<EnvironmentDto>(openapi, StatusCode::OK, "The environment")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::post(paths::NOISE)
        .operation_id("pt_bench.listen")
        .summary("Listen to the background noise")
        .description("Watches what the other programs do with the CPUs and the disks, and answers when the time is over. It is refused while a run measures.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .json_request::<NoiseRequestDto>(openapi, "How long to listen")
        .handler(handlers::listen)
        .json_response_with_schema::<NoiseReportDto>(openapi, StatusCode::OK, "The noise and the verdict")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::post(paths::RUNS)
        .operation_id("pt_bench.start_run")
        .summary("Start a run")
        .description("Puts a run into the queue and answers at once. One run measures at a time. An empty object is the full run. The limits and the folder of the files come from the configuration of the server.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .json_request::<RunSpecDto>(openapi, "What to measure and how")
        .handler(handlers::start_run)
        .json_response_with_schema::<RunDto>(openapi, StatusCode::ACCEPTED, "The run, it waits or measures")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::get(paths::RUNS)
        .operation_id("pt_bench.list_runs")
        .summary("The last runs")
        .description("The runs that wait, measure, or have ended, the newest first, without their reports.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .handler(handlers::list_runs)
        .json_array_response_with_schema::<RunDto>(openapi, StatusCode::OK, "The runs")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::get(paths::run("{id}"))
        .operation_id("pt_bench.get_run")
        .summary("A run")
        .description("The state and the progress of a run. A finished run has its report.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .path_param("id", id)
        .handler(handlers::get_run)
        .json_response_with_schema::<RunDto>(openapi, StatusCode::OK, "The run")
        .problem_response(openapi, StatusCode::NOT_FOUND, "There is no such run")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::post(paths::run_cancel("{id}"))
        .operation_id("pt_bench.cancel_run")
        .summary("Stop a run")
        .description("A run that waits is cancelled at once, a run that measures in a moment. A run that has ended stays as it is.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .path_param("id", id)
        .handler(handlers::cancel_run)
        .json_response_with_schema::<RunDto>(openapi, StatusCode::OK, "The run")
        .problem_response(openapi, StatusCode::NOT_FOUND, "There is no such run")
        .standard_errors(openapi)
        .register(router, openapi);

    router = OperationBuilder::get(paths::run_report("{id}"))
        .operation_id("pt_bench.report_text")
        .summary("The report of a run as a text")
        .description("The same text that the program pt-bench prints.")
        .tag(TAG)
        .authenticated()
        .require_license_features::<License>([])
        .path_param("id", id)
        .handler(handlers::report_text)
        .text_response(StatusCode::OK, "The report", "text/plain")
        .problem_response(openapi, StatusCode::NOT_FOUND, "There is no such run")
        .standard_errors(openapi)
        .register(router, openapi);

    host.merge(router.layer(Extension(service)))
}
