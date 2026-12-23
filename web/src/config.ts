import { basePath } from "./base";

/** Where to sign in. The web container writes /config.json at startup. */
export interface Config {
  keycloakUrl: string;
  realm: string;
  clientId: string;
  /** The API's address when it has a host of its own; otherwise this page's own host and base path. */
  apiUrl: string;
  /** Set only by the dev server: sign in with this fixed token, not Keycloak. */
  devToken?: string;
}

export async function loadConfig(signal?: AbortSignal): Promise<Config> {
  const response = await fetch(`${basePath()}/config.json`, { signal });
  if (!response.ok) throw new Error(`config.json: ${response.status}`);
  const body: unknown = await response.json();
  if (typeof body !== "object" || body === null) throw new Error("config.json is not an object");
  const { keycloakUrl, realm, clientId, apiUrl = "", devToken } = body as Record<string, unknown>;
  if (typeof keycloakUrl !== "string" || typeof realm !== "string" || typeof clientId !== "string") {
    throw new Error("config.json needs keycloakUrl, realm and clientId");
  }
  if (typeof apiUrl !== "string") throw new Error("config.json apiUrl is not text");
  return { keycloakUrl: keycloakUrl.replace(/\/+$/, ""), realm, clientId, apiUrl: apiUrl.replace(/\/+$/, "") || basePath(),
    ...(typeof devToken === "string" && devToken ? { devToken } : {}),
  };
}
