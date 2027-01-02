// Wave N9c: native context menus and a held finger's lifted preview (kit/ContextMenu.tsx, kit/ContextMenuHost.tsx,
// kit/contextMenuModel.ts). The pure model first (what a press lands on, when the browser's own menu wins, where a
// menu and its submenu sit, the keys, the hold's clock), then the files' own rules, then the app against a real hub:
// a right click and the keys with a mouse at 1440, a held finger on an iPad's 834 and a phone's 390.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { hubEvents } from "./hub-events.mjs";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const src = (p) => asEnglish(readFileSync(join(SRC, p), "utf8"));
const M = await load("kit/contextMenuModel");

// ── The model ─────────────────────────────────────────────────────────────────────────────────────────────────────

/** A stand-in element: `closest` answers by the selectors it is said to match, itself or an ancestor's. */
function el(matches, parent = null) {
  const node = {
    parent,
    closest(sel) {
      for (let n = node; n; n = n.parent) if (n.matches.some((m) => sel.split(",").map((s) => s.trim()).includes(m))) return n;
      return null;
    },
    matches,
  };
  return node;
}

test("a press lands on the innermost kind: a chip in a message is the chip's, a card in a turn the card's", () => {
  const msg = el(["article.ag[data-k]"]);
  const card = el(["[data-deliverable]"], msg);
  const chip = el(["[data-entity][data-kind]"], msg);
  const words = el([], msg);
  assert.equal(M.findTarget(chip).kind, "entity");
  assert.equal(M.findTarget(el([], card)).kind, "deliverable");
  assert.equal(M.findTarget(words).kind, "message");
  assert.equal(M.findTarget(words).el, msg);
  assert.equal(M.findTarget(el([], el(["li.trw[data-row-id]"]))).kind, "thread");
  assert.equal(M.findTarget(el([], el(["li.swr[data-row-id]"]))).kind, "thread", "Home's rows too");
  assert.equal(M.findTarget(el(["[data-thread-id]"])).kind, "thread");
  assert.equal(M.findTarget(el(["button[data-project]"])).kind, "project");
  for (const row of [".akr[data-ask]", ".akno-face[data-notice]"]) assert.equal(M.findTarget(el([], el([row]))).kind, "inbox", row);
  assert.equal(M.findTarget(el(["div"])), null);
  assert.equal(M.findTarget(null), null);
  assert.deepEqual(M.CTX_TARGETS.map(([k]) => k), ["entity", "deliverable", "thread", "project", "message", "inbox", "view"]);
  assert.equal(M.findTarget(el([], el(["button[data-view][data-view-menu]"]))).kind, "view");
});

test("the browser's own menu wins with Shift, in a field or code, over selected words, on a link, or once taken", () => {
  const ok = { shift: false, native: false, selected: false };
  assert.equal(M.mayHijack(ok), true);
  for (const k of ["shift", "native", "selected", "link", "taken"]) assert.equal(M.mayHijack({ ...ok, [k]: true }), false, k);
  for (const tag of ["input", "textarea", "select", "pre", "code", "[contenteditable]"]) assert.ok(M.NATIVE_ZONE.includes(tag), tag);
  assert.match(M.NATIVE_ZONE, /\[contenteditable\]:not\(\[contenteditable="false"\]\)/);
  // A row's own controls, its More among them, never arm a hold.
  for (const c of [".ra", ".sw-act", ".tact", ".sw-more", ".row-more"]) assert.ok(M.TOUCH_SKIP.split(", ").includes(c), c);
});

test("a held finger opens every kind's menu but a message's: its words are the device's to select, a chip in it still its own", () => {
  assert.deepEqual(M.CTX_TARGETS.map(([k]) => [k, M.allowTouchHold(k)]), [["entity", true], ["deliverable", true], ["thread", true], ["project", true], ["message", false], ["inbox", false], ["view", true]]);
  for (const mark of ["article.ag[data-k]", "article.me[data-k]"]) {
    const msg = el([mark]);
    const held = (e) => M.allowTouchHold(M.findTarget(e).kind);
    assert.equal(held(el([], msg)), false, `words in ${mark}`);
    assert.equal(held(el([], el(["[data-entity][data-kind]"], msg))), true, `a chip in ${mark}`);
    assert.equal(held(el([], el(["[data-deliverable]"], msg))), true, `a file's card in ${mark}`);
  }
});

test("the words of a file a notice shows whole are the device's to select too: what the file marks unselectable keeps the hold", () => {
  assert.equal(M.allowTouchHold("deliverable", true), false);
  assert.equal(M.allowTouchHold("deliverable", false), true, "a card, a chip's file, the file's bar");
  assert.equal(M.selectable([]), true);
  assert.equal(M.selectable(["auto", "", "auto"]), true);
  assert.equal(M.selectable(["none"]), false);
  assert.equal(M.selectable(["auto", "none"]), false, "a button in the bar, where the browser does not hand it down");
  assert.equal(M.selectable(["text", "none"]), true, "a field in the bar");
});

test("what a menu says of itself: its pointer type where it has one, its capabilities only where it has none", () => {
  const fires = { firesTouchEvents: true };
  assert.equal(M.saysTouch({ pointerType: "touch" }), true);
  assert.equal(M.saysTouch({ pointerType: "touch", sourceCapabilities: { firesTouchEvents: false } }), true);
  assert.equal(M.saysTouch({ pointerType: "pen", sourceCapabilities: fires }), false, "a pen's long press in Chromium");
  assert.equal(M.saysTouch({ pointerType: "mouse", sourceCapabilities: fires }), false);
  assert.equal(M.saysTouch({ pointerType: "", sourceCapabilities: fires }), true, "no pointer type");
  assert.equal(M.saysTouch({ sourceCapabilities: fires }), true, "a plain mouse event");
  for (const e of [{}, { pointerType: "" }, { sourceCapabilities: null }, { sourceCapabilities: { firesTouchEvents: false } }]) assert.equal(M.saysTouch(e), false, J(e));
});

test("a menu a finger's long press sent, however long the hold; never a mouse's, a trackpad's or a script's", () => {
  const from = (o) => M.menuFromTouch({ touch: false, button: 0, x: 120, y: 300, lastTouch: true, sinceTouch: 600, ...o });
  assert.equal(from({}), true);
  assert.equal(from({ sinceTouch: 5000 }), true, "held past 2s, the event saying nothing of itself");
  assert.equal(from({ touch: true, sinceTouch: 5000, button: 2 }), true, "the event's own word");
  assert.equal(from({ touch: true, lastTouch: false }), true);
  assert.equal(from({ button: 2 }), true, "a finger down a moment ago");
  assert.equal(from({ button: 2, sinceTouch: 5000 }), false, "a right button, long after a finger");
  assert.equal(from({ lastTouch: false, button: 2 }), false, "a mouse or a trackpad pressed last");
  assert.equal(from({ x: 0, y: 0 }), false, "at no point (a script's), right after a finger");
  assert.equal(from({ x: 0, y: 0, sinceTouch: 5000 }), false, "at no point, later");
  // The menu keys' own is at the middle of what has the focus. Chrome says `mouse` for it, so it is told apart; one with
  // no type reads as the finger's here, which is why the host takes the key first (the real keys' test below).
  assert.equal(from({ x: 640, y: 300, pointerType: "mouse" }), false, "the keyboard's as Chrome sends it, right after a finger");
  assert.equal(from({ x: 640, y: 300 }), true, "the keyboard's with no type, right after a finger: not told apart");
  assert.equal(from({ x: 640, y: 300, lastTouch: false }), false, "the keyboard's with no finger before it");
  assert.equal(from({ x: 0, y: 300 }), true, "a finger at the screen's edge");
});

test("a menu that says a pen or a mouse sent it is never a finger's, a palm just down or not; only one that does not say asks the last press", () => {
  const palm = { button: 0, x: 120, y: 300, lastTouch: true, sinceTouch: 100 };
  // As the host asks it, of the event itself.
  const sent = (e, o) => M.menuFromTouch({ touch: M.saysTouch(e), pointerType: e.pointerType, ...palm, ...o });
  const fires = { firesTouchEvents: true };
  for (const pointerType of ["pen", "mouse"]) {
    for (const o of [{}, { sinceTouch: 5000 }, { button: 2 }]) assert.equal(sent({ pointerType, sourceCapabilities: fires }, o), false, J({ pointerType, ...o }));
  }
  assert.equal(sent({ pointerType: "touch" }), true, "a finger's own");
  for (const e of [{}, { pointerType: "" }, { pointerType: "", sourceCapabilities: { firesTouchEvents: false } }]) {
    assert.equal(sent(e), true, `the last press decides: ${J(e)}`);
    assert.equal(sent(e, { lastTouch: false }), false, `no finger before it: ${J(e)}`);
  }
});

test("a menu a pen's press sent: its own or one that does not say, while it is down however long, and a moment past its lift; the next press ends it, but a palm's under a pen still down", () => {
  const now = 100_000;
  for (const pointerType of ["pen", "", undefined]) {
    assert.equal(M.menuFromPen({ pointerType, lifted: null, now }), true, `down: ${pointerType}`);
    assert.equal(M.menuFromPen({ pointerType, lifted: now - M.PEN_LIFT_MS, now }), true, `just lifted: ${pointerType}`);
    assert.equal(M.menuFromPen({ pointerType, lifted: now - M.PEN_LIFT_MS - 1, now }), false, `lifted a while ago: ${pointerType}`);
  }
  for (const pointerType of ["mouse", "touch"]) assert.equal(M.menuFromPen({ pointerType, lifted: null, now }), false, pointerType);
  assert.equal(M.pressEndsPen("touch", null), false, "a palm, the pen still down");
  assert.equal(M.pressEndsPen("touch", now), true, "a finger, the pen lifted");
  for (const type of ["pen", "mouse"]) for (const lifted of [null, now]) assert.equal(M.pressEndsPen(type, lifted), true, J({ type, lifted }));
});

test("a menu at a point: beside the pointer on the reading side, flipped at the edge, 8px inside every edge", () => {
  const vw = 1440, vh = 900, width = 220, height = 300;
  assert.deepEqual(M.placeAtPoint({ x: 100, y: 100, width, height, vw, vh }), { left: 100, top: 100 });
  assert.deepEqual(M.placeAtPoint({ x: 1400, y: 100, width, height, vw, vh }), { left: 1180, top: 100 }, "flipped left at the right edge");
  assert.deepEqual(M.placeAtPoint({ x: 100, y: 800, width, height, vw, vh }), { left: 100, top: 500 }, "flipped up at the foot");
  assert.deepEqual(M.placeAtPoint({ x: 300, y: 100, width, height, vw, vh, rtl: true }), { left: 80, top: 100 }, "RTL opens to the left");
  assert.deepEqual(M.placeAtPoint({ x: 100, y: 100, width, height, vw, vh, rtl: true }), { left: 100, top: 100 }, "RTL flips right at the left edge");
  const tall = M.placeAtPoint({ x: 10, y: 5, width, height: 2000, vw, vh });
  assert.deepEqual(tall, { left: 10, top: 8 }, "a menu taller than the window keeps its top at the inset");
  for (const [x, y] of [[0, 0], [1440, 900], [1439, 2], [3, 899]]) {
    const p = M.placeAtPoint({ x, y, width, height, vw, vh });
    assert.ok(p.left >= 8 && p.top >= 8 && p.left + width <= vw - 8 && p.top + height <= vh - 8, J({ x, y, p }));
  }
});

test("a submenu beside its row: 2px past the trailing edge, flipped where there is no room, mirrored in RTL, inside the window", () => {
  const parent = { left: 100, top: 200, width: 220, height: 32 };
  const a = M.placeSubmenu({ parent, width: 200, height: 160, vw: 1440, vh: 900 });
  assert.deepEqual(a, { left: 322, top: 196, side: "end" });
  const edge = M.placeSubmenu({ parent: { ...parent, left: 1200 }, width: 200, height: 160, vw: 1440, vh: 900 });
  assert.equal(edge.side, "start");
  assert.equal(edge.left, 998);
  const rtl = M.placeSubmenu({ parent: { ...parent, left: 600 }, width: 200, height: 160, vw: 1440, vh: 900, rtl: true });
  assert.deepEqual([rtl.side, rtl.left], ["end", 398], "RTL opens to the left");
  const low = M.placeSubmenu({ parent: { ...parent, top: 860 }, width: 200, height: 160, vw: 1440, vh: 900 });
  assert.equal(low.top, 900 - 8 - 160, "held up inside the foot");
});

test("a held finger's column: centred on what was held, its top where it stood, inside the safe areas", () => {
  const s = M.placeStack({ anchor: { left: 0, top: 300, width: 390, height: 56 }, previewHeight: 120, menuHeight: 300, width: 360, vw: 390, vh: 844, safeTop: 47, safeBottom: 34 });
  assert.equal(s.left, 15);
  assert.equal(s.previewTop, 300);
  assert.equal(s.menuTop, 430, "10px between the preview and the menu");
  const low = M.placeStack({ anchor: { left: 0, top: 760, width: 390, height: 56 }, previewHeight: 120, menuHeight: 300, width: 360, vw: 390, vh: 844, safeTop: 47, safeBottom: 34 });
  assert.equal(low.previewTop, 844 - 8 - 34 - 120, "just clear of the home indicator, never yanked up by the menu's height");
  assert.equal(low.menuTop + 300, low.previewTop - 10, "its menu over it, 10px clear");
  const high = M.placeStack({ anchor: { left: 0, top: 0, width: 390, height: 56 }, previewHeight: 120, menuHeight: 300, width: 360, vw: 390, vh: 844, safeTop: 47 });
  assert.equal(high.previewTop, 55, "below the notch");
  const narrow = M.placeStack({ anchor: { left: 0, top: 0, width: 300, height: 56 }, previewHeight: 100, menuHeight: 200, width: 360, vw: 320, vh: 600 });
  assert.equal(narrow.width, 304, "never wider than the window less its insets");
  // A phone on its side: the notch and the home bar's sides are kept clear too.
  const side = M.placeStack({ anchor: { left: 0, top: 100, width: 300, height: 56 }, previewHeight: 80, menuHeight: 200, width: 360, vw: 844, vh: 390, safeLeft: 47, safeRight: 47 });
  assert.equal(side.left, 55, "inside the left safe area");
  const sideR = M.placeStack({ anchor: { left: 700, top: 100, width: 144, height: 56 }, previewHeight: 80, menuHeight: 200, width: 360, vw: 844, vh: 390, safeLeft: 47, safeRight: 47 });
  assert.equal(sideR.left + sideR.width, 844 - 8 - 47, "inside the right safe area");
  const tight = M.placeStack({ anchor: { left: 0, top: 0, width: 300, height: 56 }, previewHeight: 80, menuHeight: 200, width: 360, vw: 400, vh: 600, safeLeft: 30, safeRight: 30 });
  assert.equal(tight.width, 400 - 16 - 60, "narrowed by both safe areas");
});

test("something narrower than the column (a sidebar's row on a tablet on its side): from its leading edge, mirrored in RTL, inside the window; something as wide or wider stays centred", () => {
  const at = (left, width, o = {}) => M.placeStack({ anchor: { left, top: 200, width, height: 44 }, previewHeight: 90, menuHeight: 380, width: 360, vw: 1194, vh: 834, ...o });
  assert.equal(at(64, 232).left, 64, "the row's own left edge, clear of the rail before it (centred, it would stand at 8)");
  assert.equal(at(898, 232, { rtl: true }).left, 898 + 232 - 360, "RTL: the row's own right edge");
  // By the far edge of the window: held inside it, the safe areas too.
  assert.equal(at(1000, 180).left, 1194 - 8 - 360);
  assert.equal(at(1000, 180, { safeRight: 47 }).left, 1194 - 8 - 47 - 360);
  assert.equal(at(20, 180, { rtl: true }).left, 8, "RTL, by the left edge");
  assert.equal(at(20, 180, { rtl: true, safeLeft: 47 }).left, 55);
  assert.equal(at(0, 232).left, 8, "never past the inset for a row that starts before it");
  // As wide as the column or wider, in either direction: centred, as ever.
  for (const rtl of [false, true]) {
    assert.equal(at(300, 360, { rtl }).left, 300, "just as wide");
    assert.equal(at(300, 800, { rtl }).left, 520, "a wide message");
    assert.equal(at(8, 374, { rtl, vw: 390, vh: 844 }).left, 15, "a phone's full-width row");
    assert.equal(at(300, 359, { rtl }).left, rtl ? 299 : 300, "a pixel narrower: its edge");
  }
});

// A phone with a notch and a home indicator: the preview may stand from 55 to 802; with a 90px card and a 380px menu,
// the menu fits below from 322 up, and above from 445 down.
const PHONE = { previewHeight: 90, menuHeight: 380, width: 360, vw: 390, vh: 844, safeTop: 47, safeBottom: 34 };
const heldAt = (top, o = {}, height = 56) => M.placeStack({ anchor: { left: 0, top, width: 390, height }, ...PHONE, ...o });

test("the preview keeps the held row's spot: the menu below it where there is room, else above it", () => {
  const top = heldAt(120);
  assert.deepEqual([top.side, top.previewTop, top.menuTop, top.driftY], ["below", 120, 220, 0], "a top row");
  const low = heldAt(640);
  assert.deepEqual([low.side, low.previewTop, low.menuTop, low.driftY], ["above", 640, 250, 0], "a row in the lower half: not moved, its menu over it");
  assert.equal(low.menuTop + 380 + 10, low.previewTop, "10px between the menu and the preview");
  // The very last row: held clear of the home indicator (712), as far as its own height needs and no further.
  const last = heldAt(760, { pointY: 788 });
  assert.deepEqual([last.side, last.previewTop, last.menuTop, last.driftY], ["above", 712, 322, 0]);
  // The edges of each side's room, exactly.
  assert.deepEqual([heldAt(322).side, heldAt(322).previewTop], ["below", 322]);
  assert.deepEqual([heldAt(445).side, heldAt(445).previewTop], ["above", 445]);
});

test("between the two, where neither side has the room, the preview moves the shorter way and the lift starts at its spot", () => {
  const up = heldAt(350);
  assert.deepEqual([up.side, up.previewTop, up.driftY], ["below", 322, 28], "28px up, not 95 down");
  const down = heldAt(430);
  assert.deepEqual([down.side, down.previewTop, down.driftY], ["above", 445, -15], "15px down, not 108 up");
  const tie = heldAt(300, { vh: 700, menuHeight: 350, safeTop: 0, safeBottom: 0 }); // below to 242, above from 368
  assert.deepEqual([tie.side, tie.previewTop, tie.driftY], ["below", 242, 58]);
  const even = heldAt(305, { vh: 700, menuHeight: 350, safeTop: 0, safeBottom: 0 }); // 63px either way
  assert.equal(even.side, "below", "a tie goes below");
  // A short phone (375x667) moves a middle row the furthest: the lift still starts at the row's own spot.
  const short = heldAt(290, { vh: 667, previewHeight: 82, menuHeight: 379, safeTop: 0, safeBottom: 0 });
  assert.deepEqual([short.side, short.previewTop, short.driftY], ["below", 188, 102]);
  assert.equal(heldAt(900, { vh: 1600, menuHeight: 1200 }).driftY, -160, "a far lift starts at most 160px away, either way");
});

test("something tall or partly out of view: the preview at the finger, inside the part of it on screen", () => {
  // A long message from above the window to past its foot.
  const mid = heldAt(-300, { pointY: 300 }, 1400);
  assert.deepEqual([mid.previewTop, mid.side, mid.driftY], [255, "below", 0], "centred on the finger");
  const foot = heldAt(-300, { pointY: 600 }, 1400);
  assert.deepEqual([foot.previewTop, foot.side], [555, "above"]);
  // Never past the part of it that shows: this one ends at 200.
  assert.equal(heldAt(-300, { pointY: 190 }, 500).previewTop, 110);
  // A tall one all in view is the finger's too; a row's own height is not tall, wherever the finger is on it.
  assert.equal(heldAt(100, { pointY: 260 }, 300).previewTop, 215);
  assert.equal(heldAt(200, { pointY: 250 }).previewTop, 200);
  assert.equal(heldAt(200, { pointY: 340 }, 160).previewTop, 200, "160px is not tall yet");
});

test("a phone on its side, too short for both: the side with more room, its menu scrolling in what is left", () => {
  const side = { vw: 844, vh: 390, safeTop: 0, safeBottom: 21 };
  const top = heldAt(40, side);
  assert.deepEqual([top.side, top.previewTop, top.menuTop], ["below", 8, 108]);
  assert.equal(top.menuTop + top.menuMax, 390 - 8 - 21, "to the foot's inset");
  const low = heldAt(280, side);
  assert.deepEqual([low.side, low.previewTop, low.menuTop], ["above", 271, 8]);
  assert.equal(low.menuTop + low.menuMax + 10, low.previewTop);
});

test("a window too short for both (a phone on its side, its keyboard up): the menu keeps 88px and says it overlaps the card", () => {
  const low = (vh, o = {}) => heldAt(vh - 60, { vw: 667, vh, safeTop: 0, safeBottom: 0, ...o });
  const facts = (s) => [s.side, s.previewTop, s.menuTop, s.menuMax, s.overlaps];
  // A one-line card (90px), then a taller one (140px).
  assert.deepEqual(facts(low(190)), ["above", 92, 8, 88, true]);
  assert.deepEqual(facts(low(220)), ["above", 122, 8, 104, false], "room for the short card");
  assert.deepEqual(facts(low(260)), ["above", 162, 8, 144, false]);
  assert.deepEqual(facts(low(390)), ["above", 292, 8, 274, false]);
  const tall = { previewHeight: 140 };
  assert.deepEqual(facts(low(190, tall)), ["above", 42, 8, 88, true]);
  assert.deepEqual(facts(low(220, tall)), ["above", 72, 8, 88, true]);
  assert.deepEqual(facts(low(260, tall)), ["above", 112, 8, 94, false]);
  assert.deepEqual(facts(low(390, tall)), ["above", 242, 8, 224, false]);
  // The menu as it stands, never the most it may be: two rows fit over the card in the shortest.
  assert.deepEqual(facts(low(190, { menuHeight: 60 })), ["above", 92, 22, 88, false]);
  // Below the card too, held near the top: never past the window's foot, over the card's own instead.
  const high = (vh, o = {}) => heldAt(8, { vw: 667, vh, safeTop: 0, safeBottom: 0, ...o });
  assert.deepEqual(facts(high(190)), ["below", 8, 94, 88, true]);
  assert.deepEqual(facts(high(220)), ["below", 8, 108, 104, false]);
  assert.deepEqual(facts(high(220, tall)), ["below", 8, 124, 88, true]);
  assert.deepEqual(facts(high(260, tall)), ["below", 8, 158, 94, false]);
  for (const vh of [120, 160, 190, 220, 260])
    for (const previewHeight of [80, 140])
      for (let top = -40; top < vh; top += 7) {
        const s = heldAt(top, { vw: 667, vh, safeTop: 0, safeBottom: 0, previewHeight });
        assert.ok(s.menuTop >= 8 && s.menuTop + s.menuMax <= vh - 8, `the menu whole in the window: ${J({ vh, previewHeight, top, s })}`);
      }
  // With no card there is nothing to stand over.
  assert.equal(low(190, { previewHeight: 0 }).overlaps, false);
  // The keyboard gone, on the side it took: clear of the card again.
  assert.deepEqual(facts(low(220, { ...tall, vh: 375, locked: { side: "above" } })).slice(3), [209, false]);
});

test("placed again (Snooze's times, Back, a preview filled in later): the side and the spot stay", () => {
  for (const [top, side] of [[120, "below"], [640, "above"], [350, "below"], [430, "above"]]) {
    const open = heldAt(top);
    assert.equal(open.side, side);
    const locked = { side: open.side, previewTop: open.previewTop };
    const snooze = heldAt(top, { menuHeight: 240, locked });
    assert.deepEqual([snooze.side, snooze.previewTop], [side, open.previewTop], `a shorter submenu, ${top}`);
    if (side === "above") assert.equal(snooze.menuTop + 240 + 10, snooze.previewTop, "its foot stays by the preview");
    const back = heldAt(top, { locked });
    assert.deepEqual([back.side, back.previewTop, back.menuTop], [side, open.previewTop, open.menuTop], `Back, ${top}`);
  }
  // A taller submenu moves it only as far as it needs, on the same side.
  const taller = heldAt(300, { menuHeight: 420, locked: { side: "below", previewTop: 300 } });
  assert.deepEqual([taller.side, taller.previewTop], ["below", 282]);
  const over = heldAt(460, { menuHeight: 420, locked: { side: "above", previewTop: 460 } });
  assert.deepEqual([over.side, over.previewTop], ["above", 485]);
});

test("the window's height changed (a keyboard going): the side stays, the card free to go back toward its spot", () => {
  const o = { previewHeight: 82, menuHeight: 379, safeTop: 0, safeBottom: 0 };
  // Held at 300 over a keyboard, 500px high: the menu above. The keyboard gone, it stays there and nothing moves.
  const over = heldAt(300, { ...o, vh: 500 });
  assert.deepEqual([over.side, over.previewTop], ["above", 397]);
  const gone = heldAt(300, { ...o, locked: { side: "above" } });
  assert.deepEqual([gone.side, gone.previewTop, gone.menuTop], ["above", 397, 8]);
  assert.equal(heldAt(300, o).side, "below", "which it would not have opened on");
  // Pushed off its spot by the keyboard, the card goes back to it: the side alone is kept, never the place.
  const pushed = heldAt(200, { ...o, vh: 560 });
  assert.deepEqual([pushed.side, pushed.previewTop], ["below", 81]);
  const back = heldAt(200, { ...o, locked: { side: "below" } });
  assert.deepEqual([back.side, back.previewTop, back.driftY], ["below", 200, 0]);
  // Too short for the whole column: the side is let go of only for more room.
  const tight = { ...o, vh: 380 };
  assert.equal(heldAt(60, { ...tight, locked: { side: "below" } }).side, "below");
  assert.equal(heldAt(250, { ...tight, locked: { side: "below" } }).side, "above");
  assert.equal(heldAt(60, { ...tight, locked: { side: "above" } }).side, "below");
});

