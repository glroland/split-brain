//! Scheduled backups to a file share: one zip per domain and one for
//! `system.db`, encrypted with age when a public key is configured, and a
//! small list of permanently removed document IDs beside them.
//!
//! A domain's writes pause only while `Docs::snapshot` copies it into a
//! staging folder on the local volume. Zipping and copying to the share
//! happen afterwards, and a file gets its final name only when it is whole.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    str::FromStr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, PrimitiveDateTime};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{config::BackupConfig, docs, state::AppState, store};

pub const PREFIX: &str = "split-brain-";
/// The IDs of permanently removed documents, one per line.
pub const REMOVAL_LIST: &str = "split-brain-removed.txt";
pub const DOMAIN_REMOVAL_LIST: &str = "split-brain-removed-domains.txt";
const STAGING: &str = ".backup-staging";
const STATUS_FILE: &str = "backup-status.json";
/// A half-written file this old was left by a run that died.
const STALE_PARTIAL: Duration = Duration::from_secs(3600);

const STAMP: &[time::format_description::BorrowedFormatItem<'static>] =
    time::macros::format_description!("[year][month][day]T[hour][minute][second]Z");

/// `20261210T020000Z`.
pub fn stamp(at: OffsetDateTime) -> String {
    at.format(STAMP).unwrap_or_default()
}

fn parse_stamp(text: &str) -> Option<OffsetDateTime> {
    PrimitiveDateTime::parse(text, STAMP)
        .ok()
        .map(PrimitiveDateTime::assume_utc)
}

// ----- age -----

/// An age public key: the usual `age1…` kind, or a post-quantum `age1pq1…`.
pub fn recipient(text: &str) -> Result<Box<dyn age::Recipient + Send>, String> {
    let text = text.trim();
    if text.starts_with("age1pq1") {
        age::pq::Recipient::from_str(text)
            .map(|key| Box::new(key) as Box<dyn age::Recipient + Send>)
            .map_err(|err| format!("not an age public key: {err}"))
    } else {
        #[allow(deprecated)]
        age::x25519::Recipient::from_str(text)
            .map(|key| Box::new(key) as Box<dyn age::Recipient + Send>)
            .map_err(|err| format!("not an age public key: {err}"))
    }
}

// ----- the files on the share -----

/// A finished backup on the share.
#[derive(Debug, Clone)]
pub struct Found {
    pub path: PathBuf,
    /// A domain ID, or `system`.
    pub target: String,
    /// `20261210T020000Z`, which sorts by time.
    pub stamp: String,
    pub at: OffsetDateTime,
    pub encrypted: bool,
}

fn parse_name(path: &Path) -> Option<Found> {
    let name = path.file_name()?.to_str()?;
    let rest = name.strip_prefix(PREFIX)?;
    let (rest, encrypted) = match rest.strip_suffix(".zip.age") {
        Some(rest) => (rest, true),
        None => (rest.strip_suffix(".zip")?, false),
    };
    let split = rest.len().checked_sub(17)?;
    if !rest.is_char_boundary(split) || rest.as_bytes()[split] != b'-' {
        return None;
    }
    let (target, stamp) = (&rest[..split], &rest[split + 1..]);
    let valid = target == "system"
        || uuid::Uuid::parse_str(target).is_ok_and(|id| id.to_string() == target);
    if !valid {
        return None;
    }
    Some(Found {
        path: path.to_path_buf(),
        target: target.to_string(),
        stamp: stamp.to_string(),
        at: parse_stamp(stamp)?,
        encrypted,
    })
}

/// Every finished backup in the folder, oldest first. Half-written files and
/// anything else are not backups and are left out.
pub fn list(dir: &Path) -> io::Result<Vec<Found>> {
    let mut found: Vec<Found> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| parse_name(&entry.path()))
        .collect();
    found.sort_by(|a, b| (&a.stamp, &a.path).cmp(&(&b.stamp, &b.path)));
    Ok(found)
}

/// The newest backup of a domain, or of `system`.
pub fn newest(dir: &Path, target: &str) -> io::Result<Option<Found>> {
    Ok(list(dir)?.into_iter().rfind(|found| found.target == target))
}

