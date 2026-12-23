import { useState } from "react";
import { useSession } from "../context";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
import { Problem } from "../Link";
import type { User } from "../types";

/** Everyone who has signed in, for a system admin. A reset covers every domain, so it is done here. */
export function Users() {
  const { api } = useSession();
  const users = useLoad((signal) => api.get<User[]>("/users", { signal }), []);
  const [resetting, setResetting] = useState<string>();
  const [error, setError] = useState<Error>();

  async function reset(email: string) {
    setResetting(undefined);
    setError(undefined);
    try {
      await api.request("DELETE", "/users/sign-ins", { query: { email } });
      users.reload();
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section aria-label="Users">
      <h2>Users</h2>
      <p className="meta">
        Reset a sign-in when a person's Keycloak account was deleted and made again in the same realm. Their roles then
        link to the next sign-in with their address.
      </p>
      {users.error && <Problem error={users.error} />}
      {users.data?.length === 0 && <p>Nobody has signed in with a verified email yet.</p>}
      <ul className="entries users">
        {users.data?.map(({ email, linked }) => (
          <li key={email}>
            <span className="avatar" aria-hidden="true">{email[0]!.toUpperCase()}</span>
            <strong>{email}</strong>
            {!linked && <span className="meta">waiting for next sign-in</span>}
            <span className="row-actions">
              {resetting === email ? (
                <>
                  <button type="button" onClick={() => void reset(email)}>Confirm reset</button>
                  <button type="button" onClick={() => setResetting(undefined)}>Cancel</button>
                </>
              ) : (
                linked && (
                  <button type="button" aria-label={`Reset sign-in of ${email}`} onClick={() => setResetting(email)}>
                    <Icon name="reset" />
                    Reset sign-in
                  </button>
                )
              )}
            </span>
          </li>
        ))}
      </ul>
      {error && <Problem error={error} />}
    </section>
  );
}
