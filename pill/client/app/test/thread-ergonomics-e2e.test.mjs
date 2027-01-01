// Long-thread ergonomics in a real Chromium on the real demo hub (Wave N13, waves/active #38323): a long thread whose
// turns the virtual list draws only near the screen. Ctrl+↑ / Ctrl+↓ (⌘ on a Mac; this browser runs on Linux) hop
// landmark to landmark, walking the list to turns it had not drawn, each landing under the pane's top and the end let
// go of; at either end they stay. The Turn Scrubber's capsule marks where the reader is (its name says of how many), steps, peeks
// under a hover and runs through the rows under a drag; its Turn Outline opens beside it, filters by kind and jumps. The head's
// Deliverables and files opens in the one side region, filters, jumps to a chart and opens a deliverable beside the
// thread (the drawer stepping aside); the Lineage control takes the region back. An upright tablet has no rail: More
// offers Turn outline over the pane, and the drawer lies over it with a scrim; Escape closes each and the focus goes
// back. A phone has both as sheets from the foot, a finger's 44px throughout. The pure rules are
// thread-ergonomics.test.mjs; the pictures are thread-ergonomics-shots.mjs. Follow-up 3: the side region over the pane
// (the lineage, a file, Find's linked results, the drawer's sheet) has the keys with the focus on <body>, and of two
// panes side by side only the active one hops. The mark itself, which draws no number: through forty turns, at both
// ends, with less motion, in High Contrast and right to left.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { HC, contrast, near, pixels, rgb, typed } from "./forced-colors-pixels.mjs";
import { AFTER_ASKED, ASKED_AT, FACTS, MARK, NEAR, PLACE, PROMPTS, PNG_BASE64, checkGrid, checkMark, checkNear, checkPainted, checkPanel, checkRest, checkRtl, hop, paintedMark, paintedPanel, readAt, seedAsked, seedLongThread, seedPrompts } from "./thread-ergonomics-shots.mjs";
import { TALL_ASK, newThread, told } from "./deliverables-inline-seed.mjs";
import { cmd, registerKept } from "./deliverables-seed.mjs";

// The stand-in node says it runs computer use, so a hold can put its preview in the thread (the Tile test): set before
// any demo starts, which hands its environment on (as cua-big-bounds.test.mjs does).
process.env.PILL_STAND_IN_CUA = "1";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const held = (id) => `__pill.the().thread(${J(id)})`;
const menuOpen = `document.querySelector('[data-slot=menu-content]:popover-open')`;
const RAW_ID = /\b(del|ask|att|thr|itm)_[0-9A-HJKMNP-TV-Z]{26}\b/;

/** Where the reader landed: the element marked as just arrived at, its top against the pane's, and what it is. */
const LANDED = `(() => {
  const m = document.querySelector('.th .msgs');
  const el = m.querySelector('[data-te-landed]');
  if (!el) return null;
  const top = Math.round(el.getBoundingClientRect().top - m.getBoundingClientRect().top);
  // At the thread's end a landmark near it can go no higher than the end lets it.
  return { top, atEnd: m.scrollHeight - m.scrollTop - m.clientHeight < 2, label: el.getAttribute('aria-label'), k: el.dataset.k ?? null, ask: el.dataset.mcKey ?? null, deliverable: el.dataset.deliverable ?? null, text: el.textContent.replace(/\\s+/g, ' ').trim().slice(0, 80), scrollTop: Math.round(m.scrollTop) };
})()`;

async function openThread(app, project, thread) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`!!document.querySelector('.th .msgs > article.ag') && ${held(thread)} && !${held(thread)}.loading`, 30_000);
  await app.until(`!!document.querySelector('.thh .te-ab')`, 15_000);
  await sleep(1_200);
}

async function reload(app) {
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
}

/** One hop, and what it landed on (null when nothing moved). */
async function hopped(app, dir) {
  await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
  await hop(app, dir);
  return app.until(LANDED, 6_000).catch(() => null);
}

/** A fill's alpha as the page computed it (`rgba(…, a)`, `color(srgb … / a)`), 0 for transparent. */
const ALPHA_OF = `(c) => { if (!c || c === 'transparent') return 0; const s = /\\/\\s*([\\d.]+)\\s*\\)$/.exec(c) ?? /^rgba\\([^,]+,[^,]+,[^,]+,\\s*([\\d.]+)\\)$/.exec(c); return s ? Number(s[1]) : 1; }`;

/** A pill keyboard-focused (forced :focus-visible on the real focus, as a Tab would leave it) and its fill's alpha. */
async function focusedFill(app, selector) {
  await app.run(`(document.querySelector(${J(selector)})?.focus({ preventScroll: true }), true)`);
  await app.send("DOM.enable");
  await app.send("CSS.enable");
  const { root } = await app.send("DOM.getDocument", { depth: 0 });
  const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector });
  assert.ok(nodeId, `found: ${selector}`);
  await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["focus", "focus-visible"] });
  try {
    await sleep(350);
    return await app.run(`(() => { const el = document.querySelector(${J(selector)}); const cs = getComputedStyle(el, '::before'); return { pressed: el.getAttribute('aria-pressed'), visible: el.matches(':focus-visible'), bg: cs.backgroundColor, alpha: (${ALPHA_OF})(cs.backgroundColor), outline: cs.outlineStyle }; })()`);
  } finally {
    await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] }).catch(() => {});
  }
}

/** Waits until the pane has stopped moving (Find going to its matches, the list measuring), 15s at most. */
async function settled(app, pane = ".th") {
  const read = `Math.round(document.querySelector(${J(`${pane} .msgs`)}).scrollTop)`;
  let last = await app.run(read);
  for (let still = 0, n = 0; still < 4 && n < 40; n++) {
    await sleep(400);
    const now = await app.run(read);
    still = now === last ? still + 1 : 0;
    last = now;
  }
}

/**
 * Where the pane stands to its reader: the last turn that starts above its foot, and how far below its top (px). Never
 * `scrollTop` across a wait: at rest the long list gives back what its spacer took up while scrolling (virtual.ts
 * `IDLE_MS`), the spacer and the scroll changed by as much together, and nothing on screen moves.
 */
const stands = (app, pane = ".th") =>
  app.run(`(() => { const m = document.querySelector(${J(`${pane} .msgs`)}), b = m.getBoundingClientRect(); const n = [...m.querySelectorAll(':scope > [data-k]')].filter((x) => x.getBoundingClientRect().top < b.bottom).at(-1); return n ? { k: n.dataset.k, y: n.getBoundingClientRect().top - b.top } : null; })()`);

/** The pane stands where it stood (`stands`), to 2px: that turn still drawn, and as far below the pane's top. */
async function stayed(app, was, what, pane = ".th") {
  assert.ok(was, `${what}: a turn drawn to tell by`);
  const y = await app.run(`(() => { const m = document.querySelector(${J(`${pane} .msgs`)}); const n = m.querySelector(':scope > [data-k="' + CSS.escape(${J(was.k)}) + '"]'); return n && n.getBoundingClientRect().top - m.getBoundingClientRect().top; })()`);
  assert.ok(y !== null && Math.abs(y - was.y) <= 2, `${what}: ${J({ was, y })}`);
}

/** Ctrl+↑ and Ctrl+↓ pressed with the focus on <body>: neither lands in the pane, and the pane stays (2px). */
async function heldBehind(app, what, pane = ".th") {
  const msgs = `${pane} .msgs`;
  await app.run(`(document.querySelector(${J(msgs)} + ' [data-te-landed]')?.removeAttribute('data-te-landed'), document.activeElement?.blur?.(), true)`);
  assert.equal(await app.run(`document.activeElement === document.body`), true, `the focus on <body> (${what})`);
  const was = await stands(app, pane);
  for (const dir of [-1, 1]) {
    await hop(app, dir);
    await sleep(900);
    const keys = dir < 0 ? "Ctrl+↑" : "Ctrl+↓";
    assert.equal(await app.run(`!!document.querySelector(${J(msgs)} + ' [data-te-landed]')`), false, `no landing behind ${what} (${keys})`);
    await stayed(app, was, `the pane stayed behind ${what} (${keys})`, pane);
  }
}

async function more(app) {
  await app.run(`document.querySelector('.thh [aria-label=More]').click()`);
  await app.until(`!!${menuOpen}`);
}

/** Each of the browser's own runs seeds a long thread first, then walks it: minutes, past the 180s a test has by default. */
const LONG = { timeout: 900_000 };
/** The two that take under three: a hang is told sooner. */
const SHORT = { timeout: 360_000 };

let world;
const seeded = async (app) => {
  // Seeded once per hub: each test opens its own demo, so the long thread is made again in each.
  const project = app.world.projects[0];
  world = await seedLongThread(app.hub, project);
  console.log(`seeded ${J(world)}`);
  return world;
};

/** The capsule's place and its mark, read together once the mark has rolled to rest: a step's walk may take a while to set
 * off, so a wait by the clock alone can end in the middle of the roll. (A roll done still holds its last frame, `finished`.) */
const RESTED = `(() => { const t = document.querySelector('.th > .te-rail .te-trg'); return !!t && t.getAnimations({ subtree: true }).every((a) => a.playState === 'finished') && { place: ${PLACE}, mark: ${MARK} }; })()`;
const rested = (app) => app.until(RESTED, 5_000);

/** The mark where the reader is, whole, on its middle and seen as painted, or what is wrong with it. */
async function misdrawn(app, coarse, least = 3) {
  const { place, mark } = await rested(app);
  const ink = await paintedMark(app);
  return { place, mark, ink, bad: [...checkMark(mark, place, coarse), ...checkPainted(ink, place, least)] };
}

// The owner chose no numbers: the reader's turn a pill between the two beside it. What the ruler must not let by.
test("the capsule's ruler fails a number, a menu's three lines, a mark off its middle, an end that does not dim and a part not painted", () => {
  const drawn = (more = {}, now = {}) => ({ words: "", marks: 1, moving: [], way: null, now: { x: 0, y: 0, left: 9, top: 36, w: 10, h: 4, ...now }, by: [{ w: 6, h: 1, dim: 1 }, { w: 6, h: 1, dim: 1 }], clear: [3, 3], ...more });
  const mid = { at: 3, of: 40 };
  assert.deepEqual(checkMark(drawn(), mid, false), []);
  assert.equal(checkMark(drawn({ words: "3" }), mid, false).length, 1);
  assert.equal(checkMark(drawn({ now: null }), mid, false).length, 1);
  assert.equal(checkMark(drawn({}, { w: 6, h: 1 }), mid, false).length, 1);
  assert.equal(checkMark(drawn({}, { x: 1 }), mid, false).length, 1);
  assert.equal(checkMark(drawn({ clear: [3, 4] }), mid, false).length, 1);
  const dim = (...d) => ({ by: d.map((o) => ({ w: 6, h: 1, dim: o })) });
  assert.deepEqual(checkMark(drawn(dim(0.45, 1)), { at: 1, of: 40 }, false), []);
  assert.deepEqual(checkMark(drawn(dim(1, 0.45)), { at: 40, of: 40 }, false), []);
  assert.equal(checkMark(drawn(), { at: 1, of: 40 }, false).length, 1, "the first turn's end not dimmed");
  assert.equal(checkMark(drawn(dim(0.45, 1)), mid, false).length, 1, "an end dimmed in the middle");
  assert.equal(checkMark(drawn(dim(0, 1)), { at: 1, of: 40 }, false).length, 1, "gone, not dimmed");
  assert.deepEqual(checkPainted({ before: 2.1, now: 12, after: 5 }, { at: 1, of: 40 }), []);
  assert.equal(checkPainted({ before: 1, now: 1, after: 21 }, mid, 7).length, 2, "the pill and a line vanished, as High Contrast once drew it");
});

test("the ruler of a kind without the reader's row fails one marked, the nearest out of sight and one off the middle", () => {
  const row = { no: 44, y: -12, h: 32, whole: true };
  assert.deepEqual(checkNear({ marked: false, row }), []);
  assert.equal(checkNear({ marked: true, row }).length, 1);
  assert.equal(checkNear({ marked: false, row: { ...row, whole: false, y: -300 } }).length, 1);
  assert.equal(checkNear({ marked: false, row: { ...row, y: 60 } }).length, 1);
  assert.equal(checkNear({ marked: false, row: null }).length, 1);
});

// #44531 M3: the folded-rest picture is held to rest, not only to the head's checks.
test("the folded-rest shot fails an open Outline or a mark left on", () => {
  const rest = { rail: { w: 44 }, trigger: { w: 44, h: 60 }, outline: null, triggerOn: false, triggerExpanded: "false" };
  assert.deepEqual(checkRest(rest), []);
  assert.equal(checkRest({ ...rest, outline: { mode: "pop" } }).length, 1);
  assert.equal(checkRest({ ...rest, triggerOn: true, triggerExpanded: "true" }).length, 2);
  assert.equal(checkRest({ ...rest, rail: null, trigger: null, triggerOn: null, triggerExpanded: null }).length, 4);
});

// A High Contrast picture once kept with the Outline laid out and not drawn (waves/active #79040) read as this one below.
test("the High Contrast picture's ruler fails a panel laid out and not painted", () => {
  const drawn = { line: { top: 1, right: 1, bottom: 1, left: 1 }, ground: 1, title: 21, kinds: [["All", 21], ["14", 21], ["Asks", 11.2], ["2", 11.2]], rows: [["Show earlier", 21], ["Which press quote leads?", 9.8]] };
  assert.deepEqual(checkPanel(drawn), []);
  assert.deepEqual(checkPanel({ ...drawn, line: { left: 0.99 } }), [], "over the pane, one side");
  assert.equal(checkPanel({ ...drawn, line: {} }).length, 1, "no line");
  assert.equal(checkPanel({ ...drawn, line: { ...drawn.line, top: 0.6 } }).length, 1, "a broken one");
  assert.equal(checkPanel({ ...drawn, ground: 0.4 }).length, 1, "the thread through it");
  assert.equal(checkPanel({ ...drawn, title: 1 }).length, 1);
  assert.equal(checkPanel({ ...drawn, rows: [drawn.rows[0], ["Which press quote leads?", 1]] }).length, 1);
  assert.equal(checkPanel({ ...drawn, rows: [] }).length, 1);
  // Its filter alone not drawn, one kind of it, or none of it there.
  assert.equal(checkPanel({ ...drawn, kinds: drawn.kinds.map(([k]) => [k, 1]) }).length, 4);
  assert.equal(checkPanel({ ...drawn, kinds: [...drawn.kinds.slice(0, 2), ["Asks", 3.1], drawn.kinds[3]] }).length, 1);
  assert.deepEqual(checkPanel({ ...drawn, kinds: [...drawn.kinds.slice(0, 3), ["2", 0]] }), [`the filter's "2" not whole in its row`], "one cut off, the rest read");
  assert.equal(checkPanel({ ...drawn, kinds: [] }).length, 1);
  assert.equal(checkPanel({ line: { top: 0, right: 0, bottom: 0, left: 0 }, ground: 1, title: 1, kinds: [["All", 1]], rows: [["Show earlier", 1]] }).length, 7);
  assert.equal(checkPanel(null).length, 1);
});

