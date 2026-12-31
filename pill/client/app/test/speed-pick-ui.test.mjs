// The speed control (Option A, owner sign-off) in the unified model picker, against a real hub (demo/run.mjs): a
// model offered at more than one speed its harness sends shows Standard, Fast (a bolt) and Ultra Fast (two) under its
// effort slider, the box growing by the control's row only then (+0px on a Standard-only model); Claude Code offers
// Fast at most and OpenCode none (`speed_option`); Standard is chosen until the member picks another, which the chip
// then says (Standard adds nothing); a speed goes with the model it was picked for (another model, by a row or a bar,
// starts at Standard; a harness twin clamps down, never up); a saved speed the model is no longer offered is neither
// shown nor sent again; the arrows move the choice; under a finger each choice is itself 44px; a crowded 7- or 8-stop
// ladder names its stops without overlap, above the control; built-in jobs (Naming threads and its fallbacks, Memory)
// and Dictation's cleanup show no control; and a new project's roles never start at the default model's speed. A chip too
// narrow for its model's name keeps its bolts beside the mark, whatever place stands beside it (composer-next.css).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp, openAppWithRoom, openComposer } from "./browser.mjs";
import { addChain } from "./failover-world.mjs";
import { MP, closePicker, isOpen, openPicker, pickRow, pickWithEffort, rowOf, rowWords, search } from "./model-picker-ui.mjs";
import { EIGHT, HARNESS, SEVEN, cmd, routeSpeeds, rows, stageModels } from "./speed-seed.mjs";
import { TEAM } from "./np-team.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const chip = `document.querySelector('.comp .u-mp-chip')`;
const SPD = `document.querySelector('${MP} .u-mp-spd')`;
const segs = `[...document.querySelectorAll('${MP} .u-mp-spd-o')].map((o) => [o.textContent.trim(), o.getAttribute('aria-checked'), o.querySelectorAll('svg use').length])`;
const seg = (word) => `[...document.querySelectorAll('${MP} .u-mp-spd-o')].find((o) => o.textContent.trim() === ${J(word)})`;
const chipSpeed = (c = chip) => `(() => { const s = ${c}?.querySelector('.u-mp-chip-s'); return s ? [s.querySelector('span')?.textContent ?? '', s.querySelectorAll('svg use').length] : null; })()`;
const room = `(() => { const b = document.querySelector('${MP}'); const d = b.querySelector('.u-mp-dock'); return { box: Math.round(b.getBoundingClientRect().height), dock: d.hidden ? 0 : Math.round(d.getBoundingClientRect().height), prop: b.style.getPropertyValue('--u-mp-dock'), tap: parseFloat(getComputedStyle(b).getPropertyValue('--u-tap')) }; })()`;

/** The app again at a width (and a finger's pointer), in a mode, on the New thread screen outside any project. */
async function at(app, width, height, { finger = false, mode = "ink" } = {}) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
  await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] : [] });
  await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
  await app.until(`!!${chip}`, 20_000);
}

/** The visible effort names' boxes, the names' row and the speed control, as drawn. */
const stopsDrawn = `(() => {
  const g = document.querySelector('${MP} .u-mp-stops');
  if (!g) return null;
  const r = (e) => { const b = e.getBoundingClientRect(); return [b.left, b.right, b.top, b.bottom].map((n) => Math.round(n * 10) / 10); };
  const all = [...g.children];
  return {
    row: r(g),
    shown: all.map((e, k) => [k, e.textContent, getComputedStyle(e).visibility !== 'hidden', e.classList.contains('u-mp-on'), r(e)]),
    spd: document.querySelector('${MP} .u-mp-spd') ? r(document.querySelector('${MP} .u-mp-spd')) : null,
  };
})()`;

/** Named stops never touch (a gap of 4 at least), stay inside the names' row, and the chosen stop and both ends are named; all of it above the speed control. */
function assertStops(d, n, what) {
  assert.ok(d, `${what}: no stops`);
  assert.equal(d.shown.length, n, `${what}: ${n} stops`);
  const shown = d.shown.filter((s) => s[2]);
  for (let i = 1; i < shown.length; i++) assert.ok(shown[i][4][0] - shown[i - 1][4][1] >= 4, `${what}: ${shown[i - 1][1]} and ${shown[i][1]} touch: ${J(shown)}`);
  for (const s of shown) assert.ok(s[4][0] >= d.row[0] - 0.5 && s[4][1] <= d.row[1] + 0.5, `${what}: ${s[1]} outside its row ${J(d.row)}: ${J(s[4])}`);
  assert.ok(d.shown[0][2] && d.shown[n - 1][2], `${what}: both ends named: ${J(d.shown)}`);
  const on = d.shown.find((s) => s[3]);
  if (on) assert.ok(on[2], `${what}: the chosen stop is named`);
  if (d.spd) assert.ok(d.row[3] <= d.spd[2], `${what}: the names stand above the speed control: ${J(d.row)} / ${J(d.spd)}`);
}

