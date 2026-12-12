//! The document routes, under `/api/v1/domains/{d}`.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{Caller, Via},
    docs::{self, Actor, DocumentView, NewDocument, Replace, Saved, Summary},
    document,
    error::ApiError,
    policy::Action,
    routes::{Body, Params, Shared, require},
    store::Domain,
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route(
            "/api/v1/domains/{d}/documents",
            get(list_documents).post(create_document),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}",
            get(get_document)
                .put(replace_document)
                .delete(delete_document),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}/move",
            post(move_document),
        )
        .route("/api/v1/domains/{d}/folders", get(browse))
}

/// The version tag the caller read, from `If-Match`.
fn version_from(headers: &HeaderMap) -> Result<git2::Oid, ApiError> {
    let value = headers
        .get(header::IF_MATCH)
        .ok_or(ApiError::PreconditionRequired)?
        .to_str()
        .map_err(|_| ApiError::BadRequest("that is not a version tag".into()))?;
    docs::parse_version(value)
}

fn actor(caller: &Caller) -> Actor {
    Actor {
        id: caller.actor.clone(),
        via: match &caller.via {
            Via::App(name) => Some(format!("agent:{name}")),
            _ => None,
        },
    }
}

fn document_id(id: &str) -> Result<String, ApiError> {
    Uuid::parse_str(id)
        .map(|id| id.to_string())
        .map_err(|_| ApiError::NotFound)
}

fn tagged(status: StatusCode, version: &str, body: impl Serialize) -> Response {
    let mut response = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(&format!("\"{version}\"")) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

/// Checks the caller may read or write in the domain, and gives its documents.
async fn open(
    state: &Shared,
    caller: &Caller,
    domain: &str,
    action: Action,
) -> Result<(Domain, docs::Docs), ApiError> {
    let (domain, grant) = state.access(caller, domain).await?;
    require(grant, action)?;
    if action == Action::WriteContent && domain.archived {
        return Err(ApiError::Conflict("the domain is archived".into()));
    }
    let docs = state.domain_docs(&domain.id)?;
    Ok((domain, docs))
}

fn reason(reason: Option<&str>) -> Result<Option<String>, ApiError> {
    reason.map(document::clean_reason).transpose()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewBody {
    path: String,
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    tags: Vec<String>,
    status: Option<String>,
    source: Option<String>,
    fields: Option<serde_json::Map<String, serde_json::Value>>,
    reason: Option<String>,
}

async fn create_document(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Body(body): Body<NewBody>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    document::check_path(&body.path)?;
    let new = NewDocument {
        path: body.path,
        title: document::clean_title(&body.title)?,
        body: body.body,
        tags: document::clean_tags(&body.tags)?,
        status: body
            .status
            .as_deref()
            .map(document::clean_status)
            .transpose()?,
        source: body
            .source
            .as_deref()
            .map(document::clean_source)
            .transpose()?,
        fields: body
            .fields
            .as_ref()
            .map(document::clean_fields)
            .transpose()?
            .unwrap_or_default(),
        reason: reason(body.reason.as_deref())?,
    };
    let saved = docs.create(actor(&caller), new).await?;
    let version = saved.document.version.clone();
    let mut response = tagged(StatusCode::CREATED, &version, &saved);
    if let Ok(value) = HeaderValue::from_str(&format!(
        "/api/v1/domains/{domain}/documents/{}",
        saved.document.id
    )) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

async fn get_document(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let document = docs.get(document_id(&id)?).await?;
    let version = document.version.clone();
    Ok(tagged(StatusCode::OK, &version, document))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplaceBody {
    title: Option<String>,
    body: Option<String>,
    tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "docs::double_option")]
    status: Option<Option<String>>,
    #[serde(default, deserialize_with = "docs::double_option")]
    source: Option<Option<String>>,
    fields: Option<serde_json::Map<String, serde_json::Value>>,
    reason: Option<String>,
}

async fn replace_document(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    headers: HeaderMap,
    Body(body): Body<ReplaceBody>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let id = document_id(&id)?;
    let tag = version_from(&headers)?;
    let edit = Replace {
        title: body
            .title
            .as_deref()
            .map(document::clean_title)
            .transpose()?,
        body: body.body,
        tags: body.tags.as_deref().map(document::clean_tags).transpose()?,
        status: body
            .status
            .map(|status| status.as_deref().map(document::clean_status).transpose())
            .transpose()?,
        source: body
            .source
            .map(|source| source.as_deref().map(document::clean_source).transpose())
            .transpose()?,
        fields: body
            .fields
            .as_ref()
            .map(document::clean_fields)
            .transpose()?,
        reason: reason(body.reason.as_deref())?,
    };
    let saved: Saved = docs.replace(actor(&caller), id, tag, edit).await?;
    let version = saved.document.version.clone();
    Ok(tagged(StatusCode::OK, &version, saved))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReasonBody {
    reason: Option<String>,
}

async fn delete_document(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    headers: HeaderMap,
    Params(query): Params<ReasonBody>,
) -> Result<StatusCode, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let id = document_id(&id)?;
    let tag = version_from(&headers)?;
    docs.delete(actor(&caller), id, tag, reason(query.reason.as_deref())?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveBody {
    path: String,
    reason: Option<String>,
}

async fn move_document(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    headers: HeaderMap,
    Body(body): Body<MoveBody>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let id = document_id(&id)?;
    let tag = version_from(&headers)?;
    document::check_path(&body.path)?;
    let moved: DocumentView = docs
        .move_to(
            actor(&caller),
            id,
            tag,
            body.path,
            reason(body.reason.as_deref())?,
        )
        .await?;
    let version = moved.version.clone();
    Ok(tagged(StatusCode::OK, &version, moved))
}

#[derive(Deserialize)]
struct ListQuery {
    prefix: Option<String>,
    after: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct SummaryPage {
    items: Vec<Summary>,
    /// Pass as `after` to continue; absent on the last page.
    next: Option<String>,
}

async fn list_documents(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<ListQuery>,
) -> Result<Json<SummaryPage>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let limit = match query.limit {
        None => 100,
        Some(limit @ 1..=500) => limit,
        Some(_) => return Err(ApiError::BadRequest("limit is 1 to 500".into())),
    };
    let items = docs
        .list(query.prefix.unwrap_or_default(), query.after, limit)
        .await?;
    let next = (items.len() == limit)
        .then(|| items.last().map(|last| last.path.clone()))
        .flatten();
    Ok(Json(SummaryPage { items, next }))
}

#[derive(Deserialize)]
struct BrowseQuery {
    path: Option<String>,
}

async fn browse(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<BrowseQuery>,
) -> Result<Json<docs::Folder>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let path = query.path.unwrap_or_default();
    let path = path.trim_matches('/').to_string();
    if !path.is_empty() {
        // The same rules as for a document's own folders.
        document::check_path(&format!("{path}/x.md"))?;
    }
    Ok(Json(docs.folder(path).await?))
}
