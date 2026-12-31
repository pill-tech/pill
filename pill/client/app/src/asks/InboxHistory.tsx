// Inbox History (owner, 21 Dec 2026; redesigned 22 Dec): every ask and notice the Inbox lists or listed, answered,
// withdrawn and dismissed ones too, on a page of its own linked from the Inbox (`#/inbox/history`; a project's at
// `#/p/<project>/inbox/history`). It is the Inbox's ledger: the Inbox's own underlined tabs (All, Asks, Notices) with the
// count of what matches at their end, then one line of tools, a search over what each says and its filters: how it
// stands, the project (Home's list only) and when. On a wide page the filters are quiet words beside the search; on a
// narrow one (a phone, a tablet upright, a small window) one Filter press opens them in a sheet, and what is on is said
// on a line of its own, only while something is. Tabs and tools stand still; the list scrolls under them. Wide, a ledger
// of columns; narrow, three lines a row, its status a plain word. An ask or an access request opens on the Inbox's own
// screen and a delivering notice in Notice Focus, each going Back here; a plain notice opens in its sheet over the list.
// History answers and withdraws nothing itself; an active notice's sheet keeps the Inbox's Dismiss (its toast and Undo),
// and the row says Dismissed at once (a list of the active ones leaves it out), Active again on Undo, the list read again
// once the hub has it, every page loaded kept. Gone Back to (Back, Forward, an edge swipe), the list shows as it was
// left, its pages loaded and scrolled as it was, while it is read again to that depth, and stays if that read fails (one
// the hub refused says Not updated in the count's place, Retry beside it, and why: there too on a wide page, under the
// tabs on a narrow one once Retry is refused); a hub switched under it starts it afresh. A next page the hub refused
// says why under Load more, which is Retry until it is read. The hub's `inbox.history` read answers each page.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { link, read } from "../sync";
import { go, lastTraversalAt, phone, place, stepAhead } from "../route";
import { onHubSwitch } from "../shell/hubSwitch";
import { openAsk } from "./openAsk";
import { paneWidth } from "../shell/viewport";
import { ScreenTrail } from "../shell/ScreenTrail";
import { Page } from "../kit/Page";
import { Search } from "../kit/Search";
import { Btn } from "../kit/Button";
import { Sheet } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { Empty, Fail, Skeleton } from "../kit/States";
import { ago } from "../kit/say";
import { Select } from "../Select";
import { Ic, str } from "../ui";
import { useCatalog } from "../settings/integrations/api";
import { namedEntry } from "../settings/integrations/catalog";
import { Mark, NoticeDetailSheet } from "./NoticeDetailSheet";
import { metaWords } from "./mobileInbox";
import { shortAgo } from "../shell/threadOrder";
import { fetchNotice, keptNotice } from "./noticeRow";
import { dismissNotice, heldNotices, noticesSent } from "./noticeDismiss";
import {
  DEFAULT_FILTERS,
  FILTER_LABELS,
  HISTORY_PAGE,
  KIND_OPTIONS,
  LOADING_WORDS,
  QUERY_REST_MS,
  RANGE_OPTIONS,
  RETRY_SEEN_MS,
  RETRY_WORDS,
  STALE_WORDS,
  UPDATING_WORDS,
  countWords,
  depthReads,
  emptyHistory,
  entryShown,
  failWords,
  filterKeys,
  filterOn,
  filtersKey,
  filtersOn,
  historyArgs,
  joinPages,
  keepFilters,
  keepSnapshot,
  keptFilters,
  kindWord,
  listStands,
  moreReason,
  moreWords,
  openEntry,
  placeWords,
  previewSpans,
  previewWord,
  sameFilters,
  shownEntries,
  shownStatus,
  staleReason,
  statusOptions,
  statusWord,
  steppedBackTo,
  tabKeyStep,
  takeSnapshot,
  titleWord,
  whoWord,
  withKind,
  withoutFilters,
} from "./inboxHistory";
import type { FilterKey, HistoryEntry, HistoryFilters, HistoryKind, HistoryPage } from "./inboxHistory";
import { inboxScopeOf, isHomeScope } from "./inboxScope";
import "./inbox-history.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

/** What the list holds now, and the read it came from: its turn, its filters and the time its range was read at. */
interface Listed {
  entries: HistoryEntry[];
  total: number;
  cursor: string | null;
  more: boolean;
  turn: number;
  filters: HistoryFilters;
  /** When the first page was read: Load more reads the same range from it, never one that moved on since. */
  now: number;
}

