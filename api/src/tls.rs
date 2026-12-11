//! Server certificate loading and reloading.
//!
//! OpenShift replaces service certificates before they expire, so the API
//! picks up new files without a restart.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use axum_server::tls_rustls::RustlsConfig;

pub const RELOAD_INTERVAL: Duration = Duration::from_secs(60);

pub struct Certificate {
    cert_path: PathBuf,
    key_path: PathBuf,
    loaded: (Vec<u8>, Vec<u8>),
    config: RustlsConfig,
}

impl Certificate {
    pub async fn load(cert_path: PathBuf, key_path: PathBuf) -> io::Result<Self> {
        let loaded = read(&cert_path, &key_path).await?;
        let config = RustlsConfig::from_pem(loaded.0.clone(), loaded.1.clone()).await?;
        Ok(Self {
            cert_path,
            key_path,
            loaded,
            config,
        })
    }

    pub fn config(&self) -> RustlsConfig {
        self.config.clone()
    }

    /// Applies the files on disk if they changed. On error the previous
    /// certificate stays in use.
    pub async fn reload_if_changed(&mut self) -> io::Result<bool> {
        let current = read(&self.cert_path, &self.key_path).await?;
        if current == self.loaded {
            return Ok(false);
        }
        self.config
            .reload_from_pem(current.0.clone(), current.1.clone())
            .await?;
        self.loaded = current;
        Ok(true)
    }

    pub async fn watch(mut self, interval: Duration) {
        loop {
            tokio::time::sleep(interval).await;
            match self.reload_if_changed().await {
                Ok(true) => tracing::info!("reloaded the server certificate"),
                Ok(false) => {}
                Err(err) => tracing::warn!(%err, "could not reload the server certificate"),
            }
        }
    }
}

async fn read(cert: &Path, key: &Path) -> io::Result<(Vec<u8>, Vec<u8>)> {
    Ok((read_file(cert).await?, read_file(key).await?))
}

async fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    tokio::fs::read(path)
        .await
        .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", path.display())))
}
