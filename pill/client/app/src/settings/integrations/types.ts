// Settings → Integrations (INTEGRATIONS_UNIFIED_SPEC, Wave B): the shapes the screens are drawn from.
//
// Two halves. What a manifest says (`RawManifest`, as the hub's `integration.catalog` serves it and as the bundled
// roster keeps it), read once into an `Entry`, the catalog's row as section 3 of the spec has it. And what the member
// has (`ConnectionRow`, `ProfileRow`, `AccessPolicyRow`, `ThreadGrantRow`, `AccessRequestRow`), the record's rows as
// `pill/crates/proto/src/integrations.rs` serializes them. Nothing secret is in any of them: a key goes through the
// sealed channel (`integration.profile_secret_set`) and never into a row, a store or a log.
//
// The wire is Track 1's, locked on waves/active #13134: the sync store's core kinds `integration_connection`,
// `integration_profile`, `integration_access` (keyed `<project id or "home">/<integration_id>`) and
// `integration_thread_grant`, and the open kind `integration_access_request`, each of the others keyed by `id`; the
// catalog read (`integration.catalog` answers `{ entries, node_capabilities }`, read in `api.ts`, which also holds
// `CatalogEntryWire` and `NodeCapabilities`); and the owner-only calls that answer in `done.output`.

import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

/** A level, as the record names it (`CapabilityTier`). */
export type Level = "read_only" | "standard" | "admin";
export const LEVELS: readonly Level[] = ["read_only", "standard", "admin"];

/** The ten kinds of sign-in (6.2), plus `providers` where a manifest lists several ways in (6.4). */
export type AuthKind = "none" | "oauth_pkce" | "device_code" | "api_key_guided" | "session_vault" | "remote_mcp_oauth" | "browser_session" | "qr_code" | "local_permission" | "extension_pair";
export const AUTH_KINDS: readonly AuthKind[] = ["none", "oauth_pkce", "device_code", "api_key_guided", "session_vault", "remote_mcp_oauth", "browser_session", "qr_code", "local_permission", "extension_pair"];

/** The eight categories, everyday things first (3.1, 6.7). */
export type CategoryId = "everyday_personal" | "files_documents" | "web_media_design" | "projects_tasks" | "business_finance" | "security_privacy" | "research_data" | "software_cloud";

/** Where it comes from: open source (a CLI or an MCP server), a vendor's hosted MCP server, or the member's own plugin. Only the member's own carries a chip (Custom). */
export type Tier = "cli" | "mcp" | "remote" | "plugin";

// ------------------------------------------------------------------ a manifest, as written

/** One option of a `select` field (6.6). */
export interface RawOption {
  value: string;
  label: string;
  hint?: string;
  /** Other inputs this choice moves, by name. */
  set?: Record<string, string | number>;
  /** Named parts a page's address may use: `{site.app}`. */
  vars?: Record<string, string>;
}

/** A field or a secret a sign-in asks for (6.6 `Field`, `Secret`). */
export interface RawInput {
  name: string;
  label?: string;
  type?: "text" | "email" | "url" | "host" | "select";
  default?: string;
  placeholder?: string;
  hint?: string;
  pattern?: string;
  required?: boolean;
  code?: boolean;
  options?: RawOption[];
  none?: string;
  port?: { name: string; default?: number | string; env?: string };
  create_url?: string;
  create_label?: string;
  create_note?: string;
  /** The vendor's own names for what to tick, by level. */
  permissions?: Partial<Record<Level, string[]>>;
  min?: number;
}

export interface RawStore {
  browser: string;
  name: string;
  label: string;
  url: string;
}

/** What an extension's setup is drawn from (6.8). */
export interface RawExtensionPair {
  extension_name?: string;
  stores_label?: string;
  stores?: RawStore[];
  enable_instructions?: string;
  pair_instructions?: string;
  pair_note?: string;
  pair_ttl_secs?: number;
  verify_poll_ms?: number;
  test_note?: string;
  trust_disclosure?: string[];
}

