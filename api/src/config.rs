//! Settings, read from environment variables.

use std::{net::SocketAddr, path::PathBuf, time::Duration};

pub struct Config {
    pub listen: SocketAddr,
    pub transport: Transport,
    /// The root directory: `system.db` and `domains/`.
    pub data_dir: PathBuf,
    pub auth: AuthConfig,
    /// Absent when no backup share is configured.
    pub backup: Option<BackupConfig>,
    /// Absent when no model endpoint is configured, which turns chat off.
    pub chat: Option<ChatConfig>,
    /// The origins (such as `https://web.example.com`) whose pages may call
    /// the API from a browser. Empty means none, so the web app must share
    /// the API's host name.
    pub allowed_origins: Vec<String>,
}

/// The OpenAI-compatible endpoint the chat talks to. Never assumed to be
/// `api.openai.com`: the address has no default.
#[derive(Clone, Debug)]
pub struct ChatConfig {
    /// The endpoint's base address, such as `https://models.example.com/v1`.
    pub base_url: String,
    /// The model's name as that server calls it.
    pub model: String,
    /// Sent as a bearer token. Local servers often need none.
    pub api_key: Option<String>,
    /// A certificate authority to trust, for an endpoint with a private one.
    pub ca_file: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct BackupConfig {
    /// The mounted file share that backups are written to.
    pub dir: PathBuf,
    pub schedule: Schedule,
    /// An age public key. Backups are encrypted when it is set.
    pub age_public_key: Option<String>,
    /// Backups older than this many days are deleted.
    pub retention_days: u32,
}

/// When backups run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    /// Every day at this UTC time.
    Daily {
        hour: u8,
        minute: u8,
    },
    Every(Duration),
}

impl Schedule {
    /// `HH:MM` (UTC, every day) or `every <number><s|m|h>`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("every ") {
            let rest = rest.trim();
            let (number, unit) = rest.split_at(rest.len().saturating_sub(1));
            let seconds = match unit {
                "s" => 1,
                "m" => 60,
                "h" => 3600,
                _ => return Err(format!("{text:?}: use s, m or h after the number")),
            };
            let number: u64 = number
                .trim()
                .parse()
                .ok()
                .filter(|number| *number > 0)
                .ok_or_else(|| format!("{text:?}: not a number"))?;
            return Ok(Self::Every(Duration::from_secs(number * seconds)));
        }
        let (hour, minute) = text
            .split_once(':')
            .ok_or_else(|| format!("{text:?}: use HH:MM or every <number><s|m|h>"))?;
        match (hour.parse::<u8>(), minute.parse::<u8>()) {
            (Ok(hour), Ok(minute)) if hour < 24 && minute < 60 => Ok(Self::Daily { hour, minute }),
            _ => Err(format!("{text:?}: not a time of day")),
        }
    }

    /// How long to wait from `now` until the next run.
    pub fn until_next(&self, now: time::OffsetDateTime) -> Duration {
        match *self {
            Self::Every(every) => every,
            Self::Daily { hour, minute } => {
                let Ok(at) = time::Time::from_hms(hour, minute, 0) else {
                    return Duration::from_secs(3600);
                };
                let mut next = now.replace_time(at);
                if next <= now {
                    next += time::Duration::days(1);
                }
                Duration::try_from(next - now).unwrap_or(Duration::from_secs(3600))
            }
        }
    }
}

impl std::fmt::Display for Schedule {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Daily { hour, minute } => write!(f, "{hour:02}:{minute:02} UTC daily"),
            Self::Every(every) => write!(f, "every {}s", every.as_secs()),
        }
    }
}

