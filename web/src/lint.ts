import { jsonParseLinter } from "@codemirror/lang-json";
import { type Diagnostic, linter } from "@codemirror/lint";
import type { Extension } from "@codemirror/state";
import { parseAllDocuments } from "yaml";

export interface Problem {
  from: number;
  to: number;
  severity: "error" | "warning";
  message: string;
}

/** What is wrong with a YAML text: syntax errors, and warnings such as unresolved tags. A blank text is fine. */
export function yamlProblems(text: string): Problem[] {
  if (text.trim() === "") return [];
  const found: Problem[] = [];
  for (const doc of parseAllDocuments(text, { prettyErrors: false })) {
    for (const [list, severity] of [[doc.errors, "error"], [doc.warnings, "warning"]] as const) {
      for (const one of list) {
        const from = Math.min(one.pos[0], text.length);
        const to = Math.min(Math.max(one.pos[1], from + 1), text.length);
        found.push({ from, to, severity, message: one.message.split("\n")[0]! });
      }
    }
  }
  return found;
}

/** Offset of a 1-based line and column in the text, kept inside it. */
function offsetOf(text: string, line: number, column: number): number {
  const lines = text.split("\n");
  let at = 0;
  for (let i = 0; i < Math.min(line - 1, lines.length - 1); i++) at += lines[i]!.length + 1;
  return Math.min(at + Math.max(column - 1, 0), text.length);
}

/** Whether an XML text is well formed, as the browser's own parser reads it. One problem at most: the parser stops at the first. */
export function xmlProblems(text: string): Problem[] {
  if (text.trim() === "") return [];
  const failed = new DOMParser().parseFromString(text, "application/xml").querySelector("parsererror");
  if (!failed) return [];
  const said = failed.textContent ?? "";
  // Chrome says "error on line 3 at column 7: …", Firefox "…Line Number 3, Column 7:".
  const place = /line (\d+) at column (\d+)/i.exec(said) ?? /Line Number (\d+), Column (\d+)/i.exec(said);
  const reason = /column \d+:\s*([^\n]*)/i.exec(said)?.[1] ?? said.split("\n").find((line) => line.trim() !== "") ?? "Not well-formed XML";
  const from = place ? offsetOf(text, Number(place[1]), Number(place[2])) : 0;
  return [{ from, to: Math.min(Math.max(from + 1, from), text.length), severity: "error", message: reason.trim() }];
}

/** JSON Lines: every line that is not empty must be a JSON value on its own. */
export function jsonlProblems(text: string): Problem[] {
  const found: Problem[] = [];
  let at = 0;
  for (const [i, line] of text.split("\n").entries()) {
    if (line.trim() !== "") {
      try {
        JSON.parse(line);
      } catch (failure) {
        const why = failure instanceof Error ? failure.message : String(failure);
        found.push({ from: at, to: at + line.length, severity: "error", message: `Line ${i + 1}: ${why}` });
      }
    }
    at += line.length + 1;
  }
  return found;
}

/** The text laid out with two-space indentation and a final newline, or why it is not JSON. */
export function formatJson(text: string): { text: string } | { error: string } {
  try {
    return { text: `${JSON.stringify(JSON.parse(text), null, 2)}\n` };
  } catch (failure) {
    return { error: failure instanceof Error ? failure.message : String(failure) };
  }
}

const json = jsonParseLinter();

/** Marks problems in the text as it is typed. Nothing is marked while the document is empty. */
export function problemMarks(kind: "yaml" | "json" | "jsonl" | "xml"): Extension {
  return linter(
    (view): Diagnostic[] => {
      const text = view.state.doc.toString();
      if (text.trim() === "") return [];
      if (kind === "json") return json(view);
      const found = kind === "yaml" ? yamlProblems(text) : kind === "xml" ? xmlProblems(text) : jsonlProblems(text);
      return found.map((one) => ({ ...one, source: kind === "jsonl" ? "JSON Lines" : kind.toUpperCase() }));
    },
    { delay: 400 },
  );
}
