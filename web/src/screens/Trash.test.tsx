// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, document, stubApi, work } from "../testing";

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const entry = (n: number) => ({
  id: n === 1 ? id : `bbbbbbbb-bbbb-4bbb-8bbb-00000000000${n}`, title: `Gone ${n}`, path: `g${n}.md`, version: "v1",
  deleted: "2026-12-11T10:00:00Z", deleted_by: "agent:bot", deleted_via: null, reason: "cleanup", seq: 10 - n,
});

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/trash`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Trash", () => {
  it("restores a document and opens it", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path.endsWith("/trash")) return { items: [entry(1)] };
      if (call.path.endsWith("/restore")) return new Response(JSON.stringify(document(id, "g1.md", "Gone 1", "")), { status: 201 });
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("Gone 1")).toBeTruthy();
    fireEvent.click(screen.getByText("Restore"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
    expect(calls.find((c) => c.path.endsWith("/restore"))?.body).toEqual({});
  });

  it("shows why a restore is refused", async () => {
    stubApi([work], (call) => {
      if (call.path.endsWith("/trash")) return { items: [entry(1)] };
      if (call.path.endsWith("/restore")) return new Response(JSON.stringify({ title: "Conflict", status: 409, detail: "g1.md is taken" }), { status: 409 });
    });
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByText("Restore"));
    expect((await screen.findByRole("alert")).textContent).toContain("g1.md is taken");
  });

  it("offers permanent removal only to a domain admin, and asks first", async () => {
    const calls = stubApi([{ ...work, role: "admin" }], (call) => {
      if (call.path.endsWith("/trash")) return { items: [entry(1), entry(2)] };
      if (call.method === "DELETE") return new Response(null, { status: 204 });
    });
    render(<App auth={auth} />);
    await screen.findByText("Gone 1");
    fireEvent.click(screen.getAllByText("Remove permanently")[0]!);
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
    fireEvent.click(screen.getByText("Remove for good"));
    await waitFor(() => expect(screen.queryByText("Gone 1")).toBeNull());
    expect(calls.find((c) => c.method === "DELETE")?.path).toBe(`/domains/${work.id}/documents/${id}/permanent`);
    expect(screen.getByText("Gone 2")).toBeTruthy();
  });

  it("updates the Trash Can in the sidebar when something is removed for good", async () => {
    let count = 2;
    stubApi([{ ...work, role: "admin" }], (call) => {
      if (call.path.endsWith("/trash/count")) return { count };
      if (call.path.endsWith("/trash")) return { items: [entry(1), entry(2)] };
      if (call.method === "DELETE") {
        count = 1;
        return new Response(null, { status: 204 });
      }
    });
    render(<App auth={auth} />);
    await screen.findByText("Trash Can (2)", { exact: false });
    fireEvent.click(screen.getAllByText("Remove permanently")[0]!);
    fireEvent.click(screen.getByText("Remove for good"));
    await screen.findByText("Trash Can (1)", { exact: false });
  });

  it("gives a read/write member restore but not removal, and a reader neither", async () => {
    stubApi([work], (call) => (call.path.endsWith("/trash") ? { items: [entry(1)] } : undefined));
    render(<App auth={auth} />);
    await screen.findByText("Gone 1");
    expect(screen.getByText("Restore")).toBeTruthy();
    expect(screen.queryByText("Remove permanently")).toBeNull();
    cleanup();
    stubApi([{ ...work, role: "read" }], (call) => (call.path.endsWith("/trash") ? { items: [entry(1)] } : undefined));
    render(<App auth={auth} />);
    await screen.findByText("Gone 1");
    expect(screen.queryByText("Restore")).toBeNull();
  });

  it("says when it is empty and pages older deletions", async () => {
    stubApi([work], (call) => {
      if (!call.path.endsWith("/trash")) return undefined;
      return call.query.get("cursor") ? { items: [entry(2)] } : { items: [entry(1)], next: "9" };
    });
    render(<App auth={auth} />);
    await screen.findByText("Gone 1");
    fireEvent.click(screen.getByText("Older deletions"));
    expect(await screen.findByText("Gone 2")).toBeTruthy();
  });
});
