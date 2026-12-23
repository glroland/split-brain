import { type FormEvent, useState } from "react";
import { useSession } from "../context";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { Problem } from "../Link";
import type { Member, Role } from "../types";

const roles: Role[] = ["read", "read-write", "admin"];
const roleName: Record<Role, string> = { read: "Read", "read-write": "Read and write", admin: "Domain admin" };

const keyOf = (member: Member) => (member.email ? { email: member.email } : { agent: member.agent! });

/** Roles in one domain. Works for a domain admin and for a system admin. */
export function Members({ domainId, archived }: { domainId: string; archived: boolean }) {
  const { api, me } = useSession();
  const url = `/domains/${domainId}/members`;
  const list = useLoad((signal) => api.get<Member[]>(url, { signal }), [url]);
  const [error, setError] = useState<Error>();
  const [removing, setRemoving] = useState<string>();
  const [resetting, setResetting] = useState<string>();
  const [who, setWho] = useState("");
  const [role, setRole] = useState<Role>("read");

  // Agent names cannot hold an "@", so what was typed says which kind it is.
  const kind: "email" | "agent" = who.includes("@") ? "email" : "agent";
  const isAgent = who.trim() !== "" && kind === "agent";
  const chosen: Role = isAgent && role === "admin" ? "read" : role;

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
    await attempt(async () => {
      await api.request("PUT", url, { body: { [kind]: who.trim(), role: chosen } });
      setWho("");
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
          <label className="grow">
            Who
            <input value={who} onChange={(event) => setWho(event.target.value)} placeholder="email address or agent name" required />
          </label>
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
            Add
          </button>
        </form>
      )}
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
              </span>
              <span className="member-role">
                <select
                  aria-label={`Role of ${name}`}
                  value={member.role}
                  disabled={archived}
                  onChange={(event) => void set(keyOf(member), event.target.value as Role)}
                >
                  {roles.filter((r) => member.agent === null || r !== "admin").map((r) => (
                    <option key={r} value={r}>{roleName[r]}</option>
                  ))}
                </select>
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
                    className="ghost danger-hover"
                    aria-label={`Remove ${name}`}
                    title="Remove from this domain"
                    disabled={archived}
                    onClick={() => setRemoving(name)}
                  >
                    <Icon name="close" />
                  </button>
                )}
              </span>
              <span className="member-extra">
                {me.system_admin && member.email && member.signed_in && (
                  resetting === name ? (
                    <>
                      <span className="meta">For a new account in the same Keycloak realm. It links at the next sign-in, in every domain.</span>
                      <button
                        type="button"
                        onClick={() => {
                          setResetting(undefined);
                          void attempt(() => api.request("DELETE", "/users/sign-ins", { query: { email: member.email! } }));
                        }}
                      >
                        Confirm reset
                      </button>
                      <button type="button" onClick={() => setResetting(undefined)}>Cancel</button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="ghost"
                      aria-label="Reset sign-in"
                      title="Reset sign-in: use when this person's Keycloak account was deleted and made again"
                      onClick={() => setResetting(name)}
                    >
                      <Icon name="reset" />
                    </button>
                  )
                )}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
