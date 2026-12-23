// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { admin, auth, document, stubApi, work } from "../testing";

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const docUrl = `/domains/${work.id}/documents/${id}`;
const forum = document(id, "team/chat.forum", "Chat", "", { type: "forum", file: { media_type: "application/x-ndjson", size: 10, sha256: "abc" } });

const m = (n: number, parent: string | null, topic: string | null, text: string, extra: object = {}) => ({
  seq: n, id: `m${n}`, parent, topic, author: "user:1", via: null, at: "2026-12-23T09:00:00Z", text, deleted: false, ...extra,
});
const deleted = { seq: 3, id: "m3", parent: "m1", topic: null, author: null, via: null, at: null, text: "<deleted>", deleted: true };

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/doc/${id}`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const open = (who: typeof work, messages: object[], ...more: Parameters<typeof stubApi>[1][]) =>
  stubApi(
    [who],
    (call) => (call.path === docUrl && call.method === "GET" ? forum : undefined),
    (call) => (call.path === `${docUrl}/messages` && call.method === "GET" ? { items: messages } : undefined),
    ...more,
  );

describe("a forum", () => {
  it("opens as a table of topic, message and author, with replies under their parent", async () => {
    open(work, [m(1, null, "Release plan", "What ships first?"), m(2, "m1", null, "The API.", { author: "agent:bot" }), deleted]);
    render(<App auth={auth} />);

    const table = await screen.findByRole("table");
    for (const name of ["Topic", "Message", "Author", "When"]) expect(within(table).getByRole("columnheader", { name })).toBeTruthy();
    expect(within(table).getByText("Release plan")).toBeTruthy();
    expect(within(table).getByText("The API.")).toBeTruthy();
    expect(within(table).getByText("you")).toBeTruthy();
    expect(within(table).getByText("agent:bot")).toBeTruthy();
    // Messages are text: nothing in one is rendered as markup.
    expect(screen.queryByText("History")).toBeNull();
    expect(screen.queryByText("Edit")).toBeNull();
  });

  it("shows a deleted message as <deleted> and nothing else, with no way to reply to it", async () => {
    open(work, [m(1, null, "Release plan", "What ships first?"), deleted]);
    render(<App auth={auth} />);

    const gone = (await screen.findByText("<deleted>")).closest("tr")!;
    expect(gone.querySelector("s")).toBeNull();
    expect(within(gone).queryByText("Reply")).toBeNull();
    expect(within(gone).queryByRole("button")).toBeNull();
  });

  it("asks a domain admin for deleted messages and shows them struck through", async () => {
    const calls = open(admin, [
      m(1, null, "Release plan", "What ships first?"),
      m(2, "m1", null, "Launch on Friday", { deleted: true, deleted_by: "user:1", deleted_at: "2026-12-23T10:00:00Z" }),
    ]);
    render(<App auth={auth} />);

    const struck = (await screen.findByText("Launch on Friday")).closest("s");
    expect(struck).not.toBeNull();
    expect(screen.getByText("deleted")).toBeTruthy();
    expect(calls.find((call) => call.path === `${docUrl}/messages`)!.query.get("include_deleted")).toBe("true");
  });

  it("does not ask an ordinary writer for deleted messages", async () => {
    const calls = open(work, [m(1, null, "Release plan", "What ships first?")]);
    render(<App auth={auth} />);
    await screen.findByText("What ships first?");
    expect(calls.find((call) => call.path === `${docUrl}/messages`)!.query.has("include_deleted")).toBe(false);
  });

  it("posts a new topic and a reply, and deletes your own message after asking", async () => {
    const calls = open(
      work,
      [m(1, null, "Release plan", "What ships first?"), m(2, "m1", null, "Theirs", { author: "user:other" })],
      (call) => (call.method === "POST" && call.path === `${docUrl}/messages` ? { id: "new" } : undefined),
      (call) => (call.method === "DELETE" ? new Response(null, { status: 204 }) : undefined),
    );
    render(<App auth={auth} />);
    await screen.findByText("Theirs");

    fireEvent.click(screen.getByRole("button", { name: "New topic" }));
    const form = screen.getByRole("form", { name: "New topic" });
    fireEvent.change(within(form).getByLabelText("Topic"), { target: { value: "Lunch" } });
    fireEvent.change(within(form).getByLabelText("Message"), { target: { value: "Pizza?" } });
    fireEvent.click(within(form).getByText("Post topic"));
    await waitFor(() => expect(calls.some((call) => call.method === "POST")).toBe(true));
    expect(calls.find((call) => call.method === "POST")!.body).toEqual({ topic: "Lunch", text: "Pizza?" });

    fireEvent.click(screen.getAllByText("Reply")[0]!);
    fireEvent.change(screen.getByLabelText("Your reply"), { target: { value: "Fish" } });
    fireEvent.click(screen.getByText("Post reply"));
    await waitFor(() => expect(calls.filter((call) => call.method === "POST")).toHaveLength(2));
    expect(calls.filter((call) => call.method === "POST")[1]!.body).toEqual({ parent: "m1", text: "Fish" });

    // Only your own message has a Delete button, and it asks first.
    const deletes = () => screen.queryAllByRole("button", { name: /^Delete message/ });
    expect(deletes()).toHaveLength(1);
    fireEvent.click(deletes()[0]!);
    expect(calls.some((call) => call.method === "DELETE")).toBe(false);
    fireEvent.click(await screen.findByText("Confirm delete"));
    await waitFor(() => expect(calls.some((call) => call.method === "DELETE")).toBe(true));
    expect(calls.find((call) => call.method === "DELETE")!.path).toBe(`${docUrl}/messages/m1`);
  });

  it("lets a reader read and nothing else", async () => {
    open({ ...work, role: "read" }, [m(1, null, "Release plan", "What ships first?")]);
    render(<App auth={auth} />);
    await screen.findByText("What ships first?");
    expect(screen.queryByRole("button", { name: "New topic" })).toBeNull();
    expect(screen.queryByText("Reply")).toBeNull();
    expect(screen.queryAllByRole("button", { name: /^Delete message/ })).toHaveLength(0);
  });

  it("lets a domain admin delete anyone's message", async () => {
    open(admin, [m(1, null, "Release plan", "Theirs", { author: "user:other" })]);
    render(<App auth={auth} />);
    await screen.findByText("Theirs");
    expect(screen.getByRole("button", { name: "Delete message 1" })).toBeTruthy();
  });

  it("marks the message a search result pointed at", async () => {
    history.replaceState(null, "", `/d/${work.id}/doc/${id}?message=m2`);
    open(work, [m(1, null, "Release plan", "What ships first?"), m(2, "m1", null, "The API.")]);
    render(<App auth={auth} />);
    await screen.findByText("The API.");
    const row = globalThis.document.getElementById("message-m2")!;
    expect(row.className).toContain("target");
    expect(row.getAttribute("aria-current")).toBe("true");
    expect(globalThis.document.getElementById("message-m1")!.className).not.toContain("target");
  });
});
