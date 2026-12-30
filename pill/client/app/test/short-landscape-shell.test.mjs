// A short landscape window (844×390: a phone on its side, a Stage Manager window), under a finger and under a mouse,
// in Ink and Paper: Home, a new discussion and a thread keep their header, composer (the words, the model and Send) and
// the sidebar's foot inside the window, and a thread keeps room to read its turns (80px): at rest, scrolled back with
// the desk's band up, with the update offer over the foot, and with a long draft in the composer. The draft was the
// one that broke: the words took their whole 240px, pushed the composer 37px under the window's edge, where nothing
// scrolls to it, and left the turns 30px. Where the window has room (1440×900, 834×1194, 390×844) the words keep their
// 240px and nothing moves. A phone with the keyboard up (`--app-h` shortened) gives the words less, so Send stays above
// the keyboard. The thread's Terminal keeps its own height beside a long thread: only the words are capped, the turns'
// share of the column is left as it was. The rail is not measured here (its own scroll is shell-fits-window's).
// Under a finger that short window is a phone on its side, drawn in the phone's frame (`phone()`, route.ts): its Home
// is the phone's root list at the window's width over the dock, with no sidebar foot and no desk Home composer.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

// A thread's own terminal is there only where the hub has no Terminal of its own (`terminal/offered.ts`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-terminal" });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// The turns' least room in a short window: a few lines to read between the header and the composer.
const MSGS_MIN = 80;
// The words' tallest where the window has room for them (inline-composer.css).
const RTE_MAX = 240;
// `finger`: touch emulation on (a coarse pointer, nothing that hovers) or off (a mouse); `mobile`: drawn as a phone's page.
const SHORT = [
  { width: 844, height: 390, finger: true, mobile: true, phone: true },
  { width: 844, height: 390, finger: false, mobile: false },
];
const ROOMY = [
  { width: 1440, height: 900, finger: false, mobile: false },
  { width: 834, height: 1194, finger: true, mobile: true },
  { width: 390, height: 844, finger: true, mobile: true },
];
const PHONE = { width: 390, height: 844, finger: true, mobile: true };
// A phone's keyboard up: what is left of the window above it (`--app-h`), and the words' tallest there.
const KEYBOARD = [
  { appH: 460, rteMax: "160px" },
  { appH: 350, rteMax: "64px" },
];

/**
 * What of the pane leaves the shell (the window, or what the keyboard leaves of it: `.app.r27` is `--app-h` tall) or
 * its grid, and the room the turns keep.
 */
