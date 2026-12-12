import { EditorSelection } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

/**
 * Toolbar actions. Each one edits only the selected text or the lines it touches,
 * and adds or removes markdown, so text the person did not select is never changed.
 */
export type MarkupCommand =
  | "bold"
  | "italic"
  | "code"
  | "link"
  | "h1"
  | "h2"
  | "h3"
  | "bullet"
  | "numbered"
  | "task"
  | "quote"
  | "codeblock"
  | "table"
  | "rule";

const wrappers: Record<string, string> = { bold: "**", italic: "*", code: "`" };

interface LineKind {
  /** What a line of this kind starts with. */
  own: RegExp;
  /** What to remove from a line before adding this kind. */
  strip?: RegExp;
  prefix: (index: number) => string;
}

const anyList = /^([-*+] (\[[ xX]\] )?|\d+\. )/;
const lines: Record<string, LineKind> = {
  h1: { own: /^# /, strip: /^#{1,6} /, prefix: () => "# " },
  h2: { own: /^## /, strip: /^#{1,6} /, prefix: () => "## " },
  h3: { own: /^### /, strip: /^#{1,6} /, prefix: () => "### " },
  bullet: { own: /^[-*+] (?!\[[ xX]\] )/, strip: anyList, prefix: () => "- " },
  numbered: { own: /^\d+\. /, strip: anyList, prefix: (i) => `${i + 1}. ` },
  task: { own: /^[-*+] \[[ xX]\] /, strip: anyList, prefix: () => "- [ ] " },
  quote: { own: /^> ?/, prefix: () => "> " },
};

export function applyMarkup(view: EditorView, command: MarkupCommand): void {
  const { state } = view;
  const { doc } = state;

  const marker = wrappers[command];
  if (marker) {
    const m = marker.length;
    view.dispatch(
      state.changeByRange((range) => {
        const before = doc.sliceString(Math.max(0, range.from - m), range.from);
        const after = doc.sliceString(range.to, range.to + m);
        const text = doc.sliceString(range.from, range.to);
        if (before === marker && after === marker) {
          return {
            changes: [{ from: range.from - m, to: range.from }, { from: range.to, to: range.to + m }],
            range: EditorSelection.range(range.from - m, range.to - m),
          };
        }
        if (text.length >= 2 * m && text.startsWith(marker) && text.endsWith(marker)) {
          return {
            changes: { from: range.from, to: range.to, insert: text.slice(m, -m) },
            range: EditorSelection.range(range.from, range.to - 2 * m),
          };
        }
        if (range.empty) {
          return { changes: { from: range.from, insert: marker + marker }, range: EditorSelection.cursor(range.from + m) };
        }
        return {
          changes: [{ from: range.from, insert: marker }, { from: range.to, insert: marker }],
          range: EditorSelection.range(range.from + m, range.to + m),
        };
      }),
      { scrollIntoView: true, userEvent: "input.format" },
    );
    return;
  }

  const kind = lines[command];
  if (kind) {
    const numbers = new Set<number>();
    for (const range of state.selection.ranges) {
      for (let pos = range.from; pos <= range.to; ) {
        const line = doc.lineAt(pos);
        numbers.add(line.number);
        pos = line.to + 1;
      }
    }
    const touched = [...numbers].sort((a, b) => a - b).map((n) => doc.line(n));
    // A selection over several lines skips the blank ones; a lone blank line is still marked.
    const targets = touched.length > 1 ? touched.filter((line) => line.text.trim() !== "") : touched;
    const all = targets.every((line) => kind.own.test(line.text));
    const changes = targets.map((line, i) => {
      if (all) return { from: line.from, to: line.from + (kind.own.exec(line.text)?.[0].length ?? 0) };
      const stripped = kind.strip?.exec(line.text)?.[0].length ?? 0;
      return { from: line.from, to: line.from + stripped, insert: kind.prefix(i) };
    });
    view.dispatch({ changes, scrollIntoView: true, userEvent: "input.format" });
    return;
  }

  if (command === "link") {
    view.dispatch(
      state.changeByRange((range) => {
        const text = doc.sliceString(range.from, range.to) || "text";
        const address = "address";
        const start = range.from + text.length + 3;
        return {
          changes: { from: range.from, to: range.to, insert: `[${text}](${address})` },
          range: EditorSelection.range(start, start + address.length),
        };
      }),
      { scrollIntoView: true, userEvent: "input.format" },
    );
  } else if (command === "codeblock") {
    view.dispatch(
      state.changeByRange((range) => {
        const text = doc.sliceString(range.from, range.to);
        const lead = range.from > doc.lineAt(range.from).from ? "\n" : "";
        const insert = `${lead}\`\`\`\n${text}\n\`\`\``;
        const inside = range.from + lead.length + 4;
        return { changes: { from: range.from, to: range.to, insert }, range: EditorSelection.range(inside, inside + text.length) };
      }),
      { scrollIntoView: true, userEvent: "input.format" },
    );
  } else if (command === "table" || command === "rule") {
    const at = doc.lineAt(state.selection.main.to).to;
    const insert =
      command === "rule" ? "\n\n---\n" : "\n\n| Column 1 | Column 2 |\n| --- | --- |\n|  |  |\n";
    view.dispatch({
      changes: { from: at, insert },
      selection: { anchor: at + insert.length },
      scrollIntoView: true,
      userEvent: "input.format",
    });
  }
}
