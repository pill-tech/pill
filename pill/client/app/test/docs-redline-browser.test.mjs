// A Word file's tracked changes and margin comments reviewed in the running app (its shell, its routes, a real hub told
// to offer `docx_track_changes_ui`), in Chrome, on a contract in redline (`docs-redline-fixture.mjs`):
//
//   - Expanded on a desktop: the review opens beside the page by itself; the marks stand on the paper and are never its
//     text; All, Simple and Clean; a card and its mark find each other; accept, reject, one author's, all of them, each
//     undone by one Undo; Track, words typed and put right; a comment written, answered, resolved, deleted; Pages; and
//     the file the hub then keeps, read back by the engine.
//   - Beside a thread, on a tablet and on a phone under a finger: nothing opens by itself, the page keeps its width
//     under the drawer or the sheet, every target is a finger's 44px, nothing runs past the screen's side.
//   - A table's cell that holds a symbol, of one line or two, typed over and put right after a pause: kept, and the
//     symbol with it. The same of the words of a cell's link, which stay its own.
//   - Words the engine refuses are back in their box whatever is pressed next, and go with it where the changes round them
//     are accepted: never written over what has come to stand in its place.
//   - Compare and a hub that does not offer it: marks alone, and nothing at all.
//
//   CHROME=… node --test test/docs-redline-browser.test.mjs
//   PILL_REDLINE_SHOTS=<folder> …     keeps a picture of every surface, Dark and Light
//
// Skipped where there is no built hub or no browser, as the other suites measured in a page are.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { docxOf, link, para, section, symbol, words as said } from "./docx-fixture.mjs";
import { AT, DOCX, MAYA, PLAIN, legalRedline } from "./docs-redline-fixture.mjs";

