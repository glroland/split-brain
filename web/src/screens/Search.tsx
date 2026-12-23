import { type FormEvent, useState } from "react";
import { loadPage } from "../api";
import { useDomain, useSession } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { navigate, useLocation } from "../router";
import type { Hit, TagCount } from "../types";

const statuses = ["unreviewed", "verified", "stale", "superseded"];
const filterNames = ["q", "match", "type", "status", "updated_after", "updated_before"] as const;

/** The filters live in the address, so a search can be bookmarked and shared. */
export function Search() {
  const { api, me } = useSession();
  const domain = useDomain();
  const base = `/d/${domain.id}`;
  const { search } = useLocation();
  const tags = search.getAll("tag");
  const query: Record<string, string | string[]> = { tag: tags };
  for (const name of filterNames) {
    const value = search.get(name);
    if (value) query[name] = value;
  }
  const key = search.toString();

  const first = useLoad(
    (signal) => loadPage<Hit>(api, `/domains/${domain.id}/search`, "cursor", undefined, query, signal),
    [domain.id, key],
  );
  const [more, setMore] = useState<{ key: string; hits: Hit[]; next: string | undefined } | null>(null);
  const extra = more?.key === key ? more : null;
  const hits = [...(first.data?.items ?? []), ...(extra?.hits ?? [])];
  const next = extra ? extra.next : first.data?.next;
  const [problem, setProblem] = useState<Error>();

  const known = useLoad(
    (signal) => loadPage<TagCount>(api, `/domains/${domain.id}/tags`, "cursor", undefined, { limit: 200 }, signal),
    [domain.id],
  );

  function go(change: (params: URLSearchParams) => void) {
    const params = new URLSearchParams(search);
    change(params);
    const text = params.toString();
    navigate(`${base}/search${text ? `?${text}` : ""}`);
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    go((params) => {
      for (const name of filterNames) {
        const value = String(form.get(name) ?? "").trim();
        // "all" is what the API does anyway, so it stays out of the address.
        if (value && !(name === "match" && value === "all")) params.set(name, value);
        else params.delete(name);
      }
    });
  }

  async function older() {
    setProblem(undefined);
    try {
      const page = await loadPage<Hit>(api, `/domains/${domain.id}/search`, "cursor", next, query);
      setMore({ key, hits: [...(extra?.hits ?? []), ...page.items], next: page.next });
    } catch (failure) {
      setProblem(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section>
      <h1>Search {domain.name}</h1>
      <form onSubmit={submit} key={key} className="search-form" role="search">
        <label>
          Words
          <input name="q" defaultValue={search.get("q") ?? ""} maxLength={500} />
        </label>
        <div className="filters">
          <label>
            Status
            <select name="status" defaultValue={search.get("status") ?? ""}>
              <option value="">Any</option>
              {statuses.map((status) => (
                <option key={status}>{status}</option>
              ))}
            </select>
          </label>
          <label>
            Updated after
            <input name="updated_after" type="date" defaultValue={search.get("updated_after") ?? ""} />
          </label>
          <label>
            Updated before
            <input name="updated_before" type="date" defaultValue={search.get("updated_before") ?? ""} />
          </label>
          <label>
            Tags match
            <select name="match" defaultValue={search.get("match") ?? "all"}>
              <option value="all">all of them</option>
              <option value="any">any of them</option>
            </select>
          </label>
        </div>
        <button type="submit">Search</button>
      </form>

      <p className="tags">
        {tags.map((tag) => (
          <span key={tag} className="tag selected">
            {tag}
            <button type="button" aria-label={`Remove ${tag} from the search`} onClick={() =>
                go((p) => {
                  p.delete("tag");
                  for (const other of tags) if (other !== tag) p.append("tag", other);
                })
              }>
              ×
            </button>
          </span>
        ))}
      </p>
      {known.data && known.data.items.length > 0 && (
        <details>
          <summary>Tags in this domain</summary>
          <p className="tags">
            {known.data.items
              .filter((t) => !tags.includes(t.tag))
              .map((t) => (
                <button key={t.tag} type="button" className="tag" onClick={() => go((p) => p.append("tag", t.tag))}>
                  {t.tag} ({t.count})
                </button>
              ))}
          </p>
        </details>
      )}

      {first.error && <Problem error={first.error} />}
      {first.loading && !first.data && <p role="status">Searching…</p>}
      {first.data && hits.length === 0 && <p>Nothing matches.</p>}
      <ul className="entries results">
        {hits.map((hit) => (
          <li key={hit.id}>
            <Link to={`${base}/doc/${hit.id}${hit.message ? `?message=${hit.message}` : ""}`}>{hit.title}</Link>
            {hit.status && <span className={`badge ${hit.status}`}>{hit.status}</span>}
            <span className="meta">
              {" "}
              {hit.path} · {when(hit.updated)} · {actorLabel(hit.updated_by, me)}
            </span>
            {hit.snippet && <p className="snippet">{hit.snippet}</p>}
          </li>
        ))}
      </ul>
      {problem && <Problem error={problem} />}
      {next && <button type="button" onClick={() => void older()}>More results</button>}
    </section>
  );
}