test("a computer: Ctrl+↑ / Ctrl+↓ hop the landmarks of a virtualized long thread; the rail's Outline; Deliverables and files beside", LONG, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.listen();
    // Follow-up 3 N2's second thread, three prompts (each a landmark), seeded beside the long one: the stand-in node
    // runs each thread's turns at once, so it costs the test nothing; it is waited on only at the split.
    const light = (async () => {
      const project = app.world.projects[0];
      const thread = await newThread(app.hub, project, `Harbor follow-up ${Date.now().toString(36)}`);
      for (const p of PROMPTS.slice(4, 7)) await told(app.hub, thread, p);
      return { project, thread };
    })();
    light.catch(() => {});
    // Step 4's: eight prompts, then runs of work long enough that they are not read in as it opens, then more rows than
    // the Outline is tall.
    const deep = (async () => {
      const project = app.world.projects[0];
      const thread = await newThread(app.hub, project, `Harbor season ${Date.now().toString(36)}`);
      for (let i = 0; i < 8; i++) await told(app.hub, thread, `Season note ${i + 1}`);
      for (let i = 0; i < 3; i++) await told(app.hub, thread, TALL_ASK, 120, 240_000);
      for (let i = 0; i < 16; i++) await told(app.hub, thread, `Week ${i + 1} update`);
      return { project, thread };
    })();
    deep.catch(() => {});
    const w = await seeded(app);

    const mouse = (type, x, y, more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
    const part = (sel) => app.run(`(() => { const b = document.querySelector('.th > .te-rail ${sel}').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
    const place = () => app.run(PLACE);
    const key = async (k, vk, text) => {
      await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, code: k, windowsVirtualKeyCode: vk, ...(text ? { text } : {}) });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k, windowsVirtualKeyCode: vk });
    };
    /** The Outline opened by the keys. */
    const openByKeys = async () => {
      await app.run(`(document.querySelector('.th > .te-rail .te-trg').focus(), true)`);
      await key("Enter", 13, "\r");
      await app.until(`!!document.querySelector('.th > .te-ol .te-earlier')`, 5_000);
      await sleep(500);
    };
    /** Its list at the top, Show earlier pressed: what came, and what stayed put. */
    const readEarlier = async () => {
      await app.until(`document.querySelector('.th > .te-ol .te-earlier')?.getAttribute('aria-disabled') === null`, 10_000);
      const was = await app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'); l.scrollTop = 0; const r = globalThis.__first = l.querySelector('.te-row'); return { no: Number(r.querySelector('.te-no').textContent), y: r.getBoundingClientRect().top - l.getBoundingClientRect().top, rows: l.querySelectorAll('.te-row').length, head: l.querySelector('.te-li').textContent.trim() }; })()`);
      assert.equal(was.no, 1);
      assert.equal(was.head, "Show earlier");
      await app.run(`(document.querySelector('.th > .te-ol .te-earlier').focus({ preventScroll: true }), true)`);
      // A page may hold a part of one long run of work, and so no row of its own: asked again.
      let came = false;
      for (let n = 0; n < 8 && !came; n++) {
        await app.until(`document.querySelector('.th > .te-ol .te-earlier')?.getAttribute('aria-disabled') === null`, 10_000);
        await key("Enter", 13, "\r");
        came = await app.until(`Number(__first.querySelector('.te-no').textContent) > 1`, 4_000).then(() => true, () => false);
      }
      assert.ok(came, "earlier rows read in");
      await sleep(150);
      const now = await app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'); const top = l.getBoundingClientRect().top; const h = l.querySelector('.te-here'), c = l.querySelector('.te-row[aria-current=location]'); return { no: Number(__first.querySelector('.te-no').textContent), y: __first.getBoundingClientRect().top - top, scrolled: l.scrollTop, rows: l.querySelectorAll('.te-row').length, here: h && c ? h.getBoundingClientRect().top - c.getBoundingClientRect().top : null, way: document.querySelector('.th > .te-rail .te-rows').dataset.way ?? null, over: !!l.querySelector('.te-earlier'), held: document.activeElement === __first }; })()`);
      console.log(`earlier ${J({ was, now })}`);
      assert.ok(now.rows > was.rows, `earlier rows came: ${J({ was, now })}`);
      assert.ok(Math.abs(now.y - was.y) <= 1.5, `the row that was first stays where it was: ${J({ was, now })}`);
      assert.ok(now.here !== null && Math.abs(now.here) <= 1, `the mark on its row at once, never gliding after it: ${J(now)}`);
      assert.equal(now.way, null, "the mark counted anew, never rolled");
      return { ...now, came: now.rows - was.rows };
    };

    step("Step 4: a short thread open at its end is at its last landmark: 3 of 3, nothing after it; back to its own top, back to the one before, and on");
    const l = await light;
    const says = () => app.run(`(() => { const r = document.querySelector('.th > .te-rail'); return r && { name: r.querySelector('.te-trg').getAttribute('aria-label'), off: [...r.querySelectorAll('.te-step')].map((b) => b.getAttribute('aria-disabled')) }; })()`);
    const pressStep = (dir) => app.run(`(document.querySelector('.th > .te-rail .te-step[data-dir="${dir}"]').click(), true)`);
    await app.run(`__pill.go({ project: ${J(l.project)}, screen: { kind: "thread", id: ${J(l.thread)} } })`);
    await app.until(`document.querySelectorAll('.th .msgs > article.me').length >= 3 && !!document.querySelector('.th > .te-rail')`, 30_000);
    await sleep(1_200);
    assert.deepEqual(await says(), { name: "Turn outline, 3 of 3", off: [null, "true"] });
    const shortTop = await app.run(`Math.round(document.querySelector('.th .msgs').scrollTop)`);
    const shortTopStood = await stands(app);
    await pressStep("on");
    await sleep(500);
    assert.equal(await app.run(`!!document.querySelector('.th .msgs [data-te-landed]')`), false, "a step with nowhere to go lands nowhere");
    await stayed(app, shortTopStood, "and moves nothing");
    // Read past its top, back goes to the last prompt's own top first, as ⌘↑ does; then to the one before; then on.
    await pressStep("back");
    const own = await app.until(LANDED, 6_000);
    assert.ok(own.text.includes(PROMPTS[6]) && own.scrollTop < shortTop, `the last prompt's own top: ${J(own)}`);
    assert.deepEqual(await says(), { name: "Turn outline, 3 of 3", off: [null, "true"] });
    await sleep(1_600);
    await pressStep("back");
    const before = await app.until(LANDED, 6_000);
    assert.ok(before.text.includes(PROMPTS[5]), `the one before: ${J(before)}`);
    assert.deepEqual(await says(), { name: "Turn outline, 2 of 3", off: [null, null] });
    await sleep(1_600);
    await pressStep("on");
    await app.until(LANDED, 6_000);
    assert.deepEqual(await says(), { name: "Turn outline, 3 of 3", off: [null, "true"] });

    step("Step 4: Show earlier heads the Outline's rows; many read in above, the row that was first stays where it was, the mark never rolls");
    const d0 = await deep;
    await app.run(`__pill.go({ project: ${J(d0.project)}, screen: { kind: "thread", id: ${J(d0.thread)} } })`);
    await app.until(`[...document.querySelectorAll('.th .msgs > article.me')].some((a) => a.textContent.includes('Week 16 update')) && !!document.querySelector('.th > .te-rail')`, 30_000);
    await sleep(1_500);
    await openByKeys();
    /** The list's ends as drawn: more past either, and the fade there (#50942). */
    const ends = () => app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'); const cs = getComputedStyle(l); return { past: l.scrollHeight - l.clientHeight, above: l.hasAttribute('data-above'), below: l.hasAttribute('data-below'), up: cs.getPropertyValue('--_up').trim(), dn: cs.getPropertyValue('--_dn').trim() }; })()`);
    const atFoot = await ends();
    assert.ok(atFoot.past > 0 && atFoot.above && !atFoot.below && atFoot.up === "16px" && atFoot.dn === "8px", `opened at its last row, more above alone: ${J(atFoot)}`);
    await app.run(`(document.querySelector('.th > .te-ol .te-ol-list').scrollTop = 0, true)`);
    await app.until(`!document.querySelector('.th > .te-ol .te-ol-list').hasAttribute('data-above')`, 2_000);
    const atHead = await ends();
    assert.ok(atHead.below && atHead.up === "8px" && atHead.dn === "16px", `at its first row, more below alone: ${J(atHead)}`);
    // Up from the first row is Show earlier, Home too; Down from it the first row again.
    const focused = () => app.run(`(() => { const e = document.activeElement; return e?.classList.contains('te-earlier') ? 'Show earlier' : Number(e?.querySelector?.('.te-no')?.textContent ?? 0); })()`);
    await app.run(`(document.querySelector('.th > .te-ol .te-row').focus({ preventScroll: true }), true)`);
    await key("ArrowUp", 38);
    assert.equal(await focused(), "Show earlier", "Up from the first row");
    await key("ArrowUp", 38);
    assert.equal(await focused(), "Show earlier", "and no further");
    await key("ArrowDown", 40);
    assert.equal(await focused(), 1, "Down from it");
    await key("End", 35);
    assert.ok((await focused()) > 1, "End: the last row");
    await key("Home", 36);
    assert.equal(await focused(), "Show earlier", "Home: the first of the list");
    // A page may hold one long run of work and no more: on, until one brings several rows at once.
    let many = await readEarlier();
    for (let n = 0; n < 8 && many.came < 3 && many.over; n++) many = await readEarlier();
    assert.ok(many.came >= 3 && many.scrolled > 60, `several rows came in above, the list scrolled by them: ${J(many)}`);
    await key("Escape", 27);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    await openThread(app, w.project, w.thread);

    step("the head: one compact Deliverables and files control with its count, before Lineage and More");
    const tools = await app.run(`[...document.querySelectorAll('.thh > :is(button, [role=button])')].map((b) => b.getAttribute('aria-label'))`);
    const label = tools.find((t) => /^Deliverables and files, \d+$/.test(t ?? ""));
    assert.ok(label, J(tools));
    assert.ok(Number(label.split(", ")[1]) >= 8, `every deliverable, chart, table, view and file: ${label}`);
    assert.ok(tools.indexOf(label) < tools.indexOf("More"), J(tools));

    step("the rail in the end gutter: clear of the reading column and the pane's edge");
    const f0 = await app.run(FACTS);
    assert.ok(f0.rail, `a rail: ${J(f0)}`);
    assert.ok(f0.place?.of >= 6 && f0.place.at >= 1, `named for where the reader is, of how many: ${J(f0.place)}`);
    assert.ok(f0.column && f0.rail.left >= f0.column.right + 8, `clear of the column: ${J({ rail: f0.rail, column: f0.column })}`);
    assert.ok(f0.rail.right <= f0.pane.right - 8, `clear of the pane's edge: ${J({ rail: f0.rail, pane: f0.pane })}`);
    assert.equal(f0.rawId, null);
    assert.equal(f0.midDot, false);

    const fig = await part(".te-trg");
    const back = await part('.te-step[data-dir="back"]');

    step("Step 4: opened at its live end the thread is at its last landmark; the mark whole on the capsule's middle, no number drawn");
    const end0 = await place();
    assert.equal(end0.at, end0.of, `at the end: ${J(end0)}`);
    const clear = await misdrawn(app, false);
    console.log(`the mark ${J(clear)}`);
    assert.deepEqual(clear.bad, []);

    step("Step 4: the last of the earlier turns read in, Show earlier goes and the focus in it goes to the row that was first");
    await openByKeys();
    // Owner: "Remove the + from turn scrubber". Turns not read in are the Outline's to say, by Show earlier.
    const unread = await app.run(`(() => { const t = document.querySelector('.th > .te-rail .te-trg'); return { drawn: t.textContent.trim(), name: t.getAttribute('aria-label'), plus: !!document.querySelector('.te-plus'), earlier: document.querySelector('.th > .te-ol .te-earlier')?.textContent.trim() ?? null }; })()`);
    assert.equal(unread.earlier, "Show earlier", `the long thread opens with earlier turns not read in: ${J(unread)}`);
    assert.ok(!unread.plus && unread.drawn === "" && !unread.name.includes("+"), `and the capsule draws no word and says no plus: ${J(unread)}`);
    const whole = await ends();
    assert.ok(whole.past <= 0 && !whole.above && !whole.below, `fourteen rows and Show earlier stand whole at 1440 by 900, none cut: ${J(whole)}`);
    // itm_01MAWYMK: first in the list, and no stop for Tab before the reader's row; Home goes to it, and Tab from it out.
    await onFilter(app);
    const came = await pressed(app, "Tab");
    const home = await pressed(app, "Home");
    const gone = await pressed(app, "Tab");
    console.log(`Tab past Show earlier: ${J({ came, home, gone })}`);
    assert.ok(typeof came.at === "number" && came.at > 1, `the reader's row: ${J(came)}`);
    assert.deepEqual([came.stops, home.at, home.stops], [[came.at], "earlier", ["earlier"]]);
    assert.deepEqual([gone.at, gone.stops], ["out", [came.at]]);
    const last = await readEarlier();
    assert.equal(last.over, false, `nothing more to read in: ${J(last)}`);
    assert.ok(last.held, `the focus on the row that was first: ${J(last)}`);
    const end1 = await place();
    assert.ok(end1.at === end1.of && end1.of > end0.of, `still at the end, of more: ${J({ end0, end1 })}`);

    step("Step 4: Home and End go to the first row and the last; the unseen Close closes it and gives the focus back");
    await app.run(`(document.querySelector('.th > .te-ol .te-row[aria-current=location]').focus({ preventScroll: true }), true)`);
    const focusNo = () => app.run(`Number(document.activeElement?.querySelector?.('.te-no')?.textContent ?? 0)`);
    await key("Home", 36);
    assert.equal(await focusNo(), 1, "Home: the first row");
    await key("End", 35);
    assert.equal(await focusNo(), end1.of, "End: the last");
    const unseen = await app.run(`(() => { const b = document.querySelector('.th > .te-ol .te-hd > button.sr'); if (!b) return null; const r = b.getBoundingClientRect(); return { name: b.textContent.trim(), tab: b.tabIndex, w: r.width, h: r.height }; })()`);
    assert.ok(unseen && unseen.name === "Close turn outline" && unseen.tab === -1 && unseen.w <= 1 && unseen.h <= 1, J(unseen));
    await app.run(`(document.querySelector('.th > .te-ol .te-hd > button.sr').click(), true)`);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    await app.until(`document.activeElement?.classList.contains('te-trg')`, 2_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);

    step("Step 4: a hover on back alone opens nothing over the turn it goes to; from the mark's peek it lights its row");
    await mouse("mouseMoved", back.x, back.y);
    await sleep(600);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-ol')`), false, "no peek from back");
    await mouse("mouseMoved", fig.x, fig.y);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`, 3_000);
    await mouse("mouseMoved", back.x, back.y);
    await app.until(`!!document.querySelector('.th > .te-ol .te-row[data-lit]')`, 3_000);
    await sleep(500);
    const lit = await app.run(`(() => { const alpha = ${ALPHA_OF}; const r = document.querySelector('.th > .te-ol .te-row[data-lit]'); const c = document.querySelector('.th > .te-ol .te-row[aria-current=location]'); return { lit: Number(r?.querySelector('.te-no').textContent), here: Number(c?.querySelector('.te-no').textContent), focus: document.querySelector('.th > .te-ol').contains(document.activeElement), fill: alpha(getComputedStyle(r, '::before').backgroundColor), mark: alpha(getComputedStyle(document.querySelector('.th > .te-ol .te-here')).backgroundColor) }; })()`);
    const p0 = await place();
    assert.equal(lit.here, p0.at, `the Outline's numbers are the capsule's: ${J({ lit, p0 })}`);
    assert.ok(lit.lit === p0.at || lit.lit === p0.at - 1, `lit: the one it goes to: ${J({ lit, p0 })}`);
    assert.equal(lit.focus, false, "a peek takes no focus");
    assert.ok(Math.abs(lit.fill - 0.12) < 0.015 && Math.abs(lit.mark - 0.04) < 0.015, `one row lit, the reader's own stepped back: ${J(lit)}`);

    step("#49480: a step back goes where it was lit, its mark moved at once, and the peek goes with it");
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
    await mouse("mousePressed", back.x, back.y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", back.x, back.y, { button: "left", clickCount: 1 });
    await app.until(`(${PLACE})?.at === ${lit.lit}`, 1_500);
    await app.until(LANDED, 6_000);
    assert.equal((await place()).at, lit.lit, "and still once it lands");
    assert.equal(await app.run(`!!document.querySelector('.th > .te-ol')`), false, "the peek closes on a step");
    // Off the live end now, Jump to latest's band come in: the capsule stands where it stood, back still under the pointer.
    assert.equal(await app.run(`!!document.querySelector('.th .desk-dn')`), true, "Jump to latest offered");
    assert.deepEqual(await part('.te-step[data-dir="back"]'), back, "the capsule never moves from under the pointer");
    await sleep(500);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-ol')`), false, "and stays closed under the resting pointer");
    // Pressed again where it is, it steps again.
    await mouse("mousePressed", back.x, back.y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", back.x, back.y, { button: "left", clickCount: 1 });
    await app.until(`(${PLACE})?.at === ${lit.lit - 1}`, 3_000);
    await sleep(900);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-ol')`), false, "a second press on back is no press on the mark");

    step("Step 4: kept open by a press, the Outline stays through a step");
    await mouse("mouseMoved", fig.x, fig.y);
    await mouse("mousePressed", fig.x, fig.y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", fig.x, fig.y, { button: "left", clickCount: 1 });
    await app.until(`document.querySelector('.th > .te-rail .te-trg').classList.contains('on')`, 3_000);
    await mouse("mouseMoved", back.x, back.y);
    await app.until(`!!document.querySelector('.th > .te-ol .te-row[data-lit]')`, 3_000);
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
    await mouse("mousePressed", back.x, back.y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", back.x, back.y, { button: "left", clickCount: 1 });
    await app.until(LANDED, 6_000);
    await sleep(500);
    assert.ok(await app.run(`!!document.querySelector('.th > .te-ol')`), "kept");
    await mouse("mouseMoved", fig.x, fig.y);
    await mouse("mousePressed", fig.x, fig.y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseReleased", fig.x, fig.y, { button: "left", clickCount: 1 });
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    await mouse("mouseMoved", 5, 5);
    await sleep(400);

    step("#49480: a drag from the mark runs through the rows; the thread waits, then goes to the one let go on");
    await mouse("mouseMoved", fig.x, fig.y);
    await sleep(900);
    const topD = await stands(app);
    const from = (await place()).at;
    await mouse("mousePressed", fig.x, fig.y, { button: "left", buttons: 1, clickCount: 1 });
    for (const dy of [-10, -26, -44, -56]) {
      await mouse("mouseMoved", fig.x, fig.y + dy, { button: "left", buttons: 1 });
      await sleep(40);
    }
    // The hand's last move said, not one before it: 56px up, less a mouse's 5px slop, is three rows of 18px (or 17).
    await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]') && (${PLACE})?.at === ${from - 3}`, 2_000);
    const mid = await app.run(`({ at: (${PLACE}).at, lit: Number(document.querySelector('.th > .te-ol .te-row[data-lit] .te-no').textContent) })`);
    assert.ok(mid.at < from && mid.at === mid.lit, `the capsule's name and the lit row go with the hand: ${J({ from, mid })}`);
    await stayed(app, topD, "the thread waits");
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
    await mouse("mouseReleased", fig.x, fig.y - 56, { button: "left", clickCount: 1 });
    await app.until(LANDED, 6_000);
    assert.equal((await place()).at, mid.at, "landed on the one let go on");
    await mouse("mouseMoved", 5, 5);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    // Only the click a drag ends in is spent: the keys' press after it opens the Outline, and again closes it.
    await app.run(`(document.querySelector('.th > .te-rail .te-trg').focus(), true)`);
    await key("Enter", 13, "\r");
    await app.until(`document.querySelector('.th > .te-rail .te-trg').classList.contains('on')`, 3_000);
    await key("Escape", 27);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("#49480: Escape gives a drag up: nothing moves");
    const stay = await stands(app);
    await mouse("mouseMoved", fig.x, fig.y);
    await mouse("mousePressed", fig.x, fig.y, { button: "left", buttons: 1, clickCount: 1 });
    await mouse("mouseMoved", fig.x, fig.y + 40, { button: "left", buttons: 1 });
    await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]')`, 2_000);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.th > .te-rail[data-scrub]')`, 2_000);
    await mouse("mouseMoved", 5, 5, { button: "left", buttons: 1 });
    await mouse("mouseReleased", 5, 5, { button: "left", clickCount: 1 });
    await sleep(500);
    await stayed(app, stay, "the thread stayed");
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    // Back at the live end, as it opened.
    await app.run(`(() => { const d = document.querySelector('.th .desk-dn'); if (d) d.click(); return true; })()`);
    await app.until(`!document.querySelector('.th .desk-dn')`, 8_000);
    await sleep(900);

    step("Step 4 P2-1: the capsule gone mid-drag (a narrower window) leaves no drag behind: back, it says where the reader is");
    const was = await place();
    assert.equal(was.at, was.of, `at the live end: ${J(was)}`);
    await mouse("mouseMoved", fig.x, fig.y);
    await mouse("mousePressed", fig.x, fig.y, { button: "left", buttons: 1, clickCount: 1 });
    for (const dy of [-20, -44, -60]) {
      await mouse("mouseMoved", fig.x, fig.y + dy, { button: "left", buttons: 1 });
      await sleep(40);
    }
    await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]')`, 2_000);
    assert.ok((await place()).at < was.at, "dragged off the last");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`!document.querySelector('.th > .te-rail')`, 5_000);
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-ol, .th > .te-ol-scrim')`), false, "what the drag opened never stays as a cover over the pane");
    await mouse("mouseReleased", 5, 5, { button: "left", clickCount: 1 });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`!!document.querySelector('.th > .te-rail')`, 5_000);
    await sleep(900);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-rail[data-scrub]')`), false, "no drag left");
    assert.deepEqual(await place(), was, "the capsule is at the reader's own landmark");
    await mouse("mouseMoved", fig.x, fig.y);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`, 3_000);
    assert.equal(await app.run(`document.querySelector('.th > .te-ol .te-row[data-lit]') === null`), true, "no row lit by a drag that is over");
    await mouse("mouseMoved", 5, 5);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("P2-2: held at the live end, a jump to the last ask already in sight lets go of nothing (no Jump to latest)");
    assert.equal(await app.run(`!!document.querySelector('.th .desk-dn')`), false, "held at the end as it opens");
    await app.run(`document.querySelector('.th > .te-rail .te-trg').click()`);
    await app.until(`!!document.querySelector('.th > .te-ol')`, 5_000);
    await app.run(`[...document.querySelectorAll('.th > .te-ol .te-pill')].find((p) => p.textContent.startsWith('Asks')).click()`);
    await sleep(200);
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), [...document.querySelectorAll('.th > .te-ol .te-row')].pop().click(), true)`);
    const atEnd = await app.until(LANDED, 6_000);
    assert.ok(atEnd.ask?.startsWith("ask:") && atEnd.atEnd, `the last ask, at the end: ${J(atEnd)}`);
    await sleep(400);
    assert.equal(await app.run(`!!document.querySelector('.th .desk-dn')`), false, "still held at the live end");
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("from the thread's end, Ctrl+↑ hops up landmark by landmark, each landing under the pane's top");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const firstPrompt = PROMPTS[0];
    const drawnAtEnd = await app.run(`[...document.querySelectorAll('.th .msgs > article.me')].some((a) => a.textContent.includes(${J(firstPrompt)}))`);
    console.log(`the first prompt drawn at the end: ${drawnAtEnd} (virtual.ts draws only the turns near the screen)`);
    const landings = [];
    for (let i = 0; i < 40; i++) {
      const at = await hopped(app, -1);
      if (!at) break;
      landings.push(at);
      assert.ok((at.top >= -2 && at.top <= 140) || at.atEnd, `landed under the pane's top: ${J(at)}`);
      if (at.text.includes(firstPrompt)) break;
      await sleep(150);
    }
    console.log(`landed ${landings.length} times: ${J(landings.map((l) => l.k ?? l.ask ?? l.deliverable))}`);
    assert.ok(landings.length >= 6, `hopped through the landmarks: ${J(landings)}`);
    assert.ok(landings.some((l) => l.ask) || landings.some((l) => l.deliverable), `asks and deliverables are landmarks too: ${J(landings)}`);
    assert.ok(landings.at(-1).text.includes(firstPrompt), `reached the first prompt: ${J(landings.at(-1))}`);

    step("at the first landmark Ctrl+↑ stays: no wrap to the end");
    const top0 = await app.run(`Math.round(document.querySelector('.th .msgs').scrollTop)`);
    const top0Stood = await stands(app);
    assert.equal(await hopped(app, -1), null, "nothing landed");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.th > .te-rail .te-step')].map((b) => b.getAttribute('aria-disabled'))`), ["true", null], "the capsule's step back has nowhere to go");
    assert.equal((await place()).at, 1);
    const first = await misdrawn(app, false);
    assert.deepEqual(first.bad, [], `the line before the first dims: ${J(first)}`);
    await stayed(app, top0Stood, "the pane stayed");

    step("Ctrl+↓ goes on to the next one");
    const down = await hopped(app, 1);
    assert.ok(down && !down.text.includes(firstPrompt), `the next landmark: ${J(down)}`);
    assert.ok(down.scrollTop > top0, "further down");
    // R2-1: a landing down is held under the pane's top as a landing up is, or rests at the live end.
    assert.ok((down.top >= -2 && down.top <= 140) || down.atEnd, `⌘↓ lands under the pane's top: ${J(down)}`);

    step("the rail's trigger opens the Turn Outline beside it; Asks filters; a row jumps to its ask");
    await app.run(`document.querySelector('.th > .te-rail .te-trg').click()`);
    await app.until(`(() => { const o = document.querySelector('.th > .te-ol'); return o?.dataset.mode === 'pop' && o.getAnimations().every((a) => a.playState === 'finished'); })()`, 5_000);
    const ol = await app.run(`(() => { const o = document.querySelector('.th > .te-ol'); const r = o.getBoundingClientRect(); const rail = document.querySelector('.th > .te-rail').getBoundingClientRect(); return { right: Math.round(r.right), railLeft: Math.round(rail.left), rows: o.querySelectorAll('.te-row').length, current: o.querySelector('.te-row[aria-current=location]')?.textContent ?? null, pills: [...o.querySelectorAll('.te-pill')].map((p) => [...p.children].map((c) => c.textContent.trim()).join(' ')), focus: document.activeElement?.classList.contains('te-row') ?? false, text: o.innerText }; })()`);
    console.log(`outline ${J({ ...ol, text: undefined })}`);
    // itm_01MAE6DC: every kind and its count in one row, nothing cut and no fade over the last count. Then the same row
    // with two 3-digit counts (a thread of 120 prompts), on a copy beside it (the live pills left untouched).
    const strip = await app.run(`(() => { const o = document.querySelector('.th > .te-ol'); const s = o.querySelector('.te-fl'); const at = (x) => ({ stripX: x.scrollWidth - x.clientWidth, client: x.clientWidth, scroll: x.scrollWidth }); const now = { ...at(s), w: Math.round(o.getBoundingClientRect().width), mask: getComputedStyle(s).maskImage }; const c = s.cloneNode(true); c.setAttribute('aria-hidden', 'true'); const n = ['150', '120', '15', '15']; c.querySelectorAll('.te-pill-n').forEach((x, i) => { x.textContent = n[i] ?? '18'; }); s.after(c); const big = { ...at(c), labels: [...c.querySelectorAll('.te-pill')].map((p) => p.innerText.replace(/\\s+/g, ' ').trim()) }; c.remove(); return { now, big }; })()`);
    console.log(`outline filter ${J(strip)}`);
    assert.equal(strip.now.stripX, 0, `the filter's row cut: ${J(strip.now)}`);
    assert.ok(strip.now.mask === "none" || strip.now.mask === "", `no fade over the last count: ${J(strip.now)}`);
    assert.equal(strip.big.stripX, 0, `two 3-digit counts cut the row: ${J(strip.big)}`);
    // #49627: the reader's row off the list's foot. Round 2: one grid, every edge of it.
    const popF = await app.run(FACTS);
    console.log(`outline grid pop ${J({ curGap: popF.outline.curGap, grid: popF.outline.grid })}`);
    assert.ok(popF.outline.curGap === null || popF.outline.curGap >= 8, `the reader's row off the foot: ${J(popF.outline.curGap)}`);
    assert.deepEqual(checkGrid(popF), []);
    assert.equal(popF.drawn.left - popF.outline.right, 8, "8px from the capsule as drawn");
    assert.ok(ol.right <= ol.railLeft, `at the rail's inline start: ${J(ol)}`);
    assert.ok(ol.rows >= 8, J(ol));
    assert.ok(ol.current, "the row where the reader is");
    assert.ok(ol.focus, "the focus on a row");
    assert.ok(ol.pills.some((p) => /^All \d+$/.test(p)) && ol.pills.some((p) => /^Prompts \d+$/.test(p)) && ol.pills.some((p) => /^Asks \d+$/.test(p)), J(ol.pills));
    assert.doesNotMatch(ol.text, RAW_ID);
    assert.doesNotMatch(ol.text, /·/);
    await app.run(`[...document.querySelectorAll('.th > .te-ol .te-pill')].find((p) => p.textContent.startsWith('Asks')).click()`);
    await sleep(200);
    const askRows = await app.run(`[...document.querySelectorAll('.th > .te-ol .te-row')].map((r) => r.dataset.kind)`);
    assert.ok(askRows.length >= 2 && askRows.every((k) => k === "ask"), J(askRows));
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), document.querySelector('.th > .te-ol .te-row').click(), true)`);
    const atAsk = await app.until(LANDED, 6_000);
    assert.ok(atAsk.ask?.startsWith("ask:"), `an ask's card: ${J(atAsk)}`);
    assert.ok(await app.run(`!!document.querySelector('.th > .te-ol')`), "beside the rail the Outline stays for the next");

    step("Wave N13 follow-up Fix 1: the chosen pill keyboard-focused keeps its deeper fill; one not chosen takes the faint one");
    const onPill = await focusedFill(app, `.th > .te-ol .te-pill[aria-pressed="true"]`);
    const offPill = await focusedFill(app, `.th > .te-ol .te-pill[aria-pressed="false"]`);
    console.log(`focused pills ${J({ onPill, offPill })}`);
    assert.equal(onPill.pressed, "true");
    assert.ok(onPill.visible && offPill.visible, `both :focus-visible: ${J({ onPill, offPill })}`);
    assert.ok(Math.abs(onPill.alpha - 0.15) < 0.015, `the chosen pill's 9%, 15% with the keys on it: ${J(onPill)}`);
    assert.ok(Math.abs(offPill.alpha - 0.05) < 0.015, `a pill not chosen, 5%: ${J(offPill)}`);
    assert.ok(onPill.alpha > offPill.alpha, `deeper when chosen: ${J({ onPill, offPill })}`);
    for (const p of [onPill, offPill]) assert.ok(p.outline === "none" || p.outline === "", `no ring: ${J(p)}`);

    step("Wave N13 follow-up Fix 3: the Outline beside the rail (pop) leaves Ctrl+↓ / Ctrl+↑ to the hop, in its filter");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const popDown = await hopped(app, 1);
    assert.ok(popDown?.ask?.startsWith("ask:"), `Ctrl+↓ hops to the next ask, the Outline open beside: ${J(popDown)}`);
    assert.notEqual(popDown.ask, atAsk.ask, "onward");
    await sleep(200);
    const popUp = await hopped(app, -1);
    assert.ok(popUp?.ask === atAsk.ask, `Ctrl+↑ back to the first ask: ${J({ popUp, atAsk })}`);
    assert.ok(await app.run(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`), "the Outline stays beside");

    step("Escape closes the Outline and the focus goes back to the trigger");
    await app.run(`document.querySelector('.th > .te-ol .te-row').focus()`);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    assert.equal(await app.run(`document.activeElement?.classList.contains('te-trg')`), true);

    step("Deliverables and files: beside the pane, the lineage stepped aside, filters by kind");
    await app.run(`document.querySelector('.thh .te-ab').click()`);
    await app.until(`document.querySelector('.th > .lnp.te-assets')?.dataset.mode === 'beside'`, 5_000);
    const d = await app.run(`(() => { const a = document.querySelector('.th > .lnp.te-assets'); return { lin: document.querySelector('.th.pane').dataset.lin, rows: [...a.querySelectorAll('.te-r')].map((r) => ({ cat: r.dataset.category, name: r.querySelector('.te-rn').textContent, meta: r.querySelector('.te-rm').textContent })), pills: [...a.querySelectorAll('.te-pill')].map((p) => [...p.children].map((c) => c.textContent.trim()).join(' ')), field: !!a.querySelector('.te-q'), pressed: document.querySelector('.thh .te-ab').getAttribute('aria-pressed'), focus: document.activeElement?.classList.contains('te-t') ?? false, text: a.innerText, labels: [...a.querySelectorAll('[aria-label]')].map((x) => x.getAttribute('aria-label')).join(' ') }; })()`);
    console.log(`drawer ${J({ ...d, text: undefined, labels: undefined })}`);
    assert.equal(d.lin, "beside");
    assert.equal(d.pressed, "true");
    assert.ok(d.focus, "the focus on the drawer's title");
    for (const cat of ["deliverable", "chart", "pdf", "image"]) assert.ok(d.rows.some((r) => r.cat === cat), `a ${cat}: ${J(d.rows)}`);
    for (const n of ["Budget plan.md", "Launch brief.md", "Orders by day", "Slowest routes", "Venue photo.png", "Venue contract.pdf"]) assert.ok(d.rows.some((r) => r.name === n), `${n}: ${J(d.rows)}`);
    assert.ok(d.field, "a filter field from 8 items");
    assert.doesNotMatch(d.text + d.labels, RAW_ID);
    assert.doesNotMatch(d.text + d.labels, /·/);
    assert.equal(await app.run(`!!document.querySelector('.th > .lnp:not(.te-assets)')`), false, "the lineage stepped aside");
    await app.run(`[...document.querySelectorAll('.th > .te-assets .te-pill')].find((p) => p.textContent.startsWith('Charts')).click()`);
    await sleep(200);
    const charts = await app.run(`[...document.querySelectorAll('.th > .te-assets .te-r')].map((r) => r.dataset.category)`);
    assert.ok(charts.length >= 3 && charts.every((c) => c === "chart"), J(charts));

    step("a chart's row goes to the chart in its turn; the drawer stays beside");
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), [...document.querySelectorAll('.th > .te-assets .te-rb')].find((b) => b.textContent.includes('Orders by day')).click(), true)`);
    const atChart = await app.until(`(() => { const l = ${LANDED}; return l && (l.label === 'Orders by day' || l.text.includes('Orders by day')) ? l : null; })()`, 8_000);
    assert.ok((atChart.top >= -2 && atChart.top <= 140) || atChart.atEnd, J(atChart));
    assert.ok(await app.run(`!!document.querySelector('.th > .te-assets')`), "still beside");

    step("Wave N13 follow-up 2 Fix 4: the drawer beside the pane leaves Ctrl+↑ to the hop, the focus on the page itself");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    assert.equal(await app.run(`document.activeElement === document.body`), true, "the focus on <body>");
    const besideHop = await hopped(app, -1);
    assert.ok(besideHop && ((besideHop.top >= -2 && besideHop.top <= 140) || besideHop.atEnd), `Ctrl+↑ hops with the drawer beside: ${J(besideHop)}`);
    assert.ok(await app.run(`document.querySelector('.th > .lnp.te-assets')?.dataset.mode === 'beside'`), "the drawer stays beside");

    step("the Lineage control takes the region back from the drawer");
    await app.run(`document.querySelector('.thh .lnc').click()`);
    await app.until(`!document.querySelector('.th > .te-assets')`, 5_000);
    assert.equal(await app.run(`document.querySelector('.thh .te-ab').getAttribute('aria-pressed')`), "false");
    await app.run(`document.querySelector('.thh .lnc').getAttribute('aria-pressed') === 'true' && document.querySelector('.thh .lnc').click()`);
    await sleep(300);

    step("P2-3: with the focus in the side region, Ctrl+↑ is the panel's, never a hop");
    await app.run(`document.querySelector('.thh .te-ab').click()`);
    await app.until(`document.querySelector('.th > .lnp.te-assets')?.dataset.mode === 'beside'`, 5_000);
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), document.querySelector('.th > .te-assets .te-rb').focus(), true)`);
    const scrolled = await stands(app);
    await hop(app, -1);
    await sleep(900);
    assert.equal(await app.run(`!!document.querySelector('.th .msgs [data-te-landed]')`), false, "no landing");
    await stayed(app, scrolled, "the pane stayed");

    step("a deliverable's row opens it beside the thread; the drawer steps aside");
    await app.run(`[...document.querySelectorAll('.th > .te-assets .te-rb')].find((b) => b.textContent.includes('Budget plan.md')).click()`);
    await app.until(`!!document.querySelector('.th > .dlp')`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-assets')`), false, "stepped aside for the file");

    step("P2-4: Lineage pressed with the file beside closes the drawer for good: it never comes back once the file goes");
    await app.run(`document.querySelector('.thh .lnc').click()`);
    await app.until(`!document.querySelector('.th > .dlp')`, 15_000);
    await sleep(500);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-assets')`), false, "the drawer stays closed");
    assert.equal(await app.run(`document.querySelector('.thh .te-ab').getAttribute('aria-pressed')`), "false");

    step("Wave N13 follow-up 3 N2: two threads side by side; Ctrl+↑ with the focus on <body> hops the active pane only");
    const w2 = await light;
    assert.equal(w2.project, w.project, "both threads in one project");
    console.log(`seeded the second ${J(w2)}`);
    await app.until(`!!globalThis.__pill?.split`, 10_000);
    assert.equal(await app.run(`__pill.split.open(${J(w2.thread)}, ${J(w2.project)})`), true, "the split opens");
    const PRIMARY = ".app.r27>.th.pane[data-split-role=primary]";
    const SECONDARY = ".app.r27>.th.pane[data-split-role=secondary]";
    await app.until(`!!document.querySelector(${J(PRIMARY)} + ' .msgs > article.ag') && !!document.querySelector(${J(SECONDARY)} + ' .msgs > article.ag') && ${held(w2.thread)} && !${held(w2.thread)}.loading`, 30_000);
    // The light thread has no files, so no Deliverables and files control: its head and its three prompts drawn.
    await app.until(`!!document.querySelector(${J(SECONDARY)} + ' .thh') && document.querySelectorAll(${J(SECONDARY)} + ' .msgs > article.me').length >= 3`, 15_000);
    await sleep(1_200);
    // Each at its end: a landmark above it to land on.
    for (const pane of [PRIMARY, SECONDARY]) await app.run(`(() => { const m = document.querySelector(${J(pane)} + ' .msgs'); m.scrollTop = m.scrollHeight; return true; })()`);
    await sleep(900);
    const paneTop = (pane) => app.run(`Math.round(document.querySelector(${J(pane)} + ' .msgs').scrollTop)`);
    const paneLanded = (pane) => app.run(`!!document.querySelector(${J(pane)} + ' .msgs [data-te-landed]')`);
    // A press on the pane's bar, on its project's name (never its controls: Switch thread, Swap, Detach, Close).
    const activate = async (pane, role) => {
      const at = await app.run(`(() => { const b = document.querySelector(${J(pane)} + ' .sp-bar .sp-lbl').getBoundingClientRect(); return { x: b.left + Math.min(24, b.width / 2), y: b.top + b.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", clickCount: 1 });
      await app.until(`document.querySelector('.sp-bar[data-active]')?.dataset.role === ${J(role)} && !!document.querySelector(${J(pane)} + ' .msgs')`, 5_000);
      await sleep(300);
    };
    /** What both panes hold, said when a landing does not come. */
    const splitState = () =>
      app.run(`(() => { const one = (sel) => { const p = document.querySelector(sel); if (!p) return null; const m = p.querySelector('.msgs'); return { top: m && Math.round(m.scrollTop), end: m && Math.round(m.scrollHeight - m.clientHeight), lin: p.querySelector(':scope > .lnp')?.dataset.mode ?? null, dlp: p.querySelector(':scope > .dlp')?.dataset.mode ?? null, ssp: !!p.querySelector('.ssp-big'), place: p.querySelector('.te-trg')?.getAttribute('aria-label') ?? null, w: Math.round(p.getBoundingClientRect().width) }; }; return { active: document.querySelector('.sp-bar[data-active]')?.dataset.role ?? null, focus: document.activeElement === document.body ? 'body' : (document.activeElement?.className || document.activeElement?.tagName), modal: !!document.querySelector('[data-slot=menu-content]:popover-open, [role="dialog"][aria-modal="true"], dialog[open]'), picker: !!document.querySelector('.sp-pop, .sp-pick-slot'), primary: one(${J(PRIMARY)}), secondary: one(${J(SECONDARY)}) }; })()`);
    for (const [on, off, role] of [
      [PRIMARY, SECONDARY, "primary"],
      [SECONDARY, PRIMARY, "secondary"],
    ]) {
      await activate(on, role);
      await app.run(`(document.querySelectorAll('.th .msgs [data-te-landed]').forEach((e) => e.removeAttribute('data-te-landed')), document.activeElement?.blur?.(), true)`);
      assert.equal(await app.run(`document.activeElement === document.body`), true, `the focus on <body> (${role} active)`);
      const [onTop, offStood] = [await paneTop(on), await stands(app, off)];
      await hop(app, -1);
      await app.until(`!!document.querySelector(${J(on)} + ' .msgs [data-te-landed]')`, 6_000).catch(async (e) => {
        console.log(`split state, ${role} active, no landing: ${J(await splitState())}`);
        throw e;
      });
      await sleep(600);
      const moved = (await paneTop(on)) !== onTop;
      const atEnd = await app.run(`(() => { const m = document.querySelector(${J(on)} + ' .msgs'); return m.scrollHeight - m.scrollTop - m.clientHeight < 2; })()`);
      assert.ok(moved || atEnd, `the ${role} pane hopped: ${J({ onTop, now: await paneTop(on) })}`);
      assert.equal(await paneLanded(off), false, `the idle pane never lands (${role} active)`);
      await stayed(app, offStood, `the idle pane stays (${role} active)`, off);
    }
    await app.run(`(__pill.split.close(), true)`);
    await app.until(`!document.querySelector(${J(SECONDARY)})`, 5_000);

    const errors = app.said.filter((s) => s.level === "error").map((s) => s.text.slice(0, 300));
    if (errors.length) console.log(`the page said: ${J(errors.slice(0, 10))}`);
    assert.deepEqual(errors.filter((e) => /te-|TurnScrubber|ThreadAssets|turnScrubber|threadAssets/.test(e)), [], "no error from the new parts");
  } finally {
    await app.close();
  }
});

test("an upright tablet and a phone: no rail; More's Turn outline over the pane or from the foot; the drawer over it, 44px throughout", SHORT, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.listen();
    const w = await seeded(app);

    step("a narrow window under a mouse (560): the Outline from the foot on its one grid, Close's glyph too");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 560, height: 900, deviceScaleFactor: 0, mobile: false });
    await reload(app);
    await openThread(app, w.project, w.thread);
    await more(app);
    await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'sheet' && Math.abs(document.querySelector('.th > .te-ol').getBoundingClientRect().bottom - innerHeight) <= 1`, 5_000);
    const win = await app.run(FACTS);
    console.log(`outline narrow window ${J({ pointer: win.pointer, rows: win.outline.rows[0], grid: win.outline.grid })}`);
    assert.equal(win.pointer, "fine");
    assert.notEqual(win.outline.grid.close, null, "a Close drawn");
    assert.deepEqual(checkGrid(win), []);

    step("an iPad upright (834, a finger): no rail; the hardware keyboard still hops");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 2, mobile: false });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await reload(app);
    await openThread(app, w.project, w.thread);
    const t0 = await app.run(FACTS);
    assert.equal(t0.rail, null, `no rail on a narrow pane: ${J(t0.pane)}`);
    assert.ok(t0.button.w >= 44 && t0.button.h >= 44, `the head's control: ${J(t0.button)}`);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const hopT = await hopped(app, -1);
    assert.ok(hopT && ((hopT.top >= -2 && hopT.top <= 140) || hopT.atEnd), `Ctrl+↑ hops here too: ${J(hopT)}`);

    step("More offers Turn outline; it lies over the pane with a scrim, 44px rows; a row jumps and closes it");
    await more(app);
    const items = await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].map((m) => m.textContent.trim())`);
    assert.ok(items.some((t) => t.startsWith("Turn outline")), J(items));
    await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'over'`, 5_000);
    const tol = await app.run(FACTS);
    assert.ok(tol.outline.scrim, "a scrim");
    assert.ok(tol.outline.rows.every((h) => h >= 44), J(tol.outline.rows));
    assert.ok(tol.outline.pills.every((h) => h >= 44), J(tol.outline.pills));
    // itm_01MAE6DC: over the pane too, every kind and its count in one row (384px under a finger), no fade on the last.
    assert.equal(tol.outline.w, 384, `the Outline over the pane: ${J(tol.outline.w)}`);
    assert.equal(tol.outline.stripX, 0, `the filter's row cut over the pane: ${J({ strip: tol.outline.strip, labels: tol.outline.labels })}`);
    assert.ok(tol.outline.strip.mask === "none" || tol.outline.strip.mask === "", `no fade over the last count: ${J(tol.outline.strip)}`);
    assert.deepEqual(checkGrid(tol), []);

    step("Wave N13 follow-up Fix 3: the Outline over the pane (behind its scrim) has the keys: Ctrl+↑ lands nowhere");
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), document.activeElement?.blur?.(), true)`);
    const overTop = await stands(app);
    await hop(app, -1);
    await sleep(900);
    assert.equal(await app.run(`!!document.querySelector('.th .msgs [data-te-landed]')`), false, "no landing behind the Outline");
    await stayed(app, overTop, "the pane stayed");
    assert.ok(await app.run(`document.querySelector('.th > .te-ol')?.dataset.mode === 'over'`), "the Outline still open");
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), document.querySelector('.th > .te-ol .te-row').click(), true)`);
    await app.until(LANDED, 6_000);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("the drawer over the pane with a scrim; Escape closes it, the focus back on its control");
    await app.run(`document.querySelector('.thh .te-ab').click()`);
    await app.until(`document.querySelector('.th > .te-assets')?.dataset.mode === 'over'`, 5_000);
    const ta = await app.run(FACTS);
    assert.ok(ta.assets.scrim, "a scrim");
    assert.ok(ta.assets.rows.every((h) => h >= 44), J(ta.assets.rows));
    assert.ok(ta.assets.jumps.every(([x, y]) => x >= 44 && y >= 44), J(ta.assets.jumps));
    assert.ok(ta.assets.pills.every((h) => h >= 38), J(ta.assets.pills));
    assert.equal(ta.assets.stripY, 0, "the pills never scroll up and down");

    step("Wave N13 follow-up 2 Fix 4: the drawer over the pane (behind its scrim) has the keys, the focus on <body> too");
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), document.activeElement?.blur?.(), true)`);
    assert.equal(await app.run(`document.activeElement === document.body`), true, "the focus on <body>, as a tap that focuses nothing leaves it");
    const assetsTop = await stands(app);
    for (const dir of [-1, 1]) {
      await hop(app, dir);
      await sleep(900);
      assert.equal(await app.run(`!!document.querySelector('.th .msgs [data-te-landed]')`), false, `no landing behind the drawer (${dir < 0 ? "Ctrl+↑" : "Ctrl+↓"})`);
      await stayed(app, assetsTop, "the pane stayed");
    }
    assert.ok(await app.run(`document.querySelector('.th > .te-assets')?.dataset.mode === 'over'`), "the drawer still open");
    await app.run(`(document.querySelector('.th > .te-assets .te-t')?.focus({ preventScroll: true }), true)`);
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.until(`!document.querySelector('.th > .te-assets')`, 3_000);
    assert.equal(await app.run(`document.activeElement?.classList.contains('te-ab')`), true);

    step("Wave N13 follow-up 3 N1: the lineage over the pane (behind its scrim) has the keys, the focus on <body>");
    await app.run(`document.querySelector('.thh .lnc').click()`);
    await app.until(`document.querySelector('.th > .lnp:not(.te-assets):not(.tf-frame)')?.dataset.mode === 'over' && !!document.querySelector('.th > .lnp-scrim:not(.dlp-scrim):not(.tf-scrim):not(.te-scrim)')`, 5_000);
    await heldBehind(app, "the lineage over");
    assert.equal(await app.run(`document.querySelector('.th > .lnp:not(.te-assets):not(.tf-frame)')?.dataset.mode`), "over", "the lineage still open");
    await app.run(`document.querySelector('.th > .lnp-scrim:not(.dlp-scrim):not(.tf-scrim):not(.te-scrim)').click()`);
    await app.until(`!document.querySelector('.th > .lnp:not(.te-assets):not(.tf-frame)')`, 3_000);

    step("Wave N13 follow-up 3 N1: a file over the pane (behind its scrim) has the keys, the focus on <body>");
    assert.equal(await app.run(`__pill.split.beside(${J(w.thread)}, 'harbor-notes.txt', 'Harbor notes')`), true);
    await app.until(`document.querySelector('.th > .dlp')?.dataset.mode === 'over' && !!document.querySelector('.th > .dlp-scrim')`, 10_000);
    await heldBehind(app, "the file over");
    assert.equal(await app.run(`document.querySelector('.th > .dlp')?.dataset.mode`), "over", "the file still open");
    await app.run(`document.querySelector('.th > .dlp-scrim').click()`);
    await app.until(`!document.querySelector('.th > .dlp')`, 5_000);
    assert.equal(await app.run(`__pill.split.besideOf(${J(w.thread)})`), false, "the file closed");

    step("Wave N13 follow-up 3 N1: Find's linked results over the pane (behind their scrim) have the keys, the focus on <body>");
    await app.run(`(() => { const b = [...document.querySelectorAll('.th .tf-open')].find((e) => e.offsetParent !== null); if (b) b.click(); else document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`[...document.querySelectorAll('.tf-in')].some((e) => e.offsetParent !== null)`, 10_000);
    await app.run(`(() => { const i = [...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null); i.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'launch'); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.run(`(() => { const b = [...document.querySelectorAll('.tf-opts .tf-t[aria-pressed]')].find((e) => e.offsetParent !== null && e.textContent.trim() === 'Include linked'); if (!b) throw new Error('no Include linked'); b.click(); return true; })()`);
    await app.until(`document.querySelector('.th > .lnp.tf-frame')?.dataset.mode === 'over' && !!document.querySelector('.th > .tf-scrim')`, 10_000);
    // Find goes to its matches on its own as they come: the pane let settle before the keys are pressed.
    await settled(app);
    await heldBehind(app, "Find's linked results over");
    assert.equal(await app.run(`document.querySelector('.th > .lnp.tf-frame')?.dataset.mode`), "over", "the linked results still open");
    await app.run(`document.querySelector('.th > .tf-scrim').click()`);
    await app.until(`!document.querySelector('.th > .lnp.tf-frame')`, 5_000);
    await app.run(`(() => { const i = [...document.querySelectorAll('.tf-in')].find((e) => e.offsetParent !== null); i?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); return true; })()`);
    await app.until(`![...document.querySelectorAll('.tf-in')].some((e) => e.offsetParent !== null)`, 5_000).catch(() => console.log("the Find bar stayed open; the phone's reload closes it"));

    step("#49480: an iPad on its side, the sidebar folded: the capsule under a finger, 44px each part; dragged, it goes where it is let go and the Outline with it");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1194, height: 834, deviceScaleFactor: 2, mobile: false });
    await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
    await reload(app);
    await openThread(app, w.project, w.thread);
    const l0 = await app.run(FACTS);
    assert.ok(l0.rail && l0.parts.length === 3 && l0.parts.every((p) => p.w >= 44 && p.h >= 44), J(l0.parts));
    assert.deepEqual([l0.drawn.w, l0.drawn.h], [22, 72], "drawn smaller than it is pressed");
    const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
    const tx = l0.trigger.left + l0.trigger.w / 2;
    const ty = l0.trigger.top + l0.trigger.h / 2;
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
    await touch("touchStart", tx, ty);
    for (const dy of [-10, -26, -44, -56]) {
      await touch("touchMove", tx, ty + dy);
      await sleep(40);
    }
    // Read once the finger's last move is said, never at the one before it: its 44px is two rows up, its 56px three (less
    // a finger's 10px slop, 18px or 17 a row). Read too soon it said 12, and the finger let go on 11 (#67506).
    const under = l0.place.at - 3;
    await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]') && (${PLACE})?.at === ${under} && Number(document.querySelector('.th > .te-ol .te-row[data-lit] .te-no')?.textContent) === ${under}`, 3_000);
    const held1 = (await app.run(FACTS)).outline;
    console.log(`outline under a drag ${J({ h: held1.h, list: held1.list, cut: held1.cut })}`);
    assert.ok(held1.list.past > 0, `a list longer than it is tall: ${J(held1.list)}`);
    assert.deepEqual(held1.cut, [], "no row cut at either end of the list");
    const row = await app.run(`document.querySelector('.th > .te-ol .te-row[data-lit]').title`);
    await touch("touchEnd");
    const land1 = await app.until(LANDED, 6_000);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    const let1 = await app.run(PLACE);
    // The end let go of, earlier turns are read in ahead of the reader (autoMore.ts) and number every row anew: the row let
    // go on is told by its words, and by how many are after it.
    assert.ok(land1.text.includes(row), `landed on the row the finger let go on: ${J({ row, land1 })}`);
    assert.equal(let1.of - let1.at, l0.place.of - under, `landed where the finger let go: ${J({ let1, under, from: l0.place })}`);
    // A tap keeps the Outline open, its rows a finger's; a tap again closes it.
    const tap = async () => { await touch("touchStart", tx, ty); await touch("touchEnd"); };
    await sleep(200);
    await tap();
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`, 3_000);
    await sleep(500);
    assert.ok((await app.run(FACTS)).outline.rows.every((h) => h >= 44));
    assert.ok(await app.run(`!!document.querySelector('.th > .te-ol')`), "kept");
    await tap();
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("Step 4 P2-2: a tap whose finger wanders 8px or 14px is still a tap: the Outline opens and stays, the thread left be");
    const stood = await stands(app);
    // Told to the capsule as a finger's own pointer events: the browser holds back a real finger's first 15px.
    const wander = (dys) => app.run(`(() => { const t = document.querySelector('.th > .te-rail .te-trg'); t.setPointerCapture = () => {}; const say = (type, dy) => t.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 77, pointerType: 'touch', isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons: type === 'pointerup' ? 0 : 1, clientX: ${tx}, clientY: ${ty} + dy })); say('pointerdown', 0); for (const dy of ${J(dys)}) say('pointermove', dy); globalThis.__up = () => say('pointerup', ${dys.at(-1)}); return true; })()`);
    await wander([-4, -8]);
    await sleep(100);
    assert.equal(await app.run(`!!document.querySelector('.th > .te-rail[data-scrub]')`), false, "8px is no drag under a finger");
    // Its click is the browser's to send: a press of the mark, as ever.
    await app.run(`(__up(), document.querySelector('.th > .te-rail .te-trg').click(), true)`);
    await app.until(`document.querySelector('.th > .te-rail .te-trg').classList.contains('on')`, 3_000);
    await tap();
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    await sleep(200);
    await wander([-6, -11, -14]);
    await sleep(100);
    await app.run(`(__up(), true)`);
    await app.until(`document.querySelector('.th > .te-rail .te-trg').classList.contains('on') && !document.querySelector('.th > .te-rail[data-scrub]')`, 3_000);
    await sleep(500);
    assert.ok(await app.run(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`), "kept open");
    await stayed(app, stood, "the thread stayed");
    await tap();
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("a finger that sets off down and turns back to where it pressed is a tap; the click it ends in is spent however late, the keys' never");
    await sleep(200);
    await wander([6, 14, 0]);
    await sleep(100);
    await app.run(`(__up(), true)`);
    await app.until(`document.querySelector('.th > .te-rail .te-trg').classList.contains('on') && !document.querySelector('.th > .te-rail[data-scrub]')`, 3_000);
    await sleep(400);
    const click = (detail) => app.run(`(document.querySelector('.th > .te-rail .te-trg').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: ${detail} })), true)`);
    await click(1);
    await sleep(400);
    assert.ok(await app.run(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`), "still open 400ms on");
    await stayed(app, stood, "the thread stayed");
    await tap();
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    await sleep(200);
    await wander([6, 14, 0]);
    await app.run(`(__up(), true)`);
    await app.until(`document.querySelector('.th > .te-rail .te-trg').classList.contains('on')`, 3_000);
    await click(0);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);

    step("Step 4: a drag the system takes away (pointercancel) goes nowhere, and what it opened goes");
    await sleep(200);
    await app.run(`(delete document.querySelector('.th > .te-rail .te-trg').setPointerCapture, document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
    await touch("touchStart", tx, ty);
    for (const dy of [-10, -30, -56]) {
      await touch("touchMove", tx, ty + dy);
      await sleep(40);
    }
    await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]')`, 3_000);
    await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
    await app.until(`!document.querySelector('.th > .te-rail[data-scrub]') && !document.querySelector('.th > .te-ol')`, 3_000);
    await sleep(600);
    assert.equal(await app.run(`!!document.querySelector('.th .msgs [data-te-landed]')`), false, "no landing");
    await stayed(app, stood, "the thread stayed");
    const clearT = await misdrawn(app, true);
    console.log(`the mark under a finger ${J(clearT)}`);
    assert.deepEqual(clearT.bad, []);
    await app.run(`(localStorage.removeItem("pill.sidebar.collapsed.v1"), true)`);

    step("a phone (390, a finger): no rail; both as sheets from the foot, clear of the home bar");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await reload(app);
    await openThread(app, w.project, w.thread);
    const p0 = await app.run(FACTS);
    assert.equal(p0.rail, null);
    assert.ok(p0.button.w >= 44 && p0.button.h >= 44 && p0.button.right <= p0.vw, `the head's control: ${J(p0.button)}`);
    assert.ok(p0.title.w >= 40, `the title keeps its room: ${J(p0.title)}`);
    await more(app);
    await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'sheet'`, 5_000);
    // It rises from the foot: measured once it has.
    await app.until(`Math.abs(document.querySelector('.th > .te-ol').getBoundingClientRect().bottom - innerHeight) <= 1`, 3_000);
    const pol = await app.run(FACTS);
    assert.ok(Math.abs(pol.outline.bottom - pol.vh) <= 1, `from the foot: ${J(pol.outline)}`);
    assert.ok(pol.outline.rows.every((h) => h >= 44), J(pol.outline.rows));
    // From the foot too: the reader's row off the list's foot, every kind in one row, one grid.
    assert.ok(pol.outline.curGap === null || pol.outline.curGap >= 8, `the reader's row off the foot: ${J(pol.outline.curGap)}`);
    assert.equal(pol.outline.stripX, 0, J(pol.outline.strip));
    assert.deepEqual(checkGrid(pol), []);
    // A 360px phone with a thread of 120 prompts (150/120/15/15, on a copy of the row): the last count read in full.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 360, height: 800, deviceScaleFactor: 0, mobile: true });
    await sleep(600);
    const narrow = await app.run(`(() => { const o = document.querySelector('.th > .te-ol'); const s = o.querySelector('.te-fl'); const c = s.cloneNode(true); c.setAttribute('aria-hidden', 'true'); const n = ['150', '120', '15', '15']; c.querySelectorAll('.te-pill-n').forEach((x, i) => { x.textContent = n[i] ?? '15'; }); s.after(c); const last = [...c.querySelectorAll('.te-pill-n')].pop(); const g = document.createRange(); g.selectNodeContents(last); const out = { vw: innerWidth, mode: o.dataset.mode, stripX: c.scrollWidth - c.clientWidth, digitsRight: Math.round(g.getBoundingClientRect().right * 10) / 10, stripRight: Math.round(c.getBoundingClientRect().right * 10) / 10 }; c.remove(); return out; })()`);
    console.log(`outline 360 ${J(narrow)}`);
    assert.equal(narrow.mode, "sheet");
    assert.ok(narrow.digitsRight <= narrow.vw && narrow.digitsRight <= narrow.stripRight, `the last count read in full at 360px: ${J(narrow)}`);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await sleep(600);
    // #49480: pulled down by a finger, as every sheet of the kit's, it goes.
    await sleep(500);
    const gx = pol.vw / 2;
    const gy = (await app.run(FACTS)).outline.top + 14;
    await touch("touchStart", gx, gy);
    for (const dy of [20, 80, 160, 240]) {
      await touch("touchMove", gx, gy + dy);
      await sleep(30);
    }
    await touch("touchEnd");
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    await more(app);
    await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'sheet'`, 5_000);
    await app.run(`document.querySelector('.th > .te-ol-scrim').click()`);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    // Wave N13 follow-up 3 M1: before the sheet, the focus on <body>, Ctrl+↑ hops (a phone with a keyboard).
    await app.run(`(document.activeElement?.blur?.(), true)`);
    assert.equal(await app.run(`document.activeElement === document.body`), true, "the focus on <body> before the sheet");
    const phoneHop = await hopped(app, -1);
    assert.ok(phoneHop, `Ctrl+↑ hops on a phone with no sheet up: ${J(phoneHop)}`);
    await app.run(`document.querySelector('.thh .te-ab').click()`);
    await app.until(`document.querySelector('.th > .te-assets')?.dataset.mode === 'sheet'`, 5_000);
    const pa = await app.run(FACTS);
    assert.ok(Math.abs(pa.assets.bottom - pa.vh) <= 1, `from the foot: ${J(pa.assets)}`);
    assert.ok(pa.assets.rows.every((h) => h >= 44), J(pa.assets.rows));
    assert.ok(pa.assets.pills.every((h) => h >= 38), J(pa.assets.pills));
    assert.equal(pa.assets.stripY, 0);
    // Fix 4 + follow-up 3 M1: as a sheet it has both keys too (a phone with a keyboard), the focus on <body>.
    await heldBehind(app, "the Deliverables and files sheet");
    assert.equal(pa.overflowX, false);
    assert.equal(pa.rawId, null);
    assert.equal(pa.midDot, false);
    // A file's row on a phone opens it Full screen: the drawer goes.
    await app.run(`[...document.querySelectorAll('.th > .te-assets .te-rb')].find((b) => b.textContent.includes('Budget plan.md')).click()`);
    await app.until(`location.hash.includes('deliverable/')`, 15_000);
  } finally {
    await app.close();
  }
});

test("the mark, no number drawn, through forty-one turns: each step, both ends, a drag; less motion, High Contrast and right to left, under a mouse and a finger", LONG, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.listen();
    const { project, thread } = await seedPrompts(app.hub, app.world.projects[0], "Launch desk", 41);
    const mouse = (type, x, y, more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
    const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
    const media = (...features) => app.send("Emulation.setEmulatedMedia", { features: features.map(([name, value]) => ({ name, value })) });
    const place = () => app.run(PLACE);
    const part = (sel) => app.run(`(() => { const b = document.querySelector('.th > .te-rail ${sel}').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
    const off = () => app.run(`[...document.querySelectorAll('.th > .te-rail .te-step')].map((b) => b.getAttribute('aria-disabled') === 'true')`);
    const show = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`!!document.querySelector('.th .msgs > article.ag') && !!document.querySelector('.th > .te-rail .te-now')`, 30_000);
      await sleep(1_500);
    };
    /** The mark at rest, held to every rule: laid out, painted, dimmed at an end alone. */
    const whole = async (what, coarse, least) => {
      const m = await misdrawn(app, coarse, least);
      assert.deepEqual(m.bad, [], `${what}: ${J(m)}`);
      return m;
    };
    /** A step pressed, and the mark in the very frame the capsule's name changes: which way it goes, and what moves of it. */
    const stepped = async (dir) => {
      const got = await app.run(`(async () => { const at = () => ${PLACE}; const was = at(); document.querySelector('.th > .te-rail .te-step[data-dir="${dir}"]').click(); for (let i = 0; i < 180 && at()?.at === was.at; i++) await new Promise(requestAnimationFrame); return { was, now: at(), mark: ${MARK} }; })()`);
      await sleep(1_100);
      return got;
    };
    /** Dragged from the mark by a mouse or a finger to `want`, held there and looked at, then let go: it lands there. */
    const drag = async (dy, want, coarse) => {
      const at = await part(".te-trg");
      const move = (y) => (coarse ? touch("touchMove", at.x, y) : mouse("mouseMoved", at.x, y, { button: "left", buttons: 1 }));
      if (coarse) await touch("touchStart", at.x, at.y);
      else {
        await mouse("mouseMoved", at.x, at.y);
        await mouse("mousePressed", at.x, at.y, { button: "left", buttons: 1, clickCount: 1 });
      }
      for (const f of [0.15, 0.4, 0.7, 1]) {
        await move(at.y + dy * f);
        await sleep(40);
      }
      const said = `!!document.querySelector('.th > .te-rail[data-scrub]') && (${PLACE})?.at === ${want}`;
      await app.until(said, 3_000).catch(async () => assert.fail(`dragged ${dy}px: ${J(await place())}, not ${want}`));
      await sleep(400);
      const lit = await app.run(`Number(document.querySelector('.th > .te-ol .te-row[data-lit] .te-no')?.textContent)`);
      assert.equal(lit, want, "the row under the hand is the one the capsule names");
      await whole(`dragged to ${want}`, coarse);
      await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
      if (coarse) await touch("touchEnd");
      else await mouse("mouseReleased", at.x, at.y + dy, { button: "left", clickCount: 1 });
      await app.until(LANDED, 8_000);
      if (!coarse) await mouse("mouseMoved", 5, 5);
      await app.until(`!document.querySelector('.th > .te-ol')`, 4_000);
      await sleep(900);
      assert.deepEqual(await place(), { at: want, of: 41 }, "landed on the turn let go on");
      await whole(`landed on ${want}`, coarse);
    };
    await show();

    step("at the live end the mark is at the last turn: the line after it dims, as On does");
    const end = await place();
    assert.equal(end.at, end.of, J(end));
    assert.deepEqual(await off(), [false, true]);
    await whole("at the last turn", false);

    step("Back, one turn at a time to the first of forty-one: none skipped, the name true at each, the mark never out of shape");
    let was = end;
    const ways = new Set();
    for (let i = 0; i < 90 && !(was.at === 1 && was.of === 41); i++) {
      await app.run(`(document.querySelector('.th > .te-rail .te-step[data-dir="back"]').click(), true)`);
      await sleep(420);
      const { place: now, mark } = await rested(app);
      // From the end, for earlier turns read in number every turn anew. A press inside a turn goes to its own top first.
      const gone = now.of - now.at - (was.of - was.at);
      assert.ok(gone === 0 || gone === 1, `one turn back at a time: ${J({ was, now })}`);
      assert.deepEqual(checkMark(mark, now, false), [], J({ now, mark }));
      if (gone) ways.add(mark.way);
      was = now;
    }
    assert.deepEqual(was, { at: 1, of: 41 }, "the first of all forty-one");
    assert.ok(ways.has("-1") && !ways.has("1"), `it rolls back, never on: ${J([...ways])}`);
    await sleep(900);
    assert.deepEqual(await off(), [true, false], "nothing before the first");
    const one = await whole("at the first turn", false);
    assert.ok(one.ink.before < one.ink.after, `the line before the first is the dim one: ${J(one.ink)}`);

    step("a drag from the first turn to the middle, past the last and back past the first: held at both ends");
    // Forty-one rows are 240px of the hand's: 6px each, past a mouse's 5px slop.
    await drag(125, 21, false);
    await drag(300, 41, false);
    await drag(-300, 1, false);
    await drag(125, 21, false);

    step("a step moves the mark's three parts, on and back; with less motion none moves, and all three are there at once");
    const moving = ["te-row-new", "te-row-now", "te-row-was"];
    for (const [dir, way, want] of [["on", "1", 22], ["back", "-1", 21]]) {
      const s = await stepped(dir);
      assert.deepEqual([s.now, s.mark.way, [...s.mark.moving].sort()], [{ at: want, of: 41 }, way, moving], J(s));
      await whole(`stepped ${dir}`, false);
    }
    await media(["prefers-reduced-motion", "reduce"]);
    assert.equal(await app.run(`matchMedia('(prefers-reduced-motion: reduce)').matches`), true);
    for (const [dir, want] of [["on", 22], ["back", 21]]) {
      const s = await stepped(dir);
      assert.deepEqual([s.now, s.mark.moving], [{ at: want, of: 41 }, []], J(s));
      assert.deepEqual(checkMark(s.mark, s.now, false), [], `whole in the frame it changes: ${J(s)}`);
      await whole(`less motion, stepped ${dir}`, false);
    }

    step("High Contrast, its light and its dark: all three parts painted, stepped too and at both ends");
    for (const scheme of ["light", "dark"]) {
      await media(["forced-colors", "active"], ["prefers-color-scheme", scheme]);
      await sleep(400);
      assert.equal(await app.run(`matchMedia('(forced-colors: active)').matches`), true);
      for (const [dir, want] of [["on", 22], ["back", 21]]) {
        const s = await stepped(dir);
        assert.deepEqual([s.now, s.mark.moving], [{ at: want, of: 41 }, []], J(s));
        const m = await whole(`forced colours, ${scheme}, stepped ${dir}`, false, 7);
        console.log(`forced colours ${scheme} ${dir}: ${J(m.ink)}`);
      }
      // A drag there and back to each end, let go where it set out: nothing moves but the mark.
      const at = await part(".te-trg");
      for (const [dy, want] of [[-300, 1], [300, 41]]) {
        await mouse("mouseMoved", at.x, at.y);
        await mouse("mousePressed", at.x, at.y, { button: "left", buttons: 1, clickCount: 1 });
        for (const y of [dy / 2, dy]) await mouse("mouseMoved", at.x, at.y + y, { button: "left", buttons: 1 });
        await app.until(`(${PLACE})?.at === ${want}`, 3_000);
        await sleep(400);
        await whole(`forced colours, ${scheme}, at ${want}`, false, 7);
        await mouse("mouseMoved", at.x, at.y, { button: "left", buttons: 1 });
        await app.until(`(${PLACE})?.at === 21`, 3_000);
        await mouse("mouseReleased", at.x, at.y, { button: "left", clickCount: 1 });
        await mouse("mouseMoved", 5, 5);
        await app.until(`!document.querySelector('.th > .te-ol')`, 4_000);
        await sleep(300);
      }
    }
    await media();
    await sleep(300);

    step("right to left: the capsule in the pane's own end gutter, its mark on its middle, the Outline 8px off on the other side");
    const turn = (dir) => app.run(`(document.documentElement.dir = ${J(dir)}, true)`).then(() => sleep(700));
    await turn("rtl");
    await whole("right to left", false);
    const fig = await part(".te-trg");
    await mouse("mouseMoved", fig.x, fig.y);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`, 3_000);
    await sleep(500);
    const rtl = await app.run(FACTS);
    assert.deepEqual([...checkRtl(rtl), ...checkGrid(rtl)], [], J({ rail: rtl.rail, drawn: rtl.drawn, outline: rtl.outline && { left: rtl.outline.left, right: rtl.outline.right } }));
    assert.deepEqual(rtl.place, { at: 21, of: 41 }, "named the same");
    await mouse("mouseMoved", 5, 5);
    await app.until(`!document.querySelector('.th > .te-ol')`, 4_000);
    assert.deepEqual((await stepped("on")).now, { at: 22, of: 41 }, "On still goes on");
    await drag(-11, 21, false);
    await turn("ltr");

    step("an iPad on its side, a finger: the same forty-one turns, the mark a finger's size; to both ends, less motion, High Contrast and right to left");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1194, height: 834, deviceScaleFactor: 2, mobile: false });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
    await reload(app);
    await show();
    // Its earlier turns read in as the reader comes to its top, then back to its end.
    const scrollTo = (top) => app.run(`(document.querySelector('.th .msgs').scrollTop = ${top}, true)`);
    for (let i = 0; i < 40 && (await place())?.of !== 41; i++) {
      await scrollTo("0");
      await sleep(400);
    }
    assert.equal((await place()).of, 41, "all forty-one read in");
    for (let i = 0; i < 20 && (await place()).at !== 41; i++) {
      await scrollTo("1e7");
      await sleep(400);
    }
    assert.equal((await place()).at, 41, "at the thread's end");
    await sleep(900);
    await whole("a finger's, at the last turn", true);

    // itm_01MAHZ1J: from 31 landmarks a row is 8px or less, and a tap whose finger wandered 14px and came back closed what it
    // opened. Told to the capsule as a finger's own pointer events: the browser holds back a real finger's first 15px.
    step("a finger that wanders 14px, on another row there, and comes back is a tap: the Outline opens and stays");
    const trg = `document.querySelector('.th > .te-rail .te-trg')`;
    const gone = () => app.until(`!document.querySelector('.th > .te-ol') && !document.querySelector('.th > .te-rail[data-scrub]')`, 3_000);
    const [press, stood] = [await part(".te-trg"), await stands(app)];
    const stays = async (what) => {
      await sleep(500);
      assert.equal(await app.run(`!!document.querySelector('.th .msgs [data-te-landed]')`), false, `${what}: no landing`);
      await stayed(app, stood, `${what}: the thread stays`);
      assert.deepEqual(await place(), { at: 41, of: 41 }, `${what}: the reader's own turn`);
    };
    await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), true)`);
    await app.run(`(() => { const t = ${trg}; t.setPointerCapture = () => {}; globalThis.__finger = (type, dy) => (t.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 78, pointerType: 'touch', isPrimary: true, button: type === 'pointermove' ? -1 : 0, buttons: type === 'pointerup' ? 0 : 1, clientX: ${press.x}, clientY: ${press.y} + dy })), true); return true; })()`);
    const finger = async (type, dy) => { await app.run(`__finger(${J(type)}, ${dy})`); await sleep(60); };
    await finger("pointerdown", 0);
    await finger("pointermove", -6);
    await finger("pointermove", -14);
    assert.deepEqual(await place(), { at: 40, of: 41 }, "on the row before, 14px out");
    await finger("pointermove", 0);
    await finger("pointerup", 0);
    await app.until(`${trg}.classList.contains('on') && !document.querySelector('.th > .te-rail[data-scrub]')`, 3_000);
    await stays("a tap that wandered");
    assert.equal(await app.run(`document.querySelector('.th > .te-ol')?.dataset.mode`), "pop", "kept open");
    await touch("touchStart", press.x, press.y);
    await touch("touchEnd");
    await gone();
    await sleep(300);

    step("14px, then 17 on the same row, and back; and a real finger 40px out and back: given up, what they opened goes");
    await finger("pointerdown", 0);
    for (const dy of [-14, -17]) {
      await finger("pointermove", dy);
      assert.deepEqual(await place(), { at: 40, of: 41 }, `${dy}px: the one row`);
    }
    await finger("pointermove", 0);
    assert.deepEqual(await place(), { at: 41, of: 41 }, "on its own again");
    await finger("pointerup", 0);
    await gone();
    await stays("a drag pulled on and brought back");
    await app.run(`(delete ${trg}.setPointerCapture, true)`);
    await touch("touchStart", press.x, press.y);
    for (const dy of [-12, -26, -40]) {
      await touch("touchMove", press.x, press.y + dy);
      await sleep(40);
    }
    await app.until(`!!document.querySelector('.th > .te-rail[data-scrub]')`, 3_000);
    assert.ok((await place()).at < 39, J(await place()));
    for (const dy of [-20, -8, 0]) {
      await touch("touchMove", press.x, press.y + dy);
      await sleep(40);
    }
    await touch("touchEnd");
    await gone();
    await stays("a real drag brought back");

    await drag(-300, 1, true);
    assert.deepEqual(await off(), [true, false]);
    // Twenty rows of 6px past a finger's 10px slop.
    await drag(130, 21, true);
    await media(["prefers-reduced-motion", "reduce"]);
    const still = await stepped("on");
    assert.deepEqual([still.now, still.mark.moving], [{ at: 22, of: 41 }, []], J(still));
    await whole("a finger's, less motion", true);
    for (const scheme of ["light", "dark"]) {
      await media(["forced-colors", "active"], ["prefers-color-scheme", scheme]);
      await sleep(400);
      const s = await stepped(scheme === "light" ? "back" : "on");
      assert.deepEqual(s.mark.moving, [], J(s));
      await whole(`a finger's, forced colours, ${scheme}`, true, 7);
    }
    await media();
    await turn("rtl");
    await whole("a finger's, right to left", true);
    const tap = await part(".te-trg");
    await touch("touchStart", tap.x, tap.y);
    await touch("touchEnd");
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'pop'`, 3_000);
    await sleep(500);
    const rtlT = await app.run(FACTS);
    assert.deepEqual([...checkRtl(rtlT), ...checkGrid(rtlT)], [], J({ rail: rtlT.rail, drawn: rtlT.drawn, outline: rtlT.outline && { left: rtlT.outline.left, right: rtlT.outline.right } }));
    await touch("touchStart", tap.x, tap.y);
    await touch("touchEnd");
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
  } finally {
    await app.close();
  }
});

test("P1-1: a computer use preview in its Tile form holds the end gutter; the rail gives way, More and the keys stay", SHORT, async (t) => {
  const app = await openApp({ width: 1920, height: 1080, hover: true, signal: t.signal });
  try {
    await app.listen();
    const w = await seeded(app);
    // Full HD, the sidebar folded: wide enough for the Tile beside the 768 column (cua.ts TILE_PANE, 1264px) and the rail alike.
    await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
    await reload(app);
    await openThread(app, w.project, w.thread);
    assert.ok((await app.run(FACTS)).rail, "the rail before any preview");

    step("the stand-in node holds the desktop for this thread: its preview stands as a Tile");
    const hold = async (body) => {
      const r = await fetch(`http://127.0.0.1:${app.port}/__demo/cua-hold`, { method: "POST", body: J(body) });
      const out = await r.json();
      assert.ok(out.ok, `the hold: ${J(out)}`);
    };
    await hold({ thread: w.thread, png_base64: PNG_BASE64, width: 960, height: 600, every_ms: 500 });
    await app.until(`document.querySelector('.th.pane .cua-pv')?.dataset.form === 'tile'`, 30_000);
    await sleep(600);
    const f = await app.run(`(() => { const t = document.querySelector('.th.pane .cua-pv').getBoundingClientRect(); const stop = document.querySelector('.th.pane .cua-pv .cua-stop, .th.pane .cua-pv [aria-label*="Stop"]'); return { rail: !!document.querySelector('.th > .te-rail'), tile: { left: Math.round(t.left), right: Math.round(t.right) }, stop: !!stop }; })()`);
    console.log(`tile ${J(f)}`);
    assert.equal(f.rail, false, `no rail while the Tile holds the gutter: ${J(f)}`);

    step("More offers Turn outline; the keys still hop");
    await more(app);
    const items = await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].map((m) => m.textContent.trim())`);
    assert.ok(items.some((t) => t.startsWith("Turn outline")), J(items));
    await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
    await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === 'over'`, 5_000);
    await app.run(`document.querySelector('.th > .te-ol-scrim').click()`);
    await app.until(`!document.querySelector('.th > .te-ol')`, 3_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const landed = await hopped(app, -1);
    assert.ok(landed, "Ctrl+↑ hops with the Tile up");

    step("the hold let go: the Tile goes and the rail comes back");
    await hold({});
    await app.until(`!document.querySelector('.th.pane .cua-pv')`, 30_000);
    await app.until(`!!document.querySelector('.th > .te-rail')`, 10_000);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------ Windows' High Contrast

const CLEAR = "rgba(0, 0, 0, 0)";
const ring = (...of) => of.map(([c, px]) => `${c} 0px 0px 0px ${px}px inset`).join(", ");
const forced = (app, scheme) => app.send("Emulation.setEmulatedMedia", { features: scheme ? [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: scheme }] : [] });
/** The focus on `sel` as the keys give it. */
const keyFocus = async (app, sel) => {
  assert.ok(await app.run(`(() => { const e = document.querySelector(${J(sel)}); e?.focus({ preventScroll: true, focusVisible: true }); return !!e && document.activeElement === e && e.matches(':focus-visible'); })()`), `the focus on ${sel}`);
  await sleep(200);
};
/**
 * A focus ring as the screen has it, all the way round its shape (`sel`'s own `::before`, or `sel` itself: a capsule or a
 * disc). `whole`: how much of the ring's 2px is in its own colour (over the page's own `ground`), walked along their middle; 1 is unbroken. `over`: how
 * much of those 2px what stands in it (`words`) changes: 0 when nothing of that, nor a plate forced colours paint behind
 * words, reaches the ring; `inner`: the same of the 1px inside it, a ring's second tone on a fill. The styles say a ring is
 * there however it is cut.
 */
