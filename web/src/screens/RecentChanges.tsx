import { useDomain, useSession, useTree } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import type { UpdateEntry } from "../types";

const DAYS = 7;
const LINES = 10;

const DONE: Record<string, string> = {
  create: "created",
  update: "edited",
  tags: "tagged",
  move: "moved",
  delete: "deleted",
  restore: "restored",
  unpost: "post deleted",
};

/** The last week's changes in the domain, newest first (F100). */
export function RecentChanges() {
  const { api, me } = useSession();
  const domain = useDomain();
  const { stamp } = useTree();
  const { data, error } = useLoad(
    (signal) => {
      const since = new Date(Date.now() - DAYS * 86_400_000).toISOString().slice(0, 10);
      return api.get<{ items: UpdateEntry[] }>(`/domains/${domain.id}/updates`, {
        query: { order: "newest", since, limit: "200" },
        signal,
      });
    },
    [domain.id, stamp],
  );
  const lines = data ? group(data.items) : [];

  return (
    <section className="recent" aria-label="Recent changes">
      <h2>Recent changes</h2>
      {error && <Problem error={error} />}
      {data && lines.length === 0 && <p>Nothing has changed in the last week.</p>}
      {lines.length > 0 && (
        <ul className="entries">
          {lines.map(({ change, count, gone }) => (
            <li key={change.seq}>
              {gone ? <span>{change.title}</span> : <Link to={`/d/${domain.id}/doc/${change.document}`}>{change.title}</Link>}
              <span className="meta">
                {" "}
                {change.kind === "post" ? (count === 1 ? "1 post" : `${count} posts`) : (DONE[change.kind] ?? change.kind)} by{" "}
                {actorLabel(change.actor, me)}
                {change.via && ` via ${change.via}`} · {when(change.at)}
              </span>
              {change.reason && <div className="meta">“{change.reason}”</div>}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** One line for each document, actor and kind of change, at its latest. */
function group(items: UpdateEntry[]) {
  const lines = new Map<string, { change: UpdateEntry; count: number; gone: boolean }>();
  // Whether each document's latest change removed it.
  const gone = new Map<string, boolean>();
  for (const change of items) {
    if (!gone.has(change.document)) gone.set(change.document, change.kind === "delete");
    const key = JSON.stringify([change.document, change.actor, change.via, change.kind]);
    const line = lines.get(key);
    if (line) line.count += 1;
    else lines.set(key, { change, count: 1, gone: gone.get(change.document)! });
  }
  return [...lines.values()].slice(0, LINES);
}