const J = JSON.stringify;
const HERE = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(HERE, "../src/deliverables/office");
const ready = existsSync(resolve(HERE, "../../../target/release/pill-hub")) && !!process.env.CHROME;
const skip = !ready && "needs target/release/pill-hub and CHROME";
const SHOTS = process.env.PILL_REDLINE_SHOTS ? resolve(process.env.PILL_REDLINE_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const MAIN = "section.dlv:not([data-placement=inline])";
const FEATURE = "docx_track_changes_ui";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const DESKTOP = { width: 1440, height: 900, touch: false, mobile: false };
const TABLET = { width: 834, height: 1194, touch: true, mobile: false };
const PHONE = { width: 390, height: 844, touch: true, mobile: true };

/** The app on a hub told `features` (null: as it is), and what the parts below drive it with. */
async function start(t, device, features) {
  const { openApp } = await import("./browser.mjs");
  const { cmd, hubRead, registerKept, rows, uploadKept } = await import("./deliverables-seed.mjs");
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), PILL_HUB_FEATURES: features ?? `-${FEATURE}` });
  const app = await openApp({ width: device.width, height: device.height, hover: !device.touch, quiet: true, signal: t.signal }).finally(() => {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  });
  const project = rows(app.hub, "project")[0]?.id ?? null;
  const title = `Contract review ${Date.now().toString(36)}`;
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((x) => x.title === title)?.id;
  const run = (e) => app.run(e);
  const until = (e, ms = 15_000) => app.until(e, ms);
  const frames = () => run("document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))");
  const setDevice = async (d) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  };
  await setDevice(device);
  const key = async (k, code, vk, modifiers = 0) => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers });
  };
  /** Presses the first shown element of `sel` (whose words include `words`), with a mouse or a finger, where it is drawn. */
  const press = async (sel, words = "") => {
    const at = await run(`(() => {
      const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length > 0 && x.textContent.includes(${J(words)}));
      if (!e) return null;
      e.scrollIntoView({ block: e.closest(".dlv-office-doc") ? "center" : "nearest", inline: "nearest" });
      const r = e.getClientRects()[0];
      return { x: r.left + Math.min(r.width / 2, 60), y: r.top + r.height / 2, off: e.disabled === true };
    })()`);
    assert.ok(at && !at.off, `${sel} ${words} is on screen and on (${J(at)})`);
    if (device.touch) {
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    await frames();
  };
  const shot = async (name) => {
    if (!SHOTS) return;
    await frames();
    await sleep(500);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
  };
  const theme = async (mode) => {
    await run(`(localStorage.setItem("pill.theme", ${J(mode)}), window.__leaving = true, true)`);
    await app.send("Page.reload", {});
    await until("typeof __pill !== 'undefined' && !window.__leaving && !!document.querySelector('.col, .main') && !!__pill.the()?.status?.features", 30_000);
  };
  /** More › Dim paper. */
  const dim = async () => {
    await press(`${MAIN} [aria-label="More"]`);
    await until(`[...document.querySelectorAll("[role=menuitemcheckbox]")].some((e) => e.textContent.includes("Dim paper"))`);
    await sleep(300);
    await press("[role=menuitemcheckbox]", "Dim paper");
    await until(`document.querySelector(${J(`${MAIN} .dlv-office-doc`)}).dataset.paper === "dim"`);
    await key("Escape", "Escape", 27);
    await until(`!document.querySelector("[role=menuitemcheckbox]")`).catch(() => {});
    await frames();
  };
  const file = (name, bytes = legalRedline()) => registerKept(app.hub, { project, thread, name, mime: DOCX, bytes });
  const go = (screen) => run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
  const drawn = `document.querySelectorAll(${J(`${MAIN} .dlv-office-doc [data-block]`)}).length > 10`;
  const open = async (id) => {
    await run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await until(`!document.querySelector(${J(MAIN)})`).catch(() => {});
    await sleep(400);
    await go({ kind: "deliverable", id });
    await until(drawn, 45_000);
    await frames();
    await sleep(300);
  };
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  /** The document in the file the hub keeps now, read by the engine, once `ok` of it holds. */
  const kept = async (id, ok, ms = 20_000) => {
    let doc = null;
    const headOf = () => hubRead(app.hub, "deliverables.get", { deliverable: id })?.head?.content_ref?.attachment;
    for (const end = Date.now() + ms; Date.now() < end; await sleep(300)) {
      const attachment = headOf();
      let b64 = null;
      try {
        b64 = attachment && hubRead(app.hub, "attachment.file", { attachment })?.bytes_b64;
      } catch (e) {
        // The next save takes the last one's place, and its file, between the two reads. Still the head, it is lost.
        if (!/no file is kept under that id/.test(String(e.stdout)) || headOf() === attachment) throw new Error(`the head's own file cannot be read: ${String(e.stdout).slice(0, 300)}`);
        console.log("# a save landed between two reads");
      }
      if (!b64) continue;
      doc = glue.inspect_document(new Uint8Array(Buffer.from(b64, "base64"))).document;
      if (ok(doc)) return doc;
    }
    assert.fail(`the file kept never held it: ${J(doc?.tracked_changes)?.slice(0, 1500)} ${J(doc?.comments)?.slice(0, 1500)}`);
  };
  const propose = (id, bytes) => {
    const att = uploadKept(app.hub, "Agreement.docx", DOCX, bytes);
    const head = hubRead(app.hub, "deliverables.get", { deliverable: id })?.head?.id;
    cmd(app.hub, "deliverable.commit_revision", { deliverable: id, content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Second cut", ...(head ? { expect_head: head } : {}) }, thread);
  };
  return { app, run, until, frames, key, press, shot, theme, dim, file, go, open, kept, propose, thread, setDevice, type: (text) => app.send("Input.insertText", { text }) };
}

/** What the page shows of the review. */
const SEEN = `(() => {
  const dlv = document.querySelector(${J(MAIN)});
  const all = (s) => [...dlv.querySelectorAll(s)].filter((e) => e.getClientRects().length > 0);
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height }; };
  const strip = document.querySelector(".dlv [data-strip]");
  return {
    rail: box(all(".dlv-redline")[0]), page: box(all(".dlv-office-doc")[0]), wrap: box(all(".dlv-office-docwrap")[0]),
    ins: all(".dlv-rl-ins").length, del: all(".dlv-rl-del").length, com: all(".dlv-rl-com").length, bars: all(".dlv-rl-changebar").length,
    cards: all(".dlv-rl-card").length, tab: dlv.querySelector(".dlv-rl-tabs [aria-checked=true]")?.textContent ?? null,
    sum: [...dlv.querySelectorAll(".dlv-rl-sum > span")].map((e) => e.textContent), chips: all(".dlv-rl-chip").map((e) => e.textContent),
    open: document.querySelector(".dlv-rl-open")?.getAttribute("aria-label") ?? null, inBar: !!document.querySelector(".dlv-rl-bar .dlv-rl-open"), inStrip: !!document.querySelector("[data-strip] .dlv-rl-open"), track: document.querySelector(".dlv-rl-track")?.getAttribute("aria-pressed") ?? null,
    text: [...dlv.querySelectorAll(".dlv-office-doc [data-block]")].map((e) => e.querySelector("[data-text]")?.textContent ?? e.querySelector("textarea")?.value ?? ""),
    notice: dlv.querySelector(".dlv-notice")?.textContent ?? null,
    overflow: document.documentElement.scrollWidth - innerWidth, railOverflow: Math.max(0, ...all(".dlv-rl-scroll").map((e) => e.scrollWidth - e.clientWidth)),
    strip: strip ? { over: strip.scrollWidth - strip.clientWidth, left: strip.scrollLeft } : null, coarse: matchMedia("(pointer: coarse)").matches,
  };
})()`;
/** Every target a finger meets in the review and its tools that is under 44px either way (its own hit area included). */
const SMALL = `[...document.querySelectorAll(".dlv-redline :is(button, textarea, [role=radio]), .dlv-rl-tools button")].filter((e) => e.getClientRects().length > 0).map((e) => { const r = e.getBoundingClientRect(); return [e.className, e.textContent.slice(0, 20), Math.round(r.width), Math.round(r.height)]; }).filter(([c, , w, h]) => (w < 43.5 || h < 43.5) && !/dlv-rl-grab/.test(c))`;
/** Under a finger, a filled control of the review whose face is more than 36px tall: a target drawn as a blob. */
const BLOBS = `[...document.querySelectorAll(".dlv-redline :is(.dlv-tool, [role=radio]), .dlv-redline .seg")].filter((e) => e.getClientRects().length > 0).flatMap((e) => [[e, null], [e, "::before"]].map(([x, part]) => {
  const s = getComputedStyle(x, part);
  if ((part && s.content === "none") || /^(?:transparent|rgba\\(.*, 0\\))$/.test(s.backgroundColor)) return null;
  const h = part ? parseFloat(s.height) : s.backgroundClip === "padding-box" ? x.clientHeight : x.offsetHeight;
  return h > 36.5 ? [x.className, x.textContent.slice(0, 20), h] : null;
}).filter(Boolean))`;
/** A control of the review with a square corner, a line or a ring of its own (a finger's clear edge is no line). */
const BOXY = `[...document.querySelectorAll(".dlv-redline button, .dlv-redline [role=radio], .dlv-rl-tools button")].filter((e) => e.getClientRects().length > 0 && !e.matches(".dlv-rl-go")).filter((e) => { const s = getComputedStyle(e); return parseFloat(s.borderTopLeftRadius) < Math.min(14, e.offsetHeight / 2 - 1) || (parseFloat(s.borderTopWidth) > 0 && !/^(?:transparent|rgba\\(.*, 0\\))$/.test(s.borderTopColor)) || s.boxShadow !== "none"; }).map((e) => [e.className, getComputedStyle(e).borderTopLeftRadius, getComputedStyle(e).borderTopWidth, getComputedStyle(e).boxShadow])`;
/** How the review's list starts: the room its head and its choices take over the first card, and the cards whole in sight. */
const LIST = `(() => {
  const rail = document.querySelector(".dlv-redline").getBoundingClientRect();
  const list = document.querySelector(".dlv-rl-scroll").getBoundingClientRect();
  const cards = [...document.querySelectorAll(".dlv-rl-card")].map((e) => e.getBoundingClientRect());
  return { over: Math.round(cards[0].top - rail.top), whole: cards.filter((r) => r.top >= list.top && r.bottom <= list.bottom).length };
})()`;
/** The page's room between words struck and those put in for them, in `sel`. */
const GAP = (sel) => `(() => {
  const del = document.querySelector(${J(sel)} + " .dlv-rl-del:has(+ .dlv-rl-ins)");
  const [a, b] = [[...del.getClientRects()].at(-1), del.nextElementSibling.getClientRects()[0]];
  return Math.abs(a.top - b.top) < 2 ? Math.round((b.left - a.right) * 10) / 10 : null;
})()`;
/** Words of the review's controls drawn outside the control they are in. */
const SPILT = `[...document.querySelectorAll(".dlv-redline :is(button, [role=radio]), .dlv-rl-tools button")].filter((e) => e.getClientRects().length > 0).flatMap((e) => {
  const b = e.getBoundingClientRect();
  const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
  const out = [];
  for (let n = w.nextNode(); n; n = w.nextNode()) {
    if (!n.data.trim()) continue;
    const r = document.createRange();
    r.selectNodeContents(n);
    const q = r.getBoundingClientRect();
    if (q.top < b.top - 1 || q.bottom > b.bottom + 1 || q.left < b.left - 1 || (q.right > b.right + 1 && getComputedStyle(n.parentElement).overflow !== "hidden")) out.push([n.data, e.textContent.slice(0, 30)]);
  }
  return out;
})`;

test("Expanded on a desktop: the whole review, one step each, and the file it leaves", { skip, timeout: 420_000 }, async (t) => {
  const w = await start(t, DESKTOP, FEATURE);
  const { app, run, until, press, key, type, shot } = w;
  const seen = () => run(SEEN);
  const inCard = async (words, act) => {
    await run(`(() => { document.querySelectorAll("[data-t]").forEach((e) => e.removeAttribute("data-t")); [...document.querySelectorAll(".dlv-rl-card")].find((e) => e.textContent.includes(${J(words)}))?.setAttribute("data-t", ""); return true; })()`);
    await press(`.dlv-rl-card[data-t] ${act}`);
  };
  const undo = async () => {
    await until(`!document.querySelector('.dlv-strip-history button[aria-label="Undo"]').disabled`);
    await press('.dlv-strip-history button[aria-label="Undo"]');
  };
  const cards = (n) => until(`document.querySelectorAll(".dlv-rl-cards > .dlv-rl-card").length === ${n}`);
  try {
    await w.theme("dark");
    const id = w.file("Services Agreement.docx");
    await w.open(id);
    await until(`!!document.querySelector(".dlv-redline")`);
    let s = await seen();
    assert.deepEqual([s.cards, s.open, s.track], [18, "Review, 21", "false"], "it opened by itself: 18 changes, 3 open comments");
    assert.deepEqual(s.sum, ["8 ins", "6 del", "2 moved", "2 format", "3 authors"]);
    assert.ok(s.page.r <= s.rail.l && s.page.w > 700, `the page stands clear beside it, readable (${J([s.page, s.rail])})`);
    assert.deepEqual([s.overflow, s.railOverflow], [0, 0]);
    assert.ok(s.ins >= 6 && s.del >= 6 && s.com >= 3, J(s));
    assert.equal(s.text[AT.parties], "This agreement is made between Northwind Studio LLC (the Supplier) and Harbour Labs Ltd (the Client).", "words struck are drawn, never text");
    assert.match(await run(`getComputedStyle(document.querySelector(".dlv-rl-del"), "::before").content`), /Provider/);
    assert.deepEqual(await run(BOXY), []);
    assert.deepEqual(await run(SPILT), []);
    assert.deepEqual([s.inBar, s.inStrip], [true, false], "Review, Track and Comment stand at the menu bar's end");
    assert.ok(s.strip.over <= 1, `and the strip under it fits unscrolled (${J(s.strip)})`);
    for (const sel of [`[data-block="${AT.parties}"]`, 'td[data-cell="1:1"]']) {
      const gap = await run(GAP(sel));
      assert.ok(gap >= 2.5 && gap <= 6, `words struck and put in stand apart (${sel}: ${gap}px)`);
    }
    const counts = await run(`(() => { const r = [...document.querySelectorAll(".dlv-docs-status-text .dlv-docs-num")].map((e) => e.getBoundingClientRect()); return r.slice(1).map((b, k) => Math.round(b.left - r[k].right)); })()`);
    assert.ok(counts.length >= 5 && Math.min(...counts) > 8 && Math.max(...counts) - Math.min(...counts) <= 1, `every count in the foot is as far from the next (${counts})`);
    console.log(`# desktop list ${J(await run(LIST))}`);
    await shot("desktop-expanded-dark");

    // All, Simple, Clean.
    await press(".dlv-rl-row [role=radio]", "Simple");
    s = await seen();
    assert.deepEqual([s.ins, s.del, s.com], [0, 0, 0]);
    assert.ok(s.bars >= 8, `a bar wherever something changed (${s.bars})`);
    const clear = await run(`[...document.querySelectorAll(".dlv-doc-table .dlv-rl-changebar")].map((e) => {
      const r = document.createRange();
      r.selectNodeContents(e.parentElement);
      const b = e.getBoundingClientRect();
      const at = getComputedStyle(e, "::before");
      return Math.round((r.getClientRects()[0].left - (b.left + parseFloat(at.left) + parseFloat(at.width))) * 10) / 10;
    })`);
    assert.ok(clear.length >= 2 && Math.min(...clear) >= 6, `a cell's bar stands clear of its words (${clear})`);
    await shot("desktop-simple-dark");
    await press(".dlv-rl-changebar");
    await until(`!!document.querySelector(".dlv-rl-card[data-on]")`);
    await press(".dlv-rl-row [role=radio]", "Clean");
    s = await seen();
    assert.deepEqual([s.ins, s.del, s.bars], [0, 0, 0]);
    assert.equal(await run(`document.querySelector('[data-block="${AT.cut}"]').getClientRects().length`), 0, "a paragraph struck whole is gone");
    await press(".dlv-rl-row [role=radio]", "All");

    // A card and its mark find each other.
    await press(".dlv-rl-go", ", in June");
    await until(`document.querySelector('td[data-cell="2:2"] .dlv-rl-ins')?.classList.contains("is-on")`);
    assert.deepEqual(await run(`[...document.querySelectorAll(".dlv-redline .is-primary")].map((e) => [e.textContent, e.closest(".dlv-rl-card")?.dataset.on])`), [["Accept", ""]], "one filled button: the card chosen");
    // Under the pointer it is still filled: its words read on it as they did.
    const filled = `(() => {
      const e = document.querySelector(".dlv-rl-card[data-on] .is-primary");
      const c = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
      const lum = (v) => { c.clearRect(0, 0, 1, 1); c.fillStyle = v; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3).map((x) => x / 255).map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)).reduce((a, x, k) => a + x * [0.2126, 0.7152, 0.0722][k], 0); };
      const s = getComputedStyle(e);
      const [hi, lo] = [lum(s.backgroundColor), lum(s.color)].sort((x, y) => y - x);
      const r = e.getBoundingClientRect();
      return { on: e.matches(":hover"), ratio: (hi + 0.05) / (lo + 0.05), x: r.left + r.width / 2, y: r.top + r.height / 2 };
    })()`;
    await sleep(400);
    const rest = await run(filled);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: rest.x, y: rest.y });
    await sleep(400);
    const under = await run(filled);
    assert.ok(under.on && under.ratio >= 7, J([rest, under]));
    await sleep(1200);
    await shot("desktop-selected-dark");
    await press(".dlv-rl-del");
    await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("Provider")`);
    assert.equal(await run(`document.querySelectorAll(${J(`${MAIN} .dlv-office-doc textarea`)}).length`), 0, "words struck open no box");

    // Accept one, one author's, all; each one Undo.
    await inCard("Provider", '[data-act="accept"]');
    await cards(17);
    await undo();
    await cards(18);
    // By the keyboard: the button goes with its card, and the keys go on to the next one.
    await run(`(document.querySelector('.dlv-rl-card [data-act="accept"]').focus(), true)`);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await cards(17);
    await until(`document.activeElement?.closest(".dlv-rl-card")?.textContent.includes("Supplier")`);
    await undo();
    await cards(18);
    await press(".dlv-rl-chip", MAYA);
    s = await seen();
    const hers = s.cards;
    assert.ok(hers > 0 && hers < 18);
    await press(".dlv-rl-bulk button", "Accept all");
    await cards(18 - hers);
    assert.ok(!(await seen()).chips.some((c) => c.includes(MAYA)));
    // Undone, the review is as it was: hers alone still asked for, and All a press away.
    await undo();
    await cards(hers);
    await press(".dlv-rl-chip", "All");
    await cards(18);
    await press(".dlv-rl-bulk button", "Reject all");
    await until(`document.querySelector(".dlv-rl-none")?.textContent === "No tracked changes"`);
    assert.equal((await seen()).text[AT.parties].includes("Provider"), true);
    await undo();
    await cards(18);

    // Alt+] steps on.
    await press(".dlv-rl-go", "Provider");
    await run(`(document.querySelector(".dlv-redline").focus(), true)`);
    await key("]", "BracketRight", 221, 1);
    await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("Supplier")`);

    // Track on, words typed, put right, and typed on.
    await press(".dlv-rl-track");
    await until(`document.querySelector(".dlv-rl-track").getAttribute("aria-pressed") === "true"`);
    const PLAIN_BOX = `${MAIN} [data-block="${AT.plain}"]`;
    await press(`${PLAIN_BOX} [data-text]`);
    await until(`!!document.querySelector(${J(`${PLAIN_BOX} textarea`)})`);
    const caret = (from, to = from) => run(`(() => { const e = document.querySelector(${J(`${PLAIN_BOX} textarea`)}); e.focus(); e.setSelectionRange(${from}, ${to}); e.dispatchEvent(new Event("select")); return true; })()`);
    await caret(PLAIN.length);
    await type(" Teh parties agree.");
    await w.kept(id, (d) => d.blocks[AT.plain].text.endsWith("Teh parties agree."));
    await caret(PLAIN.length + 1, PLAIN.length + 4);
    await type("The");
    const doc = await w.kept(id, (d) => d.blocks[AT.plain].text.endsWith("The parties agree."));
    const mine = doc.tracked_changes.revisions.filter((r) => r.location.block_index === AT.plain);
    assert.deepEqual(mine.map((r) => [r.kind, r.text]), [["insertion", " The parties agree."]], "one insertion, nothing struck");
    assert.ok(mine[0].author && /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(mine[0].date), J(mine));
    console.log(`# tracked as ${mine[0].author}`);
    assert.equal((await seen()).notice, null, "nothing was refused");
    await key("Escape", "Escape", 27);
    await until(`!!document.querySelector(${J(`${PLAIN_BOX} .dlv-rl-ins`)})`);
    await shot("desktop-tracked-dark");

    // A comment on words selected in the box.
    await press(`${PLAIN_BOX} [data-text]`);
    await until(`!!document.querySelector(${J(`${PLAIN_BOX} textarea`)})`);
    const from = PLAIN.indexOf("the date");
    await caret(from, from + 8);
    await press(".dlv-rl-comment");
    await until(`document.activeElement?.matches(".dlv-rl-composer textarea")`);
    assert.equal(await run(`document.querySelector(".dlv-rl-composer .dlv-rl-quote").textContent.trim()`), "the date");
    await type("Which calendar?");
    await shot("desktop-composer-dark");
    await key("Enter", "Enter", 13, 2);
    await until(`!document.querySelector(".dlv-rl-composer") && [...document.querySelectorAll(".dlv-rl-card")].some((c) => c.textContent.includes("Which calendar?"))`);
    await until(`[...document.querySelectorAll(${J(`${PLAIN_BOX} .dlv-rl-com`)})].map((e) => e.textContent).join("") === "the date"`);
    await inCard("Which calendar?", ".dlv-rl-act");
    await until(`document.activeElement?.matches(".dlv-rl-composer textarea")`);
    await type("Gregorian.");
    await press(".dlv-rl-card .dlv-rl-composer .is-primary");
    await until(`[...document.querySelectorAll(".dlv-rl-replies")].some((c) => c.textContent.includes("Gregorian."))`);
    await inCard("Which calendar?", ".dlv-rl-acts .dlv-rl-act:nth-of-type(2)");
    await until(`![...document.querySelectorAll(".dlv-rl-card")].some((c) => c.textContent.includes("Which calendar?"))`);
    await press(".dlv-rl-row [role=radio]", "All");
    await until(`document.querySelectorAll(".dlv-rl-card[data-resolved]").length === 2`);
    await shot("desktop-comments-dark");
    await inCard("Which calendar?", '[aria-label="Delete"]');
    await press(".dlv-rl-card[data-t] .is-danger", "Delete thread");
    await until(`![...document.querySelectorAll(".dlv-rl-card")].some((c) => c.textContent.includes("Which calendar?"))`);
    await undo();
    await until(`[...document.querySelectorAll(".dlv-rl-card")].some((c) => c.textContent.includes("Gregorian."))`);
    const end = await w.kept(id, (d) => d.comments.some((c) => c.text === "Gregorian."));
    assert.equal(end.comments.find((c) => c.text === "Which calendar?").anchor.quoted_text, "the date");

    // Pages has none of it; Review brings the text back.
    await press(".dlv-office-viewswitch button", "Pages");
    await until(`!!document.querySelector(".dlv-pages") && !document.querySelector(".dlv-redline")`, 30_000);
    await press(".dlv-rl-open");
    await until(`!!document.querySelector(".dlv-redline") && !!document.querySelector(${J(`${MAIN} .dlv-office-doc .dlv-rl-ins`)})`);
    // Dim paper, which Dark alone offers.
    await w.dim();
    await press(".dlv-rl-tabs [role=radio]", "Changes");
    await press(".dlv-rl-go", "twelve (12)");
    await sleep(1200);
    await shot("desktop-dim-dark");
    await press(".dlv-rl-close");
    await until(`!document.querySelector(".dlv-redline")`);
    assert.ok((await seen()).page.w > 780, "the page takes the room back");

    await w.theme("light");
    await w.open(w.file("Services Agreement (light).docx"));
    await until(`!!document.querySelector(".dlv-redline")`);
    await shot("desktop-expanded-light");
    await press(".dlv-rl-tabs [role=radio]", "Comments");
    await shot("desktop-comments-light");

    // Beside a thread: over the page, which keeps its width.
    await run(`(document.querySelector(${J(`${MAIN} .dlv-beside`)}).click(), true)`);
    await until(`!!document.querySelector("section.dlv[data-placement=panel] .dlv-office-doc [data-block]")`, 45_000);
    await sleep(900);
    s = await seen();
    assert.equal(s.rail, null, "beside the page in Expanded, it is put away here rather than cover it");
    const alone = s.page.w;
    await press(".dlv-rl-open");
    await until(`!!document.querySelector(".dlv-redline")`);
    await sleep(500);
    s = await seen();
    assert.ok(Math.abs(s.page.w - alone) < 1, "the page keeps its width");
    assert.ok(s.rail.l >= s.wrap.l - 0.5 && s.rail.r <= s.wrap.r + 0.5 && s.rail.b <= s.wrap.b + 0.5, `the review stays inside the panel (${J([s.rail, s.wrap])})`);
    assert.deepEqual([s.overflow, s.railOverflow], [0, 0]);
    assert.deepEqual([s.inBar, s.inStrip], [false, true], "no menu bar here: its tools are the strip's");
    const beside = await run(LIST);
    assert.ok(beside.whole >= 2, `two cards at least are whole in a short sheet (${J(beside)})`);
    await shot("panel-light");
    if (SHOTS) {
      await w.theme("dark");
      await w.open(w.file("Services Agreement (panel).docx"));
      await run(`(document.querySelector(${J(`${MAIN} .dlv-beside`)}).click(), true)`);
      await until(`!!document.querySelector("section.dlv[data-placement=panel] .dlv-office-doc [data-block]") && !document.querySelector(".dlv-redline")`, 45_000);
      await sleep(900);
      await press(".dlv-rl-open");
      await until(`!!document.querySelector(".dlv-redline")`);
      await shot("panel-dark");
    }
  } finally {
    await w.app.close();
  }
});

