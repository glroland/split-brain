/** A problem-details answer from the API. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly title: string,
    readonly detail: string | undefined,
    /** The whole body, for answers that carry more (an edit conflict). */
    readonly body: Record<string, unknown> = {},
  ) {
    super(detail ? `${title}: ${detail}` : title);
  }

  /** Overlapping edits, as opposed to any other 409. */
  get isEditConflict(): boolean {
    return this.status === 409 && this.title === "Edit Conflict";
  }

  /** The text looks like it holds a password or key, and was not saved. */
  get isSecretWarning(): boolean {
    return this.status === 409 && this.title === "Secret Warning";
  }
}

interface SecretFinding {
  kind: string;
  line: number;
}

/** What the API found, in words: "a private key (line 3), a password or key (line 7)". */
export function describeFindings(body: Record<string, unknown>): string {
  const found = Array.isArray(body.findings) ? (body.findings as SecretFinding[]) : [];
  return found.map((one) => `${one.kind} (line ${one.line})`).join(", ");
}

export interface Page<T> {
  items: T[];
  next?: string | null;
}

export interface Reply<T> {
  data: T;
  status: number;
  /** The version tag from the ETag header, without quotes. */
  version: string | undefined;
}

export interface RequestOptions {
  query?: Record<string, string | number | boolean | string[] | undefined | null>;
  body?: unknown;
  /** A file's own bytes, sent as they are instead of JSON. */
  raw?: Blob;
  /** Sent as If-Match. */
  version?: string;
  /** Sent when the person has seen the warning that the text looks like a secret. */
  confirmSecrets?: boolean;
  signal?: AbortSignal;
}

export interface Api {
  request<T>(method: string, path: string, options?: RequestOptions): Promise<Reply<T>>;
  get<T>(path: string, options?: RequestOptions): Promise<T>;
  /** A stored file's bytes. */
  blob(path: string, options?: RequestOptions): Promise<Blob>;
  /**
   * Posts JSON and reads the answer as lines of JSON, handing each to
   * `onEvent` as it arrives. Resolves when the answer ends.
   */
  stream(path: string, body: unknown, onEvent: (event: Record<string, unknown>) => void, signal?: AbortSignal): Promise<void>;
}

const root = "/api/v1";

function queryString(query: RequestOptions["query"]): string {
  const params = new URLSearchParams();
  for (const [name, value] of Object.entries(query ?? {})) {
    if (value === undefined || value === null || value === "") continue;
    for (const one of Array.isArray(value) ? value : [value]) params.append(name, String(one));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}

/**
 * The API over `fetch`, signing each call and retrying once on a 401. When the
 * API warns that a save looks like it holds a password or key (F50), `confirm`
 * asks the person, and the save is sent again only if they agree.
 */
export function createApi(
  token: (renew?: boolean) => Promise<string>,
  confirm: (message: string) => boolean = (message) => window.confirm(message),
  /** The API's address, such as `https://api.example.com`; empty for this page's own host. */
  baseUrl = "",
): Api {
  async function send(method: string, path: string, options: RequestOptions, renew: boolean) {
    const headers: Record<string, string> = { Authorization: `Bearer ${await token(renew)}` };
    if (options.raw !== undefined) headers["Content-Type"] = "application/octet-stream";
    else if (options.body !== undefined) headers["Content-Type"] = "application/json";
    if (options.version) headers["If-Match"] = `"${options.version}"`;
    if (options.confirmSecrets) headers["X-Confirm-Secrets"] = "true";
    return fetch(`${baseUrl}${root}${path}${queryString(options.query)}`, {
      method,
      headers,
      body: options.raw ?? (options.body === undefined ? undefined : JSON.stringify(options.body)),
      signal: options.signal,
    });
  }

  function problem(response: Response, body: unknown): ApiError {
    const found = (typeof body === "object" && body !== null ? body : {}) as Record<string, unknown>;
    return new ApiError(
      response.status,
      typeof found.title === "string" ? found.title : response.statusText || "Error",
      typeof found.detail === "string" ? found.detail : undefined,
      found,
    );
  }

  async function request<T>(method: string, path: string, options: RequestOptions = {}) {
    let response = await send(method, path, options, false);
    if (response.status === 401) response = await send(method, path, options, true);
    let body: unknown;
    if (response.status !== 204) {
      try {
        body = await response.json();
      } catch {
        body = undefined;
      }
    }
    if (!response.ok) {
      const failure = problem(response, body);
      if (failure.isSecretWarning && method !== "GET" && !options.confirmSecrets) {
        const message = `This looks like it contains a password or key: ${describeFindings(failure.body)}.\n\nSave it anyway?`;
        if (confirm(message)) return request<T>(method, path, { ...options, confirmSecrets: true });
        throw new ApiError(
          failure.status,
          failure.title,
          `Not saved: it looks like it contains a password or key (${describeFindings(failure.body)})`,
          failure.body,
        );
      }
      throw failure;
    }
    const etag = response.headers.get("ETag");
    return { data: body as T, status: response.status, version: etag?.replace(/^W\//, "").replace(/"/g, "") };
  }

  return {
    request,
    async get<T>(path: string, options?: RequestOptions) {
      return (await request<T>("GET", path, options)).data;
    },
    async blob(path: string, options: RequestOptions = {}) {
      let response = await send("GET", path, options, false);
      if (response.status === 401) response = await send("GET", path, options, true);
      if (!response.ok) throw problem(response, await response.json().catch(() => undefined));
      return response.blob();
    },
    async stream(path, body, onEvent, signal) {
      const options: RequestOptions = { body, signal };
      let response = await send("POST", path, options, false);
      if (response.status === 401) response = await send("POST", path, options, true);
      if (!response.ok) throw problem(response, await response.json().catch(() => undefined));
      const reader = response.body?.getReader();
      if (!reader) throw new ApiError(502, "Bad Gateway", "the answer could not be read as it arrived");
      const decoder = new TextDecoder();
      let pending = "";
      const lines = (final: boolean) => {
        const parts = pending.split("\n");
        pending = final ? "" : (parts.pop() ?? "");
        for (const line of parts) if (line.trim()) onEvent(JSON.parse(line) as Record<string, unknown>);
      };
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        pending += decoder.decode(value, { stream: true });
        lines(false);
      }
      pending += decoder.decode();
      lines(true);
    },
  };
}

/**
 * Pages are fetched with a cursor, whose parameter name differs by route
 * (`after`, `cursor` or `before`). This follows `next` to the end of the
 * pages asked for, one page per call.
 */
export async function loadPage<T>(
  api: Api,
  path: string,
  cursorParam: "after" | "cursor" | "before",
  cursor: string | undefined,
  query: RequestOptions["query"] = {},
  signal?: AbortSignal,
): Promise<{ items: T[]; next: string | undefined }> {
  const page = await api.get<Page<T>>(path, { query: { ...query, [cursorParam]: cursor }, signal });
  return { items: page.items, next: page.next ?? undefined };
}
