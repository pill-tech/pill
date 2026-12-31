// The phone's dock (UNIFIED_SPEC 4.2; slice S3), as rules the tests can read: five places at the foot, which of them
// the screen shown belongs to, when the dock steps aside, and what the "More" sheet holds. Pure: `Dock.tsx` draws it.

import { inboxHistoryActive } from "../asks/historyOffered";
import { terminalAway } from "../terminal/offered";
import type { Place } from "../route";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";

/** The dock's places, in order: Home, the Inbox with its count (ruling 45), New (the one primary action), Search and More. */
export type DockTab = "home" | "needs" | "new" | "search" | "more";
/** One place by its name in the app's language now: read as it is drawn, so it follows a switch. */
const dockPlace = (tab: DockTab, name: "common.home" | "common.inbox" | "common.new" | "common.search" | "common.more", icon: string) => ({
  tab,
  icon,
  get label(): string {
    return t(name);
  },
});
export const DOCK_TABS: ReadonlyArray<{ tab: DockTab; readonly label: string; icon: string }> = [
  dockPlace("home", "common.home", "i-home"),
  dockPlace("needs", "common.inbox", "h-inbox"),
  dockPlace("new", "common.new", "i-compose"),
  dockPlace("search", "common.search", "i-search"),
  dockPlace("more", "common.more", "i-more"),
];

/** New's name, for where it starts one: a thread at Home, a discussion in a project. */
export const newName = (project: string | null): string => (project ? t("common.newDiscussion") : t("common.newThread"));

/** Home's name, with the assistant's unread In-app messages when there are any ("Home, 3 unread messages"). */
export const homeName = (n: number): string => (n > 0 ? t(n === 1 ? "shell.side.homeUnread.one" : "shell.side.homeUnread.many", { n: String(n) }) : t("common.home"));

/** The Inbox's name, with its count when there is one ("Inbox, 13"). */
export const needsName = (n: number): string => (n > 0 ? t("shell.dock.inboxCount", { n: String(n) }) : t("common.inbox"));

/** The count drawn on the Inbox: none at zero, "99+" past 99. */
export const dockCount = (n: number): string | null => (n > 0 ? (n > 99 ? "99+" : String(n)) : null);

/**
 * The place a screen belongs to, marked in the dock: the Inbox for itself; More for what the More sheet opens (Home's
 * Overview, the Assistant, a contact's chat and wiki, Routines, Files, Terminal, Usage, Home's Views, and Settings, but nothing of a project's); Home for the rest, which is
 * Home itself and what a project holds (its overview, its lists, its routines, a discussion, an Outcome, the Wiki, Roles, Agent discussions).
 */
export function dockTab(p: Place): DockTab {
  const k = p.screen.kind;
  if (k === "needs") return "needs";
  // A contact's wiki is the Assistant's (`#/assistant/wiki/<contact>`), under More with it.
  // Home, where the hub does not offer the Terminal its address names.
  if (terminalAway(p.screen)) return "home";
  if (k === "assistant" || k === "chat" || k === "files" || k === "terminal" || k === "usage" || (p.screen.kind === "wiki" && !!p.screen.contact)) return "more";
  // Home's overview opens from More on the phone; a project's is a row of its own list, under Home.
  if (k === "overview") return p.project ? "home" : "more";
  // A project's Routines are a row of its own list, as its Wiki and Roles are.
  if (k === "runs" || k === "settings") return p.project ? "home" : "more";
  // Home's All views opens from More on the phone; a project's from its sidebar's `All views (N)` (drawn when it holds a
  // hidden or suggested row) or from Search, under Home.
  if (k === "views") return p.project ? "home" : "more";
  // Settings as a place is under More; a project's own page stands under Home (7.12).
  if (k === "settings-page") return p.screen.kind === "settings-page" && p.screen.area === "projects" ? "home" : "more";
  return "home";
}

/**
 * Whether the dock shows (ruling 9): everywhere but a focused flow with its own actions at the foot. The thread and a
 * new one (the composer), the In-app chat (its own composer), the open ask (its answer bar) and an open notice (its foot) hide it, and so does the channel setup wizard (section 7.7,
 * W8), on every step of it: `#/assistant/lines/add`, a service's `add-<service>`, a plugin's `add:<plugin>` and a
 * half-made channel's `setup/<channel>` (and the older `setup:<channel>`). The chat keeps it: its foot is read-only. A
 * screen pushed from a list keeps it under it.
 */
