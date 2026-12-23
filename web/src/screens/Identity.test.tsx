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
  it("is for a system admin, after confirming", async () => {
    history.replaceState(null, "", `/system/domains/${work.id}`);
    const members = [{ email: "ann@example.com", agent: null, role: "read", signed_in: true }];
    const calls = stubApi(systemAdmin([]), (call) =>
      call.method === "DELETE" ? noContent() : call.path === "/domains" ? [work] : call.path.endsWith("/members") ? members : undefined,
    );
    render(<App auth={auth} />);
    fireEvent.click(await screen.findByRole("button", { name: "Reset sign-in" }));
    fireEvent.click(screen.getByText("Confirm reset"));
    await waitFor(() => expect(calls.find((c) => c.method === "DELETE")?.path).toBe("/users/sign-ins"));
  });
});
