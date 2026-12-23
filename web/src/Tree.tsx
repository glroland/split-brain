import { type DragEvent, type KeyboardEvent, type MouseEvent, type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { address } from "./base";
import { ContextMenu, type MenuItem } from "./ContextMenu";
import { NewFolderDialog } from "./CreateDialogs";
import { Dialog } from "./Dialog";
import { MoveDialog, PropertiesDialog, TrashDocumentDialog, TrashFolderDialog } from "./TreeDialogs";
import { useDomain, useSession, useTree } from "./context";
import { moveDocument } from "./documentActions";
import { Problem } from "./Link";
import { TypeBadge } from "./TypeBadge";
import { encodePath, newDocument, uploadPage } from "./links";
import { defaultTitle, folderOf, isTextKind, join } from "./names";
import { match, navigate, useLocation } from "./router";
import { canWrite, type DocumentFull, type Folder, type Summary } from "./types";
import { uploadFiles } from "./upload";

/** Drops absent entries, and any divider at an end or next to another. */
function tidy(items: (MenuItem | null | false)[]): (MenuItem | null)[] {
  const kept = items.filter((item): item is MenuItem | null => item !== false);
  return kept.filter((item, i) => !(item === null && (i === 0 || i === kept.length - 1 || kept[i - 1] === null)));
}

const toError = (failure: unknown) => (failure instanceof Error ? failure : new Error(String(failure)));

type Target = { folder: string } | { doc: Summary };

type Asking =
  | { kind: "new-folder"; folder: string }
  | { kind: "move"; doc: Summary }
  | { kind: "trash-document"; doc: Summary }
  | { kind: "trash-folder"; folder: string }
  | { kind: "properties"; target: Target };

function carriesFiles(event: Event): boolean {
  return Array.from((event as globalThis.DragEvent).dataTransfer?.types ?? []).includes("Files");
}

/** What the top of the tree is called; the domain name would be confusing there. */
export const ROOT_LABEL = "/";

const DOCUMENT_DRAG = "application/x-split-brain-document";

/** How long a dragged document rests on a closed folder before it opens. */
const SPRING_MS = 700;

interface Report {
  said?: string;
  failed: { name: string; reason: string }[];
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
  const [trashed, setTrashed] = useState<number | null>(null);
  const [focus, setFocus] = useState("f:");
  const [renaming, setRenaming] = useState<string | null>(null);
  const [dropOn, setDropOn] = useState<string | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const [busy, setBusy] = useState(false);
  const tree = useRef<HTMLUListElement>(null);
  // The document being dragged to another folder. A drag's data cannot be read until it is dropped.
  const dragged = useRef<Summary | null>(null);
  const spring = useRef<{ folder: string; timer: ReturnType<typeof setTimeout> } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; target: Target } | null>(null);
  const [dialog, setDialog] = useState<Asking | null>(null);
  // A document dropped on a folder, not yet moved.
  const [dropped, setDropped] = useState<{ doc: Summary; folder: string } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);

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

  // The trash row shows how many documents are in it; a count is one cheap query.
  useEffect(() => {
    let current = true;
    api
      .get<{ count: number }>(`/domains/${domain.id}/trash/count`)
      .then((answer) => current && setTrashed(answer.count))
      .catch(() => current && setTrashed(null));
    return () => {
      current = false;
    };
  }, [api, domain.id, stamp]);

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
    const result = await uploadFiles(api, domain.id, folder, files);
    setBusy(false);
    const added = result.created === 1 ? "1 document" : `${result.created} documents`;
    setReport({ said: result.created > 0 ? `Added ${added}.` : undefined, failed: result.failed });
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

  /** Moves a dragged document into a folder, keeping its file name. */
  async function move(doc: Summary, folder: string) {
    if (busy) return;
    const file = doc.path.split("/").pop()!;
    setBusy(true);
    setReport(null);
    try {
      // The tree's copy of the version may be older than the document.
      const { data } = await api.request<DocumentFull>("GET", `/domains/${domain.id}/documents/${doc.id}`);
      const { said } = await moveDocument(api, domain.id, data, join(folder, file));
      setReport({ said: `${data.title}: ${said}`, failed: [] });
      open(folder);
      changed();
    } catch (failure) {
      setReport({ failed: [{ name: file, reason: toError(failure).message }] });
    } finally {
      setBusy(false);
    }
  }

  const unspring = () => {
    if (spring.current) clearTimeout(spring.current.timer);
    spring.current = null;
  };
  useEffect(() => unspring, []);

  const endDrag = () => {
    unspring();
    dragged.current = null;
    setDropOn(null);
  };

  /** Dropping files on an item adds them to its folder; dropping a document asks to move it there. */
  const target = (folder: string) =>
    writable
      ? {
          onDragOver: (event: DragEvent) => {
            const doc = dragged.current;
            const files = carriesFiles(event.nativeEvent);
            if (!files && !doc) return;
            event.stopPropagation();
            // Its own folder takes nothing, and nor may the tree behind it.
            if (doc && folderOf(doc.path) === folder) {
              unspring();
              setDropOn(null);
              return;
            }
            event.preventDefault();
            event.dataTransfer.dropEffect = doc ? "move" : "copy";
            setDropOn(folder);
            if (spring.current?.folder !== folder) {
              unspring();
              spring.current = { folder, timer: setTimeout(() => open(folder), SPRING_MS) };
            }
          },
          onDragLeave: (event: DragEvent) => {
            if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
            if (spring.current?.folder === folder) unspring();
            setDropOn((now) => (now === folder ? null : now));
          },
          onDrop: (event: DragEvent) => {
            const doc = dragged.current;
            const files = carriesFiles(event.nativeEvent);
            if (!files && !doc) return;
            event.preventDefault();
            event.stopPropagation();
            endDrag();
            if (!doc) void send(folder, Array.from(event.dataTransfer.files));
            else if (folderOf(doc.path) !== folder) setDropped({ doc, folder });
          },
        }
      : {};

  /** A document row can be picked up and put on a folder. */
  const source = (doc: Summary) =>
    writable && renaming !== doc.id
      ? {
          draggable: true,
          onDragStart: (event: DragEvent) => {
            dragged.current = doc;
            event.dataTransfer.effectAllowed = "move";
            event.dataTransfer.setData(DOCUMENT_DRAG, doc.id);
          },
          onDragEnd: endDrag,
        }
      : {};

  const copy = (text: string) => void navigator.clipboard?.writeText(text).catch(() => undefined);

  function menuItems(target: Target): (MenuItem | null)[] {
    if ("doc" in target) {
      const doc = target.doc;
      return tidy([
        { label: "View", onSelect: () => navigate(`${base}/doc/${doc.id}`) },
        writable && isTextKind(doc.type) && { label: "Edit", onSelect: () => navigate(`${base}/edit/${doc.id}`) },
        doc.type !== "forum" && { label: "History", onSelect: () => navigate(`${base}/history/${doc.id}`) },
        null,
        writable && { label: "Rename", onSelect: () => setRenaming(doc.id) },
        writable && { label: "Move…", onSelect: () => setDialog({ kind: "move", doc }) },
        { label: "Copy path", onSelect: () => copy(doc.path) },
        null,
        writable && { label: "Move to trash…", danger: true, onSelect: () => setDialog({ kind: "trash-document", doc }) },
        null,
        { label: "Properties", onSelect: () => setDialog({ kind: "properties", target }) },
      ]);
    }
    const folder = target.folder;
    return tidy([
      {
        label: "Open",
        onSelect: () => {
          setExpanded((now) => new Set(now).add(folder));
          navigate(`${base}/browse/${encodePath(folder)}`);
        },
      },
      null,
      writable && { label: "New document…", onSelect: () => navigate(newDocument(base, folder)) },
      writable && { label: "New folder…", onSelect: () => setDialog({ kind: "new-folder", folder }) },
      writable && {
        label: "Upload files…",
        onSelect: () => navigate(uploadPage(base, folder)),
      },
      null,
      { label: expanded.has(folder) ? "Collapse" : "Expand", onSelect: () => toggle(folder) },
      folder !== "" && { label: "Copy path", onSelect: () => copy(folder) },
      null,
      writable && folder !== "" && { label: "Move to trash…", danger: true, onSelect: () => setDialog({ kind: "trash-folder", folder }) },
      null,
      { label: "Properties", onSelect: () => setDialog({ kind: "properties", target }) },
    ]);
  }

  /** Right click on a row opens its menu at the pointer. */
  const menuProps = (target: Target, key: string) => ({
    onContextMenu: (event: MouseEvent) => {
      event.preventDefault();
      event.stopPropagation();
      setFocus(key);
      setMenu({ x: event.clientX, y: event.clientY, target });
    },
  });

  const actionsButton = (target: Target, key: string, name: string) => (
    <button
      type="button"
      className="row-action"
      tabIndex={-1}
      aria-label={`Actions for ${name}`}
      aria-haspopup="menu"
      onClick={(event) => {
        const box = event.currentTarget.getBoundingClientRect();
        setFocus(key);
        setMenu({ x: box.left, y: box.bottom, target });
      }}
    >
      ⋯
    </button>
  );

  function onKeyDown(event: KeyboardEvent) {
    if (event.target instanceof HTMLInputElement) return;
    if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
      const item = (event.target as HTMLElement).closest<HTMLElement>('[role="treeitem"]');
      if (!item) return;
      event.preventDefault();
      const box = (item.querySelector(".row") ?? item).getBoundingClientRect();
      const doc = item.dataset.doc ? Object.values(nodes).flatMap((node) => node.documents).find((one) => one.id === item.dataset.doc) : undefined;
      const target: Target | undefined = doc ? { doc } : item.dataset.folder !== undefined ? { folder: item.dataset.folder } : undefined;
      if (target) setMenu({ x: box.left + 24, y: box.bottom, target });
      return;
    }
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
        <div className={`row${activeFolder === path ? " current" : ""}${dropOn === path ? " drop" : ""}`} {...target(path)} {...menuProps({ folder: path }, key)}>
          <button type="button" className="twist" tabIndex={-1} aria-label={`${isOpen ? "Collapse" : "Expand"} ${name}`} onClick={() => toggle(path)}>
            {isOpen ? "▾" : "▸"}
          </button>
          <a
            className="name"
            href={address(`${base}/browse/${encodePath(path)}`)}
            tabIndex={-1}
            onClick={(event) => {
              event.preventDefault();
              open(path);
              navigate(`${base}/browse/${encodePath(path)}`);
            }}
          >
            📁 {name}
          </a>
          {actionsButton({ folder: path }, key, name)}
        </div>
        {isOpen && contents(path)}
      </li>
    );
  };

  const docItem = (doc: Summary): ReactNode => {
    const key = `d:${doc.id}`;
    const file = doc.path.split("/").pop();
    const renamed = doc.title !== defaultTitle(doc.path);
    return (
      <li
        key={key}
        role="treeitem"
        aria-selected={activeDoc === doc.id}
        data-key={key}
        data-doc={doc.id}
        tabIndex={focus === key ? 0 : -1}
      >
        <div className={`row doc${activeDoc === doc.id ? " current" : ""}`} {...source(doc)} {...target(folderOf(doc.path))} {...menuProps({ doc }, key)}>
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
                href={address(`${base}/doc/${doc.id}`)}
                tabIndex={-1}
                draggable={false}
                title={renamed ? `File: ${file}` : undefined}
                onClick={(event) => {
                  event.preventDefault();
                  navigate(`${base}/doc/${doc.id}`);
                }}
              >
                {doc.title}
              </a>
              <TypeBadge kind={doc.type} />
              {writable && (
                <button type="button" className="row-action" tabIndex={-1} aria-label={`Rename ${doc.title}`} onClick={() => setRenaming(doc.id)}>
                  ✎
                </button>
              )}
              {actionsButton({ doc }, key, doc.title)}
            </>
          )}
        </div>
      </li>
    );
  };

  /** The trash, always last in the top folder: italic when empty, bold with a count when not; always clickable. */
  const trashItem = (): ReactNode => {
    const key = "t:";
    const full = trashed !== null && trashed > 0;
    const on = Boolean(match("/d/:domain/trash", here));
    return (
      <li
        key={key}
        role="treeitem"
        aria-selected={on}
        data-key={key}
        data-trash=""
        tabIndex={focus === key ? 0 : -1}
        // A document let go here must not fall through to the top folder.
        onDragOver={(event) => {
          if (!dragged.current) return;
          event.stopPropagation();
          setDropOn(null);
        }}
      >
        <div className={`row trash${on ? " current" : ""}${full ? " full" : " empty"}`}>
          <span className="twist" aria-hidden="true" />
          <a
            className="name"
            href={address(`${base}/trash`)}
            tabIndex={-1}
            onClick={(event) => {
              event.preventDefault();
              navigate(`${base}/trash`);
            }}
          >
            🗑 Trash Can{full ? ` (${trashed})` : ""}
          </a>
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
        {node && node.folders.length + node.documents.length === 0 && path !== "" && (
          <li role="none" className="note">
            Empty
          </li>
        )}
        {path === "" && trashItem()}
      </ul>
    );
  };

  const isOpen = expanded.has("");
  return (
    <nav aria-label="Documents" className="tree-nav" {...target("")}>
      <ul role="tree" aria-label="Documents" className="tree" ref={tree} onKeyDown={onKeyDown} onFocus={(event) => {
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
          <div className={`row${activeFolder === "" ? " current" : ""}${dropOn === "" ? " drop" : ""}`} {...target("")} {...menuProps({ folder: "" }, "f:")}>
            <button type="button" className="twist" tabIndex={-1} aria-label={`${isOpen ? "Collapse" : "Expand"} ${ROOT_LABEL}`} onClick={() => toggle("")}>
              {isOpen ? "▾" : "▸"}
            </button>
            <a
              className="name"
              href={address(`${base}/browse`)}
              tabIndex={-1}
              onClick={(event) => {
                event.preventDefault();
                navigate(`${base}/browse`);
              }}
            >
              {ROOT_LABEL}
            </a>
            {actionsButton({ folder: "" }, "f:", ROOT_LABEL)}
          </div>
          {isOpen && contents("")}
        </li>
      </ul>
      {busy && (
        <p role="status" className="meta">
          Working…
        </p>
      )}
      {report && (
        <div role="status" className="report">
          {report.said && <p>{report.said}</p>}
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
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          label={"doc" in menu.target ? menu.target.doc.title : menu.target.folder || ROOT_LABEL}
          items={menuItems(menu.target)}
          onClose={closeMenu}
        />
      )}
      {dialog && <TreeDialog dialog={dialog} onClose={() => setDialog(null)} />}
      {dropped && (
        <Dialog title="Move document" onClose={() => setDropped(null)}>
          <p>
            Move “{dropped.doc.title}” to <code>{dropped.folder || ROOT_LABEL}</code>? Links to it are rewritten.
          </p>
          <p className="dialog-actions">
            <button
              type="button"
              disabled={busy}
              data-autofocus
              onClick={() => {
                setDropped(null);
                void move(dropped.doc, dropped.folder);
              }}
            >
              Move
            </button>
            <button type="button" onClick={() => setDropped(null)}>
              Cancel
            </button>
          </p>
        </Dialog>
      )}
    </nav>
  );
}

function TreeDialog({ dialog, onClose }: { dialog: Asking; onClose: () => void }) {
  switch (dialog.kind) {
    case "new-folder":
      return <NewFolderDialog parent={dialog.folder} onClose={onClose} />;
    case "move":
      return <MoveDialog doc={dialog.doc} onClose={onClose} />;
    case "trash-document":
      return <TrashDocumentDialog doc={dialog.doc} onClose={onClose} />;
    case "trash-folder":
      return <TrashFolderDialog path={dialog.folder} onClose={onClose} />;
    case "properties":
      return "doc" in dialog.target ? (
        <PropertiesDialog doc={dialog.target.doc} onClose={onClose} />
      ) : (
        <PropertiesDialog folder={dialog.target.folder} onClose={onClose} />
      );
  }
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
