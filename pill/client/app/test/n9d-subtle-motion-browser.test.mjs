// Wave N9d (waves/active #49297), the small motion in the real app (a demo hub, Chrome): a segmented control's fill
// glides, and pressed again part way goes on from where it is; a fold moves what stands around it and uncovers its body;
// a menu comes from its button and leaves with the page already live; a sheet closed is gone at once and only a picture
// of it leaves; a message sent grows from the composer once, and never again for a thread come back to, a page of
// history or a scroll; Copy turns to a tick. With less motion none of it plays. After each, nothing is left on the page:
// no layer, no mark, no `transform`, `clip-path` or `will-change`, nothing running.
//
//   CHROME=… node --test test/n9d-subtle-motion-browser.test.mjs   (needs ../../../target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { CLEAN, HOLD, RECORD, knob } from "./n9d-motion-lib.mjs";
import { TEAM } from "./np-team.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** What the app's guards of an Escape take for something open over the page (dictation/escape.ts), drawn and not inert. */
const { OVERLAY } = await load("dictation/escape");
const HAUNTED = `[...document.querySelectorAll(${J(OVERLAY)})].filter((e) => !e.closest('[inert]') && !e.matches('.u-toasts, [data-announcer]') && e.getClientRects().length > 0).map((e) => String(e.className))`;

const SEEN = `JSON.parse(JSON.stringify(window.__n9d))`;
const FORGET = `(window.__n9d.length = 0, true)`;
/** Only the compositor's properties, and nothing kept after. */
const LAWFUL = new Set(["translate", "scale", "opacity", "clipPath", "transformOrigin", "offset", "easing"]);
function lawful(anims) {
  for (const a of anims) {
    assert.equal(a.fill, "none", J(a));
    for (const f of a.kf) for (const p of Object.keys(f)) assert.ok(LAWFUL.has(p), `${p} is animated on ${a.on}`);
    assert.ok(a.ms <= 340, `${a.on}: ${a.ms} ms`);
  }
}

const media = (app, { reduced = false, touch = false } = {}) => {
  const m = (name, value) => ({ name, value });
  const kind = touch ? [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] : [];
  return app.send("Emulation.setEmulatedMedia", { features: [...kind, m("prefers-reduced-motion", reduced ? "reduce" : "no-preference")] });
};

/** The app with its motion on (a test's page has none unless it asks). */
async function moving(t, opts = {}, how = {}) {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: !how.touch, ...opts, signal: t.signal });
  if (how.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await media(app, how);
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: RECORD });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  await app.until(`typeof __pill !== 'undefined' && !!window.__n9d && !!document.querySelector('.app.r27')`, 30_000);
  return app;
}
const clean = (app, ms = 3000) => app.until(`${CLEAN}.ok`, ms).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
/**
 * Opens the sidebar's Snoozed fold (shut) and says how tall a row's stand-in was (`PendingRow`, before the row is
 * read) and how tall the row is: `null` for a stand-in never drawn (the row was there at once).
 */
