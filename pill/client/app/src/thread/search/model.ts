// In-thread Find (wiki engineering/in-thread-search, Wave F), as data: what `thread.find` answers, the matches stepped
// through, the count, the linked threads grouped by how they are linked, and which turn a hit is in. Pure, so it is
// tested with no page; `useThreadSearch.ts` and the Find bar draw it.

import { findKeyLabel as platformKeyLabel, isPlatformFindKey, onMac as platformMac } from "../../kit/findInDoc";

/** How a searched thread is linked to the origin (`ThreadFindRelation`, crates/proto/src/reads.rs). */
export type FindRelation = "origin" | "parent" | "child" | "handoff" | "past_claim" | "stitched" | "sibling";

/** One thing said that `thread.find` found (`ThreadFindHit`). */
export interface FindHit {
  thread_id: string;
  thread_title: string;
  relation: FindRelation;
  seq: number;
  last_seq: number;
  block: number;
  at: number;
  speaker: string;
  message_kind: string;
  snippet: string;
  /** `[from, to)` in Unicode scalar values of `snippet`, each match's inside of its brackets. */
  snippet_matches?: Array<[number, number]>;
  match_count: number;
  superseded?: boolean;
  version?: number | null;
  /** The client's own, never the hub's: a match in what the screen drew and the hub does not index (a channel send). */
  local?: boolean;
}

/** One page of `thread.find` (`ThreadFindResult`). */
export interface FindPage {
  query: string;
  origin: string;
  hits: FindHit[];
  total_matches: number;
  total_exact?: boolean;
  other_versions_hits: number;
  linked_thread_count: number;
  linked_truncated?: boolean;
  scanned?: boolean;
  has_more: boolean;
  next_cursor?: string | null;
}

/**
 * The next page of a `thread.find` read on after `was`. A scanned page counts only what it read itself (its matches and
 * its earlier-edit hits alike), so those add up; an indexed page counts the whole query, so the larger one stands.
 */
export function mergePages(was: FindPage, more: FindPage): FindPage {
  const add = (a: number, b: number) => (more.scanned ? a + b : Math.max(a, b));
  return {
    ...more,
    hits: [...was.hits, ...more.hits],
    total_matches: add(was.total_matches, more.total_matches),
    other_versions_hits: add(was.other_versions_hits, more.other_versions_hits),
  };
}

type ReadOn = Pick<FindPage, "hits" | "has_more" | "next_cursor" | "scanned">;

/**
 * The screen's own threads, as against linked ones: the origin, or every thread a chat stitched of several steps through
 * as one (a contact's other threads are its own, never linked ones).
 */
export type OwnThreads = string | null | ReadonlySet<string>;

/** Whether a page holds a hit of a thread that is not the screen's own: a linked thread's. */
const hasLinked = (hits: readonly Pick<FindHit, "thread_id">[], own: OwnThreads): boolean =>
  hits.some((h) => (typeof own === "string" || own === null ? h.thread_id !== own : !own.has(h.thread_id)));

/**
 * Whether a page just read is read on by itself (`AUTO_SCANS` pages at most, the caller's count): nothing found yet with
 * more to read, whether read entry by entry or an index walk its budget cut before any hit (its cursor `unfound`, going
 * on to the hub's read of each entry from the start), or, with linked threads, all of them still behind a busy origin's
 * own hits (a chat's own threads' hits are its own, never linked ones: `own`). `hits` are those the screen draws: a chat
 * passes only its own (`chatHits`).
 */
export function readsOn(page: ReadOn & Pick<FindPage, "linked_thread_count">, own: OwnThreads, linked: boolean): boolean {
  if (!page.has_more || !page.next_cursor) return false;
  if (!page.hits.length) return true;
  return linked && page.linked_thread_count > 0 && !hasLinked(page.hits, own);
}

/**
 * `Search more`: a page read entry by entry, one with nothing found yet (an index walk cut before any hit, a chat's page
 * of hits it does not draw), a task's list past its first page (`countAll`), or linked threads still behind a busy
 * origin's own hits. `hits` and `own` are as for `readsOn`.
 */
