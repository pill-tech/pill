// What Settings search finds (Settings.tsx's search box): each tab's own words beside the settings the record's
// list draws there, and what each area of the ledger lists for itself beside the rows it draws (`index()` in its own
// file: `generalIndex`, `agentsIndex`, `memoryIndex`; UNIFIED_SPEC 7.12, "Search"), so the two change together. It carries the bundled
// catalog, so nothing on the first screen's path imports it. No page here, so the unit tests read it.

import type { Row } from "@pill/sync";
import { PROJECT_TABS, SYSTEM_TABS } from "./tabs";
import { APPLICATIONS, agentsDrawn, generalDrawn, wordsFound } from "./find";
import type { PageFind } from "./find";
import { AGENTS_ADVANCED_FINDS, CHECK_IN_ADVANCED_FINDS, REVIEW_ADVANCED_FINDS } from "./advancedWords";
import { CATEGORIES, buildCatalog, withoutStaged } from "./integrations/catalog";
import { BUNDLED_MANIFESTS } from "./integrations/roster.gen";

export * from "./find";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** A system tab's settings, as the record's list draws them on it. */
const onTab = (list: Row[], tab: string) => list.filter((s) => str(s.scope) !== "project" && str(s.tab) === tab);

/**
 * What Settings search finds on each tab: the words a person looks for, beside the settings the record's list draws
 * there. A hit opens the tab at that line.
 */
const FINDS: Record<string, string[]> = {
  // System and Memory are General's and Memory's pages now: each is found by its area's own index (`areas`).
  Harnesses: ["Harnesses", "Accounts", "Claude Code", "Codex", "OpenCode", "Gemini", "Antigravity", "Muse Code", "Pi", "Unpriced models", "Model prices", "Context-length tiers", "Peak and off-peak hours", "Skills & MCP servers", "Version", "Sign in", "Sign out", "Account", "API", "Providers", "API providers", "API key", "Add provider", "Add a provider", "Models", "Refresh models"],
  Dictation: ["Dictation", "Transcription", "Cleanup", "Vocabulary", "Read aloud", "Voice"],
  Places: ["Hub", "Machines", "Cloud sandboxes", "Updates", "How screens reach the hub", "Where new runs start"],
  // Integrations (spec 2): the area, Add custom plugin, each category and each built-in, from the bundled catalog; one
  // only some hubs offer is found by the area's own index, where this hub does.
  Integrations: ["Integrations", "Add custom plugin", ...CATEGORIES.map((c) => c.name), ...withoutStaged(buildCatalog(BUNDLED_MANIFESTS)).map((e) => e.name)],
  // Channels are the Assistant's alone (section 1.5, row 1): Settings' search names none of them.
  Assistant: ["Runs on"],
  Devices: ["Devices", "Pair a device"],
};
const PROJECT_FINDS: Record<string, string[]> = {
  Project: ["Name", "Description", "Icon", "Stuck if silent for", "Hive check-in", "Memory", "Filter out by default", "Memory interests", "Wiki review", "Integrations", "Add integration with agent", "Pause", "Stop", "Archive"],
  Places: ["Places", "Isolated VM", "Cloud sandbox"],
  Roles: ["Roles", "Add manually", "Discuss with Hive", "When to use", "Read only"],
};

/**
 * The record's names (`settings.list`) for what Settings draws somewhere other than the tab the hub files it under, or
 * not at all: never offered by the tab's search. Channels, plugins and contacts are the Assistant's own screens; the
 * Assistant's model is its bar's; its name, its picture and "Merge drafts" are General's rows, found by General's own index; Usage
 * is no tab (Settings 6); Isolated VMs is an area of its own, found by its own index (`isolatedVmsArea`).
 */
export const MOVED: ReadonlySet<string> = new Set(["Channels", "Plugins", "Contacts", "Assistant model", "Assistant's name", "Assistant's picture", "Merge drafts to one person", "Usage", "Isolated VM"]);

/**
 * General's own finds, from the whole record: only the rows the page draws, by their names on the page. `signOutHere`:
 * whether General draws "Disconnect & sign out this device" here (`offersSignOutHere`: never in the desktop app).
 * `companion`: whether it draws "Menu bar & shortcut" (a desktop shell with the companion alone). `connected`: its
 * Connected to row, where it draws one (`connectedToDrawn`: the desktop app alone). `appearance`: whether it draws the
 * mode's row: not where the hub has an Appearance area. `appimage`: whether it draws "Applications"
 * (Pill's own AppImage alone).
 */
