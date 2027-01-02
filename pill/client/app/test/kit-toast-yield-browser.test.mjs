// The toast deck steps aside for a menu or a list it would cover, and only for those (itm_01MAF5TQCR77VAT3DW80KQHBQ6,
// Review 1 `waves/reviews #52502`, Step 3 `waves/active #52448`), pressed in a real page on the demo hub:
//
// - P2-3: a modal dialog or sheet (`[role=dialog][aria-modal=true]`, `[role=alertdialog]`) keeps the deck over it, even
//   with a list drawn in it (Go to, Search, a phone's Start in: K19, P1-3); a popover that is a menu or a list, or holds
//   one with no modal around it, steps the deck aside where it meets a card, and gives it back as it closes.
// - P2-1: a menu drawn on the page with no popover (the context menu, `yieldToMenu`) steps it aside too.
//   So do its submenu, the menu itself standing clear of the deck, and the PDF view's zoom presets in a narrow window.
// - P2-2: a toast raised while a menu is already open where the deck lands steps aside once its move reaches the menu.
//   So does one landing on a menu row the pointer already rests on.
// - P2-A (Review 2, `waves/reviews #53783`): a menu clear of the deck at rest leaves it be while a pointer moves over the
//   toasts and fans them out over the menu: decided on the deck at rest, never on the fan, so it never flickers.
// - M1: stepped aside, ⌘Z / Ctrl+Z is not the hidden toast's Undo; given back, it is.
// - M2: the last toast taken down while stepped aside and another raised in the same frame: its time is held still.
// - Design polish: a menu nearer than 10px steps it aside too (the strip under the deck would take its first row's
//   presses); given back, it takes no press until it is seen, so a double press on a row is never the toast's button;
//   one menu closed at the press that opens the next never flashes it.
// - m1 (Review 3, `waves/reviews #53998`): the front toast taken down from a fanned deck never blinks it for a menu the
//   deck at rest is clear of.
// - An open menu taken off the page with what drew it, never closed first (a file's More, its screen left): the browser
//   fires no closing `toggle` for it, and the deck is given back all the same, its time running again.
//
// Runs on a real hub and a headless Chrome (CHROME=…).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { seedShowcase } from "../demo/deliverables-showcase.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

const ready = (app) => app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 30_000);
/** Every card standing still: drawn, not entering, no transition running. */
const STILL = `(() => { const els = [...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])')]; return els.length > 0 && els.every((e) => !e.dataset.entering && !e.getAnimations({ subtree: true }).length); })()`;
/** The deck as a person meets it: stepped aside or not, seen or not, reached or not. */
const DECK = `(() => { const st = document.querySelector(".u-toast-stack"); return st ? { yield: st.dataset.yield ?? null, visibility: getComputedStyle(st).visibility, inert: st.inert } : null; })()`;
const STEPPED_ASIDE = `(() => { const st = document.querySelector(".u-toast-stack"); return !!st && st.dataset.yield === "1" && getComputedStyle(st).visibility === "hidden"; })()`;
const BACK = `(() => { const st = document.querySelector(".u-toast-stack"); return !!st && !st.dataset.yield && getComputedStyle(st).visibility === "visible"; })()`;
const FRONT = `(() => { const c = document.querySelector('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-card'); if (!c) return null; const b = c.getBoundingClientRect(); return { left: b.left, top: b.top, right: b.right, bottom: b.bottom }; })()`;
/** Whether every row `sel` finds is the one pressed at its middle. */
const ROWS_ON_TOP = (sel) =>
  `(() => { const rows = [...document.querySelectorAll(${J(sel)})]; return { n: rows.length, top: rows.filter((r) => { const b = r.getBoundingClientRect(); const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return !!at && r.contains(at); }).length }; })()`;

/**
 * A popup as the library draws one: a manual popover host in the top layer, at a box, holding what `kind` says:
 * `modal` a modal dialog with a list in it (`Dialog`, `Sheet`), `alert` an alert dialog with a list (`Confirm`),
 * `listbox` a non-modal popover holding a list, `menu` a popover that is a menu.
 */
const POPUP = `window.__popup = (id, kind, box) => {
  document.getElementById(id)?.remove();
  const host = document.createElement("div");
  host.id = id;
  host.setAttribute("popover", "manual");
  host.style.cssText = "position:fixed;inset:auto;margin:0;padding:0;border:0;overflow:hidden;background:#3a3a40;left:" + box.left + "px;top:" + box.top + "px;width:" + box.width + "px;height:" + box.height + "px";
  let list = host;
  if (kind === "menu") host.setAttribute("role", "menu");
  else {
    const c = document.createElement("div");
    c.setAttribute("role", kind === "alert" ? "alertdialog" : "dialog");
    if (kind === "modal") c.setAttribute("aria-modal", "true");
    list = document.createElement("div");
    list.setAttribute("role", "listbox");
    c.append(list);
    host.append(c);
  }
  for (let i = 0; i < 5; i++) {
    const r = document.createElement("div");
    r.className = "ty-row";
    r.setAttribute("role", kind === "menu" ? "menuitem" : "option");
    r.textContent = "Row " + (i + 1);
    r.style.cssText = "height:32px;line-height:32px;padding:0 12px;color:#fff";
    list.append(r);
  }
  document.body.append(host);
  host.showPopover();
  return true;
};
true`;
const close = (id) => `(() => { const el = document.getElementById(${J(id)}); if (el) { el.hidePopover(); el.remove(); } return true; })()`;

