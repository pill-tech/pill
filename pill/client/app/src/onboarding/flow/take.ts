// The guide's one take: every capsule in it, from the first screen to the last, on one canvas and never cut. Each screen
// asks for a scene; the capsules go there from wherever they are. What they do is what the member just did: told one
// something and all of them know it; named the assistant and its name is printed; signed in and the cap goes on.
//
// A place on the page is in CSS pixels all the way through, and turned into the engine's units in one line (`caps`). It
// draws while something moves, and nothing at rest.

import type { Cap, Scene } from "../../craft/engine";
import type { Play } from "../../craft/stage";
import type { Finish } from "../../craft/finishes";
import { RING } from "../../craft/ring";
import { LOGO } from "../../craft/launch";
import { Spring, less, springy } from "../../craft/clock";
import { axis, clamp, mix, mul, smooth } from "../../craft/math";
import type { Q } from "../../craft/math";

/** The scenes, by the step each is of. */
export type Act = "meet" | "join" | "name" | "power" | "mac" | "phone" | "agent" | "ready";
/** How far connecting to another device has come: not yet (or it failed), asking it, it decides, it is there. */
export type Link = "off" | "near" | "held" | "on";
/** The page as it is laid out now: its size, and the room the capsules have on it. */
export interface Floor {
  w: number;
  h: number;
  room: { x: number; y: number; w: number; h: number };
  /** The words beside the room, not under it. */
  wide: boolean;
}
/** What setup has come to, as the capsule shows it. */
export interface Facts {
  name: string;
  /** Something can run: the cap is on. */
  ready: boolean;
  /** Another device is signed in: there are two. */
  paired: boolean;
  /** A device can be let in now: there is a place for the second. */
  inviting: boolean;
  /** How far the member's own agent has come, 0 to 1. */
  agent: number;
  /** How many permissions this Mac has given; -1 until that is known. */
  allowed: number;
  /** Connecting to another device: how far it is, and this one's name as the other shows it. */
  link: Link;
  device: string;
}
interface Pose {
  x: number;
  y: number;
  len: number;
  /** How far its cap end is raised (radians). */
  tilt: number;
  gap?: number;
  fade?: number;
}

/** Pixels to one of the engine's units where the capsules lie, and how far off the camera is: far, so none is bent. */
const K = 100;
const FAR = 30;
/** A capsule is two and a half times as long as it is thick. */
export const LONG = 2.5;
const TURN = Math.PI * 2;
/** Kept clear after the words: a longer line would come up against the cap. */
const ROOM = "\u2002";
/** How far the cap stands off while nothing can run yet. */
const OPEN = 0.42;
/** Where the cap stands as another device is asked, then decides: nearer each time, on only once it is there. */
const CAP: Readonly<Record<Link, number>> = { off: OPEN, near: 0.2, held: 0.1, on: 0 };
/** Connecting: how long ours holds the middle, any sooner and it runs into the ones leaving; how long the other takes to land. */
const HOLD = 0.5;
export const LANDS = 0.8;
/** What the other device's capsule says. */
const OTHER = "Pill";

export class Body {
  readonly x = springy(0, 0.95, 0.03);
  readonly y = springy(0, 0.95, 0.03);
  readonly len = springy(200, 0.95, 0.03);
  readonly tilt = springy(0.2, 1.05, 0.06);
  readonly fade = springy(1, 0.4, 0);
  /** Its turn about itself: words change while they face away. */
  readonly roll = springy(0, 0.92, 0.04);
  readonly gap = springy(0, 0.62, 0.22);
  readonly inked = springy(0, 0.45, 0);
  /** What it gives as something meets it. */
  readonly give = springy(0, 0.34, 0.42);
  words = "";
  private next: string | null = null;
  /** The cap has just met the body. */
  onShut: (() => void) | null = null;

  constructor(readonly finish: Finish) {}

