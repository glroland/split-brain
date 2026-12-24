//! File and folder names made from OneNote's names, within the API's rules.

use std::collections::HashSet;

/// The longest name, in bytes, before its extension. Four levels of these
/// still fit the API's 400 byte path.
const LONGEST: usize = 70;

/// A plain name the API accepts: no separators, reserved names or control
/// characters.
pub fn clean(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut clean = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    // A leading dot would hide the file, and `.git` and `.split-brain` are
    // reserved.
    clean = clean.trim_start_matches('.').trim().to_string();
    while clean.len() > LONGEST {
        clean.pop();
    }
    let clean = clean.trim_end();
    if clean.is_empty() {
        "Untitled".into()
    } else {
        clean.into()
    }
}

/// The names taken so far, ignoring case, as the Mac's file system does.
#[derive(Default)]
pub struct Taken(HashSet<String>);

impl Taken {
    pub fn new(paths: impl IntoIterator<Item = String>) -> Self {
        Self(paths.into_iter().map(|p| p.to_lowercase()).collect())
    }

    /// `folder/stem.extension`, numbered if something has that path.
    pub fn claim(&mut self, folder: &str, stem: &str, extension: &str) -> String {
        let mut number = 1;
        loop {
            let name = if number == 1 {
                format!("{stem}{extension}")
            } else {
                format!("{stem} {number}{extension}")
            };
            let path = join(folder, &name);
            if self.0.insert(path.to_lowercase()) {
                return path;
            }
            number += 1;
        }
    }
}

pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.into()
    } else {
        format!("{folder}/{name}")
    }
}

/// A file name for an attachment, keeping its extension. Markdown and forums
/// are not made from bytes, and a companion's name is reserved.
pub fn attachment(name: &str) -> (String, String) {
    let name = clean(name);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() <= 12 => {
            (stem.to_string(), format!(".{extension}"))
        }
        _ => (name.clone(), String::new()),
    };
    let lower = name.to_lowercase();
    if [".md", ".forum", ".meta.yaml"]
        .iter()
        .any(|end| lower.ends_with(end))
    {
        return (name, ".txt".into());
    }
    (stem, extension)
}

/// A relative markdown link target, with what would end it escaped.
pub fn encode(path: &str) -> String {
    let mut out = String::new();
    for c in path.chars() {
        match c {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            c => out.push(c),
        }
    }
    out
}

/// The path from a document in `from`'s folder to `to`.
pub fn relative(from: &str, to: &str) -> String {
    let from: Vec<&str> = from.split('/').collect();
    let to: Vec<&str> = to.split('/').collect();
    let folders = &from[..from.len() - 1];
    let shared = folders
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts = vec![".."; folders.len() - shared];
    parts.extend(&to[shared..]);
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_ones_the_api_accepts() {
        assert_eq!(clean("Q1: plan/draft\n"), "Q1- plan-draft");
        assert_eq!(clean(".gitignore"), "gitignore");
        assert_eq!(clean(" .. "), "Untitled");
        assert!(clean(&"é".repeat(100)).len() <= LONGEST);
    }

    #[test]
    fn taken_names_are_numbered_ignoring_case() {
        let mut taken = Taken::default();
        assert_eq!(taken.claim("a", "Note", ".md"), "a/Note.md");
        assert_eq!(taken.claim("a", "note", ".md"), "a/note 2.md");
    }

    #[test]
    fn attachments_never_become_markdown_or_forums() {
        assert_eq!(attachment("read.md"), ("read.md".into(), ".txt".into()));
        assert_eq!(attachment("a.b.pdf"), ("a.b".into(), ".pdf".into()));
        assert_eq!(attachment("notes"), ("notes".into(), "".into()));
    }

    #[test]
    fn links_are_relative() {
        assert_eq!(relative("a/b/p.md", "a/b/p.assets/i.png"), "p.assets/i.png");
        assert_eq!(relative("a/b/p.md", "a/c/q.md"), "../c/q.md");
        assert_eq!(encode("my page (2).md"), "my%20page%20%282%29.md");
    }
}
