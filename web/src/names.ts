/** A name the API accepts as a markdown file: it ends in .md and has something before that. */
export function isMarkdownName(name: string): boolean {
  return name.length > 3 && name.toLowerCase().endsWith(".md");
}

/**
 * The name a document gets from its file: the file name without `.md`. A
 * document's name differs from this only after a rename.
 */
export function stem(path: string): string {
  const file = path.split("/").pop() ?? "";
  return isMarkdownName(file) ? file.slice(0, -3) : file;
}

export function folderOf(path: string): string {
  return path.split("/").slice(0, -1).join("/");
}

export function join(folder: string, name: string): string {
  return folder ? `${folder}/${name}` : name;
}
