// The model picker opened before the model catalogue has come (a fresh load: the chip is drawn from the saved model
// already), against a real hub, the page's list of harnesses emptied until the test gives it back. The open picker had
// taken an empty catalogue and stayed empty until opened again. It now fills in place as it would have opened: the
// chosen model's harness on the strip, its row in sight, its efforts and speeds in the dock and the box sized for
// them, on the desktop, an iPad and a phone's sheet; words typed (or Favourites pressed) before then are kept; and
// once there are rows, a later change of the catalogue moves none of them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { MP, closePicker, isOpen, openPicker, search, settle } from "./model-picker-ui.mjs";
import { cmd, routeSpeeds, stageModels } from "./speed-seed.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const chip = `document.querySelector('.comp .u-mp-chip')`;
const THREE = ["standard", "fast", "ultrafast"];
// A list long enough that its last rows are out of sight at the top, the chosen one near its end.
const LAB = Array.from({ length: 20 }, (_, i) => ({ id: `gpt-7-lab-${String(i + 1).padStart(2, "0")}`, speeds: THREE, efforts: ["low", "high"], wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["codex", "opencode"] }));
const CHOSEN = LAB[17].id;
const SURFACES = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "iPad", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

/**
 * The page's list of harnesses emptied, as before the hub's first answer: the catalogue has no rows till `__letGo()`
 * gives it back. Told to what watches the list (the pickers' shared reads, alive from the app's start).
 */
const HOLD = `(() => {
  const lists = [...__pill.the().watched.entries()].filter(([k]) => /^l:.*"harness"/.test(k)).map(([, w]) => w);
  const say = (of) => { for (const w of lists) for (const fn of w.listeners) fn(of(w), false, false); return lists.length; };
  window.__letGo = () => say((w) => w.value);
  return say(() => []);
})()`;

/** The New thread composer's picker, which opens above its chip where it fits. */
const COMPOSER = { screen: { kind: "new" }, chip };
/** Settings, Models, Default model: one of the many that open below. */
const DEFAULT = { screen: { kind: "settings-page", area: "models" }, chip: `document.querySelector('.u-mp-chip[aria-label^="Default model"]')` };

/**
 * The app loaded afresh on `s`, the harnesses taken away, and the picker of `at` opened on no rows; its chip put `y` down
 * the window first, when given, and held there whatever the page under it does.
 */
async function openEarly(app, s, at = COMPOSER, y = null) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: s.width, height: s.height, deviceScaleFactor: 2, mobile: s.width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", s.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main, .u-dock') && __pill.the().status.caughtUp`, 30_000);
  await app.send("Emulation.setEmulatedMedia", { features: s.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] : [] });
  await app.run(`(__pill.go({ project: null, screen: ${J(at.screen)} }), true)`);
  await app.until(`/lab.18/i.test(${at.chip}?.querySelector('.u-mp-chip-n')?.textContent ?? '')`, 20_000);
  // The screen at rest, everything it reads in, before the list is taken away.
  await new Promise((r) => setTimeout(r, 500));
  assert.ok((await app.run(HOLD)) > 0, `${s.name}: a list of harnesses is watched`);
  await new Promise((r) => setTimeout(r, 100));
  if (y !== null) await app.run(`(() => { const c = ${at.chip}, l = c.getBoundingClientRect().left; Object.assign(c.style, { position: 'fixed', top: '0px', left: '0px' }); const r = c.getBoundingClientRect(); c.style.top = ${y} - r.top + 'px'; c.style.left = l - r.left + 'px'; return true; })()`);
  await openPicker(app, at.chip);
  await settle(app, MP);
  const none = await look(app);
  assert.deepEqual([none.rows.length, none.views, none.on], [0, ["Favourites"], "Favourites"], `${s.name}: opened on no rows: ${J(none)}`);
}

