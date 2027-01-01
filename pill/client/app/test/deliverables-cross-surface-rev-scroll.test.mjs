// Deliverable/Thread cross-surface fix (`itm_01MA7K98TT2VV920JFQKC6BA7K`, `#30840` Iter 1F follow-up):
//   - `#31183`: a thread scrolled up, its file beside it Expanded (`⤢`) and Back: the thread lands where it was read,
//     the same turn at the top of the pane, never snapped to its end.
//   - Iter 1F N6: Version history's `Rev N ▾` beside the thread (the 420px Side Panel) and on a pinned Deliverable,
//     both pressable; the panel's revision carried into Expanded.
//   - Iter 1F Review 2 `R2-1`: a proposal opened from Version history (`?rev=3`) and accepted is the head: `?rev=` goes,
//     and an edit saved after it is Rev 4, editable, never `Rev 3 of 4` read-only.
//   - `m1`–`m3`: the prop's words, Back to latest's arrow in right to left, Find's skip list bounded by the file.
//
// The pure parts run with no page; the wiring is read from the source; then each flow is pressed in Chrome on the demo
// hub: Desktop 1440x900 and iPad 834x1194 (a finger) for the thread's scroll, Desktop and Phone 390x844 for the
// revision switchers. `DLV_SHOTS=<folder>` keeps a picture of each switcher open, in Dark and in Light.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { openApp } from "./browser.mjs";
import { seedShowcase } from "../demo/deliverables-showcase.mjs";
import { cmd, hubRead, registerKept, rows } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const [beside, find] = await loadMany(["thread/besideStore", "deliverables/findInFile"]);

// ------------------------------------------------------------------------------------------------- no page

describe("the thread's reading, kept for Back (#31183)", () => {
  test("kept once, taken once: a later open lands at the end", () => {
    const r = { key: "t:12", offset: -40, top: 5200, at: 1_000 };
    beside.keepReading("thr_a", r);
    assert.deepEqual(beside.takeReading("thr_a", 2_000), r);
    assert.equal(beside.takeReading("thr_a", 2_000), null, "taken as the thread mounts: never twice");
  });

  test("null drops it; one thread's reading is never another's", () => {
    beside.keepReading("thr_a", { key: "t:1", offset: 0, top: 10, at: 1 });
    beside.keepReading("thr_b", { key: "t:2", offset: 0, top: 20, at: 1 });
    beside.keepReading("thr_a", null);
    assert.equal(beside.takeReading("thr_a", 2), null);
    assert.equal(beside.takeReading("thr_b", 2)?.key, "t:2");
  });

  test("a reading older than READING_MS opens the thread at its end again", () => {
    beside.keepReading("thr_c", { key: "t:3", offset: 0, top: 30, at: 0 });
    assert.equal(beside.takeReading("thr_c", beside.READING_MS + 1), null);
    beside.keepReading("thr_c", { key: "t:3", offset: 0, top: 30, at: 0 });
    assert.equal(beside.takeReading("thr_c", beside.READING_MS)?.key, "t:3");
  });
});

describe("the file beside the thread at another revision (N6)", () => {
  test("setBesideRev sets and clears `rev`, the same file, its view kept", async () => {
    const target = { kind: "deliverable", id: "del_x", rev: null, compare: null };
    assert.equal(await beside.openBeside("thr_rev", { target }), true);
    beside.setBesideView("thr_rev", "expanded");
    beside.setBesideRev("thr_rev", "3");
    assert.deepEqual(beside.besideOf("thr_rev"), { target, view: "expanded", rev: "3" });
    beside.setBesideRev("thr_rev", null);
    assert.deepEqual(beside.besideOf("thr_rev"), { target, view: "expanded" }, "the head again: no `rev` left");
    beside.setBesideRev("thr_none", "2");
    assert.equal(beside.besideOf("thr_none"), null, "nothing beside: nothing made");
    beside.closeBeside("thr_rev");
  });
});

describe("Find in file's skip list is bounded by the file (m3)", () => {
  const NF = { SHOW_TEXT: 4, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 };
  const matches = (e, s) => {
    if (s.startsWith(".")) return e.cls === s.slice(1);
    const m = /^\[([\w-]+)(?:=([^\]]+))?\]$/.exec(s);
    return !!m && m[1] in e.attrs && (m[2] === undefined || e.attrs[m[1]] === m[2]);
  };
  const el = (cls, parent = null, attrs = {}) => ({
    cls,
    attrs,
    parentElement: parent,
    closest(sel) {
      for (let e = this; e; e = e.parentElement) if (sel.split(",").some((s) => matches(e, s))) return e;
      return null;
    },
    contains(o) {
      for (let e = o; e; e = e.parentElement) if (e === this) return true;
      return false;
    },
  });
  const pieces = (root, texts) => {
    const prev = globalThis.NodeFilter;
    globalThis.NodeFilter = NF;
    try {
      root.ownerDocument = {
        createTreeWalker: (_r, _w, filter) => {
          let i = -1;
          return { nextNode: () => { for (i++; i < texts.length; i++) if (filter.acceptNode(texts[i]) === 1) return texts[i]; return null; } };
        },
      };
      return find.textPieces(root).map((t) => t.nodeValue);
    } finally {
      globalThis.NodeFilter = prev;
    }
  };

  test("a file under a host hidden from the screen reader (the shared surface parked) still has its words", () => {
    const park = el("dlv-park", null, { "aria-hidden": "true" });
    const root = el("dlv-canvas", park);
    const page = el("dlv-office-page", root);
    const status = el("dlv-docs-status", root);
    assert.deepEqual(pieces(root, [{ nodeValue: "Growth was 21%.", parentElement: page }, { nodeValue: "77 words", parentElement: status }]), ["Growth was 21%."]);
  });

  test("chrome inside the file is still skipped", () => {
    const root = el("dlv-canvas");
    const hidden = el("x", root, { "aria-hidden": "true" });
    assert.deepEqual(pieces(root, [{ nodeValue: "hidden", parentElement: hidden }, { nodeValue: "shown", parentElement: root }]), ["shown"]);
  });
});

