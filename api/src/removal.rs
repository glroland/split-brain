//! Permanent removal: rewriting a repository's history without one document,
//! and pruning what is left unreachable. libgit2 has no filter-branch, so the
//! commits are replayed here.
//!
//! The steps are separate so that the live API (which must survive a crash
//! between them) and the restore command (which runs offline) can share them:
//! `rewrite` makes new commits and changes nothing that exists, `record`
//! updates the change log, and `finish` moves the branch and prunes.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use git2::{Index, ObjectType, Oid, Repository};
use rusqlite::{Connection, params};

use crate::{error::ApiError, repo, revisions::Identities};

/// The new history, written but not yet in use.
pub struct Rewrite {
    pub old_head: Oid,
    pub head: Oid,
    /// Commits that were replaced, with their replacements.
    pub replaced: Vec<(Oid, Oid)>,
    /// Commits that changed nothing but the document, and are gone.
    pub dropped: Vec<Oid>,
}

/// The message of a commit that names the removed document but also changed
/// something else, so it cannot be dropped. The title and reason are gone.
fn scrubbed(kind: &str, id: &str) -> String {
    format!("{kind}: \n\nDocument: {id}\nChange: {kind}\n")
}

/// Makes a copy of the history without the document, or `None` if the
/// document never appears in it. A path the document held is cleared only in
/// the commits where the file there is the document, so a document that later
/// took the same path is left alone.
pub fn rewrite(repo: &Repository, id: &str) -> Result<Option<Rewrite>, ApiError> {
    refuse_unsupported(repo)?;
    let mut identities = Identities::default();

    let mut commits = {
        let mut walk = repo.revwalk()?;
        walk.push_head()?;
        walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE)?;
        walk.collect::<Result<Vec<_>, _>>()?
    };
    commits.dedup();

    // Every path the document has had, in any commit.
    let mut paths: HashSet<String> = HashSet::new();
    for oid in &commits {
        let commit = repo.find_commit(*oid)?;
        let tree = commit.tree()?;
        let parent = commit.parent(0).ok().map(|p| p.tree()).transpose()?;
        let diff = repo.diff_tree_to_tree(parent.as_ref(), Some(&tree), None)?;
        for delta in diff.deltas() {
            for side in [delta.old_file(), delta.new_file()] {
                if let Some(path) = side.path().and_then(Path::to_str)
                    && (path.to_lowercase().ends_with(".md")
                        || path.to_lowercase().ends_with(crate::document::COMPANION))
                    && !side.id().is_zero()
                    && identities.is(repo, side.id(), id)
                {
                    paths.insert(path.to_string());
                }
            }
        }
    }
    if paths.is_empty() {
        return Ok(None);
    }

    let mut mapped: HashMap<Oid, Oid> = HashMap::new();
    let mut replaced = Vec::new();
    let mut dropped = Vec::new();
    for oid in commits {
        let commit = repo.find_commit(oid)?;
        let tree = commit.tree()?;

        // The tree without the document.
        let mut found_here = false;
        for path in &paths {
            if let Ok(entry) = tree.get_path(Path::new(path))
                && entry.kind() == Some(ObjectType::Blob)
                && identities.is(repo, entry.id(), id)
            {
                found_here = true;
            }
        }
        let new_tree = if found_here {
            let mut index = Index::new()?;
            index.read_tree(&tree)?;
            for path in &paths {
                if let Ok(entry) = tree.get_path(Path::new(path))
                    && entry.kind() == Some(ObjectType::Blob)
                    && identities.is(repo, entry.id(), id)
                {
                    index.remove_path(Path::new(path))?;
                    // The file a companion describes goes with it.
                    if let Some(content) = path.strip_suffix(crate::document::COMPANION)
                        && index.get_path(Path::new(content), 0).is_some()
                    {
                        index.remove_path(Path::new(content))?;
                    }
                }
            }
            index.write_tree_to(repo)?
        } else {
            tree.id()
        };

        let mut parents: Vec<git2::Commit> = Vec::new();
        for parent in commit.parents() {
            let new_id = mapped.get(&parent.id()).copied().unwrap_or(parent.id());
            if !parents.iter().any(|known| known.id() == new_id) {
                parents.push(repo.find_commit(new_id)?);
            }
        }

        let message = commit.message().unwrap_or_default();
        let names_it = repo::parse_message(message).filter(|recorded| recorded.document == id);
        let new_message = match &names_it {
            Some(recorded) => scrubbed(&recorded.kind, id),
            None => message.to_string(),
        };

        // Nothing left of a commit that only changed the document.
        if found_here
            && parents
                .first()
                .is_some_and(|parent| parent.tree_id() == new_tree)
        {
            mapped.insert(oid, parents[0].id());
            dropped.push(oid);
            continue;
        }

        let unchanged = new_tree == commit.tree_id()
            && new_message == message
            && parents.iter().map(git2::Commit::id).eq(commit.parent_ids());
        let new_id = if unchanged {
            oid
        } else {
            let new_tree = repo.find_tree(new_tree)?;
            let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
            repo.commit(
                None,
                &commit.author(),
                &commit.committer(),
                &new_message,
                &new_tree,
                &parent_refs,
            )?
        };
        if new_id != oid {
            replaced.push((oid, new_id));
        }
        mapped.insert(oid, new_id);
    }

    let old_head = repo::head(repo)?.id();
    Ok(Some(Rewrite {
        old_head,
        head: mapped[&old_head],
        replaced,
        dropped,
    }))
}

