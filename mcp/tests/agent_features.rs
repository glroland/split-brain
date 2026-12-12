//! Following changes, files, repeated calls, secrets and outlines, through MCP.

mod common;

use common::Stack;
use rmcp::model::ContentBlock;
use serde_json::{Value, json};

const PNG: [u8; 12] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3];

fn b64(bytes: &[u8]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(bytes)
}

struct Setup {
    stack: Stack,
    work: String,
}

async fn setup() -> Setup {
    let stack = Stack::start().await;
    let work = stack.domain("Work").await;
    stack.grant_agent(&work, "writer", "read-write").await;
    stack.grant_agent(&work, "reader", "read").await;
    Setup { stack, work }
}

fn blocks(result: &rmcp::model::CallToolResult) -> Vec<Value> {
    result
        .content
        .iter()
        .map(|block| serde_json::to_value(block).unwrap())
        .collect()
}

#[tokio::test]
async fn an_agent_catches_up_with_what_changed_from_a_bookmark() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let reader = s.stack.client(&s.stack.realm.agent("reader")).await;

    // A first look needs a date; an empty one gives the bookmark to start from.
    let nothing = reader
        .ok(
            "get_changes",
            json!({ "domain": s.work, "since": "2999-01-01" }),
        )
        .await;
    assert!(nothing["items"].as_array().unwrap().is_empty());
    let start = nothing["bookmark"].as_i64().unwrap();
    reader
        .fails("get_changes", json!({ "domain": s.work }))
        .await;

    let a = writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "a.md", "body": "one", "reason": "First" }),
        )
        .await;
    let again = reader
        .ok(
            "get_changes",
            json!({ "domain": s.work, "after": start.to_string() }),
        )
        .await;
    assert_eq!(again["items"].as_array().unwrap().len(), 1);
    assert_eq!(again["items"][0]["kind"], "create");
    assert_eq!(again["items"][0]["actor"], "agent:writer");
    assert_eq!(again["items"][0]["reason"], "First");
    assert!(again["note"].as_str().unwrap().contains("data"));
    let bookmark = again["bookmark"].as_i64().unwrap();

    writer
        .ok(
            "trash_document",
            json!({ "domain": s.work, "id": a["id"], "version": a["version"] }),
        )
        .await;
    let later = reader
        .ok(
            "get_changes",
            json!({ "domain": s.work, "after": bookmark.to_string(), "document": a["id"] }),
        )
        .await;
    assert_eq!(later["items"][0]["kind"], "delete");
    assert_eq!(later["items"][0]["document"], a["id"]);
    reader
        .fails("get_document", json!({ "domain": s.work, "id": a["id"] }))
        .await;
}

#[tokio::test]
async fn markdown_documents_come_with_their_outline() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let made = writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "p.md", "body": "# Plan\n\n## Steps\n\nx\n\n## Steps\n\ny\n" }),
        )
        .await;
    let doc = writer
        .ok(
            "get_document",
            json!({ "domain": s.work, "id": made["id"] }),
        )
        .await;
    let paths: Vec<&str> = doc["outline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["Plan", "Plan/Steps", "Plan/Steps[2]"]);
    // The names given are the ones a section is read by.
    let section = writer
        .ok(
            "get_document",
            json!({ "domain": s.work, "id": made["id"], "section": paths[2] }),
        )
        .await;
    assert_eq!(section["content"], "## Steps\n\ny\n");
    // Not for other types.
    let data = writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "d.json", "body": "{}" }),
        )
        .await;
    let doc = writer
        .ok(
            "get_document",
            json!({ "domain": s.work, "id": data["id"] }),
        )
        .await;
    assert!(doc.get("outline").is_none());
}

