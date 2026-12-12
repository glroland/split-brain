import { type FormEvent, useState } from "react";
import { useDomain, useSession } from "../context";
import { actorLabel, slug, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { encodePath } from "../links";
import { navigate, useLocation } from "../router";
import { canWrite, type DocumentFull, type Folder } from "../types";

export function Browse({ path }: { path: string }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const base = `/d/${domain.id}`;
  const { data, error, loading } = useLoad(
    (signal) => api.get<Folder>(`/domains/${domain.id}/folders`, { query: { path }, signal }),
    [domain.id, path],
  );
  const crumbs = path.split("/").filter(Boolean);

  return (
    <section>
      <nav aria-label="Folder" className="crumbs">
        <Link to={`${base}/browse`}>{domain.name}</Link>
        {crumbs.map((name, i) => (
          <span key={i}>
            {" / "}
            <Link to={`${base}/browse/${encodePath(crumbs.slice(0, i + 1).join("/"))}`}>{name}</Link>
          </span>
        ))}
      </nav>
      {error && <Problem error={error} />}
      {loading && !data && <p role="status">Loading…</p>}
      {data && (
        <>
          <ul className="entries">
            {data.folders.map((name) => (
              <li key={`f:${name}`}>
                <Link to={`${base}/browse/${encodePath(`${path}/${name}`)}`}>📁 {name}</Link>
              </li>
            ))}
            {data.documents.map((doc) => (
              <li key={doc.id}>
                <Link to={`${base}/doc/${doc.id}`}>{doc.title}</Link>
                {doc.status && <span className={`badge ${doc.status}`}>{doc.status}</span>}
                <span className="meta">
                  {" "}
                  {doc.path.split("/").pop()} · {when(doc.updated)} · {actorLabel(doc.updated_by, me)}
                </span>
              </li>
            ))}
          </ul>
          {data.folders.length + data.documents.length === 0 && <p>This folder has no documents.</p>}
        </>
      )}
      {canWrite(domain) && <NewDocument folder={path} />}
    </section>
  );
}

function NewDocument({ folder }: { folder: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const wanted = useLocation().search.get("new");
  const [title, setTitle] = useState("");
  const [file, setFile] = useState<string | null>(wanted);
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  const suggested = slug(title) ? `${folder ? `${folder}/` : ""}${slug(title)}.md` : "";
  const path = file ?? suggested;

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("POST", `/domains/${domain.id}/documents`, {
        body: { path, title },
      });
      navigate(`/d/${domain.id}/edit/${data.id}`);
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="new-document">
      <h2>New document</h2>
      <label>
        Title
        <input value={title} onChange={(event) => setTitle(event.target.value)} required maxLength={200} />
      </label>
      <label>
        Path
        <input value={path} onChange={(event) => setFile(event.target.value)} required />
      </label>
      {error && <Problem error={error} />}
      <button type="submit" disabled={busy || !title.trim() || !path}>
        Create
      </button>
    </form>
  );
}
