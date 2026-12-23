//! The markdown document format: a YAML header between `---` lines, then the
//! body. Everything here is pure, so it is tested without a repository.

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use crate::error::ApiError;

/// The version of this format, kept in each domain's `state.db`.
pub const FORMAT_VERSION: i64 = 1;

pub const STATUSES: [&str; 4] = ["unreviewed", "verified", "stale", "superseded"];

/// Header fields the API owns. A user's own fields may not reuse them.
const RESERVED: [&str; 12] = [
    "file",
    "id",
    "type",
    "title",
    "tags",
    "status",
    "source",
    "created",
    "created_by",
    "updated",
    "updated_by",
    "created_via",
];

/// What the API knows about a stored file. Only documents other than
/// markdown have it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub media_type: String,
    pub size: u64,
    pub sha256: String,
}

impl FileInfo {
    pub fn of(kind: &str, path: &str, content: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        let sha256 = Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            media_type: media_type(kind, path).to_string(),
            size: content.len() as u64,
            sha256,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<FileInfo>,
    pub created: String,
    pub created_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_via: Option<String>,
    pub updated: String,
    pub updated_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_via: Option<String>,
    /// The user's own fields, kept as they were written.
    #[serde(flatten)]
    pub fields: Mapping,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub header: Header,
    pub body: String,
}

impl Document {
    /// A markdown file (a header between `---` lines, then the body), or a
    /// companion file (the header alone, with no body).
    pub fn parse(text: &str) -> Result<Self, String> {
        let Some(rest) = text.strip_prefix("---\n") else {
            let header: Header = serde_yaml_ng::from_str(text).map_err(|err| err.to_string())?;
            if header.kind == "markdown" {
                return Err("the file has no header".into());
            }
            return Ok(Self {
                header,
                body: String::new(),
            });
        };
        let (yaml, body) = if let Some(end) = rest.find("\n---\n") {
            (&rest[..=end], &rest[end + 5..])
        } else if let Some(yaml) = rest.strip_suffix("\n---") {
            (yaml, "")
        } else if let Some(body) = rest.strip_prefix("---\n") {
            ("", body)
        } else {
            return Err("the header is not closed".into());
        };
        let header: Header = serde_yaml_ng::from_str(yaml).map_err(|err| err.to_string())?;
        Ok(Self {
            header,
            body: body.to_string(),
        })
    }

    pub fn render(&self) -> String {
        // A header of strings, lists and the user's own values always
        // serialises.
        let yaml = serde_yaml_ng::to_string(&self.header).unwrap_or_default();
        if self.header.kind == "markdown" {
            format!("---\n{yaml}---\n{}", self.body)
        } else {
            yaml
        }
    }
}

// ----- checking what callers send -----

pub fn clean_title(title: &str) -> Result<String, ApiError> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 200 || title.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "a title is 1 to 200 characters, with no control characters".into(),
        ));
    }
    Ok(title.to_string())
}

/// Lower case, with hyphens for spaces, so `AI Agents` and `ai-agents` are
/// one tag.
pub fn normalise_tag(tag: &str) -> Result<String, ApiError> {
    let tag = tag
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase();
    if tag.is_empty() || tag.chars().count() > 50 || tag.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "a tag is 1 to 50 characters, with no control characters".into(),
        ));
    }
    Ok(tag)
}

pub fn clean_tags(tags: &[String]) -> Result<Vec<String>, ApiError> {
    if tags.len() > 100 {
        return Err(ApiError::BadRequest(
            "a document has at most 100 tags".into(),
        ));
    }
    let mut clean: Vec<String> = Vec::new();
    for tag in tags {
        let tag = normalise_tag(tag)?;
        if !clean.contains(&tag) {
            clean.push(tag);
        }
    }
    Ok(clean)
}

pub fn clean_status(status: &str) -> Result<String, ApiError> {
    if STATUSES.contains(&status) {
        Ok(status.to_string())
    } else {
        Err(ApiError::BadRequest(format!(
            "a status is one of {}",
            STATUSES.join(", ")
        )))
    }
}

