//! What agents rely on: the secret warning (F50), the updates list (F54) and
//! the outline of a markdown document.

mod common;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const BAD_REQUEST: StatusCode = StatusCode::BAD_REQUEST;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;

const SECRET: &str = "password = hunter2hunter2";
const CONFIRM: (&str, &str) = ("X-Confirm-Secrets", "true");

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
    Setup {
        writer: api.realm.user("writer", "w@example.com"),
        reader: api.realm.user("reader", "r@example.com"),
        admin: api.realm.user("admin", "a@example.com"),
        api,
        domain,
    }
}

impl Setup {
    fn base(&self) -> String {
        format!("/domains/{}", self.domain)
    }

    async fn create(&self, path: &str, body: &str) -> Value {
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

    async fn send(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Value,
    ) -> (StatusCode, Value) {
        let (status, _, body) = self
            .api
            .request(method, path, &self.writer, headers, Some(body))
            .await;
        (status, body)
    }
}

fn quoted(version: &Value) -> String {
    format!("\"{}\"", version.as_str().unwrap())
}

#[tokio::test]
async fn text_that_looks_like_a_secret_is_warned_about_before_it_is_saved() {
    let s = setup("secret-warning").await;
    let documents = format!("{}/documents", s.base());

    // Creating: refused, with what it looks like and where, never the text.
    let (status, body) = s
        .send(
            Method::POST,
            &documents,
            &[],
            json!({ "path": "a.md", "title": "a", "body": format!("intro\n{SECRET}\n") }),
        )
        .await;
    assert_eq!(status, CONFLICT, "{body}");
    assert_eq!(body["title"], "Secret Warning");
    assert_eq!(
        body["findings"],
        json!([{ "kind": "password or key", "line": 2 }])
    );
    assert!(!body.to_string().contains("hunter2"));
    let (_, page) = s.api.get(&documents, &s.reader).await;
    assert!(
        page["items"].as_array().unwrap().is_empty(),
        "nothing was saved"
    );

    // Confirmed: saved.
    let (status, doc) = s
        .send(
            Method::POST,
            &documents,
            &[CONFIRM],
            json!({ "path": "a.md", "title": "a", "body": format!("intro\n{SECRET}\n") }),
        )
        .await;
    assert_eq!(status, CREATED, "{doc}");
    let url = format!("{documents}/{}", doc["id"].as_str().unwrap());

    // Editing around a secret that is already there is not a new warning.
    let (status, edited) = s
        .send(
            Method::PUT,
            &url,
            &[("If-Match", &quoted(&doc["version"]))],
            json!({ "body": format!("more\nintro\n{SECRET}\n") }),
        )
        .await;
    assert_eq!(status, OK, "{edited}");

    // A new one is, whole-document or by section.
    let version = quoted(&edited["version"]);
    let with_new = "more\nintro\napi_key = abcdefgh12345678\n";
    let (status, body) = s
        .send(
            Method::PUT,
            &url,
            &[("If-Match", &version)],
            json!({ "body": with_new }),
        )
        .await;
    assert_eq!(status, CONFLICT);
    assert_eq!(body["title"], "Secret Warning");

    let (_, sectioned) = s
        .send(
            Method::PUT,
            &url,
            &[("If-Match", &version)],
            json!({ "body": "# A\n\ntext\n" }),
        )
        .await;
    let (status, body) = s
        .send(
            Method::PUT,
            &format!("{url}/sections/A"),
            &[("If-Match", &quoted(&sectioned["version"]))],
            json!({ "content": "# A\n\nAKIAIOSFODNN7EXAMPLF\n" }),
        )
        .await;
    assert_eq!(status, CONFLICT, "{body}");
    assert_eq!(body["findings"][0]["kind"], "AWS access key ID");
    let (status, _) = s
        .send(
            Method::PUT,
            &format!("{url}/sections/A"),
            &[("If-Match", &quoted(&sectioned["version"])), CONFIRM],
            json!({ "content": "# A\n\nAKIAIOSFODNN7EXAMPLF\n" }),
        )
        .await;
    assert_eq!(status, OK);

    // Uploaded text files are checked, bytes that are not text are not.
    async fn upload(
        s: &Setup,
        path: &str,
        headers: &[(&str, &str)],
        bytes: Vec<u8>,
    ) -> (StatusCode, reqwest::header::HeaderMap, Vec<u8>) {
        let url = format!("{}/files?path={path}", s.base());
        s.api
            .raw(Method::POST, &url, &s.writer, headers, Some(bytes))
            .await
    }
    let (status, _, body) = upload(&s, "c.env.txt", &[], SECRET.as_bytes().to_vec()).await;
    assert_eq!(status, CONFLICT, "{}", String::from_utf8_lossy(&body));
    let (status, _, _) = upload(&s, "c.env.txt", &[CONFIRM], SECRET.as_bytes().to_vec()).await;
    assert_eq!(status, CREATED);
    let (status, _, _) = upload(&s, "pic.png", &[], vec![0x89, b'P', b'N', b'G', 0, 1, 2]).await;
    assert_eq!(status, CREATED);
}

#[tokio::test]
async fn a_reader_follows_changes_from_a_bookmark_or_a_date() {
    let s = setup("updates").await;
    let updates = format!("{}/updates", s.base());

    // A bookmark or a date is needed.
    let (status, _) = s.api.get(&updates, &s.reader).await;
    assert_eq!(status, BAD_REQUEST);

    let a = s.create("a.md", "one").await;
    let b = s.create("b.md", "two").await;
    let secret = s.create("gone.md", "bye").await;
    let a_url = format!("{}/documents/{}", s.base(), a["id"].as_str().unwrap());
    let (status, _) = s
        .send(
            Method::PATCH,
            &format!("{a_url}/tags"),
            &[],
            json!({ "add": ["x"], "reason": "tagging" }),
        )
        .await;
    assert_eq!(status, OK);
    let (_, _, _) = s
        .api
        .request(
            Method::DELETE,
            &format!("{}/documents/{}", s.base(), b["id"].as_str().unwrap()),
            &s.writer,
            &[("If-Match", &quoted(&b["version"]))],
            None,
        )
        .await;

    let (status, all) = s.api.get(&format!("{updates}?after=0"), &s.reader).await;
    assert_eq!(status, OK, "{all}");
    let kinds: Vec<&str> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["create", "create", "create", "tags", "delete"]);
    assert_eq!(all["items"][3]["reason"], "tagging");
    assert_eq!(all["items"][3]["actor"], all["items"][0]["actor"]);
    assert_eq!(all["more"], false);
    assert!(
        all["items"][0].get("commit").is_none(),
        "no commit IDs for readers"
    );
    let bookmark = all["bookmark"].as_i64().unwrap();
    assert_eq!(bookmark, all["items"][4]["seq"]);

