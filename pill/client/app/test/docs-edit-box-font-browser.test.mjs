// A paragraph's edit box, measured in Chrome on a real hub and the built app (itm_01MABTGFQNYQR5X5GNFK708RG9): what
// `docs-edit-box-font.test.mjs` holds to the letter, here as a page really computes it.
//
//   - Desktop (1440×900, no finger): a Calibri 11pt paragraph's open box is set in the font and size its drawn words
//     are (never the page's Georgia); a 20pt line keeps its 20pt; a line with only its first word bold stays at normal
//     weight, one bold throughout is bold; an empty paragraph, and a new one made with Enter, take the document's body
//     font and size (11pt), an empty Heading 1 its style's size. The paragraph stands as tall open as drawn (within
//     2px): the 20pt line, a Heading 1 and the body; an empty one never below its floor.
//   - The toolbar while the box is open: a size on the first word alone leaves the box at the paragraph's size; a size
//     and a font on all of it are what the box opens in next, grown to fit its words.
//   - Words selected on the page (a size on all of a paragraph leaves them so, never selected again by the test): one
//     real click into them opens the box on that first click, its caret at the click; a real press on a button in the
//     page, and on a note's own marker (which selects its note), leaves them selected.
//   - Under a finger (a tablet upright, 834×1194, and a phone, 390×844): the box keeps the paragraph's font and its
//     size, the 11pt body as well as a 20pt line, and the paragraph its height.
//
//   CHROME=… node --test test/docs-edit-box-font-browser.test.mjs
//
// Skipped where there is no built hub or no browser, as the other suites measured in a page are.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { B, BOLD, DOCX, MAIN, PAPER, blockHeight, boxLook, drawnLook, fontDoc, isGeorgia, pageDrawn, pageState, pressAt } from "./docs-edit-box-font-probe.mjs";

const J = JSON.stringify;
const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "needs target/release/pill-hub and CHROME";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const px = (v) => parseFloat(v);

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

