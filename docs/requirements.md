# Split Brain: requirements

## Purpose and principles

Split Brain is a knowledge base that a person and their AI agents both read and write. It closes a gap: note apps such as OneNote are hard for agents to use, and agent data stores are hard for people to browse.

1. **Nothing is agent-only.** Everything an agent stores can be read and edited by a person.
2. **Data outlives the app.** Content stays in plain, documented formats that are usable if the system disappears.
3. **Every change is attributed and reversible,** whether a person or an agent made it. The exceptions are permanent removal and deleting an archived domain, both by an administrator.
4. **One backend, many clients.** The web app, MCP server and other apps follow the same rules.
5. **Agent context comes first.** When designs conflict, favour agent use, without breaking principle 1.

**Not goals for now:** offline use, editing the files directly outside the system, handwriting input, and building or running agents. The system is a tool that many agents can use. The one exception is the web app's chat (F90): a read-only assistant with a fixed set of tools, not an agent that acts on its own.

## Users and use cases

You are the first user. The system supports more users, with roles set per domain, alongside the agents and AI apps they authorise. It may become a product later.

| ID | Who | Use case |
| --- | --- | --- |
| U1 | Agent | Gather the relevant context for a task, with sources |
| U2 | Agent | Record what it learned, decided or did, as a note you can read |
| U3 | AI app you build | Use Split Brain as its context store through an API |
| U4 | You | Capture a note quickly |
| U5 | You | Organise and browse notes as a wiki, following links |
| U6 | You | Find something by words or by meaning |
| U7 | You | See what an agent changed and undo it |
| U8 | You | Take all your data elsewhere |
| U9 | You | Bring in old OneNote notes, clean them up and analyse them |

A typical loop: you write project notes, an agent reads them before working, then records its findings. You review and correct them, and the next agent run starts from the corrected version.

## Core concepts

Documents and their metadata live in files, and search and link indexes can be rebuilt from them. Roles, audit records and the change log live in databases that backups protect.

```mermaid
flowchart TB
    accTitle: People and agents share one set of files through one backend
    you[You] --> web[Web and iOS apps]
    agents[AI agents] --> mcp[MCP server]
    apps[AI apps you build] --> api[Direct API calls]
    web --> backend
    mcp --> backend
    api --> backend
    backend["<b>REST API</b><br/>Permissions, change history, links, search"]
    backend --> files["<b>Documents of every type</b><br/>The source of truth, with history<br/>Usable without the system"]
    backend --> index["<b>Search and link index</b><br/>Rebuildable from the files<br/>Safe to delete"]
```

| Concept | Meaning |
| --- | --- |
| Document | Anything stored, with a permanent ID and common metadata. A note or wiki page is a markdown document. |
| Field | Metadata in a markdown header or companion file, such as type, tags, status or verified date |
| Link | A connection between documents, optionally typed (for example "supersedes" or "part of") |
| Domain | The top-level boundary, such as work or personal, with its own members, roles, files and history |
| Type | What a document is, such as markdown, JSON, image or file; it decides how it is shown, edited and searched |
| Revision | One saved change: who, when, what and optionally why |
| Actor | A user, a named agent or an app |

## Functional requirements

Phase 1a makes the system usable for your own note-taking, and 1b brings in agents. Phases are defined under Phased scope.

### Domains and access

Domains sit at the root of the system and keep material such as work and personal apart. Keycloak handles sign-in; the system holds the domain roles.

| ID | Requirement | Phase |
| --- | --- | --- |
| F1 | A system admin creates, renames and archives domains, and becomes a domain admin of each one they create; an archived domain is read-only and left out of search | 1a |
| F2 | Every document and revision belongs to exactly one domain | 1a |
| F3 | Each user has a role per domain: read, read/write or domain admin | 1a |
| F4 | Content stays in its domain: by default, links, search, context requests and activity never reach across domains | 1a |
| F5 | Users sign in through an existing Keycloak installation (OAuth and OpenID Connect), with any method it provides | 1a |
| F6 | The system stores domain roles and enforces them on every request; Keycloak identifies the caller and designates system admins | 1a |
| F7 | Agents and apps have their own Keycloak credentials, which administrators create, disable and rotate in Keycloak | 1a |
| F8 | Moving a document to another domain is a deliberate, recorded action needing write access to both | 2 |
| F9 | A person can explicitly search several domains they have access to at once | 2 |
| F10 | Every MCP call is authenticated and limited to the caller's roles; MCP gives no access to Keycloak or user administration | 1b |
| F11 | A domain admin can permanently remove an item from history and indexes; the removal is recorded without the content | 1a |

