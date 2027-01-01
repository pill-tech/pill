// A new project's capsule, chosen from a ring of them. They go round until one is taken; the name typed is printed on
// it, and it lies down to be read. Named, the others lie to either side of it, each with the name on, to be brought in by
// hand. Made, it leaves with the project (NewProject.tsx, asks/CapsuleHead.tsx).

import type { Scene } from "./engine";
import type { Play } from "./stage";
import { CAPSULES } from "./capsules";
import type { CapsuleId } from "./capsules";
import { FINISHES } from "./finishes";
import type { Finish } from "./finishes";
import { Spring, less, springy } from "./clock";
import { axis, clamp, mix, mul, slerp, smooth } from "./math";
import type { Q, V3 } from "./math";

export const RING: readonly Finish[] = CAPSULES.map(([id]) => FINISHES.find((f) => f.id === id)!);
const N = RING.length;
const GAP = (Math.PI * 2) / N;
const R = 2.55;
/** How much larger the one taken is, in front. */
export const BIG = 1.55;
/** From one to the next where they lie named, side by side. */
const NEXT = 4.7;
/** How they lie: cap to the right, so a name reads across. */
export const LIE: Q = mul(axis(1, 0, 0, 0.1), axis(0, 0, 1, -Math.PI / 2 + 0.07));

export class Ring {
  /** The ring's turn: the one at the front is the one taken. */
  angle: Spring;
  private drift = 0.34;
  private idle = 0;
  /** It was set where it is, and did not turn there: told once, by the next `play`. */
  private cut = false;
  held = false;
  /** 0: the ring; 1: the one taken, lying in front with its name on. */
  readonly near = springy(0, 0.9, 0.06);
  readonly nod = springy(0, 0.42, 0.3);
  /** The way in: they rise as the sheet does. */
  readonly rise = springy(less() ? 1 : 0, 1.3, 0);
  name = "";
  shown = "";
  inked = springy(0, 0.5, 0);
  onPick: ((f: Finish) => void) | null = null;
  private told = -1;
  cam: NonNullable<Scene["cam"]> = { far: 15, lens: 15.7, down: 0.17, y: -0.24 };