export function dockShown(p: Place): boolean {
  const s = p.screen;
  if (s.kind === "thread" || s.kind === "new") return false;
  // The In-app chat is a conversation with its own composer at the foot (and Back to Home in its bar), as a thread is.
  if (s.kind === "in-app") return false;
  // A View or a pinned Deliverable is a pushed screen of its own, its frame to the foot (Sidebar Pages S4).
  // So is a file's Full screen, over all of the window: pulled away by a finger, what is under it is what it was opened
  // from, with that screen's own dock or none (`shell/behind.ts`).
  if (s.kind === "view" || s.kind === "deliverable") return false;
  // The Terminal's touch keys (Esc, Tab, Ctrl, the arrows) own the foot, docked over the keyboard.
  if (s.kind === "terminal") return terminalAway(s);
  if (s.kind === "needs" && (s.ask || s.notice)) return false;
  if (s.kind === "assistant" && s.tab === "lines" && (s.add || /^(add[-:]|setup[/:])/.test(s.sel ?? ""))) return false;
  return true;
}

/**
 * What the dock does with what is on screen, not only with the address: on the phone a screen's Back opens the root
 * list over it (`drawer`) while the address still names the screen. With the list up the dock shows and marks Home;
 * otherwise the address decides.
 */
export function dockState(p: Place, drawer: boolean): { shown: boolean; tab: DockTab } {
  if (drawer) return { shown: true, tab: "home" };
  return { shown: dockShown(p), tab: dockTab(p) };
}

/**
 * A root of the phone: a screen whose name stands on the page's edge in the bar, with no Back and nothing behind it
 * (`route.ts`): Home, a project's list, the Inbox (Home's or a project's), and what the More sheet opens. A project's
 * own overview, routines, wiki and views are pushed from its list: each has Back.
 */
export function isRoot(p: Place): boolean {
  const s = p.screen;
  if (s.kind === "none") return true;
  // An ask, a notice, and Inbox History, are pushed from the Inbox: each has Back.
  if (s.kind === "needs") return !s.ask && !s.notice && !inboxHistoryActive(s);
  if (s.kind === "runs") return !p.project && !s.id;
  if (s.kind === "files") return !s.path && !s.view && !s.note;
  if (s.kind === "overview" || s.kind === "views") return !p.project;
  // The Terminal is one workspace whatever session it shows: its sessions are tabs, never pushed screens.
  if (s.kind === "terminal") return true;
  // A plugin's page, Attach, Create and a channel's wizard are pages under Channels (`sel`), never a root; an older
  // plugin address is moved onto them before it is shown.
  if (s.kind === "assistant") return !s.sel && !s.add && !s.plugins;
  if (s.kind === "settings-page") return !s.area && !s.unknown;
  return s.kind === "usage";
}

/**
 * A root with the dock under it: the way on from there is the dock, so on a phone Back stops at it and nothing is kept
 * behind it (`route.ts`). The Terminal, whose keys take the dock's place, is a root with a Back of its own, to the screen
 * it was opened from.
 */
export const docked = (p: Place): boolean => isRoot(p) && dockShown(p);

/** Where Home in the dock goes: from inside a project to the project's list; from a root, Home itself. */
export function homeOf(p: Place): Place {
  if (p.project && !(p.screen.kind === "none")) return { project: p.project, screen: { kind: "none" } };
  return { project: null, screen: { kind: "none" } };
}

/**
 * What the More sheet holds, in order: the destinations the dock does not. "Settings" opens the place, `#/settings`.
 * `signal`: what the row says beyond its name, as the sidebar's row says it at desktop width (`MoreSignals`).
 */
