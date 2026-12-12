//! One git repository per domain, through libgit2. Every function here is
//! blocking, and the caller holds the domain's write lock when it changes
//! anything.

use std::path::{Path, PathBuf};

use git2::{
    Commit, ObjectType, Oid, Repository, RepositoryInitOptions, Signature, build::CheckoutBuilder,
};

use crate::error::ApiError;

impl From<git2::Error> for ApiError {
    fn from(err: git2::Error) -> Self {
        tracing::error!("git error: {err}");
        Self::Internal
    }
}

/// Opens the domain's repository, creating it with an empty first commit if
/// it has none, so there is always a commit to build on.
pub fn open_or_init(path: &Path) -> Result<Repository, String> {
    let describe = |err: git2::Error| format!("{}: {err}", path.display());
    let repo = match Repository::open(path) {
        Ok(repo) => repo,
        Err(_) => {
            std::fs::create_dir_all(path).map_err(|err| format!("{}: {err}", path.display()))?;
            Repository::init_opts(path, RepositoryInitOptions::new().initial_head("main"))
                .map_err(describe)?
        }
    };
    if repo.head().is_err() {
        let system =
            Signature::now("split-brain", "split-brain@split-brain.invalid").map_err(describe)?;
        let tree = repo
            .find_tree(
                repo.treebuilder(None)
                    .and_then(|b| b.write())
                    .map_err(describe)?,
            )
            .map_err(describe)?;
        repo.commit(
            Some("HEAD"),
            &system,
            &system,
            "Create the domain\n",
            &tree,
            &[],
        )
        .map_err(describe)?;
    }
    Ok(repo)
}

pub fn head(repo: &Repository) -> Result<Commit<'_>, ApiError> {
    Ok(repo.head()?.peel_to_commit()?)
}

/// Throws away anything that is not in the latest commit: files left half
/// written by a crash, and changes that were never committed.
pub fn discard_uncommitted(repo: &Repository) -> Result<(), ApiError> {
    let tree = head(repo)?.tree()?;
    let mut index = repo.index()?;
    index.read_tree(&tree)?;
    index.write()?;
    repo.checkout_head(Some(CheckoutBuilder::new().force().remove_untracked(true)))?;
    Ok(())
}

/// The file's version tag and content in the latest commit.
pub fn read(repo: &Repository, path: &str) -> Result<Option<(Oid, Vec<u8>)>, ApiError> {
    let tree = head(repo)?.tree()?;
    let Ok(entry) = tree.get_path(Path::new(path)) else {
        return Ok(None);
    };
    if entry.kind() != Some(ObjectType::Blob) {
        return Ok(None);
    }
    let blob = repo.find_blob(entry.id())?;
    Ok(Some((entry.id(), blob.content().to_vec())))
}

/// An older version, by its tag.
pub fn blob(repo: &Repository, id: Oid) -> Option<Vec<u8>> {
    repo.find_blob(id).ok().map(|blob| blob.content().to_vec())
}

/// A file as it was in a commit.
pub fn read_at(repo: &Repository, commit: Oid, path: &str) -> Option<Vec<u8>> {
    let tree = repo.find_commit(commit).ok()?.tree().ok()?;
    let entry = tree.get_path(Path::new(path)).ok()?;
    repo.find_blob(entry.id())
        .ok()
        .map(|blob| blob.content().to_vec())
}

/// The file that keeps an empty folder in the repository. Git has no empty
/// folders, so a folder made on its own holds this and nothing else.
pub const FOLDER_MARKER: &str = ".split-brain-folder";

/// The folders that hold a marker in the latest commit.
pub fn marked_folders(repo: &Repository) -> Result<Vec<String>, ApiError> {
    let tree = head(repo)?.tree()?;
    let mut found = Vec::new();
    tree.walk(git2::TreeWalkMode::PreOrder, |dir, entry| {
        if entry.kind() == Some(ObjectType::Blob) && entry.name() == Ok(FOLDER_MARKER) {
            found.push(dir.trim_end_matches('/').to_string());
        }
        git2::TreeWalkResult::Ok
    })?;
    found.retain(|folder| !folder.is_empty());
    Ok(found)
}

