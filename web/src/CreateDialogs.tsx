import { type FormEvent, useState } from "react";
import { Dialog } from "./Dialog";
import { useDomain, useSession, useTree } from "./context";
import { createFolder } from "./documentActions";
import { FolderPicker, validFolderName } from "./FolderPicker";
import { Problem } from "./Link";
import { encodePath } from "./links";
import { defaultTitle, isTextKind, join, kindOf } from "./names";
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
        <p className="field-label">Folder</p>
        <FolderPicker value={where} onChange={setWhere} />
        <label>
          File name
          <input data-autofocus value={name} onChange={(event) => setName(event.target.value)} required />
        </label>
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
        <p className="field-label">Folder</p>
        <FolderPicker value={where} onChange={setWhere} />
        <label>
          Forum name
          <input data-autofocus value={name} maxLength={150} onChange={(event) => setName(event.target.value)} required />
        </label>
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
        <p className="field-label">Inside</p>
        <FolderPicker value={where} onChange={setWhere} />
        <label>
          Folder name
          <input data-autofocus value={name} maxLength={200} onChange={(event) => setName(event.target.value)} required />
        </label>
        <p className="meta">Use / between names to make several levels at once.</p>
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
