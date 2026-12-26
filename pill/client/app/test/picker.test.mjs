// The unified model picker (spec 5.4; kit/ModelPicker.tsx through thread/Picker.tsx), against a real hub. On the
// desktop it is a popover that leaves the page behind live (no inert, no scroll lock: `modal="trap-focus"`); on a
// phone it is a sheet titled "Model" with Close, the page behind held while it is open and given back as it was. A
// model with no effort closes it on the pick; one with efforts keeps it open on its dock, every change applied at
// once; a press on a row's effort bar picks model and effort in one and closes; Escape, a press outside and its own
// chip close it. The keys walk the rows and pick none until Enter. A row with a long name and a long provider stays
// whole inside the box (its words ellipsize, by spec; its full words are in its accessible name), and where it runs
// is its own chip beside it, whose hint wraps.
//
// Dropped from the legacy modal's tests: the OK button and the segmented Effort step (the kit picker has neither:
// every change is applied at once), and the desktop page hold (the desktop popover leaves the page live by design).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { MP, chipEffort, chipName, closePicker, isOpen, openPicker, pickRow, rowOf, search, settle, showView } from "./model-picker-ui.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A one-pixel PNG: a harness's own picture for the test. */
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const step = (what) => console.log(`step: ${what}`);
const chip = `document.querySelector('.comp .u-mp-chip')`;
const PANES = [".rail", ".col", ".th"];
const locks = `[document.documentElement.style.overflow, document.body.style.overflow]`;
/** Panes behind the picker that are inert now. */
const inertPanes = `${J(PANES)}.filter((p) => !!document.querySelector(p)?.closest('[inert]'))`;

/**
 * Whether the page holds every row the pickers' catalogue is made of (`thread/pickerData.ts`, `model.ts`: these very
 * lists). A picker opened before they are in opens on an empty strip; and the chip names the default model from the
 * workspace's row alone, so its name does not say they are.
 */
const catalogueIn = `[{ kind: "model", order: [{ field: "name" }] }, { kind: "harness", order: [{ field: "name" }] }, { kind: "account" }].every((spec) => { const keys = __pill.the().list(spec); return !!keys?.length && keys.every((k) => !!__pill.the().row(spec.kind, k)); })`;