#[tokio::test]
async fn files_go_in_and_out_as_images_and_blobs() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let reader = s.stack.client(&s.stack.realm.agent("reader")).await;

    let up = writer
        .ok(
            "upload_file",
            json!({
                "domain": s.work, "path": "photos/plan.png", "content_base64": b64(&PNG),
                "tags": ["house"], "reason": "Photo of the plan",
            }),
        )
        .await;
    assert_eq!(up["type"], "image");
    assert_eq!(up["title"], "plan");
    assert_eq!(up["file"]["size"], PNG.len());

    // The same upload again is the same document, not a duplicate or an error.
    let repeat = writer
        .ok(
            "upload_file",
            json!({ "domain": s.work, "path": "photos/plan.png", "content_base64": b64(&PNG) }),
        )
        .await;
    assert_eq!(repeat["already_existed"], true);
    assert_eq!(repeat["id"], up["id"]);
    // Different bytes at the same path are a real conflict.
    let told = writer
        .fails(
            "upload_file",
            json!({ "domain": s.work, "path": "photos/plan.png", "content_base64": b64(b"other") }),
        )
        .await;
    assert!(told.contains("Conflict"), "{told}");

    // Reading: details, then the image.
    let result = reader
        .raw(
            "get_file",
            json!({ "domain": s.work, "path": "photos/plan.png" }),
        )
        .await;
    assert_ne!(result.is_error, Some(true));
    let parts = blocks(&result);
    let details: Value = serde_json::from_str(parts[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(details["media_type"], "image/png");
    assert_eq!(details["id"], up["id"]);
    assert_eq!(parts[1]["type"], "image");
    assert_eq!(parts[1]["data"], b64(&PNG));
    assert_eq!(parts[1]["mimeType"], "image/png");

    // Replacing needs the version, and the reader cannot upload or replace.
    let told = reader
        .fails(
            "upload_file",
            json!({ "domain": s.work, "path": "x.png", "content_base64": b64(&PNG) }),
        )
        .await;
    assert!(told.contains("not allowed"), "{told}");
    reader
        .fails(
            "replace_file",
            json!({ "domain": s.work, "id": up["id"], "version": up["version"], "content_base64": b64(b"x") }),
        )
        .await;
    let replaced = writer
        .ok(
            "replace_file",
            json!({
                "domain": s.work, "id": up["id"], "version": up["version"],
                "content_base64": b64(&[PNG.as_slice(), &[9, 9]].concat()),
            }),
        )
        .await;
    assert_ne!(replaced["version"], up["version"]);
    writer
        .fails(
            "replace_file",
            json!({ "domain": s.work, "id": up["id"], "version": up["version"], "content_base64": b64(b"y") }),
        )
        .await;

    // A PDF comes as a binary resource, an SVG as text and never as an image.
    writer
        .ok(
            "upload_file",
            json!({ "domain": s.work, "path": "a.pdf", "content_base64": b64(b"%PDF-1.4 x") }),
        )
        .await;
    let parts = blocks(
        &reader
            .raw("get_file", json!({ "domain": s.work, "path": "a.pdf" }))
            .await,
    );
    assert_eq!(parts[1]["type"], "resource");
    assert_eq!(parts[1]["resource"]["mimeType"], "application/pdf");
    assert_eq!(parts[1]["resource"]["blob"], b64(b"%PDF-1.4 x"));
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>x</script></svg>";
    writer
        .ok(
            "upload_file",
            json!({ "domain": s.work, "path": "d.svg", "content_base64": b64(svg.as_bytes()) }),
        )
        .await;
    let parts = blocks(
        &reader
            .raw("get_file", json!({ "domain": s.work, "path": "d.svg" }))
            .await,
    );
    assert_eq!(parts[1]["type"], "text");
    assert_eq!(parts[1]["text"], svg);

    // Text documents are for get_document; file documents have no text.
    let text = writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "t.txt", "body": "hi" }),
        )
        .await;
    let told = reader
        .fails("get_file", json!({ "domain": s.work, "id": text["id"] }))
        .await;
    assert!(told.contains("get_document"), "{told}");
    let doc = reader
        .ok("get_document", json!({ "domain": s.work, "id": up["id"] }))
        .await;
    assert!(doc["body"].is_null() && doc["content"].as_str().unwrap().contains("get_file"));

    // Bad bytes are explained, and nothing in the path can escape.
    let told = writer
        .fails(
            "upload_file",
            json!({ "domain": s.work, "path": "b.png", "content_base64": "!!!" }),
        )
        .await;
    assert!(told.contains("base64"), "{told}");
    let big = b64(&vec![0u8; 10 * 1024 * 1024 + 1]);
    let told = writer
        .fails(
            "upload_file",
            json!({ "domain": s.work, "path": "big.bin", "content_base64": big }),
        )
        .await;
    assert!(told.contains("more than"), "{told}");
    writer
        .fails(
            "upload_file",
            json!({ "domain": s.work, "path": "../x.png", "content_base64": b64(&PNG) }),
        )
        .await;
    let _ = ContentBlock::text("");
}

#[tokio::test]
async fn a_repeated_create_returns_what_is_there_and_a_different_one_is_a_conflict() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let call = json!({
        "domain": s.work, "path": "n.md", "body": "hello", "tags": ["AI Agents"], "reason": "Note",
    });
    let first = writer.ok("create_document", call.clone()).await;
    assert!(first.get("already_existed").is_none());
    let second = writer.ok("create_document", call.clone()).await;
    assert_eq!(second["already_existed"], true);
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["version"], first["version"]);

    let (status, page) = s
        .stack
        .rest(
            reqwest::Method::GET,
            &format!("/domains/{}/documents", s.work),
            &s.stack.realm.agent("writer"),
            None,
        )
        .await;
    assert!(status.is_success());
    assert_eq!(page["items"].as_array().unwrap().len(), 1, "no duplicate");

    let mut other = call.clone();
    other["body"] = "different".into();
    let told = writer.fails("create_document", other).await;
    assert!(told.contains("Conflict"), "{told}");
}

#[tokio::test]
async fn text_that_looks_like_a_secret_is_warned_about_and_confirmed_on_purpose() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let note = "Server notes\npassword = hunter2hunter2\n";

    let told = writer
        .fails(
            "create_document",
            json!({ "domain": s.work, "path": "ops.md", "body": note }),
        )
        .await;
    assert!(
        told.contains("password or key (line 2)") && told.contains("confirm_secrets"),
        "{told}"
    );
    assert!(
        !told.contains("hunter2"),
        "the warning must not repeat the secret: {told}"
    );
    let none = writer.ok("browse", json!({ "domain": s.work })).await;
    assert!(
        none["documents"].as_array().unwrap().is_empty(),
        "nothing was saved"
    );

    let made = writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "ops.md", "body": note, "confirm_secrets": true }),
        )
        .await;

    // Editing around a secret already there is fine; a new one is warned about.
    let edited = writer
        .ok(
            "update_document",
            json!({ "domain": s.work, "id": made["id"], "version": made["version"], "body": format!("{note}more\n") }),
        )
        .await;
    let told = writer
        .fails(
            "update_document",
            json!({
                "domain": s.work, "id": made["id"], "version": edited["version"],
                "body": format!("{note}more\napi_key = abcdefgh12345678\n"),
            }),
        )
        .await;
    assert!(told.contains("confirm_secrets"), "{told}");
    writer
        .ok(
            "update_document",
            json!({
                "domain": s.work, "id": made["id"], "version": edited["version"],
                "body": format!("{note}more\napi_key = abcdefgh12345678\n"), "confirm_secrets": true,
            }),
        )
        .await;
}
