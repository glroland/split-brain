// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, stubApi, work } from "../testing";

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const docUrl = `/domains/${work.id}/documents/${id}`;

function revision(commit: string, kind: string, version: string | null, extra: object = {}) {
  return {
    commit, at: "2026-12-11T10:00:00Z", author: "user:1", via: null, kind, title: "A note", reason: null, merged: false,
    path: "a.md", previous_path: null, version, previous_version: null, diff: "@@ -1 +1 @@\n-old\n+new\n", ...extra,
  };
}
const group = (revisions: object[], extra: object = {}) => ({ author: "user:1", via: null, from: "2026-12-11T09:58:00Z", to: "2026-12-11T10:00:00Z", revisions, diff: null, ...extra });

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/history/${id}`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("History", () => {
  it("shows groups with diffs, and expands a group into its saves", async () => {
    stubApi([work], (call) => {
      if (call.path === docUrl) return document(id, "a.md", "A note", "", { version: "v3" });
      if (call.path === `${docUrl}/revisions`) {
        return {
          items: [
            group([revision("c3", "update", "v3"), revision("c2", "update", "v2")], { diff: "-a\n+b\n" }),
            group([revision("c1", "create", "v1")], { author: "agent:bot" }),
          ],
        };
      }
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("History of A note")).toBeTruthy();
    expect(screen.getByLabelText("Changes in this group")).toBeTruthy();
    expect(screen.getByText(/\(2 saves\)/)).toBeTruthy();
    expect(screen.getByText("agent:bot")).toBeTruthy();
    expect(screen.queryByText(/Changes at/)).toBeNull();
    fireEvent.click(screen.getByText("Show each save"));
    expect(screen.getAllByLabelText(/Changes at/).length).toBeGreaterThan(1);
  });

  it("leaves git's header lines out of the differences", async () => {
    const diff = "diff --git a/a.md b/a.md\nindex 111..222 100644\n--- a/a.md\n+++ b/a.md\n@@ -1 +1 @@\n--- old rule\n+new\n";
    stubApi([work], (call) => {
      if (call.path === docUrl) return document(id, "a.md", "A note", "", { version: "v3" });
      if (call.path === `${docUrl}/revisions`) return { items: [group([revision("c1", "update", "v1", { diff })])] };
    });
    render(<App auth={auth} />);
    // A removed line that itself starts with dashes stays.
    expect((await screen.findByLabelText(/Changes at/)).textContent).toBe("@@ -1 +1 @@\n--- old rule\n+new\n");
  });

  it("names authors by email when the API sends it", async () => {
    stubApi([{ ...work, role: "admin" }], (call) => {
      if (call.path === docUrl) return document(id, "a.md", "A note", "", { version: "v3" });
      if (call.path === `${docUrl}/revisions`) {
        return { items: [group([revision("c1", "create", "v1")], { author: "user:2", author_email: "w@example.com" })] };
      }
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("w@example.com")).toBeTruthy();
  });

  it("restores an older version after confirmation, with the version tag", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path === docUrl) return document(id, "a.md", "A note", "", { version: "v3" });
      if (call.path === `${docUrl}/revisions`) {
        return { items: [group([revision("c3", "update", "v3")]), group([revision("c1", "create", "v1")])] };
      }
      if (call.path === `${docUrl}/restore`) return document(id, "a.md", "A note", "", { version: "v4" });
    });
    render(<App auth={auth} />);
    await screen.findByText("History of A note");
    // The current version has no restore button; the older one does.
    const buttons = screen.getAllByText("Restore this version");
    expect(buttons).toHaveLength(1);
    fireEvent.click(buttons[0]!);
    expect(calls.some((c) => c.path.endsWith("/restore"))).toBe(false);
    fireEvent.change(screen.getByLabelText("Reason (optional)"), { target: { value: "oops" } });
    fireEvent.click(screen.getByText("Confirm restore"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
    expect(calls.find((c) => c.path.endsWith("/restore"))?.body).toEqual({ version: "v1", reason: "oops" });
  });

  it("restores a deleted document without choosing a version", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path === docUrl) return undefined; // 404: deleted
      if (call.path === `${docUrl}/revisions`) return { items: [group([revision("c9", "delete", null, { diff: "" })])] };
      if (call.path === `${docUrl}/restore`) return new Response(JSON.stringify(document(id, "a.md", "A note", "")), { status: 201 });
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("This document is deleted.")).toBeTruthy();
    fireEvent.click(screen.getByText("Restore the deleted document"));
    fireEvent.click(screen.getByText("Confirm restore"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
    expect(calls.find((c) => c.path.endsWith("/restore"))?.body).toEqual({});
  });

  it("shows why a restore was refused", async () => {
    stubApi([work], (call) => {
      if (call.path === docUrl) return undefined;
      if (call.path === `${docUrl}/revisions`) return { items: [group([revision("c9", "delete", null, { diff: "" })])] };
      if (call.path === `${docUrl}/restore`) return new Response(JSON.stringify({ title: "Conflict", status: 409, detail: "something is at that path" }), { status: 409 });
    });
    render(<App auth={auth} />);
    await screen.findByText("This document is deleted.");
    fireEvent.click(screen.getByText("Restore the deleted document"));
    fireEvent.click(screen.getByText("Confirm restore"));
    expect((await screen.findByRole("alert")).textContent).toContain("something is at that path");
  });

  it("loads older changes with the cursor", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path === docUrl) return document(id, "a.md", "A note", "", { version: "v3" });
      if (call.path === `${docUrl}/revisions`) {
        return call.query.get("cursor")
          ? { items: [group([revision("c1", "create", "v1")], { author: "agent:old" })], next: null }
          : { items: [group([revision("c3", "update", "v3")])], next: "c2" };
      }
    });
    render(<App auth={auth} />);
    await screen.findByText("History of A note");
    fireEvent.click(screen.getByText("Older changes"));
    expect(await screen.findByText("agent:old")).toBeTruthy();
    expect(screen.queryByText("Older changes")).toBeNull();
    expect(calls.at(-1)?.query.get("cursor")).toBe("c2");
  });

  it("does not offer restore to a reader", async () => {
    stubApi([{ ...work, role: "read" }], (call) => {
      if (call.path === docUrl) return document(id, "a.md", "A note", "", { version: "v3" });
      if (call.path === `${docUrl}/revisions`) return { items: [group([revision("c1", "create", "v1")])] };
    });
    render(<App auth={auth} />);
    const heading = await screen.findByText("History of A note");
    expect(within(heading.parentElement!).queryByText("Restore this version")).toBeNull();
  });
});
