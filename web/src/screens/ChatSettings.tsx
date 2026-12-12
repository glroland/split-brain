import { useState } from "react";
import type { ChatStatus } from "../chat";
import { useDomain, useSession } from "../context";
import { useLoad } from "../hooks";
import { Problem } from "../Link";

/** The domain admin's switch for the AI chat. */
export function ChatSettings() {
  const { api } = useSession();
  const domain = useDomain();
  const url = `/domains/${domain.id}/chat`;
  const { data, error, setData } = useLoad((signal) => api.get<ChatStatus>(url, { signal }), [url]);
  const [problem, setProblem] = useState<Error>();
  const [saving, setSaving] = useState(false);

  async function change(enabled: boolean) {
    setProblem(undefined);
    setSaving(true);
    try {
      setData((await api.request<ChatStatus>("PUT", url, { body: { enabled } })).data);
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    } finally {
      setSaving(false);
    }
  }

  return (
    <section aria-label="Chat settings">
      <h2>AI chat</h2>
      <p>
        The chat answers questions about this domain with a language model. It can search and read documents with the
        asking person’s own access, and cannot change anything. The text of the documents it reads is sent to the
        server’s model, so it is off until you turn it on here.
      </p>
      {error && <Problem error={error} />}
      {data && !data.available && (
        <p className="problem" role="status">
          This server has no language model set up, so chat is not offered. A system administrator sets it with the
          SPLIT_BRAIN_CHAT_* settings.
        </p>
      )}
      {data && (
        <label>
          <input type="checkbox" checked={data.enabled} disabled={saving} onChange={(event) => void change(event.target.checked)} />{" "}
          Allow AI chat in {domain.name}
        </label>
      )}
      {problem && <Problem error={problem} />}
    </section>
  );
}
