//! History, restore, the trash, the change list and permanent removal. These
//! take the same write lock as every other change.

use super::*;
use crate::{
    removal,
    revisions::{self, Found, Walker},
    store,
};

#[derive(Serialize)]
pub struct Revision {
    pub commit: String,
    pub at: String,
    pub author: String,
    pub via: Option<String>,
    pub kind: String,
    pub title: String,
    pub reason: Option<String>,
    pub merged: bool,
    pub path: Option<String>,
    pub previous_path: Option<String>,
    /// The version tag after this save, absent for a deletion.
    pub version: Option<String>,
    pub previous_version: Option<String>,
    /// A unified diff of the whole file, header included.
    pub diff: String,
}

/// Saves by one author within five minutes of each other. A group of one is
/// a single revision.
#[derive(Serialize)]
pub struct Group {
    pub author: String,
    /// Filled in by the route, for a domain admin in the web app only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_email: Option<String>,
    pub via: Option<String>,
    pub from: String,
    pub to: String,
    pub revisions: Vec<Revision>,
    /// What the whole group changed, when it holds more than one revision.
    pub diff: Option<String>,
}

#[derive(Serialize)]
pub struct RevisionPage {
    pub items: Vec<Group>,
    pub next: Option<String>,
}

#[derive(Serialize)]
pub struct TrashEntry {
    pub id: String,
    pub title: String,
    /// Where it was, which is where a restore puts it back.
    pub path: Option<String>,
    /// Its last version tag.
    pub version: Option<String>,
    pub deleted: String,
    pub deleted_by: String,
    pub deleted_via: Option<String>,
    pub reason: Option<String>,
    /// Pass the last one as `cursor` to continue.
    pub seq: i64,
}

/// One change, as a reader sees it: no commit, and never a document that was
/// permanently removed.
#[derive(Serialize)]
pub struct UpdateEntry {
    /// The bookmark: pass the last one as `after` to continue.
    pub seq: i64,
    pub at: String,
    pub actor: String,
    pub via: Option<String>,
    pub document: String,
    pub kind: String,
    pub title: String,
    pub reason: Option<String>,
}

#[derive(Default)]
pub struct UpdateFilter {
    /// Exclusive: changes after this sequence number.
    pub after: Option<i64>,
    /// Inclusive: changes at or after this day or time.
    pub since: Option<String>,
    pub document: Option<String>,
    pub limit: usize,
    /// Latest first, rather than oldest first.
    pub newest: bool,
}

#[derive(Default)]
pub struct ChangeFilter {
    /// Inclusive.
    pub after: Option<String>,
    /// Exclusive.
    pub before: Option<String>,
    /// Every name of the one author asked for; empty for any author.
    pub authors: Vec<String>,
    /// The sequence number of the last change of the previous page.
    pub cursor: Option<i64>,
    pub limit: usize,
}

#[derive(Serialize)]
pub struct ChangeEntry {
    pub seq: i64,
    pub at: String,
    pub actor: String,
    pub via: Option<String>,
    pub document: String,
    pub kind: String,
    /// Blank for a document that was permanently removed.
    pub title: String,
    pub reason: Option<String>,
    pub commit: Option<String>,
    pub removed: bool,
}

/// Where a document is: in the folder, or only in history.
enum Standing {
    Live(String),
    Deleted,
}

impl Docs {
    pub async fn revisions(
        &self,
        id: String,
        cursor: Option<String>,
        limit: usize,
    ) -> Result<RevisionPage, ApiError> {
        self.run(move |docs| docs.revisions_now(&id, cursor.as_deref(), limit))
            .await
    }

