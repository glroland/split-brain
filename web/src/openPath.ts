import { useDomain, useSession } from "./context";
import { encodePath } from "./links";
import { navigate } from "./router";
import { canWrite, type Summary } from "./types";

/** Opens the document a link names by its path, or offers to make a missing page. */
export function useOpenPath(missing: (message: string) => void) {
  const { api } = useSession();
  const domain = useDomain();
  const base = `/d/${domain.id}`;
  return async (path: string) => {
    const page = await api.get<{ items: Summary[] }>(`/domains/${domain.id}/documents`, {
      query: { prefix: path, limit: 5 },
    });
    const found = page.items.find((item) => item.path === path);
    if (found) navigate(`${base}/doc/${found.id}`);
    else if (canWrite(domain) && path.toLowerCase().endsWith(".md")) {
      const folder = path.split("/").slice(0, -1).join("/");
      navigate(`${base}/browse/${encodePath(folder)}?new=${encodeURIComponent(path)}`);
    } else missing(`${path} does not exist.`);
  };
}
