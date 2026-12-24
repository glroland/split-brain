//! The folder that holds what was fetched, and the fetching.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    convert::{self, Resource},
    graph::{Fail, Graph},
    names::{self, Taken},
};

/// The largest file Split Brain accepts.
const MAX_FILE: usize = 25 * 1024 * 1024;

#[derive(Serialize, Deserialize, Default)]
pub struct State {
    /// When requests were sent to Microsoft, for its hourly limit.
    #[serde(default)]
    pub sent: Vec<u64>,
    /// The fetched pages, by OneNote ID.
    #[serde(default)]
    pub pages: BTreeMap<String, PageRecord>,
    /// The paths already created, for each place uploaded to.
    #[serde(default)]
    pub uploaded: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct PageRecord {
    pub path: String,
    pub title: String,
    pub created: String,
    pub modified: String,
    /// The OneNote ID of the page this is a subpage of.
    pub parent: Option<String>,
    /// The ID that OneNote's own links use.
    pub link_id: Option<String>,
    /// Images and attachments.
    pub files: Vec<String>,
    /// What the person should know about this page.
    pub notes: Vec<String>,
}

pub struct Stage {
    dir: PathBuf,
    pub state: State,
}

impl Stage {
    /// Opens or makes the folder. It holds notes unencrypted, so it is
    /// readable only by its owner and never inside a git repository.
    pub fn open(dir: &Path) -> Result<Self, String> {
        private_dirs(dir)?;
        let full = dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if full.ancestors().any(|a| a.join(".git").exists()) {
            return Err(format!(
                "{} is inside a git repository; choose a folder outside one, so that no note \
                 is committed",
                full.display()
            ));
        }
        let state = match fs::read(full.join("state.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("state.json: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(format!("state.json: {e}")),
        };
        Ok(Self { dir: full, state })
    }

    pub fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.state).map_err(|e| e.to_string())?;
        let partial = self.dir.join("state.json.partial");
        write_private(&partial, &bytes)?;
        fs::rename(partial, self.dir.join("state.json")).map_err(|e| e.to_string())
    }

    pub fn file(&self, path: &str) -> PathBuf {
        self.dir.join("files").join(path)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let file = self.file(path);
        if let Some(parent) = file.parent() {
            private_dirs(parent)?;
        }
        write_private(&file, bytes)
    }

    pub fn report(&self, name: &str, lines: &[String]) -> Result<PathBuf, String> {
        let path = self.dir.join(name);
        write_private(&path, format!("{}\n", lines.join("\n")).as_bytes())?;
        Ok(path)
    }
}

