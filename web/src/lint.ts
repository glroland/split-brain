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
export function problemMarks(kind: "yaml" | "json"): Extension {
  return linter(
    (view): Diagnostic[] => {
      const text = view.state.doc.toString();
      if (text.trim() === "") return [];
      return kind === "json" ? json(view) : yamlProblems(text).map((one) => ({ ...one, source: "YAML" }));
    },
    { delay: 400 },
  );
}
