import { readFileSync } from "node:fs";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// `make run-web` and `make dev` set these. The dev server forwards /api to
// the local API, as the OpenShift Routes do. It serves plain HTTP unless given
// a certificate, which only `make dev` does; NODE_EXTRA_CA_CERTS then makes
// Node trust that certificate, so the proxy still verifies it.
const cert = process.env.SPLIT_BRAIN_DEV_TLS_CERT;
const key = process.env.SPLIT_BRAIN_DEV_TLS_KEY;

const apiScheme = process.env.SPLIT_BRAIN_DEV_API_SCHEME === "https" ? "https" : "http";
const apiPort = process.env.SPLIT_BRAIN_DEV_API_PORT ?? "8443";
const webPort = Number(process.env.SPLIT_BRAIN_DEV_WEB_PORT ?? 5173);

export default defineConfig({
  plugins: [react()],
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
