// One ask, wherever it is: the device's copy while it is open (kept current), else the hub's record of it
// (`record.rows`), since the copy holds open asks only and lets one go once it is answered or withdrawn. A closed
// ask read once is kept a while, so opening its chip again shows it at once, and is read again behind it, since an
// answer can be taken back and given again. An ask the copy holds is never shown from what was kept.

import { createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { link, read, the } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { droppedHere } from "../thread/pending";
import { str } from "../ui";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

/** The most closed asks kept; the one read longest ago goes first. */
export const KEPT_MOST = 100;

const kept = new Map<string, Row>();
/** When each kept ask was read. */
const readAt = new WeakMap<Row, number>();
const asking = new Map<string, Promise<Row | null>>();
/**
 * As a notice's (`noticeRow.ts`): each forgetting is counted (`seq`), and the count at which an ask was last forgotten kept
 * (`forgotAt`); a hub's worth forgotten at once is a new era. A read started before either keeps nothing: it may hold an
 * answer taken back while it was on its way, or be another hub's.
 */
let seq = 0;
let era = 0;
const forgotAt = new Map<string, number>();

function keep(id: string, row: Row): void {
  kept.delete(id);
  if (str(row.state) === "open") return;
  kept.set(id, row);
  readAt.set(row, Date.now());
  while (kept.size > KEPT_MOST) kept.delete(kept.keys().next().value!);
}

/** A closed ask read before, if it is still kept. */
export function keptAsk(id: string): Row | undefined {
  return kept.get(id);
}

/** How long ago, in ms, the kept record of an ask was read: Infinity with none kept. */
export function keptSince(id: string): number {
  const row = kept.get(id);
  return row ? Date.now() - (readAt.get(row) ?? -Infinity) : Infinity;
}

/** The copy holds the ask (open), or an answer to it was just taken: what was kept of it is no longer what it is, nor what
 *  a read on its way will say. */
export function forgetAsk(id: string): void {
  kept.delete(id);
  asking.delete(id);
  forgotAt.set(id, ++seq);
}

/** Every ask read before: another hub's are none of this one's. */
export function forgetAsks(): void {
  kept.clear();
  asking.clear();
  forgotAt.clear();
  era++;
}

onHubSwitch(forgetAsks);

/**
 * How a read of the hub's record goes: `kept` takes a closed ask kept before; `again` reads the record, sharing a read
 * of the same id already going; `fresh` always starts a read of its own (one already going may predate an answer).
 */
export type Reading = "kept" | "again" | "fresh";

/** The screens of an ask open now, by its id: each told when an answer this device sent to it is taken. */
const taken = new Map<string, Set<() => void>>();

/**
 * An answer this device sent to `asks` (`ask.answer`, `ask.answer_many`), passed through: once the hub takes it, a
 * screen of one of them showing the hub's record (the copy does not hold the ask) reads that record again. Nothing else
 * would tell it: the copy says nothing of a row it never held, and it can miss an ask the hub had raised and closed
 * while the line was behind. Refused, the wake drawn ahead of the hub on the thread that asked goes at once
 * (`droppedHere`, by the command's id), never held for a copy that will not come. A pull request's action (NI-W2) is the
 * hub's own command, which draws no wake ahead: it names no id.
 */
export function answering<T extends { id?: string; answer: Promise<{ ok: boolean }> }>(asks: readonly string[], sent: T): T {
  sent.answer.then(
    (a) => {
      if (!a.ok) {
        if (sent.id) droppedHere(sent.id);
        return;
      }
      // What was kept of one is from before this answer (taken back and given again): never shown as how it ended.
      for (const id of new Set(asks)) forgetAsk(id);
      for (const id of new Set(asks)) for (const told of [...(taken.get(id) ?? [])]) told();
    },
    () => {},
  );
  return sent;
}

/**
 * Told each time an answer this device sent to `ask` is taken: for a screen that shows the hub's record of an ask the
 * copy let go of, and still answers a part of it. The way to stop.
 */
export function onAnswerTaken(ask: string, told: () => void): () => void {
  const screens = taken.get(ask) ?? new Set<() => void>();
  taken.set(ask, screens);
  screens.add(told);
  return () => {
    screens.delete(told);
    if (!screens.size && taken.get(ask) === screens) taken.delete(ask);
  };
}

/** The screens showing the hub's record of an ask now, by its id: each told when a check asked here may have moved it. */
const moved = new Map<string, Set<() => void>>();

/** A check asked here (a denied spend looked at again in Link) may have changed what the record says of `ask`, which the copy
 *  does not hold: a screen showing that record reads it again, what it shows staying meanwhile. A hub that tells the line a
 *  closed ask moved on says so itself (below, where the copy says it is gone again); this is for one that does not. One read
 *  is all of theirs, and the caller's: the record as it is now, none where it could not be read in time. */
export function askMoved(ask: string): Promise<Row | null> {
  const heard = inTime(fetchAsk(ask, "fresh"));
  for (const told of [...(moved.get(ask) ?? [])]) told();
  return heard;
}

/** The hub's record of an ask: `null` when there is none the member may see. */
export function fetchAsk(id: string, how: Reading = "kept"): Promise<Row | null> {
  if (how === "kept") {
    const had = kept.get(id);
    if (had) return Promise.resolve(had);
  }
  if (how !== "fresh") {
    const going = asking.get(id);
    if (going) return going;
  }
  const since = seq;
  const mine = era;
  const got = read<{ rows?: Row[] }>("record.rows", { collection: "asks", id }).then((r) => {
    const row = (r?.rows ?? []).find((x) => str(x.id) === id) ?? null;
    if (mine !== era || (forgotAt.get(id) ?? 0) > since) return row;
    if (row) keep(id, row);
    else kept.delete(id);
    return row;
  });
  asking.set(id, got);
  const done = () => asking.get(id) === got && asking.delete(id);
  got.then(done, done);
  return got;
}

/** The longest a press waits to hear how the record stands: a line that is up and slow holds nothing back longer. */
const HEARD_MS = 3_000;

/** What a read of the record says: none where it could not be read in time. */
async function inTime(read: Promise<Row | null>): Promise<Row | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((r) => (timer = setTimeout(() => r(null), HEARD_MS)));
  const row = await Promise.race([read.catch(() => null), late]);
  clearTimeout(timer);
  return row;
}

