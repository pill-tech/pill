// The modifiers under a finger: Ctrl, Alt, Meta and Shift, each off, held for the next key, or locked; and what a key
// held down does. Pure: the clock is passed in, and whoever draws them is told (`changed`).
//
// - A tap holds one for the next key; a second within `LOCK_MS` locks it; a tap on a locked one, or a later one on one
//   held for the next key, lets it go.
// - One held under a thumb while another key goes is held as on a keyboard, and lets go with the thumb.
// - They combine, and go with letters, the bar and the deck alike: `take()` says what a key goes with, and spends those
//   held for one key.

import { t } from "../i18n/t";
import "../i18n/catalogs/en/terminal";
import { NO_MODS } from "./input";
import type { Mods } from "./input";

export type ModName = keyof Mods;
export type ModState = "off" | "next" | "locked";
export type ModStates = Record<ModName, ModState>;

/** A second tap this soon locks. */
export const LOCK_MS = 300;
export const MOD_LABEL: Record<ModName, string> = { ctrl: "Ctrl", alt: "Alt", meta: "Meta", shift: "Shift" };
const NAMES: readonly ModName[] = ["ctrl", "alt", "meta", "shift"];
export const MODS_OFF: ModStates = { ctrl: "off", alt: "off", meta: "off", shift: "off" };

/** How one is said: `Alt`, `Alt, next key`, `Alt, locked`. */
export const modSaid = (name: ModName, state: ModState): string =>
  state === "off" ? MOD_LABEL[name] : t(state === "next" ? "terminal.foot.nextKey" : "terminal.foot.locked", { key: MOD_LABEL[name] });

export class ModKeys {
  private states: ModStates = { ...MODS_OFF };
  /** Under a thumb now, and whether a key went with it since. */
  private readonly held = new Map<ModName, { used: boolean }>();
  private last: { name: ModName; at: number } | null = null;
  private readonly changed: (now: ModStates) => void;
  private readonly now: () => number;

  constructor(changed: (now: ModStates) => void = () => undefined, now: () => number = () => performance.now()) {
    this.changed = changed;
    this.now = now;
  }

  get(): ModStates {
    return this.states;
  }

  /** What the next key goes with, spending nothing. */
  active(): Mods {
    const m: Mods = { ...NO_MODS };
    for (const n of NAMES) m[n] = this.states[n] !== "off" || this.held.has(n);
    return m;
  }

  /** What a key that goes now goes with: those held for one key are let go, those locked or under a thumb stay. */
  take(): Mods {
    const m = this.active();
    const next = { ...this.states };
    for (const n of NAMES) {
      const h = this.held.get(n);
      if (h) h.used = true;
      else if (next[n] === "next") next[n] = "off";
    }
    this.set(next);
    return m;
  }

  down(name: ModName): void {
    const at = this.now();
    const again = this.last?.name === name && at - this.last.at <= LOCK_MS;
    const was = this.states[name];
    this.last = { name, at };
    this.held.set(name, { used: false });
    this.set({ ...this.states, [name]: was === "off" ? "next" : was === "next" && again ? "locked" : "off" });
  }

  up(name: ModName): void {
    const h = this.held.get(name);
    this.held.delete(name);
    if (!h?.used) return;
    this.last = null;
    this.set({ ...this.states, [name]: "off" });
  }

  /** Pressed by what has no finger to lift (a screen reader's click). */
  tap(name: ModName): void {
    this.down(name);
    this.up(name);
  }

  /** All let go (another terminal on screen). */
  clear(): void {
    this.held.clear();
    this.last = null;
    this.set({ ...MODS_OFF });
  }

  private set(next: ModStates): void {
    if (NAMES.every((n) => next[n] === this.states[n])) return;
    this.states = next;
    this.changed(next);
  }
}

/** A key held down goes again after this long, then this often. */
export const REPEAT_AFTER_MS = 350;
export const REPEAT_EVERY_MS = 55;
/** A first repeat this late means the page was stopped, and the finger's lift may be waiting behind it: it is held back a
 * turn of `REPEAT_EVERY_MS` for the lift to be heard, this many times at most (a page always late repeats all the same). */
export const REPEAT_LATE_MS = 32;
export const REPEAT_LATE_TURNS = 3;
/** While this many inputs wait to be answered, a repeat is passed over: a slow line never runs on after the finger lifts. */
export const REPEAT_WAITS_AT = 4;
/** A finger this far off its key lets go of it. */
export const REPEAT_SLIP_PX = 16;

/** One key held down, going again and again until `stop`. A new one takes the last one's place. */
export class Repeat {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private every: ReturnType<typeof setInterval> | undefined;

  constructor(private readonly now: () => number = () => performance.now()) {}

  /** `send` again and again; `waiting` how many inputs are unanswered; `began` as the first repeat goes. */
  start(send: () => void, waiting: () => number, began: () => void = () => undefined): void {
    this.stop();
    const again = () => {
      if (waiting() < REPEAT_WAITS_AT) send();
    };
    const first = (ms: number, turns: number) => {
      const due = this.now() + ms;
      this.timer = setTimeout(() => {
        if (turns > 0 && this.now() - due > REPEAT_LATE_MS) return first(REPEAT_EVERY_MS, turns - 1);
        this.timer = undefined;
        began();
        again();
        this.every = setInterval(again, REPEAT_EVERY_MS);
      }, ms);
    };
    first(REPEAT_AFTER_MS, REPEAT_LATE_TURNS);
  }

  stop(): void {
    if (this.timer !== undefined) clearTimeout(this.timer);
    if (this.every !== undefined) clearInterval(this.every);
    this.timer = this.every = undefined;
  }

  get running(): boolean {
    return this.timer !== undefined || this.every !== undefined;
  }
}
