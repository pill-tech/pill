// A stage: a canvas a capsule is drawn on. It draws while its scene moves and once more, finer, when it comes to rest.

import { behind, canDraw, draw, drained, ready, share, tooSlow, warm } from "./engine";
import type { Look, Scene } from "./engine";
import { filmed, run, running, unseen } from "./clock";
import { Ring } from "./ring";

export interface Play {
  /** The scene `dt` seconds on, whether it still moves, and whether it is a `cut`: not what was drawn, moved a little or
   *  drawn finer, but another picture. */
  (dt: number): { scene: Scene; moving: boolean; cut?: boolean };
}
const FILM_SPP = 3;
const REST_SPP = 12;
/** Under a finger the screen is small and close-set, and the graphics chip a tenth of a desk's. */
const coarse = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
/** How finely it is drawn while it moves, finest first: pixels a point (never more than the screen's), and looks at each. */
const STEPS: readonly { dpr: number; spp: number }[] = coarse
  ? [{ dpr: 2, spp: 2 }, { dpr: 2, spp: 1 }, { dpr: 1.5, spp: 1 }, { dpr: 1.1, spp: 1 }]
  : [{ dpr: 3, spp: 3 }, { dpr: 3, spp: 2 }, { dpr: 2, spp: 2 }, { dpr: 1.5, spp: 2 }, { dpr: 1.2, spp: 1 }];
/** What a frame may take of the graphics chip (ms): well within one, with the page's own drawing beside it (a phone's is
 *  16 ms, a desk's may be 8). */
const FRAME_MS = coarse ? 7 : 5;
/** What a million looks take it (ms): a guess on the safe side until it is measured (`prepare`). */
const GUESS = coarse ? 14 : 2;
let cost = GUESS;

/** The finest step to start from: what it was found to keep up with, for every stage from then on. */
let level = 0;
/** Frames late, lately; how many have been in time since, and how many it takes to try a step finer again. */
let late = 0;
let good = 0;
let trust = 90;
/** At the last step, how many came far too late. */
let hopeless = 0;
/** Too slow even so: what is on screen stays where it is, and is still (`Stage.tick`). */
let still = false;
/** Far too late (ms), and so late that a page busy with something else for once is as likely. */
const FAR_MS = 55;
const STALL_MS = 400;
/** What a million looks took (ms) in the shortest of the frames that came far too late: what drawing takes here, at the
 *  most, where it was never measured. */
let least = Infinity;
/** Pictures from now on, and what is on screen at rest: both at once, however it was found out. */
function giveUp(): void {
  still = true;
  if (least < Infinity) cost = Math.max(cost, least);
  tooSlow();
}
/** Told how long each frame took while one is drawn, the one before it, and how many looks it drew (millions): whatever
 *  was measured, this is what is so. A saver's 30 a second is slow too, and drawn at the last step. `hopeful`: what is
 *  done once it looks too slow even so, where its frames alone do not say that (`StageOptions.unsure`). */
function paced(ms: number, at: number, before: number, looks: number, hopeful: () => void = giveUp): void {
  const stall = ms > STALL_MS;
  // busy with something else for once: after one that was far too late as well, it is the drawing
  if (stall && before <= FAR_MS) return;
  const slow = ms > 24;
  late = slow ? late + 1 : Math.max(0, late - 0.34);
  good = slow ? 0 : good + 1;
  // it was something else that was slow, and is over: finer again, less readily each time
  if (level && good > trust) return void (level--, (good = late = 0), (trust *= 3));
  if (at < STEPS.length - 1) {
    // two on end: no step between is so much lighter that it would be in time. One is late as any other is
    if (stall && before > STALL_MS) ((level = STEPS.length - 1), (late = 0));
    else if (late >= 4) ((level = at + 1), (late = 0));
    return;
  }
  // a stall is seconds of a page that answers nothing: a few are enough
  if (ms > FAR_MS && looks) least = Math.min(least, ms / looks);
  hopeless = ms > FAR_MS ? hopeless + (stall ? 3 : 1) : Math.max(0, hopeless - 1);
  if (hopeless > 14) hopeful();
}
/**
 * While nothing is waiting for it: has everything made, and measures what drawing takes on this device, by how much
 * longer a larger picture takes than a small one. A device that could not keep up at the last step is shown pictures.
 */
