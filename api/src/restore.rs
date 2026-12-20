//! `split-brain-api restore`: puts one domain, or the whole system, back from
//! the backup share. It runs with the API stopped and never overwrites data
//! that is there.
//!
//! Everything is unpacked and cleaned in a working folder inside the data
//! folder, so a failed restore leaves nothing half done. The removal list is
//! applied to each domain before it is moved into place, which is before the
//! API opens it again.

use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use git2::Repository;
use rusqlite::{Connection, OpenFlags};

use crate::{
    backup::{self, Found},
    db::Db,
    docs, removal, store,
};

pub const USAGE: &str = "usage: split-brain-api restore (--system | --domain <id>) \
[--from <backup folder>] [--data-dir <folder>] [--identity <age identity file>]

  --system     restore system.db and every domain it lists
  --domain     restore one domain
  --from       the backup share (default: SPLIT_BRAIN_BACKUP_DIR)
  --data-dir   where the data goes (default: SPLIT_BRAIN_DATA_DIR)
  --identity   the age private key, needed only for encrypted backups

Stop the API first. Restoring never overwrites: it refuses when the system
database or the domain's folder is already there.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    System,
    Domain(String),
}

#[derive(Debug, Clone)]
pub struct Options {
    pub data_dir: PathBuf,
    pub share: PathBuf,
    pub scope: Scope,
    pub identity: Option<PathBuf>,
}

impl Options {
    /// Reads the command line after `restore`, with environment defaults.
    pub fn parse(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let mut scope = None;
        let (mut share, mut data_dir, mut identity) = (None, None, None);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |name: &str| {
                args.next()
                    .cloned()
                    .ok_or_else(|| format!("{name} needs a value"))
            };
            match arg.as_str() {
                "--system" => scope = Some(Scope::System),
                "--domain" => {
                    let id = value("--domain")?;
                    let parsed = uuid::Uuid::parse_str(&id)
                        .map_err(|_| format!("{id:?} is not a domain ID"))?;
                    scope = Some(Scope::Domain(parsed.to_string()));
                }
                "--from" => share = Some(PathBuf::from(value("--from")?)),
                "--data-dir" => data_dir = Some(PathBuf::from(value("--data-dir")?)),
                "--identity" => identity = Some(PathBuf::from(value("--identity")?)),
                other => return Err(format!("unknown argument {other:?}")),
            }
        }
        let path = |given: Option<PathBuf>, name: &str, flag: &str| {
            given
                .or_else(|| env(name).filter(|v| !v.is_empty()).map(PathBuf::from))
                .ok_or_else(|| format!("give {flag} or set {name}"))
        };
        Ok(Self {
            scope: scope.ok_or("choose --system or --domain <id>")?,
            share: path(share, "SPLIT_BRAIN_BACKUP_DIR", "--from")?,
            data_dir: path(data_dir, "SPLIT_BRAIN_DATA_DIR", "--data-dir")?,
            identity,
        })
    }
}

