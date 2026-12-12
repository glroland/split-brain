import { describe, expect, it } from "vitest";
import { type ChatMessage, describeToolCall, toHistory } from "./chat";

describe("toHistory", () => {
  it("leaves out tool rows and joins a reply that a tool call split in two", () => {
    const messages: ChatMessage[] = [
      { role: "user", text: "find pelicans" },
      { role: "assistant", text: "Let me look." },
      { role: "tool", text: "", name: "search", status: "done" },
      { role: "assistant", text: "Found two." },
      { role: "user", text: "thanks" },
    ];
    expect(toHistory(messages)).toEqual([
      { role: "user", text: "find pelicans" },
      { role: "assistant", text: "Let me look.\nFound two." },
      { role: "user", text: "thanks" },
    ]);
  });

  it("drops the oldest turns when the conversation grows past what the API takes", () => {
    const messages: ChatMessage[] = Array.from({ length: 50 }, (_, n) => ({
      role: n % 2 === 0 ? "user" : "assistant",
      text: `turn ${n}`,
    }));
    const history = toHistory(messages);
    expect(history.length).toBeLessThanOrEqual(30);
    expect(history[0]!.role).toBe("user");
    expect(history[history.length - 1]!.text).toBe("turn 49");

    const big: ChatMessage[] = [
      { role: "user", text: "a".repeat(40_000) },
      { role: "assistant", text: "b".repeat(20_000) },
      { role: "user", text: "c" },
    ];
    // The long first turn goes, and with it the reply that would now start the conversation.
    expect(toHistory(big)).toEqual([{ role: "user", text: "c" }]);
  });
});

describe("describeToolCall", () => {
  it("says what each tool is doing", () => {
    expect(describeToolCall("search", { q: "pelican" })).toBe("Searching for “pelican”");
    expect(describeToolCall("search", { q: "pelican", tags: ["birds", "zoo"] })).toBe("Searching for “pelican” tagged birds, zoo");
    expect(describeToolCall("search", {})).toBe("Searching the documents");
    expect(describeToolCall("browse", {})).toBe("Looking in the top folder");
    expect(describeToolCall("browse", { path: "a/b" })).toBe("Looking in the folder “a/b”");
    expect(describeToolCall("get_document", { document: "a.md", section: "Plan/Steps" })).toBe("Reading “a.md” (Plan/Steps)");
    expect(describeToolCall("list_tags")).toBe("Listing tags");
    expect(describeToolCall("get_changes", { since: "2026-12-01" })).toBe("Checking what changed since “2026-12-01”");
    expect(describeToolCall("something_new")).toBe("something_new");
  });
});
