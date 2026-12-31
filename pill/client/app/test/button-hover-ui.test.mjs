// Every control in the running app under the pointer: no word that reads at rest stops reading, in Dark and Light, in
// Pill Default, two other palettes and two accents (one a member's own, near where its label would stop reading); each
// answers, and once: the composer's Send with words typed, Stop and Steer while a turn runs, a failed send's Retry too; and
// a finger, which hovers nothing, leaves nothing behind. The arithmetic for all twelve palettes is button-hover.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { WAKE_ROOM, openApp } from "./browser.mjs";
import { FRAMES, POINTER, hovered, open, pages } from "./button-hover-browser.mjs";
import { looksOf, seedChips } from "./button-hover-seed.mjs";

const PAGES = ["home", "inbox", "vm-chip", "count-chip", "draft", "running", "steer", "failed-send", "mini-pill", "copied", "machine", "project-roles", "settings-general", "settings-places", "settings-notifications"];
/** What each page is there for, as a control of its own. */
const SHOWN = { draft: /\.ib\.tn\.snd/, running: /\.ib\.tn\.stp/, steer: /\.ib\.tn\.snd\.snd-w/, "failed-send": /\.btn\.me-up-retry/, "mini-pill": /\.map-exp/, copied: /^button\.u-btn/, machine: /\.nsto-ask/ };

for (const [name, frame] of Object.entries(FRAMES)) {
  test(`${name}: under the pointer a control's fill steps and its words read`, { timeout: 900_000 }, async (t) => {
    const app = await openApp({ width: frame.width, height: frame.height, rich: true, room: WAKE_ROOM, signal: t.signal, chrome: [`--blink-settings=${POINTER[frame.pointer]}`] });
    let done = () => {};
    try {
      const ids = await seedChips(app);
      done = ids.chain.done;
      const list = pages(ids).filter((p) => PAGES.includes(p.name));
      assert.equal(list.length, PAGES.length);
      let words = 0, moved = 0;
      // A word lost under the pointer, a control that fades, one that answers nothing, one that steps twice (its own step and
      // the shared one), a wash round a pill drawn behind its words, and what a page is there for not answering.
      const wrong = { lost: [], faded: [], still: [], twice: [], halo: [], unlit: [] }, lit = new Set();
      for (const mode of ["ink", "paper"]) {
        const looks = await looksOf(["", "github", "nord", "+emerald", "+#9664A4"]);
        for (const page of list) {
          await open(app, frame, mode, page);
          for (const r of await hovered(app, looks, page.within)) {
            words += r.words;
            moved += r.moved;
            r.lit.forEach((cls) => lit.add(`${page.name} ${cls}`));
            for (const kind of ["lost", "still", "twice", "halo"]) wrong[kind].push(...r[kind].map((x) => ({ mode, page: page.name, ...x })));
            wrong.faded.push(...r.faded.filter((cls) => !/wmk|np-tile/.test(cls)).map((cls) => ({ mode, page: page.name, look: r.look, cls })));
            if (SHOWN[page.name] && !r.lit.some((cls) => SHOWN[page.name].test(cls))) wrong.unlit.push({ mode, page: page.name, look: r.look, lit: r.lit });
          }
        }
      }
      assert.ok(words > 200, `${words} words read`);
      if (frame.pointer === "finger") {
        assert.deepEqual([...lit], [], "a finger's tap lights nothing");
        Object.assign(wrong, { still: [], unlit: [] });
      } else assert.ok(moved > 20, `${moved} fills stepped`);
      assert.ok(Object.values(wrong).every((x) => !x.length), Object.entries(wrong).filter(([, x]) => x.length).map(([k, x]) => `${k}, ${x.length}:\n${x.slice(0, 40).map((y) => `  ${JSON.stringify(y)}`).join("\n")}`).join("\n"));
    } finally {
      done();
      await app.close();
    }
  });
}
