//! What is kept in `system.db` and in each domain's `state.db`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    auth::{Caller, Via},
    error::{ApiError, is_unique},
    policy::{Role, acting_for},
};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

pub fn system_migrations() -> Vec<String> {
    vec![
        format!(
            "CREATE TABLE domains (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             name_key TEXT NOT NULL,
             colour TEXT NOT NULL,
             archived INTEGER NOT NULL DEFAULT 0,
             created_at TEXT NOT NULL DEFAULT ({NOW})
         );
         CREATE UNIQUE INDEX domains_active_name ON domains (name_key) WHERE archived = 0;
         CREATE TABLE agents (
             name TEXT PRIMARY KEY,
             enabled INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT ({NOW})
         );
         {AUDIT}"
        ),
        // Step 5: the IDs of documents that were permanently removed.
        "CREATE TABLE removed_documents (id TEXT PRIMARY KEY);".to_string(),
        // Our own user IDs and the sign-ins that point to them, and the IDs of
        // domains that were deleted.
        "CREATE TABLE users (
             id TEXT PRIMARY KEY,
             email TEXT UNIQUE,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         );
         CREATE TABLE sign_ins (
             issuer TEXT NOT NULL,
             sub TEXT NOT NULL,
             user_id TEXT NOT NULL,
             active INTEGER NOT NULL DEFAULT 1,
             PRIMARY KEY (issuer, sub)
         );
         CREATE INDEX sign_ins_user ON sign_ins (user_id);
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE removed_domains (id TEXT PRIMARY KEY);"
            .to_string(),
        // When an agent first signed in, to show the ones that never have.
        "ALTER TABLE agents ADD COLUMN connected_at TEXT;".to_string(),
    ]
}

pub fn state_migrations() -> Vec<String> {
    vec![
        format!(
            "CREATE TABLE members (
                 id INTEGER PRIMARY KEY,
                 subject TEXT UNIQUE,
                 email TEXT UNIQUE,
                 agent TEXT UNIQUE,
                 role TEXT NOT NULL CHECK (role IN ('read', 'read-write', 'admin')),
                 created_at TEXT NOT NULL DEFAULT ({NOW}),
                 CHECK ((email IS NULL) != (agent IS NULL)),
                 CHECK (agent IS NULL OR role != 'admin')
             );
             {AUDIT}"
        ),
        // Step 3: the document format version, and the log of every commit.
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE changes (
             seq INTEGER PRIMARY KEY AUTOINCREMENT,
             at TEXT NOT NULL,
             actor TEXT NOT NULL,
             via TEXT,
             document TEXT NOT NULL,
             kind TEXT NOT NULL,
             title TEXT NOT NULL,
             reason TEXT,
             commit_id TEXT NOT NULL UNIQUE
         );
         CREATE INDEX changes_document ON changes (document);"
            .to_string(),
        // Step 5: permanent removal keeps a document's rows with the title
        // blanked, and a commit that was dropped has no ID any more.
        "CREATE TABLE changes_new (
             seq INTEGER PRIMARY KEY AUTOINCREMENT,
             at TEXT NOT NULL,
             actor TEXT NOT NULL,
             via TEXT,
             document TEXT NOT NULL,
             kind TEXT NOT NULL,
             title TEXT NOT NULL,
             reason TEXT,
             commit_id TEXT UNIQUE,
             removed INTEGER NOT NULL DEFAULT 0
         );
         INSERT INTO changes_new (seq, at, actor, via, document, kind, title, reason, commit_id)
             SELECT seq, at, actor, via, document, kind, title, reason, commit_id FROM changes;
         DROP TABLE changes;
         ALTER TABLE changes_new RENAME TO changes;
         CREATE INDEX changes_document ON changes (document);
         CREATE INDEX changes_at ON changes (at);"
            .to_string(),
        // A role belongs to our user ID, not to Keycloak's `sub`.
        "ALTER TABLE members RENAME COLUMN subject TO user_id;".to_string(),
    ]
}

