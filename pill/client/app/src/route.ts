// Where the screen is: Home or a project, and what the main pane shows.
// Kept in the address (`#/p/<project>/t/<thread>`), so a reload opens the
// same screen from the device's copy.

import { createSignal } from "solid-js";
import { the, warm } from "./sync";
import { onboardingFromParts, onboardingPath } from "./onboarding/address";
import type { OnboardingStep } from "./onboarding/address";
import { docked, isRoot } from "./shell/dock";
import { isPopoutWindow } from "./shell/popoutDesktop";
import { isMobileViewport } from "./thread/deskState";
import { parentOf as folderOf } from "./files/paths";
import { entryShown } from "./shell/historyEntry";
import { overviewOffered } from "./project/overviewOffered";
import { classifyNav, clearSwipeBackCommit, consumeSwipeBackCommit, reducedMotion, type NavDir } from "./shell/spatialTransition";

export type Screen = { kind: "thread"; id: string; lineage?: boolean; run?: string } | { kind: "needs"; home?: true; ask?: string; notice?: string; history?: boolean } | { kind: "deliverable"; id: string; rev?: string; compare?: string; view?: "compare"; note?: string; page?: boolean } | { kind: "runs"; id?: string } | { kind: "queue" } | { kind: "files"; node?: string; path?: string; view?: "expanded" | "compare"; note?: string } | { kind: "terminal"; node?: string; session?: string; cwd?: string } | { kind: "board"; channel?: string; post?: string } | { kind: "wiki"; slug?: string; folder?: string; contact?: string } | { kind: "settings"; part?: string } | { kind: "settings-page"; area?: SettingsArea; path?: string[]; unknown?: boolean } | { kind: "roles"; role?: string } | { kind: "agent-discussions" } | { kind: "deliverables" } | { kind: "views" } | { kind: "view"; slug: string; params?: Record<string, string>; customize?: true } | { kind: "usage"; range?: string } | { kind: "outcome"; id: string; item?: string } | { kind: "new" } | { kind: "chat"; channel: string; contact: string } | { kind: "assistant"; tab?: AssistantTab; sel?: string; add?: boolean; plugins?: AssistantPlugins } | { kind: "onboarding"; step: OnboardingStep; beat?: number } | { kind: "in-app" } | { kind: "overview" } | { kind: "none" };

/**
 * The Assistant's tabs, as the address names them (`#/assistant/approved/<contact>`), in the order they are drawn:
 * Approved first (where a bare `#/assistant` lands), Channels and routines, then Requests.
 */
export type AssistantTab = "approved" | "lines" | "requests";
export const ASSISTANT_TABS: readonly AssistantTab[] = ["approved", "lines", "requests"];
/**
 * The Assistant's plugin pages (UNIFIED_SPEC 7.8, Plugins; 10.4; Assistant 2) have one grammar, the spec's: under the
 * Channels tab, `#/assistant/lines/plugins/<plugin|attach|create>`, and a half-made channel's wizard at
 * `#/assistant/lines/setup/<channel>`. Both are the tab's `sel` (`plugins/<x>`, `setup/<channel>`), which the
 * Assistant's Channels read (`linesTarget`). The older `#/assistant/plugins[/attach|/<id>]` is read as `plugins` and
 * moved onto that grammar (`moved`), so it never stands as a screen of its own.
 */
export type AssistantPlugins = { attach?: boolean; id?: string };
/** The two-part pages under the Channels tab: `plugins/<x>` and `setup/<channel>`, one `sel` each. */
const LINES_PAGES: ReadonlySet<string> = new Set(["plugins", "setup"]);

/**
 * Settings as a place with addresses (UNIFIED_SPEC 7.12, Settings 1): `#/settings` (General on the desktop, the list of
 * areas on the phone), `#/settings/<area>`, `#/settings/<area>/<thing>` and deeper, and a project's own page at
 * `#/settings/projects/<project>` (`#/settings/projects/add`, kept as a way in, opens New project's sheet). Parsed as the `settings-page` screen, apart from
 * a project's shipped settings (`#/p/<project>/settings/<tab>`, the `settings` screen), which stay as they are until
 * Settings 1 mounts the pages; `settingsPageOf` gives the address a project's settings move to.
 */
export type SettingsArea = "general" | "appearance" | "notifications" | "agents" | "models" | "skills" | "integrations" | "memory" | "vault" | "voice" | "places" | "isolated-vms" | "devices" | "updates" | "projects";
export const SETTINGS_AREAS: readonly SettingsArea[] = ["general", "appearance", "notifications", "agents", "models", "skills", "integrations", "memory", "vault", "voice", "places", "isolated-vms", "devices", "updates", "projects"];

/**
 * A Settings page's place: an area and the parts under it, each one address part (a thing's id, never its name). An
 * area nothing knows is kept as written, `unknown`, for the page that says "Not found".
 */
export function settingsAt(area?: SettingsArea, ...path: string[]): Place {
  return { project: null, screen: { kind: "settings-page", ...(area ? { area } : {}), ...(area && path.length ? { path } : {}) } };
}

/** Where a project's shipped settings (`#/p/<project>/settings/<tab>`) live as a page: its own, whatever tab followed. */
export function settingsPageOf(p: Place): Place | null {
  if (p.screen.kind !== "settings" || !p.project) return null;
  return settingsAt("projects", p.project);
}

/**
 * Where a tab of the retired Settings window leads now, by its name or an older one (UNIFIED_SPEC 7.12, the last row of
 * "Ways in"): Accounts and Harnesses to Models, Usage to Models' prices, Channels and Assistant to the Assistant's
 * lines, Connections, Git, MCP servers and Integrations to Integrations, Read aloud and Dictation to Voice, Memory, Places and
 * Devices to their own area, Roles, Rules, Compartments and System to General; a name nothing knows to `#/settings`.
 */
export function settingsOfTab(tab: string): Place {
  const t = tab.trim().toLowerCase();
  if (t === "channels" || t === "assistant") return { project: null, screen: { kind: "assistant", tab: "lines" } };
  if (t === "usage") return settingsAt("models", "prices");
  const area = Object.hasOwn(TAB_AREAS, t) ? TAB_AREAS[t] : undefined;
  return area ? settingsAt(area) : settingsAt();
}
/** A tab's name (or an older one) that is no area's own address part: `Harnesses`, `Channels`, `Usage`. */
export function isTabName(part: string): boolean {
  const t = part.trim().toLowerCase();
  return (t === "channels" || t === "assistant" || t === "usage" || Object.hasOwn(TAB_AREAS, t)) && !(SETTINGS_AREAS as readonly string[]).includes(part);
}
const TAB_AREAS: Readonly<Record<string, SettingsArea>> = {
  accounts: "models",
  harnesses: "models",
  models: "models",
  connections: "integrations",
  git: "integrations",
  integrations: "integrations",
  "read aloud": "voice",
  dictation: "voice",
  voice: "voice",
  memory: "memory",
  places: "places",
  "isolated vms": "isolated-vms",
  devices: "devices",
  updates: "updates",
  skills: "skills",
  "mcp servers": "integrations",
  mcp: "integrations",
  roles: "general",
  rules: "general",
  compartments: "general",
  system: "general",
  general: "general",
  notifications: "notifications",
  agents: "agents",
};

/** Areas Settings no longer has, each to the area that took it in: MCP servers live in Integrations now. */
const RETIRED_AREAS: Readonly<Record<string, SettingsArea>> = { mcp: "integrations" };

export interface Place {
  project: string | null;
  screen: Screen;
}

/** The usage screen's windows, as the address names them (`#/usage/7d`). */
export const USAGE_RANGES: readonly string[] = ["24h", "7d", "30d", "90d", "all"];

/**
 * An address part decoded, or as it was written when it is no `%` encoding a browser can read (a pasted, broken link):
 * every part is read through it, so a broken address never stops `go()`, which reads the address it leaves.
 */
const decoded = (part: string): string => {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
};

/** The `?key=value` part of an address (`?rev=`, `?compare=`, `?note=`, `?view=`), read apart from its parts. */
function queryOf(hash: string): { path: string; q: URLSearchParams } {
  const at = hash.indexOf("?");
  return at < 0 ? { path: hash, q: new URLSearchParams() } : { path: hash.slice(0, at), q: new URLSearchParams(hash.slice(at + 1)) };
}

/**
 * A View's own route as the address keeps it (`?week=12` after its slug): at most 32 keys, each a short word, values one
 * line. Anything else is dropped, so a View never writes an address the app cannot read back.
 */
function viewParams(q: URLSearchParams | Record<string, string> | null): Record<string, string> {
  const out: Record<string, string> = {};
  if (!q) return out;
  for (const [k, v] of q instanceof URLSearchParams ? [...q.entries()] : Object.entries(q)) {
    if (Object.keys(out).length >= 32) break;
    if (/^[A-Za-z0-9_.-]{1,64}$/.test(k) && typeof v === "string" && v.length <= 512 && !/[\r\n]/.test(v)) out[k] = v;
  }
  return out;
}

function parse(whole: string): Place {
  const { path: hash, q } = queryOf(whole);
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean);
  let project: string | null = null;
  let screen: Screen = { kind: "none" };
  for (let i = 0; i < parts.length; i++) {
    const [k, v] = [parts[i], parts[i + 1]];
    if (k === "p" && v) (project = decoded(v)), i++;
    else if (k === "t" && v) {
      // A thread; inside it one run it started, opened as a thread (`/in/<run>`); and the lineage of either on a screen
      // of its own (`/lineage`, `/in/<run>/lineage`).
      screen = { kind: "thread", id: decoded(v) };
      i++;
      if (parts[i + 1] === "in" && parts[i + 2]) (screen = { ...screen, run: decoded(parts[i + 2]!) }), (i += 2);
      if (parts[i + 1] === "lineage") (screen = { ...screen, lineage: true }), i++;
    }
    else if ((k === "needs" || k === "inbox") && v === "home" && !project) {
      // Home's own Inbox, what belongs to no project (`#/inbox/home`), and what is open in it, as in any other:
      // `#/inbox/home/<ask>`, `#/inbox/home/notice/<id>`, `#/inbox/home/history`.
      const [w, id] = [parts[i + 2], parts[i + 3]];
      screen = { kind: "needs", home: true, ...(w === "notice" && id ? { notice: decoded(id) } : w === "history" ? { history: true } : w ? { ask: decoded(w) } : {}) };
      i += !w ? 1 : w === "notice" && id ? 3 : 2;
    }
    else if ((k === "needs" || k === "inbox") && v === "notice" && parts[i + 2]) {
      // A notice in Notice Focus (DELIVERABLES_UNIFIED_SPEC 11.5): `#/inbox/notice/<id>`, or `#/needs/notice/<id>`.
      screen = { kind: "needs", notice: decoded(parts[i + 2]!) };
      i += 2;
    }
    else if ((k === "needs" || k === "inbox") && v === "history") {
      // Inbox History: every ask and notice, past ones too, searched and filtered (`#/inbox/history`, `#/needs/history`).
      screen = { kind: "needs", history: true };
      i++;
    }
    else if (k === "needs" || k === "inbox") {
      // The Inbox (ruling 45), written `#/inbox`; the older `#/needs` addresses still answer. One ask opened on its own
      // (`#/inbox/<ask>`): a chip of an ask, answered or not, opens it here.
      screen = v ? { kind: "needs", ask: decoded(v) } : { kind: "needs" };
      if (v) i++;
    }
    else if ((k === "deliverable" || k === "d") && v) {
      // A deliverable Expanded (2.2): `#/deliverable/<id>`, `…/compare`, with `?rev=`, `?compare=` and `?note=`. An
      // address that says `page` for `expanded`, as they did before the terms were locked, is still read.
      const tail = parts[i + 2];
      const compare = tail === "compare" || q.has("compare");
      screen = {
        kind: "deliverable",
        id: decoded(v),
        ...(q.get("rev") ? { rev: q.get("rev")! } : {}),
        ...(q.get("compare") && q.get("compare") !== "1" ? { compare: q.get("compare")! } : {}),
        ...(compare ? { view: "compare" as const } : {}),
        ...(q.get("note") ? { note: q.get("note")! } : {}),
      };
      i += tail === "compare" || tail === "expanded" || tail === "page" ? 2 : 1;
    }
    else if (k === "page" && v) {
      // A page an agent made before the terms were locked: opened as the Markdown deliverable it is, Expanded (16.2).
      screen = { kind: "deliverable", id: decoded(v), page: true };
      i++;
    }
    else if (k === "views") screen = { kind: "views" };
    // Everything delivered, a project's or (outside one) every project's (`deliverables/DeliverablesIndex.tsx`).
    else if (k === "deliverables") screen = { kind: "deliverables" };
    else if (k === "view" && v) {
      // A View or a pinned Deliverable on a sidebar, by its slug (`#/view/<slug>`, `#/p/<project>/view/<slug>`); the
      // View's own route (`window.pill.route`) is the query after it (`?week=12`). Its Customize panel open beside it is
      // `…/customize`, never in the query, which is the View's.
      const params = viewParams(q);
      const customize = parts[i + 2] === "customize";
      screen = { kind: "view", slug: decoded(v), ...(Object.keys(params).length ? { params } : {}), ...(customize ? { customize: true as const } : {}) };
      i += customize ? 2 : 1;
    }
    else if (k === "new") screen = { kind: "new" };
    // The member's chat with their assistant on the In-app channel (`#/in-app`); `#/assistant/in-app` is read as it.
    else if (k === "in-app") screen = { kind: "in-app" };
    else if (k === "runs") {
      // A routine opened in place (`#/runs/<routine>`).
      screen = v ? { kind: "runs", id: decoded(v) } : { kind: "runs" };
      if (v) i++;
    }
    else if (k === "queue") screen = { kind: "queue" };
    // A project's page, or Home's, on a phone, whose screen there is its list (`#/p/<project>/overview`, `#/overview`): the
    // desktop's own page.
    else if (k === "overview") screen = { kind: "overview" };
    // A project's Roles, and one of them on its own page (`#/p/<project>/roles/<role>`).
    else if (k === "roles") (screen = v ? { kind: "roles", role: decoded(v) } : { kind: "roles" }), v && i++;
    // A project's Agent discussions (`#/p/<project>/agents`); the older `agent-discussions` still answers.
    else if (k === "agents" || k === "agent-discussions") screen = { kind: "agent-discussions" };
    else if (k === "files") {
      // The Files screen, the node browsed on and the folder open there (`#/files/<node>/<path>`, each one part). A path
      // written out unencoded (`#/files/<node>/Users/me`) is the rest of the address, from the root.
      const node = parts[i + 1];
      const rest = parts.slice(i + 2);
      const path = rest.length > 1 ? `/${rest.map(decoded).join("/")}` : rest.length ? decoded(rest[0]!) : "";
      const view = q.get("view");
      screen = {
        kind: "files",
        ...(node ? { node: decoded(node) } : {}),
        ...(node && path ? { path } : {}),
        ...(node && path && (view === "expanded" || view === "page" || view === "compare") ? { view: view === "compare" ? ("compare" as const) : ("expanded" as const) } : {}),
        ...(node && path && q.get("note") ? { note: q.get("note")! } : {}),
      };
      i = node ? parts.length : i;
    }
    else if (k === "terminal") {
      // The Terminal (standalone shells on a machine or sandbox): `#/terminal`, a machine to open one on
      // (`#/terminal/<node>`, in a folder with `?cwd=`), or one of its sessions (`#/terminal/<node>/<session>`).
      const [node, session] = [parts[i + 1], parts[i + 2]];
      const cwd = q.get("cwd");
      screen = { kind: "terminal", ...(node ? { node: decoded(node) } : {}), ...(node && session ? { session: decoded(session) } : {}), ...(node && cwd ? { cwd } : {}) };
      i += node ? (session ? 2 : 1) : 0;
    }
    else if (k === "board") {
      // The project's message board, a channel on it, and a post's replies opened.
      const [channel, post] = [parts[i + 1], parts[i + 2]];
      screen = { kind: "board", ...(channel ? { channel: decoded(channel) } : {}), ...(channel && post ? { post: decoded(post) } : {}) };
      i += channel ? (post ? 2 : 1) : 0;
    }
    else if (k === "wiki") {
      // A project's wiki, and the page open in it; or a folder's overview, its path ending in `/` (no slug does),
      // and the wiki's own top as `/` alone.
      const at = v ? decoded(v) : "";
      screen = !v ? { kind: "wiki" } : at.endsWith("/") ? { kind: "wiki", folder: at.slice(0, -1) } : { kind: "wiki", slug: at };
      if (v) i++;
    }
    else if (k === "usage") (screen = v && USAGE_RANGES.includes(v) ? { kind: "usage", range: v } : { kind: "usage" }), v && USAGE_RANGES.includes(v) && i++;
    else if (k === "assistant" && v === "wiki") {
      // A contact's wiki (the owner's own among them), in the Assistant: `#/assistant/wiki/<contact>`, a page in it
      // (`/<slug>`) or a sub-wiki's overview (`/<folder>/`), as a project's wiki writes them. Never a project's. With
      // no contact named, the Assistant.
      const c = parts[i + 2];
      const w = c ? parts[i + 3] : undefined;
      const at = w ? decoded(w) : "";
      screen = c ? { kind: "wiki", contact: decoded(c), ...(!w ? {} : at.endsWith("/") ? { folder: at.slice(0, -1) } : { slug: at }) } : { kind: "assistant" };
      project = null;
      i += c ? (w ? 3 : 2) : 1;
    }
    else if (k === "assistant" && v === "in-app") {
      screen = { kind: "in-app" };
      project = null;
      i++;
    }
    else if (k === "assistant" && v === "plugins") {
      // A plugin's page, or "Attach a plugin": `attach` is that page's own address, never a plugin's id.
      const w = parts[i + 2];
      const plugins: AssistantPlugins = w === "attach" ? { attach: true } : w ? { id: decoded(w) } : {};
      screen = { kind: "assistant", plugins };
      i += w ? 2 : 1;
    }
    else if (k === "assistant") {
      const tab = ASSISTANT_TABS.includes(v as AssistantTab) ? (v as AssistantTab) : undefined;
      // Adding a channel (`#/assistant/lines/add`): the channel setup's own address, not a channel named "add".
      const add = tab === "lines" && parts[i + 2] === "add";
      // A plugin's page, Attach, Create, or a half-made channel's wizard: two parts, one `sel` (`plugins/attach`).
      // `#/assistant/lines/plugins` alone is the Channels tab, where the plugins are listed.
      const page = tab === "lines" && LINES_PAGES.has(parts[i + 2] ?? "") ? parts[i + 2]! : null;
      const sel = page ? (parts[i + 3] ? `${page}/${decoded(parts[i + 3]!)}` : undefined) : tab && !add && parts[i + 2] ? decoded(parts[i + 2]!) : undefined;
      screen = { kind: "assistant", ...(tab ? { tab } : {}), ...(sel ? { sel } : {}), ...(add ? { add: true } : {}) };
      i += tab ? (page ? (parts[i + 3] ? 3 : 2) : sel || add ? 2 : 1) : 0;
    }
    else if (k === "settings" && !project) {
      // Settings as a place: the area, then every part under it (a thing, and the pages under it).
      const rest = parts.slice(i + 1).map(decoded);
      const area = rest[0];
      if (area === undefined) screen = { kind: "settings-page" };
      else if ((SETTINGS_AREAS as readonly string[]).includes(area)) screen = { kind: "settings-page", area: area as SettingsArea, ...(rest.length > 1 ? { path: rest.slice(1) } : {}) };
      else screen = { kind: "settings-page", path: rest, unknown: true };
      i = parts.length;
    }
    else if (k === "onboarding") {
      // The setup guide (`#/onboarding`, `#/onboarding/how/2`, `#/onboarding/devices`): the rest of the address is its.
      screen = { kind: "onboarding", ...onboardingFromParts(parts.slice(i + 1)) };
      i = parts.length;
    }
    else if (k === "settings") (screen = v ? { kind: "settings", part: decoded(v) } : { kind: "settings" }), v && i++;
    else if (k === "c" && v && parts[i + 2]) (screen = { kind: "chat", channel: decoded(v), contact: decoded(parts[i + 2]!) }), (i += 2);
    else if (k === "o" && v) (screen = { kind: "outcome", id: decoded(v) }), i++;
    else if (k === "i" && v && screen.kind === "outcome") (screen = { kind: "outcome", id: (screen as { id: string }).id, item: decoded(v) }), i++;
  }
  return moved({ project, screen });
}

