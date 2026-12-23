import { autocompletion, type CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { css } from "@codemirror/lang-css";
import { html } from "@codemirror/lang-html";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { xml } from "@codemirror/lang-xml";
import { yaml } from "@codemirror/lang-yaml";
import { diff } from "@codemirror/legacy-modes/mode/diff";
import { properties } from "@codemirror/legacy-modes/mode/properties";
import { stex } from "@codemirror/legacy-modes/mode/stex";
import { toml } from "@codemirror/legacy-modes/mode/toml";
import { lintGutter } from "@codemirror/lint";
import { foldGutter, foldKeymap, indentOnInput, StreamLanguage, syntaxHighlighting, bracketMatching } from "@codemirror/language";
import { type Extension, Compartment, EditorState } from "@codemirror/state";
import { EditorView, keymap, lineNumbers } from "@codemirror/view";
import { lazy, Suspense, useEffect, useImperativeHandle, useRef } from "react";
import { codeHighlight } from "./highlight";
import { formatJson, problemMarks } from "./lint";
import { relativeLink } from "./links";
import type { EditorLanguage } from "./names";
import { applyMarkup, type MarkupCommand } from "./markup";

const VisualEditor = lazy(() => import("./visual/VisualEditor"));

export type EditorMode = "visual" | "raw";

/** What the text is edited as. Markdown has its own extras; the rest are code or plain text. */

export interface EditorHandle {
  setValue(text: string): void;
  /** Applies a toolbar action to the selected text. */
  format(command: MarkupCommand): void;
  /** Puts the keyboard cursor in the text. */
  focus(): void;
  /** Adds image files as documents beside the page and inserts the markdown that shows them, at the cursor. */
  insertImages(files: File[]): void;
  /** Lays JSON out with indentation, as one change that can be undone. Answers why when the text is not JSON. */
  formatJson(): { error: string } | undefined;
}

export interface LinkTarget {
  title: string;
  path: string;
}

export interface EditorProps {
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
  /** The address to show an image from, for a markdown target; null when it is not an image in the domain. */
  loadImage?(target: string): Promise<string | null>;
  /** Stores pasted or dropped images and answers the markdown that shows them. Without it, images are left to the browser. */
  addImages?(files: File[]): Promise<string>;
  /** Opens the document at a path, when a link to it is followed in the visual view. */
  onOpenLink?(path: string): void;
}

type Props = EditorProps & { ref?: React.Ref<EditorHandle> };

/**
 * The editor for one document: Milkdown for the visual view of markdown,
 * CodeMirror for everything else. Both work on the same text.
 */
export function Editor({ ref, ...props }: Props) {
  const visual = (props.language ?? "markdown") === "markdown" && props.mode === "visual";
  const text = useRef(props.initialValue);
  const inner = useRef<EditorHandle>(null);
  const wantsFocus = useRef(false);
  const shared: EditorProps = {
    ...props,
    initialValue: text.current,
    onChange(next) {
      text.current = next;
      props.onChange(next);
    },
  };

  useImperativeHandle(ref, () => ({
    setValue(value) {
      text.current = value;
      inner.current?.setValue(value);
    },
    focus() {
      wantsFocus.current = true;
      inner.current?.focus();
    },
    insertImages: (files) => inner.current?.insertImages(files),
    format: (command) => inner.current?.format(command),
    formatJson: () => inner.current?.formatJson(),
  }));

  return visual ? (
    <Suspense fallback={<p role="status">Loading the editor…</p>}>
      <VisualEditor ref={inner} wantsFocus={wantsFocus} {...shared} />
    </Suspense>
  ) : (
    <CodeEditor ref={inner} {...shared} />
  );
}

const imagesIn = (list: FileList | null | undefined) => [...(list ?? [])].filter((file) => file.type.startsWith("image/"));

const escapeTitle = (title: string) => title.replace(/[[\]\\]/g, "\\$&");

/** The CodeMirror language for a code type. JSON Lines has none of its own: it is checked line by line instead. */
function codeLanguage(kind: Exclude<EditorLanguage, "markdown" | "plain">): Extension {
  switch (kind) {
    case "yaml":
      return yaml();
    case "json":
      return json();
    case "xml":
      return xml();
    case "html":
      return html();
    case "css":
      return css();
    case "toml":
      return StreamLanguage.define(toml);
    case "config":
      return StreamLanguage.define(properties);
    case "latex":
      return StreamLanguage.define(stex);
    case "diff":
      return StreamLanguage.define(diff);
    case "jsonl":
      return [];
  }
}

/** CodeMirror 6, with `[[` offering documents and inserting an ordinary link. */
function CodeEditor({ ref, initialValue, language = "markdown", from, onChange, onSave, findLinks, addImages }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const syntax = useRef(new Compartment());
  const latest = useRef({ onChange, onSave, findLinks, from, addImages });
  latest.current = { onChange, onSave, findLinks, from, addImages };

  /** Stores the images and puts their markdown in the text at `at`, or where the cursor is. */
  const putImages = (files: File[], at?: number) => {
    const current = view.current;
    const add = latest.current.addImages;
    if (!current || !add) return;
    const position = at ?? current.state.selection.main.head;
    void add(files).then((text) => {
      if (!text || !view.current) return;
      const here = Math.min(position, view.current.state.doc.length);
      const lead = here > 0 && view.current.state.sliceDoc(here - 1, here) !== "\n" ? "\n\n" : "";
      const insert = `${lead}${text}\n`;
      view.current.dispatch({ changes: { from: here, insert }, selection: { anchor: here + insert.length } });
    });
  };

  useImperativeHandle(ref, () => ({
    setValue(text) {
      const current = view.current;
      if (!current) return;
      current.dispatch({ changes: { from: 0, to: current.state.doc.length, insert: text } });
    },
    focus() {
      view.current?.focus();
    },
    insertImages(files) {
      putImages(files);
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
      case "plain":
        return [];
      default:
        return [
          codeLanguage(kind),
          ...(kind === "yaml" || kind === "json" || kind === "jsonl" || kind === "xml" ? [problemMarks(kind), lintGutter()] : []),
          syntaxHighlighting(codeHighlight),
          foldGutter(),
          bracketMatching(),
          indentOnInput(),
          keymap.of(foldKeymap),
        ];
    }
  };

  useEffect(() => {
    const created = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: initialValue,
        extensions: [
          history(),
          // Before the language, so the numbers sit left of its gutters.
          lineNumbers(),
          syntax.current.of(syntaxFor(language)),
          EditorView.lineWrapping,
          // Pasted and dropped images become documents beside the page.
          EditorView.domEventHandlers({
            paste(event) {
              const files = imagesIn(event.clipboardData?.files);
              if (!files.length || !latest.current.addImages) return false;
              event.preventDefault();
              putImages(files);
              return true;
            },
            drop(event, editorView) {
              const files = imagesIn(event.dataTransfer?.files);
              if (!files.length || !latest.current.addImages) return false;
              event.preventDefault();
              putImages(files, editorView.posAtCoords({ x: event.clientX, y: event.clientY }) ?? undefined);
              return true;
            },
          }),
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
    view.current?.dispatch({ effects: syntax.current.reconfigure(syntaxFor(language)) });
    // `syntaxFor` only reads refs, so a change of language is the only reason to redo it.
  }, [language]);

  return <div className="editor" data-mode="raw" data-language={language} ref={host} />;
}
