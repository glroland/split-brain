//! Forums: short messages that people and agents exchange, kept in one
//! `.forum` file as JSON Lines, a message to a line, oldest first. Everything
//! here is pure, so it is tested without a repository.
//!
//! A message is never removed from the file. Deleting one adds a flag, and
//! everyone but a domain admin who asks for it sees `<deleted>` instead.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// What stands in for a deleted message's text, and for a deleted thread's topic.
pub const DELETED: &str = "<deleted>";

pub const MAX_TEXT: usize = 4000;
pub const MAX_TOPIC: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deleted {
    pub by: String,
    pub at: String,
}

/// One line of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    /// The one message this answers. Empty for the first message of a thread.
    pub parent: Option<String>,
    /// Only on the first message of a thread; a reply shows its thread's.
    pub topic: Option<String>,
    pub author: String,
    /// The app that posted for a person.
    pub via: Option<String>,
    pub at: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Deleted>,
}

/// What a caller is sent for one message. A deleted message carries nothing
/// but its place in the thread, unless the caller may see it.
#[derive(Serialize, Debug, PartialEq)]
pub struct MessageView {
    /// The line number, from 1, which pages are cut by.
    pub seq: usize,
    pub id: String,
    pub parent: Option<String>,
    pub topic: Option<String>,
    pub author: Option<String>,
    pub via: Option<String>,
    pub at: Option<String>,
    pub text: String,
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<String>,
}

impl Message {
    /// `reveal` is for a domain admin who asked to see deleted messages.
    pub fn view(&self, seq: usize, reveal: bool) -> MessageView {
        match (&self.deleted, reveal) {
            (Some(_), false) => MessageView {
                seq,
                id: self.id.clone(),
                parent: self.parent.clone(),
                topic: self.topic.as_ref().map(|_| DELETED.to_string()),
                author: None,
                via: None,
                at: None,
                text: DELETED.to_string(),
                deleted: true,
                deleted_by: None,
                deleted_at: None,
            },
            (deleted, _) => MessageView {
                seq,
                id: self.id.clone(),
                parent: self.parent.clone(),
                topic: self.topic.clone(),
                author: Some(self.author.clone()),
                via: self.via.clone(),
                at: Some(self.at.clone()),
                text: self.text.clone(),
                deleted: deleted.is_some(),
                deleted_by: deleted.as_ref().map(|d| d.by.clone()),
                deleted_at: deleted.as_ref().map(|d| d.at.clone()),
            },
        }
    }
}

/// The messages in a file. A line that is not a message is a stored file that
/// someone damaged, which is the server's problem and not the caller's.
pub fn parse(bytes: &[u8]) -> Result<Vec<Message>, ApiError> {
    let text = std::str::from_utf8(bytes).map_err(|_| unreadable("it is not UTF-8"))?;
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|err| unreadable(&err.to_string())))
        .collect()
}

fn unreadable(why: &str) -> ApiError {
    tracing::error!("a stored forum cannot be read: {why}");
    ApiError::Internal
}

/// The whole file, one line to a message.
pub fn render(messages: &[Message]) -> Vec<u8> {
    let mut out = String::new();
    for message in messages {
        // A message of strings always serialises.
        out.push_str(&serde_json::to_string(message).unwrap_or_default());
        out.push('\n');
    }
    out.into_bytes()
}

/// What search holds for a forum: the topics and the text of the messages that
/// are not deleted. A damaged line is skipped rather than stopping the index.
pub fn search_text(bytes: &[u8]) -> String {
    let mut words: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(bytes).lines() {
        let Ok(message) = serde_json::from_str::<Message>(line) else {
            continue;
        };
        if message.deleted.is_some() {
            continue;
        }
        words.extend(message.topic);
        words.push(message.text);
    }
    words.join("\n")
}

/// The message a search for `q` found in a forum: the first one that is not
/// deleted and holds every word (case aside), or failing that one that holds
/// any. The index stems words, so a message it matched by a different form of
/// a word may not be found here; the forum is then linked without a message.
pub fn find_match<'a>(messages: &'a [Message], q: &str) -> Option<&'a Message> {
    let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return None;
    }
    let live = || messages.iter().filter(|message| message.deleted.is_none());
    let held = |message: &Message| {
        format!(
            "{} {}",
            message.topic.as_deref().unwrap_or_default(),
            message.text
        )
        .to_lowercase()
    };
    live()
        .find(|message| {
            let text = held(message);
            words.iter().all(|word| text.contains(word))
        })
        .or_else(|| {
            live().find(|message| {
                let text = held(message);
                words.iter().any(|word| text.contains(word))
            })
        })
}

/// What a caller sends to post.
pub struct NewMessage {
    pub topic: Option<String>,
    pub parent: Option<String>,
    pub text: String,
}