test("words put right in what was just saved, and words begun in the review, are never lost or in the way", { skip, timeout: 300_000 }, async (t) => {
  const w = await start(t, DESKTOP, FEATURE);
  const { run, until, press, key, type, shot } = w;
  const FIELD = ".dlv-rl-card .dlv-rl-composer textarea";
  const box = (k) => `${MAIN} [data-block="${k}"] textarea`;
  const openBox = async (k) => {
    await press(`${MAIN} [data-block="${k}"] [data-text]`);
    await until(`!!document.querySelector(${J(box(k))})`);
  };
  const caret = (k, from, to = from) => run(`(() => { const e = document.querySelector(${J(box(k))}); e.focus(); e.setSelectionRange(${from}, ${to}); e.dispatchEvent(new Event("select")); return true; })()`);
  const field = () => run(`(() => { const e = document.querySelector(${J(FIELD)}); return e && { words: e.value, same: e.dataset.same === "1", keys: document.activeElement === e, page: !!document.activeElement?.closest(".dlv-office-doc") }; })()`);
  const tab = (name) => press(".dlv-rl-tabs [role=radio]", name);
  try {
    await w.theme("dark");
    const id = w.file("Services Agreement.docx", legalRedline({ track: true }));
    await w.open(id);
    await until(`!!document.querySelector(".dlv-redline")`);

    // A reply begun, then words typed above the comment it answers: saved, its anchor moves, and the reply is as it was.
    await tab("Comments");
    await press(".dlv-rl-card .dlv-rl-act", "Reply");
    await until(`document.activeElement?.matches(${J(FIELD)})`);
    await type("Half a thought");
    await run(`(document.querySelector(${J(FIELD)}).dataset.same = "1", true)`);
    await openBox(AT.notice);
    await caret(AT.notice, 0);
    await type("Note: ");
    await w.kept(id, (d) => d.blocks[AT.notice].text.startsWith("Note: "));
    await w.frames();
    assert.deepEqual(await field(), { words: "Half a thought", same: true, keys: false, page: true }, "the field stands, and the keys stay on the page");
    await type("read ");
    await w.kept(id, (d) => d.blocks[AT.notice].text.startsWith("Note: read "));
    // To Changes and back: the words are there, and take no keys.
    await tab("Changes");
    await until(`!document.querySelector(${J(FIELD)})`);
    await tab("Comments");
    await until(`!!document.querySelector(${J(FIELD)})`);
    await sleep(200);
    assert.deepEqual([(await field()).words, (await field()).keys], ["Half a thought", false]);
    await press(".dlv-rl-close");
    await until(`!document.querySelector(".dlv-redline")`);
    await press(".dlv-rl-open");
    await until(`document.querySelector(${J(FIELD)})?.value === "Half a thought"`);
    await shot("desktop-draft-kept-dark");
    await press(`.dlv-rl-card .dlv-rl-composer .dlv-rl-act`, "Cancel");
    await until(`!document.querySelector(${J(FIELD)})`);
    await press(".dlv-rl-card .dlv-rl-act", "Reply");
    await until(`document.activeElement?.matches(${J(FIELD)})`);
    assert.equal((await field()).words, "", "cancelled, it is gone");
    await key("Escape", "Escape", 27);
    await until(`!document.querySelector(${J(FIELD)})`);

    // A comment deleted takes the answer begun to it: brought back under the same id, its field is empty.
    const lone = `[...document.querySelectorAll(".dlv-rl-card")].find((e) => e.textContent.includes("Say calendar days"))`;
    const tag = () => run(`(() => { document.querySelectorAll("[data-t]").forEach((e) => e.removeAttribute("data-t")); ${lone}.setAttribute("data-t", ""); return true; })()`);
    await tag();
    await press(".dlv-rl-card[data-t] .dlv-rl-act", "Reply");
    await until(`document.activeElement?.matches(${J(FIELD)})`);
    await type("Not sent");
    await tab("Changes");
    await tab("Comments");
    // Put away with its words, as closing the review on another tab leaves it, then deleted from its own card.
    await until(`document.querySelector(${J(FIELD)})?.value === "Not sent"`);
    await tag();
    await press('.dlv-rl-card:not([data-t]) .dlv-rl-act', "Reply");
    await until(`document.activeElement?.matches(${J(FIELD)}) && !${lone}.querySelector("textarea")`);
    await tag();
    await press('.dlv-rl-card[data-t] [aria-label="Delete"]');
    await until(`!${lone}`);
    await until(`!document.querySelector('.dlv-strip-history button[aria-label="Undo"]').disabled`);
    await press('.dlv-strip-history button[aria-label="Undo"]');
    await until(`!!${lone}`);
    await tag();
    await press(".dlv-rl-card[data-t] .dlv-rl-act", "Reply");
    await until(`!!${lone}.querySelector("textarea")`);
    assert.equal((await field()).words, "", "nothing of it is left");
    await key("Escape", "Escape", 27);
    await until(`!document.querySelector(${J(FIELD)})`);

    // Typed with pauses, each saved; a slip in the first of them is put right in its place.
    await tab("Changes");
    await openBox(AT.plain);
    let words = PLAIN;
    for (const more of [" Teh wrold", " d", "oes agree."]) {
      await caret(AT.plain, words.length);
      await type(more);
      words += more;
      await w.kept(id, (d) => d.blocks[AT.plain].text === words);
    }
    for (const [slip, right] of [["Teh", "The"], ["wrold", "world"]]) {
      const at = words.indexOf(slip);
      await caret(AT.plain, at, at + slip.length);
      await type(right);
      words = words.replace(slip, right);
      const doc = await w.kept(id, (d) => d.blocks[AT.plain].text === words);
      const mine = doc.tracked_changes.revisions.filter((r) => r.location.block_index === AT.plain);
      assert.ok(mine.every((r) => r.kind === "insertion"), J(mine));
      assert.equal(mine.map((r) => r.text).join(""), words.slice(PLAIN.length));
    }
    assert.equal((await run(SEEN)).notice, null, "nothing was refused");

    // Put right once more and accepted before it is saved: the change as it is now is the one accepted.
    const last = words.indexOf("agree.");
    await caret(AT.plain, last, last + 6);
    await type("agree now.");
    words = words.replace("agree.", "agree now.");
    await run(`(() => { [...document.querySelectorAll(".dlv-rl-card")].find((e) => e.textContent.includes("The world does agree")).setAttribute("data-t", ""); return true; })()`);
    await press('.dlv-rl-card[data-t] [data-act="accept"]');
    await w.kept(id, (d) => d.blocks[AT.plain].text === words && !d.tracked_changes.revisions.some((r) => r.location.block_index === AT.plain));
    assert.equal((await run(SEEN)).notice, null);

    // Words struck in a cell bring up their change, and open no box; the cell itself still does.
    await press('td[data-cell="1:1"] .dlv-rl-del');
    await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("USD 8,000")`);
    await sleep(200);
    assert.equal(await run(`document.querySelectorAll(${J(`${MAIN} td input`)}).length`), 0);
    await press('td[data-cell="2:1"]');
    await until(`!!document.querySelector('td[data-cell="2:1"] input')`);
    await key("Escape", "Escape", 27);
    // One with words struck and put in opens on the words it has now, and no cell of the table moves for it.
    await until(`!document.querySelector(${J(`${MAIN} td input`)})`);
    const cellsAt = `[...document.querySelectorAll(${J(`${MAIN} .dlv-doc-table td`)})].map((e) => { const r = e.getBoundingClientRect(); const w = document.querySelector(${J(`${MAIN} .dlv-doc-table`)}).getBoundingClientRect(); return [r.left - w.left, r.top - w.top, r.width, r.height].map((x) => Math.round(x * 10) / 10); })`;
    const still = await run(cellsAt);
    await press('td[data-cell="1:1"] .dlv-rl-ins');
    await until(`!!document.querySelector('td[data-cell="1:1"] input')`);
    await w.frames();
    assert.deepEqual(await run(cellsAt), still, "nothing moves as its box opens");
    const open = await run(`(() => { const td = document.querySelector('td[data-cell="1:1"]'); const hold = td.querySelector(".dlv-office-cell-hold"); return { value: td.querySelector("input").value, marks: hold.querySelectorAll(".dlv-rl-del, .dlv-rl-ins").length, seen: getComputedStyle(hold.querySelector(".dlv-rl-del")).visibility }; })()`);
    assert.deepEqual(open, { value: "USD 9,500", marks: 2, seen: "hidden" });
    await key("Escape", "Escape", 27);
    await until(`!document.querySelector(${J(`${MAIN} td input`)}) && !!document.querySelector('td[data-cell="1:1"] .dlv-rl-del')`);
    assert.deepEqual(await run(cellsAt), still, "nor as it closes");

    // A paragraph struck whole: its bar stands in Simple, and its card goes to where it is, in Clean too.
    const inSight = `(() => { const [a, w] = [document.querySelector('[data-block="${AT.cut}"]'), document.querySelector(${J(`${MAIN} .dlv-office-docwrap`)}) ?? document.documentElement]; const e = a.getClientRects().length ? a : a.nextElementSibling; const [r, q] = [e, w].map((x) => x.getBoundingClientRect()); return { t: r.top, b: r.bottom, top: Math.max(0, q.top), foot: Math.min(innerHeight, q.bottom) }; })()`;
    for (const view of ["Simple", "Clean"]) {
      await press(".dlv-rl-row [role=radio]", view);
      if (view === "Simple") {
        const bar = await run(`(() => { const e = document.querySelector('[data-block="${AT.cut}"] > .dlv-rl-changebar'); const r = e?.getBoundingClientRect(); const s = e && getComputedStyle(e, "::before"); return e && { h: r.height, mark: parseFloat(s.height), w: parseFloat(s.width) }; })()`);
        assert.ok(bar && bar.h >= 12 && bar.mark >= 8 && bar.w >= 3, J(bar));
      }
      await run(`(document.querySelector('[data-block="0"]').scrollIntoView(), true)`);
      await press(".dlv-rl-go", "accepts no liability");
      await sleep(1200);
      const at = await run(inSight);
      assert.ok(at.t >= at.top && at.b <= at.foot, `${view}: ${J(at)}`);
      await shot(`desktop-struck-${view.toLowerCase()}-dark`);
    }
    await press(".dlv-rl-row [role=radio]", "Simple");
    await press(`[data-block="${AT.cut}"] > .dlv-rl-changebar`);
    await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("accepts no liability")`);
  } finally {
    await w.app.close();
  }
});