async function ringOf(app, sel, colour, ground, { pseudo = "::before", words = null } = {}) {
  const box = await app.run(`(() => { const e = document.querySelector(${J(sel)}), b = e.getBoundingClientRect(), s = getComputedStyle(e, ${J(pseudo)}), n = (k) => parseFloat(s[k]); return ${pseudo ? "{ x: b.left + n('left'), y: b.top + n('top'), w: n('width'), h: n('height') }" : "{ x: b.left, y: b.top, w: b.width, h: b.height }"}; })()`);
  /** Points a quarter px apart round the shape, `d` px in from its edge. */
  const round = (d) => {
    const r = Math.min(box.w, box.h) / 2 - d, [l, t, e, b] = [box.x + d, box.y + d, box.x + box.w - d, box.y + box.h - d], out = [];
    const line = (x0, y0, x1, y1) => { const n = Math.ceil(Math.hypot(x1 - x0, y1 - y0) * 4); for (let i = 0; i < n; i++) out.push([x0 + ((x1 - x0) * i) / n, y0 + ((y1 - y0) * i) / n]); };
    const bend = (x, y, from) => { const n = Math.ceil(r * Math.PI * 2); for (let i = 0; i < n; i++) { const a = ((from + i / n) * Math.PI) / 2; out.push([x + r * Math.cos(a), y + r * Math.sin(a)]); } };
    line(l + r, t, e - r, t);
    bend(e - r, t + r, -1);
    line(e, t + r, e, b - r);
    bend(e - r, b - r, 0);
    line(e - r, b, l + r, b);
    bend(l + r, b - r, 1);
    line(l, b - r, l, t + r);
    bend(l + r, t + r, 2);
    return out;
  };
  const read = async (points) => Object.values((await pixels(app, { at: Object.fromEntries(points.map((p, i) => [`p${i}`, J(p)])) })).at);
  const line = await read(round(1));
  const whole = line.filter((c) => near(c, rgb(colour, ground))).length / line.length;
  if (!words) return { whole, over: 0, inner: 0, points: line.length };
  const [ring2, line1] = [[0.25, 0.75, 1.25, 1.75], [2.25, 2.75]].map((ds) => ds.flatMap(round));
  const band = [...ring2, ...line1];
  const withWords = await read(band);
  const show = (v) => app.run(`(document.querySelectorAll(${J(words)}).forEach((e) => { e.style.visibility = ${J(v)}; }), true)`);
  await show("hidden");
  await sleep(100);
  const without = await read(band);
  await show("");
  const moved = withWords.map((c, i) => !near(c, without[i]));
  return { whole, over: moved.slice(0, ring2.length).filter(Boolean).length / ring2.length, inner: moved.slice(ring2.length).filter(Boolean).length / line1.length, points: line.length };
}
/** The ring round the capsule's mark, whole, and nothing of the mark on it nor on the line inside it. */
async function markRing(app, what, colour, ground) {
  const r = await ringOf(app, ".th > .te-rail .te-trg", colour, ground, { words: ".th > .te-rail .te-trg > *" });
  console.log(`the ring round the mark, ${what}: ${J(r)}`);
  assert.ok(r.whole === 1 && r.over === 0 && r.inner === 0, `${what}: unbroken, and clear of the mark: ${J(r)}`);
}
/** The Outline's scroll thumb, where its list has more than it shows: a solid 4px bar with 2px clear on each side. */
async function thumbOf(app, sys) {
  const css = await app.run(`(() => { const s = getComputedStyle(document.querySelector('.th > .te-ol .te-ol-list'), '::-webkit-scrollbar-thumb'); return [s.backgroundColor, s.backgroundClip, s.borderLeftWidth]; })()`);
  assert.deepEqual(css, [sys.CanvasText, "content-box", "2px"], "the thumb in the system's ink, clear of its edges");
  // Its middle: the track is 6px in from the list's top and 12px from its foot.
  const at = await app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'), b = l.getBoundingClientRect(); if (l.scrollHeight <= l.clientHeight + 1 || l.offsetWidth - l.clientWidth < 8) return null; const track = l.clientHeight - 18, h = track * l.clientHeight / l.scrollHeight; return [b.right, b.top + 6 + (track - h) * l.scrollTop / (l.scrollHeight - l.clientHeight) + h / 2]; })()`);
  if (!at) return false;
  const [right, y] = at;
  const across = [-7.25, -5.25, -4.25, -3.25, -2.75, -0.75];
  const got = (await pixels(app, { at: Object.fromEntries(across.map((x, i) => [i, J([right + x, y])])) })).at;
  assert.deepEqual(across.map((_, i) => (near(got[i], rgb(sys.CanvasText)) ? "ink" : near(got[i], rgb(sys.Canvas)) ? "clear" : J(got[i]))), ["clear", "ink", "ink", "ink", "ink", "clear"], `a solid bar, clear of the frame: ${J(got)}`);
  return true;
}
/** Words read on what they stand on, and that is `fill`: no plate of the page's colour behind them. */
function legible(what, w, fill, least = 4.5) {
  assert.ok(contrast(w.on, fill) < 1.1, `${what}: on the fill itself, no plate behind it: ${J({ ...w, fill })}`);
  assert.ok(contrast(w.ink, w.on) >= least, `${what}: ${contrast(w.ink, w.on).toFixed(2)}:1, needs ${least}: ${J(w)}`);
}