const DEFAULT_BACKUP_SCHEDULE: &str = "02:00";
const DEFAULT_RETENTION_DAYS: u32 = 30;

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
    /// The same for an agent's own token, which may live longer.
    pub max_agent_token_lifetime: u64,
    /// Accept the fixed dev tokens instead of Keycloak's, for a developer
    /// machine only. `from_env` allows it on a loopback address alone.
    pub dev_sign_in: bool,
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
const DEFAULT_MAX_AGENT_TOKEN_LIFETIME: u64 = 8 * 60 * 60;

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
        let dev_sign_in = text("SPLIT_BRAIN_DEV_SIGN_IN").as_deref() == Some("true");
        if dev_sign_in && !cfg!(debug_assertions) {
            return Err(
                "SPLIT_BRAIN_DEV_SIGN_IN needs a debug build; this is a release build".into(),
            );
        }
        if dev_sign_in && !listen.ip().is_loopback() {
            return Err(format!(
                "SPLIT_BRAIN_DEV_SIGN_IN is for a developer machine: \
                 SPLIT_BRAIN_LISTEN must be a loopback address, not {listen}"
            ));
        }
        // The dev sign-in asks Keycloak nothing, but sign-ins are recorded
        // against an issuer. The local Keycloak's keeps one set of users.
        let keycloak = |name: &str, dev: &str| match text(name) {
            None if dev_sign_in => Ok(dev.to_string()),
            _ => required_text(&text, name),
        };
        let url = keycloak("SPLIT_BRAIN_KEYCLOAK_URL", "https://localhost:8444")?;
        let realm = keycloak("SPLIT_BRAIN_KEYCLOAK_REALM", "split-brain")?;
        let seconds = |name: &str, default: u64| match text(name) {
            None => Ok(default),
            Some(value) => value
                .parse()
                .ok()
                .filter(|seconds| *seconds > 0)
                .ok_or_else(|| format!("{name} {value:?} is not a number of seconds")),
        };
        let max_token_lifetime =
            seconds("SPLIT_BRAIN_MAX_TOKEN_LIFETIME", DEFAULT_MAX_TOKEN_LIFETIME)?;
        let max_agent_token_lifetime = seconds(
            "SPLIT_BRAIN_MAX_AGENT_TOKEN_LIFETIME",
            DEFAULT_MAX_AGENT_TOKEN_LIFETIME,
        )?;
        let auth = AuthConfig {
            issuer: format!("{}/realms/{realm}", url.trim_end_matches('/')),
            audience: text("SPLIT_BRAIN_API_CLIENT_ID").unwrap_or_else(|| "split-brain-api".into()),
            web_client: text("SPLIT_BRAIN_WEB_CLIENT_ID")
                .unwrap_or_else(|| "split-brain-web".into()),
            ca_file: path("SPLIT_BRAIN_KEYCLOAK_CA_FILE"),
            max_token_lifetime,
            max_agent_token_lifetime,
            dev_sign_in,
        };
        let backup = backup_from(&path, &text)?;
        let insecure = matches!(transport, Transport::InsecureHttp);
        let chat = chat_from(&path, &text, insecure)?;
        let allowed_origins = origins_from(&text, insecure)?;
        Ok(Self {
            listen,
            transport,
            data_dir: required("SPLIT_BRAIN_DATA_DIR")?,
            auth,
            backup,
            chat,
            allowed_origins,
        })
    }
}

/// `SPLIT_BRAIN_ALLOWED_ORIGINS`: comma-separated origins, each exactly as a
/// browser sends it in `Origin` (scheme, host and optional port; no path).
fn origins_from(
    text: &impl Fn(&str) -> Option<String>,
    insecure: bool,
) -> Result<Vec<String>, String> {
    const NAME: &str = "SPLIT_BRAIN_ALLOWED_ORIGINS";
    let Some(value) = text(NAME) else {
        return Ok(Vec::new());
    };
    let mut origins = Vec::new();
    for origin in value.split(',').map(str::trim).filter(|o| !o.is_empty()) {
        let rest = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://").filter(|_| insecure))
            .ok_or_else(|| {
                format!(
                    "{NAME} {origin:?} must start with https:// \
                     (http:// only with SPLIT_BRAIN_INSECURE_HTTP=true)"
                )
            })?;
        let plain = !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        if !plain {
            return Err(format!(
                "{NAME} {origin:?} must be an origin: scheme, host and optional port, no path"
            ));
        }
        origins.push(origin.to_string());
    }
    Ok(origins)
}