/// The message to append, if what was sent is acceptable.
pub fn check(
    new: NewMessage,
    existing: &[Message],
    author: &str,
    via: Option<&str>,
    at: &str,
) -> Result<Message, ApiError> {
    let text = new.text.trim().to_string();
    if text.is_empty()
        || text.chars().count() > MAX_TEXT
        || text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ApiError::BadRequest(format!(
            "a message is 1 to {MAX_TEXT} characters of plain text"
        )));
    }
    let topic = match (&new.parent, new.topic) {
        (None, None) => {
            return Err(ApiError::BadRequest("a new thread needs a topic".into()));
        }
        (None, Some(topic)) => {
            let topic = topic.trim().to_string();
            if topic.is_empty()
                || topic.chars().count() > MAX_TOPIC
                || topic.chars().any(char::is_control)
            {
                return Err(ApiError::BadRequest(format!(
                    "a topic is 1 to {MAX_TOPIC} characters, with no control characters"
                )));
            }
            Some(topic)
        }
        (Some(_), Some(_)) => {
            return Err(ApiError::BadRequest(
                "a reply has no topic of its own: it belongs to its thread".into(),
            ));
        }
        (Some(_), None) => None,
    };
    if let Some(parent) = &new.parent {
        match existing.iter().find(|message| &message.id == parent) {
            None => {
                return Err(ApiError::BadRequest(
                    "the message you reply to is not in this forum".into(),
                ));
            }
            Some(found) if found.deleted.is_some() => {
                return Err(ApiError::Conflict(
                    "the message you reply to was deleted".into(),
                ));
            }
            Some(_) => {}
        }
    }
    Ok(Message {
        id: uuid::Uuid::now_v7().to_string(),
        parent: new.parent,
        topic,
        author: author.to_string(),
        via: via.map(str::to_string),
        at: at.to_string(),
        text,
        deleted: None,
    })
}