/**
 * A panel's frame as the screen has it (`sel`, `over` the pane or a `sheet` from the foot): each side it has, walked along
 * its middle, `whole` when unbroken, and `clear` when nothing of the panel stands against it: 3px in, and 2px at the end
 * side, where the list's scroll bar begins at 3.
 */
async function frameOf(app, sel, mode, sys) {
  const b = await app.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return { l: b.left, t: b.top, r: b.right, b: b.bottom }; })()`);
  const walk = (from, to, at) => Array.from({ length: 200 }, (_, i) => at(from + ((to - from) * (i + 0.5)) / 200));
  // Clear of a sheet's round corners (20px).
  const top = b.t + (mode === "sheet" ? 24 : 0);
  const sides = { start: (d) => walk(top, b.b, (y) => [b.l + d, y]) };
  if (mode === "sheet") Object.assign(sides, { end: (d) => walk(top, b.b, (y) => [b.r - d, y]), top: (d) => walk(b.l + 24, b.r - 24, (x) => [x, b.t + d]) });
  const share = async (points, colour) => Object.values((await pixels(app, { at: Object.fromEntries(points.map((p, i) => [`p${i}`, J(p)])) })).at).filter((c) => near(c, rgb(colour))).length / points.length;
  const out = {};
  for (const [side, at] of Object.entries(sides)) out[side] = { whole: await share(at(0.5), sys.CanvasText), clear: await share(at(side === "end" ? 2 : 3), sys.Canvas) };
  return out;
}
/**
 * The scroll bar of a sheet's list (`list`, in the sheet `sel`), read off the screen: a solid 4px, 2px clear of the sheet's
 * line, and one run of it down the list, as long as what shows is of the whole: no box round it, no arrows at its ends.
 */
async function barOf(app, sel, list, sys, what) {
  const g = await app.run(`(() => { const p = document.querySelector(${J(sel)}).getBoundingClientRect(), l = document.querySelector(${J(`${sel} ${list}`)}), b = l.getBoundingClientRect(); return { r: p.right, t: b.top, b: b.bottom, h: l.clientHeight, all: l.scrollHeight, top: l.scrollTop, gutter: l.offsetWidth - l.clientWidth }; })()`);
  assert.ok(g.all > g.h + 20, `${what}: its list scrolls: ${J(g)}`);
  assert.equal(g.gutter, 8, `${what}: ${J(g)}`);
  const long = (g.h * g.h) / g.all, mid = g.t + ((g.h - long) * g.top) / (g.all - g.h) + long / 2;
  const read = async (points) => Object.values((await pixels(app, { at: Object.fromEntries(points.map((p, i) => [`p${i}`, J(p)])) })).at).map((c) => (near(c, rgb(sys.CanvasText)) ? "ink" : near(c, rgb(sys.Canvas)) ? "clear" : J(c)));
  const across = await read([0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5].map((d) => [g.r - d, mid]));
  assert.deepEqual(across, ["ink", "clear", "clear", "ink", "ink", "ink", "ink", "clear", "clear"], `${what}: 4px of bar, 2px clear of the line`);
  const down = await read(Array.from({ length: 400 }, (_, i) => [g.r - 5, g.t + ((g.b - g.t) * (i + 0.5)) / 400]));
  const runs = down.filter((c, i) => c === "ink" && down[i - 1] !== "ink").length, share = down.filter((c) => c === "ink").length / down.length;
  console.log(`the scroll bar, ${what}: ${J({ ...g, across, runs, share, want: (long - 4) / g.h })}`);
  // Its two round ends may each fall between two pixels.
  assert.ok(runs === 1 && down.filter((c) => c !== "ink" && c !== "clear").length <= 4, `${what}: one bar and nothing else: ${J({ runs, down: [...new Set(down)] })}`);
  assert.ok(Math.abs(share - (long - 4) / g.h) < 0.03, `${what}: as long as what shows: ${share}`);
}
/** A matched word on its fill, both the system's own, read off the screen. */
async function markOf(app, sel, sys, what) {
  const b = await app.run(`(() => { const e = document.querySelector(${J(sel)}), b = e.getBoundingClientRect(), s = getComputedStyle(e); return { l: b.left, t: b.top, r: b.right, b: b.bottom, bg: s.backgroundColor, ink: s.color }; })()`);
  assert.deepEqual([b.bg, b.ink], [sys.Mark, sys.MarkText], what);
  const points = [];
  for (let y = b.t + 3; y < b.b - 2; y += 0.5) for (let x = b.l + 1.5; x < b.r - 1.5; x += 0.5) points.push([x, y]);
  const all = Object.values((await pixels(app, { at: Object.fromEntries(points.map((p, i) => [`p${i}`, J(p)])) })).at);
  const fill = rgb(sys.Mark), ink = all.reduce((best, c) => (contrast(c, fill) > contrast(best, fill) ? c : best), fill);
  console.log(`a matched word, ${what}: ${J({ fill, ink, contrast: Number(contrast(ink, fill).toFixed(2)) })}`);
  assert.ok(all.filter((c) => near(c, fill)).length > all.length / 4, `${what}: its fill is drawn`);
  assert.ok(contrast(ink, fill) >= 4.5, `${what}: read on it: ${contrast(ink, fill).toFixed(2)}:1`);
}

// itm_01MAH273 and #56821: fills are flattened there and shadows dropped, so the capsule and the Outline had no edge, and the
// chosen kind, the focus, the lit row and the reader's looked like any other. In both of its palettes, by the styles and by
// the pixels.
test("Windows High Contrast: the capsule and the Outline have an edge; one row and one kind look chosen; the focus is seen on either", LONG, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const mouse = (type, x, y, more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
  const RAIL = ".th > .te-rail", OL = ".th > .te-ol";
  const HERE = `${OL} .te-row[aria-current=location]`, LIT = `${OL} .te-row[data-lit]`, ON = `${OL} .te-pill[aria-pressed=true]`;
  const paint = (sel, pseudo) => app.run(`__hc(${J(sel)}${pseudo ? `, ${J(pseudo)}` : ""})`);
  const before = async (sel) => { const { bg, shadow, outline } = await paint(sel, "::before"); return { bg, shadow, outline }; };
  const mid = (sel, x = "(b.left + b.right) / 2", y = "(b.top + b.bottom) / 2") => `(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [${x}, ${y}]; })()`;
  const q = (sel) => `document.querySelector(${J(sel)})`;
  /** The mark's three parts: the ink each is said to be in, and that each is seen on what it stands on. */
  const inksOf = () => app.run(`['::before', null, '::after'].map((e) => getComputedStyle(document.querySelector('.th > .te-rail ' + (e ? '.te-rows' : '.te-now')), e).backgroundColor)`);
  const marked = async (what) => {
    const { place, mark } = await rested(app), ink = await paintedMark(app);
    console.log(`the mark, ${what}: ${J(ink)}`);
    assert.deepEqual([...checkMark(mark, place, await app.run(`${q(RAIL)}.hasAttribute('data-coarse')`)), ...checkPainted(ink, place, 7)], [], `${what}: ${J({ place, ink })}`);
  };
  /** The drawer's search field: its edge at rest and its ring focused, each whole all round and clear of the glyph in it, at its own height. */
  const field = async (sys, what, height) => {
    const Q = ".th > .te-assets .te-q";
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(300);
    const rest = { bg: sys.Field, ink: sys.FieldText, shadow: ring([sys.ButtonBorder, 1]), outline: "none", opacity: "1" };
    assert.deepEqual(await paint(Q), rest, `${what}: the field at rest`);
    assert.equal((await paint(Q, "::placeholder")).ink, sys.GrayText, `${what}: its placeholder`);
    const box = () => app.run(`(() => { const b = ${q(Q)}.getBoundingClientRect(); return [b.left, b.top, b.width, b.height]; })()`);
    const was = await box();
    assert.equal(was[3], height, `${what}: ${J(was)}`);
    await keyFocus(app, Q);
    assert.deepEqual(await paint(Q), { ...rest, shadow: ring([sys.Highlight, 2]) }, `${what}: the field focused`);
    assert.deepEqual(await box(), was, `${what}: nothing moves`);
    const r = await ringOf(app, Q, sys.Highlight, sys.Field, { pseudo: null, words: ".th > .te-assets .te-qi" });
    console.log(`the ring round the search field, ${what}: ${J(r)}`);
    assert.ok(r.whole === 1 && r.over === 0 && r.inner === 0, `${what}: unbroken, and clear of its glyph: ${J(r)}`);
    // Pill's own theme beside the system's palette, alike and not: the one must never show through in the other.
    for (const theme of ["light", "dark"]) {
      await themed(theme);
      await typed(app, Q, `the search field, ${what}, Pill's theme ${theme}`, `!!document.querySelector('.th > .te-assets .te-rb')`);
    }
  };
  /**
   * The drawer's glass and its files' marks: whole, in the ink of the words by each, and seen on what they stand on. By
   * pixels: a glass at full strength goes under the field's fill unless it is raised, and its style says nothing of it.
   */
  const marks = async (sys, what) => {
    const A = ".th > .te-assets", [GLASS, MARK_, NAME] = [`${A} .te-qi`, `${A} .te-rb > .te-ri`, `${A} .te-rb .te-rn`];
    const [glass, mark, name] = [await paint(GLASS), await paint(MARK_), await paint(NAME)];
    assert.deepEqual([glass.ink, glass.opacity], [sys.FieldText, "1"], `${what}: the glass`);
    assert.deepEqual([mark.ink, mark.opacity], [name.ink, "1"], `${what}: a file's mark, as its name`);
    const got = (await pixels(app, { words: { glass: q(GLASS), ...Object.fromEntries((await app.run(`[...document.querySelectorAll(${J(MARK_)})].map((e, i) => { const b = e.getBoundingClientRect(), l = e.closest('.te-bd').getBoundingClientRect(); return b.top >= l.top && b.bottom <= l.bottom ? i : -1; })`)).filter((i) => i >= 0).map((i) => [`file ${i}`, `document.querySelectorAll(${J(MARK_)})[${i}]`])) } })).words;
    console.log(`the drawer's marks, ${what}: ${J(Object.fromEntries(Object.entries(got).map(([k, w]) => [k, Number(contrast(w.ink, w.on).toFixed(2))])))}`);
    assert.ok(Object.keys(got).length >= 4, `${what}: files are drawn: ${J(Object.keys(got))}`);
    for (const [k, w] of Object.entries(got)) legible(`${what}: ${k}`, w, rgb(k === "glass" ? sys.Field : sys.Canvas), 7);
  };
  /** Pill's theme taken on in the page as another window's choice is (theme.ts, `storage`). */
  const themed = async (theme) => {
    await app.run(`(dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(theme)}, storageArea: localStorage })), true)`);
    await app.until(`document.documentElement.dataset.mode === ${J(theme === "light" ? "paper" : "ink")} && document.querySelector('.th').closest('.scr').dataset.mode === document.documentElement.dataset.mode`, 3_000);
  };
  try {
    await app.listen();
    const w = await seeded(app);
    await openThread(app, w.project, w.thread);
    const plain = async () => ({ rail: (await paint(RAIL, "::before")).shadow, facts: await app.run(FACTS) });
    await app.run(HC);
    const was = await plain();
    assert.equal(was.rail, "none", "no line round the capsule without High Contrast");
    const part = (sel) => app.run(mid(`${RAIL} ${sel}`));

    for (const scheme of ["dark", "light"]) {
      step(`High Contrast, ${scheme}: the capsule at rest: an edge, its size kept, the step with nowhere to go in grey`);
      await mouse("mouseMoved", 5, 5);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await forced(app, scheme);
      await sleep(400);
      const sys = await app.run(HC);
      // Round the capsule's filled mark; at rest; inside a fill, in the fill's own ink.
      const [TWO, FOCUS, INSIDE] = [ring([sys.CanvasText, 2], [sys.Canvas, 3]), ring([sys.CanvasText, 2]), ring([sys.Highlight, 2], [sys.HighlightText, 4])];
      const FILL = { bg: sys.Highlight, shadow: "none", outline: "none" };
      console.log(`the system's colours, ${scheme}: ${J(sys)}`);
      const rest = await app.run(FACTS);
      assert.deepEqual([rest.rail, rest.drawn, rest.fills], [was.facts.rail, was.facts.drawn, was.facts.fills], "nothing of the capsule moves");
      assert.deepEqual(await before(RAIL), { bg: sys.Canvas, shadow: ring([sys.CanvasText, 1]), outline: "none" });
      const [back, on] = [await paint(`${RAIL} .te-step[data-dir=back]`), await paint(`${RAIL} .te-step[data-dir=on]`)];
      assert.equal(await app.run(`${q(`${RAIL} .te-step[data-dir=on]`)}.getAttribute('aria-disabled')`), "true", "at the thread's end, nothing after");
      assert.deepEqual([back.ink, on.ink], [sys.ButtonText, sys.GrayText]);
      assert.equal((await paint(`${RAIL} .te-step[data-dir=on] > .ic`)).opacity, "1", "grey once, never dimmed too");
      const r0 = await pixels(app, { at: { edge: `[${rest.drawn.left} + 0.5, ${rest.drawn.top + rest.drawn.h / 2}]`, page: `[${rest.drawn.left} - 3, ${rest.drawn.top + rest.drawn.h / 2}]`, fill: `[${rest.drawn.left} + 3, ${rest.drawn.top + rest.drawn.h / 2}]` }, words: { back: q(`${RAIL} .te-step[data-dir=back] > .ic`), on: q(`${RAIL} .te-step[data-dir=on] > .ic`) } });
      assert.ok(contrast(r0.at.edge, r0.at.page) >= 4.5 && contrast(r0.at.edge, r0.at.fill) >= 4.5, `the capsule's edge is seen: ${J(r0.at)}`);
      await marked("at rest");
      legible("back", r0.words.back, r0.at.fill, 3);
      legible("on, with nowhere to go", r0.words.on, r0.at.fill, 3);

      step(`High Contrast, ${scheme}: the focus on each part of the capsule`);
      for (const sel of [".te-step[data-dir=back]", ".te-trg", ".te-step[data-dir=on]"]) {
        await keyFocus(app, `${RAIL} ${sel}`);
        // The one round the mark on the page's own ground: it is 1px wider each side than the capsule, whose edge it covers.
        assert.deepEqual(await before(`${RAIL} ${sel}`), { bg: sel === ".te-trg" ? sys.Canvas : CLEAR, shadow: FOCUS, outline: "none" }, sel);
      }
      assert.equal((await paint(`${RAIL} .te-step[data-dir=on]`)).ink, sys.GrayText, "the focus makes it no more a step on");

      step(`High Contrast, ${scheme}: opened by the keys: the mark's middle filled, the Outline framed, the reader's row chosen and focused`);
      await keyFocus(app, `${RAIL} .te-trg`);
      assert.deepEqual(await inksOf(), Array(3).fill(sys.ButtonText));
      await marked("focused");
      await markRing(app, `${scheme}, the Outline closed`, sys.CanvasText, sys.Canvas);
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.until(`${q(`${RAIL} .te-trg`)}.classList.contains('on') && ${q(OL)}?.dataset.mode === 'pop' && ${q(OL)}.getAnimations().every((a) => a.playState === 'finished')`, 5_000);
      await sleep(400);
      assert.deepEqual(await before(`${RAIL} .te-trg`), FILL);
      assert.deepEqual(await inksOf(), Array(3).fill(sys.HighlightText));
      await marked("on its fill");
      assert.deepEqual(await app.run(`__edge(${J(OL)})`), Array(4).fill(sys.CanvasText), "a frame all round");
      const pop = await app.run(FACTS);
      assert.deepEqual(pop.outline.cut, [], "the frame cuts no row");
      assert.ok(pop.outline.list.past <= 0, `and makes no list scroll that did not: ${J(pop.outline.list)}`);
      assert.equal(pop.drawn.left - pop.outline.right, 8, "8px from the capsule, frame and all");
      assert.deepEqual(checkGrid(pop), []);
      assert.equal(await app.run(`document.activeElement === ${q(HERE)}`), true, "the focus on the reader's row");
      await keyFocus(app, HERE);
      assert.deepEqual(await before(HERE), { ...FILL, shadow: INSIDE }, "chosen, and focused too");
      assert.deepEqual([pop.outline.here, (await paint(`${OL} .te-here`)).bg], [0, CLEAR], "the mark on its row still, clear");
      const inks = await app.run(`[...${q(HERE)}.querySelectorAll('.te-no, .te-rn, .te-mk, .te-tk, .te-ri')].map((e) => getComputedStyle(e).color)`);
      assert.ok(inks.length >= 4 && inks.every((c) => c === sys.HighlightText), J(inks));
      // Off the picture itself; and the same, laid out as ever and not drawn, fails it.
      const taken = async () => checkPanel(await paintedPanel(app, (await app.send("Page.captureScreenshot", { format: "png" })).data));
      assert.deepEqual(await taken(), [], "the Outline painted whole");
      await app.run(`(${q(OL)}.style.opacity = "0", true)`);
      await sleep(100);
      const blank = await taken();
      assert.equal(blank.filter((m) => / line painted for /.test(m)).length, 4, `the Outline not painted: ${J(blank)}`);
      await app.run(`(${q(OL)}.style.opacity = "", true)`);
      await sleep(100);
      // Its filter alone, not drawn and then not there: the rest of the panel passes, and that fails it.
      const FL = q(`${OL} .te-fl`);
      const said = await app.run(`[...${FL}.querySelectorAll('.te-pill > span')].map((e) => e.textContent.trim())`);
      assert.ok(said.length >= 6, `every kind and its count: ${J(said)}`);
      await app.run(`(${FL}.style.opacity = "0", true)`);
      await sleep(100);
      assert.deepEqual(await taken(), said.map((k) => `the filter's ${J(k)} painted at 1:1, under 4.5`));
      await app.run(`(${FL}.style.opacity = "", ${FL}.style.display = "none", true)`);
      await sleep(100);
      const cut = (names) => names.map((k) => `the filter's ${J(k)} not whole in its row`);
      assert.deepEqual(await taken(), cut(said));
      // Its row too short for its kinds: what is still in it reads, and each one cut off fails it.
      await app.run(`(${FL}.style.display = "", ${FL}.style.width = "50%", true)`);
      await sleep(100);
      const past = await app.run(`(() => { const s = ${FL}.getBoundingClientRect(); return [...${FL}.querySelectorAll('.te-pill > span')].filter((e) => e.getBoundingClientRect().right > s.right).map((e) => e.textContent.trim()); })()`);
      assert.ok(past.length >= 2 && past.length < said.length, `some of its kinds cut off: ${J(past)}`);
      assert.deepEqual(await taken(), cut(past));
      await app.run(`(${FL}.style.width = "", true)`);
      await sleep(100);
      assert.deepEqual(await taken(), [], "and as it was");
      const box = pop.outline;
      const r1 = await pixels(app, {
        at: { edge: `[${box.left} + 0.5, ${box.top + box.h / 2}]`, page: `[${box.left} - 3, ${box.top + box.h / 2}]`, fill: mid(HERE, "b.left + 7"), outer: mid(HERE, "b.left + 1"), inner: mid(HERE, "b.left + 3") },
        words: { no: q(`${HERE} .te-no`), label: q(`${HERE} .te-rn`), mark: q(`${HERE} .te-ri`) },
      });
      assert.ok(contrast(r1.at.edge, r1.at.page) >= 4.5, `the Outline's edge is seen: ${J(r1.at)}`);
      assert.ok(contrast(r1.at.outer, r1.at.inner) >= 4.5, `the ring inside the fill: ${J(r1.at)}`);
      for (const k of ["no", "label"]) legible(`the reader's row, its ${k}`, r1.words[k], r1.at.fill);
      legible("the reader's row, its mark", r1.words.mark, r1.at.fill, 3);

      step(`High Contrast, ${scheme}: the focus on another row, on Show earlier or the first; the reader's stays the one chosen`);
      const OTHER = `${OL} .te-li:has(+ .te-li > .te-row[aria-current=location]) > .te-row`;
      const first = await app.run(`!!${q(`${OL} .te-earlier`)}`) ? `${OL} .te-earlier` : `${OL} .te-row`;
      for (const sel of [OTHER, first]) {
        await keyFocus(app, sel);
        assert.deepEqual(await before(sel), { bg: CLEAR, shadow: FOCUS, outline: "none" }, sel);
        assert.deepEqual(await before(HERE), FILL);
      }
      const filled = () => app.run(`[...document.querySelectorAll('.th > .te-ol .te-row')].filter((r) => getComputedStyle(r, '::before').backgroundColor === __sys.Highlight).length`);
      assert.equal(await filled(), 1);

      step(`High Contrast, ${scheme}: a step pointed at lights the row it goes to; the reader's own steps back to a line`);
      // Up from the last by the row it is on: read past its own top, back would go to that row itself.
      const [bx, by] = await part(".te-step[data-dir=back]");
      await mouse("mouseMoved", bx, by);
      await app.until(`!!${q(LIT)}`, 3_000);
      if (await app.run(`${q(LIT)} === ${q(HERE)}`)) {
        assert.deepEqual(await before(HERE), FILL, "the row lit is the reader's: chosen, once");
        await mouse("mousePressed", bx, by, { button: "left", buttons: 1, clickCount: 1 });
        await mouse("mouseReleased", bx, by, { button: "left", clickCount: 1 });
        await app.until(`${q(LIT)} && ${q(LIT)} !== ${q(HERE)}`, 6_000);
      }
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await sleep(400);
      assert.deepEqual(await before(LIT), FILL);
      assert.deepEqual(await before(HERE), { bg: CLEAR, shadow: ring([sys.ButtonBorder, 1]), outline: "none" });
      const quiet = await app.run(`[${q(HERE)}, ...${q(HERE)}.querySelectorAll('.te-no, .te-rn, .te-mk, .te-tk, .te-ri')].map((e) => getComputedStyle(e).color)`);
      assert.ok(quiet.every((c) => c === sys.CanvasText), J(quiet));
      assert.equal(await filled(), 1, "never two that look chosen");
      assert.equal((await paint(`${OL} .te-here`)).bg, CLEAR);
      const r2 = await pixels(app, { at: { lit: mid(LIT, "b.left + 6"), here: mid(HERE, "b.left + 6"), line: mid(HERE, "b.left + 0.5") }, words: { lit: q(`${LIT} .te-rn`), here: q(`${HERE} .te-rn`) } });
      assert.ok(contrast(r2.at.lit, r2.at.here) >= 3, `the lit row stands apart from the reader's: ${J(r2.at)}`);
      assert.ok(contrast(r2.at.line, r2.at.here) >= 3, `the reader's keeps a line: ${J(r2.at)}`);
      legible("the lit row", r2.words.lit, r2.at.lit);
      legible("the reader's, stepped back", r2.words.here, r2.at.here);
      await keyFocus(app, HERE);
      assert.deepEqual(await before(HERE), { bg: CLEAR, shadow: FOCUS, outline: "none" }, "focused, stepped back");
      // The mark hovered while it keeps the Outline: its fill and ink stay.
      const [fx, fy] = await part(".te-trg");
      await mouse("mouseMoved", fx, fy);
      await app.until(`!${q(LIT)}`, 3_000);
      await sleep(300);
      assert.deepEqual(await before(`${RAIL} .te-trg`), FILL);
      assert.deepEqual(await inksOf(), Array(3).fill(sys.HighlightText));
      await keyFocus(app, `${RAIL} .te-trg`);
      assert.deepEqual(await before(`${RAIL} .te-trg`), { ...FILL, shadow: TWO }, "on, and focused");
      await marked("on its fill, focused");
      await markRing(app, `${scheme}, the Outline open`, sys.CanvasText, sys.Canvas);
      await mouse("mouseMoved", 5, 5);

      step(`High Contrast, ${scheme}: the filter: a track's edge, one kind chosen, the focus on either`);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await sleep(300);
      assert.deepEqual(await before(`${OL} .te-seg`), { bg: sys.Canvas, shadow: ring([sys.ButtonBorder, 1]), outline: "none" });
      assert.deepEqual(await before(ON), FILL);
      const kinds = await app.run(`[...document.querySelectorAll('.th > .te-ol .te-pill')].map((p) => [p.getAttribute('aria-pressed'), ...[...p.children].map((c) => getComputedStyle(c).color)])`);
      assert.equal(kinds.filter(([on]) => on === "true").length, 1);
      for (const [on, ...of] of kinds) assert.ok(of.length === 2 && of.every((c) => c === (on === "true" ? sys.HighlightText : sys.ButtonText)), J(kinds));
      const OFF = `${OL} .te-pill[aria-pressed=false]`;
      const r3 = await pixels(app, { at: { on: mid(ON, "b.left + 6"), off: mid(OFF, "b.left + 6") }, words: { on: q(`${ON} > span`), n: q(`${ON} > .te-pill-n`), off: q(`${OFF} > span`) } });
      assert.ok(contrast(r3.at.on, r3.at.off) >= 3, `the kind chosen stands apart: ${J(r3.at)}`);
      legible("the kind chosen", r3.words.on, r3.at.on);
      legible("its count", r3.words.n, r3.at.on);
      legible("another kind", r3.words.off, r3.at.off);
      await keyFocus(app, ON);
      assert.deepEqual(await before(ON), { ...FILL, shadow: INSIDE });
      await keyFocus(app, OFF);
      assert.deepEqual(await before(OFF), { bg: CLEAR, shadow: FOCUS, outline: "none" });

      step(`High Contrast, ${scheme}: a drag: the mark's middle filled, the row under the hand the one chosen`);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until(`!${q(OL)}`, 3_000);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await mouse("mouseMoved", fx, fy);
      await mouse("mousePressed", fx, fy, { button: "left", buttons: 1, clickCount: 1 });
      for (const dy of [-10, -26, -44, -56]) {
        await mouse("mouseMoved", fx, fy + dy, { button: "left", buttons: 1 });
        await sleep(40);
      }
      await app.until(`!!${q(`${RAIL}[data-scrub]`)} && !!${q(LIT)}`, 2_000);
      await sleep(400);
      assert.equal((await before(`${RAIL} .te-trg`)).bg, sys.Highlight);
      assert.deepEqual(await inksOf(), Array(3).fill(sys.HighlightText));
      await marked("dragged");
      assert.equal((await before(LIT)).bg, sys.Highlight);
      assert.deepEqual([(await before(HERE)).bg, await filled()], [CLEAR, 1]);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await mouse("mouseMoved", 5, 5, { button: "left", buttons: 1 });
      await mouse("mouseReleased", 5, 5, { button: "left", clickCount: 1 });
      await app.until(`!${q(OL)}`, 3_000);

      step(`High Contrast, ${scheme}: Deliverables and files: its kind chosen, and the focus`);
      await app.run(`document.querySelector('.thh .te-ab').click()`);
      await app.until(`!!document.querySelector('.th > .te-assets .te-pill[aria-pressed=true]')`, 5_000);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await sleep(400);
      const DON = ".th > .te-assets .te-pill[aria-pressed=true]", DOFF = ".th > .te-assets .te-pill[aria-pressed=false]";
      const don = await paint(DON);
      assert.deepEqual([don.bg, don.ink, (await paint(DOFF)).ink], [sys.Highlight, sys.HighlightText, sys.ButtonText]);
      await keyFocus(app, DON);
      assert.equal((await paint(DON)).shadow, INSIDE);
      await keyFocus(app, DOFF);
      assert.equal((await paint(DOFF)).shadow, FOCUS);
      await marks(sys, `${scheme}, a mouse`);
      // Pointed at, a row lifts its mark's own dimness: not here, where it has none.
      const [rx, ry] = await app.run(mid(".th > .te-assets .te-rb"));
      await mouse("mouseMoved", rx, ry);
      await sleep(300);
      assert.equal((await paint(".th > .te-assets .te-rb > .te-ri")).opacity, "1", "a mark, its row pointed at");
      await mouse("mouseMoved", 5, 5);
      await field(sys, `${scheme}, a mouse`, 32);
      await app.run(`document.querySelector('.thh .te-ab').click()`);
      await app.until(`!document.querySelector('.th > .te-assets')`, 5_000);
      // At the live end again, as it opened.
      await app.run(`(document.querySelector('.th .desk-dn')?.click(), true)`);
      await app.until(`!document.querySelector('.th .desk-dn')`, 8_000);
      await sleep(900);
    }

    step("without it, none of that is drawn");
    await forced(app, null);
    await sleep(400);
    assert.equal((await plain()).rail, "none");
    await app.run(`${q(`${RAIL} .te-trg`)}.click()`);
    await app.until(`${q(OL)}?.dataset.mode === 'pop'`, 5_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(500);
    assert.deepEqual(await app.run(`__edge(${J(OL)})`), Array(4).fill(null), "no frame");
    for (const sel of [`${OL} .te-seg`, ON, HERE, `${RAIL} .te-trg`]) assert.equal((await before(sel)).shadow, "none", sel);
    assert.equal((await before(HERE)).bg, CLEAR, "the mark glides under the reader's row");
    assert.ok(Math.abs((await app.run(`(${ALPHA_OF})(__hc(${J(`${OL} .te-here`)}).bg)`)) - 0.09) < 0.015, "and is the one fill");
    await app.run(`${q(`${RAIL} .te-trg`)}.click()`);
    await app.until(`!${q(OL)}`, 3_000);

    let thumbs = 0;
    for (const [mode, width, height, mobile, edges] of [["over", 834, 1194, false, [0, 0, 0, 1]], ["sheet", 390, 844, true, [1, 1, 0, 1]]]) {
      await forced(app, null);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await reload(app);
      await openThread(app, w.project, w.thread);
      for (const scheme of ["dark", "light"]) {
        step(`High Contrast, ${scheme}: the Outline ${mode === "over" ? "over the pane: a line at its leading edge" : "from the foot: a line round it, open at the foot, and its grip"}`);
        await forced(app, scheme);
        const sys = await app.run(HC);
        await more(app);
        await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
        await app.until(`${q(OL)}?.dataset.mode === ${J(mode)} && ${q(OL)}.getAnimations().every((a) => a.playState === 'finished')`, 5_000);
        await sleep(500);
        assert.deepEqual(await app.run(`__edge(${J(OL)})`), edges.map((e) => (e ? sys.CanvasText : null)));
        const f = await app.run(FACTS);
        assert.deepEqual(checkGrid(f), []);
        assert.ok(f.outline.left >= 0 && f.outline.right <= f.vw && !f.overflowX, `within the screen: ${J([f.outline.left, f.outline.right, f.vw])}`);
        if (mode === "sheet") assert.equal((await paint(`${OL} > .u-grab`)).bg, sys.CanvasText, "the grip");
        assert.equal((await before(HERE)).bg, sys.Highlight);
        assert.equal((await before(ON)).bg, sys.Highlight);
        if (await thumbOf(app, sys)) thumbs++;
        const CLOSE = `${OL} .te-x`;
        await app.run(`(document.activeElement?.blur?.(), true)`);
        await sleep(300);
        // A clear line is no ring: the shared rule keeps one there for the states that colour it.
        assert.ok(["none", ring([CLEAR, 1])].includes((await paint(CLOSE)).shadow), `no ring on Close but the focus's: ${J(await paint(CLOSE))}`);
        await keyFocus(app, CLOSE);
        assert.deepEqual(await paint(CLOSE), { bg: sys.Canvas, ink: sys.ButtonText, shadow: ring([sys.CanvasText, 2]), outline: "none", opacity: "1" }, "Close, focused");
        const x = await ringOf(app, CLOSE, sys.CanvasText, sys.Canvas, { pseudo: null, words: `${CLOSE} > *` });
        assert.ok(x.whole === 1 && x.over === 0, `Close's ring is whole: ${J(x)}`);
        await app.run(`${q(`${OL}-scrim`)}.click()`);
        await app.until(`!${q(OL)}`, 3_000);

        step(`High Contrast, ${scheme}: the drawer ${mode === "over" ? "over the pane" : "from the foot"}, under a finger: its search field`);
        await app.run(`document.querySelector('.thh .te-ab').click()`);
        await app.until(`document.querySelector('.th > .te-assets')?.dataset.mode === ${J(mode)} && document.querySelector('.th > .te-assets').getAnimations().every((a) => a.playState === 'finished')`, 5_000);
        await sleep(500);
        const A = ".th > .te-assets", GRIP = `${A} .te-in`;
        assert.deepEqual(await app.run(`__edge(${J(A)})`), edges.map((e) => (e ? sys.CanvasText : null)), "the drawer's frame, as the Outline's");
        const frame = await frameOf(app, A, mode, sys);
        console.log(`the drawer's frame, ${scheme}, ${mode}: ${J(frame)}`);
        for (const [side, f] of Object.entries(frame)) assert.ok(f.whole === 1 && f.clear >= 0.95, `the drawer's ${side}: ${J(frame)}`);
        const inside = await app.run(FACTS);
        assert.ok(inside.assets.left >= 0 && inside.assets.right <= inside.vw && !inside.overflowX, `within the screen: ${J([inside.assets.left, inside.assets.right, inside.vw])}`);
        if (mode === "sheet") {
          assert.equal((await paint(GRIP, "::before")).bg, sys.CanvasText, "the drawer's grip");
          const grip = (await pixels(app, { at: { on: mid(GRIP, "(b.left + b.right) / 2", "b.top + 10"), by: mid(GRIP, "(b.left + b.right) / 2 + 24", "b.top + 10") } })).at;
          assert.ok(contrast(grip.on, grip.by) >= 7, `the drawer's grip is seen: ${J(grip)}`);
        }
        await marks(sys, `${scheme}, a finger, ${mode}`);
        await field(sys, `${scheme}, a finger, ${mode}`, 40);
        await app.run(`document.querySelector('.th > .te-assets .te-x').click()`);
        await app.until(`!document.querySelector('.th > .te-assets')`, 5_000);
      }
    }

    step("Find's linked results: over the pane a line of their own, from the foot a frame open there, and neither changed without High Contrast");
    // The last a narrow window under a mouse, whose own scroll bar is a box with arrows.
    for (const [mode, width, height, mobile, edges, finger] of [["over", 834, 1194, false, [0, 0, 0, 1], true], ["sheet", 390, 844, true, [1, 1, 0, 1], true], ["sheet", 560, 700, false, [1, 1, 0, 1], false]]) {
      const A = ".th > .te-assets", F = ".th > .lnp.tf-frame", by = `${mode} at ${width}, ${finger ? "a finger" : "a mouse"}`;
      await forced(app, null);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
      await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await reload(app);
      await openThread(app, w.project, w.thread);
      await app.run(HC);
      await app.run(`document.querySelector('.thh .te-ab').click()`);
      await app.until(`document.querySelector('.th > .te-assets')?.dataset.mode === ${J(mode)}`, 5_000);
      assert.deepEqual(await app.run(`__edge('.th > .te-assets')`), Array(4).fill(null), `${mode}: the drawer has no frame`);
      const dim = await app.run(`['.te-qi', '.te-rb > .te-ri'].map((s) => { const e = getComputedStyle(document.querySelector('.th > .te-assets ' + s)); return [e.opacity, e.zIndex]; })`);
      assert.deepEqual(dim, [["0.55", "auto"], ["0.6", "auto"]], `${mode}: its glass and marks stay quiet`);
      if (mode === "sheet") {
        for (const scheme of ["dark", "light"]) {
          await forced(app, scheme);
          await mouse("mouseMoved", 5, 5);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await sleep(500);
          const sys = await app.run(HC), frame = await frameOf(app, A, mode, sys);
          for (const [side, f] of Object.entries(frame)) assert.ok(f.whole === 1 && f.clear >= 0.95, `the drawer's ${side}, ${scheme}, ${by}: ${J(frame)}`);
          await barOf(app, A, ".te-bd", sys, `the drawer, ${scheme}, ${by}`);
        }
        // Filtered short, its bar goes and no row moves.
        const jump = () => app.run(`(() => { const l = document.querySelector('${A} .te-bd'), b = l.querySelector('.te-rj').getBoundingClientRect(); return { x: [b.left, b.right], rows: l.querySelectorAll('.te-rb').length, scrolls: l.scrollHeight > l.clientHeight + 1 }; })()`);
        const full = await jump();
        await app.run(`(document.querySelector('${A} .te-q').focus(), true)`);
        await app.send("Input.insertText", { text: "plan" });
        await app.until(`document.querySelectorAll('${A} .te-rb').length < ${full.rows}`, 3_000);
        await sleep(200);
        const short = await jump();
        assert.deepEqual([full.scrolls, short.scrolls, short.x], [true, false, full.x], `${by}: ${J({ full, short })}`);
        await forced(app, null);
      }
      await app.run(`document.querySelector('.th > .te-assets .te-x').click()`);
      await app.until(`!document.querySelector('.th > .te-assets')`, 5_000);
      await app.run(`(document.querySelector('.th .tf-open').click(), true)`);
      await app.until(`!!document.querySelector('.th .tf-in')`, 5_000);
      await app.run(`(document.querySelector('.th .tf-in').focus(), true)`);
      await app.send("Input.insertText", { text: "the" });
      await app.run(`(() => { const b = document.querySelector('.th .tf-opts .tf-t[aria-pressed]'); if (b.getAttribute('aria-pressed') !== 'true') b.click(); return true; })()`);
      await app.until(`${q(F)}?.dataset.mode === ${J(mode)} && !!${q(`${F} .tf-ph`)} && ${q(F)}.getAnimations().every((a) => a.playState === 'finished')`, 20_000);
      // Every match, not the first four alone: more than the sheet holds.
      await app.until(`!!${q(`${F} .tf-pt-more`)}`, 10_000);
      await app.run(`(${q(`${F} .tf-pt-more`)}.click(), true)`);
      await app.until(`!${q(`${F} .tf-pt-more`)}`, 5_000);
      await mouse("mouseMoved", 5, 5);
      await sleep(600);
      const box = () => app.run(`(() => { const b = ${q(F)}.getBoundingClientRect(); return [b.left, b.top, b.width, b.height]; })()`);
      const [bare, size] = [await app.run(`__edge(${J(F)})`), await box()];
      assert.deepEqual(bare.map((e) => !!e), mode === "over" ? [false, false, false, true] : Array(4).fill(false), `${mode}: without High Contrast: ${J(bare)}`);
      for (const scheme of ["dark", "light"]) {
        await forced(app, scheme);
        await sleep(400);
        const sys = await app.run(HC);
        assert.deepEqual((await app.run(`__edge(${J(F)})`)).map((e) => !!e), edges.map(Boolean), `${scheme}, ${mode}: Find's results' frame`);
        const frame = await frameOf(app, F, mode, sys);
        console.log(`Find's results' frame, ${scheme}, ${mode}: ${J(frame)}`);
        for (const [side, f] of Object.entries(frame)) assert.ok(f.whole === 1 && f.clear >= 0.95, `Find's results' ${side}: ${J(frame)}`);
        if (mode === "sheet") await barOf(app, F, ".lnp-bd", sys, `Find's results, ${scheme}, ${by}`);
        await markOf(app, `${F} mark.tf-mk`, sys, `${scheme}, ${by}`);
        assert.deepEqual(await box(), size, `${scheme}, ${mode}: nothing moves`);
      }
    }

    // On its side with the sidebar folded: the capsule at a finger's size, whose ring stands in from its box.
    await forced(app, null);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1194, height: 834, deviceScaleFactor: 0, mobile: false });
    await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
    await reload(app);
    await openThread(app, w.project, w.thread);
    await app.until(`!!${q(`${RAIL}[data-coarse]`)}`, 5_000);
    for (const scheme of ["dark", "light"]) {
      step(`High Contrast, ${scheme}: a finger's capsule: the ring round the mark whole, the Outline closed and open, and the list's thumb`);
      await forced(app, scheme);
      const sys = await app.run(HC);
      await keyFocus(app, `${RAIL} .te-trg`);
      await marked("a finger's, focused");
      await markRing(app, `${scheme}, a finger's, the Outline closed`, sys.CanvasText, sys.Canvas);
      await app.run(`${q(`${RAIL} .te-trg`)}.click()`);
      await app.until(`${q(`${RAIL} .te-trg`)}.classList.contains('on') && ${q(OL)}?.dataset.mode === 'pop' && ${q(OL)}.getAnimations().every((a) => a.playState === 'finished')`, 5_000);
      await sleep(400);
      if (await thumbOf(app, sys)) thumbs++;
      await keyFocus(app, `${RAIL} .te-trg`);
      assert.deepEqual(await inksOf(), Array(3).fill(sys.HighlightText));
      await marked("a finger's, on its fill, focused");
      await markRing(app, `${scheme}, a finger's, the Outline open`, sys.CanvasText, sys.Canvas);
      await app.run(`${q(`${RAIL} .te-trg`)}.click()`);
      await app.until(`!${q(OL)}`, 3_000);
    }
    assert.ok(thumbs >= 2, `the thumb was seen where a list scrolls: ${thumbs}`);
  } finally {
    await app.close();
  }
});