/** One step taken at the vendor before signing in: its line, a value to copy into the vendor's page, and a page to open. */
export interface SetupStepItem {
  text: string;
  copy?: string;
  url?: string;
}

/** One way in: the whole `auth` where there is one, or one of `providers[]`. */
export interface RawWay {
  id?: string;
  name?: string;
  note?: string;
  flow?: AuthKind | string;
  fields?: RawInput[];
  secrets?: RawInput[];
  preset?: Record<string, string | number>;
  os_permissions?: string[];
  requires_integrations?: string[];
  /** For `qr_code`: where on the phone the code is scanned ("In WhatsApp, open Linked Devices…"), said under the QR. */
  scan_hint?: string;
  /** What each level lets agents do, in words (`auth.permissions`). The scopes a sign-in asks for are never drawn. */
  permissions?: Partial<Record<Level, string[]>>;
  vault?: { unlock_ttl_secs?: number; session_env?: string };
  extension_pair?: RawExtensionPair;
  account_from?: string;
  /**
   * A hosted MCP server's own sign-in (`auth.remote_mcp_oauth`): the member's own client, where it pins its redirect or
   * has a loopback address of its own to fall back to, and what holds a Read-only grant to reading (left out:
   * `tool_annotations`, the hub's default).
   */
  remote_mcp_oauth?: { registration?: string; client_id?: string; redirect_uri?: string; fallback_redirect_uri?: string; read_only_enforcement?: "tool_annotations" | "oauth_scopes" | "both" };
  /** A hosted MCP server's API key (`auth.remote_mcp_api_key`): `allow_custom_host`, its server is the member's own. */
  remote_mcp_api_key?: { allow_custom_host?: boolean };
  /** `oauth_pkce`'s endpoints, as a plugin's own manifest gives them (the built-ins' roster says `hub_signin` instead). */
  oauth?: { authorize_url?: string; discovery_url?: string; broker_url?: string; token_env?: string; client_id?: string; redirect?: string; fallback_redirect_uri?: string };
  /** The roster's word for `oauth.redirect`: `loopback` pins the pasted-back loopback address, `broker` is Pill's own client (`oauth.broker_url`). */
  oauth_redirect?: string;
  /** The roster's word for `oauth.fallback_redirect_uri`. */
  oauth_fallback?: string;
  login_args?: string[];
  /** `oauth_pkce`: the program waits for the code its page shows (`gcloud`); the member pastes it into the live sign-in. */
  login_stdin_code?: boolean;
  /**
   * The program's second step, given the code its page shows in its one `{code}`: under `oauth_pkce` the only way to
   * finish (`firebase login <code>`); under `device_code` for a page approved away from the profile's machine, where
   * the first step cannot finish by itself (`flyctl auth login --code <code>`).
   */
  login_complete_args?: string[];
  /** It signs in to AWS IAM Identity Center (`auth.aws_sso`): the manifest's own object from a hub, `true` in the roster. */
  aws_sso?: boolean | Record<string, unknown>;
  /** For `device_code`: the tool shows a page to approve on and no code to type there (Fly.io, Netlify, Heroku). */
  login_url_only?: boolean;
  /** For `device_code`: the service takes the approval only from the network the profile's machine is on (Heroku). */
  login_same_network?: boolean;
  /** The hub signs this way in itself (`oauth_pkce` with a `token_env`), a CLI's or a `stdio_mcp` server's alike: the program gets what the hub hands its machine. */
  hub_signin?: boolean;
  /**
   * A built-in's one-click way in (`auth.local_secret_import`): the machine reads its one secret itself, read-only, from
   * an app signed in there, and keeps it sealed; the sheet never sees it (`profileSecretImport`).
   */
  local_secret_import?: string;
  /** Telegram's own sign-in (`auth.telegram_auth`): the machine signs in itself, by a QR or a phone number and code. */
  telegram_auth?: { modes?: string[] };
  /** The systems this way in works on (`macos`, `linux`, `windows`); left out, every one the integration runs on. */
  os_support?: string[];
  /** Another integration recommended over this way in (`auth.providers[].instead`): `says` is one whole sentence. */
  instead?: { readonly id: string; readonly says: string };
  /** The other built-ins' connected profiles this way is set up from in one click (`auth.providers[].import_from`). */
  import_from?: RawImport[];
  /** Its own steps at the vendor before signing in, in place of the integration's (Calendar & Contacts' Google). */
  setup_steps?: SetupStepItem[];
}