const STANDIN = `new Promise((done) => { const h = [...document.querySelectorAll('.col .fh[aria-expanded="false"]')].find((b) => b.getClientRects().length && b.querySelector('.fh-lbl')?.textContent.trim() === 'Snoozed'), t = h.closest('.tfl'); let kept = null; const mo = new MutationObserver(() => { kept ??= t.querySelector('.tfl-body li[data-pending]')?.getBoundingClientRect().height ?? null; }); mo.observe(t, { subtree: true, childList: true }); h.click(); setTimeout(() => { mo.disconnect(); done({ kept, row: t.querySelector('.tfl-body li.trw > .row')?.getBoundingClientRect().height ?? null }); }, 700); })`;
/** A real press of the mouse in the middle of what `expr` finds. */
async function press(app, expr) {
  const at = await app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
}
const firstThread = async (app) => {
  const { rows } = await import("./deliverables-seed.mjs");
  const project = app.world.projects[0];
  return { project, ids: rows(app.hub, "thread").filter((t) => t.project === project).map((t) => t.id) };
};
const inset = (s) => /^inset\(([-\d.]+)px ([-\d.]+)px ([-\d.]+)px ([-\d.]+)px/.exec(s)?.slice(1).map(Number);

test("a segmented control: the fill glides from choice to choice, on from where it is when pressed again; nothing left", { skip }, async (t) => {
  const app = await moving(t);
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "memory", path: ["search"] } })`);
    const SEG = `document.querySelector('.u-seg[aria-label="Search or ask"]')`;
    await app.until(`!!${SEG}`, 20_000);
    await sleep(400);
    assert.deepEqual(await app.run(SEEN), [], "nothing plays as a screen is drawn");
    const at = (i) => `${SEG}.querySelectorAll('button')[${i}]`;
    const rest = await app.run(`(() => { const b = ${at(0)}; return { bg: getComputedStyle(b).backgroundColor, t: ${SEG}.getBoundingClientRect().toJSON(), b: b.getBoundingClientRect().toJSON() }; })()`);
    await press(app, at(1));
    await app.until(`window.__n9d.length > 0`, 2000);
    const mid = await app.run(`(() => { const s = ${SEG}; const c = getComputedStyle(s, '::before'); return { mark: s.dataset.uGlide, on: getComputedStyle(${at(1)}).backgroundColor, bg: c.backgroundColor, clip: c.clipPath, z: c.zIndex, size: s.getBoundingClientRect().toJSON() }; })()`);
    let seen = await app.run(SEEN);
    lawful(seen);
    const g = seen.find((a) => a.pseudo === "::before");
    assert.ok(g && /u-seg/.test(g.on), J(seen));
    const [from, to] = [inset(g.kf[0].clipPath), inset(g.kf[1].clipPath)];
    assert.ok(Math.abs(from[3] - (rest.b.left - rest.t.left)) <= 1, `it starts on the first choice: ${J({ from, rest })}`);
    assert.ok(to[3] > from[3] + 20, `and ends on the second: ${J({ from, to })}`);
    if (mid.mark) {
      assert.equal(mid.bg, rest.bg, "the layer wears the fill's own colour");
      assert.equal(mid.on, "rgba(0, 0, 0, 0)", "the choice's own fill steps aside for it");
      assert.equal(mid.z, "-1", "under the words");
      assert.deepEqual([mid.size.width, mid.size.height], [rest.t.width, rest.t.height], "the track never changes size");
    }
    await clean(app);
    assert.equal(await app.run(`getComputedStyle(${at(1)}).backgroundColor`), rest.bg, "the choice wears its own fill at rest");
    assert.equal(await app.run(`getComputedStyle(${SEG}, '::before').content`), "none", "no layer at rest");
    assert.equal(await app.run(`getComputedStyle(${SEG}).isolation`), "auto");

    // Twice within a glide: the second starts from where the first stands, not from a choice.
    await app.run(FORGET);
    // Held part way, so that it has moved however slowly this machine draws (one not drawn yet has nothing to turn back).
    await app.run(`__hold(() => ${at(0)}.click())`);
    await app.run(`__seek(0.12)`);
    await app.run(`(${at(1)}.click(), new Promise((r) => requestAnimationFrame(() => r(true))))`);
    seen = (await app.run(SEEN)).filter((a) => a.pseudo === "::before");
    await app.run(`__let()`);
    assert.equal(seen.length, 2, J(seen));
    const back = inset(seen[1].kf[0].clipPath);
    assert.ok(back[3] > from[3] + 1 && back[3] < to[3] - 1, `on from part way: ${J({ back, from, to })}`);
    await clean(app);
    assert.equal(await app.run(`${at(1)}.getAttribute('aria-checked')`), "true", "the last press won");
  } finally {
    await app.close();
  }
});

test("a fold in the sidebar: what is under it glides, everything it shows is uncovered in step; pressed again part way it turns; nothing left", { skip }, async (t) => {
  const app = await moving(t, { realistic: true });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const HEADS = `[...document.querySelectorAll('.col .cl-h .hf, .col .fh')].filter((b) => b.getClientRects().length)`;
    // A fold with another under it, by its name: Snoozed, over Settled. Never the first there is: the demo's threads work
    // on, and Working comes, grows and goes over them meanwhile.
    const NAME = "Snoozed";
    const HEAD = `${HEADS}.find((b) => b.matches('.fh') && b.querySelector('.fh-lbl')?.textContent.trim() === ${J(NAME)})`;
    await app.until(`!!${HEAD} && ${HEADS}.at(-1) !== ${HEAD}`, 60_000);
    await sleep(800);
    const expanded = `${HEAD}.getAttribute('aria-expanded')`;
    assert.equal(await app.run(expanded), "false", NAME);
    const tops = `(() => { const y = {}; for (const b of ${HEADS}) y[b.querySelector('.fh-lbl, .one').textContent.trim()] = Math.round(b.getBoundingClientRect().top); return y; })()`;
    /** How far under the fold's own line the last head stands: what the fold makes and takes, whatever comes over both. */
    const under = (y) => y[Object.keys(y).at(-1)] - y[NAME];
    const shut = await app.run(tops);
    await app.run(FORGET);
    // Every frame of the opening: where the last head stands, and how much of the body shows over it.
    const frames = await app.run(`new Promise((done) => {
      const out = []; const h = ${HEAD}; const last = ${HEADS}.at(-1); const t0 = performance.now(); h.click();
      const look = () => {
        const b = h.closest('.tfl')?.querySelector('.tfl-body'); const r = b?.getBoundingClientRect();
        const cut = b ? (/^inset\\(\\S+ \\S+ ([-\\d.]+)px/.exec(getComputedStyle(b).clipPath)?.[1] ?? '0') : null;
        out.push([Math.round(last.getBoundingClientRect().top), r ? Math.round(r.bottom - parseFloat(cut)) : null]);
        if (performance.now() - t0 < 420) requestAnimationFrame(look); else done(out);
      };
      // Asked for a turn later, so that each look comes after the engine's own of that frame: what is drawn.
      setTimeout(() => requestAnimationFrame(look), 0);
    })`);
    let seen = await app.run(SEEN);
    lawful(seen);
    await clean(app);
    const open = await app.run(tops);
    assert.ok(under(open) > under(shut) + 20, `it made room: ${J({ shut, open })}`);
    const down = seen.filter((a) => a.kf.length === 2 && a.kf[0].translate);
    assert.ok(down.length && down.every((a) => parseFloat(a.kf[0].translate.split(" ")[1]) < 0), `what is under it comes down from where it stood: ${J(seen)}`);
    assert.ok(seen.some((a) => a.kf.some((f) => f.clipPath)), "its body is uncovered in step");
    assert.ok(frames[0][0] < frames.at(-1)[0], `the first frame is not the last: ${J(frames.slice(0, 4))}`);
    // From exactly where it stood, though the list's rows are taller than the room it first keeps for them.
    const first = await app.run(`(async () => { const h = ${HEAD}, last = ${HEADS}.at(-1); h.click(); await new Promise((r) => setTimeout(r, 600)); const was = last.getBoundingClientRect().top; await __hold(() => h.click()); __seek(0); const at = last.getBoundingClientRect().top; __let(); return { was, at }; })()`);
    assert.ok(Math.abs(first.was - first.at) <= 0.5, `no hop as it starts: ${J(first)}`);
    await clean(app);
    assert.ok(frames.every((f, i) => !i || f[0] >= frames[i - 1][0] - 1), `one way, all the way: ${J(frames)}`);
    assert.ok(frames.every(([top, foot]) => foot === null || foot <= top + 1), `no row ever shows through what is under it: ${J(frames)}`);

    // A row's stand-in is as tall as the row: nothing under it moves as it is read.
    const stand = await app.run(`(${HEAD}.click(), new Promise((r) => setTimeout(r, 500)).then(() => ${STANDIN}))`);
    assert.ok(stand.row === 32 && (stand.kept === null || stand.kept === 32), J(stand));
    await clean(app);

    // Shut, and open again part way, and shut: the last press won, and all is back where it stood.
    await app.run(FORGET);
    await app.run(`new Promise((done) => { const h = ${HEAD}; h.click(); setTimeout(() => { h.click(); setTimeout(() => { h.click(); setTimeout(() => done(true), 20); }, 60); }, 60); })`);
    seen = await app.run(SEEN);
    lawful(seen);
    const up = seen.find((a) => a.kf.length === 2 && a.kf[0].translate);
    assert.ok(up && parseFloat(up.kf[0].translate.split(" ")[1]) > 0, `up from where it stood: ${J(seen)}`);
    await clean(app);
    assert.equal(await app.run(expanded), "false");
    const back = await app.run(tops);
    assert.equal(under(back), under(shut), `everything back where it stood: ${J({ shut, back })}`);
  } finally {
    await app.close();
  }
});

test("the sidebar put away: the thread glides in step, each part of it from where it stood to where it stands", { skip }, async (t) => {
  const app = await moving(t);
  try {
    const { project, ids } = await firstThread(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[0])} } })`);
    await app.until(`!!document.querySelector('.th form.comp') && !!document.querySelector('.th .thh [aria-haspopup="menu"]')`, 20_000);
    await sleep(700);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    // Its composer and its words, one centred column; its name, on the pane's own edge; and its bar's tools, which stay.
    const X = `['.th form.comp', '.th .thh h1', '.th .thh [aria-haspopup="menu"]', '.th .msgs [data-k]'].map((s) => document.querySelector(s)?.getBoundingClientRect().left ?? null)`;
    const was = await app.run(X);
    await app.run(FORGET);
    // Every frame from the one the sidebar goes on.
    const frames = app.run(`new Promise((done) => { const out = []; let t0 = 0; const look = () => { if (!t0 && document.querySelector('.app.r27').classList.contains('sb-off')) t0 = performance.now(); if (t0) out.push(${X}); if (!t0 || performance.now() - t0 < 420) requestAnimationFrame(look); else done(out); }; requestAnimationFrame(look); })`);
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "\\", code: "Backslash", windowsVirtualKeyCode: 220, nativeVirtualKeyCode: 220, modifiers: 2 });
    const seen = await frames;
    lawful(await app.run(SEEN));
    await clean(app);
    const now = await app.run(X);
    assert.ok(await app.run(`document.querySelector('.app.r27').classList.contains('sb-off')`), "the sidebar went");
    assert.ok(now[0] < was[0] - 40 && now[1] < was[1] - 40, `the composer's column moved, and the name: ${J({ was, now })}`);
    assert.ok(was.every((x) => x !== null), J(was));
    // Drawn from the second look on (the first is read before the frame's own start of the glide).
    for (const f of seen.slice(1)) {
      assert.ok(f[0] <= was[0] + 2 && f[0] >= now[0] - 2, `between where it stood and where it stands, never the other way: ${J({ was, now, f })}`);
      // Each its own way there, all as far along it at once; what does not move is where it was.
      const along = f.map((x, i) => (Math.abs(was[i] - now[i]) > 2 ? (x - now[i]) / (was[i] - now[i]) : null));
      assert.ok(along.every((p) => p === null || Math.abs(p - along[0]) <= 0.02), `all of it in step: ${J({ along, was, now, f })}`);
      assert.ok(f.every((x, i) => along[i] !== null || Math.abs(x - now[i]) <= 1.5), `the rest where it stands: ${J({ was, now, f })}`);
    }
    assert.ok(seen.slice(1, 4).some((f) => f[0] > now[0] + 8), `it glides: ${J(seen.slice(0, 6))}`);
  } finally {
    await app.close();
  }
});

