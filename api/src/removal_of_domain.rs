//! Deleting an archived domain for good. The decision is recorded first, so a
//! stop part way through is finished at the next start and by the next backup.

use std::sync::Arc;

use crate::{backup, error::ApiError, state::AppState, store};

pub async fn delete(
    state: &Arc<AppState>,
    actor: String,
    id: String,
    name: String,
) -> Result<(), ApiError> {
    let domain = id.clone();
    state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            let found = store::domain(&tx, &domain)?.ok_or(ApiError::NotFound)?;
            if !found.archived {
                return Err(ApiError::Conflict(
                    "only an archived domain can be deleted".into(),
                ));
            }
            if found.name != name {
                return Err(ApiError::BadRequest("that is not the domain's name".into()));
            }
            tx.execute("INSERT INTO removed_domains (id) VALUES (?1)", [&domain])?;
            store::delete_domain(&tx, &domain)?;
            store::audit(&tx, &actor, "domain.deleted", &domain, &found.name)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    state.forget_domain(&id).map_err(|err| {
        tracing::error!("deleting domain {id}: {err}");
        ApiError::Internal
    })?;
    // A failure here shows on the backup screen, and the next run tries again.
    backup::purge_removed_domains(state).await;
    Ok(())
}
