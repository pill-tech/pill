// Where a screen lives: the screens above it, root first (wiki ux/structured-breadcrumbs, "resolver"). A trail says that;
// Back says where the member was. Its rules are pure over what they are handed (`Rows`: the device's rows, names and
// what the screens said), so the tests read them with no page; `liveRows` reads the app's own.
//
// The parent of a screen, the first that answers:
//   1. what it was opened under (`Under`, kept on its history entry), while the relation still holds (`relation`);
//   2. what its own screen said (`sayAbove`);
//   3. its row (`fromRows`: a thread's parent, an outcome's, a pinned View's);
//   4. its address (`parentOf`).
//
// It registers itself with the router as it loads (`registerStructure`), so a Back with nothing behind it, a phone's pop
// and what a move opens under read the same rules. `route.ts` never imports it.

import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { createSignal, untrack } from "solid-js";
import type { Row } from "@pill/sync";
import { UNDER_MAX, beforeFlow, closeTo, hashOf, parentOf, registerStructure, phone, withoutPanel, type Place, type Under } from "../route";
import { inboxHistoryActive } from "../asks/historyOffered";
import { lineageUp } from "../thread/lineage";
import { heldRow, listedRow, liveNames, placeLabel, type Names } from "./backLabel";
import { saidName } from "./crumbNames";
import { onHubSwitch } from "./hubSwitch";
import { focusLanded } from "./landFocus";
import { shownPlace, shownUnder } from "./shownPlace";

export { nameCrumb } from "./crumbNames";
export type { Under } from "../route";

/** The most screens above one that a trail holds. */
export const TRAIL_MAX = 16;

/** A crumb's icon: one of the sprite's, or a project's own. */
export type CrumbIcon = { kind: "sprite"; i: string } | { kind: "project"; id: string };

export interface Crumb {
  /** Its address, or a local step's own key. */
  key: string;
  /** Null: a local step (a routine's form, More in its sheet). */
  to: Place | null;
  /** What a local step does. Beside an address, a plain press does this and the address is the link's (a new tab). */
  run?: () => void;
  /** One line, never an id. */
  label: string;
  icon: CrumbIcon;
  /** Named by its kind until its row or its screen names it. */
  pending: boolean;
}

/** One screen above another, as the screen under it says it (`sayAbove`). */
export interface Above {
  to: Place | null;
  /** A local step's own key and what it does. */
  key?: string;
  run?: () => void;
  /** Its name, where the screen knows it better than the rows do. */
  label?: string;
  icon?: CrumbIcon;
}

export type RowKind = "thread" | "ask" | "notice" | "outcome" | "item" | "node";

/** What the rules read. */
export interface Rows {
  /** A row; null when the device does not hold it (never synced, answered, closed), undefined while that is not known. */
  row(kind: RowKind, id: string): Row | null | undefined;
  /** The hub said this thread is no more. */
  gone?(thread: string): boolean;
  /** Whether a View stands in its project's (or Home's) sidebar. */
  pinned?(slug: string, project: string | null): boolean;
  /** What the screen at `p` said stands above it, nearest first. */
  said?(p: Place): readonly Above[] | null;
  names: Names;
  /** The name a screen said for a place no `Names` reads (`nameCrumb`). */
  saidName?(p: Place): string;
}

const s = (v: unknown): string => (typeof v === "string" ? v : "");
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" ? (v as Record<string, unknown>) : {});

// ------------------------------------------------------------------------------------------------ places

const scopeOf = (project: string | null | undefined): Place => ({ project: project || null, screen: { kind: "none" } });
const threadAt = (id: string, project: string | null | undefined): Place => ({ project: project || null, screen: { kind: "thread", id } });

/** A thread where its own row says it lives (Home is `null`), else in `project` while its row is not held. */
const threadIn = (id: string, project: string | null | undefined, rows: Rows): Place => {
  const row = rows.row("thread", id);
  return threadAt(id, row && "project" in row ? s(row.project) : project);
};

/** What tells one screen from another: a thread, an ask, a notice or a file is itself in whatever project it is shown. */
export function screenKey(p: Place): string {
  const c = p.screen;
  if (c.kind === "thread") return `thread ${c.id} ${c.run ?? ""} ${c.lineage ? "lineage" : ""}`;
  if (c.kind === "needs" && c.ask) return `ask ${c.ask}`;
  if (c.kind === "needs" && c.notice) return `notice ${c.notice}`;
  if (c.kind === "deliverable") return `deliverable ${c.id}`;
  // A View with its Customize panel open is that View.
  return hashOf(withoutPanel(p));
}
const same = (a: Place, b: Place): boolean => screenKey(a) === screenKey(b);
/** Whether a crumb is the screen at `p` itself: the one a file is open over in place. */
export const isCrumbOf = (c: Crumb, p: Place): boolean => !!c.to && same(c.to, p);