export function searchesMore(page: ReadOn | null | undefined, own: OwnThreads, linked: boolean, countAll = false): boolean {
  if (!page?.has_more || !page.next_cursor) return false;
  return !!page.scanned || !page.hits.length || countAll || (linked && !hasLinked(page.hits, own));
}

/** The Find bar's switches. */
export interface FindSwitches {
  /** `Include linked`: parents, helpers, handoffs, past claims, a contact's other threads. */
  linked: boolean;
  /** `Tool output`: what the agent did (its actions' labels). */
  tools: boolean;
  /** `N in earlier edits`: hits in versions an edit superseded. */
  earlier: boolean;
}

export const NO_SWITCHES: FindSwitches = { linked: false, tools: false, earlier: false };

/** The longest query the hub takes (`THREAD_FIND_QUERY_MAX`). */
export const QUERY_MAX = 500;
/** Hits asked for per page: the hub's most (`THREAD_FIND_MAX_LIMIT`). */
export const PAGE_LIMIT = 200;
/** How long typing rests before the hub is asked. */
export const DEBOUNCE_MS = 180;

/** The arguments of one `thread.find` read. */
export function findArgs(thread: string, query: string, s: FindSwitches, extra: readonly string[] = [], cursor?: string | null): Record<string, unknown> {
  const args: Record<string, unknown> = { thread, query: query.slice(0, QUERY_MAX), limit: PAGE_LIMIT };
  const more = [...new Set(extra.filter((t) => t && t !== thread))].slice(0, 50);
  if (more.length) args.extra_threads = more;
  if (s.linked) args.include_linked = true;
  if (s.tools) args.include_tools = true;
  if (s.earlier) args.include_earlier_versions = true;
  if (cursor) args.cursor = cursor;
  return args;
}

/**
 * Whether the hub lets the member search a thread (`thread.find`): never a hidden check-in it opened with Hive
 * (`origin` `{ kind: "hub", hidden: true }`, `ThreadOrigin::is_hidden_hub`), which refuses the whole read when named.
 */
export function searchableThread(row: { origin?: unknown } | null | undefined): boolean {
  const o = (row?.origin ?? null) as { kind?: unknown; hidden?: unknown } | null;
  return !(o && o.kind === "hub" && o.hidden === true);
}

/** Whether a query is worth asking the hub for: something besides spaces. */
export const askable = (query: string): boolean => query.trim().length > 0;

// ------------------------------------------------------------------------------------------------- matching

/**
 * The words folded for matching as the hub matches them, "case and accents aside": each code point lower-cased and
 * its accents taken off. `map[i]` is where folded unit `i` starts in the drawn words (UTF-16), `map[folded.length]` is
 * their length, so a match in the folded words is a match in the drawn ones.
 */
export function foldText(text: string): { folded: string; map: number[] } {
  let folded = "";
  const map: number[] = [];
  let at = 0;
  for (const ch of text) {
    const f = foldChar(ch);
    for (let i = 0; i < f.length; i++) map.push(at);
    folded += f;
    at += ch.length;
  }
  map.push(at);
  return { folded, map };
}

const MARKS = /\p{M}/gu;
const foldCache = new Map<string, string>();
function foldChar(ch: string): string {
  let f = foldCache.get(ch);
  if (f !== undefined) return f;
  // A lone combining mark (an accent written apart from its letter) folds to nothing: `cafe\u0301` is `cafe`.
  f = ch.normalize("NFD").replace(MARKS, "").toLowerCase();
  if (foldCache.size < 4096) foldCache.set(ch, f);
  return f;
}

/** The query as it is matched: folded as the words are (`foldText`), never trimmed. */
export function foldQuery(query: string): string {
  return foldText(query).folded;
}

