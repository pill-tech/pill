// Files and references on an ask's comment, in the app (#16253): on the ask's own screen (from Inbox, and by
// Read it all on its card in a thread) and on that card, a picture pasted, a file dropped and a reference dragged in become chips under the comment; Attach opens the
// Attach window; a file still going up holds every way of answering ("Uploading…"); the answer goes with
// `note_files` and `note_refs` (never `note_stored`, which the hub fills), even with no words; the comment's × puts it
// all away. Answered, the comment reads back with its files (they download) and its references (they open). At 1440,
// 834 and 390 (a finger at the two smaller), in Dark and Light, with layout-lint's own checks; PILL_SHOTS keeps the
// six cells of each state.
// The Attach window itself (attach/RefPicker.tsx), whose one opener is now the comment's paperclip
// (asks/NoteAttach.tsx; the composer's Attach is the system file chooser, attach-picker.test.mjs):
// - it is steady while it is open: one size from the first frame on (results coming in, a narrower search, a search that
//   finds nothing), every group drawn at once, each row the same element from one keystroke to the next, and no border
//   coming and going under the field;
// - Upload files stands above the results: files chosen there or dropped on the window are chips under the comment, and
//   the window closes; a spreadsheet's cells pasted into its search (words with a picture of them) are words, never an
//   upload;
// - a WebKit HDR screenshot pasted into it is read through the trap inside the window, once; closed while the picture
//   is still drawn, it still goes to the comment;
// - on a phone it is a sheet on the foot, its edges on the screen's, Upload files a finger's size that opens the
//   system file chooser in the member's click.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
/** A screenshot of the page as it is: a PNG, or a JPEG when PILL_SHOTS_JPEG is set (small enough to carry off a sandbox). */
async function shoot(app, name) {
  if (!SHOTS) return;
  const jpeg = !!process.env.PILL_SHOTS_JPEG;
  const g = await app.send("Page.captureScreenshot", jpeg ? { format: "jpeg", quality: Number(process.env.PILL_SHOTS_JPEG_Q) || 72 } : { format: "png" });
  (await import("node:fs")).writeFileSync(join(SHOTS, `${name}.${jpeg ? "jpg" : "png"}`), Buffer.from(g.data, "base64"));
}
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

/** layout-lint's own checks (spacing, overflow, inner scrollers, status dots, orange, contrast, phone targets). */
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

/** A finger: touch on, nothing that hovers. */
async function coarse(app, on) {
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
}

/** Records every command the page sends, and can hold the uploads (`__hold()`, `__go()`). */
const spy = `(() => { const p = __pill.the(); if (p.__nspy) return true; p.__nspy = true; window.__sent = []; window.__gate = null;
  const o = p.send.bind(p);
  p.send = (n, a, x) => {
    window.__sent.push([n, JSON.parse(JSON.stringify(a ?? {}))]);
    const r = o(n, a, x);
    if (n === 'attachment.upload' && window.__gate) { const g = window.__gate; return { answer: g.then(() => r.answer) }; }
    return r;
  };
  window.__hold = () => { let go; window.__gate = new Promise((r) => (go = r)); window.__go = () => { window.__gate = null; go(); }; return true; };
  return true; })()`;
const answers = `window.__sent.filter(([n]) => n === 'ask.answer' || n === 'ask.answer_many').map(([, a]) => a)`;

/** A 1x1 PNG, so a picture is a picture as the hub reads its bytes. */
const PNG = "base64:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
/** A 48px picture with colour in it (a sunset over a terrace), so a preview reads as one in the screenshots. */
const SUNSET = "base64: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";
const made = (list) => `(() => { const d = new DataTransfer(); for (const [name, type, text] of ${J(list)}) d.items.add(new File([text.startsWith('base64:') ? Uint8Array.from(atob(text.slice(7)), (c) => c.charCodeAt(0)) : text], name, { type })); return d; })()`;
/** Files pasted into the field `field` (an element expression). */
const pasteInto = (field, list) => `(() => { const t = ${field}; t.focus(); const d = ${made(list)}; t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
/** Files dropped on `zone`. */
const dropOn = (zone, list) => `(() => { const t = ${zone}; const d = ${made(list)}; for (const type of ['dragenter', 'dragover', 'drop']) t.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: d })); return true; })()`;
/** A reference dragged from the app and dropped on `zone`. */
const dropRef = (zone, ref) => `(() => { const t = ${zone}; const d = new DataTransfer(); d.setData('application/x-pill-ref', ${J(J(ref))}); d.setData('text/plain', ${J(ref.title)}); for (const type of ['dragenter', 'dragover', 'drop']) t.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: d })); return true; })()`;
const chipNames = (scope) => `[...${scope}.querySelectorAll('.akna .akfu-f[data-state="done"] .akfu-nm, .akna .akna-ref .akfu-nm')].map((n) => n.textContent)`;

const PICKER = ".rfw .rfp, .rfw .rfs";
/** Puts the Attach window away: Escape (twice, once for a list's own), else a click on its veil; then it is gone. */
async function closePicker(app) {
  for (let i = 0; i < 2; i++) {
    if (!(await app.run(`!!document.querySelector(${J(PICKER)})`))) break;
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await sleep(300);
  }
  if (await app.run(`!!document.querySelector(${J(PICKER)})`)) await app.run(`document.querySelector('.rfw .veil')?.click()`);
  await app.until(`!document.querySelector(${J(PICKER)})`, 10_000);
}
/** The thread, with `title`'s card in view. */
async function openCard(app, s, title) {
  await app.run(`location.hash = ${J(`#/p/${s.project}/t/${s.thread}`)}`);
  const c = card(title);
  await app.until(`(() => { const x = ${c}; if (x) x.scrollIntoView({ block: 'center' }); return !!x?.querySelector('.acts .btn, form.nt'); })()`, 20_000);
}
/** An ask on its own screen, opened from its card in the thread (Read it all): what answers it, its bar. */
async function openInFull(app, s, title, id) {
  await openCard(app, s, title);
  await app.run(`${card(title)}.querySelector('.rdl .lk').click()`);
  await app.until(`!!${view(id)}?.querySelector('.akb .btn')`, 15_000);
}
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;
const pickIn = (id, label) => `(() => { const o = [...(${view(id)}?.querySelectorAll('.aop-o') ?? [])].find((o) => o.textContent.includes(${J(label)})); if (!o) return false; o.querySelector('input').click(); return true; })()`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const click = (scope, sel, text) => `(() => { const all = [...${scope}.querySelectorAll(${J(sel)})]; const b = all.find((b) => b.textContent.trim() === ${J(text)}); if (!b) throw new Error('no ' + ${J(text)} + ' in ' + ${J(sel)} + ': ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40)))); b.click(); return true; })()`;

/** A project of its own with a thread that asks: a choice for the ask's screen, an approval and words for its card. */
function seed(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Venues ${tag}` }));
  assert.ok(project, "the project");
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Spring launch ${tag}` }));
  assert.ok(thread, "the thread");
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, J(out).slice(0, 400));
    return id;
  };
  const venueTitle = `Which venue ${tag}`;
  const venue = raise({
    title: venueTitle,
    context: "Both places are free the week of the launch. The events team needs our pick by Friday to hold the date.",
    parts: [{ id: "v", kind: "choice", question: "Where should the launch be?", options: [{ id: "hall", label: "The old hall", consequence: "Seats 200." }, { id: "roof", label: "The roof terrace", consequence: "Weather permitting." }], recommended: "hall" }],
  });
  const cacheTitle = `Restart the cache ${tag}`;
  const LONG = "The billing fix needs the cache emptied once on dev, so the new prices are read fresh. Nothing else changes, and the cache refills itself within a minute. ".repeat(6);
  // A link it brings makes it a large ask, whose card offers Read it all.
  const cache = raise({ title: cacheTitle, context: LONG, attachments: [{ kind: "link", at: "https://example.com/cache-runbook", title: "The cache runbook" }], parts: [{ id: "go", kind: "approve", action: "Restart the cache", does: "Empties and refills it.", where: "dev", undo: "Nothing to undo." }] });
  const captionTitle = `Write the caption ${tag}`;
  const caption = raise({ title: captionTitle, context: "The launch post goes out at noon and needs a caption under the hero shot.", parts: [{ id: "c", kind: "text", question: "What should the caption say?" }] });
  return { project, thread, venue, venueTitle, cache, cacheTitle, caption, captionTitle };
}
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const answerOf = (hub, id, part = 0) => askRow(hub, id)?.parts?.[part]?.answer ?? null;

