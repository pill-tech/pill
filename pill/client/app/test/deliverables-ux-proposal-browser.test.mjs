// The Deliverables redesign under a hand (waves/active #64956), on the real app (a demo hub, the File Format Showcase):
// a marked passage and its number each opening the note, the waiting proposal opened by its pill, a version's own words,
// two sheets compared line for line, a file with no preview as one row. And its two gated parts, on four hubs: one that
// says both, one that says neither, and one for each alone.
//   deliverable_image_compare_slider: a picture's Compare under one divider, dragged and stepped by its keys.
//   deliverable_thread_stepper: a thread's files, one after another, while one is Expanded.
// Then what the two reviews of it asked for: a note the hub moved, lost or found twice; a note opened by its link; one mark
// for one number; a phone's 44px grab and a 360px phone's one-row strip; a file two threads share, and the keyboard kept
// through a step. And the third's: a passage picked under a whole Notes sheet, once the sheet is put away.
//
//   CHROME=… node --test test/deliverables-ux-proposal-browser.test.mjs   (needs target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { HUB, cmd, hubRead, registerKept, rows, uploadKept, workbookOf } from "./deliverables-seed.mjs";
import { createHash } from "node:crypto";

const J = JSON.stringify;
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "needs target/release/pill-hub and CHROME";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MAIN = "section.dlv:not([data-placement=inline])";
const SVG = (r) => Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><circle cx="160" cy="100" r="${r}" fill="#345"/></svg>`);

/** The app on a demo hub that says `features` (`PILL_HUB_FEATURES`), its showcase seeded, and hands to press it with; stopped with the test (`signal`). */
async function world(features, signal) {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase, showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  let app;
  try {
    app = await openApp({ width: 1440, height: 900, hover: true, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  try {
    const w = await seedShowcase(app.hub);
    const revise = (deliverable, head, name, mime, bytes) => {
      const attachment = uploadKept(app.hub, name, mime, bytes);
      cmd(app.hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Second cut", expect_head: head }, w.thread);
    };
    // The picture's second revision, so it has two sides to compare, and a note on it; a note on the plan's words.
    const art = (await showcaseFiles()).find((f) => f.key === "png").revisions[0].bytes;
    revise(w.files.png.deliverable, w.files.png.head, w.files.png.name, "image/png", art);
    const head = rows(app.hub, "deliverable").find((d) => d.id === w.files.png.deliverable).head_revision;
    cmd(app.hub, "deliverable.note_add", { deliverable: w.files.png.deliverable, revision: head, selector: { kind: "geometry", x: 0.4, y: 0.4, w: 0.1, h: 0.1 }, body: "Warmer.", send: true }, w.thread);
    cmd(app.hub, "deliverable.note_add", { deliverable: w.files.md.deliverable, revision: w.files.md.head, selector: { kind: "text", exact: "The Gulf opens first" }, body: "Say the date.", send: true }, w.thread);
    await sleep(600);

    const go = (screen) => app.run(`__pill.go({ project: ${J(w.project)}, screen: ${J(screen)} })`);
    const has = (sel, ms = 25_000) => app.until(`!!document.querySelector(${J(sel)})`, ms);
    const there = (sel) => app.run(`!!document.querySelector(${J(sel)})`);
    const box = (sel) => app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
    const mouse = (type, x, y, buttons = 0) => app.send("Input.dispatchMouseEvent", { type, x, y, buttons, ...(type === "mouseMoved" ? {} : { button: "left", clickCount: 1 }) });
    const press = async (x, y) => (await mouse("mouseMoved", x, y), await mouse("mousePressed", x, y, 1), await mouse("mouseReleased", x, y));
    const middle = async (sel) => {
      const b = await box(sel);
      await press(b.x + b.w / 2, b.y + b.h / 2);
    };
    /** A key as a person presses it, on whatever has the focus. */
    const key = async (k) => {
      const text = k === "Enter" ? { text: "\r" } : {};
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code: k, windowsVirtualKeyCode: k === "Enter" ? 13 : 9, ...text });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k, windowsVirtualKeyCode: k === "Enter" ? 13 : 9 });
    };
    /** A finger, or the mouse again. */
    const touch = (enabled) => app.send("Emulation.setTouchEmulationEnabled", enabled ? { enabled, maxTouchPoints: 5 } : { enabled });
    const size = (width, height, mobile = false) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });
    return { app, w, revise, go, has, there, box, mouse, press, middle, size, key, touch };
  } catch (e) {
    await app.close();
    throw e;
  }
}

/** The picture in Compare, both its sides' words drawn. */
async function comparePicture(t, id) {
  await t.go({ kind: "deliverable", id, view: "compare" });
  await t.has("section.dlv[data-placement=compare] .dlv-side[data-side=main] .dla-img");
  await sleep(500);
}
const seen = `(() => { const at = (s) => { const e = document.querySelector("section.dlv[data-placement=compare] .dlv-side[data-side=" + s + "]"); return !!e && e.getBoundingClientRect().width > 0; }; return { before: at("before"), main: at("main"), pick: [...document.querySelectorAll("section.dlv .dlv-compare-pick button")].filter((b) => b.getBoundingClientRect().width > 0).map((b) => b.textContent.trim()), layout: !!document.querySelector(".dlv-cmpview"), cut: !!document.querySelector(".dla-cut"), pins: document.querySelectorAll("section.dlv[data-placement=compare] .dla-pin").length }; })()`;

/** Compare as it is with no slider: side by side, one at a time where narrow, its pins where they were. */
async function noSlider(t) {
  await comparePicture(t, t.w.files.png.deliverable);
  assert.deepEqual(await t.app.run(seen), { before: true, main: true, pick: [], layout: false, cut: false, pins: 1 }, "beside each other, nothing else");
  await t.size(390, 844, true);
  await t.app.until(`document.querySelectorAll("section.dlv .dlv-compare-pick button").length === 2`, 10_000);
  await sleep(400);
  const phone = await t.app.run(seen);
  assert.deepEqual(phone, { before: false, main: true, pick: ["Rev 1", "Rev 2"], layout: false, cut: false, pins: 1 }, "a phone: one at a time");
  assert.equal(await t.app.run(`getComputedStyle(document.querySelector("section.dlv[data-placement=compare] .dlv-side[data-side=main]")).borderInlineStartWidth`), "0px", "and no rule down its edge");
  await t.size(1440, 900);
}

/** No way through a thread's files: not in the bar, nor in More. */
async function noStepper(t) {
  await t.go({ kind: "deliverable", id: t.w.files.md.deliverable });
  await t.has(`${MAIN} .dla-md-body`);
  await sleep(2_000);
  assert.equal(await t.there(".dlv-sibs"), false);
  await t.size(700, 900);
  await sleep(500);
  assert.deepEqual((await more(t)).filter((x) => /^(Next|Previous) file$/.test(x)), []);
  await t.size(1440, 900);
}

/** What More offers, opened and shut again. */
async function more(t) {
  await t.app.run(`(document.querySelector(${J(`${MAIN} .dlv-bar [aria-label^="More"]`)}).click(), true)`);
  await t.app.until(`document.querySelectorAll('[role=menu] [role^=menuitem]').length > 0`, 10_000);
  const items = await t.app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].map((n) => (n.querySelector('span')?.textContent ?? n.textContent).trim())`);
  await t.app.run(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
  await t.app.until(`!document.querySelector('[role=menu]')`, 10_000);
  return items;
}

