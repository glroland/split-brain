/** `[[` offers documents and inserts an ordinary relative link. */
import { Plugin, PluginKey } from "@milkdown/kit/prose/state";
import type { EditorView } from "@milkdown/kit/prose/view";
import { relativeLink } from "../links";
import type { LinkTarget } from "../Editor";

interface Hooks {
  from(): string;
  findLinks(query: string): Promise<LinkTarget[]>;
}

/** What has been typed after `[[` just before the cursor, and where the `[[` starts. */
function typed(view: EditorView): { from: number; to: number; query: string } | null {
  const { selection } = view.state;
  const { $from } = selection;
  if (!selection.empty || !$from.parent.isTextblock || $from.parent.type.spec.code) return null;
  const before = $from.parent.textBetween(0, $from.parentOffset, undefined, "\ufffc");
  const found = /\[\[([^[\]\n]*)$/.exec(before);
  return found ? { from: $from.pos - found[0].length, to: $from.pos, query: found[1]! } : null;
}

export function wikiLinks(hooks: Hooks): Plugin {
  let list: HTMLElement | null = null;
  let targets: LinkTarget[] = [];
  let chosen = 0;
  let asked = "";
  /** The `[[` whose list was closed with Escape. */
  let dismissed = -1;

  const close = () => {
    list?.remove();
    list = null;
    targets = [];
    asked = "";
  };

  const insert = (view: EditorView, target: LinkTarget) => {
    const at = typed(view);
    const link = view.state.schema.marks.link;
    if (!at || !link) return close();
    const text = view.state.schema.text(target.title, [link.create({ href: relativeLink(hooks.from(), target.path) })]);
    view.dispatch(view.state.tr.replaceWith(at.from, at.to, text).removeStoredMark(link));
    close();
    view.focus();
  };

  const draw = (view: EditorView) => {
    const at = typed(view);
    if (!at || !targets.length) return void list?.remove();
    list ??= document.createElement("ul");
    list.className = "sb-links";
    list.setAttribute("role", "listbox");
    list.setAttribute("aria-label", "Documents to link");
    list.replaceChildren(
      ...targets.map((target, i) => {
        const item = document.createElement("li");
        item.setAttribute("role", "option");
        item.setAttribute("aria-selected", String(i === chosen));
        const path = document.createElement("small");
        path.textContent = target.path;
        item.append(target.title, path);
        item.addEventListener("mousedown", (event) => {
          event.preventDefault();
          insert(view, target);
        });
        return item;
      }),
    );
    if (!list.isConnected) document.body.append(list);
    try {
      const spot = view.coordsAtPos(at.from);
      list.style.left = `${Math.max(8, Math.min(spot.left, window.innerWidth - list.offsetWidth - 8))}px`;
      list.style.top = `${spot.bottom + 4}px`;
    } catch {
      // Without layout there is nowhere to put it; it stays where it is.
    }
  };

  return new Plugin({
    key: new PluginKey("split-brain-links"),
    props: {
      handleKeyDown(view, event) {
        if (!list?.isConnected) return false;
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          chosen = (chosen + (event.key === "ArrowDown" ? 1 : targets.length - 1)) % targets.length;
          draw(view);
        } else if (event.key === "Enter" || event.key === "Tab") {
          insert(view, targets[chosen]!);
        } else if (event.key === "Escape") {
          dismissed = typed(view)?.from ?? -1;
          close();
        } else return false;
        event.preventDefault();
        return true;
      },
      handleDOMEvents: {
        blur: () => {
          close();
          return false;
        },
      },
    },
    view: () => ({
      update(view) {
        const at = typed(view);
        if (!at) {
          dismissed = -1;
          return close();
        }
        if (at.from === dismissed) return;
        const key = `${at.from}:${at.query}`;
        if (key === asked) return;
        asked = key;
        void hooks.findLinks(at.query).then((found) => {
          if (asked !== key) return;
          targets = found;
          chosen = 0;
          draw(view);
        });
      },
      destroy: close,
    }),
  });
}
