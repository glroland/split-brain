//! The document routes, under `/api/v1/domains/{d}`.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    auth::{Caller, Via},
    docs::{self, Actor, NewDocument, Replace, Saved},
    document,
    error::ApiError,
    index::{self, Summary},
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
            "/api/v1/domains/{d}/files",
            post(upload_file).layer(DefaultBodyLimit::max(UPLOAD_LIMIT)),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}/content",
            get(get_content)
                .put(replace_content)
                .layer(DefaultBodyLimit::max(UPLOAD_LIMIT)),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}/move",
            post(move_document),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}/sections/{*section}",
            get(get_section).put(replace_section),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}/tags",
            patch(change_tags),
        )
        .route(
            "/api/v1/domains/{d}/documents/{id}/backlinks",
            get(backlinks),
        )
        .route("/api/v1/domains/{d}/search", get(search))
        .route("/api/v1/domains/{d}/tags", get(list_tags))
        .route(
            "/api/v1/domains/{d}/folders",
            get(browse).post(create_folder).delete(delete_folder),
        )
}

/// A little over the largest file, so the check that names the limit is the
/// one that answers.
const UPLOAD_LIMIT: usize = document::MAX_FILE + 1024 * 1024;

/// The version tag the caller read, from `If-Match`.
fn version_from(headers: &HeaderMap) -> Result<git2::Oid, ApiError> {
    let value = headers
        .get(header::IF_MATCH)
        .ok_or(ApiError::PreconditionRequired)?
        .to_str()
        .map_err(|_| ApiError::BadRequest("that is not a version tag".into()))?;
    docs::parse_version(value)
}

pub(crate) fn actor(caller: &Caller) -> Actor {
    Actor {
        id: caller.actor.clone(),
        via: match &caller.via {
            Via::App(name) => Some(format!("agent:{name}")),
            _ => None,
        },
    }
}

pub(crate) fn document_id(id: &str) -> Result<String, ApiError> {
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
pub(crate) async fn open(
    state: &Shared,
    caller: &Caller,
    domain: &str,
    action: Action,
) -> Result<(Domain, docs::Docs), ApiError> {
    let (domain, grant) = state.access(caller, domain).await?;
    require(grant, action)?;
    let changes_content = matches!(
        action,
        Action::WriteContent | Action::RestoreContent | Action::PermanentRemove
    );
    if changes_content && domain.archived {
        return Err(ApiError::Conflict("the domain is archived".into()));
    }
    let docs = state.domain_docs(&domain.id)?;
    Ok((domain, docs))
}

pub(crate) fn reason(reason: Option<&str>) -> Result<Option<String>, ApiError> {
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
        content: None,
        reason: reason(body.reason.as_deref())?,
    };
    created(&domain, docs.create(actor(&caller), new).await?)
}

