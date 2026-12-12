/** Where to sign in. The web container writes /config.json at startup. */
export interface Config {
  keycloakUrl: string;
  realm: string;
  clientId: string;
}

export async function loadConfig(signal?: AbortSignal): Promise<Config> {
  const response = await fetch("/config.json", { signal });
  if (!response.ok) throw new Error(`config.json: ${response.status}`);
  const body: unknown = await response.json();
  if (typeof body !== "object" || body === null) throw new Error("config.json is not an object");
  const { keycloakUrl, realm, clientId } = body as Record<string, unknown>;
  if (typeof keycloakUrl !== "string" || typeof realm !== "string" || typeof clientId !== "string") {
    throw new Error("config.json needs keycloakUrl, realm and clientId");
  }
  return { keycloakUrl: keycloakUrl.replace(/\/+$/, ""), realm, clientId };
}
