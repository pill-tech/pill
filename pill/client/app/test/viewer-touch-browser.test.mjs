// The file viewer with High Contrast off (itm_01MB04DX8ZT7267ERAEFA6QGJF), in the running app on the demo hub:
//
//   - under a finger the chosen tab of a Word file's Tracked changes is a pill: each corner of its face as far across as
//     down, half the face's height, and its target still 44px;
//   - the bar of an older revision, of a file with a proposal waiting, of both, and of each with a save that failed or an
//     upload under way, lays nothing over anything at any width from 600px, with a long name and two figures in its
//     numbers; the name keeps its 72px;
//   - `×`, `‹` and `›` are there to press at every width (wiki ux/deliverable-navigation), and each other control wherever
//     it has the room; one that is not is in Version history, and a proposal is named by the revision's button.
//
// Skipped where there is no built hub or no Chrome. The scenes are viewer-touch-shots.mjs's.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { MAIN, MODES, STATES, THUMBS, VIEWS, enter, history, hold, load, openRedline, openViewer, sweep, widths } from "./viewer-touch-shots.mjs";

const skip = !(existsSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub")) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const J = JSON.stringify;

/** What stands in the bar of a file in state `s` at `w` pixels of surface, from 600. */
function standing(s, w) {
  const waits = [s.proposal, s.older, !!s.word].filter(Boolean).length;
  const short = (waits >= 2 && w < 1100) || (waits >= 1 && w < 800);
  const compare = !((waits >= 1 && w < 720) || (s.proposal && s.older && w < 800) || (waits === 3 && w < 1100));
  const edit = s.older && !(w < 720 && (s.proposal || !!s.word)) && !(waits === 3 && w < 740);
  return {
    close: true, previous: true, next: true, title: true, revision: true, notes: true, more: true,
    count: !short && !(waits === 3 && w < 1130) && !(s.older && w >= 880 && w < 900),
    review: s.proposal && !(s.word && w < 700),
    edit, editWords: edit && !(w < 660 || (s.word && w < 920)),
    compare, compareWord: compare && !short,
    word: !!s.word || (s.older && w >= 1100),
  };
}

// Each size in an app of its own, three at a time: the file takes some 30% less time than at two, and a fourth makes each size slower.
describe("the viewer with High Contrast off", { concurrency: 3 }, () => {
  for (const v of [...VIEWS, { view: "tablet on its side", width: 1194, height: 834, finger: true }])
    test(`${v.view}: the chosen tab is round, and nothing in the bar lies over anything`, { skip }, async (t) => {
      const app = await openViewer({ ...v, signal: t.signal });
      try {
        for (const mode of MODES) {
          await load(app, v, mode);
          await openRedline(app);
          const tabs = await app.run(THUMBS);
          assert.ok(tabs.length >= 2, `${mode}: both tracks have a chosen tab: ${J(tabs)}`);
          for (const c of tabs) {
            if (v.finger) assert.ok(c.target >= 43.5, `${mode}: ${c.words}: a finger's target: ${J(c)}`);
            for (const [across, down] of c.corners) assert.ok(Math.abs(across - down) < 0.1 && Math.abs(down - c.tall / 2) < 0.1, `${mode}: ${c.words}: an egg, not a pill: ${J(c)}`);
          }
        }
        for (const [i, s] of STATES.entries()) {
          await enter(app, v, s, STATES[i - 1]);
          // A phone's is its window's width alone.
          const wide = v.width > 600 ? widths(Math.floor(await app.run(`document.querySelector(${J(MAIN)}).getBoundingClientRect().width`))) : [0];
          const asked = new Set();
          const bars = await sweep(app, wide);
          for (const [n, w] of wide.entries()) {
            const b = bars[n], at = `${s.name} at ${b.surface}: ${J(b)}`;
            assert.deepEqual(b.over, [], at);
            assert.ok(b.has.close && b.has.previous && b.has.next, `the way out and both steps: ${at}`);
            if (!w) continue;
            assert.equal(b.surface, w, at);
            assert.ok(b.least >= 2 && b.name >= 71, `room between, and a name to read: ${at}`);
            const want = standing(s, w);
            assert.deepEqual(b.has, want, `what stands in it: ${at}`);
            if (s.proposal && (s.real || !s.word)) assert.equal(/proposal waiting/.test(b.called), !want.review, `a proposal the bar does not show is in the revision's name, one it shows is not said twice: ${at}`);
            // What is not in the bar is one press further, in Version history: asked once for each way the bar is short of it.
            const gone = J([want.compare, want.edit, want.review]);
            if ((want.compare && want.edit === s.older && want.review === s.proposal) || asked.has(gone)) continue;
            asked.add(gone);
            await hold(app, w);
            const rows = await history(app);
            if (!want.compare) assert.ok(rows.some((r) => /Compare revisions/.test(r)), `Compare: ${s.name} at ${w}: ${J(rows)}`);
            if (s.older && !want.edit) assert.ok(rows.some((r) => /Back to latest/.test(r)), `the way back to the head: ${s.name} at ${w}: ${J(rows)}`);
            if (s.proposal && !want.review) assert.ok(rows.some((r) => /Proposed/.test(r)), `the proposal: ${s.name} at ${w}: ${J(rows)}`);
          }
        }
      } finally {
        await app.close();
      }
    });
});
