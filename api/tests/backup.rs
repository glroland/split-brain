//! Backups to a share, the status they report, and restoring from them.
//! Every run of this suite restores backups, plain and encrypted.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use age::secrecy::ExposeSecret;
use common::{Api, Realm};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use split_brain_api::{
    backup,
    config::{BackupConfig, Schedule},
    restore::{self, Options, Scope},
};

const SECRET_WORDS: &str = "zebra-secret";

struct World {
    api: Api,
    share: PathBuf,
    domain: String,
    writer: String,
    admin: String,
    system: String,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.share);
        let _ = fs::remove_dir_all(self.share.with_extension("away"));
    }
}

fn config(share: &Path, key: Option<String>) -> BackupConfig {
    BackupConfig {
        dir: share.to_path_buf(),
        schedule: Schedule::Daily { hour: 2, minute: 0 },
        age_public_key: key,
        retention_days: 30,
    }
}

async fn world(name: &str, key: Option<String>) -> World {
    let share = common::temp_dir(&format!("{name}-share"));
    let realm = Realm::start().await;
    let api = Api::start_with(realm, common::temp_dir(name), Some(config(&share, key))).await;
    let domain = api.domain("Work").await;
    api.grant(&domain, "w@example.com", "read-write").await;
    api.grant(&domain, "a@example.com", "admin").await;
    let writer = api.realm.user("writer", "w@example.com");
    let admin = api.realm.user("admin", "a@example.com");
    let system = api.realm.system_admin();
    World {
        api,
        share,
        domain,
        writer,
        admin,
        system,
    }
}