/** A screen without what it only shows beside itself: a thread's run or lineage. */
const bare = (p: Place): Place => (p.screen.kind === "thread" && (p.screen.run || p.screen.lineage) ? threadAt(p.screen.id, p.project) : p);

// ------------------------------------------------------------------------------------------------ opened under

/** Whether a thread stands above another by its rows: undefined where a row on the way is not held. */
function threadAbove(up: string, id: string, rows: Rows): boolean | undefined {
  const seen = new Set<string>();
  for (let at: string | null = id; at && !seen.has(at) && seen.size <= TRAIL_MAX; ) {
    seen.add(at);
    const row = rows.row("thread", at);
    if (!row) return undefined;
    at = lineageUp(row, (x) => rows.row("thread", x) ?? null);
    if (at === up) return true;
  }
  return false;
}

/** Whether a task's claim, now or past, is that thread's. */
function claimedBy(item: Row, thread: string): boolean {
  if (s(obj(item.claim).thread) === thread) return true;
  return Array.isArray(item.past_claims) && item.past_claims.some((c) => s(obj(c).thread) === thread);
}

/**
 * Whether `opened` may stand under `opener`: the pairs with two real homes. `true` while the rows say the relation holds,
 * `false` when they say it does not, undefined when the device no longer holds them (an answered ask: trusted as it was
 * recorded), and null for every other pair, which stands under its default parent.
 */
export function relation(opener: Place, opened: Place, rows: Rows): boolean | undefined | null {
  const a = opener.screen;
  const b = opened.screen;
  if (b.kind === "needs" && (b.ask || b.notice)) {
    if (a.kind === "needs" && a.history) return true;
    // The Inbox of every place lists the projects' too: one opened from there at its project's address goes up to the list
    // it was in. Home's own (`home`) lists none of theirs.
    if (a.kind === "needs" && !a.ask && !a.notice) return !opener.project && !a.home && opened.project ? true : null;
    if (a.kind !== "thread") return null;
    const row = b.ask ? rows.row("ask", b.ask) : rows.row("notice", b.notice!);
    if (!row) return undefined;
    if (b.notice) return s(row.thread) === a.id || s(obj(row.from).thread) === a.id;
    if ([row.thread, row.via, row.for_hive].some((t) => s(t) === a.id)) return true;
    return s(row.thread) ? threadAbove(a.id, s(row.thread), rows) : false;
  }
  if (b.kind === "deliverable") {
    if (a.kind === "deliverables") return true;
    // What an ask or a notice pins is read from the hub, never on its row.
    return a.kind === "needs" && (a.ask || a.notice) ? undefined : null;
  }
  if (b.kind === "new") return a.kind === "needs" && a.ask ? true : null;
  if (b.kind === "thread" && !b.run && !b.lineage) {
    if (a.kind === "agent-discussions") return true;
    if (a.kind === "needs" && a.ask) {
      // A row cut to what a list draws leaves the field out: not known, never "none".
      const row = rows.row("thread", b.id);
      return row && "ask" in row ? s(row.ask) === a.ask : undefined;
    }
    if (a.kind === "outcome" && a.item) {
      const row = rows.row("item", a.item);
      return row ? claimedBy(row, b.id) : undefined;
    }
  }
  return null;
}

/** The parent of `opened` under `opener`: the opener; an ask's is the thread that raised it, wherever it was passed on. */
function parentUnder(opener: Place, opened: Place, rows: Rows): Place {
  const b = opened.screen;
  if (opener.screen.kind === "thread" && b.kind === "needs" && b.ask) {
    const by = s(rows.row("ask", b.ask)?.thread);
    if (by && by !== opener.screen.id) return threadIn(by, opener.project, rows);
  }
  return bare(opener);
}

const depth = (u: Under | null | undefined): number => (u ? 1 + depth(u.under) : 0);
/** `u` with no more than `max` screens: the outermost let go. */
function capped(u: Under, max = UNDER_MAX): Under {
  if (depth(u) <= max) return u;
  return max > 1 && u.under ? { at: u.at, under: capped(u.under, max - 1) } : { at: u.at };
}

