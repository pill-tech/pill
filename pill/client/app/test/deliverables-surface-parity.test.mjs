// Iter 1F (#30840): the Deliverable Surface's header as Docs, Sheets and Acrobat have it. Version history is one press
// away in the bar: `Rev N ▾` opens every revision (its number, its state word, who and when), the one in view checked,
// a way back to the latest from an older one and Compare at its foot. More keeps no second list of revisions. And Find
// in file never searches a document's own chrome drawn on its canvas (the Docs head and status line, 1C P1-3).
//
// The pure parts are run with no page (the switcher's rows and words, Find's skip list on a stand-in DOM); the wiring
// is read from the source; then the switcher is pressed in Chrome on the demo hub with the File Format Showcase
// seeded, on a desktop with a mouse and on a phone under a finger.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { openApp } from "./browser.mjs";
import { seedShowcase } from "../demo/deliverables-showcase.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const J = JSON.stringify;

const [surface, find] = await loadMany(["deliverables/surfaceModel", "deliverables/findInFile"]);

const AGENT = { kind: "thread", thread: "thr_agent" };
const rev = (over = {}) => ({ id: "rev_1", deliverable: "del_1", seq: 1, state: "committed", content_ref: { kind: "attachment", attachment: "att_1" }, sha256: "x", byte_size: 1, actor: AGENT, summary: "", created_at: 1_700_000_000_000, rev: 1, created_rev: 1, ...over });
const deliverable = (over = {}) => ({ id: "del_1", name: "Q4 budget.xlsx", media_type: "application/x", head_revision: "rev_2", ...over });

describe("the switcher's words and rows (no page)", () => {
  test("the chip is short; its whole words stay the title", () => {
    const d = deliverable();
    assert.equal(surface.revisionChip(null, d, 2), "");
    assert.equal(surface.revisionChip(rev({ id: "rev_2", seq: 2 }), d, 2), "Rev 2");
    assert.equal(surface.revisionChip(rev({ id: "rev_1", seq: 1 }), d, 2), "Rev 1 of 2");
    assert.equal(surface.revisionLabel(rev({ id: "rev_1", seq: 1 }), d, 2), "Viewing rev 1, latest is 2");
    assert.equal(surface.revisionChip(rev({ id: "rev_1", seq: 1 }), d), "Rev 1", "with no latest number, its own number alone");
    assert.equal(surface.revisionChip(rev({ id: "rev_3", seq: 3, state: "proposed" }), d, 2), "Proposed rev 3");
    assert.equal(surface.revisionChip(rev({ id: "rev_9", seq: 9 }), deliverable({ head_revision: undefined })), "Rev 9");
  });

  test("each revision's number and one state word, the one in view checked; a dead proposal listed, never opened", () => {
    const list = [
      rev({ id: "rev_5", seq: 5, state: "rejected" }),
      rev({ id: "rev_4", seq: 4, state: "superseded", superseded_by: "rev_3" }),
      rev({ id: "rev_3", seq: 3, state: "proposed" }),
      rev({ id: "rev_2", seq: 2 }),
      rev({ id: "rev_1", seq: 1 }),
    ];
    const rows = surface.revisionRows(list, "rev_1", "rev_2");
    assert.deepEqual(
      rows.map((r) => [r.label, r.badge, r.current, r.pickable]),
      [
        ["Rev 5", "Rejected", false, false],
        ["Rev 4", "Superseded", false, false],
        ["Rev 3", "Proposed", false, true],
        ["Rev 2", "Latest", false, true],
        ["Rev 1", "", true, true],
      ],
    );
    assert.deepEqual([rows[0].actor, rows[0].at], [AGENT, 1_700_000_000_000], "who and when ride along");
    // No head said: the newest committed revision is the latest.
    assert.equal(surface.revisionRows(list, "rev_2", undefined).find((r) => r.badge === "Latest")?.id, "rev_2");
    assert.deepEqual(surface.revisionRows([], undefined, undefined), []);
  });

  test("a menu only where there is somewhere else to go", () => {
    assert.equal(surface.revisionMenuOffered(2, true), true);
    assert.equal(surface.revisionMenuOffered(1, true), false, "one revision: the pill is words alone");
    assert.equal(surface.revisionMenuOffered(5, false), false, "no host that shows another: words alone");
  });
});

