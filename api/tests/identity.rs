//! A person keeps their roles when Keycloak gives them a new `sub`.

mod common;

use common::{Api, Realm, WEB};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

async fn domains(api: &Api, token: &str) -> Value {
    api.get("/me", token).await.1["domains"].clone()
}

/// An API with one domain where Ann, signed in as `old`, is admin.
async fn with_ann(name: &str) -> (Api, String) {
    let api = Api::start(name).await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "ann@example.com", "admin").await;
    let ann = api.realm.user("old", "ann@example.com");
    assert_eq!(domains(&api, &ann).await[0]["role"], "admin");
    (api, domain)
}

async fn move_realm(api: Api) -> Api {
    let (_, dir) = api.stop();
    Api::start_in(Realm::start().await, dir).await
}

#[tokio::test]
async fn a_new_realm_finds_the_same_person_by_verified_email() {
    let (api, _) = with_ann("move").await;
    let api = move_realm(api).await;

    let mut unverified = api.realm.user_claims(WEB, "new", "ann@example.com");
    unverified["email_verified"] = json!(false);
    assert_eq!(domains(&api, &api.realm.sign(&unverified)).await, json!([]));

    // Trying while unverified records nothing that would stand in the way.
    let ann = api.realm.user("new", "ann@example.com");
    let (_, me) = api.get("/me", &ann).await;
    assert_eq!(me["domains"][0]["role"], "admin");
    assert_eq!(me["actor"], "user:old");
    assert_eq!(me["actors"], json!(["user:old", "user:new"]));

    // Later the `sub` alone is enough.
    let mut later = api.realm.user_claims(WEB, "new", "changed@example.com");
    later["email_verified"] = json!(true);
    assert_eq!(
        domains(&api, &api.realm.sign(&later)).await[0]["role"],
        "admin"
    );
}

#[tokio::test]
async fn a_second_account_in_one_realm_needs_a_reset() {
    let (api, _) = with_ann("reuse").await;
    let admin = api.realm.system_admin();
    let second = api.realm.user("second", "ann@example.com");
    assert_eq!(domains(&api, &second).await, json!([]));

    let listed = |linked: bool| json!({ "email": "ann@example.com", "linked": linked });
    let (status, _) = api.get("/users", &second).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, users) = api.get("/users", &admin).await;
    assert!(users.as_array().unwrap().contains(&listed(true)), "{users}");

    let reset = "/users/sign-ins?email=Ann@example.com";
    let (status, _) = api.delete(reset, &second).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = api.delete(reset, &admin).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, users) = api.get("/users", &admin).await;
    assert!(
        users.as_array().unwrap().contains(&listed(false)),
        "{users}"
    );
    assert_eq!(domains(&api, &second).await[0]["role"], "admin");

    // The old account does not come back by its `sub` matching the user ID.
    let old = api.realm.user("old", "ann@example.com");
    assert_eq!(domains(&api, &old).await, json!([]));

    let (status, _) = api
        .delete("/users/sign-ins?email=nobody@example.com", &admin)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

async fn write(api: &Api, path: &str, sub: &str, file: &str) -> StatusCode {
    let token = api.realm.user(sub, "ann@example.com");
    let body = json!({ "path": file, "title": file, "body": "x" });
    api.send(Method::POST, path, Some(&token), Some(body))
        .await
        .0
}

#[tokio::test]
async fn history_under_every_sign_in_is_one_author() {
    let (api, domain) = with_ann("author").await;
    let path = format!("/domains/{domain}/documents");
    assert_eq!(write(&api, &path, "old", "a.md").await, StatusCode::CREATED);
    let api = move_realm(api).await;
    let token = api.realm.user("new", "ann@example.com");
    assert_eq!(write(&api, &path, "new", "b.md").await, StatusCode::CREATED);
    for author in ["user:old", "user:new"] {
        let (_, changes) = api
            .get(
                &format!("/domains/{domain}/changes?author={author}"),
                &token,
            )
            .await;
        assert_eq!(changes["items"].as_array().unwrap().len(), 2, "{changes}");
    }
}

/// Roles bound before users existed: the old `sub` becomes the user ID, and
/// where one address holds two, both lead to the newest.
#[tokio::test]
async fn an_upgrade_keeps_roles_already_held() {
    let (api, work) = with_ann("upgrade").await;
    let home = api.domain("Home").await;
    api.grant(&home, "ann@example.com", "read").await;
    let ann = api.realm.user("old", "ann@example.com");
    assert_eq!(domains(&api, &ann).await.as_array().unwrap().len(), 2);
    let (_, dir) = api.stop();

    let system = rusqlite::Connection::open(dir.join("system.db")).unwrap();
    system
        .execute_batch("DELETE FROM users; DELETE FROM sign_ins; DELETE FROM meta;")
        .unwrap();
    let state =
        rusqlite::Connection::open(dir.join("domains").join(&home).join("state.db")).unwrap();
    state
        .execute_batch(
            "UPDATE members SET user_id = 'newer', created_at = '2999-01-01T00:00:00.000Z'
             WHERE email = 'ann@example.com';",
        )
        .unwrap();
    drop((system, state));

    let api = Api::start_in(Realm::start().await, dir).await;
    let (_, me) = api
        .get("/me", &api.realm.user("third", "ann@example.com"))
        .await;
    assert_eq!(me["actor"], "user:newer");
    let held: Vec<&str> = me["domains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert!(
        held.contains(&work.as_str()) && held.contains(&home.as_str()),
        "{me}"
    );
}

/// A domain made before the email was verified follows its creator once the
/// sign-in is linked.
#[tokio::test]
async fn roles_held_before_linking_move_to_the_user() {
    let (api, _) = with_ann("adopt").await;
    let api = move_realm(api).await;
    let mut claims = api.realm.user_claims(WEB, "new", "ann@example.com");
    claims["email_verified"] = json!(false);
    claims["resource_access"] =
        json!({ common::AUDIENCE: { "roles": ["split-brain-system-admin"] } });
    let (status, _) = api
        .post(
            "/domains",
            &api.realm.sign(&claims),
            json!({ "name": "Early" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let ann = api.realm.user("new", "ann@example.com");
    assert_eq!(domains(&api, &ann).await.as_array().unwrap().len(), 2);
}
