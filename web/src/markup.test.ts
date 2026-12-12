// @vitest-environment jsdom
import { EditorSelection, EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, describe, expect, it } from "vitest";
import "./layoutStub";
import { applyMarkup, type MarkupCommand } from "./markup";

let view: EditorView | undefined;
afterEach(() => view?.destroy());

function run(doc: string, from: number, to: number, command: MarkupCommand) {
  view = new EditorView({ parent: document.body, state: EditorState.create({ doc, selection: EditorSelection.single(from, to) }) });
  applyMarkup(view, command);
  return view.state.doc.toString();
}

describe("toolbar actions", () => {
  it("wraps and unwraps a selection, touching nothing else", () => {
    expect(run("a word b", 2, 6, "bold")).toBe("a **word** b");
    expect(run("a **word** b", 4, 8, "bold")).toBe("a word b");
    expect(run("a **word** b", 2, 10, "bold")).toBe("a word b");
    expect(run("a word b", 2, 6, "italic")).toBe("a *word* b");
    expect(run("x", 1, 1, "code")).toBe("x``");
  });

  it("makes a link with the selection as its text", () => {
    expect(run("see page now", 4, 8, "link")).toBe("see [page](address) now");
    expect(run("", 0, 0, "link")).toBe("[text](address)");
  });

  it("sets and toggles a heading on each line touched", () => {
    expect(run("one\ntwo\nthree", 0, 5, "h2")).toBe("## one\n## two\nthree");
    expect(run("## one", 2, 2, "h2")).toBe("one");
    expect(run("# one", 2, 2, "h3")).toBe("### one");
  });

  it("makes lists and quotes, and turns one kind into another", () => {
    expect(run("a\nb", 0, 3, "bullet")).toBe("- a\n- b");
    expect(run("a\nb", 0, 3, "numbered")).toBe("1. a\n2. b");
    expect(run("- a\n- b", 0, 7, "task")).toBe("- [ ] a\n- [ ] b");
    expect(run("- [ ] a", 0, 7, "bullet")).toBe("- a");
    expect(run("- a", 0, 3, "bullet")).toBe("a");
    expect(run("a", 0, 1, "quote")).toBe("> a");
  });

  it("skips blank lines in a selection, and adds blocks after the line", () => {
    expect(run("a\n\nb", 0, 4, "bullet")).toBe("- a\n\n- b");
    expect(run("text", 0, 0, "codeblock")).toBe("```\n\n```text");
    expect(run("para", 1, 1, "rule")).toBe("para\n\n---\n");
    expect(run("para", 1, 1, "table")).toContain("para\n\n| Column 1 | Column 2 |\n| --- | --- |");
  });
});
