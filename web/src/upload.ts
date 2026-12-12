import type { Api } from "./api";
import { defaultTitle, isMarkdownName, join, maxFile } from "./names";
import type { DocumentFull } from "./types";

export interface UploadReport {
  created: number;
  failed: { name: string; reason: string }[];
}

async function readText(file: File): Promise<string> {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
  } catch {
    throw new Error("it is not UTF-8 text");
  }
}

/**
 * Adds files to a folder, one document each, named after the file. A
 * markdown file is sent as text; any other file is sent as its bytes, and
 * the API decides its type from the extension. An existing document is never
 * overwritten (the API answers 409). One failure does not stop the rest.
 */
export async function uploadFiles(api: Api, domain: string, folder: string, files: File[]): Promise<UploadReport> {
  const report: UploadReport = { created: 0, failed: [] };
  for (const file of files) {
    try {
      const path = join(folder, file.name);
      if (isMarkdownName(file.name)) {
        const body = await readText(file);
        await api.request<DocumentFull>("POST", `/domains/${domain}/documents`, { body: { path, title: defaultTitle(path), body } });
      } else {
        if (file.size > maxFile) throw new Error("it is larger than 25 MB");
        await api.request<DocumentFull>("POST", `/domains/${domain}/files`, {
          query: { path, title: defaultTitle(path) },
          raw: file,
        });
      }
      report.created++;
    } catch (failure) {
      report.failed.push({ name: file.name, reason: failure instanceof Error ? failure.message : String(failure) });
    }
  }
  return report;
}