  to(p: Pose, now = false): void {
    const put = (s: Spring, v: number) => (now ? s.set(v) : (s.to = v));
    put(this.x, p.x);
    put(this.y, p.y);
    put(this.len, p.len);
    put(this.tilt, p.tilt);
    put(this.fade, p.fade ?? 1);
    if (p.gap !== undefined) put(this.gap, p.gap);
  }
  /** Prints words on it as they are, at once. */
  print(words: string): void {
    this.next = null;
    this.words = words;
    this.inked.to = words ? 1 : 0;
    if (less()) this.inked.set(this.inked.to);
  }
  /** Turns once about itself, and has other words on it as it comes round. */
  say(words: string): void {
    if (less()) return this.print(words);
    if (words === (this.next ?? this.words)) return;
    this.next = words;
    this.roll.to = (Math.round(this.roll.x / TURN) + 1) * TURN;
    this.inked.to = words ? 1 : 0;
  }
  /** Turns once about itself, its words as they are: something it can do now. */
  turn(): void {
    if (less()) return;
    this.roll.to = (Math.round(this.roll.x / TURN) + 1) * TURN;
    this.give.v -= 2;
  }
  /** At once as it would come to rest. */
  rest(): void {
    this.print(this.says);
    this.roll.to = 0;
    for (const s of [this.x, this.y, this.len, this.tilt, this.fade, this.roll, this.gap, this.inked]) s.set(s.to);
  }
  /** What is, or is about to be, on it. */
  get says(): string {
    return this.next ?? this.words;
  }
  step(dt: number): boolean {
    let on = false;
    for (const s of [this.x, this.y, this.len, this.tilt, this.fade, this.roll, this.inked, this.give]) on = s.step(dt) || on;
    const was = this.gap.x;
    on = this.gap.step(dt) || on;
    if (this.gap.to === 0 && this.gap.x <= 0 && was > 0) {
      // it meets the body, and stops there: what is left of its speed goes into the whole of it
      this.give.v -= Math.min(9, Math.abs(this.gap.v) * 2.6);
      this.gap.set(0);
      this.onShut?.();
      on = true;
    } else if (this.gap.x < 0) this.gap.x = 0;
    if (this.next !== null && this.roll.x > this.roll.to - Math.PI) {
      this.words = this.next;
      this.next = null;
    }
    // back to a small number, facing the same way
    if (!on && Math.abs(this.roll.x) >= TURN) this.roll.set(0);
    return on || this.next !== null;
  }
  /** How it stands: lying, its cap to the right, leaning back a little so its name is read. */
  q(hand?: { x: number; y: number }): Q {
    const own = mul(axis(1, 0, 0, 0.1), mul(axis(0, 0, 1, -Math.PI / 2 + this.tilt.x), axis(0, 1, 0, this.roll.x)));
    return hand && (hand.x || hand.y) ? mul(axis(0, 1, 0, hand.x), mul(axis(1, 0, 0, hand.y), own)) : own;
  }
}

/** Where each of the nine lies on the first screen: rows of them, side by side, every other row half a one along. */
const WIDE: ReadonlyArray<readonly [row: number, along: number]> = [[-1, -0.5], [-1, 0.5], [0, 1], [1, -0.5], [1, 0.5], [-2, 0], [2, 0], [-2, 1]];
const TALL: ReadonlyArray<readonly [row: number, along: number]> = [[-1, -0.5], [-1, 0.5], [0, -1], [0, 1], [1, -0.5], [1, 0.5], [-2, 0], [-2, -1]];
const LEAN = 0.2;

export class Take {
  act: Act = "meet";
  /** Pill's own, the logo's: the one that is told first, named, and goes home at the end. */
  readonly pill = new Body(LOGO);
  readonly others: readonly Body[] = RING.map((f) => new Body(f));
  /** The same one, on another device. */
  readonly twin = new Body(LOGO);
  floor: Floor = { w: 1, h: 1, room: { x: 0, y: 0, w: 1, h: 1 }, wide: true };
  facts: Facts = { name: "", ready: false, paired: false, inviting: false, agent: 0, allowed: -1, link: "off", device: "" };
  /** What all of them know. */
  told = "";
  /** Something was asked of it: whoever draws it is told. */
  onWake: (() => void) | null = null;
  /** Something of it is to be somewhere else, or say something else: what is not stepped is put there. */
  onSet: (() => void) | null = null;
  private due: { in: number; f: () => void }[] = [];
  /** Still to be sent on: each goes at its own time, to the place that is right then, whatever is learned before it. */
  private readonly waiting = new Set<Body>();
  /** On the way back to the first screen, not in for the first time: who still waits, waits off the page. */
  private back = false;
  private laid = false;
  private flat = false;
  /** Connecting: ours has moved over, and the place beside it is there; the other one is in it, and the cap may go on. */
  private moved = false;
  private landed = false;
  /** Left connecting: the other one goes, or stays, off the page and is not seen; sent anywhere else it crosses ours. */
  private parted = false;
  /** Where the pointer leans it. */
  private readonly hx = springy(0, 0.5, 0);
  private readonly hy = springy(0, 0.5, 0);
  private held: Body | null = null;

