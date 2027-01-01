// The next asks made ready while the member reads this one, so the one that comes after an answer is there at once: the
// open ask says which come next in its order (`wantNext`), and for the first few of them what they draw is read now, once
// the page is at rest: their pinned files' list (`warmPins`, which `AskPin` draws from on its first frame), their pages'
// words, and the rows that say where they come from, held current. The first of them are drawn too, out of sight
// (`AskPanes.tsx`). Nothing here answers, marks as read or shows anything, and a read that fails is left to the ask's own
// screen, which reads and says so itself.

import { createSignal, untrack } from "solid-js";
import type { Row } from "@pill/sync";
import { lineReady, the } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { readPins } from "../deliverables/readPins";
import type { PinsRead } from "../deliverables/hubBridge";
import { askPageIds } from "./askReviewNotes";
import { readPage } from "./pageCache";
import { pinsExpected } from "./askPin";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** How many of the asks that come next are read ahead. */
export const WARM_MOST = 3;

const [next, setNext] = createSignal<readonly string[]>([], {
  ownedWrite: true,
  equals: (a, b) => a.length === b.length && a.every((id, i) => id === b[i]),
});
/** The asks that come next after the one open, the nearest first (`WARM_MOST` at most). */
export const nextAsks = next;

/** Runs `run` once the page is at rest after what was just drawn; the way to call it off. */
export function whenIdle(run: () => void, atMost = 500): () => void {
  if (typeof requestIdleCallback === "function") {
    const id = requestIdleCallback(run, { timeout: atMost });
    return () => cancelIdleCallback(id);
  }
  const id = setTimeout(run, 50);
  return () => clearTimeout(id);
}

// ---- The pinned files of an ask ---------------------------------------------------------------------------------------

/** A read of an ask's pins, by the row's own word of them (`pinsKeyOf`): one made for an older word is never drawn. */
interface WarmPins {
  key: string;
  read: PinsRead | null;
}
const pins = new Map<string, WarmPins>();
const PINS_KEPT = 24;

/** What an ask's row says of its pins, as one word: `AskPin` reads them again when it moves. */
export const pinsKeyOf = (count: number | undefined, pinsRev: number | undefined, askRev: number | string | undefined): string => (count === undefined ? `row|${askRev ?? ""}` : `${pinsRev ?? 0}|${count}`);

/** The pins of `ask` as last read for `key`, if they were. */
export const warmPins = (ask: string, key: string): PinsRead | null => {
  const w = pins.get(ask);
  return w && w.key === key ? w.read : null;
};

/** The pins of `ask` as just read for `key`, by whoever read them: the ask opened again draws them at once. */
export function keepPins(ask: string, key: string, read: PinsRead): void {
  pins.delete(ask);
  pins.set(ask, { key, read });
  while (pins.size > PINS_KEPT) pins.delete(pins.keys().next().value!);
}

/** Every pin read before: another hub's are none of this one's. */
export function forgetWarm(): void {
  pins.clear();
  drop([...held.keys()]);
  setNext([]);
}
onHubSwitch(forgetWarm);

function readAheadPins(row: Row): void {
  const ask = str(row.id);
  const count = pinsExpected(row.pinned_deliverables_count);
  // Only where its row says it pins some: one that says nothing (an older hub) is left to its own screen.
  if (!count) return;
  const key = pinsKeyOf(count, Number(row.pins_rev ?? 0) || undefined, row.rev as number | undefined);
  if (pins.get(ask)?.key === key) return;
  pins.set(ask, { key, read: null });
  void readPins({ ask }).then(
    (r) => void (pins.get(ask)?.key === key && keepPins(ask, key, r)),
    () => void (pins.get(ask)?.key === key && !pins.get(ask)?.read && pins.delete(ask)),
  );
}

// ---- The asks that come next -------------------------------------------------------------------------------------------

/** What each ask read ahead holds current: the ways to let go. */
const held = new Map<string, () => void>();
function drop(ids: readonly string[]): void {
  for (const id of ids) {
    held.get(id)?.();
    held.delete(id);
  }
}

/** Reads ahead for one ask: its row held current, and what its row names read as it comes. */
function warm(id: string): () => void {
  const stops: Array<() => void> = [];
  const rows = new Set<string>();
  let off = false;
  const keep = (kind: string, key: string, then?: (row: Row) => void) => {
    if (off || !key || rows.has(`${kind}:${key}`)) return;
    rows.add(`${kind}:${key}`);
    stops.push(the().watchRow(kind, key, (row) => !off && row && then?.(row)));
  };
  keep("ask", id, (row) => {
    // Where it comes from: its thread and that thread's role, the task it is about.
    keep("thread", str(row.thread), (t) => keep("role", str(t.role)));
    keep("item", str(row.item));
    readAheadPins(row);
    for (const page of askPageIds(row)) void readPage(page).catch(() => {});
  });
  return () => {
    off = true;
    for (const stop of stops.splice(0)) stop();
  };
}

let calledOff: (() => void) | null = null;
/**
 * The open ask's word of which come next (`ids`, the nearest first): read ahead once the page is at rest, the ones no
 * longer next let go. None: nothing is read ahead any more.
 */
export function wantNext(ids: readonly string[]): void {
  const want = ids.slice(0, WARM_MOST);
  setNext(want);
  calledOff?.();
  calledOff = whenIdle(() => {
    calledOff = null;
    drop([...held.keys()].filter((id) => !want.includes(id)));
    // The line down, a read would wait on it: nothing is asked ahead (the ask open says again what is next as that moves).
    const up = untrack(lineReady);
    for (const id of want) {
      if (!up || held.has(id) || id.startsWith("irq_")) continue;
      try {
        held.set(id, warm(id));
      } catch {
        // Before the engine has started: the ask's own screen reads it.
      }
    }
  });
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillAskWarm?: unknown }).__pillAskWarm = { nextAsks, warmPins, held: () => [...held.keys()], wantNext };
}
