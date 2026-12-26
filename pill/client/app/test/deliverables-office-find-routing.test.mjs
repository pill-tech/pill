// Find in file on an Office file opens the editor's own Find and replace, never the surface's field beside it
// (`itm_01MAARQ9FG6FQDGVHZQ69C9XSP`): measured in Chrome on the demo hub with the File Format Showcase seeded.
//
//   - A document (`.docx`), Expanded on a desktop: the bar's Find opens the document's Find bar (`.dlv-docfind`), says it
//     is pressed, takes the keys into its field, and a second press puts it away; Escape gives the keys back to the bar's
//     Find, never the page's body. More › Find in file and Cmd/Ctrl+F with the focus nowhere open the same bar. In
//     Compare (no More there) Cmd/Ctrl+F opens the surface's own field, as before.
//   - A workbook (`.xlsx`): More › Find in file and Cmd/Ctrl+F open its Find and replace panel (`.dlv-ss-find`), the
//     toolbar's own field giving way; Escape puts it away.
//   - A deck (`.pptx`): More › Find in file and Cmd/Ctrl+F open the deck's Find bar (`.dlv-sp-find`).
//   - A tablet upright (834×1194) and a phone (390×844), under a finger: More › Find in file on the document and the
//     workbook opens their own bars, never the surface's row (`.dlv-find-row`).
//   - Markdown keeps the surface's field: the bar's Find and More › Find in file open `.dlv-find`.
//
//   - Find opened while an Office file is still opening is the surface's; the editor's arrival puts it away. Expanded,
//     Compare and Expanded again on one page: each has its own Find, never the other's.
//   - The bar's Find puts away a Find that Ctrl+F or More opened. Escape on a match leaves its words selected and the
//     keys in the file, and with no Find button drawn the keys go to the document itself, never the page's body.
//   - A press on a document's margin, or the ground beside its paper, lets go of the words selected: Ctrl+K is the app's
//     Search and Ctrl+\ the sidebar's, and Ctrl+B changes nothing. On a match Escape left selected, Ctrl+B still acts.
//   - A picture deleted with its Delete button, or taken by a Redo, with the focus left on the document as Safari leaves
//     it: Ctrl+Z brings it back.
//   - Compare's Slides and Sheets leave Ctrl+H and Ctrl+Shift+H alone: neither is taken with nothing done.
//   - 667×375: Ctrl+H with nothing typed unfolds the Replace, the keys in Find; Ctrl+F leaves it folded.
//
// In none of them do two Find bars stand at once. Skipped where there is no built hub or no Chrome.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "needs target/release/pill-hub and CHROME";

const MAIN = "section.dlv:not([data-placement=inline])";
/** Each editor's Find, the part that holds its field (a phone's Replace row carries the editor's class too). */
const DOCFIND = ".dlv-docfind:not(.dlv-doclink):not(.dlv-mfind-foot)";
const SSFIND = ".dlv-ss-find:not(.dlv-mfind-foot)";
const SPFIND = ".dlv-sp-find:not(.dlv-mfind-foot)";
/** What each file is drawn with once it can be found in. */
const READY = { docx: ".dlv-office-docwrap .dlv-docs-head", xlsx: ".dlv-grid td", pptx: ".dlv-office-deck .dlv-od-slide", md: ".dla-md-body", pictured: ".dlv-office-docwrap .dlv-doc-picframe[role=button]" };
const DEVICES = {
  desktop: { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  tablet: { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  phone: { name: "phone", width: 390, height: 844, touch: true, mobile: true },
};

/** Every Find bar shown now, the bar's Find's pressed state and where the keys are. */
const STATE = `(() => {
  const shown = (sel) => [...document.querySelectorAll(sel)].filter((e) => e.getClientRects().length > 0).length;
  const s = document.querySelector(${J(MAIN)});
  const a = document.activeElement;
  return {
    placement: s?.dataset.placement ?? null,
    generic: shown(${J(`${MAIN} .dlv-find`)}),
    row: shown(${J(`${MAIN} .dlv-find-row`)}),
    doc: shown(${J(DOCFIND)}),
    sheet: shown(${J(SSFIND)}),
    sheetBar: shown(".dlv-sheet-find"),
    deck: shown(${J(SPFIND)}),
    btn: shown(${J(`${MAIN} .dlv-find-btn`)}),
    pressed: s?.querySelector(".dlv-find-btn")?.getAttribute("aria-pressed") ?? null,
    focus: !a || a === document.body ? "body" : a.closest(".dlv-docfind") ? (a.matches(".dlv-docfind-input") ? "docfind-input" : "docfind") : a.closest(".dlv-ss-find") ? (a.matches(".dlv-ss-find-q") ? "ss-find-q" : "ss-find") : a.closest(".dlv-sp-find") ? (a.matches(".dlv-sp-find-input") ? "sp-find-input" : "sp-find") : a.matches(".dlv-find-input") ? "find-input" : a.matches(".dlv-find-btn") ? "find-btn" : a.closest(${J(MAIN)}) ? "surface" : "elsewhere",
  };
})()`;

/** The app on the demo hub, the showcase seeded, sized as `d` and under its pointer. */
async function start(t, d) {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: !d.touch, signal: t.signal });
  const w = await seedShowcase(app.hub, { log: () => {} });
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.mobile });
  await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Page.reload", {});
  await sleep(600);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);

  const state = () => app.run(STATE);
  const mouse = (type, x, y) => app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: type === "mouseMoved" ? 0 : 1 });
  const key = (k, code, vk, modifiers = 0) => app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  const escape = () => key("Escape", "Escape", 27);
  /** Cmd/Ctrl+F with the focus nowhere and nothing selected: the surface's own key (Linux: Ctrl). */
  const findKey = async () => {
    await app.run(`(document.activeElement?.blur?.(), getSelection()?.removeAllRanges(), true)`);
    await sleep(100);
    await key("f", "KeyF", 70, 2);
  };
  const middle = (find) => app.run(`(() => { const e = ${find}; if (!e) return null; e.scrollIntoView({ inline: "nearest", block: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) } : null; })()`);
  /** A press on what `find` gives: a mouse's click (which focuses a button, as Chrome does), or a finger's tap. */
  const press = async (find) => {
    const at = await middle(find);
    assert.ok(at, `${find} is drawn`);
    if (d.touch) {
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y, id: 1 }] });
      await sleep(50);
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else {
      await mouse("mouseMoved", at.x, at.y);
      await mouse("mousePressed", at.x, at.y);
      await mouse("mouseReleased", at.x, at.y);
    }
  };
  const menuOpen = `[...document.querySelectorAll("[role=menu]")].some((m) => m.getClientRects().length > 0)`;
  const item = (words) => `[...document.querySelectorAll("[role=menu] [role^=menuitem]")].find((x) => x.getClientRects().length > 0 && x.textContent.trim() === ${J(words)})`;
  /** More › Find in file, pressed as the device presses: a tap that is not taken fails, never clicked instead. */
  const moreFind = async () => {
    const more = `document.querySelector(${J(`${MAIN} [aria-label="More"]`)})`;
    await press(more);
    await app.until(menuOpen, 5_000);
    await app.until(`!!(${item("Find in file")})`, 5_000);
    await sleep(300);
    await press(item("Find in file"));
    await app.until(`!(${menuOpen})`, 5_000);
    await sleep(400);
  };
  /** The file's page asked for, from wherever the app is: the same page, moved, when it is the file in view. */
  const go = (kind, view) => app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files[kind].deliverable)}${view ? `, view: ${J(view)}` : ""} } }), true)`);
  const leave = async () => {
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!document.querySelector(${J(MAIN)})`, 15_000).catch(() => {});
    await sleep(650);
  };
  const open = async (kind, view) => {
    await leave();
    await go(kind, view);
    await app.until(`!!document.querySelector(${J(`${MAIN} :is(${READY[kind]})`)})`, 45_000);
    if (view) await app.until(`document.querySelector(${J(MAIN)})?.dataset.placement === ${J(view)}`, 15_000);
    await app.run(`document.fonts.ready.then(() => true)`);
    await sleep(1200);
  };
  return { app, w, state, key, escape, findKey, press, moreFind, go, leave, open, until: app.until, item, menuOpen };
}