test("while changes are tracked, a cell that holds a symbol keeps what is typed over it and put right after a pause", { skip, timeout: 240_000 }, async (t) => {
  const w = await start(t, DESKTOP, FEATURE);
  const { run, until, press, key, type } = w;
  const [cell, lines] = ["0:0", "1:0"].map((at) => `${MAIN} td[data-cell="${at}"]`);
  const refused = () => run(`document.body.innerText.includes("This part can't be edited here")`);
  try {
    const inner = `<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>`;
    const row = (...paras) => `<w:tr>${inner}${paras.join("")}</w:tc></w:tr>`;
    const tick = symbol("Wingdings", "F0FC");
    const plain = docxOf(`<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid>${row(para(said("Yes ") + tick + said(" No")))}${row(para(said("Yes ") + tick), para(said("two")))}</w:tbl>${Array.from({ length: 12 }, (_, k) => para(said(`Line ${k + 1}`))).join("")}${section(11906, 16838)}`, Buffer.alloc(0));
    const { apply_operations } = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
    const id = w.file("Checks.docx", Buffer.from(apply_operations(plain, J([{ op: "docx_set_track_revisions", enabled: true }]))));
    await w.open(id);
    await until(`!!document.querySelector(${J(`${cell} .dlv-doc-sym`)})`);
    // Pressed the second time on the words put in: a press on those struck shows their change, and opens no box.
    for (const [at, on, first, then] of [[cell, cell, "Maybee", "Maybe"], [cell, `${cell} .dlv-rl-ins`, "Maybe not", "Later"], [lines, lines, "Later", "Late"]]) {
      const box = `${at} :is(input, textarea)`;
      // The box drops the break between two lines; the file keeps it.
      const reads = (d) => d.tables[0].cells[at === cell ? 0 : 1][0].replace("\n", "");
      await press(on);
      await until(`document.activeElement?.matches(${J(box)})`);
      await run(`(document.activeElement.select(), true)`);
      await type(first);
      // The pause the box saves itself in, the box still open; then the same words put right.
      await w.kept(id, (d) => reads(d) === first);
      assert.equal(await refused(), false, first);
      await run(`(document.activeElement.select(), true)`);
      await type(then);
      await key("Escape", "Escape", 27);
      await w.kept(id, (d) => reads(d) === then);
      await until(`!document.querySelector(${J(box)}) && document.querySelectorAll(${J(`${at} .dlv-doc-sym`)}).length === 1`);
      assert.equal(await refused(), false, then);
    }
  } finally {
    await w.app.close();
  }
});

