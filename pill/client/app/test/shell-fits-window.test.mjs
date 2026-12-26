// The shell fits the window, however many projects the rail holds: the grid's rows never outgrow `.app.r27`, so the
// pane spanning them (Home, a new discussion, a thread) is no taller than the window, and its composer (the words, the
// model and Send) and the sidebar's foot stay on screen. 9c's scoped `grid-template-rows:auto 1fr auto` used to win
// over app.css's `minmax(0,1fr)`: the middle row's floor was the rail's height, and with enough projects the composer
// drew under the window's edge, clipped where no scroll could reach it (1440×900 lost the whole composer).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { resolve, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { PHONE_MAX, openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
// Enough that the rail's buttons (36px, 4 apart) are far taller than the middle row at 1440×900 (about 770px).
const PROJECTS = 26;
const SIZES = [
  [1440, 900],
  [1469, 937],
  [1280, 720],
  [834, 1194],
  [390, 844],
];

/** What overflows the window: the grid's rows past its box, the pane past the grid, a composer part or the foot past the window. */
const measure = `(() => {
  const app = document.querySelector('.app.r27');
  const pane = document.querySelector('.app.r27>.th');
  if (!app || !pane) return { missing: !app ? 'app' : 'pane' };
  // A phone's Home is its sidebar (the pane folded away): nothing of the pane to measure.
  if (getComputedStyle(pane).display === 'none') return { bad: [], folded: true };
  const cs = getComputedStyle(app);
  const inner = app.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom);
  const rows = cs.gridTemplateRows.split(' ').reduce((s, v) => s + (parseFloat(v) || 0), 0) + (parseFloat(cs.rowGap) || 0) * Math.max(0, cs.gridTemplateRows.split(' ').length - 1);
  const a = app.getBoundingClientRect(), p = pane.getBoundingClientRect();
  const H = window.innerHeight;
  const bad = [];
  if (rows > inner + 1) bad.push('rows ' + cs.gridTemplateRows + ' outgrow the grid (' + inner + ')');
  if (p.height > a.height + 0.5 || p.bottom > a.bottom + 0.5) bad.push('pane ' + Math.round(p.top) + '..' + Math.round(p.bottom) + ' past the grid ' + Math.round(a.top) + '..' + Math.round(a.bottom));
  for (const sel of ['.cmp', '.comp', '.rte', '.comp-r']) {
    const el = pane.querySelector(sel);
    if (!el) { bad.push(sel + ' missing'); continue; }
    const r = el.getBoundingClientRect();
    // A phone's thread nobody writes in rests as one line: its chips come with the focus.
    if (sel === '.comp-r' && pane.querySelector('form.comp-rest')) { if (r.height > 0) bad.push(sel + ' drawn at rest'); continue; }
    if (r.height === 0) { bad.push(sel + ' not drawn'); continue; }
    if (r.top < -0.5 || r.bottom > H + 0.5) bad.push(sel + ' ' + Math.round(r.top) + '..' + Math.round(r.bottom) + ' past the window (' + H + ')');
  }
  const foot = app.querySelector(':scope>.sft');
  if (foot && getComputedStyle(foot).display !== 'none') {
    const f = foot.getBoundingClientRect();
    if (f.height > 0 && f.bottom > H + 0.5) bad.push('.sft ' + Math.round(f.top) + '..' + Math.round(f.bottom) + ' past the window (' + H + ')');
  }
  return { bad, rail: document.querySelectorAll('.rail button[data-project]').length };
})()`;