/** One such source: this way's value, and the other's it is copied from. A secret is named, never sent here. */
export interface RawImport {
  integration_id: string;
  /** The way in its profile signs in with; none where its integration has one. */
  provider_id?: string;
  fields?: Record<string, string>;
  /** The secrets' names (the roster), or each with the other's name (the hub's manifest). */
  secrets?: string[] | Record<string, string>;
  /** Said where the vendor refuses what was copied: it may have been made for less than this way needs. Of an OAuth client, said while its page waits. */
  scope_mismatch_hint?: string;
}


export interface RawAuth extends RawWay {
  providers_label?: string;
  providers?: RawWay[];
  /** The way a profile kept from before `providers` were given signs in with (it names none). */
  legacy_provider?: string;
}

export interface RawTrigger {
  id: string;
  name: string;
  kind?: "stream" | "poll" | string;
  poll_interval_secs?: number;
  description?: string;
  /** Only for a live subscription, never a routine: Settings, which lists what a routine can wait on, leaves it out. */
  subscription_only?: boolean;
  /** Whether a routine on it may have a check (`RoutineGate`) read its events first. Left out means yes, as the hub reads it: it refuses one only on `false`. */
  filter_script_supported?: boolean;
  /** What it may be narrowed by, by name (the roster keeps the required ones alone). */
  params?: Record<string, { required?: boolean }>;
}

export interface RawManifest {
  id: string;
  name: string;
  display_name?: string;
  summary?: string;
  about?: string;
  instead?: { id: string; says: string };
  aliases?: string[];
  tags?: string[];
  category?: string;
  subcategory?: string;
  tier?: "open_source_cli" | "open_source_mcp" | "official_remote_mcp" | "custom" | string;
  license?: string;
  upstream_repo?: string;
  binary_name?: string;
  setup_note?: string;
  setup_url?: string;
  setup_label?: string;
  setup_steps?: Array<{ text: string; copy?: string; url?: string }>;
  tips?: Array<{ title: string; text: string }>;
  /** The folder it was read from (the bundled roster's), which is its catalog id. */
  folder?: string;
  runtime?: {
    mode?: string;
    command?: string;
    remote_mcp_url?: string;
    os_support?: string[];
    execution_locality?: string;
    /** Its machine's sandbox does not hold it: an MCP server whoever calls it, a command-line tool's triggers alone. */
    unconfined?: boolean;
    capability_tiers?: Level[];
    per_machine?: boolean;
    proxy_allowed?: boolean;
    /**
     * No call of it reaches the network, as the hub judges it: a machine that holds offline calls alone lets it in. Left
     * out by a hub from before it said so, and by the bundled roster.
     */
    offline?: boolean;
    /** A call from another machine or a sandbox runs at most at this level, whatever the grant (GitLab: read-only). */
    proxy_max_tier?: Level;
  };
  /** How its program gets onto a machine: `system_binary` is one Pill never downloads. */
  install?: { strategy?: string };
  triggers?: RawTrigger[];
  auth?: RawAuth;
  /** `account_fields`: by way in, the values a profile's own files are written with that name its account. */
  profiles?: { multi_profile?: boolean; config_dir_scope?: string; account_fields?: Record<string, string[]> };
  /** A member's own plugin (`kind: "plugin"` in the hub's answer). */
  plugin?: boolean;
  /**
   * Its agents may make servers and attach them as Agent-Managed sandboxes (`agent_hints.agent_managed_node.supported`,
   * trimmed to this flag by the roster; a hub that says it, read the same).
   */
  agent_managed_node?: boolean;
}

