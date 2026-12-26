// Entity ids (`thr_01J…`) in words: found in one pass, never inside code, and
// resolved to what they name with the device's own copy first and at most one
// batched read of the hub's (`entities.resolve`) for the rest, kept a while so
// a second paste or a repaint never asks again. Pure: what reads the store and
// the hub is passed in (`entities.ts` wires the app's).

import { ULID_BODY } from "../ids";
import { bareToolId } from "../thread/actionLanguage";

/** What an id's prefix names, as the wire contract spells the kind. */
export const PREFIX_KIND = {
  prj: "project",
  out: "outcome",
  itm: "item",
  thr: "thread",
  ask: "ask",
  pag: "page",
  wk: "wiki",
  rtn: "routine",
  bpo: "board_post",
  ntc: "notice",
} as const;

export type EntityKind = (typeof PREFIX_KIND)[keyof typeof PREFIX_KIND];

export const ENTITY_KINDS: readonly EntityKind[] = Object.values(PREFIX_KIND);

export const ID_PREFIXES = Object.keys(PREFIX_KIND) as Array<keyof typeof PREFIX_KIND>;

/** One entity id: its prefix, then a ULID (Crockford base32, 26 characters). */
const ID_SOURCE = `\\b(?:${ID_PREFIXES.join("|")})_${ULID_BODY}\\b`;

/** A fresh global matcher each call: a shared one's `lastIndex` would leak between callers. */
export const idPattern = () => new RegExp(ID_SOURCE, "g");

const WHOLE_ID = new RegExp(`^${ID_SOURCE}$`);

/** The most chips one paste makes: as many references as one message carries (`REFS_MOST`, `pill_proto::attach`). */
export const PASTE_CAP = 12;

export interface Entity {
  kind: EntityKind | string;
  id: string;
  title: string;
  project?: string | null;
  project_name?: string | null;
  state?: string | null;
  /** A wiki page's slug, a board post's channel and seq: where it opens, when the reader knows. */
  slug?: string | null;
  channel?: string | null;
  seq?: number | null;
  // What a hover card says past the title (`entities.resolve`'s extra fields, each left out when there is nothing).
  /** A task: where it stands, who has it, what it waits on, how it ended. */
  task_status?: string | null;
  holder?: string | null;
  harness?: string | null;
  claim_state?: "running" | "queued" | "quiet" | string | null;
  wait_summary?: string | null;
  wait_at?: number | null;
  outcome_id?: string | null;
  outcome_title?: string | null;
  behind?: number | null;
  repo?: string | null;
  closed_at?: number | null;
  proof_summary?: string | null;
  /** A thread: its kind, role, model, when it last spoke and what, and whether an ask on it is open. */
  thread_kind?: "discussion" | "worker" | "thread" | string | null;
  role_name?: string | null;
  model?: string | null;
  last_at?: number | null;
  last_line?: string | null;
  running_since?: number | null;
  needs_you?: boolean | null;
  /** An outcome's tasks (its parts' too) by where they stand, or a project's open work. */
  counts?: Partial<Record<"in_progress" | "queued" | "waiting" | "stuck" | "closed" | "dropped" | "outcomes_open" | "threads_running" | "asks_open", number>> | null;
  parts?: number | null;
  statement?: string | null;
  /** An ask's, a wiki page's, a board post's or a notice's words; when each was made, written or answered. */
  summary?: string | null;
  created_at?: number | null;
  answered_at?: number | null;
  updated_at?: number | null;
  version?: number | null;
  pinned?: boolean | null;
  stale?: boolean | null;
  needs_review?: boolean | null;
  /** A routine: when it runs, when it last ran and runs next. */
  schedule_summary?: string | null;
  last_run_at?: number | null;
  next_at?: number | null;
  running?: boolean | null;
  /** A board post: its author and how many replied. */
  author?: string | null;
  replies?: number | null;
  /** A notice: who sent it (`author`), from which thread, and how many deliverables came with it. */
  thread_title?: string | null;
  deliverables_count?: number | null;
}

export function isEntityId(s: string): boolean {
  return WHOLE_ID.test(s);
}

export function kindOfId(id: string): EntityKind | null {
  const prefix = id.slice(0, id.indexOf("_")) as keyof typeof PREFIX_KIND;
  return isEntityId(id) ? (PREFIX_KIND[prefix] ?? null) : null;
}

/** A half-open span of a string: `[start, end)`. */
export interface Span {
  start: number;
  end: number;
}