  constructor() {
    this.twin.fade.set(0);
  }

  private at(secs: number, f: () => void): void {
    if (less() || this.flat) return f();
    this.due.push({ in: secs, f });
  }
  private send(b: Body, secs: number, to: () => Pose): void {
    this.waiting.add(b);
    this.at(secs, () => {
      this.waiting.delete(b);
      b.to(to());
    });
  }
  /** To there now, unless it is still to be sent on. */
  private bring(b: Body, p: Pose, now = false): void {
    if (now || !this.waiting.has(b)) b.to(p, now);
  }
  private wake(): void {
    this.onWake?.();
  }
  private set(): void {
    this.onSet?.();
    this.wake();
  }

  // ---------------------------------------------------------------- the places

  /**
   * Where the nine are, by their order here; `out`: gone along their own length, out of the page. `row`: a row goes as
   * one, all to one side; else each goes by the side of the middle one it is on, so none goes through it.
   */
  private field(i: number, out: boolean, row = false): Pose {
    const { room, wide, w } = this.floor;
    const len = wide ? clamp(w * 0.3, 300, 560) : Math.min(room.w * 0.74, room.h * 0.62, 520);
    const thick = len / LONG;
    const [at, along] = i < 0 ? [0, 0] : (wide ? WIDE : TALL)[i]!;
    const side = at === 0 && !row ? Math.sign(along) || 1 : wide || at % 2 === 0 ? 1 : -1;
    const a = along * (len + thick * 0.3) + (out ? side * (w * 0.62 + len * 1.75) : 0);
    const d = at * thick * 1.22;
    const [c, s] = [Math.cos(LEAN), Math.sin(LEAN)];
    const cx = wide ? room.x + room.w * 0.56 : room.x + room.w / 2;
    const cy = room.y + room.h * (wide ? 0.5 : 0.45);
    return { x: cx + a * c + d * s, y: cy - a * s + d * c, len, tilt: LEAN };
  }
  /** Where Pill's own is in a scene. */
  private place(act: Act): Pose {
    const { room, wide } = this.floor;
    const cx = room.x + room.w / 2;
    const cy = room.y + room.h / 2;
    const fit = (across: number, down: number, most: number) => Math.min(room.w * across, room.h * down, most);
    if (act === "meet") return { ...this.field(-1, false), gap: 0 };
    if (act === "name") return { x: cx, y: cy, len: fit(wide ? 0.78 : 0.8, 1.7, 620), tilt: wide ? 0.2 : 0.12, gap: 0 };
    if (act === "power" || act === "agent") {
      const gap = act === "power" ? (this.facts.ready ? 0 : OPEN) : OPEN * (1 - clamp(this.facts.agent));
      const len = fit(wide ? 0.66 : 0.62, wide ? 0.8 : 1.4, 540);
      return { x: cx - len * 0.04, y: cy, len, tilt: wide ? 0.42 : 0.16, gap };
    }
    // The cap on, whatever was skipped: nothing is broken without these. Between how the last holds it and the next.
    if (act === "mac") return { x: cx, y: cy, len: fit(wide ? 0.66 : 0.62, wide ? 0.8 : 1.4, 540), tilt: wide ? 0.3 : 0.14, gap: 0 };
    // Connecting stands where the phone's screen does: ours alone in the middle, or moved over with a place beside it.
    if (act === "phone" || act === "join") {
      const two = act === "join" ? this.moved : this.facts.paired || this.facts.inviting;
      const len = fit(wide ? 0.62 : 0.6, 1.16, 500);
      const link = this.facts.link;
      const gap = act === "phone" || !two ? 0 : link === "on" && !this.landed ? CAP.held : CAP[link];
      return { x: cx - (two ? len * 0.15 : 0), y: cy - (two ? len * 0.13 : 0), len, tilt: wide ? 0.2 : 0.12, gap };
    }
    return { x: cx, y: cy, len: fit(wide ? 0.84 : 0.84, 1.9, 680), tilt: wide ? 0.2 : 0.12, gap: 0 };
  }
  /** The second one: out from behind the first, and lower. */
  private beside(): Pose {
    if (this.act === "join") return this.facts.link === "on" ? this.seat() : this.away();
    if (this.parted) return { ...this.away(), fade: 0 };
    const p = this.place("phone");
    const on = this.act === "phone" || this.act === "ready";
    if (this.act === "ready") {
      const r = this.place("ready");
      return { ...r, len: r.len * 0.5, fade: 0 };
    }
    if (!on || !this.facts.paired) return { x: p.x + p.len * 0.12, y: p.y + p.len * 0.08, len: p.len * 0.5, tilt: p.tilt, fade: 0 };
    return this.seat();
  }
  /** Off the page, along its own length from its place: it comes in beside ours, never through it. */
  private away(): Pose {
    const s = this.seat();
    const far = this.floor.w * 0.62 + s.len * 1.75;
    return { ...s, x: s.x + far * Math.cos(s.tilt), y: s.y - far * Math.sin(s.tilt) };
  }
  /** What the second one says: the same name, or, connecting, what the other device has. */
  private get second(): string {
    return this.act === "join" || this.parted ? OTHER : this.facts.name;
  }
  /** What ours says away from the first screen. */
  private get first(): string {
    return this.act === "join" ? this.facts.device : this.facts.name;
  }
  /** The place made for the second one. */
  seat(): Pose {
    const p = this.place(this.act === "join" || this.parted ? "join" : "phone");
    return { x: p.x + p.len * 0.42, y: p.y + p.len * 0.37, len: p.len * 0.58, tilt: p.tilt, fade: 1 };
  }
  /** Whether that place waits to be taken. */
  get vacant(): boolean {
    if (this.act === "join") return this.laid && this.moved && this.facts.link !== "on";
    return this.laid && this.act === "phone" && this.facts.inviting && !this.facts.paired;
  }