test("no preview, no gap; and wherever it is held, the column is inside the window and never overlaps itself", () => {
  const bare = heldAt(120, { previewHeight: 0 });
  assert.equal(bare.menuTop, bare.previewTop);
  for (const vh of [390, 600, 844, 1194])
    for (const previewHeight of [60, 90, 180])
      for (const menuHeight of [60, 240, 380, 520])
        for (let top = -200; top < vh + 60; top += 13)
          for (const locked of [undefined, { side: "below", previewTop: top }, { side: "above", previewTop: top }, { side: "below" }, { side: "above" }]) {
            const s = heldAt(top, { vh, previewHeight, menuHeight, locked, pointY: top + 20 });
            const h = Math.min(menuHeight, s.menuMax);
            const at = J({ vh, previewHeight, menuHeight, top, locked, s });
            assert.ok(s.previewTop >= 55 && s.previewTop + previewHeight <= vh - 42 && s.menuTop >= 55 && s.menuTop + h <= vh - 42, at);
            assert.equal(s.side === "below" ? s.menuTop - (s.previewTop + previewHeight) : s.previewTop - (s.menuTop + h), 10, at);
            assert.equal(s.overlaps, false, at);
          }
});

test("the keys: Down and Up round past rules and dimmed rows, Home and End, a letter, Right and Left mirrored in RTL", () => {
  const rows = [{ label: "Open" }, { label: "Pin" }, { sep: true }, { label: "Snooze" }, { label: "Settle", disabled: true }, { label: "Copy link" }];
  assert.equal(M.step(rows, -1, 1), 0);
  assert.equal(M.step(rows, -1, -1), 5);
  assert.equal(M.step(rows, 1, 1), 3, "past the rule");
  assert.equal(M.step(rows, 3, 1), 5, "past the dimmed row");
  assert.equal(M.step(rows, 5, 1), 0, "round");
  assert.equal(M.step(rows, 0, -1), 5, "round up");
  assert.equal(M.step([{ sep: true }], -1, 1), -1);
  assert.equal(M.edge(rows), 0);
  assert.equal(M.edge(rows, true), 5);
  assert.equal(M.typeahead(rows, 0, "s"), 3);
  assert.equal(M.typeahead(rows, 3, "s"), 3, "Settle is dimmed: Snooze again");
  assert.equal(M.typeahead(rows, 0, "co"), 5);
  assert.equal(M.typeahead(rows, 0, "x"), -1);
  assert.equal(M.acrossKey("ArrowRight", false), "open");
  assert.equal(M.acrossKey("ArrowLeft", false), "close");
  assert.equal(M.acrossKey("ArrowLeft", true), "open");
  assert.equal(M.acrossKey("ArrowRight", true), "close");
  assert.equal(M.acrossKey("ArrowDown", false), null);
  assert.equal(M.isMenuKey({ key: "ContextMenu" }), true);
  assert.equal(M.isMenuKey({ key: "F10", shiftKey: true }), true);
  assert.equal(M.isMenuKey({ key: "F10" }), false);
  assert.equal(M.isMenuKey({ key: "F10", shiftKey: true, metaKey: true }), false);
});

test("the hold's clock and its words: 160ms, 420ms, 10px; short ids, file kinds and excerpts with no dot", () => {
  assert.deepEqual({ ...M.LONG_PRESS }, { PRE_ARM_MS: 160, COMMIT_MS: 420, MOVE_PX: 10 });
  assert.equal(M.movedPast(6, 8), false, "10px exactly is still a hold");
  assert.equal(M.movedPast(7, 8), true);
  assert.equal(M.shortId("thr_01MAAG1315Z293Z0F233TE1D3C"), "thr_…1D3C");
  assert.equal(M.fileKind("Q4 budget.xlsx"), "XLSX");
  assert.equal(M.fileKind("notes"), "File");
  assert.equal(M.excerpt("  a   b\n c "), "a b c");
  const long = M.excerpt("word ".repeat(100), 40);
  assert.ok(long.length <= 41 && long.endsWith("…") && !long.includes("·"), long);
});

// ── The files' own rules ──────────────────────────────────────────────────────────────────────────────────────────

test("mounted once beside the hover card; its sheet loaded just before the coarse-pointer sheet", () => {
  const app = src("App.tsx");
  assert.match(app, /\n {10}<EntityHoverHost \/>\n {10}<ContextMenuHost \/>\n/);
  assert.equal(app.match(/<ContextMenuHost \/>/g).length, 1);
  const imports = [...src("main.tsx").matchAll(/^import "\.\/design\/([^"]+)";$/gm)].map((m) => m[1]);
  assert.equal(imports[imports.indexOf("tablet-touch.css") - 1], "context-menu.css");
  const kit = src("kit/index.ts");
  assert.match(kit, /registerSplitOpener/);
  assert.doesNotMatch(kit, /ContextMenuHost/, "the kit never imports the app's wiring (a cycle through thread/)");
});