// ------------------------------------------------------------------ the catalog, as the screens read it

export interface Category {
  id: CategoryId;
  /** As the app says it. */
  name: string;
  /** In English, whatever the app speaks: a search finds it by either. */
  en: string;
  groups: Array<{ id: string; name: string; en: string }>;
}

export interface Trigger {
  id: string;
  name: string;
  how: "stream" | "poll";
  /** Seconds between checks, for `poll`. */
  every?: number;
  /** It runs only for one repository, chat or the like, which a routine must name. */
  asks?: boolean;
  /** It polls a tool of an MCP server, which only a hub that says `integration_mcp_triggers` runs. */
  tool?: boolean;
  /** Its events go to the agent whole: a routine on it takes no check. */
  whole?: boolean;
}

/** One step of an entry's setup, as its manifest wrote it: `copy`, a value to copy there; `url`, its page, checked where it is drawn. */
export interface SetupStepItem { text: string; copy?: string; url?: string }

/** One entry of the catalog (section 3): what a row, a page and a sheet read. */
export interface Entry {
  /** The catalog id: the manifest's folder, never changed by a rename (4.1 rule 6). */
  id: string;
  /** The manifest's own id (`dev.pill.github`). */
  manifestId: string;
  /** What a member reads: `display_name ?? name`, in the app's language where it is no name of a brand's. */
  name: string;
  line: string;
  /** The name and line as the manifest has them, in English: what is kept, compared or told an agent, and searched too. */
  en?: { name: string; line: string };
  cat: CategoryId;
  group?: string;
  tier: Tier;
  auth: AuthKind | "providers";
  runs: {
    /** The tool's own name, where the entry is named by its job. */
    name?: string;
    program?: string;
    by?: string;
    license?: string;
    source?: string;
    /** A vendor's hosted server (`mcp.notion.com`). */
    host?: string;
    /** Its server is the member's own, at the address each profile gives (`allow_custom_host`): no vendor host. */
    customHost: boolean;
    /** How its program gets onto a machine (`install.strategy`), where the manifest says. */
    strategy?: string;
  };
  aliases: string[];
  tags: string[];
  /** The levels it offers, in order; [] where there is no account. */
  levels: Level[];
  triggers: Trigger[];
  /** The systems it runs on, where not all: "macOS", "Linux", "Windows". */
  os?: string[];
  about?: string;
  instead?: { id: string; says: string };
  /** Each profile keeps its own machine (a browser is on one computer). */
  perMachine: boolean;
  /**
   * The owner's "Other machines and sandboxes" switch is drawn for it (Rulings 36, 42): every entry a machine runs. On by
   * default; off only where its connection says `proxy_allowed: false`.
   */
  proxyOptIn: boolean;
  /** Other machines and sandboxes reach it by default: always true, a manifest can no longer shut it (hub `Entry::proxy_allowed`). */
  proxyAllowed?: boolean;
  /** Runs on the machine that keeps it and nowhere else. */
  local: boolean;
  setup: RawAuth;
  setupNote?: string;
  /** Its setup page, as written: checked where it is drawn (`setupHref`). */
  setupUrl?: string;
  /** What the link to it says, where its site does not tell what opens. */
  setupLabel?: string;
  setupSteps: string[];
  /** The same steps with what each gives to copy and the page it opens, for the sign-in sheet's numbered guide. */
  setupStepItems: SetupStepItem[];
  plugin: boolean;
  /** Its agents may attach servers they make as Agent-Managed sandboxes: its profiles offer "Agent-managed sandboxes". */
  agentManagedNode: boolean;
  /** The manifest it came from, for what a screen needs that the entry does not carry. */
  raw: RawManifest;
}

// ------------------------------------------------------------------ the record's rows

