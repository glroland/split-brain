import { type FormEvent, useState } from "react";
import { useSession } from "../context";
import { useLoad } from "../hooks";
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
  const [kind, setKind] = useState<"email" | "agent">("email");
  const [who, setWho] = useState("");
  const [role, setRole] = useState<Role>("read");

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
      await api.request("PUT", url, { body: { [kind]: who.trim(), role } });
      setWho("");
    });
  }

  return (
    <section aria-label="Members">
      <h2>Members</h2>
      {archived && <p className="meta">This domain is archived, so its roles cannot be changed.</p>}
      {list.error && <Problem error={list.error} />}
      {list.data && list.data.length === 0 && <p>Nobody has a role in this domain yet.</p>}
      <ul className="entries">
        {list.data?.map((member) => {
          const name = member.email ?? `agent:${member.agent}`;
          return (
            <li key={name}>
              <strong>{name}</strong>
              {member.email && !member.signed_in && <span className="meta"> waiting for first sign-in</span>}{" "}
              <select
                aria-label={`Role of ${name}`}
                value={member.role}
                disabled={archived}
                onChange={(event) => void set(keyOf(member), event.target.value as Role)}
              >
                {roles.filter((r) => member.agent === null || r !== "admin").map((r) => (
                  <option key={r} value={r}>{roleName[r]}</option>
                ))}
              </select>{" "}
              {removing === name ? (
                <>
                  <button
                    type="button"
                    onClick={() => {
                      setRemoving(undefined);
                      void attempt(() => api.request("DELETE", url, { query: keyOf(member) }));
                    }}
                  >
                    Confirm remove
                  </button>{" "}
                  <button type="button" onClick={() => setRemoving(undefined)}>Cancel</button>
                </>
              ) : (
                <button type="button" disabled={archived} onClick={() => setRemoving(name)}>Remove</button>
              )}
              {me.system_admin && member.email && member.signed_in && (
                <>
                  {" "}
                  {resetting === name ? (
                    <>
                      <span className="meta">For a new account in the same Keycloak realm. It links at the next sign-in, in every domain.</span>{" "}
                      <button
                        type="button"
                        onClick={() => {
                          setResetting(undefined);
                          void attempt(() => api.request("DELETE", "/users/sign-ins", { query: { email: member.email! } }));
                        }}
                      >
                        Confirm reset
                      </button>{" "}
                      <button type="button" onClick={() => setResetting(undefined)}>Cancel</button>
                    </>
                  ) : (
                    <button type="button" onClick={() => setResetting(name)}>Reset sign-in</button>
                  )}
                </>
              )}
            </li>
          );
        })}
      </ul>
      {error && <Problem error={error} />}
      {!archived && (
        <form onSubmit={add}>
          <h3>Add a person or agent</h3>
          <label>
            Who
            <select value={kind} onChange={(event) => { setKind(event.target.value as "email" | "agent"); if (event.target.value === "agent" && role === "admin") setRole("read"); }}>
              <option value="email">A person, by email</option>
              <option value="agent">A registered agent, by name</option>
            </select>
          </label>
          <label>
            {kind === "email" ? "Email address" : "Agent name"}
            <input value={who} onChange={(event) => setWho(event.target.value)} required />
          </label>
          <label>
            Role
            <select value={role} onChange={(event) => setRole(event.target.value as Role)}>
              {roles.filter((r) => kind === "email" || r !== "admin").map((r) => (
                <option key={r} value={r}>{roleName[r]}</option>
              ))}
            </select>
          </label>
          <button type="submit" disabled={!who.trim()}>Add</button>
        </form>
      )}
    </section>
  );
}
