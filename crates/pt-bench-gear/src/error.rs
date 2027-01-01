use pt_bench_sdk::PtBenchError;
use toolkit_canonical_errors::{CanonicalError, resource_error};

#[resource_error(gts_id!("pt.bench.core.run.v1~"))]
pub struct RunError;

/// The error of the API as an answer of REST
pub fn canonical(error: PtBenchError) -> CanonicalError {
    match error {
        PtBenchError::NotFound(id) => {
            RunError::not_found(format!("there is no run {id}: the server keeps only the last ones")).with_resource(id).create()
        }
        PtBenchError::Invalid(text) => RunError::invalid_argument().with_field_violation("request", text, "INVALID_REQUEST").create(),
        PtBenchError::Busy(text) => RunError::resource_exhausted(text.clone()).with_quota_violation("runs", text).create(),
        PtBenchError::Denied(text) | PtBenchError::Transport(text) | PtBenchError::Internal(text) => {
            tracing::error!(error = %text, "pt-bench has failed");
            CanonicalError::internal(text).create()
        }
    }
}
