import type { ForumMessage } from "./types";

/** What stands in for a deleted message, as the API sends it. */
export const DELETED = "<deleted>";

export interface ForumRow {
  message: ForumMessage;
  /** How many replies deep: 0 for the first message of a thread. */
  depth: number;
  /** The thread's topic, which a reply shares with the message that began it. */
  topic: string | null;
}

/**
 * The messages as the rows of a table: threads in the order they began, each
 * followed by its replies, a reply under the message it answers. A reply whose
 * parent is not among the messages (not loaded) is shown as a thread of its own.
 */
export function threadRows(messages: ForumMessage[]): ForumRow[] {
  const known = new Set(messages.map((message) => message.id));
  const children = new Map<string, ForumMessage[]>();
  const roots: ForumMessage[] = [];
  for (const message of messages) {
    if (message.parent && known.has(message.parent)) {
      children.set(message.parent, [...(children.get(message.parent) ?? []), message]);
    } else {
      roots.push(message);
    }
  }
  const rows: ForumRow[] = [];
  const walk = (message: ForumMessage, depth: number, topic: string | null) => {
    rows.push({ message, depth, topic });
    for (const reply of children.get(message.id) ?? []) walk(reply, depth + 1, topic);
  };
  for (const root of roots) walk(root, 0, root.topic);
  return rows;
}
