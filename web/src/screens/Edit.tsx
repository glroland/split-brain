import { useCallback, useDeferredValue, useEffect, useRef, useState } from "react";
import { actorLabel } from "../format";
import { ApiError, loadPage } from "../api";
import { useDomain, useSession } from "../context";
import { lineDiff } from "../diff";
import { Editor, type EditorHandle, type LinkTarget } from "../Editor";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { MarkdownView } from "../MarkdownView";
import { navigate } from "../router";
import { canWrite, type DocumentFull, type Saved, type Summary } from "../types";

/** How long after the last keystroke the text is saved. */
export const autosave = { ms: 1500 };

interface Draft {
  title: string;
  body: string;
}

type Status =
  | { kind: "saved" }
  | { kind: "dirty" }
  | { kind: "saving" }
  | { kind: "error"; error: Error }
  | { kind: "conflict"; mine: Draft; theirs: DocumentFull };

const same = (a: Draft, b: Draft) => a.title === b.title && a.body === b.body;

export function Edit({ id }: { id: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const docUrl = `/domains/${domain.id}/documents/${id}`;
  const { data, error } = useLoad(async (signal) => (await api.request<DocumentFull>("GET", docUrl, { signal })).data, [docUrl]);

  if (!canWrite(domain)) return <p>You can read this domain but not change it.</p>;
  if (error) return <Problem error={error} />;
  if (!data) return <p role="status">Loading…</p>;
  return <Editing key={data.id} initial={data} docUrl={docUrl} />;
}

function Editing({ initial, docUrl }: { initial: DocumentFull; docUrl: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const [draft, setDraft] = useState<Draft>({ title: initial.title, body: initial.body });
  const [status, setStatus] = useState<Status>({ kind: "saved" });
  const [notice, setNotice] = useState<string>();
  const [pane, setPane] = useState<"write" | "preview">("write");
  const [editorKey, setEditorKey] = useState(0);

  const draftRef = useRef(draft);
  const version = useRef(initial.version);
  const lastSaved = useRef<Draft>({ title: initial.title, body: initial.body });
  const inFlight = useRef(false);
  const stopped = useRef(false); // a conflict is open: nothing is saved until it is settled
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const editor = useRef<EditorHandle>(null);

  const change = useCallback((next: Draft) => {
    draftRef.current = next;
    setDraft(next);
    if (stopped.current) return;
    setStatus((now) => (now.kind === "saving" ? now : { kind: "dirty" }));
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void save(), autosave.ms);
  }, []);

  async function openConflict(mine: Draft, theirs?: DocumentFull) {
    stopped.current = true;
    clearTimeout(timer.current);
    setNotice(undefined);
    // The 409 carries whole files; the document itself gives the parsed fields.
    const current = theirs ?? (await api.get<DocumentFull>(docUrl));
    setStatus({ kind: "conflict", mine, theirs: current });
  }

  async function save(): Promise<void> {
    clearTimeout(timer.current);
    if (inFlight.current || stopped.current) return;
    const snapshot = { ...draftRef.current };
    if (same(snapshot, lastSaved.current)) {
      setStatus({ kind: "saved" });
      return;
    }
    inFlight.current = true;
    setStatus({ kind: "saving" });
    try {
      const { data } = await api.request<Saved>("PUT", docUrl, {
        version: version.current,
        body: { title: snapshot.title, body: snapshot.body },
      });
      version.current = data.version;
      lastSaved.current = { title: data.title, body: data.body };
      const untouched = same(draftRef.current, snapshot);
      if (!data.merged) {
        if (untouched) setStatus({ kind: "saved" });
        else change(draftRef.current);
      } else if (untouched) {
        // Nothing was typed meanwhile, so the merged text can replace the editor's.
        draftRef.current = lastSaved.current;
        setDraft(lastSaved.current);
        editor.current?.setValue(data.body);
        // updated_by on a merged save is the saver, not the author of the newer changes.
        setNotice("Merged with newer changes made elsewhere. Check the result.");
        setStatus({ kind: "saved" });
      } else {
        // Typing continued, and the merge changed the text under it.
        await openConflict(draftRef.current, data);
      }
    } catch (failure) {
      if (failure instanceof ApiError && (failure.isEditConflict || failure.status === 412)) {
        try {
          await openConflict(snapshot);
        } catch (again) {
          setStatus({ kind: "error", error: again instanceof Error ? again : new Error(String(again)) });
        }
      } else {
        setStatus({ kind: "error", error: failure instanceof Error ? failure : new Error(String(failure)) });
      }
    } finally {
      inFlight.current = false;
    }
  }

  const saveNow = useRef(save);
  saveNow.current = save;

  // Leaving the screen saves what is waiting, and the browser warns first.
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      if (!same(draftRef.current, lastSaved.current)) event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => {
      window.removeEventListener("beforeunload", warn);
      clearTimeout(timer.current);
      void saveNow.current();
    };
  }, []);

  // `[[` offers documents from the domain, listed once and filtered here.
  const known = useRef<Promise<LinkTarget[]> | undefined>(undefined);
  const findLinks = useCallback(
    async (query: string) => {
      known.current ??= (async () => {
        const found: LinkTarget[] = [];
        let cursor: string | undefined;
        do {
          const page = await loadPage<Summary>(api, `/domains/${domain.id}/documents`, "after", cursor, { limit: 500 });
          for (const doc of page.items) if (doc.id !== initial.id) found.push({ title: doc.title, path: doc.path });
          cursor = page.next;
        } while (cursor);
        return found;
      })();
      const needle = query.trim().toLowerCase();
      const all = await known.current;
      return all.filter((t) => t.title.toLowerCase().includes(needle) || t.path.toLowerCase().includes(needle)).slice(0, 20);
    },
    [api, domain.id, initial.id],
  );

  async function done() {
    await save();
    if (!stopped.current) navigate(`/d/${domain.id}/doc/${initial.id}`);
  }

  function resolve(use: "mine" | "theirs") {
    if (status.kind !== "conflict") return;
    const chosen = use === "mine" ? status.mine : { title: status.theirs.title, body: status.theirs.body };
    version.current = status.theirs.version;
    lastSaved.current = { title: status.theirs.title, body: status.theirs.body };
    stopped.current = false;
    draftRef.current = chosen;
    setDraft(chosen);
    setEditorKey((n) => n + 1);
    if (use === "mine") {
      setStatus({ kind: "dirty" });
      void save();
    } else {
      setStatus({ kind: "saved" });
    }
  }

  const preview = useDeferredValue(draft.body);
  const label: Record<Status["kind"], string> = {
    saved: "Saved",
    dirty: "Unsaved changes",
    saving: "Saving…",
    error: "Could not save",
    conflict: "Waiting for you to choose",
  };

  return (
    <section className="edit">
      <p className="crumbs">
        <Link to={`/d/${domain.id}/doc/${initial.id}`}>← Back to the document</Link> · {initial.path}
      </p>
      <label>
        Title
        <input
          value={draft.title}
          onChange={(event) => change({ ...draftRef.current, title: event.target.value })}
          disabled={status.kind === "conflict"}
          maxLength={200}
        />
      </label>
      <p className="toolbar">
        <span role="status">{label[status.kind]}</span>{" "}
        <button type="button" onClick={() => void save()} disabled={status.kind === "conflict"}>Save</button>{" "}
        <button type="button" onClick={() => void done()} disabled={status.kind === "conflict"}>Done</button>
      </p>
      {notice && <p role="status" className="notice">{notice}</p>}
      {status.kind === "error" && <Problem error={status.error} />}
      {status.kind === "conflict" ? (
        <Conflict status={status} onChoose={resolve} />
      ) : (
        <>
          <div className="tabs" role="tablist">
            <button type="button" role="tab" aria-selected={pane === "write"} onClick={() => setPane("write")}>Write</button>
            <button type="button" role="tab" aria-selected={pane === "preview"} onClick={() => setPane("preview")}>Preview</button>
          </div>
          <div className="panes" data-pane={pane}>
            <Editor
              key={editorKey}
              ref={editor}
              initialValue={draft.body}
              from={initial.path}
              onChange={(body) => change({ ...draftRef.current, body })}
              onSave={() => void save()}
              findLinks={findLinks}
            />
            <div className="preview" aria-label="Preview">
              <MarkdownView source={preview} from={initial.path} />
            </div>
          </div>
        </>
      )}
    </section>
  );
}

