//! Reading from Microsoft Graph, at a pace Microsoft allows. Nothing here
//! writes: every call is a GET.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{StatusCode, Url};

pub const GRAPH: &str = "https://graph.microsoft.com/v1.0/";

/// Gives an access token, by asking the person for one.
pub type Ask = Box<dyn FnMut() -> Result<String, String> + Send>;

#[derive(Debug)]
pub enum Fail {
    /// The run cannot go on.
    Stop(String),
    /// This one thing could not be read.
    Skip(String),
}

pub struct Graph {
    http: reqwest::Client,
    base: Url,
    ask: Ask,
    token: Option<String>,
    /// When each request of the last hour was sent, in seconds since 1970.
    /// The caller keeps it between runs.
    pub sent: Vec<u64>,
    /// A little under Microsoft's 120 a minute and 400 an hour.
    pub per_minute: usize,
    pub per_hour: usize,
    /// The first wait after being told to slow down.
    pub backoff: Duration,
}

pub struct Answer {
    pub bytes: Vec<u8>,
    pub media_type: String,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Graph {
    pub fn new(base: &str, ask: Ask) -> Result<Self, String> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?,
            base: Url::parse(base).map_err(|e| e.to_string())?,
            ask,
            token: None,
            sent: Vec::new(),
            per_minute: 110,
            per_hour: 380,
            backoff: Duration::from_secs(60),
        })
    }

    /// Whether an address is Microsoft's, so the token may go to it.
    pub fn owns(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|url| url.origin() == self.base.origin())
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn pace(&mut self) {
        loop {
            let time = now();
            self.sent.retain(|&at| at + 3600 > time);
            let recent: Vec<u64> = self
                .sent
                .iter()
                .copied()
                .filter(|&at| at + 60 > time)
                .collect();
            let wait = if self.sent.len() >= self.per_hour {
                self.sent[self.sent.len() - self.per_hour] + 3600 - time
            } else if recent.len() >= self.per_minute {
                recent[recent.len() - self.per_minute] + 60 - time
            } else {
                self.sent.push(time);
                return;
            };
            eprintln!("Waiting {wait} seconds to stay within Microsoft's limits.");
            tokio::time::sleep(Duration::from_secs(wait.max(1))).await;
        }
    }

    pub async fn get(&mut self, url: &str) -> Result<Answer, Fail> {
        if !self.owns(url) {
            return Err(Fail::Skip(format!("{url} is not at Microsoft Graph")));
        }
        let mut wait = self.backoff;
        let mut tries = 0;
        loop {
            let token = match &self.token {
                Some(token) => token.clone(),
                None => {
                    let token = (self.ask)().map_err(Fail::Stop)?;
                    self.token = Some(token.clone());
                    token
                }
            };
            self.pace().await;
            let sent = self.http.get(url).bearer_auth(&token).send().await;
            let problem = match sent {
                Ok(response) => {
                    let status = response.status();
                    if status == StatusCode::UNAUTHORIZED {
                        eprintln!("Microsoft no longer accepts the token.");
                        self.token = None;
                        continue;
                    }
                    if status.is_success() {
                        let media_type = response
                            .headers()
                            .get(reqwest::header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            .map(|v| v.split(';').next().unwrap_or("").trim().to_string())
                            .unwrap_or_default();
                        match response.bytes().await {
                            Ok(bytes) => {
                                return Ok(Answer {
                                    bytes: bytes.to_vec(),
                                    media_type,
                                });
                            }
                            Err(err) => err.without_url().to_string(),
                        }
                    } else if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                        format!("Microsoft answered {status}")
                    } else if status == StatusCode::FORBIDDEN {
                        return Err(Fail::Stop(
                            "Microsoft refused access: allow Notes.Read in Graph Explorer, \
                             then copy a new token"
                                .into(),
                        ));
                    } else {
                        return Err(Fail::Skip(format!("Microsoft answered {status}")));
                    }
                }
                Err(err) => err.without_url().to_string(),
            };
            tries += 1;
            if tries == 8 {
                return Err(Fail::Stop(format!(
                    "giving up after {tries} tries: {problem}"
                )));
            }
            eprintln!("{problem}. Waiting {} seconds.", wait.as_secs());
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(900));
        }
    }
}
