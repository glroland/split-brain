import { useCallback, useEffect, useRef, useState } from "react";
import { ROOT_LABEL } from "./Tree";
import { useDomain, useSession, useTree } from "./context";
import { createFolder } from "./documentActions";
import { Problem } from "./Link";
import { join } from "./names";
import { canWrite, type Folder } from "./types";

const toError = (failure: unknown) => (failure instanceof Error ? failure : new Error(String(failure)));

function ancestors(path: string): Set<string> {
  const found = new Set([""]);
  let at = "";
  for (const part of path.split("/").filter(Boolean)) found.add((at = join(at, part)));
  return found;
}

/** A name that can be a folder's: one name, or several with / between them. */
export function validFolderName(name: string): boolean {
  const parts = name.split("/");
  return parts.every((part) => part.trim() !== "" && !part.startsWith(".") && !/[\\:]/.test(part));
}

/**
 * Choose a folder by clicking through the domain's folders, or make a new
 * one inside the chosen folder. A folder made here lasts while empty.
 */
export function FolderPicker({ value, onChange }: { value: string; onChange: (path: string) => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed } = useTree();
  const [open, setOpen] = useState<ReadonlySet<string>>(() => ancestors(value));
  const [nodes, setNodes] = useState<Record<string, string[]>>({});
  const [error, setError] = useState<Error>();
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const asked = useRef(new Set<string>());

  const load = useCallback(
    async (path: string) => {
      try {
        const folder = await api.get<Folder>(`/domains/${domain.id}/folders`, { query: { path } });
        setNodes((all) => ({ ...all, [path]: folder.folders }));
      } catch (failure) {
        setError(toError(failure));
      }
    },
    [api, domain.id],
  );

  useEffect(() => {
    for (const path of open) {
      if (asked.current.has(path)) continue;
      asked.current.add(path);
      void load(path);
    }
  }, [open, load]);

  const toggle = (path: string) =>
    setOpen((now) => {
      const next = new Set(now);
      if (!next.delete(path)) next.add(path);
      return next;
    });

  async function add() {
    const wanted = name.trim();
    if (!validFolderName(wanted)) return;
    setBusy(true);
    setError(undefined);
    const path = join(value, wanted);
    try {
      await createFolder(api, domain.id, path);
      asked.current.delete(value);
      setOpen((now) => new Set([...now, ...ancestors(path)]));
      await load(value);
      changed();
      onChange(path);
      setAdding(false);
      setName("");
    } catch (failure) {
      setError(toError(failure));
    } finally {
      setBusy(false);
    }
  }

  const row = (path: string, label: string) => {
    const isOpen = open.has(path);
    const children = nodes[path];
    return (
      <li key={`f:${path}`} role="treeitem" aria-expanded={isOpen} aria-selected={value === path}>
        <div className={`row${value === path ? " current" : ""}`}>
          <button type="button" className="twist" aria-label={`${isOpen ? "Collapse" : "Expand"} ${label}`} onClick={() => toggle(path)}>
            {isOpen ? "▾" : "▸"}
          </button>
          <button type="button" className="name" onClick={() => onChange(path)}>
            📁 {label}
          </button>
        </div>
        {isOpen && (
          <ul role="group">
            {!children && <li role="none" className="note">Loading…</li>}
            {children?.map((child) => row(join(path, child), child))}
          </ul>
        )}
      </li>
    );
  };

  return (
    <div className="folder-picker">
      <ul role="tree" aria-label="Folders" className="picker-tree">
        {row("", ROOT_LABEL)}
      </ul>
      {error && <Problem error={error} />}
      {canWrite(domain) &&
        (adding ? (
          <div className="picker-new">
            <label>
              New folder in {value ? `“${value}”` : `“${ROOT_LABEL}”`}
              <input
                data-autofocus
                value={name}
                maxLength={200}
                disabled={busy}
                onChange={(event) => setName(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Escape") {
                    event.stopPropagation();
                    setAdding(false);
                  } else if (event.key === "Enter") {
                    event.preventDefault();
                    void add();
                  }
                }}
              />
            </label>
            <button type="button" disabled={busy || !validFolderName(name.trim())} onClick={() => void add()}>
              Create folder
            </button>{" "}
            <button type="button" onClick={() => setAdding(false)}>
              Cancel
            </button>
          </div>
        ) : (
          <button type="button" onClick={() => setAdding(true)}>
            New folder…
          </button>
        ))}
    </div>
  );
}
