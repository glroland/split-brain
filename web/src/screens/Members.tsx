import { type FormEvent, useState } from "react";
import { useSession } from "../context";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { Problem } from "../Link";
import type { Candidates, Member, Role } from "../types";

const roles: Role[] = ["read", "read-write", "admin"];
const roleName: Record<Role, string> = { read: "Read", "read-write": "Read and write", admin: "Domain admin" };

const keyOf = (member: Member) => (member.email ? { email: member.email } : { agent: member.agent! });

/** Roles in one domain. Works for a domain admin and for a system admin. */
export function Members({ domainId, archived }: { domainId: string; archived: boolean }) {
  const { api } = useSession();
  const url = `/domains/${domainId}/members`;
  const list = useLoad((signal) => api.get<Member[]>(url, { signal }), [url]);
  const [error, setError] = useState<Error>();
  const [removing, setRemoving] = useState<string>();
  const [kind, setKind] = useState<"email" | "agent">("email");
  const [who, setWho] = useState("");
  const [role, setRole] = useState<Role>("read");
  const [unknown, setUnknown] = useState<string>();
  const candidates = useLoad((signal) => api.get<Candidates>(`/domains/${domainId}/candidates`, { signal }), [domainId]);

  const isAgent = kind === "agent";
  const chosen: Role = isAgent && role === "admin" ? "read" : role;

  /** A change to who or what is being added withdraws the warning about it. */
  function choose(value: string) {
    setWho(value);
    setUnknown(undefined);
  }

  async function attempt(work: () => Promise<unknown>) {
    setError(undefined);
    try {
      await work();
      list.reload();
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  const set = (key: { email?: string; agent?: string }, to: Role) => attempt(() => api.request("PUT", url, { body: { ...key, role: to } }));

  async function add(event: FormEvent) {
    event.preventDefault();
    const name = who.trim();
    await attempt(async () => {
      // A mistyped address would give the role to whoever holds it, so one that has never signed in is asked about.
      const isMember = list.data?.some((member) => member.email === name.toLowerCase());
      if (!isAgent && !isMember && unknown !== name) {
        const found = await api.get<Candidates>(`/domains/${domainId}/candidates`, { query: { email: name } });
        if (found.known === false) return setUnknown(name);
      }
      await api.request("PUT", url, { body: { [kind]: name, role: chosen } });
      choose("");
    });
  }

  return (
    <section aria-label="Members">
      <h2>Members</h2>
      {archived && <p className="meta">This domain is archived, so its roles cannot be changed.</p>}
      {list.error && <Problem error={list.error} />}
      {list.data && list.data.length === 0 && <p>Nobody has a role in this domain yet.</p>}
      {!archived && (
        <form onSubmit={add} className="inline-form" aria-label="Add a person or agent">
          <label>
            Add
            <select value={kind} onChange={(event) => { setKind(event.target.value as "email" | "agent"); choose(""); }}>
              <option value="email">Person</option>
              <option value="agent">Agent</option>
            </select>
          </label>
          <label className="grow">
            Who
            {isAgent ? (
              <select value={who} onChange={(event) => choose(event.target.value)} required>
                <option value="">Choose an agent</option>
                {candidates.data?.agents.map((agent) => (
                  <option key={agent.name} value={agent.name}>{agent.enabled ? agent.name : `${agent.name} (disabled)`}</option>
                ))}
              </select>
            ) : (
              <input type="email" value={who} onChange={(event) => choose(event.target.value)} placeholder="email address" list="people" required />
            )}
          </label>
          <datalist id="people">
            {candidates.data?.people.map((email) => <option key={email} value={email} />)}
          </datalist>
          <label>
            Can
            <select value={chosen} onChange={(event) => setRole(event.target.value as Role)}>
              {roles.filter((r) => !isAgent || r !== "admin").map((r) => (
                <option key={r} value={r}>{roleName[r]}</option>
              ))}
            </select>
          </label>
          <button type="submit" disabled={!who.trim()}>
            <Icon name="plus" />
            {unknown ? "Add anyway" : "Add"}
          </button>
        </form>
      )}
      {unknown && (
        <p role="alert" className="problem">
          {unknown} has never signed in. Check the address: whoever signs in with it gets this role.
        </p>
      )}
      {candidates.error && <Problem error={candidates.error} />}
      {error && <Problem error={error} />}
      <ul className="entries members">
        {list.data?.map((member) => {
          const name = member.email ?? `agent:${member.agent}`;
          return (
            <li key={name}>
              <span className="member-who">
                <span className={`avatar${member.agent ? " agent" : ""}`} aria-hidden="true">
                  {(member.email ?? member.agent!)[0]!.toUpperCase()}
                </span>
                <strong>{name}</strong>
                {member.email && !member.signed_in && <span className="meta">waiting for first sign-in</span>}
                {member.agent && !member.signed_in && <span className="meta">never connected</span>}
              </span>
              <select
                className="member-role"
                aria-label={`Role of ${name}`}
                value={member.role}
                disabled={archived}
                onChange={(event) => void set(keyOf(member), event.target.value as Role)}
              >
                {roles.filter((r) => member.agent === null || r !== "admin").map((r) => (
                  <option key={r} value={r}>{roleName[r]}</option>
                ))}
              </select>
              <span className="member-actions">
                {removing === name ? (
                  <>
                    <button
                      type="button"
                      className="destructive"
                      onClick={() => {
                        setRemoving(undefined);
                        void attempt(() => api.request("DELETE", url, { query: keyOf(member) }));
                      }}
                    >
                      Confirm remove
                    </button>
                    <button type="button" onClick={() => setRemoving(undefined)}>Cancel</button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="ghost danger-hover row-button"
                    aria-label={`Remove ${name}`}
                    title="Remove from this domain"
                    disabled={archived}
                    onClick={() => setRemoving(name)}
                  >
                    <Icon name="close" />
                  </button>
                )}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
