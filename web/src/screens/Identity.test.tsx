// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { auth, stubApi, systemAdmin, work } from "../testing";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const noContent = () => new Response(null, { status: 204 });

describe("deleting a domain", () => {
  it("is offered for an archived domain and needs its name", async () => {
    history.replaceState(null, "", "/system/domains");
    const listed = [work, { ...work, id: "gone", name: "Old", archived: true }];
    const calls = stubApi(systemAdmin([]), (call) =>
      call.method === "DELETE" ? noContent() : call.path === "/domains" ? listed : undefined,
    );
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByText("Delete permanently"));
    expect(screen.getAllByText("Archive")).toHaveLength(1);
    const confirm = screen.getByText("Delete for good") as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Type the domain's name to confirm"), { target: { value: "Old" } });
    fireEvent.click(confirm);
    await waitFor(() => expect(calls.find((c) => c.method === "DELETE")?.query.get("name")).toBe("Old"));
  });
});

describe("resetting a sign-in", () => {
  it("is done on the Users tab, after confirming", async () => {
    history.replaceState(null, "", "/system/users");
    const users = [{ email: "ann@example.com", linked: true }, { email: "bo@example.com", linked: false }];
    const calls = stubApi(systemAdmin([]), (call) =>
      call.method === "DELETE" ? noContent() : call.path === "/users" ? users : undefined,
    );
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByRole("button", { name: "Reset sign-in of ann@example.com" }));
    expect(screen.queryByRole("button", { name: "Reset sign-in of bo@example.com" })).toBeNull();
    fireEvent.click(screen.getByText("Confirm reset"));
    await waitFor(() => expect(calls.find((c) => c.method === "DELETE")?.query.get("email")).toBe("ann@example.com"));
  });

  it("is not on a domain's member list", async () => {
    history.replaceState(null, "", `/system/domains/${work.id}`);
    const members = [{ email: "ann@example.com", agent: null, role: "read", signed_in: true }];
    stubApi(systemAdmin([]), (call) =>
      call.path === "/domains" ? [work] : call.path.endsWith("/members") ? members : undefined,
    );
    render(<App auth={auth} />);
    await screen.findByRole("button", { name: "Remove ann@example.com" });
    expect(screen.queryByRole("button", { name: /Reset sign-in/ })).toBeNull();
  });
});
