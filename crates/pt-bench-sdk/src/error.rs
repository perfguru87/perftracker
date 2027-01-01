/// Why a call of the API failed
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PtBenchError {
    /// There is no such run, target, group or test
    #[error("{0}")]
    NotFound(String),
    /// The request asks for something impossible
    #[error("{0}")]
    Invalid(String),
    /// Too many runs wait already
    #[error("{0}")]
    Busy(String),
    /// The server wants a token, or another one
    #[error("{0}")]
    Denied(String),
    /// The server did not answer, or the answer is not understood
    #[error("{0}")]
    Transport(String),
    #[error("{0}")]
    Internal(String),
}
