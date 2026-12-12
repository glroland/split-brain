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

/** How the folder tree and the screens keep each other current. */
export interface TreeSync {
  /** Goes up whenever a screen has added, moved, renamed or deleted a document. */
  stamp: number;
  changed(): void;
  /** Opens the tree down to a folder. */
  reveal(folder: string): void;
  revealed: { folder: string; n: number } | null;
}

export const TreeContext = createContext<TreeSync>({ stamp: 0, changed() {}, reveal() {}, revealed: null });

export function useTree(): TreeSync {
  return useContext(TreeContext);
}
