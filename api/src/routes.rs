//! The REST API, under `/api/v1`.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{FromRequest, FromRequestParts, Path, Query, Request, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{
    auth::{Caller, Registration, Via},
    backup,
    error::{ApiError, problem},
    policy::{Action, Grant, Role, allowed},
    removal_of_domain,
    state::AppState,
    store::{self, Who},
    users,
};

pub(crate) type Shared = Arc<AppState>;

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/backups", get(backup_status))
        .route("/api/v1/me", get(me))
        .route("/api/v1/domains", get(list_domains).post(create_domain))
        .route(
            "/api/v1/domains/{d}",
            patch(update_domain).delete(delete_domain),
        )
        .route("/api/v1/users", get(list_users))
        .route(
            "/api/v1/users/sign-ins",
            axum::routing::delete(reset_sign_in),
        )
        .route(
            "/api/v1/domains/{d}/members",
            get(list_members).put(set_member).delete(remove_member),
        )
        .route("/api/v1/domains/{d}/candidates", get(candidates))
        .route("/api/v1/domains/{d}/audit", get(domain_audit))
        .route("/api/v1/audit", get(system_audit))
        .route("/api/v1/agents", get(list_agents).post(register_agent))
        .route(
            "/api/v1/agents/{name}",
            patch(update_agent).delete(remove_agent),
        )
        .merge(crate::document_routes::router())
        .merge(crate::history_routes::router())
        .merge(crate::chat_routes::router())
        .merge(crate::import_routes::router())
        .fallback(|| async { problem(StatusCode::NOT_FOUND, "Not Found", None) })
        .method_not_allowed_fallback(|| async {
            problem(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed", None)
        })
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::cors::layer,
        ))
        // Outermost, so that every refusal goes through it.
        .layer(axum::middleware::from_fn(|request, next| {
            crate::drain::layer(crate::document_routes::UPLOAD_LIMIT, request, next)
        }))
        .with_state(state)
}

// ----- extractors -----

impl FromRequestParts<Shared> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        // Dev tokens are no secret. Refusing other host names stops a web page
        // that points its own name at this machine from using them.
        if state.verifier.config().dev_sign_in && !is_local_host(parts) {
            return Err(ApiError::Forbidden);
        }
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized("a bearer token is required"))?;
        let claims = state.verifier.verify(token).await?;

        let config = state.verifier.config();
        let mut unconnected = None;
        let registration = match claims
            .azp
            .as_deref()
            .and_then(|client| Caller::agent_name(client, config))
        {
            None => Registration::Unknown,
            Some(name) => {
                let name = name.to_string();
                let lookup = name.clone();
                match state
                    .system
                    .call(move |conn| store::agent(conn, &lookup))
                    .await?
                {
                    None => Registration::Unknown,
                    Some(agent) if agent.enabled => {
                        if !agent.connected {
                            unconnected = Some(name);
                        }
                        Registration::Enabled
                    }
                    Some(_) => Registration::Disabled,
                }
            }
        };
        let mut caller = Caller::from_claims(claims, config, registration)?;
        if let Some(name) = unconnected {
            state
                .system
                .call(move |conn| store::connect_agent(conn, &name))
                .await?;
        }
        if !matches!(caller.via, Via::Agent(_)) {
            caller.user_id = users::resolve(
                state,
                &config.issuer,
                &caller.subject,
                caller.email.as_deref(),
            )
            .await?;
            caller.actor = format!("user:{}", caller.user_id);
        }
        Ok(caller)
    }
}

/// Whether the request was addressed to this machine by a loopback name.
fn is_local_host(parts: &Parts) -> bool {
    // HTTP/2 names the host in the address, HTTP/1 in a header.
    let host = parts.uri.authority().map(|a| a.as_str()).or_else(|| {
        parts
            .headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
    });
    host.is_some_and(|host| {
        let name = match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => host,
        };
        matches!(name, "localhost" | "127.0.0.1" | "[::1]")
    })
}

/// A JSON body whose faults are answered as problem details.
pub(crate) struct Body<T>(pub T);

