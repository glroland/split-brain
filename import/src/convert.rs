//! A OneNote page's HTML as markdown, by fixed rules.

use std::collections::BTreeMap;

use ego_tree::NodeRef;
use scraper::{ElementRef, Html, Node, Selector};

/// An image or attached file that the page refers to.
#[derive(Debug, PartialEq, Eq)]
pub struct Resource {
    pub url: String,
    /// The attachment's name. Empty for an image.
    pub name: String,
    pub media_type: String,
    /// Stands for the link's target in the markdown until the file is saved.
    pub placeholder: String,
}

#[derive(Debug, Default)]
pub struct Page {
    pub markdown: String,
    pub resources: Vec<Resource>,
    /// OneNote tags that markdown has no form for, and how often each came.
    pub dropped_tags: BTreeMap<String, usize>,
    /// OneNote leaves a comment where it cannot give ink.
    pub ink: bool,
}

pub fn convert(html: &str) -> Page {
    let document = Html::parse_document(html);
    let mut converter = Converter::default();
    converter.page.ink = html.contains("InkNode");
    let body = Selector::parse("body").expect("a fixed selector");
    if let Some(body) = document.select(&body).next() {
        // Boxes placed freely on the page are read top to bottom, then left
        // to right. Whatever is not placed stays where it was, at the end.
        let mut children: Vec<_> = body.children().collect();
        children.sort_by_key(|child| {
            ElementRef::wrap(*child)
                .and_then(position)
                .unwrap_or((i64::MAX, i64::MAX))
        });
        let mut blocks = Vec::new();
        let mut inline = String::new();
        for child in children {
            converter.node(child, &mut blocks, &mut inline, Style::default());
        }
        flush(&mut blocks, &mut inline);
        converter.page.markdown = blocks.join("\n\n");
    }
    if !converter.page.markdown.is_empty() {
        converter.page.markdown.push('\n');
    }
    converter.page
}

fn style<'a>(element: ElementRef<'a>, property: &str) -> Option<&'a str> {
    element
        .value()
        .attr("style")?
        .split(';')
        .filter_map(|rule| rule.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(property))
        .map(|(_, value)| value.trim())
}

fn position(element: ElementRef<'_>) -> Option<(i64, i64)> {
    if style(element, "position") != Some("absolute") {
        return None;
    }
    let pixels = |property| {
        style(element, property)
            .and_then(|v| v.trim_end_matches("px").parse::<f64>().ok())
            .unwrap_or(0.0) as i64
    };
    Some((pixels("top"), pixels("left")))
}

/// What the surrounding elements already mark, so it is not marked twice.
#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
}

#[derive(Default)]
struct Converter {
    page: Page,
}

fn flush(blocks: &mut Vec<String>, inline: &mut String) {
    let text = inline.trim_matches([' ', '\n', '\\']);
    if !text.is_empty() {
        blocks.push(escape_starts(text));
    }
    inline.clear();
}

