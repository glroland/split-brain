//! Documents other than markdown: text, YAML, JSON, CSV, images, PDF and any
//! other file, each stored beside a companion file.

mod common;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;
const BAD_REQUEST: StatusCode = StatusCode::BAD_REQUEST;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const PRECONDITION_FAILED: StatusCode = StatusCode::PRECONDITION_FAILED;
const PRECONDITION_REQUIRED: StatusCode = StatusCode::PRECONDITION_REQUIRED;

/// Bytes that are not text, and not a valid image either.
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0, 1, 2, 0xff, 0xfe, 0x80, b'\r', b'\n', 7,
];

struct Setup {
    api: Api,
    domain: String,
    writer: String,
    reader: String,
    admin: String,
}

async fn setup(name: &str) -> Setup {
    let api = Api::start(name).await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "w@example.com", "read-write").await;
    api.grant(&domain, "r@example.com", "read").await;
    api.grant(&domain, "a@example.com", "admin").await;
    let writer = api.realm.user("writer", "w@example.com");
    let reader = api.realm.user("reader", "r@example.com");
    let admin = api.realm.user("admin", "a@example.com");
    Setup {
        api,
        domain,
        writer,
        reader,
        admin,
    }
}

impl Setup {
    fn base(&self) -> String {
        format!("/domains/{}", self.domain)
    }

    fn doc(&self, doc: &Value) -> String {
        format!("{}/documents/{}", self.base(), doc["id"].as_str().unwrap())
    }

    fn repo(&self) -> git2::Repository {
        git2::Repository::open(self.api.dir.join("domains").join(&self.domain).join("repo"))
            .unwrap()
    }

    fn committed(&self, path: &str) -> Option<Vec<u8>> {
        let repo = self.repo();
        let tree = repo.head().unwrap().peel_to_tree().unwrap();
        let entry = tree.get_path(std::path::Path::new(path)).ok()?;
        Some(repo.find_blob(entry.id()).unwrap().content().to_vec())
    }