impl World {
    async fn create(&self, path: &str, title: &str, body: &str) -> Value {
        let (status, doc) = self
            .api
            .post(
                &format!("/domains/{}/documents", self.domain),
                &self.writer,
                json!({ "path": path, "title": title, "body": body, "reason": "a private reason" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{doc}");
        doc
    }

    async fn remove_for_good(&self, doc: &Value) {
        let (status, body) = self
            .api
            .delete(
                &format!(
                    "/domains/{}/documents/{}/permanent",
                    self.domain,
                    doc["id"].as_str().unwrap()
                ),
                &self.admin,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    async fn back_up(&self) {
        assert!(backup::run_once(&self.api.state).await, "a backup failed");
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.share)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// Restores into a fresh folder and returns it.
fn restore_into_new_folder(
    world: &World,
    scope: Scope,
    identity: Option<PathBuf>,
) -> Result<PathBuf, String> {
    let data_dir = common::temp_dir("restored");
    restore::run(
        &Options {
            data_dir: data_dir.clone(),
            share: world.share.clone(),
            scope,
            identity,
        },
        &mut |_| {},
    )
    .map(|()| data_dir)
}

/// Every object in the repository, as the bytes git would hash.
fn all_objects(repo: &git2::Repository) -> Vec<Vec<u8>> {
    let odb = repo.odb().unwrap();
    let mut ids = Vec::new();
    odb.foreach(|id| {
        ids.push(*id);
        true
    })
    .unwrap();
    ids.iter()
        .map(|id| odb.read(*id).unwrap().data().to_vec())
        .collect()
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

fn commit_count(repo: &git2::Repository) -> usize {
    let mut walk = repo.revwalk().unwrap();
    walk.push_head().unwrap();
    walk.count()
}

fn age_keys(dir: &Path) -> (String, PathBuf) {
    #[allow(deprecated)]
    let identity = age::x25519::Identity::generate();
    let file = dir.join("identity.txt");
    fs::write(&file, format!("{}\n", identity.to_string().expose_secret())).unwrap();
    (identity.to_public().to_string(), file)
}

// ----- restoring -----

/// The point of the removal list: a document removed after the backup was
/// taken is in the backup, and must be gone once it is restored.
async fn restore_keeps_removed_documents_removed(encrypted: bool) {
    let keys = common::temp_dir("keys");
    let (key, identity) = if encrypted {
        let (public, file) = age_keys(&keys);
        (Some(public), Some(file))
    } else {
        (None, None)
    };
    let w = world(if encrypted { "restore-age" } else { "restore" }, key).await;

    let keep = w.create("notes/keep.md", "Kept title", "kept body").await;
    let gone = w
        .create(
            &format!("private/{SECRET_WORDS}.md"),
            "Zebra secret title",
            &format!("{SECRET_WORDS} body"),
        )
        .await;
    // A later document, so the removal is not the last commit.
    w.create("notes/other.md", "Other", "other body").await;
    w.back_up().await;

    let names = w.files();
    let zips: Vec<_> = names.iter().filter(|name| name.contains(".zip")).collect();
    assert_eq!(
        zips.len(),
        2,
        "one for the domain and one for system.db: {names:?}"
    );
    for name in &zips {
        assert_eq!(name.ends_with(".zip.age"), encrypted, "{name}");
    }
    assert!(
        names
            .iter()
            .any(|name| name.starts_with(&format!("split-brain-{}-", w.domain)))
    );
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("split-brain-system-"))
    );
    assert!(
        !names
            .iter()
            .any(|name| name.ends_with(".partial") || name.starts_with('.'))
    );
    if encrypted {
        let first = fs::read(w.share.join(zips[0])).unwrap();
        assert!(first.starts_with(b"age-encryption.org/v1"));
        assert!(!contains(&first, SECRET_WORDS));
    }

    // Removed after the backup: the backup still holds it.
    let live =
        git2::Repository::open(w.api.dir.join("domains").join(&w.domain).join("repo")).unwrap();
    let commits_in_backup = commit_count(&live);
    w.remove_for_good(&gone).await;
    let listed = backup::read_removal_list(&w.share).unwrap();
    assert_eq!(listed, [gone["id"].as_str().unwrap().to_string()]);

    // The whole system, into an empty folder.
    let restored = restore_into_new_folder(&w, Scope::System, identity.clone()).unwrap();
    assert!(restored.join("system.db").is_file());
    let domain_dir = restored.join("domains").join(&w.domain);
    assert!(
        fs::read_dir(&restored).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".restore")),
        "the working folder was left behind"
    );

    let repo = git2::Repository::open(domain_dir.join("repo")).unwrap();
    assert!(
        commit_count(&repo) < commits_in_backup,
        "the removal was not applied"
    );
    for object in all_objects(&repo) {
        assert!(
            !contains(&object, SECRET_WORDS),
            "the document is still in the repository"
        );
        assert!(!contains(&object, "Zebra"));
        assert!(
            !contains(&object, "a private reason")
                || contains(&object, "Kept")
                || contains(&object, "Other")
        );
    }
    let state = fs::read(domain_dir.join("state.db")).unwrap();
    assert!(!contains(&state, "Zebra"), "the title is still in state.db");
    assert!(
        !domain_dir.join("state.db-wal").exists()
            || fs::metadata(domain_dir.join("state.db-wal")).unwrap().len() == 0
    );
    assert!(!domain_dir.join("repo/private").exists());

    // The restored system works, and the removed document stays gone.
    let (realm, dir) = (Realm::start().await, restored.clone());
    let again = Api::start_in(realm, dir).await;
    let writer = again.realm.user("writer", "w@example.com");
    let admin = again.realm.user("admin", "a@example.com");
    let (status, document) = again
        .get(
            &format!(
                "/domains/{}/documents/{}",
                w.domain,
                keep["id"].as_str().unwrap()
            ),
            &writer,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{document}");
    assert_eq!(document["title"], "Kept title");
    let (status, _) = again
        .get(
            &format!(
                "/domains/{}/documents/{}",
                w.domain,
                gone["id"].as_str().unwrap()
            ),
            &writer,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, changes) = again
        .get(&format!("/domains/{}/changes", w.domain), &admin)
        .await;
    let removed: Vec<&Value> = changes["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|change| change["document"] == gone["id"])
        .collect();
    assert!(!removed.is_empty());
    assert!(
        removed
            .iter()
            .all(|change| change["removed"] == true && change["title"] == "")
    );
    let (_, audit) = again
        .get(&format!("/domains/{}/audit", w.domain), &admin)
        .await;
    assert!(
        audit["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["event"] == "document.removed" && entry["target"] == gone["id"]),
        "{audit}"
    );
    // The list is whole in the restored system.db, too.
    let ids: Vec<String> = {
        let conn = rusqlite::Connection::open(restored.join("system.db")).unwrap();
        let mut statement = conn.prepare("SELECT id FROM removed_documents").unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(ids, [gone["id"].as_str().unwrap().to_string()]);
    drop(again);
    let _ = fs::remove_dir_all(keys);
    let _ = fs::remove_dir_all(restored);
}

#[tokio::test]
async fn a_restored_backup_keeps_removed_documents_removed() {
    restore_keeps_removed_documents_removed(false).await;
}

#[tokio::test]
async fn an_encrypted_backup_restores_with_the_private_key_only() {
    restore_keeps_removed_documents_removed(true).await;
}

#[tokio::test]
async fn an_encrypted_backup_needs_the_right_private_key() {
    let keys = common::temp_dir("keys");
    let (public, right) = age_keys(&keys);
    let w = world("wrong-key", Some(public)).await;
    w.create("a.md", "A", "a").await;
    w.back_up().await;

    let (_, wrong) = age_keys(&keys.join(".."));
    for (identity, expect) in [(None, "--identity"), (Some(wrong.clone()), "decrypt")] {
        let error = restore_into_new_folder(&w, Scope::System, identity).unwrap_err();
        assert!(error.contains(expect), "{error}");
    }
    assert!(restore_into_new_folder(&w, Scope::System, Some(right)).is_ok());
    let _ = fs::remove_file(wrong);
    let _ = fs::remove_dir_all(keys);
}

#[tokio::test]
async fn one_domain_is_restored_with_the_removals_made_since() {
    let w = world("one-domain", None).await;
    w.create("keep.md", "Kept", "kept").await;
    let gone = w
        .create("gone.md", "Zebra secret title", SECRET_WORDS)
        .await;
    w.back_up().await;
    w.remove_for_good(&gone).await;

    // Into the running system's own folder layout: its system.db is there to
    // read, and the domain's folder is not.
    let data_dir = common::temp_dir("one-domain-target");
    fs::copy(w.api.dir.join("system.db"), data_dir.join("system.db")).unwrap();
    restore::run(
        &Options {
            data_dir: data_dir.clone(),
            share: w.share.clone(),
            scope: Scope::Domain(w.domain.clone()),
            identity: None,
        },
        &mut |_| {},
    )
    .unwrap();
    let repo =
        git2::Repository::open(data_dir.join("domains").join(&w.domain).join("repo")).unwrap();
    assert!(
        all_objects(&repo)
            .iter()
            .all(|object| !contains(object, SECRET_WORDS))
    );
    let head = repo.head().unwrap().peel_to_tree().unwrap();
    assert!(head.get_path(Path::new("keep.md")).is_ok());
    assert!(head.get_path(Path::new("gone.md")).is_err());

    // It never writes over what is there.
    let error = restore::run(
        &Options {
            data_dir: data_dir.clone(),
            share: w.share.clone(),
            scope: Scope::Domain(w.domain.clone()),
            identity: None,
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert!(error.contains("already there"), "{error}");
    let error = restore::run(
        &Options {
            data_dir: data_dir.clone(),
            share: w.share.clone(),
            scope: Scope::System,
            identity: None,
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert!(error.contains("already there"), "{error}");
    // Nor does it invent a backup.
    let error = restore::run(
        &Options {
            data_dir: common::temp_dir("nothing"),
            share: w.share.clone(),
            scope: Scope::Domain(uuid::Uuid::new_v4().to_string()),
            identity: None,
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert!(error.contains("no backup"), "{error}");
    let _ = fs::remove_dir_all(data_dir);
}

#[tokio::test]
async fn a_backup_taken_during_writes_is_a_consistent_copy() {
    let w = world("consistent", None).await;
    w.create("first.md", "First", "first").await;
    let writing = async {
        for index in 0..30 {
            w.create(&format!("busy/{index}.md"), "Busy", "busy").await;
        }
    };
    let (ok, ()) = tokio::join!(backup::run_once(&w.api.state), writing);
    assert!(ok);

    let restored = restore_into_new_folder(&w, Scope::Domain(w.domain.clone()), None).unwrap();
    let domain_dir = restored.join("domains").join(&w.domain);
    let repo = git2::Repository::open(domain_dir.join("repo")).unwrap();
    let logged: i64 = rusqlite::Connection::open(domain_dir.join("state.db"))
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM changes WHERE commit_id IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    // The repository and the change log were copied at the same moment.
    let changes = split_brain_api::repo::history(&repo)
        .unwrap()
        .iter()
        .filter(|(_, message, _, _)| split_brain_api::repo::parse_message(message).is_some())
        .count();
    assert_eq!(changes as i64, logged);
    assert!(logged >= 1);
    let _ = fs::remove_dir_all(restored);
}

#[tokio::test]
async fn the_restore_command_runs_from_the_api_image() {
    let w = world("command", None).await;
    w.create("a.md", "A", "a").await;
    w.back_up().await;
    let data_dir = common::temp_dir("command-target");
    let program = env!("CARGO_BIN_EXE_split-brain-api");
    let run = |args: &[&str]| {
        Command::new(program)
            .arg("restore")
            .args(args)
            .env("SPLIT_BRAIN_DATA_DIR", &data_dir)
            .env("SPLIT_BRAIN_BACKUP_DIR", &w.share)
            .output()
            .unwrap()
    };
    let done = run(&["--domain", &w.domain]);
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert!(
        data_dir
            .join("domains")
            .join(&w.domain)
            .join("repo")
            .is_dir()
    );
    // A second time it refuses, and says why.
    let again = run(&["--domain", &w.domain]);
    assert_eq!(again.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&again.stderr).contains("already there"));
    // Without a choice, it explains itself.
    let usage = run(&[]);
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("usage:"));
    let _ = fs::remove_dir_all(data_dir);
}

// ----- status -----

async fn health(w: &World, token: Option<&str>) -> (StatusCode, Value) {
    w.api.send(Method::GET, "/health", token, None).await
}

fn target<'a>(backups: &'a Value, kind: &str) -> &'a Value {
    backups["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} in {backups}"))
}

#[tokio::test]
async fn backup_status_is_for_a_system_admin_and_health_stays_plain() {
    let w = world("status", None).await;
    let user = w.api.realm.user("someone", "w@example.com");
    let plain = json!({ "status": "ok" });

    // Before anything has run.
    assert_eq!(health(&w, None).await, (StatusCode::OK, plain.clone()));
    let (status, body) = health(&w, Some(&w.system)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["backups"]["configured"], true);
    assert_eq!(body["backups"]["failing"], false);
    assert!(target(&body["backups"], "system")["last_success"].is_null());

    w.back_up().await;
    let (_, body) = health(&w, Some(&w.system)).await;
    let backups = &body["backups"];
    assert!(target(backups, "system")["last_success"].is_string());
    assert!(target(backups, "removal-list")["last_success"].is_string());
    assert!(target(backups, "domain")["last_success"].is_string());
    assert_eq!(target(backups, "domain")["name"], "Work");
    assert_eq!(backups["failing"], false);
    assert!(backups["last_run"].is_string());

    // Nobody else sees it: not a domain admin, not a stranger, not a bad token.
    for token in [
        Some(w.admin.as_str()),
        Some(user.as_str()),
        Some("not a token"),
        None,
    ] {
        assert_eq!(
            health(&w, token).await,
            (StatusCode::OK, plain.clone()),
            "{token:?}"
        );
    }
    assert_eq!(w.api.get("/backups", &w.system).await.0, StatusCode::OK);
    assert_eq!(
        w.api.get("/backups", &w.admin).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        w.api.send(Method::GET, "/backups", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_failed_backup_is_shown_but_never_makes_the_api_unhealthy() {
    let w = world("failing", None).await;
    w.back_up().await;
    let (_, before) = health(&w, Some(&w.system)).await;
    let first = target(&before["backups"], "system")["last_success"].clone();

    // The share goes away.
    let away = w.share.with_extension("away");
    fs::rename(&w.share, &away).unwrap();
    assert!(!backup::run_once(&w.api.state).await);

    for token in [None, Some(w.system.as_str())] {
        let (status, body) = health(&w, token).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ok");
    }
    let (_, body) = health(&w, Some(&w.system)).await;
    assert_eq!(body["backups"]["failing"], true);
    let domain = target(&body["backups"], "domain");
    assert!(
        domain["failure"]["detail"]
            .as_str()
            .unwrap()
            .contains("share")
    );
    // The last success is still the one from before.
    assert_eq!(
        domain["last_success"],
        target(&before["backups"], "domain")["last_success"]
    );
    assert_eq!(target(&body["backups"], "system")["last_success"], first);
    let (_, plain) = health(&w, None).await;
    assert_eq!(plain, json!({ "status": "ok" }));

    // The share comes back, and the next run clears the failure.
    fs::rename(&away, &w.share).unwrap();
    w.back_up().await;
    let (_, body) = health(&w, Some(&w.system)).await;
    assert_eq!(body["backups"]["failing"], false);
    assert!(target(&body["backups"], "domain")["failure"].is_null());
}

#[tokio::test]
async fn the_status_survives_a_restart() {
    let share = common::temp_dir("restart-share");
    let api = Api::start_with(
        Realm::start().await,
        common::temp_dir("restart"),
        Some(config(&share, None)),
    )
    .await;
    api.domain("Work").await;
    assert!(backup::run_once(&api.state).await);
    let (realm, dir) = api.stop();
    let again = Api::start_with(realm, dir, Some(config(&share, None))).await;
    let (_, body) = again.get("/health", &again.realm.system_admin()).await;
    assert!(target(&body["backups"], "domain")["last_success"].is_string());
    assert!(target(&body["backups"], "system")["last_success"].is_string());
    let _ = fs::remove_dir_all(share);
}

#[tokio::test]
async fn without_a_share_backups_are_off_and_say_so() {
    let api = Api::start("no-share").await;
    let admin = api.realm.system_admin();
    let (_, body) = api.get("/health", &admin).await;
    assert_eq!(body["backups"]["configured"], false);
    assert_eq!(body["backups"]["failing"], false);
    assert!(backup::run_once(&api.state).await);
}

// ----- files on the share -----

#[tokio::test]
async fn the_removal_list_is_written_with_every_removal_and_every_run() {
    let w = world("list", None).await;
    let gone = w.create("gone.md", "Gone", "gone").await;
    w.remove_for_good(&gone).await;
    // Written at once, with no backup run in between.
    assert_eq!(
        fs::read_to_string(w.share.join(backup::REMOVAL_LIST)).unwrap(),
        format!("{}\n", gone["id"].as_str().unwrap())
    );
    fs::remove_file(w.share.join(backup::REMOVAL_LIST)).unwrap();
    w.back_up().await;
    assert_eq!(
        backup::read_removal_list(&w.share).unwrap(),
        [gone["id"].as_str().unwrap().to_string()]
    );
}

#[tokio::test]
async fn the_schedule_runs_backups_by_itself() {
    let w = world("schedule", None).await;
    let state = w.api.state.clone();
    let mut settings = config(&w.share, None);
    settings.schedule = Schedule::Every(Duration::from_secs(1));
    // A state of its own with a quick schedule, over the same folder.
    let realm = Realm::start().await;
    let mut full = common::config(&realm, &common::temp_dir("schedule-fast"));
    full.backup = Some(settings);
    let fast = split_brain_api::state::AppState::open(&full).unwrap();
    let task = backup::spawn(fast.clone()).unwrap();
    let mut waited = 0;
    loop {
        let view = backup::view(&fast).await;
        if target_done(&view) {
            break;
        }
        waited += 1;
        assert!(waited < 100, "no backup ran in 10 seconds");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    task.abort();
    drop(state);
    assert!(
        w.files()
            .iter()
            .any(|name| name.starts_with("split-brain-system-"))
    );
}

fn target_done(view: &backup::View) -> bool {
    view.targets
        .iter()
        .any(|target| target.kind == "system" && target.last_success.is_some())
}

#[tokio::test]
async fn a_deleted_domain_leaves_the_share_and_stays_deleted() {
    let w = world("deleted-domain", None).await;
    w.create("a.md", "A", "a").await;
    w.back_up().await;
    let of_domain = |w: &World| w.files().iter().filter(|f| f.contains(&w.domain)).count();
    assert_eq!(of_domain(&w), 1);
    // A system backup from before the deletion, which still lists the domain.
    let old_system = w
        .files()
        .into_iter()
        .find(|f| f.contains("split-brain-system-"))
        .unwrap();
    let kept = fs::read(w.share.join(&old_system)).unwrap();

    let (status, _) = w
        .api
        .patch(
            &format!("/domains/{}", w.domain),
            &w.system,
            json!({ "archived": true }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = w
        .api
        .delete(&format!("/domains/{}?name=Work", w.domain), &w.system)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(of_domain(&w), 0);

    for file in w.files() {
        if file.contains("split-brain-system-") {
            fs::remove_file(w.share.join(file)).unwrap();
        }
    }
    fs::write(w.share.join(&old_system), kept).unwrap();
    let restored = restore_into_new_folder(&w, Scope::System, None).unwrap();
    assert!(!restored.join("domains").join(&w.domain).exists());
    let system = rusqlite::Connection::open(restored.join("system.db")).unwrap();
    let domains: i64 = system
        .query_row("SELECT COUNT(*) FROM domains", [], |row| row.get(0))
        .unwrap();
    assert_eq!(domains, 0);
    let error = restore_into_new_folder(&w, Scope::Domain(w.domain.clone()), None).unwrap_err();
    assert!(error.contains("deleted for good"), "{error}");
}
