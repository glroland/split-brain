// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useImperativeHandle, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, stubApi, summary, work } from "../testing";
import { autosave } from "./Edit";

// CodeMirror needs a real layout engine; a textarea stands in for it here.
vi.mock("../Editor", () => ({
  Editor: ({ ref, initialValue, onChange, onSave, findLinks, language, addImages }: any) => {
    const [text, setText] = useState(initialValue);
    useImperativeHandle(ref, () => ({ setValue: setText, formatJson: () => (text.includes("bad") ? { error: "Unexpected token" } : (setText("{\n  \"a\": 1\n}\n"), onChange("{\n  \"a\": 1\n}\n"), undefined)), format: (command: string) => setText(`${command}!`), insertImages: async (files: File[]) => { const added = await addImages(files); setText((now: string) => `${now}\n${added}`); } }));
    return (
      <>
        <textarea aria-label="Document text" data-language={language} value={text} onChange={(e) => (setText(e.target.value), onChange(e.target.value))} />
        <button type="button" onClick={onSave}>ctrl-s</button>
        <button type="button" onClick={async () => setText(JSON.stringify(await findLinks("oth")))}>find</button>
      </>
    );
  },
}));

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const docPath = `/domains/${work.id}/documents/${id}`;
const original = document(id, "a/note.md", "A note", "line one\nline two", { version: "v1" });

