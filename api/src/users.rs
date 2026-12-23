//! Split Brain's own user IDs. Keycloak gives a person a different `sub` in
//! every realm, so roles and history are kept under an ID of ours, and each
//! sign-in (issuer and `sub`) points to one.
//!
//! A sign-in not seen before is linked by verified email, but only to a user
//! with no active sign-in from the same issuer: a realm move links by itself,
//! and a second account with someone's address in the same realm does not.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{error::ApiError, state::AppState, store};

/// Stands for a sign-in from before this table, whose issuer is not known.
const EARLIER: &str = "";

/// The user ID for a person's token. `email` is set only when verified.
pub async fn resolve(
    state: &AppState,
    issuer: &str,
    sub: &str,
    email: Option<&str>,
) -> Result<String, ApiError> {
    let (issuer, sub) = (issuer.to_string(), sub.to_string());
    let email = email.map(str::to_string);

    let known = {
        let (issuer, sub, email) = (issuer.clone(), sub.clone(), email.clone());
        state
            .system
            .call(move |conn| lookup(conn, &issuer, &sub, email.as_deref()))
            .await?
    };
    let user = match known {
        Lookup::User(id) => return Ok(id),
        Lookup::Link(id) => id,
    };

    // Roles this sign-in already holds (a domain it created before its email
    // was verified) move to the user first, so that stopping part way through
    // loses nothing.
    if user != sub {
        rewrite_members(state, &sub, &user).await?;
    }
    let id = user.clone();
    state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            let created = tx.execute(
                "INSERT OR IGNORE INTO users (id, email) VALUES (?1, ?2)",
                params![id, email],
            )? > 0;
            tx.execute(
                "INSERT INTO sign_ins (issuer, sub, user_id) VALUES (?1, ?2, ?3)
                 ON CONFLICT (issuer, sub) DO UPDATE SET user_id = ?3, active = 1",
                params![issuer, sub, id],
            )?;
            // Only a link to someone already known is worth a line.
            if !created {
                store::audit(&tx, &format!("user:{id}"), "user.linked", &id, &issuer)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(user)
}

enum Lookup {
    /// Nothing to record.
    User(String),
    /// Record this sign-in for this user, creating the user if new.
    Link(String),
}

fn lookup(
    conn: &mut Connection,
    issuer: &str,
    sub: &str,
    email: Option<&str>,
) -> Result<Lookup, ApiError> {
    let row: Option<(String, bool)> = conn
        .query_row(
            "SELECT user_id, active FROM sign_ins WHERE issuer = ?1 AND sub = ?2",
            params![issuer, sub],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((id, true)) = &row {
        // Kept current, so that a later move finds the user. An address that
        // another user holds stays where it is.
        if let Some(email) = email {
            conn.execute(
                "UPDATE OR IGNORE users SET email = ?2 WHERE id = ?1 AND email IS NOT ?2",
                params![id, email],
            )?;
        }
        return Ok(Lookup::User(id.clone()));
    }
    // A sign-in that was reset must not fall back to the user it was reset
    // from, which it would if that user's ID is its `sub`.
    let unlinked = match row {
        Some(_) => format!("unlinked-{sub}"),
        None => sub.to_string(),
    };
    let Some(email) = email else {
        return Ok(Lookup::User(unlinked));
    };
    let holder: Option<String> = conn
        .query_row("SELECT id FROM users WHERE email = ?1", [email], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(holder) = holder else {
        return Ok(Lookup::Link(unlinked));
    };
    let taken: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sign_ins
                        WHERE user_id = ?1 AND issuer = ?2 AND active = 1)",
        params![holder, issuer],
        |row| row.get(0),
    )?;
    Ok(if taken {
        tracing::warn!(
            user = %holder,
            "not linked: this user already signs in from this issuer; reset their sign-in if this is their new account"
        );
        Lookup::User(unlinked)
    } else {
        Lookup::Link(holder)
    })
}

async fn rewrite_members(state: &AppState, from: &str, to: &str) -> Result<(), ApiError> {
    let domains = state.system.call(|conn| store::domains(conn)).await?;
    for domain in domains {
        let db = state.domain_db(&domain.id)?;
        let (from, to) = (from.to_string(), to.to_string());
        db.call(move |conn| Ok(store::move_member(conn, &from, &to)?))
            .await?;
    }
    Ok(())
}

/// Every actor name history may hold for a user: their ID, and the `sub` of
/// each sign-in. `user` is any one of these.
pub fn actors(conn: &Connection, user: &str) -> Result<Vec<String>, ApiError> {
    let id: String = conn
        .query_row(
            "SELECT user_id FROM sign_ins WHERE sub = ?1 AND user_id != ?1 LIMIT 1",
            [user],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_else(|| user.to_string());
    let mut statement =
        conn.prepare("SELECT sub FROM sign_ins WHERE user_id = ?1 AND sub != ?1 ORDER BY sub")?;
    let mut actors = vec![format!("user:{id}")];
    for sub in statement.query_map([&id], |row| row.get::<_, String>(0))? {
        actors.push(format!("user:{}", sub?));
    }
    Ok(actors)
}

/// The verified email of the person an actor in history stands for, if known.
/// `agent:…` actors have none.
pub fn email_of(conn: &Connection, actor: &str) -> Result<Option<String>, ApiError> {
    let Some(user) = actor.strip_prefix("user:") else {
        return Ok(None);
    };
    let found: Option<Option<String>> = conn
        .query_row(
            "SELECT email FROM users WHERE id = COALESCE(
                 (SELECT user_id FROM sign_ins WHERE sub = ?1 AND user_id != ?1 LIMIT 1), ?1)",
            [user],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.flatten())
}

/// A person who has signed in with a verified email.
#[derive(Serialize)]
pub struct User {
    pub email: String,
    /// False after a reset, until the next sign-in links to them.
    pub linked: bool,
}

/// Everyone who can have their sign-in reset, by address.
pub fn list(conn: &Connection) -> Result<Vec<User>, ApiError> {
    let mut statement = conn.prepare(
        "SELECT email, EXISTS (SELECT 1 FROM sign_ins WHERE user_id = users.id AND active = 1)
         FROM users WHERE email IS NOT NULL ORDER BY email",
    )?;
    let users = statement.query_map([], |row| {
        Ok(User {
            email: row.get(0)?,
            linked: row.get(1)?,
        })
    })?;
    Ok(users.collect::<Result<_, _>>()?)
}

/// Whether someone has signed in with this verified address.
pub fn known(conn: &Connection, email: &str) -> Result<bool, ApiError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM users WHERE email = ?1)",
        [email],
        |row| row.get(0),
    )?)
}

