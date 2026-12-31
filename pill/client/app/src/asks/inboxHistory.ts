// Inbox History (`#/inbox/history`, `#/inbox/home/history`, `#/p/<project>/inbox/history`): the page's pure parts.
// What its filters hold and offer, the `inbox.history` read they make, the words each entry and count says, and where an entry opens. The page
// itself is `InboxHistory.tsx`; the hub answers the read (`pill_hub::inbox_history`).

import type { Place } from "../route";
import { inboxPlace, isHomeScope, type InboxScopeId } from "./inboxScope";
import { lineDown } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { plainWords } from "../shell/refusals";
import { localeNow } from "../i18n/current";
import { labelled } from "../i18n/join";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

/** Which of the Inbox's kinds are listed: asks take integration access requests with them. */
export type HistoryKind = "all" | "asks" | "notices";
/** How an entry stands, as a filter: `open` is an open ask or request, and a notice still active. */
export type HistoryStatus = "all" | "open" | "answered" | "withdrawn" | "dismissed";
/** How far back the list reaches. */
export type HistoryRange = "any" | "today" | "7d" | "30d" | "90d";

export interface HistoryFilters {
  query: string;
  kind: HistoryKind;
  status: HistoryStatus;
  /** Every place's list only: `""` every place, `"home"` Home's own, else a project's id. A scoped list is its own. */
  project: string;
  range: HistoryRange;
}

export const DEFAULT_FILTERS: Readonly<HistoryFilters> = Object.freeze({ query: "", kind: "all", status: "all", project: "", range: "any" });

/** One entry of `inbox.history`, as the hub says it. */
export interface HistoryEntry {
  kind: "ask" | "notice" | "access_request";
  id: string;
  status: "open" | "answered" | "withdrawn" | "active" | "dismissed";
  at: number;
  raised_at: number;
  project?: string;
  project_name?: string;
  thread?: string;
  thread_title?: string;
  who: string;
  /** Whether `who` is a role's or a person's own name, else the hub's word for one with none. None from an older hub. */
  who_own?: boolean;
  title: string;
  preview?: string;
  /** An answered ask's answers, each part's apart: `own` in a person's or an agent's words, else the hub's. None from an older hub. */
  answers?: ReadonlyArray<{ text: string; own?: boolean }>;
  blocking?: boolean;
  parts_count?: number;
  deliverable_name?: string;
  integration?: string;
}

/** A page of `inbox.history`. */
export interface HistoryPage {
  rev?: number;
  total: number;
  has_more: boolean;
  next_cursor?: string | null;
  entries: HistoryEntry[];
}

/** The entries one page reads. */
export const HISTORY_PAGE = 40;
/** The most entries one read takes (the hub holds `limit` to 100). */
export const HISTORY_READ_MOST = 100;
/** How long typing rests before the list is read again. */
export const QUERY_REST_MS = 180;

export const KIND_OPTIONS = (): ReadonlyArray<readonly [HistoryKind, string]> => [
  ["all", t("asks.find.all")],
  ["asks", t("asks.view.asks")],
  ["notices", t("asks.notices")],
];

export const RANGE_OPTIONS = (): ReadonlyArray<{ value: HistoryRange; name: string }> => [
  { value: "any", name: t("asks.hist.any") },
  { value: "today", name: t("asks.hist.today") },
  { value: "7d", name: t("asks.hist.d7") },
  { value: "30d", name: t("asks.hist.d30") },
  { value: "90d", name: t("asks.hist.d90") },
];

/** The statuses a kind offers, each in its own word: a notice is Active, never Open; an ask is never Dismissed. */
export function statusOptions(kind: HistoryKind): Array<{ value: HistoryStatus; name: string }> {
  const all = { value: "all" as const, name: t("asks.hist.allStatuses") };
  if (kind === "asks") return [all, { value: "open", name: t("asks.hist.openState") }, { value: "answered", name: t("asks.answered") }, { value: "withdrawn", name: t("asks.dis.withdrawn") }];
  if (kind === "notices") return [all, { value: "open", name: t("asks.hist.active") }, { value: "dismissed", name: t("asks.dis.dismissed") }];
  return [all, { value: "open", name: t("asks.hist.openState") }, { value: "answered", name: t("asks.answered") }, { value: "withdrawn", name: t("asks.dis.withdrawn") }, { value: "dismissed", name: t("asks.dis.dismissed") }];
}