/** Every match of `query` in `text`, as `[from, to)` UTF-16 offsets into `text`, case and accents aside. */
export function matchesIn(text: string, query: string): Array<[number, number]> {
  const q = foldQuery(query);
  if (!q.trim()) return [];
  const { folded, map } = foldText(text);
  const out: Array<[number, number]> = [];
  for (let i = folded.indexOf(q); i >= 0; i = folded.indexOf(q, i + q.length)) {
    const from = map[i]!;
    const to = map[i + q.length]!;
    if (to > from) out.push([from, to]);
  }
  return out;
}

// ------------------------------------------------------------------------------------------------- stepping

/** One match stepped onto: a hit, and which of its matches (`k`, from its start). */
export interface Occurrence {
  hit: FindHit;
  k: number;
}

/**
 * The origin's matches, newest first as the hub gives its hits, each hit's own matches in reading order: the first
 * stepped onto is the newest. A hit superseded by an edit is stepped onto only while `N in earlier edits` is on.
 */
export function occurrencesOf(hits: readonly FindHit[], origin: string): Occurrence[] {
  // Drawn where it was last said: an entry said again (an ask, a page shown anew) keeps its first `seq` but stands at
  // its `last_seq`, so the steps follow the screen, not the order the hub walked its entries.
  return matchesOf(hits.filter((h) => h.thread_id === origin).sort(newestDrawn));
}

/** Each hit's matches in turn: inside one hit the reader goes down the words, and going older is going up, so its last first. */
function matchesOf(hits: readonly FindHit[]): Occurrence[] {
  const out: Occurrence[] = [];
  for (const hit of hits) {
    const n = Math.max(1, hit.match_count | 0);
    for (let k = n - 1; k >= 0; k--) out.push({ hit, k });
  }
  return out;
}

/**
 * Where a match stepped onto stands among `occ` now, or -1: the same hit (by thread and seq, or a client's own send) and
 * the same match in it. Pages read in may draw matches before it (a chat's sends are placed among the hub's hits by time).
 */
export function indexOfOccurrence(occ: readonly Occurrence[], target: Occurrence): number {
  const h = target.hit;
  return occ.findIndex((o) => o.k === target.k && o.hit.thread_id === h.thread_id && o.hit.seq === h.seq && !!o.hit.local === !!h.local);
}

/** Newest drawn first: by the last piece that shows it, then by its first. */
export function newestDrawn(a: Pick<FindHit, "last_seq" | "seq">, b: Pick<FindHit, "last_seq" | "seq">): number {
  return b.last_seq - a.last_seq || b.seq - a.seq;
}

/**
 * Of the hub's hits, those a chat stitched of several threads draws (`keep`: a contact's chat draws the messages said on
 * the channel only). A page of none of them has found nothing the chat shows yet, however many hits it holds.
 */
export function chatHits(hits: readonly FindHit[], threads: ReadonlySet<string>, keep: (h: FindHit) => boolean): FindHit[] {
  return hits.filter((h) => threads.has(h.thread_id) && keep(h));
}

/**
 * Several threads stepped through as one, as a contact's chat draws them: the hub's hits the view draws (`keep`) and
 * the matches the client found itself in what the hub does not index (`local`, a channel's sends), newest first by
 * when each was said.
 */
export function chatOccurrences(hits: readonly FindHit[], threads: ReadonlySet<string>, keep: (h: FindHit) => boolean, local: readonly FindHit[]): Occurrence[] {
  return matchesOf([...chatHits(hits, threads, keep), ...local].sort(newestSaid));
}

/**
 * Newest said first, as a chat steps through its threads as one: by when, then by seq; at the same time and seq the hub's
 * hit before the client's own send, then by thread, so where a match stands never rests on the order the hits came in.
 */
export function newestSaid(a: Pick<FindHit, "at" | "seq" | "local" | "thread_id">, b: Pick<FindHit, "at" | "seq" | "local" | "thread_id">): number {
  return b.at - a.at || b.seq - a.seq || Number(!!a.local) - Number(!!b.local) || (a.thread_id < b.thread_id ? -1 : a.thread_id > b.thread_id ? 1 : 0);
}