async function slider(t) {
  const { app, w } = t;
  await comparePicture(t, w.files.png.deliverable);
  // A desktop opens beside each other; one press lays one over the other.
  assert.deepEqual(await app.run(seen), { before: true, main: true, pick: [], layout: true, cut: false, pins: 0 }, "two pictures, no pins over them");
  await app.run(`([...document.querySelectorAll(".dlv-cmpview button")].find((b) => b.textContent.trim() === "Slider").click(), true)`);
  await t.has(".dla-cut");
  await sleep(500);
  const at = () => app.run(`Number(document.querySelector(".dla-cut").getAttribute("aria-valuenow"))`);
  assert.equal(await at(), 50);
  assert.equal((await app.run(seen)).before, false, "one frame");
  const img = await t.box("section.dlv .dlv-side[data-side=main] .dla-img");
  const y = img.y + img.h / 2;
  await t.mouse("mouseMoved", img.x + img.w / 2, y);
  await t.mouse("mousePressed", img.x + img.w / 2, y, 1);
  for (const f of [0.45, 0.35, 0.25]) await t.mouse("mouseMoved", img.x + img.w * f, y, 1);
  await t.mouse("mouseReleased", img.x + img.w * 0.25, y);
  assert.ok(Math.abs((await at()) - 25) <= 1, `dragged to a quarter: ${await at()}`);
  await t.mouse("mouseMoved", img.x + img.w * 0.8, y);
  assert.ok(Math.abs((await at()) - 25) <= 1, "let go, it stays");
  await app.run(`(document.querySelector(".dla-cut").focus(), true)`);
  const key = (k) => app.run(`(document.querySelector(".dla-cut").dispatchEvent(new KeyboardEvent("keydown", { key: ${J(k)}, bubbles: true })), true)`);
  const from = await at();
  await key("ArrowRight");
  assert.equal(await at(), from + 2);
  await key("End");
  await key("ArrowRight");
  assert.equal(await at(), 100, "never past its end");

  // A phone has the slider first, and each revision whole beside it.
  await t.go({ kind: "needs" });
  await sleep(400);
  await t.size(390, 844, true);
  await comparePicture(t, w.files.png.deliverable);
  await t.has(".dla-cut");
  assert.deepEqual((await app.run(seen)).pick, ["Slider", "Rev 1", "Rev 2"]);
  await app.run(`([...document.querySelectorAll(".dlv-compare-pick button")].find((b) => b.textContent.trim() === "Rev 1").click(), true)`);
  await app.until(`!document.querySelector(".dla-cut")`, 10_000);
  const one = await app.run(seen);
  assert.deepEqual([one.before, one.main], [true, false], "Rev 1 alone");
  await t.size(1440, 900);

  // An SVG keeps its two sides: it is drawn from its bytes.
  registerKept(app.hub, { project: w.project, thread: w.thread, name: "Mark.svg", mime: "image/svg+xml", bytes: SVG(40) });
  const svg = rows(app.hub, "deliverable").find((d) => d.name === "Mark.svg");
  t.revise(svg.id, svg.head_revision, "Mark.svg", "image/svg+xml", SVG(60));
  await comparePicture(t, svg.id);
  const drawn = await app.run(seen);
  assert.deepEqual([drawn.before, drawn.main, drawn.layout, drawn.cut], [true, true, false, false]);

  // A first revision that is no picture can't lie over the second: they go back beside each other, and it says why.
  registerKept(app.hub, { project: w.project, thread: w.thread, name: "Cover.png", mime: "image/png", bytes: Buffer.from("not a picture") });
  const cover = rows(app.hub, "deliverable").find((d) => d.name === "Cover.png");
  const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
  t.revise(cover.id, cover.head_revision, "Cover.png", "image/png", (await showcaseFiles()).find((f) => f.key === "png").revisions[0].bytes);
  await t.size(390, 844, true);
  await comparePicture(t, cover.id);
  await app.until(`!document.querySelector(".dla-cut") && document.querySelectorAll("section.dlv .dlv-compare-pick button").length === 2`, 15_000);
  await t.size(1440, 900);
}

async function stepper(t) {
  const { app, w } = t;
  // A thread's files, one after another, in the order it made them; Back still goes where the first was opened from.
  await t.go({ kind: "deliverables" });
  await sleep(400);
  await t.go({ kind: "deliverable", id: w.files.md.deliverable });
  await t.has(`${MAIN} .dla-md-body`);
  const count = `document.querySelector(".dlv-sibs-n")?.textContent`;
  await app.until(`/^5 \\/ \\d+$/.test(${count})`, 20_000);
  const total = Number((await app.run(count)).split(" / ")[1]);
  await t.middle('.dlv-sibs button[aria-label="Next file"]');
  await app.until(`location.hash.includes(${J(w.files.ts.deliverable)}) && ${count} === "6 / ${total}" && !!document.querySelector(${J(`${MAIN} .dla-code`)})`, 20_000);
  await t.middle('.dlv-sibs button[aria-label="Previous file"]');
  await app.until(`location.hash.includes(${J(w.files.md.deliverable)}) && ${count} === "5 / ${total}"`, 20_000);
  // At any width it is in the bar, never in More.
  for (const [w_, h_, finger] of [[700, 900, false], [390, 844, true]]) {
    await t.size(w_, h_, finger);
    await sleep(500);
    assert.equal(await app.run(`[...document.querySelectorAll(".dlv-bar :is(.dlv-close,.dlv-sibs button)")].filter((b) => b.getClientRects().length > 0).length`), 3, `${w_}: Close and the two steps`);
    assert.deepEqual((await more(t)).filter((x) => /^(Next|Previous) file/.test(x)), []);
  }
  await t.size(1440, 900);
  await app.run("(history.back(), true)");
  await app.until(`!location.hash.includes("/deliverable/")`, 10_000);
}

