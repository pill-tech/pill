// The phone's shell, the iPad's hover, the composer's tools and @ list, and how much of each thread is read:
// - an iPad with a trackpad hovers as a Mac does (`any-hover`), a finger alone keeps the swipe;
// - no Select button beside +;
// - the phone's sidebar foot sits on the bottom edge, even when the visual viewport's height went stale;
// - the rail's Home tip never stands on a project's icon on a phone (the black dot);
// - Attach opens the system file chooser itself, for many files, in the member's click and with no window of its
//   own; the toolbar has no @ button, and the @ list stands on the composer with each role's Pill Pal 12px clear of
//   its name;
// - one Attach (+) shows at every width (a phone, an iPad with the sidebar open), a finger's size on a phone, on a new
//   discussion and in a thread, and the composer never runs past the window's edge;
// - the composer has no ring round it when it has the focus;
// - a thread's name weighs what is unread in it: read, running, running with new lines, a turn ended unread; a running
//   one shows its running mark where the time would be.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
// The @ list as it was, tags alone: drawn only on a hub that does not offer the redesigned composer, whose list also cites
// threads, outcomes and tasks (composer-ux-v2.test.mjs). The hubs whose list is read whole are told to leave that out.
const OLDER = { PILL_HUB_FEATURES: "-composer_ux_v2" };
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const LIST = ".col section[aria-label=Discussions]";
const ROWS = `${LIST} li.trw`;
const menu = "[data-slot=trigger-menu-content]";
const listOpen = `!!document.querySelector('${menu}[data-open]')`;

/** Types the field's words as a keyboard does. */
async function typed(app, value) {
  await app.run(`(() => {
    const t = document.querySelector('#msg');
    t.focus();
    (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, '') : (t.value = ''));
    t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' }));
    return true;
  })()`);
  await app.send("Input.insertText", { text: value });
}

async function press(app, key, code = key) {
  const keyCode = { Escape: 27 }[key] ?? 0;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
}

/** Enter as a keyboard presses it, with `modifiers` (2 Ctrl, 4 Meta): its key event, then the new line it types. */
async function enter(app, modifiers = 0) {
  const k = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, modifiers };
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", unmodifiedText: "\r", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
}

const media = (app, hover, pointer, anyHover, anyPointer) =>
  app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "pointer", value: pointer }, { name: "any-hover", value: anyHover }, { name: "any-pointer", value: anyPointer }] });

/** A project's new discussion, its composer on screen. */
async function discussion(app) {
  const project = app.world.projects[0];
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
  await app.until(`!!document.querySelector('form.comp #msg')`);
  return project;
}

/** A click as a pointer makes it, at a point on the screen: whatever is drawn there takes it. */
async function clickAt(app, x, y) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
}

/** The composer's tools at every width: one Attach, which opens the system file chooser. */
const toolLabels = () => ["Attach"];

/**
 * The composer's tools drawn (a finger's size on a phone), each the top thing at its centre, on the row Send is on
 * (Queue, Stop and Steer stand on it too, a turn running), the words over them at the composer's whole width (beside
 * them where a phone's composer rests as one line), and nothing past the window's edge: the page, and the composer's own
 * row. Gives each button's centre, and what was measured.
 */