/// A repository this code cannot clean: it would leave the removed content
/// behind without saying so.
fn refuse_unsupported(repo: &Repository) -> Result<(), ApiError> {
    let head = repo.find_reference("HEAD")?;
    let branch = head.symbolic_target().ok().flatten().map(str::to_string);
    for reference in repo.references()? {
        let reference = reference?;
        let name = reference.name().ok().map(str::to_string);
        if name != branch {
            tracing::error!("permanent removal needs a repository with one branch; found {name:?}");
            return Err(ApiError::Conflict(
                "the repository has branches or tags other than the one in use".into(),
            ));
        }
    }
    let packs = repo.path().join("objects").join("pack");
    let has_pack = std::fs::read_dir(&packs).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "pack"))
    });
    if has_pack {
        tracing::error!("permanent removal does not support a repository with pack files");
        return Err(ApiError::Conflict(
            "the repository has pack files, which cannot be cleaned".into(),
        ));
    }
    Ok(())
}

/// Updates the change log for the rewrite: the commit IDs, and the document's
/// own rows, which keep their place but lose their titles and reasons. The
/// caller sets `secure_delete` first, so that overwritten text does not stay
/// readable in the file.
pub fn record(conn: &Connection, id: &str, rewrite: Option<&Rewrite>) -> Result<(), ApiError> {
    if let Some(rewrite) = rewrite {
        for (old, new) in &rewrite.replaced {
            conn.execute(
                "UPDATE changes SET commit_id = ?2 WHERE commit_id = ?1",
                params![old.to_string(), new.to_string()],
            )?;
        }
        for old in &rewrite.dropped {
            conn.execute(
                "UPDATE changes SET commit_id = NULL WHERE commit_id = ?1",
                [old.to_string()],
            )?;
        }
    }
    conn.execute(
        "UPDATE changes SET title = '', reason = NULL, removed = 1 WHERE document = ?1",
        [id],
    )?;
    Ok(())
}

/// Makes the new history the real one and removes what is left behind: the
/// working folder, the reflog, and every object no branch reaches.
pub fn finish(repo: &Repository, head: Oid) -> Result<(), ApiError> {
    let reference = repo.find_reference("HEAD")?;
    let branch = reference
        .symbolic_target()?
        .ok_or(ApiError::Internal)?
        .to_string();
    if repo::head(repo)?.id() != head {
        repo.reference(&branch, head, true, "")?;
    }
    repo::discard_uncommitted(repo)?;
    if let Some(root) = repo.workdir() {
        remove_empty_folders(root);
    }
    // The reflog names the old commits.
    let logs = repo.path().join("logs");
    if logs.exists() {
        std::fs::remove_dir_all(&logs)?;
    }
    prune(repo)?;
    Ok(())
}