test("the craft rules: [dir=\"rtl\"] only, string booleans, no dots, no orange, 44px under a finger, reduced motion", () => {
  const css = src("design/context-menu.css");
  const files = ["design/context-menu.css", "kit/ContextMenu.tsx", "kit/ContextMenuHost.tsx", "kit/contextMenuModel.ts"].map(src);
  for (const f of files) {
    assert.doesNotMatch(f, /:dir\(/);
    assert.doesNotMatch(f, /·/);
    assert.doesNotMatch(f, /orange|#f[0-9a-f]{2}[0-9a-f]{0,3}\b/i);
    assert.doesNotMatch(f, /draggable=\{|spellcheck=\{/);
  }
  assert.match(css, /\[dir="rtl"\] \.cxm-i \.cxm-c/);
  assert.match(css, /\[dir="rtl"\] \.cxm\{transform-origin:top right\}/, "the menu grows from its reading corner in RTL");
  assert.match(css, /\.cxm-pv\{--u-step:var\(--u-control\)\}/, "the preview's chips step up from the card in Dark");
  // Anti-boxy: pill chips set apart by a flat tone step, never a hairline box; soft 12px and 16px surfaces, the
  // floating ones held off the page by tone and shadow alone, as .upop is (no hairline; a frame only in forced colours).
  assert.match(css, /\.cxm-chip\{[^}]*border-radius:var\(--u-r-pill,999px\)/);
  assert.doesNotMatch(css, /\.cxm-chip\{[^}]*border:/);
  assert.doesNotMatch(css, /\.cxm-pv \.cxm-chip\{[^}]*border/, "no outline on the preview's chips");
  assert.match(css, /html\[data-mode="paper"\] \.cxm-pv \.cxm-chip\{background:var\(--u-float-step\)\}/, "Light steps its chips up off the float");
  assert.match(css, /\.cxm\{[^}]*border-radius:var\(--u-r-panel,12px\)/);
  assert.match(css, /\.cxm-touch \.cxm\{[^}]*border-radius:var\(--u-r-window,16px\)/);
  assert.match(css, /\.cxm-pv\{[^}]*border-radius:var\(--u-r-window,16px\)/);
  // A scrolling box draws its bar square past its own rounded corners: the box clips, and its rows scroll.
  assert.match(css, /\.cxm\{[^}]*overflow:hidden;/);
  assert.match(css, /\.cxm-rows\{[^}]*overflow:hidden auto;overscroll-behavior:contain/);
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\.cxm-rows\{[^}]*\}/g, ""), /overflow(-y)?:[^;}]*(auto|scroll)/, "nothing else of the menu scrolls");
  // The fade's mask is the rows' own style and its keyframes only switch it on: a var() inside them never follows the scroll.
  assert.match(css, /@keyframes cxm-more\{from,to\{--cxm-more: ;\}\}/);
  assert.equal(css.match(/mask-image:var\(--cxm-more\) linear-gradient\(/g)?.length, 2, "the mask and its -webkit- twin, behind the one switch");
  assert.equal(src("kit/ContextMenu.tsx").match(/<div class="cxm-rows">\s*<Rows /g)?.length, 2, "the menu's rows and its submenu's, each in their own scroller");
  assert.doesNotMatch(css, /border(-color)?:\s*(1px solid (?!CanvasText)|var\(--u-line\))|color-mix\(in srgb,var\(--u-text\) 12%/, "no hairline on the menu or the preview, as .upop");
  assert.match(css, /\.cxm\{[^}]*background:var\(--u-float\);[^}]*border:0;[^}]*--u-step:var\(--u-float-step\)/, "the menu on the float tone, its cursor a step the other way");
  assert.match(css, /\.cxm-pv\{[^}]*border:0;/);
  assert.match(css, /html\[data-mode="paper"\] \.cxm-pv\{background:var\(--u-float\)\}/, "Light's card on the float tone, not the paper");
  assert.match(css, /@media \(forced-colors:active\)\{\.cxm,\.cxm-pv\{border:1px solid CanvasText\}\}/, "a frame where forced colours drop the shadow");
  assert.match(src("kit/ContextMenuHost.tsx"), /const cornerOf = \(r: DOMRect\) => \(\{ x: isRtl\(\)/, "one reading of the direction");
  assert.match(css, /@media \(pointer:coarse\)\{\.cxm-i\{min-height:44px/);
  assert.match(css, /\.cxm-touch \.cxm-i\{min-height:44px/);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{[\s\S]*\.cxm-pv,\.cxm-pv\[data-placed\]\{transform:none;transition:none;animation:none\}/);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{[\s\S]*\.cxm-touch \.cxm\[data-placed\],\.cxm-touch\[data-side="above"\] \.cxm\[data-placed\]\{transform:none;transition:none;animation:none\}/);
  // The way in, from the card's side: down from under it, up from over it. The card rises in place, to rest and never
  // past it (no curve that overshoots).
  assert.match(css, /\.cxm-touch \.cxm\{[^}]*transform-origin:top center;transform:translateY\(-6px\) scale\(\.98\)\}/);
  assert.match(css, /\.cxm-touch\[data-side="above"\] \.cxm\{transform-origin:bottom center\}/);
  // The column moves as one: the menu starts as far off as the card (`--cxm-dy`, on the layer, never the card's own),
  // on the card's curve and time, and is seen sooner than it settles.
  assert.match(css, /@keyframes cxm-down\{from\{transform:translateY\(calc\(var\(--cxm-dy,0px\) - 6px\)\) scale\(\.98\)\}\}/);
  assert.match(css, /@keyframes cxm-up\{from\{transform:translateY\(calc\(var\(--cxm-dy,0px\) \+ 6px\)\) scale\(\.98\)\}\}/);
  assert.match(css, /\.cxm-touch \.cxm\[data-placed\]\{[^}]*animation:cxm-in 160ms var\(--u-ease\) backwards,cxm-down 280ms cubic-bezier\(\.2,\.9,\.3,1\) backwards\}/);
  assert.match(css, /\.cxm-pv\[data-placed\]\{[^}]*cxm-lift 280ms cubic-bezier\(\.2,\.9,\.3,1\) backwards\}/);
  assert.match(css, /\.cxm-touch\[data-side="above"\] \.cxm\[data-placed\]\{animation-name:cxm-in,cxm-up\}/);
  assert.match(src("kit/ContextMenu.tsx"), /layer\.style\.setProperty\("--cxm-dy"/);
  assert.doesNotMatch(src("kit/ContextMenu.tsx"), /previewEl\??\.style\.setProperty\("--cxm-dy"/);
  // The menu above casts its shadow down: the card stands over it there, and there alone; never where the two overlap.
  assert.match(css, /\.cxm-touch\[data-side="above"\]:not\(\[data-overlap\]\) \.cxm-pv\{z-index:1\}/);
  assert.equal(css.match(/z-index:1\}/g).length, 1);
  // Over the card's foot its shadow is thrown up, onto the card: the float's own (tokens), turned over.
  const float = src("design/unified.css").match(/--u-shadow-float:\s*([^;]+);/)[1];
  assert.ok(css.includes(`.cxm-touch[data-side="below"][data-overlap] .cxm{\n  box-shadow:${float.replace(/0 (\d+px)/g, "0 -$1").replace(/,\s+/g, ",")}}`), float);
  assert.match(css, /@media \(max-height:300px\)\{\.cxm-touch \.cxm-pv-n\{display:none\}\}/, "a window this short: the card's counts give way to the menu");
  assert.match(css, /@media \(max-height:200px\)\{\.cxm-touch :is\(\.cxm-pv-h,\.cxm-id\)\{display:none\}\}/, "shorter still: its chips and its ID too, never its name");
  assert.match(css, /\.cxm-pv\{[^}]*transform-origin:var\(--cxm-ox,50%\) 50%/);
  assert.match(css, /@keyframes cxm-lift\{from\{transform:translate3d\(0,var\(--cxm-dy,0px\),0\) scale\(\.96\)\}to\{transform:translate3d\(0,0,0\) scale\(1\)\}\}/);
  for (const [, y1, y2] of css.matchAll(/cubic-bezier\([^,]+,([^,]+),[^,]+,([^)]+)\)/g)) assert.ok(+y1 <= 1 && +y2 <= 1, `no overshoot: ${y1} ${y2}`);
  assert.match(css, /backdrop-filter:blur\(10px\)/);
  assert.doesNotMatch(css, /outline:\s*[1-9]/, "no focus ring");
  // Every row is a real command: no row without its run, and Open in split only from a registered opener.
  const host = src("kit/ContextMenuHost.tsx");
  for (const m of host.matchAll(/\{ id: "([a-z:-]+)", label: [^}]*?\}/g)) if (!/sub:/.test(m[0])) assert.match(m[0], /run:/, m[1]);
  assert.match(host, /const opener = split \? splitOpenerNow\(\) : null;\n\s*if \(opener && split\)/);
});

test("the row's More, matched: Don't auto settle where Thread.tsx offers it, Snooze with Unsnooze, Copy ID, the split pane, one menu at a time", () => {
  const host = src("kit/ContextMenuHost.tsx");
  const menu = src("kit/ContextMenu.tsx");
  // A toggle row: a checkbox to a screen reader, its tick at the row's end while on (as RowMenu and ThreadSheet).
  assert.match(menu, /checked\?: boolean;/);
  assert.match(menu, /role=\{it\(\)\.checked !== undefined \? "menuitemcheckbox" : "menuitem"\}/);
  assert.match(menu, /aria-checked=\{it\(\)\.checked !== undefined \? \(it\(\)\.checked \? "true" : "false"\) : undefined\}/);
  assert.match(menu, /<Show when=\{it\(\)\.checked\}>\s*<Ic i="i-check" class="ic s cxm-chk" \/>/);
  assert.match(src("design/context-menu.css"), /\.cxm-i \.cxm-chk\{[^}]*margin-inline-start:auto/);
  // Offered on the threads the thread's own More offers it on (Thread.tsx `autoSettles`, the hub's auto_settle::listed).
  const body = host.match(/const autoSettles = [\s\S]*?\n  \};/)[0];
  for (const want of [/typeof ws\?\.auto_settle_after_ms !== "number"/, /kind === "routine" \|\| kind === "channel"/, /!!origin\?\.hidden/, /\?\.as\) === "helper"/, /r\.assistant != null/, /str\(ws\.assistant_thread\) === id/, /const hive = !roleId \|\| \(str\(role\?\.id\) === roleId && role\?\.project_role === "hive"\)/, /!str\(r\.project\) \|\| hive \|\| movedIn\(kind, r\.outcomes, /]) assert.match(body, want);
  assert.match(host, /import \{ movedIn \} from "\.\.\/thread\/messageable";/, "the shared rule, never a copy of it");
  // M1: the roles it reads are watched, all of them (a thread's Hive role read as it comes), never peeked at the press.
  assert.match(host, /const roles = useRows\("role", \(\) => \(\{ kind: "role" \}\)\);/);
  assert.match(body, /const role = roleId \? \(roles\(\)\.find\(\(x\) => str\(x\.id\) === roleId\) \?\? null\) : null;/);
  assert.doesNotMatch(body, /the\(\)\.row\("role"/);
  assert.match(host, /if \(autoSettles\(id, row\)\) \{/);
  assert.match(host, /checked: kept, run: \(\) => setAutoSettleSaid\(id, kept\)/);
  // Snooze: always a submenu while unsettled; while snoozed, Unsnooze (when it wakes) and a rule above the times.
  assert.match(host, /const wake: CtxLine\[\] = until \? \[\{ id: "unsnooze", label: "Unsnooze", hint: wakeLabel\(until\), run: \(\) => void snooze\(id, null\) \}, "-"\] : \[\];/);
  assert.match(host, /\{ id: "snooze", label: "Snooze", icon: "i-clock", hint: until \? wakeLabel\(until\) : undefined, sub: \[\.\.\.wake, \.\.\.times\] \}/);
  // Copy ID beside Copy link.
  assert.match(host, /const copyId: CtxLine = \{ id: "copy-id", label: "Copy ID", icon: "i-copy", run: \(\) => void copyEntityId\("thread", id\) \};/);
  assert.match(host, /\[\{ id: "copy-link", [^\]]*\}, \.\.\.also\]/);
  // Open in split pane: a registered opener's first, else the thread's own split (Wave N12), as ThreadActions offers it.
  assert.match(host, /else if \(split\?\.kind === "thread" && !split\.settled && canSplitPane\(\) && !!primary\(\) && primary\(\)!\.id !== split\.id\)/);
  assert.match(host, /run: \(\) => void openInSplitPane\(id, p\.project\)/);
  // One menu on screen: this one closes the kit's popover menus as it opens; theirs opening (or More pressed) closes it.
  assert.match(menu, /export function openContextMenu\(spec: CtxOpenSpec\): number \{\n  dismissPopoverMenus\(\);/);
  // M2: one list of the kit's popover menus (ContextMenu.tsx), both selectors made from it; the host imports its
  // selector, never a second string kept by hand beside it.
  const parts = new Function(`return ${menu.match(/const POPOVER_PARTS = (\[.*\]) as const;/)[1]}`)();
  assert.deepEqual(parts, [".rmn", ".snz", ".upop", '[data-slot="menu-content"]']);
  assert.match(menu, /export const POPOVER_MENU = POPOVER_PARTS\.join\(", "\);/);
  assert.match(menu, /export const POPOVER_MENUS = POPOVER_PARTS\.map\(\(s\) => `\$\{s\}:popover-open`\)\.join\(", "\);/);
  assert.match(menu, /open = \[\.\.\.document\.querySelectorAll\(POPOVER_MENUS\)\];/);
  assert.match(host, /import \{ ContextMenuLayer, POPOVER_MENU, [^}]*\} from "\.\/ContextMenu";/);
  assert.doesNotMatch(host, /const POPOVER_MENUS? =/, "no copy of the selector in the host");
  assert.doesNotMatch(host, /['"]\.(?:upop|rmn|snz)[,'"]/, "no hand-kept popover selector string in the host");
  // A hover tip (`.tipp`, a `.upop` too: settings/Tip.tsx) opening never closes the context menu; a menu does.
  assert.match(host, /newState !== "open" \|\| !t\?\.matches\?\.\(POPOVER_MENU\) \|\| t\.matches\("\.tipp"\) \|\| t\.closest\("\.cxm-layer, \[data-u-leave\]"\)\) return;/);
  assert.match(src("settings/Tip.tsx"), /class=\{props\.class \? `tipp upop \$\{props\.class\[1\]\}` : "tipp upop"\}/, "the tip this passes over");
  // A kit menu keeps its own open state: closed by its own Escape at its root (never hidden under it, which would leave
  // it thinking it is open, its trigger dead); only a plain popover is hidden.
  assert.match(menu, /if \(el\.matches\("\[data-nested\]"\)\) continue;/);
  // Nor one closed already and only seen leaving (N9d): the Escape it would not take goes on to what is under it.
  assert.match(menu, /if \(el\.matches\("\[data-closed\], \[data-u-leave\]"\)\) continue;/);
  assert.match(menu, /if \(el\.matches\("\[data-slot\]"\)\) el\.dispatchEvent\(new KeyboardEvent\("keydown", \{ key: "Escape"/);
  assert.match(menu, /else \(el as HTMLElement\)\.hidePopover\?\.\(\);/);
  assert.match(host, /document\.addEventListener\("toggle", onToggle, true\)/);
  assert.match(host, /document\.removeEventListener\("toggle", onToggle, true\)/);
  assert.match(host, /newState !== "open"/);
  assert.match(host, /closest\?\.\("\.row-more"\)\) closeContextMenu\(false\)/);
  // The hold's own lift is never a pick: its click is swallowed wherever it lands (a row moved under the finger too).
  assert.match(host, /heldFinger = p\.id;/);
  assert.match(host, /if \(e\.type === "pointerup"\) liftClickUntil = Date\.now\(\) \+ 500;/);
  assert.match(host, /liftClickUntil = 0;\n\s*swallowUntil = 0;/, "the lift's click spends the hold's window: a tap after it is a tap");
  assert.equal(host.match(/if \(heldSel\) selectAgain\(heldSel\);/g).length, 2, "the selection from before the hold put back at its lift, and past the lift's own mouse events");
  assert.match(host, /const onClick = \(e: MouseEvent\) => \{\n\s*if \(liftClickUntil && Date\.now\(\) <= liftClickUntil\) \{/);
  // M3: a right click's press is taken and let go before anything returns.
  assert.match(host, /const onMenu = \(e: MouseEvent\) => \{\n(?:\s*\/\/.*\n)*\s*const down = rightDown;\n\s*rightDown = null;\n\s*const t = e\.target/);
  assert.equal(host.match(/rightDown = null/g).length, 1, "let go in one place only");
  // M1: a bare caret kept to put back (never counted as selected words), on the right click's and the hold's paths.
  assert.match(host, /const picked = !s\.isCollapsed && !!s\.toString\(\)\.trim\(\);/);
  assert.match(host, /const selectedIn = \(el: Element, sel: Sel\) => sel\.picked && /);
  assert.match(host, /const sel = selectionNow\(\);\n\s*if \(sel\.picked\) return said\([^\n]*\);[\s\S]*?press = \{[^}]*?\n\s*sel,\n/);
  assert.match(host, /selectAgain\(p\.sel\);/);
  assert.match(host, /if \(before\) selectAgain\(before\);/);
  // M2: a chip's title alone, never its status word.
  assert.match(host, /n\.querySelector\("\.echt"\)/);
  assert.match(host, /"\.sr, \.echs, /);
});

test("a held finger's page: nothing selected or lifted while it holds or its menu is up, every word selectable at rest", () => {
  const css = src("design/context-menu.css");
  const host = src("kit/ContextMenuHost.tsx");
  assert.match(css, /\n\.cxm-layer,\.cxm-layer \*\{-webkit-user-select:none;user-select:none;-webkit-touch-callout:none;-webkit-user-drag:none\}/);
  assert.match(css, /\n\[data-ctx-lock\],\[data-ctx-lock\] \*,\n:root\[data-ctx-open\],:root\[data-ctx-open\] \*\{-webkit-user-select:none!important;user-select:none!important;-webkit-touch-callout:none!important;-webkit-user-drag:none!important\}/);
  // Marked as a finger lands, but nothing restyled then: every tap and scroll begun on a row would wait for the page.
  for (const f of ["design/context-menu.css", "design/settle-touch.css", "shell/sidebar-reorder.css"]) assert.doesNotMatch(src(f).replace(/\/\*[\s\S]*?\*\//g, ""), /data-ctx-hold|data-sweeping-hold/, f);
  // At rest: wherever a finger may press, an iPad with a trackpad too; never a file a notice shows whole, nor a chip in
  // the middle of a message's words, which a copied message would then leave out.
  const rest = css.match(/@media \(any-pointer:coarse\)\{\n([\s\S]*?)\n\}/)[1].split("\n").map((l) => l.trim());
  assert.deepEqual(rest, [
    "li.trw[data-row-id],li.swr[data-row-id],[data-thread-id],button[data-project],[data-deliverable]:not(.akn-file){-webkit-touch-callout:none;-webkit-user-select:none;user-select:none}",
    "[data-deliverable] .dlc-live{-webkit-user-select:text;user-select:text}",
    "[data-entity][data-kind],.akn-file :is(img,canvas,video){-webkit-touch-callout:none}",
  ]);
  // The browser's own drag is stopped at the window, before the row's own drag on its pointer hears it and lets go.
  assert.match(host, /window\.addEventListener\("dragstart", onNativeDrag, true\);/);
  assert.match(host, /const onNativeDrag = [\s\S]*?e\.preventDefault\(\);\n\s*e\.stopImmediatePropagation\(\);/);
});

/** A sheet's text a character at a time, a string or an escape whole. */
const CSS_PARTS = /"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|\\[\s\S]|[\s\S]/g;
/** `text` cut at each `sep` that stands in no string, parenthesis or bracket. */
function cut(text, sep) {
  const out = [""];
  let deep = 0;
  for (const [part] of text.matchAll(CSS_PARTS)) {
    if (part === sep && !deep) {
      out.push("");
      continue;
    }
    if (part === "(" || part === "[") deep++;
    else if (part === ")" || part === "]") deep--;
    out[out.length - 1] += part;
  }
  return out.map((x) => x.trim()).filter(Boolean);
}

/** Each `-webkit-user-drag` a sheet sets, in order: the at-rules it stands in, one selector (nesting resolved), its value. */
function userDrags(css) {
  const tidy = (x) => x.trim().replace(/\s+/g, " ").replace(/\s*([,>])\s*/g, "$1");
  const out = [];
  const open = [{ at: [], sels: [] }];
  let said = "";
  const declare = () => {
    const [, value] = /^-webkit-user-drag\s*:\s*([\s\S]+)$/i.exec(said.trim()) ?? [];
    if (value) for (const sel of open.at(-1).sels) out.push({ at: open.at(-1).at.join(" "), sel, value: value.toLowerCase().replace(/\s*!\s*important$/, "!important") });
    said = "";
  };
  for (const [part] of css.replace(/\/\*[\s\S]*?\*\//g, " ").matchAll(CSS_PARTS)) {
    if (part === "{") {
      const { at, sels } = open.at(-1);
      const head = said.trim();
      if (head.startsWith("@")) open.push({ at: [...at, tidy(head).replace(/: /g, ":")], sels });
      else {
        const own = cut(head, ",").map(tidy);
        open.push({ at, sels: sels.length ? sels.flatMap((p) => own.map((o) => (o.includes("&") ? o.replaceAll("&", p) : `${p} ${o}`))) : own });
      }
      said = "";
    } else if (part === "}") {
      declare();
      open.pop();
    } else if (part === ";") declare();
    else said += part;
  }
  assert.equal(open.length, 1, "every brace closed");
  return out;
}

const FINGER_ALONE = "@media (any-hover:none) and (any-pointer:coarse)";
/** What a sheet lets the browser lift, and which of it is not let go, by the same selector further down, where there is only a finger. */
function nativeLifts(css) {
  const all = userDrags(css);
  const lifts = all.filter((d) => /^element\b/.test(d.value));
  const kept = lifts.filter((l) => !all.slice(all.indexOf(l) + 1).some((d) => d.sel === l.sel && d.value === l.value.replace("element", "none") && d.at === `${l.at} ${FINGER_ALONE}`.trim()));
  const names = (of) => [...new Set(of.map((d) => d.sel))];
  return { lifts: names(lifts), kept: names(kept) };
}

test("what the browser may lift is let go where there is only a finger, in every sheet", () => {
  const lifts = {};
  const kept = {};
  for (const f of readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".css")).sort()) {
    const found = nativeLifts(src(f));
    if (found.lifts.length) lifts[f] = found.lifts;
    if (found.kept.length) kept[f] = found.kept;
  }
  assert.deepEqual(lifts, {
    // An outcome's row in the ledger.
    "outcome/ledger.css": ['.led-r[draggable="true"]'],
    // A project's heading, then its button, a discussion, an outcome, a View in the sidebar and in its index.
    "shell/sidebar-reorder.css": ['.pjl[draggable="true"]', '.rail>button[draggable="true"]', '.col li.trw[draggable="true"]', '.col li.og[draggable="true"]', '.col li.vw-li[draggable="true"]', 'li.vw-irow[draggable="true"]'],
  }, "what the browser may lift");
  // The heading alone keeps it: it has no menu and no drag on its pointer for the browser's to take.
  assert.deepEqual(kept, { "shell/sidebar-reorder.css": ['.pjl[draggable="true"]'] }, "no lift of the browser's own where there is only a finger");
});

test("a lift is found whatever else its rule says, and let go only by its own selector, after it, for a finger alone", () => {
  const off = (sel) => `@media (any-hover: none) and (any-pointer: coarse) { ${sel} { color: red; -webkit-user-drag: none } }`;
  const kept = (css) => nativeLifts(css).kept;
  for (const rule of [
    ".new{-webkit-user-drag:element}",
    ".new{-webkit-user-drag:element;cursor:grab}",
    ".new {\n  cursor: grab;\n  -webkit-user-drag: element;\n}",
    '.new{content:"};";/* } */-webkit-user-drag:ELEMENT}',
    "@media (hover:hover){.new{cursor:grab;-webkit-user-drag:element}}",
    ".new{&:hover{color:red}-webkit-user-drag:element}",
  ]) assert.deepEqual(kept(rule), [".new"], rule);
  assert.deepEqual(kept(".a{cursor:grab;& .b,>.c{-webkit-user-drag:element}}"), [".a .b", ".a >.c"], "nested");
  assert.deepEqual(kept(`.a :hover{-webkit-user-drag:element}${off(".a:hover")}`), [".a :hover"], "another selector's");
  const lift = ".a,.b:is(.c,.d){-webkit-user-drag:element;cursor:grab}";
  assert.deepEqual(kept(lift + off(".a,.b:is(.c,.d)")), []);
  assert.deepEqual(kept(lift + off(".a")), [".b:is(.c,.d)"], "one of two let go");
  assert.deepEqual(kept(off(".a,.b:is(.c,.d)") + lift), [".a", ".b:is(.c,.d)"], "let go before it is lifted");
  assert.deepEqual(kept(`${lift}@media (any-pointer:coarse){.a,.b:is(.c,.d){-webkit-user-drag:none}}`), [".a", ".b:is(.c,.d)"], "a trackpad's too");
  assert.deepEqual(kept(`.a{-webkit-user-drag:element!important}${off(".a")}`), [".a"], "outweighed");
});

/**
 * M3: whether a right click that opened no menu may be tried once more at a fresh point. Only a layout shift between
 * the point picked and the press is: nothing of the five under it (`no target`), or the browser's own menu for where it
 * landed (a field or code, `native`; a link, `link`), with nothing of the person's (Shift, selected words, a handler
 * that took it). Any other miss is the product's: the test fails on it, never retries past it. Kept the same in
 * n9c-context-menu-shots.mjs (checked below).
 */
function retryableMiss(why) {
  if (why === "no target") return true;
  const m = /^browser's: [a-z]+ (\{.*\})$/.exec(String(why ?? ""));
  if (!m) return false;
  let f;
  try {
    f = JSON.parse(m[1]);
  } catch {
    return false;
  }
  return f.shift === false && f.selected === false && f.taken === false && (f.native === true || f.link === true);
}

test("M3: a right click retried only past a layout shift, never past the product's own miss", () => {
  const facts = (o) => `browser's: message ${J({ shift: false, native: false, selected: false, link: false, taken: false, ...o })}`;
  for (const why of ["no target", facts({ link: true }), facts({ native: true }), `browser's: deliverable ${J({ shift: false, native: false, selected: false, link: true, taken: false })}`]) assert.equal(retryableMiss(why), true, why);
  assert.equal(retryableMiss(`browser's: message {"shift":false,"native":false,"selected":false,"link":true,"taken":false}`), true);
  for (const why of ["a held finger's", "the key's", "touch, the device's", "touch", "nothing to show: message", "no element", "opened message", "", null, undefined, facts({ link: true, selected: true }), facts({ native: true, shift: true }), facts({ link: true, taken: true }), facts({}), "browser's: message {not json"]) assert.equal(retryableMiss(why), false, String(why));
  // The shots' copy is this one.
  const fn = (text) => text.match(/function retryableMiss\(why\) \{[\s\S]*?\n\}/)[0];
  assert.equal(fn(readFileSync(join(here, "n9c-context-menu-shots.mjs"), "utf8")), fn(readFileSync(fileURLToPath(import.meta.url), "utf8")));
});

test("the shots press where the tests do: one stillPoint, centre and textAt, kept the same", () => {
  const points = (text) => text.match(/\/\*\* Frames a point must stand still[\s\S]*?"the message's words"\);/)?.[0];
  const mine = points(readFileSync(fileURLToPath(import.meta.url), "utf8"));
  assert.ok(mine);
  assert.equal(points(readFileSync(join(here, "n9c-context-menu-shots.mjs"), "utf8")), mine);
});

// ── The app ───────────────────────────────────────────────────────────────────────────────────────────────────────

const HUB = resolve(here, "../../../target/release/pill-hub");
const cmd = (hub, name, args, as = null) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub, ...(as ? ["--as-thread-id", as] : [])]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const hasBrowser = !!process.env.CHROME;
const skip = hasBrowser ? false : "CHROME is not set (a headless Chrome and a release pill-hub run the app)";

const ROW = `document.querySelector('.col li.trw[data-row-id]')`;
const state = (app) => app.run(`__pillContextMenu.state()`);
const menuRect = (app) => app.run(`(() => { const m = document.querySelector('.cxm:not(.cxm-sub)'); if (!m) return null; const r = m.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, vw: innerWidth, vh: innerHeight, rows: [...m.querySelectorAll('.cxm-i')].map((b) => Math.round(b.getBoundingClientRect().height)) }; })()`);
/**
 * The open menu at rest: it, its submenu and its card placed, their way in over, and the fade of its rows drawn (it follows
 * the scroll a frame late). Until then they measure as they start (a mouse's menu from 97% of its size, a card from 96%),
 * and a busy machine may draw no frame of it for half a second: so waited for, never given a time. A working thread's
 * pulse in the card never ends, so it is not waited for.
 */
const menuAtRest = async (app) => {
  await app.until(`(() => { const l = document.querySelector('.cxm-layer:not([data-u-leave])'); return !!l?.querySelector('.cxm[data-placed]') && !l.querySelector('.cxm:not([data-placed])') && l.getAnimations({ subtree: true }).every((a) => a.timeline !== document.timeline || a.playState !== 'running' || a.effect.getComputedTiming().endTime === Infinity); })()`, 10_000);
  await placedAgain(app);
};
/** Frames a point must stand still for before it is pressed. */
const STILL_FRAMES = 10;
/**
 * Where to press on `expr`: the point `find` (a page function's source: the element to `{ on, x, y }`, or null) gives
 * for it, once the same thing stood on screen at the same point for STILL_FRAMES frames; brought into view whenever it
 * is not. The app moves a scroll the test makes: a list just shown is put back where it was every frame for a second
 * (shell/sidebarScroll.ts), a thread still opening at its foot (thread/follow.ts), so a point read once may be another
 * row's by the press. One that never stands still fails here, saying where it was, never a press on something else.
 */
async function stillPoint(app, expr, find, what) {
  const got = await app.run(`new Promise((done) => {
    const find = ${find};
    const end = performance.now() + 10_000;
    let last = null, still = 0;
    const look = () => {
      const e = ${expr};
      const now = e ? find(e) : null;
      still = now && last && now.on === last.on && now.x === last.x && now.y === last.y ? still + 1 : 0;
      last = now;
      if (still >= ${STILL_FRAMES}) return done({ x: now.x, y: now.y });
      if (performance.now() > end) {
        const r = e?.getBoundingClientRect();
        return done({ lost: { point: now && { x: now.x, y: now.y }, box: r ? [r.left, r.top, r.right, r.bottom].map(Math.round) : null, vw: innerWidth, vh: innerHeight } });
      }
      if (e && !now) e.scrollIntoView({ block: "center" });
      requestAnimationFrame(look);
    };
    look();
  })`);
  if (got.lost) assert.fail(`${what} never stood still on screen: ${J(got.lost)}`);
  return got;
}

/** The middle of an element (80px in at most), with the element itself, or something in it, under the point. */
const centre = (app, expr) =>
  stillPoint(app, expr, `(e) => {
    const r = e.getBoundingClientRect();
    const x = Math.round(r.left + Math.min(r.width / 2, 80)), y = Math.round(r.top + r.height / 2);
    const at = document.elementFromPoint(x, y);
    return at && e.contains(at) ? { on: e, x, y } : null;
  }`, expr);

/** A point on a message's own words: never a link, code, a chip or a time (the browser's menu wins there). */
const textAt = (app, scope) =>
  stillPoint(app, scope, `(root) => {
    const bad = "a, code, pre, button, time, .txs, .sr, [data-entity], [aria-hidden=true], input, textarea, [contenteditable]";
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      const s = n.textContent.search(/\\S/);
      if (s < 0 || n.textContent.trim().length < 4 || n.parentElement.closest(bad)) continue;
      const r = document.createRange();
      r.setStart(n, s);
      r.setEnd(n, Math.min(n.length, s + 3));
      const b = r.getBoundingClientRect();
      if (!b.width || !b.height) continue;
      const x = Math.round(b.left + b.width / 2), y = Math.round(b.top + b.height / 2);
      const at = document.elementFromPoint(x, y);
      if (at && root.contains(at) && !at.closest(bad)) return { on: n, x, y };
    }
    return null;
  }`, "the message's words");

/**
 * The lean seed's first discussion, open, its reply told to its end and drawn, its composer ready. The reply streams for
 * some seconds after the demo starts (longer on a busy machine), and the thread follows its foot meanwhile: a message
 * measured then is pages above the screen by the press.
 */
async function openTold(app) {
  const disc = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
  const row = `__pill.the().row('thread', ${J(disc.id)})`;
  await app.run(`__pill.go({ project: ${J(disc.project)}, screen: { kind: "thread", id: ${J(disc.id)} } })`);
  await app.until(`((r) => !!r?.last_turn && !r.turn && r.state !== 'running' && r.state !== 'queued')(${row})`, 60_000).catch(async () => {
    assert.fail(`the seeded reply never ended: ${J(await app.run(`((r) => r && { state: r.state, turn: r.turn, last_turn: r.last_turn })(${row})`))}`);
  });
  await app.until(`!!document.querySelector('.th article.ag[data-k] .txb') && !!document.querySelector('.th .cmp [contenteditable=true], .th .cmp textarea')`, 20_000);
  return disc;
}

/**
 * A right click on a message's own words, once more at a fresh point when the first landed where the browser's menu
 * wins (a thread that follows its foot can move between the point picked and the press): the menu and where it was.
 */
async function rightClickWords(app, scope, what, before = async () => {}) {
  let at = await textAt(app, scope);
  await before();
  await rightClick(app, at.x, at.y);
  if (!(await state(app))) {
    // M3: why first, said; a miss of the product's own fails here, never hidden by the second try.
    const why = await app.run(`__pillContextMenu.why()`);
    console.warn(`n9c: no menu on ${what} at the first right click (${why}); once more at a fresh point`);
    assert.ok(retryableMiss(why), `no menu on ${what}, and not for a layout shift: ${J({ why, at })}`);
    at = await textAt(app, scope);
    await before();
    await rightClick(app, at.x, at.y);
  }
  return { s: await opened(app, at, what), at };
}

/** The menu a right click at `at` opened, or a failure that says what was under the pointer and why none opened. */
async function opened(app, at, what) {
  const s = await state(app);
  if (s) return s;
  const seen = await app.run(`(() => { const e = document.elementFromPoint(${at.x}, ${at.y}); return { at: ${J(at)}, tag: e?.tagName, cls: String(e?.className ?? "").slice(0, 80), why: __pillContextMenu.why(), sent: window.__cm, sel: getSelection().toString().length, screen: location.hash }; })()`);
  assert.fail(`no menu on ${what}: ${J(seen)}`);
}

/** A right click at a point (Shift with `shift`): the mouse's own; a synthetic one where headless sends no menu. */
async function rightClick(app, x, y, { shift = false } = {}) {
  await app.run(`(window.__cm = 0, window.__cmOff?.(), (() => { const on = () => window.__cm++; document.addEventListener('contextmenu', on, true); window.__cmOff = () => document.removeEventListener('contextmenu', on, true); })(), true)`);
  const modifiers = shift ? 8 : 0;
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, modifiers });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "right", buttons: 2, clickCount: 1, modifiers });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "right", buttons: 0, clickCount: 1, modifiers });
  await sleep(120);
  if (!(await app.run(`window.__cm`))) await app.run(`document.elementFromPoint(${x}, ${y}).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, composed: true, clientX: ${x}, clientY: ${y}, button: 2, shiftKey: ${shift} }))`);
  await sleep(80);
}
async function key(app, key, { code = key, vk = 0, shift = false } = {}) {
  const modifiers = shift ? 8 : 0;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: vk, modifiers });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk, modifiers });
  await sleep(60);
}
const touch = (app, type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" || type === "touchCancel" ? [] : [{ x, y, id: 1 }] });
async function byTouch(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

test("with a mouse at 1440: a thread's, a project's, a file's, a message's and a chip's menus; Shift and fields keep the browser's", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedTextDeliverable } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3`, 20_000);
    await app.until(`typeof __pillContextMenu === 'object'`);

    // A thread's row: its rows in order, a real command each.
    const id = await app.run(`${ROW}.dataset.rowId`);
    let at = await centre(app, ROW);
    await rightClick(app, at.x, at.y);
    let s = await state(app);
    assert.ok(s, "a right click on a row opens its menu");
    // On the body, outside the boards' scoped icon rule: its icons are still drawn as lines, never filled.
    assert.deepEqual(await app.run(`(() => { const c = getComputedStyle(document.querySelector('.cxm .cxm-ic')); return [c.fill, c.stroke !== 'none']; })()`), ["none", true], "menu icons are lines");
    assert.equal(s.target.kind, "thread");
    assert.equal(s.target.id, id);
    const order = ["open", "pin", "move", "snooze", "settle", "copy-link", "new-window"];
    assert.deepEqual(s.rows.filter((r) => order.includes(r)), order.filter((r) => s.rows.includes(r)), "in the spec's order");
    for (const r of ["pin", "move", "snooze", "settle", "copy-link"]) assert.ok(s.rows.includes(r), `${r} in ${J(s.rows)}`);
    assert.ok(!s.rows.includes("split"), "no Open in split without a split opener");
    await menuAtRest(app);
    let rect = await menuRect(app);
    assert.ok(Math.abs(rect.l - at.x) <= 1 && Math.abs(rect.t - at.y) <= 1, `at the pointer: ${J({ rect, at })}`);
    assert.ok(rect.rows.every((h) => h === 32), `compact rows with a mouse: ${J(rect.rows)}`);
    assert.equal(await app.run(`document.activeElement?.classList.contains('cxm')`), true, "the menu has the keys");

    // Snooze's times beside it, by the keys: Down to Snooze, Right opens, Left closes, Escape closes the menu.
    for (let i = 0; i < 12 && (await app.run(`document.activeElement?.dataset.id`)) !== "snooze"; i++) await key(app, "ArrowDown", { vk: 40 });
    assert.equal(await app.run(`document.activeElement?.dataset.id`), "snooze");
    await key(app, "ArrowRight", { vk: 39 });
    await app.until(`!!document.querySelector('.cxm-sub[data-placed]')`);
    const sub = await app.run(`(() => { const p = document.querySelector('.cxm:not(.cxm-sub)').getBoundingClientRect(), q = document.querySelector('.cxm-sub').getBoundingClientRect(); return { beside: Math.abs(q.left - p.right - 2) <= 0.5, rows: document.querySelectorAll('.cxm-sub .cxm-i').length, focused: document.activeElement?.closest('.cxm-sub') !== null, expanded: document.querySelector('.cxm-i[data-id=snooze]').getAttribute('aria-expanded') }; })()`);
    assert.deepEqual([sub.beside, sub.rows >= 3, sub.focused, sub.expanded], [true, true, true, "true"], J(sub));
    await key(app, "ArrowLeft", { vk: 37 });
    assert.equal(await app.run(`!!document.querySelector('.cxm-sub')`), false, "Left closes the submenu");
    assert.equal(await app.run(`document.activeElement?.dataset.id`), "snooze", "the focus back on its row");
    await key(app, "Escape", { vk: 27 });
    assert.equal(await state(app), null, "Escape closes it");

    // Pin, picked: the hub's row says so; Unpin from the same menu puts it back.
    await rightClick(app, at.x, at.y);
    const pinned0 = rows(app.hub, "thread").find((t) => t.id === id)?.pinned === true;
    await app.run(`document.querySelector('.cxm-i[data-id=pin]').click()`);
    assert.equal(await state(app), null, "a pick closes the menu");
    await app.until(`__pill.the().row('thread', ${J(id)})?.pinned === ${!pinned0}`, 10_000);
    await sleep(300);
    at = await centre(app, `document.querySelector('.col li.trw[data-row-id=${id}]')`);
    await rightClick(app, at.x, at.y);
    assert.equal(await app.run(`document.querySelector('.cxm-i[data-id=pin] .cxm-l').textContent`), pinned0 ? "Pin" : "Unpin");
    await app.run(`document.querySelector('.cxm-i[data-id=pin]').click()`);
    await app.until(`__pill.the().row('thread', ${J(id)})?.pinned === ${pinned0}`, 10_000);

    // Open in split: a row only while an opener is registered.
    await sleep(300);
    at = await centre(app, `document.querySelector('.col li.trw[data-row-id=${id}]')`);
    await app.run(`window.__splitOff = __pillContextMenu.registerSplitOpener((t) => (window.__split = t))`);
    await rightClick(app, at.x, at.y);
    assert.ok((await state(app)).rows.includes("split"));
    await app.run(`document.querySelector('.cxm-i[data-id=split]').click()`);
    assert.deepEqual(await app.run(`window.__split`), { kind: "thread", id, project });
    await app.run(`window.__splitOff()`);

    // Shift keeps the browser's own menu.
    await rightClick(app, at.x, at.y, { shift: true });
    assert.equal(await state(app), null, "Shift: never the app's menu");

    // Near the window's corner: flipped, 8px inside.
    await app.run(`__pillContextMenu.open(${ROW}, { x: innerWidth - 2, y: innerHeight - 2 })`);
    await app.until(`!!document.querySelector('.cxm[data-placed]')`);
    await sleep(250); // settled: its open animation's scale done
    rect = await menuRect(app);
    assert.ok(rect.l >= 8 && rect.t >= 8 && rect.r <= rect.vw - 8 && rect.b <= rect.vh - 8, J(rect));
    await app.run(`__pillContextMenu.close()`);

    // The keys: Shift+F10 on a focused row opens it with the first row focused; Escape gives the focus back.
    await app.run(`document.querySelector('.col li.trw[data-row-id=${id}] > .row').focus()`);
    await key(app, "F10", { vk: 121, shift: true });
    s = await state(app);
    assert.ok(s && s.target.id === id, "Shift+F10 opens the focused row's menu");
    assert.equal(await app.run(`document.activeElement?.classList.contains('cxm-i')`), true, "its first row focused");
    await key(app, "Escape", { vk: 27 });
    assert.equal(await app.run(`document.activeElement?.closest('li.trw')?.dataset.rowId`), id, "the focus back on the row");

    // A project in the rail.
    const pAt = await centre(app, `document.querySelector('.rail button[data-project]')`);
    await rightClick(app, pAt.x, pAt.y);
    s = await opened(app, pAt, "a project");
    assert.equal(s.target.kind, "project");
    for (const r of ["open", "new", "copy-link"]) assert.ok(s.rows.includes(r), r);
    await app.run(`document.querySelector('.cxm-i[data-id=new]').click()`);
    await app.until(`location.hash.endsWith('/new')`);

    // A file in a thread: Open beside, Open expanded, Pin to sidebar, its links.
    const seeded = seedTextDeliverable(app.hub, { name: "Launch plan.md", mime: "text/markdown", text: "# Launch plan\n\nShip the context menus.\n" });
    await app.run(`__pill.go({ project: ${J(seeded.project)}, screen: { kind: "thread", id: ${J(seeded.thread)} } })`);
    await app.until(`!!document.querySelector('[data-deliverable=${seeded.deliverable}]')`, 30_000);
    const dAt = await centre(app, `document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head')`);
    await rightClick(app, dAt.x, dAt.y);
    s = await opened(app, dAt, "a file");
    assert.equal(s.target.kind, "deliverable");
    for (const r of ["beside", "expanded", "pin", "copy-link"]) assert.ok(s.rows.includes(r), `${r} in ${J(s.rows)}`);
    await app.run(`document.querySelector('.cxm-i[data-id=expanded]').click()`);
    await app.until(`location.hash.includes('deliverable/${seeded.deliverable}')`);

    // A message, and the composer's own menu left alone.
    const disc = await openTold(app);
    const words1 = await rightClickWords(app, `document.querySelector('.th article.ag[data-k] .txb')`, "a message");
    const mAt = words1.at;
    s = words1.s;
    assert.equal(s.target.kind, "message");
    for (const r of ["copy", "quote", "copy-link"]) assert.ok(s.rows.includes(r), `${r} in ${J(s.rows)}`);
    // A scroll the app makes (a thread following its foot) leaves it open; the wheel turned outside it closes it.
    await app.run(`(() => { const m = document.querySelector('.th .msgs'); m.scrollTop = Math.max(0, m.scrollTop - 40); m.dispatchEvent(new Event('scroll')); return true; })()`);
    await sleep(150);
    assert.ok(await state(app), "a scroll the app makes leaves the menu open");
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 40, y: 400, deltaX: 0, deltaY: 60 });
    await sleep(150);
    assert.equal(await state(app), null, "the wheel outside it closes it");

    // A Mac picks the word under the pointer before it sends the menu (Blink's and WebKit's select-on-context-click),
    // stood in for here: the app's menu still opens, and the picked word is let go.
    await app.run(`(() => { const pick = (e) => { const c = document.caretRangeFromPoint(e.clientX, e.clientY); if (!c || c.startContainer.nodeType !== 3) return; const n = c.startContainer, w = document.createRange(); w.setStart(n, Math.max(0, c.startOffset - 2)); w.setEnd(n, Math.min(n.length, c.startOffset + 2)); getSelection().removeAllRanges(); getSelection().addRange(w); }; window.__macPick = pick; window.addEventListener('contextmenu', pick, true); getSelection().removeAllRanges(); return true; })()`);
    await rightClick(app, mAt.x, mAt.y);
    s = await opened(app, mAt, "a message, as a Mac picks its word");
    assert.equal(s.target.kind, "message");
    assert.equal(await app.run(`getSelection().toString()`), "", "the word the browser picked is let go");
    await key(app, "Escape", { vk: 27 });
    assert.equal(await state(app), null, `Escape closed it before the next press: focus on ${await app.run(`String(document.activeElement?.className ?? "")`)}`);
    // Words selected before the press: the browser's own menu (Copy) is the one for them, Mac or not. Real words, from
    // the first letter at the point, never a run of white space.
    const picked = await app.run(`(() => { const c = document.caretRangeFromPoint(${mAt.x}, ${mAt.y}); const n = c.startContainer; const from = Math.max(0, n.textContent.search(/\\S/)); const w = document.createRange(); w.setStart(n, from); w.setEnd(n, Math.min(n.length, from + 12)); getSelection().removeAllRanges(); getSelection().addRange(w); return getSelection().toString(); })()`);
    assert.ok(picked.trim().length > 0, `words selected: ${J(picked)}`);
    await rightClick(app, mAt.x, mAt.y);
    const kept = await state(app);
    assert.equal(kept, null, `selected words keep the browser's menu: ${J({ why: await app.run(`__pillContextMenu.why()`), picked, sel: await app.run(`getSelection().toString()`) })}`);
    await app.run(`(window.removeEventListener('contextmenu', window.__macPick, true), getSelection().removeAllRanges(), true)`);

    // Copy message and Quote in reply keep a chip's words: its title, else its id.
    const words = await app.run(`(() => { const a = document.createElement('article'); a.className = 'ag'; a.dataset.k = 'x'; a.innerHTML = '<div class="txb"><p>See <button class="ech" data-entity="thr_01ABC" data-kind="thread"><svg aria-hidden="true"></svg>Build queue load test</button> for the address, and <button class="ech" data-entity="prj_01XYZ" data-kind="project"></button>.</p></div>'; return __pillContextMenu.words(a); })()`);
    assert.equal(words, "See Build queue load test for the address, and prj_01XYZ.");
    const cAt = await centre(app, `document.querySelector('.th .cmp [contenteditable=true], .th .cmp textarea')`);
    await rightClick(app, cAt.x, cAt.y);
    assert.equal(await state(app), null, "a field keeps the browser's menu");

    // An entity chip: its hover card goes as the menu comes.
    await app.run(`(() => { const c = document.querySelector('.th .comp'); const w = document.createElement('div'); w.id = 'cxw'; w.className = 'pz-w'; w.style.cssText = 'padding:12px 16px'; c.before(w); __pillWords.mount(w, { text: ${J(`See ${disc.id} for the address.`)}, thread: ${J(disc.id)} }); return true; })()`);
    await app.until(`!!document.querySelector('#cxw .ech[data-entity]')`, 10_000);
    const eAt = await centre(app, `document.querySelector('#cxw .ech[data-entity]')`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: eAt.x, y: eAt.y });
    await app.until(`!!document.querySelector('.ehc[data-open]')`, 5000).catch(() => null);
    await rightClick(app, eAt.x, eAt.y);
    s = await opened(app, eAt, "a chip");
    assert.equal(s.target.kind, "entity");
    for (const r of ["open", "copy-id", "copy-link"]) assert.ok(s.rows.includes(r), `${r} in ${J(s.rows)}`);
    // Closed by the press (EntityHover's own pointerdown), its leaving drawn: waited for, never a fixed beat.
    await app.until(`!document.querySelector('.ehc[data-open]')`, 3000).catch(() => assert.fail("the hover card closed"));
    await key(app, "Escape", { vk: 27 });
  } finally {
    await app.close();
  }
});

