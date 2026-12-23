import { describe, expect, it } from "vitest";
import { threadRows } from "./forum";
import { kindOf, typeBadge } from "./names";
import type { ForumMessage } from "./types";

const message = (id: string, parent: string | null, topic: string | null, text: string): ForumMessage => ({
  seq: 1, id, parent, topic, author: "user:1", via: null, at: "2026-12-23T09:00:00Z", text, deleted: false,
});

describe("threadRows", () => {
  it("puts each reply under the message it answers, threads in the order they began", () => {
    const rows = threadRows([
      message("a", null, "First", "one"),
      message("b", null, "Second", "two"),
      message("c", "a", null, "reply to a"),
      message("d", "c", null, "reply to the reply"),
      message("e", "b", null, "reply to b"),
    ]);
    expect(rows.map((row) => [row.message.id, row.depth, row.topic])).toEqual([
      ["a", 0, "First"],
      ["c", 1, "First"],
      ["d", 2, "First"],
      ["b", 0, "Second"],
      ["e", 1, "Second"],
    ]);
  });

  it("shows a reply whose parent was not loaded as a thread of its own", () => {
    const rows = threadRows([message("x", "missing", null, "orphan")]);
    expect(rows).toHaveLength(1);
    expect(rows[0]!.depth).toBe(0);
  });
});

describe("type badges", () => {
  it("name markdown MD and a forum F, and give every other type a short code", () => {
    expect(typeBadge("markdown")).toEqual({ code: "MD", family: "writing" });
    expect(typeBadge("forum")).toEqual({ code: "F", family: "forum" });
    expect(typeBadge("json").code).toBe("JSN");
    expect(typeBadge("image").family).toBe("media");
    expect(typeBadge("file")).toEqual({ code: "FIL", family: "other" });
    // A type the app has no code for gets its first three letters.
    expect(typeBadge("holodeck")).toEqual({ code: "HOL", family: "other" });
    expect(typeBadge("")).toEqual({ code: "FIL", family: "other" });
  });

  it("are the right width for a small box", () => {
    for (const kind of ["markdown", "text", "yaml", "json", "csv", "html", "image", "pdf", "forum", "file"]) {
      expect(typeBadge(kind).code.length).toBeLessThanOrEqual(3);
    }
  });

  it("know a .forum file is a forum", () => {
    expect(kindOf("team/chat.forum")).toBe("forum");
  });
});
