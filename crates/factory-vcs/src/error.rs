use bimbo_schema::ValidationError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VcsError {
    #[error("storage error: {0}")]
    Storage(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("already exists: {0}")]
    AlreadyExists(String),

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("model validation failed ({} error(s))", .0.len())]
    Validation(Vec<ValidationError>),

    #[error("serialization error: {0}")]
    Serialization(String),

    #[error("merge blocked: {0}")]
    MergeBlocked(String),

    #[error("protected branch: {0}")]
    ProtectedBranch(String),
}

impl From<rusqlite::Error> for VcsError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Storage(err.to_string())
    }
}

impl From<serde_json::Error> for VcsError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}
