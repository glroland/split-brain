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

/** Buttons that add or remove markdown around the selection. */
export function FormatBar({ onFormat }: { onFormat: (command: MarkupCommand) => void }) {
  return (
    <div className="format" role="toolbar" aria-label="Formatting">
      {buttons.map(([command, shown, label], i) =>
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
    </div>
  );
}