/**
 * Where a screen is now: a project's Roles were a tab of its settings (`#/p/<project>/settings/Roles`) and are a page
 * of their own in its sidebar (`#/p/<project>/roles`), so an older link or caller lands there. A project's settings,
 * whatever tab followed, are its page in Settings (`#/settings/projects/<project>`; Settings 1). Settings with no
 * project under a tab's name (`#/settings/Harnesses`) is that tab's area now. Files belong to no project: they browse
 * every paired node, so a project's Files (`#/p/<project>/files`) open the one Files screen.
 */
export function moved(p: Place): Place {
  if (p.project && p.screen.kind === "settings" && p.screen.part === "Roles") return { project: p.project, screen: { kind: "roles" } };
  if (p.project && p.screen.kind === "settings") return settingsAt("projects", p.project);
  // Projects has no page of its own in Settings (each project has one): its bare address is the list.
  if (p.screen.kind === "settings-page" && p.screen.area === "projects" && !p.screen.path?.length) return settingsAt();
  if (!p.project && p.screen.kind === "settings") return p.screen.part ? settingsOfTab(p.screen.part) : settingsAt();
  if (p.screen.kind === "settings-page" && p.screen.unknown && p.screen.path?.length === 1 && isTabName(p.screen.path[0]!)) return settingsOfTab(p.screen.path[0]!);
  // A retired area's address, and any page under it (`#/settings/mcp/<server>`), opens the area that took it in: read
  // from an address (an unknown part) or asked for by name (a place kept from before, `area: "mcp"`).
  if (p.screen.kind === "settings-page") {
    const named = p.screen.unknown ? p.screen.path?.[0] : (p.screen.area as string | undefined);
    if (named !== undefined && Object.hasOwn(RETIRED_AREAS, named)) return settingsAt(RETIRED_AREAS[named]);
  }
  if (p.project && p.screen.kind === "files") return { project: null, screen: p.screen };
  // The Terminal belongs to no project: its shells run on the member's machines and sandboxes.
  if (p.project && p.screen.kind === "terminal") return { project: null, screen: p.screen };
  // The In-app chat is Home's, under no project.
  if (p.project && p.screen.kind === "in-app") return { project: null, screen: p.screen };
  // The older plugin addresses, on the spec's grammar under the Channels tab (P2-3).
  if (p.screen.kind === "assistant" && p.screen.plugins) {
    const w = p.screen.plugins;
    const sel = w.attach ? "plugins/attach" : w.id ? `plugins/${w.id}` : undefined;
    return { project: null, screen: { kind: "assistant", tab: "lines", ...(sel ? { sel } : {}) } };
  }
  return p;
}

function write(p: Place): string {
  let h = "#/";
  // A contact's wiki is the Assistant's, under no project.
  if (p.screen.kind === "wiki" && p.screen.contact) h += `assistant/wiki/${encodeURIComponent(p.screen.contact)}`;
  else if (p.project) h += `p/${encodeURIComponent(p.project)}/`;
  if (p.screen.kind === "thread") h += `t/${encodeURIComponent(p.screen.id)}` + (p.screen.run ? `/in/${encodeURIComponent(p.screen.run)}` : "") + (p.screen.lineage ? "/lineage" : "");
  else if (p.screen.kind === "agent-discussions") h += "agents";
  else if (p.screen.kind === "deliverables") h += "deliverables";
  else if (p.screen.kind === "outcome") h += `o/${encodeURIComponent(p.screen.id)}` + (p.screen.item ? `/i/${encodeURIComponent(p.screen.item)}` : "");
  else if (p.screen.kind === "chat") h += `c/${encodeURIComponent(p.screen.channel)}/${encodeURIComponent(p.screen.contact)}`;
  else if (p.screen.kind === "board") h += "board" + (p.screen.channel ? `/${encodeURIComponent(p.screen.channel)}` + (p.screen.post ? `/${encodeURIComponent(p.screen.post)}` : "") : "");
  else if (p.screen.kind === "wiki" && p.screen.contact)
    h += p.screen.slug ? `/${encodeURIComponent(p.screen.slug)}` : p.screen.folder !== undefined ? `/${encodeURIComponent(`${p.screen.folder}/`)}` : "";
  else if (p.screen.kind === "wiki")
    h += "wiki" + (p.screen.slug ? `/${encodeURIComponent(p.screen.slug)}` : p.screen.folder !== undefined ? `/${encodeURIComponent(`${p.screen.folder}/`)}` : "");
  else if (p.screen.kind === "roles") h += "roles" + (p.screen.role ? `/${encodeURIComponent(p.screen.role)}` : "");
  else if (p.screen.kind === "usage") h += "usage" + (p.screen.range ? `/${p.screen.range}` : "");
  else if (p.screen.kind === "assistant") {
    // A two-part page under Channels is written as its two parts (`lines/plugins/attach`).
    const sel = p.screen.sel ?? "";
    const two = p.screen.tab === "lines" ? /^(plugins|setup)\/(.+)$/.exec(sel) : null;
    const tail = p.screen.tab === "lines" && p.screen.add ? "/add" : two ? `/${two[1]}/${encodeURIComponent(two[2]!)}` : sel ? `/${encodeURIComponent(sel)}` : "";
    h += "assistant" + (p.screen.tab ? `/${p.screen.tab}${tail}` : "");
  }
  else if (p.screen.kind === "onboarding") h += onboardingPath(p.screen);
  else if (p.screen.kind === "settings") h += "settings" + (p.screen.part ? `/${encodeURIComponent(p.screen.part)}` : "");
  else if (p.screen.kind === "settings-page")
    h += ["settings", ...(p.screen.area ? [p.screen.area] : []), ...(p.screen.path ?? [])].map((x, n) => (n ? encodeURIComponent(x) : x)).join("/");
  else if (p.screen.kind === "needs") h += "inbox" + (p.screen.home && !p.project ? "/home" : "") + (p.screen.notice ? `/notice/${encodeURIComponent(p.screen.notice)}` : p.screen.ask ? `/${encodeURIComponent(p.screen.ask)}` : p.screen.history ? "/history" : "");
  else if (p.screen.kind === "deliverable") {
    if (p.screen.page) h += `page/${encodeURIComponent(p.screen.id)}`;
    else {
      h += `deliverable/${encodeURIComponent(p.screen.id)}` + (p.screen.view === "compare" ? "/compare" : "");
      const q = new URLSearchParams();
      if (p.screen.rev) q.set("rev", p.screen.rev);
      if (p.screen.compare) q.set("compare", p.screen.compare);
      if (p.screen.note) q.set("note", p.screen.note);
      const qs = q.toString();
      if (qs) h += `?${qs}`;
    }
  }
  else if (p.screen.kind === "runs") h += "runs" + (p.screen.id ? `/${encodeURIComponent(p.screen.id)}` : "");
  else if (p.screen.kind === "view") {
    h += `view/${encodeURIComponent(p.screen.slug)}${p.screen.customize ? "/customize" : ""}`;
    const qs = new URLSearchParams(viewParams(p.screen.params ?? null)).toString();
    if (qs) h += `?${qs}`;
  }
  else if (p.screen.kind === "files") {
    h += "files" + (p.screen.node ? `/${encodeURIComponent(p.screen.node)}` + (p.screen.path ? `/${encodeURIComponent(p.screen.path)}` : "") : "");
    const q = new URLSearchParams();
    if (p.screen.node && p.screen.path && p.screen.view) q.set("view", p.screen.view);
    if (p.screen.node && p.screen.path && p.screen.note) q.set("note", p.screen.note);
    const qs = q.toString();
    if (qs) h += `?${qs}`;
  }
  else if (p.screen.kind === "terminal") {
    h += "terminal" + (p.screen.node ? `/${encodeURIComponent(p.screen.node)}` + (p.screen.session ? `/${encodeURIComponent(p.screen.session)}` : "") : "");
    if (p.screen.node && p.screen.cwd) h += `?${new URLSearchParams({ cwd: p.screen.cwd }).toString()}`;
  }
  else if (p.screen.kind !== "none") h += p.screen.kind;
  return h;
}

// Equal by address: a place written again for the screen already shown (a go to where it is) is no move, so nothing
// keyed on the place (every kit sheet, confirm and menu closes on a move) runs for it.
const [place, setPlace] = createSignal<Place>(parse(location.hash), { ownedWrite: true, equals: (a, b) => write(a) === write(b) });
/**
 * The address of the place last put up, read back at once: a set place may not be read back until it settles (Solid
 * 2.0), and a `popstate` and its `hashchange` land in the same turn, so the second must find the first's place there.
 */
let shown = write(place());
/**
 * What the shown screen was opened under as its stack was let go under it (an address typed): a no gives it back
 * (`revertTo`), once. Let go as another screen is put up (`show`).
 */
let letGoUnder: { at: string; under: Under } | null = null;
/** Puts `next` up as the screen shown. */
function show(next: Place): void {
  const at = write(next);
  if (at !== shown) letGoUnder = null;
  shown = at;
  setPlace(next);
}
/**
 * An older address is written over with the one it moved to: a project's settings (its page in Settings, or its Roles),
 * a tab of the retired Settings window (`#/settings/Harnesses`, its area now), What changed (gone:
 * `#/changed` opens Home, `#/p/<project>/changed` the project), a project's Files (the one Files screen), and a
 * project's Agent discussions under their older name (`agent-discussions`, now `agents`), and a retired Settings area's
 * address or a page under it (`#/settings/mcp/<server>`, Integrations now).
 */