async function toolsShown(app, phone, where) {
  const got = await app.run(`(() => {
    const tools = ${J(toolLabels())}.map((label) => {
      const b = document.querySelector('form.comp .comp-t .tools button[aria-label="' + label + '"]');
      const r = b?.getBoundingClientRect();
      if (!r) return { label, w: 0, h: 0 };
      const x = r.left + r.width / 2, y = r.top + r.height / 2;
      const hit = document.elementFromPoint(x, y);
      return { label, w: r.width, h: r.height, x, y, l: r.left, r: r.right, top: !!hit && b.contains(hit), display: getComputedStyle(b.closest('.tools')).display };
    });
    const labels = [...document.querySelectorAll('form.comp .comp-t .tools button')].map((b) => b.getAttribute('aria-label'));
    const tl = document.querySelector('form.comp .comp-t .tools');
    const icons = { plus: tl.querySelectorAll('button[aria-label="Attach"] use[href="#i-plus"]').length, link: tl.querySelectorAll('use[href="#i-link"]').length, clip: tl.querySelectorAll('use[href="#i-clip"]').length, atf: tl.querySelectorAll(':scope > .atf button[aria-label="Attach"]').length, other: document.querySelectorAll('form.comp [aria-label="Attach file"], form.comp button[aria-label="Attach reference"]').length };
    const row = document.querySelector('form.comp').getBoundingClientRect();
    const past = [...document.querySelector('form.comp .comp-t').children].map((c) => ({ c: c.className, r: c.getBoundingClientRect().right })).filter((c) => c.r > row.right + 0.5);
    const mid = (el) => { const r = el.getBoundingClientRect(); return Math.round(r.top + r.height / 2); };
    const sendc = document.querySelector('form.comp .comp-t .sendc');
    const form = document.querySelector('form.comp'), words = form.querySelector('.rte-w').getBoundingClientRect(), box = form.getBoundingClientRect(), bar = form.querySelector('.comp-t');
    const rest = form.classList.contains('comp-rest');
    const over = rest ? null : { over: Math.round(bar.getBoundingClientRect().top - words.bottom), room: Math.round(box.width - words.width) };
    return { rest, over, tools, labels, icons, sw: document.documentElement.scrollWidth, w: innerWidth, past, toolsMid: mid(document.querySelector('form.comp .comp-t .tools')), sendMid: mid(sendc), busy: !!sendc.querySelector('[aria-label="Stop"], [aria-label="Stopping"]'), desk: !!document.querySelector('form.comp.desk-in'), form: Math.round(document.querySelector('form.comp').getBoundingClientRect().height), words: Math.round(document.querySelector('form.comp .rte-w').getBoundingClientRect().width) };
  })()`);
  console.log(`measured: ${where}: ${J({ desk: got.desk, busy: got.busy, form: got.form, words: got.words, toolsMid: got.toolsMid, sendMid: got.sendMid, sw: got.sw, w: got.w })}`);
  assert.deepEqual(got.labels, toolLabels(), `${where}: the composer's tools`);
  assert.deepEqual(got.icons, { plus: 1, link: 0, clip: 0, atf: 1, other: 0 }, `${where}: one Attach (+), the file input's own, no second attachment button`);
  for (const t of got.tools) {
    assert.ok(t.w > 0 && t.h > 0 && t.display !== "none", `${where}: ${t.label} drawn: ${J(got)}`);
    assert.ok(t.top && t.l >= 0 && t.r <= got.w + 0.5, `${where}: ${t.label} on the screen and on top: ${J(t)}`);
    if (phone) assert.ok(t.w >= 44 && t.h >= 44, `${where}: ${t.label} a finger's size: ${J(t)}`);
  }
  assert.ok(Math.abs(got.sendMid - got.toolsMid) <= 4, `${where}: Send on the tools' row: ${J(got)}`);
  // Never narrower than the box by more than its two sides' room (and a rested pal's pocket).
  if (!got.rest) assert.ok(got.over.over >= -1 && got.over.room <= (got.desk ? 88 : 40), `${where}: the words over the controls, at the composer's whole width: ${J(got)}`);
  assert.ok(got.sw <= got.w, `${where}: nothing past the window's edge: ${J(got)}`);
  assert.deepEqual(got.past, [], `${where}: the composer's row in its box`);
  return { ...Object.fromEntries(got.tools.map((t) => [t.label, t])), busy: got.busy, desk: got.desk };
}

/** Attach's window, as the ask notes have it: never drawn by the composer. */
const NO_WINDOW = `!document.querySelector('.rfw .pal.rfp, .rfw .srp.rfs')`;

/**
 * A file picked by a pointer: Attach itself (a finger's size on a phone). The browser opens its file picker (Chrome's
 * `Page.fileChooserOpened`, the real picker stood in for) for the composer's own file input, for many files, in the
 * member's click, and no Attach window is drawn, then or after.
 */
async function chooseFile(app, phone, t) {
  await app.send("Page.setInterceptFileChooserDialog", { enabled: true });
  await app.run(`(() => { if (!window.__picks) { window.__picks = []; document.addEventListener('click', (e) => { if (e.target instanceof HTMLInputElement && e.target.type === 'file') window.__picks.push({ active: navigator.userActivation.isActive, multiple: e.target.multiple, where: e.target.closest('.rfw .rfa') ? 'attach' : e.target.closest('form.comp .tools > .atf') ? 'composer' : 'elsewhere' }); }, true); } return true; })()`);
  const label = "Attach";
  // Where the button stands now: a thread's lines may still arrive (a busy turn's cards, its background line) and move
  // the composer after its tools were measured. On top there, as a press would find it.
  const at = await app.run(`(() => { const b = document.querySelector('form.comp .comp-t .tools button[aria-label=${J(label)}]'); const r = b?.getBoundingClientRect(); if (!r) return null; const x = r.left + r.width / 2, y = r.top + r.height / 2; const hit = document.elementFromPoint(x, y); return { x, y, w: r.width, h: r.height, top: !!hit && b.contains(hit), hit: hit ? hit.tagName + '.' + String(hit.className?.baseVal ?? hit.className).slice(0, 60) : null, was: ${J({ x: t.Attach.x, y: t.Attach.y })} }; })()`);
  assert.ok(at?.top, `${label} on top where it stands, as it is pressed: ${J(at)}`);
  assert.ok(at.w >= (phone ? 44 : 32) && at.h >= (phone ? 44 : 32), `${label}${phone ? ", a finger's size" : ""}: ${J(at)}`);
  const before = app.choosers.length;
  await clickAt(app, at.x, at.y);
  for (let i = 0; i < 50 && app.choosers.length === before; i++) await sleep(100);
  assert.equal(app.choosers.length, before + 1, "the browser opened its file picker");
  assert.equal(app.choosers.at(-1).mode, "selectMultiple", J(app.choosers.at(-1)));
  assert.deepEqual(await app.run(`window.__picks.at(-1)`), { active: true, multiple: true, where: "composer" }, "the composer's file input opened in the member's click");
  // No Attach window on the way: not as the press lands, nor once anything it started has run.
  assert.equal(await app.run(NO_WINDOW), true, "no Attach window");
  await sleep(400);
  assert.equal(await app.run(NO_WINDOW), true, "no Attach window after the press");
}

