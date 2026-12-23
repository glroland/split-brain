import { useState } from "react";
import { NewDocumentDialog } from "../CreateDialogs";
import { useDomain, useSession, useTree } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { encodePath } from "../links";
import { folderOf } from "../names";
import { RecentChanges } from "./RecentChanges";
import { useLocation } from "../router";
import type { Folder } from "../types";

export function Browse({ path }: { path: string }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const base = `/d/${domain.id}`;
  // Moves and uploads made from the tree show here too.
  const { stamp } = useTree();
  const { data, error, loading } = useLoad(
    (signal) => api.get<Folder>(`/domains/${domain.id}/folders`, { query: { path }, signal }),
    [domain.id, path, stamp],
  );
  // A link to a document that does not exist arrives here asking to make it.
  const wanted = useLocation().search.get("new");
  const [asking, setAsking] = useState(Boolean(wanted));
  const crumbs = path.split("/").filter(Boolean);

  return (
    <section className={path ? undefined : "home"}>
      <div className="doc-head">
        <nav aria-label="Folder" className="crumbs">
          <Link to={`${base}/browse`}>{domain.name}</Link>
          {crumbs.map((name, i) => (
            <span key={i}>
              {" / "}
              <Link to={`${base}/browse/${encodePath(crumbs.slice(0, i + 1).join("/"))}`}>{name}</Link>
            </span>
          ))}
        </nav>
      </div>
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
                  {/* A forum keeps no history. */}
                  {domain.role === "admin" && doc.type !== "forum" && (
                    <>
                      {" · "}
                      <Link to={`${base}/history/${doc.id}`} label={`History of ${doc.title}`}>
                        history
                      </Link>
                    </>
                  )}
                </span>
              </li>
            ))}
          </ul>
          {data.folders.length + data.documents.length === 0 && <p>This folder has no documents.</p>}
        </>
      )}
      {!path && <RecentChanges />}
      {asking && (
        <NewDocumentDialog folder={wanted ? folderOf(wanted) : path} name={wanted ? (wanted.split("/").pop() ?? "") : ""} onClose={() => setAsking(false)} />
      )}
    </section>
  );
}
