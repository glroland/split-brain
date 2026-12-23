//! Real tokens from a real Keycloak. Run by `make test-keycloak`, which starts
//! a throwaway Keycloak with the dev realm and sets the variables read here.

use std::net::TcpListener;

use axum_server::Handle;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use reqwest::StatusCode;
use serde_json::{Value, json};
use split_brain_api::{
    config::{AuthConfig, Config, Transport},
    serve_insecure,
    state::AppState,
};

mod common;

fn setting(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} is not set; run this through make test-keycloak"))
}

struct Realm {
    issuer: String,
    client: reqwest::Client,
}

impl Realm {
    fn new() -> Self {
        let pem = std::fs::read(setting("SPLIT_BRAIN_TEST_KEYCLOAK_CA_FILE")).unwrap();
        Self {
            issuer: setting("SPLIT_BRAIN_TEST_KEYCLOAK_URL"),
            client: reqwest::Client::builder()
                .tls_certs_merge([reqwest::Certificate::from_pem(&pem).unwrap()])
                .build()
                .unwrap(),
        }
    }

    async fn token(&self, form: &[(&str, &str)]) -> String {
        let response = self
            .client
            .post(format!("{}/protocol/openid-connect/token", self.issuer))
            .form(form)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let body: Value = response.json().await.unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
        body["access_token"].as_str().unwrap().to_string()
    }

    /// A person signing in to `client` with a password.
    async fn person(
        &self,
        client: &str,
        secret: Option<String>,
        user: &str,
        password: &str,
    ) -> String {
        let mut form = vec![
            ("grant_type", "password"),
            ("client_id", client),
            ("username", user),
            ("password", password),
            ("scope", "openid"),
        ];
        let secret = secret.unwrap_or_default();
        if !secret.is_empty() {
            form.push(("client_secret", &secret));
        }
        self.token(&form).await
    }

    async fn admin(&self) -> String {
        self.person(
            "split-brain-web",
            None,
            "dev-admin",
            &setting("SPLIT_BRAIN_TEST_ADMIN_PASSWORD"),
        )
        .await
    }

    async fn user(&self) -> String {
        self.person(
            "split-brain-web",
            None,
            "dev-user",
            &setting("SPLIT_BRAIN_TEST_USER_PASSWORD"),
        )
        .await
    }

    async fn agent(&self) -> String {
        self.token(&[
            ("grant_type", "client_credentials"),
            ("client_id", "split-brain-agent-test"),
            ("client_secret", &setting("SPLIT_BRAIN_TEST_AGENT_SECRET")),
        ])
        .await
    }

    /// An agent whose client is set up as `setup-keycloak.sh` sets one up.
    async fn long_lived_agent(&self) -> String {
        self.token(&[
            ("grant_type", "client_credentials"),
            ("client_id", "split-brain-agent-test-long"),
            ("client_secret", &setting("SPLIT_BRAIN_TEST_AGENT_SECRET")),
        ])
        .await
    }

    async fn person_through_agent_client(&self) -> String {
        self.person(
            "split-brain-agent-test",
            Some(setting("SPLIT_BRAIN_TEST_AGENT_SECRET")),
            "dev-user",
            &setting("SPLIT_BRAIN_TEST_USER_PASSWORD"),
        )
        .await
    }
}

struct Api {
    base: String,
    client: reqwest::Client,
    handle: Handle<std::net::SocketAddr>,
    dir: std::path::PathBuf,
}

impl Drop for Api {
    fn drop(&mut self) {
        self.handle.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Api {
    async fn start() -> Self {
        let dir = common::temp_dir("keycloak");
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            transport: Transport::InsecureHttp,
            data_dir: dir.clone(),
            auth: AuthConfig {
                issuer: setting("SPLIT_BRAIN_TEST_KEYCLOAK_URL"),
                audience: "split-brain-api".into(),
                web_client: "split-brain-web".into(),
                ca_file: Some(setting("SPLIT_BRAIN_TEST_KEYCLOAK_CA_FILE").into()),
                max_token_lifetime: 300,
                max_agent_token_lifetime: 28800,
                dev_sign_in: false,
            },
            backup: None,
            chat: None,
            allowed_origins: Vec::new(),
        };
        let state = AppState::open(&config).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = Handle::new();
        tokio::spawn(serve_insecure(state, listener, handle.clone()));
        Self {
            base: format!("http://127.0.0.1:{port}/api/v1"),
            client: reqwest::Client::new(),
            handle,
            dir,
        }
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.call(reqwest::Method::GET, path, token, None).await
    }
}

#[tokio::test]
#[ignore = "needs the Keycloak that make test-keycloak starts"]
async fn real_tokens_identify_people_and_system_admins() {
    let realm = Realm::new();
    let api = Api::start().await;

    let (status, me) = api.get("/me", &realm.admin().await).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["system_admin"], true);
    assert_eq!(me["email"], "dev-admin@example.com");
    assert_eq!(me["client"], "split-brain-web");
    // The dev users keep their IDs across fresh Keycloak starts, so roles stored in the
    // persistent dev data folder still match them.
    assert_eq!(me["actor"], "user:a9188ee4-52d3-4751-a92c-55cdfd98d083");