function rewrite(p: Place): void {
  const old = /\/(settings\/Roles|changed|agent-discussions)\/?$/.test(location.hash) || /^#\/?p\/[^/]+\/(files|settings)(\/|$)/.test(location.hash) || /^#\/?assistant\/plugins(\/|$)/.test(location.hash) || /^#\/?assistant\/in-app(\/|$)/.test(location.hash) || tabNamed(location.hash) || retiredNamed(location.hash);
  if (!old) return;
  const at = write(p);
  // Written over where it stands in the stack, once the stack is made (at load it is made from the address after).
  if (entries.length) entries[cursor - base] = at;
  history.replaceState(entries.length ? stamp(at) : null, "", at);
}
/** `#/settings/<area>` or a page under it, naming an area Settings no longer has (`RETIRED_AREAS`). */
function retiredNamed(hash: string): boolean {
  const m = /^#\/?settings\/([^/?]+)(\/|\?|$)/.exec(hash);
  return !!m && Object.hasOwn(RETIRED_AREAS, decoded(m[1]!));
}
/** `#/settings/<tab>` naming a tab of the retired window, which moved to an area (`settingsOfTab`). */
function tabNamed(hash: string): boolean {
  const m = /^#\/?settings\/([^/]+)\/?$/.exec(hash);
  return !!m && isTabName(decoded(m[1]!));
}
/** On a phone: the drawer (the sidebar at full width) is on screen. */
const [drawer, setDrawer] = createSignal(false, { ownedWrite: true });
/**
 * A phone's window: the drawer or the screen, one at a time. A window 600px wide or less, or a finger on a screen whose
 * short side is a phone's (`isMobileViewport`): a phone on its side (844×390) is a phone. Read from the screen, never the
 * window's height: an Android tablet or an unfolded foldable shrinks the window under its keyboard
 * (`interactive-widget=resizes-content`) and stays on the desk's frame while the keys are up, and a mouse's short window
 * (a Stage Manager tile) keeps the desk's frame too.
 */
const NARROW = window.matchMedia("(max-width: 600px)");
const COARSE = window.matchMedia("(pointer: coarse)");
const phoneNow = () => isMobileViewport({ phone: NARROW.matches, coarse: COARSE.matches, screenW: window.screen?.width ?? 0, screenH: window.screen?.height ?? 0 });
const [phone, setPhone] = createSignal(phoneNow(), { ownedWrite: true });
// The width, the pointer, and the screen (turned, or another screen under the window): each says when it changes.
const turned = () => setPhone(phoneNow());
NARROW.addEventListener("change", turned);
COARSE.addEventListener("change", turned);
window.addEventListener("resize", turned);
window.addEventListener("orientationchange", turned);
export { place, drawer, setDrawer, phone };
/** Where an address leads, and the address a place is written as: what the tests read. */
export { parse as parseHash, write as hashOf };

/**
 * What a screen was opened under, when that is not its default parent: an ask opened from the thread that raised it, a
 * file from its ask (`shell/breadcrumbs.ts`, "Opened under"). Addresses only, never a title. `under`: what `at` itself was
 * opened under, `UNDER_MAX` deep in all.
 */
export interface Under {
  at: Place;
  under?: Under;
}
/** How many screens deep `Under` nests: a file under an ask under a discussion under an ask. */
export const UNDER_MAX = 4;

/** What the app's structure says to the router (`shell/breadcrumbs.ts`): the screens above one, and what a move opens under. */
export interface Structure {
  /** The screens above `p`, nearest first. `under`: what its entry was opened under. */
  above(p: Place, under: Under | null): Place[];
  /** What `to`, opened from `from` (itself under `under`), stands under; null: its default parent. */
  under(to: Place, how: { from: Place; under: Under | null; replace: boolean }): Under | null;
}
let structure: Structure | null = null;
/**
 * The structure registers itself as its module loads: this module never imports it, as it reads names and rows that
 * import this one (module cycles, test/module-init-cycles.test.mjs). With none (a unit test of the router alone) a
 * screen's parent is what its address tells (`parentOf`).
 */
export function registerStructure(s: Structure): void {
  structure = s;
}

/**
 * The in-session Back/Forward stack: every address this page load showed, in the order the browser's history holds
 * them, and where the screen shown stands in it. Each entry the app writes carries its place in the stack in its
 * state (`pillIdx`, this load's `pillLoad`), so a Back or Forward the browser takes (its buttons, a phone's edge swipe,
 * Android's Back) lands the cursor where it is. A revisit is a new entry like any other: nothing steps silently back
 * through the history to an earlier copy of the same screen. A reload keeps the stack (`hydrate`); an address opened
 * from outside starts a stack of one: its Back climbs to the screen above (`parentOf`).
 */
type NavState = { pillLoad: string; pillIdx: number; pillAt: string };
/** This load's mark on its entries; a reload that takes the stack back (`hydrate`) takes the load's mark with it. */
let opened = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
/** How many entries the stack keeps; older ones are let go from the front (`base`). */
const NAV_CAP = 200;
/** The addresses, oldest first; `entries[i - base]` is the entry at absolute index `i`. */
let entries: string[] = [];
let base = 0;
/** The absolute index of the entry shown. */
let cursor = 0;
/**
 * The highest index this load has stamped. Indices only ever grow within a load: a new stack (`freshStack`) starts past
 * every index stamped before it, so an entry stamped by an earlier stack (before a reload's Back, past the cap) is
 * always out of range and read as a stack of one, never matched to the wrong entry.
 */
let high = 0;
/** The entries opened by a jump across the app (Search, a link in a thread or a doc, an ask's card), by absolute index. */
const jumped = new Set<number>();
/** What each entry was opened under, by absolute index: only those not opened under their default parent (`Under`). */
const beneath = new Map<number, Under>();
const setBeneath = (i: number, u: Under | null | undefined): void => void (u ? beneath.set(i, u) : beneath.delete(i));
const entryAt = (i: number): string | undefined => entries[i - base];
/**
 * Where an entry of a stack let go stood among the browser's entries, by the index it was given as the browser came back to
 * it (`synced`): that one is past every other, the entry is not (a root written on a phone with the browser's Forward left
 * ahead of it, then that Forward and a Back). Read for which way the browser went alone (`steppedFrom`).
 */
const stood = new Map<number, number>();
const orderOf = (i: number): number => stood.get(i) ?? i;
/** How far the browser stepped from the entry `was` to the one it is on; by the way alone where the indices say another. */
function steppedFrom(was: number): number {
  const by = cursor - was;
  const way = Math.sign(orderOf(cursor) - orderOf(was));
  return way !== 0 && way !== Math.sign(by) ? way : by;
}
/** What the UI reads of the stack: bumped on every change so Back's button and label follow it. */
const [navTick, setNavTick] = createSignal(0, { ownedWrite: true });
const told = () => {
  persist();
  setNavTick((n) => n + 1);
};
const stamp = (at: string): NavState => ({ pillLoad: opened, pillIdx: cursor, pillAt: at });
/** An address as the app writes it, so two ways of writing one screen are one entry. */
const norm = (hash: string): string => write(parse(hash));
/** The shown entry's state, when the app wrote it in this page load for the address shown. */
const ours = (): NavState | null => {
  const s = history.state as Partial<NavState> | null;
  return s && s.pillLoad === opened && typeof s.pillIdx === "number" && s.pillAt === location.hash ? (s as NavState) : null;
};
/** A stack of one: the address shown, its entry stamped as this load's first. */
function freshStack(hash: string): void {
  const url = hash || "#/";
  // (At load there is no stack yet, nor anything a step could have left behind.)
  const on = entries.length ? shownOn() : cursor;
  const own = entries.length ? shownUnder() : null;
  // Only the shown screen's own entry says it: a second address typed over the first, before the answer, keeps it.
  if (entryAt(on) === shown) letGoUnder = own ? { at: shown, under: own } : null;
  entries = [norm(url)];
  jumped.clear();
  beneath.clear();
  base = cursor = ++high;
  history.replaceState(stamp(url), "", url);
}
/**
 * The cursor set from the entry the browser landed on: this load's own, moved to its index. Any other entry is a stack
 * of one (spec 1.2): an address typed or opened from outside, an entry of an earlier load or of a stack this load let
 * go. Every move the app makes stamps its entry (`go`, `replaceAddress`, a link in the app taken by `go`), so an entry
 * with no stamp of this load is never one of its own: guessing where it stands would give a Back or a Forward the
 * browser does not have.
 */
function synced(): void {
  const at = location.hash;
  const s = ours();
  const here = norm(at);
  if (s && s.pillIdx >= base && s.pillIdx < base + entries.length) {
    cursor = s.pillIdx;
    entries[cursor - base] = here;
  } else {
    freshStack(at);
    if (s) stood.set(cursor, orderOf(s.pillIdx));
  }
  told();
}
/** A new entry after the shown one: what was ahead of it let go, the oldest let go past the cap. */
function pushed(at: string, jump = false, under: Under | null = null): void {
  entries = entries.slice(0, cursor - base + 1);
  for (const i of jumped) if (i > cursor) jumped.delete(i);
  for (const i of beneath.keys()) if (i > cursor) beneath.delete(i);
  entries.push(at);
  cursor++;
  high = Math.max(high, cursor);
  stood.delete(cursor);
  if (jump) jumped.add(cursor);
  setBeneath(cursor, under);
  if (entries.length > NAV_CAP) {
    entries.shift();
    jumped.delete(base);
    beneath.delete(base);
    base++;
  }
  history.pushState(stamp(at), "", at);
}

/**
 * The address written over the shown entry by something other than a move (a pairing link's secret taken out of the
 * bar), its stamp kept: the entry stays this load's own, where it stands. Never a `history.replaceState` of its own.
 */
export function replaceAddress(url: string): void {
  history.replaceState(null, "", url);
  const at = location.hash;
  history.replaceState(stamp(at), "", url);
  entries[cursor - base] = norm(at || "#/");
  told();
}

/**
 * The stack kept for this tab (`sessionStorage`), so a reload (or a page the tab left and came back to) keeps the Back and
 * Forward the browser still holds. Read back only when the entry shown is one the kept stack stamped, at the address it
 * stamped and inside its range: anything else (an address typed or opened from outside, another stack's entry) is a
 * stack of one, as before. Nothing kept, or no storage (a private window, a unit test): a stack of one.
 */
const NAV_KEY = "pill.nav.stack.v1";
/** `under`: what an entry was opened under, by its index, as addresses nearest first (left out by an older copy). */
type KeptStack = { opened: string; entries: string[]; base: number; cursor: number; high: number; jumped: number[]; under?: Array<[number, string[]]>; stood?: Array<[number, number]> };
/** `Under` as the addresses it holds, nearest first, and back: at most `UNDER_MAX`. */
function underAddresses(u: Under | null | undefined): string[] {
  const out: string[] = [];
  for (let x = u; x && out.length < UNDER_MAX; x = x.under) out.push(write(x.at));
  return out;
}
function underOfAddresses(all: readonly string[]): Under | null {
  let u: Under | null = null;
  for (const at of all.slice(0, UNDER_MAX).reverse()) u = { at: parse(at), ...(u ? { under: u } : {}) };
  return u;
}
function storage(): Storage | null {
  try {
    return (globalThis as { sessionStorage?: Storage }).sessionStorage ?? null;
  } catch {
    return null;
  }
}
function persist(): void {
  if (!entries.length) return;
  try {
    storage()?.setItem(NAV_KEY, JSON.stringify({ opened, entries, base, cursor, high, jumped: [...jumped], under: [...beneath].map(([i, u]): [number, string[]] => [i, underAddresses(u)]), stood: [...stood] } satisfies KeptStack));
  } catch {
    // Full or refused: the stack lives on in this load alone.
  }
}
function kept(): KeptStack | null {
  try {
    const raw = storage()?.getItem(NAV_KEY);
    if (!raw) return null;
    const k = JSON.parse(raw) as Partial<KeptStack>;
    const ints = [k.base, k.cursor, k.high].every((n) => Number.isSafeInteger(n));
    if (typeof k.opened !== "string" || !Array.isArray(k.entries) || !k.entries.length || !k.entries.every((e) => typeof e === "string") || !ints || !Array.isArray(k.jumped)) return null;
    return k as KeptStack;
  } catch {
    return null;
  }
}
/** How this page was opened (`navigate`, `reload`, `back_forward`), where the browser says. */
function navigationType(): string | null {
  try {
    const n = (globalThis as { performance?: Performance }).performance?.getEntriesByType?.("navigation")?.[0] as PerformanceNavigationTiming | undefined;
    return n?.type ?? null;
  } catch {
    return null;
  }
}
/** The kept stack taken back, when the entry shown is its own (see `NAV_KEY`). */
function hydrate(): boolean {
  const k = kept();
  const s = history.state as Partial<NavState> | null;
  if (!k || !s || s.pillLoad !== k.opened || s.pillAt !== location.hash || typeof s.pillIdx !== "number") return false;
  if (s.pillIdx < k.base || s.pillIdx >= k.base + k.entries.length) return false;
  if (k.entries[s.pillIdx - k.base] !== norm(location.hash)) return false;
  opened = k.opened;
  entries = k.entries.slice();
  base = k.base;
  cursor = s.pillIdx;
  high = Math.max(k.high, base + entries.length - 1);
  // Come back to by the browser's Back or Forward (a page that left the app and missed the back-forward cache): what is
  // ahead of the entry in the browser is the page it came back from, or may be, never surely this stack's. Forward is let
  // go, so it never claims a step the browser lacks (the entries behind are the browser's own, as kept).
  if (navigationType() === "back_forward") entries = entries.slice(0, cursor - base + 1);
  jumped.clear();
  for (const i of k.jumped) if (Number.isSafeInteger(i) && i >= base && i < base + entries.length) jumped.add(i);
  beneath.clear();
  for (const e of Array.isArray(k.under) ? k.under : []) {
    const [i, all] = Array.isArray(e) ? e : [NaN, null];
    if (!Number.isSafeInteger(i) || i < base || i >= base + entries.length) continue;
    if (Array.isArray(all) && all.length && all.every((a) => typeof a === "string" && a.startsWith("#/"))) setBeneath(i, underOfAddresses(all));
  }
  // Entries of a stack let go are still the browser's: which way one is from here is read after a reload too.
  stood.clear();
  for (const e of Array.isArray(k.stood) ? k.stood : []) if (Array.isArray(e) && Number.isSafeInteger(e[0]) && Number.isSafeInteger(e[1])) stood.set(e[0], e[1]);
  return true;
}

// The kept stack first (an older address is then written over where it stands in it); else the older address written
// over, then a stack of one at the address it moved to.
const hydrated = hydrate();
rewrite(place());
if (!hydrated) freshStack(location.hash);
persist();

