/** Milkdown set up for Split Brain: only the Crepe features wanted, and our own images, links and `[[`. */
import { editorViewOptionsCtx, parserCtx, serializerCtx } from "@milkdown/kit/core";
import { imageSchema, remarkPreserveEmptyLinePlugin } from "@milkdown/kit/preset/commonmark";
import { Plugin, PluginKey } from "@milkdown/kit/prose/state";
import type { EditorView, NodeView } from "@milkdown/kit/prose/view";
import { $prose, $view } from "@milkdown/kit/utils";
import { CrepeBuilder } from "@milkdown/crepe/builder";
import { blockEdit } from "@milkdown/crepe/feature/block-edit";
import { cursor } from "@milkdown/crepe/feature/cursor";
import { linkTooltip } from "@milkdown/crepe/feature/link-tooltip";
import { listItem } from "@milkdown/crepe/feature/list-item";
import { placeholder } from "@milkdown/crepe/feature/placeholder";
import { table } from "@milkdown/crepe/feature/table";
import { toolbar } from "@milkdown/crepe/feature/toolbar";
import { topBar } from "@milkdown/crepe/feature/top-bar";
import { resolveTarget } from "../links";
import { wikiLinks } from "./wikilinks";
import type { LinkTarget } from "../Editor";

export interface VisualHooks {
  /** The path of the page, for relative links. */
  from(): string;
  changed(): void;
  save(): void;
  findLinks(query: string): Promise<LinkTarget[]>;
  loadImage(target: string): Promise<string | null>;
  /** Takes pasted or dropped images; false when images cannot be added here. */
  takeImages(files: File[]): boolean;
  /** Asks for image files to add, for the toolbar's button. */
  chooseImages(): void;
  openDocument(path: string): void;
}

const imagesIn = (list: FileList | null | undefined) => [...(list ?? [])].filter((file) => file.type.startsWith("image/"));

/**
 * An image in the domain is fetched with the person's token. No other address
 * is ever given to an `img`, so a page cannot make the browser fetch from
 * elsewhere (F51).
 */
function imageView(source: string, alt: string, hooks: VisualHooks): NodeView {
  const dom = document.createElement("span");
  dom.className = "sb-image";
  const chip = (text: string) => {
    const shown = document.createElement("span");
    shown.className = "md-image-missing";
    shown.textContent = `🖼 ${alt || "image"}${text}`;
    dom.replaceChildren(shown);
  };
  chip("");
  if (/^[a-z][a-z0-9+.-]*:|^\/\//i.test(source)) chip(" (outside this domain, not loaded)");
  else
    void hooks.loadImage(source).then((url) => {
      if (!url) return chip(" (not found)");
      const image = document.createElement("img");
      image.alt = alt;
      image.src = url;
      dom.replaceChildren(image);
    });
  return { dom, ignoreMutation: () => true };
}

/** Follows a link: a document in the domain here, a web or mail address in a new tab, anything else not at all. */
export function followLink(href: string, hooks: Pick<VisualHooks, "from" | "openDocument">): void {
  const found = resolveTarget(hooks.from(), href);
  if (found) hooks.openDocument(found.path);
  else if (/^(https?|mailto):/i.test(href)) window.open(href, "_blank", "noopener,noreferrer");
}

const imageIcon =
  '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M19 5v14H5V5h14m0-2H5c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h14c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2zm-4.86 8.86-3 3.87L9 13.14 6 17h12l-3.86-5.14z"/></svg>';

export async function createVisual(root: HTMLElement, markdown: string, hooks: VisualHooks) {
  const builder = new CrepeBuilder({ root, defaultValue: markdown });
  builder
    .addFeature(cursor)
    .addFeature(listItem)
    .addFeature(linkTooltip)
    .addFeature(blockEdit)
    .addFeature(toolbar)
    .addFeature(topBar, {
      buildTopBar: (groups) => {
        groups.getGroup("insert").addItem("add-image", {
          icon: imageIcon,
          label: "Add image",
          active: () => false,
          onRun: () => hooks.chooseImages(),
        });
      },
    })
    .addFeature(placeholder, { text: "Type, or / for a list of blocks", mode: "block" })
    .addFeature(table);

  const events = $prose(
    () =>
      new Plugin({
        key: new PluginKey("split-brain-events"),
        props: {
          handleKeyDown(_view, event) {
            if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "s") return false;
            event.preventDefault();
            hooks.save();
            return true;
          },
          handlePaste(_view, event) {
            const files = imagesIn(event.clipboardData?.files);
            if (!files.length || !hooks.takeImages(files)) return false;
            event.preventDefault();
            return true;
          },
          handleDrop(_view, event) {
            const files = imagesIn((event as DragEvent).dataTransfer?.files);
            if (!files.length || !hooks.takeImages(files)) return false;
            event.preventDefault();
            return true;
          },
        },
        // Told of every change as it happens, so that nothing typed is missed by a save.
        view: () => ({
          update(view: EditorView, previous) {
            if (!view.state.doc.eq(previous.doc)) hooks.changed();
          },
        }),
      }),
  );

  builder.editor
    .config((ctx) =>
      ctx.update(editorViewOptionsCtx, (options) => ({
        ...options,
        attributes: { "aria-label": "Document text", role: "textbox", "aria-multiline": "true" },
      })),
    )
    .use(events)
    .use($prose(() => wikiLinks(hooks)))
    .use($view(imageSchema.node, () => (node) => imageView(String(node.attrs.src), String(node.attrs.alt ?? ""), hooks)));

  // Without this an empty line is saved as `<br />`.
  await builder.editor.remove(remarkPreserveEmptyLinePlugin);
  await builder.create();

  /** What the editor writes for some markdown, unedited. */
  const roundtrip = (text: string) => builder.editor.action((ctx) => ctx.get(serializerCtx)(ctx.get(parserCtx)(text)));
  return { builder, roundtrip };
}
