// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, stubApi, summary, work } from "../testing";

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const docUrl = `/domains/${work.id}/documents/${id}`;
const file = (type: string, path: string, body: string, media_type: string, size = 12) =>
  document(id, path, path.split("/").pop()!.replace(/\.[^.]+$/, ""), body, { type, file: { media_type, size, sha256: "abc" } });

beforeEach(() => {
  history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
  URL.createObjectURL = vi.fn(() => "blob:made");
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const open = (doc: object, ...more: Parameters<typeof stubApi>[1][]) =>
  stubApi([work], (call) => (call.path === docUrl && call.method === "GET" ? doc : undefined), ...more);

describe("a document that is not markdown", () => {
  it("shows a text file as text, with an edit link", async () => {
    open(file("text", "a/notes.txt", "plain <b>words</b>", "text/plain"));
    render(<App auth={auth} />);
    expect((await screen.findByLabelText("File text")).textContent).toBe("plain <b>words</b>");
    expect(screen.getByText("Edit").getAttribute("href")).toBe(`/d/${work.id}/edit/${id}`);
    // Only markdown has backlinks.
    expect(screen.queryByText("Linked from")).toBeNull();
  });

  it("lays JSON out for reading, and leaves the stored text alone", async () => {
    open(file("json", "a/data.json", '{"a":[1,2]}', "application/json"));
    render(<App auth={auth} />);
    expect((await screen.findByLabelText("File text")).textContent).toBe('{\n  "a": [\n    1,\n    2\n  ]\n}');
  });

  it("shows CSV as a table", async () => {
    open(file("csv", "a/t.csv", 'name,note\nAda,"likes, commas"\n', "text/csv"));
    render(<App auth={auth} />);
    expect(await screen.findByRole("columnheader", { name: "note" })).toBeTruthy();
    expect(screen.getByRole("cell", { name: "likes, commas" })).toBeTruthy();
  });

  it("shows an image from the stored bytes, fetched with the sign-in", async () => {
    const calls = open(file("image", "a/pic.png", "", "image/png"), (call) =>
      call.path === `${docUrl}/content` ? new Response(new Uint8Array([1, 2, 3]), { headers: { "Content-Type": "image/png" } }) : undefined,
    );
    render(<App auth={auth} />);
    const picture = await screen.findByRole("img", { name: "pic" });
    expect(picture.getAttribute("src")).toBe("blob:made");
    expect(calls.some((call) => call.path === `${docUrl}/content`)).toBe(true);
    // An image is not edited as text.
    expect(screen.queryByText("Edit")).toBeNull();
    expect(screen.getByText(/image\/png · 12 bytes/)).toBeTruthy();
  });

  it("offers a download for a file with no preview, and no editor", async () => {
    open(file("file", "a/data.xyz", "", "application/octet-stream"));
    render(<App auth={auth} />);
    expect(await screen.findByText("This type of file has no preview.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Download" })).toBeTruthy();
    expect(screen.queryByText("Edit")).toBeNull();
  });

  it("replaces a file with the version it read", async () => {
    const doc = file("file", "a/data.xyz", "", "application/octet-stream");
    const calls = open(doc, (call) =>
      call.path === `${docUrl}/content` && call.method === "PUT" ? { ...doc, version: "v2", merged: false } : undefined,
    );
    render(<App auth={auth} />);
    const input = await screen.findByLabelText("Replacement file");
    fireEvent.change(input, { target: { files: [new File(["new"], "other.xyz")] } });
    await waitFor(() => expect(calls.some((call) => call.method === "PUT")).toBe(true));
    const put = calls.find((call) => call.method === "PUT")!;
    expect(put.headers["If-Match"]).toBe('"v1"');
    expect(put.body).toEqual({ file: "other.xyz", size: 3 });
  });

  it("gives a reader no way to change it", async () => {
    stubApi([{ ...work, role: "read" }], (call) =>
      call.path === docUrl && call.method === "GET" ? file("file", "a/data.xyz", "", "application/octet-stream") : undefined,
    );
    render(<App auth={auth} />);
    await screen.findByText("This type of file has no preview.");
    expect(screen.queryByLabelText("Replacement file")).toBeNull();
    expect(screen.getByRole("button", { name: "Download" })).toBeTruthy();
  });
});

describe("Browse and New document", () => {
  const browse = (...handlers: Parameters<typeof stubApi>[1][]) =>
    stubApi([work], (call) => {
      if (!call.path.endsWith("/folders")) return undefined;
      return {
        path: "",
        folders: [],
        documents: [summary("n", "n.md", "n"), { ...summary("p", "pic.png", "pic"), type: "image" }],
      };
    }, ...handlers);

  it("labels documents that are not markdown with their type", async () => {
    history.replaceState(null, "", `/d/${work.id}/browse`);
    browse();
    render(<App auth={auth} />);
    expect((await screen.findAllByText("image")).length).toBeGreaterThan(0);
  });

  it("starts only text documents empty", async () => {
    history.replaceState(null, "", `/d/${work.id}/browse`);
    browse();
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByRole("button", { name: "New document" }));
    const dialog = within(await screen.findByRole("dialog"));
    const name = dialog.getByLabelText("File name");
    const create = dialog.getByRole("button", { name: "Create" }) as HTMLButtonElement;
    for (const [text, allowed] of [["a.md", true], ["a.txt", true], ["conf.yaml", true], ["d.json", true], ["t.csv", true], ["p.png", false], ["x.pdf", false], ["noext", false], [".md", false]] as const) {
      fireEvent.change(name, { target: { value: text } });
      expect(create.disabled, text).toBe(!allowed);
    }
  });
});