/** A thread's composer, its tools used by a pointer: Attach opens the file picker. */
async function useTools(app, phone, where) {
  const t = await toolsShown(app, phone, where);
  await chooseFile(app, phone, t);
  return t;
}

/**
 * Existing threads' composers, their tools used by a pointer, nothing past the edge. On a phone, also an idle thread: the
 * owner never rests in a phone's composer, so its row keeps the composer's full width.
 */
async function threadTools(app, phone) {
  const project = app.world.projects[0];
  const open = async (thread) => {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!document.querySelector('.th form.comp #msg')`, 15_000);
    await sleep(250);
    return app.run(`!!document.querySelector('form.comp .sendc [aria-label="Stop"], form.comp .sendc [aria-label="Stopping"]')`);
  };
  for (const thread of app.world.threads.slice(0, 2)) {
    step(`a thread's composer at ${phone ? "a phone's" : "this"} width: ${toolLabels().join(" and ")}`);
    const busy = await open(thread);
    await useTools(app, phone, `thread ${thread}${busy ? " (running)" : ""}`);
  }
  if (!phone) return;
  step("an idle thread on a phone: no pal in the composer, Attach, the words and Send on one row at its full width");
  let rested = null;
  let tried = [];
  // The seed's first turns are still told one after another (and the busy discussions run again), so every thread may
  // be at work when this starts: tried again, round after round, until one has come to rest. The deadline is checked
  // before each thread, not only between rounds, so a long round never runs into the test's own timeout and `tried`
  // still says what was seen.
  for (const end = Date.now() + 120_000; !rested && Date.now() < end; ) {
    tried = [];
    for (const thread of app.world.threads.slice(2)) {
      if (Date.now() >= end) break;
      if (await open(thread)) {
        tried.push([thread, "running"]);
        continue;
      }
      // At rest once its entrance has played: on a phone the owner never steps into the composer.
      if (await app.until(`document.querySelector('.th .desk')?.dataset.desk === 'rest'`, 3000).then(() => true, () => false)) {
        rested = thread;
        break;
      }
      tried.push([thread, await app.run(`(() => { const d = document.querySelector('.th .desk'); return d ? d.dataset.desk ?? '(none)' : 'no desk'; })()`)]);
    }
    if (!rested && Date.now() < end) await sleep(2000);
  }
  assert.ok(rested, `an idle thread at rest: ${J(tried)}`);
  await sleep(1_500);
  const pal = await app.run(`({ in: !!document.querySelector('.th form.comp.desk-in'), rest: !!document.querySelector('.th form.comp .desk-rest'), band: !!document.querySelector('.th .desk .desk-band'), own: !!document.querySelector('.th .desk .desk-own') })`);
  assert.deepEqual(pal, { in: false, rest: false, band: false, own: false }, `a phone at rest: no pal in or on the composer: ${J(pal)}`);
  const t = await useTools(app, phone, `thread ${rested} (at rest)`);
  assert.equal(t.desk, false, "still no pal in the composer");
}

/** The composer's toolbar, Attach's file picker, the @ list and the focus ring, at one width. */
async function composerChecks(app, phone, mode = "ink") {
  step(`the composer at ${phone ? "a phone's" : "this"} width, ${mode === "paper" ? "Light" : "Dark"}`);
  await discussion(app);
  await app.run(`(document.querySelector('.scr').setAttribute('data-mode', ${J(mode)}), true)`);

  step(`the toolbar has ${toolLabels().join(" and ")}, and no @ button`);
  assert.equal(await app.run(`document.querySelectorAll('form.comp .comp-t .tools use[href="#i-at"]').length`), 0);
  // Drawn, not only in the page: a click from script reaches a button that is not shown.
  const shown = await toolsShown(app, phone, "a new discussion");

  step("Attach opens the file picker in the member's click, for many files, with no window of its own");
  await chooseFile(app, phone, shown);

  step("the composer has no ring round it with the focus");
  await app.run(`document.querySelector('#msg').focus()`);
  const ring = await app.run(`(() => { const s = getComputedStyle(document.querySelector('form.comp')); return { style: s.outlineStyle, width: s.outlineWidth, caret: getComputedStyle(document.querySelector('#msg')).caretColor }; })()`);
  assert.ok(ring.style === "none" || ring.width === "0px", J(ring));
  assert.notEqual(ring.caret, "transparent");

  step("@ opens the list on the composer: its start edge on the composer's, each role's mark clear of its name, each project's icon");
  await typed(app, "Ask @");
  await app.until(listOpen);
  await app.until(`!document.querySelector('${menu}[data-starting-style]')`);
  await sleep(250);
  const at = await app.run(`(() => {
    const c = document.querySelector('${menu}').getBoundingClientRect();
    const f = document.querySelector('form.comp').getBoundingClientRect();
    const rows = [...document.querySelectorAll('${menu} [role=option]:not([hidden])')].map((o) => {
      const m = o.querySelector('.mnm')?.getBoundingClientRect(), n = o.querySelector('.pkn')?.getBoundingClientRect(), a = o.querySelector('.mnm > .ab-av');
      // A project (the Projects group, projectCandidates) leads with its own icon; every other row is a role.
      const project = !!o.querySelector('.mnm > .mnp-ic');
      return { name: o.querySelector('.pkn')?.textContent, project, gap: m && n ? Math.round(n.left - m.right) : null, pal: !!a, mark: !!a?.classList.contains('cft-mark'), cut: a?.dataset.cut, palH: a?.offsetHeight, h: o.offsetHeight };
    });
    return { l: c.left, r: c.right, t: c.top, b: c.bottom, fl: f.left, ft: f.top, w: innerWidth, h: innerHeight, rows };
  })()`);
  assert.ok(Math.abs(at.l - at.fl) <= 1 || (at.l >= 8 && at.fl < 8), `the list's start edge on the composer's: ${J(at)}`);
  assert.ok(at.b <= at.ft + 1 && at.t >= 0 && at.r <= at.w, `above the composer, on screen: ${J(at)}`);
  assert.ok(at.rows.length >= 4, J(at.rows));
  assert.ok(at.rows.some((r) => !r.project) && at.rows.some((r) => r.project), `the project's roles and the projects: ${J(at.rows)}`);
  for (const r of at.rows) {
    if (r.project) assert.ok(!r.pal, `a project's own icon, never a Pill Pal: ${J(r)}`);
    // The demo's hub offers capsules, as every hub does: no Pill Pals, the harness's own mark in their place (craft.css).
    else assert.ok(r.pal && r.mark && r.palH === 24, `a role's harness mark: ${J(r)}`);
    assert.ok(r.gap >= 10, `the name clear of the mark: ${J(r)}`);
    if (phone) assert.ok(r.h >= 44, J(r));
  }
  await press(app, "Escape");
  await app.until(`!(${listOpen})`);
}

