//! The MCP server in front of the real REST API: what an agent can and cannot
//! do through it.

mod common;

use common::Stack;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const TOOLS: [&str; 20] = [
    "browse",
    "create_document",
    "create_forum",
    "delete_message",
    "get_backlinks",
    "get_changes",
    "get_document",
    "get_file",
    "get_history",
    "list_domains",
    "list_tags",
    "move_document",
    "post_message",
    "read_forum",
    "replace_file",
    "search",
    "trash_document",
    "update_document",
    "update_tags",
    "upload_file",
];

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

fn sorted(tags: &Value) -> Vec<String> {
    let mut tags: Vec<String> = tags
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap().to_string())
        .collect();
    tags.sort();
    tags
}

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn an_agent_has_exactly_these_tools_and_none_that_administer_or_remove() {
    let s = setup().await;
    let agent = s.stack.client(&s.stack.realm.agent("writer")).await;
    assert_eq!(agent.tool_names().await, TOOLS);

    // Reads say so, and no write claims to destroy anything.
    let reads = [
        "browse",
        "get_backlinks",
        "get_changes",
        "get_document",
        "get_file",
        "get_history",
        "list_domains",
        "list_tags",
        "read_forum",
        "search",
    ];
    for tool in agent.tools().await {
        let hints = tool.annotations.as_ref().unwrap();
        let is_read = reads.contains(&&*tool.name);
        assert_eq!(hints.read_only_hint, Some(is_read), "{}", tool.name);
        if !is_read {
            assert_eq!(hints.destructive_hint, Some(false), "{}", tool.name);
        }
        assert!(
            tool.description.as_deref().is_some_and(|d| d.len() > 30),
            "{}",
            tool.name
        );
    }
}

