// Edit routine's model and place chips (runs/Runs.tsx, thread/Picker.tsx) as its form gets wider and narrower under them:
// fitted as they are when the form is opened at that width. The row they stand in was only as wide as they were, so once
// a machine's name was cut a wider form told it nothing, and the name stayed cut where it fits (runs/runs2.css).
//
//   CHROME=… node --test test/routines-place-refit-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { cmd, openApp, rows } from "./browser.mjs";

const J = JSON.stringify;
const LONG = "Priya's MacBook Pro 16-inch";
/** The row's chips as drawn: how far it is stepped in, each chip's box from the row's start, and whether a name is cut. */
const ROW = `(() => {
  const r = document.querySelector('.main .rt-formpg .rt-ctl[data-field=model]'), c = r?.querySelector(':scope > .u-mp-chip'), p = r?.querySelector(':scope > .u-mp-place');
  if (!c || !p) return null;
  const one = (n) => Math.round(n * 10) / 10, start = r.getBoundingClientRect().left;
  const box = (e) => { const b = e.getBoundingClientRect(); return [one(b.left - start), one(b.width), one(b.height)]; };
  const cut = (e) => { if (!e?.getClientRects().length) return null; const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect().width > e.getBoundingClientRect().width + 0.5; };
  return { fit: r.dataset.pkFit ?? null, model: box(c), place: box(p), name: p.querySelector('.u-mp-place-n').textContent, cut: cut(p.querySelector('.u-mp-place-n')), modelCut: cut(c.querySelector('.u-mp-chip-n')), over: Math.max(0, r.scrollWidth - r.clientWidth) };
})()`;

test("Edit routine's place is whole again once its form is wide enough, and cut again once it is not", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const app = await openApp({ signal: t.signal });
  t.after(() => app.close());
  const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
  assert.ok(studio, "the demo's Studio server");
  const made = cmd(app.hub, "routine.create", { scope: { kind: "workspace" }, name: "Nightly digest", when: { kind: "manual" }, does: { kind: "turn", text: "Sum up the day.", to: { kind: "new_thread" }, model: "claude-opus-5-5", effort: "high" }, settings: { target: `node:${studio.id}`, ends: { kind: "never" } } });
  const id = made.result?.output?.row?.id;
  assert.ok(id, J(made));

  const width = async (w) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerWidth === ${w}`, 5_000);
  };
  /** The row once it has stopped moving. */
  const rest = async () => {
    let was = "";
    for (let i = 0; i < 40; i++) {
      const now = J(await app.run(`new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(${ROW}))))`));
      if (now === was) break;
      was = now;
      await new Promise((r) => setTimeout(r, 60));
    }
    return JSON.parse(was);
  };
  const edit = async (name) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "new" } }), true)`);
    await app.until(`!document.querySelector('.rt-formpg, .rt-pg')`, 10_000);
    await app.run(`(__pill.go({ project: null, screen: { kind: "runs", id: ${J(id)} } }), true)`);
    const press = `[...document.querySelectorAll('.main .rt-pg button')].find((b) => b.textContent.trim() === 'Edit' || b.getAttribute('aria-label') === 'Edit')`;
    await app.until(`!!${press}`, 20_000);
    await app.run(`(${press}.click(), true)`);
    await app.until(`${ROW}?.name === ${J(name)}`, 20_000);
  };

  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  const WIDTHS = [320, 340, 360, 380, 400, 420, 440, 460, 480, 500, 520, 540, 560, 580, 600];
  for (const name of ["Studio server", LONG]) {
    if (name !== studio.name) assert.equal(cmd(app.hub, "node.rename", { node: studio.id, name }).ok, true);
    const opened = new Map();
    for (const w of WIDTHS) {
      await width(w);
      await edit(name);
      const r = await rest();
      console.log(`step: ${name}, opened at ${w}: ${J(r)}`);
      assert.equal(r.over, 0, `${name}, opened at ${w}: nothing past its end: ${J(r)}`);
      opened.set(w, r);
    }
    assert.equal(opened.get(320).cut, true, `${name}: cut at 320, or this holds nothing: ${J(opened.get(320))}`);
    assert.equal(opened.get(600).cut, false, `${name}: whole at 600: ${J(opened.get(600))}`);

    await width(320);
    await edit(name);
    await rest();
    for (const [way, widths] of [["wider", WIDTHS], ["narrower", WIDTHS.toReversed()], ["at once", [320, 600, 320]]]) {
      for (const w of widths) {
        await width(w);
        assert.deepEqual(await rest(), opened.get(w), `${name}, ${way}, at ${w}: as opened there`);
      }
    }
  }
});