/// Reads the list of removed IDs from the share. A missing file is an empty list.
pub fn read_removal_list(dir: &Path) -> io::Result<Vec<String>> {
    read_list(dir, REMOVAL_LIST)
}

/// The IDs of deleted domains, as the share knows them.
pub fn read_domain_removal_list(dir: &Path) -> io::Result<Vec<String>> {
    read_list(dir, DOMAIN_REMOVAL_LIST)
}

fn read_list(dir: &Path, name: &str) -> io::Result<Vec<String>> {
    match std::fs::read_to_string(dir.join(name)) {
        Ok(text) => Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// Writes under a temporary name and gives the file its real name only when
/// it is whole. `fill` writes the contents.
fn publish(dir: &Path, name: &str, fill: impl FnOnce(File) -> io::Result<File>) -> io::Result<()> {
    let partial = dir.join(format!(
        ".{PREFIX}{}.partial",
        uuid::Uuid::new_v4().simple()
    ));
    let result = (|| {
        let file = fill(File::create(&partial)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&partial, dir.join(name))?;
        // Make the new name durable too, where the share allows it.
        if let Ok(folder) = File::open(dir) {
            let _ = folder.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

/// Rewrites the removal list on the share from `system.db`.
pub async fn refresh_removal_list(state: &AppState) -> Result<(), String> {
    let Some(config) = state.backups.config() else {
        return Ok(());
    };
    let dir = config.dir.clone();
    let result = async {
        let ids = state
            .system
            .call(|conn| store::removed_ids(conn))
            .await
            .map_err(|err| format!("could not read the removal list: {err:?}"))?;
        tokio::task::spawn_blocking(move || {
            publish(&dir, REMOVAL_LIST, |mut file| {
                for id in &ids {
                    writeln!(file, "{id}")?;
                }
                Ok(file)
            })
            .map_err(|err| format!("could not write the removal list: {err}"))
        })
        .await
        .map_err(|err| err.to_string())?
    }
    .await;
    state.backups.record("removal-list", &result);
    result
}

/// Deletes every backup of a deleted domain and puts it on the share's list,
/// so that restoring an older system backup does not bring it back.
pub async fn purge_removed_domains(state: &AppState) {
    let Some(config) = state.backups.config().cloned() else {
        return;
    };
    let result = match state
        .system
        .call(|conn| store::removed_domain_ids(conn))
        .await
    {
        Err(err) => Err(format!("could not read the deleted domains: {err:?}")),
        Ok(ids) if ids.is_empty() => return,
        Ok(ids) => {
            for id in &ids {
                state.backups.forget(id);
            }
            tokio::task::spawn_blocking(move || purge(&config.dir, &ids))
                .await
                .map_err(|err| err.to_string())
                .and_then(|result| result)
        }
    };
    state.backups.record("removed-domains", &result);
}

fn purge(dir: &Path, ids: &[String]) -> Result<(), String> {
    publish(dir, DOMAIN_REMOVAL_LIST, |mut file| {
        for id in ids {
            writeln!(file, "{id}")?;
        }
        Ok(file)
    })
    .map_err(|err| format!("could not write the list of deleted domains: {err}"))?;
    let found = list(dir).map_err(|err| format!("the share cannot be read: {err}"))?;
    for backup in found.iter().filter(|backup| ids.contains(&backup.target)) {
        std::fs::remove_file(&backup.path)
            .map_err(|err| format!("{}: {err}", backup.path.display()))?;
    }
    Ok(())
}

// ----- zip, and age -----

fn zip_folder(folder: &Path, zip_path: &Path) -> Result<(), String> {
    let file = File::create(zip_path).map_err(|err| err.to_string())?;
    let mut zip = ZipWriter::new(file);
    add_folder(&mut zip, folder, "")?;
    let file = zip.finish().map_err(|err| err.to_string())?;
    file.sync_all().map_err(|err| err.to_string())
}

fn add_folder(zip: &mut ZipWriter<File>, folder: &Path, prefix: &str) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .map_err(|err| err.to_string())?
        .flatten()
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type().map_err(|err| err.to_string())?;
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        if kind.is_dir() {
            zip.add_directory(name.as_str(), options)
                .map_err(|err| err.to_string())?;
            add_folder(zip, &entry.path(), &format!("{name}/"))?;
        } else if kind.is_file() {
            let size = entry.metadata().map_err(|err| err.to_string())?.len();
            zip.start_file(
                name.as_str(),
                options.large_file(size >= u64::from(u32::MAX)),
            )
            .map_err(|err| err.to_string())?;
            let mut source = File::open(entry.path()).map_err(|err| err.to_string())?;
            io::copy(&mut source, zip).map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

/// Copies the finished zip to the share, encrypting it when a key is set.
fn ship(config: &BackupConfig, zip_path: &Path, name: &str) -> Result<(), String> {
    let key = config
        .age_public_key
        .as_deref()
        .map(recipient)
        .transpose()?;
    let final_name = if key.is_some() {
        format!("{name}.age")
    } else {
        name.to_string()
    };
    publish(&config.dir, &final_name, |out| {
        let mut source = File::open(zip_path)?;
        match &key {
            None => {
                let mut out = out;
                io::copy(&mut source, &mut out)?;
                Ok(out)
            }
            Some(key) => {
                let encryptor = age::Encryptor::with_recipients(std::iter::once(&**key as _))
                    .map_err(io::Error::other)?;
                let mut writer = encryptor.wrap_output(out)?;
                io::copy(&mut source, &mut writer)?;
                writer.finish()
            }
        }
    })
    .map_err(|err| format!("could not write {final_name}: {err}"))
}

// ----- status -----

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Failure {
    pub at: String,
    pub detail: String,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Outcome {
    last_success: Option<String>,
    /// Cleared by the next success.
    failure: Option<Failure>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    last_run: Option<String>,
    targets: BTreeMap<String, Outcome>,
}

pub struct Backups {
    config: Option<BackupConfig>,
    status_file: PathBuf,
    saved: Mutex<Saved>,
    running: AtomicBool,
}

/// Held while a run is in progress, so two never overlap.
struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Backups {
    pub fn new(config: Option<BackupConfig>, root: &Path) -> Self {
        let status_file = root.join(STATUS_FILE);
        let saved = std::fs::read(&status_file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            config,
            status_file,
            saved: Mutex::new(saved),
            running: AtomicBool::new(false),
        }
    }

    pub fn config(&self) -> Option<&BackupConfig> {
        self.config.as_ref()
    }

    fn begin(&self) -> Option<Running<'_>> {
        self.running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Running(&self.running))
    }

    /// Notes how one target went. The status is kept in a file beside
    /// `system.db`, not in it, so restoring a database does not bring back an
    /// old status.
    pub fn record(&self, target: &str, result: &Result<(), String>) {
        let mut saved = self.saved.lock().unwrap_or_else(|p| p.into_inner());
        let outcome = saved.targets.entry(target.to_string()).or_default();
        match result {
            Ok(()) => {
                outcome.last_success = Some(docs::now());
                outcome.failure = None;
            }
            Err(detail) => {
                tracing::error!(target, "backup failed: {detail}");
                outcome.failure = Some(Failure {
                    at: docs::now(),
                    detail: detail.clone(),
                });
            }
        }
        self.persist(&saved);
    }

    /// Drops the status of a target that no longer exists.
    fn forget(&self, target: &str) {
        let mut saved = self.saved.lock().unwrap_or_else(|p| p.into_inner());
        if saved.targets.remove(target).is_some() {
            self.persist(&saved);
        }
    }

    fn persist(&self, saved: &Saved) {
        let write = || -> io::Result<()> {
            let partial = self.status_file.with_extension("json.partial");
            std::fs::write(&partial, serde_json::to_vec(saved)?)?;
            std::fs::rename(partial, &self.status_file)
        };
        if let Err(err) = write() {
            tracing::warn!("could not save the backup status: {err}");
        }
    }
}

#[derive(Serialize)]
pub struct TargetView {
    /// `system`, `domain`, `removal-list`, `removed-domains` or `cleanup`.
    pub kind: &'static str,
    pub id: Option<String>,
    pub name: Option<String>,
    pub last_success: Option<String>,
    /// A failure since the last success, if any.
    pub failure: Option<Failure>,
}

#[derive(Serialize)]
pub struct View {
    pub configured: bool,
    pub encrypted: bool,
    pub schedule: Option<String>,
    pub retention_days: Option<u32>,
    pub last_run: Option<String>,
    /// True when any target has a failure since its last success.
    pub failing: bool,
    pub targets: Vec<TargetView>,
}

/// What a system admin sees. A failure here is information, never a reason to
/// report the API as unhealthy.
pub async fn view(state: &AppState) -> View {
    let backups = &state.backups;
    let Some(config) = backups.config() else {
        return View {
            configured: false,
            encrypted: false,
            schedule: None,
            retention_days: None,
            last_run: None,
            failing: false,
            targets: Vec::new(),
        };
    };
    let domains = state
        .system
        .call(|conn| store::domains(conn))
        .await
        .unwrap_or_default();
    let saved = backups.saved.lock().unwrap_or_else(|p| p.into_inner());
    let outcome = |key: &str| saved.targets.get(key).cloned().unwrap_or_default();
    let target = |kind, id: Option<&str>, name: Option<&str>, key: &str| {
        let outcome = outcome(key);
        TargetView {
            kind,
            id: id.map(str::to_string),
            name: name.map(str::to_string),
            last_success: outcome.last_success,
            failure: outcome.failure,
        }
    };
    let mut targets = vec![
        target("system", None, None, "system"),
        target("removal-list", None, None, "removal-list"),
    ];
    for domain in &domains {
        targets.push(target(
            "domain",
            Some(&domain.id),
            Some(&domain.name),
            &domain.id,
        ));
    }
    if saved.targets.contains_key("removed-domains") {
        targets.push(target("removed-domains", None, None, "removed-domains"));
    }
    if saved.targets.contains_key("cleanup") {
        targets.push(target("cleanup", None, None, "cleanup"));
    }
    View {
        configured: true,
        encrypted: config.age_public_key.is_some(),
        schedule: Some(config.schedule.to_string()),
        retention_days: Some(config.retention_days),
        last_run: saved.last_run.clone(),
        failing: targets.iter().any(|target| target.failure.is_some()),
        targets,
    }
}

// ----- a run -----

/// Backs up the system database and every domain once, then deletes old
/// backups. Returns whether everything succeeded. Does nothing when backups
/// are not configured or a run is already going.
pub async fn run_once(state: &Arc<AppState>) -> bool {
    let backups = &state.backups;
    let Some(config) = backups.config().cloned() else {
        return true;
    };
    let Some(_running) = backups.begin() else {
        tracing::warn!("a backup is already running");
        return true;
    };
    tracing::info!("backup started");
    let mut ok = true;
    let mut note = |target: &str, result: Result<(), String>| {
        ok &= result.is_ok();
        backups.record(target, &result);
    };

    let work = state.root().join(STAGING);
    let prepared = {
        let (work, dir) = (work.clone(), config.dir.clone());
        tokio::task::spawn_blocking(move || prepare(&work, &dir))
            .await
            .map_err(|err| err.to_string())
            .and_then(|result| result)
    };
    if let Err(detail) = prepared {
        // Nothing can be written, so every target fails with the same reason.
        note("system", Err(detail.clone()));
        let domains = state
            .system
            .call(|conn| store::domains(conn))
            .await
            .unwrap_or_default();
        for domain in domains {
            note(&domain.id, Err(detail.clone()));
        }
        finish_run(state);
        return false;
    }

    // The list goes first, so no backup is newer than the list beside it.
    note("removal-list", refresh_removal_list(state).await);
    note("system", backup_system(state, &config, &work).await);
    let domains = state
        .system
        .call(|conn| store::domains(conn))
        .await
        .unwrap_or_default();
    for domain in domains {
        if state.is_deleted(&domain.id) {
            continue;
        }
        let result = backup_domain(state, &config, &work, &domain.id).await;
        if !state.is_deleted(&domain.id) {
            note(&domain.id, result);
        }
    }
    // A domain deleted while this run was copying it may have been shipped.
    purge_removed_domains(state).await;
    let retention = {
        let config = config.clone();
        tokio::task::spawn_blocking(move || delete_old(&config, OffsetDateTime::now_utc()))
            .await
            .map_err(|err| err.to_string())
            .and_then(|result| result)
    };
    // Only a failure is worth a line of its own.
    if retention.is_err() || state.backups.saved_has("cleanup") {
        note("cleanup", retention);
    }
    let _ = std::fs::remove_dir_all(&work);
    finish_run(state);
    tracing::info!(ok, "backup finished");
    ok
}

impl Backups {
    fn saved_has(&self, key: &str) -> bool {
        self.saved
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .targets
            .contains_key(key)
    }
}

fn finish_run(state: &AppState) {
    let mut saved = state
        .backups
        .saved
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    saved.last_run = Some(docs::now());
    state.backups.persist(&saved);
}

/// A clean staging folder, a share that can be written, and none of the
/// half-written files that a dead run left behind.
fn prepare(work: &Path, share: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(work).map_err(|err| format!("could not make {STAGING}: {err}"))?;
    let entries = std::fs::read_dir(share)
        .map_err(|err| format!("the backup share cannot be read: {err}"))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > STALE_PARTIAL);
        if name.starts_with(&format!(".{PREFIX}")) && name.ends_with(".partial") && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

async fn backup_system(
    state: &Arc<AppState>,
    config: &BackupConfig,
    work: &Path,
) -> Result<(), String> {
    let staging = work.join("system");
    let copy = staging.clone();
    state
        .system
        .call(move |conn| {
            std::fs::create_dir_all(&copy)?;
            crate::db::copy_database(conn, &copy.join("system.db"))?;
            Ok(())
        })
        .await
        .map_err(|err| format!("could not copy system.db: {err:?}"))?;
    ship_folder(config, work, staging, "system").await
}

async fn backup_domain(
    state: &Arc<AppState>,
    config: &BackupConfig,
    work: &Path,
    id: &str,
) -> Result<(), String> {
    let docs = state
        .domain_docs(id)
        .map_err(|err| format!("could not open the domain: {err:?}"))?;
    let staging = work.join(id);
    docs.snapshot(staging.clone())
        .await
        .map_err(|err| format!("could not copy the domain: {err:?}"))?;
    ship_folder(config, work, staging, id).await
}

/// Zips a staged folder, copies it to the share and cleans up.
async fn ship_folder(
    config: &BackupConfig,
    work: &Path,
    staging: PathBuf,
    target: &str,
) -> Result<(), String> {
    let name = format!("{PREFIX}{target}-{}.zip", stamp(OffsetDateTime::now_utc()));
    let (config, zip_path) = (config.clone(), work.join(&name));
    tokio::task::spawn_blocking(move || {
        let result = zip_folder(&staging, &zip_path).and_then(|()| {
            // The copy is whole on disk, so it can go before the slow part.
            let _ = std::fs::remove_dir_all(&staging);
            ship(&config, &zip_path, &name)
        });
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&zip_path);
        result
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Deletes backups older than the retention period, but never the newest of
/// each target: a share that stopped working for a month must not lose its
/// last good backup.
pub fn delete_old(config: &BackupConfig, now: OffsetDateTime) -> Result<(), String> {
    let cutoff = now - time::Duration::days(i64::from(config.retention_days));
    let found = list(&config.dir).map_err(|err| format!("the share cannot be read: {err}"))?;
    let mut newest: BTreeMap<&str, &str> = BTreeMap::new();
    for backup in &found {
        newest.insert(&backup.target, &backup.stamp);
    }
    let mut failures = Vec::new();
    for backup in &found {
        let is_newest = newest.get(backup.target.as_str()) == Some(&backup.stamp.as_str());
        if backup.at < cutoff
            && !is_newest
            && let Err(err) = std::fs::remove_file(&backup.path)
        {
            failures.push(format!("{}: {err}", backup.path.display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "could not delete old backups: {}",
            failures.join("; ")
        ))
    }
}

/// Runs backups on the configured schedule, for as long as the process lives.
pub fn spawn(state: Arc<AppState>) -> Option<tokio::task::JoinHandle<()>> {
    let schedule = state.backups.config()?.schedule;
    Some(tokio::spawn(async move {
        loop {
            tokio::time::sleep(schedule.until_next(OffsetDateTime::now_utc())).await;
            run_once(&state).await;
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_carry_the_target_and_time() {
        let id = "0197a7c2-5d4e-7c2b-9a53-0d0f4f6a1b2c";
        for (name, encrypted) in [
            (format!("split-brain-{id}-20261210T020000Z.zip"), false),
            (format!("split-brain-{id}-20261210T020000Z.zip.age"), true),
        ] {
            let found = parse_name(Path::new(&name)).unwrap();
            assert_eq!(found.target, id);
            assert_eq!(found.stamp, "20261210T020000Z");
            assert_eq!(found.encrypted, encrypted);
        }
        let system = parse_name(Path::new("split-brain-system-20261210T020000Z.zip")).unwrap();
        assert_eq!(system.target, "system");
        for not_a_backup in [
            "split-brain-removed.txt",
            "split-brain-system-20261210T020000Z.zip.partial",
            ".split-brain-ab12.partial",
            "split-brain-nobody-20261210T020000Z.zip",
            "split-brain-system-20261340T020000Z.zip",
            "other-system-20261210T020000Z.zip",
        ] {
            assert!(
                parse_name(Path::new(not_a_backup)).is_none(),
                "{not_a_backup}"
            );
        }
    }

    #[test]
    fn a_file_gets_its_name_only_when_it_is_whole() {
        let dir = std::env::temp_dir().join(format!("split-brain-whole-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let failed = publish(
            &dir,
            "split-brain-system-20261210T020000Z.zip",
            |mut file| {
                file.write_all(b"half")?;
                Err(io::Error::other("the share went away"))
            },
        );
        assert!(failed.is_err());
        // Neither the final name nor a leftover.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        publish(
            &dir,
            "split-brain-system-20261210T020000Z.zip",
            |mut file| {
                file.write_all(b"whole")?;
                Ok(file)
            },
        )
        .unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_are_checked_when_read() {
        #[allow(deprecated)]
        let key = age::x25519::Identity::generate().to_public().to_string();
        assert!(recipient(&key).is_ok());
        let post_quantum = age::pq::Identity::generate().to_public().to_string();
        assert!(recipient(&post_quantum).is_ok());
        assert!(recipient("age1nonsense").is_err());
        assert!(recipient("AGE-SECRET-KEY-1QQQQ").is_err());
    }

    #[test]
    fn old_backups_go_but_the_newest_of_each_target_stays() {
        let dir = std::env::temp_dir().join(format!("split-brain-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let touch = |name: &str| std::fs::write(dir.join(name), b"x").unwrap();
        for name in [
            "split-brain-system-20261001T020000Z.zip",
            "split-brain-system-20261101T020000Z.zip",
            "split-brain-system-20261201T020000Z.zip",
            "split-brain-0197a7c2-5d4e-7c2b-9a53-0d0f4f6a1b2c-20261001T020000Z.zip",
            "split-brain-removed.txt",
            "notes.txt",
        ] {
            touch(name);
        }
        let config = BackupConfig {
            dir: dir.clone(),
            schedule: crate::config::Schedule::Daily { hour: 2, minute: 0 },
            age_public_key: None,
            retention_days: 30,
        };
        delete_old(&config, time::macros::datetime!(2026-12-10 00:00 UTC)).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "notes.txt",
                "split-brain-0197a7c2-5d4e-7c2b-9a53-0d0f4f6a1b2c-20261001T020000Z.zip",
                "split-brain-removed.txt",
                "split-brain-system-20261201T020000Z.zip",
            ]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
