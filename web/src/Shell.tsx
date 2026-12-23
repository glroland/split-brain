import { useCallback, useEffect, useMemo, useState } from "react";
import { readableOn } from "./colour";
import { DomainContext, ImagesContext, TreeContext, useDomain, useSession } from "./context";
import { createImageLoader } from "./images";
import { Icon } from "./Icon";
import { Link } from "./Link";
import { Logo } from "./Logo";
import { ImportUrlDialog, NewForumDialog, NewFolderDialog } from "./CreateDialogs";
import { NewMenu, type NewChoice } from "./NewMenu";
import { match, navigate, useLocation } from "./router";
import { Browse } from "./screens/Browse";
import { ChatWidget } from "./screens/ChatWidget";
import { DocumentView } from "./screens/DocumentView";
import { DomainAdmin } from "./screens/DomainAdmin";
import { Edit } from "./screens/Edit";
import { History } from "./screens/History";
import { Quick } from "./screens/Quick";
import { Search } from "./screens/Search";
import { System } from "./screens/System";
import { Trash } from "./screens/Trash";
import { Upload } from "./screens/Upload";
import { applyTheme, getTheme, type Theme } from "./theme";
import { canWrite } from "./types";
import { Tree } from "./Tree";

/** One image loader for the domain on screen, which lets go of its pictures when the domain changes. */
function Images({ domain, children }: { domain: string; children: React.ReactNode }) {
  const { api } = useSession();
  const loader = useMemo(() => createImageLoader(api, domain), [api, domain]);
  useEffect(() => () => loader.dispose(), [loader]);
  return <ImagesContext.Provider value={loader}>{children}</ImagesContext.Provider>;
}

export function Shell() {
  const { me, signOut } = useSession();
  const { path } = useLocation();
  const [theme, setTheme] = useState<Theme>(getTheme);
  const [creating, setCreating] = useState<NewChoice | null>(null);
  const [collapsed, setCollapsed] = useState(() => stored("split-brain-sidebar") === "closed");
  const toggleSidebar = () => {
    setCollapsed(!collapsed);
    store("split-brain-sidebar", collapsed ? "open" : "closed");
  };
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
  const sections = ["new", "upload", "search", "trash", "admin"];
  const here = (section: string) => {
    const prefix = `/d/${shown?.id}`;
    const named = sections.find((name) => path.startsWith(`${prefix}/${name}`));
    // Browse also covers the domain root and the document screens.
    return (section === "browse" ? !named : named === section) ? "current" : undefined;
  };
  const base = shown ? `/d/${shown.id}` : "";

  return (
    <div className="shell" style={style}>
      <header className="band">
        {domain && !system && (
          <button
            type="button"
            className="icon-button sidebar-toggle"
            aria-label={collapsed ? "Show folder tree" : "Hide folder tree"}
            aria-expanded={!collapsed}
            aria-controls="side"
            onClick={toggleSidebar}
          >
            ☰
          </button>
        )}
        <Link to="/" className="brand" aria-label="Split Brain home">
          <Logo />
        </Link>
        {system && <span className="domain-name">System</span>}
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
              {canWrite(shown) && <NewMenu base={base} current={here("new") === "current"} onChoose={setCreating} />}
              {canWrite(shown) && <Link to={`${base}/upload`} className={here("upload")}><Icon name="upload" />Upload</Link>}
              <Link to={`${base}/browse`} className={here("browse")}><Icon name="folder" />Browse</Link>
              <Link to={`${base}/search`} className={here("search")}><Icon name="search" />Search</Link>
              {shown.role === "admin" && <Link to={`${base}/admin`} className={here("admin")}><Icon name="shield" />Admin</Link>}
            </>
          )}
        </nav>
        <span className="spacer" />
        {me.system_admin && (
          <Link to="/system" className={`icon-button tilt${system ? " current" : ""}`} label="System" current={system}>
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
              <path
                strokeLinecap="round"
                strokeLinejoin="round"
                d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"
              />
            </svg>
          </Link>
        )}
        <span className="who" title={me.email ?? me.actor}>{me.email ?? me.actor}</span>
        <button
          type="button"
          className="icon-button tilt"
          aria-label={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
          onClick={() => {
            const next = theme === "dark" ? "light" : "dark";
            applyTheme(next);
            setTheme(next);
          }}
        >
          {theme === "dark" ? "☀" : "☾"}
        </button>
        <button type="button" onClick={signOut}>
          Sign out
        </button>
      </header>
      {!me.email && (
        <p className="notice" role="status">
          Your email address is not verified in Keycloak, so roles given to it do not reach you, and yours cannot follow a
          move to another realm.
        </p>
      )}
      {system ? (
        <main>
          <SystemScreen path={path} />
        </main>
      ) : domain ? (
        <DomainContext.Provider value={domain}>
          <Images domain={domain.id}>
            <Workspace path={path} collapsed={collapsed} creating={creating} onCreated={() => setCreating(null)} />
          </Images>
        </DomainContext.Provider>
      ) : (
        <main>
          <p>
            {me.domains.length === 0 && !me.system_admin
              ? "You have no access to any domain yet. Ask an administrator for a role."
              : "Opening…"}
          </p>
        </main>
      )}
    </div>
  );
}