fn created(domain: &str, saved: Saved) -> Result<Response, ApiError> {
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

#[derive(Deserialize)]
struct UploadQuery {
    path: String,
    title: Option<String>,
    /// Comma separated.
    tags: Option<String>,
    reason: Option<String>,
}

/// A new document from a file's bytes, of any type but markdown.
async fn upload_file(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<UploadQuery>,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    document::check_path(&query.path)?;
    if document::kind_of(&query.path) == "markdown" {
        return Err(ApiError::BadRequest(
            "markdown is created as text, with a body".into(),
        ));
    }
    let name = query.path.rsplit('/').next().unwrap_or_default();
    let title = query
        .title
        .as_deref()
        .unwrap_or_else(|| name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    let tags: Vec<String> = query
        .tags
        .iter()
        .flat_map(|tags| tags.split(','))
        .filter(|tag| !tag.trim().is_empty())
        .map(str::to_string)
        .collect();
    let new = NewDocument {
        title: document::clean_title(if title.is_empty() { name } else { title })?,
        path: query.path,
        body: String::new(),
        tags: document::clean_tags(&tags)?,
        status: None,
        source: None,
        fields: Default::default(),
        content: Some(bytes.to_vec()),
        reason: reason(query.reason.as_deref())?,
    };
    created(&domain, docs.create(actor(&caller), new).await?)
}

#[derive(Deserialize)]
struct ContentQuery {
    /// Ask for a download rather than showing the file.
    download: Option<bool>,
}

#[derive(Deserialize)]
struct ContentSave {
    reason: Option<String>,
}

/// The stored bytes. A browser is told not to guess the type or run
/// anything in the file, which matters for an SVG image.
async fn get_content(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    Params(query): Params<ContentQuery>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let found = docs.content(document_id(&id)?).await?;
    let version = found.version.to_string();
    let mut response = found.bytes.into_response();
    let headers = response.headers_mut();
    let set = |headers: &mut HeaderMap, name: header::HeaderName, value: String| {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    };
    let text = document::is_text_media(&found.media_type);
    // HTML is stored and shown as text, never as a page, whatever it holds.
    let sent = if found.media_type == "text/html" {
        "text/plain"
    } else {
        found.media_type.as_str()
    };
    set(
        headers,
        header::CONTENT_TYPE,
        if text {
            format!("{sent}; charset=utf-8")
        } else {
            found.media_type.clone()
        },
    );
    set(headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff".into());
    set(
        headers,
        header::CONTENT_SECURITY_POLICY,
        "sandbox; default-src 'none'; style-src 'unsafe-inline'".into(),
    );
    set(headers, header::ETAG, format!("\"{version}\""));
    let shown =
        found.media_type.starts_with("image/") || found.media_type == "application/pdf" || text;
    if query.download == Some(true) || !shown {
        set(headers, header::CONTENT_DISPOSITION, "attachment".into());
    }
    Ok(response)
}

/// Replaces the bytes of a document that is not markdown.
async fn replace_content(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    headers: HeaderMap,
    Params(query): Params<ContentSave>,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let id = document_id(&id)?;
    let tag = version_from(&headers)?;
    let saved = docs
        .replace_content(
            actor(&caller),
            id,
            tag,
            bytes.to_vec(),
            reason(query.reason.as_deref())?,
        )
        .await?;
    let version = saved.document.version.clone();
    Ok(tagged(StatusCode::OK, &version, saved))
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
        section: None,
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
    let moved = docs
        .move_to(
            actor(&caller),
            id,
            tag,
            body.path,
            reason(body.reason.as_deref())?,
        )
        .await?;
    let version = moved.document.version.clone();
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderBody {
    path: String,
}

async fn create_folder(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Body(body): Body<FolderBody>,
) -> Result<StatusCode, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    document::check_path(&format!("{}/x.md", body.path))?;
    docs.create_folder(actor(&caller), body.path).await?;
    Ok(StatusCode::CREATED)
}

async fn delete_folder(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<BrowseQuery>,
) -> Result<StatusCode, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let path = query.path.unwrap_or_default();
    document::check_path(&format!("{path}/x.md"))?;
    docs.delete_folder(actor(&caller), path).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- sections -----

async fn get_section(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id, section)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let section = docs.section(document_id(&id)?, section).await?;
    let version = section.version.clone();
    Ok(tagged(StatusCode::OK, &version, section))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionBody {
    /// The new text of the section, heading line included. Empty removes it.
    content: String,
    reason: Option<String>,
}

async fn replace_section(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id, section)): Path<(String, String, String)>,
    headers: HeaderMap,
    Body(body): Body<SectionBody>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let id = document_id(&id)?;
    let tag = version_from(&headers)?;
    let edit = Replace {
        section: Some((section, body.content)),
        reason: reason(body.reason.as_deref())?,
        ..Replace::default()
    };
    let saved = docs.replace(actor(&caller), id, tag, edit).await?;
    let version = saved.document.version.clone();
    Ok(tagged(StatusCode::OK, &version, saved))
}

// ----- tags, search and links -----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagChange {
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
    reason: Option<String>,
}

async fn change_tags(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
    Body(body): Body<TagChange>,
) -> Result<Response, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::WriteContent).await?;
    let changed = docs
        .change_tags(
            actor(&caller),
            document_id(&id)?,
            document::clean_tags(&body.add)?,
            document::clean_tags(&body.remove)?,
            reason(body.reason.as_deref())?,
        )
        .await?;
    let version = changed.version.clone();
    Ok(tagged(StatusCode::OK, &version, changed))
}

