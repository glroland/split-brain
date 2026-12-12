import { useEffect, useState } from "react";
import { type Api, createApi } from "./api";
import type { Auth } from "./auth";
import { SessionContext } from "./context";
import { Shell } from "./Shell";
import type { Me } from "./types";

type State =
  | { kind: "loading" }
  | { kind: "failed"; message: string }
  | { kind: "ready"; me: Me; api: Api };

export function App({ auth, apiUrl = "" }: { auth: Auth; apiUrl?: string }) {
  const [state, setState] = useState<State>({ kind: "loading" });

  useEffect(() => {
    let live = true;
    (async () => {
      await auth.start();
      const api = createApi(auth.token, undefined, apiUrl);
      const me = await api.get<Me>("/me");
      if (live) setState({ kind: "ready", me, api });
    })().catch((error: unknown) => {
      if (live) setState({ kind: "failed", message: error instanceof Error ? error.message : String(error) });
    });
    return () => {
      live = false;
    };
  }, [auth, apiUrl]);

  if (state.kind === "loading") return <main><p role="status">Signing in…</p></main>;
  if (state.kind === "failed") {
    return (
      <main>
        <h1>Split Brain</h1>
        <p role="alert">Could not start: {state.message}</p>
      </main>
    );
  }
  const { api } = state;
  const session = {
    api,
    me: state.me,
    signOut: () => void auth.signOut(),
    // Domain names and colours change in the admin screens; the shell follows.
    refresh: async () => {
      const me = await api.get<Me>("/me");
      setState((now) => (now.kind === "ready" ? { ...now, me } : now));
    },
  };
  return (
    <SessionContext.Provider value={session}>
      <Shell />
    </SessionContext.Provider>
  );
}