test("a finger alone: Enter is a new line and Ctrl+Enter sends; with no finger Enter sends", async (t) => {
  // A mouse from the launch (`hover`), for the pass with no finger.
  const app = await openApp({ width: 390, height: 844, hover: true, signal: t.signal });
  try {
    const field = `document.querySelector('form.comp #msg')`;
    const sends = `window.__sent.filter(([n]) => n === 'thread.create' || n === 'thread.send' || n === 'thread.send_attached').length`;
    const hook = `(() => { const p = __pill.the(); if (!p.__hooked) { const o = p.send.bind(p); p.send = (n, a, x) => (window.__sent.push([n, a]), o(n, a, x)); p.__hooked = true; } window.__sent = []; return true; })()`;

    // This Chrome's media emulation leaves the pointer as it is; touch emulation makes it a finger (coarse, and nothing
    // that hovers), whatever pointer headless Chrome has of its own (159: none that hovers; 160: a mouse).
    step("a finger alone: a Return key, and Enter is a new line");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    assert.deepEqual(await app.run(`[matchMedia('(pointer: coarse)').matches, matchMedia('(any-hover: hover)').matches]`), [true, false]);
    await discussion(app);
    await app.run(hook);
    await app.until(`${field}.getAttribute('enterkeyhint') === 'enter'`, 3000);
    await typed(app, "first line");
    await enter(app);
    await app.until(`${field}.value === 'first line\\n'`, 3000);
    await enter(app, 8);
    await sleep(300);
    assert.equal(await app.run(`${field}.value`), "first line\n\n", "Shift+Enter is a new line too");
    assert.equal(await app.run(sends), 0, "nothing sent");

    step("Ctrl+Enter sends");
    await enter(app, 2);
    await app.until(`${sends} >= 1`, 10_000);

    step("no finger: no Return key asked for, and Enter sends");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    // Chrome 151 (headless) reads no pointer at all once touch emulation is turned off, and its media emulation takes no
    // hover or pointer: a fresh tab at the same address starts with the launch's mouse again (`renew`, as layout-lint).
    if (!(await app.run(`matchMedia('(any-hover: hover)').matches`))) await app.renew();
    assert.deepEqual(await app.run(`[matchMedia('(pointer: coarse)').matches, matchMedia('(any-hover: hover)').matches]`), [false, true]);
    await discussion(app);
    await app.run(hook);
    await app.until(`!${field}.hasAttribute('enterkeyhint')`, 3000);
    await typed(app, "one line");
    await enter(app);
    await app.until(`${sends} >= 1`, 10_000);
    assert.equal(await app.run(`window.__sent.some(([, a]) => typeof a?.text === 'string' && a.text.includes('\\n'))`), false, "no new line in what was sent");
  } finally {
    await app.close();
  }
});

