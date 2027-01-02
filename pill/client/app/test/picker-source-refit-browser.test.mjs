// The composer's model and place chips (thread/Picker.tsx) as the model's chip says something else with the same choice
// picked: a second source starts to run the thread's model, so the chip names the source it runs on, and stops again. The
// thread names no source of its own, so nothing picked changes and the row's size does not either; the row is fitted as
// it is at that width with those words, beside a place, beside a lock, and for a thread out of sight meanwhile.
//
//   CHROME=… node --test test/picker-source-refit-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { cmd, openAppWithRoom, rows } from "./browser.mjs";
import { SONNET, seedSources, startRouter } from "./multi-source-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const ROW = `document.querySelector('.cmp:not([data-parked] *) > form.comp > .comp-bar > .comp-r')`;
/** How the row on screen is fitted, and the source its model's chip names. */
const FIT = `(() => {
  const r = ${ROW}, c = r?.querySelector(':scope > .u-mp-chip'), p = r?.querySelector(':scope > .u-mp-place');
  if (!c?.getClientRects().length || !p?.getClientRects().length) return null;
  const w = (e) => Math.round(e.getBoundingClientRect().width * 10) / 10;
  return { fit: r.dataset.pkFit ?? null, mark: r.dataset.pkMark !== undefined, lock: r.dataset.pkLock ?? null, chip: w(c), place: w(p), source: c.querySelector('.u-mp-chip-src')?.textContent ?? '', over: r.scrollWidth - r.clientWidth };
})()`;
const WIDTHS = Array.from({ length: 29 }, (_, i) => 320 + i * 10);
const NAMED = "pill-router";

test("a second source that starts or stops running the picked model fits the chips' row again: beside a place, a lock, and out of sight", { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 }, async (t) => {
  const router = await startRouter();
  t.signal.addEventListener("abort", router.close, { once: true });
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "multi_source_harnesses" });
  const app = await openAppWithRoom({ signal: t.signal }).finally(() => {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  });
  t.after(async () => (router.close(), await app.close()));

  const run = (name, args) => {
    const got = cmd(app.hub, name, args);
    assert.ok(got && got.ok !== false, `${name}: ${J(got)?.slice(0, 400)}`);
    return got;
  };
  const eventually = async (ok, what, ms = 30_000) => {
    for (const end = Date.now() + ms; !ok(); await sleep(150)) assert.ok(Date.now() < end, `not in time: ${what}`);
  };
  await seedSources({ cmd: run, rows: (kind) => rows(app.hub, kind), synced: (ok) => eventually(ok, "pill-router's models"), url: router.url });
  /** OpenCode on pill-router, and on OpenRouter too (which runs the same model) or not. */
  const both = (on) => run("harness.set_sources", { harness: "opencode", pill_router: true, providers: on ? ["OpenRouter"] : [] });
  const make = (title) => run("thread.create", { project: null, title, model: SONNET, harness: "opencode", effort: "high" }).result.output.row.id;
  const ids = { place: make("Beside a place"), lock: make("Beside a lock") };
  const other = make("Gone to");
  const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
  await eventually(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.microvm?.available === true, "Studio server's Isolated VMs");
  run("thread.set_target", { thread: ids.lock, target: `vm:${studio.id}` });

  const width = async (w) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerWidth === ${w}`, 5_000);
  };
  /** The row once its chip names `source` ("" for none) and it has stopped moving. */
  const rest = async (source) => {
    await app.until(`${FIT}?.source === ${J(source)}`, 15_000);
    let last = "";
    for (let i = 0; i < 40; i++) {
      const now = J(await app.run(`new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(${FIT}))))`));
      if (now === last) break;
      last = now;
      await sleep(60);
    }
    return JSON.parse(last);
  };
  const show = async (id) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`location.hash.includes(${J(id)}) && !!${ROW}?.querySelector(':scope > .u-mp-chip')`, 20_000);
    await app.run(`(document.querySelector('.app.phn .cmp:not([data-parked] *) > form.comp #msg')?.focus(), true)`);
    await app.until(`!!${FIT}`, 10_000);
  };
  /** How each width is fitted, its width changed under it: the one thing that has always fitted it again. */
  const swept = async (source) => {
    const out = new Map();
    for (const w of WIDTHS) {
      await width(w);
      out.set(w, await rest(source));
    }
    return out;
  };

  await width(390);
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });

  for (const [what, id] of Object.entries(ids)) await t.test(what, async () => {
    both(true);
    await show(id);
    await app.until(`!!${ROW}.querySelector(':scope > .u-mp-place${what === "lock" ? "[data-locked=vm]" : ":not([data-locked])"}')`, 15_000);
    const named = await swept(NAMED);
    both(false);
    const plain = await swept("");
    const own = rows(app.hub, "thread").find((r) => r.id === id);
    assert.deepEqual([own.model, own.harness, own.effort, own.source ?? null], [SONNET, "opencode", "high", null], "the thread's own choice is as it was made");
    const differ = WIDTHS.filter((w) => named.get(w).fit !== plain.get(w).fit || named.get(w).mark !== plain.get(w).mark);
    step(`${what}: fitted otherwise with its source named at ${differ.join(", ")}`);
    assert.ok(differ.length, `${what}: some width fits more with no source named: ${J([...named])} / ${J([...plain])}`);
    for (const w of new Set([differ[0], differ.at(-1)])) {
      await width(w);
      assert.deepEqual(await rest(""), plain.get(w), `${what} ${w}: no source named`);
      both(true);
      assert.deepEqual(await rest(NAMED), named.get(w), `${what} ${w}: its source named, it steps in for it`);
      both(false);
      assert.deepEqual(await rest(""), plain.get(w), `${what} ${w}: named no more, it steps back out`);

      // Out of sight meanwhile, it is fitted once it is back.
      await app.run(`(window.__row = ${ROW}, true)`);
      await show(other);
      await app.until(`!!window.__row.closest('[data-parked]')`, 10_000);
      both(true);
      await app.until(`window.__row.querySelector('.u-mp-chip-src')?.textContent === ${J(NAMED)}`, 15_000);
      await show(id);
      assert.equal(await app.run(`window.__row === ${ROW}`), true, "the very row that was left");
      assert.deepEqual(await rest(NAMED), named.get(w), `${what} ${w}: its source named while it was out of sight`);
      await app.run(`(window.__tried = 0, window.__fits = new MutationObserver((l) => (window.__tried += l.length)), window.__fits.observe(window.__row, { attributes: true, attributeFilter: ['data-pk-fit'] }), true)`);
      await show(other);
      await app.until(`!!window.__row.closest('[data-parked]')`, 10_000);
      await show(id);
      await sleep(300);
      assert.equal(await app.run(`window.__tried`), 0, `${what} ${w}: left and gone back to with nothing said anew, nothing is tried`);
      await app.run(`(window.__fits.disconnect(), true)`);
      both(false);
      await rest("");
    }
  });
});