/**
 * An open ask's parts as the hub's record has them: which there are, which are required, when each is asked, and their
 * answers. One answered, taken out or made optional a moment ago elsewhere may not have reached the copy, and it can be
 * what decides whether the next answer closes the ask. A part this device has too (`parts`, read once the record is in)
 * keeps the words it is drawn with here, which are what the member answers, and an answer still on its way to the hub.
 * None when the ask is no longer open there, or the record could not be read in time.
 */
export async function partsHeard(id: string, parts: () => readonly Row[]): Promise<Row[] | null> {
  const row = await inTime(fetchAsk(id, "fresh"));
  if (!row || str(row.state) !== "open") return null;
  const mine = new Map(parts().map((p) => [str(p.id), p] as const));
  return ((row.parts as Row[] | undefined) ?? []).map((r) => {
    const p = mine.get(str(r.id));
    return p ? { ...p, required: r.required ?? true, when: r.when ?? null, answer: r.answer ?? p.answer ?? null } : r;
  });
}

export interface AskRow {
  /** The ask: the copy's while it holds it, else the hub's; the last one seen while an answer settles. */
  row: Accessor<Row | undefined>;
  /** Reading the hub's record, with nothing to show yet. */
  loading: Accessor<boolean>;
  /** Neither the copy nor the hub has it (or it is not the member's to see), and nothing of it is shown. */
  missing: Accessor<boolean>;
  /**
   * Why the hub's record could not be read. With a row shown while it settles, the row stays and the screen says the
   * answer is not yet confirmed (this device's answer, `sent`) or that the ask could not be refreshed (it left the copy
   * for another reason); with none, the screen says it could not be read.
   */
  error: Accessor<string | null>;
  /**
   * Answered and not yet confirmed: the copy let it go (drawn ahead of the hub, or taken) and the record is not yet
   * read. Nothing is answerable meanwhile; it ends when the record says it is closed, or when the copy has it open
   * again (the hub refused the answer). An answer this device gave before the screen opened (in Needs you, or on the
   * thread's card, the line down) settles the same way: what the record says shows, read only, until the hub has it.
   */
  settling: Accessor<boolean>;
  /** What settles is an answer this device gave, on its way to the hub (not an ask taken for another reason). */
  sent: Accessor<boolean>;
  /** Reads the hub's record again: after it could not be read, or while an answer settles. */
  retry: () => void;
}

/** How many times an ask that left the copy is read again while the hub's record still has it open. */
const AGAIN = 3;
const AGAIN_MS = 400;

const failed = (e: unknown) => (e instanceof Error ? e.message || t("inbox.couldNotRead") : String(e || t("inbox.couldNotRead")));

/** The ask as the device's copy has it now, when that is open and nothing of this device's is on its way for it. */
function openNow(k: string): Row | undefined {
  try {
    const row = the().row("ask", k);
    return row && str(row.state) === "open" && !the().pending("ask", k) ? row : undefined;
  } catch {
    return undefined; // Before the engine has started.
  }
}