  // ---------------------------------------------------------------- what the page asks

  /** The page is laid out so. */
  lay(floor: Floor): void {
    const first = !this.laid;
    const was = this.floor;
    if (!first && JSON.stringify(floor) === JSON.stringify(was)) return;
    this.floor = floor;
    this.laid = true;
    // opened there, by its address: nothing leaves first
    if (first && this.act === "join") (this.moved = true), this.twin.print(OTHER);
    // A page made another size is not a move: everything is where it is to be. A room made another, by another screen's
    // words, is part of the move under way.
    this.settle(first || floor.w !== was.w || floor.h !== was.h);
    if (first && this.act === "meet" && !less() && !this.flat) this.open();
    this.set();
  }
  /** Everything to where this scene has it. */
  private settle(now: boolean): void {
    this.bring(this.pill, this.place(this.act), now);
    this.twin.to(this.beside(), now);
    this.others.forEach((b, i) => {
      // Still to be sent back in, and off the page: it waits there as the page is now, or its way in goes through the
      // others. One still on its way out is seen, and goes back from where it is.
      if (!now && this.back && this.waiting.has(b) && this.off(b)) return b.to(this.field(i, true), true);
      this.bring(b, this.field(i, this.act !== "meet"), now);
    });
    if (now && this.act !== "meet") this.pill.print(this.first);
  }
  /** Not on the page anywhere, nor within `spare` of it. */
  private off(b: Body, spare = 0): boolean {
    const half = b.len.x / 2 + spare;
    return b.x.x < -half || b.x.x > this.floor.w + half || b.y.x < -half || b.y.x > this.floor.h + half;
  }
  /** Nothing steps it: it is shown as it would come to rest. */
  still(): void {
    this.flat = true;
    for (const d of this.due.splice(0)) d.f();
    this.set();
  }
  /** Drawn after all: each is where its flat one stood, its words on it, and goes on from there. */
  drawn(): void {
    if (!this.flat) return;
    this.flat = false;
    for (const b of [this.pill, this.twin, ...this.others]) b.rest();
    this.set();
  }
  /** The first screen, the first time: they come in along their own length, row by row. */
  private open(): void {
    this.others.forEach((b, i) => {
      b.to(this.field(i, true, true), true);
      const far = Math.abs((this.floor.wide ? WIDE : TALL)[i]![0]);
      this.send(b, 0.12 + far * 0.09, () => this.field(i, false));
    });
    this.pill.to({ ...this.field(-1, true, true), gap: 0 }, true);
    this.send(this.pill, 0.12, () => this.place("meet"));
  }
  /** Typed: on the one in the middle alone. */
  type(words: string): void {
    this.pill.print(words || this.told);
    if (words) this.pill.give.v -= 0.5;
    this.set();
  }
  /** All of them have it already, with nothing to be seen. */
  knew(words: string): void {
    this.told = words;
    for (const b of [this.pill, ...this.others]) b.print(words);
    this.set();
  }
  /** Told: each of the others turns and has it, the nearest first. */
  tell(words: string): void {
    this.told = words;
    if (this.pill.says !== words) this.pill.print(words);
    this.pill.give.v -= 2.4;
    const from = this.field(-1, false);
    this.others.forEach((b, i) => {
      const p = this.field(i, false);
      const far = Math.hypot(p.x - from.x, p.y - from.y) / from.len;
      this.at(0.1 + far * 0.16, () => b.say(words));
    });
    this.set();
  }
  /** On to another scene. */
  go(act: Act): void {
    if (act === this.act) return;
    const was = this.act;
    this.act = act;
    this.due = [];
    this.waiting.clear();
    this.back = act === "meet";
    this.moved = this.landed = false;
    this.parted = was === "join" || (this.parted && act === "meet");
    if (!this.laid) return;
    if (was === "meet") {
      // out along their own length, the outer rows first
      const rows = this.floor.wide ? WIDE : TALL;
      this.others.forEach((b, i) => this.send(b, (2 - Math.abs(rows[i]![0])) * 0.05, () => this.field(i, true)));
      this.pill.say(this.first);
    } else if (act === "meet") {
      this.others.forEach((b, i) => {
        b.print(this.told);
        this.send(b, 0.1 + Math.abs((this.floor.wide ? WIDE : TALL)[i]![0]) * 0.06, () => this.field(i, false));
      });
      this.pill.say(this.told);
    } else if (act === "join" || was === "join") this.pill.say(this.first);
    this.pill.to(this.place(act));
    // connecting, it waits off the page; anywhere but there and the first screen it is not seen till it is wanted
    this.twin.to(this.beside(), act === "join" || (was !== "join" && this.twin.fade.to === 0));
    if (act === "join" || !this.parted) this.twin.print(this.second);
    if (act === "join")
      this.at(HOLD, () => {
        this.moved = true;
        this.bring(this.pill, this.place("join"));
        this.twin.to(this.beside(), this.facts.link !== "on");
        this.set();
      });
    if (less()) this.settle(true);
    this.set();
  }
  /** What setup has come to: what changed is seen to. `turn`: a new name comes round, rather than being typed. */
  know(facts: Facts, turn = false): void {
    const was = this.facts;
    // news of something else (a sync): nothing here moves, and nothing is drawn again
    if ((Object.keys(facts) as (keyof Facts)[]).every((k) => facts[k] === was[k])) return;
    this.facts = facts;
    if (this.act === "join") {
      if (facts.device !== was.device) this.pill.print(facts.device);
    } else if (this.act !== "meet" && facts.name !== was.name) {
      if (turn) this.pill.say(facts.name);
      else {
        this.pill.print(facts.name);
        if (facts.name.length > was.name.length) this.pill.give.v -= 0.7;
      }
    }
    if (this.twin.says !== this.second) this.twin.print(this.second);
    if (!this.laid) return;
    // the other one lands, then our cap goes on; called off, the cap goes back and it leaves as it came
    if (facts.link !== was.link) {
      this.landed = false;
      if (facts.link === "on" && this.act === "join")
        this.at(LANDS, () => {
          this.landed = this.facts.link === "on";
          this.bring(this.pill, this.place(this.act));
          this.set();
        });
    }
    // the second comes out from behind the first
    if (facts.paired && !was.paired && this.act === "phone" && !less()) {
      this.twin.to({ x: this.pill.x.x, y: this.pill.y.x, len: this.pill.len.x * 0.6, tilt: this.pill.tilt.x, fade: 0 }, true);
      this.twin.roll.set(-TURN * 0.5);
      this.twin.roll.to = 0;
    }
    // one turn, however many came at once; what was on already when this was first known is none
    if (this.act === "mac" && was.allowed >= 0 && facts.allowed > was.allowed) this.pill.turn();
    this.bring(this.pill, this.place(this.act));
    this.twin.to(this.beside());
    if (less()) this.settle(true);
    this.set();
  }

