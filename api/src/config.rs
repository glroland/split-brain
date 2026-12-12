//! Settings, read from environment variables.

use std::{net::SocketAddr, path::PathBuf};

pub struct Config {
    pub listen: SocketAddr,
    pub transport: Transport,
    /// The root directory: `system.db` and `domains/`.
    pub data_dir: PathBuf,
    pub auth: AuthConfig,
}

#[derive(Clone, Debug)]
pub struct AuthConfig {
    /// The realm's URL, which tokens must name as their issuer.
    pub issuer: String,
    /// What tokens must be issued for.
    pub audience: String,
    /// The only client whose tokens carry a user's full role and system admin.
    pub web_client: String,
    /// A certificate authority to trust when fetching signing keys.
    pub ca_file: Option<PathBuf>,
    /// The longest an access token may live, in seconds.
    pub max_token_lifetime: u64,
}

impl AuthConfig {
    pub fn keys_url(&self) -> String {
        format!("{}/protocol/openid-connect/certs", self.issuer)
    }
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
const DEFAULT_MAX_TOKEN_LIFETIME: u64 = 300;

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
        let text = |name: &str| get(name).filter(|value| !value.is_empty());
        let url = required_text(&text, "SPLIT_BRAIN_KEYCLOAK_URL")?;
        let realm = required_text(&text, "SPLIT_BRAIN_KEYCLOAK_REALM")?;
        let max_token_lifetime = match text("SPLIT_BRAIN_MAX_TOKEN_LIFETIME") {
            None => DEFAULT_MAX_TOKEN_LIFETIME,
            Some(value) => value
                .parse()
                .ok()
                .filter(|seconds| *seconds > 0)
                .ok_or_else(|| {
                    format!("SPLIT_BRAIN_MAX_TOKEN_LIFETIME {value:?} is not a number of seconds")
                })?,
        };
        let auth = AuthConfig {
            issuer: format!("{}/realms/{realm}", url.trim_end_matches('/')),
            audience: text("SPLIT_BRAIN_API_CLIENT_ID").unwrap_or_else(|| "split-brain-api".into()),
            web_client: text("SPLIT_BRAIN_WEB_CLIENT_ID")
                .unwrap_or_else(|| "split-brain-web".into()),
            ca_file: path("SPLIT_BRAIN_KEYCLOAK_CA_FILE"),
            max_token_lifetime,
        };
        Ok(Self {
            listen,
            transport,
            data_dir: required("SPLIT_BRAIN_DATA_DIR")?,
            auth,
        })
    }
}

fn required_text(text: &impl Fn(&str) -> Option<String>, name: &str) -> Result<String, String> {
    text(name).ok_or_else(|| format!("{name} must be set"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: [(&str, &str); 3] = [
        ("SPLIT_BRAIN_DATA_DIR", "/var/lib/split-brain"),
        ("SPLIT_BRAIN_KEYCLOAK_URL", "https://keycloak.example.com/"),
        ("SPLIT_BRAIN_KEYCLOAK_REALM", "split-brain"),
    ];

    fn load(vars: &[(&str, &str)]) -> Result<Config, String> {
        Config::from_lookup(|name| {
            vars.iter()
                .chain(BASE.iter())
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn auth_defaults_and_issuer() {
        let config = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true")]).unwrap();
        assert_eq!(
            config.auth.issuer,
            "https://keycloak.example.com/realms/split-brain"
        );
        assert_eq!(config.auth.audience, "split-brain-api");
        assert_eq!(config.auth.web_client, "split-brain-web");
        assert_eq!(config.auth.max_token_lifetime, 300);
        assert!(
            config
                .auth
                .keys_url()
                .ends_with("/protocol/openid-connect/certs")
        );
    }

    #[test]
    fn keycloak_and_data_settings_are_required() {
        for missing in [
            "SPLIT_BRAIN_DATA_DIR",
            "SPLIT_BRAIN_KEYCLOAK_URL",
            "SPLIT_BRAIN_KEYCLOAK_REALM",
        ] {
            let error = Config::from_lookup(|name| {
                if name == missing {
                    None
                } else if name == "SPLIT_BRAIN_INSECURE_HTTP" {
                    Some("true".into())
                } else {
                    BASE.iter()
                        .find(|(key, _)| *key == name)
                        .map(|(_, v)| v.to_string())
                }
            })
            .err()
            .unwrap();
            assert!(error.contains(missing), "{error}");
        }
    }

    #[test]
    fn rejects_a_bad_token_lifetime() {
        for value in ["0", "five", "-1"] {
            let error = load(&[
                ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
                ("SPLIT_BRAIN_MAX_TOKEN_LIFETIME", value),
            ])
            .err()
            .unwrap();
            assert!(error.contains("SPLIT_BRAIN_MAX_TOKEN_LIFETIME"), "{error}");
        }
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