describe("Find in file skips a document's own chrome on its canvas (1C P1-3)", () => {
  test("the skip list names the Docs head and status line", () => {
    for (const s of [".dlv-docs-head", ".dlv-docs-status", ".dlv-office-outline", "[role=menubar]", "[role=toolbar]", "[data-find-skip]", ".dlv-marker", "[aria-hidden=true]", "iframe"]) assert.ok(find.FIND_SKIP.split(",").includes(s), `${s} in ${find.FIND_SKIP}`);
  });

  test("textPieces leaves out words under the head and the status line, and keeps the page's", () => {
    // A stand-in DOM: elements with classes and a parent, `closest` read against FIND_SKIP's class selectors, and a
    // tree walker that asks the filter of each text node in order, as the browser's does.
    // `.class`, `[attr]` and `[attr=value]` are all FIND_SKIP names; a tag name (`iframe`) matches no stand-in here.
    const matches = (e, s) => {
      if (s.startsWith(".")) return e.cls === s.slice(1);
      const m = /^\[([\w-]+)(?:=([^\]]+))?\]$/.exec(s);
      return !!m && m[1] in e.attrs && (m[2] === undefined || e.attrs[m[1]] === m[2]);
    };
    const el = (cls, parent = null, attrs = {}) => ({ cls, attrs, parentElement: parent, closest(sel) {
      for (let e = this; e; e = e.parentElement) if (sel.split(",").some((s) => matches(e, s))) return e;
      return null;
    }, contains(o) {
      // Find's skip list is bounded by the file (m3): only chrome inside `root` is skipped.
      for (let e = o; e; e = e.parentElement) if (e === this) return true;
      return false;
    } });
    const root = el("dlv-canvas");
    const head = el("dlv-docs-head", root);
    const menu = el("dlv-docs-menu", head);
    const status = el("dlv-docs-status", root);
    const page = el("dlv-office-page", root);
    const outline = el("dlv-office-outline", root);
    const bar = el("dlv-office-menus", root, { role: "menubar" });
    const tools = el("dlv-office-tools", root, { role: "toolbar" });
    const own = el("dlv-own-chrome", root, { "data-find-skip": "" });
    const texts = [
      { nodeValue: "Introduction Growth Risks", parentElement: outline },
      { nodeValue: "Format Tools Help", parentElement: bar },
      { nodeValue: "Normal text 11", parentElement: tools },
      { nodeValue: "Words in an adapter's own chrome", parentElement: own },
      { nodeValue: "File Edit View Insert Format", parentElement: menu },
      { nodeValue: "77 words · 404 characters", parentElement: status },
      { nodeValue: "Growth was 21% this quarter.", parentElement: page },
      { nodeValue: "   ", parentElement: page },
    ];
    const prev = globalThis.NodeFilter;
    globalThis.NodeFilter = { SHOW_TEXT: 4, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 };
    try {
      root.ownerDocument = {
        createTreeWalker: (_r, _what, filter) => {
          let i = -1;
          return { nextNode: () => { for (i++; i < texts.length; i++) if (filter.acceptNode(texts[i]) === 1) return texts[i]; return null; } };
        },
      };
      const got = find.textPieces(root).map((t) => t.nodeValue);
      assert.deepEqual(got, ["Growth was 21% this quarter."]);
      assert.deepEqual(find.findMatches(got, "words"), [], "the status line's count and an adapter's own chrome are never a match");
      assert.deepEqual(find.findMatches(got, "growth"), [{ piece: 0, start: 0, end: 6 }], "the page's own word, not the outline's");
    } finally {
      globalThis.NodeFilter = prev;
    }
  });
});

