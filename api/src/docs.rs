//! A domain's documents: saving, merging, moving and deleting them, with the
//! index and change log kept in step with the repository.
//!
//! Each operation runs on a blocking thread while holding the domain's write
//! lock, so one domain has one writer.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use git2::{Oid, Repository};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use serde_yaml_ng::Mapping;

mod forums;
mod history;

pub use forums::MessagePage;
pub(crate) use history::scrub_file;
pub use history::{
    ChangeEntry, ChangeFilter, Group, Revision, RevisionPage, TrashEntry, UpdateEntry, UpdateFilter,
};

use crate::{
    db::Db,
    document::{self, Document, FORMAT_VERSION, FileInfo, Header},
    error::ApiError,
    index::{self, Summary},
    markdown,
    repo::{self, Change},
};

pub fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(time::macros::format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
        ))
        .unwrap_or_default()
}

/// A Unix time as `2026-12-11T09:15:00Z`.
pub fn iso(seconds: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()
        .and_then(|at| {
            at.format(time::macros::format_description!(
                "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
            ))
            .ok()
        })
        .unwrap_or_default()
}

/// Who is saving: the person or agent, and the app acting for a person.
#[derive(Clone)]
pub struct Actor {
    pub id: String,
    pub via: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct DocumentView {
    pub id: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub tags: Vec<String>,
    pub status: Option<String>,
    pub source: Option<String>,
    pub created: String,
    pub created_by: String,
    pub created_via: Option<String>,
    pub updated: String,
    pub updated_by: String,
    pub updated_via: Option<String>,
    pub fields: Value,
    /// The text of a markdown or other text document; empty for the types
    /// that are not text.
    pub body: String,
    /// Media type, size and checksum, for every type but markdown.
    pub file: Option<FileInfo>,
    /// The version tag, also sent as the `ETag`.
    pub version: String,
}

impl DocumentView {
    fn new(path: &str, version: Oid, document: Document) -> Self {
        let kind_is_forum = document.header.kind == "forum";
        let Header {
            id,
            kind,
            title,
            tags,
            status,
            source,
            file,
            created,
            created_by,
            created_via,
            updated,
            updated_by,
            updated_via,
            fields,
        } = document.header;
        Self {
            id,
            path: path.to_string(),
            kind,
            title,
            tags,
            status,
            source,
            created,
            created_by,
            created_via,
            updated,
            updated_by,
            updated_via,
            fields: serde_json::to_value(&fields).unwrap_or_else(|_| json!({})),
            // A forum's text is its messages, which have their own routes: the
            // words search holds are never sent, since they are not all of it.
            body: if kind_is_forum {
                String::new()
            } else {
                document.body
            },
            file,
            version: version.to_string(),
        }
    }
}

#[derive(Serialize)]
pub struct Saved {
    #[serde(flatten)]
    pub document: DocumentView,
    /// True when the save was based on an older version and was merged.
    pub merged: bool,
}

#[derive(Serialize)]
pub struct Moved {
    #[serde(flatten)]
    pub document: DocumentView,
    /// Links rewritten so that none break, in this document and others.
    pub links_rewritten: usize,
}

#[derive(Serialize)]
pub struct SectionView {
    pub path: String,
    pub heading: String,
    pub level: usize,
    /// The section as written, heading line included.
    pub content: String,
    pub version: String,
}

#[derive(Serialize)]
pub struct OutlineEntry {
    /// The address of the section, as `…/sections/{path}` takes it.
    pub path: String,
    pub heading: String,
    pub level: usize,
}

#[derive(Serialize)]
pub struct Folder {
    pub path: String,
    pub folders: Vec<String>,
    pub documents: Vec<Summary>,
}

pub struct NewDocument {
    pub path: String,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub status: Option<String>,
    pub source: Option<String>,
    pub fields: Mapping,
    /// The file's bytes, for a file sent as it is rather than as text.
    pub content: Option<Vec<u8>>,
    pub reason: Option<String>,
}

/// A stored file, as it is sent back.
pub struct Content {
    pub bytes: Vec<u8>,
    pub media_type: String,
    pub version: Oid,
}

/// What a replace changes. A field left out stays as it was in the version
/// the caller read. For `status` and `source`, `Some(None)` clears them.
#[derive(Default)]
pub struct Replace {
    pub title: Option<String>,
    pub body: Option<String>,
    pub tags: Option<Vec<String>>,
    pub status: Option<Option<String>>,
    pub source: Option<Option<String>>,
    pub fields: Option<Mapping>,
    /// A section's heading path and its new text, applied to the body.
    pub section: Option<(String, String)>,
    pub reason: Option<String>,
}

#[derive(Clone)]
pub struct Docs {
    dir: PathBuf,
    state: Db,
    index: Db,
    write: Arc<Mutex<()>>,
}

fn lock(write: &Mutex<()>) -> MutexGuard<'_, ()> {
    write
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The version tag a caller sent, as a git object ID.
pub fn parse_version(tag: &str) -> Result<Oid, ApiError> {
    let tag = tag.trim().trim_matches('"');
    if tag.len() == 40 && tag.chars().all(|c| c.is_ascii_hexdigit()) {
        Oid::from_str(tag).map_err(|_| ApiError::BadRequest("that is not a version tag".into()))
    } else {
        Err(ApiError::BadRequest("that is not a version tag".into()))
    }
}

impl Docs {
    /// Opens the domain's repository (creating it if the domain has none),
    /// checks the format version, and makes the index and change log agree
    /// with the repository.
    pub fn open(dir: &Path, state: Db) -> Result<Self, String> {
        let repo = repo::open_or_init(&dir.join("repo"))?;
        let migrations = index::migrations();
        let index = Db::open(&dir.join("index.db"), &migrations)?;
        let docs = Self {
            dir: dir.to_path_buf(),
            state,
            index,
            write: Arc::default(),
        };
        let stored: Option<i64> = {
            let conn = docs.state.lock_blocking();
            conn.query_row(
                "SELECT value FROM meta WHERE key = 'format_version'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| err.to_string())?
            .and_then(|value| value.parse().ok())
        };
        match stored {
            Some(version) if version > FORMAT_VERSION => {
                return Err(format!(
                    "{}: document format {version} is newer than this release understands ({FORMAT_VERSION})",
                    dir.display()
                ));
            }
            Some(_) => {}
            None => {
                docs.state
                    .lock_blocking()
                    .execute(
                        "INSERT INTO meta (key, value) VALUES ('format_version', ?1)",
                        [FORMAT_VERSION.to_string()],
                    )
                    .map_err(|err| err.to_string())?;
            }
        }
        docs.recover(&repo)
            .map_err(|err| format!("{}: could not recover: {err:?}", dir.display()))?;
        Ok(docs)
    }

    fn repo(&self) -> Result<Repository, ApiError> {
        Repository::open(self.dir.join("repo")).map_err(Into::into)
    }

    fn recover(&self, repo: &Repository) -> Result<(), ApiError> {
        let _guard = lock(&self.write);
        self.finish_pending_removal(repo)?;
        repo::discard_uncommitted(repo)?;

        // Commits that never reached the change log.
        {
            let mut conn = self.state.lock_blocking();
            let tx = conn.transaction()?;
            for (id, message, seconds, author) in repo::history(repo)? {
                let known: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM changes WHERE commit_id = ?1)",
                    [id.to_string()],
                    |row| row.get(0),
                )?;
                if known {
                    continue;
                }
                let Some(recorded) = repo::parse_message(&message) else {
                    continue;
                };
                let at = iso(seconds);
                insert_change(&tx, &at, &author, &recorded, &id.to_string())?;
            }
            tx.commit()?;
        }