/** The app again at a width, in dark, on the New thread screen outside any project, its picker shut and its models in. */
async function at(app, width, height) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
  // On its frame for this width too: a picker opened before the page has it is the other frame's (a popover on a phone).
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && document.documentElement.dataset.uAt === '${width <= 600 ? "phone" : "desk"}'`, 30_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
  // The mark comes with the model a new thread starts on: before it the chip reads "Choose a model".
  await app.until(`!!${chip}?.querySelector('.u-mp-mk')`, 20_000);
  await app.until(catalogueIn, 20_000);
}
/** Opens the picker; on the desktop, waits for its search to take the focus (on a phone it takes none). */
async function open(app) {
  await openPicker(app, chip);
  await app.until(`document.documentElement.dataset.uAt === 'phone' || !!document.activeElement?.classList.contains('u-mp-q')`, 5_000);
}
/** A key pressed and let go, as the keyboard sends it: Enter with its character, so a button takes it as a press. */
const key = async (app, name, code) => {
  await app.send("Input.dispatchKeyEvent", name === "Enter" ? { type: "keyDown", key: name, code: name, windowsVirtualKeyCode: code, text: "\r", unmodifiedText: "\r" } : { type: "rawKeyDown", key: name, code: name, windowsVirtualKeyCode: code });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: name, code: name, windowsVirtualKeyCode: code });
};

test("a pick with no effort closes it; one with efforts stays open on its dock; a bar picks both and closes; Escape, outside and the chip close it", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await at(app, 1440, 900);

    step("a popover on the desktop: the page behind stays live");
    await open(app);
    assert.equal(await app.run(`document.querySelector('${MP}').dataset.presentation ?? 'popover'`), "popover");
    assert.equal(await app.run(`${chip}.getAttribute('aria-haspopup')`), "dialog");
    assert.equal(await app.run(`document.activeElement?.classList.contains('u-mp-q')`), true, "the search has the focus");
    await new Promise((r) => setTimeout(r, 200));
    assert.deepEqual(await app.run(inertPanes), [], "nothing behind it is inert");
    assert.ok(!(await app.run(locks)).includes("hidden"), "the page's scroller is not locked");

    step("a model with no effort: picked, it closes");
    // Gemini 3.8 Flash offers no effort (its sign-in added it with none).
    await pickRow(app, "Gemini 3.8 Flash");
    await app.until(`!${isOpen}`, 5_000);
    await app.until(`${chipName(chip)} === 'Gemini 3.8 Flash'`);
    assert.equal(await app.run(chipEffort(chip)), "");

    step("a model with efforts: picked, it stays open on its dock; the slider's stop applies at once");
    await open(app);
    await pickRow(app, "Sonnet 5.5");
    await app.until(`!!document.querySelector('${MP} .u-mp-dock:not([hidden]) .u-mp-sl')`, 5_000);
    assert.ok(await app.run(isOpen), "still open on its dock");
    assert.equal(await app.run(`!!document.querySelector('${MP} .pkok, ${MP} [aria-label=Effort][role=radiogroup]')`), false, "no OK and no effort step");
    await app.until(`${chipName(chip)} === 'Sonnet 5.5'`, 5_000);
    const stops = await app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].map((s) => s.textContent)`);
    assert.ok(stops.length > 0, `stops ${J(stops)}`);
    const want = stops.includes("High") ? "High" : stops[stops.length - 1];
    await app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].find((s) => s.textContent === ${J(want)}).click()`);
    await app.until(`${chipEffort(chip)} === ${J(want)}`, 5_000);
    assert.ok(await app.run(isOpen), "a change of effort does not close it");
    await closePicker(app);
    assert.equal(await app.run(chipName(chip)), "Sonnet 5.5");

    step("a press on a row's bar picks model and effort in one, and closes");
    await open(app);
    await search(app, "Haiku 5.5");
    await app.until(`!!${rowOf("Haiku 5.5")}?.querySelector('.u-mp-bar')`, 10_000);
    const bar = await app.run(`${rowOf("Haiku 5.5")}.querySelector('.u-mp-bar').getAttribute('aria-label')`);
    assert.match(bar, /^Effort for Haiku 5\.5: /);
    const barEffort = bar.split(": ")[1];
    await app.run(`${rowOf("Haiku 5.5")}.querySelector('.u-mp-bar').click()`);
    await app.until(`!${isOpen}`, 5_000);
    assert.equal(await app.run(chipName(chip)), "Haiku 5.5");
    assert.equal(await app.run(chipEffort(chip)), barEffort);
    assert.equal(await app.run(`${chip}.getAttribute('aria-label')`), `Model: Haiku 5.5, ${barEffort}`, "the chip's name says model and effort");
    // Spec 5.4: the effort (and the harness's mark) in the second colour, the chevron's; the name in the text's.
    const tones = await app.run(`(() => { const c = ${chip}; const col = (s) => { const e = c.querySelector(s); return e ? getComputedStyle(e).color : null; }; return { effort: col('.u-mp-chip-e'), mark: col('.u-mp-mk'), chevron: col(':scope > .u-ic'), name: col('.u-mp-chip-n') }; })()`);
    assert.equal(tones.effort, tones.chevron, `the effort in the second colour: ${J(tones)}`);
    assert.equal(tones.mark, tones.chevron, `the mark in the second colour: ${J(tones)}`);
    assert.notEqual(tones.name, tones.chevron, `the name in the text's colour: ${J(tones)}`);

    step("Escape, a press outside and a press on its chip close it, the choice unchanged");
    await open(app);
    await closePicker(app);
    assert.equal(await app.run(chipName(chip)), "Haiku 5.5", "after Escape");
    await open(app);
    // Outside, on nothing that acts: the pane's own ground, by its foot (no scrim on the desktop, so a press lands on the
    // page; the title stands over the composer here, under the open box).
    const out = await app.run(`(() => { const r = document.querySelector('.th.fresh').getBoundingClientRect(); return { x: Math.round(r.left + 24), y: Math.round(r.bottom - 24) }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: out.x, y: out.y, button: "left", clickCount: 1 });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: out.x, y: out.y, button: "left", clickCount: 1 });
    await app.until(`!${isOpen}`, 5_000);
    assert.equal(await app.run(chipName(chip)), "Haiku 5.5", "after a press outside");
    await open(app);
    await app.run(`${chip}.click()`);
    await app.until(`!${isOpen}`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('${MP}').length`), 0, "no second picker opened by the chip");
    assert.equal(await app.run(chipName(chip)), "Haiku 5.5");

    step("a harness's own picture (harness.set_icon) is its mark: on the chip, in the strip and on the rows");
    // Every harness the hub has added (the page watches no harness list of its own here).
    const added = rows(app.hub, "harness").filter((h) => h.state !== "available").map((h) => h.name);
    assert.ok(added.length > 0, "harnesses added");
    const set = await app.run(`(async () => {
      const up = await __pill.the().send('picture.upload', { data: ${J(PNG)} }).answer;
      const at = up?.output?.at ?? up?.result?.at ?? up?.at ?? up?.row?.at ?? up?.output?.picture?.at;
      if (!at) return 'upload: ' + JSON.stringify(up);
      const said = [];
      for (const h of ${J(added)}) {
        const a = await __pill.the().send('harness.set_icon', { harness: h, icon: at }).answer;
        if (!a?.ok) said.push(h + ': ' + JSON.stringify(a));
      }
      return said.length ? said.join('; ') : true;
    })()`);
    assert.equal(set, true, `the picture set: ${set}`);
    await app.until(`!!${chip}.querySelector('img.pgi')`, 15_000);
    await open(app);
    await app.until(`!!document.querySelector('${MP} .u-mp-view img.pgi') && !!document.querySelector('${MP} .u-mp-row img.pgi')`, 10_000);
    await closePicker(app);
  } finally {
    await app.close();
  }
});

