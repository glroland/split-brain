mod common;

use std::path::PathBuf;

use common::Api;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const NOT_FOUND: StatusCode = StatusCode::NOT_FOUND;
const BAD_REQUEST: StatusCode = StatusCode::BAD_REQUEST;

struct Setup {
    api: Api,
    domain: String,
    writer: String,
    other_writer: String,
    reader: String,
    admin: String,
}

async fn setup(name: &str) -> Setup {
    let api = Api::start(name).await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "w@example.com", "read-write").await;
    api.grant(&domain, "w2@example.com", "read-write").await;
    api.grant(&domain, "r@example.com", "read").await;
    api.grant(&domain, "a@example.com", "admin").await;
    let writer = api.realm.user("writer", "w@example.com");
    let other_writer = api.realm.user("writer-two", "w2@example.com");
    let reader = api.realm.user("reader", "r@example.com");
    let admin = api.realm.user("admin", "a@example.com");
    Setup {
        api,
        domain,
        writer,
        other_writer,
        reader,
        admin,
    }
}

impl Setup {
    fn base(&self) -> String {
        format!("/domains/{}", self.domain)
    }

    fn doc(&self, id: &str) -> String {
        format!("{}/documents/{id}", self.base())
    }

    fn domain_dir(&self) -> PathBuf {
        self.api.dir.join("domains").join(&self.domain)
    }

    fn repo(&self) -> git2::Repository {
        git2::Repository::open(self.domain_dir().join("repo")).unwrap()
    }

    async fn create(&self, path: &str, title: &str, body: &str) -> Value {
        let (status, doc) = self
            .api
            .post(
                &format!("{}/documents", self.base()),
                &self.writer,
                json!({ "path": path, "title": title, "body": body, "reason": "a private reason" }),
            )
            .await;
        assert_eq!(status, CREATED, "{doc}");
        doc
    }

    async fn edit(&self, token: &str, doc: &Value, change: Value) -> Value {
        let tag = format!("\"{}\"", doc["version"].as_str().unwrap());
        let (status, _, body) = self
            .api
            .request(
                Method::PUT,
                &self.doc(doc["id"].as_str().unwrap()),
                token,
                &[("If-Match", &tag)],
                Some(change),
            )
            .await;
        assert_eq!(status, OK, "{body}");
        body
    }

    async fn delete(&self, doc: &Value) {
        let tag = format!("\"{}\"", doc["version"].as_str().unwrap());
        let (status, _, body) = self
            .api
            .request(
                Method::DELETE,
                &self.doc(doc["id"].as_str().unwrap()),
                &self.writer,
                &[("If-Match", &tag)],
                None,
            )
            .await;
        assert_eq!(status, NO_CONTENT, "{body}");
    }

    async fn move_to(&self, doc: &Value, path: &str) -> Value {
        let tag = format!("\"{}\"", doc["version"].as_str().unwrap());
        let (status, _, body) = self
            .api
            .request(
                Method::POST,
                &format!("{}/move", self.doc(doc["id"].as_str().unwrap())),
                &self.writer,
                &[("If-Match", &tag)],
                Some(json!({ "path": path })),
            )
            .await;
        assert_eq!(status, OK, "{body}");
        body
    }

    async fn revisions(&self, doc: &Value, query: &str) -> Value {
        let (status, body) = self
            .api
            .get(
                &format!("{}/revisions{query}", self.doc(doc["id"].as_str().unwrap())),
                &self.reader,
            )
            .await;
        assert_eq!(status, OK, "{body}");
        body
    }

    async fn restore(&self, token: &str, id: &str, body: Value) -> (StatusCode, Value) {
        self.api
            .post(&format!("{}/restore", self.doc(id)), token, body)
            .await
    }

    async fn remove(&self, token: &str, id: &str) -> (StatusCode, Value) {
        self.api
            .delete(&format!("{}/permanent", self.doc(id)), token)
            .await
    }

    async fn changes(&self, query: &str) -> Value {
        let (status, body) = self
            .api
            .get(&format!("{}/changes{query}", self.base()), &self.admin)
            .await;
        assert_eq!(status, OK, "{body}");
        body
    }
}

fn items(page: &Value) -> &Vec<Value> {
    page["items"].as_array().unwrap()
}

// ----- history -----

