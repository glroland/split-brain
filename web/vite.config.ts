import { readFileSync } from "node:fs";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// `make dev` sets these. The dev server then serves HTTPS and forwards /api to
// the local API, as the OpenShift Routes do. NODE_EXTRA_CA_CERTS makes Node
// trust the local certificate, so the proxy still verifies it.
const cert = process.env.SPLIT_BRAIN_DEV_TLS_CERT;
const key = process.env.SPLIT_BRAIN_DEV_TLS_KEY;

export default defineConfig({
  plugins: [react()],
  server: {
    host: "localhost",
    port: 5173,
    strictPort: true,
    https: cert && key ? { cert: readFileSync(cert), key: readFileSync(key) } : undefined,
    proxy: {
      "/api": { target: "https://localhost:8443", secure: true },
    },
  },
});
