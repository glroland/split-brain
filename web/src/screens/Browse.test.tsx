// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, stubApi, summary, work } from "../testing";

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const other = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/browse`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Browse", () => {
  it("lists folders and documents, and opens a folder", async () => {
    const calls = stubApi([work], (call) =>
      call.path.endsWith("/folders")
        ? call.query.get("path") === "projects"
          ? { path: "projects", folders: [], documents: [summary(id, "projects/plan.md", "The plan")] }
          : { path: "", folders: ["projects"], documents: [summary(other, "top.md", "Top note")] }
        : undefined,
    );
    render(<App auth={auth} />);
    const main = () => within(screen.getByRole("main"));
    await waitFor(() => expect(main().getByText("Top note")).toBeTruthy());
    fireEvent.click(main().getByText("📁 projects"));
    await waitFor(() => expect(main().getByText("The plan")).toBeTruthy());
    expect(location.pathname).toBe(`/d/${work.id}/browse/projects`);
    expect(calls.at(-1)?.query.get("path")).toBe("projects");
  });

  it("creates a document named after its file, extension included", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path.endsWith("/folders")) return { path: "", folders: [], documents: [] };
      if (call.method === "POST") return new Response(JSON.stringify(document(id, "my-note.md", "My note", "")), { status: 201 });
    });
    history.replaceState(null, "", `/d/${work.id}/browse?new=my-note.md`);
    render(<App auth={auth} />);
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.change(dialog.getByLabelText("File name"), { target: { value: "my-note.md" } });
    fireEvent.click(dialog.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/edit/${id}`));
    expect(calls.find((call) => call.method === "POST")?.body).toEqual({ path: "my-note.md", title: "my-note.md" });
  });

  it("hides creating for a reader", async () => {
    stubApi([{ ...work, role: "read" }], (call) => (call.path.endsWith("/folders") ? { path: "", folders: [], documents: [] } : undefined));
    render(<App auth={auth} />);
    await screen.findByText("This folder has no documents.");
    expect(screen.queryByText("New document")).toBeNull();
  });
});

describe("DocumentView", () => {
  const docPath = `/domains/${work.id}/documents/${id}`;
  const handlers = (calls: { current: string[] }) => (call: { path: string; method: string; body: unknown; query: URLSearchParams }) => {
    calls.current.push(`${call.method} ${call.path}`);
    if (call.path === docPath && call.method === "GET") {
      return document(id, "a/note.md", "A note", "See [other](other.md) and [gone](missing.md).", { tags: ["x"] });
    }
    if (call.path === `${docPath}/backlinks`) return [summary(other, "b.md", "Links here")];
    if (call.path.endsWith("/documents")) {
      return { items: call.query.get("prefix") === "a/other.md" ? [summary(other, "a/other.md", "Other")] : [] };
    }
    if (call.path === `${docPath}/tags`) return document(id, "a/note.md", "A note", "", { tags: ["x", "y"] });
  };

  it("shows the document, its links, backlinks and tags", async () => {
    const seen = { current: [] as string[] };
    stubApi([work], handlers(seen));
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    render(<App auth={auth} />);
    expect(await screen.findByRole("heading", { name: "A note" })).toBeTruthy();
    expect(await screen.findByText("Links here")).toBeTruthy();
    expect(screen.getByText("x")).toBeTruthy();
    fireEvent.click(screen.getByText("other"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${other}`));
  });

  it("offers to create a document a link points at", async () => {
    stubApi([work], handlers({ current: [] }));
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByText("gone"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/browse/a`));
    expect(location.search).toBe("?new=a%2Fmissing.md");
  });

  it("adds a tag", async () => {
    const calls = stubApi([work], handlers({ current: [] }));
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    render(<App auth={auth} />);
    await screen.findByRole("heading", { name: "A note" });
    fireEvent.click(screen.getByRole("button", { name: "+ tag" }));
    fireEvent.change(screen.getByLabelText("New tag"), { target: { value: "y" } });
    fireEvent.submit(screen.getByLabelText("New tag"));
    expect(await screen.findByText("y")).toBeTruthy();
    expect(calls.find((call) => call.method === "PATCH")?.body).toEqual({ add: ["y"], remove: [] });
  });

  it("moves with the version tag and reports rewritten links", async () => {
    const calls = stubApi([work], handlers({ current: [] }), (call) =>
      call.path === `${docPath}/move`
        ? { ...document(id, "a/renamed.md", "A note", ""), links_rewritten: 2 }
        : undefined,
    );
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    render(<App auth={auth} />);
    await screen.findByRole("heading", { name: "A note" });
    fireEvent.click(screen.getByText("Move"));
    fireEvent.change(screen.getByLabelText(/New path/), { target: { value: "a/renamed.md" } });
    fireEvent.click(screen.getByText("Move"));
    expect(await screen.findByText("Moved. 2 links rewritten.")).toBeTruthy();
    const move = calls.find((call) => call.path.endsWith("/move"));
    expect(move?.headers["If-Match"]).toBe('"v1"');
    expect(move?.body).toEqual({ path: "a/renamed.md" });
  });

  it("deletes after confirmation and returns to the folder", async () => {
    const calls = stubApi([work], handlers({ current: [] }), (call) =>
      call.method === "DELETE" ? new Response(null, { status: 204 }) : undefined,
    );
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    render(<App auth={auth} />);
    await screen.findByRole("heading", { name: "A note" });
    fireEvent.click(screen.getByText("Delete"));
    expect(calls.some((call) => call.method === "DELETE")).toBe(false);
    fireEvent.click(screen.getByText("Confirm delete"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/browse/a`));
    expect(calls.find((call) => call.method === "DELETE")?.headers["If-Match"]).toBe('"v1"');
  });

  it("explains a document that is gone", async () => {
    stubApi([work]);
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    render(<App auth={auth} />);
    expect(await screen.findByText(/does not exist, or it has been deleted/)).toBeTruthy();
  });
});
