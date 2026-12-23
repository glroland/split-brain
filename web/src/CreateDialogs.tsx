import { type FormEvent, useState } from "react";
import { Dialog } from "./Dialog";
import { useDomain, useSession, useTree } from "./context";
import { createFolder } from "./documentActions";
import { FolderPicker, validFolderName } from "./FolderPicker";
import { Problem } from "./Link";
import { encodePath } from "./links";
import { defaultTitle, isMarkdownName, isTextKind, join, kindOf } from "./names";
import { navigate } from "./router";
import type { DocumentFull } from "./types";

const toError = (failure: unknown) => (failure instanceof Error ? failure : new Error(String(failure)));

/** Start an empty document in a folder you choose, or in a new one. */
export function NewDocumentDialog({ folder, name: first = "", onClose }: { folder: string; name?: string; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed } = useTree();
  const [where, setWhere] = useState(folder);
  const [name, setName] = useState(first);
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  // Only text can be started empty; other files are added by choosing or dropping them.
  const file = name.split("/").pop() ?? "";
  const valid = file !== "" && !file.startsWith(".") && isTextKind(kindOf(file));
  const path = join(where, name);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("POST", `/domains/${domain.id}/documents`, {
        body: { path, title: defaultTitle(path) },
      });
      changed();
      onClose();
      navigate(`/d/${domain.id}/edit/${data.id}`);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <Dialog title="New document" onClose={onClose}>
      <form onSubmit={submit}>
        <label>
          File name
          <input data-autofocus value={name} onChange={(event) => setName(event.target.value)} required />
        </label>
        <p className="field-label">Folder</p>
        <FolderPicker value={where} onChange={setWhere} />
        <p className="meta">
          A markdown (.md), text (.txt), YAML (.yaml), JSON (.json) or CSV (.csv) file, made at{" "}
          <code>{path || "…"}</code>. The document is named after the file, extension included; rename it from the tree. To add images, PDFs and
          other files, choose or drop them in the tree.
        </p>
        {error && <Problem error={error} />}
        <p className="dialog-actions">
          <button type="submit" disabled={busy || !valid}>
            Create
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </p>
      </form>
    </Dialog>
  );
}

/** Start a forum in a folder you choose. Its file ends in .forum, and it opens when made. */
export function NewForumDialog({ folder, onClose }: { folder: string; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed, reveal } = useTree();
  const [where, setWhere] = useState(folder);
  const [name, setName] = useState("");
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  const wanted = name.trim().replace(/\.forum$/i, "");
  const valid = wanted !== "" && wanted.length <= 150 && !wanted.startsWith(".") && !/[\\/:]/.test(wanted);
  const path = join(where, `${wanted}.forum`);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      const { data } = await api.request<DocumentFull>("POST", `/domains/${domain.id}/forums`, { body: { path, title: wanted } });
      changed();
      reveal(where);
      onClose();
      navigate(`/d/${domain.id}/doc/${data.id}`);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <Dialog title="New forum" onClose={onClose}>
      <form onSubmit={submit}>
        <label>
          Forum name
          <input data-autofocus value={name} maxLength={150} onChange={(event) => setName(event.target.value)} required />
        </label>
        <p className="field-label">Folder</p>
        <FolderPicker value={where} onChange={setWhere} />
        <p className="meta">
          People and agents exchange short messages in a forum, rather than whole documents. It is made at <code>{valid ? path : "…"}</code>.
        </p>
        {error && <Problem error={error} />}
        <p className="dialog-actions">
          <button type="submit" disabled={busy || !valid}>
            Create
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </p>
      </form>
    </Dialog>
  );
}

/** A file name for a page, from its title: lower case words joined by hyphens, ending in .md. */
export function importName(title: string): string {
  const words = title
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 60)
    .replace(/-+$/, "");
  return `${words || "imported-page"}.md`;
}

interface Imported {
  title: string;
  markdown: string;
  source: string;
}

/**
 * Bring in a web page as markdown. The server fetches the page and has the AI
 * keep its main content; the result is shown here to read and correct, and
 * only saved, as an unreviewed document that names its source, when asked.
 */