test("a thread's reading: read, running, running with new lines, a turn ended unread; the floor under its mark", async () => {
  const { readingOf, markOf, hubSeenAt } = await load("seen", {
    "./sync": "const send = () => ({}), status = () => null, usePicks = () => () => ({ keys: [], picked: {} }), useRows = () => () => [];",
    "./ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
  });
  const seen = { line: 100, ended: 90 };
  const idle = { id: "t", state: "asleep", last_at: 100, last_turn: { turn: "a", how: "done", at: 90 } };
  assert.equal(readingOf(idle, seen, false), "read");
  assert.equal(readingOf({ ...idle, state: "running", turn: "b" }, seen, false), "running");
  assert.equal(readingOf({ ...idle, state: "running", turn: "b", last_at: 120 }, seen, false), "running-new");
  assert.equal(readingOf({ ...idle, last_at: 130, last_turn: { turn: "b", how: "done", at: 130 } }, seen, false), "new");
  // A turn that ended with no new line since it was read is still a turn ended unread.
  assert.equal(readingOf({ ...idle, last_turn: { turn: "b", how: "failed", at: 95 } }, seen, false), "new");
  // On screen (picked), every state is read.
  for (const t of [{ ...idle, state: "running", turn: "b", last_at: 120 }, { ...idle, last_at: 130, last_turn: { turn: "b", how: "done", at: 130 } }]) assert.equal(readingOf(t, seen, true), "read");

  // The hub's marks, from the seen list's keys: a thread's by its id, a list's (`:workspace:`) not at all.
  const hub = hubSeenAt({
    keys: ["mem_1:thread:thr_A", "mem_1:thread:thr_B", "mem_1:workspace:what_changed", "mem_2:thread:thr_A"],
    picked: { "mem_1:thread:thr_A": { at: 150 }, "mem_1:thread:thr_B": {}, "mem_1:workspace:what_changed": { at: 999 }, "mem_2:thread:thr_A": { at: 170 } },
  });
  assert.deepEqual([...hub.entries()].sort(), [["thr_A", 170], ["thr_B", 0]]);
  // The floor: when this device began keeping marks, or later when the hub heard the thread was seen; its own mark
  // above that wins.
  assert.deepEqual(markOf(100, undefined, undefined), { line: 100, ended: 100 });
  assert.deepEqual(markOf(100, 170, undefined), { line: 170, ended: 170 });
  assert.deepEqual(markOf(100, 170, { line: 200, ended: 120 }), { line: 200, ended: 170 });
  assert.deepEqual(markOf(300, 170, { line: 200, ended: 120 }), { line: 300, ended: 300 });
  // A thread untouched since the floor is read; a line after it is not.
  assert.equal(readingOf({ ...idle, last_at: 160, last_turn: { turn: "a", how: "done", at: 160 } }, markOf(100, 170, undefined), false), "read");
  assert.equal(readingOf({ ...idle, last_at: 180, last_turn: { turn: "a", how: "done", at: 160 } }, markOf(100, 170, undefined), false), "new");
});