const measure = `(() => {
  const app = document.querySelector('.app.r27');
  const pane = document.querySelector('.app.r27>.th');
  if (!app || !pane) return { missing: !app ? 'app' : 'pane' };
  const cs = getComputedStyle(app);
  const inner = app.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom);
  const tracks = cs.gridTemplateRows.split(' ');
  const rows = tracks.reduce((s, v) => s + (parseFloat(v) || 0), 0) + (parseFloat(cs.rowGap) || 0) * Math.max(0, tracks.length - 1);
  const a = app.getBoundingClientRect(), p = pane.getBoundingClientRect();
  const H = Math.min(window.innerHeight, a.bottom);
  const bad = [];
  const at = (r) => Math.round(r.top) + '..' + Math.round(r.bottom);
  if (rows > inner + 1) bad.push('rows ' + cs.gridTemplateRows + ' outgrow the grid (' + inner + ')');
  if (p.height > a.height + 0.5 || p.bottom > a.bottom + 0.5) bad.push('pane ' + at(p) + ' past the grid ' + at(a));
  for (const sel of [':scope>.thh', ':scope>.desk', ':scope>.cmp', '.comp', '.rte', '.comp-r']) {
    const el = pane.querySelector(sel);
    if (!el) { if (sel !== ':scope>.desk' && sel !== ':scope>.thh') bad.push(sel + ' missing'); continue; }
    const r = el.getBoundingClientRect();
    // A phone's thread nobody writes in rests as one line: its chips come with the focus.
    if (sel === '.comp-r' && pane.querySelector('form.comp-rest')) { if (r.height > 0) bad.push(sel + ' drawn at rest'); continue; }
    if (r.height === 0) { if (sel !== ':scope>.desk') bad.push(sel + ' not drawn'); continue; }
    if (r.top < -0.5 || r.bottom > H + 0.5) bad.push(sel + ' ' + at(r) + ' past the shell (' + Math.round(H) + ')');
    if (r.bottom > p.bottom + 0.5) bad.push(sel + ' ' + at(r) + ' past the pane ' + at(p));
  }
  const foot = app.querySelector(':scope>.sft');
  if (foot && getComputedStyle(foot).display !== 'none') {
    const f = foot.getBoundingClientRect();
    if (f.height > 0 && (f.top < -0.5 || f.bottom > H + 0.5)) bad.push('.sft ' + at(f) + ' past the shell (' + Math.round(H) + ')');
  }
  // The update is a toast in the top layer (kit/Toast.tsx): it stays inside the window, whatever the shell's height.
  const upd = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]');
  if (upd) { const u = upd.getBoundingClientRect(); if (u.height > 0 && (u.top < -0.5 || u.bottom > H + 0.5)) bad.push('update toast ' + at(u) + ' past the shell (' + Math.round(H) + ')'); }
  const msgs = pane.querySelector(':scope>.msgs');
  const rte = pane.querySelector('.rte');
  const term = pane.querySelector(':scope>.term');
  const trb = term?.querySelector('.trb');
  return {
    bad,
    msgs: msgs ? msgs.clientHeight : null,
    rteMax: rte ? getComputedStyle(rte).maxHeight : null,
    rte: rte ? Math.round(rte.getBoundingClientRect().height) : null,
    desk: Math.round(pane.querySelector(':scope>.desk')?.getBoundingClientRect().height ?? 0),
    appH: document.documentElement.style.getPropertyValue('--app-h') || null,
    // The Terminal's height, and the height its own content asks for (its output whole, not scrolled).
    term: term ? term.getBoundingClientRect().height : null,
    termWants: term && trb ? term.offsetHeight - trb.clientHeight + trb.scrollHeight : null,
  };
})()`;

// A phone on its side at Home: the phone's root list and its dock, both inside the window, the shell the window's width,
// nothing sideways; no sidebar foot and no desk Home composer.
const PHONE_HOME_READY = `!!document.querySelector('.app.r27.phn.side>.col') && !!document.querySelector('nav.u-dock')`;
const phoneHome = `(() => {
  const app = document.querySelector('.app.r27');
  const bad = [];
  if (document.documentElement.dataset.uAt !== 'phone' || !app?.classList.contains('phn')) bad.push('not the phone frame (' + document.documentElement.dataset.uAt + ')');
  if (app?.querySelector(':scope>.sft')) bad.push('a sidebar foot');
  if (app?.querySelector(':scope>.th.home-th')) bad.push("the desk's Home composer");
  const W = innerWidth, H = innerHeight;
  for (const [what, el] of [['the root list', app?.querySelector(':scope>.col')], ['the dock', document.querySelector('nav.u-dock')]]) {
    if (!el) { bad.push(what + ' missing'); continue; }
    const r = el.getBoundingClientRect();
    if (r.height === 0) bad.push(what + ' not drawn');
    else if (r.top < -0.5 || r.bottom > H + 0.5 || r.left < -0.5 || r.right > W + 0.5) bad.push(what + ' ' + [r.left, r.top, r.right, r.bottom].map(Math.round).join(',') + ' past the window ' + W + 'x' + H);
  }
  const a = app?.getBoundingClientRect();
  if (a && a.width < W - 1) bad.push('the shell ' + Math.round(a.width) + 'px of a ' + W + 'px window');
  const se = document.scrollingElement;
  if (se.scrollWidth > se.clientWidth) bad.push((se.scrollWidth - se.clientWidth) + 'px sideways');
  return bad;
})()`;