test("while changes are tracked, a cell that is a link keeps what is typed over it and put right after a pause, in the link", { skip, timeout: 240_000 }, async (t) => {
  const w = await start(t, DESKTOP, FEATURE);
  const { run, until, press, key, type } = w;
  const cell = `${MAIN} td[data-cell="0:0"]`;
  const box = `${cell} :is(input, textarea)`;
  const reads = (d) => d.tables[0].cells[0][0];
  const refused = () => run(`document.body.innerText.includes("This part can't be edited here")`);
  try {
    const inner = `<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>${para(link("our site"))}</w:tc>`;
    const plain = docxOf(`<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr>${inner}</w:tr></w:tbl>${Array.from({ length: 12 }, (_, k) => para(said(`Line ${k + 1}`))).join("")}${section(11906, 16838)}`, Buffer.alloc(0), true);
    const { apply_operations } = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
    const id = w.file("Links.docx", Buffer.from(apply_operations(plain, J([{ op: "docx_set_track_revisions", enabled: true }]))));
    await w.open(id);
    await press(cell);
    await until(`document.activeElement?.matches(${J(box)})`);
    await run(`(document.activeElement.select(), true)`);
    await type("the plna");
    await w.kept(id, (d) => reads(d) === "the plna");
    assert.equal(await refused(), false);
    await run(`(document.activeElement.select(), true)`);
    await type("the plan");
    await key("Escape", "Escape", 27);
    const doc = await w.kept(id, (d) => reads(d) === "the plan");
    await until(`!document.querySelector(${J(box)})`);
    assert.equal(await refused(), false);
    assert.deepEqual(doc.tracked_changes.revisions.map((r) => [r.kind, r.text]), [["deletion", "our site"], ["insertion", "the plan"]]);
  } finally {
    await w.app.close();
  }
});

