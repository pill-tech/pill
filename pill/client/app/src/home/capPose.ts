// How the sign-in page's capsule stands (PairCapsule.tsx), by how far its pairing is, and how it goes from one to another.

import type { Play } from "../craft/stage";
import { finishOf } from "../craft/finishes";
import { LIE } from "../craft/ring";
import { less, springy } from "../craft/clock";
import { axis, clamp, mix, mul, slerp } from "../craft/math";

/** `open`: no hub yet. `near`: asking one. `held`: a signed-in device decides. `off`: the hub was not reached. */
export type CapStage = "open" | "near" | "held" | "off";

/** Each one's cap: how far off its seat along the capsule, how far it leans, how far aside. `lie`: it lies, to be read. */
const POSE: Record<CapStage, { gap: number; lean: number; side: number; lie: number }> = {
  open: { gap: 0.74, lean: 0.14, side: 0.08, lie: 0 },
  near: { gap: 0.2, lean: 0, side: 0, lie: 0 },
  held: { gap: 0.1, lean: 0, side: 0, lie: 1 },
  off: { gap: 0.8, lean: 0.4, side: 0.22, lie: 0 },
};
/** As the logo's own capsule stands, and the first sync's as it starts. */
const STAND = mul(axis(0, 0, 1, -0.21), axis(0, 1, 0, 0.4));
/** How it stands, and how it goes from one to another. */
export class Pose {
  private readonly come = springy(0, 0.9, 0.08);
  private readonly gap = springy(0, 1.1, 0.16);
  private readonly lean = springy(0, 1.1, 0.16);
  private readonly side = springy(0, 1.1, 0.1);
  private readonly lie = springy(0, 1.2, 0.06);
  private readonly all = [this.come, this.gap, this.lean, this.side, this.lie];
  to(at: CapStage): void {
    const p = POSE[at];
    this.come.to = 1;
    this.gap.to = p.gap;
    this.lean.to = p.lean;
    this.side.to = p.side;
    this.lie.to = p.lie;
    if (less()) for (const s of this.all) s.set(s.to);
  }
  play(name: string): Play {
    return (dt) => {
      const moving = this.all.map((s) => s.step(dt)).includes(true);
      const lie = this.lie.x;
      return {
        moving,
        scene: {
          caps: [
            {
              finish: finishOf("porcelain"),
              // half its cap's way down (lying, to the start side), so the whole of it stays in the middle
              at: [-0.05 * lie, -0.2 * this.gap.x * (1 - lie), 0],
              q: slerp(STAND, LIE, lie),
              gap: Math.max(0, this.gap.x),
              lean: this.lean.x,
              side: [this.side.x, 0, 0],
              scale: (0.86 + 0.14 * this.come.x) * (1 + 0.16 * lie),
              fade: clamp(this.come.x * 1.4),
              print: name,
              mid: true,
              // printed as it lies down: standing, it would be read sideways
              inked: clamp(lie * 2 - 0.9),
            },
          ],
          cam: { far: 13, lens: 21, down: 0.1, y: 0 },
          floor: mix(-1.62, -0.86, clamp(lie)),
        },
      };
    };
  }
}
