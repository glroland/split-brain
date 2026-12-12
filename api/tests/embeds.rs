//! Images embedded in markdown pages are links: tracked, listed as backlinks
//! and rewritten when either side moves.

mod common;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3];

struct Setup {
    api: Api,
    domain: String,
    writer: String,
}

async fn setup() -> Setup {
    let api = Api::start("embeds").await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "w@example.com", "read-write").await;
    let writer = api.realm.user("writer", "w@example.com");
    Setup {
        api,
        domain,
        writer,
    }
}

impl Setup {
    fn base(&self) -> String {
        format!("/domains/{}", self.domain)
    }

    async fn page(&self, path: &str, body: &str) -> Value {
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

    async fn image(&self, path: &str) -> Value {
        let (status, _, bytes) = self
            .api
            .raw(
                Method::POST,
                &format!("{}/files?path={path}", self.base()),
                &self.writer,
                &[],
                Some(PNG.to_vec()),
            )
            .await;
        assert_eq!(status, CREATED, "{}", String::from_utf8_lossy(&bytes));
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn mv(&self, doc: &Value, to: &str) -> Value {
        let (status, _, moved) = self
            .api
            .request(
                Method::POST,
                &format!(
                    "{}/documents/{}/move",
                    self.base(),
                    doc["id"].as_str().unwrap()
                ),
                &self.writer,
                &[(
                    "If-Match",
                    &format!("\"{}\"", doc["version"].as_str().unwrap()),
                )],
                Some(json!({ "path": to })),
            )
            .await;
        assert_eq!(status, OK, "{moved}");
        moved
    }

    async fn body(&self, doc: &Value) -> String {
        let (_, current) = self
            .api
            .get(
                &format!("{}/documents/{}", self.base(), doc["id"].as_str().unwrap()),
                &self.writer,
            )
            .await;
        current["body"].as_str().unwrap().to_string()
    }
}

#[tokio::test]
async fn moving_an_image_fixes_the_pages_that_embed_it_in_the_same_commit() {
    let s = setup().await;
    let image = s.image("photos/plan.png").await;
    let page = s
        .page(
            "notes/house.md",
            "# House\n\n![The plan](../photos/plan.png \"Plan\")\n\n`![code](../photos/plan.png)`\n",
        )
        .await;
    let other = s
        .page(
            "top.md",
            "![again](photos/plan.png) and ![web](https://x.example/a.png)\n",
        )
        .await;

    // The image knows which pages use it.
    let (status, users) = s
        .api
        .get(
            &format!(
                "{}/documents/{}/backlinks",
                s.base(),
                image["id"].as_str().unwrap()
            ),
            &s.writer,
        )
        .await;
    assert_eq!(status, OK);
    let paths: Vec<&str> = users
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["notes/house.md", "top.md"]);

    let commits = s.commits();
    let moved = s.mv(&image, "archive/2026/floor.png").await;
    assert_eq!(moved["path"], "archive/2026/floor.png");
    assert_eq!(moved["links_rewritten"], 2);
    assert_eq!(
        s.commits(),
        commits + 1,
        "one commit for the file and the pages"
    );
    assert_eq!(
        s.body(&page).await,
        "# House\n\n![The plan](../archive/2026/floor.png \"Plan\")\n\n`![code](../photos/plan.png)`\n"
    );
    assert_eq!(
        s.body(&other).await,
        "![again](archive/2026/floor.png) and ![web](https://x.example/a.png)\n"
    );

    // The index follows, and the file is still the same bytes.
    let (_, users) = s
        .api
        .get(
            &format!(
                "{}/documents/{}/backlinks",
                s.base(),
                image["id"].as_str().unwrap()
            ),
            &s.writer,
        )
        .await;
    assert_eq!(users.as_array().unwrap().len(), 2);
    let (status, _, bytes) = s
        .api
        .raw(
            Method::GET,
            &format!(
                "{}/documents/{}/content",
                s.base(),
                image["id"].as_str().unwrap()
            ),
            &s.writer,
            &[],
            None,
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(bytes, PNG);
}

#[tokio::test]
async fn moving_a_page_keeps_its_images_pointing_at_the_same_files() {
    let s = setup().await;
    s.image("photos/plan.png").await;
    let page = s
        .page(
            "notes/house.md",
            "![plan](../photos/plan.png) [top](../top.md)\n",
        )
        .await;
    let moved = s.mv(&page, "notes/2026/house.md").await;
    assert_eq!(moved["links_rewritten"], 2);
    assert_eq!(
        s.body(&page).await,
        "![plan](../../photos/plan.png) [top](../../top.md)\n"
    );
}

#[tokio::test]
async fn a_reference_to_an_image_that_does_not_exist_yet_works_once_it_does() {
    let s = setup().await;
    s.page("a.md", "![later](pics/later.png)\n").await;
    let image = s.image("pics/later.png").await;
    let (_, users) = s
        .api
        .get(
            &format!(
                "{}/documents/{}/backlinks",
                s.base(),
                image["id"].as_str().unwrap()
            ),
            &s.writer,
        )
        .await;
    assert_eq!(users[0]["path"], "a.md");
}

impl Setup {
    fn commits(&self) -> usize {
        let repo =
            git2::Repository::open(self.api.dir.join("domains").join(&self.domain).join("repo"))
                .unwrap();
        let mut walk = repo.revwalk().unwrap();
        walk.push_head().unwrap();
        walk.count()
    }
}

#[tokio::test]
async fn a_plain_link_to_a_file_of_any_type_is_tracked_and_follows_a_move() {
    let s = setup().await;
    let file = s.image("docs/plan.png").await;
    let page = s
        .page(
            "a.md",
            "See [the plan](docs/plan.png) and [web](https://x.example/p.png).\n",
        )
        .await;
    let (_, users) = s
        .api
        .get(
            &format!(
                "{}/documents/{}/backlinks",
                s.base(),
                file["id"].as_str().unwrap()
            ),
            &s.writer,
        )
        .await;
    assert_eq!(users[0]["path"], "a.md");

    let moved = s.mv(&file, "archive/plan.png").await;
    assert_eq!(moved["links_rewritten"], 1);
    assert_eq!(
        s.body(&page).await,
        "See [the plan](archive/plan.png) and [web](https://x.example/p.png).\n"
    );
}