/// Runs a restore, reporting progress through `say`.
pub fn run(options: &Options, say: &mut dyn FnMut(String)) -> Result<(), String> {
    std::fs::create_dir_all(options.data_dir.join("domains"))
        .map_err(|err| format!("{}: {err}", options.data_dir.display()))?;
    let work = options
        .data_dir
        .join(format!(".restore-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&work).map_err(|err| err.to_string())?;
    let result = match &options.scope {
        Scope::System => restore_system(options, &work, say),
        Scope::Domain(id) => restore_domain(options, &work, id, say),
    };
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn restore_domain(
    options: &Options,
    work: &Path,
    id: &str,
    say: &mut dyn FnMut(String),
) -> Result<(), String> {
    let target = options.data_dir.join("domains").join(id);
    if target.exists() {
        return Err(format!(
            "{} is already there; move it away first",
            target.display()
        ));
    }
    // The system database that is in use knows what was removed since.
    let live = options.data_dir.join("system.db");
    let mut removed: BTreeSet<String> = if live.exists() {
        removed_in(&live)?
    } else {
        say("there is no system.db here, so only the list on the share is applied".into());
        BTreeSet::new()
    };
    removed.extend(share_list(&options.share)?);

    let mut deleted = share_domain_list(&options.share)?;
    if live.exists() {
        deleted.extend(ids_in(&live, "removed_domains")?);
    }
    if deleted.contains(id) {
        return Err(format!("domain {id} was deleted for good"));
    }

    let staged = work.join("domains").join(id);
    unpack_newest(options, work, id, &staged, say)?;
    apply_removals(&staged, &removed, say)?;
    std::fs::rename(&staged, &target).map_err(|err| format!("{}: {err}", target.display()))?;
    say(format!("restored domain {id}"));
    Ok(())
}

fn restore_system(
    options: &Options,
    work: &Path,
    say: &mut dyn FnMut(String),
) -> Result<(), String> {
    let system = options.data_dir.join("system.db");
    if system.exists() {
        return Err(format!(
            "{} is already there; move it away first",
            system.display()
        ));
    }
    let staged_system = work.join("system");
    unpack_newest(options, work, "system", &staged_system, say)?;
    let staged_db = staged_system.join("system.db");
    if !staged_db.is_file() {
        return Err("the system backup holds no system.db".into());
    }

    // What the share knows about removals joins the restored list, so the
    // next backup's list is not shorter than the one before.
    let from_share = share_list(&options.share)?;
    let deleted = share_domain_list(&options.share)?;
    let (domains, removed) = {
        let migrations = store::system_migrations();
        let db = Db::open(&staged_db, &store::as_refs(&migrations))?;
        let conn = db.lock_blocking();
        for id in &from_share {
            conn.execute(
                "INSERT OR IGNORE INTO removed_documents (id) VALUES (?1)",
                [id],
            )
            .map_err(|err| err.to_string())?;
        }
        // A domain deleted after this backup was made stays deleted.
        for id in &deleted {
            conn.execute(
                "INSERT OR IGNORE INTO removed_domains (id) VALUES (?1)",
                [id],
            )
            .map_err(|err| err.to_string())?;
            store::delete_domain(&conn, id).map_err(|err| format!("{err:?}"))?;
        }
        let domains = store::domains(&conn).map_err(|err| format!("{err:?}"))?;
        let removed: BTreeSet<String> = store::removed_ids(&conn)
            .map_err(|err| format!("{err:?}"))?
            .into_iter()
            .collect();
        docs::scrub_file(&conn).map_err(|err| format!("{err:?}"))?;
        (domains, removed)
    };

    for domain in &domains {
        let target = options.data_dir.join("domains").join(&domain.id);
        if target.exists() {
            return Err(format!(
                "{} is already there; move it away first",
                target.display()
            ));
        }
    }
    let mut ready = Vec::new();
    for domain in &domains {
        let staged = work.join("domains").join(&domain.id);
        if backup::newest(&options.share, &domain.id)
            .map_err(|err| err.to_string())?
            .is_none()
        {
            say(format!(
                "WARNING: no backup of domain {} ({}); it will start empty",
                domain.id, domain.name
            ));
            continue;
        }
        unpack_newest(options, work, &domain.id, &staged, say)?;
        apply_removals(&staged, &removed, say)?;
        ready.push((staged, options.data_dir.join("domains").join(&domain.id)));
    }
    for (staged, target) in &ready {
        std::fs::rename(staged, target).map_err(|err| format!("{}: {err}", target.display()))?;
    }
    std::fs::rename(&staged_db, &system).map_err(|err| format!("{}: {err}", system.display()))?;
    say(format!(
        "restored system.db and {} of {} domains",
        ready.len(),
        domains.len()
    ));
    Ok(())
}

// ----- unpacking -----

fn identities(path: Option<&Path>) -> Result<Vec<Box<dyn age::Identity + Send + Sync>>, String> {
    let path = path.ok_or("this backup is encrypted: give --identity <age identity file>")?;
    age::IdentityFile::from_file(path.to_string_lossy().into_owned())
        .map_err(|err| format!("{}: {err}", path.display()))?
        .into_identities()
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// Finds the newest backup of `target`, decrypts it if needed, and unpacks it
/// into `dest`.
fn unpack_newest(
    options: &Options,
    work: &Path,
    target: &str,
    dest: &Path,
    say: &mut dyn FnMut(String),
) -> Result<(), String> {
    let found = backup::newest(&options.share, target)
        .map_err(|err| format!("{}: {err}", options.share.display()))?
        .ok_or_else(|| format!("there is no backup of {target} on the share"))?;
    say(format!("using {}", found.path.display()));
    let zip_path = open_zip(&found, options.identity.as_deref(), work)?;
    let result = unpack(&zip_path, dest);
    if found.encrypted {
        let _ = std::fs::remove_file(&zip_path);
    }
    result?;
    match (found.target == "system", dest) {
        (true, dest) if !dest.join("system.db").is_file() => {
            Err("the backup holds no system.db".into())
        }
        (false, dest) if !dest.join("state.db").is_file() || !dest.join("repo").is_dir() => Err(
            format!("the backup of {target} holds no repository and state.db"),
        ),
        _ => Ok(()),
    }
}

/// The zip itself: the file on the share, or its decrypted copy in `work`.
fn open_zip(found: &Found, identity: Option<&Path>, work: &Path) -> Result<PathBuf, String> {
    if !found.encrypted {
        return Ok(found.path.clone());
    }
    let identities = identities(identity)?;
    let source = File::open(&found.path).map_err(|err| err.to_string())?;
    let decryptor = age::Decryptor::new(BufReader::new(source))
        .map_err(|err| format!("{}: {err}", found.path.display()))?;
    let mut reader = decryptor
        .decrypt(
            identities
                .iter()
                .map(|identity| &**identity as &dyn age::Identity),
        )
        .map_err(|err| format!("could not decrypt {}: {err}", found.path.display()))?;
    let plain = work.join(format!("{}.zip", uuid::Uuid::new_v4().simple()));
    let mut out = File::create(&plain).map_err(|err| err.to_string())?;
    io::copy(&mut reader, &mut out)
        .map_err(|err| format!("could not decrypt {}: {err}", found.path.display()))?;
    Ok(plain)
}

/// Unpacks a backup zip. Only the names a backup holds are accepted, and an
/// entry that would land outside `dest` is refused.
fn unpack(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|err| err.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| format!("not a backup: {err}"))?;
    std::fs::create_dir_all(dest).map_err(|err| err.to_string())?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| err.to_string())?;
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| format!("unsafe name in the backup: {:?}", entry.name()))?;
        let first = relative
            .components()
            .next()
            .and_then(|part| part.as_os_str().to_str())
            .unwrap_or_default();
        if !["repo", "blobs", "state.db", "system.db"].contains(&first) {
            return Err(format!(
                "unexpected entry in the backup: {:?}",
                entry.name()
            ));
        }
        let path = dest.join(&relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|err| err.to_string())?;
        } else if entry.is_file() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            let mut out = File::create(&path).map_err(|err| err.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

// ----- the removal list -----

fn share_list(share: &Path) -> Result<BTreeSet<String>, String> {
    checked(backup::read_removal_list(share))
}

fn share_domain_list(share: &Path) -> Result<BTreeSet<String>, String> {
    checked(backup::read_domain_removal_list(share))
}

fn checked(list: io::Result<Vec<String>>) -> Result<BTreeSet<String>, String> {
    let ids = list.map_err(|err| format!("could not read the removal list on the share: {err}"))?;
    for id in &ids {
        if id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(format!(
                "the removal list holds something that is not an ID: {id:?}"
            ));
        }
    }
    Ok(ids.into_iter().collect())
}

/// The IDs in a system database, which may be one from an older release.
fn removed_in(path: &Path) -> Result<BTreeSet<String>, String> {
    ids_in(path, "removed_documents")
}

fn ids_in(path: &Path, table: &str) -> Result<BTreeSet<String>, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    let mut statement = match conn.prepare(&format!("SELECT id FROM {table}")) {
        Ok(statement) => statement,
        // From before the list existed.
        Err(rusqlite::Error::SqliteFailure(_, Some(message)))
            if message.contains("no such table") =>
        {
            return Ok(BTreeSet::new());
        }
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let rows = statement
        .query_map([], |row| row.get(0))
        .map_err(|err| err.to_string())?;
    rows.collect::<Result<_, _>>()
        .map_err(|err| err.to_string())
}

/// Removes each listed document from an unpacked domain, with the same steps
/// as a permanent removal in the running API.
fn apply_removals(
    domain: &Path,
    ids: &BTreeSet<String>,
    say: &mut dyn FnMut(String),
) -> Result<(), String> {
    let repo = Repository::open(domain.join("repo")).map_err(|err| err.to_string())?;
    let migrations = store::state_migrations();
    let state = Db::open(&domain.join("state.db"), &store::as_refs(&migrations))?;
    let mut rewritten = 0;
    {
        let mut conn = state.lock_blocking();
        for id in ids {
            let rewrite = removal::rewrite(&repo, id).map_err(|err| format!("{id}: {err:?}"))?;
            // So that what is overwritten does not stay readable in the file.
            conn.pragma_update(None, "secure_delete", true)
                .map_err(|err| err.to_string())?;
            let tx = conn.transaction().map_err(|err| err.to_string())?;
            removal::record(&tx, id, rewrite.as_ref()).map_err(|err| format!("{err:?}"))?;
            if let Some(rewrite) = &rewrite {
                let detail = format!(
                    "{} commits rewritten, {} dropped",
                    rewrite.replaced.len(),
                    rewrite.dropped.len()
                );
                store::audit(&tx, "system:restore", "document.removed", id, &detail)
                    .map_err(|err| format!("{err:?}"))?;
            }
            tx.commit().map_err(|err| err.to_string())?;
            if let Some(rewrite) = &rewrite {
                removal::finish(&repo, rewrite.head).map_err(|err| format!("{id}: {err:?}"))?;
                rewritten += 1;
            }
        }
        docs::scrub_file(&conn).map_err(|err| format!("{err:?}"))?;
    }
    if rewritten > 0 {
        say(format!(
            "removed {rewritten} document(s) from {} again",
            domain.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str], env: &[(&str, &str)]) -> Result<Options, String> {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        Options::parse(&args, |name| {
            env.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    const ENV: [(&str, &str); 2] = [
        ("SPLIT_BRAIN_BACKUP_DIR", "/share"),
        ("SPLIT_BRAIN_DATA_DIR", "/data"),
    ];

    #[test]
    fn the_command_line() {
        let id = "0197a7c2-5d4e-7c2b-9a53-0d0f4f6a1b2c";
        let options = parse(&["--domain", id, "--identity", "/key.txt"], &ENV).unwrap();
        assert_eq!(options.scope, Scope::Domain(id.into()));
        assert_eq!(options.share, PathBuf::from("/share"));
        assert_eq!(options.identity, Some(PathBuf::from("/key.txt")));
        let options = parse(&["--system", "--from", "/elsewhere"], &ENV).unwrap();
        assert_eq!(options.share, PathBuf::from("/elsewhere"));

        assert!(parse(&[], &ENV).is_err());
        assert!(parse(&["--domain", "../../etc"], &ENV).is_err());
        assert!(parse(&["--system", "--bogus"], &ENV).is_err());
        assert!(parse(&["--system", "--from"], &ENV).is_err());
        assert!(parse(&["--system"], &[]).is_err());
    }
}
