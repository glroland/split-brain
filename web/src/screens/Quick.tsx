import { useEffect, useRef, useState } from "react";
import { Dialog } from "../Dialog";
import { useDomain, useSession, useTree } from "../context";
import { Editor, type EditorHandle } from "../Editor";
import { FolderPicker } from "../FolderPicker";
import { FormatBar } from "../FormatBar";
import { Problem } from "../Link";
import { defaultTitle, isMarkdownName, join } from "../names";
import { navigate } from "../router";
import { canWrite, type DocumentFull } from "../types";

/** The name as a file name: markdown, so `.md` is added when it is not already there. */
export function quickFile(name: string): string {
  const trimmed = name.trim();
  return isMarkdownName(trimmed) ? trimmed : `${trimmed}.md`;
}

/** Why a name cannot be a file name, or nothing when it can. */
function nameProblem(name: string): string | undefined {
  const trimmed = name.trim();
  if (trimmed === "") return undefined;
  if (/[/\\:]/.test(trimmed))
    return "A name cannot contain / \\ or :. Choose the folder with the path below it.";
  if (trimmed.startsWith(".")) return "A name cannot start with a dot.";
  return undefined;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** "Notes - 20261212 09.43.17 AM.md": the time with dots, as a colon cannot be in a path. */
export function defaultName(now = new Date()): string {
  const date = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}`;
  const hour = now.getHours() % 12 || 12;
  const time = `${pad(hour)}.${pad(now.getMinutes())}.${pad(now.getSeconds())} ${now.getHours() < 12 ? "AM" : "PM"}`;
  return `Notes - ${date} ${time}.md`;
}

const toError = (failure: unknown) =>
  failure instanceof Error ? failure : new Error(String(failure));

/**
 * New markdown document with nothing in the way: a name, the folder it goes
 * in (the one open in the tree, or the top folder) and the editor. The
 * document is made when it is saved.
 */
export function Quick() {
  const { api } = useSession();
  const domain = useDomain();
  const { changed, reveal, revealed } = useTree();
  // Taken once, when the screen opens: where the person was looking.
  const [folder, setFolder] = useState(() => revealed?.folder ?? "");
  const [first] = useState(() => defaultName());
  const [name, setName] = useState(first);
  const [body, setBody] = useState("");
  const [choosing, setChoosing] = useState(false);
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);
  const editor = useRef<EditorHandle>(null);
  const saved = useRef(false);
  const bodyRef = useRef(body);
  bodyRef.current = body;

  // The cursor starts in the text; the name is there to accept or replace.
  useEffect(() => editor.current?.focus(), []);

  const problem = nameProblem(name);
  const ready = name.trim() !== "" && !problem;

  // Nothing is saved until asked to, so leaving with text typed is warned about.
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      if (!saved.current && bodyRef.current !== "") event.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, []);

  if (!canWrite(domain))
    return <p>You can read this domain but not change it.</p>;

  async function save() {
    if (!ready || busy) return;
    const path = join(folder, quickFile(name));
    setBusy(true);
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>(
        "POST",
        `/domains/${domain.id}/documents`,
        {
          body: { path, title: defaultTitle(path), body: bodyRef.current },
        },
      );
      saved.current = true;
      changed();
      reveal(folder);
      navigate(`/d/${domain.id}/edit/${data.id}`, true);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <section className="quick">
      <div className="quick-head">
        <input
          className="quick-name"
          aria-label="Document name"
          placeholder="Untitled.md"
          value={name}
          maxLength={200}
          onFocus={() => name === first && setName("")}
          onBlur={() => name.trim() === "" && setName(first)}
          onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              void save();
            }
          }}
        />
        <button
          type="button"
          className="primary"
          disabled={!ready || busy}
          onClick={() => void save()}
        >
          Save
        </button>
      </div>
      <p className="quick-path">
        <button
          type="button"
          className="quick-folder"
          title="Choose a folder"
          onClick={() => setChoosing(true)}
        >
          {folder ? `/ ${folder.split("/").join(" / ")} /` : "/"}
        </button>
        {ready ? (
          <span className="meta">{quickFile(name)}</span>
        ) : (
          <span className="meta">Give it a name to save it.</span>
        )}
      </p>
      {problem && (
        <p role="alert" className="problem">
          {problem}
        </p>
      )}
      {error && <Problem error={error} />}
      <FormatBar onFormat={(command) => editor.current?.format(command)} />
      <div className="panes" data-mode="visual">
        <Editor
          ref={editor}
          initialValue=""
          mode="visual"
          from={join(folder, "x.md")}
          onChange={setBody}
          onSave={() => void save()}
          findLinks={async () => []}
        />
      </div>
      {choosing && (
        <Dialog title="Choose a folder" onClose={() => setChoosing(false)}>
          <FolderPicker value={folder} onChange={setFolder} />
          <p className="dialog-actions">
            <button
              type="button"
              className="primary"
              onClick={() => setChoosing(false)}
            >
              Use this folder
            </button>
          </p>
        </Dialog>
      )}
    </section>
  );
}