/** Someone else's changes, Track off: words the engine will not take a plain edit over (`9,500`), under what goes as they are accepted. */
const overTheirs = () => {
  let n = 100;
  const by = () => `w:id="${n++}" w:author="Maya" w:date="2026-12-01T00:00:00Z"`;
  const ins = (x) => `<w:ins ${by()}>${said(x)}</w:ins>`;
  const del = (x) => `<w:del ${by()}><w:r><w:delText xml:space="preserve">${x}</w:delText></w:r></w:del>`;
  const row = (cells, cut) => `<w:tr>${cut ? `<w:trPr><w:del ${by()}/></w:trPr>` : ""}${cells.map((c) => `<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>${para(c)}</w:tc>`).join("")}</w:tr>`;
  const table = (cut) => `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>${cut ? row([del("Old"), del("1")], true) : ""}${row([said("Fee"), ins("9,500")])}${row([said("Cap"), said("40,000")])}</w:tbl>`;
  const gone = para(del("Gone"), `<w:rPr><w:del ${by()}/></w:rPr>`);
  const file = (body) => Buffer.from(docxOf(`${body}${Array.from({ length: 12 }, (_, k) => para(said(`Line ${k + 1}`))).join("")}${section(11906, 16838)}`, Buffer.alloc(0)));
  return { row: file(table(true)), paragraph: file(gone + table(false)), lines: file(gone + para(said("Fee ") + ins("9,500")) + para(said("Cap 40,000"))) };
};
const held = (at, value) => `(() => { const e = document.activeElement; return e?.matches(${J(`${at} :is(input, textarea)`)}) && e.value === ${J(value)}; })()`;

for (const leave of ["a press elsewhere", "Escape"])
  test(`words refused in a box, then the changes accepted: the box goes with its words, which are kept by ${leave}, and nothing else is written over`, { skip, timeout: 300_000 }, async (t) => {
    const w = await start(t, DESKTOP, FEATURE);
    const { run, until, press, key, type } = w;
    const td = (at) => `${MAIN} td[data-cell="${at}"]`;
    const block = (k) => `${MAIN} .dlv-office-doc [data-block="${k}"]`;
    const files = overTheirs();
    const cells = (d) => d.tables[0]?.cells;
    try {
      for (const [name, bytes, from, to, next, typed, reads, want] of [
        ["a struck row above", files.row, td("1:1"), td("0:1"), td("1:1"), "9,800", cells, [["Fee", "9,800"], ["Cap", "40,000"]]],
        ["a struck paragraph above", files.paragraph, td("0:1"), td("0:1"), td("1:1"), "9,800", cells, [["Fee", "9,800"], ["Cap", "40,000"]]],
        ["a struck paragraph above a paragraph", files.lines, block(1), block(0), block(1), "Fee 9,800", (d) => d.blocks.slice(0, 2).map((b) => b.text), ["Fee 9,800", "Cap 40,000"]],
      ]) {
        const id = w.file(`Fees, ${name}, ${leave}.docx`, bytes);
        await w.open(id);
        await until(`!!document.querySelector(".dlv-rl-bulk button")`);
        await press(from);
        await until(`document.activeElement?.matches(${J(`${from} :is(input, textarea)`)})`);
        await run(`(document.activeElement.select(), true)`);
        await type(typed);
        await key("Escape", "Escape", 27);
        await sleep(600);
        await until(held(from, typed)).catch(() => assert.fail(`${name}: the words refused are not back in their box`));
        await press(".dlv-rl-bulk button", "Accept all");
        await until(`!document.querySelector(".dlv-rl-card")`);
        await until(held(to, typed)).catch(() => assert.fail(`${name}: the box did not go with its words`));
        if (leave === "Escape") await key("Escape", "Escape", 27);
        else await press(next);
        const doc = await w.kept(id, (d) => J(reads(d)) === J(want));
        assert.equal(doc.tracked_changes?.revisions?.length ?? 0, 0, name);
        // Never stuck: the next box opens, on its own words.
        if (leave === "Escape") await press(next);
        await until(`document.activeElement?.matches(${J(`${next} :is(input, textarea)`)}) && document.activeElement.value.endsWith("40,000")`).catch(() => assert.fail(`${name}: the next box did not open`));
        await key("Escape", "Escape", 27);
      }
    } finally {
      await w.app.close();
    }
  });

