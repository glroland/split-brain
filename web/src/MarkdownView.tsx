import { useMemo } from "react";
import { renderMarkdown } from "./render";

/** Rendered, sanitised markdown. `onOpen` gets the path of a clicked document link. */
export function MarkdownView({ source, from, onOpen }: { source: string; from: string; onOpen?: (path: string) => void }) {
  const html = useMemo(() => renderMarkdown(source, from), [source, from]);
  return (
    <div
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
