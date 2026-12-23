//! Importing a web page as markdown, under `/api/v1/domains/{d}/import-url`.
//! The route only reads and converts: it saves nothing. The web app shows the
//! result for the person to edit, then saves it as an ordinary document.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::post,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::Caller,
    chat,
    document_routes::open,
    error::ApiError,
    import_url::{self, Fetcher},
    policy::Action,
    routes::{Body, Shared},
    store,
};

pub fn router() -> Router<Shared> {
    Router::new().route("/api/v1/domains/{d}/import-url", post(import))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    url: String,
}

#[derive(Serialize)]
struct Imported {
    title: String,
    markdown: String,
    /// The address the page was finally fetched from.
    source: String,
}

/// Fetches a public web page and has the chat's model keep its main content
/// as markdown. It belongs to the web app, like the chat, and needs the same
/// switches, because the page's text goes to the model: the server must have
/// one, and a domain admin must have turned the domain's AI on.
async fn import(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Body(body): Body<Request>,
) -> Result<Json<Imported>, ApiError> {
    if caller.client != state.verifier.config().web_client {
        return Err(ApiError::Forbidden);
    }
    let model: Arc<chat::Model> = state
        .chat
        .clone()
        .ok_or(ApiError::Unavailable("chat is not set up on this server"))?;
    let (domain, _) = open(&state, &caller, &domain, Action::WriteContent).await?;
    if domain.archived {
        return Err(ApiError::Conflict("an archived domain is read-only".into()));
    }
    let enabled = state
        .domain_db(&domain.id)?
        .call(|conn| store::chat_enabled(conn))
        .await?;
    if !enabled {
        return Err(ApiError::ChatDisabled);
    }
    if body.url.len() > 2_000 {
        return Err(ApiError::BadRequest("the address is too long".into()));
    }

    let page = Fetcher::new()
        .fetch(&body.url)
        .await
        .map_err(|why| ApiError::BadRequest(why.0))?;
    let (page_title, cleaned) = import_url::clean_html(&page.html, &page.url);
    if cleaned.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "the page has no text to import".into(),
        ));
    }
    let answer = model
        .ask(
            import_url::SYSTEM_PROMPT,
            &import_url::user_prompt(&page.url, page_title.as_deref(), &cleaned),
        )
        .await
        .map_err(ApiError::BadRequest)?;
    let markdown = import_url::unfence(&answer);
    let title = import_url::title_for(&markdown, page_title.as_deref(), &page.url);
    tracing::info!("page imported as markdown");
    Ok(Json(Imported {
        title,
        markdown,
        source: page.url.to_string(),
    }))
}