export interface MorePlace {
  readonly label: string;
  icon: string;
  to: Place | "settings";
  signal?: keyof MoreSignals;
}
// Adding a channel is the Assistant's Channels' own (7.1, BUILD_DELTAS 6), never a destination of its own here.
export const MORE_PLACES: readonly MorePlace[] = [
  // Home's overview, the page a desktop shows beside its list; a project's stays a row of the project's own list.
  { get label() { return t("common.overview"); }, icon: "i-overview", to: { project: null, screen: { kind: "overview" } } },
  { get label() { return t("common.assistant"); }, icon: "i-bubble", to: { project: null, screen: { kind: "assistant" } }, signal: "waiting" },
  { get label() { return t("common.routines"); }, icon: "i-rout", to: { project: null, screen: { kind: "runs" } }, signal: "failed" },
  { get label() { return t("common.files"); }, icon: "i-folder", to: { project: null, screen: { kind: "files" } } },
  { get label() { return t("common.terminal"); }, icon: "i-term", to: { project: null, screen: { kind: "terminal" } } },
  { get label() { return t("common.usage"); }, icon: "i-chart", to: { project: null, screen: { kind: "usage" } } },
  // Home's All views (Sidebar Pages S4, Hive #22269): the phone's Home column draws no list until a View is pinned, so
  // a hidden or suggested Home View is reached from here (or Search), as a project's is from its sidebar's
  // `All views (N)`, drawn when the project holds a hidden or suggested row.
  { get label() { return t("common.views"); }, icon: "i-layers", to: { project: null, screen: { kind: "views" } } },
  { get label() { return t("common.settings"); }, icon: "i-gear", to: "settings" },
];

/** What the More sheet lists now: every place it holds, the Terminal only where the hub offers it. */
export const morePlaces = (): MorePlace[] => MORE_PLACES.filter((p) => p.to === "settings" || !terminalAway(p.to.screen));

/**
 * What the phone's Home no longer draws on its own rows (they are More's): the senders the Assistant holds for the
 * owner's OK (the sidebar's Assistant count) and Home's own routines, outside projects, that are on and whose last runs
 * failed (the sidebar's Routines failed mark). Said on More's rows and summed on the dock's More; nothing at zero.
 */
export interface MoreSignals {
  waiting: number;
  failed: number;
}

/** "1 routine failed", "3 routines failed". */
const routinesFailed = (n: number): string => t(n === 1 ? "shell.dock.routinesFailed.one" : "shell.dock.routinesFailed.many", { n: String(n) });

/**
 * What a More row shows at its end, and its name for a screen reader: a plain count of the senders waiting (the
 * Assistant), or how many routines failed with the outline fault mark (Routines). Null for a row with none, or none now.
 */
export function moreRowSignal(p: MorePlace, s: MoreSignals): { kind: "count" | "failed"; text: string; name: string } | null {
  if (p.signal === "waiting" && s.waiting > 0) return { kind: "count", text: dockCount(s.waiting)!, name: t("shell.dock.rowWaiting", { place: p.label, n: String(s.waiting) }) };
  if (p.signal === "failed" && s.failed > 0) return { kind: "failed", text: t("shell.dock.failed", { n: String(s.failed) }), name: t("shell.dock.rowFailed", { place: p.label, n: String(s.failed) }) };
  return null;
}

/** The count drawn on the dock's More: what its rows say together (senders waiting and routines failed), as `dockCount`. */
export const moreCount = (s: MoreSignals): string | null => dockCount(s.waiting + s.failed);

/**
 * The dock's More by name: each thing its sheet holds that wants a look, in the sheet's order, then Health's fault
 * ("More, Assistant 2 waiting for approval, 1 routine failed, Home server offline"). Plain "More" when all is quiet.
 */
export function moreName(s: MoreSignals, health: { well: boolean; fault: string }): string {
  const said = [...(s.waiting > 0 ? [t("shell.dock.assistantWaiting", { n: String(s.waiting) })] : []), ...(s.failed > 0 ? [routinesFailed(s.failed)] : []), ...(health.well ? [] : [health.fault || t("shell.dock.healthIssue")])];
  return said.length ? t("shell.dock.moreSaid", { what: said.join(t("shell.dock.and")) }) : t("common.more");
}

/** The keyboard covers more than this much of the foot: it is up, and the dock steps aside (spec 3.5). */
export const KEYBOARD_UP_PX = 80;