/// Lets the next verified sign-in with this address link to its user again.
/// The old sign-ins stay, so that history still shows who it was.
pub fn reset_sign_in(conn: &Connection, email: &str) -> Result<Option<String>, ApiError> {
    let id: Option<String> = conn
        .query_row("SELECT id FROM users WHERE email = ?1", [email], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(id) = &id {
        conn.execute("UPDATE sign_ins SET active = 0 WHERE user_id = ?1", [id])?;
    }
    Ok(id)
}

/// Once, when upgrading: every `sub` that already holds a role becomes a user
/// ID, so no history has to be rewritten. Where one address holds two, the
/// newest is the user and the other an earlier sign-in of it.
pub fn import_earlier(state: &AppState) -> Result<(), String> {
    let fail = |err: ApiError| format!("importing users: {err:?}");
    let domains = {
        let conn = state.system.lock_blocking();
        let done: bool = conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM meta WHERE key = 'users_imported')",
                [],
                |row| row.get(0),
            )
            .map_err(|err| err.to_string())?;
        if done {
            return Ok(());
        }
        store::domains(&conn).map_err(fail)?
    };

    let mut bound = Vec::new();
    for domain in &domains {
        let db = state.domain_db(&domain.id).map_err(fail)?;
        let conn = db.lock_blocking();
        bound.extend(store::bound_members(&conn).map_err(fail)?);
    }
    // Newest first.
    bound.sort_by(|a, b| b.created_at.cmp(&a.created_at));

    let mut moves = Vec::new();
    {
        let conn = state.system.lock_blocking();
        for member in &bound {
            let holder: Option<String> = conn
                .query_row(
                    "SELECT id FROM users WHERE email = ?1",
                    [&member.email],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| err.to_string())?;
            match holder {
                None => conn.execute(
                    "INSERT OR IGNORE INTO users (id, email) VALUES (?1, ?2)",
                    params![member.user_id, member.email],
                ),
                Some(id) if id != member.user_id => {
                    moves.push((member.user_id.clone(), id.clone()));
                    conn.execute(
                        "INSERT OR IGNORE INTO sign_ins (issuer, sub, user_id, active)
                         VALUES (?1, ?2, ?3, 0)",
                        params![EARLIER, member.user_id, id],
                    )
                }
                Some(_) => Ok(0),
            }
            .map_err(|err| err.to_string())?;
        }
    }
    for domain in &domains {
        let db = state.domain_db(&domain.id).map_err(fail)?;
        let conn = db.lock_blocking();
        for (from, to) in &moves {
            store::move_member(&conn, from, to).map_err(|err| err.to_string())?;
        }
    }
    state
        .system
        .lock_blocking()
        .execute(
            "INSERT INTO meta (key, value) VALUES ('users_imported', '1')",
            [],
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}