test("in Chrome: a paragraph's edit box is set in the paragraph's own font and size, on a desktop and under a finger", { skip, timeout: 600_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, hubRead, registerKept, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const bytes = await fontDoc();
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const title = `Edit box font ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    const key = (k, code, vk, modifiers = 0) =>
      app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
    const press = async (x, y) => {
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    };
    const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => {});
    const anyBox = J(`${PAPER} textarea.dlv-office-edit`);
    /** Every box put away (Escape leaves the words as they are), and the page drawn again. */
    const closeBox = async ({ drawn = true } = {}) => {
      for (let i = 0; i < 3 && (await app.run(`!!document.querySelector(${anyBox})`)); i++) {
        await key("Escape", "Escape", 27);
        await sleep(150);
      }
      if (await app.run(`!!document.querySelector(${anyBox})`)) await app.run(`(document.querySelector(${anyBox}).blur(), true)`);
      await app.until(`!document.querySelector(${anyBox})`, 10_000);
      // A part that added a paragraph moved the blocks after it: the file as first drawn is no longer there to wait for.
      if (drawn) await app.until(pageDrawn, 20_000).catch(async (e) => {
        throw new Error(`${String(e?.message ?? e).slice(0, 80)}… the page now: ${J(await app.run(pageState).catch(() => null))}`);
      });
    };
    let device = DEVICES[0];
    /**
     * A fresh copy of the file opened and drawn, so a part is not left what an earlier one did; `note`: words of a
     * paragraph a note is left on first, so the page draws that note's marker.
     */
    const freshDoc = async (label, { note = "" } = {}) => {
      const name = `Edit box font (${device.name} ${label}).docx`;
      const id = registerKept(app.hub, { project, thread, name, mime: DOCX, bytes });
      if (note) {
        const head = hubRead(app.hub, "deliverables.get", { deliverable: id }).head?.id;
        assert.ok(head, at0(`${name} has a head to leave a note on`));
        cmd(app.hub, "deliverable.note_add", { deliverable: id, revision: head, selector: { kind: "text", exact: note }, body: "Is this line meant to be bold?", send: true }, thread);
      }
      // The page on screen is marked first, so the wait is never answered by the file on its way out: a new page, or
      // (where the view keeps its page for the next file) the new file's name shown over it.
      await app.run(`(() => { const p = document.querySelector(${J(PAPER)}); if (p) p.dataset.leaving = "1"; return true; })()`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
      await app.until(`(!document.querySelector(${J(`${PAPER}[data-leaving]`)}) || !!document.querySelector(${J(MAIN)})?.textContent.includes(${J(name)})) && ${pageDrawn}`, 45_000);
      await settled();
      await app.until(pageDrawn, 20_000);
      await settled();
    };
    /**
     * Block `n`'s box opened by a press on its words; what it and the drawn words (before it opened) are set in, and the
     * block's height drawn and open.
     */
    const open = async (n, { drawnWait = true } = {}) => {
      await closeBox({ drawn: drawnWait });
      await settled();
      const drawn = await app.run(drawnLook(n));
      const was = await app.run(blockHeight(n));
      const at = await app.run(pressAt(n));
      assert.ok(at && !at.missing, `block ${n} is on screen (${J(at)})`);
      // Words a tool left selected on the page (after it set all of a paragraph) are let go first: a press on them is
      // the selection's, not the box's.
      await app.run(`(getSelection().removeAllRanges(), true)`);
      await press(at.x, at.y);
      const opened = await app.until(`!!${boxLook(n)}`, 4_000).then(() => true, () => false);
      if (!opened) {
        console.log(`# block ${n}: the first press opened no box; pressed again`);
        await app.run(`(getSelection().removeAllRanges(), true)`);
        await press(at.x, at.y);
        await app.until(`!!${boxLook(n)}`, 10_000);
      }
      await settled();
      return { drawn, box: await app.run(boxLook(n)), was, now: await app.run(blockHeight(n)) };
    };
    /** The block stands as tall open as drawn, within 2px (Review 1 P2-2: no jump as the box opens). */
    const sameHeight = (o, what) => assert.ok(Math.abs(o.now.h - o.was.h) <= 2, at0(`${what}: as tall open as drawn (${o.was.h} → ${o.now.h})`));
    let at0 = (what) => what;
    /** A press at the middle of what `sel` names (null where it is not on screen). */
    const pressOn = async (sel, what) => {
      const c = await app.run(`(() => { const e = ${sel}; if (!e || e.disabled) return null; const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
      assert.ok(c, at0(`${what} is there`));
      await press(c.x, c.y);
    };
    const TOOLS = `${MAIN} .dlv-office-tools`;
    const PLUS = `document.querySelector(${J(`${TOOLS} button[aria-label="Increase font size"]`)})`;
    const twinBox = `document.querySelector(${J(`${PAPER} [data-block="${B.twin}"] textarea`)})`;
    const twinRuns = `[...document.querySelectorAll(${J(`${PAPER} [data-block="${B.twin}"] [data-text] span`)})].filter((e) => e.textContent)`;
    /** All of the twin's words selected in its open box. */
    const selectAll = () => app.run(`(() => { const t = ${twinBox}; t.focus(); t.setSelectionRange(0, t.value.length); t.dispatchEvent(new Event("select")); return true; })()`);

    // Each part says what went wrong and the rest still run, so one run shows every fault.
    const faults = [];
    const part = async (name, fn) => {
      try {
        await fn();
      } catch (e) {
        faults.push(`${name}: ${String(e?.message ?? e).slice(0, 600)}`);
        console.log(`# FAULT ${name}: ${String(e?.message ?? e).slice(0, 600)}`);
        await closeBox({ drawn: false }).catch(() => {});
      }
    };

    for (device of DEVICES) {
      const at = (what) => `${device.name}: ${what}`;
      at0 = at;
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(localStorage.setItem("pill.theme", "light"), window.__leaving = true, true)`);
      await app.send("Page.reload", {});
      await app.until("typeof __pill !== 'undefined' && !window.__leaving && !!document.querySelector('.col, .main')", 30_000);
      await freshDoc("first");
      assert.equal(await app.run(`matchMedia("(pointer: coarse)").matches`), device.touch, at("the pointer is coarse only under a finger"));

      await part(at("body"), async () => {
        // The body paragraph: the drawn words' face and size, never Georgia.
        const body = await open(B.body);
        console.log(`# ${at(`body drawn ${J(body.drawn)} · box ${J(body.box)}`)}`);
        assert.ok(body.drawn && /Calibri/.test(body.drawn.family), at(`the body is drawn in Calibri (${body.drawn?.family})`));
        assert.equal(body.box.family, body.drawn.family, at("the box is set in the drawn words' font"));
        assert.ok(!isGeorgia(body.box.family), at(`never the page's Georgia (${body.box.family})`));
        // Under a finger too: words never grow, nor wrap anew, as they are tapped (index.html's `maximum-scale=1` keeps a
        // field under 16px from bringing iOS's zoom on focus).
        assert.equal(body.box.size, body.drawn.size, at("the box is the drawn words' size (11pt)"));
        assert.ok(body.box.height >= body.box.scroll - 1, at(`the box fits its words (${body.box.height} for ${body.box.scroll})`));
        console.log(`# ${at(`body height drawn ${body.was.h} · open ${body.now.h}`)}`);
        sameHeight(body, "the body paragraph");
      });

      await part(at("20pt line"), async () => {
        // A 20pt line keeps its size, under a finger too.
        const head = await open(B.head);
        assert.equal(head.box.family, head.drawn.family, at("the 20pt line's box keeps its font"));
        assert.equal(head.box.size, head.drawn.size, at(`the 20pt line's box keeps its size (${head.box.size} for ${head.drawn.size})`));
        assert.ok(px(head.box.size) > 16, at(`and is larger than 16px (${head.box.size})`));
        console.log(`# ${at(`20pt line height drawn ${head.was.h} · open ${head.now.h}`)}`);
        sameHeight(head, "the 20pt line");
      });

      await part(at("heading 1"), async () => {
        // A Heading 1 in its style's own look: the box keeps its face and size, and the line its height.
        const h1 = await open(B.h1);
        console.log(`# ${at(`heading 1 drawn ${J(h1.drawn)} ${h1.was.h} · box ${J(h1.box)} ${h1.now.h}`)}`);
        assert.equal(h1.box.family, h1.drawn.family, at("the heading's box keeps its font"));
        assert.equal(h1.box.size, h1.drawn.size, at(`the heading's box keeps its size (${h1.box.size} for ${h1.drawn.size})`));
        sameHeight(h1, "the Heading 1");
      });

      if (device.touch) continue;

      await part(at("weight"), async () => {
        // Weight: only a line bold throughout is bold in its box.
        const mixed = await open(B.mixed);
        assert.equal(mixed.box.weight, "400", at(`a bold first word leaves the box at normal weight (${mixed.box.weight})`));
        assert.equal(mixed.box.family, mixed.drawn.family, at("the bold lead-in line keeps its font"));
        const bold = await open(B.bold);
        assert.equal(bold.box.weight, "700", at(`a line bold throughout is bold in its box (${bold.box.weight})`));
      });

      await part(at("empty paragraph"), async () => {
        await freshDoc("empty paragraph");
        // An empty paragraph: the document's body font, never Georgia.
        const empty = await open(B.empty);
        console.log(`# ${at(`empty paragraph box ${J(empty.box)} · height drawn ${empty.was.h} · open ${empty.now.h}`)}`);
        assert.ok(/Calibri/.test(empty.box.family) && !isGeorgia(empty.box.family), at(`an empty paragraph's box takes the body font (${empty.box.family})`));
        assert.equal(empty.box.size, "14.6667px", at(`and the body size, 11pt (${empty.box.size})`));
        assert.ok(empty.now.h >= empty.was.h - 0.5, at(`an empty paragraph never falls below its floor (${empty.was.h} → ${empty.now.h})`));
        // An empty Heading 1: its style's size, never the body's 11pt.
        const emptyH1 = await open(B.emptyH1);
        console.log(`# ${at(`empty heading box ${J(emptyH1.box)} · its own ${emptyH1.was.size} · height drawn ${emptyH1.was.h} · open ${emptyH1.now.h}`)}`);
        assert.equal(emptyH1.box.size, emptyH1.was.size, at(`an empty heading's box is its style's size (${emptyH1.box.size} for ${emptyH1.was.size})`));
        assert.notEqual(emptyH1.box.size, "14.6667px", at("never the body's 11pt"));
        assert.ok(emptyH1.now.h >= emptyH1.was.h - 0.5, at(`an empty heading never falls below its floor (${emptyH1.was.h} → ${emptyH1.now.h})`));
      });

      await part(at("new paragraph"), async () => {
        await freshDoc("new paragraph");
        // A new paragraph made with Enter at the end of the body: the body font too.
        await open(B.body);
        await app.run(`(() => { const t = document.querySelector(${J(`${PAPER} [data-block="${B.body}"] textarea`)}); t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
        await key("Enter", "Enter", 13);
        await app.until(`(() => { const t = document.querySelector(${anyBox}); return !!t && t.value === "" && t.closest("[data-block]")?.dataset.block !== ${J(String(B.body))}; })()`, 15_000);
        await settled();
        const fresh = await app.run(`(() => { const t = document.querySelector(${anyBox}); const s = getComputedStyle(t); return { block: t.closest("[data-block]").dataset.block, family: s.fontFamily, size: s.fontSize }; })()`);
        console.log(`# ${at(`new paragraph ${J(fresh)}`)}`);
        assert.ok(/Calibri/.test(fresh.family) && !isGeorgia(fresh.family), at(`a new paragraph's box takes the body font (${fresh.family})`));
        assert.equal(fresh.size, "14.6667px", at(`and the body size, 11pt (${fresh.size})`));
        await closeBox({ drawn: false });
      });

      await part(at("size on the first word"), async () => {
        await freshDoc("size on the first word");
        // A caret in the first word ("The"): Increase font size sets that word alone, so the box stays at the size most
        // of the paragraph has (Review 1 P2-1), and is open again at once for typing on.
        const before = (await open(B.twin)).box;
        await app.run(`(() => { const t = ${twinBox}; t.focus(); t.setSelectionRange(1, 1); t.dispatchEvent(new Event("select")); return true; })()`);
        await pressOn(PLUS, "Increase font size");
        await app.until(`document.querySelector(${J(`${TOOLS} .dlv-docs-sizebox`)})?.getAttribute("aria-label") === "Font size: 12"`, 15_000);
        await app.until(`!!${twinBox}`, 10_000);
        await settled();
        await sleep(300);
        const after = await app.run(boxLook(B.twin));
        console.log(`# ${at(`size on the first word: box ${before.size} → ${after.size}, ${after.height}px (scroll ${after.scroll})`)}`);
        assert.equal(after.size, before.size, at(`the box keeps the paragraph's size (${before.size} → ${after.size})`));
        assert.ok(after.height >= after.scroll - 1, at(`with none of its words cut off (${after.height} for ${after.scroll})`));
        await closeBox();
      });

      await part(at("size on all of it"), async () => {
        await freshDoc("size on all of it");
        // All of it selected in the box: Increase font size sets it all at 12pt; the box opens in it, grown to fit.
        const before = await open(B.twin);
        await selectAll();
        await pressOn(PLUS, "Increase font size");
        await app.until(`(() => { const r = ${twinRuns}; return r.length > 0 && r.every((e) => getComputedStyle(e).fontSize === "16px"); })()`, 20_000);
        const after = await open(B.twin);
        console.log(`# ${at(`size on all of it: box ${before.box.size} ${before.box.height}px → ${after.box.size} ${after.box.height}px (scroll ${after.box.scroll}) · height drawn ${after.was.h} · open ${after.now.h}`)}`);
        assert.equal(after.box.size, "16px", at(`the box takes the new size (${before.box.size} → ${after.box.size})`));
        assert.equal(after.box.size, after.drawn.size, at("the drawn words' size"));
        assert.ok(after.box.height > before.box.height, at(`and grows (${before.box.height} → ${after.box.height})`));
        assert.ok(after.box.height >= after.box.scroll - 1, at(`with none of its words cut off (${after.box.height} for ${after.box.scroll})`));
        sameHeight(after, "the paragraph set at 12pt");
        await closeBox();
      });

      await part(at("font on all of it"), async () => {
        await freshDoc("font on all of it");
        // All of it selected in the box: a font from the toolbar's menu; the box opens in it, its words fitting.
        await open(B.twin);
        await selectAll();
        await pressOn(`document.querySelector(${J(`${TOOLS} .dlv-docs-font`)})`, "the Font menu");
        const item = `[...document.querySelectorAll(".dlv-docs-fonts .dlv-docs-font-item")].find((e) => e.textContent.trim() === "Courier New")`;
        await app.until(`!!(${item})`, 10_000);
        await pressOn(item, "Courier New in the Font menu");
        await app.until(`(() => { const r = ${twinRuns}; return r.length > 0 && r.every((e) => /Courier New/.test(getComputedStyle(e).fontFamily)); })()`, 20_000);
        const after = await open(B.twin);
        console.log(`# ${at(`font on all of it: drawn ${J(after.drawn)} · box ${J(after.box)}`)}`);
        assert.ok(/Courier New/.test(after.box.family), at(`the box takes the new font (${after.box.family})`));
        assert.equal(after.box.family, after.drawn.family, at("the drawn words' font"));
        assert.ok(after.box.height >= after.box.scroll - 1, at(`with none of its words cut off (${after.box.height} for ${after.box.scroll})`));
        await closeBox();
      });

      await part(at("click into selected words"), async () => {
        await freshDoc("click into selected words");
        // A toolbar format on all of a paragraph leaves its words selected on the page (Review 2 note 4): a single real
        // click into them opens the box on that first click, its caret where the click landed.
        await open(B.twin);
        await selectAll();
        await pressOn(PLUS, "Increase font size");
        await app.until(`(() => { const r = ${twinRuns}; return r.length > 0 && r.every((e) => getComputedStyle(e).fontSize === "16px"); })()`, 20_000);
        await app.until(`!document.querySelector(${anyBox})`, 10_000);
        await settled();
        const onTwin = `(() => { const s = getSelection(); const t = document.querySelector(${J(`${PAPER} [data-block="${B.twin}"] [data-text]`)}); return !!t && !!s && s.rangeCount > 0 && !s.isCollapsed && t.contains(s.getRangeAt(0).startContainer) && t.contains(s.getRangeAt(0).endContainer); })()`;
        // The format's own reselection, never one the test makes: were it to let go, this part says so (Review 1 R2).
        const kept = await app.until(onTwin, 5_000).then(() => true, () => false);
        assert.ok(kept, at("the format leaves the twin's words selected on the page before the click"));
        // A point inside the selected words (the 40th character), and the caret offset the page has under it.
        const point = await app.run(`(() => {
          const t = document.querySelector(${J(`${PAPER} [data-block="${B.twin}"] [data-text]`)});
          t.scrollIntoView({ block: "center" });
          const w = document.createTreeWalker(t, NodeFilter.SHOW_TEXT);
          let left = 40;
          for (let n = w.nextNode(); n; n = w.nextNode()) {
            if (left < n.data.length) {
              const r = document.createRange();
              r.setStart(n, left);
              r.setEnd(n, left + 1);
              const b = r.getBoundingClientRect();
              const x = b.left + 1, y = b.top + b.height / 2;
              const p = document.caretPositionFromPoint(x, y);
              const pre = document.createRange();
              pre.setStart(t, 0);
              pre.setEnd(p.offsetNode, p.offset);
              return { x, y, offset: pre.toString().length };
            }
            left -= n.data.length;
          }
          return null;
        })()`);
        assert.ok(point, at("a point inside the twin's words"));
        await press(point.x, point.y);
        const first = await app.until(`!!${boxLook(B.twin)}`, 4_000).then(() => true, () => false);
        assert.ok(first, at("the first click into the selected words opens the box"));
        const caret = await app.run(`(() => { const t = ${twinBox}; return t ? { from: t.selectionStart, to: t.selectionEnd } : null; })()`);
        console.log(`# ${at(`click into selected words: expected caret ${point.offset} · box ${J(caret)}`)}`);
        assert.deepEqual(caret, { from: point.offset, to: point.offset }, at("the caret is where the click landed"));
        await closeBox();
      });

      await part(at("selected words kept on a button press"), async () => {
        // A note on the all-bold line, so the page draws its marker (a real `.dlv-marker`, which selects its note).
        await freshDoc("selected words kept on a button press", { note: BOLD.slice(0, 31) });
        // Words selected on the page, then a real press on something in the page that keeps its own clicks (a button,
        // as a note's marker or a table's Pages button is): the words stay selected (Review 1 P2-1), never collapsed into
        // the button's own text while the page still says they are selected.
        await closeBox();
        const MARKER = `document.querySelector(${J(`${PAPER} [data-block="${B.bold}"] .dlv-marker`)})`;
        await app.until(`!!${MARKER}`, 20_000);
        const selectBody = () =>
          app.run(`(() => {
            const t = document.querySelector(${J(`${PAPER} [data-block="${B.body}"] [data-text]`)});
            t.scrollIntoView({ block: "center" });
            const r = document.createRange();
            r.selectNodeContents(t);
            getSelection().removeAllRanges();
            getSelection().addRange(r);
            return getSelection().toString();
          })()`);
        /** The body's words selected, then a real press on what `sel` names (on screen, nothing over it): they stay selected. */
        const keptOn = async (sel, what) => {
          const words = await selectBody();
          assert.ok(words.length > 40, at(`the body's words are selected (${words.length} characters)`));
          const c = await app.run(`(() => {
            const e = ${sel};
            if (!e || e.disabled) return null;
            e.scrollIntoView({ block: "nearest" });
            const r = e.getBoundingClientRect();
            const x = r.left + r.width / 2, y = r.top + r.height / 2;
            return r.width > 0 ? { x, y, hit: e.contains(document.elementFromPoint(x, y)) } : null;
          })()`);
          assert.ok(c && c.hit, at(`${what} is on screen, under the press (${J(c)})`));
          await press(c.x, c.y);
          await sleep(200);
          const after = await app.run(`(() => { const s = getSelection(); const e = ${sel}; return { collapsed: s.isCollapsed, text: s.toString(), inButton: !!e && !!s.anchorNode && e.contains(s.anchorNode) }; })()`);
          console.log(`# ${at(`after the press on ${what} ${J({ ...after, text: after.text.length })}`)}`);
          assert.equal(after.inButton, false, at(`${what}: the selection never moves into it`));
          assert.equal(after.collapsed, false, at(`${what}: the words stay selected`));
          assert.equal(after.text, words, at(`${what}: the same words`));
          assert.equal(await app.run(`!!document.querySelector(${anyBox})`), false, at(`${what}: no box opens`));
        };
        try {
          await app.run(`(() => {
            const b = document.createElement("button");
            b.type = "button";
            b.className = "dlv-probe-guarded";
            b.textContent = "Guarded";
            b.style.cssText = "position:fixed;left:24px;bottom:24px;z-index:2147483647;padding:8px 16px";
            document.querySelector(${J(PAPER)}).appendChild(b);
            return true;
          })()`);
          await keptOn(`document.querySelector(".dlv-probe-guarded")`, "a button in the page");
          await keptOn(MARKER, "the note's marker");
          // The press reached the marker as a click does: its note is the one selected.
          await app.until(`!!${MARKER}?.classList.contains("is-selected")`, 10_000);
        } finally {
          await app.run(`(document.querySelector(".dlv-probe-guarded")?.remove(), getSelection().removeAllRanges(), true)`);
        }
      });
    }
    assert.deepEqual(faults, [], `faults:\n${faults.join("\n")}`);
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});
