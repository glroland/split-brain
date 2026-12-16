import type { ReactNode } from "react";
import { address } from "./base";
import { navigate } from "./router";

/** An in-app link that does not reload the page. */
export function Link({
  to,
  children,
  className,
  label,
  current,
}: {
  to: string;
  children: ReactNode;
  className?: string;
  /** For a link that holds only an icon: its name, shown as a tooltip too. */
  label?: string;
  current?: boolean;
}) {
  return (
    <a
      href={address(to)}
      className={className}
      aria-label={label}
      title={label}
      aria-current={current ? "page" : undefined}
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