/// Search and tag lists leave out an archived domain.
async fn open_searchable(
    state: &Shared,
    caller: &Caller,
    domain: &str,
) -> Result<docs::Docs, ApiError> {
    let (domain, docs) = open(state, caller, domain, Action::ReadContent).await?;
    if domain.archived {
        return Err(ApiError::Conflict(
            "an archived domain is left out of search".into(),
        ));
    }
    Ok(docs)
}

/// Query parameters, where `tag` may repeat.
fn pairs(raw: Option<String>) -> Result<Vec<(String, String)>, ApiError> {
    serde_urlencoded::from_str(&raw.unwrap_or_default())
        .map_err(|err| ApiError::BadRequest(err.to_string()))
}

#[derive(Serialize)]
pub(crate) struct Page<T> {
    pub items: Vec<T>,
    /// Pass as `cursor` to continue; absent on the last page.
    pub next: Option<String>,
}

pub(crate) fn page_size(value: &str) -> Result<usize, ApiError> {
    match value.parse() {
        Ok(limit @ 1..=200) => Ok(limit),
        _ => Err(ApiError::BadRequest("limit is 1 to 200".into())),
    }
}

async fn search(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Page<index::Hit>>, ApiError> {
    let docs = open_searchable(&state, &caller, &domain).await?;
    let mut query = index::SearchQuery {
        limit: 50,
        ..index::SearchQuery::default()
    };
    let mut tags = Vec::new();
    for (name, value) in pairs(raw)? {
        match name.as_str() {
            "q" if value.len() <= 500
                && !value.chars().any(|c| c.is_control() && !c.is_whitespace()) =>
            {
                query.q = Some(value)
            }
            "q" => {
                return Err(ApiError::BadRequest(
                    "q is at most 500 characters, with no control characters".into(),
                ));
            }
            "tag" => tags.push(value),
            "match" => match value.as_str() {
                "any" => query.any_tag = true,
                "all" => query.any_tag = false,
                _ => return Err(ApiError::BadRequest("match is any or all".into())),
            },
            "type" => query.kind = Some(index::clean_filter("type", &value)?),
            "status" => query.status = Some(document::clean_status(&value)?),
            "exclude_status" => query.exclude_status = Some(document::clean_status(&value)?),
            "updated_after" => query.updated_after = Some(index::clean_date(&value)?),
            "updated_before" => query.updated_before = Some(index::clean_date(&value)?),
            "limit" => query.limit = page_size(&value)?,
            "cursor" => {
                query.offset = value
                    .parse()
                    .map_err(|_| ApiError::BadRequest("that is not a cursor".into()))?
            }
            other => {
                return Err(ApiError::BadRequest(format!(
                    "{other:?} is not a search filter"
                )));
            }
        }
    }
    query.tags = document::clean_tags(&tags)?;
    let (limit, offset) = (query.limit, query.offset);
    let items = docs.search(query).await?;
    let next = (items.len() == limit).then(|| (offset + limit).to_string());
    Ok(Json(Page { items, next }))
}

#[derive(Deserialize)]
struct TagQuery {
    prefix: Option<String>,
    cursor: Option<String>,
    limit: Option<usize>,
}

async fn list_tags(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Params(query): Params<TagQuery>,
) -> Result<Json<Page<index::TagCount>>, ApiError> {
    let docs = open_searchable(&state, &caller, &domain).await?;
    let limit = match query.limit {
        None => 100,
        Some(limit @ 1..=200) => limit,
        Some(_) => return Err(ApiError::BadRequest("limit is 1 to 200".into())),
    };
    let prefix = match query.prefix.as_deref() {
        None | Some("") => String::new(),
        // A prefix is the start of a tag, so it is written the way tags are.
        Some(prefix) => document::normalise_tag(prefix)?,
    };
    let items = docs
        .tag_counts(prefix, query.cursor.unwrap_or_default(), limit)
        .await?;
    let next = (items.len() == limit)
        .then(|| items.last().map(|last| last.tag.clone()))
        .flatten();
    Ok(Json(Page { items, next }))
}

async fn backlinks(
    State(state): State<Shared>,
    caller: Caller,
    Path((domain, id)): Path<(String, String)>,
) -> Result<Json<Vec<Summary>>, ApiError> {
    let (_, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    Ok(Json(docs.backlinks(document_id(&id)?).await?))
}
