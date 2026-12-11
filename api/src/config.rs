//! Settings, read from environment variables.

use std::{net::SocketAddr, path::PathBuf};

pub struct Config {
    pub listen: SocketAddr,
    pub tls_cert: PathBuf,
    pub tls_key: PathBuf,
}

const DEFAULT_LISTEN: &str = "0.0.0.0:8443";

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let required = |name: &str| {
            get(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| format!("{name} must be set"))
        };
        let listen = get("SPLIT_BRAIN_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.into());
        Ok(Self {
            listen: listen
                .parse()
                .map_err(|err| format!("SPLIT_BRAIN_LISTEN {listen:?}: {err}"))?,
            tls_cert: required("SPLIT_BRAIN_TLS_CERT")?,
            tls_key: required("SPLIT_BRAIN_TLS_KEY")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(vars: &[(&str, &str)]) -> Result<Config, String> {
        Config::from_lookup(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn listens_on_an_unprivileged_port_by_default() {
        let config = load(&[
            ("SPLIT_BRAIN_TLS_CERT", "/tls/tls.crt"),
            ("SPLIT_BRAIN_TLS_KEY", "/tls/tls.key"),
        ])
        .unwrap();
        assert_eq!(config.listen.port(), 8443);
    }

    #[test]
    fn refuses_to_start_without_a_certificate() {
        let error = load(&[]).err().unwrap();
        assert!(error.contains("SPLIT_BRAIN_TLS_CERT"), "{error}");
    }

    #[test]
    fn rejects_a_bad_listen_address() {
        let error = load(&[("SPLIT_BRAIN_LISTEN", "nonsense")]).err().unwrap();
        assert!(error.contains("SPLIT_BRAIN_LISTEN"), "{error}");
    }
}