    pub async fn trash(
        &self,
        cursor: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrashEntry>, ApiError> {
        self.run(move |docs| docs.trash_now(cursor, limit)).await
    }

    /// The number of documents in the trash: the same rows as `trash`, counted.
    pub async fn trash_count(&self) -> Result<i64, ApiError> {
        self.state
            .call(|conn| {
                Ok(conn.query_row(
                    "SELECT COUNT(*) FROM changes c
                     WHERE c.kind = 'delete' AND c.removed = 0
                       AND c.seq = (SELECT MAX(seq) FROM changes WHERE document = c.document)",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
    }

    /// Brings back a version, or a deleted document. The flag says whether
    /// the document had been deleted.
    pub async fn restore(
        &self,
        actor: Actor,
        id: String,
        version: Option<Oid>,
        reason: Option<String>,
    ) -> Result<(DocumentView, bool), ApiError> {
        self.run(move |docs| docs.restore_now(&actor, &id, version, reason.as_deref()))
            .await
    }

    pub async fn changes(&self, filter: ChangeFilter) -> Result<Vec<ChangeEntry>, ApiError> {
        self.state.call(move |conn| changes(conn, &filter)).await
    }

    /// Changes from a bookmark or a date, for a reader to follow.
    pub async fn updates(&self, filter: UpdateFilter) -> Result<Vec<UpdateEntry>, ApiError> {
        self.state
            .call(move |conn| {
                let mut sql = String::from(
                    "SELECT seq, at, actor, via, document, kind, title, reason
                     FROM changes WHERE removed = 0 AND seq > ?",
                );
                let mut args: Vec<rusqlite::types::Value> = vec![filter.after.unwrap_or(0).into()];
                if let Some(since) = &filter.since {
                    sql.push_str(" AND at >= ?");
                    args.push(since.clone().into());
                }
                if let Some(document) = &filter.document {
                    sql.push_str(" AND document = ?");
                    args.push(document.clone().into());
                }
                sql.push_str(if filter.newest {
                    " ORDER BY seq DESC LIMIT ?"
                } else {
                    " ORDER BY seq ASC LIMIT ?"
                });
                args.push((filter.limit as i64).into());
                let mut statement = conn.prepare(&sql)?;
                let rows = statement.query_map(rusqlite::params_from_iter(args), |row| {
                    Ok(UpdateEntry {
                        seq: row.get(0)?,
                        at: row.get(1)?,
                        actor: row.get(2)?,
                        via: row.get(3)?,
                        document: row.get(4)?,
                        kind: row.get(5)?,
                        title: row.get(6)?,
                        reason: row.get(7)?,
                    })
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The sequence number of the latest change, or 0 for none yet.
    pub async fn latest_change(&self) -> Result<i64, ApiError> {
        self.state
            .call(|conn| {
                Ok(
                    conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes", [], |row| {
                        row.get(0)
                    })?,
                )
            })
            .await
    }

    /// Removes the document from history and indexes for good. `system` holds
    /// the list of removed IDs.
    pub async fn remove_permanently(
        &self,
        system: &Db,
        actor: String,
        id: String,
    ) -> Result<(), ApiError> {
        let known = id.clone();
        self.run(move |docs| docs.standing(&known).map(|_| ()))
            .await?;
        // Written first: if the rewrite is interrupted, a restore from a
        // backup still removes the document.
        let listed = id.clone();
        system
            .call(move |conn| {
                conn.execute(
                    "INSERT OR IGNORE INTO removed_documents (id) VALUES (?1)",
                    [&listed],
                )?;
                Ok(())
            })
            .await?;
        self.run(move |docs| docs.remove_now(&actor, &id)).await
    }

    // ----- the work -----

    fn standing(&self, id: &str) -> Result<Standing, ApiError> {
        match self.path_of(id) {
            Ok(path) => return Ok(Standing::Live(path)),
            Err(ApiError::NotFound) => {}
            Err(other) => return Err(other),
        }
        let known: bool = self.state.lock_blocking().query_row(
            "SELECT EXISTS (SELECT 1 FROM changes WHERE document = ?1 AND removed = 0)",
            [id],
            |row| row.get(0),
        )?;
        if known {
            Ok(Standing::Deleted)
        } else {
            Err(ApiError::NotFound)
        }
    }

    fn live_path(standing: &Standing) -> Option<String> {
        match standing {
            Standing::Live(path) => Some(path.clone()),
            Standing::Deleted => None,
        }
    }

    fn revisions_now(
        &self,
        id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<RevisionPage, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        if let Some(path) = Self::live_path(&self.standing(id)?)
            && read_document(&repo, &path)?.is_some_and(|(_, found)| found.header.kind == "forum")
        {
            return Err(ApiError::BadRequest(
                "a forum has no history screen: its messages are in the forum".into(),
            ));
        }
        let start = Self::live_path(&self.standing(id)?).map(|path| document::header_path(&path));
        let (groups, next) = revisions::groups(&mut Walker::new(&repo, id, start), cursor, limit)?;
        let items = groups
            .iter()
            .map(|group| group_view(&repo, group))
            .collect::<Result<_, _>>()?;
        Ok(RevisionPage { items, next })
    }

    fn trash_now(&self, cursor: Option<i64>, limit: usize) -> Result<Vec<TrashEntry>, ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let rows: Vec<(TrashEntry, Option<String>)> = {
            let conn = self.state.lock_blocking();
            let mut statement = conn.prepare(
                "SELECT c.seq, c.at, c.actor, c.via, c.document, c.title, c.reason, c.commit_id
                 FROM changes c
                 WHERE c.kind = 'delete' AND c.removed = 0 AND c.seq < ?1
                   AND c.seq = (SELECT MAX(seq) FROM changes WHERE document = c.document)
                 ORDER BY c.seq DESC LIMIT ?2",
            )?;
            let rows =
                statement.query_map(params![cursor.unwrap_or(i64::MAX), limit as i64], |row| {
                    Ok((
                        TrashEntry {
                            seq: row.get(0)?,
                            deleted: row.get(1)?,
                            deleted_by: row.get(2)?,
                            deleted_via: row.get(3)?,
                            id: row.get(4)?,
                            title: row.get(5)?,
                            reason: row.get(6)?,
                            path: None,
                            version: None,
                        },
                        row.get(7)?,
                    ))
                })?;
            rows.collect::<Result<_, _>>()?
        };
        let mut entries = Vec::new();
        for (mut entry, commit) in rows {
            if let Some(commit) = commit.and_then(|commit| Oid::from_str(&commit).ok())
                && let Some((path, version)) = revisions::deleted_in(&repo, commit, &entry.id)?
            {
                entry.path = document::document_path(&path);
                entry.version = Some(version.to_string());
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    fn restore_now(
        &self,
        actor: &Actor,
        id: &str,
        version: Option<Oid>,
        reason: Option<&str>,
    ) -> Result<(DocumentView, bool), ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        let standing = self.standing(id)?;
        let found = revisions::all(&mut Walker::new(
            &repo,
            id,
            Self::live_path(&standing).map(|path| document::header_path(&path)),
        ))?;
        let not_a_version =
            || ApiError::BadRequest("that is not a version of this document".into());

        let (path, version, was_deleted) = match standing {
            Standing::Live(path) => {
                let version = version
                    .ok_or_else(|| ApiError::BadRequest("say which version to restore".into()))?;
                if !found
                    .iter()
                    .any(|revision| revision.version == Some(version))
                {
                    return Err(not_a_version());
                }
                let (current, existing) = read_document(&repo, &path)?.ok_or(ApiError::NotFound)?;
                if existing.header.kind == "forum" {
                    return Err(ApiError::BadRequest(
                        "an old version of a forum is not restored: it would bring back deleted messages".into(),
                    ));
                }
                if current == version {
                    // Nothing to do: no commit.
                    return Ok((DocumentView::new(&path, current, existing), false));
                }
                (path, version, false)
            }
            Standing::Deleted => {
                let deletion = found
                    .first()
                    .filter(|revision| revision.kind == "delete")
                    .ok_or(ApiError::NotFound)?;
                let (Some(path), Some(last)) = (
                    deletion
                        .previous_path
                        .as_deref()
                        .and_then(document::document_path),
                    deletion.previous_version,
                ) else {
                    return Err(ApiError::Internal);
                };
                let version = version.unwrap_or(last);
                if version != last
                    && !found
                        .iter()
                        .any(|revision| revision.version == Some(version))
                {
                    return Err(not_a_version());
                }
                if repo::path_in_use(&repo, &path)?
                    || repo::path_in_use(&repo, &document::header_path(&path))?
                {
                    return Err(ApiError::Conflict(
                        "something is now at the document's original path".into(),
                    ));
                }
                (path, version, true)
            }
        };

        let content = repo::blob(&repo, version).ok_or(ApiError::Internal)?;
        let mut document = parse(&content)?;
        // A file other than markdown is read as it was in the commit that
        // made that version.
        let mut bytes = None;
        if document.header.kind != "markdown" {
            let held = found
                .iter()
                .find(|revision| revision.version == Some(version))
                .and_then(|revision| {
                    let there = document::document_path(revision.path.as_deref()?)?;
                    repo::read_at(&repo, revision.commit, &there)
                })
                .ok_or(ApiError::Internal)?;
            if document::is_text(&document.header.kind) {
                document.body = String::from_utf8_lossy(&held).into_owned();
            } else if document.header.kind == "forum" {
                document.body = crate::forum::search_text(&held);
            }
            bytes = Some(held);
        }
        document.header.updated = now();
        document.header.updated_by = actor.id.clone();
        document.header.updated_via = actor.via.clone();
        let saved = self.save(
            &repo,
            actor,
            &path,
            &document,
            bytes.as_deref(),
            "restore",
            reason,
            false,
        )?;
        Ok((DocumentView::new(&path, saved, document), was_deleted))
    }

    fn remove_now(&self, actor: &str, id: &str) -> Result<(), ApiError> {
        let _guard = lock(&self.write);
        let repo = self.repo()?;
        self.standing(id)?;
        let rewrite = removal::rewrite(&repo, id)?;

        // The log and a note that the branch has yet to move go in together,
        // so an interrupted removal is finished at the next start.
        {
            let mut conn = self.state.lock_blocking();
            conn.pragma_update(None, "secure_delete", true)?;
            let tx = conn.transaction()?;
            removal::record(&tx, id, rewrite.as_ref())?;
            if let Some(rewrite) = &rewrite {
                tx.execute(
                    "INSERT INTO meta (key, value) VALUES ('pending_head', ?1)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    [rewrite.head.to_string()],
                )?;
            }
            let detail = rewrite.as_ref().map_or("not in history".to_string(), |r| {
                format!(
                    "{} commits rewritten, {} dropped",
                    r.replaced.len(),
                    r.dropped.len()
                )
            });
            store::audit(&tx, actor, "document.removed", id, &detail)?;
            tx.commit()?;
        }
        if let Some(rewrite) = &rewrite {
            removal::finish(&repo, rewrite.head)?;
        }

        // Out of the index, and out of the file's free pages too.
        {
            let mut conn = self.index.lock_blocking();
            conn.pragma_update(None, "secure_delete", true)?;
            let tx = conn.transaction()?;
            index::remove(&tx, id)?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('head', ?1)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [repo::head(&repo)?.id().to_string()],
            )?;
            tx.commit()?;
            conn.execute("INSERT INTO search (search) VALUES ('optimize')", [])?;
            scrub_file(&conn)?;
        }
        let conn = self.state.lock_blocking();
        conn.execute("DELETE FROM meta WHERE key = 'pending_head'", [])?;
        scrub_file(&conn)
    }

    /// Finishes a removal that was interrupted after its change log was
    /// updated. The index is refilled afterwards, because its head is behind.
    pub(super) fn finish_pending_removal(&self, repo: &Repository) -> Result<(), ApiError> {
        let pending: Option<String> = self
            .state
            .lock_blocking()
            .query_row(
                "SELECT value FROM meta WHERE key = 'pending_head'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let Some(head) = pending else {
            return Ok(());
        };
        let head = Oid::from_str(&head).map_err(|_| ApiError::Internal)?;
        tracing::warn!("finishing a permanent removal that was interrupted");
        removal::finish(repo, head)?;
        let conn = self.state.lock_blocking();
        conn.execute("DELETE FROM meta WHERE key = 'pending_head'", [])?;
        scrub_file(&conn)
    }
}

/// Rewrites the database file without its free pages and empties the
/// write-ahead log, so text deleted earlier does not linger in either.
pub(crate) fn scrub_file(conn: &Connection) -> Result<(), ApiError> {
    conn.execute_batch("VACUUM")?;
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

fn revision_view(repo: &Repository, found: &Found) -> Result<Revision, ApiError> {
    let diff = revisions::diff(
        repo,
        found.previous_path.as_deref().zip(found.previous_version),
        found.path.as_deref().zip(found.version),
    )?;
    Ok(Revision {
        commit: found.commit.to_string(),
        at: iso(found.seconds),
        author: found.author.clone(),
        via: found.via.clone(),
        kind: found.kind.clone(),
        title: found.title.clone(),
        reason: found.reason.clone(),
        merged: found.merged,
        path: found.path.as_deref().and_then(document::document_path),
        previous_path: found
            .previous_path
            .as_deref()
            .and_then(document::document_path),
        version: found.version.map(|version| version.to_string()),
        previous_version: found.previous_version.map(|version| version.to_string()),
        diff,
    })
}

/// `group` is newest first.
fn group_view(repo: &Repository, group: &[Found]) -> Result<Group, ApiError> {
    let (newest, oldest) = (&group[0], &group[group.len() - 1]);
    let diff = if group.len() > 1 {
        Some(revisions::diff(
            repo,
            oldest.previous_path.as_deref().zip(oldest.previous_version),
            newest.path.as_deref().zip(newest.version),
        )?)
    } else {
        None
    };
    Ok(Group {
        author: newest.author.clone(),
        author_email: None,
        via: newest.via.clone(),
        from: iso(oldest.seconds),
        to: iso(newest.seconds),
        revisions: group
            .iter()
            .map(|found| revision_view(repo, found))
            .collect::<Result<_, _>>()?,
        diff,
    })
}

fn changes(conn: &mut Connection, filter: &ChangeFilter) -> Result<Vec<ChangeEntry>, ApiError> {
    let mut sql = String::from(
        "SELECT seq, at, actor, via, document, kind, title, reason, commit_id, removed
         FROM changes WHERE seq < ?",
    );
    let mut args: Vec<rusqlite::types::Value> = vec![filter.cursor.unwrap_or(i64::MAX).into()];
    for (clause, value) in [
        (" AND at >= ?", &filter.after),
        (" AND at < ?", &filter.before),
    ] {
        if let Some(value) = value {
            sql.push_str(clause);
            args.push(value.clone().into());
        }
    }
    if !filter.authors.is_empty() {
        let marks = vec!["?"; filter.authors.len()].join(", ");
        sql.push_str(&format!(" AND actor IN ({marks})"));
        args.extend(filter.authors.iter().map(|author| author.clone().into()));
    }
    sql.push_str(" ORDER BY seq DESC LIMIT ?");
    args.push((filter.limit as i64).into());
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(args), |row| {
        Ok(ChangeEntry {
            seq: row.get(0)?,
            at: row.get(1)?,
            actor: row.get(2)?,
            via: row.get(3)?,
            document: row.get(4)?,
            kind: row.get(5)?,
            title: row.get(6)?,
            reason: row.get(7)?,
            commit: row.get(8)?,
            removed: row.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
