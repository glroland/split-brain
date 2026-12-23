// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, emptyFolder, home, stubApi, systemAdmin, work } from "../testing";
import { defaultName, quickFile } from "./Quick";

// CodeMirror needs a real layout engine; a textarea stands in for it here.
vi.mock("../Editor", () => ({
  Editor: ({ onChange, language }: any) => <textarea aria-label="Document text" data-language={language} onChange={(e) => onChange(e.target.value)} />,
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

describe("quickFile types", () => {
  it("keeps the extension of the types made here and adds .md to anything else", () => {
    expect(quickFile("config.yaml")).toBe("config.yaml");
    expect(quickFile("data.CSV")).toBe("data.CSV");
    expect(quickFile("x.json")).toBe("x.json");
    expect(quickFile("notes.txt")).toBe("notes.txt");
    expect(quickFile("v1.2")).toBe("v1.2.md");
    expect(quickFile("pic.png")).toBe("pic.png.md");
  });
});

describe("defaultName", () => {
  it("is Notes - date and 12-hour time, with dots as a path cannot hold a colon", () => {
    expect(defaultName(new Date(2026, 11, 12, 9, 43, 17))).toBe("Notes - 20261212 09.43.17 AM.md");
    expect(defaultName(new Date(2026, 0, 2, 0, 5, 6))).toBe("Notes - 20260102 12.05.06 AM.md");
    expect(defaultName(new Date(2026, 0, 2, 15, 5, 6))).toBe("Notes - 20260102 03.05.06 PM.md");
  });
});

describe("Quick", () => {
  it("offers the default name, clears it on click and puts it back if left empty", async () => {
    stubApi([work], emptyFolder);
    render(<App auth={auth} />);
    const name = (await screen.findByLabelText("Document name")) as HTMLInputElement;
    expect(name.value).toMatch(/^Notes - \d{8} \d\d\.\d\d\.\d\d [AP]M\.md$/);
    const first = name.value;
    fireEvent.focus(name);
    expect(name.value).toBe("");
    fireEvent.blur(name);
    expect(name.value).toBe(first);
    fireEvent.focus(name);
    fireEvent.change(name, { target: { value: "Mine" } });
    fireEvent.blur(name);
    expect(name.value).toBe("Mine");
    fireEvent.focus(name);
    expect(name.value).toBe("Mine");
  });

  it("saves a name, the top folder by default and the text, keeping .md in the name", async () => {
    const calls = stubApi([work], emptyFolder, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(id, "Plan.md", "Plan.md", "hello")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    const name = await screen.findByLabelText("Document name");
    expect(screen.getByTitle("Choose a folder").textContent).toBe("/");
    fireEvent.focus(name);
    expect((name as HTMLInputElement).value).toBe("");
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
    fireEvent.focus(await screen.findByLabelText("Document name"));
    fireEvent.change(screen.getByLabelText("Document name"), { target: { value: "Idea" } });
    fireEvent.keyDown(screen.getByLabelText("Document name"), { key: "Enter" });
    await waitFor(() => expect(calls.some((call) => call.method === "POST")).toBe(true));
    expect(calls.find((call) => call.method === "POST")?.body).toMatchObject({ path: "Idea.md", title: "Idea.md" });
  });

  it("starts in the folder being viewed", async () => {
    history.replaceState(null, "", `/d/${work.id}/browse/projects`);
    stubApi([work], (call) => (call.path.endsWith("/folders") ? { path: "projects", folders: [], documents: [] } : undefined));
    render(<App auth={auth} />);
    await screen.findByText("This folder has no documents.");
    fireEvent.click(screen.getByRole("link", { name: "New markdown document" }));
    await screen.findByLabelText("Document name");
    expect(screen.getByTitle("Choose a folder").textContent).toBe("/ projects /");
  });

  it("is not offered to a reader", async () => {
    stubApi([reader], emptyFolder);
    render(<App auth={auth} />);
    await screen.findByText("You can read this domain but not change it.");
    expect(screen.queryByRole("link", { name: "New markdown document" })).toBeNull();
  });
});

describe("the header", () => {
  it("puts + first, after the domain picker, and System is an icon", async () => {
    history.replaceState(null, "", `/d/${home.id}`);
    stubApi(systemAdmin([home]), emptyFolder);
    render(<App auth={auth} />);
    const nav = await screen.findByRole("navigation", { name: "Main" });
    expect(Array.from(nav.querySelectorAll("a")).map((a) => a.textContent)).toEqual(["", "Upload", "Browse", "Search", "Admin"]);
    const system = screen.getByRole("link", { name: "System" });
    expect(system.textContent).toBe("");
    expect(system.querySelector("svg")).not.toBeNull();
  });

  it("follows the name's extension, and the Type box changes the extension", async () => {
    const calls = stubApi([work], emptyFolder, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(id, "app.yaml", "app", "")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    const name = (await screen.findByLabelText("Document name")) as HTMLInputElement;
    const type = screen.getByLabelText("Type") as HTMLSelectElement;
    expect(type.value).toBe("markdown");
    // The visual view has its own toolbar, images included.
    expect(screen.queryByLabelText("Formatting")).toBeNull();
    expect(screen.getByLabelText("Document text").getAttribute("data-language")).toBe("markdown");
    // The default name keeps its place as the one to accept or replace.
    fireEvent.change(type, { target: { value: "yaml" } });
    expect(name.value).toMatch(/^Notes - \d{8} \d\d\.\d\d\.\d\d [AP]M\.yaml$/);
    expect(screen.queryByLabelText("Formatting")).toBeNull();
    expect(screen.getByLabelText("Document text").getAttribute("data-language")).toBe("yaml");
    fireEvent.focus(name);
    expect(name.value).toBe("");
    fireEvent.change(name, { target: { value: "app.json" } });
    expect(type.value).toBe("json");
    fireEvent.change(type, { target: { value: "yaml" } });
    expect(name.value).toBe("app.yaml");
    fireEvent.change(name, { target: { value: "plain" } });
    expect(type.value).toBe("markdown");
    fireEvent.change(name, { target: { value: "app.yaml" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/edit/${id}`));
    expect(calls.find((call) => call.method === "POST")!.body).toEqual({ path: "app.yaml", title: "app", body: "" });
  });

  it("starts a CSV as a table, saving what was typed in its cells", async () => {
    const calls = stubApi([work], emptyFolder, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(id, "t.csv", "t", "")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    const name = (await screen.findByLabelText("Document name")) as HTMLInputElement;
    fireEvent.change(name, { target: { value: "t.csv" } });
    expect(screen.queryByLabelText("Document text")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Add column" }));
    fireEvent.change(screen.getByLabelText("Row 1, column 1"), { target: { value: "title" } });
    fireEvent.click(screen.getByRole("button", { name: "Raw" }));
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    expect((screen.getByLabelText("Row 1, column 1") as HTMLInputElement).value).toBe("title");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/edit/${id}`));
    expect(calls.find((call) => call.method === "POST")!.body).toEqual({ path: "t.csv", title: "t", body: "title\n" });
  });

  it("starts other types from the Type box, and their names pick the editor", async () => {
    stubApi([work], emptyFolder);
    render(<App auth={auth} />);
    const name = (await screen.findByLabelText("Document name")) as HTMLInputElement;
    const type = screen.getByLabelText("Type") as HTMLSelectElement;
    fireEvent.change(type, { target: { value: "html" } });
    expect(name.value).toMatch(/\.html$/);
    expect(screen.getByLabelText("Document text").getAttribute("data-language")).toBe("html");
    for (const [file, kind, language] of [
      ["a.toml", "toml", "toml"], ["a.ini", "config", "config"], ["a.xml", "xml", "xml"], ["a.jsonl", "jsonl", "jsonl"],
      ["a.tex", "latex", "latex"], ["a.rst", "rst", "plain"], ["a.ics", "calendar", "plain"], ["a.diff", "diff", "diff"],
    ] as const) {
      fireEvent.focus(name);
      fireEvent.change(name, { target: { value: file } });
      expect(type.value, file).toBe(kind);
      expect(screen.getByLabelText("Document text").getAttribute("data-language"), file).toBe(language);
    }
    // Scripts are not offered: the name falls back to markdown.
    fireEvent.change(name, { target: { value: "run.py" } });
    expect(type.value).toBe("markdown");
  });

  it("starts a TSV as a table separated by tabs", async () => {
    const calls = stubApi([work], emptyFolder, (call) =>
      call.method === "POST" ? new Response(JSON.stringify(document(id, "t.tsv", "t", "")), { status: 201 }) : undefined,
    );
    render(<App auth={auth} />);
    const name = (await screen.findByLabelText("Document name")) as HTMLInputElement;
    fireEvent.change(name, { target: { value: "t.tsv" } });
    fireEvent.click(screen.getByRole("button", { name: "Add column" }));
    fireEvent.click(screen.getByRole("button", { name: "Add column" }));
    fireEvent.change(screen.getByLabelText("Row 1, column 1"), { target: { value: "a" } });
    fireEvent.change(screen.getByLabelText("Row 1, column 2"), { target: { value: "b" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/edit/${id}`));
    expect(calls.find((call) => call.method === "POST")!.body).toEqual({ path: "t.tsv", title: "t", body: "a\tb\n" });
  });
});
