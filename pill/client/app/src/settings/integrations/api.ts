// Settings → Integrations: every call to the hub and every row these screens read, in one place (Wave B UI, Track 2).
//
// The screens never name a command or a row kind themselves: they call what is here. So they build against
// `origin/main` today and bind to Wave B-API (Track 1) as it lands, with nothing to change but this file.
//
// - Reads: the catalog (`integration.catalog`: manifests, the member's plugins, each machine's capabilities), with
//   the bundled roster (`roster.gen.ts`) until the hub answers; an extension's checklist (`integration.extension_pair`
//   read, `step: "poll"`).
// - Rows, read defensively off the sync store: `integration_connection`, `integration_profile`, `integration_access`,
//   `integration_thread_grant`, `integration_access_request`, the legacy `connection`, `node` and the workspace's
//   health. A kind the hub does not serve yet reads as empty.
// - Commands: the nine record commands, and the calls that never touch the record (`integration.install`,
//   `integration.profile_secret_set` / `_clear` / `profile_secrets_status`, `integration.profile_test`,
//   `integration.owner_step`, a live sign-in's `integration.owner_step_start` / `_poll` / `_cancel`,
//   `integration.extension_pair`, `integration.open_privacy_pane`), and a hosted MCP server's sign-in run by the hub itself
//   (`integration.remote_mcp_oauth_start` / `_poll` / `_finish` / `_cancel`).
//
// Nothing secret is kept: a secret goes from the sealed field straight into `profileSecretSet` (or, for a hosted MCP
// server's own OAuth client, `remoteMcpOauthStart`) and is never put in a
// row, a signal that outlives the call, storage or a log. A pairing link the hub returns (Ruling 44's fallback) is
// put on the clipboard by `copyPairLink` and dropped; it is never returned to a screen.

import { createEffect, createMemo, createRoot, createSignal, runWithOwner, untrack } from "solid-js";
import { keptOffDevice } from "@pill/sync";
import type { Row } from "@pill/sync";
import { hubConnectsRedirects, hubTakesSignInCodes, link, read, send, status, the, useHealth, useRow, useRows, useRowsLoaded } from "../../sync";
import { hasFeature, suggestDismissOffered } from "../../features";
import type { ProductFeatureId } from "../../features";
import { sentByHand } from "../../asks/byHand";
import { hubMap } from "../../shell/hubMap";
import { onHubSwitch } from "../../shell/hubSwitch";
import { HUB_SAYS } from "../../shell/refusals";
import { shared } from "../shared";
import { integrationRows } from "./rows";
import { directOrigin } from "../../files/stream";
import { BUNDLED_MANIFESTS } from "./roster.gen";
import { autoReauthAdd, autoReauthRules, autoReauthState, buildCatalog, flowOf, hostedByHub, osWord, shippedIds, withoutCodeWays, withoutStaged, STAGED_FEATURES } from "./catalog";
import { followRows } from "./grantLane";
import { LEVELS } from "./types";
import { bounceCallbackOrigin, oauthStateOf, onOauthBounceCallback } from "./oauthBounce";
import { LINK_ID, readMethod, readWallet } from "./stripeLink";
import type { LocalSigninSaid } from "./localAdopt";
import type { PaymentMethod, WalletProfile } from "./stripeLink";
import type { AccessDecision, AccessPolicyRow, ConnectionRow, Entry, Level, Machine, PairStatus, PairStep, Place, PluginEgressPort, PluginRow, PluginRuns, PluginSetupValue, PluginSignIn, ProfileRow, RawManifest, ThreadGrantRow, AccessRequestRow, GitProfileConfig } from "./types";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

// ------------------------------------------------------------------ the answer of a call

/**
 * A call's answer: done, with what it answered, and the revision of the record it was taken at, where the hub said it; or
 * refused, with the hub's reason (never shown raw: see `plainWords`).
 */
export type Answer<T = Record<string, unknown>> = { ok: true; output: T; rev?: number } | { ok: false; reason: string };

/**
 * Sends a command and waits for its answer. Never throws: a call that could not be sent is refused with "". One made with
 * the line down waits for it (the device's outbox) and answers once the hub does: a call someone watches is `callLive`.
 */
export async function call<T = Record<string, unknown>>(name: string, args: Record<string, unknown>): Promise<Answer<T>> {
  try {
    const a = await send(name, args).answer;
    if (!a.ok) return { ok: false, reason: str((a as { reason?: unknown }).reason) };
    return { ok: true, output: (a.output ?? {}) as T, ...(typeof a.rev === "number" ? { rev: a.rev } : {}) };
  } catch {
    return { ok: false, reason: "" };
  }
}

/** Whether a status says the line is down (offline, dialled again, stopped). One not said yet is not known to be. */
const lineIsDown = (s: { line?: string } | null | undefined): boolean => typeof s?.line === "string" && s.line !== "open";

/** Whether the line to the hub is down now: a command sent would wait for it, for as long as it takes. */
export const hubOffline = (): boolean => typeof status === "function" && lineIsDown(untrack(status));

/** `p`'s value if it comes within `ms`, else null: `p` goes on, and whoever owns it hears how it ends. */
export async function within<T>(p: Promise<T>, ms: number): Promise<{ v: T } | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((r) => (timer = setTimeout(() => r(null), ms)));
  try {
    return await Promise.race([p.then((v) => ({ v })), late]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * A call that means something only while the member watches it: refused with "" at once while the line is down, with
 * nothing sent (a command left in the outbox would reach the hub long after), and after `ms` with no answer. `late` hears
 * the answer that comes after that.
 */
async function callLive<T>(name: string, args: Record<string, unknown>, ms: number, late?: (a: Answer<T>) => void): Promise<Answer<T>> {
  if (hubOffline()) return { ok: false, reason: "" };
  const answer = call<T>(name, args);
  const a = await within(answer, ms);
  if (a) return a.v;
  if (late) void answer.then(late);
  return { ok: false, reason: "" };
}

/** A read of the hub's, as an answer. */
async function ask<T>(name: string, args: Record<string, unknown>): Promise<Answer<T>> {
  try {
    return { ok: true, output: await read<T>(name, args) };
  } catch (e) {
    return { ok: false, reason: e instanceof Error ? e.message : "" };
  }
}

// ------------------------------------------------------------------ the catalog

interface CatalogAnswer {
  manifests: RawManifest[];
  plugins: PluginRow[];
  /** The answer carries a `plugins` list at all: a hub that has none says nothing of the member's own plugins. */
  listsPlugins: boolean;
  /** By machine id, as `integration.catalog` answers it (Track 1, waves/active #13134). */
  capabilities: Record<string, NodeCapabilities>;
  /**
   * Each connected built-in's pinned install on its machines (`pinned_installs`): undefined where the hub says nothing
   * of it (its reconciler off, or a hub from before), never read as "none installed".
   */
  pinnedInstalls?: PinnedInstall[];
}

/** Where a connected built-in's pinned install stands on one machine, as the hub's reconciler says. */
export type PinState = "current" | "installing" | "retrying" | "held" | "away" | "pending";
const PIN_STATES: readonly PinState[] = ["current", "installing", "retrying", "held", "away", "pending"];

/**
 * One row of `integration.catalog`'s `pinned_installs` (itm_01MA86QCQHGGAMRJPJGMTV9AY8): a machine, the plugin folder
 * and the built-ins that share it, the version this hub pins, what the machine said it installed, and where it stands.
 * `held` is one Pill stopped trying (its machine answered it failed again and again): Settings' own install is the way on.
 */
export interface PinnedInstall {
  node: string;
  integrationIds: string[];
  pluginId: string;
  pinnedVersion: string;
  installedVersion?: string;
  state: PinState;
  failures: number;
  retryInSecs?: number;
}

/** Reads `pinned_installs`: undefined where the answer carries none; rows without a machine, folder or pin are dropped. */
export function readPinnedInstalls(raw: unknown): PinnedInstall[] | undefined {
  if (!Array.isArray(raw)) return undefined;
  const rows: PinnedInstall[] = [];
  for (const item of raw) {
    const r = obj(item);
    const node = str(r.node);
    const pluginId = str(r.plugin_id);
    const pinnedVersion = str(r.pinned_version);
    if (!node || !pluginId || !pinnedVersion) continue;
    const state = PIN_STATES.find((s) => s === r.state) ?? "pending";
    rows.push({
      node,
      integrationIds: arr(r.integration_ids).map(str).filter(Boolean),
      pluginId,
      pinnedVersion,
      ...(str(r.installed_version) ? { installedVersion: str(r.installed_version) } : {}),
      state,
      failures: typeof r.failures === "number" && r.failures >= 0 ? r.failures : 0,
      ...(typeof r.retry_in_secs === "number" && r.retry_in_secs >= 0 ? { retryInSecs: r.retry_in_secs } : {}),
    });
  }
  return rows;
}

/**
 * One entry of `integration.catalog`'s `entries[]` (Track 1's locked wire, #13134): its catalog `id`, its
 * `manifest_id`, the names (`name`, `display_name`), `summary_line`, the shelf, the full manifest `auth`, `runtime`
 * (`mode`, `command`, `proxy_allowed`, `tiers`, `os_support`, `local_host_only`) and the rest.
 */
export interface CatalogEntryWire {
  id: string;
  manifest_id?: string;
  name: string;
  display_name?: string | null;
  summary_line?: string;
  category?: string;
  subcategory?: string | null;
  aliases?: string[];
  tags?: string[];
  about?: string | null;
  instead?: { id: string; says: string } | null;
  auth?: RawManifest["auth"] & { kind?: string };
  install?: unknown;
  runtime?: { mode?: string; command?: string; proxy_allowed?: boolean; tiers?: Level[]; os_support?: string[]; local_host_only?: boolean; unconfined?: boolean; per_machine?: boolean; execution_locality?: string; remote_mcp_url?: string; offline?: boolean };
  profiles?: RawManifest["profiles"];
  triggers?: RawManifest["triggers"];
  quick_examples?: string[];
  /** The vendor's own server's address (`runtime.remote_mcp_url`), where it runs one; else null, as where it runs several. */
  official_remote_mcp?: string | null;
  is_builtin?: boolean;
  program?: string | null;
  tier?: string;
  license?: string | null;
  upstream_repo?: string | null;
  icon?: string | null;
  setup_url?: string | null;
  setup_label?: string | null;
  setup_note?: string | null;
  setup_steps?: Array<{ text: string; copy?: string; url?: string }> | null;
  /**
   * Its agents may attach servers they make as Agent-Managed sandboxes, said by a hub that says it (any of these). The
   * hub's `integration.catalog` gives the manifest's whole hint (`{ supported: true, transports: [...] }`) or `null`; a
   * bare `true` is read too.
   */
  agent_managed_node?: boolean | { supported?: boolean | null } | null;
  agent_managed_node_supported?: boolean | null;
  agent_hints?: { agent_managed_node?: { supported?: boolean | null } | null } | null;
}

/**
 * Whether a hub's entry says its agents may attach servers as Agent-Managed sandboxes. Left out (never `false`) where
 * it says nothing, so the bundled roster's word stands (`mergeManifests`).
 */
export const agentManagedOfEntry = (e: CatalogEntryWire): true | undefined => {
  const hint = e.agent_managed_node;
  const said = hint === true || (typeof hint === "object" && hint !== null && hint.supported === true);
  return said || e.agent_managed_node_supported === true || e.agent_hints?.agent_managed_node?.supported === true ? true : undefined;
};

/** What a machine can do for integrations, as the catalog says it. */
export interface NodeCapabilities {
  sandboxes_integrations: boolean;
  /**
   * It holds a call from elsewhere of a tool that reaches no network (`runtime.offline`): Windows before its
   * administrator setup holds no other. A hub from before says nothing of it: `sandboxes_integrations`' word then.
   */
  sandboxes_offline_integrations?: boolean;
  profiles_v2: boolean;
  /** It reads the member's own plugin files for the hub (`integration_custom_plugins`). */
  custom_plugins: boolean;
  /** It holds Pill's own Telegram app (`integration_telegram_default_app`), as every official build does: without it nobody can sign in to Telegram there. */
  telegram_default_app: boolean;
  /** It can run Telegram's own sign-in (`integration_telegram_auth`): false only where the hub says so, a Pill from before it. */
  telegram_auth: boolean;
  /** It looks for a sign-in already on it, and uses one (`integration_local_signin_adopt`): asked of no other. */
  local_signin_adopt: boolean;
  os: string;
  online: boolean;
}

const opt = <T,>(v: T | null | undefined): T | undefined => (v === null ? undefined : v);

/** An entry's `install`, by its strategy alone. Left out where it says none, so the bundled roster's word stands. */
const installOf = (install: unknown): RawManifest["install"] => {
  const strategy = install && typeof install === "object" ? (install as { strategy?: unknown }).strategy : undefined;
  return typeof strategy === "string" && strategy ? { strategy } : undefined;
};

/** A catalog entry as the manifest the screens read (`toEntry`): the wire's names put where a manifest has them. */
export function manifestOfEntry(e: CatalogEntryWire): RawManifest | null {
  if (!e || typeof e.id !== "string" || typeof e.name !== "string") return null;
  const rt = e.runtime ?? {};
  const auth = e.auth ? { ...e.auth, flow: e.auth.flow ?? e.auth.kind } : undefined;
  if (auth) delete (auth as { kind?: string }).kind;
  // Track 1 says the vendor's server by its address; an older hub said only that there is one.
  const remoteUrl = rt.remote_mcp_url ?? (typeof e.official_remote_mcp === "string" && e.official_remote_mcp ? e.official_remote_mcp : undefined);
  const remote = !!remoteUrl || (e.official_remote_mcp as unknown) === true;
  return {
    id: e.manifest_id || e.id,
    folder: e.id,
    name: e.name,
    display_name: opt(e.display_name),
    summary: e.summary_line,
    about: opt(e.about),
    instead: opt(e.instead),
    aliases: e.aliases,
    tags: e.tags,
    category: e.category,
    subcategory: opt(e.subcategory),
    tier: remote ? "official_remote_mcp" : e.is_builtin === false ? "custom" : e.tier,
    license: opt(e.license),
    upstream_repo: opt(e.upstream_repo),
    binary_name: opt(e.program),
    setup_note: opt(e.setup_note),
    setup_url: opt(e.setup_url),
    setup_label: opt(e.setup_label),
    setup_steps: opt(e.setup_steps),
    runtime: {
      mode: rt.mode,
      command: rt.command,
      remote_mcp_url: remoteUrl,
      os_support: rt.os_support,
      execution_locality: rt.local_host_only ? "local_host_only" : rt.execution_locality,
      unconfined: rt.unconfined,
      capability_tiers: rt.tiers,
      per_machine: rt.per_machine,
      proxy_allowed: rt.proxy_allowed,
      ...(rt.offline === true ? { offline: true } : {}),
    },
    install: installOf(e.install),
    triggers: e.triggers,
    auth,
    profiles: e.profiles,
    plugin: e.is_builtin === false,
    agent_managed_node: agentManagedOfEntry(e),
  };
}

/** Reads `integration.catalog`'s answer: `{ entries, node_capabilities }` (older shapes are read too). */
export function readCatalogAnswer(raw: unknown): CatalogAnswer {
  const o = obj(raw);
  const list = arr(o.entries ?? o.integrations ?? o.manifests ?? (Array.isArray(raw) ? raw : []));
  const manifests: RawManifest[] = [];
  const plugins: PluginRow[] = [];
  for (const item of list) {
    const r = obj(item);
    const m = "manifest_id" in r || "summary_line" in r || "is_builtin" in r ? manifestOfEntry(r as unknown as CatalogEntryWire) : (obj(r.manifest ?? r) as unknown as RawManifest);
    if (!m || typeof m.id !== "string" || typeof m.name !== "string") continue;
    manifests.push(m);
  }
  for (const p of arr(o.plugins)) {
    const r = obj(p);
    if (!str(r.id) || !str(r.name)) continue;
    plugins.push({
      id: str(r.id),
      name: str(r.name),
      line: str(r.line ?? r.summary ?? r.summary_line),
      cat: str(r.cat ?? r.category) || undefined,
      group: str(r.group ?? r.subcategory) || undefined,
      aliases: arr(r.aliases).map(str).filter(Boolean),
      type: str(r.type) === "mcp" ? "mcp" : "cli",
      program: str(r.program ?? r.binary_name) || undefined,
      file: str(r.file) || undefined,
      node: str(r.node ?? r.node_id) || undefined,
      state: str(r.state) === "ok" ? "ok" : str(r.state) === "error" ? "error" : "test",
      ...(str(r.error) ? { error: str(r.error) } : {}),
      ...(str(r.written_by) ? { written_by: str(r.written_by) } : {}),
      ...(str(r.from) ? { from: str(r.from) } : {}),
      ...(str(r.level ?? r.capability_tier) ? { level: str(r.level ?? r.capability_tier) } : {}),
      ...(Array.isArray(r.levels) ? { levels: LEVELS.filter((l) => arr(r.levels).includes(l)) } : {}),
      ...(str(r.manifest_sha256) ? { manifest_sha256: str(r.manifest_sha256) } : {}),
      ...(readRuns(r.execution) ? { runs: readRuns(r.execution) } : {}),
      ...(typeof r.icon_svg === "string" && r.icon_svg.trim() ? { iconSvg: r.icon_svg } : {}),
    });
  }
  const capabilities: CatalogAnswer["capabilities"] = {};
  for (const [node, caps] of Object.entries(obj(o.node_capabilities))) {
    const c = obj(caps);
    capabilities[node] = { sandboxes_integrations: c.sandboxes_integrations === true, sandboxes_offline_integrations: (c.sandboxes_offline_integrations ?? c.sandboxes_integrations) === true, profiles_v2: c.profiles_v2 === true, custom_plugins: c.custom_plugins === true, telegram_default_app: c.telegram_default_app === true, telegram_auth: c.telegram_auth !== false, local_signin_adopt: c.local_signin_adopt === true, os: str(c.os), online: c.online === true };
  }
  const pinnedInstalls = readPinnedInstalls(o.pinned_installs);
  return { manifests, plugins, capabilities, listsPlugins: Array.isArray(o.plugins), ...(pinnedInstalls ? { pinnedInstalls } : {}) };
}

/** What a plugin runs, as the hub says it (`PluginExecution`), or undefined where it says nothing of it. */
export function readRuns(raw: unknown): PluginRuns | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return undefined;
  const o = obj(raw);
  const words = (v: unknown) => arr(v).map(str).filter(Boolean);
  const i = o.install && typeof o.install === "object" ? obj(o.install) : null;
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(obj(o.env_overrides))) if (k) env[k] = str(v);
  const ways: Record<string, Record<string, string>> = {};
  for (const [way, set] of Object.entries(obj(o.provider_env_overrides))) {
    const own = Object.entries(obj(set)).filter(([k]) => k);
    if (way && own.length) ways[way] = Object.fromEntries(own.map(([k, v]) => [k, str(v)]));
  }
  return {
    mode: str(o.mode) || "cli",
    ...(str(o.command) ? { command: str(o.command) } : {}),
    args: words(o.args),
    ...(str(o.remote_mcp_url) ? { remote_mcp_url: str(o.remote_mcp_url) } : {}),
    ...(words(o.remote_mcp_servers).length ? { remote_mcp_servers: words(o.remote_mcp_servers) } : {}),
    ...(setupValues(o.remote_mcp_values).length ? { remote_mcp_values: setupValues(o.remote_mcp_values) } : {}),
    env_overrides: env,
    ...(Object.keys(ways).length ? { provider_env_overrides: ways } : {}),
    // On unless the hub says no outright: every plugin is reachable from elsewhere by default (the owner's off is on
    // its connection).
    proxy_allowed: o.proxy_allowed !== false,
    local_host_only: o.local_host_only === true,
    ...(o.macos_node_only === true ? { macos_node_only: true } : {}),
    ...(words(o.files).length ? { files: words(o.files) } : {}),
    ...(words(o.os_permissions).length ? { os_permissions: words(o.os_permissions) } : {}),
    ...(o.unconfined === true ? { unconfined: true } : {}),
    network_hosts: words(o.network_hosts),
    ...(Array.isArray(o.egress_ports) ? { egress_ports: o.egress_ports.map(obj).flatMap(readEgressPort) } : {}),
    ...(Array.isArray(o.exec_helpers) ? { exec_helpers: words(o.exec_helpers) } : {}),
    ...(o.offline === true ? { offline: true } : {}),
    ...(i && str(i.strategy)
      ? {
          install: {
            strategy: str(i.strategy),
            ...(str(i.version) ? { version: str(i.version) } : {}),
            ...(str(i.package) ? { package: str(i.package) } : {}),
            downloads: arr(i.downloads)
              .map(obj)
              .filter((d) => str(d.url))
              .map((d) => ({ platform: str(d.platform), url: str(d.url), ...(str(d.sha256) ? { sha256: str(d.sha256) } : {}) })),
            constraints: words(i.constraints),
            ...(str(i.python) ? { python: str(i.python) } : {}),
          },
        }
      : {}),
    triggers: arr(o.triggers)
      .map(obj)
      .filter((t) => str(t.id))
      .map((t) => ({ id: str(t.id), name: str(t.name) || str(t.id), kind: str(t.kind), args: words(t.args), ...(typeof t.every_secs === "number" ? { every_secs: t.every_secs } : {}) })),
    setup: arr(o.setup)
      .map(obj)
      .filter((x) => str(x.step))
      .map((x) => ({ step: str(x.step), ...(str(x.provider) ? { provider: str(x.provider) } : {}), args: words(x.args), ...(str(x.mcp_tool) ? { mcp_tool: str(x.mcp_tool) } : {}) })),
    seed_files: words(o.seed_files),
    extra_envs: words(o.extra_envs),
    secret_envs: words(o.secret_envs),
    ...(Array.isArray(o.sign_ins) ? { sign_ins: o.sign_ins.map(obj).map(readSignIn) } : {}),
  };
}