/** Only `which` is open, never the surface's field beside it (or only the field, for `generic`). */
function only(s, which, at) {
  const bars = { generic: s.generic, doc: s.doc, sheet: s.sheet, deck: s.deck };
  for (const [k, n] of Object.entries(bars)) assert.equal(n, k === which ? 1 : 0, `${at}: ${k} is ${k === which ? "open" : "not open"} (${J(s)})`);
}
const closed = (s, at) => assert.deepEqual([s.generic, s.doc, s.sheet, s.deck], [0, 0, 0, 0], `${at}: every Find is put away (${J(s)})`);

test("in Chrome, a desktop: Find in file opens each Office editor's own Find, Markdown and Compare keep the surface's", { skip, timeout: 420_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.desktop);
  const { state, escape, findKey, press, moreFind, open, until } = t;
  const BTN = `document.querySelector(${J(`${MAIN} .dlv-find-btn`)})`;
  try {
    // The document, Expanded: the bar's Find.
    await open("docx");
    let s = await state();
    assert.equal(s.placement, "fullpage", J(s));
    assert.equal(s.btn, 1, `the bar's Find stands in Expanded (${J(s)})`);
    assert.equal(s.pressed, "false", J(s));
    await press(BTN);
    await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(300);
    s = await state();
    only(s, "doc", "docx · the bar's Find");
    assert.equal(s.pressed, "true", `the bar's Find says it is pressed (${J(s)})`);
    assert.equal(s.focus, "docfind-input", `the keys are in the document's Find field (${J(s)})`);
    // A second press puts it away.
    await press(BTN);
    await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    closed(s, "docx · the bar's Find pressed again");
    assert.equal(s.pressed, "false", J(s));
    // Escape gives the keys back to the bar's Find.
    await press(BTN);
    await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(300);
    await escape();
    await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    closed(s, "docx · Escape");
    assert.equal(s.focus, "find-btn", `Escape: the keys back on the bar's Find, never the body (${J(s)})`);
    assert.equal(s.pressed, "false", J(s));
    // More › Find in file.
    await moreFind();
    await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "doc", "docx · More › Find in file");
    assert.equal(s.focus, "docfind-input", J(s));
    assert.equal(s.pressed, "true", J(s));
    await escape();
    await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
    assert.notEqual((await state()).focus, "body", "Escape after More: never the body");
    // Cmd/Ctrl+F with the focus nowhere.
    await findKey();
    await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "doc", "docx · Ctrl+F");
    assert.equal(s.focus, "docfind-input", J(s));
    await escape();
    await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);

    // The workbook: More, then Cmd/Ctrl+F.
    await open("xlsx");
    s = await state();
    assert.equal(s.btn, 0, `a workbook keeps its find in its own row: no bar Find (${J(s)})`);
    await moreFind();
    await until(`!!document.querySelector(${J(SSFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "sheet", "xlsx · More › Find in file");
    assert.equal(s.focus, "ss-find-q", `the keys are in the panel's Find field (${J(s)})`);
    assert.equal(s.sheetBar, 0, `the toolbar's own field gives way (${J(s)})`);
    await escape();
    await until(`!document.querySelector(${J(SSFIND)})`, 5_000);
    await findKey();
    await until(`!!document.querySelector(${J(SSFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "sheet", "xlsx · Ctrl+F");
    assert.equal(s.focus, "ss-find-q", J(s));
    await escape();
    await until(`!document.querySelector(${J(SSFIND)})`, 5_000);
    closed(await state(), "xlsx · Escape");

    // The deck: More, then Cmd/Ctrl+F.
    await open("pptx");
    await moreFind();
    await until(`!!document.querySelector(${J(SPFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "deck", "pptx · More › Find in file");
    assert.equal(s.focus, "sp-find-input", `the keys are in the deck's Find field (${J(s)})`);
    await escape();
    await until(`!document.querySelector(${J(SPFIND)})`, 5_000);
    await findKey();
    await until(`!!document.querySelector(${J(SPFIND)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "deck", "pptx · Ctrl+F");
    assert.equal(s.focus, "sp-find-input", J(s));
    await escape();
    await until(`!document.querySelector(${J(SPFIND)})`, 5_000);

    // Markdown keeps the surface's field.
    await open("md");
    s = await state();
    assert.equal(s.btn, 1, `Markdown's bar Find (${J(s)})`);
    await press(BTN);
    await until(`!!document.querySelector(${J(`${MAIN} .dlv-find`)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "generic", "md · the bar's Find");
    assert.equal(s.pressed, "true", J(s));
    assert.equal(s.focus, "find-input", J(s));
    await escape();
    await until(`!document.querySelector(${J(`${MAIN} .dlv-find`)})`, 5_000);
    await moreFind();
    await until(`!!document.querySelector(${J(`${MAIN} .dlv-find`)})`, 5_000);
    only(await state(), "generic", "md · More › Find in file");
    await escape();
    await until(`!document.querySelector(${J(`${MAIN} .dlv-find`)})`, 5_000);

    // The document in Compare (its bar has no More): Cmd/Ctrl+F opens the surface's own field, as before.
    await open("docx", "compare");
    await findKey();
    await until(`!!document.querySelector(${J(`${MAIN} .dlv-find`)})`, 5_000);
    await sleep(200);
    s = await state();
    only(s, "generic", "docx · Compare · Ctrl+F");
    assert.equal(s.focus, "find-input", J(s));
    await escape();
    await until(`!document.querySelector(${J(`${MAIN} .dlv-find`)})`, 5_000);
  } finally {
    await t.app.close();
  }
});

for (const d of [DEVICES.tablet]) {
  test(`in Chrome, a ${d.name} (${d.width}×${d.height}) under a finger: More › Find in file opens the document's and the workbook's own Find, never the surface's row`, { skip, timeout: 300_000 }, async (ctx) => {
    const t = await start(ctx, d);
    const { state, escape, moreFind, open, until } = t;
    try {
      await t.app.until(`matchMedia("(pointer: coarse)").matches`, 5_000);
      await open("docx");
      let s = await state();
      if (d.mobile) assert.equal(s.placement, "mobile", J(s));
      await moreFind();
      await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
      await sleep(300);
      s = await state();
      only(s, "doc", `${d.name} · docx · More › Find in file`);
      assert.equal(s.row, 0, `no surface Find row (${J(s)})`);
      assert.equal(s.focus, "docfind-input", J(s));
      await escape();
      await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);

      await open("xlsx");
      await moreFind();
      await until(`!!document.querySelector(${J(SSFIND)})`, 5_000);
      await sleep(300);
      s = await state();
      only(s, "sheet", `${d.name} · xlsx · More › Find in file`);
      assert.equal(s.row, 0, `no surface Find row (${J(s)})`);
      assert.equal(s.focus, "ss-find-q", J(s));
      await escape();
      await until(`!document.querySelector(${J(SSFIND)})`, 5_000);
      closed(await state(), `${d.name} · xlsx · Escape`);
    } finally {
      await t.app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
      await t.app.close();
    }
  });
}

/** A phone held upright, as a phone's Docs draws it: the top bar is the Find, the bottom bar the Replace row. */
const PHONE = `(() => {
  const s = document.querySelector(${J(MAIN)});
  const shown = (e) => !!e && e.getClientRects().length > 0;
  const top = s?.querySelector(".dlv-bar>.dlv-bar-find .dlv-mfind-top");
  const input = top?.querySelector(".dlv-mfind-input");
  const n = top?.querySelector(".dlv-mfind-n");
  const foot = s?.querySelector(".dlv-bottom-find .dlv-mfind-foot");
  const tools = s?.querySelector(".dlv-bottom:not(.dlv-bottom-find)");
  const opts = top?.querySelector(".dlv-mfind-opts");
  return {
    top: shown(top),
    slots: [...(s?.querySelectorAll(".dlv-bar>.dlv-bar-slot") ?? [])].filter(shown).length,
    input: input ? Math.round(input.closest(".dlv-mfind-field").getBoundingClientRect().width) : 0,
    inputFont: input ? getComputedStyle(input).fontSize : null,
    count: shown(n) ? n.textContent.trim() : null,
    countInField: !!n && !!input && n.parentElement === input.parentElement,
    foot: shown(foot),
    footActs: foot ? [...foot.querySelectorAll("button")].map((b) => b.getAttribute("aria-label") || b.textContent.trim()) : [],
    tools: shown(tools),
    toolsFilled: !!tools && tools.childElementCount > 0,
    formula: shown(s?.querySelector(".dlv-formula")),
    optsActive: opts?.getAttribute("data-active") ?? null,
    // No focus ring anywhere in the Find (design/no-focus-outline.css): the caret says where the keys are.
    rings: [input?.closest(".dlv-mfind-field"), input, foot?.querySelector(".dlv-mfind-by")].filter(Boolean).map((e) => getComputedStyle(e).outlineStyle + " " + getComputedStyle(e).outlineWidth),
    taps: top ? [...top.querySelectorAll("button")].map((b) => { const r = b.getBoundingClientRect(); return Math.min(Math.round(r.width), Math.round(r.height)); }) : [],
    overflowX: document.documentElement.scrollWidth > innerWidth + 1 || (s ? s.scrollWidth > s.clientWidth + 1 : false),
  };
})()`;

test("in Chrome, a phone held upright (390×844) under a finger: Find takes the top bar and Replace the bottom bar, on a document, a workbook and a deck", { skip, timeout: 420_000 }, async (ctx) => {
  const d = DEVICES.phone;
  const t = await start(ctx, d);
  const { app, state, escape, press, moreFind, open, until, item, menuOpen } = t;
  const FILES = [
    { kind: "docx", bar: DOCFIND, focus: "docfind-input", query: "region", which: "doc", options: ["Match case"] },
    { kind: "xlsx", bar: SSFIND, focus: "ss-find-q", query: "Gulf", which: "sheet", options: ["Match case", "Entire cell", "Formulas", "This sheet", "All sheets"], enter: true },
    { kind: "pptx", bar: SPFIND, focus: "sp-find-input", query: "launch", which: "deck", options: ["Match case"] },
  ];
  try {
    await until(`matchMedia("(pointer: coarse)").matches`, 5_000);
    for (const f of FILES) {
      const at = (what) => `phone · ${f.kind}: ${what}`;
      await open(f.kind);
      const before = await app.run(PHONE);
      assert.equal(before.top, false, at(`no Find before it is asked for (${J(before)})`));
      assert.ok(before.slots >= 2, at(`the bar's own slots (${J(before)})`));
      await moreFind();
      await until(`!!document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-top`)})`, 5_000);
      await sleep(400);
      let p = await app.run(PHONE);
      let s = await state();
      only(s, f.which, at("More › Find in file"));
      assert.equal(s.row, 0, at(`no surface Find row (${J(s)})`));
      assert.equal(s.focus, f.focus, at(`the keys in the Find field (${J(s)})`));
      assert.equal(p.top, true, at(`Find takes the top bar (${J(p)})`));
      assert.equal(p.slots, 0, at(`the bar's own slots give way (${J(p)})`));
      assert.ok(p.input >= 170, at(`a generous field (${J(p)})`));
      assert.equal(p.inputFont, "13px", at(`the interface's own type (${J(p)})`));
      assert.equal(p.count, null, at(`no count before anything is typed (${J(p)})`));
      assert.ok(p.taps.every((x) => x >= 44), at(`every press is 44px (${J(p.taps)})`));
      assert.equal(p.overflowX, false, at(`nothing past the screen's edge (${J(p)})`));
      assert.ok(p.rings.length === 3 && p.rings.every((r) => r.startsWith("none") || r.endsWith(" 0px")), at(`no focus ring on the field (the keys in it) or Replace (${J(p.rings)})`));
      if (f.kind === "xlsx") assert.equal(p.formula, false, at(`the formula bar gives way (${J(p)})`));
      assert.equal(p.foot, true, at(`the Replace row in the bottom bar (the showcase's files may be edited) (${J(p)})`));
      assert.equal(p.tools, false, at(`the Replace row stands in place of the tools (${J(p)})`));
      assert.deepEqual(p.footActs, ["Replace", "Replace all"], at(`Replace and All (${J(p)})`));
      console.log(`# ${at("open")} ${J(p)}`);

      // A search: its count inside the field, after the words.
      await app.send("Input.insertText", { text: f.query });
      if (f.enter) await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 }));
      await until(`/\\d/.test(document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-n`)})?.textContent ?? "")`, 15_000);
      p = await app.run(PHONE);
      assert.equal(p.countInField, true, at(`the count inside the field (${J(p)})`));
      assert.match(p.count, /^\d+ \/ \d+\+?$/, at(`a count (${J(p)})`));
      const key = (k, code, vk, modifiers = 0) => app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
      if (f.kind === "docx") {
        // The editor's own Find keys in the phone's field (Review 2 P2-2): Ctrl+G steps, Ctrl+H takes the keys to Replace.
        const was = p.count;
        await key("g", "KeyG", 71, 2);
        await until(`(document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-n`)})?.textContent.trim() ?? "") !== ${J(was)}`, 5_000);
        assert.match((await app.run(PHONE)).count, /^2 \/ \d+$/, at("Ctrl+G: the next match"));
        await key("h", "KeyH", 72, 2);
        await until(`document.activeElement?.matches?.(".dlv-mfind-by") === true`, 5_000);
        assert.equal((await app.run(PHONE)).top, true, at("Ctrl+H: Find stays, the keys in Replace with"));
        await app.run(`(document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-input`)})?.focus(), true)`);
      }

      // ⋯ opened and put away with Escape (no option picked): only the menu goes, Find stays (Review 2 P2-1).
      {
        const opts = `document.querySelector(${J(`${MAIN} .dlv-mfind-opts`)})`;
        await press(opts);
        await until(menuOpen, 5_000).catch(() => app.run(`(${opts}.click(), true)`));
        await until(menuOpen, 5_000);
        await sleep(300);
        await escape();
        await until(`!(${menuOpen})`, 5_000);
        await sleep(300);
        assert.equal((await app.run(PHONE)).top, true, at("Escape on ⋯: the menu goes, Find stays"));
        only(await state(), f.which, at("Escape on ⋯"));
      }

      // ⋯: the Find options; Match case on puts a dot on it, off takes it away.
      const opts = `document.querySelector(${J(`${MAIN} .dlv-mfind-opts`)})`;
      await press(opts);
      await until(menuOpen, 5_000).catch(() => app.run(`(${opts}.click(), true)`));
      await until(menuOpen, 5_000);
      await sleep(300);
      const words = await app.run(`[...document.querySelectorAll("[role=menu] [role^=menuitem]")].filter((x) => x.getClientRects().length > 0).map((x) => x.textContent.trim())`);
      assert.deepEqual(words, f.options, at(`the options (${J(words)})`));
      await press(item("Match case"));
      await until(`${opts}?.getAttribute("data-active") === "true"`, 5_000).catch(async () => {
        await app.run(`((${item("Match case")})?.click(), true)`);
        await until(`${opts}?.getAttribute("data-active") === "true"`, 5_000);
      });
      if (!(await app.run(menuOpen))) {
        await press(opts);
        await until(menuOpen, 5_000);
      }
      await app.run(`((${item("Match case")})?.click(), true)`);
      await until(`!${opts}?.hasAttribute("data-active")`, 5_000);
      for (let i = 0; i < 3 && (await app.run(menuOpen)); i++) {
        await escape();
        await sleep(300);
      }
      assert.equal((await app.run(PHONE)).top, true, at("the options menu put away, Find stays"));

      // Escape in the field: Find goes, and the bar's slots, the formula bar and the tools come back.
      await app.run(`(document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-input`)})?.focus(), true)`);
      await escape();
      await until(`!document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-top`)})`, 5_000);
      await sleep(300);
      const after = await app.run(PHONE);
      const afterState = await state();
      closed(afterState, at("Escape"));
      assert.notEqual(afterState.focus, "body", at(`Escape: the keys go back into the file or its bars, never the body (${J(afterState)})`));
      assert.equal(after.slots, before.slots, at(`the bar's slots come back (${J(after)})`));
      assert.equal(after.tools, before.tools, at(`the tools come back (${J(after)})`));
      assert.equal(after.formula, before.formula, at(`the formula bar comes back (${J(after)})`));
      assert.equal(after.foot, false, at(`no Replace row (${J(after)})`));

      // ✕ closes it too.
      await moreFind();
      await until(`!!document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-top`)})`, 5_000);
      await sleep(300);
      await press(`document.querySelector(${J(`${MAIN} .dlv-mfind-top [aria-label="Close find"]`)})`);
      await until(`!document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-top`)})`, 5_000);
      await sleep(300);
      const closedAgain = await app.run(PHONE);
      const xState = await state();
      assert.notEqual(xState.focus, "body", at(`✕: the keys never left on the body (${J(xState)})`));
      assert.equal(closedAgain.slots, before.slots, at(`✕: the bar's slots come back (${J(closedAgain)})`));
      console.log(`# ${at("closed")} ${J(closedAgain)}`);
    }
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});