pub fn clean_source(source: &str) -> Result<String, ApiError> {
    let source = source.trim();
    if source.is_empty() || source.chars().count() > 200 || source.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "a source is 1 to 200 characters, with no control characters".into(),
        ));
    }
    Ok(source.to_string())
}

/// One line, so it reads cleanly in a commit message.
pub fn clean_reason(reason: &str) -> Result<String, ApiError> {
    let reason = reason.trim();
    if reason.chars().count() > 200 || reason.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "a reason is one line of at most 200 characters".into(),
        ));
    }
    Ok(reason.to_string())
}

/// The user's own fields, from JSON.
pub fn clean_fields(
    fields: &serde_json::Map<String, serde_json::Value>,
) -> Result<Mapping, ApiError> {
    let mut mapping = Mapping::new();
    for (key, value) in fields {
        if key.is_empty()
            || key.chars().count() > 64
            || key.chars().any(char::is_control)
            || RESERVED.contains(&key.as_str())
            || key == "updated_via"
        {
            return Err(ApiError::BadRequest(format!(
                "{key:?} is not a usable field name"
            )));
        }
        let value = serde_yaml_ng::to_value(value)
            .map_err(|_| ApiError::BadRequest(format!("{key:?} has an unusable value")))?;
        mapping.insert(Value::String(key.clone()), value);
    }
    Ok(mapping)
}

/// A path inside a domain's repository: relative, made of plain names, and
/// not one reserved for companion files or for git.
pub fn check_path(path: &str) -> Result<(), ApiError> {
    let bad = |why: &str| Err(ApiError::BadRequest(format!("the path {why}")));
    if path.is_empty() || path.len() > 400 {
        return bad("is 1 to 400 characters");
    }
    if path.starts_with('/') || path.ends_with('/') || path.contains('\\') {
        return bad("must be relative, with / between names");
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return bad("may not contain empty names, . or ..");
        }
        if part.chars().any(char::is_control) || part.len() > 200 {
            return bad("has a name that is too long or has control characters");
        }
        // `.gitignore` and `.gitattributes` would change how git treats
        // the other files.
        let lower = part.to_lowercase();
        if lower.starts_with(".git") || part.starts_with(".split-brain") {
            return bad("uses a reserved name");
        }
        if part.contains(':') {
            return bad("may not contain a colon");
        }
    }
    let name = path.rsplit('/').next().unwrap_or_default();
    let lower = name.to_lowercase();
    if lower.ends_with(".meta.yaml") {
        return bad("uses a name reserved for companion files");
    }
    if lower == ".md" || lower == ".forum" {
        return bad("needs a name before its extension");
    }
    Ok(())
}

// ----- types -----

/// The suffix of a companion file's name.
pub const COMPANION: &str = ".meta.yaml";

/// The largest file the API accepts, in bytes.
pub const MAX_FILE: usize = 25 * 1024 * 1024;

/// The types whose content is UTF-8 text: extension, type and media type.
/// None of them is ever run or rendered by Split Brain; HTML and the rest are
/// stored and shown as text.
const TEXT_TYPES: &[(&str, &str, &str)] = &[
    ("md", "markdown", "text/markdown"),
    ("txt", "text", "text/plain"),
    ("log", "text", "text/plain"),
    ("yaml", "yaml", "application/yaml"),
    ("yml", "yaml", "application/yaml"),
    ("json", "json", "application/json"),
    ("csv", "csv", "text/csv"),
    ("tsv", "tsv", "text/tab-separated-values"),
    ("jsonl", "jsonl", "application/x-ndjson"),
    ("ndjson", "jsonl", "application/x-ndjson"),
    ("xml", "xml", "application/xml"),
    ("xsd", "xml", "application/xml"),
    ("rss", "xml", "application/xml"),
    ("html", "html", "text/html"),
    ("htm", "html", "text/html"),
    ("css", "css", "text/css"),
    ("toml", "toml", "application/toml"),
    ("ini", "config", "text/plain"),
    ("cfg", "config", "text/plain"),
    ("conf", "config", "text/plain"),
    ("properties", "config", "text/plain"),
    ("rst", "rst", "text/x-rst"),
    ("adoc", "asciidoc", "text/asciidoc"),
    ("asciidoc", "asciidoc", "text/asciidoc"),
    ("tex", "latex", "application/x-tex"),
    ("bib", "latex", "text/x-bibtex"),
    ("ics", "calendar", "text/calendar"),
    ("vcf", "contact", "text/vcard"),
    ("diff", "diff", "text/x-diff"),
    ("patch", "diff", "text/x-diff"),
];

fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or_default().to_lowercase();
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_string())
        .unwrap_or_default()
}

/// A document's type, from its file name.
pub fn kind_of(path: &str) -> &'static str {
    let ext = extension(path);
    if let Some((_, kind, _)) = TEXT_TYPES.iter().find(|(e, _, _)| *e == ext) {
        return kind;
    }
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" => "image",
        "pdf" => "pdf",
        "forum" => "forum",
        _ => "file",
    }
}

/// Types whose content is UTF-8 text, edited and searched as the body.
pub fn is_text(kind: &str) -> bool {
    TEXT_TYPES.iter().any(|(_, k, _)| *k == kind)
}

/// Whether a media type is one of the text types', so it is sent with a charset.
pub fn is_text_media(media_type: &str) -> bool {
    TEXT_TYPES.iter().any(|(_, _, m)| *m == media_type)
}

pub fn media_type(kind: &str, path: &str) -> &'static str {
    let ext = extension(path);
    if let Some((_, _, media)) = TEXT_TYPES.iter().find(|(e, k, _)| *k == kind && *e == ext) {
        return media;
    }
    match (kind, ext.as_str()) {
        ("pdf", _) => "application/pdf",
        ("forum", _) => "application/x-ndjson",
        ("image", "png") => "image/png",
        ("image", "jpg" | "jpeg") => "image/jpeg",
        ("image", "gif") => "image/gif",
        ("image", "webp") => "image/webp",
        ("image", "avif") => "image/avif",
        ("image", "bmp") => "image/bmp",
        ("image", "svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// The file that holds a document's header: the markdown file itself, or the
/// companion beside any other file.
pub fn header_path(path: &str) -> String {
    if kind_of(path) == "markdown" {
        path.to_string()
    } else {
        format!("{path}{COMPANION}")
    }
}

/// The file a header file describes: the same path for markdown, and the
/// path without the companion suffix for a companion. `None` if the path is
/// neither.
pub fn document_path(header_file: &str) -> Option<String> {
    if let Some(path) = header_file.strip_suffix(COMPANION) {
        return Some(path.to_string());
    }
    (kind_of(header_file) == "markdown").then(|| header_file.to_string())
}

// ----- merging headers -----

/// The three-way rule for one value: a side that did not change gives way to
/// the side that did, and two different changes conflict.
fn three_way<T: PartialEq + Clone>(ancestor: &T, current: &T, submitted: &T) -> Option<T> {
    if submitted == ancestor || submitted == current {
        Some(current.clone())
    } else if current == ancestor {
        Some(submitted.clone())
    } else {
        None
    }
}

/// Tags added or removed by either side are combined.
fn merge_tags(ancestor: &[String], current: &[String], submitted: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = current.to_vec();
    for tag in submitted {
        if !ancestor.contains(tag) && !merged.contains(tag) {
            merged.push(tag.clone());
        }
    }
    for tag in ancestor {
        if !submitted.contains(tag) {
            merged.retain(|kept| kept != tag);
        }
    }
    merged
}

/// Merges the three headers field by field. The result keeps the current
/// version's ID, creator and dates; the caller sets `updated`. The error
/// names the fields that conflict.
pub fn merge_headers(
    ancestor: &Header,
    current: &Header,
    submitted: &Header,
) -> Result<Header, Vec<String>> {
    let mut conflicts = Vec::new();
    let mut merged = current.clone();
    match three_way(&ancestor.title, &current.title, &submitted.title) {
        Some(title) => merged.title = title,
        None => conflicts.push("title".to_string()),
    }
    match three_way(&ancestor.status, &current.status, &submitted.status) {
        Some(status) => merged.status = status,
        None => conflicts.push("status".to_string()),
    }
    match three_way(&ancestor.source, &current.source, &submitted.source) {
        Some(source) => merged.source = source,
        None => conflicts.push("source".to_string()),
    }
    merged.tags = merge_tags(&ancestor.tags, &current.tags, &submitted.tags);

    let mut keys: Vec<&Value> = Vec::new();
    for fields in [&ancestor.fields, &current.fields, &submitted.fields] {
        for key in fields.keys() {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    for key in keys {
        let value = three_way(
            &ancestor.fields.get(key).cloned(),
            &current.fields.get(key).cloned(),
            &submitted.fields.get(key).cloned(),
        );
        match value {
            Some(Some(value)) => {
                merged.fields.insert(key.clone(), value);
            }
            Some(None) => {
                merged.fields.remove(key);
            }
            None => conflicts.push(key.as_str().unwrap_or("a field").to_string()),
        }
    }
    if conflicts.is_empty() {
        Ok(merged)
    } else {
        Err(conflicts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Header {
        Header {
            id: "id-1".into(),
            kind: "markdown".into(),
            title: "Storage decision".into(),
            tags: vec!["architecture".into()],
            status: None,
            source: None,
            file: None,
            created: "2026-12-10T14:02:00Z".into(),
            created_by: "user:a".into(),
            created_via: None,
            updated: "2026-12-10T14:02:00Z".into(),
            updated_by: "user:a".into(),
            updated_via: None,
            fields: Mapping::new(),
        }
    }

    #[test]
    fn a_document_survives_a_round_trip_with_its_own_fields() {
        let mut header = header();
        header.fields.insert("owner".into(), "lee".into());
        header
            .fields
            .insert("priority".into(), Value::Number(3.into()));
        let document = Document {
            header,
            body: "# Heading\n\nText with --- inside\n---\nand more\n".into(),
        };
        let parsed = Document::parse(&document.render()).unwrap();
        assert_eq!(parsed, document);
    }

    #[test]
    fn an_empty_body_and_a_missing_header_are_handled() {
        let document = Document {
            header: header(),
            body: String::new(),
        };
        assert_eq!(Document::parse(&document.render()).unwrap(), document);
        assert!(Document::parse("no header").is_err());
        assert!(Document::parse("---\ntitle: x\n").is_err());
    }

    #[test]
    fn a_companion_file_is_the_header_alone() {
        let mut header = header();
        header.kind = "image".into();
        header.file = Some(FileInfo::of("image", "a.png", b"bytes"));
        let document = Document {
            header,
            body: String::new(),
        };
        let text = document.render();
        assert!(!text.starts_with("---"));
        assert!(text.contains("media_type: image/png"));
        assert_eq!(Document::parse(&text).unwrap(), document);
    }

    #[test]
    fn the_type_comes_from_the_extension() {
        for (path, kind) in [
            ("a.md", "markdown"),
            ("x/A.MD", "markdown"),
            ("a.txt", "text"),
            ("a.yml", "yaml"),
            ("a.json", "json"),
            ("a.csv", "csv"),
            ("a.TSV", "tsv"),
            ("a.ndjson", "jsonl"),
            ("a.xml", "xml"),
            ("a.htm", "html"),
            ("a.css", "css"),
            ("a.toml", "toml"),
            ("a.conf", "config"),
            ("a.rst", "rst"),
            ("a.adoc", "asciidoc"),
            ("a.bib", "latex"),
            ("a.ics", "calendar"),
            ("a.vcf", "contact"),
            ("a.patch", "diff"),
            ("a.js", "file"),
            ("a.py", "file"),
            ("a.sh", "file"),
            ("a.sql", "file"),
            (".env", "file"),
            ("a.PNG", "image"),
            ("a.svg", "image"),
            ("a.pdf", "pdf"),
            ("a.forum", "forum"),
            ("a.zip", "file"),
            ("noextension", "file"),
            ("v1.2/readme", "file"),
        ] {
            assert_eq!(kind_of(path), kind, "{path}");
        }
        assert_eq!(header_path("a.md"), "a.md");
        assert_eq!(header_path("a.png"), "a.png.meta.yaml");
        assert_eq!(document_path("a.png.meta.yaml").as_deref(), Some("a.png"));
        assert_eq!(document_path("a.md").as_deref(), Some("a.md"));
        assert_eq!(document_path("a.png"), None);
    }

    #[test]
    fn every_text_type_has_its_own_media_type_and_nothing_else_is_text() {
        assert_eq!(media_type("html", "a.htm"), "text/html");
        assert_eq!(media_type("latex", "a.bib"), "text/x-bibtex");
        assert_eq!(media_type("latex", "a.tex"), "application/x-tex");
        assert_eq!(media_type("image", "a.svg"), "image/svg+xml");
        assert_eq!(media_type("file", "a.zip"), "application/octet-stream");
        assert!(is_text("toml") && is_text("html") && is_text("markdown"));
        assert!(!is_text("image") && !is_text("pdf") && !is_text("file"));
        assert!(is_text_media("application/xml") && !is_text_media("image/svg+xml"));
    }

    #[test]
    fn tags_are_lower_case_with_hyphens_and_no_repeats() {
        let tags = clean_tags(&["AI Agents".into(), "ai-agents".into(), " Work ".into()]).unwrap();
        assert_eq!(tags, ["ai-agents", "work"]);
        assert!(clean_tags(&["".into()]).is_err());
    }

    #[test]
    fn only_plain_relative_paths_are_accepted() {
        for good in [
            "a.md",
            "notes/2026/idea.md",
            "A B/c d.MD",
            "a.txt",
            "plan.yaml",
            "photo.JPG",
            "no-extension",
        ] {
            check_path(good).unwrap();
        }
        for bad in [
            "",
            "/a.md",
            "a/",
            "../a.md",
            "a/../b.md",
            "a//b.md",
            "./a.md",
            ".git/config.md",
            "x/.GIT/a.md",
            "a\\b.md",
            "a.meta.yaml",
            "a.md.meta.yaml",
            ".md",
            ".forum",
            "a/\u{0}.md",
            ".split-brain-tmp-1.md",
            "c:/a.md",
            ".gitattributes",
            "notes/.gitignore",
        ] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_users_own_fields_cannot_reuse_managed_names() {
        let fields = |json: serde_json::Value| clean_fields(json.as_object().unwrap());
        assert!(fields(serde_json::json!({"owner": "lee"})).is_ok());
        for name in ["id", "updated_by", "created", "type", "updated_via"] {
            assert!(fields(serde_json::json!({ name: 1 })).is_err(), "{name}");
        }
    }

    #[test]
    fn headers_merge_field_by_field() {
        let ancestor = header();
        let mut current = ancestor.clone();
        current.tags.push("current".into());
        current.status = Some("verified".into());
        current.fields.insert("owner".into(), "lee".into());
        let mut submitted = ancestor.clone();
        submitted.tags = vec!["submitted".into()];
        submitted.title = "Storage choice".into();
        submitted.fields.insert("priority".into(), "high".into());

        let merged = merge_headers(&ancestor, &current, &submitted).unwrap();
        assert_eq!(merged.title, "Storage choice");
        assert_eq!(merged.status.as_deref(), Some("verified"));
        assert_eq!(merged.tags, ["current", "submitted"]);
        assert_eq!(merged.fields.len(), 2);
    }

    #[test]
    fn two_different_values_for_one_field_conflict() {
        let ancestor = header();
        let mut current = ancestor.clone();
        current.title = "One".into();
        current.fields.insert("owner".into(), "lee".into());
        let mut submitted = ancestor.clone();
        submitted.title = "Two".into();
        submitted.fields.insert("owner".into(), "sam".into());
        let conflicts = merge_headers(&ancestor, &current, &submitted).unwrap_err();
        assert_eq!(conflicts, ["title", "owner"]);
    }

    #[test]
    fn an_identical_change_on_both_sides_is_not_a_conflict() {
        let ancestor = header();
        let mut both = ancestor.clone();
        both.title = "Same".into();
        assert_eq!(
            merge_headers(&ancestor, &both, &both).unwrap().title,
            "Same"
        );
    }
}
