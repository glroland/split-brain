import { InMemoryWebStorage, UserManager, WebStorageStateStore } from "oidc-client-ts";
import { address } from "./base";
import type { Config } from "./config";

/** What the rest of the app needs from sign-in. */
export interface Auth {
  /** Completes a sign-in or redirects to Keycloak. Resolves once signed in. */
  start(): Promise<void>;
  /** A valid access token; `renew` forces a refresh first. */
  token(renew?: boolean): Promise<string>;
  signOut(): Promise<void>;
}

/**
 * Authorization code flow with PKCE. Tokens live in memory only. The
 * short-lived login state (the PKCE verifier) must survive the redirect to
 * Keycloak, so it alone goes in sessionStorage and is deleted on return.
 */
export function createAuth(config: Config): Auth {
  const { devToken } = config;
  if (devToken) {
    // Local development without Keycloak: there is nothing to sign in to.
    return { start: async () => {}, token: async () => devToken, signOut: async () => {} };
  }
  const manager = new UserManager({
    authority: `${config.keycloakUrl}/realms/${config.realm}`,
    client_id: config.clientId,
    redirect_uri: `${location.origin}${address("/")}`,
    post_logout_redirect_uri: `${location.origin}${address("/")}`,
    response_type: "code",
    scope: "openid",
    userStore: new WebStorageStateStore({ store: new InMemoryWebStorage() }),
    stateStore: new WebStorageStateStore({ store: window.sessionStorage }),
    automaticSilentRenew: true,
  });

  const returning = () => {
    const params = new URLSearchParams(location.search);
    return params.has("code") && params.has("state");
  };

  // The login code in the address can be used once, and React may run the
  // start effect twice, so the work is done once and shared.
  let started: Promise<void> | undefined;

  const begin = async () => {
      if (returning()) {
        const user = await manager.signinCallback();
        const returnTo = (user?.state as { returnTo?: string } | undefined)?.returnTo ?? address("/");
        history.replaceState(null, "", returnTo);
        return;
      }
      const user = await manager.getUser();
      if (user && !user.expired) return;
      // Nothing is kept across a reload, so Keycloak's own session signs the
      // person straight back in.
      await manager.signinRedirect({ state: { returnTo: location.pathname + location.search } });
      await new Promise(() => {}); // the page is leaving
  };

  return {
    start() {
      started ??= begin();
      return started;
    },
    async token(renew = false) {
      let user = await manager.getUser();
      if (!user || user.expired || renew) user = await manager.signinSilent();
      if (!user) throw new Error("not signed in");
      return user.access_token;
    },
    async signOut() {
      await manager.signoutRedirect();
    },
  };
}
