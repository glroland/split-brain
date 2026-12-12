//! A document's history, read from the commits. Blocking, like `repo`.
//!
//! A document is followed through the commits by its ID, which is in the
//! header of every version, so a move or a deletion does not lose it.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use git2::{Delta, DiffOptions, Oid, Patch, Repository};

use crate::{document::Document, error::ApiError, repo};

/// Saves by one author closer together than this are shown as one group.
pub const GROUP_WINDOW_SECONDS: i64 = 300;

/// One commit that changed the document.
#[derive(Clone, Debug)]
pub struct Found {
    pub commit: Oid,
    pub seconds: i64,
    pub author: String,
    pub via: Option<String>,
    /// `create`, `update`, `tags`, `move`, `delete` or `restore`, as the
    /// commit says. `links` is a change made to the document only because
    /// another document was moved.
    pub kind: String,
    pub title: String,
    pub reason: Option<String>,
    pub merged: bool,
    /// Where the document is after the commit, and its version tag. Both are
    /// `None` when the commit deleted it.
    pub path: Option<String>,
    pub version: Option<Oid>,
    /// The same before the commit. Both are `None` when it created it.
    pub previous_path: Option<String>,
    pub previous_version: Option<Oid>,
}

/// What a blob says about itself, remembered so each is read once.
#[derive(Clone)]
struct Identity {
    id: String,
    title: String,
}

#[derive(Default)]
pub struct Identities(HashMap<Oid, Option<Identity>>);

impl Identities {
    fn of(&mut self, repo: &Repository, blob: Oid) -> Option<Identity> {
        self.0
            .entry(blob)
            .or_insert_with(|| {
                let blob = repo.find_blob(blob).ok()?;
                let text = std::str::from_utf8(blob.content()).ok()?;
                let header = Document::parse(text).ok()?.header;
                Some(Identity {
                    id: header.id,
                    title: header.title,
                })
            })
            .clone()
    }

    /// Whether the blob is a version of the document.
    pub fn is(&mut self, repo: &Repository, blob: Oid, id: &str) -> bool {
        self.of(repo, blob).is_some_and(|found| found.id == id)
    }
}

/// Whether the path is a file that holds a document's header.
fn is_markdown(path: Option<&Path>) -> bool {
    path.and_then(Path::to_str).is_some_and(|path| {
        let path = path.to_lowercase();
        path.ends_with(".md") || path.ends_with(crate::document::COMPANION)
    })
}

/// The commit's changes against its first parent (or nothing, for the first
/// commit).
fn changes<'r>(repo: &'r Repository, commit: &git2::Commit) -> Result<git2::Diff<'r>, ApiError> {
    let tree = commit.tree()?;
    let parent = commit
        .parent(0)
        .ok()
        .map(|parent| parent.tree())
        .transpose()?;
    Ok(repo.diff_tree_to_tree(parent.as_ref(), Some(&tree), Some(&mut DiffOptions::new()))?)
}

/// Follows one document back through the history, newest commit first.
pub struct Walker<'r> {
    repo: &'r Repository,
    id: &'r str,
    /// Paths the document is known to have had. A commit that changes one of
    /// them is looked at even if it names another document.
    tracked: HashSet<String>,
    identities: Identities,
}

impl<'r> Walker<'r> {
    /// `path` is where the document is now, if it exists.
    pub fn new(repo: &'r Repository, id: &'r str, path: Option<String>) -> Self {
        Self {
            repo,
            id,
            tracked: path.into_iter().collect(),
            identities: Identities::default(),
        }
    }

    /// Calls `each` for every commit that changed the document, newest first,
    /// until it answers `false`.
    pub fn walk(&mut self, mut each: impl FnMut(Found) -> bool) -> Result<(), ApiError> {
        let mut walk = self.repo.revwalk()?;
        walk.push_head()?;
        walk.set_sorting(git2::Sort::TOPOLOGICAL)?;
        for oid in walk {
            let commit = self.repo.find_commit(oid?)?;
            if let Some(found) = self.examine(&commit)?
                && !each(found)
            {
                break;
            }
        }
        Ok(())
    }