test("a menu: from its button, and gone in 90ms with the page live under it at once", { skip }, async (t) => {
  const app = await moving(t);
  try {
    const { project, ids } = await firstThread(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[0])} } })`);
    const MORE = `document.querySelector('.th .thh [aria-haspopup="menu"]')`;
    await app.until(`!!${MORE}`, 20_000);
    await sleep(500);
    const MENU = `document.querySelector('.upop[data-slot="menu-content"]')`;
    // Read as each frame is painted: ui-sdk (from 0.1.0-beta.26) puts a menu to its start a microtask after it marks it.
    await app.run(`window.__fr = []; new MutationObserver(() => requestAnimationFrame(() => { const m = ${MENU}; if (m) { const s = getComputedStyle(m); __fr.push([m.hasAttribute('data-starting-style'), s.opacity, s.scale, s.translate, s.transformOrigin]); } })).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-starting-style', 'data-ending-style'] })`);
    await press(app, MORE);
    await app.until(`!!${MENU} && getComputedStyle(${MENU}).opacity === '1' && getComputedStyle(${MENU}).scale === 'none'`, 3000);
    const frames = await app.run(`__fr`);
    assert.ok(frames[0]?.[0] && frames[0][1] === "0" && frames[0][2] === "0.96", `it comes from a little smaller, from the first frame it is in: ${J(frames)}`);
    const shape = await app.run(`(() => { const m = ${MENU}, b = ${MORE}.getBoundingClientRect(), r = m.getBoundingClientRect(), o = getComputedStyle(m).transformOrigin.split(' ').map(parseFloat); return { ox: r.left + o[0], oy: r.top + o[1], b: b.toJSON() }; })()`);
    assert.ok(shape.ox >= shape.b.left - 8 && shape.ox <= shape.b.right + 8, `from its button: ${J(shape)}`);
    // Closed: it takes no press and holds no key from this frame on, and is off the page within its fade.
    const out = await app.run(`new Promise((done) => {
      const m = ${MENU}; const t0 = performance.now();
      document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      requestAnimationFrame(() => {
        const first = { inert: m.hasAttribute('inert') || !m.isConnected, focus: document.activeElement === ${MORE} };
        const look = () => { if (!m.isConnected || !m.matches(':popover-open')) return done({ first, ms: performance.now() - t0 }); if (performance.now() - t0 > 2000) return done({ first, ms: -1 }); requestAnimationFrame(look); };
        look();
      });
    })`);
    assert.ok(out.first.inert && out.first.focus, J(out));
    assert.ok(out.ms > 0 && out.ms < 400, `gone soon after: ${J(out)}`);
    // Opened again as it goes: it opens.
    await app.run(`${MORE}.click()`);
    await app.until(`!!${MENU}`, 2000);
    await app.run(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
    await sleep(30);
    await app.run(`${MORE}.click()`);
    await app.until(`!!${MENU} && ${MENU}.hasAttribute('data-open') && getComputedStyle(${MENU}).opacity === '1'`, 3000);
  } finally {
    await app.close();
  }
});

