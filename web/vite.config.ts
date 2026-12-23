import { readFileSync } from "node:fs";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

// `make run-web` and `make dev` set these. The dev server forwards /api to
// the local API, as the OpenShift Routes do. It serves plain HTTP unless given
// a certificate, which only `make dev` does; NODE_EXTRA_CA_CERTS then makes
// Node trust that certificate, so the proxy still verifies it.
const cert = process.env.SPLIT_BRAIN_DEV_TLS_CERT;
const key = process.env.SPLIT_BRAIN_DEV_TLS_KEY;

const apiScheme = process.env.SPLIT_BRAIN_DEV_API_SCHEME === "https" ? "https" : "http";
const apiPort = process.env.SPLIT_BRAIN_DEV_API_PORT ?? "8443";
const webPort = Number(process.env.SPLIT_BRAIN_DEV_WEB_PORT ?? 5173);

// The web container writes /config.json at startup. The dev server serves one
// from these settings, which `make run-web` and `make dev` supply.
function devConfig(): Plugin {
  return {
    name: "split-brain-dev-config",
    configureServer(server) {
      server.middlewares.use("/config.json", (_request, response) => {
        response.setHeader("Content-Type", "application/json");
        response.end(
          JSON.stringify({
            keycloakUrl: process.env.SPLIT_BRAIN_DEV_KEYCLOAK_URL ?? "https://localhost:8444",
            realm: process.env.SPLIT_BRAIN_DEV_KEYCLOAK_REALM ?? "split-brain",
            clientId: "split-brain-web",
            devToken: process.env.SPLIT_BRAIN_DEV_TOKEN,
          }),
        );
      });
    },
  };
}

export default defineConfig({
  // Built files name each other relatively, so one image works under any path
  // prefix. The web container writes the prefix into index.html.
  base: "./",
  plugins: [react(), devConfig()],
  server: {
    host: "localhost",
    port: webPort,
    strictPort: true,
    https: cert && key ? { cert: readFileSync(cert), key: readFileSync(key) } : undefined,
    proxy: {
      "/api": { target: `${apiScheme}://localhost:${apiPort}`, secure: true },
    },
  },
});
