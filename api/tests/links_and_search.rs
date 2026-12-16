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

    fn one(&self, doc: &Value) -> String {
        format!("{}/{}", self.docs(), doc["id"].as_str().unwrap())
    }

    async fn create(&self, path: &str, title: &str, body: &str, tags: &[&str]) -> Value {
        let (status, doc) = self
            .api
            .post(
                &self.docs(),
                &self.writer,
                json!({ "path": path, "title": title, "body": body, "tags": tags }),
            )
            .await;
        assert_eq!(status, CREATED, "{doc}");
        doc
    }

    async fn read(&self, doc: &Value) -> Value {
        let (status, doc) = self.api.get(&self.one(doc), &self.reader).await;
        assert_eq!(status, OK, "{doc}");
        doc
    }

    async fn search(&self, query: &str) -> Vec<String> {
        let (status, page) = self
            .api
            .get(
                &format!("/domains/{}/search?{query}", self.domain),
                &self.reader,
            )
            .await;
        assert_eq!(status, OK, "{query}: {page}");
        titles(&page)
    }

    async fn put(&self, url: &str, tag: &str, body: Value) -> (StatusCode, Value) {
        let tag = format!("\"{tag}\"");
        let (status, _, body) = self
            .api
            .request(
                Method::PUT,
                url,
                &self.writer,
                &[("If-Match", &tag)],
                Some(body),
            )
            .await;
        (status, body)
    }

    fn repo(&self) -> git2::Repository {
        git2::Repository::open(self.api.dir.join("domains").join(&self.domain).join("repo"))
            .unwrap()
    }

    fn commits(&self) -> usize {
        let repo = self.repo();
        let mut walk = repo.revwalk().unwrap();
        walk.push_head().unwrap();
        walk.count()
    }

    fn file(&self, path: &str) -> String {
        std::fs::read_to_string(
            self.api
                .dir
                .join("domains")
                .join(&self.domain)
                .join("repo")
                .join(path),
        )
        .unwrap()
    }
}

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_string())
        .collect()
}

const PLAN: &str = "Intro\n\n# Plan\nplan text\n## Steps\nstep one\n## Notes\nfirst\n## Notes\nsecond\n# Other\nlast\n";

