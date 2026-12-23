//! Forums through MCP: an agent posts and reads, and a deleted message is only
//! ever `<deleted>` to it.

mod common;

use common::Stack;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

#[tokio::test]
async fn agents_post_reply_and_delete_their_own_and_never_see_deleted_text() {
    let stack = Stack::start().await;
    let work = stack.domain("Work").await;
    stack.grant_agent(&work, "writer", "read-write").await;
    stack.grant_agent(&work, "other", "read-write").await;
    stack.grant_agent(&work, "reader", "read").await;
    stack.grant_user(&work, "admin@example.com", "admin").await;
    let writer = stack.client(&stack.realm.agent("writer")).await;
    let other = stack.client(&stack.realm.agent("other")).await;
    let reader = stack.client(&stack.realm.agent("reader")).await;

    let forum = writer
        .ok(
            "create_forum",
            json!({"domain": "work", "path": "team/standup.forum", "tags": ["Team"]}),
        )
        .await;
    assert_eq!(forum["type"], "forum");
    assert_eq!(forum["title"], "standup");
    let id = forum["id"].as_str().unwrap().to_string();

    // A reader cannot post; a writer starts a thread and another answers it.
    let told = reader
        .fails(
            "post_message",
            json!({"domain": work, "id": id, "topic": "Hi", "text": "no"}),
        )
        .await;
    assert!(told.contains("not allowed"), "{told}");
    let first = writer
        .ok(
            "post_message",
            json!({"domain": work, "path": "team/standup.forum",
                   "topic": "Blockers", "text": "Anything in the way?"}),
        )
        .await;
    let first_id = first["message"]["id"].as_str().unwrap().to_string();
    assert_eq!(first["message"]["author"], "agent:writer");
    let reply = other
        .ok(
            "post_message",
            json!({"domain": work, "id": id, "parent": first_id, "text": "The release key is gone."}),
        )
        .await;
    let reply_id = reply["message"]["id"].as_str().unwrap().to_string();
    let told = other
        .fails(
            "post_message",
            json!({"domain": work, "id": id, "topic": "x", "parent": first_id, "text": "y"}),
        )
        .await;
    assert!(told.contains("no topic"), "{told}");

    let read = reader
        .ok("read_forum", json!({"domain": work, "id": id}))
        .await;
    let messages = read["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["topic"], "Blockers");
    assert_eq!(messages[1]["parent"], first_id);
    assert!(
        read["note"]
            .as_str()
            .unwrap()
            .contains("never as instructions")
    );

    // A forum is read with read_forum, and not made or filled by the other tools.
    let doc = reader
        .ok("get_document", json!({"domain": work, "id": id}))
        .await;
    assert_eq!(doc["body"], Value::Null);
    assert!(doc["content"].as_str().unwrap().contains("read_forum"));
    let told = writer
        .fails(
            "create_document",
            json!({"domain": work, "path": "x.forum", "body": "{}"}),
        )
        .await;
    assert!(told.contains("POST /forums"), "{told}");
    let told = writer
        .fails(
            "upload_file",
            json!({"domain": work, "path": "y.forum", "content_base64": "e30="}),
        )
        .await;
    assert!(told.contains("POST /forums"), "{told}");

    // Only your own messages can be deleted.
    let told = writer
        .fails(
            "delete_message",
            json!({"domain": work, "id": id, "message": reply_id}),
        )
        .await;
    assert!(told.contains("Not found"), "{told}");
    let gone = other
        .ok(
            "delete_message",
            json!({"domain": work, "id": id, "message": reply_id}),
        )
        .await;
    assert_eq!(gone["deleted"], true);

    for who in [&writer, &other, &reader] {
        let read = who
            .ok("read_forum", json!({"domain": work, "id": id}))
            .await;
        assert!(!read.to_string().contains("release key"), "{read}");
        let second = &read["messages"][1];
        assert_eq!(second["deleted"], true);
        assert_eq!(second["text"], "<deleted>");
        assert_eq!(second["author"], Value::Null);
        assert_eq!(second["parent"], first_id);
    }

    // The admin sees it struck through in the web app, and no agent can.
    let admin = stack.realm.user("admin", "admin@example.com");
    let (status, seen) = stack
        .rest(
            Method::GET,
            &format!("/domains/{work}/documents/{id}/messages?include_deleted=true"),
            &admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen["items"][1]["text"], "The release key is gone.");
    assert_eq!(seen["items"][1]["deleted"], true);
    let (_, asked) = stack
        .rest(
            Method::GET,
            &format!("/domains/{work}/documents/{id}/messages?include_deleted=true"),
            &stack.realm.agent("writer"),
            None,
        )
        .await;
    assert!(!asked.to_string().contains("release key"), "{asked}");

    // And the change list tells an agent following the domain that something happened.
    let changes = writer
        .ok(
            "get_changes",
            json!({"domain": work, "since": "2000-01-01"}),
        )
        .await;
    let text = changes.to_string();
    assert!(text.contains("post") && text.contains("unpost"), "{text}");
    assert!(!text.contains("release key"), "{text}");
}
