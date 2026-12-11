// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function stubFetch(result: () => Promise<Response>) {
  const fetch = vi.fn(result);
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

describe("App", () => {
  it("reports a healthy API", async () => {
    const fetch = stubFetch(async () => Response.json({ status: "ok" }));
    render(<App />);
    expect(await screen.findByText("The API is running.")).toBeTruthy();
    expect(fetch).toHaveBeenCalledWith("/api/v1/health", expect.anything());
  });

  it.each([
    ["an error status", async () => new Response("", { status: 503 })],
    ["an unexpected body", async () => Response.json({ status: "starting" })],
    ["a page that is not JSON", async () => new Response("<html></html>")],
    ["a network failure", async () => Promise.reject(new TypeError("offline"))],
  ])("reports %s as unavailable", async (_case, result) => {
    stubFetch(result);
    render(<App />);
    expect(await screen.findByText("The API is unavailable.")).toBeTruthy();
  });
});
