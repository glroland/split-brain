//! Deleting an archived domain for good.

mod common;

use common::Api;
use reqwest::StatusCode;
use serde_json::json;

async fn archive(api: &Api, domain: &str) {
    let (status, _) = api
        .patch(
            &format!("/domains/{domain}"),
            &api.realm.system_admin(),
            json!({ "archived": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn only_a_system_admin_deletes_and_only_an_archived_domain() {
    let api = Api::start("delete").await;
    let admin = api.realm.system_admin();
    let domain = api.domain("Old").await;
    api.grant(&domain, "a@example.com", "admin").await;
    let member = api.realm.user("a", "a@example.com");
    let folder = api.dir.join("domains").join(&domain);
    let path = format!("/domains/{domain}?name=Old");

    let (status, _) = api.delete(&path, &admin).await;
    assert_eq!(status, StatusCode::CONFLICT);
    archive(&api, &domain).await;
    let (status, _) = api.delete(&path, &member).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = api
        .delete(&format!("/domains/{domain}?name=old"), &admin)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(folder.exists());

    let (status, body) = api.delete(&path, &admin).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!folder.exists());
    let (_, all) = api.get("/domains?scope=all", &admin).await;
    assert_eq!(all, json!([]));
    let (status, _) = api.delete(&path, &admin).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, audit) = api.get("/audit", &admin).await;
    assert_eq!(audit["items"][0]["event"], "domain.deleted");

    // A folder left by a stop part way through goes at the next start.
    std::fs::create_dir_all(&folder).unwrap();
    let (realm, dir) = api.stop();
    let api = Api::start_in(realm, dir).await;
    assert!(!api.dir.join("domains").join(&domain).exists());
}
