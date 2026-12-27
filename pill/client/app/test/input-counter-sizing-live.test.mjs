// Settings' counts, searches and fields in proportion with everything round them (waves/active #26945,
// itm_01MA59VER0SYFA4QN213KPSX9P), read from the page: the owner's iPad (Settings, Places, a cloud sandbox provider)
// showed a 44px slab of a search, a "− 60 +" count three slabs wide in 16px digits, and a disabled Previous drawn as
// "( < )". Under a finger each now paints a 36px pill inside the 44 that takes the tap (#19458), the count's −, number
// and + each a 44 square, side by side; the number drawn at rest in the interface's 13px over a box that keeps iOS's
// 16px; the pager's ghost one continuous hairline. A mouse keeps its 32, a count as wide as what it holds.
// input-counter-sizing.mjs says what each reading must be (`faults`); the screenshots are input-counter-sizing-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { MEASURE, PROBE, ROUTES, VIEWS, at, faults, opened, seed } from "./input-counter-sizing.mjs";

// Cloud sandboxes' Jobs section is drawn only on a hub that does not offer Capacity in its place
// (`settings/Sandboxes.tsx`): the demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-sandbox_capacity_limits" });

const J = JSON.stringify;

for (const v of VIEWS) {
  test(`Settings' counts, searches and fields in proportion: ${v.view} (${v.width}x${v.height}, ${v.finger ? "a finger" : "a mouse"})`, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      const ids = seed(app);
      assert.ok(ids.provider, "the Home Sandbox provider");
      const seen = { steps: 0, overlays: 0, searches: 0, pager: 0, sbxf: 0, names: 0, feet: 0, big: 0 };
      for (const r of ROUTES(ids)) {
        await at(app, { ...v, mode: "ink", hash: r.hash, ready: r.ready });
        await opened(app, r);
        const m = await app.run(MEASURE());
        assert.deepEqual(faults(m, v), [], `${r.name}: ${J(m)}`);
        seen.steps += m.steps.length;
        seen.overlays += m.steps.filter((s) => s.overlay).length;
        seen.searches += m.searches.length;
        seen.sbxf += m.searches.filter((s) => s.where === "sbxf").length;
        seen.pager += m.pager.length;
        seen.names += m.names.length;
        seen.feet += m.feet.length;
        if (r.name === "roles") {
          // Tester at 1500 (seed): the box writes "1,500" and a finger reads the same at rest, never "1500" (#26945 P2-1).
          const big = m.steps.filter((s) => s.where === "roles" && s.value.replace(/\D/g, "") === "1500");
          assert.ok(big.length >= 1, `Tester's 1500 read: ${J(m.steps)}`);
          for (const b of big) {
            assert.ok(!b.clipped, J(b));
            if (v.finger) assert.equal(b.overlay?.text, b.value, J(b));
            assert.equal(b.value, new Intl.NumberFormat().format(1500), J(b));
          }
          seen.big += big.length;
        }
        if (r.name === "new-project") {
          // The name one height with its icon tile, its placeholder its own (the title's) size; the foot's buttons in
          // proportion under a finger (#26945 P1-1, P2-3). What it covers is never asked here (its Hive asks it in
          // Project setup): no field under the name.
          assert.equal(m.names.length, 1, J(m.names));
          assert.equal(await app.run(`!!document.querySelector('.u-sheet.np-sh .np-desc')`), false, "no description field");
          if (v.finger) assert.ok(m.feet.length >= 1, `the foot's buttons: ${J(m.feet)}`);
        }
        if (r.name === "snooze-label-sheet" && v.finger) assert.ok(m.feet.some((b) => /save/i.test(b.text)), `Label's Save: ${J(m.feet)}`);
        if (r.name === "provider") {
          // Max jobs at once, the owner's "− 60 +".
          const jobs = m.steps.find((s) => s.row === "Max jobs at once");
          assert.ok(jobs && jobs.value === "60", J(m.steps));
          if (v.finger) assert.ok(jobs.paintedW <= 132.5 && jobs.overlay?.text === "60", J(jobs));
          else assert.ok(jobs.w <= 100, J(jobs));
          // Five digits fit the box, never clipped.
          const probe = await app.run(PROBE);
          assert.ok(probe && !probe.clipped, J(probe));
        }
        if ((r.name === "snooze" || r.name === "machine") && v.finger) {
          // A held − or + (iOS shows :active) or a stuck :hover fills its middle 36 only: the kit's `background` shorthand
          // never puts the clip back to the border box (#26945 Review 2 P2-1). Forced over CDP, then let go.
          const sel = r.name === "snooze" ? ".us-page .us-step > .u-ib:not(:disabled)" : ".us-rows .us-row > .us-row-e > .nst .nst-b:not([data-disabled])";
          const doc = await app.send("DOM.getDocument", { depth: 0 });
          const { nodeId } = await app.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: sel });
          assert.ok(nodeId, `a press to hold: ${sel}`);
          await app.send("CSS.enable", {});
          for (const states of [["active"], ["hover"], ["active", "hover"]]) {
            await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: states });
            const held = await app.run(`(() => { const b = document.querySelector(${J(sel)}); const s = getComputedStyle(b); const r = b.getBoundingClientRect(); return { clip: s.backgroundClip, fill: s.backgroundColor, pad: s.paddingTop, w: r.width, h: r.height }; })()`);
            await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] });
            assert.equal(held.clip, "content-box", `${r.name} ${states}: ${J(held)}`);
            assert.equal(held.pad, "4px", `${r.name} ${states}: ${J(held)}`);
            assert.ok(Math.abs(held.w - 44) <= 0.5 && Math.abs(held.h - 44) <= 0.5, `${r.name} ${states}: still a 44 target ${J(held)}`);
            if (r.name === "snooze" && states.includes("active")) assert.doesNotMatch(held.fill, /^(transparent|rgba\(0, 0, 0, 0\))$/, `the press fills: ${J(held)}`);
          }
        }
        if (r.name === "snooze" && v.finger) {
          // Typed into, the box's own digits show and the drawing steps aside; left, it is drawn again.
          const focus = await app.run(`(() => { const n = document.querySelector('.us-page .us-step > .us-step-n'); n.focus(); const v = n.nextElementSibling; const out = { overlay: getComputedStyle(v).display, fill: getComputedStyle(n).webkitTextFillColor, font: getComputedStyle(n).fontSize }; n.blur(); out.after = getComputedStyle(v).display; return out; })()`);
          assert.equal(focus.overlay, "none", J(focus));
          assert.doesNotMatch(focus.fill, /rgba\(0, 0, 0, 0\)/, J(focus));
          assert.equal(focus.font, "13px", "in the type they were drawn in");
          assert.equal(focus.after, "grid", J(focus));
        }
      }
      assert.ok(seen.steps >= 5, `counts read: ${J(seen)}`);
      assert.ok(seen.searches >= 3 && seen.sbxf >= 2, `searches read: ${J(seen)}`);
      assert.ok(seen.pager >= 1, `a disabled pager press read: ${J(seen)}`);
      assert.ok(seen.big >= 1 && seen.names >= 1, J(seen));
      if (v.finger) assert.ok(seen.feet >= 2, `sheet feet read: ${J(seen)}`);
      if (v.finger) assert.equal(seen.overlays, seen.steps, `every count drawn at 13px at rest: ${J(seen)}`);
      else assert.equal(seen.overlays, 0, J(seen));
    } finally {
      await app.close();
    }
  });
}
