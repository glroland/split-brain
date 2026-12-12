import { describe, expect, it } from "vitest";
import { lineDiff } from "./diff";

describe("lineDiff", () => {
  it("marks added, removed and kept lines", () => {
    expect(lineDiff("a\nb\nc", "a\nx\nc")).toEqual([
      { kind: "same", text: "a" },
      { kind: "del", text: "b" },
      { kind: "add", text: "x" },
      { kind: "same", text: "c" },
    ]);
  });
  it("handles empty sides", () => {
    expect(lineDiff("", "a")).toEqual([{ kind: "add", text: "a" }]);
    expect(lineDiff("a", "")).toEqual([{ kind: "del", text: "a" }]);
    expect(lineDiff("", "")).toEqual([]);
  });
});
