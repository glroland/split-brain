// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { auth, stubApi, summary, work } from "./testing";

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/browse`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const nav = async () => within(await screen.findByRole("navigation", { name: "Main" }));
const asRead = { ...work, role: "read" };

describe("the New button", () => {
  it("starts a markdown document straight from the + button", async () => {
    stubApi([work]);
    render(<App auth={auth} />);
    const link = await (await nav()).findByRole("link", { name: "New markdown document" });
    expect(link.getAttribute("href")).toBe(`/d/${work.id}/new`);
    fireEvent.click(link);
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/new`));
  });

  it("lists every kind of thing that can be made", async () => {
    stubApi([work]);
    render(<App auth={auth} />);
    const menuButton = await (await nav()).findByRole("button", { name: "New" });
    expect(menuButton.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(menuButton);
    const menu = await screen.findByRole("menu", { name: "Create" });
    expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
      "Markdown Document",
      "Text File",
      "YAML File",
      "JSON File",
      "CSV Table",
      "Forum",
      "Folder",
      "Import from URL",
      "Upload Files",
    ]);
    expect(menuButton.getAttribute("aria-expanded")).toBe("true");
    fireEvent.keyDown(menu, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });

  it("starts the type picked from the menu", async () => {
    stubApi([work]);
    render(<App auth={auth} />);
    fireEvent.click(await (await nav()).findByRole("button", { name: "New" }));
    fireEvent.click(within(await screen.findByRole("menu")).getByText("YAML File"));
    const name = (await screen.findByLabelText("Document name")) as HTMLInputElement;
    expect(name.value.endsWith(".yaml")).toBe(true);
    // Picking another type while the screen is open changes the extension.
    fireEvent.click(await (await nav()).findByRole("button", { name: "New" }));
    fireEvent.click(within(await screen.findByRole("menu")).getByText("CSV Table"));
    await waitFor(() => expect(name.value.endsWith(".csv")).toBe(true));
  });

  it("goes to the upload screen from the menu", async () => {
    stubApi([work]);
    render(<App auth={auth} />);
    fireEvent.click(await (await nav()).findByRole("button", { name: "New" }));
    fireEvent.click(within(await screen.findByRole("menu")).getByText("Upload Files"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/upload`));
  });

  it("makes a forum in a chosen folder and opens it", async () => {
    const id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const calls = stubApi([work], (call) =>
      call.method === "POST" && call.path === `/domains/${work.id}/forums`
        ? { ...summary(id, "team.forum", "team"), type: "forum" }
        : undefined,
    );
    render(<App auth={auth} />);
    fireEvent.click(await (await nav()).findByRole("button", { name: "New" }));
    fireEvent.click(within(await screen.findByRole("menu")).getByText("Forum"));

    const dialog = await screen.findByRole("dialog", { name: "New forum" });
    const create = within(dialog).getByText("Create") as HTMLButtonElement;
    expect(create.disabled).toBe(true);
    fireEvent.change(within(dialog).getByLabelText("Forum name"), { target: { value: "team" } });
    expect(create.disabled).toBe(false);
    fireEvent.click(create);
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
    expect(calls.find((call) => call.method === "POST")!.body).toEqual({ path: "team.forum", title: "team" });
  });

  it("is not offered to someone who cannot write", async () => {
    stubApi([asRead]);
    render(<App auth={auth} />);
    const main = await nav();
    await main.findByRole("link", { name: "Browse" });
    expect(main.queryByRole("button", { name: "New" })).toBeNull();
    expect(main.queryByRole("link", { name: "New markdown document" })).toBeNull();
  });
});

describe("type badges in the tree", () => {
  it("mark each document with its type", async () => {
    const markdown = summary("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "plan.md", "plan");
    const chat = { ...summary("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "chat.forum", "chat"), type: "forum" };
    const data = { ...summary("cccccccc-cccc-4ccc-8ccc-cccccccccccc", "t.json", "data"), type: "json" };
    stubApi([work], (call) =>
      call.path.endsWith("/folders") ? { path: "", folders: [], documents: [markdown, chat, data] } : undefined,
    );
    render(<App auth={auth} />);
    const tree = within(await screen.findByRole("tree"));
    await tree.findByText("chat");
    const badge = (name: string) => tree.getByText(name).closest("li")!.querySelector(".type-badge")!;
    expect(badge("plan").textContent).toBe("MD");
    expect(badge("chat").textContent).toBe("F");
    expect(badge("chat").className).toContain("forum");
    expect(badge("data").textContent).toBe("JSN");
    // The badge is for the eye: the row's name is what a screen reader hears.
    expect(badge("plan").getAttribute("aria-hidden")).toBe("true");
  });
});

describe("importing a web page", () => {
  it("shows the extracted markdown to check, then saves it as an unreviewed document with its source", async () => {
    const id = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
    const calls = stubApi([work], (call) => {
      if (call.method === "POST" && call.path === `/domains/${work.id}/import-url`)
        return { title: "A Fine Café Post", markdown: "# A Fine Café Post\n\nText.", source: "https://example.com/post" };
      if (call.method === "POST" && call.path === `/domains/${work.id}/documents`) return summary(id, "a-fine-cafe-post.md", "a-fine-cafe-post.md");
      return undefined;
    });
    render(<App auth={auth} />);
    fireEvent.click(await (await nav()).findByRole("button", { name: "New" }));
    fireEvent.click(within(await screen.findByRole("menu")).getByText("Import from URL"));

    const first = await screen.findByRole("dialog", { name: "Import from URL" });
    fireEvent.change(within(first).getByLabelText("Web address"), { target: { value: " https://example.com/post " } });
    fireEvent.click(within(first).getByText("Import"));

    const check = await screen.findByRole("dialog", { name: "Check the imported page" });
    expect(calls.find((call) => call.path.endsWith("/import-url"))!.body).toEqual({ url: "https://example.com/post" });
    expect((within(check).getByLabelText("Markdown") as HTMLTextAreaElement).value).toContain("Text.");
    expect((within(check).getByLabelText("File name") as HTMLInputElement).value).toBe("a-fine-cafe-post.md");
    fireEvent.click(within(check).getByText("Save"));

    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
    expect(calls.find((call) => call.path.endsWith("/documents"))!.body).toEqual({
      path: "a-fine-cafe-post.md",
      title: "a-fine-cafe-post.md",
      body: "# A Fine Café Post\n\nText.",
      status: "unreviewed",
      source: "https://example.com/post",
    });
  });
});
