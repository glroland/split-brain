/** One line of the chat window: what was said, or a tool the model is using. */
export interface ChatMessage {
  role: "user" | "assistant" | "tool";
  text: string;
  /** Tool rows only: which call, what it is, and whether it has finished. */
  index?: number;
  name?: string;
  arguments?: Record<string, unknown>;
  status?: "running" | "done";
}

export interface ChatStatus {
  /** The server has a model to talk to. */
  available: boolean;
  /** A domain admin has turned chat on for the domain. */
  enabled: boolean;
}

/** The API's limits on what a question may carry, with room to spare. */
const MAX_TURNS = 30;
const MAX_CHARS = 50_000;

/**
 * The conversation as the API takes it: the person's and the assistant's
 * turns only. Tool rows are for display, and a reply that a tool call split
 * in two goes back as one turn. The oldest turns are dropped when the
 * conversation outgrows what the API accepts.
 */
export function toHistory(messages: ChatMessage[]): { role: "user" | "assistant"; text: string }[] {
  const turns: { role: "user" | "assistant"; text: string }[] = [];
  for (const message of messages) {
    if (message.role === "tool") continue;
    const last = turns[turns.length - 1];
    if (message.role === "assistant" && last?.role === "assistant") last.text += `\n${message.text}`;
    else turns.push({ role: message.role, text: message.text });
  }
  let size = turns.reduce((sum, turn) => sum + turn.text.length, 0);
  while (turns.length > MAX_TURNS || size > MAX_CHARS) {
    size -= turns.shift()?.text.length ?? 0;
  }
  // A conversation starts with the person.
  while (turns[0]?.role === "assistant") turns.shift();
  return turns;
}

function quoted(value: unknown): string {
  return typeof value === "string" && value.trim() ? ` “${value.trim()}”` : "";
}

/** What a tool is doing, in the person's terms. */
export function describeToolCall(name: string, args: Record<string, unknown> = {}): string {
  switch (name) {
    case "search": {
      const tags = Array.isArray(args.tags) ? args.tags.filter((tag) => typeof tag === "string") : [];
      const what = [quoted(args.q).trim(), ...(tags.length ? [`tagged ${tags.join(", ")}`] : [])].filter(Boolean);
      return what.length ? `Searching for ${what.join(" ")}` : "Searching the documents";
    }
    case "browse":
      return typeof args.path === "string" && args.path.trim() ? `Looking in the folder${quoted(args.path)}` : "Looking in the top folder";
    case "get_document":
      return `Reading${quoted(args.document)}${typeof args.section === "string" && args.section ? ` (${args.section})` : ""}`;
    case "list_tags":
      return "Listing tags";
    case "get_backlinks":
      return `Finding what links to${quoted(args.document)}`;
    case "get_history":
      return `Reading the history of${quoted(args.document)}`;
    case "get_changes":
      return `Checking what changed since${quoted(args.since)}`;
    default:
      return name;
  }
}