/// Every file that holds a document's header in the latest commit: markdown
/// files and companion files.
pub fn header_files(repo: &Repository) -> Result<Vec<(String, Oid, Vec<u8>)>, ApiError> {
    let tree = head(repo)?.tree()?;
    let mut found = Vec::new();
    let mut failure = None;
    tree.walk(git2::TreeWalkMode::PreOrder, |dir, entry| {
        let Ok(name) = entry.name() else {
            return git2::TreeWalkResult::Ok;
        };
        let lower = name.to_lowercase();
        if entry.kind() == Some(ObjectType::Blob)
            && (lower.ends_with(".md") || lower.ends_with(crate::document::COMPANION))
        {
            match repo.find_blob(entry.id()) {
                Ok(blob) => {
                    found.push((format!("{dir}{name}"), entry.id(), blob.content().to_vec()))
                }
                Err(err) => {
                    failure = Some(err);
                    return git2::TreeWalkResult::Abort;
                }
            }
        }
        git2::TreeWalkResult::Ok
    })?;
    match failure {
        Some(err) => Err(err.into()),
        None => Ok(found),
    }
}

pub enum Edit<'a> {
    Write { path: &'a str, content: &'a [u8] },
    Remove { path: &'a str },
}

/// What a commit records, in its message.
pub struct Change<'a> {
    pub actor: &'a str,
    /// The app acting for the user, if there is one.
    pub via: Option<&'a str>,
    pub document: &'a str,
    /// `create`, `update`, `move` or `delete`.
    pub kind: &'a str,
    pub title: &'a str,
    pub reason: Option<&'a str>,
    pub merged: bool,
}

impl Change<'_> {
    fn message(&self) -> String {
        // A folder change names no document, so the change log skips it.
        let mut message = if self.document.is_empty() {
            format!("{}: {}\n\nChange: {}\n", self.kind, self.title, self.kind)
        } else {
            format!(
                "{}: {}\n\nDocument: {}\nChange: {}\n",
                self.kind, self.title, self.document, self.kind
            )
        };
        if let Some(reason) = self.reason.filter(|reason| !reason.is_empty()) {
            message.push_str(&format!("Reason: {reason}\n"));
        }
        if let Some(via) = self.via {
            message.push_str(&format!("App: {via}\n"));
        }
        if self.merged {
            message.push_str("Merged: true\n");
        }
        message
    }
}

/// What a commit message says, for rebuilding the change log.
pub struct Recorded {
    pub document: String,
    pub kind: String,
    pub title: String,
    pub reason: Option<String>,
    pub via: Option<String>,
}

pub fn parse_message(message: &str) -> Option<Recorded> {
    let subject = message.lines().next()?;
    let (_, title) = subject.split_once(": ")?;
    let trailer = |key: &str| {
        message
            .lines()
            .skip(1)
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(": "))
            .map(str::to_string)
    };
    Some(Recorded {
        document: trailer("Document")?,
        kind: trailer("Change")?,
        title: title.to_string(),
        reason: trailer("Reason"),
        via: trailer("App"),
    })
}

/// Whether a commit was made by merging a save with newer changes.
pub fn is_merged(message: &str) -> bool {
    message.lines().any(|line| line == "Merged: true")
}

/// True when something is already at the path: a file, a folder, or a file
/// where one of its folders would have to be.
pub fn path_in_use(repo: &Repository, path: &str) -> Result<bool, ApiError> {
    let tree = head(repo)?.tree()?;
    let mut prefix = String::new();
    let parts: Vec<&str> = path.split('/').collect();
    for (number, part) in parts.iter().enumerate() {
        prefix.push_str(part);
        match tree.get_path(Path::new(&prefix)) {
            Err(_) => return Ok(false),
            Ok(entry) => {
                if number + 1 == parts.len() || entry.kind() != Some(ObjectType::Tree) {
                    return Ok(true);
                }
            }
        }
        prefix.push('/');
    }
    Ok(false)
}

fn signature(actor: &str) -> Result<Signature<'static>, ApiError> {
    let name: String = actor.chars().filter(|c| !"<>\n".contains(*c)).collect();
    Ok(Signature::now(
        &name,
        &format!("{name}@split-brain.invalid"),
    )?)
}