test("a hub that says neither part: a picture's Compare and an Expanded file as they were; the rest of the redesign under a hand", { skip, timeout: 600_000 }, async ({ signal }) => {
  const t = await world("stable,-deliverable_thread_stepper", signal);
  const { app, w } = t;
  try {
    await noSlider(t);
    await noStepper(t);

    // The note on the plan's words: its number, then the words themselves, each open it.
    await t.has(`${MAIN} .dla-mk`);
    const picked = `document.querySelector(${J(`${MAIN} .dlv-note.is-selected .dlv-note-body`)})?.textContent === "Say the date."`;
    await t.middle(`${MAIN} .dla-mk`);
    await app.until(picked);
    await t.go({ kind: "needs" });
    await sleep(700);
    await t.go({ kind: "deliverable", id: w.files.md.deliverable });
    await t.has(`${MAIN} .dla-mk`);
    assert.equal(await app.run(picked), false, "opened afresh: none picked");
    const words = await app.run(`(() => { const p = document.querySelector(${J(`${MAIN} .dla-md-body p`)}); const r = document.createRange(); const n = document.createTreeWalker(p, NodeFilter.SHOW_TEXT).nextNode(); r.setStart(n, 4); r.setEnd(n, 8); const b = r.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
    await t.press(words.x, words.y);
    await app.until(picked);

    // The proposal that waits: its pill opens it, and the strip says what it is.
    await t.go({ kind: "deliverable", id: w.files.xlsx.deliverable });
    await t.has(`${MAIN} .dlv-proposal-pill`);
    assert.equal(await app.run(`document.querySelector(${J(`${MAIN} .dlv-proposal-pill`)}).textContent.replace(/\\s+/g, " ").trim()`), "Review proposal");
    // Its versions each say what they changed.
    await app.run(`(document.querySelector(${J(`${MAIN} .dlv-rev`)}).click(), true)`);
    await app.until(`document.querySelectorAll(".dlv-rev-menu .dlv-rev-what").length === 3`, 10_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll(".dlv-rev-menu .dlv-rev-what")].map((n) => n.textContent)`), ["Levant to Maghreb", "Levant and Horn updated", "First cut"]);
    await app.run(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
    await app.until(`!document.querySelector(".dlv-rev-menu")`, 10_000);
    await t.middle(`${MAIN} .dlv-proposal-pill`);
    await app.until(`document.querySelector(${J(`${MAIN} .dlv-proposal-sum`)})?.textContent.includes("Levant to Maghreb")`, 20_000);
    // Under a mouse Accept stands as far from its end of the strip as the words from theirs.
    const ends = await app.run(`(() => { const s = document.querySelector(${J(`${MAIN} .dlv-proposal`)}), r = s.getBoundingClientRect(); return [s.querySelector(".dlv-proposal-head").getBoundingClientRect().left - r.left, r.right - [...s.querySelectorAll("button")].at(-1).getBoundingClientRect().right].map(Math.round); })()`);
    assert.deepEqual(ends, [12, 12]);

    // Compared, its two sheets stand line for line, the changed cells marked on both.
    await app.run(`([...document.querySelectorAll(${J(`${MAIN} .dlv-proposal button`)})].find((b) => b.textContent.trim() === "Compare").click(), true)`);
    const side = (s) => `(() => { const e = document.querySelector("section.dlv[data-placement=compare] .dlv-side[data-side=${s}]"); return { grid: Math.round(e?.querySelector(".dlv-grid")?.getBoundingClientRect().top ?? -1), cells: [...(e?.querySelectorAll(".dlv-grid td[aria-selected=true]") ?? [])].map((c) => ({ cell: c.dataset.cell, top: Math.round(c.getBoundingClientRect().top) })) }; })()`;
    /** Both sides once they are on a change other than `was`: the same cells of each, on the same lines. */
    const both = async (was = "") => {
      await app.until(`(() => { const [a, b] = [${side("before")}, ${side("main")}]; const at = (x) => x.cells.map((c) => c.cell).join(); return a.cells.length > 0 && at(a) === at(b) && at(a) !== ${J(was)}; })()`, 30_000);
      await sleep(500);
      const [before, main] = [await app.run(side("before")), await app.run(side("main"))];
      assert.deepEqual(before, main, "the same cells, on the same lines");
      return main.cells.map((c) => c.cell).join();
    };
    const first = await both();
    const strips = `[...document.querySelectorAll("section.dlv[data-placement=compare] .dlv-office-diff")].filter((d) => d.getBoundingClientRect().height > 0).length`;
    assert.equal(await app.run(strips), 0, "no summary over one side alone");
    await app.run(`(document.querySelector('.dlv-stepper [aria-label="Next change"]').click(), true)`);
    assert.notEqual(await both(first), first, "the next change, on both");
    // One side at a time, the summary is there again.
    await t.size(1000, 900);
    await app.until(`${strips} === 1`, 10_000);
    await t.size(1440, 900);

    // A phone's strip: what is proposed, then the three decisions, on one row.
    await t.size(390, 844, true);
    await t.go({ kind: "deliverable", id: w.files.xlsx.deliverable, rev: "3" });
    await t.has(`${MAIN} .dlv-proposal .dlv-proposal-sum`);
    await sleep(500);
    const strip = await app.run(`(() => { const s = document.querySelector(${J(`${MAIN} .dlv-proposal`)}); const on = [...s.querySelectorAll("button")].filter((b) => b.getBoundingClientRect().width > 0); return { sum: s.querySelector(".dlv-proposal-sum").getBoundingClientRect().width > 0, words: on.map((b) => b.textContent.trim()), tops: new Set(on.map((b) => Math.round(b.getBoundingClientRect().top))).size }; })()`);
    assert.deepEqual(strip, { sum: true, words: ["Compare", "Reject", "Accept"], tops: 1 });
    await t.size(1440, 900);

    // In the thread, a file nothing draws is one row; a picture keeps its crop, its pins left to the file.
    await t.go({ kind: "thread", id: w.thread });
    const card = (id) => `.dlc[data-deliverable="${id}"]`;
    await t.has(card(w.files.other.deliverable));
    for (const key of ["rtf", "other"]) assert.deepEqual(await app.run(`(() => { const c = document.querySelector(${J(card(w.files[key].deliverable))}); return [c.hasAttribute("data-compact"), !!c.querySelector(".dlc-crop"), !!c.querySelector(".dlc-ic"), c.getBoundingClientRect().height <= 44, getComputedStyle(c.querySelector(".dlc-act")).backgroundColor !== getComputedStyle(c).backgroundColor]; })()`), [true, false, true, true, true], `${key}: a row, its Open a face on it`);
    assert.equal(await t.there(`${card(w.files.png.deliverable)} .dlc-crop`), true);
  } finally {
    await app.close();
  }
});

test("a hub that says both: the slider and the stepper under a hand", { skip, timeout: 600_000 }, async ({ signal }) => {
  const t = await world("stable,deliverable_image_compare_slider", signal);
  try {
    await stepper(t);
    await slider(t);
  } finally {
    await t.app.close();
  }
});

test("each part is its own: a hub that says the slider alone has no stepper, and one that says the stepper alone, as every hub does, no slider", { skip, timeout: 600_000 }, async ({ signal }) => {
  for (const [told, on, off] of [["stable,deliverable_image_compare_slider,-deliverable_thread_stepper", slider, noStepper], ["stable", stepper, noSlider]]) {
    const t = await world(told, signal);
    try {
      await off(t);
      await on(t);
    } finally {
      await t.app.close();
    }
  }
});

// ------------------------------------------------------------------------------------------------ what the reviews found

const TEXT = (over = "") => `# Order of opening

The north wing opens first.

${Array.from({ length: 60 }, (_, i) => `Paragraph ${i + 1} says what the week holds, and nothing that is said twice.`).join("\n\n")}

${over}The south wing opens last.
`;
const textNote = (t, deliverable, revision, exact, body, over = {}) => {
  cmd(t.app.hub, "deliverable.note_add", { deliverable, revision, selector: { kind: "text", exact, ...over }, body, send: true }, t.w.thread);
  return hubRead(t.app.hub, "deliverables.notes", { deliverable }).notes.find((n) => n.body === body).id;
};
/** What a document marks: its numbers, the words tinted (each highlight's own), and what it lists instead. */
const MARKS = `(() => {
  const words = (n) => [...(CSS.highlights.get(n) ?? [])].filter((r) => r.startContainer.isConnected && r.startContainer.parentElement.closest(${J(MAIN)})).map((r) => r.toString());
  return {
    marks: [...document.querySelectorAll(${J(`${MAIN} .dla-mk`)})].map((b) => b.textContent.trim()),
    tinted: words("dlv-note").sort(), on: words("dlv-note-on"),
    listed: [...document.querySelectorAll(${J(`${MAIN} .dla-quote`)})].map((b) => b.querySelector(".dla-pin-n").textContent + " " + b.querySelector(".dla-quote-t").textContent),
  };
})()`;