test("in Chrome, a phone on its side (844×390): the Find takes the one bar, its Replace in it, no second bar", { skip, timeout: 300_000 }, async (ctx) => {
  const t = await start(ctx, { name: "phone-side", width: 844, height: 390, touch: true, mobile: true });
  const { app, state, escape, moreFind, open, until } = t;
  try {
    await open("docx");
    await moreFind();
    await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(300);
    const p = await app.run(PHONE);
    const s = await state();
    only(s, "doc", "phone on its side · docx");
    assert.equal(s.focus, "docfind-input", J(s));
    assert.equal(p.top, true, `Find takes the top bar (${J(p)})`);
    assert.equal(p.slots, 0, `the bar's own slots give way (${J(p)})`);
    assert.equal(p.foot, false, `no Replace row at the foot (${J(p)})`);
    assert.equal(p.overflowX, false, J(p));
    assert.equal(await app.run(`document.querySelector(${J(`${MAIN} .dlv-bar-find .dlv-mfind-by`)})?.getClientRects().length > 0`), true, "Replace with, in the bar");
    await escape();
    await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(300);
    assert.ok((await app.run(PHONE)).slots >= 2, "the bar's slots come back");
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});

/** The three Office files: each one's Find, its field, words it holds, and what in its editor takes the keys. */
const OFFICE = [
  { kind: "docx", which: "doc", bar: DOCFIND, focus: "docfind-input", query: "region", body: ".dlv-office-docwrap" },
  { kind: "xlsx", which: "sheet", bar: SSFIND, focus: "ss-find-q", query: "Gulf", body: ".dlv-grid td[tabindex='0']" },
  { kind: "pptx", which: "deck", bar: SPFIND, focus: "sp-find-input", query: "launch", body: ".dlv-office-deck" },
];
const GENERIC = `${MAIN} .dlv-find`;
const H = ["h", "KeyH", 72];

test("in Chrome, a desktop: Find opened while an Office file is still opening gives way to the editor's own", { skip, timeout: 300_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.desktop);
  const { app, state, escape, findKey, go, leave, until } = t;
  try {
    for (const f of OFFICE) {
      const at = (what) => `${f.kind} · still opening: ${what}`;
      await leave();
      // The editors' engine and the file's bytes held at the network, so the surface stands with no editor in it.
      await app.send("Network.setCacheDisabled", { cacheDisabled: true });
      await app.send("Fetch.enable", { patterns: [{ urlPattern: "*/files/*", requestStage: "Request" }] });
      try {
        await go(f.kind);
        await until(`document.querySelector(${J(MAIN)})?.dataset.placement === "fullpage"`, 15_000);
        await sleep(800);
        assert.equal(await app.run(`!!document.querySelector(${J(`${MAIN} :is(${READY[f.kind]})`)})`), false, at("no editor yet"));
        await findKey();
        await until(`!!document.querySelector(${J(GENERIC)})`, 5_000);
        await sleep(200);
        const s = await state();
        only(s, "generic", at("Ctrl+F"));
        assert.equal(s.focus, "find-input", at(J(s)));
      } finally {
        await app.send("Fetch.disable");
      }
      await until(`!!document.querySelector(${J(`${MAIN} :is(${READY[f.kind]})`)})`, 45_000);
      await until(`!document.querySelector(${J(GENERIC)})`, 5_000);
      await sleep(400);
      let s = await state();
      closed(s, at("the editor in, the surface's field away"));
      assert.notEqual(s.focus, "body", at(`the keys kept (${J(s)})`));
      await findKey();
      await until(`!!document.querySelector(${J(f.bar)})`, 5_000);
      await sleep(200);
      s = await state();
      only(s, f.which, at("Ctrl+F once it is open"));
      assert.equal(s.focus, f.focus, at(J(s)));
      await escape();
      await until(`!document.querySelector(${J(f.bar)})`, 5_000);
    }
  } finally {
    await app.close();
  }
});

