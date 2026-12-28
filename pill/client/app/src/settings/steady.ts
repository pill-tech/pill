// Switches that move as they are pressed: each row's own, never the list's. One write at a time goes out for a row
// (`inLane`); pressed again meanwhile, only where it ends up is sent; and one the hub refuses goes back, with why.
//
// The hub answers a write before its row reaches the device, so a move is held until the row is at the revision the hub
// applied it at (`rev`): let go on the answer, the switch would go back and forth. And the order a list opened in, kept.
// Pure: the hook round it, for every list of models, is `modelSwitches.tsx`.

import { createMemo } from "solid-js";
import { inLane } from "./writeLane";

export interface Sent {
  ok: boolean;
  /** The revision the hub applied it at; 0 where it changed nothing. */
  rev?: number;
  /** Why not, in words. */
  why?: string;
}
export interface Move {
  on: boolean;
  /** Held until the row reaches this revision; null while its write is out. */
  rev: number | null;
}

export interface PressesOf {
  /** What tells this list's rows from every other's (`writeLane.ts`). */
  lane: string;
  send: (key: string, on: boolean) => Promise<Sent>;
  /** A key's move; null: the row's own word again. */
  change: (key: string, move: Move | null) => void;
  /** Why a key's last choice was refused; "" as it is pressed again. */
  fault: (key: string, why: string, on: boolean) => void;
}

export function presses(o: PressesOf) {
  const want = new Map<string, boolean>();
  /** A choice waiting for the one before it to be answered. */
  const queued = new Set<string>();
  /** What the hub last took of a key and the highest revision it took one at, while its row may be behind. */
  const took = new Map<string, { on: boolean; rev: number }>();
  const press = (key: string, on: boolean): Promise<void> => {
    want.set(key, on);
    o.fault(key, "", on);
    o.change(key, { on, rev: null });
    if (queued.has(key)) return Promise.resolve();
    queued.add(key);
    return inLane(`${o.lane}:${key}`, async () => {
      queued.delete(key);
      const sent = want.get(key)!;
      const before = took.get(key);
      // Pressed there and back while one was out: the hub has it so already.
      const got = before?.on === sent ? { ok: true, rev: before.rev } : await o.send(key, sent).catch((): Sent => ({ ok: false }));
      if (got.ok) took.set(key, { on: sent, rev: Math.max(got.rev ?? 0, before?.rev ?? 0) });
      // A later choice settles it.
      if (queued.has(key)) return;
      // Refused: back to what the hub took last, else to its row.
      const now = took.get(key);
      o.change(key, now ? { on: now.on, rev: now.rev } : null);
      if (!got.ok) o.fault(key, got.why || "Not changed", sent);
    });
  };
  return {
    press,
    /** The row has caught up with a key's move, or its hub is another: its word stands. */
    forget: (key: string): void => void took.delete(key),
  };
}

/** Why the hub refused a switch: at a provider's limit, what to do about it. */
export function limitWords(reason: string): string {
  const most = /serves at most (\d+)/.exec(reason)?.[1];
  return most ? `${most} models at most. Turn one off first.` : "";
}

/** Rows in the places they had, those not seen before after them, by `cmp` among themselves once there were any. */
export function inPlaces<T>(rows: readonly T[], key: (row: T) => string, places: Map<string, number>, cmp?: (a: T, b: T) => number): T[] {
  const fresh = rows.filter((r) => !places.has(key(r)));
  if (places.size && cmp) fresh.sort(cmp);
  for (const r of fresh) places.set(key(r), places.size);
  return [...rows].sort((a, b) => places.get(key(a))! - places.get(key(b))!);
}

/** A list in the order it was first drawn in, whatever is switched since; `of` names the list: another starts anew. */
export function createPinned<T>(of: () => string, rows: () => readonly T[], key: (row: T) => string, cmp: (a: T, b: T) => number): () => T[] {
  let places = new Map<string, number>();
  let was = "";
  return createMemo(() => {
    const now = of();
    if (now !== was) (places = new Map()), (was = now);
    return inPlaces(rows(), key, places, cmp);
  });
}
