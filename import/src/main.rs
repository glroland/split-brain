use std::{collections::BTreeSet, path::Path, process::ExitCode};

use split_brain_import::{
    graph::{GRAPH, Graph},
    stage::{self, Stage},
    upload::{self, Api, Auth, Options},
};

const USAGE: &str = "\
usage:
  split-brain-import fetch  --dir <folder> [--section <name>]
  split-brain-import upload --dir <folder> --domain <name> [--folder OneNote]
                            [--confirm-secrets <path>]...

fetch asks for a Microsoft Graph access token: sign in at
https://developer.microsoft.com/graph/graph-explorer with your own account,
allow Notes.Read, and copy it from the \"Access token\" tab.

upload reads SPLIT_BRAIN_IMPORT_API_URL (and SPLIT_BRAIN_IMPORT_API_CA_FILE),
and signs in with SPLIT_BRAIN_IMPORT_TOKEN, or as split-brain-agent-onenote
using SPLIT_BRAIN_KEYCLOAK_URL, SPLIT_BRAIN_KEYCLOAK_REALM and the secret in
SPLIT_BRAIN_AGENT_SECRET_FILE (~/.config/split-brain/onenote.secret).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("error: {why}");
            ExitCode::FAILURE
        }
    }
}

/// The value after each `--name`, refusing anything not listed.
fn options<'a>(args: &'a [String], known: &[&str]) -> Result<Vec<(&'a str, &'a str)>, String> {
    let mut found = Vec::new();
    let mut args = args.iter();
    while let Some(name) = args.next() {
        if !known.contains(&name.as_str()) {
            return Err(format!("{name:?} is not an option here\n\n{USAGE}"));
        }
        let value = args.next().ok_or(format!("{name} needs a value"))?;
        found.push((name.as_str(), value.as_str()));
    }
    Ok(found)
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn ask_for_token() -> Result<String, String> {
    let token = rpassword::prompt_password(
        "Paste a Graph Explorer access token (it is not shown; empty stops): ",
    )
    .map_err(|e| e.to_string())?;
    let token = token.trim().trim_start_matches("Bearer ").to_string();
    if token.is_empty() {
        Err("stopped; run fetch again to carry on".into())
    } else {
        Ok(token)
    }
}

fn sign_in() -> Result<Auth, String> {
    if let Some(token) = env("SPLIT_BRAIN_IMPORT_TOKEN") {
        return Ok(Auth::Token(token));
    }
    let need = |name| env(name).ok_or(format!("{name} is not set"));
    let url = need("SPLIT_BRAIN_KEYCLOAK_URL")?;
    if !url.starts_with("https://") {
        return Err("SPLIT_BRAIN_KEYCLOAK_URL must start with https://".into());
    }
    let realm = need("SPLIT_BRAIN_KEYCLOAK_REALM")?;
    let file = env("SPLIT_BRAIN_AGENT_SECRET_FILE")
        .or_else(|| {
            Some(format!(
                "{}/.config/split-brain/onenote.secret",
                env("HOME")?
            ))
        })
        .ok_or("SPLIT_BRAIN_AGENT_SECRET_FILE is not set")?;
    let secret = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
    Ok(Auth::Client {
        token_url: format!(
            "{}/realms/{realm}/protocol/openid-connect/token",
            url.trim_end_matches('/')
        ),
        client_id: "split-brain-agent-onenote".into(),
        secret: secret.trim().to_string(),
    })
}

async fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("fetch") => fetch(&args[1..]).await,
        Some("upload") => send(&args[1..]).await,
        _ => Err(USAGE.into()),
    }
}

async fn fetch(args: &[String]) -> Result<(), String> {
    let mut dir = None;
    let mut section = None;
    for (name, value) in options(args, &["--dir", "--section"])? {
        match name {
            "--dir" => dir = Some(value),
            _ => section = Some(value),
        }
    }
    let mut stage = Stage::open(Path::new(dir.ok_or(USAGE)?))?;
    let mut graph = Graph::new(GRAPH, Box::new(ask_for_token))?;
    let done = stage::fetch(&mut stage, &mut graph, section).await?;

    let mut report = vec![
        "# Fetch report".to_string(),
        String::new(),
        format!(
            "{} pages fetched, {} already there.",
            done.pages, done.already
        ),
    ];
    add(
        &mut report,
        "Changed in OneNote since fetched (not fetched again)",
        &done.changed,
    );
    add(&mut report, "Could not be fetched", &done.failed);
    let notes: Vec<String> = stage
        .state
        .pages
        .values()
        .flat_map(|p| p.notes.iter().map(|n| format!("{}: {n}", p.path)))
        .collect();
    add(&mut report, "Check these", &notes);
    let path = stage.report("report.md", &report)?;
    println!(
        "{} pages fetched, {} already there, {} failed. See {}",
        done.pages,
        done.already,
        done.failed.len(),
        path.display()
    );
    println!("The folder holds your notes unencrypted: delete it when you are done.");
    Ok(())
}

async fn send(args: &[String]) -> Result<(), String> {
    let mut dir = None;
    let mut domain = None;
    let mut folder = "OneNote";
    let mut confirm = BTreeSet::new();
    let known = ["--dir", "--domain", "--folder", "--confirm-secrets"];
    for (name, value) in options(args, &known)? {
        match name {
            "--dir" => dir = Some(value),
            "--domain" => domain = Some(value),
            "--folder" => folder = value,
            _ => {
                confirm.insert(value.to_string());
            }
        }
    }
    let mut stage = Stage::open(Path::new(dir.ok_or(USAGE)?))?;
    let url = env("SPLIT_BRAIN_IMPORT_API_URL").ok_or("SPLIT_BRAIN_IMPORT_API_URL is not set")?;
    let ca = match env("SPLIT_BRAIN_IMPORT_API_CA_FILE") {
        Some(file) => Some(std::fs::read(&file).map_err(|e| format!("{file}: {e}"))?),
        None => None,
    };
    let insecure = env("SPLIT_BRAIN_INSECURE_HTTP").as_deref() == Some("true");
    let mut api = Api::new(&url, ca.as_deref(), sign_in()?, insecure)?;
    let done = upload::upload(
        &mut stage,
        &mut api,
        &Options {
            domain: domain.ok_or(USAGE)?,
            folder,
            confirm: &confirm,
        },
    )
    .await?;

    let mut report = vec![
        "# Upload report".to_string(),
        String::new(),
        format!(
            "{} documents created, {} already there.",
            done.created, done.already
        ),
    ];
    add(
        &mut report,
        "Left out: they look like they hold a password or key",
        &done.secrets,
    );
    add(&mut report, "Left alone: the path is taken", &done.taken);
    add(&mut report, "Failed", &done.failed);
    let path = stage.report("upload-report.md", &report)?;
    println!("{}", report.join("\n"));
    println!("\nSaved as {}", path.display());
    Ok(())
}

fn add(report: &mut Vec<String>, title: &str, items: &[String]) {
    if !items.is_empty() {
        report.push(format!("\n## {title}\n"));
        report.extend(items.iter().map(|item| format!("- {item}")));
    }
}
