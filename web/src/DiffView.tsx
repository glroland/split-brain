/** Drops git's header lines (`diff --git`, `index`, `---`, `+++`) from before each file's first change. */
function changedLines(diff: string): string[] {
  let header = false;
  return diff.replace(/\n$/, "").split("\n").filter((line) => {
    if (line.startsWith("diff --git ")) header = true;
    else if (line.startsWith("@@") || line.startsWith("Binary files ")) header = false;
    return !header;
  });
}

/** A unified diff, with added and removed lines coloured. */
export function DiffView({ diff, label }: { diff: string; label: string }) {
  const lines = changedLines(diff);
  // A move alone changes no line.
  if (lines.length === 0) return null;
  return (
    <pre className="diff" aria-label={label}>
      {lines.map((line, i) => {
        const kind = line.startsWith("@@")
          ? "hunk"
          : line.startsWith("+")
            ? "add"
            : line.startsWith("-")
              ? "del"
              : "same";
        return (
          <span key={i} className={kind}>
            {line}
            {"\n"}
          </span>
        );
      })}
    </pre>
  );
}
