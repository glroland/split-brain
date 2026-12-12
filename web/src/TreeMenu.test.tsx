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
  if (!call.path.endsWith("/folders") || call.query.get("path") === undefined) return undefined;
  return call.query.get("path") === "projects"
    ? { path: "projects", folders: [], documents: [summary(note, "projects/plan.md", "plan")] }
    : { path: "", folders: ["projects"], documents: [summary(top, "top.md", "top")] };
};

const tree = () => within(screen.getByRole("tree"));
const ready = async () => {
  await screen.findByRole("tree");
  await tree().findByText("top");
};
const menu = () => within(screen.getByRole("menu"));
const rightClick = (element: Element) => fireEvent.contextMenu(element);
const names = () => within(screen.getByRole("menu")).getAllByRole("menuitem").map((item) => item.textContent);

describe("the tree's right-click menu", () => {
  it("offers a document its actions", async () => {
    stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("top"));
    expect(names()).toEqual(["View", "Edit", "History", "Rename", "Move…", "Copy path", "Move to trash…", "Properties"]);
    fireEvent.click(menu().getByText("History"));
    expect(location.pathname).toBe(`/d/${work.id}/history/${top}`);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("offers a folder its actions, and the top folder fewer", async () => {
    stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("📁 projects"));
    expect(names()).toEqual(["Open", "New document…", "New folder…", "Add files…", "Expand", "Copy path", "Move to trash…", "Properties"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    rightClick(tree().getByText("Work"));
    expect(names()).not.toContain("Move to trash…");
    expect(names()).not.toContain("Copy path");
  });

  it("gives a reader only the actions that change nothing", async () => {
    stubApi([{ ...work, role: "read" }], folders);
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("top"));
    expect(names()).toEqual(["View", "History", "Copy path", "Properties"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    rightClick(tree().getByText("📁 projects"));
    expect(names()).toEqual(["Open", "Expand", "Copy path", "Properties"]);
  });

  it("opens from the keyboard and the actions button", async () => {
    stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    const item = tree().getByText("top").closest<HTMLElement>('[role="treeitem"]')!;
    item.focus();
    fireEvent.keyDown(item, { key: "ContextMenu" });
    expect(screen.getByRole("menu")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    fireEvent.click(tree().getByLabelText("Actions for projects"));
    expect(names()).toContain("New folder…");
  });

  it("moves a document to the trash after asking", async () => {
    const docPath = `/domains/${work.id}/documents/${top}`;
    const calls = stubApi([work], folders, (call) => (call.path === docPath && call.method === "GET" ? new Response(JSON.stringify(document(top, "top.md", "top", "")), { headers: { ETag: '"v7"' } }) : undefined), (call) =>
      call.method === "DELETE" ? new Response(null, { status: 204 }) : undefined,
    );
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("top"));
    fireEvent.click(menu().getByText("Move to trash…"));
    const dialog = within(await screen.findByRole("dialog"));
    expect(calls.some((call) => call.method === "DELETE")).toBe(false);
    fireEvent.click(dialog.getByRole("button", { name: "Move to trash" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const gone = calls.find((call) => call.method === "DELETE")!;
    expect(gone.path).toBe(docPath);
    // The version is read fresh, not taken from the tree's older copy.
    expect(gone.headers["If-Match"]).toBe('"v7"');
  });

  it("moves a folder's contents to the trash, then the folder", async () => {
    const calls = stubApi(
      [work],
      folders,
      (call) => (call.method === "GET" && call.path === `/domains/${work.id}/documents/${note}` ? document(note, "projects/plan.md", "plan", "") : undefined),
      (call) => (call.method === "DELETE" ? new Response(null, { status: 204 }) : undefined),
    );
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("📁 projects"));
    fireEvent.click(menu().getByText("Move to trash…"));
    const dialog = within(await screen.findByRole("dialog"));
    expect(await dialog.findByText(/\(1\)/)).toBeTruthy();
    fireEvent.click(dialog.getByRole("button", { name: "Move to trash" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const deletes = calls.filter((call) => call.method === "DELETE");
    expect(deletes.map((call) => call.path)).toEqual([`/domains/${work.id}/documents/${note}`, `/domains/${work.id}/folders`]);
    expect(deletes[1]!.query.get("path")).toBe("projects");
  });

  it("shows a document's properties", async () => {
    stubApi([work], folders, (call) => (call.path === `/domains/${work.id}/documents/${top}` ? document(top, "top.md", "top", "", { tags: ["a", "b"] }) : undefined));
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("top"));
    fireEvent.click(menu().getByText("Properties"));
    const dialog = within(await screen.findByRole("dialog"));
    expect(dialog.getByText("top.md")).toBeTruthy();
    expect(await dialog.findByText("a, b")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("counts what is in a folder", async () => {
    stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("📁 projects"));
    fireEvent.click(menu().getByText("Properties"));
    const dialog = within(await screen.findByRole("dialog"));
    expect(await dialog.findByText("Documents")).toBeTruthy();
    expect(dialog.getAllByText("projects").length).toBeGreaterThan(0);
  });
});

describe("making folders and documents", () => {
  it("makes a folder from the menu, inside the one clicked", async () => {
    const calls = stubApi([work], folders, (call) => (call.method === "POST" ? new Response(null, { status: 201 }) : undefined));
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("📁 projects"));
    fireEvent.click(menu().getByText("New folder…"));
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.change(dialog.getByLabelText("Folder name"), { target: { value: "ideas" } });
    fireEvent.click(dialog.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/browse/projects/ideas`));
    const post = calls.find((call) => call.method === "POST")!;
    expect(post.path).toBe(`/domains/${work.id}/folders`);
    expect(post.body).toEqual({ path: "projects/ideas" });
  });

  it("refuses folder names the API would", async () => {
    stubApi([work], folders);
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("Work"));
    fireEvent.click(menu().getByText("New folder…"));
    const dialog = within(await screen.findByRole("dialog"));
    const create = dialog.getByRole("button", { name: "Create" }) as HTMLButtonElement;
    for (const [text, allowed] of [["a", true], ["a/b", true], [".git", false], ["a//b", false], ["a:b", false], ["  ", false]] as const) {
      fireEvent.change(dialog.getByLabelText("Folder name"), { target: { value: text } });
      expect(create.disabled, text).toBe(!allowed);
    }
  });

  it("starts a document in a folder chosen visually, including a new one", async () => {
    const calls = stubApi([work], folders, (call) =>
      call.method === "POST" && call.path.endsWith("/folders")
        ? new Response(null, { status: 201 })
        : call.method === "POST"
          ? new Response(JSON.stringify(document(note, "projects/ideas/x.md", "x", "")), { status: 201 })
          : undefined,
    );
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("top"));
    // A document has no "new" action; the top folder does.
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    rightClick(tree().getByText("Work"));
    fireEvent.click(menu().getByText("New document…"));
    const dialog = within(await screen.findByRole("dialog"));
    const picker = within(dialog.getByRole("tree", { name: "Folders" }));
    fireEvent.click(await picker.findByText("📁 projects"));
    fireEvent.click(dialog.getByRole("button", { name: "New folder…" }));
    fireEvent.change(dialog.getByLabelText(/New folder in/), { target: { value: "ideas" } });
    fireEvent.click(dialog.getByRole("button", { name: "Create folder" }));
    expect(await dialog.findByText("projects/ideas/")).toBeTruthy();
    fireEvent.change(dialog.getByLabelText("File name"), { target: { value: "x.md" } });
    fireEvent.click(dialog.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/edit/${note}`));
    const posts = calls.filter((call) => call.method === "POST");
    expect(posts.map((call) => call.body)).toEqual([{ path: "projects/ideas" }, { path: "projects/ideas/x.md", title: "x.md" }]);
  });

  it("moves a document by choosing its folder", async () => {
    const docPath = `/domains/${work.id}/documents/${top}`;
    const calls = stubApi(
      [work],
      folders,
      (call) => (call.path === docPath && call.method === "GET" ? document(top, "top.md", "top", "") : undefined),
      (call) => (call.path === `${docPath}/move` ? { ...document(top, "projects/top.md", "top", ""), version: "v2", links_rewritten: 0 } : undefined),
    );
    render(<App auth={auth} />);
    await ready();
    rightClick(tree().getByText("top"));
    fireEvent.click(menu().getByText("Move…"));
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.click(await within(dialog.getByRole("tree", { name: "Folders" })).findByText("📁 projects"));
    fireEvent.click(dialog.getByRole("button", { name: "Move" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls.find((call) => call.path === `${docPath}/move`)!.body).toEqual({ path: "projects/top.md" });
  });
});
