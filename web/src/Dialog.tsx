import { type ReactNode, useEffect, useId, useRef } from "react";

/** A modal box over the page. Escape or a click outside closes it. */
export function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const heading = useId();
  const box = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(document.activeElement);

  useEffect(() => {
    // Focus goes to the first field, or to the box, and comes back on close.
    const first = box.current?.querySelector<HTMLElement>("input, select, textarea, button");
    (box.current?.querySelector<HTMLElement>("[autofocus], [data-autofocus]") ?? first ?? box.current)?.focus();
    const back = opener.current;
    return () => (back instanceof HTMLElement ? back.focus() : undefined);
  }, []);

  return (
    <div
      className="backdrop"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={box}
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={heading}
        tabIndex={-1}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onClose();
          }
        }}
      >
        <h2 id={heading}>{title}</h2>
        {children}
      </div>
    </div>
  );
}
