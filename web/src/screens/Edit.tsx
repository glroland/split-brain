import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { actorLabel } from "../format";
import { ApiError, loadPage } from "../api";
import { useDomain, useImages, useSession, useTree } from "../context";
import { lineDiff } from "../diff";
import { CsvTable, type CsvView, CsvViewSwitch } from "../CsvTable";
import { Editor, type EditorHandle, type EditorMode, type LinkTarget } from "../Editor";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { addImages, loaderFor } from "../images";
import { CodeBar, FormatBar } from "../FormatBar";
import { Link, Problem } from "../Link";
import { MarkdownView } from "../MarkdownView";
import { useOpenPath } from "../openPath";
import { folderOf, isTableKind, isTextKind, languageFor } from "../names";
import { navigate } from "../router";
import { canWrite, type DocumentFull, type Saved, type Summary } from "../types";

/** How long after the last keystroke the text is saved. */
export const autosave = { ms: 1500 };

type Status =
  | { kind: "saved" }
  | { kind: "dirty" }
  | { kind: "saving" }
  | { kind: "error"; error: Error }
  | { kind: "conflict"; mine: string; theirs: DocumentFull };

export function Edit({ id }: { id: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const docUrl = `/domains/${domain.id}/documents/${id}`;
  const { data, error } = useLoad(async (signal) => (await api.request<DocumentFull>("GET", docUrl, { signal })).data, [docUrl]);

  if (!canWrite(domain)) return <p>You can read this domain but not change it.</p>;
  if (error) return <Problem error={error} />;
  if (!data) return <p role="status">Loading…</p>;
  if (!isTextKind(data.type)) {
    return (
      <p>
        This file cannot be edited here. <Link to={`/d/${domain.id}/doc/${data.id}`}>Back to the document</Link>, where
        you can replace the file.
      </p>
    );
  }
  return <Editing key={data.id} initial={data} docUrl={docUrl} />;
}

function Editing({ initial, docUrl }: { initial: DocumentFull; docUrl: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const [draft, setDraft] = useState(initial.body);
  const [status, setStatus] = useState<Status>({ kind: "saved" });
  const [notice, setNotice] = useState<string>();
  const images = useImages();
  const openPath = useOpenPath(setNotice);
  const tree = useTree();
  const loadImage = useMemo(() => loaderFor(images, initial.path), [images, initial.path]);
  const [pane, setPane] = useState<"write" | "preview">("write");
  const [editorKey, setEditorKey] = useState(0);
  const [mode, setMode] = useState<EditorMode>("visual");
  const [csvView, setCsvView] = useState<CsvView>("table");
  // The markdown editor, its toolbar and the preview are only for markdown.
  const isMarkdown = initial.type === "markdown";
  const isTable = isTableKind(initial.type) && csvView === "table";

  const draftRef = useRef(draft);
  const version = useRef(initial.version);
  const lastSaved = useRef(initial.body);
  const inFlight = useRef(false);
  const stopped = useRef(false); // a conflict is open: nothing is saved until it is settled
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const editor = useRef<EditorHandle>(null);

  /** Stores pasted, dropped or chosen images beside the page, and answers the markdown for them. */
  async function putImages(files: File[]): Promise<string> {
    const done = await addImages(api, domain.id, initial.path, files, images);
    if (done.markdown) tree.changed();
    if (done.failed.length)
      setNotice(`Not added: ${done.failed.map((one) => `${one.name} (${one.reason})`).join(", ")}`);
    return done.markdown;
  }

  const change = useCallback((next: string) => {
    draftRef.current = next;
    setDraft(next);
    if (stopped.current) return;
    setStatus((now) => (now.kind === "saving" ? now : { kind: "dirty" }));
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void save(), autosave.ms);
  }, []);

  async function openConflict(mine: string, theirs?: DocumentFull) {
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
    const snapshot = draftRef.current;
    if (snapshot === lastSaved.current) {
      setStatus({ kind: "saved" });
      return;
    }
    inFlight.current = true;
    setStatus({ kind: "saving" });
    try {
      const { data } = await api.request<Saved>("PUT", docUrl, {
        version: version.current,
        body: { body: snapshot },
      });
      version.current = data.version;
      lastSaved.current = data.body;
      const untouched = draftRef.current === snapshot;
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
      if (draftRef.current !== lastSaved.current) event.preventDefault();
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
    const chosen = use === "mine" ? status.mine : status.theirs.body;
    version.current = status.theirs.version;
    lastSaved.current = status.theirs.body;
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

  const preview = useDeferredValue(draft);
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
        <Link to={`/d/${domain.id}/doc/${initial.id}`}>← Back to the document</Link>
      </p>
      <header className="file-head">
      <div className="toolbar">
        <h1>{initial.title}</h1>
        <span role="status" className={`save-state ${status.kind}`}>{label[status.kind]}</span>
        {isTableKind(initial.type) && <CsvViewSwitch view={csvView} onChange={setCsvView} />}
        {isMarkdown && (
          <span role="group" aria-label="View" className="modes">
            <button type="button" aria-pressed={mode === "visual"} onClick={() => setMode("visual")}>Visual</button>
            <button type="button" aria-pressed={mode === "raw"} onClick={() => setMode("raw")}>Raw</button>
          </span>
        )}
        <button type="button" onClick={() => void save()} disabled={status.kind === "conflict"}>
          <Icon name="save" />
          Save
        </button>
        <button type="button" className="primary" onClick={() => void done()} disabled={status.kind === "conflict"}>
          <Icon name="check" />
          Done
        </button>
      </div>
      <p className="file-path">
        <Icon name="folder" />
        {folderOf(initial.path) ? `/ ${folderOf(initial.path).split("/").join(" / ")} /` : "/"}
      </p>
      </header>
      {notice && <p role="status" className="notice">{notice}</p>}
      {status.kind === "error" && <Problem error={status.error} />}
      {status.kind === "conflict" ? (
        <Conflict status={status} onChoose={resolve} />
      ) : (
        <>
          {isMarkdown && mode === "raw" && (
            <div className="tabs" role="tablist">
              <button type="button" role="tab" aria-selected={pane === "write"} onClick={() => setPane("write")}>Write</button>
              <button type="button" role="tab" aria-selected={pane === "preview"} onClick={() => setPane("preview")}>Preview</button>
            </div>
          )}
          {/* The visual view's own toolbar has the image button. */}
          {isMarkdown && mode === "raw" && (
            <FormatBar
              onFormat={(command) => editor.current?.format(command)}
              onImages={(files) => editor.current?.insertImages(files)}
            />
          )}
          <CodeBar kind={initial.type} editor={editor} />
          {isTable ? (
            <CsvTable value={draft} onChange={change} delimiter={initial.type === "tsv" ? "\t" : ","} />
          ) : (
            <div className="panes" data-pane={pane} data-mode={isMarkdown ? mode : "raw"}>
              <Editor
                key={editorKey}
                ref={editor}
                initialValue={draft}
                mode={mode}
                language={languageFor(initial.type)}
                from={initial.path}
                onChange={change}
                onSave={() => void save()}
                findLinks={findLinks}
                loadImage={isMarkdown ? loadImage : undefined}
                addImages={isMarkdown ? putImages : undefined}
                onOpenLink={(path) => void openPath(path).catch((failure) => setNotice(String(failure)))}
              />
              {isMarkdown && mode === "raw" && (
                <div className="preview" aria-label="Preview">
                  <MarkdownView source={preview} from={initial.path} />
                </div>
              )}
            </div>
          )}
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
  const lines = lineDiff(theirs.body, mine);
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
          <pre aria-label="Your version">{mine}</pre>
        </div>
        <div>
          <h3>Newer version</h3>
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