    // Nothing new: the bookmark stays; then one change moves it on.
    let (_, none) = s
        .api
        .get(&format!("{updates}?after={bookmark}"), &s.reader)
        .await;
    assert!(none["items"].as_array().unwrap().is_empty());
    assert_eq!(none["bookmark"], bookmark);
    s.create("c.md", "three").await;
    let (_, next) = s
        .api
        .get(&format!("{updates}?after={bookmark}"), &s.reader)
        .await;
    assert_eq!(next["items"].as_array().unwrap().len(), 1);
    assert!(next["bookmark"].as_i64().unwrap() > bookmark);

    // Newest first, with no bookmark or date needed (F100).
    let (status, latest) = s
        .api
        .get(&format!("{updates}?order=newest&limit=2"), &s.reader)
        .await;
    assert_eq!(status, OK, "{latest}");
    assert_eq!(latest["items"][0]["title"], "c.md");
    assert_eq!(latest["items"][1]["kind"], "delete");
    assert_eq!(latest["bookmark"], latest["items"][0]["seq"]);
    assert_eq!(latest["more"], true);
    let (status, _) = s
        .api
        .get(&format!("{updates}?order=sideways&after=0"), &s.reader)
        .await;
    assert_eq!(status, BAD_REQUEST);

    // One document, a date, and paging.
    let (_, one) = s
        .api
        .get(
            &format!("{updates}?after=0&document={}", a["id"].as_str().unwrap()),
            &s.reader,
        )
        .await;
    assert_eq!(one["items"].as_array().unwrap().len(), 2);
    let (_, today) = s
        .api
        .get(&format!("{updates}?since=2000-01-01"), &s.reader)
        .await;
    assert_eq!(today["items"].as_array().unwrap().len(), 6);
    let (_, future) = s
        .api
        .get(&format!("{updates}?since=2999-01-01"), &s.reader)
        .await;
    assert!(future["items"].as_array().unwrap().is_empty());
    assert!(
        future["bookmark"].as_i64().unwrap() >= bookmark,
        "starts from the latest change"
    );
    let (_, page) = s
        .api
        .get(&format!("{updates}?after=0&limit=2"), &s.reader)
        .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["more"], true);
    for bad in [
        "after=x",
        "since=yesterday",
        "after=0&limit=0",
        "after=0&limit=201",
        "after=0&colour=red",
        "after=0&document=nope",
    ] {
        let (status, _) = s.api.get(&format!("{updates}?{bad}"), &s.reader).await;
        assert!(
            status == BAD_REQUEST || status == NOT_FOUND,
            "{bad}: {status}"
        );
    }

    // A document removed for good is not in the list at all.
    let (status, _) = s
        .api
        .delete(
            &format!(
                "{}/documents/{}/permanent",
                s.base(),
                secret["id"].as_str().unwrap()
            ),
            &s.admin,
        )
        .await;
    assert!(status.is_success(), "{status}");
    let (_, after) = s
        .api
        .get(&format!("{updates}?after=0&limit=200"), &s.reader)
        .await;
    assert!(
        !after.to_string().contains(secret["id"].as_str().unwrap()),
        "{after}"
    );

    // Someone with no role in the domain finds nothing there.
    let outsider = s.api.realm.user("outsider", "o@example.com");
    let (status, _) = s.api.get(&format!("{updates}?after=0"), &outsider).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn a_markdown_document_lists_its_sections() {
    let s = setup("outline").await;
    let doc = s
        .create(
            "plan.md",
            "# Plan\n\nIntro\n\n## Steps\n\n```\n# not a heading\n```\n\n## Steps\n\n### A/B\n",
        )
        .await;
    let url = format!(
        "{}/documents/{}/outline",
        s.base(),
        doc["id"].as_str().unwrap()
    );
    let (status, outline) = s.api.get(&url, &s.reader).await;
    assert_eq!(status, OK, "{outline}");
    let paths: Vec<&str> = outline
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["Plan", "Plan/Steps", "Plan/Steps[2]", "Plan/Steps[2]/A-B"]
    );
    assert_eq!(outline[3]["heading"], "A/B");
    assert_eq!(outline[3]["level"], 3);

    let (status, _, _) = s
        .api
        .request(
            Method::POST,
            &format!("{}/documents", s.base()),
            &s.writer,
            &[],
            Some(json!({ "path": "d.json", "title": "d", "body": "{}" })),
        )
        .await;
    assert_eq!(status, CREATED);
    let (_, list) = s
        .api
        .get(&format!("{}/documents?prefix=d.json", s.base()), &s.reader)
        .await;
    let id = list["items"][0]["id"].as_str().unwrap();
    let (status, _) = s
        .api
        .get(&format!("{}/documents/{id}/outline", s.base()), &s.reader)
        .await;
    assert_eq!(status, BAD_REQUEST);
}