/**
 * The order matches are stepped in, as two matches: below 0 when `a` stands before `b` (newer). A chat stitched of several
 * threads orders its hits by when each was said (`chatOccurrences`), a thread's own Find by where each is drawn
 * (`occurrencesOf`); inside one hit, its last match first.
 */
export function occurrenceOrder(chat: boolean): (a: Occurrence, b: Occurrence) => number {
  const hits = chat ? newestSaid : (x: FindHit, y: FindHit) => newestDrawn(x, y) || Number(!!x.local) - Number(!!y.local);
  return (a, b) => hits(a.hit, b.hit) || b.k - a.k;
}

/**
 * Where a match no longer among `occ` would stand among them now (#51794 M1): how many of them are newer than it, by the
 * order they are stepped in (`occurrenceOrder`). The next older match is `occ[p]` (none read yet when `p` is their
 * length), the next newer `occ[p - 1]` (none when `p` is 0): matches set before it since it went (a page read in, a
 * send drawn live) move it on, never onto one of them.
 */
export function insertionPoint(occ: readonly Occurrence[], gone: Occurrence, chat: boolean): number {
  const order = occurrenceOrder(chat);
  let lo = 0;
  let hi = occ.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (order(occ[mid]!, gone) < 0) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * Whether a jump asked for a hit has settled, from the window as it stands: its pieces are held, or this jump has ended
 * without them. Its end is known once it was seen asked (`seen`), or from a window drawn since it was asked (`fresh`):
 * the engine forgets a failure as it starts a jump, so a failure on a window drawn after that is this jump's own (an
 * offline line, a hub that cannot read far back), while one left on the window from before is not.
 */
export function jumpSettled(w: { jumping?: number; jumped?: number; jumpFailed?: string } | undefined, holds: boolean, seen: boolean, fresh = false): "held" | "failed" | "waiting" {
  if (holds) return "held";
  if (!w) return "waiting";
  if ((seen || fresh) && w.jumping === undefined && w.jumpFailed !== undefined) return "failed";
  return "waiting";
}

/** What a run's step draws, by field: its line, its words, what it was given and what it gave back. */
const STEP_FIELDS = ["label", "text", "input", "result"] as const;
/** Never words a reader sees: a step's own key, its kind (`call`, `thinking`), and every id. */
const NOT_WORDS = /^(key|kind|id|.*Id|.*_id)$/;

/** The words a run's step draws (`STEP_FIELDS`, at any depth up to three inside them), never its key, kind or ids. */
export function stepWords(row: unknown): string {
  const out: string[] = [];
  const walk = (v: unknown, depth: number) => {
    if (typeof v === "string") out.push(v);
    else if (depth < 3 && v && typeof v === "object")
      for (const [k, x] of Object.entries(v as Record<string, unknown>)) if (!NOT_WORDS.test(k)) walk(x, depth + 1);
  };
  const r = (row ?? {}) as Record<string, unknown>;
  for (const f of STEP_FIELDS) walk(r[f], 0);
  return out.join("\n");
}

/**
 * Whether a window drawn since a jump was asked says this jump's end: only when the window it was asked from carried no
 * failure of its own, else that failure (an earlier jump's, still on a live thread) is no news (Review 2b M-a).
 */
export function freshSince(asked: { jumpFailed?: string } | undefined, now: unknown): boolean {
  return now !== asked && !asked?.jumpFailed;
}

/** The keys of a run's steps whose words hold the query: their drawers open, so what is found in them is drawn. */
export function foundSteps(rows: ReadonlyArray<{ key: string }>, query: string): Set<string> {
  const out = new Set<string>();
  if (!askable(query)) return out;
  for (const r of rows) if (matchesIn(stepWords(r), query).length) out.add(r.key);
  return out;
}

