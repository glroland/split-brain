// @vitest-environment jsdom
import { markdown } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, describe, expect, it, vi } from "vitest";
import "./layoutStub";
import { imageSource, visualMarkdown } from "./visual";

let view: EditorView | undefined;
afterEach(() => view?.destroy());

/** The text on screen: hidden markup is missing from the rendered lines. */
function shown(doc: string, cursor?: number): string {
  view = new EditorView({
    parent: document.body,
    state: EditorState.create({ doc, selection: cursor === undefined ? undefined : { anchor: cursor }, extensions: [markdown(), visualMarkdown] }),
  });
  // jsdom has no focus tracking through hasFocus, so the plugin treats the caret as absent.
  return view.contentDOM.textContent ?? "";
}

describe("visual markdown", () => {
  it("hides markup and leaves the document alone", () => {
    const doc = "# Title\n\nsome **bold** and *slanted* and `code`\n\n[a link](other.md)\n\n- item\n\n> quoted";
    const text = shown(doc);
    expect(view!.state.doc.toString()).toBe(doc);
    expect(text).toContain("Title");
    expect(text).not.toContain("# ");
    expect(text).toContain("some bold and slanted and code");
    expect(text).toContain("a link");
    expect(text).not.toContain("other.md");
    expect(text).toContain("•");
    expect(text).toContain("quoted");
    expect(text).not.toContain(">");
  });
});

describe("visual markdown, richer parts", () => {
  const doc = "intro\n\n| name | n |\n| --- | ---: |\n| **a** | 1 |\n\n- [ ] open\n- [x] done\n\n![chart](c.png)\n";

  it("draws tables, checkboxes and images without changing the text", () => {
    shown(doc);
    expect(view!.state.doc.toString()).toBe(doc);
    const dom = view!.contentDOM;
    expect([...dom.querySelectorAll("th")].map((c) => c.textContent)).toEqual(["name", "n"]);
    expect(dom.querySelector("td strong")?.textContent).toBe("a");
    expect([...dom.querySelectorAll<HTMLInputElement>("input.sb-check")].map((c) => c.checked)).toEqual([false, true]);
    expect(dom.querySelector(".sb-image")?.textContent).toContain("chart");
  });

  it("a click on a checkbox changes only the one character", () => {
    shown(doc);
    view!.contentDOM.querySelectorAll<HTMLInputElement>("input.sb-check")[0]!.click();
    expect(view!.state.doc.toString()).toBe(doc.replace("- [ ] open", "- [x] open"));
    view!.contentDOM.querySelectorAll<HTMLInputElement>("input.sb-check")[1]!.click();
    expect(view!.state.doc.toString()).toBe(doc.replace("- [ ] open", "- [x] open").replace("- [x] done", "- [ ] done"));
  });

  it("leaves a table in a code block alone", () => {
    shown("```\n| a | b |\n| - | - |\n```\n");
    expect(view!.contentDOM.querySelector("table")).toBeNull();
  });

  it("shows a table as written while the cursor is in it", () => {
    shown(doc, doc.indexOf("**a**"));
    expect(view!.contentDOM.querySelector("table")).toBeNull();
  });
});

describe("images in the visual view", () => {
  async function render(doc: string, load?: (target: string) => Promise<string | null>) {
    view = new EditorView({
      parent: document.body,
      state: EditorState.create({ doc, extensions: [markdown(), visualMarkdown, ...(load ? [imageSource.of(load)] : [])] }),
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    return view.contentDOM;
  }

  it("shows the alt text when there is nothing to load the image from", async () => {
    const dom = await render("before ![The plan](plan.png) after");
    expect(dom.querySelector("img.sb-img")).toBeNull();
    expect(dom.textContent).toContain("🖼 The plan");
    expect(dom.textContent).not.toContain("plan.png");
  });

  it("swaps in the image once it is loaded, and leaves the text alone", async () => {
    const load = vi.fn(async (target: string) => (target === "plan.png" ? "blob:plan" : null));
    const dom = await render("![The plan](plan.png) ![out](https://x.example/o.png)", load);
    expect(load).toHaveBeenCalledWith("plan.png");
    const image = dom.querySelector("img.sb-img") as HTMLImageElement;
    expect(image.getAttribute("src")).toBe("blob:plan");
    expect(image.alt).toBe("The plan");
    // The one that is not in the domain keeps its chip.
    expect(dom.textContent).toContain("🖼 out");
    expect(view!.state.doc.toString()).toBe("![The plan](plan.png) ![out](https://x.example/o.png)");
  });
});