export function generalFinds(list: Row[], opts: { signOutHere?: boolean; companion?: boolean; connected?: PageFind | null; appearance?: boolean; appimage?: boolean } = {}): PageFind[] {
  const d = generalDrawn(list);
  const out: PageFind[] = [];
  if (d.yourName) out.push({ name: "Your name", words: "name member profile", path: [] });
  out.push({ name: "Assistant name", words: "assistant name", path: [] });
  if (d.assistantPicture) out.push({ name: "Assistant picture", words: "assistant picture photo avatar profile image", path: [] });
  if (d.mergeDrafts) out.push({ name: "Merge drafts", words: "merge drafts to send one ask", path: [] });
  if (d.timeZone) out.push({ name: "Time zone", words: "time zone timezone clock auto detect", path: [] });
  out.push({ name: "Days begin in", words: "days begin usage day zone", path: [] });
  out.push({ name: "Setup guide", words: "setup guide onboarding welcome tour get started", path: [] });
  if (opts.connected) out.push(opts.connected);
  if (opts.appearance !== false) out.push({ name: "Appearance", words: "appearance theme dark light mode", path: [] });
  out.push({ name: "Snooze intervals", words: "snooze intervals later", path: ["snooze"] });
  if (opts.appimage) out.push({ name: APPLICATIONS, words: "applications apps menu launcher desktop entry appimage install uninstall", path: [] });
  if (opts.companion) {
    out.push({ name: "Menu bar", words: "menu bar system tray icon status bar", path: [] });
    out.push({ name: "Close to menu bar", words: "close to menu bar tray hide on close keep running", path: [] });
    out.push({ name: "Global shortcut", words: "global shortcut hotkey keyboard shortcut keys", path: [] });
    out.push({ name: "Quick capture", words: "quick capture shortcut action summon", path: [] });
  }
  out.push({ name: "Privacy Policy", words: "privacy policy legal about", path: [] });
  out.push({ name: "Terms of Service", words: "terms of service legal about", path: [] });
  out.push({ name: "Support", words: "support about", path: [] });
  out.push({ name: "Discord", words: "discord community about", path: [] });
  out.push({ name: "Open Source Licenses", words: "open source licenses licences legal about fonts ofl sil apache gpl lgpl bsd copyright attribution credits third-party notices", path: ["licenses"] });
  if (opts.signOutHere !== false) out.push({ name: "Disconnect & sign out this device", words: "sign out disconnect log out this device", path: [] });
  return out;
}

/** Agents' own finds: only the rows the page draws. `advanced`: whether the hub offers the Advanced parts
 *  (`token_efficiency_settings_ui`). */
export function agentsFinds(list: Row[], advanced: boolean): PageFind[] {
  const d = agentsDrawn(list);
  const out: PageFind[] = [];
  if (d.approvals) out.push({ name: "Approvals", words: "approvals ask before commands accept everything", path: [] });
  if (d.autoSettle) out.push({ name: "Auto-settle", words: "auto settle settled quiet", path: [] });
  if (advanced && d.autoCompactIdle) out.push(...AGENTS_ADVANCED_FINDS.map((f) => ({ ...f, path: [] })));
  return out;
}

/**
 * What the search finds on one project's page in its Advanced parts (`advanced`: whether the hub offers them), each
 * where the record's list draws the section it is in. `project` is the page: `#/settings/projects/<project>`.
 */
export function projectFinds(list: Row[], project: string, advanced: boolean): PageFind[] {
  if (!advanced || !project) return [];
  const has = (name: string) => list.some((s) => str(s.scope) === "project" && str(s.name) === name);
  return [...(has("Hive check-in") ? CHECK_IN_ADVANCED_FINDS : []), ...(has("Wiki") ? REVIEW_ADVANCED_FINDS : [])].map((f) => ({ ...f, path: [project] }));
}

/** What a project's search finds: its settings' tabs, then its Roles page (no tab, but found the same way). */
const PROJECT_FOUND: readonly string[] = [...PROJECT_TABS, "Roles"];

export interface Found {
  where: "system" | "project";
  tab: string;
  words: string;
  /** A find an area lists for itself: its area and the page inside it it opens. */
  area?: string;
  path?: string[];
}

/** An area's own finds (`index()` in its file): a name, the words a member might type instead, and its page. */
export interface AreaFinds {
  /** The window's tab the area sits on until Settings 1 retires the window. */
  tab: string;
  area: string;
  entries: Array<{ name: string; words: string; path: string[] }>;
}

/**
 * The record's names for what a tab no longer draws, never offered by search: the workspace's name, its rules
 * budget and its decision model are set by agents, not on System.
 */
const UNFOUND = /^(workspace name|rules budget|decision model)$/i;

/** What only Places' "Where new runs start" draws, gated off while there is no choice of where (and none set). */
const DEFAULT_TARGET = /^where new runs start$/i;

/**
 * The tabs and lines a query finds, tab names first, each line once. `showDefaultTarget`: whether Places draws Where
 * new runs start now; when it does not, search does not offer it.
 */
export function findSettings(query: string, project: boolean, list: Row[] = [], showDefaultTarget = true, areas: AreaFinds[] = []): Found[] {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  const out: Found[] = [];
  const seen = new Set<string>();
  const add = (where: Found["where"], tab: string, words: string, also = "", at?: { area: string; path: string[] }) => {
    // An entry that repeats a name already shown on the same tab is dropped: an area's own find, with its page, wins.
    const k = `${where}\u0001${tab}\u0001${words.toLowerCase()}`;
    if (seen.has(k) || !wordsFound(`${words} ${also}`, q)) return;
    seen.add(k);
    out.push(at ? { where, tab, words, area: at.area, path: at.path } : { where, tab, words });
  };
  // Settings 6: no Usage tab. Its settings are found where they live now: General's day, Models' prices.
  const tabs = SYSTEM_TABS.filter((t) => t !== "Usage");
  // A tab drawn as an area's pages is found by that area's own index alone: its rows, under the names they have.
  const byArea = new Set(areas.map((a) => a.tab));
  for (const t of tabs) add("system", t, t);
  for (const a of areas) for (const e of a.entries) add("system", a.tab, e.name, e.words, { area: a.area, path: e.path });
  if (project) for (const t of PROJECT_FOUND) add("project", t, t);
  const offered = (n: string) => !UNFOUND.test(n) && !MOVED.has(n) && (showDefaultTarget || !DEFAULT_TARGET.test(n));
  for (const t of tabs.filter((t) => !byArea.has(t))) for (const w of [...(FINDS[t] ?? []), ...onTab(list, t).map((s) => str(s.name))].filter(offered)) add("system", t, w);
  if (project) for (const t of PROJECT_FOUND) for (const w of PROJECT_FINDS[t] ?? []) add("project", t, w);
  return out;
}
