// Wave N12: two threads side by side and the floating mini activity pill (shell/splitPane.ts, shell/SplitWorkspace.tsx,
// shell/MiniActivityPill.tsx). The pure parts first (ratio clamping, the divider's keys, corner snapping, the state
// token, the picker's order, the shortcuts), then the craft rules read off the sources, then the app itself in a
// headless Chrome against a real hub: the split opened from its picker, its focus cue, ⌘F's pane, the divider by key
// and by drag (held to 360px a pane), the shortcut, a narrow window folding it and a wide one bringing it back, Swap,
// Detach into the mini pill, its corners by key, and on a phone the pill above the dock and Expand.
//
//   node --test test/n12-split-mini-pill.test.mjs      (in pill/client/app, after a build and the stand-in hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(import.meta.dirname, "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const J = JSON.stringify;

const ROUTE_STUB = `const phone = () => false; const place = () => ({ project: null, screen: { kind: "none" } }); const back = () => {}; const canGoBack = () => false; const go = () => {}; const openThread = () => {};`;
const S = await load("shell/splitPane", { "../route": ROUTE_STUB });

// ── Pure ─────────────────────────────────────────────────────────────────────────────────────────────────────────────

test("eligibility: never a phone, never under 960px, never a main area under two 360px panes", () => {
  assert.equal(S.splitEligible(1440, false), true);
  assert.equal(S.splitEligible(960, false), true);
  assert.equal(S.splitEligible(959, false), false);
  assert.equal(S.splitEligible(1440, true), false);
  assert.equal(S.splitEligible(Number.NaN, false), false);
  assert.equal(S.splitEligible(1440, false, 1100), true, "the host measured, room for two");
  assert.equal(S.splitEligible(1440, false, 720), true, "exactly two 360px panes");
  assert.equal(S.splitEligible(1440, false, 484), false, "an ask read beside it leaves too little");
  assert.equal(S.splitEligible(960, false, 620), false, "960px with the sidebar: two 310px panes would not do");
  assert.equal(S.splitEligible(1440, false, 0), true, "not measured yet: the window's say");
});

test("the ratio keeps both panes at least 360px; a host too narrow for two splits evenly; nonsense is the default", () => {
  assert.equal(S.clampSplitRatio(0.5, 1000), 0.5);
  assert.equal(S.clampSplitRatio(0.1, 1000), 0.36);
  assert.equal(S.clampSplitRatio(0.95, 1000), 0.64);
  assert.equal(S.clampSplitRatio(0.2, 700), 0.5, "700px cannot hold two 360px panes");
  assert.equal(S.clampSplitRatio(Number.NaN, 1000), 0.5);
  assert.deepEqual(S.ratioBounds(1000), { min: 36, max: 64 });
  assert.deepEqual(S.ratioBounds(600), { min: 50, max: 50 });
});

test("the divider's keys: left and right move it that way on screen (flipped right to left), Shift a bigger step, Home and 0 even", () => {
  const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-9, `${a} ≈ ${b}`);
  near(S.stepRatio(0.5, "ArrowRight", false, false), 0.54);
  near(S.stepRatio(0.5, "ArrowLeft", false, false), 0.46);
  near(S.stepRatio(0.5, "ArrowRight", true, false), 0.6);
  near(S.stepRatio(0.5, "ArrowRight", false, true), 0.46);
  near(S.stepRatio(0.5, "ArrowLeft", false, true), 0.54);
  assert.equal(S.stepRatio(0.7, "Home", false, false), 0.5);
  assert.equal(S.stepRatio(0.7, "0", false, false), 0.5);
  assert.equal(S.stepRatio(0.5, "ArrowUp", false, false), null);
  near(S.ratioAt(400, 100, 1000, false), 0.3);
  near(S.ratioAt(400, 100, 1000, true), 0.7);
});

test("corners: a box let go snaps to the nearest; the arrow keys move it side to side and up and down, start and end flipped right to left", () => {
  const vp = { width: 1000, height: 800 };
  assert.equal(S.nearestCorner({ left: 600, top: 500, width: 300, height: 100 }, vp), "bottom-end");
  assert.equal(S.nearestCorner({ left: 50, top: 40, width: 300, height: 100 }, vp), "top-start");
  assert.equal(S.nearestCorner({ left: 50, top: 40, width: 300, height: 100 }, vp, true), "top-end", "the left is the end right to left");
  assert.equal(S.cycleCorner("bottom-end", "ArrowUp"), "top-end");
  assert.equal(S.cycleCorner("bottom-end", "ArrowLeft"), "bottom-start");
  assert.equal(S.cycleCorner("bottom-end", "ArrowLeft", true), "bottom-end", "right to left the end is on the left already");
  assert.equal(S.cycleCorner("bottom-start", "ArrowLeft", true), "bottom-end");
  assert.equal(S.cycleCorner("top-start", "ArrowDown"), "bottom-start");
  assert.equal(S.cycleCorner("top-start", "Enter"), null);
  assert.deepEqual(S.cornerSides("top-start", false), { top: true, left: true });
  assert.deepEqual(S.cornerSides("top-start", true), { top: true, left: false });
});

test("the pill's token is one plain word: the live screen first, then running, waiting, paused, failed, done", () => {
  const f = { cua: false, running: false, queued: false, stuck: false, snoozed: false, lastHow: null };
  assert.equal(S.miniToken({ ...f, cua: true, running: true }), "Live screen");
  assert.equal(S.miniToken({ ...f, running: true }), "Running");
  assert.equal(S.miniToken({ ...f, queued: true }), "Waiting");
  assert.equal(S.miniToken({ ...f, stuck: true }), "Paused");
  assert.equal(S.miniToken({ ...f, lastHow: "interrupted" }), "Paused");
  assert.equal(S.miniToken({ ...f, lastHow: "failed" }), "Failed");
  assert.equal(S.miniToken(f), "Done");
});

