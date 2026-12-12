import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import { Dialog } from "./Dialog";
import { useDomain, useSession, useTree } from "./context";
import { contentsOf, moveDocument, trashFolder, type TrashReport } from "./documentActions";
import { actorLabel, when } from "./format";
import { FolderPicker } from "./FolderPicker";
import { Link, Problem } from "./Link";
import { encodePath } from "./links";
import { folderOf } from "./names";
import { match, navigate, useLocation } from "./router";
import type { DocumentFull, Folder, Summary } from "./types";

const toError = (failure: unknown) => (failure instanceof Error ? failure : new Error(String(failure)));

/** Puts a document in another folder, and names the file if you wish. */
export function MoveDialog({ doc, onClose }: { doc: Summary; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed } = useTree();
  const [folder, setFolder] = useState(folderOf(doc.path));
  const [file, setFile] = useState(doc.path.split("/").pop() ?? "");
  const [error, setError] = useState<Error>();
  const [notice, setNotice] = useState<string>();
  const [busy, setBusy] = useState(false);
  const path = folder ? `${folder}/${file}` : file;

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      // The tree's copy of the version may be older than the document.
      const current = await api.request<DocumentFull>("GET", `/domains/${domain.id}/documents/${doc.id}`);
      const { said } = await moveDocument(
        api,
        domain.id,
        { id: doc.id, path: current.data.path, title: current.data.title, version: current.version ?? doc.version },
        path,
      );
      changed();
      if (said === "Moved.") onClose();
      else {
        setNotice(said);
        setBusy(false);
      }
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <Dialog title={`Move “${doc.title}”`} onClose={onClose}>
      <form onSubmit={submit}>
        <p className="field-label">To folder</p>
        <FolderPicker value={folder} onChange={setFolder} />
        <label>
          File name
          <input data-autofocus value={file} onChange={(event) => setFile(event.target.value)} required />
        </label>
        <p className="meta">
          The document moves to <code>{path}</code>. Links to it are rewritten. Its name follows the file name unless it was renamed.
        </p>
        {notice && <p role="status">{notice}</p>}
        {error && <Problem error={error} />}
        <p className="dialog-actions">
          {notice ? (
            <button type="button" onClick={onClose}>
              Close
            </button>
          ) : (
            <>
              <button type="submit" disabled={busy || !file.trim() || path === doc.path}>
                Move
              </button>
              <button type="button" onClick={onClose}>
                Cancel
              </button>
            </>
          )}
        </p>
      </form>
    </Dialog>
  );
}

/** Sends a document to the trash, after asking. */
export function TrashDocumentDialog({ doc, onClose }: { doc: Summary; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed } = useTree();
  const here = useLocation().path;
  const [error, setError] = useState<Error>();
  const [busy, setBusy] = useState(false);

  async function confirm() {
    setBusy(true);
    setError(undefined);
    try {
      const { version } = await api.request<DocumentFull>("GET", `/domains/${domain.id}/documents/${doc.id}`);
      await api.request("DELETE", `/domains/${domain.id}/documents/${doc.id}`, { version: version ?? doc.version });
      changed();
      onClose();
      const open = ["doc", "edit", "history"].some((screen) => match(`/d/:domain/${screen}/:id`, here)?.id === doc.id);
      if (open) navigate(`/d/${domain.id}/browse/${encodePath(folderOf(doc.path))}`);
    } catch (failure) {
      setError(toError(failure));
      setBusy(false);
    }
  }

  return (
    <Dialog title="Move to trash" onClose={onClose}>
      <p>“{doc.title}” goes to the trash, where it can be restored.</p>
      {error && <Problem error={error} />}
      <p className="dialog-actions">
        <button type="button" className="destructive" disabled={busy} data-autofocus onClick={() => void confirm()}>
          Move to trash
        </button>
        <button type="button" onClick={onClose}>
          Cancel
        </button>
      </p>
    </Dialog>
  );
}