#[tokio::test]
async fn a_section_is_read_and_replaced_without_touching_the_rest() {
    let s = setup("sections").await;
    let doc = s.create("plan.md", "Plan", PLAN, &[]).await;
    let one = s.one(&doc);

    let (status, section) = s
        .api
        .get(&format!("{one}/sections/Plan/Steps"), &s.reader)
        .await;
    assert_eq!(status, OK, "{section}");
    assert_eq!(section["heading"], "Steps");
    assert_eq!(section["level"], 2);
    assert_eq!(section["content"], "## Steps\nstep one\n");
    assert_eq!(section["version"], doc["version"]);
    // A repeated heading gets a number; a section includes its subsections.
    let (_, second) = s
        .api
        .get(&format!("{one}/sections/Plan/Notes%5B2%5D"), &s.reader)
        .await;
    assert_eq!(second["content"], "## Notes\nsecond\n");
    let (_, whole) = s.api.get(&format!("{one}/sections/Plan"), &s.reader).await;
    assert!(
        whole["content"]
            .as_str()
            .unwrap()
            .contains("## Notes\nsecond\n")
    );
    assert!(!whole["content"].as_str().unwrap().contains("# Other"));
    for missing in ["Nope", "Plan/Nope", "Plan/Notes%5B3%5D"] {
        assert_eq!(
            s.api
                .get(&format!("{one}/sections/{missing}"), &s.reader)
                .await
                .0,
            NOT_FOUND
        );
    }

    // Replacing one section changes only that text.
    let commits = s.commits();
    let tag = doc["version"].as_str().unwrap();
    let (status, saved) = s
        .put(
            &format!("{one}/sections/Plan/Steps"),
            tag,
            json!({ "content": "## Steps\nstep one\nstep two", "reason": "more steps" }),
        )
        .await;
    assert_eq!(status, OK, "{saved}");
    assert_eq!(
        saved["body"],
        PLAN.replace("step one\n", "step one\nstep two\n")
    );
    assert_eq!(saved["merged"], false);
    assert_eq!(s.commits(), commits + 1);

    // A stale save of another section merges; one of the same section does not.
    let (status, merged) = s
        .put(
            &format!("{one}/sections/Other"),
            tag,
            json!({ "content": "# Other\nlast, edited\n" }),
        )
        .await;
    assert_eq!(status, OK, "{merged}");
    assert_eq!(merged["merged"], true);
    assert!(merged["body"].as_str().unwrap().contains("step two"));
    assert!(merged["body"].as_str().unwrap().ends_with("last, edited\n"));
    let (status, conflict) = s
        .put(
            &format!("{one}/sections/Plan/Steps"),
            tag,
            json!({ "content": "## Steps\ndifferent\n" }),
        )
        .await;
    assert_eq!(status, CONFLICT, "{conflict}");

    // Removing a section, and the rules about who may.
    let current = s.read(&doc).await;
    let (status, removed) = s
        .put(
            &format!("{one}/sections/Plan/Notes%5B2%5D"),
            current["version"].as_str().unwrap(),
            json!({ "content": "" }),
        )
        .await;
    assert_eq!(status, OK, "{removed}");
    assert!(!removed["body"].as_str().unwrap().contains("second"));
    let tag = format!("\"{}\"", removed["version"].as_str().unwrap());
    let (status, _, _) = s
        .api
        .request(
            Method::PUT,
            &format!("{one}/sections/Other"),
            &s.reader,
            &[("If-Match", &tag)],
            Some(json!({ "content": "x" })),
        )
        .await;
    assert_eq!(status, FORBIDDEN);
    let (status, _, _) = s
        .api
        .request(
            Method::PUT,
            &format!("{one}/sections/Other"),
            &s.writer,
            &[],
            Some(json!({ "content": "x" })),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    let (status, _) = s
        .put(
            &format!("{one}/sections/Missing"),
            removed["version"].as_str().unwrap(),
            json!({ "content": "x" }),
        )
        .await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test]
async fn moving_a_document_rewrites_the_links_to_it_in_the_same_commit() {
    let s = setup("move-links").await;
    let target = s
        .create(
            "inbox/target.md",
            "Target",
            "I link to [a](../a.md#top).\n",
            &[],
        )
        .await;
    let a = s
        .create(
            "a.md",
            "A",
            "See [the target](inbox/target.md#part) and [web](https://example.com/inbox/target.md).\n\
             ```\n[in code](inbox/target.md)\n```\nAnd `[inline](inbox/target.md)`.\n",
            &[],
        )
        .await;
    let c = s
        .create(
            "deep/er/c.md",
            "C",
            "Back to [target](../../inbox/target.md).\n",
            &[],
        )
        .await;
    let bystander = s.create("b.md", "B", "Nothing [here](a.md).\n", &[]).await;

    // Backlinks come from the index.
    let backlinks = format!("{}/backlinks", s.one(&target));
    let (status, found) = s.api.get(&backlinks, &s.reader).await;
    assert_eq!(status, OK);
    let paths: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["a.md", "deep/er/c.md"]);
    assert_eq!(
        s.api
            .get(&format!("{}/backlinks", s.one(&a)), &s.reader)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        2 // the target and the bystander
    );

    let commits = s.commits();
    let tag = format!("\"{}\"", target["version"].as_str().unwrap());
    let (status, _, moved) = s
        .api
        .request(
            Method::POST,
            &format!("{}/move", s.one(&target)),
            &s.writer,
            &[("If-Match", &tag)],
            Some(json!({ "path": "projects/house/target.md", "reason": "file it" })),
        )
        .await;
    assert_eq!(status, OK, "{moved}");
    // One link in A, one in C, and the moved document's own link to A.
    assert_eq!(moved["links_rewritten"], 3);
    assert_eq!(s.commits(), commits + 1);

    // A: only the link changed, with its fragment kept; code and web links stay.
    let a_text = s.file("a.md");
    assert!(
        a_text.contains("[the target](projects/house/target.md#part)"),
        "{a_text}"
    );
    assert!(a_text.contains("[web](https://example.com/inbox/target.md)"));
    assert!(a_text.contains("```\n[in code](inbox/target.md)\n```"));
    assert!(a_text.contains("`[inline](inbox/target.md)`"));
    assert!(
        s.file("deep/er/c.md")
            .contains("[target](../../projects/house/target.md)")
    );
    assert!(
        s.file("projects/house/target.md")
            .contains("[a](../../a.md#top)")
    );
    assert_eq!(
        s.file("b.md"),
        format!("---\n{}", s.file("b.md").split_once("---\n").unwrap().1)
    );
    assert!(s.file("b.md").contains("Nothing [here](a.md)."));

    // The rewritten documents were edited by the mover, and show a new version.
    let a_now = s.read(&a).await;
    assert_ne!(a_now["version"], a["version"]);
    assert_eq!(a_now["updated_by"], "user:writer");
    assert_eq!(s.read(&bystander).await["version"], bystander["version"]);
    assert_eq!(
        s.read(&c).await["body"],
        "Back to [target](../../projects/house/target.md).\n"
    );

    // Backlinks follow the document to its new place.
    let (_, found) = s.api.get(&backlinks, &s.reader).await;
    assert_eq!(found.as_array().unwrap().len(), 2);
    let moved_doc = s.read(&target).await;
    assert_eq!(moved_doc["path"], "projects/house/target.md");

    // Moving it back restores the original links.
    let tag = moved["version"].as_str().unwrap();
    let (status, _, back) = s
        .api
        .request(
            Method::POST,
            &format!("{}/move", s.one(&target)),
            &s.writer,
            &[("If-Match", &format!("\"{tag}\""))],
            Some(json!({ "path": "inbox/target.md" })),
        )
        .await;
    assert_eq!(status, OK, "{back}");
    assert_eq!(back["links_rewritten"], 3);
    assert!(
        s.file("a.md")
            .contains("[the target](inbox/target.md#part)")
    );
    assert!(s.file("inbox/target.md").contains("[a](../a.md#top)"));
}