test("a note's place as the hub has it: moved, lost, found twice; opened by its link; one mark a number", { skip, timeout: 600_000 }, async ({ signal }) => {
  const t = await world("stable", signal);
  const { app, w } = t;
  try {
    // Three notes on the first revision; the second says two of their words elsewhere, or again.
    const id = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Opening.md", mime: "text/markdown", bytes: Buffer.from("North opens first.\n\nEast waits.\n\nWest follows.\n\nSouth opens last.\n") });
    const first = rows(app.hub, "deliverable").find((d) => d.id === id).head_revision;
    const moved = textNote(t, id, first, "North opens first", "Moved.");
    const lost = textNote(t, id, first, "East waits", "Lost.");
    const twice = textNote(t, id, first, "West follows", "Twice.");
    textNote(t, id, first, "South opens last", "Same.");
    t.revise(id, first, "Opening.md", "text/markdown", Buffer.from("North opens first, says the old plan.\n\nNorth now opens second.\n\nEast waits, on another matter.\n\nWest follows. West follows.\n\nSouth opens last.\n"));
    const second = rows(app.hub, "deliverable").find((d) => d.id === id).head_revision;
    const remap = (note, state, selector) => cmd(app.hub, "deliverable.note_update", { note, remap: { state, revision: second, ...(selector ? { selector } : {}) } }, w.thread);
    remap(moved, "mapped", { kind: "text", exact: "North now opens second" });
    remap(lost, "orphaned");
    remap(twice, "ambiguous");
    await sleep(400);
    await t.go({ kind: "deliverable", id });
    await t.has(`${MAIN} .dla-mk`);
    await app.until(`document.querySelectorAll(${J(`${MAIN} .dla-quote`)}).length === 2`, 10_000);
    assert.deepEqual(await app.run(MARKS), { marks: ["1", "4"], tinted: ["North now opens second", "South opens last"], on: [], listed: ["2 East waits", "3 West follows"] }, "the second revision");
    // The revision they were written on has every one where it was.
    await t.go({ kind: "deliverable", id, rev: "1" });
    await app.until(`document.querySelectorAll(${J(`${MAIN} .dla-mk`)}).length === 4`, 20_000);
    assert.deepEqual(await app.run(MARKS), { marks: ["1", "2", "3", "4"], tinted: ["East waits", "North opens first", "South opens last", "West follows"], on: [], listed: [] }, "the first");

    // A long document, its note at the foot, opened by the note's link: the words are in view, once.
    const long = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Long.md", mime: "text/markdown", bytes: Buffer.from(TEXT()) });
    const head = rows(app.hub, "deliverable").find((d) => d.id === long).head_revision;
    const foot = textNote(t, long, head, "The south wing opens last.", "Which day?");
    textNote(t, long, head, "south wing opens", "Overlaps it.");
    textNote(t, long, head, "The north wing opens first.", "One.");
    textNote(t, long, head, "The north wing opens first.", "Two, on the same words.");
    await sleep(400);
    await t.go({ kind: "needs" });
    await sleep(400);
    // The first document with a picked note this page draws after a reload: its tint is made with it, before the others'.
    await app.run(`(location.hash = __pillRoute.hashOf({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(long)}, note: ${J(foot)} } }), location.reload(), true)`).catch(() => {});
    await sleep(1_500);
    await t.has(`${MAIN} .dla-mk`, 45_000);
    const scroller = `document.querySelector(${J(`${MAIN} .dla-md`)})`;
    const inView = `(() => { const r = [...CSS.highlights.get("dlv-note-on")][0]?.getBoundingClientRect(); const v = ${scroller}.getBoundingClientRect(); return !!r && r.top >= v.top && r.bottom <= v.bottom; })()`;
    await app.until(inView, 10_000);
    const drawn = await app.run(MARKS);
    assert.deepEqual(drawn.on, ["The south wing opens last."]);
    assert.deepEqual(drawn.marks, ["3", "1", "2"], "two notes on the same words: one number, one mark");
    assert.deepEqual(await app.run(`["dlv-note", "dlv-note-on"].map((n) => CSS.highlights.get(n).priority)`), [0, 1], "the picked note's tint is over the others'");
    // Scrolled away, then laid out again: the page is left where the reader has it.
    await app.run(`(${scroller}.scrollTop = 0, true)`);
    await t.size(1300, 900);
    await sleep(800);
    assert.equal(await app.run(`${scroller}.scrollTop`), 0, "a resize never takes the page back to it");
    await t.size(1440, 900);
    await sleep(500);

    // A right or a middle press on marked words is the browser's; the main button's is the note's.
    const picked = `[...document.querySelectorAll(${J(`${MAIN} .dlv-note.is-selected .dlv-note-body`)})].map((n) => n.textContent)`;
    const at = await app.run(`(() => { const r = [...CSS.highlights.get("dlv-note")].find((r) => r.toString().startsWith("The north")).getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
    const was = await app.run(picked);
    for (const [button, buttons] of [["right", 2], ["middle", 4]]) {
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button, buttons, clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button, buttons: 0, clickCount: 1 });
      await sleep(200);
      assert.deepEqual(await app.run(picked), was, `${button}: the same note stays picked`);
    }
    await t.press(at.x, at.y);
    await app.until(`${picked}.join() === "One."`, 5_000);

    // A mark at rest, picked, and with the keyboard on it each look their own: the keys' is the number at its full strength
    // on a plate of tone, never a ring, and never a step back toward a resolved one's grey.
    const look = (n) => app.run(`(() => { const c = getComputedStyle([...document.querySelectorAll(${J(`${MAIN} .dla-mk`)})].find((b) => b.textContent.trim() === ${J(n)})); return [c.backgroundColor, c.transform].join(" "); })()`);
    const [selected, rest] = [await look("3"), await look("2")];
    await app.run(`(document.body.focus(), true)`);
    await t.key("Tab");
    const focusOn = (n) => app.run(`([...document.querySelectorAll(${J(`${MAIN} .dla-mk`)})].find((b) => b.textContent.trim() === ${J(n)}).focus({ focusVisible: true }), true)`);
    await focusOn("2");
    const focused = await look("2");
    await focusOn("3");
    const both = await look("3");
    assert.equal(new Set([selected, rest, focused, both]).size, 4, J({ rest, selected, focused, both }));
    const worn = await app.run(`(() => {
      const mark = document.activeElement, c = getComputedStyle(mark), rgb = (v) => { const x = document.createElement("canvas").getContext("2d", { willReadFrequently: true }); x.fillStyle = v; x.fillRect(0, 0, 1, 1); return [...x.getImageData(0, 0, 1, 1).data].slice(0, 3); };
      const own = getComputedStyle([...document.querySelectorAll(${J(`${MAIN} .dla-mk`)})].find((b) => b.textContent.trim() === "2")).backgroundColor;
      const ground = getComputedStyle(document.querySelector("section.dlv")).getPropertyValue("--u-ground");
      const off = (a, b) => Math.max(...rgb(a).map((v, i) => Math.abs(v - rgb(b)[i])));
      return { full: c.backgroundImage.includes(own), plate: off(c.backgroundColor, ground), shadow: c.boxShadow, outline: c.outlineStyle };
    })()`);
    assert.deepEqual([worn.full, worn.shadow, worn.outline], [true, "none", "none"], J(worn));
    assert.ok(worn.plate >= 24, `its plate shows on the page: ${J(worn)}`);

    // Two sheets compared, the second's own sheet renamed: the older side, which has none by that name, keeps no mark.
    const wb = (a, name, b) => workbookOf({ Summary: [["Region", "Budget"], ["Gulf", a]], [name]: [["Region", "Spent"], ["Gulf", b]] });
    const xlsx = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    const book = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Renamed.xlsx", mime: xlsx, bytes: wb(10, "Spend", 5) });
    const bytes = wb(20, "Spend 2027", 6);
    const cells = (sheet_name) => ({ kind: "cells", sheet_name, range: "B2" });
    cmd(app.hub, "deliverable.commit_revision", { deliverable: book, content_ref: { kind: "attachment", attachment: uploadKept(app.hub, "Renamed.xlsx", xlsx, bytes) }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Second cut", change_set_summary: { headline: "Two cells", changed_count: 2, selectors: [cells("Summary"), cells("Spend 2027")] }, expect_head: rows(app.hub, "deliverable").find((d) => d.id === book).head_revision }, w.thread);
    await t.go({ kind: "deliverable", id: book, view: "compare" });
    const chosen = `["before", "main"].map((s) => [...document.querySelectorAll("section.dlv[data-placement=compare] .dlv-side[data-side=" + s + "] .dlv-grid td[aria-selected=true]")].map((c) => c.dataset.cell).join())`;
    await app.until(`document.querySelectorAll("section.dlv[data-placement=compare] .dlv-side .dlv-grid").length === 2 && !!document.querySelector('.dlv-stepper [aria-label="Next change"]:not(:disabled)')`, 45_000);
    await sleep(900);
    // Twice round its changes (a cell is said by its row and column, from 0): the cell on the sheet both have, the new name (no cell at all), the cell on the renamed one.
    const seenAt = [];
    for (let i = 0; i < 6; i++) {
      await app.run(`(document.querySelector('.dlv-stepper [aria-label="Next change"]').click(), true)`);
      await sleep(900);
      seenAt.push(J(await app.run(chosen)));
    }
    assert.deepEqual(new Set(seenAt), new Set([J(["1:1", "1:1"]), J(["", ""]), J(["", "1:1"])]), "each change marked where it is, and nothing left of the one before");
    assert.deepEqual(seenAt.slice(0, 3), seenAt.slice(3), "the same the second time round");
  } finally {
    await app.close();
  }
});

test("under a finger: the Notes grab's whole 44px, a 360px phone's one-row strip, Accept clear of the edge, a card's whole name", { skip, timeout: 600_000 }, async ({ signal }) => {
  const t = await world("stable", signal);
  const { app, w } = t;
  try {
    await t.touch(true);
    await t.size(390, 844, true);
    await app.until(`matchMedia("(pointer: coarse)").matches`, 5_000);
    await t.go({ kind: "deliverable", id: w.files.md.deliverable });
    await t.has(`${MAIN} .dlv-notes-btn`);
    await app.run(`(document.querySelector(${J(`${MAIN} .dlv-notes-btn`)}).click(), true)`);
    await t.has(`${MAIN} .dlv-notes .dlv-sheet-handle`);
    await sleep(900);
    // What a finger meets down the grab, at its middle; and the tabs and the × keep all of theirs.
    const hits = await app.run(`(() => {
      const n = document.querySelector(${J(`${MAIN} .dlv-notes`)});
      const grab = n.querySelector(".dlv-sheet-handle");
      const g = grab.getBoundingClientRect();
      const own = (el) => { const r = el.getBoundingClientRect(); return [r.top + 1, r.top + r.height / 2, r.bottom - 1].every((y) => el.contains(document.elementFromPoint(r.left + r.width / 2, y))); };
      let met = 0;
      for (let y = 0; y < g.height; y++) if (document.elementFromPoint(g.left + g.width / 2, g.top + y + 0.5) === grab) met++;
      return { h: g.height, met, tabs: [...n.querySelectorAll(".dlv-notes-head .dlv-seg [role=radio], .dlv-notes-head .dlv-seg button")].filter((b) => b.getClientRects().length).map(own), hide: own(n.querySelector(".dlv-notes-hide")) };
    })()`);
    assert.deepEqual([hits.h, hits.met, hits.hide, hits.tabs.every(Boolean), hits.tabs.length > 0], [44, 44, true, true, true], J(hits));
    const g = await t.box(`${MAIN} .dlv-notes .dlv-sheet-handle`);
    const [x, y] = [g.x + g.w / 2, g.y + 40];
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await sleep(40);
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await app.until(`document.querySelector(${J(`${MAIN} .dlv-notes`)}).dataset.detent === "full"`, 5_000);

    // A picked passage stands clear above the Notes sheet, however it was picked: by the note's link, by its number low on
    // the page (Notes opens over it), and with Notes whole, once it steps down to half.
    const long = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Long.md", mime: "text/markdown", bytes: Buffer.from(TEXT()) });
    const head = rows(app.hub, "deliverable").find((d) => d.id === long).head_revision;
    const foot = textNote(t, long, head, "The south wing opens last.", "Which day?");
    textNote(t, long, head, "Paragraph 9 says what the week holds", "Which week?");
    textNote(t, long, head, "Paragraph 30 says what the week holds", "And here?");
    textNote(t, long, head, "9 says what", "Says who?");
    await sleep(400);
    const clear = `(() => {
      const r = [...CSS.highlights.get("dlv-note-on") ?? []][0]?.getBoundingClientRect(), n = document.querySelector(${J(`${MAIN} .dlv-notes`)}), v = document.querySelector(${J(`${MAIN} .dla-md`)}).getBoundingClientRect();
      return !!r && !!n && n.dataset.detent === "half" && n.getAnimations().every((a) => a.playState !== "running") && r.top >= v.top && r.bottom <= Math.min(v.bottom, n.getBoundingClientRect().top);
    })()`;
    await t.go({ kind: "needs" });
    await sleep(400);
    await app.run(`(location.hash = __pillRoute.hashOf({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(long)}, note: ${J(foot)} } }), true)`);
    await t.has(`${MAIN} .dla-mk`);
    await app.until(clear, 10_000);
    await t.go({ kind: "needs" });
    await sleep(400);
    await t.go({ kind: "deliverable", id: long });
    await t.has(`${MAIN} .dla-mk`);
    const markOf = (n) => `[...document.querySelectorAll(${J(`${MAIN} .dla-mk`)})].find((b) => b.textContent.trim() === ${J(n)})`;
    await app.run(`(document.querySelector(${J(`${MAIN} .dlv-notes`)}) && document.querySelector(${J(`${MAIN} .dlv-notes-hide`)}).click(), true)`);
    await app.until(`!document.querySelector(${J(`${MAIN} .dlv-notes`)})`, 5_000);
    const low = await app.run(`(() => { const v = document.querySelector(${J(`${MAIN} .dla-md`)}), m = ${markOf("2")}; v.scrollTop += m.getBoundingClientRect().top - v.getBoundingClientRect().bottom + 80; const r = m.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, h: innerHeight }; })()`);
    assert.ok(low.y > low.h * 0.6, `low on the page: ${J(low)}`);
    await t.press(low.x, low.y);
    await app.until(clear, 10_000);
    // Two numbers on one line stand 24px apart: a finger anywhere on either's face meets that one.
    const own = await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dla-mk`)})].filter((b) => ["2", "4"].includes(b.textContent.trim())).map((b) => { const r = b.getBoundingClientRect(); const at = []; for (let y = r.top + 1; y < r.bottom; y++) at.push(document.elementFromPoint(r.left + r.width / 2, y) === b); return { n: b.textContent.trim(), y: Math.round(r.top + r.height / 2), own: at.every(Boolean) }; })`);
    assert.deepEqual([own.map((o) => o.n), own.map((o) => o.own), own[1].y - own[0].y], [["2", "4"], [true, true], 24], J(own));
    await app.run(`(document.querySelector(${J(`${MAIN} .dlv-sheet-handle`)}).click(), true)`);
    await app.until(`document.querySelector(${J(`${MAIN} .dlv-notes`)}).dataset.detent === "full"`, 5_000);
    await sleep(600);
    await app.run(`([...document.querySelectorAll(${J(`${MAIN} .dlv-note`)})].find((n) => n.textContent.includes("And here?")).querySelector(".dlv-note-head").click(), true)`);
    await app.until(`[...document.querySelectorAll(${J(`${MAIN} .dlv-note.is-selected .dlv-note-body`)})].some((n) => n.textContent === "And here?")`, 5_000);
    await app.run(`(document.querySelector(${J(`${MAIN} .dlv-sheet-handle`)}).click(), true)`);
    await app.until(clear, 10_000);
    assert.ok(await app.run(`[...CSS.highlights.get("dlv-note-on")][0].toString().startsWith("Paragraph 30")`));
    // The last words of all: whole and back to half, they are still there, though the taller box had less to scroll.
    await app.run(`([...document.querySelectorAll(${J(`${MAIN} .dlv-note`)})].find((n) => n.textContent.includes("Which day?")).querySelector(".dlv-note-head").click(), true)`);
    await app.until(`${clear} && [...CSS.highlights.get("dlv-note-on")][0].toString() === "The south wing opens last."`, 10_000);
    for (const to of ["full", "half"]) {
      await app.run(`(document.querySelector(${J(`${MAIN} .dlv-sheet-handle`)}).click(), true)`);
      await app.until(`document.querySelector(${J(`${MAIN} .dlv-notes`)}).dataset.detent === ${J(to)}`, 5_000);
      await sleep(600);
    }
    await app.until(clear, 10_000);
    // Scrolled away from by the reader, it is left there as Notes goes and comes. The page has heard of the scroll before
    // the sheet is pressed, as it has under a hand: pressed in the same frame, the passage still counts as in view.
    await app.run(`(document.querySelector(${J(`${MAIN} .dla-md`)}).scrollTop = 0, new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))))`);
    for (const to of ["full", "half"]) {
      await app.run(`(document.querySelector(${J(`${MAIN} .dlv-sheet-handle`)}).click(), true)`);
      await app.until(`document.querySelector(${J(`${MAIN} .dlv-notes`)}).dataset.detent === ${J(to)}`, 5_000);
      await sleep(600);
    }
    assert.equal(await app.run(`document.querySelector(${J(`${MAIN} .dla-md`)}).scrollTop`), 0, "never taken back to it");

    /** The proposal's strip: how many rows its buttons stand in, its words' room, and what is left after Accept's face. */
    const strip = `(() => {
      const s = document.querySelector(${J(`${MAIN} .dlv-proposal`)});
      const on = [...s.querySelectorAll("button")].filter((b) => b.getBoundingClientRect().width > 0);
      const last = on.at(-1);
      const b = last.getBoundingClientRect();
      return { words: on.map((b) => b.textContent.trim()), rows: new Set(on.map((b) => Math.round(b.getBoundingClientRect().top))).size, h: Math.round(s.getBoundingClientRect().height), sum: Math.round(s.querySelector(".dlv-proposal-sum").getBoundingClientRect().width), beside: s.querySelector(".dlv-proposal-sum").getBoundingClientRect().right <= on[0].getBoundingClientRect().left, face: Math.round(s.getBoundingClientRect().right - b.right + parseFloat(getComputedStyle(last).borderRightWidth)) };
    })()`;
    for (const [width, height, mobile] of [[390, 844, true], [360, 780, true], [844, 390, true], [834, 1194, false]]) {
      await t.go({ kind: "needs" });
      await t.size(width, height, mobile);
      await sleep(400);
      await t.go({ kind: "deliverable", id: w.files.xlsx.deliverable, rev: "3" });
      await t.has(`${MAIN} .dlv-proposal .dlv-proposal-sum`);
      await sleep(600);
      const s = await app.run(strip);
      assert.deepEqual(s.words.slice(-3), ["Compare", "Reject", "Accept"], `${width}px`);
      assert.equal(s.rows, 1, `${width}px: one row ${J(s)}`);
      assert.ok(s.h <= 46 && s.beside && s.sum >= 60, `${width}px: its words beside them ${J(s)}`);
      assert.ok(s.face >= 14 && s.face <= 18, `${width}px: Accept's face on the gutter ${J(s)}`);
    }

    // A card with no crop: its whole name, its ending too, where the row has the room.
    await t.size(390, 844, true);
    await t.go({ kind: "thread", id: w.thread });
    for (const key of ["other", "rtf"]) {
      const name = `.dlc[data-deliverable="${w.files[key].deliverable}"] .dlc-name`;
      await t.has(name);
      assert.equal(await app.run(`(() => { const n = document.querySelector(${J(name)}); return n.scrollWidth <= n.clientWidth; })()`), true, `${w.files[key].name} is whole`);
    }
    // One too long for the row gives way beside a provider's product, which stays whole, and Open keeps its place.
    const crowded = await app.run(`(() => {
      const c = document.querySelector('.dlc[data-deliverable="${w.files.other.deliverable}"]');
      const n = c.querySelector(".dlc-name");
      const p = Object.assign(document.createElement("span"), { className: "dlc-prov dlv-prov-badge", textContent: "Google Sheets" });
      n.textContent = "A very long name for a budget that no phone could hold.xlsx";
      n.after(p);
      const out = { cut: n.scrollWidth > n.clientWidth, product: p.scrollWidth <= p.clientWidth, inside: c.querySelector(".dlc-act").getBoundingClientRect().right <= c.getBoundingClientRect().right };
      p.remove();
      return out;
    })()`);
    assert.deepEqual(crowded, { cut: true, product: true, inside: true });
  } finally {
    await app.close();
  }
});

