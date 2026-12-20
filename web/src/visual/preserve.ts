/**
 * Saves only what was edited (F72). Milkdown writes markdown its own way, so
 * its output is never saved as it is: every top-level block that matches what
 * it would write for an original block, unedited, is replaced by the original
 * text, as are the blank lines between neighbouring originals.
 */
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";

const parser = unified().use(remarkParse).use(remarkGfm);

interface Block {
  type: string;
  start: number;
  end: number;
  text: string;
}

function blocks(source: string): Block[] {
  return parser.parse(source).children.map((node) => {
    const start = node.position!.start.offset!;
    const end = node.position!.end.offset!;
    return { type: node.type, start, end, text: source.slice(start, end) };
  });
}

const isDefinition = (block: Block) => block.type === "definition" || block.type === "footnoteDefinition";

/**
 * `roundtrip` gives what the editor writes for some markdown, unedited. The
 * answer turns the editor's text into the text to save.
 */
export function preserver(saved: string, roundtrip: (markdown: string) => string): (edited: string) => string {
  const windows = saved.includes("\r\n");
  const original = saved.replace(/\r\n/g, "\n");
  const unedited = roundtrip(original);
  const orig = blocks(original);
  const definitions = orig.filter(isDefinition).map((block) => block.text).join("\n\n");

  // What the editor writes for each original block, on its own. A link or
  // footnote needs its definition beside it to be read as one.
  const keys: { key: string; unit: number }[] = [];
  const size = orig.map((block, unit) => {
    // Link definitions vanish inside the editor, so they are always carried over.
    if (block.type === "definition") return 0;
    const footnote = block.type === "footnoteDefinition";
    const alone = definitions && !footnote ? `${block.text}\n\n${definitions}` : block.text;
    const written = blocks(roundtrip(alone)).filter(
      (one) => one.type !== "definition" && (footnote || one.type !== "footnoteDefinition"),
    );
    for (const one of written) keys.push({ key: one.text.trim(), unit });
    return written.length;
  });

  return (text) => {
    const edited = text.replace(/\r\n/g, "\n");
    if (edited === unedited) return saved;
    const next = blocks(edited);
    if (!orig.length || !next.length) return windows ? edited.replace(/\n/g, "\r\n") : edited;

    // The longest run of blocks the two have in common, in order.
    const wanted = next.map((block) => block.text.trim());
    const longest = Array.from({ length: keys.length + 1 }, () => new Int32Array(wanted.length + 1));
    for (let i = keys.length - 1; i >= 0; i--)
      for (let j = wanted.length - 1; j >= 0; j--)
        longest[i]![j] =
          keys[i]!.key === wanted[j] ? longest[i + 1]![j + 1]! + 1 : Math.max(longest[i + 1]![j]!, longest[i]![j + 1]!);
    const match = new Array<number>(wanted.length).fill(-1);
    for (let i = 0, j = 0; i < keys.length && j < wanted.length; ) {
      if (keys[i]!.key === wanted[j]) match[j++] = i++;
      else if (longest[i + 1]![j]! >= longest[i]![j + 1]!) i++;
      else j++;
    }

    const out: { unit: number; text: string }[] = [];
    const used = new Set<number>();
    for (let j = 0; j < next.length; ) {
      const at = match[j]!;
      const unit = at < 0 ? -1 : keys[at]!.unit;
      const whole =
        unit >= 0 &&
        (at === 0 || keys[at - 1]!.unit !== unit) &&
        Array.from({ length: size[unit]! }, (_, k) => k).every((k) => match[j + k] === at + k);
      if (whole) {
        out.push({ unit, text: orig[unit]!.text });
        used.add(unit);
        j += size[unit]!;
      } else {
        out.push({ unit: -1, text: next[j++]!.text });
      }
    }
    // Definitions, and anything the editor shows as nothing, stay after their neighbour.
    orig.forEach((block, unit) => {
      if (size[unit] || used.has(unit) || out.some((one) => one.text === block.text)) return;
      let at = out.length;
      for (let before = unit - 1; before >= 0; before--) {
        const found = out.findIndex((one) => one.unit === before);
        if (found >= 0) {
          at = found + 1;
          break;
        }
      }
      out.splice(at, 0, { unit, text: block.text });
    });

    let result = original.slice(0, orig[0]!.start);
    out.forEach((one, n) => {
      if (n) {
        const before = out[n - 1]!.unit;
        result += one.unit > 0 && before === one.unit - 1 ? original.slice(orig[before]!.end, orig[one.unit]!.start) : "\n\n";
      }
      result += one.text;
    });
    result += original.slice(orig.at(-1)!.end);
    return windows ? result.replace(/\n/g, "\r\n") : result;
  };
}
