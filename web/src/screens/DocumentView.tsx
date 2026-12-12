import { type FormEvent, useEffect, useState } from "react";
import { ApiError } from "../api";
import { useDomain, useSession, useTree } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { encodePath } from "../links";
import { FileBody, ReplaceFile, TextBody } from "../FileView";
import { MarkdownView } from "../MarkdownView";
import { folderOf, isTextKind, stem } from "../names";
import { navigate } from "../router";
import { canWrite, type DocumentFull, type Moved, type Summary } from "../types";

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

  async function open(path: string) {
    setProblem(undefined);
    try {
      const page = await api.get<{ items: Summary[] }>(`/domains/${domain.id}/documents`, {
        query: { prefix: path, limit: 5 },
      });
      const found = page.items.find((item) => item.path === path);
      if (found) navigate(`${base}/doc/${found.id}`);
      else if (canWrite(domain)) {
        const folder = path.split("/").slice(0, -1).join("/");
        navigate(`${base}/browse/${encodePath(folder)}?new=${encodeURIComponent(path)}`);
      } else setNotice(`${path} does not exist.`);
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
      <h1>{doc.title}</h1>
      <p className="meta">
        {doc.path} · updated {when(doc.updated)} by {actorLabel(doc.updated_by, me)}
        {doc.updated_via && ` via ${doc.updated_via}`} · created by {actorLabel(doc.created_by, me)}
        {doc.status && <span className={`badge ${doc.status}`}>{doc.status}</span>}
        {doc.source && <span className="badge">source: {doc.source}</span>}
      </p>
      <Tags doc={doc} docUrl={docUrl} onChange={setData} />
      <p className="actions">
        {canWrite(domain) && isTextKind(doc.type) && <Link to={`${base}/edit/${doc.id}`}>Edit</Link>}
        <Link to={`${base}/history/${doc.id}`}>History</Link>
      </p>
      {notice && <p role="status">{notice}</p>}
      {problem && <Problem error={problem} />}
      {doc.type === "markdown" ? (
        <MarkdownView source={doc.body} from={doc.path} onOpen={open} />
      ) : isTextKind(doc.type) ? (
        <TextBody doc={doc} />
      ) : (
        <FileBody doc={doc} docUrl={docUrl} />
      )}
      {canWrite(domain) && doc.type !== "markdown" && !isTextKind(doc.type) && (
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
      {canWrite(domain) && <Manage doc={doc} docUrl={docUrl} onMoved={setData} onNotice={setNotice} onChanged={changed} />}
    </article>
  );
}

function Tags({ doc, docUrl, onChange }: { doc: DocumentFull; docUrl: string; onChange: (doc: DocumentFull) => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const [text, setText] = useState("");
  const [error, setError] = useState<Error>();

  async function change(add: string[], remove: string[]) {
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("PATCH", `${docUrl}/tags`, { body: { add, remove } });
      onChange(data);
      setText("");
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <div className="tags">
      {doc.tags.map((tag) => (
        <span key={tag} className="tag">
          <Link to={`/d/${domain.id}/search?tag=${encodeURIComponent(tag)}`}>{tag}</Link>
          {canWrite(domain) && (
            <button type="button" aria-label={`Remove tag ${tag}`} onClick={() => void change([], [tag])}>
              ×
            </button>
          )}
        </span>
      ))}
      {canWrite(domain) && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (text.trim()) void change([text], []);
          }}
        >
          <input aria-label="New tag" value={text} onChange={(event) => setText(event.target.value)} placeholder="add tag" />
        </form>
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
        const { data } = await api.request<Moved>("POST", `${docUrl}/move`, {
          version: doc.version,
          body: { path, reason: reason || undefined },
        });
        let moved = data;
        let said = "Moved.";
        // A name that matched its file keeps matching it; a renamed one stays as renamed.
        if (doc.title === stem(doc.path) && stem(data.path) !== data.title) {
          try {
            const named = await api.request<DocumentFull>("PUT", docUrl, { version: data.version, body: { title: stem(data.path) } });
            moved = { ...data, title: named.data.title, version: named.data.version };
          } catch {
            said = "Moved, but the name could not follow the new file name. Rename it from the tree.";
          }
        }
        onMoved(moved);
        onChanged();
        onNotice(
          data.links_rewritten > 0
            ? `${said} ${data.links_rewritten} link${data.links_rewritten === 1 ? "" : "s"} rewritten.`
            : said,
        );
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
        <p>
          <button type="button" onClick={() => setMode("move")}>Move</button>{" "}
          <button type="button" onClick={() => setMode("delete")}>Delete</button>
        </p>
      ) : (
        <form onSubmit={run}>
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
