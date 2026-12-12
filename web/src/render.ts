import DOMPurify from "dompurify";
import MarkdownIt from "markdown-it";
import { resolveLink } from "./links";

// Raw HTML in a document is shown as text, never run. The sanitiser is a
// second line of defence, and the content security policy a third.
const parser = new MarkdownIt({ html: false, linkify: true });

/**
 * Safe HTML for a document's markdown. Links to other documents carry
 * `data-doc-path`, which the viewer resolves when clicked; other links open
 * in a new tab. Images are not loaded (phase 1b adds attachments).
 */
export function renderMarkdown(source: string, from: string): string {
  const html = parser.render(source);
  const clean = DOMPurify.sanitize(html, {
    FORBID_TAGS: ["img", "style", "form", "input", "button", "iframe"],
    FORBID_ATTR: ["style"],
    RETURN_DOM: true,
  }) as HTMLElement;
  for (const link of clean.querySelectorAll("a")) {
    const href = link.getAttribute("href") ?? "";
    const target = resolveLink(from, href);
    if (target) {
      link.setAttribute("data-doc-path", target.path);
      link.setAttribute("href", "#");
    } else if (/^https?:/i.test(href)) {
      link.setAttribute("target", "_blank");
      link.setAttribute("rel", "noopener noreferrer");
    } else if (!href.startsWith("#")) {
      link.removeAttribute("href");
    }
  }
  return clean.innerHTML;
}