        // The index, if it does not describe the latest commit.
        let head = repo::head(repo)?.id().to_string();
        let mut conn = self.index.lock_blocking();
        let indexed: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = 'head'", [], |row| {
                row.get(0)
            })
            .optional()?;
        if indexed.as_deref() != Some(head.as_str()) {
            index::rebuild(&mut conn, repo, &head)?;
        }
        Ok(())
    }

    // ----- operations -----

    pub async fn create(&self, actor: Actor, new: NewDocument) -> Result<Saved, ApiError> {
        self.run(move |docs| docs.create_now(&actor, new)).await
    }

    pub async fn get(&self, id: String) -> Result<DocumentView, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (path, version, document) = docs.load(&repo, &id)?;
            Ok(DocumentView::new(&path, version, document))
        })
        .await
    }

    pub async fn replace(
        &self,
        actor: Actor,
        id: String,
        tag: Oid,
        edit: Replace,
    ) -> Result<Saved, ApiError> {
        self.run(move |docs| docs.replace_now(&actor, &id, tag, edit))
            .await
    }

    pub async fn move_to(
        &self,
        actor: Actor,
        id: String,
        tag: Oid,
        path: String,
        reason: Option<String>,
    ) -> Result<Moved, ApiError> {
        self.run(move |docs| docs.move_now(&actor, &id, tag, &path, reason.as_deref()))
            .await
    }

    pub async fn delete(
        &self,
        actor: Actor,
        id: String,
        tag: Oid,
        reason: Option<String>,
    ) -> Result<(), ApiError> {
        self.run(move |docs| docs.delete_now(&actor, &id, tag, reason.as_deref()))
            .await
    }

    /// Makes an empty folder, which lasts until it is deleted.
    pub async fn create_folder(&self, actor: Actor, path: String) -> Result<(), ApiError> {
        self.run(move |docs| docs.folder_now(&actor, &path, true))
            .await
    }

    /// Deletes a folder made on its own; the documents in it are not touched.
    pub async fn delete_folder(&self, actor: Actor, path: String) -> Result<(), ApiError> {
        self.run(move |docs| docs.folder_now(&actor, &path, false))
            .await
    }

    pub async fn change_tags(
        &self,
        actor: Actor,
        id: String,
        add: Vec<String>,
        remove: Vec<String>,
        reason: Option<String>,
    ) -> Result<DocumentView, ApiError> {
        self.run(move |docs| docs.tags_now(&actor, &id, &add, &remove, reason.as_deref()))
            .await
    }

    /// The sections of a markdown document, in order.
    pub async fn outline(&self, id: String) -> Result<Vec<OutlineEntry>, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (_, _, document) = docs.load(&repo, &id)?;
            if document.header.kind != "markdown" {
                return Err(ApiError::BadRequest("only markdown has sections".into()));
            }
            Ok(markdown::sections(&document.body)
                .into_iter()
                .map(|section| OutlineEntry {
                    path: section.path,
                    heading: section.heading,
                    level: section.level,
                })
                .collect())
        })
        .await
    }

    pub async fn section(&self, id: String, section: String) -> Result<SectionView, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (_, version, document) = docs.load(&repo, &id)?;
            if document.header.kind != "markdown" {
                return Err(ApiError::BadRequest("only markdown has sections".into()));
            }
            let found =
                markdown::find_section(&document.body, &section).ok_or(ApiError::NotFound)?;
            Ok(SectionView {
                path: found.path,
                heading: found.heading,
                level: found.level,
                content: document.body[found.start..found.end].to_string(),
                version: version.to_string(),
            })
        })
        .await
    }

    pub async fn search(&self, query: index::SearchQuery) -> Result<Vec<index::Hit>, ApiError> {
        let words = query.q.clone();
        let mut hits = self
            .index
            .call(move |conn| index::search(conn, &query))
            .await?;
        // A forum that matched says which of its messages did.
        let Some(words) = words.filter(|_| hits.iter().any(|hit| hit.summary.kind == "forum"))
        else {
            return Ok(hits);
        };
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            for hit in hits.iter_mut().filter(|hit| hit.summary.kind == "forum") {
                let Some((_, bytes)) = repo::read(&repo, &hit.summary.path)? else {
                    continue;
                };
                let messages = crate::forum::parse(&bytes)?;
                if let Some(found) = crate::forum::find_match(&messages, &words) {
                    let mut snippet: String = found.text.chars().take(160).collect();
                    if found.text.chars().count() > 160 {
                        snippet.push('…');
                    }
                    hit.snippet = snippet;
                    hit.message = Some(found.id.clone());
                }
            }
            Ok(hits)
        })
        .await
    }

    pub async fn tag_counts(
        &self,
        prefix: String,
        after: String,
        limit: usize,
    ) -> Result<Vec<index::TagCount>, ApiError> {
        self.index
            .call(move |conn| index::tags(conn, &prefix, &after, limit))
            .await
    }

    /// Documents that link to this one.
    pub async fn backlinks(&self, id: String) -> Result<Vec<Summary>, ApiError> {
        self.index
            .call(move |conn| {
                let path: String = conn
                    .query_row("SELECT path FROM documents WHERE id = ?1", [&id], |row| {
                        row.get(0)
                    })
                    .optional()?
                    .ok_or(ApiError::NotFound)?;
                index::linking_to(conn, &path, &id)
            })
            .await
    }

    pub async fn list(
        &self,
        prefix: String,
        after: Option<String>,
        limit: usize,
    ) -> Result<Vec<Summary>, ApiError> {
        self.index
            .call(move |conn| {
                let mut statement = conn.prepare(&format!(
                    "SELECT {} FROM documents d
                     WHERE substr(d.path, 1, length(?1)) = ?1 AND d.path > ?2
                     ORDER BY d.path LIMIT ?3",
                    index::SUMMARY_COLUMNS
                ))?;
                let rows = statement.query_map(
                    params![prefix, after.unwrap_or_default(), limit as i64],
                    index::summary,
                )?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The folders and documents directly inside one folder.
    pub async fn folder(&self, path: String) -> Result<Folder, ApiError> {
        self.index
            .call(move |conn| {
                let prefix = if path.is_empty() {
                    String::new()
                } else {
                    format!("{path}/")
                };
                let mut statement = conn.prepare(&format!(
                    "SELECT {} FROM documents d
                     WHERE substr(d.path, 1, length(?1)) = ?1 ORDER BY d.path",
                    index::SUMMARY_COLUMNS
                ))?;
                let rows = statement.query_map([&prefix], index::summary)?;
                let mut folders: Vec<String> = Vec::new();
                let mut documents = Vec::new();
                let mut marked = conn.prepare(
                    "SELECT path FROM folders
                     WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path",
                )?;
                for row in marked.query_map([&prefix], |row| row.get::<_, String>(0))? {
                    let row = row?;
                    let name = row[prefix.len()..].split('/').next().unwrap_or_default();
                    if !folders.iter().any(|known| known == name) {
                        folders.push(name.to_string());
                    }
                }
                for row in rows {
                    let row = row?;
                    let rest = &row.path[prefix.len()..];
                    match rest.split_once('/') {
                        Some((folder, _)) => {
                            if !folders.iter().any(|known| known == folder) {
                                folders.push(folder.to_string());
                            }
                        }
                        None => documents.push(row),
                    }
                }
                folders.sort();
                Ok(Folder {
                    path,
                    folders,
                    documents,
                })
            })
            .await
    }

    /// Copies the repository, large files and `state.db` into `dest` for a
    /// backup. Writes to this domain wait only while the copy is made; the
    /// caller zips and ships it afterwards. `index.db` is left out, since
    /// opening the domain rebuilds it.
    pub async fn snapshot(&self, dest: PathBuf) -> Result<(), ApiError> {
        self.run(move |docs| docs.snapshot_now(&dest)).await
    }

    fn snapshot_now(&self, dest: &Path) -> Result<(), ApiError> {
        let _guard = lock(&self.write);
        std::fs::create_dir_all(dest)?;
        copy_tree(&self.dir.join("repo"), &dest.join("repo"))?;
        copy_tree(&self.dir.join("blobs"), &dest.join("blobs"))?;
        // Roles and audit are written outside the domain lock, so the
        // connection's own lock keeps them still during the copy.
        let conn = self.state.lock_blocking();
        crate::db::copy_database(&conn, &dest.join("state.db"))?;
        Ok(())
    }

    async fn run<T, F>(&self, work: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&Docs) -> Result<T, ApiError> + Send + 'static,
    {
        let docs = self.clone();
        tokio::task::spawn_blocking(move || work(&docs))
            .await
            .map_err(|err| {
                tracing::error!("document task failed: {err}");
                ApiError::Internal
            })?
    }

    // ----- the work, under the write lock -----

    fn path_of(&self, id: &str) -> Result<String, ApiError> {
        self.index
            .lock_blocking()
            .query_row("SELECT path FROM documents WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?
            .ok_or(ApiError::NotFound)
    }

    fn load(&self, repo: &Repository, id: &str) -> Result<(String, Oid, Document), ApiError> {
        let path = self.path_of(id)?;
        let (version, document) = read_document(repo, &path)?.ok_or(ApiError::NotFound)?;
        Ok((path, version, document))
    }

    fn create_now(&self, actor: &Actor, new: NewDocument) -> Result<Saved, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        if repo::read(&repo, &new.path)?.is_some()
            || repo::read(&repo, &document::header_path(&new.path))?.is_some()
        {
            return Err(ApiError::Conflict(
                "a document is already at that path".into(),
            ));
        }
        let kind = document::kind_of(&new.path);
        let mut body = new.body;
        let mut file = None;
        let mut bytes = None;
        if kind != "markdown" {
            let content = match new.content {
                Some(content) if body.is_empty() => content,
                Some(_) => {
                    return Err(ApiError::BadRequest(
                        "send either a body or the file's bytes, not both".into(),
                    ));
                }
                None if document::is_text(kind) || body.is_empty() => body.clone().into_bytes(),
                None => {
                    return Err(ApiError::BadRequest(format!(
                        "a {kind} has no text; send its bytes to /files"
                    )));
                }
            };
            body = checked_content(kind, &content)?;
            file = Some(FileInfo::of(kind, &new.path, &content));
            bytes = Some(content);
        } else if new.content.is_some() {
            return Err(ApiError::BadRequest(
                "markdown is sent as text, with a body".into(),
            ));
        }
        let now = now();
        let id = uuid::Uuid::now_v7().to_string();
        let document = Document {
            header: Header {
                id: id.clone(),
                kind: kind.into(),
                title: new.title,
                tags: new.tags,
                status: new.status,
                source: new.source,
                file,
                created: now.clone(),
                created_by: actor.id.clone(),
                created_via: actor.via.clone(),
                updated: now,
                updated_by: actor.id.clone(),
                updated_via: actor.via.clone(),
                fields: new.fields,
            },
            body,
        };
        let version = self.save(
            &repo,
            actor,
            &new.path,
            &document,
            bytes.as_deref(),
            "create",
            new.reason.as_deref(),
            false,
        )?;
        Ok(Saved {
            document: DocumentView::new(&new.path, version, document),
            merged: false,
        })
    }

    /// Commits a document at a path, then records the change and the index.
    #[allow(clippy::too_many_arguments)]
    fn save(
        &self,
        repo: &Repository,
        actor: &Actor,
        path: &str,
        document: &Document,
        content: Option<&[u8]>,
        kind: &str,
        reason: Option<&str>,
        merged: bool,
    ) -> Result<Oid, ApiError> {
        let text = document.render();
        let header_file = document::header_path(path);
        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: &document.header.id,
            kind,
            title: &document.header.title,
            reason,
            merged,
        };
        let mut edits = vec![repo::Edit::Write {
            path: &header_file,
            content: text.as_bytes(),
        }];
        // The file itself is written only when its bytes changed.
        if let Some(content) = content.filter(|_| header_file != path) {
            edits.push(repo::Edit::Write { path, content });
        }
        let commit = repo::commit(repo, &edits, &change)?;
        let version = repo::read(repo, &header_file)?.ok_or(ApiError::Internal)?.0;
        self.record(repo, commit, &change, |conn| {
            index::put(conn, path, version, document)
        })?;
        Ok(version)
    }

    /// Records a commit in the change log and the index. The commit is
    /// already made, so a failure here is repaired by the recovery at the
    /// next start.
    fn record(
        &self,
        repo: &Repository,
        commit: Oid,
        change: &Change,
        update_index: impl FnOnce(&Connection) -> Result<(), ApiError>,
    ) -> Result<(), ApiError> {
        let recorded = repo::Recorded {
            document: change.document.to_string(),
            kind: change.kind.to_string(),
            title: change.title.to_string(),
            reason: change.reason.map(str::to_string),
            via: change.via.map(str::to_string),
        };
        self.state.lock_blocking().execute(
            "INSERT INTO changes (at, actor, via, document, kind, title, reason, commit_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                now(),
                change.actor,
                recorded.via,
                recorded.document,
                recorded.kind,
                recorded.title,
                recorded.reason,
                commit.to_string()
            ],
        )?;
        let mut conn = self.index.lock_blocking();
        let tx = conn.transaction()?;
        update_index(&tx)?;
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('head', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [repo::head(repo)?.id().to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn replace_now(
        &self,
        actor: &Actor,
        id: &str,
        tag: Oid,
        edit: Replace,
    ) -> Result<Saved, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let (path, current_version, current) = self.load(&repo, id)?;
        if current.header.kind != "markdown" {
            return self.replace_file(&repo, actor, (path, current_version, current), tag, edit);
        }

        let (start, start_text) = if tag == current_version {
            (current.clone(), current.render())
        } else {
            let text = repo::blob(&repo, tag)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| {
                    ApiError::PreconditionFailed("that version is no longer available".into())
                })?;
            let start = Document::parse(&text)
                .ok()
                .filter(|start| start.header.id == id)
                .ok_or_else(|| {
                    ApiError::PreconditionFailed(
                        "that version is not a version of this document".into(),
                    )
                })?;
            (start, text)
        };

        // What the caller meant: the version they read, with their changes.
        let mut submitted = start.clone();
        if let Some(title) = edit.title {
            submitted.header.title = title;
        }
        if let Some(body) = edit.body {
            submitted.body = body;
        }
        if let Some((section, content)) = edit.section {
            submitted.body = markdown::replace_section(&start.body, &section, &content)
                .ok_or(ApiError::NotFound)?;
        }
        if let Some(tags) = edit.tags {
            submitted.header.tags = tags;
        }
        if let Some(status) = edit.status {
            submitted.header.status = status;
        }
        if let Some(source) = edit.source {
            submitted.header.source = source;
        }
        if let Some(fields) = edit.fields {
            submitted.header.fields = fields;
        }

        let mut merged = false;
        let mut result = if tag == current_version {
            submitted.clone()
        } else {
            merged = true;
            let conflict = |submitted: &Document| {
                ApiError::EditConflict(json!({
                    "starting": { "version": tag.to_string(), "content": start_text },
                    "current": { "version": current_version.to_string(), "content": current.render() },
                    "submitted": { "content": submitted.render() },
                }))
            };
            let header = document::merge_headers(&start.header, &current.header, &submitted.header)
                .map_err(|_| conflict(&submitted))?;
            let body = repo::merge_text(&start.body, &current.body, &submitted.body)?
                .ok_or_else(|| conflict(&submitted))?;
            Document { header, body }
        };

        // Nothing changed: no commit.
        let mut unchanged = result.clone();
        unchanged.header.updated = current.header.updated.clone();
        unchanged.header.updated_by = current.header.updated_by.clone();
        unchanged.header.updated_via = current.header.updated_via.clone();
        if unchanged == current {
            return Ok(Saved {
                document: DocumentView::new(&path, current_version, current),
                merged: false,
            });
        }

        result.header.updated = now();
        result.header.updated_by = actor.id.clone();
        result.header.updated_via = actor.via.clone();
        let version = self.save(
            &repo,
            actor,
            &path,
            &result,
            None,
            "update",
            edit.reason.as_deref(),
            merged,
        )?;
        Ok(Saved {
            document: DocumentView::new(&path, version, result),
            merged,
        })
    }

    /// A save to a document that is not markdown. There is no merge: a save
    /// based on an older version is refused.
    fn replace_file(
        &self,
        repo: &Repository,
        actor: &Actor,
        (path, current_version, current): (String, Oid, Document),
        tag: Oid,
        edit: Replace,
    ) -> Result<Saved, ApiError> {
        Self::check_current(tag, current_version)?;
        if edit.section.is_some() {
            return Err(ApiError::BadRequest("only markdown has sections".into()));
        }
        let kind = current.header.kind.clone();
        if kind == "forum" && edit.body.is_some() {
            return Err(ApiError::BadRequest(
                "a forum has no text to replace; post to it".into(),
            ));
        }
        let mut result = current.clone();
        if let Some(title) = edit.title {
            result.header.title = title;
        }
        if let Some(tags) = edit.tags {
            result.header.tags = tags;
        }
        if let Some(status) = edit.status {
            result.header.status = status;
        }
        if let Some(source) = edit.source {
            result.header.source = source;
        }
        if let Some(fields) = edit.fields {
            result.header.fields = fields;
        }
        let mut bytes = None;
        if let Some(body) = edit.body.filter(|body| *body != current.body) {
            if !document::is_text(&kind) {
                return Err(ApiError::BadRequest(format!(
                    "a {kind} has no text; replace its file instead"
                )));
            }
            let content = body.into_bytes();
            result.body = checked_content(&kind, &content)?;
            result.header.file = Some(FileInfo::of(&kind, &path, &content));
            bytes = Some(content);
        }
        self.save_changed(
            repo,
            actor,
            &path,
            current_version,
            current,
            result,
            bytes,
            "update",
            edit.reason.as_deref(),
        )
    }

    /// Saves `result` over `current` unless nothing changed.
    #[allow(clippy::too_many_arguments)]
    fn save_changed(
        &self,
        repo: &Repository,
        actor: &Actor,
        path: &str,
        current_version: Oid,
        current: Document,
        mut result: Document,
        bytes: Option<Vec<u8>>,
        kind: &str,
        reason: Option<&str>,
    ) -> Result<Saved, ApiError> {
        if result == current {
            return Ok(Saved {
                document: DocumentView::new(path, current_version, current),
                merged: false,
            });
        }
        result.header.updated = now();
        result.header.updated_by = actor.id.clone();
        result.header.updated_via = actor.via.clone();
        let version = self.save(
            repo,
            actor,
            path,
            &result,
            bytes.as_deref(),
            kind,
            reason,
            false,
        )?;
        Ok(Saved {
            document: DocumentView::new(path, version, result),
            merged: false,
        })
    }

    /// Replaces the bytes of a document that is not markdown.
    pub async fn replace_content(
        &self,
        actor: Actor,
        id: String,
        tag: Oid,
        bytes: Vec<u8>,
        reason: Option<String>,
    ) -> Result<Saved, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (path, version, current) = docs.load(&repo, &id)?;
            let kind = current.header.kind.clone();
            if kind == "markdown" {
                return Err(ApiError::BadRequest(
                    "markdown is saved as text, with a body".into(),
                ));
            }
            if kind == "forum" {
                return Err(ApiError::BadRequest(
                    "a forum's file is not replaced; post to it".into(),
                ));
            }
            Self::check_current(tag, version)?;
            let mut result = current.clone();
            result.body = checked_content(&kind, &bytes)?;
            result.header.file = Some(FileInfo::of(&kind, &path, &bytes));
            docs.save_changed(
                &repo,
                &actor,
                &path,
                version,
                current,
                result,
                Some(bytes),
                "update",
                reason.as_deref(),
            )
        })
        .await
    }

    /// The stored bytes of a document that is not markdown.
    pub async fn content(&self, id: String) -> Result<Content, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (path, version, document) = docs.load(&repo, &id)?;
            if document.header.kind == "forum" {
                return Err(ApiError::BadRequest(
                    "a forum is read through its messages".into(),
                ));
            }
            let Some(file) = document.header.file else {
                return Err(ApiError::BadRequest(
                    "markdown is read as text, from the document".into(),
                ));
            };
            let bytes = repo::read(&repo, &path)?.ok_or(ApiError::Internal)?.1;
            Ok(Content {
                bytes,
                media_type: file.media_type,
                version,
            })
        })
        .await
    }

    /// Moves and deletes need the current version; there is nothing to merge.
    fn check_current(tag: Oid, current: Oid) -> Result<(), ApiError> {
        if tag == current {
            Ok(())
        } else {
            Err(ApiError::PreconditionFailed(
                "the document has changed since you read it".into(),
            ))
        }
    }

    fn move_now(
        &self,
        actor: &Actor,
        id: &str,
        tag: Oid,
        new_path: &str,
        reason: Option<&str>,
    ) -> Result<Moved, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let (path, version, document) = self.load(&repo, id)?;
        Self::check_current(tag, version)?;
        if path == new_path {
            return Ok(Moved {
                document: DocumentView::new(&path, version, document),
                links_rewritten: 0,
            });
        }
        let same_type = document::kind_of(new_path) == document.header.kind
            && document.header.file.as_ref().is_none_or(|file| {
                file.media_type == document::media_type(&document.header.kind, new_path)
            });
        if !same_type {
            return Err(ApiError::BadRequest(
                "a move cannot change the type, so the file keeps its extension".into(),
            ));
        }
        if repo::read(&repo, new_path)?.is_some()
            || repo::read(&repo, &document::header_path(new_path))?.is_some()
        {
            return Err(ApiError::Conflict(
                "a document is already at that path".into(),
            ));
        }
        let now = now();
        let touched = |header: &mut Header| {
            header.updated = now.clone();
            header.updated_by = actor.id.clone();
            header.updated_via = actor.via.clone();
        };
        let mut links_rewritten = 0;

        // Documents that link here are rewritten in the same commit, so no
        // link breaks.
        let linking = {
            let conn = self.index.lock_blocking();
            index::linking_to(&conn, &path, id)?
        };
        let mut others: Vec<(String, Document, String)> = Vec::new();
        for other in linking {
            let (_, content) = repo::read(&repo, &other.path)?.ok_or(ApiError::Internal)?;
            let mut other_document = parse(&content)?;
            if let Some((body, count)) = markdown::rewrite_links(
                &other_document.body,
                (&other.path, &other.path),
                (&path, new_path),
            ) {
                other_document.body = body;
                touched(&mut other_document.header);
                links_rewritten += count;
                let text = other_document.render();
                others.push((other.path, other_document, text));
            }
        }

        // A file that is not markdown has no links of its own; the pages that
        // embed it are fixed in the same commit.
        if document.header.kind != "markdown" {
            return self.move_file(
                &repo,
                actor,
                (&path, new_path),
                document,
                reason,
                others,
                links_rewritten,
            );
        }

        // The document itself keeps pointing at the same places from its new
        // folder. If it has no links to fix, the file is moved as it is, and
        // its version tag stays the same.
        let content = repo::read(&repo, &path)?.ok_or(ApiError::NotFound)?.1;
        let mut moved = document;
        let mut moved_text = None;
        if let Some((body, count)) =
            markdown::rewrite_links(&moved.body, (&path, new_path), (&path, new_path))
        {
            moved.body = body;
            touched(&mut moved.header);
            links_rewritten += count;
            moved_text = Some(moved.render());
        }
        let moved_bytes = moved_text.as_deref().map_or(&content[..], str::as_bytes);

        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: id,
            kind: "move",
            title: &moved.header.title,
            reason,
            merged: false,
        };
        let mut edits = vec![
            repo::Edit::Remove { path: &path },
            repo::Edit::Write {
                path: new_path,
                content: moved_bytes,
            },
        ];
        edits.extend(
            others
                .iter()
                .map(|(other_path, _, text)| repo::Edit::Write {
                    path: other_path,
                    content: text.as_bytes(),
                }),
        );
        let commit = repo::commit(&repo, &edits, &change)?;

        let new_version = repo::read(&repo, new_path)?.ok_or(ApiError::Internal)?.0;
        let mut versions = Vec::new();
        for (other_path, _, _) in &others {
            versions.push(repo::read(&repo, other_path)?.ok_or(ApiError::Internal)?.0);
        }
        self.record(&repo, commit, &change, |conn| {
            index::remove(conn, id)?;
            index::put(conn, new_path, new_version, &moved)?;
            for ((other_path, other_document, _), other_version) in others.iter().zip(&versions) {
                index::put(conn, other_path, *other_version, other_document)?;
            }
            Ok(())
        })?;
        Ok(Moved {
            document: DocumentView::new(new_path, new_version, moved),
            links_rewritten,
        })
    }

    /// Moves a document that is not markdown: its file and its companion, as
    /// they are, with the pages that embed it rewritten in the same commit.
    #[allow(clippy::too_many_arguments)]
    fn move_file(
        &self,
        repo: &Repository,
        actor: &Actor,
        (path, new_path): (&str, &str),
        document: Document,
        reason: Option<&str>,
        others: Vec<(String, Document, String)>,
        links_rewritten: usize,
    ) -> Result<Moved, ApiError> {
        let (old_header, new_header) =
            (document::header_path(path), document::header_path(new_path));
        let content = repo::read(repo, path)?.ok_or(ApiError::Internal)?.1;
        let header = repo::read(repo, &old_header)?.ok_or(ApiError::Internal)?.1;
        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: &document.header.id,
            kind: "move",
            title: &document.header.title,
            reason,
            merged: false,
        };
        let mut edits = vec![
            repo::Edit::Remove { path },
            repo::Edit::Remove { path: &old_header },
            repo::Edit::Write {
                path: new_path,
                content: &content,
            },
            repo::Edit::Write {
                path: &new_header,
                content: &header,
            },
        ];
        edits.extend(
            others
                .iter()
                .map(|(other_path, _, text)| repo::Edit::Write {
                    path: other_path,
                    content: text.as_bytes(),
                }),
        );
        let commit = repo::commit(repo, &edits, &change)?;
        let version = repo::read(repo, &new_header)?.ok_or(ApiError::Internal)?.0;
        let mut versions = Vec::new();
        for (other_path, _, _) in &others {
            versions.push(repo::read(repo, other_path)?.ok_or(ApiError::Internal)?.0);
        }
        self.record(repo, commit, &change, |conn| {
            index::remove(conn, &document.header.id)?;
            index::put(conn, new_path, version, &document)?;
            for ((other_path, other_document, _), other_version) in others.iter().zip(&versions) {
                index::put(conn, other_path, *other_version, other_document)?;
            }
            Ok(())
        })?;
        Ok(Moved {
            document: DocumentView::new(new_path, version, document),
            links_rewritten,
        })
    }

    /// Adds and removes tags on the current version. Nothing to merge, so no
    /// version tag is needed.
    fn tags_now(
        &self,
        actor: &Actor,
        id: &str,
        add: &[String],
        remove: &[String],
        reason: Option<&str>,
    ) -> Result<DocumentView, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let (path, version, current) = self.load(&repo, id)?;
        let mut changed = current.clone();
        changed.header.tags.retain(|tag| !remove.contains(tag));
        for tag in add {
            if !changed.header.tags.contains(tag) {
                changed.header.tags.push(tag.clone());
            }
        }
        if changed.header.tags == current.header.tags {
            return Ok(DocumentView::new(&path, version, current));
        }
        changed.header.updated = now();
        changed.header.updated_by = actor.id.clone();
        changed.header.updated_via = actor.via.clone();
        let version = self.save(&repo, actor, &path, &changed, None, "tags", reason, false)?;
        Ok(DocumentView::new(&path, version, changed))
    }

    fn folder_now(&self, actor: &Actor, path: &str, create: bool) -> Result<(), ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let marker = format!("{path}/{}", repo::FOLDER_MARKER);
        if create {
            if repo::path_in_use(&repo, path)? {
                return Err(ApiError::Conflict(format!("{path} already exists")));
            }
        } else if repo::read(&repo, &marker)?.is_none() {
            return Err(ApiError::NotFound);
        }
        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: "",
            kind: if create { "folder" } else { "unfolder" },
            title: path,
            reason: None,
            merged: false,
        };
        let edit = if create {
            repo::Edit::Write {
                path: &marker,
                content: b"This file keeps an empty folder in the repository.\n",
            }
        } else {
            repo::Edit::Remove { path: &marker }
        };
        repo::commit(&repo, &[edit], &change)?;
        let mut conn = self.index.lock_blocking();
        let tx = conn.transaction()?;
        if create {
            tx.execute("INSERT OR IGNORE INTO folders (path) VALUES (?1)", [path])?;
        } else {
            tx.execute("DELETE FROM folders WHERE path = ?1", [path])?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('head', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [repo::head(&repo)?.id().to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn delete_now(
        &self,
        actor: &Actor,
        id: &str,
        tag: Oid,
        reason: Option<&str>,
    ) -> Result<(), ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let (path, version, document) = self.load(&repo, id)?;
        Self::check_current(tag, version)?;
        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: id,
            kind: "delete",
            title: &document.header.title,
            reason,
            merged: false,
        };
        let header_file = document::header_path(&path);
        let mut edits = vec![repo::Edit::Remove { path: &header_file }];
        if header_file != path {
            edits.push(repo::Edit::Remove { path: &path });
        }
        let commit = repo::commit(&repo, &edits, &change)?;
        self.record(&repo, commit, &change, |conn| index::remove(conn, id))
    }
}

