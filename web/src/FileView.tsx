import { type ChangeEvent, useEffect, useMemo, useState } from "react";
import { type Api } from "./api";
import { useSession } from "./context";
import { parseCsv, prettyJson } from "./csv";
import { Problem } from "./Link";
import { isTableKind, maxFile } from "./names";
import type { DocumentFull, Saved } from "./types";

const rowLimit = 500;

/** The text of a document that is not markdown, shown the way its type reads best. */
export function TextBody({ doc }: { doc: DocumentFull }) {
  const rows = useMemo(() => (isTableKind(doc.type) ? parseCsv(doc.body, doc.type === "tsv" ? "\t" : ",") : []), [doc.type, doc.body]);
  if (isTableKind(doc.type) && rows.length > 0) {
    const [head, ...rest] = rows;
    return (
      <div className="csv" role="region" aria-label="Table" tabIndex={0}>
        <table>
          <thead>
            <tr>{head!.map((cell, i) => <th key={i}>{cell}</th>)}</tr>
          </thead>
          <tbody>
            {rest.slice(0, rowLimit).map((row, r) => (
              <tr key={r}>{row.map((cell, i) => <td key={i}>{cell}</td>)}</tr>
            ))}
          </tbody>
        </table>
        {rest.length > rowLimit && <p className="meta">Showing the first {rowLimit} of {rest.length} rows. Edit the file to see the rest.</p>}
      </div>
    );
  }
  const text = doc.type === "json" ? prettyJson(doc.body) : doc.body;
  if (text === "") return <p className="meta">This file is empty.</p>;
  return (
    <pre className="plain" aria-label="File text" tabIndex={0}>
      {text}
    </pre>
  );
}

/** A stored file as a temporary address the browser can show, released when it is no longer needed. */
function useObjectUrl(api: Api, docUrl: string, version: string, wanted: boolean) {
  const [state, setState] = useState<{ url?: string; error?: Error }>({});
  useEffect(() => {
    if (!wanted) return;
    const controller = new AbortController();
    let made: string | undefined;
    setState({});
    api
      .blob(`${docUrl}/content`, { signal: controller.signal })
      .then((blob) => {
        if (controller.signal.aborted) return;
        made = URL.createObjectURL(blob);
        setState({ url: made });
      })
      .catch((failure: unknown) => {
        if (!controller.signal.aborted) setState({ error: failure instanceof Error ? failure : new Error(String(failure)) });
      });
    return () => {
      controller.abort();
      if (made) URL.revokeObjectURL(made);
    };
  }, [api, docUrl, version, wanted]);
  return state;
}

export const sizeLabel = (bytes: number) =>
  bytes < 1024 ? `${bytes} bytes` : bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;

/** An image, a PDF or any other file: shown if the browser can, always downloadable. */
export function FileBody({ doc, docUrl }: { doc: DocumentFull; docUrl: string }) {
  const { api } = useSession();
  const loads = doc.type === "image" || doc.type === "pdf";
  const { url, error } = useObjectUrl(api, docUrl, doc.version, loads);
  const [problem, setProblem] = useState<Error>();
  const name = doc.path.split("/").pop() ?? "file";

  async function download() {
    setProblem(undefined);
    try {
      const blob = await api.blob(`${docUrl}/content`);
      const address = URL.createObjectURL(blob);
      const link = Object.assign(globalThis.document.createElement("a"), { href: address, download: name });
      link.click();
      setTimeout(() => URL.revokeObjectURL(address), 1000);
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <div className="file">
      {doc.type === "image" && url && <img src={url} alt={doc.title} className="picture" />}
      {doc.type === "image" && !url && !error && <p role="status">Loading…</p>}
      {error && <Problem error={error} />}
      <p>
        {doc.type === "pdf" && url && (
          <>
            <a href={url} target="_blank" rel="noopener noreferrer">Open</a>{" "}
          </>
        )}
        <button type="button" onClick={() => void download()}>Download</button>
        {doc.file && (
          <span className="meta">
            {" "}
            {name} · {doc.file.media_type} · {sizeLabel(doc.file.size)}
          </span>
        )}
      </p>
      {doc.type === "file" && <p className="meta">This type of file has no preview.</p>}
      {problem && <Problem error={problem} />}
    </div>
  );
}

/** Replaces the bytes of a file that cannot be edited as text. */
export function ReplaceFile({ doc, docUrl, onSaved }: { doc: DocumentFull; docUrl: string; onSaved: (doc: DocumentFull) => void }) {
  const { api } = useSession();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Error>();

  async function choose(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    setError(undefined);
    if (file.size > maxFile) {
      setError(new Error("That file is larger than 25 MB."));
      return;
    }
    setBusy(true);
    try {
      const { data } = await api.request<Saved>("PUT", `${docUrl}/content`, { version: doc.version, raw: file });
      onSaved(data);
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    } finally {
      setBusy(false);
    }
  }

  return (
    <label className="replace">
      <span>{busy ? "Replacing…" : "Replace the file"}</span>
      <input type="file" disabled={busy} onChange={(event) => void choose(event)} aria-label="Replacement file" />
      {error && <Problem error={error} />}
    </label>
  );
}