function Conflict({
  status,
  onChoose,
}: {
  status: Extract<Status, { kind: "conflict" }>;
  onChoose: (use: "mine" | "theirs") => void;
}) {
  const { me } = useSession();
  const { mine, theirs } = status;
  const author = actorLabel(theirs.updated_by, me);
  const lines = lineDiff(theirs.body, mine.body);
  return (
    <section aria-label="Conflict" className="conflict">
      <h2>Someone changed this document while you were editing</h2>
      <p>
        Your text is kept here until you choose. Nothing has been overwritten.
        {author !== "you" && <> The newer version is by {author}.</>}
      </p>
      <div className="two">
        <div>
          <h3>Your version</h3>
          {mine.title !== theirs.title && <p><strong>Title:</strong> {mine.title}</p>}
          <pre aria-label="Your version">{mine.body}</pre>
        </div>
        <div>
          <h3>Newer version</h3>
          {mine.title !== theirs.title && <p><strong>Title:</strong> {theirs.title}</p>}
          <pre aria-label="Newer version">{theirs.body}</pre>
        </div>
      </div>
      <h3>What yours changes</h3>
      <pre className="diff" aria-label="Differences">
        {lines.map((line, i) => (
          <span key={i} className={line.kind}>
            {line.kind === "add" ? "+ " : line.kind === "del" ? "- " : "  "}
            {line.text}
            {"\n"}
          </span>
        ))}
      </pre>
      <p>
        <button type="button" onClick={() => onChoose("mine")}>Keep mine</button>{" "}
        <button type="button" onClick={() => onChoose("theirs")}>Take the newer version</button>
      </p>
      <p className="meta">Either way you can keep editing afterwards. The other version stays in the history.</p>
    </section>
  );
}