test("phone: a sheet closed is gone from the page at once, and a picture of it slides off the foot; the dock's place beats", { skip }, async (t) => {
  const app = await moving(t, { width: 390, height: 844 }, { touch: true });
  try {
    const MORE = `document.querySelector('.u-dock [data-tab="more"]')`;
    await app.until(`!!${MORE}`, 20_000);
    await sleep(500);
    await app.run(`${MORE}.click()`);
    await app.until(`!!document.querySelector('.u-more .u-more-b')`, 5000);
    await sleep(500);
    await app.run(FORGET);
    const got = await app.run(`new Promise((done) => {
      document.querySelector('.u-more .u-sheet-x').click();
      requestAnimationFrame(() => {
        const pic = document.querySelector('[data-u-leave].u-sheet');
        const real = [...document.querySelectorAll('.u-sheet-in')].filter((e) => !e.matches('[data-u-leave]') && e.getClientRects().length);
        const mid = document.elementFromPoint(195, 700);
        done({
          pic: pic && { hidden: pic.getAttribute('aria-hidden'), inert: pic.hasAttribute('inert'), role: pic.getAttribute('role'), ids: pic.querySelectorAll('[id]').length, rows: pic.querySelectorAll('.u-more-b').length, text: pic.textContent.length, h: pic.getBoundingClientRect().height },
          real: real.length, hit: !!mid && !mid.closest('[data-u-leave]'), scrim: !!document.querySelector('[data-u-leave="scrim"]'), open: ${HAUNTED},
        });
      });
    })`);
    assert.ok(got.pic, J(got));
    assert.deepEqual({ hidden: got.pic.hidden, inert: got.pic.inert, role: got.pic.role, ids: got.pic.ids }, { hidden: "true", inert: true, role: null, ids: 0 }, "read by no one, tied to nothing");
    assert.ok(got.pic.rows > 3 && got.pic.h > 100, "it is the sheet as it stood");
    assert.equal(got.real, 0, "the sheet itself is gone from the first frame");
    assert.ok(got.hit && got.scrim, `the page takes the finger at once: ${J(got)}`);
    assert.deepEqual(got.open, [], "neither the picture nor its scrim reads as open: an Escape is not theirs");
    await clean(app);
    const seen = await app.run(SEEN);
    lawful(seen);
    const slide = seen.find((a) => /u-sheet/.test(a.on));
    assert.ok(slide && /^0 \d+px$/.test(slide.kf[1].translate), J(seen));
    assert.ok(slide.ms >= 170 && slide.ms <= 280, J(slide.ms));
    // A place gone to: its mark beats once.
    await app.run(FORGET);
    await app.run(`document.querySelector('.u-dock [data-tab="needs"]').click()`);
    await app.until(`document.querySelector('.u-dock [data-tab="needs"]')?.getAttribute('aria-current') === 'page'`, 5000);
    await sleep(60);
    const beats = (await app.run(SEEN)).filter((a) => a.tag === "svg");
    assert.equal(beats.length, 1, J(beats));
    await clean(app);
    // By a real press, which has it small as it is let go: from there it only grows, never smaller first.
    const HOME = `document.querySelector('.u-dock [data-tab="home"]')`;
    const p = await app.run(`(() => { const r = ${HOME}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    const W = `${HOME}.querySelector(':scope > svg').getBoundingClientRect().width`;
    const rest = await app.run(W);
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...p, button: "left", clickCount: 1 });
    await sleep(200);
    const held = await app.run(W);
    assert.ok(held < rest * 0.95, `held, it is small: ${J({ rest, held })}`);
    await app.run(FORGET);
    const wide = app.run(`new Promise((done) => { const out = []; const t0 = performance.now(); const look = () => { out.push(${W}); if (performance.now() - t0 < 700) requestAnimationFrame(look); else done(out); }; requestAnimationFrame(look); })`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...p, button: "left", clickCount: 1 });
    const widths = await wide;
    assert.ok((await app.run(SEEN)).some((a) => a.tag === "svg"), "it beat");
    assert.ok(Math.min(...widths) >= held - 0.3, `never smaller than the press had it: ${J({ held, least: Math.min(...widths) })}`);
    assert.ok(Math.max(...widths) > rest * 1.02 && Math.max(...widths) < rest * 1.12, `one small swell: ${J({ rest, most: Math.max(...widths) })}`);
    await clean(app);
  } finally {
    await app.close();
  }
});

test("a message sent into a running turn grows from the composer once, one held at the top never does; a thread opened, come back to or scrolled plays nothing", { skip }, async (t) => {
  const app = await moving(t, { long: 1, entries: 240 });
  try {
    const { project, ids } = await firstThread(app);
    const long = app.world.long[0];
    const other = ids.find((i) => i !== long);
    // The demo tells the thread its history once its first turn has ended.
    for (const by = Date.now() + 60_000; !/long: ready/.test(app.demoLog()); await sleep(200)) assert.ok(Date.now() < by, "the long thread is told");
    const open = (id) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
    // History mounted, and scrolled up through the rows the list draws again.
    await app.run(FORGET);
    await open(long);
    await app.until(`document.querySelectorAll('.th .msgs [data-k]').length > 0`, 30_000);
    await sleep(800);
    await app.run(`new Promise((done) => { const m = document.querySelector('.th .msgs'); let n = 0; const step = () => { m.scrollTop += (n < 24 ? -400 : 400); if (++n < 48) requestAnimationFrame(step); else done(true); }; step(); })`);
    await sleep(300);
    assert.deepEqual(await app.run(SEEN), [], "history and scroll play nothing");

    const RTE = `document.querySelector('.th form.comp .rte')`;
    await app.until(`!!${RTE}`, 10_000);
    const say = async (text) => {
      await app.run(`(${RTE}.focus(), true)`);
      await app.send("Input.insertText", { text });
      await app.until(`!${RTE}.hasAttribute('data-empty')`, 3000);
      await app.run(FORGET);
      await press(app, `document.querySelector('.th form.comp .snd')`);
    };
    // With no turn running it goes to the top of the screen, its words coming in there (`me-in`, the stylesheet's own):
    // the engine plays nothing on it, one entrance and never two.
    // Its bubble is there only until the hub's copy takes its place, which can be sooner than the next look at the page:
    // written down as it is put in.
    await app.run(`(() => { window.__sent = []; new MutationObserver((rs) => { for (const r of rs) for (const n of r.addedNodes) if (n.matches?.('article.me[data-pending]')) window.__sent.push(n.className); }).observe(document.querySelector('.th .msgs'), { childList: true }); return true; })()`);
    await say("show me a long stream 600");
    await app.until(`window.__sent.length > 0`, 5000);
    assert.match(await app.run(`window.__sent[0]`), /\bme-in\b/, "drawn as sent: it comes in at the top, with its own entrance");
    await sleep(600);
    let seen = await app.run(SEEN);
    lawful(seen);
    assert.deepEqual(seen.filter((a) => /\bme\b/.test(a.on)), [], "held at the top: the engine leaves it to its own entrance");
    // Given to the turn that runs, it is at the end: its bubble grows, its own box still.
    await say("Ship it when it is green.");
    await app.until(`window.__n9d.some((a) => /\\bme-b\\b/.test(a.on))`, 5000);
    await sleep(600);
    seen = await app.run(SEEN);
    lawful(seen);
    const sent = seen.filter((a) => /\bme\b/.test(a.on));
    assert.equal(sent.length, 1, `once: ${J(sent)}`);
    assert.match(sent[0].on, /\bme-b\b/, "on the bubble, never the message's own box");
    assert.ok(sent[0].kf[0].scale < 1 && !sent[0].kf.some((f) => f.translate), "it grows in place, never pushed past the thread's end");
    await clean(app);
    // The hub's copy taking its place, another thread and back: nothing plays again.
    await app.run(FORGET);
    await open(other);
    await sleep(600);
    await open(long);
    await app.until(`document.querySelectorAll('.th .msgs .me').length > 0`, 20_000);
    await sleep(600);
    seen = (await app.run(SEEN)).filter((a) => /\bme\b|\bag\b/.test(a.on));
    assert.deepEqual(seen, [], "a thread come back to stands as it is");
  } finally {
    await app.close();
  }
});

/** On the first frame after `act`: the picture that leaves, and whether what it is a picture of is off the page. */
const LEAVING = (act, real) => `new Promise((done) => { ${act}; requestAnimationFrame(() => {
  const pic = document.querySelector('[data-u-leave]:not([data-u-leave="scrim"])');
  const on = [...document.querySelectorAll(${J(real)})].filter((e) => !e.closest('[data-u-leave]') && e.getClientRects().length);
  done({ pic: pic && { cls: String(pic.getAttribute('class')), inert: pic.hasAttribute('inert'), hidden: pic.getAttribute('aria-hidden'), words: pic.textContent.trim().length, h: Math.round(pic.getBoundingClientRect().height), roles: pic.getAttribute('role') }, on: on.length, role: document.querySelector('[data-u-leave][role], [data-u-leave] [role]')?.outerHTML.slice(0, 200) ?? null, open: ${HAUNTED} });
}); })`;

test("ways out: the model picker and Settings' confirm leave as they stood; a sheet dropped by its screen too", { skip }, async (t) => {
  const app = await moving(t);
  try {
    const { project } = await firstThread(app);
    // New project: the kit's sheet, a model picker in it, under its "Team & models" fold.
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const NEW = `[...document.querySelectorAll('.rail .npr, [aria-label="New project"]')].find((e) => e.getClientRects().length)`;
    await app.until(`!!${NEW}`, 20_000);
    await app.run(`${NEW}.click()`);
    await app.until(`${TEAM} && !!document.querySelector('.u-sheet .u-mp-chip')`, 10_000);
    await sleep(400);
    // A real press: a scripted click never gives the chip the focus it is to get back.
    await press(app, `document.querySelector('.u-sheet .u-mp-chip')`);
    await app.until(`!!document.querySelector('.u-mp .u-mp-row')`, 10_000);
    await sleep(300);
    await app.run(FORGET);
    const esc = `document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`;
    let got = await app.run(LEAVING(esc, ".u-mp"));
    assert.ok(got.pic && /u-mp/.test(got.pic.cls) && got.pic.words > 8 && got.pic.h > 80, `the picker, its rows and all: ${J(got)}`);
    assert.equal(got.on, 0, "never its empty box beside it");
    await clean(app);
    assert.ok(await app.run(`!!document.querySelector('.u-sheet-in') && document.activeElement.matches('.u-mp-chip')`), "the sheet under it stays, the focus back on the chip");
    // A secret in it, typed, revealed or covered by its drawing alone, is never in the picture; plain words are.
    await app.run(`(() => { const b = document.querySelector('.u-sheet-in .u-sheet-b'); const add = (tag, set) => { const e = document.createElement(tag); set(e); e.value = 'hunter2-' + (e.className || e.type); b.append(e); return e; };
      add('input', (e) => { e.type = 'password'; }); add('textarea', (e) => { e.className = 'um-secret-in'; }); add('input', (e) => { e.className = 'drawn'; e.style.webkitTextSecurity = 'disc'; }); add('input', (e) => { e.className = 'plain'; }); return true; })()`);
    await app.run(`(window.__pic = null, new MutationObserver(() => { const p = document.querySelector('[data-u-leave].u-sheet'); if (p && !window.__pic) window.__pic = { fields: [...p.querySelectorAll('input, textarea')].map((e) => e.value).filter(Boolean), html: p.outerHTML.includes('hunter2') }; }).observe(document.documentElement, { childList: true, subtree: true }), true)`);
    // The sheet, by a move to another screen under it (dropped, not closed).
    got = await app.run(LEAVING(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`, ".u-sheet-in"));
    assert.ok(got.pic && /u-sheet/.test(got.pic.cls) && got.pic.inert && got.pic.hidden === "true" && got.pic.roles === null, J(got));
    assert.equal(got.on, 0);
    await clean(app);

    const kept = await app.run(`window.__pic`);
    assert.deepEqual(kept.fields.filter((v) => /hunter2/.test(v)), ["hunter2-plain"], `no secret is ever copied: ${J(kept)}`);
    assert.equal(kept.html, false);
    // The kit's confirm (a project's Stop) and Settings' own (a snooze removed): each asks, and is let go.
    for (const [path, word, box, no] of [
      [{ area: "projects", path: [project] }, "Stop", ".u-confirm", ".u-sheet-f .u-btn"],
      [{ area: "general", path: ["snooze", "hour"] }, "Remove", ".pcf", "[data-cancel]"],
    ]) {
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", ...${J(path)} } })`);
      const ASK = `[...document.querySelectorAll('.main button')].find((b) => b.textContent.trim().startsWith(${J(word)}) && b.getClientRects().length)`;
      await app.until(`!!${ASK}`, 20_000);
      await sleep(300);
      await app.run(FORGET);
      const NO = `document.querySelector('${box}:not([data-u-leave]) ${no}')`;
      await app.run(`${ASK}.click()`);
      await app.until(`!!${NO}`, 5000);
      await sleep(400);
      got = await app.run(LEAVING(`${NO}.click()`, box));
      assert.ok(got.pic && got.pic.cls.includes(box.slice(1)) && got.pic.words > 10, `${box}: ${J(got)}`);
      assert.equal(got.on, 0, box);
      await clean(app);
      lawful(await app.run(SEEN));
      // Asked again as it leaves: the new one stands, and the picture goes by itself.
      await app.run(`${ASK}.click()`);
      await app.until(`!!${NO}`, 5000);
      await sleep(300);
      await app.run(`(${NO}.click(), setTimeout(() => ${ASK}.click(), 40), true)`);
      await sleep(500);
      await clean(app);
      assert.equal(await app.run(`document.querySelectorAll('${box}').length`), 1, box);
      await app.run(`${NO}.click()`);
      await clean(app);
    }
  } finally {
    await app.close();
  }
});

