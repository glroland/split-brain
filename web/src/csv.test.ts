import { describe, expect, it } from "vitest";
import { formatCsv, parseCsv, prettyJson, widthOf, withCell, withColumn, withoutColumn, withoutRow, withRow } from "./csv";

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

describe("formatCsv", () => {
  it("quotes only the fields that need it", () => {
    expect(formatCsv([["a", "b,c", 'say "hi"', "one\ntwo", ""]])).toBe('a,"b,c","say ""hi""","one\ntwo",\n');
  });

  it("round-trips what it reads, keeping the line ending and the final newline", () => {
    for (const text of ["a,b\n1,2\n", "a,b\r\n1,2\r\n", "a,b\n1,2", '"a,b","c"\n', "a,,c\n,,\n"]) {
      const out = formatCsv(parseCsv(text), text);
      expect(parseCsv(out)).toEqual(parseCsv(text));
    }
    expect(formatCsv(parseCsv("a,b\r\n1,2\r\n"), "a,b\r\n1,2\r\n")).toBe("a,b\r\n1,2\r\n");
    expect(formatCsv(parseCsv("a,b\n1,2"), "a,b\n1,2")).toBe("a,b\n1,2");
  });

  it("is empty for no rows", () => {
    expect(formatCsv([])).toBe("");
  });
});

describe("editing rows", () => {
  const rows = [["a", "b"], ["1"]];

  it("changes a cell, filling out a short row to reach it", () => {
    expect(withCell(rows, 1, 1, "x")).toEqual([["a", "b"], ["1", "x"]]);
    expect(withCell(rows, 0, 0, "z")).toEqual([["z", "b"], ["1"]]);
    expect(rows).toEqual([["a", "b"], ["1"]]);
  });

  it("adds rows and columns as wide as the table", () => {
    expect(widthOf(rows)).toBe(2);
    expect(withRow(rows)).toEqual([["a", "b"], ["1"], ["", ""]]);
    expect(withColumn(rows)).toEqual([["a", "b", ""], ["1", "", ""]]);
    expect(withColumn([])).toEqual([[""]]);
    expect(withRow([])).toEqual([[""]]);
  });

  it("removes rows and columns, and the last column leaves nothing", () => {
    expect(withoutRow(rows, 0)).toEqual([["1"]]);
    expect(withoutColumn(rows, 0)).toEqual([["b"], []]);
    expect(withoutColumn([["a"], ["b"]], 0)).toEqual([]);
  });
});

describe("tab separated", () => {
  it("reads and writes with a tab, quoting a cell that holds one", () => {
    expect(parseCsv("a\tb,c\n1\t2\n", "\t")).toEqual([["a", "b,c"], ["1", "2"]]);
    expect(formatCsv([["a", "b,c"], ["x\ty", "2"]], "", "\t")).toBe('a\tb,c\n"x\ty"\t2\n');
    expect(parseCsv(formatCsv([["x\ty", "z"]], "", "\t"), "\t")).toEqual([["x\ty", "z"]]);
  });
});
