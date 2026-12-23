import { vi } from "vitest";
import type { Auth } from "./auth";

export const work = { id: "11111111-1111-4111-8111-111111111111", name: "Work", colour: "#1d4ed8", archived: false, role: "read-write" };
export const home = { id: "22222222-2222-4222-8222-222222222222", name: "Personal", colour: "#facc15", archived: false, role: "admin" };

export const auth: Auth = { start: async () => {}, token: async () => "token", signOut: async () => {} };

export interface Call {
  method: string;
  path: string;
  query: URLSearchParams;
  body: unknown;
  headers: Record<string, string>;
}

type Handler = (call: Call) => Response | object | undefined;

export interface Who {
  domains: unknown[];
  system_admin: boolean;
}

/** Stubs fetch. `handlers` are tried in order; the first to answer wins. */
export function stubApi(who: unknown[] | Who, ...handlers: Handler[]) {
  const { domains, system_admin } = Array.isArray(who) ? { domains: who, system_admin: false } : who;
  const calls: Call[] = [];
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    const parsed = new URL(url, "http://localhost");
    const call: Call = {
      method: init?.method ?? "GET",
      path: parsed.pathname.replace("/api/v1", ""),
      query: parsed.searchParams,
      body: init?.body instanceof Blob ? { file: (init.body as File).name, size: init.body.size } : init?.body ? JSON.parse(String(init.body)) : undefined,
      headers: (init?.headers ?? {}) as Record<string, string>,
    };
    calls.push(call);
    if (call.path === "/me") {
      return Response.json({ actor: "user:1", client: "split-brain-web", email: "a@example.com", system_admin, domains });
    }
    for (const handler of handlers) {
      const answer = handler(call);
      if (answer instanceof Response) return answer;
      if (answer) return Response.json(answer);
    }
    // The folder tree beside every screen reads the domain's folders.
    if (call.path.endsWith("/folders")) return Response.json({ path: call.query.get("path") ?? "", folders: [], documents: [] });
    // As does the top folder's Recent changes panel.
    if (call.path.endsWith("/updates")) return Response.json({ items: [], bookmark: 0, more: false });
    return Response.json({ title: "Not Found", status: 404 }, { status: 404 });
  });
  vi.stubGlobal("fetch", fetch);
  return calls;
}

export const emptyFolder: Handler = (call) =>
  call.path.endsWith("/folders") ? { path: "", folders: [], documents: [] } : undefined;

export function summary(id: string, path: string, title: string) {
  return { id, path, title, type: "markdown", status: null, created: "2026-12-10T10:00:00Z", updated: "2026-12-11T10:00:00Z", updated_by: "user:1", version: "v1" };
}

export function document(id: string, path: string, title: string, body: string, extra: object = {}) {
  return {
    id, path, title, body, type: "markdown", tags: [], status: null, source: null,
    created: "2026-12-10T10:00:00Z", created_by: "user:1", created_via: null,
    updated: "2026-12-11T10:00:00Z", updated_by: "user:1", updated_via: null, fields: {}, file: null, version: "v1", ...extra,
  };
}

export const admin = { ...work, role: "admin" };

/** Who is signed in, when that is a system admin, who may hold no role anywhere. */
export const systemAdmin = (domains: unknown[]): Who => ({ domains, system_admin: true });