/** The Outline's list as it is now, in the page: what `filtered` says of a frame. */
const LISTED = (no = null) => `(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'), h = l.querySelector('.te-here'), c = l.querySelector('.te-row[aria-current=location]'), b = l.getBoundingClientRect(), r = c?.getBoundingClientRect(), m = h?.getBoundingClientRect(); return { rows: l.querySelectorAll('.te-row').length, past: l.scrollHeight - l.clientHeight, top: Math.round(l.scrollTop), bar: l.offsetWidth - l.clientWidth, sb: l.style.getPropertyValue('--_sb'), above: l.hasAttribute('data-above'), below: l.hasAttribute('data-below'), seen: r ? r.top >= b.top - 0.5 && r.bottom <= b.bottom + 0.5 : null, here: m && r ? Math.round((m.top + m.bottom - r.top - r.bottom) * 5) / 10 : null, mark: !!h, near: ${no === null ? null : NEAR(no)} }; })()`;
const listed = (app) => app.run(LISTED());
/** Presses a kind of the filter and reads the Outline's list as each frame has it, from the one the press is drawn in on, for a second:
 * what it has to scroll to and how far down it is, the room its bar takes and the room it was told (`--_sb`), its ends, the
 * reader's row (`seen`: whole inside the list; null with none) and the mark off it; with `no`, the row nearest the landmark
 * of that number (`NEAR`). */
