// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, emptyFolder, home, stubApi, systemAdmin, work } from "../testing";
import { quickFile } from "./Quick";

// CodeMirror needs a real layout engine; a textarea stands in for it here.
vi.mock("../Editor", () => ({
  Editor: ({ onChange }: any) => <textarea aria-label="Document text" onChange={(e) => onChange(e.target.value)} />,
}));

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const reader = { ...work, role: "read" };

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/new`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("quickFile", () => {
  it("adds .md only when it is not there", () => {
    expect(quickFile("Plan")).toBe("Plan.md");
    expect(quickFile(" Plan.md ")).toBe("Plan.md");
    expect(quickFile("Plan.MD")).toBe("Plan.MD");
  });
});

describe("Quick", () => {
  it("saves a name, the top folder by default and the text, keeping .md in the name", async () => {
    const calls = stubApi([work], emptyFolder, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(id, "Plan.md", "Plan.md", "hello")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    const name = await screen.findByLabelText("Document name");
    expect(screen.getByTitle("Choose a folder").textContent).toBe("/");
    expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(name, { target: { value: "Plan.md" } });
    fireEvent.change(screen.getByLabelText("Document text"), { target: { value: "hello" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/edit/${id}`));
    expect(calls.find((call) => call.method === "POST")?.body).toEqual({ path: "Plan.md", title: "Plan.md", body: "hello" });
  });

  it("adds .md to a bare name", async () => {
    const calls = stubApi([work], emptyFolder, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(id, "Idea.md", "Idea.md", "")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    fireEvent.change(await screen.findByLabelText("Document name"), { target: { value: "Idea" } });
    fireEvent.keyDown(screen.getByLabelText("Document name"), { key: "Enter" });
    await waitFor(() => expect(calls.some((call) => call.method === "POST")).toBe(true));
    expect(calls.find((call) => call.method === "POST")?.body).toMatchObject({ path: "Idea.md", title: "Idea.md" });
  });

  it("starts in the folder being viewed", async () => {
    history.replaceState(null, "", `/d/${work.id}/browse/projects`);
    stubApi([work], (call) => (call.path.endsWith("/folders") ? { path: "projects", folders: [], documents: [] } : undefined));
    render(<App auth={auth} />);
    await screen.findByText("This folder has no documents.");
    fireEvent.click(screen.getByRole("link", { name: "New" }));
    await screen.findByLabelText("Document name");
    expect(screen.getByTitle("Choose a folder").textContent).toBe("/projects/");
  });

  it("is not offered to a reader", async () => {
    stubApi([reader], emptyFolder);
    render(<App auth={auth} />);
    await screen.findByText("You can read this domain but not change it.");
    expect(screen.queryByRole("link", { name: "New" })).toBeNull();
  });
});

describe("the header", () => {
  it("puts New first, after the domain picker, and System is an icon", async () => {
    history.replaceState(null, "", `/d/${home.id}`);
    stubApi(systemAdmin([home]), emptyFolder);
    render(<App auth={auth} />);
    const nav = await screen.findByRole("navigation", { name: "Main" });
    expect(Array.from(nav.querySelectorAll("a")).map((a) => a.textContent)).toEqual(["New", "Browse", "Search", "Trash", "Admin"]);
    const system = screen.getByRole("link", { name: "System" });
    expect(system.textContent).toBe("");
    expect(system.querySelector("svg")).not.toBeNull();
  });
});
