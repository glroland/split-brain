//! A domain's `index.db`: what the API looks up and searches. Everything in
//! it is rebuilt from the repository, so it is safe to delete.

use git2::{Oid, Repository};
use rusqlite::{Connection, params_from_iter, types::Value};
use serde::Serialize;

use crate::{
    document::{self, Document},
    error::ApiError,
    forum, markdown, repo,
};

pub fn migrations() -> Vec<&'static str> {
    vec![
        // Step 3: one row per document.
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
        // Step 4: tags, links and words. The head is forgotten, so the index
        // is filled from the repository the next time it opens.
        "CREATE TABLE tags (
             doc TEXT NOT NULL REFERENCES documents (id) ON DELETE CASCADE,
             tag TEXT NOT NULL,
             PRIMARY KEY (doc, tag)
         );
         CREATE INDEX tags_by_tag ON tags (tag);
         CREATE TABLE links (
             source TEXT NOT NULL REFERENCES documents (id) ON DELETE CASCADE,
             target_path TEXT NOT NULL,
             PRIMARY KEY (source, target_path)
         );
         CREATE INDEX links_by_target ON links (target_path);
         CREATE VIRTUAL TABLE search USING fts5(
             title, body, tags, tokenize = 'porter unicode61 remove_diacritics 2'
         );
         DELETE FROM meta WHERE key = 'head';",
        // Folders made on their own, which hold no document yet.
        "CREATE TABLE folders (path TEXT PRIMARY KEY);
         DELETE FROM meta WHERE key = 'head';",
        // Images and other files a page embeds are links too. The head is
        // forgotten again so the references are found in the existing text.
        "DELETE FROM meta WHERE key = 'head';",
        // Links to documents of any type are tracked, not only to markdown.
        // The head is forgotten once more to find them in the existing text.
        "DELETE FROM meta WHERE key = 'head';",
    ]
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

pub const SUMMARY_COLUMNS: &str =
    "d.id, d.path, d.title, d.type, d.status, d.created, d.updated, d.updated_by, d.version";

