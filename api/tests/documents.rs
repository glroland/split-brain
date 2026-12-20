mod common;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const BAD_REQUEST: StatusCode = StatusCode::BAD_REQUEST;

/// A domain with a writer (`w`), a reader (`r`) and their tokens.
struct Setup {
    api: Api,
    domain: String,
    writer: String,
    reader: String,
}

async fn setup(name: &str) -> Setup {
    let api = Api::start(name).await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "w@example.com", "read-write").await;
    api.grant(&domain, "r@example.com", "read").await;
    let writer = api.realm.user("writer", "w@example.com");
    let reader = api.realm.user("reader", "r@example.com");
    Setup {
        api,
        domain,
        writer,
        reader,
    }
}

impl Setup {
    fn docs(&self) -> String {
        format!("/domains/{}/documents", self.domain)
    }

    async fn create(&self, path: &str, title: &str, body: &str) -> Value {
        let (status, doc) = self
            .api
            .post(
                &self.docs(),
                &self.writer,
                json!({ "path": path, "title": title, "body": body }),
            )
            .await;
        assert_eq!(status, CREATED, "{doc}");
        doc
    }

    async fn replace(&self, doc: &Value, tag: &str, change: Value) -> (StatusCode, Value) {
        let path = format!("{}/{}", self.docs(), doc["id"].as_str().unwrap());
        let tag = format!("\"{tag}\"");
        let (status, _, body) = self
            .api
            .request(
                Method::PUT,
                &path,
                &self.writer,
                &[("If-Match", &tag)],
                Some(change),
            )
            .await;
        (status, body)
    }

    fn repo(&self) -> git2::Repository {
        git2::Repository::open(self.api.dir.join("domains").join(&self.domain).join("repo"))
            .unwrap()
    }

    fn commits(&self) -> Vec<git2::Oid> {
        let repo = self.repo();
        let mut walk = repo.revwalk().unwrap();
        walk.push_head().unwrap();
        walk.map(Result::unwrap).collect()
    }
}

fn body_lines(lines: &[&str]) -> String {
    lines.join("\n") + "\n"
}

#[tokio::test]
async fn a_new_domain_gets_a_git_repository_and_a_document_becomes_a_commit() {
    let s = setup("doc-create").await;
    let repo_dir = s.api.dir.join("domains").join(&s.domain).join("repo");
    assert!(repo_dir.join(".git").is_dir());

    let (status, headers, doc) = s
        .api
        .request(
            Method::POST,
            &s.docs(),
            &s.writer,
            &[],
            Some(json!({
                "path": "projects/house/plan.md",
                "title": "Plan",
                "body": "# Plan\n",
                "tags": ["AI Agents", "ai-agents", "House"],
                "status": "unreviewed",
                "source": "onenote",
                "fields": { "owner": "lee", "priority": 2 },
                "reason": "first draft",
            })),
        )
        .await;
    assert_eq!(status, CREATED, "{doc}");
    let id = doc["id"].as_str().unwrap();
    assert_eq!(doc["type"], "markdown");
    assert_eq!(doc["tags"], json!(["ai-agents", "house"]));
    assert_eq!(doc["created_by"], "user:writer");
    assert_eq!(doc["updated_by"], "user:writer");
    assert_eq!(doc["created_via"], Value::Null);
    assert_eq!(doc["fields"], json!({ "owner": "lee", "priority": 2 }));
    assert_eq!(
        headers["etag"],
        format!("\"{}\"", doc["version"].as_str().unwrap())
    );
    assert_eq!(
        headers["location"],
        format!("/api/v1{}/{id}", s.docs()).as_str()
    );

    // The file is plain markdown with its header, in the folder chosen.
    let on_disk = std::fs::read_to_string(repo_dir.join("projects/house/plan.md")).unwrap();
    assert!(on_disk.starts_with(&format!("---\nid: {id}\ntype: markdown\ntitle: Plan\n")));
    assert!(on_disk.ends_with("---\n# Plan\n"));
    assert!(on_disk.contains("owner: lee"));

    // One commit, authored by the actor, readable with plain git.
    let repo = s.repo();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.author().name().unwrap(), "user:writer");
    let message = head.message().unwrap();
    assert!(message.starts_with("create: Plan\n"), "{message}");
    assert!(message.contains(&format!("Document: {id}")));
    assert!(message.contains("Reason: first draft"));
    assert_eq!(s.commits().len(), 2);

    // The same document, read back.
    let (status, headers, read) = s
        .api
        .request(
            Method::GET,
            &format!("{}/{id}", s.docs()),
            &s.reader,
            &[],
            None,
        )
        .await;
    assert_eq!(status, OK);
    let mut created = doc.clone();
    created.as_object_mut().unwrap().remove("merged");
    assert_eq!(read, created);
    assert_eq!(
        headers["etag"],
        format!("\"{}\"", doc["version"].as_str().unwrap())
    );
}

