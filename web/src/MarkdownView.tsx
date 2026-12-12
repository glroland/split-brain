import { useEffect, useMemo, useRef } from "react";
import { useImages } from "./context";
import { renderMarkdown } from "./render";

/**
 * Rendered, sanitised markdown. `onOpen` gets the path of a clicked document
 * link. Images in the domain are fetched with the person's token and shown
 * from temporary addresses; one that is not there is shown as its alt text.
 */
export function MarkdownView({ source, from, onOpen }: { source: string; from: string; onOpen?: (path: string) => void }) {
  const html = useMemo(() => renderMarkdown(source, from), [source, from]);
  const images = useImages();
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let live = true;
    for (const image of host.current?.querySelectorAll<HTMLImageElement>("img[data-image-path]") ?? []) {
      void images.load(image.getAttribute("data-image-path") ?? "").then((url) => {
        if (!live) return;
        if (url) {
          image.src = url;
        } else {
          const chip = document.createElement("span");
          chip.className = "md-image-missing";
          chip.textContent = `🖼 ${image.alt || "image"} (not found)`;
          image.replaceWith(chip);
        }
      });
    }
    return () => {
      live = false;
    };
  }, [html, images]);

  return (
    <div
      ref={host}
      className="markdown"
      onClick={(event) => {
        const link = (event.target as HTMLElement).closest("a[data-doc-path]");
        if (!link) return;
        event.preventDefault();
        onOpen?.(link.getAttribute("data-doc-path") ?? "");
      }}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