/** The screen this session's stack starts at: a pop-out's own, the one it was opened on. */
export function firstPlace(): Place | null {
  navTick();
  return entries.length ? parse(entries[0]!) : null;
}
/** The screen Back returns to: the entry before the shown one, in this session. Null at the start of the stack. */
export function previousPlace(): Place | null {
  navTick();
  const at = cursor > base ? entryAt(cursor - 1) : undefined;
  return at === undefined ? null : parse(at);
}
/** The screen Forward goes to: the entry after the shown one, when Back was taken. */
export function nextPlace(): Place | null {
  navTick();
  const at = entryAt(cursor + 1);
  return at === undefined ? null : parse(at);
}
/**
 * Whether the screen shown was opened by a jump across the app (`go(…, { via: "jump" })`: Search, a link in a thread or
 * a doc, an ask's card, a notice), not a pick in the sidebar or a step along a list. Kept on the session's entry, not in
 * the address: a reload keeps it with the stack (`hydrate`), a Back past the start forgets it.
 */
export function currentEntryIsJump(): boolean {
  navTick();
  return jumped.has(cursor);
}
/**
 * The entry behind the place shown, and what that place was opened under, for the main pane's frame (`useShown`).
 * A close puts its screen up before its step back lands (`closeTo`, a `replace` onto the screen behind): until then the
 * cursor is still on the screen closed, so `previousPlace` names what was behind that one. Read here from the entry the
 * step lands on, the screen has its own from the start: an ask closed back to never fills the page for a moment, then
 * is made again beside its list.
 */
export function shownEntry(): { previous: Place | null; under?: Under } {
  navTick();
  const s = stepping;
  // Only once the place is where the step goes; a Back whose screen is not up yet is read where it stands.
  const landing = !!s && shown === (s.then ?? s.to);
  const at = landing ? s.on : cursor;
  const behind = at > base ? entryAt(at - 1) : undefined;
  // The entry it lands on is written over once it does (`closeTo` over a flow): what is written there is the shown one's.
  const over = landing && s.then !== undefined && !s.kept;
  const under = over ? s.under : landing ? beneath.get(at) : shownUnder();
  return { previous: behind === undefined ? null : parse(behind), ...(under ? { under } : {}) };
}
/** What the screen shown was opened under (`Under`), when it is not its default parent. */
export function currentUnder(): Under | null {
  return shownEntry().under ?? null;
}
/** Whether there is an entry of this session behind the shown one. */
export function canGoBackHistory(): boolean {
  navTick();
  return cursor > base;
}
/** Whether there is an entry of this session ahead of the shown one (after a Back). */
export function canGoForwardHistory(): boolean {
  navTick();
  return entryAt(cursor + 1) !== undefined;
}
/**
 * Whether `p` is where a phone's stack starts again (`docked`). Never in a pop-out as narrow as a phone: it draws no dock
 * (`App.tsx`), so a root come to there keeps the screen behind it, and its Back.
 */
const bounded = (p: Place): boolean => phone() && !isPopoutWindow() && docked(p);
/**
 * Whether the screen shown is a root of the phone (`bounded`: Home, a project's list, the Inbox, what More opens): no Back
 * leaves it, whatever the stack holds (one built on a desktop's window since narrowed), nor while a step to it is still
 * landing. Read from the address last put up (`shown`): a place set a moment ago may not be read back yet.
 */
function atPhoneRoot(): boolean {
  place();
  return bounded(parse(shown));
}
/**
 * Back to the screen this one was opened from (the browser's own Back), or, with none behind it in this session (an
 * address opened from outside, a notification), up to `fallback` or the screen above (`parentOf`), written over this
 * screen's entry so the two never loop. False when there is neither, and on a phone's root.
 */
export function goBack(fallback?: Place | null): boolean {
  if (atPhoneRoot()) return false;
  // A step already on its way: the entry read now is the one it leaves, so a second step would go twice back.
  if (stepping) return true;
  if (cursor > base) return step(-1), true;
  const up = fallback ?? upOf(place());
  if (!up) return false;
  goUp(up);
  return true;
}
/** Whether a flow holds the screen of an entry, told with what that entry was opened under. */
type Owns = (p: Place, under: Under | null) => boolean;
/**
 * Out of a flow of several screens to where it was entered from (an outcome and the tasks opened on it, the Settings
 * pages walked through, a contact's wiki docs): the contiguous entries behind the shown one that `owns` claims are
 * walked over, and when the entry just past them is `target`, one step back lands there (`history.go(-k)`), so the
 * screens left stay ahead as Forward, as the browser's own Back would leave them, and Back from `target` never reopens
 * them. Otherwise `target` is written over the shown entry. Only a Close or a Back of the flow's own runs it: no move
 * the member did not ask for steps back through the history.
 *
 * The browser may step to another entry of the shown address while the guard is asked, which leaves no screen: the close
 * goes from there to the same entry of `target` all the same, or with none, counts the flow's again (`closeOverFlow`).
 */
export function closeTo(target: Place, owns: Owns): void {
  if (stepping) return;
  const next = moved(target);
  const k = ownedRun(owns);
  // Dropped on the way back after a no, as a Back is; but not one opened from somewhere else (a thread, Search, a sidebar
  // pick) with more than one of the flow's screens on the stack, which goes back to the flow's first entry in one step.
  if (!overFlow(k, next) && returning()) return;
  // The entry to go back to, when the one just behind the flow is `target`.
  const dest = entryAt(cursor - k) === write(next) ? cursor - k : null;
  if (asking) return;
  // Behind the moves that wait on the way back, which are made first: one of them may leave the flow, as a step may.
  if (returning()) return void restoring!.then.push(() => closeWaited(target, owns, dest));
  const from = shown;
  if (atShown()) cameBack();
  if (shown !== from) return closeWaited(target, owns, dest);
  guarded(next, shownPlace(), () => closeNow(target, owns, dest));
}
/** `closeTo` once the screen shown may be left. `dest`: the entry of `target` just behind the flow as it was asked, if any. */
function closeNow(target: Place, owns: Owns, dest: number | null): void {
  const at = write(moved(target));
  if (stepping) {
    // A step taken by what waited for the guard: joined where it goes to `target` (`goNow`), else waited for in turn.
    if (at === stepping.to && !stepping.reset) return goUpNow(target);
    return void waiting.push(() => closeWaited(target, owns, dest));
  }
  if (dest !== null && entryAt(dest) === at) return goUpNow(target, cursor - dest);
  closeOverFlow(target, owns);
}
/**
 * A close that waited for a step, once it landed, or for the moves of a way back: to the same entry of `target`, however
 * far that is from there, or with none, over what the flow has behind it now. Not made where the step or a move left the
 * flow with no such entry to go to: there is nothing left to close, and the screen come to is not the flow's to write over.
 */
function closeWaited(target: Place, owns: Owns, dest: number | null): void {
  if (stepping) return closeNow(target, owns, dest);
  const next = moved(target);
  const at = write(next);
  if (at === shown) return;
  if (!owns(parse(shown), shownUnder()) && (dest === null || entryAt(dest) !== at)) return;
  guarded(next, shownPlace(), () => closeNow(target, owns, dest));
}
/**
 * Whether a close steps back over a flow of `k` entries onto its first, `target` written over it (`closeOverFlow`). Never
 * to a phone's root, which goes back to the stack's first (`toRoot`).
 */
const overFlow = (k: number, next: Place): boolean => k >= 2 && !bounded(next) && entryAt(cursor - k) !== write(next);
/**
 * `closeTo` over a flow, once the screen shown may be left: back to the flow's first entry in one step and `target`
 * written over it, so none of the flow stays behind to reopen. The place goes straight to `target` (the screens stepped
 * over are never drawn), the screen is left once, and the pop is said only now. The stack read again, as it may have
 * changed while the guard was asked: with nothing to step over, or `target` just behind the flow, the close is the plain one.
 */
function closeOverFlow(target: Place, owns: Owns): void {
  const k = ownedRun(owns);
  const next = moved(target);
  if (!overFlow(k, next)) return goUpNow(target, Math.max(k, 1));
  const at = write(next);
  const first = cursor - k + 1;
  const on = shownOn();
  const under = underFor(next, place(), shownUnder(), true);
  leaving(next, true);
  lapsedOn = null;
  if (next.project !== place().project) the().view(next.project);
  navigated(place(), next, { back: true, at: on });
  show(next);
  stepping = { to: entryAt(first)!, timer: setTimeout(lapsed, 1500), then: at, by: first - cursor, on: first, under };
  history.go(first - cursor);
}

/** How many entries, from the shown one back, a flow owns (`closeTo`): 0 when the shown one is not the flow's. */
function ownedRun(owns: Owns): number {
  let k = 0;
  while (cursor - k >= base && owns(parse(entryAt(cursor - k)!), beneath.get(cursor - k) ?? null)) k++;
  return k;
}

/**
 * The screen just before a flow's entries (`owns`, as `closeTo` walks them) in this session: where leaving the flow
 * goes, and what its Back says. Null when the flow starts the stack (opened from outside); a reload keeps
 * what is behind it (`hydrate`).
 */
export function beforeFlow(owns: Owns): Place | null {
  navTick();
  const k = ownedRun(owns);
  const at = k > 0 ? entryAt(cursor - k) : undefined;
  return at === undefined ? null : parse(at);
}

/** Forward to the screen a Back left (the browser's own Forward). False with none ahead. */
export function goForward(): boolean {
  if (stepping) return true;
  if (entryAt(cursor + 1) === undefined) return false;
  step(1);
  return true;
}

/**
 * "Other": a project's tasks in no outcome, listed on a page of their own as an outcome's are
 * (`#/p/<project>/o/other`, a task in it `#/p/<project>/o/other/i/<item>`). Never an outcome's id: those are `out_…`.
 */
export const OTHER_OUTCOME = "other";

/** Whether an outcome screen's id is "Other", a project's tasks in no outcome. */
export function isOtherOutcome(id: string | null | undefined): boolean {
  return id === OTHER_OUTCOME;
}

/** What the outcome screen is keyed on: its id, and for "Other" its project too (`<project>\u0001other`). */
export function outcomeKey(project: string | null, id: string): string {
  return `${isOtherOutcome(id) ? (project ?? "") : ""}\u0001${id}`;
}

/**
 * Where a task opens: on its outcome's page, or on its project's "Other" when it has none. Null when it has neither an
 * outcome nor a project to be listed in.
 */
export function taskPlace(project: string | null | undefined, itemId: string, outcomeId?: string | null): Place | null {
  if (!itemId) return null;
  if (outcomeId) return { project: project || null, screen: { kind: "outcome", id: outcomeId, item: itemId } };
  return project ? { project, screen: { kind: "outcome", id: OTHER_OUTCOME, item: itemId } } : null;
}

/**
 * Where a reference to a task opens straight away: on its outcome's page or its project's "Other", only once the
 * device holds its row (`item`, its outcome said). Null while the row is unread (a closed task, one never synced):
 * then it is asked of the hub by id first (`openEntity`), as a reference names its project but never its outcome.
 */
export function taskRefPlace(project: string | null | undefined, itemId: string, item: { outcome?: string | null } | null | undefined): Place | null {
  if (!item) return null;
  return taskPlace(project, itemId, item.outcome || null) ?? { project: project || null, screen: { kind: "none" } };
}

/**
 * The screen above this one, for a Back with no screen behind it in this session (an address opened from outside, a
 * notification): a Settings page its area, an area the list of areas; an ask or a notice its Inbox, a
 * project's Inbox the project; a routine its list; a thread's run or lineage the thread, a thread its project; a task
 * its outcome, an outcome its project (on a phone the Overview that lists it, where there is one); a board post its channel, a channel the board, the board its project; a wiki
 * page its folder, a folder the wiki above it, a project's wiki the project and a contact's the contact; a file
 * expanded the file, a file or folder the folder it is in; a Deliverable compared or expanded the Deliverable, a
 * Deliverable its project; an Assistant page its tab, a chat the Assistant; a View its project's views. None for a
 * screen at the top of its own (Home, the Inbox, Routines, Files, Usage, the Assistant, the list of Settings areas).
 */
export function parentOf(p: Place): Place | null {
  const s = p.screen;
  const projectHome = (): Place | null => (p.project ? { project: p.project, screen: { kind: "none" } } : null);
  switch (s.kind) {
    case "settings-page":
      if (s.unknown) return settingsAt();
      // A project's page stands in the list of areas, never under a page of Projects of its own (none is drawn).
      if (s.area === "projects" && (s.path?.length ?? 0) <= 1) return settingsAt();
      if (s.area && s.path?.length) return settingsAt(s.area, ...s.path.slice(0, -1));
      return s.area ? settingsAt() : null;
    case "needs":
      if (s.ask || s.notice || s.history) return { project: p.project, screen: { kind: "needs", ...(s.home && !p.project ? { home: true } : {}) } };
      return projectHome();
    case "runs":
      if (s.id) return { project: p.project, screen: { kind: "runs" } };
      return projectHome();
    case "thread":
      // A run's lineage steps to the run first, then the run to its thread, then the thread to its project.
      if (s.lineage) return { project: p.project, screen: { kind: "thread", id: s.id, ...(s.run ? { run: s.run } : {}) } };
      if (s.run) return { project: p.project, screen: { kind: "thread", id: s.id } };
      return { project: p.project, screen: { kind: "none" } };
    case "new":
      return { project: p.project, screen: { kind: "none" } };
    case "outcome":
      if (s.item) return { project: p.project, screen: { kind: "outcome", id: s.id } };
      // A phone's bare project is the sidebar's list, which has no outcomes then: they are on the Overview it opens.
      return { project: p.project, screen: { kind: p.project && phone() && overviewOffered() ? "overview" : "none" } };
    case "board":
      if (s.channel && s.post) return { project: p.project, screen: { kind: "board", channel: s.channel } };
      if (s.channel) return { project: p.project, screen: { kind: "board" } };
      return { project: p.project, screen: { kind: "none" } };
    case "wiki": {
      // A page's folder is its slug up to the last `/`; a folder's is the one above it. The top of a wiki is its
      // project, or the contact's page in the Assistant.
      const at = s.slug ?? s.folder;
      const scope = s.contact ? { contact: s.contact } : {};
      const wikiOf = (folder?: string): Place => ({ project: s.contact ? null : p.project, screen: { kind: "wiki", ...scope, ...(folder ? { folder } : {}) } });
      if (at !== undefined && at !== "") {
        const cut = at.lastIndexOf("/");
        return wikiOf(cut > 0 ? at.slice(0, cut) : undefined);
      }
      if (s.folder !== undefined) return wikiOf();
      if (s.contact) return { project: null, screen: { kind: "assistant", tab: "approved", sel: s.contact } };
      return { project: p.project, screen: { kind: "none" } };
    }
    case "files": {
      if (s.view || s.note) return { project: null, screen: { kind: "files", ...(s.node ? { node: s.node } : {}), ...(s.path ? { path: s.path } : {}) } };
      if (!s.node) return null;
      if (!s.path) return { project: null, screen: { kind: "files" } };
      const up = folderOf(s.path);
      return { project: null, screen: { kind: "files", node: s.node, ...(up ? { path: up } : {}) } };
    }
    case "deliverable":
      if (s.view || s.compare || s.note) return { project: p.project, screen: { kind: "deliverable", id: s.id, ...(s.rev ? { rev: s.rev } : {}), ...(s.page ? { page: true } : {}) } };
      return { project: p.project, screen: { kind: "none" } };
    case "assistant":
      return s.add || s.sel ? { project: null, screen: { kind: "assistant", tab: s.tab ?? "approved" } } : null;
    case "chat":
      return { project: null, screen: { kind: "assistant", tab: "approved" } };
    case "view":
      // Its Customize panel closes first.
      if (s.customize) return withoutPanel(p);
      return { project: p.project, screen: { kind: "views" } };
    case "views":
      return projectHome();
    case "roles":
      return { project: p.project, screen: s.role ? { kind: "roles" } : { kind: "none" } };
    case "queue":
    case "overview":
    case "agent-discussions":
    case "deliverables":
      return { project: p.project, screen: { kind: "none" } };
    default:
      return null;
  }
}

