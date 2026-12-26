// Compare's two side heads stand level whatever the proposal says it changed (waves/active #77180), on the real app: a
// long summary once took room from the revision and its maker, which broke onto a second line and pushed that side's
// sheet a line under the other's.
//
//   CHROME=… node --test test/compare-head-browser.test.mjs   (needs target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { HUB } from "./deliverables-seed.mjs";
import { COMPARE, LONG, SHORT, SIZES, openCompare } from "./compare-head-probe.mjs";

const J = JSON.stringify;
const skip = !(existsSync(HUB) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";

/** Side by side: heads the same height on one line each, the sheets and their marked cells on the same lines. */
function level(m, at) {
  const { before: a, after: b } = m;
  assert.ok(a.head && b.head, `${at}: two heads`);
  assert.equal(b.head.top - a.head.top, 0, `${at}: heads start level`);
  assert.equal(b.head.height - a.head.height, 0, `${at}: heads as tall as each other`);
  assert.equal(b.grid - a.grid, 0, `${at}: sheets start level`);
  assert.ok(a.cells.length > 0, `${at}: a change is marked`);
  assert.deepEqual(b.cells, a.cells, `${at}: the same cells, on the same lines`);
  for (const [side, s] of [["before", a], ["after", b]]) {
    for (const w of [s.name, s.who, s.what]) if (w) assert.equal(w.lines, 1, `${at}, ${side}: ${J(w.text)} is one line`);
    assert.equal(s.name.cut, false, `${at}, ${side}: the revision is whole`);
    assert.ok(s.head.left >= s.left - 0.5 && s.head.right <= s.right + 0.5, `${at}, ${side}: the head is its side's width`);
    assert.equal(s.head.over, 0, `${at}, ${side}: nothing past the head's end`);
  }
  assert.equal(m.over, 0, `${at}: nothing past the surface's end`);
}

for (const touch of [false, true])
  test(`a long proposal summary leaves both sides level, ${touch ? "under a finger" : "under a mouse"}`, { skip, timeout: 600_000 }, async (t) => {
    const c = await openCompare({ touch, signal: t.signal });
    try {
      // 1100px is the narrowest that stands side by side.
      const sizes = [...SIZES.filter((d) => !!d.touch === touch), ...(touch ? [] : [{ name: "1100x900", width: 1100, height: 900, beside: true }])];
      for (const d of sizes)
        await t.test(d.name, async () => {
          await c.size(d);
          await c.compare(LONG);
          const m = await c.read();
          assert.equal(m.coarse, touch);
          if (!d.beside) {
            assert.deepEqual([m.before.shown, m.after.shown, m.before.head, m.after.head], [false, true, null, null], "one side at a time, with no heads");
            assert.equal(m.over, 0);
            return;
          }
          level(m, d.name);
          assert.deepEqual([m.before.name.text, m.before.who.text, m.after.name.text, m.after.who.text], ["Rev 2", "You", "Proposed rev 3", "Proposed by Agent"]);
          assert.equal(m.after.who.cut, false, "its maker is whole");
          assert.deepEqual([m.after.what.text, m.after.what.title, m.after.what.cut], [LONG, LONG, !d.whole], "the summary ends in an ellipsis where it does not fit, whole under the pointer");
        });
      if (touch) return;
      await c.size(SIZES[0]);
      await t.test("right to left", async () => {
        await c.compare(LONG);
        await c.app.run(`(document.documentElement.dir = "rtl", true)`);
        try {
          await c.app.until(`getComputedStyle(document.querySelector(${J(`${COMPARE} .dlv-cmp-head`)})).direction === "rtl"`);
          const m = await c.read();
          level(m, "rtl");
          assert.ok(m.after.name.left > m.after.who.right && m.after.who.left > m.after.what.right, "read from the right");
        } finally {
          await c.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        }
      });
      await t.test("a short summary is whole, right after who made it", async () => {
        await c.compare(SHORT);
        const m = await c.read();
        level(m, "short");
        assert.deepEqual([m.after.what.text, m.after.what.cut], [SHORT, false]);
        assert.equal(Math.round(m.after.what.left - m.after.who.right), 16);
      });
      await t.test("a maker's name wider than the side ends in an ellipsis, on one line", async () => {
        await c.compare(LONG);
        // No name the app gives is this long (`author` in DeliverableView.tsx), so it is written into the page.
        await c.app.run(`(document.querySelector(${J(`${COMPARE} .dlv-side[data-side=main] .dlv-cmp-who`)}).textContent = "Proposed by " + "Alexandria Montgomery-Featherstone ".repeat(6), true)`);
        const m = await c.read();
        level(m, "long name");
        assert.equal(m.after.who.cut, true);
      });
    } finally {
      await c.app.close();
    }
  });