/// Refuses to write through a symbolic link anywhere on the path.
fn check_no_links(root: &Path, relative: &str) -> Result<PathBuf, ApiError> {
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            tracing::error!("refusing a symbolic link at {}", path.display());
            return Err(ApiError::BadRequest(
                "the path crosses a symbolic link".into(),
            ));
        }
    }
    Ok(path)
}

fn write_file(root: &Path, relative: &str, content: &[u8]) -> Result<(), ApiError> {
    let target = check_no_links(root, relative)?;
    let dir = target.parent().unwrap_or(root);
    std::fs::create_dir_all(dir)?;
    // A temporary file in the same folder, then a rename, so a crash never
    // leaves half a document under its real name.
    let temporary = dir.join(format!(".split-brain-tmp-{}", uuid::Uuid::new_v4()));
    std::fs::write(&temporary, content)?;
    std::fs::rename(&temporary, &target).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })?;
    Ok(())
}

fn remove_file(root: &Path, relative: &str) -> Result<(), ApiError> {
    let target = check_no_links(root, relative)?;
    std::fs::remove_file(&target)?;
    // Git does not keep empty folders, so neither do we.
    let mut dir = target.parent();
    while let Some(parent) = dir.filter(|dir| *dir != root) {
        if std::fs::remove_dir(parent).is_err() {
            break;
        }
        dir = parent.parent();
    }
    Ok(())
}

/// Applies the edits to the working folder and the index and makes one
/// commit. If anything fails, the repository goes back to its last commit.
pub fn commit(repo: &Repository, edits: &[Edit], change: &Change) -> Result<Oid, ApiError> {
    let result = try_commit(repo, edits, change);
    if result.is_err()
        && let Err(err) = discard_uncommitted(repo)
    {
        tracing::error!("could not restore the repository: {err:?}");
    }
    result
}

fn try_commit(repo: &Repository, edits: &[Edit], change: &Change) -> Result<Oid, ApiError> {
    let root = repo.workdir().ok_or(ApiError::Internal)?.to_path_buf();
    let mut index = repo.index()?;
    for edit in edits {
        match edit {
            Edit::Write { path, content } => {
                write_file(&root, path, content)?;
                index.add_path(Path::new(path))?;
            }
            Edit::Remove { path } => {
                remove_file(&root, path)?;
                index.remove_path(Path::new(path))?;
            }
        }
    }
    index.write()?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let author = signature(change.actor)?;
    let committer = Signature::now("split-brain", "split-brain@split-brain.invalid")?;
    let parent = head(repo)?;
    Ok(repo.commit(
        Some("HEAD"),
        &author,
        &committer,
        &change.message(),
        &tree,
        &[&parent],
    )?)
}

/// Commits from the oldest to the latest, with their messages and times.
pub fn history(repo: &Repository) -> Result<Vec<(Oid, String, i64, String)>, ApiError> {
    let mut walk = repo.revwalk()?;
    walk.push_head()?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE)?;
    let mut commits = Vec::new();
    for id in walk {
        let commit = repo.find_commit(id?)?;
        commits.push((
            commit.id(),
            commit.message().unwrap_or_default().to_string(),
            commit.time().seconds(),
            commit.author().name().unwrap_or_default().to_string(),
        ));
    }
    Ok(commits)
}