const filtered = (app, kind, no = null) => app.run(`(async () => {
  const l = document.querySelector('.th > .te-ol .te-ol-list'), out = [];
  const read = (ms) => out.push({ ms: Math.round(ms), ...${LISTED(no)} });
  [...document.querySelectorAll('.th > .te-ol .te-pill')].find((p) => p.textContent.startsWith(${J(kind)})).click();
  const t0 = performance.now();
  for (let ms = 0; ms < 1_000; ms = performance.now() - t0) { await new Promise(requestAnimationFrame); read(performance.now() - t0); }
  return out;
})()`);
/** A frame of it that says its own: the bar's room as it is, a fade at an end with more past it and at no other. */
const ownEnds = (x) => x.sb === `${x.bar}px` && x.above === x.top > 1 && x.below === x.past - x.top > 1;

/** The Outline opened, by its mark or from More, and at rest: its rows, the reader's, and how far down it opened. */
const openedAt = async (app, mode) => {
  if (await app.run(`!!document.querySelector('.th > .te-rail .te-trg')`)) await app.run(`(document.querySelector('.th > .te-rail .te-trg').click(), true)`);
  else {
    await more(app);
    await app.run(`[...${menuOpen}.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.includes('Turn outline')).click()`);
  }
  await app.until(`document.querySelector('.th > .te-ol')?.dataset.mode === ${J(mode)} && document.querySelector('.th > .te-ol').getAnimations().every((a) => a.playState === 'finished')`, 5_000);
  await sleep(500);
  return app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'); return { rows: l.querySelectorAll('.te-row').length, kind: l.querySelector('.te-row[aria-current=location]')?.dataset.kind ?? null, top: Math.round(l.scrollTop), past: l.scrollHeight - l.clientHeight }; })()`);
};