/** The next match's index (0 newest), `older` going up the thread, round the ends. */
export function stepIndex(at: number, total: number, older: boolean): number {
  if (total <= 0) return 0;
  const next = at + (older ? 1 : -1);
  return ((next % total) + total) % total;
}

/**
 * How many matches the origin holds, when that is known: the hub's count when it searched the origin alone and
 * counted every match; with linked threads, the origin's matches read, once the page went past them (its hits come
 * first) or there is no more. `null`: only `loaded` are known, and there are more.
 */
export function originTotal(page: Pick<FindPage, "hits" | "total_matches" | "total_exact" | "has_more" | "scanned"> | null, origin: string, linked: boolean, loaded: number): number | null {
  if (!page) return null;
  if (!linked) return page.total_exact !== false && !page.scanned ? Math.max(page.total_matches, loaded) : page.has_more ? null : loaded;
  const past = page.hits.some((h) => h.thread_id !== origin);
  return past || !page.has_more ? loaded : null;
}

/**
 * The count, `3 / 18`: the match's place counted from the newest, the way Find first steps, so it reads the same
 * whether the whole is known or not (`3 / 200+`, then `3 / 250` once it is). `0 / 0` when nothing matched, the whole
 * alone before a match is stepped onto, nothing before anything is asked.
 */
export function countLabel(i: { at: number | null; loaded: number; total: number | null; query: string }): string {
  if (!askable(i.query)) return "";
  const whole = i.total !== null ? `${i.total}` : `${i.loaded}+`;
  if (i.total === 0) return "0 / 0";
  return i.at === null ? whole : `${i.at + 1} / ${whole}`;
}

// ------------------------------------------------------------------------------------------------- linked threads

/** The Side Panel's groups, in their order (wiki §1.2): how a thread is linked, in the member's words. */
export const GROUPS = [
  { id: "self", label: "This thread", relations: ["origin"] },
  { id: "parent", label: "Parent", relations: ["parent"] },
  { id: "child", label: "Child / Helper", relations: ["child", "sibling"] },
  { id: "handoff", label: "Handoff", relations: ["handoff"] },
  { id: "past", label: "Past thread", relations: ["past_claim", "stitched"] },
] as const satisfies ReadonlyArray<{ id: string; label: string; relations: readonly FindRelation[] }>;

export type GroupId = (typeof GROUPS)[number]["id"];

export interface FoundThread {
  thread: string;
  title: string;
  relation: FindRelation;
  hits: FindHit[];
  /** Every match in its hits. */
  matches: number;
}

export interface FoundGroup {
  id: GroupId;
  label: string;
  threads: FoundThread[];
  matches: number;
}

/** The hits grouped as the Side Panel lists them: by how each thread is linked, then by thread, newest first within. */
export function groupHits(hits: readonly FindHit[], origin: string): FoundGroup[] {
  const byThread = new Map<string, FoundThread>();
  for (const h of hits) {
    const relation: FindRelation = h.thread_id === origin ? "origin" : h.relation;
    let t = byThread.get(h.thread_id);
    if (!t) byThread.set(h.thread_id, (t = { thread: h.thread_id, title: h.thread_title, relation, hits: [], matches: 0 }));
    t.hits.push(h);
    t.matches += Math.max(1, h.match_count | 0);
  }
  const out: FoundGroup[] = [];
  for (const g of GROUPS) {
    const threads = [...byThread.values()].filter((t) => (g.relations as readonly string[]).includes(t.relation));
    if (!threads.length) continue;
    out.push({ id: g.id, label: g.label, threads, matches: threads.reduce((n, t) => n + t.matches, 0) });
  }
  return out;
}

/** The threads stepped through with `Prev thread` / `Next thread`: the origin first, then each linked one as listed. */
export function threadOrder(groups: readonly FoundGroup[], origin: string): string[] {
  const out = [origin];
  for (const g of groups) for (const t of g.threads) if (!out.includes(t.thread)) out.push(t.thread);
  return out;
}

