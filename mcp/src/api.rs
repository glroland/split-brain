//! The only way this server reaches the REST API.
//!
//! Every call names a [`Route`], and the routes below are the whole list. There
//! is no route here for members, audit, backups, agents, domains, the trash,
//! restoring, permanent removal or the change list, so no tool can reach them
//! however it is written. The API enforces the caller's role as well.

use std::{path::Path, time::Duration};

use reqwest::{Method, Url};
use serde_json::Value;
use uuid::Uuid;

/// What went wrong with a call.
#[derive(Debug)]
pub enum Fail {
    /// The caller's arguments are wrong; nothing was sent.
    Input(String),
    /// The API answered with an error.
    Api(Failure),
    /// The API could not be reached or sent something unreadable.
    Unreachable,
}

#[derive(Debug)]
pub struct Failure {
    pub status: u16,
    pub detail: Option<String>,
    /// The whole problem document, which carries the versions of an edit
    /// conflict and what a secret warning found.
    pub body: Value,
}

impl Failure {
    /// The problem's title, such as `Edit Conflict` or `Secret Warning`.
    pub fn title(&self) -> &str {
        self.body.get("title").and_then(Value::as_str).unwrap_or("")
    }
}

/// A call the server may make. `domain` and `id` must be UUIDs.
#[derive(Clone, Copy, Debug)]
pub enum Route<'a> {
    Me,
    Browse {
        domain: &'a str,
    },
    ListDocuments {
        domain: &'a str,
    },
    CreateDocument {
        domain: &'a str,
    },
    GetDocument {
        domain: &'a str,
        id: &'a str,
    },
    /// The sections of a markdown document.
    Outline {
        domain: &'a str,
        id: &'a str,
    },
    /// The stored bytes of a document that is not text.
    GetContent {
        domain: &'a str,
        id: &'a str,
    },
    ReplaceContent {
        domain: &'a str,
        id: &'a str,
    },
    UploadFile {
        domain: &'a str,
    },
    ReplaceDocument {
        domain: &'a str,
        id: &'a str,
    },
    /// Moves a document to the trash, where a person can restore it.
    TrashDocument {
        domain: &'a str,
        id: &'a str,
    },
    MoveDocument {
        domain: &'a str,
        id: &'a str,
    },
    GetSection {
        domain: &'a str,
        id: &'a str,
        section: &'a str,
    },
    ReplaceSection {
        domain: &'a str,
        id: &'a str,
        section: &'a str,
    },
    ChangeTags {
        domain: &'a str,
        id: &'a str,
    },
    Backlinks {
        domain: &'a str,
        id: &'a str,
    },
    Revisions {
        domain: &'a str,
        id: &'a str,
    },
    /// What changed, oldest first, from a bookmark or a date.
    Updates {
        domain: &'a str,
    },
    Search {
        domain: &'a str,
    },
    Tags {
        domain: &'a str,
    },
    CreateForum {
        domain: &'a str,
    },
    /// A forum's messages. A deleted one is only `<deleted>`: this server
    /// never asks to see more.
    ListMessages {
        domain: &'a str,
        id: &'a str,
    },
    PostMessage {
        domain: &'a str,
        id: &'a str,
    },
    DeleteMessage {
        domain: &'a str,
        id: &'a str,
        message: &'a str,
    },
}

