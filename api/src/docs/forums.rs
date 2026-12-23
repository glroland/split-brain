//! A forum's messages: listing, posting and flagging them deleted. Each
//! change is one commit made under the domain's write lock, applied to the
//! file as it is now, so it needs no version tag and two posts at once both
//! succeed.

use super::*;
use crate::forum::{self, Message, MessageView, NewMessage};

#[derive(Serialize)]
pub struct MessagePage {
    pub items: Vec<MessageView>,
    /// Pass as `after` to continue; absent on the last page.
    pub next: Option<String>,
}

impl Docs {
    /// A new, empty forum.
    pub async fn create_forum(
        &self,
        actor: Actor,
        path: String,
        title: String,
        tags: Vec<String>,
        reason: Option<String>,
    ) -> Result<Saved, ApiError> {
        let new = NewDocument {
            path,
            title,
            body: String::new(),
            tags,
            status: None,
            source: None,
            fields: Mapping::new(),
            content: Some(Vec::new()),
            reason,
        };
        self.run(move |docs| docs.create_now(&actor, new)).await
    }

    /// The messages after line `after`, oldest first. A deleted one is shown
    /// as `<deleted>` unless `reveal` is set, which only a domain admin using
    /// the web app is given.
    pub async fn messages(
        &self,
        id: String,
        after: usize,
        limit: usize,
        reveal: bool,
    ) -> Result<MessagePage, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (_, messages) = docs.forum(&repo, &id)?;
            let mut items: Vec<MessageView> = messages
                .iter()
                .enumerate()
                .skip(after)
                .take(limit + 1)
                .map(|(line, message)| message.view(line + 1, reveal))
                .collect();
            let next = (items.len() > limit).then(|| {
                items.truncate(limit);
                items.last().map(|last| last.seq.to_string())
            });
            Ok(MessagePage {
                items,
                next: next.flatten(),
            })
        })
        .await
    }

    /// Adds a message. The poster sees it as they wrote it.
    pub async fn post_message(
        &self,
        actor: Actor,
        id: String,
        new: NewMessage,
    ) -> Result<MessageView, ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (path, mut messages) = docs.forum(&repo, &id)?;
            let message = forum::check(new, &messages, &actor.id, actor.via.as_deref(), &now())?;
            messages.push(message.clone());
            docs.save_forum(&repo, &actor, &id, &path, &messages, "post")?;
            Ok(message.view(messages.len(), true))
        })
        .await
    }

    /// Flags a message deleted. Its author may, and so may a domain admin
    /// (`admin`); for anyone else it is as if there were no such message.
    pub async fn delete_message(
        &self,
        actor: Actor,
        id: String,
        message: String,
        admin: bool,
    ) -> Result<(), ApiError> {
        self.run(move |docs| {
            let _guard = lock(&docs.write);
            let repo = docs.repo()?;
            let (path, mut messages) = docs.forum(&repo, &id)?;
            forum::flag_deleted(&mut messages, &message, &actor.id, admin, &now())?;
            docs.save_forum(&repo, &actor, &id, &path, &messages, "unpost")
        })
        .await
    }

    /// A forum's path and its messages, read from the latest commit.
    fn forum(&self, repo: &Repository, id: &str) -> Result<(String, Vec<Message>), ApiError> {
        let (path, _, document) = self.load(repo, id)?;
        if document.header.kind != "forum" {
            return Err(ApiError::BadRequest("that document is not a forum".into()));
        }
        let bytes = repo::read(repo, &path)?.ok_or(ApiError::Internal)?.1;
        Ok((path, forum::parse(&bytes)?))
    }

    /// Writes the messages back as the forum's new version.
    fn save_forum(
        &self,
        repo: &Repository,
        actor: &Actor,
        id: &str,
        path: &str,
        messages: &[Message],
        kind: &str,
    ) -> Result<(), ApiError> {
        let (_, version, current) = self.load(repo, id)?;
        let bytes = forum::render(messages);
        if bytes.len() > document::MAX_FILE {
            return Err(ApiError::BadRequest("this forum is full".into()));
        }
        let mut result = current.clone();
        result.body = forum::search_text(&bytes);
        result.header.file = Some(FileInfo::of("forum", path, &bytes));
        self.save_changed(
            repo,
            actor,
            path,
            version,
            current,
            result,
            Some(bytes),
            kind,
            None,
        )?;
        Ok(())
    }
}
