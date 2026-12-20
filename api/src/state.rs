//! Shared state: the system database and each domain's state database.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use uuid::Uuid;

use crate::{
    auth::Verifier,
    backup::Backups,
    config::Config,
    db::Db,
    docs::Docs,
    error::ApiError,
    policy::{Grant, Role},
    store,
};

pub struct AppState {
    pub verifier: Verifier,
    pub system: Db,
    pub backups: Backups,
    /// The chat's model; absent when none is configured.
    pub chat: Option<Arc<crate::chat::Model>>,
    /// Origins whose pages may call the API from a browser.
    pub allowed_origins: Vec<String>,
    root: PathBuf,
    states: Mutex<HashMap<String, (Db, Docs)>>,
    /// Deleted domains, which must not be created again by a late request.
    deleted: Mutex<HashSet<String>>,
}

impl AppState {
    /// Opens `system.db` and every domain's `state.db`, upgrading any that
    /// are older than this release.
    pub fn open(config: &Config) -> Result<Arc<Self>, String> {
        let root = config.data_dir.clone();
        std::fs::create_dir_all(root.join("domains"))
            .map_err(|err| format!("{}: {err}", root.display()))?;
        let migrations = store::system_migrations();
        let system = Db::open(&root.join("system.db"), &store::as_refs(&migrations))?;
        let state = Arc::new(Self {
            verifier: Verifier::new(config.auth.clone())?,
            system,
            backups: Backups::new(config.backup.clone(), &root),
            chat: config
                .chat
                .as_ref()
                .map(crate::chat::Model::new)
                .transpose()?
                .map(Arc::new),
            allowed_origins: config.allowed_origins.clone(),
            root,
            states: Mutex::default(),
            deleted: Mutex::default(),
        });
        let removed = store::removed_domain_ids(&state.system.lock_blocking())
            .map_err(|err| format!("{err:?}"))?;
        for id in removed {
            state.forget_domain(&id)?;
        }
        let ids = {
            let conn = state.system.lock_blocking();
            store::domains(&conn)
                .map_err(|err| format!("{err:?}"))?
                .into_iter()
                .map(|domain| domain.id)
        };
        for id in ids.collect::<Vec<_>>() {
            state.open_domain_db(&id)?;
        }
        crate::users::import_earlier(&state)?;
        Ok(state)
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn domain_dir(&self, id: &Uuid) -> PathBuf {
        self.root.join("domains").join(id.to_string())
    }

    /// The state database of a domain, opened on first use. The ID must be a
    /// UUID, so no path can come from a caller.
    pub fn domain_db(&self, id: &str) -> Result<Db, ApiError> {
        self.domain_stores(id).map(|(db, _)| db)
    }

    /// The documents of a domain, with the same rules about the ID.
    pub fn domain_docs(&self, id: &str) -> Result<Docs, ApiError> {
        self.domain_stores(id).map(|(_, docs)| docs)
    }

    fn domain_stores(&self, id: &str) -> Result<(Db, Docs), ApiError> {
        if Uuid::parse_str(id).is_err() {
            return Err(ApiError::NotFound);
        }
        self.open_domain_db(id).map_err(|err| {
            tracing::error!("{err}");
            ApiError::Internal
        })
    }

    fn open_domain_db(&self, id: &str) -> Result<(Db, Docs), String> {
        let uuid = Uuid::parse_str(id).map_err(|err| format!("{id}: {err}"))?;
        let key = uuid.to_string();
        let mut states = self.states.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(stores) = states.get(&key) {
            return Ok(stores.clone());
        }
        if self.is_deleted(&key) {
            return Err(format!("domain {key} was deleted"));
        }
        let dir = self.domain_dir(&uuid);
        std::fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        let migrations = store::state_migrations();
        let db = Db::open(&dir.join("state.db"), &store::as_refs(&migrations))?;
        let docs = Docs::open(&dir, db.clone())?;
        states.insert(key, (db.clone(), docs.clone()));
        Ok((db, docs))
    }

    /// Forgets a domain that could not be created.
    pub fn discard_domain(&self, id: &str) {
        if let Ok(uuid) = Uuid::parse_str(id) {
            self.states
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&uuid.to_string());
            let _ = std::fs::remove_dir_all(self.domain_dir(&uuid));
        }
    }

    pub fn is_deleted(&self, id: &str) -> bool {
        self.deleted
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(id)
    }

    /// Closes a deleted domain and removes its folder.
    pub fn forget_domain(&self, id: &str) -> Result<(), String> {
        let uuid = Uuid::parse_str(id).map_err(|err| format!("{id}: {err}"))?;
        let mut states = self.states.lock().unwrap_or_else(|p| p.into_inner());
        self.deleted
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(uuid.to_string());
        states.remove(&uuid.to_string());
        let dir = self.domain_dir(&uuid);
        match std::fs::remove_dir_all(&dir) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {err}", dir.display()))
            }
            _ => Ok(()),
        }
    }

    pub async fn role_in(
        &self,
        caller: &crate::auth::Caller,
        domain_id: &str,
    ) -> Result<Option<Role>, ApiError> {
        let db = self.domain_db(domain_id)?;
        let caller = caller.clone();
        db.call(move |conn| store::role_of(conn, &caller)).await
    }

    /// The domain, if the caller may know it exists: they hold a role in it
    /// or are a system admin. Anything else looks like a domain that does not
    /// exist.
    pub async fn access(
        &self,
        caller: &crate::auth::Caller,
        domain_id: &str,
    ) -> Result<(store::Domain, Grant), ApiError> {
        let uuid = Uuid::parse_str(domain_id).map_err(|_| ApiError::NotFound)?;
        let id = uuid.to_string();
        let domain = self
            .system
            .call(move |conn| store::domain(conn, &id))
            .await?
            .ok_or(ApiError::NotFound)?;
        let role = self.role_in(caller, &domain.id).await?;
        if role.is_none() && !caller.system_admin {
            return Err(ApiError::NotFound);
        }
        Ok((
            domain,
            Grant {
                role,
                system_admin: caller.system_admin,
            },
        ))
    }
}
