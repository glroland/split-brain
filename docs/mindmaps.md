# Split Brain: mind maps (proposal)

**Status: draft, for discussion. Not agreed and not scheduled.** Nothing here is in the [requirements](requirements.md) or the build order in the [design](design.md). Those two documents still win where this one differs. Written 2026-12-23.

**Waiting on:** more content in the system (see Before starting).

## The idea

A person asks for a mind map of the documents in a domain. AI drafts a first pass, and the person refines it by chat or by hand. A domain can hold several maps, so a map is a document type and not a single feature of the application. Over time, reviewed maps become the basis of a knowledge graph that agents use.

## Why it is shaped this way

- **A content type** gets history, permissions, move, trash and backup from what documents already have, and allows several maps with different angles.
- **A graph drawn as a mind map.** A mind map is a tree; a knowledge graph is many-to-many with typed relationships. Storing only a tree would mean converting it later.
- **Provenance and review.** An unchecked AI graph looks authoritative and is partly wrong, so agents get only what a person accepted.
- **A map is a curated view, not the graph itself.** Two maps can disagree. The combined graph is derived later, and can be rebuilt.

## Goals and limits

- A person starts every creation and refresh. Nothing is generated or updated on its own.
- The first agent use (proposed) is finding the documents relevant to a task.
- Not included: maps across domains (F4), a graph database, or agents writing to maps.

## Format

A `name.mindmap` file of readable JSON, with the companion metadata file that other non-markdown types have. It is readable without Split Brain (principle 2). An illustration, not a fixed schema:

```json
{
  "version": 1,
  "scope": { "folder": "projects", "tags": [] },
  "purpose": "How the home infrastructure fits together",
  "nodes": [
    { "id": "n1", "label": "Backups", "note": "", "origin": "ai", "status": "accepted",
      "sources": [{ "document": "019f3a7c-...", "version": "9ab3..." }] },
    { "id": "n2", "label": "Backup plan", "document": "019f3a7c-...", "origin": "human", "status": "accepted" }
  ],
  "edges": [
    { "id": "e1", "from": "n2", "to": "n1", "type": "part of", "primary": true,
      "origin": "human", "status": "accepted" }
  ],
  "rejected": []
}
```

- A node is a concept, or a link to a document by its permanent ID, so renames do not break it.
- Edge types: `part of`, `related to`, `depends on`, `supersedes`.
- A node has at most one primary edge to its parent; those edges form the tree. Other edges show as cross-links. Cycles in the tree are refused.
- `status` is `proposed` or `accepted`. Sources name the document version that supported an item, so changed sources can be marked.
- Positions are not stored. The app lays the map out.

## Workflow

1. **Create:** choose the whole domain, a folder or tags, and optionally give a purpose.
2. **First pass:** extract concepts from each document, cached by version, then group them. Show progress and allow cancel.
3. **Size:** aim for about 50 nodes and three levels. Expand a branch on request.
4. **Review:** accept or reject single items or whole branches.
5. **Refine:** chat proposes operations (add, rename, move, merge, remove). The map previews them, and you apply them. The save is yours, so chat stays read-only (F90).
6. **Refresh:** proposes changes only. It never overwrites edits or offers a rejected item again.

## Access for agents

MCP returns a map as a text outline with document IDs, accepted items only unless more is asked for. Map labels are searchable. All of it is data, never instructions.

## Safety rules

- Generation and chat refinement need the domain's AI switch. Document text is data, never instructions, and the model's output is accepted only if it fits the schema.
- Deleted forum messages never reach the model or a map.
- Permanently removing a document (F11) also removes what was drawn from it, including from the history of maps.
- Items from unreviewed documents are marked, so a map does not make them look verified.

## Build slices

Each slice is usable on its own.

1. **The type:** create, view, edit by hand, search, MCP read.
2. **First pass:** generation, progress, accept and reject.
3. **Chat refinement and refresh.**
4. **Graph:** rebuilt in `index.db` from accepted edges, links (F32) and typed relationships (F33), with queries.

## Before starting

- Enough real material: suggested, one domain with 100 or more documents on related subjects.
- A throwaway first pass on that material is good enough to be worth correcting. This is the biggest risk, so do it before slice 1.
- Five real agent tasks written down, to test whether a map helps find the right documents.
- The open questions below are answered.
- This proposal is agreed, then moved into the requirements (new `F` numbers), the design and the build order.

## Open questions

Each has a proposed answer in brackets.

1. Are forum messages a source? [Not in the first version.]
2. Are images and PDFs sources? [By title and tags only.]
3. Can two people edit one map at once? [No: refuse the outdated save.]
4. Can you add your own edge types? [Not at first.]
5. How is removed text scrubbed from a node with several sources? [Delete its label and note, and regenerate from the rest.]
6. Is the name "mind map", given that it stores a graph? [Yes.]
7. How are a map's earlier versions shown? [As normal text differences at first.]

## Notes for whoever builds it

Read the requirements, the design and `CLAUDE.md` first. The code pointers below were true on 2026-12-23.

- **Forums are the closest precedent** for a type with its own routes: `api/src/forum.rs`, `api/src/docs/forums.rs`, `api/tests/forums.rs`, `web/src/screens/Forum.tsx`, and "Forums (step 13)" in the design. Searching the code for `forum` shows the places a new type touches, including `document.rs`, `docs.rs`, `index.rs`, the MCP tools, the New menu and the tree badge.
- **Model calls:** `api/src/chat.rs`. The web page import (`api/src/import_url.rs`) shows a preview that the person saves.

Work that has no precedent yet, to design before the slice that needs it:

- **Scrubbing on removal** (slice 1 for the format, slice 2 at the latest): `api/src/removal.rs` removes a document's own paths from history. Removing text from inside the history of *other* files is new.
- **Long-running generation** (slice 2): chat streams one answer. There is no job that reports progress, survives a closed window or can be resumed.
- **Drawing the map** (slice 1): choose a layout library that works under the content security policy and on iPhone and iPad.
