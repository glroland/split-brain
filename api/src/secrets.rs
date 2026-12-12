//! Spotting text that looks like a password or a key, so a save can warn
//! first (F50).
//!
//! This is a warning, not a guarantee: it knows the shapes of common keys and
//! the look of `password = value`, and it errs towards warning. It never
//! returns the text it matched, only what kind of secret it looks like and on
//! which line, so a warning cannot leak what it warns about.

use std::collections::HashSet;

use serde::Serialize;

/// At most this many findings are reported.
const MAX_FINDINGS: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub kind: &'static str,
    /// Counted from 1.
    pub line: usize,
}

struct Hit {
    kind: &'static str,
    line: usize,
    /// What matched, to tell a secret already in the text from a new one.
    text: String,
}

/// Names that, followed by `=` or `:` and a value, look like a credential.
const NAMES: [&str; 11] = [
    "password",
    "passwd",
    "passphrase",
    "secret",
    "api_key",
    "apikey",
    "api-key",
    "token",
    "private_key",
    "access_key",
    "auth_key",
];

/// Values that stand for a secret rather than being one.
const PLACEHOLDERS: [&str; 10] = [
    "example",
    "placeholder",
    "changeme",
    "your",
    "xxxx",
    "****",
    "....",
    "redacted",
    "dummy",
    "sample",
];

fn is_placeholder(value: &str) -> bool {
    let lower = value.to_lowercase();
    value.starts_with(['<', '{', '$', '%', '[', '('])
        || PLACEHOLDERS.iter().any(|p| lower.contains(p))
}

fn token_kind(token: &str) -> Option<&'static str> {
    let upper_alnum = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    if token.len() == 20
        && (token.starts_with("AKIA") || token.starts_with("ASIA"))
        && upper_alnum(token)
    {
        return Some("AWS access key ID");
    }
    if token.len() >= 40
        && (["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"]
            .iter()
            .any(|prefix| token.starts_with(prefix)))
    {
        return Some("GitHub token");
    }
    if token.starts_with("glpat-") && token.len() >= 26 {
        return Some("GitLab token");
    }
    if token.len() >= 15
        && token.starts_with("xox")
        && token
            .as_bytes()
            .get(3)
            .is_some_and(|c| b"bparsc".contains(c))
        && token.as_bytes().get(4) == Some(&b'-')
    {
        return Some("Slack token");
    }
    if token.starts_with("sk-") && token.len() >= 23 {
        return Some("API key");
    }
    if token.starts_with("AIza") && token.len() == 39 {
        return Some("Google API key");
    }
    if token.starts_with("npm_") && token.len() == 40 {
        return Some("npm token");
    }
    if token.starts_with("eyJ") && token.len() >= 40 {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() == 3 && parts.iter().all(|part| part.len() >= 4) {
            return Some("JSON web token");
        }
    }
    None
}

/// The value after `name =` or `name:` on a line, if it looks like a secret.
fn assigned(line: &str, lower: &str) -> Option<String> {
    for name in NAMES {
        let mut from = 0;
        while let Some(found) = lower[from..].find(name) {
            let start = from + found;
            let end = start + name.len();
            from = end;
            if lower[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphabetic())
            {
                continue;
            }
            let rest = line[end..].trim_start_matches(['"', '\'', '`', '*', ' ', '\t']);
            let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
                continue;
            };
            let rest = rest.trim_start_matches([':', '=', ' ', '\t', '"', '\'', '`', '*']);
            let value: String = rest
                .chars()
                .take_while(|c| {
                    !c.is_whitespace() && !matches!(c, '"' | '\'' | '`' | ',' | ';' | '*')
                })
                .collect();
            if value.chars().count() >= 8 && !is_placeholder(&value) {
                return Some(value);
            }
        }
    }
    None
}

/// A password inside a web address, as in `https://user:secret@host/`.
fn address_password(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        rest = &rest[at + 3..];
        let authority: &str = rest
            .split(|c: char| {
                c == '/'
                    || c == '?'
                    || c == '#'
                    || c.is_whitespace()
                    || matches!(c, ')' | '"' | '\'' | '>')
            })
            .next()
            .unwrap_or("");
        if let Some((userinfo, _)) = authority.rsplit_once('@')
            && let Some((user, password)) = userinfo.split_once(':')
            && !user.is_empty()
            && !password.is_empty()
            && !is_placeholder(password)
        {
            return Some(userinfo.to_string());
        }
    }
    None
}

