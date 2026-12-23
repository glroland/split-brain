import { type FormEvent, useState } from "react";
import { loadPage } from "../api";
import { useDomain, useSession } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { Link, Problem } from "../Link";
import type { ChangeEntry } from "../types";

/** Every change in the domain, by date range and author. */
export function Changes() {
  const { api, me } = useSession();
  const domain = useDomain();
  const url = `/domains/${domain.id}/changes`;
  const [filter, setFilter] = useState({ after: "", before: "", author: "" });
  const [applied, setApplied] = useState(filter);
  const first = useLoad((signal) => loadPage<ChangeEntry>(api, url, "cursor", undefined, applied, signal), [url, applied]);
  const [more, setMore] = useState<{ key: string; items: ChangeEntry[]; next: string | undefined } | null>(null);
  const [problem, setProblem] = useState<Error>();
  const key = JSON.stringify(applied);
  const extra = more?.key === key ? more : null;
  const items = [...(first.data?.items ?? []), ...(extra?.items ?? [])];
  const next = extra ? extra.next : first.data?.next;

  // Most changes give no reason, so the column shows only when one does.
  const reasons = items.some((change) => change.reason);

  function submit(event: FormEvent) {
    event.preventDefault();
    setApplied({ ...filter, author: filter.author.trim() });
  }

  async function older() {
    setProblem(undefined);
    try {
      const page = await loadPage<ChangeEntry>(api, url, "cursor", next, applied);
      setMore({ key, items: [...(extra?.items ?? []), ...page.items], next: page.next });
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section aria-label="Changes">
      <h2>Changes</h2>
      <form onSubmit={submit} className="inline-form">
        <label>
          From
          <input type="date" value={filter.after} onChange={(e) => setFilter({ ...filter, after: e.target.value })} />
        </label>
        <label>
          Until (not including)
          <input type="date" value={filter.before} onChange={(e) => setFilter({ ...filter, before: e.target.value })} />
        </label>
        <label>
          Author, such as agent:name
          <input list="authors" value={filter.author} onChange={(e) => setFilter({ ...filter, author: e.target.value })} />
        </label>
        <datalist id="authors">
          <option value={me.actor}>me</option>
        </datalist>
        <button type="submit">
          <Icon name="filter" />
          Filter
        </button>
      </form>
      {first.error && <Problem error={first.error} />}
      {first.data && items.length === 0 && <p>No changes match.</p>}
      <table className="table">
        <thead>
          <tr><th>When</th><th>Who</th><th>What</th><th>Document</th>{reasons && <th>Reason</th>}</tr>
        </thead>
        <tbody>
          {items.map((change) => (
            <tr key={change.seq}>
              <td>{when(change.at)}</td>
              <td>
                {actorLabel(change.actor, me)}
                {change.via && ` via ${change.via}`}
              </td>
              <td><span className={`pill kind-${change.kind}`}>{change.kind}</span></td>
              <td className="wide">
                {change.removed ? (
                  <em>removed for good</em>
                ) : (
                  <Link to={`/d/${domain.id}/${change.kind === "post" || change.kind === "unpost" ? "doc" : "history"}/${change.document}`}>{change.title || change.document}</Link>
                )}
              </td>
              {reasons && <td>{change.reason}</td>}
            </tr>
          ))}
        </tbody>
      </table>
      {problem && <Problem error={problem} />}
      {next && <button type="button" onClick={() => void older()}>Older changes</button>}
    </section>
  );
}
