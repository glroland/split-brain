//! Folders made on their own: they last while empty, survive an index
//! rebuild, and go away when deleted.

mod common;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

#[tokio::test]
async fn an_empty_folder_is_listed_and_survives_a_rebuild() {
    let api = Api::start("folders-empty").await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "w@example.com", "read-write").await;
    api.grant(&domain, "r@example.com", "read").await;
    let writer = api.realm.user("writer", "w@example.com");
    let reader = api.realm.user("reader", "r@example.com");
    let base = format!("/domains/{domain}");

    let (status, _) = api
        .post(&format!("{base}/folders"), &writer, json!({"path": "a/b"}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = api
        .post(&format!("{base}/folders"), &writer, json!({"path": "a/b"}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = api
        .post(&format!("{base}/folders"), &reader, json!({"path": "c"}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for bad in ["../x", ".git/x", ".split-brain-folder", "a/.."] {
        let (status, _) = api
            .post(&format!("{base}/folders"), &writer, json!({"path": bad}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }

    let list = |path: &'static str| {
        let (api, token, base) = (&api, &reader, &base);
        async move {
            let (_, folder): (_, Value) =
                api.get(&format!("{base}/folders?path={path}"), token).await;
            folder
        }
    };
    assert_eq!(list("").await["folders"], json!(["a"]));
    assert_eq!(list("a").await["folders"], json!(["b"]));
    assert_eq!(list("a/b").await["documents"], json!([]));

    // A document in it, and the folder stays when the document goes.
    let (status, doc) = api
        .post(
            &format!("{base}/documents"),
            &writer,
            json!({"path": "a/b/n.md", "title": "n"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{doc}");
    let tag = doc["version"].as_str().unwrap().to_string();
    let url = format!("{base}/documents/{}", doc["id"].as_str().unwrap());
    let (status, _, _) = api
        .request(Method::DELETE, &url, &writer, &[("If-Match", &tag)], None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(list("a").await["folders"], json!(["b"]));

    // The index can be thrown away and comes back the same.
    let (realm, dir) = api.stop();
    std::fs::remove_file(dir.join("domains").join(&domain).join("index.db")).unwrap();
    let api = Api::start_in(realm, dir).await;
    let reader = api.realm.user("reader", "r@example.com");
    let writer = api.realm.user("writer", "w@example.com");
    let (_, folder) = api.get(&format!("{base}/folders?path=a"), &reader).await;
    assert_eq!(folder["folders"], json!(["b"]));

    // Deleting removes it; a second time there is nothing to delete.
    let (status, _) = api
        .delete(&format!("{base}/folders?path=a/b"), &writer)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = api
        .delete(&format!("{base}/folders?path=a/b"), &writer)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, folder) = api.get(&format!("{base}/folders"), &reader).await;
    assert_eq!(folder["folders"], json!([]));
}
