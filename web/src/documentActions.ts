import type { Api } from "./api";
import { defaultTitle } from "./names";
import type { DocumentFull, Folder, Moved, Summary } from "./types";

export interface MoveResult {
  doc: Moved;
  /** What to tell the person. */
  said: string;
}

/**
 * Moves a document. A name that matched its file keeps matching it; a renamed
 * one stays as renamed. The move itself is one commit; following the name is a
 * second, and if it fails the move still stands.
 */
export async function moveDocument(
  api: Api,
  domain: string,
  doc: { id: string; path: string; title: string; version: string },
  path: string,
  reason?: string,
): Promise<MoveResult> {
  const url = `/domains/${domain}/documents/${doc.id}`;
  const { data } = await api.request<Moved>("POST", `${url}/move`, {
    version: doc.version,
    body: { path, reason: reason || undefined },
  });
  let moved = data;
  let said = "Moved.";
  if (doc.title === defaultTitle(doc.path) && defaultTitle(data.path) !== data.title) {
    try {
      const named = await api.request<DocumentFull>("PUT", url, { version: data.version, body: { title: defaultTitle(data.path) } });
      moved = { ...data, title: named.data.title, version: named.data.version };
    } catch {
      said = "Moved, but the name could not follow the new file name. Rename it from the tree.";
    }
  }
  if (data.links_rewritten > 0) said += ` ${data.links_rewritten} link${data.links_rewritten === 1 ? "" : "s"} rewritten.`;
  return { doc: moved, said };
}

export async function createFolder(api: Api, domain: string, path: string): Promise<void> {
  await api.request("POST", `/domains/${domain}/folders`, { body: { path } });
}

export interface Contents {
  /** Every folder under the one asked for, itself included. */
  folders: string[];
  documents: Summary[];
}

/** Everything under a folder, read one folder at a time. */
export async function contentsOf(api: Api, domain: string, path: string): Promise<Contents> {
  const found: Contents = { folders: [path], documents: [] };
  const read = await api.get<Folder>(`/domains/${domain}/folders`, { query: { path } });
  found.documents.push(...read.documents);
  for (const name of read.folders) {
    const inner = await contentsOf(api, domain, path ? `${path}/${name}` : name);
    found.folders.push(...inner.folders);
    found.documents.push(...inner.documents);
  }
  return found;
}

export interface TrashReport {
  trashed: number;
  failed: { title: string; reason: string }[];
}

/**
 * Sends every document under a folder to the trash, one by one, then removes
 * the folders that were made on their own. Each document can be restored
 * from the trash. One failure does not stop the rest.
 */
export async function trashFolder(api: Api, domain: string, path: string): Promise<TrashReport> {
  const report: TrashReport = { trashed: 0, failed: [] };
  const { folders, documents } = await contentsOf(api, domain, path);
  for (const doc of documents) {
    try {
      // The tree's copy of the version may be older than the document.
      const { version } = await api.request<DocumentFull>("GET", `/domains/${domain}/documents/${doc.id}`);
      await api.request("DELETE", `/domains/${domain}/documents/${doc.id}`, { version: version ?? doc.version });
      report.trashed++;
    } catch (failure) {
      report.failed.push({ title: doc.title, reason: failure instanceof Error ? failure.message : String(failure) });
    }
  }
  if (report.failed.length === 0) {
    // Deepest first. A folder with no marker answers 404, which is fine.
    for (const folder of [...folders].reverse()) {
      if (folder === "") continue;
      try {
        await api.request("DELETE", `/domains/${domain}/folders`, { query: { path: folder } });
      } catch {
        // Not made on its own, or already gone.
      }
    }
  }
  return report;
}
