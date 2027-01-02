// A message is sent the moment Send is pressed. The hub keeps every message in its thread's queue until it hands it
// to the turn that takes it, and the transcript has it only once the node writes it there: a message to a thread no
// turn is running in was drawn as "Queued" for that hop, the first message of a new thread above all, and one handed
// from the queue to a turn was drawn nowhere until its copy came. Here each is drawn as sent, at the end of the
// thread, until the transcript's own copy of it comes. One at the head of an idle thread's queue waits for nothing but
// the hub, and stays drawn so while the hub starts its turn, for minutes if need be (`RESTS_MS`); one that waits for something else (a turn
// before it, a slot, an ask, its machine) is the queue's to show again within a few seconds. Words given to the running
// turn (a steer) are drawn the same way from the moment Send is pressed, and kept while the turn runs: the node may hold
// them until the action in progress returns. A steer not in the transcript yet outlives the thread being drawn again
// (another tab, a reload: kept in the tab's session storage), and is never let go of, nor matched to a transcript copy,
// while the thread's row or its transcript is still being read. One the hub puts back in the queue (it never reached its
// turn) is the queue's message from then on, as soon as the queue holds it, the transcript read or not: steers held back
// together come back as one message, their words joined.

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { FENCE, mayCarryAttached, readAttached, splitDescriptors } from "../attach/format";
import { blocksOf, piecesOf } from "../attach/userText";
import type { SentFile } from "../attach/format";
import type { Turn } from "./blocks";
import type { LinkWord } from "../shell/link";
import { hidePastes } from "./sentPaste";
import { SELF_SENT, summarizeSystemMessage, templateSummary } from "./systemMessage";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";

export interface Pending {
  id: string;
  thread: string;
  text: string;
  mentions: Row[];
  at: number;
  /**
   * Where the transcript stood when it was first drawn (-1 until then; 0 for a new thread's first message, which nothing
   * comes before): its last seq. Its copy is a message of the same words after it, whatever the window holds or drops
   * before it (P2-2).
   */
  since: number;
  /** The turns with no seq it was drawn beside (made-up keys, as tests write them): none of them is its copy. */
  seenKeys?: Set<string>;
  /** The transcript message that is its copy, once found: no other drawn message takes it. */
  copy?: string;
  /** Its id in the hub's queue, once it is seen there. */
  qid?: string;
  /** A turn has taken it, or was running once it was drawn: it is on its way to the transcript. */
  taken?: boolean;
  /**
   * Given to the running turn (a steer), never in the queue: kept while a turn runs, however long the node holds it
   * for the action in progress, and never matched to a queued message of the same words, but for the one the hub puts
   * back (`folded-`/`failed-`, the member's, put back no earlier than it was sent): it is no steer from then on, but
   * that queued message's bubble (one put back with others held back beside it, the oldest one's).
   */
  steer?: boolean;
  /**
   * Sent with what it carries (comments, references, files listed after the words, or placed among them as chips): its
   * copy is its words with the list the hub writes after them, each chip written in as the link it is shown as
   * (`carriedKey`), and its place in the queue the same message in the hub's words. Also whether its `pill-attached`
   * block is the hub's, as its copy will say (`attached`, #44299 N6) and the bubble drawn for it reads it
   * (`mayCarryAttached`): true for one this device sent with what it carries, false for its plain sends (a block typed in them is words), and a queued row's own where it
   * stands for one (`handed`, the queue's head a turn `takes`, the one it `took`). Unset: a row from a hub that says
   * nothing, read by who sent it.
   */
  attached?: boolean;
  /** The channel the queued message it stands for came in on (`via`): its words are its sender's, drawn as written. */
  via?: string;
  /** Who queued the message it stands for (the queue row's `by`): none for this device's own sends. */
  by?: Row | null;
  /**
   * The first message of a thread opened for it at once, sent with what it carries (`sentCarrying`): the hub writes
   * the parts placed among its words into them, so its copy is not known by its words. The thread holds no other
   * message of the member's yet: the first of theirs carrying a list in its queue is its (its words, as the hub wrote
   * them, from then on), or failing that the first in its transcript.
   */
  first?: boolean;
  /** What is drawn for it until its copy comes, when that is not its words: what it carries listed after them. */
  shown?: string;
  /**
   * The id of the command that sent it (`first`): the hub names each member's queued message with the command it came
   * with (`sent_with`), so its own row is known by that, never by what it carries alone.
   */
  cmd?: string;
  /**
   * At the head of an idle thread's queue, waiting for nothing but the hub to start its turn, as far as is known: drawn
   * as sent meanwhile, for `RESTS_MS` at most, neither settled nor given up.
   */
  held?: boolean;
  /**
   * Its row in the queue is still this device's own (`local`): the hub has not said it has it, the line down or slow.
   * Drawn as sent for as long as that lasts: nothing of the hub's holds it, so there is no queue to show it in.
   */
  local?: boolean;
  /** When it was last `held`, once it is no more: how long it is still drawn runs from then, not from when it was sent. */
  from?: number;
}

/** How long a message that waits for more than the hub is drawn as sent: then the queue shows it, as queued. */
export const SETTLE_MS = 15_000;
/**
 * How long after it was queued a message at the head of an idle thread's queue still counts as on its way to a turn. The
 * hub may keep one there for reasons the row does not say: past this it is always the queue's to show, where it can be
 * edited or removed.
 */
export const RESTS_MS = 10 * 60_000;
/** How long a message a turn took is drawn as sent with no copy of it come. */
const GIVE_UP_MS = 120_000;

/** Where the tab keeps the steers not in their transcripts yet, so a reload draws them again. */
const KEPT_KEY = "pill.pending-steers.v1";
/** The longest a kept steer is drawn again after a reload: older ones are long settled, one way or another. */
const KEPT_MS = 6 * 60 * 60_000;

/** The tab's session storage, where there is one (none under Node, or where the browser refuses it). */
function storage(): Storage | null {
  try {
    return (globalThis as { sessionStorage?: Storage }).sessionStorage ?? null;
  } catch {
    return null;
  }
}

/** The steers kept from before a reload: each drawn again as it was, under a new id. */
function keptSteers(): Pending[] {
  const store = storage();
  if (!store) return [];
  try {
    const raw = JSON.parse(store.getItem(KEPT_KEY) ?? "[]") as unknown;
    if (!Array.isArray(raw)) return [];
    const now = Date.now();
    const out: Pending[] = [];
    for (const k of raw as Partial<Pending>[]) {
      if (typeof k?.thread !== "string" || typeof k.text !== "string" || typeof k.at !== "number" || now - k.at > KEPT_MS) continue;
      out.push({
        id: `pnd${++n}`,
        thread: k.thread,
        text: k.text,
        mentions: Array.isArray(k.mentions) ? k.mentions : [],
        at: k.at,
        since: typeof k.since === "number" ? k.since : -1,
        taken: true,
        steer: true,
        ...(typeof k.attached === "boolean" ? { attached: k.attached } : {}),
      });
    }
    return out;
  } catch {
    return [];
  }
}

/** Keeps the steers not in their transcripts yet in the tab's session storage. */
function keepSteers(xs: Pending[]): void {
  const store = storage();
  if (!store) return;
  const steers = xs
    .filter((x) => x.steer && !x.copy)
    .map(({ thread, text, mentions, at, since, attached }) => ({ thread, text, mentions, at, since, ...(typeof attached === "boolean" ? { attached } : {}) }));
  try {
    if (steers.length) store.setItem(KEPT_KEY, JSON.stringify(steers));
    else store.removeItem(KEPT_KEY);
  } catch {
    // Full, or refused: the steers are drawn as before, for as long as the page is.
  }
}

let n = 0;
const [all, setAllNow] = createSignal<Pending[]>(keptSteers(), { ownedWrite: true });
/** Every change to what is drawn as sent: the steers among it are kept for a reload. */
const setAll = (change: (xs: Pending[]) => Pending[]) =>
  setAllNow((xs) => {
    const next = change(xs);
    keepSteers(next);
    return next;
  });
// Wakes the threads' drawing at the next moment one of these settles or gives up.
const [tick, setTick] = createSignal(0, { ownedWrite: true });
let timer: ReturnType<typeof setTimeout> | undefined;
let due = Infinity;

/**
 * A queued message as last drawn: its words and tags, when it was first seen here and when it was queued, the kind of
 * who queued it (`by`), and who sent it and whether the hub wrote its block (`sent`), for a bubble drawn for it once a
 * turn takes it (#44299 P1-2).
 */
interface Seen {
  text: string;
  mentions: Row[];
  first: number;
  /** When it was queued, by the queue row's own clock (`at`; 0: it does not say). */
  queuedAt: number;
  /** When the turn the hub said took it began, once seen so (`turnSince`): its copy is not written before that. */
  taken?: number;
  by?: string;
  sent?: Provenance;
  /** The device's own copy of one sent with what it carries (`carriedCopy`): in the composer's words, not the hub's. */
  carried?: boolean;
  /** The transcript shows it already, by the turn that failed on it (`in_transcript`): the next writes no copy of it. */
  inTranscript?: boolean;
  /** A turn was seen to take it, or may have (`taking`). */
  ran?: boolean;
  /** When the hub was first seen to have it, where this device had it alone before (`local`). */
  acked?: number;
  /** This device's own, the hub not said to have it. */
  local?: boolean;
  /** When it was first seen still queued with that turn over: the turn never reached it, or the queue is behind. */
  over?: number;
}
/** Who sent a queued message and whether the hub wrote its block: what the bubble drawn for it reads its words by. */
type Provenance = Pick<Pending, "via" | "by" | "attached">;
/**
 * A queued row's `Provenance`, as it says it: a channel named, who queued it, the hub's mark. The device's own copy of one
 * sent with what it carries (`carriedCopy`) reads as the hub's row will: its block, once written, is the hub's.
 */
function provenanceOf(q: Row): Provenance {
  return {
    ...(typeof q.via === "string" && q.via.trim().length > 0 ? { via: q.via } : {}),
    ...(q.by && typeof q.by === "object" ? { by: q.by as Row } : {}),
    ...(typeof q.attached === "boolean" ? { attached: q.attached } : carriedCopy(q) ? { attached: true } : {}),
  };
}
/**
 * Who sent a message drawn here, as what its words may carry is asked (`mayCarryInline`, `mayCarryBrief`, …): never the
 * message itself, whose `from` is a time (when it was last held), which they would read as a sender that is none and
 * draw its chips as the tokens they are written as.
 */
export const saidBy = (p: Provenance): Provenance & { kind: "me" } => ({ via: p.via, by: p.by, attached: p.attached, kind: "me" });
/** Each thread's queue as last drawn: its messages by id, with when each was first seen. */
const seen = new Map<string, Map<string, Seen>>();
/** Queued messages taken back here (removed, edited back into the composer, or refused): not handed to any turn. */
const dropped = new Set<string>();
/**
 * Messages queued from here, by their command's id: the device's copy holds each under that id until the hub's row
 * holds it under the hub's own. Only these change id; any other message that leaves the queue was handed on. The sync
 * layer marks each such copy in the queue itself (`local`, worked out again from its kept outbox after a reload), and
 * the composer says each id it sends too.
 */
const predicted = new Set<string>();
/** A transcript message taken as the copy of a message drawn here: by a steer, or for the hub's queued message `qid`. */
interface Claim {
  steer: boolean;
  /** The queued message it is the copy of, by the hub's id; none for a steer, or where only the device's id is known. */
  qid?: string;
  /** That message's words in the queue then, where known: reworded there since, the message is not in the transcript. */
  text?: string;
}
/** Each thread's transcript messages already taken as the copy of a message drawn here that is gone now. */
const consumed = new Map<string, Map<string, Claim>>();
/**
 * Each thread's queued messages, by the hub's id, whose copies the transcript has while the queue still lists them. The
 * hub may say a message left the queue long after its turn wrote it, even after that turn ended: one of these is never
 * listed as queued nor drawn as sent again, however long that takes. Kept while the queue lists it, with its words there
 * then: a message still waiting may be reworded, or joined by another, under the same id.
 */
const delivered = new Map<string, Map<string, string>>();
/** When each of a thread's last messages was first seen on this device: a copy is ahead of its queue only for a beat. */
const firstSeen = new Map<string, Map<string, number>>();
/** How long a message's copy may be in the transcript while the queue still lists it (the queue a beat behind). */
export const AHEAD_MS = 3_000;
/** How far the clock a copy is stamped by may run behind the one its message was queued by (the hub's, or this device's). */
const COPY_SKEW_MS = 10_000;
/** How far those clocks may run apart where more than the clocks tells whose a copy is (`takenCopy`, `answeredFor`). */
const NEAR_SKEW_MS = 2_000;
/** How many of a thread's last turns a queued message's copy is looked for among, and their first sights kept. */
const RECENT = 16;
/** Where a thread's transcript stood at the first look at it, once read: what is after it came while this device watched. */
const opened = new Map<string, Pick<Pending, "since" | "seenKeys">>();
/** Where a thread's transcript stood at the last look at it, once read. */
const stood = new Map<string, Pick<Pending, "since" | "seenKeys">>();
/**
 * A turn the hub said took a queued message: when it began (`turnSince`), and where the transcript stood just before.
 * `open`: the messages that had come while this device watched, whose turns were not over then: the row says a turn
 * runs a little after the transcript has it, and only one runs at a time, so each is of that turn.
 */
interface Taking extends Pick<Pending, "since" | "seenKeys"> {
  began: number;
  open: Set<string>;
}
/** Each thread's queued messages seen taken by a turn, by id: the last few, kept past the queue letting go of them. */
const takings = new Map<string, Map<string, Taking>>();
/**
 * Each thread's queued messages seen to wait with a copy of their words already in the transcript (a turn of another
 * message ran, or a bubble here stood for it): that copy is an earlier message's, never proof they were answered.
 */
const waited = new Map<string, Set<string>>();
/** The head of a thread's queue, answered already as far as the transcript tells, and until when it is held so. */
const answered = new Map<string, { id: string; text: string; until: number }>();
/**
 * Queued messages seen to wait for more than the hub (behind another one, for a slot, with the thread parked), or still
 * queued once a turn that took them was over: each may rest there until someone acts, so none is drawn as on its way
 * again before a turn takes it. By thread and id (`restKey`), and kept once the thread is no longer drawn: its row does
 * not say so.
 */
const rested = new Set<string>();
const restKey = (thread: string, id: string) => `${thread} ${id}`;
/** The most ids `predicted`, `dropped` and `rested` keep: the oldest are long settled. */
const KEPT = 500;
const keep = (set: Set<string>, id: string) => {
  set.delete(id);
  set.add(id);
  if (set.size > KEPT) set.delete(set.values().next().value!);
};

const textOf = (q: Row) => (typeof q.text === "string" ? q.text : "");
/** Whether a queued message is a member's own (drawn as theirs, at the end of the thread). */
const byMember = (q: Row) => (q.by as Row | null | undefined)?.kind === "member";
/**
 * Who queued a message, by the kind its `by` names: the hub (a check-in, a wake, "What happened:"), another thread
 * (`thread_send`), a routine or a view (a Sidebar Page's send). None of theirs is ever drawn as sent: its copy is the
 * hub's or an agent's row, never the member's. One whose `by` is not said (a queue from before it was) is drawn as it
 * always was.
 */
