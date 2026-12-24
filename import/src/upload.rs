//! Creating the documents, through the REST API like any other client.

use std::{collections::BTreeSet, fs, time::Duration};

use reqwest::{RequestBuilder, StatusCode, Url};
use serde_json::{Value, json};

use crate::{
    names,
    stage::{PageRecord, Stage},
};

const REASON: &str = "OneNote import";

/// How to sign in to Split Brain.
pub enum Auth {
    /// A token as it is, such as the local `dev-agent-onenote`.
    Token(String),
    /// The agent's own client credentials.
    Client {
        token_url: String,
        client_id: String,
        secret: String,
    },
}

pub struct Api {
    http: reqwest::Client,
    base: String,
    auth: Auth,
    token: Option<String>,
}

impl Api {
    /// `url` is the API's address without `/api/v1`. Plain HTTP is only for
    /// this machine, and only when asked for by name.
    pub fn new(url: &str, ca: Option<&[u8]>, auth: Auth, insecure: bool) -> Result<Self, String> {
        let url = url.trim_end_matches('/');
        let parsed = Url::parse(url).map_err(|e| format!("{url}: {e}"))?;
        let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if parsed.scheme() != "https" && !(parsed.scheme() == "http" && insecure && local) {
            return Err(format!(
                "{url} must start with https:// (http:// only for this machine, with \
                 SPLIT_BRAIN_INSECURE_HTTP=true)"
            ));
        }
        let mut http = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            // A redirect would carry the token somewhere else.
            .redirect(reqwest::redirect::Policy::none());
        if let Some(pem) = ca {
            let certificate = reqwest::Certificate::from_pem(pem).map_err(|e| e.to_string())?;
            http = http.tls_certs_merge([certificate]);
        }
        Ok(Self {
            http: http.build().map_err(|e| e.to_string())?,
            base: format!("{url}/api/v1"),
            auth,
            token: None,
        })
    }

    async fn token(&mut self) -> Result<String, String> {
        if let Some(token) = &self.token {
            return Ok(token.clone());
        }
        let token = match &self.auth {
            Auth::Token(token) => token.clone(),
            Auth::Client {
                token_url,
                client_id,
                secret,
            } => {
                let form = [
                    ("grant_type", "client_credentials"),
                    ("client_id", client_id),
                    ("client_secret", secret),
                ];
                let answer: Value = self
                    .http
                    .post(token_url)
                    .form(&form)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|e| format!("Keycloak gave no token: {}", e.without_url()))?
                    .json()
                    .await
                    .map_err(|e| format!("Keycloak: {}", e.without_url()))?;
                answer
                    .get("access_token")
                    .and_then(Value::as_str)
                    .ok_or("Keycloak gave no token")?
                    .to_string()
            }
        };
        self.token = Some(token.clone());
        Ok(token)
    }

    /// Sends a request, once more with a new token if the first was refused.
    async fn send(
        &mut self,
        build: impl Fn(&reqwest::Client, &str) -> RequestBuilder,
    ) -> Result<(StatusCode, Value), String> {
        for again in [false, true] {
            let token = self.token().await?;
            let response = build(&self.http, &self.base)
                .bearer_auth(token)
                .send()
                .await
                .map_err(|e| format!("Split Brain could not be reached: {}", e.without_url()))?;
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED && !again {
                self.token = None;
                continue;
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(format!(
                    "Split Brain answered {status}: check that the agent is registered and has \
                     read/write on the domain"
                ));
            }
            let body = response.json().await.unwrap_or(Value::Null);
            return Ok((status, body));
        }
        unreachable!("the second try always returns")
    }

    /// The ID of a domain the agent belongs to, by name or ID.
    async fn domain(&mut self, wanted: &str) -> Result<String, String> {
        let (status, me) = self
            .send(|http, base| http.get(format!("{base}/me")))
            .await?;
        if !status.is_success() {
            return Err(format!("Split Brain answered {status}"));
        }
        me["domains"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| {
                d["id"].as_str() == Some(wanted)
                    || d["name"]
                        .as_str()
                        .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
            })
            .and_then(|d| d["id"].as_str().map(str::to_string))
            .ok_or_else(|| format!("the agent has no domain called {wanted:?}"))
    }
}

