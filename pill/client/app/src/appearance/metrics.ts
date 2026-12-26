// The sizes the page is drawn at now, for script that must know them before anything is drawn (a turn's height, the turn
// scrubber's gutter). Written by `apply.ts`; at the defaults until then. No signals and no page, so a pure module may
// read it: `revision` moves with every change, for whatever keeps a number it worked out.

import { DEVICE_DEFAULTS, bubbleOf, columnOf, scalesOf, turnGapOf } from "./device";
import type { DevicePrefs, ReadingWidth } from "./types";

export interface Metrics {
  /** 1 at 100%: the interface's words, what is read, code. */
  text: number;
  read: number;
  mono: number;
  width: ReadingWidth;
  bubble: { share: number; most: number };
  /** Between two turns, px. */
  gap: number;
  /** Long lines of code go on below, where they scroll sideways otherwise: a block of them is taller. */
  wrap: boolean;
  revision: number;
}

const of = (d: DevicePrefs, coarse: boolean, wrap: boolean, revision: number): Metrics => ({ ...scalesOf(d), width: d.readingWidth, bubble: bubbleOf(d.readingWidth), gap: turnGapOf(d.density, coarse), wrap, revision });

let now: Metrics = of(DEVICE_DEFAULTS, false, false, 0);

export const metrics = (): Metrics => now;

const heard = new Set<() => void>();
/** Tells `f` once the page is drawn at other sizes: a list that keeps what it measured looks again. */
export function onMetrics(f: () => void): () => void {
  heard.add(f);
  return () => void heard.delete(f);
}

/** `revision` moves only where something did: a palette chosen measures nothing again. */
export function setMetrics(d: DevicePrefs, coarse = false, wrap = false): void {
  const next = of(d, coarse, wrap, now.revision);
  if (JSON.stringify(next) === JSON.stringify(now)) return;
  now = { ...next, revision: now.revision + 1 };
}

/** Said once what `setMetrics` took is on the page (`store.ts`). */
let told = 0;
export function metricsDrawn(): void {
  if (told === now.revision) return;
  told = now.revision;
  for (const f of [...heard]) f();
}

/** The thread's reading column in a pane `width` wide, px, at the member's reading width. */
export const threadColumn = (width: number, coarse = false): number => columnOf(now.width, width, coarse);