fn private_dirs(dir: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

// ----- fetching -----

struct Section {
    id: String,
    name: String,
    folder: String,
}

/// Every item of a list, following Microsoft's links to the next part.
async fn list(graph: &mut Graph, path: &str) -> Result<Vec<Value>, Fail> {
    let mut url = graph.url(path);
    let mut items = Vec::new();
    loop {
        let answer = graph.get(&url).await?;
        let mut body: Value = serde_json::from_slice(&answer.bytes)
            .map_err(|_| Fail::Skip("Microsoft sent an unreadable list".into()))?;
        if let Some(Value::Array(part)) = body.get_mut("value").map(Value::take) {
            items.extend(part);
        }
        match body.get("@odata.nextLink").and_then(Value::as_str) {
            Some(next) => url = next.to_string(),
            None => return Ok(items),
        }
    }
}

fn text<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The sections of every notebook, through section groups.
async fn sections(graph: &mut Graph) -> Result<Vec<Section>, Fail> {
    let mut found = Vec::new();
    let mut waiting = Vec::new();
    for notebook in list(graph, "me/onenote/notebooks").await? {
        waiting.push((
            "notebooks",
            text(&notebook, "id").to_string(),
            names::clean(text(&notebook, "displayName")),
        ));
    }
    waiting.reverse();
    while let Some((kind, id, folder)) = waiting.pop() {
        for section in list(graph, &format!("me/onenote/{kind}/{id}/sections")).await? {
            let name = text(&section, "displayName").to_string();
            found.push(Section {
                id: text(&section, "id").to_string(),
                folder: names::join(&folder, &names::clean(&name)),
                name,
            });
        }
        let groups = list(graph, &format!("me/onenote/{kind}/{id}/sectionGroups")).await?;
        for group in groups.iter().rev() {
            waiting.push((
                "sectionGroups",
                text(group, "id").to_string(),
                names::join(&folder, &names::clean(text(group, "displayName"))),
            ));
        }
    }
    Ok(found)
}

/// The page ID inside a `onenote:` link.
fn link_id(link: &str) -> Option<String> {
    let (_, after) = link.split_once("page-id=")?;
    let after = after.strip_prefix('{').unwrap_or(after);
    let after = after
        .strip_prefix("%7B")
        .or_else(|| after.strip_prefix("%7b"))
        .unwrap_or(after);
    let id: String = after
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
        .collect();
    (!id.is_empty()).then(|| id.to_ascii_lowercase())
}

/// Turns OneNote's links between fetched pages into relative links.
fn relink(markdown: &str, from: &str, pages: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = markdown;
    while let Some(start) = rest.find("](onenote:") {
        let (before, after) = rest.split_at(start + 2);
        out.push_str(before);
        let end = after.find(')').unwrap_or(after.len());
        let (link, after) = after.split_at(end);
        match link_id(link).and_then(|id| pages.get(&id)) {
            Some(to) => out.push_str(&names::encode(&names::relative(from, to))),
            None => out.push_str(link),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn extension(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => ".png",
        "image/jpeg" | "image/jpg" => ".jpg",
        "image/gif" => ".gif",
        "image/bmp" => ".bmp",
        "image/webp" => ".webp",
        "image/svg+xml" => ".svg",
        _ => ".bin",
    }
}

#[derive(Default, Debug)]
pub struct Fetched {
    pub pages: usize,
    pub already: usize,
    pub changed: Vec<String>,
    pub failed: Vec<String>,
}

/// Saves one image or attachment, and gives the link to it.
async fn save_resource(
    stage: &Stage,
    graph: &mut Graph,
    page_path: &str,
    number: usize,
    resource: &Resource,
    taken: &mut Taken,
    record: &mut PageRecord,
) -> Result<String, Fail> {
    // A picture from elsewhere on the web stays a link to it: the token is
    // for Microsoft only.
    if !graph.owns(&resource.url) {
        return Ok(resource.url.replace(' ', "%20"));
    }
    let answer = graph.get(&resource.url).await?;
    let folder = format!(
        "{}.assets",
        page_path.strip_suffix(".md").unwrap_or(page_path)
    );
    let (stem, end) = if resource.name.is_empty() {
        let media = if resource.media_type.is_empty() {
            &answer.media_type
        } else {
            &resource.media_type
        };
        (format!("image-{number}"), extension(media).to_string())
    } else {
        names::attachment(&resource.name)
    };
    let path = taken.claim(&folder, &stem, &end);
    if answer.bytes.len() > MAX_FILE {
        record
            .notes
            .push(format!("{path} is over 25 MB and was left out"));
        return Ok("#not-imported".into());
    }
    stage.write(&path, &answer.bytes).map_err(Fail::Stop)?;
    record.files.push(path.clone());
    Ok(names::encode(&names::relative(page_path, &path)))
}

async fn fetch_page(
    stage: &Stage,
    graph: &mut Graph,
    id: &str,
    taken: &mut Taken,
    record: &mut PageRecord,
) -> Result<(), Fail> {
    let url = graph.url(&format!("me/onenote/pages/{id}/content"));
    let answer = graph.get(&url).await?;
    let page = convert::convert(&String::from_utf8_lossy(&answer.bytes));
    let mut markdown = page.markdown;
    let path = record.path.clone();
    for (number, resource) in page.resources.iter().enumerate() {
        let target =
            match save_resource(stage, graph, &path, number + 1, resource, taken, record).await {
                Ok(target) => target,
                Err(Fail::Skip(why)) => {
                    record
                        .notes
                        .push(format!("an image or file was left out: {why}"));
                    "#not-imported".into()
                }
                Err(stop) => return Err(stop),
            };
        markdown = markdown.replace(
            &format!("({})", resource.placeholder),
            &format!("({target})"),
        );
    }
    if page.ink {
        record
            .notes
            .push("has ink or handwriting, which was not imported".into());
    }
    for (tag, count) in page.dropped_tags {
        record
            .notes
            .push(format!("lost the OneNote tag {tag:?} ({count})"));
    }
    stage
        .write(&record.path, markdown.as_bytes())
        .map_err(Fail::Stop)
}

/// Fetches every page not fetched before, from all sections or those with one
/// name. Progress is saved after each page.
pub async fn fetch(
    stage: &mut Stage,
    graph: &mut Graph,
    only: Option<&str>,
) -> Result<Fetched, String> {
    graph.sent = stage.state.sent.clone();
    let result = fetch_all(stage, graph, only).await;
    stage.state.sent = graph.sent.clone();
    finish_links(stage)?;
    stage.save()?;
    result
}

async fn fetch_all(
    stage: &mut Stage,
    graph: &mut Graph,
    only: Option<&str>,
) -> Result<Fetched, String> {
    let message = |fail| match fail {
        Fail::Stop(why) | Fail::Skip(why) => why,
    };
    let mut done = Fetched::default();
    let mut sections = sections(graph).await.map_err(message)?;
    if let Some(name) = only {
        sections.retain(|s| s.name.eq_ignore_ascii_case(name));
        if sections.is_empty() {
            return Err(format!("no section is called {name:?}"));
        }
    }
    let mut taken = Taken::new(
        stage
            .state
            .pages
            .values()
            .flat_map(|p| p.files.iter().chain([&p.path]).cloned()),
    );
    for section in sections {
        eprintln!("Section {}", section.folder);
        let path = format!(
            "me/onenote/sections/{}/pages?pagelevel=true&$top=100",
            section.id
        );
        let mut pages = match list(graph, &path).await {
            Ok(pages) => pages,
            Err(Fail::Skip(why)) => {
                done.failed.push(format!("{}: {why}", section.folder));
                continue;
            }
            Err(stop) => return Err(message(stop)),
        };
        pages.sort_by_key(|p| p.get("order").and_then(Value::as_i64).unwrap_or(0));
        // The pages above the current one, with their levels.
        let mut above: Vec<(i64, String)> = Vec::new();
        for page in pages {
            let id = text(&page, "id").to_string();
            let level = page.get("level").and_then(Value::as_i64).unwrap_or(0);
            above.retain(|(l, _)| *l < level);
            let parent = above.last().map(|(_, id)| id.clone());
            above.push((level, id.clone()));
            let title = text(&page, "title").to_string();
            let modified = text(&page, "lastModifiedDateTime").to_string();
            if let Some(record) = stage.state.pages.get(&id) {
                if record.modified == modified {
                    done.already += 1;
                } else {
                    done.changed.push(record.path.clone());
                }
                continue;
            }
            let link = page
                .pointer("/links/oneNoteClientUrl/href")
                .and_then(Value::as_str)
                .and_then(link_id);
            let mut record = PageRecord {
                path: taken.claim(&section.folder, &names::clean(&title), ".md"),
                title,
                created: text(&page, "createdDateTime").to_string(),
                modified,
                parent,
                link_id: link,
                files: Vec::new(),
                notes: Vec::new(),
            };
            match fetch_page(stage, graph, &id, &mut taken, &mut record).await {
                Ok(()) => {
                    eprintln!("  {}", record.path);
                    stage.state.pages.insert(id, record);
                    stage.state.sent = graph.sent.clone();
                    stage.save()?;
                    done.pages += 1;
                }
                Err(Fail::Skip(why)) => done.failed.push(format!("{}: {why}", record.path)),
                Err(stop) => return Err(message(stop)),
            }
        }
    }
    Ok(done)
}

/// Links between pages are known only once both are fetched.
fn finish_links(stage: &Stage) -> Result<(), String> {
    let known: BTreeMap<String, String> = stage
        .state
        .pages
        .values()
        .filter_map(|p| Some((p.link_id.clone()?, p.path.clone())))
        .collect();
    for record in stage.state.pages.values() {
        // A page the person has removed from the folder stays removed.
        let Ok(markdown) = fs::read_to_string(stage.file(&record.path)) else {
            continue;
        };
        let linked = relink(&markdown, &record.path, &known);
        if linked != markdown {
            stage.write(&record.path, linked.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_fetched_pages_become_relative() {
        let pages = BTreeMap::from([("ab-12".to_string(), "n/s/Other page.md".to_string())]);
        let text = "[a](onenote:x#T&page-id=%7BAB-12%7D&end) [b](onenote:#page-id={ff}&end)";
        assert_eq!(
            relink(text, "n/t/p.md", &pages),
            "[a](../s/Other%20page.md) [b](onenote:#page-id={ff}&end)"
        );
    }
}
