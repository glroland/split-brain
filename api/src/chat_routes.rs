//! The chat routes, under `/api/v1/domains/{d}/chat`.

use std::{convert::Infallible, sync::Arc};

use axum::{
    Json, Router,
    body::{Body as HttpBody, Bytes},
    extract::{Path, State},
    http::{StatusCode, header},
    response::Response,
    routing::get,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::Caller,
    chat::{self, Context, Event, Turn},
    document_routes::{document_id, open},
    error::ApiError,
    policy::Action,
    routes::{Body, Shared},
    store,
};

pub fn router() -> Router<Shared> {
    Router::new().route(
        "/api/v1/domains/{d}/chat",
        get(status).put(set_enabled).post(ask),
    )
}

#[derive(Serialize)]
struct Status {
    /// Whether the server has a model to talk to.
    available: bool,
    /// Whether a domain admin has turned chat on for this domain.
    enabled: bool,
}

async fn status(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
) -> Result<Json<Status>, ApiError> {
    let (domain, _) = open(&state, &caller, &domain, Action::ReadContent).await?;
    let enabled = state
        .domain_db(&domain.id)?
        .call(|conn| store::chat_enabled(conn))
        .await?;
    Ok(Json(Status {
        available: state.chat.is_some(),
        enabled,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enable {
    enabled: bool,
}

/// A domain admin allows or stops the chat's model reading the domain's
/// documents. Recorded in the domain's audit log, without any content.
async fn set_enabled(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Body(body): Body<Enable>,
) -> Result<Json<Status>, ApiError> {
    let (domain, _) = open(&state, &caller, &domain, Action::ConfigureDomain).await?;
    let actor = caller.actor.clone();
    let (enabled, id) = (body.enabled, domain.id.clone());
    state
        .domain_db(&domain.id)?
        .call(move |conn| {
            let tx = conn.transaction()?;
            if store::chat_enabled(&tx)? != enabled {
                store::set_chat_enabled(&tx, enabled)?;
                let event = if enabled {
                    "chat.enabled"
                } else {
                    "chat.disabled"
                };
                store::audit(&tx, &actor, event, &id, "")?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(Status {
        available: state.chat.is_some(),
        enabled,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    message: String,
    #[serde(default)]
    history: Vec<Turn>,
    /// The document open in the window, which the model is shown.
    document: Option<String>,
}

/// One question, answered as a stream of events (`application/x-ndjson`).
/// Problems found before the model is asked are ordinary errors; anything
/// after that is an `error` event in the stream.
async fn ask(
    State(state): State<Shared>,
    caller: Caller,
    Path(domain): Path<String>,
    Body(body): Body<Ask>,
) -> Result<Response, ApiError> {
    // The chat belongs to the web app: an agent or app has its own tools.
    if caller.client != state.verifier.config().web_client {
        return Err(ApiError::Forbidden);
    }
    let model: Arc<chat::Model> = state
        .chat
        .clone()
        .ok_or(ApiError::Unavailable("chat is not set up on this server"))?;
    let (domain, docs) = open(&state, &caller, &domain, Action::ReadContent).await?;
    if domain.archived {
        return Err(ApiError::Conflict(
            "an archived domain is left out of search and chat".into(),
        ));
    }
    let enabled = state
        .domain_db(&domain.id)?
        .call(|conn| store::chat_enabled(conn))
        .await?;
    if !enabled {
        return Err(ApiError::ChatDisabled);
    }
    chat::check_input(&body.message, &body.history)?;
    let open_document = match body.document.as_deref().map(document_id) {
        Some(Ok(id)) => docs.get(id).await.ok(),
        _ => None,
    };
    let context = Context {
        domain: domain.name,
        open: open_document,
    };

    let (events, receiver) = tokio::sync::mpsc::channel::<Event>(16);
    tokio::spawn(async move {
        chat::run(&model, &docs, context, body.history, body.message, events).await;
    });
    let stream = futures_util::stream::unfold(receiver, |mut receiver| async move {
        let event = receiver.recv().await?;
        let mut line = serde_json::to_vec(&event).ok()?;
        line.push(b'\n');
        Some((Ok::<_, Infallible>(Bytes::from(line)), receiver))
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .header(header::CACHE_CONTROL, "no-store")
        // A proxy such as nginx would otherwise hold the answer back until it ends.
        .header("x-accel-buffering", "no")
        // Tells a proxy in front not to hold the events back.
        .header("X-Accel-Buffering", "no")
        .body(HttpBody::from_stream(stream))
        .map_err(|_| ApiError::Internal)
}
