use std::{net::TcpListener, process::ExitCode, sync::Arc};

use axum_server::{Handle, tls_rustls::RustlsConfig};
use split_brain_mcp::{
    SHUTDOWN_GRACE,
    api::Api,
    config::{Config, Transport},
    router,
};
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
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
    let api = Arc::new(Api::new(&config.api_url, config.api_ca_file.as_deref())?);
    let shutdown = CancellationToken::new();
    let app = router(api, config.allowed_hosts.clone(), shutdown.clone());
    let listener = TcpListener::bind(config.listen)?;
    listener.set_nonblocking(true)?;

    let handle = Handle::new();
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let stop = handle.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        tracing::info!("shutting down");
        shutdown.cancel();
        stop.graceful_shutdown(Some(SHUTDOWN_GRACE));
    });

    match config.transport {
        Transport::Https { cert, key } => {
            let tls = RustlsConfig::from_pem_file(cert, key).await?;
            tracing::info!(address = %listener.local_addr()?, "serving HTTPS");
            axum_server::from_tcp_rustls(listener, tls)?
                .handle(handle)
                .serve(app.into_make_service())
                .await?;
        }
        Transport::InsecureHttp => {
            tracing::warn!(
                address = %listener.local_addr()?,
                "serving plain HTTP. This is for local development only"
            );
            axum_server::from_tcp(listener)?
                .handle(handle)
                .serve(app.into_make_service())
                .await?;
        }
    }
    Ok(())
}
