/** Rows of a CSV text (or TSV, with a tab for `delimiter`), with quoted fields, doubled quotes and line breaks inside quotes. */
export function parseCsv(text: string, delimiter = ","): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') {
        field += '"';
        i++;
      } else if (c === '"') quoted = false;
      else field += c;
    } else if (c === '"' && field === "") quoted = true;
    else if (c === delimiter) {
      row.push(field);
      field = "";
    } else if (c === "\n" || c === "\r") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      row.push(field);
      rows.push(row);
      row = [];
      field = "";
    } else field += c;
  }
  if (field !== "" || row.length > 0) {
    row.push(field);
    rows.push(row);
  }
  return rows;
}

/** JSON laid out for reading, or the text as it is if it is not JSON. */
export function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

/** One field as CSV text: quoted, with quotes doubled, when it holds a comma, a quote or a line break. */
function field(value: string, delimiter: string): string {
  return value.includes(delimiter) || /["\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

/**
 * Rows as CSV text. `like` is the text the rows came from: its line ending
 * (CRLF or LF) and whether it ended with one are kept, so an edit to one cell
 * does not change the file in ways nobody asked for.
 */
export function formatCsv(rows: string[][], like = "", delimiter = ","): string {
  if (rows.length === 0) return "";
  const eol = like.includes("\r\n") ? "\r\n" : "\n";
  const final = like === "" || /[\r\n]$/.test(like);
  return rows.map((row) => row.map((value) => field(value, delimiter)).join(delimiter)).join(eol) + (final ? eol : "");
}

/** How many columns the table needs: the longest row, and at least one when there are rows. */
export function widthOf(rows: string[][]): number {
  return rows.reduce((most, row) => Math.max(most, row.length), rows.length > 0 ? 1 : 0);
}

/** Rows with one cell changed. A short row is filled out to reach it. */
export function withCell(rows: string[][], r: number, c: number, value: string): string[][] {
  return rows.map((row, i) => {
    if (i !== r) return row;
    const next = [...row];
    while (next.length <= c) next.push("");
    next[c] = value;
    return next;
  });
}

/** Rows with an empty row added at the end, as wide as the table. */
export function withRow(rows: string[][]): string[][] {
  return [...rows, Array<string>(Math.max(widthOf(rows), 1)).fill("")];
}

/** Rows with an empty column added at the end of every row. */
export function withColumn(rows: string[][]): string[][] {
  if (rows.length === 0) return [[""]];
  const width = widthOf(rows);
  return rows.map((row) => [...row, ...Array<string>(width - row.length).fill(""), ""]);
}

export function withoutRow(rows: string[][], r: number): string[][] {
  return rows.filter((_, i) => i !== r);
}

/** Rows with a column taken out of every row. Removing the last column leaves nothing. */
export function withoutColumn(rows: string[][], c: number): string[][] {
  const next = rows.map((row) => row.filter((_, i) => i !== c));
  return next.every((row) => row.length === 0) && widthOf(rows) <= 1 ? [] : next;
}