fn scan(text: &str) -> Vec<Hit> {
    let lines: Vec<&str> = text.lines().collect();
    let mut hits = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY-----") {
            // The lines after the header tell one key from another.
            let body = lines[index..lines.len().min(index + 4)].join("\n");
            hits.push(Hit {
                kind: "private key",
                line: number,
                text: body,
            });
        }
        for token in line.split(|c: char| !(c.is_ascii_alphanumeric() || "_-.+/=".contains(c))) {
            if let Some(kind) = token_kind(token) {
                hits.push(Hit {
                    kind,
                    line: number,
                    text: token.to_string(),
                });
            }
        }
        if let Some(text) = address_password(line) {
            hits.push(Hit {
                kind: "password in a web address",
                line: number,
                text,
            });
        }
        if let Some(text) = assigned(line, &line.to_lowercase()) {
            hits.push(Hit {
                kind: "password or key",
                line: number,
                text,
            });
        }
    }
    hits
}

/// What in `new` looks like a secret that `old` did not already hold, so a
/// document that already holds one can still be edited and saved.
pub fn new_findings(old: &str, new: &str) -> Vec<Finding> {
    let known: HashSet<(&'static str, String)> = scan(old)
        .into_iter()
        .map(|hit| (hit.kind, hit.text))
        .collect();
    let mut found: Vec<Finding> = Vec::new();
    for hit in scan(new) {
        if known.contains(&(hit.kind, hit.text)) {
            continue;
        }
        let finding = Finding {
            kind: hit.kind,
            line: hit.line,
        };
        if !found.contains(&finding) {
            found.push(finding);
        }
        if found.len() == MAX_FINDINGS {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<&'static str> {
        new_findings("", text).into_iter().map(|f| f.kind).collect()
    }

    #[test]
    fn common_keys_are_recognised_by_their_shape() {
        assert_eq!(kinds("id: AKIAIOSFODNN7EXAMPLF"), ["AWS access key ID"]);
        assert_eq!(
            kinds("use ghp_abcdefghijklmnopqrstuvwxyz0123456789 here"),
            ["GitHub token"]
        );
        assert_eq!(kinds("xoxb-123456789012-abcdefghij"), ["Slack token"]);
        assert_eq!(
            kinds("key sk-ant-api03-abcdefghijklmnopqrstuv"),
            ["API key"]
        );
        assert_eq!(
            kinds("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r"),
            ["JSON web token"]
        );
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----";
        assert_eq!(kinds(pem), ["private key"]);
    }

    #[test]
    fn assignments_and_addresses_with_secrets_are_found() {
        for text in [
            "password = hunter2hunter2",
            "DB_PASSWORD=s3cr3t-value",
            "\"api_key\": \"abcd1234efgh5678\"",
            "**Password:** correct-horse-battery",
            "token: 9f8e7d6c5b4a3210",
        ] {
            assert_eq!(kinds(text), ["password or key"], "{text}");
        }
        assert_eq!(
            kinds("postgres://app:s3cr3tpass@db.local/main"),
            ["password in a web address"]
        );
    }

    #[test]
    fn ordinary_text_and_placeholders_are_left_alone() {
        for text in [
            "Reset your password from the settings page.",
            "password: <your password>",
            "password = ${PASSWORD}",
            "token: example-token-value",
            "secret = short",
            "https://example.com/a/b?token=1",
            "postgres://app@db.local/main",
            "A mypassword: variable name inside a word",
            "# Notes\n\nWe talked about keys and tokens.",
        ] {
            assert!(kinds(text).is_empty(), "{text}: {:?}", kinds(text));
        }
    }

    #[test]
    fn only_what_is_new_counts_and_the_text_is_never_returned() {
        let old = "line one\npassword = hunter2hunter2\n";
        assert!(new_findings(old, "intro\nline one\npassword = hunter2hunter2\n").is_empty());
        let found = new_findings(
            old,
            "line one\npassword = hunter2hunter2\napi_key = abcdefgh12345678\n",
        );
        assert_eq!(
            found,
            [Finding {
                kind: "password or key",
                line: 3
            }]
        );
        assert!(!format!("{found:?}").contains("abcdefgh"));
        assert_eq!(
            new_findings("", &"token: 9f8e7d6c5b4a3210\n".repeat(30)).len(),
            MAX_FINDINGS
        );
    }
}
