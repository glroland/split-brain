import { type FormEvent, Fragment, useEffect, useState } from "react";
import { type Api, type Page } from "../api";
import { useDomain, useSession } from "../context";
import { threadRows } from "../forum";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { Problem } from "../Link";
import { useLocation } from "../router";
import { canWrite, type DocumentFull, type ForumMessage, isDomainAdmin } from "../types";

const toError = (failure: unknown) => (failure instanceof Error ? failure : new Error(String(failure)));

/** Every message of a forum, a page at a time, to build its threads. */
async function loadAll(api: Api, docUrl: string, reveal: boolean, signal: AbortSignal): Promise<ForumMessage[]> {
  const all: ForumMessage[] = [];
  let after: string | undefined;
  for (let pages = 0; pages < 100; pages++) {
    const page = await api.get<Page<ForumMessage>>(`${docUrl}/messages`, {
      query: { after, limit: 200, include_deleted: reveal ? true : undefined },
      signal,
    });
    all.push(...page.items);
    if (!page.next) break;
    after = page.next;
  }
  return all;
}

/**
 * A forum as a table of topic, message and author. A deleted message reads
 * `<deleted>` for everyone; a domain admin is asked for the real text too and
 * sees it struck through.
 */
export function ForumBody({ doc, docUrl }: { doc: DocumentFull; docUrl: string }) {
  const { api, me } = useSession();
  const domain = useDomain();
  const reveal = isDomainAdmin(domain);
  const writable = canWrite(domain);
  const { data, error, reload } = useLoad((signal) => loadAll(api, docUrl, reveal, signal), [api, docUrl, reveal]);
  const [replying, setReplying] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [failure, setFailure] = useState<Error>();
  const [starting, setStarting] = useState(false);
  // A search result links to the message that matched, which is brought into view.
  const target = useLocation().search.get("message");
  const loaded = data !== undefined;
  useEffect(() => {
    if (target && loaded) globalThis.document.getElementById(`message-${target}`)?.scrollIntoView?.({ block: "center" });
  }, [target, loaded]);

  async function post(body: { topic?: string; parent?: string; text: string }) {
    setFailure(undefined);
    try {
      await api.request("POST", `${docUrl}/messages`, { body });
      setReplying(null);
      reload();
      return true;
    } catch (problem) {
      setFailure(toError(problem));
      return false;
    }
  }

  async function remove(id: string) {
    setFailure(undefined);
    try {
      await api.request("DELETE", `${docUrl}/messages/${id}`);
      setDeleting(null);
      reload();
    } catch (problem) {
      setFailure(toError(problem));
    }
  }

  const rows = threadRows(data ?? []);
  return (
    <section aria-label={`Forum ${doc.title}`} className="forum">
      {writable && !starting && (
        <button type="button" className="primary" onClick={() => setStarting(true)}>
          <Icon name="plus" />
          New topic
        </button>
      )}
      {writable && starting && (
        <NewTopic
          onPost={async (topic, text) => {
            const done = await post({ topic, text });
            if (done) setStarting(false);
            return done;
          }}
          onCancel={() => setStarting(false)}
        />
      )}
      {failure && <Problem error={failure} />}
      {error && <Problem error={error} />}
      {!data && !error && <p role="status">Loading…</p>}
      {data && rows.length === 0 && <p className="meta">No messages yet.{writable && " Start a topic with the button above."}</p>}
      {rows.length > 0 && (
        <table className="forum-table">
          <thead>
            <tr>
              <th scope="col">Topic</th>
              <th scope="col">Message</th>
              <th scope="col">Author</th>
              <th scope="col">When</th>
              <th scope="col">
                <span className="visually-hidden">Actions</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ message, depth, topic }) => {
              // A message a domain admin sees struck through is deleted for everyone else.
              const gone = message.deleted;
              const strike = gone && message.deleted_by !== undefined;
              const mine = message.author !== null && message.author === me.actor;
              const text = (value: string | null) => (strike ? <s>{value}</s> : <span className={gone ? "deleted" : undefined}>{value}</span>);
              return (
                <Fragment key={message.id}>
                  <tr
                    id={`message-${message.id}`}
                    className={`message${gone ? " is-deleted" : ""}${message.id === target ? " target" : ""}`}
                    data-depth={depth}
                    aria-current={message.id === target ? "true" : undefined}
                  >
                    <td className="topic">{depth === 0 ? text(topic) : <span aria-hidden="true">↳</span>}</td>
                    <td className="text" style={{ paddingLeft: `${0.6 + depth * 1.25}rem` }}>
                      {text(message.text)}
                      {strike && <span className="badge"> deleted</span>}
                    </td>
                    <td className="author">
                      {message.author ? (
                        <>
                          {text(actorLabel(message.author, me))}
                          {message.via && <span className="meta"> via {message.via}</span>}
                        </>
                      ) : (
                        "—"
                      )}
                    </td>
                    <td className="when">{message.at ? when(message.at) : ""}</td>
                    <td className="row-buttons">
                      {writable && !gone && (
                        <button type="button" className="ghost" onClick={() => setReplying(replying === message.id ? null : message.id)}>
                          <Icon name="reply" />
                          Reply
                        </button>
                      )}
                      {writable && !gone && (mine || reveal) &&
                        (deleting === message.id ? (
                          <>
                            <button type="button" className="destructive" onClick={() => void remove(message.id)}>
                              Confirm delete
                            </button>
                            <button type="button" onClick={() => setDeleting(null)}>
                              Keep
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            className="ghost danger-hover"
                            aria-label={`Delete message ${message.seq}`}
                            title="Delete"
                            onClick={() => setDeleting(message.id)}
                          >
                            <Icon name="trash" />
                          </button>
                        ))}
                    </td>
                  </tr>
                  {replying === message.id && (
                    <tr className="reply-form">
                      <td colSpan={5}>
                        <Reply onPost={(text) => post({ parent: message.id, text })} onCancel={() => setReplying(null)} />
                      </td>
                    </tr>
                  )}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}

function NewTopic({
  onPost,
  onCancel,
}: {
  onPost: (topic: string, text: string) => Promise<boolean>;
  onCancel: () => void;
}) {
  const [topic, setTopic] = useState("");
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    // A posted topic closes the form; a refused one keeps what was typed.
    if (!(await onPost(topic.trim(), text.trim()))) setBusy(false);
  }

  return (
    <form className="new-topic" onSubmit={submit} aria-label="New topic">
      <label>
        Topic
        <input autoFocus value={topic} maxLength={200} onChange={(event) => setTopic(event.target.value)} required />
      </label>
      <label>
        Message
        <textarea value={text} maxLength={4000} rows={3} onChange={(event) => setText(event.target.value)} required />
      </label>
      <button type="submit" disabled={busy || !topic.trim() || !text.trim()}>
        Post topic
      </button>
      <button type="button" onClick={onCancel}>
        Cancel
      </button>
    </form>
  );
}

function Reply({ onPost, onCancel }: { onPost: (text: string) => Promise<boolean>; onCancel: () => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    await onPost(text.trim());
    setBusy(false);
  }

  return (
    <form className="reply" onSubmit={submit} aria-label="Reply">
      <textarea data-autofocus aria-label="Your reply" value={text} maxLength={4000} rows={2} onChange={(event) => setText(event.target.value)} required />
      <button type="submit" disabled={busy || !text.trim()}>
        Post reply
      </button>
      <button type="button" onClick={onCancel}>
        Cancel
      </button>
    </form>
  );
}