/** `IntegrationPlace`: a project, or Personal & Home. */
export type Place = { kind: "home" } | { kind: "project"; project: string };

export type VaultState = { state: "locked" } | { state: "unlocked"; until_ms?: number };

/**
 * A profile's sign-in as the record keeps it (IH-1): `missing_binary` (its tool is not on its machine) and `unreachable`
 * (two checks in a row failed on the network or the service) join the five before them. Only `ok` and `unreachable` are
 * usable; only `ok` is ever said to be signed in.
 */
export type ProfileAuthState = "ok" | "expired" | "locked" | "permission_revoked" | "unchecked" | "missing_binary" | "unreachable";

/** Every `ProfileAuthState`, in the record's order. */
export const PROFILE_AUTH_STATES: readonly ProfileAuthState[] = ["ok", "expired", "locked", "permission_revoked", "unchecked", "missing_binary", "unreachable"];

export interface GitProfileConfig {
  forge: string;
  clone_mode?: "https" | "ssh";
  ssh_key_summary?: string;
  prs_enabled?: boolean;
  base_url?: string;
  legacy_git_account?: string;
  declined_places?: Place[];
}

/** `IntegrationConnectionRow`. */
export interface ConnectionRow {
  id: string;
  integration_id: string;
  tier?: string;
  default_node_id?: string;
  way?: string;
  vault_state?: VaultState;
  enabled?: boolean;
  proxy_allowed?: boolean;
  /** When the connection was last tested (Wave B-API), in milliseconds. */
  last_tested_at?: number;
  created_at?: number;
  updated_at?: number;
  rev?: number;
}

/** `IntegrationProfileRow`. */
export interface ProfileRow {
  id: string;
  integration_id: string;
  name: string;
  slug: string;
  account_label?: string;
  host?: string;
  node_id?: string;
  capability_tier?: Level;
  auth_state?: ProfileAuthState;
  auth_reason?: string;
  git_config?: GitProfileConfig;
  provider?: string;
  /**
   * What was typed that is not secret, by input name. A paired browser keeps its binding here (`browser_id`,
   * `browser_app`, `browser_name`: Track 1's `BOUND_BROWSER_FIELDS`); whether it answers is never on the row.
   */
  fields?: Record<string, string>;
  /** When its sign-in was last tested (Track 1: `integration.profile_test` → `profile_checked`), in milliseconds. */
  last_tested_at?: number;
  /** Its agents attach servers they make as Agent-Managed sandboxes without asking first (`false` or left out: ask). */
  allow_agent_managed_nodes?: boolean;
  /** The health checks' own marks (IH-1, all additive): failures in a row, the open incident and the one told. */
  health_consecutive_failures?: number;
  health_incident_epoch?: number;
  health_notified_epoch?: number;
  /** When the open incident began, in milliseconds. */
  health_incident_at?: number;
  /** When a check last passed, in milliseconds. */
  health_last_ok_at?: number;
  /** Why the last check failed, as the check said it; cleared once one passes. */
  last_health_error?: string;
  rev?: number;
}

export interface ProfileGrant {
  profile: string;
  max_capability_tier?: Level;
  from_git_account?: string;
}

/** `IntegrationAccessPolicy`, keyed `<place>/<integration>`. */
export interface AccessPolicyRow {
  place: Place;
  integration_id: string;
  all_profiles?: boolean;
  max_capability_tier?: Level;
  profiles?: ProfileGrant[];
  runtime?: unknown;
  rev?: number;
}

/** `IntegrationThreadGrant`: Allow once. */
export interface ThreadGrantRow {
  id: string;
  thread: string;
  place: Place;
  integration_id: string;
  profile?: string;
  max_capability_tier?: Level;
  expires_at: number;
  request?: string;
}

export type AccessDecision = "grant_to_project" | "allow_once" | "deny";

