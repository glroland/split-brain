import { describe, expect, it } from "vitest";
import { formatJson, yamlProblems } from "./lint";

describe("yamlProblems", () => {
  it("finds nothing in good or empty YAML, including several documents", () => {
    expect(yamlProblems("")).toEqual([]);
    expect(yamlProblems("  \n")).toEqual([]);
    expect(yamlProblems("name: widget\nitems:\n  - a\n  - b\n")).toEqual([]);
    expect(yamlProblems("a: 1\n---\nb: 2\n")).toEqual([]);
  });

  it("points at a syntax error", () => {
    const text = "name: widget\n  bad: indent\nother: [1, 2\n";
    const found = yamlProblems(text);
    expect(found.length).toBeGreaterThan(0);
    for (const one of found) {
      expect(one.severity).toBe("error");
      expect(one.from).toBeLessThanOrEqual(one.to);
      expect(one.to).toBeLessThanOrEqual(text.length);
      expect(one.message).not.toContain("\n");
    }
  });

  it("finds a duplicate key", () => {
    expect(yamlProblems("a: 1\na: 2\n").map((one) => one.message)).toEqual([expect.stringMatching(/unique|duplicate/i)]);
  });
});

describe("formatJson", () => {
  it("lays JSON out with two spaces and a final newline", () => {
    expect(formatJson('{"a":1,"b":[1,2],"c":{"d":null}}')).toEqual({
      text: '{\n  "a": 1,\n  "b": [\n    1,\n    2\n  ],\n  "c": {\n    "d": null\n  }\n}\n',
    });
  });

  it("explains why text is not JSON", () => {
    const answer = formatJson('{"a": }');
    expect("error" in answer && answer.error.length > 0).toBe(true);
  });

  it("leaves an empty text as an error rather than inventing content", () => {
    expect("error" in formatJson("")).toBe(true);
  });
});