// ------------------------------------------------------------------------------------------ the Attach window itself

/** Every chip under the comment, whatever its state (on its way, done or failed). */
const allChips = (scope) => `[...${scope}.querySelectorAll('.akna .akfu-f .akfu-nm')].map((n) => n.textContent)`;
/** Every `attachment.upload` sent, and the names of the files they went up as (a piece before the last goes unnamed). */
const uploads = `window.__sent.filter(([n]) => n === 'attachment.upload').map(([, a]) => a.name ?? null)`;
const uploaded = `${uploads}.filter(Boolean)`;
async function press(app, key, code = key) {
  const keyCode = { Escape: 27, Backspace: 8 }[key] ?? 0;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
}
/** A click as a pointer makes it, at a point on the screen: whatever is drawn there takes it. */
async function clickAt(app, x, y) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
}
/** Waits for every finite animation on the page (a sheet rising from the foot), at most 3 s. */
const animationsDone = `Promise.race([Promise.all(document.getAnimations().filter((a) => a.playState === 'running' && a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 3000))]).then(() => true)`;

/** A 2×2 24-bit BMP: a picture every Chrome reads, drawn again as a PNG (so a canvas is in the way). */
function bmp() {
  const row = 2 * 3 + 2;
  const size = 54 + row * 2;
  const b = Buffer.alloc(size);
  b.write("BM", 0, "ascii");
  b.writeUInt32LE(size, 2);
  b.writeUInt32LE(54, 10);
  b.writeUInt32LE(40, 14);
  b.writeInt32LE(2, 18);
  b.writeInt32LE(2, 22);
  b.writeUInt16LE(1, 26);
  b.writeUInt16LE(24, 28);
  b.writeUInt32LE(row * 2, 34);
  for (let y = 0; y < 2; y++) for (let x = 0; x < 2; x++) b.set([0x20, 0x80 + x * 0x40, 0xf0 - y * 0x60], 54 + y * row + x * 3);
  return b.toString("base64");
}
const BMP_URI = `data:image/bmp;base64,${bmp()}`;
const TRAP = "[data-pill-paste-trap]";
/** Holds every canvas's PNG back `ms`, until `releaseCanvas`. */
const slowCanvas = (ms) => `(() => { const P = HTMLCanvasElement.prototype; if (!P.__toBlob) P.__toBlob = P.toBlob; P.toBlob = function (cb, ...a) { return P.__toBlob.call(this, (b) => setTimeout(() => cb(b), ${ms}), ...a); }; return true; })()`;
const releaseCanvas = `(() => { const P = HTMLCanvasElement.prototype; if (P.__toBlob) (P.toBlob = P.__toBlob, delete P.__toBlob); return true; })()`;
/**
 * A ghost paste as WebKit sends one (types say `Files`, nothing in it) on `target`, then, in the same turn as WebKit
 * does, `html` on the trap's `beforeinput`: whether the trap took the focus, where it stood, and what was left after.
 */
const ghost = (target, html) => `(() => {
  const t = ${target};
  const e = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(e, 'clipboardData', { value: { types: ['Files'], files: [], items: [], getData: () => '' } });
  t.dispatchEvent(e);
  const a = document.activeElement;
  const trap = document.querySelector(${J(TRAP)});
  const out = { trapFocused: !!a && a.matches(${J(TRAP)}), pasteCancelled: e.defaultPrevented, trapIn: trap ? (trap.closest('[role=dialog]') ? 'dialog' : trap.parentElement === document.body ? 'body' : 'elsewhere') : null };
  if (trap) {
    const d = new DataTransfer(); d.setData('text/html', ${J(html)});
    trap.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertFromPaste', dataTransfer: d, bubbles: true, cancelable: true }));
  }
  const b = document.activeElement;
  out.trapAfter = !!b && b.matches(${J(TRAP)});
  out.trapLeft = !!document.querySelector(${J(TRAP)});
  return out;
})()`;

/** The ask's own screen with the comment field open on a pick: its bar, the comment's zone and the paperclip. */
async function commentOpen(app, s) {
  await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.venue}`)}`);
  await app.until(`!!${view(s.venue)}?.querySelector('.aop-o')`, 20_000);
  await app.until(pickIn(s.venue, "The roof terrace"), 10_000);
  const bar = `${view(s.venue)}.querySelector('.akb')`;
  await app.until(`!!${bar}.querySelector('.akf-w textarea') && !!${bar}.querySelector('.akna-clip')`, 10_000);
  // Where the bar is narrow the comment is folded to its icon beside the buttons: opened first, as a person opens it.
  if (await app.run(`(() => { const b = ${bar}.querySelector('.akb-cm'); if (!b || !b.getClientRects().length) return false; b.click(); return true; })()`))
    await app.until(`${bar}.querySelector('.akna-clip').getClientRects().length > 0`, 5_000);
  return { bar, clip: `${bar}.querySelector('.akna-clip')` };
}