/** `IntegrationAccessRequestRow`. */
export interface AccessRequestRow {
  id: string;
  thread: string;
  place: Place;
  integration_id: string;
  profile?: string;
  all_profiles?: boolean;
  requested_tier: Level;
  asked_tier: Level;
  reason?: string;
  blocking?: boolean;
  state?: "open" | "answered";
  decision?: AccessDecision;
  answered_at?: number;
  grant?: string;
  created_at?: number;
}

/** What one of the member's own plugins runs (`PluginExecution`): read before it is added and approved. */
export interface PluginRuns {
  /** `cli`, `stdio_mcp` or `remote_mcp`. */
  mode: string;
  command?: string;
  /** Arguments always passed first. */
  args: string[];
  /** A hosted server's address; of several behind one sign-in, the first. */
  remote_mcp_url?: string;
  /** Every address of several servers behind one sign-in, each sent it; none for one server. */
  remote_mcp_servers?: string[];
  /** What the manifest gives each setup field a hosted server's address names; none from a hub that does not say it. */
  remote_mcp_values?: PluginSetupValue[];
  /** Variables set on every run. */
  env_overrides: Record<string, string>;
  /** Variables a way in sets on every run of its own profiles, by the way's id. Their names are in `extra_envs` too. */
  provider_env_overrides?: Record<string, Record<string, string>>;
  /** Other machines may call it through its own: always true from the hub; the owner's off is on its connection. */
  proxy_allowed: boolean;
  /**
   * Kept to its own machine (`local_host_only`): a call from elsewhere runs on that machine through Pill, an MCP server
   * there unconfined (Pill's MCP bridge), never moved to the caller's.
   */
  local_host_only: boolean;
  /** It runs on a Mac alone (`macos_node_only`); this and the three after it: none from a hub that does not say it. */
  macos_node_only?: boolean;
  /** The files and folders of the machine's own it uses outside its own (`permissions.files`), as written. */
  files?: string[];
  /** What macOS has to permit it (`permissions.os_permissions`), by id: `full_disk_access`. */
  os_permissions?: string[];
  /** Its machine's sandbox does not hold it: an MCP server whoever calls it, a command-line tool's triggers alone. */
  unconfined?: boolean;
  /** The hosts a run from another machine may reach (`permissions.network`). */
  network_hosts: string[];
  /** The ports besides 443 such a run may reach (`runtime.egress_ports`); none from a hub that does not say it. */
  egress_ports?: PluginEgressPort[];
  /** The machine's own programs such a run may start (`runtime.exec_helpers`); none from a hub that does not say it. */
  exec_helpers?: string[];
  /** No call of it reaches the network, as the hub judges it (a built-in's `runtime.offline`). */
  offline?: boolean;
  /** `python`: the Python a uv install's manifest pins; none for the default, or from a hub that does not say it. */
  install?: { strategy: string; version?: string; package?: string; downloads: { platform: string; url: string; sha256?: string }[]; constraints: string[]; python?: string };
  triggers: { id: string; name: string; kind: string; args: string[]; every_secs?: number }[];
  /** Its sign-in, check, sign-out, vault and extension steps: held to none of the blocklists agents are. */
  setup: { step: string; provider?: string; args: string[]; mcp_tool?: string }[];
  /** Files written into each profile's folder, by their path in it. */
  seed_files: string[];
  /** More variables each run is given that hold no secret, by name. */
  extra_envs: string[];
  /** The variables its secrets reach a run in, by name alone (their values never leave the keystore). */
  secret_envs: string[];
  /** What the manifest sets of each browser sign-in; none from a hub that does not say it. */
  sign_ins?: PluginSignIn[];
}

/** One port besides 443 a run from another machine may reach: the manifest's own, or the one a setup field gives. */
export interface PluginEgressPort {
  port?: number;
  /** The setup field that gives the port, by name; where `port` is none. */
  port_field?: string;
  /** Every port the manifest itself fills that field with. */
  default_ports: number[];
  /** How it is held to TLS: `tls` or `smtp_starttls`. */
  security: string;
}