/// Escapes what would make a line a heading, quote or list.
fn escape_starts(text: &str) -> String {
    text.lines()
        .map(|line| {
            let line = line.trim_start();
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            if line.starts_with(['#', '>', '-', '+', '=']) {
                format!("\\{line}")
            } else if digits > 0 && line[digits..].starts_with(['.', ')']) {
                format!("{}\\{}", &line[..digits], &line[digits..])
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        // An underscore inside a word means nothing to markdown, and leaving
        // it lets the secret check see names and keys as they were.
        let inside_word = c == '_'
            && i > 0
            && chars[i - 1].is_alphanumeric()
            && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric());
        if matches!(c, '\\' | '`' | '*' | '[' | ']' | '<' | '~' | '|') || (c == '_' && !inside_word)
        {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A link's address, safe to put between brackets. Scripts are dropped.
fn address(href: &str) -> Option<String> {
    let href = href.trim();
    let lower = href.to_ascii_lowercase();
    if href.is_empty() || lower.starts_with("javascript:") || lower.starts_with("data:") {
        return None;
    }
    Some(
        href.replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29"),
    )
}

fn append_text(inline: &mut String, text: &str) {
    let mut collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.starts_with(char::is_whitespace) && !inline.ends_with([' ', '\n']) {
        collapsed.insert(0, ' ');
    }
    if text.ends_with(char::is_whitespace) && !collapsed.ends_with(' ') {
        collapsed.push(' ');
    }
    inline.push_str(&escape(&collapsed));
}

/// Wraps in a marker, keeping the spaces at each end outside it.
fn mark(text: &str, marker: &str) -> String {
    let inner = text.trim();
    if inner.is_empty() {
        return text.to_string();
    }
    let start = &text[..text.len() - text.trim_start().len()];
    let end = &text[text.trim_end().len()..];
    format!("{start}{marker}{inner}{marker}{end}")
}

impl Converter {
    fn resource(&mut self, url: &str, name: &str, media_type: &str) -> String {
        let placeholder = format!("split-brain-resource-{}", self.page.resources.len());
        self.page.resources.push(Resource {
            url: url.into(),
            name: name.into(),
            media_type: media_type.into(),
            placeholder: placeholder.clone(),
        });
        placeholder
    }

    /// `- [ ]` for a to-do, and a count of the tags that are lost.
    fn task(&mut self, element: ElementRef<'_>) -> Option<&'static str> {
        let mut task = None;
        for tag in element.value().attr("data-tag").unwrap_or("").split(',') {
            match tag.trim() {
                "" => {}
                "to-do" => task = Some("[ ] "),
                "to-do:completed" => task = Some("[x] "),
                other => *self.page.dropped_tags.entry(other.into()).or_default() += 1,
            }
        }
        task
    }

    fn inline_of(&mut self, element: ElementRef<'_>, style: Style) -> (Vec<String>, String) {
        let mut blocks = Vec::new();
        let mut inline = String::new();
        for child in element.children() {
            self.node(child, &mut blocks, &mut inline, style);
        }
        (blocks, inline)
    }

    /// Everything inside an element, as blocks.
    fn blocks_of(&mut self, element: ElementRef<'_>, style: Style) -> Vec<String> {
        let (mut blocks, mut inline) = self.inline_of(element, style);
        flush(&mut blocks, &mut inline);
        blocks
    }

    /// Everything inside an element, on one line.
    fn line_of(&mut self, element: ElementRef<'_>, style: Style) -> String {
        self.blocks_of(element, style)
            .join("; ")
            .replace("\\\n", " ")
            .replace('\n', " ")
    }

    fn node<'a>(
        &mut self,
        node: NodeRef<'a, Node>,
        blocks: &mut Vec<String>,
        inline: &mut String,
        mut styled: Style,
    ) {
        if let Node::Text(text) = node.value() {
            append_text(inline, text);
            return;
        }
        let Some(element) = ElementRef::wrap(node) else {
            return;
        };
        let name = element.value().name();
        match name {
            "script" | "style" | "head" | "title" => {}
            "br" => inline.push_str("\\\n"),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.task(element);
                flush(blocks, inline);
                let level = usize::from(name.as_bytes()[1] - b'0');
                let text = self.line_of(element, styled);
                if !text.is_empty() {
                    blocks.push(format!("{} {text}", "#".repeat(level)));
                }
            }
            "p" | "div" | "blockquote" => {
                flush(blocks, inline);
                let task = self.task(element);
                self.mark_style(element, &mut styled);
                let (mut inner, mut text) = self.inline_of(element, Style::default());
                if styled.strike {
                    text = mark(&text, "~~");
                }
                if styled.italic {
                    text = mark(&text, "*");
                }
                if styled.bold {
                    text = mark(&text, "**");
                }
                flush(&mut inner, &mut text);
                if let (Some(task), Some(first)) = (task, inner.first_mut()) {
                    *first = format!("- {task}{first}");
                }
                if name == "blockquote" {
                    let quoted = inner.join("\n\n");
                    inner = vec![
                        quoted
                            .lines()
                            .map(|l| format!("> {l}"))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ];
                }
                blocks.append(&mut inner);
            }
            "pre" => {
                flush(blocks, inline);
                let code: String = element.text().collect();
                let mut fence = "```".to_string();
                while code.contains(&fence) {
                    fence.push('`');
                }
                blocks.push(format!("{fence}\n{}\n{fence}", code.trim_end()));
            }
            "ul" | "ol" => {
                flush(blocks, inline);
                let list = self.list(element, name == "ol", styled);
                if !list.is_empty() {
                    blocks.push(list);
                }
            }
            "table" => {
                flush(blocks, inline);
                let table = self.table(element, styled);
                if !table.is_empty() {
                    blocks.push(table);
                }
            }
            "a" => {
                let text = self.line_of(element, styled);
                match element.value().attr("href").and_then(address) {
                    Some(href) => {
                        let text = if text.is_empty() { &href } else { &text };
                        inline.push_str(&format!("[{text}]({href})"));
                    }
                    None => inline.push_str(&text),
                }
            }
            "img" => {
                self.task(element);
                let at = |a| element.value().attr(a);
                let url = at("data-fullres-src").or_else(|| at("src"));
                let media = at("data-fullres-src-type").or_else(|| at("data-src-type"));
                if let Some(url) = url {
                    let alt = escape(&at("alt").unwrap_or("").replace(['\n', '\r'], " "));
                    let target = self.resource(url, "", media.unwrap_or(""));
                    inline.push_str(&format!("![{alt}]({target})"));
                }
            }
            "object" => {
                let at = |a| element.value().attr(a);
                if let (Some(url), Some(file)) = (at("data"), at("data-attachment")) {
                    flush(blocks, inline);
                    let target = self.resource(url, file, at("type").unwrap_or(""));
                    blocks.push(format!("[{}]({target})", escape(file)));
                }
            }
            _ => {
                let before = styled;
                self.mark_style(element, &mut styled);
                let start = inline.len();
                for child in element.children() {
                    self.node(child, blocks, inline, styled);
                }
                // Mark only the text this element added, and only if the
                // surrounding text is not marked so already.
                if start <= inline.len() {
                    let mut added = inline.split_off(start);
                    if styled.strike && !before.strike {
                        added = mark(&added, "~~");
                    }
                    if styled.italic && !before.italic {
                        added = mark(&added, "*");
                    }
                    if styled.bold && !before.bold {
                        added = mark(&added, "**");
                    }
                    inline.push_str(&added);
                }
            }
        }
    }

    fn mark_style(&mut self, element: ElementRef<'_>, styled: &mut Style) {
        let name = element.value().name();
        styled.bold |= matches!(name, "b" | "strong")
            || style(element, "font-weight").is_some_and(|w| w.starts_with("bold"));
        styled.italic |=
            matches!(name, "i" | "em") || style(element, "font-style") == Some("italic");
        styled.strike |= matches!(name, "s" | "del" | "strike")
            || style(element, "text-decoration").is_some_and(|d| d.contains("line-through"));
    }

    fn list(&mut self, list: ElementRef<'_>, ordered: bool, styled: Style) -> String {
        let mut items = Vec::new();
        for child in list.children().filter_map(ElementRef::wrap) {
            let name = child.value().name();
            // A list inside a list, without an item between, belongs to the
            // item before it.
            if name == "ul" || name == "ol" {
                let nested = self.list(child, name == "ol", styled);
                if !nested.is_empty() {
                    items.push(indent(&nested, "  "));
                }
                continue;
            }
            let task = self.task(child).or_else(|| {
                // OneNote puts the tag on the paragraph inside the item.
                child
                    .children()
                    .filter_map(ElementRef::wrap)
                    .find_map(|inner| match inner.value().attr("data-tag") {
                        Some("to-do") => Some("[ ] "),
                        Some("to-do:completed") => Some("[x] "),
                        _ => None,
                    })
            });
            let text = self.blocks_of(child, styled).join("\n");
            let text = match text.strip_prefix("- [ ] ") {
                Some(rest) => rest.to_string(),
                None => text.strip_prefix("- [x] ").unwrap_or(&text).to_string(),
            };
            let marker = if ordered {
                format!("{}. ", items.len() + 1)
            } else {
                "- ".to_string()
            };
            let body = format!("{}{text}", task.unwrap_or(""));
            let spaces = " ".repeat(marker.len());
            items.push(format!(
                "{marker}{}",
                indent(&body, &spaces).trim_start_matches(' ')
            ));
        }
        items.join("\n")
    }

    fn table(&mut self, table: ElementRef<'_>, styled: Style) -> String {
        // Rows of this table only, not of one nested in a cell.
        let mut rows = Vec::new();
        let mut waiting: Vec<_> = table.children().filter_map(ElementRef::wrap).collect();
        waiting.reverse();
        while let Some(element) = waiting.pop() {
            if element.value().name() == "tr" {
                let cells: Vec<String> = element
                    .children()
                    .filter_map(ElementRef::wrap)
                    .filter(|c| matches!(c.value().name(), "td" | "th"))
                    .map(|cell| self.cell(cell, styled))
                    .collect();
                rows.push(cells);
            } else {
                waiting.extend(
                    element
                        .children()
                        .filter_map(ElementRef::wrap)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev(),
                );
            }
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return String::new();
        }
        let line = |cells: &[String]| {
            let mut cells = cells.to_vec();
            cells.resize(width, String::new());
            format!("| {} |", cells.join(" | "))
        };
        // A markdown table needs a header row, so the first row is it.
        let mut lines = vec![line(&rows[0]), line(&vec!["---".to_string(); width])];
        lines.extend(rows[1..].iter().map(|row| line(row)));
        lines.join("\n")
    }

    fn cell(&mut self, cell: ElementRef<'_>, styled: Style) -> String {
        let nested = Selector::parse("table").expect("a fixed selector");
        if cell.select(&nested).next().is_some() {
            let text = cell.text().collect::<Vec<_>>().join(" ");
            return escape(&text.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        self.line_of(cell, styled)
    }
}

fn indent(text: &str, by: &str) -> String {
    text.lines()
        .map(|line| format!("{by}{line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markdown(body: &str) -> String {
        convert(&format!("<html><body>{body}</body></html>")).markdown
    }

    #[test]
    fn boxes_are_read_down_then_across() {
        let html = r#"
            <div style="position:absolute;left:400px;top:100px"><p>right</p></div>
            <div style="position:absolute;left:40px;top:300px"><p>below</p></div>
            <div style="position:absolute;left:40px;top:100px"><p>left</p></div>"#;
        assert_eq!(markdown(html), "left\n\nright\n\nbelow\n");
    }

    #[test]
    fn headings_styles_and_links() {
        let html = r#"<h2>Plan</h2><p>a <span style="font-weight:bold">bold </span>and
            <span style="font-style:italic">slanted</span> <a href="https://example.com/a b">link</a></p>"#;
        assert_eq!(
            markdown(html),
            "## Plan\n\na **bold** and *slanted* [link](https://example.com/a%20b)\n"
        );
    }

    #[test]
    fn lists_and_to_dos() {
        let html = r#"<p data-tag="to-do">buy</p><p data-tag="to-do:completed,important">sold</p>
            <ul><li>one<ul><li>inner</li></ul></li><li data-tag="to-do">two</li></ul>
            <ol><li>first</li><li>second</li></ol>"#;
        let page = convert(html);
        assert_eq!(
            page.markdown,
            "- [ ] buy\n\n- [x] sold\n\n- one\n  - inner\n- [ ] two\n\n1. first\n2. second\n"
        );
        assert_eq!(page.dropped_tags.get("important"), Some(&1));
    }

    #[test]
    fn tables() {
        let html = "<table><tr><td>A</td><td>B</td></tr><tr><td>1|2</td>\
                    <td><table><tr><td>in</td><td>side</td></tr></table></td></tr></table>";
        assert_eq!(
            markdown(html),
            "| A | B |\n| --- | --- |\n| 1\\|2 | in side |\n"
        );
    }

    #[test]
    fn text_is_not_read_as_markup() {
        assert_eq!(
            markdown("<p># no *stars* &lt;b&gt;</p><p>1. not a list</p><p>a_b_c</p>"),
            "\\# no \\*stars\\* \\<b>\n\n1\\. not a list\n\na_b_c\n"
        );
    }

    #[test]
    fn images_and_attachments_are_listed() {
        let html = r#"<img src="https://g/small" data-fullres-src="https://g/full"
                data-fullres-src-type="image/png" alt="plan"/>
            <object data="https://g/file" data-attachment="a.pdf" type="application/pdf"></object>
            <!-- InkNode is not supported -->"#;
        let page = convert(&format!("<html><body>{html}</body></html>"));
        assert_eq!(
            page.markdown,
            "![plan](split-brain-resource-0)\n\n[a.pdf](split-brain-resource-1)\n"
        );
        assert_eq!(page.resources[0].url, "https://g/full");
        assert_eq!(page.resources[1].name, "a.pdf");
        assert!(page.ink);
    }

    #[test]
    fn scripts_are_left_out() {
        assert_eq!(
            markdown(r#"<script>x()</script><p><a href="javascript:x()">go</a></p>"#),
            "go\n"
        );
    }
}
