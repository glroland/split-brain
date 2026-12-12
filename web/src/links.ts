/**
 * Where a markdown link points inside the domain, or null when it is not a
 * link to a document (a URL, an absolute path, a bare #fragment, a non-.md
 * file, or a path that would leave the domain). `from` is the path of the
 * document holding the link.
 */
export function resolveLink(from: string, href: string): { path: string; fragment: string } | null {
  const found = resolveTarget(from, href);
  return found && found.path.toLowerCase().endsWith(".md") ? found : null;
}

/** Like `resolveLink`, for a target of any type, such as an embedded image. */
export function resolveTarget(from: string, href: string): { path: string; fragment: string } | null {
  if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("/") || href.startsWith("#") || href.startsWith("//")) {
    return null;
  }
  const cut = href.search(/[#?]/);
  const target = cut === -1 ? href : href.slice(0, cut);
  const fragment = cut === -1 ? "" : href.slice(cut);
  let decoded: string;
  try {
    decoded = decodeURIComponent(target);
  } catch {
    return null;
  }
  const parts = from.split("/").slice(0, -1);
  for (const part of decoded.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") {
      if (parts.length === 0) return null;
      parts.pop();
    } else parts.push(part);
  }
  const path = parts.join("/");
  return path ? { path, fragment } : null;
}

/** A relative link from one document path to another, for `[[` autocomplete. */
export function relativeLink(from: string, to: string): string {
  const here = from.split("/").slice(0, -1);
  const there = to.split("/");
  let common = 0;
  while (common < here.length && common < there.length - 1 && here[common] === there[common]) common++;
  const up = here.length - common;
  const rest = there.slice(common).map(encodeURIComponent);
  return [...Array<string>(up).fill(".."), ...rest].join("/");
}

export function encodePath(path: string): string {
  return path.split("/").filter(Boolean).map(encodeURIComponent).join("/");
}

/** The quick New document screen, opened on a folder. */
export function newDocument(base: string, folder: string): string {
  return folder ? `${base}/new?folder=${encodeURIComponent(folder)}` : `${base}/new`;
}

/** The Upload screen, opened on a folder. */
export function uploadPage(base: string, folder: string): string {
  return folder ? `${base}/upload?folder=${encodeURIComponent(folder)}` : `${base}/upload`;
}