export function prepare(): void {
  warm(() => {
    if (cost === GUESS) void measure();
  });
}
/** Asked again this much later, where something else was going on: a page that has just opened is busy. */
const AGAIN_MS = 5_000;
let asked = 0;
let slowBefore = false;
/** Looked too slow, and not looked at again yet. */
let doubted = false;
const again = (): void => void setTimeout(() => void measure(), AGAIN_MS);
async function measure(): Promise<void> {
  // found too slow by its frames meanwhile, or with nothing to draw with
  if (!canDraw()) return;
  const got = await timed();
  if (got === null) {
    // one on screen, which would be counted with it, spends no try: it is asked again until that rests
    if (running() || ++asked < 5) again();
    return;
  }
  if (judged(got) === "unsure") again();
}
/** Whether a device that takes so long (ms) for a million looks is too slow for capsules that move: a phone's ring at the
 *  last step is an eighth of a million, and rougher than that, a picture is the better one. */
const tooMuch = (got: number): boolean => got * 0.128 > 14;
/** What was measured, taken as what drawing takes from now on, and what it says of this device. */
function judged(got: number): "fine" | "unsure" | "slow" {
  cost = got;
  doubted = false;
  if (!tooMuch(got)) return "fine";
  // only a device that is as slow a second time is one: the page's own work is in these times too
  if (slowBefore) return giveUp(), "slow";
  slowBefore = doubted = true;
  return "unsure";
}
/**
 * What drawing takes on this device, measured here and now if it is not known: for a large stage about to be drawn on
 * for the first time, which would else start on the safe side, and soft. The one who asks knows that nothing is drawn
 * meanwhile, and says so by `still`: once that is over, what was being measured is dropped. One found slow is measured
 * again a moment later, and is shown pictures if it is as slow then (`measure`): `doubt` is told as soon as it looks so,
 * and whoever waits for this only so long waits for the answer.
 */
export async function gauge(still: () => boolean, doubt: () => void = () => {}): Promise<void> {
  if (cost !== GUESS && !doubted) return;
  // found too slow by its frames meanwhile, or with nothing to draw with: there is nothing to wait for
  if (!canDraw()) return;
  // looked so already, while the page was idle: this is the second look
  if (doubted) doubt();
  const got = await timed(still, doubt);
  if (got === null || !still() || judged(got) !== "unsure") return;
  doubt();
  await new Promise<void>((r) => setTimeout(r, SOON_MS));
  const next = still() ? await timed(still) : null;
  // left meanwhile: asked again once the page is idle, as one found slow by `measure` is
  if (next === null || !still()) return again();
  judged(next);
}
/** The second look `gauge` takes is this much later: past what the page was busy with. */
const SOON_MS = 200;
/** One picture under way for longer than this (ms), of any size, may be a slow device's (`judged`). */
const LONG_MS = 65;
/** What the page does between two turns of its own, with nothing drawn: how long it is before this one has its turn (ms). */
async function turned(): Promise<number> {
  const from = performance.now();
  const turns = new MessageChannel();
  await new Promise<unknown>((r) => ((turns.port1.onmessage = r), turns.port2.postMessage(0)));
  turns.port1.close();
  return performance.now() - from;
}
/** Whether the page is held up (ms: `FAR_MS`) by something that is not the drawing: with all of that done, twice on end. */
async function heldUp(): Promise<boolean> {
  await drained();
  return (await turned()) > FAR_MS && (await turned()) > FAR_MS;
}
/**
 * What a million looks take (ms), the best of a few tries; null where it could not be told. A picture is known to be done
 * only once the page has a turn: `apart`, what the page takes to have one with nothing drawn, right before it or right
 * after it, is no part of what the picture took. What it held the page up for as it was asked for is: some browsers wait
 * for it there, and have it done by the time they go on.
 */