/** One declared port, as the hub says it (`PluginEgressPort`); none where it names neither a port nor a field, or not how it is held. */
function readEgressPort(p: Record<string, unknown>): PluginEgressPort[] {
  const isPort = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 1 && (v as number) <= 65535;
  // Words alone: a number or an object in their place is malformed, never made one.
  const security = typeof p.security === "string" ? p.security : "";
  const field = typeof p.port_field === "string" ? p.port_field : "";
  if (!security) return [];
  if (isPort(p.port)) return [{ port: p.port, default_ports: [], security }];
  return field ? [{ port_field: field, default_ports: arr(p.default_ports).filter(isPort), security }] : [];
}

/** What a manifest gives the setup fields an address names, as the hub says it (`PluginSetupValue`): one with no name or no value is none. */
const setupValues = (raw: unknown): PluginSetupValue[] =>
  arr(raw)
    .map(obj)
    .map((x) => ({ name: str(x.name), chosen: x.chosen === true, values: arr(x.values).map(str).filter(Boolean) }))
    .filter((x) => x.name && x.values.length > 0);

/** One browser sign-in's settings, as the hub says them (`PluginSignIn`). */
function readSignIn(s: Record<string, unknown>): PluginSignIn {
  const words = (v: unknown) => arr(v).map(str).filter(Boolean);
  const text = <K extends string>(k: K) => (str(s[k]) ? ({ [k]: str(s[k]) } as Record<K, string>) : {});
  return {
    ...text("provider"),
    hosted: s.hosted === true,
    ...text("authorize_url"),
    ...text("device_url"),
    ...text("token_url"),
    ...text("revoke_url"),
    setup_values: setupValues(s.setup_values),
    extra_params: Object.fromEntries(Object.entries(obj(s.extra_params)).filter(([k]) => k).map(([k, v]) => [k, str(v)])),
    scopes: arr(s.scopes)
      .map(obj)
      .map((x) => ({ ...(str(x.level) ? { level: str(x.level) } : {}), scopes: words(x.scopes) })),
    ...text("registration"),
    ...text("client_id"),
    ...text("cimd_url"),
    ...text("redirect_uri"),
    ...text("token_endpoint_auth_method"),
    ...text("read_only_enforcement"),
    require_granted_scope: s.require_granted_scope === true,
    token_audiences: words(s.token_audiences),
    ...(words(s.sign_in_hosts).length ? { sign_in_hosts: words(s.sign_in_hosts) } : {}),
  };
}

/** An object's own values that are said: `undefined` and `null` left out, so they never cover a value said elsewhere. */
const said = <T extends object>(o: T | undefined): Partial<T> => Object.fromEntries(Object.entries(o ?? {}).filter(([, v]) => v !== undefined && v !== null)) as Partial<T>;

/** A manifest's catalog slug: its folder, or its id without `dev.pill.`. */
const slugOf = (m: RawManifest): string => m.folder || m.id.replace(/^dev\.pill\./, "");

/**
 * The hub's manifests laid over the bundled roster's, each over the one of the same catalog id: what the hub says
 * wins, and what it leaves out (`per_machine` and the vendor's server under `runtime`, a vault's
 * `session_env`) is kept from the roster. A manifest only the hub has is taken as it is. Its ways in are the hub's to
 * say: one whose entry signs in one way (an older hub, or one that does not offer the others) takes no other's id, so
 * the roster's choice of ways is never laid under it. Where the two sign in by different
 * flows (a hub from before Google Cloud signed in with a Google account still asks for its key), the hub's `auth` is
 * taken whole: nothing of the roster's flow is that hub's to run. A way's `permissions` (what each level lets agents do, in
 * words) a hub from before them leaves out are the roster's, for the way of the same id. `profiles.account_fields` is the
 * hub's where it says it (it refuses by that very list), else the roster's: a hub from before never says it. `setup_label` names
 * the page `setup_url` opens, so the roster's is kept only where the hub's page is the same one. Whether the hub signs a
 * program in itself (`hub_signin`, and the address it comes back to) is told by the hub's own `oauth` where it says one: a
 * hub from before WHOOP was signed in so runs the program's own sign-in, which the roster's word never stands in for.
 */
export function mergeManifests(bundled: readonly RawManifest[], hub: readonly RawManifest[]): RawManifest[] {
  const base = new Map(bundled.map((m) => [slugOf(m), m]));
  return hub.map((h) => {
    const b = base.get(slugOf(h));
    if (!b) return h;
    const { providers: _p, providers_label: _l, legacy_provider: _v, ...oneWay } = b.auth ?? {};
    const apart = !!h.auth?.flow && !!b.auth?.flow && h.auth.flow !== b.auth.flow;
    const { hub_signin: _h, oauth_redirect: _r, oauth_fallback: _f, ...unsaid } = oneWay;
    const under = apart ? {} : h.auth?.flow && !h.auth.providers?.length ? (h.auth.oauth ? unsaid : oneWay) : b.auth;
    const auth = h.auth || b.auth ? { ...said(under), ...said(h.auth) } : undefined;
    if (auth && !apart && b.auth?.vault && h.auth?.vault) auth.vault = { ...said(b.auth.vault), ...said(h.auth.vault) };
    const words = new Map((b.auth?.providers ?? []).map((w) => [w.id, w.permissions]));
    if (auth?.providers) auth.providers = auth.providers.map((w) => (w.permissions || !words.get(w.id) ? w : { ...w, permissions: words.get(w.id) }));
    const account = h.profiles?.account_fields ?? b.profiles?.account_fields;
    const runtime = { ...said(b.runtime), ...said(h.runtime) };
    // A service of several hosted servers (Google Workspace's nine) names no one address in its manifest; an older hub
    // gives its first server's (Gmail's), which is not where the service runs.
    if (b.tier === "official_remote_mcp" && !b.runtime?.remote_mcp_url) delete runtime.remote_mcp_url;
    const { setup_label: named, ...rest } = b;
    const label = h.setup_label ?? (h.setup_url && h.setup_url !== b.setup_url ? undefined : named);
    return { ...said(rest), ...said(h), ...(label ? { setup_label: label } : {}), runtime, ...(auth ? { auth } : {}), ...(account ? { profiles: { ...(h.profiles ?? b.profiles), account_fields: account } } : {}) } as RawManifest;
  });
}

/**
 * A manifest with the one way in it had before Telegram's sign-in in the app (`auth.legacy_provider`, a pasted session
 * string), written as one way is: no choice, and so no way's id sent, which an older hub refuses. Any other manifest is
 * left as it is.
 */
export function beforeInAppLogin(m: RawManifest): RawManifest {
  const { providers, providers_label: _l, legacy_provider: old, ...shared } = m.auth ?? {};
  const way = providers?.some((w) => w.telegram_auth) ? providers.find((w) => w.id === old) : undefined;
  if (!way) return m;
  const { id: _i, name: _n, note: _o, ...own } = way;
  return { ...m, auth: { ...shared, ...own } } as RawManifest;
}

/** Whether a manifest is drawn with fewer ways in than it has until a hub says it offers them (`beforeInAppLogin`). */
export const waitsForCatalog = (m: RawManifest): boolean => beforeInAppLogin(m) !== m;

/**
 * Whether the bundled entry of `id` (its slug, or `dev.pill.<slug>`) may lack ways in the hub's catalog has: its sign-in
 * waits for that catalog. False for any other, whose bundled ways are whole, and for one that is not bundled.
 */
export function catalogWaits(id: string): boolean {
  const m = BUNDLED_MANIFESTS.find((b) => slugOf(b) === id.replace(/^dev\.pill\./, ""));
  return !!m && waitsForCatalog(m);
}

/**
 * Whether the bundled entry of `id` signs in as only a hub that says `integration_connected_redirect` can (WHOOP: signed in
 * by the hub, back to an address of its own), and this one has not said it: until its catalog says how it signs in there,
 * a sign-in waits, a profile's signed in again too.
 */
export function waitsForHubsWay(id: string): boolean {
  const m = BUNDLED_MANIFESTS.find((b) => slugOf(b) === id.replace(/^dev\.pill\./, ""));
  return !!m?.auth?.hub_signin && !!m.auth.oauth_fallback && !hubConnectsRedirects();
}

/**
 * The catalog of `hub`'s manifests over the bundled ones (none: the bundled alone), as a hub that offers Telegram's
 * sign-in in the app, or does not, is drawn; and one that takes pasted sign-in codes, or does not: there an integration
 * with no other way in is left out (`withoutCodeWays`). `offers`: whether it offers a product feature; a built-in staged
 * by one it does not is left out (`withoutStaged`), whatever its answer or the bundled roster holds.
 */
export function catalogOf(bundled: readonly RawManifest[], hub: readonly RawManifest[] | null, inAppLogin: boolean, codes: boolean, offers: (feature: ProductFeatureId) => boolean): Entry[] {
  const drawn = (list: readonly RawManifest[]) => {
    const ways = inAppLogin ? list : list.map(beforeInAppLogin);
    return codes ? ways : ways.flatMap((m) => withoutCodeWays(m) ?? []);
  };
  const all = hub?.length ? buildCatalog(drawn(bundled), drawn(mergeManifests(bundled, hub))) : buildCatalog(drawn(bundled));
  return withoutStaged(all, offers);
}

/** Each machine the workspace's health names, and whether it is up now. */
const nodesUp = (health: Row | null | undefined): Array<[string, boolean]> =>
  arr(health?.places)
    .map(obj)
    .filter((p) => p.kind === "node" && str(p.id))
    .map((p): [string, boolean] => [str(p.id), p.up === true]);

/** What `integration.catalog` is asked for, and says it answered, when it answers each machine's word alone. */
const ONLY_CAPS = "node_capabilities";
/**
 * What this app draws that one from before does not, said with each whole read (the hub's `CATALOG_DRAWS_TELEGRAM_AUTH`,
 * `CATALOG_DRAWS_CONNECTED_REDIRECT`): a hub that offers Telegram's sign-in in the app gives an app that does not say it
 * the one way in it knows, and one that sends a client the member made back by how the screen is connected gives it the
 * one address it shows.
 */
const DRAWS = ["telegram_auth", "connected_redirect"];

/**
 * Whether a catalog answer is the whole catalog: the hub says `only` where it answered part of it. A hub from before
 * says no `only` (it reads the argument as nothing) and always answers in full.
 */
const wholeCatalog = (raw: unknown): boolean => Array.isArray(raw) || obj(raw).only !== ONLY_CAPS;

/**
 * How many times on one line a machine may be asked about again: after a read that failed, and after an answer that
 * calls a machine offline while the workspace's health says it is up (never a storm). Per line, never per stretch of
 * time (r3): an answer is what a recheck is made of, so a budget given back by answers or by quiet would let the hub's
 * same word open the loop again; only a new line changes what the hub knows of each machine. The same bound holds a
 * whole read owed after one failed, asked again by a screen's `load()`; that count alone is also given back once a
 * whole answer is shown, since nothing is owed then and only a read that fails again can owe one.
 */
const RETRIES = 3;

