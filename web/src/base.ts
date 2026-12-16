/**
 * The path the app is served under, such as `/split-brain` behind a proxy that
 * strips it, or nothing at the root of a host. The web container writes it into
 * index.html at startup. Screens use paths without it: only the address bar,
 * link targets, sign-in and the calls to this host add it.
 */
export function basePath(): string {
  const meta = globalThis.document?.querySelector('meta[name="split-brain-base"]');
  return meta?.getAttribute("content")?.replace(/\/+$/, "") ?? "";
}

/** The address of one of the app's own paths, such as `/d/1/trash`. */
export function address(path: string): string {
  return `${basePath()}${path}`;
}

/** The app's own path for an address, the reverse of `address`. */
export function appPath(pathname: string): string {
  const base = basePath();
  if (pathname === base) return "/";
  return base && pathname.startsWith(`${base}/`) ? pathname.slice(base.length) : pathname;
}