test("the shell fits the window with a full rail: Home, a new discussion and a thread keep their composer on screen", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    step(`${PROJECTS} projects in the rail`);
    for (let i = 0; i < PROJECTS; i++) assert.ok(madeId(cmd(app.hub, "project.create", { name: `Rail ${String(i + 1).padStart(2, "0")}` })), "a project made");
    await app.until(`document.querySelectorAll('.rail button[data-project]').length >= ${PROJECTS}`, 20_000);
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    // A phone's Home is its sidebar, with no composer of its own (`.phn`): its new discussion and threads are measured.
    const surfaces = [
      ["Home", `__pill.go({ project: null, screen: { kind: "none" } })`, `!!document.querySelector('.app.r27>.th.home-th .comp-r')`],
      ["a new Home discussion", `__pill.go({ project: null, screen: { kind: "new" } })`, `document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('.app.r27>.th .comp-r')`],
      ["a thread", `__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`, `!!document.querySelector('#th-title') && !!document.querySelector('.app.r27>.th .comp-r')`],
    ];
    const failed = [];
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.querySelector('.scr')?.dataset.mode === ${J(mode)} && document.querySelectorAll('.rail button[data-project]').length >= ${PROJECTS}`, 30_000);
      for (const [width, height] of SIZES) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= PHONE_MAX });
        for (const [name, go, ready] of surfaces) {
          if (name === "Home" && width <= PHONE_MAX) continue;
          step(`${mode} ${width}×${height}: ${name}`);
          await app.run(go);
          await app.until(ready, 15_000);
          // `--app-h` follows the visual viewport (shell/viewport.ts) a frame after a resize.
          await app.until(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(Math.abs(document.querySelector('.app.r27').getBoundingClientRect().height - innerHeight) < 1))))`, 5_000);
          const got = await app.run(measure);
          assert.ok(!got.missing, `${mode} ${width}×${height} ${name}: no ${got.missing}`);
          for (const b of got.bad) failed.push(`${mode} ${width}×${height} ${name}: ${b}`);
          if (got.bad.length) console.log(`outgrew: ${J(got.bad)}`);
        }
      }
    }
    assert.deepEqual(failed, [], "the shell outgrew the window");
  } finally {
    await app.close();
  }
});

// The rail itself, however many projects: on a desktop or a tablet it scrolls in its own row, its buttons at full size
// (36px, 44px under a finger), above the foot, New project reachable at its end; Home's and Files' tip opens beside the
// button in the top layer, never clipped by the rail's scroll, and goes on scrolling and Escape. A phone's rail is the
// row it was, sideways, with no tip. `RAIL_AUDIT_DIR` keeps the screens the visual audit reads.
const SHOTS = process.env.RAIL_AUDIT_DIR || "";
const RAIL_SIZES = [
  [1440, 900, false],
  [1280, 720, false],
  [834, 1194, true],
];

/** The rail, its buttons and the foot, as drawn. */
const railBox = `(() => {
  const rail = document.querySelector('.app.r27>.rail');
  const sft = document.querySelector('.app.r27>.sft');
  // A phone has no foot: its member and health are the dock's More (App.tsx), so sftTop is null there.
  if (!rail) return { missing: 'rail' };
  const r = rail.getBoundingClientRect(), f = sft?.getBoundingClientRect();
  const cs = getComputedStyle(rail);
  return {
    top: r.top, bottom: r.bottom, left: r.left, right: r.right,
    sftTop: f ? f.top : null,
    scrollHeight: rail.scrollHeight, clientHeight: rail.clientHeight, scrollWidth: rail.scrollWidth, clientWidth: rail.clientWidth,
    direction: cs.flexDirection, overflowY: cs.overflowY,
    // layout-lint's mark for a box that scrolls sideways on purpose: null when the rail has none.
    scrollX: rail.getAttribute('data-scroll-x'),
    // The buttons drawn: a phone leaves Files off its rail (files-explorer.css).
    buttons: [...rail.querySelectorAll(':scope>button')].filter((b) => getComputedStyle(b).display !== 'none').map((b) => { const x = b.getBoundingClientRect(); return { w: x.width, h: x.height, shrink: getComputedStyle(b).flexShrink }; }),
    after: [...rail.querySelectorAll('.hmi')].map((b) => getComputedStyle(b, '::after').content),
  };
})()`;

/** The tip: open in the top layer, its words, and where it is against the rail and the window. */
const tipBox = `(() => {
  const t = document.querySelector('.rail-tip');
  const rail = document.querySelector('.app.r27>.rail');
  if (!t || !rail) return { missing: true };
  const open = t.matches(':popover-open');
  const r = t.getBoundingClientRect(), b = rail.getBoundingClientRect();
  return { open, text: t.textContent, left: r.left, right: r.right, top: r.top, bottom: r.bottom, w: r.width, h: r.height, railRight: b.right, W: innerWidth, H: innerHeight, display: getComputedStyle(t).display };
})()`;

const closed = `!document.querySelector('.rail-tip').matches(':popover-open')`;
const homeTip = `(() => { const t = document.querySelector('.rail-tip'); return t?.matches(':popover-open') && t.textContent === "Home"; })()`;
const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
const center = (sel) => `(() => { const r = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, right: r.right }; })()`;