#[tokio::test]
async fn roles_decide_who_reads_and_writes_documents() {
    let s = setup("doc-roles").await;
    let doc = s.create("a.md", "A", "text\n").await;
    let one = format!("{}/{}", s.docs(), doc["id"].as_str().unwrap());
    let new = json!({ "path": "b.md", "title": "B" });

    assert_eq!(s.api.get(&one, &s.reader).await.0, OK);
    assert_eq!(s.api.get(&s.docs(), &s.reader).await.0, OK);
    assert_eq!(
        s.api.post(&s.docs(), &s.reader, new.clone()).await.0,
        FORBIDDEN
    );
    let tag = format!("\"{}\"", doc["version"].as_str().unwrap());
    for method in [Method::PUT, Method::DELETE] {
        let (status, _, _) = s
            .api
            .request(
                method,
                &one,
                &s.reader,
                &[("If-Match", &tag)],
                Some(json!({ "title": "x" })),
            )
            .await;
        assert_eq!(status, FORBIDDEN);
    }
    let (status, _, _) = s
        .api
        .request(
            Method::POST,
            &format!("{one}/move"),
            &s.reader,
            &[("If-Match", &tag)],
            Some(json!({ "path": "c.md" })),
        )
        .await;
    assert_eq!(status, FORBIDDEN);

    // No role looks like no domain; a system admin without a role gets no content.
    let stranger = s.api.realm.user("stranger", "s@example.com");
    assert_eq!(s.api.get(&one, &stranger).await.0, NOT_FOUND);
    assert_eq!(
        s.api.post(&s.docs(), &stranger, new.clone()).await.0,
        NOT_FOUND
    );
    s.api.drop_creator_role(&s.domain).await;
    let admin = s.api.realm.system_admin();
    assert_eq!(s.api.get(&one, &admin).await.0, FORBIDDEN);
    assert_eq!(s.api.get(&s.docs(), &admin).await.0, FORBIDDEN);
    assert_eq!(
        s.api
            .get(&format!("/domains/{}/folders", s.domain), &admin)
            .await
            .0,
        FORBIDDEN
    );

    // An agent with read access can read and not write.
    s.api.register_agent("bot").await;
    s.api.grant_agent(&s.domain, "bot", "read").await;
    let bot = s.api.realm.agent("bot");
    assert_eq!(s.api.get(&one, &bot).await.0, OK);
    assert_eq!(s.api.post(&s.docs(), &bot, new).await.0, FORBIDDEN);
}