async function timed(alone: () => boolean = () => !running(), long: () => void = () => {}, apart = false): Promise<number | null> {
  const cv = document.createElement("canvas");
  const ring = new Ring();
  ring.rise.set(1);
  const { scene } = ring.play(1 / 60);
  const best = async (w: number, h: number, tries: number, over: () => void = () => {}): Promise<number | null> => {
    cv.width = w;
    cv.height = h;
    let ms = Infinity;
    let own = apart ? await turned() : 0;
    for (let i = 0; i < tries; i++) {
      // one being drawn meanwhile would be counted with it
      const from = performance.now();
      if (!alone() || !draw(cv, scene, { ground: "#1d1e1c", dark: true }, 1)) return null;
      // the page itself was held up by it: told before a timer that came due meanwhile has its turn
      const hold = performance.now() - from;
      if (hold > LONG_MS) over();
      const late = setTimeout(over, LONG_MS);
      const took = await drained();
      clearTimeout(late);
      const was = own;
      if (apart) own = await turned();
      ms = Math.min(ms, (apart ? hold : 0) + Math.max(0, took - Math.max(was, own)));
    }
    return ms;
  };
  // the first has the graphics chip make ready for it
  if ((await best(160, 100, 1, long)) === null) return null;
  const small = await best(160, 100, 3, long);
  if (small === null) return null;
  if (small >= 60) return small / 0.016;
  const large = await best(960, 600, 2, long);
  return large === null ? null : Math.max(0.3, (large - small) / 0.56);
}

export interface StageOptions {
  /** The surface it is drawn on, by its token; `auto`, whatever is painted behind it. */
  surface?: () => string;
  /** It is gone once it is still: it is not drawn finer then. */
  passing?: boolean;
  /** The page is busy with something else meanwhile: a late frame says nothing of the drawing. */
  busy?: boolean;
  /**
   * The page may be busy with something else meanwhile, and nobody knows when: its late frames draw it rougher as any
   * other's do, but before they turn it into a picture what drawing takes is measured, apart from what the page does.
   */
  unsure?: boolean;
  /**
   * It starts where it surely keeps up, and is drawn a step finer after every few frames in time, up to the finest: what
   * is measured is its own frames, not a guess. Late for several, it goes back a step; the second time, it stays there.
   */
  climb?: boolean;
  /** The device is too slow to show it moving, and it is about to be taken to its rest at once: what would go on by
   *  itself stops here. */
  rest?: () => void;
  /** The drawing was taken away, and is not to be had again: what waits for this to end is told. */
  lost?: () => void;
}
/** The longest a scene is taken on to its rest, in twentieths of a second. */
const REST_STEPS = 400;
/** Too slow to be shown moving, it is still drawn clean at rest: at two pixels a point and four looks each, or two where
 *  four would take longer than the first of these (ms in all), or not at all where two would take longer than the second. */
const CLEAN: readonly { spp: number; within: number }[] = [{ spp: 4, within: 2000 }, { spp: 2, within: 6000 }];
const CLEAN_DPR = 2;
/** Once it has been left alone this long (ms), and so much of it a frame (ms): the page goes on meanwhile. */
const CLEAN_AFTER = 300;
const CLEAN_MS = 16;
export class Stage {
  private gone = false;
  private on = false;
  private seen = true;
  private io: IntersectionObserver | null = null;
  private mo: MutationObserver;
  private lastAt = 0;
  /** How long the frame before took (ms). */
  private before = 0;
  /** Frames since it woke: the first few carry what woke it. */
  private frames = 0;
  /** The first row still to be drawn finer, at rest. */
  private row = 0;
  private rest: Scene | null = null;
  /** The clean one being drawn, on a canvas of its own: it is shown once all of it is there. */
  private clean: { scene: Scene; cv: HTMLCanvasElement; spp: number; from: number; row: number } | null = null;
  /** Looks it was last drawn with (millions). */
  private looks = 0;
  first: (() => void) | null = null;
  /** Another stage draws what this one shows: it waits, and steps nothing. */
  hold = false;

