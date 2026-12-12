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

use crate::{
    db::Db,
    document::{self, Document, FORMAT_VERSION, Header},
    error::ApiError,
    repo::{self, Change},
};

pub fn index_migrations() -> Vec<&'static str> {
    vec![
        "CREATE TABLE documents (
             id TEXT PRIMARY KEY,
             path TEXT NOT NULL UNIQUE,
             title TEXT NOT NULL,
             type TEXT NOT NULL,
             status TEXT,
             created TEXT NOT NULL,
             updated TEXT NOT NULL,
             updated_by TEXT NOT NULL,
             version TEXT NOT NULL
         );
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    ]
}

pub fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(time::macros::format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
        ))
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
    pub body: String,
    /// The version tag, also sent as the `ETag`.
    pub version: String,
}

impl DocumentView {
    fn new(path: &str, version: Oid, document: Document) -> Self {
        let Header {
            id,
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
            body: document.body,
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
pub struct Summary {
    pub id: String,
    pub path: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: Option<String>,
    pub created: String,
    pub updated: String,
    pub updated_by: String,
    pub version: String,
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
    pub reason: Option<String>,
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
        let migrations = index_migrations();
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
                let at = time::OffsetDateTime::from_unix_timestamp(seconds)
                    .ok()
                    .and_then(|at| {
                        at.format(time::macros::format_description!(
                            "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
                        ))
                        .ok()
                    })
                    .unwrap_or_default();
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
            rebuild_index(&mut conn, repo, &head)?;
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
    ) -> Result<DocumentView, ApiError> {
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

    pub async fn list(
        &self,
        prefix: String,
        after: Option<String>,
        limit: usize,
    ) -> Result<Vec<Summary>, ApiError> {
        self.index
            .call(move |conn| {
                let mut statement = conn.prepare(
                    "SELECT id, path, title, type, status, created, updated, updated_by, version
                     FROM documents
                     WHERE substr(path, 1, length(?1)) = ?1 AND path > ?2
                     ORDER BY path LIMIT ?3",
                )?;
                let rows = statement.query_map(
                    params![prefix, after.unwrap_or_default(), limit as i64],
                    summary,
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
                let mut statement = conn.prepare(
                    "SELECT id, path, title, type, status, created, updated, updated_by, version
                     FROM documents WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path",
                )?;
                let rows = statement.query_map([&prefix], summary)?;
                let mut folders: Vec<String> = Vec::new();
                let mut documents = Vec::new();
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
                Ok(Folder {
                    path,
                    folders,
                    documents,
                })
            })
            .await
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
        let (version, content) = repo::read(repo, &path)?.ok_or(ApiError::NotFound)?;
        Ok((path, version, parse(&content)?))
    }

    fn create_now(&self, actor: &Actor, new: NewDocument) -> Result<Saved, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        if repo::read(&repo, &new.path)?.is_some() {
            return Err(ApiError::Conflict(
                "a document is already at that path".into(),
            ));
        }
        let now = now();
        let id = uuid::Uuid::now_v7().to_string();
        let document = Document {
            header: Header {
                id: id.clone(),
                kind: "markdown".into(),
                title: new.title,
                tags: new.tags,
                status: new.status,
                source: new.source,
                created: now.clone(),
                created_by: actor.id.clone(),
                created_via: actor.via.clone(),
                updated: now,
                updated_by: actor.id.clone(),
                updated_via: actor.via.clone(),
                fields: new.fields,
            },
            body: new.body,
        };
        let version = self.save(
            &repo,
            actor,
            &new.path,
            &document,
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
        kind: &str,
        reason: Option<&str>,
        merged: bool,
    ) -> Result<Oid, ApiError> {
        let text = document.render();
        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: &document.header.id,
            kind,
            title: &document.header.title,
            reason,
            merged,
        };
        let commit = repo::commit(
            repo,
            &[repo::Edit::Write {
                path,
                content: text.as_bytes(),
            }],
            &change,
        )?;
        let version = repo::read(repo, path)?.ok_or(ApiError::Internal)?.0;
        self.record(repo, commit, &change, |conn| {
            index_document(conn, path, version, &document.header)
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
            "update",
            edit.reason.as_deref(),
            merged,
        )?;
        Ok(Saved {
            document: DocumentView::new(&path, version, result),
            merged,
        })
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
    ) -> Result<DocumentView, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let (path, version, document) = self.load(&repo, id)?;
        Self::check_current(tag, version)?;
        if path == new_path {
            return Ok(DocumentView::new(&path, version, document));
        }
        if repo::read(&repo, new_path)?.is_some() {
            return Err(ApiError::Conflict(
                "a document is already at that path".into(),
            ));
        }
        let change = Change {
            actor: &actor.id,
            via: actor.via.as_deref(),
            document: id,
            kind: "move",
            title: &document.header.title,
            reason,
            merged: false,
        };
        // The file is moved as it is, so its version tag stays the same.
        let content = repo::read(&repo, &path)?.ok_or(ApiError::NotFound)?.1;
        let commit = repo::commit(
            &repo,
            &[
                repo::Edit::Remove { path: &path },
                repo::Edit::Write {
                    path: new_path,
                    content: &content,
                },
            ],
            &change,
        )?;
        self.record(&repo, commit, &change, |conn| {
            conn.execute("DELETE FROM documents WHERE id = ?1", [id])?;
            index_document(conn, new_path, version, &document.header)
        })?;
        Ok(DocumentView::new(new_path, version, document))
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
        let commit = repo::commit(&repo, &[repo::Edit::Remove { path: &path }], &change)?;
        self.record(&repo, commit, &change, |conn| {
            conn.execute("DELETE FROM documents WHERE id = ?1", [id])?;
            Ok(())
        })
    }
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

fn summary(row: &rusqlite::Row) -> rusqlite::Result<Summary> {
    Ok(Summary {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        kind: row.get(3)?,
        status: row.get(4)?,
        created: row.get(5)?,
        updated: row.get(6)?,
        updated_by: row.get(7)?,
        version: row.get(8)?,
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

fn index_document(
    conn: &Connection,
    path: &str,
    version: Oid,
    header: &Header,
) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO documents (id, path, title, type, status, created, updated, updated_by, version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (id) DO UPDATE SET
             path = excluded.path, title = excluded.title, type = excluded.type,
             status = excluded.status, created = excluded.created, updated = excluded.updated,
             updated_by = excluded.updated_by, version = excluded.version",
        params![
            header.id,
            path,
            header.title,
            header.kind,
            header.status,
            header.created,
            header.updated,
            header.updated_by,
            version.to_string()
        ],
    )?;
    Ok(())
}

/// Reads every document in the latest commit into an empty index.
fn rebuild_index(conn: &mut Connection, repo: &Repository, head: &str) -> Result<(), ApiError> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM documents", [])?;
    for (path, version, content) in repo::markdown_files(repo)? {
        match std::str::from_utf8(&content)
            .map_err(|err| err.to_string())
            .and_then(Document::parse)
        {
            Ok(document) => index_document(&tx, &path, version, &document.header)?,
            Err(err) => {
                tracing::warn!("{path} is not a document and is left out of the index: {err}")
            }
        }
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('head', ?1)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [head],
    )?;
    tx.commit()?;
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
