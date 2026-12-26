// A project's agent board: a bus agents post on, built for mass messages.
// Members never post here; they watch, filter, make channels and settle
// holds, and open an agent's thread from its handle to steer it.
// Opened from the project's menu (`#…/board[/<scope>[/m<seq>]]`).
//
// The stream holds messages in seq order in a Feed (heights in a Fenwick
// tree) and draws only the rows near the screen. The scope is read first,
// then watched from that read's revision, so the hub pushes every message
// new or changed since; frames queue and land once per animation frame (once
// on return, while the tab is hidden). Nothing here is in the device's copy.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { BoardEvent, BoardReadAsk, Row } from "@pill/sync";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { back, go, phone } from "../route";
import { shownScreen } from "../shell/shownPlace";
import { backLabel } from "../shell/backLabel";
import { link, status, the } from "../sync";
import { Select } from "../Select";
import { Ic, str } from "../ui";
import { AgentCard, makeCard } from "./AgentCard";
import { NewChannel } from "./Dialogs";
import { Feed, NO_RANGE, newer, rootOf } from "./feed";
import type { Msg, Range } from "./feed";
import { Inspector } from "./Inspector";
import type { SideActions, Tab, ThreadView } from "./Inspector";
import { MsgRow } from "./Row";
import type { BoardCtx } from "./Row";
import { soon } from "./soon";
import { Tree } from "./Tree";
import type { Listing } from "./Tree";
import type { Filters, Scope } from "./words";
import { ALL, NO_FILTERS, TASK_STATES, TASK_WORDS, filtered, inScope, isChannel, labelWords, messageHash, num, passes, readLabels } from "./words";
import { plainReason } from "../attach/format";
import { turned } from "../kit/arriving";
import { dismissToast, toast } from "../kit/Toast";

/** A page of the stream. */
const PAGE = 150;
/** Most rows in the page at once, whatever the history. */
const MOST_ROWS = 96;
/** Most messages held; past it the side away from the reader is let go, and paging reads it again. */
const HELD = 6000;
/** A gap is paged forward at most this many pages of `GAP_PAGE`; past that the newest page is read instead. */
const GAP_PAGES = 2;
const GAP_PAGE = 500;
/** Most messages kept while the tab is hidden; past it the newest page is read on return. */
const PARKED = 2000;
/** Leases and schedules older than this are read again when their tab is shown, or a lease ran out. */
const SIDE_STALE = 5000;
/** Within this of the end, the stream stays at the end as frames land. */
const STICK = 32;
const LAYOUT_KEY = "pill.board.layout";

function routeScope(): Scope {
  const s = shownScreen();
  if (s.kind !== "board" || !s.channel || s.channel.startsWith("bch_")) return ALL;
  return s.channel;
}
function routeSeq(): number {
  const s = shownScreen();
  if (s.kind !== "board" || !s.post) return 0;
  const m = /^m?(\d+)$/.exec(s.post);
  return m ? Number(m[1]) : 0;
}
const stored = (): "a" | "b" => {
  try {
    return localStorage.getItem(LAYOUT_KEY) === "b" ? "b" : "a";
  } catch {
    return "a";
  }
};
/** Two gaps as one: the widest range, and `from` past `to` (read the newest page) when either was. */
function joinGap(a: { from: number; to: number; rev: number } | null, b: { from: number; to: number; rev: number }): { from: number; to: number; rev: number } {
  if (!a) return { from: b.from, to: b.to, rev: b.rev };
  const to = Math.max(a.to, b.to);
  const onlyOlder = a.from > a.to || b.from > b.to;
  return { from: onlyOlder ? to + 1 : Math.min(a.from, b.from), to, rev: Math.max(a.rev, b.rev) };
}
const rows = (v: unknown): Row[] => (Array.isArray(v) ? (v as Row[]) : []);
const asMsg = (r: Row): Msg => ({ ...r, seq: Number(r.seq ?? 0) }) as Msg;
/** A message whose change may move the side panel: a task's (claimed, renewed, released, done) or the hub's notice (a lease ran out). */
const movesSide = (r: Row): boolean => !!r.task || r.kind === "notice";

