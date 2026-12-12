import { HighlightStyle } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

/** Colours for code in the editor, from the theme so light and dark both read well. */
export const codeHighlight = HighlightStyle.define([
  { tag: [t.propertyName, t.definition(t.propertyName)], color: "var(--accent-text)" },
  { tag: [t.string, t.special(t.string)], color: "var(--syn-string)" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "var(--syn-number)" },
  { tag: [t.keyword, t.labelName, t.typeName, t.meta], color: "var(--syn-keyword)" },
  { tag: [t.comment, t.lineComment, t.blockComment], color: "var(--text-muted)", fontStyle: "italic" },
  { tag: [t.punctuation, t.separator, t.bracket, t.squareBracket, t.brace, t.operator], color: "var(--text-muted)" },
  { tag: t.invalid, color: "var(--danger)" },
]);