for (const [by, device] of [["mouse", DESKTOP], ["finger", TABLET]])
  test(`words refused are back in their box whatever is pressed next; left again as they are, they go (${by})`, { skip, timeout: 300_000 }, async (t) => {
    const w = await start(t, device, FEATURE);
    const { run, until, press, key, type } = w;
    const [fee, cap] = ["1:1", "2:1"].map((at) => `${MAIN} td[data-cell="${at}"]`);
    const line = `${MAIN} .dlv-office-doc [data-block="3"]`;
    const box = (at) => `document.activeElement?.matches(${J(`${at} :is(input, textarea)`)})`;
    try {
      const id = w.file(`Refused, ${by}.docx`, overTheirs().row);
      await w.open(id);
      for (const next of [cap, line]) {
        await press(fee);
        await until(box(fee));
        await run(`(document.activeElement.select(), true)`);
        await type("9,800");
        await press(next);
        await sleep(800);
        await until(held(fee, "9,800")).catch(() => assert.fail("the words refused are not back in their box, with the keys"));
        // The same again, left a second time: the box pressed opens.
        await press(next);
        await until(box(next)).catch(() => assert.fail("the next box did not open"));
        await key("Escape", "Escape", 27);
        await until(`!document.querySelector(${J(`${MAIN} .dlv-office-doc :is(.dlv-office-cell-edit, textarea)`)})`);
      }
      // Typed on since, they are tried again, never let go.
      await press(fee);
      await until(box(fee));
      await run(`(document.activeElement.select(), true)`);
      await type("9,800");
      await key("Enter", "Enter", 13);
      await until(held(fee, "9,800"));
      await sleep(400);
      await type("!");
      await key("Escape", "Escape", 27);
      await sleep(800);
      await until(held(fee, "9,800!")).catch(() => assert.fail("words typed on were let go"));
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${J(`${MAIN} .dlv-office-doc .dlv-office-cell-edit`)})`);
      await w.kept(id, (d) => J(d.tables[0].cells.slice(1)) === J([["Fee", "9,500"], ["Cap", "40,000"]]));
    } finally {
      await w.app.close();
    }
  });

test("words refused, left again for the review or Find: they go, and the keys stay where the press put them", { skip, timeout: 300_000 }, async (t) => {
  const w = await start(t, DESKTOP, FEATURE);
  const { run, until, press, key, type } = w;
  const fee = `${MAIN} td[data-cell="1:1"]`;
  const box = `${MAIN} .dlv-office-doc :is(.dlv-office-cell-edit, .dlv-office-edit)`;
  const keysIn = (sel) => `!!document.activeElement?.closest(${J(sel)}) && !document.querySelector(${J(box)})`;
  const [FIND, REVIEW] = [".dlv-docfind-input", ".dlv-redline"];
  const typeIn = async (at, words) => {
    await press(at);
    await until(`document.activeElement?.matches(${J(`${at} :is(input, textarea)`)})`);
    await run(`(document.activeElement.select(), true)`);
    await type(words);
  };
  try {
    const files = overTheirs();
    for (const [name, bytes, at, words] of [
      ["a cell", files.row, fee, "9,800"],
      ["a paragraph", files.lines, `${MAIN} .dlv-office-doc [data-block="1"]`, "Fee 9,800"],
    ]) {
      const id = w.file(`Refused, ${name}.docx`, bytes);
      await w.open(id);
      await until(`!!document.querySelector(".dlv-rl-sum")`);
      // Find is open beside the page all along.
      await key("f", "KeyF", 70, 2);
      await until(`!!document.querySelector(${J(FIND)})`);
      for (const [to, into] of [[FIND, FIND], [".dlv-rl-sum", REVIEW]]) {
        const how = `${name}, ${to}`;
        await typeIn(at, words);
        await press(to);
        await sleep(800);
        await until(held(at, words)).catch(() => assert.fail(`${how}: the words refused are not back in their box, with the keys`));
        await press(to);
        await sleep(800);
        await until(keysIn(into)).catch(async () => assert.fail(`${how}: the box took the keys back (${await run("document.activeElement?.className")})`));
      }
      // A button there leaves them in their box: what it does may be what they wait for.
      await typeIn(at, words);
      await key("Escape", "Escape", 27);
      await sleep(600);
      await until(held(at, words));
      await press(".dlv-rl-steps button");
      await sleep(800);
      assert.ok(await run(`[...document.querySelectorAll(${J(box)})].some((e) => e.value === ${J(words)})`), `${name}: a button let the words go`);
      await run(`(document.querySelector(${J(box)}).focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${J(box)})`);
      await w.kept(id, (d) => J(d.tables[0]?.cells ?? d.blocks.slice(1, 3).map((b) => b.text)).includes("9,500"));
    }
  } finally {
    await w.app.close();
  }
});

test("under a finger: a drawer on a tablet, a sheet on a phone", { skip, timeout: 300_000 }, async (t) => {
  const w = await start(t, TABLET, FEATURE);
  const { run, until, press, shot, type } = w;
  try {
    for (const [name, device] of [["tablet", TABLET], ["phone", PHONE]]) {
      await w.setDevice(device);
      for (const mode of ["dark", "light"]) {
        const at = (what) => `${name}, ${mode}: ${what}`;
        await w.theme(mode);
        await w.open(w.file(`Services Agreement (${name} ${mode}).docx`));
        let s = await run(SEEN);
        assert.deepEqual([s.coarse, s.rail], [true, null], at("a finger, and nothing opens by itself"));
        await shot(`${name}-closed-${mode}`);
        const sizes = await run(`["del", "ins"].map((t) => getComputedStyle(document.querySelector('[data-block="${AT.parties}"] ' + t + (t === "ins" ? " span" : ""))).fontSize)`);
        assert.equal(sizes[0], sizes[1], at("words struck are as large as those beside them"));
        const tool = await run(`(() => { const r = document.querySelector(".dlv-rl-open").getBoundingClientRect(); return [r.left, r.right, innerWidth]; })()`);
        assert.ok(tool[0] >= 0 && tool[1] <= tool[2], at(`Review is in sight before the strip is scrolled (${J(tool)})`));
        const page = s.page.w;
        await press(".dlv-rl-open");
        await until(`!!document.querySelector(".dlv-redline")`);
        await sleep(600);
        s = await run(SEEN);
        assert.ok(Math.abs(s.page.w - page) < 1, at("the page keeps its width"));
        assert.deepEqual([s.overflow, s.railOverflow], [0, 0], at("nothing runs past the side"));
        assert.ok(s.rail.t >= s.wrap.t && s.rail.b <= s.wrap.b + 1, at(`inside the surface (${J([s.rail, s.wrap])})`));
        assert.deepEqual(await run(SMALL), [], at("every target is a finger's"));
        assert.deepEqual(await run(BOXY), [], at("every control is a pill"));
        assert.deepEqual(await run(BLOBS), [], at("its face held inside its target"));
        assert.deepEqual(await run(SPILT), [], at("every control holds its own words"));
        if (name === "phone") {
          assert.ok(Math.abs(s.rail.w - s.wrap.w) < 1 && s.rail.t > s.wrap.t + 100, at("a sheet over the foot, the page over it"));
          assert.equal(await run(`getComputedStyle(document.querySelector(".dlv-redline")).borderTopLeftRadius`), "20px");
          const list = await run(LIST);
          assert.ok(list.over <= 210 && list.whole >= 2, at(`two cards at least are whole, under a short head (${J(list)})`));
        }
        await shot(`${name}-changes-${mode}`);
        // A card brings its words into the part of the page left in sight.
        await press(".dlv-rl-go", ", in June");
        await sleep(900);
        const words = await run(`(() => { const r = document.querySelector('td[data-cell="2:2"] .dlv-rl-ins').getBoundingClientRect(); const c = document.querySelector(".dlv-redline").getBoundingClientRect(); return { t: r.top, b: r.bottom, rail: c.top }; })()`);
        assert.ok(words.t > 0 && (name === "tablet" || words.b <= words.rail), at(`the words stand clear of the sheet (${J(words)})`));
        await press(".dlv-rl-tabs [role=radio]", "Comments");
        await sleep(200);
        assert.deepEqual(await run(SMALL), [], at("Comments too"));
        await press(".dlv-rl-card .dlv-rl-act", "Reply");
        await until(`document.activeElement?.matches(".dlv-rl-composer textarea")`);
        await type("Agreed.");
        const sizesOf = await run(`[document.activeElement, document.querySelector(".dlv-rl-said")].map((e) => getComputedStyle(e)).map((s) => [s.fontSize, s.lineHeight])`);
        assert.deepEqual(sizesOf[0], sizesOf[1], at("typed in the size it is read at: the page itself never zooms"));
        await sleep(200);
        await shot(`${name}-reply-${mode}`);
        const reply = await run(`(() => { const b = document.querySelector(".dlv-rl-composer .is-primary").getBoundingClientRect(); const c = document.querySelector(".dlv-rl-scroll").getBoundingClientRect(); return [b.top >= c.top, b.bottom <= c.bottom + 0.5]; })()`);
        assert.deepEqual(reply, [true, true], at("its actions are in sight with the field"));
        const head = await run(`document.querySelector(".dlv-rl-card:has(.dlv-rl-composer) .dlv-rl-by").getBoundingClientRect().top - document.querySelector(".dlv-rl-scroll").getBoundingClientRect().top`);
        assert.ok(head >= 8, at(`and who it answers, never cut under the tabs (${head})`));
        await press(".dlv-rl-composer .is-primary");
        await until(`[...document.querySelectorAll(".dlv-rl-replies")].some((c) => c.textContent.includes("Agreed."))`);
        await press(".dlv-rl-close");
        await until(`!document.querySelector(".dlv-redline")`);
        // Closed: words put in take the caret, and Review then opens on them; words struck open it, and stay in sight.
        await press(`[data-block="${AT.parties}"] .dlv-rl-ins`);
        await until(`!!document.querySelector(${J(`${MAIN} [data-block="${AT.parties}"] textarea`)})`);
        assert.equal(await run(`!!document.querySelector(".dlv-redline")`), false, at("nothing comes up over someone typing"));
        await press(".dlv-rl-open");
        await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("Supplier")`);
        await sleep(600);
        await press(".dlv-rl-close");
        await until(`!document.querySelector(".dlv-redline")`);
        if (mode === "dark") await w.dim();
        // In Light the box is still open: closed by the press, its marks drawn again can move the page under the finger.
        const top = `document.querySelector('[data-block="${AT.plain}"]').getBoundingClientRect().top - document.querySelector(".dlv-office-doc").getBoundingClientRect().top`;
        const before = await run(top);
        await press(`[data-block="${AT.cut}"] .dlv-rl-del`);
        console.log(`# ${at(`the page moved ${Math.round((await run(top)) - before)}px under the press`)}`);
        await until(`document.querySelector(".dlv-rl-card[data-on]")?.textContent.includes("accepts no liability")`);
        await sleep(1300);
        const struck = await run(`(() => { const r = document.querySelector('[data-block="${AT.cut}"] .dlv-rl-del').getBoundingClientRect(); return { t: r.top, b: r.bottom, rail: document.querySelector(".dlv-redline").getBoundingClientRect().top }; })()`);
        assert.ok(struck.t > 0 && (name === "tablet" || struck.b <= struck.rail), at(`the words pressed stay in sight (${J(struck)})`));
        const chosen = await run(`(() => { const [c, l] = [document.querySelector(".dlv-rl-card[data-on]"), document.querySelector(".dlv-rl-scroll")].map((e) => e.getBoundingClientRect()); return [c.top - l.top, l.bottom - c.bottom].map(Math.round); })()`);
        assert.ok(Math.min(...chosen) >= 10, at(`and its card is whole in the list, its two answers too (${chosen})`));
        await shot(`${name}-${mode === "dark" ? "dim" : "struck"}-${mode}`);
        await press(".dlv-rl-close");
        await until(`!document.querySelector(".dlv-redline")`);
        // A cell pressed with that box open opens too.
        await press(`[data-block="${AT.parties}"] .dlv-rl-ins`);
        await until(`!!document.querySelector(${J(`${MAIN} [data-block="${AT.parties}"] textarea`)})`);
        await press('td[data-cell="2:1"]');
        await until(`!!document.querySelector('td[data-cell="2:1"] input')`);
      }
    }
  } finally {
    await w.app.close();
  }
});