/**
 * What `to`, opened from `from` (itself under `under`), stands under; null: its default parent.
 *
 * - Already in the trail: what stood above it there goes on standing, and nothing nests.
 * - Written over the same kind of step (the next ask of a queue, a new discussion become its thread): kept.
 * - A pair with two homes (`relation`), when its rows say so or no longer can.
 * - A thread or a file opened from a thread that itself stands under something: that is kept for when the way up reaches
 *   the thread it was opened from, and counts for nothing if it never does.
 */
export function underFor(to: Place, how: { from: Place; under: Under | null; replace: boolean }, rows: Rows): Under | null {
  const { from, under, replace } = how;
  if (same(to, from)) return under;
  const above = climbed(from, under, rows).find((x) => x.to && same(x.to, to));
  if (above) return above.under;
  const a = from.screen;
  const b = to.screen;
  if (replace) {
    const step = a.kind === "new" ? b.kind === "thread" : a.kind === "deliverable" ? b.kind === "deliverable" : a.kind === "needs" && b.kind === "needs" && !!(b.ask || b.notice);
    return under && step && relation(under.at, to, rows) !== false ? under : null;
  }
  // A new discussion stands under an ask only when it was opened to discuss it, which its opener says (`GoOpts.under`).
  if (b.kind === "new") return null;
  const holds = relation(bare(from), to, rows);
  // An ask's page opens threads that are not about it (the one that raised it): under it only when the row says so.
  if (holds === true || (holds === undefined && b.kind !== "thread")) return capped({ at: bare(from), ...(under ? { under } : {}) });
  if (holds === null && under && a.kind === "thread" && (b.kind === "thread" || b.kind === "deliverable"))
    return relation(under.at, from, rows) === null ? under : capped({ at: from, under });
  return null;
}

// ------------------------------------------------------------------------------------------------ the way up

/** Whether `above` is `p` itself without the view it is seen in (a file compared or expanded, a View being customized): a mode, never a level. */
const isMode = (p: Place, above: Place): boolean => {
  const a = p.screen;
  const b = above.screen;
  if (a.kind === "deliverable" && b.kind === "deliverable") return a.id === b.id && !!(a.view || a.compare || a.note) && !(b.view || b.compare || b.note);
  if (a.kind === "view" && b.kind === "view") return !!a.customize && !b.customize && a.slug === b.slug;
  return a.kind === "files" && b.kind === "files" && !!(a.view || a.note) && a.node === b.node && a.path === b.path;
};

interface Step extends Above {
  /** What this screen itself stands under. */
  under: Under | null;
}

/** A thread's parent by its row: another thread, its routine, its contact, else its project's or Home's list. */
function aboveThread(p: Place, id: string, rows: Rows, seen: ReadonlySet<string>): Place | null {
  const row = rows.row("thread", id);
  if (!row) return null;
  const project = s(row.project) || null;
  const up = lineageUp(row, (x) => rows.row("thread", x) ?? null);
  // A thread the hub says is gone is left out, unless its row is here after all (synced since, or learned from another
  // thread's lineage); a link that loops is cut. The chain joins the project.
  if (up && (!rows.gone?.(up) || rows.row("thread", up))) {
    const at = threadIn(up, project, rows);
    if (!seen.has(screenKey(at))) return at;
  }
  if (up) return scopeOf(project);
  const origin = obj(row.origin);
  if (s(origin.kind) === "routine" && s(origin.routine)) return { project, screen: { kind: "runs", id: s(origin.routine) } };
  const contact = s(obj(row.assistant).contact_id) || (s(origin.kind) === "channel" ? s(origin.contact) : "");
  if (contact) return { project: null, screen: { kind: "assistant", tab: "approved", sel: contact } };
  return scopeOf("project" in row ? project : p.project);
}

/** The parent a row says, or null where the address says it as well. */
function fromRows(p: Place, rows: Rows, seen: ReadonlySet<string>): Place | null {
  const c = p.screen;
  switch (c.kind) {
    case "thread":
      return c.run || c.lineage ? null : aboveThread(p, c.id, rows, seen);
    case "outcome": {
      const row = c.item ? null : rows.row("outcome", c.id);
      const up = s(row?.parent);
      const at: Place | null = up ? { project: s(row!.project) || p.project, screen: { kind: "outcome", id: up } } : null;
      return at && !seen.has(screenKey(at)) ? at : null;
    }
    case "view":
      return !c.customize && rows.pinned?.(c.slug, p.project) ? scopeOf(p.project) : null;
    case "chat":
      return { project: null, screen: { kind: "assistant", tab: "approved", sel: c.contact } };
    default:
      return null;
  }
}

