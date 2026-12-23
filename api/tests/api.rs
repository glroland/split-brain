//! Sign-in, domains, roles and agents, over HTTP with tokens signed by a key
//! the test generates.

use std::sync::atomic::Ordering;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

mod common;
use common::{AUDIENCE, Api, WEB, now};

const OK: StatusCode = StatusCode::OK;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const UNAUTHORIZED: StatusCode = StatusCode::UNAUTHORIZED;

// ----- tokens -----

#[tokio::test]
async fn a_valid_token_is_accepted_and_describes_the_caller() {
    let api = Api::start("valid").await;
    let (status, body) = api
        .get("/me", &api.realm.user("u1", "Ann@Example.com"))
        .await;
    assert_eq!(status, OK);
    assert_eq!(body["actor"], "user:u1");
    assert_eq!(body["client"], WEB);
    assert_eq!(body["email"], "ann@example.com");
    assert_eq!(body["system_admin"], false);
    assert_eq!(body["domains"], json!([]));
}

#[tokio::test]
async fn requests_without_a_good_token_are_refused() {
    let api = Api::start("refused").await;
    let realm = &api.realm;
    let good = realm.user_claims(WEB, "u1", "a@example.com");
    let other_realm = common::Realm::start().await;

    let mut wrong_issuer = good.clone();
    wrong_issuer["iss"] = json!("https://elsewhere.example.com/realms/test");
    let mut wrong_audience = good.clone();
    wrong_audience["aud"] = json!("something-else");
    let mut expired = good.clone();
    expired["iat"] = json!(now() - 600);
    expired["exp"] = json!(now() - 300);
    let mut too_long = good.clone();
    too_long["exp"] = json!(now() + 301);
    let mut no_issue_time = good.clone();
    no_issue_time.as_object_mut().unwrap().remove("iat");
    let mut no_client = good.clone();
    no_client.as_object_mut().unwrap().remove("azp");
    let mut no_subject = good.clone();
    no_subject.as_object_mut().unwrap().remove("sub");

    let mut cases = vec![
        ("wrong issuer", realm.sign(&wrong_issuer)),
        ("wrong audience", realm.sign(&wrong_audience)),
        ("expired", realm.sign(&expired)),
        ("lives too long", realm.sign(&too_long)),
        ("no issue time", realm.sign(&no_issue_time)),
        ("no client", realm.sign(&no_client)),
        ("no subject", realm.sign(&no_subject)),
        // Same key ID, different key.
        ("signed by another key", other_realm.sign(&good)),
        ("not a token", "abc.def.ghi".to_string()),
        ("empty", String::new()),
    ];
    let shared_secret = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &good,
        &jsonwebtoken::EncodingKey::from_secret(b"secret").unwrap(),
    )
    .unwrap();
    cases.push(("symmetric algorithm", shared_secret));

    for (name, token) in cases {
        let (status, body) = api.get("/me", &token).await;
        assert_eq!(status, UNAUTHORIZED, "{name}: {body}");
        assert_eq!(body["status"], 401, "{name}");
    }
    let (status, _) = api.send(Method::GET, "/me", None, None).await;
    assert_eq!(status, UNAUTHORIZED);
}

#[tokio::test]
async fn only_an_agents_own_token_may_live_for_hours() {
    let api = Api::start("agent-lifetime").await;
    api.register_agent("bot").await;
    let realm = &api.realm;
    let agent = |seconds: u64| {
        let issued = now();
        realm.sign(&json!({
            "iss": realm.issuer,
            "aud": AUDIENCE,
            "sub": "service-bot",
            "azp": "split-brain-agent-bot",
            "preferred_username": "service-account-split-brain-agent-bot",
            "iat": issued,
            "exp": issued + seconds,
        }))
    };
    assert_eq!(api.get("/me", &agent(8 * 60 * 60)).await.0, OK);
    assert_eq!(
        api.get("/me", &agent(8 * 60 * 60 + 1)).await.0,
        UNAUTHORIZED
    );

    // A person keeps the short limit, however they signed in.
    for client in [WEB, "split-brain-agent-bot"] {
        let mut claims = realm.user_claims(client, "u1", "a@example.com");
        claims["exp"] = json!(now() + 3600);
        let (status, _) = api.get("/me", &realm.sign(&claims)).await;
        assert_eq!(status, UNAUTHORIZED, "{client}");
    }
}

#[tokio::test]
async fn a_refused_token_asks_for_a_bearer_token() {
    let api = Api::start("challenge").await;
    let response = reqwest::get(format!("{}/me", api.base)).await.unwrap();
    assert_eq!(response.status(), UNAUTHORIZED);
    assert_eq!(response.headers()["www-authenticate"], "Bearer");
    assert_eq!(
        response.headers()["content-type"],
        "application/problem+json"
    );
}