test("Compare draws the changes and nothing to press; a thread's card is the plain page", { skip, timeout: 240_000 }, async (t) => {
  const w = await start(t, DESKTOP, FEATURE);
  const { run, until, shot } = w;
  try {
    for (const mode of ["dark", "light"]) {
      await w.theme(mode);
      const id = w.file(`Services Agreement (compare ${mode}).docx`);
      w.propose(id, legalRedline({ track: true }));
      await w.go({ kind: "deliverable", id, view: "compare" });
      await until(`document.querySelectorAll("section.dlv[data-placement=compare] .dlv-office-doc .dlv-rl-ins").length > 6`, 45_000);
      const got = await run(`({ tools: document.querySelectorAll(".dlv-redline, .dlv-rl-tools, .dlv-rl-changebar").length, com: document.querySelectorAll(".dlv-rl-com").length, over: document.documentElement.scrollWidth - innerWidth })`);
      assert.deepEqual(got, { tools: 0, com: 0, over: 0 }, mode);
      const wrapped = await run(`[...document.querySelectorAll(".dlv-para :is(.dlv-rl-ins, .dlv-rl-del)")].flatMap((e) => [...e.getClientRects()].filter((r, k, all) => k > 0 && r.top > all[k - 1].top + 4).map((r) => Math.round((r.left - e.closest(".dlv-para").getBoundingClientRect().left) * 10) / 10))`);
      assert.ok(wrapped.length >= 2 && wrapped.every((x) => x <= 0.5), `${mode}: a change that wraps starts its next line at the margin (${wrapped})`);
      await shot(`compare-${mode}`);
      await w.go({ kind: "thread", id: w.thread });
      await until(`!!document.querySelector("section.dlv[data-placement=inline] .dlv-office-doc")`, 45_000).catch(() => {});
      assert.equal(await run(`document.querySelectorAll("section.dlv[data-placement=inline] :is([class*=dlv-rl-], .dlv-redline)").length`), 0, mode);
      await shot(`thread-card-${mode}`);
    }
  } finally {
    await w.app.close();
  }
});

test("a hub that does not offer it: the page as it was, and both still said to be kept", { skip, timeout: 180_000 }, async (t) => {
  const w = await start(t, DESKTOP, null);
  const { run, until, press } = w;
  try {
    await w.theme("dark");
    await w.open(w.file("Services Agreement (off).docx"));
    assert.equal(await run(`document.querySelectorAll("[class*=dlv-rl-], .dlv-redline").length`), 0);
    await press(".dlv-cap-pill");
    await until(`!!document.querySelector(".dlv-cap-list")`);
    const said = await run(`document.querySelector(".dlv-cap-list").textContent`);
    assert.match(said, /Tracked changes are kept; accept or reject them in Word\./);
    assert.match(said, /Comments are shown and kept\./);
  } finally {
    await w.app.close();
  }
});