  /** `peek`: the ones beside the one taken stay half in sight, so it is seen that there are others. */
  constructor(
    start: CapsuleId | null = null,
    readonly peek = false,
  ) {
    const i = Math.max(0, RING.findIndex((f) => f.id === start));
    this.angle = new Spring(-i * GAP - (start ? 0 : 0.5), 60, 14);
    if (start) this.drift = 0;
    this.rise.to = 1;
  }
  /**
   * Brings one in, the short way round; the one in front already stays there, and a ring going round by itself stops on
   * it. With less motion that ring stands still, wherever it was: it is square to the front at once, and goes on from
   * there no more. Whether that changed anything: nothing does while it is in the hand.
   */
  pick(id: string): boolean {
    const i = RING.findIndex((f) => f.id === id);
    if (i < 0 || this.held) return false;
    if (i === this.front) {
      // it goes round by itself, or would but for less motion
      const loose = this.drift > 0;
      if (loose) this.stop();
      if (loose && less()) (this.angle.set(this.angle.to), (this.cut = true));
      return loose;
    }
    const by = ((((i - this.front) % N) + N + N / 2) % N) - N / 2;
    this.step(by);
    return true;
  }
  get front(): number {
    return ((Math.round(-this.angle.to / GAP) % N) + N) % N;
  }
  get finish(): Finish {
    return RING[this.front]!;
  }
  /** From one named to the next, as a share of the length one is drawn. */
  static readonly SPREAD = NEXT / (2.5 * BIG);
  /** Names it: it stops, comes forward and lies down; with the words gone it stands back in the ring. */
  call(name: string): void {
    const was = this.name;
    this.name = name;
    if (name) {
      this.stop();
      this.shown = name;
      this.near.to = 1;
      this.inked.to = 1;
      if (was && name.length > was.length) this.nod.v -= 0.5;
    } else {
      this.near.to = 0;
      this.inked.to = 0;
    }
  }
  private stop(): void {
    this.drift = 0;
    this.angle.to = Math.round(this.angle.to / GAP) * GAP;
  }
  /** Going round by itself, it stops at the one in front. On its way to another, or in the hand, it goes on. */
  rest(): void {
    if (this.drift > 0 && !this.held && !less()) this.stop();
  }
  step(by: number): void {
    this.drift = 0;
    this.angle.to = (Math.round(this.angle.to / GAP) - by) * GAP;
  }
  grab(): void {
    this.held = true;
    this.drift = 0;
  }
  /** `px`: how far apart two named ones lie on the page, so they keep under the finger. */
  drag(dx: number, dt: number, px = 109): void {
    const a = dx * mix(0.0072, GAP / px, clamp(this.near.x));
    this.angle.x += a;
    this.angle.to = this.angle.x;
    this.angle.v = mix(this.angle.v, a / Math.max(dt, 0.004), 0.5);
  }
  free(): void {
    this.held = false;
    this.angle.to = Math.round((this.angle.x + clamp(this.angle.v, -9, 9) * 0.22) / GAP) * GAP;
  }
  play: Play = (dt) => {
    const { cut } = this;
    this.cut = false;
    let moving = this.held;
    if (this.drift > 0 && !less()) {
      // it slows to a stop by itself: a sheet left open is still
      this.idle += dt;
      const go = this.drift * (1 - smooth(9, 14, this.idle));
      this.angle.x += go * dt;
      this.angle.to = this.angle.x;
      moving = true;
      if (this.idle > 14) this.stop();
    } else if (!this.held) moving = this.angle.step(dt) || moving;
    for (const s of [this.near, this.nod, this.rise, this.inked]) moving = s.step(dt) || moving;
    const f = this.front;
    if (f !== this.told) {
      this.told = f;
      this.onPick?.(RING[f]!);
    }
    const n = clamp(this.near.x, 0, 1.1);
    const caps = RING.map((finish, i) => {
      const th = i * GAP + this.angle.x;
      const off = Math.atan2(Math.sin(th), Math.cos(th));
      const mine = i === f;
      const inn = clamp(this.rise.x * 1.5 - Math.abs(off) * 0.16, 0, 1);
      // in the ring
      const wide = R * (mine ? mix(1, 0.98, n) : mix(1, 1.32, n));
      const up: Q = mul(axis(0, 1, 0, th), mul(axis(1, 0, 0, 0.1), axis(0, 0, 1, -0.1)));
      const at: V3 = [Math.sin(th) * wide, mix(-0.5, 0, inn), Math.cos(th) * wide];
      // and named, lying in a row
      const d = off / GAP;
      const far = clamp(Math.abs(d));
      const lie: Q = mul(axis(1, 0, 0, 0.1 + (mine ? this.nod.x * 0.5 : 0)), axis(0, 0, 1, -Math.PI / 2 + 0.07));
      const k = clamp(n);
      at[0] = mix(at[0], d * NEXT, n);
      at[1] += n * 0.16 + (mine ? this.nod.x * 0.16 : 0);
      at[2] = mix(at[2], R + 0.6 - far * 0.5, n);
      const beside = this.peek ? 1 - smooth(1.05, 1.7, Math.abs(d)) - far * 0.45 : 1 - smooth(0.3, 0.92, Math.abs(d));
      return {
        finish,
        at,
        q: slerp(up, lie, k),
        scale: mix(mix(0.86, 0.94, inn), BIG * mix(1, 0.92, far), n),
        fade: smooth(0, 0.5, inn) * clamp(mix(mine ? 1 : 1 - k * 1.25, clamp(beside), k)),
        print: this.shown && Math.abs(d) < 1.8 ? this.shown : undefined,
        inked: this.inked.x,
      };
    });
    return { moving, cut, scene: { caps, cam: this.cam, floor: -1.42, shade: undefined } };
  };
}
