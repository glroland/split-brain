import { useState } from "react";
import { loadPage } from "../api";
import { useSession } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Problem } from "../Link";
import type { AuditEntry } from "../types";

/** An audit log, newest first. `names` turns domain IDs into names. */
export function AuditList({ url, names = {} }: { url: string; names?: Record<string, string> }) {
  const { api, me } = useSession();
  const first = useLoad((signal) => loadPage<AuditEntry>(api, url, "before", undefined, {}, signal), [url]);
  const [more, setMore] = useState<{ items: AuditEntry[]; next: string | undefined } | null>(null);
  const [problem, setProblem] = useState<Error>();
  const items = [...(first.data?.items ?? []), ...(more?.items ?? [])];
  const next = more ? more.next : first.data?.next;

  async function older() {
    setProblem(undefined);
    try {
      const page = await loadPage<AuditEntry>(api, url, "before", next);
      setMore({ items: [...(more?.items ?? []), ...page.items], next: page.next });
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section aria-label="Audit log">
      <h2>Audit log</h2>
      {first.error && <Problem error={first.error} />}
      {first.data && items.length === 0 && <p>Nothing has been recorded yet.</p>}
      <table className="table">
        <thead>
          <tr><th>When</th><th>Who</th><th>Event</th><th>Target</th><th>Detail</th></tr>
        </thead>
        <tbody>
          {items.map((entry) => (
            <tr key={entry.seq}>
              <td>{when(entry.at)}</td>
              <td>{actorLabel(entry.actor, me)}</td>
              <td>{entry.event}</td>
              <td>{names[entry.target] ?? entry.target}</td>
              <td>{entry.detail}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {problem && <Problem error={problem} />}
      {next && <button type="button" onClick={() => void older()}>Older entries</button>}
    </section>
  );
}
