// Agent-Managed sandboxes (wiki architecture/agent-managed-cloud-nodes, Wave AMN-3): servers an agent made through a
// Cloud/VPS integration and attached for its project. Never a machine of the workspace and never a place to pick;
// Settings, Places, Cloud sandboxes lists them under their integration, tagged Agent Managed, and hides them while
// there are none. Read from `places.list`'s `agent_managed_sandboxes`. Pure, so the node tests read it with no page.

import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { awaySaid, awayWord } from "./placesWords";

type Row = Record<string, unknown>;

export type ServerTransport = "ssh_tunnel" | "outbound_join";

/** One Agent-Managed server, as `places.list` says it (`hub/src/agent_managed_nodes.rs` `node_json`). */
export interface ManagedServer {
  id: string;
  label: string;
  name: string;
  integrationId: string;
  integrationName: string;
  externalId: string;
  host: string;
  os: string;
  cpus: number;
  ramMb: number;
  ownerProject: string;
  ownerThread: string;
  transport: ServerTransport;
  persistent: boolean;
  state: "running" | "paused" | "off";
  up: boolean;
  lastSeen: number;
  sessions: number;
  createdAt: number;
}

/** The servers one integration attached, with how many are active. */
export interface ManagedGroup {
  integrationId: string;
  integrationName: string;
  active: number;
  servers: ManagedServer[];
}

const str = (v: unknown): string => (typeof v === "string" ? v : "");
const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : 0);

function serverOf(raw: unknown, group: { id: string; name: string }): ManagedServer | null {
  if (!raw || typeof raw !== "object") return null;
  const n = raw as Row;
  const id = str(n.id);
  if (!id) return null;
  const cap = (n.capacity ?? null) as Row | null;
  const state = n.state === "paused" || n.state === "off" ? n.state : "running";
  return {
    id,
    label: str(n.label) || str(n.name) || t("settings.agentManaged.cloudServer"),
    name: str(n.name),
    integrationId: str(n.integration_id) || group.id,
    integrationName: str(n.integration_name) || group.name,
    externalId: str(n.external_id),
    host: str(n.host_display),
    os: str(n.os),
    cpus: num(cap?.total_cpus),
    ramMb: num(cap?.total_ram_mb),
    ownerProject: str(n.owner_project),
    ownerThread: str(n.owner_thread),
    transport: n.transport === "outbound_join" ? "outbound_join" : "ssh_tunnel",
    persistent: n.persistent === true,
    state,
    up: n.up === true,
    lastSeen: num(n.last_seen),
    sessions: Math.round(num(n.running_threads)),
    createdAt: num(n.created_at),
  };
}

/**
 * `places.list`'s `agent_managed_sandboxes`, made safe to draw: one group per integration with a server attached now,
 * in the hub's order, each server with an id. Groups that name the same integration (the hub groups by id and name, so
 * a renamed one can come twice) are one, under its first name. A group with none is left out (the hub leaves it out
 * too), and a hub from before says none at all.
 */
export function managedGroupsOf(answer: unknown): ManagedGroup[] {
  const list = ((answer ?? {}) as Row).agent_managed_sandboxes;
  if (!Array.isArray(list)) return [];
  const out: ManagedGroup[] = [];
  const byId = new Map<string, ManagedGroup>();
  for (const g of list as unknown[]) {
    if (!g || typeof g !== "object") continue;
    const r = g as Row;
    const id = str(r.integration_id);
    if (!id) continue;
    const name = str(r.integration_name) || id;
    const servers = (Array.isArray(r.nodes) ? (r.nodes as unknown[]) : []).map((n) => serverOf(n, { id, name })).filter((s): s is ManagedServer => !!s);
    if (!servers.length) continue;
    const was = byId.get(id);
    if (was) {
      const seen = new Set(was.servers.map((x) => x.id));
      was.servers.push(...servers.filter((x) => !seen.has(x.id)));
      was.active = was.servers.length;
      continue;
    }
    const group = { integrationId: id, integrationName: name, active: servers.length, servers };
    byId.set(id, group);
    out.push(group);
  }
  return out;
}

