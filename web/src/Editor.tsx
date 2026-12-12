import { autocompletion, type CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { useEffect, useImperativeHandle, useRef } from "react";
import { relativeLink } from "./links";

export interface EditorHandle {
  setValue(text: string): void;
}

export interface LinkTarget {
  title: string;
  path: string;
}

interface Props {
  ref?: React.Ref<EditorHandle>;
  initialValue: string;
  /** The path of the document being edited, for relative links. */
  from: string;
  onChange(text: string): void;
  onSave(): void;
  /** Documents that match what was typed after `[[`. */
  findLinks(query: string): Promise<LinkTarget[]>;
}

const escapeTitle = (title: string) => title.replace(/[[\]\\]/g, "\\$&");

/** CodeMirror 6, with `[[` offering documents and inserting an ordinary link. */
export function Editor({ ref, initialValue, from, onChange, onSave, findLinks }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const latest = useRef({ onChange, onSave, findLinks, from });
  latest.current = { onChange, onSave, findLinks, from };

  useImperativeHandle(ref, () => ({
    setValue(text) {
      const current = view.current;
      if (!current) return;
      current.dispatch({ changes: { from: 0, to: current.state.doc.length, insert: text } });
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
          markdown(),
          EditorView.lineWrapping,
          autocompletion({ override: [complete] }),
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

  return <div className="editor" ref={host} />;
}