  // ---------------------------------------------------------------- a hand on it

  /** The one under a point of the page. */
  private under(x: number, y: number): Body | null {
    const all = this.act === "meet" ? [this.pill, ...this.others] : this.twin.fade.x > 0.5 ? [this.pill, this.twin] : [this.pill];
    for (const b of all) {
      const [dx, dy] = [x - b.x.x, y - b.y.x];
      const [c, s] = [Math.cos(b.tilt.x), Math.sin(b.tilt.x)];
      const r = b.len.x / LONG / 2;
      const along = clamp(dx * c - dy * s, -(b.len.x / 2 - r), b.len.x / 2 - r);
      if (Math.hypot(dx * c - dy * s - along, dx * s + dy * c) <= r) return b;
    }
    return null;
  }
  over(x: number, y: number): boolean {
    return !!this.under(x, y);
  }
  /** The pointer is here: the one alone on the page leans to it. */
  lean(x: number | null, y = 0): void {
    if (less() || this.act === "meet") x = null;
    this.hx.to = x === null ? 0 : clamp((x - this.pill.x.x) / this.floor.w, -0.5, 0.5) * 0.5;
    this.hy.to = x === null ? 0 : clamp((y - this.pill.y.x) / this.floor.h, -0.5, 0.5) * 0.4;
    this.wake();
  }
  grab(x: number, y: number): boolean {
    this.held = this.under(x, y);
    return !!this.held;
  }
  /** Rolled under a finger, by how far it goes across its length. */
  drag(dx: number, dy: number, dt: number): void {
    const b = this.held;
    if (!b || less()) return;
    const across = dx * Math.sin(b.tilt.x) + dy * Math.cos(b.tilt.x);
    const a = (across / (b.len.x / LONG)) * 2;
    b.roll.x += a;
    b.roll.to = b.roll.x;
    b.roll.v = mix(b.roll.v, a / Math.max(dt, 0.004), 0.5);
    this.wake();
  }
  /** Let go: it rolls on, and comes to rest with its words up. A press alone turns it once. */
  free(tap: boolean): void {
    const b = this.held;
    this.held = null;
    if (!b || less()) return;
    b.roll.to = tap ? (Math.round(b.roll.x / TURN) + 1) * TURN : Math.round((b.roll.x + clamp(b.roll.v, -26, 26) * 0.3) / TURN) * TURN;
    if (tap) b.give.v -= 2;
    this.wake();
  }