const OTHERS = new Set(["hub", "thread", "routine", "page"]);
const kindOf = (q: Row): string | undefined => {
  const k = (q.by as Row | null | undefined)?.kind;
  return typeof k === "string" ? k : undefined;
};
const byOther = (kind: string | undefined) => !!kind && OTHERS.has(kind);
/** A message's turn in the transcript: the member's, the hub's (`sys`) or another agent's (`agent`). */
const isMessage = (t: Turn): t is Extract<Turn, { kind: "me" | "sys" | "agent" }> => t.kind === "me" || t.kind === "sys" || t.kind === "agent";
const seqOf = (key: string): number | null => {
  const m = /^[msty](\d+)$/.exec(key);
  return m ? Number(m[1]) : null;
};
/** Whether a thread's transcript is read, as its window says (`turns`: how many it draws): `pendingFor`'s `ready`. */
export const transcriptRead = (w: { failed?: unknown; loading: boolean } | undefined, turns: number): boolean => !!w && !w.failed && !(w.loading && turns === 0);

/** Where the transcript stands: its last seq, and the turns that have none. */
function markOf(turns: Turn[]): { since: number; seenKeys?: Set<string> } {
  let since = 0;
  let keys: Set<string> | undefined;
  for (const t of turns) {
    const s = seqOf(t.key);
    if (s !== null) since = Math.max(since, s);
    else (keys ??= new Set()).add(t.key);
  }
  return keys ? { since, seenKeys: keys } : { since };
}
/** Whether a transcript turn came after a message was first drawn. */
const after = (t: Turn, x: Pick<Pending, "since" | "seenKeys">) => {
  const s = seqOf(t.key);
  return s !== null ? s > x.since : !x.seenKeys?.has(t.key);
};
/**
 * Whether a transcript message is in the words of a message drawn here: the same words, or for one sent with what it
 * carries, its words with the list the hub writes after them, or the hub's words of them, each chip placed among them
 * written in as the link it is shown as (`carriedKey`). `may`: whether a list or block at its end may be the hub's
 * (`mayCarryAttached`); one that may carry none is no copy of a message sent with what it carries, but in its very words.
 */
const inWords = (text: string, x: Pending, may: boolean) =>
  text === x.text || (!!x.attached && may && (text.startsWith(`${x.text.trim()}\n\nAttached:\n`) || sameCarried(text, x.text)));
/**
 * A message's words as the same message reads whoever wrote them: what the hub lists after them (`Attached:` and its
 * block) left out, and each part placed among them (an upload, a reference, a file on a node) by what it names, as the
 * composer's token (`[[pill:att:…]]`) and the hub's link for it (`![name (id)](pill-att://id)`) both read. A message
 * sent with chips in place is queued and written to the transcript in the hub's words (`render_with`): this is how the
 * bubble drawn at Send, in the composer's, knows its place in the queue and its copy (#24966). It reads the block of
 * whatever words it is given: only ever those of a message that may carry one (each `sameCarried` asks
 * `mayCarryAttached` first), never a block a channel's sender wrote.
 */
export function carriedKey(text: string): string {
  const hit = keys.get(text);
  if (hit !== undefined) return hit;
  let out = "";
  for (const b of blocksOf((readAttached(text)?.words ?? text).trim())) {
    if (b.t === "code") {
      out += `\u0000code:${b.lang}\n${b.s}\u0000`;
      continue;
    }
    out += "\u0000text:";
    for (const p of piecesOf(b.s)) {
      if (p.t === "text") out += p.s;
      else if (p.t === "code") out += `\u0001code:${p.s}\u0001`;
      // The hub's link reads its path back from after the machine's name (`pill-file://node/path`): no leading `/`.
      else if (p.t === "file") out += `\u0001file:${p.node}:${p.path.replace(/^\/+/, "")}\u0001`;
      // An entry of the vault by its name, which the token and the link both carry; what it is called may differ.
      else if (p.t === "vault") out += `\u0001vault:${p.name}\u0001`;
      else out += `\u0001${p.t}:${p.id}\u0001`;
    }
  }
  keys.set(text, out);
  if (keys.size > KEYS_KEPT) keys.delete(keys.keys().next().value!);
  return out;
}
/** The keys worked out last (each message's words are read again on every drawing): the newest few hundred kept. */
const keys = new Map<string, string>();
const KEYS_KEPT = 400;
/**
 * Whether two messages' words are the same message sent with what it carries, one in the hub's words (`carriedKey`): asked
 * only of a message that may carry a block (`mayCarryAttached`).
 */
const sameCarried = (a: string, b: string) => !!a.trim() && !!b.trim() && carriedKey(a) === carriedKey(b);
/** Whether a queued message is the one a message drawn here stands for, by its words: the same, or the hub's of them. */
const sameQueued = (q: Row, x: Pending) => {
  const text = textOf(q);
  return text === x.text || (!!x.attached && mayCarryAttached(q) && sameCarried(text, x.text));
};
/** A queued message that is the device's own copy of one sent with what it carries (`predict.ts`): in the composer's words. */
const carriedCopy = (q: Row) => q.local === true && q.carries === true;
// Only a message that may carry a block (`mayCarryAttached`) is a first message sent with what it carries: one that
// came in on a channel with such a block written into it is never taken for the member's.
const sameWords = (t: Extract<Turn, { kind: "me" }>, x: Pending) => inWords(t.text, x, mayCarryAttached(t)) || (!!x.first && mayCarryAttached(t) && !!readAttached(t.text));
/**
 * Whether a queued message is one the hub put back: a steer that never reached its turn (`folded-`), or a message
 * whose turn failed before its harness answered (`failed-`). Each waits under an id of the hub's own, in the words sent.
 */
const putBack = (id: string) => id.startsWith("folded-") || id.startsWith("failed-");
/**
 * Whether the hub holds the message a turn failed on, put back before its harness answered (`failed-`): it runs that one
 * again itself once what refused it is over (an account signed in again), so nobody need send it a second time.
 */
export const heldFailed = (row: Row | null | undefined): boolean => ((row?.queued as Row[] | null | undefined) ?? []).some((q) => String(q.id).startsWith("failed-"));
/**
 * Whether the transcript shows a queued message already (`in_transcript`: put back once the turn that wrote it there
 * failed). The turn that takes it again writes no copy, so none is looked for, no bubble stands for it, and it is no
 * other message's of the same words: the queue lists it until that turn takes it.
 */
const shownAlready = (q: Row) => q.in_transcript === true;
/** How the hub joins the words of steers it puts back together (`fold_runs`). */
const JOIN = "\n\n";
/** A `pill-attached` block as the hub writes it (its body on one line), ending the words or a joined message's part. */
const BLOCK = new RegExp(`(?:^|\\n)\`\`\`${FENCE}\\n[^\\n]*\\n\`\`\`(?=\\n\\n|$)`, "g");
/** How many times `runWords` may read a message's words as what they name (`carriedKey`), for each steer of the run. */
const READS = 4;
/** What the composer's token for a chip begins with, and what the hub's link in its place does (`chip_words`). */
const TOKEN = "[[pill:";
const LINKS = ["[", "!["];
/**
 * Whether a message with chips placed among its words may begin at `off` in the hub's: its words up to the first chip
 * are there as they were typed, then that chip's link. Asked before the words are read as what they name.
 */
function mayBegin(text: string, off: number, words: string): boolean {
  // A token in a long paste is the paste's own words: the hub writes no link in its place.
  const chip = hidePastes(words).indexOf(TOKEN);
  if (chip < 0) return text.startsWith(words, off);
  return text.startsWith(words.slice(0, chip), off) && LINKS.some((l) => text.startsWith(l, off + chip));
}
/**
 * Whether a put-back message is in the words of a run of steers, in order: one steer alone is its words; steers held
 * back unsent one after another are put back as one message, their words joined by a blank line. A steer sent with what
 * it carries ends with the block the hub always writes after it, so where it ends is only ever looked for there, never
 * at each blank line of a long paste (each reading the words again, for seconds on the page's one thread). One listed
 * after its words with no block runs to whichever blank line the rest begins at.
 *
 * Another's words may follow one sent with what it carries: the hub joins a peer's steer held back after it into the
 * same message. The run's last is known all the same, where its block ends, and the next of the run is looked for at each
 * later blank line, by its first words before anything more is read (`mayBegin`).
 *
 * Words are read as what they name `READS` times for each steer of the run at most: a message of hundreds of blocks
 * that begins as a steer does is given up on, never read again to the end of each.
 *
 * Each (steer, place in the words) that cannot begin the rest of the run is noted once it fails, and never tried again:
 * many steers alike, each sent with what it carries, could otherwise try every way of splitting the words between
 * their lists, without end on the page's one thread (#5465 m1, probe P6).
 *
 * Asked only of what the hub put back as the member's own from the app (`backs`). That does not make every list in it the
 * hub's: another agent's plain steer joined to the member's comes in a row marked the member's too (`plain_by`, the
 * hub's `steer.rs`), with whatever block that agent typed. So a match here says only which bubble stands for the row,
 * never that a block in it may be read: that is the row's own mark (`provenanceOf`, `joined_attached`: `attached` only
 * where each steer joined was), which the bubble takes with the words.
 */
function runWords(text: string, run: Pending[]): boolean {
  const failed = new Set<number>();
  let reads = READS * run.length;
  let blocks: number[] | undefined;
  /** Where each block in the words ends. */
  const ends = () => (blocks ??= [...text.matchAll(BLOCK)].map((m) => m.index + m[0].length));
  /** For each steer, the first place it was looked for from and found nowhere after. */
  const nowhere: number[] = [];
  /** Whether the run goes on from steer `i` at a blank line at `at` or after it, another's words before that skipped. */
  const later = (i: number, at: number): boolean => {
    const until = nowhere[i] ?? Infinity;
    for (let b = text.indexOf(JOIN, at); b >= 0 && b < until; b = text.indexOf(JOIN, b + 1)) if (from(i, b + JOIN.length)) return true;
    nowhere[i] = Math.min(until, at);
    return false;
  };
  const from = (i: number, off: number): boolean => {
    const x = run[i];
    if (!x) return false;
    const last = i === run.length - 1;
    if (last && text.slice(off) === x.text) return true;
    const key = i * (text.length + 1) + off;
    if (failed.has(key)) return false;
    const next = off + x.text.length;
    if (!last && text.startsWith(x.text, off) && text.startsWith(JOIN, next) && from(i + 1, next + JOIN.length)) return true;
    if (x.attached) {
      /** Whether the rest of the run comes after this steer, were it to end at `at`. */
      const then = (at: number) => last || later(i + 1, at);
      const words = x.text.trim();
      const head = `${words}\n\nAttached:\n`;
      if (text.startsWith(head, off)) {
        const list = off + head.length;
        if (then(ends().find((at) => at > list) ?? list)) return true;
      }
      // One with chips placed among its words is in the hub's words (`carriedKey`), read as what they name.
      if (reads > 0 && mayBegin(text, off, words) && ends().some((at) => at > off && reads-- > 0 && sameCarried(text.slice(off, at), x.text) && then(at))) return true;
    }
    failed.add(key);
    return false;
  };
  return from(0, 0);
}

/**
 * Whether a message to the thread goes to a turn at once: none of its turns runs or waits for room, it is not parked,
 * the machine it runs on is not away, and no open ask of its own blocks it. Otherwise the message waits in the queue,
 * and is drawn there. A settled (archived) thread the member writes in comes back with the message and takes it at
 * once, but for one of an archived project (`projectArchived`), which stays settled and refuses it, and one still
 * holding messages from before it was settled (`queued`, how many the hub's row of it holds, `hubHolds`): settling keeps
 * the queue, and the turn it comes back to takes the oldest of those first, so the new message waits behind them.
 */
export function takesNow(state: string, thread: string, asks: Row[], away = false, projectArchived = false, queued = 0): boolean {
  if (away || state === "running" || state === "queued" || state === "parked") return false;
  if (state === "archived" && (projectArchived || queued > 0)) return false;
  return !blockedByAsk(thread, asks);
}

/** How many messages the hub holds in a thread's queue: never this device's own it has not said it has (`local`). */
export const hubHolds = (queued: Row[]): number => queued.filter((q) => q.local !== true).length;

/** Whether an open ask of the thread's own blocks it: no turn of it starts until that ask is answered. */
export function blockedByAsk(thread: string, asks: Row[]): boolean {
  return asks.some((a) => a.thread === thread && a.blocking === true);
}

/**
 * The queued message a thread's running turn takes, or may be taking (the record's `Thread::may_take`): the one the
 * hub said it handed (`turn_message`), or, while the hub has not said yet (`turn_unsaid`), the head of the queue.
 * None out of running.
 */
export function turnTakes(row: Row | null | undefined): string | null {
  if (row?.state !== "running") return null;
  const said = typeof row.turn_message === "string" ? row.turn_message : "";
  if (said) return said;
  const head = (row.queued as Row[] | undefined)?.[0]?.id;
  return row.turn_unsaid === true && typeof head === "string" && head ? head : null;
}

/** When the turn a thread runs now began, by the hub's clock (0: none runs, or it is not said). */
export function turnSince(row: Row | null | undefined): number {
  return row?.state === "running" ? Number(row.running_since) || 0 : 0;
}

/**
 * Whether `turnTakes` only guesses, from the head of the queue: the hub has not said what the turn takes, and it may be
 * none of it (a cut turn's carry-on). The hub says so before it sends the node anything, so no copy is that turn's yet.
 */
export function turnUnsaid(row: Row | null | undefined): boolean {
  return row?.state === "running" && !row.turn_message && row.turn_unsaid === true;
}

/** When a thread's last turn ended, where it failed (0: it did not, or none has ended). */
export function turnFailedAt(row: Row | null | undefined): number {
  const last = row?.last_turn as Row | null | undefined;
  return last?.how === "failed" ? Number(last.at) || 0 : 0;
}

/**
 * When a thread's wait for a turn was last cancelled, while any message queued by then still waits and no turn has run
 * since (0: it was not, or the hub is from before it said). Each of those rests until someone acts; one sent after it, and
 * behind them, waits for them.
 */
export function waitCancelledAt(row: Row | null | undefined): number {
  return Number(row?.wait_cancelled_at) || 0;
}

/** Whether the project a thread is in is archived, among the workspace's projects (none, or not read yet: not). */
export function projectArchivedOf(row: Row | null | undefined, projects: Row[]): boolean {
  const id = row?.project;
  return !!id && projects.some((p) => p.id === id && p.state === "archived");
}

/** Whether the machine a thread runs on is away, as the workspace's health says. */
export function awayOf(row: Row | null | undefined, place: Row | null | undefined, health: Row | null | undefined): boolean {
  if (!row?.place || !place) return false;
  return ((health?.places as Row[] | undefined) ?? []).some((h) => h.name === place.name && h.up === false);
}

/**
 * A message just sent to `thread`, while no turn of it runs: drawn as sent from now. `attached`: sent with what it
 * carries (`thread.send_attached`), in place among the words or listed after them: drawn in the composer's words, its
 * chips as chips, and known in the hub's (`carriedKey`). `shown`: its words with what is listed after them
 * (`previewAttached`), drawn until its copy comes, so the bubble is as tall as the copy from the start.
 */
