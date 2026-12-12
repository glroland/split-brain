// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { CsvTable } from "./CsvTable";

afterEach(cleanup);

/** Holds the text the way a screen does, and shows it for the test to read. */
function Harness({ start, delimiter }: { start: string; delimiter?: string }) {
  const [text, setText] = useState(start);
  return (
    <>
      <CsvTable value={text} onChange={setText} delimiter={delimiter} />
      <output aria-label="text">{text}</output>
    </>
  );
}
const text = () => screen.getByLabelText("text").textContent;
const cell = (r: number, c: number) => screen.getByLabelText(`Row ${r}, column ${c}`) as HTMLInputElement;

describe("CsvTable", () => {
  it("shows the cells, the first row as the header", () => {
    render(<Harness start={"name,qty\nbolt,4\nnut,9\n"} />);
    expect(cell(1, 1).value).toBe("name");
    expect(cell(3, 2).value).toBe("9");
    expect(screen.getAllByRole("columnheader")).toHaveLength(2);
  });

  it("changes one cell and writes the rest as it was", () => {
    render(<Harness start={"name,qty\r\nbolt,4\r\n"} />);
    fireEvent.change(cell(2, 2), { target: { value: "5" } });
    expect(text()).toBe("name,qty\r\nbolt,5\r\n");
  });

  it("quotes a cell that now holds a comma", () => {
    render(<Harness start={"a,b\n1,2\n"} />);
    fireEvent.change(cell(2, 1), { target: { value: "x, y" } });
    expect(text()).toBe('a,b\n"x, y",2\n');
  });

  it("adds and removes rows and columns", () => {
    render(<Harness start={"a,b\n1,2\n"} />);
    fireEvent.click(screen.getByRole("button", { name: "Add row" }));
    expect(text()).toBe("a,b\n1,2\n,\n");
    fireEvent.click(screen.getByRole("button", { name: "Add column" }));
    expect(text()).toBe("a,b,\n1,2,\n,,\n");
    fireEvent.click(screen.getByRole("button", { name: "Remove row 3" }));
    expect(text()).toBe("a,b,\n1,2,\n");
    fireEvent.click(screen.getByRole("button", { name: "Remove column 1" }));
    expect(text()).toBe("b,\n2,\n");
  });

  it("starts a table from an empty file", () => {
    render(<Harness start="" />);
    expect(screen.getByText(/This file is empty/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Add row" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Add column" }));
    fireEvent.change(cell(1, 1), { target: { value: "title" } });
    expect(text()).toBe("title\n");
  });

  it("moves down a row with Enter and up with Shift+Enter", () => {
    render(<Harness start={"a,b\n1,2\n"} />);
    cell(1, 2).focus();
    fireEvent.keyDown(cell(1, 2), { key: "Enter" });
    expect(document.activeElement).toBe(cell(2, 2));
    fireEvent.keyDown(cell(2, 2), { key: "Enter", shiftKey: true });
    expect(document.activeElement).toBe(cell(1, 2));
  });

  it("edits tab separated text, leaving commas alone", () => {
    render(<Harness start={"a\tb,c\n1\t2\n"} delimiter={"\t"} />);
    expect(cell(1, 2).value).toBe("b,c");
    fireEvent.change(cell(2, 2), { target: { value: "x\ty" } });
    expect(text()).toBe('a\tb,c\n1\t"x\ty"\n');
  });
});