impl<T: DeserializeOwned> FromRequest<Shared> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &Shared) -> Result<Self, ApiError> {
        Json::<T>::from_request(request, state)
            .await
            .map(|Json(value)| Self(value))
            .map_err(|err| ApiError::BadRequest(err.body_text()))
    }
}

/// Query parameters whose faults are answered as problem details.
pub(crate) struct Params<T>(pub T);

impl<T: DeserializeOwned> FromRequestParts<Shared> for Params<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(value)| Self(value))
            .map_err(|err| ApiError::BadRequest(err.body_text()))
    }
}

pub(crate) fn require(grant: Grant, action: Action) -> Result<(), ApiError> {
    if allowed(grant, action) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

fn require_system_admin(caller: &Caller) -> Result<(), ApiError> {
    require(
        Grant {
            role: None,
            system_admin: caller.system_admin,
        },
        Action::ManageSystem,
    )
}

// ----- health and identity -----

#[derive(Serialize)]
struct Health {
    status: &'static str,
    /// Only for a signed-in system admin.
    #[serde(skip_serializing_if = "Option::is_none")]
    backups: Option<backup::View>,
}

/// Needs no sign-in, because OpenShift probes cannot sign in. Without one it
/// returns only a status. A signed-in system admin also gets the backup
/// status; a token that is missing or not valid is not an error here, and a
/// failed backup never changes the status.
async fn health(State(state): State<Shared>, caller: Result<Caller, ApiError>) -> Json<Health> {
    let backups = match caller {
        Ok(caller) if caller.system_admin => Some(backup::view(&state).await),
        _ => None,
    };
    Json(Health {
        status: "ok",
        backups,
    })
}

async fn backup_status(
    State(state): State<Shared>,
    caller: Caller,
) -> Result<Json<backup::View>, ApiError> {
    require_system_admin(&caller)?;
    Ok(Json(backup::view(&state).await))
}

#[derive(Serialize)]
struct DomainEntry {
    #[serde(flatten)]
    domain: store::Domain,
    /// The caller's role; absent for a system admin who holds none.
    role: Option<Role>,
}

#[derive(Serialize)]
struct Me {
    actor: String,
    /// Every name history may hold for the caller, `actor` included.
    actors: Vec<String>,
    client: String,
    email: Option<String>,
    system_admin: bool,
    domains: Vec<DomainEntry>,
}

async fn me(State(state): State<Shared>, caller: Caller) -> Result<Json<Me>, ApiError> {
    let domains = own_domains(&state, &caller).await?;
    let actors = match caller.via {
        Via::Agent(_) => vec![caller.actor.clone()],
        _ => {
            let user = caller.user_id.clone();
            state
                .system
                .call(move |conn| users::actors(conn, &user))
                .await?
        }
    };
    Ok(Json(Me {
        actor: caller.actor,
        actors,
        client: caller.client,
        email: caller.email,
        system_admin: caller.system_admin,
        domains,
    }))
}

/// The domains the caller holds a role in. Archived ones are left out.
async fn own_domains(state: &Shared, caller: &Caller) -> Result<Vec<DomainEntry>, ApiError> {
    let all = state.system.call(|conn| store::domains(conn)).await?;
    let mut own = Vec::new();
    for domain in all.into_iter().filter(|domain| !domain.archived) {
        if let Some(role) = state.role_in(caller, &domain.id).await? {
            own.push(DomainEntry {
                domain,
                role: Some(role),
            });
        }
    }
    Ok(own)
}

// ----- domains -----

#[derive(Deserialize)]
struct ListDomains {
    scope: Option<String>,
}

async fn list_domains(
    State(state): State<Shared>,
    caller: Caller,
    Params(query): Params<ListDomains>,
) -> Result<Json<Vec<DomainEntry>>, ApiError> {
    match query.scope.as_deref() {
        None | Some("own") => Ok(Json(own_domains(&state, &caller).await?)),
        // A system admin manages domains, so sees all of them, without content.
        Some("all") => {
            require_system_admin(&caller)?;
            let all = state.system.call(|conn| store::domains(conn)).await?;
            let mut entries = Vec::new();
            for domain in all {
                let role = state.role_in(&caller, &domain.id).await?;
                entries.push(DomainEntry { domain, role });
            }
            Ok(Json(entries))
        }
        Some(_) => Err(ApiError::BadRequest("scope is own or all".into())),
    }
}

fn clean_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "a name is 1 to 60 characters, with no control characters".into(),
        ));
    }
    Ok(name.to_string())
}