/** Whether a status is one the kind offers. */
export const statusFits = (kind: HistoryKind, status: HistoryStatus): boolean => statusOptions(kind).some((o) => o.value === status);

/** The filters with another kind: a status the kind does not offer goes back to every status. */
export function withKind(f: HistoryFilters, kind: HistoryKind): HistoryFilters {
  return { ...f, kind, status: statusFits(kind, f.status) ? f.status : "all" };
}

const DAY = 86_400_000;

/** Where a range starts (epoch ms), by the device's own day for Today; none for any time. */
export function sinceOf(range: HistoryRange, now: number = Date.now()): number | undefined {
  if (range === "today") {
    const d = new Date(now);
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  }
  const days = range === "7d" ? 7 : range === "30d" ? 30 : range === "90d" ? 90 : 0;
  return days ? now - days * DAY : undefined;
}

/** The filters beside the search, in their order. The kind is no filter: it is the page's tabs. */
export type FilterKey = "status" | "project" | "range";
export const FILTER_LABELS: Readonly<Record<FilterKey, string>> = { get status() { return t("asks.hist.status"); }, get project() { return t("asks.w.project"); }, get range() { return t("asks.hist.when"); } };

/** The filters a list has: a project's own list, and Home's, has no project to pick. */
export const filterKeys = (scoped: boolean): FilterKey[] => (scoped ? ["status", "range"] : ["status", "project", "range"]);

/** Whether a filter is off its default. */
export const filterOn = (f: HistoryFilters, key: FilterKey): boolean => (key === "status" ? f.status !== "all" : key === "project" ? !!f.project : f.range !== "any");

/** The filters off their defaults, in order (a project's own scope is no filter). */
export const filtersOn = (f: HistoryFilters, scoped: boolean): FilterKey[] => filterKeys(scoped).filter((k) => filterOn(f, k));

/** Whether two lists are the same one: the tab, the search and every filter alike. */
export const sameFilters = (a: HistoryFilters, b: HistoryFilters): boolean => filtersKey(a) === filtersKey(b);

/**
 * Whether an empty list read for `had` is still empty for `f`, without asking: the same list, or its own search typed
 * further (every word must match, so more letters never find more). Any other tab, filter or search may hold something.
 */
export const stillEmpty = (had: HistoryFilters, f: HistoryFilters): boolean => sameFilters(had, f) || (!!had.query.trim() && f.query.trim().startsWith(had.query.trim()) && sameFilters({ ...had, query: "" }, { ...f, query: "" }));

/**
 * Whether the list read for `had`, `shown` of its entries drawn, stands for `f` until `f` is read: while it draws
 * something, or is known to be empty for `f` too. One whose every entry is left out for now (a notice held for its Undo,
 * under Active) draws nothing, so it says nothing of another list.
 */
export const listStands = (shown: number, had: HistoryFilters, f: HistoryFilters): boolean => shown > 0 || stillEmpty(had, f);

/** The list with every filter back at its default: its tab and its search stay as they are. */
export const withoutFilters = (f: HistoryFilters): HistoryFilters => ({ ...f, status: "all", project: "", range: "any" });

/** Whether a search or a filter narrows the tab's list (the tab itself narrows nothing). */
export const narrowed = (f: HistoryFilters, scoped: boolean): boolean => !!f.query.trim() || filtersOn(f, scoped).length > 0;

/** What an empty list says, and what its button clears, when something narrows it. */
export function emptyHistory(f: HistoryFilters, scoped: boolean): { title: string; clear: string | null } {
  if (!narrowed(f, scoped)) return { title: f.kind === "asks" ? t("asks.hist.noAsks") : f.kind === "notices" ? t("asks.hist.noNotices") : t("asks.hist.none"), clear: null };
  return { title: t("asks.hist.noMatches"), clear: !f.query.trim() ? t("asks.hist.clearFilters") : filtersOn(f, scoped).length > 0 ? t("asks.clearAll") : t("asks.hist.clearSearch") };
}