#[tokio::test]
async fn a_move_with_no_links_keeps_the_version_and_reports_none_rewritten() {
    let s = setup("move-plain").await;
    let doc = s.create("one.md", "One", "no links\n", &[]).await;
    let tag = format!("\"{}\"", doc["version"].as_str().unwrap());
    let (status, _, moved) = s
        .api
        .request(
            Method::POST,
            &format!("{}/move", s.one(&doc)),
            &s.writer,
            &[("If-Match", &tag)],
            Some(json!({ "path": "two.md" })),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(moved["links_rewritten"], 0);
    assert_eq!(moved["version"], doc["version"]);
}

#[tokio::test]
async fn words_are_found_with_their_filters() {
    let s = setup("search").await;
    s.create(
        "a.md",
        "Garden notes",
        "Planting tomatoes and running the hose.\n",
        &["garden", "home"],
    )
    .await;
    s.create(
        "b.md",
        "Kitchen",
        "Cooking with tomatoes.\n",
        &["home", "food"],
    )
    .await;
    let c = s
        .create("c.md", "Unrelated", "Nothing to see.\n", &["work"])
        .await;

    assert_eq!(s.search("q=tomatoes").await.len(), 2);
    // Words are stemmed, titles are searched, and every word must match.
    assert_eq!(s.search("q=run").await, ["Garden notes"]);
    assert_eq!(s.search("q=kitchen").await, ["Kitchen"]);
    assert_eq!(s.search("q=tomatoes+cooking").await, ["Kitchen"]);
    assert!(s.search("q=zebra").await.is_empty());
    // Search syntax is taken as plain words and never fails.
    for odd in [
        "%22",
        "AND",
        "tomatoes+OR",
        "*",
        "a%22b",
        "NEAR(",
        "title:x",
        "-x",
        "%28",
    ] {
        s.search(&format!("q={odd}")).await;
    }

    // Snippets show where the words are.
    let (_, page) = s
        .api
        .get(&format!("/domains/{}/search?q=hose", s.domain), &s.reader)
        .await;
    assert!(
        page["items"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("hose")
    );
    assert_eq!(page["items"][0]["path"], "a.md");

    // Tags: all by default, or any.
    assert_eq!(s.search("tag=home").await.len(), 2);
    assert_eq!(s.search("tag=home&tag=food").await, ["Kitchen"]);
    assert_eq!(s.search("tag=home&tag=food&match=all").await, ["Kitchen"]);
    assert_eq!(s.search("tag=garden&tag=work&match=any").await.len(), 2);
    assert!(s.search("tag=garden&tag=work").await.is_empty());
    assert_eq!(s.search("tag=Home&q=tomatoes&tag=FOOD").await, ["Kitchen"]);
    assert!(s.search("tag=nothing").await.is_empty());

    // Status, type and dates.
    assert!(s.search("status=verified").await.is_empty());
    let (status, _) = s.api.patch(&s.one(&c), &s.writer, json!({})).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let tag = c["version"].as_str().unwrap();
    let (status, _) = s
        .put(&s.one(&c), tag, json!({ "status": "verified" }))
        .await;
    assert_eq!(status, OK);
    assert_eq!(s.search("status=verified").await, ["Unrelated"]);
    // `exclude_status` leaves out one status; documents with none stay.
    assert_eq!(s.search("exclude_status=verified").await.len(), 2);
    assert_eq!(s.search("exclude_status=unreviewed").await.len(), 3);
    assert_eq!(s.search("type=markdown").await.len(), 3);
    assert!(s.search("type=image").await.is_empty());
    assert_eq!(
        s.search("updated_after=2000-01-01&updated_before=2999-01-01")
            .await
            .len(),
        3
    );
    assert!(s.search("updated_after=2999-01-01").await.is_empty());
    assert!(s.search("updated_before=2000-01-01").await.is_empty());

    // Bad filters are refused.
    for bad in [
        "match=some",
        "status=great",
        "exclude_status=great",
        "updated_after=yesterday",
        "limit=0",
        "limit=201",
        "cursor=x",
        "colour=red",
        "q=a%00",
    ] {
        let (status, _) = s
            .api
            .get(&format!("/domains/{}/search?{bad}", s.domain), &s.reader)
            .await;
        assert_eq!(status, BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn search_follows_edits_moves_and_deletes_and_is_paged() {
    let s = setup("search-follow").await;
    let a = s.create("a.md", "Alpha", "apple\n", &["fruit"]).await;
    s.create("b.md", "Beta", "apple\n", &["fruit"]).await;
    s.create("c.md", "Gamma", "apple\n", &["fruit"]).await;
    assert_eq!(s.search("q=apple").await.len(), 3);

    // An edit replaces what was indexed.
    let (_, edited) = s
        .put(
            &s.one(&a),
            a["version"].as_str().unwrap(),
            json!({ "body": "banana\n", "tags": ["yellow"] }),
        )
        .await;
    assert_eq!(s.search("q=apple").await.len(), 2);
    assert_eq!(s.search("q=banana").await, ["Alpha"]);
    assert_eq!(s.search("tag=yellow").await, ["Alpha"]);
    assert_eq!(s.search("tag=fruit").await.len(), 2);

    // A move keeps it findable at the new path.
    let tag = format!("\"{}\"", edited["version"].as_str().unwrap());
    s.api
        .request(
            Method::POST,
            &format!("{}/move", s.one(&a)),
            &s.writer,
            &[("If-Match", &tag)],
            Some(json!({ "path": "moved/a.md" })),
        )
        .await;
    let (_, page) = s
        .api
        .get(&format!("/domains/{}/search?q=banana", s.domain), &s.reader)
        .await;
    assert_eq!(page["items"][0]["path"], "moved/a.md");

    // A deleted document is gone from search and from tag counts.
    let (_, current) = s.api.get(&s.one(&a), &s.reader).await;
    let tag = format!("\"{}\"", current["version"].as_str().unwrap());
    let (status, _, _) = s
        .api
        .request(
            Method::DELETE,
            &s.one(&a),
            &s.writer,
            &[("If-Match", &tag)],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(s.search("q=banana").await.is_empty());
    assert!(s.search("tag=yellow").await.is_empty());

    // Pages continue where the last one stopped.
    let (_, first) = s
        .api
        .get(
            &format!("/domains/{}/search?tag=fruit&limit=1", s.domain),
            &s.reader,
        )
        .await;
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    let cursor = first["next"].as_str().unwrap();
    let (_, second) = s
        .api
        .get(
            &format!(
                "/domains/{}/search?tag=fruit&limit=1&cursor={cursor}",
                s.domain
            ),
            &s.reader,
        )
        .await;
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert_ne!(first["items"][0]["id"], second["items"][0]["id"]);
    let (_, last) = s
        .api
        .get(
            &format!(
                "/domains/{}/search?tag=fruit&limit=1&cursor={}",
                s.domain,
                second["next"].as_str().unwrap()
            ),
            &s.reader,
        )
        .await;
    assert!(last["items"].as_array().unwrap().is_empty());
    assert_eq!(last["next"], Value::Null);
}

#[tokio::test]
async fn search_stays_inside_its_domain_and_its_roles() {
    let s = setup("search-isolation").await;
    s.create("a.md", "Secret plans", "needle\n", &["private"])
        .await;
    let other = s.api.domain("Personal").await;
    s.api.grant(&other, "w@example.com", "admin").await;
    let (status, _) = s
        .api
        .post(
            &format!("/domains/{other}/documents"),
            &s.writer,
            json!({ "path": "a.md", "title": "Other", "body": "haystack", "tags": ["shared-name"] }),
        )
        .await;
    assert_eq!(status, CREATED);

    // The other domain neither finds the needle nor lists the tag.
    let (_, page) = s
        .api
        .get(&format!("/domains/{other}/search?q=needle"), &s.writer)
        .await;
    assert!(page["items"].as_array().unwrap().is_empty());
    let (_, tags) = s
        .api
        .get(&format!("/domains/{other}/tags"), &s.writer)
        .await;
    let names: Vec<&str> = tags["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tag"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["shared-name"]);

    // No role is no domain; a system admin without a role sees nothing.
    let stranger = s.api.realm.user("stranger", "s@example.com");
    s.api.drop_creator_role(&s.domain).await;
    let admin = s.api.realm.system_admin();
    for url in [
        format!("/domains/{}/search?q=needle", s.domain),
        format!("/domains/{}/tags", s.domain),
    ] {
        assert_eq!(s.api.get(&url, &stranger).await.0, NOT_FOUND);
        assert_eq!(s.api.get(&url, &admin).await.0, FORBIDDEN);
        assert_eq!(s.api.get(&url, &s.reader).await.0, OK);
    }
    s.api.register_agent("bot").await;
    s.api.grant_agent(&s.domain, "bot", "read").await;
    let (status, page) = s
        .api
        .get(
            &format!("/domains/{}/search?q=needle", s.domain),
            &s.api.realm.agent("bot"),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);

    // An archived domain is left out of search, and still reads.
    let (status, _) = s
        .api
        .patch(
            &format!("/domains/{}", s.domain),
            &admin,
            json!({ "archived": true }),
        )
        .await;
    assert_eq!(status, OK);
    for url in [
        format!("/domains/{}/search?q=needle", s.domain),
        format!("/domains/{}/tags", s.domain),
    ] {
        assert_eq!(s.api.get(&url, &s.reader).await.0, CONFLICT);
    }
    assert_eq!(s.api.get(&s.docs(), &s.reader).await.0, OK);
}

#[tokio::test]
async fn tags_are_counted_per_domain_and_changed_without_rewriting_the_document() {
    let s = setup("tags").await;
    let a = s.create("a.md", "A", "", &["AI Agents", "work"]).await;
    s.create("b.md", "B", "", &["ai-agents"]).await;
    s.create("c.md", "C", "", &["archive", "arch"]).await;
    let tags_url = format!("/domains/{}/tags", s.domain);

    let (_, all) = s.api.get(&tags_url, &s.reader).await;
    assert_eq!(
        all["items"],
        json!([
            { "tag": "ai-agents", "count": 2 },
            { "tag": "arch", "count": 1 },
            { "tag": "archive", "count": 1 },
            { "tag": "work", "count": 1 },
        ])
    );
    let (_, prefixed) = s.api.get(&format!("{tags_url}?prefix=AR"), &s.reader).await;
    assert_eq!(prefixed["items"].as_array().unwrap().len(), 2);
    let (_, none) = s
        .api
        .get(&format!("{tags_url}?prefix=zzz"), &s.reader)
        .await;
    assert!(none["items"].as_array().unwrap().is_empty());
    // Pages.
    let (_, first) = s.api.get(&format!("{tags_url}?limit=3"), &s.reader).await;
    assert_eq!(first["next"], "archive");
    let (_, rest) = s
        .api
        .get(&format!("{tags_url}?limit=3&cursor=archive"), &s.reader)
        .await;
    assert_eq!(rest["items"], json!([{ "tag": "work", "count": 1 }]));
    assert_eq!(
        s.api.get(&format!("{tags_url}?limit=0"), &s.reader).await.0,
        BAD_REQUEST
    );

    // Adding and removing tags is an ordinary commit on the current version.
    let patch = format!("{}/tags", s.one(&a));
    let commits = s.commits();
    let (status, changed) = s
        .api
        .patch(
            &patch,
            &s.writer,
            json!({ "add": ["New Tag", "work"], "remove": ["AI agents"], "reason": "tidy" }),
        )
        .await;
    assert_eq!(status, OK, "{changed}");
    assert_eq!(changed["tags"], json!(["work", "new-tag"]));
    assert_eq!(changed["updated_by"], "user:writer");
    assert_eq!(s.commits(), commits + 1);
    let repo = s.repo();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let message = head.message().unwrap().to_string();
    assert!(
        message.starts_with("tags: A\n") && message.contains("Reason: tidy"),
        "{message}"
    );
    assert_eq!(s.search("tag=new-tag").await, ["A"]);
    assert_eq!(s.search("tag=ai-agents").await, ["B"]);

    // Nothing to change means no commit; readers may not change tags.
    let (status, same) = s
        .api
        .patch(
            &patch,
            &s.writer,
            json!({ "add": ["work"], "remove": ["absent"] }),
        )
        .await;
    assert_eq!(status, OK);
    assert_eq!(same["version"], changed["version"]);
    assert_eq!(s.commits(), commits + 1);
    assert_eq!(
        s.api
            .patch(&patch, &s.reader, json!({ "add": ["x"] }))
            .await
            .0,
        FORBIDDEN
    );
    assert_eq!(
        s.api
            .patch(&patch, &s.writer, json!({ "add": [""] }))
            .await
            .0,
        BAD_REQUEST
    );
    assert_eq!(
        s.api
            .patch(&patch, &s.writer, json!({ "colour": "red" }))
            .await
            .0,
        BAD_REQUEST
    );

    // A tag is counted only while a document uses it.
    let (_, counts) = s.api.get(&tags_url, &s.reader).await;
    let names: Vec<&str> = counts["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tag"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ai-agents", "arch", "archive", "new-tag", "work"]);
    let (_, current) = s.api.get(&s.one(&a), &s.reader).await;
    let tag = format!("\"{}\"", current["version"].as_str().unwrap());
    s.api
        .request(
            Method::DELETE,
            &s.one(&a),
            &s.writer,
            &[("If-Match", &tag)],
            None,
        )
        .await;
    let (_, counts) = s.api.get(&tags_url, &s.reader).await;
    let names: Vec<&str> = counts["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tag"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ai-agents", "arch", "archive"]);
}

/// Everything the index answers, for comparing before and after a rebuild.
async fn snapshot(s: &Setup, token: &str, doc: &Value) -> Value {
    let d = &s.domain;
    let paths = [
        format!("/domains/{d}/search?q=apple"),
        format!("/domains/{d}/tags"),
        format!("/domains/{d}/search?tag=fruit&tag=red&match=any"),
        format!("{}/backlinks", s.one(doc)),
        format!("/domains/{d}/folders"),
    ];
    let mut answers = Vec::new();
    for path in paths {
        answers.push(s.api.get(&path, token).await.1);
    }
    Value::Array(answers)
}

#[tokio::test]
async fn deleting_the_index_loses_nothing() {
    let s = setup("rebuild").await;
    let target = s.create("t.md", "Target", "apple\n", &["fruit"]).await;
    s.create(
        "n/a.md",
        "Apple link",
        "apple [t](../t.md)\n",
        &["fruit", "red"],
    )
    .await;
    s.create("b.md", "Other", "pear\n", &[]).await;
    let token = s.reader.clone();
    let before = snapshot(&s, &token, &target).await;
    assert_eq!(before[0]["items"].as_array().unwrap().len(), 2);
    assert_eq!(before[3].as_array().unwrap().len(), 1);

    let (domain, dir_of) = (s.domain.clone(), s.api.dir.join("domains").join(&s.domain));
    let (writer, reader) = (s.writer.clone(), s.reader.clone());
    let (realm, dir) = s.api.stop();
    std::fs::remove_file(dir_of.join("index.db")).unwrap();
    let api = Api::start_in(realm, dir).await;
    let s = Setup {
        api,
        domain,
        writer,
        reader,
    };
    assert_eq!(snapshot(&s, &token, &target).await, before);
}

#[tokio::test]
async fn an_index_from_step_three_is_upgraded_and_filled() {
    let s = setup("index-upgrade").await;
    let doc = s.create("a.md", "Apple", "apple pie\n", &["fruit"]).await;
    let index_path = s.api.dir.join("domains").join(&s.domain).join("index.db");
    let (domain, writer, reader) = (s.domain.clone(), s.writer.clone(), s.reader.clone());
    let (realm, dir) = s.api.stop();

    // Back to what step 3 left: only the documents table, at version 1.
    let db = rusqlite::Connection::open(&index_path).unwrap();
    db.execute_batch(
        "DROP TABLE search; DROP TABLE tags; DROP TABLE links; DROP TABLE folders; PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(db);

    let api = Api::start_in(realm, dir).await;
    let s = Setup {
        api,
        domain,
        writer,
        reader,
    };
    assert_eq!(s.search("q=pie").await, ["Apple"]);
    assert_eq!(s.search("tag=fruit").await, ["Apple"]);
    assert_eq!(s.read(&doc).await["title"], "Apple");
}
