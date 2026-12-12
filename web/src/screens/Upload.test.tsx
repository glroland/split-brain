// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, emptyFolder, stubApi, work } from "../testing";

const reader = { ...work, role: "read" };

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/upload?folder=projects`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const created = (call: { method: string }) =>
  call.method === "POST" ? new Response(JSON.stringify(document("a", "projects/a.md", "a.md", "")), { status: 201 }) : undefined;

describe("Upload", () => {
  it("is in the header beside New, and starts in the folder it was given", async () => {
    stubApi([work], emptyFolder);
    render(<App auth={auth} />);
    expect((await screen.findByTitle("Choose a folder")).textContent).toBe("/ projects /");
    const nav = screen.getByRole("navigation", { name: "Main" });
    expect(within(nav).getByRole("link", { name: "Upload" }).className).toBe("current");
  });

  it("uploads files dropped on the big box into the folder", async () => {
    const calls = stubApi([work], emptyFolder, created);
    render(<App auth={auth} />);
    const box = await screen.findByRole("button", { name: /Drop files here/ });
    fireEvent.dragOver(box, { dataTransfer: { types: ["Files"] } });
    expect(box.className).toContain("over");
    fireEvent.drop(box, { dataTransfer: { types: ["Files"], files: [new File(["x"], "a.md")] } });
    expect(await screen.findByText("Added 1 document.")).toBeTruthy();
    expect(calls.find((call) => call.method === "POST")?.body).toMatchObject({ path: "projects/a.md" });
    expect(box.className).not.toContain("over");
  });

  it("uploads files chosen with the button, and reports a failure", async () => {
    stubApi([work], emptyFolder, () => new Response(JSON.stringify({ title: "Conflict", status: 409, detail: "already there" }), { status: 409 }));
    render(<App auth={auth} />);
    await screen.findByRole("button", { name: "Choose files" });
    fireEvent.change(screen.getByLabelText("Files to upload"), { target: { files: [new File(["x"], "a.md")] } });
    await waitFor(() => expect(screen.getByRole("status").textContent).toContain("a.md: "));
  });

  it("is refused for a reader, who is not offered it", async () => {
    stubApi([reader], emptyFolder);
    render(<App auth={auth} />);
    expect(await screen.findByText("You can read this domain but not change it.")).toBeTruthy();
    expect(screen.queryByRole("link", { name: "Upload" })).toBeNull();
  });
});
