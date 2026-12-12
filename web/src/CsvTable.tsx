import { useMemo, useRef } from "react";
import { formatCsv, parseCsv, widthOf, withCell, withColumn, withoutColumn, withoutRow, withRow } from "./csv";

export type CsvView = "table" | "raw";

/** Table or Raw, for a CSV document. */
export function CsvViewSwitch({ view, onChange }: { view: CsvView; onChange: (view: CsvView) => void }) {
  return (
    <span role="group" aria-label="View" className="modes">
      <button type="button" aria-pressed={view === "table"} onClick={() => onChange("table")}>
        Table
      </button>
      <button type="button" aria-pressed={view === "raw"} onClick={() => onChange("raw")}>
        Raw
      </button>
    </span>
  );
}

/**
 * A CSV text as a grid of cells to edit. The text is the only state: every
 * change makes new text, so the same document can be shown as raw text too.
 * The first row is shown as the header.
 */
export function CsvTable({ value, onChange, delimiter = "," }: { value: string; onChange: (text: string) => void; delimiter?: string }) {
  const rows = useMemo(() => parseCsv(value, delimiter), [value, delimiter]);
  const width = widthOf(rows);
  const grid = useRef<HTMLTableElement>(null);
  const change = (next: string[][]) => onChange(formatCsv(next, value, delimiter));

  /** Enter goes down a row (up with Shift), in the same column. */
  function onKeyDown(event: React.KeyboardEvent<HTMLInputElement>, r: number, c: number) {
    if (event.key !== "Enter") return;
    event.preventDefault();
    const to = r + (event.shiftKey ? -1 : 1);
    grid.current?.querySelector<HTMLInputElement>(`input[data-cell="${to}:${c}"]`)?.focus();
  }

  const cell = (r: number, c: number) => (
    <input
      aria-label={`Row ${r + 1}, column ${c + 1}`}
      data-cell={`${r}:${c}`}
      value={rows[r]![c] ?? ""}
      onChange={(event) => change(withCell(rows, r, c, event.target.value))}
      onKeyDown={(event) => onKeyDown(event, r, c)}
    />
  );

  return (
    <div className="csv-edit">
      {rows.length > 0 && (
        <div className="csv" role="region" aria-label="Table" tabIndex={0}>
          <table ref={grid}>
            <thead>
              <tr className="remove-columns">
                <td />
                {Array.from({ length: width }, (_, c) => (
                  <td key={c}>
                    <button type="button" title={`Remove column ${c + 1}`} aria-label={`Remove column ${c + 1}`} onClick={() => change(withoutColumn(rows, c))}>
                      ×
                    </button>
                  </td>
                ))}
              </tr>
              <tr>
                <td />
                {Array.from({ length: width }, (_, c) => (
                  <th key={c}>{cell(0, c)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.slice(1).map((_, i) => (
                <tr key={i}>
                  <td>
                    <button type="button" title={`Remove row ${i + 2}`} aria-label={`Remove row ${i + 2}`} onClick={() => change(withoutRow(rows, i + 1))}>
                      ×
                    </button>
                  </td>
                  {Array.from({ length: width }, (_, c) => (
                    <td key={c}>{cell(i + 1, c)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {rows.length === 0 && <p className="meta">This file is empty. Add a column to start a table.</p>}
      <p className="actions">
        <button type="button" onClick={() => change(withColumn(rows))}>
          Add column
        </button>{" "}
        <button type="button" disabled={rows.length === 0} onClick={() => change(withRow(rows))}>
          Add row
        </button>
      </p>
    </div>
  );
}