beforeEach(() => {
  history.replaceState(null, "", `/d/${work.id}/edit/${id}`);
  autosave.ms = 10;
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const type = (text: string) => fireEvent.change(screen.getByLabelText("Document text"), { target: { value: text } });

describe("Edit", () => {
  it("autosaves after a pause, with the version tag it read", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path === docPath && call.method === "GET") return original;
      if (call.path === docPath && call.method === "PUT") return { ...original, body: "changed", version: "v2", merged: false };
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("changed");
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Saved"));
    const put = calls.find((call) => call.method === "PUT")!;
    expect(put.headers["If-Match"]).toBe('"v1"');
    expect(put.body).toEqual({ body: "changed" });
    // The next save is based on the version the first one returned.
    type("changed again");
    await waitFor(() => expect(calls.filter((c) => c.method === "PUT")).toHaveLength(2));
    expect(calls.filter((c) => c.method === "PUT")[1]!.headers["If-Match"]).toBe('"v2"');
  });

  it("stores images chosen with the toolbar beside the page and adds the markdown for them", async () => {
    const calls = stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) return original;
      if (call.method === "POST" && call.path === `/domains/${work.id}/files`) {
        return Response.json(document("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", call.query.get("path")!, "plan", "", { type: "image" }), { status: 201 });
      }
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    // The visual view's image button is in the editor's own toolbar; the raw view's is here.
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    const pick = screen.getByLabelText("Choose images");
    fireEvent.change(pick, { target: { files: [new File([new Uint8Array([1, 2])], "Floor plan.png", { type: "image/png" })] } });
    await waitFor(() => expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toContain("![Floor plan](Floor%20plan.png)"));
    const post = calls.find((call) => call.method === "POST")!;
    // Beside the page, which is in folder a/.
    expect(post.query.get("path")).toBe("a/Floor plan.png");
    expect(post.body).toMatchObject({ size: 2 });
  });

  it("shows a live preview", async () => {
    stubApi([work], (call) => (call.method === "GET" && call.path === docPath ? original : undefined));
    autosave.ms = 100000;
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    // Visual mode is one pane; the side preview belongs to raw mode.
    expect(screen.queryByLabelText("Preview")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    type("# Heading\n\n**bold**");
    expect(await screen.findByRole("heading", { name: "Heading" })).toBeTruthy();
    expect(screen.getByRole("status").textContent).toBe("Unsaved changes");
  });

  it("sends toolbar buttons to the editor", async () => {
    stubApi([work], (call) => (call.method === "GET" && call.path === docPath ? original : undefined));
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    // The visual view has its own toolbar; these buttons are the raw view's.
    expect(screen.queryByRole("button", { name: "Bold" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    fireEvent.click(screen.getByRole("button", { name: "Bold" }));
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("bold!");
  });

  it("switches between visual and raw without losing the text", async () => {
    stubApi([work], (call) => (call.method === "GET" && call.path === docPath ? original : undefined));
    autosave.ms = 100000;
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    expect(screen.getByRole("button", { name: "Visual" }).getAttribute("aria-pressed")).toBe("true");
    type("kept");
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    expect(screen.getByRole("button", { name: "Raw" }).getAttribute("aria-pressed")).toBe("true");
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("kept");
    fireEvent.click(screen.getByRole("button", { name: "Visual" }));
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("kept");
  });

  it("puts merged text into the editor when nothing was typed since", async () => {
    stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) return original;
      if (call.method === "PUT") return { ...original, body: "mine\ntheirs", version: "v3", updated_by: "user:1", merged: true };
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("mine");
    // The saver is "you" on a merged save, so the notice must not name an author.
    const notice = await screen.findByText(/Merged with newer changes/);
    expect(notice.textContent).not.toMatch(/by you|by user/);
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("mine\ntheirs");
  });

  it("treats a merge as a conflict when typing continued meanwhile", async () => {
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) return original;
      if (call.method === "PUT") return undefined;
    });
    const real = globalThis.fetch;
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (init?.method === "PUT") {
        await held;
        return Response.json({ ...original, body: "mine\ntheirs", version: "v3", updated_by: "user:1", merged: true });
      }
      return real(url, init);
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("mine");
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Saving…"));
    type("mine and more");
    release();
    const conflict = await screen.findByRole("region", { name: "Conflict" });
    expect(conflict.textContent).toContain("mine and more");
    expect(conflict.textContent).toContain("mine\ntheirs");
  });

  it("drops the merge notice when a conflict opens, and shortens the author's ID", async () => {
    let puts = 0;
    stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) {
        return puts < 2 ? original : { ...original, body: "their text", version: "v9", updated_by: "user:0123456789abcdef" };
      }
      if (call.method === "PUT") {
        puts++;
        if (puts === 1) return { ...original, body: "mine\ntheirs", version: "v3", updated_by: "user:1", merged: true };
        return new Response(JSON.stringify({ title: "Edit Conflict", status: 409 }), { status: 409 });
      }
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("mine");
    await screen.findByText(/Merged with newer changes/);
    type("mine and more");
    const conflict = await screen.findByRole("region", { name: "Conflict" });
    expect(screen.queryByText(/Merged with newer changes/)).toBeNull();
    expect(conflict.textContent).toContain("user 01234567…");
    expect(conflict.textContent).not.toContain("0123456789abcdef");
  });

  it("keeps your text on an edit conflict, then saves it on top when you choose", async () => {
    let puts = 0;
    const calls = stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) {
        return puts === 0 ? original : { ...original, body: "their text", version: "v9", updated_by: "agent:bot" };
      }
      if (call.method === "PUT") {
        puts++;
        if (puts === 1) {
          return new Response(JSON.stringify({ title: "Edit Conflict", status: 409, detail: "overlap" }), { status: 409 });
        }
        return { ...original, body: "my text", version: "v10", merged: false };
      }
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("my text");
    const conflict = await screen.findByRole("region", { name: "Conflict" });
    expect(conflict.textContent).toContain("my text");
    expect(conflict.textContent).toContain("their text");
    expect(puts).toBe(1); // autosave stops while the conflict is open
    fireEvent.click(screen.getByText("Keep mine"));
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Saved"));
    const second = calls.filter((c) => c.method === "PUT")[1]!;
    expect(second.headers["If-Match"]).toBe('"v9"');
    expect(second.body).toEqual({ body: "my text" });
  });

  it("takes the newer version when asked", async () => {
    let puts = 0;
    stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) {
        return puts === 0 ? original : { ...original, body: "their text", version: "v9" };
      }
      if (call.method === "PUT") {
        puts++;
        return new Response(JSON.stringify({ title: "Edit Conflict", status: 409 }), { status: 409 });
      }
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("my text");
    await screen.findByRole("region", { name: "Conflict" });
    fireEvent.click(screen.getByText("Take the newer version"));
    await waitFor(() => expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("their text"));
    expect(puts).toBe(1);
  });

  it("reports another failure and keeps the text", async () => {
    stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) return original;
      if (call.method === "PUT") return new Response(JSON.stringify({ title: "Conflict", status: 409, detail: "the domain is archived" }), { status: 409 });
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    type("mine");
    expect((await screen.findByRole("alert")).textContent).toContain("the domain is archived");
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("mine");
    expect(screen.queryByRole("region", { name: "Conflict" })).toBeNull();
  });

  it("lists the domain's documents for [[ links, leaving out this one", async () => {
    stubApi([work], (call) => {
      if (call.method === "GET" && call.path === docPath) return original;
      if (call.path.endsWith("/documents")) {
        return { items: [summary(id, "a/note.md", "A note"), summary("b", "b/other.md", "Other thing"), summary("c", "c.md", "Unrelated")] };
      }
    });
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    fireEvent.click(screen.getByText("find"));
    await waitFor(() => expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toContain("Other thing"));
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).not.toContain("Unrelated");
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).not.toContain("A note");
  });

  it("does not let a reader edit", async () => {
    stubApi([{ ...work, role: "read" }], (call) => (call.method === "GET" && call.path === docPath ? original : undefined));
    render(<App auth={auth} />);
    expect(await screen.findByText(/can read this domain but not change it/)).toBeTruthy();
  });

  it("uses the markdown editor only for markdown", async () => {
    const yaml = document(id, "a/app.yaml", "app", "name: widget\n", { type: "yaml", version: "v1" });
    const calls = stubApi([work], (call) => {
      if (call.path === docPath && call.method === "GET") return yaml;
      if (call.path === docPath && call.method === "PUT") return { ...yaml, body: "name: gadget\n", version: "v2", merged: false };
    });
    render(<App auth={auth} />);
    const box = await screen.findByLabelText("Document text");
    expect(box.getAttribute("data-language")).toBe("yaml");
    // No visual view, formatting toolbar or preview.
    expect(screen.queryByText("Visual")).toBeNull();
    expect(screen.queryByText("Raw")).toBeNull();
    expect(screen.queryByLabelText("Formatting")).toBeNull();
    expect(screen.queryByLabelText("Preview")).toBeNull();
    type("name: gadget\n");
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Saved"));
    expect(calls.find((call) => call.method === "PUT")!.body).toEqual({ body: "name: gadget\n" });
  });

  it("offers Format for JSON only, and says why when the text is not JSON", async () => {
    const data = document(id, "a/x.json", "x", '{"a":1}', { type: "json", version: "v1" });
    stubApi([work], (call) => (call.path === docPath && call.method === "GET" ? data : call.method === "PUT" ? { ...data, version: "v2", merged: false } : undefined));
    render(<App auth={auth} />);
    const box = (await screen.findByLabelText("Document text")) as HTMLTextAreaElement;
    expect(box.getAttribute("data-language")).toBe("json");
    fireEvent.click(screen.getByRole("button", { name: "Format" }));
    expect(box.value).toBe('{\n  "a": 1\n}\n');
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.change(box, { target: { value: "bad" } });
    fireEvent.click(screen.getByRole("button", { name: "Format" }));
    expect((await screen.findByRole("alert")).textContent).toBe("Not formatted: Unexpected token");
  });

  it("edits CSV as a table by default, saving the changed cell, and shows the raw text on request", async () => {
    const data = document(id, "a/t.csv", "t", "name,qty\nbolt,4\n", { type: "csv", version: "v1" });
    const calls = stubApi([work], (call) =>
      call.path === docPath && call.method === "GET" ? data : call.method === "PUT" ? { ...data, body: "name,qty\nbolt,5\n", version: "v2", merged: false } : undefined,
    );
    render(<App auth={auth} />);
    const qty = (await screen.findByLabelText("Row 2, column 2")) as HTMLInputElement;
    expect(screen.queryByLabelText("Document text")).toBeNull();
    fireEvent.change(qty, { target: { value: "5" } });
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("Saved"));
    expect(calls.find((call) => call.method === "PUT")!.body).toEqual({ body: "name,qty\nbolt,5\n" });
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    expect((screen.getByLabelText("Document text") as HTMLTextAreaElement).value).toBe("name,qty\nbolt,5\n");
    expect(screen.queryByLabelText("Row 2, column 2")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    expect((screen.getByLabelText("Row 2, column 2") as HTMLInputElement).value).toBe("5");
  });

  it("has no Format button for YAML", async () => {
    const data = document(id, "a/x.yaml", "x", "a: 1\n", { type: "yaml", version: "v1" });
    stubApi([work], (call) => (call.path === docPath && call.method === "GET" ? data : undefined));
    render(<App auth={auth} />);
    await screen.findByLabelText("Document text");
    expect(screen.queryByRole("button", { name: "Format" })).toBeNull();
  });

  it("does not open a file that is not text in an editor", async () => {
    const picture = document(id, "a/pic.png", "pic", "", { type: "image", file: { media_type: "image/png", size: 5, sha256: "x" } });
    stubApi([work], (call) => (call.path === docPath && call.method === "GET" ? picture : undefined));
    render(<App auth={auth} />);
    expect(await screen.findByText(/This file cannot be edited here/)).toBeTruthy();
    expect(screen.queryByLabelText("Document text")).toBeNull();
  });
});