test("the picker: every word typed must match, a title starting with it first, then the ones opened here lately, then the newest; never a thread in a pane", () => {
  const rows = [
    { id: "a", title: "Release notes", project: "Pill", at: 10 },
    { id: "b", title: "Draft the notes", project: "Home", at: 30 },
    { id: "c", title: "Notes on fares", project: "Travel", at: 20 },
    { id: "d", title: "Budget", project: "Home", at: 40 },
  ];
  assert.deepEqual(S.rankThreads(rows, "", [], []).map((r) => r.id), ["d", "b", "c", "a"]);
  assert.deepEqual(S.rankThreads(rows, "", ["a"], []).map((r) => r.id), ["a", "d", "b", "c"]);
  assert.deepEqual(S.rankThreads(rows, "notes", [], []).map((r) => r.id), ["c", "b", "a"]);
  assert.deepEqual(S.rankThreads(rows, "notes home", [], []).map((r) => r.id), ["b"]);
  assert.deepEqual(S.rankThreads(rows, "", [], ["d", null]).map((r) => r.id), ["b", "c", "a"]);
});

test("the shortcuts: ⌘⇧\\ on Apple devices and Ctrl+Shift+\\ elsewhere by the key's place; ⌘⌥[ and ⌘⌥] for the panes", () => {
  const k = (o) => ({ key: "|", code: "Backslash", metaKey: false, ctrlKey: false, altKey: false, shiftKey: true, ...o });
  assert.equal(S.isSplitShortcut(k({ metaKey: true }), true), true);
  assert.equal(S.isSplitShortcut(k({ ctrlKey: true }), false), true);
  assert.equal(S.isSplitShortcut(k({ ctrlKey: true }), true), false, "Ctrl on a Mac is not ⌘");
  assert.equal(S.isSplitShortcut(k({ metaKey: true, shiftKey: false, key: "\\" }), true), false, "Shift is part of it");
  assert.equal(S.isSplitShortcut(k({ metaKey: true, key: "«", code: "Backslash" }), true), true, "any layout's key in that place");
  const b = (code, o) => ({ key: "x", code, metaKey: false, ctrlKey: false, altKey: true, shiftKey: false, ...o });
  assert.equal(S.paneFocusKey(b("BracketLeft", { metaKey: true }), true), "prev");
  assert.equal(S.paneFocusKey(b("BracketRight", { ctrlKey: true }), false), "next");
  assert.equal(S.paneFocusKey(b("BracketRight", { metaKey: true, altKey: false }), true), null, "⌘] alone is Forward");
  assert.equal(S.paneFocusKey(b("BracketLeft", { ctrlKey: true, getModifierState: (k) => k === "AltGraph" }), false), null, "AltGr types the bracket (Swiss layouts), never a pane switch");
});

// ── Craft, read off the sources ──────────────────────────────────────────────────────────────────────────────────────

const NEW = ["shell/splitPane.ts", "shell/SplitWorkspace.tsx", "shell/MiniActivityPill.tsx", "design/split-pane.css"];
const strings = (src) => [...src.matchAll(/>([^<>{}\n]*[A-Za-z][^<>{}\n]*)</g), ...src.matchAll(/"([^"\n]{2,})"/g), ...src.matchAll(/`([^`\n]{2,})`/g)].map((m) => m[1]);
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

