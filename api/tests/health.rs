//! Calls a running API over real TLS.

use std::{
    net::{SocketAddr, TcpListener},
    path::PathBuf,
};

use axum_server::Handle;
use reqwest::{Certificate, Client, Method, StatusCode};
use split_brain_api::{serve, serve_insecure, state::AppState, tls};

mod common;

struct Server {
    _realm: common::Realm,
    base: String,
    address: SocketAddr,
    dir: PathBuf,
    certificate: tls::Certificate,
    pem: String,
    handle: Handle<SocketAddr>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.handle.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Writes a new throwaway certificate for localhost and returns it.
fn write_certificate(dir: &std::path::Path) -> String {
    let issued = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let pem = issued.cert.pem();
    std::fs::write(dir.join("tls.crt"), &pem).unwrap();
    std::fs::write(dir.join("tls.key"), issued.signing_key.serialize_pem()).unwrap();
    pem
}

async fn start(name: &str) -> Server {
    let dir = std::env::temp_dir().join(format!("split-brain-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pem = write_certificate(&dir);
    let certificate = tls::Certificate::load(dir.join("tls.crt"), dir.join("tls.key"))
        .await
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = Handle::new();
    let realm = common::Realm::start().await;
    let state = AppState::open(&common::config(&realm, &dir)).unwrap();
    tokio::spawn(serve(state, listener, certificate.config(), handle.clone()));
    Server {
        _realm: realm,
        base: format!("https://localhost:{}", address.port()),
        address,
        dir,
        certificate,
        pem,
        handle,
    }
}

/// A client that trusts only the given certificate.
fn client(pem: &str, address: SocketAddr) -> Client {
    Client::builder()
        .tls_certs_only([Certificate::from_pem(pem.as_bytes()).unwrap()])
        .resolve("localhost", address)
        .build()
        .unwrap()
}

#[tokio::test]
async fn health_answers_over_https_without_sign_in() {
    let server = start("health").await;
    let response = client(&server.pem, server.address)
        .get(format!("{}/api/v1/health", server.base))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(body, serde_json::json!({ "status": "ok" }));
}

#[tokio::test]
async fn plain_http_is_not_served() {
    let server = start("plain").await;
    let result = reqwest::Client::builder()
        .tls_certs_only([])
        .build()
        .unwrap()
        .get(format!("http://{}/api/v1/health", server.address))
        .send()
        .await;
    assert!(result.is_err(), "{result:?}");
}

#[tokio::test]
async fn plain_http_is_served_only_in_insecure_mode() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = Handle::new();
    let realm = common::Realm::start().await;
    let dir = common::temp_dir("insecure");
    let state = AppState::open(&common::config(&realm, &dir)).unwrap();
    tokio::spawn(serve_insecure(state, listener, handle.clone()));
    let response = reqwest::get(format!("http://127.0.0.1:{port}/api/v1/health"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    handle.shutdown();
}

#[tokio::test]
async fn errors_are_problem_details() {
    let server = start("errors").await;
    let client = client(&server.pem, server.address);
    for (method, path, status) in [
        (Method::GET, "/api/v1/nothing", StatusCode::NOT_FOUND),
        (
            Method::POST,
            "/api/v1/health",
            StatusCode::METHOD_NOT_ALLOWED,
        ),
    ] {
        let response = client
            .request(method, format!("{}{path}", server.base))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(
            response.headers()["content-type"],
            "application/problem+json"
        );
        let body: serde_json::Value = response.json().await.unwrap();
        assert_eq!(body["status"], status.as_u16());
    }
}

#[tokio::test]
async fn a_replaced_certificate_is_picked_up_without_a_restart() {
    let mut server = start("reload").await;
    assert!(!server.certificate.reload_if_changed().await.unwrap());

    let new_pem = write_certificate(&server.dir);
    assert!(server.certificate.reload_if_changed().await.unwrap());

    let url = format!("{}/api/v1/health", server.base);
    let response = client(&new_pem, server.address)
        .get(&url)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let old = client(&server.pem, server.address).get(&url).send().await;
    assert!(old.is_err(), "the old certificate is still being served");
}

#[tokio::test]
async fn a_broken_replacement_keeps_the_old_certificate() {
    let mut server = start("broken").await;
    std::fs::write(server.dir.join("tls.crt"), "not a certificate").unwrap();
    assert!(server.certificate.reload_if_changed().await.is_err());

    let response = client(&server.pem, server.address)
        .get(format!("{}/api/v1/health", server.base))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

/// Sends a POST in two halves and checks that nothing is answered in between:
/// the whole body is read before the refusal.
fn refused_after_the_body(address: std::net::SocketAddr, path: &str) -> String {
    use std::io::{Read, Write};
    let half = vec![b'x'; 2 * 1024 * 1024];
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n",
        half.len() * 2
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(&half).unwrap();
    let wait = |time| Some(std::time::Duration::from_millis(time));
    stream.set_read_timeout(wait(500)).unwrap();
    let mut answer = [0; 512];
    assert!(stream.read(&mut answer).is_err(), "answered early");
    stream.write_all(&half).unwrap();
    stream.set_read_timeout(wait(10_000)).unwrap();
    let read = stream.read(&mut answer).unwrap();
    String::from_utf8_lossy(&answer[..read]).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_is_read_before_it_is_refused() {
    let dir = std::env::temp_dir().join(format!("split-brain-drain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let realm = common::Realm::start().await;
    let state = AppState::open(&common::config(&realm, &dir)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = Handle::new();
    tokio::spawn(serve_insecure(state, listener, handle.clone()));

    let path = format!("/api/v1/domains/{}/files?path=a.bin", uuid::Uuid::new_v4());
    let answer = tokio::task::spawn_blocking(move || refused_after_the_body(address, &path))
        .await
        .unwrap();
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");

    handle.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