/** A key pressed as a person does, and what has the focus after: the number of its row, or what it is; how far down the
 * list is, and which of it Tab stops at. */
const KEYS = { Tab: 9, ArrowDown: 40, ArrowUp: 38, Home: 36, End: 35 };
async function pressed(app, key, shift = false) {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code: key, windowsVirtualKeyCode: KEYS[key], modifiers: shift ? 8 : 0 });
  await sleep(150);
  return app.run(`(() => {
    const l = document.querySelector('.th > .te-ol .te-ol-list'), a = document.activeElement, b = l.getBoundingClientRect(), r = a.getBoundingClientRect();
    const said = (e) => e.matches('.te-row') ? Number(e.querySelector('.te-no').textContent) : e.matches('.te-earlier') ? 'earlier' : e.matches('.te-pill') ? 'filter' : l.contains(e) ? 'list' : 'out';
    return { at: said(a), stops: [...l.querySelectorAll('button')].filter((e) => e.tabIndex >= 0).map(said), top: Math.round(l.scrollTop), whole: l.contains(a) ? r.top >= b.top - 0.5 && r.bottom <= b.bottom + 0.5 : null };
  })()`);
}
/** The fill of the row the keys are on, and of the reader's place (null with none), once neither is on its way to another. */
const tones = async (app) => {
  await sleep(300);
  return app.run(`(() => { const alpha = ${ALPHA_OF}, l = document.querySelector('.th > .te-ol .te-list'), r = l.querySelector(':is(.te-row, .te-earlier):focus-visible'), h = l.querySelector('.te-here'); return { focus: r && alpha(getComputedStyle(r, '::before').backgroundColor), here: h && alpha(getComputedStyle(h).backgroundColor) }; })()`);
};
const about = (a, b) => a !== null && Math.abs(a - b) < 0.015;
/** The focus on the filter's last kind, as Tab leaves it there: the next stop is the list. */
const onFilter = (app) => app.run(`([...document.querySelectorAll('.th > .te-ol .te-pill')].at(-1).focus({ preventScroll: true, focusVisible: true }), Math.round(document.querySelector('.th > .te-ol .te-ol-list').scrollTop))`);

/** The mark put 3000px down the list and the list scrolled as far as it goes: how far that is, with it there and as it was. */
const farMark = (app) => app.run(`(() => {
  const l = document.querySelector('.th > .te-ol .te-ol-list'), h = l.querySelector('.te-here'), was = h.style.transform, top = l.scrollTop;
  const most = () => { l.scrollTop = 1e6; const v = Math.round(l.scrollTop); l.scrollTop = top; return [v, l.scrollHeight - l.clientHeight]; };
  const before = most();
  h.style.transition = 'none';
  h.style.transform = 'translateY(3000px)';
  const down = Math.round(h.getBoundingClientRect().top - l.getBoundingClientRect().top + l.scrollTop), after = most();
  h.style.transform = was;
  h.offsetTop;
  h.style.transition = '';
  return { down, before, after };
})()`);

// itm_01MAM9CD: All to Asks with the reader at an ask. The mark glided to it from where that row stood in the long list, the
// short one was measured with it still down there, and nothing measured it again: its rows 8px out and a fade at its foot.
// itm_01MATJXN: and back to All, a list that scrolls stood at its top, the reader's row out of sight under its foot.
test("a filter that keeps the reader's row in a short list: nothing to scroll to, no bar's room and no fade, from the first frame on; back to every kind, their row in sight", LONG, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const OL = ".th > .te-ol";
  try {
    await app.listen();
    const w = await seeded(app);
    // As it is, in High Contrast's two palettes, right to left (`rtl`) and with less motion (`calm`). `scrolls`: every kind is
    // more than the list shows.
    const views = [
      { name: "a computer, beside the capsule", mode: "pop", width: 1440, height: 900, as: [null, "dark", "light", "rtl", "calm"] },
      { name: "a short window, beside the capsule", mode: "pop", width: 1440, height: 600, scrolls: true, as: [null, "dark", "rtl", "calm"] },
      { name: "a narrow window, from the foot", mode: "sheet", width: 560, height: 900, as: [null, "dark"] },
      { name: "a tablet upright, over the pane", mode: "over", width: 834, height: 1194, touch: true, as: [null, "dark"] },
      { name: "a tablet on its side, beside the capsule", mode: "pop", width: 1194, height: 834, touch: true, folded: true, scrolls: true, as: [null, "dark"] },
      { name: "a phone, from the foot", mode: "sheet", width: 390, height: 844, touch: true, mobile: true, scrolls: true, as: [null, "dark", "rtl", "calm"] },
    ];
    const SAID = { dark: "High Contrast dark", light: "High Contrast light", rtl: "Dark, right to left", calm: "Dark, less motion" };
    const opened = (mode) => openedAt(app, mode);
    for (const v of views) {
      await forced(app, null);
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: !!v.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", v.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(${v.folded ? `localStorage.setItem("pill.sidebar.collapsed.v1", "1")` : `localStorage.removeItem("pill.sidebar.collapsed.v1")`}, true)`);
      for (const as of v.as) {
        const what = `${v.name}, ${SAID[as] ?? "Dark"}`;
        step(`the filter, ${what}`);
        if (as === "calm") await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
        else await forced(app, as === "rtl" ? null : as);
        await reload(app);
        // Open at its end, the reader is at its last ask.
        await openThread(app, w.project, w.thread);
        if (as === "rtl") await app.run(`(document.documentElement.dir = "rtl", true)`).then(() => sleep(600));
        const all = await opened(v.mode);
        assert.equal(await app.run(`getComputedStyle(document.querySelector('${OL}')).direction`), as === "rtl" ? "rtl" : "ltr", what);
        if (as === "calm") assert.equal(await app.run(`matchMedia('(prefers-reduced-motion: reduce)').matches`), true, what);
        assert.equal(all.kind, "ask", `${what}: the reader at an ask: ${J(all)}`);
        const asks = await filtered(app, "Asks");
        console.log(`All to Asks, ${what}: ${J({ all, frames: asks.length, first: asks[0], mid: asks.find((f) => f.ms >= 120), last: asks.at(-1) })}`);
        assert.ok(asks.length >= 5 && asks[0].ms < 200 && asks.at(-1).ms >= 900, `${what}: read as it went: ${J(asks.map((f) => f.ms))}`);
        assert.ok(asks[0].rows >= 2 && asks[0].rows < all.rows, `${what}: a shorter list: ${J(asks[0])}`);
        const wrong = asks.filter((f) => f.past !== 0 || f.bar !== 0 || f.sb !== "0px" || f.above || f.below || !f.seen);
        assert.deepEqual(wrong.slice(0, 3), [], `${what}: ${wrong.length} of ${asks.length} frames with something to scroll to`);
        assert.deepEqual(asks.filter((f) => f.here === null || Math.abs(f.here) > 1).slice(0, 3), [], `${what}: the mark on its row at once`);
        // Its rows on the Outline's one grid, 20px in at both ends: 8px out was the bar's room, given back for no bar.
        const f = await app.run(FACTS);
        assert.deepEqual(checkGrid(f), [], what);
        // Wherever the mark is, the box has nothing more to scroll to, and goes nowhere when it is asked to.
        const far = await farMark(app);
        assert.ok(far.down > 2_900, `${what}: the mark is down there: ${J(far)}`);
        assert.deepEqual([far.before, far.after], [[0, 0], [0, 0]], `${what}: the mark 3000px down`);
        // And back: the long list says what it has, its bar's room and its ends its own, and stands as it opened, the
        // reader's row in sight.
        const back = await filtered(app, "All");
        console.log(`Asks to All, ${what}: ${J({ first: back[0], last: back.at(-1) })}`);
        const sound = (x) => x.rows === all.rows && ownEnds(x) && x.seen && x.top === all.top && x.here !== null && Math.abs(x.here) <= 1;
        assert.deepEqual(back.filter((x) => !sound(x)).slice(0, 3), [], `${what}: back to every kind: ${J(all)}`);
        assert.equal(all.past > 0, !!v.scrolls, `${what}: ${J(all)}`);
        // At the thread's end, their row is the last: the list was taken down to it.
        if (v.scrolls) assert.ok(all.top > 1, `${what}: ${J(all)}`);
        const long = await farMark(app);
        assert.ok(long.down > 2_900, `${what}: ${J(long)}`);
        assert.deepEqual(long.after, long.before, `${what}: every kind, the mark 3000px down`);
      }
    }

    step("a kind the reader's own landmark is not of: no mark, nothing to scroll to; back to every kind, their row in the middle of the list");
    await forced(app, null);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 600, deviceScaleFactor: 0, mobile: false });
    await app.run(`(localStorage.removeItem("pill.sidebar.collapsed.v1"), true)`);
    await reload(app);
    await openThread(app, w.project, w.thread);
    for (let i = 0; i < 6; i++) assert.ok(await hopped(app, -1), `up to landmark ${i + 1} from the end`);
    await settled(app);
    const amid = await opened("pop");
    assert.ok(amid.kind && amid.kind !== "ask", `the reader at no ask: ${J(amid)}`);
    assert.ok(amid.top > 1 && amid.top < amid.past - 1, `opened on it, with more past both ends: ${J(amid)}`);
    const none = await filtered(app, "Asks");
    console.log(`All to Asks, the reader at none: ${J({ amid, first: none[0], last: none.at(-1) })}`);
    assert.deepEqual(none.filter((x) => x.mark || x.seen !== null || x.past !== 0 || x.top !== 0 || !ownEnds(x)).slice(0, 3), []);
    const again = await filtered(app, "All");
    console.log(`Asks to All, their row amid the list: ${J({ first: again[0], last: again.at(-1) })}`);
    assert.deepEqual(again.filter((x) => x.rows !== amid.rows || !ownEnds(x) || !x.seen || x.top !== amid.top || x.here === null || Math.abs(x.here) > 1).slice(0, 3), []);

    step("two kinds pressed a frame apart: the mark is held still for the second's own two frames, never let go by the first's");
    const twice = await app.run(`(async () => {
      const l = document.querySelector('${OL} .te-ol-list'), frame = () => new Promise(requestAnimationFrame), now = () => document.timeline.currentTime;
      const press = (k) => [...document.querySelectorAll('${OL} .te-pill')].find((p) => p.textContent.startsWith(k)).click();
      const gone = [], frames = [];
      const seen = new MutationObserver(() => { if (!l.hasAttribute('data-still')) gone.push(now()); });
      seen.observe(l, { attributes: true, attributeFilter: ['data-still'] });
      let on = true;
      const tick = () => { frames.push(now()); if (on) requestAnimationFrame(tick); };
      requestAnimationFrame(tick);
      await frame();
      press('Asks');
      await frame();
      press('All');
      const at = now();
      for (let i = 0; i < 12; i++) await frame();
      on = false;
      seen.disconnect();
      return { let: gone.length, after: gone.map((t) => frames.filter((f) => f > at && f <= t).length), held: l.hasAttribute('data-still') };
    })()`);
    assert.deepEqual(twice, { let: 1, after: [2], held: false });

    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    for (const calm of [false, true]) {
      step(`within one list the mark ${calm ? "is on its row at once with less motion" : "still glides to its row"}, and gives it nothing to scroll to on the way`);
      await app.send("Emulation.setEmulatedMedia", { features: calm ? [{ name: "prefers-reduced-motion", value: "reduce" }] : [] });
      await reload(app);
      await openThread(app, w.project, w.thread);
      await opened("pop");
      const glide = await app.run(`(async () => {
        const l = document.querySelector('${OL} .te-ol-list'), out = [], was = l.querySelector('.te-row[aria-current=location]');
        l.querySelector('.te-row').click();
        const t0 = performance.now();
        while (performance.now() - t0 < 4_000) {
          await new Promise(requestAnimationFrame);
          const h = l.querySelector('.te-here'), c = l.querySelector('.te-row[aria-current=location]');
          if (h && c && c !== was) out.push({ off: Math.round(Math.abs(h.getBoundingClientRect().top + h.getBoundingClientRect().bottom - c.getBoundingClientRect().top - c.getBoundingClientRect().bottom) * 5) / 10, past: l.scrollHeight - l.clientHeight });
        }
        return out;
      })()`);
      console.log(`the glide${calm ? ", less motion" : ""} ${J({ frames: glide.length, between: glide.filter((g) => g.off > 1).length, last: glide.at(-1) })}`);
      assert.equal(glide.some((g) => g.off > 1), !calm, calm ? "never on its way" : "seen on its way");
      assert.ok(glide.at(-1).off <= 1, `and on its row at the end: ${J(glide.at(-1))}`);
      assert.deepEqual([...new Set(glide.map((g) => g.past))], [glide.at(-1).past], "the same to scroll to throughout");
    }

    // itm_01MAVMZ3: the kind chosen forgotten as its last row went, every kind again was no change, and stood at its top.
    // itm_01MAWYMK: and every kind is listed again by itself.
    step("the kind chosen empties while it is listed: every kind again, with no press, their row in the middle of the list as it opens");
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 600, deviceScaleFactor: 0, mobile: false });
    await reload(app);
    await openThread(app, w.project, w.thread);
    for (let i = 0; i < 6; i++) assert.ok(await hopped(app, -1), `up to landmark ${i + 1} from the end`);
    await settled(app);
    const full = await opened("pop");
    assert.ok(full.kind === "prompt" && full.top > 1, `the reader amid the list, at a prompt: ${J(full)}`);
    // Archived, a file leaves its thread at the next read of its files. (An ask dismissed or withdrawn stays, saying so.)
    const files = [w.brief, w.budget, w.show];
    assert.equal((await filtered(app, "Deliverables")).at(-1).rows, files.length);
    for (const deliverable of files) cmd(app.hub, "deliverable.archive", { deliverable, archived: true });
    await app.until(`document.querySelector('${OL} .te-pill[aria-pressed=true]')?.textContent.startsWith('All')`, 45_000);
    await settled(app);
    const refilled = await listed(app);
    await app.run(`(document.querySelector('.th > .te-rail .te-trg').click(), true)`);
    await app.until(`!document.querySelector('${OL}')`, 3_000);
    const anew = await opened("pop");
    console.log(`the files gone, every kind again: ${J({ full, refilled, anew })}`);
    assert.deepEqual([anew.rows, anew.top > 1], [full.rows - files.length, true], J(anew));
    assert.ok(refilled.rows === anew.rows && ownEnds(refilled) && refilled.seen && refilled.top === anew.top && refilled.here !== null && Math.abs(refilled.here) <= 1, J({ refilled, anew }));
  } finally {
    await app.close();
  }
});