fn remove_empty_folders(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && entry.file_name() != ".git" {
            remove_empty_folders(&path);
            // Fails, harmlessly, if the folder still holds something.
            let _ = std::fs::remove_dir(&path);
        }
    }
}

/// Deletes every object that no branch reaches. libgit2 writes only loose
/// objects, and `refuse_unsupported` has already refused a repository with
/// packs, so each object is a file.
pub fn prune(repo: &Repository) -> Result<usize, ApiError> {
    let mut reachable: HashSet<Oid> = HashSet::new();
    let mut walk = repo.revwalk()?;
    walk.push_head()?;
    for oid in walk {
        let commit = repo.find_commit(oid?)?;
        reachable.insert(commit.id());
        keep_tree(repo, commit.tree_id(), &mut reachable)?;
    }
    let mut unreachable = Vec::new();
    repo.odb()?.foreach(|oid| {
        if !reachable.contains(oid) {
            unreachable.push(*oid);
        }
        true
    })?;
    let objects = repo.path().join("objects");
    for oid in &unreachable {
        let hex = oid.to_string();
        let folder = objects.join(&hex[..2]);
        match std::fs::remove_file(folder.join(&hex[2..])) {
            Ok(()) => {
                let _ = std::fs::remove_dir(&folder);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(unreachable.len())
}

fn keep_tree(repo: &Repository, tree: Oid, reachable: &mut HashSet<Oid>) -> Result<(), ApiError> {
    if !reachable.insert(tree) {
        return Ok(());
    }
    for entry in repo.find_tree(tree)?.iter() {
        match entry.kind() {
            Some(ObjectType::Tree) => keep_tree(repo, entry.id(), reachable)?,
            _ => {
                reachable.insert(entry.id());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::{Change, Edit, commit, open_or_init, read};

    fn document(id: &str, title: &str) -> String {
        format!(
            "---\nid: {id}\ntype: markdown\ntitle: {title}\ncreated: 2026-12-10T14:02:00Z\ncreated_by: user:a\nupdated: 2026-12-10T14:02:00Z\nupdated_by: user:a\n---\n{title} body\n"
        )
    }

    fn save(repo: &Repository, id: &str, path: &str, title: &str, kind: &str) -> Oid {
        commit(
            repo,
            &[Edit::Write {
                path,
                content: document(id, title).as_bytes(),
            }],
            &Change {
                actor: "user:a",
                via: None,
                document: id,
                kind,
                title,
                reason: Some("a private reason"),
                merged: false,
            },
        )
        .unwrap()
    }

    fn temp() -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("split-brain-removal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_document_leaves_every_commit_and_every_object() {
        let dir = temp();
        let repo = open_or_init(&dir.join("repo")).unwrap();
        let (keep, gone) = ("keep-1", "gone-1");
        save(&repo, keep, "keep.md", "Kept title", "create");
        let first = save(&repo, gone, "notes/secret.md", "Secret title", "create");
        save(&repo, gone, "notes/secret.md", "Secret title two", "update");
        // Moved, and then another document takes the old path.
        commit(
            &repo,
            &[
                Edit::Remove {
                    path: "notes/secret.md",
                },
                Edit::Write {
                    path: "moved/secret.md",
                    content: document(gone, "Secret title two").as_bytes(),
                },
            ],
            &Change {
                actor: "user:a",
                via: None,
                document: gone,
                kind: "move",
                title: "Secret title two",
                reason: None,
                merged: false,
            },
        )
        .unwrap();
        save(&repo, "later-1", "notes/secret.md", "Later", "create");
        save(&repo, keep, "keep.md", "Kept title again", "update");
        let secret_blob = repo
            .find_commit(first)
            .unwrap()
            .tree()
            .unwrap()
            .get_path(Path::new("notes/secret.md"))
            .unwrap()
            .id();
        let before = crate::repo::history(&repo).unwrap().len();

        let rewrite = rewrite(&repo, gone).unwrap().unwrap();
        // The creation, the update and the move changed nothing else.
        assert_eq!(rewrite.dropped.len(), 3);
        finish(&repo, rewrite.head).unwrap();

        let repo = Repository::open(dir.join("repo")).unwrap();
        let history = crate::repo::history(&repo).unwrap();
        assert_eq!(history.len(), before - 3);
        for (_, message, _, _) in &history {
            assert!(!message.contains("Secret"), "{message}");
            assert!(
                !message.contains("private reason")
                    || message.contains("Kept")
                    || message.contains("Later")
            );
        }
        // Gone from the latest version, the working folder and the object store.
        assert!(read(&repo, "moved/secret.md").unwrap().is_none());
        assert!(!dir.join("repo/moved").exists());
        assert!(repo.find_blob(secret_blob).is_err());
        // The document that took the path later is untouched.
        let (_, later) = read(&repo, "notes/secret.md").unwrap().unwrap();
        assert!(String::from_utf8(later).unwrap().contains("title: Later"));
        assert!(read(&repo, "keep.md").unwrap().is_some());
        assert!(!dir.join("repo/.git/logs").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_document_that_is_not_in_the_history_changes_nothing() {
        let dir = temp();
        let repo = open_or_init(&dir.join("repo")).unwrap();
        save(&repo, "keep-1", "keep.md", "Kept", "create");
        assert!(rewrite(&repo, "never-1").unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_commit_that_also_changed_another_file_keeps_that_change_without_the_title() {
        let dir = temp();
        let repo = open_or_init(&dir.join("repo")).unwrap();
        save(&repo, "other-1", "other.md", "Other", "create");
        save(&repo, "gone-1", "gone.md", "Secret title", "create");
        // A move that also rewrote a link in another document.
        commit(
            &repo,
            &[
                Edit::Remove { path: "gone.md" },
                Edit::Write {
                    path: "elsewhere/gone.md",
                    content: document("gone-1", "Secret title").as_bytes(),
                },
                Edit::Write {
                    path: "other.md",
                    content: document("other-1", "Other, links fixed").as_bytes(),
                },
            ],
            &Change {
                actor: "user:a",
                via: None,
                document: "gone-1",
                kind: "move",
                title: "Secret title",
                reason: Some("a private reason"),
                merged: false,
            },
        )
        .unwrap();
        let rewrite = rewrite(&repo, "gone-1").unwrap().unwrap();
        assert_eq!(rewrite.dropped.len(), 1);
        finish(&repo, rewrite.head).unwrap();
        let repo = Repository::open(dir.join("repo")).unwrap();
        let head = repo::head(&repo).unwrap();
        let message = head.message().unwrap();
        assert!(
            !message.contains("Secret") && !message.contains("private"),
            "{message}"
        );
        let recorded = repo::parse_message(message).unwrap();
        assert_eq!(
            (recorded.document.as_str(), recorded.kind.as_str()),
            ("gone-1", "move")
        );
        assert_eq!(recorded.title, "");
        // The other document's change stays.
        let (_, other) = read(&repo, "other.md").unwrap().unwrap();
        assert!(String::from_utf8(other).unwrap().contains("links fixed"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_repository_with_another_branch_is_refused() {
        let dir = temp();
        let repo = open_or_init(&dir.join("repo")).unwrap();
        save(&repo, "gone-1", "gone.md", "Title", "create");
        let head = repo::head(&repo).unwrap();
        repo.branch("side", &head, false).unwrap();
        assert!(matches!(
            rewrite(&repo, "gone-1"),
            Err(ApiError::Conflict(_))
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