/** A toast with an Undo that counts its presses (`__undone`), its time long or as given. */
const UNDO_TOAST = (id, duration = 600_000) =>
  `(__pill.toast({ id: ${J(id)}, text: "Dismissed “Ship the deck”", icon: "i-ask", duration: ${duration}, actions: [{ label: "Undo", undo: true, run: () => { window.__undone = (window.__undone ?? 0) + 1; } }] }), true)`;

async function ctrlZ(app) {
  await app.run(`(document.activeElement instanceof HTMLElement && document.activeElement !== document.body && document.activeElement.blur(), true)`);
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90 });
  await sleep(150);
}
/** A real pointer moved there. */
const moveTo = (app, x, y) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
/** Counts the deck's steps aside and back from here on (`__flips`). */
const COUNT_FLIPS = `(() => { window.__flips = 0; window.__flipsSeen?.disconnect(); window.__flipsSeen = new MutationObserver((l) => { window.__flips += l.length; }); window.__flipsSeen.observe(document.querySelector(".u-toast-stack"), { attributes: true, attributeFilter: ["data-yield"] }); return true; })()`;
async function escape(app) {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
}

test("the deck steps aside for a menu or a list it covers, never for a modal dialog or sheet; ⌘Z and its time follow", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(600);
    await app.run(POPUP);
    await app.run(UNDO_TOAST("ty-undo"));
    await app.until(STILL, 10_000);
    await sleep(300);
    const card = await app.run(FRONT);
    assert.ok(card, "the toast is drawn");
    console.log(`card: ${J(card)}`);
    // Every popup below meets the card: from 40px left of it, past its foot.
    const over = { left: Math.round(card.left - 40), top: Math.round(card.top + 6), width: 240, height: 200 };
    await app.run(`(window.__flips = 0, new MutationObserver(() => window.__flips++).observe(document.querySelector(".u-toast-stack"), { attributes: true, attributeFilter: ["data-yield"] }), true)`);

    // ── P2-3: a modal dialog and an alert dialog, each with a list in it, keep the deck over them ───────────────────
    for (const kind of ["modal", "alert"]) {
      step(`a ${kind} dialog holding a list, over the card`);
      await app.run(`__popup("ty-pop", ${J(kind)}, ${J(over)})`);
      await sleep(500);
      const deck = await app.run(DECK);
      console.log(`  ${kind}: ${J(deck)}`);
      assert.deepEqual(deck, { yield: null, visibility: "visible", inert: false }, `a ${kind} dialog keeps the deck over it (K19, P1-3): ${J(deck)}`);
      await app.run(close("ty-pop"));
    }
    assert.equal(await app.run(`window.__flips`), 0, "never stepped aside for a modal");

    // ── P2-3 (b): a popover that holds a list, or is a menu, steps it aside where it meets a card ───────────────────
    for (const kind of ["listbox", "menu"]) {
      step(`a non-modal popover ${kind}, over the card`);
      await app.run(`(window.__flips = 0, true)`);
      await app.run(`__popup("ty-pop", ${J(kind)}, ${J(over)})`);
      await app.until(STEPPED_ASIDE, 3_000);
      await sleep(200);
      const deck = await app.run(DECK);
      const rows = await app.run(ROWS_ON_TOP("#ty-pop .ty-row"));
      console.log(`  ${kind}: ${J({ deck, rows })}`);
      assert.deepEqual(deck, { yield: "1", visibility: "hidden", inert: true }, `stepped aside, unseen and out of Tab's reach: ${J(deck)}`);
      assert.equal(rows.top, rows.n, `every row is the one pressed: ${J(rows)}`);
      if (kind === "listbox") {
        // M1: the hidden toast's Undo is not ⌘Z's while it is stepped aside.
        step("M1: Ctrl+Z while stepped aside");
        await ctrlZ(app);
        assert.equal(await app.run(`window.__undone ?? 0`), 0, "⌘Z pressed no Undo unseen");
        assert.equal(await app.run(`!!document.querySelector('.u-toast-item[data-toast="ty-undo"]:not([data-leaving])')`), true, "the toast is still up");
      }
      await app.run(close("ty-pop"));
      await app.until(BACK, 3_000);
      assert.equal(await app.run(`window.__flips`), 2, "stepped aside once, given back once: no flicker");
    }

    step("a popover menu clear of the deck: the deck stays");
    await app.run(`__popup("ty-pop", "menu", ${J({ left: 40, top: 200, width: 240, height: 200 })})`);
    await sleep(500);
    assert.deepEqual(await app.run(DECK), { yield: null, visibility: "visible", inert: false }, "a menu that meets no card leaves the deck be");
    await app.run(close("ty-pop"));

    // ── P2-1: the context menu, drawn with no popover, steps the deck aside where it opens over it ───────────────────
    step("the context menu opened over the card");
    const target = await app.run(`(() => {
      const el = document.querySelector('li.trw[data-row-id], li.swr[data-row-id], [data-thread-id], button[data-project], [data-entity][data-kind], [data-deliverable]');
      if (!el) return null;
      el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: ${over.left}, clientY: ${over.top} }));
      return el.tagName + "." + String(el.className).slice(0, 40);
    })()`);
    assert.ok(target, "a target with a context menu is on the page");
    await app.until(`!!document.querySelector('.cxm[role=menu]')`, 5_000);
    await app.until(STEPPED_ASIDE, 3_000);
    await sleep(200);
    const cx = await app.run(`(() => { const m = document.querySelector('.cxm[role=menu]').getBoundingClientRect(); return { left: Math.round(m.left), top: Math.round(m.top), right: Math.round(m.right), bottom: Math.round(m.bottom) }; })()`);
    const cxRows = await app.run(ROWS_ON_TOP(".cxm[role=menu] .cxm-i"));
    console.log(`  context menu on ${target}: ${J({ cx, cxRows, deck: await app.run(DECK) })}`);
    assert.ok(cx.left < card.right && card.left < cx.right && cx.top < card.bottom && card.top < cx.bottom, `the menu opens over the card: ${J({ cx, card })}`);
    assert.ok(cxRows.n >= 2 && cxRows.top === cxRows.n, `every row of the context menu is the one pressed: ${J(cxRows)}`);
    assert.equal(await app.run(`document.querySelector(".u-toast-stack").inert`), true);
    await escape(app);
    await app.until(`!document.querySelector('.cxm[role=menu]')`, 5_000);
    await app.until(BACK, 3_000);

    // M1 (b): given back, ⌘Z is the toast's Undo again.
    step("M1: Ctrl+Z with the deck given back");
    await ctrlZ(app);
    await app.until(`(window.__undone ?? 0) === 1`, 3_000);

    // ── M2: the last toast down while stepped aside, another raised in the same frame: its time is held ─────────────
    step("M2: the last toast taken down and another raised in the same frame, stepped aside");
    await app.run(`(__pill.toasts.dismissAll(), true)`);
    await sleep(600);
    await app.run(UNDO_TOAST("ty-a"));
    await app.until(STILL, 10_000);
    await sleep(300);
    const a = await app.run(FRONT);
    await app.run(`__popup("ty-pop", "listbox", ${J({ left: Math.round(a.left - 40), top: Math.round(a.top + 6), width: 240, height: 200 })})`);
    await app.until(STEPPED_ASIDE, 3_000);
    // A 1.5s toast raised in the frame the last one goes: unseen behind the menu, it must keep its time.
    await app.run(`(() => { document.querySelector('.u-toast-item[data-toast="ty-a"] .u-toast-x')?.click(); __pill.toast({ id: "ty-b", text: "Saved", duration: 1500 }); return true; })()`);
    await sleep(3_000);
    const held = await app.run(`({ up: !!document.querySelector('.u-toast-item[data-toast="ty-b"]:not([data-leaving])'), deck: ${DECK} })`);
    console.log(`  M2: ${J(held)}`);
    assert.equal(held.up, true, `the toast raised behind the menu kept its time: ${J(held)}`);
    assert.equal(held.deck.yield, "1", "still stepped aside");
    await app.run(close("ty-pop"));
    await app.until(BACK, 3_000);
    // Given back, its time runs out.
    await app.until(`!document.querySelector('.u-toast-item[data-toast="ty-b"]:not([data-leaving])')`, 8_000);
  } finally {
    await app.close();
  }
});

