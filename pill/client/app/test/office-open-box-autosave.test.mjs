// Instant auto-save for a box still open (waves/active #43660 Step 4, Design Read A), in the real app on the demo hub
// (the File Format Showcase): words typed into an Office editor's open box (a Docs paragraph, a slide's text box, a
// sheet's cell) save themselves a pause after the last key while the box stays open, its caret where it was; the file
// opened again holds them, with no "Edits restored." line (nothing was left to restore).
//
// Needs `CHROME` and the release builds of `pill-hub` and the stand-in node (demo/run.mjs).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MAIN = "section.dlv:not([data-placement=inline])";
const READY = { docx: ".dlv-office-doc .dlv-para", pptx: ".dlv-office-deck .dlv-od-hit", xlsx: ".dlv-grid td" };

const skip = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) ? "needs target/release/pill-hub" : false;

describe("Office: an open box saves itself and stays open (#43660 Design Read A)", { skip }, () => {
  test("a Docs paragraph, a slide's text box and a sheet's cell, each typed into and never left", { timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
    const { hubRead } = await import("./deliverables-seed.mjs");
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const w = await seedShowcase(app.hub, { log: () => {} });
      await sleep(600);
      const open = async (key) => {
        await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
        await app.until(`!document.querySelector(${J(MAIN)})`, 15_000).catch(() => {});
        await sleep(600);
        await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files[key].deliverable)} } })`);
        await app.until(`!!document.querySelector(${J(`${MAIN} ${READY[key]}`)})`, 45_000);
        await sleep(900);
      };
      const rev = () => app.run(`(() => { const m = (document.querySelector(${J(`${MAIN} .dlv-rev`)})?.textContent ?? "").match(/Rev (\\d+)/); return m ? Number(m[1]) : 0; })()`);
      const notices = () => app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-notice`)})].map((n) => n.textContent.trim()).join(" | ")`);
      const at = (sel, nth = 0) =>
        app.run(`(() => { const e = document.querySelectorAll(${J(sel)})[${nth}]; if (!e) return null; e.scrollIntoView({ block: "center" }); const r = e.getBoundingClientRect(); return { x: Math.round(r.left + Math.min(r.width / 2, 60)), y: Math.round(r.top + r.height / 2) }; })()`);
      const click = async (p, count = 1) => {
        for (let i = 1; i <= count; i++) {
          for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", clickCount: i });
        }
      };
      const leaveWarns = () => app.run(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return e.defaultPrevented; })()`);

      // ---- A Docs paragraph: typed into, never left.
      await open("docx");
      const before = await rev();
      const p = await at(`${MAIN} .dlv-office-doc .dlv-para`, 2);
      assert.ok(p, "a paragraph to type into");
      await click(p);
      await app.until(`document.activeElement?.classList.contains("dlv-office-edit")`, 8_000);
      // The caret at the very end of the paragraph (End would stop at a wrapped line's end). The box marked, and its blurs
      // counted: the same element must hold the keys from the first to the last (Step 4b P1-B).
      await app.run(`(() => { const t = document.activeElement; t.setSelectionRange(t.value.length, t.value.length); window.__box = t; window.__blurs = 0; t.addEventListener("blur", () => window.__blurs++); return true; })()`);
      const word = ` Kept${Date.now() % 10_000}`;
      await app.send("Input.insertText", { text: word });
      // Inside the pause, leaving the page asks first (the words are not staged yet).
      await app.until(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return e.defaultPrevented; })()`, 600);
      // Saved by itself: the revision moves on while the box is still open, its caret at the end of the words.
      await app.until(`(() => { const m = (document.querySelector(${J(`${MAIN} .dlv-rev`)})?.textContent ?? "").match(/Rev (\\d+)/); return !!m && Number(m[1]) > ${before}; })()`, 15_000);
      await sleep(400);
      const box = await app.run(`(() => { const t = document.activeElement; return t?.classList.contains("dlv-office-edit") ? { open: true, value: t.value, caret: t.selectionStart, len: t.value.length } : { open: false, tag: t?.tagName ?? null }; })()`);
      assert.equal(box.open, true, `the box is still open, focused: ${J(box)}`);
      assert.ok(box.value.endsWith(word), `the words are in the box: ${J(box)}`);
      assert.equal(box.caret, box.len, "the caret where it was, after the words");
      const same = await app.run(`({ same: document.activeElement === window.__box, connected: window.__box.isConnected, blurs: window.__blurs })`);
      assert.deepEqual(same, { same: true, connected: true, blurs: 0 }, "the very same box, never drawn again, never blurred");
      assert.equal(await leaveWarns(), false, "saved: leaving asks nothing");
      // Keys while a stage is being applied are never lost: 12345, the pause, 6 as its stage applies, then 7.
      await app.send("Input.insertText", { text: " 12345" });
      await sleep(760);
      await app.send("Input.insertText", { text: "6" });
      await sleep(40);
      await app.send("Input.insertText", { text: "7" });
      await sleep(2_500);
      const typed = await app.run(`(() => { const t = window.__box; return { same: document.activeElement === t, value: t.value, caret: t.selectionStart, len: t.value.length, blurs: window.__blurs }; })()`);
      assert.ok(typed.value.endsWith(" 1234567"), `every key kept, in order: ${J(typed.value.slice(-30))}`);
      assert.equal(typed.caret, typed.len, "the caret at the end");
      assert.equal(typed.same, true, "still the same box, focused");
      assert.equal(typed.blurs, 0, "never blurred by a stage");
      // A click elsewhere while a stage applies is the person leaving: the box lets go, and the focus is never taken back.
      await app.send("Input.insertText", { text: "8" });
      await sleep(720);
      const away = await at(`${MAIN} .dlv-bar .dlv-title`);
      assert.ok(away, "somewhere to click outside the box");
      await click(away);
      await sleep(1_500);
      const left = await app.run(`({ focusedBox: document.activeElement === window.__box, open: !!document.querySelector(${J(`${MAIN} .dlv-office-edit`)}), blurs: window.__blurs })`);
      assert.equal(left.focusedBox, false, `a genuine blur is honoured, the focus never stolen back: ${J(left)}`);
      assert.ok(left.blurs >= 1, "the blur happened");
      await app.until(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return !e.defaultPrevented; })()`, 15_000);
      // The file opened again (the page reloaded) holds the words, with nothing to restore.
      await app.send("Page.reload", {});
      await sleep(600);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await open("docx");
      const text = await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office-doc .dlv-para`)})].map((x) => x.textContent).join("\\n")`);
      assert.ok(text.includes(word.trim()) && text.includes("12345678"), `the words survived a reload: ${J(text.slice(0, 600))}`);
      assert.doesNotMatch(await notices(), /Edits restored|edits restored/, "nothing left to restore");
      // Step 4b P1-A: Enter pressed just as the pause's stage applies: the words are written once, then the new paragraph.
      const q = await at(`${MAIN} .dlv-office-doc .dlv-para`, 4);
      assert.ok(q, "another paragraph to type into");
      await click(q);
      await app.until(`document.activeElement?.classList.contains("dlv-office-edit")`, 8_000);
      await app.run(`(() => { const t = document.activeElement; t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
      const once = ` Once${Date.now() % 10_000}`;
      await app.send("Input.insertText", { text: once });
      await sleep(730);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await sleep(3_000);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await sleep(1_500);
      const all = await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office-doc .dlv-para`)})].map((x) => x.textContent).join("\\n")`);
      const count = all.split(once.trim()).length - 1;
      assert.equal(count, 1, `written exactly once across the Enter that raced the pause's stage (${count}×)`);
      assert.doesNotMatch(await notices(), /couldn't be applied|refused/i, "no refusal");

      // ---- A slide's text box: double-clicked open, typed into, never left.
      await open("pptx");
      const deckBefore = await rev();
      const hit = await at(`${MAIN} .dlv-od-hit`, 0);
      assert.ok(hit, "a shape to type into");
      await click(hit, 2);
      await app.until(`document.activeElement?.classList.contains("dlv-od-edit")`, 8_000);
      await app.run(`(() => { const t = document.activeElement; window.__box = t; window.__blurs = 0; t.addEventListener("blur", () => window.__blurs++); return true; })()`);
      // What the shape reads before anything is typed: Escape must put exactly this back.
      const slideBefore = await app.run(`document.activeElement.value`);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "End", code: "End", windowsVirtualKeyCode: 35, modifiers: 2 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "End", code: "End", windowsVirtualKeyCode: 35, modifiers: 2 });
      const deckWord = ` Slide${Date.now() % 10_000}`;
      await app.send("Input.insertText", { text: deckWord });
      await app.until(`(() => { const m = (document.querySelector(${J(`${MAIN} .dlv-rev`)})?.textContent ?? "").match(/Rev (\\d+)/); return !!m && Number(m[1]) > ${deckBefore}; })()`, 15_000);
      await sleep(400);
      const deckBox = await app.run(`(() => { const t = document.activeElement; return t?.classList.contains("dlv-od-edit") ? { open: true, value: t.value } : { open: false }; })()`);
      assert.equal(deckBox.open, true, `the text box is still open: ${J(deckBox)}`);
      assert.deepEqual(await app.run(`({ same: document.activeElement === window.__box, blurs: window.__blurs })`), { same: true, blurs: 0 }, "the same text box, never blurred");
      assert.ok(deckBox.value.endsWith(deckWord), `its words kept: ${J(deckBox)}`);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      // Escape after the pause saved: the shape goes back to what it held before its box opened (itm_01MAP5AB92HABNJ6TWPT471DCC),
      // read from its box opened again, here and in the file opened anew.
      const slideReads = async () => {
        await click(await at(`${MAIN} .dlv-od-hit`, 0), 2);
        await app.until(`document.activeElement?.classList.contains("dlv-od-edit")`, 8_000);
        const text = await app.run(`document.activeElement.value`);
        await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        return text;
      };
      await sleep(400);
      await app.until(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return !e.defaultPrevented; })()`, 15_000);
      assert.equal(await app.run(`!!document.querySelector(${J(`${MAIN} .dlv-od-edit`)})`), false, "Escape closed the box");
      assert.equal(await slideReads(), slideBefore, "Escape put back what the slide held before editing");
      await open("pptx");
      assert.equal(await slideReads(), slideBefore, "and the file opened again holds it");
      assert.equal(await notices(), "", "nothing refused, nothing to restore");
      await sleep(800);

      // ---- A sheet's cell: double-clicked open, typed into (no formula), never left.
      await open("xlsx");
      const sheetBefore = await rev();
      const cell = await at(`${MAIN} .dlv-grid td`, 14);
      assert.ok(cell, "a cell to type into");
      // What the cell shows before any editing begins (`#48240` m-b): Escape must put exactly this back.
      const shown = () => app.run(`(() => { const td = document.querySelectorAll(${J(`${MAIN} .dlv-grid td`)})[14]; return td ? td.textContent.trim() : null; })()`);
      const cellBefore = await shown();
      await click(cell, 2);
      await app.until(`document.activeElement?.classList.contains("dlv-cell-input")`, 8_000);
      await app.run(`(() => { const t = document.activeElement; t.select(); window.__box = t; window.__blurs = 0; t.addEventListener("blur", () => window.__blurs++); return true; })()`);
      const value = String(4000 + (Date.now() % 900));
      assert.notEqual(value, cellBefore, "the words typed differ from what the cell held");
      await app.send("Input.insertText", { text: value });
      await app.until(`(() => { const m = (document.querySelector(${J(`${MAIN} .dlv-rev`)})?.textContent ?? "").match(/Rev (\\d+)/); return !!m && Number(m[1]) > ${sheetBefore}; })()`, 15_000);
      await sleep(400);
      const cellBox = await app.run(`(() => { const t = document.activeElement; return t?.classList.contains("dlv-cell-input") ? { open: true, value: t.value } : { open: false }; })()`);
      assert.equal(cellBox.open, true, `the cell editor is still open: ${J(cellBox)}`);
      assert.equal(cellBox.value, value);
      assert.deepEqual(await app.run(`({ same: document.activeElement === window.__box, blurs: window.__blurs })`), { same: true, blurs: 0 }, "the same cell editor, never blurred");
      // Escape after the pause saved: the cell goes back to what it held before editing began (Step 4b P2-C).
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await sleep(2_500);
      const after = await shown();
      assert.equal(after, cellBefore, `Escape put back what the cell held before editing (${J({ after, value })})`);
      await click(cell, 2);
      await app.until(`document.activeElement?.classList.contains("dlv-cell-input")`, 8_000);
      // A formula half typed is never sent: it waits as a draft, and leaving the page asks.
      await app.run(`(() => { const t = document.activeElement; t.value = ""; return true; })()`);
      await app.send("Input.insertText", { text: "=SUM(" });
      await sleep(1_800);
      assert.equal(await leaveWarns(), true, "a formula being typed is a draft: leaving asks first");
      assert.equal(await app.run(`document.activeElement?.value`), "=SUM(", "never sent half written: still in its editor");
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await sleep(800);
      assert.equal(await shown(), cellBefore, "the formula never reached the cell");

      // ---- The formula bar (`#48240` P2-1): the same cell picked, typed into from the bar, saved by the pause with the bar
      // still focused, then Escape: the bar and the cell show what the cell held before, never the pause's words.
      await click(cell);
      await sleep(800);
      const BAR = `${MAIN} .dlv-formula .dlv-input`;
      const barValue = () => app.run(`document.querySelector(${J(BAR)})?.value ?? null`);
      const barBefore = await barValue();
      assert.ok(barBefore !== null, "the formula bar shows the picked cell");
      const barAt = await at(BAR);
      assert.ok(barAt, "the formula bar to type into");
      await click(barAt);
      await app.until(`document.activeElement === document.querySelector(${J(BAR)})`, 8_000);
      await app.run(`(() => { document.activeElement.select(); return true; })()`);
      // Told by the hub's head, not by "Rev N" moving on: a person's held autosave over their own just before it replaces
      // it in the same slot (`squash_target`, crates/record/src/reduce/deliverable.rs), a new id and sha256 at the same
      // number. Everything typed before is saved first, so a head that moves from here is the bar's.
      const sheetHead = () => hubRead(app.hub, "deliverables.get", { deliverable: w.files.xlsx.deliverable })?.head;
      const headAfter = async (was, what) => {
        for (const end = Date.now() + 15_000; ; await sleep(250)) {
          const head = sheetHead();
          if (head && head.id !== was.id && head.sha256 !== was.sha256) return head;
          assert.ok(Date.now() < end, `${what}: the hub's head did not move in 15 s: ${J({ was, head })}`);
        }
      };
      await app.until(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return !e.defaultPrevented; })()`, 15_000);
      const barRev = await rev();
      const barHeadBefore = sheetHead();
      assert.ok(barHeadBefore?.id && barHeadBefore.sha256, `the sheet's head in the hub: ${J(barHeadBefore)}`);
      const barTyped = String(5000 + (Date.now() % 900));
      assert.notEqual(barTyped, barBefore);
      await app.send("Input.insertText", { text: barTyped });
      const barHead = await headAfter(barHeadBefore, "the formula bar's pause");
      await sleep(400);
      assert.ok((await rev()) >= barRev, "the revision shown never goes back");
      assert.equal(await app.run(`document.activeElement === document.querySelector(${J(BAR)})`), true, "saved by the pause, the bar still focused");
      assert.notEqual(await shown(), cellBefore, "the pause's save reached the cell");
      assert.equal(await shown(), barTyped, "the cell shows the bar's words");
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await sleep(2_500);
      assert.equal(await barValue(), barBefore, "the bar shows what the cell held before its edit began");
      assert.equal(await shown(), cellBefore, "and the cell holds it again");
      await app.until(`(() => { const e = new Event("beforeunload", { cancelable: true }); dispatchEvent(e); return !e.defaultPrevented; })()`, 15_000);
      // What Escape put back is saved too, over the pause's save.
      await headAfter(barHead, "Escape's restore");
      assert.equal(await notices(), "", "nothing refused, nothing to restore");
    } finally {
      await app.close();
    }
  });
});