/**
 * The parts of Markdown-ish words that are code, in one pass: fenced blocks (``` or ~~~ at a line's start, closed by
 * the same fence or left open to the end) and inline spans (a run of backticks closed by a run of the same length on
 * the same paragraph). Ids inside them are the writer's literal text, never chips.
 */
export function codeSpans(text: string): Span[] {
  const out: Span[] = [];
  const n = text.length;
  let i = 0;
  let lineStart = true;
  // The end of the paragraph the last opening run stood in.
  let paraEnd = -1;
  while (i < n) {
    const c = text[i]!;
    if (lineStart) {
      // A fence may be indented by up to three spaces.
      let j = i;
      while (j < n && j - i < 3 && text[j] === " ") j++;
      const f = text[j];
      if (f === "`" || f === "~") {
        let k = j;
        while (k < n && text[k] === f) k++;
        if (k - j >= 3) {
          const fence = text.slice(j, k);
          // The block runs to a line that holds the same fence (or longer) and nothing else, or to the end.
          let at = text.indexOf("\n", k);
          let end = n;
          while (at >= 0) {
            const lineEnd = text.indexOf("\n", at + 1);
            const line = text.slice(at + 1, lineEnd < 0 ? n : lineEnd).trim();
            if (line.startsWith(fence) && /^[`~]+$/.test(line) && line[0] === f) {
              end = lineEnd < 0 ? n : lineEnd;
              break;
            }
            at = lineEnd;
          }
          out.push({ start: i, end });
          i = end;
          lineStart = false;
          continue;
        }
      }
    }
    if (c === "`") {
      let k = i;
      while (k < n && text[k] === "`") k++;
      const run = k - i;
      // The closing run: the same length exactly, before the paragraph's end (a blank line, found once per
      // paragraph). A matched pair is passed over whole; an opener with no closer scans to the paragraph's end, and a
      // paragraph of length L holds at most about sqrt(2L) such openers (each a different length), so the pass is
      // O(L * sqrt(L)) at worst and linear for any text people write.
      if (k >= paraEnd) {
        const blank = text.indexOf("\n\n", k);
        paraEnd = blank < 0 ? n : blank;
      }
      let close = -1;
      let at = k;
      while (at < paraEnd) {
        const next = text.indexOf("`", at);
        if (next < 0 || next >= paraEnd) break;
        let m = next;
        while (m < n && text[m] === "`") m++;
        if (m - next === run) {
          close = m;
          break;
        }
        at = m;
      }
      if (close > 0) {
        out.push({ start: i, end: close });
        i = close;
        lineStart = false;
        continue;
      }
      i = k;
      lineStart = false;
      continue;
    }
    lineStart = c === "\n";
    i++;
  }
  return out;
}

/** Whether `at` falls inside one of `spans` (sorted, as `codeSpans` gives them). */
export function within(spans: Span[], at: number): boolean {
  let lo = 0;
  let hi = spans.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const s = spans[mid]!;
    if (at < s.start) hi = mid - 1;
    else if (at >= s.end) lo = mid + 1;
    else return true;
  }
  return false;
}

export interface FoundId extends Span {
  id: string;
  kind: EntityKind;
}

/**
 * The entity ids in `text` that are not code, in order, at most `cap`. `only`: only those inside this span (a paste's
 * part of a longer text, whose code is read from the whole).
 */
export function findIds(text: string, opts: { cap?: number; only?: Span; skipCode?: boolean } = {}): FoundId[] {
  const cap = opts.cap ?? Infinity;
  const code = opts.skipCode === false ? [] : codeSpans(text);
  const out: FoundId[] = [];
  const re = idPattern();
  if (opts.only) re.lastIndex = Math.max(0, opts.only.start);
  for (let m = re.exec(text); m && out.length < cap; m = re.exec(text)) {
    const start = m.index;
    const end = start + m[0].length;
    if (opts.only && end > opts.only.end) break;
    if (within(code, start)) continue;
    out.push({ id: m[0], kind: kindOfId(m[0])!, start, end });
  }
  return out;
}

/** The tools whose call makes or names an entity worth a chip on its line. */
export const CREATING_TOOLS = ["outcome_create", "outcome_propose", "item_file", "thread_create", "discussion_create", "page_create", "ask_raise"] as const;

// A tool's name on its own, or after an MCP prefix (`mcp__pill__item_file`); never the start of a longer name.
const CREATING = new RegExp(`(?:^|[^a-z0-9_]|__)(${CREATING_TOOLS.join("|")})(?![a-z0-9_])`);

const CREATING_SET: ReadonlySet<string> = new Set(CREATING_TOOLS);

/**
 * The creating tool an action is: by its tool id first (`item_file`, `mcp__pill__item_file`, `mcp:pill:item_file`,
 * `pill:item_file`), as the node narrates it (its label then says "Filed task …", which names no tool); else, for an
 * action from before the node said its tool, by the tool its label names (`mcp__pill__item_file`, `item_file: …`).
 * Null for anything else: a tool id that names another tool is never overruled by the words of its line.
 */
export function creatingTool(label: string, toolId?: string | null): (typeof CREATING_TOOLS)[number] | null {
  // A tool id says it alone: a narrated line quotes what it was given ("Searched for item_file"), never a tool.
  if (String(toolId ?? "").trim()) {
    const bare = bareToolId(toolId);
    return CREATING_SET.has(bare) ? (bare as (typeof CREATING_TOOLS)[number]) : null;
  }
  return (CREATING.exec(label)?.[1] as (typeof CREATING_TOOLS)[number] | undefined) ?? null;
}

/** What a creating tool's answer names first, by kind: an item is filed, a thread or a discussion made. */
const MADE_KIND: Record<(typeof CREATING_TOOLS)[number], EntityKind[]> = {
  outcome_create: ["outcome"],
  outcome_propose: ["outcome", "ask"],
  item_file: ["item"],
  thread_create: ["thread"],
  discussion_create: ["thread"],
  page_create: ["page"],
  ask_raise: ["ask"],
};

/**
 * The entities a creating tool's call made or named, from what it returned (and what it was given, for one it named):
 * the ids of the kinds it makes first, then any other, each once, at most `cap`. Never one inside code.
 */
export function createdIds(tool: (typeof CREATING_TOOLS)[number], output: string | null | undefined, input?: unknown, cap = 4): FoundId[] {
  const made = MADE_KIND[tool];
  const words = [output ?? "", typeof input === "string" ? input : input ? JSON.stringify(input) : ""].join("\n");
  const seen = new Set<string>();
  const all = findIds(words, { skipCode: false }).filter((f) => !seen.has(f.id) && seen.add(f.id));
  const first = all.filter((f) => made.includes(f.kind));
  const rest = all.filter((f) => !made.includes(f.kind) && f.start < (output ?? "").length);
  return [...first, ...rest].slice(0, cap);
}

/** One creating tool (`item_file`, …). */
export type CreatingTool = (typeof CREATING_TOOLS)[number];

/** The kinds of entity a creating tool makes (`item_file`: items), first the one it is for. */
export const madeKinds = (tool: CreatingTool): readonly EntityKind[] => MADE_KIND[tool];

/**
 * The chips a Code Mode script's `created_entities` make: each whole entity id once, in order, at most `cap`. The node
 * read them from the script's inner calls, so none waits on the call's detail.
 */
export function madeIds(ids: readonly string[] | null | undefined, cap = 4): FoundId[] {
  const out: FoundId[] = [];
  for (const raw of ids ?? []) {
    const id = String(raw ?? "").trim();
    const kind = kindOfId(id);
    if (!kind || out.some((f) => f.id === id)) continue;
    out.push({ id, kind, start: 0, end: id.length });
    if (out.length >= cap) break;
  }
  return out;
}

/** The first creating tool a Code Mode script called inside it (its `innerTools`), or null. */
export function creatingInside(innerTools: readonly string[] | null | undefined): CreatingTool | null {
  for (const t of innerTools ?? []) {
    const tool = creatingTool("", t);
    if (tool) return tool;
  }
  return null;
}

/** One call a Code Mode script made, as its detail's trace keeps it (`code_mode_calls`). */
export interface ScriptCall {
  toolId: string;
  output?: string;
  input?: unknown;
  error?: string;
  ok?: boolean;
}

/**
 * What a Code Mode script's creating calls made, from its detail's trace (`code_mode_calls`), never a guess:
 * - a creating call that kept its own output: what that output names, as a direct call's (`createdIds`);
 * - a creating call that succeeded and kept none (OpenCode keeps no output per step): the ids of the kind it makes in
 *   the script's own output, kept only where they are no more than such calls of that kind (`{"item":"itm_E"}` after
 *   one `item_file`), and none of that kind where there are more (`{open:[itm_A..D], filed:itm_E}`: an `items_list`
 *   beside it named the rest). Never an id of another kind, one a call's own output named, or `own` (the thread itself);
 * - a call that failed, caught or not, made nothing.
 * With no trace of its calls (a node before CM-1), each creating tool its `innerTools` name counts as one such call.
 * The node reads `created_entities` by the same rule, so a transcript reads the same chips whichever said them.
 */
export function createdInScript(calls: ReadonlyArray<ScriptCall> | null | undefined, output: string | null | undefined, innerTools?: readonly string[] | null, cap = 4, own?: string | null): FoundId[] {
  const out: FoundId[] = [];
  const add = (f: FoundId) => !out.some((x) => x.id === f.id) && f.id !== own && out.length < cap && out.push(f);
  const unnamed = new Map<EntityKind, number>();
  const unnamedCall = (tool: CreatingTool) => {
    for (const kind of MADE_KIND[tool]) unnamed.set(kind, (unnamed.get(kind) ?? 0) + 1);
  };
  let traced = false;
  for (const c of calls ?? []) {
    const tool = creatingTool("", c.toolId);
    if (!tool) continue;
    traced = true;
    if (c.ok === false || String(c.error ?? "").trim()) continue;
    const said = String(c.output ?? "").trim();
    if (said) for (const f of createdIds(tool, said, c.input, cap)) add(f);
    else unnamedCall(tool);
  }
  if (!traced) for (const t of new Set(innerTools ?? [])) {
    const tool = creatingTool("", t);
    if (tool) unnamedCall(tool);
  }
  if (unnamed.size && output) {
    const named = new Set(out.map((f) => f.id));
    const seen = new Set<string>();
    const found = findIds(output, { skipCode: false }).filter((f) => !named.has(f.id) && f.id !== own && !seen.has(f.id) && seen.add(f.id));
    for (const [kind, most] of unnamed) {
      const of = found.filter((f) => f.kind === kind);
      if (of.length > 0 && of.length <= most) for (const f of of) add(f);
    }
  }
  return out;
}

/**
 * Every read of the hub's, by either cache (the resolver's, a hover card's), takes the next number of this one count
 * before it is sent: two answers are ordered by when each was asked, the lower bound of what the hub's answer saw, never
 * by when each came (a read asked earlier can land later) or by the wall clock (it can step back).
 */
let asks = 0;
export function nextAsk(): number {
  return ++asks;
}

/** What the resolver reads: the device's copy (`undefined` when it holds no such row), and the hub, in one batch. */
export interface ResolverSources {
  /** The device's own: `undefined` where it holds none (the hub is asked), `null` for one that is never to resolve. */
  local: (kind: EntityKind, id: string) => Entity | null | undefined;
  remote: (ids: string[]) => Promise<Record<string, Entity | null | undefined>>;
  now?: () => number;
  /** How long an answer is kept, found or not. */
  ttlMs?: number;
  /** How long a read that failed holds its ids back, so a repaint does not ask again at once. */
  failTtlMs?: number;
  /** The most answers kept; the oldest goes first. */
  keepMost?: number;
  /** The number a read takes before it is sent (`nextAsk` when left out). */
  ask?: () => number;
}

/** What the hub last said of an id, and the number of the read that asked it (`nextAsk`). */
export interface Answer {
  entity: Entity | null;
  asked: number;
}

export interface Resolver {
  /**
   * What is known now, without asking: the device's copy, else a kept answer. `null`: known not to resolve (the hub
   * said so). `undefined`: not known, a read that failed included (the hub has not said).
   */
  peek(id: string): Entity | null | undefined;
  /**
   * The newest answer the hub gave for an id, kept past `ttlMs` (at most `keepMost`, the oldest going first): what a
   * chip with no row falls back to. Only answers count: a read that failed leaves the one before it as it was.
   */
  latest(id: string): Answer | undefined;
  /**
   * Every id resolved: the device's copy first, then one read of the hub's for the rest. Never rejects. An answer that
   * lands after one asked later is never kept over it; one for an id forgotten while it was out answers with the read
   * asked since (else what is known now).
   */
  resolve(ids: string[]): Promise<Map<string, Entity>>;
  /**
   * Forgets what is kept of one id (its newest answer too), and any read of it still out: the next `resolve` asks the
   * hub again. A read sent before is never kept when it comes back: whoever waits on it gets the read asked since.
   */
  forget(id: string): void;
  /** Forgets every kept answer. */
  reset(): void;
  /** How many reads of the hub's were made (for the tests). */
  readonly reads: number;
}

export function createResolver(src: ResolverSources): Resolver {
  const now = src.now ?? (() => Date.now());
  const ttl = src.ttlMs ?? 60_000;
  const failTtl = src.failTtlMs ?? 15_000;
  const ask = src.ask ?? nextAsk;
  // `failed`: a read that failed, kept only to hold its id back from another read for a moment; it says nothing.
  type Kept = { at: number; entity: Entity | null; ttl: number; failed?: boolean };
  const kept = new Map<string, Kept>();
  const last = new Map<string, Answer>();
  const keepMost = src.keepMost ?? 2000;
  const keepIn = <V>(m: Map<string, V>, id: string, v: V) => {
    m.delete(id);
    m.set(id, v);
    if (m.size > keepMost) m.delete(m.keys().next().value!);
  };
  const asking = new Map<string, Promise<Entity | null>>();
  // Each id's generation, moved on by `forget`: a read sent in an older one is not kept, nor taken as the read out.
  const gen = new Map<string, number>();
  let reads = 0;
  const fromLocal = (id: string): Entity | null | undefined => {
    const kind = kindOfId(id);
    if (!kind) return null;
    return src.local(kind, id);
  };
  const fresh = (id: string): Kept | undefined => {
    const k = kept.get(id);
    if (!k) return undefined;
    if (now() - k.at > k.ttl) {
      kept.delete(id);
      return undefined;
    }
    return k;
  };
  const fromKept = (id: string): Entity | null | undefined => {
    const k = fresh(id);
    return k && !k.failed ? k.entity : undefined;
  };
  const peek = (id: string) => {
    if (!kindOfId(id)) return null;
    const here = fromLocal(id);
    return here === undefined ? fromKept(id) : here;
  };
  /** A read's answer for one id (`got` null: the read failed), kept unless a read asked later already answered. */
  const land = (id: string, asked: number, got: Record<string, Entity | null | undefined> | null): Entity | null => {
    const before = last.get(id);
    if (before && before.asked > asked) return before.entity;
    // A failed read is held back only briefly: a paste a little later asks again. It is no answer: what draws the id
    // still takes it as not known, and the newest answer stays as it was.
    if (got === null) {
      keepIn(kept, id, { at: now(), entity: null, ttl: failTtl, failed: true });
      return null;
    }
    const e = got[id];
    const entity = e && typeof e === "object" && e.id === id ? e : null;
    keepIn(kept, id, { at: now(), entity, ttl });
    keepIn(last, id, { entity, asked });
    return entity;
  };
  return {
    peek,
    latest(id) {
      return kindOfId(id) ? last.get(id) : undefined;
    },
    get reads() {
      return reads;
    },
    forget(id) {
      gen.set(id, (gen.get(id) ?? 0) + 1);
      kept.delete(id);
      last.delete(id);
      asking.delete(id);
    },
    reset() {
      kept.clear();
      last.clear();
    },
    async resolve(ids) {
      const out = new Map<string, Entity>();
      const misses: string[] = [];
      const waits: Array<Promise<void>> = [];
      for (const id of new Set(ids)) {
        const known = peek(id);
        if (known) out.set(id, known);
        else if (known === null) continue;
        else if (asking.has(id)) waits.push(asking.get(id)!.then((e) => void (e && out.set(id, e))));
        else if (fresh(id)?.failed) continue;
        else misses.push(id);
      }
      if (misses.length) {
        reads++;
        const asked = ask();
        const batch = src.remote(misses).then(
          (got) => got ?? {},
          () => null,
        );
        for (const id of misses) {
          const g = gen.get(id) ?? 0;
          const one: Promise<Entity | null> = batch.then((got) => {
            if (asking.get(id) === one) asking.delete(id);
            // Forgotten while it was out: what it says is from before. It answers with the read asked since (still out),
            // else what is known now, so whoever waits on it sees what the id is now, not what it was.
            if ((gen.get(id) ?? 0) !== g) return asking.get(id) ?? peek(id) ?? null;
            return land(id, asked, got);
          });
          asking.set(id, one);
          waits.push(one.then((e) => void (e && out.set(id, e))));
        }
      }
      await Promise.all(waits);
      return out;
    },
  };
}

/** Ids in reads of at most `most` each, all asked at once; one refused fails the whole answer (asked again later). */
export async function inBatches<T>(ids: string[], most: number, ask: (batch: string[]) => Promise<Record<string, T>>): Promise<Record<string, T>> {
  const batches: string[][] = [];
  for (let i = 0; i < ids.length; i += most) batches.push(ids.slice(i, i + most));
  const got = await Promise.all(batches.map(ask));
  return Object.assign({}, ...got);
}