/// Whether a domain's admin has allowed the AI chat to read its documents
/// (the requirements keep outside AI services off until enabled). Kept in
/// the domain's `meta` table, so it is backed up with the domain.
pub fn chat_enabled(conn: &Connection) -> Result<bool, ApiError> {
    Ok(conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'chat_enabled'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .as_deref()
        == Some("1"))
}

pub fn set_chat_enabled(conn: &Connection, enabled: bool) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('chat_enabled', ?1)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [if enabled { "1" } else { "0" }],
    )?;
    Ok(())
}

/// Append-only: nothing in the API updates or deletes rows of this table.
const AUDIT: &str = "CREATE TABLE audit (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    actor TEXT NOT NULL,
    event TEXT NOT NULL,
    target TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT ''
);";

/// Borrowed from the strings above, for opening databases.
pub fn as_refs(migrations: &[String]) -> Vec<&str> {
    migrations.iter().map(String::as_str).collect()
}

#[derive(Serialize)]
pub struct AuditEntry {
    pub seq: i64,
    pub at: String,
    pub actor: String,
    pub event: String,
    pub target: String,
    pub detail: String,
}

pub fn audit(
    conn: &Connection,
    actor: &str,
    event: &str,
    target: &str,
    detail: &str,
) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO audit (actor, event, target, detail) VALUES (?1, ?2, ?3, ?4)",
        params![actor, event, target, detail],
    )?;
    Ok(())
}

