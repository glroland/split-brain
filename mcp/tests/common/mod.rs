//! The real REST API running against a fake Keycloak realm, with the MCP
//! server in front of it, and an MCP client to talk to that.
#![allow(dead_code)]

use std::{
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{Json, Router, routing::get};
use axum_server::Handle;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::{Method, StatusCode};
use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
    service::{RoleClient, RunningService},
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::{Value, json};
use split_brain_api::{
    config::{AuthConfig, Config, Transport},
    serve_insecure,
    state::AppState,
};
use split_brain_mcp::{api::Api, router};
use tokio_util::sync::CancellationToken;

pub const AUDIENCE: &str = "split-brain-api";
pub const WEB: &str = "split-brain-web";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

pub struct Realm {
    pub issuer: String,
    encoding: EncodingKey,
    handle: Handle<SocketAddr>,
}

impl Drop for Realm {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

impl Realm {
    async fn start() -> Self {
        let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let encoding = EncodingKey::from_ec_der(&pair.serialize_der());
        let point = pair.public_key_raw();
        let jwk = json!({
            "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": "test-key",
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
        });
        let app = Router::new().route(
            "/realms/test/protocol/openid-connect/certs",
            get(move || {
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
            encoding,
            handle,
        }
    }

    fn sign(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("test-key".into());
        jsonwebtoken::encode(&header, claims, &self.encoding).unwrap()
    }

    fn claims(&self, client: &str, sub: &str) -> Value {
        json!({
            "iss": self.issuer, "aud": AUDIENCE, "sub": sub, "azp": client,
            "iat": now(), "exp": now() + 300,
        })
    }

    pub fn user(&self, sub: &str, email: &str) -> String {
        let mut claims = self.claims(WEB, sub);
        claims["email"] = email.into();
        claims["email_verified"] = true.into();
        self.sign(&claims)
    }

    pub fn system_admin(&self) -> String {
        let mut claims = self.claims(WEB, "root");
        claims["email"] = "root@example.com".into();
        claims["email_verified"] = true.into();
        claims["resource_access"] = json!({ AUDIENCE: { "roles": ["split-brain-system-admin"] } });
        self.sign(&claims)
    }

    /// An agent's own token, from the client credentials flow.
    pub fn agent(&self, name: &str) -> String {
        let client = format!("split-brain-agent-{name}");
        let mut claims = self.claims(&client, &format!("service-{name}"));
        claims["preferred_username"] = format!("service-account-{client}").into();
        self.sign(&claims)
    }
}

pub struct Stack {
    pub realm: Realm,
    /// The REST API, for setting things up and for checking what happened.
    pub api: String,
    /// The MCP server's endpoint.
    pub mcp: String,
    pub mcp_base: String,
    dir: PathBuf,
    api_handle: Handle<SocketAddr>,
    mcp_handle: Handle<SocketAddr>,
    http: reqwest::Client,
    _state: Arc<AppState>,
}

impl Drop for Stack {
    fn drop(&mut self) {
        self.api_handle.shutdown();
        self.mcp_handle.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Stack {
    pub async fn start() -> Self {
        let realm = Realm::start().await;
        let dir = std::env::temp_dir().join(format!(
            "split-brain-mcp-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            transport: Transport::InsecureHttp,
            data_dir: dir.clone(),
            auth: AuthConfig {
                issuer: realm.issuer.clone(),
                audience: AUDIENCE.into(),
                web_client: WEB.into(),
                ca_file: None,
                max_token_lifetime: 300,
                max_agent_token_lifetime: 28800,
                dev_sign_in: false,
            },
            backup: None,
            chat: None,
            allowed_origins: Vec::new(),
        };
        let state = AppState::open(&settings).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api_port = listener.local_addr().unwrap().port();
        let api_handle = Handle::new();
        tokio::spawn(serve_insecure(state.clone(), listener, api_handle.clone()));

        let api = Arc::new(Api::new(&format!("http://127.0.0.1:{api_port}"), None).unwrap());
        let app = router(
            api,
            vec!["localhost".into(), "127.0.0.1".into()],
            CancellationToken::new(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mcp_port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let mcp_handle = Handle::new();
        let serving = mcp_handle.clone();
        tokio::spawn(async move {
            axum_server::from_tcp(listener)
                .unwrap()
                .handle(serving)
                .serve(app.into_make_service())
                .await
        });
        Self {
            realm,
            api: format!("http://127.0.0.1:{api_port}/api/v1"),
            mcp: format!("http://127.0.0.1:{mcp_port}/mcp"),
            mcp_base: format!("http://127.0.0.1:{mcp_port}"),
            dir,
            api_handle,
            mcp_handle,
            http: reqwest::Client::new(),
            _state: state,
        }
    }

    /// A call straight to the REST API, as whoever holds `token`.
    pub async fn rest(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.api))
            .bearer_auth(token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn domain(&self, name: &str) -> String {
        let (status, body) = self
            .rest(
                Method::POST,
                "/domains",
                &self.realm.system_admin(),
                Some(json!({ "name": name })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().to_string()
    }

    pub async fn grant_agent(&self, domain: &str, agent: &str, role: &str) {
        let admin = self.realm.system_admin();
        // Registering twice is refused, which does no harm here.
        self.rest(
            Method::POST,
            "/agents",
            &admin,
            Some(json!({ "name": agent })),
        )
        .await;
        let (status, body) = self
            .rest(
                Method::PUT,
                &format!("/domains/{domain}/members"),
                &admin,
                Some(json!({ "agent": agent, "role": role })),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
    }

    pub async fn grant_user(&self, domain: &str, email: &str, role: &str) {
        let (status, body) = self
            .rest(
                Method::PUT,
                &format!("/domains/{domain}/members"),
                &self.realm.system_admin(),
                Some(json!({ "email": email, "role": role })),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
    }

    /// An MCP client that sends `token` with every request.
    pub async fn client(&self, token: &str) -> Agent {
        let config =
            StreamableHttpClientTransportConfig::with_uri(self.mcp.clone()).auth_header(token);
        let transport = StreamableHttpClientTransport::from_config(config);
        let service = ClientConfig::default()
            .serve(transport)
            .await
            .expect("connecting to the MCP server");
        Agent { service }
    }
}

pub struct Agent {
    service: RunningService<RoleClient, ClientConfig>,
}

pub struct Answer {
    pub is_error: bool,
    /// The structured result, or `{ "error": text }` when the tool failed.
    pub value: Value,
}

impl Agent {
    pub async fn tool_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .service
            .list_all_tools()
            .await
            .unwrap()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        names.sort();
        names
    }

    pub async fn tools(&self) -> Vec<rmcp::model::Tool> {
        self.service.list_all_tools().await.unwrap()
    }

    /// The whole result of a call, content blocks included.
    pub async fn raw(&self, tool: &'static str, arguments: Value) -> rmcp::model::CallToolResult {
        self.service
            .call_tool(
                CallToolRequestParams::new(tool)
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap_or_else(|err| panic!("{tool}: {err}"))
    }

    pub async fn call(&self, tool: &'static str, arguments: Value) -> Answer {
        let result = self
            .service
            .call_tool(
                CallToolRequestParams::new(tool)
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap_or_else(|err| panic!("{tool}: {err}"));
        let is_error = result.is_error == Some(true);
        let value = match (&result.structured_content, is_error) {
            (Some(value), false) => value.clone(),
            _ => {
                let text = serde_json::to_value(&result.content).unwrap()[0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                json!({ "error": text })
            }
        };
        Answer { is_error, value }
    }

    /// A call that must succeed.
    pub async fn ok(&self, tool: &'static str, arguments: Value) -> Value {
        let answer = self.call(tool, arguments).await;
        assert!(!answer.is_error, "{tool} failed: {}", answer.value);
        answer.value
    }

    /// A call that must fail, with the explanation it gave.
    pub async fn fails(&self, tool: &'static str, arguments: Value) -> String {
        let answer = self.call(tool, arguments).await;
        assert!(
            answer.is_error,
            "{tool} should have failed: {}",
            answer.value
        );
        answer.value["error"].as_str().unwrap().to_string()
    }
}