/** The open submenu's rows: each its id and hint, a rule as "-". */
const subRows = (app) => app.run(`[...document.querySelectorAll('.cxm-sub > .cxm-rows > *')].map((n) => n.classList.contains('cxm-r') ? '-' : { id: n.dataset.id, hint: n.querySelector('.cxm-h')?.textContent ?? '' })`);
const toastSaid = (words) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-t')].some((t) => t.textContent === ${J(words)})`;

test("the row's More, matched at 1440: Don't auto settle, Snooze and Unsnooze, Copy ID, Open in split pane, one menu at a time, M1 to M3", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const DONT = "Don\u2019t auto settle";
  const YEAR = 365 * 86_400_000;
  const thread = (id) => rows(app.hub, "thread").find((t) => t.id === id);
  const waitHub = async (what, ok, ms = 10_000) => {
    for (const end = Date.now() + ms; !ok(); await sleep(100)) if (Date.now() > end) assert.fail(`not in time: ${what}`);
  };
  try {
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: null });
    const project = madeId(cmd(app.hub, "project.create", { name: "Context parity" }));
    assert.ok(project, "a project made");
    const [a, b] = [1, 2].map((i) => madeId(cmd(app.hub, "thread.create", { project, title: `Context parity ${i}`, harness: "claude-code" })));
    const li = (id) => `document.querySelector('.col li.trw[data-row-id="${id}"]')`;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!${li(a)} && !!${li(b)} && typeof __pillContextMenu === 'object'`, 20_000);
    const openOn = async (expr, what) => {
      await app.run(`__pillContextMenu.close()`);
      const at = await centre(app, expr);
      await rightClick(app, at.x, at.y);
      return opened(app, at, what);
    };

    // Auto-settle off: no Don't auto settle. On: offered unticked, a checkbox; picked, the hub keeps it out and a toast
    // says so; opened again, ticked; picked again, let settle again.
    let s = await openOn(li(a), "a row, auto-settle off");
    assert.ok(!s.rows.includes("no-auto-settle"), J(s.rows));
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: YEAR });
    for (const end = Date.now() + 10_000; Date.now() < end && !(await state(app))?.rows.includes("no-auto-settle"); await sleep(300)) s = await openOn(li(a), "a row, auto-settle on");
    s = await state(app);
    assert.ok(s.rows.includes("no-auto-settle"), `offered once the workspace auto-settles: ${J(s.rows)}`);
    const dont = `document.querySelector('.cxm-i[data-id=no-auto-settle]')`;
    const look = () => app.run(`(() => { const d = ${dont}; return { role: d.getAttribute('role'), checked: d.getAttribute('aria-checked'), tick: !!d.querySelector('.cxm-chk'), label: d.querySelector('.cxm-l').textContent }; })()`);
    assert.deepEqual(await look(), { role: "menuitemcheckbox", checked: "false", tick: false, label: DONT });
    assert.equal(await app.run(`document.querySelector('.cxm-i[data-id=pin]').getAttribute('role')`), "menuitem", "a plain action stays a menuitem");
    await app.run(`${dont}.click()`);
    await waitHub("kept out on the hub", () => thread(a)?.no_auto_settle === true);
    await app.until(toastSaid("Won\u2019t auto settle"), 5000);
    await app.until(`__pill.the().row('thread', ${J(a)})?.no_auto_settle === true`, 10_000);
    await openOn(li(a), "a row kept out of auto-settle");
    assert.deepEqual(await look(), { role: "menuitemcheckbox", checked: "true", tick: true, label: DONT });
    const tick = await app.run(`(() => { const r = ${dont}.getBoundingClientRect(), t = ${dont}.querySelector('.cxm-chk').getBoundingClientRect(); return { gap: Math.round(r.right - t.right) }; })()`);
    assert.ok(tick.gap <= 12, `the tick at the row's end: ${J(tick)}`);
    await app.run(`${dont}.click()`);
    await waitHub("let settle again on the hub", () => thread(a)?.no_auto_settle !== true);
    await app.until(toastSaid("Auto settle restored"), 5000);

    // M1: in a project with a Hive (the lean seed's), a thread in the Hive's role is offered Don't auto settle, as one
    // with no role is; one in another project role (its workhorse) is not, as the hub's sweep never settles it. Read
    // from the roles as they come (no composer on screen to have read them first).
    const hiveRole = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project");
    assert.ok(hiveRole, "a project's Hive role (the lean seed)");
    const seeded = hiveRole.scope.project;
    const workRole = rows(app.hub, "role").find((r) => r.project_role === "workhorse" && r.scope?.project === seeded);
    assert.ok(workRole, "the same project's workhorse role");
    const plainOf = (t) => !t.parent && !t.origin?.hidden && !["routine", "channel"].includes(t.origin?.kind) && t.assistant == null && t.state !== "archived";
    const hiveIds = rows(app.hub, "thread").filter((t) => t.project === seeded && t.role === hiveRole.id && plainOf(t)).map((t) => t.id);
    assert.ok(hiveIds.length, "a discussion in the Hive's role");
    const hiveThread = { id: hiveIds[0] };
    const workThread = madeId(cmd(app.hub, "thread.create", { project: seeded, title: "Context parity, a task", role: workRole.id }, hiveThread.id));
    assert.ok(workThread, "a thread in the workhorse's role, started by Hive's discussion");
    const work = thread(workThread);
    assert.equal(work?.role, workRole.id);
    assert.ok(work.parent?.as !== "helper" && !work.origin?.hidden && !["routine", "channel"].includes(work.origin?.kind) && work.assistant == null, `nothing but its role keeps it out: ${J({ parent: work.parent, origin: work.origin })}`);
    // The Hive's discussion by its own row in the project's list, nothing open (no composer to have read the roles).
    await app.run(`__pill.go({ project: ${J(seeded)}, screen: { kind: "none" } })`);
    const listed = `${J(hiveIds)}.find((id) => !!document.querySelector(\`.col li.trw[data-row-id="\${id}"]\`)) ?? null`;
    await app.until(`!!(${listed})`, 20_000).catch(async () => assert.fail(`no discussion in the Hive's role listed: ${J({ hiveIds, rows: await app.run(`[...document.querySelectorAll('.col li.trw[data-row-id]')].map((e) => e.dataset.rowId)`) })}`));
    hiveThread.id = await app.run(listed);
    await app.until(`!!${li(hiveThread.id)} && !document.querySelector('.th .cmp') && __pill.the().row('thread', ${J(hiveThread.id)})?.role === ${J(hiveRole.id)}`, 20_000);
    s = await openOn(li(hiveThread.id), "the Hive's discussion, by its row");
    assert.deepEqual(s.target, { kind: "thread", id: hiveThread.id });
    assert.equal(await app.run(`!!document.querySelector('.th .cmp')`), false, "no composer on screen");
    assert.ok(s.rows.includes("no-auto-settle"), `a thread in the project's Hive role: Don't auto settle offered: ${J(s.rows)}`);
    // The workhorse's task, never a discussion row: by its mark (`data-thread-id`) once its own screen holds its row.
    await app.run(`__pillContextMenu.close()`);
    await app.run(`__pill.go({ project: ${J(seeded)}, screen: { kind: "thread", id: ${J(workThread)} } })`);
    await app.until(`__pill.the().row('thread', ${J(workThread)})?.role === ${J(workRole.id)}`, 20_000);
    const mark = `(() => { document.querySelector('#n9c-m1')?.remove(); const e = document.createElement('div'); e.id = 'n9c-m1'; e.dataset.threadId = ${J(workThread)}; e.textContent = 'Context parity, a task'; e.style.cssText = 'position:fixed;left:400px;top:200px;width:240px;height:32px'; document.body.append(e); return e; })()`;
    assert.equal(await app.run(`__pillContextMenu.open(${mark})`), true, "the workhorse's task");
    s = await state(app);
    assert.deepEqual(s?.target, { kind: "thread", id: workThread });
    assert.ok(s.rows.includes("settle") && !s.rows.includes("no-auto-settle"), `a thread in another project role: never offered: ${J(s.rows)}`);
    await app.run(`(__pillContextMenu.close(), document.querySelector('#n9c-m1')?.remove(), true)`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!${li(a)} && !!${li(b)}`, 20_000);

    // Copy ID beside Copy link: the thread's id, said as the row's More says it.
    await app.run(`(Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: (t) => ((window.__copied = t), Promise.resolve()) } }), true)`);
    s = await openOn(li(a), "a row, for Copy ID");
    assert.equal(s.rows.indexOf("copy-id"), s.rows.indexOf("copy-link") + 1, `Copy ID beside Copy link: ${J(s.rows)}`);
    await app.run(`document.querySelector('.cxm-i[data-id=copy-id]').click()`);
    await app.until(`window.__copied === ${J(a)}`, 5000);

    // Snooze: a submenu of times; a time picked snoozes it. Snoozed: Snooze still there, saying when it wakes, its
    // submenu Unsnooze first (when it would wake), a rule, then the times again; Unsnooze wakes it.
    s = await openOn(li(b), "a row, to snooze");
    assert.ok(s.rows.includes("snooze") && !s.rows.includes("unsnooze"), J(s.rows));
    await app.run(`document.querySelector('.cxm-i[data-id=snooze]').click()`);
    await app.until(`!!document.querySelector('.cxm-sub[data-placed]')`, 5000);
    let sub = await subRows(app);
    assert.ok(sub.length >= 3 && sub.every((r) => r !== "-" && r.id.startsWith("snooze:") && /\d/.test(r.hint)), J(sub));
    await app.run(`document.querySelector('.cxm-sub .cxm-i').click()`);
    await waitHub("snoozed", () => Number(thread(b)?.snoozed_until ?? 0) > Date.now());
    const snoozedLi = `document.querySelector('.col .tfl[aria-label=Snoozed] li.trw[data-row-id="${b}"]')`;
    await app.until(`(() => { const f = document.querySelector('.col .tfl[aria-label=Snoozed] .fh'); if (f && f.getAttribute('aria-expanded') !== 'true') f.click(); return !!${snoozedLi}; })()`, 20_000);
    s = await openOn(snoozedLi, "a snoozed row");
    assert.ok(s.rows.includes("snooze") && !s.rows.includes("unsnooze"), `Snooze, never a bare Unsnooze row: ${J(s.rows)}`);
    assert.match(await app.run(`document.querySelector('.cxm-i[data-id=snooze] .cxm-h')?.textContent ?? ''`), /\d/, "the trigger says when it wakes");
    await app.run(`document.querySelector('.cxm-i[data-id=snooze]').click()`);
    await app.until(`!!document.querySelector('.cxm-sub[data-placed]')`, 5000);
    sub = await subRows(app);
    assert.equal(sub[0]?.id, "unsnooze", J(sub));
    assert.match(sub[0].hint, /\d/, "Unsnooze says when it would wake");
    assert.equal(sub[1], "-", "a rule between Unsnooze and the times");
    assert.ok(sub.slice(2).length >= 3 && sub.slice(2).every((r) => r.id.startsWith("snooze:")), `snoozed again from here: ${J(sub)}`);
    await app.run(`document.querySelector('.cxm-sub .cxm-i[data-id=unsnooze]').click()`);
    await waitHub("woken from the context menu", () => !(Number(thread(b)?.snoozed_until ?? 0) > Date.now()));
    await app.until(`!!${li(b)} && !${snoozedLi}`, 20_000);

    // One menu at a time: the row's More open, ours opening (no press that would dismiss it on its own) closes it;
    // ours open, More opening (no press either) closes ours.
    await app.run(`__pillContextMenu.close()`);
    const hoverA = await centre(app, li(a));
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: hoverA.x, y: hoverA.y, button: "none" });
    await app.run(`${li(a)}.querySelector('.ra .row-more').click()`);
    await app.until(`!!document.querySelector('.rmn:popover-open')`, 5000);
    assert.equal(await app.run(`__pillContextMenu.open(${li(b)})`), true);
    await app.until(`!document.querySelector('.rmn:popover-open')`, 2000).catch(() => assert.fail("More stayed open under the context menu"));
    assert.ok(await state(app), "the context menu open");
    // Its trigger still works: More, closed its own way, opens again at once.
    await app.run(`${li(a)}.querySelector('.ra .row-more').click()`);
    await app.until(`!!document.querySelector('.rmn:popover-open')`, 5000).catch(() => assert.fail("More would not open again after the context menu closed it"));
    await app.until(`__pillContextMenu.state() === null`, 2000).catch(() => assert.fail("the context menu stayed open beside More"));
    await app.run(`(document.querySelector('.rmn:popover-open')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
    await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`, 3000);

    // M2: a hover tip (`.tipp.upop`, a Settings ⓘ passed over) opening leaves the context menu open; a menu opening
    // (a plain `.upop`, a row's More `.rmn`) still closes it.
    const popover = (cls) => `(() => { const e = document.createElement('div'); e.className = ${J(cls)}; e.setAttribute('popover', 'manual'); e.textContent = 'Tip'; document.body.append(e); (window.__n9cPops ??= []).push(e); e.showPopover(); return e.matches(':popover-open'); })()`;
    assert.equal(await app.run(`__pillContextMenu.open(${li(b)})`), true);
    assert.equal(await app.run(popover("tipp upop")), true);
    await sleep(300);
    assert.ok(await state(app), "a hover tip opening leaves the context menu open");
    for (const cls of ["upop", "rmn"]) {
      if (!(await state(app))) assert.equal(await app.run(`__pillContextMenu.open(${li(b)})`), true);
      assert.equal(await app.run(popover(cls)), true);
      await app.until(`__pillContextMenu.state() === null`, 2000).catch(() => assert.fail(`the context menu stayed open beside a .${cls} popover`));
    }
    await app.run(`((window.__n9cPops ?? []).forEach((e) => (e.hidePopover?.(), e.remove())), (window.__n9cPops = []), true)`);

    // Open in split pane: none with no thread on screen, nor on the thread on screen; on another, it opens beside.
    s = await openOn(li(b), "a row, no thread on screen");
    assert.ok(!s.rows.includes("split"), `no split pane without a thread on screen: ${J(s.rows)}`);
    await app.run(`__pillContextMenu.close()`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(a)} } })`);
    await app.until(`!!document.querySelector('.th') && !!${li(b)}`, 20_000);
    s = await openOn(li(a), "the row of the thread on screen");
    assert.ok(!s.rows.includes("split"), `never the thread on screen: ${J(s.rows)}`);
    s = await openOn(li(b), "another row, a thread on screen");
    assert.ok(s.rows.includes("split"), `Open in split pane: ${J(s.rows)}`);
    assert.equal(await app.run(`document.querySelector('.cxm-i[data-id=split] .cxm-l').textContent`), "Open in split pane");
    await app.run(`document.querySelector('.cxm-i[data-id=split]').click()`);
    await app.until(`__pill.split.state().secondary?.id === ${J(b)}`, 10_000);
    await app.run(`(__pill.split.close?.(), true)`);

    // M2: a chip's title alone, never its status word.
    const words = await app.run(`(() => { const a = document.createElement('article'); a.className = 'ag'; a.dataset.k = 'x'; a.innerHTML = '<div class="txb"><p>See <button class="ech" data-entity="thr_01ABC" data-kind="thread"><svg aria-hidden="true"></svg><span class="echt">Build queue load test</span><span class="echs">Running</span></button> now.</p></div>'; return __pillContextMenu.words(a); })()`);
    assert.equal(words, "See Build queue load test now.");

    // M1: a caret in the composer is put back as the menu opens (a right click's press moves it to the words), so Quote
    // in reply lands where the person was typing.
    await openTold(app);
    const ED = `document.querySelector('.th .cmp [contenteditable=true]')`;
    await app.until(`!!${ED}`, 20_000);
    await app.run(`(() => { const e = ${ED}; e.focus(); document.execCommand('insertText', false, 'Draft reply'); return true; })()`);
    await app.until(`(${ED}).textContent.includes('Draft reply')`, 5000);
    const caret = `(() => { const e = ${ED}; const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); let n = w.nextNode(); while (n && !n.textContent.includes('Draft')) n = w.nextNode(); const r = document.createRange(); r.setStart(n, 5); r.collapse(true); getSelection().removeAllRanges(); getSelection().addRange(r); return true; })()`;
    const caretNow = `(() => { const s = getSelection(); return { inComposer: !!s.anchorNode && (${ED}).contains(s.anchorNode), at: s.anchorOffset, collapsed: s.isCollapsed }; })()`;
    await app.run(caret);
    // The press moves the caret onto the message's words, as a browser's right press does.
    await app.run(`(() => { const move = (e) => { const c = document.caretRangeFromPoint(e.clientX, e.clientY); if (c) { getSelection().removeAllRanges(); getSelection().addRange(c); } }; window.__moveCaret = move; window.addEventListener('contextmenu', move, true); return true; })()`);
    ({ s } = await rightClickWords(app, `document.querySelector('.th article.ag[data-k] .txb')`, "a message, a caret in the composer", () => app.run(caret)));
    assert.equal(s.target.kind, "message", "a caret is never selected words");
    assert.deepEqual(await app.run(caretNow), { inComposer: true, at: 5, collapsed: true }, "the composer's caret put back");
    await app.run(`window.removeEventListener('contextmenu', window.__moveCaret, true)`);
    await app.run(`document.querySelector('.cxm-i[data-id=quote]').click()`);
    await sleep(200);
    assert.equal(await app.run(`(${ED}).contains(document.activeElement) || document.activeElement === ${ED}`), true, "Quote in reply: the composer has the focus");
    assert.equal((await app.run(caretNow)).inComposer, true, "and the caret is still in it");

    // M3: a right press whose menu returned early (nothing under it) is let go: a key's menu next is never read against
    // the words selected at that press.
    await app.run(`(() => { const t = document.querySelector('.th article.ag[data-k] .txb'); const r = document.createRange(); r.selectNodeContents(t); getSelection().removeAllRanges(); getSelection().addRange(r); return true; })()`);
    await app.run(`(document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 2, buttons: 2, pointerType: 'mouse', isPrimary: true })), document.body.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 2, clientY: 2 })), true)`);
    assert.equal(await app.run(`__pillContextMenu.why()`), "no target");
    await app.run(`(getSelection().removeAllRanges(), document.querySelector('.th article.ag[data-k]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 0, clientX: 0, clientY: 0 })), true)`);
    assert.equal(await app.run(`__pillContextMenu.why()`), "opened message", "the stale press's selection never decides a later menu");
    assert.ok(await state(app));
    await app.run(`__pillContextMenu.close()`);

    // M1 on the hold's path: a finger held on a chip in a message puts the composer's caret back as the menu opens (a
    // bare caret is no selected words: the hold is still the menu's).
    await byTouch(app);
    await app.run(putInMessage(b));
    await app.until(`!!${CHIP_IN}`, 10_000);
    const hAt = await centre(app, CHIP_IN);
    await app.run(caret);
    await touch(app, "touchStart", hAt.x, hAt.y);
    // Held until the menu is there, never for a time: on a busy machine the lift could come before the hold's own clock.
    await app.until(`__pillContextMenu.state()?.touch === true`, 5000).catch(async () => assert.fail(`a held finger opened no menu: ${J({ at: hAt, why: await app.run(`__pillContextMenu.why()`) })}`));
    await touch(app, "touchEnd");
    // The lift's own click, and the scrim's, have had their turn: the finger gone, the menu stays.
    await sleep(300);
    assert.equal((await state(app))?.touch, true, "lifting the finger off a chip leaves its menu open");
    assert.deepEqual(await app.run(caretNow), { inComposer: true, at: 5, collapsed: true }, "the caret put back after a hold");
    await app.run(`__pillContextMenu.close()`);
  } finally {
    await app.close();
  }
});

/** A chip for thread `id` and a file's card, put at the end of the first reply on screen: inside a message, as an agent's are. */
const putInMessage = (id) => `(() => { document.querySelector('#n9c-in')?.remove(); const w = document.createElement('div'); w.id = 'n9c-in'; w.style.cssText = 'padding:12px 0'; w.innerHTML = '<div id="n9c-chip"></div><div data-deliverable="del_01N9CHOLD" style="padding:16px"><span class="dlc-name">Launch plan.md</span></div>'; document.querySelector('.th article.ag[data-k]').append(w); __pillWords.mount(w.querySelector('#n9c-chip'), { text: ${J(`See ${id} for the address.`)}, thread: ${J(id)} }); return true; })()`;
const CHIP_IN = `document.querySelector('.th article.ag[data-k] #n9c-chip .ech[data-entity]')`;
const CARD_IN = `document.querySelector('.th article.ag[data-k] [data-deliverable="del_01N9CHOLD"] .dlc-name')`;

/** A pen's (or, by `by`, a finger's or a mouse's) events sent at a point, and the word Chromium picks under a long press. */
const putPen = (app) =>
  app.run(`(window.__pen = {
    at(type, p, by = {}) {
      const e = new PointerEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: p.x, clientY: p.y, button: 0, pointerId: 9, pointerType: 'pen', isPrimary: true, ...by });
      document.elementFromPoint(p.x, p.y).dispatchEvent(e);
      return e.defaultPrevented;
    },
    pick(p) {
      const c = document.caretRangeFromPoint(p.x, p.y), s = getSelection();
      if (c?.startContainer.nodeType !== 3) return '';
      s.removeAllRanges();
      s.addRange(c);
      s.modify('move', 'backward', 'word');
      s.modify('extend', 'forward', 'word');
      return s.toString().trim();
    },
  }, true)`);

