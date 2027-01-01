/// Why a run, or a test of it, did not give a result
#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    /// The request asks for something that does not exist, or is out of the limits
    #[error("{0}")]
    Invalid(String),
    /// The test cannot run here. It is skipped, the run goes on
    #[error("{0}")]
    Unsupported(String),
    #[error("the run was cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl BenchError {
    pub(crate) fn failed(what: &str, error: impl std::fmt::Display) -> Self {
        Self::Failed(format!("{what}: {error}"))
    }
}