test("Notes put away from whole: the passage picked under it is in view, and one the reader left stays left", { skip, timeout: 600_000 }, async ({ signal }) => {
  const t = await world("stable", signal);
  const { app, w } = t;
  try {
    const long = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Long.md", mime: "text/markdown", bytes: Buffer.from(TEXT()) });
    textNote(t, long, rows(app.hub, "deliverable").find((d) => d.id === long).head_revision, "Paragraph 30 says what the week holds", "And here?");
    await sleep(400);
    const NOTES = `${MAIN} .dlv-notes`;
    const MD = `${MAIN} .dla-md`;
    const click = (sel) => app.run(`(document.querySelector(${J(sel)}).click(), true)`);
    /** The page as the reader has it: how far down it is, its box's height, and whether the picked passage is in what shows. */
    const page = () => app.run(`(() => {
      const v = document.querySelector(${J(MD)}), b = v.getBoundingClientRect(), n = document.querySelector(${J(NOTES)});
      const r = [...CSS.highlights.get("dlv-note-on") ?? []][0]?.getBoundingClientRect();
      const foot = n ? Math.min(b.bottom, n.getBoundingClientRect().top) : b.bottom;
      return { top: Math.round(v.scrollTop), box: Math.round(b.height), picked: !!r, inView: !!r && r.top >= b.top && r.bottom <= foot };
    })()`);
    /** Notes at `to` ("half", "full", or null: put away), at rest there, and the page done with whatever that asked of it. */
    const at = async (to) => {
      await app.until(`(() => { const n = document.querySelector(${J(NOTES)}); return ${to ? `n?.dataset.detent === ${J(to)} && !n.hasAttribute("data-rising") && !n.hasAttribute("data-settled") && n.getAnimations().every((a) => a.playState !== "running")` : "!n"}; })()`, 5_000);
      await settled();
    };
    /** The page has stood still for 400ms: a glide is over, and one about to start would have. */
    const settled = () => app.run(`new Promise((done) => { const v = document.querySelector(${J(MD)}); let y = v.scrollTop, since = performance.now(); const look = () => { const now = performance.now(); if (v.scrollTop !== y) (y = v.scrollTop, since = now); if (now - since > 400) done(true); else requestAnimationFrame(look); }; look(); })`);
    const open = async () => (await click(`${MAIN} .dlv-notes-btn`), await at("half"));
    const whole = async () => (await click(`${NOTES} .dlv-sheet-handle`), await at("full"));
    const pick = async () => {
      await click(`${NOTES} .dlv-note .dlv-note-head`);
      await app.until(`(CSS.highlights.get("dlv-note-on")?.size ?? 0) === 1`, 5_000);
      await settled();
    };
    const toTop = async () => (await app.run(`(document.querySelector(${J(MD)}).scrollTop = 0, true)`), await settled());
    /** A finger down the sheet by its grab. */
    const pull = async () => {
      const g = await t.box(`${NOTES} .dlv-sheet-handle`);
      const [x, y] = [g.x + g.w / 2, g.y + 10];
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
      for (let i = 1; i <= 12; i++) {
        await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: Math.round(y + (240 * i) / 12), id: 1 }] });
        await sleep(16);
      }
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    };
    const byHide = async () => (await click(`${NOTES} .dlv-notes-hide`), await at(null));
    // From whole a pull goes to half, never away: the next one puts it away.
    const byPull = async () => (await pull(), await at("half"), await pull(), await at(null));

    for (const [what, width, height, finger, away] of [
      ["a phone, its ×", 390, 844, true, byHide],
      ["a phone, pulled down", 390, 844, true, byPull],
      ["a narrow window, its ×", 700, 900, false, byHide],
    ]) {
      await t.go({ kind: "needs" });
      await t.touch(finger);
      await t.size(width, height, finger);
      await app.until(`matchMedia("(pointer: coarse)").matches === ${finger}`, 5_000);
      /** The file opened afresh, no note picked yet and Notes away. */
      const fresh = async () => {
        await t.go({ kind: "needs" });
        await sleep(400);
        await t.go({ kind: "deliverable", id: long });
        await t.has(`${MAIN} .dla-mk`);
        await sleep(600);
        if (await t.there(NOTES)) await byHide();
        await toTop();
      };

      // Picked with Notes whole over the page, then Notes put away: the passage is there.
      await fresh();
      await open();
      await whole();
      const under = (await page()).box;
      await pick();
      await away();
      let p = await page();
      assert.ok(p.picked && p.inView && p.top > 0, `${what}: picked under a whole sheet, it is in view once that is away: ${J(p)}`);
      assert.equal(p.box, under, `${what}: with the page's own box no other size`);
      // The reader goes back up, and the window is made 70px shorter: left there.
      await toTop();
      await t.size(width, height - 70, finger);
      await app.until(`document.querySelector(${J(MD)}).getBoundingClientRect().height < ${under} - 60`, 5_000);
      await settled();
      p = await page();
      assert.deepEqual([p.picked, p.top], [true, 0], `${what}: a shorter window never takes the reader back: ${J(p)}`);
      await t.size(width, height, finger);

      // Picked at half, whole, put away; the reader goes up and opens Notes again: left there.
      await fresh();
      await open();
      await pick();
      p = await page();
      assert.ok(p.inView && p.top > 0, `${what}: picked at half, it is in view: ${J(p)}`);
      await whole();
      await away();
      p = await page();
      assert.ok(p.inView && p.top > 0, `${what}: and still is with Notes away: ${J(p)}`);
      await toTop();
      await open();
      p = await page();
      assert.deepEqual([p.picked, p.top], [true, 0], `${what}: Notes opened again never takes the reader back: ${J(p)}`);
    }
  } finally {
    await app.close();
  }
});

