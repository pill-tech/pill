// Search's rules that need no screen (UNIFIED_SPEC 7.1, Search; section 9, S7 and S9): the four categories, their order
// and its moves, how many hits a group shows, the outcomes' order by state, and thread text merged with the title hits
// so a thread found both ways shows once. Search.tsx draws them; the tests read them here.

import { THREADS_PAGE_QUERY_MAX } from "@pill/sync";
import type { Row, SearchCategory, ThreadSearchKind, ThreadsPageQuery } from "@pill/sync";
import { LISTED_BY, listedThread } from "../thread/messageable";
import type { ListedRoles } from "../thread/messageable";
import type { Screen } from "../route";
import "../i18n/catalogs/en/panels";
import { localeNow } from "../i18n/current";
import { joined } from "../i18n/spacing";
import { t } from "../i18n/t";

/** The four categories as the member sees them, in the default order. */
export const CATEGORY_NAMES: Readonly<Record<SearchCategory, string>> = {
  get discussions() {
    return t("common.discussions");
  },
  get threads() {
    return t("common.threads");
  },
  get tasks() {
    return t("common.tasks");
  },
  get outcomes() {
    return t("common.outcomes");
  },
};

/** The kinds of the filter row: "All", then each category, one at a time. */
export type SearchKind = "all" | SearchCategory;
export const KINDS: ReadonlyArray<{ value: SearchKind; name: string }> = (["all", "discussions", "threads", "tasks", "outcomes"] as const).map((value) => ({
  value,
  get name() {
    return value === "all" ? t("panels.search.kind.all") : CATEGORY_NAMES[value];
  },
}));

/** While every kind shows, a group lists six hits and then "Show all". */
export const SHOWN_ALL = 6;
/** A kind chosen alone lists 20 hits, and "Show more" 20 more each time. */
export const SHOWN_ONE = 20;
/** A project list longer than this has its own field, "Search projects". */
export const PROJECTS_FIELD_PAST = 8;
/** How far a mouse moves a head before it lifts it (a finger lifts by the grip alone). */
export const LIFT_PX = 4;
/** How long the words rest before thread text is asked. */
export const TEXT_WAIT_MS = 250;
/** How long the words rest before thread titles are asked of the hub (`threads_page` with `query`, Wave S3c). */
export const TITLE_WAIT_MS = 150;
/**
 * The words a search asks the hub for, cut to the longest it reads (`THREADS_PAGE_QUERY_MAX`, in characters as the hub
 * counts them: code points, never UTF-16 units), so a long paste is cut rather than refused, and never mid-emoji.
 */
export function cutQuery(words: string): string {
  return Array.from(words).slice(0, THREADS_PAGE_QUERY_MAX).join("");
}

/** The fewest characters (code points) a title search asks the hub for: one letter is in nearly every title. */
export const TITLE_QUERY_LEAST = 2;

/**
 * The words a title search asks the hub for while `kind` shows: the words trimmed, or none ("") for a single character
 * or a kind that lists no thread (Tasks or Outcomes alone), so a pause pulls no page of titles nobody sees.
 */
export function hubTitleWords(words: string, kind: SearchKind): string {
  if (kind !== "all" && kind !== "discussions" && kind !== "threads") return "";
  const w = words.trim();
  return Array.from(w).length >= TITLE_QUERY_LEAST ? w : "";
}

/**
 * The hub's page of threads whose titles hold the words (Wave S3c, `threads_page_filters`), in the place chosen: every
 * bucket, never a hidden check-in (Search never lists one). Null with no words. `searchKind` (Discussions or Threads
 * alone, on a hub that said `threads_page_scopes`): that kind's titles alone, as `isSearchDiscussion` tells them apart,
 * so each pages on its own.
 */
export function titlePageQuery(words: string, choice: ProjectChoice, searchKind?: ThreadSearchKind): ThreadsPageQuery | null {
  const q = cutQuery(words.trim()).trim();
  if (!q) return null;
  return {
    query: q,
    ...(choice.kind === "project" ? { project: choice.id } : choice.kind === "home" ? { homeOnly: true } : {}),
    bucket: "all",
    hiddenHub: false,
    ...(searchKind ? { searchKind } : {}),
  };
}

/**
 * The kind a title search asks the hub for alone: Discussions or Threads while that kind alone shows on a hub that scopes
 * pages (`scopes`, `threads_page_scopes`); else none, and the page holds both.
 */
export function titleSearchKind(kind: SearchKind, scopes: boolean): ThreadSearchKind | undefined {
  return scopes && (kind === "discussions" || kind === "threads") ? kind : undefined;
}

/** How many titles the device finds already of what a title page holds: the kind alone, or both. */
export function titledHeldOf(cats: { discussions: { titled?: number }; threads: { titled?: number } }, searchKind: ThreadSearchKind | undefined): number {
  if (searchKind === "discussions") return cats.discussions.titled ?? 0;
  if (searchKind === "threads") return cats.threads.titled ?? 0;
  return (cats.discussions.titled ?? 0) + (cats.threads.titled ?? 0);
}

