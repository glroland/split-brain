//! What the API needs to know about a markdown body: its sections, and its
//! links to other documents. Pure text work, tested without a repository.
//!
//! Headings are ATX headings (`## Title`). Fenced code blocks and inline code
//! are skipped, so a heading or link inside code is never taken for one.

use std::collections::HashMap;

/// A section runs from its heading to the next heading of the same or a
/// higher level, so it includes its subsections.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub level: usize,
    pub heading: String,
    /// Heading names from the top, joined by `/`. A `/` inside a heading
    /// becomes `-`, and the second and later headings with the same name under
    /// one parent get `[2]`, `[3]`, and so on.
    pub path: String,
    /// Byte range of the section in the body, heading line included.
    pub start: usize,
    pub end: usize,
}

/// Lines of a body with their byte offsets, and whether each is inside a
/// fenced code block (the fence lines themselves count as inside).
fn lines(body: &str) -> Vec<(usize, &str, bool)> {
    let mut fence: Option<char> = None;
    let mut found = Vec::new();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"]
            .iter()
            .find(|marker| trimmed.starts_with(**marker))
            .and_then(|marker| marker.chars().next());
        let inside = match (fence, marker) {
            (None, Some(marker)) => {
                fence = Some(marker);
                true
            }
            (Some(open), Some(marker)) if open == marker => {
                fence = None;
                true
            }
            (Some(_), _) => true,
            (None, None) => false,
        };
        found.push((offset, line, inside));
        offset += line.len();
    }
    found
}

fn heading(line: &str) -> Option<(usize, String)> {
    let line = line.trim_end_matches(['\n', '\r']);
    let spaces = line.len() - line.trim_start_matches(' ').len();
    if spaces > 3 {
        return None;
    }
    let rest = &line[spaces..];
    let level = rest.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let text = &rest[level..];
    if !text.is_empty() && !text.starts_with(' ') && !text.starts_with('\t') {
        return None;
    }
    let text = text.trim();
    // A closing run of `#`, as in `## Title ##`.
    let without_closing = text.trim_end_matches('#');
    let text = if without_closing.len() < text.len()
        && (without_closing.is_empty() || without_closing.ends_with(' '))
    {
        without_closing.trim()
    } else {
        text
    };
    Some((level, text.to_string()))
}

pub fn sections(body: &str) -> Vec<Section> {
    let headings: Vec<(usize, usize, String)> = lines(body)
        .into_iter()
        .filter(|(_, _, inside)| !inside)
        .filter_map(|(start, line, _)| heading(line).map(|(level, text)| (start, level, text)))
        .collect();

    let mut found = Vec::new();
    let mut parents: Vec<(usize, String)> = Vec::new();
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    for (index, (start, level, text)) in headings.iter().enumerate() {
        while parents.last().is_some_and(|(above, _)| above >= level) {
            parents.pop();
        }
        let parent = parents
            .iter()
            .map(|(_, segment)| segment.as_str())
            .collect::<Vec<_>>()
            .join("/");
        let name = match text.replace('/', "-").trim() {
            "" => "untitled".to_string(),
            name => name.to_string(),
        };
        let count = seen.entry((parent.clone(), name.clone())).or_insert(0);
        *count += 1;
        let segment = if *count == 1 {
            name
        } else {
            format!("{name}[{count}]")
        };
        let path = if parent.is_empty() {
            segment.clone()
        } else {
            format!("{parent}/{segment}")
        };
        parents.push((*level, segment));
        let end = headings[index + 1..]
            .iter()
            .find(|(_, next, _)| next <= level)
            .map_or(body.len(), |(next_start, _, _)| *next_start);
        found.push(Section {
            level: *level,
            heading: text.clone(),
            path,
            start: *start,
            end,
        });
    }
    found
}

pub fn find_section(body: &str, path: &str) -> Option<Section> {
    sections(body)
        .into_iter()
        .find(|section| section.path == path)
}

/// The body with one section swapped for `content` (which should carry its own
/// heading line). Empty content removes the section.
pub fn replace_section(body: &str, path: &str, content: &str) -> Option<String> {
    let section = find_section(body, path)?;
    let mut replacement = content.to_string();
    if !replacement.is_empty() && !replacement.ends_with('\n') {
        replacement.push('\n');
    }
    Some(format!(
        "{}{replacement}{}",
        &body[..section.start],
        &body[section.end..]
    ))
}

// ----- links -----