describe("the wiring, read from the source", () => {
  const thread = code(read("thread/Thread.tsx"));
  const pinned = code(read("views/PinnedDeliverableScreen.tsx"));
  const view = read("deliverables/DeliverableView.tsx");
  const surf = code(read("deliverables/DeliverableSurface.tsx"));
  const css = read("deliverables/deliverables.css");

  test("the Side Panel's surface picks a revision into the beside store; Expanded carries it", () => {
    assert.match(thread, /onPickRevision=\{\(r, opts\) => setBesideRev\(props\.id, opts\?\.latest \? null : String\(r\.seq\)\)\}/);
    assert.match(thread, /rev=\{b\(\)\.rev \?\? null\}/);
    assert.match(thread, /screen: \{ kind: "deliverable", id: t\.id, \.\.\.\(b\(\)\.rev \? \{ rev: b\(\)\.rev! \} : \{\}\)/);
  });

  test("a pinned Deliverable keeps its own revision, cleared when the pin opens another", () => {
    assert.match(pinned, /const \[rev, setRev\] = createSignal<string \| null>\(null/);
    // Keyed on a memo: a pin row made again by any sidebar change never resets the revision (Review 1 P2-1).
    // The same effect lets go of the loaded record too, so More's Open thread never offers the last file's thread (#37267).
    assert.match(pinned, /const deliverable = createMemo\(\(\) => v\(\)\.deliverable\);[\s\S]*?createEffect\(\s*deliverable,\s*\(\) => \{\s*setRev\(null\);\s*setRecord\(null\);\s*\},\s*\{ defer: true \},?\s*\);/);
    assert.doesNotMatch(pinned, /createEffect\(\s*\(\) => v\(\)\.deliverable/);
    assert.match(pinned, /rev=\{rev\(\)\}\s*onPickRevision=\{\(r, opts\) => setRev\(opts\?\.latest \? null : String\(r\.seq\)\)\}/);
  });

  test("R2-1: the surface's own Accept or Save that moved the head drops `?rev=` once a read asked after it is applied", () => {
    const c = code(view);
    // Settled where a read applies its head, never on whichever read happens to finish (Review 1 Minor 2).
    assert.match(c, /setRevisions\(mergeRevisions\([^)]*\)\);\s*if \(ownChange && turn > ownChange\.after\) settleOwnChange\(detail\.head \?\? null\);/);
    assert.match(c, /const settleOwnChange = \(h: DeliverableRevisionRecord \| null\) => \{\s*const c = ownChange;\s*ownChange = null;\s*if \(!c \|\| !alive \|\| untrack\(revWanted\) == null \|\| !h \|\| h\.id === c\.from\) return;\s*props\.onPickRevision\?\.\(h, \{ latest: true \}\);/);
    // Only a proposal resolved, or a save, can move the head: a note or a reply keeps the revision chosen.
    assert.match(c, /const from = name === DELIVERABLE_COMMANDS\.resolveProposal \? \(untrack\(head\)\?\.id \?\? null\) : undefined;\s*ownSending\+\+;\s*let out: unknown;\s*try \{\s*out = await sendDeliverableCommand\(name, args\);\s*\} finally \{[\s\S]*?\}\s*if \(from !== undefined\) ownChangeMade\(from\);/);
    // #48240: the surface hears the revision its own save made (`onCommitted`) before the read moves the head to it.
    assert.match(c, /const from = untrack\(head\)\?\.id \?\? null;\s*const out = await inner\.save\(bytes, info\);\s*info\.onCommitted\?\.\(out\);\s*ownChangeMade\(from\);/);
    assert.match(c, /lastAsked = turn;/);
  });

  test("R2-1: a workbook accepted in place (kept mounted) warms IronCalc and drops its `Read-only` word as it turns editable", () => {
    const sheet = code(read("deliverables/office/SpreadsheetEditor.tsx"));
    const office = code(read("deliverables/office/OfficeView.tsx"));
    // Drawn read-only as a proposal, the draw-time warm was skipped: the first edit after Accept waited on the module.
    assert.match(sheet, /createEffect\(\s*\(\) => !props\.compact && props\.api\.mayEdit\(\),\s*\(on, was\) => \{\s*if \(on && was === false\) bridge\.warm\(untrack\(props\.api\.view\)\);\s*\},?\s*\);/);
    assert.match(office, /createEffect\(\s*\(\) => \(phase\(\) === "ready" \? mayEdit\(\) : null\),\s*\(may, was\) => \{[\s\S]*?if \(s\.dirty \|\| s\.isHeld \|\| inConflict \|\| saveFailed \|\| flow\.saving\) return;\s*report\(may \? "saved" : "readonly", \{ reset: true \}\);/);
  });

  test("m1: the prop says Version history and `opts.latest`", () => {
    assert.doesNotMatch(view, /Choosing a revision in More/);
    assert.match(view, /A revision chosen in the bar's Version history \(`Rev N ▾`\)[\s\S]{0,200}`opts\.latest`/);
  });

  test("m2: Back to latest's arrow turns round in right to left", () => {
    assert.match(surf, /<MenuItem class="mi dlv-rev-row dlv-rev-back" value="latest">\s*<Ic i="i-back" \/>/);
    assert.match(css, /\.dlv-rev-back>\.ic:is\(\[dir=rtl\],\[dir=rtl\] \*\)\{transform:scaleX\(-1\)\}/);
  });

  test("#31183: the reading is kept as the thread goes for Expanded, and put back as it mounts", () => {
    assert.match(thread, /keepForBack\(props\.id, readingNow\(\), [^\n]*\);\s*if \(t\.kind === "deliverable"\) go\(/);
    // The end let go of before the first frame, and the follow mounted without its forced end (Review 1 P1-1).
    assert.match(thread, /const back = takeReading\(props\.id\);\s*if \(back\) \{\s*follow\.stuck = false;\s*follow\.upAt = performance\.now\(\);\s*if \(!away\(\)\) setAway\(true\);\s*follow\.watchEnd\(\);\s*\}\s*unfollow = follow\.mount\(\{ end: !back \}\);\s*if \(back\) queueMicrotask\(\(\) => void toReading\(back\)\);\s*return \(\) => unfollow\?\.\(\);/);
    const follow = read("thread/follow.ts");
    assert.match(follow, /const mount = \(opts: \{ end\?: boolean \} = \{\}\) => \{\s*(?:\/\/[^\n]*\s*)?paneShown = true;\s*if \(opts\.end !== false\) toEnd\(true\);/);
    // Files (its own reader) keeps the reading only once its close steps said go on.
    assert.match(thread, /if \(!\(await mayLeaveBeside\(props\.id\)\)\) return;\s*keepForBack\(props\.id, readingNow\(\),/);
    // At its end, nothing is kept: Back opens it at its end, as before.
    assert.match(thread, /const readingNow = \(\): Reading \| null => \{\s*const el = scroller;\s*if \(!el \|\| follow\.stuck/);
    // The scroll the restore writes is the list's, never the reader's: each write in `toReading` is told to the follow at
    // once, and so are the walk's (the list's own, by `onAdjust`) and the hold's.
    const restore = thread.slice(thread.indexOf("const toReading = async"), thread.indexOf("const piecesHold = "));
    assert.equal(restore.match(/\.scrollTop = /g)?.length, 2, "the turn gone, and the turn there");
    assert.equal(restore.match(/(\w+)\.scrollTop = r\.top;\s*follow\.noteTop\(\1\.scrollTop\);/g)?.length, 2);
    assert.match(restore, /await walkTo\(i, r\.key, live, \(\) => r\.offset\)[\s\S]*holdAt\(at, \(\) => r\.offset\)/);
    const walk = thread.slice(thread.indexOf("const walkTo = "), thread.indexOf("const readingNow = "));
    assert.doesNotMatch(walk, /\.scrollTop = /);
    assert.match(walk, /list\.bring\(/);
    assert.match(thread, /onAdjust: follow\.noteTop,/);
    const hold = thread.slice(thread.indexOf("const holdAt = "), thread.indexOf("const walkTo = "));
    assert.equal(hold.match(/\.scrollTop = /g)?.length, 1);
    assert.match(hold, /scroller\.scrollTop = was \+ off;[\s\S]*?break;\s*follow\.noteTop\(scroller\.scrollTop\);/);
  });

  test("#31183: the reading is for Back alone; leaving Expanded any other way drops it (Review 1 Minor 1)", () => {
    const fn = thread.slice(thread.indexOf("function keepForBack("), thread.indexOf("const READING_SETTLE_MS"));
    assert.match(fn, /const off = onLeave\(\(next\) => \{\s*if \(onFile\(next\.screen\)\) return;\s*if \(!\(next\.screen\.kind === "thread" && next\.screen\.id === thread\)\) keepReading\(thread, null\);\s*off\(\);\s*\}\);/);
  });
});

// ------------------------------------------------------------------------------------------------- in Chrome

const SURFACE = "section.dlv:not([data-placement=inline])";
const PANEL = ".th > .dlp section.dlv";
const MENU = `[role=menu][aria-label="Version history"]`;
const MSGS = `document.querySelector('.th .msgs')`;
/** The deck stepped aside and its fade done; or not stepped aside at all (a menu clear of it). */
const STEPPED_ASIDE = `(() => { const st = document.querySelector(".u-toast-stack"); return !!st && st.dataset.yield === "1" && getComputedStyle(st).visibility === "hidden"; })()`;
const SETTLED_DECK = `(() => { const st = document.querySelector(".u-toast-stack"); return !st || st.dataset.yield !== "1" || getComputedStyle(st).visibility === "hidden"; })()`;
/** The deck given back and all of it seen: its wait and its fade done, whatever the page's frames took. */
const DECK_BACK = `(() => { const st = document.querySelector(".u-toast-stack"); const cs = st && getComputedStyle(st); return !!st && !st.dataset.yield && cs.visibility === "visible" && Number(cs.opacity) === 1; })()`;
const UPDATE_CARD = `document.querySelector('.u-toast-card[data-update=ready]')`;
/** Whether an update toast is up by itself, and why (the hub's version, a lost chunk, the one put up by hand). */
const UPDATE_STATE = `(() => { const c = document.querySelector('.u-toast-card[data-update]'); return c ? { update: c.dataset.update, text: c.innerText.replace(/\\s+/g, " ").trim().slice(0, 80) } : null; })()`;
/** An update toast up and drawn, never one leaving. */
const UPDATE_UP = `!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready]')`;
/** No update toast on the page at all, its exit done. */
const UPDATE_GONE = `!document.querySelector('.u-toast-card[data-update]')`;
/**
 * The deck against an open menu, as a person meets both: whether a card drawn meets the menu's box (the item, as
 * kit/Toast.tsx measures), whether the deck stepped aside, and whether each of the menu's rows is the one pressed.
 */
const CLEAR_OF = (menuSel, rowSel) => `(() => {
  const st = document.querySelector(".u-toast-stack");
  const menu = document.querySelector(${JSON.stringify(menuSel)});
  if (!st || !menu) return null;
  const m = menu.getBoundingClientRect();
  const cards = [...st.querySelectorAll(".u-toast-item:not([data-leaving]):not([data-tucked])")].map((c) => c.getBoundingClientRect());
  const met = cards.some((c) => c.width > 0 && c.height > 0 && c.left < m.right && m.left < c.right && c.top < m.bottom && m.top < c.bottom);
  const rows = [...document.querySelectorAll(${JSON.stringify(rowSel)})];
  const top = rows.filter((r) => { const b = r.getBoundingClientRect(); const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return !!at && r.contains(at); }).length;
  return { met, cards: cards.length, yield: st.dataset.yield ?? null, visibility: getComputedStyle(st).visibility, inert: st.inert, rows: rows.length, top, menu: [Math.round(m.left), Math.round(m.top), Math.round(m.right), Math.round(m.bottom)] };
})()`;
const CXM = ".cxm[role=menu]";
/**
 * Opens the context menu of a message or a file card in the thread at a point over the update toast's card (40px left
 * of it, by its top), as the menu's button pressed there would: the menu opens at the pointer, over the card.
 */
async function openCtxOverUpdate(app) {
  const on = await app.run(`(() => {
    const card = ${UPDATE_CARD}?.getBoundingClientRect();
    if (!card) return null;
    const all = [...document.querySelectorAll('.th .msgs .dlc[data-deliverable], .th .msgs article.ag[data-k], .th .msgs article.me[data-k]')];
    const el = [...all].reverse().find((x) => { const b = x.getBoundingClientRect(); return b.height > 0 && b.bottom > 0 && b.top < innerHeight; }) ?? all[0];
    if (!el) return null;
    el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: Math.round(card.left - 40), clientY: Math.round(card.top + 6) }));
    return el.tagName + "." + String(el.className).slice(0, 40);
  })()`);
  if (on) await app.until(`!!document.querySelector(${J(CXM)})`, 5_000);
  return on;
}
/**
 * Waits for the deck to settle against the menu, then says how it stands: settled is four reads in a row alike, the
 * deck stepped aside and its fade done where a card meets the menu, else left be. One read is not enough: a menu not
 * placed yet meets nothing, and a loaded runner may still be fading. One that never settles is said as it was last.
 */
async function clearOf(app, menuSel, rowSel) {
  const q = CLEAR_OF(menuSel, rowSel);
  const settled = (i) => !!i && (i.met ? i.yield === "1" && i.visibility === "hidden" : i.yield === null);
  const seen = [];
  let last = null;
  for (let calm = 0, end = Date.now() + 8_000; calm < 3 && Date.now() < end; await sleep(120)) {
    const now = await app.run(q);
    calm = settled(now) && J(now) === J(last) ? calm + 1 : 0;
    if (J(now) !== J(last)) seen.push(now && { met: now.met, yield: now.yield, visibility: now.visibility, top: `${now.top}/${now.rows}` });
    last = now;
  }
  if (seen.length > 1) console.log(`  settled over: ${J(seen)}`);
  return last;
}
/** Every row of the menu is pressed, never a card: the deck stepped aside where it meets the menu, else left be. */
function assertClear(info, tag) {
  assert.ok(info, `${tag}: the menu and the deck are on the page`);
  assert.ok(info.rows >= 2 && info.top === info.rows, `${tag}: every row is the one pressed: ${J(info)}`);
  if (info.met) assert.ok(info.yield === "1" && info.visibility === "hidden" && info.inert === true, `${tag}: the deck stepped aside, unseen and out of Tab's reach: ${J(info)}`);
  else assert.equal(info.yield, null, `${tag}: a menu clear of the deck leaves it be: ${J(info)}`);
}
const SHOTS = process.env.DLV_SHOTS ? resolve(process.env.DLV_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

/** A real press of the mouse (or, `touch`, a finger) at the middle of what `sel` finds. */
async function press(app, sel, { touch = false } = {}) {
  const at = await app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: "nearest" }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  assert.ok(at, `${sel} is on the page`);
  if (touch) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    return;
  }
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
}
const chipOf = (app, scope) => app.run(`document.querySelector(${J(`${scope} .dlv-bar .dlv-rev-word`)})?.textContent ?? document.querySelector(${J(`${scope} .dlv-bar .dlv-rev`)})?.textContent ?? null`);
/** Opens Version history in `scope` and presses the row that reads `seq` ("Rev 1"), or Back to latest. */
async function pickRev(app, scope, seq, opts = {}) {
  await press(app, `${scope} .dlv-bar .dlv-rev-btn`, opts);
  await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
  const i = await app.run(`[...document.querySelectorAll(${J(`${MENU} .dlv-rev-row`)})].findIndex((x) => (x.querySelector(".dlv-rev-seq")?.textContent ?? "") === ${J(seq)})`);
  assert.ok(i >= 0, `${seq} is in Version history`);
  await app.run(`(document.querySelectorAll(${J(`${MENU} .dlv-rev-row`)})[${i}].setAttribute("data-t", "row"), true)`);
  await press(app, `${MENU} [data-t=row]`, opts);
}
async function shot(app, name) {
  if (!SHOTS) return;
  // Small enough to carry back in the job's own output (no artifact pull): the whole screen, at half its CSS size
  // on a desktop or tablet, whole on a phone.
  const v = await app.run(`({ w: innerWidth, h: innerHeight })`);
  const scale = v.w <= 600 ? 1 : 0.5;
  const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 50, clip: { x: 0, y: 0, width: v.w, height: v.h, scale } });
  writeFileSync(join(SHOTS, `${name}.webp`), Buffer.from(g.data, "base64"));
  console.log(`SHOT ${name}.webp`);
}
async function device(app, { width, height, mobile = false, touch = false }) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile });
  await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await sleep(300);
}
async function theme(app, mode) {
  await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
  await sleep(300);
}
const go = (app, project, screen) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
async function closeMenus(app) {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.until(`!document.querySelector('[role=menu]')`, 5_000).catch(() => {});
}

test("Version history beside the thread, on a pinned Deliverable, and a proposal accepted then saved on (N6, R2-1)", { timeout: 600_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    await sleep(600);
    const x = w.files.xlsx;
    const proposal = hubRead(app.hub, "deliverables.get", { deliverable: x.deliverable }).proposed?.[0];
    assert.ok(proposal?.seq, "the showcase's workbook has a proposal");

    // ── R2-1: Rev 3 (Proposed) opened from Version history, accepted: the head, at the file's own address ──────────
    await go(app, w.project, { kind: "deliverable", id: x.deliverable });
    await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-grid td`)}) && !!document.querySelector(${J(`${SURFACE} .dlv-rev-btn`)})`, 45_000);
    await sleep(400);
    await pickRev(app, SURFACE, `Rev ${proposal.seq}`);
    await app.until(`location.hash.includes("rev=${proposal.seq}") && /^Proposed rev/.test(document.querySelector(${J(`${SURFACE} .dlv-rev-word`)})?.textContent ?? "")`, 15_000);
    const ACCEPT = `${SURFACE} .dlv-banner-stack button.dlv-btn.is-primary`;
    await app.until(`document.querySelector(${J(ACCEPT)})?.textContent.trim() === "Accept"`, 15_000);
    await press(app, ACCEPT);
    await app.until(`!/[?&]rev=/.test(location.hash) && document.querySelector(${J(`${SURFACE} .dlv-rev-word`)})?.textContent === "Rev ${proposal.seq}"`, 20_000);
    console.log(`accepted: ${await app.run("location.hash")}`);
    // The same revision, now the head, kept mounted: its bar says it may be edited, never the proposal's `Read-only`.
    await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-save`)}) && !document.querySelector(${J(`${SURFACE} .dlv-save.is-readonly`)})`, 10_000);

    // An edit saved after it (it saves itself, `AUTOSAVE_MS` after the edit, #48240): Rev 4, still editable, no `?rev=`.
    const INPUT = `${SURFACE} .dlv-formula input[aria-label="Cell contents"]`;
    await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-grid td[data-cell="1:1"]`)})`, 20_000);
    await press(app, `${SURFACE} .dlv-grid td[data-cell="1:1"]`);
    await press(app, INPUT);
    await app.run(`(() => { const i = document.querySelector(${J(INPUT)}); i.select(); return true; })()`);
    await app.send("Input.insertText", { text: "31415" });
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    const next = proposal.seq + 1;
    await app.until(`document.querySelector(${J(`${SURFACE} .dlv-rev-word`)})?.textContent === "Rev ${next}"`, 30_000);
    // Editable: a cell picked again takes its contents in the formula bar (read-only, the bar stays shut).
    await sleep(500);
    await press(app, `${SURFACE} .dlv-grid td[data-cell="2:1"]`);
    await sleep(400);
    const after = await app.run(`({ hash: location.hash, chip: document.querySelector(${J(`${SURFACE} .dlv-rev-word`)})?.textContent, input: !!document.querySelector(${J(INPUT)}) && !document.querySelector(${J(INPUT)}).disabled && !document.querySelector(${J(INPUT)}).readOnly })`);
    console.log(`saved on: ${J(after)}`);
    assert.doesNotMatch(after.hash, /[?&]rev=/, "no `?rev=` after the save");
    assert.equal(after.chip, `Rev ${next}`, "the save is the head, never `Rev 3 of 4`");
    assert.equal(after.input, true, "still editable");

    // ── N6: the Side Panel beside the thread: `Rev N ▾` pressable, its revision carried into Expanded ─────────────
    await press(app, `${SURFACE} .dlv-bar .dlv-beside`);
    await app.until(`location.hash.includes(${J(w.thread)}) && !!document.querySelector(${J(`${PANEL} .dlv-bar .dlv-rev-btn`)})`, 30_000);
    const width = await app.run(`Math.round(document.querySelector(".th > .dlp").getBoundingClientRect().width)`);
    console.log(`side panel: ${width}px`);
    // "Update ready", a toast that stays, up as the Side Panel's Version history opens under it: the deck steps aside
    // for the menu, its rows seen and pressed, and comes back as the menu closes (`itm_01MAF5TQCR77VAT3DW80KQHBQ6`).
    // Put up by hand, so the overlap is pressed every run rather than whenever the demo happens to offer an update.
    console.log(`update toast before: ${J(await app.run(UPDATE_STATE))}`);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(`!!${UPDATE_CARD}`, 10_000);
    await sleep(400);
    await app.run(`(window.__toggles = [], document.addEventListener("toggle", (e) => window.__toggles.push({ el: e.target.tagName + "." + String(e.target.className).slice(0, 48), role: e.target.getAttribute?.("role") ?? null, menu: !!e.target.querySelector?.("[role=menu],[role=listbox]"), state: e.newState }), true), true)`);
    await app.run(`(() => { window.__flips = 0; const st = document.querySelector(".u-toast-stack"); new MutationObserver(() => window.__flips++).observe(st, { attributes: true, attributeFilter: ["data-yield"] }); return true; })()`);
    await press(app, `${PANEL} .dlv-bar .dlv-rev-btn`);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    await app.until(`document.querySelector(".u-toast-stack")?.dataset.yield === "1"`, 3_000).catch(async (e) => {
      const why = await app.run(`(() => {
        const box = (el) => { if (!el) return null; const b = el.getBoundingClientRect(); return [Math.round(b.left), Math.round(b.top), Math.round(b.right), Math.round(b.bottom)]; };
        const menu = document.querySelector(${J(MENU)});
        return { toggles: window.__toggles, card: box(${UPDATE_CARD}), item: box(${UPDATE_CARD}?.closest(".u-toast-item")), menu: box(menu), menuPopover: menu?.closest("[popover]")?.className ?? null, menuOpen: !!menu?.closest(":popover-open"), stack: { ...document.querySelector(".u-toast-stack")?.dataset } };
      })()`);
      console.log(`YIELD_DIAGNOSTIC ${J(why)}`);
      throw e;
    });
    // Its fade (`--u-fast`) ends hidden: waited for, never sampled after a fixed sleep (a loaded runner lags it).
    await app.until(STEPPED_ASIDE, 3_000);
    await sleep(400);
    const over = await app.run(`(() => {
      const card = ${UPDATE_CARD}.getBoundingClientRect();
      const menu = document.querySelector(${J(MENU)}).getBoundingClientRect();
      const rows = [...document.querySelectorAll(${J(`${MENU} .dlv-rev-row`)})].map((r) => { const b = r.getBoundingClientRect(); const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return { row: r.textContent.trim().slice(0, 24), top: !!at && r.contains(at) }; });
      const st = getComputedStyle(document.querySelector(".u-toast-stack"));
      return { met: card.left < menu.right && menu.left < card.right && card.top < menu.bottom && menu.top < card.bottom, rows, visibility: st.visibility, inert: document.querySelector(".u-toast-stack").inert, flips: window.__flips };
    })()`);
    console.log(`update toast over Version history: ${J(over)}`);
    assert.equal(over.met, true, "the menu opens where the deck stands: the overlap is real");
    assert.ok(over.rows.length >= 2 && over.rows.every((r) => r.top), `every row is on top where it is pressed: ${J(over.rows)}`);
    assert.equal(over.visibility, "hidden", "the deck is out of sight while the menu is open");
    assert.equal(over.inert, true, "and out of Tab's reach");
    assert.equal(over.flips, 1, "stepped aside once and stayed so: no flicker while the menu is placed");
    // Given back after its wait and its fade, which run on the page's own clock: read there, at each of its frames, never
    // sampled from here after a fixed sleep. The workbook under it can hold a frame for a second or two, the clock stopped
    // with it and then moved on at once, so how long the deck was unseen is counted on that clock and never on the wall's.
    await app.run(`(() => {
      const st = document.querySelector(".u-toast-stack");
      const r = (window.__given = { reads: [], done: false });
      new MutationObserver((_, o) => {
        o.disconnect();
        const from = performance.now();
        const clock = document.timeline.currentTime;
        const read = () => {
          const cs = getComputedStyle(st);
          r.reads.push([Math.round(performance.now() - from), cs.visibility === "visible" ? Number(Number(cs.opacity).toFixed(2)) : 0, Math.round(document.timeline.currentTime - clock)]);
          if (performance.now() - from < 1500) requestAnimationFrame(read);
          else r.done = true;
        };
        read();
      }).observe(st, { attributes: true, attributeFilter: ["data-yield"] });
      return true;
    })()`);
    await closeMenus(app);
    await app.until(`window.__given.done === true && !!${UPDATE_CARD}`, 10_000);
    const given = await app.run(`({ reads: window.__given.reads, flips: window.__flips, visibility: getComputedStyle(document.querySelector(".u-toast-stack")).visibility })`);
    console.log(`update toast given back ([ms, seen, ms on the page's clock]): ${J({ ...given, reads: given.reads.slice(0, 40) })}`);
    assert.equal(given.visibility, "visible", "back as the menu closes");
    assert.equal(given.flips, 2, "given back once, never stepped aside again");
    const seen = given.reads.map((r) => r[1]);
    assert.ok(seen.every((v, i) => i === 0 || v >= seen[i - 1]), `it only comes back, never dips on the way: ${J(seen)}`);
    const early = given.reads.filter(([, v, clock]) => v > 0 && clock < 100);
    assert.deepEqual(early, [], `never seen before its wait is over: ${J(given.reads.slice(0, 12))}`);

    // P2-2: the other way round. Version history open first, "Update ready" raised second: the deck eases down below the
    // bar onto the menu (its `top` and each card's move) and steps aside as it reaches it, never measured only where it
    // stood as it started.
    await app.run(`(__pill.showUpdate(null), true)`);
    await app.until(UPDATE_GONE, 5_000);
    await sleep(300);
    await press(app, `${PANEL} .dlv-bar .dlv-rev-btn`);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    await sleep(400);
    await app.run(`(window.__flips = 0, true)`);
    await app.run(`(__pill.showUpdate("9.9.9"), true)`);
    await app.until(UPDATE_UP, 10_000);
    await app.until(STEPPED_ASIDE, 3_000);
    await sleep(400);
    const reverse = await clearOf(app, MENU, `${MENU} .dlv-rev-row`);
    const reverseFlips = await app.run(`window.__flips`);
    console.log(`update toast raised over Version history already open: ${J({ ...reverse, flips: reverseFlips })}`);
    assert.equal(reverse.met, true, "the deck lands where the menu is: the overlap is real");
    assertClear(reverse, "reverse order");
    assert.equal(reverseFlips, 1, "stepped aside once and stayed so");
    await closeMenus(app);
    await app.until(`${DECK_BACK} && ${UPDATE_UP}`, 3_000);

    // P2-1: the context menu, drawn with no popover (no `toggle` says it opened), opened where the card stands: a message
    // or a file card in the thread pressed with the menu's button, its menu opening at the pointer over the card.
    await sleep(300);
    const cxOn = await openCtxOverUpdate(app);
    assert.ok(cxOn, "a message or a file card in the thread");
    const cx = await clearOf(app, CXM, `${CXM} .cxm-i`);
    console.log(`context menu over the update toast (${cxOn}): ${J(cx)}`);
    assert.equal(cx.met, true, "the context menu opens over the card: the overlap is real");
    assertClear(cx, "context menu");
    await closeMenus(app);
    await app.until(`!document.querySelector(${J(CXM)})`, 5_000);
    await app.until(`${DECK_BACK} && ${UPDATE_UP}`, 3_000);
    // The press that timed out under the card (Track 3B-B QA): Rev 1 picked with "Update ready" up.
    await pickRev(app, PANEL, "Rev 1");
    await app.until(`/^Rev 1 of /.test(document.querySelector(${J(`${PANEL} .dlv-rev-word`)})?.textContent ?? "")`, 15_000);
    await app.run(`(__pill.showUpdate(null), true)`);
    await press(app, `${PANEL} .dlv-bar .dlv-expand`);
    await app.until(`/[?&]rev=1\\b/.test(location.hash) && /^Rev 1 of /.test(document.querySelector(${J(`${SURFACE} .dlv-rev-word`)})?.textContent ?? "")`, 20_000);
    // Beside the thread again: the panel still at Rev 1; Back to latest there drops it.
    await press(app, `${SURFACE} .dlv-bar .dlv-beside`);
    await app.until(`location.hash.includes(${J(w.thread)}) && /^Rev 1 of /.test(document.querySelector(${J(`${PANEL} .dlv-rev-word`)})?.textContent ?? "")`, 20_000);
    await pickRev(app, PANEL, "Back to latest");
    await app.until(`document.querySelector(${J(`${PANEL} .dlv-rev-word`)})?.textContent === "Rev ${next}"`, 15_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(`({ at: location.hash, said: document.querySelector(${J(`${PANEL} .dlv-rev-word`)})?.textContent ?? null, menu: !!document.querySelector(${J(MENU)}), bars: document.querySelectorAll("section.dlv > .dlv-bar").length })`))}`));

    // ── N6: a pinned Deliverable: its own `Rev N ▾`, on a desktop and on a phone ───────────────────────────────────
    cmd(app.hub, "sidebar_page.upsert", { deliverable: x.deliverable, ...(w.project ? { project: w.project } : {}) });
    let slug = null;
    for (let i = 0; i < 40 && !slug; i++) {
      slug = rows(app.hub, "sidebar_page").find((r) => r.deliverable === x.deliverable)?.slug ?? null;
      if (!slug) await sleep(250);
    }
    assert.ok(slug, "the pin was made");
    const PIN = ".vw-pin section.dlv";
    const openPin = async () => {
      await go(app, w.project, { kind: "needs" });
      await sleep(300);
      await go(app, w.project, { kind: "view", slug });
      await app.until(`!!document.querySelector(${J(`${PIN} .dlv-bar .dlv-rev-btn`)})`, 30_000);
      await sleep(400);
    };
    await openPin();
    await pickRev(app, PIN, "Rev 1");
    await app.until(`/^Rev 1 of /.test(document.querySelector(${J(`${PIN} .dlv-rev-word`)})?.textContent ?? "")`, 15_000);
    await pickRev(app, PIN, "Back to latest");
    await app.until(`document.querySelector(${J(`${PIN} .dlv-rev-word`)})?.textContent === "Rev ${next}"`, 15_000);

    for (const mode of SHOTS ? ["dark", "light"] : []) {
      await device(app, { width: 1440, height: 900 });
      await theme(app, mode);
      await app.run(`(__pill.showUpdate("9.9.9"), true)`);
      await go(app, w.project, { kind: "thread", id: w.thread });
      await app.until(`!!document.querySelector(${J(`${PANEL} .dlv-bar .dlv-rev-btn`)})`, 30_000).catch(async () => {
        await go(app, w.project, { kind: "deliverable", id: x.deliverable });
        await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-bar .dlv-beside`)})`, 30_000);
        await press(app, `${SURFACE} .dlv-bar .dlv-beside`);
        await app.until(`!!document.querySelector(${J(`${PANEL} .dlv-bar .dlv-rev-btn`)})`, 30_000);
      });
      await sleep(600);
      await press(app, `${PANEL} .dlv-bar .dlv-rev-btn`);
      await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
      await app.until(SETTLED_DECK, 3_000);
      assertClear(await clearOf(app, MENU, `${MENU} .dlv-rev-row`), `side panel desktop ${mode}`);
      await sleep(150);
      await shot(app, `side-panel-rev-open-desktop-${mode}`);
      await closeMenus(app);
      await app.until(`${DECK_BACK} && !!${UPDATE_CARD}`, 3_000);
      await sleep(300);
      await shot(app, `side-panel-update-back-desktop-${mode}`);
      if (await openCtxOverUpdate(app)) {
        assertClear(await clearOf(app, CXM, `${CXM} .cxm-i`), `context menu desktop ${mode}`);
        await shot(app, `side-panel-ctxmenu-desktop-${mode}`);
        await closeMenus(app);
        await app.until(DECK_BACK, 3_000);
      }
      await openPin();
      await press(app, `${PIN} .dlv-bar .dlv-rev-btn`);
      await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
      await app.until(SETTLED_DECK, 3_000);
      await sleep(300);
      await shot(app, `pinned-rev-open-desktop-${mode}`);
      await closeMenus(app);
    }

    // An iPad under a finger: the pinned Deliverable's switcher, open under "Update ready". Its rows are pressed, never
    // the card, on every run (M4): pictured in Dark and Light under DLV_SHOTS.
    for (const mode of SHOTS ? ["dark", "light"] : ["dark"]) {
      await device(app, { width: 834, height: 1194, mobile: true, touch: true });
      await theme(app, mode);
      await app.run(`(__pill.showUpdate("9.9.9"), true)`);
      await openPin();
      await app.until(UPDATE_UP, 10_000);
      await press(app, `${PIN} .dlv-bar .dlv-rev-btn`, { touch: true });
      await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
      await app.until(SETTLED_DECK, 3_000);
      const ipad = await clearOf(app, MENU, `${MENU} .dlv-rev-row`);
      console.log(`ipad ${mode}: ${J(ipad)}`);
      assert.equal(ipad?.met, true, `iPad ${mode}: the menu opens where the deck stands: ${J(ipad)}`);
      assertClear(ipad, `iPad ${mode}`);
      await sleep(150);
      await shot(app, `pinned-rev-open-ipad-${mode}`);
      await closeMenus(app);
      await app.until(`${DECK_BACK} && ${UPDATE_UP}`, 3_000);
      await sleep(300);
      await shot(app, `pinned-update-back-ipad-${mode}`);
    }
    await app.run(`(__pill.showUpdate(null), true)`);
    await app.until(UPDATE_GONE, 5_000);

    // A phone under a finger: the pinned Deliverable's switcher is pressed with a finger, and opens Rev 1.
    await device(app, { width: 390, height: 844, mobile: true, touch: true });
    await openPin();
    await pickRev(app, PIN, "Rev 1", { touch: true });
    await app.until(`/^Rev 1 of /.test(document.querySelector(${J(`${PIN} .dlv-rev-word`)})?.textContent ?? "")`, 15_000);
    for (const mode of SHOTS ? ["dark", "light"] : ["dark"]) {
      await theme(app, mode);
      await app.run(`(__pill.showUpdate("9.9.9"), true)`);
      await openPin();
      await app.until(UPDATE_UP, 10_000);
      await press(app, `${PIN} .dlv-bar .dlv-rev-btn`, { touch: true });
      await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
      await app.until(SETTLED_DECK, 3_000);
      const phone = await clearOf(app, MENU, `${MENU} .dlv-rev-row`);
      console.log(`phone ${mode}: ${J(phone)}`);
      assert.equal(phone?.met, true, `phone ${mode}: the menu opens where the deck stands: ${J(phone)}`);
      assertClear(phone, `phone ${mode}`);
      await sleep(150);
      await shot(app, `pinned-rev-open-phone-${mode}`);
      await closeMenus(app);
      await app.until(`${DECK_BACK} && ${UPDATE_UP}`, 3_000);
      await sleep(300);
      await shot(app, `pinned-update-back-phone-${mode}`);
    }
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});

/** The turn at the top of the thread's pane, and where it is against the pane's top. */
const READING = `(() => {
  const el = ${MSGS};
  if (!el) return null;
  const box = el.getBoundingClientRect();
  for (const n of el.querySelectorAll("[data-k]:not([aria-hidden])")) {
    const r = n.getBoundingClientRect();
    if (r.bottom > box.top + 1) return { key: n.dataset.k, offset: Math.round(r.top - box.top), top: Math.round(el.scrollTop), gap: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight) };
  }
  return null;
})()`;
/**
 * Until the thread's pane is at rest: its height, its pane's and its scroll the same for `quiet` ms of frames in a row,
 * the pane read afresh each frame (one drawn again in its place starts the count over; one gone fails). At most `most`
 * ms, kept by a timer of its own as well as the frames, so a page whose frames stop fails here, by name, rather than at
 * the test's own timeout; a pane still moving then fails here too, rather than in the reading after it.
 */
async function untilAtRest(app, { quiet = 600, most = 45_000 } = {}) {
  const rest = await app.run(`new Promise((done) => {
    const start = performance.now();
    let was = "", since = start, pane = null, frame = 0, over = false;
    const end = (r) => {
      if (over) return;
      over = true;
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      done({ ...r, ms: Math.round(performance.now() - start) });
    };
    const timer = setTimeout(() => end({ ok: false, why: "no frame came to rest in time", at: was }), ${most});
    const look = () => {
      const el = ${MSGS};
      if (!el || !el.isConnected) return end({ ok: false, why: "no thread pane", at: was });
      const now = performance.now();
      const at = el.scrollHeight + "|" + el.clientHeight + "|" + Math.round(el.scrollTop);
      if (el !== pane || at !== was) (pane = el), (was = at), (since = now);
      if (now - since >= ${quiet}) return end({ ok: true, at });
      if (now - start > ${most}) return end({ ok: false, why: "still moving", at });
      frame = requestAnimationFrame(look);
    };
    frame = requestAnimationFrame(look);
  })`);
  assert.ok(rest.ok, `the thread comes to rest: ${J(rest)}`);
  return rest;
}

const offsetOf = (key) => `(() => { const el = ${MSGS}; const n = el?.querySelector(${J(`[data-k="${key}"]`)}); if (!n) return null; return { offset: Math.round(n.getBoundingClientRect().top - el.getBoundingClientRect().top), gap: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight) }; })()`;

for (const d of [
  { name: "desktop", width: 1440, height: 900 },
  { name: "ipad", width: 834, height: 1194, touch: true },
]) {
  test(`#31183: a thread scrolled up, its file Expanded and Back: the same turn at the top, never the end (${d.name})`, { timeout: 600_000 }, async (t) => {
    // Opened on a desktop: Show beside the thread is offered only with room for it (900px). The iPad's size comes once
    // the file is beside the thread (it lies over the pane's end there), as an iPad turned or split would.
    const app = await openApp({ long: 1, width: 1440, height: 900, listen: true, signal: t.signal });
    try {
      const id = app.world.long[0];
      for (let i = 0; ; i++) {
        const t = rows(app.hub, "thread").find((r) => r.id === id);
        if (t && Number(t.last_seq ?? 0) > 300 && !t.turn && t.state !== "running") break;
        if (i > 400) throw new Error("the long history was not told in time");
        await sleep(500);
      }
      const project = rows(app.hub, "thread").find((r) => r.id === id)?.project ?? null;
      const text = Array.from({ length: 40 }, (_, i) => `## Part ${i + 1}\n\nWhat was read, line ${i + 1}.`).join("\n\n");
      const deliverable = registerKept(app.hub, { project, thread: id, name: "Reading notes.md", mime: "text/markdown", bytes: Buffer.from(text, "utf8") });
      await sleep(600);

      // The file Expanded, then beside its thread.
      await go(app, project, { kind: "deliverable", id: deliverable });
      await app.until(`!!document.querySelector(${J(`${SURFACE} .dlv-bar .dlv-beside`)})`, 45_000);
      await press(app, `${SURFACE} .dlv-bar .dlv-beside`);
      await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector(${J(`${PANEL} .dlv-bar .dlv-expand`)}) && ${MSGS}?.querySelectorAll('[data-k]').length > 0`, 45_000);
      if (d.touch) await device(app, d);
      await app.until(`!!document.querySelector(${J(`${PANEL} .dlv-bar .dlv-expand`)})`, 15_000);
      // The thread laid out at its new size first: turned to an iPad's width, the long list measures every turn again
      // (its height swinging by tens of thousands of pixels for a second or two, far longer on a busy machine), and the
      // thread, held at its end, follows the end through it (follow.ts).
      // At rest for longer than a thread is held at its end once its turns are in (`OPEN_MS`, 1 s): the scroll below is one
      // no hand made, so made sooner it is put back at the end by design, and this would test how fast the box is.
      await untilAtRest(app, { quiet: 1_200 });

      // Scrolled up a few screens, and let come to rest. Beside the file on an iPad no finger reaches the thread (the file
      // lies over its pane): this is a scroll no hand made (the keys, Find, a screen reader), which the thread lets go of
      // its end for only once its pane is at rest. Made while the pane still resized, it reads as the end clamping and is
      // put back at the end (follow.ts `onScroll`): `was.gap` 0 on an iPad, and on a desktop under load.
      await app.run(`(() => { const el = ${MSGS}; el.scrollTop = Math.max(0, el.scrollHeight - el.clientHeight - el.clientHeight * 3.5); return true; })()`);
      await untilAtRest(app);
      const was = await app.run(READING);
      console.log(`${d.name} reading: ${J(was)}`);
      assert.ok(was && was.gap > 1_000, `scrolled away from the end: ${J(was)}`);

      // Expanded (its own address), then back beside the thread: by its button on a desktop, by the browser's Back on an iPad.
      await press(app, `${PANEL} .dlv-bar .dlv-expand`, { touch: !!d.touch });
      await app.until(`location.hash.includes("/deliverable/") && !document.querySelector('.th .msgs')`, 20_000);
      await sleep(800);
      if (d.touch) await app.run("(history.back(), true)");
      else await press(app, `${SURFACE} .dlv-bar .dlv-beside`);
      await app.until(`location.hash.includes(${J(id)}) && !!${MSGS} && ${MSGS}.querySelectorAll("[data-k]").length > 0`, 30_000);
      await app.until(`!!${MSGS}.querySelector(${J(`[data-k="${was.key}"]`)})`, 8_000).catch(() => {});
      // Past the moment the thread holds the turn read while the turns around it settle (READING_SETTLE_MS).
      await sleep(3_500);
      const now = await app.run(offsetOf(was.key));
      const seen = await app.run(`(() => { const el = ${MSGS}; const ks = [...el.querySelectorAll("[data-k]")].map((n) => n.dataset.k); return { top: Math.round(el.scrollTop), h: el.scrollHeight, gap: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight), first: ks[0], last: ks.at(-1), n: ks.length, at: ${READING} }; })()`);
      console.log(`${d.name} after Back: ${J(now)} ${J(seen)} errors: ${J(app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 300)).slice(-6))}`);
      assert.ok(now, "the turn read is drawn again");
      assert.ok(Math.abs(now.offset - was.offset) <= 6, `the turn read is where it was: ${J({ was, now })}`);
      assert.ok(now.gap > 1_000, `not snapped to the end: ${J(now)}`);
      assert.ok(await app.run(`!!document.querySelector(${J(PANEL)})`), "the file is still beside the thread");
    } finally {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
      await app.close();
    }
  });
}