/** Threads enough in a project to fill its list past the window's foot, whatever the screen, and all of them shown (Show more). */
async function fillList(app, project, n = 24) {
  for (let i = 1; i <= n; i++) cmd(app.hub, "thread.create", { project, title: `Held in place ${i}`, harness: "claude-code" });
  await app.until(`(() => { const b = document.querySelector('.col section[aria-label="Discussions"] [data-more-toggle=expand]'); if (b) b.click(); return document.querySelectorAll('.col li.trw[data-row-id]').length >= 16; })()`, 20_000);
}
/** The list scrolled until its discussions fill the column, their first row by its top. */
const listUp = (app) => app.run(`(() => { const c = document.querySelector('.col'), li = c.querySelector('section[aria-label="Discussions"] li.trw[data-row-id]'); c.scrollTop += li.getBoundingClientRect().top - c.getBoundingClientRect().top - 56; return true; })()`);
/** The first or last row of a list with all of itself in view and nothing over it (the phone's dock): its id, and a point on it to press. */
const edgeRow = (app, which) => app.run(`(() => {
  const clear = [...document.querySelectorAll('.col li.trw[data-row-id]')].map((li) => ({ li, r: li.getBoundingClientRect() }))
    .filter(({ li, r }) => r.height > 0 && r.top >= 0 && r.bottom <= innerHeight && [r.top + 3, r.top + r.height / 2, r.bottom - 3].every((y) => li.contains(document.elementFromPoint(r.left + 80, y))))
    .sort((a, b) => a.r.top - b.r.top);
  const at = ${which === "top" ? "clear[0]" : "clear.at(-1)"};
  return at ? { id: at.li.dataset.rowId, x: Math.round(at.r.left + 80), y: Math.round(at.r.top + at.r.height / 2), of: clear.length } : null;
})()`);
/** The column as it stands: the side its menu is on, the preview's and the menu's boxes, unscaled. */
const column = (app) => app.run(`(() => {
  const pv = document.querySelector('.cxm-pv').getBoundingClientRect(), m = document.querySelector('.cxm:not(.cxm-sub)').getBoundingClientRect();
  return { side: document.querySelector('.cxm-layer').dataset.side, z: getComputedStyle(document.querySelector('.cxm-pv')).zIndex, pvTop: pv.top, pvBottom: pv.bottom, menuTop: m.top, menuBottom: m.bottom, vh: innerHeight };
})()`);

/** Placed again: the menu's new rows are measured in the next frame, so two frames drawn, never a beat a busy machine draws none in. */
const placedAgain = (app) => app.run(`new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))))`);

/**
 * A row held at the top and at the foot of a list: the preview stands on the row's own spot (read at the moment the
 * menu opened), the menu below the one and above the other, 10px clear and inside the window; Snooze's times and Back
 * leave it there, and nothing's way in is drawn again.
 */
async function heldInPlace(app) {
  await app.run(`(() => {
    window.__ways = [];
    document.addEventListener('animationstart', (e) => e.target.closest?.('.cxm-layer') && !e.target.closest('[data-u-leave]') && window.__ways.push(e.animationName), true);
    // The frame the menu opens in: its state is written a turn after the haptic is sent.
    window.addEventListener('pill:context-menu-haptic', () => requestAnimationFrame(() => { const id = __pillContextMenu.state()?.target?.id; window.__anchor = document.querySelector(\`.col li.trw[data-row-id="\${id}"]\`)?.getBoundingClientRect().top ?? null; }));
    return true;
  })()`);
  for (const [which, side] of [["top", "below"], ["foot", "above"]]) {
    // A list just shown puts its scroll back for a second (sidebarScroll.ts): past that, it stands still.
    await sleep(1300);
    await listUp(app);
    await sleep(300);
    const row = await edgeRow(app, which);
    assert.ok(row && row.of >= 3, `rows in view: ${J(row)}`);
    await app.run(`(window.__ways.length = 0, window.__anchor = null, true)`);
    await touch(app, "touchStart", row.x, row.y);
    await sleep(600);
    await touch(app, "touchEnd");
    await app.until(`__pillContextMenu.state()?.touch === true`, 5000);
    await sleep(450);
    assert.equal((await state(app)).target.id, row.id, "the row that was held");
    const anchor = await app.run(`window.__anchor`);
    const open = await column(app);
    const at = J({ which, row, anchor, open });
    assert.ok(which === "foot" ? anchor > open.vh * 0.55 : anchor !== null && anchor < open.vh * 0.4, `a row at the list's ${which}: ${at}`);
    assert.equal(open.side, side, at);
    assert.equal(open.z, side === "above" ? "1" : "auto", `the card over the shadow of a menu above it, and only then: ${at}`);
    assert.ok(Math.abs(open.pvTop - anchor) <= 2, `the preview on the row's own spot: ${at}`);
    const clear = side === "below" ? open.menuTop - open.pvBottom : open.pvTop - open.menuBottom;
    assert.ok(Math.abs(clear - 10) <= 1, `10px between them, no overlap: ${clear} ${at}`);
    assert.ok(Math.min(open.pvTop, open.menuTop) >= 8 && Math.max(open.pvBottom, open.menuBottom) <= open.vh - 8, `inside the window: ${at}`);
    const ways = await app.run(`window.__ways.filter((n) => n !== 'cxm-in').sort()`);
    assert.deepEqual(ways, ["cxm-lift", side === "below" ? "cxm-down" : "cxm-up"].sort(), "the card lifts and the menu comes from its side, once each");
    // Snooze in the menu's place, and Back.
    await app.run(`document.querySelector('.cxm-i[data-id=snooze]').click()`);
    await app.until(`!!document.querySelector('.cxm .cxm-back')`);
    await placedAgain(app);
    const drilled = await column(app);
    assert.deepEqual([drilled.side, drilled.pvTop], [side, open.pvTop], `Snooze's times leave it where it is: ${J({ open, drilled })}`);
    assert.ok(Math.abs((side === "below" ? drilled.menuTop - drilled.pvBottom : drilled.pvTop - drilled.menuBottom) - 10) <= 1, `10px still: ${J(drilled)}`);
    await app.run(`document.querySelector('.cxm .cxm-back').click()`);
    await app.until(`!!document.querySelector('.cxm-i[data-id=snooze]')`);
    await placedAgain(app);
    assert.deepEqual(await column(app), open, "Back: as it was");
    assert.equal(await app.run(`window.__ways.filter((n) => n !== 'cxm-in').length`), 2, "no way in drawn again");
    await app.run(`__pillContextMenu.close()`);
    await sleep(950);
  }
}

/** A finger held on a target: the tap the device gives, the scrim, the lifted preview beside 44px rows; a move lets go. */
async function heldFinger(app, { w, h, target }) {
  await app.run(`(window.__hap = 0, window.__hapOn || ((window.__hapOn = true), window.addEventListener('pill:context-menu-haptic', () => window.__hap++)), true)`);
  const was = await app.run(`location.hash`);
  const at = await centre(app, target);
  // A move past 10px is a scroll: no menu.
  await touch(app, "touchStart", at.x, at.y);
  await sleep(60);
  await touch(app, "touchMove", at.x, at.y + 24);
  await sleep(560);
  await touch(app, "touchEnd");
  await sleep(200);
  assert.equal(await state(app), null, "a finger that moved is a scroll, never the menu");
  // What was pressed hears the hold's cancel (a row's swipe listens there, not on the window).
  await app.run(`(() => { const t = ${target}; window.__downCancel = 0; if (!t.__cxCancel) { t.__cxCancel = true; t.addEventListener('pointercancel', () => window.__downCancel++); } return true; })()`);
  // Held still: the row gives a little, then the menu.
  const again = await centre(app, target);
  await touch(app, "touchStart", again.x, again.y);
  await sleep(250);
  const pressing = await app.run(`!!document.querySelector('[data-ctx-pressing]')`);
  await sleep(350);
  const cancels = await app.run(`window.__downCancel`);
  await touch(app, "touchEnd");
  await sleep(450);
  const s = await state(app);
  assert.ok(s && s.touch, "held 420ms: the menu, under a finger");
  assert.equal(pressing, true, "pre-armed at 160ms");
  assert.equal(await app.run(`window.__hap`), 1, "the device's tap, once");
  assert.equal(await app.run(`location.hash`), was, "the lifting finger's tap opened nothing");
  const look = await app.run(`(() => {
    const pv = document.querySelector('.cxm-pv').getBoundingClientRect(), m = document.querySelector('.cxm:not(.cxm-sub)').getBoundingClientRect();
    const scrim = getComputedStyle(document.querySelector('.cxm-scrim'));
    const menu = document.querySelector('.cxm:not(.cxm-sub)');
    return { side: document.querySelector('.cxm-layer').dataset.side, clear: Math.max(m.top - pv.bottom, pv.top - m.bottom), left: Math.min(pv.left, m.left), right: Math.max(pv.right, m.right), top: Math.min(pv.top, m.top), bottom: Math.max(pv.bottom, m.bottom),
      scrolls: (({ scrollHeight, clientHeight }) => scrollHeight > clientHeight)(menu.querySelector(':scope > .cxm-rows')),
      blur: (scrim.backdropFilter || scrim.webkitBackdropFilter || '').includes('blur'),
      rows: [...document.querySelectorAll('.cxm .cxm-i')].map((b) => b.getBoundingClientRect().height),
      title: document.querySelector('.cxm-pv-t')?.textContent ?? '', words: document.querySelector('.cxm-pv').textContent };
  })()`);
  assert.ok(look.clear >= 9.5 && look.clear <= 11, `the menu beside the preview, 10px clear once settled: ${J(look)}`);
  assert.equal(look.scrolls, false, `a menu that fits never scrolls: ${J(look)}`);
  assert.ok(cancels >= 1, `what was pressed heard the hold's cancel: ${cancels}`);
  assert.ok(look.left >= 8 && look.right <= w - 8 && look.top >= 8 && look.bottom <= h - 8, `inside the window: ${J(look)}`);
  assert.ok(look.blur, "the scrim blurs the page");
  assert.ok(look.rows.every((x) => x >= 44), `44px rows: ${J(look.rows)}`);
  assert.ok(look.title.length > 0 && !look.words.includes("·"), J(look));
  return s;
}

test("an iPad held by a finger: a thread's lifted preview and its menu; a tap on the scrim closes it", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await byTouch(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3`, 20_000);
    const s = await heldFinger(app, { w: 834, h: 1194, target: ROW });
    assert.equal(s.target.kind, "thread");
    // Snooze under a finger opens in the menu's place, with its way back.
    await app.run(`document.querySelector('.cxm-i[data-id=snooze]')?.click()`);
    if (s.rows.includes("snooze")) {
      await app.until(`!!document.querySelector('.cxm .cxm-back')`);
      await app.run(`document.querySelector('.cxm .cxm-back').click()`);
      await app.until(`!!document.querySelector('.cxm-i[data-id=snooze]')`);
    }
    const sc = await app.run(`(() => { const r = document.querySelector('.cxm-scrim').getBoundingClientRect(); return { x: r.left + 20, y: r.top + 20 }; })()`);
    await touch(app, "touchStart", sc.x, sc.y);
    await touch(app, "touchEnd");
    await app.until(`__pillContextMenu.state() === null`, 3000);

    // A scroll elsewhere (a thread streaming at its foot) never lets a hold go: only one that moves what is held does.
    await app.run(`(() => { const d = document.createElement('div'); d.id = 'cxs'; d.style.cssText = 'position:fixed;left:0;bottom:0;width:40px;height:40px;overflow:auto'; d.innerHTML = '<div style="height:400px"></div>'; document.body.append(d); return true; })()`);
    const r1 = await centre(app, ROW);
    await touch(app, "touchStart", r1.x, r1.y);
    for (let i = 0; i < 4; i++) {
      await sleep(90);
      await app.run(`(() => { const d = document.getElementById('cxs'); d.scrollTop += 30; d.dispatchEvent(new Event('scroll')); return true; })()`);
    }
    await sleep(300);
    await touch(app, "touchEnd");
    await sleep(300);
    assert.ok((await state(app))?.touch, "held through a scroll elsewhere: the menu");
    await app.run(`(__pillContextMenu.close(), document.getElementById('cxs').remove(), true)`);
    await sleep(950);

    // A field inside a target (a row renamed in place): no hold, and the device's own long-press menu (select, Paste)
    // is never cancelled.
    await app.run(`(() => { const f = document.createElement('input'); f.id = 'cxf'; f.value = 'A new name'; f.style.cssText = 'position:relative;z-index:5;width:160px;height:36px'; ${ROW}.prepend(f); return true; })()`);
    const fAt = await centre(app, `document.getElementById('cxf')`);
    await touch(app, "touchStart", fAt.x, fAt.y);
    await sleep(500);
    const fieldMenu = await app.run(`(() => { const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, composed: true, clientX: ${fAt.x}, clientY: ${fAt.y} }); document.getElementById('cxf').dispatchEvent(e); return e.defaultPrevented; })()`);
    await touch(app, "touchEnd");
    await sleep(200);
    assert.equal(fieldMenu, false, "the device's own menu in a field stands");
    assert.equal(await state(app), null, "no hold in a field");
    await app.run(`(document.getElementById('cxf').remove(), true)`);
    await fillList(app, project);
    await heldInPlace(app);
  } finally {
    await app.close();
  }
});

/** What the page allows now: its two marks, whether words and a row's own drag may be taken, and what is picked. */
const locks = (app, target) => app.run(`(() => { const h = document.documentElement.dataset, s = getSelection(), e = ${target}; return { hold: h.ctxHold !== undefined, open: h.ctxOpen !== undefined, words: getComputedStyle(document.querySelector('.main')).userSelect !== 'none', lift: getComputedStyle(e).webkitUserDrag, picked: !s.isCollapsed, dragging: h.dragging ?? null }; })()`);
/**
 * The whole page picked, as WebKit's long press does it (no `selectstart`), after `frames`: whether it is still picked
 * half a second on. Chrome sends no `selectionchange` (nor runs any timer) for 100ms after a finger lands, so it is waited for.
 */
const wash = (app, frames = 0) => app.run(`(async () => {
  const frame = () => new Promise((r) => requestAnimationFrame(r));
  for (let i = 0; i < ${frames}; i++) await frame();
  getSelection().selectAllChildren(document.body);
  const took = !getSelection().isCollapsed;
  for (const end = performance.now() + 500; !getSelection().isCollapsed && performance.now() < end; ) await frame();
  return { took, stays: !getSelection().isCollapsed };
})()`);
/** An event of the browser's own on `target`: whether the page refused it. */
const refused = (app, target, type) => app.run(`(() => { const e = ${type === "dragstart" ? "new DragEvent('dragstart', { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() })" : `new Event(${J(type)}, { bubbles: true, cancelable: true })`}; ${target}.dispatchEvent(e); return e.defaultPrevented; })()`);
const GONE = { took: true, stays: false };

/**
 * What the next hold does to `target` as its lock comes (160ms) and until its menu is up (420ms), kept in the page as it
 * happens: the time between is too short to look at from here. `words`: an element in it whose words may be picked at rest.
 */
const watchLock = (app, target, words) => app.run(`(() => {
  window.__lockOff?.();
  const h = document.documentElement, t = ${target}.closest('[data-entity][data-kind], [data-deliverable]'), w = ${words};
  const now = () => ({ lock: t.dataset.ctxLock !== undefined, shrunk: t.dataset.ctxPressing !== undefined, open: h.dataset.ctxOpen !== undefined, words: getComputedStyle(w).userSelect !== 'none' });
  window.__lock = { tall: t.offsetHeight, seen: [now()] };
  const o = new MutationObserver(() => { const n = now(); if (JSON.stringify(n) !== JSON.stringify(window.__lock.seen.at(-1))) window.__lock.seen.push(n); });
  o.observe(t, { attributes: true, attributeFilter: ['data-ctx-lock', 'data-ctx-pressing'] });
  o.observe(h, { attributes: true, attributeFilter: ['data-ctx-open'] });
  window.__lockOff = () => o.disconnect();
  return true;
})()`);
/** The hold seen whole, its menu up: words free at rest, the target locked before its menu (`shrinks` or not), then the page. */
async function lockedThrough(app, what, shrinks) {
  const { tall, seen } = await app.run(`window.__lock`);
  const at = `${what}: ${J({ tall, seen })}`;
  assert.deepEqual(seen[0], { lock: false, shrunk: false, open: false, words: true }, `at rest, ${at}`);
  assert.deepEqual(seen[1], { lock: true, shrunk: shrinks, open: false, words: false }, `locked before its menu, ${at}`);
  assert.deepEqual(seen.at(-1), { lock: false, shrunk: false, open: true, words: false }, `its menu up, ${at}`);
  return tall;
}

for (const [width, height] of [
  [834, 1194],
  [390, 844],
]) {
  test(`held on past the menu's opening at ${width}x${height}: no words picked, no drag of the browser's, on a project and a row; let go, taken, left or dragged on, the page is as it was`, { skip }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await byTouch(app);
      await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } })`);
      await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3`, 20_000);
      const PROJECT = `document.querySelector('.rail button[data-project]')`;
      const rest = async (what, target) => {
        await app.until(`document.documentElement.dataset.ctxHold === undefined && document.documentElement.dataset.ctxOpen === undefined`, 3000).catch(async () => assert.fail(`${what}: still marked: ${J(await locks(app, target))}`));
        const now = await locks(app, target);
        assert.deepEqual([now.words, now.dragging], [true, null], `${what}: ${J(now)}`);
      };
      const opened = (what) => app.until(`__pillContextMenu.state()?.touch === true`, 5000).catch(async () => assert.fail(`${what}: no menu: ${await app.run(`__pillContextMenu.why()`)}`));
      const done = async () => {
        await app.run(`(__pillContextMenu.close(), getSelection().removeAllRanges(), true)`);
        await sleep(950);
      };
      for (const [kind, target] of [["project", PROJECT], ["thread", ROW]]) {
        await rest(`${kind}, at rest`, target);
        assert.equal((await locks(app, target)).lift, "none", `${kind}: a finger alone never lifts the browser's own drag`);
        assert.equal(await app.run(`getComputedStyle(${target}).userSelect`), "none", `${kind}: its own words are never the finger's to pick`);

        // Held 900ms: the menu's own time, then well past it, as a person holds.
        const at = await centre(app, target);
        const from = Date.now();
        await touch(app, "touchStart", at.x, at.y);
        const armed = await locks(app, target);
        assert.deepEqual([armed.hold, armed.open], [true, false], `${kind}, as the finger lands: ${J(armed)}`);
        assert.deepEqual(await wash(app), GONE, `${kind}, held`);
        assert.equal(await refused(app, target, "selectstart"), true, `${kind}, held: no selection begins`);
        await opened(kind);
        await sleep(Math.max(0, 900 - (Date.now() - from)));
        assert.deepEqual(await locks(app, target), { hold: true, open: true, words: false, lift: "none", picked: false, dragging: null }, `${kind}, held on`);
        assert.deepEqual(await wash(app), GONE, `${kind}, held on under its menu`);
        assert.equal(await refused(app, target, "dragstart"), true, `${kind}: the browser's own drag is refused`);
        assert.equal((await locks(app, target)).dragging, null, `${kind}: and leaves no mark of a drag`);
        await touch(app, "touchEnd");
        assert.deepEqual(await wash(app, 1), GONE, `${kind}: a frame after its lift`);
        const lifted = await locks(app, target);
        assert.deepEqual([lifted.hold, lifted.open, lifted.words], [false, true, false], `${kind}, its menu up: ${J(lifted)}`);
        await done();
        await rest(`${kind}, its menu closed`, target);
        assert.equal((await wash(app)).stays, true, `${kind}: the page's words can be picked again`);
        await app.run(`(getSelection().removeAllRanges(), true)`);

        // The system takes the finger: before the menu, and once it is up.
        for (const [when, ms] of [["before its menu", 200], ["under its menu", 0]]) {
          const p = await centre(app, target);
          await touch(app, "touchStart", p.x, p.y);
          if (ms) await sleep(ms);
          else await opened(kind);
          await touch(app, "touchCancel");
          assert.deepEqual(await wash(app, 1), GONE, `${kind}: taken ${when}, a frame on`);
          assert.equal((await locks(app, target)).hold, false, `${kind}: taken ${when}`);
          if (!ms) assert.ok(await state(app), `${kind}: its menu stays`);
          await done();
          await rest(`${kind}, taken ${when}`, target);
        }
      }

      // The window left, or the app put away, with the finger down: nothing kept, and its lift is still no pick.
      const HIDE = `(Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true }), document.dispatchEvent(new Event('visibilitychange')), delete document.visibilityState, true)`;
      for (const [what, leave] of [["blur", `(window.dispatchEvent(new Event('blur')), true)`], ["put away", HIDE]]) {
        const hash = await app.run(`location.hash`);
        let p = await centre(app, ROW);
        await touch(app, "touchStart", p.x, p.y);
        await app.run(leave);
        assert.equal((await locks(app, ROW)).hold, false, `${what}: the hold is gone`);
        await sleep(600);
        assert.equal(await state(app), null, `${what}: no menu after it`);
        await touch(app, "touchCancel");
        await rest(what, ROW);
        p = await centre(app, ROW);
        await touch(app, "touchStart", p.x, p.y);
        await opened(what);
        await sleep(950);
        await app.run(leave);
        assert.equal((await locks(app, ROW)).hold, false, `${what}, its menu up`);
        await touch(app, "touchEnd");
        await sleep(300);
        assert.equal(await app.run(`location.hash`), hash, `${what}: the lift opened nothing`);
        await done();
        await rest(`${what}, its menu up`, ROW);
      }

      // Held past its menu, then moved on: the row drags on its pointer and the menu goes, though the browser tried a drag.
      const p = await centre(app, ROW);
      await touch(app, "touchStart", p.x, p.y);
      await opened("dragged on");
      await sleep(300);
      assert.equal(await refused(app, ROW, "dragstart"), true);
      for (let i = 1; i <= 6; i++) {
        await touch(app, "touchMove", p.x + i * 4, p.y + i * 6);
        await sleep(16);
      }
      const drag = await locks(app, ROW);
      assert.deepEqual([await app.run(`!!document.querySelector('.ref-ghost')`), await state(app), drag.hold, drag.open, drag.dragging], [true, null, false, false, "ref"], `the row drags, its menu gone: ${J(drag)}`);
      await touch(app, "touchCancel");
      await rest("a drag let go", ROW);
    } finally {
      await app.close();
    }
  });
}

