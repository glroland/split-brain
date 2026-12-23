//! Forums: short messages in one file. Posting, replying, and above all that a
//! deleted message is only ever `<deleted>` to everyone but a domain admin
//! using the web app.

mod common;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

struct Forum {
    api: Api,
    domain: String,
    id: String,
    writer: String,
    other: String,
    reader: String,
    admin: String,
}

impl Forum {
    fn url(&self, rest: &str) -> String {
        format!("/domains/{}/documents/{}{rest}", self.domain, self.id)
    }

    async fn post(&self, token: &str, body: Value) -> (StatusCode, Value) {
        self.api.post(&self.url("/messages"), token, body).await
    }

    async fn messages(&self, token: &str, query: &str) -> Value {
        let (status, body) = self
            .api
            .get(&self.url(&format!("/messages{query}")), token)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn thread(&self) -> (String, String) {
        let (status, first) = self
            .post(
                &self.writer,
                json!({"topic": "Release plan", "text": "What ships first?"}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{first}");
        let (status, reply) = self
            .post(
                &self.other,
                json!({"parent": first["id"], "text": "The API, I think."}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{reply}");
        (
            first["id"].as_str().unwrap().into(),
            reply["id"].as_str().unwrap().into(),
        )
    }
}

async fn forum(name: &str) -> Forum {
    let api = Api::start(name).await;
    let domain = api.domain("Work").await;
    for (email, role) in [
        ("w@example.com", "read-write"),
        ("o@example.com", "read-write"),
        ("r@example.com", "read"),
        ("a@example.com", "admin"),
    ] {
        api.grant(&domain, email, role).await;
    }
    let writer = api.realm.user("writer", "w@example.com");
    let (status, created) = api
        .post(
            &format!("/domains/{domain}/forums"),
            &writer,
            json!({"path": "talk/chat.forum", "title": "Chat", "tags": ["team"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["type"], "forum");
    assert_eq!(created["body"], "");
    Forum {
        id: created["id"].as_str().unwrap().into(),
        other: api.realm.user("other", "o@example.com"),
        reader: api.realm.user("reader", "r@example.com"),
        admin: api.realm.user("admin", "a@example.com"),
        writer,
        domain,
        api,
    }
}

#[tokio::test]
async fn people_start_threads_and_reply_to_one_message() {
    let f = forum("forum-posts").await;
    let (first, reply) = f.thread().await;

    let all = f.messages(&f.reader, "").await;
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], first);
    assert_eq!(items[0]["seq"], 1);
    assert_eq!(items[0]["topic"], "Release plan");
    assert_eq!(items[0]["parent"], Value::Null);
    assert_eq!(items[0]["author"], "user:writer");
    assert_eq!(items[1]["parent"], first);
    assert_eq!(items[1]["topic"], Value::Null);
    assert_eq!(items[1]["author"], "user:other");
    assert_eq!(items[1]["id"], reply);
    assert_eq!(items[1]["deleted"], false);

    // A reply to a reply is allowed; the parent is the one message it names.
    let (status, nested) = f
        .post(&f.writer, json!({"parent": reply, "text": "Agreed."}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{nested}");
    assert_eq!(nested["parent"], reply);

    // Paged, oldest first, by line number.
    let page = f.messages(&f.reader, "?limit=2").await;
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["next"], "2");
    let rest = f.messages(&f.reader, "?after=2&limit=2").await;
    assert_eq!(rest["items"][0]["seq"], 3);
    assert!(rest["next"].is_null());
    let (status, _) = f.api.get(&f.url("/messages?limit=0"), &f.reader).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = f.api.get(&f.url("/messages?after=x"), &f.reader).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn what_may_be_posted_and_by_whom() {
    let f = forum("forum-rules").await;
    let (first, _) = f.thread().await;

    let (status, _) = f
        .post(
            &f.reader,
            json!({"topic": "Hi", "text": "A reader cannot post"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for bad in [
        json!({"text": "no topic"}),
        json!({"topic": "  ", "text": "blank topic"}),
        json!({"topic": "t", "text": ""}),
        json!({"topic": "t", "text": "x".repeat(4001)}),
        json!({"topic": "t", "parent": first, "text": "a reply has no topic"}),
        json!({"parent": "019f0000-0000-7000-8000-000000000000", "text": "no such parent"}),
        json!({"parent": "not-an-id", "text": "no such parent"}),
        json!({"topic": "t", "text": "x", "extra": 1}),
    ] {
        let (status, body) = f.post(&f.writer, bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad} {body}");
    }

    // The secret warning applies, and can be confirmed.
    let secret = json!({"topic": "Keys", "text": "password = hunter2hunter2"});
    let (status, body) = f.post(&f.writer, secret.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["title"], "Secret Warning");
    let (status, _, _) = f
        .api
        .request(
            Method::POST,
            &f.url("/messages"),
            &f.writer,
            &[("X-Confirm-Secrets", "true")],
            Some(secret),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    // The generic routes will not make or rewrite a forum.
    let base = format!("/domains/{}", f.domain);
    let (status, _) = f
        .api
        .post(
            &format!("{base}/documents"),
            &f.writer,
            json!({"path": "x.forum", "title": "x", "body": "{}"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = f
        .api
        .raw(
            Method::POST,
            &format!("{base}/files?path=y.forum"),
            &f.writer,
            &[],
            Some(b"{}".to_vec()),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = f
        .api
        .post(
            &format!("{base}/forums"),
            &f.writer,
            json!({"path": "talk/notes.md", "title": "x"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = f
        .api
        .post(
            &format!("{base}/forums"),
            &f.writer,
            json!({"path": "talk/chat.forum", "title": "again"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = f
        .api
        .post(
            &format!("{base}/forums"),
            &f.reader,
            json!({"path": "talk/two.forum", "title": "two"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Messages go to a forum, not to a page.
    let (status, page) = f
        .api
        .post(
            &format!("{base}/documents"),
            &f.writer,
            json!({"path": "page.md", "title": "page"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = f
        .api
        .post(
            &format!("{base}/documents/{}/messages", page["id"].as_str().unwrap()),
            &f.writer,
            json!({"topic": "t", "text": "x"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Edits by the generic routes are refused for the file itself.
    let (status, doc) = f.api.get(&f.url(""), &f.writer).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(doc["body"], "");
    let tag = doc["version"].as_str().unwrap().to_string();
    let (status, _, _) = f
        .api
        .request(
            Method::PUT,
            &f.url(""),
            &f.writer,
            &[("If-Match", &tag)],
            Some(json!({"body": "{}"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for method in [Method::GET, Method::PUT] {
        let (status, _, _) = f
            .api
            .raw(
                method,
                &format!("{}/content", f.url("")),
                &f.writer,
                &[("If-Match", &tag)],
                Some(b"{}".to_vec()),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn two_posts_at_once_both_land() {
    let f = forum("forum-concurrent").await;
    let posts = (0..8).map(|n| {
        let token = if n % 2 == 0 { &f.writer } else { &f.other };
        f.post(
            token,
            json!({"topic": format!("Topic {n}"), "text": format!("Message {n}")}),
        )
    });
    for (status, body) in futures_util::future::join_all(posts).await {
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let all = f.messages(&f.reader, "").await;
    assert_eq!(all["items"].as_array().unwrap().len(), 8);
}

#[tokio::test]
async fn only_an_author_or_an_admin_deletes_and_only_the_flag_is_set() {
    let f = forum("forum-delete").await;
    let (first, reply) = f.thread().await;
    let message = |id: &str| f.url(&format!("/messages/{id}"));

    // A reader, and someone else's message, are both "no such message".
    let (status, _) = f.api.delete(&message(&reply), &f.reader).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = f.api.delete(&message(&reply), &f.writer).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = f
        .api
        .delete(&message("019f0000-0000-7000-8000-000000000000"), &f.writer)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = f.api.delete(&message(&reply), &f.other).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Again: the same answer as for a message that was never there.
    let (status, _) = f.api.delete(&message(&reply), &f.other).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = f.api.delete(&message(&reply), &f.admin).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A domain admin deletes anyone's.
    let (status, _) = f.api.delete(&message(&first), &f.admin).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Nothing was removed from the file: the lines are all still there.
    let (realm, dir) = f.api.stop();
    let repo = dir
        .join("domains")
        .join(&f.domain)
        .join("repo/talk/chat.forum");
    let text = std::fs::read_to_string(repo).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains("What ships first?") && text.contains("The API, I think."));
    assert_eq!(text.matches("\"deleted\"").count(), 2);
    drop(realm);
}

#[tokio::test]
async fn a_deleted_message_is_only_deleted_to_everyone_but_an_admin_in_the_web_app() {
    let f = forum("forum-hidden").await;
    let (first, reply) = f.thread().await;
    let (status, _) = f
        .api
        .delete(&f.url(&format!("/messages/{first}")), &f.writer)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // An agent and an app acting for the admin, which is never admin there.
    f.api.register_agent("bot").await;
    f.api.grant_agent(&f.domain, "bot", "read-write").await;
    let agent = f.api.realm.agent("bot");
    let app = f.api.realm.app("bot", "admin", "a@example.com");

    let secret = ["What ships first?", "Release plan", "user:writer"];
    for (who, token) in [
        ("reader", &f.reader),
        ("writer", &f.writer),
        ("other", &f.other),
        ("agent", &agent),
        ("app for an admin", &app),
        ("admin, not asking", &f.admin),
    ] {
        for query in ["", "?include_deleted=true", "?include_deleted=false"] {
            // Only the admin in the web app may ask; everyone else's ask is
            // quietly ignored.
            if who == "admin, not asking" && query == "?include_deleted=true" {
                continue;
            }
            let (status, body) = f.api.get(&f.url(&format!("/messages{query}")), token).await;
            assert_eq!(status, StatusCode::OK, "{who}");
            let text = body.to_string();
            for word in secret {
                assert!(!text.contains(word), "{who} {query}: {text}");
            }
            let first = &body["items"][0];
            assert_eq!(first["deleted"], true, "{who}");
            assert_eq!(first["text"], "<deleted>");
            assert_eq!(first["topic"], "<deleted>");
            assert_eq!(first["author"], Value::Null);
            // The reply, which was not deleted, keeps its place.
            assert_eq!(body["items"][1]["parent"], first["id"]);
            assert_eq!(body["items"][1]["text"], "The API, I think.");
        }
    }

    // The admin in the web app sees all of it.
    let seen = f.messages(&f.admin, "?include_deleted=true").await;
    let first_seen = &seen["items"][0];
    assert_eq!(first_seen["deleted"], true);
    assert_eq!(first_seen["text"], "What ships first?");
    assert_eq!(first_seen["topic"], "Release plan");
    assert_eq!(first_seen["author"], "user:writer");
    assert_eq!(first_seen["deleted_by"], "user:writer");
    assert_eq!(seen["items"][1]["deleted"], false);

    // It cannot be replied to, and nothing of it leaks anywhere else.
    let (status, _) = f
        .post(&f.other, json!({"parent": first, "text": "too late"}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let base = format!("/domains/{}", f.domain);
    for query in ["What ships first", "Release", "API"] {
        let (_, found) = f
            .api
            .get(
                &format!("{base}/search?q={}", query.replace(' ', "+")),
                &f.admin,
            )
            .await;
        let hit = found["items"].as_array().unwrap().len();
        let wanted = usize::from(query == "API");
        assert_eq!(hit, wanted, "{query}: {found}");
    }
    let (_, doc) = f.api.get(&f.url(""), &f.admin).await;
    assert_eq!(doc["body"], "");
    let (_, updates) = f
        .api
        .get(&format!("{base}/updates?since=2000-01-01"), &f.reader)
        .await;
    // The change log says who posted and when, never which message or what.
    for word in ["What ships first?", "Release plan", "The API"] {
        assert!(!updates.to_string().contains(word), "{updates}");
    }
    assert!(updates.to_string().contains("unpost"));
    let _ = reply;

    // No history screen, and no way to bring an old version back.
    let (status, _) = f.api.get(&f.url("/revisions"), &f.admin).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, doc) = f.api.get(&f.url(""), &f.admin).await;
    let (status, _) = f
        .api
        .post(
            &f.url("/restore"),
            &f.admin,
            json!({"version": doc["version"]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn search_move_and_a_rebuilt_index_keep_a_forums_words() {
    let f = forum("forum-search").await;
    let (_, reply) = f.thread().await;
    let base = format!("/domains/{}", f.domain);
    let found = |q: &'static str| {
        let (api, token, base) = (&f.api, &f.reader, &base);
        async move {
            let (_, found) = api.get(&format!("{base}/search?q={q}"), token).await;
            found["items"].as_array().unwrap().len()
        }
    };
    assert_eq!(found("pelican").await, 0);
    let (status, _) = f
        .post(
            &f.writer,
            json!({"topic": "Birds", "text": "A pelican flew by"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(found("pelican").await, 1);

    // Moving keeps it findable, and a forum stays a forum.
    let (_, doc) = f.api.get(&f.url(""), &f.writer).await;
    let tag = doc["version"].as_str().unwrap().to_string();
    let (status, _, moved) = f
        .api
        .request(
            Method::POST,
            &f.url("/move"),
            &f.writer,
            &[("If-Match", &tag)],
            Some(json!({"path": "elsewhere/talk.forum"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert_eq!(found("pelican").await, 1);
    let (_, doc) = f.api.get(&f.url(""), &f.writer).await;
    let tag = doc["version"].as_str().unwrap().to_string();
    let (status, _, _) = f
        .api
        .request(
            Method::POST,
            &f.url("/move"),
            &f.writer,
            &[("If-Match", &tag)],
            Some(json!({"path": "elsewhere/talk.md"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Tags change the companion alone and the words stay.
    let (status, _) = f
        .api
        .patch(&f.url("/tags"), &f.writer, json!({"add": ["birds"]}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(found("pelican").await, 1);

    // A deleted message drops out at once, and stays out after a rebuild.
    let (status, _) = f
        .api
        .delete(&f.url(&format!("/messages/{reply}")), &f.other)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(found("API").await, 0);
    let (realm, dir) = f.api.stop();
    std::fs::remove_file(dir.join("domains").join(&f.domain).join("index.db")).unwrap();
    let api = Api::start_in(realm, dir).await;
    let reader = api.realm.user("reader", "r@example.com");
    let (_, after) = api.get(&format!("{base}/search?q=pelican"), &reader).await;
    assert_eq!(after["items"].as_array().unwrap().len(), 1);
    assert_eq!(after["items"][0]["type"], "forum");
    let (_, gone) = api.get(&format!("{base}/search?q=API"), &reader).await;
    assert_eq!(gone["items"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_forum_goes_to_the_trash_and_comes_back_with_its_messages() {
    let f = forum("forum-trash").await;
    f.thread().await;
    let (_, doc) = f.api.get(&f.url(""), &f.writer).await;
    let tag = doc["version"].as_str().unwrap().to_string();
    let (status, _, _) = f
        .api
        .request(
            Method::DELETE,
            &f.url(""),
            &f.writer,
            &[("If-Match", &tag)],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = f.api.get(&f.url("/messages"), &f.writer).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, restored) = f.api.post(&f.url("/restore"), &f.writer, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{restored}");
    assert_eq!(restored["body"], "");
    assert_eq!(
        f.messages(&f.reader, "").await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (_, found) = f
        .api
        .get(&format!("/domains/{}/search?q=ships", f.domain), &f.reader)
        .await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_domain_admin_can_remove_a_forum_for_good_and_its_messages_go_with_it() {
    let f = forum("forum-removal").await;
    f.thread().await;
    let (_, doc) = f.api.get(&f.url(""), &f.writer).await;
    let tag = doc["version"].as_str().unwrap().to_string();
    let (status, _, _) = f
        .api
        .request(
            Method::DELETE,
            &f.url(""),
            &f.writer,
            &[("If-Match", &tag)],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _) = f.api.delete(&f.url("/permanent"), &f.writer).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = f.api.delete(&f.url("/permanent"), &f.admin).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Nothing of it is left in the repository's files.
    let (_realm, dir) = f.api.stop();
    let repo = dir.join("domains").join(&f.domain).join("repo");
    assert!(!repo.join("talk/chat.forum").exists());
    let git = std::process::Command::new("git")
        .args(["log", "--all", "-p"])
        .current_dir(&repo)
        .output();
    if let Ok(out) = git {
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(!log.contains("What ships first?"), "{log}");
    }
}

#[tokio::test]
async fn a_search_hit_in_a_forum_names_the_message_that_matched() {
    let f = forum("forum-hit").await;
    let (first, _) = f.thread().await;
    let (_, birds) = f
        .post(
            &f.writer,
            json!({"topic": "Birds", "text": "A pelican flew by"}),
        )
        .await;
    let (_, heron) = f
        .post(
            &f.other,
            json!({"parent": birds["id"], "text": "Then a heron, no pelican"}),
        )
        .await;
    let base = format!("/domains/{}", f.domain);
    let search = |q: &'static str| {
        let (api, token, base) = (&f.api, &f.reader, &base);
        async move {
            let (_, found) = api.get(&format!("{base}/search?q={q}"), token).await;
            found["items"][0].clone()
        }
    };
    let hit = search("heron").await;
    assert_eq!(hit["type"], "forum");
    assert_eq!(hit["message"], heron["id"]);
    assert_eq!(hit["snippet"], "Then a heron, no pelican");
    assert_eq!(search("ships").await["message"], first);

    // Once deleted it cannot be found, nor named.
    let (status, _) = f
        .api
        .delete(
            &f.url(&format!("/messages/{}", heron["id"].as_str().unwrap())),
            &f.other,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(search("heron").await.is_null());
    // A search with no words names no message, and a page has none.
    let (_, listed) = f
        .api
        .get(&format!("{base}/search?type=forum"), &f.reader)
        .await;
    assert!(listed["items"][0].get("message").is_none());
}
