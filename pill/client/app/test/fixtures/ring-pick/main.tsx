// The ring of capsules on its own, for test/capsule-pick-browser.test.mjs: picked from outside as New project's icons do
// it, on a clock the test steps by hand.

import { render } from "@solidjs/web";
import { film, running } from "../../../src/craft/clock";
import { RingStage } from "../../../src/craft/RingStage";
import type { RingHandle } from "../../../src/craft/RingStage";

let ring: RingHandle | null = null;
let told: string[] = [];

film.hand();
render(() => <RingStage name="" ref={(h) => (ring = h)} onPick={(f) => told.push(f.id)} />, document.getElementById("app")!);

(window as unknown as { __ring: unknown }).__ring = {
  up: () => ring !== null,
  front: () => ring!.finish().id,
  pick: (id: string) => ring!.pick(id),
  moving: () => running() > 0,
  /** `secs` on, a twentieth of a second at a time; the ones it said came to the front meanwhile. */
  async play(secs: number) {
    told = [];
    for (let t = 0; t < secs; t += 0.05) film.step(50);
    // it says so a microtask later
    await Promise.resolve();
    return told;
  },
};