fn backup_from(
    path: &impl Fn(&str) -> Option<PathBuf>,
    text: &impl Fn(&str) -> Option<String>,
) -> Result<Option<BackupConfig>, String> {
    const OTHERS: [&str; 3] = [
        "SPLIT_BRAIN_BACKUP_SCHEDULE",
        "SPLIT_BRAIN_BACKUP_AGE_PUBLIC_KEY",
        "SPLIT_BRAIN_BACKUP_RETENTION_DAYS",
    ];
    let Some(dir) = path("SPLIT_BRAIN_BACKUP_DIR") else {
        // Backup settings without a share would silently back up nothing.
        return match OTHERS.iter().find(|name| text(name).is_some()) {
            Some(name) => Err(format!("{name} is set but SPLIT_BRAIN_BACKUP_DIR is not")),
            None => Ok(None),
        };
    };
    let schedule =
        text("SPLIT_BRAIN_BACKUP_SCHEDULE").unwrap_or_else(|| DEFAULT_BACKUP_SCHEDULE.into());
    let schedule =
        Schedule::parse(&schedule).map_err(|err| format!("SPLIT_BRAIN_BACKUP_SCHEDULE {err}"))?;
    let age_public_key = text("SPLIT_BRAIN_BACKUP_AGE_PUBLIC_KEY");
    if let Some(key) = &age_public_key {
        crate::backup::recipient(key)
            .map_err(|err| format!("SPLIT_BRAIN_BACKUP_AGE_PUBLIC_KEY: {err}"))?;
    }
    let retention_days = match text("SPLIT_BRAIN_BACKUP_RETENTION_DAYS") {
        None => DEFAULT_RETENTION_DAYS,
        Some(value) => value.parse().ok().filter(|days| *days > 0).ok_or_else(|| {
            format!("SPLIT_BRAIN_BACKUP_RETENTION_DAYS {value:?} is not a number of days")
        })?,
    };
    Ok(Some(BackupConfig {
        dir,
        schedule,
        age_public_key,
        retention_days,
    }))
}

