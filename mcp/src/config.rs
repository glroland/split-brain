//! Settings, read from the environment.

use std::{net::SocketAddr, path::PathBuf};

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8445";

#[derive(Debug, PartialEq, Eq)]
pub enum Transport {
    Https {
        cert: PathBuf,
        key: PathBuf,
    },
    /// Plain HTTP, for a developer machine only.
    InsecureHttp,
}

#[derive(Debug)]
pub struct Config {
    pub listen: SocketAddr,
    pub transport: Transport,
    /// The REST API's address, without `/api/v1`.
    pub api_url: String,
    /// An extra certificate authority to trust when calling the API.
    pub api_ca_file: Option<PathBuf>,
    /// `Host` values accepted. Loopback only unless set.
    pub allowed_hosts: Vec<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let text = |name: &str| {
            get(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let path = |name: &str| text(name).map(PathBuf::from);
        let required = |name: &str| text(name).ok_or_else(|| format!("{name} is not set"));

        let listen = text("SPLIT_BRAIN_MCP_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.into());
        let listen = listen
            .parse()
            .map_err(|err| format!("SPLIT_BRAIN_MCP_LISTEN {listen:?}: {err}"))?;

        let insecure = text("SPLIT_BRAIN_INSECURE_HTTP").as_deref() == Some("true");
        let transport = if insecure {
            if path("SPLIT_BRAIN_TLS_CERT").is_some() || path("SPLIT_BRAIN_TLS_KEY").is_some() {
                return Err(
                    "SPLIT_BRAIN_INSECURE_HTTP cannot be combined with a TLS certificate".into(),
                );
            }
            Transport::InsecureHttp
        } else {
            Transport::Https {
                cert: path("SPLIT_BRAIN_TLS_CERT")
                    .ok_or("SPLIT_BRAIN_TLS_CERT is not set (or set SPLIT_BRAIN_INSECURE_HTTP=true for local development)")?,
                key: path("SPLIT_BRAIN_TLS_KEY").ok_or("SPLIT_BRAIN_TLS_KEY is not set")?,
            }
        };

        let api_url = required("SPLIT_BRAIN_MCP_API_URL")?;
        let api_url = api_url.trim_end_matches('/').to_string();
        let scheme_ok =
            api_url.starts_with("https://") || (insecure && api_url.starts_with("http://"));
        if !scheme_ok {
            return Err(format!(
                "SPLIT_BRAIN_MCP_API_URL {api_url:?} must start with https:// (http:// only with SPLIT_BRAIN_INSECURE_HTTP=true)"
            ));
        }

        let allowed_hosts = text("SPLIT_BRAIN_MCP_ALLOWED_HOSTS")
            .map(|hosts| {
                hosts
                    .split(',')
                    .map(|host| host.trim().to_string())
                    .filter(|host| !host.is_empty())
                    .collect()
            })
            .unwrap_or_else(|| vec!["localhost".into(), "127.0.0.1".into(), "::1".into()]);

        Ok(Self {
            listen,
            transport,
            api_url,
            api_ca_file: path("SPLIT_BRAIN_MCP_API_CA_FILE"),
            allowed_hosts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(pairs: &[(&str, &str)]) -> Result<Config, String> {
        Config::from_lookup(|name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn local_development_needs_the_api_address_and_the_insecure_flag() {
        let config = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_MCP_API_URL", "http://localhost:8443/"),
        ])
        .unwrap();
        assert_eq!(config.transport, Transport::InsecureHttp);
        assert_eq!(config.api_url, "http://localhost:8443");
        assert_eq!(config.listen.port(), 8445);
        assert!(config.allowed_hosts.contains(&"localhost".to_string()));
    }

    #[test]
    fn https_is_required_unless_asked_for_by_name() {
        let error = load(&[("SPLIT_BRAIN_MCP_API_URL", "https://api:8443")]).unwrap_err();
        assert!(error.contains("SPLIT_BRAIN_TLS_CERT"), "{error}");

        let error = load(&[
            ("SPLIT_BRAIN_TLS_CERT", "/tls/tls.crt"),
            ("SPLIT_BRAIN_TLS_KEY", "/tls/tls.key"),
            ("SPLIT_BRAIN_MCP_API_URL", "http://api:8443"),
        ])
        .unwrap_err();
        assert!(error.contains("https://"), "{error}");

        let config = load(&[
            ("SPLIT_BRAIN_TLS_CERT", "/tls/tls.crt"),
            ("SPLIT_BRAIN_TLS_KEY", "/tls/tls.key"),
            ("SPLIT_BRAIN_MCP_API_URL", "https://api:8443"),
            ("SPLIT_BRAIN_MCP_ALLOWED_HOSTS", "mcp.example.com, mcp"),
        ])
        .unwrap();
        assert_eq!(config.allowed_hosts, ["mcp.example.com", "mcp"]);
    }

    #[test]
    fn the_insecure_flag_and_a_certificate_do_not_mix() {
        let error = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_TLS_CERT", "/tls/tls.crt"),
            ("SPLIT_BRAIN_MCP_API_URL", "http://localhost:8443"),
        ])
        .unwrap_err();
        assert!(error.contains("cannot be combined"), "{error}");
    }
}