test("the stepper: a file two threads share keeps the reader's list, the keyboard keeps its button, and it never leaves the bar", { skip, timeout: 600_000 }, async ({ signal }) => {
  const t = await world("stable", signal);
  const { app, w } = t;
  try {
    const newThread = (title) => {
      cmd(app.hub, "thread.create", { ...(w.project ? { project: w.project } : { project: null }), title, harness: "claude-code" });
      return rows(app.hub, "thread").find((x) => x.title === title).id;
    };
    const md = (thread, name) => {
      const id = registerKept(app.hub, { project: w.project, thread, name, mime: "text/markdown", bytes: Buffer.from(`# ${name}\n`) });
      return id;
    };
    const count = `(document.querySelector(".dlv-sibs-n")?.textContent ?? null)`;
    const on = (id, n) => app.until(`location.hash.includes(${J(id)}) && !!document.querySelector(${J(`${MAIN} .dla-md-body`)}) && ${count} === ${J(n)}`, 20_000);
    const focus = `document.activeElement?.getAttribute("aria-label")`;

    // B makes one of its own, then the shared one; A makes two before it, revises it, and makes one after.
    const [a, b] = [newThread("Stepper A"), newThread("Stepper B")];
    const onlyB = md(b, "Only B.md");
    const a1 = md(a, "First of A.md");
    const a2 = md(a, "Second of A.md");
    const shared = md(b, "Shared.md");
    const bytes = Buffer.from("# Shared\n\nRevised by A.\n");
    cmd(app.hub, "deliverable.commit_revision", { deliverable: shared, content_ref: { kind: "attachment", attachment: uploadKept(app.hub, "Shared.md", "text/markdown", bytes) }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Revised", expect_head: rows(app.hub, "deliverable").find((d) => d.id === shared).head_revision }, a);
    const a3 = md(a, "Last of A.md");
    await sleep(500);

    // Reached from A's own first file, opened from no thread at all.
    await t.go({ kind: "deliverables" });
    await sleep(400);
    await t.go({ kind: "deliverable", id: a1 });
    await on(a1, "1 / 4");
    // Every frame of the walk: whether the way on is drawn.
    await app.run(`(window.__focus = [], ["focusin", "focusout"].forEach((k) => document.addEventListener(k, (e) => window.__focus.push(k + " " + (e.target.getAttribute?.("aria-label") ?? e.target.tagName) + (e.target.closest?.(".dlv-state-shell") ? " (opening)" : "")), true)), true)`);
    await app.run(`(window.__gaps = 0, window.__frames = 0, window.__xs = [], window.__watch = () => { window.__frames++; const s = document.querySelector(".dlv-sibs"); if (!s || s.getClientRects().length === 0) window.__gaps++; else window.__xs.push(s.getBoundingClientRect().left); window.__raf = requestAnimationFrame(window.__watch); }, window.__watch(), true)`);
    await app.run(`(document.querySelector('.dlv-sibs [aria-label="Next file"]').focus(), true)`);
    await t.key("Enter");
    await on(a2, "2 / 4");
    await app.until(`${focus} === "Next file"`, 5_000);
    await sleep(800);
    /** Each place the two buttons have stood in since last asked, in order. */
    const stood = () => app.run(`(() => { const xs = window.__xs.splice(0).map(Math.round); return xs.filter((x, i) => i === 0 || Math.abs(x - xs[i - 1]) > 1); })()`);
    assert.equal((await stood()).length, 1, "from one file to another with the same bar: never moved");
    await t.key("Enter");
    await on(shared, "3 / 4");
    await app.until(`${focus} === "Next file"`, 5_000);
    await sleep(800);
    // Two revisions: this one's bar has Compare too, at its end. The group at the start never moves for it.
    assert.ok((await t.box(`${MAIN} .dlv-compare-btn`)).w > 0);
    assert.equal((await stood()).length, 1, "another bar's tools move nothing at its start");
    assert.equal(await app.run(count), "3 / 4", "a file B made: still A's list once it is read");
    await t.key("Enter");
    await on(a3, "4 / 4");
    await app.until(`${focus} === "Previous file"`, 5_000).catch(async (e) => assert.fail(`${e.message}: ${await app.run(`document.activeElement?.outerHTML.slice(0, 300)`)}; ${J(await app.run("window.__focus"))}`));
    await t.key("Enter");
    await on(shared, "3 / 4");
    await app.until(`${focus} === "Previous file"`, 5_000);
    await t.key("Enter");
    await on(a2, "2 / 4");
    const watched = await app.run(`(cancelAnimationFrame(window.__raf), { gaps: window.__gaps, frames: window.__frames })`);
    assert.ok(watched.frames > 20, J(watched));
    assert.ok(watched.gaps <= 1, `drawn from one file to the next: ${J(watched)}`);

    // Opened from A's thread: A's list. From B's: B's. From neither: its maker's. From a thread it is no part of: its maker's.
    for (const [from, n, what] of [[{ kind: "thread", id: a }, "3 / 4", "from A"], [{ kind: "thread", id: b }, "2 / 2", "from B"], [{ kind: "deliverables" }, "2 / 2", "from no thread"], [{ kind: "thread", id: w.thread }, "2 / 2", "from a thread it is no part of"]]) {
      await t.go(from);
      await sleep(500);
      await t.go({ kind: "deliverable", id: shared });
      await on(shared, n).catch(async () => assert.fail(`${what}: ${await app.run(count)}, not ${n}`));
    }
    assert.ok(onlyB);

    // Stepped to one that does not open (its machine is away): the same bar says its name once, with Close, the way on and
    // the sidebar's toggle.
    const away = newThread("Stepper away");
    const near = md(away, "Near.md");
    cmd(app.hub, "deliverable.register", { ...(w.project ? { project: w.project } : {}), thread: away, name: "Far.docx", media_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", source: { kind: "node", node: rows(app.hub, "node").find((n) => /home server/i.test(String(n.name ?? ""))).id, path: "/home/user/Far.docx" } });
    await sleep(500);
    await t.go({ kind: "deliverable", id: near });
    await on(near, "1 / 2");
    await app.run(`(document.querySelector('.dlv-sibs [aria-label="Next file"]').focus(), true)`);
    await t.key("Enter");
    await app.until(`!!document.querySelector(".dlv-page [data-reader-trouble]")`, 60_000);
    assert.deepEqual(await app.run(`({ said: (document.querySelector(".dlv-page").innerText.match(/Far\\.docx/g) ?? []).length, toggles: document.querySelectorAll(".dlv-page .dlv-sb-toggle").length, edge: document.documentElement.getAttribute("data-u-dlv-edge"), backs: document.querySelectorAll(".dlv-page :is(.dlv-bar .dlv-close,.rt-back)").length, count: ${count} })`), { said: 1, toggles: 1, edge: "toggle", backs: 1, count: "2 / 2" });
    await app.until(`${focus} === "Previous file"`, 5_000);
    await t.key("Enter");
    await on(near, "1 / 2");
    await t.go({ kind: "deliverable", id: shared });
    await on(shared, "2 / 2");

    // Where the bar is narrow the steps stay in it, and the keyboard on them.
    await t.size(700, 900);
    await sleep(400);
    await app.run(`(document.querySelector('.dlv-sibs [aria-label="Previous file"]').focus(), true)`);
    await t.key("Enter");
    await app.until(`location.hash.includes(${J(onlyB)}) && !!document.querySelector(${J(`${MAIN} .dla-md-body`)})`, 20_000);
    await app.until(`${focus} === "Next file"`, 5_000);
    await t.size(1440, 900);

    // Over fifty files: the newest fifty are walked, and no place among them is said.
    const c = newThread("Stepper C");
    const many = Array.from({ length: 53 }, (_, i) => md(c, `Part ${String(i + 1).padStart(2, "0")}.md`));
    await sleep(500);
    await t.go({ kind: "thread", id: c });
    await sleep(400);
    await t.go({ kind: "deliverable", id: many[3] });
    const steps = `[...document.querySelectorAll(".dlv-sibs button")].map((b) => b.disabled)`;
    // Open, not only its steps drawn: the bar that stands in while it opens has them too, and goes with a focus put there.
    await app.until(`location.hash.includes(${J(many[3])}) && !!document.querySelector(${J(`${MAIN} .dla-md-body`)}) && ${J(J([true, false]))} === JSON.stringify(${steps})`, 20_000);
    assert.equal(await app.run(count), null, "the first of the fifty: nothing before it, and no number");
    await app.run(`(document.querySelector('.dlv-sibs [aria-label="Next file"]').focus(), true)`);
    await t.key("Enter");
    await app.until(`location.hash.includes(${J(many[4])}) && !!document.querySelector(${J(`${MAIN} .dla-md-body`)}) && ${J(J([false, false]))} === JSON.stringify(${steps})`, 20_000);
    await app.until(`${focus} === "Next file"`, 5_000);
    assert.equal(await app.run(count), null);
    // One older than the fifty has no list to stand in.
    await t.go({ kind: "thread", id: c });
    await sleep(400);
    await t.go({ kind: "deliverable", id: many[0] });
    await t.has(`${MAIN} .dla-md-body`);
    await sleep(1_500);
    assert.equal(await t.there(".dlv-sibs"), false);
  } finally {
    await app.close();
  }
});

test("a file opened plainly: a step focused while it opens keeps the focus in its own bar, and the next key is that step's", { skip, timeout: 300_000 }, async ({ signal }) => {
  const t = await world("stable", signal);
  const { app, w } = t;
  try {
    cmd(app.hub, "thread.create", { ...(w.project ? { project: w.project } : { project: null }), title: "Opened plainly", harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((x) => x.title === "Opened plainly").id;
    const [first, second, third] = ["First.md", "Second.md", "Third.md"].map((name) => registerKept(app.hub, { project: w.project, thread, name, mime: "text/markdown", bytes: Buffer.from(`# ${name}\n`) }));
    await sleep(500);
    const open = (id, n) => app.until(`location.hash.includes(${J(id)}) && !!document.querySelector(${J(`${MAIN} .dla-md-body`)}) && document.querySelector(".dlv-sibs-n")?.textContent === ${J(n)}`, 20_000);
    const focus = `(document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.tagName)`;
    for (const [way, to, n] of [["Next file", third, "3 / 3"], ["Previous file", first, "1 / 3"]]) {
      // From its thread, whose files are read once their cards are drawn: the bar standing in has the steps as it is drawn.
      await t.go({ kind: "thread", id: thread });
      await app.until(`!!document.querySelector(".dlc[data-deliverable]") && !document.querySelector(${J(`.dlv-state-shell, ${MAIN}`)})`, 20_000);
      // That bar goes in a moment: its step takes the focus as soon as it is drawn, however fast the file opens.
      await app.run(`(() => {
        window.__took = false;
        const look = new MutationObserver(() => {
          const step = document.querySelector('.dlv-state-shell [aria-label=${J(way)}]:not(:disabled)');
          step?.focus();
          if (step && document.activeElement === step) (window.__took = true), look.disconnect();
        });
        look.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled"] });
        return true;
      })()`);
      await t.go({ kind: "deliverable", id: second });
      await open(second, "2 / 3");
      assert.equal(await app.run("window.__took"), true, `${way}: focused in the bar standing in`);
      assert.equal(await t.there(".dlv-state-shell"), false, "which is gone");
      await app.until(`${focus} === ${J(way)}`, 5_000).catch(async () => assert.fail(`${way}: the focus is on ${await app.run(focus)}`));
      await t.key("Enter");
      await open(to, n);
    }
  } finally {
    await app.close();
  }
});