/** Opens Attach from the comment's paperclip `clip`, watching every frame from the press on: its height, groups, rows. */
async function openWatched(app, clip, sel) {
  await app.run(`(() => {
    const W = (window.__rp = { frames: [], removed: 0, stop: false });
    const look = () => {
      const d = document.querySelector(${J(sel)});
      if (d && !W.stop) W.frames.push({ h: Math.round(d.getBoundingClientRect().height * 2) / 2, groups: [...d.querySelectorAll('.rgl')].map((g) => g.textContent), rows: d.querySelectorAll('.rr').length });
    };
    let sized = null;
    W.mo = new MutationObserver((ms) => {
      for (const m of ms) for (const n of m.removedNodes) if (n.nodeType === 1 && (n.matches?.('.rr') || n.querySelector?.('.rr'))) W.removed++;
      const d = document.querySelector(${J(sel)});
      if (d && !sized) (sized = new ResizeObserver(look)).observe(d);
      look();
    });
    W.mo.observe(document.body, { childList: true, subtree: true, attributes: true });
    ${clip}.click();
    return true;
  })()`);
  await app.until(`!!document.querySelector(${J(sel)})`, 10_000);
  await sleep(1500);
  return app.run(`(window.__rp.stop = true, window.__rp.mo.disconnect(), { frames: window.__rp.frames, removed: window.__rp.removed })`);
}

/** The Attach window's steadiness and its Upload files, opened from the comment's paperclip, at one width. */
async function steady(app, clip, phone) {
  const sel = phone ? ".rfw .srp.rfs" : ".rfw .pal.rfp";
  step(`Attach opens steady at ${phone ? "a phone's" : "this"} width: one size, every group at once, no row redrawn`);
  const w = await openWatched(app, clip, sel);
  const drawn = w.frames.filter((f) => f.h > 40);
  assert.ok(drawn.length >= 2, `watched: ${J(w.frames.length)}`);
  const heights = [...new Set(drawn.map((f) => f.h))];
  assert.equal(heights.length, 1, `one height from the first frame on: ${J(heights)}`);
  const first = drawn.find((f) => f.rows > 0);
  const last = drawn.at(-1);
  assert.ok(first && last.rows > 0, `rows drawn: ${J(last)}`);
  assert.deepEqual(first.groups, last.groups, "every group in the first frame that has any: nothing pops in after");
  assert.equal(w.removed, 0, "no row taken off while the lists came in");

  step("Upload files stands above the results, outside the list");
  const up = await app.run(`(() => { const d = document.querySelector(${J(sel)}); const b = d.querySelector('.rfa button'); const r = d.querySelector('.res'); return { text: b?.textContent.trim(), above: !!b && !!r && b.getBoundingClientRect().bottom <= r.getBoundingClientRect().top + 0.5, inList: !!r?.contains(b), input: d.querySelector('.rfa input[type=file]')?.multiple }; })()`);
  assert.deepEqual(up, { text: "Upload files", above: true, inList: false, input: true });

  step("typing keeps each row the same element, the window its size and the field its border");
  const field = `document.querySelector(${J(sel)} + ' .pf')`;
  const before = await app.run(`(() => { const d = document.querySelector(${J(sel)}); d.querySelectorAll('.rr').forEach((r) => (r.__kept = true)); window.__rpKey = (r) => (r.closest('.rg')?.querySelector('.rgl')?.textContent ?? '') + '|' + r.textContent; window.__rpBefore = new Set([...d.querySelectorAll('.rr')].map(window.__rpKey)); return { h: d.getBoundingClientRect().height, cls: ${field}.className, border: getComputedStyle(${field}).borderBottomWidth, n: d.querySelectorAll('.rr').length }; })()`);
  assert.ok(!before.cls.includes("nilq"), before.cls);
  await app.run(`(document.querySelector(${J(sel)} + ' input[aria-label="Attach reference"]').focus(), true)`);
  await app.send("Input.insertText", { text: "e" });
  await sleep(300);
  // A row still found keeps its element (a row the narrower search lets in from past a group's cut is new, drawn new).
  const narrowed = await app.run(`(() => { const r = [...document.querySelectorAll(${J(sel)} + ' .rr')]; return { kept: r.filter((x) => x.__kept).length, n: r.length, redrawn: r.filter((x) => !x.__kept && window.__rpBefore.has(window.__rpKey(x))).map(window.__rpKey), h: document.querySelector(${J(sel)}).getBoundingClientRect().height }; })()`);
  assert.ok(narrowed.kept > 0, J(narrowed));
  assert.deepEqual(narrowed.redrawn, [], `every row still found the same element after a keystroke: ${J(narrowed)}`);
  assert.equal(narrowed.h, before.h, "a narrower search keeps the window's size");
  await press(app, "Backspace");
  await sleep(300);
  const back = await app.run(`(() => { const d = document.querySelector(${J(sel)}); const r = [...d.querySelectorAll('.rr')]; return { h: d.getBoundingClientRect().height, kept: r.filter((x) => x.__kept).length, n: r.length, border: getComputedStyle(${field}).borderBottomWidth, q: d.querySelector('input').value }; })()`);
  assert.equal(back.q, "");
  assert.equal(back.n, before.n, J(back));
  assert.ok(back.kept >= narrowed.kept, `the rows the search kept are still the same elements: ${J(back)}`);
  assert.equal(back.h, before.h);
  assert.equal(back.border, before.border, "no border coming and going under the field");
  await app.send("Input.insertText", { text: "zzqqxx-nothing" });
  await app.until(`!!document.querySelector(${J(sel)} + ' .nil')`);
  const none = await app.run(`document.querySelector(${J(sel)}).getBoundingClientRect().height`);
  assert.equal(none, before.h, "a search that finds nothing keeps the window's size");
  await closePicker(app);
  return sel;
}