### Repositories and storage

Each domain has its own local git repository.

| ID | Requirement | Phase |
| --- | --- | --- |
| F12 | Each domain's documents, metadata, history and search index are separate from every other domain's | 1a |
| F13 | A new domain gets a local git repository under a configured root directory | 1a |
| F14 | Large files are kept with their domain but outside git history; every version is retained, backed up, exportable and removable | 1b |
| F15 | A domain can be linked to a hosted git repository | Later |
| F16 | Hosted repository credentials are set per domain, stored encrypted and never shown again | Later |
| F17 | If a hosted repository is unreachable or has changed, work continues locally, the problem is reported and nothing is silently overwritten | Later |
| F86 | Restore one domain or the whole system from backup, with permanently removed items kept removed | 1a |
| F87 | Admins see when each backup last succeeded and whether the latest one failed | 1a |
| F88 | Databases and document formats are versioned, so a new release can upgrade existing data | 1a |

### Roles and permissions

Access is denied unless a role grants it, and the same rules apply to people, apps and agents.

| Action | Read | Read/write | Domain admin | System admin |
| --- | --- | --- | --- | --- |
| Read, search and view history | Yes | Yes | Yes | No |
| Create, edit, move and delete | No | Yes | Yes | No |
| Restore deleted items and old versions | No | Yes | Yes | No |
| Permanently remove | No | No | Yes | No |
| View a domain's audit log and change list | No | No | Yes | No |
| Export a domain | No | No | Yes | No |
| Assign roles in a domain | No | No | Yes | Yes |
| Turn AI chat on or off for a domain | No | No | Yes | No |
| Create, rename and archive domains | No | No | No | Yes |
| Permanently delete an archived domain | No | No | No | Yes |

A system admin has no access to content without also holding a domain role. Creating a domain gives them the domain admin role there, which can be removed like any other.

| ID | Requirement | Phase |
| --- | --- | --- |
| F18 | System and domain admins assign, change and remove roles from the app's admin screen | 1a |
| F19 | A role change or removal made in Split Brain takes effect on the next request; disabling a user in Keycloak, or removing their system admin role there, takes effect within 5 minutes, and disabling an agent or replacing its secret there within 8 hours, because tokens that live longer are refused | 1a |
| F20 | An app or agent acting for a user can do only what both it and that user are allowed to do | 1a |
| F21 | Changes to roles and domains are recorded in an audit log that admins can view | 1a |
| F91 | A system admin can permanently delete an archived domain, with its documents, history, roles, domain audit log and backups; the deletion is recorded without content and survives a restore | 1a |
| F92 | Moving to another Keycloak realm keeps everyone's roles and history: a person is found again by verified email | 1a |
| F99 | When adding a role, an admin picks an agent from those registered, and is warned and asked to confirm before granting a role to an address that has never signed in. Agents that have never connected are marked. Split Brain has no access to Keycloak's user list, so it does not prove an account exists there; a grant gives access only to someone Keycloak signs in | 1a |

### Documents

Everything stored is a document, and its type decides how it is shown, edited and searched.