/// Chat is off unless the endpoint and model are both given. Half a setup is
/// an error, so a typo does not quietly turn the chat off.
fn chat_from(
    path: &impl Fn(&str) -> Option<PathBuf>,
    text: &impl Fn(&str) -> Option<String>,
    insecure: bool,
) -> Result<Option<ChatConfig>, String> {
    const OTHERS: [&str; 3] = [
        "SPLIT_BRAIN_CHAT_MODEL",
        "SPLIT_BRAIN_CHAT_API_KEY",
        "SPLIT_BRAIN_CHAT_CA_FILE",
    ];
    let Some(base_url) = text("SPLIT_BRAIN_CHAT_BASE_URL") else {
        return match OTHERS.iter().find(|name| text(name).is_some()) {
            Some(name) => Err(format!(
                "{name} is set but SPLIT_BRAIN_CHAT_BASE_URL is not"
            )),
            None => Ok(None),
        };
    };
    let base_url = base_url.trim_end_matches('/').to_string();
    let secure = base_url.starts_with("https://");
    let plain = base_url.starts_with("http://");
    if !(secure || plain && insecure) {
        return Err(format!(
            "SPLIT_BRAIN_CHAT_BASE_URL {base_url:?} must start with https:// \
             (http:// only with SPLIT_BRAIN_INSECURE_HTTP=true)"
        ));
    }
    Ok(Some(ChatConfig {
        base_url,
        model: required_text(text, "SPLIT_BRAIN_CHAT_MODEL")?,
        api_key: text("SPLIT_BRAIN_CHAT_API_KEY"),
        ca_file: path("SPLIT_BRAIN_CHAT_CA_FILE"),
    }))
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
    fn allowed_origins_are_exact_origins() {
        let config = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true")]).unwrap();
        assert!(config.allowed_origins.is_empty());
        let config = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            (
                "SPLIT_BRAIN_ALLOWED_ORIGINS",
                "https://web.example.com, http://localhost:5173",
            ),
        ])
        .unwrap();
        assert_eq!(
            config.allowed_origins,
            ["https://web.example.com", "http://localhost:5173"]
        );
        for bad in [
            "https://web.example.com/",
            "https://web.example.com/app",
            "https://",
            "*",
            "web.example.com",
            "http://localhost:5173",
        ] {
            let secure = [
                ("SPLIT_BRAIN_TLS_CERT", "/tls/tls.crt"),
                ("SPLIT_BRAIN_TLS_KEY", "/tls/tls.key"),
                ("SPLIT_BRAIN_ALLOWED_ORIGINS", bad),
            ];
            let error = load(&secure).err().unwrap();
            assert!(
                error.contains("SPLIT_BRAIN_ALLOWED_ORIGINS"),
                "{bad}: {error}"
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_sign_in_is_for_loopback_only_and_needs_no_keycloak() {
        let load = |listen: Option<&str>| {
            Config::from_lookup(|name| match name {
                "SPLIT_BRAIN_DATA_DIR" => Some("/data".into()),
                "SPLIT_BRAIN_INSECURE_HTTP" | "SPLIT_BRAIN_DEV_SIGN_IN" => Some("true".into()),
                "SPLIT_BRAIN_LISTEN" => listen.map(Into::into),
                _ => None,
            })
        };
        let config = load(Some("127.0.0.1:8443")).unwrap();
        assert!(config.auth.dev_sign_in);
        assert_eq!(
            config.auth.issuer,
            "https://localhost:8444/realms/split-brain"
        );
        for listen in [None, Some("0.0.0.0:8443"), Some("10.0.0.5:8443")] {
            let error = load(listen).err().unwrap();
            assert!(error.contains("SPLIT_BRAIN_DEV_SIGN_IN"), "{error}");
        }
    }

    #[test]
    fn auth_defaults_and_issuer() {
        let config = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true")]).unwrap();
        assert_eq!(
            config.auth.issuer,
            "https://keycloak.example.com/realms/split-brain"
        );
        assert!(!config.auth.dev_sign_in);
        assert_eq!(config.auth.audience, "split-brain-api");
        assert_eq!(config.auth.web_client, "split-brain-web");
        assert_eq!(config.auth.max_token_lifetime, 300);
        assert_eq!(config.auth.max_agent_token_lifetime, 28800);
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
        for name in [
            "SPLIT_BRAIN_MAX_TOKEN_LIFETIME",
            "SPLIT_BRAIN_MAX_AGENT_TOKEN_LIFETIME",
        ] {
            for value in ["0", "five", "-1"] {
                let error = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true"), (name, value)])
                    .err()
                    .unwrap();
                assert!(error.contains(name), "{error}");
            }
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
    fn backups_are_off_without_a_share_and_refuse_half_a_setup() {
        let config = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true")]).unwrap();
        assert!(config.backup.is_none());
        let error = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_BACKUP_AGE_PUBLIC_KEY", "age1x"),
        ])
        .err()
        .unwrap();
        assert!(error.contains("SPLIT_BRAIN_BACKUP_DIR"), "{error}");
    }

    #[test]
    fn backup_defaults_and_bad_values() {
        let on = [
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_BACKUP_DIR", "/backups"),
        ];
        let backup = load(&on).unwrap().backup.unwrap();
        assert_eq!(backup.schedule, Schedule::Daily { hour: 2, minute: 0 });
        assert_eq!(backup.retention_days, 30);
        assert!(backup.age_public_key.is_none());
        for (name, value) in [
            ("SPLIT_BRAIN_BACKUP_SCHEDULE", "tomorrow"),
            ("SPLIT_BRAIN_BACKUP_RETENTION_DAYS", "0"),
            ("SPLIT_BRAIN_BACKUP_AGE_PUBLIC_KEY", "not a key"),
        ] {
            let mut vars = on.to_vec();
            vars.push((name, value));
            let error = load(&vars).err().unwrap();
            assert!(error.contains(name), "{error}");
        }
    }

    #[test]
    fn chat_is_off_without_an_endpoint_and_refuses_half_a_setup() {
        let config = load(&[("SPLIT_BRAIN_INSECURE_HTTP", "true")]).unwrap();
        assert!(config.chat.is_none());
        let error = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_CHAT_MODEL", "m"),
        ])
        .err()
        .unwrap();
        assert!(error.contains("SPLIT_BRAIN_CHAT_BASE_URL"), "{error}");
        let error = load(&[
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            ("SPLIT_BRAIN_CHAT_BASE_URL", "https://models.example.com/v1"),
        ])
        .err()
        .unwrap();
        assert!(error.contains("SPLIT_BRAIN_CHAT_MODEL"), "{error}");
    }

    #[test]
    fn chat_settings_and_the_https_rule() {
        let on = [
            ("SPLIT_BRAIN_INSECURE_HTTP", "true"),
            (
                "SPLIT_BRAIN_CHAT_BASE_URL",
                "https://models.example.com/v1/",
            ),
            ("SPLIT_BRAIN_CHAT_MODEL", "some-model"),
        ];
        let chat = load(&on).unwrap().chat.unwrap();
        assert_eq!(chat.base_url, "https://models.example.com/v1");
        assert_eq!(chat.model, "some-model");
        assert!(chat.api_key.is_none());

        // Plain HTTP to a model only on a developer machine.
        let plain = |insecure: bool| {
            let mut vars = vec![
                ("SPLIT_BRAIN_CHAT_BASE_URL", "http://localhost:11434/v1"),
                ("SPLIT_BRAIN_CHAT_MODEL", "m"),
            ];
            if insecure {
                vars.push(("SPLIT_BRAIN_INSECURE_HTTP", "true"));
            } else {
                vars.push(("SPLIT_BRAIN_TLS_CERT", "/c"));
                vars.push(("SPLIT_BRAIN_TLS_KEY", "/k"));
            }
            load(&vars)
        };
        assert!(plain(true).unwrap().chat.is_some());
        assert!(
            plain(false)
                .err()
                .unwrap()
                .contains("SPLIT_BRAIN_CHAT_BASE_URL")
        );
    }

    #[test]
    fn schedules() {
        assert_eq!(
            Schedule::parse("23:30").unwrap(),
            Schedule::Daily {
                hour: 23,
                minute: 30
            }
        );
        assert_eq!(
            Schedule::parse("every 6h").unwrap(),
            Schedule::Every(Duration::from_secs(21600))
        );
        for bad in ["24:00", "12:60", "every 0h", "every 5d", "every h", "noon"] {
            assert!(Schedule::parse(bad).is_err(), "{bad}");
        }
        let now = time::macros::datetime!(2026-12-10 01:00 UTC);
        let daily = Schedule::Daily { hour: 2, minute: 0 };
        assert_eq!(daily.until_next(now), Duration::from_secs(3600));
        let after = time::macros::datetime!(2026-12-10 02:00 UTC);
        assert_eq!(daily.until_next(after), Duration::from_secs(86400));
    }

    #[test]
    fn rejects_a_bad_listen_address() {
        let error = load(&[("SPLIT_BRAIN_LISTEN", "nonsense")]).err().unwrap();
        assert!(error.contains("SPLIT_BRAIN_LISTEN"), "{error}");
    }
}