/** A finger alone (an iPad, a phone): touch emulation and the coarse pointer's media. */
async function finger(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

async function mouseTo(app, x, y) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none", pointerType: "mouse" });
}

async function key(app, k, code, keyCode, modifiers = 0) {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: keyCode, modifiers });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: keyCode, modifiers });
}

/** Keyboard focus on Home: from Files, Shift+Tab, so the focus is the keyboard's (`:focus-visible`). */
async function keyToHome(app) {
  await app.run(`document.querySelector('.rail .hmi.fxr').focus(), true`);
  await key(app, "Tab", "Tab", 9, 8);
  await app.until(`document.activeElement === document.querySelector('.rail .hmi:not(.fxr)') && document.activeElement.matches(':focus-visible')`, 5_000);
}

test("the rail scrolls in its row with buttons at full size, New project reachable, and Home's tip unclipped beside it", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    if (SHOTS) mkdirSync(SHOTS, { recursive: true });
    step(`${PROJECTS} projects in the rail`);
    for (let i = 0; i < PROJECTS; i++) assert.ok(madeId(cmd(app.hub, "project.create", { name: `Rail ${String(i + 1).padStart(2, "0")}` })), "a project made");
    await app.until(`document.querySelectorAll('.rail button[data-project]').length >= ${PROJECTS}`, 20_000);
    const failed = [];
    const check = (ok, what) => {
      if (!ok) failed.push(what);
    };
    // Every pass with the mouse first: this Chrome forgets the mouse's hover once touch emulation is turned off again
    // (`any-hover: none` from then on, which media emulation does not undo), so the finger is turned on once, last.
    const passes = [];
    for (const coarse of [false, true]) for (const mode of ["ink", "paper"]) passes.push({ coarse, mode, sizes: RAIL_SIZES.filter((s) => s[2] === coarse) });
    for (const { coarse: fingered, mode, sizes } of passes) {
      const theme = mode === "ink" ? "dark" : "light";
      if (fingered) await finger(app);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.querySelector('.scr')?.dataset.mode === ${J(mode)} && document.querySelectorAll('.rail button[data-project]').length >= ${PROJECTS} && !!document.querySelector('.rail button.npr')`, 30_000);
      if (!fingered) assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), true, "a mouse that hovers");
      else assert.equal(await app.run(`matchMedia('(any-hover: none)').matches`), true, "a finger alone: nothing hovers");
      for (const [width, height, coarse] of sizes) {
        const at = `${mode} ${width}×${height}${coarse ? " coarse" : ""}`;
        step(at);
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        await app.until(`!!document.querySelector('.app.r27>.th.home-th .comp-r') && matchMedia('(pointer: coarse)').matches === ${coarse}`, 15_000);
        await app.until(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(Math.abs(document.querySelector('.app.r27').getBoundingClientRect().height - innerHeight) < 1))))`, 5_000);
        await app.run(`document.querySelector('.app.r27>.rail').scrollTop = 0, true`);
        await app.run(frames);

        const box = await app.run(railBox);
        assert.ok(!box.missing, `${at}: no ${box.missing}`);
        assert.ok(box.sftTop !== null, `${at}: no sidebar foot (.sft)`);
        const size = coarse ? 44 : 36;
        check(box.direction === "column" && box.overflowY === "auto", `${at}: the rail is a scrolling column: ${J({ d: box.direction, o: box.overflowY })}`);
        check(box.bottom <= box.sftTop + 0.5, `${at}: the rail ${Math.round(box.top)}..${Math.round(box.bottom)} runs into the foot at ${Math.round(box.sftTop)}`);
        check(box.scrollHeight > box.clientHeight, `${at}: the rail does not scroll (${box.scrollHeight} in ${box.clientHeight})`);
        // Vertical rail only: leave data-scroll-x off, and verify no sideways overflow or button shrink directly here
        // (desktop/tablet rail is overflow-x:hidden, which layout-lint does not inspect).
        check(box.scrollX === null, `${at}: the vertical rail says it scrolls sideways (data-scroll-x=${J(box.scrollX)})`);
        check(box.scrollWidth <= box.clientWidth, `${at}: the rail overflows sideways (${box.scrollWidth} in ${box.clientWidth})`);
        const shrunk = box.buttons.filter((b) => b.shrink !== "0");
        check(shrunk.length === 0, `${at}: ${shrunk.length} rail buttons can shrink: ${J(shrunk.slice(0, 3))}`);
        const squashed = box.buttons.filter((b) => Math.abs(b.h - size) > 0.5 || Math.abs(b.w - size) > 0.5);
        check(box.buttons.length >= PROJECTS + 3 && squashed.length === 0, `${at}: ${squashed.length} of ${box.buttons.length} buttons not ${size}px: ${J(squashed.slice(0, 3))}`);
        check(box.after.every((c) => c === "none"), `${at}: a tip drawn on the button (::after ${J(box.after)})`);

        step(`${at}: hover`);
        for (const [sel, words] of [[".rail .hmi:not(.fxr)", "Home"], [".rail .hmi.fxr", "Files"]]) {
          const c = await app.run(center(sel));
          await mouseTo(app, c.x, c.y);
          if (coarse) {
            await app.run(frames);
            const t = await app.run(tipBox);
            check(!t.open, `${at}: ${words}'s tip opened under a finger`);
            continue;
          }
          const open = await app.until(`(() => { const t = document.querySelector('.rail-tip'); return t?.matches(':popover-open') && t.textContent === ${J(words)}; })()`, 3_000).then(() => true, () => false);
          const t = await app.run(tipBox);
          check(open, `${at}: hovering ${words} opened no tip: ${J(t)}`);
          if (!open) continue;
          // Where board 9c drew it: 8px past the button's right edge, which is past the rail's own (its last 8px, 4 under a
          // finger, are the button's margin), so nothing of it is in the rail's scroll.
          check(Math.abs(t.left - Math.round(c.right + 8)) <= 0.5 && t.left >= t.railRight - 0.5, `${at}: ${words}'s tip at ${t.left}, not 8px past the button (${c.right}) outside the rail (${t.railRight})`);
          check(t.w > 20 && t.h > 20 && t.left >= 0 && t.top >= 0 && t.right <= t.W && t.bottom <= t.H, `${at}: ${words}'s tip not whole in the window: ${J(t)}`);
          check(Math.abs((t.top + t.bottom) / 2 - c.y) <= 1, `${at}: ${words}'s tip not level with it: ${J({ t: (t.top + t.bottom) / 2, c: c.y })}`);
          if (words === "Home" && width >= 1280 && SHOTS) await app.shot(join(SHOTS, `desktop-${width}-${theme}-tip.png`));
        }
        // The pointer off Files, over the pane (and parked there for the rest): its tip goes with it.
        await mouseTo(app, width - 40, Math.round(height / 2));
        if (!coarse) {
          const left = await app.until(closed, 3_000).then(() => true, () => false);
          check(left, `${at}: Files's tip stayed as the pointer left it`);
        }
        await app.run(frames);

        // Opened by the keyboard, with no pointer on the rail: only the rail's scroll can take it down.
        step(`${at}: keyboard focus, then the rail scrolls`);
        await keyToHome(app);
        const kb = await app.until(homeTip, 3_000).then(() => true, () => false);
        check(kb, `${at}: keyboard focus on Home opened no tip: ${J(await app.run(tipBox))}`);
        await app.run(`document.querySelector('.app.r27>.rail').scrollTop = 48, true`);
        const gone = await app.until(closed, 3_000).then(() => true, () => false);
        check(gone, `${at}: the tip stayed as the rail scrolled`);
        check(await app.run(`document.activeElement === document.querySelector('.rail .hmi:not(.fxr)')`), `${at}: the scroll took the focus off Home`);
        await app.run(`document.querySelector('.app.r27>.rail').scrollTop = 0, document.activeElement?.blur(), true`);
        await app.run(frames);

        step(`${at}: keyboard focus, then Escape`);
        await keyToHome(app);
        const kb2 = await app.until(homeTip, 3_000).then(() => true, () => false);
        check(kb2, `${at}: keyboard focus on Home opened no tip again: ${J(await app.run(tipBox))}`);
        await key(app, "Escape", "Escape", 27);
        const esc = await app.until(closed, 3_000).then(() => true, () => false);
        check(esc, `${at}: Escape left the tip open`);
        check(await app.run(`document.activeElement === document.querySelector('.rail .hmi:not(.fxr)')`), `${at}: Escape took the focus off Home`);
        await app.run(`document.activeElement?.blur(), true`);
        if (coarse && SHOTS) await app.shot(join(SHOTS, `tablet-834-coarse-${theme}.png`));

        step(`${at}: scrolled to its end, New project`);
        await app.run(`(() => { const r = document.querySelector('.app.r27>.rail'); r.scrollTop = r.scrollHeight; return true; })()`);
        await app.run(frames);
        const end = await app.run(`(() => {
          const rail = document.querySelector('.app.r27>.rail'), npr = rail.querySelector('button.npr'), sft = document.querySelector('.app.r27>.sft');
          const r = rail.getBoundingClientRect(), n = npr.getBoundingClientRect(), f = sft.getBoundingClientRect();
          const hit = document.elementFromPoint(n.left + n.width / 2, n.top + n.height / 2);
          return { top: n.top, bottom: n.bottom, h: n.height, railTop: r.top, railBottom: r.bottom, sftTop: f.top, hit: hit?.closest('button') === npr, at: rail.scrollTop, max: rail.scrollHeight - rail.clientHeight };
        })()`);
        check(end.hit, `${at}: New project is not what a press at its middle reaches: ${J(end)}`);
        check(end.top >= end.railTop - 0.5 && end.bottom <= end.railBottom + 0.5 && end.bottom <= end.sftTop + 0.5, `${at}: New project cut off or over the foot: ${J(end)}`);
        check(Math.abs(end.h - size) <= 0.5, `${at}: New project ${end.h}px, not ${size}px`);
        if (!coarse && width === 1440 && SHOTS) await app.shot(join(SHOTS, `desktop-1440-${theme}-bottom.png`));
        await app.run(`document.querySelector('.app.r27>.rail').scrollTop = 0, true`);
      }

      if (!fingered) continue;
      step(`${mode} 390×844: the phone's rail`);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.until(`!!document.querySelector('.app.r27.phn.side>.rail button[data-project]')`, 15_000);
      await app.run(frames);
      const ph = await app.run(railBox);
      assert.ok(!ph.missing, `${mode} 390×844: no ${ph.missing}`);
      check(ph.sftTop === null, `${mode} 390×844: a sidebar foot on the phone (its member and health are More's)`);
      check(ph.direction === "row", `${mode} 390×844: the rail is not a row (${ph.direction})`);
      check(ph.scrollWidth > ph.clientWidth, `${mode} 390×844: the rail does not scroll sideways (${ph.scrollWidth} in ${ph.clientWidth})`);
      check(ph.scrollHeight <= ph.clientHeight + 1, `${mode} 390×844: the rail scrolls down (${ph.scrollHeight} in ${ph.clientHeight})`);
      // Sideways on purpose, and said so for layout-lint (data-scroll-x); its buttons never shrink to fit the row.
      check(ph.scrollX === "", `${mode} 390×844: the phone's rail has no data-scroll-x (${J(ph.scrollX)})`);
      const squeezed = ph.buttons.filter((b) => b.shrink !== "0");
      check(squeezed.length === 0, `${mode} 390×844: ${squeezed.length} rail buttons can shrink: ${J(squeezed.slice(0, 3))}`);
      const off = ph.buttons.filter((b) => Math.abs(b.h - 44) > 0.5 || Math.abs(b.w - 44) > 0.5);
      check(off.length === 0, `${mode} 390×844: ${off.length} buttons not 44×44: ${J(off.slice(0, 3))}`);
      const c = await app.run(center(".rail .hmi:not(.fxr)"));
      await mouseTo(app, c.x, c.y);
      // Keyboard focus on Home for real: a phone leaves Files off its rail, so from the first project, back one.
      await app.run(`document.querySelector('.rail button[data-project]').focus(), true`);
      await key(app, "Tab", "Tab", 9, 8);
      const home = await app.until(`document.activeElement === document.querySelector('.rail .hmi:not(.fxr)') && document.activeElement.matches(':focus-visible')`, 5_000).then(() => true, () => false);
      check(home, `${mode} 390×844: Shift+Tab did not bring the keyboard's focus to Home`);
      await app.run(frames);
      const pt = await app.run(tipBox);
      check(!pt.open && pt.display === "none", `${mode} 390×844: the tip opened on a phone: ${J(pt)}`);
      await app.run(`document.activeElement?.blur(), true`);
      if (SHOTS) await app.shot(join(SHOTS, `phone-390-coarse-${theme}.png`));
    }
    assert.deepEqual(failed, [], "the rail");
  } finally {
    await app.close();
  }
});
