import { type DragEvent, useEffect, useRef, useState } from "react";
import { Dialog } from "../Dialog";
import { useDomain, useSession, useTree } from "../context";
import { FolderPicker } from "../FolderPicker";
import { useLocation } from "../router";
import { canWrite } from "../types";
import { type UploadReport, uploadFiles } from "../upload";

/**
 * Upload files into a folder: the one open in the tree (or named in the
 * address), changeable with the picker. A big box takes dropped files, and
 * clicking it chooses them. Each file becomes a document at once.
 */
export function Upload() {
  const { api } = useSession();
  const domain = useDomain();
  const { changed, reveal, revealed } = useTree();
  const asked = useLocation().search.get("folder");
  const [folder, setFolder] = useState(() => asked ?? revealed?.folder ?? "");
  // Asked again from the tree while this screen is open: follow it.
  const was = useRef(asked);
  useEffect(() => {
    if (was.current === asked) return;
    was.current = asked;
    setFolder(asked ?? "");
  }, [asked]);
  const [choosing, setChoosing] = useState(false);
  const [over, setOver] = useState(false);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<UploadReport | null>(null);
  const picker = useRef<HTMLInputElement>(null);

  if (!canWrite(domain)) return <p>You can read this domain but not change it.</p>;

  async function send(files: File[]) {
    if (files.length === 0 || busy) return;
    setBusy(true);
    setReport(null);
    const result = await uploadFiles(api, domain.id, folder, files);
    setBusy(false);
    setReport(result);
    if (result.created > 0) {
      changed();
      reveal(folder);
    }
  }

  const hasFiles = (event: DragEvent) => Array.from(event.dataTransfer.types).includes("Files");

  return (
    <section className="upload-page">
      <h1>Upload documents</h1>
      <p className="quick-path">
        <span className="meta">Into</span>
        <button type="button" className="quick-folder" title="Choose a folder" onClick={() => setChoosing(true)}>
          {folder ? `/ ${folder.split("/").join(" / ")} /` : "/"}
        </button>
      </p>
      <div
        className={`dropbox${over ? " over" : ""}`}
        role="button"
        tabIndex={0}
        aria-label="Drop files here, or press Enter to choose them"
        aria-disabled={busy}
        onClick={() => !busy && picker.current?.click()}
        onKeyDown={(event) => {
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            if (!busy) picker.current?.click();
          }
        }}
        onDragOver={(event) => {
          if (!hasFiles(event)) return;
          event.preventDefault();
          event.dataTransfer.dropEffect = "copy";
          setOver(true);
        }}
        onDragLeave={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setOver(false);
        }}
        onDrop={(event) => {
          if (!hasFiles(event)) return;
          event.preventDefault();
          setOver(false);
          void send(Array.from(event.dataTransfer.files));
        }}
      >
        <strong>{busy ? "Uploading…" : over ? "Drop to upload" : "Drop files here"}</strong>
        {!busy && <span className="meta">or click to choose files · up to 25 MB each</span>}
      </div>
      <p className="actions">
        <button type="button" className="primary" disabled={busy} onClick={() => picker.current?.click()}>
          Choose files
        </button>
      </p>
      <input
        ref={picker}
        type="file"
        multiple
        hidden
        aria-label="Files to upload"
        onChange={(event) => {
          void send(Array.from(event.target.files ?? []));
          event.target.value = "";
        }}
      />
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
      {choosing && (
        <Dialog title="Choose a folder" onClose={() => setChoosing(false)}>
          <FolderPicker value={folder} onChange={setFolder} />
          <p className="dialog-actions">
            <button type="button" className="primary" onClick={() => setChoosing(false)}>
              Use this folder
            </button>
          </p>
        </Dialog>
      )}
    </section>
  );
}
