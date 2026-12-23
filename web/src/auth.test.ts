// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

const manager = {
  signinCallback: vi.fn(async () => ({ state: { returnTo: "/d/x" } })),
  getUser: vi.fn(async () => null),
  signinRedirect: vi.fn(async () => {}),
};
vi.mock("oidc-client-ts", () => ({
  UserManager: vi.fn(function () {
    return manager;
  }),
  WebStorageStateStore: vi.fn(),
  InMemoryWebStorage: vi.fn(),
}));

import { createAuth } from "./auth";

const config = { keycloakUrl: "https://kc.test", realm: "r", clientId: "c", apiUrl: "" };

beforeEach(() => vi.clearAllMocks());

describe("createAuth", () => {
  it("uses a dev token without going to Keycloak", async () => {
    const auth = createAuth({ ...config, devToken: "dev-admin" });
    await auth.start();
    expect(await auth.token()).toBe("dev-admin");
    expect(manager.signinRedirect).not.toHaveBeenCalled();
  });

  it("uses the login code once, however often start is called", async () => {
    history.replaceState(null, "", "/?code=abc&state=def");
    const auth = createAuth(config);
    await Promise.all([auth.start(), auth.start()]);
    expect(manager.signinCallback).toHaveBeenCalledTimes(1);
    expect(location.pathname + location.search).toBe("/d/x");
  });

  it("redirects to Keycloak when nobody is signed in, remembering the page", async () => {
    history.replaceState(null, "", "/d/y/search?q=a");
    void createAuth(config).start();
    await vi.waitFor(() => expect(manager.signinRedirect).toHaveBeenCalled());
    expect(manager.signinRedirect).toHaveBeenCalledWith({ state: { returnTo: "/d/y/search?q=a" } });
  });
});
