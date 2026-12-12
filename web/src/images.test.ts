// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { type Api, ApiError } from "./api";
import { addImages, createImageLoader, imageName, loaderFor } from "./images";

afterEach(() => vi.unstubAllGlobals());

const png = (name: string, type = "image/png") => new File([new Uint8Array([1, 2, 3])], name, { type });

describe("imageName", () => {
  it("keeps a name and gives a screenshot a time", () => {
    const now = new Date(2026, 11, 12, 9, 5, 7);
    expect(imageName(png("plan.png"), now)).toBe("plan.png");
    expect(imageName(png("image.png"), now)).toBe("pasted-20261212-090507.png");
    expect(imageName(png("", "image/jpeg"), now)).toBe("pasted-20261212-090507.jpg");
    expect(imageName(png("image.svg", "image/svg+xml"), now)).toBe("pasted-20261212-090507.svg");
  });
});

function fakeApi(taken: string[] = []) {
  const posted: string[] = [];
  const api = {
    request: vi.fn(async (_method: string, _path: string, options: { query?: { path?: string } }) => {
      const path = options.query?.path ?? "";
      if (taken.includes(path)) throw new ApiError(409, "Conflict", "a document is already at that path");
      posted.push(path);
      return { data: {}, status: 201, version: "v" };
    }),
  } as unknown as Api;
  return { api, posted };
}

describe("addImages", () => {
  it("stores each image beside the page and links it relatively", async () => {
    const { api, posted } = fakeApi();
    const done = await addImages(api, "d", "notes/house.md", [png("The Plan_v2.png"), png("b.png")]);
    expect(posted).toEqual(["notes/The Plan_v2.png", "notes/b.png"]);
    expect(done.markdown).toBe("![The Plan v2](The%20Plan_v2.png)\n\n![b](b.png)");
    expect(done.failed).toEqual([]);
  });

  it("never replaces an image that is already there", async () => {
    const { api, posted } = fakeApi(["plan.png", "plan-2.png"]);
    const done = await addImages(api, "d", "a.md", [png("plan.png")]);
    expect(posted).toEqual(["plan-3.png"]);
    expect(done.markdown).toBe("![plan](plan-3.png)");
  });

  it("links from a page in another folder, escapes the alt text and reports what failed", async () => {
    const api = {
      request: vi.fn(async (_m: string, _p: string, options: { query?: { path?: string } }) => {
        if (options.query?.path?.endsWith("bad.png")) throw new ApiError(403, "Forbidden", undefined);
        return { data: {}, status: 201, version: "v" };
      }),
    } as unknown as Api;
    const done = await addImages(api, "d", "x/y/page.md", [png("a[1].png"), png("bad.png")]);
    expect(done.markdown).toBe("![a\\[1\\]](a%5B1%5D.png)");
    expect(done.failed).toEqual([{ name: "bad.png", reason: "Forbidden" }]);
    const huge = new File([new Uint8Array(1)], "big.png", { type: "image/png" });
    Object.defineProperty(huge, "size", { value: 26 * 1024 * 1024 });
    expect((await addImages(api, "d", "a.md", [huge])).failed[0]?.reason).toContain("25 MB");
  });

  it("forgets what it knew of the path so the new image shows", async () => {
    const { api } = fakeApi();
    const forget = vi.fn();
    await addImages(api, "d", "a.md", [png("p.png")], { load: vi.fn(), forget, dispose: vi.fn() });
    expect(forget).toHaveBeenCalledWith("p.png");
  });
});

describe("createImageLoader", () => {
  function api(items: object[], blob: Blob | Error) {
    const get = vi.fn(async () => ({ items }));
    const fetchBlob = vi.fn(async () => {
      if (blob instanceof Error) throw blob;
      return blob;
    });
    return { api: { get, blob: fetchBlob } as unknown as Api, get, fetchBlob };
  }

  it("fetches an image once, with the token, and shows it from a temporary address", async () => {
    const create = vi.fn(() => "blob:one");
    vi.stubGlobal("URL", { createObjectURL: create, revokeObjectURL: vi.fn() });
    const fake = api([{ id: "i1", path: "a/p.png", type: "image" }], new Blob(["x"], { type: "image/png" }));
    const loader = createImageLoader(fake.api, "d");
    expect(await loader.load("a/p.png")).toBe("blob:one");
    expect(await loader.load("a/p.png")).toBe("blob:one");
    expect(fake.get).toHaveBeenCalledTimes(1);
    expect(fake.get).toHaveBeenCalledWith("/domains/d/documents", { query: { prefix: "a/p.png", limit: 5 } });
    expect(fake.fetchBlob).toHaveBeenCalledWith("/domains/d/documents/i1/content");
  });

  it("answers null for what is not an image there, and does not throw", async () => {
    vi.stubGlobal("URL", { createObjectURL: vi.fn(() => "blob:x"), revokeObjectURL: vi.fn() });
    const other = createImageLoader(api([{ id: "i", path: "a.png", type: "pdf" }], new Blob([""])).api, "d");
    expect(await other.load("a.png")).toBeNull();
    const missing = createImageLoader(api([], new Blob([""])).api, "d");
    expect(await missing.load("a.png")).toBeNull();
    const notAnImage = createImageLoader(api([{ id: "i", path: "a.png", type: "image" }], new Blob(["<html>"], { type: "text/html" })).api, "d");
    expect(await notAnImage.load("a.png")).toBeNull();
    const failing = createImageLoader(api([{ id: "i", path: "a.png", type: "image" }], new Error("down")).api, "d");
    expect(await failing.load("a.png")).toBeNull();
  });

  it("lets go of its addresses when told", async () => {
    const revoke = vi.fn();
    vi.stubGlobal("URL", { createObjectURL: () => "blob:one", revokeObjectURL: revoke });
    const loader = createImageLoader(api([{ id: "i", path: "p.png", type: "image" }], new Blob(["x"], { type: "image/png" })).api, "d");
    await loader.load("p.png");
    loader.dispose();
    await Promise.resolve();
    await Promise.resolve();
    expect(revoke).toHaveBeenCalledWith("blob:one");
  });

  it("resolves a markdown target from the page before loading", async () => {
    const load = vi.fn(async () => "blob:y");
    const loadFrom = loaderFor({ load, forget: vi.fn(), dispose: vi.fn() }, "notes/a.md");
    expect(await loadFrom("../img/p%20q.png")).toBe("blob:y");
    expect(load).toHaveBeenCalledWith("img/p q.png");
    expect(await loadFrom("https://x.example/p.png")).toBeNull();
    expect(load).toHaveBeenCalledTimes(1);
  });
});