export function sentNow(thread: string, text: string, mentions: Row[], attached = false, shown?: string): string {
  const id = `pnd${++n}`;
  // Counted by the thread when it first draws it (-1 until then): the composer does not hold the transcript.
  // A plain `thread.send` says so (`attached: false`), as its copy will: a block typed in it is words from the start.
  setAll((xs) => [...xs, { id, thread, text, mentions, at: Date.now(), since: -1, attached, ...(shown ? { shown } : {}) }]);
  return id;
}

/**
 * The first message of a thread just opened for it, words alone: drawn as sent from now, as `sentNow`. Nothing is in the
 * thread before it, so its copy is known from the start (`since: 0`): the transcript's first read may hold it already (a
 * slow line, a quick hub), and marked only there it would be taken for an older one, the message drawn twice.
 */
export function sentFirst(thread: string, text: string, mentions: Row[]): string {
  const id = `pnd${++n}`;
  setAll((xs) => [...xs, { id, thread, text, mentions, at: Date.now(), since: 0, attached: false }]);
  return id;
}

/**
 * The first message of a thread just opened for it, sent with what it carries (comments, references, files): drawn as
 * sent from now, `shown` (its words with what it carries, `previewAttached`) until the hub's copy comes. `cmd`: the id
 * of the `thread.send_attached` that sends it, by which its queued row is known (`pendingFor`'s `sentWith`). `since: 0`:
 * as `sentFirst`.
 */
export function sentCarrying(thread: string, text: string, shown: string, mentions: Row[], cmd?: string): string {
  const id = `pnd${++n}`;
  setAll((xs) => [...xs, { id, thread, text, mentions, at: Date.now(), since: 0, attached: true, first: true, shown, ...(cmd ? { cmd } : {}) }]);
  return id;
}

/**
 * Words just given to the running turn (Send while it runs): drawn as sent from now, until the transcript has them.
 * `attached`: sent with what it carries, listed after the words or placed among them as chips: its copy is known by
 * what it names, wherever the hub writes them in (`carriedKey`).
 */
export function steeredNow(thread: string, text: string, mentions: Row[], attached = false): string {
  const id = `pnd${++n}`;
  setAll((xs) => [...xs, { id, thread, text, mentions, at: Date.now(), since: -1, taken: true, steer: true, attached }]);
  return id;
}

/**
 * A steer refused because no turn runs any more, sent as a message instead: the same bubble stands for it, now as a
 * message (`takes`: a turn takes it at once), or it goes, so the queue shows it as queued and it is drawn once.
 */
export function steerResent(id: string, takes: boolean): void {
  if (!takes) return unsent(id);
  setAll((xs) => xs.map((x) => (x.id === id ? { ...x, steer: false, taken: false, at: Date.now() } : x)));
}

/**
 * The threads the member sent into from here once they were there (a follow-up, a steer, a message carrying what it
 * was sent with): never a thread's own first message, sent as the composer makes the thread. Unlike a message drawn as
 * sent, the mark does not lapse with time: one that settled (`SETTLE_MS`), gave up (`GIVE_UP_MS`), or was never drawn
 * (sent with what it carries, or into a thread no longer on screen) still says the thread is in use. Only the most
 * recent 500 threads are kept (`KEPT`, oldest let go first): one sent into that long ago is long past a refusal of its
 * first message, and the hub's `only_if_empty` still keeps it.
 */
const sentInto = new Set<string>();

/** A message sent from here into a thread already there (`sentInto`): every send but the first, which makes it. */
export function sentHere(thread: string): void {
  keep(sentInto, thread);
}

/**
 * Whether a thread made for a first message the hub refused still holds nothing else, so it may go (`thread.remove`):
 * nothing sent into it from here since (`sentHere`), no message drawn as sent there but the refused one
 * (`refused.pending`), nothing in its queue but the refused one's own entry (`refused.cmd`: the device's, under the
 * command's id), nothing in its transcript and no turn. A refusal that comes late, after the member wrote in it again
 * or anything else happened there, leaves it.
 *
 * A row the device does not hold (no longer watched once the member left it, gone already, or never read) holds
 * nothing it knows of beyond what was sent from here: it may go, and the composer asks the hub to remove it only if
 * it is empty (`only_if_empty`), which the hub decides against the thread as it is, so one written in from another
 * device meanwhile stays; and the device's copy draws it gone only while its own row of it holds nothing (`predict.ts`).
 */
export function untouched(thread: string, row: Row | null | undefined, refused: { pending?: string; cmd?: string } = {}): boolean {
  if (sentInto.has(thread)) return false;
  if (all().some((x) => x.thread === thread && x.id !== refused.pending)) return false;
  if (!row) return true;
  const queued = Array.isArray(row.queued) ? (row.queued as Row[]) : [];
  if (queued.some((q) => !refused.cmd || (q.id !== refused.cmd && q.cmd !== refused.cmd))) return false;
  if (Number(row.last_seq) > 0) return false;
  // As the hub's `holds_nothing`: asleep (never run, never settled), no turn, no person's message ever taken.
  return row.state === "asleep" && row.turn == null && row.joined_at == null;
}

/** It was refused, or edited back into the composer: not sent after all. */
export function unsent(id: string): void {
  setAll((xs) => xs.filter((x) => x.id !== id));
}

/**
 * A message just queued from here, by its command's id: the hub's row will hold it under another id. The queue's own
 * mark (`local`) says the same after a reload, or for a send no caller said.
 */
export function predictedHere(id: string): void {
  keep(predicted, id);
}

/**
 * A queued message taken back here (removed, or edited back into the composer), or one queued from here and refused:
 * it is not on its way to a turn.
 */
export function droppedHere(qid: string): void {
  keep(dropped, qid);
  predicted.delete(qid);
  setAll((xs) => xs.filter((x) => x.qid !== qid));
}

/**
 * The commands sending messages that waited on their files (`uploadSend.ts`), until each is answered: the upload's own
 * bubble or strip row draws such a message all that while, so its entry in the queue (the device's own copy, or the
 * hub's named with the command) is neither listed as queued nor drawn as sent beside it.
 */
const [uploading, setUploading] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });

/** A message that waited on its files just sent, by its command's id: drawn by the upload's own until `done` is called. */
export function sentForUpload(cmd: string): () => void {
  setUploading((s) => new Set(s).add(cmd));
  return () =>
    setUploading((s) => {
      if (!s.has(cmd)) return s;
      const next = new Set(s);
      next.delete(cmd);
      return next;
    });
}

/** Whether a queued message is one an upload's own bubble or strip row still draws (`sentForUpload`). */
export function heldForUpload(q: Row): boolean {
  const s = uploading();
  return s.size > 0 && (s.has(String(q.id)) || (typeof q.cmd === "string" && s.has(q.cmd)));
}

/** A thread no longer drawn: what its queue held is not looked back on when it is drawn again. */
export function forget(thread: string): void {
  // The copies taken (`consumed`) are kept: a steer's is never a queued message's, nor one message's another's, after.
  seen.delete(thread);
  delivered.delete(thread);
  firstSeen.delete(thread);
  opened.delete(thread);
  stood.delete(thread);
  takings.delete(thread);
  waited.delete(thread);
  answered.delete(thread);
  inlineSeen.delete(thread);
  handoffs.delete(thread);
}

/** Notes when each of the thread's last messages was first seen here; the ones it no longer holds are let go. */
function noteSeen(thread: string, turns: Turn[], now: number): Map<string, number> {
  const was = firstSeen.get(thread);
  const out = new Map<string, number>();
  // As far back as any caller matches a copy (`inlinePendingFor` reads the last 16): a first sight is never lost early.
  for (const t of turns.slice(-RECENT)) if (isMessage(t)) out.set(t.key, was?.get(t.key) ?? now);
  firstSeen.set(thread, out);
  return out;
}

/** Notes the message the running turn took, as the hub said it, and where the transcript stands (once it is read). */
function noteTaking(thread: string, turns: Turn[], taking: string | null, began: number): void {
  const now = markOf(turns);
  const was = takings.get(thread) ?? new Map<string, Taking>();
  if (taking && began > 0 && was.get(taking)?.began !== began) {
    was.delete(taking);
    const first = opened.get(thread);
    const open = first ? turns.slice(-RECENT).filter((t) => isMessage(t) && after(t, first) && !turnAfter(turns, t).over) : [];
    was.set(taking, { began, open: new Set(open.map((t) => t.key)), ...(stood.get(thread) ?? now) });
    if (was.size > RECENT) was.delete(was.keys().next().value!);
    takings.set(thread, was);
  }
  if (!opened.has(thread)) opened.set(thread, now);
  stood.set(thread, now);
}

/** Notes that a queued message waits beside a copy of its words that is an earlier message's (`waited`). */
function noteWaited(thread: string, id: string): void {
  waited.set(thread, (waited.get(thread) ?? new Set<string>()).add(id));
}

/** The hub's id of the queued message a message drawn here stands for: none while only the device's id is known. */
const hubQid = (x: Pending) => (x.qid && !predicted.has(x.qid) ? x.qid : undefined);

/**
 * Notes that a transcript message is the copy of the hub's queued message `qid`: no other message's from then on. `text`:
 * its words in the queue, where it is still there.
 */
function claimCopy(thread: string, key: string, qid: string, text?: string): void {
  const claims = consumed.get(thread) ?? new Map<string, Claim>();
  claims.set(key, { steer: false, qid, ...(text === undefined ? {} : { text }) });
  consumed.set(thread, claims);
}

/** Notes that a message the queue still lists, in these words, is in the transcript already, as `key` (`delivered`). */
function noteDelivered(thread: string, key: string, qid: string, text: string): void {
  claimCopy(thread, key, qid, text);
  const was = delivered.get(thread) ?? new Map<string, string>();
  was.set(qid, text);
  delivered.set(thread, was);
}

/** The transcript message taken as a queued message's copy, if any (`text`: only in these words, where its are known). */
function claimedBy(thread: string, qid: string, text?: string): string | undefined {
  for (const [key, c] of consumed.get(thread) ?? []) if (c.qid === qid && (text === undefined || c.text === undefined || c.text === text)) return key;
  return undefined;
}

/** The queued message a transcript message was taken as the copy of, if any is known. */
const claimed = (thread: string, key: string): string | undefined => consumed.get(thread)?.get(key)?.qid;

/**
 * Whether a queued message's copy is known to be in the transcript, in the words it has now: noted while the queue
 * listed it, or taken for it (known still once the thread is drawn again). The hub never queues a message again under an
 * id it had.
 */
const alreadyDelivered = (thread: string, qid: string, text: string): boolean => delivered.get(thread)?.get(qid) === text || claimedBy(thread, qid, text) !== undefined;

/**
 * The transcript messages that are, or will be, the copies of steers drawn here: those taken, and for each steer not
 * matched yet the first of its words after it. A steer's copy is the steer's, never a queued message's. A message
 * drawn here that is no steer stands for a queued message, so its copy may well be that message's: it is not excluded,
 * unless `qid` is given and it stands for another queued message, known by the hub's id (its copy is that one's).
 */
function steersCopies(thread: string, turns: Turn[], mine: Pending[], qid?: string): Set<string> {
  const taken = new Set<string>();
  const other = (c: Claim) => c.steer || (qid !== undefined && c.qid !== undefined && c.qid !== qid);
  for (const [k, c] of consumed.get(thread) ?? []) if (other(c)) taken.add(k);
  const all = new Set<string>(consumed.get(thread)?.keys());
  for (const x of mine) if (x.copy) (all.add(x.copy), other({ steer: !!x.steer, qid: hubQid(x) }) && taken.add(x.copy));
  // Each not matched yet will take the first of its words after it that none before it takes, the oldest first (as
  // pendingFor matches them).
  for (const x of mine) {
    if (x.copy || x.since < 0) continue;
    const c = turns.find((t) => t.kind === "me" && !all.has(t.key) && after(t, x) && sameWords(t, x));
    if (c) (all.add(c.key), other({ steer: !!x.steer, qid: hubQid(x) }) && taken.add(c.key));
  }
  return taken;
}

/**
 * Whether a transcript message can be the copy of one queued by `q.by`: the member's lands as theirs, the hub's, a
 * routine's, a view's and the thread's own as a system row, another thread's as that agent's row. One a channel brought in
 * (`via`), or whose sender is not said, may land as any.
 */
function fromSame(t: Turn, q: { by?: unknown; via?: unknown }, thread: string): boolean {
  const by = q.by as Row | null | undefined;
  if (typeof q.via === "string" && q.via.length > 0) return true;
  if (by?.kind === "member") return t.kind === "me";
  if (by?.kind === "hub" || by?.kind === "routine" || by?.kind === "page") return t.kind === "sys";
  if (by?.kind !== "thread" || typeof by.thread !== "string") return true;
  return by.thread === thread ? t.kind !== "agent" : t.kind === "agent" && t.senderThread === by.thread;
}

/**
 * A queued message's copy among the last messages: its words, from its sender (`q`), written no earlier than `at` (when it
 * was queued, or the turn that took it began), no one else's. A message the hub or another thread queued lands as their
 * row (`sys`, `agent`), the member's as theirs. `carried`: the device's own copy of one sent with what it carries
 * (`carriedCopy`), whose copy is the member's in the hub's words (`carriedKey`).
 */
function copyOf(thread: string, turns: Turn[], q: { by?: unknown; via?: unknown }, text: string, at: number, claimed: Set<string>, skew = COPY_SKEW_MS, carried = false): Turn | undefined {
  return turns.slice(-RECENT).find(isCopyOf(thread, q, text, at, claimed, skew, carried));
}

/** Whether a transcript message can be a queued message's copy, as `copyOf` reads it. */
const isCopyOf = (thread: string, q: { by?: unknown; via?: unknown }, text: string, at: number, claimed: Set<string>, skew = COPY_SKEW_MS, carried = false) => (t: Turn) =>
  isMessage(t) && t.at >= at - skew && !claimed.has(t.key) && fromSame(t, q, thread) && (t.text === text || (carried && t.kind === "me" && mayCarryAttached(t) && sameCarried(t.text, text)));

/** The turn a transcript message opened: when it last wrote (`-Infinity`: nothing yet), and whether it is over. */
function turnAfter(turns: Turn[], message: Turn): { last: number; over: boolean } {
  const i = turns.indexOf(message);
  const seq = seqOf(message.key);
  // A turn that said nothing after a message ends on its part before that message.
  for (let j = i - 1; seq !== null && j >= 0; j--) {
    const t = turns[j]!;
    if (t.kind !== "ag") continue;
    if (typeof t.ended === "number" && t.ended > seq) return { last: -Infinity, over: true };
    break;
  }
  let first: Extract<Turn, { kind: "ag" }> | undefined;
  let last = -Infinity;
  for (const t of turns.slice(i + 1)) {
    if (t.kind !== "ag") continue;
    first ??= t;
    // Another turn's part: the one before it is over, said so or not (its node lost).
    if (t.head !== first.head) return { last, over: true };
    last = Math.max(last, t.end);
    if (typeof t.ended === "number") return { last, over: true };
  }
  return { last, over: false };
}

/**
 * The copy of the queued message `id`, taken by the turn that began at `began` (0: not said), among the last messages
 * that can be it (`is`). One written since that turn began is. One written just before, by clocks that may differ, may
 * be an earlier message's of the same words, which this device never saw queued: it is that one's if its turn was over
 * by the time this one began, and this one's if its turn went on well after. Where both are in (the row behind the
 * transcript by a whole turn, the node's clock behind the hub's: the copy of the next message of these words may be
 * stamped after this turn began), the one that came here nearest to when the turn began is, but for one whose turn is
 * known to have been over by then (one that wrote nothing is not). `sure`: known to be its copy, for good; else only as
 * far as can be told yet.
 */
