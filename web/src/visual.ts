import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, Facet, type Range, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";

/**
 * Visual editing for markdown: the markup is hidden and the text styled in place,
 * except where the cursor is, so the person can still reach and change it.
 * The document is never rewritten, so text that was not edited is saved as it was.
 * Tables and anything the markdown parser does not know stay as plain text.
 */

class Bullet extends WidgetType {
  toDOM() {
    const span = document.createElement("span");
    span.className = "sb-bullet";
    span.textContent = "•";
    return span;
  }
  eq() {
    return true;
  }
}

/** A checkbox in place of `- [ ]`; clicking it changes the one character between the brackets. */
class Check extends WidgetType {
  constructor(
    readonly checked: boolean,
    readonly pos: number,
  ) {
    super();
  }
  eq(other: Check) {
    return other.checked === this.checked && other.pos === this.pos;
  }
  toDOM(view: EditorView) {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "sb-check";
    box.checked = this.checked;
    box.setAttribute("aria-label", this.checked ? "Done" : "Not done");
    box.addEventListener("mousedown", (event) => event.preventDefault());
    box.addEventListener("click", (event) => {
      event.preventDefault();
      view.dispatch({ changes: { from: this.pos, to: this.pos + 1, insert: this.checked ? " " : "x" } });
    });
    return box;
  }
  ignoreEvent() {
    return true;
  }
}

/**
 * How the editor gets an image to show: the address for a markdown target, or
 * null when it is not an image in the domain (a web address, a missing file).
 * Without one, or with null, the alt text stands in for the image.
 */
export const imageSource = Facet.define<(target: string) => Promise<string | null>, ((target: string) => Promise<string | null>) | undefined>({
  combine: (sources) => sources[0],
});

/** An image shown in place of its markdown, or its alt text while it loads or when it cannot be. */
class ImageWidget extends WidgetType {
  constructor(
    readonly alt: string,
    readonly target: string,
  ) {
    super();
  }
  eq(other: ImageWidget) {
    return other.alt === this.alt && other.target === this.target;
  }
  toDOM(view: EditorView) {
    const chip = document.createElement("span");
    chip.className = "sb-image";
    chip.textContent = `🖼 ${this.alt || "image"}`;
    const load = view.state.facet(imageSource);
    if (load && this.target) {
      void load(this.target).then((url) => {
        if (!url) return;
        const image = document.createElement("img");
        image.className = "sb-img";
        image.alt = this.alt;
        // The line grows once the picture has its size.
        image.addEventListener("load", () => view.requestMeasure());
        image.src = url;
        chip.className = "sb-image-shown";
        chip.replaceChildren(image);
        view.requestMeasure();
      });
    }
    return chip;
  }
  ignoreEvent() {
    return false;
  }
}

const hide = Decoration.replace({});
const bullet = Decoration.replace({ widget: new Bullet() });
const lineClass = (name: string) => Decoration.line({ class: name });
const markClass = (name: string) => Decoration.mark({ class: name });

const inline: Record<string, string> = {
  StrongEmphasis: "sb-strong",
  Emphasis: "sb-em",
  InlineCode: "sb-code",
};