/** Everything the open picker shows, and how its box stands. */
const look = (app) =>
  app.run(`(() => {
    const m = document.querySelector('${MP}'), list = m.querySelector('.u-mp-list'), l = list.getBoundingClientRect(), b = m.getBoundingClientRect();
    const cur = m.querySelector('.u-mp-pick[aria-current=true]')?.closest('.u-mp-row'), c = cur?.getBoundingClientRect();
    const views = [...m.querySelectorAll('.u-mp-view')];
    return {
      rows: [...m.querySelectorAll('.u-mp-row')].map((r) => r.dataset.k), views: views.map((v) => v.getAttribute('aria-label')), on: views.find((v) => v.getAttribute('aria-checked') === 'true')?.getAttribute('aria-label') ?? null,
      chosen: cur?.dataset.k ?? null, inSight: !!c && c.top >= l.top - 0.5 && c.bottom <= l.bottom + 0.5, scroll: Math.round(list.scrollTop),
      dock: !m.querySelector('.u-mp-dock').hidden, stops: m.querySelectorAll('.u-mp-stop').length, speeds: [...m.querySelectorAll('.u-mp-spd-o')].map((o) => [o.textContent.trim(), o.getAttribute('aria-checked')]),
      sizes: [m.style.getPropertyValue('--u-mp-rows'), m.style.getPropertyValue('--u-mp-dock')], box: [b.top, b.bottom].map(Math.round), side: m.dataset.side ?? null, room: [m.style.getPropertyValue('--available-height'), m.style.getPropertyValue('--u-pop-room')], q: m.querySelector('.u-mp-q').value, none: m.querySelector('.u-mp-none').textContent,
    };
  })()`);

async function letGo(app) {
  await app.run(`__letGo()`);
  await app.until(`document.querySelectorAll('${MP} .u-mp-view').length > 1`, 10_000);
  await settle(app, MP);
}

/** Closed (a phone's by its Close) and opened again, the catalogue there from the start. */
async function reopened(app, s, at = COMPOSER) {
  if (s.width <= 600) {
    await app.run(`document.querySelector('${MP} [aria-label=Close]').click()`);
    await app.until(`!${isOpen}`, 5_000);
  } else await closePicker(app);
  await new Promise((r) => setTimeout(r, 500));
  await openPicker(app, at.chip);
  await settle(app, MP);
}

/** The demo with the long list, its default model the last but two under Codex. */
async function start(t) {
  const app = await openApp({ signal: t.signal });
  const { router } = await stageModels(app.hub, LAB).catch(async (e) => (await app.close(), Promise.reject(e)));
  const set = cmd(app.hub, "workspace.set_default_model", { model: CHOSEN, harness: "codex", speed: "fast" });
  assert.ok(set.ok !== false, J(set));
  return { app, router, close: async () => (router.close(), await app.close()) };
}

test("opened before the catalogue, it fills in place as if opened after it: the view, the chosen row, the dock and the box", async (t) => {
  const { app, close } = await start(t);
  try {
    for (const s of SURFACES) {
      step(s.name);
      await openEarly(app, s);
      await letGo(app);
      const late = await look(app);
      console.log(`${s.name}: ${J({ ...late, rows: late.rows.length })}`);
      assert.equal(late.on, "Codex", `${s.name}: the chosen model's harness: ${J(late)}`);
      assert.ok(late.rows.length >= LAB.length && late.chosen?.endsWith(CHOSEN) && late.inSight, `${s.name}: its rows, the chosen one in sight: ${J(late)}`);
      assert.ok(late.scroll > 0, `${s.name}: a row the list's top would not show: ${J(late)}`);
      assert.ok(late.dock && late.stops === 2, `${s.name}: the dock with its efforts: ${J(late)}`);
      assert.deepEqual(late.speeds, [["Standard", "false"], ["Fast", "true"], ["Ultra Fast", "false"]], s.name);
      await reopened(app, s);
      assert.deepEqual(late, await look(app), `${s.name}: the same as opened with the catalogue there`);
      await app.send("Emulation.setEmulatedMedia", { features: [] });
    }
  } finally {
    await close();
  }
});

// The empty box fits below a chip that the whole one does not (or above one, for the composer's): it changes sides as it
// fills, and never past the window. `side`: where it must stand once filled.
const PLACED = [
  { at: DEFAULT, width: 1440, height: 900, y: 300, side: "bottom" },
  { at: DEFAULT, width: 1440, height: 900, y: 550, side: "top" },
  { at: DEFAULT, width: 1440, height: 900, y: 840, side: "top" },
  { at: DEFAULT, width: 1280, height: 720, y: 480, side: "top" },
  { at: DEFAULT, width: 834, height: 1194, finger: true, y: 760, side: "top" },
  { at: COMPOSER, width: 1440, height: 900, y: 300, side: "bottom" },
  { at: COMPOSER, width: 1440, height: 900, y: 442, side: "top" },
  { at: COMPOSER, width: 834, height: 1194, finger: true, y: 300, side: "bottom" },
];