/** A View's address without its Customize panel; any other place as it is. */
export function withoutPanel(p: Place): Place {
  if (p.screen.kind !== "view" || !p.screen.customize) return p;
  const { customize: _panel, ...screen } = p.screen;
  return { project: p.project, screen };
}
/** Whether a move only opens or closes the panel beside the View it stays on: the same screen, however it is told. */
const panelOnly = (from: Place, to: Place): boolean =>
  from.screen.kind === "view" && to.screen.kind === "view" && !!from.screen.customize !== !!to.screen.customize && from.project === to.project && from.screen.slug === to.screen.slug;

/** How many screens up from one are read. */
const ABOVE_MAX = 16;
/**
 * The screens above `p`, nearest first: the app's structure (`registerStructure`), else each one's own address,
 * a loop never followed. A structure that could not be read never keeps a Back from going.
 */
function aboveOf(p: Place, under: Under | null): Place[] {
  if (structure) {
    try {
      return structure.above(p, under);
    } catch (err) {
      console.error("The screens above could not be read:", err);
    }
  }
  const out: Place[] = [];
  const seen = new Set<string>([write(p)]);
  for (let at = parentOf(p); at && out.length < ABOVE_MAX && !seen.has(write(at)); at = parentOf(at)) {
    seen.add(write(at));
    out.push(at);
  }
  return out;
}
/** What `to` stands under, opened from `from` (`Structure.under`): none where there is no structure, or it fails. */
function underFor(to: Place, from: Place, under: Under | null, replace: boolean): Under | null {
  try {
    return structure?.under(to, { from, under, replace }) ?? null;
  } catch (err) {
    console.error("What a screen was opened under could not be read:", err);
    return null;
  }
}
/** The screen above `p`. `under`: what it was opened under; left out, the shown screen's own when `p` is that one. */
export function upOf(p: Place, under: Under | null = write(p) === shown ? currentUnder() : null): Place | null {
  return aboveOf(p, under)[0] ?? null;
}

/**
 * What the app's one Back does from here, not yet done; null when there is nowhere to go back to (Home; on a phone, any
 * root the dock or More opens, whatever is behind it). In order: a step already on its way takes it (none is asked twice);
 * nothing with the phone's drawer on screen (a root: never the hidden history behind it);
 * back to the screen this one was opened from in this session (the browser's own entry); up to the screen above
 * (`parentOf`, written over the screen's own entry so the two never loop); on a phone, out of a screen no list holds (the
 * Terminal, a root with no dock, too) to its project's or Home's list, written over too.
 */
function backMove(): (() => void) | null {
  if (atPhoneRoot()) return null;
  if (stepping) return () => {};
  if (phone() && drawer()) return null;
  if (cursor > base) return () => step(-1);
  const here = place();
  const up = upOf(here);
  if (up) return () => goUp(up);
  if (phone() && !docked(here) && !TOP_SCREENS.has(here.screen.kind)) return () => goUp({ project: here.project, screen: { kind: "none" } });
  return null;
}

/**
 * Where the app's one Back (`back`) lands from here, not yet gone to: the screen behind in this session, else the one
 * above, else (on a phone) the project's or Home's list. Null when Back goes to no screen: a phone's root or its
 * drawer is on screen, a step is already on its way, or there is nowhere to go.
 */
export function backTarget(): Place | null {
  navTick();
  if (atPhoneRoot()) return null;
  if (stepping) return null;
  if (phone() && drawer()) return null;
  if (cursor > base) return previousPlace();
  const here = place();
  const up = upOf(here);
  if (up) return moved(up);
  if (phone() && !docked(here) && !TOP_SCREENS.has(here.screen.kind)) return { project: here.project, screen: { kind: "none" } };
  return null;
}

/** Screens a phone never leaves for a list by Back: the setup guide stands alone. */
const TOP_SCREENS: ReadonlySet<Screen["kind"]> = new Set(["none", "onboarding"]);

/** Whether the app's one Back goes anywhere from here (`back`): an edge swipe shows itself only then. */
export function canGoBack(): boolean {
  navTick();
  return backMove() !== null;
}

/**
 * The app's one Back: the header's Back, an edge swipe and Android's system Back (`shell/swipeBack.ts`), and the
 * keyboard's (Cmd+[, Alt+Left), the same on every surface. False when there is nowhere to go back to: the device does
 * what it does then. A Back a leave guard holds (`beforeLeave`: unsaved edits kept) is still true: handled here, so
 * Android's Back or an edge swipe never leaves the app instead.
 */
export function back(): boolean {
  const move = backMove();
  if (!move) return false;
  move();
  return true;
}

/**
 * Which way each move goes, as a phone shows it (Wave N9b, `shell/spatialTransition.ts`): said at once, as the move is
 * made and before its screen is drawn, to whatever plays it (`App.tsx`), so the screen left can be read as it was. The
 * move itself never waits for it. A swipe back the finger carried (`swipeBack.ts` marks it) is not played again: it is
 * told as `carried`, as one the browser drew itself is, so that nothing else moves for it either.
 */
type NavListener = (dir: NavDir, from: Place, to: Place, carried: boolean) => void;
const navListeners = new Set<NavListener>();
let lastNav: NavDir = "none";
/** Hears which way each move goes; the returned function stops it. */
export function onNavTransition(fn: NavListener): () => void {
  navListeners.add(fn);
  return () => void navListeners.delete(fn);
}
/** Which way the last move went. */
export function navTransition(): NavDir {
  return lastNav;
}
/** Whether `to` is a screen above `from` (`upOf`, climbed; 16 at most, a loop never followed): a move there goes back. */
export function isAncestor(to: Place, from: Place, under: Under | null = write(from) === shown ? currentUnder() : null): boolean {
  const target = write(to);
  return aboveOf(from, under).some((p) => write(p) === target);
}
/**
 * A Back the browser drew itself (`PopStateEvent.hasUAVisualTransition`: Safari's own edge swipe in a tab, Chrome's
 * back gesture): its pop is never slid again. Set by the popstate, taken by the move it lands as.
 */
let uaTransition = false;
/** The next `go` is the app's own Back going up (`goBack`, `closeTo`, the one Back): a pop, whatever the depths say. */
let goingUp = false;
/**
 * Up to `up`, written over the shown entry, as a Back, once the screen shown may be left (`beforeLeave`). The pop is
 * marked only around the approved move itself (`goUpNow`), never across a guard's await.
 */
function goUp(up: Place): void {
  if (returning()) return;
  guarded(moved(up), shownPlace(), () => goUpNow(up));
}
/** `goUp` once the screen shown may be left: the move itself, marked as the app's own Back going up. */
function goUpNow(up: Place, behind = 1): void {
  goingUp = true;
  try {
    goNow(up, { replace: true }, behind);
  } finally {
    goingUp = false;
  }
}
/** `at`: the entry the screen left stands on, where the cursor has gone on already (the browser's own step). */
function navigated(from: Place, to: Place, { at = cursor, ...how }: { step?: number; replace?: boolean; back?: boolean; at?: number }): void {
  const swiped = consumeSwipeBackCommit();
  const drawn = uaTransition;
  uaTransition = false;
  // No screen is left: nothing slides or comes up, and what the last move started goes on.
  if (panelOnly(from, to)) return;
  let dir: NavDir = "none";
  try {
    dir = classifyNav({ phone: phone(), reduced: reducedMotion(), from: write(from), to: write(to), fromRoot: isRoot(from), toRoot: isRoot(to), toIsAncestor: isAncestor(to, from, beneath.get(at) ?? null), ...how });
  } catch {
    dir = "none";
  }
  // The finger already carried the screen off (`swipeBack.ts`), or the browser drew its own Back: the pop is drawn as it
  // lands, never slid again.
  if ((swiped || drawn) && dir === "pop") dir = "none";
  lastNav = dir;
  for (const fn of navListeners) {
    try {
      fn(dir, from, to, swiped || drawn);
    } catch {
      // A transition that could not play never keeps the move from being made.
    }
  }
}

/**
 * A step through the history in flight (`history.go` lands later, on its popstate and hashchange): the address it goes
 * to, and the moves asked before it lands. Until then the browser's entry is still the one it leaves, though the screen
 * it goes to is up already (`stepBy`), so a move asked meanwhile would step from the wrong entry (twice back: the first
 * entry, Home); it waits for the step instead.
 */
/** `then`: the address written over the entry the step lands on (`closeTo` stepping back over a flow onto its first). */
/** `kept`: `then` is that same entry's own address said better (`replacePlace`): a jump's entry stays one. */
/** `by`, `on`: how far it goes, and the absolute index of the entry it lands on. */
/** `under`: what `then` stands under (`Under`), written with it. */
/** `reset`: a phone's root on its way to the stack's first entry (`toRoot`): `then` is the whole stack once it lands. */
let stepping: { to: string; timer: ReturnType<typeof setTimeout>; then?: string; kept?: boolean; by: number; on: number; reset?: boolean; under?: Under | null } | null = null;
let waiting: Array<() => void> = [];
let landings: Array<() => void> = [];
/** Whether a step through the history is on its way: the address (never the place) still reads as it was. */
export function stepInFlight(): boolean {
  return stepping !== null;
}
/**
 * Runs `fn` once no step is on its way: now, or as the one in flight lands, before the moves asked meanwhile. For a
 * screen that has to read the stack behind it but may be put up before the browser is on its entry (Files).
 */
export function afterStep(fn: () => void): void {
  if (stepping) landings.push(fn);
  else fn();
}
/**
 * How many entries the screen up is from the one the browser still stands on: a step's own count from when its screen is
 * put up until it lands, else 0. For what asks the browser which entry it is on as it mounts (Inbox History).
 */
export function stepAhead(): number {
  return stepping?.by ?? 0;
}
/**
 * The entry the screen shown stands on, and what it was opened under, for the one move a guard just let leave it while the
 * browser stands on another (`guarded`): the way back is over by then, and the move is made from where the browser is. Null
 * otherwise.
 */
let lapsedOn: number | null = null;
let lapsedUnder: Under | null = null;
/** The entry the screen shown stands on: the cursor's, but after a step dropped, or a refused one not undone (`restoring`). */
const shownOn = (): number => lapsedOn ?? restoring?.home ?? cursor;
/** What the screen shown was opened under. */
const shownUnder = (): Under | null => (lapsedOn !== null ? lapsedUnder : (beneath.get(shownOn()) ?? null));
/** The step landed (or never will: 1.5 s at most, a busy machine's traversal included): the moves asked meanwhile, in order. */
function landed(): void {
  // A step that lands on the address already drawn (no hashchange will come): no move takes the swipe's or the
  // browser's mark, so neither is left armed to hide the next real Back.
  if (norm(location.hash) === shown) {
    lapsedOn = null;
    clearSwipeBackCommit();
    uaTransition = false;
  }
  if (!stepping) return resume();
  clearTimeout(stepping.timer);
  const { to, then, kept, reset, under } = stepping;
  stepping = null;
  if (then !== undefined && norm(location.hash) === to) {
    // On the stack's first entry: a phone's root is written over it, and is all the stack holds.
    if (reset) onlyEntry(then);
    else {
      // Landed on the flow's first entry: it becomes the screen already shown, written over where it stands.
      entries[cursor - base] = then;
      if (!kept) {
        jumped.delete(cursor);
        setBeneath(cursor, under);
      }
      history.replaceState(stamp(then), "", then);
    }
  }
  // Its screen was up before it landed (`shownEntry`): what is behind it is read from the cursor again.
  told();
  resume();
}
/**
 * What waited for a step to land, run. After one that another traversal overtook (`overtaken`): once that one is answered,
 * and the browser is on the entry of the screen it left shown. Asked for by one of them as it runs (`guarded`), it leaves
 * the rest to the run on its way, so none goes ahead of the one running.
 */
function resume(): void {
  if (resuming || stepping || returning() || (asking && restoring)) return;
  resuming = true;
  try {
    runWaiting();
  } finally {
    resuming = false;
  }
}
let resuming = false;
function runWaiting(): void {
  const ready = landings;
  landings = [];
  // One that starts a step of its own: the rest, and the moves below, wait for that one. One that throws never stops the
  // others, nor the moves.
  for (const fn of ready) {
    try {
      afterStep(fn);
    } catch (err) {
      console.error("What waited for a step to land failed:", err);
    }
  }
  const moves = waiting;
  waiting = [];
  for (const move of moves) move();
}
/**
 * `stepBy`, once the screen shown may be left for the entry `by` away (`beforeLeave`). Dropped while the step back a no
 * takes is on its way (`returning`), as one is while a step of the app's is: the entry read now is not the shown one's.
 */
function step(by: number): void {
  if (returning()) return;
  const to = entryAt(cursor + by);
  if (to === undefined) return;
  // Onto the shown screen's own entry, its way back given up: that way taken again. No screen is left, and the address the
  // screen has since (`readdressed`) is written there as it lands.
  if (restoring && !asking && cursor + by === restoring.home) {
    restoring.wait = RETURN_MS;
    return comeBack();
  }
  // A step taken by what waited on the way back is the one on its way: this one is dropped, as any is then (`goBack`).
  guarded(parse(to), shownPlace(), () => void (stepping || stepBy(by)));
}
/**
 * `by` entries back (negative) or forward through this session's stack, as the browser's own buttons do. Its leave
 * guards already said go on: its hashchange never asks them again (`stepping`).
 *
 * The screen it goes to is known, so it is put up now, in the press's own turn, and the history follows: WebKit lands a
 * `history.go` some 150ms later, and a Back that waited for it stood still under the finger that long. Its popstate then
 * finds the place already there and only lands the step. The cursor goes with the screen, so a Back's label and the
 * entry behind are that screen's from its first frame. `left`: the move that asked for the step put the screen up itself
 * (a `replace` onto the entry behind). A step onto another entry of the shown address draws nothing, and that
 * entry is the screen's own from the press all the same: a pick made before it lands is written there (`replacePlace`).
 */