| ID | Requirement | Phase |
| --- | --- | --- |
| F22 | Every document has a permanent ID, domain, type, creator, tags, links and history | 1a |
| F23 | Create, read, update, move and delete documents; deleted ones disappear from view but stay recoverable | 1a |
| F24 | Read and edit a single section of a markdown document without rewriting the rest | 1a |
| F25 | Renaming or moving a document never breaks links | 1a |
| F26 | Content stays in its native format, with metadata in the markdown header or a companion file | 1a |
| F27 | Text, YAML, JSON, CSV, image and PDF types join markdown; unknown types are stored and downloadable. The editor for markdown is used only for markdown; each other type has its own view, and files that cannot be edited can be replaced | 1a |
| F28 | JSON documents are shown readably and edited by field path | 1b |
| F29 | JSON documents can be checked against an optional schema | 2 |
| F30 | New types can be added without converting existing documents | 1b |
| F31 | Metadata fields include type, tags, source and status; users can add their own | 1a |
| F32 | Links between documents, with backlinks | 1a |
| F33 | Typed relationships, and queries such as "everything that depends on X" | 2 |
| F34 | Templates per document type, such as meeting, decision or project | 2 |
| F35 | Documents can be marked unreviewed, verified, stale or superseded, and agents see the status | 1a |
| F85 | Organise documents in folders, including empty ones that you make and delete; no folder or file name can reach outside its domain | 1a |
| F93 | A forum is a document type for short messages that people and agents exchange, instead of whole documents. It sits in the folder tree like any file and opens in the main view as a list of topic, message and author. A new thread has a topic; a message may name one parent message, so replies nest | 1b |
| F94 | Deleting a forum message only flags it. Everyone, and every route including MCP and chat, sees just `<deleted>` in its place, with no text, author or topic. A domain admin using the web app still sees the message, struck through. A message is deleted by its author or by a domain admin | 1b |
| F95 | MCP offers a forum's tools: create a forum, read its messages, post a message and delete one, under the same limits as other writes (F89) | 1b |
| F96 | Each document in the folder tree carries a small type badge in a solid colour box: `MD` for markdown, `F` for a forum, and a short code for each other type | 1a |
| F97 | The header has a + button that starts a markdown document at once, and a New button whose menu lists the things that can be made: a markdown document, text, YAML, JSON and CSV files, a forum, a folder, Import from URL (F98) and Upload Files | 1a |
| F98 | Import a web page as a markdown document: give a web address, and the AI keeps the page's main content (no menus, adverts or search) as markdown, shown for you to edit before it is saved as an unreviewed document that names its address as the source. Only public web addresses are fetched, and it needs the AI switch that chat needs | 1b |
| F100 | The first screen after sign-in is the top folder of a domain. It shows, across the full width at the bottom, the last week's changes in that domain, newest first: the document, what was done, who did it (person or agent), when, and the reason if one was given. Anyone who can read the domain sees it | 1b |

### Finding and agent access

| ID | Requirement | Phase |
| --- | --- | --- |
| F36 | Search by words within a domain, filtered by tag, type, status and date | 1a |
| F37 | MCP server covering search, read, create, edit, link and history | 1b |
| F38 | A documented, versioned REST API offering every operation | 1a |
| F39 | Search by meaning | 2 |
| F40 | Context request: relevant material for a task within a size limit, citing each source document | 2 |
| F41 | Unreviewed documents are left out of agent search and context unless asked for | 1b |
| F42 | Suggested links and tags that you accept or reject | 3 |
| F77 | Each domain has its own set of tags; a tag used in one is never visible from another | 1a |
| F78 | List a domain's tags with the number of documents using each, optionally filtered by prefix | 1a |
| F79 | Find documents by one or more tags, matching any or all, alone or combined with word search and other filters | 1a |
| F80 | Agents can list tags, search by tag and add or remove tags through MCP | 1b |
| F89 | Through MCP, an agent works in one domain at a time, as read or read/write, and can never administer anything, permanently remove anything, view the trash or restore from it (it can move a document to the trash), or delete or rename a tag (it can add a tag to a document and take one off) | 1b |
| F90 | The web app has a chat that answers questions about the open domain with a language model, using local read-only tools (search, browse, read, tags, links, history, changes) run with the asker's own role. It is off for each domain until a domain admin turns it on, and is not offered when the server has no model set up | 1b |

### History and safety

A revision is one saved change; rapid saves by the same author are grouped into one.