test("an open menu taken off the page without closing gives the deck back, and its time", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(600);
    await app.run(POPUP);
    for (const gone of ["menu", "screen"]) {
      step(gone === "menu" ? "the open menu itself removed" : "the screen the open menu hangs in removed");
      await app.run(UNDO_TOAST("ty-a"));
      await app.until(STILL, 10_000);
      await sleep(300);
      const a = await app.run(FRONT);
      await app.run(`__popup("ty-pop", "menu", ${J({ left: Math.round(a.left - 40), top: Math.round(a.top + 6), width: 240, height: 200 })})`);
      if (gone === "screen") {
        // Moved into a screen of its own (a move closes a popover), and opened there.
        await app.run(`(() => { const s = document.createElement("section"); s.id = "ty-screen"; const el = document.getElementById("ty-pop"); document.body.append(s); s.append(el); el.showPopover(); return true; })()`);
      }
      await app.until(STEPPED_ASIDE, 3_000);
      // A 1.5s toast in place of the long one: held while the deck is aside, so it goes only once its time is given back.
      await app.run(`(() => { document.querySelector('.u-toast-item[data-toast="ty-a"] .u-toast-x')?.click(); __pill.toast({ id: "ty-b", text: "Saved", duration: 1500 }); return true; })()`);
      await sleep(2_500);
      const held = await app.run(`({ up: !!document.querySelector('.u-toast-item[data-toast="ty-b"]:not([data-leaving])'), deck: ${DECK} })`);
      assert.deepEqual(held, { up: true, deck: { yield: "1", visibility: "hidden", inert: true } }, `aside, its time held: ${J(held)}`);
      // No `hidePopover()`: only the element goes. What the page is told of it, and the frames till the deck is back.
      await app.run(`(() => {
        const st = document.querySelector(".u-toast-stack");
        const g = (window.__gone = { toggles: 0, frames: 0, atOnce: null });
        document.addEventListener("toggle", (e) => { if (e.target.id === "ty-pop") g.toggles++; }, true);
        document.getElementById(${J(gone === "menu" ? "ty-pop" : "ty-screen")}).remove();
        g.atOnce = st.inert;
        const read = () => { if (!st.inert) return; g.frames++; requestAnimationFrame(read); };
        requestAnimationFrame(read);
        return true;
      })()`);
      await app.until(BACK, 3_000).catch(async (e) => {
        throw new Error(`the deck was never given back: ${J(await app.run(`({ gone: window.__gone, deck: ${DECK} })`))}\n${e.message}`);
      });
      const seen = await app.run(`({ gone: window.__gone, deck: ${DECK} })`);
      console.log(`  ${gone}: ${J(seen)}`);
      assert.equal(seen.gone.toggles, 0, "the browser says nothing of a menu removed while open");
      assert.deepEqual(seen.deck, { yield: null, visibility: "visible", inert: false }, `given back: ${J(seen)}`);
      await app.until(`!document.querySelector('.u-toast-item[data-toast="ty-b"]:not([data-leaving])')`, 8_000);
      await app.run(`(document.getElementById("ty-screen")?.remove(), true)`);
      await sleep(600);
    }
  } finally {
    await app.close();
  }
});