/** The catalog id an integration's icon is kept under: `dev.pill.hetzner-cloud` is `hetzner-cloud`. */
export const catalogSlug = (integrationId: string): string => integrationId.replace(/^dev\.pill\./, "");

/** Whether a server is up: Health's to say where it has a row there, which is live; the list is read again only every few seconds. */
export const serverUp = (s: Pick<ManagedServer, "up">, health?: Row): boolean => (health ? health.up === true : s.up);

/** A server's state in one word, in the language the app speaks: while its line is down why it is (`health`, its row there), else as it is set. */
export function serverStateWord(s: Pick<ManagedServer, "up" | "state">, health?: Row): string {
  if (!serverUp(s, health)) return awaySaid(awayWord(health));
  return s.state === "paused" ? t("settingsInline.projectPage.paused") : s.state === "off" ? t("settingsInline.advancedWords.off") : t("settingsInline.projectPage.running");
}

export const TRANSPORT_WORDS: Readonly<Record<ServerTransport, string>> = { get ssh_tunnel() { return t("settings.agentManaged.sshTunnel"); }, get outbound_join() { return t("settings.agentManaged.outboundJoin"); } };

/** Kept when its thread is archived (Persistent), else detached with it (Ephemeral). */
export const lifecycleWord = (s: Pick<ManagedServer, "persistent">): string => (s.persistent ? t("settings.agentManaged.persistent") : t("settings.agentManaged.ephemeral"));

/** A group's count, as its row ends: `2 servers`, however each of them stands. */
export const serversWords = (n: number): string => t(n === 1 ? "settings.agentManaged.servers.one" : "settings.agentManaged.servers.many", { n });

/** A server's CPUs and memory, each its own part (`4 vCPU`, `8 GB`); none it did not say. */
export function capacityParts(s: Pick<ManagedServer, "cpus" | "ramMb">): string[] {
  const parts: string[] = [];
  if (s.cpus) parts.push(`${s.cpus} vCPU`);
  if (s.ramMb) {
    const gb = s.ramMb / 1024;
    parts.push(`${Number.isInteger(gb) ? gb : gb.toFixed(1)} GB`);
  }
  return parts;
}

/** Whether Pause or Resume is the server's next action: Resume for any server not running (paused or off). */
export const pauseAction = (s: Pick<ManagedServer, "state">): { word: string; command: "node.pause" | "node.resume" } =>
  s.state === "running" ? { word: t("settingsInline.projectPage.pause2"), command: "node.pause" } : { word: t("settings.updates.resume"), command: "node.resume" };

/**
 * The Disconnect confirm: what it ends, and that the server itself stays (and may still be billed, as the hub says it:
 * a self-hosted one may not be) until its integration deletes it.
 */
export function disconnectSays(s: Pick<ManagedServer, "label">, integrationName: string): { title: string; lead: string; ok: string } {
  return {
    title: t("settings.agentManaged.disconnect", { label: s.label }),
    lead: t("settings.agentManaged.pillLosesAccessServerKeeps", { integrationName }),
    ok: t("settingsInline.agentManagedSandboxes.disconnect2"),
  };
}

/** A Pill id in words a hub wrote: never shown. */
const RAW_ID = /\b(?:nod|thr|prj|sbx|plc|itm|job)_[0-9A-HJKMNP-TV-Z]{10,}\b|\bnode:\S+/g;

/**
 * The toast once disconnected: what the hub's reminder (`node.detach_agent_managed`'s `reminder`) says, short enough
 * to be read whole in a toast: the server, that it may still be billed, and where to delete it. Its words are only
 * ever the server's label and the integration's name (never a raw id, `RAW_ID` scrubbed from either).
 */
export function disconnectedToast(s: Pick<ManagedServer, "label">, integrationName: string): string {
  const label = s.label.replace(RAW_ID, "").trim() || t("settings.agentManaged.server");
  return t("settings.agentManaged.disconnectedMayStillBilledUntil", { label, integrationName: integrationName.replace(RAW_ID, "").trim() || t("settings.agentManaged.integration") });
}
