use std::{net::TcpListener, process::ExitCode};

use axum_server::Handle;
use split_brain_api::{SHUTDOWN_GRACE, config::Config, serve, tls};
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
    let certificate = tls::Certificate::load(config.tls_cert, config.tls_key).await?;
    let listener = TcpListener::bind(config.listen)?;
    tracing::info!(address = %listener.local_addr()?, "serving HTTPS");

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

    let tls_config = certificate.config();
    tokio::spawn(certificate.watch(tls::RELOAD_INTERVAL));
    serve(listener, tls_config, handle).await?;
    Ok(())
}
