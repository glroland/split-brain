import { type FormEvent, useEffect, useState } from "react";
import { ApiError } from "../api";
import { moveDocument } from "../documentActions";
import { useDomain, useSession, useTree } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { Link, Problem } from "../Link";
import { encodePath } from "../links";
import { FileBody, ReplaceFile, TextBody } from "../FileView";
import { MarkdownView } from "../MarkdownView";
import { ForumBody } from "./Forum";
import { folderOf, isTextKind } from "../names";
import { useOpenPath } from "../openPath";
import { navigate } from "../router";
import { canWrite, type DocumentFull, type Summary } from "../types";

export function DocumentView({ id }: { id: string }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const base = `/d/${domain.id}`;
  const docUrl = `/domains/${domain.id}/documents/${id}`;
  const { stamp, changed, reveal } = useTree();
  const { data: doc, error, setData } = useLoad(
    async (signal) => (await api.request<DocumentFull>("GET", docUrl, { signal })).data,
    [docUrl, stamp],
  );
  const where = doc?.path;
  useEffect(() => {
    if (where !== undefined) reveal(folderOf(where));
  }, [where, reveal]);
  const backlinks = useLoad((signal) => api.get<Summary[]>(`${docUrl}/backlinks`, { signal }), [docUrl]);
  const [notice, setNotice] = useState<string>();
  const [problem, setProblem] = useState<Error>();

  const openPath = useOpenPath(setNotice);
  async function open(path: string) {
    setProblem(undefined);
    try {
      await openPath(path);
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  if (error) {
    return error instanceof ApiError && error.status === 404 ? (
      <p>That document does not exist, or it has been deleted. <Link to={`${base}/trash`}>Look in the trash</Link>.</p>
    ) : (
      <Problem error={error} />
    );
  }
  if (!doc) return <p role="status">Loading…</p>;
  const folder = folderOf(doc.path);

  return (
    <article>
      <nav className="crumbs">
        <Link to={`${base}/browse/${encodePath(folder)}`}>← {folder || domain.name}</Link>
      </nav>
      <div className="doc-head">
        <h1>{doc.title}</h1>
        <div className="actions">
          {canWrite(domain) && isTextKind(doc.type) && (
            <Link to={`${base}/edit/${doc.id}`} className="button primary">
              <Icon name="edit" />
              Edit
            </Link>
          )}
          {doc.type !== "forum" && (
            <Link to={`${base}/history/${doc.id}`} className="button">
              <Icon name="history" />
              History
            </Link>
          )}
          {canWrite(domain) && <Manage doc={doc} docUrl={docUrl} onMoved={setData} onNotice={setNotice} onChanged={changed} />}
        </div>
      </div>
      <div className="doc-meta">
        <p className="meta">
          {doc.path} · updated {when(doc.updated)} by {actorLabel(doc.updated_by, me)}
          {doc.updated_via && ` via ${doc.updated_via}`} · created by {actorLabel(doc.created_by, me)}
          {doc.status && <span className={`badge ${doc.status}`}>{doc.status}</span>}
          {doc.source && <span className="badge">source: {doc.source}</span>}
        </p>
        <Tags doc={doc} docUrl={docUrl} onChange={setData} />
      </div>
      {notice && <p role="status">{notice}</p>}
      {problem && <Problem error={problem} />}
      {doc.type === "markdown" ? (
        <MarkdownView source={doc.body} from={doc.path} onOpen={open} />
      ) : doc.type === "forum" ? (
        <ForumBody doc={doc} docUrl={docUrl} />
      ) : isTextKind(doc.type) ? (
        <TextBody doc={doc} />
      ) : (
        <FileBody doc={doc} docUrl={docUrl} />
      )}
      {canWrite(domain) && doc.type !== "markdown" && doc.type !== "forum" && !isTextKind(doc.type) && (
        <ReplaceFile doc={doc} docUrl={docUrl} onSaved={setData} />
      )}
      {doc.type === "markdown" && (
        <section aria-label="Backlinks">
          <h2>Linked from</h2>
          {backlinks.data?.length ? (
            <ul>
              {backlinks.data.map((link) => (
                <li key={link.id}>
                  <Link to={`${base}/doc/${link.id}`}>{link.title}</Link>
                </li>
              ))}
            </ul>
          ) : (
            <p className="meta">No other document links here.</p>
          )}
        </section>
      )}
    </article>
  );
}

/** How many tags show before the rest are folded away. */
const TAGS_SHOWN = 8;

function Tags({ doc, docUrl, onChange }: { doc: DocumentFull; docUrl: string; onChange: (doc: DocumentFull) => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const [text, setText] = useState("");
  const [error, setError] = useState<Error>();
  const [adding, setAdding] = useState(false);
  const [all, setAll] = useState(false);
  const shown = all ? doc.tags : doc.tags.slice(0, TAGS_SHOWN);

  async function change(add: string[], remove: string[]) {
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("PATCH", `${docUrl}/tags`, { body: { add, remove } });
      onChange(data);
      setText("");
      setAdding(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <div className="tags">
      {shown.map((tag) => (
        <span key={tag} className="tag">
          <Link to={`/d/${domain.id}/search?tag=${encodeURIComponent(tag)}`}>{tag}</Link>
          {canWrite(domain) && (
            <button type="button" aria-label={`Remove tag ${tag}`} onClick={() => void change([], [tag])}>
              ×
            </button>
          )}
        </span>
      ))}
      {doc.tags.length > TAGS_SHOWN && (
        <button type="button" className="tag" onClick={() => setAll(!all)}>
          {all ? "show fewer" : `+${doc.tags.length - TAGS_SHOWN} more`}
        </button>
      )}
      {canWrite(domain) && (
        <span className="tag-add">
          <button type="button" className="tag add" aria-expanded={adding} onClick={() => setAdding(!adding)}>
            + tag
          </button>
          {adding && (
            <form
              className="popover"
              onSubmit={(event) => {
                event.preventDefault();
                if (text.trim()) void change([text], []);
              }}
              onKeyDown={(event) => event.key === "Escape" && setAdding(false)}
            >
              <input autoFocus aria-label="New tag" value={text} onChange={(event) => setText(event.target.value)} placeholder="new tag" />
              <button type="submit" disabled={!text.trim()}>
                Add
              </button>
            </form>
          )}
        </span>
      )}
      {error && <Problem error={error} />}
    </div>
  );
}

function Manage({
  doc,
  docUrl,
  onMoved,
  onNotice,
  onChanged,
}: {
  doc: DocumentFull;
  docUrl: string;
  onMoved: (doc: DocumentFull) => void;
  onNotice: (text: string) => void;
  onChanged: () => void;
}) {
  const { api } = useSession();
  const domain = useDomain();
  const [mode, setMode] = useState<"move" | "delete" | null>(null);
  const [path, setPath] = useState(doc.path);
  const [reason, setReason] = useState("");
  const [error, setError] = useState<Error>();

  async function run(event: FormEvent) {
    event.preventDefault();
    setError(undefined);
    try {
      if (mode === "move") {
        const { doc: moved, said } = await moveDocument(api, domain.id, doc, path, reason);
        onMoved(moved);
        onChanged();
        onNotice(said);
        setMode(null);
      } else {
        await api.request("DELETE", docUrl, { version: doc.version, query: { reason } });
        onChanged();
        navigate(`/d/${domain.id}/browse/${encodePath(folderOf(doc.path))}`);
      }
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section aria-label="Manage" className="manage">
      {mode === null ? (
        <>
          <button type="button" onClick={() => setMode("move")}>
            <Icon name="move" />
            Move
          </button>
          <button type="button" className="danger-hover" onClick={() => setMode("delete")}>
            <Icon name="trash" />
            Delete
          </button>
        </>
      ) : (
        <form onSubmit={run} className="popover">
          {mode === "move" && (
            <label>
              New path (the name follows the file name unless it was renamed)
              <input value={path} onChange={(event) => setPath(event.target.value)} required />
            </label>
          )}
          <label>
            Reason (optional)
            <input value={reason} onChange={(event) => setReason(event.target.value)} />
          </label>
          {mode === "delete" && <p>Deleting moves this document to the trash, where it can be restored.</p>}
          {error && <Problem error={error} />}
          <button type="submit">{mode === "move" ? "Move" : "Confirm delete"}</button>{" "}
          <button type="button" onClick={() => setMode(null)}>Cancel</button>
        </form>
      )}
    </section>
  );
}