/**
 * The catalog, read once it is first wanted and read again whenever what it says of the machines may have changed: the
 * hub's line opens again (a hub restart, a reconnect), or a machine comes back up. Once the whole catalog is shown,
 * those ask for each machine's word alone (`only: "node_capabilities"`), never every manifest and plugin again; a hub
 * from before answers in full, and that is taken as a whole answer. A whole read sent is owed until a whole answer at
 * least as new is shown: one that failed, or was lost with the line, makes the next read whole again, a line's or a
 * machine's included, and the next `load()` asks for it. A read that fails is never kept as an answer: the next
 * `load()` asks again (up to `RETRIES` times until a whole answer or a new line), a new line asks again, and a
 * machine's own read that fails lets it be asked about again on the next health beat; so does an answer that calls a
 * machine offline while the health says it is up (its hello not in yet when the hub answered): both together up to
 * `RETRIES` times a line. One read is out at a time; another asked for meanwhile is one more read when it ends, in
 * full where any of those asked in full (never a storm, never a lost turn). A new line asks again at once, past the
 * read still out on the old one, and only an answer newer than the one shown replaces it: the whole catalog and each
 * machine's word each kept by their own newest.
 */
const catalogState = shared(() => {
  const [answer, setAnswer] = createSignal<CatalogAnswer | null>(null);
  /** A whole answer has been shown: from then on what is drawn is a hub's own word, never the bundled roster alone. */
  const [whole, setWhole] = createSignal(false, { ownedWrite: true });
  /** The newest whole read failed: said only until a whole answer is shown, and not while another is out. */
  const [fullFailed, setFullFailed] = createSignal(false, { ownedWrite: true });
  /** Some screen has asked for the catalog: only then does a line or a machine coming back read it again. */
  let wanted = false;
  let inFlight = false;
  /** Asked for again while a read was out: one more read when it ends, in full where any of those asked in full. */
  let pending: "" | "caps" | "full" = "";
  /** The last read sent; the newest whose manifests and plugins are shown, and the newest whose word on each machine is. */
  let seq = 0;
  let shownFull = 0;
  let shownCaps = 0;
  /** The last whole read sent: owed until a whole answer at least as new is shown. */
  let fullSent = 0;
  /** Each machine up whose word was asked for on this line (by the line's number): once a line, then `RETRIES` rechecks. */
  const askedOnLine = new Map<string, number>();
  /**
   * Machines asked about again on this line (up to `RETRIES`): after the latest read failed, or after an answer called
   * one offline that the health says is up. Counted until the next line alone, so an answer never opens a loop.
   */
  let retried = 0;
  /**
   * Whole reads owed (one failed or was lost) asked again by a screen's `load()` (r2): up to `RETRIES` until a whole
   * answer is shown or a new line opens, so a screen drawn again on every health beat never polls once a beat.
   */
  let owedLoads = 0;
  const fetchNow = (fresh = false, capsOnly = false): void => {
    // A machine's word alone once the whole catalog is shown and no whole read is owed or waiting; else in full.
    const full = !capsOnly || !shownFull || shownFull < fullSent || pending === "full";
    // Queued, only the asker's own wish is kept (r1): whether a whole read is still owed, or nothing whole shown yet, is
    // asked again as it goes, so a machine's read waiting behind a whole read that then lands stays a machine's read.
    if (inFlight && !fresh) return void (pending = !capsOnly || pending === "full" ? "full" : "caps");
    inFlight = true;
    pending = "";
    const mine = ++seq;
    if (full) {
      fullSent = mine;
      setFullFailed(false);
    }
    // The latest read failed: what it was sent to learn is not known, so each machine may be asked about again.
    const failedRead = (): void => {
      // One passed by a newer whole read says nothing of that one.
      if (full && mine === fullSent) setFullFailed(true);
      if (mine !== seq || retried >= RETRIES) return;
      retried++;
      askedOnLine.clear();
    };
    void ask<unknown>("integration.catalog", full ? { draws: DRAWS } : { only: ONLY_CAPS }).then((a) => {
      try {
        if (!a.ok) return failedRead();
        const got = readCatalogAnswer(a.output);
        const newerFull = (full || wholeCatalog(a.output)) && mine > shownFull;
        const newerCaps = mine > shownCaps;
        if (!newerFull && !newerCaps) return;
        const prev = answer();
        if (newerFull) {
          shownFull = mine;
          owedLoads = 0;
        }
        if (newerCaps) shownCaps = mine;
        const base = newerFull || !prev ? got : prev;
        // Each machine's word and its pinned installs move together: both are said again on a machine's read.
        const next: CatalogAnswer = { ...base, capabilities: newerCaps ? got.capabilities : (prev?.capabilities ?? got.capabilities) };
        const pins = newerCaps ? got.pinnedInstalls : (prev?.pinnedInstalls ?? got.pinnedInstalls);
        if (pins) next.pinnedInstalls = pins;
        else delete next.pinnedInstalls;
        setAnswer(next);
        if (newerFull) setWhole(true);
      } catch {
        // An answer that cannot be read is no answer: never kept, as a read that failed.
        failedRead();
      } finally {
        // A read passed by a newer one leaves the bookkeeping to that one; nothing thrown above ever keeps a read out.
        if (mine === seq) {
          inFlight = false;
          const next = pending;
          if (next) fetchNow(false, next === "caps");
        }
      }
    });
  };
  const load = (): void => {
    wanted = true;
    // Shown, and no whole read owed (one lost with the line, or refused): nothing to ask.
    if (inFlight || (shownFull && shownFull >= fullSent)) return;
    // The first read always goes; one owed after a failure, up to `RETRIES` times until a whole answer or a new line.
    if (fullSent) {
      if (owedLoads >= RETRIES) return;
      owedLoads++;
    }
    fetchNow();
  };
  const reload = (): void => {
    wanted = true;
    fetchNow();
  };
  /**
   * A member's "Try again". Before a whole answer is shown it goes past a read still out: one the hub never answers has
   * no end of its own, and a read queued behind it would never be sent. Whichever answers first is shown.
   */
  const retry = (): void => {
    wanted = true;
    fetchNow(!shownFull);
  };

  // Read again, with no screen asking, once some screen has: when the hub's line opens again (what it said of each
  // machine may be gone: the hub keeps it per live line), and once when a machine comes up. A machine up all along that
  // the catalog says nothing of, or calls offline, is asked about once per line plus up to `RETRIES` rechecks (after a
  // read that failed, or an answer still calling it offline), never again and again while the hub still says the same.
  // One effect for both, so a new line and a machine back on it are one read, never two.
  const health = useHealth();
  let lastLine: number | undefined;
  const wasUp = new Map<string, boolean>();
  // An answer that calls a machine up in the health offline (asked before its hello was in) lets it be asked about once
  // more on a later beat: never on the answer's own turn, once per answer, up to `RETRIES` times a line.
  let lastCaps: Record<string, NodeCapabilities> | undefined;
  let recheckedFor: Record<string, NodeCapabilities> | undefined;
  createEffect(
    () => ({ line: link(), nodes: nodesUp(health()), caps: answer()?.capabilities }),
    ({ line, nodes, caps }) => {
      const newLine = lastLine !== undefined && line !== lastLine;
      lastLine = line;
      if (newLine) {
        retried = 0;
        owedLoads = 0;
      }
      const sameAnswer = caps === lastCaps;
      lastCaps = caps;
      let again = false;
      let recheck = false;
      for (const [id, up] of nodes) {
        const before = wasUp.get(id);
        wasUp.set(id, up);
        if (!up) continue;
        const stale = !!caps && caps[id]?.online !== true;
        if (before === false || (stale && askedOnLine.get(id) !== line)) again = true;
        else if (stale && sameAnswer && recheckedFor !== caps && retried < RETRIES) recheck = true;
      }
      if (!wanted || (!newLine && !again && !recheck)) return;
      if (recheck && !again && !newLine) {
        retried++;
        recheckedFor = caps;
      }
      for (const [id, up] of nodes) if (up) askedOnLine.set(id, line);
      fetchNow(newLine, true);
    },
  );

  // The hub's word on each line: until it has said so, and its catalog has come, Telegram is drawn as it was before.
  const inAppLogin = createMemo(() => hasFeature("telegram_in_app_login"));
  /** Whether it takes pasted sign-in codes: until it has said so, what signs in no other way is not listed. */
  const takesCodes = createMemo(() => hubTakesSignInCodes());
  /** The features it offers staged built-ins by (`STAGED_BUILT_INS`), in one string: until it has said one, none staged by it is listed. */
  const stagedOffered = createMemo(() => STAGED_FEATURES.filter((feature) => hasFeature(feature)).join(" "));
  // Built again only when the manifests change, or one of these words: a machine's word alone leaves the catalog as it is.
  let last: { from: RawManifest[] | null; login: boolean; codes: boolean; staged: string; entries: Entry[] } | null = null;
  const list = () => {
    const m = answer()?.manifests ?? null;
    const login = !!m?.length && inAppLogin();
    const codes = takesCodes();
    const staged = stagedOffered();
    if (!last || last.from !== m || last.login !== login || last.codes !== codes || last.staged !== staged) last = { from: m, login, codes, staged, entries: catalogOf(BUNDLED_MANIFESTS, m, login, codes, (feature) => staged.split(" ").includes(feature)) };
    return last.entries;
  };
  const entries: CatalogList = Object.assign(list, { loaded: whole, failed: () => fullFailed() && !whole(), reload: retry });
  return { entries, answer, load, reload };
});

/**
 * The catalog's entries, and how its reading stands. `loaded`: a hub's whole answer is shown (never a machine's word
 * alone), so what an entry lacks the hub lacks; before then the list is the bundled one, which says less than a hub may.
 * `failed`: nothing whole is shown and the newest whole read failed; false again as another goes out. `reload`: reads
 * the whole catalog again.
 */
export type CatalogList = (() => Entry[]) & { loaded: () => boolean; failed: () => boolean; reload: () => void };

/** The catalog, in the roster's order, the held-back entries left out. The hub's answer replaces the bundled one. */
export function useCatalog(): CatalogList {
  const c = catalogState();
  c.load();
  return c.entries;
}

/**
 * The ids of every integration the app or the hub ships, offered or not, and of the member's own plugins, whatever tier
 * their connection was kept with (`removedOf`); undefined until the hub has said.
 */
export function useShipped(): () => ReadonlySet<string> | undefined {
  const c = catalogState();
  c.load();
  return () => {
    const a = c.answer();
    return a?.manifests.length ? shippedIds(BUNDLED_MANIFESTS, a.manifests, a.plugins) : undefined;
  };
}

/** The member's own plugins, as the hub lists them (empty until it does). */
export function usePlugins(): () => PluginRow[] {
  const c = catalogState();
  c.load();
  return () => c.answer()?.plugins ?? [];
}

/** What `integration.catalog` is asked for, and says it answered, when it answers the member's own plugins alone. */
const ONLY_PLUGINS = "plugins";

/**
 * The member's own plugins read alone, for what draws no built-in (an action line's icon): one read for any number of
 * them, and again on each new line (one still out may never be answered, and a plugin may have been added elsewhere
 * meanwhile), the last answer shown until then. Nothing once the catalog is shown: it says them too, and newer. Another
 * hub's are none of this one's: forgotten on a switch, and read on its line. A hub from before answers in full, and its
 * plugins are read from that.
 */
const pluginsState = shared(() => {
  const [alone, setAlone] = createSignal<PluginRow[] | null>(null, { ownedWrite: true });
  let wanted = false;
  let inFlight = false;
  // The newest read's number: what an older one answers, or one of another hub, is dropped.
  let seq = 0;
  const fetchNow = (): void => {
    inFlight = true;
    const mine = ++seq;
    void ask<unknown>("integration.catalog", { only: ONLY_PLUGINS }).then((a) => {
      if (mine !== seq) return;
      inFlight = false;
      if (a.ok) setAlone(readCatalogAnswer(a.output).plugins);
    });
  };
  const load = (): void => {
    wanted = true;
    if (inFlight || untrack(() => alone() ?? catalogState().answer())) return;
    fetchNow();
  };
  onHubSwitch(() => {
    seq++;
    inFlight = false;
    setAlone(null);
  });
  let lastLine: number | undefined;
  createEffect(
    () => link(),
    (line) => {
      const newLine = lastLine !== undefined && line !== lastLine;
      lastLine = line;
      // Past a read still out and past what is kept: both are of the line that went.
      if (newLine && wanted && !untrack(() => catalogState().answer())) fetchNow();
    },
  );
  return { alone, load };
});

/** `usePlugins` for a screen that reads nothing else of the catalog: the plugins alone are asked for, never every manifest. */
export function usePluginsAlone(): () => PluginRow[] {
  const p = pluginsState();
  p.load();
  return () => catalogState().answer()?.plugins ?? p.alone() ?? [];
}

/**
 * Whether a machine holds a call from elsewhere in its own sandbox (Ruling 42), as the catalog says it: any tool's, or
 * that of one that is `offline` (`runtime.offline`), which Windows holds before its administrator setup too.
 */
export function sandboxesIntegrations(node: string | undefined, offline = false): boolean {
  if (!node) return false;
  const caps = catalogState().answer()?.capabilities[node];
  return caps?.sandboxes_integrations === true || (offline && caps?.sandboxes_offline_integrations === true);
}

/**
 * A connected built-in's pinned installs, one per machine that keeps it, as the hub's reconciler says (installed against
 * pinned): undefined where the hub says nothing of them.
 */
export function pinnedInstallsOf(integrationId: string): PinnedInstall[] | undefined {
  const rows = catalogState().answer()?.pinnedInstalls;
  return rows?.filter((row) => row.integrationIds.includes(integrationId));
}

/** What the catalog says a machine can do, where it has said. */
export function nodeCapabilities(node: string | undefined): NodeCapabilities | undefined {
  return node ? catalogState().answer()?.capabilities[node] : undefined;
}

/**
 * Why nobody signs in to Telegram by QR or phone on a machine that is on: its Pill is from before that sign-in
 * (`update`), or was built without Pill's Telegram app (`app`). "" where they can, and for one that is away (not known).
 */
export function telegramLack(node: string | undefined): "" | "update" | "app" {
  const c = nodeCapabilities(node);
  return !c?.online ? "" : !c.telegram_auth ? "update" : c.telegram_default_app ? "" : "app";
}

/**
 * Why a machine that keeps an entry is not let open to other machines (Ruling 42), for the sentence said in the
 * switch's place: it is away (`offline`), Pill has not heard what it can do yet (`unknown`), or it is up and said it
 * cannot hold a call from elsewhere in its own sandbox (`cannot`). Only `cannot` is a machine's own no. `connected` is
 * undefined while not known (`hostConnected`): never "offline" on the health's silence alone.
 */
export type HostBlocked = "offline" | "unknown" | "cannot";
export function hostBlocked(caps: NodeCapabilities | undefined, connected: boolean | undefined): HostBlocked {
  if (connected === false || caps?.online === false) return "offline";
  return caps ? "cannot" : "unknown";
}

/**
 * Whether a machine is connected, for `hostBlocked`: undefined until the workspace's health has come (a screen opened
 * cold reads every machine as not connected for a moment) or where the machine is not listed.
 */
export const hostConnected = (m: Machine | undefined): boolean | undefined => (m && m.heard !== false ? m.connected : undefined);

/** Asks the hub for the catalog again at once (after a plugin is added or approved); one already out is followed by one more. */
export const reloadCatalog = (): void => catalogState().reload();

// ------------------------------------------------------------------ rows

export { integrationRows };

export const connectionOf = (rows: readonly ConnectionRow[], integration: string): ConnectionRow | undefined => rows.find((c) => c.integration_id === integration);
export const profilesOf = (rows: readonly ProfileRow[], integration: string): ProfileRow[] => rows.filter((p) => p.integration_id === integration);
export const profileBySlug = (rows: readonly ProfileRow[], integration: string, slug: string): ProfileRow | undefined => rows.find((p) => p.integration_id === integration && (p.slug === slug || p.id === slug));

/**
 * One access request, kept current (Inbox and its thread draw the same row). The device's copy holds the open ones
 * only: one answered (opened from Inbox History, or its thread's card after the answer) is read from the hub's record
 * (`record.rows`) once the copy says it holds none, and kept a while, so it opens with its recorded answer.
 */
export function useAccessRequest(id: () => string | null | undefined): () => AccessRequestRow | null {
  const row = useRow("integration_access_request", id);
  const [fetched, setFetched] = createSignal<AccessRequestRow | null>(null, { ownedWrite: true });
  const key = createMemo(() => str(id()));
  createEffect(
    () => [key(), row() === null, link()] as const,
    ([k, none]) => {
      if (!k || !none) return;
      const had = keptRequests.get(k);
      if (had) setFetched(() => had);
      let live = true;
      void Promise.resolve(answeringNow.get(k)).then(() => fetchAccessRequest(k)).then(
        (r) => void (live && key() === k && setFetched(() => r)),
        () => {},
      );
      return () => void (live = false);
    },
  );
  return () => {
    const r = row() as unknown as AccessRequestRow | null | undefined;
    if (r) return r;
    const f = fetched();
    return f && f.id === key() ? f : null;
  };
}