test("the keys walk the rows and pick none: Enter picks the row reached, and Enter in the search takes its first match", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await at(app, 1440, 900);
    // The model new work starts on is worked out just after the chip is drawn (`useStartModel`): read once it has come,
    // or its coming, under the arrows, reads as a pick.
    await app.until(`!['', 'Choose a model'].includes(${chipName(chip)} ?? '')`, 20_000);
    const before = await app.run(`${chipName(chip)} ?? ''`);
    await open(app);
    const focused = `document.activeElement?.closest('.u-mp-row')?.dataset.k ?? null`;
    const focusedName = `document.activeElement?.closest('.u-mp-row')?.querySelector('.u-mp-n')?.textContent ?? null`;
    // A view of several rows, so the arrows have somewhere to go: the strip's first harness that has two or more.
    const views = await app.run(`[...document.querySelectorAll('${MP} .u-mp-view')].map((b) => b.getAttribute('aria-label')).filter((n) => n !== 'Favourites')`);
    let many = null;
    for (const v of views) {
      await showView(app, v);
      if ((await app.run(`document.querySelectorAll('${MP} .u-mp-row').length`)) >= 2) {
        many = v;
        break;
      }
    }
    assert.ok(many, `a harness with two models or more: ${J(views)}`);
    await app.run(`document.querySelector('${MP} .u-mp-q').focus()`);
    // Down from the search goes into the list, to the row Tab goes to (the chosen one where it shows).
    const stop = await app.run(`document.querySelector('${MP} .u-mp-pick[tabindex="0"]')?.closest('.u-mp-row')?.dataset.k ?? null`);
    await key(app, "ArrowDown", 40);
    await app.until(`${focused} !== null`, 5_000);
    assert.equal(await app.run(focused), stop, "Down goes to the list's tab stop");
    // From the first row, so there are rows to walk wherever the chosen one stands.
    await key(app, "Home", 36);
    const seen = [await app.run(focused)];
    for (let i = 0; i < 3; i++) {
      await key(app, "ArrowDown", 40);
      seen.push(await app.run(focused));
      assert.ok(await app.run(isOpen), `still open after ${i + 2} arrow presses`);
    }
    assert.ok(new Set(seen).size > 1, `the arrows moved through the rows: ${J(seen)}`);
    await key(app, "ArrowUp", 38);
    assert.ok(await app.run(isOpen), "still open after an arrow up");
    // Up on the first row goes back to the search (a view of one row): Down takes the list again.
    if ((await app.run(focused)) === null) {
      assert.equal(await app.run(`document.activeElement?.classList.contains('u-mp-q')`), true, "up from the first row: the search");
      await key(app, "ArrowDown", 40);
      await app.until(`${focused} !== null`, 5_000);
    }
    assert.equal(await app.run(`${chipName(chip)} ?? ''`), before, "no model picked by the arrows");
    // One tab stop in the list: only one row's name button takes Tab.
    assert.equal(await app.run(`document.querySelectorAll('${MP} .u-mp-pick[tabindex="0"]').length`), 1, "one tab stop");

    step("Enter picks the row reached");
    const reached = await app.run(focusedName);
    await key(app, "Enter", 13);
    await app.until(`${chipName(chip)} === ${J(reached)}`, 5_000);
    // One with efforts stays open on its dock; one with none has closed.
    await closePicker(app);
    assert.equal(await app.run(chipName(chip)), reached);

    step("Enter in the search takes the first match, and the picker is done");
    await open(app);
    await search(app, "flash");
    await app.until(`!!${rowOf("Gemini 3.8 Flash")}`, 5_000);
    const first = await app.run(`document.querySelector('${MP} .u-mp-row .u-mp-n').textContent`);
    assert.match(first, /flash/i);
    await key(app, "Enter", 13);
    await app.until(`!${isOpen}`, 5_000);
    assert.equal(await app.run(chipName(chip)), first);
  } finally {
    await app.close();
  }
});

