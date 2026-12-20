import { type FormEvent, useState } from "react";
import { useSession } from "../context";
import { when } from "../format";
import { useLoad } from "../hooks";
import { Link, Problem } from "../Link";
import { Tabs } from "../Tabs";
import type { Agent, BackupView, Domain } from "../types";
import { AuditList } from "./AuditList";
import { Members } from "./Members";

/** For system admins: domains, agents, backups and the system audit log. */
export function System({ tab, domainId }: { tab: string; domainId?: string }) {
  const { me } = useSession();
  if (!me.system_admin) return <p>Only a system admin can open this screen.</p>;
  const current = ["domains", "agents", "backups", "audit"].includes(tab) ? tab : "domains";
  return (
    <section>
      <h1>System</h1>
      <Tabs
        base="/system"
        current={current}
        tabs={[["domains", "Domains"], ["agents", "Agents"], ["backups", "Backups"], ["audit", "Audit log"]]}
      />
      {current === "domains" && (domainId ? <DomainRoles id={domainId} /> : <Domains />)}
      {current === "agents" && <Agents />}
      {current === "backups" && <Backups />}
      {current === "audit" && <SystemAudit />}
    </section>
  );
}

function useDomains() {
  const { api } = useSession();
  return useLoad((signal) => api.get<Domain[]>("/domains", { query: { scope: "all" }, signal }), []);
}

function DomainRoles({ id }: { id: string }) {
  const domains = useDomains();
  if (domains.error) return <Problem error={domains.error} />;
  if (!domains.data) return <p role="status">Loading…</p>;
  const domain = domains.data.find((d) => d.id === id);
  if (!domain) return <p>That domain does not exist.</p>;
  return (
    <>
      <p><Link to="/system/domains">← All domains</Link></p>
      <h2>{domain.name}{domain.archived && " (archived)"}</h2>
      <p className="meta">As a system admin you can assign roles here without holding one, which gives you no access to the documents.</p>
      <Members domainId={domain.id} archived={domain.archived} />
    </>
  );
}

function Domains() {
  const { api, refresh } = useSession();
  const domains = useDomains();
  const [name, setName] = useState("");
  const [colour, setColour] = useState("");
  const [error, setError] = useState<Error>();

  async function attempt(work: () => Promise<unknown>) {
    setError(undefined);
    try {
      await work();
      domains.reload();
      await refresh();
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  async function create(event: FormEvent) {
    event.preventDefault();
    await attempt(async () => {
      await api.request("POST", "/domains", { body: { name: name.trim(), colour: colour || undefined } });
      setName("");
      setColour("");
    });
  }

  return (
    <section aria-label="Domains">
      <h2>Domains</h2>
      {domains.error && <Problem error={domains.error} />}
      <ul className="entries">
        {domains.data?.map((domain) => (
          <DomainRow
            key={`${domain.id}${domain.name}${domain.colour}${domain.archived}`}
            domain={domain}
            onChange={(change) => attempt(() => api.request("PATCH", `/domains/${domain.id}`, { body: change }))}
            onDelete={(typed) => attempt(() => api.request("DELETE", `/domains/${domain.id}`, { query: { name: typed } }))}
          />
        ))}
      </ul>
      {error && <Problem error={error} />}
      <form onSubmit={create}>
        <h3>New domain</h3>
        <label>
          Name
          <input value={name} onChange={(event) => setName(event.target.value)} maxLength={60} required />
        </label>
        <label>
          Colour (optional, such as #1d4ed8; one is chosen if left empty)
          <input value={colour} onChange={(event) => setColour(event.target.value)} pattern="#[0-9a-fA-F]{6}" placeholder="#1d4ed8" />
        </label>
        <button type="submit" disabled={!name.trim()}>Create</button>
      </form>
    </section>
  );
}

function DomainRow({
  domain,
  onChange,
  onDelete,
}: {
  domain: Domain;
  onChange: (change: object) => Promise<void>;
  onDelete: (name: string) => Promise<void>;
}) {
  const [deleting, setDeleting] = useState(false);
  const [typed, setTyped] = useState("");
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(domain.name);
  const [colour, setColour] = useState(domain.colour);
  return (
    <li>
      <span className="swatch" style={{ background: domain.colour }} aria-hidden="true" />{" "}
      <strong>{domain.name}</strong>
      {domain.archived && <span className="badge">archived</span>}{" "}
      {editing ? (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void onChange({ name: name.trim(), colour });
            setEditing(false);
          }}
        >
          <label>
            Name
            <input value={name} onChange={(event) => setName(event.target.value)} maxLength={60} required />
          </label>
          <label>
            Colour
            <input type="color" value={colour} onChange={(event) => setColour(event.target.value)} />
          </label>
          <button type="submit">Save</button> <button type="button" onClick={() => setEditing(false)}>Cancel</button>
        </form>
      ) : (
        <>
          <button type="button" onClick={() => setEditing(true)}>Rename or recolour</button>{" "}
          <button type="button" onClick={() => void onChange({ archived: !domain.archived })}>
            {domain.archived ? "Restore" : "Archive"}
          </button>{" "}
          <Link to={`/system/domains/${domain.id}`}>Roles</Link>
          {domain.archived && !deleting && (
            <>
              {" "}
              <button type="button" onClick={() => setDeleting(true)}>Delete permanently</button>
            </>
          )}
          {domain.archived && deleting && (
            <form
              onSubmit={(event) => {
                event.preventDefault();
                void onDelete(typed);
              }}
            >
              <p className="problem">
                This deletes every document of {domain.name}, its history, its roles and its backups. It cannot be undone.
              </p>
              <label>
                Type the domain's name to confirm
                <input value={typed} onChange={(event) => setTyped(event.target.value)} autoFocus />
              </label>
              <button type="submit" disabled={typed !== domain.name}>Delete for good</button>{" "}
              <button type="button" onClick={() => { setDeleting(false); setTyped(""); }}>Cancel</button>
            </form>
          )}
        </>
      )}
    </li>
  );
}

function Agents() {
  const { api } = useSession();
  const agents = useLoad((signal) => api.get<Agent[]>("/agents", { signal }), []);
  const [name, setName] = useState("");
  const [removing, setRemoving] = useState<string>();
  const [error, setError] = useState<Error>();

  async function attempt(work: () => Promise<unknown>) {
    setError(undefined);
    try {
      await work();
      agents.reload();
    } catch (failure) {
      setError(failure instanceof Error ? failure : new Error(String(failure)));
    }
  }

  return (
    <section aria-label="Agents">
      <h2>Agents and apps</h2>
      <p className="meta">Credentials are created and rotated in Keycloak. Registering a name here lets the client <code>split-brain-agent-&lt;name&gt;</code> sign in.</p>
      {agents.error && <Problem error={agents.error} />}
      {agents.data?.length === 0 && <p>No agent is registered.</p>}
      <ul className="entries">
        {agents.data?.map((agent) => (
          <li key={agent.name}>
            <strong>{agent.name}</strong> <span className="meta">{agent.client_id}</span>
            {!agent.enabled && <span className="badge">disabled</span>}{" "}
            <button type="button" onClick={() => void attempt(() => api.request("PATCH", `/agents/${agent.name}`, { body: { enabled: !agent.enabled } }))}>
              {agent.enabled ? "Disable" : "Enable"}
            </button>{" "}
            {removing === agent.name ? (
              <>
                <button type="button" onClick={() => { setRemoving(undefined); void attempt(() => api.request("DELETE", `/agents/${agent.name}`)); }}>
                  Confirm remove
                </button>{" "}
                <button type="button" onClick={() => setRemoving(undefined)}>Cancel</button>
              </>
            ) : (
              <button type="button" onClick={() => setRemoving(agent.name)}>Remove</button>
            )}
          </li>
        ))}
      </ul>
      {error && <Problem error={error} />}
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void attempt(async () => {
            await api.request("POST", "/agents", { body: { name: name.trim() } });
            setName("");
          });
        }}
      >
        <h3>Register an agent</h3>
        <label>
          Name (lower case words joined by hyphens)
          <input value={name} onChange={(event) => setName(event.target.value)} required />
        </label>
        <button type="submit" disabled={!name.trim()}>Register</button>
      </form>
    </section>
  );
}