/// Merges three versions of a body with libgit2's three-way file merge.
/// `None` means the changes overlap, or touch adjacent lines.
pub fn merge_text(
    ancestor: &str,
    current: &str,
    submitted: &str,
) -> Result<Option<String>, ApiError> {
    // `merge_file` does not start libgit2 itself, as the calls that open a
    // repository do, so start it here.
    let _ = git2::Config::new();
    fn input(content: &str) -> git2::MergeFileInput<'_> {
        let mut input = git2::MergeFileInput::new();
        input.content(content.as_bytes()).path("document.md");
        input
    }
    let (ancestor, current, submitted) = (input(ancestor), input(current), input(submitted));
    let merged = git2::merge_file(&ancestor, &current, &submitted, None)?;
    if merged.is_automergeable() {
        Ok(Some(String::from_utf8_lossy(merged.content()).into_owned()))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "split-brain-repo-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn change<'a>(kind: &'a str) -> Change<'a> {
        Change {
            actor: "user:abc",
            via: None,
            document: "doc-1",
            kind,
            title: "A title",
            reason: Some("because"),
            merged: false,
        }
    }

    #[test]
    fn disjoint_edits_merge_and_overlapping_ones_do_not() {
        let base = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
        let top = "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\n";
        let bottom = "one\ntwo\nthree\nfour\nfive\nsix\nSEVEN\n";
        assert_eq!(
            merge_text(base, top, bottom).unwrap().as_deref(),
            Some("ONE\ntwo\nthree\nfour\nfive\nsix\nSEVEN\n")
        );
        let same_line = "uno\ntwo\nthree\nfour\nfive\nsix\nseven\n";
        assert_eq!(merge_text(base, top, same_line).unwrap(), None);
        let adjacent = "one\nTWO\nthree\nfour\nfive\nsix\nseven\n";
        assert_eq!(merge_text(base, top, adjacent).unwrap(), None);
    }

    #[test]
    fn a_commit_names_the_actor_and_the_message_reads_back() {
        let dir = temp("commit");
        let repo = open_or_init(&dir.join("repo")).unwrap();
        let first = Change {
            via: Some("agent:bot"),
            merged: true,
            ..change("create")
        };
        let id = commit(
            &repo,
            &[Edit::Write {
                path: "notes/a.md",
                content: b"hello",
            }],
            &first,
        )
        .unwrap();
        let commit_ = repo.find_commit(id).unwrap();
        assert_eq!(commit_.author().name().unwrap(), "user:abc");
        let recorded = parse_message(commit_.message().unwrap()).unwrap();
        assert_eq!(recorded.document, "doc-1");
        assert_eq!(recorded.kind, "create");
        assert_eq!(recorded.title, "A title");
        assert_eq!(recorded.reason.as_deref(), Some("because"));
        assert_eq!(recorded.via.as_deref(), Some("agent:bot"));
        assert!(commit_.message().unwrap().contains("Merged: true"));
        assert_eq!(read(&repo, "notes/a.md").unwrap().unwrap().1, b"hello");
        assert!(dir.join("repo/notes/a.md").is_file());

        commit(
            &repo,
            &[Edit::Remove { path: "notes/a.md" }],
            &change("delete"),
        )
        .unwrap();
        assert!(read(&repo, "notes/a.md").unwrap().is_none());
        assert!(!dir.join("repo/notes").exists());
        assert_eq!(history(&repo).unwrap().len(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_path_is_in_use_by_a_file_a_folder_or_a_file_in_the_way() {
        let dir = temp("in-use");
        let repo = open_or_init(&dir.join("repo")).unwrap();
        commit(
            &repo,
            &[
                Edit::Write {
                    path: "notes/a.md",
                    content: b"x",
                },
                Edit::Write {
                    path: "plain",
                    content: b"y",
                },
            ],
            &change("create"),
        )
        .unwrap();
        assert!(path_in_use(&repo, "notes/a.md").unwrap());
        assert!(path_in_use(&repo, "notes").unwrap());
        assert!(path_in_use(&repo, "plain/b.md").unwrap());
        assert!(!path_in_use(&repo, "notes/b.md").unwrap());
        assert!(!path_in_use(&repo, "other/deep/b.md").unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn half_written_files_are_discarded() {
        let dir = temp("discard");
        let repo = open_or_init(&dir.join("repo")).unwrap();
        commit(
            &repo,
            &[Edit::Write {
                path: "a.md",
                content: b"committed",
            }],
            &change("create"),
        )
        .unwrap();
        std::fs::write(dir.join("repo/a.md"), "edited but never committed").unwrap();
        std::fs::write(dir.join("repo/.split-brain-tmp-x"), "half").unwrap();
        discard_uncommitted(&repo).unwrap();
        assert_eq!(std::fs::read(dir.join("repo/a.md")).unwrap(), b"committed");
        assert!(!dir.join("repo/.split-brain-tmp-x").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_on_the_path_is_refused() {
        let dir = temp("link");
        let repo = open_or_init(&dir.join("repo")).unwrap();
        let outside = temp("outside");
        std::os::unix::fs::symlink(&outside, dir.join("repo/escape")).unwrap();
        let result = commit(
            &repo,
            &[Edit::Write {
                path: "escape/a.md",
                content: b"x",
            }],
            &change("create"),
        );
        assert!(result.is_err());
        assert!(!outside.join("a.md").exists());
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }
}
