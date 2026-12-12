//! The Split Brain MCP server: an agent's interface to the platform.
//!
//! It is stateless. It keeps no sessions and no data, every request carries
//! its own bearer token, and the token goes to the REST API unchanged for that
//! one request. Any instance can serve any request.

pub mod api;
pub mod config;
pub mod tools;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::{api::Api, tools::SplitBrain};

/// How long open requests may take to finish after a shutdown signal.
pub const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(20);

/// A file of the most an agent may send, in base64, with room for the rest.
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

pub fn router(api: Arc<Api>, allowed_hosts: Vec<String>, shutdown: CancellationToken) -> Router {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts(allowed_hosts)
        .with_max_request_body_bytes(MAX_REQUEST_BYTES)
        .with_cancellation_token(shutdown);
    let service = StreamableHttpService::new(
        move || Ok(SplitBrain::new(api.clone())),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn(require_token))
        // The probe needs no sign-in, because OpenShift's probes cannot sign in.
        .route("/health", get(|| async { Json(json!({ "status": "ok" })) }))
}

/// Every request to the MCP endpoint must carry a bearer token. Whether the
/// token is any good is for the REST API to say, call by call.
async fn require_token(request: Request, next: Next) -> Response {
    let has_token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty()
        });
    if has_token {
        return next.run(request).await;
    }
    let mut response = (
        StatusCode::UNAUTHORIZED,
        [(header::CONTENT_TYPE, "application/problem+json")],
        json!({ "title": "Unauthorized", "status": 401, "detail": "send an access token as a bearer token" })
            .to_string(),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}