function build(view: EditorView): { shown: DecorationSet; hidden: DecorationSet } {
  const { state } = view;
  const shown: Range<Decoration>[] = [];
  const hidden: Range<Decoration>[] = [];

  // With focus elsewhere nothing counts as being edited, so all markup is hidden.
  const caret = view.hasFocus ? state.selection.ranges : [];
  const touches = (from: number, to: number) => caret.some((r) => r.from <= to && r.to >= from);
  const onLine = (pos: number) => {
    const line = state.doc.lineAt(pos);
    return touches(line.from, line.to);
  };
  const styleLines = (from: number, to: number, name: string) => {
    for (let pos = from; pos <= to; ) {
      const line = state.doc.lineAt(pos);
      shown.push(lineClass(name).range(line.from));
      pos = line.to + 1;
    }
  };
  /** Hides a mark and the one space after it, if the line is not being edited. */
  const hideLeading = (from: number, to: number) => {
    if (onLine(from)) return;
    const line = state.doc.lineAt(to);
    const end = state.sliceDoc(to, to + 1) === " " && to < line.to ? to + 1 : to;
    if (end > from) hidden.push(hide.range(from, end));
  };

  for (const { from, to } of view.visibleRanges) {
    syntaxTree(state).iterate({
      from,
      to,
      enter(node) {
        const name = node.name;
        const parent = node.node.parent?.name ?? "";
        if (/^ATXHeading[1-6]$/.test(name)) {
          styleLines(node.from, node.from, `sb-h${name.slice(-1)}`);
        } else if (/^SetextHeading[12]$/.test(name)) {
          styleLines(node.from, node.from, `sb-h${name.slice(-1)}`);
        } else if (name === "HeaderMark" && parent.startsWith("ATXHeading")) {
          hideLeading(node.from, node.to);
        } else if (name in inline) {
          shown.push(markClass(inline[name]!).range(node.from, node.to));
        } else if ((name === "EmphasisMark" || name === "CodeMark") && (parent in inline)) {
          const outer = node.node.parent!;
          if (!touches(outer.from, outer.to)) hidden.push(hide.range(node.from, node.to));
        } else if (name === "Link" && node.node.getChild("URL")) {
          shown.push(markClass("sb-link").range(node.from, node.to));
        } else if ((name === "LinkMark" || name === "URL" || name === "LinkTitle") && parent === "Link") {
          const outer = node.node.parent!;
          if (outer.getChild("URL") && !touches(outer.from, outer.to)) hidden.push(hide.range(node.from, node.to));
        } else if (name === "Blockquote") {
          styleLines(node.from, node.to, "sb-quote");
        } else if (name === "QuoteMark") {
          hideLeading(node.from, node.to);
        } else if (name === "FencedCode") {
          styleLines(node.from, node.to, "sb-codeblock");
        } else if (name === "HorizontalRule") {
          styleLines(node.from, node.from, "sb-hr");
          if (!onLine(node.from)) hidden.push(hide.range(node.from, node.to));
        } else if (name === "ListMark" && parent === "ListItem" && /^[-*+]$/.test(state.sliceDoc(node.from, node.to))) {
          const task = /^ \[([ xX])\](?= |$)/.exec(state.sliceDoc(node.to, Math.min(node.to + 5, state.doc.lineAt(node.to).to)));
          if (task) {
            const done = task[1] !== " ";
            if (done) styleLines(node.from, node.from, "sb-done");
            if (!onLine(node.from)) hidden.push(Decoration.replace({ widget: new Check(done, node.to + 2) }).range(node.from, node.to + 4));
          } else if (!onLine(node.from)) {
            hidden.push(bullet.range(node.from, node.to));
          }
        } else if (name === "Image") {
          if (!touches(node.from, node.to)) {
            const alt = /^!\[([^\]]*)\]/.exec(state.sliceDoc(node.from, node.to))?.[1] ?? "";
            const url = node.node.getChild("URL");
            const target = url ? state.sliceDoc(url.from, url.to) : "";
            hidden.push(Decoration.replace({ widget: new ImageWidget(alt, target) }).range(node.from, node.to));
          }
          return false;
        }
      },
    });
  }
  return { shown: Decoration.set([...shown, ...hidden], true), hidden: Decoration.set(hidden, true) };
}

const treeOf = (state: EditorState) => syntaxTree(state);

const plugin = ViewPlugin.fromClass(
  class {
    shown: DecorationSet;
    hidden: DecorationSet;
    constructor(view: EditorView) {
      ({ shown: this.shown, hidden: this.hidden } = build(view));
    }
    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        update.selectionSet ||
        update.focusChanged ||
        treeOf(update.state) !== treeOf(update.startState)
      ) {
        ({ shown: this.shown, hidden: this.hidden } = build(update.view));
      }
    }
  },
  {
    decorations: (self) => self.shown,
    // The cursor steps over hidden markup instead of stopping on nothing.
    provide: (self) => EditorView.atomicRanges.of((view) => view.plugin(self)?.hidden ?? Decoration.none),
  },
);

