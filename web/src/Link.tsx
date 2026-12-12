import type { ReactNode } from "react";
import { navigate } from "./router";

/** An in-app link that does not reload the page. */
export function Link({ to, children, className }: { to: string; children: ReactNode; className?: string }) {
  return (
    <a
      href={to}
      className={className}
      onClick={(event) => {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
        event.preventDefault();
        navigate(to);
      }}
    >
      {children}
    </a>
  );
}

export function Problem({ error }: { error: Error }) {
  return <p role="alert" className="problem">{error.message}</p>;
}
