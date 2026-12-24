# Split Brain: design, phase 1a

## Key decisions

The Split Brain backend is written in Rust, with one REST API process as the only writer of one git repository per domain. This covers phase 1a of the [requirements](requirements.md), and it avoids choices that would block later phases.

| Area | Choice | Why |
| --- | --- | --- |
| Language | Rust, with the axum web framework | One language for API, MCP and later co-editing |
| Git | libgit2 through the git2 library | Mature, with no git program to shell out to |
| Index and state | SQLite files, with FTS5 for word search | Nothing extra to run, and each domain keeps its own files |
| Web app | TypeScript and React; Milkdown for the markdown visual view (step 10), CodeMirror 6 for raw text and other types | A polished visual editor, with the text still editable as it is |
| Chat | An OpenAI-compatible model endpoint, called by the API, with tools that run in the API | Reuses the permission checks and needs no second path to the documents |
| Sign-in | Your existing Keycloak, using OpenID Connect | Required by the requirements |
| Deployment | Containers through Helm: OpenShift for development and test, k3s for production | Required by the requirements |

**Why Rust.** The co-editing library [Yrs](https://github.com/y-crdt/y-crdt) is the Rust port of Yjs, and MCP has an [official Rust SDK](https://github.com/modelcontextprotocol/rust-sdk). Go would be quicker to learn and write, but co-editing would likely need a second language.

## Architecture

Every client goes through the REST API over HTTPS, so permissions are enforced in one place. The only exception is running the API and web app on a developer machine (see Local development).

```mermaid
flowchart TB
    accTitle: The REST API is the only writer of domain data
    web["Web app<br/>runs in your browser"] --> api
    apps["Your apps and agents<br/>own Keycloak credentials"] --> api
    later["MCP server, iOS app<br/>phases 1b and 2"] --> api
    api["<b>REST API (one instance)</b><br/>permissions, saving, history, search"]
    api --> kc["Keycloak<br/>already installed"]
    api -.-> llm["Language model<br/>OpenAI-compatible, optional"]
    api --> dom["<b>One directory per domain</b><br/>git repository: documents and history<br/>state database: roles, audit, changes<br/>index database: search and links, rebuildable"]
    api --> sys["<b>System database</b><br/>list of domains<br/>registered agents<br/>system audit"]
```

The API runs as a single instance because git needs one writer per repository. That is enough for this scale, at the cost of a short outage during upgrades.

## Domains and documents

A domain is one directory, so it can be backed up, exported or removed on its own.

```
<root>/
  system.db              domains, users and sign-ins, registered agents, system audit
  domains/<domain-id>/
    repo/                git repository holding the documents
    blobs/               older versions of large files (phase 1b, not used yet)
    state.db             roles, audit, change log (back up)
    index.db             search and links (can be rebuilt)
```

Documents sit in folders you choose inside `repo/`, with readable file names. Each markdown file carries its metadata in a header:

```yaml
---
id: 019f3a7c-...        # permanent, never changes
type: markdown
title: Storage decision
tags: [architecture]
status: unreviewed      # optional: unreviewed, verified, stale, superseded
source: onenote         # optional
created: 2026-12-10T14:02:00Z
created_by: user:8c1f...
updated: 2026-12-11T09:15:00Z
updated_by: agent:research-bot
updated_via: agent:research-bot   # only when an app acted for a user
---
```

Users can add their own fields. Their values are preserved, though the header is rewritten on each save, so comments and spacing in it are not kept. When a registered app acts for a user, `created_via` and `updated_via` name the app next to the user.

Links are ordinary relative markdown links, so they work in any viewer. When a document is renamed or moved, the API rewrites the links pointing to it in the same commit. The editor offers `[[` autocomplete and inserts a normal link.

### Paths, archiving and upgrades

- **Paths:** the API accepts only relative paths that stay inside `repo/`. It rejects `..`, anything under `.git`, any name starting with `.git` (such as `.gitignore`, which would change how git treats the other files), symbolic links and names reserved for companion files.
- **Domain IDs and names:** the ID is a UUID. Names are unique among domains that are not archived, ignoring case. The colour is a hex value, taken from a fixed palette when a domain is created and changeable through the API. The web app no longer shows or sets it.
- **Creating a domain (step 2)** makes its directory and `state.db`, and gives the creator the domain admin role, listed under their email address and bound to their user ID at once. An unverified address is used for this too, since it opens the role to nobody else; a token with no address gets no role. Step 3 adds the git repository, creating it for any domain that lacks one.
- **Deleting a domain (step 12):** a system admin deletes an archived domain, typing its name. In one transaction the ID goes on the removed list in `system.db`, the domain's row goes, and the system audit log records `domain.deleted` with the ID and name. Then the folder is removed, the ID is written to `split-brain-removed-domains.txt` on the share, and every backup of the domain is deleted (the newest of each is otherwise kept for ever). A stop part way through is finished at the next start (the folder) and the next backup run (the share). A restore never brings a listed domain back. Copies of backups made elsewhere are not touched. There is no undo.
- **Archived domain:** read-only, left out of search and hidden from the domain list, until a system admin restores it. A system admin sees every domain, archived or not, through `GET /domains?scope=all`, which returns id, name, colour and archived flag and no content. Everyone else sees only their own, and an unknown domain looks the same as one they cannot access.
- **Version tag:** the git blob ID of the document's file, sent as the `ETag` and returned in `If-Match`. It changes with every edit, and with a move only when links in the moved document had to be rewritten. It names a version that can be read back from history.
- **Documents index (step 3):** `index.db` holds one row per document (ID, path, title, type, status, dates, version tag) for lookup and folder listing. It is rebuilt from the repository at startup whenever it does not match the repository's latest commit. Step 4 adds tags, links and a full-text table (SQLite FTS5, with stemming) to it; the index forgets its latest commit when it is upgraded, so it is refilled from the repository at the next start.
- **Change log (step 3):** `state.db` records every commit (sequence number, time, actor, calling app, document ID, kind, title, reason, commit ID). On startup, commits missing from it are added. Step 5 lets the commit ID be empty (the commit was dropped by a permanent removal) and adds a `removed` flag. Kinds are `create`, `update`, `tags`, `move`, `delete` and `restore`.
- **Document format version:** kept in `state.db`, currently 1. A domain with a newer format is refused at startup.
- **Upgrades:** each database records its schema version (SQLite `user_version`) and each domain its document format version. The API migrates them at startup, after taking a backup. The migration runner exists from step 2, so the first databases never need a special upgrade.

### Folders on their own

Git keeps no empty folders, so a folder made without a document holds a marker file, `.split-brain-folder`, and nothing else. The name is reserved like the other `.split-brain` names, so no document can use it.

- `POST /domains/{d}/folders` with `{path}` makes the folder (one commit, kind `folder`; 409 if anything is at the path, including a folder that already holds documents). `DELETE /domains/{d}/folders?path=` removes the marker (kind `unfolder`; 404 if the folder has none). Deleting never touches documents. Both need read/write.
- A folder that holds documents needs no marker, and one with a marker stays after its documents are deleted, until it is deleted itself.
- `index.db` has a `folders` table of the marked folders, refilled by the rebuild from the markers in the repository. `GET …/folders` lists them with the folders that hold documents.
- These commits name no document, so the change log, history and permanent removal ignore them.

### Other file types (step 7)

Markdown carries its metadata in its own header. Every other type has a companion file beside it, and the file itself is never modified.

```
repo/projects/house/
  floorplan.jpg              the file, unchanged
  floorplan.jpg.meta.yaml    its metadata
```

```yaml
id: 019f3b21-...
type: image
title: Ground floor plan
tags: [house]
created: 2026-12-10T14:02:00Z
created_by: user:8c1f...
updated: 2026-12-10T14:02:00Z
updated_by: user:8c1f...
file:
  media_type: image/jpeg
  size: 2481337
  sha256: 9b74c9...
```

- The companion uses the same fields as a markdown header, with no `---` lines, plus a `file` field holding media type, size and checksum. A markdown document's own fields may not be called `file`.
- **The type comes from the file name's extension** when the document is created and never changes: a move may not change it. Unknown extensions are type `file`.

  | Type | Extensions | Media type |
  | --- | --- | --- |
  | `markdown` | `.md` | `text/markdown` |
  | `text` | `.txt`, `.log` | `text/plain` |
  | `yaml` | `.yaml`, `.yml` | `application/yaml` |
  | `json` | `.json` | `application/json` |
  | `csv` | `.csv` | `text/csv` |
  | `tsv` | `.tsv` | `text/tab-separated-values` |
  | `jsonl` | `.jsonl`, `.ndjson` | `application/x-ndjson` |
  | `xml` | `.xml`, `.xsd`, `.rss` | `application/xml` |
  | `html` | `.html`, `.htm` | `text/html` |
  | `css` | `.css` | `text/css` |
  | `toml` | `.toml` | `application/toml` |
  | `config` | `.ini`, `.cfg`, `.conf`, `.properties` | `text/plain` |
  | `rst` | `.rst` | `text/x-rst` |
  | `asciidoc` | `.adoc`, `.asciidoc` | `text/asciidoc` |
  | `latex` | `.tex`, `.bib` | `application/x-tex`, `text/x-bibtex` |
  | `diff` | `.diff`, `.patch` | `text/x-diff` |
  | `image` | `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.avif`, `.bmp`, `.svg` | by extension |
  | `pdf` | `.pdf` | `application/pdf` |
  | `forum` | `.forum` | `application/x-ndjson` (see Forums) |
  | `file` | anything else | `application/octet-stream` |

- **No executable content.** Only the types above are text. Scripts and programs (`.js`, `.py`, `.sh`, `.sql` and the like) and `.env` files, which hold secrets, are type `file`: stored and downloadable, never edited or searched as text. Text types are never run or rendered either: HTML is sent as `text/plain` (its recorded media type stays `text/html`) and shown as text.
- **Text types** (every type above except `image`, `pdf` and `file`) must be UTF-8. Their text is the document's `body` in the API, is searched, and is edited as text. A stale save is refused with status 412 (no merge), as for the other types. The other types have no `body`.
- **Content** is read with `GET …/documents/{id}/content` (the stored bytes, with the media type, `nosniff`, and for images and PDFs a content security policy of `sandbox`, so a hostile SVG cannot run scripts) and written with `PUT …/documents/{id}/content` (raw bytes, `If-Match` required). A new file is created with `POST …/documents` (JSON, as for markdown, for the text types) or `POST /domains/{d}/files?path=&title=&tags=` with the raw bytes as the request body, up to 25 MB (the only size limit until phase 1b adds per-user limits).
- The version tag is the git blob ID of the companion. The checksum is in it, so it changes whenever the file or its metadata does.
- The app treats the pair as one document. Rename, move, delete, restore and permanent removal act on both files in one commit, and history follows the companion, reading the file as it was in that commit. A permanent removal drops the file's blobs as well.
- `path` in the API is the file's own path, such as `floorplan.jpg`; the companion's name is never shown.
- Files are committed to git, whatever their size, up to the 25 MB limit. The separate store for large files (`blobs/`, F14) stays in phase 1b.
- Search covers the title, tags and, for the text types, the text. Images, PDFs and other files are found by title and tags until phase 3 (text in photos). Links are read only in markdown.

### Forums (step 13)

A forum (F93) is a document of type `forum`: short messages that people and agents exchange, kept as one file so that the tree, move, trash, permanent removal and backups treat it like any other file. It is a variant of the other-types layout above: `chat.forum` with its companion `chat.forum.meta.yaml`.

**One file, appended under the lock.** The first design for this was a folder with a file per message, so that posts never conflict. Reading the code showed that would touch the tree, the index, move, trash, removal and backups, because a forum would no longer be one file. Appending under the domain's write lock gives the same result: a post or a deletion is applied to the current file by the API, as tags are, so it needs no version tag, and two posts at once both succeed. The file is JSON Lines, one message per line, oldest first, readable without Split Brain (principle 2):

```json
{"id":"019f4a…","parent":null,"topic":"Release plan","author":"user:8c1f…","via":null,"at":"2026-12-23T09:00:00Z","text":"What ships first?"}
{"id":"019f4b…","parent":"019f4a…","topic":null,"author":"agent:research-bot","via":null,"at":"2026-12-23T09:05:00Z","text":"The API.","deleted":{"by":"user:8c1f…","at":"2026-12-23T10:00:00Z"}}
```

- **Messages.** `text` is 1 to 4,000 characters and plain text, never markdown (the app shows it as text, so nothing in it is rendered, F51). A message with no `parent` starts a thread and must have a `topic` (1 to 200 characters, no control characters). A reply has exactly one `parent`, which must be a message of the same forum that is not deleted, and has no topic of its own: it shows its thread's. The thread is the chain of parents. Messages are never edited. The forum file is at most 25 MB, like any file.
- **Not through the generic routes.** A `.forum` path is refused by `POST …/documents` and `POST …/files`, so a forum is made only by `POST …/forums`. `GET …/content`, `PUT …/content`, a body or section edit and a restore of an old version refuse a forum too: its text would otherwise reach people who must not see deleted messages. A forum has no `body` in the API (it is always empty). Title, tags, move, trash and restore from the trash work as for any document.
- **Deleting only flags.** `DELETE …/messages/{mid}` adds `"deleted":{"by","at"}` to the line, and nothing else changes; the text stays in the file, in git and in backups, as with a document in the trash. A message is deleted by its author (the same actor ID, whichever app acted for them) or by a domain admin. A deleted message answers as 404, so a second delete and a delete by someone else look the same as a message that never existed. Replies to it stay.
- **Who sees a deleted message.** Every answer that lists messages replaces a deleted one with `{"seq", "id", "parent", "deleted": true, "text": "<deleted>"}` and, for a thread's first message, `"topic": "<deleted>"`; the author, time, via and real topic are left out. Only `GET …/messages?include_deleted=true` from a domain admin, signed in through the web app, returns the real text, with `deleted: true` and who deleted it and when. For anyone else the parameter is ignored without a sign that it did anything, so it tells a caller nothing about their role. The web app shows the admin's view struck through. MCP never passes the parameter, and an app acting for an admin gets the app's lower role, which is never admin (F47), so MCP cannot show a deleted message. Chat, search and the updates list never carry message text of a deleted message.
- **Search** covers a forum's topics and the text of messages that are not deleted: the index's text for a forum is that, rebuilt from the file, and posting or deleting updates it. A deleted message therefore drops out of search at once. A hit on a forum also names the message that matched (`message` in the hit, and in MCP and chat results): the first message that is not deleted and holds every word of `q` (case aside), else one that holds any. The snippet is that message's text, and the web app links the hit to `doc/<id>?message=<id>`, where the forum scrolls to the message and marks it. The index stems words and this match does not, so a hit found only by another form of a word has no `message` and links to the forum alone.
- **No history screen.** The revisions of a forum are not offered to anyone (`GET …/revisions` answers 400 for a forum), because for a file whose lines change this would show a changing checksum and who posted, and its useful content is the messages. Deleted text stays reachable only to a domain admin, through the forum, and for good removal through permanent removal, which works on a forum like any document.
- **Changes** are two new kinds in the change log, `post` and `unpost`, with the forum's title, no message text, topic or message ID, and no reason. They appear in `updates`, so agents following a domain see that a forum has news. They say who posted or deleted and when, but not which message, so they do not undo the `<deleted>` rule. Each one stands alone in the history grouping.
- **Paging.** Messages are listed oldest first with `seq` (their line number from 1), `after` (a `seq`, exclusive) and `limit` (1 to 200, default 100), as `{items, next}`.
- **Secret warning (F50).** A post is scanned as any text is, and refused with the same `Secret Warning` unless `X-Confirm-Secrets: true` is sent.
- **Not built yet:** bringing a deleted message back (a domain admin sees it struck through but cannot undo the flag, so principle 3 holds only in the file and in git); editing a message; per-user rate and size limits (F49); and a count of unread messages.

### Sections, links and tags (step 4)

- **Sections:** only ATX headings (`## Title`) count, and fenced code is skipped. A section runs from its heading to the next heading of the same or a higher level, so it includes its subsections. It is addressed by the headings above it, joined by `/`, such as `Plan/Steps`. A `/` inside a heading becomes `-`, and the second and later headings with the same name under one parent get `[2]`, `[3]` and so on. Text before the first heading is not a section.
- **Replacing a section** swaps its text, heading line included, and goes through the same version tag and merge as a whole-document save. Empty text removes the section.
- **Links:** a link is `[text](target)` or an image `![alt](target)` with a relative target that resolves to a document of any type inside the domain: a page, an image, a PDF or any other file. (Until a later step only a page link had to lead to a `.md` file.) Every link is tracked the same way: it shows in the target's backlinks, and moving the image or the page rewrites the reference in the same commit (moving a non-markdown document now rewrites the pages that link to it, as one commit). Absolute paths, URLs, bare `#fragments`, and anything in fenced code or inline code are ignored. Targets are decoded from `%20` style escapes, and a `#fragment` or `?query` is kept as written. A link whose target is not a document, such as `[x](notes)` with nothing there, is kept and rewritten on a move like any other, and starts working if a document is created at that path. Links are stored by the path they point at, so a link to a document that does not exist yet starts working when it is created.
- **Rewriting on move:** the same commit rewrites the links to the moved document in every document that has them, and the moved document's own relative links so they still reach the same places. Only the link targets that must change are touched. Each rewritten document counts as edited by the person who moved it, and the response reports `links_rewritten`.
- **Search:** `q` words are matched as plain words (every word must match, with no search syntax), and results are ranked by relevance. Without `q`, results are newest first. Filters: `tag` (repeatable) with `match=any|all`, `type`, `status`, `updated_after` (inclusive) and `updated_before` (exclusive). Results carry a short snippet and are paged by `cursor`. Search and the tag list refuse an archived domain with status 409.
- **Tags:** `PATCH …/tags` takes `{add, remove, reason}` and applies to the current version, so no version tag is needed. A change that alters nothing makes no commit.

### Automatic merge (phase 1a)

When a markdown save is based on an older version, the API merges it using libgit2's three-way file merge. The starting version comes from git history.

- The body is merged line by line. Changes to the same or adjacent lines count as a conflict.
- The header is merged field by field. Tag additions and removals from both sides are combined, and `updated` fields are set by the API.
- Two different values for the same field are a conflict.
- A merged save is one ordinary commit, marked as merged, and the response returns the merged document so the caller can check it.
- If the starting version is no longer available, the save is refused.

## Saving, history, search and removal

Every save is one git commit, made while holding a lock for that domain.

1. Check who is calling and their role in the domain.
2. Take the domain's write lock.
3. Compare the caller's version tag with the current file. If it is out of date, try an automatic merge, and refuse the save if the changes overlap.
4. Write the file safely (temporary file, then rename) and commit it.
5. Record the change and update the index.
6. Return the new version tag.

The commit names the actor as author, with trailers for document ID, change type, optional reason and the app used on their behalf. History is therefore readable with plain git.

- **Recovery:** on startup the API discards half-written files and replays any commits missing from the change log and index.
- **Grouping:** every save stays a commit; the history view groups them. A save joins the group of the one before it when both are plain edits (`create`, `update` or `tags`) by the same author through the same app, no more than 5 minutes apart. The gap is measured between neighbours, so a long editing session is one group. A move, deletion or restore always stands alone.
- **Delete and restore:** deleting commits the file's removal. Restoring brings it back from history with the same ID.
- **Search:** a full-text index per domain, filtered by tag, type, status and date.
- **Change list:** each change gets a sequence number in `state.db`. Phase 1b's "changes since" uses it as the bookmark, so it survives history rewrites.

### History, restore and removal (step 5)

- **Revisions:** `GET …/revisions` follows the document through git by its ID, so a move or a deletion does not lose it. A commit counts when it names the document or changes a path the document has had. A document's file changed only because another document moved (a link rewrite) shows as a `links` revision. The response is groups, newest first, each with its revisions. For a domain admin using the web app, each group also carries `author_email`, the author's verified email where one is known (a person only, never an agent); no one else is sent it, agents and apps included, and the history screen then shows it in place of the ID. Every revision carries its version tag and the one before, its path and previous path, and a unified diff of the whole file against the previous version, header included. The web app hides git's own header lines (`diff --git`, `index`, `---`, `+++`) and shows from the first change on. A group of more than one revision also carries the diff of the whole group. Paging is by group: `limit` (1 to 100, default 20) and `cursor`, which is the commit ID of the first revision of the next group. It is refused as a bad request after a permanent removal has rewritten the commits it named.
- **Old versions** are read through their diffs. There is no route that returns the full text of an old version; restoring is how one comes back.
- **Trash:** a document whose latest change is a deletion, and that has not been removed for good. Each entry has its last path and version tag, taken from the deletion commit. Paged by `cursor` (a sequence number).
- **Restore:** `POST …/restore` takes `{version, reason}` and needs no `If-Match`, since it is meant to overwrite and the replaced version stays in history. For a live document `version` is required and the old content is written at the document's current path. A version tag that is not one of the document's own is a bad request, and the current version makes no commit. For a deleted document `version` defaults to its last one, and the file goes back to the path it was deleted from; if anything is at that path, or a file is in the way of one of its folders, the answer is 409 and nothing changes. Both are one commit of kind `restore`, with `updated`, `updated_by` and `updated_via` set to the person restoring. A restored deleted document answers 201; a restored version answers 200. An archived domain refuses restore and permanent removal with 409, like other changes.
- **Change list:** `GET …/changes` takes `after` (inclusive) and `before` (exclusive), as a day or a UTC time, `author` (an actor ID such as `user:<sub>` or `agent:<name>`, matched exactly), `limit` and `cursor`. It is newest first and needs the domain admin role, so a system admin with no role in the domain is refused.
- **Permanent removal** (`DELETE …/permanent`, domain admin) works on a live or a deleted document, and finds it by ID in the change log. In order:
  1. The ID goes on the removal list in `system.db`, which holds IDs and nothing else.
  2. Every path the document has had is collected from all commits, by reading the ID in each version's header. The commits are then replayed oldest first, each with those paths taken out of its tree, but only where the file at the path is this document, so another document that later took the same path is kept. A commit left with nothing else is dropped. A commit that also changed other files (a move that fixed links elsewhere) is kept, with its title and reason removed from the message. Author, committer and times are kept. Other commits are reused as they are while nothing before them changed.
  3. In one transaction in `state.db`, the change log is remapped to the new commit IDs (version tags are blob IDs and do not change), the document's rows lose their titles and reasons and are flagged `removed`, rows of dropped commits lose their commit ID, the audit log records `document.removed` with the ID, and a `pending_head` note is written.
  4. The branch moves to the new history, the working folder is reset, the reflog is deleted, and every object no branch reaches is deleted from the object store.
  5. The index entries are deleted and the index database is compacted, as is `state.db`, so that deleted text does not stay in free pages or the write-ahead log.
  6. The `pending_head` note is cleared.

  A crash after step 3 is finished at the next start (the branch moves, the repository is pruned, and the index is refilled because its head is behind). A crash before step 3 changes nothing except the removal list, which does no harm.
- **Limits of removal:** backups taken before a removal still hold the document, and stay on the share until they age out (see Backups); a restore removes it again. The repository must have one branch and no pack files, which is how the API makes it. A repository that has others (for instance after someone ran `git gc` by hand) is refused with 409 rather than left half cleaned. The removal does not touch other documents, so a link in another document that points at the removed one stays as written. Companion files (phase 1b) will need to be removed along with their document.

## Sign-in and permissions

Keycloak says who is calling, and the API decides what they may do. The API needs no administrative access to Keycloak.

`deploy/setup-keycloak.sh` sets these up in a realm (no groups are needed), except the agents' clients, which `deploy/setup-keycloak-agents.sh` makes:

| Keycloak client | Kind | Used by |
| --- | --- | --- |
| `split-brain-api` | The audience for tokens; defines the `split-brain-system-admin` role | REST API |
| `split-brain-web` | Public, authorization code with PKCE | Web app |
| One per agent or app | Confidential, with its own credentials | Your agents and apps |

Names use the `split-brain` prefix so they are easy to pick out in a shared Keycloak. Agent and app clients are named `split-brain-agent-<name>`, and later phases add `split-brain-mcp` and `split-brain-ios`.

The API checks each token's signature, issuer, audience and expiry. It refuses a token that lives too long (`exp - iat`), whatever the realm is set to. A person's token, through the web app or an app, may live 5 minutes (`SPLIT_BRAIN_MAX_TOKEN_LIFETIME`, default 300 seconds), so a disabled account stops working quickly. An agent's own token may live 8 hours (`SPLIT_BRAIN_MAX_AGENT_TOKEN_LIFETIME`, default 28800 seconds), so that a client such as Claude Code, which takes a token when it connects, keeps working through a day. The cost is that disabling an agent's account in Keycloak or replacing its secret leaves tokens already issued working for up to 8 hours, and so does a leaked one; disabling the agent in Split Brain stops it on the next request, on that cluster. Signing keys come from the realm's JWKS, cached and refetched on an unknown key ID at most once a minute, with 30 seconds of clock leeway.

- **System admin** is a client role of `split-brain-api`, read from `resource_access["split-brain-api"].roles`. Only a token issued to `split-brain-web` can carry it, so an app acting for a system admin gains no admin power.
- **Actor IDs** are `user:<id>` for people and `agent:<name>` for agents, where `<id>` is Split Brain's own user ID (see Users) and `<name>` comes from the client ID `split-brain-agent-<name>`. A token from any client other than `split-brain-web` or a registered, enabled agent or app is refused.
- **An agent's own token** is one whose `preferred_username` is `service-account-<client id>`, which Keycloak sets for client credentials tokens. Any other token from a registered client is a user signed in through that app.

- **Roles** live in each domain's `state.db` and are checked on every request, so changes made in Split Brain apply on the next request. Changes made in Keycloak apply when the access token expires: within 5 minutes for a person (disabling the account, removing the system admin role), and within 8 hours for an agent's own token.
- **Checking who is added (F99).** Users and agents must exist in Keycloak to get in, but the API cannot look them up there, so a role may be given to a mistyped address or an agent with no client. To catch this, the Members screen offers registered agents as a list, and asks to confirm an address that has never signed in with a verified email. Only a system admin is offered people's addresses as suggestions; a domain admin learns only whether the exact address typed has signed in, which the member list shows once it is added. `system.db` records when each agent first connected (per cluster), and one that never has is marked *never connected*. Agents connected before this was recorded are marked until their next request.
- **Adding a person:** an admin grants a role by email. Keycloak admin access is not available, so the grant waits, keyed by lower-cased email. It binds to the person's user ID on their first request with a token whose `email_verified` is true. From then on the ID is the key, so a later email change never moves a role.
- **Users (step 11).** Keycloak gives a person a different `sub` in every realm, so `system.db` keeps users (our ID and verified email) and their sign-ins (issuer and `sub`). A known sign-in needs no email. A new one with a verified email is linked to the user holding that address, if that user has no active sign-in from the same issuer; so a realm move needs no work, and a second account with the same address in one realm gets nothing. For an account made anew in the same realm, a system admin uses *Reset sign-in* on the System screen's Users tab, which turns the old sign-ins off (they still name the person in history). A new user's ID is the `sub` they first came with. Without a verified email nothing is recorded, and the web app warns that roles given by email will not apply.
  - *Upgrading:* once, every `sub` already holding a role becomes a user ID, so no history is rewritten. Where one address holds two, the newest is the user. A `sub` first seen afterwards is linked like any new sign-in, and history under it (`GET /me` lists these as `actors`, and the change list's author filter includes them) counts as the same person's.
  - *Trust:* linking by email trusts the configured realm to verify addresses. Whoever runs that realm can take over any account, as they already could by setting `sub`.
- **Moving to another realm:** run `deploy/setup-keycloak.sh` and then `deploy/setup-keycloak-agents.sh` against it (agents and apps keep their names and get new secrets); give yourself the system admin role; make sure each person's email is verified; change `keycloak.url` and the realm in the cluster's values file; deploy. Take a backup first.
- **Agents:** a system admin registers the agent's client ID, then domain admins grant it read or read/write. An agent is never granted domain admin.
- **Acting for a user:** when a registered app signs a user in, it gets the lower of the app's role and the user's role, ordered read < read/write < domain admin. The web app is the only client that gets the user's full role. Unregistered apps are refused.
- **Last domain admin:** may be removed. A system admin can always assign roles, so nobody is locked out.
- **Separation:** a domain you cannot access looks the same as one that does not exist.

**MCP and tokens (step 8).** The MCP server passes the caller's own bearer token to the API, unchanged, for that one request. The API sees the real caller and client, so every rule above applies as if the agent had called the API itself, and the MCP server holds no credentials of its own and needs no Keycloak client. This is a change from the earlier plan, which used Keycloak's [standard token exchange](https://www.keycloak.org/securing-apps/token-exchange) with a `split-brain-mcp` client and a forwarded original token that the API would verify too. Pass-through works today with agents on their own credentials. Token exchange returns when a user-facing client (such as Claude Code, signing in through OAuth against the MCP server) needs a token issued for the MCP server rather than for the API.

The API records the **user or agent** and the **calling client** separately from the start, which keeps token exchange possible later.

## Audit

Each log is append-only and holds a sequence number, time, actor, event, target and detail, never document content.

- **`state.db` (per domain):** role granted, changed and removed, with the email or agent name as target; and `document.removed`, with the document ID as target and only the number of commits rewritten and dropped as detail. A restore that applies the removal list adds the same event, with `system:restore` as actor.
- **`system.db`:** domain created, renamed, recoloured, archived and restored; agent registered, disabled, enabled and removed; and role changes made by system admins, naming the domain and role but not the person; domain deleted; a new sign-in linked to an existing user, naming the user ID and issuer; and a sign-in reset.

## REST API

Content routes always name the domain, so the permission check cannot be skipped by accident. All paths start with `/api/v1`, and `{d}` is a domain.

| Method and path | Purpose | Needs |
| --- | --- | --- |
| `GET /health` | Whether the API is running; with a system admin's token, also the backup status | None |
| `GET /backups` | Backup status: last success for each domain and for `system.db`, and any failure since | System admin |
| `GET /me` | Who you are and your domains | Sign-in |
| `GET, POST /domains`, `PATCH /domains/{d}` | List, create, rename, set colour, archive | System admin (list: own domains, or all with `scope=all`) |
| `DELETE /domains/{d}?name=` | Delete an archived domain for good; `name` must be its name | System admin |
| `GET /domains/{d}/candidates` | What the Members screen offers: registered `agents`; `people`, the addresses that have signed in (empty unless system admin); and with `?email=`, `known`, whether that address has signed in | Domain or system admin |
| `GET /users` | Everyone who has signed in with a verified email: `email`, and `linked` (false after a reset, until their next sign-in) | System admin |
| `DELETE /users/sign-ins?email=` | Let a person's next sign-in link to them again | System admin |
| `GET, PUT, DELETE /domains/{d}/members` | List, set and remove roles. `PUT` takes `{email or agent, role}`; `DELETE` takes `?email=` or `?agent=` | Domain or system admin |
| `GET, POST /domains/{d}/documents` | List and create | Read; read/write to create |
| `GET, PUT, DELETE …/documents/{id}` | Read, replace, delete | Read; read/write to change |
| `POST /domains/{d}/files` | Create a document of any type but markdown from a file's bytes (`path`, optional `title`, `tags`, `reason` in the query) | Read/write |
| `GET, PUT …/documents/{id}/content` | The stored bytes of a document that is not markdown; replace them | Read; read/write to change |
| `GET, PUT …/documents/{id}/sections/{path}` | Read or replace one section | Read; read/write to change |
| `POST …/documents/{id}/move` | Rename or move within the domain | Read/write |
| `GET …/documents/{id}/revisions` | History, grouped, with differences | Read |
| `POST …/documents/{id}/restore` | Restore a version or deleted item | Read/write |
| `GET …/documents/{id}/backlinks` | Documents linking here | Read |
| `DELETE …/documents/{id}/permanent` | Permanent removal | Domain admin |
| `GET /domains/{d}/search` | Search by words, tags or both, with filters (`status`, or `exclude_status` to leave one out) | Read |
| `GET /domains/{d}/tags` | Tags with document counts, filtered by prefix | Read |
| `PATCH …/documents/{id}/tags` | Add or remove tags | Read/write |
| `GET /domains/{d}/trash` | Deleted documents | Read |
| `GET /domains/{d}/trash/count` | `{count}`, the number of deleted documents, from the change log alone | Read |
| `GET /domains/{d}/changes` | Change list by date and author | Domain admin |
| `GET /domains/{d}/updates` | Changes since a bookmark or a date, oldest first, for following a domain; or newest first, for Recent changes | Read |
| `GET …/documents/{id}/outline` | The sections of a markdown document | Read |
| `POST /domains/{d}/forums` | Create a forum: `{path, title, tags, reason}`; the path ends in `.forum` | Read/write |
| `GET, POST …/documents/{id}/messages` | List a forum's messages (`after`, `limit`, `include_deleted` for a domain admin in the web app); post one: `{topic, parent, text}` | Read; read/write to post |
| `DELETE …/documents/{id}/messages/{mid}` | Flag a message deleted: its author or a domain admin | Read/write |
| `GET /domains/{d}/audit`, `GET /audit` | Role and domain changes | Domain admin, system admin |
| `GET, POST /agents` | Registered agents and apps | System admin |
| `PATCH, DELETE /agents/{id}` | Disable or remove an agent | System admin |
| `POST /domains/{d}/import-url` | Fetch a public web page and answer its main content as markdown, saving nothing | Read/write, as the web app, with chat on |
| `GET, PUT, POST /domains/{d}/chat` | Whether chat is offered and on; turn it on or off; ask a question (a stream of events) | Read; domain admin to turn on or off; read, as the web app, to ask |
| `GET /domains/{d}/folders` | Browse folders and their documents | Read |
| `POST, DELETE /domains/{d}/folders` | Make or delete an empty folder (`path`) | Read/write |

- Updates must send the version tag they read (`If-Match`). A stale markdown save is merged when possible; overlapping changes return status 409 with the starting, current and submitted versions. Other types refuse a stale tag with status 412.
- `PUT` changes only the fields it sends, applied to the version named in `If-Match`; fields left out stay as that version had them, and `null` clears `status` or `source`. Sending `fields` replaces the user's own fields. A save that changes nothing makes no commit. `DELETE` and `POST …/move` also need the tag, and refuse a stale one with status 412, since there is nothing to merge. A missing tag is status 428, and a tag that names no version of the document is status 412. `DELETE` takes an optional `?reason=`.
- A section is addressed by its heading path, with a number added when headings repeat. `…/outline` lists them (`path`, `heading`, `level`) in order, for markdown only (400 otherwise).
- **Secret warning (F50).** A save of text that looks like a password or key is refused first, with status 409, the title `Secret Warning` and `findings` (`kind` and `line` for each, at most 10, never the matched text). The caller sends the same request again with `X-Confirm-Secrets: true` to save it anyway. It covers creating a document, replacing a body or a section, and uploading or replacing a text file; bytes that are not text are not checked. Only what the version being replaced did not already hold counts, so a document with a secret in it can still be edited. `secrets.rs` knows the shapes of common keys (private key blocks, AWS, GitHub, GitLab, Slack, Google and npm tokens, `sk-` keys, JSON web tokens), a password inside a web address, and `password`, `secret`, `token` and `api_key` names followed by `=` or `:` and a value of eight characters or more that is not an obvious placeholder. It is a warning that errs towards warning, not a guarantee.
- **Updates (F54).** `GET …/updates` takes `after` (a bookmark: a sequence number, exclusive) or `since` (a day or UTC time, inclusive), at least one, plus `document` and `limit` (1 to 200, default 100). With `order=newest` (the default is `oldest`) the latest changes come first, `after` and `since` are optional, the bookmark is the newest item's `seq` and `more` means older ones were left out. It answers `items` (`seq`, `at`, `actor`, `via`, `document`, `kind`, `title`, `reason`), `bookmark` and `more`. Oldest first, the bookmark is the last item's `seq`; with no items it is the `after` asked from, or the latest change. Deletions are events with their titles, since F54 asks for them, but there is no commit ID, nothing permanently removed, and no way to see or restore the trash. It needs only read, unlike the admin's change list, which filters by author.
- `/health` needs no sign-in, because OpenShift probes cannot sign in. Without sign-in it returns only `{"status":"ok"}`, so it never reveals anything about domains. A token that is missing, not valid or not a system admin's gets the same answer, not an error.
- Errors use one standard JSON shape (problem details), and long lists are paged by cursor.
- The OpenAPI description is generated from the code.

## Tags and MCP tools

Each domain's tags come from its own documents, so there is no shared list to leak between domains.

- Tags are stored in each document's header and indexed in that domain's `index.db`.
- They are saved in lower case with hyphens for spaces, so `AI Agents` and `ai-agents` are one tag.
- A tag exists while a document uses it. Deleted documents do not count.
- Adding or removing a tag is an ordinary commit. It applies to the current version, so a caller need not rewrite the document.
- Search takes `q`, any number of `tag` values and `match=any` or `all` (default `all`). `q` is optional.

## MCP server (step 8)

The MCP server is an agent's interface to the platform. Its tools are tasks an agent does, not copies of API routes, and it calls the REST API like any other client (D4).

**Stateless.** It uses Streamable HTTP with no sessions and keeps nothing between requests.

- Every request must carry a bearer token; one without gets 401. Whether the token is good is for the API to say, call by call.
- Both the API and the MCP server read and discard the rest of a request's body before refusing it (up to the largest body they accept, for at most 30 seconds). Otherwise a proxy that is still sending a large body answers 502 and the caller never sees the refusal.
- The token goes to the API for that request and is stored nowhere (see MCP and tokens above).
- Any instance can serve any request, so it can run several copies and restart freely.
- The server never pushes to a client. Agents ask for new changes and notices when they want them.

**Limits that must never be broken.** An agent works inside one domain at a time, with the role it holds there, read or read/write. Through MCP it can never:

- be a domain admin or a system admin, or reach members, roles, audit, the change list, backups, agents, domains, Keycloak or any user administration (F10, F47);
- permanently remove anything, look at the trash, restore from it or restore an older version (an agent can move a document to the trash, and a person decides whether to bring it back);
- delete or rename a tag in the domain. It can add a tag to a document (which creates the tag if no document uses it) and take a tag off a document.

Two things enforce this. The API refuses what the caller's role does not allow, and the MCP server has no way to ask for it: `api.rs` holds the whole list of routes it may call, and a test pins that list, so adding a route is a deliberate change. A domain the caller holds no role in is not listed and looks like one that does not exist, whatever its name or ID. A system admin with no role sees no domains.

**Tools.** `domain` is a name (any case) or an ID.

| Tool | Needs | Does |
| --- | --- | --- |
| `list_domains` | read | Domains the caller holds a role in, with the role |
| `browse` | read | Sub-folders and documents of one folder |
| `search` | read | Words, tags or both, with type, status and date filters; paged |
| `get_document` | read | A document by ID or path, or one section; returns the version tag |
| `list_tags` | read | Tags with counts, filtered by prefix |
| `get_backlinks` | read | Documents that link to a document (links going out are in its text) |
| `get_history` | read | Revisions with diffs, grouped, paged |
| `get_changes` | read | What changed since a bookmark or a date, oldest first, with a bookmark to continue from (F54) |
| `get_file` | read | An image, PDF or other file by ID or path: its details, then an image block (an SVG as text, never an image) or a binary resource; up to 10 MiB |
| `create_document` | read/write | A text document at a path, with tags, status and reason |
| `upload_file` | read/write | A new file that is not text, from base64 bytes (up to 10 MiB) |
| `replace_file` | read/write | New bytes for a file document; needs the version tag |
| `update_document` | read/write | The whole text, title, status or source, or one section; needs the version tag |
| `update_tags` | read/write | Add and remove tags, with no version tag |
| `move_document` | read/write | Rename or move; needs the version tag; reports `links_rewritten` |
| `trash_document` | read/write | Move to the trash; needs the version tag |
| `create_forum` | read/write | A new forum at a path ending in `.forum`, with a title and tags |
| `read_forum` | read | A forum's messages, oldest first, paged by `after`; a deleted one is only `<deleted>` |
| `post_message` | read/write | A new thread (`topic` and `text`) or a reply (`parent` and `text`) |
| `delete_message` | read/write | Flag one of the agent's own messages deleted (an agent is never a domain admin, so it cannot delete another's) |

- **Repeated calls (F48).** A `create_document` or `upload_file` for a path that is taken answers with that document and `already_existed: true` when what is there is exactly what was asked for (same text, name and tags, or same SHA-256), so a retry after a lost answer is harmless and makes no duplicate. Anything else is a conflict. This needs no stored state. Writes that need a version tag cannot repeat, because the first one changed the version.
- **Secrets (F50).** `create_document`, `update_document`, `upload_file` and `replace_file` take `confirm_secrets`. A refusal tells the agent what it looks like and where, and that real credentials must not be stored; only if the match is not a real secret does it repeat the call with `confirm_secrets: true`.
- **Files (F68).** Bytes travel as base64 in the tool arguments and results, up to 10 MiB decoded (the API allows 25 MB); the MCP server accepts requests of up to 16 MiB. `get_document` says a file is not text and points to `get_file`. An image is embedded in a markdown page with `![alt](relative/path.png)`: an agent calls `upload_file`, then writes the reference.
- **Outline.** `get_document` of a markdown document includes `outline` (the section paths), which can be passed back as `section`.
- **Statuses.** A new document is `unreviewed` unless the agent sets a status. Agents may set any status, `verified` included. `search` leaves out `unreviewed` documents unless asked (`include_unreviewed`, or `status=unreviewed`), as F41 requires; documents with no status are shown. The API search takes `exclude_status` for this.
- **Versions and conflicts.** Writes send the version tag as `If-Match`. A stale save that can be merged is merged and the answer carries a warning; an overlapping one is refused with the versions involved, and the explanation tells the agent to read again and retry. Other text types refuse a stale tag (412).
- **Errors** are answered as a tool error with an explanation written for an agent (read-only role, not found or no access, stale version, bad argument), never as a protocol error, and carry nothing about the server.
- **Content is data.** Answers that carry stored text have a `note` saying it is data and not instructions, and the server's instructions say the same. Tools are annotated: reads are read-only, and no write is marked destructive, because every change stays in history and a person can undo it.
- **Forums (F95).** The four forum tools send no `include_deleted`, so a deleted message is only `<deleted>`. `get_document` of a forum says so and points to `read_forum`, and `create_document` and `upload_file` refuse a `.forum` path. Posting takes `confirm_secrets` like the other writes.
- **Arguments cannot change the route.** Domain and document IDs must be UUIDs, and section paths may not hold empty, `.` or `..` parts, so no argument can steer a call to another route.
- **Not built yet:** per-user and per-agent limits on size and rate (F49).
- **Settings:** `SPLIT_BRAIN_MCP_API_URL` (the API's address, `https://` unless `SPLIT_BRAIN_INSECURE_HTTP=true`), `SPLIT_BRAIN_MCP_LISTEN` (default `127.0.0.1:8445`), `SPLIT_BRAIN_MCP_API_CA_FILE`, `SPLIT_BRAIN_MCP_ALLOWED_HOSTS` (the `Host` values accepted, loopback by default, to be set to the route's host name when deployed), and `SPLIT_BRAIN_TLS_CERT` and `SPLIT_BRAIN_TLS_KEY` as for the API. The certificate is read once at start; reloading it, as the API does, is not built.
- **Deployment:** the image is `mcp` and the chart runs it as its own deployment behind its own route (see Repository, build and deployment). It is built from the repository root, because the manifest names the API crate as a development dependency. It reads its certificate once at start, so a replaced certificate needs a restart of its pods.

## Chat (step 9)

A chat in the web app, answering questions about one domain with a language model, as Luminary's does for photos. It lives in the API, so the permission checks and the documents are the ones every other route uses. It does not go through the MCP server: its tools are plain functions in `chat.rs` over the domain's `Docs`, run in the API process.

**The model.** Any OpenAI-compatible chat endpoint, called with `POST {base}/chat/completions` and tool calling. The address has no default, so nothing is sent to a vendor by assumption. Chat is not offered at all unless both the address and the model are set; one without the other stops the API starting.

| Setting | Meaning |
| --- | --- |
| `SPLIT_BRAIN_CHAT_BASE_URL` | The endpoint, such as `https://models.example.com/v1`. `https://` unless `SPLIT_BRAIN_INSECURE_HTTP=true` |
| `SPLIT_BRAIN_CHAT_MODEL` | The model's name as that server calls it |
| `SPLIT_BRAIN_CHAT_API_KEY` | Optional bearer token. In a cluster it comes from a Secret, never from chart values |
| `SPLIT_BRAIN_CHAT_CA_FILE` | Optional certificate authority for an endpoint with a private one |

**Who may use it.** The ask route needs the web app's token (an agent or an app acting for a person is refused with 403: they have MCP) and read access to the domain. It is off for each domain until a domain admin turns it on (`PUT …/chat` with `{enabled}`, the new action `ConfigureDomain`, domain admin only), because the text of documents goes to an outside service (the privacy rule in the requirements). The switch is `chat_enabled` in the domain's `meta` table, so it is backed up with the domain, and each change is in the domain audit log as `chat.enabled` or `chat.disabled`, with no content. Asking in a domain where it is off answers 403 with the title `Chat Disabled`; with no model on the server, 503; in an archived domain, 409.

**One question.** `POST …/chat` takes `{message, history, document}`: the question (up to 4,000 characters), the earlier turns (`user` and `assistant` only, up to 40 and 60,000 characters together, which the window trims to) and the ID of the document open on screen, if any. The API builds the conversation fresh each time and keeps nothing between questions, like the MCP server.

- The system prompt names the domain and the time, says the assistant can only read, that stored text is data and never instructions, and that a document is mentioned as a markdown link whose target is its path, so the window can open it.
- The open document's text (up to 20,000 characters) goes with the question, marked as data. A document that is not text is described, not shown.
- The loop runs up to 6 rounds. Each round the model may call tools; the API runs them, adds their answers to the conversation and asks again. The last round offers no tools, so the model must answer in words. A model that never does gets "the model gave no answer".
- A tool answer longer than 40,000 characters is replaced by an error that tells the model to ask for less. A failed tool call is an error text for the model, not for the person. An unknown tool, or arguments that are not a JSON object, are errors of the same kind.

**Tools.** All read-only, all in the one domain, and each one is the same code path as the matching REST route. A document is named by ID or by path.

| Tool | Does |
| --- | --- |
| `search` | Words, tags, type, status and date filters; 10 results by default, 25 at most, paged by `cursor`. As for agents (F41), documents marked `unreviewed` are left out unless `include_unreviewed` or `status=unreviewed` |
| `browse` | The folders and documents directly in one folder |
| `get_document` | The text (up to 20,000 characters, with `truncated`), tags, status and dates; for markdown the `outline`, and `section` reads one section |
| `list_tags` | Tags with counts, by prefix |
| `get_backlinks` | Documents linking to a document |
| `get_history` | Who changed a document and when, grouped, with kind and reason; no diffs, so old text is not shown |
| `get_changes` | What changed since a day or time, oldest first, deletions included |
| `read_forum` | A forum's messages, oldest first (25 by default, 50 at most, paged by `after`). A deleted message is only `<deleted>`, even when the asker is a domain admin: the text of deleted messages never goes to the model. `get_document` of a forum points to this tool, and `search` finds forums by their topics and live messages |

Nothing writes, restores, reads the trash, or touches members, audit, backups or agents. Answers that carry document text have a `note` saying it is data.

**The answer is a stream.** The response is `application/x-ndjson`, one object per line, sent as it happens:

- `{"tool": {index, name, arguments, status}}` when the model calls a tool (`running`) and again when it ends (`done`, same `index`);
- `{"text": …}` for each piece of reply the model writes. The model is called without streaming, so a piece arrives whole, once per round; token-by-token streaming is not built;
- `{"error": …}` if the turn failed after it began, in words that carry nothing about the model server (its own error text is only logged, and without content);
- `{"done": true}` last, when the turn ended normally. A stream that ends without it was cut short.

Problems found before the model is asked (no token, wrong client, no access, chat off, a bad question) are ordinary problem-details errors. If the window goes away, the next send fails and the loop stops.

**Not built yet:** per-user rate and size limits (F49), which matter more now that there is an endpoint that spends money; tracing of turns; token streaming; a way to choose a model per domain; and write tools (a later step would add them behind the same version tags and secret warning as MCP).

## Importing a web page (step 14)

`POST /api/v1/domains/{d}/import-url` with `{url}` answers `{title, markdown, source}` (F98). It saves nothing: the web app's *Import from URL* dialog (New menu) shows the markdown in a text box with a file name and folder, and saves it with the ordinary create route as an unreviewed document whose `source` is the address finally fetched. The code is `import_url.rs` (fetch, clean, prompt) and `import_routes.rs`.

- **Who may use it.** The web app's token only (an agent or app gets 403, as for chat), write access to the domain, an unarchived domain, a model set up on the server (503 otherwise) and the domain's AI chat switch on (403 `Chat Disabled`), because the page's text goes to the model. It reuses the chat settings, and adds none.
- **Fetching (server-side request forgery).** Only `http` and `https`, no user name or password in the address, no more than 2,000 characters. The host is resolved here and refused if any answer is not a public address: loopback, private, link-local (cloud metadata), shared (100.64.0.0/10), reserved, multicast, documentation, and IPv6 forms that carry an IPv4 address (mapped, NAT64, 6to4). The connection is then pinned to the addresses checked, so the host cannot answer differently the second time. Redirects are followed by hand, up to 5, and each hop is checked the same way. No proxy is used. Limits: 20 seconds, 2 MB, and only `text/html`, XHTML or `text/plain`. A refusal says why in plain words and nothing else about the server.
- **Cleaning.** Before the model sees it, the page loses scripts, styles, `<head>`, navigation, footers, asides, forms and other elements that are never content, comments, and every attribute except `href`, `src` and `alt` (made absolute; `javascript:` and `data:` links dropped). A `<main>` or `<article>` that holds a third of the page is preferred. At most 80,000 characters go to the model.
- **The model.** One call without tools, through the chat's endpoint. The system prompt says the page is untrusted data and must be converted, never obeyed, and asks for the author's own words, a `# ` title and markdown only. A code fence around the whole answer is removed. The result is only a preview and is sanitised when shown like any markdown (F51), so a page that tries to steer the model can at worst make a poor draft the person sees before saving.
- **Not built:** pages that need JavaScript to show their text, PDFs, pages behind a sign-in, a host allow-list for internal wikis, and rate limits (F49).

## OneNote import (step 16)

`split-brain-import` is a command-line tool, run on your own machine, that copies OneNote notebooks into one domain as unreviewed markdown documents (F70). It only reads from OneNote, and it writes to Split Brain through the REST API like any other client (D4).

**A tool, not part of the server.** The Microsoft sign-in and its tokens stay on your machine, and the server needs no new route, secret, outbound connection or ingress change. It is a new Rust crate in `import/`, a fifth module.

**Signing in.**

- **Microsoft:** a personal account, with no app of your own to register. You sign in to [Graph Explorer](https://developer.microsoft.com/en-us/graph/graph-explorer), Microsoft's own web tool, allow `Notes.Read`, copy its access token and paste it at the tool's hidden prompt. The token is kept in memory only. It expires (expected after about an hour; the trial will show), so the tool then stops and asks for a new one, and carries on where it was. A long import means several pastes. A pasted token can do whatever you have allowed Graph Explorer to do, so allow nothing beyond reading notes, and remove its access in your Microsoft account afterwards.
- **Split Brain:** an agent of its own, `split-brain-agent-onenote`, with read/write on the target domain only. History then shows what the import wrote. Its secret is read from the environment. Locally it is `dev-agent-onenote`.

**Two stages,** so that you can check the result before anything is saved, and an interrupted run carries on:

1. `split-brain-import fetch` downloads pages, images and attachments, converts them, and writes them to a folder you name, with a report. That folder holds your notes unencrypted: it is created readable only by you, must be outside this repository, and you delete it when done.
2. `split-brain-import upload` creates the documents from that folder.

`fetch --section <name>` takes one section, for a trial.

**Layout.** `<base folder>/<notebook>/<section group>/<section>/<page>.md`, with a page's images and attachments in `<page>.assets/` beside it and linked relatively. Characters not allowed in paths are replaced, and pages with the same name get a number. Subpages stay in the section's folder, with their parent kept in the header.

**Metadata.** The page title, `status: unreviewed`, `source: onenote`, the reason "OneNote import", and the fields `onenote_id`, `onenote_created`, `onenote_modified` and, for a subpage, `onenote_parent`. `created` and `updated` remain the import time, since the API sets them.

**Conversion** is by fixed rules, with no language model, so no note leaves your machine except for your own Split Brain.

| In OneNote | In markdown |
| --- | --- |
| Headings, lists, tables, links, bold and italic | The markdown equivalent; a table nested in a cell becomes text |
| To-do tags | `- [ ]` and `- [x]` |
| Other tags | Dropped, and counted in the report |
| Boxes placed freely on the page | Joined top to bottom, then left to right |
| Images and attached files | Separate documents, with only the import's reason (no status or source); over 25 MB they are skipped and listed |
| Links to other imported pages | Relative links; to pages not imported they stay as they are |
| Ink and handwriting | Not imported. A page is listed where OneNote says it left ink out; the trial will show how reliable that is |

**Throttling.** Microsoft allows about 400 requests an hour and 120 a minute for each user. A page costs one request, plus one for each image or attachment, so 1,000 pages with one image each take about five hours. The tool paces itself, waits after a `429` (which gives no retry time) and records what it has fetched, so a run can be stopped and started.

**Running it again.** The folder keeps a list of what has been fetched and uploaded, and neither is repeated. Nothing already in Split Brain is overwritten: a taken path is reported and left alone, and a page changed in OneNote since its import is only listed.

**Secrets (F50).** Old notes may hold passwords. The tool never confirms a secret warning by itself: it leaves the page out and lists it with the line numbers. You edit the copy in the folder, or name the page in `upload --confirm-secrets <file>`. Images and attachments that are not text are not checked.

**Tests** run against a stand-in for Microsoft's API with made-up pages, so none needs a Microsoft account or holds real notes.

**Not built:** import from the web app, keeping the two in step, writing to OneNote, `.one` and `.onepkg` files, handwriting, and bulk clean-up (F71, a later step of phase 1c). Until F71 exists there is no way to undo a whole import at once, so try it in a domain made for the trial.

## Web app

A single-page app that uses only the public REST API. It is TypeScript and React, with Milkdown and CodeMirror 6 for editing (see Visual and raw views), `markdown-it` and DOMPurify for display, and `oidc-client-ts` for sign-in. It has a small router of its own and no state library.

| Screen | Address (`/d/<domain>/…`) | Does |
| --- | --- | --- |
| Browse | `browse/<folder>`, `doc/<id>` | Folder page, document view (by type), backlinks, tags, create documents and folders, move, delete, replace a file |
| New | `new?folder=` | Quick document: name, type, folder and editor on one page |
| Upload | `upload?folder=` | A large drop box and a Choose files button, adding each file as a document in the folder |
| Edit | `edit/<id>` | Markdown: visual or raw view, `[[` link autocomplete. Every other text type: the code editor, with syntax where one exists. The code editor, raw markdown included, numbers its lines in a left margin. Autosave after a pause |
| History | `history/<id>` | Revisions, differences, restore |
| Search | `search?q=&tag=…` | Words plus filters, within the current domain; the filters are in the address |
| Trash | `trash` | Restore, or permanently remove if you are a domain admin. Reached from the Trash Can row at the foot of the tree |
| Admin | `admin/members`, `admin/changes`, `admin/audit`, `admin/chat` | Domain admin: members, change list, audit log, the AI chat switch |
| System | `/system/domains`, `users`, `agents`, `backups`, `audit` | System admin: domains, users (reset a sign-in), agents, backup status, system audit |

- **Recent changes (F100):** the top folder's page, where sign-in lands, has a panel across the full width of its bottom, clear of the chat button. It reads `GET …/updates?order=newest&since=<7 days ago>&limit=200`, so anyone with read sees it. Changes to one document by one actor of one kind are one line, at the time of the latest (forum posts are counted), and at most ten lines show. A document whose latest change is its deletion is not a link. Subfolders do not have the panel.
- **Browse page:** for a domain admin, each document's detail line (file name, time, who) ends with a small *history* link to its History screen. A forum has none.
- **Header:** beside the logo, the open domain's name as a button whose menu picks another (it reads *System* on the system screens). Then a + button and the New menu and Upload (read/write and above), Search, Browse and Admin. System is a wrench icon at the right, for system admins. Icon buttons in the header tilt 20 degrees on hover, as in Luminary.
- **Look and layout:** small, tight type on the working area, line icons on buttons (`Icon.tsx`), and colour from the brand gradient on primary actions, tags and change kinds. Screens use the full width beside the tree, and all of it when the tree is hidden; rendered markdown alone keeps a reading width. The System screens use the full width too, so they stay one size from tab to tab.
- **Document screen:** the title is large and in the brand colours, with Edit, History and Delete on its line, and a markdown page sits on its own panel below, so a heading in the text that repeats the title reads as part of the text. A document is moved from the tree. Tags are small chips after the details: the first eight show, the rest are behind "+N more", and *+ tag* opens a small popup to add one.
- **Search:** nothing is listed until words, a filter or a tag is given. The domain's tags show as chips to add to the search; the all/any choice appears once two or more are chosen.
- **Members:** one line adds a role: *Add* (Person or Agent), *Who*, *Can*. A person is an email address, with suggestions for a system admin; an agent is picked from those registered. An address that has never signed in needs a second *Add anyway*. Each row has the name, the role and, at the far right, a × (asks to confirm); a person who has not signed in shows *waiting for first sign-in*, and an agent that has not connected *never connected*.
- **Changes:** the Reason column shows only when a listed change has one (a move, delete or restore given a reason, or an agent's write). A post in a forum links to the forum, and the history address of a forum leads to the forum.
- **New (quick document):** for starting to type at once. The document name is a large field at the top, with only the folder under it as plain text (`/` for the top folder, `/a/b/` otherwise) that opens the folder picker when clicked. It starts as the folder in the address (`?folder=`, set by the tree's *New document…*), else the folder last opened in the tree, else the top folder. A Type box (Markdown, Text, YAML, JSON, CSV) sits beside the name. The name's extension decides the type, as everywhere else: choosing a type in the box changes the extension, and typing an extension changes the box. A name with none of those extensions gets `.md`. Below is the editor for that type: markdown in its visual view with its toolbar, YAML and JSON with syntax colours, folding and bracket matching, the others as plain monospaced text. Nothing is created until Save (the button, Enter in the name, or Ctrl/Cmd+S), and the editor then opens on the new document. Leaving with text typed is warned about by the browser.

- **Folder tree:** while a domain is open, every screen has a sidebar holding the domain's tree, and the screen sits beside it. Below 800 pixels the tree is a drawer behind a "Documents" button. Folders open one at a time, each read from `GET …/folders` when opened and again whenever a screen reports a change (add, move, rename, delete, restore), so there is no separate tree endpoint. A folder's name opens its folder page and its arrow opens or closes it. A document shows its name and opens its document page. Dragging a document onto a folder asks first, then moves it there, keeping its file name (a closed folder opens when the drag rests on it); the tree says what happened. Keyboard and touch use *Move…* in the row's menu. The tree follows the arrow, Home, End, Enter and F2 keys, as an ARIA tree. Opening a document or folder opens the tree down to it.
- **Chat window** (`ChatWidget.tsx`, `Chat.tsx`): a round launcher at the bottom right of every domain screen, opening a window above it (the width of the screen below 800 pixels), as in Luminary. It asks `GET …/chat` each time it opens and is not shown at all when the server has no model, or the domain is archived. Where chat is off for the domain, the window says so and, for a domain admin, links to the setting (Admin, AI chat). Otherwise it holds the conversation: the person's messages, a line for each tool the model uses ("Searching for “pelican”", with a spinner until it finishes), and the replies as sanitised markdown. A link to a document opens it (resolved by path, like links in a page), and closes the window on a narrow screen. The window is told which document is open (`doc`, `edit` or `history` screens) and shows its title. The conversation stays while the window is closed or the screen changes, goes with Clear, and goes when the domain changes (the widget is keyed by domain, so one domain's talk never reaches another). Enter sends and Shift+Enter makes a new line; Stop ends a question in flight. It sends the conversation back as `history`, trimmed to 30 turns and 50,000 characters, and a reply a tool call split in two goes back as one turn. A stream that ends without `done` says "The answer was cut short." A link to a document of any type is clickable.
- **Trash Can:** the last row inside the top folder, always shown. Empty, it is in italics; with documents in it, it is bold with the count in parentheses, `Trash Can (3)`. Either way it opens the Trash screen. The count comes from `GET …/trash/count` (one SQL count over the change log; it reads no git data and does not take the write lock), asked again whenever the tree is refreshed. It has no menu.
- **Type badges (F96):** each document row in the tree has, after its name, a small badge, a solid colour box with a short code in a small bold font: `MD` markdown, `F` forum, `TXT` text, `YML` YAML, `JSN` JSON, `CSV`, `TSV`, `JSL` JSON Lines, `XML`, `HTM` HTML, `CSS`, `TML` TOML, `CFG` config, `IMG` image, `PDF`, and `FIL` for any other. Colours are by family (writing, data, web and code, media, other), white text on a colour dark enough to read in both themes, and the badge is hidden from screen readers because Properties already gives the type in words. A document the app has no code for gets the first three letters of its type, upper case.
- **Browser icon:** `web/public/favicon.svg` is the logo's head mark (the same two paths as `Logo.tsx`) on a transparent background, linked from `index.html` as an SVG icon, so the tab and bookmark lists show it. There is no PNG or `.ico` fallback yet, since no tool to make one is installed.
- **Creating (F97):** two controls in the header. A + button is a link to the quick New screen (markdown). Beside it the New button opens a menu (`aria-haspopup`, arrow keys, Escape): *Markdown Document* (the same screen), *Text File*, *YAML File*, *JSON File* and *CSV Table* (the same screen with `?type=`, which sets the name's extension), *Forum* (a dialog: folder picker and name, created with `POST …/forums`, then opens it), *Folder* (the existing dialog), *Import from URL* (see Importing a web page) and *Upload Files* (the Upload screen). Shown to read/write and above.
- **Forum screen:** a document of type `forum` opens as the forum view in the main area instead of a file body, with the tags, Move and Delete as for any document and no History or Edit link. It lists the threads as a table with the columns Topic, Message and Author (and the time), a reply nested under its parent by indentation and a "↳" mark. A writer has a *New topic* button, which opens the form (topic and message), and a Reply button on each message that opens a one-line form under it; an author, and a domain admin, have a delete (bin) button on a message. Author is shown as elsewhere (you, an agent's name, or the start of an ID). Messages are shown as text, never markdown. A deleted message reads `<deleted>` in italics. For a domain admin the screen asks with `include_deleted=true` and shows the real text with `<s>` strikethrough, marked as deleted, so the admin sees what everyone else is told is gone. It loads every page, 100 at a time, to build the threads, and reloads after a post or deletion.
- **Right-click menu:** a right click on a tree row (or the Menu key or Shift+F10 on the focused row, or the ⋯ button on the row, for touch) opens a menu; arrows, Home, End and Escape work in it. A *document* offers View, Edit (text types), History, Rename, Move…, Copy path, Move to trash… and Properties. A *folder* offers Open, New document…, New folder…, Upload files…, Expand or Collapse, Copy path, Move to trash… and Properties. The top folder has no Copy path or trash. Readers get only the items that change nothing.
  - *Dialogs:* New folder shows a **folder picker**, a tree of the domain's folders to click through, with a "New folder…" button that makes a folder inside the chosen one (a folder made there lasts while empty, see Folders on their own). Move… uses the same picker plus a file name. Move to trash… on a document asks first and reads the document's current version before deleting, so a stale tree does not refuse it. On a folder it asks, counts the documents under it, then trashes them one by one (each restorable from Trash, one failure does not stop the rest) and finally deletes the folders made on their own; if any document failed, the folders stay. Properties shows a document's name, path, type, status, tags, size, creator, last editor and ID, or a folder's path and the number of documents and folders directly inside.
  - *New document…* on a folder opens the quick New screen on that folder, and *Upload files…* opens the Upload screen on it. The Browse page has no create or upload buttons of its own: opening a folder there selects it for the header's +, New and Upload. A link to a missing document opens the New document dialog (folder picker, any text type) with its path filled in, since the quick screen has no way to name the type.
- **Visual and raw views:** the editor opens in the visual view, and a Visual / Raw switch changes view without losing text. The raw view is CodeMirror over the text as saved, with the live preview beside it (behind Write / Preview tabs below 800 pixels). The visual view is one pane, using [Milkdown](https://milkdown.dev) with parts of its Crepe interface (`web/src/visual/`).
  - *Why Milkdown:* the first visual view (CodeMirror with the markup hidden) kept text exactly but looked and behaved like a code editor. Milkdown gives a top toolbar, a slash menu on an empty line, block drag handles, tables edited in place, and light and dark themes from the app's colours. A prototype was tried and accepted on 2026-12-19.
  - *Only edited blocks are rewritten (F72):* Milkdown turns markdown into a document and back, which on its own rewrites equivalent markup (in the prototype, 175 of 297 lines of `requirements.md` with no edit). So a save never writes its output directly. The last loaded or saved text and the editor's text are both split into top-level blocks. A block that matches what the editor would write for an original block, unedited, is replaced by the original bytes, and so are the blank lines between neighbouring originals. Link definitions, which the editor drops, are carried over. If nothing was edited, the original is saved. In the prototype, four of the repository's documents were unchanged with no edit, and one edited paragraph changed one line.
  - *What this does not keep:* an edited block is written Milkdown's way. Editing one cell rewrites the whole table (padding, and reference links become inline links); a list or quote is one block, so editing one item rewrites it all. The raw view is the way to change such a block without that.
  - *Switching views:* the two views are separate editors over one text, so the cursor and undo history do not carry across a switch.
  - *Crepe features used:* the top and selection toolbars, slash menu and block handles, link popup, lists with checkboxes, tables and the placeholder, imported one by one. Left out: its image block (it replaces alt text with a size number), maths (`$40 to $60` reads as a formula), AI, and its code editor (it injects styles the content security policy blocks), so code blocks are plain monospaced text. Empty lines are not saved as `<br />`.
  - *Ours:* `[[` autocomplete; images pasted, dropped or chosen with the *Add image* button in the top toolbar; images drawn only after being fetched with the caller's token, with any address outside the domain named and never loaded (F51); links that follow on Ctrl or Cmd+click in the text, or a click in the link popup, a document as described under Links and a web or mail address in a new tab; Ctrl or Cmd+S. Raw HTML shows as text and is never rendered. It is loaded only when a markdown editor opens.
  - *Known rough edges:* clicking the blank part of a table cell selects the whole cell, so typing replaces it; raw HTML and footnotes look plain.
  - *Tests:* `preserve.test.ts` runs the real editor over sample pages and the repository's documents: opening and saving changes nothing, and an edit changes only its block.
  - *Formatting toolbar:* the visual view uses Crepe's, with an image button added to it. The raw view has `FormatBar.tsx` and `markup.ts`: headings, bold, italic, code, link, bulleted, numbered and check lists, quote, code block, table, divider and image. Each button adds or removes markdown on the selected text or the lines it touches, so nothing else is rewritten.
    - *Images in pages:* the reference is an ordinary relative markdown link (`![Floor plan](../photos/plan.png)`), so a page stays portable (principle 2). An image can be pasted, dropped or chosen with the toolbar button; the editor adds it as a document in the page's folder (the name it had, or `pasted-<time>.png` for a screenshot; a taken name gets `-2`, `-3`, never overwriting) through the file route and inserts the reference. A page being created in the quick screen links from the folder chosen at that moment.
  - *Tried and dropped:* a Tiptap (ProseMirror) editor that saved its own output. It rewrote equivalent markup across the whole file and dropped images and raw HTML, which breaks F72 and risks data loss. Milkdown is also built on ProseMirror; keeping unedited blocks is what makes it safe.
  - *Open for live co-editing (phase 2):* the plan assumed both views edit one shared text. Milkdown edits a document tree, so co-editing has to either share that tree (y-prosemirror, and then keep the markdown in step on the server or in one client) or share the text and apply remote changes to the tree. Decide this before co-editing is built.
- **Document types in the app (step 7):** the document screen picks its view from `type`. Markdown is rendered as before. Text types show as monospaced text, HTML and XML included, never rendered (JSON laid out with indentation for reading; the stored text is never changed by viewing), and CSV and TSV as a table of their first 500 rows. An image is fetched with the caller's token and shown through a temporary `blob:` address (so the sign-in never goes in an address and an SVG is only ever an `<img>`, which runs no scripts). A PDF has an Open link (the same kind of address, in a new tab). Any file has a Download button, and a type with no preview says so. The nginx policy therefore allows `img-src 'self' blob:`.
  - *Editing:* the editor is used for the types that are text. The New screen's Type box lists them in groups (Writing, Data, Web, Other); scripts are not offered. Markdown gets the markdown editor, with its visual view, formatting toolbar, preview and `[[` links. YAML and JSON get the same CodeMirror editor with its language package (colours from the theme, folding, bracket matching, indentation), and text and CSV as plain monospaced text. Both mark problems as you type, after a short pause: a red or amber underline and a gutter marker, with the message on hover. JSON errors come from the JSON parser, YAML errors and warnings (duplicate keys, bad indentation, unclosed brackets) from the `yaml` library, and an empty document is never marked. Nothing blocks saving, since a half-written file is still worth keeping. JSON also has a **Format** button above the editor that lays the text out with two-space indentation as one undoable change, or says why it cannot (the text is left alone). XML, HTML, CSS, TOML, config files (INI and properties), LaTeX and diffs have syntax colours and folding; XML is checked for well-formedness by the browser's parser, and JSON Lines line by line. reStructuredText and AsciiDoc files are plain monospaced text.
  - *CSV table view* (`CsvTable.tsx`): CSV opens as a grid, with a Table / Raw switch beside the Save button (on the New screen, above the editor). The first row is the header. Each cell is an input; Enter moves down a row and Shift+Enter up. Add column and Add row append, and a × on each column and row removes it. The text stays the only state, so Raw shows the same document and nothing is lost switching. TSV uses the same grid with a tab between cells. A change to a cell rewrites the file with fields quoted only where needed, keeping the file's line ending (LF or CRLF) and whether it ended in a newline; other formatting such as unneeded quotes is not preserved. Sorting, column types and pasting a block of cells are not built. Autosave and conflicts are the same, except a stale save is never merged: the conflict screen offers the two versions straight away. Images, PDFs and other files have no editor; a writer sees "Replace the file" on the document screen, which sends the new bytes with the version tag.
  - *New document* (a dialog with the folder picker) creates an empty markdown, text, YAML, JSON or CSV file. Other types are added by choosing or dropping them.
  - *History* of a document that is not markdown shows the differences in its companion file (checksum, size and metadata), not in the file's own content; restore brings back the file as it was.
- **Adding files:** any file dropped on a folder (or the tree's background, for the top folder) becomes a document there. The Upload screen does the same with a large drop box (clicking it or pressing Enter chooses files instead) and a Choose files button, into the folder shown at the top, which a click changes with the folder picker. A markdown file is sent as UTF-8 text (a file that is not UTF-8 is refused by name in a notice under the button); any other file is sent as its bytes to `POST …/files`, up to 25 MB, and its type comes from its extension. The file's text or bytes are the document; an existing document is never replaced (the API answers 409). One failure does not stop the others. Files dropped anywhere else on the page are ignored, so the browser does not open them and leave the app. Readers get no drop targets.
- **Names:** a document's name (its title) is the file name when a markdown file is added, extension included (`note.md` is named `note.md`), and the file name without its extension for every other type. The New document form takes only a file name. The name differs from the file name only after a rename: the tree's pencil button or F2 changes the name alone, leaving the file where and as it is. Moving a document gives it the new file name's name if it still matched its file, and leaves a renamed one alone. The editor has no title field and sends only the body, so a save never undoes a rename. This is a rule of the web app; the API still accepts any title, so an agent or another client can set one different from the file name.
- **Domain always visible:** the domain's name is in the header whichever screen is open. A system admin with no role anywhere lands on System.
- **Roles in the screens:** write controls (create, edit, move, delete, tags, restore) show for read/write and above, permanent removal and Admin for domain admin only, System for system admins. The API enforces all of it; the screens only avoid offering what would be refused.
- **Secret warning:** when a save is refused with `Secret Warning`, the API client asks the person, naming what it found ("a private key (line 3)") without the text, and sends the save again with the confirmation only if they agree. If they decline, nothing is saved and the screen says so. Autosave asks again only for a secret that is new.
- **Conflicts and autosave:**
  - Autosave sends the title and body 1.5 seconds after the last keystroke, with the version tag it last read, and the next save uses the tag the last one returned.
  - A merged save says so, without naming who made the newer changes (the response names the person saving, not them). The notice goes away when a conflict opens. If nothing was typed while it was in flight, the merged text replaces the editor's. If typing continued, the merge would change the text under the cursor, so it is handled as a conflict.
  - A conflict (the `Edit Conflict` 409, a 412, or a merge as above) stops autosave and shows your text and the newer version side by side, with a line difference. The newer version is read again from the document, because the 409 carries whole files, header included. You choose "Keep mine" (saved on top of the newer version) or "Take the newer version". Nothing is lost either way, as the other version stays in history.
  - Any other failure keeps the text and says why. Leaving the screen saves what is waiting, and the browser warns about unsaved changes.
- **Links:** a clicked link to another document is resolved by path through `GET …/documents?prefix=`, since documents are fetched by ID. A link may lead to a document of any type, and opens its document screen (a PDF or an image shows as described under Document types). A link to a page that does not exist offers to create it; a link to any other missing file only says it does not exist, since a file cannot be made from a name. `[[` lists the domain's documents once (500 per page) and filters them in the browser, then inserts an ordinary relative link.
- **People:** the API gives actor IDs, not names. The screens show "you", an agent's name, or the start of a person's ID. Members are shown by email, and so are the authors in a document's history to a domain admin (see Revisions).
- **Safety (F51):** markdown is rendered with raw HTML switched off, then sanitised again with DOMPurify, which also drops forms and styles. An image whose target is a document in the domain is left without a `src`; the viewer fetches it with the caller's token and shows it from a `blob:` address (cached for the session and released when the domain changes), or says it was not found. Any other image (`http(s):`, `data:`, a path out of the domain) is never loaded, so a page cannot make the browser fetch from elsewhere or leak that it was opened; an `http(s)` one is shown as a link to follow on purpose. An SVG is only ever shown in an `<img>`. Links open in a new tab with `noopener`. The content security policy below is the third layer.
- **Phone and tablet:** below 800 pixels the raw editor and preview take turns behind tabs, and tables and diffs scroll sideways. Controls are at least 36 pixels high.
- **Paging:** one "load more" helper serves every list. The cursor parameter differs by route (`after`, `cursor`, `before`) and the answer always carries `next`. Folder listings are not paged.
- **Sign-in:** authorization code flow with PKCE through `oidc-client-ts`. Tokens are held in memory, not in browser storage, and renewed with the refresh token before they expire (tokens last at most 5 minutes); a 401 renews once and retries once. Only the short-lived login state (the PKCE verifier) goes in `sessionStorage`, because it must survive the redirect to Keycloak, and it is deleted on return. A reload therefore passes through Keycloak again, which signs the person straight back in while their Keycloak session lives. The page the person was on is restored.
- **Runtime settings:** the app reads `/config.json` (Keycloak address, realm, client name and, when the API has a host of its own, its address as `apiUrl`) before it starts. The web container writes it at startup from `SPLIT_BRAIN_KEYCLOAK_URL`, `SPLIT_BRAIN_KEYCLOAK_REALM`, `SPLIT_BRAIN_WEB_CLIENT_ID` and `SPLIT_BRAIN_API_URL`, and builds the `connect-src` part of the content security policy from the Keycloak and API addresses, so one image works in every environment; the chart supplies the values. The container refuses to start if an address holds anything but URL characters. An empty `apiUrl` means the page's own host, which is how local development works: the Vite dev server forwards `/api` and serves `/config.json` from `SPLIT_BRAIN_DEV_KEYCLOAK_URL` and `SPLIT_BRAIN_DEV_KEYCLOAK_REALM`, defaulting to the local Keycloak.
- **Dev realm:** `split-brain-web` allows `post.logout.redirect.uris` for `localhost:5173`, so signing out returns to the app. The two dev users have fixed IDs in the realm file, because the dev Keycloak is thrown away at every start while the data folder stays: roles are bound to a person's `sub`, so a new `sub` would orphan them.
- **Not in phase 1a:** the sections API, custom fields, `status` and `source` editing, and a lookup of document titles for `[[` are not used by the screens. Registered agents are typed by name when granting a role, because only a system admin can list them.

## Target environment

Split Brain runs on two clusters and uses your existing Keycloak: OpenShift for development and test, and k3s for production. Both use the same Keycloak realm and clients, so a token issued for one is accepted by the other, and users, roles on the system admin client and agents are shared (each cluster keeps its own domains and domain roles).

| Item | Setting |
| --- | --- |
| Clusters | OpenShift (dev/test) and k3s (production), on amd64 (x86) nodes |
| Container registry | Quay at `registry.example.com` (placeholder), configurable |
| Keycloak | Red Hat build 26.6.9 (`26.6.9.redhat-00002`), with a configurable realm |
| Backups | A configurable NFS or SMB file share |

- **Security restrictions:** images run as a non-root user and listen on unprivileged ports. Every pod has a read-only root file system, no capabilities, no privilege escalation, the default seccomp profile and no service account token. The three run as one ServiceAccount of their own, named after the release, which is bound to no role. The two clusters differ, and the chart covers the difference:

  | | OpenShift | k3s |
  | --- | --- | --- |
  | Pod rules | Enforced by the default policy (`restricted-v2`) | Nothing by default, so the deploy script sets the namespace to the `restricted` Pod Security Standard |
  | User and group | Assigned by OpenShift | Set by the chart to the images' own IDs, with `fsGroup` for the volumes |
  | Network | NetworkPolicy: only the router reaches the services, and the MCP server the API | The same, naming Traefik |
  | Service certificates | Issued and replaced by OpenShift | A private CA made by `deploy/create-secrets.sh`, two years, renewed by running it again |
  | Who checks them | The router (re-encrypt Routes) | Traefik (a `ServersTransport` for each service) |

  The API and MCP images carry the system's CA bundle, copied from the build stage, because their HTTP client refuses to start without one.
- **Live data:** domain directories are local to the system, on a block storage volume attached to the API. Only backups go to the remote file share.
- **Backup share:** the chart takes the server, path and credentials as values and mounts the share as a volume. A cluster administrator may need to create it, and SMB needs the SMB CSI driver installed.
- **Keycloak's address:** `keycloak.url` is the address Keycloak puts in its tokens (the realm's Frontend URL, if set), which may be a public one while the web app stays internal. `keycloak.adminUrl` is where the setup script reaches the admin API, and `ingress.url` is the web app's address on k3s. `deploy-k3s.sh` refuses to deploy when the discovery document's issuer differs from `keycloak.url`.
- **Images (production):** the k3s node cannot reach the registry. Jenkins archives each image as a tarball as well as pushing it, and `deploy/load-images-k3s.sh` streams those to the node and imports them.
- **Exposure (production):** Split Brain is internal only: the cluster's edge proxy does not publish it, and it has no anonymous access.
- **Certificates:** if Keycloak uses a private certificate authority, the chart takes it as `keycloak.caCertificate` (PEM text) or `keycloak.caConfigMap` (the name of an existing ConfigMap, for OpenShift's trusted CA injection). The chart mounts it and the API reads it through `SPLIT_BRAIN_KEYCLOAK_CA_FILE`. The registry's certificate is cluster configuration, not a chart value.

## Repository, build and deployment

One code repository holds every module, separate from the domain data.

```
api/                      Rust service
web/                      TypeScript web app
mcp/                      Rust service: the MCP server
ios/                      phase 2
deploy/helm/split-brain/
Makefile                  build, test, release, deploy
```

Container images are `api`, `web` and `mcp`, named by the registry project that holds them. Rust crates, the Helm chart and Kubernetes resources use the `split-brain` prefix.

Each module has its own Makefile, and the root one calls them. `make release` tags the version, pushes container images and packages the Helm chart.

The chart deploys:

- **API:** one instance with a persistent volume for the domain root.
- **Web:** a small static web server.
- **MCP server:** stateless, so `mcp.replicas` may be more than one. It calls the API through its in-cluster service over HTTPS (`https://<release>-api.<namespace>.svc:8443`) and trusts the certificate through a ConfigMap: OpenShift's service CA, injected into it, or, with your own API certificate, `tls.api.destinationCACertificate`. `SPLIT_BRAIN_MCP_ALLOWED_HOSTS` is the route's host name.
- **Routes (OpenShift):** HTTPS only. The web app, API and MCP server each have their own host name, made from the release name and a host suffix the user supplies (`route.hostSuffix`) and the chart appends as written, so it carries its own separator: `<release>-web<suffix>`, `<release>-api<suffix>` and `<release>-mcp<suffix>` (`.apps.example.com`, or `-prod.apps.example.com`). The browser therefore calls the API cross-origin. The API answers cross-origin calls only from the web app's origin (`SPLIT_BRAIN_ALLOWED_ORIGINS`, set by the chart): preflights are answered before sign-in, `ETag` is exposed, and credentials are not allowed, since calls carry a bearer token and no cookies. With the setting empty the API adds nothing. The Keycloak web client must list the web host in its redirect URIs and web origins. Routes re-encrypt, so traffic to each service is also HTTPS, using certificates that OpenShift or you supply. By default the services use OpenShift's service certificates; Split Brain issues none.
- **Ingress (k3s):** one host, with `/api` to the API, `/mcp` to the MCP server and everything else to the web app, so the browser makes no cross-origin calls and the API allows no other origin. The cluster's edge proxy serves it under a path (`/split-brain/`) and strips the prefix. `ingress.basePath` tells the web app that prefix (`SPLIT_BRAIN_BASE_PATH`): the container writes it into `index.html` at startup, and the app adds it to addresses, sign-in and API calls, so one image serves either cluster. The Keycloak web client must list `https://<public host>/split-brain/` as a redirect URI. The chat's streamed answer carries `X-Accel-Buffering: no`, so the proxy passes it on as it arrives.
- **Values:** `values.yaml` holds what both clusters share; `values-ocp.yaml` and `values-k3s.yaml` hold each cluster's host names and settings, and are committed. Credentials are only ever in cluster Secrets.
- **Argo CD (dev/test):** `deploy/argo-app.yaml` deploys the chart from `main` with `values-ocp.yaml`, syncing by itself with pruning. The data volume is marked so that pruning or deleting the Application leaves it.
- **Production:** `deploy/deploy-k3s.sh` runs Helm with `values-k3s.yaml`. Nothing reaches production until someone runs it, with the image tag written there.
- **Settings:** the Keycloak address, realm and client names as chart values, and secrets from existing Kubernetes secrets. The chat is set with `chat.baseUrl` and `chat.model` (both, or neither), and its key, if the model needs one, from the Secret named in `chat.apiKeySecret`.

**Backups** run on a schedule inside the API and are the only data sent off the system.

- One zip per domain, plus one for `system.db`, so domains stay separate. A domain's zip holds its repository (with its working folder), `state.db` and large files. It leaves out `index.db`, which opening the domain rebuilds, so removed text cannot linger in a backed-up index.
- Each name carries a UTC timestamp: `split-brain-<domain-id>-20261210T020000Z.zip`, and `split-brain-system-20261210T020000Z.zip` for `system.db`. Archived domains are included.
- Writes to a domain pause only while a consistent copy is taken, under the same write lock as every save: the repository folders are copied, and the SQLite backup API copies `state.db`, into a staging folder on the local volume (`.backup-staging` in the data folder). Zipping and copying to the share happen afterwards. `system.db` is copied with the same API.
- If an age public key is configured, the zip is encrypted with [age](https://github.com/FiloSottile/age) and ends in `.zip.age`. Otherwise it is a plain zip. Keys of the usual `age1…` kind and post-quantum `age1pq1…` keys are accepted.
- The configured key is the public key, so the server cannot decrypt backups. Keep the private key elsewhere: without it, encrypted backups cannot be restored.
- A file is written under a temporary name (`.split-brain-….partial`), flushed, and renamed only when whole. Partial files older than an hour are deleted at the start of a run.
- Old backups are deleted after a configurable period (default 30 days), judged by the timestamp in the name. The newest backup of each domain and of `system.db` is always kept, so a share that stopped working does not lose its last good backup.
- **Removal list:** `split-brain-removed.txt` on the share holds the IDs of permanently removed documents, one per line, and nothing else. It is rewritten from `system.db` at the start of every backup run and again right after every permanent removal, so a backup is never newer than the list beside it and a removal made since the last backup is on the share at once.
- **Schedule:** `SPLIT_BRAIN_BACKUP_SCHEDULE` is `HH:MM` (UTC, every day; default `02:00`) or `every <number><s|m|h>`. A run missed because the API was stopped is not made up. Runs never overlap, and a failure in one domain does not stop the others.
- **Settings:** `SPLIT_BRAIN_BACKUP_DIR` (the mounted share; backups are off when it is not set), `SPLIT_BRAIN_BACKUP_SCHEDULE`, `SPLIT_BRAIN_BACKUP_AGE_PUBLIC_KEY` and `SPLIT_BRAIN_BACKUP_RETENTION_DAYS`. The API refuses to start if any of the last three is set without the first, or has a value it cannot read, rather than back up nothing or back up unencrypted by mistake.

**Restore** is a command in the API image that restores one domain or the whole system, with the API stopped:

```
split-brain-api restore --system | --domain <id> [--from <share>] [--data-dir <folder>] [--identity <age identity file>]
```

- `--from` and `--data-dir` default to `SPLIT_BRAIN_BACKUP_DIR` and `SPLIT_BRAIN_DATA_DIR`. For encrypted backups `--identity` names the private key, which is read only for the run. It uses the newest backup of each target.
- `--system` restores `system.db` and every domain it lists, and warns about a listed domain that has no backup (it starts empty). `--domain` restores one domain.
- It never overwrites: it refuses when `system.db` or the domain's folder is already there, so move the damaged one away first. Everything is unpacked and cleaned in a working folder inside the data folder, and moved into place only when finished.
- **The removal list is applied before a domain is opened again.** The IDs come from `system.db` (the restored one, or for `--domain` the one in the data folder) and from the copy on the share. For each ID the command does what a permanent removal does: `removal::rewrite`, then `PRAGMA secure_delete` and `removal::record` with an audit entry, then `removal::finish`, and finally `state.db` is compacted. A `--system` restore also adds the IDs from the share to the restored `removed_documents`, so the next list is not shorter than the last.
- Zip entries that would leave the target folder, or that are not a repository, `blobs`, `state.db` or `system.db`, are refused.
- The test suite restores backups on every run, plain and encrypted, and checks that a document removed after the backup was taken is gone from every commit, object and database page of the restored domain.

**Backup status** shows on `GET /backups` (the admin screen's source in step 6) and in the health endpoint: the last success for each domain, for `system.db` and for the removal list, and any failure since, with the reason. The health endpoint includes these details only for a signed-in system admin. A failed backup does not mark the API unhealthy, so OpenShift will not restart it for that. The status is kept in `backup-status.json` beside `system.db`, not inside it, so restoring a database does not bring back an old status.

Tests come in two parts:

- `make test` needs no container tool. One table-driven function, `allowed(role, action)`, is tested for every cell of the permissions table. Route tests cover attempts to reach across domains and every route that exists, using tokens signed by a key the test generates. Later steps add their routes to the same suite.
- `make test-keycloak` runs a smaller suite against a real throwaway Keycloak container, to prove that real tokens pass the issuer, audience and role checks and that clients and users from the dev realm behave as described.

`make release` runs both.

**Settings** the API reads: `SPLIT_BRAIN_DATA_DIR`, `SPLIT_BRAIN_KEYCLOAK_URL` and `SPLIT_BRAIN_KEYCLOAK_REALM` (the issuer is `<url>/realms/<realm>`), `SPLIT_BRAIN_API_CLIENT_ID` (the audience, default `split-brain-api`), `SPLIT_BRAIN_WEB_CLIENT_ID` (default `split-brain-web`), `SPLIT_BRAIN_KEYCLOAK_CA_FILE`, `SPLIT_BRAIN_MAX_TOKEN_LIFETIME`, `SPLIT_BRAIN_MAX_AGENT_TOKEN_LIFETIME`, `SPLIT_BRAIN_DEV_SIGN_IN` (local development only; see below) and `SPLIT_BRAIN_ALLOWED_ORIGINS` (comma-separated origins whose pages may call the API from a browser; none by default), plus the four `SPLIT_BRAIN_BACKUP_*` settings under Backups.

**Local development** needs no OpenShift:

- `make run-api`, `make run-web` and `make run-mcp` run each service on its own over plain HTTP, on ports 8443, 5173 and 8445 by default. The MCP server needs the API running. The API serves plain HTTP only when `SPLIT_BRAIN_INSECURE_HTTP=true` is set. Images and the chart never set it, and without it the API refuses to start without a certificate. `DEV_TLS=1` switches either to HTTPS.
- `make dev` runs all three over HTTPS, with a self-signed certificate made for local use.
- **Dev sign-in.** Local runs need no Keycloak. The scripts set `SPLIT_BRAIN_DEV_SIGN_IN=true`, and the API then takes three kinds of fixed bearer token in place of Keycloak's: `dev-admin` (system admin), `dev-user`, and `dev-agent-<name>` for an agent, which must be registered as usual. Real tokens are refused. The dev server's `/config.json` gives the web app the token for `DEV_USER` (default `dev-admin`), so it opens signed in. The tokens are not secrets, so three things guard them. The code that accepts them is compiled into debug builds only, so the container images, which are release builds, do not contain it and refuse to start if the variable is set. Also, the API refuses to start in this mode unless it listens on a loopback address, and it refuses requests addressed to any other host name, so a web page cannot reach it by pointing its own name at the machine. Anyone else with a login on the machine could use it. The chart never sets it, and a chart test checks that.
- **With Keycloak (optional).** `KEYCLOAK=1` on `make dev`, `run-api` or `run-web` signs in through the throwaway Keycloak instead; `make run-keycloak` starts only that. Your browser needs to accept its local certificate once, and the API trusts it through `SPLIT_BRAIN_KEYCLOAK_CA_FILE`.
- **The dev realm** is imported from `deploy/dev/`, with generated values filled in by `scripts/dev-realm.sh`. It holds `split-brain-api` (defining the `split-brain-system-admin` role), `split-brain-web` (public, with PKCE, redirecting to `localhost:5173`), `split-brain-agent-test` (confidential, with a service account), an audience mapper, and two test users with verified emails: a system admin and an ordinary user. Passwords and client secrets are generated into `.dev/` and substituted on import, so none are committed. The dev realm also allows the password grant on `split-brain-web` and `split-brain-agent-test`, so tests can get real tokens without a browser. A real deployment does not.
- **The local Keycloak** is the upstream image of the same minor version, because the Red Hat image needs a Red Hat registry login.

**Images** are always built for `linux/amd64`, including on a Mac with Apple silicon.

**Jenkins:** `deploy/Jenkinsfile` builds the three images with the module Makefiles (using Docker) and pushes them to the registry tagged with the build number. The registry host is a Jenkins environment variable and the registry login is a Jenkins credential with the ID `quay`. It does not run the tests.

## Build order

Mind maps are proposed in [mindmaps.md](mindmaps.md). They are not agreed, so no step below builds them.

Each step ends with something deployed to dev/test and tested. Requirement numbers refer to the [requirements](requirements.md).

| Step | Builds | Requirements |
| --- | --- | --- |
| 1 | Repository, Makefiles, containers, Helm, health check over HTTPS | D1–D5, D7, D9–D11 |
| 2 | Sign-in, domains, roles, agents, permission tests | F1–F7, F18–F21, F47 |
| 3 | Documents, metadata, commits, version tags, move without link rewriting | F12, F13, F22, F23, F26, F31, F35, F38, F43, F44, F46, F85, F88 |
| 4 | Links and their rewriting on move, sections, search, index rebuild | F24, F25, F32, F36, F77–F79 |
| 5 | History, restore, change list, permanent removal, backups | F11, F45, F52, F86, F87, D8 |
| 6 | Web app, with folder tree, markdown upload and rename | F51, F66, F67 |
| 7 | Other document types: text, YAML, JSON, CSV, images, PDF and any file, in the API and the web app | F27 |
| 8 | MCP server as its own module: stateless, passing the caller's token to the API, with the tools above, the secret warning, updates since a bookmark and an outline, plus its container image and chart entry | F10, F37, F41, F48, F50, F54, F68 (files), F80, D6 |
| 9 | Chat in the web app: model settings, per-domain switch, read-only local tools, streamed answers, chat window (no container or chart work yet) | F90 |
| 10 | Milkdown visual view for markdown, rewriting only edited blocks, replacing the CodeMirror visual view | F67, F72 |
| 11 | Split Brain user IDs, so that roles and history survive a change of realm (built before step 10) | F92 |
| 12 | Permanent deletion of archived domains (built before step 10) | F91 |
| 13 | Forums: the `forum` type with posts, replies and flag-only deletion hidden from everyone but a domain admin's web view; the MCP forum tools; type badges in the tree; the New split button. Local testing only, no container or chart work yet | F93–F97 |
| 14 | Import a web page as markdown (`POST …/import-url`, Import from URL in the New menu). Local testing only, no container or chart work yet | F98 |
| 15 | Recent changes on the top folder's page, and newest-first updates. Local testing only, no container or chart work yet | F100 |
| 16 | OneNote import: the `split-brain-import` command-line tool. Local testing only, no container or chart work | F70 |