pub struct Options<'a> {
    pub domain: &'a str,
    /// The folder in the domain to import into.
    pub folder: &'a str,
    /// Staged paths to save although they look like they hold a secret.
    pub confirm: &'a BTreeSet<String>,
}

#[derive(Default, Debug)]
pub struct Uploaded {
    pub created: usize,
    pub already: usize,
    /// Left out because they look like they hold a password or key.
    pub secrets: Vec<String>,
    pub taken: Vec<String>,
    pub failed: Vec<String>,
}

fn body_of(record: &PageRecord, id: &str, path: &str, markdown: String) -> Value {
    let title: String = record
        .title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    let title = match title.trim() {
        "" => "Untitled",
        title => title,
    };
    let mut fields = json!({
        "onenote_id": id,
        "onenote_created": record.created,
        "onenote_modified": record.modified,
    });
    if let Some(parent) = &record.parent {
        fields["onenote_parent"] = json!(parent);
    }
    json!({
        "path": path,
        "title": title,
        "body": markdown,
        "status": "unreviewed",
        "source": "onenote",
        "fields": fields,
        "reason": REASON,
    })
}

enum What<'a> {
    File,
    Page(&'a str, &'a PageRecord),
}

pub async fn upload(
    stage: &mut Stage,
    api: &mut Api,
    options: &Options<'_>,
) -> Result<Uploaded, String> {
    let domain = api.domain(options.domain).await?;
    let folder = options.folder.trim_matches('/');
    let destination = format!("{}|{domain}|{folder}", api.base);
    let mut uploaded = stage
        .state
        .uploaded
        .get(&destination)
        .cloned()
        .unwrap_or_default();
    let pages = stage.state.pages.clone();
    let mut done = Uploaded::default();
    // Files first, so that a page never points at what is not there yet.
    let files = pages
        .values()
        .flat_map(|p| p.files.iter().map(|f| (f.as_str(), What::File)));
    let documents = pages
        .iter()
        .map(|(id, p)| (p.path.as_str(), What::Page(id, p)));
    for (staged, what) in files.chain(documents) {
        if uploaded.contains(staged) {
            done.already += 1;
            continue;
        }
        let bytes = match fs::read(stage.file(staged)) {
            Ok(bytes) => bytes,
            // Removed from the folder by the person, so not wanted.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{staged}: {e}")),
        };
        let path = names::join(folder, staged);
        let confirm = options.confirm.contains(staged);
        let body = match &what {
            What::File => None,
            What::Page(id, record) => match String::from_utf8(bytes.clone()) {
                Ok(markdown) => Some(body_of(record, id, &path, markdown)),
                Err(_) => {
                    done.failed.push(format!("{staged}: not UTF-8 text"));
                    continue;
                }
            },
        };
        let (status, answer) = api
            .send(|http, base| {
                let mut request = match &body {
                    Some(body) => http
                        .post(format!("{base}/domains/{domain}/documents"))
                        .json(body),
                    None => http
                        .post(format!("{base}/domains/{domain}/files"))
                        .query(&[("path", path.as_str()), ("reason", REASON)])
                        .body(bytes.clone()),
                };
                if confirm {
                    request = request.header("X-Confirm-Secrets", "true");
                }
                request
            })
            .await?;
        if status == StatusCode::CREATED {
            done.created += 1;
            uploaded.insert(staged.to_string());
            stage
                .state
                .uploaded
                .insert(destination.clone(), uploaded.clone());
            stage.save()?;
        } else if answer["title"] == "Secret Warning" {
            let lines: Vec<String> = answer["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| {
                    format!(
                        "{} at line {}",
                        f["kind"].as_str().unwrap_or("?"),
                        f["line"]
                    )
                })
                .collect();
            done.secrets.push(format!("{staged}: {}", lines.join(", ")));
        } else if status == StatusCode::CONFLICT {
            done.taken.push(format!(
                "{staged}: {}",
                answer["detail"].as_str().unwrap_or("the path is taken")
            ));
        } else {
            done.failed.push(format!(
                "{staged}: {status} {}",
                answer["detail"].as_str().unwrap_or("")
            ));
        }
    }
    Ok(done)
}