test("desktop: the composer's Attach and @ list, and each discussion's name weighs what is unread", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ width: 1440, height: 900, signal: t.signal }));
  try {
    await composerChecks(app, false);
    await composerChecks(app, false, "paper");
    await threadTools(app, false);

    step("every discussion unread: heavier while it runs, the heaviest once its turn ended; picked, the lightest at once");
    const project = app.world.projects[0];
    // No thread on screen first, and past the moment a read mark is kept (1.5s): the thread the checks above left open
    // would otherwise be kept read as the page goes, over the marks cleared here.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await sleep(2000);
    await app.run(`localStorage.setItem('pill.seen.threads', JSON.stringify({ base: 0, at: {} })), true`);
    await app.run(`setTimeout(() => location.reload(), 0)`);
    await sleep(500);
    await app.until(`!!window.__pill`, 20_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll(${J(`${ROWS}[data-reading]`)}).length >= 3`, 20_000);
    const weights = await app.run(`[...document.querySelectorAll(${J(`${ROWS}[data-reading]`)})].map((l) => ({ id: l.dataset.threadId, reading: l.dataset.reading, waits: !!l.querySelector('.mk-wait'), w: getComputedStyle(l.querySelector('.row .one')).fontWeight, c: getComputedStyle(l.querySelector('.row .one')).color }))`);
    const want = { read: "400", running: "500", "running-new": "600", new: "700" };
    for (const r of weights) assert.equal(r.w, want[r.reading], J(r));
    // The seed's stand-in node keeps its discussions' turns going: unread is `running-new` for those, `new` for one
    // whose turn ended (the unit test above has every state).
    const fresh = weights.find((r) => r.reading === "new") ?? weights.find((r) => r.reading === "running-new");
    assert.ok(fresh, `a discussion with lines unread: ${J(weights)}`);
    // A discussion waiting for a slot is not running (its clock says it waits): read until its turn says something.
    // One the checks above opened is read on the hub too (`seen`, for the member's other devices): the marks cleared
    // here are this device's alone, so the hub's keeps it read. Every other one is unread.
    const hubSeen = await app.run(`(() => { const p = __pill.the().picks({ kind: "seen", where: { "row.kind": "thread" } }, ["at"]); const out = {}; for (const k of p?.keys ?? []) { const i = k.indexOf(':thread:'); if (i < 0) continue; const id = k.slice(i + 8); out[id] = Math.max(out[id] ?? 0, Number(p.picked[k]?.at) || 0); } return out; })()`);
    assert.ok(
      weights.filter((r) => !r.waits && !(hubSeen[r.id] > 0)).every((r) => r.reading !== "read"),
      `nothing read yet: ${J(weights)} ${J(await app.run(`[...document.querySelectorAll(${J(`${ROWS}[data-reading=read]`)})].map((l) => { const t = __pill.the().row('thread', l.dataset.threadId); return { name: l.querySelector('.row .one')?.textContent, mk: [...l.querySelectorAll('.mk')].map((m) => m.className).join(), state: t?.state, last_at: t?.last_at ?? null, ended: t?.last_turn?.at ?? null, turn: !!t?.turn, seen: JSON.parse(localStorage.getItem('pill.seen.threads') ?? 'null')?.at?.[l.dataset.threadId] ?? null, hash: location.hash }; })`))} hub: ${J(hubSeen)}`,
    );
    assert.ok(weights.filter((r) => r.waits).every((r) => r.reading !== "running" && r.reading !== "running-new"), `waiting is not running: ${J(weights)}`);
    // The demo's busy discussions, running and not pinned, are folded into Working: opened, theirs weigh the same.
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Working] .fh')`, 60_000);
    await app.run(`(() => { const b = document.querySelector('.col .tfl[aria-label=Working] .fh'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
    await app.until(`document.querySelectorAll('.col .tfl[aria-label=Working] li.trw[data-reading]').length >= 1`, 10_000);
    const working = await app.run(`[...document.querySelectorAll('.col .tfl[aria-label=Working] li.trw[data-reading]')].map((l) => ({ reading: l.dataset.reading, w: getComputedStyle(l.querySelector('.row .one')).fontWeight }))`);
    for (const r of working) assert.equal(r.w, want[r.reading], `Working: ${J(r)}`);
    await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); window.__sent = []; p.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`);
    // Found wherever the column draws it (the list, or Working should its turn start meanwhile): by its row id.
    const COL_ROWS = ".col li.trw";
    await app.run(`document.querySelector(${J(`${COL_ROWS}[data-row-id="${fresh.id}"] .row`)}).click()`);
    await app.until(`document.querySelector(${J(`${COL_ROWS} .row[aria-current]`)})?.closest('li')?.dataset.reading === 'read'`, 5000);
    assert.equal(await app.run(`getComputedStyle(document.querySelector(${J(`${COL_ROWS} .row[aria-current] .one`)})).fontWeight`), "400");
    // Left, it stays read: what it showed was read.
    const other = weights.find((r) => r.id !== fresh.id);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(other.id)} } })`);
    await app.until(`document.querySelector(${J(`${COL_ROWS} .row[aria-current]`)})?.closest('li')?.dataset.rowId === ${J(other.id)}`);
    // What it showed is marked read on this device, and the hub is told (opened, then left) for the member's others.
    // Kept a moment after it moves, not at every line.
    const mark = await app.until(`JSON.parse(localStorage.getItem('pill.seen.threads')).at[${J(fresh.id)}] ?? null`, 5000);
    assert.ok(mark && mark.line > 0, `read up to its last line: ${J(mark)}`);
    await app.until(`window.__sent.filter(([n, a]) => n === 'thread.seen' && a.thread === ${J(fresh.id)}).length >= 2`, 5000);
    // A running discussion shows the running mark (a ring with a dot) where the time would be, and keeps its weight; it
    // is said running once. Waited for: the seed's busy discussions rest a while between their turns.
    // Read in the list and in the Working fold (opened above), where a running discussion that is not pinned is.
    const MARKS = `[...document.querySelectorAll(${J(`${ROWS}, .col .tfl[aria-label=Working] li.trw`)})].map((l) => ({ id: l.dataset.rowId, reading: l.dataset.reading, run: !!l.querySelector(':scope>.row>.mk .run.mv'), other: !!l.querySelector(':scope>.row>.mk:not(:has(.run))'), at: !!l.querySelector(':scope>.tr-at'), said: [...l.querySelectorAll(':scope>.row .sr')].map((e) => e.textContent).join(''), w: getComputedStyle(l.querySelector('.row .one')).fontWeight }))`;
    const marks = await app.until(`(() => { const m = ${MARKS}; return m.some((r) => r.run) && m; })()`, 60_000);
    for (const r of marks.filter((r) => r.run)) {
      assert.equal(r.at, false, `no time beside the running mark: ${J(r)}`);
      assert.equal(r.said.match(/, running/g)?.length, 1, `said running once: ${J(r)}`);
      assert.equal(r.w, want[r.reading], `the weight stays: ${J(r)}`);
      assert.equal(r.said.includes(", new messages"), r.reading === "running-new" || r.reading === "new", `new lines said: ${J(r)}`);
    }
    // Running with no mark above it (needs you, stuck, waiting): the running mark.
    for (const r of marks.filter((r) => r.reading?.startsWith("running") && !r.other)) assert.equal(r.run, true, `running shows its mark: ${J(r)}`);

    step("Settled keeps the same weights: a settled discussion's name weighs what is unread in it, in Light too");
    await app.run(`(document.querySelector('.scr').setAttribute('data-mode', 'paper'), true)`);
    const name = await app.run(`document.querySelector(${J(`${COL_ROWS}[data-row-id="${fresh.id}"] .row .one`)}).textContent`);
    // Desktop: Settle is the row's `···` menu's (D-1); the tick is a swiped row's alone.
    await app.run(`document.querySelector(${J(`${COL_ROWS}[data-row-id="${fresh.id}"] .ra .row-more`)}).click()`);
    await app.until(`[...document.querySelectorAll('.rmn:popover-open .mi')].some((m) => m.textContent.trim() === 'Settle')`, 5000);
    await app.run(`[...document.querySelectorAll('.rmn:popover-open .mi')].find((m) => m.textContent.trim() === 'Settle').click()`);
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Settled] .fh')`, 15_000);
    await app.run(`document.querySelector('.col .tfl[aria-label=Settled] .fh').click()`);
    // A settled row has no thread id on it (it is not dragged to settle): found by its name.
    const held = `[...document.querySelectorAll('.col .tfl[aria-label=Settled] li.trw')].find((l) => l.querySelector('.row .one')?.textContent === ${J(name)})`;
    await app.until(`!!(${held})?.dataset.reading`, 15_000);
    const h = await app.run(`(() => { const l = ${held}; return { reading: l.dataset.reading, w: getComputedStyle(l.querySelector('.row .one')).fontWeight }; })()`);
    assert.equal(h.w, want[h.reading], J(h));
    const lightRows = await app.run(`[...document.querySelectorAll(${J(`${ROWS}[data-reading]`)})].map((l) => ({ reading: l.dataset.reading, w: getComputedStyle(l.querySelector('.row .one')).fontWeight }))`);
    assert.ok(lightRows.length >= 2, J(lightRows));
    for (const r of lightRows) assert.equal(r.w, want[r.reading], `Light: ${J(r)}`);
    await app.run(`(${held}).querySelector('.ra .rst').click()`);
    await app.until(`!(${held})`, 15_000);
  } finally {
    await app.close();
  }
});

