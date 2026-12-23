//! Checks bearer tokens against the realm's signing keys and works out who is
//! calling.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::Deserialize;
use tokio::sync::RwLock;

use crate::{config::AuthConfig, error::ApiError};

pub const SYSTEM_ADMIN_ROLE: &str = "split-brain-system-admin";
pub const AGENT_CLIENT_PREFIX: &str = "split-brain-agent-";
const CLOCK_LEEWAY: u64 = 30;
/// An unknown key ID triggers a refetch of the keys, at most this often.
const KEY_REFETCH_INTERVAL: Duration = Duration::from_secs(60);
const ALGORITHMS: [Algorithm; 6] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::ES256,
    Algorithm::ES384,
];

#[derive(Debug, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub exp: u64,
    pub iat: Option<u64>,
    pub azp: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub preferred_username: Option<String>,
    #[serde(default)]
    pub resource_access: HashMap<String, ClientRoles>,
}

impl Claims {
    /// Whether Keycloak issued this to `client` on the client's own credentials.
    fn is_own_token_of(&self, client: &str) -> bool {
        self.preferred_username.as_deref() == Some(format!("service-account-{client}").as_str())
    }

    /// Whether this is an agent's own token, rather than a person's.
    fn is_agents_own(&self, config: &AuthConfig) -> bool {
        self.azp.as_deref().is_some_and(|client| {
            Caller::agent_name(client, config).is_some() && self.is_own_token_of(client)
        })
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct ClientRoles {
    #[serde(default)]
    pub roles: Vec<String>,
}

#[derive(Default)]
struct KeyCache {
    keys: HashMap<String, DecodingKey>,
    fetched: Option<Instant>,
}

pub struct Verifier {
    config: AuthConfig,
    http: reqwest::Client,
    cache: RwLock<KeyCache>,
}

impl Verifier {
    pub fn new(config: AuthConfig) -> Result<Self, String> {
        let mut http = reqwest::Client::builder().timeout(Duration::from_secs(10));
        if let Some(file) = &config.ca_file {
            let pem = std::fs::read(file).map_err(|err| format!("{}: {err}", file.display()))?;
            let certificate = reqwest::Certificate::from_pem(&pem)
                .map_err(|err| format!("{}: {err}", file.display()))?;
            http = http.tls_certs_merge([certificate]);
        }
        Ok(Self {
            http: http.build().map_err(|err| err.to_string())?,
            config,
            cache: RwLock::default(),
        })
    }

    pub fn config(&self) -> &AuthConfig {
        &self.config
    }

    pub async fn verify(&self, token: &str) -> Result<Claims, ApiError> {
        let invalid = |why: &'static str| ApiError::Unauthorized(why);
        #[cfg(debug_assertions)]
        if self.config.dev_sign_in {
            return dev_claims(token, &self.config).ok_or_else(|| invalid("not a dev token"));
        }
        let header = decode_header(token).map_err(|_| invalid("malformed token"))?;
        if !ALGORITHMS.contains(&header.alg) {
            return Err(invalid("unsupported signing algorithm"));
        }
        let kid = header.kid.ok_or_else(|| invalid("token has no key ID"))?;
        let key = self.key(&kid).await?;

        let mut validation = Validation::new(header.alg);
        validation.leeway = CLOCK_LEEWAY;
        validation.set_issuer(&[&self.config.issuer]);
        validation.set_audience(&[&self.config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let claims = decode::<Claims>(token, &key, &validation)
            .map_err(|err| {
                tracing::warn!(
                    issuer = %self.config.issuer,
                    audience = %self.config.audience,
                    "token refused: {err}"
                );
                invalid("token is not valid")
            })?
            .claims;

        // Tokens that live long would let a disabled account keep working.
        let lifetime = claims
            .iat
            .and_then(|iat| claims.exp.checked_sub(iat))
            .ok_or_else(|| invalid("token has no issue time"))?;
        let allowed = if claims.is_agents_own(&self.config) {
            self.config.max_agent_token_lifetime
        } else {
            self.config.max_token_lifetime
        };
        if lifetime > allowed {
            tracing::warn!(
                lifetime,
                allowed,
                "token refused: it lives longer than allowed"
            );
            return Err(invalid("token lives longer than allowed"));
        }
        Ok(claims)
    }

    async fn key(&self, kid: &str) -> Result<DecodingKey, ApiError> {
        if let Some(key) = self.cache.read().await.keys.get(kid) {
            return Ok(key.clone());
        }
        let mut cache = self.cache.write().await;
        if let Some(key) = cache.keys.get(kid) {
            return Ok(key.clone());
        }
        if cache
            .fetched
            .is_some_and(|at| at.elapsed() < KEY_REFETCH_INTERVAL)
        {
            tracing::warn!(
                kid,
                "token refused: unknown signing key, and the keys were fetched less than a minute ago"
            );
            return Err(ApiError::Unauthorized("unknown signing key"));
        }
        cache.fetched = Some(Instant::now());
        let set: JwkSet = self
            .http
            .get(self.config.keys_url())
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|err| {
                tracing::error!("fetching signing keys: {err}");
                ApiError::Internal
            })?
            .json()
            .await
            .map_err(|err| {
                tracing::error!("reading signing keys: {err}");
                ApiError::Internal
            })?;
        cache.keys = set
            .keys
            .iter()
            .filter_map(|jwk| {
                let id = jwk.common.key_id.clone()?;
                Some((id, DecodingKey::from_jwk(jwk).ok()?))
            })
            .collect();
        cache.keys.get(kid).cloned().ok_or_else(|| {
            tracing::warn!(
                kid,
                "token refused: the realm publishes no signing key with this ID"
            );
            ApiError::Unauthorized("unknown signing key")
        })
    }
}

/// Who a dev token stands for: `dev-admin`, `dev-user` or `dev-agent-<name>`.
/// The two people match the dev realm's users, so their roles carry over.
/// Compiled into debug builds only, so a released binary cannot do this.
#[cfg(debug_assertions)]
fn dev_claims(token: &str, config: &AuthConfig) -> Option<Claims> {
    let person = |sub: &str| Claims {
        sub: sub.into(),
        exp: 0,
        iat: None,
        azp: Some(config.web_client.clone()),
        email: Some(format!("{token}@example.com")),
        email_verified: Some(true),
        preferred_username: Some(token.into()),
        resource_access: HashMap::new(),
    };
    match token {
        "dev-admin" => {
            let mut claims = person("a9188ee4-52d3-4751-a92c-55cdfd98d083");
            let roles = vec![SYSTEM_ADMIN_ROLE.to_string()];
            claims
                .resource_access
                .insert(config.audience.clone(), ClientRoles { roles });
            Some(claims)
        }
        "dev-user" => Some(person("c7ae3bfa-ceec-4b05-8621-bac07c2d8700")),
        _ => {
            let name = token.strip_prefix("dev-agent-").filter(|n| !n.is_empty())?;
            let client = format!("{AGENT_CLIENT_PREFIX}{name}");
            Some(Claims {
                preferred_username: Some(format!("service-account-{client}")),
                azp: Some(client),
                email: None,
                email_verified: None,
                ..person(token)
            })
        }
    }
}

/// How the caller reached the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    /// A person, through the web app: they get their full role.
    Web,
    /// A person, through a registered app: the lower of the two roles.
    App(String),
    /// An agent or app on its own credentials.
    Agent(String),
}

#[derive(Clone, Debug)]
pub struct Caller {
    /// `user:<sub>` or `agent:<name>`.
    pub actor: String,
    pub subject: String,
    /// Split Brain's ID for a person, which outlives a change of realm. The
    /// `sub` until the sign-in has been looked up, and always for an agent.
    pub user_id: String,
    /// An address Keycloak has not verified. It is never used to find a role.
    pub unverified_email: Option<String>,
    /// Only when Keycloak says it is verified.
    pub email: Option<String>,
    pub system_admin: bool,
    pub via: Via,
    /// The calling client's ID.
    pub client: String,
}

/// What the registry says about the calling client.
pub enum Registration {
    Unknown,
    Disabled,
    Enabled,
}

impl Caller {
    /// The agent name a client ID stands for, if it is not the web app's.
    pub fn agent_name<'a>(client: &'a str, config: &AuthConfig) -> Option<&'a str> {
        if client == config.web_client {
            return None;
        }
        client.strip_prefix(AGENT_CLIENT_PREFIX)
    }