test("in Chrome, a desktop: Expanded, Compare and Expanded again on one page, each with its own Find; Compare's Slides and Sheets leave Ctrl+H alone", { skip, timeout: 420_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.desktop);
  const { app, state, key, escape, findKey, go, open, until } = t;
  const placed = (p) => until(`document.querySelector(${J(MAIN)})?.dataset.placement === ${J(p)}`, 15_000);
  const drawn = (kind) => until(`!!document.querySelector(${J(`${MAIN} :is(${READY[kind]})`)})`, 45_000);
  try {
    for (const f of OFFICE) {
      const at = (what) => `${f.kind} · ${what}`;
      const ownFind = async (when) => {
        await findKey();
        await until(`!!document.querySelector(${J(f.bar)})`, 5_000);
        await sleep(200);
        const s = await state();
        only(s, f.which, at(when));
        assert.equal(s.focus, f.focus, at(`${when} (${J(s)})`));
      };
      await open(f.kind);
      await app.run(`(document.querySelector(${J(MAIN)}).__same = true)`);
      await ownFind("Expanded · Ctrl+F");

      // To Compare with the editor's Find still open: it is not drawn there, and Ctrl+F is the surface's.
      await go(f.kind, "compare");
      await placed("compare");
      await drawn(f.kind);
      await sleep(800);
      assert.equal(await app.run(`document.querySelector(${J(MAIN)}).__same === true`), true, at("the same surface, moved"));
      closed(await state(), at("Compare: the editor's Find is not drawn"));
      await findKey();
      await until(`!!document.querySelector(${J(GENERIC)})`, 5_000);
      await sleep(200);
      let s = await state();
      only(s, "generic", at("Compare · Ctrl+F"));
      assert.equal(s.focus, "find-input", at(J(s)));

      // Back in Expanded with the surface's field still open: the editor registers again and the field gives way.
      await go(f.kind);
      await placed("fullpage");
      await drawn(f.kind);
      await until(`!document.querySelector(${J(GENERIC)})`, 5_000);
      await sleep(400);
      s = await state();
      assert.equal(s.generic, 0, at(`Expanded again: the surface's field is away (${J(s)})`));
      assert.ok(s.doc + s.sheet + s.deck <= 1, at(`never two bars (${J(s)})`));
      await ownFind("Expanded again · Ctrl+F");
      await escape();
      await until(`!document.querySelector(${J(f.bar)})`, 5_000);
      closed(await state(), at("Expanded again · Escape"));

      if (f.kind === "docx") continue;
      // Compare's side draws no Find and replace: its keys go on past the editor, prevented by nothing in it.
      await go(f.kind, "compare");
      await placed("compare");
      await drawn(f.kind);
      await sleep(800);
      await app.run(`(window.__h = [], window.__heard ??= (addEventListener("keydown", (e) => { if (e.code === "KeyH") window.__h.push(e.defaultPrevented); }), true))`);
      for (const [name, modifiers] of [["Ctrl+H", 2], ["Ctrl+Shift+H", 10]]) {
        const on = await app.run(`(() => { window.__h.length = 0; const e = [...document.querySelectorAll(${J(`${MAIN} ${f.body}`)})].find((x) => x.getClientRects().length > 0); e?.focus({ preventScroll: true }); return !!e && document.activeElement === e; })()`);
        assert.equal(on, true, at(`Compare: the keys in the ${f.which}`));
        await key(...H, modifiers);
        await sleep(300);
        assert.deepEqual(await app.run(`window.__h`), [false], at(`Compare · ${name}: heard past the editor, not prevented`));
        closed(await state(), at(`Compare · ${name}: nothing opened`));
      }
    }
  } finally {
    await app.close();
  }
});