/** The screens just above `p` as its own screen said them. */
function saidAbove(p: Place, rows: Rows): readonly Above[] | null {
  const said = rows.said?.(p);
  return said?.length ? said : null;
}

/** The screens above `p`, nearest first, each with what it stands under: `TRAIL_MAX` at most, none twice. */
function climbed(p: Place, under: Under | null, rows: Rows): Step[] {
  const out: Step[] = [];
  const seen = new Set<string>([screenKey(p)]);
  let at = p;
  let ctx = under;
  // Reached the screen it was opened from: what is left is what that one was opened under.
  const reach = (x: Place) => {
    while (ctx && same(ctx.at, x)) ctx = ctx.under ?? null;
  };
  reach(p);
  while (out.length < TRAIL_MAX) {
    let up: readonly Above[] | null = null;
    if (ctx && !seen.has(screenKey(ctx.at))) {
      const holds = relation(ctx.at, at, rows);
      if (holds !== null && holds !== false) {
        const to = parentUnder(ctx.at, at, rows);
        // An ask passed on stands under the thread that raised it. Where the thread it was opened from is not above that
        // one either, the way up never reaches it: neither it nor what it stood under says a thing about the rest.
        const from = bare(ctx.at);
        if (!same(to, from) && to.screen.kind === "thread" && from.screen.kind === "thread" && threadAbove(from.screen.id, to.screen.id, rows) === false) ctx = null;
        up = [{ to }];
      }
    }
    up ??= saidAbove(at, rows);
    if (!up) {
      const to = fromRows(at, rows, seen) ?? parentOf(at);
      if (to) up = [{ to }];
    }
    let next: Place | null = null;
    for (const x of up ?? []) {
      if (out.length >= TRAIL_MAX) return out;
      if (x.to) {
        const key = screenKey(x.to);
        // A file compared goes back to the file itself first: the same screen seen another way, no loop (`isMode`).
        if (seen.has(key) && !(at === p && !out.length && isMode(p, x.to))) return out;
        seen.add(key);
        reach(x.to);
        next = x.to;
      }
      out.push({ ...x, under: ctx });
    }
    if (!next) return out;
    at = next;
  }
  return out;
}

/** The screens above `p`, nearest first, as the router climbs them (`Structure.above`). */
export function aboveOf(p: Place, under: Under | null, rows: Rows): Place[] {
  return climbed(p, under, rows).flatMap((x) => (x.to ? [x.to] : []));
}

/** Whether `to` stands above `p`. */
export function isUnder(p: Place, to: Place, rows: Rows, under: Under | null = null): boolean {
  return climbed(p, under, rows).some((x) => !!x.to && same(x.to, to));
}

// ------------------------------------------------------------------------------------------------ names and icons

/** Home's own Inbox history is titled for it (`InboxHistory.tsx`). */
const historyWord = (home?: boolean): string => (home ? t("shell.crumb.homeInboxHistory") : t("shell.crumb.inboxHistory"));

/** The word for what a place opens, while its name is not here. */
function kindWord(p: Place): string {
  const c = p.screen;
  switch (c.kind) {
    case "none":
      return p.project ? t("common.project") : t("common.home");
    case "thread":
      return c.lineage ? t("common.lineage") : c.run ? t("shell.crumb.subAgent") : t("common.thread");
    case "needs":
      return c.ask ? t("common.ask") : c.notice ? t("common.notice") : c.history ? historyWord(c.home) : t("common.inbox");
    case "runs":
      return c.id ? t("common.routine") : t("common.routines");
    case "outcome":
      return c.item ? t("common.task") : t("common.outcome");
    case "board":
      return c.post ? t("common.post") : c.channel ? t("shell.crumb.channel") : t("common.board");
    case "wiki":
      return c.slug ? t("common.wikiDoc") : c.folder ? t("shell.crumb.folder") : t("common.wiki");
    case "files":
      return c.path ? t("shell.crumb.folder") : c.node ? t("common.machine") : t("common.files");
    case "deliverable":
      return t("common.deliverable");
    case "assistant":
      return !c.sel ? t("common.assistant") : c.tab === "approved" ? t("common.contact") : c.tab === "lines" ? t("shell.crumb.channel") : t("shell.crumb.request");
    case "chat":
      return t("shell.crumb.chat");
    case "view":
      return t("common.view");
    case "settings-page":
      return c.area ? t("shell.crumb.page") : t("common.settings");
    default:
      return placeLabel(p);
  }
}