/// A link `[text](target)` or an image `![alt](target)`, with the byte range
/// of the target in the body.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub start: usize,
    pub end: usize,
    pub target: String,
    /// An embedded image or file rather than a link to a page.
    pub image: bool,
}

impl Link {
    /// The domain path this points at, if it is a relative path that stays
    /// inside the domain. A link, like an image, may lead to a document of
    /// any type.
    pub fn resolve(&self, source: &str) -> Option<String> {
        resolve_path(source, &self.target)
    }
}

/// Blanks out inline code, keeping every byte offset.
fn mask_code(line: &[u8]) -> Vec<u8> {
    let mut masked = line.to_vec();
    let mut i = 0;
    while i < line.len() {
        if line[i] != b'`' {
            i += 1;
            continue;
        }
        let run = line[i..].iter().take_while(|b| **b == b'`').count();
        let mut j = i + run;
        let mut close = None;
        while j < line.len() {
            if line[j] == b'`' {
                let length = line[j..].iter().take_while(|b| **b == b'`').count();
                if length == run {
                    close = Some(j + length);
                    break;
                }
                j += length;
            } else {
                j += 1;
            }
        }
        match close {
            Some(end) => {
                masked[i..end].fill(b' ');
                i = end;
            }
            None => i += run,
        }
    }
    masked
}

