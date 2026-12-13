use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use bimbo_engine::EngineError;
use bimbo_intents::IntentError;
use bimbo_render_plan::RenderError;
use bimbo_schema::ValidationError;
use factory_vcs::VcsError;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ValidationError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Debug)]
pub struct FactoryApiError {
    pub status: StatusCode,
    pub body: ApiErrorBody,
}

impl FactoryApiError {
    pub fn new(status: StatusCode, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            body: ApiErrorBody {
                code: code.into(),
                message: message.into(),
                errors: Vec::new(),
                details: None,
            },
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.body.details = Some(details);
        self
    }
}

impl IntoResponse for FactoryApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

impl From<VcsError> for FactoryApiError {
    fn from(err: VcsError) -> Self {
        match err {
            VcsError::NotFound(msg) => Self::new(StatusCode::NOT_FOUND, "NOT_FOUND", msg),
            VcsError::AlreadyExists(msg) => Self::new(StatusCode::CONFLICT, "ALREADY_EXISTS", msg),
            VcsError::InvalidArgument(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", msg)
            }
            VcsError::Validation(errors) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                body: ApiErrorBody {
                    code: "VALIDATION_FAILED".to_owned(),
                    message: format!("model validation failed ({} error(s))", errors.len()),
                    errors,
                    details: None,
                },
            },
            VcsError::Serialization(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "SERIALIZATION_ERROR", msg)
            }
            VcsError::MergeBlocked(msg) => Self::new(StatusCode::CONFLICT, "MERGE_BLOCKED", msg),
            VcsError::ProtectedBranch(msg) => {
                Self::new(StatusCode::FORBIDDEN, "PROTECTED_BRANCH", msg)
            }
            VcsError::Storage(msg) => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR", msg)
            }
        }
    }
}

impl From<EngineError> for FactoryApiError {
    fn from(err: EngineError) -> Self {
        match err {
            EngineError::DocumentNotFound(msg) => {
                Self::new(StatusCode::NOT_FOUND, "WORKSPACE_NOT_FOUND", msg)
            }
            EngineError::DocumentAlreadyExists(msg) => {
                Self::new(StatusCode::CONFLICT, "WORKSPACE_ALREADY_EXISTS", msg)
            }
            EngineError::InvalidArgument(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", msg)
            }
            EngineError::Validation(errors) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                body: ApiErrorBody {
                    code: "VALIDATION_FAILED".to_owned(),
                    message: format!("model validation failed ({} error(s))", errors.len()),
                    errors,
                    details: None,
                },
            },
            EngineError::Serialization(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "SERIALIZATION_ERROR", msg)
            }
            EngineError::Storage(msg) => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR", msg)
            }
        }
    }
}

impl From<IntentError> for FactoryApiError {
    fn from(err: IntentError) -> Self {
        let message = err.to_string();
        match err {
            IntentError::ValidationFailed(errors) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                body: ApiErrorBody {
                    code: "VALIDATION_FAILED".to_owned(),
                    message,
                    errors,
                    details: None,
                },
            },
            other => {
                let details = serde_json::to_value(&other).ok();
                Self {
                    status: StatusCode::UNPROCESSABLE_ENTITY,
                    body: ApiErrorBody {
                        code: "INTENT_ERROR".to_owned(),
                        message,
                        errors: Vec::new(),
                        details,
                    },
                }
            }
        }
    }
}

impl From<RenderError> for FactoryApiError {
    fn from(err: RenderError) -> Self {
        match err {
            RenderError::StoreyNotFound(id) => Self::new(
                StatusCode::NOT_FOUND,
                "STOREY_NOT_FOUND",
                format!("storey not found: {id}"),
            ),
            RenderError::TriangulationFailed(msg) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "TRIANGULATION_FAILED",
                msg,
            ),
            RenderError::ExportFailed(msg) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "EXPORT_FAILED", msg)
            }
        }
    }
}
