import { type FormEvent, useRef, useState } from "react";
import { loadPage } from "../api";
import { useDomain, useSession } from "../context";
import { actorLabel, when } from "../format";
import { useLoad } from "../hooks";
import { Icon } from "../Icon";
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
  // Nothing is listed until something is asked for.
  const asked = tags.length > 0 || Object.keys(query).some((name) => name !== "tag" && name !== "match");

  const first = useLoad(
    async (signal) =>
      asked ? await loadPage<Hit>(api, `/domains/${domain.id}/search`, "cursor", undefined, query, signal) : undefined,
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

  const form = useRef<HTMLFormElement>(null);

  /** What is typed in the form goes along with every change, so nothing typed is lost. */
  function go(change: (params: URLSearchParams) => void) {
    const params = new URLSearchParams(search);
    const fields = new FormData(form.current!);
    for (const name of filterNames) {
      if (name === "match") continue;
      const value = String(fields.get(name) ?? "").trim();
      if (value) params.set(name, value);
      else params.delete(name);
    }
    change(params);
    const text = params.toString();
    navigate(`${base}/search${text ? `?${text}` : ""}`);
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    go(() => {});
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

  const others = known.data?.items.filter((t) => !tags.includes(t.tag)) ?? [];

  return (
    <section className="search">
      <h1>Search {domain.name}</h1>
      <form ref={form} onSubmit={submit} key={key} className="search-form" role="search">
        <div className="search-bar">
          <input name="q" aria-label="Words" placeholder="Search words…" defaultValue={search.get("q") ?? ""} maxLength={500} />
          <button type="submit">
            <Icon name="search" />
            Search
          </button>
        </div>
        <div className="inline-form">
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
        </div>
      </form>

      {(tags.length > 0 || others.length > 0) && (
        <div className="tags tag-filter">
          <span className="meta">Tags</span>
          {tags.map((tag) => (
            <span key={tag} className="tag selected">
              {tag}
              <button
                type="button"
                aria-label={`Remove ${tag} from the search`}
                onClick={() =>
                  go((p) => {
                    p.delete("tag");
                    for (const other of tags) if (other !== tag) p.append("tag", other);
                    if (tags.length <= 2) p.delete("match");
                  })
                }
              >
                ×
              </button>
            </span>
          ))}
          {/* Choosing between all and any only means something with two or more. */}
          {tags.length > 1 && (
            <select
              aria-label="Tags match"
              value={search.get("match") ?? "all"}
              onChange={(event) =>
                go((p) => (event.target.value === "any" ? p.set("match", "any") : p.delete("match")))
              }
            >
              <option value="all">match all</option>
              <option value="any">match any</option>
            </select>
          )}
          {others.map((t) => (
            <button key={t.tag} type="button" className="tag" onClick={() => go((p) => p.append("tag", t.tag))}>
              {t.tag} <small>{t.count}</small>
            </button>
          ))}
        </div>
      )}

      {first.error && <Problem error={first.error} />}
      {asked && first.loading && !first.data && <p role="status">Searching…</p>}
      {!asked && <p className="meta">Type some words, or choose a filter or a tag, then search.</p>}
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