  /** The cap going on now is something done: never as connecting is left undone. */
  get done(): boolean {
    return this.act !== "meet" || !this.parted;
  }

  /** Where Pill's own is on the page, for what takes it on from here. */
  where(): { x: number; y: number; len: number; q: Q; words: string } {
    return { x: this.pill.x.x, y: this.pill.y.x, len: this.pill.len.x, q: this.pill.q(), words: this.pill.words };
  }

  // ---------------------------------------------------------------- drawn

  play: Play = (dt) => {
    for (const d of this.due) d.in -= dt;
    const now = this.due.filter((d) => d.in <= 0);
    if (now.length) {
      this.due = this.due.filter((d) => d.in > 0);
      for (const d of now) d.f();
    }
    let moving = this.due.length > 0 || !!this.held;
    for (const s of [this.hx, this.hy]) moving = s.step(dt) || moving;
    for (const b of [this.pill, this.twin, ...this.others]) moving = b.step(dt) || moving;
    return { moving, scene: this.scene() };
  };
  private scene(): Scene {
    const { w, h } = this.floor;
    const hand = { x: this.hx.x, y: this.hy.x };
    const caps: Cap[] = [];
    for (const b of [this.pill, this.twin, ...this.others]) {
      if (b.fade.x < 0.004 || this.off(b, 40)) continue;
      caps.push({
        finish: b.finish,
        at: [(b.x.x - w / 2) / K, (h / 2 - b.y.x) / K, 0],
        q: b.q(this.act === "meet" ? undefined : hand),
        scale: (b.len.x / LONG / K) * (1 + b.give.x * 0.05),
        fade: smooth(0, 1, clamp(b.fade.x)),
        gap: b.gap.x,
        lean: -b.gap.x * 0.3,
        twist: b.gap.x * 1.1,
        print: b.words ? b.words + ROOM : undefined,
        inked: b.inked.x,
      });
    }
    return { caps, cam: { far: FAR, lens: 2 * (180 / Math.PI) * Math.atan(h / (2 * K * FAR)), down: 0, y: 0 }, shade: 0, apart: true };
  }
}