test("P2-2: a toast that stays, raised while a menu is open where the deck lands, steps aside once its move reaches it", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(600);
    await app.run(POPUP);
    // Where "Update ready" stands once its move is done (below the bar), measured first, then taken down.
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(STILL, 10_000);
    await sleep(400);
    const landed = await app.run(FRONT);
    await app.run(`(__pill.showUpdate(null), __pill.toasts.dismissAll(), true)`);
    await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
    await sleep(300);
    // A menu opened first, over the lower half of where the card lands; the toast raised second.
    const box = { left: Math.round(landed.left + 20), top: Math.round((landed.top + landed.bottom) / 2), width: 240, height: 220 };
    console.log(`landed: ${J(landed)} menu: ${J(box)}`);
    await app.run(`__popup("ty-pop", "menu", ${J(box)})`);
    await sleep(300);
    await app.run(`(() => { window.__flips = 0; new MutationObserver(() => window.__flips++).observe(document.querySelector(".u-toast-stack"), { attributes: true, attributeFilter: ["data-yield"] }); return true; })()`);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(`!!document.querySelector('.u-toast-card[data-update=ready]')`, 10_000);
    await app.until(STEPPED_ASIDE, 2_000);
    await sleep(500);
    const deck = await app.run(DECK);
    const rows = await app.run(ROWS_ON_TOP("#ty-pop .ty-row"));
    const flips = await app.run(`window.__flips`);
    console.log(`  reverse order: ${J({ deck, rows, flips })}`);
    assert.deepEqual(deck, { yield: "1", visibility: "hidden", inert: true }, `stepped aside once it lands on the menu: ${J(deck)}`);
    assert.equal(rows.top, rows.n, `every row is the one pressed: ${J(rows)}`);
    assert.equal(flips, 1, "stepped aside once and stayed so");
    await app.run(close("ty-pop"));
    await app.until(BACK, 3_000);
    await app.run(`(__pill.showUpdate(null), true)`);
  } finally {
    await app.close();
  }
});

test("P2-2: a toast that stays, landing on the menu row the pointer rests on, steps aside", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(600);
    await app.run(POPUP);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(STILL, 10_000);
    await sleep(400);
    const landed = await app.run(FRONT);
    await app.run(`(__pill.showUpdate(null), __pill.toasts.dismissAll(), true)`);
    await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
    await sleep(300);
    // The menu open first, the pointer at rest on its first row, inside where the card lands.
    const box = { left: Math.round(landed.left + 20), top: Math.round(landed.top + 8), width: 240, height: 200 };
    const at = { x: box.left + 60, y: box.top + 16 };
    assert.ok(at.x > landed.left && at.x < landed.right && at.y > landed.top && at.y < landed.bottom, `the pointer rests where the card lands: ${J({ at, landed })}`);
    await app.run(`__popup("ty-pop", "menu", ${J(box)})`);
    await sleep(300);
    await moveTo(app, at.x - 4, at.y);
    await moveTo(app, at.x, at.y);
    assert.equal(await app.run(`!!document.elementFromPoint(${at.x}, ${at.y})?.closest("#ty-pop .ty-row")`), true, "on a row of the menu");
    await app.run(COUNT_FLIPS);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(`!!document.querySelector('.u-toast-card[data-update=ready]')`, 10_000);
    await app.until(STEPPED_ASIDE, 2_000);
    await sleep(800);
    const deck = await app.run(DECK);
    const rows = await app.run(ROWS_ON_TOP("#ty-pop .ty-row"));
    const flips = await app.run(`window.__flips`);
    console.log(`  pointer at rest on a row: ${J({ at, deck, rows, flips })}`);
    assert.deepEqual(deck, { yield: "1", visibility: "hidden", inert: true }, `stepped aside under the resting pointer: ${J(deck)}`);
    assert.ok(rows.n === 5 && rows.top === rows.n, `every row is the one pressed: ${J(rows)}`);
    assert.equal(flips, 1, "stepped aside once and stayed so");
    await app.run(close("ty-pop"));
    await app.until(BACK, 3_000);
    await app.run(`(__pill.showUpdate(null), true)`);
  } finally {
    await app.close();
  }
});