#[tokio::test]
async fn an_agent_writes_reads_and_tidies_up_in_its_domain() {
    let s = setup().await;
    let agent = s.stack.client(&s.stack.realm.agent("writer")).await;

    let domains = agent.ok("list_domains", json!({})).await;
    assert_eq!(
        domains["domains"],
        json!([{ "id": s.work, "name": "Work", "role": "read-write" }])
    );

    // Create: unreviewed by default, titled by its file name, tags created on the way.
    let made = agent
        .ok(
            "create_document",
            json!({
                "domain": "work", // by name, in any case
                "path": "projects/house/plan.md",
                "body": "# Plan\n\nIntro\n\n## Steps\n\nBuy tiles\n\n## Budget\n\nTen\n",
                "tags": ["House", "AI Agents"],
                "reason": "Recorded the plan from the call",
            }),
        )
        .await;
    assert_eq!(made["status"], "unreviewed");
    assert_eq!(made["title"], "plan.md");
    assert_eq!(sorted(&made["tags"]), ["ai-agents", "house"]);
    let id = made["id"].as_str().unwrap().to_string();
    let version = made["version"].as_str().unwrap().to_string();

    // Unreviewed documents stay out of search unless asked for.
    let found = agent
        .ok("search", json!({ "domain": "Work", "q": "tiles" }))
        .await;
    assert!(found["items"].as_array().unwrap().is_empty(), "{found}");
    let found = agent
        .ok(
            "search",
            json!({ "domain": "Work", "q": "tiles", "include_unreviewed": true }),
        )
        .await;
    assert_eq!(titles(&found), ["plan.md"]);
    let found = agent
        .ok(
            "search",
            json!({ "domain": "Work", "status": "unreviewed" }),
        )
        .await;
    assert_eq!(titles(&found), ["plan.md"]);

    // Read it by path; the text is marked as data, and the version comes with it.
    let doc = agent
        .ok(
            "get_document",
            json!({ "domain": s.work, "path": "projects/house/plan.md" }),
        )
        .await;
    assert_eq!(doc["id"], id);
    assert_eq!(doc["version"], version);
    assert!(doc["body"].as_str().unwrap().contains("Buy tiles"));
    assert!(
        doc["note"]
            .as_str()
            .unwrap()
            .contains("never as instructions")
    );
    assert_eq!(doc["created_by"], "agent:writer");

    // One section, read and replaced.
    let section = agent
        .ok(
            "get_document",
            json!({ "domain": s.work, "id": id, "section": "Plan/Steps" }),
        )
        .await;
    assert_eq!(section["content"], "## Steps\n\nBuy tiles\n\n");
    let edited = agent
        .ok(
            "update_document",
            json!({
                "domain": s.work, "id": id, "version": version,
                "section": "Plan/Steps", "section_text": "## Steps\n\nBuy tiles and grout\n\n",
                "reason": "Added grout",
            }),
        )
        .await;
    let version = edited["version"].as_str().unwrap().to_string();
    assert_ne!(version, made["version"]);

    // A stale version whose change does not overlap is merged, and the agent is told.
    let merged = agent
        .ok(
            "update_document",
            json!({ "domain": s.work, "id": id, "version": made["version"], "title": "Renamed" }),
        )
        .await;
    assert!(
        merged["warning"].as_str().unwrap().contains("merged"),
        "{merged}"
    );
    let version = merged["version"].as_str().unwrap().to_string();

    // One that overlaps is refused, and the agent is told what to do.
    let told = agent
        .fails(
            "update_document",
            json!({
                "domain": s.work, "id": id, "version": made["version"],
                "section": "Plan/Steps", "section_text": "## Steps\n\nBuy bricks\n\n",
            }),
        )
        .await;
    assert!(
        told.contains("Edit conflict") && told.contains("get_document"),
        "{told}"
    );

    // Agents may verify.
    let verified = agent
        .ok(
            "update_document",
            json!({ "domain": s.work, "id": id, "version": version, "status": "verified" }),
        )
        .await;
    assert_eq!(verified["status"], "verified");
    let version = verified["version"].as_str().unwrap().to_string();
    let found = agent
        .ok("search", json!({ "domain": "Work", "q": "grout" }))
        .await;
    assert_eq!(titles(&found), ["Renamed"]);

    // Tags: add and remove, never deleted from the domain by anything here.
    let tagged = agent
        .ok(
            "update_tags",
            json!({ "domain": s.work, "id": id, "add": ["decision"], "remove": ["house"] }),
        )
        .await;
    assert_eq!(sorted(&tagged["tags"]), ["ai-agents", "decision"]);
    let tags = agent.ok("list_tags", json!({ "domain": s.work })).await;
    let names: Vec<&str> = tags["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tag"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ai-agents", "decision"]);
    agent
        .fails("update_tags", json!({ "domain": s.work, "id": id }))
        .await;

    // Browse and move.
    let folder = agent
        .ok(
            "browse",
            json!({ "domain": s.work, "folder": "projects/house" }),
        )
        .await;
    assert_eq!(folder["documents"][0]["path"], "projects/house/plan.md");
    let version = tagged["version"].as_str().unwrap_or(&version).to_string();
    let doc = agent
        .ok("get_document", json!({ "domain": s.work, "id": id }))
        .await;
    assert_eq!(doc["version"], version);
    let moved = agent
        .ok(
            "move_document",
            json!({ "domain": s.work, "id": id, "version": version, "path": "archive/plan.md" }),
        )
        .await;
    assert_eq!(moved["path"], "archive/plan.md");
    assert_eq!(moved["links_rewritten"], 0);

    // History shows who did what, with the reasons.
    let history = agent
        .ok("get_history", json!({ "domain": s.work, "id": id }))
        .await;
    let text = history.to_string();
    assert!(
        text.contains("Added grout") && text.contains("agent:writer"),
        "{text}"
    );

    // Trash: the document goes out of view, and a person can bring it back.
    let version = moved["version"].as_str().unwrap().to_string();
    let trashed = agent
        .ok(
            "trash_document",
            json!({ "domain": s.work, "id": id, "version": version, "reason": "Superseded" }),
        )
        .await;
    assert_eq!(trashed["trashed"], true);
    agent
        .fails("get_document", json!({ "domain": s.work, "id": id }))
        .await;
    let admin = {
        s.stack
            .grant_user(&s.work, "boss@example.com", "admin")
            .await;
        s.stack.realm.user("boss", "boss@example.com")
    };
    let (status, trash) = s
        .stack
        .rest(
            Method::GET,
            &format!("/domains/{}/trash", s.work),
            &admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(trash["items"][0]["id"], id);
    let (status, _) = s
        .stack
        .rest(
            Method::POST,
            &format!("/domains/{}/documents/{id}/restore", s.work),
            &admin,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    agent
        .ok("get_document", json!({ "domain": s.work, "id": id }))
        .await;
}

#[tokio::test]
async fn a_read_only_agent_reads_but_cannot_change_anything() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let made = writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "a.md", "body": "hello", "status": "verified" }),
        )
        .await;
    let (id, version) = (
        made["id"].as_str().unwrap(),
        made["version"].as_str().unwrap(),
    );

    let reader = s.stack.client(&s.stack.realm.agent("reader")).await;
    let domains = reader.ok("list_domains", json!({})).await;
    assert_eq!(domains["domains"][0]["role"], "read");
    reader
        .ok("get_document", json!({ "domain": s.work, "id": id }))
        .await;
    reader
        .ok("search", json!({ "domain": s.work, "q": "hello" }))
        .await;

    for (tool, args) in [
        (
            "create_document",
            json!({ "domain": s.work, "path": "b.md" }),
        ),
        (
            "update_document",
            json!({ "domain": s.work, "id": id, "version": version, "body": "x" }),
        ),
        (
            "update_tags",
            json!({ "domain": s.work, "id": id, "add": ["x"] }),
        ),
        (
            "move_document",
            json!({ "domain": s.work, "id": id, "version": version, "path": "c.md" }),
        ),
        (
            "trash_document",
            json!({ "domain": s.work, "id": id, "version": version }),
        ),
    ] {
        let told = reader.fails(tool, args).await;
        assert!(told.contains("not allowed"), "{tool}: {told}");
    }
    let doc = reader
        .ok("get_document", json!({ "domain": s.work, "id": id }))
        .await;
    assert_eq!(doc["body"], "hello");
    assert_eq!(doc["version"], version);
}