/** Pipe tables, drawn as tables except while the cursor is in them. */
class TableView extends WidgetType {
  constructor(
    readonly head: string[],
    readonly rows: string[][],
    readonly align: string[],
  ) {
    super();
  }
  eq(other: TableView) {
    return JSON.stringify([this.head, this.rows, this.align]) === JSON.stringify([other.head, other.rows, other.align]);
  }
  toDOM(view: EditorView) {
    const wrap = document.createElement("div");
    wrap.className = "sb-table";
    const table = document.createElement("table");
    const cell = (tag: "th" | "td", text: string, i: number) => {
      const el = document.createElement(tag);
      if (this.align[i]) el.style.textAlign = this.align[i]!;
      el.append(...inlineNodes(text));
      return el;
    };
    const head = table.createTHead().insertRow();
    this.head.forEach((text, i) => head.append(cell("th", text, i)));
    const body = table.createTBody();
    for (const row of this.rows) {
      const tr = body.insertRow();
      this.head.forEach((_, i) => tr.append(cell("td", row[i] ?? "", i)));
    }
    wrap.append(table);
    // Clicking puts the cursor in the table's text, which shows it as written.
    wrap.addEventListener("mousedown", (event) => {
      event.preventDefault();
      view.dispatch({ selection: { anchor: view.posAtDOM(wrap) } });
      view.focus();
    });
    return wrap;
  }
  ignoreEvent() {
    return true;
  }
}

/** Bold, italic and code in a cell, as elements; nothing is parsed as HTML. */
function inlineNodes(text: string): Node[] {
  return text.split(/(\*\*[^*]+\*\*|\*[^*]+\*|`[^`]+`)/).flatMap((part): Node[] => {
    if (!part) return [];
    const wrapped = (tag: string, inner: string) => {
      const el = document.createElement(tag);
      el.textContent = inner;
      return [el];
    };
    if (/^\*\*[^*]+\*\*$/.test(part)) return wrapped("strong", part.slice(2, -2));
    if (/^\*[^*]+\*$/.test(part)) return wrapped("em", part.slice(1, -1));
    if (/^`[^`]+`$/.test(part)) return wrapped("code", part.slice(1, -1));
    return [document.createTextNode(part.replace(/\\\|/g, "|"))];
  });
}

const cells = (line: string) =>
  line
    .trim()
    .replace(/^\|/, "")
    .replace(/(?<!\\)\|$/, "")
    .split(/(?<!\\)\|/)
    .map((c) => c.trim());
const delimiter = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

function tableDecorations(state: EditorState): DecorationSet {
  const { doc } = state;
  const code: [number, number][] = [];
  (ensureSyntaxTree(state, doc.length, 50) ?? syntaxTree(state)).iterate({
    enter(node) {
      if (node.name === "FencedCode" || node.name === "CodeBlock") {
        code.push([node.from, node.to]);
        return false;
      }
    },
  });
  const inCode = (pos: number) => code.some(([from, to]) => pos >= from && pos <= to);
  const found: Range<Decoration>[] = [];
  for (let n = 1; n < doc.lines; n++) {
    const head = doc.line(n);
    const rule = doc.line(n + 1);
    if (!head.text.includes("|") || !rule.text.includes("|") || !delimiter.test(rule.text) || inCode(head.from)) continue;
    const names = cells(head.text);
    const marks = cells(rule.text);
    if (names.length !== marks.length) continue;
    const rows: string[][] = [];
    let last = rule;
    while (last.number < doc.lines) {
      const next = doc.line(last.number + 1);
      if (next.text.trim() === "" || !next.text.includes("|")) break;
      rows.push(cells(next.text));
      last = next;
    }
    n = last.number;
    if (state.selection.ranges.some((r) => r.from <= last.to && r.to >= head.from)) continue;
    const align = marks.map((m) => (m.startsWith(":") && m.endsWith(":") ? "center" : m.endsWith(":") ? "right" : m.startsWith(":") ? "left" : ""));
    found.push(Decoration.replace({ widget: new TableView(names, rows, align), block: true }).range(head.from, last.to));
  }
  return Decoration.set(found);
}

const tables = StateField.define<DecorationSet>({
  create: tableDecorations,
  update: (value, tr) => (tr.docChanged || tr.selection ? tableDecorations(tr.state) : value),
  provide: (field) => EditorView.decorations.from(field),
});

export const visualMarkdown: Extension = [plugin, tables];