/** Access requests read from the hub's record (answered ones the copy no longer holds), the newest 50 kept. */
const keptRequests = hubMap<AccessRequestRow>();
/** The answers given here and still on their way, by request. */
const answeringNow = new Map<string, Promise<unknown>>();

/** Every access request read from the record: another hub's are none of this one's. */
export function forgetAccessRequests(): void {
  keptRequests.clear();
  answeringNow.clear();
}
onHubSwitch(forgetAccessRequests);

/** The hub's record of one access request: `null` when there is none the member may see. */
export function fetchAccessRequest(id: string): Promise<AccessRequestRow | null> {
  return read<{ rows?: Row[] }>("record.rows", { collection: "integration_access_requests", id }).then((r) => {
    const got = ((r?.rows ?? []).find((x) => str(x.id) === id) as unknown as AccessRequestRow | undefined) ?? null;
    if (got) keptRequests.set(id, got);
    else keptRequests.delete(id);
    return got;
  });
}

// ------------------------------------------------------------------ machines

/** Reads a node row and the workspace's health into a machine. */
export function machineOf(n: Row, places: readonly Row[], hubNode: string, heard = true): Machine {
  const h = places.find((x) => x.kind === "node" && (x.id && n.id ? x.id === n.id : x.name === n.name));
  const os = osWord(str(n.os));
  const sandboxNode = !!n.sandbox;
  return {
    id: str(n.id),
    name: str(n.name) || t("settingsInline.skills.machine"),
    os,
    connected: h ? h.up === true : false,
    ...(heard ? {} : { heard: false }),
    hub: !!hubNode && str(n.id) === hubNode,
    seen: Number(h?.away_since ?? h?.beat_at ?? n.last_seen ?? 0) || undefined,
    sandboxes: sandboxesIntegrations(str(n.id)) || arr(n.features).includes("integration_sandbox"),
    // A sandbox has no screen the member sits at; a machine whose system is not said yet is taken to have one.
    screen: !sandboxNode,
    cloud: sandboxNode,
  };
}

/**
 * The machines the member's workspace has, as these screens read them. `loaded`: the list has come, so a machine not
 * in it is gone (before then, every machine only looks missing).
 */
export const useMachines = shared((): (() => Machine[]) & { loaded: () => boolean } => {
  const nodes = useRowsLoaded("node", () => ({ kind: "node" }));
  const health = useHealth();
  const ws = useRows("workspace", () => ({ kind: "workspace" }));
  const list = (): Machine[] => {
    const h = health();
    const places = ((h?.places as Row[] | undefined) ?? []).filter(Boolean);
    const hub = str(ws()[0]?.local_node);
    return nodes
      .rows()
      // An Agent-Managed server is never a machine an integration runs on (it is listed under Cloud sandboxes).
      .filter((n) => !n.revoked && !n.agent_managed)
      .map((n) => machineOf(n, places, hub, h !== undefined));
  };
  return Object.assign(list, { loaded: nodes.loaded });
});

/**
 * The machine this screen is on, where the app knows it (the desktop app, or a page the machine itself serves): a
 * browser's setup is the member's own at that machine (Ruling 44).
 */
export function hereMachine(): string {
  const g = globalThis as { __pillHere?: () => string | undefined };
  try {
    return str(g.__pillHere?.());
  } catch {
    return "";
  }
}

/**
 * The machine of the hub this screen is connected to: its workspace's own node, and whether the workspace has loaded.
 * Made the first time it is asked, so its list starts empty and fills a little later: until `loaded()` its node says
 * nothing (P1-1).
 */
const hubMachine = shared(() => {
  const ws = useRowsLoaded("workspace", () => ({ kind: "workspace" }));
  return { node: (): string => str(ws.rows()[0]?.local_node), loaded: ws.loaded };
});

/**
 * Whether the hub this screen is connected to is the one on this machine (Ruling 44): its own node is the machine the
 * desktop app says this is. This machine's host proof goes to that hub alone; a page the desktop app shows that is
 * connected to another hub never sends it there. False while the workspace has not loaded: never a guess.
 */
export function hubIsHere(): boolean {
  const here = hereMachine();
  if (!here) return false;
  const hub = hubMachine();
  return hub.loaded() && hub.node() === here;
}

/**
 * Whether the workspace `hubIsHere` reads has loaded, asking for it the first time (a sheet that may carry the host
 * proof calls it as it opens, so the first press finds it loaded rather than waiting on it). True where the app cannot
 * say which machine it is on: there is nothing to wait for.
 */
export function hubHereKnown(): boolean {
  if (!hereMachine()) return true;
  return hubMachine().loaded();
}

/** How long a step that may carry the host proof waits for the workspace to load (`hubIsHereSoon`). */
export const HUB_HERE_WAIT_MS = 2_000;
let hubHereWait = HUB_HERE_WAIT_MS;
/** Sets that wait (tests). Left out, it is `HUB_HERE_WAIT_MS` again. */
export const setHubHereWait = (ms?: number): void => void (hubHereWait = ms ?? HUB_HERE_WAIT_MS);
/** That wait, as it is now. */
export const hubHereWaitMs = (): number => hubHereWait;

/**
 * `hubIsHere`, once the workspace has loaded (P1-1): the first step after the page loads asks for the workspace and
 * must not read it before it has come. Waits at most `hubHereWait`, then answers false if it still has not loaded. No
 * wait where the app cannot say which machine it is on.
 */
export async function hubIsHereSoon(): Promise<boolean> {
  if (!hereMachine()) return false;
  const hub = hubMachine();
  // Monotonic: a wall clock set back mid-wait never stretches it, nor set forward cuts it short.
  const until = performance.now() + hubHereWait;
  while (!hub.loaded() && performance.now() < until) await new Promise<void>((r) => setTimeout(r, Math.max(1, Math.min(25, until - performance.now()))));
  return hubIsHere();
}

/**
 * Whether this app can prove which machine it is on at all (Ruling 44): the desktop app gives it. A web page cannot,
 * on any machine, so a step that needs the member at the machine is not offered from it, and says so.
 */
export function hostProofOffered(): boolean {
  const g = globalThis as { __pillHostProof?: unknown; __pillHere?: unknown };
  return typeof g.__pillHostProof === "function" && typeof g.__pillHere === "function";
}

// ------------------------------------------------------------------ the record's commands

export interface ConnectArgs {
  integration_id: string;
  default_node?: string;
  way?: string;
  enabled?: boolean;
}
/**
 * The id of the row a create answered (`Output::Created { row: { kind, id } }`: `integration.connect`,
 * `integration.profile_add`). "" where the answer names none.
 */
export function createdId(output: unknown): string {
  return str(obj(obj(output).row).id);
}

/** What a create answers here: the new row's id (never "": a create that names no row is a refusal). */
async function created(name: string, args: Record<string, unknown>): Promise<Answer<{ id: string }>> {
  const a = await call(name, args);
  if (!a.ok) return a;
  const id = createdId(a.output);
  return id ? { ok: true, output: { id } } : { ok: false, reason: "" };
}

export const connect = (a: ConnectArgs) => created("integration.connect", { ...a });
export const updateConnection = (a: { connection: string; default_node?: string; way?: string; enabled?: boolean; proxy_allowed?: boolean; clear?: string[] }) => call("integration.update", { ...a });
export const disconnect = (connection: string) => call("integration.disconnect", { connection });

export interface ProfileAddArgs {
  integration_id: string;
  name: string;
  slug?: string;
  account_label?: string;
  host?: string;
  node?: string;
  capability_tier?: Level;
  git?: GitProfileConfig;
  provider?: string;
  /** What was typed that is not secret, by input name (6.6 rule 9). Never a secret. */
  fields?: Record<string, string>;
}
export const profileAdd = (a: ProfileAddArgs) => created("integration.profile_add", { ...a });
export const profileUpdate = (a: {
  profile: string;
  name?: string;
  slug?: string;
  account_label?: string;
  host?: string;
  node?: string;
  capability_tier?: Level;
  git?: GitProfileConfig;
  provider?: string;
  fields?: Record<string, string>;
  clear?: string[];
  allow_agent_managed_nodes?: boolean;
}) =>
  call("integration.profile_update", { ...a });
export const profileRemove = (profile: string) => call("integration.profile_remove", { profile });

export const setAccess = (a: { place: Place; integration_id: string; all_profiles: boolean; max_capability_tier: Level; profiles: Array<{ profile: string; max_capability_tier: Level }> }) => call("integration.set_access", { ...a });
export const revokeOnce = (grant: string) => call("integration.revoke_once", { grant });
/**
 * Answers an access request. `enable_proxy`: the owner turns "Other machines and sandboxes" on with the grant, in one
 * write (the hub sets `proxy_allowed` on the connection only where the answer is not a deny). Sent only when asked.
 */
export function resolveAccessRequest(request: string, decision: AccessDecision, opts: { enable_proxy?: boolean } = {}): Promise<Answer<Record<string, unknown>>> {
  // The copy lets it go as it is sent (`predict.ts`): what shows it still (its thread's card) says it answered from now,
  // and its record is read only once the hub has taken it, never one from before.
  let row: AccessRequestRow | null | undefined;
  try {
    row = the().row("integration_access_request", request) as unknown as AccessRequestRow | null | undefined;
  } catch {
    row = undefined;
  }
  if (row) keptRequests.set(request, { ...row, state: "answered", decision });
  const going = call("integration.resolve_access_request", { request, decision, ...(opts.enable_proxy && decision !== "deny" ? { enable_proxy: true } : {}) });
  answeringNow.set(request, going);
  void going.then((a) => {
    if (answeringNow.get(request) === going) answeringNow.delete(request);
    if (!a.ok) keptRequests.delete(request);
  });
  return going;
}

/** Followed from before a write to a place's access is sent: what the next write to the same place waits for (`grantLane.ts`). */
export const rowsToFollow = (): ((rev: number | undefined) => Promise<void>) => {
  try {
    return followRows((fn) => the().onRows(fn));
  } catch {
    // Before the engine has started: nothing is written either.
    return () => Promise.resolve();
  }
};

/** The request leaves by the member's own hand from the press on, not from the moment its answer is sent (`byHand.ts`). */
export const requestLeft = (request: string, going: Promise<unknown>): void => sentByHand("integration.resolve_access_request", { request }, going);

// ------------------------------------------------------------------ Stripe Link (waves/active #21325)

/**
 * Every Link account's wallet, or one's (`profile`): the owner's read `integration.wallet_list`, answered from each
 * account's own machine with nothing but brand, last four digits, expiry, bank, nickname and balance (`readWallet`
 * drops anything else). Never thrown: a refusal is the hub's reason.
 */
export async function walletList(profile?: string): Promise<Answer<WalletProfile[]>> {
  const a = await ask<unknown>("integration.wallet_list", { integration_id: LINK_ID, ...(profile ? { profile_id: profile } : {}) });
  return a.ok ? { ok: true, output: readWallet(a.output) } : a;
}

/** Renames a payment method or makes it the account's default (`integration.wallet_update`, the owner's alone). */
export async function walletUpdate(a: { profile: string; method: string; nickname?: string; is_default?: boolean }): Promise<Answer<PaymentMethod | null>> {
  const r = await call<{ kind?: string; profile_id?: string; payment_method?: unknown }>("integration.wallet_update", {
    integration_id: LINK_ID,
    profile_id: a.profile,
    payment_method_id: a.method,
    ...(a.nickname !== undefined ? { nickname: a.nickname } : {}),
    ...(a.is_default !== undefined ? { is_default: a.is_default } : {}),
  });
  return r.ok ? { ok: true, output: readMethod(r.output.payment_method) } : r;
}

/** Asks Link now how a spend request stands (`integration.spend_check`): the hub settles its ask when it ended. */
export const spendCheck = (a: { ask?: string; request?: string }) =>
  call<{ kind?: "integration_spend_checked"; spend_request_id?: string; approval_status?: string; settled?: boolean; ask_id?: string }>("integration.spend_check", {
    ...(a.ask ? { ask_id: a.ask } : {}),
    ...(a.request ? { spend_request_id: a.request } : {}),
  });

// ------------------------------------------------------------------ a secret lease's vault (NI-P3)

/** A vault's state as the hub says it after an unlock, a lock or a revoke (`kind: "secret_lease_vault_state"`). */
export type LeaseVaultState = { kind?: "secret_lease_vault_state"; ask?: string; part?: string; vault_state?: string; vault_unlocked_until?: number; lease_id?: string; lease_status?: string; revoked?: number | boolean };

/**
 * Unlocks the vault a secret lease part names for that one lease alone (`integration.secret_lease_unlock`, the owner's
 * alone): `credential` is the vault's own (a Bitwarden master password, an OpenBao token), typed on the part and handed
 * over here once, never kept by the hub or by this device; `verified_via` says how this device proved its owner first
 * (left out where it has no way of its own); `ttl_secs` (30 to 300) how long it stays unlocked, the hub's 300 when left
 * out. Once the lease is approved the hub fetches the one item and locks the vault again at once. Sent from memory,
 * never kept in the outbox (`KEPT_OFF`), never logged.
 */
export const secretLeaseUnlock = (a: { ask: string; part: string; credential: string; ttl_secs?: number; verified_via?: "face_id" | "touch_id" | "biometrics" | "passkey" | "device_passcode" | "password" }) =>
  call<LeaseVaultState>("integration.secret_lease_unlock", {
    ask: a.ask,
    part: a.part,
    credential: a.credential,
    ...(a.ttl_secs !== undefined ? { ttl_secs: a.ttl_secs } : {}),
    ...(a.verified_via ? { verified_via: a.verified_via } : {}),
  });

/**
 * Locks that vault at once, on its machine too (`integration.secret_lease_lock`): every active lease of its profile is
 * revoked with it. Named by a lease part, or by the vault's profile alone (Settings' Lock now).
 */
export const secretLeaseLock = (a: { ask?: string; part?: string; vault_profile_id?: string }) =>
  call<LeaseVaultState>("integration.secret_lease_lock", {
    ...(a.ask ? { ask: a.ask } : {}),
    ...(a.part ? { part: a.part } : {}),
    ...(a.vault_profile_id ? { vault_profile_id: a.vault_profile_id } : {}),
  });

/** Revokes one active lease at once (`integration.secret_lease_revoke`). */
export const secretLeaseRevoke = (a: { ask: string; part: string; lease_id: string }) =>
  call<LeaseVaultState>("integration.secret_lease_revoke", { ask: a.ask, part: a.part, lease_id: a.lease_id });

// ------------------------------------------------------------------ removing what a profile left on its machine

/** A refusal that says there was nothing to forget: the profile or its secrets are gone already. */
const NOTHING_KEPT = /no profile|not found|nothing (is )?kept|no secrets?|has no secret/i;

/**
 * A refusal that says the machine could not be reached: it is away (not connected, or removed), did not answer in
 * time, or runs a pill.dev too old to take the step. What it keeps stays there until it is back.
 */
export const AWAY = /\bis away\b|did not answer|not connected|offline|runs a pill\.dev from before/i;
export const awayReason = (reason: string): boolean => AWAY.test(reason);

/** A refusal that says only a machine the profile was on before still keeps its sign-in (`oauth_pkce::still_held`). */
const EARLIER = /\ba machine it was on before\b/;

/**
 * What forgetting a profile's secrets came to: gone (or there were none), left on a machine away, left on one the
 * profile was on before, or left on a refusal.
 */
export type Forgot = "gone" | "away" | "earlier" | "kept";

/**
 * Forgets every secret a profile keeps on its machine before its row goes (P1-2): a new profile that takes the same
 * name never finds them. `gone` when they are gone (or there were none); `away` when the machine could not be reached,
 * so they stay there for now; `kept` when the machine refused for another reason.
 */
export async function forgetSecrets(integration: string, profile: string, node?: string): Promise<Forgot> {
  if (!profile) return "gone";
  const a = await profileSecretClear({ integration, profile, ...(node ? { node } : {}) });
  if (a.ok || NOTHING_KEPT.test(a.reason)) return "gone";
  if (EARLIER.test(a.reason)) return "earlier";
  return awayReason(a.reason) ? "away" : "kept";
}