test("in Chrome, a desktop's document: the bar's Find puts away any Find, and Escape on a match never leaves the keys on the body", { skip, timeout: 300_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.desktop);
  const { app, state, escape, findKey, press, moreFind, open, until } = t;
  const BTN = `document.querySelector(${J(`${MAIN} .dlv-find-btn`)})`;
  const COUNTED = `/^\\d+ \\/ \\d+/.test(document.querySelector(${J(`${DOCFIND} .dlv-docfind-count`)})?.textContent.trim() ?? "")`;
  const shut = () => until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
  try {
    await open("docx");
    for (const [how, ask] of [["Ctrl+F", findKey], ["More › Find in file", moreFind]]) {
      await ask();
      await until(`!!document.querySelector(${J(DOCFIND)})`, 5_000);
      await sleep(300);
      let s = await state();
      only(s, "doc", how);
      assert.equal(s.pressed, "true", `${how}: the bar's Find says it is open (${J(s)})`);
      await press(BTN);
      await shut();
      await sleep(300);
      s = await state();
      closed(s, `${how}, then the bar's Find`);
      assert.equal(s.pressed, "false", J(s));
      assert.notEqual(s.focus, "body", `${how}, then the bar's Find: never the body (${J(s)})`);
    }

    // On a match: its words stay selected, and the keys are in the editor, whose own keys act on them.
    // Then a press on the page first: the page itself is not what opened Find, so the match is left selected all the same.
    for (const [how, ask] of [
      ["More", moreFind],
      ["the page focused, Ctrl+F", async () => {
        await app.run(`(getSelection()?.removeAllRanges(), document.querySelector(${J(`${MAIN} .dlv-office-docwrap`)}).focus({ preventScroll: true }), true)`);
        await t.key("f", "KeyF", 70, 2);
      }],
    ]) {
      await ask();
      await until(`document.activeElement?.matches?.(".dlv-docfind-input") === true`, 5_000);
      await app.run(`(document.activeElement.select(), true)`);
      await app.send("Input.insertText", { text: "region" });
      await until(COUNTED, 15_000);
      await escape();
      await shut();
      await sleep(300);
      const s = await state();
      closed(s, `${how} · Escape on a match`);
      assert.equal(s.focus, "surface", `${how} · Escape on a match: the keys in the file (${J(s)})`);
      assert.equal((await app.run(`getSelection().toString()`)).toLowerCase(), "region", `${how} · Escape on a match: its words left selected`);
      assert.equal(await app.run(`document.activeElement.matches(".dlv-office-docwrap")`), true, `${how} · Escape on a match: the editor has the keys`);
    }

    // No match, and no Find button drawn anywhere to go back to: the document itself.
    await moreFind();
    await until(`document.activeElement?.matches?.(".dlv-docfind-input") === true`, 5_000);
    await app.run(`(document.activeElement.select(), true)`);
    await app.send("Input.insertText", { text: "zzqx" });
    await sleep(300);
    await app.run(NO_FIND_BUTTONS);
    await escape();
    await shut();
    await sleep(300);
    assert.equal(await app.run(`document.activeElement.matches(".dlv-office-docwrap")`), true, `no Find button drawn: the document has the keys (${J(await state())})`);
  } finally {
    await app.close();
  }
});

