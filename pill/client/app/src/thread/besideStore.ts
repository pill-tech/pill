// The file a thread shows beside it (DELIVERABLES_UNIFIED_SPEC 11.2): the thread's one side region holds the lineage
// or one file, never both. This is the file's half: which file each thread has beside it, kept while the app is open,
// so Expanded's "Show beside the thread" and a card's Open land in the same place, and Back from Expanded returns to
// the thread with the file still beside it. Not a dialog: nothing here is drawn over the work.

import { createSignal } from "solid-js";
import { sheetAway } from "../kit/sheetAway";
import type { DeliverableTarget } from "../deliverables/DeliverableView";

export interface Beside {
  target: DeliverableTarget;
  /** `?note=`: Notes open at this note. */
  note?: string | null;
  /** `?rev=`: this revision. */
  rev?: string | null;
  /**
   * Shown over the thread's pane as Expanded (or Compare) in place: a file with no address of its own to expand to (one
   * the hub keeps, one still on this device, a path the thread names on no known machine). Left out: in the panel.
   */
  view?: "expanded" | "compare";
}

const [all, setAll] = createSignal<Readonly<Record<string, Beside>>>({}, { ownedWrite: true });

/**
 * The close steps of the surface beside each thread (DL-2A R-5): unsaved Office edits are saved before the file
 * goes. Set by the surface's host as it mounts (`DeliverableView`'s `closeCheck`), cleared as it goes.
 */
const checks = new Map<string, () => Promise<boolean>>();

/**
 * Each thread's newest choice of what is beside it (an open, a leave, a close), counted: an open or a leave that waited
 * on close steps lands only if no newer choice was made meanwhile, so a slow save's answer never brings back a file
 * the member closed or replaced since, nor takes away one they opened since.
 */
const choices = new Map<string, number>();
const choose = (thread: string): number => {
  const n = (choices.get(thread) ?? 0) + 1;
  choices.set(thread, n);
  return n;
};

/** Keeps (or, with null, drops) the close steps of the file beside `thread`. */
export function setBesideCheck(thread: string, check: (() => Promise<boolean>) | null): void {
  if (check) checks.set(thread, check);
  else checks.delete(thread);
}

/** Runs the close steps of the file beside `thread`: true to go on, false to stay (a save failed, the member said no). */
export async function mayLeaveBeside(thread: string): Promise<boolean> {
  const check = checks.get(thread);
  if (!check) return true;
  try {
    return await check();
  } catch {
    return false;
  }
}

/** What `thread` has beside it, or null. */
export function besideOf(thread: string): Beside | null {
  return all()[thread] ?? null;
}

/**
 * Puts a file beside `thread` (a second file replaces the first in place). The first file's close steps run first:
 * resolves false, and nothing changes, when they say stay, or when a newer choice was made while they ran.
 */
export async function openBeside(thread: string, b: Beside): Promise<boolean> {
  const mine = choose(thread);
  // Pressed in a sheet: that closes first, or the file would be drawn behind it.
  const away = sheetAway();
  if (away) await away;
  const was = all()[thread];
  if (was && !sameTarget(was.target, b.target) && !(await mayLeaveBeside(thread))) return false;
  // A newer choice was made while the close steps ran: it stands, and this one is dropped.
  if (choices.get(thread) !== mine) return false;
  setAll((m) => ({ ...m, [thread]: b }));
  return true;
}

/** Shows the file beside `thread` another way (the panel, Expanded or Compare in place): the same file, no close steps. */
export function setBesideView(thread: string, view: Beside["view"]): void {
  setAll((m) => {
    const b = m[thread];
    if (!b || b.view === view) return m;
    const next: Beside = { ...b };
    if (view) next.view = view;
    else delete next.view;
    return { ...m, [thread]: next };
  });
}

/**
 * Shows the file beside `thread` at another revision (Version history's `Rev N ▾`), or with null at its head again:
 * the same file, no close steps. Expanded from the panel carries it (`?rev=`).
 */
export function setBesideRev(thread: string, rev: string | null): void {
  setAll((m) => {
    const b = m[thread];
    if (!b || (b.rev ?? null) === rev) return m;
    const next: Beside = { ...b };
    if (rev) next.rev = rev;
    else delete next.rev;
    return { ...m, [thread]: next };
  });
}

/** Takes the file away from beside `thread`, at once: its surface already ran its close steps (its own Close). */
export function closeBeside(thread: string): void {
  choose(thread);
  setAll((m) => {
    if (!(thread in m)) return m;
    const next = { ...m };
    delete next[thread];
    return next;
  });
}

/** Takes the file away from beside `thread` once its close steps say go on (Escape, the scrim, the lineage). */
export async function leaveBeside(thread: string): Promise<boolean> {
  if (!all()[thread]) return true;
  const mine = choose(thread);
  if (!(await mayLeaveBeside(thread))) return false;
  // A newer choice was made while the close steps ran (another file opened, or this one closed): it stands.
  if (choices.get(thread) !== mine) return !all()[thread];
  closeBeside(thread);
  return true;
}

/** Whether two targets name the same file. */
export function sameTarget(a: DeliverableTarget | null | undefined, b: DeliverableTarget | null | undefined): boolean {
  if (!a || !b || a.kind !== b.kind) return false;
  switch (a.kind) {
    case "deliverable":
      return a.id === (b as typeof a).id;
    case "node":
      return a.path === (b as typeof a).path && (a.node ?? "") === ((b as typeof a).node ?? "");
    case "artifact":
      return a.attachment === (b as typeof a).attachment;
    case "page":
      return a.page === (b as typeof a).page;
    case "local":
      return a.blob === (b as typeof a).blob;
  }
}

/**
 * Where the reader was in a thread they left for its file Expanded (`#31183`): the turn at the top of the pane, how far
 * past its top the pane was scrolled, and the scroll itself. Back (or Show beside the thread) mounts the thread again,
 * and it lands where it was read, never snapped to its end. Kept only while the reader was scrolled up: at the end, the
 * thread opens at its end anyway.
 */
export interface Reading {
  /** The turn at the top of the pane (its `data-k`). */
  key: string;
  /** Where that turn's top was against the pane's (px; 0 or less). */
  offset: number;
  /** The pane's `scrollTop`, for a turn no longer drawn when the thread comes back. */
  top: number;
  /** When it was kept (ms): a reading older than `READING_MS` is the thread's to open at its end again. */
  at: number;
}

/** How long a reading is kept for Back (ms): a thread opened again long after opens at its end. */
export const READING_MS = 30 * 60_000;

const readings = new Map<string, Reading>();

/** Keeps (or, with null, drops) where the reader was in `thread` as they leave it for its file. */
export function keepReading(thread: string, r: Reading | null): void {
  if (r) readings.set(thread, r);
  else readings.delete(thread);
}

/** Where the reader was in `thread`, once: taken as the thread mounts again, so a later open lands at its end. */
export function takeReading(thread: string, now = Date.now()): Reading | null {
  const r = readings.get(thread) ?? null;
  readings.delete(thread);
  return r && now - r.at <= READING_MS ? r : null;
}
