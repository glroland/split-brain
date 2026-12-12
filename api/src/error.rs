//! Errors, answered as problem details (RFC 9457).

use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

#[derive(Debug)]
pub enum ApiError {
    /// No valid token.
    Unauthorized(&'static str),
    Forbidden,
    /// Also what a domain the caller cannot access looks like.
    NotFound,
    Conflict(String),
    BadRequest(String),
    /// An update that did not say which version it was based on.
    PreconditionRequired,
    /// The version it was based on is out of date or unknown.
    PreconditionFailed(String),
    /// Overlapping edits: the starting, current and submitted versions.
    EditConflict(serde_json::Value),
    /// The text looks like it holds a password or key; the caller may confirm.
    SecretWarning(Vec<crate::secrets::Finding>),
    /// A domain's admin has not turned the AI chat on for it.
    ChatDisabled,
    /// A part of the server that is not set up, such as the chat's model.
    Unavailable(&'static str),
    Internal,
}

#[derive(Serialize)]
struct Problem {
    title: &'static str,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

pub fn problem(status: StatusCode, title: &'static str, detail: Option<String>) -> Response {
    let body = Problem {
        title,
        status: status.as_u16(),
        detail,
    };
    let mut response = (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(body).into_response().into_body(),
    )
        .into_response();
    if status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static("Bearer"),
        );
    }
    response
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            Self::Unauthorized(why) => problem(
                StatusCode::UNAUTHORIZED,
                "Unauthorized",
                Some(why.to_string()),
            ),
            Self::Forbidden => problem(StatusCode::FORBIDDEN, "Forbidden", None),
            Self::NotFound => problem(StatusCode::NOT_FOUND, "Not Found", None),
            Self::Conflict(detail) => problem(StatusCode::CONFLICT, "Conflict", Some(detail)),
            Self::BadRequest(detail) => {
                problem(StatusCode::BAD_REQUEST, "Bad Request", Some(detail))
            }
            Self::PreconditionRequired => problem(
                StatusCode::PRECONDITION_REQUIRED,
                "Precondition Required",
                Some("send the version you read in If-Match".into()),
            ),
            Self::PreconditionFailed(detail) => problem(
                StatusCode::PRECONDITION_FAILED,
                "Precondition Failed",
                Some(detail),
            ),
            Self::EditConflict(versions) => {
                let mut response = problem(
                    StatusCode::CONFLICT,
                    "Edit Conflict",
                    Some("the changes overlap with a newer version".into()),
                );
                let mut body = serde_json::json!({
                    "title": "Edit Conflict",
                    "status": 409,
                    "detail": "the changes overlap with a newer version",
                });
                if let (Some(body), Some(versions)) = (body.as_object_mut(), versions.as_object()) {
                    body.extend(versions.clone());
                }
                *response.body_mut() = axum::body::Body::from(body.to_string());
                response
            }
            Self::SecretWarning(findings) => {
                let body = serde_json::json!({
                    "title": "Secret Warning",
                    "status": 409,
                    "detail": "this looks like it contains a password or key; \
                               send X-Confirm-Secrets: true to save it anyway",
                    "findings": findings,
                });
                (
                    StatusCode::CONFLICT,
                    [(header::CONTENT_TYPE, "application/problem+json")],
                    body.to_string(),
                )
                    .into_response()
            }
            Self::ChatDisabled => problem(
                StatusCode::FORBIDDEN,
                "Chat Disabled",
                Some("AI chat is off for this domain; a domain admin can turn it on".into()),
            ),
            Self::Unavailable(why) => problem(
                StatusCode::SERVICE_UNAVAILABLE,
                "Service Unavailable",
                Some(why.to_string()),
            ),
            Self::Internal => problem(StatusCode::INTERNAL_SERVER_ERROR, "Internal Error", None),
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(err: rusqlite::Error) -> Self {
        tracing::error!("database error: {err}");
        Self::Internal
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        tracing::error!("io error: {err}");
        Self::Internal
    }
}

/// True when the error is a UNIQUE or PRIMARY KEY constraint failing.
pub fn is_unique(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(failure, _)
            if [
                rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE,
                rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY,
            ]
            .contains(&failure.extended_code.get())
    )
}