test("a right click as another menu leaves: its menu opens, no Escape gets past, and it fades as it closes", { skip }, async (t) => {
  const app = await moving(t);
  try {
    const { project, ids } = await firstThread(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[0])} } })`);
    const MORE = `document.querySelector('.th .thh [aria-haspopup="menu"]')`;
    const ROW = `[...document.querySelectorAll('.col li.trw[data-row-id] > .row')].find((r) => r.getClientRects().length)`;
    await app.until(`!!${MORE} && !!${ROW}`, 20_000);
    await sleep(500);
    // What reaches the page's own Escape handlers (a side panel's, a review's) with nobody having taken it.
    await app.run(`(window.__esc = 0, window.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.defaultPrevented) window.__esc++; }), true)`);
    await press(app, MORE);
    await app.until(`!!document.querySelector('.upop[data-slot="menu-content"][data-open]')`, 3000);
    await sleep(250);
    const at = await app.run(`(() => { const r = ${ROW}.getBoundingClientRect(); return { x: r.left + 40, y: r.top + r.height / 2 }; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "right", clickCount: 1 });
    await app.until(`!!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm[data-placed]')`, 3000);
    await sleep(200);
    assert.equal(await app.run(`window.__esc`), 0, "a menu already closed is sent no key");
    assert.equal(await app.run(`document.querySelectorAll('.upop:popover-open').length`), 0, "one menu on screen");
    await app.run(FORGET);
    const got = await app.run(LEAVING(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`, ".cxm"));
    assert.ok(got.pic && /cxm-layer/.test(got.pic.cls) && got.pic.words > 10 && got.pic.inert, J(got));
    assert.equal(got.on, 0, "the menu itself is gone from the first frame");
    // What asks the page whether a menu is open (whose Escape is it?) finds none in the picture, at its root or in it.
    assert.deepEqual([got.role, got.open], [null, []], "its picture is no menu to anything that asks");
    await clean(app);
    const seen = await app.run(SEEN);
    lawful(seen);
    assert.ok(seen.some((a) => /cxm-layer/.test(a.on) && a.kf.every((f) => Object.keys(f).every((k) => k === "opacity"))), `it only fades: ${J(seen)}`);
  } finally {
    await app.close();
  }
});

test("Copy turns to a tick and quietly back; a choice in an ask lands; right to left a glide mirrors", { skip }, async (t) => {
  const app = await moving(t);
  try {
    await app.send("Browser.grantPermissions", { origin: `http://127.0.0.1:${app.port}`, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] }).catch(() => {});
    await app.run(`(navigator.clipboard && (navigator.clipboard.writeText = async () => {}), true)`);
    const { project, ids } = await firstThread(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[0])} } })`);
    const COPY = `[...document.querySelectorAll('.th .msgs .ma-copy')].find((b) => b.getClientRects().length)`;
    await app.until(`!!${COPY}`, 30_000);
    await sleep(500);
    await app.run(FORGET);
    await app.run(`${COPY}.click()`);
    await app.until(`!!document.querySelector('.ma-copy[data-copied]')`, 3000);
    await sleep(60);
    let seen = (await app.run(SEEN)).filter((a) => a.tag === "svg");
    assert.equal(seen.length, 1, J(seen));
    assert.equal(seen[0].kf[0].scale, 0.6, "the tick comes up into its place");
    await app.until(`!document.querySelector('.ma-copy[data-copied]')`, 4000);
    await sleep(60);
    seen = (await app.run(SEEN)).filter((a) => a.tag === "svg");
    assert.equal(seen.length, 2, J(seen));
    assert.ok(!seen[1].kf.some((f) => f.scale), "back by itself it only fades");
    await clean(app);

    // An ask's choice.
    const { cmd, rows } = await import("./deliverables-seed.mjs");
    cmd(app.hub, "ask.raise", { title: "Pick a track", blocking: false, context: "The build goes to one of them.", parts: [{ kind: "choice", question: "Which track?", options: [{ id: "a", label: "Redpill", consequence: "Out today." }, { id: "b", label: "Stable", consequence: "Out after a day on Redpill." }] }] }, ids[0]);
    const ask = rows(app.hub, "ask").find((a) => a.title === "Pick a track")?.id;
    assert.ok(ask);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
    await app.until(`document.querySelectorAll('.aop-o > input').length > 1`, 20_000);
    await sleep(500);
    await app.run(FORGET);
    await app.run(`document.querySelectorAll('.aop-o > input')[1].click()`);
    await sleep(60);
    seen = await app.run(SEEN);
    const mark = seen.find((a) => /aop-m/.test(a.on));
    assert.ok(mark, `its mark lands: ${J(seen)}`);
    // The ring stood there before it was taken: from its own size, in and back, never a jump.
    assert.deepEqual([mark.kf[0].scale, mark.kf.at(-1).scale], [1, 1], J(mark));
    assert.ok(mark.kf[1].scale < 0.9 && mark.kf[1].scale > 0.75, J(mark));
    await clean(app);

    // Right to left: the fill still starts on the choice it leaves.
    await app.run(`(document.documentElement.dir = 'rtl', __pill.go({ project: null, screen: { kind: "settings-page", area: "memory", path: ["search"] } }), true)`);
    const SEG = `document.querySelector('.u-seg[aria-label="Search or ask"]')`;
    await app.until(`!!${SEG}`, 20_000);
    await sleep(400);
    const rest = await app.run(`(() => { const t = ${SEG}.getBoundingClientRect(), b = ${SEG}.querySelector('[aria-checked="true"]').getBoundingClientRect(); return b.left - t.left; })()`);
    await app.run(FORGET);
    await app.run(`${SEG}.querySelector('[aria-checked="false"]').click()`);
    await sleep(40);
    const g = (await app.run(SEEN)).find((a) => a.pseudo === "::before");
    assert.ok(g && Math.abs(inset(g.kf[0].clipPath)[3] - rest) <= 1 && inset(g.kf[1].clipPath)[3] < rest, `to the left: ${J({ g, rest })}`);
    await clean(app);
  } finally {
    await app.close();
  }
});

test("phone: the Inbox's line glides from tab to tab along its rule", { skip }, async (t) => {
  const app = await moving(t, { width: 390, height: 844 }, { touch: true });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    const TAB = (i) => `document.querySelectorAll('.mbi-tabs .mbi-tab')[${i}]`;
    await app.until(`!!${TAB(1)}`, 20_000);
    await sleep(500);
    await app.run(FORGET);
    const other = await app.run(`${TAB(0)}.getAttribute('aria-selected') === 'true' ? 1 : 0`);
    await app.run(`${TAB(other)}.click()`);
    await app.until(`window.__n9d.length > 0`, 2000);
    const seen = await app.run(SEEN);
    lawful(seen);
    const g = seen.find((a) => /mbi-tabs/.test(a.on) && a.pseudo === "::before");
    assert.ok(g, J(seen));
    const [from, to] = [inset(g.kf[0].clipPath), inset(g.kf[1].clipPath)];
    assert.ok(Math.abs(from[3] - to[3]) > 30 && Math.abs(from[0] - to[0]) < 1, `along the rule: ${J({ from, to })}`);
    await clean(app);
    // At rest the line is the tab's own again.
    assert.equal(await app.run(`getComputedStyle(${TAB(other)}, '::after').opacity`), "1");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.mbi-tabs'), '::before').content`), "none");
  } finally {
    await app.close();
  }
});

