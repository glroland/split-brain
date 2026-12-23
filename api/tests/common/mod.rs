//! A fake Keycloak realm that signs tokens with a key generated per test, and
//! an API running against it.
#![allow(dead_code)]

use std::{
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{Json, Router, routing::get};
use axum_server::Handle;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use split_brain_api::{
    config::{AuthConfig, Config, Transport},
    serve_insecure,
    state::AppState,
};

pub const AUDIENCE: &str = "split-brain-api";
pub const WEB: &str = "split-brain-web";

pub struct Realm {
    pub issuer: String,
    pub fetches: Arc<AtomicUsize>,
    encoding: EncodingKey,
    handle: Handle<SocketAddr>,
}

impl Drop for Realm {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A key pair for signing, with the matching public key as a JWK.
pub fn key_pair() -> (EncodingKey, Value) {
    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let encoding = EncodingKey::from_ec_der(&pair.serialize_der());
    // An uncompressed point: 0x04, then X and Y of 32 bytes each.
    let point = pair.public_key_raw();
    assert_eq!(point.len(), 65);
    let jwk = json!({
        "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": "test-key",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
        "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
    });
    (encoding, jwk)
}

impl Realm {
    pub async fn start() -> Self {
        let (encoding, jwk) = key_pair();
        let fetches = Arc::new(AtomicUsize::new(0));
        let counter = fetches.clone();
        let app = Router::new().route(
            "/realms/test/protocol/openid-connect/certs",
            get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                let keys = json!({ "keys": [jwk] });
                async move { Json(keys) }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let handle = Handle::new();
        let serving = handle.clone();
        tokio::spawn(async move {
            axum_server::from_tcp(listener)
                .unwrap()
                .handle(serving)
                .serve(app.into_make_service())
                .await
        });
        Self {
            issuer: format!("http://127.0.0.1:{port}/realms/test"),
            fetches,
            encoding,
            handle,
        }
    }

    pub fn auth_config(&self) -> AuthConfig {
        AuthConfig {
            issuer: self.issuer.clone(),
            audience: AUDIENCE.into(),
            web_client: WEB.into(),
            ca_file: None,
            max_token_lifetime: 300,
            max_agent_token_lifetime: 28800,
            dev_sign_in: false,
        }
    }

    /// Signs claims as they are given, with this realm's key.
    pub fn sign(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("test-key".into());
        jsonwebtoken::encode(&header, claims, &self.encoding).unwrap()
    }

    /// Claims for a person signed in through `client`, to be changed by the caller.
    pub fn user_claims(&self, client: &str, sub: &str, email: &str) -> Value {
        json!({
            "iss": self.issuer,
            "aud": AUDIENCE,
            "sub": sub,
            "azp": client,
            "email": email,
            "email_verified": true,
            "iat": now(),
            "exp": now() + 300,
        })
    }

    pub fn user(&self, sub: &str, email: &str) -> String {
        self.sign(&self.user_claims(WEB, sub, email))
    }

    pub fn system_admin(&self) -> String {
        let mut claims = self.user_claims(WEB, "root", "root@example.com");
        claims["resource_access"] = json!({ AUDIENCE: { "roles": ["split-brain-system-admin"] } });
        self.sign(&claims)
    }

    /// An agent's own token, from the client credentials flow.
    pub fn agent(&self, name: &str) -> String {
        let client = format!("split-brain-agent-{name}");
        self.sign(&json!({
            "iss": self.issuer,
            "aud": AUDIENCE,
            "sub": format!("service-{name}"),
            "azp": client,
            "preferred_username": format!("service-account-{client}"),
            "iat": now(),
            "exp": now() + 300,
        }))
    }

    /// A person signed in through a registered app.
    pub fn app(&self, name: &str, sub: &str, email: &str) -> String {
        self.sign(&self.user_claims(&format!("split-brain-agent-{name}"), sub, email))
    }
}

pub struct Api {
    pub base: String,
    pub realm: Realm,
    pub dir: PathBuf,
    pub state: Arc<AppState>,
    pub client: reqwest::Client,
    handle: Handle<SocketAddr>,
}

impl Drop for Api {
    fn drop(&mut self) {
        self.handle.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn config(realm: &Realm, dir: &std::path::Path) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        transport: Transport::InsecureHttp,
        data_dir: dir.to_path_buf(),
        auth: realm.auth_config(),
        backup: None,
        chat: None,
        allowed_origins: Vec::new(),
    }
}

pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "split-brain-{name}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Api {
    pub async fn start(name: &str) -> Self {
        let realm = Realm::start().await;
        Self::start_in(realm, temp_dir(name)).await
    }

    pub async fn start_in(realm: Realm, dir: PathBuf) -> Self {
        Self::start_with(realm, dir, None).await
    }

    /// Starts with backups configured, or without them.
    pub async fn start_with(
        realm: Realm,
        dir: PathBuf,
        backup: Option<split_brain_api::config::BackupConfig>,
    ) -> Self {
        Self::start_full(realm, dir, backup, None).await
    }

    /// Starts with the chat's model configured.
    pub async fn start_chat(name: &str, chat: split_brain_api::config::ChatConfig) -> Self {
        Self::start_full(Realm::start().await, temp_dir(name), None, Some(chat)).await
    }

    async fn start_full(
        realm: Realm,
        dir: PathBuf,
        backup: Option<split_brain_api::config::BackupConfig>,
        chat: Option<split_brain_api::config::ChatConfig>,
    ) -> Self {
        let mut settings = config(&realm, &dir);
        settings.backup = backup;
        settings.chat = chat;
        Self::start_settings(realm, settings).await
    }

    /// Starts with these settings as they are.
    pub async fn start_settings(realm: Realm, settings: Config) -> Self {
        let dir = settings.data_dir.clone();
        let state = AppState::open(&settings).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = Handle::new();
        tokio::spawn(serve_insecure(state.clone(), listener, handle.clone()));
        Self {
            base: format!("http://127.0.0.1:{port}/api/v1"),
            realm,
            dir,
            state,
            client: reqwest::Client::new(),
            handle,
        }
    }

    /// Stops serving and gives back the realm and directory, for a restart.
    pub fn stop(self) -> (Realm, PathBuf) {
        self.handle.shutdown();
        let this = std::mem::ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so each field is read once.
        unsafe {
            drop(std::ptr::read(&this.state));
            (std::ptr::read(&this.realm), std::ptr::read(&this.dir))
        }
    }

    pub async fn send(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Like `send`, with extra request headers and the response headers.
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, reqwest::header::HeaderMap, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let text = response.text().await.unwrap();
        (
            status,
            headers,
            serde_json::from_str(&text).unwrap_or(Value::Null),
        )
    }

    /// A request with raw bytes in and out, for files.
    pub async fn raw(
        &self,
        method: Method,
        path: &str,
        token: &str,
        headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> (StatusCode, reqwest::header::HeaderMap, Vec<u8>) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request.body(body);
        }
        let response = request.send().await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        (status, headers, response.bytes().await.unwrap().to_vec())
    }

    pub async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.send(Method::GET, path, Some(token), None).await
    }

    pub async fn post(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::POST, path, Some(token), Some(body)).await
    }

    pub async fn put(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::PUT, path, Some(token), Some(body)).await
    }

    pub async fn patch(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::PATCH, path, Some(token), Some(body))
            .await
    }

    pub async fn delete(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.send(Method::DELETE, path, Some(token), None).await
    }

    /// Creates a domain as the system admin and returns its ID.
    pub async fn domain(&self, name: &str) -> String {
        let (status, body) = self
            .post(
                "/domains",
                &self.realm.system_admin(),
                json!({ "name": name }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().to_string()
    }

    /// Takes away the role the system admin got by creating a domain.
    pub async fn drop_creator_role(&self, domain: &str) {
        let (status, body) = self
            .delete(
                &format!("/domains/{domain}/members?email=root@example.com"),
                &self.realm.system_admin(),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    /// Gives a role by email, as the system admin.
    pub async fn grant(&self, domain: &str, email: &str, role: &str) {
        let (status, body) = self
            .put(
                &format!("/domains/{domain}/members"),
                &self.realm.system_admin(),
                json!({ "email": email, "role": role }),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
    }

    pub async fn register_agent(&self, name: &str) {
        let (status, body) = self
            .post(
                "/agents",
                &self.realm.system_admin(),
                json!({ "name": name }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    pub async fn grant_agent(&self, domain: &str, agent: &str, role: &str) {
        let (status, body) = self
            .put(
                &format!("/domains/{domain}/members"),
                &self.realm.system_admin(),
                json!({ "agent": agent, "role": role }),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
    }
}