| ID | Requirement | Phase |
| --- | --- | --- |
| F43 | Each revision records who, when, what and an optional reason | 1a |
| F44 | Each document records its creator and last editor; an app acting for a user records both | 1a |
| F45 | View differences between versions and restore any of them | 1a |
| F46 | An outdated markdown edit is merged automatically if the changes do not overlap; otherwise it is refused for the author to resolve, never silently overwritten | 1a |
| F47 | Each agent has its own identity, limited to chosen domains and to read or write; an agent is never a domain admin | 1a |
| F48 | A repeated request does not create duplicates | 1b |
| F49 | Size and rate limits apply to each user and agent | 1b |
| F50 | Saving or importing something that looks like a password or key raises a warning first | 1b |
| F51 | Imported and agent-written content is sanitised before display | 1a |
| F52 | Domain admins see all changes in their domain, filtered by date range and author | 1a |
| F53 | System admins see changes across domains as who, when, where and what kind, without titles or content | 1b |
| F54 | List changes, including deletions, to a domain or document since a date or bookmark | 1b |
| F55 | Agents propose changes that wait for your approval, set per domain or agent | 3 |

### Collaboration and notices

| ID | Requirement | Phase |
| --- | --- | --- |
| F56 | An open document updates live, highlighting what an agent changed | 2 |
| F57 | You and agents edit the same document at once, with edits merged and each showing where they work | 2 |
| F58 | Comment on a passage to make a request that any permitted agent can pick up, answer and act on | 2 |
| F59 | Undo an agent's changes from a live session without losing yours | 2 |
| F60 | Live edits reach the files within seconds and appear in history as readable revisions | 2 |
| F61 | Users subscribe to documents; creators are subscribed automatically and anyone can unsubscribe | 2 |
| F62 | Creating or updating a document can notify named users, groups or agents, with a message | 2 |
| F63 | Each recipient has an inbox of notices and comment requests, limited to members of the domain | 2 |
| F64 | The iOS app notifies you of others' changes to subscribed documents and of new notices, including changes by agents acting for you | 2 |
| F65 | Repeated edits are grouped into one notification, which carries no document content | 2 |
| F81 | Users subscribe to a daily or weekly email digest of updates for each domain they can read, and can unsubscribe at any time | 3 |
| F82 | A digest covers one domain, lists document titles, who changed them, when and a link, without content, and is not sent if nothing changed | 3 |
| F83 | Access is checked when each digest is sent, and a domain admin can turn digests off for a domain | 3 |

A notice is information for the receiving agent, never an instruction it must follow.

### Apps, import and export

| ID | Requirement | Phase |
| --- | --- | --- |
| F66 | Web app to browse and follow links, working well on iPhone and iPad | 1a |
| F67 | Write markdown in the web app with live preview, or in a visual view that hides the markup and has a formatting toolbar, and switch to the raw text at any time | 1a |
| F68 | Attach and display photos and files (files are documents from phase 1a, see F27). An image in the domain can be embedded in a markdown page with a relative link, is shown in both the page and the visual editor, and can be pasted, dropped or chosen into the editor, which stores it beside the page | 1a |
| F69 | Export a whole domain, with documents, metadata and history, in one step | 1b |
| F70 | Import OneNote notes as unreviewed documents, never deleting anything in OneNote | 1c |
| F71 | Tag, move and delete many documents at once | 1c |
| F72 | Visual editor that needs no markup and leaves blocks you did not edit exactly as they were (first form in 1a, see F67, including showing images) | 2 |
| F73 | Quick capture from phone and browser | 2 |
| F74 | Native iOS app for iPhone and iPad | 2 |
| F75 | Find text inside photos and scans | 3 |
| F76 | Embedded video, linked first and self-hosted later | 3 |

## Modules, build and deployment

Five modules are built in one git repository, each in its own subdirectory.

| Module | Role | Deployed as |
| --- | --- | --- |
| REST API | Holds the rules; the only part that reads and writes domain repositories | Container |
| Web interface | Browse, edit and administer | Container |
| MCP server | Agent access, working through the REST API | Container |
| Import tool | Copy OneNote notes into a domain, through the REST API | Command-line tool on your machine |
| Native iOS app | Note-taking, browsing and notifications on iPhone and iPad | iOS app |

