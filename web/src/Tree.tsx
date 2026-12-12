import { type DragEvent, type KeyboardEvent, type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { useDomain, useSession, useTree } from "./context";
import { Problem } from "./Link";
import { encodePath } from "./links";
import { folderOf, join, stem } from "./names";
import { match, navigate, useLocation } from "./router";
import { canWrite, type Folder, type Summary } from "./types";
import { type UploadReport, uploadMarkdown } from "./upload";

const toError = (failure: unknown) => (failure instanceof Error ? failure : new Error(String(failure)));

function carriesFiles(event: Event): boolean {
  return Array.from((event as globalThis.DragEvent).dataTransfer?.types ?? []).includes("Files");
}

/** The sidebar: the domain's folders and documents, opened as you go. */
export function Tree() {
  const { api } = useSession();
  const domain = useDomain();
  const { stamp, changed, revealed } = useTree();
  const writable = canWrite(domain);
  const here = useLocation().path;
  const base = `/d/${domain.id}`;

  const current =
    match("/d/:domain/doc/:id", here) ?? match("/d/:domain/edit/:id", here) ?? match("/d/:domain/history/:id", here);
  const activeDoc = current?.id;
  const activeFolder = match("/d/:domain/browse/*path", here)?.path;

  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set([""]));
  const [nodes, setNodes] = useState<Record<string, Folder>>({});
  const [failed, setFailed] = useState<Record<string, Error>>({});
  const [focus, setFocus] = useState("f:");
  const [renaming, setRenaming] = useState<string | null>(null);
  const [dropOn, setDropOn] = useState<string | null>(null);
  const [report, setReport] = useState<UploadReport | null>(null);
  const [busy, setBusy] = useState(false);
  const tree = useRef<HTMLUListElement>(null);
  const picker = useRef<HTMLInputElement>(null);

  const load = useCallback(
    async (path: string) => {
      try {
        const folder = await api.get<Folder>(`/domains/${domain.id}/folders`, { query: { path } });
        setNodes((all) => ({ ...all, [path]: folder }));
        setFailed(({ [path]: _, ...rest }) => rest);
      } catch (failure) {
        setFailed((all) => ({ ...all, [path]: toError(failure) }));
      }
    },
    [api, domain.id],
  );

  // A folder is read each time it is opened, and again whenever a screen reports a change.
  const opened = useRef<ReadonlySet<string>>(new Set());
  useEffect(() => {
    for (const path of expanded) if (!opened.current.has(path)) void load(path);
    opened.current = expanded;
  }, [expanded, load]);

  const seen = useRef(stamp);
  useEffect(() => {
    if (seen.current === stamp) return;
    seen.current = stamp;
    for (const path of expanded) void load(path);
  }, [stamp, expanded, load]);

  const open = useCallback((folder: string) => {
    setExpanded((now) => {
      const next = new Set(now).add("");
      let path = "";
      for (const part of folder.split("/").filter(Boolean)) next.add((path = join(path, part)));
      return next;
    });
  }, []);

  useEffect(() => {
    if (revealed) open(revealed.folder);
  }, [revealed, open]);

  // Keep one tab stop in the tree even when the focused item has gone.
  useEffect(() => {
    const items = Array.from(tree.current?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? []);
    if (!items.some((item) => item.dataset.key === focus)) setFocus("f:");
  }, [nodes, focus]);

  function toggle(path: string) {
    setExpanded((now) => {
      const next = new Set(now);
      if (!next.delete(path)) next.add(path);
      return next;
    });
  }

  const focusKey = (key: string) =>
    requestAnimationFrame(() =>
      Array.from(tree.current?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? [])
        .find((item) => item.dataset.key === key)
        ?.focus(),
    );

  async function send(folder: string, files: File[]) {
    if (!writable || files.length === 0 || busy) return;
    setBusy(true);
    setReport(null);
    const result = await uploadMarkdown(api, domain.id, folder, files);
    setBusy(false);
    setReport(result);
    if (result.created > 0) {
      open(folder);
      changed();
    }
  }

  // A file dropped outside a folder would make the browser open it and leave the app.
  useEffect(() => {
    const stop = (event: Event) => {
      if (carriesFiles(event)) event.preventDefault();
    };
    window.addEventListener("dragover", stop);
    window.addEventListener("drop", stop);
    return () => {
      window.removeEventListener("dragover", stop);
      window.removeEventListener("drop", stop);
    };
  }, []);

  /** Dropping files on an item adds them to its folder. */
  const target = (folder: string) =>
    writable
      ? {
          onDragOver: (event: DragEvent) => {
            if (!carriesFiles(event.nativeEvent)) return;
            event.preventDefault();
            event.stopPropagation();
            event.dataTransfer.dropEffect = "copy";
            setDropOn(folder);
          },
          onDragLeave: (event: DragEvent) => {
            if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropOn((now) => (now === folder ? null : now));
          },
          onDrop: (event: DragEvent) => {
            if (!carriesFiles(event.nativeEvent)) return;
            event.preventDefault();
            event.stopPropagation();
            setDropOn(null);
            void send(folder, Array.from(event.dataTransfer.files));
          },
        }
      : {};

  function onKeyDown(event: KeyboardEvent) {
    if (event.target instanceof HTMLInputElement) return;
    const item = (event.target as HTMLElement).closest<HTMLElement>('[role="treeitem"]');
    if (!item) return;
    const items = Array.from(tree.current?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? []);
    const at = items.indexOf(item);
    const folder = item.dataset.folder;
    const isOpen = item.getAttribute("aria-expanded") === "true";
    const go = (to: HTMLElement | undefined) => {
      if (!to) return;
      event.preventDefault();
      to.focus();
    };
    switch (event.key) {
      case "ArrowDown":
        return go(items[at + 1]);
      case "ArrowUp":
        return go(items[at - 1]);
      case "Home":
        return go(items[0]);
      case "End":
        return go(items.at(-1));
      case "ArrowRight":
        if (folder === undefined) return;
        event.preventDefault();
        return isOpen ? go(items[at + 1]) : open(folder);
      case "ArrowLeft":
        if (folder !== undefined && isOpen && folder !== "") {
          event.preventDefault();
          return toggle(folder);
        }
        return go(item.parentElement?.closest<HTMLElement>('[role="treeitem"]') ?? undefined);
      case "Enter":
        event.preventDefault();
        return item.querySelector<HTMLElement>(".name")?.click();
      case "F2":
        if (writable && item.dataset.doc) {
          event.preventDefault();
          setRenaming(item.dataset.doc);
        }
    }
  }

  const folderItem = (path: string, name: string): ReactNode => {
    const isOpen = expanded.has(path);
    const key = `f:${path}`;
    return (
      <li
        key={key}
        role="treeitem"
        aria-expanded={isOpen}
        aria-selected={activeFolder === path}
        data-key={key}
        data-folder={path}
        tabIndex={focus === key ? 0 : -1}
      >
        <div className={`row${activeFolder === path ? " current" : ""}${dropOn === path ? " drop" : ""}`} {...target(path)}>
          <button type="button" className="twist" tabIndex={-1} aria-label={`${isOpen ? "Collapse" : "Expand"} ${name}`} onClick={() => toggle(path)}>
            {isOpen ? "▾" : "▸"}
          </button>
          <a
            className="name"
            href={`${base}/browse/${encodePath(path)}`}
            tabIndex={-1}
            onClick={(event) => {
              event.preventDefault();
              open(path);
              navigate(`${base}/browse/${encodePath(path)}`);
            }}
          >
            📁 {name}
          </a>
        </div>
        {isOpen && contents(path)}
      </li>
    );
  };

  const docItem = (doc: Summary): ReactNode => {
    const key = `d:${doc.id}`;
    const file = doc.path.split("/").pop();
    const renamed = doc.title !== stem(doc.path);
    return (
      <li
        key={key}
        role="treeitem"
        aria-selected={activeDoc === doc.id}
        data-key={key}
        data-doc={doc.id}
        tabIndex={focus === key ? 0 : -1}
      >
        <div className={`row${activeDoc === doc.id ? " current" : ""}${dropOn === folderOf(doc.path) ? " drop" : ""}`} {...target(folderOf(doc.path))}>
          <span className="twist" aria-hidden="true" />
          {renaming === doc.id ? (
            <RenameBox
              doc={doc}
              onDone={(saved) => {
                setRenaming(null);
                focusKey(key);
                if (saved) changed();
              }}
            />
          ) : (
            <>
              <a
                className="name"
                href={`${base}/doc/${doc.id}`}
                tabIndex={-1}
                title={renamed ? `File: ${file}` : undefined}
                onClick={(event) => {
                  event.preventDefault();
                  navigate(`${base}/doc/${doc.id}`);
                }}
              >
                {doc.title}
              </a>
              {writable && (
                <button type="button" className="row-action" tabIndex={-1} aria-label={`Rename ${doc.title}`} onClick={() => setRenaming(doc.id)}>
                  ✎
                </button>
              )}
            </>
          )}
        </div>
      </li>
    );
  };

  const contents = (path: string): ReactNode => {
    const node = nodes[path];
    const problem = failed[path];
    return (
      <ul role="group">
        {problem && (
          <li role="none">
            <Problem error={problem} />
          </li>
        )}
        {!node && !problem && (
          <li role="none" className="note">
            Loading…
          </li>
        )}
        {node?.folders.map((name) => folderItem(join(path, name), name))}
        {node?.documents.map(docItem)}
        {node && node.folders.length + node.documents.length === 0 && (
          <li role="none" className="note">
            Empty
          </li>
        )}
      </ul>
    );
  };

  const isOpen = expanded.has("");
  const into = activeFolder ?? "";
  return (
    <nav aria-label="Documents" className="tree-nav" {...target("")}>
      {writable && (
        <p className="upload">
          <button type="button" disabled={busy} onClick={() => picker.current?.click()}>
            {busy ? "Adding…" : "Add markdown files"}
          </button>
          <input
            ref={picker}
            type="file"
            multiple
            hidden
            accept=".md,text/markdown"
            aria-label="Markdown files"
            onChange={(event) => {
              void send(into, Array.from(event.target.files ?? []));
              event.target.value = "";
            }}
          />
          <span className="meta">or drop them on a folder{into ? ` (now: ${into})` : ""}</span>
        </p>
      )}
      {report && (
        <div role="status" className="report">
          {report.created > 0 && <p>Added {report.created === 1 ? "1 document" : `${report.created} documents`}.</p>}
          {report.failed.map((one, i) => (
            <p key={i} className="problem">
              {one.name}: {one.reason}
            </p>
          ))}
          <button type="button" onClick={() => setReport(null)}>
            Dismiss
          </button>
        </div>
      )}
      <ul role="tree" aria-label={domain.name} className="tree" ref={tree} onKeyDown={onKeyDown} onFocus={(event) => {
        const key = (event.target as HTMLElement).closest<HTMLElement>('[role="treeitem"]')?.dataset.key;
        if (key) setFocus(key);
      }}>
        <li
          role="treeitem"
          aria-expanded={isOpen}
          aria-selected={activeFolder === ""}
          data-key="f:"
          data-folder=""
          tabIndex={focus === "f:" ? 0 : -1}
        >
          <div className={`row${activeFolder === "" ? " current" : ""}${dropOn === "" ? " drop" : ""}`} {...target("")}>
            <button type="button" className="twist" tabIndex={-1} aria-label={`${isOpen ? "Collapse" : "Expand"} ${domain.name}`} onClick={() => toggle("")}>
              {isOpen ? "▾" : "▸"}
            </button>
            <a
              className="name"
              href={`${base}/browse`}
              tabIndex={-1}
              onClick={(event) => {
                event.preventDefault();
                navigate(`${base}/browse`);
              }}
            >
              {domain.name}
            </a>
          </div>
          {isOpen && contents("")}
        </li>
      </ul>
    </nav>
  );
}

/** Renaming changes only the document's name; its file keeps its name. */
function RenameBox({ doc, onDone }: { doc: Summary; onDone: (saved: boolean) => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const [value, setValue] = useState(doc.title);
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  async function commit() {
    const title = value.trim();
    if (!title || title === doc.title) return onDone(false);
    setBusy(true);
    setError(undefined);
    try {
      await api.request("PUT", `/domains/${domain.id}/documents/${doc.id}`, { version: doc.version, body: { title } });
      onDone(true);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <form
      className="rename"
      onSubmit={(event) => {
        event.preventDefault();
        void commit();
      }}
    >
      <input
        autoFocus
        aria-label="Document name"
        value={value}
        maxLength={200}
        disabled={busy}
        onChange={(event) => setValue(event.target.value)}
        onFocus={(event) => event.target.select()}
        onBlur={() => !busy && !error && onDone(false)}
        onKeyDown={(event) => {
          if (event.key === "Escape") onDone(false);
        }}
      />
      {error && <Problem error={error} />}
    </form>
  );
}