/** What a manifest gives one setup field an address or a client names in braces: the only choices (`chosen`), or what fills it in. */
export interface PluginSetupValue {
  name: string;
  chosen: boolean;
  values: string[];
}

/** What a plugin's manifest sets of one browser sign-in, as written (never a secret); each left out where it is. */
export interface PluginSignIn {
  /** The way in it belongs to, where there are several. */
  provider?: string;
  /** It signs in to a hosted MCP server, whose addresses are found from it; else at the addresses here. */
  hosted: boolean;
  /** The page the browser opens; may name setup fields in braces (`setup_values`). None for a hosted server. */
  authorize_url?: string;
  /** Where its machine asks for the code to approve: a device sign-in's, which opens no `authorize_url`. */
  device_url?: string;
  /** Where the code, and the client's secret where it has one, are sent for the tokens. */
  token_url?: string;
  /** Where a device sign-in's token is sent as it is signed out. */
  revoke_url?: string;
  /** What the manifest gives each setup field named above. */
  setup_values: PluginSetupValue[];
  /** Added to the address the sign-in opens. */
  extra_params: Record<string, string>;
  /** The scopes asked for: one entry for every level (no `level`), or one a level; of none, the server's default, or whatever a hosted one lists. */
  scopes: { level?: string; scopes: string[] }[];
  /** How a hosted server's client is got: `dcr`, `cimd` or `byo_client`; none: found automatically. */
  registration?: string;
  client_id?: string;
  cimd_url?: string;
  redirect_uri?: string;
  /** `none`, `client_secret_post` or `client_secret_basic`. */
  token_endpoint_auth_method?: string;
  /** `tool_annotations`, `oauth_scopes` or `both`. */
  read_only_enforcement?: string;
  /** Read-only is refused where the server does not say what it granted. */
  require_granted_scope: boolean;
  token_audiences: string[];
  /** The hosts a hosted one may use besides the server's own (a `*.` as written); none from a hub that does not say it. */
  sign_in_hosts?: string[];
}

/** A member's own plugin, as the area lists it. */
export interface PluginRow {
  id: string;
  name: string;
  line: string;
  cat?: string;
  group?: string;
  aliases?: string[];
  type: "cli" | "mcp";
  program?: string;
  file?: string;
  node?: string;
  /** In test, approved, or kept but no longer passing its checks (`error`: removable, never approved). */
  state: "ok" | "test" | "error";
  /** Why it no longer passes its checks, where `state` is `error`. */
  error?: string;
  /** Who wrote it, where its file says (7.3 "From"). */
  written_by?: string;
  /** Where it came from: `file`, or a name. */
  from?: string;
  /** The most it may do (7.3 "Can do"). */
  level?: string;
  /** The levels its manifest offers, in order: what its Access sheet offers once it is approved. */
  levels?: Level[];
  /** `sha256:` of the manifest text the hub keeps (the owner's list alone). */
  manifest_sha256?: string;
  /** What it runs (the owner's list alone). */
  runs?: PluginRuns;
  /** Its icon's SVG, as the hub kept it when it was added (`icon_svg`): drawn as data (`iconParse.ts`), never as HTML. */
  iconSvg?: string;
}

// ------------------------------------------------------------------ machines

/** A machine as these screens need it. */
export interface Machine {
  id: string;
  name: string;
  /** "macOS", "Linux", "Windows", or "" when not known. */
  os: string;
  connected: boolean;
  /** False until the workspace's health has come: `connected` is then not known yet (`hostConnected`). */
  heard?: boolean;
  /** The hub's own machine. */
  hub: boolean;
  /** When it was last seen, in milliseconds, where known. */
  seen?: number;
  /** It holds a call from elsewhere in the OS's own sandbox (`integration_sandbox`; Ruling 42). */
  sandboxes: boolean;
  /** It has a screen the member sits at (no headless server): a QR, a store page, a browser. */
  screen: boolean;
  /** A cloud sandbox: none of the member's own files are on it. */
  cloud?: boolean;
}

