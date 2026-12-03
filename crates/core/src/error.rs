use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Errors surfaced to the UI. Each carries a stable `code` so the UI can show
/// a helpful message and a retry action.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Conflict(String),
    #[error("The network request failed: {0}")]
    Network(String),
    #[error("{0}")]
    Upstream(String),
    #[error("Not enough free space: {needed} bytes needed, {available} available")]
    InsufficientStorage { needed: u64, available: u64 },
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Internal(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

impl CoreError {
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::NotFound(_) => "not_found",
            CoreError::BadRequest(_) => "bad_request",
            CoreError::Conflict(_) => "conflict",
            CoreError::Network(_) => "network",
            CoreError::Upstream(_) => "upstream",
            CoreError::InsufficientStorage { .. } => "insufficient_storage",
            CoreError::Unsupported(_) => "unsupported",
            CoreError::Internal(_) => "internal",
        }
    }
    fn status(&self) -> StatusCode {
        match self {
            CoreError::NotFound(_) => StatusCode::NOT_FOUND,
            CoreError::BadRequest(_) => StatusCode::BAD_REQUEST,
            CoreError::Conflict(_) => StatusCode::CONFLICT,
            CoreError::Network(_) | CoreError::Upstream(_) => StatusCode::BAD_GATEWAY,
            CoreError::InsufficientStorage { .. } => StatusCode::INSUFFICIENT_STORAGE,
            CoreError::Unsupported(_) => StatusCode::UNPROCESSABLE_ENTITY,
            CoreError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
    /// Whether retrying the same action may succeed.
    pub fn retryable(&self) -> bool {
        matches!(self, CoreError::Network(_) | CoreError::Upstream(_) | CoreError::Internal(_))
    }
}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound("Not found".into()),
            other => CoreError::Internal(format!("database: {other}")),
        }
    }
}

impl From<reqwest::Error> for CoreError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            CoreError::Network("the server took too long to respond".into())
        } else if e.is_connect() {
            CoreError::Network("could not connect".into())
        } else if let Some(s) = e.status() {
            CoreError::Upstream(format!("the service answered {s}"))
        } else {
            CoreError::Network(e.to_string())
        }
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => CoreError::NotFound(e.to_string()),
            _ => CoreError::Internal(format!("file system: {e}")),
        }
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Upstream(format!("unexpected data: {e}"))
    }
}

impl From<anyhow::Error> for CoreError {
    fn from(e: anyhow::Error) -> Self {
        CoreError::Internal(e.to_string())
    }
}

impl IntoResponse for CoreError {
    fn into_response(self) -> Response {
        let status = self.status();
        if status.is_server_error() {
            tracing::warn!(code = self.code(), "{self}");
        }
        let body = json!({ "error": { "code": self.code(), "message": self.to_string(), "retryable": self.retryable() } });
        (status, axum::Json(body)).into_response()
    }
}