function takenCopy(thread: string, turns: Turn[], id: string, began: number, is: (t: Turn) => boolean): { turn: Turn; sure: boolean } | undefined {
  const found = turns.slice(-RECENT).filter(is);
  if (!(began > 0)) return found[0] && { turn: found[0], sure: true };
  const since = found.find((t) => t.at >= began);
  const taking = takings.get(thread)?.get(id);
  // One that came only once this message was seen taken, or whose turn still ran then, is its copy, whatever the clocks
  // say, and for good: its turn may be over by the next look (a phone woken, a reconnect), the queue still behind.
  const ofTaking = (t: Turn) => taking?.began === began && (after(t, taking) || taking.open.has(t.key));
  const first = opened.get(thread);
  // So is one that came while this device watched, once that turn had begun: the row may say so only after the turn is over.
  // By this device's clock against the hub's, which may run a little apart.
  const came = (t: Turn) => firstSeen.get(thread)?.get(t.key) ?? 0;
  const cameSince = (t: Turn) => !!first && after(t, first) && came(t) >= began - NEAR_SKEW_MS;
  if (since) {
    // One written before, by the clocks, is its copy instead where it came as the turn began and the other only later:
    // the nearest of them. Seen at one moment (a phone woken), nothing but the clocks tells them apart. Never one whose
    // turn was done writing before this one began: that is an earlier message's, however late the real copy came here.
    const off = (t: Turn) => Math.abs(came(t) - began);
    // One that ended with nothing written says not when: it is not known to be done, and the nearest is its copy.
    const done = (t: Turn) => {
      const { last } = turnAfter(turns, t);
      return last > -Infinity && last < began;
    };
    let own = since;
    for (const t of found.slice(0, found.indexOf(since))) if ((ofTaking(t) || cameSince(t)) && !done(t) && off(t) < off(own)) own = t;
    return { turn: own, sure: true };
  }
  // The oldest first: of two messages of the same words, both copies in before the row says the first is taken, the
  // first's is the older one.
  let maybe: Turn | undefined;
  for (const t of found) {
    const { last, over } = turnAfter(turns, t);
    if (last >= began + NEAR_SKEW_MS || ofTaking(t) || cameSince(t)) return { turn: t, sure: true };
    if (!over) maybe = t;
  }
  return maybe && { turn: maybe, sure: false };
}

/**
 * How long yet (ms) the head of the queue, no turn running and nothing keeping one from starting, is held to be answered
 * by `copy`, a copy of its words no other message is known to have: its turn came and went before this device looked,
 * and the queue is behind. Were it still waiting, a turn would take it within a beat. Never one seen to wait beside that
 * copy (`waited`), nor one the hub put back (`putBack`): its turn failed, that copy is the failed turn's, and it may wait
 * until something changes. And not for good: two messages of the same words queued together read the same.
 */
function answeredFor(thread: string, id: string, copy: Turn | undefined, seenAt: Map<string, number>, now: number): number {
  if (!copy || putBack(id) || waited.get(thread)?.has(id)) return 0;
  return Math.max(0, (seenAt.get(copy.key) ?? now) + GIVE_UP_MS - now);
}

/**
 * The key of the reply whose turn began before the message it answers is here. The hub writes a turn's start and then the
 * message the turn took, and the two may come in separate pushes: the reply, a head with nothing under it yet, would stand
 * over the message still drawn as sent, and change places with it a frame later. It is left out until the copy comes (the
 * sender drawn ahead stands for it). Null for a turn that has its message, or has said anything.
 *
 * `due`: the thread's next turn takes one drawn as sent (`sentWait` says `sending` or `starting`). Its row, which says a
 * turn has taken it (`taken`), comes apart from the transcript and may be the later of the two.
 */
export function replyEarly(turns: readonly Turn[], drawn: readonly Pending[], due = false): string | null {
  const reply = turns[turns.length - 1];
  if (reply?.kind !== "ag" || !reply.live || reply.blocks.length > 0 || !drawn.some((x) => (x.taken || due) && !x.steer)) return null;
  const before = turns[turns.length - 2];
  const took = before && before.kind !== "ag" && "firstSeq" in before ? before.firstSeq : undefined;
  return took !== undefined && reply.firstSeq !== undefined && took > reply.firstSeq ? null : reply.key;
}

/** A message sent from a thread's pane, until the thread's row says a turn runs: `ended`, `before` as it was sent. */
export interface SentTurn {
  thread: string;
  /** The turn that had ended last, as the row said it. */
  ended: string;
  /** The newest message of a person's the transcript had. */
  before: string;
  /** The transcript has its turn, and that turn is open. */
  begun: boolean;
}

/**
 * Whether the turn of a message sent from here has begun, told by the transcript alone: the hub tells a thread's row
 * apart from its transcript, and the row may be the later by most of a second. Until it comes the thread would read as
 * at rest under a reply that has begun: no live line, its head "Idle". Null with nothing sent, and once the row says
 * (`rests` false), as it does of the turn's end too (`ended` is another).
 *
 * `due`: as `replyEarly`'s. `open`: the newest turn of the transcript is open. Only a turn that came with a message newer
 * than any there was at the send: one left open by a turn that was lost, or whose end is late, never counts.
 */
export function sentTurn(was: SentTurn | null, now: { thread: string; rests: boolean; ended: string; due: boolean; open: boolean; newest: string }): SentTurn | null {
  if (!now.rests) return null;
  const kept = was?.thread === now.thread && was.ended === now.ended ? was : null;
  if (!kept) return now.due ? { thread: now.thread, ended: now.ended, before: now.newest, begun: false } : null;
  const begun = now.open && now.newest !== "" && now.newest !== kept.before;
  return begun === kept.begun ? kept : { ...kept, begun };
}

/**
 * The queued message whose copy the transcript already has, while the queue is a beat behind: the head of the queue
 * (the hub hands a turn only the head), its copy first seen here within the last few seconds, and neither a steer's
 * nor taken for another queued message. The tray does not list it as well. Any other message of the same words in the
 * transcript leaves it listed.
 *
 * `taking`: the message the running turn took (`turnTakes`), `runningSince` when that turn began (`turnSince`). A copy
 * written since is that message's, and it is never listed again, however far behind the queue is and once the turn has
 * ended too (`delivered`); one written before is an earlier message's of the same words (`takenCopy`). `unsaid`:
 * `taking` is only a guess (`turnUnsaid`), which leaves no lasting mark. With no turn running, one answered before this
 * device looked is left out for longer than the beat (`answered`, as `pendingFor` last read it).
 *
 * One the transcript shows already (`shownAlready`) is listed for as long as it waits, whatever copy is there, and left
 * out while a turn takes it, or may be: wherever it is in the queue then, as another may be moved before it meanwhile.
 */
export function aheadOfQueue(thread: string, turns: Turn[], queued: Row[], now = Date.now(), taking: string | null = null, runningSince = 0, unsaid = false): string | null {
  tick();
  const head = queued[0];
  const text = head ? textOf(head) : "";
  if (taking && queued.some((q) => String(q.id) === taking && shownAlready(q))) {
    noteSeen(thread, turns, now);
    return taking;
  }
  if (!head || !text) return null;
  const seenAt = noteSeen(thread, turns, now);
  const id = String(head.id);
  if (shownAlready(head)) return null;
  if (alreadyDelivered(thread, id, text)) return id;
  const took = id === taking && !unsaid;
  const at = Number(head.at) || 0;
  const carried = carriedCopy(head);
  const others = steersCopies(thread, turns, all().filter((x) => x.thread === thread), id);
  const own = took ? takenCopy(thread, turns, id, runningSince, isCopyOf(thread, head, text, Math.max(at, runningSince), others, COPY_SKEW_MS, carried)) : undefined;
  const c = took ? own?.turn : copyOf(thread, turns, head, text, at, others, COPY_SKEW_MS, carried);
  if (!c) return null;
  // The hub's and other agents' rows are never in the strip: `inlinePendingFor` knows theirs.
  if (own && !byOther(kindOf(head))) {
    if (own.sure) noteDelivered(thread, c.key, id, text);
    return id;
  }
  const over = answered.get(thread);
  const until = Math.max((seenAt.get(c.key) ?? now) + AHEAD_MS, !took && over?.id === id && over.text === text ? over.until : 0);
  const left = until - now;
  if (left <= 0) return null;
  wakeAt(left + 10);
  return id;
}

/**
 * Whether a queued message is one the thread draws as sent. By the words alone only for a bubble that knows no command
 * of its own (`cmd`): one that does binds by it (`pendingFor`), so a later message of the same words is never hidden.
 * Never by the words where the transcript shows it already (`shownAlready`): that bubble is another message's.
 */
export function drawnAsSent(drawn: Pending[], q: Row): boolean {
  const id = String(q.id);
  return drawn.some((x) => !x.steer && (x.qid === id || (!x.qid && !x.cmd && !shownAlready(q) && sameQueued(q, x))));
}

/**
 * Whether a message sent now waits behind another still queued, whoever queued that (the hub's own too, a job's end
 * say), but for the one whose copy the transcript has already (`ahead`, as `aheadOfQueue` says): the turn that starts
 * takes the oldest only, so the queue lists this one from the start.
 */
export function behindQueued(queued: Row[], ahead: string | null): boolean {
  return queued.some((q) => String(q.id) !== ahead);
}

/**
 * What a thread at rest (`warm`, `asleep`) waits on with a message of the member's no turn has taken yet, for its head
 * word (`headWord`); null with none, or in any other state. `sending`, `unsent`: the hub has not said it has the message
 * (on its way, or out of its reach). `starting`: the hub has it, and is about to start its turn. `queued`: it waits for
 * something else (an ask, its machine). `rests`: it stays in the queue and may start by itself or not (put back or left
 * after its turn failed, left there by a cancelled wait, next after a turn that just ended, behind a message of the hub's
 * or another thread's).
 */
export type HeadWait = "sending" | "unsent" | "starting" | "queued" | "rests";

/** How the hub is reached, as every screen says it (shell/hub.ts `useSync`). `lingering`: so for a while, so it is said. */
export interface LineSaid {
  word: LinkWord;
  lingering: boolean;
}
const REACHED: LineSaid = { word: "Connected", lingering: false };

/**
 * How long after Send the line under a message on its way says nothing: a turn that starts at once goes straight to its
 * own line. The thread's head says it from the start.
 */
export const FEEDBACK_MS = 450;

/**
 * What a message just sent waits on, for the line its turn will be told in (`<Live>`). `line`: how the hub is reached,
 * said first where that is what it waits on and nothing else on screen says it (the head's own label gives way to it).
 */
export interface PendingFeedback {
  kind: "unsent" | "sending" | "starting";
  line?: LinkWord;
  text: string;
}

/**
 * What the message the thread's next turn takes waits on: the head's word (`waits`) and the line under it (`says`), read
 * together so the two never disagree: the head at once, the line only after the first moment after Send (`FEEDBACK_MS`,
 * the drawing woken as it ends). `says` is null until then, and where the queue says it instead.
 *
 * The hub not said to have it (`local`, or no row of it yet): with the hub out of reach a while (`Offline`, `Signed out`)
 * it waits to be sent, both said at once; reconnecting, both too, once that is said anywhere (`lingering`); else it is
 * sending, the head at once and the line after the moment. The hub has it: it starts, said the same way, whatever the
 * line to the hub does since.
 *
 * `drawn`: what the thread draws as sent (`pendingFor`); `ahead`: `aheadOfQueue`'s, answered already; `takes`: a turn can
 * start now (`takesNow`), were the hub in reach. A settled (`archived`) thread comes back with the message: only one of
 * this device's on its way says anything of it.
 */
export function sentWait(queued: Row[], drawn: Pending[], ahead: string | null, state: string, takes: boolean, link: LineSaid = REACHED, now = Date.now()): { waits: HeadWait | null; says: PendingFeedback | null } {
  tick();
  const only = (waits: HeadWait | null) => ({ waits, says: null });
  if (state !== "warm" && state !== "asleep" && state !== "archived") return only(null);
  const untaken = drawn.filter((x) => !x.steer && !x.taken);
  if (state === "archived" && !untaken.some((x) => !x.qid) && !queued.some((q) => q.local === true && !byOther(kindOf(q)))) return only(null);
  // Whether the moment after Send is over: woken as it is.
  const past = (x: Pending) => {
    const left = x.at + FEEDBACK_MS - now;
    if (left > 0) wakeAt(left + 10);
    return left <= 0;
  };
  const unsent = (x: Pending): { waits: HeadWait | null; says: PendingFeedback | null } => {
    const { word, lingering } = link;
    // The app's own Offline bar stands over the thread and says that word; signed out has no bar.
    if (word === "Offline") return { waits: "unsent", says: { kind: "unsent", text: t("composer.pending.toSend") } };
    if (word === "Signed out") return { waits: "unsent", says: { kind: "unsent", line: word, text: t("composer.pending.toSend") } };
    if (lingering && (word === "Reconnecting" || word === "Connecting")) return { waits: "sending", says: { kind: "sending", line: word, text: t("composer.box.sending") } };
    return { waits: "sending", says: past(x) ? { kind: "sending", text: t("composer.box.sending") } : null };
  };
  const head = queued.find((q) => String(q.id) !== ahead);
  if (!head) {
    // Sent this moment, its row not here yet.
    const x = untaken.find((p) => !p.qid);
    return !x ? only(null) : takes ? unsent(x) : only("queued");
  }
  // The hub's, or another thread's, that turn's: any of the member's behind it waits for a later one.
  if (byOther(kindOf(head))) return only(queued.some((q) => String(q.id) !== ahead && !byOther(kindOf(q))) ? (takes ? "rests" : "queued") : null);
  if (putBack(String(head.id))) return only("rests");
  if (!takes) return only("queued");
  // Drawn by the upload's own bubble until the hub answers (`heldForUpload`): on its way, though none here stands for it.
  if (heldForUpload(head)) return only("starting");
  const x = untaken.find((p) => p.held && p.qid === String(head.id));
  if (!x) return only("rests");
  if (head.local === true) return unsent(x);
  return { waits: "starting", says: past(x) ? { kind: "starting", text: t("composer.pending.starting") } : null };
}

/** Wakes the drawing at the soonest moment any of the callers asked for: a later ask never puts off a sooner one. */
function wakeAt(ms: number): void {
  const at = Date.now() + Math.max(50, ms);
  if (timer && due <= at) return;
  if (timer) clearTimeout(timer);
  due = at;
  timer = setTimeout(() => ((timer = undefined), (due = Infinity), setTick((t) => t + 1)), at - Date.now());
  // Never what keeps a process alive where timers can be let go of (the unit tests run it under Node).
  (timer as { unref?: () => void }).unref?.();
}

/** When the drawing is next woken, in UTC milliseconds (`Infinity`: not at all): for the unit tests only. */
export function wakeDue(): number {
  return due;
}