/** How many of a group's hits show: six while every kind shows; 20, then 20 more a press, for a kind alone. */
export function shownOf(kind: SearchKind, more: number): number {
  return kind === "all" ? SHOWN_ALL : SHOWN_ONE * (1 + Math.max(0, more));
}

/** The order with `cat` moved `by` places, or null at either end (nothing moves). */
export function moveCategory<T extends string>(order: readonly T[], cat: T, by: number): T[] | null {
  const at = order.indexOf(cat);
  const to = at + by;
  if (at < 0 || by === 0 || to < 0 || to >= order.length) return null;
  const next = order.filter((c) => c !== cat);
  next.splice(to, 0, cat);
  return next;
}

/** The order with `cat` dropped at `to`, an index into the order as shown with it still in place. */
export function dropCategory<T extends string>(order: readonly T[], cat: T, to: number): T[] {
  const next = order.filter((c) => c !== cat);
  next.splice(Math.max(0, Math.min(next.length, to)), 0, cat);
  return next;
}

/** What a move says to a screen reader, in the app's own form. */
export function movedWords(name: string, n: number, total: number): string {
  return t("panels.search.moved", { name, n: String(n), total: String(total) });
}

/** An outcome's place in Search: open first, then later, then settled (`done`, or any state the app has no word for). */
export function outcomeRank(state: unknown): number {
  return state === "open" ? 0 : state === "later" ? 1 : 2;
}

/** The word under a later or settled outcome's name; an open one has none. */
export function outcomeStateWord(state: unknown): string | undefined {
  const r = outcomeRank(state);
  return r === 1 ? t("common.later") : r === 2 ? t("common.settled") : undefined;
}

/** Outcomes of every state, open first, then later, then settled; inside a state as given. */
export function sortOutcomes<T extends { state?: unknown }>(rows: readonly T[]): T[] {
  return rows.map((r, i) => ({ r, i })).sort((a, b) => outcomeRank(a.r.state) - outcomeRank(b.r.state) || a.i - b.i).map((x) => x.r);
}

/** A thread found by what was said in it, as `threads.search` answers. */
export interface TextHit {
  thread_id: string;
  at: number;
}

/**
 * The text hits shown after the title hits: newest first, each thread once, and none a title hit already shows (a
 * thread found both ways shows once, as its title hit).
 */
export function textHitsAfter<T extends TextHit>(titleIds: Iterable<string>, text: readonly T[]): T[] {
  const seen = new Set(titleIds);
  const out: T[] = [];
  for (const h of [...text].sort((a, b) => (Number(b.at) || 0) - (Number(a.at) || 0))) {
    if (!h.thread_id || seen.has(h.thread_id)) continue;
    seen.add(h.thread_id);
    out.push(h);
  }
  return out;
}

/** A snippet's words, each `[marked]` part apart, for drawing the marks. */
export function snippetParts(snippet: string): Array<{ text: string; mark: boolean }> {
  const out: Array<{ text: string; mark: boolean }> = [];
  const re = /\[([^\]]*)\]/g;
  let last = 0;
  for (let m = re.exec(snippet); m; m = re.exec(snippet)) {
    if (m.index > last) out.push({ text: snippet.slice(last, m.index), mark: false });
    if (m[1]) out.push({ text: m[1], mark: true });
    last = m.index + m[0].length;
  }
  if (last < snippet.length) out.push({ text: snippet.slice(last), mark: false });
  return out;
}

/** The project choice: every project, Home alone, or one project by its id. */
export type ProjectChoice = { kind: "all" } | { kind: "home" } | { kind: "project"; id: string };

/** Whether something in `project` (null: Home) is in the choice. */
export function inChoice(choice: ProjectChoice, project: string | null): boolean {
  return choice.kind === "all" || (choice.kind === "home" ? project === null : project === choice.id);
}

/**
 * A screen's name as Search says it: a project's carries the project's name ("Cobalt Inbox"), so it is told apart from
 * Home's ("Inbox"). A project not held here, or one with no name, leaves the bare name, never its id.
 */
export function screenDisplayName(name: string, projectName?: string | null): string {
  const project = projectName?.trim();
  if (!project) return name;
  // Chinese is told apart with no space, but beside a Latin name.
  return localeNow() === "en" ? `${project} ${name}` : joined(project, name);
}

/**
 * Whether a place (null: Home) has a screen to go to: a project's Overview, wiki, roles and agent discussions are its own, and
 * Files and the Terminal belong to no project, so they are offered once, from Home.
 */
export function offered(screen: Screen, project: string | null): boolean {
  return !((screen.kind === "overview" || screen.kind === "wiki" || screen.kind === "roles" || screen.kind === "agent-discussions") && project === null) && !((screen.kind === "files" || screen.kind === "terminal") && project !== null);
}