function stepBy(by: number, left = false): void {
  const to = entryAt(cursor + by);
  if (to === undefined) return;
  if (stepping) clearTimeout(stepping.timer);
  const draws = !left && to !== shown;
  const on = shownOn();
  // In flight before anything is told: a move a listener asks for meanwhile waits for the step, as any other does.
  stepping = { to, timer: setTimeout(lapsed, 1500), by, on: cursor + by };
  if (draws) {
    // Stamped before the screen is put up, as a popstate stamps it: Usage and Inbox History read it as they mount.
    pressedSince = false;
    traversedAt = Date.now();
    putUp(parse(to), cursor + by - on, on);
  }
  lapsedOn = null;
  cursor += by;
  told();
  history.go(by);
}
/**
 * A step not landed in time. One the browser is only slow with lands later, on the screen already up. One it dropped
 * leaves the history where it stood, so the cursor goes back there too, and the screen up stays on its own entry, as after a
 * way back given up (`restoring`): no other is written over for it.
 */
function lapsed(): void {
  if (stepping?.reset) {
    // A root is all there is wherever the history stands. Landing after all, it is told by the entry it lands on (`late`).
    late = stepping.on;
    freshStack(stepping.then!);
    return landed();
  }
  const s = ours();
  if (stepping && s && s.pillIdx >= base && s.pillIdx < base + entries.length) {
    const step = stepping;
    cursor = s.pillIdx;
    if (step.on !== cursor && norm(location.hash) !== shown) {
      adrift(step);
      step.then = undefined;
    }
    told();
  }
  landed();
}
/**
 * The browser stands on another entry than the screen's (`home`) with no no said: a step of ours that put the screen up was
 * dropped (`lapsed`) or overtaken (`overtaken`). As on a way back (`Return`), not yet taken. What the step was to write over
 * the entry it goes to (`then`) is written once the browser is there.
 */
function adrift(from: number | NonNullable<typeof stepping>): Return {
  const step = typeof from === "number" ? undefined : from;
  const home = typeof from === "number" ? from : from.on;
  const r: Return = (restoring = { home, went: cursor, steps: [], wait: RETURN_MS, then: [] });
  if (step?.then !== undefined && !step.kept) readdress(r, step.under ?? null, false);
  else if (entryAt(home) !== shown) readdress(r);
  return r;
}
/**
 * A traversal of the browser's own lands while a step of the app's is in flight (WebKit drops the step for it; another browser
 * may have been asked it first): the member's latest, asked of the screen the step put up as any is, and a no goes to that
 * screen's entry. The step may land yet: known as ours then, never asked about.
 */
function overtaken(step: NonNullable<typeof stepping>): void {
  clearTimeout(step.timer);
  stepping = null;
  cursor = step.on - step.by;
  const r = adrift(step);
  r.steps.push({ by: step.by, from: [cursor], app: true });
  r.timer = setTimeout(overdue, r.wait);
}
/** The entry a root's step (`toRoot`) taken as dropped was going to: the screen shown is written over it, should it land yet. */
let late: number | null = null;
/** How many times a phone's root was opened by a press, each starting the stack again (`toRoot`). */
let rootsOpened = 0;
export function stackStarted(): number {
  return rootsOpened;
}
/**
 * How many times a press wrote another screen over each entry (a phone's root over the stack's first, a `replace` over
 * the shown one), by the browser's own name for it (`entryShown`). The entry keeps that name, so by the name alone a
 * screen opened afresh on it reads as one gone back to. By name, never by index: an entry of a stack let go is given
 * another index as the browser comes back to it (`synced`). `replacePlace` stays on its screen, and is not counted.
 */
const writtenOver = new Map<string, number>();
export function timesWrittenOver(entry: string): number {
  return writtenOver.get(entry) ?? 0;
}
/** Whether the screen up was opened by a press since the browser last stepped through its history (`lastTraversalAt`). */
let pressedSince = false;
export function pressedSinceStep(): boolean {
  return pressedSince;
}
/**
 * How far the stack's first entry is from the shown one, for a root to be written over it (`toRoot`). 0, the shown one
 * itself, where the browser no longer has the first: it keeps fewer entries than the stack (50, in Chromium), and would
 * drop the step.
 */
const toFirst = (): number => (cursor - base >= history.length ? 0 : base - cursor);
/** The stack made of `at` alone, written over its first entry, which the browser stands on. */
function onlyEntry(at: string): void {
  entries = [at];
  jumped.clear();
  beneath.clear();
  history.replaceState(stamp(at), "", at);
}
/**
 * A phone's root is all its stack holds: `at`, put up already, is written over the shown entry when that is the stack's
 * first, else over the first once the browser is back on it, so nothing is left behind a root, for the app's Back or the
 * browser's own (Safari's edge swipe in a tab). A move asked before it lands waits for it (`goNow`).
 */
function toRoot(at: string): void {
  if (cursor === base) {
    onlyEntry(at);
    return told();
  }
  const by = toFirst();
  if (by === 0) {
    freshStack(at);
    return told();
  }
  stepping = { to: entryAt(base)!, timer: setTimeout(lapsed, 1500), then: at, by, on: base, reset: true };
  cursor = base;
  told();
  history.go(by);
}
/**
 * Where the cursor stood before the browser's own traversal (its Back or Forward, an edge swipe, Android's Back, an
 * address typed): read as it lands, so a move a leave guard holds is stepped back to the entry it left.
 */
let traversedFrom: number | null = null;
/**
 * The address a step the app took is on its way to (`stepBy`), kept from its popstate to its hashchange (a browser fires
 * popstate at once and hashchange in a later task): its leave guards already said go on, so its hashchange never asks
 * them again. Let go once read, by the next traversal, or after `STEP_MS` (a step to the same address has no hashchange).
 */
let appStepTo: string | null = null;
let appStepTimer: ReturnType<typeof setTimeout> | undefined;
const STEP_MS = 1500;
/**
 * The way back to the entry of the screen shown (`home`), from a no to the browser's own traversal until the browser
 * stands on it again. The step back (`history.go`) lands later, and a Back pressed meanwhile may land first. What becomes
 * of the step then is the browser's own: Firefox takes it from an entry one of those Backs went to, so it lands short, and
 * may land it after a Back asked later; WebKit keeps only the latest traversal asked, so it never lands; Chromium does
 * either. So it is never counted on: where the browser stands is read at each popstate, and it is stepped again from
 * there, until it is home. No entry is written.
 */
interface Return {
  /** The entry of the screen shown, by absolute index. */
  home: number;
  /** The entry the member's own latest traversal went to: where a yes goes, wherever a step of ours landed since. */
  went: number;
  /**
   * The steps asked of the browser and not seen to land, oldest first: how far each goes, and the entries the browser
   * stood on since it was asked, any of which it may be taken from. `app`: the app's own step, overtaken (`overtaken`),
   * never one to `home`, so none waits for it, and not always told from the member's own (`ownStep`).
   */
  steps: Array<{ by: number; from: number[]; app?: boolean }>;
  /** Runs while a step may still land; undefined once it is given up. */
  timer?: ReturnType<typeof setTimeout>;
  /** How long the next step is given to land. */
  wait: number;
  /** Whether one of ours landed since the latest was asked: the browser is slow, and steps. */
  heard?: boolean;
  /** The moves asked meanwhile, run in order once home. */
  then: Array<() => void>;
  /**
   * The address the latest `replacePlace` in `then` was asked over, and those before it on the same screen: each is
   * dropped once a `go` left it, and all of them once a later pick was made at once or said the address shown (null).
   */
  over?: { at: string | null };
  /**
   * Set once the screen has another address than its entry with the browser not there (`readdress`), to be written over
   * `home` when it is: what the browser's own entry still holds, and how that one was opened.
   */
  readdressed?: { at: string; under: Under | null; jump: boolean };
}
let restoring: Return | null = null;
/** How long a step back is given to land before it is taken again, twice as long each time, and the longest given. */
const RETURN_MS = 200;
const RETURN_MAX_MS = 800;
/** Whether the browser stands on another entry than the shown screen's, a step back to it on its way. */
function returning(): boolean {
  return restoring !== null && restoring.timer !== undefined && cursor !== restoring.home;
}
/**
 * One step from where the browser stands to the shown screen's entry, unless one is on its way or a check decides. `past`:
 * a step of ours went past that entry or off it (a slow browser took two asked for the one way), so none is waited for.
 */
function comeBack(past = false): void {
  const r = restoring;
  if (!r || asking || cursor === r.home || (!past && r.timer !== undefined && r.steps.some((s) => !s.app))) return;
  clearTimeout(r.timer);
  r.heard = false;
  const by = r.home - cursor;
  r.steps.push({ by, from: [cursor] });
  r.timer = setTimeout(overdue, r.wait);
  history.go(by);
}
/**
 * The step never landed: taken again from where the browser stands, given longer unless one of ours did land. Given up
 * after the longest wait with none, `home` still kept.
 */
function overdue(): void {
  const r = restoring;
  if (!r) return;
  r.timer = undefined;
  if (cursor === r.home && !asking) return cameBack();
  if (!asking && (r.heard || (r.wait *= 2) <= RETURN_MAX_MS)) return comeBack();
  // Given up: a later traversal is the member's own, however far it goes.
  r.steps = [];
  if (atShown()) return cameBack();
  // The browser will not step: the moves that waited are made from where it stands, never lost. `home` is let go only by
  // one the guards let through (`guarded`), so a no still knows the entry to come back to.
  if (!asking) for (const move of r.then.splice(0)) move();
  resume();
}
/**
 * Whether the browser stands on the screen shown, no check on its way: on its entry (`home`), or, the way back given up, on
 * another of the same address, which is the screen's own from then on.
 */
function atShown(): boolean {
  const r = restoring;
  return r !== null && !asking && (cursor === r.home || (r.timer === undefined && entryAt(cursor) === shown));
}
/** The shown screen's entry said as the screen is now, the browser not on it: written there once it is (`applyLocation`). */
function readdress(r: Return, under = beneath.get(r.home) ?? null, jump = jumped.has(r.home)): void {
  r.readdressed ??= { at: entryAt(r.home)!, under: beneath.get(r.home) ?? null, jump: jumped.has(r.home) };
  entryIs(r.home, shown, under, jump);
}
/** The shown screen's entry let go before the browser was on it again: `entries` says what the browser holds there. */
function unreaddressed(r: Return): void {
  const was = r.readdressed;
  r.readdressed = undefined;
  if (was && r.home >= base && r.home < base + entries.length) entryIs(r.home, was.at, was.under, was.jump);
}
/** What the stack says of the entry `i`. */
function entryIs(i: number, at: string, under: Under | null, jump: boolean): void {
  entries[i - base] = at;
  setBeneath(i, under);
  if (jump) jumped.add(i);
  else jumped.delete(i);
}
/** The way back is over: the moves asked meanwhile, in order. */
function cameBack(): void {
  const r = restoring;
  if (r) {
    unreaddressed(r);
    clearTimeout(r.timer);
    restoring = null;
    for (const move of r.then) move();
  }
  resume();
}
/**
 * A popstate while on the way back, the browser having stood on `before`: whether it is a step of ours that landed (or no
 * step at all), which asks nothing, or the member's own traversal.
 *
 * The app's own step, overtaken by a Back, lands on the entry it was asked for, or short of it, where the member's Forward
 * after that Back lands too. A step of several entries (a flow closed) has the entry it was asked for where the member's
 * next Back lands too, once the one before is a single entry short of it. Either way it is taken for the step only while the
 * screen that step put up is the one to stay. That screen left, or still asked about, it is the member's latest: undone, a
 * press would be lost, while the step followed there only leaves the screen where that step and the Back come to together,
 * or on the entry the close was going to. That entry holds the close's screen, unless the close was to be written over the
 * flow's first (`closeTo`) and the Back was let through before the step landed: the write is dropped then (`accepted`), and
 * it is the flow's first screen that shows.
 */
function ownStep(r: Return, before: number): boolean {
  if (cursor === before) return true;
  const i = r.steps.findIndex((s) => s.from.includes(cursor - s.by));
  const found = r.steps[i];
  const pressed = found?.app === true && (cursor - found.by !== found.from[0] || Math.abs(cursor - before) === 1);
  const members = pressed && (asking || r.home !== found.from[0]! + found.by);
  if (members) r.steps.splice(i, 1);
  for (const s of r.steps) s.from.push(cursor);
  if (i < 0 || members) return false;
  // One asked before it is taken as lost: it would have landed first. (Landing yet, on a browser held up, it asks.)
  r.steps.splice(0, i + 1);
  return true;
}
/** When the browser last stepped through its history (Back, Forward, an edge swipe): its popstate, as it began. */
let traversedAt = 0;
/**
 * When the browser last stepped through its history (`Date.now()`), stamped as its popstate begins, before the screen it
 * lands on is put up: a screen that keeps its own choices for a step back to it (Usage) reads it as it mounts.
 */
export function lastTraversalAt(): number {
  return traversedAt;
}

/**
 * The browser landed on an entry (Back, Forward, a step the app took, an edge swipe, an address typed): the screen it
 * holds put up at once. Run by its `popstate` and again by its `hashchange`, the second finding the place already there:
 * WebKit paints between the two, so waiting for the `hashchange` would show the screen left for a frame. A step to an
 * entry of the same address changes no hash: its popstate alone says it landed. A Back the browser drew itself is marked
 * by its popstate (`hasUAVisualTransition`) and taken by the move it lands as.
 */
