import { type ReactNode, useCallback, useRef, useState } from "react";
import { ContextMenu, type MenuItem } from "./ContextMenu";

/** A button that drops a menu under itself. Pressing it again closes the menu. */
export function MenuButton({
  menu,
  items,
  className,
  label,
  children,
}: {
  /** What the menu is called. */
  menu: string;
  items: (MenuItem | null)[];
  className: string;
  /** The button's name, when its text does not say enough. */
  label?: string;
  children: ReactNode;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const close = useCallback(() => setAt(null), []);

  return (
    <>
      <button
        ref={button}
        type="button"
        className={className}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={at !== null}
        onClick={() => {
          const box = button.current?.getBoundingClientRect();
          setAt(at ? null : { x: box?.left ?? 0, y: (box?.bottom ?? 0) + 4 });
        }}
      >
        {children}
        <span className="chevron" aria-hidden="true">▾</span>
      </button>
      {at && <ContextMenu x={at.x} y={at.y} label={menu} items={items} anchor={button} onClose={close} />}
    </>
  );
}
