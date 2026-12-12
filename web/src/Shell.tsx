import { useEffect } from "react";
import { readableOn } from "./colour";
import { DomainContext, useSession } from "./context";
import { Link } from "./Link";
import { match, navigate, useLocation } from "./router";
import { Browse } from "./screens/Browse";
import { DocumentView } from "./screens/DocumentView";
import { DomainAdmin } from "./screens/DomainAdmin";
import { Edit } from "./screens/Edit";
import { History } from "./screens/History";
import { Search } from "./screens/Search";
import { System } from "./screens/System";
import { Trash } from "./screens/Trash";

export function Shell() {
  const { me, signOut } = useSession();
  const { path } = useLocation();
  const route = match("/d/:domain/*rest", path) ?? match("/d/:domain", path);
  const domain = me.domains.find((d) => d.id === route?.domain) ?? null;
  const first = me.domains[0];
  const system = path === "/system" || path.startsWith("/system/");

  // A page about a domain always names one that is on screen. Anything else
  // goes to the first domain, or to the system screens for an admin with none.
  useEffect(() => {
    if (domain || system) return;
    if (first) navigate(`/d/${first.id}`, true);
    else if (me.system_admin) navigate("/system", true);
  }, [domain, system, first, me.system_admin]);

  const shown = system ? null : domain;
  const style = shown
    ? ({ "--domain": shown.colour, "--on-domain": readableOn(shown.colour) } as React.CSSProperties)
    : undefined;
  const base = shown ? `/d/${shown.id}` : "";

  return (
    <div className="shell" style={style}>
      <header className="band">
        <strong className="domain-name">{shown ? shown.name : system ? "Split Brain: system" : "Split Brain"}</strong>
        {me.domains.length > 0 && (
          <select aria-label="Domain" value={shown?.id ?? ""} onChange={(event) => navigate(`/d/${event.target.value}`)}>
            {!shown && <option value="">Choose a domain</option>}
            {me.domains.map((d) => (
              <option key={d.id} value={d.id}>
                {d.name}
              </option>
            ))}
          </select>
        )}
        <nav aria-label="Main" className="main-nav">
          {shown && (
            <>
              <Link to={`${base}/browse`}>Browse</Link>
              <Link to={`${base}/search`}>Search</Link>
              <Link to={`${base}/trash`}>Trash</Link>
              {shown.role === "admin" && <Link to={`${base}/admin`}>Admin</Link>}
            </>
          )}
          {me.system_admin && <Link to="/system">System</Link>}
        </nav>
        <span className="spacer" />
        <span className="who">{me.email ?? me.actor}</span>
        <button type="button" onClick={signOut}>
          Sign out
        </button>
      </header>
      <main>
        {system ? (
          <SystemScreen path={path} />
        ) : domain ? (
          <DomainContext.Provider value={domain}>
            <Screen path={path} />
          </DomainContext.Provider>
        ) : (
          <p>
            {me.domains.length === 0 && !me.system_admin
              ? "You have no access to any domain yet. Ask an administrator for a role."
              : "Opening…"}
          </p>
        )}
      </main>
    </div>
  );
}

function SystemScreen({ path }: { path: string }) {
  const roles = match("/system/domains/:id", path);
  const tab = match("/system/:tab", path)?.tab ?? match("/system/:tab/*rest", path)?.tab ?? "domains";
  return <System tab={tab} domainId={roles?.id} />;
}

function Screen({ path }: { path: string }) {
  const doc = match("/d/:domain/doc/:id", path);
  if (doc) return <DocumentView key={doc.id} id={doc.id!} />;
  const edit = match("/d/:domain/edit/:id", path);
  if (edit) return <Edit key={edit.id} id={edit.id!} />;
  const history = match("/d/:domain/history/:id", path);
  if (history) return <History key={history.id} id={history.id!} />;
  if (match("/d/:domain/search", path)) return <Search />;
  if (match("/d/:domain/trash", path)) return <Trash />;
  const admin = match("/d/:domain/admin/:tab", path) ?? match("/d/:domain/admin", path);
  if (admin) return <DomainAdmin tab={admin.tab ?? "members"} />;
  const browse = match("/d/:domain/browse/*path", path) ?? match("/d/:domain", path);
  return <Browse key={browse?.path ?? ""} path={browse?.path ?? ""} />;
}
