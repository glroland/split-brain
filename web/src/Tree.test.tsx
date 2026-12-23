// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { auth, document, stubApi, summary, work } from "./testing";

const note = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const top = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

beforeEach(() => history.replaceState(null, "", `/d/${work.id}`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const folders = (call: { path: string; query: URLSearchParams }) => {
  if (!call.path.endsWith("/folders")) return undefined;
  return call.query.get("path") === "projects"
    ? { path: "projects", folders: [], documents: [summary(note, "projects/plan.md", "plan")] }
    : { path: "", folders: ["projects"], documents: [summary(top, "top.md", "top")] };
};

const tree = () => within(screen.getByRole("tree"));
/** Waits for sign-in and the root folder to be listed. */
const ready = async () => {
  await screen.findByRole("tree");
  await tree().findByText("top");
};
const markdown = (name: string, text: string) => new File([text], name, { type: "text/markdown" });
const drop = (target: Element, files: File[]) =>
  fireEvent.drop(target, { dataTransfer: { files, types: ["Files"] } });

describe("Tree", () => {
  it("opens folders as you go", async () => {
    const calls = stubApi([work], folders);
    render(<App auth={auth} />);

    await ready();
    expect(tree().queryByText("plan")).toBeNull();
    fireEvent.click(tree().getByLabelText("Expand projects"));
    expect(await tree().findByText("plan")).toBeTruthy();
    expect(calls.some((call) => call.query.get("path") === "projects")).toBe(true);
    fireEvent.click(tree().getByText("plan"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${note}`));
    fireEvent.click(tree().getByLabelText("Collapse projects"));
    expect(tree().queryByText("plan")).toBeNull();
  });

  it("ends the top folder with a Trash Can: italic when empty, bold with a count when not", async () => {
    stubApi([work], (call) => (call.path.endsWith("/trash/count") ? { count: 0 } : undefined), folders);
    render(<App auth={auth} />);
    await ready();
    const empty = tree().getByText("Trash Can", { exact: false });
    expect(empty.closest("a")).not.toBeNull();
    expect(empty.closest(".row")!.className).toContain("empty");
    const items = Array.from(globalThis.document.querySelectorAll('[role="tree"] > li > [role="group"] > [role="treeitem"]'));
    expect(items.at(-1)!.hasAttribute("data-trash")).toBe(true);
    cleanup();

    stubApi([work], (call) => (call.path.endsWith("/trash/count") ? { count: 3 } : undefined), folders);
    render(<App auth={auth} />);
    await ready();
    const link = await tree().findByText("Trash Can (3)", { exact: false });
    expect(link.closest("a")).not.toBeNull();
    fireEvent.click(link);
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/trash`));
  });

  it("works from the keyboard", async () => {
    stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    const item = (name: string) => tree().getByText(name, { exact: false }).closest<HTMLElement>('[role="treeitem"]')!;
    item("projects").focus();
    fireEvent.keyDown(item("projects"), { key: "ArrowRight" });
    expect(await tree().findByText("plan")).toBeTruthy();
    fireEvent.keyDown(item("projects"), { key: "ArrowDown" });
    expect(globalThis.document.activeElement).toBe(item("plan"));
    fireEvent.keyDown(item("plan"), { key: "F2" });
    expect(screen.getByLabelText("Document name")).toBeTruthy();
  });

  it("adds dropped files to the folder, named after the file", async () => {
    const calls = stubApi([work], folders, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(note, "projects/new.md", "new", "")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    await ready();
    drop(tree().getByText("📁 projects"), [markdown("Meeting Notes.md", "# Hello"), new File(["bytes"], "floor plan.png", { type: "image/png" })]);
    expect(await screen.findByText("Added 2 documents.")).toBeTruthy();
    const posts = calls.filter((call) => call.method === "POST");
    expect(posts).toHaveLength(2);
    // Markdown goes as text; any other file goes as its own bytes.
    expect(posts[0]!.path).toBe(`/domains/${work.id}/documents`);
    expect(posts[0]!.body).toEqual({ path: "projects/Meeting Notes.md", title: "Meeting Notes.md", body: "# Hello" });
    expect(posts[1]!.path).toBe(`/domains/${work.id}/files`);
    expect(posts[1]!.query.get("path")).toBe("projects/floor plan.png");
    expect(posts[1]!.query.get("title")).toBe("floor plan");
    expect(posts[1]!.headers["Content-Type"]).toBe("application/octet-stream");
    expect(posts[1]!.body).toEqual({ file: "floor plan.png", size: 5 });
  });

  it("refuses markdown that is not UTF-8 text", async () => {
    const calls = stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    drop(tree().getByText("📁 projects"), [new File([new Uint8Array([0xff, 0xfe, 0x00])], "bad.md")]);
    expect(await screen.findByText("bad.md: it is not UTF-8 text")).toBeTruthy();
    expect(calls.some((call) => call.method === "POST")).toBe(false);
  });

  it("reports a file that already exists and carries on", async () => {
    stubApi([work], folders, (call) =>
      call.method === "POST"
        ? new Response(JSON.stringify({ title: "Conflict", status: 409, detail: "a document already exists at that path" }), { status: 409 })
        : undefined,
    );
    render(<App auth={auth} />);
    await ready();
    drop(screen.getByRole("tree"), [markdown("top.md", "x")]);
    expect(await screen.findByText(/top\.md: Conflict: a document already exists/)).toBeTruthy();
  });

  it("renames only the document's name, leaving its file alone", async () => {
    const calls = stubApi([work], folders, (call) =>
      call.method === "PUT" ? { ...document(top, "top.md", "Better name", ""), version: "v2", merged: false } : undefined,
    );
    render(<App auth={auth} />);
    await ready();
    fireEvent.click(screen.getByLabelText("Rename top"));
    const box = screen.getByLabelText("Document name");
    fireEvent.change(box, { target: { value: "Better name" } });
    fireEvent.submit(box);
    await waitFor(() => expect(calls.some((call) => call.method === "PUT")).toBe(true));
    const put = calls.find((call) => call.method === "PUT")!;
    expect(put.path).toBe(`/domains/${work.id}/documents/${top}`);
    expect(put.headers["If-Match"]).toBe('"v1"');
    expect(put.body).toEqual({ title: "Better name" });
    await waitFor(() => expect(screen.queryByLabelText("Document name")).toBeNull());
  });

  it("drops a rename on Escape", async () => {
    const calls = stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    fireEvent.click(screen.getByLabelText("Rename top"));
    fireEvent.keyDown(screen.getByLabelText("Document name"), { key: "Escape" });
    expect(screen.queryByLabelText("Document name")).toBeNull();
    expect(calls.some((call) => call.method === "PUT")).toBe(false);
  });

  it("offers a reader neither upload nor rename", async () => {
    stubApi([{ ...work, role: "read" }], folders);
    render(<App auth={auth} />);
    await ready();
    expect(screen.queryByLabelText("Rename top")).toBeNull();
    expect(tree().getByText("top").closest(".row")!.getAttribute("draggable")).toBeNull();
  });
});

describe("dragging a document to another folder", () => {
  const docPath = `/domains/${work.id}/documents/${top}`;
  const setup = (title: string) =>
    stubApi(
      [work],
      folders,
      (call) => (call.path === docPath && call.method === "GET" ? document(top, "top.md", title, "body") : undefined),
      (call) =>
        call.path === `${docPath}/move`
          ? { ...document(top, "projects/top.md", title, ""), version: "v2", links_rewritten: 2 }
          : undefined,
    );
  const drag = (from: string, onto: string) => {
    const dataTransfer = { types: ["application/x-split-brain-document"], setData: () => {} };
    const source = tree().getByText(from).closest(".row")!;
    const target = tree().getByText(onto).closest(".row")!;
    fireEvent.dragStart(source, { dataTransfer });
    fireEvent.dragOver(target, { dataTransfer });
    fireEvent.drop(target, { dataTransfer });
    fireEvent.dragEnd(source, { dataTransfer });
  };

  const answer = (name: "Move" | "Cancel") =>
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name }));

  it("asks, then moves it there with its current version, and says what happened", async () => {
    const calls = setup("Project note");
    render(<App auth={auth} />);
    await ready();
    drag("top", "📁 projects");
    expect(screen.getByRole("dialog").textContent).toContain("Move “top” to projects?");
    expect(calls.some((call) => call.path.endsWith("/move"))).toBe(false);
    answer("Move");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(await screen.findByText("Project note: Moved. 2 links rewritten.")).toBeTruthy();
    const move = calls.find((call) => call.path.endsWith("/move"))!;
    expect(move.body).toEqual({ path: "projects/top.md" });
    expect(move.headers["If-Match"]).toBe('"v1"');
    // A renamed document keeps its name.
    expect(calls.some((call) => call.method === "PUT")).toBe(false);
  });

  it("leaves it where it was when the move is cancelled", async () => {
    const calls = setup("top.md");
    render(<App auth={auth} />);
    await ready();
    drag("top", "📁 projects");
    answer("Cancel");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(calls.some((call) => call.path.endsWith("/move"))).toBe(false);
  });

  it("does nothing when let go on its own folder", async () => {
    const calls = setup("top.md");
    render(<App auth={auth} />);
    await ready();
    drag("top", "/");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(calls.some((call) => call.path.endsWith("/move"))).toBe(false);
  });
});