/**
 * What a thread draws as sent and not yet in its transcript: those sent from here and those its queue handed to a
 * turn, kept until their copies come; while no turn runs, the head of the queue (sent from elsewhere, or before a
 * reload) until a turn takes it, for `RESTS_MS` at most; and while a turn runs, the member's message it took (`taking`),
 * still in the queue until the node has it. One seen to wait for more than the hub (`rested`), put back by it, or whose
 * turn failed, is the queue's to show, as queued, at once or within a few seconds.
 *
 * `ready`: the thread's transcript is read (false while its window is still loading, as when the thread is drawn
 * again). Until then no message drawn here is matched to a copy, nor marked where the transcript stands: an empty
 * window would match an older message of the same words. A state of `""` is the thread's row not read yet: a steer is
 * never let go of then, as it is not while a turn runs.
 *
 * `windowStart`: the window's first piece is the one after this (`Window.after`). A message drawn here before that point
 * (its copy could only be at or before it) is scrolled past: its copy is out of the window, never to be matched, so it
 * is no longer drawn at the end of the thread nor kept for a reload.
 *
 * `taking`: the queued message the running turn took, or may be taking (`turnTakes`), still in the queue until the
 * node has it, which can take seconds while a stopped harness wakes. A member's is drawn as sent all that while, however
 * it was sent (with what it carries, from another device, before a reload), and never listed as queued: only what came
 * after it waits for a later turn.
 *
 * `sentWith`: the command each member's queued message came with, by the message's id, as the thread's row names them
 * (`sent_with`; none from a hub that names none). A new thread's first message sent with what it carries is its own
 * row's only (`Pending.cmd`), never a later one's of the member's.
 *
 * `runningSince`, `unsaid`: as `aheadOfQueue`'s. `failedAt`: when the thread's last turn ended, where it failed (0: it did
 * not, or none has): a turn the hub could not start leaves its message queued under its own id, refused until something
 * changes. `cancelledAt`: when its wait for a turn was cancelled (`waitCancelledAt`), as another device or a reload knows
 * it: what was queued by then rests.
 */