/** Where a key moves along `n` tabs from the one at `at`: the arrows (as the page reads), Home and End; -1 for any other. */
export function tabStep(key: string, at: number, n: number, rtl = false): number {
  if (key === "Home") return 0;
  if (key === "End") return n - 1;
  const by = key === "ArrowRight" ? 1 : key === "ArrowLeft" ? -1 : 0;
  return by ? (at + (rtl ? -by : by) + n) % n : -1;
}

/**
 * Where a key pressed on a tab list moves (`tabStep`), as its page reads (right to left, the arrows turn): the phone's
 * Inbox's tabs and History's. A modifier's arrow is the app's or the browser's (Alt+Left is Back), never the tabs'.
 */
export function tabKeyStep(e: Pick<KeyboardEvent, "key" | "altKey" | "metaKey" | "ctrlKey" | "currentTarget">, at: number, n: number): number {
  if (e.altKey || e.metaKey || e.ctrlKey) return -1;
  return tabStep(e.key, at, n, getComputedStyle(e.currentTarget as Element).direction === "rtl");
}

/** A list that could not be read, and no reason worth a member's time. */
const LOAD_FAILED = (): string => t("asks.hist.couldnt");

/** The hub's own workings in a refusal: its store's errors as they are (`sqlite: …`, `json: …`), its record, its caller. */
const HUB_INTERNAL = /\b(?:sqlite|json):|\bthe record\b|\bthis caller\b/i;

/**
 * What a failed read says: a hub too old to have the read is told as that; a reason in plain words as the hub says it
 * (`plainWords`); anything else (a line that is down, the store's own errors, code, ids) as `fallback`, what did not
 * happen. Never in the engine's, the protocol's or the store's words, and never asking for what Retry beside it does.
 */
export function failWords(e: unknown, fallback: string = LOAD_FAILED()): string {
  const said = e instanceof Error ? e.message : typeof e === "string" ? e : "";
  if (/inbox\.history.*not one of the reads/i.test(said)) return t("asks.hist.updateHub");
  if (lineDown(e) || HUB_INTERNAL.test(said)) return fallback;
  return plainWords(said, fallback).replace(/\. Try again\.?$/i, "");
}

/** The count's place while the list on screen could not be read again: what it counted may have changed since. */
export const STALE_WORDS = (): string => t("asks.hist.stale");
/** And while it is read once more. */
export const UPDATING_WORDS = (): string => t("asks.hist.updating");
/** While a list that could not be read at all, or its next page, is read once more. */
export const LOADING_WORDS = (): string => t("asks.w.loading");
/** The page's one word for reading again what failed: beside the count, by a list not read at all, and in Load more's place. */
export const RETRY_WORDS = (): string => t("asks.w.retry");
/** How long a pressed Retry reads at the least before it says it was refused again: one refused at once is still seen. */
export const RETRY_SEEN_MS = 400;

/**
 * Why a list read again stays as it was, when the hub refused the read: Retry stands by it then. None for a line that is
 * down: the app says Offline itself, and the list is read again as the line comes back. Refused with no reason, it is
 * the update that failed: the list is there.
 */
export const staleReason = (e: unknown): string | null => (lineDown(e) ? null : failWords(e, t("asks.hist.couldntUpdate")));

/**
 * Why the next page did not come, when the hub refused it: said under Load more, which is Retry then. None for a line
 * that is down, as above.
 */
export const moreReason = (e: unknown): string | null => (lineDown(e) ? null : failWords(e, t("asks.hist.couldntMore")));

/**
 * The `inbox.history` read the filters make. `scope`: whose list it is, a project's or Home's own, or null for every
 * place's, where the project filter picks one project or Home's own.
 */
export function historyArgs(f: HistoryFilters, scope: InboxScopeId, opts: { now?: number; cursor?: string | null; limit?: number } = {}): Record<string, unknown> {
  const args: Record<string, unknown> = { limit: opts.limit ?? HISTORY_PAGE };
  if (f.kind !== "all") args.kind = f.kind;
  if (f.status !== "all") args.status = f.status;
  const of = scope || f.project;
  if (isHomeScope(of)) args.home_only = true;
  else if (of) args.project = of;
  const q = f.query.trim();
  if (q) args.query = q;
  const since = sinceOf(f.range, opts.now);
  if (since !== undefined) args.since = since;
  if (opts.cursor) args.cursor = opts.cursor;
  return args;
}