pub fn summary(row: &rusqlite::Row) -> rusqlite::Result<Summary> {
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

fn forget_words(conn: &Connection, id: &str) -> Result<(), ApiError> {
    conn.execute(
        "DELETE FROM search WHERE rowid = (SELECT rowid FROM documents WHERE id = ?1)",
        [id],
    )?;
    Ok(())
}

/// Adds a document, or replaces what the index holds about it.
pub fn put(
    conn: &Connection,
    path: &str,
    version: Oid,
    document: &Document,
) -> Result<(), ApiError> {
    let header = &document.header;
    forget_words(conn, &header.id)?;
    conn.execute(
        "INSERT INTO documents (id, path, title, type, status, created, updated, updated_by, version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (id) DO UPDATE SET
             path = excluded.path, title = excluded.title, type = excluded.type,
             status = excluded.status, created = excluded.created, updated = excluded.updated,
             updated_by = excluded.updated_by, version = excluded.version",
        rusqlite::params![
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
    conn.execute("DELETE FROM tags WHERE doc = ?1", [&header.id])?;
    conn.execute("DELETE FROM links WHERE source = ?1", [&header.id])?;
    for tag in &header.tags {
        conn.execute(
            "INSERT OR IGNORE INTO tags (doc, tag) VALUES (?1, ?2)",
            [&header.id, tag],
        )?;
    }
    if header.kind == "markdown" {
        for link in markdown::links(&document.body) {
            if let Some(target) = link.resolve(path) {
                conn.execute(
                    "INSERT OR IGNORE INTO links (source, target_path) VALUES (?1, ?2)",
                    [&header.id, &target],
                )?;
            }
        }
    }
    conn.execute(
        "INSERT INTO search (rowid, title, body, tags)
         VALUES ((SELECT rowid FROM documents WHERE id = ?1), ?2, ?3, ?4)",
        rusqlite::params![
            header.id,
            header.title,
            document.body,
            header.tags.join(" ")
        ],
    )?;
    Ok(())
}

pub fn remove(conn: &Connection, id: &str) -> Result<(), ApiError> {
    forget_words(conn, id)?;
    conn.execute("DELETE FROM documents WHERE id = ?1", [id])?;
    Ok(())
}

/// Reads every document in the latest commit into an empty index.
pub fn rebuild(conn: &mut Connection, repo: &Repository, head: &str) -> Result<(), ApiError> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM search", [])?;
    tx.execute("DELETE FROM documents", [])?;
    tx.execute("DELETE FROM folders", [])?;
    for folder in repo::marked_folders(repo)? {
        tx.execute("INSERT OR IGNORE INTO folders (path) VALUES (?1)", [folder])?;
    }
    for (file, version, content) in repo::header_files(repo)? {
        let Some(path) = document::document_path(&file) else {
            continue;
        };
        match std::str::from_utf8(&content)
            .map_err(|err| err.to_string())
            .and_then(Document::parse)
        {
            Ok(mut document) => {
                // A text file's words are searched, so read them.
                if document.header.kind != "markdown" && document::is_text(&document.header.kind) {
                    let text = repo::read(repo, &path)?.map(|(_, bytes)| bytes);
                    document.body = String::from_utf8_lossy(&text.unwrap_or_default()).into_owned();
                } else if document.header.kind == "forum" {
                    // The words of the messages that are not deleted.
                    let bytes = repo::read(repo, &path)?.map(|(_, bytes)| bytes);
                    document.body = forum::search_text(&bytes.unwrap_or_default());
                }
                put(&tx, &path, version, &document)?
            }
            Err(err) => {
                tracing::warn!("{file} is not a document and is left out of the index: {err}")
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

// ----- questions -----

#[derive(Default)]
pub struct SearchQuery {
    pub q: Option<String>,
    /// Already normalised.
    pub tags: Vec<String>,
    pub any_tag: bool,
    pub kind: Option<String>,
    pub status: Option<String>,
    /// Leaves out documents with this status. Documents with no status stay.
    pub exclude_status: Option<String>,
    /// Inclusive.
    pub updated_after: Option<String>,
    /// Exclusive.
    pub updated_before: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub summary: Summary,
    pub snippet: String,
    /// For a forum, the message that matched, so a link can go to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The words as a query that FTS5 reads literally: each word is a quoted
/// phrase, and all of them must match.
pub fn match_expression(q: &str) -> Option<String> {
    let words: Vec<String> = q
        .split_whitespace()
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub fn search(conn: &Connection, query: &SearchQuery) -> Result<Vec<Hit>, ApiError> {
    let expression = query.q.as_deref().and_then(match_expression);
    let mut args: Vec<Value> = Vec::new();
    let mut sql = format!("SELECT {SUMMARY_COLUMNS}, ");
    if let Some(expression) = &expression {
        sql.push_str(
            "snippet(search, 1, '', '', '…', 16) FROM search
             JOIN documents d ON d.rowid = search.rowid WHERE search MATCH ?",
        );
        args.push(Value::Text(expression.clone()));
    } else {
        sql.push_str("'' FROM documents d WHERE 1 = 1");
    }
    for (column, value) in [("d.type", &query.kind), ("d.status", &query.status)] {
        if let Some(value) = value {
            sql.push_str(&format!(" AND {column} = ?"));
            args.push(Value::Text(value.clone()));
        }
    }
    if let Some(status) = &query.exclude_status {
        sql.push_str(" AND d.status IS NOT ?");
        args.push(Value::Text(status.clone()));
    }
    if let Some(after) = &query.updated_after {
        sql.push_str(" AND d.updated >= ?");
        args.push(Value::Text(after.clone()));
    }
    if let Some(before) = &query.updated_before {
        sql.push_str(" AND d.updated < ?");
        args.push(Value::Text(before.clone()));
    }
    if !query.tags.is_empty() {
        let marks = vec!["?"; query.tags.len()].join(", ");
        if query.any_tag {
            sql.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM tags t WHERE t.doc = d.id AND t.tag IN ({marks}))"
            ));
        } else {
            sql.push_str(&format!(
                " AND (SELECT COUNT(*) FROM tags t WHERE t.doc = d.id AND t.tag IN ({marks})) = {}",
                query.tags.len()
            ));
        }
        args.extend(query.tags.iter().cloned().map(Value::Text));
    }
    sql.push_str(if expression.is_some() {
        " ORDER BY search.rank, d.path"
    } else {
        " ORDER BY d.updated DESC, d.path"
    });
    sql.push_str(" LIMIT ? OFFSET ?");
    args.push(Value::Integer(query.limit as i64));
    args.push(Value::Integer(query.offset as i64));

    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(args), |row| {
        Ok(Hit {
            summary: summary(row)?,
            snippet: row.get(9)?,
            message: None,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Serialize)]
pub struct TagCount {
    pub tag: String,
    pub count: i64,
}

/// Tags in use, with the number of documents using each, in alphabetical
/// order. `after` is the last tag of the previous page.
pub fn tags(
    conn: &Connection,
    prefix: &str,
    after: &str,
    limit: usize,
) -> Result<Vec<TagCount>, ApiError> {
    let mut statement = conn.prepare(
        "SELECT tag, COUNT(*) FROM tags
         WHERE substr(tag, 1, length(?1)) = ?1 AND tag > ?2
         GROUP BY tag ORDER BY tag LIMIT ?3",
    )?;
    let rows = statement.query_map(rusqlite::params![prefix, after, limit as i64], |row| {
        Ok(TagCount {
            tag: row.get(0)?,
            count: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Documents that link to the one at `path`, other than `except`.
pub fn linking_to(conn: &Connection, path: &str, except: &str) -> Result<Vec<Summary>, ApiError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {SUMMARY_COLUMNS} FROM links l JOIN documents d ON d.id = l.source
         WHERE l.target_path = ?1 AND d.id != ?2 ORDER BY d.path"
    ))?;
    let rows = statement.query_map([path, except], summary)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Dates for the `updated_after` and `updated_before` filters: a day, or a
/// full UTC time.
pub fn clean_date(text: &str) -> Result<String, ApiError> {
    let valid = text.len() >= 10
        && text.len() <= 20
        && text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || "-:TZ".contains(c));
    if valid {
        Ok(text.to_string())
    } else {
        Err(ApiError::BadRequest(
            "a date is YYYY-MM-DD, or a UTC time such as 2026-12-11T09:15:00Z".into(),
        ))
    }
}

pub fn clean_filter(kind: &str, value: &str) -> Result<String, ApiError> {
    if value.is_empty() || value.len() > 50 || value.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(format!("{kind} is not usable")));
    }
    Ok(value.to_string())
}
