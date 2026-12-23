import { describe, expect, it } from "vitest";
import { match } from "./router";

describe("match", () => {
  it("reads named parts and a remainder", () => {
    expect(match("/d/:domain", "/d/abc")).toEqual({ domain: "abc" });
    expect(match("/d/:domain/browse/*path", "/d/abc/browse/a%20b/c")).toEqual({ domain: "abc", path: "a b/c" });
    expect(match("/d/:domain/browse/*path", "/d/abc/browse")).toEqual({ domain: "abc", path: "" });
  });
  it("rejects other shapes", () => {
    expect(match("/d/:domain", "/d")).toBeNull();
    expect(match("/d/:domain", "/d/abc/more")).toBeNull();
    expect(match("/d/:domain", "/x/abc")).toBeNull();
  });
});
