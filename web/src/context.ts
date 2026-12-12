import { createContext, useContext } from "react";
import type { Api } from "./api";
import type { Domain, Me } from "./types";

export interface Session {
  api: Api;
  me: Me;
  signOut(): void;
  /** Reads who you are and your domains again. */
  refresh(): Promise<void>;
}

export const SessionContext = createContext<Session | null>(null);

export function useSession(): Session {
  const session = useContext(SessionContext);
  if (!session) throw new Error("no session");
  return session;
}

/** The domain named in the address, which is always on screen. */
export const DomainContext = createContext<Domain | null>(null);

export function useDomain(): Domain {
  const domain = useContext(DomainContext);
  if (!domain) throw new Error("no domain");
  return domain;
}
