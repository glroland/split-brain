//! The whole import: a stand-in for Microsoft Graph with made-up pages, and
//! the real Split Brain API with its dev sign-in.

use std::{
    collections::BTreeSet,
    net::{SocketAddr, TcpListener},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use axum_server::Handle;
use reqwest::Method;
use serde_json::{Value, json};
use split_brain_api::{
    config::{AuthConfig, Config, Transport},
    serve_insecure,
    state::AppState,
};
use split_brain_import::{
    graph::Graph,
    stage::{self, Stage},
    upload::{self, Api, Auth, Options},
};

#[derive(Clone)]
struct Fake {
    base: String,
    requests: Arc<AtomicUsize>,
}

/// Refuses the first token, asks the client to slow down once, then answers.
async fn graph(State(fake): State<Fake>, request: Request) -> Response {
    let number = fake.requests.fetch_add(1, Ordering::SeqCst);
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if token != "Bearer second" {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if number == 2 {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    assert_eq!(request.method(), Method::GET, "the import only reads");
    let base = &fake.base;
    let page = |id: &str, title: &str, order: u32, level: u32, guid: &str| {
        json!({
            "id": id, "title": title, "order": order, "level": level,
            "createdDateTime": "2019-03-01T10:00:00Z",
            "lastModifiedDateTime": "2020-04-02T11:00:00Z",
            "links": { "oneNoteClientUrl": { "href": format!("onenote:x#{title}&page-id={{{guid}}}&end") } },
        })
    };
    let path = request.uri().path().trim_start_matches("/v1.0/me/onenote/");
    let html = |body: String| {
        (
            [(header::CONTENT_TYPE, "text/html")],
            format!("<html><head><title>t</title></head><body>{body}</body></html>"),
        )
            .into_response()
    };
    match path {
        "notebooks" => {
            Json(json!({ "value": [{ "id": "n", "displayName": "Home" }] })).into_response()
        }
        "notebooks/n/sections" => Json(json!({ "value": [] })).into_response(),
        "notebooks/n/sectionGroups" => {
            Json(json!({ "value": [{ "id": "g", "displayName": "Projects" }] })).into_response()
        }
        "sectionGroups/g/sections" => {
            Json(json!({ "value": [{ "id": "s", "displayName": "House" }] })).into_response()
        }
        "sectionGroups/g/sectionGroups" => Json(json!({ "value": [] })).into_response(),
        // Two parts, to check that the next is followed.
        "sections/s/pages" if !request.uri().query().unwrap_or("").contains("skip") => {
            Json(json!({
                "value": [page("p1", "Plan", 0, 0, "AAAA-1")],
                "@odata.nextLink": format!("{base}me/onenote/sections/s/pages?skip=1"),
            }))
            .into_response()
        }
        "sections/s/pages" => Json(json!({ "value": [
            page("p2", "Costs", 1, 1, "BBBB-2"),
            page("p3", "Router", 2, 0, "CCCC-3"),
        ] }))
        .into_response(),
        "pages/p1/content" => html(format!(
            r#"<p data-tag="to-do">paint</p>
               <p><a href="onenote:x#Costs&amp;page-id={{BBBB-2}}&amp;end">costs</a></p>
               <img src="{base}r/img" data-src-type="image/png" alt="floor"/>
               <object data="{base}r/pdf" data-attachment="quote (1).pdf" type="application/pdf"></object>"#
        )),
        "pages/p2/content" => html("<p>Paint: 200</p>".into()),
        "pages/p3/content" => html("<p>password: hunter2hunter2</p>".into()),
        _ if request.uri().path() == "/v1.0/r/img" => (
            [(header::CONTENT_TYPE, "image/png")],
            vec![0x89u8, b'P', b'N', b'G'],
        )
            .into_response(),
        _ if request.uri().path() == "/v1.0/r/pdf" => (
            [(header::CONTENT_TYPE, "application/pdf")],
            b"%PDF-1.4".to_vec(),
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn listen() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    (listener, port)
}

fn graph_client(base: &str) -> Graph {
    let mut tokens = ["first", "second"].into_iter();
    let ask = Box::new(move || tokens.next().map(str::to_string).ok_or("no more".into()));
    let mut graph = Graph::new(base, ask).unwrap();
    graph.backoff = Duration::from_millis(10);
    graph
}

async fn rest(api: &str, method: Method, path: &str, body: Option<Value>) -> Value {
    let mut request = reqwest::Client::new()
        .request(method, format!("{api}/api/v1{path}"))
        .bearer_auth("dev-admin");
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.unwrap();
    assert!(
        response.status().is_success(),
        "{path}: {}",
        response.status()
    );
    let text = response.text().await.unwrap();
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str) -> Temp {
    let dir =
        std::env::temp_dir().join(format!("split-brain-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Temp(dir)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notebook_is_fetched_and_uploaded_once() {
    // Microsoft.
    let (listener, port) = listen();
    let base = format!("http://127.0.0.1:{port}/v1.0/");
    let fake = Fake {
        base: base.clone(),
        requests: Arc::default(),
    };
    let requests = fake.requests.clone();
    let app = Router::new().fallback(graph).with_state(fake);
    tokio::spawn(async move {
        axum_server::from_tcp(listener)
            .unwrap()
            .serve(app.into_make_service())
            .await
    });

    // Split Brain.
    let data = temp("data");
    let settings = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        transport: Transport::InsecureHttp,
        data_dir: data.0.clone(),
        auth: AuthConfig {
            issuer: "http://127.0.0.1:1/realms/none".into(),
            audience: "split-brain-api".into(),
            web_client: "split-brain-web".into(),
            ca_file: None,
            max_token_lifetime: 300,
            max_agent_token_lifetime: 28800,
            dev_sign_in: true,
        },
        backup: None,
        chat: None,
        allowed_origins: Vec::new(),
    };
    let state = AppState::open(&settings).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(serve_insecure(
        state.clone(),
        listener,
        Handle::<SocketAddr>::new(),
    ));
    let domain = rest(
        &url,
        Method::POST,
        "/domains",
        Some(json!({ "name": "Trial" })),
    )
    .await;
    let domain = domain["id"].as_str().unwrap().to_string();
    rest(
        &url,
        Method::POST,
        "/agents",
        Some(json!({ "name": "onenote" })),
    )
    .await;
    rest(
        &url,
        Method::PUT,
        &format!("/domains/{domain}/members"),
        Some(json!({ "agent": "onenote", "role": "read-write" })),
    )
    .await;

    // Fetch.
    let work = temp("work");
    let folder = work.0.join("notes");
    let mut stage = Stage::open(&folder).unwrap();
    let done = stage::fetch(&mut stage, &mut graph_client(&base), None)
        .await
        .unwrap();
    assert_eq!((done.pages, done.failed.len()), (3, 0), "{done:?}");
    let read = |path: &str| std::fs::read_to_string(folder.join("files").join(path)).unwrap();
    assert_eq!(
        read("Home/Projects/House/Plan.md"),
        "- [ ] paint\n\n[costs](Costs.md)\n\n![floor](Plan.assets/image-1.png)\n\n\
         [quote (1).pdf](Plan.assets/quote%20%281%29.pdf)\n"
    );
    let mode = std::fs::metadata(folder.join("state.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    // Fetching again asks only for the lists.
    let before = requests.load(Ordering::SeqCst);
    let mut stage = Stage::open(&folder).unwrap();
    let mut graph = graph_client(&base);
    let again = stage::fetch(&mut stage, &mut graph, Some("house"))
        .await
        .unwrap();
    assert_eq!((again.pages, again.already), (0, 3));
    // One refused token, then seven lists.
    assert_eq!(requests.load(Ordering::SeqCst) - before, 8);

    // Upload.
    let mut api = Api::new(&url, None, Auth::Token("dev-agent-onenote".into()), true).unwrap();
    let mut confirm = BTreeSet::new();
    let options = |confirm: &BTreeSet<String>| -> BTreeSet<String> { confirm.clone() };
    let done = upload::upload(
        &mut stage,
        &mut api,
        &Options {
            domain: "trial",
            folder: "OneNote",
            confirm: &options(&confirm),
        },
    )
    .await
    .unwrap();
    assert_eq!(done.created, 4, "{done:?}");
    assert_eq!(done.secrets.len(), 1, "{done:?}");
    assert!(done.failed.is_empty() && done.taken.is_empty(), "{done:?}");

    let list = rest(
        &url,
        Method::GET,
        &format!("/domains/{domain}/search?q=paint"),
        None,
    )
    .await;
    let plan = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["title"] == "Plan")
        .unwrap();
    let id = plan["id"].as_str().unwrap();
    let plan = rest(
        &url,
        Method::GET,
        &format!("/domains/{domain}/documents/{id}"),
        None,
    )
    .await;
    let plan = plan.to_string();
    for part in ["unreviewed", "onenote", "agent:onenote", "onenote_modified"] {
        assert!(plan.contains(part), "{part} is missing from {plan}");
    }

    // Again, saying the password may be saved: only that page is new.
    confirm.insert("Home/Projects/House/Router.md".to_string());
    let done = upload::upload(
        &mut stage,
        &mut api,
        &Options {
            domain: "Trial",
            folder: "OneNote",
            confirm: &confirm,
        },
    )
    .await
    .unwrap();
    assert_eq!((done.created, done.already), (1, 4), "{done:?}");

    // A folder that has lost its record overwrites nothing.
    stage.state.uploaded.clear();
    let done = upload::upload(
        &mut stage,
        &mut api,
        &Options {
            domain: "Trial",
            folder: "OneNote",
            confirm: &confirm,
        },
    )
    .await
    .unwrap();
    assert_eq!((done.created, done.taken.len()), (0, 5), "{done:?}");
}

#[test]
fn the_folder_may_not_be_in_a_repository() {
    let repo = temp("repo");
    std::fs::create_dir_all(repo.0.join(".git")).unwrap();
    assert!(Stage::open(&repo.0.join("notes")).is_err());
}

#[test]
fn plain_http_is_for_this_machine_only() {
    let auth = || Auth::Token("t".into());
    assert!(Api::new("http://127.0.0.1:8443", None, auth(), false).is_err());
    assert!(Api::new("http://api.example.com", None, auth(), true).is_err());
    assert!(Api::new("http://localhost:8443", None, auth(), true).is_ok());
}