#[tokio::test]
async fn unknown_signing_keys_do_not_cause_a_refetch_storm() {
    let api = Api::start("keys").await;
    api.get("/me", &api.realm.user("u1", "a@example.com")).await;
    assert_eq!(api.realm.fetches.load(Ordering::SeqCst), 1);

    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::ES256);
    header.kid = Some("rotated-key".into());
    let (stranger, _) = common::key_pair();
    let token = jsonwebtoken::encode(
        &header,
        &api.realm.user_claims(WEB, "u1", "a@example.com"),
        &stranger,
    )
    .unwrap();
    for _ in 0..3 {
        let (status, _) = api.get("/me", &token).await;
        assert_eq!(status, UNAUTHORIZED);
    }
    assert_eq!(api.realm.fetches.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn only_the_web_client_can_carry_system_admin() {
    let api = Api::start("sysadmin-clients").await;
    let (_, body) = api.get("/me", &api.realm.system_admin()).await;
    assert_eq!(body["system_admin"], true);

    // The role is for this API's client, not any other client's.
    let mut elsewhere = api.realm.user_claims(WEB, "u2", "b@example.com");
    elsewhere["resource_access"] =
        json!({ "another-client": { "roles": ["split-brain-system-admin"] } });
    let (_, body) = api.get("/me", &api.realm.sign(&elsewhere)).await;
    assert_eq!(body["system_admin"], false);

    // An app acting for a system admin gains no admin power.
    api.register_agent("helper").await;
    let mut through_app =
        api.realm
            .user_claims("split-brain-agent-helper", "root", "root@example.com");
    through_app["resource_access"] = json!({ AUDIENCE: { "roles": ["split-brain-system-admin"] } });
    let (status, body) = api.get("/me", &api.realm.sign(&through_app)).await;
    assert_eq!(status, OK);
    assert_eq!(body["system_admin"], false);
    let (status, _) = api.get("/agents", &api.realm.sign(&through_app)).await;
    assert_eq!(status, FORBIDDEN);
}

#[tokio::test]
async fn unregistered_clients_are_refused() {
    let api = Api::start("clients").await;
    let stranger = api.realm.sign(
        &api.realm
            .user_claims("some-other-app", "u1", "a@example.com"),
    );
    assert_eq!(api.get("/me", &stranger).await.0, FORBIDDEN);
    // Right name, but nobody registered it.
    let unregistered = api.realm.app("ghost", "u1", "a@example.com");
    assert_eq!(api.get("/me", &unregistered).await.0, FORBIDDEN);
    assert_eq!(api.get("/me", &api.realm.agent("ghost")).await.0, FORBIDDEN);
    // The web client's own service account is not a person.
    let mut own = api.realm.user_claims(WEB, "svc", "x@example.com");
    own["preferred_username"] = json!(format!("service-account-{WEB}"));
    assert_eq!(api.get("/me", &api.realm.sign(&own)).await.0, FORBIDDEN);
}

#[tokio::test]
async fn health_is_the_only_route_without_sign_in() {
    let api = Api::start("open-routes").await;
    let (status, body) = api.send(Method::GET, "/health", None, None).await;
    assert_eq!(status, OK);
    assert_eq!(body, json!({ "status": "ok" }));
    let domain = api.domain("Work").await;
    for (method, path) in [
        (Method::GET, "/me".to_string()),
        (Method::GET, "/domains".to_string()),
        (Method::POST, "/domains".to_string()),
        (Method::PATCH, format!("/domains/{domain}")),
        (Method::GET, format!("/domains/{domain}/members")),
        (Method::PUT, format!("/domains/{domain}/members")),
        (Method::DELETE, format!("/domains/{domain}/members")),
        (Method::GET, format!("/domains/{domain}/audit")),
        (Method::GET, "/audit".to_string()),
        (Method::GET, "/backups".to_string()),
        (Method::GET, format!("/domains/{domain}/candidates")),
        (Method::GET, "/agents".to_string()),
        (Method::POST, "/agents".to_string()),
        (Method::PATCH, "/agents/x".to_string()),
        (Method::DELETE, "/agents/x".to_string()),
    ] {
        let (status, _) = api.send(method.clone(), &path, None, Some(json!({}))).await;
        assert_eq!(status, UNAUTHORIZED, "{method} {path}");
    }
}

// ----- domains -----

#[tokio::test]
async fn only_a_system_admin_manages_domains() {
    let api = Api::start("manage").await;
    let user = api.realm.user("u1", "a@example.com");
    let (status, _) = api.post("/domains", &user, json!({ "name": "Work" })).await;
    assert_eq!(status, FORBIDDEN);

    let id = api.domain("Work").await;
    // Someone with a role, even admin, cannot change the domain itself.
    api.grant(&id, "a@example.com", "admin").await;
    let (status, _) = api
        .patch(&format!("/domains/{id}"), &user, json!({ "name": "Mine" }))
        .await;
    assert_eq!(status, FORBIDDEN);
    // Someone without one is told nothing.
    let stranger = api.realm.user("u2", "b@example.com");
    let (status, _) = api
        .patch(
            &format!("/domains/{id}"),
            &stranger,
            json!({ "name": "Mine" }),
        )
        .await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn whoever_creates_a_domain_becomes_its_admin() {
    let api = Api::start("creator").await;
    let admin = api.realm.system_admin();
    let id = api.domain("Work").await;
    let (_, me) = api.get("/me", &admin).await;
    assert_eq!(me["domains"][0]["id"], id.as_str());
    assert_eq!(me["domains"][0]["role"], "admin");

    // Without a verified email the creator still gets the role, bound to them
    // at once, so nobody else with that address can claim it.
    let mut claims = api.realm.user_claims(WEB, "other", "other@example.com");
    claims["email_verified"] = json!(false);
    claims["resource_access"] = json!({ AUDIENCE: { "roles": ["split-brain-system-admin"] } });
    let unverified = api.realm.sign(&claims);
    let (status, home) = api
        .post("/domains", &unverified, json!({ "name": "Home" }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let home = home["id"].as_str().unwrap();
    let (_, members) = api.get(&format!("/domains/{home}/members"), &admin).await;
    assert_eq!(members[0]["email"], "other@example.com");
    assert_eq!(members[0]["signed_in"], true);
    let (_, me) = api
        .get("/me", &api.realm.user("else", "other@example.com"))
        .await;
    assert_eq!(me["domains"], json!([]));

    // A token with no address at all gives no role to list it by.
    claims.as_object_mut().unwrap().remove("email");
    let (_, play) = api
        .post(
            "/domains",
            &api.realm.sign(&claims),
            json!({ "name": "Play" }),
        )
        .await;
    let play = play["id"].as_str().unwrap();
    let (_, members) = api.get(&format!("/domains/{play}/members"), &admin).await;
    assert_eq!(members, json!([]));
}

#[tokio::test]
async fn domains_get_names_colours_and_their_own_directory() {
    let api = Api::start("create").await;
    let admin = api.realm.system_admin();
    let (status, first) = api
        .post("/domains", &admin, json!({ "name": "  Work  " }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(first["name"], "Work");
    assert_eq!(first["archived"], false);
    let (_, second) = api
        .post("/domains", &admin, json!({ "name": "Home" }))
        .await;
    assert_ne!(first["colour"], second["colour"]);
    let (_, chosen) = api
        .post(
            "/domains",
            &admin,
            json!({ "name": "Play", "colour": "#ABCDEF" }),
        )
        .await;
    assert_eq!(chosen["colour"], "#abcdef");

    let id = first["id"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok());
    assert!(api.dir.join("system.db").is_file());
    assert!(api.dir.join("domains").join(id).join("state.db").is_file());

    for body in [
        json!({ "name": "" }),
        json!({ "name": "x".repeat(61) }),
        json!({ "name": "tab\there" }),
        json!({ "name": "Ok", "colour": "red" }),
        json!({ "name": "Ok", "colour": "#12345" }),
        json!({ "name": "Ok", "unknown": 1 }),
        json!({}),
    ] {
        let (status, body) = api.post("/domains", &admin, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let (status, _) = api
        .post("/domains", &admin, json!({ "name": "WORK" }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // A refused create leaves nothing behind.
    let count = std::fs::read_dir(api.dir.join("domains")).unwrap().count();
    assert_eq!(count, 3);
}

#[tokio::test]
async fn renaming_recolouring_and_archiving() {
    let api = Api::start("archive").await;
    let admin = api.realm.system_admin();
    let work = api.domain("Work").await;
    let home = api.domain("Home").await;
    api.grant(&work, "a@example.com", "admin").await;
    let user = api.realm.user("u1", "a@example.com");
    let path = format!("/domains/{work}");

    let (status, body) = api
        .patch(
            &path,
            &admin,
            json!({ "name": "Office", "colour": "#000000" }),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(
        (body["name"].as_str(), body["colour"].as_str()),
        (Some("Office"), Some("#000000"))
    );
    let (status, _) = api.patch(&path, &admin, json!({ "name": "home" })).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Archiving hides it from the person's list, but not from the system admin's.
    let (_, body) = api.patch(&path, &admin, json!({ "archived": true })).await;
    assert_eq!(body["archived"], true);
    let (_, mine) = api.get("/domains", &user).await;
    assert_eq!(mine, json!([]));
    let (_, me) = api.get("/me", &user).await;
    assert_eq!(me["domains"], json!([]));
    let (status, all) = api.get("/domains?scope=all", &admin).await;
    assert_eq!(status, OK);
    let names: Vec<_> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Home", "Office"]);
    assert_eq!(all[1]["archived"], true);
    assert_eq!(all[1]["role"], "admin");

    // The name is free again while it is archived, and then blocks restoring.
    let (status, _) = api
        .post("/domains", &admin, json!({ "name": "Office" }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = api.patch(&path, &admin, json!({ "archived": false })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = api
        .patch(
            &path,
            &admin,
            json!({ "name": "Old office", "archived": false }),
        )
        .await;
    assert_eq!(status, OK);
    let (_, mine) = api.get("/domains", &user).await;
    assert_eq!(mine[0]["name"], "Old office");
    assert_eq!(mine[0]["role"], "admin");
    let _ = home;

    let (_, audit) = api.get("/audit?limit=200", &admin).await;
    let events: Vec<_> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();
    for expected in [
        "domain.created",
        "domain.renamed",
        "domain.recoloured",
        "domain.archived",
        "domain.restored",
    ] {
        assert!(
            events.contains(&expected),
            "{expected} missing from {events:?}"
        );
    }
}

#[tokio::test]
async fn the_all_scope_is_for_system_admins() {
    let api = Api::start("scope").await;
    api.domain("Work").await;
    let user = api.realm.user("u1", "a@example.com");
    assert_eq!(api.get("/domains?scope=all", &user).await.0, FORBIDDEN);
    assert_eq!(
        api.get("/domains?scope=nonsense", &user).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(api.get("/domains?scope=own", &user).await, (OK, json!([])));
}

// ----- roles -----

#[tokio::test]
async fn a_role_given_by_email_binds_at_the_first_verified_request() {
    let api = Api::start("bind").await;
    let id = api.domain("Work").await;
    api.grant(&id, "Ann@Example.com", "read").await;
    let admin = api.realm.system_admin();
    let members_path = format!("/domains/{id}/members");

    let (_, members) = api.get(&members_path, &admin).await;
    assert_eq!(
        members,
        json!([
            { "email": "ann@example.com", "agent": null, "role": "read", "signed_in": false },
            { "email": "root@example.com", "agent": null, "role": "admin", "signed_in": true },
        ])
    );

    // An unverified email proves nothing.
    let mut unverified = api.realm.user_claims(WEB, "ann", "ann@example.com");
    unverified["email_verified"] = json!(false);
    let (_, me) = api.get("/me", &api.realm.sign(&unverified)).await;
    assert_eq!(me["domains"], json!([]));
    assert_eq!(me["email"], Value::Null);

    let ann = api.realm.user("ann", "ann@example.com");
    let (_, me) = api.get("/me", &ann).await;
    assert_eq!(me["domains"][0]["role"], "read");
    let (_, members) = api.get(&members_path, &admin).await;
    assert_eq!(members[0]["signed_in"], true);

    // The role now belongs to that person, whatever email they use later,
    // and nobody else who reuses the address takes it over.
    let (_, me) = api
        .get("/me", &api.realm.user("ann", "ann.new@example.com"))
        .await;
    assert_eq!(me["domains"][0]["role"], "read");
    let (_, me) = api
        .get("/me", &api.realm.user("someone-else", "ann@example.com"))
        .await;
    assert_eq!(me["domains"], json!([]));
}

#[tokio::test]
async fn domain_admins_manage_roles_and_others_cannot() {
    let api = Api::start("roles").await;
    let id = api.domain("Work").await;
    for (email, role) in [
        ("admin@example.com", "admin"),
        ("rw@example.com", "read-write"),
        ("ro@example.com", "read"),
    ] {
        api.grant(&id, email, role).await;
    }
    let path = format!("/domains/{id}/members");
    let body = json!({ "email": "new@example.com", "role": "read" });

    for (sub, email, can) in [
        ("admin", "admin@example.com", true),
        ("rw", "rw@example.com", false),
        ("ro", "ro@example.com", false),
    ] {
        let token = api.realm.user(sub, email);
        let listed = api.get(&path, &token).await.0;
        let put = api.put(&path, &token, body.clone()).await.0;
        let removed = api
            .delete(&format!("{path}?email=new@example.com"), &token)
            .await
            .0;
        if can {
            assert_eq!((listed, put), (OK, StatusCode::CREATED), "{sub}");
            assert_eq!(removed, StatusCode::NO_CONTENT, "{sub}");
        } else {
            assert_eq!(
                (listed, put, removed),
                (FORBIDDEN, FORBIDDEN, FORBIDDEN),
                "{sub}"
            );
        }
    }
}

#[tokio::test]
async fn role_changes_apply_on_the_next_request() {
    let api = Api::start("immediate").await;
    let id = api.domain("Work").await;
    api.grant(&id, "a@example.com", "admin").await;
    let user = api.realm.user("u1", "a@example.com");
    let path = format!("/domains/{id}/members");
    assert_eq!(api.get(&path, &user).await.0, OK);

    api.grant(&id, "a@example.com", "read").await;
    assert_eq!(api.get(&path, &user).await.0, FORBIDDEN);

    let admin = api.realm.system_admin();
    assert_eq!(
        api.delete(&format!("{path}?email=a@example.com"), &admin)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(api.get(&path, &user).await.0, NOT_FOUND);
    assert_eq!(
        api.delete(&format!("{path}?email=a@example.com"), &admin)
            .await
            .0,
        NOT_FOUND
    );
}

#[tokio::test]
async fn the_last_domain_admin_can_be_removed_by_a_system_admin_recovery() {
    let api = Api::start("last-admin").await;
    let id = api.domain("Work").await;
    api.grant(&id, "a@example.com", "admin").await;
    let user = api.realm.user("u1", "a@example.com");
    let path = format!("/domains/{id}/members");
    assert_eq!(
        api.delete(&format!("{path}?email=a@example.com"), &user)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    api.grant(&id, "b@example.com", "admin").await;
    let (_, members) = api.get(&path, &api.realm.system_admin()).await;
    assert_eq!(members[0]["email"], "b@example.com");
}

#[tokio::test]
async fn member_requests_are_checked() {
    let api = Api::start("member-input").await;
    let id = api.domain("Work").await;
    let admin = api.realm.system_admin();
    let path = format!("/domains/{id}/members");
    for body in [
        json!({ "role": "read" }),
        json!({ "email": "a@example.com", "agent": "x", "role": "read" }),
        json!({ "email": "not-an-email", "role": "read" }),
        json!({ "email": "a b@example.com", "role": "read" }),
        json!({ "email": "a@example.com", "role": "owner" }),
        json!({ "email": "a@example.com" }),
        json!({ "email": "a@example.com", "role": "read", "extra": 1 }),
    ] {
        let (status, response) = api.put(&path, &admin, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {response}");
        assert_eq!(response["status"], 400);
    }
    let (status, _) = api.delete(&path, &admin).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = api.send(Method::PUT, &path, Some(&admin), None).await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn archived_domains_are_read_only() {
    let api = Api::start("archived-roles").await;
    let id = api.domain("Work").await;
    api.grant(&id, "a@example.com", "admin").await;
    let admin = api.realm.system_admin();
    api.patch(
        &format!("/domains/{id}"),
        &admin,
        json!({ "archived": true }),
    )
    .await;
    let user = api.realm.user("u1", "a@example.com");
    let path = format!("/domains/{id}/members");

    assert_eq!(api.get(&path, &user).await.0, OK);
    let body = json!({ "email": "b@example.com", "role": "read" });
    assert_eq!(
        api.put(&path, &user, body.clone()).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(api.put(&path, &admin, body).await.0, StatusCode::CONFLICT);
    assert_eq!(
        api.delete(&format!("{path}?email=a@example.com"), &admin)
            .await
            .0,
        StatusCode::CONFLICT
    );
}

// ----- separation between domains -----

#[tokio::test]
async fn another_domain_looks_like_one_that_does_not_exist() {
    let api = Api::start("separation").await;
    let work = api.domain("Work").await;
    let home = api.domain("Home").await;
    api.grant(&work, "a@example.com", "admin").await;
    let user = api.realm.user("u1", "a@example.com");

    assert_eq!(
        api.get(&format!("/domains/{work}/members"), &user).await.0,
        OK
    );
    let missing = uuid::Uuid::new_v4();
    for path in ["members", "audit"] {
        let denied = api.get(&format!("/domains/{home}/{path}"), &user).await;
        let absent = api.get(&format!("/domains/{missing}/{path}"), &user).await;
        let nonsense = api.get(&format!("/domains/not-a-uuid/{path}"), &user).await;
        assert_eq!(denied, absent, "{path}");
        assert_eq!(denied, nonsense, "{path}");
        assert_eq!(denied.0, NOT_FOUND);
    }
    let body = json!({ "email": "x@example.com", "role": "read" });
    assert_eq!(
        api.put(&format!("/domains/{home}/members"), &user, body)
            .await
            .0,
        NOT_FOUND
    );

    // Path tricks do not reach a directory.
    for id in ["..", "../..", "%2e%2e", "..%2f..%2fsystem.db"] {
        assert_eq!(
            api.get(&format!("/domains/{id}/members"), &user).await.0,
            NOT_FOUND,
            "{id}"
        );
    }
    // Agent roles are separate per domain too.
    api.register_agent("bot").await;
    api.grant_agent(&work, "bot", "read-write").await;
    let (_, me) = api.get("/me", &api.realm.agent("bot")).await;
    assert_eq!(me["domains"].as_array().unwrap().len(), 1);
    assert_eq!(me["domains"][0]["id"], work.as_str());
    assert_eq!(
        api.get(&format!("/domains/{home}/members"), &api.realm.agent("bot"))
            .await
            .0,
        NOT_FOUND
    );
}

#[tokio::test]
async fn a_system_admin_has_no_content_access_without_a_role() {
    let api = Api::start("no-content").await;
    let id = api.domain("Work").await;
    let admin = api.realm.system_admin();
    let own = format!("/domains/{id}/members?email=root@example.com");
    assert_eq!(api.delete(&own, &admin).await.0, StatusCode::NO_CONTENT);
    let (_, all) = api.get("/domains?scope=all", &admin).await;
    assert_eq!(all[0]["role"], Value::Null);
    let (_, me) = api.get("/me", &admin).await;
    assert_eq!(me["domains"], json!([]));
    // They assign roles, but the domain's own audit log is for its admins.
    assert_eq!(
        api.get(&format!("/domains/{id}/members"), &admin).await.0,
        OK
    );
    assert_eq!(
        api.get(&format!("/domains/{id}/audit"), &admin).await.0,
        FORBIDDEN
    );
}

// ----- agents -----

#[tokio::test]
async fn agents_are_registered_then_granted_roles() {
    let api = Api::start("agents").await;
    let admin = api.realm.system_admin();
    let id = api.domain("Work").await;
    let members = format!("/domains/{id}/members");

    // Not registered yet.
    let body = json!({ "agent": "bot", "role": "read" });
    assert_eq!(
        api.put(&members, &admin, body.clone()).await.0,
        StatusCode::BAD_REQUEST
    );

    let (status, agent) = api.post("/agents", &admin, json!({ "name": "bot" })).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        agent,
        json!({ "name": "bot", "client_id": "split-brain-agent-bot", "enabled": true, "connected": false })
    );
    assert_eq!(
        api.post("/agents", &admin, json!({ "name": "bot" }))
            .await
            .0,
        StatusCode::CONFLICT
    );
    for name in [
        "",
        "Bot",
        "a_b",
        "a--b",
        "-a",
        "a-",
        "a b",
        &"x".repeat(41),
        "../x",
    ] {
        assert_eq!(
            api.post("/agents", &admin, json!({ "name": name })).await.0,
            StatusCode::BAD_REQUEST,
            "{name:?}"
        );
    }

    assert_eq!(api.put(&members, &admin, body).await.0, StatusCode::CREATED);
    // Never a domain admin.
    let (status, _) = api
        .put(&members, &admin, json!({ "agent": "bot", "role": "admin" }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let bot = api.realm.agent("bot");
    let (_, me) = api.get("/me", &bot).await;
    assert_eq!(me["actor"], "agent:bot");
    assert_eq!(me["domains"][0]["role"], "read");
    // It cannot manage anything.
    assert_eq!(api.get(&members, &bot).await.0, FORBIDDEN);
    assert_eq!(api.get("/agents", &bot).await.0, FORBIDDEN);
    assert_eq!(
        api.post("/domains", &bot, json!({ "name": "X" })).await.0,
        FORBIDDEN
    );

    let (_, listed) = api.get("/agents", &admin).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["connected"], true);
    let (_, listed) = api.get(&members, &admin).await;
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["agent"] == "bot" && m["signed_in"] == true)
    );
}

#[tokio::test]
async fn people_are_suggested_to_system_admins_only() {
    let api = Api::start("candidates").await;
    let id = api.domain("Work").await;
    api.grant(&id, "boss@example.com", "admin").await;
    api.grant(&id, "typo@example.com", "read").await;
    api.register_agent("bot").await;
    let boss = api.realm.user("boss", "boss@example.com");
    let admin = api.realm.system_admin();
    let path = format!("/domains/{id}/candidates");

    let (status, found) = api
        .get(&format!("{path}?email=TYPO@example.com"), &boss)
        .await;
    assert_eq!(status, OK);
    assert_eq!(found["known"], false);
    assert_eq!(found["people"], json!([]));
    assert_eq!(found["agents"][0]["name"], "bot");
    assert_eq!(found["agents"][0]["connected"], false);

    let (_, found) = api
        .get(&format!("{path}?email=boss@example.com"), &admin)
        .await;
    assert_eq!(found["known"], true);
    assert!(
        found["people"]
            .as_array()
            .unwrap()
            .contains(&json!("boss@example.com"))
    );
    assert_eq!(api.get(&path, &admin).await.1["known"], Value::Null);
}

#[tokio::test]
async fn disabling_or_removing_an_agent_stops_it_at_once() {
    let api = Api::start("agent-off").await;
    let admin = api.realm.system_admin();
    let id = api.domain("Work").await;
    api.register_agent("bot").await;
    api.grant_agent(&id, "bot", "read-write").await;
    let bot = api.realm.agent("bot");
    assert_eq!(api.get("/me", &bot).await.0, OK);

    let (status, agent) = api
        .patch("/agents/bot", &admin, json!({ "enabled": false }))
        .await;
    assert_eq!((status, &agent["enabled"]), (OK, &json!(false)));
    assert_eq!(api.get("/me", &bot).await.0, FORBIDDEN);
    assert_eq!(
        api.get("/me", &api.realm.app("bot", "u1", "a@example.com"))
            .await
            .0,
        FORBIDDEN
    );

    api.patch("/agents/bot", &admin, json!({ "enabled": true }))
        .await;
    assert_eq!(api.get("/me", &bot).await.0, OK);

    assert_eq!(
        api.delete("/agents/bot", &admin).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(api.get("/me", &bot).await.0, FORBIDDEN);
    assert_eq!(api.delete("/agents/bot", &admin).await.0, NOT_FOUND);
    assert_eq!(
        api.patch("/agents/bot", &admin, json!({ "enabled": true }))
            .await
            .0,
        NOT_FOUND
    );
    // Its role stays in the domain, and does nothing until it is registered again.
    let (_, members) = api.get(&format!("/domains/{id}/members"), &admin).await;
    assert!(
        members
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["agent"] == "bot")
    );
    api.register_agent("bot").await;
    assert_eq!(
        api.get("/me", &bot).await.1["domains"][0]["role"],
        "read-write"
    );
}

#[tokio::test]
async fn an_app_acting_for_a_user_gets_the_lower_role() {
    let api = Api::start("acting-for").await;
    let id = api.domain("Work").await;
    api.grant(&id, "a@example.com", "admin").await;
    api.register_agent("app").await;
    let members = format!("/domains/{id}/members");
    let direct = api.realm.user("u1", "a@example.com");
    let through_app = api.realm.app("app", "u1", "a@example.com");

    // The app has no role in the domain, so it sees nothing through the person.
    assert_eq!(api.get(&members, &direct).await.0, OK);
    assert_eq!(api.get(&members, &through_app).await.0, NOT_FOUND);
    let (_, me) = api.get("/me", &through_app).await;
    assert_eq!(
        (me["actor"].as_str(), me["client"].as_str()),
        (Some("user:u1"), Some("split-brain-agent-app"))
    );
    assert_eq!(me["domains"], json!([]));

    // With read-write the person's admin role is cut down to that.
    api.grant_agent(&id, "app", "read-write").await;
    assert_eq!(api.get(&members, &through_app).await.0, FORBIDDEN);
    let (_, me) = api.get("/me", &through_app).await;
    assert_eq!(me["domains"][0]["role"], "read-write");

    // And a person with less than the app gets the person's role.
    api.grant(&id, "a@example.com", "read").await;
    let (_, me) = api.get("/me", &through_app).await;
    assert_eq!(me["domains"][0]["role"], "read");
    // The same person through the web app keeps their own role.
    let (_, me) = api.get("/me", &direct).await;
    assert_eq!(me["domains"][0]["role"], "read");

    // A person with no role gains none from the app.
    let (_, me) = api
        .get("/me", &api.realm.app("app", "u9", "nobody@example.com"))
        .await;
    assert_eq!(me["domains"], json!([]));
}

// ----- audit -----

#[tokio::test]
async fn role_changes_are_audited_without_content() {
    let api = Api::start("audit").await;
    let id = api.domain("Work").await;
    api.grant(&id, "boss@example.com", "admin").await;
    let boss = api.realm.user("boss", "boss@example.com");
    let members = format!("/domains/{id}/members");
    api.put(
        &members,
        &boss,
        json!({ "email": "x@example.com", "role": "read" }),
    )
    .await;
    api.put(
        &members,
        &boss,
        json!({ "email": "x@example.com", "role": "read-write" }),
    )
    .await;
    api.delete(&format!("{members}?email=x@example.com"), &boss)
        .await;

    let (status, page) = api.get(&format!("/domains/{id}/audit"), &boss).await;
    assert_eq!(status, OK);
    let items = page["items"].as_array().unwrap();
    let events: Vec<_> = items
        .iter()
        .map(|e| {
            (
                e["event"].as_str().unwrap(),
                e["target"].as_str().unwrap(),
                e["detail"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        events,
        [
            ("role.removed", "x@example.com", ""),
            ("role.changed", "x@example.com", "read-write"),
            ("role.granted", "x@example.com", "read"),
            ("role.granted", "boss@example.com", "admin"),
            ("role.granted", "root@example.com", "admin"),
        ]
    );
    assert_eq!(items[0]["actor"], "user:boss");
    // The system admin's grant of the first role is in the central log, naming
    // the domain and role but not the person.
    let (_, system) = api.get("/audit", &api.realm.system_admin()).await;
    let central: Vec<_> = system["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect();
    assert_eq!(central, ["role.changed", "role.changed", "domain.created"]);
    assert!(!system.to_string().contains("boss@example.com"));
}

#[tokio::test]
async fn audit_logs_are_paged_and_limited_to_their_readers() {
    let api = Api::start("audit-pages").await;
    let admin = api.realm.system_admin();
    for name in ["A", "B", "C", "D", "E"] {
        api.domain(name).await;
    }
    let (_, first) = api.get("/audit?limit=2", &admin).await;
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let next = first["next"].as_i64().unwrap();
    let (_, second) = api
        .get(&format!("/audit?limit=2&before={next}"), &admin)
        .await;
    assert!(second["items"][0]["seq"].as_i64().unwrap() < next);
    let (_, last) = api.get("/audit?limit=2&before=3", &admin).await;
    assert_eq!(last["items"].as_array().unwrap().len(), 2);
    let (_, rest) = api.get("/audit?limit=10&before=2", &admin).await;
    assert_eq!(rest["next"], Value::Null);

    for bad in ["limit=0", "limit=201", "limit=x", "before=x"] {
        assert_eq!(
            api.get(&format!("/audit?{bad}"), &admin).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let user = api.realm.user("u1", "a@example.com");
    assert_eq!(api.get("/audit", &user).await.0, FORBIDDEN);
}

// ----- restarts -----

#[tokio::test]
async fn domains_and_roles_survive_a_restart() {
    let api = Api::start("restart").await;
    let id = api.domain("Work").await;
    api.grant(&id, "a@example.com", "read").await;
    api.register_agent("bot").await;
    let (realm, dir) = api.stop();

    let api = Api::start_in(realm, dir).await;
    let (_, me) = api.get("/me", &api.realm.user("u1", "a@example.com")).await;
    assert_eq!(me["domains"][0]["name"], "Work");
    assert_eq!(me["domains"][0]["role"], "read");
    assert_eq!(
        api.get("/agents", &api.realm.system_admin()).await.1[0]["name"],
        "bot"
    );
}

#[tokio::test]
async fn a_database_from_a_newer_release_is_refused() {
    let api = Api::start("newer").await;
    let id = api.domain("Work").await;
    let (realm, dir) = api.stop();
    let db = rusqlite::Connection::open(dir.join("domains").join(&id).join("state.db")).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    drop(db);
    let error = split_brain_api::state::AppState::open(&common::config(&realm, &dir))
        .err()
        .expect("must refuse");
    assert!(error.contains("newer"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn dev_sign_in_takes_fixed_tokens_from_this_machine_only() {
    let realm = common::Realm::start().await;
    let real = realm.system_admin();
    let mut settings = common::config(&realm, &common::temp_dir("dev-sign-in"));
    settings.auth.dev_sign_in = true;
    let api = common::Api::start_settings(realm, settings).await;

    let (status, me) = api.get("/me", "dev-admin").await;
    assert_eq!(
        (status, &me["system_admin"]),
        (StatusCode::OK, &json!(true))
    );
    let (status, me) = api.get("/me", "dev-user").await;
    assert_eq!(
        (status, &me["system_admin"]),
        (StatusCode::OK, &json!(false))
    );
    // An agent still has to be registered.
    let (status, _) = api.get("/me", "dev-agent-test").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let body = json!({ "name": "test" });
    let (status, _) = api.post("/agents", "dev-admin", body).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = api.get("/me", "dev-agent-test").await;
    assert_eq!(status, StatusCode::OK);
    // Real tokens and made-up ones are refused.
    for token in [real.as_str(), "dev-root", "dev-agent-"] {
        let (status, _) = api.get("/me", token).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{token}");
    }
}