test("Option A: Standard-only +0px, the tiers by harness, the chip, a speed per model, the keys, the stops, a finger's target", async (t) => {
  const app = await openApp({ signal: t.signal });
  let router = null;
  try {
    const m = await stageModels(app.hub);
    router = m.router;
    /** A staged model's row under the harness that draws its speed control. */
    const pick = (name, harness = HARNESS[name]) => pickRow(app, name, harness);
    await at(app, 1440, 900);
    await openPicker(app, chip);

    step("a Standard-only model with efforts: today's dock, no control, +0px");
    await pick(m.one);
    await app.until(`!!document.querySelector('${MP} .u-mp-sl')`, 10_000);
    const one = await app.run(room);
    assert.equal(await app.run(`!!${SPD}`), false, "no speed control");
    assert.equal(one.prop, "", "the stylesheet's own room (2*tap+33)");
    assert.equal(one.dock, one.tap * 2 + 33, `the dock as today: ${J(one)}`);

    step("Claude Code: a model offered at Ultra Fast too shows Standard | Fast (its harness sends Fast at most); the box grows by one tap and 8");
    await pick(m.two);
    await app.until(`!!${SPD}`, 10_000);
    assert.deepEqual(await app.run(segs), [["Standard", "true", 0], ["Fast", "false", 1]]);
    assert.equal(await app.run(`${SPD}.getAttribute('role')`), "radiogroup");
    assert.equal(await app.run(`${SPD}.getAttribute('aria-label')`), `Speed for ${await app.run(rowWords(m.two, HARNESS[m.two]))}`, "named as its row says the model");
    const two = await app.run(room);
    assert.equal(two.dock - one.dock, one.tap + 8, `+tap+8: ${J({ one, two })}`);
    assert.equal(two.prop, "calc(var(--u-tap) * 3 + 41px + var(--u-mp-spd-extra, 0px))", `the box keeps the control's row: ${J(two)}`);
    assert.equal(await app.run(chipSpeed()), null, "Standard: nothing on the chip");

    step("Fast picked: the chip says a bolt and Fast; its name says it");
    await app.run(`${seg("Fast")}.click()`);
    await app.until(`${seg("Fast")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    assert.deepEqual(await app.run(chipSpeed()), ["Fast", 1]);
    assert.match(await app.run(`${chip}.getAttribute('aria-label')`), /, Fast$/);

    step("another model starts at Standard (a speed goes with its model); on Codex all three, the arrows move the choice");
    await pick(m.three);
    await app.until(`document.querySelectorAll('${MP} .u-mp-spd-o').length === 3`, 10_000);
    assert.deepEqual(await app.run(segs), [["Standard", "true", 0], ["Fast", "false", 1], ["Ultra Fast", "false", 2]]);
    assert.equal(await app.run(chipSpeed()), null, "Fast on Claude Opus is not carried to GPT");
    await app.run(`${seg("Fast")}.click()`);
    await app.until(`${seg("Fast")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    await app.run(`${seg("Fast")}.focus()`);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
    await app.until(`${seg("Ultra Fast")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    await app.until(`document.activeElement === ${seg("Ultra Fast")}`, 2_000);
    assert.deepEqual(await app.run(chipSpeed()), ["Ultra Fast", 2]);
    assert.equal(await app.run(`[...document.querySelectorAll('${MP} .u-mp-spd-o')].map((o) => o.tabIndex).join()`), "-1,-1,0", "one tab stop: the chosen");

    step("the 7-stop ladder names its stops without overlap, above the control, whichever stop is on");
    for (const word of ["Low", "Max", "Persistent"]) {
      await app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].find((s) => s.textContent === ${J(word)})?.click()`);
      await app.until(`[...document.querySelectorAll('${MP} .u-mp-stop.u-mp-on')].some((s) => s.textContent === ${J(word)})`, 5_000);
      await new Promise((r) => setTimeout(r, 150));
      assertStops(await app.run(stopsDrawn), 7, `desktop, ${word} on`);
    }
    assert.deepEqual(await app.run(chipSpeed()), ["Ultra Fast", 2], "an effort changed keeps the speed the model offers");

    step("the same model under OpenCode (it takes no speed): no control, Standard; back on Codex it stays Standard, never upgraded");
    const hs = (name) => `document.querySelector('${MP} .u-mp-hs [aria-label=${J(name)}]')`;
    await app.until(`!!${hs("OpenCode")}`, 10_000);
    await app.run(`${hs("OpenCode")}.click()`);
    await app.until(`!${SPD} && ${hs("OpenCode")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    assert.equal(await app.run(chipSpeed()), null, "OpenCode: nothing on the chip");
    await app.run(`${hs("ChatGPT")}.click()`);
    await app.until(`${hs("ChatGPT")}?.getAttribute('aria-checked') === 'true' && !!${SPD}`, 5_000);
    assert.deepEqual((await app.run(segs)).map((s) => s[1]), ["true", "false", "false"], "back on ChatGPT at Standard");

    step("a bar's press on another model picks it at Standard and closes: nothing unseen is carried");
    await app.run(`${seg("Fast")}.click()`);
    await app.until(`${seg("Fast")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    await pickWithEffort(app, m.two, HARNESS[m.two], "High");
    await app.until(`!${isOpen}`, 5_000);
    assert.equal(await app.run(chipSpeed()), null, "Claude Opus at High, Standard");
    assert.match(await app.run(`${chip}.getAttribute('aria-label')`), /High$/);

    step("a saved speed the model is no longer offered: no bolt on the chip, and an effort changed sends none");
    await openPicker(app, chip);
    await pick(m.two);
    await app.until(`!!${SPD}`, 10_000);
    await app.run(`${seg("Fast")}.click()`);
    await app.until(`!!${chip}?.querySelector('.u-mp-chip-s')`, 5_000);
    await closePicker(app);
    await routeSpeeds(app.hub, router, m.two, []);
    await app.until(`!${chip}?.querySelector('.u-mp-chip-s')`, 15_000);
    assert.doesNotMatch(await app.run(`${chip}.getAttribute('aria-label')`), /Fast/);
    await openPicker(app, chip);
    await app.until(`!!document.querySelector('${MP} .u-mp-sl')`, 10_000);
    assert.equal(await app.run(`!!${SPD}`), false, "no control left to clear it from");
    await app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].find((s) => s.textContent === 'Low')?.click()`);
    await app.until(`[...document.querySelectorAll('${MP} .u-mp-stop.u-mp-on')].some((s) => s.textContent === 'Low')`, 5_000);
    await closePicker(app);
    await routeSpeeds(app.hub, router, m.two, ["standard", "fast", "ultrafast"]);
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(await app.run(chipSpeed()), null, "the effort's change cleared it: offered Fast again, still Standard");

    step("a finger (834x1194, coarse): every choice is itself 44px tall, and takes a press over the whole track");
    await at(app, 834, 1194, { finger: true });
    await openPicker(app, chip);
    await pick(m.three);
    await app.until(`document.querySelectorAll('${MP} .u-mp-spd-o').length === 3`, 10_000);
    const hits = await app.run(`(() => {
      const g = document.querySelector('${MP} .u-mp-spd').getBoundingClientRect();
      return { h: g.height, segs: [...document.querySelectorAll('${MP} .u-mp-spd-o')].map((o) => {
        const b = o.getBoundingClientRect();
        const x = b.left + b.width / 2;
        const at = (y) => document.elementFromPoint(x, y)?.closest('.u-mp-spd-o') === o;
        return { w: b.width, h: b.height, top: at(g.top + 0.5), bottom: at(g.bottom - 0.5), mid: at(g.top + g.height / 2) };
      }) };
    })()`);
    assert.ok(hits.h >= 48, `the track grows 4px round its 44px choices: ${J(hits)}`);
    for (const s of hits.segs) assert.ok(s.w >= 44 && s.h >= 44 && s.top && s.bottom && s.mid, `a choice's own box and target: ${J(hits)}`);
    await closePicker(app);

    step("a phone (390): the 7- and 8-stop ladders fit; the chip keeps its bolts on a narrow line");
    await at(app, 390, 844, { finger: true });
    await openPicker(app, chip);
    for (const [name, n] of [[m.three, SEVEN.length], [m.eight, EIGHT.length]]) {
      await pick(name);
      await app.until(`document.querySelectorAll('${MP} .u-mp-stop').length === ${n}`, 10_000);
      await new Promise((r) => setTimeout(r, 400));
      assertStops(await app.run(stopsDrawn), n, `phone, ${n} stops`);
    }
    assert.ok((await app.run(`document.querySelector('${MP} .u-mp-spd-o').getBoundingClientRect().height`)) >= 44, "a phone's choice is 44px");
    await app.run(`${seg("Fast")}.click()`);
    await app.until(`!!${chip}?.querySelector('.u-mp-chip-s')`, 5_000);
    await app.run(`document.querySelector('${MP} [aria-label=Close]')?.click()`);
    await app.until(`!${isOpen}`, 5_000);
    const line = await app.run(`(() => { const r = ${chip}.parentElement; const s = ${chip}.querySelector('.u-mp-chip-s'); return { fit: r.dataset.pkFit ?? null, word: getComputedStyle(s.querySelector('span')).display, bolt: s.querySelector('svg').getBoundingClientRect().width, over: r.scrollWidth - r.clientWidth }; })()`);
    assert.ok(line.bolt > 0, `the bolt stays: ${J(line)}`);
    if (Number(line.fit) >= 1) assert.equal(line.word, "none", `a narrow line drops the word: ${J(line)}`);
    assert.ok(line.over <= 1, `the line fits: ${J(line)}`);

    step("a narrow phone (320x667): the three choices' words are whole (none cut), Ultra Fast too; two stay half and half");
    await at(app, 320, 667, { finger: true });
    await openPicker(app, chip);
    const words = `[...document.querySelectorAll('${MP} .u-mp-spd-o')].map((o) => { const s = o.querySelector('span'); return [s.textContent, s.scrollWidth, s.clientWidth, Math.round(o.getBoundingClientRect().width)]; })`;
    await pick(m.three);
    await app.until(`document.querySelectorAll('${MP} .u-mp-spd-o').length === 3`, 10_000);
    await new Promise((r) => setTimeout(r, 300));
    const three = await app.run(words);
    assert.deepEqual(three.map((w) => w[0]), ["Standard", "Fast", "Ultra Fast"]);
    for (const [word, sw, cw] of three) assert.ok(sw <= cw, `${word} cut: ${J(three)}`);
    await pick(m.two);
    await app.until(`document.querySelectorAll('${MP} .u-mp-spd-o').length === 2`, 10_000);
    const twoW = await app.run(words);
    for (const [word, sw, cw] of twoW) assert.ok(sw <= cw, `${word} cut: ${J(twoW)}`);
    assert.ok(Math.abs(twoW[0][3] - twoW[1][3]) <= 1, `two choices half and half: ${J(twoW)}`);
  } finally {
    router?.close();
    await app.close();
  }
});

/**
 * The composer's choice line as drawn: its model chip (whether its name gave way to its mark, its box, its speed's word
 * and each bolt that is drawn, whole inside the chip or not), its place chip, the @ button, and how far it runs over.
 */
const LINE = `(() => {
  const form = document.querySelector('.cmp > form.comp'), r = form.querySelector('.comp-bar > .comp-r'), c = r.querySelector(':scope > .u-mp-chip'), p = r.querySelector(':scope > .u-mp-place');
  const drawn = (e) => !!e && e.getClientRects().length > 0 && e.getBoundingClientRect().width > 0;
  const box = (e) => { if (!drawn(e)) return null; const b = e.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: Math.round(b.width * 10) / 10, h: Math.round(b.height * 10) / 10 }; };
  const [row, chip, place] = [r, c, p].map(box);
  // Two bolts are one <i> with two pictures in it: every picture under the speed, however deep.
  const bolts = [...c.querySelectorAll('.u-mp-chip-s svg')].map(box).filter(Boolean);
  const word = c.querySelector('.u-mp-chip-s > span');
  return {
    marked: r.dataset.pkMark !== undefined, fitted: r.dataset.pkFit !== undefined, name: drawn(c.querySelector('.u-mp-chip-n')), mark: drawn(c.querySelector('.u-mp-mk')),
    chip: [chip.w, chip.h], place: place && [place.w, place.h], arrow: drawn(p?.querySelector(':scope > .u-ic')), count: drawn(p?.querySelector('.u-mp-place-b')),
    bolts: bolts.length, whole: bolts.every((b) => b.w >= 14 && b.h >= 14 && b.l >= chip.l && b.r <= chip.r && b.t >= chip.t && b.b <= chip.b), word: word && getComputedStyle(word).display,
    at: drawn(form.querySelector('.comp-at')), run: form.classList.contains('comp-run'), spoken: r.classList.contains('has-vcd'), label: c.getAttribute('aria-label'),
    over: Math.max(r.scrollWidth - r.clientWidth, Math.ceil(chip.r - row.r), place ? Math.ceil(place.r - row.r) : 0),
  };
})()`;

test("a chip with no room for its model's name keeps its speed: a bolt Fast, two Ultra Fast, beside a place, a count of failovers and a lock; a spoken draft puts them away", { timeout: 600_000 }, async (t) => {
  // Room for the turn it runs, beside the demo's own.
  const app = await openAppWithRoom({ signal: t.signal });
  let router = null;
  let chain = null;
  try {
    const m = await stageModels(app.hub);
    router = m.router;
    chain = addChain(app.hub);
    const make = (speed) => {
      const a = cmd(app.hub, "thread.create", { project: null, title: `Said at ${speed}`, model: m.three, harness: "codex", effort: "high", ...(speed === "standard" ? {} : { speed }) });
      assert.ok(a.result?.output?.row?.id, J(a));
      return a.result.output.row.id;
    };
    const made = Object.fromEntries(["standard", "fast", "ultrafast"].map((speed) => [speed, make(speed)]));
    const target = (id, to) => {
      const a = cmd(app.hub, "thread.set_target", { thread: id, target: to });
      assert.ok(a.ok, J(a));
    };
    /** The app at a size, a finger's or a mouse's, on a thread with its row of controls out. */
    const open = async (width, height, finger, id) => {
      await at(app, width, height, { finger });
      await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector('.th > .cmp > form.comp .u-mp-chip')`, 20_000);
      await openComposer(app);
    };
    /** The line once `ok` holds of it and it has stopped moving; as it last stood when it never does. */
    const line = async (what, ok = "true") => {
      await app.until(`(() => { const l = ${LINE}; return ${ok}; })()`, 15_000).catch(async (e) => {
        throw new Error(`${what}: not ${ok}: ${J(await app.run(LINE))}`, { cause: e });
      });
      let was = "";
      for (let i = 0; i < 40; i++) {
        const now = J(await app.run(LINE));
        if (now === was) break;
        was = now;
        await new Promise((r) => setTimeout(r, 150));
      }
      const l = JSON.parse(was);
      step(`${what}: ${J({ chip: l.chip, place: l.place, bolts: l.bolts, marked: l.marked, at: l.at, over: l.over })}`);
      return l;
    };
    const SPEEDS = [["fast", 1, ", Fast"], ["ultrafast", 2, ", Ultra Fast"]];
    /** Collapsed to its mark and `n` bolts, `width` wide and `height` tall, nothing past the row's end. */
    const holds = (l, what, n, said, width, height) => {
      assert.ok(l.marked && l.mark && !l.name, `${what}: its mark stands for its name: ${J(l)}`);
      assert.deepEqual([l.bolts, l.whole, l.word], [n, true, "none"], `${what}: ${n} whole, never the word: ${J(l)}`);
      assert.deepEqual(l.chip, [width, height], `${what}: its box`);
      assert.ok(l.over <= 0, `${what}: nothing runs past the row: ${J(l)}`);
      assert.ok(l.label.endsWith(said), `${what}: its name says it too: ${l.label}`);
    };

    step("a phone at 320, 360 and 390: beside a plain place, and one with a count of failovers, whose arrow goes");
    for (const [place, to] of [["plain", null], ["count", "sandbox:auto"]]) {
      for (const id of Object.values(made)) target(id, to);
      for (const width of [320, 360, 390]) {
        for (const [speed, n, said] of SPEEDS) {
          const what = `${width} ${place} ${speed}`;
          await open(width, 844, true, made[speed]);
          const l = await line(what, `l.marked && l.count === ${place === "count"}`);
          holds(l, what, n, said, n === 1 ? 58 : 66, 44);
          assert.equal(l.place[1], 44, `${what}: the place is a finger's too`);
          assert.equal(l.arrow, false, `${what}: no arrow`);
          assert.equal(l.at, width >= 360, `${what}: @ steps out on a pane under 360 alone`);
        }
      }
      await open(320, 844, true, made.standard);
      const l = await line(`320 ${place} standard`, `l.marked && l.count === ${place === "count"}`);
      assert.deepEqual([l.chip, l.bolts, l.word], [[44, 44], 0, null], `Standard is its mark alone: ${J(l)}`);
      assert.ok(l.over <= 0, `Standard, ${place}: ${J(l)}`);
      assert.deepEqual([l.at, l.arrow], place === "count" ? [false, true] : [true, false], `Standard, ${place}: @ goes for a count alone, whose arrow stays: ${J(l)}`);
    }

    step("a mouse in a narrow window: the same, 32 tall");
    for (const [speed, n, said] of SPEEDS) {
      await open(620, 900, false, made[speed]);
      holds(await line(`620 mouse count ${speed}`, "l.marked && l.count"), `620 mouse ${speed}`, n, said, n === 1 ? 48 : 56, 32);
    }
    await open(620, 900, false, made.standard);
    assert.deepEqual((await line("620 mouse count standard", "l.marked && l.count")).chip, [40, 32], "Standard, a mouse");

    step("a phone beside a locked place (an Isolated VM's thread): the bolts before the last letters of its machine's name");
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    for (let i = 0; i < 300 && rows(app.hub, "node").find((n) => n.id === studio.id)?.microvm?.available !== true; i++) await new Promise((r) => setTimeout(r, 100));
    for (const [speed] of SPEEDS) target(made[speed], `vm:${studio.id}`);
    for (const width of [320, 360, 390]) {
      for (const [speed, n, said] of SPEEDS) {
        await open(width, 844, true, made[speed]);
        await app.until(`!!document.querySelector('.cmp .u-mp-place[data-locked=vm]')`, 15_000);
        const l = await line(`${width} locked ${speed}`);
        // A row with a lock in it is stepped only once itm_01MAVE81A4AVMD8XB48DD1YZV1 is in: held to the same from then on.
        if (!l.fitted) step(`${width} locked ${speed}: this build never fits a locked row, so there is nothing to hold it to`);
        else holds(l, `${width} locked ${speed}`, n, said, n === 1 ? 58 : 66, 44);
      }
    }

    step("a spoken draft: the bolts step aside at 320, and at 390 only while a turn runs; back once it is cleared");
    // Kept on the device as dictation leaves it, then read as the page loads: a new hash alone reads nothing again.
    const speak = async (id) => {
      await app.run(`(window.__stale = true, localStorage.setItem(${J(`pill:draft:${id}`)}, 'Read the ledger back to me'), localStorage.setItem(${J(`pill:dictated:${id}`)}, '1'), true)`);
      await app.send("Page.reload", {});
      await app.until(`!window.__stale && typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')`, 30_000);
    };
    const clear = `(() => { const e = document.querySelector('.cmp #msg'); e.focus(); e.value = ''; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
    target(made.ultrafast, null);
    await speak(made.ultrafast);
    await open(320, 844, true, made.ultrafast);
    let l = await line("320 spoken", "l.spoken && l.marked");
    assert.deepEqual([l.bolts, l.chip], [0, [44, 44]], `320: the mark alone: ${J(l)}`);
    await app.run(clear);
    l = await line("320 cleared", "!l.spoken && l.bolts > 0");
    assert.equal(l.bolts, 2, J(l));
    // A thread of its own: a draft thrown away does not come back under its thread, the same words least of all (`drafts.ts`).
    const other = make("ultrafast");
    await speak(other);
    await open(390, 844, true, other);
    l = await line("390 spoken", "l.spoken && l.marked");
    assert.deepEqual([l.bolts, l.whole], [2, true], `390 at rest: they stay: ${J(l)}`);
    // demo/seed.mjs: a turn of live work held open for some twenty seconds.
    const sent = cmd(app.hub, "thread.send", { thread: other, text: "show me live work" });
    assert.ok(sent.ok, J(sent));
    l = await line("390 spoken, a turn runs", "l.run && l.spoken && l.marked");
    assert.deepEqual([l.bolts, l.chip], [0, [44, 44]], `390, a turn runs: the mark alone: ${J(l)}`);
    await app.run(clear);
    l = await line("390 cleared, a turn runs", "!l.spoken && l.bolts > 0");
    assert.equal(l.bolts, 2, J(l));
  } finally {
    router?.close();
    chain?.done();
    await app.close();
  }
});

test("a default saved above what its model is offered now: the speed it runs at is lit, and one press sets another", async (t) => {
  const app = await openApp({ signal: t.signal });
  let router = null;
  try {
    const m = await stageModels(app.hub);
    router = m.router;
    const set = cmd(app.hub, "workspace.set_default_model", { model: m.three, harness: "codex", speed: "ultrafast" });
    assert.ok(set.ok !== false, J(set));
    assert.equal(rows(app.hub, "workspace")[0]?.default_model?.speed, "ultrafast");
    await routeSpeeds(app.hub, router, m.three, ["standard", "fast"]);
    await at(app, 1440, 900);
    await openPicker(app, chip);
    await app.until(`document.querySelectorAll('${MP} .u-mp-spd-o').length === 2`, 10_000);
    assert.deepEqual(await app.run(segs), [["Standard", "false", 0], ["Fast", "true", 1]], "Fast lit: what its turn runs at");
    assert.deepEqual(await app.run(chipSpeed()), ["Fast", 1]);
    await app.run(`${seg("Standard")}.click()`);
    await app.until(`${seg("Standard")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    assert.equal(await app.run(chipSpeed()), null);
    await app.run(`${seg("Fast")}.click()`);
    await new Promise((r) => setTimeout(r, 300));
    assert.deepEqual(await app.run(segs), [["Standard", "false", 0], ["Fast", "true", 1]], "one press, and it stays");
    assert.deepEqual(await app.run(chipSpeed()), ["Fast", 1]);
    await closePicker(app);

    step("Ultra Fast on Claude Code, which sends none, is refused as it is saved");
    const refused = cmd(app.hub, "workspace.set_default_model", { model: m.two, harness: "claude-code", speed: "ultrafast" });
    assert.match(J(refused), /runs no speed `ultrafast`/);
    assert.equal(rows(app.hub, "workspace")[0]?.default_model?.model, m.three);
  } finally {
    router?.close();
    await app.close();
  }
});

test("Ultra Fast saved with no harness, on a model Claude Code runs: Fast takes the first press, and Standard clears what is saved", async (t) => {
  const app = await openApp({ signal: t.signal });
  let router = null;
  try {
    const m = await stageModels(app.hub);
    router = m.router;
    const set = cmd(app.hub, "workspace.set_default_model", { model: m.two, speed: "ultrafast" });
    assert.ok(set.ok !== false, J(set));
    const kept = rows(app.hub, "workspace")[0]?.default_model;
    assert.deepEqual([kept?.model, kept?.harness ?? null, kept?.speed], [m.two, null, "ultrafast"]);
    await at(app, 1440, 900);
    await openPicker(app, chip);
    await app.until(`document.querySelectorAll('${MP} .u-mp-spd-o').length === 2`, 10_000);
    assert.deepEqual(await app.run(segs), [["Standard", "true", 0], ["Fast", "false", 1]], "Standard lit: what its turn runs at");
    await app.run(`${seg("Fast")}.click()`);
    await new Promise((r) => setTimeout(r, 300));
    assert.deepEqual(await app.run(segs), [["Standard", "false", 0], ["Fast", "true", 1]], "one press, and it stays");
    assert.deepEqual(await app.run(chipSpeed()), ["Fast", 1]);
    await closePicker(app);

    step("a role saved the same way: Standard, lit already, clears the speed on the hub");
    const project = rows(app.hub, "project").find((p) => p.state !== "archived")?.id;
    assert.ok(project, "a project in the demo");
    const roles = () => rows(app.hub, "role").filter((r) => r.scope?.project === project);
    const all = roles().map((r) => r.id);
    for (const role of all) {
      const saved = cmd(app.hub, "role.update", { role, model: m.two, speed: "ultrafast", clear: ["harness", "effort"] });
      assert.ok(saved.ok !== false, J(saved));
    }
    assert.ok(roles().every((r) => r.speed === "ultrafast" && !r.harness), J(roles().map((r) => [r.name, r.harness, r.speed])));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "roles" } })`);
    const roleChip = `document.querySelector('.rlc .u-mp-chip')`;
    await app.until(`!!${roleChip}`, 20_000);
    await openPicker(app, roleChip);
    await app.until(`${seg("Standard")}?.getAttribute('aria-checked') === 'true'`, 10_000);
    await app.run(`${seg("Standard")}.click()`);
    const cleared = () => roles().filter((r) => !r.speed).length;
    for (let i = 0; i < 50 && !cleared(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(cleared(), 1, `the pressed role's speed is cleared, no other's: ${J(roles().map((r) => [r.name, r.harness, r.speed]))}`);
    await closePicker(app);
  } finally {
    router?.close();
    await app.close();
  }
});

test("no speed where the hub takes none (Naming threads, Memory, Dictation); a new project's roles never start at the default's speed", async (t) => {
  const app = await openApp({ signal: t.signal });
  let router = null;
  try {
    const m = await stageModels(app.hub);
    router = m.router;
    await at(app, 1440, 900);

    step("Naming threads (its model and its fallbacks), the Memory model and Dictation's cleanup: no control, no speed said");
    // Built-in jobs run at the standard speed (the hub refuses another): each such picker offers a speed-capable model
    // where it may (Naming's and Memory's: harnesses that run bare; Dictation's: models an account serves), and that
    // model shows no control. Naming threads must offer one (Claude Code runs bare): the review's P1.
    const memRow = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Memory model')`;
    const naming = `document.querySelector('.us-page .u-set-models')`;
    const screens = [
      ["Naming threads", () => app.run(`(location.hash = '#/settings/models/naming', true)`), `${naming}?.querySelector('.u-mp-chip:not([aria-label="Add fallback"])')`],
      ["Naming fallback", () => app.run(`(location.hash = '#/settings/models/naming', true)`), `${naming}?.querySelector('.u-mp-chip[aria-label="Add fallback"]')`],
      ["Memory", () => app.run(`__pill.openSystem("Memory", null, true)`), `${memRow}?.querySelector('.u-mp-chip')`],
      ["Dictation", () => app.run(`__pill.openSystem("Dictation", null, true)`), `[...(document.querySelector('.us-page .u-set-voice')?.querySelectorAll('section') ?? [])].find((s) => s.querySelector('h2')?.textContent === 'Cleanup')?.querySelector('.u-mp-chip')`],
    ];
    const checked = [];
    for (const [screen, go, trigger] of screens) {
      await go();
      await app.until(`!!${trigger}`, 20_000);
      await openPicker(app, trigger);
      let done = null;
      for (const name of [m.two, m.three, m.eight]) {
        await search(app, name);
        await new Promise((r) => setTimeout(r, 200));
        if (!(await app.run(`!!${rowOf(name, HARNESS[name])}`))) continue;
        await app.run(`${rowOf(name, HARNESS[name])}.querySelector('.u-mp-pick').click()`);
        await app.until(`!${isOpen} || !!document.querySelector('${MP} .u-mp-sl')`, 10_000);
        assert.equal(await app.run(`!!${SPD}`), false, `${screen}: no speed control`);
        done = name;
        break;
      }
      if (await app.run(isOpen)) await closePicker(app);
      if (done) {
        if (screen !== "Naming fallback") assert.equal(await app.run(chipSpeed(trigger)), null, `${screen}: nothing on the chip`);
        checked.push(`${screen}: ${done}`);
      } else step(`${screen} offers none of the speed-capable models`);
    }
    assert.ok(checked.some((c) => c.startsWith("Naming threads:")), `Naming threads offered a speed-capable model: ${J(checked)}`);
    const titles = rows(app.hub, "role").find((r) => r.built_in === "titles");
    assert.ok(!titles?.speed && !(titles?.fallbacks ?? []).some((f) => f.speed), `the Naming role keeps no speed: ${J(titles)}`);
    step(`checked ${J(checked)}`);

    step("the default model at Fast: a new project's Hive and Workhorse start on it at Standard");
    const set = cmd(app.hub, "workspace.set_default_model", { model: m.two, speed: "fast" });
    assert.ok(set.ok !== false, J(set));
    const dm = () => rows(app.hub, "workspace")[0]?.default_model;
    assert.equal(dm()?.speed, "fast", J(dm()));
    await app.run(`window.__pillNewProject?.open(); true`);
    await app.until(`${TEAM} && document.querySelectorAll('.np-role .u-mp-chip').length >= 2`, 20_000);
    const plinths = await app.run(`[...document.querySelectorAll('.np-role .u-mp-chip')].map((c) => [c.querySelector('.u-mp-chip-n')?.textContent, !!c.querySelector('.u-mp-chip-s'), c.getAttribute('aria-label')])`);
    // The default model's name in words, as its row in the first role's picker says it.
    await openPicker(app, `document.querySelector('.np-role .u-mp-chip')`);
    await search(app, m.two);
    await app.until(`!!${rowOf(m.two, HARNESS[m.two])}`, 10_000);
    const said = await app.run(rowWords(m.two, HARNESS[m.two]));
    assert.ok(plinths.every(([name, fast, label]) => name === said && !fast && !/Fast/.test(label)), J({ said, plinths }));
  } finally {
    router?.close();
    await app.close();
  }
});