/**
 * In the page: neither the bar's Find nor the strip's drawn, as where a surface offers neither. The document no scroller
 * either: Chrome lets one take the focus with no `tabindex`, which other browsers do not, so it would hide a missing one.
 */
const NO_FIND_BUTTONS = `(document.head.append(Object.assign(document.createElement("style"), { textContent: ".dlv-find-btn,.dlv-strip-find{display:none !important}.dlv-office-docwrap{overflow:visible !important}" })), true)`;

test("in Chrome, a phone's document (390×844) under a finger: Escape on a match after More › Find in file keeps the keys off the body, Find button or none", { skip, timeout: 240_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.phone);
  const { app, state, escape, moreFind, open, until } = t;
  try {
    await open("docx");
    for (const bare of [false, true]) {
      const at = bare ? "no Find button drawn" : "as it is";
      await moreFind();
      await until(`document.activeElement?.matches?.(".dlv-docfind-input") === true`, 5_000);
      await app.run(`(document.activeElement.select(), true)`);
      await app.send("Input.insertText", { text: "region" });
      await until(`/^\\d+ \\/ \\d+/.test(document.querySelector(${J(`${MAIN} .dlv-mfind-n`)})?.textContent.trim() ?? "")`, 15_000);
      if (bare) await app.run(NO_FIND_BUTTONS);
      await escape();
      await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
      await sleep(300);
      const s = await state();
      closed(s, at);
      assert.equal(s.focus, "surface", `${at}: never the body (${J(s)})`);
      if (bare) assert.equal(await app.run(`document.activeElement.matches(".dlv-office-docwrap")`), true, `${at}: the document itself`);
    }
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});

