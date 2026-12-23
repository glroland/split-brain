//! The Split Brain REST API.

pub mod auth;
pub mod backup;
pub mod chat;
mod chat_routes;
pub mod config;
mod cors;
pub mod db;
pub mod docs;
pub mod document;
mod document_routes;
mod drain;
pub mod error;
pub mod forum;
mod history_routes;
mod import_routes;
pub mod import_url;
pub mod index;
pub mod markdown;
pub mod policy;
pub mod removal;
mod removal_of_domain;
pub mod repo;
pub mod restore;
pub mod revisions;
pub mod routes;
pub mod secrets;
pub mod state;
pub mod store;
pub mod tls;
pub mod users;

use std::{net::TcpListener, time::Duration};

use axum_server::{Handle, tls_rustls::RustlsConfig};

/// How long open requests may take to finish after a shutdown signal.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(20);

pub fn router(state: std::sync::Arc<state::AppState>) -> axum::Router {
    routes::router(state)
}

/// Serves the API over HTTPS until `handle` is told to shut down.
pub async fn serve(
    state: std::sync::Arc<state::AppState>,
    listener: TcpListener,
    tls: RustlsConfig,
    handle: Handle<std::net::SocketAddr>,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    axum_server::from_tcp_rustls(listener, tls)?
        .handle(handle)
        .serve(router(state).into_make_service())
        .await
}

/// Serves the API over plain HTTP. Only for a developer machine, and only when
/// `SPLIT_BRAIN_INSECURE_HTTP=true` was set.
pub async fn serve_insecure(
    state: std::sync::Arc<state::AppState>,
    listener: TcpListener,
    handle: Handle<std::net::SocketAddr>,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    axum_server::from_tcp(listener)?
        .handle(handle)
        .serve(router(state).into_make_service())
        .await
}