/** Whether any card drawn (fanned out or not) meets what `sel` finds, and whether the deck is fanned out. */
const FANNED = (sel) => `(() => {
  const m = document.querySelector(${J(sel)}).getBoundingClientRect();
  const cards = [...document.querySelectorAll(".u-toasts .u-toast-item:not([data-leaving], [data-tucked])")].map((e) => e.getBoundingClientRect());
  return { fan: document.querySelector(".u-toast-stack").dataset.expanded === "1", met: cards.some((c) => c.left < m.right && m.left < c.right && c.top < m.bottom && m.top < c.bottom) };
})()`;

test("P2-A: a pointer moving over two or three toasts, a menu just below the deck at rest, never makes it flicker", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(600);
    await app.run(POPUP);
    // `gap`: from the foot of the deck at rest (each card behind shows 10px) to the menu's top. Under 0, it meets it.
    for (const { n, gap, aside } of [
      { n: 2, gap: 12, aside: false },
      { n: 3, gap: 12, aside: false },
      { n: 3, gap: 40, aside: false },
      { n: 2, gap: -6, aside: true },
      // Clear of the cards, but under the strip that still holds the pointer (Design polish).
      { n: 1, gap: 6, aside: true },
      { n: 2, gap: 6, aside: true },
    ]) {
      step(`${n} toasts, a menu ${gap}px below the deck at rest`);
      await moveTo(app, 500, 800);
      for (let i = 0; i < n; i++) await app.run(UNDO_TOAST(`ty-${i}`));
      await app.until(`document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])').length === ${n} && ${STILL}`, 10_000);
      await sleep(400);
      const card = await app.run(FRONT);
      const foot = card.bottom + (n - 1) * 10;
      await app.run(COUNT_FLIPS);
      await app.run(`__popup("ty-pop", "menu", ${J({ left: Math.round(card.left + 40), top: Math.round(foot + gap), width: 240, height: 200 })})`);
      await sleep(500);
      const seen = { fan: 0, met: 0, reads: 0 };
      const until = Date.now() + 2_500;
      for (let i = 0; Date.now() < until; i++) {
        // Over the front card's words, 40 to 180px in, never on a button.
        await moveTo(app, Math.round(card.left + 40 + (i % 15) * 10), Math.round((card.top + card.bottom) / 2 + (i % 3) - 1));
        await sleep(25);
        const now = await app.run(FANNED("#ty-pop"));
        seen.reads++;
        if (now.fan) seen.fan++;
        if (now.met) seen.met++;
      }
      const flips = await app.run(`window.__flips`);
      const deck = await app.run(DECK);
      console.log(`  ${J({ n, gap, flips, deck, seen })}`);
      if (aside) {
        assert.equal(flips, 1, `it meets the deck at rest: stepped aside once and stayed so: ${J({ flips, seen })}`);
        assert.deepEqual(deck, { yield: "1", visibility: "hidden", inert: true }, J(deck));
        const first = await app.run(`(() => { const b = document.querySelector("#ty-pop .ty-row").getBoundingClientRect(); const at = document.elementFromPoint(b.left + b.width / 2, b.top + 1); return !!at?.closest("#ty-pop .ty-row"); })()`);
        assert.equal(first, true, "the menu's first row is pressed from its first pixel");
      } else {
        assert.ok(seen.fan > 0 && seen.met > 0, `the pointer fans the deck out over the menu: ${J(seen)}`);
        assert.equal(flips, 0, `never stepped aside for its own fan: ${J({ flips, seen })}`);
        assert.deepEqual(deck, { yield: null, visibility: "visible", inert: false }, J(deck));
      }
      await app.run(close("ty-pop"));
      await app.until(BACK, 3_000);
      await moveTo(app, 500, 800);
      await app.run(`(__pill.toasts.dismissAll(), true)`);
      await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
    }

    // The front one of a fanned deck taken down at its ×, a menu just below the deck at rest: the next becomes the front
    // while it still stands where it was fanned to, over the menu. The deck at rest is clear of it, so it never blinks.
    step("m1: the front toast of a fanned deck taken down, a menu 12px below the deck at rest");
    for (let i = 0; i < 2; i++) await app.run(UNDO_TOAST(`ty-${i}`));
    await app.until(`document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])').length === 2 && ${STILL}`, 10_000);
    await sleep(400);
    const front = await app.run(FRONT);
    await app.run(`__popup("ty-pop", "menu", ${J({ left: Math.round(front.left + 40), top: Math.round(front.bottom + 10 + 12), width: 240, height: 200 })})`);
    await sleep(300);
    const x = await app.run(`(() => { const b = document.querySelector('.u-toast-item[data-index="0"]:not([data-leaving]) .u-toast-x').getBoundingClientRect(); return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) }; })()`);
    await moveTo(app, x.x - 3, x.y);
    await moveTo(app, x.x, x.y);
    await sleep(500);
    const fanned = await app.run(FANNED("#ty-pop"));
    assert.deepEqual(fanned, { fan: true, met: true }, `fanned out over the menu first: ${J(fanned)}`);
    await app.run(COUNT_FLIPS);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: x.x, y: x.y, button: "left", clickCount: 1 });
    await app.until(`document.querySelectorAll('.u-toasts .u-toast-item').length === 1`, 5_000);
    await sleep(500);
    const gone = await app.run(`({ flips: window.__flips, deck: ${DECK} })`);
    console.log(`  m1: ${J(gone)}`);
    assert.deepEqual(gone, { flips: 0, deck: { yield: null, visibility: "visible", inert: false } }, `never stepped aside for a card on its way up: ${J(gone)}`);
    await app.run(close("ty-pop"));
    await moveTo(app, 500, 800);
    await app.run(`(__pill.toasts.dismissAll(), true)`);
    await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);

    // A Details opened is no hover: the cards as they stand are measured, and the deck steps aside once.
    step("a Details opened over a menu below the deck at rest");
    await app.run(UNDO_TOAST("ty-0"));
    await app.run(`(__pill.toast({ id: "ty-d", text: "Settled 3 threads", duration: 600000, details: { summary: "Three threads had nothing left to do.", code: "one\\ntwo\\nthree" } }), true)`);
    await app.until(`document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])').length === 2 && ${STILL}`, 10_000);
    await sleep(400);
    const card = await app.run(FRONT);
    await app.run(COUNT_FLIPS);
    await app.run(`__popup("ty-pop", "menu", ${J({ left: Math.round(card.left + 40), top: Math.round(card.bottom + 22), width: 240, height: 200 })})`);
    await sleep(500);
    assert.equal(await app.run(`window.__flips`), 0, "clear of the deck at rest");
    await app.run(`(document.querySelector('.u-toast-item[data-toast="ty-d"] .u-toast-det-toggle').click(), true)`);
    await app.until(STEPPED_ASIDE, 3_000);
    for (let i = 0; i < 20; i++) {
      await moveTo(app, Math.round(card.left + 40 + i * 5), Math.round((card.top + card.bottom) / 2));
      await sleep(25);
    }
    assert.equal(await app.run(`window.__flips`), 1, "stepped aside once for the open Details, and stayed so");
    await app.run(close("ty-pop"));
    await app.until(BACK, 3_000);
  } finally {
    await app.close();
  }
});