describe("a moved document's name", () => {
  const docPath = `/domains/${work.id}/documents/${top}`;
  const setup = (title: string) => {
    const calls = stubApi(
      [work],
      folders,
      (call) => (call.path === docPath && call.method === "GET" ? document(top, "top.md", title, "body") : undefined),
      (call) =>
        call.path === `${docPath}/move`
          ? { ...document(top, "moved.md", title, ""), version: "v2", links_rewritten: 0 }
          : undefined,
      (call) => (call.method === "PUT" ? { ...document(top, "moved.md", "moved", ""), version: "v3", merged: false } : undefined),
    );
    return calls;
  };
  const move = async () => {
    render(<App auth={auth} />);
    await ready();
    fireEvent.contextMenu(tree().getByText("top"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Move…" }));
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.change(dialog.getByLabelText("File name"), { target: { value: "moved.md" } });
    fireEvent.click(dialog.getByRole("button", { name: "Move" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  };

  it("follows the file when it matched the file", async () => {
    const calls = setup("top.md");
    await move();
    const put = calls.find((call) => call.method === "PUT")!;
    expect(put.body).toEqual({ title: "moved.md" });
    expect(put.headers["If-Match"]).toBe('"v2"');
  });

  it("stays as it was renamed", async () => {
    const calls = setup("Project note");
    await move();
    expect(calls.some((call) => call.method === "PUT")).toBe(false);
  });
});