/** The name of what a place opens as a crumb says it; empty while it is not known. */
function nameOf(p: Place, rows: Rows): string {
  const c = p.screen;
  const names = rows.names;
  const said = (): string => rows.saidName?.(p) ?? "";
  switch (c.kind) {
    case "none":
      return p.project ? (names.project?.(p.project) ?? "") : t("common.home");
    case "thread":
      if (c.lineage) return t("common.lineage");
      return (c.run ? names.run?.(c.id, c.run) : names.thread?.(c.id)) || said();
    case "needs":
      if (c.ask) return names.ask?.(c.ask) || said();
      if (c.notice) return names.notice?.(c.notice) || said();
      return inboxHistoryActive(c) ? historyWord(c.home) : t("common.inbox");
    case "runs":
      return c.id ? names.routine?.(c.id) || said() : t("common.routines");
    case "outcome":
      if (c.item) return names.item?.(c.item) || said();
      return c.id === "other" ? t("common.other") : names.outcome?.(c.id) || said();
    case "deliverable":
      return names.deliverable?.(c.id) || said();
    case "wiki":
      // Under its contact the wiki is just that: the crumb before it says whose.
      return c.slug || c.folder ? placeLabel(p, names) : t("common.wiki");
    case "files":
      if (c.path || !c.node) return placeLabel(p, names);
      return s(rows.row("node", c.node)?.name).trim();
    case "assistant":
      if (!c.sel) return t("common.assistant");
      if (/^you-\d+$/.test(c.sel)) return t("common.you");
      return (c.tab === "approved" && names.contact?.(c.sel)) || said();
    case "chat":
      return /^you-\d+$/.test(c.contact) ? t("common.you") : (names.contact?.(c.contact) ?? "");
    case "view":
      return names.view?.(c.slug, p.project) ?? "";
    default:
      return placeLabel(p, names);
  }
}

const sprite = (i: string): CrumbIcon => ({ kind: "sprite", i });

/** What a place's crumb and its row in the full path are drawn with. */
function iconOf(p: Place, rows: Rows): CrumbIcon {
  const c = p.screen;
  switch (c.kind) {
    case "none":
      return p.project ? { kind: "project", id: p.project } : sprite("i-home");
    case "thread":
      return sprite(c.run || lineageUp(rows.row("thread", c.id)) ? "i-fork" : "i-bubble");
    // A list's own mark, as its row in the sidebar and the dock has it.
    case "needs":
      return sprite(c.ask || c.notice ? "i-ask" : "h-inbox");
    case "outcome":
      return sprite(c.item ? "i-list" : "i-flag");
    case "wiki":
      return sprite(c.folder ? "i-folder" : c.slug ? "i-book" : "h-wiki");
    case "files":
      return sprite("i-folder");
    case "runs":
      return sprite("i-rout");
    case "assistant":
    case "chat":
      return sprite("i-contact");
    case "settings":
    case "settings-page":
      return sprite("i-gear");
    case "terminal":
      return sprite("i-term");
    case "usage":
      return sprite("i-chart");
    case "overview":
      return sprite("i-overview");
    case "views":
    case "view":
      return sprite("i-layers");
    case "roles":
    case "agent-discussions":
      return sprite("i-users");
    case "board":
    case "queue":
      return sprite("i-list");
    case "deliverables":
      return sprite("h-deliverable");
    case "deliverable":
      return sprite("i-doc");
    default:
      return sprite("i-bubble");
  }
}

// ------------------------------------------------------------------------------------------------ the trail

/** Screens of Home's that have no list above them in the address: Home stands before them. Never the Inbox, the Assistant, Settings, Files, Usage or Routines, roots of their own. */
const UNDER_HOME: ReadonlySet<string> = new Set(["in-app", "terminal", "views"]);

