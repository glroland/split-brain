//! Settings, read from environment variables.

use std::{net::SocketAddr, path::PathBuf};

pub struct Config {
    pub listen: SocketAddr,
    pub transport: Transport,
}

pub enum Transport {
    Https {
        cert: PathBuf,
        key: PathBuf,
    },
    /// Plain HTTP, for running on a developer machine only. It must be asked
    /// for by name, so a deployment cannot end up on it by leaving out a
    /// certificate.
    InsecureHttp,
}

const DEFAULT_LISTEN: &str = "0.0.0.0:8443";

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let path = |name: &str| {
            get(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let required = |name: &str| path(name).ok_or_else(|| format!("{name} must be set"));
        let listen = get("SPLIT_BRAIN_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.into());
        let listen: SocketAddr = listen
            .parse()
            .map_err(|err| format!("SPLIT_BRAIN_LISTEN {listen:?}: {err}"))?;
        let transport = if get("SPLIT_BRAIN_INSECURE_HTTP").as_deref() == Some("true") {
            if path("SPLIT_BRAIN_TLS_CERT").is_some() || path("SPLIT_BRAIN_TLS_KEY").is_some() {
                return Err(
                    "SPLIT_BRAIN_INSECURE_HTTP cannot be combined with a TLS certificate".into(),
                );
            }
            Transport::InsecureHttp
        } else {
            Transport::Https {
                cert: required("SPLIT_BRAIN_TLS_CERT")?,
                key: required("SPLIT_BRAIN_TLS_KEY")?,
            }
        };
        Ok(Self { listen, transport })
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
        assert!(matches!(config.transport, Transport::Https { .. }));
    }

    #[test]
    fn plain_http_must_be_asked_for_by_name() {
        let config = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true")]).unwrap();
        assert!(matches!(config.transport, Transport::InsecureHttp));
        for value in ["1", "yes", "false", ""] {
            let error = load(&[("SPLIT_BRAIN_INSECURE_HTTP", value)]).err().unwrap();
            assert!(error.contains("SPLIT_BRAIN_TLS_CERT"), "{value}: {error}");
        }
    }

    #[test]
    fn plain_http_with_a_certificate_is_ambiguous() {
        let error = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_TLS_CERT", "/tls/tls.crt"),
        ])
        .err()
        .unwrap();
        assert!(error.contains("cannot be combined"), "{error}");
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
