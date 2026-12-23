// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, stubApi, summary, work } from "../testing";

const hit = (id: string, title: string, snippet = "") => ({ ...summary(id, `${id}.md`, title), snippet });
const tags = { items: [{ tag: "architecture", count: 3 }, { tag: "house", count: 1 }] };

beforeEach(() => history.replaceState(null, "", `/d/${work.id}/search`));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Search", () => {
  it("links a forum hit to the message that matched", async () => {
    stubApi([work], (call) => {
      if (call.path.endsWith("/tags")) return tags;
      if (call.path.endsWith("/search")) {
        return { items: [{ ...hit("f", "Standup", "The pelican is stuck"), type: "forum", message: "m7" }, hit("a", "Plain")] };
      }
    });
    history.replaceState(null, "", `/d/${work.id}/search?q=pelican`);
    render(<App auth={auth} />);
    expect((await screen.findByText("Standup")).getAttribute("href")).toBe(`/d/${work.id}/doc/f?message=m7`);
    expect(screen.getByText("Plain").getAttribute("href")).toBe(`/d/${work.id}/doc/a`);
  });

  it("searches by words and shows snippets as text", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path.endsWith("/tags")) return tags;
      if (call.path.endsWith("/search")) {
        return call.query.get("q") ? { items: [hit("a", "Storage decision", "<b>use</b> git")] } : { items: [] };
      }
    });
    render(<App auth={auth} />);
    await screen.findByText(/then search/);
    expect(calls.some((call) => call.path.endsWith("/search"))).toBe(false);
    fireEvent.change(screen.getByLabelText("Words"), { target: { value: "storage" } });
    fireEvent.click(screen.getByText("Search", { selector: "button" }));
    expect(await screen.findByText("Storage decision")).toBeTruthy();
    expect(screen.getByText("<b>use</b> git")).toBeTruthy();
    expect(location.search).toBe("?q=storage");
    expect(calls.at(-1)?.query.get("q")).toBe("storage");
  });

  it("filters by tags from the list, with match and status, kept in the address", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path.endsWith("/tags")) return tags;
      if (call.path.endsWith("/search")) return { items: [] };
    });
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByRole("button", { name: "architecture 3" }));
    await waitFor(() => expect(location.search).toBe("?tag=architecture"));
    fireEvent.click(await screen.findByRole("button", { name: "house 1" }));
    await waitFor(() => expect(location.search).toBe("?tag=architecture&tag=house"));
    fireEvent.change(screen.getByLabelText("Status"), { target: { value: "verified" } });
    fireEvent.change(screen.getByLabelText("Tags match"), { target: { value: "any" } });
    fireEvent.click(screen.getByText("Search", { selector: "button" }));
    await waitFor(() => expect(location.search).toContain("status=verified"));
    const last = calls.filter((c) => c.path.endsWith("/search")).at(-1)!;
    expect(last.query.getAll("tag")).toEqual(["architecture", "house"]);
    expect(last.query.get("match")).toBe("any");
    expect(last.query.get("status")).toBe("verified");
  });

  it("removes a tag from the search", async () => {
    history.replaceState(null, "", `/d/${work.id}/search?tag=a&tag=b`);
    stubApi([work], (call) => (call.path.endsWith("/folders") ? undefined : { items: [] }));
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByLabelText("Remove a from the search"));
    await waitFor(() => expect(location.search).toBe("?tag=b"));
  });

  it("pages with the cursor", async () => {
    const calls = stubApi([work], (call) => {
      if (call.path.endsWith("/tags")) return { items: [] };
      if (call.path.endsWith("/search")) {
        return call.query.get("cursor") ? { items: [hit("b", "Second")] } : { items: [hit("a", "First")], next: "50" };
      }
    });
    history.replaceState(null, "", `/d/${work.id}/search?q=x`);
    render(<App auth={auth} />);
    await screen.findByText("First");
    fireEvent.click(screen.getByText("More results"));
    expect(await screen.findByText("Second")).toBeTruthy();
    expect(screen.getByText("First")).toBeTruthy();
    expect(calls.at(-1)?.query.get("cursor")).toBe("50");
  });

  it("says why an archived domain cannot be searched", async () => {
    stubApi([work], (call) =>
      call.path.endsWith("/folders")
        ? undefined
        : call.path.endsWith("/search")
        ? new Response(JSON.stringify({ title: "Conflict", status: 409, detail: "an archived domain is left out of search" }), { status: 409 })
        : { items: [] },
    );
    history.replaceState(null, "", `/d/${work.id}/search?q=x`);
    render(<App auth={auth} />);
    expect((await screen.findByRole("alert")).textContent).toContain("archived domain is left out of search");
  });
});
