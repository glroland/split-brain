import { autocompletion, type CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { yaml } from "@codemirror/lang-yaml";
import { lintGutter } from "@codemirror/lint";
import { foldGutter, foldKeymap, indentOnInput, syntaxHighlighting, bracketMatching } from "@codemirror/language";
import { type Extension, Compartment, EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { useEffect, useImperativeHandle, useRef } from "react";
import { codeHighlight } from "./highlight";
import { formatJson, problemMarks } from "./lint";
import { relativeLink } from "./links";
import { applyMarkup, type MarkupCommand } from "./markup";
import { visualMarkdown } from "./visual";

export type EditorMode = "visual" | "raw";

/** What the text is edited as. Markdown has its own extras; the rest are code or plain text. */
export type EditorLanguage = "markdown" | "plain" | "yaml" | "json";

export interface EditorHandle {
  setValue(text: string): void;
  /** Applies a toolbar action to the selected text. */
  format(command: MarkupCommand): void;
  /** Puts the keyboard cursor in the text. */
  focus(): void;
  /** Lays JSON out with indentation, as one change that can be undone. Answers why when the text is not JSON. */
  formatJson(): { error: string } | undefined;
}

export interface LinkTarget {
  title: string;
  path: string;
}

interface Props {
  ref?: React.Ref<EditorHandle>;
  initialValue: string;
  /** Visual hides the markup; raw shows the text as it is saved. */
  mode: EditorMode;
  /** Markdown gets `[[` links and the visual view, YAML and JSON their syntax; other text is edited as it is. Can change while open. */
  language?: EditorLanguage;
  /** The path of the document being edited, for relative links. */
  from: string;
  onChange(text: string): void;
  onSave(): void;
  /** Documents that match what was typed after `[[`. */
  findLinks(query: string): Promise<LinkTarget[]>;
}

const escapeTitle = (title: string) => title.replace(/[[\]\\]/g, "\\$&");

/** CodeMirror 6, with `[[` offering documents and inserting an ordinary link. */
export function Editor({ ref, initialValue, mode, language = "markdown", from, onChange, onSave, findLinks }: Props) {
  const isMarkdown = language === "markdown";
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const style = useRef(new Compartment());
  const syntax = useRef(new Compartment());
  const latest = useRef({ onChange, onSave, findLinks, from });
  latest.current = { onChange, onSave, findLinks, from };

  useImperativeHandle(ref, () => ({
    setValue(text) {
      const current = view.current;
      if (!current) return;
      current.dispatch({ changes: { from: 0, to: current.state.doc.length, insert: text } });
    },
    focus() {
      view.current?.focus();
    },
    formatJson() {
      const current = view.current;
      if (!current) return undefined;
      const answer = formatJson(current.state.doc.toString());
      if ("error" in answer) return answer;
      if (answer.text !== current.state.doc.toString())
        current.dispatch({ changes: { from: 0, to: current.state.doc.length, insert: answer.text }, selection: { anchor: 0 } });
      current.focus();
      return undefined;
    },
    format(command) {
      const current = view.current;
      if (!current) return;
      applyMarkup(current, command);
      current.focus();
    },
  }));

  const complete = async (context: CompletionContext) => {
    const typed = context.matchBefore(/\[\[[^\]\n]*/);
    if (!typed) return null;
    const targets = await latest.current.findLinks(typed.text.slice(2));
    return {
      from: typed.from,
      filter: false,
      options: targets.map((target) => ({
        label: target.title,
        detail: target.path,
        apply: `[${escapeTitle(target.title)}](${relativeLink(latest.current.from, target.path)})`,
      })),
    };
  };

  /** The language's own extensions: its syntax, and what goes with it. */
  const syntaxFor = (kind: EditorLanguage): Extension => {
    switch (kind) {
      case "markdown":
        return [markdown(), autocompletion({ override: [complete] })];
      case "yaml":
      case "json":
        return [
          kind === "yaml" ? yaml() : json(),
          problemMarks(kind),
          lintGutter(),
          syntaxHighlighting(codeHighlight),
          foldGutter(),
          bracketMatching(),
          indentOnInput(),
          keymap.of(foldKeymap),
        ];
      default:
        return [];
    }
  };

  useEffect(() => {
    const created = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: initialValue,
        extensions: [
          history(),
          syntax.current.of(syntaxFor(language)),
          EditorView.lineWrapping,
          style.current.of(isMarkdown && mode === "visual" ? visualMarkdown : []),
          keymap.of([
            { key: "Mod-s", run: () => (latest.current.onSave(), true) },
            ...defaultKeymap,
            ...historyKeymap,
          ]),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) latest.current.onChange(update.state.doc.toString());
          }),
          EditorView.contentAttributes.of({ "aria-label": "Document text" }),
        ],
      }),
    });
    view.current = created;
    return () => {
      created.destroy();
      view.current = null;
    };
    // The editor is made once; a new starting text means a new editor (a key).
  }, []);

  useEffect(() => {
    view.current?.dispatch({ effects: style.current.reconfigure(isMarkdown && mode === "visual" ? visualMarkdown : []) });
  }, [mode, isMarkdown]);

  useEffect(() => {
    view.current?.dispatch({ effects: syntax.current.reconfigure(syntaxFor(language)) });
    // `syntaxFor` only reads refs, so a change of language is the only reason to redo it.
  }, [language]);

  return <div className="editor" data-mode={isMarkdown ? mode : "raw"} data-language={language} ref={host} />;
}