test("P2-3: the app's own Sheet holding a list (a phone's Start in) keeps the deck over it", { timeout: 300_000 }, async (t) => {
  // Short, as a phone with its keyboard up: the sheet from the foot reaches the card at the top.
  const app = await openApp({ width: 390, height: 460, scale: 1, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "new" } }), true)`);
    await app.until(`!!document.querySelector('.ntp-pill')`, 15_000);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(STILL, 10_000);
    await app.run(`(() => { window.__flips = 0; new MutationObserver(() => window.__flips++).observe(document.querySelector(".u-toast-stack"), { attributes: true, attributeFilter: ["data-yield"] }); return true; })()`);
    await app.run(`(document.querySelector('.ntp-pill').click(), true)`);
    await app.until(`!!document.querySelector('.ntp-sheet [role=listbox], [role=dialog] .ntp-l[role=listbox]')`, 5_000);
    await sleep(1_200);
    const seen = await app.run(`(() => {
      const list = document.querySelector('.ntp-l[role=listbox]');
      const modal = list.closest('[role=dialog]');
      const l = modal.getBoundingClientRect();
      const c = document.querySelector('.u-toast-card[data-update=ready]').getBoundingClientRect();
      return { modal: modal.getAttribute("aria-modal"), open: !!list.closest(":popover-open"), met: c.left < l.right && l.left < c.right && c.top < l.bottom && l.top < c.bottom, sheet: [Math.round(l.top), Math.round(l.bottom)], card: [Math.round(c.top), Math.round(c.bottom)], flips: window.__flips, deck: ${DECK} };
    })()`);
    console.log(`  Start in, a Sheet: ${J(seen)}`);
    assert.equal(seen.modal, "true", "a modal sheet, as the library draws it");
    assert.equal(seen.open, true, "in the top layer: its toggle was heard");
    assert.equal(seen.met, true, `the sheet lies under the card: ${J(seen)}`);
    assert.deepEqual(seen.deck, { yield: null, visibility: "visible", inert: false }, `the deck stays over the sheet (K19): ${J(seen)}`);
    assert.equal(seen.flips, 0, "never stepped aside for it");
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});

/** How the front card and what `sel` finds stand to each other, and the deck. */
const AGAINST = (sel) => `(() => {
  const m = document.querySelector(${J(sel)})?.getBoundingClientRect();
  const c = ${FRONT};
  const box = (b) => b && [Math.round(b.left), Math.round(b.top), Math.round(b.right), Math.round(b.bottom)];
  return { met: !!m && !!c && c.left < m.right && m.left < c.right && c.top < m.bottom && m.top < c.bottom, menu: box(m), card: box(c), deck: ${DECK} };
})()`;

test("P2-1: a context menu clear of the deck leaves it be; its submenu, opened over the deck, steps it aside", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } }), true)`);
    const ROW = `document.querySelector('.col li.trw[data-row-id]')`;
    await app.until(`!!${ROW}`, 20_000);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(STILL, 10_000);
    await sleep(400);
    const card = await app.run(FRONT);
    const MAIN = ".cxm[role=menu]:not(.cxm-sub)";
    const SUB = ".cxm-sub[role=menu]";
    const openAt = async (x, y) => {
      await app.run(`(${ROW}.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: ${Math.round(x)}, clientY: ${Math.round(y)} })), true)`);
      await app.until(`!!document.querySelector(${J(`${MAIN}[data-placed]`)})`, 5_000);
      await sleep(500);
    };
    // Measured once away from the deck, then opened so that it ends 12px short of the card, its Snooze level with it.
    await openAt(300, 300);
    const size = await app.run(`(() => { const m = document.querySelector(${J(MAIN)}); const r = m.querySelector('.cxm-i[data-id=snooze]'); return { w: m.offsetWidth, row: r ? r.offsetTop : null }; })()`);
    assert.ok(size.row !== null, "the row's menu has Snooze, which opens a submenu");
    await escape(app);
    await app.until(`!document.querySelector(${J(MAIN)})`, 5_000);
    await openAt(card.left - 12 - size.w, Math.max(8, card.top + 20 - size.row));
    const beside = await app.run(AGAINST(MAIN));
    console.log(`  menu beside the deck: ${J(beside)}`);
    assert.equal(beside.met, false, `the menu itself stands clear of the card: ${J(beside)}`);
    assert.deepEqual(beside.deck, { yield: null, visibility: "visible", inert: false }, "so the deck stays");
    await app.run(`(document.querySelector(${J(`${MAIN} .cxm-i[data-id=snooze]`)}).click(), true)`);
    await app.until(`!!document.querySelector(${J(`${SUB}[data-placed]`)})`, 5_000);
    await app.until(STEPPED_ASIDE, 3_000).catch(() => {});
    await sleep(200);
    const over = await app.run(AGAINST(SUB));
    const rows = await app.run(ROWS_ON_TOP(`${SUB} .cxm-i`));
    console.log(`  submenu over the deck: ${J({ ...over, rows })}`);
    assert.equal(over.met, true, `the submenu opens over the card: ${J(over)}`);
    assert.deepEqual(over.deck, { yield: "1", visibility: "hidden", inert: true }, `the deck stepped aside for the submenu: ${J(over)}`);
    assert.ok(rows.n >= 2 && rows.top === rows.n, `every row of the submenu is the one pressed: ${J(rows)}`);
    // Left closes the submenu alone: the menu is still open, clear of the deck, which comes back.
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
    await app.until(`!document.querySelector(${J(SUB)}) && !!document.querySelector(${J(MAIN)})`, 5_000);
    await app.until(BACK, 3_000);
  } finally {
    await app.close();
  }
});

