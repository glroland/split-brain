// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { getMarkdown } from "@milkdown/kit/utils";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import "../layoutStub";
import { createVisual } from "./milkdown";
import { preserver } from "./preserve";

const hooks = {
  from: () => "notes/page.md",
  changed: () => {},
  save: () => {},
  findLinks: async () => [],
  loadImage: async () => null,
  takeImages: () => false, chooseImages: () => {},
  openDocument: () => {},
};

let visual: Awaited<ReturnType<typeof createVisual>>;
beforeAll(async () => {
  visual = await createVisual(document.body.appendChild(document.createElement("div")), "", hooks);
});
afterAll(async () => void (await visual.builder.destroy()));

/** What the editor would write for this text, as it does on opening it. */
const written = (text: string) => visual.roundtrip(text);

/** The text saved after the editor's text is changed from `old` to `next`. */
const saved = (original: string, old: string, next: string) => {
  const edited = written(original).replace(old, next);
  expect(edited).not.toBe(written(original));
  return preserver(original, written)(edited);
};

const page = `# Title

A __bold__ line
wrapped by hand, costing $40 to $60.

* one
* two
    * nested

| Part   | Count |
|:-------|------:|
| Disk   |     4 |

See [the guide][g] and a note.[^1]

<details>
<summary>Old</summary>
</details>

<!-- kept -->

![Plan](../photos/plan.png)

[^1]: The note.

[g]: https://example.com/guide
`;

describe("saving from the visual view", () => {
  it("leaves a page it has not edited exactly as it was", () => {
    expect(preserver(page, written)(written(page))).toBe(page);
  });

  it("finds every block again, not only when nothing changed", () => {
    expect(preserver(page, written)(`${written(page)}\nAdded.\n`)).toBe(page.replace(/\n$/, "\n\nAdded.\n"));
  });

  it("rewrites only the edited block", () => {
    expect(saved(page, "# Title", "# New title")).toBe(page.replace("# Title", "# New title"));
  });

  it("keeps link definitions when the paragraph using one is edited", () => {
    const out = saved(page, "and a note", "and one note");
    expect(out).toContain("[g]: https://example.com/guide");
    expect(out).toContain("A __bold__ line");
    expect(out).toContain("|:-------|------:|");
  });

  it("keeps Windows line endings", () => {
    const windows = page.replace(/\n/g, "\r\n");
    expect(preserver(windows, written)(written(windows))).toBe(windows);
    const out = preserver(windows, written)(written(windows).replace("# Title", "# Other"));
    expect(out).toBe(windows.replace("# Title", "# Other"));
  });

  it("writes an empty page's text as typed", () => {
    expect(preserver("", written)("Hello\n")).toBe("Hello\n");
  });

  it.each(["../../../docs/design.md", "../../../docs/requirements.md", "../../../README.md"])(
    "keeps %s whole through an edit",
    (file) => {
      const original = readFileSync(new URL(file, import.meta.url), "utf8");
      const out = preserver(original, written)(`${written(original)}\nAdded.\n`);
      expect(out).toBe(`${original}\nAdded.\n`);
    },
  );

  it("never gives an image an address outside the domain", async () => {
    const root = document.body.appendChild(document.createElement("div"));
    const other = await createVisual(root, "![x](https://elsewhere.example/a.png) ![y](missing.png)", hooks);
    await new Promise((resolve) => setTimeout(resolve));
    expect(root.querySelector("img[src^='http']")).toBeNull();
    expect(root.textContent).toContain("not loaded");
    expect(root.textContent).toContain("not found");
    expect(other.builder.editor.action(getMarkdown())).toContain("https://elsewhere.example/a.png");
    await other.builder.destroy();
  });
});
