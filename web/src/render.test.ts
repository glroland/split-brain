// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { relativeLink, resolveLink, resolveTarget } from "./links";
import { renderMarkdown } from "./render";

describe("renderMarkdown", () => {
  it("shows raw HTML as text instead of running it", () => {
    const html = renderMarkdown('<script>alert(1)</script><img src=x onerror=alert(1)> hi', "a.md");
    expect(html).not.toContain("<script");
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;script&gt;");
  });

  it("drops images, scripts in links and styles", () => {
    const html = renderMarkdown("![x](http://evil/p.png) [bad](javascript:alert(1)) [ok](https://example.org)", "a.md");
    expect(html).not.toContain("<img");
    expect(html).not.toContain("href=\"javascript:");
    expect(html).toContain('href="https://example.org"');
    expect(html).toContain('rel="noopener noreferrer"');
  });

  it("leaves images of the domain for the viewer to fetch, and never loads any other", () => {
    const html = renderMarkdown(
      "![Plan](../photos/plan%20a.png \"The plan\") ![out](https://evil.example/p.png) ![d](data:image/png;base64,AAAA) ![up](../../../out.png)",
      "notes/house.md",
    );
    expect(html).toContain('data-image-path="photos/plan a.png"');
    expect(html).toContain('alt="Plan"');
    expect(html).toContain('title="The plan"');
    expect(html).not.toMatch(/\bsrc=/);
    expect(html).not.toContain("evil.example/p.png\" alt");
    // An outside image is only a link to follow on purpose.
    expect(html).toContain('href="https://evil.example/p.png"');
    expect(html).toContain('rel="noopener noreferrer"');
    expect(html).toContain("external, not loaded");
    expect(html.match(/<img/g)).toHaveLength(1);
    expect(html).toContain("md-image-missing");
  });

  it("marks links to documents for the viewer to resolve", () => {
    const html = renderMarkdown("[x](../notes/b%20c.md#top) [y](#here)", "projects/house/a.md");
    expect(html).toContain('data-doc-path="projects/notes/b c.md"');
    expect(html).toContain('href="#here"');
  });

  it("marks links to files of any type, not only pages", () => {
    const html = renderMarkdown("[plan](plan.pdf) [data](../d/x.csv) [web](https://x.org/a.pdf)", "a/b.md");
    expect(html).toContain('data-doc-path="a/plan.pdf"');
    expect(html).toContain('data-doc-path="d/x.csv"');
    expect(html).toContain('target="_blank"');
  });
});

describe("resolveLink", () => {
  it("resolves relative targets of any type and rejects everything else", () => {
    expect(resolveLink("a/b.md", "c.md")).toEqual({ path: "a/c.md", fragment: "" });
    expect(resolveLink("a/b.md", "./x/../c.md?q#h")).toEqual({ path: "a/c.md", fragment: "?q#h" });
    expect(resolveLink("a/b.md", "../../c.md")).toBeNull();
    expect(resolveLink("a/b.md", "/c.md")).toBeNull();
    expect(resolveLink("a/b.md", "https://x.org/c.md")).toBeNull();
    expect(resolveLink("a/b.md", "c.png")).toEqual({ path: "a/c.png", fragment: "" });
    expect(resolveLink("a/b.md", "../files/plan%20v2.pdf#page=2")).toEqual({ path: "files/plan v2.pdf", fragment: "#page=2" });
    expect(resolveLink("a/b.md", "#h")).toBeNull();
  });
});

describe("resolveTarget", () => {
  it("resolves a relative target of any type inside the domain", () => {
    expect(resolveTarget("a/b.md", "../img/p%20q.png")).toEqual({ path: "img/p q.png", fragment: "" });
    expect(resolveTarget("a/b.md", "p.png#x")).toEqual({ path: "a/p.png", fragment: "#x" });
    expect(resolveTarget("a/b.md", "../../p.png")).toBeNull();
    expect(resolveTarget("a/b.md", "https://x.org/p.png")).toBeNull();
    expect(resolveTarget("a/b.md", "data:image/png;base64,AA")).toBeNull();
    expect(resolveTarget("a/b.md", "/p.png")).toBeNull();
  });
});

describe("relativeLink", () => {
  it("builds the shortest relative path", () => {
    expect(relativeLink("a/b.md", "a/c.md")).toBe("c.md");
    expect(relativeLink("a/b/c.md", "a/d.md")).toBe("../d.md");
    expect(relativeLink("a.md", "x y/z.md")).toBe("x%20y/z.md");
    expect(resolveLink("a/b/c.md", relativeLink("a/b/c.md", "q/r s.md"))?.path).toBe("q/r s.md");
  });
});