for (const [width, height] of [
  [834, 1194],
  [390, 844],
]) {
  test(`a finger held on a message at ${width}x${height}: its words are the device's to select, never the menu; a chip and a file's card in it keep theirs`, { skip }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    const why = () => app.run(`__pillContextMenu.why()`);
    const selected = () => app.run(`getSelection().toString()`);
    const pickAt = (p) => app.run(`(() => { const c = document.caretRangeFromPoint(${p.x}, ${p.y}); const n = c.startContainer, w = document.createRange(); const from = Math.max(0, n.textContent.search(/\\S/)); w.setStart(n, from); w.setEnd(n, Math.min(n.length, from + 12)); getSelection().removeAllRanges(); getSelection().addRange(w); return getSelection().toString(); })()`);
    /** A `contextmenu` as a finger's long press sends it, saying so itself (`said`) or not: whether the app cancelled it. */
    const sendMenu = (p, said) => app.run(`(() => { const o = { bubbles: true, cancelable: true, composed: true, clientX: ${p.x}, clientY: ${p.y}, button: 0 }; const e = ${said} ? new PointerEvent('contextmenu', { ...o, pointerType: 'touch' }) : new MouseEvent('contextmenu', o); document.elementFromPoint(${p.x}, ${p.y}).dispatchEvent(e); return e.defaultPrevented; })()`);
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await byTouch(app);
      const disc = await openTold(app);
      // Every menu asked for on the page, the browser's own among them, and whether the app cancelled it.
      await app.run(`((window.__menus = []), window.addEventListener('contextmenu', (e) => window.__menus.push({ prevented: e.defaultPrevented, trusted: e.isTrusted })), true)`);

      for (const [what, scope] of [
        ["a reply", `document.querySelector('.th article.ag[data-k] .txb')`],
        ["the member's own", `document.querySelector('.th article.me[data-k] .me-b')`],
      ]) {
        await app.run(`(getSelection().removeAllRanges(), window.__menus.length = 0, true)`);
        const at = await textAt(app, scope);
        await touch(app, "touchStart", at.x, at.y);
        assert.equal(await why(), "hold: message text stays selectable", what);
        await sleep(300);
        assert.equal(await app.run(`document.querySelectorAll('[data-ctx-pressing]').length`), 0, `${what}: never pressed in`);
        await sleep(300);
        // The device picks the word under the finger and asks for its own menu.
        const word = await pickAt(at);
        assert.ok(word.trim(), `${what}: a word picked: ${J(word)}`);
        assert.equal(await sendMenu(at, true), false, `${what}: the device's own menu stands`);
        assert.equal(await sendMenu(at, false), false, `${what}: and where the event does not say it is a finger's`);
        // Held on past two seconds: still the device's.
        await sleep(1700);
        assert.equal(await sendMenu(at, true), false, `${what}: past 2s`);
        assert.equal(await sendMenu(at, false), false, `${what}: past 2s, the event saying nothing`);
        assert.equal(await why(), "touch, the device's");
        assert.equal(await state(app), null, `${what}: no menu while held`);
        await touch(app, "touchEnd");
        await sleep(200);
        assert.equal(await state(app), null, `${what}: nor once let go`);
        assert.equal(await app.run(`!!document.querySelector('.cxm, .cxm-scrim')`), false);
        assert.equal(await selected(), word, `${what}: the words stay selected`);
        const menus = await app.run(`window.__menus`);
        assert.ok(menus.length >= 4 && menus.every((m) => !m.prevented), `${what}: none cancelled: ${J(menus)}`);
        await app.until(`!!document.querySelector('.slm .slb')`, 5000).catch(() => assert.fail(`${what}: the selection's own menu never came`));
      }

      // A chip and a file's card inside a message: words selected anywhere keep a hold the device's; none, and each opens its menu.
      await app.run(putInMessage(disc.id));
      await app.until(`!!${CHIP_IN} && !!${CARD_IN}`, 10_000);
      // A chip is a word among the message's: picked with them, its title is in what is copied.
      const across = await app.run(`(() => { getSelection().selectAllChildren(document.querySelector('#n9c-chip')); const s = getSelection().toString(); getSelection().removeAllRanges(); return { s, title: ${CHIP_IN}.querySelector('.echt').textContent }; })()`);
      assert.ok(across.title && across.s.includes(across.title) && across.s.includes("for the address"), `a chip's words among the message's: ${J(across)}`);
      for (const [kind, target] of [["entity", CHIP_IN], ["deliverable", CARD_IN]]) {
        // Words of the reply the chip is in: a message scrolled away from is taken off the page, its selection with it.
        const words = await app.run(`(() => { const w = document.createTreeWalker(document.querySelector('#n9c-in').closest('article').querySelector('.txb'), NodeFilter.SHOW_TEXT); let n = w.nextNode(); while (n && n.textContent.trim().length < 4) n = w.nextNode(); const r = document.createRange(); r.selectNodeContents(n); getSelection().removeAllRanges(); getSelection().addRange(r); return getSelection().toString(); })()`);
        assert.ok(words.trim(), "words selected");
        let at = await centre(app, target);
        assert.equal(await selected(), words, `${kind}: still selected as the finger lands`);
        await touch(app, "touchStart", at.x, at.y);
        assert.equal(await why(), "hold: words are selected", kind);
        await sleep(450);
        assert.equal(await state(app), null, `${kind}: no menu over selected words`);
        assert.equal(await app.run(`document.querySelectorAll('[data-ctx-pressing]').length`), 0);
        assert.equal(await selected(), words, `${kind}: the selection stays`);
        await touch(app, "touchCancel");
        await app.run(`(getSelection().removeAllRanges(), true)`);
        await sleep(200);

        at = await centre(app, target);
        if (kind === "entity") await watchLock(app, target, target);
        await touch(app, "touchStart", at.x, at.y);
        await app.until(`__pillContextMenu.state()?.touch === true`, 5000).catch(async () => assert.fail(`a finger held on ${kind} in a message opened no menu: ${J({ at, why: await why() })}`));
        assert.equal((await state(app)).target.kind, kind);
        if (kind === "entity") {
          await app.until(`document.documentElement.dataset.ctxOpen !== undefined`, 3000);
          await lockedThrough(app, "a chip in a message", true);
          assert.deepEqual(await wash(app), GONE, "words picked while a chip is held are let go");
          for (const type of ["selectstart", "dragstart"]) assert.equal(await refused(app, target, type), true, `a chip held: ${type}`);
        }
        await touch(app, "touchEnd");
        await sleep(200);
        assert.equal((await state(app))?.target.kind, kind, `${kind}: its menu stays once let go`);
        await app.run(`__pillContextMenu.close()`);
        await sleep(950);
        if (kind === "entity") assert.ok((await app.run(`(() => { getSelection().selectAllChildren(document.querySelector('#n9c-chip')); const s = getSelection().toString(); getSelection().removeAllRanges(); return s; })()`)).includes(across.title), "its menu closed, a chip is copied with its message again");
      }

      // Right after a finger: a menu at no point (a script's) on a message is the app's still, and so is a trackpad's right
      // click. The real keys have their own test below.
      const mAt = await textAt(app, `document.querySelector('.th article.ag[data-k] .txb')`);
      await touch(app, "touchStart", mAt.x, mAt.y);
      await touch(app, "touchEnd");
      await app.run(`(getSelection().removeAllRanges(), document.querySelector('.th article.ag[data-k]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 0, clientX: 0, clientY: 0 })), true)`);
      assert.equal(await why(), "opened message", "at no point");
      await app.run(`__pillContextMenu.close()`);
      if (width > 600) {
        const { s } = await rightClickWords(app, `document.querySelector('.th article.ag[data-k] .txb')`, "a message, by an iPad's trackpad", () => app.run(`(getSelection().removeAllRanges(), true)`));
        assert.equal(s.target.kind, "message");
        assert.equal(s.touch, false);
      }
    } finally {
      await app.close();
    }
  });
}

test("right after a finger: the real menu keys open the app's menu, the browser's own for the key at the focus's middle let go; a pen's long press opens it too, over the word it picks on a chip or a card, never a message's, and a palm never replaces it", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const why = () => app.run(`__pillContextMenu.why()`);
  const KEYS = [["ContextMenu", { vk: 93 }], ["F10", { vk: 121, shift: true }]];
  /** A finger's press on nothing, so it is the last thing pressed and arms no hold. */
  const finger = () => app.run(`(['pointerdown', 'pointerup'].forEach((t) => document.body.dispatchEvent(new PointerEvent(t, { bubbles: true, pointerId: 7, pointerType: 'touch', isPrimary: true, clientX: 2, clientY: 2 }))), true)`);
  try {
    await byTouch(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3`, 20_000);
    await app.run(`((window.__menus = []), window.addEventListener('contextmenu', (e) => window.__menus.push({ x: e.clientX, y: e.clientY, button: e.button, type: e.pointerType ?? null, prevented: e.defaultPrevented, trusted: e.isTrusted })), true)`);

    // What the browser itself sends for the keys, on something focused that has no menu of ours: at its middle, never (0, 0).
    const mid = await app.run(`(() => { const b = document.createElement('div'); b.id = 'n9c-key'; b.tabIndex = 0; b.style.cssText = 'position:fixed;left:600px;top:400px;width:200px;height:40px;z-index:5'; document.body.append(b); b.focus(); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    for (const [name, how] of KEYS) {
      await finger();
      await app.run(`((window.__menus.length = 0), document.getElementById('n9c-key').focus(), true)`);
      await key(app, name, how);
      const sent = await app.until(`window.__menus.length > 0 && window.__menus`, 5000).catch(() => assert.fail(`${name}: the browser sent no menu for the key`));
      console.log(`the browser's menu for ${name}: ${J(sent)}`);
      assert.equal(sent.length, 1, J(sent));
      assert.ok(sent[0].trusted && sent[0].button !== 2, J(sent));
      assert.ok(Math.abs(sent[0].x - mid.x) <= 1 && Math.abs(sent[0].y - mid.y) <= 1, `${name}: at the focus's middle ${J(mid)}: ${J(sent)}`);
      assert.equal(sent[0].prevented, false, `${name}: nothing of ours there, the browser's stands`);
      assert.equal(await state(app), null);
    }
    await app.run(`(document.getElementById('n9c-key').remove(), true)`);

    // The same keys on a row and on a message: ours opens on the key. The browser's event for it, sent here at the focus's
    // middle before the key is done (by the clock it could come too late on a busy machine), is let go, never a finger's.
    const byKeys = async (focused, kind) => {
      for (const [name, how] of KEYS) {
        await finger();
        await app.run(`(() => {
          const n = ${focused};
          n.focus();
          window.__menus.length = 0;
          window.__after = null;
          window.addEventListener('keydown', () => {
            const r = n.getBoundingClientRect();
            const e = new PointerEvent('contextmenu', { bubbles: true, cancelable: true, composed: true, button: 0, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 });
            n.dispatchEvent(e);
            window.__after = { prevented: e.defaultPrevented, why: __pillContextMenu.why() };
          }, { once: true });
          return document.activeElement === n;
        })()`).then((on) => assert.equal(on, true, `${kind}: focused`));
        await key(app, name, how);
        const s = await state(app);
        assert.equal(s?.target.kind, kind, `${name} on a ${kind}: ${J(s)}`);
        assert.equal(s.touch, false, `${name}: placed as the keys', not lifted as a finger's`);
        assert.deepEqual(await app.run(`window.__after`), { prevented: true, why: "the key's" }, `${name} on a ${kind}: the browser's own let go`);
        const own = await app.run(`window.__menus.filter((m) => !m.prevented)`);
        assert.deepEqual(own, [], `${name} on a ${kind}: no menu of the browser's over ours`);
        await key(app, "Escape", { vk: 27 });
        assert.equal(await state(app), null);
      }
    };
    await byKeys(`document.querySelector('.col li.trw[data-row-id] > .row')`, "thread");

    // A long press as Chromium sends it, by a pen (its pointer type says so) or by an event with no pointer type: both
    // with capabilities that fire touch events.
    const longPress = (p, pen, palm = false) => app.run(`(() => {
      const t = document.elementFromPoint(${p.x}, ${p.y});
      const o = { bubbles: true, cancelable: true, composed: true, clientX: ${p.x}, clientY: ${p.y}, button: 0, sourceCapabilities: new InputDeviceCapabilities({ firesTouchEvents: true }) };
      const by = { ...o, pointerId: 9, pointerType: ${J(pen ? "pen" : "mouse")}, isPrimary: true };
      t.dispatchEvent(new PointerEvent('pointerdown', { ...by, buttons: 1 }));
      if (${palm}) document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerId: 11, pointerType: 'touch', isPrimary: true, clientX: 2, clientY: 2 }));
      const e = ${pen} ? new PointerEvent('contextmenu', by) : new MouseEvent('contextmenu', o);
      t.dispatchEvent(e);
      t.dispatchEvent(new PointerEvent('pointerup', by));
      return { fires: e.sourceCapabilities?.firesTouchEvents, prevented: e.defaultPrevented };
    })()`);
    const penOn = async (target, kind) => {
      for (const palm of [false, true]) {
        await finger();
        const at = await centre(app, target);
        const sent = await longPress(at, true, palm);
        assert.deepEqual(sent, { fires: true, prevented: true }, `a pen on a ${kind}${palm ? ", a palm down while it is held" : ""}: ${await why()}`);
        const s = await state(app);
        assert.equal(s?.target.kind, kind, J(s));
        assert.equal(s.touch, false, "at the pen's point, as a right click's");
        await app.run(`__pillContextMenu.close()`);
      }
    };
    await penOn(ROW, "thread");
    await penOn(`document.querySelector('.rail button[data-project]')`, "project");
    assert.deepEqual(await longPress(await centre(app, ROW), false), { fires: true, prevented: false }, "no pointer type: its capabilities say a finger");
    assert.equal(await why(), "touch, the device's");
    assert.equal(await state(app), null);

    const disc = await openTold(app);
    await app.run(`(document.querySelector('.th article.ag[data-k]').tabIndex = -1, true)`);
    await byKeys(`document.querySelector('.th article.ag[data-k]')`, "message");
    await app.run(putInMessage(disc.id));
    await app.until(`!!${CHIP_IN} && !!${CARD_IN}`, 10_000);
    await penOn(CHIP_IN, "entity");
    await penOn(CARD_IN, "deliverable");

    // Chromium picks the word under a pen's long press before it sends the menu: stood in for here, as the events are.
    // On a computer with a pen: under a coarse pointer a chip's title has the chip's own tap area over it.
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await app.until(`!matchMedia('(pointer: coarse)').matches`, 5000);
    await putPen(app);
    const selected = () => app.run(`getSelection().toString().trim()`);
    const clear = () => app.run(`(__pillContextMenu.close(), getSelection().removeAllRanges(), true)`);
    const TITLE_IN = `${CHIP_IN}.querySelector('.echt')`;
    for (const [kind, target] of [["entity", TITLE_IN], ["deliverable", CARD_IN]]) {
      // The menu while the pen is down, and on its lift after a hold longer than a right click's own limit.
      for (const onLift of [false, true]) {
        const what = `a pen on a ${kind}, ${onLift ? "the menu on its lift" : "the menu while held"}`;
        await clear();
        const at = await centre(app, target);
        await app.run(`(__pen.at('pointerdown', ${J(at)}, { buttons: 1 }), true)`);
        if (onLift) await sleep(1700);
        const got = await app.run(`(() => { const p = ${J(at)}, word = __pen.pick(p); if (${onLift}) __pen.at('pointerup', p); return { word, prevented: __pen.at('contextmenu', p) }; })()`);
        assert.ok(got.word, `${what}: a word picked`);
        assert.equal(got.prevented, true, `${what}: ${await why()}`);
        assert.equal((await state(app))?.target.kind, kind, what);
        assert.equal(await selected(), "", `${what}: the picked word let go`);
        if (!onLift) await app.run(`(__pen.at('pointerup', ${J(at)}), true)`);
      }

      // Words selected before the pen came down are the person's: the browser's menu (Copy) stands.
      await clear();
      let at = await centre(app, target);
      let got = await app.run(`(() => { const p = ${J(at)}, word = __pen.pick(p); __pen.at('pointerdown', p, { buttons: 1 }); const prevented = __pen.at('contextmenu', p); __pen.at('pointerup', p); return { word, prevented }; })()`);
      assert.ok(got.word);
      assert.equal(got.prevented, false, `${kind}: words selected before the press`);
      assert.equal(await selected(), got.word);

      // A pen's tap sends no menu: what it left never reaches a later one, past the next press or by the clock alone.
      for (const next of ["press", "clock"]) {
        await clear();
        at = await centre(app, target);
        await app.run(`(__pen.at('pointerdown', ${J(at)}, { buttons: 1 }), __pen.at('pointerup', ${J(at)}), true)`);
        if (next === "clock") await sleep(M.PEN_LIFT_MS + 100);
        got = await app.run(`(() => { const p = ${J(at)}; if (${next === "press"}) for (const t of ['pointerdown', 'pointerup']) document.body.dispatchEvent(new PointerEvent(t, { bubbles: true, pointerId: 7, pointerType: 'touch', isPrimary: true, clientX: 2, clientY: 2 })); return { word: __pen.pick(p), prevented: __pen.at('contextmenu', p) }; })()`);
        assert.ok(got.word);
        assert.equal(got.prevented, false, `${kind}: a tap's, let go by the ${next}: ${await why()}`);
        assert.equal(await state(app), null);
      }
    }

    // A message's words are the pen's to select: the word it picks stays, and the browser's own menu with it.
    await clear();
    const words = await textAt(app, `document.querySelector('.th article.ag[data-k] .txb')`);
    const prose = await app.run(`(() => { const p = ${J(words)}; __pen.at('pointerdown', p, { buttons: 1 }); const word = __pen.pick(p), prevented = __pen.at('contextmenu', p); __pen.at('pointerup', p); return { word, prevented }; })()`);
    assert.ok(prose.word, "a word of the message picked");
    assert.equal(prose.prevented, false, "a pen on a message's words: the browser's own menu");
    assert.match(await why(), /^browser's: message .*"selected":true/);
    assert.equal(await state(app), null);
    assert.equal(await selected(), prose.word, "and they stay selected");

    // A palm set down on a card while a pen is held on a chip, or a mouse is pressed there: its own hold is let go as
    // their menu opens, and neither its menu nor the device's comes over it.
    for (const by of [{ pointerType: "pen", button: 0 }, { pointerType: "mouse", button: 2, pointerId: 1 }]) {
      await clear();
      const palmAt = await centre(app, CARD_IN);
      const at = await centre(app, TITLE_IN);
      const palm = { pointerType: "touch", pointerId: 11 };
      const held = await app.run(`(() => {
        const p = ${J(at)}, c = ${J(palmAt)}, by = ${J(by)}, palm = ${J(palm)};
        __pen.at('pointerdown', p, { ...by, buttons: by.button || 1 });
        __pen.at('pointerdown', c, { ...palm, buttons: 1 });
        const armed = __pillContextMenu.why(), word = __pen.pick(p);
        return { armed, word, prevented: __pen.at('contextmenu', p, by) };
      })()`);
      assert.ok(held.word, `${by.pointerType}: a word picked`);
      assert.equal(held.armed, by.pointerType === "pen" ? "hold: a pen is down" : "hold: armed on deliverable", by.pointerType);
      assert.equal(held.prevented, true, `${by.pointerType}, a palm set down beside it: ${await why()}`);
      assert.equal(await selected(), "", `${by.pointerType}: the picked word let go, a palm down or not`);
      // Past the palm's own clock, then its long press as the device sends it.
      await sleep(M.LONG_PRESS.COMMIT_MS + 200);
      const still = async (when) => {
        const s = await state(app);
        assert.deepEqual([s?.target.kind, s?.touch], ["entity", false], `${by.pointerType}, ${when}: its menu stays: ${await why()}`);
      };
      await still("past the palm's hold");
      assert.equal(await app.run(`document.querySelectorAll('[data-ctx-pressing]').length`), 0, "the card is not left pressed in");
      assert.equal(await app.run(`__pen.at('contextmenu', ${J(palmAt)}, ${J(palm)})`), true, "the device's own menu for the palm never comes over it");
      await still("past the palm's long press");
      await app.run(`(__pen.at('pointerup', ${J(palmAt)}, ${J(palm)}), __pen.at('pointerup', ${J(at)}, ${J(by)}), true)`);
      await still("both lifted");
    }

    // What a pen pressed decides: a menu it sends on something else reads the words selected there as the person's.
    await clear();
    const other = await centre(app, CARD_IN);
    const from = await centre(app, TITLE_IN);
    const moved = await app.run(`(() => { const p = ${J(from)}, c = ${J(other)}; __pen.at('pointerdown', p, { buttons: 1 }); const word = __pen.pick(c), prevented = __pen.at('contextmenu', c); __pen.at('pointerup', c); return { word, prevented }; })()`);
    assert.ok(moved.word, "a word of the card picked");
    assert.equal(moved.prevented, false, `pressed on a chip, the menu on a card: ${await why()}`);
    assert.equal(await state(app), null, "the menu on another target than the pen pressed: the browser's");
    assert.equal(await selected(), moved.word, "and its words stay selected");

    // A palm's hold never runs out ahead of the pen's long press, set down just before the pen or just after it, the pen on
    // a chip or on a message's words.
    // The words beside the chip, by the card: found with no scroll, so the palm's point still holds.
    const WORDS_IN = `document.querySelector('.th article.ag[data-k] #n9c-chip')`;
    const palm = { pointerType: "touch", pointerId: 11 };
    const lift = (penAt, palmAt) => app.run(`(__pen.at('pointerup', ${J(penAt)}), __pen.at('pointerup', ${J(palmAt)}, ${J(palm)}), true)`);
    for (const [what, find] of [["a chip", () => centre(app, TITLE_IN)], ["a message's words", () => textAt(app, WORDS_IN)]]) {
      for (const first of ["palm", "pen"]) {
        const tag = `a pen on ${what}, the ${first} down first`;
        await clear();
        const palmAt = await centre(app, CARD_IN);
        const at = await find();
        const downs = await app.run(`(() => {
          const pen = () => __pen.at('pointerdown', ${J(at)}, { buttons: 1 });
          const palm = () => (__pen.at('pointerdown', ${J(palmAt)}, { ...${J(palm)}, buttons: 1 }), __pillContextMenu.why());
          if (${first === "palm"}) { const said = palm(); pen(); return said; }
          pen();
          return palm();
        })()`);
        assert.equal(downs, first === "palm" ? "hold: armed on deliverable" : "hold: a pen is down", tag);
        await sleep(M.LONG_PRESS.COMMIT_MS + 200);
        assert.equal(await state(app), null, `${tag}: the palm's hold opened no menu: ${await why()}`);
        assert.equal(await app.run(`document.querySelectorAll('[data-ctx-pressing]').length`), 0, `${tag}: the card is not left pressed in`);
        assert.equal(await app.run(`__pen.at('contextmenu', ${J(palmAt)}, ${J(palm)})`), true, `${tag}: nor the device's own menu for the palm`);
        assert.equal(await why(), "touch, a pen is down", tag);
        const got = await app.run(`(() => { const p = ${J(at)}; return { word: __pen.pick(p), prevented: __pen.at('contextmenu', p) }; })()`);
        assert.ok(got.word, `${tag}: a word picked`);
        assert.equal(got.prevented, what === "a chip", `${tag}: the pen's own long press as ever: ${await why()}`);
        assert.equal((await state(app))?.target.kind ?? null, what === "a chip" ? "entity" : null, tag);
        await lift(at, palmAt);
      }
    }

    // The pen gone (lifted, taken by the browser, or hovering after a lift that never came), a finger holds again.
    await clear();
    const cardAt = await centre(app, CARD_IN);
    const chipAt = await centre(app, TITLE_IN);
    for (const [gone, by] of [["pointerup", {}], ["pointercancel", {}], ["pointermove", { buttons: 0 }]]) {
      const said = await app.run(`(() => {
        const finger = (type) => __pen.at(type, ${J(cardAt)}, ${J(palm)});
        __pen.at('pointerdown', ${J(chipAt)}, { buttons: 1 });
        __pen.at('pointermove', ${J(chipAt)}, { buttons: 1 });
        finger('pointerdown');
        const under = __pillContextMenu.why();
        finger('pointerup');
        __pen.at(${J(gone)}, ${J(chipAt)}, ${J(by)});
        finger('pointerdown');
        const after = __pillContextMenu.why();
        finger('pointerup');
        return { under, after };
      })()`);
      assert.deepEqual(said, { under: "hold: a pen is down", after: "hold: armed on deliverable" }, `after the pen's ${gone}`);
    }
    await clear();
  } finally {
    await app.close();
  }
});

for (const [width, height] of [
  [834, 1194],
  [390, 844],
]) {
  test(`a notice's file at ${width}x${height}: its words are a finger's and a pen's to select, never the menu; its bar keeps the hold`, { skip }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { registerKept } = await import("./deliverables-seed.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    const why = () => app.run(`__pillContextMenu.why()`);
    const selected = () => app.run(`getSelection().toString().trim()`);
    const clear = () => app.run(`(__pillContextMenu.close(), getSelection().removeAllRanges(), true)`);
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await byTouch(app);
      const { project, id: thread } = rows(app.hub, "thread").find((r) => r.title === "Client address in the dashboard");
      const deliverable = registerKept(app.hub, { project, thread, name: "Launch note.md", mime: "text/markdown", bytes: Buffer.from("# Launch note\n\nThe launch moves to Tuesday morning, and the partners hear an hour later.\n", "utf8") });
      const text = "The launch note is ready";
      const out = cmd(app.hub, "notice.post", { project, thread, text, key: `n9c-${width}` }, thread);
      const notice = J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.text === text)?.id;
      assert.ok(notice, `the notice posted: ${J(out).slice(0, 400)}`);
      cmd(app.hub, "deliverable.pin", { notice, deliverables: [{ deliverable }] });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
      const PROSE = `document.querySelector('.akn-file .dla-md-body')`;
      const BAR = `document.querySelector('.akn-file .dlv-bar .dlv-title')`;
      await app.until(`!!${PROSE}?.textContent.includes('Tuesday') && !!${BAR}`, 30_000);
      assert.notEqual(await app.run(`getComputedStyle(${PROSE}).userSelect`), "none", "the file's words stay selectable at rest");
      await putPen(app);

      // A finger, held past the hold's clock: nothing pressed in, no menu of ours, the device's own let through, its word kept.
      await clear();
      let at = await textAt(app, PROSE);
      await touch(app, "touchStart", at.x, at.y);
      assert.equal(await why(), "hold: a file's words stay selectable");
      await sleep(M.LONG_PRESS.COMMIT_MS + 200);
      assert.equal(await app.run(`document.querySelectorAll('[data-ctx-pressing]').length`), 0, "never pressed in");
      const byFinger = await app.run(`(() => { const p = ${J(at)}; return { word: __pen.pick(p), prevented: __pen.at('contextmenu', p, { pointerType: 'touch', pointerId: 11 }) }; })()`);
      assert.ok(byFinger.word, "a word picked");
      assert.equal(byFinger.prevented, false, `a finger's: the device's own menu stands: ${await why()}`);
      await touch(app, "touchEnd");
      await sleep(200);
      assert.equal(await state(app), null, "no menu under a finger, nor once let go");
      assert.equal(await selected(), byFinger.word, "a finger's word stays selected");

      // A pen, its menu while it is held and on its lift.
      for (const onLift of [false, true]) {
        const tag = `a pen's, ${onLift ? "on its lift" : "while held"}`;
        await clear();
        at = await textAt(app, PROSE);
        const byPen = await app.run(`(() => { const p = ${J(at)}; __pen.at('pointerdown', p, { buttons: 1 }); const word = __pen.pick(p); if (${onLift}) __pen.at('pointerup', p); const prevented = __pen.at('contextmenu', p); if (${!onLift}) __pen.at('pointerup', p); return { word, prevented }; })()`);
        assert.ok(byPen.word, `${tag}: a word picked`);
        assert.equal(byPen.prevented, false, `${tag}: the browser's own menu: ${await why()}`);
        assert.equal(await state(app), null, tag);
        assert.equal(await selected(), byPen.word, `${tag}: the word stays selected`);
      }

      // The file's bar has no words to select: a finger held there opens the file's menu, as on its card.
      await clear();
      at = await centre(app, BAR);
      await touch(app, "touchStart", at.x, at.y);
      await app.until(`__pillContextMenu.state()?.touch === true`, 5000).catch(async () => assert.fail(`a finger held on the file's bar opened no menu: ${J({ at, why: await why() })}`));
      assert.equal((await state(app)).target.kind, "deliverable");
      await touch(app, "touchEnd");
      await sleep(200);
      await clear();
      await sleep(950);

      // A picture among its words has none to select: held, it opens the file's menu, and the file, too tall to shrink, is
      // locked before that menu comes as anything held is; let go, its words are selected as ever.
      await app.run(`(async () => { const c = document.createElement('canvas'); c.width = 300; c.height = 360; const x = c.getContext('2d'); x.fillStyle = '#5a7d9a'; x.fillRect(0, 0, 300, 360); const i = new Image(); i.id = 'n9c-pic'; i.alt = 'The launch room'; i.style.cssText = 'display:block;width:300px;height:360px'; i.src = c.toDataURL(); await i.decode(); ${PROSE}.append(i); return true; })()`);
      const PIC = `document.getElementById('n9c-pic')`;
      at = await centre(app, PIC);
      await watchLock(app, PIC, `${PROSE}.querySelector('p')`);
      await touch(app, "touchStart", at.x, at.y);
      await app.until(`__pillContextMenu.state()?.touch === true && document.documentElement.dataset.ctxOpen !== undefined`, 5000).catch(async () => assert.fail(`a finger held on a picture in the file opened no menu: ${J({ at, why: await why() })}`));
      assert.equal((await state(app)).target.kind, "deliverable");
      assert.ok((await lockedThrough(app, "a picture in a notice's file", false)) > 280, "taller than what shrinks");
      await touch(app, "touchEnd");
      await sleep(200);
      await clear();
      await sleep(950);
      assert.equal(await app.run(`(() => { const p = ${PROSE}.querySelector('p'); getSelection().selectAllChildren(p); const s = getSelection().toString().trim(); getSelection().removeAllRanges(); return s === p.textContent.trim() && s.length > 0; })()`), true, "its words are selected again");

      // A right click on its words (an iPad's trackpad) is the file's menu still.
      if (width > 600) {
        const { s } = await rightClickWords(app, PROSE, "a notice's file, by a trackpad", () => app.run(`(getSelection().removeAllRanges(), true)`));
        assert.equal(s.target.kind, "deliverable");
        assert.equal(s.touch, false);
      }
    } finally {
      await app.close();
    }
  });
}

test("a phone held by a finger: a thread's and a file's lifted previews, 44px rows inside the window", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedTextDeliverable } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await byTouch(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3`, 20_000);
    let s = await heldFinger(app, { w: 390, h: 844, target: ROW });
    assert.equal(s.target.kind, "thread");
    await app.run(`__pillContextMenu.close()`);
    await fillList(app, project);
    await heldInPlace(app);
    const seeded = seedTextDeliverable(app.hub, { name: "Launch plan.md", mime: "text/markdown", text: "# Launch plan\n\nShip the context menus.\n" });
    await app.run(`__pill.go({ project: ${J(seeded.project)}, screen: { kind: "thread", id: ${J(seeded.thread)} } })`);
    await app.until(`!!document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head')`, 30_000);
    s = await heldFinger(app, { w: 390, h: 844, target: `document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head .dlc-name')` });
    assert.equal(s.target.kind, "deliverable");
    assert.ok(!s.rows.includes("beside"), "a phone has no room beside");
    assert.equal(s.preview.kind, "MD");
    await app.run(`__pillContextMenu.close()`);
    await sleep(950);
    // A link inside a file's card keeps the device's own long press (Open, Copy link): no hold, nothing cancelled.
    await app.run(`(() => { const a = document.createElement('a'); a.id = 'cxa'; a.href = 'https://example.com/plan'; a.textContent = 'the plan online'; a.style.cssText = 'display:inline-block;padding:8px'; a.addEventListener('click', (e) => e.preventDefault()); document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head').append(a); return true; })()`);
    const aAt = await centre(app, `document.getElementById('cxa')`);
    await touch(app, "touchStart", aAt.x, aAt.y);
    await sleep(600);
    const linkMenu = await app.run(`(() => { const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, composed: true, clientX: ${aAt.x}, clientY: ${aAt.y} }); document.getElementById('cxa').dispatchEvent(e); return e.defaultPrevented; })()`);
    await touch(app, "touchEnd");
    await sleep(200);
    assert.equal(linkMenu, false, "the device's own menu on a link stands");
    assert.equal(await state(app), null, "no hold on a link");
  } finally {
    await app.close();
  }
});