/** The next thread in `order` from `at`, round the ends (`Alt+↓` forward). */
export function stepThread(order: readonly string[], at: string, forward: boolean): string | null {
  if (order.length < 2) return null;
  const i = Math.max(0, order.indexOf(at));
  return order[(i + (forward ? 1 : -1) + order.length) % order.length] ?? null;
}

/** A snippet's words with its matches marked, as the hub marks them: each match's brackets taken off. */
export function snippetParts(snippet: string, matches: ReadonlyArray<readonly [number, number]> | undefined): Array<{ text: string; mark: boolean }> {
  const chars = [...snippet];
  const ranges = [...(matches ?? [])].filter(([a, b]) => a >= 1 && b > a && b < chars.length).sort((x, y) => x[0] - y[0]);
  if (!ranges.length) return [{ text: snippet, mark: false }];
  const out: Array<{ text: string; mark: boolean }> = [];
  let at = 0;
  for (const [from, to] of ranges) {
    if (from - 1 < at) continue;
    // The text up to the match's `[`, then the match inside it; its `]` is skipped.
    if (from - 1 > at) out.push({ text: chars.slice(at, from - 1).join(""), mark: false });
    out.push({ text: chars.slice(from, to).join(""), mark: true });
    at = to + 1;
  }
  if (at < chars.length) out.push({ text: chars.slice(at).join(""), mark: false });
  return out;
}

// ------------------------------------------------------------------------------------------------- the turn a hit is in

/** What `turnFor` reads of a turn (`Turn`, thread/blocks.ts). */
export interface TurnLike {
  kind: string;
  key: string;
  at: number;
  end?: number;
  blocks?: ReadonlyArray<{ kind: string; key: string; seq?: number | null; items?: ReadonlyArray<{ key?: string; seq?: number }> }>;
}

/** What `loaded` reads of a piece (`Piece`, @pill/sync). */
export interface PieceLike {
  seq: number;
  first?: number;
  block: number;
}

/** Whether a hit's pieces are among those held: a piece its seqs cover, or one of its block. */
export function loaded(pieces: readonly PieceLike[], hit: Pick<FindHit, "seq" | "last_seq" | "block">): boolean {
  for (const p of pieces) {
    const from = p.first ?? p.seq;
    if (p.seq >= hit.seq && from <= hit.last_seq) return true;
    if (hit.block && p.block === hit.block) return true;
  }
  return false;
}

const CONTENT = new Set(["me", "sys", "agent", "ag"]);

/**
 * What a turn may key block `block` by (blocks.ts): words and cards `b`, a run of work `w`, an integration's request `i`,
 * a sub-agent's card `g`. None for a hit with no block.
 */
const keysOf = (block: number | null | undefined): ReadonlySet<string> => new Set(block ? ["b", "w", "i", "g"].map((c) => c + block) : []);

/**
 * The turn a hit is drawn in, by index into `turns`, or -1: a message is its own turn (`m<seq>`, `y<seq>`, `t<seq>`);
 * words, a run of work or a card in an agent's turn are found by their block (`keysOf`) or their seq; else the agent's
 * turn whose time spans it, else the last turn that started before it.
 */
export function turnFor(turns: readonly TurnLike[], hit: Pick<FindHit, "seq" | "last_seq" | "block" | "at">): number {
  const seqKeys = new Set<string>();
  for (let s = hit.seq; s <= hit.last_seq && s - hit.seq < 64; s++) for (const c of "mytsa") seqKeys.add(`${c}${s}`);
  const blockKeys = keysOf(hit.block);
  const inSeq = (s: number | null | undefined) => typeof s === "number" && s >= hit.seq && s <= hit.last_seq;
  for (let i = turns.length - 1; i >= 0; i--) {
    const t = turns[i]!;
    if (!CONTENT.has(t.kind)) continue;
    if (t.kind !== "ag" && seqKeys.has(t.key)) return i;
    if (t.kind === "ag") {
      for (const b of t.blocks ?? []) {
        if (blockKeys.has(b.key) || seqKeys.has(b.key) || inSeq(b.seq)) return i;
        for (const it of b.items ?? []) if ((it.key && blockKeys.has(it.key)) || inSeq(it.seq)) return i;
      }
    }
  }
  // By time: an agent's turn that spans it, else the last turn of words that began before it.
  let before = -1;
  for (let i = 0; i < turns.length; i++) {
    const t = turns[i]!;
    if (!CONTENT.has(t.kind)) continue;
    if (t.kind === "ag" && t.at <= hit.at && hit.at <= (t.end ?? t.at)) return i;
    if (t.at <= hit.at) before = i;
  }
  return before;
}