/** A screen above another as a crumb: named by who says it, else by its row, else by its kind. */
function crumbOf(x: Above, i: number, rows: Rows): Crumb {
  const name = x.label?.replace(/\s+/g, " ").trim() || (x.to ? nameOf(x.to, rows) : "");
  return {
    key: x.key ?? (x.to ? hashOf(x.to) : `step ${i}`),
    to: x.to,
    ...(x.run ? { run: x.run } : {}),
    label: name || (x.to ? kindWord(x.to) : t("common.back")),
    icon: x.icon ?? (x.to ? iconOf(x.to, rows) : sprite("i-doc")),
    pending: !name,
  };
}

/**
 * Two in a row that read the same: the one before says its kind ("Assistant › Contact › Mara"). From the title up, each
 * against the next as it is drawn.
 */
function sayKinds(trail: Crumb[], title: string): Crumb[] {
  let next = title;
  for (const c of [...trail].reverse()) {
    if (c.to && next && c.label === next) c.label = kindWord(c.to);
    next = c.label;
  }
  return trail;
}

/** The screens above `p`, root first, never `p` itself. `under`: what it was opened under (`shownUnder`). */
export function trailOf(p: Place, under: Under | null, rows: Rows): Crumb[] {
  const steps: Above[] = climbed(p, under, rows).filter((x) => !x.to || !isMode(p, x.to));
  const top = steps.length ? steps[steps.length - 1]!.to : p;
  if (steps.length < TRAIL_MAX && top && !top.project && UNDER_HOME.has(top.screen.kind)) steps.push({ to: scopeOf(null) });
  steps.reverse();
  return sayKinds(
    steps.map((x, i) => crumbOf(x, i, rows)),
    nameOf(p, rows),
  );
}

/** One screen as a crumb, by its row or what it said. */
export const crumbAt = (p: Place, rows: Rows): Crumb => crumbOf({ to: p }, 0, rows);

/** Steps with no address of their own, as crumbs (`TrailOptions.here`). */
export const stepsHere = (steps: readonly Above[], rows: Rows): Crumb[] => steps.map((x, i) => crumbOf({ ...x, key: x.key ?? `here ${i}` }, i, rows));

/** Whether a crumb is the root of the app's own places (a project, Home, the Inbox, Settings…): the one drawn with its icon. */
export const isRootCrumb = (c: Crumb): boolean => !!c.to && (c.to.screen.kind === "none" || parentOf(c.to) === null);

// ------------------------------------------------------------------------------------------------ when it is drawn

/** What stands on screen around the pane. */
export interface Frame {
  phone: boolean;
  /** The scope of the sidebar open beside the pane (a project, or null for Home); left out: none is. */
  sidebar?: string | null;
  /** The Inbox's list, the Assistant's, or the wiki's doc tree stands beside what is open from it. */
  inbox?: boolean;
  assistant?: boolean;
  wiki?: boolean;
  /** One of two panes side by side: its own bar names its project. */
  split?: boolean;
  /** The sidebar beside the pane does not list the screen shown (an outcome, where a project's Overview lists them): its way up is drawn. */
  unlisted?: boolean;
  /** A pop-out window, the screen it was opened on (null: not known), and that one as a crumb while another is shown. */
  popout?: { first: Place | null; back?: Crumb | null };
}

/** Whether a crumb's own list is on screen beside the pane. */
function beside(c: Crumb, f: Frame): boolean {
  if (f.phone || !c.to) return false;
  const p = c.to;
  const x = p.screen;
  if (x.kind === "none") return f.sidebar !== undefined && f.sidebar === p.project;
  if (x.kind === "needs") return !!f.inbox && !x.ask && !x.notice && !x.history;
  // Settings' list stands beside its pages at every width but a phone's: it is the sidebar's, which a pop-out has none of.
  if (x.kind === "settings-page") return !x.area && !f.popout;
  if (x.kind === "assistant") return !!f.assistant && !x.sel && !x.add;
  if (x.kind === "wiki") return !!f.wiki && !x.slug && !x.folder;
  return false;
}

/**
 * A trail as a pane holds it: a split's bar names its project already; a pop-out has no lists to go to, and its trail
 * starts at the screen it was opened on. One with nothing left above it there (the Inbox, a thread of its own), or nothing
 * but what is beside it already (a doc by the wiki's tree, a contact by the Assistant's list), stands under that screen:
 * the window has no sidebar and no dock, so nothing else in it leads back. Nor does Settings itself in a wide one: with no
 * list there, it is its first page.
 */
