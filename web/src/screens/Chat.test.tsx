// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { admin, auth, document, stubApi, work } from "../testing";

const id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const chatPath = `/domains/${work.id}/chat`;

const lines = (...events: object[]) =>
  new Response(events.map((event) => JSON.stringify(event)).join("\n") + "\n", { headers: { "Content-Type": "application/x-ndjson" } });

const status = (available: boolean, enabled: boolean) => (call: { method: string; path: string }) =>
  call.method === "GET" && call.path === chatPath ? { available, enabled } : undefined;

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/browse`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

async function openChat() {
  fireEvent.click(await screen.findByLabelText("Open chat"));
}

async function ask(text: string) {
  fireEvent.change(screen.getByLabelText("Message"), { target: { value: text } });
  fireEvent.click(screen.getByText("Send"));
}

describe("the chat window", () => {
  it("is not offered when the server has no model", async () => {
    const calls = stubApi([work], status(false, false));
    render(<App auth={auth} />);
    await waitFor(() => expect(calls.some((c) => c.path === chatPath)).toBe(true));
    expect(screen.queryByLabelText("Open chat")).toBeNull();
  });

  it("says chat is off for the domain, and points an admin to the setting", async () => {
    stubApi([admin], status(true, false));
    render(<App auth={auth} />);
    await openChat();
    expect(screen.getByText("AI chat is off for this domain.")).toBeTruthy();
    expect(screen.queryByLabelText("Message")).toBeNull();
    expect(screen.getByText("Open the chat settings").getAttribute("href")).toBe(`/d/${work.id}/admin/chat`);
  });

  it("does not point a writer to a setting they cannot change", async () => {
    stubApi([work], status(true, false));
    render(<App auth={auth} />);
    await openChat();
    expect(screen.getByText("AI chat is off for this domain.")).toBeTruthy();
    expect(screen.queryByText("Open the chat settings")).toBeNull();
  });

  it("shows the tools the model uses, then its answer, and opens a linked document", async () => {
    const calls = stubApi(
      [work],
      status(true, true),
      (call) => {
        if (call.method === "POST" && call.path === chatPath) {
          return lines(
            { tool: { index: 0, name: "search", arguments: { q: "pelican" }, status: "running" } },
            { tool: { index: 0, name: "search", arguments: { q: "pelican" }, status: "done" } },
            { text: "The plan is [Plan](birds/plan.md). **Bring** binoculars." },
            { done: true },
          );
        }
      },
      (call) => {
        if (call.path === `/domains/${work.id}/documents` && call.query.get("prefix") === "birds/plan.md") {
          return { items: [{ id, path: "birds/plan.md", title: "Plan", type: "markdown", status: null, created: "", updated: "", updated_by: "", version: "v" }] };
        }
      },
    );
    render(<App auth={auth} />);
    await openChat();
    await ask("where are the pelicans?");

    expect(await screen.findByText("Searching for “pelican”")).toBeTruthy();
    const link = await screen.findByText("Plan");
    expect(screen.getByText("Bring").tagName).toBe("STRONG");
    expect(screen.getByText("where are the pelicans?")).toBeTruthy();
    const post = calls.find((c) => c.method === "POST" && c.path === chatPath)!;
    expect(post.body).toEqual({ message: "where are the pelicans?", history: [] });

    fireEvent.click(link);
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
  });

  it("opens a linked document of any type, and does not offer to create a missing file", async () => {
    stubApi(
      [work],
      status(true, true),
      (call) => (call.method === "POST" ? lines({ text: "See [the PDF](files/plan.pdf) or [a sheet](files/gone.csv)." }, { done: true }) : undefined),
      (call) => {
        if (call.path !== `/domains/${work.id}/documents`) return;
        const path = call.query.get("prefix");
        return { items: path === "files/plan.pdf" ? [{ id, path, title: "Plan", type: "pdf", status: null, created: "", updated: "", updated_by: "", version: "v" }] : [] };
      },
    );
    render(<App auth={auth} />);
    await openChat();
    await ask("files?");
    fireEvent.click(await screen.findByText("a sheet"));
    expect(await screen.findByText("files/gone.csv does not exist.")).toBeTruthy();
    expect(location.pathname).toBe(`/d/${work.id}/browse`);
    fireEvent.click(screen.getByText("the PDF"));
    await waitFor(() => expect(location.pathname).toBe(`/d/${work.id}/doc/${id}`));
  });

  it("sends the conversation so far, and the document that is open", async () => {
    history.replaceState(null, "", `/d/${work.id}/doc/${id}`);
    let answer = 0;
    const calls = stubApi([work], status(true, true), (call) => {
      if (call.path === `/domains/${work.id}/documents/${id}`) return document(id, "birds/plan.md", "Plan", "Binoculars.");
      if (call.method === "POST" && call.path === chatPath) {
        answer += 1;
        return lines({ text: `Answer ${answer}` }, { done: true });
      }
    });
    render(<App auth={auth} />);
    await openChat();
    expect(await screen.findByText("About Plan")).toBeTruthy();
    await ask("first");
    await screen.findByText("Answer 1");
    await ask("second");
    await screen.findByText("Answer 2");
    const posts = calls.filter((c) => c.method === "POST" && c.path === chatPath);
    expect(posts[0]!.body).toEqual({ message: "first", history: [], document: id });
    expect(posts[1]!.body).toEqual({
      message: "second",
      history: [{ role: "user", text: "first" }, { role: "assistant", text: "Answer 1" }],
      document: id,
    });
  });

  it("keeps the conversation when the window is closed, and clears it on request", async () => {
    stubApi([work], status(true, true), (call) => (call.method === "POST" ? lines({ text: "Hi there" }, { done: true }) : undefined));
    render(<App auth={auth} />);
    await openChat();
    await ask("hello");
    await screen.findByText("Hi there");
    fireEvent.click(screen.getByLabelText("Close chat", { selector: ".chat-launcher" }));
    await openChat();
    expect(screen.getByText("Hi there")).toBeTruthy();
    fireEvent.click(screen.getByText("Clear"));
    expect(screen.queryByText("Hi there")).toBeNull();
    expect(screen.getByText(/Ask about the documents in Work/)).toBeTruthy();
  });

  it("shows a failure from the model, and one from the server", async () => {
    let n = 0;
    stubApi([work], status(true, true), (call) => {
      if (call.method !== "POST" || call.path !== chatPath) return;
      n += 1;
      return n === 1
        ? lines({ error: "the model could not be reached" })
        : new Response(JSON.stringify({ title: "Chat Disabled", status: 403, detail: "AI chat is off for this domain" }), {
            status: 403,
            headers: { "Content-Type": "application/problem+json" },
          });
    });
    render(<App auth={auth} />);
    await openChat();
    await ask("one");
    expect((await screen.findByRole("alert")).textContent).toBe("the model could not be reached");
    await ask("two");
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("Chat Disabled"));
  });

  it("says so when an answer ends without finishing", async () => {
    stubApi([work], status(true, true), (call) => (call.method === "POST" ? lines({ text: "Half an ans" }) : undefined));
    render(<App auth={auth} />);
    await openChat();
    await ask("go");
    expect((await screen.findByRole("alert")).textContent).toBe("The answer was cut short.");
  });
});

describe("the chat setting", () => {
  it("lets a domain admin turn chat on, and says when the server has no model", async () => {
    history.replaceState(null, "", `/d/${work.id}/admin/chat`);
    let enabled = false;
    const calls = stubApi([admin], (call) => {
      if (call.path !== chatPath) return;
      if (call.method === "PUT") enabled = (call.body as { enabled: boolean }).enabled;
      return { available: true, enabled };
    });
    render(<App auth={auth} />);
    const box = (await screen.findByLabelText(/Allow AI chat in Work/)) as HTMLInputElement;
    expect(box.checked).toBe(false);
    fireEvent.click(box);
    await waitFor(() => expect(box.checked).toBe(true));
    expect(calls.find((c) => c.method === "PUT")?.body).toEqual({ enabled: true });
  });

  it("explains that no model is set up", async () => {
    history.replaceState(null, "", `/d/${work.id}/admin/chat`);
    stubApi([admin], status(false, false));
    render(<App auth={auth} />);
    expect(await screen.findByText(/no language model set up/)).toBeTruthy();
  });

  it("is for a domain admin only", async () => {
    history.replaceState(null, "", `/d/${work.id}/admin/chat`);
    stubApi([work], status(true, false));
    render(<App auth={auth} />);
    expect(await screen.findByText("Only a domain admin can open this screen.")).toBeTruthy();
  });
});