    /// Works out who is calling from verified claims. `registration` is what
    /// the registry says about the client's agent name, and is not used for the
    /// web app.
    pub fn from_claims(
        claims: Claims,
        config: &AuthConfig,
        registration: Registration,
    ) -> Result<Self, ApiError> {
        let client = claims
            .azp
            .clone()
            .ok_or(ApiError::Unauthorized("token names no client"))?;
        let own_token = claims.is_own_token_of(&client);
        let address = claims.email.map(|email| email.trim().to_lowercase());
        let (email, unverified_email) = match claims.email_verified {
            Some(true) => (address, None),
            _ => (None, address),
        };

        if client == config.web_client {
            if own_token {
                return Err(ApiError::Forbidden);
            }
            let system_admin = claims
                .resource_access
                .get(&config.audience)
                .is_some_and(|access| access.roles.iter().any(|role| role == SYSTEM_ADMIN_ROLE));
            return Ok(Self {
                actor: format!("user:{}", claims.sub),
                user_id: claims.sub.clone(),
                subject: claims.sub,
                unverified_email,
                email,
                system_admin,
                via: Via::Web,
                client,
            });
        }

        let name = Self::agent_name(&client, config)
            .ok_or(ApiError::Forbidden)?
            .to_string();
        if !matches!(registration, Registration::Enabled) {
            return Err(ApiError::Forbidden);
        }
        if own_token {
            Ok(Self {
                actor: format!("agent:{name}"),
                user_id: claims.sub.clone(),
                subject: claims.sub,
                unverified_email: None,
                email: None,
                system_admin: false,
                via: Via::Agent(name),
                client,
            })
        } else {
            Ok(Self {
                actor: format!("user:{}", claims.sub),
                user_id: claims.sub.clone(),
                subject: claims.sub,
                unverified_email,
                email,
                system_admin: false,
                via: Via::App(name),
                client,
            })
        }
    }
}