test("on a phone it is a sheet titled Model with Close that holds the page behind, given back as it was; on the desktop the page stays live", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    step("phone: a sheet, and the page behind held");
    await at(app, 390, 844);
    const scrollers = `[...document.querySelectorAll('*')].filter((e) => !e.closest(${J(MP)}) && e.scrollHeight > e.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(e).overflowY)).map((e) => e.scrollTop)`;
    const before = await app.run(locks);
    const tops = await app.run(scrollers);
    await open(app);
    assert.equal(await app.run(`document.querySelector('${MP}').dataset.presentation`), "sheet");
    assert.equal(await app.run(`document.querySelector('${MP} .u-mp-sheet-h h2')?.textContent`), "Model", "the sheet is titled");
    assert.ok(await app.run(`!!document.querySelector('${MP} .u-mp-sheet-h [aria-label=Close]')`), "a close control");
    // The field does not take the focus on a phone, or the keyboard would cover the list.
    assert.equal(await app.run(`document.activeElement?.classList.contains('u-mp-q')`), false, "the search does not take the focus");
    await app.until(`${locks}.includes("hidden")`, 20_000).catch(() => assert.fail("the page's scroller is locked"));
    await app.until(`${inertPanes}.length > 0`, 20_000).catch(() => assert.fail("the page behind the sheet is inert"));
    assert.equal(await app.run(`getComputedStyle(document.querySelector('${MP} .u-mp-list')).overscrollBehaviorY`), "contain", "the list's own scrolling stays in it");
    // The sheet springs up from the foot (ui-sdk's sheet driver animates its translate): measured once it rests.
    const rect = `(() => { const r = document.querySelector('${MP}').getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) }; })()`;
    const path = await settle(app, MP);
    console.log(`sheet: came to rest at ${J(path.at(-1))} after ${path.length} samples: ${J(path)}`);
    const box = await app.run(rect);
    assert.deepEqual([box.left, box.right, box.bottom], [0, 390, 844], `a sheet from the foot: ${J(box)}`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 195, y: Math.max(8, Math.round(box.top / 2)), deltaX: 0, deltaY: 600 });
    await new Promise((res) => setTimeout(res, 300));
    assert.deepEqual(await app.run(scrollers), tops, "nothing behind scrolled");
    await app.run(`document.querySelector('${MP} .u-mp-sheet-h [aria-label=Close]').click()`);
    await app.until(`!${isOpen}`, 20_000);
    await app.until(`${J(J(before))} === JSON.stringify(${locks})`, 20_000).catch(async () => assert.fail(`the page's scroller is given back: ${J(await app.run(locks))}`));
    await app.until(`${inertPanes}.length === 0`, 20_000).catch(async () => assert.fail(`the page is live again: ${J(await app.run(inertPanes))}`));

    step("phone under a finger: the library's scroll-snap sheet, still from the foot and whole in the window");
    // A coarse pointer is what a real phone has: ui-sdk then drives the sheet by scroll-snap (its own placing).
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await at(app, 390, 844);
    await open(app);
    const path2 = await settle(app, MP);
    const finger = await app.run(`(() => { const e = document.querySelector('${MP}'); const r = e.getBoundingClientRect(); return { driver: e.dataset.driver ?? null, top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), title: Math.round(e.querySelector('.u-mp-sheet-h h2').getBoundingClientRect().top) }; })()`);
    console.log(`sheet under a finger: ${J(finger)} after ${J(path2)}`);
    assert.deepEqual([finger.left, finger.right, finger.bottom], [0, 390, 844], `a sheet from the foot: ${J(finger)}`);
    assert.ok(finger.top > 844 * 0.1 && finger.title >= finger.top, `its head below the top of the window, inside the sheet: ${J(finger)}`);
    await app.run(`document.querySelector('${MP} .u-mp-sheet-h [aria-label=Close]').click()`);
    await app.until(`!${isOpen}`, 20_000);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });

    step("390: squeezed, the chips give way in order: the place to its mark alone, then the model's chevron, and at that last step its name ellipsizes, its own mark inside the pill");
    await at(app, 390, 844);
    await app.until(`!!document.querySelector('.comp-r .pkc.plc')`, 15_000);
    // The chip names the model a new thread starts on, its mark with it.
    await app.until(`!!${chip}?.querySelector('.u-mp-mk')`, 15_000);
    const row = `document.querySelector('.comp-r')`;
    const squeezed = `(() => { const c = ${chip}, r = c.getBoundingClientRect(), n = c.querySelector('.u-mp-chip-n'), on = (e) => !!e?.getClientRects().length; const inside = (e) => { const b = e.getBoundingClientRect(); return b.left >= r.left - 0.5 && b.right <= r.right + 0.5; }; return { fit: ${row}.dataset.pkFit, w: r.width, mark: on(c.querySelector('.u-mp-mk')) && inside(c.querySelector('.u-mp-mk')), chevron: on(c.querySelector(':scope > .u-ic')), name: on(n) ? n.clientWidth : 0, cut: on(n) && n.scrollWidth > n.clientWidth + 1, ellipsis: getComputedStyle(n).textOverflow, spill: ${row}.scrollWidth > ${row}.clientWidth + 1, called: c.getAttribute('aria-label') }; })()`;
    const steps = [];
    for (let width = 220; width >= 100; width -= 6) {
      await app.run(`(${row}.style.maxWidth = '${width}px', new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
      await app.until(`${row}.clientWidth <= ${width}`, 5_000);
      await new Promise((r) => setTimeout(r, 120));
      steps.push({ width, ...(await app.run(squeezed)) });
    }
    for (const s of steps) {
      assert.ok(s.mark && !s.spill, `its mark inside the pill, nothing past the row: ${J(s)}`);
      if (s.cut) assert.ok(s.name >= 64 && s.fit === "3" && !s.chevron && s.ellipsis === "ellipsis", `cut last, after its chevron, and never to a stub: ${J(s)}`);
    }
    const least = steps.at(-1);
    assert.deepEqual([least.fit, least.name, least.chevron, least.w], ["3", 0, false, 44], `at the last its mark alone, a finger's 44: ${J(least)}`);
    assert.equal(least.called, steps[0].called, "called by its whole name all the while");
    // The place is one mark, a finger's 44 across, its name still what it is called.
    const place = await app.run(`(() => { const p = document.querySelector('.comp-r .pkc.plc'), r = p.getBoundingClientRect(); const drawn = [...p.children].filter((e) => e.getClientRects().length); return { w: r.width, marks: drawn.length, icon: drawn[0]?.classList.contains('u-mp-place-i') ?? false, lines: (() => { const c = drawn[0] && getComputedStyle(drawn[0]); return !!c && c.fill === 'none' && c.stroke !== 'none'; })(), name: p.getAttribute('aria-label') }; })()`);
    assert.ok(place.w >= 44 && place.marks === 1 && place.icon && place.lines && /^Where it runs: ./.test(place.name), J(place));
    await app.run(`(document.querySelector('.comp-r').style.maxWidth = '', true)`);

    step("390: the Assistant's header chip, capped in width, keeps its mark and chevron inside the pill");
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant" } })`);
    const head = `document.querySelector('.asx .amh .amm .u-mp-chip')`;
    await app.until(`!!${head}`, 20_000);
    const capped = await app.run(`(() => { const c = ${head}, r = c.getBoundingClientRect(), n = c.querySelector('.u-mp-chip-n'); const ok = (e) => { if (!e) return true; const b = e.getBoundingClientRect(); return b.width > 0 && b.left >= r.left - 0.5 && b.right <= r.right + 0.5; }; return { ellipsis: getComputedStyle(n).textOverflow, mark: ok(c.querySelector('.u-mp-mk')), chevron: ok(c.querySelector(':scope > .u-ic')) }; })()`);
    assert.equal(capped.ellipsis, "ellipsis", `the name can give way: ${J(capped)}`);
    assert.ok(capped.mark === true && capped.chevron === true, `mark and chevron inside: ${J(capped)}`);

    step("desktop: a popover, and the page behind live");
    await at(app, 1440, 900);
    await open(app);
    await new Promise((r) => setTimeout(r, 200));
    assert.deepEqual(await app.run(inertPanes), [], "nothing behind the desktop popover is inert");
    assert.ok(!(await app.run(locks)).includes("hidden"), "the page's scroller is not locked");
    await closePicker(app);
  } finally {
    await app.close();
  }
});

