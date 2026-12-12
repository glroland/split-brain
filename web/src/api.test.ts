import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, createApi, loadPage } from "./api";

afterEach(() => vi.unstubAllGlobals());

function stub(...answers: Response[]) {
  const fetch = vi.fn(async () => answers.shift() ?? new Response("", { status: 500 }));
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

const problem = (status: number, body: object) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/problem+json" } });

describe("api", () => {
  it("sends the token, query, body and version tag, and reads the ETag", async () => {
    const fetch = stub(new Response('{"ok":true}', { headers: { ETag: '"abc"' } }));
    const api = createApi(async () => "t");
    const reply = await api.request("PUT", "/x", { query: { tag: ["a", "b"], q: "", n: 2 }, body: { a: 1 }, version: "abc" });
    expect(reply.version).toBe("abc");
    const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/api/v1/x?tag=a&tag=b&n=2");
    expect(init.headers).toMatchObject({ Authorization: "Bearer t", "If-Match": '"abc"', "Content-Type": "application/json" });
    expect(init.body).toBe('{"a":1}');
  });

  it("retries once with a renewed token after a 401", async () => {
    const fetch = stub(problem(401, { title: "Unauthorized", status: 401 }), Response.json({ ok: 1 }));
    const token = vi.fn(async (renew?: boolean) => (renew ? "new" : "old"));
    expect(await createApi(token).get("/me")).toEqual({ ok: 1 });
    expect(token.mock.calls.map(([renew]) => renew)).toEqual([false, true]);
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("does not retry a second 401", async () => {
    const fetch = stub(problem(401, { title: "Unauthorized" }), problem(401, { title: "Unauthorized" }));
    await expect(createApi(async () => "t").get("/me")).rejects.toMatchObject({ status: 401 });
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  it("turns problem details into an ApiError, keeping an edit conflict's versions", async () => {
    stub(problem(409, { title: "Edit Conflict", status: 409, detail: "overlap", current: { version: "v2" } }));
    const error = await createApi(async () => "t").get("/d").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    const conflict = error as ApiError;
    expect(conflict.isEditConflict).toBe(true);
    expect(conflict.body.current).toEqual({ version: "v2" });
  });

  it("tells an edit conflict from another 409", async () => {
    stub(problem(409, { title: "Conflict", status: 409, detail: "the domain is archived" }));
    const error = (await createApi(async () => "t").get("/d").catch((e: unknown) => e)) as ApiError;
    expect(error.isEditConflict).toBe(false);
    expect(error.message).toBe("Conflict: the domain is archived");
  });

  it("asks before saving what looks like a secret, and sends the confirmation only if told to", async () => {
    const warning = () =>
      problem(409, { title: "Secret Warning", status: 409, findings: [{ kind: "private key", line: 3 }] });
    const fetch = stub(warning(), Response.json({ id: "x" }, { status: 201 }));
    const ask = vi.fn((_message: string) => true);
    const reply = await createApi(async () => "t", ask).request("POST", "/d", { body: { a: 1 } });
    expect(reply.status).toBe(201);
    expect(ask.mock.calls[0]?.[0]).toContain("private key (line 3)");
    const [, retried] = fetch.mock.calls[1] as unknown as [string, RequestInit];
    expect(retried.headers).toMatchObject({ "X-Confirm-Secrets": "true" });
    expect((fetch.mock.calls[0] as unknown as [string, RequestInit])[1].headers).not.toHaveProperty("X-Confirm-Secrets");

    const declined = stub(warning());
    const error = (await createApi(async () => "t", () => false)
      .request("POST", "/d", { body: {} })
      .catch((e: unknown) => e)) as ApiError;
    expect(error.isSecretWarning).toBe(true);
    expect(error.message).toContain("Not saved");
    expect(declined).toHaveBeenCalledTimes(1);
  });

  it("copes with 204 and with a failure that is not JSON", async () => {
    stub(new Response(null, { status: 204 }), new Response("<html>", { status: 502 }));
    const api = createApi(async () => "t");
    expect((await api.request("DELETE", "/x")).status).toBe(204);
    await expect(api.get("/x")).rejects.toMatchObject({ status: 502 });
  });

  it("loads a page with the cursor parameter the route uses", async () => {
    const fetch = stub(Response.json({ items: [1, 2], next: "c2" }), Response.json({ items: [3] }));
    const api = createApi(async () => "t");
    expect(await loadPage(api, "/p", "after", undefined, { limit: 2 })).toEqual({ items: [1, 2], next: "c2" });
    expect(await loadPage(api, "/p", "after", "c2", { limit: 2 })).toEqual({ items: [3], next: undefined });
    expect((fetch.mock.calls[1] as unknown as [string])[0]).toBe("/api/v1/p?limit=2&after=c2");
  });
});

describe("an API on its own host", () => {
  it("sends calls to that host", async () => {
    const fetch = vi.fn(async () => new Response("{}"));
    vi.stubGlobal("fetch", fetch);
    await createApi(async () => "t", undefined, "https://api.example.com").get("/me");
    expect((fetch.mock.calls[0] as unknown as [string])[0]).toBe("https://api.example.com/api/v1/me");
  });
});