test("P2-1: the PDF view's zoom presets, opened over the deck in a narrow window, step it aside", { timeout: 300_000 }, async (t) => {
  // The presets open near the view's start and the deck stands at its end: they meet only in a window under about 713px
  // (a split iPad, a small window), over the phone's 600. The Side Panel is too narrow to draw the zoom at all.
  const app = await openApp({ width: 640, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    await ready(app);
    await app.run(`(__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files.pdf.deliverable)} } }), true)`);
    const PICK = "section.dlv:not([data-placement=inline]) .pdfe-zoom-pick";
    await app.until(`!!document.querySelector(${J(PICK)}) && document.querySelector(${J(PICK)}).getClientRects().length > 0`, 45_000);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(STILL, 10_000);
    await sleep(600);
    await app.run(`(document.querySelector(${J(PICK)}).click(), true)`);
    await app.until(`!!document.querySelector('.pdfe-menu[role=menu]')`, 5_000);
    await app.until(STEPPED_ASIDE, 3_000).catch(() => {});
    await sleep(200);
    const over = await app.run(AGAINST(".pdfe-menu[role=menu]"));
    const rows = await app.run(ROWS_ON_TOP(".pdfe-menu [role=menuitemradio]"));
    console.log(`  zoom presets over the deck: ${J({ ...over, rows })}`);
    assert.equal(over.met, true, `the zoom menu opens over the card: ${J(over)}`);
    assert.deepEqual(over.deck, { yield: "1", visibility: "hidden", inert: true }, `the deck stepped aside for it: ${J(over)}`);
    assert.ok(rows.n >= 6 && rows.top === rows.n, `every preset is the one pressed: ${J(rows)}`);
    await escape(app);
    await app.until(`!document.querySelector('.pdfe-menu')`, 5_000);
    await app.until(BACK, 3_000);
  } finally {
    await app.close();
  }
});

test("given back as a row is pressed, the deck takes no press until it is seen; a menu closed for the next never flashes it", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await ready(app);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await sleep(600);
    await app.run(POPUP);
    await app.run(UNDO_TOAST("ty-undo"));
    await app.until(STILL, 10_000);
    await sleep(300);
    // A menu whose row lies right over the toast's Undo, as a Version history row lies over Reload on an iPad.
    const undo = await app.run(`(() => { const b = document.querySelector('.u-toast-item[data-toast="ty-undo"] .u-toast-a').getBoundingClientRect(); return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) }; })()`);
    const box = { left: undo.x - 120, top: undo.y - 48, width: 240, height: 160 };
    await app.run(`__popup("ty-pop", "menu", ${J(box)})`);
    await app.until(STEPPED_ASIDE, 3_000);
    // Read in the page, at each of its own frames: how much of the deck is seen, and whether the point is the toast's.
    await app.run(`(() => {
      const st = document.querySelector(".u-toast-stack");
      window.__back = { at: null, reads: [], picked: 0 };
      const pop = document.getElementById("ty-pop");
      pop.addEventListener("click", () => { window.__back.picked++; pop.hidePopover(); pop.remove(); });
      new MutationObserver((_, o) => {
        if (st.dataset.yield) return;
        o.disconnect();
        const from = (window.__back.at = performance.now());
        const read = () => {
          const at = document.elementFromPoint(${undo.x}, ${undo.y});
          const cs = getComputedStyle(st);
          window.__back.reads.push({ ms: Math.round(performance.now() - from), seen: cs.visibility === "visible" ? Number(cs.opacity) : 0, toast: !!at?.closest(".u-toasts") });
          if (performance.now() - from < 900) requestAnimationFrame(read);
          else window.__back.done = true;
        };
        read();
      }).observe(st, { attributes: true, attributeFilter: ["data-yield"] });
      return true;
    })()`);
    step("a row pressed, the point under it read at every frame as the deck comes back");
    const press = async () => {
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: undo.x, y: undo.y, button: "left", clickCount: 1 });
    };
    await moveTo(app, undo.x, undo.y);
    await press();
    await app.until(`window.__back.done === true`, 8_000);
    const back = await app.run(`window.__back`);
    const firstHit = back.reads.find((r) => r.toast);
    console.log(`  given back: ${J({ picked: back.picked, frames: back.reads.length, firstHit, fade: back.reads.filter((r) => r.ms <= 400).map((r) => [r.ms, Number(r.seen.toFixed(2))]) })}`);
    assert.equal(back.picked, 1, "the row was the one pressed");
    assert.ok(firstHit, "the toast is pressed again in the end");
    assert.ok(firstHit.ms >= 300, `never within a double press: ${J(firstHit)}`);
    assert.ok(firstHit.seen >= 0.9, `and seen by then: ${J(firstHit)}`);
    assert.equal(await app.run(`window.__undone ?? 0`), 0, "nothing of the toast was pressed");
    await press();
    await app.until(`(window.__undone ?? 0) === 1`, 3_000);

    step("one menu closed at a press, the next opened as it lifts");
    await moveTo(app, 500, 800);
    await app.run(UNDO_TOAST("ty-hop"));
    await app.until(`!!document.querySelector('.u-toast-item[data-toast="ty-hop"]:not([data-leaving])') && ${STILL}`, 10_000);
    await sleep(400);
    // Read in the page at each frame, with how long the deck was given back between the two: a runner that lags past the
    // wait says nothing of the app, so it is asked again.
    let hop = null;
    for (let tries = 0; tries < 5 && !(hop && hop.between !== null && hop.between < 100); tries++) {
      await app.run(close("ty-two"));
      await app.run(`__popup("ty-one", "menu", ${J(box)})`);
      await app.until(STEPPED_ASIDE, 3_000);
      await sleep(200);
      await app.run(`(() => {
        const st = document.querySelector(".u-toast-stack");
        const h = (window.__hop = { most: 0, off: null, on: null, done: false });
        const o = new MutationObserver(() => { if (st.dataset.yield) h.on ??= performance.now(); else h.off ??= performance.now(); });
        o.observe(st, { attributes: true, attributeFilter: ["data-yield"] });
        const from = performance.now();
        const read = () => {
          const cs = getComputedStyle(st);
          h.most = Math.max(h.most, cs.visibility === "visible" ? Number(cs.opacity) : 0);
          if (performance.now() - from < 600) requestAnimationFrame(read);
          else { o.disconnect(); h.done = true; }
        };
        requestAnimationFrame(read);
        const one = document.getElementById("ty-one");
        one.hidePopover();
        one.remove();
        setTimeout(() => __popup("ty-two", "menu", ${J({ ...box, left: box.left + 30 })}), 60);
        return true;
      })()`);
      await app.until(`window.__hop.done === true`, 5_000);
      hop = await app.run(`({ most: __hop.most, between: __hop.off !== null && __hop.on !== null ? Math.round(__hop.on - __hop.off) : null, deck: ${DECK} })`);
      console.log(`  hop: ${J(hop)}`);
    }
    assert.deepEqual(hop.deck, { yield: "1", visibility: "hidden", inert: true }, `aside again for the second menu: ${J(hop)}`);
    assert.ok(hop.between !== null && hop.between < 100, `given back between the two, for less than its wait: ${J(hop)}`);
    assert.ok(hop.most < 0.05, `and never seen between them: ${J(hop)}`);
    await app.run(close("ty-two"));
    await app.until(BACK, 3_000);
  } finally {
    await app.close();
  }
});