/**
 * What a removal answers: done, and whether something stayed on a machine (`left`): because it was away (`away`), or
 * because it refused for another reason. `earlier`: only one the profile was on before still keeps it.
 */
export type Removed = { ok: true; left: boolean; away: boolean; earlier?: true } | { ok: false; reason: string };

/**
 * Revokes a paired browser's pairing on its machine, its profile named (with 2+ browsers the hub needs it), and only
 * that browser's (a profile bound to none has nothing of its own to revoke, and an unnamed revoke would take every
 * browser's on the machine). A machine that is away or gone never holds a removal up: `away` says the pairing stays
 * there until it is back. Any other refusal stops the removal.
 */
async function revokeBrowser(integration: string, p: Pick<ProfileRow, "id" | "fields">): Promise<{ ok: true; away: boolean } | { ok: false; reason: string }> {
  const browser = browserIdOf(p);
  if (!browser) return { ok: true, away: false };
  const r = await pairStep(integration, "revoke", { profile: p.id, browser_id: browser });
  if (r.ok) return { ok: true, away: false };
  if (awayReason(r.reason) || NOTHING_KEPT.test(r.reason)) return { ok: true, away: awayReason(r.reason) };
  return r;
}

/**
 * Removes one profile: a paired browser's pairing revoked first (its row would otherwise stay), then its secrets
 * forgotten on its machine, then its row. A machine that is away does not hold the removal up: `left` says so.
 */
export async function removeProfile(integration: string, p: Pick<ProfileRow, "id" | "fields" | "node_id">, opts: { pair?: boolean; node?: string } = {}): Promise<Removed> {
  let away = false;
  if (opts.pair) {
    const r = await revokeBrowser(integration, p);
    if (!r.ok) return r;
    away = r.away;
  }
  const forgot = await forgetSecrets(integration, p.id, opts.node || p.node_id || undefined);
  const a = await profileRemove(p.id);
  return a.ok ? { ok: true, left: away || forgot !== "gone", away: away || forgot === "away", ...(forgot === "earlier" && !away ? { earlier: true as const } : {}) } : a;
}

/**
 * Disconnects an integration: each profile's pairing revoked and its secrets forgotten on its machine, then the
 * connection (which takes its profiles with it). `left`: a machine still holds some (`away`: one that was away).
 */
export async function disconnectAll(integration: string, connection: string, profiles: ReadonlyArray<Pick<ProfileRow, "id" | "fields" | "node_id">>, opts: { pair?: boolean; node?: string } = {}): Promise<Removed> {
  let left = false;
  let away = false;
  let earlier = false;
  for (const p of profiles) {
    if (opts.pair) {
      const r = await revokeBrowser(integration, p);
      if (!r.ok) return r;
      if (r.away) left = away = true;
    }
    const forgot = await forgetSecrets(integration, p.id, p.node_id || opts.node || undefined);
    if (forgot !== "gone") left = true;
    if (forgot === "away") away = true;
    if (forgot === "earlier") earlier = true;
  }
  const a = await disconnect(connection);
  return a.ok ? { ok: true, left, away, ...(earlier && !away ? { earlier: true as const } : {}) } : a;
}

/** The toast's second sentence after a removal that left something on a machine: why, in words. */
export function leftSays(r: { left: boolean; away: boolean; earlier?: true }, machine: string, one: boolean): string {
  if (!r.left) return "";
  if (r.away) return one ? t("settingsInline.api.signStillWhichNotConnected", { machine }) : t("settingsInline.api.signStillMachineNotConnected");
  if (one && r.earlier) return t("settingsInline.api.signStillMachineWasBefore");
  return one ? t("settingsInline.api.pillCouldNotConfirmSign", { machine }) : t("settingsInline.api.pillCouldNotConfirmEvery");
}

/**
 * `leftSays` for the profiles that went. Of a hosted server's, only an API key is the hub's to answer for here: one that
 * signs in to nothing (CoinGecko) left nothing, and an OAuth sign-in (Notion) goes from the hub with its profile, so what
 * a machine answered, or that it was away, says nothing of either.
 */
export function leftAfter(e: Pick<Entry, "auth" | "tier"> & Partial<Pick<Entry, "raw" | "setup">>, k: Pick<ConnectionRow, "way"> | undefined, profiles: ReadonlyArray<Pick<ProfileRow, "provider">>, r: { left: boolean; away: boolean; earlier?: true }, machine: string): string {
  if (hostedByHub(e) && !profiles.some((p) => flowOf(e, { way: p.provider || k?.way }) === "api_key_guided")) return "";
  return leftSays(r, machine, profiles.length === 1);
}

// ------------------------------------------------------------------ a paired browser: which one, and whether it answers

/** The browser a profile is bound to, as the record keeps it (`fields.browser_id`, Track 1's `BOUND_BROWSER_FIELDS`). */
export const browserIdOf = (p: Pick<ProfileRow, "fields"> | undefined): string => str(p?.fields?.browser_id);
/** The browser's app as the machine names it (`fields.browser_app`: "Google Chrome"), else its name. */
export const browserAppOf = (p: Pick<ProfileRow, "fields"> | undefined): string => str(p?.fields?.browser_app) || str(p?.fields?.browser_name);

/** What this screen last heard of each browser, by integration and browser id: whether it answered, and when. */
const [heard, setHeard] = createSignal<Record<string, { online: boolean; at: number }>>({});
/** When each integration was last tested from this screen, and the browsers that did not answer. */
const [tested, setTested] = createSignal<Record<string, { at: number; mute: string[] }>>({});

/** Notes what a poll or a test said of each browser. */
export function noteBrowsers(integration: string, browsers: ReadonlyArray<{ browser_id?: string; online?: boolean }>, at = Date.now()): void {
  const told = browsers.filter((b) => b.browser_id && typeof b.online === "boolean");
  if (!told.length) return;
  setHeard((h) => ({ ...h, ...Object.fromEntries(told.map((b) => [`${integration}/${b.browser_id}`, { online: !!b.online, at }])) }));
}

/** Whether a profile's browser answers, as last heard here; undefined where nothing was heard. */
export const browserOnline = (integration: string, p: Pick<ProfileRow, "fields">): boolean | undefined => {
  const id = browserIdOf(p);
  return id ? heard()[`${integration}/${id}`]?.online : undefined;
};

/**
 * Notes a test of an integration's browsers: when, and which did not answer (by browser id). `only`: the browsers this
 * test tried, where it tried some and not all (one browser's own test): only theirs is changed, never another's.
 */
export function noteTested(integration: string, mute: readonly string[], at = Date.now(), only?: readonly string[]): void {
  setTested((t) => ({ ...t, [integration]: { at, mute: [...mute] } }));
  setHeard((h) => {
    const next = { ...h };
    if (only) {
      for (const id of only) next[`${integration}/${id}`] = { online: !mute.includes(id), at };
      return next;
    }
    for (const k of Object.keys(next)) if (k.startsWith(`${integration}/`)) next[k] = { online: !mute.includes(k.slice(integration.length + 1)), at };
    for (const id of mute) next[`${integration}/${id}`] = { online: false, at };
    return next;
  });
}

/** When it was last tested: the record's word where it keeps one, else this screen's own test. */
export const lastTested = (integration: string, recorded?: number): number => Math.max(recorded ?? 0, tested()[integration]?.at ?? 0);

// ------------------------------------------------------------------ calls that never touch the record
// Owner-only and unrecorded (Track 1's locked wire, #13134): each answers in `done.output` with its `kind` and `ok`.
// A call the hub took but whose `ok` is false is a refusal here, with its `error` as the reason.

/** A call whose answer carries `ok`: refused when `ok` is false, with the answer's `error`. */
async function owned<T extends { ok?: boolean; error?: string }>(name: string, args: Record<string, unknown>): Promise<Answer<T>> {
  const a = await call<T>(name, args);
  if (!a.ok) return a;
  return a.output.ok === false ? { ok: false, reason: str(a.output.error) } : a;
}

/** Installs the integration's tool on a machine (the sheet's "Runs on", 6.1). */
export const install = (integration: string, node: string) =>
  owned<{ kind?: "integration_installed"; ok: boolean; installed?: boolean; version?: string; error?: string }>("integration.install", { integration_id: integration, node_id: node });

/**
 * Hands a profile's secrets to the machine that keeps it, over the sealed channel (6.3), by name: every secret of one
 * sign-in in one call. Each value is read from its sealed field at the press and passed here once; nothing keeps it.
 */
export async function profileSecretSet(a: { integration: string; profile: string; node?: string; secrets: Record<string, string> }): Promise<Answer<{ kind?: "integration_secrets_saved"; ok: boolean; saved_keys?: string[]; error?: string }>> {
  const args = { integration_id: a.integration, profile_id: a.profile, ...(a.node ? { node_id: a.node } : {}), secrets: a.secrets };
  // Fail closed (merge gate G1): a command the sync engine would keep in this device's outbox is never sent with a
  // secret in it. Nothing is sent, and the sheet says it could not be kept.
  if (!secretsStayOffDevice()) return { ok: false, reason: t("settingsInline.api.versionPillCannotSendSecret") };
  if (!a.profile || !Object.keys(a.secrets).length) return { ok: false, reason: "" };
  return owned("integration.profile_secret_set", args);
}

/** Whether the sync engine keeps a profile's secrets off this device (never in its outbox): the G1 pin. */
export const secretsStayOffDevice = (): boolean => keptOffDevice("integration.profile_secret_set", { integration_id: "x", profile_id: "x", secrets: { K: "v" } });

/**
 * Has the profile's machine read its one secret itself from an app signed in there (`auth.local_secret_import`: the
 * Flighty app on a Mac) and keep it sealed beside its other secrets. Nothing secret is sent or answered: only which
 * keys were kept, and the account's name where the app says one. `provider`: the way in to read with, where it is not
 * the profile's own (an older pasted-token profile refreshed from the app).
 */
export const profileSecretImport = (a: { integration: string; profile: string; node?: string; provider?: string }) =>
  owned<{ kind?: "integration_secret_imported"; ok: boolean; saved_keys?: string[]; account_label?: string; error?: string }>("integration.profile_secret_import", {
    integration_id: a.integration,
    profile_id: a.profile,
    ...(a.node ? { node_id: a.node } : {}),
    ...(a.provider ? { provider: a.provider } : {}),
  });

/** Looks on a machine for a sign-in the integration's own CLI or app keeps there: reads, and keeps nothing (`localAdopt.ts`). */
export const localSigninDetect = (a: { integration: string; node: string }) => call<LocalSigninSaid>("integration.local_signin_detect", { integration_id: a.integration, node_id: a.node });

/**
 * Has the profile's machine copy that sign-in into the profile, once the integration's live check passes with it. Nothing
 * secret is sent or answered; where it does not pass, the profile is as it was and `error` says why, plainly. `attempt`
 * names this press alone, for `profileLocalSigninCancel`.
 */
export const profileLocalSigninAdopt = (a: { integration: string; profile: string; node: string; attempt: string }) =>
  owned<{ kind?: "integration_local_signin_adopted"; ok: boolean; saved_keys?: string[]; account_label?: string; error?: string }>("integration.profile_local_signin_adopt", {
    integration_id: a.integration,
    profile_id: a.profile,
    node_id: a.node,
    attempt: a.attempt,
  });

/** Cancels that press on its machine: `stopped`, unless the profile had its sign-in already. */
export const profileLocalSigninCancel = (a: { integration: string; profile: string; node: string; attempt: string }) =>
  call<{ stopped?: boolean }>("integration.profile_local_signin_cancel", { integration_id: a.integration, profile_id: a.profile, node_id: a.node, attempt: a.attempt });

/** Whether the hub sets a profile up from another integration's: an app newer than its hub never offers it there. */
export const offersProfileImport = (): boolean => hasFeature("integration_profile_import");

/**
 * Sets a new profile's secrets up from another built-in's connected profile (`auth.providers[].import_from`), on the
 * member's press: copied by the machine that keeps both, or handed to it by the hub. Nothing secret is sent or answered,
 * only which were kept.
 */
export const profileImport = (a: { integration: string; profile: string; source: string; provider?: string }) =>
  owned<{ kind?: "integration_secrets_saved"; ok: boolean; saved_keys?: string[]; error?: string }>("integration.profile_import", {
    integration_id: a.integration,
    profile_id: a.profile,
    source_profile_id: a.source,
    ...(a.provider ? { provider: a.provider } : {}),
  });

/** Forgets a profile's secrets on its machine: the ones named, or every one. */
export const profileSecretClear = (a: { integration: string; profile: string; node?: string; keys?: string[] }) =>
  owned<{ kind?: "integration_secrets_cleared"; ok: boolean; cleared_keys?: string[]; error?: string }>("integration.profile_secret_clear", { integration_id: a.integration, profile_id: a.profile, ...(a.node ? { node_id: a.node } : {}), ...(a.keys ? { keys: a.keys } : {}) });

/** Which of a profile's secrets are kept, by name (never a value). `profile` is its id or its slug. */
export async function profileSecretsStatus(integration: string, profile: string, node?: string): Promise<Record<string, boolean>> {
  const a = await ask<unknown>("integration.profile_secrets_status", { integration_id: integration, profile_id: profile, ...(node ? { node_id: node } : {}) });
  if (!a.ok) return {};
  return Object.fromEntries(Object.entries(obj(obj(a.output).keys)).map(([k, v]) => [k, v === true]));
}

/** Tests a profile's sign-in on its machine: done with what it said, or why not, in words. */
export const profileTest = (integration: string, profile: string, node?: string) =>
  owned<{ kind?: "integration_tested"; ok: boolean; summary?: string; error?: string }>("integration.profile_test", { integration_id: integration, profile_id: profile, ...(node ? { node_id: node } : {}) });

// ------------------------------------------------------------------ health (IH-2)

/**
 * The workspace's rules, for the standing approvals these screens show (Assistant auto re-sign-in), and whether they
 * have come: a switch read before then would say Off and add a second rule beside one already there (M2).
 */
export const useRules = shared(() => {
  const r = useRowsLoaded("rule", () => ({ kind: "rule" }));
  return { rows: r.rows, loaded: r.loaded };
});

/**
 * Turns Assistant auto re-sign-in on (a member's standing approval for the whole integration,
 * `integration.auto_reauth:<id>`) or off: every active approval for it removed, the whole integration's and each
 * profile's, whatever its scope, so nothing the member turned off still allows the assistant anything. The member's
 * own: the hub refuses it from anyone else. Never sent before the rules have come (`loaded`).
 */
export async function setAutoReauth(e: Pick<Entry, "id" | "name">, on: boolean, rules: readonly Row[], loaded = true): Promise<Answer> {
  if (!loaded) return { ok: false, reason: t("settingsInline.api.stillLoading") };
  if (on) return autoReauthState(rules, e.id) === "all" ? { ok: true, output: {} } : call("rule.add", autoReauthAdd(e));
  for (const r of autoReauthRules(rules, e.id)) {
    const a = await call("rule.remove", { rule: str(r.id) });
    if (!a.ok) return a;
  }
  return { ok: true, output: {} };
}

/** What `integration.profile_test` answers: `integration_tested` once the hub ran the test, passed or not. */
export interface TestOutput {
  kind?: string;
  ok?: boolean;
  error?: string;
}

/**
 * Each test's answer read: the profiles the hub ran a test for (`integration_tested`, passed or not), which count as
 * checked; and those that did not pass, each with why (a refusal, a lost line, or a test that failed).
 */
export function testedOf<P>(answers: ReadonlyArray<{ profile: P; answer: Answer<TestOutput> }>): { ran: P[]; failed: Array<{ profile: P; reason: string }> } {
  const ran: P[] = [];
  const failed: Array<{ profile: P; reason: string }> = [];
  for (const { profile, answer: a } of answers) {
    if (a.ok && a.output.kind === "integration_tested") ran.push(profile);
    if (!a.ok) failed.push({ profile, reason: a.reason });
    else if (a.output.ok === false) failed.push({ profile, reason: str(a.output.error) });
  }
  return { ran, failed };
}

/**
 * Tests each profile in turn, as its own sign-in (`integration.profile_test`): on its machine, or by the hub itself for
 * a hosted server, which names no machine. What did not pass, each with why. A profile counts as checked here only
 * where the hub ran its test (`integration_tested`), passed or not; a refusal or a lost line checked nothing (M7).
 */
