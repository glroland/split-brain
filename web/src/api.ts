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
  /** Sent as If-Match. */
  version?: string;
  signal?: AbortSignal;
}

export interface Api {
  request<T>(method: string, path: string, options?: RequestOptions): Promise<Reply<T>>;
  get<T>(path: string, options?: RequestOptions): Promise<T>;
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

/** The API over `fetch`, signing each call and retrying once on a 401. */
export function createApi(token: (renew?: boolean) => Promise<string>): Api {
  async function send(method: string, path: string, options: RequestOptions, renew: boolean) {
    const headers: Record<string, string> = { Authorization: `Bearer ${await token(renew)}` };
    if (options.body !== undefined) headers["Content-Type"] = "application/json";
    if (options.version) headers["If-Match"] = `"${options.version}"`;
    return fetch(`${root}${path}${queryString(options.query)}`, {
      method,
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: options.signal,
    });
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
      const problem = (typeof body === "object" && body !== null ? body : {}) as Record<string, unknown>;
      throw new ApiError(
        response.status,
        typeof problem.title === "string" ? problem.title : response.statusText || "Error",
        typeof problem.detail === "string" ? problem.detail : undefined,
        problem,
      );
    }
    const etag = response.headers.get("ETag");
    return { data: body as T, status: response.status, version: etag?.replace(/^W\//, "").replace(/"/g, "") };
  }

  return {
    request,
    async get<T>(path: string, options?: RequestOptions) {
      return (await request<T>("GET", path, options)).data;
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