impl Route<'_> {
    pub fn method(&self) -> Method {
        match self {
            Self::CreateDocument { .. }
            | Self::MoveDocument { .. }
            | Self::UploadFile { .. }
            | Self::CreateForum { .. }
            | Self::PostMessage { .. } => Method::POST,
            Self::ReplaceDocument { .. }
            | Self::ReplaceSection { .. }
            | Self::ReplaceContent { .. } => Method::PUT,
            Self::TrashDocument { .. } | Self::DeleteMessage { .. } => Method::DELETE,
            Self::ChangeTags { .. } => Method::PATCH,
            Self::Me
            | Self::Browse { .. }
            | Self::ListDocuments { .. }
            | Self::GetDocument { .. }
            | Self::Outline { .. }
            | Self::GetContent { .. }
            | Self::Updates { .. }
            | Self::GetSection { .. }
            | Self::Backlinks { .. }
            | Self::Revisions { .. }
            | Self::Search { .. }
            | Self::Tags { .. }
            | Self::ListMessages { .. } => Method::GET,
        }
    }

    /// The route as the API documents it, for the test that pins the list.
    pub fn pattern(&self) -> &'static str {
        match self {
            Self::Me => "/me",
            Self::Browse { .. } => "/domains/{d}/folders",
            Self::ListDocuments { .. } | Self::CreateDocument { .. } => "/domains/{d}/documents",
            Self::GetDocument { .. }
            | Self::ReplaceDocument { .. }
            | Self::TrashDocument { .. } => "/domains/{d}/documents/{id}",
            Self::MoveDocument { .. } => "/domains/{d}/documents/{id}/move",
            Self::Outline { .. } => "/domains/{d}/documents/{id}/outline",
            Self::GetContent { .. } | Self::ReplaceContent { .. } => {
                "/domains/{d}/documents/{id}/content"
            }
            Self::UploadFile { .. } => "/domains/{d}/files",
            Self::GetSection { .. } | Self::ReplaceSection { .. } => {
                "/domains/{d}/documents/{id}/sections/{section}"
            }
            Self::ChangeTags { .. } => "/domains/{d}/documents/{id}/tags",
            Self::Backlinks { .. } => "/domains/{d}/documents/{id}/backlinks",
            Self::Revisions { .. } => "/domains/{d}/documents/{id}/revisions",
            Self::Updates { .. } => "/domains/{d}/updates",
            Self::Search { .. } => "/domains/{d}/search",
            Self::Tags { .. } => "/domains/{d}/tags",
            Self::CreateForum { .. } => "/domains/{d}/forums",
            Self::ListMessages { .. } | Self::PostMessage { .. } => {
                "/domains/{d}/documents/{id}/messages"
            }
            Self::DeleteMessage { .. } => "/domains/{d}/documents/{id}/messages/{message}",
        }
    }

    /// The path segments after `/api/v1`, checked so that no argument can
    /// change which route is called.
    fn segments(&self) -> Result<Vec<String>, Fail> {
        fn uuid(what: &str, value: &str) -> Result<String, Fail> {
            Uuid::parse_str(value)
                .map(|id| id.to_string())
                .map_err(|_| Fail::Input(format!("{what} {value:?} is not an ID")))
        }
        let (domain, id, section, tail): (&str, Option<&str>, Option<&str>, &[&str]) = match *self {
            Self::Me => return Ok(vec!["me".into()]),
            Self::DeleteMessage {
                domain,
                id,
                message,
            } => {
                return Ok(vec![
                    "domains".into(),
                    uuid("the domain", domain)?,
                    "documents".into(),
                    uuid("the forum", id)?,
                    "messages".into(),
                    uuid("the message", message)?,
                ]);
            }
            Self::CreateForum { domain } => (domain, None, None, &["forums"]),
            Self::ListMessages { domain, id } | Self::PostMessage { domain, id } => {
                (domain, Some(id), None, &["documents", "messages"])
            }
            Self::Browse { domain } => (domain, None, None, &["folders"]),
            Self::ListDocuments { domain } | Self::CreateDocument { domain } => {
                (domain, None, None, &["documents"])
            }
            Self::UploadFile { domain } => (domain, None, None, &["files"]),
            Self::Updates { domain } => (domain, None, None, &["updates"]),
            Self::Search { domain } => (domain, None, None, &["search"]),
            Self::Tags { domain } => (domain, None, None, &["tags"]),
            Self::GetDocument { domain, id }
            | Self::ReplaceDocument { domain, id }
            | Self::TrashDocument { domain, id } => (domain, Some(id), None, &["documents"]),
            Self::MoveDocument { domain, id } => (domain, Some(id), None, &["documents", "move"]),
            Self::Outline { domain, id } => (domain, Some(id), None, &["documents", "outline"]),
            Self::GetContent { domain, id } | Self::ReplaceContent { domain, id } => {
                (domain, Some(id), None, &["documents", "content"])
            }
            Self::ChangeTags { domain, id } => (domain, Some(id), None, &["documents", "tags"]),
            Self::Backlinks { domain, id } => (domain, Some(id), None, &["documents", "backlinks"]),
            Self::Revisions { domain, id } => (domain, Some(id), None, &["documents", "revisions"]),
            Self::GetSection {
                domain,
                id,
                section,
            }
            | Self::ReplaceSection {
                domain,
                id,
                section,
            } => (domain, Some(id), Some(section), &["documents", "sections"]),
        };
        let mut segments = vec!["domains".to_string(), uuid("the domain", domain)?];
        // The collection comes first, then the document's ID, then what follows it.
        segments.push(tail[0].into());
        if let Some(id) = id {
            segments.push(uuid("the document", id)?);
        }
        segments.extend(tail[1..].iter().map(|part| (*part).to_string()));
        if let Some(section) = section {
            let parts: Vec<&str> = section.split('/').collect();
            if parts
                .iter()
                .any(|part| part.is_empty() || *part == "." || *part == "..")
            {
                return Err(Fail::Input(
                    "a section is its headings joined by /, such as \"Plan/Steps\"".into(),
                ));
            }
            segments.extend(parts.into_iter().map(str::to_string));
        }
        Ok(segments)
    }
}