// itm_01MAVMZ3: All scrolled down to the reader at an ask, then the prompts alone: the list stood wherever All had, rows away
// from where they are.
test("a filter that leaves the reader's row out of a long list: the row nearest it in the thread in the list's middle, none marked, from the first frame on; a thread covered lets the filter go", LONG, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.listen();
    const { project, thread } = await seedAsked(app, app.world.projects[0]);
    const go = async (more = {}) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J({ kind: "thread", id: thread, ...more })} }), true)`);
    const views = [
      { name: "a computer, beside the capsule", mode: "pop", width: 1440, height: 900 },
      { name: "a short window, beside the capsule", mode: "pop", width: 1440, height: 600, calm: true },
      { name: "a tablet upright, over the pane", mode: "over", width: 834, height: 1194, touch: true },
      { name: "a tablet on its side, beside the capsule", mode: "pop", width: 1194, height: 834, touch: true, folded: true },
      { name: "a phone, from the foot", mode: "sheet", width: 390, height: 844, touch: true, mobile: true },
    ];
    for (const v of views) {
      step(`a kind without the reader's row, ${v.name}`);
      await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: !!v.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", v.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Emulation.setEmulatedMedia", { features: v.calm ? [{ name: "prefers-reduced-motion", value: "reduce" }] : [] });
      await app.run(`(${v.folded ? `localStorage.setItem("pill.sidebar.collapsed.v1", "1")` : `localStorage.removeItem("pill.sidebar.collapsed.v1")`}, true)`);
      await reload(app);
      await go();
      await app.until(`!!document.querySelector('.th .msgs > article.ag')`, 30_000);
      await sleep(1_500);
      let all;
      const no = await readAt(app, ASKED_AT, async () => (all = await openedAt(app, v.mode)));
      assert.ok(all.kind === "ask" && all.top > 1 && all.top < all.past - 1, `${v.name}: at an ask, more past both ends: ${J(all)}`);
      /** Every frame: no row marked, the nearest prompt (the one the ask came of) in the middle, the ends their own. */
      const sound = (x) => x.rows === 56 && ownEnds(x) && x.above && x.below && !x.mark && x.seen === null && x.near.row.no === no - 1 && !checkNear(x.near).length;
      const prompts = await filtered(app, "Prompts", no);
      console.log(`All to Prompts, ${v.name}: ${J({ no, all, frames: prompts.length, first: prompts[0], last: prompts.at(-1) })}`);
      assert.ok(prompts.length >= 5 && prompts[0].ms < 200 && prompts.at(-1).ms >= 900, `${v.name}: read as it went`);
      assert.deepEqual(prompts.filter((x) => !sound(x) || x.top !== prompts[0].top).slice(0, 3), [], v.name);
      // Left where All stood, the list shows none of it: what this holds is not there anyway.
      const left = await app.run(`(() => { const l = document.querySelector('.th > .te-ol .te-ol-list'), top = l.scrollTop; l.scrollTop = ${all.top}; const n = ${NEAR(no)}; l.scrollTop = top; return n; })()`);
      assert.equal(left.row.whole, false, `${v.name}: ${J(left)}`);
      // From the asks, a short list at its top, the same; and every kind again, their own row as it opened.
      const asks = await filtered(app, "Asks", no);
      assert.deepEqual(asks.filter((x) => x.rows !== 16 || !ownEnds(x) || !x.seen || x.near.row.no !== no).slice(0, 3), [], v.name);
      const again = await filtered(app, "Prompts", no);
      assert.deepEqual(again.filter((x) => !sound(x) || x.top !== prompts[0].top).slice(0, 3), [], `${v.name}: from the asks`);
      const back = await filtered(app, "All", no);
      assert.deepEqual(back.filter((x) => x.rows !== all.rows || !ownEnds(x) || !x.seen || x.top !== all.top || x.here === null || Math.abs(x.here) > 1).slice(0, 3), [], `${v.name}: every kind again: ${J(all)}`);

      // itm_01MAWYMK: every row was a stop for Tab, and the first after the filter took the list back to its top.
      step(`Tab from the filter to the list, ${v.name}: the reader's row, or the nearest, the list left where it is; the next goes on out of it`);
      for (const [kind, row] of [["All", no], ["Prompts", no - 1]]) {
        if (kind !== "All") await filtered(app, kind, no);
        const top = await onFilter(app);
        const came = await pressed(app, "Tab");
        const landed = await tones(app);
        const down = await pressed(app, "ArrowDown");
        const on = await tones(app);
        const end = await pressed(app, "End");
        const out = await pressed(app, "Tab");
        await app.run(`(document.querySelector('.th > .te-ol .te-ol-list').scrollTop = ${top}, true)`);
        await onFilter(app);
        const again = await pressed(app, "Tab");
        const back = await pressed(app, "Tab", true);
        console.log(`Tab to the list, ${kind}, ${v.name}: ${J({ row, top, came, landed, down, on, end, out, again, back })}`);
        // The row the keys are on is the one that stands out: 12%, the reader's own stepping back to 4% while it is another's.
        const tone = (t, focus, here) => about(t.focus, focus) && (here === null ? t.here === null : about(t.here, here));
        assert.ok(kind === "All" ? tone(landed, 0.07, 0.09) : tone(landed, 0.12, null), `${v.name}, ${kind}: come to: ${J(landed)}`);
        assert.ok(tone(on, 0.12, kind === "All" ? 0.04 : null), `${v.name}, ${kind}: after Down: ${J(on)}`);
        assert.ok(top > 1, `${v.name}, ${kind}: not at its top`);
        assert.deepEqual(came, { at: row, stops: [row], top, whole: true }, `${v.name}, ${kind}`);
        assert.ok(down.at > row && down.whole && end.at > down.at && end.whole, `${v.name}, ${kind}: Down and End: ${J({ down, end })}`);
        assert.deepEqual([down.stops, end.stops], [[down.at], [end.at]], `${v.name}, ${kind}: the stop goes with the focus`);
        assert.ok(!["list", "earlier"].includes(out.at) && typeof out.at !== "number", `${v.name}, ${kind}: on out of the list, not row by row: ${J(out)}`);
        assert.deepEqual(out.stops, [row], `${v.name}, ${kind}: and the stop is theirs again`);
        assert.deepEqual(again, came, `${v.name}, ${kind}: come to again, their row, not the one left`);
        assert.equal(back.at, "filter", `${v.name}, ${kind}: Shift+Tab, the filter`);
      }
      await filtered(app, "All", no);
    }

    step("covered by the phone's Lineage with the asks alone listed: the Outline goes, its filter with it, and the keys hop every kind");
    await filtered(app, "Asks");
    await go({ lineage: true });
    await app.until(`!!document.querySelector('.th[data-covered]') && !document.querySelector('.th > .te-ol')`, 10_000);
    await go();
    await app.until(`!!document.querySelector('.th:not([data-covered]) .msgs > article.ag')`, 10_000);
    await settled(app);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const next = await hopped(app, 1);
    console.log(`the hop after ${J(ASKED_AT)}: ${J(next)}`);
    assert.ok(next && next.ask === null && next.text.includes(AFTER_ASKED), `the prompt after it, not the next ask: ${J(next)}`);
    await openedAt(app, "sheet");
    assert.equal(await app.run(`document.querySelector('.th > .te-ol .te-pill[aria-pressed=true]').textContent.startsWith('All')`), true, "opened on every kind");
  } finally {
    await app.close();
  }
});

// itm_01MAWYMK: prompts and files alone. The last file gone while the files are listed, the filter went with them (All and one
// kind are no choice), and what was left was a list of nothing, no way back to All, and keys that went nowhere.
test("two kinds, and the one listed empties: every kind at once, the reader's row in sight, the keys hopping; the kind come again takes nothing from under them", SHORT, async (t) => {
  const app = await openApp({ width: 1440, height: 600, hover: true, signal: t.signal });
  const OL = ".th > .te-ol";
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = await newThread(app.hub, project, "Harbor launch files");
    await app.until("typeof __pill !== 'undefined' && !!__pill.the().status.member", 30_000);
    const member = await app.run("__pill.the().status.member");
    const count = 30;
    for (let i = 0; i < count; i++) {
      const entries = [{ kind: "message", from: { kind: "member", member }, text: `Harbor task ${i + 1}` }, { kind: "text", text: "Done, and noted in the plan." }];
      const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries, every_ms: 1, chunk: 400 }) }).then((x) => x.json());
      assert.ok(said.ok, J(said));
    }
    const file = (name) => registerKept(app.hub, { project, thread, name, mime: "text/markdown", bytes: Buffer.from(`# ${name}\n`, "utf8") });
    const files = [file("Launch brief.md"), file("Budget plan.md")];
    await openThread(app, project, thread);

    await readAt(app, "Harbor task 15", () => openedAt(app, "pop"));
    const full = await listed(app);
    assert.ok(full.rows === count + files.length && full.top > 1 && full.seen, `the reader amid the list: ${J(full)}`);
    const pills = () => app.run(`[...document.querySelectorAll('${OL} .te-pill')].map((p) => p.firstElementChild.textContent + (p.getAttribute('aria-pressed') === 'true' ? '*' : ''))`);
    assert.equal((await filtered(app, "Deliverables")).at(-1).rows, files.length);
    assert.deepEqual(await pills(), ["All", "Prompts", "Deliverables*"]);

    step("the files archived while they are listed: no frame of a list of nothing");
    await app.run(`(() => { globalThis.__rows = new Set(); const look = () => { const l = document.querySelector('${OL} .te-ol-list'); if (l) __rows.add(l.querySelectorAll('.te-row').length); if (globalThis.__rows) requestAnimationFrame(look); }; look(); return true; })()`);
    for (const deliverable of files) cmd(app.hub, "deliverable.archive", { deliverable, archived: true });
    await app.until(`document.querySelectorAll('${OL} .te-row').length === ${count}`, 45_000);
    await sleep(600);
    const [after, seen] = [await listed(app), await app.run(`(() => { const s = [...__rows]; globalThis.__rows = null; return s; })()`)];
    console.log(`emptied: ${J({ full, after, seen, pills: await pills() })}`);
    assert.deepEqual(await pills(), [], "one kind left: no filter");
    assert.ok(!seen.includes(0), `rows listed: ${J(seen)}`);
    assert.ok(after.seen && after.top > 1 && ownEnds(after) && after.here !== null && Math.abs(after.here) <= 1, J(after));
    await app.run(`(document.activeElement?.blur?.(), true)`);
    const up = await hopped(app, -1);
    assert.ok(up?.text.includes("Harbor task 14"), `Ctrl+↑ goes to the prompt before: ${J(up)}`);

    step("a file made then: the filter again, on All");
    file("Run of show.md");
    await app.until(`document.querySelectorAll('${OL} .te-pill').length === 3`, 45_000);
    await sleep(300);
    assert.deepEqual(await pills(), ["All*", "Prompts", "Deliverables"]);
    assert.equal((await listed(app)).rows, count + 1);
  } finally {
    await app.close();
  }
});

// itm_01MAWYMK, Review 1: the file the reader had just gone to archived, their place stayed at it while the pane stood still: no
// row theirs, and the keys, which knew of no such place, went to the thread's first or last. It came and went, so each way
// is walked a few times.
test("the landmark just gone to goes: the reader is at the one beside it, its row in sight, and the keys hop from there", LONG, async (t) => {
  const app = await openApp({ width: 1440, height: 600, hover: true, signal: t.signal });
  const OL = ".th > .te-ol";
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = await newThread(app.hub, project, "Harbor launch file");
    await app.until("typeof __pill !== 'undefined' && !!__pill.the().status.member", 30_000);
    const member = await app.run("__pill.the().status.member");
    const count = 30, before = 15;
    const say = async (from, to) => {
      for (let i = from; i <= to; i++) {
        const entries = [{ kind: "message", from: { kind: "member", member }, text: `Harbor task ${i}` }, { kind: "text", text: "Done, and noted in the plan." }];
        const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries, every_ms: 1, chunk: 400 }) }).then((x) => x.json());
        assert.ok(said.ok, J(said));
      }
      await sleep(1_500);
    };
    await say(1, before);
    const deliverable = registerKept(app.hub, { project, thread, name: "Launch brief.md", mime: "text/markdown", bytes: Buffer.from("# Launch brief\n", "utf8") });
    await sleep(1_500);
    await say(before + 1, count);
    await openThread(app, project, thread);
    await openedAt(app, "pop");
    const rows = (n) => app.until(`document.querySelectorAll('${OL} .te-row').length === ${n}`, 45_000);
    await rows(count + 1);
    /** The reader's row: its task, and how far it stands from the list's head and foot, and off its middle. */
    const mine = () => app.run(`(() => { const l = document.querySelector('${OL} .te-ol-list'), c = l.querySelector('.te-row[aria-current=location]'); if (!c) return null; const b = l.getBoundingClientRect(), r = c.getBoundingClientRect(); return { task: Number(/Harbor task (\\d+)/.exec(c.textContent)?.[1]), head: Math.round(r.top - b.top), foot: Math.round(b.bottom - r.bottom), off: Math.round((r.top + r.bottom - b.top - b.bottom) / 2), h: r.height }; })()`);
    // Two figures: the time said is run on after them.
    const task = (l) => Number(/Harbor task (\d\d)/.exec(l?.text ?? "")?.[1]);
    // From this window, as its reader would: told of by another process, it is told late.
    const archive = (archived) => app.run(`__pill.the().send("deliverable.archive", ${J({ deliverable, archived })}).answer.then(() => true)`);
    const bad = [];
    for (const kind of ["Deliverables", "All"]) {
      for (const dir of [1, -1]) {
        for (let n = 1; n <= 3; n++) {
          const what = `${kind}, Ctrl+${dir > 0 ? "↓" : "↑"}, ${n}`;
          if (kind !== "All") await filtered(app, kind);
          await app.run(`(document.querySelector('.th .msgs [data-te-landed]')?.removeAttribute('data-te-landed'), document.querySelector('${OL} .te-row[data-kind=deliverable]').click(), true)`);
          const at = await app.until(LANDED, 10_000);
          assert.ok(at.deliverable, `${what}: at the file: ${J(at)}`);
          await settled(app);
          await archive(true);
          await rows(count);
          await sleep(600);
          const [list, row] = [await listed(app), await mine()];
          await app.run(`(document.activeElement?.blur?.(), true)`);
          const to = await hopped(app, dir);
          console.log(`the file gone, ${what}: ${J({ row, list, to: to && task(to) })}`);
          // Beside where the file was, whole in the list with a row's room at the least; the list turned to every kind, in its middle.
          if (!row || ![before, before + 1].includes(row.task)) bad.push(`${what}: the reader's row ${J(row)}`);
          else {
            if (!list.seen || !ownEnds(list) || Math.abs(list.here ?? 9) > 1 || Math.min(row.head, row.foot) < row.h) bad.push(`${what}: not in sight ${J({ row, list })}`);
            if (kind !== "All" && Math.abs(row.off) > row.h) bad.push(`${what}: ${row.off}px off the list's middle`);
            // Back from further into a turn is to its own top.
            if (!(dir > 0 ? [row.task + 1] : [row.task, row.task - 1]).includes(task(to))) bad.push(`${what}: from ${row.task} to ${J(to)}`);
          }
          await archive(false);
          await rows(count + 1);
          await sleep(300);
        }
      }
    }
    assert.deepEqual(bad, []);
  } finally {
    await app.close();
  }
});

test("a file's card far from the screen keeps its waiting bars still, and opens once it comes near", SHORT, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.listen();
    const w = await seeded(app);
    // A card's crop is said to be near only once `__near()` is called, so it is caught waiting however fast the page is.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `(() => {
      const IO = window.IntersectionObserver, held = [];
      let near = false;
      window.__near = () => { near = true; for (const f of held.splice(0)) f(); return true; };
      window.IntersectionObserver = class extends IO {
        observe(el) { if (near || !el.matches?.('.dlc-crop')) super.observe(el); else held.push(() => super.observe(el)); }
      };
    })()` });
    await reload(app);
    await openThread(app, w.project, w.thread);
    const CROP = ".th:not([data-parked]) .msgs .dlc-crop";
    await app.until(`!!document.querySelector('${CROP} .dlv-skel')`, 10_000);
    await sleep(500);
    const moving = () => app.run(`document.getAnimations().filter((a) => a.playState === 'running' && a.effect?.target?.closest?.('.dlc-crop')).length`);
    assert.equal(await moving(), 0, "none of them pulses out of sight");
    await app.run(`(document.querySelector('${CROP}').scrollIntoView({ block: 'center' }), __near())`);
    await app.until(`!!document.querySelector('${CROP}') && !document.querySelector('${CROP} .dlv-skel')`, 10_000);
  } finally {
    await app.close();
  }
});