export function trailIn(trail: readonly Crumb[], f: Frame): Crumb[] {
  const isList = (c: Crumb) => c.to?.screen.kind === "none";
  if (f.popout) {
    const first = f.popout.first;
    const from = first ? trail.findIndex((c) => c.to && same(c.to, first)) : -1;
    const isInbox = (c: Crumb) => c.to?.screen.kind === "needs" && !c.to.screen.ask && !c.to.screen.notice;
    const above = trail.slice(Math.max(from, 0)).filter((c) => !isList(c) && !isInbox(c));
    const noWayUp = (c: Crumb) => beside(c, f) || (!f.phone && c.to?.screen.kind === "settings-page" && !c.to.screen.area);
    return f.popout.back && above.every(noWayUp) ? [f.popout.back] : above;
  }
  return f.split ? trail.filter((c) => !isList(c)) : [...trail];
}

/**
 * Whether a trail is drawn: some screen above is not on screen beside the pane. Then it is drawn whole. In a pop-out gone
 * on from its first screen always: `trailIn` gave it a way back there; and so for a screen its sidebar does not list.
 */
export function trailDrawn(trail: readonly Crumb[], frame: Frame): boolean {
  if (frame.popout?.back || frame.unlisted) return trail.length > 0;
  return trail.some((c) => !beside(c, frame));
}

/** The room a header has for its trail, by its width in steps (never measured from the words). */
export type Room = "wide" | "mid" | "tight" | "one";
export const roomOf = (width: number): Room => (width >= 880 ? "wide" : width >= 560 ? "mid" : "tight");

/** What of a trail is named in a room: those before the `…`, whether there is one, and those after it. */
export function crumbsShown(trail: readonly Crumb[], room: Room): { lead: Crumb[]; folded: boolean; tail: Crumb[] } {
  const n = trail.length;
  const whole = room === "wide" ? 4 : room === "mid" ? 2 : 1;
  if (n <= whole) return { lead: [...trail], folded: false, tail: [] };
  if (room === "wide") return { lead: [trail[0]!], folded: true, tail: trail.slice(-2) };
  if (room === "mid") return { lead: [trail[0]!], folded: true, tail: trail.slice(-1) };
  return { lead: [], folded: true, tail: room === "tight" ? trail.slice(-1) : [] };
}

// ------------------------------------------------------------------------------------------------ the app's own rows

/** What the screens said stands above them, by address: while each is shown, and the last it said after. */
const [sayings, setSayings] = createSignal<ReadonlyMap<string, { steps: readonly Above[]; by: object }>>(new Map(), { ownedWrite: true });
const saidBefore = new Map<string, readonly Above[]>();
/** What rows said of where things stand, kept once the copy lets them go or nothing watches them. */
const facts = new Map<string, Row>();
const [threadsGone, setThreadsGone] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
/** The threads above that the hub named and the device does not hold, as rows (`learnAbove`). */
const [learned, setLearned] = createSignal<ReadonlyMap<string, Row>>(new Map(), { ownedWrite: true });
const FACTS_MOST = 500;
const SAID_MOST = 100;
/** Which hub the rows are of, counted: a read asked of one hub that answers after a switch says nothing of the next. */
let hubs = 0;
export const hubNow = (): number => hubs;

onHubSwitch(() => {
  // First: what reads again as the rest clears reads as the new hub's.
  hubs++;
  facts.clear();
  saidBefore.clear();
  setSayings(() => new Map());
  setThreadsGone(() => new Set<string>());
  setLearned(() => new Map());
});

function keepLast<T>(m: Map<string, T>, key: string, v: T, most: number): void {
  m.delete(key);
  m.set(key, v);
  while (m.size > most) m.delete(m.keys().next().value!);
}

/**
 * A screen that knows what stands above it better than its address and the rows do (a run's way up, a location's own
 * folder) says it here while it is shown, nearest first; another call for the address replaces it. The function returned
 * takes it back, unless it was said again since.
 */
export function sayAbove(at: Place, steps: readonly Above[]): () => void {
  const key = hashOf(at);
  const by = {};
  setSayings((m) => new Map(m).set(key, { steps, by }));
  // Kept for the entries behind: a screen gone still tells which of them it stood under.
  keepLast(saidBefore, key, steps.map(({ run: _run, ...x }) => x), SAID_MOST);
  return () =>
    void setSayings((m) => {
      if (m.get(key)?.by !== by) return m;
      const left = new Map(m);
      left.delete(key);
      return left;
    });
}

/** The fields of a row the rules read. */
const FACT_FIELDS = ["id", "project", "parent", "origin", "assistant", "ask", "thread", "via", "for_hive", "from", "claim", "past_claims", "name"] as const;