test("a phone with a notch: a middle row's column moves as one; a late preview, the keyboard going, a toast and less motion", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const metrics = (height) => app.send("Emulation.setDeviceMetricsOverride", { width: 390, height, deviceScaleFactor: 2, mobile: true });
  const insets = (top, bottom) => app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top, topMax: top, bottom, bottomMax: bottom } });
  try {
    await metrics(844);
    await insets(47, 34);
    await byTouch(app);
    await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } })`);
    await app.until(`!!${ROW} && typeof __pillContextMenu === 'object'`, 20_000);
    // A thread's mark wherever the test wants a row, over the page.
    const id = await app.run(`${ROW}.dataset.rowId`);
    const mark = (top, height = 44) => app.run(`(() => { document.getElementById('cxm-at')?.remove(); const e = document.createElement('div'); e.id = 'cxm-at'; e.dataset.threadId = ${J(id)}; e.style.cssText = 'position:fixed;z-index:5;left:0;right:0;top:${top}px;height:${height}px'; document.body.append(e); return true; })()`);
    const MARK = `document.getElementById('cxm-at')`;
    const placed = () => app.until(`!!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm[data-placed]')`, 5000);
    const open = async () => {
      assert.equal(await app.run(`__pillContextMenu.open(${MARK}, { touch: true })`), true);
      await placed();
    };
    const close = async () => {
      await app.run(`__pillContextMenu.close()`);
      await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    };
    const dy = () => app.run(`document.querySelector('.cxm-layer').style.getPropertyValue('--cxm-dy')`);

    // Neither side has the room for a row half way down: a finger held on it, its card moves the shorter way.
    await mark(380);
    await touch(app, "touchStart", 120, 402);
    await sleep(600);
    await touch(app, "touchEnd");
    await app.until(`__pillContextMenu.state()?.touch === true`, 5000);
    await sleep(450);
    const mid = await column(app);
    const drift = 380 - mid.pvTop;
    assert.ok(Math.abs(drift) > 20 && Math.abs(drift) <= 60, `a middle row has to move, and not far: ${J({ mid, drift })}`);
    assert.equal(await dy(), `${drift}px`, "and starts from the row's own spot");
    assert.ok(Math.min(mid.pvTop, mid.menuTop) >= 55 && Math.max(mid.pvBottom, mid.menuBottom) <= 844 - 42, `inside the notch and the home indicator: ${J(mid)}`);
    await close();
    await sleep(950);

    // Its way in, frame by frame (the animations held and stepped): it starts where the row was, card and menu keep
    // together all the way, and it goes one way only.
    const steps = await app.run(`(async () => {
      if (!__pillContextMenu.open(${MARK}, { touch: true })) throw new Error('no menu');
      while (!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm[data-placed]')) await new Promise((r) => requestAnimationFrame(r));
      const layer = document.querySelector('.cxm-layer'), pv = layer.querySelector('.cxm-pv'), menu = layer.querySelector('.cxm');
      const all = layer.getAnimations({ subtree: true }).filter((a) => a.timeline === document.timeline); // the rows' fade goes by their scroll
      for (const a of all) a.pause();
      window.__cxmAll = all;
      return [0, 20, 40, 80, 120, 200, 279].map((t) => {
        for (const a of all) a.currentTime = t;
        const p = pv.getBoundingClientRect(), m = menu.getBoundingClientRect();
        return { t, mid: (p.top + p.bottom) / 2, gap: layer.dataset.side === 'below' ? m.top - p.bottom : p.top - m.bottom };
      });
    })()`);
    const rest = (mid.pvTop + mid.pvBottom) / 2;
    assert.ok(Math.abs(steps[0].mid - (rest + drift)) <= 1, `from the held spot: ${J({ steps, rest, drift })}`);
    assert.ok(steps.every((s) => s.gap >= 4 && s.gap <= 11), `the menu never over the card, nor away from it: ${J(steps)}`);
    for (let i = 1; i < steps.length; i++) assert.ok(Math.abs(steps[i].mid - rest) <= Math.abs(steps[i - 1].mid - rest) + 0.1, `one way only: ${J(steps)}`);

    // A preview filled in while it is still on its way: placed again, nothing jumps and nothing comes in again.
    const late = await app.run(`(async () => {
      for (const a of window.__cxmAll) a.currentTime = 60;
      const at = () => [document.querySelector('.cxm-pv'), document.querySelector('.cxm')].map((e) => Math.round(e.getBoundingClientRect().top * 10) / 10);
      const before = at(), was = __pillContextMenu.state().preview;
      __pillContextMenu.preview({ ...was, chips: ['Filled in later'] });
      for (let i = 0; i < 4; i++) await new Promise((r) => requestAnimationFrame(r));
      const l = document.querySelector('.cxm-layer');
      const got = { before, after: at(), chip: l.textContent.includes('Filled in later'), dy: l.style.getPropertyValue('--cxm-dy'), same: l.getAnimations({ subtree: true }).filter((a) => a.timeline === document.timeline).every((a) => window.__cxmAll.includes(a)) };
      for (const a of window.__cxmAll) a.finish();
      return got;
    })()`);
    assert.equal(late.chip, true, "the preview was filled in");
    assert.deepEqual([late.after, late.dy, late.same], [late.before, `${drift}px`, true], `mid-lift, it stays where it was: ${J(late)}`);
    await close();

    // A keyboard going (the window's height alone): the menu stays on the side it opened on.
    await insets(0, 0);
    await metrics(500);
    await mark(300);
    await sleep(300);
    await open();
    await sleep(450);
    const short = await column(app);
    assert.equal(short.side, "above", J(short));
    await app.run(`(window.__again = 0, document.querySelector('.cxm-layer').addEventListener('animationstart', () => window.__again++), true)`);
    await metrics(844);
    await app.until(`innerHeight === 844`, 3000);
    await sleep(400);
    const tall = await column(app);
    assert.deepEqual([tall.side, tall.pvTop, tall.menuTop], [short.side, short.pvTop, short.menuTop], `nothing jumps as it goes: ${J({ short, tall })}`);
    assert.equal(await app.run(`window.__again`), 0, "nor comes in again");
    await close();

    // A toast where the card stands, the menu clear of it: it steps aside for the card, and comes back.
    await insets(47, 34);
    await app.run(`(__pill.toast({ id: 'cxm-toast', text: 'Ship the deck', duration: 600_000 }), true)`);
    const CARD = `document.querySelector('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-card')`;
    await app.until(`!!${CARD}`, 5000);
    await sleep(700);
    const t = await app.run(`(() => { const r = ${CARD}.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom) }; })()`);
    const ASIDE = `document.querySelector('.u-toast-stack')?.dataset.yield === '1'`;
    await mark(Math.max(t.top, 55), 140);
    await open();
    await app.until(ASIDE, 3000).catch(() => assert.fail(`the toast stayed over the card: ${J(t)}`));
    await sleep(450);
    const under = await column(app);
    assert.ok(under.pvTop < t.bottom && under.menuTop >= t.bottom + 10, `the card under the toast, the menu clear of it (else this is not the case under test): ${J({ t, under })}`);
    assert.equal(await app.run(ASIDE), true, "and still aside once the column is at rest");
    await close();
    await app.until(`!(${ASIDE})`, 3000);

    // Less motion asked for: at rest from its first frame, a middle row too.
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    await mark(380);
    await open();
    const calm = { ...(await column(app)), moving: await app.run(`document.querySelector('.cxm-layer').getAnimations({ subtree: true }).filter((a) => a.timeline === document.timeline).length`) };
    assert.deepEqual([calm.moving, calm.side, calm.pvTop, calm.menuTop], [0, mid.side, mid.pvTop, mid.menuTop], J({ calm, mid }));
    await close();
  } finally {
    await app.close();
  }
});

test("a tablet on its side: a sidebar row's card and menu from the row's own leading edge, clear of the rail, mirrored in RTL", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1194, height: 834, signal: t.signal });
  try {
    await byTouch(app);
    await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3`, 20_000);
    // Its gap (10px), its 44px rows and its place inside the window are heldFinger's own checks.
    const s = await heldFinger(app, { w: 1194, h: 834, target: ROW });
    const boxes = (row) => app.run(`(() => {
      const box = (e) => { const r = e.getBoundingClientRect(); return { left: r.left, right: r.right, width: r.width }; };
      const pv = document.querySelector('.cxm-pv');
      return { row: box(${row}), pv: box(pv), menu: box(document.querySelector('.cxm:not(.cxm-sub)')), rail: box(document.querySelector('.rail')), ox: parseFloat(pv.style.getPropertyValue('--cxm-ox')) };
    })()`);
    const b = await boxes(`document.querySelector('.col li.trw[data-row-id="${s.target.id}"]')`);
    assert.ok(b.row.width < b.pv.width && b.pv.width === 360, `a row narrower than the card (else this is not the case under test): ${J(b)}`);
    assert.ok(Math.abs(b.pv.left - b.row.left) <= 1 && Math.abs(b.menu.left - b.pv.left) <= 1, `from the row's leading edge: ${J(b)}`);
    assert.ok(b.rail.width >= 40 && b.pv.left >= b.rail.right, `clear of the rail: ${J(b)}`);
    assert.ok(Math.abs(b.ox - (b.row.left + b.row.width / 2 - b.pv.left)) <= 1, `lifted from the row's own middle: ${J(b)}`);
    await app.run(`__pillContextMenu.close()`);
    await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    // RTL: the same row's width, from its right edge.
    await app.run(`(() => { document.documentElement.dir = 'rtl'; const e = document.createElement('div'); e.id = 'cxm-at'; e.dataset.threadId = ${J(s.target.id)}; e.style.cssText = 'position:fixed;z-index:5;left:700px;top:200px;width:232px;height:44px'; document.body.append(e); return true; })()`);
    assert.equal(await app.run(`__pillContextMenu.open(document.getElementById('cxm-at'), { touch: true })`), true);
    await menuAtRest(app);
    const r = await boxes(`document.getElementById('cxm-at')`);
    assert.ok(Math.abs(r.pv.right - r.row.right) <= 1 && Math.abs(r.menu.right - r.pv.right) <= 1, `RTL, from its right edge: ${J(r)}`);
    assert.ok(Math.abs(r.ox - (360 - 116)) <= 1, J(r));
  } finally {
    await app.close();
  }
});

test("a phone on its side with its keyboard up: a project's card gives its counts up for the menu's room (667x220), then its chips (160; a reference's ID too), its name whole; shorter than both need (140), the menu over the card, every row of it seen and pressed; all of it back once there is room", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 667, height: 375, signal: t.signal });
  const metrics = async (height) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 667, height, screenWidth: 667, screenHeight: 375, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerHeight === ${height}`, 3000);
    await sleep(300);
  };
  // The card never takes a press (`pointer-events`), so a point always finds the menu through it: made to, for this
  // look, so that what is under the point is what is seen there.
  const look = () => app.run(`(() => {
    const layer = document.querySelector('.cxm-layer'), pv = layer.querySelector('.cxm-pv'), menu = layer.querySelector('.cxm'), n = pv.querySelector('.cxm-pv-n');
    const m = menu.getBoundingClientRect(), p = pv.getBoundingClientRect();
    pv.style.pointerEvents = 'auto';
    const rows = [...menu.querySelectorAll('.cxm-i')].map((b) => {
      b.scrollIntoView({ block: 'nearest' });
      const r = b.getBoundingClientRect(), on = (y) => b.contains(document.elementFromPoint(r.left + r.width / 2, y));
      return { id: b.dataset.id, h: r.height, seen: r.top >= m.top && r.bottom <= m.bottom, top: on(r.top + 4), mid: on(r.top + r.height / 2), foot: on(r.bottom - 4) };
    });
    menu.querySelector(':scope > .cxm-rows').scrollTop = 0;
    pv.style.pointerEvents = '';
    const side = layer.dataset.side;
    return { side, overlap: layer.dataset.overlap ?? null, z: getComputedStyle(pv).zIndex, shadow: getComputedStyle(menu).boxShadow, gap: side === 'below' ? m.top - p.bottom : p.top - m.bottom,
      chips: pv.querySelector('.cxm-pv-h').offsetHeight, id: pv.querySelector('.cxm-id')?.offsetHeight ?? null, name: (() => { const t = pv.querySelector('.cxm-pv-t'), r = t.getBoundingClientRect(); return { h: r.height, whole: t.scrollHeight <= t.clientHeight && r.top >= p.top && r.bottom <= p.bottom && (side === 'below' ? r.bottom <= m.top : r.top >= m.bottom) }; })(),
      counts: n ? { cells: n.children.length, h: n.offsetHeight } : null, menu: { top: m.top, bottom: m.bottom }, pv: { top: p.top, bottom: p.bottom }, vh: innerHeight, rows };
  })()`);
  const pressed = (l, at, least = 4) => {
    assert.ok(Math.min(l.menu.top, l.pv.top) >= 8 && Math.max(l.menu.bottom, l.pv.bottom) <= l.vh - 8, `inside the window: ${at}`);
    assert.ok(l.rows.length >= least && l.rows.every((r) => r.h >= 44 && r.seen && r.top && r.mid && r.foot), `every row seen whole and pressed: ${at}`);
  };
  try {
    await metrics(375);
    await byTouch(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`typeof __pillContextMenu === 'object' && !!${ROW}`, 20_000);
    // The same project's button by the window's top, its menu below, and by its foot, its menu above.
    for (const [side, top] of [["below", 8], ["above", 170]]) {
      await metrics(220);
      await app.run(`(() => { document.getElementById('cxm-at')?.remove(); const e = document.createElement('button'); e.id = 'cxm-at'; e.dataset.project = ${J(project)}; e.style.cssText = 'position:fixed;z-index:5;left:64px;top:${top}px;width:44px;height:44px;opacity:0'; document.body.append(e); return true; })()`);
      assert.equal(await app.run(`__pillContextMenu.open(document.getElementById('cxm-at'), { touch: true })`), true);
      await app.until(`!!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm-pv-n li')`, 10_000).catch(() => assert.fail("the project's counts never came (else this is not the case under test)"));
      await sleep(450);
      const up = await look();
      let at = J({ side, up });
      assert.deepEqual([up.side, up.overlap, up.z], [side, null, side === "above" ? "1" : "auto"], `220 high, room for both: ${at}`);
      assert.ok(Math.abs(up.gap - 10) <= 1, `10px clear: ${at}`);
      assert.ok(up.counts.cells > 0 && up.counts.h === 0 && up.chips > 0, `its counts given up, not its chips: ${at}`);
      pressed(up, at);
      // Shorter with the menu open: its chips given up as well, so its name stands whole, clear of the menu's 88px.
      await metrics(160);
      const named = await look();
      at = J({ side, named });
      assert.deepEqual([named.side, named.overlap, named.chips, named.counts.h], [side, null, 0, 0], at);
      assert.ok(named.gap >= 5 && named.gap <= 11 && named.name.h >= 22 && named.name.whole, `its name whole, clear of the menu: ${at}`);
      pressed(named, at);
      // Shorter still: too little for 88px of menu beside even that card.
      await metrics(140);
      const least = await look();
      at = J({ side, least });
      assert.ok(least.side === side && least.gap < -1, `the two overlap (else this is not the case under test): ${at}`);
      assert.deepEqual([least.overlap, least.z], ["", "auto"], `the card never over the menu's rows: ${at}`);
      assert.ok(least.menu.bottom - least.menu.top >= 87.5, at);
      pressed(least, at);
      // Its shadow on the card it covers: up where the card is over it, down where it is under.
      assert.match(least.shadow, side === "below" ? /0px -12px 28px -8px/ : /0px 12px 28px -8px/, at);
      // The keyboard gone (the height alone): the counts back, and the mark gone with the overlap.
      await metrics(375);
      const tall = await look();
      at = J({ side, tall });
      assert.deepEqual([tall.side, tall.overlap, tall.z], [side, null, side === "above" ? "1" : "auto"], at);
      assert.ok(Math.abs(tall.gap - 10) <= 1 && tall.counts.h > 0 && tall.chips > 0, `10px clear, its counts and chips back: ${at}`);
      assert.match(tall.shadow, /0px 12px 28px -8px/, at);
      // And back up: marked again.
      await metrics(140);
      assert.deepEqual([(await look()).overlap, (await look()).z], ["", "auto"]);
      await app.run(`__pillContextMenu.close()`);
      await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    }
    // A reference in a message's words, whose card has an ID under its name and no counts: the ID goes as the chips do.
    const ref = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    for (const [side, top] of [["below", 8], ["above", 170]]) {
      await metrics(220);
      await app.run(`(() => { document.getElementById('cxm-at')?.remove(); const e = document.createElement('button'); e.id = 'cxm-at'; e.dataset.entity = ${J(ref.id)}; e.dataset.kind = 'thread'; e.style.cssText = 'position:fixed;z-index:5;left:64px;top:${top}px;width:44px;height:44px;opacity:0'; document.body.append(e); return true; })()`);
      assert.equal(await app.run(`__pillContextMenu.open(document.getElementById('cxm-at'), { touch: true })`), true);
      await app.until(`!!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm[data-placed]') && !!document.querySelector('.cxm-pv .cxm-id')`, 10_000);
      await sleep(450);
      const up = await look();
      let at = J({ side, up });
      assert.ok(up.side === side && up.chips > 0 && up.id > 0, `220 high: its chips and its ID shown: ${at}`);
      await metrics(160);
      const named = await look();
      at = J({ side, named });
      assert.deepEqual([named.side, named.overlap, named.chips, named.id], [side, null, 0, 0], `its chips and its ID given up: ${at}`);
      assert.ok(named.gap >= 5 && named.gap <= 11 && named.name.h >= 22 && named.name.whole, `its name whole, clear of the menu: ${at}`);
      pressed(named, at, 3);
      await metrics(375);
      const tall = await look();
      assert.ok(tall.chips > 0 && tall.id > 0, `both back: ${J({ side, tall })}`);
      await app.run(`__pillContextMenu.close()`);
      await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    }
  } finally {
    await app.close();
  }
});

/**
 * A menu's box (`sel`) and the rows in it, as drawn now: the box clips and never scrolls, its rows do. `bar`, the room a
 * scrollbar takes of them; `fade`, how far the mask as drawn fades each edge (never the numbers it is made from: they can
 * move while it stands still); `rows`, each one's place against the box's edges.
 */
const scrollerOf = (app, sel) => app.run(`(() => {
  const m = document.querySelector(${J(sel)}), l = m.querySelector(':scope > .cxm-rows'), b = m.getBoundingClientRect(), c = getComputedStyle(m), s = getComputedStyle(l);
  return { clips: [c.overflowX, c.overflowY], radius: c.borderRadius, boxScrolls: m.scrollHeight > m.clientHeight || m.scrollTop > 0, top: b.top, bottom: b.bottom, vh: innerHeight,
    at: l.scrollTop, most: l.scrollHeight - l.clientHeight, bar: l.offsetWidth - l.clientWidth, masked: s.maskImage !== 'none', fade: s.maskImage === 'none' ? [0, 0] : [...s.maskImage.matchAll(/min\\(([\\d.]+)px/g)].map((x) => Number(x[1])), cap: l.clientHeight * 0.18,
    rows: [...l.querySelectorAll(':scope > .cxm-i')].map((e) => { const r = e.getBoundingClientRect(); return { id: e.dataset.id, above: r.top - b.top, below: b.bottom - r.bottom, top: r.top, focused: e === document.activeElement }; }) };
})()`);