export async function testProfiles(e: Pick<Entry, "id" | "tier"> & Partial<Pick<Entry, "raw">>, k: Pick<ConnectionRow, "default_node_id"> | undefined, profiles: readonly ProfileRow[]): Promise<Array<{ profile: ProfileRow; reason: string }>> {
  const answers: Array<{ profile: ProfileRow; answer: Answer<TestOutput> }> = [];
  for (const p of profiles) {
    const node = hostedByHub(e) ? undefined : p.node_id || k?.default_node_id || undefined;
    answers.push({ profile: p, answer: await call<TestOutput>("integration.profile_test", { integration_id: e.id, profile_id: p.id, ...(node ? { node_id: node } : {}) }) });
  }
  const { ran, failed } = testedOf(answers);
  const at = Date.now();
  if (ran.length) noteTested(e.id, [], at, []);
  for (const p of ran) noteTested(`${e.id}/${p.id}`, [], at, []);
  return failed;
}

/** What `integration.owner_step` answers: the program's own output, as it ran on the machine. */
export interface OwnerStepOutput {
  kind?: "integration_owner_step";
  ok: boolean;
  stdout?: string;
  stderr?: string;
  exit_code?: number;
  error?: string;
}

/**
 * The owner's own step of a sign-in on the machine that keeps it (6.2): `login` runs the manifest's sign-in (a browser
 * sign-in, a device code, a QR, a vault's login); `probe` checks it (a machine's permissions, a test). Its answer is the
 * program's output; `readStepOutput` finds in it what the sheet shows. `ask`: whether macOS may raise its question for
 * it (`ask_permission`): true for the member's press alone, false for a look of the sheet's own. A hub from before
 * passes it over. A `login` whose program was killed is said as a live session says it (`killed`).
 */
export async function ownerStep(a: { integration: string; step: "login" | "probe"; profile?: string; provider?: string; node?: string; ask?: boolean; verifyToken?: string }): Promise<Answer<OwnerStepOutput>> {
  const s = await call<OwnerStepOutput>("integration.owner_step", {
    integration_id: a.integration,
    step: a.step,
    ...(a.profile ? { profile_id: a.profile } : {}),
    ...(a.provider ? { provider: a.provider } : {}),
    ...(a.node ? { node_id: a.node } : {}),
    ...(a.ask === undefined ? {} : { ask_permission: a.ask }),
    // OpenBao's one-time token (NI-W4): checked on the machine once and dropped there, never kept. This command is sent
    // from memory alone (`KEPT_OFF` in the sync engine), never written to the device's outbox.
    ...(a.verifyToken ? { verify_token: a.verifyToken } : {}),
  });
  if (!s.ok || s.output.ok !== false) return s;
  // A check that says nothing stays one that says nothing: the sheet's own look passes it over and asks again.
  return { ok: false, reason: a.step === "login" ? whyEnded(s.output) : str(s.output.error) };
}

/** A pane of a Mac's Privacy & Security this app may open there: the hub's closed list (`LocalPermissionPane`). */
export type PrivacyPane = "calendars" | "reminders" | "full_disk_access" | "automation";

/**
 * Opens one pane of System Settings, Privacy & Security, on that Mac's own screen: one the integration itself asks
 * for, or the hub refuses it. Only where the hub offers `macos_native_permissions`: one from before does not know the
 * command.
 */
export const openPrivacyPane = (integration: string, node: string, pane: PrivacyPane) =>
  owned<{ kind?: "integration_owner_step"; ok: boolean; error?: string }>("integration.open_privacy_pane", { integration_id: integration, node_id: node, pane });

/**
 * What a sign-in's output holds that the sheet shows: a one-time code (`ABCD-1234`), the first `https` address to open,
 * and a QR drawn in text (lines of block characters). Nothing else of the output is drawn.
 */
