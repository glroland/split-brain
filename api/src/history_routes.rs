//! History, restore, the trash, the change list and permanent removal, under
//! `/api/v1/domains/{d}`.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Deserialize;

use crate::{
    auth::{Caller, Via},
    docs::{self, ChangeEntry, ChangeFilter, RevisionPage, TrashEntry},
    document_routes::{Page, actor, document_id, open, open_with_grant, page_size, reason},
    error::ApiError,
    index,
    policy::{Action, Role},
    routes::{Body, Params, Shared},
    users,
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route(
            "/api/v1/domains/{d}/documents/{id}/revisions",
            get(revisions),
        )
        .route("/api/v1/domains/{d}/documents/{id}/restore", post(restore))
        .route(
            "/api/v1/domains/{d}/documents/{id}/permanent",
            delete(remove_permanently),
        )
        .route("/api/v1/domains/{d}/trash", get(trash))
        .route("/api/v1/domains/{d}/trash/count", get(trash_count))
        .route("/api/v1/domains/{d}/changes", get(changes))
        .route("/api/v1/domains/{d}/updates", get(updates))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionQuery {
    cursor: Option<String>,
    limit: Option<String>,
}

async fn revisions(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    Params(query): Params<RevisionQuery>,
) -> Result<Json<RevisionPage>, ApiError> {
    let (_, docs, grant) = open_with_grant(&state, &caller, &domain, Action::ReadContent).await?;
    let limit = match query.limit {
        None => 20,
        Some(limit) => match limit.parse() {
            Ok(limit @ 1..=100) => limit,
            _ => return Err(ApiError::BadRequest("limit is 1 to 100".into())),
        },
    };
    let cursor = query
        .cursor
        .map(|cursor| docs::parse_version(&cursor).map(|oid| oid.to_string()))
        .transpose()
        .map_err(|_| ApiError::BadRequest("that is not a cursor".into()))?;
    let mut page = docs.revisions(document_id(&id)?, cursor, limit).await?;
    // A domain admin sees who by address, as in the member list. Not through an
    // agent or app: addresses would go on to its model.
    if grant.role == Some(Role::Admin) && matches!(caller.via, Via::Web) {
        let authors: Vec<String> = page
            .items
            .iter()
            .map(|group| group.author.clone())
            .collect();
        let emails = state
            .system
            .call(move |conn| {
                authors
                    .iter()
                    .map(|author| users::email_of(conn, author))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await?;
        for (group, email) in page.items.iter_mut().zip(emails) {
            group.author_email = email;
        }
    }
    Ok(Json(page))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreBody {
    /// The version tag to bring back. A deleted document comes back as it
    /// was when deleted if this is left out.
    version: Option<String>,
    reason: Option<String>,
}

async fn restore(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    Body(body): Body<RestoreBody>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::RestoreContent).await?;
    let version = body
        .version
        .as_deref()
        .map(docs::parse_version)
        .transpose()?;
    let id = document_id(&id)?;
    let (restored, was_deleted) = docs
        .restore(actor(&caller), id, version, reason(body.reason.as_deref())?)
        .await?;
    let status = if was_deleted {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let mut response = (status, Json(&restored)).into_response();
    if let Ok(value) = HeaderValue::from_str(&format!("\"{}\"", restored.version)) {
        response.headers_mut().insert(header::ETAG, value);
    }
    if was_deleted
        && let Ok(value) = HeaderValue::from_str(&format!(
            "/api/v1/domains/{domain}/documents/{}",
            restored.id
        ))
    {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

async fn remove_permanently(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::PermanentRemove).await?;
    let removed = docs
        .remove_permanently(&state.system, caller.actor.clone(), document_id(&id)?)
        .await;
    // The ID is on the list in system.db even if the removal stopped part way,
    // so the copy on the backup share is brought up to date either way. A
    // failure there is shown in the backup status; it is not the caller's.
    let _ = crate::backup::refresh_removal_list(&state).await;
    removed?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageQuery {
    cursor: Option<String>,
    limit: Option<String>,
}

fn cursor_number(cursor: Option<String>) -> Result<Option<i64>, ApiError> {
    cursor
        .map(|cursor| {
            cursor
                .parse()
                .map_err(|_| ApiError::BadRequest("that is not a cursor".into()))
        })
        .transpose()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdatesQuery {
    after: Option<String>,
    since: Option<String>,
    document: Option<String>,
    limit: Option<String>,
    /// `oldest` (the default) or `newest`.
    order: Option<String>,
}

#[derive(serde::Serialize)]
struct Updates {
    items: Vec<docs::UpdateEntry>,
    /// Pass as `after` to get what comes next. It is the latest change returned,
    /// or, when there are none, the one asked from (or the latest change).
    bookmark: i64,
    /// True when the page was full, so there may be more.
    more: bool,
}

/// What changed in the domain since a bookmark or a date, oldest first (F54),
/// or the latest changes, newest first (F100).
/// Deletions are included as events, with their titles, but the trash itself,
/// and anything permanently removed, stays out of a reader's reach.
async fn updates(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<UpdatesQuery>,
) -> Result<Json<Updates>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let after = cursor_number(query.after)?;
    let since = query.since.as_deref().map(index::clean_date).transpose()?;
    let newest = match query.order.as_deref() {
        None | Some("oldest") => false,
        Some("newest") => true,
        Some(_) => return Err(ApiError::BadRequest("order is `oldest` or `newest`".into())),
    };
    if !newest && after.is_none() && since.is_none() {
        return Err(ApiError::BadRequest(
            "give `after` (a bookmark from an earlier answer) or `since` (a day or UTC time)"
                .into(),
        ));
    }
    let limit = query.limit.as_deref().map_or(Ok(100), page_size)?;
    let document = query.document.as_deref().map(document_id).transpose()?;
    let items = docs
        .updates(docs::UpdateFilter {
            after,
            since,
            document,
            limit,
            newest,
        })
        .await?;
    let latest = if newest { items.first() } else { items.last() };
    let bookmark = match latest {
        Some(last) => last.seq,
        None => match after {
            Some(after) => after,
            None => docs.latest_change().await?,
        },
    };
    let more = items.len() == limit;
    Ok(Json(Updates {
        items,
        bookmark,
        more,
    }))
}

async fn trash(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<PageQuery>,
) -> Result<Json<Page<TrashEntry>>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let limit = query.limit.as_deref().map_or(Ok(50), page_size)?;
    let items = docs.trash(cursor_number(query.cursor)?, limit).await?;
    let next = (items.len() == limit)
        .then(|| items.last().map(|last| last.seq.to_string()))
        .flatten();
    Ok(Json(Page { items, next }))
}

/// How many documents are in the trash. It reads only the change log, never
/// the repository, and does not wait for the write lock.
async fn trash_count(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    Ok(Json(
        serde_json::json!({ "count": docs.trash_count().await? }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangesQuery {
    /// Inclusive: a day, or a UTC time.
    after: Option<String>,
    /// Exclusive.
    before: Option<String>,
    /// An actor, such as `user:<sub>` or `agent:<name>`.
    author: Option<String>,
    cursor: Option<String>,
    limit: Option<String>,
}

async fn changes(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<ChangesQuery>,
) -> Result<Json<Page<ChangeEntry>>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ViewDomainAudit).await?;
    let limit = query.limit.as_deref().map_or(Ok(50), page_size)?;
    let author = query
        .author
        .as_deref()
        .map(|author| index::clean_filter("author", author))
        .transpose()?;
    // A person may appear under more than one name.
    let authors = match author {
        None => Vec::new(),
        Some(author) => match author.strip_prefix("user:").map(str::to_string) {
            None => vec![author],
            Some(user) => {
                state
                    .system
                    .call(move |conn| crate::users::actors(conn, &user))
                    .await?
            }
        },
    };
    let filter = ChangeFilter {
        after: query.after.as_deref().map(index::clean_date).transpose()?,
        before: query.before.as_deref().map(index::clean_date).transpose()?,
        authors,
        cursor: cursor_number(query.cursor)?,
        limit,
    };
    let items = docs.changes(filter).await?;
    let next = (items.len() == limit)
        .then(|| items.last().map(|last| last.seq.to_string()))
        .flatten();
    Ok(Json(Page { items, next }))
}
