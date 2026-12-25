use toolkit_db::DbError;
use toolkit_db::secure::ScopeError;

use crate::web::Resp;

pub type Res<T> = Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `SuspiciousOperation` of Django: the request is wrong
    #[error("{0}")]
    Suspicious(String),
    /// `ValueError` and `TypeError`
    #[error("{0}")]
    Value(String),
    #[error("{0}")]
    Validation(String),
    /// The database does not accept the value: it is too long, or out of the range
    #[error("{0}")]
    Data(String),
    #[error("not found")]
    Http404,
    #[error("access denied: {0}")]
    Denied(String),
    /// A ready answer, for the views that stop in the middle
    #[error("{0:?}")]
    Resp(Box<Resp>),
    #[error("{0:#}")]
    Internal(#[from] anyhow::Error),
}

pub fn suspicious<T>(message: impl Into<String>) -> Res<T> {
    Err(Error::Suspicious(message.into()))
}

fn from_db(e: sea_orm::DbErr) -> Error {
    use sea_orm::{DbErr, RuntimeErr};
    if let DbErr::Exec(RuntimeErr::SqlxError(sqlx)) | DbErr::Query(RuntimeErr::SqlxError(sqlx)) = &e
        && let Some(db) = sqlx.as_database_error()
        && db.code().is_some_and(|code| code.starts_with("22"))
    {
        return Error::Data(db.message().to_owned());
    }
    Error::Internal(anyhow::Error::new(e))
}

impl From<ScopeError> for Error {
    fn from(e: ScopeError) -> Self {
        match e {
            ScopeError::Db(e) => from_db(e),
            ScopeError::Denied(_) | ScopeError::TenantNotInScope { .. } => Error::Denied(e.to_string()),
            e => Error::Internal(anyhow::Error::new(e)),
        }
    }
}

impl From<DbError> for Error {
    fn from(e: DbError) -> Self {
        Error::Internal(anyhow::Error::new(e))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Internal(e.into())
    }
}