/**
 * The fold a hit hides in, if any, to open as it is stepped onto: a message from the hub or another thread drawn as
 * a line (`sys` / `agent`), or a run of work (by its block key).
 */
export function foldFor(turn: TurnLike | undefined, hit: Pick<FindHit, "seq" | "last_seq" | "block">): { kind: "sys"; key: string } | { kind: "work"; key: string } | null {
  if (!turn) return null;
  if (turn.kind === "sys" || turn.kind === "agent") return { kind: "sys", key: turn.key };
  if (turn.kind !== "ag") return null;
  const inSeq = (s: number | null | undefined) => typeof s === "number" && s >= hit.seq && s <= hit.last_seq;
  for (const b of turn.blocks ?? []) {
    if (b.kind !== "work") continue;
    if (b.key === `w${hit.block}`) return { kind: "work", key: b.key };
    for (const it of b.items ?? []) if ((hit.block && it.key === `b${hit.block}`) || inSeq(it.seq)) return { kind: "work", key: b.key };
  }
  return null;
}

/** The block of an agent's turn a hit is in (its own block, or an item of a run of work), or null: not in one it holds. */
export function blockFor(turn: TurnLike | undefined, hit: Pick<FindHit, "seq" | "last_seq" | "block">): { kind: string; key: string } | null {
  if (turn?.kind !== "ag") return null;
  const inSeq = (s: number | null | undefined) => typeof s === "number" && s >= hit.seq && s <= hit.last_seq;
  const keys = keysOf(hit.block);
  return (turn.blocks ?? []).find((b) => keys.has(b.key) || inSeq(b.seq) || (b.items ?? []).some((it) => (!!it.key && keys.has(it.key)) || inSeq(it.seq))) ?? null;
}

/** The element of the turn's own drawing a hit is in, as a selector inside the turn's node, most narrow first. */
export function hitSelectors(hit: Pick<FindHit, "block" | "seq">): string[] {
  const out: string[] = [];
  if (hit.block) out.push(`[data-b="b${hit.block}"]`, `[data-work="w${hit.block}"]`, `[data-mc-key="b${hit.block}"]`, `[data-mc-key="i${hit.block}"]`, `[data-mc-key="g${hit.block}"]`);
  out.push(`[data-seq="${hit.seq}"]`);
  return out;
}

// ------------------------------------------------------------------------------------------------- the key

/** This device is a Mac (or an iPad or iPhone with a keyboard): its Find is ⌘F, and Ctrl+F stays the field's own key (kit/findInDoc.ts). */
export const onMac = (): boolean => platformMac();

/** Whether a key press opens Find: ⌘F on a Mac, Ctrl+F elsewhere, nothing else held (kit/findInDoc.ts, every Find's key). */
export function isFindKey(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, mac = onMac()): boolean {
  return isPlatformFindKey(e, mac);
}

/** The key Find answers to, as a menu says it. */
export const findKeyLabel = (mac = onMac()): string => platformKeyLabel(mac);

/** A date for `Viewing <Date>`: the day, and the year when it is not this one. */
export function viewingDate(at: number, now = Date.now()): string {
  if (!Number.isFinite(at) || at <= 0) return "";
  const d = new Date(at);
  const same = d.getFullYear() === new Date(now).getFullYear();
  return d.toLocaleDateString(undefined, same ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" });
}
