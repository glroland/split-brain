import { editorViewCtx, parserCtx } from "@milkdown/kit/core";
import { Slice } from "@milkdown/kit/prose/model";
import { replaceAll } from "@milkdown/kit/utils";
import { useEffect, useImperativeHandle, useRef, useState } from "react";
import type { EditorHandle, EditorProps } from "../Editor";
import { createVisual, followLink, type VisualHooks } from "./milkdown";
import { preserver } from "./preserve";
import "@milkdown/crepe/theme/common/prosemirror.css";
import "@milkdown/crepe/theme/common/reset.css";
import "@milkdown/crepe/theme/common/block-edit.css";
import "@milkdown/crepe/theme/common/cursor.css";
import "@milkdown/crepe/theme/common/link-tooltip.css";
import "@milkdown/crepe/theme/common/list-item.css";
import "@milkdown/crepe/theme/common/placeholder.css";
import "@milkdown/crepe/theme/common/toolbar.css";
import "@milkdown/crepe/theme/common/table.css";
import "@milkdown/crepe/theme/common/top-bar.css";
import "@milkdown/crepe/theme/frame.css";
import "./visual.css";

type Visual = Awaited<ReturnType<typeof createVisual>>;

type Props = EditorProps & { ref?: React.Ref<EditorHandle>; wantsFocus: { current: boolean } };

/** The visual view of a markdown document (Milkdown). The text it gives back keeps unedited blocks as they were. */
export default function VisualEditor(props: Props) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<Visual | null>(null);
  const latest = useRef(props);
  latest.current = props;
  /** The text as last given out or given in. */
  const text = useRef(props.initialValue);
  const save = useRef<(edited: string) => string>((edited) => edited);
  const [failed, setFailed] = useState<string>();
  const picker = useRef<HTMLInputElement>(null);

  const focus = () => editor.current?.builder.editor.action((ctx) => ctx.get(editorViewCtx).focus());

  /** Stores the images and puts them where the cursor is. */
  const putImages = (files: File[]) => {
    const add = latest.current.addImages;
    if (!add) return false;
    void add(files).then((markdown) => {
      if (!markdown) return;
      editor.current?.builder.editor.action((ctx) => {
        const view = ctx.get(editorViewCtx);
        const parsed = ctx.get(parserCtx)(markdown);
        view.dispatch(view.state.tr.replaceSelection(new Slice(parsed.content, 0, 0)).scrollIntoView());
      });
    });
    return true;
  };

  useImperativeHandle(props.ref, () => ({
    setValue(value) {
      text.current = value;
      const current = editor.current;
      if (!current) return;
      save.current = preserver(value, current.roundtrip);
      current.builder.editor.action(replaceAll(value));
    },
    focus() {
      props.wantsFocus.current = true;
      focus();
    },
    insertImages(files) {
      putImages(files);
    },
    format() {
      // The visual view has its own toolbar.
    },
    formatJson: () => undefined,
  }));

  useEffect(() => {
    let gone = false;
    // A holder of its own, so that an editor being thrown away cannot clear the next one's.
    const root = document.createElement("div");
    host.current!.append(root);
    const hooks: VisualHooks = {
      from: () => latest.current.from,
      changed() {
        const current = editor.current;
        if (!current) return;
        const next = save.current(current.builder.getMarkdown());
        if (next === text.current) return;
        text.current = next;
        latest.current.onChange(next);
      },
      save: () => latest.current.onSave(),
      findLinks: (query) => latest.current.findLinks(query),
      loadImage: (target) => latest.current.loadImage?.(target) ?? Promise.resolve(null),
      takeImages: putImages,
      chooseImages: () => picker.current?.click(),
      openDocument: (path) => latest.current.onOpenLink?.(path),
    };
    const started = text.current;
    const creating = createVisual(root, started, hooks).then(
      (created) => {
        if (gone) return void created.builder.destroy();
        save.current = preserver(started, created.roundtrip);
        editor.current = created;
        // Set while the editor was being made.
        if (text.current !== started) {
          save.current = preserver(text.current, created.roundtrip);
          created.builder.editor.action(replaceAll(text.current));
        }
        if (props.wantsFocus.current) focus();
      },
      (error: unknown) => setFailed(error instanceof Error ? error.message : String(error)),
    );

    // A link never navigates by itself. In the text it takes Ctrl or Cmd, so a
    // plain click can put the cursor in it; in the link's popup, a click.
    const clicked = (event: MouseEvent) => {
      const link = (event.target as Element).closest?.("a[href]");
      if (!link) return;
      event.preventDefault();
      if (event.type === "click" && (!link.closest(".ProseMirror") || event.metaKey || event.ctrlKey))
        followLink(link.getAttribute("href")!, hooks);
    };
    root.addEventListener("click", clicked, true);
    root.addEventListener("auxclick", clicked, true);

    return () => {
      gone = true;
      const current = editor.current;
      editor.current = null;
      root.remove();
      void creating.then(() => current?.builder.destroy());
    };
    // The editor is made once; a new starting text means a new editor (a key).
  }, []);

  return (
    <div className="editor visual" data-mode="visual" data-language="markdown" ref={host}>
      <input
        ref={picker}
        type="file"
        accept="image/*"
        multiple
        hidden
        aria-label="Choose images"
        onChange={(event) => {
          const files = [...(event.target.files ?? [])];
          event.target.value = "";
          if (files.length) putImages(files);
        }}
      />
      {failed && (
        <p role="alert" className="problem">
          The visual view could not start ({failed}). Use the raw view.
        </p>
      )}
    </div>
  );
}