export function pendingFor(
  thread: string,
  turns: Turn[],
  queued: Row[],
  state: string,
  takes: boolean,
  now = Date.now(),
  ready = true,
  windowStart = 0,
  taking: string | null = null,
  sentWith: Row | null = null,
  runningSince = 0,
  unsaid = false,
  failedAt = 0,
  cancelledAt = 0,
): Pending[] {
  tick();
  const running = state === "running";
  // Where the transcript stands, read only once it is: never before the window's first piece.
  const mark = () => {
    const m = markOf(turns);
    return { ...m, since: Math.max(m.since, windowStart) };
  };
  // Not known yet: the row or the transcript is still being read. A steer is kept through it.
  const unknown = state === "" || !ready;
  // A turn runs, or it is not known yet whether one does: a message out of the queue may be on its way to it.
  const holding = running || unknown;
  const mine = all().filter((x) => x.thread === thread);
  const inQueue = new Map(queued.map((q) => [String(q.id), q]));
  // Those a message drawn here may stand for: never one the transcript shows already.
  const unshown = [...inQueue].filter(([, q]) => !shownAlready(q));
  // The command a queued message came with, where it is named: the device's own entry's (`cmd`), else the row's.
  const sentBy = (id: string, q: Row) => (typeof q.cmd === "string" ? q.cmd : typeof sentWith?.[id] === "string" ? (sentWith[id] as string) : undefined);
  const was = seen.get(thread);
  const seenAt = noteSeen(thread, turns, now);
  if (ready) noteTaking(thread, turns, unsaid ? null : taking, runningSince);
  // The device's own copies, as the sync layer marks them: known after a reload too, and for sends no caller said.
  // (Never a wake drawn ahead of the hub: that is the hub's message, never a send, `inlinePendingFor`.)
  for (const [id, q] of inQueue) if (q.local === true && kindOf(q) !== "hub") keep(predicted, id);
  // A message queued from here is in the device's copy under its command's id until the hub's row puts it there under
  // the hub's id: the same message, still waiting, never one handed to a turn (B18: Queue drew it as sent as well).
  // Only such an id changes, and only to one of the hub's. The hub's entry names the command (`sentBy`: `cmd` while its
  // answer is on the way, the row's `sent_with` from then on); else a new one of the same words is matched first, then
  // one already beside it.
  const swapped = new Map<string, string>();
  if (was) {
    for (const [id, q] of unshown) {
      const cmd = sentBy(id, q);
      if (cmd && cmd !== id && was.has(cmd) && !inQueue.has(cmd) && !dropped.has(cmd)) (swapped.set(cmd, id), predicted.delete(cmd));
    }
    const named = new Set(swapped.values());
    // One named with another command is that command's, never taken for this one by its words.
    const unnamed = (id: string, q: Row) => (sentBy(id, q) ?? id) === id;
    const hubs = unshown.filter(([id, q]) => !predicted.has(id) && !named.has(id) && unnamed(id, q));
    const free = hubs.filter(([id]) => !was.has(id)).concat(hubs.filter(([id]) => was.has(id)));
    for (const [id, q] of was) {
      if (swapped.has(id)) continue;
      if (inQueue.has(id) || !predicted.has(id) || dropped.has(id)) continue;
      // One sent with what it carries is in the hub's words there (each chip a link, the list after them).
      const i = free.findIndex(([, n]) => textOf(n) === q.text || (!!q.carried && mayCarryAttached(n) && sameCarried(textOf(n), q.text)));
      if (i < 0) continue;
      swapped.set(id, free.splice(i, 1)[0]![0]);
      predicted.delete(id);
    }
  }
  const before = new Map([...swapped].map(([old, id]) => [id, old]));
  // Each transcript message is the copy of one message drawn here at most, the oldest first: two of the same words
  // each wait for their own.
  const used = new Set<string>(consumed.get(thread)?.keys());
  for (const x of mine) if (x.copy) used.add(x.copy);
  // A copy already noted as the queued message's a bubble stands for (`aheadOfQueue`, read before this) is that bubble's.
  const isFree = (key: string, x: Pending) => {
    if (!used.has(key)) return true;
    const qid = hubQid(x);
    return qid !== undefined && claimed(thread, key) === qid && !mine.some((y) => y.copy === key);
  };
  let marked = false;
  // A steer that never reached its turn, put back in the queue by the hub under an id of its own and taken by a later
  // turn: the same bubble stands for it, now as the queued message it is (as one refused as a conflict does), so it is
  // drawn once, never beside the queue's own bubble or its row in the strip, nor drawn again as handed. Steers held back
  // unsent one after another come back as one message, their words joined (`runWords`): the oldest one's bubble stands
  // for it, in its words, and the others go, with no copy of their own to wait for. The member's own, that no other
  // bubble stands for, put back no earlier than the newest of them was sent (as `copyOf` allows): an older one of the
  // same words is another's, and one a channel brought in (`via`) is no steer of this device's. The oldest steers first, each run as long as matches: the hub folds every steer held back
  // in a row, and one sent with what it carries is the start of any run it begins, its list running on.
  //
  // The member's put-backs no bubble stands for are listed once, before any run is tried (none: nothing to match, so
  // nothing is tried), and each leaves the list as a bubble takes it: no later run takes it too (#5465 m1).
  const merged = new Set<Pending>();
  const open = mine.filter((x) => x.steer && !x.copy && !x.qid);
  const backs = open.length ? unshown.filter(([id, q]) => putBack(id) && byMember(q) && !q.via && !mine.some((y) => y.qid === id)) : [];
  for (let i = 0; i < open.length && backs.length; i++) {
    for (let j = open.length; j > i; j--) {
      const run = open.slice(i, j);
      const newest = run[run.length - 1]!;
      const b = backs.findIndex(([, q]) => (!Number(q.at) || Number(q.at) >= newest.at - 2_000) && runWords(textOf(q), run));
      if (b < 0) continue;
      const [id, q] = backs.splice(b, 1)[0]!;
      const [first, ...rest] = run;
      // The bubble stands for the whole put-back, and the queue's row is not listed beside it (`drawnAsSent`): it is
      // drawn in the put-back's words, as the copy will be. Steers joined say so; so may one sent with what it carries
      // alone, its list running on into the words of another's steer held back after it (the hub folds those into the
      // member's, `fold_runs`): drawn in its own words only, theirs would be shown nowhere until the copy came
      // (#5465 m2). Its words then carry the list as the hub wrote it, which the bubble reads back as attachments
      // (`readAttached`) where nothing follows the list, and its copy is matched verbatim.
      const joined =
        rest.length || first!.attached ? { text: textOf(q), attached: false, mentions: Array.isArray(q.mentions) ? (q.mentions as Row[]) : run.flatMap((y) => y.mentions), ...provenanceOf(q) } : {};
      Object.assign(first!, { steer: false, taken: false, at: now, qid: id, ...joined });
      for (const y of rest) merged.add(y);
      marked = true;
      i = j - 1;
      break;
    }
  }
  for (const x of mine) {
    if (merged.has(x)) continue;
    if (x.since < 0 && ready) (Object.assign(x, mark()), (marked ||= !!x.steer));
    // A put-back bubble waiting in the queue behind the message the running turn took is no turn's yet: like any
    // message no turn takes, the queue shows it again once it settles.
    const waiting = !!x.qid && putBack(x.qid) && inQueue.has(x.qid) && taking !== x.qid;
    if (running && !waiting) x.taken = true;
    if (x.qid && swapped.has(x.qid)) x.qid = swapped.get(x.qid);
    // The device's own copy it stood for has given way to the hub's entry (`swapped` above): its words are the hub's
    // from then on, as for one first seen in the hub's.
    const held = x.first && x.qid ? inQueue.get(x.qid) : undefined;
    if (held && !carriedCopy(held)) Object.assign(x, { text: textOf(held), attached: false, first: false, ...provenanceOf(held) });
    if (x.first && !x.qid && !x.copy) {
      // A new thread's first message, sent with what it carries. Its copy in the transcript first: the first message of
      // the member's there carrying a list since it was drawn (one in the queue then is a later one's, its own row gone
      // by unseen: a turn took it between two reads). Else the member's first queued there carrying a list (the thread
      // is new, so no other; never read by the hub's clock against the device's), whose words are the hub's from then
      // on, so its copy is matched verbatim.
      //
      // Where the hub names the command a queued message came with (the device's own entry, `cmd`, or the row's
      // `sent_with`), only the one named with this send's is its: its own row gone by unseen, a later message of the
      // member's carrying a list waits as the queue's, and its copy is the one in the transcript. One named with none (a
      // hub that names none) is matched as before.
      const landed = x.since >= 0 ? turns.find((t) => t.kind === "me" && !used.has(t.key) && after(t, x) && mayCarryAttached(t) && !!readAttached(t.text)) : undefined;
      const ours = (id: string, q: Row) => {
        const by = x.cmd ? sentBy(id, q) : undefined;
        return by !== undefined ? by === x.cmd : mayCarryAttached(q) && !!readAttached(textOf(q));
      };
      const own = landed ? undefined : unshown.find(([id, q]) => byMember(q) && ours(id, q) && !mine.some((y) => y.qid === id));
      if (landed) ((x.copy = landed.key), used.add(landed.key));
      // The device's own copy (`predict.ts`, named with this send's command) is in the composer's words, not the hub's:
      // the bubble stands for it, never listed beside it, but keeps what it draws (`shown`) and how its copy is known
      // until the hub's entry takes its place.
      else if (own && carriedCopy(own[1])) x.qid = own[0];
      // Its words the hub's from then on, and with them whether the hub wrote their block (its row's mark).
      else if (own) Object.assign(x, { qid: own[0], text: textOf(own[1]), attached: false, first: false, ...provenanceOf(own[1]) });
    }
    // One known by its command (`cmd`) is never another command's message of the same words.
    const other = (id: string, q: Row) => !!x.cmd && sentBy(id, q) !== undefined && sentBy(id, q) !== x.cmd;
    if (!x.qid && !x.steer) for (const [id, q] of unshown) if (sameQueued(q, x) && !other(id, q) && !mine.some((y) => y.qid === id)) (x.qid = id);
    if (x.copy || x.since < 0) continue;
    const c = turns.find((t) => t.kind === "me" && isFree(t.key, x) && after(t, x) && sameWords(t, x));
    if (c) (x.copy = c.key), used.add(c.key);
  }
  // Where the transcript stood when a steer was first drawn is kept with it, for a reload; one the queue holds now is
  // the queue's to draw again after one, no longer kept as a steer.
  if (marked) keepSteers(all().filter((x) => !merged.has(x)));
  const liveMine = mine.filter((x) => !merged.has(x));
  // A bubble's copy came while the queue still lists its message.
  for (const x of liveMine) {
    const qid = x.steer ? undefined : hubQid(x);
    const q = qid ? inQueue.get(qid) : undefined;
    if (x.copy && qid && q && !shownAlready(q)) noteDelivered(thread, x.copy, qid, textOf(q));
  }
  // A queued message's copy, in the transcript already (the queue behind it), unless that is a steer's or taken for
  // another queued message: read anew each time, as each copy found is taken.
  // `carried`: it is the device's own copy of one sent with what it carries (`carriedCopy`).
  const copyFor = (id: string, q: { by?: unknown; via?: unknown }, text: string, at: number, carried: boolean, skew = COPY_SKEW_MS) =>
    copyOf(thread, turns, q, text, at, steersCopies(thread, turns, liveMine, id), skew, carried);
  // The same, of one the turn that began at `began` took (`takenCopy`).
  const takenFor = (id: string, q: { by?: unknown; via?: unknown }, text: string, at: number, began: number, carried: boolean) =>
    takenCopy(thread, turns, id, began, isCopyOf(thread, q, text, at, steersCopies(thread, turns, liveMine, id), COPY_SKEW_MS, carried));

  // The message the next turn takes: the oldest the transcript does not have yet.
  const replied = answered.get(thread);
  const oldest = queued.find((q) => shownAlready(q) || (!alreadyDelivered(thread, String(q.id), textOf(q)) && !(replied && replied.until > now && replied.id === String(q.id) && replied.text === textOf(q))));
  const head = oldest ? String(oldest.id) : null;
  const idle = state === "warm" || state === "asleep";
  const rests = (id: string) => rested.has(restKey(thread, id));
  // Whether the last turn failed with a message queued before that: refused, or next after it. Never by the clock of this
  // device, which stamps its own copy.
  const failed = (id: string) => {
    const q = inQueue.get(id);
    return failedAt > 0 && !!q && q.local !== true && Number(q.at) > 0 && failedAt >= Number(q.at);
  };
  // Whether it was queued by the time the thread's wait was cancelled, by the hub's clock alone too.
  const cancelled = (q: Row) => cancelledAt > 0 && q.local !== true && Number(q.at) > 0 && cancelledAt >= Number(q.at);

  // The queue's messages that left it since it was last drawn, not taken back here: handed to a turn.
  const handed: Pending[] = [];
  const firsts = new Map<string, Seen>();
  for (const [id, q] of inQueue) {
    const by = kindOf(q);
    const sent = provenanceOf(q);
    const last = was?.get(id) ?? was?.get(before.get(id) ?? "");
    const taken = id === taking && !unsaid && runningSince > 0 ? runningSince : last?.taken;
    // Waiting for a slot (or parked), any turn that took it is over and done with: the queue's to list from then on, never
    // drawn as sent again once that wait is over too.
    const waits = state === "queued" || state === "parked";
    const ran = !waits && (last?.ran || (running && id === taking));
    const over = ran && idle ? (last?.over ?? now) : undefined;
    const behind = waits || (running && id !== taking) || (idle && head !== null && id !== head && !alreadyDelivered(thread, id, textOf(q)));
    if (!byOther(by) && (behind || over !== undefined || (idle && (failed(id) || cancelled(q))) || rests(id) || rests(before.get(id) ?? ""))) keep(rested, restKey(thread, id));
    firsts.set(id, {
      text: textOf(q),
      mentions: (q.mentions as Row[] | undefined) ?? [],
      first: last?.first ?? now,
      queuedAt: Number(q.at) || last?.queuedAt || 0,
      ...(taken ? { taken } : {}),
      ...(by ? { by } : {}),
      ...(Object.keys(sent).length ? { sent } : {}),
      ...(ran ? { ran } : {}),
      ...(over !== undefined ? { over } : {}),
      ...(carriedCopy(q) ? { carried: true } : {}),
      ...(shownAlready(q) ? { inTranscript: true } : {}),
      ...(q.local === true ? { local: true } : last?.local ? { acked: now } : last?.acked ? { acked: last.acked } : {}),
    });
  }
  // From when the hub has a queued message: its own turn may take that long to start (`RESTS_MS`) from then, never from a
  // Send made with the line down. This device's alone still: not yet.
  const hadSince = (id: string, sent: number) => {
    const f = firsts.get(id);
    return f?.local ? now : (f?.acked ?? sent);
  };
  // Whether a queued message waits for nothing but the hub to start its turn, as far as is known, `since` it was sent. One
  // put back by the hub, refused, or seen to wait for more than that may rest in the queue for as long as nobody acts.
  const onlyHub = (id: string, since: number) => takes && id === head && !putBack(id) && !rests(id) && !failed(id) && now <= since + RESTS_MS;
  // Not while the row is still being read: it says nothing of any of them.
  if (state !== "")
    for (const x of liveMine) {
      const qid = !x.steer && !x.copy && x.qid && inQueue.has(x.qid) ? x.qid : undefined;
      // The turn that took it is over and it is queued still: on its way no more. (One drawn from the queue, `q`, goes.)
      const ended = !!qid && (state === "queued" || state === "parked" || (idle && (rests(qid) || failed(qid))));
      if (ended && x.taken && !x.id.startsWith("q")) (x.taken = false), (x.from = now);
      const local = !!qid && inQueue.get(qid)?.local === true;
      if (local !== !!x.local) x.local = local;
      if (qid && !x.taken && onlyHub(qid, hadSince(qid, x.at))) x.held = true;
      else if (x.held) (x.held = false), (x.from = now);
    }
  // How long one no longer on its way is still drawn: a beat where its turn is known to have failed.
  const beat = (id: string | undefined) => (id && failed(id) ? AHEAD_MS : SETTLE_MS);
  // Whether a bubble sent from here, whose queued id went without being followed to the hub's (no command named), just
  // took its copy: a message of its words leaving the queue then is that one, under the hub's id.
  const lapsed = (q: Seen) => liveMine.some((x) => !x.steer && !!x.copy && sameQueued({ ...q.sent, text: q.text }, x) && !!x.qid && !inQueue.has(x.qid) && !was?.has(x.qid));
  for (const [id, q] of was ?? []) {
    if (inQueue.has(id) || swapped.has(id) || dropped.has(id) || !q.text || mine.some((x) => x.qid === id)) continue;
    // The hub's, a routine's or another thread's, handed to a turn: its copy is their row, never the member's bubble.
    if (byOther(q.by)) continue;
    // Shown already by the turn that failed on it: the turn that takes it again writes no copy to wait for.
    if (q.inTranscript) continue;
    if (alreadyDelivered(thread, id, q.text) || lapsed(q)) continue;
    // Written no earlier than it was queued: it may have been first seen here (the thread opened again, a reconnect) long
    // after its copy came. Nor before the turn seen to take it began, but never by the turn running now alone: one a turn
    // before it took and answered may leave the queue only now. The copy is its own from then on, never one of the same
    // words queued behind it.
    const from = Math.max(q.queuedAt > 0 ? Math.min(q.queuedAt, q.first) : q.first, q.taken ?? 0);
    const c = q.taken ? takenFor(id, q.sent ?? {}, q.text, from, q.taken, !!q.carried)?.turn : copyFor(id, q.sent ?? {}, q.text, from, !!q.carried);
    if (c) {
      claimCopy(thread, c.key, id);
      continue;
    }
    // No turn runs to take it: the one that did has ended, or it was taken off the queue.
    if (!holding) continue;
    handed.push({ id: `q${id}`, thread, text: q.text, mentions: q.mentions, at: now, ...(ready ? mark() : { since: -1 }), qid: id, taken: true, ...q.sent });
  }
  // A row not read yet holds no queue: nothing is learnt from it, nor forgotten.
  if (state !== "") seen.set(thread, firsts);
  // Once a message has left the queue its copy is known by `consumed` alone (never while the row is still being read).
  const ids = state === "" ? undefined : delivered.get(thread);
  if (ids) {
    for (const id of [...ids.keys()]) if (!inQueue.has(id)) ids.delete(id);
    if (!ids.size) delivered.delete(thread);
  }
  if (handed.length) queueMicrotask(() => setAll((xs) => [...xs, ...handed.filter((h) => !xs.some((x) => x.qid === h.qid))]));

  const clock = (x: Pending) => x.from ?? x.at;
  // Held, then out of the queue with no turn running and no copy: taken off it elsewhere.
  const takenOff = (x: Pending) => x.from !== undefined && ready && !holding && !!x.qid && !inQueue.has(x.qid);
  // Nor one this device has alone still (`local`) while the thread is being read: nothing says yet what it waits for. Read,
  // it is `held` unless it waits for more than the hub (an ask, its machine, one before it), which the queue shows.
  const settled = (x: Pending) =>
    !x.taken && !x.held && !(x.local && unknown) && now - clock(x) > beat(x.qid) && (takenOff(x) || (x.qid ? inQueue.has(x.qid) : unshown.some(([, q]) => sameQueued(q, x))));
  // Its turn failed and the hub put it back under an id of its own: the queue's to show, never drawn beside it.
  const returned = (x: Pending) =>
    !x.steer && !!x.taken && !!x.qid && !holding && !inQueue.has(x.qid) && [...inQueue].some(([id, q]) => id.startsWith("failed-") && byMember(q) && sameQueued(q, x) && !mine.some((y) => y.qid === id));
  // A steer the node holds for the action in progress stays drawn while the turn runs, however long that is, and while
  // whether one runs is not known yet.
  const gaveUp = (x: Pending) => !x.held && !x.local && now - clock(x) > GIVE_UP_MS && !(x.steer && (running || unknown));
  // Its copy is above the window (a thread read from its end, past it): never matched now.
  const scrolledPast = (x: Pending) => ready && !x.copy && x.since >= 0 && windowStart > x.since;
  // One handed to a turn (drawn from the queue, never sent from here) goes with that turn: none runs to write its copy.
  const turnOver = (x: Pending) => !holding && !x.steer && !!x.taken && x.id.startsWith("q");
  const done = mine.filter((x) => merged.has(x) || !!x.copy || gaveUp(x) || settled(x) || returned(x) || scrolledPast(x) || turnOver(x));
  const out = [...mine.filter((x) => !done.includes(x)), ...handed];
  // The copies taken stay taken while any message drawn here before them is left. Then only those still among the last
  // messages are kept: there, aheadOfQueue never takes a steer's, or one taken for another queued message, for the copy
  // of the head of the queue.
  const left = out.length > 0;
  if (done.length || (!left && consumed.has(thread)))
    queueMicrotask(() => {
      if (done.length) setAll((xs) => xs.filter((x) => !done.includes(x)));
      const keys = consumed.get(thread) ?? new Map<string, Claim>();
      for (const x of done) if (x.copy) keys.set(x.copy, x.steer ? { steer: true } : { ...keys.get(x.copy), steer: false, qid: hubQid(x) ?? keys.get(x.copy)?.qid });
      // Never while the transcript is being read: an empty window holds none of them.
      if (!left && ready) {
        const recent = new Set(turns.slice(-RECENT).map((t) => t.key));
        for (const k of [...keys.keys()]) if (!recent.has(k)) keys.delete(k);
      }
      if (keys.size) consumed.set(thread, keys);
      else consumed.delete(thread);
    });

  // When each drawn is next to be looked at again: never at a moment past, which would wake the drawing over and over.
  // What is past due and drawn still waits for the row or the transcript to change (its row not read, or gone; no row of
  // it anywhere), which wakes it by itself.
  let next = Infinity;
  for (const x of out) {
    if (x.steer && (running || unknown)) continue;
    // The hub not said to have it: its row says so when it does, which wakes this by itself.
    if (x.local && (x.held || unknown)) continue;
    const dues = x.held ? [hadSince(x.qid!, x.at) + RESTS_MS] : x.taken ? [clock(x) + GIVE_UP_MS] : [clock(x) + beat(x.qid), clock(x) + GIVE_UP_MS];
    for (const at of dues) if (at >= now) next = Math.min(next, at - now);
  }
  if (takes) {
    // The turn that starts takes the oldest message only: one queued behind it waits, and is the queue's from the start.
    // A settled thread written in while it still held messages from before comes back with them all queued, and the
    // member's new one is never drawn as sent only to go back to the queue once that turn takes the oldest.
    for (const [id, q] of inQueue) {
      // One the transcript shows already is the queue's until a turn takes it.
      if (id !== head || shownAlready(q)) continue;
      const text = textOf(q);
      // One sent while its files uploaded is drawn by the upload's own bubble until the hub answers (`heldForUpload`).
      if (!text || byOther(kindOf(q)) || heldForUpload(q) || out.some((x) => x.qid === id || (!x.steer && sameQueued(q, x)))) continue;
      // Its copy is in the transcript already, and the queue behind it.
      if (alreadyDelivered(thread, id, text) || copyFor(id, q, text, Number(q.at) || 0, carriedCopy(q))) continue;
      const { first, over, queuedAt } = firsts.get(id)!;
      // Listed already as it waited: the queue's until a turn takes it, never drawn as sent only to go back.
      if (rests(id) && over === undefined) continue;
      // Until its turn comes, where it waits for nothing but the hub; else for a few seconds.
      const since = queuedAt > 0 ? Math.min(first, queuedAt) : first;
      const had = hadSince(id, since);
      const held = onlyHub(id, had);
      const until = held ? Math.max(first + SETTLE_MS, had + RESTS_MS) : (over ?? first) + beat(id);
      if (now > until) continue;
      next = Math.min(next, until - now);
      out.push({ id: `q${id}`, thread, text, mentions: (q.mentions as Row[] | undefined) ?? [], at: first, ...(ready ? mark() : { since: -1 }), qid: id, ...(held ? { held } : {}), ...(q.local === true ? { local: true } : {}), ...provenanceOf(q) });
    }
  }
  // The member's message the running turn took, on its way to the node: drawn as sent, as it was while no turn ran.
  const took = running && taking ? inQueue.get(taking) : undefined;
  // One the transcript shows already is drawn there: this turn writes no copy of it.
  let landed = !!took && !!taking && (shownAlready(took) || alreadyDelivered(thread, taking, textOf(took)));
  if (took && taking && textOf(took) && !byOther(kindOf(took)) && !landed) {
    // Its copy is written once that turn began: one of the same words from before is an earlier message's. A turn whose
    // message is only guessed (`unsaid`) leaves no lasting mark: it may take none of the queue.
    const at = Number(took.at) || 0;
    const c = unsaid ? undefined : takenFor(taking, took, textOf(took), Math.max(at, runningSince), runningSince, carriedCopy(took));
    if (c?.sure) noteDelivered(thread, c.turn.key, taking, textOf(took));
    landed = unsaid ? !!copyFor(taking, took, textOf(took), at, carriedCopy(took)) : !!c;
  }
  if (took && taking && byMember(took) && textOf(took) && !heldForUpload(took) && !landed) {
    const text = textOf(took);
    // One drawn here already stands for it: by its id, else any message (never a steer) of its words whose id is no
    // longer queued, or that has none: a device's own never swapped for the hub's, or one handed or sent again. That
    // one is marked as its, so the queue never lists it beside it.
    const stands = out.find((x) => x.qid === taking) ?? out.find((x) => !x.steer && sameQueued(took, x) && (!x.qid || !inQueue.has(x.qid)));
    // The queue's row says who sent it and whether the hub wrote its block: what the bubble reads its words by.
    if (stands) Object.assign(stands, { qid: taking, taken: true, ...provenanceOf(took) });
    else out.push({ id: `q${taking}`, thread, text, mentions: (took.mentions as Row[] | undefined) ?? [], at: firsts.get(taking)!.first, ...(ready ? mark() : { since: -1 }), qid: taking, taken: true, ...provenanceOf(took) });
  }
  // The head of the queue with a copy of its words no other message is known to have: an earlier message's, where it is
  // seen to wait beside it; else, a turn free to start and none running, its own, the queue behind (`answeredFor`).
  if (state !== "") for (const id of waited.get(thread) ?? []) if (!inQueue.has(id)) waited.get(thread)!.delete(id);
  const first = ready ? queued[0] : undefined;
  const words = first ? textOf(first) : "";
  let over: { id: string; text: string; until: number } | undefined;
  if (first && words && !byOther(kindOf(first)) && !shownAlready(first)) {
    const id = String(first.id);
    const at = Number(first.at) || 0;
    const bubble = liveMine.some((x) => !x.steer && !x.copy && x.qid === id);
    if ((bubble || (running && !unsaid && taking !== id)) && copyFor(id, first, words, at, carriedCopy(first))) noteWaited(thread, id);
    const c = takes && !running && at > 0 ? copyFor(id, first, words, at, carriedCopy(first), NEAR_SKEW_MS) : undefined;
    const left = answeredFor(thread, id, c, seenAt, now);
    if (left > 0) over = { id, text: words, until: now + left };
  }
  // The strip reads it (`aheadOfQueue`): woken where it no longer holds, as an ask that now blocks the thread.
  if (!over && answered.delete(thread)) wakeAt(0);
  else if (over) answered.set(thread, over);
  if (next < Infinity) wakeAt(next + 10);
  return out;
}

/**
 * A steer refused as a conflict: no turn runs any more (it ended, or waits in the queue, while the page still showed
 * it running). The words go to the thread as a message instead, so they wait for its next turn. Any other refusal
 * gives them back to the composer, with why.
 */
export function steerFallsBack(answer: { ok: boolean; rejected?: { why?: string } | null }): boolean {
  return !answer.ok && answer.rejected?.why === "conflict";
}

/** A command's answer, as far as a steer's fallback reads it. */
export interface SteerAnswer {
  ok: boolean;
  rejected?: { why?: string } | null;
  reason?: unknown;
}

/**
 * A steer sent with what it carries (`thread.send_attached`): `go(true)` gives it to the running turn; refused as a
 * conflict (no turn runs any more), it is sent as a message instead, as a plain steer falls back: by `resend`, given
 * the bubble drawn for it (`shown`), which stands for the message from then on or goes (`steerResent`), else by
 * `go(false)`, the bubble gone. On any other refusal the bubble goes; a steer taken whole needs nothing more. `back`
 * gives the words back to the composer, with the answer that refused them (none when the hub could not be asked).
 */
