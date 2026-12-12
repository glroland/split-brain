import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { createAuth } from "./auth";
import { loadConfig } from "./config";
import "./app.css";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");

const config = await loadConfig();
const auth = createAuth(config);

createRoot(root).render(
  <StrictMode>
    <App auth={auth} />
  </StrictMode>,
);