export function readStepOutput(out: Pick<OwnerStepOutput, "stdout" | "stderr"> | undefined): { code?: string; url?: string; qr?: string } {
  const text = `${out?.stdout ?? ""}\n${out?.stderr ?? ""}`;
  const code = /\b([A-Z0-9]{4}-[A-Z0-9]{4})\b/.exec(text)?.[1];
  const url = /https:\/\/[^\s"'<>]+/.exec(text)?.[0]?.replace(/[).,;]+$/, "");
  const qrLines = text.split("\n").filter((l) => /[\u2580-\u259f\u2588]{8,}/.test(l));
  return { ...(code ? { code } : {}), ...(url ? { url } : {}), ...(qrLines.length >= 8 ? { qr: qrLines.join("\n") } : {}) };
}

// ------------------------------------------------------------------ a live sign-in (§15.3)

/** How a live sign-in session stands on its machine. */
export type OwnerStepState = "running" | "done" | "failed" | "expired" | "cancelled";

/** What the machine found in a live sign-in's output so far (checked on the machine and again on the hub). */
export interface OwnerStepParsed {
  device_code?: string;
  verification_uri?: string;
  qr_data?: string;
  qr_seq?: number;
  expires_in_secs?: number;
  session_hint?: string;
  /** What the sign-in asks for now, answered with `ownerStepInput`. Never beside a QR. */
  prompt?: { kind?: string; seq?: number; hint?: string; delivery?: string; error?: string };
}

/** What a live sign-in may ask its owner for. */
export type PromptKind = "phone" | "code" | "password";
/** How a Telegram sign-in begins. */
export type TelegramMode = "qr" | "phone";

/** One thing a live sign-in asks for: `seq` moves with each new one (a wrong code asked again). */
export interface StepPrompt {
  kind: PromptKind;
  seq: number;
  /** The account's own hint for its password. */
  hint?: string;
  /** Where the code was sent, in words. */
  delivery?: string;
  /** Why the last answer did not do, in words. */
  error?: string;
}

/** One poll's answer: what the session printed since `after_seq` (scrubbed there), what was found in it, how it stands. */
export interface OwnerStepEvents {
  kind?: "integration_owner_step_events";
  session_id: string;
  state: OwnerStepState;
  seq: number;
  chunks?: { seq: number; stream: "stdout" | "stderr"; text: string }[];
  parsed?: OwnerStepParsed;
  exit_code?: number;
  error?: string;
}

/** How long one poll waits on the machine for something new. */
export const OWNER_STEP_WAIT_MS = 4000;

/** Starts the owner's `login` on the machine as a live session: its id, or why not. */
export const ownerStepStart = (a: { integration: string; profile?: string; provider?: string; node?: string; mode?: TelegramMode }) =>
  call<{ kind?: "integration_owner_step_started"; session_id: string }>("integration.owner_step_start", { integration_id: a.integration, step: "login", ...(a.profile ? { profile_id: a.profile } : {}), ...(a.provider ? { provider: a.provider } : {}), ...(a.node ? { node_id: a.node } : {}), ...(a.mode ? { mode: a.mode } : {}) });

/**
 * Answers what a live session asks for now: a phone number, a code or a password, handed over once and kept nowhere.
 * Fails closed as `profileSecretSet` does: never sent where the sync engine would keep it in this device's outbox.
 */
export const ownerStepInput = async (session: string, kind: PromptKind, value: string): Promise<Answer<{ kind?: "integration_owner_step_input_accepted"; session_id: string }>> => {
  if (!keptOffDevice("integration.owner_step_input", { session_id: session })) return { ok: false, reason: t("settingsInline.api.versionPillCannotSendSafely") };
  return call("integration.owner_step_input", { session_id: session, kind, value });
};

/** What a live session printed after `after`, waited for a few seconds on its machine when there is nothing new. */
export const ownerStepPoll = (session: string, after: number, waitMs = OWNER_STEP_WAIT_MS) => call<OwnerStepEvents>("integration.owner_step_poll", { session_id: session, after_seq: after, wait_ms: waitMs });

/** Calls a live session off: its program's whole process group ended on its machine. */
export const ownerStepCancel = (session: string) => call<{ kind?: "integration_owner_step_cancelled"; session_id: string; cancelled: boolean }>("integration.owner_step_cancel", { session_id: session });

/**
 * Whether the sync engine keeps the code a sign-in's page showed off this device (never in its outbox), whichever way it
 * is handed over: checked before each send, as a profile's secrets are (`secretsStayOffDevice`).
 */
export const codesStayOffDevice = (): boolean =>
  keptOffDevice("integration.owner_step_input", { session_id: "x", code: "x" }) && keptOffDevice("integration.owner_step", { integration_id: "x", step: "login_complete", code: "x" });

const CODE_UNSAFE = () => t("settingsInline.api.versionPillCannotSendSign");

/** Hands the code its page showed to a live sign-in waiting for it, once. Fails closed: never sent where it could be kept. */
export async function ownerStepCode(a: { session: string; code: string }): Promise<Answer<{ kind?: "integration_owner_step_input_accepted"; session_id: string }>> {
  if (!codesStayOffDevice()) return { ok: false, reason: CODE_UNSAFE() };
  return call("integration.owner_step_input", { session_id: a.session, code: a.code });
}

/** A program killed, as a live session says it (`killed`). */
const CUT_OFF = () => t("settingsInline.api.endedBySignal");
/**
 * Why a sign-in's program that did not pass ended. The hub gives one that ran no error, only its exit code, and one
 * killed has none: said as a live session says it.
 */
const whyEnded = (o: OwnerStepOutput): string => (!str(o.error) && typeof o.exit_code !== "number" ? CUT_OFF() : str(o.error));

/** Finishes a sign-in whose program takes the code its page showed in a second step. Fails closed, as `ownerStepCode`. */
export async function ownerStepComplete(a: { integration: string; code: string; profile?: string; provider?: string; node?: string }): Promise<Answer<OwnerStepOutput>> {
  if (!codesStayOffDevice()) return { ok: false, reason: CODE_UNSAFE() };
  const s = await call<OwnerStepOutput>("integration.owner_step", {
    integration_id: a.integration,
    step: "login_complete",
    ...(a.profile ? { profile_id: a.profile } : {}),
    ...(a.provider ? { provider: a.provider } : {}),
    ...(a.node ? { node_id: a.node } : {}),
    code: a.code,
  });
  if (!s.ok || s.output.ok !== false) return s;
  return { ok: false, reason: whyEnded(s.output) };
}

/** What a sign-in showed, as the sheet draws it: a code, the page to type it on, a QR (and its number), how long it works. */
export interface StepFound {
  code?: string;
  url?: string;
  qr?: string;
  /** Counts each new QR that replaced the last: the plate is drawn again when it moves. */
  qrSeq?: number;
  /** How long the code works, where the step said. */
  expiresIn?: number;
  /** What it asks for now. */
  prompt?: StepPrompt;
  /** The sign-in's short name, which its page shows too (Firebase's session ID). */
  session?: string;
}

const CODE = /^[A-Za-z0-9-]{4,32}$/;
const SESSION_HINT = /^[A-Za-z0-9-]{4,16}$/;
/**
 * The node's own words for a program that ended by itself (`gcloud ended with exit code 1`) or was killed (`gcloud was
 * ended by a signal`), which say nothing of why. One that goes on to say why (`...: out of memory`) is not bare.
 */
const BARE_EXIT = /^(?:\S+ )?(?:(?:(?:ended|exited|failed) )?(?:with )?(?:exit )?(?:code|status):? -?\d+|was ended by a signal)\.?$/i;
/** Whether a reason says only that a program ended, or nothing: the sheet's own sentence is then the plainer one. */
export const bareExit = (reason: string): boolean => !reason.trim() || BARE_EXIT.test(reason.trim()) || killed(reason);
const BARE_SIGNAL = /^(?:\S+ )?was ended by a signal\.?$/i;
/**
 * Whether a reason says only that a program was killed. An exit code may be the vendor's no; this never is, so nobody is
 * named for it: not the member (a wrong code), not the vendor (a refusal).
 */
export const killed = (reason: string): boolean => BARE_SIGNAL.test(reason.trim()) || reason.trim() === CUT_OFF();

/**
 * A QR's own payload on one line (`wacli auth --qr-format text`), at most 1 KiB: bare (`2@<ref>,<key>,<key>,<secret>`) or
 * after exactly WhatsApp's universal link to Linked devices (`https://wa.me/settings/linked_devices#2@...`, wacli v0.28+),
 * kept whole so the phone opens it in WhatsApp. No other address. Matches the hub's `qr_payload`.
 */
const QR_PAYLOAD = /^(?:https:\/\/wa\.me\/settings\/linked_devices#)?\d@[A-Za-z0-9+/=_-]+(,[A-Za-z0-9+/=_-]+){2,}$/;
/** The address a Telegram sign-in's QR holds, and nothing more. Matches the hub's `telegram_login_url`. */
const TELEGRAM_LOGIN = /^tg:\/\/login\?token=[A-Za-z0-9_-]{8,256}$/;
/** That address where `qr` is one, whole; "" for anything else. It is drawn as a QR alone, never opened: Telegram's own apps take one only from their scanner. */
export const telegramLogin = (qr: string | undefined): string => (qr && TELEGRAM_LOGIN.test(qr) ? qr : "");
/** Whether text is a QR the sheet draws: block art, or a QR's payload. */
const qrDrawable = (qr: string): boolean => /[\u2580-\u259f]/.test(qr) || (qr.length <= 1024 && QR_PAYLOAD.test(qr)) || !!telegramLogin(qr);

/** A prompt the sheet can draw: one of the three kinds, numbered. */
function promptOf(p: OwnerStepParsed["prompt"]): StepPrompt | undefined {
  const kind = str(p?.kind);
  const seq = Number(p?.seq);
  if ((kind !== "phone" && kind !== "code" && kind !== "password") || !Number.isFinite(seq) || seq < 1) return undefined;
  const [hint, delivery, error] = [str(p?.hint), str(p?.delivery), str(p?.error)];
  return { kind, seq, ...(hint ? { hint } : {}), ...(delivery ? { delivery } : {}), ...(error ? { error } : {}) };
}

/** What the sheet draws of a live session's `parsed`: a code that reads as one, an `https` page alone, a QR (block art or its payload). */
export function foundOf(p: OwnerStepParsed | undefined): StepFound {
  const code = str(p?.device_code);
  const url = str(p?.verification_uri);
  const qr = str(p?.qr_data);
  const seq = Number(p?.qr_seq);
  const secs = Number(p?.expires_in_secs);
  const prompt = promptOf(p?.prompt);
  const session = str(p?.session_hint);
  return {
    ...(CODE.test(code) ? { code } : {}),
    ...(/^https:\/\/[^\s"'<>`]+$/i.test(url) ? { url } : {}),
    ...(qr && qrDrawable(qr) ? { qr, qrSeq: Number.isFinite(seq) && seq > 0 ? seq : 1 } : {}),
    ...(Number.isFinite(secs) && secs > 0 ? { expiresIn: secs } : {}),
    ...(prompt ? { prompt } : {}),
    ...(SESSION_HINT.test(session) ? { session } : {}),
  };
}

/** The most of a step's output kept to look for a newer page in. */
const SAID_MOST = 16_384;
/** How much of what a failed sign-in printed is kept for its Details. */
const PRINTED_MOST = 2000;
/** The end of what it printed, from a whole word on: half an address has lost the name that says it holds a code. */
const lastOf = (said: string): string => (said.length > PRINTED_MOST ? said.slice(-PRINTED_MOST).replace(/^\S*/, "") : said);

/**
 * The page a step waits on now. The machine keeps the first one it printed (`verification_uri`); a step that asks for
 * a second approval once the first is given (Calendar & Contacts' Google: calendars, then contacts) prints another, and
 * the first no longer answers. The newest address on an ended line of `said`, on the same host as `first`; else `first`.
 */
export function pageNow(said: string, first: string): string {
  const host = (u: string): string => {
    try {
      return new URL(u).host;
    } catch {
      return "";
    }
  };
  const ended = said.slice(0, said.lastIndexOf("\n") + 1);
  const pages = (ended.match(/https:\/\/[^\s"'<>`]+/g) ?? []).map((u) => u.replace(/[).,;]+$/, "")).filter((u) => host(u) !== "" && host(u) === host(first));
  return pages.at(-1) ?? first;
}

const sameFound = (a: StepFound, b: StepFound) => a.code === b.code && a.url === b.url && a.qr === b.qr && a.qrSeq === b.qrSeq && a.expiresIn === b.expiresIn && a.prompt?.seq === b.prompt?.seq && a.session === b.session;
const pause = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** How a live sign-in ended. `legacy`: the hub or the machine runs a Pill from before live sign-ins (run the one-shot step). */
export interface OwnerStepEnd {
  state: OwnerStepState;
  found: StepFound;
  exitCode?: number;
  reason: string;
  /** The end of what the program printed, where it failed: for the fault's Details alone. */
  output?: string;
  legacy?: boolean;
}

/**
 * A live sign-in running: how it ends, a cancel that ends it on the machine (once; nothing after it ended), and the code
 * its page showed, handed to the program waiting for it.
 */
export interface OwnerStepRun {
  done: Promise<OwnerStepEnd>;
  input: (code: string) => Promise<Answer>;
  cancel: () => void;
  /** Answers what it asks for now; refused once it ended. */
  answer: (kind: PromptKind, value: string) => ReturnType<typeof ownerStepInput>;
}

/** Whether a start was refused because the hub or the machine is from before live sign-ins. */
export const fromBeforeStreaming = (reason: string): boolean => /from before live sign-in|owner_step_start/i.test(reason);

/**
 * The owner's `login` on the machine, read while it runs (§15.3): `onFound` hears every change to the code, its page,
 * its QR (each refresh) and its time while the step is still waiting, before it ends. `cancel()` ends it on the machine
 * (its whole process group), whether the start is still on its way or the session runs. A poll that never reached the
 * hub is tried again twice; one the hub refused ends it.
 */
export function runOwnerStepStream(a: Parameters<typeof ownerStepStart>[0], onFound: (f: StepFound) => void): OwnerStepRun {
  let session = "";
  let cancelled = false;
  let ended = false;
  const cancel = () => {
    if (cancelled || ended) return;
    cancelled = true;
    if (session) void ownerStepCancel(session);
  };
  const done = (async (): Promise<OwnerStepEnd> => {
    let found: StepFound = {};
    const start = await ownerStepStart(a);
    if (!start.ok) return { state: "failed", found, reason: start.reason, legacy: fromBeforeStreaming(start.reason) };
    session = str(start.output.session_id);
    // Called off while the start was on its way: ended on the machine now that it is known.
    if (cancelled) {
      void ownerStepCancel(session);
      return { state: "cancelled", found, reason: "" };
    }
    let after = 0;
    let misses = 0;
    let said = "";
    let printed = "";
    while (!cancelled) {
      const p = await ownerStepPoll(session, after);
      if (cancelled) break;
      if (!p.ok) {
        if (p.reason || ++misses > 2) {
          // Given up on: ended on the machine too, best effort, so a retry is never held up by it.
          if (!p.reason) void ownerStepCancel(session);
          return { state: "failed", found, reason: p.reason };
        }
        await pause(1000 * misses);
        continue;
      }
      misses = 0;
      const e = p.output;
      after = Math.max(after, Number(e.seq) || 0);
      said = (said + (e.chunks ?? []).filter((c) => c.stream === "stdout").map((c) => str(c.text)).join("")).slice(-SAID_MOST);
      printed = lastOf(printed + (e.chunks ?? []).map((c) => str(c.text)).join(""));
      const next = foundOf(e.parsed);
      // Only where the page is all there is: a code or a QR goes with the page it was printed with.
      if (next.url && !next.code && !next.qr) next.url = pageNow(said, next.url);
      if (!sameFound(found, next)) {
        found = next;
        onFound(next);
      }
      if (e.state !== "running") return { state: e.state, found, ...(typeof e.exit_code === "number" ? { exitCode: e.exit_code } : {}), reason: str(e.error), ...(e.state === "failed" && printed.trim() ? { output: printed.trim() } : {}) };
    }
    return { state: "cancelled", found, reason: "" };
  })().finally(() => {
    ended = true;
  });
  const input = async (code: string): Promise<Answer> => (session && !cancelled && !ended ? ownerStepCode({ session, code }) : { ok: false, reason: "" });
  const answer: OwnerStepRun["answer"] = async (kind, value) => (session && !cancelled && !ended ? ownerStepInput(session, kind, value) : { ok: false, reason: t("settingsInline.setupSheet.signHasEndedTryAgain") });
  return { done, input, cancel, answer };
}

// ------------------------------------------------------------------ a hosted MCP server's sign-in, run by the hub (Bridge 2)

/** The hub's own callback for a hosted MCP server's sign-in, on its own address (`remote_mcp_oauth::CALLBACK_PATH`). */
export const REMOTE_MCP_CALLBACK_PATH = "/oauth/remote-mcp/callback";
/** The loopback address a sign-in pasted back is sent to where the screen gives the hub no address of its own (`PASTE_PORT`). */
export const REMOTE_MCP_PASTE_REDIRECT = "http://127.0.0.1:51180/";
/** How often the sheet asks the hub whether the vendor's page has sent the member back. */
export const REMOTE_MCP_POLL_MS = 1500;
/** How long a poll is given: one the hub is finishing the sign-in in may take longer, and the next then says `pending`. */
export const REMOTE_MCP_POLL_TIMEOUT_MS = 15_000;
/** How long a start is given: the hub asks the vendor for its sign-in and registers there, up to 30 s each. */
export const REMOTE_MCP_START_TIMEOUT_MS = 90_000;
/** How long a finish is given: a little over the hub's own bound on one (`FINISH_WITHIN`, 120 s, and 5 s). */
export const REMOTE_MCP_FINISH_TIMEOUT_MS = 130_000;
/** How long each step before the vendor's page opens is given (the last take-back, the connection, the profile). */
export const SETUP_CALL_TIMEOUT_MS = 30_000;
/**
 * How many polls in a row may find the line down before the sheet gives up: about a minute. Counted, never timed: a phone
 * that stops the app while the member is at the vendor's page wakes to a line not dialled again yet, a long time later.
 */
export const REMOTE_MCP_OFFLINE_POLLS = 40;
/** The channel the hub's callback page wakes a waiting sheet on, in any tab of the same origin. */
export const REMOTE_MCP_CHANNEL = "pill-remote-mcp-oauth";
/** The message the callback page posts to the tab that opened it, where it still has one. */
export const REMOTE_MCP_MESSAGE = "pill-remote-mcp-oauth-callback";

/** What a hub's sign-in answered as it started: the page to open, and how the vendor sends the member back. */
export interface RemoteMcpOauthStarted {
  kind?: "integration_remote_mcp_oauth_started";
  flow_id: string;
  authorize_url: string;
  redirect_uri: string;
  /** `hub`: the vendor sends the member back to the hub itself; `paste`: to a fixed address, pasted here; `bounce`: to this app's own static page, which hands it back (`oauthBounce.ts`). */
  callback_mode: "hub" | "paste" | "bounce";
  expires_in_secs: number;
}

/** How a hub's sign-in stands: still waiting, run out, or done (its tools listed once). */
export interface RemoteMcpOauthState {
  kind?: "integration_remote_mcp_oauth";
  flow_id: string;
  state: "pending" | "expired" | "done";
  tool_count?: number;
  profile?: string;
  integration?: string;
  /** While `pending`, on a hub that catches returns: how the member's machines stand to (`oauth_capture`'s states). */
  capture?: string;
}

/**
 * The origin the vendor sends the member back to, where the hub can take it: this page's own on this machine
 * (`http://127.0.0.1`, `localhost`, `[::1]`) or any `https` one. Anything else (a plain `http` address on the network, a
 * file) is not offered, and the hub picks its own.
 */
export function callbackOrigin(origin: string): string | undefined {
  let u: URL;
  try {
    u = new URL(origin);
  } catch {
    return undefined;
  }
  if (u.username || u.password || u.origin !== origin) return undefined;
  if (u.protocol === "https:") return u.origin;
  if (u.protocol === "http:" && ["127.0.0.1", "localhost", "[::1]"].includes(u.hostname)) return u.origin;
  return undefined;
}

/**
 * Where the vendor may send the member back to the hub itself: the hub's own address while the line is open straight to
 * it (`Status.directHttpOrigin`), never the page's (the static app at app.pill.link, a phone's app at
 * `capacitor://localhost`, serve no callback). Through a relay, or on a way that goes end to end, none: the hub then has
 * the member paste the address the vendor sent them to.
 */
export function hubCallbackOrigin(): string | undefined {
  const origin = directOrigin();
  return origin ? callbackOrigin(origin.replace(/\/+$/, "")) : undefined;
}

/** The `state` of each sign-in started that comes back to the app's own static page, until it is waited on. */
const bouncing = new Map<string, string>();

/**
 * Starts a hosted MCP server's sign-in on the hub: the profile's non-secret values and, for the member's own OAuth
 * client, its secret (read from the sealed field at the press, sent once, never kept here) at the level asked for.
 * `redirectPort`: the loopback port this device listens on itself for the return (`oauthCapture.ts`). `own`: for a client
 * the member made, or a program's own sign-in, how this screen is connected, which the hub picks its address by
 * (`connectedRoute`). That this app shows the member that very address is said with it (`connected_redirect`): one from
 * before says nothing, and is sent the one its manifest pins.
 */
export const remoteMcpOauthStart = async (a: { integration: string; profile?: string; provider?: string; fields?: Record<string, string>; secrets?: Record<string, string>; tier?: Level; origin?: string; redirectPort?: number; own?: { bounce?: string } }) => {
  const bounce = a.own ? a.own.bounce : a.origin ? undefined : bounceCallbackOrigin();
  const args = {
    integration_id: a.integration,
    ...(a.profile ? { profile_id: a.profile } : {}),
    ...(a.provider ? { provider: a.provider } : {}),
    ...(a.fields && Object.keys(a.fields).length ? { fields: a.fields } : {}),
    ...(a.secrets && Object.keys(a.secrets).length ? { secrets: a.secrets } : {}),
    ...(a.tier ? { tier: a.tier } : {}),
    ...(a.origin ? { callback_origin: a.origin } : {}),
    ...(a.redirectPort ? { redirect_port: a.redirectPort } : {}),
    ...(bounce ? { bounce_origin: bounce } : {}),
    ...(a.own ? { connected_redirect: true } : {}),
  };
  // Given up on, then started after all: called off, so the hub keeps no sign-in nobody waits on.
  const answer = await callLive<RemoteMcpOauthStarted>("integration.remote_mcp_oauth_start", args, REMOTE_MCP_START_TIMEOUT_MS, (late) => void (late.ok && remoteMcpOauthCancel(late.output.flow_id)));
  const state = answer.ok && answer.output.callback_mode === "bounce" ? oauthStateOf(answer.output.authorize_url) : undefined;
  if (answer.ok && state) bouncing.set(answer.output.flow_id, state);
  return answer;
};

/** Whether the vendor sent the member back yet: finished on the hub as soon as it did. */
export const remoteMcpOauthPoll = (flow: string) => callLive<RemoteMcpOauthState>("integration.remote_mcp_oauth_poll", { flow_id: flow }, REMOTE_MCP_POLL_TIMEOUT_MS);

/** Finishes a sign-in with the address the vendor sent the member to (pasted), or with what the hub already holds. */
export const remoteMcpOauthFinish = (flow: string, returned?: string) => callLive<RemoteMcpOauthState>("integration.remote_mcp_oauth_finish", { flow_id: flow, ...(returned ? { returned_url: returned } : {}) }, REMOTE_MCP_FINISH_TIMEOUT_MS);

/** Calls a sign-in off on the hub. */
export const remoteMcpOauthCancel = (flow: string) => (bouncing.delete(flow), call<{ kind?: "integration_remote_mcp_oauth_cancelled"; flow_id: string; cancelled: boolean }>("integration.remote_mcp_oauth_cancel", { flow_id: flow }));

/** How a hub's sign-in ended. `away`: the hub could not be reached, not refused. */
export interface RemoteMcpOauthEnd {
  state: "done" | "expired" | "failed" | "cancelled";
  reason: string;
  done?: RemoteMcpOauthState;
  away?: boolean;
}

/** How long past the hub's own deadline (`expires_in_secs`) a sheet still waits before it says the sign-in ran out. */
export const REMOTE_MCP_DEADLINE_MARGIN_MS = 30_000;
/** How many margins more a finish or a poll under way may hold that deadline off: over the longest a finish is given. */
export const REMOTE_MCP_DEADLINE_DEFERS = 5;

/** A hub's sign-in being waited on: how it ends, a poll now, a pasted address, and a cancel (sent once). */
export interface RemoteMcpOauthWait {
  done: Promise<RemoteMcpOauthEnd>;
  /** Asks the hub now (the callback page woke the sheet). One poll at a time: a poke during one asks once more after. */
  poke: () => void;
  /**
   * Finishes with a pasted address: "" once taken (or one is being finished already), else what is wrong with it. A
   * pasted address that is not this sign-in's return is refused by the hub with the sign-in still waiting, so it can be
   * corrected in place. One whose refusal ended the sign-in is "" too: `done` says why. `caught`: a return this app took
   * itself, which nobody can paste again: kept while the line is down, and sent once it is back.
   */
  finish: (returned: string, caught?: boolean) => Promise<string>;
  cancel: () => void;
}

/**
 * Waits on a hub's sign-in: asks every `everyMs`, and at once when poked. A refusal ends it (the hub has let the sign-in
 * go); a poll that never reached the hub is tried again twice before it is given up on. While the line is down none is
 * sent: it is waited for a while (`REMOTE_MCP_OFFLINE_POLLS`), and the hub asked as it opens. One that comes back to the app's
 * own static page is finished as that page hands its return over; another sign-in's, in another tab, is left to it.
 * `onCapture` hears what each pending poll says of the catchers (undefined: a hub that catches none, or one finishing the
 * sign-in).
 */
export function waitRemoteMcpOauth(flow: string, everyMs = REMOTE_MCP_POLL_MS, expiresInSecs?: number, onCapture?: (state: string | undefined) => void): RemoteMcpOauthWait {
  let settle: (e: RemoteMcpOauthEnd) => void = () => undefined;
  const done = new Promise<RemoteMcpOauthEnd>((r) => (settle = r));
  let ended = false;
  let busy = false;
  let more = false;
  let misses = 0;
  /** Polls in a row that found the line down. */
  let offline = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let unbounce: (() => void) | undefined;
  let unwatch: (() => void) | undefined;
  // Never longer than the hub keeps the sign-in, and a margin: a hub gone quiet never leaves the sheet waiting. A finish
  // under way (a pasted address, or the vendor's return, which the hub finishes on past the poll that found it) is let end
  // first: the deadline waits a margin more each time it finds one, so a late return is never cut off, and never for good.
  let finishing = 0;
  let deferred = 0;
  /** The hub's own time for the sign-in is up: it answers `expired` from then on, but for one it is finishing. */
  let lapsed = false;
  /** It answered `pending` to a poll sent since then: it is finishing the sign-in. */
  let held = false;
  let deadline: ReturnType<typeof setTimeout> | undefined;
  const arm = () => {
    deadline = setTimeout(() => ((busy || held || finishing > 0) && deferred++ < REMOTE_MCP_DEADLINE_DEFERS ? arm() : end({ state: "expired", reason: "" })), REMOTE_MCP_DEADLINE_MARGIN_MS);
  };
  if (expiresInSecs && expiresInSecs > 0) deadline = setTimeout(() => ((lapsed = true), arm()), expiresInSecs * 1000);
  const end = (e: RemoteMcpOauthEnd) => {
    if (ended) return;
    ended = true;
    if (timer) clearTimeout(timer);
    if (deadline) clearTimeout(deadline);
    unbounce?.();
    unwatch?.();
    settle(e);
  };
  /** Reads an answer: true where it ended the wait. */
  const take = (a: Answer<RemoteMcpOauthState>): boolean => {
    if (!a.ok) {
      if (a.reason) end({ state: "failed", reason: a.reason });
      else if (++misses > 2) end({ state: "failed", reason: "", away: true });
      return ended;
    }
    misses = offline = 0;
    if (a.output.state === "done") end({ state: "done", reason: "", done: a.output });
    else if (a.output.state === "expired") end({ state: "expired", reason: "" });
    else onCapture?.(a.output.capture);
    return ended;
  };
  const later = () => {
    if (ended) return;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => void poll(), everyMs);
  };
  /** The poll on its way, and the one asked for during it: over once both are. */
  let asking: Promise<void> = Promise.resolve();
  const poll = (): Promise<void> => {
    if (ended) return Promise.resolve();
    if (busy) {
      more = true;
      return asking;
    }
    return (asking = ask());
  };
  const ask = async (): Promise<void> => {
    if (timer) clearTimeout(timer);
    if (hubOffline()) {
      if (++offline > REMOTE_MCP_OFFLINE_POLLS) return end({ state: "failed", reason: "", away: true });
      return later();
    }
    busy = true;
    const since = lapsed;
    const a = await remoteMcpOauthPoll(flow);
    busy = false;
    if (ended || take(a)) return;
    if (a.ok) held = since;
    if (more) {
      more = false;
      return poll();
    }
    later();
  };
  /** Hands the hub a return: what is wrong with it, if anything, and whether the hub was never reached (`away`). */
  const hand = async (returned: string): Promise<{ said: string; away: boolean }> => {
    const taken = { said: "", away: false };
    if (ended) return taken;
    if (hubOffline()) return { said: t("settingsInline.setupKinds.pillCouldNotReachHub"), away: true };
    finishing++;
    const a = await remoteMcpOauthFinish(flow, returned).finally(() => finishing--);
    if (ended) return taken;
    // Refused: what is wrong with the address, the sign-in still waiting; or a code the hub did trade and fail on, the
    // sign-in over. The poll tells them apart, and is waited for: nothing is said of the address of one that has ended.
    if (!a.ok) {
      const asked = poll();
      if (a.reason) await asked;
      return ended ? taken : { said: a.reason || t("settingsInline.setupKinds.pillCouldNotReachHub"), away: !a.reason };
    }
    misses = offline = 0;
    // Done or run out ends the wait; `pending` is a finish already under way (the vendor's own return): keep waiting.
    take(a);
    return taken;
  };
  /**
   * Hands over a return the app took itself, whose page keeps no copy: held while the line is down, for as long as the
   * sign-in is waited on, and one that did not reach the hub sent again, three times in all. The hub takes it once; one it
   * refused it would refuse again.
   */
  const handCaught = async (returned: string): Promise<string> => {
    for (let tries = 0; ; ) {
      if (!hubOffline()) tries++;
      const { said, away } = await hand(returned);
      if (!away || tries >= 3) return said;
      await pause(everyMs);
    }
  };
  const finish = async (returned: string, caught = false): Promise<string> => (caught ? handCaught(returned) : (await hand(returned)).said);
  const cancel = () => {
    if (ended) return;
    end({ state: "cancelled", reason: "" });
    void remoteMcpOauthCancel(flow);
  };
  const state = bouncing.get(flow);
  bouncing.delete(flow);
  if (state) {
    let came = false;
    unbounce = onOauthBounceCallback((returned) => {
      // Said twice (the channel, and the tab that opened the page), finished once.
      if (came || oauthStateOf(returned) !== state) return;
      came = true;
      void handCaught(returned);
    });
  }
  // The line back: what the vendor sent meanwhile is asked for at once, not at the next poll.
  if (typeof status === "function" && typeof link === "function")
    unwatch = runWithOwner(null, () =>
      createRoot((dispose) => {
        const lineNow = () => (lineIsDown(status()) ? 0 : link());
        let last = untrack(lineNow);
        createEffect(lineNow, (now) => {
          const back = now !== last && now !== 0;
          last = now;
          if (back) void poll();
        });
        return dispose;
      }),
    );
  later();
  return { done, poke: () => void poll(), finish, cancel };
}

/**
 * Wakes a waiting sheet when the hub's callback page says the vendor sent the member back: a message from the tab it
 * opened (same origin alone) or on the shared channel. Returns what stops listening.
 */
export function onRemoteMcpCallback(poke: () => void): () => void {
  const w = globalThis as unknown as { location?: { origin?: string }; addEventListener?: Window["addEventListener"]; removeEventListener?: Window["removeEventListener"] };
  const origin = w.location?.origin;
  const onMessage = (ev: MessageEvent) => {
    if (ev.origin === origin && obj(ev.data).type === REMOTE_MCP_MESSAGE) poke();
  };
  w.addEventListener?.("message", onMessage as EventListener);
  let channel: BroadcastChannel | undefined;
  try {
    channel = typeof BroadcastChannel === "function" ? new BroadcastChannel(REMOTE_MCP_CHANNEL) : undefined;
  } catch {
    channel = undefined;
  }
  if (channel) channel.onmessage = (ev: MessageEvent) => void (obj(ev.data).type === "callback" && poke());
  return () => {
    w.removeEventListener?.("message", onMessage as EventListener);
    channel?.close();
  };
}

// ------------------------------------------------------------------ an extension's setup (6.8)

/**
 * Reads the live checklist (the `integration.extension_pair` read, `step: "poll"`). `node`, with no `profile`: a new
 * browser's checklist on that machine, read before anything is connected there (the browsers it has).
 */
export async function pairPoll(integration: string, profile?: string, node?: string): Promise<Answer<PairStatus>> {
  const a = await ask<unknown>("integration.extension_pair", { integration, step: "poll", ...(profile ? { profile } : {}), ...(node && !profile ? { node } : {}) });
  if (!a.ok) return a;
  const o = obj(a.output);
  const s = obj(o.kind === "pair_status" ? o : (o.status ?? o));
  const out: { ok: true; output: PairStatus } = {
    ok: true,
    output: {
      helper_installed: s.helper_installed === true,
      daemon_running: s.daemon_running === true,
      extension_connected: s.extension_connected === true,
      paired: s.paired === true,
      browsers: arr(s.browsers).map((b) => {
        const r = obj(b);
        return { name: str(r.name), paired: r.paired === true, app: str(r.app) || undefined, browser_id: str(r.browser_id) || undefined, online: typeof r.online === "boolean" ? r.online : undefined };
      }),
      paired_ids: Array.isArray(s.paired_ids) ? s.paired_ids.map(str).filter(Boolean) : undefined,
      detected_browsers: arr(s.detected_browsers).map(str).filter(Boolean),
      reason: str(s.reason) || undefined,
    },
  };
  noteBrowsers(integration, out.output.browsers ?? []);
  return out;
}

/**
 * The screen's proof that it is on the machine (Ruling 44), where the app can read it (the desktop app). Without it
 * the hub turns a step that needs the member at the machine away, and the sheet says to open Pill there.
 */
export async function hostProof(): Promise<string> {
  const g = globalThis as { __pillHostProof?: () => string | Promise<string | undefined> | undefined };
  try {
    return str(await g.__pillHostProof?.());
  } catch {
    return "";
  }
}

/** What a step answered, as the sheet reads it: done; the link put on the host's clipboard; or one for "Copy link". */
export type PairAnswer = { ok: true; copiedOnHost: boolean; linkWaiting: boolean; expiresAt?: number } | { ok: false; reason: string };

/** The link a `start` returned for this screen's own "Copy link" (Ruling 44's fallback): held here, never handed out. */
let pairLink: { link: string; until: number } | null = null;

/**
 * A step of an extension's setup (`open_store`, `start`, `test`, `revoke`, `cancel`). A `start` whose link the
 * machine put on its own clipboard answers `copiedOnHost`; one it could not answers `linkWaiting`, and the link stays
 * here for `copyPairLink`, which is the only thing that ever reads it. One refused gives the reason without what the
 * hub puts before it (`HUB_SAYS`), so a screen reads the hub's or the machine's own sentence.
 */
export async function pairStep(integration: string, step: PairStep, extra: { profile?: string; browser?: string; browser_id?: string; replace_browser_id?: string; all?: boolean; remove_helper?: boolean } = {}): Promise<PairAnswer> {
  // A link this screen holds that still works is the one copied again: a second "Copy link" makes no new one.
  if (step === "start" && !extra.replace_browser_id && pairLink && pairLink.until > Date.now()) return { ok: true, copiedOnHost: false, linkWaiting: true, expiresAt: pairLink.until };
  // This machine's proof, to this machine's own hub alone (`hubIsHereSoon`): never to another hub the page is connected
  // to, and never on a guess before the workspace has loaded.
  const proof = (step === "start" || step === "open_store") && (await hubIsHereSoon()) ? await hostProof() : "";
  const a = await call<Record<string, unknown>>("integration.extension_pair", { integration, step, ...extra, ...(proof ? { host_proof: proof } : {}) });
  if (!a.ok) return { ok: false, reason: a.reason.replace(HUB_SAYS, "") };
  const o = a.output;
  if (str(o.kind) === "sign_in_link" && str(o.link)) {
    const until = Number(o.lapses_at ?? 0) || Date.now() + 300_000;
    pairLink = { link: str(o.link), until };
    return { ok: true, copiedOnHost: false, linkWaiting: true, expiresAt: until };
  }
  pairLink = null;
  return { ok: true, copiedOnHost: step === "start", linkWaiting: false, expiresAt: Number(o.expires_at ?? 0) || undefined };
}

/**
 * Puts the waiting pairing link on this screen's clipboard. Never shown or logged; held only until it runs out, the
 * browser pairs or the sheet closes (`dropPairLink`), so a second press copies the same link.
 */
export async function copyPairLink(): Promise<boolean> {
  const held = pairLink;
  if (!held || held.until <= Date.now()) {
    pairLink = null;
    return false;
  }
  try {
    await navigator.clipboard.writeText(held.link);
    return true;
  } catch {
    return false;
  }
}

/** Lets a waiting link go without copying it (the sheet closed, or a new link was asked for). */
export const dropPairLink = (): void => void (pairLink = null);

// ------------------------------------------------------------------ custom plugins (5.3, 7.3)
// The `integration.plugin_*` commands are not on every hub yet. A hub without them refuses the name itself ("unknown
// variant `integration.plugin_check`, …"): that refusal is turned into `PLUGINS_NOT_HERE`, so a screen says plugins
// cannot be added on this hub rather than blaming the file or its path.

/** The reason a plugin call carries when the hub has no plugin commands at all. */
export const PLUGINS_NOT_HERE = "plugins-not-here";

/**
 * Whether a refusal says the hub does not know the command `name`, as opposed to refusing what it was given. A hub says
 * so of the name itself, first (`unknown variant \`<name>\`, …`, or `\`<name>\`: unknown command`). serde says "unknown
 * variant" of a value in a plugin's file too (`… triggers_none_reason: unknown variant \`later\`, …`): that is the
 * file's fault, never the hub's age.
 */
export function unknownCommand(reason: string, name: string): boolean {
  const said = reason.trim();
  const of = `\`${name}\`: `;
  const rest = said.startsWith(of) ? said.slice(of.length) : said;
  return rest.startsWith(`unknown variant \`${name}\``) || /^(?:unknown|no such) command\b/i.test(rest);
}

async function pluginCall<T = Record<string, unknown>>(name: string, args: Record<string, unknown>): Promise<Answer<T>> {
  const a = await call<T>(name, args);
  return !a.ok && unknownCommand(a.reason, name) ? { ok: false, reason: PLUGINS_NOT_HERE } : a;
}

/**
 * What `integration.plugin_check` answers. The answer's own `kind` is its tag (`integration_plugin_checked`), so the
 * plugin's kind is `plugin_kind` (`cli` or `mcp`); `kind` is read only from a hub that said it there.
 */
export interface PluginChecked {
  id?: string;
  name?: string;
  plugin_kind?: string;
  kind?: string;
  category?: string;
  subcategory?: string;
  program?: string;
  summary?: string;
  file?: string;
  /** `sha256:` of the text checked: passed back to Add, which refuses a file that changed since. */
  manifest_sha256?: string;
  /** What it runs (`PluginExecution`), read with `readRuns`. */
  execution?: unknown;
  /** Its icon's SVG, where its manifest names one: shown before it is added. */
  icon_svg?: string;
}

/** Checks a plugin's file on a machine: what it would add, or why not. */
export const pluginCheck = (file: string, node: string) => pluginCall<PluginChecked>("integration.plugin_check", { file, node });
/** Adds it, pinned to the hash its check answered (where the hub said one): a file changed since is refused. */
export const pluginAdd = (file: string, node: string, manifestSha256?: string) =>
  pluginCall<{ id?: string }>("integration.plugin_add", { file, node, ...(manifestSha256 ? { manifest_sha256: manifestSha256 } : {}) });
export const pluginApprove = (plugin: string) => pluginCall("integration.plugin_approve", { plugin });
export const pluginRemove = (plugin: string) => pluginCall("integration.plugin_remove", { plugin });

/** Whether the hub's catalog lists the member's plugins at all (a hub without plugins sends no `plugins`). */
export function useListsPlugins(): () => boolean | undefined {
  const c = catalogState();
  c.load();
  return () => {
    // `listsPlugins` is set by `readCatalogAnswer` where the answer carries a `plugins` list (the parent's catalog
    // section); an answer without the field is read as not listing them.
    const a = c.answer() as (CatalogAnswer & { listsPlugins?: boolean }) | null;
    return a ? a.listsPlugins === true : undefined;
  };
}

// ------------------------------------------------------------------ routines (7.5)
// A routine from a trigger is a `when: { kind: "integration_trigger" }` routine (`IntegrationTriggerWatch`,
// proto/src/routine_script.rs): the integration, the one profile it watches, and the trigger.

/** Whether the app may offer to make one: a hub from before such routines refuses them, and never says this. */
export const triggerRuntime = (): boolean => hasFeature("integration_trigger_routines");

/** The profile a routine names of an integration that has none (`DEFAULT_PROFILE`, proto/src/integrations_exec.rs). */
export const NO_PROFILE = "default";

/** How a check's ending is read (`GateMode`): it printed something, or it exited with 0. */
export type GoesAhead = "output" | "exit_code";

/** The interpreter a script names on its first line (`#!/usr/bin/env bash` is `bash`), else `bash`. */
export function interpreterOf(script: string): string {
  const first = /^#!\s*(\S+)(?:\s+(\S+))?/.exec(script.trimStart());
  if (!first) return "bash";
  const prog = first[1]!.endsWith("/env") && first[2] ? first[2] : first[1]!;
  return prog.split("/").pop() || "bash";
}

/**
 * `routine.create`'s arguments for a routine from a trigger: its scope (a project, or the workspace), the trigger of the
 * one `profile` it watches (an id; `NO_PROFILE` where the integration has none), a turn with what to do, settings that
 * never end, and, with a check, a gate (`RoutineGate { script, mode }`) that waits for the member's approval in Inbox
 * before it ever runs.
 */
export function routineArgs(a: { integration: string; profile: string; trigger: string; name: string; project?: string; text: string; script?: string; goesAhead?: GoesAhead }): Record<string, unknown> {
  const script = a.script?.trim() ? a.script : "";
  return {
    scope: a.project ? { kind: "project", project: a.project } : { kind: "workspace" },
    name: a.name,
    when: { kind: "integration_trigger", integration_id: a.integration, profile_id: a.profile, trigger_id: a.trigger },
    does: { kind: "turn", text: a.text },
    settings: { ends: { kind: "never" } },
    ...(script ? { gate: { script: { kind: "inline", interpreter: interpreterOf(script), content: script }, ...(a.goesAhead === "exit_code" ? { mode: "exit_code" } : {}) } } : {}),
  };
}

/** Makes a routine from a trigger. */
export const routineFromTrigger = (a: Parameters<typeof routineArgs>[0]): Promise<Answer> => call("routine.create", routineArgs(a));

// ------------------------------------------------------------------ a suggestion declined (8.1)

/**
 * Keeps on a thread that the member said Not now to these integrations there (8.1), so every screen shows it and none is
 * offered there again. Silent: no message of theirs, no turn of the agent's, and nothing said of how it went (the card is
 * put away on this device already). A hub that does not keep it is sent nothing.
 */
export async function declineSuggestion(thread: string, integrations: readonly string[]): Promise<void> {
  if (integrations.length && suggestDismissOffered()) await call("integration.suggest_dismiss", { thread, integrations: [...integrations] });
}

// ------------------------------------------------------------------ a pull request card (NI-W2)

/** What `integration.pr_refresh` answers: the pull request deliverable, its newest revision, and the snapshot it holds. */
export interface PrRefreshOutput {
  deliverable?: string;
  revision?: string;
  revision_number?: number;
  changed?: boolean;
  snapshot?: unknown;
}

/** What `integration.pr_action` answers: done, the ask settled when one was named, the snapshot after it. */
export interface PrActionOutput extends PrRefreshOutput {
  action?: "approve" | "request_changes" | "merge";
  ok?: boolean;
  outward_action?: string;
  settled?: boolean;
  merge_sha?: string | null;
}

/**
 * One action on a pull request, as the member takes it: on its deliverable, or on an ask's part that pins it (`ask`,
 * `part`, the pinned `deliverable` it acts on, and the ask's revision as drawn, `expect_rev`). Each names the head it
 * was read at (`head_sha`), so the hub refuses it once newer commits landed.
 */
export interface PrActionArgs {
  deliverable?: string;
  ask?: string;
  part?: string;
  action: "approve" | "request_changes" | "merge";
  comment?: string;
  merge_method?: "squash" | "merge" | "rebase";
  head_sha?: string;
  expect_rev?: number;
}

/** Reads a pull request again from its forge (by its deliverable, or an ask's part that pins it): a new revision when it changed. */
export const prRefresh = (a: { deliverable: string } | { ask: string; part: string }) => call<PrRefreshOutput>("integration.pr_refresh", { ...a });

/** Approves a pull request, requests changes on it, or merges it. The hub's refusal comes back as its own words. */
export const prAction = (a: PrActionArgs) => call<PrActionOutput>("integration.pr_action", { ...a });
