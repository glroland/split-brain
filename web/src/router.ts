import { useEffect, useState } from "react";

import { address, appPath } from "./base";

/** A small history-API router: the screens are few, so no package. */
export interface Location {
  path: string;
  search: URLSearchParams;
}

function current(): Location {
  return { path: appPath(location.pathname), search: new URLSearchParams(location.search) };
}

export function navigate(to: string, replace = false) {
  if (replace) history.replaceState(null, "", address(to));
  else history.pushState(null, "", address(to));
  window.dispatchEvent(new PopStateEvent("popstate"));
}

export function useLocation(): Location {
  const [here, setHere] = useState(current);
  useEffect(() => {
    const update = () => setHere(current());
    window.addEventListener("popstate", update);
    return () => window.removeEventListener("popstate", update);
  }, []);
  return here;
}

/** Matches `/d/:domain/*rest` style patterns; `*name` takes the remainder. */
export function match(pattern: string, path: string): Record<string, string> | null {
  const want = pattern.split("/").filter(Boolean);
  const have = path.split("/").filter(Boolean);
  const found: Record<string, string> = {};
  for (let i = 0; i < want.length; i++) {
    const part = want[i]!;
    if (part.startsWith("*")) {
      found[part.slice(1)] = have.slice(i).map(decodeURIComponent).join("/");
      return found;
    }
    const here = have[i];
    if (here === undefined) return null;
    if (part.startsWith(":")) found[part.slice(1)] = decodeURIComponent(here);
    else if (part !== here) return null;
  }
  return want.length === have.length ? found : null;
}