test("iPad: a trackpad hovers as a Mac does, a finger alone keeps the swipe; the composer's Attach and @ list", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ width: 834, height: 1112, signal: t.signal }));
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll(${J(ROWS)}).length >= 3`, 20_000);

    step("no Select beside +");
    assert.equal(await app.run(`document.querySelectorAll(${J(`${LIST} .cl .pk, ${LIST} .cl [aria-label=Select]`)}).length`), 0);

    step("iPadOS with a trackpad answers hover:none (its first pointer is the finger) and any-hover:hover: nothing a hover shows waits on hover:none");
    // Headless Chrome's media emulation leaves any-hover as it is (whatever its own pointer: 159 none that hovers, 160 a
    // mouse), so the rules are read instead: every hover rule is on any-hover, and the row actions' touch rules are
    // among them.
    const rules = await app.run(`(() => {
      const out = [];
      const walk = (list) => { for (const r of list) { if (r instanceof CSSMediaRule) { out.push({ when: r.conditionText, css: r.cssText.slice(0, 400) }); walk(r.cssRules); } else if (r.cssRules) walk(r.cssRules); } };
      for (const s of document.styleSheets) { try { walk(s.cssRules); } catch {} }
      return out;
    })()`);
    // The app's own hover rules (a vendored library's are its own business).
    const ours = [".trw", ".hmi", ".me-tl", ".ab-more", ".flw", ".dgh", ".ndr", ".swr"];
    const primary = rules.filter((r) => /(^|[^-])hover:\s*(none|hover)/.test(r.when) && ours.some((c) => r.css.includes(c)));
    assert.deepEqual(primary, [], "a rule on the first pointer's hover");
    assert.ok(rules.some((r) => /any-hover:\s*none/.test(r.when) && r.css.includes("li.trw") && r.css.includes(".ra")), "the row actions' touch rules are on any-hover");
    assert.ok(rules.some((r) => /any-hover:\s*none/.test(r.when) && r.css.includes(".hmi")), "the Home tip's touch rule is on any-hover");

    step("no pointer that hovers (an iPad's finger alone, touch emulation): the actions stay for the swipe and a screen reader");
    // Said, not left to headless Chrome (160 is a mouse, whose rows hide their actions outright): a finger, so the
    // any-hover: none rule (settle-touch.css) is the one measured.
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    assert.equal(await app.run(`matchMedia('(any-hover: none)').matches`), true, "a finger alone: nothing hovers");
    const hidden = await app.run(`(() => { const ra = document.querySelector(${J(`${ROWS} > .ra`)}); const r = ra.getBoundingClientRect(); const s = getComputedStyle(ra); return { w: r.width, display: s.display, settle: !!ra.querySelector('[aria-label^="Settle"]') }; })()`);
    assert.ok(hidden.w <= 1 && hidden.display !== "none" && hidden.settle, `kept for the swipe and a screen reader, not removed: ${J(hidden)}`);
    // The trackpad again for the rest of the iPad's checks.
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });

    await media(app, "hover", "fine", "hover", "fine");
    step("the sidebar open beside the composer: under 640px of column");
    const open = `(() => { const c = document.querySelector(${J(LIST)})?.getBoundingClientRect(); return !!c && c.width > 0 && !document.querySelector('.app.sb-off'); })()`;
    await composerChecks(app, false);
    assert.ok(await app.run(open), "the sidebar open");
    assert.ok(await app.run(`document.querySelector('form.comp').getBoundingClientRect().width < 640`), "a column under 640px");
    await threadTools(app, false);
    assert.ok(await app.run(open), "the sidebar open");
  } finally {
    await app.close();
  }
});

test("phone: the root list's column on the bottom edge, no dot on a project's icon, the composer's Attach and @ list", async (t) => {
  const app = await withHubEnv(OLDER, () => openApp({ width: 390, height: 844, signal: t.signal }));
  try {
    const project = app.world.projects[0];
    const foot = `(() => { const f = document.querySelector('.app > .col'); const r = f.getBoundingClientRect(); const a = document.querySelector('.app').getBoundingClientRect(); const app = document.querySelector('.app'); const dock = document.querySelector('.u-dock'); return { bottom: Math.round(r.bottom), h: innerHeight, room: app.classList.contains('dock') ? parseFloat(getComputedStyle(app).paddingBottom) : 0, dockTop: dock ? Math.round(dock.getBoundingClientRect().top) : null, pad: parseFloat(getComputedStyle(f).paddingBottom), appH: document.documentElement.style.getPropertyValue('--app-h'), app: [Math.round(a.top), Math.round(a.bottom)], vv: visualViewport.height, tail: [...document.querySelector('.app').children].slice(-5).map((e) => e.className + ':' + Math.round(e.getBoundingClientRect().top) + '-' + Math.round(e.getBoundingClientRect().bottom) + ':' + getComputedStyle(e).display) }; })()`;

    // With the phone's dock up (U1-Nav S3) the frame keeps --u-dock at its foot, so the bottom edge is the dock's room.
    // The phone has no sidebar foot (the member and the health are More's): the column is the frame's last row.
    step("the column (no foot on the phone) runs to the bottom edge, over the dock's room");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.app.phn.side > .col')`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.app > .sft').length`), 0, "no sidebar foot on the phone");
    // Once the screen has drawn its rows (its first frame can measure the column before its list is in).
    await app.until(`(() => { const f = (${foot}); return Math.abs(f.bottom - (f.h - f.room)) <= 1; })()`, 2000).catch(() => null);
    let f = await app.run(foot);
    assert.ok(Math.abs(f.bottom - (f.h - f.room)) <= 1, J(f));
    assert.ok(f.room > 0 && f.dockTop !== null && f.bottom <= f.dockTop, `the dock is up and the column ends above it: ${J(f)}`);

    step("a stale visual viewport (the keyboard gone, iOS silent) no longer lifts it: with no field focused the shell is the window's height");
    await app.run(`document.documentElement.style.setProperty('--app-h', '560px'), window.dispatchEvent(new Event('resize')), true`);
    await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 3000);
    f = await app.run(foot);
    assert.ok(Math.abs(f.bottom - (f.h - f.room)) <= 1, J(f));
    // A field let go: measured again, and the shell is the window's height once more.
    await app.run(`(() => { const i = document.createElement('input'); i.id = 'kbt'; document.querySelector('.app').append(i); i.focus(); return true; })()`);
    await sleep(100);
    await app.run(`document.documentElement.style.setProperty('--app-h', '500px'), document.getElementById('kbt').blur(), document.getElementById('kbt').remove(), true`);
    await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 3000);
    f = await app.run(foot);
    assert.ok(Math.abs(f.bottom - (f.h - f.room)) <= 1, J(f));

    step("to a project and back Home: nothing stands on a project's icon, a stuck :hover or not");
    await app.until(`!!document.querySelector('.rail button[data-project]')`);
    await app.run(`document.querySelector('.rail button[data-project]').click()`);
    await sleep(200);
    await app.run(`document.querySelector('.rail .hmi').click()`);
    await app.until(`document.querySelector('.rail .hmi').getAttribute('aria-current') === 'page'`);
    await app.until(`!!document.querySelector('.app.phn.side .rail button[data-project]')`);
    // iOS keeps a tapped button's :hover: forced here.
    const doc = await app.send("DOM.getDocument", { depth: 0 });
    const { nodeId } = await app.send("DOM.querySelector", { nodeId: doc.root.nodeId, selector: ".rail .hmi" });
    await app.send("CSS.enable", {});
    await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["hover", "focus", "focus-visible"] });
    await sleep(100);
    const over = await app.run(`(() => {
      const hmi = document.querySelector('.rail .hmi');
      const a = getComputedStyle(hmi, '::after');
      return [...document.querySelectorAll('.rail button[data-project]')].slice(0, 3).map((b) => {
        const r = b.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { project: b.dataset.project, top: hit?.closest('button') === b, after: a.content, afterShown: a.display };
      });
    })()`);
    assert.ok(over.length >= 1, "a project on the rail");
    for (const o of over) assert.ok(o.top && o.after === "none", `the project's icon is its own: ${J(o)}`);
    await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] });

    await media(app, "none", "coarse", "none", "coarse");
    await composerChecks(app, true);
    await composerChecks(app, true, "paper");

    step("the composer's screen reaches the bottom edge, the composer on it, the keyboard down");
    await app.run(`document.activeElement?.blur?.()`);
    await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 3000);
    const comp = await app.run(`(() => { const f = document.querySelector('form.comp'); const s = f?.closest('.th, .main'); if (!f || !s) return null; const r = s.getBoundingClientRect(), b = f.getBoundingClientRect(); return { screen: Math.round(r.bottom), form: Math.round(b.bottom), h: innerHeight }; })()`);
    assert.ok(comp, "the composer and its screen");
    assert.ok(Math.abs(comp.screen - comp.h) <= 1 && comp.form <= comp.h && comp.form > comp.h - 200, J(comp));

    await threadTools(app, true);
  } finally {
    await app.close();
  }
});
