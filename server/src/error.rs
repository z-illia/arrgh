use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

/// One error type for every handler. Serialises to `{"error": "...", "code": "..."}` with the
/// matching status — same shape the .NET server returns via `Results.Problem` /
/// `Results.NotFound`.
#[derive(Debug)]
pub enum AppError {
    NotFound,
    Unauthorized,
    Forbidden,
    BadRequest(String),
    Conflict(String),
    UnprocessableEntity(String),
    /// All upstream authorities failed (Discover fan-out — ADR 0031).
    BadGateway,
    /// An upstream (plugin-host) failed and said why — 502 with its reason.
    Upstream(String),
    /// Anything unexpected — logged at error, returned as a bare 500.
    Internal(anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            AppError::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_string()),
            AppError::Forbidden => (StatusCode::FORBIDDEN, "forbidden".to_string()),
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            AppError::Conflict(m) => (StatusCode::CONFLICT, m),
            AppError::UnprocessableEntity(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
            AppError::BadGateway => (StatusCode::BAD_GATEWAY, "bad gateway".to_string()),
            AppError::Upstream(m) => (StatusCode::BAD_GATEWAY, m),
            AppError::Internal(e) => {
                tracing::error!(error = ?e, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal error".to_string(),
                )
            }
        };
        let code = match (status, msg.as_str()) {
            (StatusCode::UNPROCESSABLE_ENTITY, "invalid interface language") => {
                "invalid_interface_language"
            }
            (StatusCode::UNPROCESSABLE_ENTITY, "password too short") => "password_too_short",
            (StatusCode::UNPROCESSABLE_ENTITY, "Invalid metadata language code") => {
                "invalid_metadata_language"
            }
            (StatusCode::UNPROCESSABLE_ENTITY, "Enter 1 to 20 priority languages") => {
                "invalid_metadata_priority"
            }
            (StatusCode::UNPROCESSABLE_ENTITY, "invalid_backup") => "invalid_backup",
            (StatusCode::UNPROCESSABLE_ENTITY, "backup_too_new") => "backup_too_new",
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "no backup destination configured — set one in Settings first",
            ) => "backup_destination_required",
            (StatusCode::UNPROCESSABLE_ENTITY, message)
                if message.starts_with("checksum mismatch") =>
            {
                "plugin_checksum_mismatch"
            }
            (StatusCode::UNPROCESSABLE_ENTITY, message)
                if message.starts_with("needs a newer *ARRgh") =>
            {
                "plugin_protocol_unsupported"
            }
            (StatusCode::UNAUTHORIZED, _) => "unauthorized",
            (StatusCode::FORBIDDEN, _) => "forbidden",
            (StatusCode::NOT_FOUND, _) => "not_found",
            (StatusCode::CONFLICT, _) => "conflict",
            (StatusCode::BAD_REQUEST, _) => "bad_request",
            (StatusCode::UNPROCESSABLE_ENTITY, _) => "invalid_input",
            (StatusCode::BAD_GATEWAY, _) => "upstream_unavailable",
            _ => "internal_error",
        };
        (status, Json(json!({ "error": msg, "code": code }))).into_response()
    }
}

impl<E> From<E> for AppError
where
    E: Into<anyhow::Error>,
{
    fn from(e: E) -> Self {
        AppError::Internal(e.into())
    }
}
