use std::{net::TcpListener, process::ExitCode};

use axum_server::Handle;
use split_brain_api::{
    SHUTDOWN_GRACE,
    config::{Config, Transport},
    serve, serve_insecure, state, tls,
};
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let state = state::AppState::open(&config)?;
    let listener = TcpListener::bind(config.listen)?;

    let handle = Handle::new();
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let shutdown = handle.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        tracing::info!("shutting down");
        shutdown.graceful_shutdown(Some(SHUTDOWN_GRACE));
    });

    match config.transport {
        Transport::Https { cert, key } => {
            let certificate = tls::Certificate::load(cert, key).await?;
            tracing::info!(address = %listener.local_addr()?, "serving HTTPS");
            let tls_config = certificate.config();
            tokio::spawn(certificate.watch(tls::RELOAD_INTERVAL));
            serve(state, listener, tls_config, handle).await?;
        }
        Transport::InsecureHttp => {
            tracing::warn!(
                address = %listener.local_addr()?,
                "serving plain HTTP. This is for local development only"
            );
            serve_insecure(state, listener, handle).await?;
        }
    }
    Ok(())
}
