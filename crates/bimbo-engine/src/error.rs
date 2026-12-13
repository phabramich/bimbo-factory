use bimbo_schema::{MigrationError, ValidationError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("document not found: {0}")]
    DocumentNotFound(String),
    #[error("document already exists: {0}")]
    DocumentAlreadyExists(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("model validation failed ({} error(s))", .0.len())]
    Validation(Vec<ValidationError>),
}

impl From<MigrationError> for EngineError {
    fn from(err: MigrationError) -> Self {
        match err {
            MigrationError::Deserialize(e) => Self::Serialization(e.to_string()),
            MigrationError::Validation(errs) => Self::Validation(errs),
            MigrationError::InvalidShape(msg)
            | MigrationError::UnsupportedFormat(msg)
            | MigrationError::UnsupportedVersion(msg) => Self::InvalidArgument(msg),
        }
    }
}

impl From<serde_json::Error> for EngineError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}

impl From<rusqlite::Error> for EngineError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Storage(err.to_string())
    }
}