// A long draft in the composer, put in as the composer's own tests put words in (app.test.mjs): the field focused, its
// words set through the editor (`value`, its controller) and said with an input event, so the editor's state holds
// them and its placeholder (`data-empty`) goes. Sixteen lines, then the field emptied and let go.
const LINES = Array.from({ length: 16 }, (_, i) => `Line ${i + 1} of a long draft`).join("\n");
const RTE = `document.querySelector('.app.r27>.th form.comp .rte')`;
const typeDraft = async (app, where) => {
  assert.ok(await app.run(`(() => { const t = ${RTE}; if (!t) return false; t.focus(); t.value = ${J(LINES)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`), `${where}: the composer's words`);
  await app.until(`(() => { const t = ${RTE}; return !!t && !t.hasAttribute('data-empty') && String(t.value).includes('Line 16 of a long draft'); })()`, 5_000);
  assert.equal(await app.run(`${RTE}.hasAttribute('data-empty')`), false, `${where}: the placeholder gone with the draft in`);
};
const clearDraft = async (app) => {
  await app.run(`(() => { const t = ${RTE}; if (t) { t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true })); } document.activeElement?.blur?.(); return true; })()`);
  await app.until(`${RTE}?.hasAttribute('data-empty') && !document.documentElement.style.getPropertyValue('--app-h')`, 5_000);
};
const scrolledBack = `(() => { const m = document.querySelector('.app.r27>.th>.msgs'); m.scrollTop = 0; m.dispatchEvent(new Event('scroll')); return true; })()`;
const toEnd = `(() => { const m = document.querySelector('.app.r27>.th>.msgs'); m.scrollTop = m.scrollHeight; m.dispatchEvent(new Event('scroll')); return true; })()`;
const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
// What moves the layout still (the desk's band sliding, a toast coming in, the composer's slide): finite animations and
// transitions that are running. A looping one (a spinner, a pulse) never ends, so it is not waited on.
const still = `!document.getAnimations().some((a) => a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming?.().endTime ?? Infinity))`;
// The shell is the window's height a frame after a resize: `100dvh` while no field has the focus, the visual viewport's
// height (`--app-h`, shell/viewport.ts) while one has it.
const fitted = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(Math.abs(document.querySelector('.app.r27').getBoundingClientRect().height - innerHeight) < 1))))`;

test("a short landscape window keeps the header, composer and foot on screen and room to read the turns, a long draft and all", async (t) => {
  const app = await openApp({ width: 1440, height: 900, long: 1, entries: 40, signal: t.signal });
  // What a short window lost, gathered as the walk goes; said whenever the test ends early or fails, so a flake names
  // what it saw rather than only the step it stopped on.
  const failed = [];
  try {
    const long = app.world.long[0];
    step("the long thread's history told");
    for (let i = 0; ; i++) {
      const t = rows(app.hub, "thread").find((x) => x.id === long);
      if (t && Number(t.last_seq ?? 0) > 150 && !t.turn && t.state !== "running") break;
      if (i > 400) throw new Error("the long history was not told in time");
      await sleep(500);
    }
    const thread = `__pill.go({ project: __pill.the().row('thread', ${J(long)})?.project ?? null, screen: { kind: "thread", id: ${J(long)} } })`;
    const threadReady = `!!document.querySelector('#th-title') && !!document.querySelector('.app.r27>.th>.msgs [data-k]') && !!document.querySelector('.app.r27>.th .comp-r')`;
    const surfaces = [
      ["Home", `__pill.go({ project: null, screen: { kind: "none" } })`, `!!document.querySelector('.app.r27>.th.home-th .comp-r')`],
      ["a new Home discussion", `__pill.go({ project: null, screen: { kind: "new" } })`, `document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('.app.r27>.th .comp-r')`],
      ["a thread", thread, threadReady],
    ];
    const check = async (where, { msgs = false } = {}) => {
      // Measured at rest: two frames on (so what the last step set off has started), once nothing finite is moving, and
      // two frames after that (a band or a toast mid-slide is not a fault).
      await app.until(frames, 5_000);
      await app.until(still, 3_000).catch(() => console.log(`still moving at ${where}: measured anyway`));
      await app.until(frames, 5_000);
      const got = await app.run(measure);
      assert.ok(!got.missing, `${where}: no ${got.missing}`);
      for (const b of got.bad) failed.push(`${where}: ${b}`);
      if (msgs && (got.msgs === null || got.msgs < MSGS_MIN)) failed.push(`${where}: the turns keep ${got.msgs}px, under ${MSGS_MIN}`);
      if (got.bad.length) console.log(`outgrew: ${J(got)}`);
      return got;
    };
    const size = async ({ width, height, finger, mobile }) => {
      await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile });
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, `${width}×${height}: the pointer said`);
    };
    const openThread = async () => {
      await app.run(`(${thread}, true)`);
      await app.until(threadReady, 15_000);
      await app.until(fitted, 5_000);
    };
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.querySelector('.scr')?.dataset.mode === ${J(mode)}`, 30_000);
      for (const s of SHORT) {
        const label = `${mode} ${s.width}×${s.height} ${s.finger ? "finger" : "mouse"}`;
        await size(s);
        for (const [name, go, ready] of surfaces) {
          step(`${label}: ${name}`);
          await app.run(`(${go}, true)`);
          if (s.phone && name === "Home") {
            await app.until(PHONE_HOME_READY, 15_000);
            await app.until(frames, 5_000);
            await app.until(still, 3_000).catch(() => console.log(`still moving at ${label} Home: measured anyway`));
            await app.until(frames, 5_000);
            for (const b of await app.run(phoneHome)) failed.push(`${label} Home: ${b}`);
            continue;
          }
          await app.until(ready, 15_000);
          await app.until(fitted, 5_000);
          await check(`${label} ${name}`, { msgs: name === "a thread" });
        }
        step(`${label}: the thread scrolled back to its start, the desk's band up`);
        await app.run(scrolledBack);
        // The desk's band comes up on the scroll: its slide is waited out in check(), not guessed at with a fixed sleep.
        await check(`${label} a thread scrolled back`, { msgs: true });
        step(`${label}: the update offer, a toast that stays`);
        await app.run(`(__pill.showUpdate("9.9.9"), true)`);
        await app.until(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`, 5_000);
        await check(`${label} a thread with the update offer`, { msgs: true });
        await app.run(`(__pill.showUpdate(null), true)`);
        await app.until(`!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`, 5_000);
        step(`${label}: a long draft in the composer`);
        await typeDraft(app, label);
        const got = await check(`${label} a thread with a long draft`, { msgs: true });
        if (got.rte !== null && got.rte >= RTE_MAX) failed.push(`${label} a long draft: the words took ${got.rte}px of a ${s.height}px window`);
        await clearDraft(app);
      }
      for (const s of ROOMY) {
        const label = `${mode} ${s.width}×${s.height} ${s.finger ? "finger" : "mouse"}`;
        await size(s);
        step(`${label}: a thread, then a long draft (the words' 240px kept)`);
        await openThread();
        await check(`${label} a thread`);
        await typeDraft(app, label);
        const got = await check(`${label} a thread with a long draft`, { msgs: true });
        if (got.rteMax !== `${RTE_MAX}px`) failed.push(`${label}: the words' tallest is ${got.rteMax}, not ${RTE_MAX}px`);
        if (got.rte !== null && got.rte < RTE_MAX - 0.5) failed.push(`${label} a long draft: the words stopped at ${got.rte}px, short of ${RTE_MAX}`);
        await clearDraft(app);
      }
      // A phone with the keyboard up: the visual viewport shortened to what the keyboard leaves of the window, said
      // with its resize, and viewport.ts writes that height to `--app-h` (the words have the focus) as it does on iOS.
      const label = `${mode} ${PHONE.width}×${PHONE.height} finger, keyboard up`;
      await size(PHONE);
      await openThread();
      await app.run(toEnd);
      await typeDraft(app, label);
      for (const { appH, rteMax } of KEYBOARD) {
        step(`${label}: the visual viewport ${appH}px, a long draft`);
        await app.run(`(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${appH} }), visualViewport.dispatchEvent(new Event('resize')), true)`);
        await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${appH}px' && Math.abs(document.querySelector('.app.r27').getBoundingClientRect().height - ${appH}) < 1`, 5_000);
        // The composer slides to its new place (shell/viewport.ts, 250ms): measured where it comes to rest.
        await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
        await app.run(toEnd);
        const got = await check(`${label} (--app-h ${appH}px) a long draft`, { msgs: true });
        if (got.rteMax !== rteMax) failed.push(`${label} (--app-h ${appH}px): the words' tallest is ${got.rteMax}, not ${rteMax}`);
      }
      await app.run(`(delete visualViewport.height, visualViewport.dispatchEvent(new Event('resize')), true)`);
      await clearDraft(app);
    }

    // The thread's Terminal beside a long thread: its output past its floor (160px), it keeps what it asks for up to its
    // own ceiling (`min(44vh, 420px)`), and the composer stays on screen.
    for (const s of [ROOMY[0], SHORT[0]]) {
      const label = `${s.width}×${s.height} ${s.finger ? "finger" : "mouse"}, Terminal open`;
      await size(s);
      await openThread();
      step(`${label}: More, then Terminal`);
      if (!(await app.run(`!!document.querySelector('.app.r27>.th>.term')`))) {
        await app.run(`document.querySelector('.app.r27>.th>.thh [aria-label=More]').click()`);
        await app.until(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].some((m) => m.textContent.trim() === 'Terminal')`, 8_000);
        await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Terminal').click()`);
        await app.until(`!!document.querySelector('.app.r27>.th>.term .tri input')`, 8_000);
      }
      if (s === ROOMY[0]) {
        for (let i = 1; i <= 3; i++) {
          await app.run(`(() => { const x = document.querySelector('.app.r27>.th>.term .tri input'); x.value = 'echo hello ${i}'; x.dispatchEvent(new Event('input', { bubbles: true })); x.form.requestSubmit(); return true; })()`);
          await app.until(`[...document.querySelectorAll('.app.r27>.th>.term .trj')].some((j) => j.textContent.includes('echo hello ${i}'))`, 15_000);
        }
      }
      // Output well past the floor, whatever the runs printed.
      await app.run(`(() => { const b = document.querySelector('.app.r27>.th>.term .trb'); const d = document.createElement('div'); d.id = 'tst-out'; d.style.height = '300px'; b.appendChild(d); return true; })()`);
      await app.run(toEnd);
      const got = await check(label);
      assert.ok(got.term !== null && got.termWants > 160, `${label}: the Terminal and its output (${J(got)})`);
      if (s === ROOMY[0]) {
        const keeps = Math.min(got.termWants, 0.44 * s.height, 420);
        if (got.term < keeps - 1) failed.push(`${label}: the Terminal squeezed to ${Math.round(got.term)}px of the ${Math.round(keeps)}px it asks for`);
      }
      await app.run(`document.querySelector('.term button[aria-label="Close the terminal"]').click()`);
      await app.until(`!document.querySelector('.app.r27>.th>.term')`, 8_000);
    }
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    assert.deepEqual(failed, [], "a short window lost the composer, the foot or the turns");
  } catch (e) {
    // The last assertion, or one thrown before the end (an until() timing out, a missing pane): what had been gathered
    // is said with it.
    if (failed.length) console.log(`failed[] at the error (${failed.length}):\n${failed.join("\n")}`);
    throw e;
  } finally {
    await app.close();
  }
});