/**
 * `resting`: the ask is drawn out of sight (made ready for its turn, or just left, `AskPanes.tsx`): its row is followed in
 * the device's copy, and the hub's record is read for nobody. Back in sight with nothing to show, it is read then.
 */
export function useAskRow(id: Accessor<string>, resting: Accessor<boolean> = () => false): AskRow {
  const [live, setLive] = createSignal<Row | null | undefined>(undefined, { ownedWrite: true });
  const [fetched, setFetched] = createSignal<Row | undefined>(undefined, { ownedWrite: true });
  const [last, setLast] = createSignal<Row | undefined>(undefined, { ownedWrite: true });
  const [loading, setLoading] = createSignal(false, { ownedWrite: true });
  const [missing, setMissing] = createSignal(false, { ownedWrite: true });
  const [error, setError] = createSignal<string | null>(null, { ownedWrite: true });
  const [settling, setSettling] = createSignal(false, { ownedWrite: true });
  const [sent, setSent] = createSignal(false, { ownedWrite: true });
  // Each read is counted: an answer for an earlier id, or overtaken by a later read or a row from the copy, is dropped.
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let current = "";
  // The copy has held the ask open since this screen opened (and it has not settled since): its leaving is an answer
  // settling.
  let wasLive = false;
  // Left the copy for good (not drawn ahead of the hub): the record is what says how it ended.
  let gone = false;
  // An answer from here the hub took, the copy not holding the ask: read only until the record is read again, which says
  // how it stands now (answered, or open with parts still asked), whatever it says.
  let confirming = false;

  /** The read of the record put off while the ask rests out of sight: only the last one asked for counts. */
  let owed: (() => void) | null = null;

  const stopReads = () => {
    owed = null;
    turn++;
    if (timer) clearTimeout(timer);
    timer = undefined;
  };

  /**
   * Reads the record once the copy has let the ask go for good, while an answer settles: closed, it is shown. A read
   * it overtakes never ends, so it says it is reading itself (`loading`, seen only while nothing is shown) and stops at
   * each of its ends: closed, gone, still open, or not read.
   */
  const settle = (k: string) => {
    if (untrack(resting)) return void (owed = () => settle(k));
    stopReads();
    const mine = turn;
    setError(null);
    setMissing(false);
    setLoading(true);
    const attempt = (n: number): void => {
      fetchAsk(k, "fresh").then(
        (row) => {
          if (mine !== turn) return;
          if (row && str(row.state) !== "open") {
            wasLive = false;
            setLoading(false);
            setFetched(() => row);
            setSettling(false);
            setSent(false);
            return;
          }
          // Still open on the hub (its answer a moment behind), or not there: read again, a few times.
          if (n + 1 < AGAIN) {
            timer = setTimeout(() => mine === turn && attempt(n + 1), AGAIN_MS);
            return;
          }
          if (!row) {
            // Gone from the record (deleted, or no longer the member's to see): nothing of it is left to show.
            wasLive = false;
            setLoading(false);
            setFetched(undefined);
            setLast(undefined);
            setSettling(false);
            setSent(false);
            setMissing(true);
            return;
          }
          setLoading(false);
          setError(t("inbox.notConfirmedYet"));
        },
        (e: unknown) => {
          if (mine !== turn) return;
          setLoading(false);
          setError(failed(e));
        },
      );
    };
    attempt(0);
  };

  /** Reads the record of an ask the copy does not hold; `quiet`: behind what is kept, so a failure leaves it shown. */
  const load = (k: string, how: Reading, quiet: boolean) => {
    if (untrack(resting)) return void (owed = () => load(k, how, quiet));
    stopReads();
    const mine = turn;
    if (!quiet) {
      setError(null);
      setMissing(false);
      setLoading(true);
    }
    fetchAsk(k, how).then(
      (row) => {
        if (mine !== turn) return;
        setLoading(false);
        setError(null);
        if (row) {
          setMissing(false);
          setFetched(() => row);
        } else {
          setFetched(undefined);
          setMissing(true);
        }
        // An answer on its way, and the record already says how the ask ended (or that it is gone): nothing settles.
        // Still open there, it stays shown read only until the hub has the answer. One the hub took already (`confirming`):
        // the record read since is how it stands, open or not.
        if (untrack(settling) && !gone && (confirming || !row || str(row.state) !== "open")) {
          confirming = false;
          setSettling(false);
          setSent(false);
        }
      },
      (e: unknown) => {
        if (mine !== turn) return;
        setLoading(false);
        if (!quiet) setError(failed(e));
      },
    );
  };

  // Keyed through a memo, as `useRow` is: an effect runs again whenever what its compute reads writes.
  const key = createMemo(() => id());
  createEffect(
    () => key(),
    (k) => {
      current = k;
      stopReads();
      wasLive = false;
      gone = false;
      confirming = false;
      const had = k ? keptAsk(k) : undefined;
      // Open in the device's copy, where the Inbox's list (or what was read ahead, `askWarm.ts`) holds it already: drawn on
      // the first frame, never a step later when the worker has said it again. One with an answer on its way waits for that
      // word, which says so.
      const now = k ? openNow(k) : undefined;
      setLive(() => now);
      setFetched(() => (now ? undefined : had));
      setLast(undefined);
      setLoading(false);
      setMissing(false);
      setError(null);
      setSettling(false);
      setSent(false);
      if (!k) return;
      let first = true;
      // An answer from here taken while the record's row is what shows (the copy does not hold the ask): read only, saying
      // it is on its way, until the record is read again; a read that fails says so, and is tried again when the line is
      // back. While the copy holds it, or an answer drawn ahead of the hub settles, the copy says how it moved.
      const told = () => {
        if (current !== k || untrack(live) || untrack(settling)) return;
        confirming = true;
        gone = false;
        setSettling(true);
        setSent(true);
        load(k, "fresh", false);
      };
      const untold = onAnswerTaken(k, told);
      const screens = moved.get(k) ?? new Set<() => void>();
      const reread = () => {
        // The read just begun for it (`askMoved`), not one more.
        if (current === k && !untrack(live) && !untrack(settling)) load(k, "again", true);
      };
      moved.set(k, screens.add(reread));
      const stop = the().watchRow("ask", k, (row, pending) => {
        if (current !== k) return;
        const opening = first;
        first = false;
        // The first look: what was kept shows at once and is read again behind it; else the record is read now.
        const readFirst = () => (had ? load(k, "again", true) : load(k, "kept", false));
        if (row) {
          // The copy's own, open: current, never what was kept, and what stays on screen if it leaves the copy.
          forgetAsk(k);
          stopReads();
          wasLive = true;
          gone = false;
          confirming = false;
          setLive(() => row);
          setLast(() => row);
          setFetched(undefined);
          setLoading(false);
          setMissing(false);
          setError(null);
          // Open again after leaving (the hub refused the answer): answerable again, and it says why where it was given.
          if (!pending) {
            setSettling(false);
            setSent(false);
          }
          return;
        }
        setLive(null);
        if (pending) {
          // Drawn ahead of the hub: an answer this device gave is on its way, given here or before this screen opened
          // (in Needs you, or on the thread's card, the line down). Whatever of it shows stays, nothing answerable, until
          // the hub has it; opened now, the record is read to show meanwhile, read only even while it says open.
          setSettling(true);
          setSent(true);
          gone = false;
          if (opening) readFirst();
          return;
        }
        // The record's read after an answer the hub took decides (or, failed, is tried again): the copy never held it.
        if (confirming) return;
        if (wasLive || untrack(settling)) {
          // Let go for good, after an answer (here or before) or taken: the record says how it ended.
          setSettling(true);
          gone = true;
          settle(k);
          return;
        }
        // Said gone again while its record shows (or is read): the ask moved on there, closed or not (what became of a
        // payment said no to). A read of its own, as one on its way may predate that; what shows stays meanwhile.
        if (!opening) return load(k, "fresh", !!untrack(fetched));
        readFirst();
      });
      return () => {
        stop();
        stopReads();
        untold();
        screens.delete(reread);
        if (!screens.size && moved.get(k) === screens) moved.delete(k);
      };
    },
  );

  /**
   * The record read again: an answer settling once the copy has let it go, else whatever the copy does not hold (an
   * answer on its way included: what the record says shows read only meanwhile).
   */
  const again = (k: string) => {
    if (untrack(settling) && gone) settle(k);
    else if (!untrack(live)) load(k, "fresh", false);
  };

  // In sight: what was put off is read.
  createEffect(resting, (rests) => {
    if (rests || !owed) return;
    const read = owed;
    owed = null;
    read();
  });

  // The hub's line back: a read that failed is tried again.
  createEffect(
    () => link(),
    () => {
      const k = untrack(() => current);
      if (k && untrack(error)) again(k);
    },
  );

  onCleanup(() => {
    current = "";
    stopReads();
  });

  // The copy's while it holds it; else the record's; else, while an answer settles, the last of it the copy held.
  const row = () => live() || fetched() || last();
  return {
    row,
    loading: () => loading() && !row(),
    missing: () => missing() && !row(),
    error,
    settling,
    sent,
    retry: () => {
      const k = untrack(() => current);
      if (k) again(k);
    },
  };
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillAskRows?: unknown }).__pillAskRows = { fetchAsk, keptAsk, kept, KEPT_MOST };
}