test("the comment's Attach window at 1440: steady, Upload files, a drop, a spreadsheet's cells, a WebKit paste closed mid-draw", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const s = seed(app.hub, "picker-1440");
    await app.run(spy);
    const { clip } = await commentOpen(app, s);
    const v = view(s.venue);
    const sel = await steady(app, clip, false);
    const input = `document.querySelector(${J(`${sel} input[aria-label="Attach reference"]`)})`;
    const openPicker = async () => {
      await app.run(`${clip}.click()`);
      await app.until(`!!${input}`, 10_000);
    };

    step("files chosen with Upload files are chips under the comment, many at once, and the window closes");
    await openPicker();
    await app.run(`(() => { const i = document.querySelector(${J(`${sel} .rfa input[type=file]`)}); const d = ${made([["venue-map.pdf", "application/pdf", "%PDF-1.4 map"], ["seating.txt", "text/plain", "200 seats"]])}; i.files = d.files; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`!document.querySelector(${J(sel)})`, 10_000);
    await app.until(`${allChips(v)}.includes('venue-map.pdf') && ${allChips(v)}.includes('seating.txt')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(allChips(v)))}`); });

    step("files dropped on the window are chips under the comment, and the window closes");
    await openPicker();
    await app.run(dropOn(`document.querySelector(${J(sel)})`, [["notes.txt", "text/plain", "Line one\nLine two\n"]]));
    await app.until(`!document.querySelector(${J(sel)})`, 10_000);
    await app.until(`${allChips(v)}.includes('notes.txt')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(allChips(v)))}`); });
    await app.until(`!${v}.querySelector('.akna .akfu-f[data-state="up"]')`, 15_000);

    step("cells pasted into its search with a picture of them are words: nothing uploads, the window stays open");
    await app.run(`(window.__sent.length = 0, true)`);
    const had = (await app.run(allChips(v))).length;
    await openPicker();
    await app.run(`(() => { const t = ${input}; t.focus(); const d = new DataTransfer(); d.setData('text/plain', 'Q1\\t120'); d.items.add(new File([new Uint8Array([137, 80, 78, 71])], 'image.png', { type: 'image/png' })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    await sleep(400);
    assert.deepEqual(await app.run(uploads), [], "a spreadsheet's cells never upload their picture");
    assert.equal((await app.run(allChips(v))).length, had, "no chip under the comment");
    assert.ok(await app.run(`!!document.querySelector(${J(sel)})`), "the window stays open");

    step("a WebKit HDR screenshot pasted into it: read through the trap inside the window, once, a chip under the comment");
    await app.run(`(${input}.focus(), true)`);
    const r = await app.run(ghost(input, `<img src="${BMP_URI}">`));
    assert.deepEqual([r.trapFocused, r.pasteCancelled, r.trapIn, r.trapAfter, r.trapLeft], [true, false, "dialog", false, false], J(r));
    await app.until(`${allChips(v)}.includes('pasted-image.png')`, 10_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(allChips(v)))}`); });
    await app.until(`!document.querySelector(${J(sel)})`, 10_000);
    await sleep(500);
    assert.deepEqual(await app.run(uploaded), ["pasted-image.png"], "once, as a PNG");
    await app.until(`!${v}.querySelector('.akna .akfu-f[data-state="up"]')`, 15_000);
    // Taken off, so the next one's chip is its own.
    await app.run(`(() => { const li = [...${v}.querySelectorAll('.akna .akfu-f')].find((c) => c.querySelector('.akfu-nm')?.textContent === 'pasted-image.png'); li?.querySelector('.akfu-x')?.click(); return true; })()`);
    await app.until(`!${allChips(v)}.includes('pasted-image.png')`, 10_000);

    step("the window closed while the picture is still drawn: it still goes to the comment");
    await app.run(`(window.__sent.length = 0, true)`);
    await app.run(slowCanvas(1200));
    try {
      await openPicker();
      await app.run(`(${input}.focus(), true)`);
      await app.run(ghost(input, `<img src="${BMP_URI}">`));
      await press(app, "Escape");
      await app.until(`!document.querySelector(${J(sel)})`, 5_000);
      assert.equal(await app.run(`${allChips(v)}.includes('pasted-image.png')`), false, "closed before the picture was drawn");
      assert.deepEqual(await app.run(uploads), []);
      await app.until(`${allChips(v)}.includes('pasted-image.png')`, 10_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(allChips(v)))}`); });
      await app.until(`${uploaded}.length > 0`, 10_000);
      await sleep(300);
      assert.deepEqual(await app.run(uploaded), ["pasted-image.png"], "once, to the comment");
    } finally {
      await app.run(releaseCanvas);
    }
    assert.equal(await app.run(`!!${v}.querySelector('.akf-w textarea')`), true, "the comment is still being written");
  } finally {
    await app.close();
  }
});