function applyLocation(pop: boolean, e?: Event): void {
  let was: number;
  let appStep: boolean;
  if (pop && stepping && !stepping.reset && ours()?.pillIdx !== stepping.on && norm(location.hash) !== shown) overtaken(stepping);
  const before = cursor;
  if (pop && late !== null && !stepping && !restoring && ours()?.pillIdx === late) {
    // A root's step taken as dropped (`lapsed`) lands after all, on a screen left long since: the one shown is kept.
    late = null;
    lapsedOn = null;
    freshStack(shown);
    return told();
  }
  if (pop) {
    // Stamped before anything is put up: a screen drawn by this step (Usage) reads it as it mounts. A root's own step
    // (`toRoot`) is a press, never a Back.
    if (!stepping?.reset) traversedAt = Date.now();
    uaTransition = Boolean((e as (PopStateEvent & { hasUAVisualTransition?: boolean }) | undefined)?.hasUAVisualTransition);
    if (!stepping?.reset) pressedSince = false;
    was = traversedFrom = restoring ? restoring.home : cursor;
    clearTimeout(appStepTimer);
    appStepTo = stepping ? stepping.to : null;
    if (appStepTo !== null) appStepTimer = setTimeout(() => void (appStepTo = null), STEP_MS);
    appStep = stepping !== null;
  } else {
    // The browser is where its latest popstate left it, and that popstate did all there was to do, whichever traversal this
    // is of: it neither asks again on the way back (`restoring`), nor ends a step of the app's still to land (`stepping`).
    // A step's screen is up before it lands, and the cursor with it (`stepBy`): the browser is on the entry it left.
    if ((restoring || stepping) && norm(location.hash) === entryAt(stepping ? stepping.on - stepping.by : cursor)) return;
    // The entry the browser left: the popstate's (an address typed, or set by `location.hash`, brings one too in
    // Chromium, WebKit and Firefox), else the one shown now.
    was = traversedFrom ?? cursor;
    traversedFrom = null;
    // A step the app took (its guards already asked), landed by its popstate before this task ran.
    appStep = stepping !== null || (appStepTo !== null && norm(location.hash) === appStepTo);
    appStepTo = null;
    clearTimeout(appStepTimer);
  }
  // On the shown screen's entry again, its address changed meanwhile (`replacePlace`): written over it now, before it is read.
  if (restoring?.readdressed !== undefined && ours()?.pillIdx === restoring.home) {
    cursor = restoring.home;
    restoring.readdressed = undefined;
    history.replaceState(stamp(shown), "", shown);
  }
  const next = parse(location.hash);
  synced();
  if (stepping?.reset) {
    // On its way to a phone's root, up already: only the stack's first entry ends it. A traversal of the browser's own
    // that lands first is gone past.
    uaTransition = false;
    if (cursor === base && norm(location.hash) === stepping.to) landed();
    return;
  }
  if (restoring) {
    if (entryAt(restoring.home) !== shown) {
      // The stack was let go (an address typed): there is no entry to go back to.
      clearTimeout(restoring.timer);
      restoring = null;
    } else if (pop && ownStep(restoring, before)) {
      uaTransition = false;
      const r = restoring;
      const { home } = r;
      r.heard = true;
      if (cursor !== home) return comeBack(before === home || cursor > home !== before > home);
      landed();
      // Home. One of our steps may still be to land (the browser took a later one first): heard until its time runs out,
      // unless a move waits. (One that waited for a step of the app's may have ended it already: `resume`.)
      if (restoring === r && !asking && (r.steps.length === 0 || r.then.length > 0)) cameBack();
      return;
    } else restoring.went = cursor;
  }
  // How far through the stack it stepped (its popstate syncs first: the hashchange after it finds the place there).
  const step = steppedFrom(restoring ? was : before);
  // A step over a flow on its way to the screen already shown (`closeTo`): the entry it lands on is written over, never
  // drawn, and nothing is left a second time.
  if (stepping?.then !== undefined && norm(location.hash) === stepping.to) return void landed();
  rewrite(next);
  if (write(next) === shown) {
    landed();
    // The member's own step took the browser home.
    if (atShown()) cameBack();
    return;
  }
  // A leave check already on its way decides, with the address it finds when it is answered: the entry shown when the
  // first traversal meanwhile landed is kept (`strayFrom`), so a no steps back to it and a yes arrives where the browser
  // went, never stepping from an entry that moved. The drawn mark of the latest is kept for that arrival, whether the
  // app's own move or the browser's traversal started the check.
  if (asking) {
    if (strayFrom === null) strayFrom = was;
    if (pop) strayDrawn = uaTransition;
    uaTransition = false;
    return;
  }
  // The browser's own Back or Forward (never a step the app took: its guards already said go on) asks the guards before
  // the screen is left. Held: the history steps back to the entry shown, nothing of the screen is touched, and no
  // transition is said. The browser's own drawn Back (`uaTransition`) is kept aside for the move it lands as, if any.
  if (!appStep) {
    const drawn = uaTransition;
    uaTransition = false;
    const answered = (yes: boolean): void => {
      asking = false;
      // A traversal meanwhile: `held` steps back to `was` from wherever it stands; a yes arrives where it went, with
      // the drawn mark of the latest.
      const lastDrawn = strayDrawn;
      const pick = takePicked();
      strayFrom = null;
      strayDrawn = false;
      if (!yes) return held(was, pick);
      uaTransition = lastDrawn;
      accepted(was);
    };
    // On its way from the moment it is asked: Firefox runs popstate and hashchange while a `window.confirm` is open.
    asking = true;
    askedOn = was;
    strayFrom = null;
    strayDrawn = drawn;
    const ok = mayLeave(next, parse(shown));
    if (typeof ok !== "boolean") return void ok.then(answered, () => answered(false));
    if (!ok || strayFrom !== null) return answered(ok);
    asking = false;
    picked = null;
    uaTransition = drawn;
  }
  if (restoring) accepted(was);
  else arrive(next, step, before);
}
window.addEventListener("popstate", (e?: Event) => applyLocation(true, e));
window.addEventListener("hashchange", () => applyLocation(false));

/**
 * A leave guard said no to the browser's own traversal, which left the entry `was`: the history steps back to it. Every
 * no comes here, at once or later: one said between the traversal's popstate and its hashchange (a check that fails at
 * once answers in a microtask, before that later task) is on its way back by then (`restoring`), so that hashchange asks
 * nothing again. `pick`: what `replacePlace` kept meanwhile (`picked`), made on the screen that stays. The moves that
 * waited before it may run at once (the browser already home) and leave that screen: it waits behind them.
 */
function held(was: number, pick: Place | null): void {
  clearSwipeBackCommit();
  if (pick && restoring) {
    replaceAfter(restoring, pick);
    pick = null;
  }
  revertTo(was);
  if (pick) replacePlace(pick);
}

/**
 * The screen held by a leave guard stays: the history is stepped back to its entry (`was`, the entry the browser left),
 * however many traversals land before it is there (`restoring`). Already there (a Back, then a Forward before the answer):
 * the entry is as it was, what it was opened under included. An entry of no stack of this load (an address typed) is
 * written over with the screen shown instead.
 */
function revertTo(was: number): void {
  const own = was >= base && entryAt(was) === shown;
  if (own && was !== cursor) {
    restoring ??= { home: was, went: cursor, steps: [], wait: RETURN_MS, then: [] };
    restoring.wait = RETURN_MS;
    return comeBack();
  }
  entries[cursor - base] = shown;
  if (!own) setBeneath(cursor, letGoUnder?.at === shown ? letGoUnder.under : null);
  letGoUnder = null;
  history.replaceState(stamp(shown), "", shown);
  lapsedOn = null;
  told();
  cameBack();
}

/**
 * The guards said go on to the browser's own traversal, which left the entry `was`: the screen it went to put up. While
 * an earlier no is still on its way back, or a step of the app's was overtaken, that screen's entry is the one to come back
 * to, and the moves that waited for the screen left, or for that step, are dropped.
 *
 * So is a press made after the Back was asked but before it landed over a step of the app's (`overtaken`), though it is the
 * member's latest: it waits for that step as one made before the Back does, and only a landing is heard, never when the
 * browser was asked for it, so the two cannot be told apart. Dropped on purpose: pressed again it goes, while an earlier
 * press let through would take the member off the screen their Back went to.
 *
 * What only waits for the browser to be on the shown screen's entry (`afterStep`) runs once it is there, not as this one
 * is put up.
 */
function accepted(was: number): void {
  const r = restoring;
  if (!r) return arrive(parse(location.hash), steppedFrom(was), was);
  unreaddressed(r);
  r.home = r.went;
  r.wait = RETURN_MS;
  r.then = [];
  waiting = [];
  const running = resuming;
  resuming = true;
  try {
    arrive(parse(entryAt(r.home)!), r.home - was, was);
  } finally {
    resuming = running;
  }
  if (restoring === r) {
    if (cursor !== r.home) comeBack();
    else if (r.timer === undefined || r.steps.length === 0) cameBack();
  }
  resume();
}

/** The screen a step through the history goes to, put up: the one shown, on the entry `at`, left, its way said (`navigated`). */
function putUp(next: Place, step: number, at = cursor): void {
  // Back or Forward leaves the screen as a press does: on a phone the drawer over it is put away, so the screen Back
  // went to is the one seen.
  leaving(next, true);
  // Back or Forward to another project's screen: its threads kept warm first, as a press there does.
  if (next.project !== place().project) {
    try {
      the().view(next.project);
    } catch {
      // Not started yet: the start says which project.
    }
  }
  navigated(parse(shown), next, { step, at });
  show(next);
}

/** The browser's Back or Forward lands: the screen it went to put up, the one shown left on its entry, `was`. */
function arrive(next: Place, step: number, was: number): void {
  if (write(next) === shown) return void landed();
  const on = lapsedOn ?? was;
  lapsedOn = null;
  putUp(next, was + step - on, on);
  uaTransition = false;
  landed();
}

/**
 * A plain click on a link of the app's own (`href="#/…"`) is a move like a press: taken by `go`, so its entry is stamped
 * as this load's own (an unstamped one is read as arriving from outside, a stack of one). A link in a screen's own
 * column (a thread, a doc, a card) is a jump across the app (`via: "jump"`); one in the sidebar, the rail or the dock
 * is not. A click with a key held (a new tab or window), or a link a handler nearer already took, is the browser's.
 */
export function linkMove(e: Pick<MouseEvent, "defaultPrevented" | "button" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey" | "target"> & { composedPath?: () => EventTarget[] }): { to: Place; via?: "jump" } | null {
  if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return null;
  const from = (e.composedPath?.()[0] ?? e.target) as Element | null;
  const a = from?.closest?.("a[href]") as HTMLAnchorElement | null;
  if (!a || (a.target && a.target !== "_self") || a.hasAttribute("download")) return null;
  const href = a.getAttribute("href") ?? "";
  if (!href.startsWith("#/")) return null;
  return { to: parse(href), ...(a.closest(".main") ? { via: "jump" as const } : {}) };
}
// On the window, so it runs after Solid's own handlers (delegated at the document): a link whose handler took the click
// (`preventDefault`) is left to it.
if (typeof document !== "undefined") {
  window.addEventListener("click", (e) => {
    const m = linkMove(e);
    if (!m) return;
    e.preventDefault();
    // A link in a screen's words, or beside it, is no step down its structure: what it opens stands under its default parent.
    go(m.to, { ...(m.via ? { via: m.via } : {}), under: null });
  });
}

/** For measuring a switch: when the screen asked for was put up. */
export const marks: { asked: number; shown: number; thread: string | null } = { asked: 0, shown: 0, thread: null };

/**
 * A brief for Hive (Add a role, Refine a role, a playbook, a rule, the placement rule): opened as a new discussion
 * whose composer carries it. The card shows what it is about; the member adds their own words and sends, and the
 * brief's fixed instruction goes with them. `kind` names it on the card ("New role"), `title` is the discussion's.
 */
export interface Brief {
  project: string | null;
  kind: string;
  /** What it is about, when it is about one thing: the role's or playbook's name. */
  subject?: string;
  title: string;
  /** Its kind and subject as its chip says them, where the words sent are not in the member's language (a Status fix). */
  chip?: { kind: string; subject: string };
  /** What it is now, as label and value pairs, shown on the card. */
  facts: Array<[string, string]>;
  /** What Hive is asked to do, sent with the member's words. */
  instruction: string;
  /** The composer's placeholder. */
  prompt?: string;
  /** What goes with it on Start and is never drawn: a spec, the check an agent runs (`briefs.ts`, `BriefWith`). */
  context?: string;
  /**
   * The line under the brief saying what `context` is, when there is one. Left out: "The full spec and its checks go
   * with it." (a plugin's spec). `null`: no line (a file's or a deliverable's references, which are no spec).
   */
  contextNote?: string | null;
  /**
   * What waits on a deliverable to go to the new thread once Start makes it (Notice Focus, a deliverable's Start
   * thread): the member's draft notes as one batch and the replies queued on it. Nothing goes before Start, nor on a
   * refusal, nor when the brief is removed.
   */
  deliverableCarry?: DeliverableCarry;
}
/** What a brief about a deliverable takes to the thread Start makes (`Brief.deliverableCarry`). */
export interface DeliverableCarry {
  deliverable: string;
  /** The member's own draft notes on it, sent as one batch (`deliverable.note_send_batch`). */
  draftIds?: readonly string[];
  /** Replies wait on it (`deliverables/replyQueue.ts`): each is written once the thread is made. */
  hasQueuedReplies?: boolean;
  /** Unreturned member edits on it (`edits_from`, UN-1): sent in the same batch on Start. */
  editsFrom?: string;
}
const [brief, setBrief] = createSignal<Brief | null>(null, { ownedWrite: true });
export { brief, setBrief };

/**
 * Opens a new discussion with Hive carrying a brief: the screen to describe what you want and press Send. `taken` runs
 * once the screen shown is left for it, never where a leave guard holds it.
 */
export function discussBrief(b: Brief, taken?: () => void): void {
  const to: Place = { project: b.project, screen: { kind: "new" } };
  // Taken only once the screen is left: a move a leave guard holds leaves no brief behind.
  // A jump across the app (`asJump`) stays one, as `go` tags it.
  const opts: GoOpts | undefined = jumping > 0 ? { via: "jump" } : undefined;
  const open = () => {
    goNow(to, opts);
    setBrief(b);
    taken?.();
  };
  if (stepping) return open();
  guarded(moved(to), shownPlace(), open);
}

/** What runs as the screen shown is left for another (`onLeave`). */
const leaveListeners = new Set<(next: Place) => void>();

/**
 * Runs `fn` each time the screen shown is left for another address, by a press (`go`) or by Back and Forward, before
 * the next one is put up. Says how to stop.
 */
export function onLeave(fn: (next: Place) => void): () => void {
  leaveListeners.add(fn);
  return () => leaveListeners.delete(fn);
}

/**
 * Asked before the screen shown is left for another address: `true` to go on, `false` (or a promise of it) to stay.
 * Every way of leaving asks it before anything moves (the place, the address, a brief): `go`, the
 * app's Back and Forward (`back`, `goBack`, `goForward`), `closeTo`, `discussBrief`, and the browser's own
 * Back and Forward, whose entry is stepped back to when held. A guard with nothing to keep answers `true` at once, and
 * then every move stays synchronous. Says how to stop.
 */
export type LeaveGuard = (next: Place, from: Place) => boolean | Promise<boolean>;
const leaveGuards = new Set<LeaveGuard>();
export function beforeLeave(fn: LeaveGuard): () => void {
  leaveGuards.add(fn);
  return () => void leaveGuards.delete(fn);
}

/** A leave guard's answer on its way (an async check, a confirm of the app's own): moves asked meanwhile are dropped. */
let asking = false;
/** The entry the screen asked about stands on, while `asking`: where a no steps back to, whatever entries of its address lie between. */
let askedOn = 0;
/**
 * The entry shown when the browser's own traversal (its Back or Forward, an edge swipe, Android's Back) first landed
 * while a leave check was on its way: the history and the cursor moved, the screen did not. Null when none landed.
 * `strayDrawn`: whether the latest of them was drawn by the browser itself (`hasUAVisualTransition`).
 */
let strayFrom: number | null = null;
let strayDrawn = false;
/**
 * The traversal that landed while the check was on its way, taken: the entry it left, or null when none did or it was
 * stepped back to the screen shown meanwhile (a Back then a Forward).
 */
function takeStray(): { from: number; drawn: boolean } | null {
  const from = strayFrom;
  const drawn = strayDrawn;
  strayFrom = null;
  strayDrawn = false;
  return from !== null && norm(location.hash) !== shown ? { from, drawn } : null;
}