export async function steerAttached(
  go: (steer: boolean) => Promise<SteerAnswer>,
  shown: string | null,
  back: (refused?: SteerAnswer) => void,
  resend?: (shown: string | null) => Promise<SteerAnswer>,
): Promise<void> {
  let a: SteerAnswer;
  try {
    a = await go(true);
  } catch {
    if (shown) unsent(shown);
    return back();
  }
  if (a.ok) return;
  const falls = steerFallsBack(a);
  if (shown && !(falls && resend)) unsent(shown);
  if (!falls) return back(a);
  try {
    const b = resend ? await resend(shown) : await go(false);
    if (!b.ok) back(b);
  } catch {
    back();
  }
}

// The hub's own messages, a routine's, a view's, what a thread sent itself and other agents' are drawn in the thread as
// the quiet rows their transcript copies will be (`SystemMessage`, `AgentMessage`) from the moment they are queued,
// never in the composer's Queued strip: above the slot's wait while the thread waits for room, and kept through the
// hop from the queue to the turn that takes them until their copies come. Read as `blocks.ts::classify` reads the copy
// (the hub's `runner/context.rs::from_of` writes it): a message a channel brought in (`via`) is never one of these,
// whoever queued it. The queue says who queued it (`by`), so what the thread sent itself is always a system row here,
// even in a contact's thread, where a copy from before the hub kept `via` may still be read as the member's.

/** A queued message drawn inline: the transcript row its copy will be, under a key no transcript row has. */
export type InlineTurn = Extract<Turn, { kind: "sys" | "agent" }> & {
  /** Its id in the hub's queue, on a row still queued that no turn has taken: it may be taken off the queue here. */
  qid?: string;
  /** Queued for a later turn while one streams: drawn after the live end, not between the turn and it. */
  nextTurn?: boolean;
};

/** The summary the hub writes for what a routine sends a thread (`runner/steer.rs::ROUTINE_RAN`). */
const ROUTINE_RAN = "Routine ran";
/** The summary the hub writes for what a view (a Sidebar Page) sends a thread (`runner/steer.rs::PAGE_SENT`). */
const PAGE_SENT = "Sent via a view";

/** How a queued message is drawn inline, or null for one that is not (the member's, a contact's, a channel's). */
function inlineKind(q: Row, text: string, thread?: string): { kind: "sys"; summary: string } | { kind: "agent"; senderThread: string } | null {
  if (typeof q.via === "string" && q.via.length > 0) return null;
  const by = q.by as Row | null | undefined;
  const kind = by?.kind;
  if (kind === "hub") return { kind: "sys", summary: summarizeSystemMessage(text) };
  if (kind === "routine") return { kind: "sys", summary: ROUTINE_RAN };
  if (kind === "page") return { kind: "sys", summary: PAGE_SENT };
  if (kind !== "thread") return null;
  const sender = by?.thread;
  if (typeof sender !== "string" || sender.length === 0) return null;
  // What the thread sent itself: a queue says who queued it (`by`), and a person on a line is `outside`, never the
  // thread, so every one of these is the thread's own, drawn as the hub's copy will be (`SELF_SENT`).
  if (thread && sender === thread) return { kind: "sys", summary: templateSummary(text) ?? SELF_SENT };
  return { kind: "agent", senderThread: sender };
}

/** The ids of the messages a queued one holds besides its own, which a turn took with it (`coalesced_ids`). */
const joinedIds = (q: Row): string[] => (Array.isArray(q.coalesced_ids) ? (q.coalesced_ids as unknown[]).filter((id): id is string => typeof id === "string") : []);

/** What a queued message holds where it is several agents' (`coalesced_from`: its `by` is the first's alone); none for one sender's. */
function batchOf(q: Row): { messages: number; from: string[] } | undefined {
  const from = (Array.isArray(q.coalesced_from) ? (q.coalesced_from as (Row | null)[]) : []).map((by) => (typeof by?.thread === "string" ? by.thread : ""));
  return from.length > 1 ? { messages: joinedIds(q).length + 1, from } : undefined;
}

/** An attachment's id, as `blocks.ts::filesOf` reads one: any other a queued message lists is no file its copy has. */
const ATT_ID = /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;

/** The files a queued message carries, each once: those it lists (`attachments`), then any its words name. */
function queuedFiles(kept: unknown, recovered: SentFile[]): SentFile[] {
  const out: SentFile[] = [];
  const ids = new Set<string>();
  for (const f of Array.isArray(kept) ? (kept as Row[]) : []) {
    if (!f || typeof f.id !== "string" || !ATT_ID.test(f.id) || typeof f.name !== "string" || ids.has(f.id)) continue;
    ids.add(f.id);
    out.push({ id: f.id, name: f.name, mime: typeof f.mime === "string" ? f.mime : "" });
  }
  for (const f of recovered) if (!ids.has(f.id)) (ids.add(f.id), out.push(f));
  return out;
}

/** A queued message as the inline row it is drawn as, or null for one the composer's Queued strip lists. */
function inlineTurn(q: Row, thread: string | undefined, now: number): InlineTurn | null {
  const raw = textOf(q);
  const k = inlineKind(q, raw, thread);
  if (!k) return null;
  // File descriptors at its end are the hub's only where it may carry a block (`mayCarryAttached`, #44299 N1), as
  // `blocks.ts` reads its copy: else they are its sender's words, drawn as written, never chips.
  const attached = typeof q.attached === "boolean" ? { attached: q.attached } : {};
  const split = mayCarryAttached({ via: q.via, by: q.by, kind: k.kind, ...attached }) ? splitDescriptors(raw) : { text: raw, files: [] };
  const id = String(q.id);
  const at = Number(q.at) || now;
  const files = queuedFiles(q.attachments, split.files);
  const more = { ...(files.length ? { files } : {}), ...attached };
  const mentions = Array.isArray(q.mentions) ? (q.mentions as Row[]) : [];
  const batch = batchOf(q);
  if (k.kind === "sys") return { kind: "sys", key: `qy-${id}`, summary: k.summary, text: split.text, at, from: { kind: "system", summary: k.summary }, ...more, ...(mentions.length ? { mentions } : {}) };
  return { kind: "agent", key: `qt-${id}`, senderThread: k.senderThread, text: split.text, at, from: { kind: "thread", thread: k.senderThread }, mentions, ...more, ...(batch ? { batch } : {}) };
}

/**
 * Whether a queued message is drawn in the thread rather than listed in the composer's Queued strip: the hub's, a
 * routine's, a view's, one the thread sent itself (a hub template or its own words), or another thread's, none a
 * channel brought in.
 */
export function isInlineQueued(q: Row, thread?: string): boolean {
  return inlineKind(q, textOf(q), thread) !== null;
}

/**
 * A wake the sync layer drew ahead of the hub (`local`, for what the member did elsewhere: an ask answered or
 * dismissed with a note, a deliverable's notes sent): the command it is drawn for, and what the hub's copy holds of it
 * word for word (`heads`), each a thing of a told message ("What happened:", `told`) or anywhere in a message of its
 * own. The hub's copy may hold more (the hub joins what it tells a thread into the told message still waiting), and
 * may never be queued at all (steered into a running turn): it is known by its heads, queued or in the transcript.
 */
interface Ahead {
  cmd: string;
  heads: string[];
  told: boolean;
  /** The sync layer woke the thread for it (`woke`): no turn of the thread's own runs yet, whatever its state says. */
  woke: boolean;
}

/**
 * Where the transcript stood when a wake drawn ahead was first seen here: its copy, steered into a turn, comes after.
 * `pre`: first seen before the transcript was read, marked once it was: a copy steered in before that read is known
 * by the clocks instead (`AHEAD_SKEW_MS`), one steered in after it by the mark alone.
 */
type Mark = { since: number; seenKeys?: Set<string>; pre?: true };

/**
 * How far the device's clock may run from the hub's (as `@pill/sync`'s `SKEW`): a wake first seen before the transcript
 * was read takes a steered copy stamped no more than this before it was drawn (the device's clock against the hub's).
 */
const AHEAD_SKEW_MS = 60_000;

/** The start of what the hub tells a thread (`hub.rs::told`). */
const WHAT_HAPPENED_AT = "What happened:";

/** How long a wake drawn ahead is kept once out of the queue, for the hub's copy to come (its own send, after the answer). */
const AHEAD_KEPT_MS = 10_000;

/** A queued message's wake drawn ahead of the hub, or nothing for any other (the hub's own, the member's, ...). */
function aheadOf(q: Row): Ahead | undefined {
  if (q.local !== true || (q.by as Row | null | undefined)?.kind !== "hub") return undefined;
  const text = textOf(q);
  const told = text.startsWith(WHAT_HAPPENED_AT);
  let heads = Array.isArray(q.heads) ? (q.heads as unknown[]).filter((h): h is string => typeof h === "string" && h.length > 0) : [];
  // None said (a copy from before they were): each thing's first line, or the message's.
  if (!heads.length) heads = told ? text.split("\n- ").slice(1).map((t) => t.split("\n")[0]!).filter(Boolean) : [text.split("\n")[0]!].filter(Boolean);
  if (!heads.length) return undefined;
  return { cmd: typeof q.cmd === "string" && q.cmd ? q.cmd : String(q.id), heads, told, woke: q.woke === true };
}

/** How the ids of the hub's told messages start (`hub.rs::TOLD`). */
const TOLD_ID = "told:";

/** How the line starts that ends what the hub tells a thread of the items it owns (`hub.rs::OWNER_REACT_LINE`). */
const OWNER_REACT_AT = "\n- React (your items): ";

/**
 * Whether a queued message is one the hub joins a wake drawn ahead into (`hub.rs::told_open_for`): one it told, in the
 * app, and on no routine's run's doing (`from_routine`): the wake is for what the member did, and waits apart from a
 * run's word on every thread (`hub.rs::same_mark`). Never what it told the thread of the items it owns, which waits in
 * a message of its own (`hub.rs::is_owner_message`).
 */
const joinable = (q: Row) =>
  q.local !== true && (q.by as Row | null | undefined)?.kind === "hub" && String(q.id).startsWith(TOLD_ID) && !q.via && !q.via_from && !q.via_group && !q.from_routine && !textOf(q).includes(OWNER_REACT_AT);

/** The member whose direct word a queued message carries (`directed_by`), the hub's or a wake's drawn ahead; else nothing. */
const wordOf = (q: Row): unknown => (q.directed_by as Row | null | undefined)?.member ?? undefined;

/**
 * The wakes drawn ahead (`aheads`, by id) that the turn the sync layer woke the thread for (`woke`) takes: those the hub
 * will have at the head of the queue, all that turn takes. A told one goes where the hub puts it: into the newest told
 * message waiting before it, the hub's or one drawn ahead of it too (an answer that woke nothing, another ask still
 * blocking), where both carry the same member's word or neither carries one (`hub.rs::same_word`; never an older one
 * past it), else its own place; a message of its own (a deliverable's) always its own. What is told after the thread
 * was woken joins nothing at the head, which its turn may be taking by then. None where nothing drawn here woke it.
 */
function wokenTakes(queued: Row[], aheads: ReadonlyMap<string, Ahead>): Set<string> {
  const out = new Set<string>();
  const last = queued.map((q) => aheads.get(String(q.id))?.woke === true).lastIndexOf(true);
  let open: { place: number; word: unknown } | undefined;
  for (const [idx, q] of queued.slice(0, last + 1).entries()) {
    const a = aheads.get(String(q.id));
    const word = wordOf(q);
    const place = a?.told && open && open.word === word ? open.place : idx;
    if (a && place === 0) out.add(String(q.id));
    if (a?.told || joinable(q)) open = { place, word };
  }
  return out;
}

/** Whether words hold every head of a wake drawn ahead: the hub's copy of it, or a message the hub joined it into. */
const holdsAhead = (text: string, a: Ahead) => a.heads.every((h) => text.includes(a.told ? `\n- ${h}` : h));

/** An inline row whose queued message a turn took: kept until its copy comes. */
interface Held {
  turn: InlineTurn;
  /** A wake drawn ahead of the hub, out of the queue: kept only until the hub's copy comes, briefly (`AHEAD_KEPT_MS`). */
  ahead?: Ahead;
  /** Its id in the hub's queue: one put back there under that id is the queue's to draw, never this one too. */
  qid: string;
  /** When it left the queue. */
  left: number;
  /** Where the transcript stood once it was read (-1 until then): its copy comes after it. */
  since: number;
  seenKeys?: Set<string>;
  /** A wake drawn ahead, first seen before the transcript was read (`Mark`). */
  pre?: true;
}

/**
 * Each thread's inline rows: those its queue held when last drawn, those a turn took, the copies taken, and those still
 * queued whose copies are in the transcript (`delivered`, kept apart: `pendingFor` lets go of its own on its own time).
 */
const inlineSeen = new Map<string, { queued: Map<string, InlineTurn>; held: Held[]; consumed: Set<string>; ahead: Map<string, Ahead>; marks: Map<string, Mark>; delivered: Map<string, string> }>();

/**
 * How long the rows waiting for a later turn stay in the foot once a turn ends with more queued (ms): the hub ends the
 * turn (`end_turn`, the thread `warm`) and hands the next one the head of the queue (`want_turn`) a beat after, and the
 * rows are not moved into the flow and back across that beat. As long as a copy may be a beat ahead (`AHEAD_MS`).
 */
export const TURN_HANDOFF_MS = AHEAD_MS;

/** Each thread's live turn when last drawn, and until when the rows it left queued stay for the next turn (0: not). */
const handoffs = new Map<string, { live: boolean; until: number }>();

/**
 * Whether the rows queued for a later turn stay so (`nextTurn`) though no turn streams now: one just ended with more
 * queued, the thread `warm` (the next turn a beat away), not blocked by an open ask of its own, for `TURN_HANDOFF_MS`
 * from the end at most. Let go of at once where no next turn comes soon: the thread waits for a slot (`queued`), is
 * settled, parked, failed or asleep, an ask blocks it, or the queue is empty.
 */
function handedOff(thread: string, state: string, queued: number, liveTurn: boolean, blocked: boolean, now: number): boolean {
  const was = handoffs.get(thread);
  if (liveTurn) {
    handoffs.set(thread, { live: true, until: 0 });
    return false;
  }
  const until = state !== "warm" || blocked || queued === 0 ? 0 : was?.live ? now + TURN_HANDOFF_MS : (was?.until ?? 0);
  if (until <= now) {
    handoffs.delete(thread);
    return false;
  }
  handoffs.set(thread, { live: false, until });
  wakeAt(until - now + 10);
  return true;
}

/** Whether a transcript row is an inline row's copy: of its kind, its words, and for an agent's, its sender. */
const sameRow = (t: Turn, x: InlineTurn) =>
  t.kind === x.kind && t.text === x.text && (x.kind !== "agent" || (t as Extract<Turn, { kind: "agent" }>).senderThread === x.senderThread);