/** Turns the switch `window.__sw` with its motion held, and says where its knob stands at shares of the time. */
const crossing = async (app) => {
  const n = await app.run(`__hold(() => __sw.click())`);
  const at = [];
  for (const s of [0, 0.08, 0.2, 0.35, 0.55, 0.8, 0.99]) {
    await app.run(`__seek(${s})`);
    at.push(await app.run(knob("__sw")));
  }
  await app.run(`__let()`);
  return { n, at };
};

test("switches, left to right and right to left, in Settings and in the Wiki's list: the knob crosses from its start to its end and stretches inside its track", { skip }, async (t) => {
  const app = await moving(t);
  try {
    const { cmd } = await import("./deliverables-seed.mjs");
    const project = app.world.projects[0];
    cmd(app.hub, "wiki.write", { project, slug: "old-launch-notes", title: "Old launch notes", summary: "Notes from the last launch", body: "Kept for reference.", change_summary: "Added" });
    cmd(app.hub, "wiki.archive", { project, slug: "old-launch-notes" });
    for (const dir of ["ltr", "rtl"]) {
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      // Off at its start and on at its end: held down by a real press it stretches, and toward its
      // track's middle in both; turned, it crosses, seen between its two ends and never past either.
      for (const [where, screen, within] of [["Settings", { project: null, screen: { kind: "settings-page", area: "notifications" } }, ".us-page"], ["the Wiki's list", { project, screen: { kind: "wiki" } }, ".wk .wk-arch"]]) {
        await app.run(`__pill.go(${J(screen)})`);
        const KIT = `[...document.querySelectorAll('${within} .u-switch:not(:disabled, [aria-disabled="true"])')].find((e) => e.getClientRects().length)`;
        await app.until(`!!${KIT}`, 20_000);
        await sleep(300);
        await app.run(`(window.__sw = ${KIT}, __sw.scrollIntoView({ block: "center" }), true)`);
        for (let turn = 0; turn < 2; turn++) {
          const on = (await app.run(`__sw.getAttribute('aria-checked')`)) === "true";
          const p = await app.run(`(() => { const r = __sw.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...p, button: "left", clickCount: 1 });
          await sleep(200);
          const held = await app.run(knob("__sw"));
          assert.ok(Math.abs(held.stretch - (dir === "rtl" ? -1 : 1) * (on ? -3 : 3)) < 0.1 && held.l >= 2.5 && held.r >= 2.5, `${where}, ${dir}, ${on ? "on" : "off"}: 3px toward the middle: ${J(held)}`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...p, button: "left", clickCount: 1 });
          await sleep(500);
        }
        for (let turn = 0; turn < 2; turn++) {
          const was = (await app.run(`__sw.getAttribute('aria-checked')`)) === "true";
          const { n, at } = await crossing(app);
          // From its start: `l` left to right, `r` right to left.
          const from = at.map((k) => (dir === "rtl" ? k.r : k.l));
          const [a, z] = [from[0], from.at(-1)];
          assert.ok(n > 0 && (was ? a > 14 && z < 4 : a < 4 && z > 14), `${where}, ${dir}, turned ${was ? "off" : "on"}: from the one end to the other: ${J(at)}`);
          const [lo, hi] = [Math.min(a, z), Math.max(a, z)];
          assert.ok(from.filter((x) => x > lo + 1 && x < hi - 1).length >= 2, `${where}, ${dir}: seen on its way, never there in one frame: ${J(from)}`);
          assert.ok(at.every((k) => k.l >= 2 && k.r >= 2), `${where}, ${dir}: never out of its track: ${J(at)}`);
          await sleep(400);
        }
      }
    }
  } finally {
    await app.close();
  }
});

test("a change no hand made on it never plays, whatever is being typed elsewhere", { skip }, async (t) => {
  const app = await moving(t);
  try {
    const { project, ids } = await firstThread(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[0])} } })`);
    const RTE = `document.querySelector('.th form.comp .rte')`;
    await app.until(`!!${RTE}`, 20_000);
    await sleep(500);
    // A control of each kind beside the composer, turned as a synced row turns one.
    await app.run(`(() => { const d = document.createElement('div'); d.id = 'n9d-synced'; d.innerHTML = '<div class="u-seg" role="radiogroup"><button role="radio" aria-checked="true">One</button><button role="radio" aria-checked="false">Two</button></div><button role="checkbox" aria-checked="false"><svg width="16" height="16"><use href="#i-check"></use></svg></button><button role="switch" class="sw" aria-checked="false"></button>'; document.querySelector('.th').append(d); return true; })()`);
    const turn = `(() => { const [a, b] = document.querySelectorAll('#n9d-synced [role=radio]'); a.setAttribute('aria-checked', 'false'); b.setAttribute('aria-checked', 'true'); for (const e of document.querySelectorAll('#n9d-synced > button')) e.setAttribute('aria-checked', 'true'); return true; })()`;
    await app.run(`(${RTE}.focus(), true)`);
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "a", code: "KeyA", windowsVirtualKeyCode: 65, text: type === "keyDown" ? "a" : undefined });
    await app.run(FORGET);
    await app.run(turn);
    await sleep(80);
    const seen = await app.run(SEEN);
    assert.deepEqual(seen.filter((a) => /u-seg|\bsw\b/.test(a.on) || a.tag === "svg"), [], "a key in the composer is no hand on them");
    // The arrows on the track are: the hand is on the choice they leave.
    await app.run(`(() => { const [a, b] = document.querySelectorAll('#n9d-synced [role=radio]'); b.focus(); b.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true })); b.setAttribute('aria-checked', 'false'); a.setAttribute('aria-checked', 'true'); return true; })()`);
    await app.until(`window.__n9d.some((a) => /u-seg/.test(a.on) && a.pseudo === '::before')`, 1000);
    await clean(app);
  } finally {
    await app.close();
  }
});

test("the engine's own way out, on windows of the test's: one still open is given no picture; no secret is in one; a big one is its ground alone", { skip }, async (t) => {
  const { build } = await import("vite");
  const [{ output }] = [await build({ configFile: false, logLevel: "error", root: resolve(here, ".."), build: { write: false, minify: false, lib: { entry: resolve(here, "../src/kit/motion.ts"), name: "N9D", formats: ["iife"] } } })].flat();
  const code = `${output[0].code}\n;globalThis.N9D = N9D; true`;
  const app = await moving(t, { width: 390, height: 844 }, { touch: true });
  try {
    await app.run(code);
    const win = (body, attrs = "") => `(() => { document.querySelector('#n9d-win')?.remove(); const w = document.createElement('div'); w.id = 'n9d-win'; w.style.cssText = 'position:fixed;inset:100px 40px auto;height:300px;background:#333'; ${attrs}; w.innerHTML = ${J(body)}; document.body.append(w); return true; })()`;
    const frames = (act, n = 3) => `new Promise((done) => { const w = document.querySelector('#n9d-win'); ${act}; const out = []; const look = () => { const p = document.querySelector('[data-u-leave]'); out.push(p && { n: p.getElementsByTagName('*').length, fields: [...p.querySelectorAll('input, textarea')].map((e) => e.value), html: p.outerHTML }); if (out.length < ${n}) requestAnimationFrame(look); else done(out); }; requestAnimationFrame(look); })`;
    // Its closing held back (a transition of Solid's not committed): it stands, so its picture is gone before it is drawn.
    await app.run(win("<p>Still here</p>"));
    let got = await app.run(frames(`N9D.leave(w, 'window')`));
    assert.deepEqual(got.slice(1), [null, null], "a window still open is never drawn over");
    // Closed: hidden, taken away, or on the library's own way out.
    for (const act of [`N9D.leave(w, 'window'); w.style.display = 'none'`, `N9D.leave(w, 'window'); w.remove()`, `N9D.leave(w, 'window'); w.setAttribute('data-closed', '')`]) {
      await app.run(win("<p>Closing</p>"));
      got = await app.run(frames(act));
      assert.ok(got.every((f) => f?.html.includes("Closing")), `${act}: ${J(got)}`);
      await clean(app);
    }
    // A card's number and a secret its eye shows are drawn plain, and say nothing of it: masked all the same.
    await app.run(win(`<input class="u-input vf-in" value="4242"><input class="u-input mono vf-in" data-masked=""><input class="u-input vf-in" data-covered=""><textarea class="u-input vf-in"></textarea><input type="password"><input class="uw-secret"><input class="u-input vf-in" data-u-plain=""><input class="u-input">`));
    await app.run(`(document.querySelectorAll('#n9d-win input, #n9d-win textarea').forEach((e, i) => (e.value = 'typed-' + i)), true)`);
    got = await app.run(frames(`N9D.leave(w, 'window'); w.remove()`, 1));
    assert.deepEqual(got[0].fields.filter((v) => /typed/.test(v)), ["typed-6", "typed-7"], `only what says it is plain, and a plain field: ${J(got[0].fields)}`);
    assert.doesNotMatch(got[0].html, /typed-[0-5]|4242/);
    await clean(app);
    // Copying is bounded, lower under a finger.
    for (const [n, whole] of [[1100, true], [1300, false]]) {
      await app.run(win("<i></i>".repeat(n)));
      got = await app.run(frames(`N9D.leave(w, 'window'); w.remove()`, 1));
      assert.equal(got[0].n, whole ? n : 0, `${n} elements`);
      await clean(app);
    }
  } finally {
    await app.close();
  }
});

test("a finger's swiped row keeps its own ease, whichever way it went; a trackpad's lift on an iPad keeps its", { skip }, async (t) => {
  const app = await moving(t, { width: 834, height: 1194, realistic: true }, { touch: true });
  try {
    // The snoozed row read below is one line's: a longer name wraps to two beside its wake time (sidebar-ux.css), which a stand-in can't know.
    const { cmd, rows } = await import("./deliverables-seed.mjs");
    cmd(app.hub, "thread.rename", { thread: rows(app.hub, "thread").find((r) => r.title === "Gym membership").id, title: "Gym" });
    const LI = `[...document.querySelectorAll('.col li.trw')].find((l) => l.querySelector(':scope > .row')?.getClientRects().length)`;
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI}`, 30_000);
    await sleep(500);
    await app.run(`(window.__li = ${LI}, true)`);
    const read = `(() => { const s = getComputedStyle(__li.querySelector(':scope > .row')); const p = s.transitionProperty.split(', '), d = s.transitionDuration.split(', '); return Object.fromEntries(p.map((k, i) => [k, d[i % d.length]])); })()`;
    for (const dir of ["left", "right"])
      for (const sw of ["open", "close"]) {
        const got = await app.run(`(__li.dataset.sw = ${J(sw)}, __li.dataset.swDir = ${J(dir)}, ${read})`);
        assert.deepEqual([got["max-width"], got.translate], ["0.22s", "0.22s"], `${dir}, ${sw}: ${J(got)}`);
      }
    // Under the finger it is where the finger is.
    const moving = await app.run(`(__li.dataset.sw = "move", ${read})`);
    assert.ok(!("max-width" in moving) && !("translate" in moving), J(moving));
    await app.run(`(delete __li.dataset.sw, delete __li.dataset.swDir, true)`);

    // Under a finger a row is 44, and so is its stand-in.
    await app.until(`[...document.querySelectorAll('.col .fh[aria-expanded="false"] .fh-lbl')].some((l) => l.getClientRects().length && l.textContent.trim() === 'Snoozed')`, 60_000);
    const stand = await app.run(STANDIN);
    assert.ok(stand.row === 44 && (stand.kept === null || stand.kept === 44), J(stand));
    await clean(app);

    // An iPad with a trackpad: a finger first, and a pointer that hovers.
    const m = (name, value) => ({ name, value });
    await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "hover"), m("any-pointer", "fine"), m("prefers-reduced-motion", "no-preference")] });
    const both = await app.run(`matchMedia('(hover: none) and (pointer: coarse)').matches && matchMedia('(any-hover: hover) and (any-pointer: fine)').matches`);
    if (both) {
      const lift = await app.run(`(() => { const b = [...document.querySelectorAll('.rail > button')].find((e) => e.getClientRects().length && !e.draggable && !e.matches('.hgr')); const s = getComputedStyle(b); return s.transitionProperty.split(', ').map((p, i) => [p, s.transitionDuration.split(', ')[i]]); })()`);
      assert.deepEqual(lift.filter(([p]) => /translate|box-shadow|scale/.test(p)), [["scale", "0.24s"], ["translate", "0.16s"], ["box-shadow", "0.16s"]], J(lift));
    }
  } finally {
    await app.close();
  }
});

test("less motion: every change is at once, nothing plays, no rule of the stylesheet moves anything", { skip }, async (t) => {
  const app = await moving(t, {}, { reduced: true });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "memory", path: ["search"] } })`);
    const SEG = `document.querySelector('.u-seg[aria-label="Search or ask"]')`;
    await app.until(`!!${SEG}`, 20_000);
    await app.run(`${SEG}.querySelectorAll('button')[1].click()`);
    await sleep(60);
    assert.equal(await app.run(`${SEG}.hasAttribute('data-u-glide')`), false);
    const { project, ids } = await firstThread(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[0])} } })`);
    const MORE = `document.querySelector('.th .thh [aria-haspopup="menu"]')`;
    await app.until(`!!${MORE}`, 20_000);
    await app.run(`${MORE}.click()`);
    await app.until(`!!document.querySelector('.upop[data-slot="menu-content"]')`, 3000);
    const menu = await app.run(`(() => { const s = getComputedStyle(document.querySelector('.upop[data-slot="menu-content"]')); return { d: s.transitionDuration, o: s.opacity, sc: s.scale }; })()`);
    assert.deepEqual(menu, { d: "0s", o: "1", sc: "none" });
    await app.run(`[...document.querySelectorAll('.col .cl-h .hf, .col .fh')].find((b) => b.getClientRects().length)?.click()`);
    await sleep(200);
    assert.deepEqual(await app.run(SEEN), []);
    assert.equal(await app.run(`document.querySelectorAll('[data-u-leave], [data-u-glide]').length`), 0);
  } finally {
    await app.close();
  }
});
