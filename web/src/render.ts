import DOMPurify from "dompurify";
import MarkdownIt from "markdown-it";
import { resolveLink, resolveTarget } from "./links";

// Raw HTML in a document is shown as text, never run. The sanitiser is a
// second line of defence, and the content security policy a third.
const parser = new MarkdownIt({ html: false, linkify: true });

/**
 * Safe HTML for a document's markdown. Links to other documents carry
 * `data-doc-path`, which the viewer resolves when clicked; other links open
 * in a new tab. An image in the domain carries `data-image-path` and no
 * `src`: the viewer fetches it with the person's token and shows it from a
 * temporary address. Any other image is never loaded, so a page cannot make
 * the browser fetch from elsewhere; it is shown as a link or its alt text.
 */
export function renderMarkdown(source: string, from: string): string {
  const html = parser.render(source);
  const clean = DOMPurify.sanitize(html, {
    FORBID_TAGS: ["style", "form", "input", "button", "iframe"],
    FORBID_ATTR: ["style"],
    RETURN_DOM: true,
  }) as HTMLElement;
  for (const image of clean.querySelectorAll("img")) {
    const src = image.getAttribute("src") ?? "";
    const alt = image.getAttribute("alt") ?? "";
    const inDomain = resolveTarget(from, src);
    if (inDomain) {
      for (const name of image.getAttributeNames()) {
        if (!["alt", "title"].includes(name)) image.removeAttribute(name);
      }
      image.setAttribute("data-image-path", inDomain.path);
      image.className = "md-image";
      continue;
    }
    const label = `🖼 ${alt || "image"}`;
    if (/^https?:/i.test(src)) {
      const link = document.createElement("a");
      link.textContent = `${label} (external, not loaded)`;
      link.setAttribute("href", src);
      image.replaceWith(link);
    } else {
      const chip = document.createElement("span");
      chip.className = "md-image-missing";
      chip.textContent = label;
      image.replaceWith(chip);
    }
  }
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