function stored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function store(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // A display preference only; it just will not persist.
  }
}

/** An open domain: the folder tree beside the screen. */
function Workspace({
  path,
  collapsed,
  creating,
  onCreated,
}: {
  path: string;
  collapsed: boolean;
  /** A dialog the header's New menu asked for. */
  creating: NewChoice | null;
  onCreated: () => void;
}) {
  const domain = useDomain();
  const [stamp, setStamp] = useState(0);
  const [revealed, setRevealed] = useState<{ folder: string; n: number } | null>(null);
  const [menu, setMenu] = useState(false);
  const changed = useCallback(() => setStamp((n) => n + 1), []);
  const reveal = useCallback((folder: string) => setRevealed((now) => ({ folder, n: (now?.n ?? 0) + 1 })), []);
  const sync = useMemo(() => ({ stamp, changed, reveal, revealed }), [stamp, changed, reveal, revealed]);

  const folder = match("/d/:domain/browse/*path", path)?.path;
  useEffect(() => {
    if (folder !== undefined) reveal(folder);
  }, [folder, reveal]);
  // On a narrow screen the tree is a drawer, and choosing something closes it.
  useEffect(() => setMenu(false), [path]);

  return (
    <TreeContext.Provider value={sync}>
      <div className="workspace" data-menu={menu} data-collapsed={collapsed}>
        <button type="button" className="menu-toggle" aria-expanded={menu} aria-controls="side" onClick={() => setMenu(!menu)}>
          Documents
        </button>
        <aside id="side" className="side">
          <Tree key={domain.id} />
        </aside>
        <main>
          <Screen path={path} />
        </main>
        <ChatWidget key={domain.id} documentId={openDocument(path)} />
        {creating === "forum" && <NewForumDialog folder={revealed?.folder ?? folder ?? ""} onClose={onCreated} />}
        {creating === "import" && <ImportUrlDialog folder={revealed?.folder ?? folder ?? ""} onClose={onCreated} />}
        {creating === "folder" && <NewFolderDialog parent={revealed?.folder ?? folder ?? ""} onClose={onCreated} />}
      </div>
    </TreeContext.Provider>
  );
}

/** The document on screen, which the chat is shown. */
function openDocument(path: string): string | undefined {
  const found =
    match("/d/:domain/doc/:id", path) ?? match("/d/:domain/edit/:id", path) ?? match("/d/:domain/history/:id", path);
  return found?.id;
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
  if (match("/d/:domain/new", path)) return <Quick />;
  if (match("/d/:domain/upload", path)) return <Upload />;
  if (match("/d/:domain/search", path)) return <Search />;
  if (match("/d/:domain/trash", path)) return <Trash />;
  const admin = match("/d/:domain/admin/:tab", path) ?? match("/d/:domain/admin", path);
  if (admin) return <DomainAdmin tab={admin.tab ?? "members"} />;
  const browse = match("/d/:domain/browse/*path", path) ?? match("/d/:domain", path);
  return <Browse key={browse?.path ?? ""} path={browse?.path ?? ""} />;
}