test("the comment's Attach sheet on a phone: steady, on the foot, Upload files a finger's size opening the file chooser", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await coarse(app, true);
    const s = seed(app.hub, "picker-390");
    await app.run(spy);
    const { clip } = await commentOpen(app, s);
    const v = view(s.venue);
    const sel = await steady(app, clip, true);

    step("the sheet sits on the foot, its edges on the screen's, Upload files a finger's size");
    await app.run(`${clip}.click()`);
    await app.until(`!!document.querySelector(${J(sel)})`, 10_000);
    // It rises from the foot (waves/active #26622): measured once its way in has run.
    await app.run(animationsDone);
    await sleep(300);
    const box = await app.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); const u = document.querySelector(${J(`${sel} .rfa button`)}); const r = u.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return { l: b.left, r: b.right, b: b.bottom, w: innerWidth, h: innerHeight, tap: r.height, x, y, top: u.contains(document.elementFromPoint(x, y)) }; })()`);
    assert.ok(box.l === 0 && Math.abs(box.r - box.w) <= 1 && Math.abs(box.b - box.h) <= 1, J(box));
    assert.ok(box.tap >= 44 && box.top, `Upload files is a finger's size, on top: ${J(box)}`);

    step("Upload files opens the system file chooser, for many files, in the member's click");
    await app.send("Page.setInterceptFileChooserDialog", { enabled: true });
    await app.run(`(() => { window.__picks = []; document.addEventListener('click', (e) => { if (e.target instanceof HTMLInputElement && e.target.type === 'file') window.__picks.push({ active: navigator.userActivation.isActive, multiple: e.target.multiple, where: e.target.closest('.rfw .rfa') ? 'attach' : 'elsewhere' }); }, true); return true; })()`);
    const before = app.choosers.length;
    await clickAt(app, box.x, box.y);
    for (let i = 0; i < 50 && app.choosers.length === before; i++) await sleep(100);
    assert.equal(app.choosers.length, before + 1, "the browser opened its file picker");
    assert.equal(app.choosers.at(-1).mode, "selectMultiple", J(app.choosers.at(-1)));
    assert.deepEqual(await app.run(`window.__picks.at(-1)`), { active: true, multiple: true, where: "attach" }, "the sheet's file input, opened in the member's click");
    await app.send("Page.setInterceptFileChooserDialog", { enabled: false });

    step("a file chosen there is a chip under the comment, and the sheet closes");
    await app.run(`(() => { const i = document.querySelector(${J(`${sel} .rfa input[type=file]`)}); const d = ${made([["phone.txt", "text/plain", "from the phone"]])}; i.files = d.files; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await app.until(`!document.querySelector(${J(sel)})`, 10_000);
    await app.until(`${allChips(v)}.includes('phone.txt')`, 15_000).catch(async (e) => { throw new Error(`${e.message}: ${J(await app.run(allChips(v)))}`); });
  } finally {
    await app.close();
  }
});

test("a comment's files and references at 1440: paste, drop, drag a reference, Attach, Uploading…, send, read back, put away", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const s = seed(app.hub, "1440");
    await app.run(spy);

    step("the ask's own screen: a pick opens the comment field, with Attach beside it");
    await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.venue}`)}`);
    await app.until(`!!${view(s.venue)}?.querySelector('.aop-o')`, 20_000);
    await app.until(pickIn(s.venue, "The roof terrace"), 10_000);
    const bar = `${view(s.venue)}.querySelector('.akb')`;
    await app.until(`!!${bar}.querySelector('.akf-w textarea')`, 10_000);
    assert.equal(await app.run(`${bar}.querySelector('.akf-w .akna-clip').getAttribute('aria-label')`), "Attach files or references");
    const field = `${bar}.querySelector('.akf-w textarea')`;
    const zone = `${bar}.querySelector('.akf-w')`;

    step("Attach opens the Attach window, which offers files and references");
    await app.run(`${bar}.querySelector('.akna-clip').click()`);
    await app.until(`!!document.querySelector('.rfw [role=dialog], .rfw .rfp, .rfw .rfs')`, 10_000);
    await closePicker(app);

    step("a picture pasted, a file dropped and a reference dragged in: each a chip under the comment");
    await app.run(typeInto(field, "The terrace, with the tent from this plan."));
    await app.run(pasteInto(field, [["terrace.png", "image/png", SUNSET]]));
    await app.run(dropOn(zone, [["tent-plan.pdf", "application/pdf", "%PDF-1.4 tent plan"]]));
    await app.run(dropRef(zone, { kind: "project", id: s.project, title: "Venues 1440" }));
    await app.until(`${J(["terrace.png", "tent-plan.pdf", "Venues 1440"])}.join() === ${chipNames(view(s.venue))}.join()`, 15_000);
    assert.equal(await app.run(`!!${bar}.querySelector('.akna .akfu-th')`), true, "the picture has its own preview");
    assert.equal(await app.run(`${zone}.hasAttribute('data-drag')`), false, "the outline goes with the drop");
    // Dropped twice, a reference is kept once.
    await app.run(dropRef(zone, { kind: "project", id: s.project, title: "Venues 1440" }));
    await sleep(200);
    assert.equal((await app.run(chipNames(view(s.venue)))).length, 3);

    step("a file still going up: the bar says Uploading…, every answer held");
    await app.run(`__hold()`);
    await app.run(pasteInto(field, [["late.pdf", "application/pdf", "%PDF late"]]));
    await app.until(`!!${bar}.querySelector('.akna .akfu-f[data-state="up"] [role=progressbar]')`, 10_000);
    assert.equal(await app.run(`${bar}.querySelector('.akb-up')?.textContent.trim()`), "Uploading…");
    assert.equal(await app.run(`[...${bar}.querySelectorAll('.akb-acts .btn')].every((b) => b.disabled)`), true, "every button of the bar held");
    await app.run(`${bar}.querySelector('.akna .akfu-f[data-state="up"] .akfu-x').click()`);
    await app.until(`!${bar}.querySelector('.akb-up')`, 10_000);
    await app.run(`__go()`);
    await shoot(app, "e2e-askview-composing-1440");

    step("sent: the answer carries note_files and note_refs, never note_stored; the hub keeps and resolves them");
    await app.run(`${bar}.querySelector('.akb-acts .btn.pri').click()`);
    const given = await waitFor("the venue answered", () => answerOf(app.hub, s.venue));
    const sent = (await app.run(answers)).at(-1);
    assert.equal(sent.note, "The terrace, with the tent from this plan.");
    assert.equal(sent.note_files.length, 2, J(sent));
    assert.deepEqual(sent.note_refs, [{ kind: "project", id: s.project }]);
    assert.equal("note_stored" in sent, false);
    assert.deepEqual(given.value, { kind: "chosen", options: ["roof"] });
    assert.deepEqual(given.note_files, sent.note_files);
    assert.deepEqual((given.note_stored ?? []).map((f) => f.name), ["terrace.png", "tent-plan.pdf"]);
    assert.deepEqual((given.note_refs ?? []).map((r) => [r.kind, r.id, r.title]), [["project", s.project, "Venues 1440"]]);

    step("read back: the comment, its files (they download) and its reference (it opens)");
    await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.venue}`)}`);
    await app.until(`!!${view(s.venue)}?.querySelector('.anote-s')`, 20_000);
    const back = await app.run(`(() => { const v = ${view(s.venue)}; return { note: v.querySelector('.anote-s .akm')?.textContent.trim(), files: [...v.querySelectorAll('.akfu-sent[aria-label="Files with the comment"] .akfu-nm')].map((n) => n.textContent), refs: [...v.querySelectorAll('.akna-sent .akfu-nm')].map((n) => n.textContent), dl: [...v.querySelectorAll('.akfu-sent .akfu-o')].map((b) => b.getAttribute('aria-label')) }; })()`);
    assert.equal(back.note, "The terrace, with the tent from this plan.");
    assert.deepEqual(back.files, ["terrace.png", "tent-plan.pdf"]);
    assert.deepEqual(back.refs, ["Venues 1440"]);
    assert.ok(back.dl.includes("Download terrace.png"), J(back));
    // The sent picture shows itself again, read back from the hub (its own preview, not the picture mark); the PDF keeps
    // its kind's mark.
    const sentFiles = `${view(s.venue)}.querySelector('.akfu-sent[aria-label="Files with the comment"]')`;
    await app.until(`(() => { const i = ${sentFiles}?.querySelector('.akfu-th'); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
    assert.deepEqual(
      await app.run(`[...${sentFiles}.querySelectorAll('.akfu-f')].map((li) => [li.querySelector('.akfu-nm').textContent, li.querySelector('.akfu-th') ? 'thumb' : 'mark'])`),
      [["terrace.png", "thumb"], ["tent-plan.pdf", "mark"]],
    );
    assert.equal(await app.run(`getComputedStyle(${sentFiles}.querySelector('.akfu-th')).objectFit`), "cover");
    await shoot(app, "e2e-askview-saved-1440");

    step("Enter in the Attach window's search never sends the answer in words: the window sits outside the form");
    await openCard(app, s, s.captionTitle);
    {
      const form = `${card(s.captionTitle)}?.querySelector('form.nt')`;
      await app.until(`!!${form}?.querySelector('textarea, input:not([type=file])')`, 10_000);
      const words = `${form}.querySelector('textarea, input:not([type=file])')`;
      await app.run(typeInto(words, "Not before 6pm."));
      const before = (await app.run(answers)).length;
      await app.run(`${form}.querySelector('.akna-clip').click()`);
      await app.until(`!!document.querySelector('.rfw [role=dialog] input, .rfw .rfp input, .rfw .rfs input')`, 10_000);
      assert.equal(await app.run(`[...document.querySelectorAll('.rfw')].some((w) => !!w.closest('form'))`), false, "no Attach window inside a form");
      await app.run(`document.querySelector('.rfw [role=dialog] input, .rfw .rfp input, .rfw .rfs input').focus()`);
      // Enter may pick the window's own Upload files: no system file chooser opens in its way.
      await app.send("Page.setInterceptFileChooserDialog", { enabled: true });
      await app.send("Input.insertText", { text: "nothing by this name" });
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.send("Input.dispatchKeyEvent", { type: "char", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await sleep(500);
      assert.equal((await app.run(answers)).length, before, "Enter in the search sent nothing");
      assert.equal(answerOf(app.hub, s.caption), null, "the ask is still open");
      assert.equal(await app.run(`${words}?.value`), "Not before 6pm.", "the words are still being written");
      await closePicker(app);
      await app.send("Page.setInterceptFileChooserDialog", { enabled: false });
      await app.run(typeInto(words, ""));
    }

    step("the card: Add a comment, a pasted picture, then × puts it all away");
    await openCard(app, s, s.cacheTitle);
    const foot = card(s.cacheTitle);
    await app.run(click(foot, ".acts .lk", "Add a comment"));
    await app.until(`!!${foot}.querySelector('.anote textarea')`);
    assert.equal(await app.run(`!!${foot}.querySelector('.anote .akna-clip')`), true);
    await app.run(pasteInto(`${foot}.querySelector('.anote textarea')`, [["dropped.png", "image/png", PNG]]));
    await app.until(`${chipNames(foot)}.join() === 'dropped.png'`, 15_000);
    await app.run(`${foot}.querySelector('.anote button[aria-label="Remove the comment"]').click()`);
    await app.until(`!${foot}.querySelector('.anote') && !${foot}.querySelector('.akna')`);

    step("an attachment-only comment on an approval, made on its card and sent from its own screen: no words, the file goes all the same");
    await app.run(click(foot, ".acts .lk", "Add a comment"));
    await app.until(`!!${foot}.querySelector('.anote textarea')`);
    await app.run(pasteInto(`${foot}.querySelector('.anote textarea')`, [["only.png", "image/png", PNG]]));
    await app.until(`${chipNames(foot)}.includes('only.png')`, 15_000);
    await openInFull(app, s, s.cacheTitle, s.cache);
    await app.until(`${chipNames(view(s.cache))}.join() === 'only.png'`, 10_000);
    await app.run(click(view(s.cache), ".akb .btn", "Approve"));
    const approved = await waitFor("the approval answered", () => answerOf(app.hub, s.cache));
    assert.deepEqual(approved.value, { kind: "yes" });
    assert.equal(approved.note ?? "", "");
    assert.deepEqual((approved.note_stored ?? []).map((f) => f.name), ["only.png"]);
    const lastSent = (await app.run(answers)).at(-1);
    assert.equal(lastSent.note, undefined, "no words: no note");
    assert.equal(lastSent.note_files.length, 1);

    step("the answer in words, on the ask's own screen, carries files too");
    await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.caption}`)}`);
    const cbar = `${view(s.caption)}?.querySelector('.akb')`;
    await app.until(`!!${cbar}?.querySelector('.akf-w textarea')`, 20_000);
    assert.equal(await app.run(`${cbar}.querySelector('.akf-w textarea').placeholder`), "Your answer");
    await app.run(pasteInto(`${cbar}.querySelector('.akf-w textarea')`, [["hero.png", "image/png", SUNSET]]));
    await app.until(`${chipNames(view(s.caption))}.includes('hero.png')`, 15_000);
    // An SVG goes up and is sent as any file, never drawn from a blob: address (opened in a tab of its own it would run
    // its scripts as the app): its kind's mark while it goes up, and once sent.
    const SCRIPTED = '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><script>window.__svgRan = true</script><rect width="8" height="8" fill="red"/></svg>';
    await app.run(dropOn(`${cbar}.querySelector('.akf-w')`, [["diagram.svg", "image/svg+xml", SCRIPTED]]));
    await app.until(`${chipNames(view(s.caption))}.includes('diagram.svg')`, 15_000);
    const markOf = (scope) => `(() => { const li = [...${scope}.querySelectorAll('.akfu-f')].find((c) => c.querySelector('.akfu-nm')?.textContent === 'diagram.svg'); return li ? { img: !!li.querySelector('img'), mark: !!li.querySelector('.akfu-k') } : null; })()`;
    assert.deepEqual(await app.run(markOf(`${cbar}.querySelector('.akna')`)), { img: false, mark: true }, "no preview of an SVG while it goes up");
    await app.run(typeInto(`${cbar}.querySelector('.akf-w textarea')`, "Spring is here."));
    await app.run(`${cbar}.querySelector('.akb-acts .btn.pri').click()`);
    const words = await waitFor("the caption answered", () => answerOf(app.hub, s.caption));
    assert.deepEqual(words.value, { kind: "text", text: "Spring is here." });
    assert.deepEqual((words.note_stored ?? []).map((f) => f.name), ["hero.png", "diagram.svg"]);

    step("read back: the sent PNG shows itself, the sent SVG keeps its kind's mark and no blob: address is made for it");
    await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.caption}`)}`);
    const cfiles = `${view(s.caption)}?.querySelector('.akfu-sent[aria-label="Files with the comment"]')`;
    await app.until(`(() => { const i = ${cfiles}?.querySelector('.akfu-th'); return !!i && i.complete && i.naturalWidth > 0; })()`, 20_000);
    await sleep(500);
    assert.deepEqual(
      await app.run(`[...${cfiles}.querySelectorAll('.akfu-f')].map((li) => [li.querySelector('.akfu-nm').textContent, li.querySelector('img') ? (li.querySelector('img').getAttribute('src') || '').slice(0, 5) : 'mark'])`),
      [["hero.png", "blob:"], ["diagram.svg", "mark"]],
    );
    assert.equal(await app.run(`!!window.__svgRan`), false, "the SVG's script never ran");
  } finally {
    await app.close();
  }
});

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`a comment's chips at ${width}, in Dark and Light: composing and read back fit, every floor of layout-lint held`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    const finger = width < 1440;
    try {
      if (finger) await coarse(app, true);
      for (const mode of ["ink", "paper"]) {
        const tag = `${width}-${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const s = seed(app.hub, tag);
        await app.run(spy);
        const check = async (what, scope, targets = ".akna-clip, .akna .akfu-x, .akna-o") => {
          await sleep(250);
          const wide = await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`);
          assert.ok(wide <= 1, `${tag} ${what}: the page runs ${wide}px past the screen`);
          assert.deepEqual(await app.run(bareControls), [], `${tag} ${what}: a bare control`);
          const issues = [];
          for (const x of await app.run(lint.audit)) issues.push(x);
          const floors = await app.run(lint.floors(phone));
          for (const x of floors.issues) issues.push(x);
          for (const x of floors.taps.cut) issues.push({ rule: "touch-target-cut", detail: x.detail, within: x.within });
          const mine = issues.filter((x) => /akna|akf|anote|akfu|akb/.test(J(x)));
          assert.deepEqual(mine, [], `${tag} ${what}: layout-lint`);
          if (finger) {
            const t = await app.run(`[...${scope}.querySelectorAll(${J(targets)})].map((b) => { const r = b.getBoundingClientRect(); return Math.min(r.width, r.height); })`);
            assert.ok(t.length >= 2 && t.every((v) => v >= 44), `${tag} ${what}: every target thumb-sized: ${J(t)}`);
          }
        };

        step(`${tag}: composing on the ask's own screen`);
        await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.venue}`)}`);
        await app.until(`!!${view(s.venue)}?.querySelector('.aop-o')`, 20_000);
        await app.until(pickIn(s.venue, "The roof terrace"), 10_000);
        const bar = `${view(s.venue)}.querySelector('.akb')`;
        await app.until(`!!${bar}.querySelector('.akf-w textarea')`, 10_000);
        await app.run(typeInto(`${bar}.querySelector('.akf-w textarea')`, "The terrace, with the tent from this plan."));
        await app.run(pasteInto(`${bar}.querySelector('.akf-w textarea')`, [["terrace-from-the-north-corner-at-sunset.png", "image/png", SUNSET]]));
        await app.run(dropOn(`${bar}.querySelector('.akf-w')`, [["tent-plan.pdf", "application/pdf", "%PDF-1.4 tent plan"]]));
        await app.run(dropRef(`${bar}.querySelector('.akf-w')`, { kind: "project", id: s.project, title: `Venues ${tag}` }));
        await app.until(`${chipNames(view(s.venue))}.length === 3`, 15_000);
        await check("composing (ask view)", bar);
        await shoot(app, `${tag}-askview-composing`);

        step(`${tag}: composing on its card in the thread`);
        await openCard(app, s, s.cacheTitle);
        const foot = card(s.cacheTitle);
        await app.run(click(foot, ".acts .lk", "Add a comment"));
        await app.until(`!!${foot}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${foot}.querySelector('.anote textarea')`, "Only after 6pm, as in this runbook."));
        await app.run(pasteInto(`${foot}.querySelector('.anote textarea')`, [["cache-graph.png", "image/png", SUNSET]]));
        await app.run(dropOn(`${foot}.querySelector('.anote')`, [["runbook.pdf", "application/pdf", "%PDF runbook"]]));
        await app.run(dropRef(`${foot}.querySelector('.anote')`, { kind: "project", id: s.project, title: `Venues ${tag}` }));
        await app.until(`${chipNames(foot)}.length === 3`, 15_000);
        await app.run(`${foot}.querySelector('.anote').scrollIntoView({ block: 'center' })`);
        await check("composing (card)", foot);
        await shoot(app, `${tag}-card-composing`);

        step(`${tag}: read back once answered`);
        await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.venue}`)}`);
        await app.until(`!!${view(s.venue)}?.querySelector('.akb .akb-acts .btn.pri')`, 20_000);
        await app.until(`${chipNames(view(s.venue))}.length === 3`, 15_000);
        await app.run(`${view(s.venue)}.querySelector('.akb .akb-acts .btn.pri').click()`);
        await waitFor(`${tag} the venue answered`, () => answerOf(app.hub, s.venue));
        await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${s.venue}`)}`);
        await app.until(`!!${view(s.venue)}?.querySelector('.akna-sent')`, 20_000);
        await app.run(`${view(s.venue)}.querySelector('.anote-s').scrollIntoView({ block: 'center' })`);
        await app.until(`(() => { const i = ${view(s.venue)}.querySelector('.akfu-sent[aria-label="Files with the comment"] .akfu-th'); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
        await check("read back", view(s.venue), ".akfu-sent .akfu-o");
        await shoot(app, `${tag}-saved`);
      }
    } finally {
      await app.close();
    }
  });
}

// ── The answer bar's comment folded to its icon on a narrow bar (itm_01MA6KNXBHR8H8844HHZ0FP6WR, Step 4) ─────────────

test("at 390, the bar's comment folds to its icon: opened and folded back, held open by words, a file and a mic, drawn again open, never Your answer", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const L = await import("./dictation-inputs-lib.mjs");
  try {
    await coarse(app, true);
    const s = seed(app.hub, "fold-390");
    await app.run(spy);
    const open = async (id) => {
      await app.run(`location.hash = ${J(`#/p/${s.project}/inbox/${id}`)}`);
      await app.until(`!!${view(id)}?.querySelector('.akb .akb-row')`, 20_000);
    };
    const bar = `${view(s.venue)}.querySelector('.akb')`;
    const icon = `${bar}.querySelector('.akb-cm')`;
    const field = `${bar}.querySelector('.akf-w textarea')`;
    const state = (b = bar) =>
      app.run(`(() => { const bar = ${b}; const i = bar.querySelector('.akb-cm'); const w = bar.querySelector('.akf-w'); const f = w?.querySelector('textarea'); const a = document.activeElement;
        return { icon: !!i && i.getClientRects().length > 0, expanded: i?.getAttribute('aria-expanded') ?? null, field: !!w && w.getClientRects().length > 0, focus: a === f ? 'field' : a === i ? 'icon' : a === document.body ? 'body' : 'other' }; })()`);
    const until = (b, want, what) => app.until(`(() => { const bar = ${b}; const i = bar.querySelector('.akb-cm'); const w = bar.querySelector('.akf-w'); const s = { icon: !!i && i.getClientRects().length > 0, field: !!w && w.getClientRects().length > 0 }; return s.icon === ${want.icon} && s.field === ${want.field}; })()`, 5_000).catch(async (e) => { throw new Error(`${what}: ${e.message} ${J(await state(b))}`); });

    step("folded: the icon heads the buttons' row, a finger's size, the field away");
    await open(s.venue);
    await until(bar, { icon: true, field: false }, "folded at first");
    assert.equal((await state()).expanded, "false");
    const size = await app.run(`(() => { const r = ${icon}.getBoundingClientRect(); return Math.min(r.width, r.height); })()`);
    assert.ok(size >= 44, `the icon is ${size}px`);
    assert.equal(await app.run(`${icon}.getAttribute('aria-label')`), "Add a comment");

    step("the icon opens the field, the caret in it; Escape in the empty field folds it back, the focus on the icon");
    await app.run(`${icon}.click()`);
    await until(bar, { icon: true, field: true }, "opened");
    assert.deepEqual(await state(), { icon: true, expanded: "true", field: true, focus: "field" });
    await press(app, "Escape");
    await until(bar, { icon: true, field: false }, "folded by Escape");
    assert.deepEqual(await state(), { icon: true, expanded: "false", field: false, focus: "icon" });

    step("words held: no icon, Escape folds nothing; emptied, the icon is back and folds it");
    await app.run(`${icon}.click()`);
    await until(bar, { icon: true, field: true }, "opened again");
    await app.run(typeInto(field, "Only if the weather holds."));
    await until(bar, { icon: false, field: true }, "words held");
    await app.run(`${field}.focus()`);
    await press(app, "Escape");
    await sleep(200);
    assert.equal((await state()).field, true, "Escape never folds words away");
    await app.run(typeInto(field, ""));
    await until(bar, { icon: true, field: true }, "emptied: open, the icon back");
    await app.run(`${icon}.click()`);
    await until(bar, { icon: true, field: false }, "the icon folds the empty field");

    step("a mic recording: the icon steps aside and nothing folds the field under it (P2-1)");
    await app.run(`${icon}.click()`);
    await until(bar, { icon: true, field: true }, "opened for the mic");
    const mic = await L.stage(app, `${bar}.querySelector('.akf-w')`, "recording");
    await until(bar, { icon: false, field: true }, "recording");
    await L.settle(app, `__pill.dictation.stage(null, { who: ${J(mic)} })`);
    await until(bar, { icon: true, field: true }, "the recording over");

    step("a file held: drawn again (another ask and back), the field is open; its last chip taken away, it stays, the focus in it (P2-2)");
    await app.run(pasteInto(field, [["plan.txt", "text/plain", "The terrace plan."]]));
    await app.until(`${chipNames(bar)}.length === 1`, 15_000);
    await until(bar, { icon: false, field: true }, "a file held");
    await open(s.cache);
    await open(s.venue);
    await app.until(`${chipNames(bar)}.length === 1`, 15_000);
    await until(bar, { icon: false, field: true }, "drawn again holding a file");
    // The ask's own title takes a focus left on the page for 1.5 s after it opens (AskView's `place`): pressed after that,
    // as a person reading it would, the chip's own focus back is what is measured here.
    await sleep(1700);
    // Pressed as a pointer presses it, where it is drawn: the Remove takes the focus, then goes with its chip.
    // Every focus move from here on, kept for the failure message: where it went, and who asked for it.
    await app.run(`(() => { const d = (e) => e ? e.tagName + '.' + String(e.className).slice(0, 30) : 'null'; window.__ft = [];
      document.addEventListener('focusin', (e) => window.__ft.push('in ' + d(e.target)), true);
      document.addEventListener('focusout', (e) => window.__ft.push('out ' + d(e.target) + ' > ' + d(e.relatedTarget)), true);
      const f = HTMLElement.prototype.focus; HTMLElement.prototype.focus = function (...a) { window.__ft.push('focus() ' + d(this) + ' ' + (new Error().stack.split('\\n')[2] || '').trim().slice(0, 90)); return f.apply(this, a); };
      return true; })()`);
    const rm = await app.run(`(() => { const x = ${bar}.querySelector('.akna .akfu-x'); x.scrollIntoView({ block: 'center' }); const r = x.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await clickAt(app, rm.x, rm.y);
    await app.until(`${chipNames(bar)}.length === 0`, 10_000);
    await until(bar, { icon: true, field: true }, "the last chip gone");
    const where = `(() => { const a = document.activeElement; return a ? a.tagName + '.' + a.className + ' [' + (a.getAttribute('aria-label') || (a === document.body ? '' : a.textContent.trim().replace(/\\s+/g, ' ').slice(0, 40))) + ']' : null; })()`;
    await app.until(`document.activeElement === ${field}`, 5_000).catch(async (e) => { throw new Error(`the focus after the last chip: ${e.message} ${J(await state())} on ${await app.run(where)} trace ${J(await app.run(`window.__ft`))}`); });
    assert.equal((await state()).expanded, "true");

    step("Answer in words is Your answer, never folded; Use the buttons gives the bar back folded (P2-3)");
    const cbar = `${view(s.cache)}.querySelector('.akb')`;
    await open(s.cache);
    await until(cbar, { icon: true, field: false }, "the approval folded");
    await app.run(click(cbar, ".akb-acts .lk", "Answer in words"));
    await until(cbar, { icon: false, field: true }, "Your answer");
    assert.equal(await app.run(`${cbar}.querySelector('.akf-w textarea').placeholder`), "Your answer");
    await app.run(`${cbar}.querySelector('.akf-w textarea').focus()`);
    await app.run(click(cbar, ".akb-acts .lk", "Use the buttons"));
    await until(cbar, { icon: true, field: false }, "the buttons again, folded");
    assert.equal(await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`) <= 1, true, "no sideways scroll");
  } finally {
    await app.close();
  }
});
