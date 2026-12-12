import type { Api } from "./api";
import { isMarkdownName, join, stem } from "./names";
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
 * Adds markdown files to a folder, one document each, named after the file.
 * Anything else is refused, and an existing document is never overwritten
 * (the API answers 409). One failure does not stop the rest.
 */
export async function uploadMarkdown(api: Api, domain: string, folder: string, files: File[]): Promise<UploadReport> {
  const report: UploadReport = { created: 0, failed: [] };
  for (const file of files) {
    try {
      if (!isMarkdownName(file.name)) throw new Error("only markdown files (.md) can be added");
      const path = join(folder, file.name);
      const body = await readText(file);
      await api.request<DocumentFull>("POST", `/domains/${domain}/documents`, { body: { path, title: stem(path), body } });
      report.created++;
    } catch (failure) {
      report.failed.push({ name: file.name, reason: failure instanceof Error ? failure.message : String(failure) });
    }
  }
  return report;
}