test("in Chrome, a short, wide phone (667×375): Ctrl+H with nothing typed unfolds the Replace, the keys in Find; Ctrl+F leaves it folded", { skip, timeout: 300_000 }, async (ctx) => {
  const t = await start(ctx, { name: "phone-low", width: 667, height: 375, touch: true, mobile: true });
  const { app, state, key, escape, findKey, press, open, until } = t;
  const TOP = `${MAIN} .dlv-bar-find .dlv-mfind-top`;
  const read = () => app.run(`(() => { const e = document.querySelector(${J(TOP)}); const by = e?.querySelector(".dlv-mfind-by"); return { replace: e?.dataset.replace ?? null, by: by ? Math.round(by.getBoundingClientRect().width) : 0, acts: [...(e?.querySelectorAll(".dlv-mfind-act") ?? [])].filter((b) => b.getClientRects().length > 0).length, query: e?.querySelector(".dlv-mfind-input")?.value ?? null }; })()`);
  try {
    for (const f of OFFICE) {
      const at = (what) => `667×375 · ${f.kind} · ${what}`;
      const is = async (replace, what) => {
        await until(`document.querySelector(${J(TOP)})?.dataset.replace === ${J(replace)}`, 5_000).catch(() => {});
        await sleep(300);
        const [m, s] = [await read(), await state()];
        assert.equal(m.replace, replace, at(`${what} (${J(m)})`));
        assert.equal(m.query, "", at(`${what}: nothing typed`));
        if (replace === "open") assert.ok(m.by >= 60 && m.acts === 2, at(`${what}: Replace with, Replace and All are drawn (${J(m)})`));
        else assert.equal(m.acts, 0, at(`${what}: Replace and All put away (${J(m)})`));
        only(s, f.which, at(what));
        assert.equal(s.focus, f.focus, at(`${what}: the keys in Find (${J(s)})`));
      };
      const shut = async () => {
        await escape();
        await until(`!document.querySelector(${J(TOP)})`, 5_000);
        await sleep(300);
      };
      await open(f.kind);
      await findKey();
      await is("folded", "Ctrl+F");
      await shut();
      assert.equal(await app.run(`(() => { const e = document.querySelector(${J(`${MAIN} ${f.body}`)}); e?.focus({ preventScroll: true }); return !!e && document.activeElement === e; })()`), true, at("the keys in the editor"));
      await key(...H, 2);
      await is("open", "Ctrl+H");
      // The chevron still folds it, and a second Ctrl+H unfolds it again.
      await press(`document.querySelector(${J(`${TOP} .dlv-mfind-more`)})`);
      await until(`document.querySelector(${J(TOP)})?.dataset.replace === "folded"`, 5_000);
      await app.run(`(document.querySelector(${J(`${TOP} .dlv-mfind-input`)}).focus(), true)`);
      await key(...H, 2);
      await is("open", "Ctrl+H again, folded by hand");
      await shut();
      // Asked for alone afterwards, it is folded: the last Ctrl+H is not remembered.
      await findKey();
      await is("folded", "Ctrl+F after Ctrl+H");
      await shut();
    }
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});

test("in Chrome, a desktop's document: a press on the margin or beside the paper lets go of the words selected, and the app has its shortcuts back", { skip, timeout: 300_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.desktop);
  const { app, key, escape, moreFind, open, until } = t;
  const WRAP = `${MAIN} .dlv-office-docwrap`;
  const PAPER = `${WRAP} .dlv-office-doc`;
  const LINK = ".dlv-doclink-input";
  const mouse = (type, x, y, buttons) => app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 });
  const click = async (p) => {
    await mouse("mouseMoved", p.x, p.y, 0);
    await mouse("mousePressed", p.x, p.y, 1);
    await mouse("mouseReleased", p.x, p.y, 0);
    await sleep(300);
  };
  /** The words drawn bold, run by run. */
  const bold = () => app.run(`(() => { const out = []; for (const e of document.querySelectorAll(${J(`${PAPER} [data-block] [data-text]`)})) { const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); for (let n; (n = w.nextNode()); ) if (n.data.trim() && +getComputedStyle(n.parentElement).fontWeight >= 600) out.push(n.data); } return out; })()`);
  const now = () => app.run(`(() => { const a = document.activeElement; return { wrap: !!a?.matches(".dlv-office-docwrap"), label: a?.getAttribute("aria-label") ?? null, words: getSelection().toString(), link: !!document.querySelector(${J(LINK)}), folded: !!document.querySelector(".app.sb-off") }; })()`);
  /** The start of the first line that holds bold words, dragged over with the mouse: some bold, so losing it shows. */
  const select = async () => {
    const at = await app.run(`(() => { const e = [...document.querySelectorAll(${J(`${PAPER} [data-block] [data-text]`)})].find((x) => { if (x.textContent.length < 40 || x.closest("table")) return false; const w = document.createTreeWalker(x, NodeFilter.SHOW_TEXT); const kinds = new Set(); for (let n; (n = w.nextNode()); ) if (n.data.trim()) kinds.add(+getComputedStyle(n.parentElement).fontWeight >= 600); return kinds.size === 2; }); if (!e) return null; e.scrollIntoView({ block: "center" }); const r = document.createRange(); r.selectNodeContents(e); const b = r.getClientRects()[0]; return { x: b.left + 1, y: b.top + b.height / 2 }; })()`);
    assert.ok(at, "a line with some bold words");
    await mouse("mouseMoved", at.x, at.y, 0);
    await mouse("mousePressed", at.x, at.y, 1);
    for (let i = 1; i <= 6; i++) await mouse("mouseMoved", at.x + i * 25, at.y, 1);
    await mouse("mouseReleased", at.x + 150, at.y, 0);
    await sleep(300);
    assert.ok((await now()).words.length > 5, `words selected by the drag (${J(await now())})`);
  };
  /** Where a press lands on the paper with no words under it, or on the ground beside the paper. */
  const PLACES = {
    "the paper's margin": `(() => { const p = document.querySelector(${J(PAPER)}), b = p.getBoundingClientRect(); for (let y = 200; y < innerHeight - 80; y += 10) for (let x = b.left + 12; x < b.left + 90; x += 10) if (document.elementFromPoint(x, y) === p) return { x, y }; return null; })()`,
    "the ground beside the paper": `(() => { const w = document.querySelector(${J(WRAP)}), p = document.querySelector(${J(PAPER)}), b = p.getBoundingClientRect(), o = w.getBoundingClientRect(); for (let y = 200; y < innerHeight - 80; y += 10) for (let x = b.right + 8; x < o.right - 20; x += 10) { const e = document.elementFromPoint(x, y); if (e && w.contains(e) && !p.contains(e) && e.matches(".dlv-docs-sheet, .dlv-office-docbody, .dlv-office-docwrap")) return { x, y }; } return null; })()`,
  };
  try {
    await open("docx");
    const asDrawn = await bold();
    assert.ok(asDrawn.length > 0, "bold words to lose");
    for (const [place, find] of Object.entries(PLACES)) {
      /** Words selected, then let go of with a press on `place`: the editor has the focus, nothing is selected. */
      const letGo = async (then) => {
        await select();
        const p = await app.run(find);
        assert.ok(p, `${place} is in view`);
        await click(p);
        const s = await now();
        assert.equal(s.words, "", `${place}, before ${then}: nothing selected (${J(s)})`);
        assert.equal(s.wrap, true, `${place}, before ${then}: the editor has the keys (${J(s)})`);
        return s;
      };
      await letGo("Ctrl+K");
      await key("k", "KeyK", 75, 2);
      await until(`document.activeElement?.getAttribute("aria-label") === "Search"`, 5_000).catch(() => {});
      let s = await now();
      assert.equal(s.link, false, `${place} · Ctrl+K: no Link (${J(s)})`);
      assert.equal(s.label, "Search", `${place} · Ctrl+K: the app's Search (${J(s)})`);
      await escape();
      await until(`document.activeElement?.getAttribute("aria-label") !== "Search"`, 5_000);
      await sleep(300);

      const { folded } = await letGo("Ctrl+B");
      await key("b", "KeyB", 66, 2);
      await sleep(900);
      assert.deepEqual(await bold(), asDrawn, `${place} · Ctrl+B: nothing turns bold`);

      await letGo("Ctrl+\\");
      await key("\\", "Backslash", 220, 2);
      await until(`!!document.querySelector(".app.sb-off") !== ${folded}`, 5_000).catch(() => {});
      await sleep(900);
      s = await now();
      assert.equal(s.folded, !folded, `${place} · Ctrl+\\: the sidebar's (${J(s)})`);
      assert.deepEqual(await bold(), asDrawn, `${place} · Ctrl+\\: no formatting lost`);
      await key("\\", "Backslash", 220, 2);
      await until(`!!document.querySelector(".app.sb-off") === ${folded}`, 5_000);
      await sleep(600);
    }

    // Words really selected are still the editor's, though it is the editor itself that has the focus: a match Escape left.
    await moreFind();
    await until(`document.activeElement?.matches?.(".dlv-docfind-input") === true`, 5_000);
    await app.send("Input.insertText", { text: "region" });
    await until(`/^\\d+ \\/ \\d+/.test(document.querySelector(${J(`${DOCFIND} .dlv-docfind-count`)})?.textContent.trim() ?? "")`, 15_000);
    await escape();
    await until(`!document.querySelector(${J(DOCFIND)})`, 5_000);
    await sleep(300);
    const s = await now();
    assert.ok(s.wrap && s.words.toLowerCase() === "region", `the match selected, the editor with the keys (${J(s)})`);
    const count = (list) => list.filter((x) => /region/i.test(x)).length;
    const had = count(await bold());
    await key("b", "KeyB", 66, 2);
    let after = had;
    for (let i = 0; i < 25 && after === had; i++) {
      await sleep(200);
      after = count(await bold());
    }
    assert.notEqual(after, had, "Ctrl+B acts on the match Escape left selected");

    // Compare draws no word count: Ctrl+Shift+C from the margin goes on past the editor.
    await open("docx", "compare");
    await app.run(`(window.__c = [], document.addEventListener("keydown", (e) => { if (e.code === "KeyC") window.__c.push(e.defaultPrevented); }), true)`);
    const p = await app.run(PLACES["the paper's margin"]);
    assert.ok(p, "Compare: the paper's margin is in view");
    await click(p);
    assert.equal((await now()).wrap, true, "Compare: the editor has the keys");
    await key("C", "KeyC", 67, 10);
    await sleep(300);
    assert.deepEqual(await app.run(`window.__c`), [false], "Compare · Ctrl+Shift+C: heard past the editor, not prevented");
  } finally {
    await app.close();
  }
});