test("a menu taller than its window: its rows scroll inside its rounded box, no bar over its corners, each edge with more to reach faded, the first and last rows whole (a phone on its side, 863x307)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 863, height: 307, signal: t.signal });
  const metrics = async (height) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 863, height, screenWidth: 863, screenHeight: 384, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerHeight === ${height}`, 3000);
    await sleep(300);
  };
  const MENU = ".cxm-layer:not([data-u-leave]) > .cxm";
  const to = async (at) => {
    await app.run(`new Promise((done) => { document.querySelector('${MENU} > .cxm-rows').scrollTop = ${at}; requestAnimationFrame(() => requestAnimationFrame(() => done(true))); })`);
    return scrollerOf(app, MENU);
  };
  try {
    await metrics(307);
    await byTouch(app);
    const ref = rows(app.hub, "thread").find((x) => x.title === "Client address in the dashboard");
    await app.run(`__pill.go({ project: ${J(ref.project)}, screen: { kind: "none" } })`);
    await app.until(`typeof __pillContextMenu === 'object' && !!${ROW}`, 20_000);
    for (const height of [307, 220, 160]) {
      await metrics(height);
      await app.run(`(() => { document.getElementById('cxm-at')?.remove(); const e = document.createElement('button'); e.id = 'cxm-at'; e.dataset.entity = ${J(ref.id)}; e.dataset.kind = 'thread'; e.style.cssText = 'position:fixed;z-index:5;left:64px;top:8px;width:44px;height:44px;opacity:0'; document.body.append(e); return true; })()`);
      assert.equal(await app.run(`__pillContextMenu.open(document.getElementById('cxm-at'), { touch: true })`), true);
      await menuAtRest(app);
      const start = await scrollerOf(app, MENU);
      assert.ok(start.most > 0, `${height} high: it scrolls (else this is not the case under test): ${J(start)}`);
      assert.deepEqual([start.clips, start.radius, start.boxScrolls, start.bar], [["hidden", "hidden"], "16px", false, 0], `${height}: its rounded box clips, with no bar: ${J(start)}`);
      assert.deepEqual([start.at, start.fade, start.masked], [0, [0, 24], true], `${height}: more below alone: ${J(start)}`);
      assert.ok(Math.abs(start.rows[0].above - 6) <= 0.5, `${height}: its first row whole: ${J(start)}`);
      // A finger drags its rows, never its box.
      const x = 180;
      const from = start.bottom - 20;
      await touch(app, "touchStart", x, from);
      for (let i = 1; i <= 6; i++) await touch(app, "touchMove", x, from - i * 8);
      await sleep(60);
      const held = await scrollerOf(app, MENU);
      await touch(app, "touchEnd");
      assert.ok(held.at > 0 && !held.boxScrolls, `${height}: a finger scrolls its rows: ${J(held)}`);
      await sleep(300);
      const middle = await to(start.most / 2);
      assert.deepEqual([middle.fade, middle.boxScrolls], [[24, 24], false], `${height}: more both ways: ${J(middle)}`);
      const end = await to(1e6);
      assert.deepEqual([end.fade, end.boxScrolls], [[24, 0], false], `${height}: more above alone: ${J(end)}`);
      assert.ok(Math.abs(end.at - end.most) <= 1 && Math.abs(end.rows.at(-1).below - 6) <= 1, `${height}: its last row whole: ${J(end)}`);
      await app.run(`__pillContextMenu.close()`);
      await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    }
    // Room for all of it: nothing scrolls, and nothing fades.
    await metrics(844);
    await app.run(`__pillContextMenu.open(document.getElementById('cxm-at'), { touch: true })`);
    await menuAtRest(app);
    const fits = await scrollerOf(app, MENU);
    assert.deepEqual([fits.most, fits.boxScrolls, fits.fade, fits.masked], [0, false, [0, 0], false], `a menu that fits, its edges sharp: ${J(fits)}`);
  } finally {
    await app.close();
  }
});

test("with a mouse in a short window: the menu and its submenu scroll inside their rounded boxes; a row the keys reach is clear of the fade; the submenu beside its row wherever the menu is scrolled to", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1100, height: 280, hover: true, signal: t.signal });
  const MENU = ".cxm-layer:not([data-u-leave]) > .cxm:not(.cxm-sub)";
  const SUB = ".cxm-layer:not([data-u-leave]) > .cxm-sub";
  const open = async () => {
    assert.equal(await app.run(`__pillContextMenu.open(${ROW}, { x: 240, y: 20 })`), true);
    await menuAtRest(app);
  };
  // The fade follows the scroll one drawn frame late, so each look at it after a key waits for frames, not for a time.
  // Up from the foot to a row, by the keys: the menu stays scrolled.
  const upTo = async (id) => {
    for (let i = 0; i < 20; i++) {
      await key(app, "ArrowUp", { vk: 38 });
      await placedAgain(app);
      if ((await scrollerOf(app, MENU)).rows.find((r) => r.focused)?.id === id) return;
    }
    assert.fail(`the keys never reached ${id}: ${J(await scrollerOf(app, MENU))}`);
  };
  const clears = (m, what) => {
    const r = m.rows.find((x) => x.focused);
    assert.ok(r, `${what}: a row has the keys: ${J(m)}`);
    assert.ok(r.above >= Math.min(m.fade[0], m.cap) - 1 && r.below >= Math.min(m.fade[1], m.cap) - 1, `${what}: ${r.id} clear of the fade: ${J(m)}`);
    return r.id;
  };
  try {
    await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } })`);
    await app.until(`typeof __pillContextMenu === 'object' && !!${ROW}`, 20_000);
    await open();
    const start = await scrollerOf(app, MENU);
    assert.ok(start.most > 0, `it scrolls (else this is not the case under test): ${J(start)}`);
    assert.deepEqual([start.clips, start.radius, start.boxScrolls, start.bar, start.fade], [["hidden", "hidden"], "12px", false, 0, [0, 24]], J(start));
    // Down through every row and round to the first, then up to the last.
    const reached = [];
    for (let i = 0; i < start.rows.length * 2 + 2 && new Set(reached).size === reached.length; i++) {
      await key(app, "ArrowDown", { vk: 40 });
      await placedAgain(app);
      reached.push(clears(await scrollerOf(app, MENU), "Down"));
    }
    assert.ok(reached.length >= 6 && reached.at(-1) === reached[0], `round to the first again: ${J(reached)}`);
    await key(app, "ArrowUp", { vk: 38 });
    await placedAgain(app);
    const foot = await scrollerOf(app, MENU);
    assert.equal(clears(foot, "Up"), reached.at(-2));
    assert.ok(foot.at > 0, J(foot));
    // Snooze's times beside its row, the menu still scrolled.
    await upTo("snooze");
    await key(app, "ArrowRight", { vk: 39 });
    await app.until(`!!document.querySelector('${SUB}[data-placed]')`, 5000);
    await menuAtRest(app);
    const [menu, sub] = [await scrollerOf(app, MENU), await scrollerOf(app, SUB)];
    const row = menu.rows.find((r) => r.id === "snooze");
    assert.ok(menu.at > 0, `the menu is scrolled (else this is not the case under test): ${J(menu)}`);
    const beside = Math.max(8, Math.min(row.top - 4, sub.vh - 8 - (sub.bottom - sub.top)));
    assert.ok(Math.abs(sub.top - beside) <= 1, `beside its row, inside the window: ${J({ beside, row, sub })}`);
    assert.deepEqual([sub.clips, sub.radius, sub.boxScrolls, sub.most, sub.fade], [["hidden", "hidden"], "12px", false, 0, [0, 0]], J(sub));
    clears(sub, "Right");
    await app.run(`__pillContextMenu.close()`);
    await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    // Shorter than the submenu too: it scrolls as the menu does.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1100, height: 100, deviceScaleFactor: 0, mobile: false });
    await app.until(`innerHeight === 100`, 3000);
    await sleep(300);
    await open();
    await upTo("snooze");
    await key(app, "ArrowRight", { vk: 39 });
    await app.until(`!!document.querySelector('${SUB}[data-placed]')`, 5000);
    await menuAtRest(app);
    const short = await scrollerOf(app, SUB);
    assert.ok(short.most > 0 && short.top >= 8 && short.bottom <= short.vh - 8, `it scrolls, inside the window: ${J(short)}`);
    assert.deepEqual([short.clips, short.boxScrolls, short.bar, short.fade], [["hidden", "hidden"], false, 0, [0, 24]], J(short));
    await key(app, "End", { vk: 35 });
    await placedAgain(app);
    clears(await scrollerOf(app, SUB), "End");
  } finally {
    await app.close();
  }
});

test("a toast where the column comes to rest, clear of where it starts: measured again as the card's or the menu's own way in ends, never as a fade does", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const metrics = (height) => app.send("Emulation.setDeviceMetricsOverride", { width: 390, height, deviceScaleFactor: 2, mobile: true });
  const frames = (n) => app.run(`new Promise((done) => { let i = 0; const f = () => (++i > ${n} ? done(true) : requestAnimationFrame(f)); f(); })`);
  const ASIDE = `document.querySelector('.u-toast-stack')?.dataset.yield === '1'`;
  try {
    await metrics(844);
    await byTouch(app);
    await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "none" } })`);
    await app.until(`!!${ROW} && typeof __pillContextMenu === 'object'`, 20_000);
    const id = await app.run(`${ROW}.dataset.rowId`);
    const open = async (top) => {
      await app.run(`(() => { document.getElementById('cxm-at')?.remove(); const e = document.createElement('div'); e.id = 'cxm-at'; e.dataset.threadId = ${J(id)}; e.style.cssText = 'position:fixed;z-index:5;left:0;right:0;top:${top}px;height:44px'; document.body.append(e); return true; })()`);
      assert.equal(await app.run(`__pillContextMenu.open(document.getElementById('cxm-at'), { touch: true })`), true);
      await app.until(`!!document.querySelector('.cxm-layer:not([data-u-leave]) .cxm[data-placed]')`, 5000);
    };
    const close = async () => {
      await app.run(`__pillContextMenu.close()`);
      await app.until(`!document.querySelector('.cxm-layer')`, 3000);
    };
    await open(120);
    const h = await app.run(`({ pv: document.querySelector('.cxm-pv').offsetHeight, menu: document.querySelector('.cxm').offsetHeight })`);
    await close();
    await app.run(`(__pill.toast({ id: 'cxm-rest', text: 'Ship the deck', duration: 600_000 }), true)`);
    const CARD = `document.querySelector('.u-toasts .u-toast-item:not([data-leaving]) .u-toast-card')`;
    await app.until(`!!${CARD}`, 5000);
    await sleep(700);
    // What is nearer the toast than this has it step aside (Toast.tsx, CLEAR).
    const near = 10 + (await app.run(`${CARD}.getBoundingClientRect().bottom`));
    // Every way in held at its start, from its first frame, until the test moves it: what a busy machine draws in time
    // never decides what the first measure sees.
    await app.run(`(() => { const s = document.createElement('style'); s.textContent = '.cxm-layer *{animation-play-state:paused!important}'; document.head.append(s); return true; })()`);
    const wayIn = (body) => app.run(`(() => { const all = document.querySelector('.cxm-layer').getAnimations({ subtree: true }).filter((a) => a.timeline === document.timeline); ${body} })()`);
    const tops = () => app.run(`['.cxm-pv', '.cxm'].map((s) => document.querySelector('.cxm-layer ' + s).getBoundingClientRect().top)`);
    // Below: a window where a card 60px down its spot has to come up under the toast, its menu behind it.
    // Above: a row whose menu comes to rest 5px too near, from 6px and a little of its height further down.
    const total = 8 + h.pv + 10 + h.menu;
    const below = { vh: Math.round(total + near - 16), top: Math.round(near - 16 + 60), side: "below" };
    const above = { vh: 844, top: Math.round(near - 5 + h.menu + 10), side: "above" };
    for (const [name, c] of [["cxm-lift", below], ["cxm-down", below], ["cxm-up", above]]) {
      await metrics(c.vh);
      await app.until(`innerHeight === ${c.vh}`, 3000);
      await sleep(700);
      await open(c.top);
      await frames(6);
      const from = await tops();
      const seen = J({ name, c, near, h, from });
      assert.equal(await app.run(`document.querySelector('.cxm-layer').dataset.side`), c.side, seen);
      assert.ok(Math.min(...from) >= near, `it starts clear of the toast: ${seen}`);
      assert.equal(await app.run(ASIDE), false, `nothing to step aside for yet: ${seen}`);
      // As good as at rest, no way in ended: it stands under the toast, and nothing has measured it there.
      await wayIn(`window.__ends = []; document.querySelector('.cxm-layer').addEventListener('animationend', (e) => window.__ends.push(e.animationName)); for (const a of all) if (a.animationName !== 'cxm-in') a.currentTime = 279; return true;`);
      await frames(6);
      const rest = await tops();
      assert.ok(Math.min(...rest) < near - 1, `it rests where the toast is: ${J({ seen, rest })}`);
      // The fades end: no measure, on either.
      await wayIn(`for (const a of all) if (a.animationName === 'cxm-in') a.finish(); return true;`);
      await app.until(`window.__ends.filter((n) => n === 'cxm-in').length === 3`, 3000).catch(async () => assert.fail(`the fades ended: ${J(await app.run(`window.__ends`))}`));
      await frames(6);
      assert.equal(await app.run(ASIDE), false, `a fade's end is not the column's rest: ${seen}`);
      // One of the two moves ends, alone: measured again, and the toast steps aside.
      await wayIn(`all.find((a) => a.animationName === ${J(name)}).finish(); return true;`);
      await app.until(ASIDE, 3000).catch(async () => assert.fail(`the toast stayed over the column at rest: ${J({ seen, ends: await app.run(`window.__ends`) })}`));
      assert.deepEqual(await app.run(`window.__ends.filter((n) => n !== 'cxm-in')`), [name], "by that end alone");
      assert.equal(await app.run(`document.querySelector('.u-toast-stack').hasAttribute('inert')`), true, "and takes no press there");
      await close();
      await app.until(`!(${ASIDE})`, 3000).catch(() => assert.fail(`the toast never came back: ${seen}`));
      assert.equal(await app.run(`document.querySelector('.u-toast-stack').hasAttribute('inert')`), false);
    }
  } finally {
    await app.close();
  }
});

// ── The demo's Home server ────────────────────────────────────────────────────────────────────────────────────────

/** What a test has running or on disk now that a signal would leave behind, each undone by a call. */
const leftovers = new Set();
const SIGNALS = ["SIGINT", "SIGTERM", "SIGHUP"];
/** Undone at once, the last made first, and then the signal does what it does: this process ends by it. */
const struck = (signal) => {
  for (const undo of [...leftovers].reverse()) {
    try {
      undo();
    } catch {}
  }
  leftovers.clear();
  for (const s of SIGNALS) process.off(s, struck);
  process.kill(process.pid, signal);
};
/**
 * `undo` runs if this process is ended by a signal (Ctrl-C, or what runs the tests stopping it) before the function
 * answered is called. Node runs no test's `after` then, and a demo in a group of its own never hears of the Ctrl-C.
 */
function ifStruck(undo) {
  if (!leftovers.size) for (const s of SIGNALS) process.on(s, struck);
  leftovers.add(undo);
  return () => {
    if (leftovers.delete(undo) && !leftovers.size) for (const s of SIGNALS) process.off(s, struck);
  };
}
/** A new folder, `name` and some letters, gone by `remove` or by a signal (`before` first, then). */
function scratch(name, before = () => {}) {
  const dir = mkdtempSync(name);
  const remove = () => rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  const clear = ifStruck(() => (before(), remove()));
  return { dir, remove: () => (remove(), clear()) };
}

/**
 * The demo run from a tree of links to this one, for programs of the test's own in place of some: each of `own`, by its
 * path from pill/, a shell script's text given the real one's path and the tree's.
 */
function demoTree(t, own) {
  // Never in /dev/shm, often mounted noexec (browser.mjs, `demoEnv`): a program is run from it.
  const { dir: tree, remove } = scratch(join(tmpdir(), "pill-demo-tree-"));
  t.after(remove);
  const pill = resolve(here, "../../..");
  mkdirSync(join(tree, "client"));
  mkdirSync(join(tree, "target/release/examples"), { recursive: true });
  for (const p of ["client/app", "client/sync", "crates", "plugins", "target/release/pill-hub", "target/release/examples/stand_in_node"]) {
    if (own[p]) writeFileSync(join(tree, p), `#!/bin/sh\n${own[p](join(pill, p), tree)}`, { mode: 0o755 });
    else symlinkSync(join(pill, p), join(tree, p));
  }
  return tree;
}

/**
 * The demo on a folder of its own that it keeps from one start to the next; `tree`: run from there (`demoTree`). It
 * runs in a group of its own, with all it starts, so `kill` ends them all at once.
 */
async function keptDemo(t, { tree = null } = {}) {
  const script = tree ? join(tree, "client/app/demo/run.mjs") : resolve(here, "../demo/run.mjs");
  const node = tree ? ["--preserve-symlinks", "--preserve-symlinks-main"] : [];
  const { demoEnv, ephemeralTmpdir } = await import("./browser.mjs");
  const tmp = ephemeralTmpdir();
  /** The group of the demo last started, until its hub has stopped too. */
  let group = null;
  const killGroup = () => {
    try {
      if (group) process.kill(-group, "SIGKILL");
    } catch {}
  };
  const { dir, remove } = scratch(join(tmp, "pill-demo-kept-"), killGroup);
  const hub = join(dir, "hub");
  const get = (what, args = {}) => JSON.parse(execFileSync(HUB, ["get", what, J(args), "--data", hub], { maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "pipe"] }).toString()).result;
  let demo = null;
  let log = "";
  /** Ended by `end`, and its hub with it: the folder is free once nothing answers there. */
  const ended = async (end) => {
    const was = demo;
    demo = null;
    if (!was) return;
    if (was.exitCode === null && was.signalCode === null) {
      const gone = new Promise((r) => was.once("exit", r));
      end(was);
      await gone;
    }
    for (const by = Date.now() + 15_000; ; await sleep(100)) {
      try {
        get("status");
      } catch {
        group = null;
        return;
      }
      if (Date.now() > by) assert.fail("the demo's hub never stopped");
    }
  };
  const stop = () => ended((d) => d.kill("SIGTERM"));
  const kill = () => ended(killGroup);
  /** Waits for `ok`, the demo running; fails with what it said. */
  const until = async (ok, what, ms = 60_000) => {
    for (const by = Date.now() + ms; !ok(); await sleep(50)) if (!demo || demo.exitCode !== null || Date.now() > by) assert.fail(`${what} (${demo?.exitCode}): ${log.slice(-2000)}`);
  };
  /** The demo started on the folder. */
  const launch = () => {
    log = "";
    demo = spawn(process.execPath, [...node, script, "--port", "0", "--dir", dir, "--bare"], { env: demoEnv(tmp), stdio: ["ignore", "pipe", "pipe"], detached: true });
    group = demo.pid;
    for (const out of [demo.stdout, demo.stderr]) out.on("data", (d) => (log += d));
  };
  /** That demo, up. */
  const up = async () => {
    await until(() => /\bapp: http/.test(log), "the demo did not start");
    assert.match(log, /node: Home server came and went/);
    assert.doesNotMatch(log, /Home server still connected/, "the hub said it was gone before anything else");
  };
  t.after(async () => {
    await kill().catch(() => {});
    killGroup();
    remove();
  });
  const home = () => JSON.parse(readFileSync(join(dir, "home-node.json"), "utf8")).node;
  return {
    hub, get, stop, kill, until, launch, up, home,
    state: () => rows(hub, "node").find((r) => r.id === home()).state ?? "running",
    connected: () => get("status").connected.includes(home()),
    /** Each state the hub set the Home server to since `rev`, in order. */
    setSince: (rev) => hubEvents(hub, rev).filter((e) => e.kind === "node.state_set" && e.row.id === home()).map((e) => e.detail.state),
    /** The demo's own mark that the pause is its own. */
    mark: join(dir, "home-paused"),
    marked: () => existsSync(join(dir, "home-paused")),
  };
}

test("the demo on a folder it keeps: a Home server left paused or off is never touched; one running is paused while it comes and goes, then resumed", { skip }, async (t) => {
  const d = await keptDemo(t);
  d.launch();
  await d.up();
  assert.deepEqual([d.state(), d.setSince(0), d.marked()], ["running", ["paused", "running"], false], "a new folder's");
  for (const [name, state, want] of [["node.pause", "paused", []], ["node.turn_off", "off", []], ["node.resume", "running", ["paused", "running"]]]) {
    cmd(d.hub, name, { node: d.home() });
    assert.equal(d.state(), state);
    const { revision } = d.get("status");
    await d.stop();
    d.launch();
    await d.up();
    assert.deepEqual([d.state(), d.setSince(revision), d.marked()], [state, want, false], `kept ${state}`);
    assert.ok(!d.connected(), `kept ${state}: offline`);
  }
});

test("the demo's Home server slow to go: resumed only after its line to the hub closes; the demo killed before that, resumed by the next start", { skip }, async (t) => {
  // A Home server of the test's own: told to stop, it says so (`asked`) and keeps its line to the hub until the test lets
  // it go (`let-go`). Every other node is the real one. Its input stays open (`in`): the stand-in node goes by itself
  // once that ends.
  const tree = demoTree(t, {
    "target/release/examples/stand_in_node": (real, tree) => `case "$*" in *"--os Ubuntu 24.04"*) ;; *) exec "${real}" "$@" ;; esac
rm -f "${tree}/in"; mkfifo "${tree}/in"; exec 3<>"${tree}/in"
"${real}" "$@" <&3 &
line=$!
trap ': > "${tree}/asked"; while [ ! -e "${tree}/let-go" ]; do sleep 0.05; done; kill $line; exit 0' TERM
wait $line
`,
  });
  const asked = () => existsSync(join(tree, "asked"));
  const d = await keptDemo(t, { tree });

  d.launch();
  await d.until(asked, "the Home server was never told to stop");
  // Past the 2 s the demo gives it to exit, within the 5 s more it gives the hub to say it is gone.
  await sleep(3000);
  assert.deepEqual([d.connected(), d.state(), d.setSince(0), d.marked()], [true, "paused", ["paused"], true], "still connected, so not resumed");
  writeFileSync(join(tree, "let-go"), "");
  await d.up();
  assert.deepEqual([d.connected(), d.state(), d.setSince(0), d.marked()], [false, "running", ["paused", "running"], false], "gone, then resumed");
  await d.stop();

  rmSync(join(tree, "asked"));
  rmSync(join(tree, "let-go"));
  d.launch();
  await d.until(asked, "the Home server was never told to stop");
  assert.equal(d.state(), "paused");
  const { revision } = d.get("status");
  await d.kill();
  assert.equal(d.marked(), true, "killed while it held Home paused");
  writeFileSync(join(tree, "let-go"), "");
  d.launch();
  await d.up();
  assert.deepEqual([d.state(), d.setSince(revision), d.marked()], ["running", ["running"], false], "the next start resumes it");
});

test("the demo's own resume of its Home server refused: the next start resumes it, unless it was resumed and paused by hand since", { skip }, async (t) => {
  const tree = demoTree(t, {
    "target/release/pill-hub": (real, tree) => `if [ "$1 $2" = "cmd node.resume" ] && [ -e "${tree}/refuse" ]; then echo '{"ok":false,"error":"refused by the test"}'; exit 1; fi
exec "${real}" "$@"
`,
  });
  const d = await keptDemo(t, { tree });
  const refuse = (on) => (on ? writeFileSync(join(tree, "refuse"), "") : rmSync(join(tree, "refuse")));
  const again = async () => {
    const { revision } = d.get("status");
    await d.stop();
    d.launch();
    await d.up();
    return [d.state(), d.setSince(revision), d.marked()];
  };

  refuse(true);
  d.launch();
  await d.up();
  assert.deepEqual([d.state(), d.setSince(0), d.marked()], ["paused", ["paused"], true], "refused: still paused, and marked");
  assert.deepEqual(await again(), ["paused", [], true], "refused once more: no second pause, and the mark stays");
  refuse(false);
  assert.deepEqual(await again(), ["running", ["running"], false], "taken: the pause was the demo's own");

  refuse(true);
  assert.deepEqual(await again(), ["paused", ["paused"], true]);
  for (const name of ["node.resume", "node.pause"]) cmd(d.hub, name, { node: d.home() });
  refuse(false);
  assert.deepEqual(await again(), ["paused", [], false], "paused by hand since: left so, and no mark of the demo's");
  assert.deepEqual(await again(), ["paused", [], false], "and the start after that");

  // One an older demo left says only whose the pause was.
  writeFileSync(d.mark, "");
  assert.deepEqual(await again(), ["running", ["running"], false], "an empty mark");
});

test("Ctrl-C while the demo runs in a group of its own: the demo, its hub and its folder go with the tests", { skip }, async (t) => {
  // This very file run on its own, as by hand, for the one test that keeps a demo; its folders in one of this test's.
  const { dir: tmp, remove } = scratch(join(tmpdir(), "pill-demo-struck-"));
  const env = { ...process.env, TMPDIR: tmp };
  delete env.NODE_TEST_CONTEXT;
  const run = spawn(process.execPath, ["--test-name-pattern=^the demo on a folder it keeps", fileURLToPath(import.meta.url)], { env, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  for (const out of [run.stdout, run.stderr]) out.on("data", (d) => (log += d));
  const ended = new Promise((r) => run.once("exit", (code, signal) => r([code, signal])));
  /** What runs now: each one's group and words (one that has ended and is not collected yet does not). */
  const running = () =>
    execFileSync("ps", ["-A", "-ww", "-o", "pgid=,stat=,args="], { maxBuffer: 1 << 26 }).toString().split("\n")
      .map((l) => /^\s*(\d+)\s+(\S+)\s+(.*)$/.exec(l)).filter((m) => m && !m[2].startsWith("Z")).map((m) => ({ group: Number(m[1]), args: m[3] }));
  const kept = () => readdirSync(tmp).filter((f) => f.startsWith("pill-demo-kept-"));
  let group = null;
  const inGroup = () => running().filter((p) => p.group === group).map((p) => p.args);
  t.after(async () => {
    run.kill("SIGKILL");
    try {
      if (group) process.kill(-group, "SIGKILL");
    } catch {}
    remove();
  });
  const up = () => {
    group ??= running().find((p) => p.args.includes("demo/run.mjs") && p.args.includes(join(tmp, "pill-demo-kept-")))?.group ?? null;
    return group !== null && inGroup().some((args) => args.startsWith(HUB)) && existsSync(join(tmp, kept()[0], "home-node.json"));
  };
  for (const by = Date.now() + 60_000; !up(); await sleep(100)) if (run.exitCode !== null || Date.now() > by) assert.fail(`no demo came up (${run.exitCode}): ${log.slice(-2000)}`);
  run.kill("SIGINT");
  assert.deepEqual(await ended, [null, "SIGINT"], `ended by the signal itself: ${log.slice(-2000)}`);
  assert.deepEqual(kept(), [], "its folder is gone");
  for (const by = Date.now() + 5_000; inGroup().length && Date.now() < by; ) await sleep(50);
  assert.deepEqual(inGroup(), [], "and the demo, its hub, and all else it started");
});
