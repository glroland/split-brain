use std::{net::TcpListener, process::ExitCode};

use axum_server::Handle;
use split_brain_api::{
    SHUTDOWN_GRACE, backup,
    config::{Config, Transport},
    restore, serve, serve_insecure, state, tls,
};
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("restore") {
        return restore(&args[1..]);
    }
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

/// `split-brain-api restore`: runs once and exits, without starting the server.
fn restore(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{}", restore::USAGE);
        return ExitCode::SUCCESS;
    }
    let options = match restore::Options::parse(args, |name| std::env::var(name).ok()) {
        Ok(options) => options,
        Err(err) => {
            eprintln!("{err}\n\n{}", restore::USAGE);
            return ExitCode::from(2);
        }
    };
    match restore::run(&options, &mut |line| println!("{line}")) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("restore failed: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let state = state::AppState::open(&config)?;
    if backup::spawn(state.clone()).is_some() {
        tracing::info!("backups are scheduled");
    }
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