/**
 * The hub's, routines', views' and other agents' queued messages a thread draws inline, the oldest first, as the rows
 * their copies will be: those its queue holds (above the slot's wait while it waits for room), and those a turn just
 * took, until their copies come (no blink between the queue letting go and the transcript writing it). Each is drawn
 * once, under a key no other row returned has.
 *
 * Only the head of the queue (the hub hands a turn only the head) may have its copy in the transcript already, the
 * queue a beat behind, and only for `AHEAD_MS` from when that copy was first seen here (as `aheadOfQueue`; longer with no
 * turn running, `answeredFor`), but for the one the running turn took (`taking`), whose copy is its own however far
 * behind the queue is: any other queued message of the same words is drawn. A message the hub puts back (`failed-`,
 * `folded-`) lets go of the row its turn took, so the two are never drawn side by side.
 *
 * `ready`, `windowStart` and a `state` of `""` read as `pendingFor`'s: until the transcript is read nothing is matched
 * to a copy nor marked where it stands. A row a turn took is kept only while a turn starts or runs (`running`, or the
 * row or transcript not read yet), until its copy comes, it gives up, its copy is scrolled past, or the thread settles:
 * one that leaves the queue while the thread waits for a slot (`queued`) was taken off it, never handed to a turn.
 *
 * `taking`: the queued message the running turn took, or may be taking (`turnTakes`), still in the queue until the node has it.
 * `liveTurn`: a turn streams at the thread's end (its own, or one run ahead while it waits). Every queued row but the
 * one taken is then for a later turn (`nextTurn`: drawn after the live end, not between the turn and it), and every
 * queued row but the one taken may be taken off the queue here (`qid`). Rows a turn took carry neither.
 * `blocked`: an open ask of the thread's own blocks it (`blockedByAsk`): a turn that ends with more queued leaves them
 * in the flow at once, no next turn coming, rather than for `TURN_HANDOFF_MS` (`handedOff`).
 * `runningSince`, `unsaid`: as `aheadOfQueue`'s.
 */
export function inlinePendingFor(
  thread: string,
  turns: Turn[],
  queued: Row[],
  state: string,
  now = Date.now(),
  ready = true,
  windowStart = 0,
  taking: string | null = null,
  liveTurn = false,
  blocked = false,
  runningSince = 0,
  unsaid = false,
): InlineTurn[] {
  tick();
  // A turn streams, or one just ended with more queued and the next is a beat away (`handedOff`): what waits stays
  // for a later turn, never moved into the flow and back.
  const later = handedOff(thread, state, queued.length, liveTurn, blocked, now) || liveTurn;
  const was = inlineSeen.get(thread);
  const consumed = new Set(was?.consumed ?? []);
  const recent = turns.slice(-RECENT);
  const seenAt = ready ? noteSeen(thread, turns, now) : new Map<string, number>();
  if (ready) noteTaking(thread, turns, unsaid ? null : taking, runningSince);
  // Copies taken by a message drawn earlier, or one gone now: never another's.
  const used = new Set(consumed);
  const copyIn = (x: InlineTurn, id: string) => recent.find((t) => sameRow(t, x) && t.at >= x.at - NEAR_SKEW_MS && free(t.key, id));
  // The same, of one the turn that began at `began` took (`takenCopy`).
  const takenIn = (x: InlineTurn, id: string, began: number) =>
    takenCopy(thread, turns, id, began, (t) => sameRow(t, x) && t.at >= Math.max(x.at, began) - COPY_SKEW_MS && free(t.key, id));
  // The same, of one out of the queue: by the turn seen to take it, where one was.
  const goneIn = (x: InlineTurn, id: string) => {
    const by = takings.get(thread)?.get(id);
    return by ? takenIn(x, id, by.began)?.turn : copyIn(x, id);
  };
  // One already taken for another queued message is not `id`'s, known still once the thread is drawn again.
  const free = (key: string, id: string) => !used.has(key) && (claimed(thread, key) ?? id) === id;
  // A copy known to be the queued message `id`'s: no other's from then on, `pendingFor`'s and a later drawing's too.
  const take = (key: string, id: string, text?: string) => (used.add(key), consumed.add(key), claimCopy(thread, key, id, text));
  const mark = () => {
    const m = markOf(turns);
    return { ...m, since: Math.max(m.since, windowStart) };
  };
  // A turn starts or runs, or it is not known yet whether one does: a row out of the queue may be on its way to it.
  const holding = state === "running" || state === "" || !ready;

  // What the queue holds now, read once: by id, as each is drawn inline (null for the member's and the like).
  const inQueue = new Set(queued.map((q) => String(q.id)));
  // Those another now holds (`coalesced_ids`): drawn in its row, and no copy of their own ever comes.
  const joined = new Set(queued.flatMap(joinedIds));
  // The first of those keeps its id until the hub puts them back, under a new one that no list says is the same
  // message: it is, where its sender sent it at the same moment (`at`, which the hub keeps).
  const sentAs = (sender: unknown, at: unknown) => `${String(sender)} ${Number(at)}`;
  const firsts = new Set(queued.filter((q) => putBack(String(q.id)) && joinedIds(q).length > 0).map((q) => sentAs((q.by as Row | null | undefined)?.thread, q.at)));
  const heldByBack = (x: InlineTurn) => x.kind === "agent" && firsts.has(sentAs(x.senderThread, x.at));
  // One the transcript shows already (`in_transcript`: put back by the hub once the turn that wrote it there failed) is
  // its row there, never drawn a second time while it waits, nor kept for a copy once a turn takes it: none comes.
  const live = queued.map((q) => ({ id: String(q.id), text: textOf(q), x: shownAlready(q) ? null : inlineTurn(q, thread, now) }));
  // The wakes drawn ahead of the hub the queue holds now (`Ahead`), by id.
  const aheadNow = new Map<string, Ahead>();
  // Where the transcript stood when each was first seen (read: only once the transcript is): kept while it is queued.
  const marks = new Map<string, Mark>();
  for (const q of queued) {
    const a = aheadOf(q);
    if (!a) continue;
    const id = String(q.id);
    aheadNow.set(id, a);
    // First seen before the transcript was read (`ahead` then, no mark): marked at the first read, as such (`pre`), its
    // copy maybe in already.
    const m = was?.marks.get(id) ?? (ready ? (was?.ahead.has(id) ? { ...mark(), pre: true as const } : mark()) : undefined);
    if (m) marks.set(id, m);
  }
  const woken = wokenTakes(queued, aheadNow);
  // The hub's copy of a wake drawn ahead: in its queue (its own, or a told message it was joined into), or in the
  // transcript (steered into a turn, or taken by one), written no earlier than the wake was drawn.
  const hubHolds = (a: Ahead) => queued.some((q) => q.local !== true && (q.by as Row | null | undefined)?.kind === "hub" && holdsAhead(textOf(q), a));
  // A steered copy comes after where the transcript stood when the wake was first seen (`m`): no clock compared, the
  // wake's `at` being the device's and the copy's the hub's. First seen before the transcript was read (`pre`, or no
  // mark yet): one stamped no more than the clocks may differ (`AHEAD_SKEW_MS`) before the wake was drawn, or one
  // after the first read's mark (a device more than that ahead of the hub).
  const aheadCopy = (a: Ahead, at: number, m?: Mark) =>
    ready
      ? recent.find((t) => t.kind === "sys" && !used.has(t.key) && ((m && after(t, m)) || ((!m || m.pre) && t.at >= at - AHEAD_SKEW_MS)) && holdsAhead(t.text, a))
      : undefined;
  // Taken back here (its command refused, as its caller says, `droppedHere`): gone at once, never a ghost.
  const aheadDropped = (id: string, a: Ahead) => dropped.has(id) || dropped.has(a.cmd);
  // Still queued, their copies in the transcript: never drawn from the queue again, nor kept once they leave it.
  const landed = new Map<string, string>();
  // Put back by the hub since it was last drawn: each lets go of one row its turn took, of its kind and words.
  const backs: InlineTurn[] = [];
  for (const e of live) if (e.x && putBack(e.id) && !was?.queued.has(e.id)) backs.push(e.x);
  const putBackFor = (x: InlineTurn) => {
    const i = backs.findIndex((b) => sameRow(b, x));
    if (i < 0) return false;
    backs.splice(i, 1);
    return true;
  };

  // Those a turn took before, the oldest first: kept until their copies come.
  const held: Held[] = [];
  for (const h of was?.held ?? []) {
    // Back in the queue under its own id, or held by another there: drawn from there, once.
    if (inQueue.has(h.qid) || joined.has(h.qid)) continue;
    // A wake drawn ahead of the hub: kept only until the hub's copy comes (drawn from there alone), it was refused, or a
    // beat has passed; a told one only while a turn starts or runs (the hub steers into a running turn).
    if (h.ahead) {
      if (aheadDropped(h.qid, h.ahead) || hubHolds(h.ahead)) continue;
      // Out of the queue before the transcript was read: marked at the first read, as such (`pre`).
      if (ready && h.since < 0) Object.assign(h, mark(), { pre: true as const });
      const c = aheadCopy(h.ahead, h.turn.at, h.since >= 0 ? h : undefined);
      if (c) {
        used.add(c.key);
        consumed.add(c.key);
        continue;
      }
      if (now - h.left > AHEAD_KEPT_MS || (h.ahead.told && !holding)) continue;
      held.push(h);
      continue;
    }
    if (ready && h.since < 0) Object.assign(h, mark());
    if (ready) {
      // After where the transcript stood when it was first read, or written no earlier than it was queued: one in the
      // transcript before that was first read (the hop crossed a reload or a switch back) is its copy too.
      const before = goneIn(h.turn, h.qid);
      const c = turns.find((t) => t === before || (sameRow(t, h.turn) && free(t.key, h.qid) && after(t, h)));
      if (c) {
        take(c.key, h.qid);
        continue;
      }
    }
    if (putBackFor(h.turn) || heldByBack(h.turn)) continue;
    if (now - h.left > GIVE_UP_MS || (ready && h.since >= 0 && windowStart > h.since) || !holding) continue;
    held.push(h);
  }

  // Those the queue held and no longer does, not taken back here: handed to a turn.
  for (const [id, x] of was?.queued ?? []) {
    if (inQueue.has(id) || dropped.has(id) || joined.has(id)) continue;
    // A wake drawn ahead of the hub, gone from the queue: its copy is the hub's (in the queue or the transcript now, drawn
    // from there alone), or still to come. The hub queues a told one with the command's own answer: with none here and
    // no turn to steer it into, the command was refused, and nothing is kept. A message of its own (a deliverable's
    // wake) the hub sends just after its answer: kept a beat for it (`AHEAD_KEPT_MS`).
    const a = was?.ahead.get(id);
    if (a) {
      if (aheadDropped(id, a) || hubHolds(a)) continue;
      const first = was?.marks.get(id);
      const c = aheadCopy(a, x.at, first);
      if (c) {
        used.add(c.key);
        consumed.add(c.key);
        continue;
      }
      if (a.told && !holding) continue;
      // Out of the queue in the very read that first reads the transcript: marked at this read, as first seen before it.
      held.push({ turn: x, qid: id, left: now, ahead: a, ...(first ?? (ready ? { ...mark(), pre: true as const } : { since: -1 })) });
      continue;
    }
    const mine = claimedBy(thread, id);
    if (mine !== undefined) (used.add(mine), consumed.add(mine));
    if (mine !== undefined || was?.delivered.has(id)) continue;
    if (ready) {
      const c = goneIn(x, id);
      if (c) {
        take(c.key, id);
        continue;
      }
    }
    if (!holding || putBackFor(x) || heldByBack(x)) continue;
    held.push({ turn: x, qid: id, left: now, ...(ready ? mark() : { since: -1 }) });
  }

  // Those the queue holds: drawn, but for the head while its copy is just in ahead of it.
  const current = new Map<string, InlineTurn>();
  const shown: InlineTurn[] = [];
  for (const [idx, { id, text, x }] of live.entries()) {
    if (!x) continue;
    current.set(id, x);
    // A wake drawn ahead of the hub: drawn until the hub's copy is in (a beat before the answer takes the queue's away),
    // and never with `qid`: the hub knows no message by its id, so it is never taken off the queue from here.
    const a = aheadNow.get(id);
    if (a) {
      if (hubHolds(a)) continue;
      const c = aheadCopy(a, x.at, marks.get(id));
      if (c) {
        used.add(c.key);
        continue;
      }
      // In the flow where the turn a wake itself starts takes it (`wokenTakes`). Behind a turn of the thread's own, or a
      // message at the head it does not join (that turn takes the head only), it waits for a later one, as the hub's will.
      shown.push(later && !woken.has(id) ? { ...x, nextTurn: true } : x);
      continue;
    }
    const mine = claimedBy(thread, id, text);
    if (mine !== undefined || was?.delivered.get(id) === text) {
      if (mine !== undefined) (used.add(mine), consumed.add(mine));
      landed.set(id, text);
      continue;
    }
    if (id === taking && !unsaid) {
      // The one the hub said the turn took: only a copy written since that turn began is its, and that one for good.
      const c = ready ? takenIn(x, id, runningSince) : undefined;
      if (c) {
        if (c.sure) (take(c.turn.key, id, text), landed.set(id, text));
        else used.add(c.turn.key);
        continue;
      }
    } else if (idx === 0 && ready) {
      const c = copyIn(x, id);
      if (c && state === "running" && !unsaid) noteWaited(thread, id);
      // No turn runs, and nothing known here keeps one from starting: answered before this device looked (`answeredFor`).
      const idle = (state === "warm" || state === "asleep") && !blocked;
      const left = c ? Math.max((seenAt.get(c.key) ?? now) + AHEAD_MS - now, idle ? answeredFor(thread, id, c, seenAt, now) : 0) : 0;
      if (c && left > 0) {
        used.add(c.key);
        wakeAt(left + 10);
        continue;
      }
    }
    shown.push(id === taking ? x : { ...x, qid: id, ...(later ? { nextTurn: true } : {}) });
  }

  // The copies taken are kept while they are among the last messages: older ones no queued message could match.
  if (ready) for (const k of [...consumed]) if (!recent.some((t) => t.key === k)) consumed.delete(k);
  if (current.size || held.length || consumed.size) inlineSeen.set(thread, { queued: current, held, consumed, ahead: aheadNow, marks, delivered: landed });
  else inlineSeen.delete(thread);

  let next = Infinity;
  for (const h of held) next = Math.min(next, h.left + (h.ahead ? AHEAD_KEPT_MS : GIVE_UP_MS) - now);
  if (next < Infinity) wakeAt(next + 10);
  // Each key once, whatever the queue and the rows kept say.
  const keys = new Set<string>();
  return [...held.map((h) => h.turn), ...shown].filter((x) => !keys.has(x.key) && !!keys.add(x.key));
}

/**
 * The inline row a new thread draws open (its first message, T5): the first drawn above the live end, unless the
 * member's own message comes before it (drawn as sent, `ahead`, or at the head of the queue). It is opened only when it
 * is the head of the queue, or a row a turn already took (no `qid`).
 */
export function firstInlineKey(current: InlineTurn[], queued: Row[], thread: string, ahead = 0): string | null {
  const first = current[0];
  if (!first || ahead > 0) return null;
  const head = queued[0];
  return !first.qid || (head !== undefined && isInlineQueued(head, thread)) ? first.key : null;
}

/**
 * A part of an element's id, safe in it and in `aria-controls`: letters, digits and `-` as they are, any other
 * character (`:` in a queued message's id, `_` too) as its code between underscores, so no two parts read the same.
 */
export function idPart(s: string): string {
  return s.replace(/[^A-Za-z0-9-]/g, (c) => `_${c.codePointAt(0)!.toString(16)}_`);
}
