//! The Split Brain REST API.

pub mod config;
pub mod tls;

use std::{net::TcpListener, time::Duration};

use axum::{
    Json, Router,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use axum_server::{Handle, tls_rustls::RustlsConfig};
use serde::Serialize;

/// How long open requests may take to finish after a shutdown signal.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(20);

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

/// Error body in the problem details format (RFC 9457).
#[derive(Serialize)]
struct Problem {
    title: &'static str,
    status: u16,
}

fn problem(status: StatusCode, title: &'static str) -> Response {
    let body = Problem {
        title,
        status: status.as_u16(),
    };
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(body).into_response().into_body(),
    )
        .into_response()
}

/// Needs no sign-in, because OpenShift probes cannot sign in. It must never
/// return anything beyond a status.
async fn health() -> Json<Health> {
    Json(Health { status: "ok" })
}

pub fn router() -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .fallback(|| async { problem(StatusCode::NOT_FOUND, "Not Found") })
        .method_not_allowed_fallback(|| async {
            problem(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed")
        })
}

/// Serves the API over HTTPS until `handle` is told to shut down.
pub async fn serve(
    listener: TcpListener,
    tls: RustlsConfig,
    handle: Handle<std::net::SocketAddr>,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    axum_server::from_tcp_rustls(listener, tls)?
        .handle(handle)
        .serve(router().into_make_service())
        .await
}

/// Serves the API over plain HTTP. Only for a developer machine, and only when
/// `SPLIT_BRAIN_INSECURE_HTTP=true` was set.
pub async fn serve_insecure(
    listener: TcpListener,
    handle: Handle<std::net::SocketAddr>,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    axum_server::from_tcp(listener)?
        .handle(handle)
        .serve(router().into_make_service())
        .await
}
