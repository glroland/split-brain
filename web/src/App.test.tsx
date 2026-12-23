// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { auth, emptyFolder, home, stubApi, work } from "./testing";

beforeEach(() => history.replaceState(null, "", "/"));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("App", () => {
  it("signs in, then opens the first domain with its name showing", async () => {
    const calls = stubApi([work, home], emptyFolder);
    render(<App auth={auth} />);
    expect(await screen.findByText("This folder has no documents.")).toBeTruthy();
    expect(location.pathname).toBe(`/d/${work.id}`);
    expect(screen.getByText("a@example.com")).toBeTruthy();
    expect(screen.getByRole("button", { name: `Domain: ${work.name}` })).toBeTruthy();
    expect(calls[0]?.path).toBe("/me");
    expect(calls[0]?.headers.Authorization).toBe("Bearer token");
  });

  it("switches domain", async () => {
    const calls = stubApi([work, home], emptyFolder);
    render(<App auth={auth} />);
    await screen.findByText("This folder has no documents.");
    fireEvent.click(screen.getByRole("button", { name: `Domain: ${work.name}` }));
    expect(screen.getByRole("menuitemradio", { name: work.name }).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("menuitemradio", { name: home.name }));
    await screen.findByRole("button", { name: `Domain: ${home.name}` });
    expect(calls.some((call) => call.path === `/domains/${home.id}/folders`)).toBe(true);
  });

  it("sends an unknown domain in the address to the first one", async () => {
    history.replaceState(null, "", "/d/33333333-3333-4333-8333-333333333333");
    stubApi([work], emptyFolder);
    render(<App auth={auth} />);
    await screen.findByText("This folder has no documents.");
    expect(location.pathname).toBe(`/d/${work.id}`);
  });

  it("says so when there is no domain", async () => {
    stubApi([]);
    render(<App auth={auth} />);
    expect(await screen.findByText(/no access to any domain/)).toBeTruthy();
  });

  it("reports a sign-in failure", async () => {
    stubApi([]);
    render(<App auth={{ ...auth, start: async () => Promise.reject(new Error("keycloak is down")) }} />);
    expect((await screen.findByRole("alert")).textContent).toContain("keycloak is down");
  });

  it("signs out", async () => {
    stubApi([work], emptyFolder);
    const signOut = vi.fn(async () => {});
    render(<App auth={{ ...auth, signOut }} />);
    await screen.findByText("This folder has no documents.");
    fireEvent.click(screen.getByText("Sign out"));
    expect(signOut).toHaveBeenCalled();
  });
});