function Backups() {
  const { api } = useSession();
  const view = useLoad((signal) => api.get<BackupView>("/backups", { signal }), []);
  if (view.error) return <Problem error={view.error} />;
  if (!view.data) return <p role="status">Loading…</p>;
  const backups = view.data;
  if (!backups.configured) {
    return (
      <section aria-label="Backups">
        <h2>Backups</h2>
        <p role="alert" className="problem">Backups are not set up: no backup folder is configured.</p>
      </section>
    );
  }
  const label = (target: BackupView["targets"][number]) =>
    target.kind === "domain" ? `Domain ${target.name ?? target.id}` : target.kind === "system" ? "System database" : target.kind === "removal-list" ? "List of removed documents" : target.kind === "removed-domains" ? "Removal of deleted domains" : "Cleanup of old backups";
  return (
    <section aria-label="Backups">
      <h2>Backups</h2>
      <p role={backups.failing ? "alert" : "status"} className={backups.failing ? "problem" : undefined}>
        {backups.failing ? "The latest backup failed for at least one item." : "The latest backups succeeded."}
      </p>
      <p className="meta">
        {backups.encrypted ? "Encrypted" : "Not encrypted"} · {backups.schedule ?? "no schedule"} · kept {backups.retention_days ?? "?"} days · last run {backups.last_run ? when(backups.last_run) : "never"}
      </p>
      <table className="table">
        <thead>
          <tr><th>Item</th><th>Last success</th><th>Failure since</th></tr>
        </thead>
        <tbody>
          {backups.targets.map((target) => (
            <tr key={`${target.kind}${target.id ?? ""}`}>
              <td>{label(target)}</td>
              <td>{target.last_success ? when(target.last_success) : "never"}</td>
              <td className={target.failure ? "problem" : undefined}>
                {target.failure ? `${when(target.failure.at)}: ${target.failure.detail}` : ""}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

function SystemAudit() {
  const domains = useDomains();
  const names = Object.fromEntries((domains.data ?? []).map((d) => [d.id, d.name]));
  return <AuditList url="/audit" names={names} />;
}