function rowOf(kind: RowKind, id: string): Row | null | undefined {
  const key = `${kind} ${id}`;
  let row: Row | null | undefined;
  try {
    row = heldRow(kind, id) as Row | null | undefined;
  } catch {
    // Not started yet.
  }
  // Null: the device answered that it holds none; undefined: not answered yet.
  if (!row) return (kind === "thread" ? learned().get(id) : undefined) ?? facts.get(key) ?? row;
  const kept: Row = {};
  for (const f of FACT_FIELDS) if (f in row) kept[f] = row[f]!;
  keepLast(facts, key, kept, FACTS_MOST);
  return row;
}

/** Whether a `sidebar_page` row is one of `project`'s own (Home's: null) that its sidebar lists. */
export const pinnedPage = (row: Row, slug: string, project: string | null): boolean => row.slug === slug && (s(row.project) || null) === project && row.status !== "draft" && row.status !== "archived";

/** The app's rows, names and what its screens said: read in a tracked scope, each is heard. */
export const liveRows: Rows = {
  row: rowOf,
  gone: (id) => threadsGone().has(id),
  pinned: (slug, project) => !!listedRow("sidebar_page", undefined, (r) => pinnedPage(r, slug, project)),
  said: (p) => sayings().get(hashOf(p))?.steps ?? null,
  names: liveNames,
  saidName,
};
/** The same, with what the screens left said too: for the entries behind the shown one. */
const rowsBehind: Rows = { ...liveRows, said: (p) => liveRows.said!(p) ?? saidBefore.get(hashOf(p)) ?? null };

/**
 * The hub's word on the threads above one (`threads.index` with `ancestor_of`): `rows` are those there are, `asked` the ones
 * of that thread's own lineage a trail names (never another's: the hub was not asked about those). One asked for and not
 * among the rows is gone. Told only while the hub asked is still the app's (`hubNow`).
 */
export function learnAbove(rows: readonly Row[], asked: readonly string[]): void {
  const there = new Set(rows.map((r) => s(r.id)));
  setLearned((m) => {
    const next = new Map(m);
    for (const r of rows) keepLast(next, s(r.id), r, FACTS_MOST);
    return next;
  });
  const gone = asked.filter((id) => !there.has(id));
  setThreadsGone((was) => {
    const next = new Set([...was].filter((id) => !there.has(id)));
    for (const id of gone) next.add(id);
    return next;
  });
}

registerStructure({
  above: (p, under) => {
    // Off the phone `/lineage` is a panel beside the thread or its run: what is above it is what is above that. The phone's
    // is a screen of its own, over it.
    const c = p.screen;
    if (c.kind === "thread" && c.lineage && !untrack(phone)) return aboveOf({ project: p.project, screen: { kind: "thread", id: c.id, ...(c.run ? { run: c.run } : {}) } }, under, liveRows);
    return aboveOf(p, under, liveRows);
  },
  under: (to, how) => underFor(to, how, liveRows),
});

// ------------------------------------------------------------------------------------------------ going up

/**
 * Up to a screen above the one shown: back to it when only screens under it stand between, else written over this entry
 * (`closeTo`), so going back afterwards never returns into what was left. A local step does what it says. The keyboard goes
 * to the landed screen's title (`landFocus.ts`), unless its caller puts it somewhere itself (`focus: false`).
 */
export function climb(to: Crumb | Place, how: { focus?: boolean } = {}): void {
  if (!("screen" in to) && (to.run || !to.to)) return to.run?.();
  const place = "screen" in to ? to : to.to!;
  untrack(() => {
    const here = shownPlace();
    // Those between here and there are known from the trail itself, whatever their own rows and screens still say.
    const between = new Set<string>([screenKey(here)]);
    for (const x of climbed(here, shownUnder(), rowsBehind)) {
      if (x.to && same(x.to, place)) break;
      if (x.to) between.add(screenKey(x.to));
    }
    const owns = (p: Place, under: Under | null): boolean => !same(p, place) && (between.has(screenKey(p)) || isUnder(p, place, rowsBehind, under));
    // The entry it stands on already may say its address another way (a thread with its lineage open): gone back to as it is.
    const behind = beforeFlow(owns);
    closeTo(behind && same(behind, place) ? behind : place, owns);
    if (how.focus !== false) focusLanded(() => untrack(() => same(shownPlace(), place)));
  });
}