#[tokio::test]
async fn a_document_cannot_be_reached_through_another_domain() {
    let s = setup("doc-isolation").await;
    let doc = s.create("a.md", "A", "secret\n").await;
    let other = s.api.domain("Personal").await;
    s.api.grant(&other, "w@example.com", "admin").await;
    let id = doc["id"].as_str().unwrap();

    assert_eq!(
        s.api
            .get(&format!("/domains/{other}/documents/{id}"), &s.writer)
            .await
            .0,
        NOT_FOUND
    );
    // The same path in two domains is two documents.
    let (status, twin) = s
        .api
        .post(
            &format!("/domains/{other}/documents"),
            &s.writer,
            json!({ "path": "a.md", "title": "Other A" }),
        )
        .await;
    assert_eq!(status, CREATED);
    assert_ne!(twin["id"], doc["id"]);
    let (_, list) = s
        .api
        .get(&format!("/domains/{other}/documents"), &s.writer)
        .await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    // A caller from one domain sees nothing of another's repository.
    assert_ne!(
        s.api.dir.join("domains").join(&other).join("repo"),
        s.api.dir.join("domains").join(&s.domain).join("repo")
    );
}

#[tokio::test]
async fn an_archived_domain_refuses_writes_and_still_reads() {
    let s = setup("doc-archived").await;
    let doc = s.create("a.md", "A", "").await;
    let (status, _) = s
        .api
        .patch(
            &format!("/domains/{}", s.domain),
            &s.api.realm.system_admin(),
            json!({ "archived": true }),
        )
        .await;
    assert_eq!(status, OK);
    let (status, _) = s
        .api
        .post(
            &s.docs(),
            &s.writer,
            json!({ "path": "b.md", "title": "B" }),
        )
        .await;
    assert_eq!(status, CONFLICT);
    let one = format!("{}/{}", s.docs(), doc["id"].as_str().unwrap());
    assert_eq!(s.api.get(&one, &s.reader).await.0, OK);
}

#[tokio::test]
async fn paths_that_could_escape_or_clash_are_refused() {
    let s = setup("doc-paths").await;
    for path in [
        "../escape.md",
        "a/../../escape.md",
        "/abs.md",
        ".git/config.md",
        "notes/.git/x.md",
        ".gitattributes",
        "a.meta.yaml",
        "a.md.meta.yaml",
        "a//b.md",
        "a\\b.md",
        "",
    ] {
        let (status, body) = s
            .api
            .post(&s.docs(), &s.writer, json!({ "path": path, "title": "T" }))
            .await;
        assert_eq!(status, BAD_REQUEST, "{path:?} {body}");
    }
    // Nothing was written outside, or inside, the repository.
    assert!(
        !s.api
            .dir
            .join("domains")
            .join(&s.domain)
            .join("escape.md")
            .exists()
    );
    assert_eq!(s.commits().len(), 1);

    // A path already in use is a conflict, not an overwrite.
    s.create("same.md", "One", "1\n").await;
    let (status, _) = s
        .api
        .post(
            &s.docs(),
            &s.writer,
            json!({ "path": "same.md", "title": "Two" }),
        )
        .await;
    assert_eq!(status, CONFLICT);
}