    let (status, me) = api.get("/me", &realm.user().await).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["system_admin"], false);
    assert_eq!(me["email"], "dev-user@example.com");
    assert_eq!(me["actor"], "user:c7ae3bfa-ceec-4b05-8621-bac07c2d8700");
}

#[tokio::test]
#[ignore = "needs the Keycloak that make test-keycloak starts"]
async fn real_tokens_for_agents_and_apps() {
    let realm = Realm::new();
    let api = Api::start().await;
    let admin = realm.admin().await;
    let agent = realm.agent().await;
    let through_app = realm.person_through_agent_client().await;

    // Not registered yet.
    assert_eq!(api.get("/me", &agent).await.0, StatusCode::FORBIDDEN);
    assert_eq!(api.get("/me", &through_app).await.0, StatusCode::FORBIDDEN);

    let (status, _) = api
        .call(
            reqwest::Method::POST,
            "/agents",
            &admin,
            Some(json!({ "name": "test" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    // Its own token is the agent. A person through the same client is a person.
    let (status, me) = api.get("/me", &agent).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["actor"], "agent:test");
    assert_eq!(me["system_admin"], false);
    let (status, me) = api.get("/me", &through_app).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert!(me["actor"].as_str().unwrap().starts_with("user:"));
    assert_eq!(me["client"], "split-brain-agent-test");

    // Disabling in Split Brain takes effect on the next request.
    let (status, _) = api
        .call(
            reqwest::Method::PATCH,
            "/agents/test",
            &admin,
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(api.get("/me", &agent).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
#[ignore = "needs the Keycloak that make test-keycloak starts"]
async fn a_real_agent_token_may_live_for_eight_hours() {
    let realm = Realm::new();
    let api = Api::start().await;
    let token = realm.long_lived_agent().await;
    let payload = token.split('.').nth(1).unwrap();
    let payload = BASE64_URL_SAFE_NO_PAD.decode(payload).unwrap();
    let claims: Value = serde_json::from_slice(&payload).unwrap();
    // The realm's own limits have not cut it short.
    assert_eq!(
        claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(),
        28800
    );

    let (status, _) = api
        .call(
            reqwest::Method::POST,
            "/agents",
            &realm.admin().await,
            Some(json!({ "name": "test-long" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, me) = api.get("/me", &token).await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["actor"], "agent:test-long");
}

#[tokio::test]
#[ignore = "needs the Keycloak that make test-keycloak starts"]
async fn tokens_for_another_audience_or_realm_are_refused() {
    let realm = Realm::new();
    let api = Api::start().await;
    let good = realm.user().await;
    assert_eq!(api.get("/me", &good).await.0, StatusCode::OK);

    // Same signature, but the API expects another audience.
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        transport: Transport::InsecureHttp,
        data_dir: common::temp_dir("keycloak-audience"),
        auth: AuthConfig {
            issuer: setting("SPLIT_BRAIN_TEST_KEYCLOAK_URL"),
            audience: "some-other-api".into(),
            web_client: "split-brain-web".into(),
            ca_file: Some(setting("SPLIT_BRAIN_TEST_KEYCLOAK_CA_FILE").into()),
            max_token_lifetime: 300,
            max_agent_token_lifetime: 28800,
            dev_sign_in: false,
        },
        backup: None,
        chat: None,
        allowed_origins: Vec::new(),
    };
    let other = AppState::open(&config).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = Handle::new();
    tokio::spawn(serve_insecure(other, listener, handle.clone()));
    let status = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/api/v1/me"))
        .bearer_auth(&good)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    handle.shutdown();
    std::fs::remove_dir_all(&config.data_dir).unwrap();
}
