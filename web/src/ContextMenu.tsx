import { type KeyboardEvent, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";

export interface MenuItem {
  label: string;
  onSelect: () => void;
  danger?: boolean;
  /** For a menu that picks one thing: whether this is the one picked. */
  checked?: boolean;
}

/** A menu of actions at a point on the page, as in a right click. `null` is a divider. */
export function ContextMenu({
  x,
  y,
  label,
  items,
  anchor,
  onClose,
}: {
  x: number;
  y: number;
  label: string;
  items: (MenuItem | null)[];
  /** The button that opened the menu: pressing it is left to the button. */
  anchor?: RefObject<HTMLElement | null>;
  onClose: () => void;
}) {
  const menu = useRef<HTMLUListElement>(null);
  const [at, setAt] = useState({ x, y });

  // Keep the menu on screen, and put the focus in it.
  useLayoutEffect(() => {
    const box = menu.current?.getBoundingClientRect();
    if (box) {
      setAt({
        x: Math.max(4, Math.min(x, window.innerWidth - box.width - 4)),
        y: Math.max(4, Math.min(y, window.innerHeight - box.height - 4)),
      });
    }
    menu.current?.querySelector<HTMLElement>('[role^="menuitem"]')?.focus();
  }, [x, y]);

  useEffect(() => {
    const away = (event: Event) => {
      const target = event.target as Node;
      if (!menu.current?.contains(target) && !anchor?.current?.contains(target)) onClose();
    };
    const close = () => onClose();
    document.addEventListener("mousedown", away);
    document.addEventListener("contextmenu", away);
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    document.addEventListener("scroll", close, true);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("contextmenu", away);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
      document.removeEventListener("scroll", close, true);
    };
  }, [onClose, anchor]);

  function onKeyDown(event: KeyboardEvent) {
    const entries = Array.from(menu.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? []);
    const at = entries.indexOf(document.activeElement as HTMLElement);
    const go = (to: HTMLElement | undefined) => {
      event.preventDefault();
      to?.focus();
    };
    switch (event.key) {
      case "ArrowDown":
        return go(entries[(at + 1) % entries.length]);
      case "ArrowUp":
        return go(entries[(at - 1 + entries.length) % entries.length]);
      case "Home":
        return go(entries[0]);
      case "End":
        return go(entries.at(-1));
      case "Escape":
      case "Tab":
        event.preventDefault();
        return onClose();
    }
  }

  return (
    <ul ref={menu} className="context-menu" role="menu" aria-label={label} style={{ left: at.x, top: at.y }} onKeyDown={onKeyDown}>
      {items.map((item, i) =>
        item ? (
          <li key={item.label} role="none">
            <button
              type="button"
              role={item.checked === undefined ? "menuitem" : "menuitemradio"}
              aria-checked={item.checked}
              tabIndex={-1}
              className={item.danger ? "destructive" : undefined}
              onClick={() => {
                onClose();
                item.onSelect();
              }}
            >
              {item.label}
            </button>
          </li>
        ) : (
          <li key={`line-${i}`} role="separator" />
        ),
      )}
    </ul>
  );
}
