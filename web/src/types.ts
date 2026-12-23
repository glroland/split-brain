export type Role = "read" | "read-write" | "admin";

export interface Domain {
  id: string;
  name: string;
  colour: string;
  archived: boolean;
  /** Absent for a system admin who holds no role in the domain. */
  role: Role | null;
}

export interface Me {
  actor: string;
  /** Every name history may hold for this person, `actor` included. */
  actors?: string[];
  client: string;
  email: string | null;
  system_admin: boolean;
  domains: Domain[];
}

export interface Summary {
  id: string;
  path: string;
  title: string;
  type: string;
  status: string | null;
  created: string;
  updated: string;
  updated_by: string;
  version: string;
}

export interface Folder {
  path: string;
  folders: string[];
  documents: Summary[];
}

export interface DocumentFull {
  id: string;
  path: string;
  type: string;
  title: string;
  tags: string[];
  status: string | null;
  source: string | null;
  created: string;
  created_by: string;
  created_via: string | null;
  updated: string;
  updated_by: string;
  updated_via: string | null;
  fields: Record<string, unknown>;
  /** The text of a markdown or other text document; empty for the other types. */
  body: string;
  /** Every type but markdown has its file's media type, size and checksum. */
  file: { media_type: string; size: number; sha256: string } | null;
  version: string;
}

/** One message of a forum. A deleted one has no author, time or real text unless a domain admin asked to see it. */
export interface ForumMessage {
  seq: number;
  id: string;
  parent: string | null;
  /** Only on the first message of a thread. */
  topic: string | null;
  author: string | null;
  via: string | null;
  at: string | null;
  text: string;
  deleted: boolean;
  deleted_by?: string;
  deleted_at?: string;
}

/** A save: the document, and whether it was merged with newer changes. */
export interface Saved extends DocumentFull {
  merged: boolean;
}

export interface Moved extends DocumentFull {
  links_rewritten: number;
}

export function canWrite(domain: Domain): boolean {
  return !domain.archived && (domain.role === "read-write" || domain.role === "admin");
}

export interface Revision {
  commit: string;
  at: string;
  author: string;
  via: string | null;
  kind: string;
  title: string;
  reason: string | null;
  merged: boolean;
  path: string | null;
  previous_path: string | null;
  /** Absent for a deletion. */
  version: string | null;
  previous_version: string | null;
  diff: string;
}

export interface Group {
  author: string;
  /** Sent to a domain admin only. */
  author_email?: string | null;
  via: string | null;
  from: string;
  to: string;
  revisions: Revision[];
  diff: string | null;
}

export interface TrashEntry {
  id: string;
  title: string;
  path: string | null;
  version: string | null;
  deleted: string;
  deleted_by: string;
  deleted_via: string | null;
  reason: string | null;
  seq: number;
}

/** A change as any reader of the domain sees it. */
export interface UpdateEntry {
  seq: number;
  at: string;
  actor: string;
  via: string | null;
  document: string;
  kind: string;
  title: string;
  reason: string | null;
}

export interface ChangeEntry {
  seq: number;
  at: string;
  actor: string;
  via: string | null;
  document: string;
  kind: string;
  title: string;
  reason: string | null;
  commit: string | null;
  removed: boolean;
}

export interface Hit extends Summary {
  snippet: string;
  /** For a forum, the message that matched. */
  message?: string;
}

export interface TagCount {
  tag: string;
  count: number;
}

/** Permanent removal and the admin tools need the domain admin role. */
export function isDomainAdmin(domain: Domain): boolean {
  return !domain.archived && domain.role === "admin";
}

export interface AuditEntry {
  seq: number;
  at: string;
  actor: string;
  event: string;
  target: string;
  detail: string;
}

export interface Member {
  email: string | null;
  agent: string | null;
  role: Role;
  signed_in: boolean;
}

export interface Agent {
  name: string;
  client_id: string;
  enabled: boolean;
  connected: boolean;
}

export interface Candidates {
  agents: Agent[];
  people: string[];
  known: boolean | null;
}

export interface BackupTarget {
  kind: "system" | "domain" | "removal-list" | "removed-domains" | "cleanup";
  id: string | null;
  name: string | null;
  last_success: string | null;
  failure: { at: string; detail: string } | null;
}

export interface BackupView {
  configured: boolean;
  encrypted: boolean;
  schedule: string | null;
  retention_days: number | null;
  last_run: string | null;
  failing: boolean;
  targets: BackupTarget[];
}

/** A person who has signed in. `linked` is false after a reset, until they sign in again. */
export interface User {
  email: string;
  linked: boolean;
}