test("a long model and provider stay whole in the box at 390, 820 and 1024: the mark, the name and the provider shown, the full words named; the place hint wraps", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    // OpenCode, added, on a provider with a long name serving a model with a long name: its rows name the provider.
    await app.run(`__pill.the().send('harness.add', { name: 'opencode', version: '1' }).answer.then(() => true)`);
    assert.ok(await app.run(
      `__pill.the().send('api_provider.add', { name: 'Acme Router', preset: 'custom', base_url: 'https://router.example/v1', wire: 'openai_compatible', models: { 'Acme Large Reasoning Preview 2026': 'acme/large-reasoning-preview-2026' }, harnesses: ['opencode'], verify: false, key: 'demo-acme-router', label: 'Acme Router for the whole team' }).answer.then((a) => a.ok)`,
    ), "the provider added");
    await app.run(`__pill.the().send('harness.set_auth', { harness: 'opencode', mode: 'api', provider: 'Acme Router' }).answer.then((a) => a.ok)`);
    const NAME = "Acme Large Reasoning Preview 2026";
    for (const [width, height] of [[390, 844], [820, 1180], [1024, 1366]]) {
      await at(app, width, height);
      await open(app);
      await search(app, "Acme");
      await app.until(`!!${rowOf(NAME, "OpenCode")}`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}: ${J(await app.run(`[...document.querySelectorAll('${MP} .u-mp-row')].map((o) => o.querySelector('.u-mp-pick')?.getAttribute('aria-label'))`))}`);
      });
      // Measured at rest: on a phone the sheet springs up from the foot (#37103: read mid-spring, the rows' parts read
      // outside a box that had not come to rest yet), so the box and its rows are read once it has stopped moving.
      await settle(app, MP);
      // Every row's parts inside its row and the box, none collapsed to nothing.
      const out = await app.run(`(() => {
        const d = document.querySelector('${MP}').getBoundingClientRect();
        return [...document.querySelectorAll('${MP} .u-mp-row :is(.u-mp-mk, .u-mp-n, .u-mp-p, .u-mp-state)')].filter((e) => {
          const r = e.getBoundingClientRect();
          const o = e.closest('.u-mp-row').getBoundingClientRect();
          return r.width === 0 || r.right > Math.min(o.right, d.right) + 1 || r.left < Math.max(o.left, d.left) - 1;
        }).map((e) => { const r = e.getBoundingClientRect(); const o = e.closest('.u-mp-row').getBoundingClientRect(); const px = (...n) => n.map(Math.round); return e.className + ': ' + e.textContent + ' ' + JSON.stringify({ e: px(r.left, r.right, r.width), row: px(o.left, o.right), box: px(d.left, d.right) }); });
      })()`);
      assert.deepEqual(out, [], `${width}: outside its row or the box`);
      const face = await app.run(`(() => { const o = ${rowOf(NAME, "OpenCode")}; return { label: o.querySelector('.u-mp-pick').getAttribute('aria-label'), provider: o.querySelector('.u-mp-p')?.textContent, mark: !!o.querySelector('.u-mp-mk > :is(svg, img, .pg)') }; })()`);
      assert.deepEqual(face, { label: `${NAME}, OpenCode, Acme Router for the whole team`, provider: "Acme Router for the whole team", mark: true }, `${width}`);
      // Claude Code's rows name no provider.
      await search(app, "Sonnet");
      await app.until(`!!document.querySelector('${MP} .u-mp-row')`, 5_000);
      assert.ok(await app.run(`[...document.querySelectorAll('${MP} .u-mp-row')].filter((o) => /, Claude Code(,|$)/.test(o.querySelector('.u-mp-pick')?.getAttribute('aria-label') ?? '')).every((o) => !o.querySelector('.u-mp-p'))`), `${width}`);
      // Start edges: the search's magnifier and the rows' marks stand on one line.
      const edges = await app.run(`(() => { const q = document.querySelector('${MP} .u-mp-find > .u-ic').getBoundingClientRect().left; const m = document.querySelector('${MP} .u-mp-row .u-mp-pick > .u-mp-mk').getBoundingClientRect().left; return [q, m].map(Math.round); })()`);
      assert.ok(Math.abs(edges[0] - edges[1]) <= 1, `${width}: start edges ${J(edges)}`);
      await closePicker(app).catch(async () => {
        await app.run(`document.querySelector('${MP} [aria-label=Close]')?.click()`);
        await app.until(`!${isOpen}`, 5_000);
      });

      // Where it runs is its own chip beside the model's: its hint wraps where it has no room.
      // The demo has several machines: a Home composer always has the chip.
      const place = `document.querySelector('.comp-r .pkc.plc')`;
      await app.until(`!!${place}`, 15_000);
      assert.match(await app.run(`${place}.getAttribute('aria-label')`), /^Where it runs: ./, "named Where it runs: and the place (spec 7.2)");
      await app.run(`${place}.click()`);
      await app.until(`[...document.querySelectorAll('.pkp.plp .pka')].some((e) => e.textContent === 'Where new runs start')`, 15_000);
      const hints = await app.run(`[...document.querySelectorAll('.pkp.plp .pka')].map((e) => [e.textContent, getComputedStyle(e).whiteSpace, getComputedStyle(e).textOverflow])`);
      assert.ok(hints.every(([, ws, to]) => ws !== "nowrap" && to !== "ellipsis"), `${width}: ${J(hints)}`);
      await key(app, "Escape", 27);
      await app.until(`!document.querySelector('.pkp.plp')`, 5_000).catch(() => app.run(`${place}.click()`));
    }
  } finally {
    await app.close();
  }
});