#[tokio::test]
async fn bad_input_is_refused_with_a_clear_status() {
    let s = setup("doc-input").await;
    let make = |extra: Value| {
        let mut body = json!({ "path": "x.md", "title": "T" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    for body in [
        make(json!({ "title": "" })),
        make(json!({ "title": "two\nlines" })),
        make(json!({ "status": "great" })),
        make(json!({ "fields": { "id": "mine" } })),
        make(json!({ "fields": { "updated_by": "me" } })),
        make(json!({ "tags": [""] })),
        make(json!({ "reason": "a\nb" })),
        make(json!({ "surprise": 1 })),
    ] {
        let (status, response) = s.api.post(&s.docs(), &s.writer, body.clone()).await;
        assert_eq!(status, BAD_REQUEST, "{body} {response}");
    }
    assert_eq!(
        s.api
            .post(&s.docs(), &s.writer, make(json!({ "status": "verified" })))
            .await
            .0,
        CREATED
    );
    // Not a document ID.
    assert_eq!(
        s.api.get(&format!("{}/nope", s.docs()), &s.writer).await.0,
        NOT_FOUND
    );
}

#[tokio::test]
async fn a_replace_keeps_what_it_leaves_out_and_needs_the_version_it_read() {
    let s = setup("doc-replace").await;
    let doc = s
        .api
        .post(
            &s.docs(),
            &s.writer,
            json!({
                "path": "a.md", "title": "A", "body": "one\n", "tags": ["x"],
                "status": "verified", "source": "web", "fields": { "owner": "lee" },
            }),
        )
        .await
        .1;
    let tag = doc["version"].as_str().unwrap().to_string();
    let one = format!("{}/{}", s.docs(), doc["id"].as_str().unwrap());

    // No version, an unreadable one, and one that never existed.
    let (status, _, _) = s
        .api
        .request(
            Method::PUT,
            &one,
            &s.writer,
            &[],
            Some(json!({ "body": "x" })),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    let (status, _, _) = s
        .api
        .request(
            Method::PUT,
            &one,
            &s.writer,
            &[("If-Match", "junk")],
            Some(json!({ "body": "x" })),
        )
        .await;
    assert_eq!(status, BAD_REQUEST);
    let (status, _) = s
        .replace(&doc, &"0".repeat(40), json!({ "body": "x" }))
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);

    // Only the body changes; everything else stays.
    let (status, saved) = s
        .replace(&doc, &tag, json!({ "body": "two\n", "reason": "edit" }))
        .await;
    assert_eq!(status, OK, "{saved}");
    assert_eq!(saved["merged"], false);
    assert_eq!(saved["body"], "two\n");
    assert_eq!(saved["title"], "A");
    assert_eq!(saved["tags"], json!(["x"]));
    assert_eq!(saved["status"], "verified");
    assert_eq!(saved["fields"], json!({ "owner": "lee" }));
    assert_eq!(saved["created"], doc["created"]);
    assert_ne!(saved["version"], doc["version"]);
    assert_eq!(s.commits().len(), 3);

    // Clearing a field is a null; replacing the user's fields drops the old ones.
    let new_tag = saved["version"].as_str().unwrap().to_string();
    let (status, cleared) = s
        .replace(
            &doc,
            &new_tag,
            json!({ "status": null, "source": null, "fields": {}, "tags": [] }),
        )
        .await;
    assert_eq!(status, OK, "{cleared}");
    assert_eq!(cleared["status"], Value::Null);
    assert_eq!(cleared["source"], Value::Null);
    assert_eq!(cleared["fields"], json!({}));
    assert_eq!(cleared["tags"], json!([]));

    // A save that changes nothing makes no commit and keeps the version.
    let commits = s.commits().len();
    let tag = cleared["version"].as_str().unwrap().to_string();
    let (status, same) = s.replace(&doc, &tag, json!({ "body": "two\n" })).await;
    assert_eq!(status, OK);
    assert_eq!(same["version"], cleared["version"]);
    assert_eq!(same["updated"], cleared["updated"]);
    assert_eq!(s.commits().len(), commits);
}

#[tokio::test]
async fn a_stale_save_is_merged_when_the_changes_do_not_overlap() {
    let s = setup("doc-merge").await;
    let base = body_lines(&["one", "two", "three", "four", "five", "six", "seven"]);
    let doc = s.create("m.md", "Merge", &base).await;
    let start = doc["version"].as_str().unwrap().to_string();

    // Someone else edits the top and adds a tag.
    let top = body_lines(&["ONE", "two", "three", "four", "five", "six", "seven"]);
    let (status, first) = s
        .replace(&doc, &start, json!({ "body": top, "tags": ["theirs"] }))
        .await;
    assert_eq!(status, OK, "{first}");

    // We edit the bottom, from the version we read, and add a different tag.
    let bottom = body_lines(&["one", "two", "three", "four", "five", "six", "SEVEN"]);
    let (status, merged) = s
        .replace(
            &doc,
            &start,
            json!({ "body": bottom, "tags": ["mine"], "reason": "late edit" }),
        )
        .await;
    assert_eq!(status, OK, "{merged}");
    assert_eq!(merged["merged"], true);
    assert_eq!(
        merged["body"],
        body_lines(&["ONE", "two", "three", "four", "five", "six", "SEVEN"])
    );
    assert_eq!(merged["tags"], json!(["theirs", "mine"]));
    assert_ne!(merged["version"], first["version"]);

    // One ordinary commit, marked as merged.
    let message = s
        .repo()
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .message()
        .unwrap()
        .to_string();
    assert!(message.contains("Merged: true"), "{message}");
    assert_eq!(s.commits().len(), 4);

    // And what is stored is the merged document.
    let (_, read) = s
        .api
        .get(
            &format!("{}/{}", s.docs(), doc["id"].as_str().unwrap()),
            &s.reader,
        )
        .await;
    assert_eq!(read["body"], merged["body"]);
}

#[tokio::test]
async fn overlapping_changes_are_refused_with_all_three_versions() {
    let s = setup("doc-conflict").await;
    let base = body_lines(&["one", "two", "three", "four", "five", "six", "seven"]);
    let doc = s.create("c.md", "Conflict", &base).await;
    let start = doc["version"].as_str().unwrap().to_string();
    let theirs = body_lines(&["uno", "two", "three", "four", "five", "six", "seven"]);
    let (_, current) = s.replace(&doc, &start, json!({ "body": theirs })).await;

    let ours = body_lines(&["eins", "two", "three", "four", "five", "six", "seven"]);
    let commits = s.commits().len();
    let (status, conflict) = s.replace(&doc, &start, json!({ "body": ours })).await;
    assert_eq!(status, CONFLICT, "{conflict}");
    assert_eq!(conflict["starting"]["version"], start.as_str());
    assert_eq!(conflict["current"]["version"], current["version"]);
    assert!(
        conflict["starting"]["content"]
            .as_str()
            .unwrap()
            .contains("one\n")
    );
    assert!(
        conflict["current"]["content"]
            .as_str()
            .unwrap()
            .contains("uno\n")
    );
    assert!(
        conflict["submitted"]["content"]
            .as_str()
            .unwrap()
            .contains("eins\n")
    );
    // Nothing was saved, and the current version is untouched.
    assert_eq!(s.commits().len(), commits);
    let (_, read) = s
        .api
        .get(
            &format!("{}/{}", s.docs(), doc["id"].as_str().unwrap()),
            &s.reader,
        )
        .await;
    assert_eq!(read["body"], current["body"]);

    // Two different values for one header field conflict too.
    let (_, a) = s
        .replace(
            &current,
            current["version"].as_str().unwrap(),
            json!({ "title": "First" }),
        )
        .await;
    let (status, _) = s
        .replace(
            &current,
            current["version"].as_str().unwrap(),
            json!({ "title": "Second" }),
        )
        .await;
    assert_eq!(status, CONFLICT);
    assert_eq!(a["title"], "First");
}

#[tokio::test]
async fn moving_keeps_the_id_and_the_version_and_never_overwrites() {
    let s = setup("doc-move").await;
    let doc = s.create("inbox/idea.md", "Idea", "text\n").await;
    s.create("projects/other.md", "Other", "").await;
    let id = doc["id"].as_str().unwrap();
    let tag = format!("\"{}\"", doc["version"].as_str().unwrap());
    let move_url = format!("{}/{id}/move", s.docs());
    let mv = |path: &str, tag: &str| {
        let url = move_url.clone();
        let token = s.writer.clone();
        let body = json!({ "path": path, "reason": "tidy" });
        let tag = tag.to_string();
        let api = &s.api;
        async move {
            api.request(
                Method::POST,
                &url,
                &token,
                &[("If-Match", &tag)],
                Some(body),
            )
            .await
        }
    };

    assert_eq!(mv("projects/other.md", &tag).await.0, CONFLICT);
    assert_eq!(mv("../out.md", &tag).await.0, BAD_REQUEST);
    let (status, _, _) = s
        .api
        .request(
            Method::POST,
            &move_url,
            &s.writer,
            &[],
            Some(json!({ "path": "x.md" })),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    let stale = format!("\"{}\"", "1".repeat(40));
    assert_eq!(mv("x.md", &stale).await.0, StatusCode::PRECONDITION_FAILED);

    let (status, _, moved) = mv("projects/house/idea.md", &tag).await;
    assert_eq!(status, OK, "{moved}");
    assert_eq!(moved["id"], doc["id"]);
    assert_eq!(moved["path"], "projects/house/idea.md");
    assert_eq!(moved["version"], doc["version"]);
    let root = s.api.dir.join("domains").join(&s.domain).join("repo");
    assert!(root.join("projects/house/idea.md").is_file());
    assert!(!root.join("inbox").exists());

    // Found by ID at its new place, and in the folder views.
    let (_, read) = s.api.get(&format!("{}/{id}", s.docs()), &s.reader).await;
    assert_eq!(read["path"], "projects/house/idea.md");
    let folders = format!("/domains/{}/folders", s.domain);
    let (_, top) = s.api.get(&folders, &s.reader).await;
    assert_eq!(top["folders"], json!(["projects"]));
    assert_eq!(top["documents"], json!([]));
    let (_, projects) = s
        .api
        .get(&format!("{folders}?path=projects"), &s.reader)
        .await;
    assert_eq!(projects["folders"], json!(["house"]));
    assert_eq!(projects["documents"][0]["title"], "Other");
    let (status, _) = s.api.get(&format!("{folders}?path=../x"), &s.reader).await;
    assert_eq!(status, BAD_REQUEST);

    let message = s
        .repo()
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .message()
        .unwrap()
        .to_string();
    assert!(message.starts_with("move: Idea"), "{message}");
}

#[tokio::test]
async fn deleting_removes_the_file_and_keeps_it_in_history() {
    let s = setup("doc-delete").await;
    let doc = s.create("gone.md", "Gone", "bye\n").await;
    let one = format!("{}/{}", s.docs(), doc["id"].as_str().unwrap());
    let tag = format!("\"{}\"", doc["version"].as_str().unwrap());

    let (status, _, _) = s
        .api
        .request(Method::DELETE, &one, &s.writer, &[], None)
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    let stale = format!("\"{}\"", "2".repeat(40));
    let (status, _, _) = s
        .api
        .request(
            Method::DELETE,
            &one,
            &s.writer,
            &[("If-Match", &stale)],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    let (status, _, _) = s
        .api
        .request(
            Method::DELETE,
            &format!("{one}?reason=not%20needed"),
            &s.writer,
            &[("If-Match", &tag)],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert_eq!(s.api.get(&one, &s.reader).await.0, NOT_FOUND);
    let (_, list) = s.api.get(&s.docs(), &s.reader).await;
    assert_eq!(list["items"], json!([]));
    let root = s.api.dir.join("domains").join(&s.domain).join("repo");
    assert!(!root.join("gone.md").exists());
    // The old version is still in git, with the removal recorded.
    let repo = s.repo();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert!(head.message().unwrap().contains("Reason: not needed"));
    let before = head.parent(0).unwrap().tree().unwrap();
    assert!(before.get_path(std::path::Path::new("gone.md")).is_ok());
}

#[tokio::test]
async fn an_app_acting_for_a_user_is_recorded_next_to_the_user() {
    let s = setup("doc-via").await;
    s.api.register_agent("app").await;
    s.api.grant_agent(&s.domain, "app", "read-write").await;
    let through_app = s.api.realm.app("app", "writer", "w@example.com");
    let (status, doc) = s
        .api
        .post(
            &s.docs(),
            &through_app,
            json!({ "path": "v.md", "title": "Via" }),
        )
        .await;
    assert_eq!(status, CREATED, "{doc}");
    assert_eq!(doc["created_by"], "user:writer");
    assert_eq!(doc["created_via"], "agent:app");
    assert_eq!(doc["updated_via"], "agent:app");
    let message = s
        .repo()
        .head()
        .unwrap()
        .peel_to_commit()
        .unwrap()
        .message()
        .unwrap()
        .to_string();
    assert!(message.contains("App: agent:app"), "{message}");

    // The person directly, then an agent on its own credentials.
    let (_, edited) = s
        .replace(
            &doc,
            doc["version"].as_str().unwrap(),
            json!({ "body": "x\n" }),
        )
        .await;
    assert_eq!(edited["updated_by"], "user:writer");
    assert_eq!(edited["updated_via"], Value::Null);
    assert_eq!(edited["created_via"], "agent:app");

    let bot = s.api.realm.agent("app");
    let (status, by_agent) = s
        .api
        .post(
            &s.docs(),
            &bot,
            json!({ "path": "agent.md", "title": "By agent" }),
        )
        .await;
    assert_eq!(status, CREATED);
    assert_eq!(by_agent["created_by"], "agent:app");
    assert_eq!(by_agent["created_via"], Value::Null);
}

#[tokio::test]
async fn documents_are_listed_in_pages() {
    let s = setup("doc-list").await;
    for name in ["c", "a", "b"] {
        s.create(&format!("{name}.md"), name, "").await;
    }
    s.create("notes/d.md", "d", "").await;
    let (_, first) = s.api.get(&format!("{}?limit=2", s.docs()), &s.reader).await;
    let paths = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["path"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(paths(&first), ["a.md", "b.md"]);
    let after = first["next"].as_str().unwrap();
    let (_, second) = s
        .api
        .get(&format!("{}?limit=2&after={after}", s.docs()), &s.reader)
        .await;
    assert_eq!(paths(&second), ["c.md", "notes/d.md"]);
    let (_, last) = s
        .api
        .get(
            &format!(
                "{}?limit=2&after={}",
                s.docs(),
                second["next"].as_str().unwrap()
            ),
            &s.reader,
        )
        .await;
    assert_eq!(paths(&last), Vec::<String>::new());
    assert_eq!(last["next"], Value::Null);
    let (_, notes) = s
        .api
        .get(&format!("{}?prefix=notes/", s.docs()), &s.reader)
        .await;
    assert_eq!(paths(&notes), ["notes/d.md"]);
    assert_eq!(
        s.api
            .get(&format!("{}?limit=0", s.docs()), &s.reader)
            .await
            .0,
        BAD_REQUEST
    );
}

#[tokio::test]
async fn every_commit_is_in_the_change_log() {
    let s = setup("doc-changes").await;
    let doc = s.create("a.md", "A", "").await;
    s.replace(
        &doc,
        doc["version"].as_str().unwrap(),
        json!({ "body": "x\n", "reason": "why" }),
    )
    .await;
    let db = rusqlite::Connection::open(s.api.dir.join("domains").join(&s.domain).join("state.db"))
        .unwrap();
    let rows: Vec<(String, String, String, Option<String>)> = db
        .prepare("SELECT kind, actor, title, reason FROM changes ORDER BY seq")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        [
            ("create".into(), "user:writer".into(), "A".into(), None),
            (
                "update".into(),
                "user:writer".into(),
                "A".into(),
                Some("why".into())
            ),
        ]
    );
    let format: String = db
        .query_row(
            "SELECT value FROM meta WHERE key = 'format_version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(format, "1");
}

#[tokio::test]
async fn the_index_and_change_log_are_rebuilt_from_the_repository() {
    let s = setup("doc-recover").await;
    let a = s.create("a.md", "A", "one\n").await;
    s.create("notes/b.md", "B", "two\n").await;
    let domain_dir = s.api.dir.join("domains").join(&s.domain);
    let (domain, writer, reader) = (s.domain.clone(), s.writer.clone(), s.reader.clone());
    let (realm, dir) = s.api.stop();

    // The index is deleted, the change log loses its rows, and a crash left
    // half-written files behind.
    std::fs::remove_file(domain_dir.join("index.db")).unwrap();
    let db = rusqlite::Connection::open(domain_dir.join("state.db")).unwrap();
    db.execute("DELETE FROM changes", []).unwrap();
    drop(db);
    std::fs::write(domain_dir.join("repo/.split-brain-tmp-crash"), "half").unwrap();
    std::fs::write(domain_dir.join("repo/a.md"), "edited behind the API's back").unwrap();

    let api = Api::start_in(realm, dir).await;
    let (_, list) = api
        .get(&format!("/domains/{domain}/documents"), &reader)
        .await;
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    let (status, read) = api
        .get(
            &format!("/domains/{domain}/documents/{}", a["id"].as_str().unwrap()),
            &writer,
        )
        .await;
    assert_eq!(status, OK);
    let mut created = a.clone();
    created.as_object_mut().unwrap().remove("merged");
    assert_eq!(read, created);
    assert!(!domain_dir.join("repo/.split-brain-tmp-crash").exists());
    assert_eq!(
        std::fs::read_to_string(domain_dir.join("repo/a.md")).unwrap(),
        a_text(&read)
    );

    let db = rusqlite::Connection::open(domain_dir.join("state.db")).unwrap();
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM changes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
    let title: String = db
        .query_row("SELECT title FROM changes ORDER BY seq LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(title, "A");
}

fn a_text(doc: &Value) -> String {
    format!(
        "---\nid: {}\ntype: markdown\ntitle: A\ntags: []\ncreated: {}\ncreated_by: user:writer\nupdated: {}\nupdated_by: user:writer\n---\none\n",
        doc["id"].as_str().unwrap(),
        doc["created"].as_str().unwrap(),
        doc["updated"].as_str().unwrap(),
    )
}

#[tokio::test]
async fn a_domain_from_step_two_gets_a_repository_at_startup() {
    let api = Api::start("doc-upgrade").await;
    let id = api.domain("Old").await;
    let (realm, dir) = api.stop();
    let domain_dir = dir.join("domains").join(&id);
    std::fs::remove_dir_all(domain_dir.join("repo")).unwrap();
    std::fs::remove_file(domain_dir.join("index.db")).unwrap();
    let db = rusqlite::Connection::open(domain_dir.join("state.db")).unwrap();
    db.execute_batch(
        "DROP TABLE changes; DROP TABLE meta;
         ALTER TABLE members RENAME COLUMN user_id TO subject;
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(db);

    let api = Api::start_in(realm, dir).await;
    assert!(domain_dir.join("repo/.git").is_dir());
    api.grant(&id, "w@example.com", "read-write").await;
    let (status, _) = api
        .post(
            &format!("/domains/{id}/documents"),
            &api.realm.user("writer", "w@example.com"),
            json!({ "path": "first.md", "title": "First" }),
        )
        .await;
    assert_eq!(status, CREATED);
}

#[tokio::test]
async fn a_newer_document_format_is_refused() {
    let api = Api::start("doc-format").await;
    let id = api.domain("Work").await;
    let (realm, dir) = api.stop();
    let db = rusqlite::Connection::open(dir.join("domains").join(&id).join("state.db")).unwrap();
    db.execute(
        "UPDATE meta SET value = '99' WHERE key = 'format_version'",
        [],
    )
    .unwrap();
    drop(db);
    let error = split_brain_api::state::AppState::open(&common::config(&realm, &dir))
        .err()
        .expect("must refuse");
    assert!(error.contains("newer"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}
