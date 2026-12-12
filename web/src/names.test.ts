import { describe, expect, it } from "vitest";
import { isTableKind, isTextKind, kindOf, languageFor } from "./names";

describe("kindOf", () => {
  it("knows the text types by extension, any case", () => {
    for (const [path, kind] of [
      ["a.md", "markdown"], ["a.TSV", "tsv"], ["a.ndjson", "jsonl"], ["a.rss", "xml"], ["a.htm", "html"],
      ["a.css", "css"], ["a.toml", "toml"], ["a.properties", "config"], ["a.rst", "rst"], ["a.adoc", "asciidoc"],
      ["a.bib", "latex"], ["a.ics", "calendar"], ["a.vcf", "contact"], ["a.patch", "diff"], ["x/y.PNG", "image"],
    ] as const) expect(kindOf(path), path).toBe(kind);
  });

  it("leaves anything that could run, and unknown files, as plain files", () => {
    for (const path of ["a.js", "a.ts", "a.py", "a.sh", "a.sql", ".env", "noext", "a.zip", "v1.2/readme"]) {
      expect(kindOf(path), path).toBe("file");
      expect(isTextKind(kindOf(path)), path).toBe(false);
    }
  });
});

describe("kinds", () => {
  it("has an editor language only where there is a syntax, and tables for CSV and TSV", () => {
    expect(languageFor("html")).toBe("html");
    expect(languageFor("config")).toBe("config");
    expect(languageFor("tsv")).toBe("plain");
    expect(languageFor("calendar")).toBe("plain");
    expect(languageFor("image")).toBe("plain");
    expect(isTableKind("tsv") && isTableKind("csv")).toBe(true);
    expect(isTableKind("json")).toBe(false);
  });
});
