/** A name the API accepts as a markdown file: it ends in .md and has something before that. */
export function isMarkdownName(name: string): boolean {
  return name.length > 3 && name.toLowerCase().endsWith(".md");
}

/**
 * A file name without its extension.
 */
export function stem(path: string): string {
  const file = path.split("/").pop() ?? "";
  const dot = file.lastIndexOf(".");
  return dot > 0 ? file.slice(0, dot) : file;
}

/**
 * The name a document is given when its file is added: the whole file name
 * for markdown (so `note.md` stays `note.md`), and the file name without its
 * extension for every other type.
 */
export function defaultTitle(path: string): string {
  return isMarkdownName(path.split("/").pop() ?? "") ? (path.split("/").pop() ?? "") : stem(path);
}

/** Extensions of the types whose content is text, and their type. The API has the same table. */
const TEXT_EXTENSIONS: Record<string, string> = {
  md: "markdown",
  txt: "text",
  log: "text",
  yaml: "yaml",
  yml: "yaml",
  json: "json",
  csv: "csv",
  tsv: "tsv",
  jsonl: "jsonl",
  ndjson: "jsonl",
  xml: "xml",
  xsd: "xml",
  rss: "xml",
  html: "html",
  htm: "html",
  css: "css",
  toml: "toml",
  ini: "config",
  cfg: "config",
  conf: "config",
  properties: "config",
  rst: "rst",
  adoc: "asciidoc",
  asciidoc: "asciidoc",
  tex: "latex",
  bib: "latex",
  ics: "calendar",
  vcf: "contact",
  diff: "diff",
  patch: "diff",
};

/** A document's type, from its file name. The API decides it the same way. */
export function kindOf(path: string): string {
  const file = (path.split("/").pop() ?? "").toLowerCase();
  const ext = file.includes(".") ? file.slice(file.lastIndexOf(".") + 1) : "";
  if (Object.hasOwn(TEXT_EXTENSIONS, ext)) return TEXT_EXTENSIONS[ext]!;
  switch (ext) {
    case "png":
    case "jpg":
    case "jpeg":
    case "gif":
    case "webp":
    case "avif":
    case "bmp":
    case "svg":
      return "image";
    case "pdf":
      return "pdf";
    case "forum":
      return "forum";
    default:
      return "file";
  }
}

/** The short code and colour family of a type's badge in the folder tree. */
const BADGES: Record<string, [code: string, family: string]> = {
  markdown: ["MD", "writing"],
  text: ["TXT", "writing"],
  rst: ["RST", "writing"],
  asciidoc: ["ADC", "writing"],
  latex: ["TEX", "writing"],
  forum: ["F", "forum"],
  yaml: ["YML", "data"],
  json: ["JSN", "data"],
  jsonl: ["JSL", "data"],
  csv: ["CSV", "data"],
  tsv: ["TSV", "data"],
  toml: ["TML", "data"],
  config: ["CFG", "data"],
  xml: ["XML", "data"],
  calendar: ["ICS", "data"],
  contact: ["VCF", "data"],
  html: ["HTM", "web"],
  css: ["CSS", "web"],
  diff: ["DIF", "web"],
  image: ["IMG", "media"],
  pdf: ["PDF", "media"],
  file: ["FIL", "other"],
};

export function typeBadge(kind: string): { code: string; family: string } {
  const [code, family] = Object.hasOwn(BADGES, kind) ? BADGES[kind]! : [kind.slice(0, 3).toUpperCase() || "FIL", "other"];
  return { code, family };
}

/** Types whose content is text, so they have an editor. */
export function isTextKind(kind: string): boolean {
  return Object.values(TEXT_EXTENSIONS).includes(kind);
}

/** Types shown and edited as a table: the text has one row per line and a separator between cells. */
export function isTableKind(kind: string): boolean {
  return kind === "csv" || kind === "tsv";
}

/** What the editor treats a document type as. Types it has no syntax for are plain text. */
export type EditorLanguage =
  | "markdown" | "yaml" | "json" | "jsonl" | "xml" | "html" | "css" | "toml" | "config" | "latex" | "diff" | "plain";

const LANGUAGES: readonly string[] = ["markdown", "yaml", "json", "jsonl", "xml", "html", "css", "toml", "config", "latex", "diff"];

export function languageFor(kind: string): EditorLanguage {
  return LANGUAGES.includes(kind) ? (kind as EditorLanguage) : "plain";
}

/** The largest file the API accepts. */
export const maxFile = 25 * 1024 * 1024;

export function folderOf(path: string): string {
  return path.split("/").slice(0, -1).join("/");
}

export function join(folder: string, name: string): string {
  return folder ? `${folder}/${name}` : name;
}