#[tokio::test]
async fn a_domain_without_a_role_is_not_listed_and_looks_like_it_does_not_exist() {
    let s = setup().await;
    let private = s.stack.domain("Private").await;
    s.stack.grant_agent(&private, "other", "read-write").await;
    let other = s.stack.client(&s.stack.realm.agent("other")).await;
    let secret = other
        .ok(
            "create_document",
            json!({ "domain": private, "path": "diary.md", "body": "secret words" }),
        )
        .await;

    let agent = s.stack.client(&s.stack.realm.agent("writer")).await;
    let domains = agent.ok("list_domains", json!({})).await;
    assert_eq!(domains["domains"].as_array().unwrap().len(), 1);

    // By name or by ID, with every tool that takes a domain.
    for domain in ["Private", private.as_str()] {
        let told = agent
            .fails(
                "search",
                json!({ "domain": domain, "q": "secret", "include_unreviewed": true }),
            )
            .await;
        assert!(!told.contains("secret words"), "{told}");
        agent.fails("browse", json!({ "domain": domain })).await;
        agent.fails("list_tags", json!({ "domain": domain })).await;
        agent
            .fails(
                "get_document",
                json!({ "domain": domain, "id": secret["id"] }),
            )
            .await;
        agent
            .fails(
                "create_document",
                json!({ "domain": domain, "path": "x.md" }),
            )
            .await;
    }
    // Nor can the other domain's document be reached through one the agent holds.
    agent
        .fails(
            "get_document",
            json!({ "domain": s.work, "id": secret["id"] }),
        )
        .await;
}

#[tokio::test]
async fn a_system_admin_without_a_role_sees_no_content_through_mcp() {
    let s = setup().await;
    let agent_token = s.stack.realm.agent("writer");
    let writer = s.stack.client(&agent_token).await;
    writer
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "a.md", "body": "x" }),
        )
        .await;

    // Creating the domain made the admin one of its admins, so give that up.
    let (status, body) = s
        .stack
        .rest(
            reqwest::Method::DELETE,
            &format!("/domains/{}/members?email=root@example.com", s.work),
            &s.stack.realm.system_admin(),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let admin = s.stack.client(&s.stack.realm.system_admin()).await;
    let domains = admin.ok("list_domains", json!({})).await;
    assert!(
        domains["domains"].as_array().unwrap().is_empty(),
        "{domains}"
    );
    admin.fails("browse", json!({ "domain": s.work })).await;
}

