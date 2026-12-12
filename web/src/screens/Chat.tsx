import { type FormEvent, type KeyboardEvent, useEffect, useRef, useState } from "react";
import { ApiError } from "../api";
import { type ChatMessage, describeToolCall, toHistory } from "../chat";
import { useDomain, useSession } from "../context";
import { MarkdownView } from "../MarkdownView";
import { navigate } from "../router";
import { encodePath } from "../links";
import { canWrite, type Summary } from "../types";

/**
 * The conversation. The model is the server's, and only reads: it searches
 * and opens documents in this domain with the caller's own role. Everything
 * it does arrives as events, so each tool call shows as a line of its own.
 * `documentId` is the document open on screen, which the model is shown.
 */
export function Chat({ documentId, onNavigate }: { documentId?: string; onNavigate: () => void }) {
  const { api } = useSession();
  const domain = useDomain();
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string>();
  const [notice, setNotice] = useState<string>();
  const controller = useRef<AbortController | null>(null);

  // Keep the newest line in view while an answer arrives, but only while the
  // reader is already near the bottom, so scrolling up to reread is not fought.
  const list = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  useEffect(() => {
    const el = list.current;
    if (el && follow.current) el.scrollTop = el.scrollHeight;
  }, [messages, sending, error]);

  // Leaving the domain stops a question in flight.
  useEffect(() => () => controller.current?.abort(), []);

  async function send(event?: FormEvent) {
    event?.preventDefault();
    const message = draft.trim();
    if (!message || sending) return;
    const history = toHistory(messages);
    setMessages((now) => [...now, { role: "user", text: message }]);
    setDraft("");
    setError(undefined);
    setNotice(undefined);
    setSending(true);
    follow.current = true;
    const mine = new AbortController();
    controller.current = mine;
    let finished = false;
    try {
      await api.stream(
        `/domains/${domain.id}/chat`,
        { message, history, document: documentId },
        (found) => {
          if (typeof found.text === "string") {
            const text = found.text;
            setMessages((now) => [...now, { role: "assistant", text }]);
          } else if (found.tool && typeof found.tool === "object") {
            const call = found.tool as { index: number; name: string; arguments?: Record<string, unknown>; status: "running" | "done" };
            setMessages((now) =>
              call.status === "running"
                ? [...now, { role: "tool", text: "", index: call.index, name: call.name, arguments: call.arguments, status: "running" }]
                : now.map((row) => (row.role === "tool" && row.index === call.index ? { ...row, status: "done" } : row)),
            );
          } else if (typeof found.error === "string") {
            finished = true;
            setError(found.error);
          } else if (found.done === true) {
            finished = true;
          }
        },
        mine.signal,
      );
      if (!finished && !mine.signal.aborted) setError("The answer was cut short.");
    } catch (failure) {
      if (!mine.signal.aborted) setError(failure instanceof ApiError ? failure.message : "The chat could not be reached.");
    } finally {
      // A call that never finished is not left spinning.
      setMessages((now) => now.map((row) => (row.status === "running" ? { ...row, status: "done" } : row)));
      setSending(false);
      if (controller.current === mine) controller.current = null;
    }
  }

  function clear() {
    controller.current?.abort();
    setMessages([]);
    setDraft("");
    setError(undefined);
    setNotice(undefined);
    follow.current = true;
  }

  async function open(path: string) {
    setNotice(undefined);
    try {
      const page = await api.get<{ items: Summary[] }>(`/domains/${domain.id}/documents`, { query: { prefix: path, limit: 5 } });
      const found = page.items.find((item) => item.path === path);
      if (found) {
        navigate(`/d/${domain.id}/doc/${found.id}`);
        onNavigate();
      } else if (canWrite(domain) && path.toLowerCase().endsWith(".md")) {
        const folder = path.split("/").slice(0, -1).join("/");
        navigate(`/d/${domain.id}/browse/${encodePath(folder)}?new=${encodeURIComponent(path)}`);
        onNavigate();
      } else {
        setNotice(`${path} does not exist.`);
      }
    } catch (failure) {
      setNotice(failure instanceof Error ? failure.message : "That could not be opened.");
    }
  }

  function keys(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void send();
    }
  }

  return (
    <div className="chat">
      <div
        className="chat-messages"
        ref={list}
        role="log"
        aria-live="polite"
        onScroll={() => {
          const el = list.current;
          if (el) follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
      >
        {messages.length === 0 && (
          <p className="chat-hint">
            Ask about the documents in {domain.name}. I can search and read them, but not change anything.
          </p>
        )}
        {messages.map((message, n) =>
          message.role === "tool" ? (
            <p key={n} className="chat-tool" data-status={message.status}>
              <span className="chat-spinner" aria-hidden="true" />
              {describeToolCall(message.name ?? "", message.arguments)}
            </p>
          ) : message.role === "user" ? (
            <p key={n} className="chat-user">{message.text}</p>
          ) : (
            <div key={n} className="chat-assistant">
              <MarkdownView source={message.text} from="" onOpen={(path) => void open(path)} />
            </div>
          ),
        )}
        {sending && <p className="chat-working" role="status">Working…</p>}
        {notice && <p className="chat-notice" role="status">{notice}</p>}
        {error && <p className="problem" role="alert">{error}</p>}
      </div>
      <form className="chat-form" onSubmit={(event) => void send(event)}>
        <textarea
          aria-label="Message"
          rows={2}
          maxLength={4000}
          placeholder="Ask a question"
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={keys}
        />
        <div className="chat-actions">
          <button type="button" onClick={clear} disabled={messages.length === 0 && !draft}>
            Clear
          </button>
          {sending ? (
            <button type="button" onClick={() => controller.current?.abort()}>
              Stop
            </button>
          ) : (
            <button type="submit" disabled={!draft.trim()}>
              Send
            </button>
          )}
        </div>
      </form>
    </div>
  );
}