test("craft: no mid-dot, no status dot, no orange, no raw id, no :dir(), no outline in what N12 draws", () => {
  for (const f of NEW) {
    const src = read(f);
    const body = code(src);
    assert.doesNotMatch(body, /·/, `${f}: a mid-dot`);
    assert.doesNotMatch(src, /:dir\(/, `${f}: :dir() (the build lowers it to a dead :lang() list)`);
    assert.doesNotMatch(body, /orange|#f[0-9a-f]{2}[0-9a-f]{0,3}\b|--u-accent|--accent/i, `${f}: an accent colour`);
    for (const s of strings(body)) assert.doesNotMatch(s, /\b(thr|prj|ask|del|nod|itm)_[0-9A-Z]{6,}/, `${f}: a raw id in ${J(s)}`);
  }
  const css = code(read("design/split-pane.css"));
  assert.doesNotMatch(css, /outline/, "no outline (no-focus-outline.css takes rings off app-wide)");
  assert.doesNotMatch(css, /:focus/, "no focus styling of its own");
  assert.doesNotMatch(css, /border-radius:50%|\.dot\b/, "no status dot");
  assert.match(css, /:is\(\[dir=rtl\],\[dir=rtl\] \*\)/, "right to left through the dir attribute");
  assert.match(css, /prefers-reduced-motion:reduce/);
  assert.match(css, /html:is\(\[data-u-kb\],\[data-u-kb-bar="native"\]\) \.map\{display:none\}/, "out of the way of the keyboard");
});

test("craft: string attributes under Solid 2, and no cleanup inside a ref", () => {
  for (const f of ["shell/SplitWorkspace.tsx", "shell/MiniActivityPill.tsx"]) {
    const src = read(f);
    assert.doesNotMatch(src, /draggable=\{|spellcheck=\{/, `${f}: a boolean attribute Solid 2 drops`);
    for (const m of src.matchAll(/ref=\{\(([^)]*)\)\s*=>\s*\{([\s\S]*?)\n\s*\}\}/g)) assert.doesNotMatch(m[2], /onCleanup/, `${f}: onCleanup inside a ref`);
  }
  assert.match(read("shell/MiniActivityPill.tsx"), /draggable="false"/);
  assert.match(read("shell/SplitWorkspace.tsx"), /spellcheck="false"/);
});

test("craft: 44px targets under a finger for every control N12 adds", () => {
  const css = code(read("design/split-pane.css"));
  const coarse = [...css.matchAll(/@media \(pointer:coarse\)\{([\s\S]*?)\n\}/g)].map((m) => m[1]).join("\n");
  for (const sel of [".sp-bar .sp-ib", ".sp-sw", ".sp-pick-q", ".sp-opt", ".map-tog", ".map .map-ib", ".map-btn"]) assert.ok(coarse.includes(sel) && /44px/.test(coarse), `${sel} at 44px under a finger`);
  assert.match(css, /\.app\.r27>\.sp-div\{width:20px/, "the divider 20px under a finger");
  // The picker keeps the gutter at both ends of a narrow pane (360–451px), never flush on its end (#45964 M3).
  assert.match(css, /\.sp-pop\{[^}]*inset-inline:var\(--th-g,var\(--u-gutter,16px\)\) auto;[^}]*width:min\(420px,calc\(100% - 2 \* var\(--th-g,var\(--u-gutter,16px\)\)\)\);/);
});

test("wiring: the frame keeps its one pane a direct child; the second pane's title has its own id; More and the CUA preview detach", () => {
  const app = read("App.tsx");
  assert.match(app, /const ThreadPane = later\(\(\) => import\("\.\/shell\/SplitWorkspace"\), "PrimaryThreadPane"\);/);
  assert.match(app, /<ThreadPane id=\{shownThread\(\)\} \/>/);
  assert.match(read("shell/SplitWorkspace.tsx"), /<ThreadPane id=\{id\} parked=\{\(\) => active\(\) !== id\} split=\{active\(\) === id && splitShown\(\) \? primarySplit : undefined\} \/>/);
  assert.match(app, /<SplitWorkspace primary=\{/);
  assert.match(app, /<MiniActivityPill \/>/);
  assert.match(app, /"sp-on": splitShown\(\)/);
  const thread = read("thread/Thread.tsx");
  assert.match(thread, /const titleId = \(\) => \(parked\(\) \? `th-title-\$\{props\.id\}` : secondPane\(\) \? "th-title-split" : "th-title"\);/);
  assert.match(thread, /<h1 id=\{titleId\(\)\}/);
  assert.match(thread, /active: \(\) => !hidden\(\) && !paneIdle\(\),/, "⌘F only in the pane with the keyboard");
  assert.match(thread, /data-find-active=\{hidden\(\) \|\| paneIdle\(\) \? "false" : undefined\}/);
  assert.match(thread, /value="mini"/);
  assert.match(thread, /const beside = \(\) => \(parked\(\) \|\| surfaceElsewhere\(\) \? null : besideKept\(\)\);/, "a pane draws its file only while no other pane holds the surface");
  assert.match(thread, /void Promise\.resolve\(leaveBeside\(h\.thread\)\)\.then\(\(ok\) => void \(!ok && besideOf\(props\.id\) && closeBeside\(props\.id\)\)\);/, "the other file's close steps first, never a raw close of a live surface");
  assert.match(thread, /if \(was === undefined \|\| was === null\) return void leaveBeside\(props\.id\);/, "a mounting pane yields its own kept file");
  assert.doesNotMatch(thread, /closeBeside\(other\)/);
  const head = thread.slice(thread.indexOf('<header class="thh u-trail-h">'), thread.indexOf("<Menu", thread.indexOf('<header class="thh u-trail-h">')));
  assert.equal((head.match(/<button/g) ?? []).length, 1, "the head draws the title's rename: nothing else before More");
  assert.match(read("thread/CuaPreview.tsx"), /onClick=\{\(\) => detachMiniPill\(props\.thread\)\}/);
  const main = read("main.tsx");
  assert.ok(main.indexOf('import "./design/upload-send.css"') < main.indexOf('import "./design/split-pane.css"'), "after upload-send.css");
  assert.ok(main.indexOf('import "./design/split-pane.css"') < main.indexOf('import "./design/no-focus-outline.css"'), "before no-focus-outline.css");
});

// ── The app ──────────────────────────────────────────────────────────────────────────────────────────────────────────

const key = async (app, k, code, vk, modifiers = 0) => {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers });
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const box = (sel) => `(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const b = e.getBoundingClientRect(); return { left: b.left, right: b.right, top: b.top, bottom: b.bottom, width: b.width, height: b.height }; })()`;
const PRIMARY = ".app.r27>.th.pane[data-split-role=primary]";
const SECONDARY = ".app.r27>.th.pane[data-split-role=secondary]";

// Home's list is a `.th.pane` with a `.thh` too, and it stays drawn while a thread's first window comes (`useShown`,
// App.tsx): there once the split has this thread as its primary, never on the address and a pane alone.
async function goThread(app, id) {
  // Its row first: until it syncs the project reads null, and the thread would open under no project.
  await app.until(`!!__pill.the().row('thread', ${J(id)})`, 30_000);
  await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`location.hash.includes(${J(id)}) && __pill.split.state().primary?.id === ${J(id)} && !!document.querySelector('.app.r27>.th.pane:not(.home-th) .thh')`, 30_000);
}
// Every seeded thread has a title: wait for its row to sync, never read the app's own 'New thread' stand-in for one
// that has not (the pill or pane then draws the real title, and a wait for the stand-in times out).
const titleOf = (app, id) => app.until(`__pill.the().row('thread', ${J(id)})?.title`, 30_000);
const state = (app) => app.run(`__pill.split.state()`);

test("desktop: the split from its picker, its focus cue and ⌘F's pane, the divider by key and drag, the shortcut, a narrow window, Swap, and Detach into the pill", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.until(`!!globalThis.__pill?.split`, 10_000);
    // Off a thread's screen (Home's list here) the split never arms: the API says no and nothing is kept (P2-1); the
    // host is measured all the same (P2-2).
    assert.deepEqual(await app.run(`[__pill.split.toggle(), __pill.split.picker(), __pill.split.open(${J(app.world.threads[1])})]`), [false, false, false]);
    const idle = await state(app);
    assert.equal(idle.open, false, "nothing armed for the next thread");
    assert.ok(idle.host > 720, `the main area measured off a thread's screen: ${idle.host}`);
    const [a, b, c] = app.world.threads;
    assert.ok(a && b && c, "three seeded threads");
    const [ta, tb] = [await titleOf(app, a), await titleOf(app, b)];
    await goThread(app, a);
    assert.equal(await app.run(`document.querySelector('.app.r27').classList.contains('sp-on')`), false, "one pane to start");

    // The sidebar's own way in: a listed thread's row `···` menu offers Open in split pane first (the hover tray holds
    // the `···` and Settle alone, never a split button), and choosing it opens that thread in the second pane.
    assert.equal(await app.run(`document.querySelectorAll('.col li.trw .ra .sp-row').length`), 0, "no split button on a row's hover tray");
    const MENU_ITEMS = `[...document.querySelectorAll('.rmn:popover-open .mi')].map((m) => m.textContent.trim())`;
    const otherRow = `[...document.querySelectorAll('.col section[aria-label=Discussions] li.trw, .col section[aria-label=Threads] li.trw')].find((li) => li.querySelector('.ra .row-more') && !li.querySelector('.row[aria-current]') && li.dataset.rowId && li.dataset.rowId !== ${J(a)})`;
    await app.until(`!!(${otherRow})`, 15_000);
    const rowTitle = (await app.run(`(${otherRow}).querySelector('.ra .row-more').getAttribute('aria-label')`)).replace(/^More actions for /, "");
    await app.run(`(${otherRow}).querySelector('.ra .row-more').click()`);
    const firstItems = await app.until(`(() => { const l = ${MENU_ITEMS}; return l.length && l; })()`, 5_000);
    assert.equal(firstItems[0], "Open in split pane", `first in the row's menu: ${J(firstItems)}`);
    assert.equal(firstItems[1], "Settle", `Settle right below it: ${J(firstItems)}`);
    await app.run(`[...document.querySelectorAll('.rmn:popover-open .mi')].find((m) => m.textContent.trim() === 'Open in split pane').click()`);
    await app.until(`document.querySelector('.app.r27').classList.contains('sp-on') && document.querySelector(${J(`${SECONDARY} .th-title-tx`)})?.textContent === ${J(rowTitle)}`, 15_000);
    await app.until(`!document.querySelector('.rmn:popover-open')`, 5_000);
    // Never offered for the thread already on screen (the first pane's): its own row's menu keeps the items it had.
    const ownRow = `document.querySelector('.col li.trw[data-row-id=' + JSON.stringify(${J(a)}) + ']')`;
    await app.until(`!!(${ownRow})?.querySelector('.ra .row-more')`, 10_000);
    await app.run(`(${ownRow}).querySelector('.ra .row-more').click()`);
    const ownItems = await app.until(`(() => { const l = ${MENU_ITEMS}; return l.length && l; })()`, 5_000);
    assert.ok(!ownItems.includes("Open in split pane"), `never for the thread on screen: ${J(ownItems)}`);
    assert.equal(ownItems[0], "Settle", J(ownItems));
    await app.run(`document.querySelector('.rmn:popover-open')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!document.querySelector('.rmn:popover-open')`, 5_000);
    await app.run(`(__pill.split.close(), true)`);
    await app.until(`!document.querySelector('.app.r27').classList.contains('sp-on')`, 5_000);

    // The picker in the second pane, its search taking the focus; the thread found by its title and opened with Enter.
    assert.equal(await app.run(`__pill.split.picker()`), true);
    await app.until(`!!document.querySelector('.app.r27.sp-on>.sp-pick-slot .sp-pick-q') && document.activeElement?.classList.contains('sp-pick-q')`, 10_000);
    await app.send("Input.insertText", { text: tb });
    await app.until(`document.querySelector('.sp-opt[aria-selected=true] .sp-opt-t')?.textContent === ${J(tb)}`, 10_000);
    // An input method's Enter picks a word and opens nothing: while it composes, and WebKit's after it, told by its code alone.
    for (const ime of ["{ isComposing: true }", "{ keyCode: 229 }"]) {
      const took = await app.run(`(() => { const e = new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true }); for (const [k, v] of Object.entries(${ime})) Object.defineProperty(e, k, { value: v }); document.querySelector('.sp-pick-slot .sp-pick-q').dispatchEvent(e); return e.defaultPrevented; })()`);
      assert.equal(took, false, `${ime}: left to the input method`);
      assert.ok(await app.run(`!!document.querySelector('.app.r27.sp-on>.sp-pick-slot .sp-pick-q')`), `${ime}: the picker stays`);
    }
    await key(app, "Enter", "Enter", 13);
    await app.until(`document.querySelector(${J(`${SECONDARY} .th-title-tx`)})?.textContent === ${J(tb)}`, 20_000);
    const two = await app.run(`(() => {
      const ids = [...document.querySelectorAll('[id]')].map((e) => e.id);
      const dup = [...new Set(ids.filter((id, i) => ids.indexOf(id) !== i))];
      const p = document.querySelector(${J(PRIMARY)}), s = document.querySelector(${J(SECONDARY)});
      const host = document.querySelector('.app.r27>.sp-ws').getBoundingClientRect().width;
      return { dup, host, pw: p.getBoundingClientRect().width, sw: s.getBoundingClientRect().width,
        backs: document.querySelectorAll('.thh .bk, .thh [aria-label^=Back]').length,
        titles: [document.querySelectorAll('#th-title').length, document.querySelectorAll('#th-title-split').length],
        sLabel: s.getAttribute('aria-labelledby'), pFind: p.dataset.findActive ?? null, sFind: s.dataset.findActive ?? null,
        activeBar: document.querySelector('.sp-bar[data-active]')?.dataset.role, overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        text: document.querySelector('.app.r27').innerText };
    })()`);
    assert.deepEqual(two.dup.filter((id) => id !== "msg"), [], `no duplicate ids but the composer's own (Composer.tsx, out of N12's scope): ${J(two.dup)}`);
    assert.deepEqual(two.titles, [1, 1]);
    assert.equal(two.sLabel, "th-title-split");
    assert.equal(two.backs, 0, "no Back in either head");
    assert.ok(two.pw >= 359 && two.sw >= 359 && Math.abs(two.pw + two.sw - two.host) <= 2, `two panes share the host: ${J(two)}`);
    assert.equal(two.activeBar, "secondary", "the pane just opened has the keyboard");
    assert.deepEqual([two.pFind, two.sFind], ["false", null], "⌘F finds in the active pane only");
    assert.ok(two.overflow <= 0, "nothing runs off the window");
    assert.doesNotMatch(two.text, /·/, "no mid-dot");

    // A press in the first pane gives it the keyboard.
    const pBar = await app.run(box(`${PRIMARY} .sp-bar`));
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: pBar.left + 40, y: pBar.top + pBar.height / 2, button: "left", clickCount: 1 });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: pBar.left + 40, y: pBar.top + pBar.height / 2, button: "left", clickCount: 1 });
    await app.until(`document.querySelector('.sp-bar[data-active]')?.dataset.role === 'primary' && document.querySelector(${J(SECONDARY)}).dataset.findActive === 'false'`, 5_000);

    // ⌘⌥] / ⌘⌥[ (Ctrl+Alt off Apple devices): the keyboard goes into the other pane's composer, never its title (P2-3).
    const focusedPane = `(() => { const a = document.activeElement; return { pane: a?.closest('.app.r27>.th.pane')?.dataset.splitRole ?? null, composer: !!a?.closest('.cmp'), title: !!a?.closest('.thh') }; })()`;
    await key(app, "]", "BracketRight", 221, 1 | 2);
    await app.until(`document.activeElement?.closest('.app.r27>.th.pane')?.dataset.splitRole === 'secondary'`, 5_000);
    assert.deepEqual(await app.run(focusedPane), { pane: "secondary", composer: true, title: false }, "into the second pane's composer");
    await key(app, "[", "BracketLeft", 219, 1 | 2);
    await app.until(`document.activeElement?.closest('.app.r27>.th.pane')?.dataset.splitRole === 'primary'`, 5_000);
    assert.deepEqual(await app.run(focusedPane), { pane: "primary", composer: true, title: false }, "and back into the first's");
    assert.equal(await app.run(`document.querySelector('.sp-bar[data-active]')?.dataset.role`), "primary");
    await app.run(`document.activeElement?.blur()`);
    // The divider by key: a step, then Home evens it; each kept on this device.
    await app.run(`document.querySelector('.app.r27>.sp-div').focus()`);
    await key(app, "ArrowRight", "ArrowRight", 39);
    await app.until(`Math.abs(__pill.split.state().ratio - 0.54) < 0.001 && localStorage.getItem('pill.split.ratio.v1') === '0.54'`, 5_000);
    assert.equal(await app.run(`document.querySelector('.app.r27>.sp-div').getAttribute('aria-valuenow')`), "54");
    await key(app, "Home", "Home", 36);
    await app.until(`__pill.split.state().ratio === 0.5`, 5_000);

    // By drag, far past the floor: held at 360px a pane, and kept only once let go.
    const div = await app.run(box(".app.r27>.sp-div"));
    const host = await app.run(box(".app.r27>.sp-ws"));
    const y = div.top + 300;
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: div.left + div.width / 2, y, button: "left", clickCount: 1 });
    for (let i = 1; i <= 8; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: div.left + div.width / 2 - i * 60, y, button: "left", buttons: 1 });
    await wait(100);
    assert.equal(await app.run(`localStorage.getItem('pill.split.ratio.v1')`), "0.5", "nothing kept mid-drag");
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: div.left + div.width / 2 - 480, y, button: "left", clickCount: 1 });
    await wait(200);
    const dragged = await app.run(`({ r: __pill.split.state().ratio, pw: document.querySelector(${J(PRIMARY)}).getBoundingClientRect().width, kept: localStorage.getItem('pill.split.ratio.v1') })`);
    // The ratio holds at 360px; the start pane gives its last pixel to the seam's hairline (split-pane.css), by design.
    assert.ok(Math.abs(dragged.r - 360 / host.width) < 0.01 && dragged.pw >= 358.5, `held at 360px: ${J({ dragged, host })}`);
    assert.ok(dragged.kept && Number(dragged.kept) < 0.5, "kept once let go");
    await app.run(`__pill.split.ratio(0.5)`);

    // The shortcut (Ctrl+Shift+\ off Apple devices) closes it; the API opens it again.
    await key(app, "|", "Backslash", 220, 2 | 8);
    await app.until(`!document.querySelector('.app.r27').classList.contains('sp-on')`, 5_000);
    assert.equal((await state(app)).secondary, null);
    assert.equal(await app.run(`document.querySelector('.app.r27').classList.contains('sb-off')`), false, "the sidebar's own ⌘\\ is not set off by it");
    assert.equal(await app.run(`__pill.split.open(${J(b)}, __pill.the().row('thread', ${J(b)})?.project ?? null)`), true);
    await app.until(`!!document.querySelector(${J(SECONDARY)})`, 15_000);

    // A window narrowed under 960px folds to one pane, the second remembered; widened, it comes back.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 2, mobile: false });
    await app.until(`!document.querySelector('.app.r27').classList.contains('sp-on') && document.querySelectorAll('.app.r27>.th.pane').length === 1`, 5_000);
    assert.equal((await state(app)).secondary?.id, b, "remembered");
    assert.equal(await app.run(`document.documentElement.scrollWidth - document.documentElement.clientWidth`), 0, "one clean pane");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await app.until(`!!document.querySelector(${J(SECONDARY)})`, 5_000);

    // Swap: the second thread becomes the route's.
    await app.run(`document.querySelector(${J(SECONDARY)} + ' .sp-bar [aria-label="Swap panes"]').click()`);
    await app.until(`location.hash.includes(${J(b)}) && __pill.split.state().secondary?.id === ${J(a)}`, 10_000);
    await app.until(`document.querySelector(${J(`${SECONDARY} .th-title-tx`)})?.textContent === ${J(ta)}`, 15_000);

    // Detach the second pane into the pill: the split closes, the pill floats with its title.
    await app.run(`document.querySelector(${J(SECONDARY)} + ' .sp-bar [aria-label="Detach to mini pill"]').click()`);
    await app.until(`!document.querySelector('.app.r27').classList.contains('sp-on') && document.querySelector('.map .map-t')?.textContent === ${J(ta)}`, 10_000);
    const pill = await app.run(`(() => { const m = document.querySelector('.map'); const b = m.getBoundingClientRect(); return { corner: m.dataset.corner, right: innerWidth - b.right, bottom: innerHeight - b.bottom, width: b.width, token: m.querySelector('.map-tok').textContent, text: m.innerText }; })()`);
    assert.equal(pill.corner, "bottom-end");
    assert.ok(pill.right >= 11.5 && pill.bottom >= 11.5 && Math.abs(pill.width - 300) < 1, `12px clear, 300px open: ${J(pill)}`);
    assert.match(pill.token, /^(Live screen|Running|Waiting|Done|Failed|Paused)$/);
    assert.doesNotMatch(pill.text, /·|thr_|prj_/, "no mid-dot, no raw id");
    // The card's buttons are its own: icon and words on one row, a filled pill, 34px high under a mouse.
    const exp = await app.run(`(() => { const b = document.querySelector('.map .map-exp'), r = b.getBoundingClientRect(), i = b.querySelector('.ic').getBoundingClientRect(), t = b.querySelector('span').getBoundingClientRect(), cs = getComputedStyle(b); return { h: r.height, w: r.width, row: i.right <= t.left + 0.5 && Math.abs((i.top + i.bottom) / 2 - (t.top + t.bottom) / 2) < 3, display: cs.display, bg: cs.backgroundColor }; })()`);
    assert.ok(Math.abs(exp.h - 34) < 1 && exp.row && /flex$/.test(exp.display) && exp.bg !== "rgba(0, 0, 0, 0)", `Expand is one filled row: ${J(exp)}`);
    // Never over a composer: the thread's here, and the project overview's after it (P1-V1).
    const overlap = (sel) => app.run(`(() => { const m = document.querySelector('.map')?.getBoundingClientRect(); if (!m) return null; return [...document.querySelectorAll(${J(sel)})].map((f) => f.getBoundingClientRect()).filter((b) => b.width && b.height && b.left < m.right && b.right > m.left && b.top < m.bottom && b.bottom > m.top).map((b) => [Math.round(b.left), Math.round(b.top), Math.round(b.width), Math.round(b.height)]); })()`);
    await wait(400);
    assert.deepEqual(await overlap(".app.r27>.th>.cmp, .app.r27>.th>.desk"), [], "the pill clears the thread's composer");
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(b)})?.project ?? null, screen: { kind: "none" } }), true)`);
    await app.until(`!document.querySelector('.app.r27>.th.pane .thh') && !!document.querySelector('.map')`, 10_000);
    await wait(700);
    assert.deepEqual(await overlap(".app.r27>.main>.cmp, .app.r27>.th>.cmp, .app.r27>.sft"), [], "the pill clears the project overview's composer");

    // Folded by its head, moved by the arrow keys corner to corner, 12px from the edges; dismissed.
    await app.run(`document.querySelector('.map-tog').click()`);
    await app.until(`document.querySelector('.map').hasAttribute('data-collapsed') && localStorage.getItem('pill.minipill.collapsed.v1') === 'true'`, 5_000);
    assert.equal(await app.run(`Math.round(document.querySelector('.map-tog').getBoundingClientRect().height)`), 40, "40px folded under a mouse");
    await app.run(`document.querySelector('.map-tog').focus()`);
    await key(app, "ArrowUp", "ArrowUp", 38);
    await key(app, "ArrowLeft", "ArrowLeft", 37);
    await app.until(`document.querySelector('.map').dataset.corner === 'top-start' && localStorage.getItem('pill.minipill.corner.v1') === '"top-start"'`, 5_000);
    await wait(400);
    const moved = await app.run(box(".map"));
    assert.ok(moved.left >= 11.5 && moved.top >= 11.5 && moved.left < 20 && moved.top < 20, `top-start, 12px in: ${J(moved)}`);
    // Dismissed with the keyboard on it (its head, focused above): the keyboard goes to the screen's composer, never onto a
    // thread pane, which would take Space and Page Down from the messages (P2-R2-1).
    assert.equal(await app.run(`!!document.activeElement?.closest('.map')`), true, "the keyboard is in the pill");
    await app.run(`document.querySelector('.map [aria-label="Dismiss mini pill"]').click()`);
    await app.until(`!document.querySelector('.map') && !document.activeElement?.closest('.map') && document.activeElement !== document.body`, 5_000);
    const landed = await app.run(`({ composer: !!document.activeElement?.closest('.app.r27>.main .cmp, .app.r27>.th.pane .cmp'), pane: !!document.activeElement?.matches('.th.pane'), tabbed: document.querySelectorAll('.app.r27>.th.pane[tabindex]').length })`);
    assert.deepEqual(landed, { composer: true, pane: false, tabbed: 0 }, "into the composer; no thread pane given a tabindex");
    await app.until(`!document.querySelector('.map') && __pill.split.state().mini === null`, 5_000);
    await app.run(`(__pill.split.corner('bottom-end'), __pill.split.collapse(false), true)`);
  } finally {
    await app.close();
  }
});

test("desktop: one Deliverable Surface across two panes: a file stays beside its own thread through Swap and through opening the second pane's thread, the other file's close steps run first, and no thread is ever drawn twice", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.until(`!!globalThis.__pill?.split`, 10_000);
    const [a, b, c] = app.world.threads;
    const pane = (role) => `document.querySelector('.app.r27>.th.pane[data-split-role=${role}]')`;
    const paneOf = (role) => app.run(`(() => { const p = ${pane(role)}; return p ? { thread: p.dataset.splitThread, dl: p.dataset.dl ?? null, slot: !!p.querySelector('.dlv-host-slot'), surface: !!p.querySelector('.dlv-host-slot .dlv, .dlv-host-slot > *') } : null; })()`);
    await goThread(app, a);
    assert.equal(await app.run(`__pill.split.open(${J(b)}, __pill.the().row('thread', ${J(b)})?.project ?? null)`), true);
    await app.until(`${pane("secondary")}?.dataset.splitThread === ${J(b)} && !!${pane("secondary")}.querySelector('.thh')`, 20_000);
    // Watched from here on: every change to the frame's panes, and every frame, records any thread drawn twice.
    await app.run(`(() => { window.__dupes = []; const check = (why) => { const ids = [...document.querySelectorAll('.app.r27>.th.pane[data-split-thread]')].map((p) => p.dataset.splitThread); const d = ids.filter((id, i) => ids.indexOf(id) !== i); if (d.length) window.__dupes.push([why, ids]); }; new MutationObserver(() => check('mutation')).observe(document.querySelector('.app.r27'), { childList: true, subtree: false, attributes: true, attributeFilter: ['data-split-thread'] }); const tick = () => { check('frame'); window.__dupeRaf = requestAnimationFrame(tick); }; tick(); return true; })()`);

    // (a) A file beside the first pane's thread, then Swap: it stays beside its thread, now in the second pane.
    assert.equal(await app.run(`__pill.split.beside(${J(a)}, 'alpha-notes.txt', 'Alpha notes')`), true);
    await app.until(`!!${pane("primary")}?.dataset.dl && !!${pane("primary")}.querySelector('.dlv-host-slot')`, 15_000);
    assert.equal((await state(app)).holder, a);
    await app.run(`${pane("secondary")}.querySelector('.sp-bar [aria-label="Swap panes"]').click()`);
    await app.until(`location.hash.includes(${J(b)}) && ${pane("secondary")}?.dataset.splitThread === ${J(a)}`, 15_000);
    await app.until(`!!${pane("secondary")}?.dataset.dl && !!${pane("secondary")}.querySelector('.dlv-host-slot')`, 15_000);
    await wait(600);
    assert.equal(await app.run(`__pill.split.besideOf(${J(a)})`), true, "Swap kept the file");
    const afterSwap = { primary: await paneOf("primary"), secondary: await paneOf("secondary") };
    assert.equal(afterSwap.primary.thread, b);
    assert.equal(afterSwap.primary.dl, null, `the file moved with its thread: ${J(afterSwap)}`);
    assert.equal((await state(app)).holder, a);

    // (b) The second pane's thread opened in the main pane (as its sidebar row, ⌘K or a link does): the file stays with it.
    await goThread(app, a);
    await app.until(`${pane("primary")}?.dataset.splitThread === ${J(a)} && ${pane("secondary")}?.dataset.splitThread === ${J(b)}`, 15_000);
    await app.until(`!!${pane("primary")}?.dataset.dl && !!${pane("primary")}.querySelector('.dlv-host-slot')`, 15_000);
    await wait(600);
    assert.equal(await app.run(`__pill.split.besideOf(${J(a)})`), true, "opening it in the main pane kept the file");
    assert.equal((await paneOf("secondary")).dl, null);

    // A file opened beside the second pane while the first holds the surface: the first file's close steps run first,
    // then the second shows; the surface is never in two places.
    assert.equal(await app.run(`__pill.split.beside(${J(b)}, 'beta-notes.txt', 'Beta notes')`), true);
    await app.until(`!!${pane("secondary")}?.dataset.dl && !${pane("primary")}?.dataset.dl`, 15_000);
    assert.equal(await app.run(`__pill.split.besideOf(${J(a)})`), false, "the first file let go through its close steps");
    assert.equal((await state(app)).holder, b);
    assert.equal(await app.run(`document.querySelectorAll('.app.r27>.th.pane[data-dl]').length`), 1, "one surface");

    // (c) A third thread in the main pane, then back: still no thread twice.
    await goThread(app, c);
    await app.until(`${pane("primary")}?.dataset.splitThread === ${J(c)}`, 15_000);
    await wait(400);
    // The first pane takes the surface back the usual way (the second's close steps first).
    assert.equal(await app.run(`__pill.split.beside(${J(c)}, 'gamma-notes.txt', 'Gamma notes')`), true);
    await app.until(`!!${pane("primary")}?.dataset.dl && !${pane("secondary")}?.dataset.dl`, 15_000);
    assert.equal(await app.run(`__pill.split.besideOf(${J(b)})`), false);

    // (R2-M2) A thread with a kept file mounted into the second pane while the first holds the surface: it lets its own go.
    assert.equal(await app.run(`__pill.split.beside(${J(a)}, 'alpha-kept.txt', 'Alpha kept')`), true, "kept while not on screen");
    assert.equal(await app.run(`__pill.split.open(${J(a)}, __pill.the().row('thread', ${J(a)})?.project ?? null)`), true);
    await app.until(`${pane("secondary")}?.dataset.splitThread === ${J(a)} && !!${pane("secondary")}.querySelector('.thh')`, 15_000);
    await app.until(`__pill.split.besideOf(${J(a)}).then((on) => !on)`, 10_000);
    assert.equal((await paneOf("secondary")).dl, null, "the mounting pane yielded its kept file");
    assert.ok((await paneOf("primary")).dl, "the first pane kept the surface");

    // (P2-R2-2) The first pane moves from the holder to a thread with a kept file of its own: that file shows and holds.
    const d = app.world.threads[3];
    assert.ok(d && ![a, b, c].includes(d), "a fourth seeded thread");
    assert.equal(await app.run(`__pill.split.beside(${J(d)}, 'delta-kept.txt', 'Delta kept')`), true);
    await goThread(app, d);
    await app.until(`${pane("primary")}?.dataset.splitThread === ${J(d)} && !!${pane("primary")}?.dataset.dl && !!${pane("primary")}.querySelector('.dlv-host-slot')`, 15_000);
    await wait(500);
    assert.equal(await app.run(`__pill.split.besideOf(${J(d)})`), true, "the incoming thread kept its file");
    assert.equal((await state(app)).holder, d);

    // (R2-M2) Close steps that say stay: the second pane's open is taken back, never drawn; the first file stays.
    await app.run(`__pill.split.blockLeave(${J(d)}, true)`);
    assert.equal(await app.run(`__pill.split.beside(${J(a)}, 'alpha-blocked.txt', 'Alpha blocked')`), true);
    await app.until(`__pill.split.besideOf(${J(a)}).then((on) => !on)`, 10_000);
    await wait(400);
    assert.equal((await paneOf("secondary")).dl, null, "the refused open was never drawn");
    assert.equal(await app.run(`__pill.split.besideOf(${J(d)})`), true, "the held file stayed");
    assert.ok((await paneOf("primary")).dl);
    await app.run(`__pill.split.blockLeave(${J(d)}, false)`);

    assert.deepEqual(await app.run(`(cancelAnimationFrame(window.__dupeRaf), window.__dupes)`), [], "no thread was ever drawn in both panes");
  } finally {
    await app.close();
  }
});

test("desktop: a file over a pane: ⌘⌥] and ⌘⌥[ go into it, never the words behind it; one that comes over its pane takes no focus from outside it", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.until(`!!globalThis.__pill?.split`, 10_000);
    const [a, b] = app.world.threads;
    await goThread(app, a);
    assert.equal(await app.run(`__pill.split.open(${J(b)}, __pill.the().row('thread', ${J(b)})?.project ?? null)`), true);
    await app.until(`!!document.querySelector(${J(`${SECONDARY} .cmp [contenteditable=true], ${SECONDARY} .cmp textarea`)})`, 20_000);
    const at = () => app.run(`(() => { const e = document.activeElement, p = e?.closest('.app.r27>.th.pane'); return { pane: p?.dataset.splitRole ?? null, on: e.matches('.dlp') ? 'file' : e.closest('.cmp') ? 'words' : e.matches('.sp-div') ? 'divider' : e.className || e.tagName, bar: document.querySelector('.sp-bar[data-active]')?.dataset.role ?? null }; })()`);
    const mode = () => app.run(`document.querySelector(${J(`${SECONDARY}>.dlp`)})?.dataset.mode ?? null`);
    const words = async (pane) => {
      await app.run(`(document.querySelector(${J(`${pane} .cmp [contenteditable=true], ${pane} .cmp textarea`)}).focus(), true)`);
      await wait(100);
    };
    const size = (width) => app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });

    await words(SECONDARY);
    assert.equal(await app.run(`__pill.split.beside(${J(b)}, 'over.txt', 'Over the second pane')`), true);
    await app.until(`document.querySelector(${J(`${SECONDARY}>.dlp`)})?.dataset.mode === 'over' && !!document.querySelector(${J(`${SECONDARY}>.dlp .dlv-close`)})`, 15_000);
    await wait(300);
    await words(PRIMARY);
    assert.deepEqual(await at(), { pane: "primary", on: "words", bar: "primary" });
    await key(app, "]", "BracketRight", 221, 1 | 2);
    await wait(300);
    assert.deepEqual(await at(), { pane: "secondary", on: "file", bar: "secondary" }, "into the file over the second pane");
    // What is typed now goes to no one's message. Real keys: `Input.insertText` writes at the last caret, focused or not.
    const type = async () => {
      const q = { key: "q", code: "KeyQ", windowsVirtualKeyCode: 81 };
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "q", ...q });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...q });
      await wait(150);
      return app.run(`[${J(PRIMARY)}, ${J(SECONDARY)}].map((p) => { const e = document.querySelector(p + ' .cmp [contenteditable=true], ' + p + ' .cmp textarea'); return (e.value ?? e.textContent).trim(); })`);
    };
    assert.deepEqual(await type(), ["", ""], "typed over the file, in no message box");
    await key(app, "[", "BracketLeft", 219, 1 | 2);
    await wait(300);
    assert.deepEqual(await at(), { pane: "primary", on: "words", bar: "primary" }, "back into the first's words, nothing over them");
    assert.deepEqual(await type(), ["q", ""], "and what is typed there is the first's");

    // Wide enough for a file beside its thread in half the window, then narrowed: it comes over the second pane.
    for (const [where, put] of [["words", () => words(PRIMARY)], ["divider", () => app.run(`(document.querySelector('.app.r27>.sp-div').focus(), true)`)]]) {
      await size(2560);
      await app.until(`document.querySelector(${J(`${SECONDARY}>.dlp`)})?.dataset.mode === 'beside'`, 10_000);
      await wait(300);
      await put();
      assert.equal((await at()).on, where);
      await size(1440);
      await app.until(`document.querySelector(${J(`${SECONDARY}>.dlp`)})?.dataset.mode === 'over'`, 10_000);
      await wait(300);
      assert.equal(await mode(), "over");
      assert.equal((await at()).on, where, "left where the reader has it");
    }
  } finally {
    await app.close();
  }
});

test("phone: never a split; a detached thread's pill floats above the dock, and Expand takes it back to the thread", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`!!globalThis.__pill?.split`, 10_000);
    const [a] = app.world.threads;
    const ta = await titleOf(app, a);
    await goThread(app, a);
    assert.equal(await app.run(`__pill.split.picker()`), false, "no split on a phone");
    assert.equal(await app.run(`document.querySelectorAll('.app.r27>.th.pane').length`), 1);
    // More's choice, as a finger takes it: the thread steps out of the page into the pill.
    await app.run(`document.querySelector('.app.r27>.th.pane .thh [aria-label=More]').click()`);
    await app.until(`[...document.querySelectorAll('[role=menuitem]')].some((m) => m.textContent.trim() === 'Detach to mini pill')`, 5_000);
    assert.equal(await app.run(`[...document.querySelectorAll('[role=menuitem]')].some((m) => m.textContent.includes('split'))`), false, "no split on a phone's More");
    await app.run(`[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Detach to mini pill').click()`);
    await app.until(`!location.hash.includes(${J(a)}) && document.querySelector('.map .map-t')?.textContent === ${J(ta)}`, 10_000);
    await app.until(`!!document.querySelector('.u-dock')`, 10_000);
    await wait(500);
    const g = await app.run(`(() => { const m = document.querySelector('.map').getBoundingClientRect(), d = document.querySelector('.u-dock').getBoundingClientRect(); const t = [...document.querySelectorAll('.map button')].map((b) => { const r = b.getBoundingClientRect(); return [b.className, Math.round(r.width), Math.round(r.height)]; }); return { gap: d.top - m.bottom, left: m.left, right: innerWidth - m.right, width: m.width, targets: t, overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
    assert.ok(g.gap >= 11.5, `above the dock by 12px at least: ${J(g)}`);
    assert.ok(g.left >= 11.5 && g.right >= 11.5 && g.width <= 390 - 24 + 0.5, `12px from both edges: ${J(g)}`);
    for (const [cls, w, h] of g.targets) assert.ok(h >= 44 && (cls.includes("map-tog") || w >= 44), `${cls} is a finger's target: ${w}x${h}`);
    assert.ok(g.overflow <= 0);
    await app.run(`document.querySelector('.map .map-exp').click()`);
    await app.until(`location.hash.includes(${J(a)}) && !document.querySelector('.map')`, 10_000);
    assert.equal((await state(app)).mini, null, "Expand takes the pill away");
  } finally {
    await app.close();
  }
});