export function ImportUrlDialog({ folder, onClose }: { folder: string; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed, reveal } = useTree();
  const [where, setWhere] = useState(folder);
  const [url, setUrl] = useState("");
  const [page, setPage] = useState<Imported>();
  const [name, setName] = useState("");
  const [markdown, setMarkdown] = useState("");
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  async function fetchPage(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      const { data } = await api.request<Imported>("POST", `/domains/${domain.id}/import-url`, { body: { url: url.trim() } });
      setPage(data);
      setMarkdown(data.markdown);
      setName(importName(data.title));
    } catch (failure) {
      setError(toError(failure));
    }
    setBusy(false);
  }

  const file = name.trim();
  const valid = markdown.trim() !== "" && file !== "" && !file.startsWith(".") && !/[\\/:]/.test(file) && isMarkdownName(file);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!page) return;
    setBusy(true);
    setError(undefined);
    try {
      const path = join(where, file);
      const { data } = await api.request<DocumentFull>("POST", `/domains/${domain.id}/documents`, {
        body: { path, title: defaultTitle(path), body: markdown, status: "unreviewed", source: page.source },
      });
      changed();
      reveal(where);
      onClose();
      navigate(`/d/${domain.id}/doc/${data.id}`);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  if (!page) {
    return (
      <Dialog title="Import from URL" onClose={onClose}>
        <form onSubmit={fetchPage}>
          <label>
            Web address
            <input data-autofocus type="url" value={url} placeholder="https://example.com/article" onChange={(event) => setUrl(event.target.value)} required />
          </label>
          <p className="meta">
            The server fetches the page and the AI keeps its main text as markdown, without the menus, adverts and the rest. The page's text goes to
            the AI model, so a domain admin must have turned AI chat on. Nothing is saved until you have read the result.
          </p>
          {error && <Problem error={error} />}
          <p className="dialog-actions">
            <button type="submit" disabled={busy || url.trim() === ""}>
              {busy ? "Importing…" : "Import"}
            </button>
            <button type="button" onClick={onClose}>
              Cancel
            </button>
          </p>
        </form>
      </Dialog>
    );
  }

  return (
    <Dialog title="Check the imported page" onClose={onClose}>
      <form onSubmit={save}>
        <p className="meta">
          From <code>{page.source}</code>. Edit it if needed; it is saved as an unreviewed document.
        </p>
        <textarea aria-label="Markdown" rows={14} value={markdown} onChange={(event) => setMarkdown(event.target.value)} />
        <label>
          File name
          <input value={name} onChange={(event) => setName(event.target.value)} required />
        </label>
        <p className="field-label">Folder</p>
        <FolderPicker value={where} onChange={setWhere} />
        {error && <Problem error={error} />}
        <p className="dialog-actions">
          <button type="submit" disabled={busy || !valid}>
            Save
          </button>
          <button type="button" onClick={() => setPage(undefined)}>
            Back
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </p>
      </form>
    </Dialog>
  );
}

/** Make a folder inside a folder you choose. It lasts while empty. */
export function NewFolderDialog({ parent, onClose }: { parent: string; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed, reveal } = useTree();
  const [where, setWhere] = useState(parent);
  const [name, setName] = useState("");
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);
  const wanted = name.trim();

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const path = join(where, wanted);
    try {
      await createFolder(api, domain.id, path);
      changed();
      reveal(path);
      onClose();
      navigate(`/d/${domain.id}/browse/${encodePath(path)}`);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <Dialog title="New folder" onClose={onClose}>
      <form onSubmit={submit}>
        <label>
          Folder name
          <input data-autofocus value={name} maxLength={200} onChange={(event) => setName(event.target.value)} required />
        </label>
        <p className="meta">Use / between names to make several levels at once.</p>
        <p className="field-label">Inside</p>
        <FolderPicker value={where} onChange={setWhere} />
        {error && <Problem error={error} />}
        <p className="dialog-actions">
          <button type="submit" disabled={busy || !validFolderName(wanted)}>
            Create
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </p>
      </form>
    </Dialog>
  );
}