    fn examine(&mut self, commit: &git2::Commit) -> Result<Option<Found>, ApiError> {
        let message = commit.message().unwrap_or_default();
        let recorded = repo::parse_message(message);
        let names_it = recorded
            .as_ref()
            .is_some_and(|recorded| recorded.document == self.id);

        let mut after: Option<(String, Oid)> = None;
        let mut before: Option<(String, Oid)> = None;
        for delta in changes(self.repo, commit)?.deltas() {
            let (old, new) = (delta.old_file(), delta.new_file());
            let status = delta.status();
            let has_after = !matches!(status, Delta::Deleted);
            let has_before = !matches!(status, Delta::Added);
            let touches_tracked = [old.path(), new.path()].into_iter().flatten().any(|path| {
                path.to_str()
                    .is_some_and(|path| self.tracked.contains(path))
            });
            if !(names_it || touches_tracked) {
                continue;
            }
            if has_after
                && is_markdown(new.path())
                && self.identities.is(self.repo, new.id(), self.id)
                && let Some(path) = new.path().and_then(Path::to_str)
            {
                after = Some((path.to_string(), new.id()));
            }
            if has_before
                && is_markdown(old.path())
                && self.identities.is(self.repo, old.id(), self.id)
                && let Some(path) = old.path().and_then(Path::to_str)
            {
                before = Some((path.to_string(), old.id()));
            }
        }
        if after.is_none() && before.is_none() {
            return Ok(None);
        }
        for (path, _) in after.iter().chain(&before) {
            self.tracked.insert(path.clone());
        }
        let title = after
            .iter()
            .chain(&before)
            .find_map(|(_, blob)| self.identities.of(self.repo, *blob))
            .map(|found| found.title)
            .unwrap_or_default();
        let kind = match &recorded {
            Some(recorded) if names_it => recorded.kind.clone(),
            _ => "links".to_string(),
        };
        Ok(Some(Found {
            commit: commit.id(),
            seconds: commit.time().seconds(),
            author: commit.author().name().unwrap_or_default().to_string(),
            via: recorded
                .as_ref()
                .filter(|_| names_it)
                .and_then(|r| r.via.clone()),
            kind,
            title,
            reason: recorded
                .as_ref()
                .filter(|_| names_it)
                .and_then(|r| r.reason.clone()),
            merged: repo::is_merged(message),
            path: after.as_ref().map(|(path, _)| path.clone()),
            version: after.map(|(_, blob)| blob),
            previous_path: before.as_ref().map(|(path, _)| path.clone()),
            previous_version: before.map(|(_, blob)| blob),
        }))
    }
}

/// A group is saves by one author a few minutes apart, with nothing between
/// that is not also such a save. Only plain edits are grouped, so a move, a
/// deletion or a restore always stands on its own.
fn joins(newer: &Found, older: &Found) -> bool {
    let plain = |kind: &str| matches!(kind, "create" | "update" | "tags");
    plain(&newer.kind)
        && plain(&older.kind)
        && newer.author == older.author
        && newer.via == older.via
        && newer.seconds - older.seconds <= GROUP_WINDOW_SECONDS
}

/// Up to `limit` groups of revisions, newest first, starting at the revision
/// named by `cursor`, and the cursor for the next page. The walk stops as soon
/// as the page is full.
pub fn groups(
    walker: &mut Walker,
    cursor: Option<&str>,
    limit: usize,
) -> Result<(Vec<Vec<Found>>, Option<String>), ApiError> {
    let mut groups: Vec<Vec<Found>> = Vec::new();
    let mut next = None;
    let mut started = cursor.is_none();
    walker.walk(|found| {
        if !started {
            if Some(found.commit.to_string().as_str()) != cursor {
                return true;
            }
            started = true;
        }
        if let Some(group) = groups.last_mut()
            && group.last().is_some_and(|last| joins(last, &found))
        {
            group.push(found);
            return true;
        }
        if groups.len() == limit {
            next = Some(found.commit.to_string());
            return false;
        }
        groups.push(vec![found]);
        true
    })?;
    if !started {
        return Err(ApiError::BadRequest(
            "that cursor does not name a revision of this document".into(),
        ));
    }
    Ok((groups, next))
}

