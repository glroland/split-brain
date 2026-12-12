// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { formatJson, jsonlProblems, xmlProblems, yamlProblems } from "./lint";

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

describe("jsonlProblems", () => {
  it("accepts one JSON value per line, blank lines and no final newline", () => {
    expect(jsonlProblems('{"a":1}\n\n[1,2]\n"x"')).toEqual([]);
    expect(jsonlProblems("")).toEqual([]);
  });

  it("marks each bad line, whole, and names its number", () => {
    const found = jsonlProblems('{"a":1}\n{oops\n{"b":2}\nnope');
    expect(found.map((one) => [one.from, one.to])).toEqual([[8, 13], [22, 26]]);
    expect(found[0]!.message).toMatch(/^Line 2: /);
    expect(found[1]!.message).toMatch(/^Line 4: /);
  });
});

describe("xmlProblems", () => {
  it("accepts well-formed and empty XML", () => {
    expect(xmlProblems("")).toEqual([]);
    expect(xmlProblems('<?xml version="1.0"?><a x="1"><b/>text</a>')).toEqual([]);
  });

  it("marks a mismatched tag somewhere inside the text", () => {
    const text = "<a>\n  <b>\n</a>\n";
    const found = xmlProblems(text);
    expect(found).toHaveLength(1);
    expect(found[0]!.severity).toBe("error");
    expect(found[0]!.from).toBeLessThanOrEqual(text.length);
    expect(found[0]!.message.length).toBeGreaterThan(0);
  });
});