describe("the wiring, read from the source", () => {
  const surf = code(read("deliverables/DeliverableSurface.tsx"));
  const css = read("deliverables/deliverables.css");

  test("the bar's revision pill is a menu trigger with a chevron and a label, falling back to words alone", () => {
    assert.match(surf, /<MenuTrigger class="dlv-rev dlv-rev-btn" aria-label=\{`Version history, \$\{words\(\)\}`\} title=\{words\(\)\}>/);
    assert.match(surf, /<Ic i="i-down" \/>\s*<\/MenuTrigger>/);
    assert.match(surf, /fallback=\{<span class="dlv-rev" title=\{words\(\)\}>\{words\(\)\}<\/span>\}/);
    assert.match(surf, /<MenuContent class="pop upop dlv-menu dlv-rev-menu"[^>]*aria-label="Version history">/);
    assert.match(surf, /<MenuRadioGroup value=\{props\.revision\?\.id \?\? ""\} onValueChange=\{\(id: string\) => pickRevision\(id\)\}>/);
    assert.match(surf, /value="latest"[\s\S]{0,200}Back to latest/);
    assert.match(surf, /value="compare"[\s\S]{0,200}Compare revisions/);
    // Keyed by id: a read again every 15 s keeps each row's node, so the focused one keeps the focus (Review 1 P2-1).
    assert.match(surf, /<For each=\{revRows\(\)\} keyed=\{\(r\) => r\.id\}>/);
    assert.doesNotMatch(surf, /data-badge=\{r/);
    // The head, by Back to latest or its own row, is picked as the latest: the host drops `?rev=` (P2-2).
    assert.match(surf, /props\.onPickRevision\?\.\(r, r\.id === props\.deliverable\.head_revision \? \{ latest: true \} : undefined\)/);
    assert.match(code(read("deliverables/DeliverablePage.tsx")), /onPickRevision=\{\(r, opts\) => replacePlace\(\{ project: place\(\)\.project, screen: \{ \.\.\.here\(\), rev: opts\?\.latest \? undefined : String\(r\.seq\) \} \}\)\}/);
    assert.match(read("deliverables/DeliverableView.tsx"), /onPickRevision\?: \(r: DeliverableRevisionRecord, opts\?: \{ latest\?: boolean \}\) => void;/);
    // Compare keeps the pill as words (N5).
    assert.match(surf, /const revMenu = \(\) => props\.placement !== "compare" && revisionMenuOffered\(/);
  });

  test("More keeps no list of revisions: Version history is the one", () => {
    assert.doesNotMatch(surf, /value=\{`rev:\$\{/);
    assert.doesNotMatch(surf, /", shown"/);
    assert.doesNotMatch(surf, /value\.startsWith\("rev:"\)/);
  });

  test("the list is held inside the window; a finger's rows and trigger are 44px; no focus ring of its own", () => {
    assert.match(css, /\.dlv-rev-menu\{[^}]*max-height:min\(65vh,var\(--u-pop-room,calc\(var\(--app-h,100dvh\) - 16px\)\)\);overflow-y:auto/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.dlv-rev\.dlv-rev-btn\{min-height:44px/);
    assert.match(css, /@media \(pointer:coarse\)\{\.dlv-rev-menu \.mi\.dlv-rev-row\{min-height:44px\}\}/);
    assert.match(css, /\.dlv \.dlv-rev-btn:focus-visible\{outline:0;/);
    assert.match(css, /\.dlv-rev-menu \.mi\.dlv-rev-row:focus-visible\{outline:0\}/);
    assert.match(css, /\.dlv-save\{font-variant-numeric:tabular-nums\}/);
    assert.match(css, /\.dlv-row>:empty\{display:none\}/);
    // Logical padding (M3) and a state word that keeps its pill on a highlighted row (V1).
    assert.match(css, /\.dlv-rev\.dlv-rev-btn\{[^}]*padding-inline:10px 6px;border:0;border-radius:var\(--u-r-pill\);background-color:transparent/);
    assert.match(css, /\.dlv-rev-row\[data-highlighted\] \.dlv-rev-tag\{background:color-mix\(in srgb,var\(--u-text\) 15%,transparent\)/);
  });
});

// ------------------------------------------------------------------------------------------------- in Chrome

const SURFACE = "section.dlv:not([data-placement=inline])";
const BTN = `${SURFACE} .dlv-bar .dlv-rev-btn`;
const MENU = `[role=menu][aria-label="Version history"]`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function open(app, project, id, ready) {
  await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
  await app.until(`!document.querySelector(${J(SURFACE)})`, 15_000);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
  await app.until(`!!document.querySelector(${J(`${SURFACE} ${ready}`)})`, 45_000);
  await app.until(`!!document.querySelector(${J(BTN)})`, 15_000);
  await sleep(400);
}
/** A real press of the mouse at the middle of what `sel` finds. */
async function press(app, sel) {
  const at = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
}
/** One key pressed and let go, as the keyboard sends it. */
const KEYS = { Enter: 13, Escape: 27, ArrowDown: 40, ArrowUp: 38 };
async function key(app, k) {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: KEYS[k], ...(k === "Enter" && type === "keyDown" ? { text: "\r" } : {}) });
}
/** Presses the `i`th row of Version history (rows and the items at its foot, in order). */
async function pressRow(app, i) {
  await app.run(`(document.querySelectorAll(${J(`${MENU} .dlv-rev-row`)})[${i}].setAttribute("data-t", "row"), true)`);
  await press(app, `${MENU} [data-t=row]`);
}
/** Closes the menu that is open: Escape, as the keys would; else its trigger again. */
async function closeMenu(app, trigger) {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  const gone = await app.until(`!document.querySelector('[role=menu]')`, 2_000).then(() => true, () => false);
  if (!gone) await press(app, trigger);
  await app.until(`!document.querySelector('[role=menu]')`, 5_000);
}
const MENU_READ = `(() => {
  const m = document.querySelector(${J(MENU)});
  if (!m) return null;
  const r = m.getBoundingClientRect();
  return {
    rows: [...m.querySelectorAll(".dlv-rev-row")].map((x) => ({ role: x.getAttribute("role"), text: x.textContent.replace(/\\s+/g, " ").trim(), seq: x.querySelector(".dlv-rev-seq")?.textContent, tag: x.querySelector(".dlv-rev-tag")?.textContent ?? "", checked: x.getAttribute("aria-checked"), h: Math.round(x.getBoundingClientRect().height) })),
    inside: r.left >= 0 && r.top >= 0 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5,
    maxH: getComputedStyle(m).maxHeight,
  };
})()`;
const BAR_READ = `(() => {
  const bar = document.querySelector(${J(`${SURFACE} .dlv-bar`)});
  const b = bar.querySelector(".dlv-rev-btn").getBoundingClientRect();
  const t = bar.querySelector(".dlv-title").getBoundingClientRect();
  const right = bar.querySelector("[data-slot=right]").getBoundingClientRect();
  const ends = [...bar.querySelectorAll("[data-slot=right] > *")].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().right));
  return { chip: bar.querySelector(".dlv-rev-word").textContent, label: bar.querySelector(".dlv-rev-btn").getAttribute("aria-label"), h: Math.round(b.height), btnRight: Math.round(b.right), titleW: Math.round(t.width), rightLeft: Math.round(right.left), rightEnd: Math.max(...ends), vw: innerWidth };
})()`;

test("Version history in the bar: pressed on a desktop, an older revision opened, back to the latest; on a phone, a finger's size", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    await sleep(600);
    const x = w.files.xlsx;
    await open(app, w.project, x.deliverable, ".dlv-grid td");
    let bar = await app.run(BAR_READ);
    console.log(`desktop bar: ${J(bar)}`);
    assert.equal(bar.chip, "Rev 2");
    assert.equal(bar.label, "Version history, Rev 2");

    // More keeps no list of revisions.
    await app.run(`(document.querySelector(${J(`${SURFACE} .dlv-bar [aria-label=More]`)}).click(), true)`);
    await app.until(`!!document.querySelector('[role=menu] .mi')`, 5_000);
    const more = await app.run(`[...document.querySelectorAll('[role=menu] .mi')].map((m) => m.textContent.trim())`);
    assert.ok(!more.some((t) => /^(proposed )?rev \d/i.test(t)), `More lists no revision: ${J(more)}`);
    await closeMenu(app, `${SURFACE} .dlv-bar [aria-label=More]`);

    // Version history: every revision, the head checked and Latest, the proposal Proposed; Compare at its foot.
    await press(app, BTN);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    let m = await app.run(MENU_READ);
    console.log(`desktop menu: ${J(m)}`);
    const radios = m.rows.filter((r) => r.role === "menuitemradio");
    const head = radios.find((r) => r.seq === "Rev 2");
    assert.deepEqual([head?.tag, head?.checked], ["Latest", "true"], J(radios));
    assert.equal(radios.find((r) => r.seq === "Rev 1")?.checked, "false");
    assert.equal(radios.find((r) => r.seq === "Rev 3")?.tag, "Proposed");
    assert.ok(m.rows.some((r) => r.text === "Compare revisions"), J(m.rows));
    assert.ok(!m.rows.some((r) => r.text.startsWith("Back to latest")), "on the latest, no way back to it");
    assert.equal(m.inside, true, J(m));
    assert.notEqual(m.maxH, "none");
    // A revision's row holds two lines (its number, and what it changed); every other row one.
    assert.ok(m.rows.every((r) => r.h >= 28 && r.h <= (r.role === "menuitemradio" ? 52 : 40)), `a mouse's compact rows: ${J(m.rows)}`);

    // One press opens Rev 1: the chip says so, the address carries it, and the list offers the way back.
    await pressRow(app, m.rows.findIndex((r) => r.role === "menuitemradio" && r.seq === "Rev 1"));
    await app.until(`document.querySelector(${J(`${BTN} .dlv-rev-word`)})?.textContent === "Rev 1 of 2"`, 15_000);
    assert.match(await app.run(`location.hash`), /[?&]rev=1\b/);
    bar = await app.run(BAR_READ);
    assert.equal(bar.label, "Version history, Viewing rev 1, latest is 2");
    await press(app, BTN);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    m = await app.run(MENU_READ);
    assert.equal(m.rows.find((r) => r.seq === "Rev 1")?.checked, "true");
    const back = m.rows.findIndex((r) => r.text.startsWith("Back to latest"));
    assert.ok(back >= 0 && m.rows[back].text.endsWith("Rev 2"), J(m.rows));
    await pressRow(app, back);
    await app.until(`document.querySelector(${J(`${BTN} .dlv-rev-word`)})?.textContent === "Rev 2"`, 15_000);
    assert.doesNotMatch(await app.run(`location.hash`), /[?&]rev=/, "Back to latest: the address is the file's own again");

    // The head's own row does the same: Rev 1, then Rev 2 picked from the list, and no `?rev=` is left.
    await press(app, BTN);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    m = await app.run(MENU_READ);
    await pressRow(app, m.rows.findIndex((r) => r.role === "menuitemradio" && r.seq === "Rev 1"));
    await app.until(`document.querySelector(${J(`${BTN} .dlv-rev-word`)})?.textContent === "Rev 1 of 2"`, 15_000);
    await press(app, BTN);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    m = await app.run(MENU_READ);
    await pressRow(app, m.rows.findIndex((r) => r.role === "menuitemradio" && r.seq === "Rev 2"));
    await app.until(`document.querySelector(${J(`${BTN} .dlv-rev-word`)})?.textContent === "Rev 2"`, 15_000);
    assert.doesNotMatch(await app.run(`location.hash`), /[?&]rev=/, "the Latest row: no `?rev=`");

    // By the keys: Enter on the trigger opens it, the arrows move through the rows, and a read again (every 15 s) while
    // it is open keeps the very row that has the focus, so the arrows go on from there (Review 1 P2-1).
    await app.run(`(document.querySelector(${J(BTN)}).focus(), true)`);
    await key(app, "Enter");
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    await sleep(200);
    await key(app, "ArrowDown");
    await sleep(150);
    const FOCUS = `(() => { const r = document.activeElement?.closest?.(".dlv-rev-row"); return r ? { seq: r.querySelector(".dlv-rev-seq")?.textContent ?? r.textContent.trim(), marked: r.__dlvMark === 1, connected: r.isConnected } : null; })()`;
    const first = await app.run(FOCUS);
    assert.ok(first, "the keys reached a row");
    await app.run(`(document.activeElement.closest(".dlv-rev-row").__dlvMark = 1, true)`);
    console.log(`keys: focused ${J(first)}; holding through a read again`);
    await sleep(16_500);
    assert.ok(await app.run(`!!document.querySelector(${J(MENU)})`), "the list is still open after a read again");
    const kept = await app.run(FOCUS);
    assert.deepEqual([kept?.seq, kept?.marked, kept?.connected], [first.seq, true, true], `the same row node keeps the focus: ${J(kept)}`);
    await key(app, "ArrowDown");
    await sleep(150);
    const next = await app.run(FOCUS);
    assert.ok(next && next.seq !== first.seq, `the arrows go on from it: ${J(next)}`);
    await key(app, "Escape");
    await app.until(`!document.querySelector(${J(MENU)})`, 5_000);

    // A phone under a finger: the trigger is 44px, clear of the name and of the end slot, the list inside the screen.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await sleep(300);
    await open(app, w.project, x.deliverable, ".dlv-grid td");
    assert.equal(await app.run(`document.querySelector(${J(SURFACE)}).dataset.placement`), "mobile");
    bar = await app.run(BAR_READ);
    console.log(`phone bar: ${J(bar)}`);
    assert.ok(bar.h >= 44, `a finger's trigger: ${J(bar)}`);
    assert.ok(bar.btnRight <= bar.rightLeft, `clear of the end slot: ${J(bar)}`);
    assert.ok(bar.rightEnd <= bar.vw, `the end slot's icons are whole on the screen: ${J(bar)}`);
    assert.ok(bar.titleW >= 48, `the name keeps room: ${J(bar)}`);
    await app.run(`(document.querySelector(${J(BTN)}).click(), true)`);
    await app.until(`!!document.querySelector(${J(MENU)})`, 5_000);
    m = await app.run(MENU_READ);
    console.log(`phone menu: ${J(m)}`);
    assert.ok(m.rows.every((r) => r.h >= 44), `a finger's rows: ${J(m.rows)}`);
    assert.equal(m.inside, true, J(m));
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }).catch(() => {});
    await app.close();
  }
});
