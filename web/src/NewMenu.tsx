import { useRef, useState } from "react";
import { ContextMenu } from "./ContextMenu";
import { Icon } from "./Icon";
import { Link } from "./Link";
import { navigate } from "./router";

/** What the New menu asks the screen to start, beyond going to a page. */
export type NewChoice = "forum" | "folder" | "import";

/**
 * The New button. Pressed on its own it starts a markdown document, as it
 * always did; its arrow lists the other things you can create.
 */
export function NewMenu({ base, current, onChoose }: { base: string; current: boolean; onChoose: (choice: NewChoice) => void }) {
  const caret = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);

  function open() {
    const box = caret.current?.getBoundingClientRect();
    setAt({ x: box?.left ?? 0, y: box?.bottom ?? 0 });
  }

  return (
    <span className={`split${current ? " current" : ""}`}>
      <Link to={`${base}/new`} className={current ? "current" : undefined}>
        <Icon name="new" />
        New
      </Link>
      <button
        ref={caret}
        type="button"
        className="caret"
        aria-label="More ways to create"
        aria-haspopup="menu"
        aria-expanded={at !== null}
        onClick={() => (at ? setAt(null) : open())}
      >
        ▾
      </button>
      {at && (
        <ContextMenu
          x={at.x}
          y={at.y}
          label="Create"
          onClose={() => setAt(null)}
          items={[
            { label: "New Markdown Document", onSelect: () => navigate(`${base}/new`) },
            { label: "New Forum", onSelect: () => onChoose("forum") },
            { label: "New Folder", onSelect: () => onChoose("folder") },
            { label: "Import from URL", onSelect: () => onChoose("import") },
            null,
            { label: "Upload Files", onSelect: () => navigate(`${base}/upload`) },
          ]}
        />
      )}
    </span>
  );
}