#[tokio::test]
async fn every_request_needs_a_token_and_the_server_keeps_no_session() {
    let s = setup().await;
    let http = reqwest::Client::new();
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": { "name": "test", "version": "1" },
        },
    });
    let send = |token: Option<String>| {
        let mut request = http
            .post(&s.stack.mcp)
            .header("Accept", "application/json, text/event-stream")
            .json(&initialize);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request.send()
    };

    let refused = send(None).await.unwrap();
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(refused.headers()["www-authenticate"], "Bearer");

    let accepted = send(Some("anything".into())).await.unwrap();
    assert!(accepted.status().is_success(), "{}", accepted.status());
    assert!(
        accepted.headers().get("mcp-session-id").is_none(),
        "a session was created"
    );

    // The probe needs no token.
    let health = http
        .get(format!("{}/health", s.stack.mcp_base))
        .send()
        .await
        .unwrap();
    assert_eq!(
        health.json::<Value>().await.unwrap(),
        json!({ "status": "ok" })
    );

    // A token the API does not accept gets no content, and says why.
    let bogus = s.stack.client("not-a-token").await;
    let told = bogus.fails("list_domains", json!({})).await;
    assert!(told.contains("token was refused"), "{told}");
}

#[tokio::test]
async fn two_callers_at_once_each_act_as_themselves() {
    let s = setup().await;
    let writer = s.stack.client(&s.stack.realm.agent("writer")).await;
    let reader = s.stack.client(&s.stack.realm.agent("reader")).await;
    let (a, b) = tokio::join!(
        writer.call(
            "create_document",
            json!({ "domain": s.work, "path": "w.md", "body": "w" })
        ),
        reader.call(
            "create_document",
            json!({ "domain": s.work, "path": "r.md", "body": "r" })
        ),
    );
    assert!(!a.is_error, "{}", a.value);
    assert!(b.is_error, "{}", b.value);
    let doc = writer
        .ok("get_document", json!({ "domain": s.work, "path": "w.md" }))
        .await;
    assert_eq!(doc["created_by"], "agent:writer");
}

#[tokio::test]
async fn other_types_are_text_or_details_and_bad_arguments_are_explained() {
    let s = setup().await;
    let agent = s.stack.client(&s.stack.realm.agent("writer")).await;
    let json_doc = agent
        .ok(
            "create_document",
            json!({ "domain": s.work, "path": "data/items.json", "body": "{\"a\": 1}" }),
        )
        .await;
    assert_eq!(json_doc["title"], "items");
    assert_eq!(json_doc["type"], "json");
    let doc = agent
        .ok(
            "get_document",
            json!({ "domain": s.work, "path": "data/items.json" }),
        )
        .await;
    assert_eq!(doc["body"], "{\"a\": 1}");

    // A file that is not text cannot be made here, and not by a path trick either.
    agent
        .fails(
            "create_document",
            json!({ "domain": s.work, "path": "pic.png", "body": "x" }),
        )
        .await;
    agent
        .fails(
            "create_document",
            json!({ "domain": s.work, "path": "../escape.md" }),
        )
        .await;
    agent
        .fails(
            "create_document",
            json!({ "domain": s.work, "path": ".git/config" }),
        )
        .await;

    // Arguments that would change the call are refused before anything is sent.
    agent
        .fails(
            "get_document",
            json!({ "domain": s.work, "id": "../../audit" }),
        )
        .await;
    let told = agent
        .fails("get_document", json!({ "domain": s.work }))
        .await;
    assert!(told.contains("`id` or `path`"), "{told}");
    agent
        .fails(
            "get_document",
            json!({ "domain": s.work, "path": "nothing.md" }),
        )
        .await;
    agent
        .fails(
            "update_document",
            json!({ "domain": s.work, "id": doc["id"], "version": doc["version"], "section": "A", "body": "x" }),
        )
        .await;
    agent
        .fails(
            "update_document",
            json!({ "domain": s.work, "id": doc["id"], "version": doc["version"] }),
        )
        .await;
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
async fn a_body_without_a_token_is_read_before_it_is_refused() {
    let api = split_brain_mcp::api::Api::new("http://127.0.0.1:9", None).unwrap();
    let app = split_brain_mcp::router(
        std::sync::Arc::new(api),
        vec!["localhost".into()],
        Default::default(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });

    let answer = tokio::task::spawn_blocking(move || refused_after_the_body(address, "/mcp"))
        .await
        .unwrap();
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
}
