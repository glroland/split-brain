import { useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "../Dialog";
import { useDomain, useImages, useSession, useTree } from "../context";
import { Editor, type EditorHandle } from "../Editor";
import { FolderPicker } from "../FolderPicker";
import { CsvTable, type CsvView, CsvViewSwitch } from "../CsvTable";
import { CodeBar } from "../FormatBar";
import { Icon } from "../Icon";
import { addImages, loaderFor } from "../images";
import { Problem } from "../Link";
import { defaultTitle, isTableKind, isTextKind, join, kindOf, languageFor } from "../names";
import { useOpenPath } from "../openPath";
import { navigate, useLocation } from "../router";
import { canWrite, type DocumentFull } from "../types";

/** What can be started here, with the extension that makes each type. */
const TYPES = [
  { group: "Writing", kind: "markdown", label: "Markdown", ext: "md" },
  { group: "Writing", kind: "text", label: "Text", ext: "txt" },
  { group: "Writing", kind: "rst", label: "reStructuredText", ext: "rst" },
  { group: "Writing", kind: "asciidoc", label: "AsciiDoc", ext: "adoc" },
  { group: "Writing", kind: "latex", label: "LaTeX", ext: "tex" },
  { group: "Data", kind: "csv", label: "CSV", ext: "csv" },
  { group: "Data", kind: "tsv", label: "TSV", ext: "tsv" },
  { group: "Data", kind: "json", label: "JSON", ext: "json" },
  { group: "Data", kind: "jsonl", label: "JSON Lines", ext: "jsonl" },
  { group: "Data", kind: "yaml", label: "YAML", ext: "yaml" },
  { group: "Data", kind: "xml", label: "XML", ext: "xml" },
  { group: "Data", kind: "toml", label: "TOML", ext: "toml" },
  { group: "Data", kind: "config", label: "Config (INI)", ext: "ini" },
  { group: "Web", kind: "html", label: "HTML", ext: "html" },
  { group: "Web", kind: "css", label: "CSS", ext: "css" },
  { group: "Other", kind: "calendar", label: "Calendar", ext: "ics" },
  { group: "Other", kind: "contact", label: "Contact", ext: "vcf" },
  { group: "Other", kind: "diff", label: "Diff", ext: "diff" },
];
const GROUPS = ["Writing", "Data", "Web", "Other"];

/** The name as a file name. The extension chooses the type; a name without one of the types here is markdown, so `.md` is added. */
export function quickFile(name: string): string {
  const trimmed = name.trim();
  const named = trimmed.includes(".") && trimmed.lastIndexOf(".") > 0;
  return named && isTextKind(kindOf(trimmed)) ? trimmed : `${trimmed}.md`;
}

/** The name with another type's extension, replacing the extension of a type that is here. */
function withExtension(name: string, ext: string): string {
  const trimmed = name.trim();
  const base = trimmed.lastIndexOf(".") > 0 && isTextKind(kindOf(trimmed)) ? trimmed.slice(0, trimmed.lastIndexOf(".")) : trimmed;
  return `${base}.${ext}`;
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
  // Where the person was looking, or the folder a menu or button named.
  const search = useLocation().search;
  const asked = search.get("folder");
  // The type the New menu asked for, as the extension that makes it.
  const askedExt = TYPES.find((type) => type.kind === search.get("type"))?.ext ?? "md";
  const [folder, setFolder] = useState(() => asked ?? revealed?.folder ?? "");
  // Asked again from the tree while this screen is open: follow it.
  const was = useRef(asked);
  useEffect(() => {
    if (was.current === asked) return;
    was.current = asked;
    setFolder(asked ?? "");
  }, [asked]);
  const [first, setFirst] = useState(() => withExtension(defaultName(), askedExt));
  const [name, setName] = useState(first);
  const [body, setBody] = useState("");
  const [choosing, setChoosing] = useState(false);
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);
  const editor = useRef<EditorHandle>(null);
  const saved = useRef(false);
  const bodyRef = useRef(body);
  bodyRef.current = body;

  // Another type picked from the New menu while this screen is open.
  const wasExt = useRef(askedExt);
  useEffect(() => {
    if (wasExt.current === askedExt) return;
    wasExt.current = askedExt;
    const next = withExtension(name, askedExt);
    if (name === first) setFirst(next);
    setName(next);
  }, [askedExt, name, first]);

  // The cursor starts in the text; the name is there to accept or replace.
  useEffect(() => editor.current?.focus(), []);

  const kind = kindOf(quickFile(name));
  const isMarkdown = kind === "markdown";
  const [csvView, setCsvView] = useState<CsvView>("table");
  const isTable = isTableKind(kind) && csvView === "table";
  const problem = nameProblem(name);
  const ready = name.trim() !== "" && !problem;
  // Images go in the folder chosen now, and are linked from where the page will be saved.
  const images = useImages();
  const openPath = useOpenPath((message) => setError(new Error(message)));
  const page = join(folder, quickFile(name));
  const loadImage = useMemo(() => loaderFor(images, page), [images, page]);
  async function putImages(files: File[]): Promise<string> {
    const done = await addImages(api, domain.id, page, files, images);
    if (done.markdown) changed();
    if (done.failed.length) setError(new Error(`Not added: ${done.failed.map((one) => `${one.name} (${one.reason})`).join(", ")}`));
    return done.markdown;
  }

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
      <header className="file-head">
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
        <select
          aria-label="Type"
          value={kind}
          onChange={(event) => {
            const ext = TYPES.find((type) => type.kind === event.target.value)!.ext;
            const next = withExtension(name, ext);
            if (name === first) setFirst(next);
            setName(next);
            editor.current?.focus();
          }}
        >
          {GROUPS.map((group) => (
            <optgroup key={group} label={group}>
              {TYPES.filter((type) => type.group === group).map((type) => (
                <option key={type.kind} value={type.kind}>
                  {type.label}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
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
          <Icon name="folder" />
          {folder ? `/ ${folder.split("/").join(" / ")} /` : "/"}
        </button>
        {!ready && <span className="meta">Give it a name to save it.</span>}
      </p>
      </header>
      {problem && (
        <p role="alert" className="problem">
          {problem}
        </p>
      )}
      {error && <Problem error={error} />}
      <CodeBar kind={kind} editor={editor} />
      {isTableKind(kind) && <CsvViewSwitch view={csvView} onChange={setCsvView} />}
      {isTable ? (
        <CsvTable value={body} onChange={setBody} delimiter={kind === "tsv" ? "\t" : ","} />
      ) : (
        <div className="panes" data-mode={isMarkdown ? "visual" : "raw"}>
          <Editor
            ref={editor}
            initialValue={body}
            mode="visual"
            language={languageFor(kind)}
            from={join(folder, "x.md")}
            onChange={setBody}
            onSave={() => void save()}
            findLinks={async () => []}
            loadImage={isMarkdown ? loadImage : undefined}
            addImages={isMarkdown ? putImages : undefined}
            onOpenLink={(path) => void openPath(path).catch((failure) => setError(toError(failure)))}
          />
        </div>
      )}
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