  constructor(
    readonly cv: HTMLCanvasElement,
    private w: number,
    private h: number,
    private play: Play,
    private o: StageOptions = {},
  ) {
    this.mo = new MutationObserver(() => {
      this.lit = null;
      // what is there is in the other theme: it is drawn whole, never in bands over that
      this.drawn = false;
      this.wake();
    });
    this.mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-mode", "data-u-look"] });
    document.addEventListener("visibilitychange", this.back);
    if (typeof IntersectionObserver !== "undefined") {
      this.io = new IntersectionObserver((es) => {
        this.seen = es[es.length - 1]!.isIntersecting;
        if (this.seen) this.wake();
      });
      this.io.observe(cv);
    }
    this.wake();
  }
  size(w: number, h: number): void {
    if (w === this.w && h === this.h) return;
    this.w = w;
    this.h = h;
    // what was drawn has another shape: it is drawn anew, never pulled into this one
    this.drawn = false;
    this.wake();
  }
  wake(): void {
    // what was being drawn finer is not what it is any more
    this.rest = this.clean = null;
    if (this.on || this.gone || this.hold) return;
    this.on = true;
    this.lit = null;
    this.lastAt = this.frames = this.before = 0;
    run(this.tick);
  }
  /** A page back from behind others may have lost what was drawn on it. */
  private back = (): void => {
    // the time away is no frame's, and the frame before it says nothing of the next
    this.lastAt = this.before = 0;
    if (document.visibilityState === "visible") this.wake();
  };
  /** Draws it here and now: what takes over from another stage is there before that one goes. */
  now(): void {
    this.wake();
    this.due = true;
    this.tick(0);
    this.due = false;
  }
  /** It is to be drawn whatever the graphics chip still has to do. */
  private due = false;
  dispose(): void {
    this.gone = true;
    this.clean = null;
    this.io?.disconnect();
    this.mo.disconnect();
    document.removeEventListener("visibilitychange", this.back);
  }
  /** What is painted behind it. */
  private under(): string {
    for (let e = this.cv.parentElement; e; e = e.parentElement) {
      const m = /^rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)$/.exec(getComputedStyle(e).backgroundColor);
      if (m && Number(m[4] ?? 1) > 0.98) return `#${[m[1], m[2], m[3]].map((x) => Number(x).toString(16).padStart(2, "0")).join("")}`;
    }
    return "";
  }
  /** The surface it is on, looked for once each time it wakes. */
  private lit: Look | null = null;
  private look(): Look {
    if (this.lit) return this.lit;
    const dark = document.documentElement.dataset.mode !== "paper";
    const on = this.o.surface?.() ?? "--u-ground";
    const own = on === "auto" ? this.under() : getComputedStyle(this.cv).getPropertyValue(on).trim();
    return (this.lit = { ground: /^#[0-9a-f]{6}$/i.test(own) ? own : dark ? "#121311" : "#f4f4f1", dark });
  }
  private tick = (dt: number): boolean => {
    if (this.gone || this.hold) return (this.on = false);
    if (!ready()) {
      this.on = false;
      this.o.lost?.();
      return false;
    }
    // Too slow to be shown moving, and staying: taken at once to where it comes to rest.
    const rests = still && !this.o.passing && !this.o.busy && !filmed();
    if (rests) this.o.rest?.();
    let { scene, moving, cut } = this.play(dt);
    // drawn whole, never in bands over the one before; and if this frame goes undrawn, the next that is drawn is
    if (cut) this.drawn = false;
    if (rests) for (let i = 0; moving && i < REST_STEPS; i++) ({ scene, moving } = this.play(0.05));
    if (!this.seen && !filmed()) {
      // out of sight: its springs go on, nothing is drawn, and no frame is timed
      this.lastAt = this.before = 0;
      if (!moving) this.on = false;
      return moving;
    }
    if (unseen() && !this.first) return true;
    // measured meanwhile: its springs go on, and what is there stays; it is drawn whole as soon as that is over
    if (this.asking && !this.due && !filmed()) {
      this.drawn = false;
      this.rest = this.clean = null;
      this.lastAt = this.frames = this.before = 0;
      return true;
    }
    if (filmed()) {
      this.paint(scene, 3, moving ? FILM_SPP : REST_SPP);
      return (this.on = moving);
    }
    // The chip is not done with the last one: this frame goes undrawn, and the page on. It is no frame in time either: the
    // next one drawn is timed from the last that was.
    if (!this.due && behind()) {
      if (moving) this.rest = this.clean = null;
      return (this.on = moving || !this.o.passing);
    }
    const now = performance.now();
    if (moving && this.lastAt && this.o.climb) this.climbed(now - this.lastAt);
    if (moving) {
      if (this.lastAt) {
        const ms = now - this.lastAt;
        if (++this.frames > 3 && !this.o.busy) paced(ms, this.at, this.before, this.looks, this.o.unsure ? () => void this.ask() : undefined);
        this.before = ms;
      }
      this.lastAt = now;
      this.rest = this.clean = null;
      const { dpr, spp } = STEPS[(this.at = Math.max(0, this.fit(scene) - this.lift))]!;
      this.paint(scene, dpr, spp);
      return true;
    }
    this.lastAt = 0;
    if (rests) {
      this.rest = null;
      if (this.clean) return (this.on = this.sharpen(now));
      // at once as lightly as it can be, so a letter typed is there; and clean, once it is left alone
      const { dpr, spp } = STEPS[STEPS.length - 1]!;
      this.paint(scene, dpr, spp);
      return (this.on = this.begin(scene, now));
    }
    return (this.on = !this.o.passing && this.settle(scene));
  };
  /** Steps finer than was thought to fit, found out frame by frame (`climb`). */
  private lift = 0;
  /** The screen's own beat (ms), from the first frames, drawn where it surely keeps up. */
  private beat = 0;
  private firsts: number[] = [];
  private easy = 0;
  private lates = 0;
  private strikes = 0;
  private climbed(ms: number): void {
    // a page that was away says nothing
    if (ms > 400) return;
    if (!this.beat) {
      if (this.firsts.push(ms) === 7) this.beat = Math.min(17, this.firsts.sort((a, b) => a - b)[3]!);
      return;
    }
    if (ms < this.beat * 1.5) {
      this.lates = Math.max(0, this.lates - 0.25);
      if (this.strikes < 2 && this.at > 0 && ++this.easy >= 6) ((this.easy = 0), this.lift++);
      return;
    }
    // one late by itself is the page's own doing (words being set): it is the drawing's when they go on being late
    this.easy = 0;
    if (++this.lates < 3 || !this.lift) return;
    this.lates = 0;
    this.strikes++;
    this.lift--;
  }
  /** The step it was last drawn at. */
  private at = 0;
  /** The finest step at which this fits its frame. */
  private fit(scene: Scene): number {
    const own = globalThis.devicePixelRatio || 1;
    const area = this.w * this.h * share(scene, this.w, this.h);
    const i = STEPS.findIndex(({ dpr, spp }, i) => i >= level && ((area * Math.min(own, dpr) ** 2 * spp) / 1e6) * cost <= FRAME_MS);
    return i < 0 ? STEPS.length - 1 : i;
  }
  /** The whole of it, at so many pixels a point. */
  private paint(scene: Scene, dpr: number, spp: number): void {
    const k = Math.min(globalThis.devicePixelRatio || 1, dpr);
    const W = Math.round(this.w * k);
    const H = Math.round(this.h * k);
    if (this.cv.width !== W || this.cv.height !== H) {
      this.cv.width = W;
      this.cv.height = H;
    }
    this.looks = (W * H * share(scene, this.w, this.h) * spp) / 1e6;
    this.drawn = draw(this.cv, scene, this.look(), spp);
    const f = this.first;
    this.first = null;
    f?.();
  }
  /** Whether a clean one is to be drawn, and how finely. */
  private begin(scene: Scene, now: number): boolean {
    const k = Math.min(globalThis.devicePixelRatio || 1, CLEAN_DPR);
    const W = Math.round(this.w * k);
    const H = Math.round(this.h * k);
    const once = ((W * H * share(scene, this.w, this.h)) / 1e6) * cost;
    const as = CLEAN.find((c) => once * c.spp <= c.within);
    if (!as) return false;
    const cv = document.createElement("canvas");
    cv.width = W;
    cv.height = H;
    this.clean = { scene, cv, spp: as.spp, from: now + CLEAN_AFTER, row: 0 };
    return true;
  }
  /** Draws the next band of it; all there, shows it. Whether there is more to do. */
  private sharpen(now: number): boolean {
    const c = this.clean!;
    if (now < c.from) return true;
    const { width: W, height: H } = c.cv;
    const rows = Math.min(H - c.row, Math.max(1, Math.floor((CLEAN_MS * 1e6) / (cost * W * c.spp))));
    if (!draw(c.cv, c.scene, this.look(), c.spp, [c.row, rows])) return (this.clean = null), false;
    if ((c.row += rows) < H) return true;
    this.cv.width = W;
    this.cv.height = H;
    this.cv.getContext("2d")?.drawImage(c.cv, 0, 0);
    this.clean = null;
    return false;
  }
  /** What is drawn on it may stay until each band of a finer one is there. */
  private drawn = false;
  /** What drawing takes is being measured (`ask`): nothing is drawn of its own meanwhile, and no frame is timed. */
  private asking = false;
  /**
   * Its frames came far too late for long enough: is it the drawing? Too slow only if it is so twice, a moment apart. If
   * it is not, they are forgotten; and with no answer (it left the page meanwhile) they go on counting, whoever's are next.
   */
  private ask = async (): Promise<void> => {
    if (this.asking) return;
    const alone = () => !this.gone && !this.hold && canDraw() && running() <= 1 && document.visibilityState === "visible";
    /** What a million looks take (ms) if that is too slow, 0 if it is not, and null if it could not be told. */
    const look = async (): Promise<number | null> => {
      if (!alone()) return null;
      if (await heldUp()) return alone() ? 0 : null;
      const got = await timed(alone, undefined, true);
      return got === null || !alone() ? null : tooMuch(got) ? got : 0;
    };
    this.asking = true;
    try {
      // once the frame that asks has drawn what it still has to
      await null;
      let got = await look();
      if (got) {
        await new Promise<void>((r) => setTimeout(r, SOON_MS));
        const next = await look();
        got = next && Math.min(got, next);
      }
      if (got === null) return;
      if (got) {
        // the small pictures it is told from take longer for their size than one of its own
        least = Math.min(least, got);
        return giveUp();
      }
      hopeless = 0;
      least = Infinity;
    } finally {
      this.asking = false;
    }
  };
  /** At rest: at the screen's own pixels, finer from the top, a band a frame. Whether there is more to do. */
  private settle(scene: Scene): boolean {
    if (!this.rest) {
      this.rest = scene;
      this.row = 0;
      if (this.drawn) this.stretch();
      else this.paint(scene, 3, 2);
      return true;
    }
    const { width: W, height: H } = this.cv;
    const rows = Math.min(H - this.row, Math.max(8, Math.floor((FRAME_MS * 1e6) / (cost * W * REST_SPP))));
    if (rows <= 0 || !draw(this.cv, this.rest, this.look(), REST_SPP, [this.row, rows])) return (this.rest = null), false;
    this.row += rows;
    if (this.row < H) return true;
    this.rest = null;
    return false;
  }
  /** What it last drew as it moved, at the size it rests at: what is there until each band of it is. */
  private stretch(): void {
    const { cv } = this;
    const k = Math.min(globalThis.devicePixelRatio || 1, 3);
    const W = Math.round(this.w * k);
    const H = Math.round(this.h * k);
    if ((cv.width === W && cv.height === H) || !cv.width || !cv.height || !W || !H) return;
    const was = document.createElement("canvas");
    was.width = cv.width;
    was.height = cv.height;
    was.getContext("2d")?.drawImage(cv, 0, 0);
    cv.width = W;
    cv.height = H;
    const c = cv.getContext("2d");
    if (!c) return;
    c.imageSmoothingQuality = "high";
    c.drawImage(was, 0, 0, W, H);
  }
}