    async fn upload(&self, path: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let (status, _, body) = self
            .api
            .raw(
                Method::POST,
                &format!("{}/files?path={path}&tags=house,Floor%20Plan", self.base()),
                &self.writer,
                &[],
                Some(bytes.to_vec()),
            )
            .await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn create_text(&self, path: &str, body: &str) -> Value {
        let (status, doc) = self
            .api
            .post(
                &format!("{}/documents", self.base()),
                &self.writer,
                json!({ "path": path, "title": path, "body": body }),
            )
            .await;
        assert_eq!(status, CREATED, "{doc}");
        doc
    }

    async fn content(
        &self,
        doc: &Value,
        token: &str,
    ) -> (StatusCode, reqwest::header::HeaderMap, Vec<u8>) {
        self.api
            .raw(
                Method::GET,
                &format!("{}/content", self.doc(doc)),
                token,
                &[],
                None,
            )
            .await
    }

    async fn put_content(
        &self,
        doc: &Value,
        tag: Option<&str>,
        bytes: &[u8],
    ) -> (StatusCode, Value) {
        let tag = tag.map(|tag| format!("\"{tag}\""));
        let headers: Vec<(&str, &str)> = tag.iter().map(|tag| ("If-Match", tag.as_str())).collect();
        let (status, _, body) = self
            .api
            .raw(
                Method::PUT,
                &format!("{}/content", self.doc(doc)),
                &self.writer,
                &headers,
                Some(bytes.to_vec()),
            )
            .await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn replace(&self, doc: &Value, tag: &str, change: Value) -> (StatusCode, Value) {
        let tag = format!("\"{tag}\"");
        let (status, _, body) = self
            .api
            .request(
                Method::PUT,
                &self.doc(doc),
                &self.writer,
                &[("If-Match", &tag)],
                Some(change),
            )
            .await;
        (status, body)
    }
}

#[tokio::test]
async fn an_image_is_stored_unchanged_beside_its_companion() {
    let s = setup("file-image").await;
    let (status, doc) = s.upload("house/floor.png", PNG).await;
    assert_eq!(status, CREATED, "{doc}");
    assert_eq!(doc["type"], "image");
    assert_eq!(doc["title"], "floor");
    assert_eq!(doc["path"], "house/floor.png");
    assert_eq!(doc["tags"], json!(["house", "floor-plan"]));
    assert_eq!(doc["body"], "");
    assert_eq!(doc["file"]["media_type"], "image/png");
    assert_eq!(doc["file"]["size"], PNG.len());
    assert_eq!(doc["file"]["sha256"].as_str().unwrap().len(), 64);

    // The file is exactly what was sent, and the metadata sits beside it.
    assert_eq!(s.committed("house/floor.png").unwrap(), PNG);
    let companion = String::from_utf8(s.committed("house/floor.png.meta.yaml").unwrap()).unwrap();
    assert!(companion.contains("type: image"), "{companion}");
    assert!(companion.contains(doc["id"].as_str().unwrap()));
    assert!(!companion.starts_with("---"));

    // A reader gets the bytes back, with headers that stop a browser guessing
    // or running anything.
    let (status, headers, bytes) = s.content(&doc, &s.reader).await;
    assert_eq!(status, OK);
    assert_eq!(bytes, PNG);
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(
        headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );

    // It is listed with its type, under the file's own path.
    let (_, folder) = s
        .api
        .get(&format!("{}/folders?path=house", s.base()), &s.reader)
        .await;
    assert_eq!(folder["documents"][0]["path"], "house/floor.png");
    assert_eq!(folder["documents"][0]["type"], "image");
    assert_eq!(folder["documents"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_text_document_is_read_edited_and_searched_as_text() {
    let s = setup("file-text").await;
    let doc = s
        .create_text("config/app.yaml", "name: widget\nsize: 3\n")
        .await;
    assert_eq!(doc["type"], "yaml");
    assert_eq!(doc["body"], "name: widget\nsize: 3\n");
    assert_eq!(doc["file"]["media_type"], "application/yaml");
    assert_eq!(
        s.committed("config/app.yaml").unwrap(),
        b"name: widget\nsize: 3\n"
    );

    let tag = doc["version"].as_str().unwrap();
    let (status, edited) = s
        .replace(&doc, tag, json!({ "body": "name: gadget\n" }))
        .await;
    assert_eq!(status, OK, "{edited}");
    assert_eq!(edited["body"], "name: gadget\n");
    assert_eq!(s.committed("config/app.yaml").unwrap(), b"name: gadget\n");
    assert_ne!(edited["version"], doc["version"]);
    assert_eq!(edited["file"]["size"], 13);

    // A save based on an older version is refused, never merged.
    let (status, _) = s.replace(&doc, tag, json!({ "body": "other: 1\n" })).await;
    assert_eq!(status, PRECONDITION_FAILED);

    // Saving the same text makes no commit.
    let before = s
        .repo()
        .revwalk()
        .map(|mut w| {
            w.push_head().unwrap();
            w.count()
        })
        .unwrap();
    let (status, same) = s
        .replace(
            &edited,
            edited["version"].as_str().unwrap(),
            json!({ "body": "name: gadget\n" }),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(same["version"], edited["version"]);
    let after = s
        .repo()
        .revwalk()
        .map(|mut w| {
            w.push_head().unwrap();
            w.count()
        })
        .unwrap();
    assert_eq!(before, after);

    // Its words are found, and the type is a filter.
    let (_, found) = s
        .api
        .get(&format!("{}/search?q=gadget", s.base()), &s.reader)
        .await;
    assert_eq!(found["items"][0]["id"], doc["id"], "{found}");
    assert_eq!(found["items"][0]["type"], "yaml");
    let (_, none) = s
        .api
        .get(&format!("{}/search?q=widget", s.base()), &s.reader)
        .await;
    assert_eq!(none["items"].as_array().unwrap().len(), 0);

    // Every text type is a document in its own right.
    for (path, kind) in [
        ("a.txt", "text"),
        ("b.json", "json"),
        ("c.csv", "csv"),
        ("d.yml", "yaml"),
        ("e.tsv", "tsv"),
        ("f.jsonl", "jsonl"),
        ("g.xml", "xml"),
        ("h.html", "html"),
        ("i.css", "css"),
        ("j.toml", "toml"),
        ("k.ini", "config"),
        ("l.rst", "rst"),
        ("m.adoc", "asciidoc"),
        ("n.tex", "latex"),
        ("o.ics", "calendar"),
        ("p.vcf", "contact"),
        ("q.patch", "diff"),
    ] {
        assert_eq!(s.create_text(path, "x\n").await["type"], kind);
    }
}

#[tokio::test]
async fn html_is_stored_and_sent_as_text_and_scripts_stay_opaque_files() {
    let s = setup("file-html").await;
    let page = "<html><script>alert(1)</script><p>hello widget</p></html>\n";
    let doc = s.create_text("page.html", page).await;
    assert_eq!(doc["type"], "html");
    assert_eq!(doc["file"]["media_type"], "text/html");
    let (status, headers, bytes) = s.content(&doc, &s.reader).await;
    assert_eq!(status, OK);
    assert_eq!(bytes, page.as_bytes());
    assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(
        headers["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("sandbox")
    );

    // Its words are searchable like any text.
    let (_, found) = s
        .api
        .get(&format!("{}/search?q=widget", s.base()), &s.reader)
        .await;
    assert_eq!(found["items"][0]["id"], doc["id"], "{found}");

    // Executable content is not a text type: it is an opaque file.
    for path in ["run.js", "run.py", "run.sh", "q.sql", ".env"] {
        let (status, doc) = s.upload(path, b"echo hi\n").await;
        assert_eq!(status, CREATED, "{doc}");
        assert_eq!(doc["type"], "file", "{path}");
        assert!(doc["body"].as_str().is_none_or(str::is_empty), "{path}");
    }
}

#[tokio::test]
async fn text_types_must_be_utf8_and_binary_types_have_no_text() {
    let s = setup("file-checks").await;
    let (status, body) = s.upload("bad.txt", &[0xff, 0xfe, 0x00]).await;
    assert_eq!(status, BAD_REQUEST, "{body}");
    let (status, _) = s.upload("note.md", b"# Markdown").await;
    assert_eq!(status, BAD_REQUEST, "markdown is created as text");
    let (status, _) = s
        .api
        .post(
            &format!("{}/documents", s.base()),
            &s.writer,
            json!({ "path": "pic.png", "title": "P", "body": "not an image" }),
        )
        .await;
    assert_eq!(status, BAD_REQUEST);
    let (status, _) = s.upload("big.bin", &vec![0u8; 25 * 1024 * 1024 + 1]).await;
    assert_eq!(status, BAD_REQUEST);
    assert!(s.committed("big.bin").is_none());

    // A file of an unknown type is stored and can be downloaded.
    let (status, doc) = s.upload("data/blob.xyz", &[1, 2, 3]).await;
    assert_eq!(status, CREATED, "{doc}");
    assert_eq!(doc["type"], "file");
    let (status, headers, bytes) = s.content(&doc, &s.reader).await;
    assert_eq!((status, bytes), (OK, vec![1, 2, 3]));
    assert_eq!(headers["content-type"], "application/octet-stream");
    assert_eq!(headers["content-disposition"], "attachment");

    // A file has no sections and no text body.
    let tag = doc["version"].as_str().unwrap();
    let (status, _) = s.replace(&doc, tag, json!({ "body": "text" })).await;
    assert_eq!(status, BAD_REQUEST);
    let (status, _) = s
        .api
        .get(&format!("{}/sections/Intro", s.doc(&doc)), &s.reader)
        .await;
    assert_eq!(status, BAD_REQUEST);

    // Markdown has no separate content.
    let md = s.create_text("n.md", "# T\n").await;
    let (status, _, _) = s.content(&md, &s.reader).await;
    assert_eq!(status, BAD_REQUEST);
}

#[tokio::test]
async fn replacing_a_file_needs_the_version_it_was_based_on() {
    let s = setup("file-replace").await;
    let (_, doc) = s.upload("pic.png", PNG).await;
    let tag = doc["version"].as_str().unwrap().to_string();

    assert_eq!(
        s.put_content(&doc, None, b"x").await.0,
        PRECONDITION_REQUIRED
    );
    let (status, saved) = s.put_content(&doc, Some(&tag), b"new bytes").await;
    assert_eq!(status, OK, "{saved}");
    assert_eq!(saved["file"]["size"], 9);
    assert_ne!(saved["version"], doc["version"]);
    assert_eq!(s.committed("pic.png").unwrap(), b"new bytes");
    assert_eq!(s.content(&saved, &s.reader).await.2, b"new bytes");

    // The old tag is now stale. The same bytes change nothing.
    assert_eq!(
        s.put_content(&doc, Some(&tag), b"newer").await.0,
        PRECONDITION_FAILED
    );
    let (status, same) = s
        .put_content(
            &saved,
            Some(saved["version"].as_str().unwrap()),
            b"new bytes",
        )
        .await;
    assert_eq!((status, &same["version"]), (OK, &saved["version"]));

    // A reader cannot write.
    let (status, _, _) = s
        .api
        .raw(
            Method::PUT,
            &format!("{}/content", s.doc(&doc)),
            &s.reader,
            &[(
                "If-Match",
                &format!("\"{}\"", saved["version"].as_str().unwrap()),
            )],
            Some(b"nope".to_vec()),
        )
        .await;
    assert_eq!(status, FORBIDDEN);
}

#[tokio::test]
async fn move_delete_and_restore_act_on_the_pair() {
    let s = setup("file-lifecycle").await;
    let (_, doc) = s.upload("a/pic.png", PNG).await;
    let tag = format!("\"{}\"", doc["version"].as_str().unwrap());

    // A move may not change the type.
    let (status, _, _) = s
        .api
        .request(
            Method::POST,
            &format!("{}/move", s.doc(&doc)),
            &s.writer,
            &[("If-Match", &tag)],
            Some(json!({ "path": "a/pic.jpg" })),
        )
        .await;
    assert_eq!(status, BAD_REQUEST);

    let (status, _, moved) = s
        .api
        .request(
            Method::POST,
            &format!("{}/move", s.doc(&doc)),
            &s.writer,
            &[("If-Match", &tag)],
            Some(json!({ "path": "b/photo.png" })),
        )
        .await;
    assert_eq!(status, OK, "{moved}");
    assert_eq!(moved["path"], "b/photo.png");
    assert_eq!(moved["version"], doc["version"], "the pair moved as it was");
    assert!(s.committed("a/pic.png").is_none());
    assert!(s.committed("a/pic.png.meta.yaml").is_none());
    assert_eq!(s.committed("b/photo.png").unwrap(), PNG);
    assert!(s.committed("b/photo.png.meta.yaml").is_some());

    // Delete takes both files.
    let tag = format!("\"{}\"", moved["version"].as_str().unwrap());
    let (status, _, _) = s
        .api
        .request(
            Method::DELETE,
            &s.doc(&doc),
            &s.writer,
            &[("If-Match", &tag)],
            None,
        )
        .await;
    assert_eq!(status, NO_CONTENT);
    assert!(s.committed("b/photo.png").is_none());
    assert!(s.committed("b/photo.png.meta.yaml").is_none());

    // It is in the trash under its file's path, and a restore brings both back.
    let (_, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert_eq!(trash["items"][0]["path"], "b/photo.png", "{trash}");
    let (status, restored) = s
        .api
        .post(&format!("{}/restore", s.doc(&doc)), &s.writer, json!({}))
        .await;
    assert_eq!(status, CREATED, "{restored}");
    assert_eq!(restored["path"], "b/photo.png");
    assert_eq!(s.committed("b/photo.png").unwrap(), PNG);
    assert_eq!(s.content(&doc, &s.reader).await.2, PNG);
}

#[tokio::test]
async fn an_old_version_of_a_file_can_be_restored() {
    let s = setup("file-history").await;
    let (_, doc) = s.upload("pic.png", PNG).await;
    let (_, second) = s
        .put_content(&doc, Some(doc["version"].as_str().unwrap()), b"second")
        .await;
    s.put_content(&second, Some(second["version"].as_str().unwrap()), b"third")
        .await;

    let (status, page) = s
        .api
        .get(&format!("{}/revisions", s.doc(&doc)), &s.reader)
        .await;
    assert_eq!(status, OK, "{page}");
    let revisions: Vec<&Value> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["revisions"].as_array().unwrap())
        .collect();
    assert_eq!(revisions.len(), 3, "{page}");
    assert_eq!(revisions[0]["path"], "pic.png");

    let (status, restored) = s
        .api
        .post(
            &format!("{}/restore", s.doc(&doc)),
            &s.writer,
            json!({ "version": doc["version"] }),
        )
        .await;
    assert_eq!(status, OK, "{restored}");
    assert_eq!(s.committed("pic.png").unwrap(), PNG);
    assert_eq!(restored["file"]["sha256"], doc["file"]["sha256"]);
}

#[tokio::test]
async fn permanent_removal_drops_the_file_as_well_as_its_companion() {
    let s = setup("file-removal").await;
    let secret = b"a very distinctive secret payload";
    let (_, doc) = s.upload("secret.bin", secret).await;
    let (_, other) = s.upload("keep.png", PNG).await;
    s.put_content(&doc, Some(doc["version"].as_str().unwrap()), b"changed")
        .await;

    let blob = git2::Oid::hash_object(git2::ObjectType::Blob, secret).unwrap();
    assert!(s.repo().find_blob(blob).is_ok());

    let (status, body) = s
        .api
        .delete(&format!("{}/permanent", s.doc(&doc)), &s.admin)
        .await;
    assert_eq!(status, NO_CONTENT, "{body}");
    assert!(s.repo().find_blob(blob).is_err(), "the old bytes are gone");
    assert!(s.committed("secret.bin").is_none());
    assert!(s.committed("secret.bin.meta.yaml").is_none());
    // The other document is untouched.
    assert_eq!(s.committed("keep.png").unwrap(), PNG);
    assert_eq!(s.content(&other, &s.reader).await.2, PNG);
}

#[tokio::test]
async fn the_index_is_rebuilt_from_the_files() {
    let s = setup("file-rebuild").await;
    let (_, image) = s.upload("pic.png", PNG).await;
    let text = s.create_text("notes.txt", "a rare word: zeppelin\n").await;
    let id = image["id"].as_str().unwrap().to_string();
    let domain = s.domain.clone();
    let (writer, reader) = (s.writer.clone(), s.reader.clone());
    drop((writer, reader));

    let Setup { api, .. } = s;
    let (realm, dir) = api.stop();
    std::fs::remove_file(dir.join("domains").join(&domain).join("index.db")).unwrap();
    let api = Api::start_in(realm, dir).await;
    let reader = api.realm.user("reader", "r@example.com");

    let (status, doc) = api
        .get(&format!("/domains/{domain}/documents/{id}"), &reader)
        .await;
    assert_eq!(status, OK, "{doc}");
    assert_eq!(doc["path"], "pic.png");
    assert_eq!(doc["type"], "image");
    let (_, found) = api
        .get(&format!("/domains/{domain}/search?q=zeppelin"), &reader)
        .await;
    assert_eq!(found["items"][0]["id"], text["id"], "{found}");
    // Companion files are not documents of their own.
    let (_, all) = api
        .get(&format!("/domains/{domain}/documents"), &reader)
        .await;
    assert_eq!(all["items"].as_array().unwrap().len(), 2, "{all}");
}