#[tokio::test]
async fn only_a_domain_admin_is_told_an_authors_email() {
    let s = setup("hist-email").await;
    let created = s.create("a.md", "Alpha", "one\n").await;
    let url = format!("{}/revisions", s.doc(created["id"].as_str().unwrap()));

    let (status, page) = s.api.get(&url, &s.admin).await;
    assert_eq!(status, OK, "{page}");
    assert_eq!(items(&page)[0]["author_email"], "w@example.com");

    for token in [&s.writer, &s.reader] {
        let (status, page) = s.api.get(&url, token).await;
        assert_eq!(status, OK, "{page}");
        assert!(items(&page)[0].get("author_email").is_none(), "{page}");
    }
}

#[tokio::test]
async fn saves_by_one_author_in_quick_succession_form_one_group_with_diffs() {
    let s = setup("hist-group").await;
    let created = s.create("a.md", "Alpha", "one\ntwo\nthree\n").await;
    let second = s
        .edit(&s.writer, &created, json!({ "body": "one\nTWO\nthree\n" }))
        .await;
    let third = s
        .edit(&s.writer, &second, json!({ "title": "Alpha two" }))
        .await;
    s.edit(
        &s.other_writer,
        &third,
        json!({ "body": "one\nTWO\nthree\nfour\n" }),
    )
    .await;

    let page = s.revisions(&created, "").await;
    let groups = items(&page);
    // The other person's save stands apart; the three before it are one group.
    assert_eq!(groups.len(), 2, "{page}");
    assert_eq!(groups[0]["author"], "user:writer-two");
    assert_eq!(groups[1]["author"], "user:writer");
    let revisions = groups[1]["revisions"].as_array().unwrap();
    assert_eq!(revisions.len(), 3);
    assert_eq!(
        revisions
            .iter()
            .map(|r| r["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["update", "update", "create"]
    );
    assert_eq!(revisions[2]["reason"], "a private reason");
    assert_eq!(revisions[0]["title"], "Alpha two");

    // Differences are unified diffs of the whole file, header included.
    let diff = revisions[1]["diff"].as_str().unwrap();
    assert!(diff.starts_with("diff --git a/a.md b/a.md\n"), "{diff}");
    assert!(
        diff.contains("\n-two\n") && diff.contains("\n+TWO\n"),
        "{diff}"
    );
    let title_diff = revisions[0]["diff"].as_str().unwrap();
    assert!(
        title_diff.contains("-title: Alpha\n") && title_diff.contains("+title: Alpha two\n"),
        "{title_diff}"
    );
    // A creation is a diff from an empty file.
    let creation = revisions[2]["diff"].as_str().unwrap();
    assert!(
        creation.contains("+id: ") && creation.contains("+one\n"),
        "{creation}"
    );
    // The group's own diff covers all three.
    let combined = groups[1]["diff"].as_str().unwrap();
    assert!(
        combined.contains("+TWO") && combined.contains("+title: Alpha two"),
        "{combined}"
    );
    assert!(combined.contains("+one"), "{combined}");
    assert_eq!(groups[0]["diff"], Value::Null);

    // The version tags are the ones saves returned, so they can be restored.
    assert_eq!(revisions[2]["version"], created["version"]);
    assert_eq!(revisions[2]["previous_version"], Value::Null);
    assert_eq!(revisions[1]["version"], second["version"]);
    assert_eq!(revisions[1]["previous_version"], created["version"]);
}

#[tokio::test]
async fn history_is_paged_by_group_with_a_cursor() {
    let s = setup("hist-page").await;
    let doc = s.create("a.md", "Alpha", "x\n").await;
    let doc = s
        .edit(&s.other_writer, &doc, json!({ "body": "y\n" }))
        .await;
    let doc = s.edit(&s.writer, &doc, json!({ "body": "z\n" })).await;
    let first = s.revisions(&doc, "?limit=1").await;
    assert_eq!(items(&first).len(), 1);
    assert_eq!(items(&first)[0]["author"], "user:writer");
    let cursor = first["next"].as_str().unwrap();
    let second = s
        .revisions(&doc, &format!("?limit=1&cursor={cursor}"))
        .await;
    assert_eq!(items(&second)[0]["author"], "user:writer-two");
    let cursor = second["next"].as_str().unwrap();
    let last = s
        .revisions(&doc, &format!("?limit=1&cursor={cursor}"))
        .await;
    assert_eq!(items(&last)[0]["revisions"][0]["kind"], "create");
    assert_eq!(last["next"], Value::Null);

    for bad in ["?limit=0", "?limit=101", "?cursor=nonsense", "?extra=1"] {
        let path = format!("{}/revisions{bad}", s.doc(doc["id"].as_str().unwrap()));
        assert_eq!(s.api.get(&path, &s.reader).await.0, BAD_REQUEST, "{bad}");
    }
    let path = format!(
        "{}/revisions?cursor={}",
        s.doc(doc["id"].as_str().unwrap()),
        "0".repeat(40)
    );
    assert_eq!(s.api.get(&path, &s.reader).await.0, BAD_REQUEST);
}

#[tokio::test]
async fn a_move_a_deletion_and_a_link_fix_each_stand_alone_in_the_history() {
    let s = setup("hist-kinds").await;
    let target = s.create("notes/target.md", "Target", "t\n").await;
    let linker = s
        .create("linker.md", "Linker", "See [target](notes/target.md).\n")
        .await;
    let moved = s.move_to(&target, "archive/target.md").await;
    assert_eq!(moved["links_rewritten"], 1);

    // The linking document was changed by the move, and its history says so.
    let page = s.revisions(&linker, "").await;
    let kinds: Vec<&str> = items(&page)
        .iter()
        .flat_map(|group| group["revisions"].as_array().unwrap())
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["links", "create"]);
    let fix = &items(&page)[0]["revisions"][0];
    assert!(
        fix["diff"]
            .as_str()
            .unwrap()
            .contains("+See [target](../archive/target.md)")
            || fix["diff"].as_str().unwrap().contains("archive/target.md"),
        "{fix}"
    );

    // The moved document's history follows it to the new path.
    s.delete(&moved).await;
    let page = s.revisions(&target, "").await;
    let revisions: Vec<&Value> = items(&page)
        .iter()
        .flat_map(|group| group["revisions"].as_array().unwrap())
        .collect();
    assert_eq!(
        revisions
            .iter()
            .map(|r| r["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["delete", "move", "create"]
    );
    assert_eq!(revisions[0]["path"], Value::Null);
    assert_eq!(revisions[0]["previous_path"], "archive/target.md");
    assert_eq!(revisions[1]["path"], "archive/target.md");
    assert_eq!(revisions[1]["previous_path"], "notes/target.md");
    assert_eq!(revisions[2]["path"], "notes/target.md");
    assert!(revisions[0]["diff"].as_str().unwrap().contains("-t\n"));
    // Nobody else's save was mistaken for this document's.
    assert!(revisions.iter().all(|r| r["title"] == "Target"));
}

#[tokio::test]
async fn reading_history_needs_read_access_and_hides_other_domains() {
    let s = setup("hist-access").await;
    let doc = s.create("a.md", "Alpha", "x\n").await;
    let path = format!("{}/revisions", s.doc(doc["id"].as_str().unwrap()));
    let stranger = s.api.realm.user("stranger", "s@example.com");
    assert_eq!(s.api.get(&path, &stranger).await.0, NOT_FOUND);
    assert_eq!(
        s.api.send(Method::GET, &path, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let unknown = format!("{}/revisions", s.doc(&uuid::Uuid::new_v4().to_string()));
    assert_eq!(s.api.get(&unknown, &s.reader).await.0, NOT_FOUND);
    assert_eq!(s.api.get(&path, &s.reader).await.0, OK);
}

// ----- the trash and restore -----

#[tokio::test]
async fn a_deleted_document_is_in_the_trash_and_comes_back_with_its_id() {
    let s = setup("restore-deleted").await;
    let doc = s.create("projects/plan.md", "Plan", "the plan\n").await;
    let id = doc["id"].as_str().unwrap();
    let doc = s.edit(&s.writer, &doc, json!({ "tags": ["house"] })).await;
    s.delete(&doc).await;

    let (status, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert_eq!(status, OK, "{trash}");
    assert_eq!(items(&trash).len(), 1);
    let (status, count) = s
        .api
        .get(&format!("{}/trash/count", s.base()), &s.reader)
        .await;
    assert_eq!((status, &count["count"]), (OK, &json!(1)), "{count}");
    let entry = &items(&trash)[0];
    assert_eq!(entry["id"], id);
    assert_eq!(entry["title"], "Plan");
    assert_eq!(entry["path"], "projects/plan.md");
    assert_eq!(entry["version"], doc["version"]);
    assert_eq!(entry["deleted_by"], "user:writer");
    let (status, _) = s.api.get(&s.doc(id), &s.reader).await;
    assert_eq!(status, NOT_FOUND);

    // Reading is not enough.
    assert_eq!(s.restore(&s.reader, id, json!({})).await.0, FORBIDDEN);

    let (status, headers, restored) = s
        .api
        .request(
            Method::POST,
            &format!("{}/restore", s.doc(id)),
            &s.other_writer,
            &[],
            Some(json!({ "reason": "deleted by mistake" })),
        )
        .await;
    assert_eq!(status, CREATED, "{restored}");
    assert_eq!(restored["id"], id);
    assert_eq!(restored["path"], "projects/plan.md");
    assert_eq!(restored["body"], "the plan\n");
    assert_eq!(restored["tags"], json!(["house"]));
    assert_eq!(restored["updated_by"], "user:writer-two");
    assert_eq!(restored["created_by"], "user:writer");
    assert_eq!(
        headers["etag"],
        format!("\"{}\"", restored["version"].as_str().unwrap())
    );
    assert_eq!(
        headers["location"],
        format!("/api/v1{}", s.doc(id)).as_str()
    );

    // It is live again, out of the trash, found by search, and its history
    // shows the restore as one more commit.
    let (status, read) = s.api.get(&s.doc(id), &s.reader).await;
    assert_eq!((status, &read["title"]), (OK, &json!("Plan")));
    let (_, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert!(items(&trash).is_empty());
    let (_, count) = s
        .api
        .get(&format!("{}/trash/count", s.base()), &s.reader)
        .await;
    assert_eq!(count["count"], 0);
    let (_, found) = s
        .api
        .get(&format!("{}/search?q=plan", s.base()), &s.reader)
        .await;
    assert_eq!(items(&found).len(), 1);
    let repo = s.repo();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.author().name().unwrap(), "user:writer-two");
    let message = head.message().unwrap();
    assert!(message.starts_with("restore: Plan\n"), "{message}");
    assert!(message.contains("Reason: deleted by mistake"), "{message}");
    let page = s.revisions(&doc, "").await;
    assert_eq!(items(&page)[0]["revisions"][0]["kind"], "restore");
    // Restoring something that is not deleted and names no version is refused.
    assert_eq!(s.restore(&s.writer, id, json!({})).await.0, BAD_REQUEST);
}

#[tokio::test]
async fn restore_is_refused_when_the_original_path_is_in_use() {
    let s = setup("restore-conflict").await;
    let doc = s.create("a/plan.md", "Plan", "old\n").await;
    s.delete(&doc).await;
    let id = doc["id"].as_str().unwrap();

    // Another document took the path.
    let other = s.create("a/plan.md", "Taken", "new\n").await;
    let (status, body) = s.restore(&s.writer, id, json!({})).await;
    assert_eq!(status, CONFLICT, "{body}");
    // Nothing changed: the other document is untouched and the trash still
    // holds the deleted one.
    let (_, read) = s
        .api
        .get(&s.doc(other["id"].as_str().unwrap()), &s.reader)
        .await;
    assert_eq!(read["body"], "new\n");
    let (_, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert_eq!(items(&trash).len(), 1);

    // Once the path is free again, it comes back.
    s.delete(&other).await;
    let (status, restored) = s.restore(&s.writer, id, json!({})).await;
    assert_eq!(status, CREATED, "{restored}");
    assert_eq!(restored["path"], "a/plan.md");
    assert_eq!(restored["body"], "old\n");
}

#[tokio::test]
async fn an_old_version_comes_back_as_a_new_commit() {
    let s = setup("restore-version").await;
    let v1 = s.create("a.md", "First title", "first\n").await;
    let v2 = s
        .edit(
            &s.writer,
            &v1,
            json!({ "title": "Second title", "body": "second\n", "tags": ["x"] }),
        )
        .await;
    let commits_before = s.repo().revwalk().map(|mut w| {
        w.push_head().unwrap();
        w.count()
    });
    let id = v1["id"].as_str().unwrap();

    let (status, restored) = s
        .restore(&s.other_writer, id, json!({ "version": v1["version"] }))
        .await;
    assert_eq!(status, OK, "{restored}");
    assert_eq!(restored["title"], "First title");
    assert_eq!(restored["body"], "first\n");
    assert_eq!(restored["tags"], json!([]));
    assert_eq!(restored["updated_by"], "user:writer-two");
    // The restored file records who restored it and when, so it is a new version.
    assert_ne!(
        restored["version"], v1["version"],
        "the header records the restore"
    );
    let (_, current) = s.api.get(&s.doc(id), &s.reader).await;
    assert_eq!(current["version"], restored["version"]);

    let after = s.repo().revwalk().map(|mut w| {
        w.push_head().unwrap();
        w.count()
    });
    assert_eq!(after.unwrap(), commits_before.unwrap() + 1);
    // Nothing is lost: the second version is still in the history.
    let page = s.revisions(&v1, "").await;
    let versions: Vec<&Value> = items(&page)
        .iter()
        .flat_map(|g| g["revisions"].as_array().unwrap())
        .map(|r| &r["version"])
        .collect();
    assert!(versions.contains(&&v2["version"]));
    let (status, _) = s
        .restore(&s.writer, id, json!({ "version": v2["version"] }))
        .await;
    assert_eq!(status, OK);

    // A version that is not this document's, or not a tag at all.
    let other = s.create("b.md", "Other", "other\n").await;
    for version in [
        other["version"].clone(),
        json!("0".repeat(40)),
        json!("nonsense"),
    ] {
        let (status, body) = s
            .restore(&s.writer, id, json!({ "version": version }))
            .await;
        assert_eq!(status, BAD_REQUEST, "{body}");
    }
    // Asking for the version already in place makes no commit.
    let (_, current) = s.api.get(&s.doc(id), &s.reader).await;
    let count = s
        .repo()
        .revwalk()
        .map(|mut w| {
            w.push_head().unwrap();
            w.count()
        })
        .unwrap();
    let (status, same) = s
        .restore(&s.writer, id, json!({ "version": current["version"] }))
        .await;
    assert_eq!(status, OK, "{same}");
    let now_count = s
        .repo()
        .revwalk()
        .map(|mut w| {
            w.push_head().unwrap();
            w.count()
        })
        .unwrap();
    assert_eq!(count, now_count);
}

#[tokio::test]
async fn restore_is_refused_in_an_archived_domain() {
    let s = setup("restore-archived").await;
    let doc = s.create("a.md", "Alpha", "x\n").await;
    s.delete(&doc).await;
    let (status, body) = s
        .api
        .patch(
            &s.base(),
            &s.api.realm.system_admin(),
            json!({ "archived": true }),
        )
        .await;
    assert_eq!(status, OK, "{body}");
    let id = doc["id"].as_str().unwrap();
    assert_eq!(s.restore(&s.writer, id, json!({})).await.0, CONFLICT);
    assert_eq!(s.remove(&s.admin, id).await.0, CONFLICT);
    // Reading the trash still works.
    let (status, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert_eq!((status, items(&trash).len()), (OK, 1));
}

#[tokio::test]
async fn the_trash_is_paged_and_leaves_out_what_came_back() {
    let s = setup("trash-page").await;
    let mut ids = Vec::new();
    for n in 0..3 {
        let doc = s
            .create(&format!("d{n}.md"), &format!("Doc {n}"), "x\n")
            .await;
        s.delete(&doc).await;
        ids.push(doc["id"].as_str().unwrap().to_string());
    }
    let (_, first) = s
        .api
        .get(&format!("{}/trash?limit=2", s.base()), &s.reader)
        .await;
    assert_eq!(
        items(&first)
            .iter()
            .map(|e| e["title"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Doc 2", "Doc 1"]
    );
    let cursor = first["next"].as_str().unwrap();
    let (_, rest) = s
        .api
        .get(
            &format!("{}/trash?limit=2&cursor={cursor}", s.base()),
            &s.reader,
        )
        .await;
    assert_eq!(items(&rest).len(), 1);
    assert_eq!(rest["next"], Value::Null);
    s.restore(&s.writer, &ids[1], json!({})).await;
    let (_, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert_eq!(items(&trash).len(), 2);
    let stranger = s.api.realm.user("stranger", "s@example.com");
    assert_eq!(
        s.api.get(&format!("{}/trash", s.base()), &stranger).await.0,
        NOT_FOUND
    );
}

// ----- the change list -----

#[tokio::test]
async fn the_change_list_is_for_domain_admins_with_date_and_author_filters() {
    let s = setup("changes").await;
    let doc = s.create("a.md", "Alpha", "x\n").await;
    let doc = s
        .edit(&s.other_writer, &doc, json!({ "body": "y\n" }))
        .await;
    s.edit(&s.writer, &doc, json!({ "body": "z\n" })).await;

    let path = format!("{}/changes", s.base());
    for (who, token) in [("reader", &s.reader), ("writer", &s.writer)] {
        assert_eq!(s.api.get(&path, token).await.0, FORBIDDEN, "{who}");
    }
    // A system admin without a role in the domain has no content access.
    s.api.drop_creator_role(&s.domain).await;
    assert_eq!(
        s.api.get(&path, &s.api.realm.system_admin()).await.0,
        FORBIDDEN
    );

    let all = s.changes("").await;
    let kinds: Vec<&str> = items(&all)
        .iter()
        .map(|c| c["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["update", "update", "create"]);
    assert_eq!(items(&all)[0]["actor"], "user:writer");
    assert_eq!(items(&all)[2]["title"], "Alpha");
    assert_eq!(items(&all)[2]["document"], doc["id"]);
    assert_eq!(items(&all)[2]["removed"], false);

    let by_other = s.changes("?author=user:writer-two").await;
    assert_eq!(items(&by_other).len(), 1);
    assert_eq!(items(&by_other)[0]["actor"], "user:writer-two");
    assert_eq!(items(&s.changes("?author=user:nobody").await).len(), 0);

    // Dates: `after` is inclusive and `before` is not.
    let today = &items(&all)[0]["at"].as_str().unwrap()[..10];
    assert_eq!(items(&s.changes(&format!("?after={today}")).await).len(), 3);
    assert_eq!(
        items(&s.changes(&format!("?before={today}")).await).len(),
        0
    );
    assert_eq!(items(&s.changes("?after=2999-01-01").await).len(), 0);
    assert_eq!(
        items(
            &s.changes(&format!(
                "?after={today}&before=2999-01-01&author=user:writer"
            ))
            .await
        )
        .len(),
        2
    );

    // Paged by cursor, newest first.
    let first = s.changes("?limit=2").await;
    assert_eq!(items(&first).len(), 2);
    let cursor = first["next"].as_str().unwrap();
    let rest = s.changes(&format!("?limit=2&cursor={cursor}")).await;
    assert_eq!(items(&rest).len(), 1);
    assert_eq!(items(&rest)[0]["kind"], "create");
    assert_eq!(rest["next"], Value::Null);

    for bad in [
        "?after=yesterday",
        "?cursor=x",
        "?limit=0",
        "?limit=201",
        "?nope=1",
    ] {
        let (status, _) = s.api.get(&format!("{path}{bad}"), &s.admin).await;
        assert_eq!(status, BAD_REQUEST, "{bad}");
    }
}

// ----- permanent removal -----

/// Everything under a directory, to look for text that must be gone.
fn files_containing(dir: &std::path::Path, needle: &str, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_containing(&path, needle, found);
        } else if let Ok(bytes) = std::fs::read(&path)
            && bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        {
            found.push(path);
        }
    }
}

#[tokio::test]
async fn permanent_removal_leaves_no_trace_of_a_live_document() {
    let s = setup("remove-live").await;
    let keep = s.create("keep.md", "Kept document", "kept body\n").await;
    let secret = s
        .create(
            "notes/secret.md",
            "Zebra secret title",
            "zebra secret body\n",
        )
        .await;
    let secret = s
        .edit(
            &s.writer,
            &secret,
            json!({ "body": "zebra secret body, edited\n" }),
        )
        .await;
    let secret = s.move_to(&secret, "private/secret.md").await;
    let keep = s
        .edit(&s.writer, &keep, json!({ "body": "kept body, edited\n" }))
        .await;
    let id = secret["id"].as_str().unwrap().to_string();
    let secret_blobs: Vec<git2::Oid> = {
        let repo = s.repo();
        let mut blobs = Vec::new();
        let mut walk = repo.revwalk().unwrap();
        walk.push_head().unwrap();
        for oid in walk {
            let tree = repo.find_commit(oid.unwrap()).unwrap().tree().unwrap();
            for path in ["notes/secret.md", "private/secret.md"] {
                if let Ok(entry) = tree.get_path(std::path::Path::new(path)) {
                    blobs.push(entry.id());
                }
            }
        }
        blobs
    };
    assert!(!secret_blobs.is_empty());

    // Only a domain admin may do it.
    for (who, token) in [("reader", &s.reader), ("writer", &s.writer)] {
        assert_eq!(s.remove(token, &id).await.0, FORBIDDEN, "{who}");
    }
    let agent_domain_role = s.api.realm.agent("bot");
    s.api.register_agent("bot").await;
    s.api.grant_agent(&s.domain, "bot", "read-write").await;
    assert_eq!(s.remove(&agent_domain_role, &id).await.0, FORBIDDEN);
    assert_eq!(
        s.remove(&s.admin, &uuid::Uuid::new_v4().to_string())
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(s.api.get(&s.doc(&id), &s.reader).await.0, OK);

    let (status, body) = s.remove(&s.admin, &id).await;
    assert_eq!(status, NO_CONTENT, "{body}");

    // Gone from reads, search, folders and history.
    assert_eq!(s.api.get(&s.doc(&id), &s.reader).await.0, NOT_FOUND);
    let (_, found) = s
        .api
        .get(&format!("{}/search?q=zebra", s.base()), &s.reader)
        .await;
    assert!(items(&found).is_empty());
    let (_, found) = s
        .api
        .get(&format!("{}/search?q=secret", s.base()), &s.reader)
        .await;
    assert!(items(&found).is_empty());
    assert_eq!(
        s.api
            .get(&format!("{}/revisions", s.doc(&id)), &s.reader)
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(s.restore(&s.writer, &id, json!({})).await.0, NOT_FOUND);
    let (_, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert!(items(&trash).is_empty());

    // Gone from git: no commit message, tree, file or object.
    let repo = s.repo();
    for blob in &secret_blobs {
        assert!(
            repo.find_blob(*blob).is_err(),
            "{blob} is still in the object store"
        );
    }
    let mut walk = repo.revwalk().unwrap();
    walk.push_head().unwrap();
    let mut commit_ids = Vec::new();
    for oid in walk {
        let commit = repo.find_commit(oid.unwrap()).unwrap();
        let message = commit.message().unwrap();
        assert!(
            !message.contains("Zebra") && !message.contains(&id),
            "{message}"
        );
        commit_ids.push(commit.id().to_string());
    }
    assert_eq!(
        commit_ids.len(),
        3,
        "the initial commit, and the other document's create and edit"
    );
    assert!(!s.domain_dir().join("repo/private").exists());
    assert!(!s.domain_dir().join("repo/notes").exists());
    assert!(!s.domain_dir().join("repo/.git/logs").exists());
    let mut leaks = Vec::new();
    files_containing(&s.domain_dir(), "Zebra", &mut leaks);
    files_containing(&s.domain_dir(), "zebra secret", &mut leaks);
    assert!(
        leaks.is_empty(),
        "text of the document is still in {leaks:?}"
    );

    // The other document is as it was, with the same version tag.
    let (status, read) = s
        .api
        .get(&s.doc(keep["id"].as_str().unwrap()), &s.reader)
        .await;
    assert_eq!(status, OK);
    assert_eq!(read["version"], keep["version"]);
    assert_eq!(read["body"], "kept body, edited\n");

    // The change log keeps its rows, with the title blank, and every commit
    // it names is a commit that exists.
    let changes = s.changes("?limit=100").await;
    let rows: Vec<&Value> = items(&changes)
        .iter()
        .filter(|c| c["document"] == id.as_str())
        .collect();
    assert_eq!(rows.len(), 3, "create, update and move");
    for row in &rows {
        assert_eq!(row["title"], "");
        assert_eq!(row["reason"], Value::Null);
        assert_eq!(row["removed"], true);
        assert_eq!(row["commit"], Value::Null, "its commit was dropped");
    }
    for row in items(&changes)
        .iter()
        .filter(|c| c["document"] != id.as_str())
    {
        assert_eq!(row["removed"], false);
        assert!(
            commit_ids.contains(&row["commit"].as_str().unwrap().to_string()),
            "{row}"
        );
    }
    assert!(
        items(&changes)
            .iter()
            .any(|c| c["title"] == "Kept document")
    );

    // The removal list holds the ID and nothing else; the audit log records
    // it without any content.
    let system = rusqlite::Connection::open(s.api.dir.join("system.db")).unwrap();
    let listed: Vec<String> = system
        .prepare("SELECT id FROM removed_documents")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(listed, std::slice::from_ref(&id));
    let (status, audit) = s.api.get(&format!("{}/audit", s.base()), &s.admin).await;
    assert_eq!(status, OK);
    let entry = items_or_array(&audit)
        .iter()
        .find(|e| e["event"] == "document.removed")
        .unwrap();
    assert_eq!(entry["target"], id.as_str());
    assert_eq!(entry["actor"], "user:admin");
    assert!(!entry.to_string().contains("Zebra"));

    // And it all still starts.
    let (realm, dir) = s.api.stop();
    let api = Api::start_in(realm, dir).await;
    assert_eq!(
        api.get(&format!("/domains/{}/documents/{id}", s.domain), &s.reader)
            .await
            .0,
        NOT_FOUND
    );
    assert_eq!(
        api.get(
            &format!(
                "/domains/{}/documents/{}",
                s.domain,
                keep["id"].as_str().unwrap()
            ),
            &s.reader
        )
        .await
        .0,
        OK
    );
}

fn items_or_array(value: &Value) -> &Vec<Value> {
    value["items"].as_array().or(value.as_array()).unwrap()
}

#[tokio::test]
async fn a_deleted_document_can_be_removed_from_the_trash_for_good() {
    let s = setup("remove-deleted").await;
    let doc = s.create("gone.md", "Quokka title", "quokka body\n").await;
    let id = doc["id"].as_str().unwrap();
    s.delete(&doc).await;
    let (status, _) = s.remove(&s.admin, id).await;
    assert_eq!(status, NO_CONTENT);
    let (_, trash) = s.api.get(&format!("{}/trash", s.base()), &s.reader).await;
    assert!(items(&trash).is_empty());
    assert_eq!(s.restore(&s.writer, id, json!({})).await.0, NOT_FOUND);
    // A second removal finds nothing.
    assert_eq!(s.remove(&s.admin, id).await.0, NOT_FOUND);
    let mut leaks = Vec::new();
    files_containing(&s.domain_dir(), "Quokka", &mut leaks);
    files_containing(&s.domain_dir(), "quokka body", &mut leaks);
    assert!(leaks.is_empty(), "{leaks:?}");
}

#[tokio::test]
async fn a_removal_cut_short_after_the_log_changed_is_finished_at_the_next_start() {
    let s = setup("remove-crash").await;
    s.create("keep.md", "Kept", "kept\n").await;
    let doc = s.create("gone.md", "Narwhal title", "narwhal body\n").await;
    let id = doc["id"].as_str().unwrap().to_string();
    let (realm, dir) = s.api.stop();
    let domain_dir = dir.join("domains").join(&s.domain);

    // Do what the API does up to moving the branch, then stop.
    let repo = git2::Repository::open(domain_dir.join("repo")).unwrap();
    let old_head = repo.head().unwrap().target().unwrap();
    let rewrite = split_brain_api::removal::rewrite(&repo, &id)
        .unwrap()
        .unwrap();
    {
        let state = rusqlite::Connection::open(domain_dir.join("state.db")).unwrap();
        split_brain_api::removal::record(&state, &id, Some(&rewrite)).unwrap();
        state
            .execute(
                "INSERT INTO meta (key, value) VALUES ('pending_head', ?1)",
                [rewrite.head.to_string()],
            )
            .unwrap();
    }
    assert_eq!(repo.head().unwrap().target().unwrap(), old_head);
    drop(repo);

    let api = Api::start_in(realm, dir).await;
    let repo = git2::Repository::open(domain_dir.join("repo")).unwrap();
    assert_eq!(repo.head().unwrap().target().unwrap(), rewrite.head);
    assert!(!domain_dir.join("repo/gone.md").exists());
    assert!(domain_dir.join("repo/keep.md").exists());
    assert!(
        repo.find_commit(old_head).is_err(),
        "the old history was pruned"
    );
    assert_eq!(
        api.get(&format!("/domains/{}/documents/{id}", s.domain), &s.reader)
            .await
            .0,
        NOT_FOUND
    );
    let (_, found) = api
        .get(
            &format!("/domains/{}/search?q=narwhal", s.domain),
            &s.reader,
        )
        .await;
    assert!(items(&found).is_empty());
    // The log was not given the rewritten commits a second time.
    let (_, changes) = api
        .get(
            &format!("/domains/{}/changes?limit=100", s.domain),
            &s.admin,
        )
        .await;
    assert_eq!(items(&changes).len(), 2);
    let state = rusqlite::Connection::open(domain_dir.join("state.db")).unwrap();
    let pending: i64 = state
        .query_row(
            "SELECT COUNT(*) FROM meta WHERE key = 'pending_head'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pending, 0);
}