pub fn links(body: &str) -> Vec<Link> {
    let mut found = Vec::new();
    for (offset, line, inside) in lines(body) {
        if inside {
            continue;
        }
        let masked = mask_code(line.as_bytes());
        let mut from = 0;
        while let Some(found_at) = masked[from..].windows(2).position(|pair| pair == b"](") {
            let close = from + found_at;
            from = close + 2;
            let Some(open) = masked[..close].iter().rposition(|b| *b == b'[') else {
                continue;
            };
            let image = open > 0 && masked[open - 1] == b'!';
            let (start, end) = if masked.get(from) == Some(&b'<') {
                match masked[from + 1..].iter().position(|b| *b == b'>') {
                    Some(length) => (from + 1, from + 1 + length),
                    None => continue,
                }
            } else {
                let mut depth = 0usize;
                let mut end = None;
                for (at, byte) in masked.iter().enumerate().skip(from) {
                    match byte {
                        b'(' => depth += 1,
                        b')' if depth == 0 => {
                            end = Some(at);
                            break;
                        }
                        b')' => depth -= 1,
                        b' ' | b'\t' | b'\r' | b'\n' => {
                            end = Some(at);
                            break;
                        }
                        _ => {}
                    }
                }
                match end {
                    Some(end) => (from, end),
                    None => continue,
                }
            };
            if start < end {
                found.push(Link {
                    start: offset + start,
                    end: offset + end,
                    target: line[start..end].to_string(),
                    image,
                });
            }
            from = end;
        }
    }
    found
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| (*b as char).to_digit(16))
                .map(|d| d as u8)
        };
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2))
        {
            out.push(high * 16 + low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode(segment: &str) -> String {
    let mut out = String::new();
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || byte >= 0x80 || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Where a target's path ends and its `#fragment` or `?query` begins.
fn split_suffix(target: &str) -> (&str, &str) {
    let at = target.find(['#', '?']).unwrap_or(target.len());
    target.split_at(at)
}

fn has_scheme(path: &str) -> bool {
    path.split_once(':').is_some_and(|(scheme, _)| {
        scheme
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

/// The domain path a relative target points at, of any type, if it stays
/// inside the domain.
pub fn resolve_path(source: &str, target: &str) -> Option<String> {
    let (path, _) = split_suffix(target);
    if path.is_empty() || path.starts_with('/') || has_scheme(path) {
        return None;
    }
    let path = decode(path);
    let mut parts: Vec<&str> = source.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    let resolved = parts.join("/");
    (!resolved.is_empty()).then_some(resolved)
}

/// The link text that leads from one file to another.
pub fn relative(from: &str, to: &str) -> String {
    let mut from_dir: Vec<&str> = from.split('/').collect();
    from_dir.pop();
    let to_parts: Vec<&str> = to.split('/').collect();
    let (to_dir, to_name) = to_parts.split_at(to_parts.len() - 1);
    let common = from_dir
        .iter()
        .zip(to_dir)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = vec!["..".to_string(); from_dir.len() - common];
    parts.extend(to_dir[common..].iter().map(|part| encode(part)));
    parts.extend(to_name.iter().map(|part| encode(part)));
    parts.join("/")
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Rewrites links after a move. `source` is the document the body belongs to,
/// before and after it moved (the same for a document that did not move), and
/// `moved` is a document that moved from the first path to the second. A link
/// is rewritten only when it must change; the rest of the text is untouched.
/// Returns the new body and how many links changed.
pub fn rewrite_links(
    body: &str,
    source: (&str, &str),
    moved: (&str, &str),
) -> Option<(String, usize)> {
    let (old_source, new_source) = source;
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    let mut count = 0;
    for link in links(body) {
        let Some(resolved) = link.resolve(old_source) else {
            continue;
        };
        let target = if resolved == moved.0 {
            moved.1
        } else {
            &resolved
        };
        if target == resolved && folder(old_source) == folder(new_source) {
            continue;
        }
        let (_, suffix) = split_suffix(&link.target);
        out.push_str(&body[last..link.start]);
        out.push_str(&relative(new_source, target));
        out.push_str(suffix);
        last = link.end;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    out.push_str(&body[last..]);
    Some((out, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "Intro text\n\n# Plan\nplan text\n## Steps\nstep text\n```\n# not a heading\n```\n## Notes\nfirst\n## Notes\nsecond\n### Deep\nx\n# Other\nlast\n";

    fn paths(body: &str) -> Vec<String> {
        sections(body).into_iter().map(|s| s.path).collect()
    }

    #[test]
    fn sections_are_addressed_by_heading_path_with_numbers_for_repeats() {
        assert_eq!(
            paths(BODY),
            [
                "Plan",
                "Plan/Steps",
                "Plan/Notes",
                "Plan/Notes[2]",
                "Plan/Notes[2]/Deep",
                "Other"
            ]
        );
        assert_eq!(paths("# A/B\n## c\n"), ["A-B", "A-B/c"]);
        assert_eq!(paths("#\ntext\n"), ["untitled"]);
        // Not headings: no space, too many, indented too far, or in code.
        assert!(paths("#nope\n####### seven\n    # code\n~~~\n# x\n~~~\n").is_empty());
        assert_eq!(paths("## Title ##\n"), ["Title"]);
        assert_eq!(paths("# C#\n"), ["C#"]);
    }

    #[test]
    fn a_section_runs_to_the_next_heading_of_the_same_or_higher_level() {
        let plan = find_section(BODY, "Plan").unwrap();
        assert_eq!(plan.level, 1);
        assert!(BODY[plan.start..plan.end].starts_with("# Plan\n"));
        assert!(BODY[plan.start..plan.end].ends_with("x\n"));
        let notes = find_section(BODY, "Plan/Notes").unwrap();
        assert_eq!(&BODY[notes.start..notes.end], "## Notes\nfirst\n");
        let second = find_section(BODY, "Plan/Notes[2]").unwrap();
        assert!(BODY[second.start..second.end].contains("### Deep"));
        let last = find_section(BODY, "Other").unwrap();
        assert_eq!(last.end, BODY.len());
        assert!(find_section(BODY, "Missing").is_none());
    }

    #[test]
    fn replacing_a_section_leaves_the_rest_alone() {
        let changed = replace_section(BODY, "Plan/Notes", "## Notes\nrewritten").unwrap();
        assert!(changed.contains("## Notes\nrewritten\n## Notes\nsecond\n"));
        assert!(changed.starts_with("Intro text\n\n# Plan\nplan text\n## Steps\n"));
        assert!(changed.ends_with("# Other\nlast\n"));
        let removed = replace_section(BODY, "Other", "").unwrap();
        assert!(!removed.contains("Other") && removed.ends_with("x\n"));
        assert!(replace_section(BODY, "Nope", "x").is_none());
    }

    fn targets(body: &str) -> Vec<String> {
        links(body).into_iter().map(|l| l.target).collect()
    }

    #[test]
    fn links_are_found_outside_code() {
        let body = "See [a](a.md) and [b](../b.md#top), ![pic](p.png)\n\
                    `[code](c.md)` and ``x ` [d](d.md)`` and [e](<my file.md>)\n\
                    ```\n[f](f.md)\n```\n\
                    [g](https://example.com/x.md) [h](dir/(x).md) [i](a.md \"title\")\n";
        assert_eq!(
            targets(body),
            [
                "a.md",
                "../b.md#top",
                "p.png",
                "my file.md",
                "https://example.com/x.md",
                "dir/(x).md",
                "a.md"
            ]
        );
        let all = links(body);
        assert_eq!(&body[all[0].start..all[0].end], "a.md");
        assert_eq!(
            all.iter().map(|link| link.image).collect::<Vec<_>>(),
            [false, false, true, false, false, false, false]
        );
    }

    #[test]
    fn an_image_or_a_link_may_point_at_a_document_of_any_type() {
        let body = "![plan](img/plan.png) [pic](img/plan.png) [doc](files/a.pdf) ![web](https://x.example/a.png) ![up](../../out.png)\n";
        let found: Vec<Option<String>> = links(body)
            .iter()
            .map(|link| link.resolve("notes/a.md"))
            .collect();
        assert_eq!(
            found,
            [
                Some("notes/img/plan.png".to_string()),
                Some("notes/img/plan.png".to_string()),
                Some("notes/files/a.pdf".to_string()),
                None,
                None
            ]
        );
    }

    #[test]
    fn a_move_rewrites_the_images_it_breaks_and_the_images_of_a_moved_page() {
        let body = "![plan](old/plan.png \"Plan\") text ![other](o.png)\n";
        let (rewritten, count) =
            rewrite_links(body, ("a.md", "a.md"), ("old/plan.png", "new/plan.png")).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            rewritten,
            "![plan](new/plan.png \"Plan\") text ![other](o.png)\n"
        );
        let (rewritten, count) = rewrite_links(
            "![x](pic.png) [y](b.md)\n",
            ("one/a.md", "two/a.md"),
            ("one/a.md", "two/a.md"),
        )
        .unwrap();
        assert_eq!(count, 2);
        assert_eq!(rewritten, "![x](../one/pic.png) [y](../one/b.md)\n");
    }

    #[test]
    fn targets_resolve_to_paths_inside_the_domain() {
        assert_eq!(
            resolve_path("notes/a.md", "b.md").as_deref(),
            Some("notes/b.md")
        );
        assert_eq!(
            resolve_path("notes/a.md", "../c.md#x").as_deref(),
            Some("c.md")
        );
        assert_eq!(
            resolve_path("a.md", "my%20dir/b.md").as_deref(),
            Some("my dir/b.md")
        );
        assert_eq!(
            resolve_path("a.md", "./x/./y.MD").as_deref(),
            Some("x/y.MD")
        );
        for none in [
            "../out.md",
            "/abs.md",
            "https://example.com/a.md",
            "mailto:x@example.com",
            "#top",
            "",
        ] {
            assert_eq!(resolve_path("a.md", none), None, "{none}");
        }
        assert_eq!(
            resolve_path("a.md", "image.png").as_deref(),
            Some("image.png")
        );
    }

    #[test]
    fn relative_links_climb_and_descend() {
        assert_eq!(relative("a.md", "b.md"), "b.md");
        assert_eq!(relative("a.md", "x/y/b.md"), "x/y/b.md");
        assert_eq!(relative("x/a.md", "b.md"), "../b.md");
        assert_eq!(relative("x/y/a.md", "x/z/b.md"), "../z/b.md");
        assert_eq!(
            relative("a.md", "my dir/b (1).md"),
            "my%20dir/b%20%281%29.md"
        );
        let from = "p/q/a.md";
        let to = "r s/b.md";
        assert_eq!(resolve_path(from, &relative(from, to)).as_deref(), Some(to));
    }

    #[test]
    fn a_move_rewrites_only_the_links_it_breaks() {
        let body =
            "[moved](old/doc.md#part) [other](other.md) [web](https://x.example/old/doc.md)\n";
        let (rewritten, count) =
            rewrite_links(body, ("a.md", "a.md"), ("old/doc.md", "new/place/doc.md")).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            rewritten,
            "[moved](new/place/doc.md#part) [other](other.md) [web](https://x.example/old/doc.md)\n"
        );
        assert!(rewrite_links("[x](other.md)\n", ("a.md", "a.md"), ("old.md", "new.md")).is_none());
    }

    #[test]
    fn a_document_that_moves_keeps_pointing_at_the_same_targets() {
        let body = "[sibling](b.md) [up](../c.md) [self](a.md) [web](https://x.example)\n";
        let (rewritten, count) = rewrite_links(
            body,
            ("one/a.md", "one/two/a.md"),
            ("one/a.md", "one/two/a.md"),
        )
        .unwrap();
        assert_eq!(count, 3);
        assert_eq!(
            rewritten,
            "[sibling](../b.md) [up](../../c.md) [self](a.md) [web](https://x.example)\n"
        );
    }
}
