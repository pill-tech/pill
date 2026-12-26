// One clock for everything that moves by hand here. It runs only while something asks it to; at rest there is no frame.
// A film of a moment is made by stepping it (`hand()` then `step(ms)`), CSS and Web Animations with it, so what is
// filmed is what the page does, to the frame.

import { lessMotion } from "../appearance/motion";

export type Tick = (dt: number) => boolean;

const live = new Set<Tick>();
let raf = 0;
let last = 0;
let byHand = false;
let slow = 1;
let blind = false;
/** Steps are being taken with nothing drawn (a film going to its next frame). */
export const unseen = (): boolean => blind;
const seen = new WeakSet<Animation>();

function turn(dt: number): void {
  for (const t of [...live]) if (!t(dt)) live.delete(t);
}
function frame(now: number): void {
  raf = 0;
  const dt = last ? Math.min((now - last) / 1000, 0.05) : 1 / 60;
  last = now;
  turn(dt * slow);
  if (!live.size || byHand) last = 0;
  // what began within this turn has asked for the next frame already: one loop, however many begin
  else if (!raf) raf = requestAnimationFrame(frame);
}
/** Runs `t` each frame until it says it is done (false). Running it again while it runs changes nothing. */
export function run(t: Tick): () => void {
  live.add(t);
  if (!raf && !byHand) raf = requestAnimationFrame(frame);
  return () => live.delete(t);
}
export const running = (): number => live.size;
export const filmed = (): boolean => byHand;
/** A moment that waits: kept by this clock, so a film waits with it. */
export function after(ms: number, f: () => void): () => void {
  let left = ms / 1000;
  return run((dt) => {
    left -= dt;
    if (left > 0) return true;
    f();
    return false;
  });
}

/** Once what was woken in this frame has been drawn: when what it stood in for may go. */
export const drawn = (f: () => void): (() => void) => after(20, f);

/** One that has just begun is held at its first frame: until the next step, no time has gone by. */
function hold(begun = true): void {
  for (const a of document.getAnimations()) {
    // one led by a scroll has no time of its own
    if (seen.has(a) || a.timeline !== document.timeline) continue;
    seen.add(a);
    if (begun || a.playState === "running") a.pause();
    // one that was under way when the film began goes on from where it was
    if (begun) a.currentTime = 0;
  }
}
function watch(): void {
  if (!byHand) return;
  hold();
  requestAnimationFrame(watch);
}
export const film = {
  hand(on = true): void {
    const was = byHand;
    byHand = on;
    if (on) {
      cancelAnimationFrame(raf);
      raf = 0;
      last = 0;
      if (!was) (hold(false), watch());
    } else if (live.size) raf = requestAnimationFrame(frame);
  },
  step(ms: number): void {
    turn(ms / 1000);
    hold();
    for (const a of document.getAnimations()) {
      if (!seen.has(a)) continue;
      const end = Number(a.effect?.getComputedTiming().endTime ?? 0);
      const t = Number(a.currentTime ?? 0) + ms;
      if (Number.isFinite(end) && t >= end) a.finish();
      else a.currentTime = t;
    }
  },
  /** Steps on without drawing: only the frame that is kept is drawn. */
  blind(on: boolean): void {
    blind = on;
  },
  slow(x: number): void {
    slow = x;
  },
};

export const less = (): boolean => lessMotion();

/** A spring: it keeps its speed when its end is moved, so a move is never cut, only bent. */
export class Spring {
  v = 0;
  constructor(
    public x: number,
    public k = 170,
    public c = 24,
    public to = x,
  ) {}
  set(x: number): this {
    this.x = this.to = x;
    this.v = 0;
    return this;
  }
  step(dt: number): boolean {
    let t = dt;
    while (t > 0) {
      const h = Math.min(t, 1 / 240);
      this.v += (this.k * (this.to - this.x) - this.c * this.v) * h;
      this.x += this.v * h;
      t -= h;
    }
    if (Math.abs(this.v) < 0.0015 && Math.abs(this.to - this.x) < 0.0006) {
      this.x = this.to;
      this.v = 0;
      return false;
    }
    return true;
  }
}
/** A spring by its feel: how long it takes about (seconds), and its bounce (0: none). */
export const springy = (x: number, secs: number, bounce = 0): Spring => {
  const w = (2 * Math.PI) / secs;
  return new Spring(x, w * w, 2 * w * (1 - bounce));
};

/** Eases, for a move with a set length. */
export const ease = {
  out: (t: number) => 1 - (1 - t) ** 3,
  outQuint: (t: number) => 1 - (1 - t) ** 5,
  inOut: (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2),
  inOutQuint: (t: number) => (t < 0.5 ? 16 * t ** 5 : 1 - (-2 * t + 2) ** 5 / 2),
  in: (t: number) => t * t * t,
};
