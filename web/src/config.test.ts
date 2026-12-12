import { afterEach, describe, expect, it, vi } from "vitest";
import { loadConfig } from "./config";

function serve(body: unknown) {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(body))));
}

describe("loadConfig", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("takes the API's own address, without a trailing slash", async () => {
    serve({ keycloakUrl: "https://k/", realm: "r", clientId: "c", apiUrl: "https://api.example.com/" });
    expect(await loadConfig()).toEqual({
      keycloakUrl: "https://k",
      realm: "r",
      clientId: "c",
      apiUrl: "https://api.example.com",
    });
  });

  it("uses the page's own host when there is no API address", async () => {
    serve({ keycloakUrl: "https://k", realm: "r", clientId: "c" });
    expect((await loadConfig()).apiUrl).toBe("");
  });

  it("refuses an API address that is not text", async () => {
    serve({ keycloakUrl: "https://k", realm: "r", clientId: "c", apiUrl: 5 });
    await expect(loadConfig()).rejects.toThrow("apiUrl");
  });
});