/// Flags a message deleted, if `by` may: its author, or `admin`. A message
/// that is missing, already deleted, or not theirs to delete is the same
/// answer, so a caller learns nothing about messages they cannot touch.
pub fn flag_deleted(
    messages: &mut [Message],
    id: &str,
    by: &str,
    admin: bool,
    at: &str,
) -> Result<(), ApiError> {
    let message = messages
        .iter_mut()
        .find(|message| message.id == id && message.deleted.is_none())
        .filter(|message| admin || message.author == by)
        .ok_or(ApiError::NotFound)?;
    message.deleted = Some(Deleted {
        by: by.to_string(),
        at: at.to_string(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, parent: Option<&str>, topic: Option<&str>, text: &str) -> Message {
        Message {
            id: id.into(),
            parent: parent.map(str::to_string),
            topic: topic.map(str::to_string),
            author: "user:a".into(),
            via: None,
            at: "2026-12-23T09:00:00Z".into(),
            text: text.into(),
            deleted: None,
        }
    }

    fn new(topic: Option<&str>, parent: Option<&str>, text: &str) -> NewMessage {
        NewMessage {
            topic: topic.map(str::to_string),
            parent: parent.map(str::to_string),
            text: text.into(),
        }
    }

    #[test]
    fn a_forum_survives_a_round_trip_one_line_to_a_message() {
        let mut messages = vec![
            message("1", None, Some("Plan"), "What ships first?"),
            message("2", Some("1"), None, "The API.\nThen the web app."),
        ];
        messages[1].deleted = Some(Deleted {
            by: "user:a".into(),
            at: "2026-12-23T10:00:00Z".into(),
        });
        let bytes = render(&messages);
        assert_eq!(String::from_utf8_lossy(&bytes).lines().count(), 2);
        assert_eq!(parse(&bytes).unwrap(), messages);
        assert!(parse(b"not json\n").is_err());
        assert!(parse(b"").unwrap().is_empty());
    }

    #[test]
    fn a_thread_needs_a_topic_and_a_reply_may_not_have_one() {
        let existing = [message("1", None, Some("Plan"), "Hello")];
        let ok = |n| check(n, &existing, "user:b", None, "t");
        assert!(ok(new(Some("Another"), None, "Hi")).is_ok());
        assert!(ok(new(None, None, "no topic")).is_err());
        assert!(ok(new(Some("   "), None, "blank topic")).is_err());
        assert!(ok(new(Some(&"x".repeat(201)), None, "long topic")).is_err());
        assert!(ok(new(None, Some("1"), "a reply")).is_ok());
        assert!(ok(new(Some("topic"), Some("1"), "a reply")).is_err());
        assert!(ok(new(None, Some("missing"), "a reply")).is_err());
    }

    #[test]
    fn text_is_plain_and_short() {
        let existing = [];
        let ok = |text: &str| check(new(Some("t"), None, text), &existing, "user:b", None, "t");
        assert!(ok("two\nlines\tand a tab").is_ok());
        assert_eq!(ok("  trimmed  ").unwrap().text, "trimmed");
        assert!(ok("").is_err());
        assert!(ok("   ").is_err());
        assert!(ok(&"x".repeat(MAX_TEXT)).is_ok());
        assert!(ok(&"x".repeat(MAX_TEXT + 1)).is_err());
        assert!(ok("bell\u{7}").is_err());
    }

    #[test]
    fn nobody_replies_to_a_deleted_message() {
        let mut existing = vec![message("1", None, Some("Plan"), "Hello")];
        flag_deleted(&mut existing, "1", "user:a", false, "t").unwrap();
        let refused = check(new(None, Some("1"), "late"), &existing, "user:b", None, "t");
        assert!(matches!(refused, Err(ApiError::Conflict(_))));
    }

    #[test]
    fn an_author_or_an_admin_deletes_and_nobody_else() {
        let mut messages = vec![message("1", None, Some("Plan"), "Hello")];
        assert!(flag_deleted(&mut messages, "1", "user:other", false, "t").is_err());
        assert!(messages[0].deleted.is_none());
        flag_deleted(&mut messages, "1", "user:a", false, "t").unwrap();
        assert_eq!(messages[0].deleted.as_ref().unwrap().by, "user:a");
        // Already deleted: the same answer as a message that is not there.
        assert!(matches!(
            flag_deleted(&mut messages, "1", "user:a", true, "t"),
            Err(ApiError::NotFound)
        ));
        assert!(flag_deleted(&mut messages, "missing", "user:a", true, "t").is_err());

        let mut messages = vec![message("1", None, Some("Plan"), "Hello")];
        flag_deleted(&mut messages, "1", "user:admin", true, "t").unwrap();
        // The text is still there, for an admin to see.
        assert_eq!(messages[0].text, "Hello");
    }

    #[test]
    fn a_deleted_message_shows_nothing_but_its_place() {
        let mut first = message("1", None, Some("Secret plan"), "Launch on Friday");
        let mut reply = message("2", Some("1"), None, "Agreed");
        first.deleted = Some(Deleted {
            by: "user:a".into(),
            at: "t".into(),
        });
        reply.deleted = first.deleted.clone();

        for shown in [first.view(1, false), reply.view(2, false)] {
            let json = serde_json::to_string(&shown).unwrap();
            for secret in ["Secret plan", "Launch", "Agreed", "user:a"] {
                assert!(!json.contains(secret), "{json}");
            }
            assert!(shown.deleted);
            assert_eq!(shown.text, DELETED);
            assert_eq!(shown.author, None);
        }
        assert_eq!(first.view(1, false).topic.as_deref(), Some(DELETED));
        assert_eq!(reply.view(2, false).topic, None);
        assert_eq!(reply.view(2, false).parent.as_deref(), Some("1"));

        let revealed = first.view(1, true);
        assert!(revealed.deleted);
        assert_eq!(revealed.text, "Launch on Friday");
        assert_eq!(revealed.topic.as_deref(), Some("Secret plan"));
        assert_eq!(revealed.deleted_by.as_deref(), Some("user:a"));
    }

    #[test]
    fn a_search_finds_the_message_that_holds_the_words_and_never_a_deleted_one() {
        let mut messages = vec![
            message("1", None, Some("Birds"), "A pelican flew by"),
            message("2", Some("1"), None, "Pelican and heron"),
            message("3", Some("1"), None, "Only a heron"),
        ];
        assert_eq!(find_match(&messages, "heron pelican").unwrap().id, "2");
        assert_eq!(find_match(&messages, "BIRDS").unwrap().id, "1");
        // No message holds both: one that holds either will do.
        assert_eq!(find_match(&messages, "heron flew").unwrap().id, "1");
        assert!(find_match(&messages, "zebra").is_none());
        assert!(find_match(&messages, "  ").is_none());
        flag_deleted(&mut messages, "2", "user:a", false, "t").unwrap();
        assert_eq!(find_match(&messages, "heron pelican").unwrap().id, "1");
    }

    #[test]
    fn search_holds_the_topics_and_the_messages_that_are_not_deleted() {
        let mut messages = vec![
            message("1", None, Some("Plan"), "Hello"),
            message("2", Some("1"), None, "Launch on Friday"),
        ];
        flag_deleted(&mut messages, "2", "user:a", false, "t").unwrap();
        let text = search_text(&render(&messages));
        assert!(text.contains("Plan") && text.contains("Hello"));
        assert!(!text.contains("Friday"));
        assert_eq!(search_text(b"junk\n"), "");
    }
}