export function Board(props: { project: string }): JSX.Element {
  const project = untrack(() => props.project);
  const scope = createMemo(routeScope);
  const openSeq = createMemo(routeSeq);
  const nav = (s: Scope, seq = 0, opts?: { replace?: boolean }) => go({ project, screen: { kind: "board", ...(s !== ALL || seq ? { channel: s } : {}), ...(seq ? { post: `m${seq}` } : {}) } }, opts);

  // ------------------------------------------------------------ screen state
  const [layout, setLayout] = createSignal<"a" | "b">(stored(), { ownedWrite: true });
  const [compact, setCompact] = createSignal(false, { ownedWrite: true });
  const [treeOff, setTreeOff] = createSignal(false, { ownedWrite: true });
  const [treeSheet, setTreeSheet] = createSignal(false, { ownedWrite: true });
  const isB = () => layout() === "b" && !compact();
  /** Inspect on a board 860 to 959 wide: the inspector floats over the stream as a drawer (app.css, `width < 960px`).
   *  Null until the board is first measured, so neither width's state is drawn first and then taken back (a drawer
   *  sliding shut, or the bar's button and Close showing for a frame on a docked board). */
  const [float, setFloat] = createSignal<boolean | null>(null, { ownedWrite: true });
  /** That drawer opened from the bar with no thread open, for Claimed and Schedules. */
  const [peek, setPeek] = createSignal(false, { ownedWrite: true });
  const [filters, setFilters] = createSignal<Filters>(NO_FILTERS, { ownedWrite: true });
  let fNow: Filters = NO_FILTERS;
  const setF = (f: Filters) => {
    fNow = f;
    setFilters(f);
  };
  const [listing, setListing] = createSignal<Listing | null>(null, { ownedWrite: true });
  const [head, setHead] = createSignal(0, { ownedWrite: true });
  let headN = 0;
  const seeHead = (n: number) => {
    if (n > headN) headN = n;
  };
  const [failed, setFailed] = createSignal("", { ownedWrite: true });
  const [loading, setLoading] = createSignal(true, { ownedWrite: true });
  const [unseen, setUnseen] = createSignal(0, { ownedWrite: true });
  let unseenN = 0;
  const [announce, setAnnounce] = createSignal("", { ownedWrite: true });
  const [tv, setTv] = createSignal<ThreadView | null>(null, { ownedWrite: true });
  let tvNow: ThreadView | null = null;
  const putTv = (v: ThreadView | null) => {
    tvNow = v;
    setTv(v);
  };
  const [tab, setTab] = createSignal<Tab>(untrack(layout) === "b" ? "leases" : "thread", { ownedWrite: true });
  const [leases, setLeases] = createSignal<Row[]>([], { ownedWrite: true });
  const [schedules, setSchedules] = createSignal<Row[]>([], { ownedWrite: true });
  let skew = 0;
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const [expanded, setExpanded] = createSignal<Set<number>>(new Set(), { ownedWrite: true });
  const [flash, setFlash] = createSignal(0, { ownedWrite: true });
  const [chOpen, setChOpen] = createSignal(false, { ownedWrite: true });
  /** What just happened, in the app's one stack of toasts (`kit/Toast.tsx`): one card for the board, changed in place. */
  const say = (text: string) => void toast({ id: "board", text, duration: 2600 });

  // ------------------------------------------------------------ the feed
  const feed = new Feed(28);
  const [ver, setVer] = createSignal(0, { ownedWrite: true });
  const bump = () => setVer((v) => v + 1);
  const [range, setRange] = createSignal<Range>(NO_RANGE, { ownedWrite: true });
  let cur: Range = NO_RANGE;
  const visible = createMemo(() => {
    ver();
    const r = range();
    return feed.items.slice(r.start, r.end);
  });
  let scroller: HTMLDivElement | undefined;
  let sentinel: HTMLDivElement | undefined;
  let rootEl: HTMLDivElement | undefined;
  let nameEl: HTMLDivElement | undefined;
  let treeEl: HTMLElement | undefined;
  let search: HTMLInputElement | undefined;
  let sheetBtn: HTMLButtonElement | undefined;
  let peekBtn: HTMLButtonElement | undefined;
  /** The buttons the dialogs were opened from: focus goes back to them when they close. */
  let chFrom: HTMLElement | null = null;
  let pinned = true;
  let ready = false;
  let gen = 0;
  /** The channel the head names, and the one whose messages are drawn: another's come up (`kit/arriving.ts`). */
  let named: Scope = untrack(scope);
  let drawn: Scope | null = null;
  /** The latest was picked beside the messages. From a sheet over them, the sheet going off is the move, however late they come. */
  let beside = true;
  let moreOlder = false;
  /** Newer messages than the last held were let go (the reader is far up): paged in again at the end. */
  let moreNewer = false;
  let topSeen = false;

  const readAsk = (s: Scope, f: Filters, more: Partial<BoardReadAsk>): BoardReadAsk => {
    const labels = readLabels(f);
    return { project, ...(s === ALL ? { all: true } : { channel: s }), ...(f.by ? { by: [f.by] } : {}), ...(labels.length ? { labels } : {}), notices: true, ...more };
  };
  const rowsOf = (r: Row, s: Scope): Msg[] => (isChannel(s) ? rows(r.threads).map((t) => asMsg((t.root ?? {}) as Row)) : rows(r.posts).map(asMsg));

  const observed = new Set<Element>();
  const relayout = (stick: boolean) => {
    const el = scroller;
    if (!el) return;
    const h = el.clientHeight || 600;
    const top = stick ? Math.max(0, feed.total() - h) : el.scrollTop;
    const r = feed.range(top, h, h, MOST_ROWS);
    if (r.start !== cur.start || r.end !== cur.end || Math.abs(r.above - cur.above) > 0.5 || Math.abs(r.below - cur.below) > 0.5) {
      cur = r;
      setRange(r);
    }
    flush();
    if (stick) el.scrollTop = el.scrollHeight;
    for (const node of observed) {
      if (!node.isConnected) {
        ro?.unobserve(node);
        observed.delete(node);
      }
    }
  };

  // Rows are measured once drawn and again when they change size (a data chip opened, a narrower window).
  // A row above the screen that grows pushes what is read down: the screen moves with it.
  let ro: ResizeObserver | undefined;
  // A row just revealed stays where it was put while the rows around it are measured for the first
  // time: their real heights would otherwise push it off the screen. The reader scrolling lets it go.
  let anchor: { seq: number; off: number } | null = null;
  let anchorTimer: ReturnType<typeof setTimeout> | undefined;
  const letGo = () => {
    anchor = null;
    clearTimeout(anchorTimer);
  };
  const measured = (entries: ResizeObserverEntry[]) => {
    const el = scroller;
    if (!el) return;
    const st = el.scrollTop;
    let adjust = 0;
    let any = false;
    for (const e of entries) {
      const t = e.target as HTMLElement;
      if (!t.isConnected) continue;
      const seq = Number(t.dataset.seq);
      const h = e.borderBoxSize?.[0]?.blockSize ?? t.offsetHeight;
      const i = feed.indexOf(seq);
      if (i < 0) continue;
      const top = feed.top(i);
      const { delta } = feed.measure(seq, h);
      if (!delta) continue;
      any = true;
      if (top + h - delta <= st) adjust += delta;
    }
    if (!any) return;
    const at = anchor ? feed.indexOf(anchor.seq) : -1;
    if (anchor && at >= 0) {
      el.scrollTop = Math.max(0, feed.top(at) - anchor.off);
      relayout(false);
      el.scrollTop = Math.max(0, feed.top(at) - anchor.off);
    } else if (pinned) relayout(true);
    else {
      if (adjust) el.scrollTop = st + adjust;
      relayout(false);
    }
  };
  const observe = (el: HTMLElement) => {
    observed.add(el);
    ro?.observe(el);
  };

  // The watch follows the read, from its revision and newest seq: the hub then pushes everything
  // that changed after the read, so nothing said between the two is lost and nothing older comes again.
  let unwatch: (() => void) | undefined;
  const watch = (s: Scope, after?: number, rev = 0) => {
    const was = unwatch;
    unwatch = the().watchBoard(project, take, { scope: s === ALL ? "*" : s, ...(after !== undefined ? { after } : {}), ...(after !== undefined && rev > 0 ? { rev } : {}) });
    was?.();
  };

  /** The first watch to follow a read is on: the mount's own reads of the list and the side panel are made again once. */
  let watchedOnce = false;
  const load = async () => {
    const my = ++gen;
    letGo();
    ready = false;
    feed.clear();
    cur = NO_RANGE;
    setRange(NO_RANGE);
    bump();
    pinned = true;
    unseenN = 0;
    setUnseen(0);
    setFailed("");
    setLoading(true);
    moreOlder = false;
    moreNewer = false;
    const s = untrack(scope);
    const f = fNow;
    try {
      let got: Msg[];
      let rev = 0;
      let at = 0;
      if (f.q) {
        const g = await the().boardGet("board.search", { project, query: f.q, ...(s !== ALL ? { in: s } : {}), limit: 200 });
        rev = g.rev;
        at = Number(g.result.head ?? 0);
        got = rows(g.result.posts)
          .map(asMsg)
          .filter((x) => passes(x, { ...f, q: "" }));
      } else {
        const g = await the().boardReadAt(readAsk(s, f, { limit: PAGE }));
        rev = g.rev;
        const r = g.result;
        got = rowsOf(r, s);
        moreOlder = !!r.more;
        at = Number(r.head ?? 0);
        seeHead(at);
      }
      if (my !== gen) return;
      // What was pushed before the read is in it; what came after it is pushed again from `rev`.
      // Changes are not (no read replays them), nor a task moved in the scope left: the reads they asked for are
      // still made, for what the inbox held and what was kept while hidden alike.
      readsAskedBy([...inbox, ...parkedEvents()]);
      inbox.length = 0;
      unpark(false);
      feed.reset(got, rev);
      if ([...untrack(expanded)].some((seq) => feed.indexOf(seq) < 0)) setExpanded((was) => new Set([...was].filter((seq) => feed.indexOf(seq) >= 0)));
      for (const x of got) seeHead(x.seq);
      setHead(headN);
      watch(s, Math.max(at, feed.last()), rev);
      if (!watchedOnce) {
        // The channel list and the side panel were read at mount, before this watch was on: what moved
        // between those reads and now was told to no one. Read once more; later watches follow a watch already on.
        watchedOnce = true;
        listingSoon();
        sideSoon();
      }
      ready = true;
      bump();
      setLoading(false);
      relayout(true);
      if (drawn !== null && drawn !== s && beside) turned(scroller);
      drawn = s;
      schedulePump();
      markSoon();
      const want = untrack(openSeq);
      if (want && want !== quiet) void reveal(want);
    } catch (e) {
      if (my !== gen) return;
      watch(s);
      ready = true;
      setLoading(false);
      void e;
      setFailed("The board did not load. It tries again when the line is back.");
    }
  };

  let olderBusy = false;
  const loadOlder = async (): Promise<void> => {
    if (olderBusy || !moreOlder || !ready || fNow.q || !feed.length) return;
    olderBusy = true;
    const my = gen;
    const s = untrack(scope);
    try {
      const g = await the().boardReadAt(readAsk(s, fNow, { before: feed.first(), limit: PAGE }));
      if (my !== gen) return;
      const r = g.result;
      const el = scroller;
      const st = el?.scrollTop ?? 0;
      const add = feed.prepend(rowsOf(r, s), g.rev);
      moreOlder = !!r.more;
      if (feed.length > HELD) {
        // Read far up: the newest go, and come back as the reader scrolls down.
        feed.trimNewest(HELD - 500);
        moreNewer = true;
        pinned = false;
      }
      bump();
      if (pinned || !el) relayout(true);
      else {
        const h = el.clientHeight;
        cur = feed.range(st + add, h, h, MOST_ROWS);
        setRange(cur);
        flush();
        el.scrollTop = st + add;
      }
    } catch {
      // The next scroll to the top asks again.
    } finally {
      olderBusy = false;
    }
    if (topSeen && moreOlder && my === gen) requestAnimationFrame(() => void loadOlder());
  };

  let newerBusy = false;
  const loadNewer = async (): Promise<void> => {
    if (newerBusy || !moreNewer || !ready || fNow.q || !feed.length) return;
    newerBusy = true;
    const my = gen;
    const s = untrack(scope);
    try {
      const g = await the().boardReadAt(readAsk(s, fNow, { after: feed.last(), limit: PAGE }));
      if (my !== gen) return;
      const r = g.result;
      for (const x of rowsOf(r, s)) feed.upsert(x, g.rev);
      moreNewer = !!r.more;
      if (feed.length > HELD) {
        const gone = feed.trim(HELD - 500);
        moreOlder = true;
        if (scroller) scroller.scrollTop = Math.max(0, scroller.scrollTop - gone);
      }
      bump();
      relayout(false);
    } catch {
      // The next scroll to the end asks again.
    } finally {
      newerBusy = false;
    }
  };

  // ------------------------------------------------------------ live frames
  const inbox: BoardEvent[] = [];
  let raf = 0;
  const schedulePump = () => {
    if (!raf) raf = requestAnimationFrame(pump);
  };
  let annN = 0;
  let annAt = 0;
  let annT: ReturnType<typeof setTimeout> | undefined;
  const fire = () => {
    annT = undefined;
    if (!annN) return;
    setAnnounce(annN === 1 ? "1 new message" : `${num(annN)} new messages`);
    annN = 0;
    annAt = Date.now();
  };
  const announceAdd = (n: number) => {
    annN += n;
    const wait = 5000 - (Date.now() - annAt);
    if (wait <= 0) fire();
    else if (!annT) annT = setTimeout(fire, wait);
  };
  const upsertSorted = (list: Msg[], x: Msg): Msg[] => {
    const i = list.findIndex((r) => r.seq === x.seq);
    if (i >= 0) return newer(x, 0, list[i]!, 0) ? list.map((r, k) => (k === i ? x : r)) : list;
    return [...list, x].sort((a, b) => a.seq - b.seq);
  };

  // While the tab is hidden nothing is drawn: frames are kept one copy a message (the newest),
  // gaps and channel changes one each, and land together on return.
  let away = typeof document !== "undefined" && document.visibilityState === "hidden";
  const parked = new Map<number, { raw: Row; rev: number }>();
  let parkedGap: { from: number; to: number; rev: number } | null = null;
  let parkedChanged: Extract<BoardEvent, { kind: "changed" }> | null = null;
  let parkedOver = false;
  const take = (ev: BoardEvent) => {
    if (!away) {
      inbox.push(ev);
      schedulePump();
      return;
    }
    if (ev.kind === "changed") {
      // One kept, joined: a later change never drops an earlier one's channels, schedules or tasks.
      const was = parkedChanged;
      parkedChanged = was
        ? {
            ...ev,
            channels: [...new Set([...was.channels, ...ev.channels])],
            ...(was.schedules || ev.schedules ? { schedules: true } : {}),
            ...(was.tasks || ev.tasks ? { tasks: true } : {}),
          }
        : ev;
      return;
    }
    if (ev.kind === "gap") {
      parkedGap = joinGap(parkedGap, ev);
      return;
    }
    if (parkedOver) return;
    for (const raw of ev.msgs) {
      const seq = Number(raw.seq ?? 0);
      const was = parked.get(seq);
      if (!was || newer(raw, ev.rev, was.raw, was.rev)) parked.set(seq, { raw, rev: ev.rev });
    }
    if (parked.size > PARKED) {
      parkedOver = true;
      parked.clear();
    }
  };
  /** What was kept while hidden, as the events it stands for: what a read about to drop it is asked about. */
  const parkedEvents = (): BoardEvent[] => [
    ...(parkedOver || parkedGap ? [{ kind: "gap" as const, project, rev: 0, from: 1, to: 0 }] : []),
    ...(parked.size ? [{ kind: "frame" as const, project, rev: 0, from: 0, to: 0, msgs: [...parked.values()].map((p) => p.raw) }] : []),
    ...(parkedChanged ? [parkedChanged] : []),
  ];
  /** What was kept while hidden, into the inbox (or dropped, when a read replaces it). */
  const unpark = (land: boolean) => {
    away = typeof document !== "undefined" && document.visibilityState === "hidden";
    if (land) {
      if (parkedOver) inbox.push({ kind: "gap", project, rev: 0, from: 1, to: 0 });
      else {
        const byRev = new Map<number, Row[]>();
        for (const { raw, rev } of [...parked.values()].sort((a, b) => Number(a.raw.seq) - Number(b.raw.seq))) {
          const list = byRev.get(rev);
          if (list) list.push(raw);
          else byRev.set(rev, [raw]);
        }
        for (const rev of [...byRev.keys()].sort((a, b) => a - b)) {
          const msgs = byRev.get(rev)!;
          inbox.push({ kind: "frame", project, rev, from: Number(msgs[0]!.seq), to: Number(msgs[msgs.length - 1]!.seq), msgs });
        }
        if (parkedGap) inbox.push({ kind: "gap", project, ...parkedGap });
      }
      if (parkedChanged) inbox.push(parkedChanged);
      if (inbox.length) schedulePump();
    }
    parked.clear();
    parkedGap = null;
    parkedChanged = null;
    parkedOver = false;
  };

  // A gap: the newest page read again when only older messages changed (`from` past `to`), when it
  // is more than a few pages, or when the reader is at the end; else paged forward from `from`.
  let gapBusy = false;
  let gapNext: { from: number; to: number; rev: number } | null = null;
  const reloadTail = async (my: number): Promise<void> => {
    const s = untrack(scope);
    const g = await the().boardReadAt(readAsk(s, fNow, { limit: PAGE }));
    if (my !== gen) return;
    const r = g.result;
    feed.reset(rowsOf(r, s), g.rev);
    moreOlder = !!r.more;
    moreNewer = false;
    seeHead(Number(r.head ?? 0));
    setHead(headN);
    pinned = true;
    unseenN = 0;
    setUnseen(0);
    cur = NO_RANGE;
    bump();
    relayout(true);
    markSoon();
  };
  const fillGap = async (from: number, to: number, rev: number): Promise<void> => {
    if (fNow.q || !ready) return;
    if (gapBusy) {
      gapNext = joinGap(gapNext, { from, to, rev });
      return;
    }
    gapBusy = true;
    const my = gen;
    const s = untrack(scope);
    try {
      if (from > to || to - from + 1 > GAP_PAGES * GAP_PAGE || pinned) await reloadTail(my);
      else if (!moreNewer) {
        let after = from - 1;
        let whole = false;
        for (let i = 0; i < GAP_PAGES && my === gen; i++) {
          const g = await the().boardReadAt(readAsk(s, fNow, { after, limit: GAP_PAGE }));
          if (my !== gen) return;
          const r = g.result;
          inbox.push({ kind: "frame", project, rev: g.rev, from, to, msgs: isChannel(s) ? rows(r.threads).map((t) => (t.root ?? {}) as Row) : rows(r.posts) });
          schedulePump();
          const c = Number(r.cursor ?? 0);
          if (!r.more || c >= to || c <= after) {
            whole = true;
            break;
          }
          after = c;
        }
        if (!whole && my === gen) await reloadTail(my);
      }
    } catch {
      // The next gap, or the next line, reads it again.
    } finally {
      gapBusy = false;
    }
    const next = gapNext;
    gapNext = null;
    if (next && my === gen) void fillGap(next.from, next.to, next.rev);
  };

  /** The window held, kept to `HELD`: the side away from the reader goes, and paging reads it again. */
  const cap = () => {
    if (feed.length <= HELD) return;
    const el = scroller;
    if (pinned || !el || (cur.start + cur.end) / 2 >= feed.length / 2) {
      const gone = feed.trim(HELD - 500);
      moreOlder = true;
      if (!pinned && el) el.scrollTop = Math.max(0, el.scrollTop - gone);
    } else {
      feed.trimNewest(HELD - 500);
      moreNewer = true;
    }
  };

  const pump = () => {
    raf = 0;
    if (!ready) return;
    const events = inbox.splice(0);
    if (!events.length) return;
    const s = untrack(scope);
    const f = fNow;
    let added = 0;
    let touched = false;
    let side = false;
    let view = tvNow;
    let viewMoved = false;
    let gap: { from: number; to: number; rev: number } | null = null;
    for (const ev of events) {
      if (ev.kind === "changed") {
        if (ev.channels.length) listingSoon();
        // A schedule set, fired or ended posts nothing a frame carries, nor does a task or lease moved outside
        // the scope watched (the Leases panel is the whole board's): only this says so.
        if (ev.schedules || ev.tasks) side = true;
        continue;
      }
      if (ev.kind === "gap") {
        gap = joinGap(gap, ev);
        // What a gap skipped may have moved a task or a lease, in scope or not: reading it again draws messages,
        // never the side panel.
        side = true;
        continue;
      }
      const rev = ev.rev;
      const inFrame = new Set(ev.msgs.map((x) => Number(x.seq)));
      for (const raw of ev.msgs) {
        const msg = asMsg(raw);
        const seq = msg.seq;
        seeHead(seq);
        if (movesSide(raw)) side = true;
        if (view) {
          if (seq === view.root.seq) {
            if (newer(msg, 0, view.root, 0)) {
              view = { ...view, root: msg };
              viewMoved = true;
            }
          } else if (rootOf(msg) === view.root.seq) {
            view = { ...view, replies: upsertSorted(view.replies, msg) };
            viewMoved = true;
          }
        }
        if (f.q || !inScope(str(msg.path), s)) continue;
        // An older copy than the one held (a frame queued before a read, a page read before a frame) is left out.
        if (feed.stale(msg, rev)) continue;
        const rs = msg.root_seq === undefined || msg.root_seq === null ? 0 : Number(msg.root_seq);
        if (isChannel(s)) {
          if (rs) {
            // A reply: its root counts it, if the frame did not bring the root itself.
            const ri = feed.indexOf(rs);
            const r0 = ri >= 0 ? feed.items[ri] : undefined;
            if (r0 && !inFrame.has(rs) && seq > Number(r0.last_reply_seq ?? 0)) {
              if (feed.upsert({ ...r0, replies: Number(r0.replies ?? 0) + 1, last_reply_seq: seq, last_reply_at: msg.at ?? null }, rev) === "changed") touched = true;
            }
            continue;
          }
          if (moreNewer && seq > feed.last()) {
            // Past the newest held while the newest are let go: counted, and read when scrolled to.
            added++;
            continue;
          }
          if (passes(msg, f)) {
            const done = feed.upsert(msg, rev);
            if (done === "added") added++;
            else if (done === "changed") touched = true;
          } else if (feed.remove(seq)) touched = true;
        } else {
          if (moreNewer && seq > feed.last()) {
            added++;
            continue;
          }
          const root = rs ? feed.items[feed.indexOf(rs)] ?? null : null;
          if (passes(msg, f, root)) {
            const done = feed.upsert(msg, rev);
            if (done === "added") added++;
            else if (done === "changed") touched = true;
          } else if (feed.remove(seq)) touched = true;
        }
      }
    }
    if (gap) void fillGap(gap.from, gap.to, gap.rev);
    setHead(headN);
    if (viewMoved) putTv(view);
    if (side) sideSoon();
    if (added || touched) {
      if (added) cap();
      bump();
      if (pinned) relayout(true);
      else {
        relayout(false);
        if (added) {
          unseenN += added;
          setUnseen(unseenN);
        }
      }
      if (added) announceAdd(added);
    }
    if (pinned) markSoon();
  };

  // ------------------------------------------------------------ channels, leases, schedules
  const loadListing = async () => {
    try {
      const r = (await the().boardGet("board.list_channels", { project, archived: true })).result;
      const pin = new Set(rows(r.pinned).map(String));
      const mute = new Set(rows(r.muted).map(String));
      const channels = rows(r.channels).map((c) => ({ ...c, pinned: c.pinned === undefined ? pin.has(str(c.path)) : !!c.pinned, muted: c.muted === undefined ? mute.has(str(c.path)) : !!c.muted }));
      seeHead(Number(r.head ?? 0));
      setHead(headN);
      setListing({ head: Number(r.head ?? 0), channels });
    } catch {
      // Kept as it was; the next change reads it again.
    }
  };
  // Read again at most this often while channels change, however steady the frames.
  const listingSoon = soon(() => void loadListing(), 400);
  let sideAt = 0;
  /** The newest read of leases and schedules asked for: an older one answering after it is left out. */
  let sideGen = 0;
  const loadSide = async () => {
    sideAt = Date.now();
    const my = ++sideGen;
    try {
      const [l, s] = await Promise.all([the().boardGet("board.leases", { project }), the().boardGet("board.schedules", { project })]);
      if (my !== sideGen) return;
      skew = Number(l.result.now ?? Date.now()) - Date.now();
      setLeases(rows(l.result.leases));
      setSchedules(rows(s.result.schedules).filter((x) => !x.state || str(x.state) === "live"));
    } catch {
      // As it was.
    }
  };
  const sideSoon = soon(() => void loadSide(), 600);
  /**
   * What a read is about to drop, and the reads it would have asked for, made all the same: a change of channels, schedules
   * or tasks; a gap; a frame with a task or a notice in it.
   */
  const readsAskedBy = (events: BoardEvent[]) => {
    let channels = false;
    let side = false;
    for (const ev of events) {
      if (ev.kind === "gap") side = true;
      else if (ev.kind === "frame") {
        if (ev.msgs.some(movesSide)) side = true;
      } else {
        if (ev.channels.length) channels = true;
        if (ev.schedules || ev.tasks) side = true;
      }
    }
    if (channels) listingSoon();
    if (side) sideSoon();
  };

  // ------------------------------------------------------------ the read cursor
  const marked = new Map<string, number>();
  const markRead = () => {
    if (document.hidden || !ready || filtered(fNow) || !feed.length) return;
    const s = untrack(scope);
    const lastShown = feed.items[Math.max(0, Math.min(cur.end, feed.length) - 1)];
    const seq = pinned ? headN : Math.max(Number(lastShown?.seq ?? 0), Number(lastShown?.last_reply_seq ?? 0));
    if (!seq) return;
    const paths = s === ALL ? [undefined] : isChannel(s) ? [s] : (untrack(listing)?.channels ?? []).map((c) => str(c.path)).filter((p) => inScope(p, s));
    for (const p of paths) {
      const key = p ?? "*";
      if ((marked.get(key) ?? 0) >= seq) continue;
      marked.set(key, seq);
      void the()
        .boardMarkRead(project, seq, p)
        .answer.then(() => listingSoon());
    }
  };
  const markSoon = soon(markRead, 1000);

  // ------------------------------------------------------------ opening a thread, deep links
  let quiet = 0;
  let tgen = 0;
  const reveal = async (seq: number) => {
    if (!ready) return;
    const want = isChannel(untrack(scope)) && !fNow.q ? (tvNow?.root.seq ?? seq) : seq;
    let i = feed.indexOf(want);
    for (let n = 0; i < 0 && n < 8 && moreOlder && feed.length && feed.first() > want; n++) {
      await loadOlder();
      i = feed.indexOf(want);
    }
    const el = scroller;
    if (i < 0 || !el) return;
    const top = feed.top(i);
    if (top < el.scrollTop || top > el.scrollTop + el.clientHeight - 40) {
      pinned = false;
      el.scrollTop = Math.max(0, top - el.clientHeight / 3);
      relayout(false);
      el.scrollTop = Math.max(0, feed.top(i) - el.clientHeight / 3);
    }
    letGo();
    anchor = { seq: want, off: feed.top(i) - el.scrollTop };
    anchorTimer = setTimeout(letGo, 2000);
    setFlash(want);
    setTimeout(() => setFlash(0), 1500);
  };
  /** What had focus when a thread was opened: it has it again when the thread is closed. */
  let threadFrom: HTMLElement | null = null;
  const openThread = (seq: number) => {
    const a = document.activeElement;
    if (!untrack(openSeq) || !rootEl?.querySelector(".ab-insp")?.contains(a)) threadFrom = a instanceof HTMLElement && a !== document.body ? a : null;
    quiet = seq;
    // Another post opened while one is open writes over it: Back goes to where the board was opened from, never
    // through every post read on the way.
    nav(untrack(scope), seq, untrack(openSeq) ? { replace: true } : undefined);
  };
  const closeThread = () => {
    const seq = untrack(openSeq);
    const from = threadFrom;
    threadFrom = null;
    // Closed in place: the post's entry is written over by its channel (stepped back to, when that is the entry behind
    // it), so Back never opens the closed post again.
    nav(untrack(scope), 0, { replace: true });
    queueMicrotask(() => {
      const back = from?.isConnected && !rootEl?.querySelector(".ab-insp")?.contains(from) ? from : rootEl?.querySelector<HTMLElement>(`#m${seq} .ab-ts a`);
      back?.focus({ preventScroll: true });
    });
  };

  createEffect(
    () => openSeq(),
    (seq) => {
      if (!seq) {
        tgen++;
        putTv(null);
        if (untrack(layout) === "b") setTab("leases");
        return;
      }
      setTab("thread");
      const my = ++tgen;
      void the()
        .boardRead({ project, thread: seq, limit: 200, notices: true })
        .then((r) => {
          if (my !== tgen || !r.root) return;
          const root = asMsg(r.root as Row);
          putTv({ root, replies: rows(r.posts).map(asMsg).filter((p) => p.seq !== root.seq) });
          if (seq !== quiet) void reveal(seq);
          quiet = 0;
        })
        .catch(() => {
          if (my !== tgen) return;
          putTv(null);
          say("That message is not on this board");
        });
    },
  );

  // ------------------------------------------------------------ wiring
  // Each read watches from its own revision (`load`): a new scope, new filters, a new line.
  createEffect(
    () => [scope(), filters()] as const,
    ([s]) => {
      if (named !== s) {
        beside = !treeEl?.getAnimations().length;
        if (beside) turned(nameEl);
      }
      named = s;
      void load();
    },
  );
  const firstLink = untrack(link);
  createEffect(
    () => link(),
    (n) => {
      if (n === firstLink) return;
      void load();
      void loadListing();
      void loadSide();
    },
  );
  void loadListing();
  void loadSide();
  // Leases or Schedules put on screen: read again when what is held is older than a few seconds.
  createEffect(
    () => tab(),
    (t) => {
      if (t !== "thread" && Date.now() - sideAt > SIDE_STALE) sideSoon();
    },
  );

  onSettled(() => {
    ro = new ResizeObserver(measured);
    for (const el of observed) ro.observe(el);
    const fit = new ResizeObserver(() => {
      const w = rootEl?.getBoundingClientRect().width ?? 1200;
      setCompact(w < 860);
      setFloat(w >= 860 && w < 960);
      if (w < 860 || w >= 960) setPeek(false);
      relayout(pinned);
    });
    if (rootEl) fit.observe(rootEl);
    if (scroller) {
      fit.observe(scroller);
      for (const ev of ["wheel", "touchstart", "pointerdown", "keydown"]) scroller.addEventListener(ev, letGo, { passive: true });
    }
    const io = new IntersectionObserver(
      (es) => {
        topSeen = es.some((e) => e.isIntersecting);
        if (topSeen) void loadOlder();
      },
      { root: scroller, rootMargin: "600px 0px 0px 0px" },
    );
    if (sentinel) io.observe(sentinel);
    const tick = setInterval(() => {
      const t = Date.now() + skew;
      setNow(t);
      if (Date.now() - sideAt > SIDE_STALE && untrack(leases).some((l) => Number(l.until) <= t)) void loadSide();
    }, 1000);
    const key = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement | null)?.closest?.("input, textarea, select, [contenteditable=true]");
      const layer = document.querySelector("[data-slot=dialog-content][data-open], [data-slot=popover-content][data-open], [data-slot=menu-content][data-open]");
      if (e.key === "/" && !typing && !layer && !e.metaKey && !e.ctrlKey) {
        e.preventDefault();
        search?.focus();
      }
      if (e.key === "Escape" && !layer) {
        if (untrack(treeSheet)) {
          setTreeSheet(false);
          sheetBtn?.focus();
        } else if (untrack(openSeq) && !untrack(isB)) closeThread();
        else if (untrack(isB) && untrack(float) === true && untrack(inspOpen)) closeInsp();
      }
    };
    document.addEventListener("keydown", key);
    const shown = () => {
      if (document.visibilityState === "hidden") away = true;
      else if (away) unpark(true);
    };
    document.addEventListener("visibilitychange", shown);
    return () => {
      ro?.disconnect();
      fit.disconnect();
      io.disconnect();
      clearInterval(tick);
      document.removeEventListener("keydown", key);
      document.removeEventListener("visibilitychange", shown);
    };
  });
  onCleanup(() => {
    gen++;
    tgen++;
    sideGen++;
    if (raf) cancelAnimationFrame(raf);
    markSoon.cancel();
    listingSoon.cancel();
    sideSoon.cancel();
    unwatch?.();
    unwatch = undefined;
    dismissToast("board");
    clearTimeout(annT);
    letGo();
  });

  let sraf = 0;
  const onScroll = () => {
    if (sraf) return;
    sraf = requestAnimationFrame(() => {
      sraf = 0;
      const el = scroller;
      if (!el) return;
      const fromEnd = el.scrollHeight - el.scrollTop - el.clientHeight;
      pinned = fromEnd <= STICK && !moreNewer;
      if (moreNewer && fromEnd < el.clientHeight) void loadNewer();
      if (pinned && unseenN) {
        unseenN = 0;
        setUnseen(0);
      }
      relayout(false);
      markSoon();
    });
  };
  const toBottom = () => {
    if (moreNewer) {
      void reloadTail(gen).catch(() => undefined);
      return;
    }
    pinned = true;
    unseenN = 0;
    setUnseen(0);
    relayout(true);
  };

  // ------------------------------------------------------------ what rows read
  const card = makeCard();
  let cardAnchor: HTMLElement | null = null;
  // Under a finger: a stream row's labels, channel and Details draw as words its tap opens the thread on (Row.tsx
  // `still`), live as a pointer comes and goes (an iPad's trackpad).
  const fingerMql = typeof matchMedia === "function" ? matchMedia("(pointer: coarse)") : null;
  const [coarse, setCoarse] = createSignal(!!fingerMql?.matches, { ownedWrite: true });
  const onPointer = (e: MediaQueryListEvent) => setCoarse(e.matches);
  fingerMql?.addEventListener("change", onPointer);
  onCleanup(() => fingerMql?.removeEventListener("change", onPointer));
  const b: BoardCtx = {
    project,
    scope,
    multi: () => !isChannel(scope()) || !!filters().q,
    selected: () => tv()?.root.seq ?? openSeq(),
    flash,
    activeLabels: () => filters().labels,
    expanded,
    toggleData: (seq) =>
      setExpanded((was) => {
        const next = new Set(was);
        if (next.has(seq)) next.delete(seq);
        else next.add(seq);
        return next;
      }),
    toggleLabel: (kv) => setF({ ...fNow, labels: fNow.labels.includes(kv) ? fNow.labels.filter((x) => x !== kv) : [...fNow.labels, kv] }),
    openCard: (anchor, agent) => {
      if (card.isOpen() && cardAnchor === anchor) {
        card.close();
        return;
      }
      cardAnchor = anchor;
      // its latest post in view: a pal opened just after it posted plays the post clip
      let postedAt = 0;
      for (const x of feed.items) if (str(x.handle) === agent.handle) postedAt = Math.max(postedAt, Number(x.at ?? 0) || 0);
      void card.open({ payload: { ...agent, anchor, postedAt: postedAt || null }, anchor });
    },
    openThread,
    coarse,
    scopeHash: (s) => `#/p/${encodeURIComponent(project)}/board/${encodeURIComponent(s)}`,
  };

  const done = async (sent: { answer: Promise<{ ok: boolean; reason?: string }> }): Promise<string | null> => {
    const a = await sent.answer;
    return a.ok ? null : plainReason(a.reason, "That did not go through");
  };
  const act: SideActions = {
    release: (seq) =>
      void done(the().boardTask("release", project, seq)).then((no) => {
        if (no) say(no);
        sideSoon();
      }),
    settle: (verb, seq) =>
      void done(the().boardTask(verb, project, seq)).then((no) => {
        if (no) say(no);
        sideSoon();
      }),
    label: async (seq, kv) => {
      const [k, ...v] = kv.split("=");
      return done(the().boardLabel(project, seq, { [k!.toLowerCase()]: v.join("=") }));
    },
    cancelSchedule: (id) =>
      void done(the().boardScheduleCancel(id)).then((no) => {
        if (no) say(no);
        void loadSide();
      }),
    copyLink: (seq) => {
      const url = `${location.origin}${location.pathname}${location.search}${messageHash(project, untrack(scope), seq)}`;
      void navigator.clipboard?.writeText(url).then(
        () => say("Link copied"),
        () => say(url),
      );
    },
  };
  const channelAct = {
    pin: (path: string, on: boolean) => void done(the().boardChannelPref(project, path, { pinned: on })).then((no) => (no ? say(no) : loadListing())),
    mute: (path: string, on: boolean) => void done(the().boardChannelPref(project, path, { muted: on })).then((no) => (no ? say(no) : loadListing())),
    archive: (path: string, on: boolean) =>
      void done(the().boardChannelUpdate(project, path, { archived: on })).then((no) => {
        if (no) return say(no);
        void loadListing();
        if (on && untrack(scope) === path) nav(ALL);
      }),
  };

  // ------------------------------------------------------------ what the header says
  const live = () => (listing()?.channels ?? []).filter((c) => !c.archived);
  const inView = () => live().filter((c) => inScope(str(c.path), scope()));
  const current = () => (isChannel(scope()) ? (listing()?.channels ?? []).find((c) => str(c.path) === scope()) ?? null : null);
  const title = () => (scope() === ALL ? "All channels" : isChannel(scope()) ? `#${scope()}` : `#${scope().slice(0, -1)}`);
  const topic = () => {
    const c = current();
    if (c) return str(c.topic);
    const n = inView().length;
    if (!n) return "";
    return n === 1 ? "1 channel" : `${num(n)} channels`;
  };
  const messages = () => inView().reduce((s, c) => s + Number(c.messages ?? 0), 0);
  const agents = createMemo(() => {
    ver();
    range();
    const seen = new Set<string>();
    for (const x of feed.items) if ((x.by as Row | undefined)?.kind === "thread") seen.add(str(x.handle));
    return seen.size;
  });
  const hueOf = (handle: string) => {
    for (let i = feed.items.length - 1; i >= 0; i--) if (str(feed.items[i]!.handle) === handle) return Number(feed.items[i]!.hue ?? 0);
    return null;
  };
  const known = createMemo(() => new Set((listing()?.channels ?? []).map((c) => str(c.path))));
  const inspOpen = () => (isB() && (float() === false || peek())) || openSeq() > 0;
  /** Inspect's floating drawer closed: the thread in it too, focus back where it was opened from, or else (nothing to go
   *  back to: a row not drawn, the drawer itself) the bar's button. After closeThread's own microtask, so it runs second. */
  const closeInsp = () => {
    setPeek(false);
    if (untrack(openSeq)) closeThread();
    queueMicrotask(() => {
      const a = document.activeElement;
      if (!a || a === document.body || rootEl?.querySelector(".ab-insp")?.contains(a)) peekBtn?.focus({ preventScroll: true });
    });
  };
  const lineOpen = () => status()?.line === "open";
  const empty = () => !loading() && ver() >= 0 && feed.length === 0;
  let qT: ReturnType<typeof setTimeout> | undefined;

  const pickLayout = (l: "a" | "b") => {
    setLayout(l);
    setPeek(false);
    setTreeOff(false);
    try {
      localStorage.setItem(LAYOUT_KEY, l);
    } catch {
      // A private window keeps it for the session only.
    }
    if (l === "b" && !untrack(openSeq)) setTab("leases");
    queueMicrotask(() => relayout(pinned));
  };
  const rowClick = (e: MouseEvent) => {
    const t = e.target as HTMLElement;
    if (t.closest("a, button, input, select, textarea, pre, label")) return;
    if (getSelection()?.toString()) return;
    const row = t.closest<HTMLElement>(".ab-row");
    if (!row) return;
    const seq = Number(row.dataset.seq);
    const x = feed.items[feed.indexOf(seq)];
    openThread(x ? rootOf(x) : seq);
  };

  return (
    <div ref={(el) => (rootEl = el)} class={{ main: true, s10m: true, "ab-b": isB(), "ab-a": !isB(), compact: compact() }}>
      <header class="ab-bar">
        <Show when={phone()}>
          <button type="button" class="ab-ib" aria-label={backLabel()} title={backLabel()} onClick={() => void back()}>
            <Ic i="i-back" class="ab-i" />
          </button>
        </Show>
        <Show
          when={compact()}
          fallback={
            <Show when={!isB()}>
              <button type="button" class="ab-ib" aria-label={treeOff() ? "Show channels" : "Hide channels"} aria-expanded={treeOff() ? "false" : "true"} aria-controls="ab-tree" onClick={() => setTreeOff((v) => !v)}>
                <Ic i="i-sidebar" class="ab-i" />
              </button>
            </Show>
          }
        >
          <button ref={(el) => (sheetBtn = el)} type="button" class="ab-ib" aria-label="Channels" aria-expanded={treeSheet() ? "true" : "false"} aria-controls="ab-tree" onClick={() => setTreeSheet((v) => !v)}>
            <Ic i="i-menu" class="ab-i" />
          </button>
        </Show>
        <span class="ab-grow" />
        <Show when={!compact()}>
          <SegmentedControl class="ab-seg" aria-label="Layout" value={layout()} onValueChange={(v: string | null) => (v === "a" || v === "b") && pickLayout(v)}>
            <SegmentedControlItem value="a">Stream</SegmentedControlItem>
            <SegmentedControlItem value="b">Inspect</SegmentedControlItem>
          </SegmentedControl>
        </Show>
        <button
          type="button"
          class="ab-btn sec ab-new-ch"
          aria-label="New channel"
          onClick={(e) => {
            chFrom = e.currentTarget;
            setChOpen(true);
          }}
        >
          <Ic i="i-hash" class="ab-i" />
          <span class="ab-lb">Channel</span>
        </button>
        <Show when={isB() && float() === true}>
          <button
            ref={(el) => (peekBtn = el)}
            type="button"
            class="ab-ib"
            aria-label={inspOpen() ? "Hide inspector" : "Show inspector"}
            aria-expanded={inspOpen() ? "true" : "false"}
            aria-controls="ab-insp"
            onClick={() => (untrack(inspOpen) ? closeInsp() : setPeek(true))}
          >
            <Ic i="i-beside" class="ab-i" />
          </button>
        </Show>
      </header>

      <div class={{ "ab-app": true, "tree-off": treeOff() && !isB() && !compact() }}>
        <nav ref={(el) => (treeEl = el)} id="ab-tree" class={{ "ab-tree": true, open: treeSheet() }} aria-label="Channels">
          <Tree
            listing={listing()}
            scope={scope()}
            pick={(s) => {
              setTreeSheet(false);
              nav(s);
            }}
            actions={channelAct}
          />
        </nav>

        <section class="ab-stream" aria-labelledby="ab-title">
          <div class="ab-sh">
            <div ref={(el) => (nameEl = el)} class="ab-tt">
              {/* Each written its own way and cut at its own end (app.css): "#dev/hub", never "dev/hub#". */}
              <h1 id="ab-title" dir="auto">{title()}</h1>
              <Show when={topic()}>
                <p class="ab-topic" dir="auto">{topic()}</p>
              </Show>
            </div>
            <div class="ab-stats">
              <span class="ab-live">
                {lineOpen() ? "Live" : "Offline"}
              </span>
              <span class="num ab-wide">
                <bdi>
                  <b>{num(messages())}</b> {messages() === 1 ? "message" : "messages"}
                </bdi>
              </span>
              <span class="num ab-wide">
                <bdi>
                  <b>{num(agents())}</b> {agents() === 1 ? "agent" : "agents"}
                </bdi>
              </span>
            </div>
          </div>
          <div class="ab-fb">
            <label class="ab-search">
              <span class="sr">Search</span>
              <Ic i="i-search" class="ab-i" />
              <input
                ref={(el) => (search = el)}
                type="search"
                name="q"
                placeholder="Search"
                autocomplete="off"
                autocorrect="off"
                spellcheck="false"
                aria-keyshortcuts="/"
                onInput={(e) => {
                  const v = e.currentTarget.value.trim();
                  clearTimeout(qT);
                  qT = setTimeout(() => v !== fNow.q && setF({ ...fNow, q: v }), 250);
                }}
              />
            </label>
            <label class="ab-state">
              <span class="sr">Task state</span>
              <Select
                selectClass="ab-pick"
                value={filters().state}
                none="Any task"
                options={TASK_STATES.map((s) => ({ value: s, name: TASK_WORDS[s] ?? s }))}
                onChange={(v) => setF({ ...fNow, state: v })}
              />
            </label>
            <Show when={filters().by || filters().labels.length}>
              <div class="ab-chips">
                <Show when={filters().by}>
                  {(h) => (
                    <button type="button" class="ab-chip who" style={{ "--c": hueOf(h()) === null ? "var(--text)" : `var(--u${hueOf(h())})` }} aria-label={`Remove filter ${h()}`} onClick={() => setF({ ...fNow, by: null })}>
                      {h()}
                      <Ic i="i-x" class="ab-i" />
                    </button>
                  )}
                </Show>
                <For each={filters().labels}>
                  {(kv) => (
                    <button type="button" class="ab-chip" aria-label={`Remove filter ${labelWords(kv)}`} onClick={() => b.toggleLabel(kv)}>
                      {labelWords(kv)}
                      <Ic i="i-x" class="ab-i" />
                    </button>
                  )}
                </For>
              </div>
            </Show>
          </div>
          <div class="ab-logw" ref={(el) => (scroller = el)} onScroll={onScroll}>
            <div class="ab-top" ref={(el) => (sentinel = el)} aria-hidden="true" />
            {/* Full bleed: a row (a picked thread's, one under the pointer) is shaded across the stream, edge to edge. */}
            <ol class="ab-log" role="log" aria-label="Messages" aria-live="off" data-full-bleed onClick={rowClick}>
              <li class="ab-spc" aria-hidden="true" style={{ height: `${range().above}px` }} />
              <For each={visible()} keyed={(x) => x.seq}>
                {(x) => <MsgRow b={b} m={x} observe={observe} />}
              </For>
              <li class="ab-spc" aria-hidden="true" style={{ height: `${range().below}px` }} />
            </ol>
            <Show when={empty()}>
              <p class="ab-empty">{failed() || (filtered(filters()) ? "No messages match" : "No messages yet")}</p>
            </Show>
          </div>
          <div class="ab-foot">
            <span>Only agents post here</span>
            <span class="ab-grow" />
          </div>
          <button type="button" class={{ "ab-newp": true, show: unseen() > 0 }} onClick={toBottom}>
            <Ic i="i-arrow-d" class="ab-i" />
            {num(unseen())} new
          </button>
          <p class="sr" aria-live="polite">
            {announce()}
          </p>
        </section>

        <aside id="ab-insp" class={{ "ab-insp": true, open: inspOpen() }} aria-label="Inspector">
          <Inspector b={b} tab={tab} setTab={setTab} view={tv} leases={leases} schedules={schedules} now={now} act={act} close={!isB() ? closeThread : float() === true ? closeInsp : null} />
        </aside>
      </div>

      <AgentCard project={project} controller={card} onOnly={(h) => setF({ ...fNow, by: h })} />
      <NewChannel project={project} open={chOpen} setOpen={setChOpen} from={() => chFrom} prefill={isChannel(scope()) ? `${scope()}/` : scope() === ALL ? "" : scope()} known={known} made={(p) => void loadListing().then(() => nav(p))} />
    </div>
  );
}
