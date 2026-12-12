//! Lets the web app, on its own host name, call the API from the browser.
//!
//! Only origins named in `SPLIT_BRAIN_ALLOWED_ORIGINS` are answered. Calls
//! carry a bearer token and never cookies, so credentials are not allowed
//! and a page cannot use a person's session by being open in their browser.

use axum::{
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::Response,
};

use crate::routes::Shared;

const METHODS: &str = "GET, POST, PUT, PATCH, DELETE";
const HEADERS: &str = "authorization, content-type, if-match, x-confirm-secrets";
const EXPOSED: &str = "etag";
/// How long a browser may remember an answer to a preflight, in seconds.
const MAX_AGE: &str = "600";

pub async fn layer(State(state): State<Shared>, request: Request, next: Next) -> Response {
    if state.allowed_origins.is_empty() {
        return next.run(request).await;
    }
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .filter(|origin| {
            origin
                .to_str()
                .is_ok_and(|text| state.allowed_origins.iter().any(|ok| ok == text))
        })
        .cloned();
    let preflight = request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);

    let mut response = match (&origin, preflight) {
        // A preflight carries no token, so it is answered here, before sign-in.
        (Some(_), true) => {
            let mut answer = Response::new(axum::body::Body::empty());
            *answer.status_mut() = StatusCode::NO_CONTENT;
            let headers = answer.headers_mut();
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static(METHODS),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static(HEADERS),
            );
            headers.insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static(MAX_AGE),
            );
            answer
        }
        _ => next.run(request).await,
    };
    let headers = response.headers_mut();
    headers.append(header::VARY, HeaderValue::from_static("origin"));
    if let Some(origin) = origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(EXPOSED),
        );
    }
    response
}