/// Every revision, newest first.
pub fn all(walker: &mut Walker) -> Result<Vec<Found>, ApiError> {
    let mut found = Vec::new();
    walker.walk(|revision| {
        found.push(revision);
        true
    })?;
    Ok(found)
}

/// A unified diff of the whole file, header included, from one version to
/// another. A side that is `None` is an empty file, as before a creation.
pub fn diff(
    repo: &Repository,
    old: Option<(&str, Oid)>,
    new: Option<(&str, Oid)>,
) -> Result<String, ApiError> {
    let content = |side: Option<(&str, Oid)>| -> Result<Vec<u8>, ApiError> {
        side.map_or(Ok(Vec::new()), |(_, blob)| {
            Ok(repo.find_blob(blob)?.content().to_vec())
        })
    };
    let (old_text, new_text) = (content(old)?, content(new)?);
    let old_path = old.or(new).map_or("", |side| side.0);
    let new_path = new.or(old).map_or("", |side| side.0);
    let mut patch = Patch::from_buffers(
        &old_text,
        Some(Path::new(old_path)),
        &new_text,
        Some(Path::new(new_path)),
        Some(&mut DiffOptions::new()),
    )?;
    let text = String::from_utf8_lossy(&patch.to_buf()?).into_owned();
    if text.is_empty() && old_path != new_path {
        // The same content in another place: git writes a rename.
        return Ok(format!(
            "diff --git a/{old_path} b/{new_path}\nsimilarity index 100%\nrename from {old_path}\nrename to {new_path}\n"
        ));
    }
    Ok(text)
}

/// The path and version a commit that deleted the document took away.
pub fn deleted_in(
    repo: &Repository,
    commit: Oid,
    id: &str,
) -> Result<Option<(String, Oid)>, ApiError> {
    let commit = repo.find_commit(commit)?;
    let mut identities = Identities::default();
    for delta in changes(repo, &commit)?.deltas() {
        let old = delta.old_file();
        if delta.status() == Delta::Deleted
            && is_markdown(old.path())
            && identities.is(repo, old.id(), id)
            && let Some(path) = old.path().and_then(Path::to_str)
        {
            return Ok(Some((path.to_string(), old.id())));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(kind: &str, author: &str, seconds: i64) -> Found {
        Found {
            commit: Oid::ZERO_SHA1,
            seconds,
            author: author.into(),
            via: None,
            kind: kind.into(),
            title: String::new(),
            reason: None,
            merged: false,
            path: None,
            version: None,
            previous_path: None,
            previous_version: None,
        }
    }

    #[test]
    fn saves_by_one_author_within_five_minutes_join() {
        let newer = found("update", "user:a", 1000);
        assert!(joins(&newer, &found("update", "user:a", 700)));
        assert!(!joins(&newer, &found("update", "user:a", 699)));
        assert!(!joins(&newer, &found("update", "user:b", 990)));
        assert!(joins(&newer, &found("create", "user:a", 990)));
        assert!(joins(&newer, &found("tags", "user:a", 990)));
    }

    #[test]
    fn moves_deletions_and_restores_stand_alone() {
        for kind in ["move", "delete", "restore", "links"] {
            let one = found(kind, "user:a", 1000);
            assert!(!joins(&one, &found("update", "user:a", 990)), "{kind}");
            assert!(!joins(&found("update", "user:a", 1000), &one), "{kind}");
        }
    }

    #[test]
    fn an_app_acting_for_a_person_is_a_different_author_of_the_save() {
        let mut through_app = found("update", "user:a", 1000);
        through_app.via = Some("agent:bot".into());
        assert!(!joins(&through_app, &found("update", "user:a", 990)));
    }
}
