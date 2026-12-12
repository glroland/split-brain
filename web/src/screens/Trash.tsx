import { useState } from "react";
import { loadPage } from "../api";
import { useDomain, useSession, useTree } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { navigate } from "../router";
import { canWrite, isDomainAdmin, type TrashEntry } from "../types";

export function Trash() {
  const { api } = useSession();
  const domain = useDomain();
  const url = `/domains/${domain.id}/trash`;
  const first = useLoad((signal) => loadPage<TrashEntry>(api, url, "cursor", undefined, {}, signal), [url]);
  const [more, setMore] = useState<{ items: TrashEntry[]; next: string | undefined } | null>(null);
  const [gone, setGone] = useState<string[]>([]);
  const [problem, setProblem] = useState<Error>();

  const entries = [...(first.data?.items ?? []), ...(more?.items ?? [])].filter((entry) => !gone.includes(entry.id));
  const next = more ? more.next : first.data?.next;

  async function older() {
    setProblem(undefined);
    try {
      const page = await loadPage<TrashEntry>(api, url, "cursor", next);
      setMore({ items: [...(more?.items ?? []), ...page.items], next: page.next });
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section>
      <h1>Trash</h1>
      <p className="meta">Deleted documents stay here until someone restores them or a domain admin removes them for good.</p>
      {first.error && <Problem error={first.error} />}
      {first.loading && !first.data && <p role="status">Loading…</p>}
      {first.data && entries.length === 0 && <p>The trash is empty.</p>}
      <ul className="entries">
        {entries.map((entry) => (
          <Entry key={entry.id} entry={entry} onRemoved={() => setGone((ids) => [...ids, entry.id])} />
        ))}
      </ul>
      {problem && <Problem error={problem} />}
      {next && <button type="button" onClick={() => void older()}>Older deletions</button>}
    </section>
  );
}

function Entry({ entry, onRemoved }: { entry: TrashEntry; onRemoved: () => void }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const docUrl = `/domains/${domain.id}/documents/${entry.id}`;
  const { changed } = useTree();
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<Error>();

  async function restore() {
    setError(undefined);
    try {
      await api.request("POST", `${docUrl}/restore`, { body: {} });
      changed();
      navigate(`/d/${domain.id}/doc/${entry.id}`);
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  async function remove() {
    setError(undefined);
    try {
      await api.request("DELETE", `${docUrl}/permanent`);
      changed();
      onRemoved();
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <li>
      <strong>{entry.title}</strong>
      <span className="meta">
        {" "}
        {entry.path} · deleted {when(entry.deleted)} by {actorLabel(entry.deleted_by, me)}
        {entry.deleted_via && ` via ${entry.deleted_via}`}
        {entry.reason && ` · “${entry.reason}”`}
      </span>
      <p className="actions">
        <Link to={`/d/${domain.id}/history/${entry.id}`}>History</Link>
        {canWrite(domain) && (
          <button type="button" onClick={() => void restore()}>Restore</button>
        )}
        {isDomainAdmin(domain) && !confirming && (
          <button type="button" onClick={() => setConfirming(true)}>Remove permanently</button>
        )}
      </p>
      {confirming && (
        <div role="alertdialog" aria-label="Confirm permanent removal" className="danger">
          <p>
            This erases “{entry.title}” and all of its history from the repository, its search entries and the change
            log. It cannot be undone, and backups taken earlier still hold it until they expire.
          </p>
          <button type="button" onClick={() => void remove()}>Remove for good</button>{" "}
          <button type="button" onClick={() => setConfirming(false)}>Cancel</button>
        </div>
      )}
      {error && <Problem error={error} />}
    </li>
  );
}
