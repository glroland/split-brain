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

/** A document's type, from its file name. The API decides it the same way. */
export function kindOf(path: string): string {
  const file = (path.split("/").pop() ?? "").toLowerCase();
  const ext = file.includes(".") ? file.slice(file.lastIndexOf(".") + 1) : "";
  switch (ext) {
    case "md":
      return "markdown";
    case "txt":
    case "log":
      return "text";
    case "yaml":
    case "yml":
      return "yaml";
    case "json":
      return "json";
    case "csv":
      return "csv";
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
    default:
      return "file";
  }
}

/** Types whose content is text, so they have an editor. */
export function isTextKind(kind: string): boolean {
  return ["markdown", "text", "yaml", "json", "csv"].includes(kind);
}

/** What the editor treats a document type as: markdown, YAML and JSON have their own, the rest are plain text. */
export function languageFor(kind: string): "markdown" | "yaml" | "json" | "plain" {
  return kind === "markdown" || kind === "yaml" || kind === "json" ? kind : "plain";
}

/** The largest file the API accepts. */
export const maxFile = 25 * 1024 * 1024;

export function folderOf(path: string): string {
  return path.split("/").slice(0, -1).join("/");
}

export function join(folder: string, name: string): string {
  return folder ? `${folder}/${name}` : name;
}
