//! The web app's own host name may call the API; no other page may.

use reqwest::{Method, StatusCode};

mod common;

const WEB: &str = "https://web.example.com";

async fn start() -> common::Api {
    let realm = common::Realm::start().await;
    let mut settings = common::config(&realm, &common::temp_dir("cors"));
    settings.allowed_origins = vec![WEB.into()];
    common::Api::start_settings(realm, settings).await
}

async fn preflight(api: &common::Api, origin: &str) -> reqwest::Response {
    api.client
        .request(Method::OPTIONS, format!("{}/me", api.base))
        .header("origin", origin)
        .header("access-control-request-method", "PUT")
        .header("access-control-request-headers", "authorization, if-match")
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn the_web_origin_is_answered_before_sign_in() {
    let api = start().await;
    let response = preflight(&api, WEB).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let headers = response.headers();
    assert_eq!(headers["access-control-allow-origin"], WEB);
    assert!(
        headers["access-control-allow-headers"]
            .to_str()
            .unwrap()
            .contains("if-match")
    );
    assert!(
        headers["access-control-allow-methods"]
            .to_str()
            .unwrap()
            .contains("PUT")
    );
    assert!(!headers.contains_key("access-control-allow-credentials"));
}

#[tokio::test]
async fn other_origins_get_no_permission() {
    let api = start().await;
    for origin in [
        "https://evil.example.com",
        "https://web.example.com.evil.com",
        "null",
    ] {
        let response = preflight(&api, origin).await;
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin"),
            "{origin}"
        );
        let response = api
            .client
            .get(format!("{}/health", api.base))
            .header("origin", origin)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin"),
            "{origin}"
        );
    }
}

#[tokio::test]
async fn answers_carry_the_origin_and_expose_the_etag() {
    let api = start().await;
    let response = api
        .client
        .get(format!("{}/health", api.base))
        .header("origin", WEB)
        .send()
        .await
        .unwrap();
    assert_eq!(response.headers()["access-control-allow-origin"], WEB);
    assert_eq!(response.headers()["access-control-expose-headers"], "etag");
    assert_eq!(response.headers()["vary"], "origin");
}

#[tokio::test]
async fn nothing_is_added_when_no_origin_is_configured() {
    let api = common::Api::start("cors-off").await;
    let response = api
        .client
        .get(format!("{}/health", api.base))
        .header("origin", WEB)
        .send()
        .await
        .unwrap();
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
    assert!(!response.headers().contains_key("vary"));
}