| ID | Requirement |
| --- | --- |
| D1 | Makefiles provide build, test and release for every module |
| D2 | The web interface, REST API and MCP server each ship as a container |
| D3 | Deployment is automated with Helm, kept in `deploy/helm` |
| D4 | The web interface, MCP server and iOS apps never touch domain repositories directly |
| D5 | The code repository is separate from the domain repositories that hold content |
| D6 | The MCP server is stateless: it keeps no sessions or data, so any instance can serve any request |
| D7 | Deployment targets OpenShift for development and test and k3s for production, each keeping that cluster's security rules, with a configurable container registry and Keycloak realm |
| D8 | Domain directories are local to the system; timestamped zip backups, one per domain, go to a configurable NFS or SMB share, encrypted if a key is configured |
| D9 | The whole system runs on a developer machine, without OpenShift or Keycloak, using a dev sign-in that works only on the machine itself; a throwaway Keycloak can be added to check real sign-in. Each service can also be run alone, over plain HTTP if asked for by name |
| D10 | Container images are built for amd64 |
| D11 | Certificates are supplied by the cluster or managed outside the application; on k3s a deployment script makes them |

The import tool is run by hand, so it has no container (D2), and it too never touches domain repositories directly.

The application is called Split Brain. Modules, container images, the Helm chart, Keycloak clients and Keycloak roles are named with the `split-brain` prefix.

## Quality requirements

Durability and portability matter most; the speed and size figures are proposed targets.

| Area | Requirement |
| --- | --- |
| Portability | With the system gone, documents, metadata, links and large files are readable using ordinary tools |
| History portability | Past versions and authorship can also be read without the system |
| Open formats | Markdown with a standard header; media in common formats; extracted text saved alongside |
| Rebuild | Search and link indexes can be deleted and rebuilt from the files with no loss |
| Backup | Automatic copies off the server at least daily (proposed), with a tested restore |
| Security | HTTPS required for every connection, authentication on every request except the health check, revocable agent credentials; the one exception to HTTPS is running the API and web app on a developer machine, which must be asked for by name |
| Content safety | Imported and agent-written content is treated as data, never as instructions |
| Privacy | Outside AI services are off for each domain until you enable them |
| Operations | Versioned API, logging and health checks |
| Performance | Search results within 1 second at 10,000 documents (proposed) |
| Availability | Online only, running on a server |
| Growth | Several users with different roles can share a domain |

## Phased scope

Each phase ends when the system proves itself in daily use, not when a feature list is complete.

| Phase | Delivers | Done when |
| --- | --- | --- |
| 1a. Core | Sign-in, domains, roles, markdown documents, links, word search, history, REST API, simple web app | You take real notes in it |
| 1b. Agent access | MCP, other document types, changes since, export, safety limits, the web chat | An agent uses your notes for a real task |
| 1c. Move in | OneNote import and bulk clean-up | Your OneNote material is imported and checked |
| 2. Smarter and collaborative | Search by meaning, context requests, visual editor, quick capture, live co-editing, iOS app, notices | You no longer open OneNote for new notes |
| 3. Richer | Video, text in photos, suggested links, agent proposals, email digests | Set once phase 2 has been in use |

A decision on turning this into a product fits after phase 2, when there is real usage to judge.

## Assumptions and open questions

The design rests on these assumptions; correct any that are wrong.

- The system is the only thing that writes the files, and you work through its apps.
- Agents write directly from the start; history and undo are the safety net until proposals arrive.
- Video can wait until phase 3. Photos of handwritten pages can be attached like any photo.
- The backend is written in Rust.
- Keycloak's support for MCP sign-in has gaps to check ([Keycloak MCP guide](https://www.keycloak.org/securing-apps/mcp-authz-server)).
- A system administrator manages domains but sees no content without a role in that domain. They get one in the domains they create.
- The first MCP and API clients are apps you write; fitting existing agent products can wait.
- OneNote notes can be imported through [Microsoft's OneNote API](https://learn.microsoft.com/en-us/graph/onenote-get-content); how well handwriting and large notebooks come across needs a trial.
- The first system admin is set up in Keycloak at installation.
- Permanent removal rewrites repository history, but copies in older backups survive until they expire.
- The system connects to an existing Keycloak installation; the Helm deployment does not install it.
- Little of the OneNote content is handwritten, and much of it will need cleaning up after import.
- Keycloak verifies users' email addresses.