// ------------------------------------------------------------------ an extension's setup (6.8)

export interface ConnectedBrowser {
  name: string;
  paired: boolean;
  app?: string;
  browser_id?: string;
  online?: boolean;
}

/** `ExtensionPairStatus`: the live checklist. */
export interface PairStatus {
  helper_installed: boolean;
  daemon_running: boolean;
  extension_connected: boolean;
  paired: boolean;
  browsers?: ConnectedBrowser[];
  /** The browsers whose pairing the helper keeps, open now or closed; left out where it does not say. */
  paired_ids?: string[];
  detected_browsers?: string[];
  reason?: string;
}

export type PairStep = "open_store" | "start" | "test" | "revoke" | "cancel";

// ------------------------------------------------------------------ state, in words

/**
 * The three states an integration's row says, on every screen: Connected (agents can use it), Needs attention (a fault
 * the member fixes) or Disconnected (nothing is broken, but it is not known to work: most cannot be used yet (`notYet`); one
 * that is only Unreachable, agents may still use). Why it is so ("Signed out", "Not installed", "Waiting for
 * approval") is said in the row's second line or on its page (`Health.status`, `Health.why`), never as the state itself.
 */
export const STATUS_WORD = {
  get connected(): string { return t("settingsInline.types.connected"); },
  get attention(): string { return t("settingsInline.types.attention"); },
  get disconnected(): string { return t("settingsInline.types.disconnected"); },
};
export type StatusWord = (typeof STATUS_WORD)[keyof typeof STATUS_WORD];

/**
 * The two rows that say none of the three, each a connection with no page left, only its Disconnect: one whose integration
 * has left the catalog (`REMOVED`), and one made before its integration was held back from it (`UNLISTED`). No integration
 * the catalog offers ever says either.
 */
export const RETIRED_WORD = (): string => t("settingsInline.types.retired");
export const UNLISTED_WORD = (): string => t("settingsInline.types.unlisted");

/** A labelled fact a page draws as a row of its own: "Last seen", "12 min ago". */
export interface Fact {
  name: string;
  value: string;
  line?: string;
}

/** A connection's or a plugin's state (section 4): one of the three words, whether it is a fault, why, and its fix. */
export interface Health {
  /** One of the three (or `RETIRED_WORD`, `UNLISTED_WORD`); "" only where there is no connection to speak of. */
  word: StatusWord;
  fault: boolean;
  why: string;
  /** One short line a page keeps under Status, where the word and the rows leave the member asking why. */
  line?: string;
  /** What `why` says, as rows ("Affects", "Machine" or "Machines", "Last seen"): a page draws these in the sentence's stead. */
  facts?: readonly Fact[];
  /** The browsers it is about, by name, where they do not answer: read as several backends' states are said together. */
  about?: readonly string[];
  /** The machines it is about, by name, where they or their browsers do not answer: said together as `about` is. */
  hosts?: readonly string[];
  /** "Sign in again", "Pair again", "Approve", "Allow again": what the page's action reads. */
  fix?: string;
  /** The reason in a word or two ("Signed out", "Not paired", "Waiting for approval"): beside the state, never in its place. */
  status?: string;
  /**
   * Not usable yet, so never counted as connected: a sign-in not done or not checked yet (Unchecked, Not signed in,
   * Not paired, Not allowed before a first Allow), a plugin or a custom connection in test, a Git account not checked
   * yet, or a locked vault on a hub that offers no unlock per lease (one that does counts it connected: it unlocks in
   * Inbox). Said by the state itself, never read off its reason: a permission taken back is "Not allowed" too, and is a
   * fault instead (Review 2 minor 1). Unreachable is not among them: agents may still use it (`authUsable`).
   */
  notYet?: boolean;
}

/** The sheet's stages (6.1). */
export type Stage = "idle" | "working" | "done" | "failed" | "expired";