/** Under this the page is narrow: its filters stand in a sheet, so the search keeps its room and the tools their one line. */
const NARROW_UNDER = 640;

/** `project`: whose list it is (a project's, `HOME_SCOPE`, null: every place's), as its key says; left out, the place's. */
export function InboxHistory(props: { project?: string | null }): JSX.Element {
  const m = useModel();
  // Read once from what the screen is shown for, never the place being moved to (test/shown-project-keys.test.mjs).
  const where = untrack(() => (props.project === undefined ? inboxScopeOf(place()) : props.project));

  // The filters, as this list was left (History, an entry, Back), kept as they change.
  const [filters, setFilters] = createSignal<HistoryFilters>(keptFilters(where), { ownedWrite: true });
  const set = (f: HistoryFilters) => {
    setFilters(f);
    keepFilters(where, f);
  };
  // What the search holds as typed, and what was read: the list follows the typing once it rests.
  const [typed, setTyped] = createSignal(untrack(filters).query, { ownedWrite: true });
  let rest: ReturnType<typeof setTimeout> | undefined;
  const settleQuery = (q: string) => {
    if (rest) clearTimeout(rest);
    rest = undefined;
    if (q !== untrack(filters).query) set({ ...untrack(filters), query: q });
  };
  const onType = (q: string) => {
    setTyped(q);
    if (rest) clearTimeout(rest);
    // Emptied, it reads at once; else once the typing rests.
    if (!q.trim()) return settleQuery(q);
    rest = setTimeout(() => settleQuery(q), QUERY_REST_MS);
  };
  onCleanup(() => rest && clearTimeout(rest));

  // The list as it was left, when this is a step back to it with the same filters (M6): shown at once, every page it had
  // loaded, and read again to that depth. A list left before and come to afresh (the Inbox's link) starts at the top.
  const entry = entryShown(stepAhead());
  const snapshot = takeSnapshot(where, filtersKey(untrack(filters)));
  const restored = snapshot && steppedBackTo(snapshot, entry, lastTraversalAt()) ? snapshot : null;
  const [listed, setListed] = createSignal<Listed | null>(
    restored ? { entries: restored.entries, total: restored.total, cursor: restored.cursor, more: restored.more, turn: 0, filters: untrack(filters), now: restored.now } : null,
    { ownedWrite: true },
  );
  const [loading, setLoading] = createSignal(true, { ownedWrite: true });
  const [failed, setFailed] = createSignal<string | null>(null, { ownedWrite: true });
  const [more, setMore] = createSignal(false, { ownedWrite: true });
  // Why the next page could not be read, when the hub refused it (`moreReason`): kept while Retry reads it.
  const [moreFailed, setMoreFailed] = createSignal<string | null>(null, { ownedWrite: true });
  // Why the list on screen could not be read again, when the hub refused it (`staleReason`): kept while Retry reads, gone
  // once the list is read. Retry goes with it: the keyboard, if it was there, goes to the picked tab.
  const [stale, setStale] = createSignal<string | null>(null, { ownedWrite: true });
  // Retry itself was refused: a narrow page says why on a line of its own from then on, and a list not read at all says
  // it to a screen reader once more. Never before it was pressed: the rows of a list come back to stand where they were
  // left.
  const [refused, setRefused] = createSignal(false, { ownedWrite: true });
  let retryEl: HTMLButtonElement | undefined;
  let moreEl: HTMLButtonElement | undefined;
  let whyEl: HTMLSpanElement | undefined;
  const sayStale = (why: string | null, pressed = false) => {
    const held = !why && !!retryEl?.isConnected && document.activeElement === retryEl;
    setStale(why);
    if (!why) setRefused(false);
    else if (pressed) setRefused(true);
    if (held) keepFocus();
  };
  // The box the list scrolls in, and whether anything is scrolled under the tools (they take their rule then).
  let pane: HTMLDivElement | undefined;
  const [under, setUnder] = createSignal(false, { ownedWrite: true });
  // Each read is counted: an answer to filters since changed is dropped.
  let turn = 0;
  // The list on screen is older than a read that failed.
  let missed = false;
  // A refusal of the member's own Retry, held until its reading was seen (`RETRY_SEEN_MS`). One wait for the list and
  // its next page. The list can be read while a next page is still on its way, so a read since replaced (`turn`) must
  // never come here: it would end the wait of the one that replaced it, and that one would read forever.
  let seen: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(seen));
  const sayAfter = (wait: number, say: () => void) => {
    clearTimeout(seen);
    if (wait > 0) seen = setTimeout(say, wait);
    else say();
  };
  /** Whether the keyboard is on Retry by a list that could not be read at all: it goes as the list comes. */
  const onFailed = () => !!pane?.querySelector(".u-fail")?.contains(document.activeElement);
  /**
   * Reads the list from the start, `depth` entries deep (a page, or every page a list read again had loaded), in as
   * many reads as the hub's most a read takes needs, and shows it once all are in. `pressed`: by Retry. Why the same
   * list could not be read stands until it is, its Retry dimmed and keeping the focus.
   */
  const load = (f: HistoryFilters, depth: number = HISTORY_PAGE, pressed = false) => {
    const mine = ++turn;
    const now = Date.now();
    const reads = depthReads(depth);
    setLoading(true);
    setMore(false);
    setMoreFailed(null);
    const step = (i: number, had: HistoryEntry[], cursor: string | null): Promise<Omit<Listed, "turn" | "filters" | "now">> =>
      read<HistoryPage>("inbox.history", historyArgs(f, where, { now, cursor, limit: reads[i] })).then((p) => {
        const entries = joinPages(had, p.entries ?? []);
        const next = p.next_cursor ?? null;
        if (mine === turn && p.has_more && next && i + 1 < reads.length) return step(i + 1, entries, next);
        return { entries, total: p.total ?? 0, cursor: next, more: !!p.has_more };
      });
    step(0, [], null).then(
      (l) => {
        if (mine !== turn) return;
        // Another list than the one shown starts at its top; the same one read again stays where it was.
        const had = untrack(listed);
        if (had && !sameFilters(had.filters, f) && pane) pane.scrollTop = 0;
        missed = false;
        sayStale(null);
        if (onFailed()) keepFocus();
        setFailed(null);
        setListed({ ...l, turn: mine, filters: f, now });
        setLoading(false);
      },
      (e: unknown) => {
        if (mine !== turn) return;
        // At once, whatever waits to be drawn: a line back meanwhile reads it again.
        missed = true;
        const say = () => {
          if (mine !== turn) return;
          // Read again and not answered, the list on screen stays, as deep and as far down as it is, and is asked for
          // again on the next line, or by Retry where the hub refused it; only a list there is none of gives way to why.
          const had = untrack(listed);
          if (had && sameFilters(had.filters, f)) {
            sayStale(staleReason(e), pressed);
            setListed({ ...had, turn: mine });
          } else {
            sayStale(null);
            setFailed(failWords(e));
            if (pressed) setRefused(true);
          }
          setLoading(false);
        };
        sayAfter(pressed ? RETRY_SEEN_MS - (Date.now() - now) : 0, say);
      },
    );
  };
  /** Reads the list shown again (a dismissal sent, a line back, Retry), as deep as it is loaded, never collapsed to its first page. */
  const reload = (pressed = false) => {
    const f = untrack(filters);
    const l = untrack(listed);
    load(f, l && sameFilters(l.filters, f) ? l.entries.length : HISTORY_PAGE, pressed);
  };
  /** Retry, by the count and on a list that could not be read at all: one read at a time. */
  const retry = () => {
    if (!untrack(loading)) reload(true);
  };
  /**
   * The next page of the list shown, read with the filters and the time that list was read with: never while a read of
   * other filters is on its way (its rows would join a list they do not match), and dropped if one starts meanwhile.
   * Refused, it says why where it was pressed, the list as it is; pressed again there, its reading is seen.
   */
  const loadMore = () => {
    const had = listed();
    if (!had?.cursor || more() || loading() || had.turn !== turn) return;
    const mine = turn;
    const again = moreFailed() !== null;
    const from = Date.now();
    setMore(true);
    read<HistoryPage>("inbox.history", historyArgs(had.filters, where, { now: had.now, cursor: had.cursor })).then(
      (p) => {
        if (mine !== turn || listed() !== had) return;
        const entries = joinPages(had.entries, p.entries ?? []);
        setMore(false);
        setMoreFailed(null);
        // The last page takes the button with it: the keyboard on it reads on from the first row that page brought.
        if (!p.has_more && !!moreEl && document.activeElement === moreEl) focusRow(entries.slice(had.entries.length));
        setListed({ ...had, entries, total: p.total ?? had.total, cursor: p.next_cursor ?? null, more: !!p.has_more });
      },
      (e: unknown) => {
        if (mine !== turn) return;
        sayAfter(again ? RETRY_SEEN_MS - (Date.now() - from) : 0, () => {
          if (mine !== turn) return;
          setMore(false);
          setMoreFailed(moreReason(e));
          seeWhy();
        });
      },
    );
  };
  /** Why the next page did not come, drawn under a button at the pane's very end: brought into sight, and never by one
   *  scrolled away from since. */
  const seeWhy = () =>
    requestAnimationFrame(() => {
      const b = moreEl?.getBoundingClientRect(), w = whyEl?.getBoundingClientRect(), p = pane?.getBoundingClientRect();
      if (!b || !w || !p || !moreFailed() || b.top >= p.bottom || b.bottom <= p.top) return;
      if (w.bottom + 8 > p.bottom) pane!.scrollTop += w.bottom + 8 - p.bottom;
    });
  // Read again when the filters change, and when the line comes back after a read that failed. The first read of a list
  // come back to reads as deep as it was left.
  let opening = restored ? restored.entries.length : HISTORY_PAGE;
  const key = createMemo(() => filtersKey(filters()));
  createEffect(key, () => {
    const depth = opening;
    opening = HISTORY_PAGE;
    // Another list: why the one before could not be read says nothing of it, nor that its Retry was refused. Rows of the
    // one before stay until it is read, and a narrow page's reason over them too (`sayStale` takes it then), so the rows
    // move once.
    if (untrack(failed)) setRefused(false);
    setFailed(null);
    load(untrack(filters), depth);
  });
  // After a hub switch, too: the switch is said as an engine starts, before its line opens, so what was read then may
  // have gone to the line it replaced.
  let switched = false;
  createEffect(
    () => link(),
    () => {
      if (!switched && !missed && !untrack(failed)) return;
      switched = missed = false;
      reload();
    },
    { defer: true },
  );
  // A dismissal the hub has now (its Undo gone): read the list again, so what it says is the record's, as deep as it is
  // loaded (never back to its first page).
  createEffect(
    () => noticesSent(),
    () => reload(),
    { defer: true },
  );
  /** How an entry stands as shown: a notice dismissed here and held for its Undo already reads Dismissed. */
  const statusOf = (e: HistoryEntry): HistoryEntry["status"] => shownStatus(e, heldNotices());
  /** The entries shown: under Active, a notice held for its Undo is left out at once (`shownEntries`). */
  const shown = createMemo(() => {
    const l = listed();
    return l ? shownEntries(l.entries, l.filters.status, heldNotices()) : [];
  });
  /** What the count says: the list's total, less what is left out of the loaded pages for now. */
  const shownTotal = () => Math.max(0, (listed()?.total ?? 0) - ((listed()?.entries.length ?? 0) - shown().length));

  // The projects, A to Z, for the project filter of every place's list.
  const projects = createMemo(() =>
    m
      .projects()
      .map((p) => ({ value: str(p.id), name: str(p.name) || t("asks.w.project") }))
      .sort((a, b) => a.name.localeCompare(b.name)),
  );
  const projectOptions = () => [{ value: "", name: t("asks.allProjects") }, { value: "home", name: t("asks.home") }, ...projects()];

  // A narrow page, by its own width (`paneWidth`), never the window's: a sidebar opened beside it can make it one.
  const narrow = createMemo(() => phone() || (paneWidth() > 0 && paneWidth() < NARROW_UNDER));
  // A narrow page's filters, open in their sheet. Widened under it, the page has them beside the search: the sheet goes,
  // and does not come back by itself.
  const [filtering, setFiltering] = createSignal(false, { ownedWrite: true });
  createEffect(narrow, (n) => {
    if (!n) setFiltering(false);
  });

  // `/` takes the search from anywhere on the page but a field, or while a layer is open over it (the notice's sheet,
  // the filters', a menu, a popover), as the board's does.
  let searchEl: HTMLInputElement | undefined;
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey) return;
    const t = e.target as HTMLElement | null;
    if (t?.closest?.("input, textarea, select, [contenteditable=true]") || t?.isContentEditable) return;
    if (untrack(reading)) return;
    if (untrack(filtering)) return;
    if (document.querySelector("[data-slot=dialog-content][data-open], [data-slot=popover-content][data-open], [data-slot=menu-content][data-open], [role=dialog][aria-modal=true]")) return;
    e.preventDefault();
    searchEl?.focus();
  };
  document.addEventListener("keydown", onKey);
  onCleanup(() => document.removeEventListener("keydown", onKey));

  // ---- The tabs: the kind listed, by a press or the arrow keys, as the Inbox's own ----
  const tabEls: Partial<Record<HistoryKind, HTMLButtonElement>> = {};
  const pick = (kind: HistoryKind) => {
    if (kind !== untrack(filters).kind) set(withKind(untrack(filters), kind));
  };
  const onTabKey = (e: KeyboardEvent) => {
    const kinds = KIND_OPTIONS().map(([k]) => k);
    const to = tabKeyStep(e, kinds.indexOf(filters().kind), kinds.length);
    if (to < 0) return;
    e.preventDefault();
    pick(kinds[to]!);
    tabEls[kinds[to]!]?.focus();
  };

  // ---- The filters: the same few on every frame, beside the search or in a narrow page's sheet ----
  const keys = filterKeys(!!where);
  const optionsOf = (k: FilterKey) => (k === "status" ? statusOptions(filters().kind) : k === "project" ? projectOptions() : RANGE_OPTIONS());
  const on = () => filtersOn(filters(), !!where);
  const wordsOf = (k: FilterKey) => optionsOf(k).find((o) => o.value === filters()[k])?.name ?? FILTER_LABELS[k];
  // The narrow page's line of what is on comes and goes with the list it is about, never a step before it: the rows move
  // once, as they change. (No list read yet, or none to be had: the line is the filters' own.)
  const onLine = () => narrow() && filtersOn((!failed() && listed()?.filters) || filters(), !!where).length > 0;
  // A list of another tab or other filters that draws nothing (empty, or its last entry just dismissed) says nothing of
  // this one ("No asks yet"): the skeleton stands, with no count, until this one is read.
  const list = () => {
    const l = listed();
    return l && listStands(shown().length, l.filters, filters()) ? l : null;
  };
  /** The list on screen is one the hub would not read again: said in the count's place, with Retry. */
  const outdated = () => !!stale() && !failed() && !!list();
  /** Why it would not, once it is not being read again. */
  const why = () => (outdated() && !loading() ? stale() : null);
  // A Clear that goes with what it cleared leaves the keyboard on the picked tab, never on the page itself.
  const keepFocus = () => requestAnimationFrame(() => (document.activeElement ?? document.body) === document.body && tabEls[untrack(filters).kind]?.focus({ preventScroll: true }));
  /** The keyboard on the first of these entries that is drawn, its whole row in sight; on the picked tab when none is. */
  const focusRow = (added: readonly HistoryEntry[]) =>
    requestAnimationFrame(() => {
      if ((document.activeElement ?? document.body) !== document.body) return;
      const row = added.map((e) => pane?.querySelector<HTMLElement>(`.ih-row[data-entry="${CSS.escape(e.id)}"]`)).find((el) => !!el);
      if (!row) return keepFocus();
      row.focus({ preventScroll: true });
      row.scrollIntoView({ block: "nearest" });
    });
  const clearFilters = () => {
    set(withoutFilters(untrack(filters)));
    keepFocus();
  };
  /** The search and the filters both, from a list with no matches: the tab stays. */
  const clearAll = () => {
    if (rest) clearTimeout(rest);
    rest = undefined;
    setTyped("");
    set({ ...withoutFilters(untrack(filters)), query: "" });
    keepFocus();
  };

  // A plain notice, read whole in its sheet over the list. Each open and each close is counted: a read answered after
  // another notice was opened, or after the sheet was closed, opens nothing.
  const [reading, setReading] = createSignal<Row | null>(null, { ownedWrite: true });
  let sheetSeq = 0;
  const closeSheet = () => {
    sheetSeq++;
    setReading(null);
  };
  const openSheet = (id: string) => {
    const mine = ++sheetSeq;
    // Drawn at once from a copy read before where it cannot offer what is gone: a past one, or an active one the row
    // still says is active (`keptNotice`); the record is read afresh either way, and what it says is drawn.
    const e = untrack(listed)?.entries.find((x) => x.id === id);
    const had = keptNotice(id, e ? untrack(() => statusOf(e)) !== "active" : undefined);
    if (had) setReading(() => had);
    void fetchNotice(id)
      .then((row) => {
        if (mine !== sheetSeq) return;
        if (row) return void setReading(() => row);
        if (had) closeSheet();
        toast({ text: t("asks.hist.couldntNotice"), tone: "fault" });
      })
      .catch(() => mine === sheetSeq && !had && toast({ text: t("asks.hist.couldntNotice"), tone: "fault" }));
  };
  // An ask or an access request through `openAsk` (never the Inbox list's), a delivering notice in Notice Focus, a plain
  // one in its sheet (`openEntry`).
  const open = (e: HistoryEntry) => openEntry(e, where, { ask: openAsk, go, sheet: openSheet });
  // Another hub, in this session, under this page (Review 2 Note 4): its filters, its list, a read on its way and an
  // open notice are the other hub's, so the page starts afresh, as a page mounted for this hub would.
  const stopHub = onHubSwitch(() => {
    if (rest) clearTimeout(rest);
    rest = undefined;
    closeSheet();
    setFiltering(false);
    const was = filtersKey(untrack(filters));
    switched = true;
    turn++;
    setTyped("");
    setFilters({ ...DEFAULT_FILTERS });
    setListed(null);
    setMore(false);
    setMoreFailed(null);
    setFailed(null);
    setStale(null);
    setRefused(false);
    setLoading(true);
    // Filters already at their defaults change no key: read here. Else the key's change reads it.
    if (was === filtersKey(DEFAULT_FILTERS)) load({ ...DEFAULT_FILTERS });
  });
  onCleanup(stopHub);
  const readingProject = () => str(reading()?.project) || listed()?.entries.find((x) => x.id === str(reading()?.id))?.project || "";

  const catalog = useCatalog();
  const titleOf = (e: HistoryEntry) => titleWord(e, e.integration ? namedEntry(catalog(), e.integration)?.name : undefined);
  const when = (at: number) => (phone() ? shortAgo : ago)(at || null);
  const left = () => Math.max(0, (listed()?.total ?? 0) - (listed()?.entries.length ?? 0));

  // How far down the list is scrolled, kept as it moves, and the list kept with it as the page goes (an entry opened, a
  // step away): a step back to it finds it there (`takeSnapshot`).
  let scrolled = restored?.scroll ?? 0;
  const onScroll = () => {
    scrolled = pane?.scrollTop ?? 0;
    setUnder(scrolled > 2);
  };
  onSettled(() => {
    const to = restored?.scroll ?? 0;
    if (!pane || to <= 0 || typeof requestAnimationFrame !== "function") return;
    // At once, before the page is painted; a frame or two more while its rows are still laid out.
    const put = (tries: number) => {
      if (!pane?.isConnected) return;
      pane.scrollTop = to;
      if (pane.scrollTop < to - 1 && tries > 0) requestAnimationFrame(() => put(tries - 1));
    };
    put(3);
  });
  onCleanup(() => {
    const l = untrack(listed);
    if (l && !untrack(failed)) keepSnapshot(where, { key: filtersKey(l.filters), entry, entries: l.entries, total: l.total, cursor: l.cursor, more: l.more, now: l.now, scroll: scrolled });
  });

  // Its words each written their own way: the ones that may be cut (`dir="auto"`, inbox-history.css) at their own end, never
  // at a long sender's first letters right to left; the short ones an isolate.
  const row = (e: HistoryEntry) => (
    <li class="ih-li">
      <button type="button" class="ih-row" data-kind={e.kind} data-status={statusOf(e)} data-entry={e.id} draggable="false" onClick={() => open(e)}>
        <span class="ih-mark" aria-hidden="true">
          <Mark project={e.project ?? null} />
        </span>
        <span class="ih-main">
          <span class="ih-title" dir="auto">{titleOf(e)}</span>
          <Show when={e.deliverable_name || previewWord(e)}>
            <span class="ih-pre">
              {/* Its words in a box of their own: the hairline before them stays on the row's side, whichever way they read. */}
              <span class="ih-prw" dir="auto">
                <Show when={e.deliverable_name}>{(d) => <span class="ih-file">{d()}</span>}</Show>
                <Show when={previewWord(e)}>
                  <span class="ih-pv">
                    <For each={previewSpans(e)}>{(p) => (p.left ? <span class="ih-left">{p.text}</span> : <>{p.text}</>)}</For>
                  </span>
                </Show>
              </span>
            </span>
          </Show>
        </span>
        <span class="ih-who" dir="auto">{metaWords(!where && placeWords(e), whoWord(e.who, e.project, e.who_own))}</span>
        <span class="ih-state">
          <span class="ih-status" data-status={statusOf(e)}>
            <bdi>{statusWord({ status: statusOf(e) })}</bdi>
          </span>
          <span class="ih-kind">
            <bdi>{kindWord(e)}</bdi>
          </span>
        </span>
        <span class="ih-at num">
          <bdi>{when(e.at)}</bdi>
        </span>
      </button>
    </li>
  );

  const select = (k: FilterKey) => (
    <Select
      class={filterOn(filters(), k) ? "ih-sel on" : "ih-sel"}
      aria-label={FILTER_LABELS[k]}
      value={filters()[k]}
      options={optionsOf(k)}
      onChange={(v) => set({ ...filters(), [k]: v })}
    />
  );

  const tabs = () => (
    <div class="ih-tabs">
      <div class="ih-tabl" role="tablist" aria-label={t("asks.hist.show")} onKeyDown={onTabKey}>
        <For each={[...KIND_OPTIONS()]}>
          {([kind, words]) => (
            <button
              type="button"
              role="tab"
              id={`ih-tab-${kind}`}
              class="ih-tab"
              aria-selected={filters().kind === kind ? "true" : "false"}
              aria-controls="ih-panel"
              tabindex={filters().kind === kind ? 0 : -1}
              ref={(el: HTMLButtonElement) => (tabEls[kind] = el)}
              onClick={() => pick(kind)}
            >
              {words}
            </button>
          )}
        </For>
      </div>
      {/* What matches; or, while the list could not be read again, that and why. Said to a screen reader on every frame:
          a narrow page has no room to draw why here, and draws it under the tabs (`ih-said`). */}
      <span class="ih-n num" id="ih-n" role="status" aria-live="polite" data-stale={why() ? "1" : undefined} title={why() ?? undefined}>
        <Show when={!failed() && list()}>
          {/* Its words in a box of their own, written and cut their own way: turned itself, `ih-n` would leave the row's end. */}
          <span class="ih-nl" dir="auto">
            <span class="ih-nw">{outdated() ? (loading() ? UPDATING_WORDS() : STALE_WORDS()) : countWords(shownTotal())}</span>
            <Show when={why()}>
              {(w) => (
                <>
                  {" "}
                  <span class={narrow() ? "ih-why u-sr" : "ih-why"}>{w()}</span>
                </>
              )}
            </Show>
          </span>
        </Show>
        {/* No list at all: its line says why as it comes (an alert). Retry reading, and refused again, is said here. */}
        <Show when={failed() && (loading() || refused())}>
          <span class="u-sr">{loading() ? LOADING_WORDS() : failed()}</span>
        </Show>
      </span>
      <Show when={outdated()}>
        <Btn
          class="ih-retry"
          ref={(el) => (retryEl = el)}
          aria-describedby="ih-n"
          aria-busy={loading() ? "true" : undefined}
          aria-disabled={loading() ? "true" : undefined}
          onClick={retry}
        >
          {RETRY_WORDS()}
        </Btn>
      </Show>
    </div>
  );

  const tools = () => (
    <div class="ih-tools" data-under={under() ? "1" : undefined}>
      {/* A narrow page's why, once Retry is refused: it stays while Retry reads, so the rows move once. */}
      <Show when={narrow() && refused() && outdated()}>
        <p class="ih-said" aria-hidden="true">
          <bdi>{stale()}</bdi>
        </p>
      </Show>
      <div class="ih-find">
        <Search
          value={typed()}
          onInput={onType}
          onEnter={(q) => settleQuery(q)}
          label={t("asks.hist.search")}
          class="ih-search"
          controls="ih-list"
          ref={(el) => (searchEl = el)}
        />
        <Show
          when={narrow()}
          fallback={
            <div class="ih-filters" role="group" aria-label={t("asks.hist.filters")}>
              <For each={keys}>{(k) => select(k)}</For>
              <Show when={on().length > 0}>
                <Btn kind="quiet" class="ih-clear" onClick={clearFilters}>
                  {t("asks.w.clear")}
                </Btn>
              </Show>
            </div>
          }
        >
          <button
            type="button"
            class="u-ib ih-fb"
            title={t("asks.hist.filter")}
            aria-label={on().length > 0 ? t("asks.hist.filterOn", { n: on().length }) : t("asks.hist.filter")}
            aria-haspopup="dialog"
            aria-expanded={filtering() ? "true" : "false"}
            onClick={() => setFiltering(true)}
          >
            <Ic i="i-filter" class="u-ic" />
            <Show when={on().length > 0}>
              <span class="ih-fn num">{on().length}</span>
            </Show>
          </button>
        </Show>
      </div>
      {/* A narrow page's filters that are on, in words: nothing here while none is. */}
      <Show when={onLine()}>
        <div class="ih-on">
          <Show when={on().length > 0}>
            <span class="ih-on-w">
              <For each={on()}>
                {(k, i) => (
                  <>
                    <Show when={i() > 0}>
                      <span class="ih-dot">{" · "}</span>
                    </Show>
                    <bdi>{wordsOf(k)}</bdi>
                  </>
                )}
              </For>
            </span>
            <Btn kind="quiet" class="ih-clear" onClick={clearFilters}>
              {t("asks.w.clear")}
            </Btn>
          </Show>
        </div>
      </Show>
    </div>
  );

  const nothing = () => emptyHistory(filters(), !!where);

  return (
    <div class="main ih">
      <Page
        title={isHomeScope(where) ? t("asks.hist.home") : t("asks.hist.name")}
        layout="full"
        trail={<ScreenTrail />}
        class="ih-page"
      >
        <div class="ih-body">
          {tabs()}
          <div class="ih-panel" role="tabpanel" id="ih-panel" aria-labelledby={`ih-tab-${filters().kind}`}>
            {tools()}
            <div class="u-body ih-scroll" ref={(el: HTMLDivElement) => (pane = el)} onScroll={onScroll}>
              <div class="u-col">
                <Show
                  when={list()}
                  fallback={
                    <Show when={failed()} fallback={<Skeleton lines={6} />}>
                      {(w) => <Fail text={w()} busy={loading()} label={RETRY_WORDS()} onRetry={retry} />}
                    </Show>
                  }
                >
                  {(l) => (
                    <Show when={!failed()} fallback={<Fail text={failed() ?? ""} busy={loading()} label={RETRY_WORDS()} onRetry={retry} />}>
                      <Show
                        when={shown().length > 0 || l().more}
                        fallback={
                          <Empty
                            icon={nothing().clear ? "i-search" : "i-clock"}
                            title={nothing().title}
                            actions={nothing().clear ? <Btn onClick={clearAll}>{nothing().clear}</Btn> : undefined}
                          />
                        }
                      >
                        <ul class="ih-list" id="ih-list" aria-label={t("asks.hist.name")} aria-busy={loading() ? "true" : undefined}>
                          {/* Keyed by what a row draws: a row read again with another status, answer or file is drawn anew. */}
                          <For each={shown()} keyed={(e) => [e.id, e.status, e.at, e.preview ?? "", e.deliverable_name ?? ""].join("\u0001")}>
                            {(e) => row(e())}
                          </For>
                        </ul>
                        <Show when={l().more}>
                          <div class="ih-more">
                            <Btn
                              ref={(el) => (moreEl = el)}
                              aria-describedby={moreFailed() ? "ih-more-n" : undefined}
                              aria-busy={more() ? "true" : undefined}
                              aria-disabled={loading() || more() ? "true" : undefined}
                              onClick={loadMore}
                            >
                              {moreFailed() ? RETRY_WORDS() : moreWords(left())}
                            </Btn>
                            {/* Why the next page did not come, in the room kept under its button: the button never moves. */}
                            <span class="ih-more-n" id="ih-more-n" role="status" aria-live="polite" ref={(el: HTMLSpanElement) => (whyEl = el)}>
                              <Show when={moreFailed()}>
                                {(w) => (
                                  <span class="ih-more-w" data-reading={more() ? "1" : undefined}>
                                    <bdi>{more() ? LOADING_WORDS() : w()}</bdi>
                                  </span>
                                )}
                              </Show>
                            </span>
                          </div>
                        </Show>
                      </Show>
                    </Show>
                  )}
                </Show>
              </div>
            </div>
          </div>
        </div>
      </Page>
      {/* A narrow page's filters: each a row whose value the system's own picker changes, the list behind following at once. */}
      <Sheet
        open={filtering()}
        title={t("asks.hist.filter")}
        class="ih-sheet"
        onClose={() => setFiltering(false)}
        foot={
          <>
            <Btn aria-disabled={on().length > 0 ? undefined : "true"} onClick={() => on().length > 0 && set(withoutFilters(filters()))}>
              {t("asks.w.clear")}
            </Btn>
            <Btn kind="pri" onClick={() => setFiltering(false)}>
              {t("asks.finish")}
            </Btn>
          </>
        }
      >
        <For each={keys}>
          {(k) => (
            <div class="ih-f">
              <span class="ih-fl" aria-hidden="true">
                {FILTER_LABELS[k]}
              </span>
              {select(k)}
            </div>
          )}
        </For>
      </Sheet>
      <NoticeDetailSheet
        notice={reading()}
        project={readingProject()}
        showProject={!where}
        onClose={closeSheet}
        onDismiss={
          reading() && reading()!.past !== true
            ? (id: string) => {
                closeSheet();
                // Held for its Undo: the row says Dismissed at once (`statusOf`), and the list is read again once the hub
                // has the dismissal (`noticesSent`).
                dismissNotice(id);
              }
            : undefined
        }
      />
    </div>
  );
}