/**
 * The latest `replacePlace` asked while a leave check was on its way and the browser stood on another entry: made once
 * the check is answered no, dropped on a yes (the screen it was for is left).
 */
let picked: Place | null = null;
/** `picked`, taken as the check is answered. */
function takePicked(): Place | null {
  const pick = picked;
  picked = null;
  return pick;
}

/** Whether a leave check is on its way (`beforeLeave`): a move asked now is dropped, never asked a second time. */
export function leaveCheckInFlight(): boolean {
  return asking;
}

/**
 * The screen shown, read back at once (a place set a moment ago may not be yet under Solid 2.0). Not the address, which
 * is another screen's after a dropped step (`lapsedOn`): a guard is asked about the screen it holds.
 */
const shownPlace = (): Place => parse(shown);

/**
 * Whether the screen `from` may be left for `next`: `true` at once when no guard holds it (none registered, the same
 * address, every guard said `true`); `false` at once when one said no; else a promise, the guards after an async one
 * asked in turn, so two never ask at the same time. A guard that throws is passed over: it never traps the screen.
 */
function mayLeave(next: Place, from: Place): boolean | Promise<boolean> {
  if (leaveGuards.size === 0 || write(next) === write(from)) return true;
  const guards = [...leaveGuards];
  const ask = (fn: LeaveGuard): boolean | Promise<boolean> => {
    try {
      return fn(next, from);
    } catch (err) {
      console.error("A leave guard failed:", err);
      return true;
    }
  };
  for (let i = 0; i < guards.length; i++) {
    const r = ask(guards[i]!);
    if (r === true) continue;
    if (r === false) return false;
    const rest = guards.slice(i + 1);
    return (async () => {
      if (!(await Promise.resolve(r).catch(() => false))) return false;
      for (const fn of rest) if (!(await Promise.resolve(ask(fn)).catch(() => false))) return false;
      return true;
    })();
  }
  return true;
}

/**
 * Runs `move` once the screen shown may be left for `next`: at once (in the same tick) when nothing holds it, else once
 * every guard said go on; never when one says stay. A move asked while a check is on its way is dropped, so two quick
 * presses never stack two questions. The browser's own traversal cannot be dropped: one that lands meanwhile is the
 * latest thing the member did, so it wins. A yes goes where the browser went and `move` never runs, whatever it was (a
 * Back, a `go` to another screen, a `discussBrief`, whose brief is then not taken).
 */
function guarded(next: Place, from: Place, move: () => void): void {
  if (asking) return;
  // Asked while the step back an earlier no takes is on its way: once the browser stands on the shown screen's entry again.
  // One before it that steps back is on its way by then: joined or waited for, as any move is (`goNow`), never asked about
  // the screen that one already left.
  if (returning()) return void restoring!.then.push(() => (stepping ? move() : guarded(next, shownPlace(), move)));
  // Home: the way back is over. Given up, its entry is kept until a yes: a no leaves the screen, and `home`, as they were.
  if (atShown()) {
    cameBack();
    // What waited on the way back has run, and may have left the screen or be leaving it. One still asked about: this one is
    // dropped for it, as any asked meanwhile. A step on its way: joined or waited for, as above, never asked about first: a
    // yes that came once the step had landed would move from another screen than the one asked about. Else asked anew.
    if (asking) return;
    if (stepping) return move();
    from = shownPlace();
  }
  const answered = (yes: boolean): void => {
    asking = false;
    const stray = takeStray();
    const pick = takePicked();
    if (!stray) {
      if (!yes) {
        // The browser may have come to the screen's address while the guard was asked.
        if (atShown()) cameBack();
        if (pick) replacePlace(pick);
        return resume();
      }
      // The move is made from where the browser stands, and leaves the screen shown on its own entry all the same.
      if (restoring && cursor !== restoring.home) {
        lapsedUnder = shownUnder();
        lapsedOn = restoring.home;
      }
      const running = resuming;
      // The way back given up: the presses still waiting for the app's step were made before this one, and are dropped as in
      // `accepted`, never to take the member off the screen pressed last. Only then, and only where the press itself was asked:
      // behind what waited for a step (`afterStep`, run by `resume`), the presses still to run come after this move.
      if (restoring && !running) waiting = [];
      // What waits for a step (`afterStep`) runs behind the move, as in `accepted`: run first, a close could leave the
      // screen, and the move be made from another than the one asked about.
      resuming = true;
      try {
        cameBack();
        move();
      } finally {
        resuming = running;
      }
      return resume();
    }
    // The browser stepped through its history while the guard was asked (its Back during the close steps of the app's
    // own Back): `move` was asked from the entry it left. A no steps the history back to the screen shown; a yes puts up
    // the screen the browser went to, as its own Back would, and drops `move` (the latest action wins).
    if (!yes) return held(stray.from, pick);
    uaTransition = stray.drawn;
    accepted(stray.from);
  };
  // As for the browser's own traversal (`applyLocation`): on its way from the moment it is asked.
  asking = true;
  askedOn = shownOn();
  strayFrom = null;
  strayDrawn = false;
  const ok = mayLeave(next, from);
  if (typeof ok === "boolean") answered(ok);
  else void ok.then(answered, () => answered(false));
}

/**
 * What leaving the screen shown for `next` puts away, by a press (`go`) or by Back and Forward (`hashchange`): the
 * drawer. A brief belongs to the new discussion it was opened for: leaving for any other screen, or another project,
 * drops it, so it never turns up on a later, unrelated one.
 */
function leaving(next: Place, moved: boolean): void {
  // Only a move to another address: the same screen again (a drawer closed, the address rewritten) leaves nothing. A
  // listener that throws never stops the move, nor the listeners after it.
  if (moved) {
    for (const fn of [...leaveListeners]) {
      try {
        fn(next);
      } catch (err) {
        console.error("A leave listener failed:", err);
      }
    }
  }
  const b = brief();
  if (b && (next.screen.kind !== "new" || next.project !== b.project)) setBrief(null);
  setDrawer(false);
}

/**
 * Opens a place. Every move to another address is an entry of its own in the browser's history and this session's
 * stack, a revisit included, so Back (the app's, the browser's, a phone's edge swipe, Android's) steps back one screen
 * inside the app and never past screens seen in between. `replace` writes over the entry: for a screen that becomes
 * another in place (a new discussion turning into its thread once sent, a closed outcome), a sibling stepped to in
 * place (the next ask, another Assistant tab) or a choice that only narrows what one screen shows (a range). A
 * `replace` onto the very screen behind (a close back to where it was opened from) steps back to it instead, so the
 * stack never holds the same screen twice in a row. A screen's own Back goes through `goBack`, never `go` to its parent.
 * On a phone a root (`bounded`: what the dock, the rail and More open) starts the stack again: the screens opened from it
 * go back to it, and there Back stops (`toRoot`).
 */
export type GoOpts = {
  replace?: boolean;
  via?: "jump";
  /** Runs as the move is taken, before its screen is put up; never for a move a leave guard holds or drops (`guarded`). */
  taken?: () => void;
  /**
   * What the screen is opened under (`Under`); null: its default parent. Left out, the structure says it from the screen
   * it is opened from (`Structure.under`). Whatever opens a screen from outside the one shown (a notification, the
   * system, the tray, the sidebar, the dock, a toast, a pill) says null: the screen under it is not where it came from.
   */
  under?: Under | null;
};
let jumping = 0;
/**
 * Runs `fn` as a jump across the app: every move it makes is opened `via: "jump"` (Search's results, a link in a
 * thread, a doc or a notice, which reach their screen through helpers of their own). What it opens stands under its
 * default parent, never under the screen it was found from.
 */
export function asJump<T>(fn: () => T): T {
  jumping++;
  try {
    return fn();
  } finally {
    jumping--;
  }
}
/**
 * `via: "jump"`: opened by a jump across the app (Search, a link in a thread or a doc, an ask's card, a notice): told
 * by `currentEntryIsJump`. Kept on the session's entry only.
 */
export function go(to: Place, opts?: GoOpts, behind = 1): void {
  if (jumping > 0 && !opts?.replace) opts = { under: null, ...opts, via: "jump" };
  // A step in flight: the move either joins it (the step's own guards said go on) or waits for it, and is asked then.
  if (stepping) return goNow(to, opts, behind);
  const o = opts;
  guarded(moved(to), shownPlace(), () => goNow(to, o, behind));
}

/** `go`, once the screen shown may be left (`beforeLeave`): never asks the guards again. */
function goNow(to: Place, opts?: GoOpts, behind = 1): void {
  if (stepping) {
    // A step is in flight: to where it goes, the place alone (the step writes the address); anywhere else, once it
    // lands, from the entry it lands on.
    const next = moved(to);
    if (write(next) === stepping.to && !stepping.reset) {
      // The step's own hashchange will find the place already there and do nothing: what a move puts away, now.
      // Left once for where the step goes, and said so, by the move that started it.
      leaving(next, false);
      // The entry's own address again, whatever the screen had since said it better as.
      if (stepping.kept) stepping.then = undefined;
      opts?.taken?.();
      if (next.project !== place().project) the().view(next.project);
      return void show(next);
    }
    return void waiting.push(() => go(to, opts, behind));
  }
  const next = moved(to);
  // Where the screen is now, as the address says it: a place set a moment ago may not be read back yet (Solid 2.0
  // settles a set later), and the address is what the history entry holds.
  const from = write(parse(location.hash));
  const at = write(next);
  // A root of the phone has nothing behind it: opened from anywhere, it is all the stack holds (`toRoot`).
  const root = bounded(next);
  // Whether a screen is left is read off the one shown, not the address: after a step the browser dropped (`lapsedOn`)
  // the two differ, and a move to where the address already stands leaves the screen up all the same, from its own entry.
  const moves = at !== shown;
  const on = shownOn();
  // A replace onto the screen `behind` entries back (the one behind, or past a flow `closeTo` closes) steps back to it.
  const back = at !== from && opts?.replace ? [cursor - behind, on - behind].find((i) => i >= base && entryAt(i) === at && (!root || i === base)) : undefined;
  const onto = back !== undefined;
  // Read before the screen left is told: it takes back what it said as it goes. A step back onto an entry keeps that one's.
  const own = shownUnder();
  const under = !moves ? own : root || onto ? null : opts?.under !== undefined ? opts.under : underFor(next, parse(shown), own, !!opts?.replace);
  leaving(next, moves);
  if (next.screen.kind === "thread") {
    marks.asked = performance.now();
    marks.shown = 0;
    marks.thread = next.screen.id;
    warm(next.screen.id);
  }
  if (next.project !== place().project) the().view(next.project);
  opts?.taken?.();
  // Said before the screen is put up: its lists, and Usage, read it as they are made (`shell/listScroll.ts`).
  if (onto) {
    // A step back, as any other: its own popstate comes only once the screen is up.
    pressedSince = false;
    traversedAt = Date.now();
  } else if (moves) {
    pressedSince = true;
    if (root) rootsOpened++;
    // The address's own screen, pressed after a dropped step: its entry is written over as well, never another pushed.
    const over = root || opts?.replace || at === from ? entryShown(root ? toFirst() : at === from ? 0 : on - cursor) : null;
    if (over) writtenOver.set(over, timesWrittenOver(over) + 1);
  }
  if (moves) {
    navigated(parse(shown), next, { ...(onto || goingUp ? { back: true } : { replace: !!opts?.replace }), at: on });
  }
  show(next);
  lapsedOn = null;
  if (onto) return void stepBy(back - cursor, true);
  if (root) return toRoot(at);
  // The browser on another entry than the screen's (`lapsedOn`): that one is not the screen's to write over.
  if (opts?.replace && at !== from && on !== cursor) {
    readdress(adrift(on), under, opts.via === "jump");
    return told();
  }
  if (at !== from && !opts?.replace) pushed(at, opts?.via === "jump", under);
  else {
    setBeneath(cursor, under);
    // The same address again, or a screen that becomes another in place: the entry is written over, where it stands.
    // Another screen written over it is a jump only if this move is one (a closed outcome's parent is not).
    if (at !== from) {
      if (opts?.via === "jump") jumped.add(cursor);
      else jumped.delete(cursor);
    }
    entries[cursor - base] = at;
    history.replaceState(stamp(at), "", at);
  }
  told();
}

/** A `replacePlace` made once the moves waiting on the way back have run, unless one of them left the screen shown now. */
function replaceAfter(r: Return, to: Place): void {
  if (r.over?.at !== shown) r.over = { at: shown };
  const over = r.over;
  r.then.push(() => {
    if (shown !== over.at) return;
    replacePlace(to);
    over.at = shown;
  });
}

/**
 * The address and the place made to say where the screen already is (Files' home resolved to its folder, a node that is
 * gone swapped for the one shown), and nothing else: no drawer closed.
 * Kept (`picked`, the latest alone) while a leave check is on its way and the browser already stands on another entry
 * (its Back, not yet answered): that entry is not the shown screen's to write over, and a yes, which drops it, would then
 * step from it once more. Once answered no, it waits for the browser to be back on the shown screen's entry
 * (`restoring`), and is dropped if a move that waited before it left that screen. The way back given up, the address is
 * written once the browser is there, or at once where it stands if that is the address it has there already (`atShown`).
 * A screen a step has put up says so before the step lands (`stepBy`), with the browser still on the entry it left: the
 * place is changed now, and the address written over the step's own entry as it lands, never over the one left.
 */
export function replacePlace(to: Place): void {
  const next = moved(to);
  // The latest wins, one that says the address shown again included.
  picked = null;
  // The address shown again changes nothing but the earlier ones still waiting on the way back: none of them is made.
  if (write(next) === shown) {
    if (restoring?.over) restoring.over.at = null;
    return;
  }
  if (asking && (cursor !== askedOn || norm(location.hash) !== shown)) return void (picked = to);
  if (returning()) return replaceAfter(restoring!, to);
  // Made now, it is the latest: none still waiting on the way back is made, even with the address they were asked over shown again.
  if (restoring?.over) restoring.over.at = null;
  show(next);
  const at = write(next);
  if (restoring && cursor !== restoring.home) {
    if (atShown()) cameBack();
    else readdress(restoring);
    return void told();
  }
  if (stepping) {
    if (stepping.then === undefined) stepping.kept = true;
    stepping.then = at;
    return void told();
  }
  if (bounded(next)) return toRoot(at);
  entries[cursor - base] = at;
  history.replaceState(stamp(at), "", at);
  told();
}

export function openThread(id: string, project: string | null, opts?: GoOpts): void {
  go({ project, screen: { kind: "thread", id } }, opts);
}

/** A contact's conversation on a channel (board 10k), from Home. */
export function openChat(channel: string, contact: string): void {
  go({ project: null, screen: { kind: "chat", channel, contact } });
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillRoute?: unknown }).__pillRoute = { parseHash: parse, hashOf: write, place, previousPlace, backTarget, nextPlace, canGoBackHistory, canGoForwardHistory, currentEntryIsJump, currentUnder, navTransition, isAncestor, back };
}