test("in Chrome, a desktop's document: a picture gone with the focus left on the document, as Safari leaves a pressed button's, comes back with Ctrl+Z", { skip, timeout: 240_000 }, async (ctx) => {
  const t = await start(ctx, DEVICES.desktop);
  const { app, w, key, press, open, until } = t;
  const { registerKept } = await import("./deliverables-seed.mjs");
  const { docxOf, drawing, para, section, words } = await import("./docx-fixture.mjs");
  const PIC = `${MAIN} .dlv-office-doc .dlv-doc-picframe`;
  const DEL = `${MAIN} .dlv-office-doc .dlv-doc-picdel`;
  const there = `!!document.querySelector(${J(PIC)})`;
  const focused = () => app.run(`(() => { const a = document.activeElement; return !a || a === document.body ? "body" : a.matches(".dlv-office-docwrap") ? "the editor itself" : a.matches(".dlv-office-doc") ? "the paper" : a.className || a.tagName; })()`);
  /** The picture picked with a click, then the focus put where Safari leaves it as a button in the editor is pressed. */
  const pick = async () => {
    await press(`document.querySelector(${J(PIC)})`);
    await until(`!!document.querySelector(${J(DEL)})`, 5_000);
    await sleep(300);
    await app.run(`(document.querySelector(${J(`${MAIN} .dlv-office-docwrap`)}).focus({ preventScroll: true }), true)`);
    assert.equal(await focused(), "the editor itself", "the focus where Safari leaves it");
  };
  const gone = async (how) => {
    await until(`!(${there})`, 15_000);
    await sleep(900);
    assert.equal(await app.run(there), false, `${how}: the picture is gone`);
  };
  const undone = async (how) => {
    const at = await focused();
    await key("z", "KeyZ", 90, 2);
    await until(there, 10_000).catch(() => {});
    assert.equal(await app.run(there), true, `${how}, then Ctrl+Z: the picture is back (the focus was on ${at})`);
    await sleep(900);
  };
  try {
    const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
    const bytes = Buffer.from(docxOf(para(words("The quarter in one chart.")) + para(drawing(1, "rId1", 3_810_000, 1_905_000)) + para(words("The Levant held its line.")) + section(12240, 15840), png));
    w.files.pictured = { deliverable: registerKept(app.hub, { project: w.project, thread: w.thread, name: "Chart letter.docx", mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document", bytes }) };
    await open("pictured");

    // `click()` moves no focus, as Safari's press on a button does not: it stays on the editor.
    await pick();
    await app.run(`(document.querySelector(${J(DEL)}).click(), true)`);
    await gone("Delete");
    await undone("Delete");

    // The picked picture taken by a Redo, drawn away under the same focus.
    await pick();
    const redo = `[...document.querySelectorAll('button[aria-label="Redo"]')].find((b) => b.getClientRects().length > 0 && !b.disabled)`;
    await until(`!!(${redo})`, 5_000);
    await app.run(`((${redo}).click(), true)`);
    await gone("Redo");
    await undone("Redo");
  } finally {
    await app.close();
  }
});