fn clean_colour(colour: &str) -> Result<String, ApiError> {
    let digits = colour.strip_prefix('#').unwrap_or("");
    if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(colour.to_lowercase())
    } else {
        Err(ApiError::BadRequest(
            "a colour is # followed by six hexadecimal digits".into(),
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewDomain {
    name: String,
    colour: Option<String>,
}

async fn create_domain(
    State(state): State<Shared>,
    caller: Caller,
    Body(body): Body<NewDomain>,
) -> Result<(StatusCode, Json<store::Domain>), ApiError> {
    require(
        Grant {
            role: None,
            system_admin: caller.system_admin,
        },
        Action::ManageDomains,
    )?;
    let name = clean_name(&body.name)?;
    let colour = body.colour.as_deref().map(clean_colour).transpose()?;
    let id = Uuid::new_v4().to_string();

    // The directory, its database and the creator's role come first, so a
    // domain in the list always has its creator as an admin.
    let granted = match grant_creator(&state, &caller, &id).await {
        Ok(granted) => granted,
        Err(err) => {
            state.discard_domain(&id);
            return Err(err);
        }
    };
    let actor = caller.actor.clone();
    let new_id = id.clone();
    let created = state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            let domain = store::Domain {
                colour: match colour {
                    Some(colour) => colour,
                    None => store::next_colour(&tx)?.to_string(),
                },
                id: new_id,
                name,
                archived: false,
            };
            store::insert_domain(&tx, &domain)?;
            store::audit(&tx, &actor, "domain.created", &domain.id, &domain.name)?;
            if granted {
                // As for any role a system admin gives: no person is named.
                store::audit(
                    &tx,
                    &actor,
                    "role.changed",
                    &domain.id,
                    Role::Admin.as_str(),
                )?;
            }
            tx.commit()?;
            Ok(domain)
        })
        .await;
    match created {
        Ok(domain) => Ok((StatusCode::CREATED, Json(domain))),
        Err(err) => {
            state.discard_domain(&id);
            Err(err)
        }
    }
}

/// Makes whoever creates a domain its admin. A role is listed and removed by
/// email address, so a creator whose token has none is given none. The role is
/// bound to the creator at once, so an unverified address opens it to nobody
/// else. Returns whether a role was given.
async fn grant_creator(state: &Shared, caller: &Caller, id: &str) -> Result<bool, ApiError> {
    let db = state.domain_db(id)?;
    let Some(email) = caller.email.clone().or(caller.unverified_email.clone()) else {
        return Ok(false);
    };
    let caller = caller.clone();
    db.call(move |conn| {
        let tx = conn.transaction()?;
        let role = Role::Admin;
        store::set_member(&tx, Who::Email(&email), role)?;
        store::bind_member(&tx, &email, &caller.user_id)?;
        store::audit(&tx, &caller.actor, "role.granted", &email, role.as_str())?;
        tx.commit()?;
        Ok(true)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DomainChange {
    name: Option<String>,
    colour: Option<String>,
    archived: Option<bool>,
}

async fn update_domain(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
    Body(body): Body<DomainChange>,
) -> Result<Json<store::Domain>, ApiError> {
    let (_, grant) = state.access(&caller, &id).await?;
    require(grant, Action::ManageDomains)?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let colour = body.colour.as_deref().map(clean_colour).transpose()?;
    let actor = caller.actor;
    let id = Uuid::parse_str(&id)
        .map_err(|_| ApiError::NotFound)?
        .to_string();
    let updated = state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            let mut domain = store::domain(&tx, &id)?.ok_or(ApiError::NotFound)?;
            let before = domain.clone();
            if let Some(name) = name {
                domain.name = name;
            }
            if let Some(colour) = colour {
                domain.colour = colour;
            }
            if let Some(archived) = body.archived {
                domain.archived = archived;
            }
            store::update_domain(&tx, &domain)?;
            if domain.name != before.name {
                store::audit(
                    &tx,
                    &actor,
                    "domain.renamed",
                    &id,
                    &format!("{} -> {}", before.name, domain.name),
                )?;
            }
            if domain.colour != before.colour {
                store::audit(&tx, &actor, "domain.recoloured", &id, &domain.colour)?;
            }
            if domain.archived != before.archived {
                let event = if domain.archived {
                    "domain.archived"
                } else {
                    "domain.restored"
                };
                store::audit(&tx, &actor, event, &id, &domain.name)?;
            }
            tx.commit()?;
            Ok(domain)
        })
        .await?;
    Ok(Json(updated))
}

#[derive(Deserialize)]
struct DeleteDomain {
    /// The domain's name, typed by the person, so that it is meant.
    name: String,
}

/// Deletes an archived domain for good, with its backups.
async fn delete_domain(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
    Params(query): Params<DeleteDomain>,
) -> Result<StatusCode, ApiError> {
    require_system_admin(&caller)?;
    let id = Uuid::parse_str(&id)
        .map_err(|_| ApiError::NotFound)?
        .to_string();
    removal_of_domain::delete(&state, caller.actor, id, query.name).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SignInKey {
    email: String,
}

async fn list_users(
    State(state): State<Shared>,
    caller: Caller,
) -> Result<Json<Vec<users::User>>, ApiError> {
    require_system_admin(&caller)?;
    Ok(Json(state.system.call(|conn| users::list(conn)).await?))
}

/// For a person whose account was made anew in the same realm, and so is not
/// linked by itself.
async fn reset_sign_in(
    State(state): State<Shared>,
    caller: Caller,
    Params(key): Params<SignInKey>,
) -> Result<StatusCode, ApiError> {
    require_system_admin(&caller)?;
    let email = key.email.trim().to_lowercase();
    state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            let id = users::reset_sign_in(&tx, &email)?.ok_or(ApiError::NotFound)?;
            store::audit(&tx, &caller.actor, "user.sign_in_reset", &id, "")?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- members -----

async fn list_members(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Vec<store::Member>>, ApiError> {
    let (domain, grant) = state.access(&caller, &id).await?;
    require(grant, Action::AssignRoles)?;
    let db = state.domain_db(&domain.id)?;
    let mut members = db.call(|conn| store::members(conn)).await?;
    // For an agent, "signed in" is kept with its registration.
    let agents = state.system.call(|conn| store::agents(conn)).await?;
    for member in &mut members {
        if let Some(name) = &member.agent {
            member.signed_in = agents.iter().any(|a| a.connected && &a.name == name);
        }
    }
    Ok(Json(members))
}

#[derive(Deserialize)]
struct Candidate {
    email: Option<String>,
}

/// What can be given a role. Other people's addresses go to a system admin
/// only; anyone else may ask about one address.
#[derive(Serialize)]
struct Candidates {
    agents: Vec<store::Agent>,
    people: Vec<String>,
    known: Option<bool>,
}

async fn candidates(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
    Params(query): Params<Candidate>,
) -> Result<Json<Candidates>, ApiError> {
    let (_, grant) = state.access(&caller, &id).await?;
    require(grant, Action::AssignRoles)?;
    let email = query.email.map(|email| email.trim().to_lowercase());
    let everyone = caller.system_admin;
    let answer = state
        .system
        .call(move |conn| {
            Ok(Candidates {
                agents: store::agents(conn)?,
                people: if everyone {
                    users::list(conn)?.into_iter().map(|u| u.email).collect()
                } else {
                    Vec::new()
                },
                known: email.map(|email| users::known(conn, &email)).transpose()?,
            })
        })
        .await?;
    Ok(Json(answer))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberRole {
    email: Option<String>,
    agent: Option<String>,
    role: Role,
}

#[derive(Deserialize)]
struct MemberKey {
    email: Option<String>,
    agent: Option<String>,
}

/// Exactly one of an email address or an agent name.
fn member_key(
    email: Option<String>,
    agent: Option<String>,
) -> Result<(Option<String>, Option<String>), ApiError> {
    match (email, agent) {
        (Some(email), None) => {
            let email = email.trim().to_lowercase();
            let valid = email.len() <= 254
                && email.split_once('@').is_some_and(|(local, host)| {
                    !local.is_empty()
                        && host.contains('.')
                        && !email.chars().any(char::is_whitespace)
                });
            if valid {
                Ok((Some(email), None))
            } else {
                Err(ApiError::BadRequest("that is not an email address".into()))
            }
        }
        (None, Some(agent)) => Ok((None, Some(agent))),
        _ => Err(ApiError::BadRequest(
            "give either email or agent, and not both".into(),
        )),
    }
}

async fn set_member(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
    Body(body): Body<MemberRole>,
) -> Result<StatusCode, ApiError> {
    let (domain, grant) = state.access(&caller, &id).await?;
    require(grant, Action::AssignRoles)?;
    if domain.archived {
        return Err(ApiError::Conflict("the domain is archived".into()));
    }
    let (email, agent) = member_key(body.email, body.agent)?;
    if agent.is_some() && body.role == Role::Admin {
        return Err(ApiError::BadRequest(
            "an agent can be given read or read-write, never admin".into(),
        ));
    }
    if let Some(name) = agent.clone() {
        let registered = state
            .system
            .call(move |conn| store::agent(conn, &name))
            .await?;
        if registered.is_none() {
            return Err(ApiError::BadRequest("that agent is not registered".into()));
        }
    }
    let target = email.clone().or(agent.clone()).unwrap_or_default();
    let role = body.role;
    let actor = caller.actor.clone();
    let db = state.domain_db(&domain.id)?;
    let existed = db
        .call(move |conn| {
            let tx = conn.transaction()?;
            let who = match (&email, &agent) {
                (Some(email), _) => Who::Email(email),
                (_, Some(agent)) => Who::Agent(agent),
                _ => unreachable!("member_key gives one of them"),
            };
            let existed = store::set_member(&tx, who, role)?;
            let event = if existed {
                "role.changed"
            } else {
                "role.granted"
            };
            store::audit(&tx, &actor, event, &target, role.as_str())?;
            tx.commit()?;
            Ok(existed)
        })
        .await?;
    record_system_role_change(&state, &caller, &domain.id, role.as_str()).await?;
    Ok(if existed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    })
}

async fn remove_member(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
    Params(key): Params<MemberKey>,
) -> Result<StatusCode, ApiError> {
    let (domain, grant) = state.access(&caller, &id).await?;
    require(grant, Action::AssignRoles)?;
    if domain.archived {
        return Err(ApiError::Conflict("the domain is archived".into()));
    }
    let (email, agent) = member_key(key.email, key.agent)?;
    let target = email.clone().or(agent.clone()).unwrap_or_default();
    let actor = caller.actor.clone();
    let db = state.domain_db(&domain.id)?;
    db.call(move |conn| {
        let tx = conn.transaction()?;
        let who = match (&email, &agent) {
            (Some(email), _) => Who::Email(email),
            (_, Some(agent)) => Who::Agent(agent),
            _ => unreachable!("member_key gives one of them"),
        };
        if !store::remove_member(&tx, who)? {
            return Err(ApiError::NotFound);
        }
        store::audit(&tx, &actor, "role.removed", &target, "")?;
        tx.commit()?;
        Ok(())
    })
    .await?;
    record_system_role_change(&state, &caller, &domain.id, "removed").await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A system admin's role changes are also recorded centrally, naming the
/// domain and the role but not the person.
async fn record_system_role_change(
    state: &Shared,
    caller: &Caller,
    domain_id: &str,
    detail: &str,
) -> Result<(), ApiError> {
    if !caller.system_admin {
        return Ok(());
    }
    let (actor, domain_id, detail) = (
        caller.actor.clone(),
        domain_id.to_string(),
        detail.to_string(),
    );
    state
        .system
        .call(move |conn| store::audit(conn, &actor, "role.changed", &domain_id, &detail))
        .await
}

// ----- audit -----

#[derive(Deserialize)]
struct Page {
    before: Option<i64>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct AuditPage {
    items: Vec<store::AuditEntry>,
    /// Pass as `before` to get the next page; absent at the end.
    next: Option<i64>,
}

fn audit_page(items: Vec<store::AuditEntry>, limit: usize) -> Json<AuditPage> {
    let next = (items.len() == limit)
        .then(|| items.last().map(|entry| entry.seq))
        .flatten();
    Json(AuditPage { items, next })
}

fn page_limit(page: &Page) -> Result<usize, ApiError> {
    match page.limit {
        None => Ok(50),
        Some(limit @ 1..=200) => Ok(limit),
        Some(_) => Err(ApiError::BadRequest("limit is 1 to 200".into())),
    }
}

async fn domain_audit(
    State(state): State<Shared>,
    caller: Caller,
    Path(id): Path<String>,
    Params(page): Params<Page>,
) -> Result<Json<AuditPage>, ApiError> {
    let (domain, grant) = state.access(&caller, &id).await?;
    require(grant, Action::ViewDomainAudit)?;
    let limit = page_limit(&page)?;
    let db = state.domain_db(&domain.id)?;
    let items = db
        .call(move |conn| store::audit_page(conn, page.before, limit))
        .await?;
    Ok(audit_page(items, limit))
}

async fn system_audit(
    State(state): State<Shared>,
    caller: Caller,
    Params(page): Params<Page>,
) -> Result<Json<AuditPage>, ApiError> {
    require_system_admin(&caller)?;
    let limit = page_limit(&page)?;
    let items = state
        .system
        .call(move |conn| store::audit_page(conn, page.before, limit))
        .await?;
    Ok(audit_page(items, limit))
}

// ----- agents -----

async fn list_agents(
    State(state): State<Shared>,
    caller: Caller,
) -> Result<Json<Vec<store::Agent>>, ApiError> {
    require_system_admin(&caller)?;
    Ok(Json(state.system.call(|conn| store::agents(conn)).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAgent {
    name: String,
}

/// Lower-case words joined by single hyphens, so the client ID
/// `split-brain-agent-<name>` is easy to pick out in Keycloak.
fn valid_agent_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

async fn register_agent(
    State(state): State<Shared>,
    caller: Caller,
    Body(body): Body<NewAgent>,
) -> Result<(StatusCode, Json<store::Agent>), ApiError> {
    require_system_admin(&caller)?;
    if !valid_agent_name(&body.name) {
        return Err(ApiError::BadRequest(
            "an agent name is lower-case letters and digits, joined by single hyphens, up to 40 characters".into(),
        ));
    }
    let actor = caller.actor;
    let agent = state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            store::insert_agent(&tx, &body.name)?;
            store::audit(&tx, &actor, "agent.registered", &body.name, "")?;
            let agent = store::agent(&tx, &body.name)?.ok_or(ApiError::Internal)?;
            tx.commit()?;
            Ok(agent)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(agent)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentChange {
    enabled: bool,
}

async fn update_agent(
    State(state): State<Shared>,
    caller: Caller,
    Path(name): Path<String>,
    Body(body): Body<AgentChange>,
) -> Result<Json<store::Agent>, ApiError> {
    require_system_admin(&caller)?;
    let actor = caller.actor;
    let agent = state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            let changed = tx.execute(
                "UPDATE agents SET enabled = ?2 WHERE name = ?1",
                rusqlite::params![name, body.enabled],
            )?;
            if changed == 0 {
                return Err(ApiError::NotFound);
            }
            let event = if body.enabled {
                "agent.enabled"
            } else {
                "agent.disabled"
            };
            store::audit(&tx, &actor, event, &name, "")?;
            let agent = store::agent(&tx, &name)?.ok_or(ApiError::Internal)?;
            tx.commit()?;
            Ok(agent)
        })
        .await?;
    Ok(Json(agent))
}

/// Removes the registration. Roles the agent holds stay in the domains, and do
/// nothing until the agent is registered again.
async fn remove_agent(
    State(state): State<Shared>,
    caller: Caller,
    Path(name): Path<String>,
) -> Result<Response, ApiError> {
    require_system_admin(&caller)?;
    let actor = caller.actor;
    state
        .system
        .call(move |conn| {
            let tx = conn.transaction()?;
            if tx.execute("DELETE FROM agents WHERE name = ?1", [&name])? == 0 {
                return Err(ApiError::NotFound);
            }
            store::audit(&tx, &actor, "agent.removed", &name, "")?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
