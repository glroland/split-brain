import { useEffect, useState } from "react";
import type { ChatStatus } from "../chat";
import { useDomain, useSession } from "../context";
import { useLoad } from "../hooks";
import { Link } from "../Link";
import type { DocumentFull } from "../types";
import { Chat } from "./Chat";

/**
 * The floating chat: a launcher pinned to the corner of every domain screen
 * and the window it opens. It is not shown at all when the server has no
 * model. Where a domain admin has not turned chat on, the window says so
 * instead of offering a conversation. The conversation stays while the
 * window is closed, and goes when the domain changes (the caller keys this
 * by domain), so one domain's talk never carries into another.
 */
export function ChatWidget({ documentId }: { documentId?: string }) {
  const { api } = useSession();
  const domain = useDomain();
  const [open, setOpen] = useState(false);
  // Asked again each time the window opens, so a switch flipped in Admin shows.
  const status = useLoad((signal) => api.get<ChatStatus>(`/domains/${domain.id}/chat`, { signal }), [domain.id, open]);
  const document = useLoad(
    async (signal) => (open && documentId ? api.get<DocumentFull>(`/domains/${domain.id}/documents/${documentId}`, { signal }) : null),
    [domain.id, documentId, open],
  );

  useEffect(() => {
    if (!open) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [open]);

  if (domain.archived || !status.data?.available) return null;
  const enabled = status.data.enabled;
  // On a narrow screen the window covers the page, so following a link closes it.
  const leave = () => {
    if (window.matchMedia?.("(max-width: 800px)").matches) setOpen(false);
  };

  return (
    <div className="chat-widget">
      <section className="chat-popup" aria-label="Chat" hidden={!open}>
        <header className="chat-header">
          <div>
            <h2>Chat</h2>
            <p className="chat-context">{document.data ? `About ${document.data.title}` : domain.name}</p>
          </div>
          <button type="button" className="icon-button" aria-label="Close chat" onClick={() => setOpen(false)}>
            ×
          </button>
        </header>
        {enabled ? (
          <Chat documentId={documentId} onNavigate={leave} />
        ) : (
          <div className="chat-off">
            <p>AI chat is off for this domain.</p>
            <p>
              It sends the text of documents to the server’s language model, so a domain admin has to turn it on first.
              {domain.role === "admin" && (
                <>
                  {" "}
                  <Link to={`/d/${domain.id}/admin/chat`}>Open the chat settings</Link>.
                </>
              )}
            </p>
          </div>
        )}
      </section>
      <button
        type="button"
        className="chat-launcher"
        aria-label={open ? "Close chat" : "Open chat"}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
          <path strokeLinecap="round" strokeLinejoin="round" d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z" />
        </svg>
      </button>
    </div>
  );
}