/// Newest first. `before` is the sequence number to continue from.
pub fn audit_page(
    conn: &Connection,
    before: Option<i64>,
    limit: usize,
) -> Result<Vec<AuditEntry>, ApiError> {
    let mut statement = conn.prepare(
        "SELECT seq, at, actor, event, target, detail FROM audit
         WHERE seq < ?1 ORDER BY seq DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![before.unwrap_or(i64::MAX), limit as i64], |row| {
        Ok(AuditEntry {
            seq: row.get(0)?,
            at: row.get(1)?,
            actor: row.get(2)?,
            event: row.get(3)?,
            target: row.get(4)?,
            detail: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The IDs of documents that were permanently removed.
pub fn removed_ids(conn: &Connection) -> Result<Vec<String>, ApiError> {
    let mut statement = conn.prepare("SELECT id FROM removed_documents ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The IDs of domains that were deleted.
pub fn removed_domain_ids(conn: &Connection) -> Result<Vec<String>, ApiError> {
    let mut statement = conn.prepare("SELECT id FROM removed_domains ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ----- domains -----

pub const PALETTE: [&str; 8] = [
    "#2563eb", "#16a34a", "#dc2626", "#9333ea", "#ea580c", "#0891b2", "#ca8a04", "#db2777",
];

#[derive(Clone, Serialize)]
pub struct Domain {
    pub id: String,
    pub name: String,
    pub colour: String,
    pub archived: bool,
}

fn domain_from(row: &rusqlite::Row) -> rusqlite::Result<Domain> {
    Ok(Domain {
        id: row.get(0)?,
        name: row.get(1)?,
        colour: row.get(2)?,
        archived: row.get(3)?,
    })
}

pub fn domains(conn: &Connection) -> Result<Vec<Domain>, ApiError> {
    let mut statement =
        conn.prepare("SELECT id, name, colour, archived FROM domains ORDER BY name_key, id")?;
    let rows = statement.query_map([], domain_from)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn domain(conn: &Connection, id: &str) -> Result<Option<Domain>, ApiError> {
    Ok(conn
        .query_row(
            "SELECT id, name, colour, archived FROM domains WHERE id = ?1",
            [id],
            domain_from,
        )
        .optional()?)
}

pub fn name_key(name: &str) -> String {
    name.to_lowercase()
}

/// The next palette colour that is least used.
pub fn next_colour(conn: &Connection) -> Result<&'static str, ApiError> {
    let mut best = (usize::MAX, PALETTE[0]);
    for colour in PALETTE {
        let used: i64 = conn.query_row(
            "SELECT COUNT(*) FROM domains WHERE colour = ?1",
            [colour],
            |row| row.get(0),
        )?;
        if (used as usize) < best.0 {
            best = (used as usize, colour);
        }
    }
    Ok(best.1)
}

pub fn insert_domain(conn: &Connection, domain: &Domain) -> Result<(), ApiError> {
    conn.execute(
        "INSERT INTO domains (id, name, name_key, colour) VALUES (?1, ?2, ?3, ?4)",
        params![
            domain.id,
            domain.name,
            name_key(&domain.name),
            domain.colour
        ],
    )
    .map_err(name_taken)?;
    Ok(())
}

pub fn update_domain(conn: &Connection, domain: &Domain) -> Result<(), ApiError> {
    conn.execute(
        "UPDATE domains SET name = ?2, name_key = ?3, colour = ?4, archived = ?5 WHERE id = ?1",
        params![
            domain.id,
            domain.name,
            name_key(&domain.name),
            domain.colour,
            domain.archived
        ],
    )
    .map_err(name_taken)?;
    Ok(())
}

pub fn delete_domain(conn: &Connection, id: &str) -> Result<(), ApiError> {
    conn.execute("DELETE FROM domains WHERE id = ?1", [id])?;
    Ok(())
}

fn name_taken(err: rusqlite::Error) -> ApiError {
    if is_unique(&err) {
        ApiError::Conflict("another domain that is not archived has this name".into())
    } else {
        err.into()
    }
}

// ----- agents -----

#[derive(Serialize)]
pub struct Agent {
    pub name: String,
    pub client_id: String,
    pub enabled: bool,
    /// Whether it has ever signed in.
    pub connected: bool,
}

fn agent_from(row: &rusqlite::Row) -> rusqlite::Result<Agent> {
    let name: String = row.get(0)?;
    Ok(Agent {
        client_id: format!("{}{name}", crate::auth::AGENT_CLIENT_PREFIX),
        name,
        enabled: row.get(1)?,
        connected: row.get(2)?,
    })
}

pub fn agents(conn: &Connection) -> Result<Vec<Agent>, ApiError> {
    let mut statement =
        conn.prepare("SELECT name, enabled, connected_at IS NOT NULL FROM agents ORDER BY name")?;
    let rows = statement.query_map([], agent_from)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn agent(conn: &Connection, name: &str) -> Result<Option<Agent>, ApiError> {
    Ok(conn
        .query_row(
            "SELECT name, enabled, connected_at IS NOT NULL FROM agents WHERE name = ?1",
            [name],
            agent_from,
        )
        .optional()?)
}

/// Records the first time an agent signed in.
pub fn connect_agent(conn: &Connection, name: &str) -> Result<(), ApiError> {
    conn.execute(
        &format!("UPDATE agents SET connected_at = {NOW} WHERE name = ?1 AND connected_at IS NULL"),
        [name],
    )?;
    Ok(())
}

pub fn insert_agent(conn: &Connection, name: &str) -> Result<(), ApiError> {
    conn.execute("INSERT INTO agents (name) VALUES (?1)", [name])
        .map_err(|err| {
            if is_unique(&err) {
                ApiError::Conflict("an agent with this name is already registered".into())
            } else {
                err.into()
            }
        })?;
    Ok(())
}

// ----- members -----

#[derive(Serialize)]
pub struct Member {
    pub email: Option<String>,
    pub agent: Option<String>,
    pub role: Role,
    /// Whether the person has signed in since being given the role.
    pub signed_in: bool,
}

pub enum Who<'a> {
    Email(&'a str),
    Agent(&'a str),
}

pub fn members(conn: &Connection) -> Result<Vec<Member>, ApiError> {
    let mut statement = conn.prepare(
        "SELECT email, agent, role, user_id IS NOT NULL FROM members
         ORDER BY agent IS NOT NULL, COALESCE(email, agent)",
    )?;
    let rows = statement.query_map([], |row| {
        let role: String = row.get(2)?;
        Ok(Member {
            email: row.get(0)?,
            agent: row.get(1)?,
            role: Role::parse(&role).ok_or(rusqlite::Error::InvalidQuery)?,
            signed_in: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Gives or changes a role. Returns whether a role existed before.
pub fn set_member(conn: &Connection, who: Who, role: Role) -> Result<bool, ApiError> {
    let (column, value) = match who {
        Who::Email(email) => ("email", email),
        Who::Agent(agent) => ("agent", agent),
    };
    let changed = conn.execute(
        &format!("UPDATE members SET role = ?2 WHERE {column} = ?1"),
        params![value, role.as_str()],
    )?;
    if changed == 0 {
        conn.execute(
            &format!("INSERT INTO members ({column}, role) VALUES (?1, ?2)"),
            params![value, role.as_str()],
        )?;
    }
    Ok(changed > 0)
}

/// Binds a role given by email to its user, without waiting for a sign-in.
pub fn bind_member(conn: &Connection, email: &str, user_id: &str) -> Result<(), ApiError> {
    conn.execute(
        "UPDATE members SET user_id = ?2 WHERE email = ?1",
        params![email, user_id],
    )?;
    Ok(())
}

pub fn remove_member(conn: &Connection, who: Who) -> Result<bool, ApiError> {
    let (column, value) = match who {
        Who::Email(email) => ("email", email),
        Who::Agent(agent) => ("agent", agent),
    };
    let changed = conn.execute(&format!("DELETE FROM members WHERE {column} = ?1"), [value])?;
    Ok(changed > 0)
}

pub struct BoundMember {
    pub user_id: String,
    pub email: String,
    pub created_at: String,
}

/// People's roles that already belong to someone.
pub fn bound_members(conn: &Connection) -> Result<Vec<BoundMember>, ApiError> {
    let mut statement = conn.prepare(
        "SELECT user_id, email, created_at FROM members
         WHERE user_id IS NOT NULL AND email IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(BoundMember {
            user_id: row.get(0)?,
            email: row.get(1)?,
            created_at: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Gives one user's role to another. Where the other already has one here,
/// theirs stands and the first is dropped.
pub fn move_member(conn: &Connection, from: &str, to: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE OR IGNORE members SET user_id = ?2 WHERE user_id = ?1",
        params![from, to],
    )?;
    conn.execute("DELETE FROM members WHERE user_id = ?1", [from])?;
    Ok(())
}

fn agent_role(conn: &Connection, name: &str) -> Result<Option<Role>, ApiError> {
    role_where(conn, "agent = ?1", name)
}

fn role_where(conn: &Connection, condition: &str, value: &str) -> Result<Option<Role>, ApiError> {
    let role: Option<String> = conn
        .query_row(
            &format!("SELECT role FROM members WHERE {condition}"),
            [value],
            |row| row.get(0),
        )
        .optional()?;
    Ok(role.as_deref().and_then(Role::parse))
}

/// A person's own role. A role given by email waits until their first request
/// with a verified email, and then belongs to their user ID.
fn user_role(conn: &Connection, caller: &Caller) -> Result<Option<Role>, ApiError> {
    if let Some(role) = role_where(conn, "user_id = ?1", &caller.user_id)? {
        return Ok(Some(role));
    }
    let Some(email) = &caller.email else {
        return Ok(None);
    };
    conn.execute(
        "UPDATE members SET user_id = ?1 WHERE email = ?2 AND user_id IS NULL",
        params![caller.user_id, email],
    )?;
    role_where(conn, "user_id = ?1", &caller.user_id)
}

/// The caller's role in one domain, after the rules for apps acting for users.
pub fn role_of(conn: &Connection, caller: &Caller) -> Result<Option<Role>, ApiError> {
    match &caller.via {
        Via::Web => user_role(conn, caller),
        Via::Agent(name) => agent_role(conn, name),
        Via::App(name) => Ok(acting_for(
            agent_role(conn, name)?,
            user_role(conn, caller)?,
        )),
    }
}