test("wherever its chip stands, the box that fills late takes the side, the room and the height it would have opened with", async (t) => {
  const { app, close } = await start(t);
  try {
    for (const p of PLACED) {
      const s = { ...p, name: `${p.at === DEFAULT ? "Default model" : "New thread"}, ${p.width}x${p.height}, chip at ${p.y}` };
      step(s.name);
      await openEarly(app, s, p.at, p.y);
      await letGo(app);
      const late = await look(app);
      const top = await app.run(`${p.at.chip}.getBoundingClientRect().top`);
      console.log(`${s.name}: ${J({ side: late.side, box: late.box, room: late.room })}`);
      assert.ok(Math.abs(top - p.y) <= 1, `${s.name}: the chip where it was put: ${top}`);
      assert.equal(late.side, p.side, `${s.name}: ${J({ ...late, rows: late.rows.length })}`);
      assert.ok(late.box[0] >= 7 && late.box[1] <= p.height - 7, `${s.name}: inside the window: ${J(late.box)}`);
      assert.ok(late.room[0] && !late.room[1], `${s.name}: held to ui-sdk's room again: ${J(late.room)}`);
      assert.ok(late.inSight, `${s.name}: the chosen row in sight`);
      await reopened(app, s, p.at);
      assert.deepEqual(late, await look(app), `${s.name}: the same as opened with the catalogue there`);
      await app.send("Emulation.setEmulatedMedia", { features: [] });
    }
    step("words typed before it changes sides stay, and so does the focus");
    const s = { ...SURFACES[0], name: "typed, a low chip" };
    await openEarly(app, s, DEFAULT, 650);
    await search(app, "lab");
    await letGo(app);
    const late = await look(app);
    assert.deepEqual([late.side, late.q, await app.run(`document.activeElement?.classList.contains('u-mp-q')`)], ["top", "lab", true], J({ ...late, rows: late.rows.length }));
    await reopened(app, s, DEFAULT);
    await search(app, "lab");
    await settle(app, MP);
    assert.deepEqual(late, await look(app), "the same as searched in one opened with the catalogue there");
  } finally {
    await close();
  }
});

test("words typed before the catalogue came are kept, and find their rows; cleared, the chosen model's harness shows", async (t) => {
  const { app, close } = await start(t);
  try {
    for (const s of [SURFACES[0], SURFACES[2]]) {
      step(s.name);
      await openEarly(app, s);
      await search(app, "lab 1");
      await letGo(app);
      const late = await look(app);
      assert.equal(late.q, "lab 1", `${s.name}: the words stay: ${J(late)}`);
      assert.ok(late.rows.length >= 10 && late.rows.every((k) => /lab-1\d$/.test(k)), `${s.name}: the rows they find: ${J(late)}`);
      await search(app, "");
      await settle(app, MP);
      const cleared = await look(app);
      assert.deepEqual([cleared.on, cleared.rows.length >= LAB.length], ["Codex", true], `${s.name}: ${J(cleared)}`);
      // The box while searching is the one a search in a picker opened with the catalogue has.
      await reopened(app, s);
      await search(app, "lab 1");
      await settle(app, MP);
      const after = await look(app);
      assert.deepEqual([late.rows, late.sizes, late.box], [after.rows, after.sizes, after.box], `${s.name}: the box a search has`);
      await app.send("Emulation.setEmulatedMedia", { features: [] });
    }
  } finally {
    await close();
  }
});

test("Favourites pressed before the catalogue came stays; and once there are rows, a change of the catalogue waits for the next open", async (t) => {
  const { app, router, close } = await start(t);
  try {
    await openEarly(app, SURFACES[0]);
    await app.run(`document.querySelector('${MP} .u-mp-view').click()`);
    await letGo(app);
    const favs = await look(app);
    assert.equal(favs.on, "Favourites", `the view pressed: ${J(favs)}`);
    assert.ok(favs.views.length > 1 && favs.dock, `the strip and the dock came: ${J(favs)}`);
    await closePicker(app);

    await openEarly(app, SURFACES[0]);
    await letGo(app);
    const was = await look(app);
    await routeSpeeds(app.hub, router, CHOSEN, ["standard"]);
    // The page has it: a row read off the copy says the one speed.
    await app.until(`new Promise((done) => { const p = __pill.the(); let off = () => {}; off = p.watchList({ kind: "model" }, (keys) => { for (const k of keys) p.watchRow("model", k, (r) => r?.name === ${J(CHOSEN)} && r.speeds?.length === 1 && done(true)); }); setTimeout(() => done(false), 1000); })`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.deepEqual(await look(app), was, "the open picker is as it was");
    await reopened(app, SURFACES[0]);
    assert.deepEqual((await look(app)).speeds, [], "opened again: the model is offered one speed now");
  } finally {
    await close();
  }
});