/// What goes with a route: query values, the version tag and a body.
#[derive(Default)]
pub struct Call {
    pub query: Vec<(&'static str, String)>,
    pub version: Option<String>,
    pub body: Option<Value>,
    /// A file's own bytes, sent as they are instead of JSON.
    pub raw: Option<Vec<u8>>,
    /// The caller has seen the warning that the text looks like a secret.
    pub confirm_secrets: bool,
}

/// A stored file, as the API sent it.
pub struct Download {
    pub bytes: Vec<u8>,
    pub media_type: String,
}

pub struct Api {
    http: reqwest::Client,
    base: Url,
}

impl Api {
    pub fn new(api_url: &str, ca_file: Option<&Path>) -> Result<Self, String> {
        let mut http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            // A redirect would carry the caller's token somewhere else.
            .redirect(reqwest::redirect::Policy::none());
        if let Some(file) = ca_file {
            let pem = std::fs::read(file).map_err(|err| format!("{}: {err}", file.display()))?;
            let certificate = reqwest::Certificate::from_pem(&pem)
                .map_err(|err| format!("{}: {err}", file.display()))?;
            http = http.tls_certs_merge([certificate]);
        }
        let base = Url::parse(&format!("{api_url}/api/v1"))
            .map_err(|err| format!("the API address {api_url:?}: {err}"))?;
        Ok(Self {
            http: http.build().map_err(|err| err.to_string())?,
            base,
        })
    }

