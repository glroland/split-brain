import { useEffect, useState } from "react";
import { fetchHealth } from "./health";

type Status = "checking" | "ok" | "unavailable";

const messages: Record<Status, string> = {
  checking: "Checking the API…",
  ok: "The API is running.",
  unavailable: "The API is unavailable.",
};

export function App() {
  const [status, setStatus] = useState<Status>("checking");

  useEffect(() => {
    const controller = new AbortController();
    fetchHealth(controller.signal)
      .then((healthy) => setStatus(healthy ? "ok" : "unavailable"))
      .catch(() => {
        if (!controller.signal.aborted) setStatus("unavailable");
      });
    return () => controller.abort();
  }, []);

  return (
    <main>
      <h1>Split Brain</h1>
      <p role="status">{messages[status]}</p>
    </main>
  );
}