/** What an entry is, in one word. */
export function kindWord(e: Pick<HistoryEntry, "kind">): string {
  return e.kind === "notice" ? t("asks.notice") : e.kind === "access_request" ? t("asks.hist.accessKind") : t("asks.ask");
}

/** How an entry stands, in one word. */
export function statusWord(e: Pick<HistoryEntry, "status">): string {
  switch (e.status) {
    case "open":
      return t("asks.hist.openState");
    case "answered":
      return t("asks.answered");
    case "withdrawn":
      return t("asks.dis.withdrawn");
    case "active":
      return t("asks.hist.active");
    case "dismissed":
      return t("asks.dis.dismissed");
  }
  return "";
}

// What the hub says of an entry in English whatever the app speaks (`hub/src/inbox_history.rs`, and what a PR's action did,
// `hub/src/integrations/git_forge.rs`), in the app's language: known by its words there, which `test/inbox-history.test.mjs`
// holds to the source. What a person or an agent wrote is as they wrote it.

/** The words of a table, by what the hub says; none for any other (nor for a name every object has: `constructor`). */
const wordIn = (table: Readonly<Record<string, () => string>>, said: string): string | undefined => (Object.hasOwn(table, said) ? table[said]!() : undefined);

/** How a part was answered (`answer_said`). */
const ANSWERS: Readonly<Record<string, () => string>> = {
  Approved: () => t("asks.approved"),
  Merged: () => t("asks.pr.merged"),
  Declined: () => t("asks.declined"),
  Denied: () => t("asks.unl.denied"),
  "Cancellation not confirmed": () => t("asks.hist.unconfirmed"),
  "Not cancelled": () => t("asks.hist.notCancelled"),
  "Signed off": () => t("asks.signedOff"),
  "Secret saved": () => t("asks.hist.secretSaved"),
  Given: () => t("asks.given"),
  Yes: () => t("asks.hist.yes"),
  No: () => t("asks.hist.no"),
  "Always allowed": () => t("asks.share.always"),
  "Default model": () => t("asks.fact.defaultModel"),
  "1 file": () => t("asks.hist.file1"),
  "Changes requested:": () => t("asks.pr.changes"),
};
/** How an access request was answered (`decision_said`). */
const DECISIONS: Readonly<Record<string, () => string>> = {
  Granted: () => t("asks.hist.granted"),
  "Allowed once": () => t("asks.share.onceDone"),
  Denied: () => t("asks.unl.denied"),
};
/** How a PR was merged (`MergeMethod`). */
const METHODS: Readonly<Record<string, () => string>> = {
  merge: () => t("asks.hist.merge.merge"),
  squash: () => t("asks.hist.merge.squash"),
  rebase: () => t("asks.hist.merge.rebase"),
};
const methodWord = (method: string): string => wordIn(METHODS, method) ?? method;
/** The answers with something of their own in them. A forge's name holds no `;`: that parts one answer from the next. */
const ANSWERS_WITH: ReadonlyArray<readonly [RegExp, (m: RegExpExecArray) => string]> = [
  [/^(\d+) files$/, (m) => t("asks.nFiles", { n: Number(m[1]) })],
  [/^Approved as a review on ([^;]+); not merged$/, (m) => t("asks.hist.prReview", { forge: m[1]! })],
  [/^Approved as a review on ([^;]+); not merged\. Review comment: ([\s\S]+)$/, (m) => t("asks.hist.prReviewNote", { forge: m[1]!, comment: m[2]! })],
  [/^Merged on ([^(;]+) \(([0-9a-f]{4,40})\) via (squash|merge|rebase)$/, (m) => t("asks.hist.prMergedSha", { forge: m[1]!, sha: m[2]!, method: methodWord(m[3]!) })],
  [/^Merged on ([^;]+?) via (squash|merge|rebase)$/, (m) => t("asks.hist.prMerged", { forge: m[1]!, method: methodWord(m[2]!) })],
  [/^Changes requested: ([\s\S]+)$/, (m) => labelled(t("asks.pr.changes"), m[1]!)],
];

/** One part's answer in the app's language; none where the hub's words are not its own (a choice's, a text's). */
function answerWord(said: string): string | undefined {
  const word = wordIn(ANSWERS, said);
  if (word !== undefined) return word;
  for (const [says, words] of ANSWERS_WITH) {
    const m = says.exec(said);
    if (m) return words(m);
  }
  return undefined;
}

/**
 * The answers of an ask of `count` parts from an older hub, which says them only joined with `; ` (no `answers`): none
 * where it knows not one of them, nor where they come to more than the parts. A person's own `; ` is then among them, and
 * which it is cannot be told.
 */
function answerWords(said: string, count = Infinity): string | undefined {
  const parts: string[] = [];
  for (const part of said.split("; ")) {
    // A review's own `; not merged` is no end of it.
    const last = parts.length - 1;
    if (last >= 0 && part.startsWith("not merged") && /^Approved as a review on [^;]+$/.test(parts[last]!)) parts[last] += `; ${part}`;
    else parts.push(part);
  }
  if (parts.length > count) return undefined;
  const words = parts.map(answerWord);
  return words.some((w) => w !== undefined) ? parts.map((p, i) => words[i] ?? p).join("；") : undefined;
}

/**
 * What an entry's second line says: how an ask or an access request was answered, in the app's language. Anything else
 * (what is asked, why it was withdrawn, a notice's words, an answer in a person's own) is as it was written.
 */
export function previewWord(e: Pick<HistoryEntry, "kind" | "status" | "preview" | "answers" | "parts_count">): string {
  const said = e.preview ?? "";
  if (!said || localeNow() === "en" || e.kind === "notice" || e.status !== "answered") return said;
  if (e.kind === "access_request") {
    // `Granted`, or `Granted: ` and why it was asked for; `Granted:` where that was Markdown's marks alone.
    const [, decision, why] = /^([^:]+)(?::|: ([\s\S]+))?$/.exec(said) ?? [];
    const word = decision === undefined ? undefined : wordIn(DECISIONS, decision);
    return word === undefined ? said : why === undefined ? word : labelled(word, why);
  }
  if (Array.isArray(e.answers)) {
    // Each known for whose words it is: only the hub's are said, and none is parted at a `; ` of its own. With none, the line is a note.
    const words = e.answers.map((a) => (a.own ? undefined : answerWord(a.text)));
    return words.some((w) => w !== undefined) ? e.answers.map((a, i) => words[i] ?? a.text).join("；") : said;
  }
  return answerWord(said) ?? answerWords(said, e.parts_count) ?? said;
}

/** What the hub says is left of a payment the member denied (`still_going`): not over, as an ask that waits is not. */
const LEFT: ReadonlySet<string> = new Set(["Cancellation not confirmed", "Not cancelled"]);

/** The same line as `previewWord`'s, what is left of a denied payment in it apart (`left`), to be drawn as what waits is. */
export function previewSpans(e: Pick<HistoryEntry, "kind" | "status" | "preview" | "answers" | "parts_count">): Array<{ text: string; left?: boolean }> {
  const text = previewWord(e);
  const answers = e.kind === "ask" && e.status === "answered" && Array.isArray(e.answers) ? e.answers : [];
  const left = (a: { text: string; own?: boolean }) => !a.own && LEFT.has(a.text);
  if (!text || !answers.some(left)) return text ? [{ text }] : [];
  const en = localeNow() === "en";
  return answers.flatMap((a, i) => {
    const said = en || a.own ? a.text : (answerWord(a.text) ?? a.text);
    return [...(i ? [{ text: en ? "; " : "；" }] : []), left(a) ? { text: said, left: true } : { text: said }];
  });
}

/** Who raised an entry, where the hub names no one's role or name (`actor_who`, `thread_who`). */
const WHO: Readonly<Record<string, () => string>> = {
  Hive: () => t("asks.who.hive"),
  Assistant: () => t("asks.hist.who.assistant"),
  Routine: () => t("asks.hist.who.routine"),
  Member: () => t("asks.hist.who.member"),
  Outside: () => t("asks.hist.who.outside"),
};

/**
 * Who raised an entry, in the app's language; a role's name and a person's (`whoOwn`) as they are, and Pill's. An older
 * hub does not say whose a name is, but its own `Assistant` is outside every project (`thread_who`): in one (`project`),
 * it is a role's name.
 */
export const whoWord = (who: string, project: string | undefined, whoOwn?: boolean): string => (localeNow() === "en" || whoOwn || (project && who === "Assistant") ? who : (wordIn(WHO, who) ?? who));

/** An id as the hub writes it in a title (`capitalized`). */
const capitalized = (id: string): string => id.trim().replace(/^./u, (c) => c.toUpperCase());

/** An entry's title: an access request names its integration as the catalog does (`integrationName`: GitHub, never github), and a notice with no words is a Notice. */
export function titleWord(e: Pick<HistoryEntry, "kind" | "title" | "preview" | "integration">, integrationName?: string): string {
  if (e.kind === "access_request" && e.integration) return t("asks.hist.access", { name: integrationName?.trim() || capitalized(e.integration) });
  return e.kind === "notice" && e.title === "Notice" && !e.preview ? t("asks.notice") : e.title;
}

/** The count at the end of the tabs: `1 result`, `148 results`. */
export const countWords = (n: number): string => (n === 1 ? t("asks.hist.result") : t("asks.hist.results", { n }));

/** Load more's words: what is left, in parentheses, never a mid-dot. */
export const moreWords = (left: number): string => (left > 0 ? t("asks.hist.moreN", { n: left }) : t("asks.w.loadMore"));

/** Where an entry's project is said: its name, else Home's. */
export const placeWords = (e: Pick<HistoryEntry, "project" | "project_name">): string => (e.project ? e.project_name?.trim() || t("asks.w.project") : t("asks.home"));

/**
 * Where an entry opens, in the place the list is shown in: an ask, and an access request, on the Inbox's own screen
 * (Back returns to History); a notice that delivers a file in Notice Focus. A plain notice opens in its sheet over the
 * list (`"sheet"`).
 */
export function entryOpens(e: Pick<HistoryEntry, "kind" | "id" | "deliverable_name">, scope: InboxScopeId): Place | "sheet" {
  if (e.kind === "notice") return e.deliverable_name ? inboxPlace(scope, { notice: e.id }) : "sheet";
  return inboxPlace(scope, { ask: e.id });
}

/** What opening an entry takes: the Inbox's `openAsk`, the router's `go`, and the page's notice sheet. */
export interface EntryOpeners {
  ask: (id: string, opts: { fromList: false; project: string | null; home?: boolean }) => void;
  go: (to: Place) => void;
  sheet: (id: string) => void;
}

/**
 * Opens an entry as the page does: a plain notice in its sheet; an ask or an access request through `openAsk`, as one
 * from anywhere but the Inbox's list (`fromList: false`), so the marker of an ask the Inbox opened before is cleared,
 * its Back returns here and an answer never steps on into the Inbox's asks or the Quick review; a delivering notice in
 * Notice Focus.
 */
export function openEntry(e: Pick<HistoryEntry, "kind" | "id" | "deliverable_name">, scope: InboxScopeId, how: EntryOpeners): void {
  const to = entryOpens(e, scope);
  if (to === "sheet") return how.sheet(e.id);
  if (to.screen.kind === "needs" && to.screen.ask) return how.ask(to.screen.ask, { fromList: false, ...(isHomeScope(scope) ? { project: null, home: true } : { project: scope }) });
  how.go(to);
}

/** History's own address in a place. */
export const historyPlace = (scope: InboxScopeId): Place => inboxPlace(scope, { history: true });

// The filters of each list (every place's, Home's own, each project's), kept while the app is open: History, then an
// entry, then Back finds the list as it was left. A list of another hub starts afresh (`forgetFilters`).
const kept = new Map<string, HistoryFilters>();

/** What a list showed as it was left: its entries, every page loaded, and how far down it was scrolled. */
export interface HistorySnapshot {
  /** The filters it was read with (`filtersKey`): a list come back to with other filters starts afresh. */
  key: string;
  /** The history entry it stood on (`entryShown`), where the browser names its entries. */
  entry: string | null;
  entries: HistoryEntry[];
  total: number;
  cursor: string | null;
  more: boolean;
  now: number;
  scroll: number;
}
const shown = new Map<string, HistorySnapshot>();

/** The filters as one key: the list read, and the one kept, compared. */
export const filtersKey = (f: HistoryFilters): string => JSON.stringify([f.query, f.kind, f.status, f.project, f.range]);

/** How soon after a step through the browser's history (Back, Forward, an edge swipe) a list mounted is one come back to. */
export const RESTORE_WINDOW_MS = 1500;

/** Whether the list mounts as a step back to it (`stepped`: the router's `lastTraversalAt`), so it shows as it was left. */
export const steppedBack = (stepped: number, now: number = Date.now()): boolean => stepped > 0 && now - stepped >= 0 && now - stepped < RESTORE_WINDOW_MS;

export { entryShown } from "../shell/historyEntry";

/**
 * Whether a list left on an entry is come back to on `entry`: the very entry it was left on, however soon after or late
 * (a press on the Inbox's link is a new one, even at once after a Back). Where the browser names no entries, by the clock.
 */
export const steppedBackTo = (left: Pick<HistorySnapshot, "entry">, entry: string | null, stepped: number, now: number = Date.now()): boolean => (left.entry && entry ? left.entry === entry : steppedBack(stepped, now));

export function keepSnapshot(scope: string | null, s: HistorySnapshot): void {
  shown.set(scope ?? "", { ...s, entries: [...s.entries] });
}

/** The list as it was left, if it was left with these filters; once taken it is gone (a later visit keeps its own). */
export function takeSnapshot(scope: string | null, key: string): HistorySnapshot | null {
  const s = shown.get(scope ?? "");
  shown.delete(scope ?? "");
  return s && s.key === key ? s : null;
}

export function keptFilters(scope: string | null): HistoryFilters {
  return { ...(kept.get(scope ?? "") ?? DEFAULT_FILTERS) };
}

export function keepFilters(scope: string | null, f: HistoryFilters): void {
  kept.set(scope ?? "", { ...f });
}

export function forgetFilters(): void {
  kept.clear();
  shown.clear();
}
onHubSwitch(forgetFilters);

/** Entries joined from pages read one after another: one already listed (moved between reads) is listed once. */
export function joinPages(had: readonly HistoryEntry[], next: readonly HistoryEntry[]): HistoryEntry[] {
  const seen = new Set(had.map((e) => e.id));
  return [...had, ...next.filter((e) => !seen.has(e.id))];
}

/**
 * The reads that list `depth` entries again, from the start: one page, or more where the hub's most a read takes is
 * fewer (each read's `limit`). A list read again keeps every page it had loaded, never collapsing to the first.
 */
export function depthReads(depth: number): number[] {
  let left = Math.max(HISTORY_PAGE, Math.ceil(depth) || 0);
  const reads: number[] = [];
  while (left > 0) {
    const n = Math.min(left, HISTORY_READ_MOST);
    reads.push(n);
    left -= n;
  }
  return reads;
}

/** How an entry stands as shown: a notice dismissed here and held for its Undo already reads Dismissed. */
export function shownStatus(e: Pick<HistoryEntry, "kind" | "id" | "status">, held: ReadonlySet<string>): HistoryEntry["status"] {
  return e.kind === "notice" && e.status === "active" && held.has(e.id) ? "dismissed" : e.status;
}

/**
 * The entries shown under a status: listing what is open (a notice's Active), a notice dismissed here and held for its
 * Undo is left out at once, as the Inbox leaves it out, and back with Undo; never shown as Dismissed in a list of the
 * active ones until the list is read again.
 */
export function shownEntries(entries: readonly HistoryEntry[], status: HistoryStatus, held: ReadonlySet<string>): readonly HistoryEntry[] {
  if (status !== "open" || !held.size) return entries;
  return entries.filter((e) => shownStatus(e, held) !== "dismissed");
}
