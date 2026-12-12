import { autocompletion, type CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { useEffect, useImperativeHandle, useRef } from "react";
import { relativeLink } from "./links";
import { applyMarkup, type MarkupCommand } from "./markup";
import { visualMarkdown } from "./visual";

export type EditorMode = "visual" | "raw";

export interface EditorHandle {
  setValue(text: string): void;
  /** Applies a toolbar action to the selected text. */
  format(command: MarkupCommand): void;
  /** Puts the keyboard cursor in the text. */
  focus(): void;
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
  /** Markdown gets its syntax, `[[` links and the visual view; any other text is edited as it is. */
  language?: "markdown" | "plain";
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
    format(command) {
      const current = view.current;
      if (!current) return;
      applyMarkup(current, command);
      current.focus();
    },
  }));

  useEffect(() => {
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
    const created = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: initialValue,
        extensions: [
          history(),
          ...(isMarkdown ? [markdown(), autocompletion({ override: [complete] })] : []),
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

  return <div className="editor" data-mode={isMarkdown ? mode : "raw"} data-language={language} ref={host} />;
}