/// Copies a folder and what is in it. Symbolic links are never followed, and
/// a folder that does not exist is nothing to copy.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    std::fs::create_dir_all(to)?;
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// A document read from the latest commit: its header file, and the text of
/// a text type.
pub(crate) fn read_document(
    repo: &Repository,
    path: &str,
) -> Result<Option<(Oid, Document)>, ApiError> {
    let Some((version, bytes)) = repo::read(repo, &document::header_path(path))? else {
        return Ok(None);
    };
    let mut document = parse(&bytes)?;
    if document.header.kind != "markdown" && document::is_text(&document.header.kind) {
        let text = repo::read(repo, path)?.map(|(_, text)| text);
        document.body = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
    } else if document.header.kind == "forum" {
        // Kept for the index, so that moving or tagging a forum keeps its
        // words; `DocumentView` never sends it.
        let bytes = repo::read(repo, path)?.map(|(_, bytes)| bytes);
        document.body = crate::forum::search_text(&bytes.unwrap_or_default());
    }
    Ok(Some((version, document)))
}

/// Checks a file's size and, for the text types, that it is UTF-8. Gives the
/// text of a text type, and nothing for the others.
fn checked_content(kind: &str, content: &[u8]) -> Result<String, ApiError> {
    if content.len() > document::MAX_FILE {
        return Err(ApiError::BadRequest(format!(
            "a file is at most {} MB",
            document::MAX_FILE / 1024 / 1024
        )));
    }
    if !document::is_text(kind) {
        return Ok(String::new());
    }
    String::from_utf8(content.to_vec())
        .map_err(|_| ApiError::BadRequest(format!("a {kind} document must be UTF-8 text")))
}

fn parse(content: &[u8]) -> Result<Document, ApiError> {
    std::str::from_utf8(content)
        .map_err(|err| err.to_string())
        .and_then(Document::parse)
        .map_err(|err| {
            tracing::error!("a stored document cannot be read: {err}");
            ApiError::Internal
        })
}

fn insert_change(
    conn: &Connection,
    at: &str,
    actor: &str,
    recorded: &repo::Recorded,
    commit: &str,
) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO changes (at, actor, via, document, kind, title, reason, commit_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            at,
            actor,
            recorded.via,
            recorded.document,
            recorded.kind,
            recorded.title,
            recorded.reason,
            commit
        ],
    )?;
    Ok(())
}

/// Used by the routes: the JSON body fields that are not "unset".
pub fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}
