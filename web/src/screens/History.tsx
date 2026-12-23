import { type FormEvent, useEffect, useState } from "react";
import { ApiError, loadPage } from "../api";
import { useDomain, useSession } from "../context";
import { DiffView } from "../DiffView";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { navigate } from "../router";
import { canWrite, type DocumentFull, type Group, type Revision } from "../types";

const kinds: Record<string, string> = {
  create: "created",
  update: "edited",
  tags: "tags changed",
  move: "moved",
  delete: "deleted",
  restore: "restored",
  links: "links updated",
};

export function History({ id }: { id: string }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const base = `/d/${domain.id}`;
  const docUrl = `/domains/${domain.id}/documents/${id}`;

  // A deleted document has no current version, but its history is still there.
  const current = useLoad(async (signal) => {
    try {
      return (await api.get<DocumentFull>(docUrl, { signal })) as DocumentFull | null;
    } catch (failure) {
      if (failure instanceof ApiError && failure.status === 404) return null;
      throw failure;
    }
  }, [docUrl]);
  const first = useLoad((signal) => loadPage<Group>(api, `${docUrl}/revisions`, "cursor", undefined, {}, signal), [docUrl]);
  const [more, setMore] = useState<{ groups: Group[]; next: string | undefined } | null>(null);
  const [problem, setProblem] = useState<Error>();

  const groups = [...(first.data?.items ?? []), ...(more?.groups ?? [])];
  const next = more ? more.next : first.data?.next;

  // A forum keeps no history screen (the API refuses it): show the forum itself.
  const forum = current.data?.type === "forum";
  useEffect(() => {
    if (forum) navigate(`${base}/doc/${id}`, true);
  }, [forum, base, id]);

  async function older() {
    setProblem(undefined);
    try {
      const page = await loadPage<Group>(api, `${docUrl}/revisions`, "cursor", next);
      setMore({ groups: [...(more?.groups ?? []), ...page.items], next: page.next });
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  if (forum) return <p role="status">Opening the forum…</p>;
  if (current.data === null && first.error instanceof ApiError && first.error.status === 400) {
    return <p>This forum is deleted. <Link to={`${base}/trash`}>Look in the trash</Link>.</p>;
  }
  if (first.error) return <Problem error={first.error} />;
  if (current.error) return <Problem error={current.error} />;
  if (!first.data || current.data === undefined) return <p role="status">Loading…</p>;
  const doc = current.data;
  const title = doc?.title ?? groups[0]?.revisions[0]?.title ?? "Deleted document";

  return (
    <section>
      <nav className="crumbs">
        <Link to={doc ? `${base}/doc/${id}` : `${base}/trash`}>← {doc ? "Back to the document" : "Trash"}</Link>
      </nav>
      <h1>History of {title}</h1>
      {!doc && (
        <>
          <p>This document is deleted.</p>
          {canWrite(domain) && <RestoreForm docUrl={docUrl} label="Restore the deleted document" />}
        </>
      )}
      {groups.length === 0 && <p>This document has no history.</p>}
      <ol className="groups">
        {groups.map((group) => (
          <GroupView key={group.revisions[0]?.commit} group={group} docUrl={docUrl} currentVersion={doc?.version} me={me} />
        ))}
      </ol>
      {problem && <Problem error={problem} />}
      {next && <button type="button" onClick={() => void older()}>Older changes</button>}
    </section>
  );
}

function GroupView({
  group,
  docUrl,
  currentVersion,
  me,
}: {
  group: Group;
  docUrl: string;
  currentVersion: string | undefined;
  me: Parameters<typeof actorLabel>[1];
}) {
  const [open, setOpen] = useState(false);
  const many = group.revisions.length > 1;
  const summary = [...new Set(group.revisions.map((r) => kinds[r.kind] ?? r.kind))].join(", ");
  const newest = group.revisions[0];
  return (
    <li className="group">
      <p>
        <strong>{group.author_email ?? actorLabel(group.author, me)}</strong>
        {group.via && ` via ${group.via}`} · {summary}
        {many && ` (${group.revisions.length} saves)`} · <span className="meta">{when(group.to)}</span>
        {newest?.merged && <span className="badge">merged</span>}
      </p>
      {newest?.reason && !many && <p className="meta">“{newest.reason}”</p>}
      {!many && newest && <RevisionView revision={newest} docUrl={docUrl} currentVersion={currentVersion} />}
      {many && (
        <>
          {group.diff && <DiffView diff={group.diff} label="Changes in this group" />}
          <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? "Hide the saves" : "Show each save"}
          </button>
          {open && (
            <ol>
              {group.revisions.map((revision) => (
                <li key={revision.commit}>
                  <p className="meta">
                    {kinds[revision.kind] ?? revision.kind} · {when(revision.at)}
                    {revision.reason && ` · “${revision.reason}”`}
                  </p>
                  <RevisionView revision={revision} docUrl={docUrl} currentVersion={currentVersion} />
                </li>
              ))}
            </ol>
          )}
        </>
      )}
    </li>
  );
}

function RevisionView({ revision, docUrl, currentVersion }: { revision: Revision; docUrl: string; currentVersion: string | undefined }) {
  const domain = useDomain();
  const restorable = canWrite(domain) && revision.version && revision.version !== currentVersion;
  return (
    <div className="revision">
      {revision.previous_path && revision.path && revision.previous_path !== revision.path && (
        <p className="meta">
          Moved from {revision.previous_path} to {revision.path}
        </p>
      )}
      {revision.diff && <DiffView diff={revision.diff} label={`Changes at ${revision.at}`} />}
      {restorable && <RestoreForm docUrl={docUrl} version={revision.version!} label="Restore this version" />}
    </div>
  );
}

/** Restore asks first, because it writes a new version over the current one. */
function RestoreForm({ docUrl, version, label }: { docUrl: string; version?: string; label: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const [asking, setAsking] = useState(false);
  const [reason, setReason] = useState("");
  const [error, setError] = useState<Error>();

  async function restore(event: FormEvent) {
    event.preventDefault();
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("POST", `${docUrl}/restore`, {
        body: { version, reason: reason || undefined },
      });
      navigate(`/d/${domain.id}/doc/${data.id}`);
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  if (!asking) {
    return (
      <button type="button" onClick={() => setAsking(true)}>
        {label}
      </button>
    );
  }
  return (
    <form onSubmit={restore}>
      <label>
        Reason (optional)
        <input value={reason} onChange={(event) => setReason(event.target.value)} />
      </label>
      <p className="meta">The current text stays in the history.</p>
      {error && <Problem error={error} />}
      <button type="submit">Confirm restore</button>{" "}
      <button type="button" onClick={() => setAsking(false)}>Cancel</button>
    </form>
  );
}