    /// Calls the API with the caller's own token, which is used for this call
    /// and kept nowhere.
    pub async fn call(&self, route: Route<'_>, token: &str, call: Call) -> Result<Value, Fail> {
        let download = self.download(route, token, call).await?;
        Ok(if download.bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&download.bytes).unwrap_or(Value::Null)
        })
    }

    /// Like `call`, keeping the answer's bytes and media type, for a file.
    pub async fn download(
        &self,
        route: Route<'_>,
        token: &str,
        call: Call,
    ) -> Result<Download, Fail> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| Fail::Unreachable)?
            .extend(route.segments()?);
        if !call.query.is_empty() {
            url.query_pairs_mut().extend_pairs(call.query);
        }
        let mut request = self.http.request(route.method(), url).bearer_auth(token);
        if let Some(version) = call.version {
            request = request.header("If-Match", format!("\"{version}\""));
        }
        if call.confirm_secrets {
            request = request.header("X-Confirm-Secrets", "true");
        }
        if let Some(raw) = call.raw {
            request = request
                .header("Content-Type", "application/octet-stream")
                .body(raw);
        } else if let Some(body) = call.body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|err| {
            tracing::warn!("calling the API: {}", err.without_url());
            Fail::Unreachable
        })?;
        let status = response.status();
        let media_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.split(';').next().unwrap_or("").trim().to_string())
            .unwrap_or_default();
        let bytes = response
            .bytes()
            .await
            .map_err(|_| Fail::Unreachable)?
            .to_vec();
        if status.is_success() {
            return Ok(Download { bytes, media_type });
        }
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Err(Fail::Api(Failure {
            status: status.as_u16(),
            detail: body
                .get("detail")
                .and_then(Value::as_str)
                .map(str::to_string),
            body,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "019f3a7c-0000-7000-8000-000000000001";
    const I: &str = "019f3a7c-0000-7000-8000-000000000002";

    /// The complete list of what this server may ask the API. Changing it is
    /// a decision, so it is written out here.
    #[test]
    fn the_routes_are_exactly_these() {
        let routes = [
            Route::Me,
            Route::Browse { domain: D },
            Route::ListDocuments { domain: D },
            Route::CreateDocument { domain: D },
            Route::GetDocument { domain: D, id: I },
            Route::Outline { domain: D, id: I },
            Route::GetContent { domain: D, id: I },
            Route::ReplaceContent { domain: D, id: I },
            Route::UploadFile { domain: D },
            Route::ReplaceDocument { domain: D, id: I },
            Route::TrashDocument { domain: D, id: I },
            Route::MoveDocument { domain: D, id: I },
            Route::GetSection {
                domain: D,
                id: I,
                section: "A/B",
            },
            Route::ReplaceSection {
                domain: D,
                id: I,
                section: "A/B",
            },
            Route::ChangeTags { domain: D, id: I },
            Route::Backlinks { domain: D, id: I },
            Route::Revisions { domain: D, id: I },
            Route::Updates { domain: D },
            Route::Search { domain: D },
            Route::Tags { domain: D },
            Route::CreateForum { domain: D },
            Route::ListMessages { domain: D, id: I },
            Route::PostMessage { domain: D, id: I },
            Route::DeleteMessage {
                domain: D,
                id: I,
                message: "019f3a7c-0000-7000-8000-000000000003",
            },
        ];
        let listed: Vec<String> = routes
            .iter()
            .map(|route| format!("{} {}", route.method(), route.pattern()))
            .collect();
        assert_eq!(
            listed,
            [
                "GET /me",
                "GET /domains/{d}/folders",
                "GET /domains/{d}/documents",
                "POST /domains/{d}/documents",
                "GET /domains/{d}/documents/{id}",
                "GET /domains/{d}/documents/{id}/outline",
                "GET /domains/{d}/documents/{id}/content",
                "PUT /domains/{d}/documents/{id}/content",
                "POST /domains/{d}/files",
                "PUT /domains/{d}/documents/{id}",
                "DELETE /domains/{d}/documents/{id}",
                "POST /domains/{d}/documents/{id}/move",
                "GET /domains/{d}/documents/{id}/sections/{section}",
                "PUT /domains/{d}/documents/{id}/sections/{section}",
                "PATCH /domains/{d}/documents/{id}/tags",
                "GET /domains/{d}/documents/{id}/backlinks",
                "GET /domains/{d}/documents/{id}/revisions",
                "GET /domains/{d}/updates",
                "GET /domains/{d}/search",
                "GET /domains/{d}/tags",
                "POST /domains/{d}/forums",
                "GET /domains/{d}/documents/{id}/messages",
                "POST /domains/{d}/documents/{id}/messages",
                "DELETE /domains/{d}/documents/{id}/messages/{message}",
            ]
        );
        // And each one builds the path its pattern says.
        for route in routes {
            let path = format!("/{}", route.segments().unwrap().join("/"));
            let shaped = route
                .pattern()
                .replace("{d}", D)
                .replace("{id}", I)
                .replace("{message}", "019f3a7c-0000-7000-8000-000000000003")
                .replace("{section}", "A/B");
            assert_eq!(path, shaped);
        }
    }

    #[test]
    fn arguments_cannot_change_the_route() {
        let bad = Route::GetDocument {
            domain: D,
            id: "../../audit",
        };
        assert!(matches!(bad.segments(), Err(Fail::Input(_))));
        let bad = Route::GetDocument {
            domain: "x/../y",
            id: I,
        };
        assert!(matches!(bad.segments(), Err(Fail::Input(_))));
        for section in ["", "A//B", "../x", "A/./B", "/A"] {
            let bad = Route::GetSection {
                domain: D,
                id: I,
                section,
            };
            assert!(matches!(bad.segments(), Err(Fail::Input(_))), "{section:?}");
        }
        let good = Route::GetSection {
            domain: D,
            id: I,
            section: "Plan/Steps",
        };
        assert_eq!(
            good.segments().unwrap(),
            ["domains", D, "documents", I, "sections", "Plan", "Steps"]
        );
    }
}