/** What "Go to" reads to match the words: the screens it names, where the member is, and the projects held here. */
export interface GoToFrom<S> {
  /** `english`: its English name, where `name` is in another language. The words find it by either, or by what it holds (`also`). */
  screens: ReadonlyArray<{ key: string; name: string; english?: string | undefined; also?: readonly string[] | undefined; screen: S }>;
  /** The project shown, or null on Home. */
  here: string | null;
  projects: ReadonlyArray<{ id: string; name: string; archived: boolean }>;
  /** Whether a project is in the project choice. */
  within: (project: string) => boolean;
  /** Whether a place has the screen at all (`offered`). */
  offered: (screen: S, project: string | null) => boolean;
}

/** A screen "Go to" offers: the hit's id (the screen's key and its place), its place (null: Home) and its row's name. */
export interface GoToMatch<S> {
  id: string;
  name: string;
  /** The project's name that `name` starts with, the part a narrow row cuts; none for a bare name. */
  lead?: string;
  project: string | null;
  screen: S;
}

/**
 * The screens the words go to, screen by screen, each place once: the project shown and Home by the start of the
 * screen's name, and any project by its whole name, a space and the start of the screen's ("cobalt inb"; none needed
 * before a Chinese one). So a
 * project's name alone lists none of its screens, whether it is the one shown or not. A project other than the one
 * shown is offered only while it is in the project choice and not archived. Of projects with one name, the one shown
 * comes first.
 */
export function goToMatches<S>(words: string, from: GoToFrom<S>): GoToMatch<S>[] {
  const q = words.trim().toLowerCase();
  if (!q) return [];
  const { here } = from;
  const hereName = from.projects.find((p) => p.id === here)?.name;
  // Each project the words name whole, with the words left to start a screen's name.
  const asked = [...from.projects].sort((a, b) => Number(b.id === here) - Number(a.id === here)).flatMap((p) => {
    const lead = p.name.trim().toLowerCase();
    const rest = q.slice(lead.length);
    if (!lead || !q.startsWith(lead) || !/^(?: |\p{Script=Han})/u.test(rest) || (p.id !== here && (p.archived || !from.within(p.id)))) return [];
    return [{ id: p.id, name: p.name, rest: rest.trim() }];
  });
  return from.screens.flatMap(({ key, name, english, also, screen }) => {
    const starts = (w: string) => [name, english ?? "", ...(also ?? [])].some((said) => said.toLowerCase().startsWith(w));
    const places = new Map<string | null, string | undefined>();
    if (starts(q)) {
      if (here) places.set(here, hereName);
      places.set(null, undefined);
    }
    for (const p of asked) if (starts(p.rest)) places.set(p.id, p.name);
    return [...places]
      .filter(([project]) => from.offered(screen, project))
      .map(([project, projectName]) => ({ id: `${key}:${project ?? "home"}`, name: screenDisplayName(name, projectName), lead: projectName?.trim() || undefined, project, screen }));
  });
}

/** What `threads.search` is asked for a choice: a project, or nothing (Home's threads are kept after the answer). */
export function textProjectOf(choice: ProjectChoice): string | null {
  return choice.kind === "project" ? choice.id : null;
}

/**
 * The fields of each thread Search reads (`usePicks`): what tells a discussion from a thread (`LISTED_BY`), the title
 * it is found by, and when it last took a turn. One subscription for the whole list, never one per row. Every one is
 * held in a thread row cut to what a list draws (`SLIM_THREAD`), `joined_at` (G15) among them: a row at rest asks
 * nothing more of the hub.
 */
export const SEARCH_THREAD_FIELDS: readonly string[] = [...new Set([...LISTED_BY, "title", "last_turn.at", "last_at", ...paletteThreadFields()])];

/**
 * The fields the palette's own commands read of each thread (Wave N10): what the sidebar groups threads by
 * (`GROUPED_BY`, `shell/settle.tsx`, written out here so this file stays free of the sidebar's screen code), queued
 * sends, and an Assistant contact's chat: "Settle idle threads" settles only what nothing holds. Each held in a slim row.
 */
export function paletteThreadFields(): string[] {
  return ["state", "turn", "snoozed_until", "pinned", "quiet.stuck_at", "holds_work", "waits_on_helpers", "helper_wait_indefinite", "queued", "assistant.contact_id"];
}

/**
 * Whether a thread is found under Discussions, from its picked fields: a project's thread the sidebar lists among the
 * project's Discussions (`listedThread`), by the same rules as the hub's `threads.search`. Every other thread is found
 * under Threads (a hidden check-in under neither). `roles`: `undefined` while still read, when only the member's own
 * project threads are discussions.
 */
export function isSearchDiscussion(picked: Row, roles: ListedRoles | undefined, id?: string): boolean {
  const project = picked.project;
  return typeof project === "string" && project !== "" && listedThread(picked, roles, id);
}
