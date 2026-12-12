import { type FormEvent, useState } from "react";
import { useDomain, useSession, useTree } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { encodePath } from "../links";
import { isTextKind, kindOf, stem } from "../names";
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
                {doc.type !== "markdown" && <span className="badge">{doc.type}</span>}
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
  const { changed } = useTree();
  const [path, setPath] = useState(wanted ?? (folder ? `${folder}/` : ""));
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  const name = path.split("/").pop() ?? "";
  // Only text can be started empty; other files are added by choosing or dropping them.
  const valid = name !== "" && !name.startsWith(".") && isTextKind(kindOf(name));

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("POST", `/domains/${domain.id}/documents`, {
        body: { path, title: stem(path) },
      });
      changed();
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
        File name
        <input value={path} onChange={(event) => setPath(event.target.value)} required />
      </label>
      <p className="meta">
        A markdown (.md), text (.txt), YAML (.yaml), JSON (.json) or CSV (.csv) file. The document is named after the file;
        rename it from the tree. To add images, PDFs and other files, choose or drop them in the tree.
      </p>
      {error && <Problem error={error} />}
      <button type="submit" disabled={busy || !valid}>
        Create
      </button>
    </form>
  );
}