/** Sends every document under a folder to the trash, after asking. */
export function TrashFolderDialog({ path, onClose }: { path: string; onClose: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const { changed } = useTree();
  const here = useLocation().path;
  const [count, setCount] = useState<number>();
  const [error, setError] = useState<Error>();
  const [report, setReport] = useState<TrashReport>();
  const [busy, setBusy] = useState(false);
  const name = path.split("/").pop();

  useEffect(() => {
    let current = true;
    contentsOf(api, domain.id, path).then(
      (found) => current && setCount(found.documents.length),
      (failure) => current && setError(toError(failure)),
    );
    return () => {
      current = false;
    };
  }, [api, domain.id, path]);

  async function confirm() {
    setBusy(true);
    setError(undefined);
    try {
      const result = await trashFolder(api, domain.id, path);
      changed();
      setReport(result);
      if (result.failed.length === 0) {
        onClose();
        const inside = (at: string | undefined) => at !== undefined && (at === path || at.startsWith(`${path}/`));
        if (inside(match("/d/:domain/browse/*path", here)?.path) || match("/d/:domain/doc/:id", here)) {
          navigate(`/d/${domain.id}/browse/${encodePath(path.split("/").slice(0, -1).join("/"))}`);
        }
      }
    } catch (failure) {
      setError(toError(failure));
    }
    setBusy(false);
  }

  return (
    <Dialog title="Move folder contents to trash" onClose={onClose}>
      {report ? (
        <>
          <p>
            {report.trashed} {report.trashed === 1 ? "document" : "documents"} moved to the trash.
          </p>
          {report.failed.map((one, i) => (
            <p key={i} className="problem">
              {one.title}: {one.reason}
            </p>
          ))}
        </>
      ) : (
        <p>
          {count === undefined && !error
            ? "Counting…"
            : count === 0
              ? `“${name}” has no documents. The empty folder is removed.`
              : `Every document in “${name}” and its folders (${count}) goes to the trash, where each can be restored. The folders disappear once they are empty.`}
        </p>
      )}
      {error && <Problem error={error} />}
      <p className="dialog-actions">
        {report ? (
          <button type="button" onClick={onClose}>
            Close
          </button>
        ) : (
          <>
            <button type="button" className="destructive" disabled={busy || count === undefined} data-autofocus onClick={() => void confirm()}>
              Move to trash
            </button>
            <button type="button" onClick={onClose}>
              Cancel
            </button>
          </>
        )}
      </p>
    </Dialog>
  );
}

function Fact({ term, children }: { term: string; children: ReactNode }) {
  return (
    <>
      <dt>{term}</dt>
      <dd>{children}</dd>
    </>
  );
}

/** What is known about a document or a folder. */
export function PropertiesDialog({ doc, folder, onClose }: { doc?: Summary; folder?: string; onClose: () => void }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const [full, setFull] = useState<DocumentFull>();
  const [inside, setInside] = useState<Folder>();
  const [error, setError] = useState<Error>();

  useEffect(() => {
    let current = true;
    const done = (failure: unknown) => current && setError(toError(failure));
    if (doc) {
      api.get<DocumentFull>(`/domains/${domain.id}/documents/${doc.id}`).then((found) => current && setFull(found), done);
    } else {
      api.get<Folder>(`/domains/${domain.id}/folders`, { query: { path: folder ?? "" } }).then((found) => current && setInside(found), done);
    }
    return () => {
      current = false;
    };
  }, [api, domain.id, doc, folder]);

  const shown = full ?? doc;
  return (
    <Dialog title="Properties" onClose={onClose}>
      {error && <Problem error={error} />}
      <dl className="facts">
        {doc && shown && (
          <>
            <Fact term="Name">{shown.title}</Fact>
            <Fact term="Path">{shown.path}</Fact>
            <Fact term="Type">{shown.type}</Fact>
            {shown.status && <Fact term="Status">{shown.status}</Fact>}
            {full && full.tags.length > 0 && <Fact term="Tags">{full.tags.join(", ")}</Fact>}
            {full?.file && <Fact term="Size">{formatSize(full.file.size)}</Fact>}
            <Fact term="Created">
              {when(shown.created)} by {actorLabel(full?.created_by ?? shown.updated_by, me)}
            </Fact>
            <Fact term="Updated">
              {when(shown.updated)} by {actorLabel(shown.updated_by, me)}
              {full?.updated_via && ` via ${full.updated_via}`}
            </Fact>
            <Fact term="ID">
              <code>{doc.id}</code>
            </Fact>
          </>
        )}
        {!doc && (
          <>
            <Fact term="Name">{folder ? (folder.split("/").pop() ?? folder) : domain.name}</Fact>
            <Fact term="Path">{folder || "/ (the top of the domain)"}</Fact>
            {inside && (
              <>
                <Fact term="Documents">{inside.documents.length}</Fact>
                <Fact term="Folders">{inside.folders.length}</Fact>
              </>
            )}
          </>
        )}
      </dl>
      <p className="dialog-actions">
        {doc && (
          <Link to={`/d/${domain.id}/history/${doc.id}`}>
            History
          </Link>
        )}
        <button type="button" data-autofocus onClick={onClose}>
          Close
        </button>
      </p>
    </Dialog>
  );
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
