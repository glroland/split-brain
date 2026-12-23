// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { admin, auth, home, stubApi, systemAdmin, work } from "../testing";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("domain admin", () => {
  beforeEach(() => history.replaceState(null, "", `/d/${work.id}/admin`));
  const members = [
    { email: "ann@example.com", agent: null, role: "read-write", signed_in: true },
    { email: "new@example.com", agent: null, role: "read", signed_in: false },
    { email: null, agent: "bot", role: "read", signed_in: false },
  ];
  const membersUrl = `/domains/${work.id}/members`;
  const candidatesUrl = `/domains/${work.id}/candidates`;
  const candidates = (call: { path: string; query: URLSearchParams }) =>
    call.path === candidatesUrl
      ? { agents: [{ name: "helper", client_id: "split-brain-agent-helper", enabled: true, connected: false }], people: [], known: call.query.has("email") ? false : null }
      : undefined;

  it("is hidden from members who are not admins", async () => {
    stubApi([work]);
    render(<App auth={auth} />);
    await screen.findByText(/Only a domain admin/);
    expect(screen.queryByText("Admin", { selector: "a" })).toBeNull();
  });

  it("lists members, changes a role, adds and removes", async () => {
    const calls = stubApi([admin], (call) => (call.path === membersUrl && call.method === "GET" ? members : undefined), candidates, (call) => (call.method === "PUT" ? new Response(null, { status: 200 }) : call.method === "DELETE" ? new Response(null, { status: 204 }) : undefined));
    render(<App auth={auth} />);
    expect(await screen.findByText("ann@example.com")).toBeTruthy();
    expect(screen.getByText("waiting for first sign-in")).toBeTruthy();
    expect(screen.getByText("agent:bot")).toBeTruthy();

    fireEvent.change(screen.getByLabelText("Role of ann@example.com"), { target: { value: "admin" } });
    await waitFor(() => expect(calls.find((c) => c.method === "PUT")?.body).toEqual({ email: "ann@example.com", role: "admin" }));

    fireEvent.change(screen.getByLabelText("Who"), { target: { value: " Cy@Example.com " } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect((await screen.findByRole("alert")).textContent).toContain("never signed in");
    expect(calls.filter((c) => c.method === "PUT")).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Add anyway" }));
    await waitFor(() => expect(calls.filter((c) => c.method === "PUT")[1]?.body).toEqual({ email: "Cy@Example.com", role: "read" }));

    fireEvent.click(screen.getByRole("button", { name: "Remove agent:bot" }));
    fireEvent.click(screen.getByText("Confirm remove"));
    await waitFor(() => expect(calls.find((c) => c.method === "DELETE")?.query.get("agent")).toBe("bot"));
  });

  it("never offers admin to an agent", async () => {
    stubApi([admin], (call) => (call.path === membersUrl ? members : undefined));
    render(<App auth={auth} />);
    await screen.findByText("agent:bot");
    const botRole = screen.getByLabelText("Role of agent:bot");
    expect(within(botRole).queryByText("Domain admin")).toBeNull();
    fireEvent.change(screen.getByLabelText("Add"), { target: { value: "agent" } });
    expect(within(screen.getByLabelText("Can")).queryByText("Domain admin")).toBeNull();
  });

  it("shows the API's reason when a role change is refused", async () => {
    stubApi([admin], (call) => (call.path === membersUrl && call.method === "GET" ? members : undefined), candidates, (call) => (call.method === "PUT" ? new Response(JSON.stringify({ title: "Bad Request", status: 400, detail: "that agent is not registered" }), { status: 400 }) : undefined));
    render(<App auth={auth} />);
    await screen.findByText("agent:bot");
    fireEvent.change(screen.getByLabelText("Add"), { target: { value: "agent" } });
    await screen.findByRole("option", { name: "helper" });
    fireEvent.change(screen.getByLabelText("Who"), { target: { value: "helper" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect((await screen.findByRole("alert")).textContent).toContain("not registered");
  });

  it("filters the change list and links to each document's history", async () => {
    history.replaceState(null, "", `/d/${work.id}/admin/changes`);
    const calls = stubApi([admin], (call) =>
      call.path.endsWith("/changes")
        ? { items: [
            { seq: 5, at: "2026-12-11T10:00:00Z", actor: "agent:bot", via: null, document: "d1", kind: "update", title: "Plan", reason: "tidy", commit: "c", removed: false },
            { seq: 4, at: "2026-12-10T10:00:00Z", actor: "user:1", via: null, document: "d2", kind: "create", title: "", reason: null, commit: null, removed: true },
          ] }
        : undefined,
    );
    render(<App auth={auth} />);
    expect(await screen.findByText("Plan")).toBeTruthy();
    expect(screen.getByText("removed for good")).toBeTruthy();
    expect(screen.getByText("Plan").getAttribute("href")).toBe(`/d/${work.id}/history/d1`);
    fireEvent.change(screen.getByLabelText("From"), { target: { value: "2026-12-01" } });
    fireEvent.change(screen.getByLabelText("Author, such as agent:name"), { target: { value: "agent:bot" } });
    fireEvent.click(screen.getByText("Filter"));
    await waitFor(() => expect(calls.at(-1)?.query.get("author")).toBe("agent:bot"));
    expect(calls.at(-1)?.query.get("after")).toBe("2026-12-01");
  });

  it("shows the audit log and pages it with before", async () => {
    history.replaceState(null, "", `/d/${work.id}/admin/audit`);
    const entry = (seq: number) => ({ seq, at: "2026-12-11T10:00:00Z", actor: "user:1", event: "role.granted", target: `p${seq}@example.com`, detail: "read" });
    const calls = stubApi([admin], (call) => {
      if (!call.path.endsWith("/audit")) return undefined;
      return call.query.get("before") ? { items: [entry(1)] } : { items: [entry(3), entry(2)], next: 2 };
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("p3@example.com")).toBeTruthy();
    fireEvent.click(screen.getByText("Older entries"));
    expect(await screen.findByText("p1@example.com")).toBeTruthy();
    expect(calls.at(-1)?.query.get("before")).toBe("2");
  });
});

describe("system admin", () => {
  const domains = [
    { id: work.id, name: "Work", colour: "#1d4ed8", archived: false, role: null },
    { id: home.id, name: "Old", colour: "#facc15", archived: true, role: null },
  ];

  it("goes to the system screens when it holds no role anywhere", async () => {
    history.replaceState(null, "", "/");
    stubApi(systemAdmin([]), (call) => (call.path === "/domains" ? domains : undefined));
    render(<App auth={auth} />);
    expect(await screen.findByText("Archive")).toBeTruthy();
    expect(location.pathname).toBe("/system");
  });

  it("creates, renames and archives domains, and refreshes who you are", async () => {
    history.replaceState(null, "", "/system/domains");
    const calls = stubApi(systemAdmin([]), (call) => {
      if (call.path === "/domains" && call.method === "GET") return domains;
      if (call.path === "/domains" && call.method === "POST") return new Response(JSON.stringify({}), { status: 201 });
      if (call.method === "PATCH") return {};
    });
    render(<App auth={auth} />);
    await screen.findByText("Old");
    expect(screen.getByText("archived")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Name", { selector: "input" }), { target: { value: "Ideas" } });
    fireEvent.click(screen.getByText("Create"));
    await waitFor(() => expect(calls.find((c) => c.method === "POST")?.body).toEqual({ name: "Ideas" }));
    fireEvent.click(screen.getAllByText("Archive")[0]!);
    await waitFor(() => expect(calls.find((c) => c.method === "PATCH")?.body).toEqual({ archived: true }));
    fireEvent.click(screen.getByText("Restore"));
    await waitFor(() => expect(calls.filter((c) => c.method === "PATCH")[1]?.body).toEqual({ archived: false }));
    expect(calls.filter((c) => c.path === "/me").length).toBeGreaterThan(1);
  });

  it("assigns roles in a domain it holds no role in", async () => {
    history.replaceState(null, "", `/system/domains/${work.id}`);
    stubApi(systemAdmin([]), (call) => {
      if (call.path === "/domains") return domains;
      if (call.path === `/domains/${work.id}/members`) return [{ email: "ann@example.com", agent: null, role: "read", signed_in: true }];
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("ann@example.com")).toBeTruthy();
    expect(screen.getByText("Work")).toBeTruthy();
  });

  it("registers, disables and removes agents", async () => {
    history.replaceState(null, "", "/system/agents");
    const calls = stubApi(systemAdmin([]), (call) => {
      if (call.path === "/agents" && call.method === "GET") return [{ name: "bot", client_id: "split-brain-agent-bot", enabled: true }];
      if (call.method === "POST") return new Response(JSON.stringify({}), { status: 201 });
      if (call.method === "PATCH") return {};
      if (call.method === "DELETE") return new Response(null, { status: 204 });
    });
    render(<App auth={auth} />);
    await screen.findByText("split-brain-agent-bot");
    fireEvent.change(screen.getByLabelText(/Name \(lower case/), { target: { value: "scribe" } });
    fireEvent.click(screen.getByText("Register"));
    await waitFor(() => expect(calls.find((c) => c.method === "POST")?.body).toEqual({ name: "scribe" }));
    fireEvent.click(screen.getByText("Disable"));
    await waitFor(() => expect(calls.find((c) => c.method === "PATCH")?.body).toEqual({ enabled: false }));
    fireEvent.click(screen.getByText("Remove"));
    expect(calls.some((c) => c.method === "DELETE")).toBe(false);
    fireEvent.click(screen.getByText("Confirm remove"));
    await waitFor(() => expect(calls.find((c) => c.method === "DELETE")?.path).toBe("/agents/bot"));
  });

  it("shows backup status, and flags a failure", async () => {
    history.replaceState(null, "", "/system/backups");
    stubApi(systemAdmin([]), (call) =>
      call.path === "/backups"
        ? {
            configured: true, encrypted: true, schedule: "02:00", retention_days: 30, last_run: "2026-12-11T02:00:00Z", failing: true,
            targets: [
              { kind: "system", id: null, name: null, last_success: "2026-12-11T02:00:00Z", failure: null },
              { kind: "domain", id: work.id, name: "Work", last_success: null, failure: { at: "2026-12-11T02:00:05Z", detail: "share is full" } },
            ],
          }
        : undefined,
    );
    render(<App auth={auth} />);
    expect((await screen.findByRole("alert")).textContent).toContain("failed");
    expect(screen.getByText(/share is full/)).toBeTruthy();
    expect(screen.getByText("Domain Work")).toBeTruthy();
    expect(screen.getByText(/Encrypted/)).toBeTruthy();
  });

  it("says when backups are not set up", async () => {
    history.replaceState(null, "", "/system/backups");
    stubApi(systemAdmin([]), (call) =>
      call.path === "/backups" ? { configured: false, encrypted: false, schedule: null, retention_days: null, last_run: null, failing: false, targets: [] } : undefined,
    );
    render(<App auth={auth} />);
    expect((await screen.findByRole("alert")).textContent).toContain("not set up");
  });

  it("names domains in the system audit log", async () => {
    history.replaceState(null, "", "/system/audit");
    stubApi(systemAdmin([]), (call) => {
      if (call.path === "/domains") return domains;
      if (call.path === "/audit") return { items: [{ seq: 1, at: "2026-12-11T10:00:00Z", actor: "user:1", event: "role.changed", target: work.id, detail: "read" }] };
    });
    render(<App auth={auth} />);
    expect(await screen.findByText("Work", { selector: "td" })).toBeTruthy();
  });

  it("hides the system screens from everyone else", async () => {
    history.replaceState(null, "", "/system");
    stubApi([work], (call) => (call.path.endsWith("/folders") ? { path: "", folders: [], documents: [] } : undefined));
    render(<App auth={auth} />);
    expect(await screen.findByText(/Only a system admin/)).toBeTruthy();
    expect(screen.queryByText("System", { selector: "a" })).toBeNull();
  });
});
