import { useRef, useState } from "react";
import type { EditorHandle } from "./Editor";
import type { MarkupCommand } from "./markup";

const buttons: [MarkupCommand | "|", string, string][] = [
  ["h1", "H1", "Heading 1"],
  ["h2", "H2", "Heading 2"],
  ["h3", "H3", "Heading 3"],
  ["|", "", ""],
  ["bold", "B", "Bold"],
  ["italic", "I", "Italic"],
  ["code", "</>", "Code"],
  ["link", "🔗", "Link"],
  ["|", "", ""],
  ["bullet", "• List", "Bulleted list"],
  ["numbered", "1. List", "Numbered list"],
  ["task", "☑ List", "Checklist"],
  ["quote", "❝", "Quote"],
  ["|", "", ""],
  ["codeblock", "{ }", "Code block"],
  ["table", "▦", "Table"],
  ["rule", "―", "Divider"],
];

/** Buttons that add or remove markdown around the selection, and add images. The visual view has its own, so takes only images. */
export function FormatBar({ onFormat, onImages }: { onFormat?: (command: MarkupCommand) => void; onImages?: (files: File[]) => void }) {
  const picker = useRef<HTMLInputElement>(null);
  return (
    <div className="format" role="toolbar" aria-label="Formatting">
      {onFormat && buttons.map(([command, shown, label], i) =>
        command === "|" ? (
          <span key={i} className="sep" aria-hidden="true" />
        ) : (
          <button
            key={command}
            type="button"
            aria-label={label}
            title={label}
            // Keep the editor's selection: a click on a button must not take focus from it.
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onFormat(command)}
          >
            {shown}
          </button>
        ),
      )}
      {onImages && (
        <>
          {onFormat && <span className="sep" aria-hidden="true" />}
          <button
            type="button"
            aria-label="Add image"
            title="Add images"
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => picker.current?.click()}
          >
            {onFormat ? "🖼" : "🖼 Add image"}
          </button>
          <input
            ref={picker}
            type="file"
            accept="image/*"
            multiple
            hidden
            aria-label="Choose images"
            onChange={(event) => {
              const files = [...(event.target.files ?? [])];
              event.target.value = "";
              if (files.length) onImages(files);
            }}
          />
        </>
      )}
    </div>
  );
}

/** The toolbar for JSON: lays the text out, or says why it cannot. Other code types have none yet. */
export function CodeBar({ kind, editor }: { kind: string; editor: { current: EditorHandle | null } }) {
  const [error, setError] = useState<string>();
  if (kind !== "json") return null;
  return (
    <div className="format" role="toolbar" aria-label="JSON">
      <button
        type="button"
        title="Lay the JSON out with indentation"
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => setError(editor.current?.formatJson()?.error)}
      >
        Format
      </button>
      {error && (
        <span role="alert" className="problem">
          Not formatted: {error}
        </span>
      )}
    </div>
  );
}
