import { describe, expect, it } from "vitest";
import { parseCsv, prettyJson } from "./csv";

describe("parseCsv", () => {
  it("splits rows and fields", () => {
    expect(parseCsv("a,b\n1,2\n")).toEqual([["a", "b"], ["1", "2"]]);
    expect(parseCsv("a,b\r\n1,2")).toEqual([["a", "b"], ["1", "2"]]);
  });

  it("reads quoted fields, with commas, quotes and line breaks inside", () => {
    expect(parseCsv('"a,b","say ""hi""","one\ntwo"\n')).toEqual([["a,b", 'say "hi"', "one\ntwo"]]);
  });

  it("keeps empty fields and gives nothing for empty text", () => {
    expect(parseCsv("a,,c\n")).toEqual([["a", "", "c"]]);
    expect(parseCsv("")).toEqual([]);
  });
});

describe("prettyJson", () => {
  it("indents JSON and leaves anything else alone", () => {
    expect(prettyJson('{"a":[1,2]}')).toBe('{\n  "a": [\n    1,\n    2\n  ]\n}');
    expect(prettyJson("{not json")).toBe("{not json");
  });
});
