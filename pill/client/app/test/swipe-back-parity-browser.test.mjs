// Review 1 of board waves/active #45371 (mobile swipe-back and Back parity), in a real browser:
// - P1-2: an edge swipe begun on a Pierre code view (its `[data-code]` scroller in an open shadow root, under a
//   `data-scroll-x` host) is the view's own sideways scroll while scrolled away from its start, and Back at its start;
// - P2-1: Usage keeps its grouping on a step back (the router stamps the step before it puts Usage up);
// - gate item 3, as #62368 has it: the phone's root screens (Home's Inbox, the Settings list, a project's list) opened
//   from a thread have no Back, and an edge swipe on one goes nowhere (phone-root-back-browser.test.mjs has every root).
//   A full Chrome has a Back of its own on that swipe, which loads the page before this one; `chrome-headless-shell`
//   (sync/bench/chrome.sh) has none, so only a full Chrome shows the swipe held from it (`swipeBack.ts`, `stay`):
//   `npm run test:full-chrome` runs this file in one;
// - the same Back of Chrome's begun past the edge, over a sheet or over a field no words are typed in: held too
//   (`browserBack`), and a list still scrolls, by a touch that began sideways too;
// - a tablet, whose sidebar is on screen already: the edge's mark alone, no pane moved, and Back as it is let go.
//
//   CHROME=… node --test test/swipe-back-parity-browser.test.mjs      (needs target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

/** A phone (or a screen of the size given) under a finger: touch on, coarse pointer, loaded again so the shell puts its swipe back in. */
async function phoneApp(t, { width = 390, height = 844 } = {}) {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width, height, signal: t.signal });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  await app.until(`typeof __pill !== 'undefined' && matchMedia('(pointer: coarse)').matches && !!document.querySelector('.col, .main')`, 30_000);
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  /** A finger in at `x0` from the left, `dx` across, at `y`, and let go. */
  const swipe = async (x0, y, dx = 200) => {
    await touch("touchStart", x0, y);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", x0 + (dx * i) / 10, y);
      await sleep(16);
    }
    await touch("touchEnd");
  };
  const go = async (place, ready) => {
    await app.run(`__pill.go(${J(place)})`);
    await app.until(ready, 20_000);
    await sleep(500);
  };
  return { app, touch, swipe, go };
}

test("P1-2: an edge swipe on a Pierre code view scrolled sideways is left to the view, never Back; at its start it goes Back", { skip }, async (t) => {
  const { app, swipe, go } = await phoneApp(t);
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server" && !n.revoked);
    assert.ok(studio, "the demo's Studio server");
    const file = join(dirname(app.hub), "files", "Film", "wide.ts");
    writeFileSync(file, `export const wide = ${J("x".repeat(600))};\n`.repeat(12));
    const project = app.world.projects[0];
    await go({ project, screen: { kind: "none" } }, `!!document.querySelector('.col')`);
    await app.run(`__pill.go({ project: null, screen: { kind: "files", node: ${J(studio.id)}, path: ${J(file)} } })`);
    const HOST = `[...document.querySelectorAll('section.dlv .pz-c[data-scroll-x]')].find((e) => e.checkVisibility())`;
    const CODE = `(${HOST})?.querySelector('diffs-container')?.shadowRoot?.querySelector('[data-code]')`;
    await app.until(`(() => { const c = ${CODE}; return !!c && c.scrollWidth > c.clientWidth + 100; })()`, 30_000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`({ hash: location.hash, dlv: !!document.querySelector('section.dlv'), host: !!(${HOST}), body: document.querySelector('section.dlv')?.textContent.slice(0, 200) ?? null })`)}`);
    });
    const box = await app.run(`(() => { const r = (${HOST}).getBoundingClientRect(); return { left: r.left, top: r.top, h: r.height }; })()`);
    const x0 = Math.max(4, Math.ceil(box.left) + 4);
    const y = Math.round(box.top + Math.min(60, box.h / 2));
    assert.ok(x0 <= 40, `the code view reaches the edge strip (EDGE_PX 40): ${J(box)}`);
    const was = await app.run(`location.hash`);

    // Scrolled 120px: the finger's move is the view's own scroll back, never Back.
    await app.run(`(${CODE}).scrollLeft = 120`);
    await sleep(150);
    await swipe(x0, y, 160);
    await sleep(600);
    const scrolled = await app.run(`({ hash: location.hash, left: (${CODE}).scrollLeft, mark: !!document.querySelector('.u-swb:not([data-out])'), swb: document.querySelector('.app.r27')?.dataset.swbActive ?? null })`);
    assert.equal(scrolled.hash, was, `no Back while the code view is scrolled: ${J(scrolled)}`);
    assert.equal(scrolled.swb, null, `no swipe back under way: ${J(scrolled)}`);
    assert.equal(scrolled.mark, false, `no edge mark drawn: the move was left to the view (${J(scrolled)})`);

    // At its start: the same move is Back.
    await app.run(`(${CODE}).scrollLeft = 0`);
    await sleep(150);
    await swipe(x0, y, 200);
    await app.until(`location.hash !== ${J(was)}`, 5000).catch(async (e) => {
      throw new Error(`${e.message}: at its start the edge swipe should go Back: ${await app.run(`({ hash: location.hash, left: (${CODE})?.scrollLeft ?? null })`)}`);
    });
  } finally {
    await app.close();
  }
});

test("P2-1: Usage keeps its grouping on a step back (Usage → Role → another page → Back → still Role)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ signal: t.signal });
  try {
    const SEG = (name) => `[...document.querySelectorAll('.uu [aria-label="Group by"] [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${J(name)})`;
    await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
    await app.until(`!!(${SEG("Role")})`, 20_000);
    await app.run(`(${SEG("Role")}).click()`);
    await app.until(`(${SEG("Role")})?.getAttribute('aria-checked') === 'true'`, 5000);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!location.hash.includes('usage') && !document.querySelector('.uu')`, 10_000);
    // The browser's own Back: its popstate puts Usage up at once.
    await app.run(`(history.back(), true)`);
    await app.until(`location.hash.includes('usage') && !!(${SEG("Role")})`, 10_000);
    await sleep(300);
    assert.equal(await app.run(`(${SEG("Role")}).getAttribute('aria-checked')`), "true", "the grouping chosen before is kept on a step back");
    // Any other way in starts afresh (a press past the step's 1.5s window, `openingChoices`).
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!document.querySelector('.uu')`, 10_000);
    await sleep(1700);
    await app.run(`__pill.go({ project: null, screen: { kind: "usage" } })`);
    await app.until(`!!(${SEG("Model")})`, 10_000);
    assert.equal(await app.run(`(${SEG("Model")}).getAttribute('aria-checked')`), "true", "opened again by a press: afresh");
  } finally {
    await app.close();
  }
});

test("gate item 3: the phone's Home Inbox, Settings list and project's list, opened from a thread, have no Back, and an edge swipe stays", { skip }, async (ctx) => {
  const { app, swipe, go } = await phoneApp(ctx);
  try {
    const project = app.world.projects[0];
    const t = rows(app.hub, "thread").find((x) => x.project === project && x.title && !x.parent && x.state !== "archived");
    assert.ok(t, "a thread of the project's");
    const thread = { project, screen: { kind: "thread", id: t.id } };
    const onThread = `location.hash.includes(${J(`/t/${t.id}`)}) && !!document.querySelector('.app.r27.phn:not(.side) > .th')`;
    for (const [name, place, ready] of [
      ["Home's Inbox", { project: null, screen: { kind: "needs" } }, `!!document.querySelector('.main.mbi h1')`],
      ["the Settings list", { project: null, screen: { kind: "settings-page" } }, `!!document.querySelector('.us-root')`],
      ["the project's list", { project, screen: { kind: "none" } }, `!!document.querySelector('.app.r27.side > .col')`],
    ]) {
      await go(thread, onThread);
      await go(place, ready);
      const hash = await app.run(`(window.__same = true, location.hash)`);
      const backs = await app.run(`[...document.querySelectorAll('.app.r27 [aria-label^="Back"]')].filter((b) => b.checkVisibility()).map((b) => b.getAttribute('aria-label'))`);
      assert.deepEqual(backs, [], `${name}: no Back`);
      await swipe(6, 420, 200);
      await sleep(600);
      const after = await app.run(`({ hash: location.hash, mark: !!document.querySelector('.u-swb:not([data-out])'), swb: document.querySelector('.app.r27')?.dataset.swbActive ?? null, same: window.__same === true })`);
      assert.deepEqual(after, { hash, mark: false, swb: null, same: true }, `${name}: an edge swipe stays`);
    }
  } finally {
    await app.close();
  }
});

test("on a phone's root a full Chrome's own Back is held past the edge and over a sheet too, and a list still scrolls under the finger", { skip }, async (ctx) => {
  // Short, so the Settings list has more than a screen of rows.
  const { app, touch, swipe, go } = await phoneApp(ctx, { height: 600 });
  try {
    const project = app.world.projects[0];
    const stays = async (name, x, y) => {
      const hash = await app.run(`(window.__same = true, location.hash)`);
      await swipe(x, y, 200);
      await sleep(600);
      assert.deepEqual(await app.run(`({ hash: location.hash, same: window.__same === true, mark: !!document.querySelector('.u-swb') })`), { hash, same: true, mark: false }, `${name} from ${x}px: the page is still this one`);
    };
    // Each is a root whose own scroller keeps its overscroll to itself: the ones Chrome goes back on.
    for (const [name, place, ready] of [
      ["the Settings list", { project: null, screen: { kind: "settings-page" } }, `!!document.querySelector('.us-root')`],
      ["the project's list", { project, screen: { kind: "none" } }, `!!document.querySelector('.app.r27.side > .col')`],
    ]) {
      await go(place, ready);
      for (const x of [60, 150]) await stays(name, x, 300);
    }

    // A finger up the list, well aslant (more across than up): the list scrolls, as it does with nothing held.
    await go({ project: null, screen: { kind: "settings-page" } }, `!!document.querySelector('.us-root')`);
    const TOP = `Math.max(0, ...[...document.querySelectorAll('.app.r27 *')].map((e) => e.scrollTop))`;
    assert.equal(await app.run(TOP), 0, "the list at its top");
    await touch("touchStart", 100, 450);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 100 + 20 * i, 450 - 15 * i);
      await sleep(16);
    }
    await touch("touchEnd");
    await app.until(`${TOP} > 40`, 3_000);

    await go({ project: null, screen: { kind: "needs" } }, `!!document.querySelector('.main.mbi h1')`);
    await app.run(`(document.querySelector('.u-dock-b[data-tab=more]').click(), true)`);
    const SHEET = `[...document.querySelectorAll('[role="dialog"]')].find((e) => e.checkVisibility())`;
    await app.until(`!!(${SHEET})`, 5_000);
    // Past its slide up.
    await sleep(900);
    const y = await app.run(`(() => { const r = (${SHEET}).getBoundingClientRect(); return Math.round(r.top + r.height / 2); })()`);
    for (const x of [6, 60, 150]) {
      await stays("the More sheet", x, y);
      assert.ok(await app.run(`!!(${SHEET})`), `from ${x}px: the sheet is still open`);
    }
  } finally {
    await app.close();
  }
});

test("on a phone's root a full Chrome's own Back is held over a field too, but for one typed in, and a touch begun sideways then turned down the list scrolls it", { skip }, async (ctx) => {
  const { app, touch, swipe, go } = await phoneApp(ctx, { height: 600 });
  try {
    const SETTINGS = { project: null, screen: { kind: "settings-page" } };
    await go({ project: null, screen: { kind: "needs" } }, `!!document.querySelector('.main.mbi h1')`);
    await go(SETTINGS, `!!document.querySelector('.us-root')`);

    // Begun sideways far enough to be held (24px), then up the list: let go of, so the list scrolls.
    const TOP = `Math.max(0, ...[...document.querySelectorAll('.app.r27 *')].map((e) => e.scrollTop))`;
    const hash = await app.run(`(window.__same = true, location.hash)`);
    assert.equal(await app.run(TOP), 0, "the list at its top");
    await touch("touchStart", 100, 480);
    for (let i = 1; i <= 3; i++) {
      await touch("touchMove", 100 + 8 * i, 480);
      await sleep(16);
    }
    for (let i = 1; i <= 12; i++) {
      await touch("touchMove", 124, 480 - 20 * i);
      await sleep(16);
    }
    await touch("touchEnd");
    await app.until(`${TOP} > 40`, 3_000);
    assert.deepEqual(await app.run(`({ hash: location.hash, same: window.__same === true })`), { hash, same: true }, "and the page is still this one");

    // One of each field over the root, in a scroller that keeps its overscroll to itself as the app's own do. Each
    // tells how many of a finger's moves were held from the browser.
    await app.run(`(() => {
      const box = document.createElement("div");
      box.id = "fields";
      box.style.cssText = "position:fixed;inset:0;z-index:2147483647;overflow:auto;overscroll-behavior:contain;background:#fff";
      const row = (html) => '<div style="height:60px">' + html + "</div>";
      const wide = 'style="display:block;box-sizing:border-box;width:100%;height:50px;margin:0"';
      box.innerHTML = [
        '<input id="f-checkbox" type="checkbox" checked ' + wide + ">",
        '<input id="f-radio" type="radio" checked ' + wide + ">",
        '<input id="f-button" type="button" value="Press" ' + wide + ">",
        '<select id="f-select" ' + wide + "><option>One</option><option>Two</option></select>",
        '<input id="f-empty" type="text" ' + wide + ">",
        '<input id="f-text" type="text" value="some words" ' + wide + ">",
        '<textarea id="f-textarea" ' + wide + ">some words</textarea>",
        '<div id="f-editable" contenteditable="true" ' + wide + ">some words</div>",
      ].map(row).join("");
      document.body.append(box);
      window.__moves = [];
      window.addEventListener("touchmove", (e) => window.__moves.push(e.defaultPrevented));
      return true;
    })()`);
    /** The middle of a field, given the focus or with none anywhere. */
    const at = async (id, focused) => {
      const r = await app.run(`(() => { const f = document.getElementById(${J(id)}); document.activeElement?.blur?.(); if (${focused}) f.focus({ preventScroll: true }); window.__moves.length = 0; const b = f.getBoundingClientRect(); return { y: Math.round(b.top + b.height / 2), on: document.activeElement === f }; })()`);
      assert.equal(r.on, focused, `${id}: ${focused ? "has" : "has not"} the focus`);
      return r.y;
    };
    const held = async (id, focused) => {
      const name = `${id}${focused ? ", focused" : ""}`;
      await swipe(150, await at(id, focused), 200);
      await sleep(600);
      assert.deepEqual(await app.run(`({ hash: location.hash, same: window.__same === true, there: !!document.getElementById("fields"), moves: window.__moves.length > 0, held: window.__moves.every(Boolean) })`), { hash, same: true, there: true, moves: true, held: true }, `${name}: the page is still this one`);
    };
    for (const id of ["f-checkbox", "f-radio", "f-button", "f-select", "f-empty"]) await held(id, true);
    for (const id of ["f-checkbox", "f-text", "f-textarea", "f-editable"]) await held(id, false);
    // Typed in, with words in it: the finger is its caret's, so no move is held, and a full Chrome may go Back on it. Told
    // before the finger lifts, and the touch then taken away, so it never does here.
    for (const id of ["f-text", "f-textarea", "f-editable"]) {
      const y = await at(id, true);
      await touch("touchStart", 150, y);
      for (let i = 1; i <= 5; i++) {
        await touch("touchMove", 150 + 20 * i, y);
        await sleep(16);
      }
      const moves = await app.run(`window.__moves.slice()`);
      await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
      assert.ok(moves.length > 0 && moves.every((x) => !x), `${id}, focused with words: left to the browser (${J(moves)})`);
      await sleep(600);
    }
  } finally {
    await app.close();
  }
});

test("the mark a held swipe draws is the app's own Back: a line in the pill's ink, never a filled shape", { skip }, async (ctx) => {
  const { app, touch, go } = await phoneApp(ctx);
  try {
    // From Model prices, so Back leads to a screen: over the list the pane itself follows the finger, with no mark.
    const title = (words) => `document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(words)}`;
    await app.run(`(location.hash = "#/settings/models/prices", true)`);
    await app.until(title("Model prices"), 20_000);
    await go({ project: null, screen: { kind: "settings-page", area: "vault" } }, title("Vault"));
    // How many listeners on the page may refuse a scroll, as the browser itself has them: none at rest, so a scroll waits
    // for nobody, and the swipe's own only from its finger to its end (`touchMoves.ts`; Android is a Chromium too).
    const refusing = async () => {
      const { result } = await app.send("Runtime.evaluate", { expression: "document" });
      return (await app.send("DOMDebugger.getEventListeners", { objectId: result.objectId })).listeners.filter((l) => l.type === "touchmove" && !l.passive).length;
    };
    assert.equal(await refusing(), 0, "at rest");
    await touch("touchStart", 6, 420);
    assert.equal(await refusing(), 1, "a finger at the edge");
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 6 + 17 * i, 420);
      await sleep(16);
    }
    await app.until(`!!document.querySelector('.u-swb[data-armed]')`, 5_000);
    // Past the mark's own change of colour as it arms.
    await sleep(400);
    const mark = await app.run(`(() => { const m = document.querySelector('.u-swb'), v = m.querySelector('svg'), c = getComputedStyle(v), r = v.getBoundingClientRect(); return { fill: c.fill, stroke: c.stroke, ink: getComputedStyle(m).color, line: parseFloat(c.strokeWidth), size: [Math.round(r.width), Math.round(r.height)], use: v.querySelector('use').getAttribute('href') }; })()`);
    assert.deepEqual({ fill: mark.fill, stroke: mark.stroke, line: mark.line, size: mark.size, use: mark.use }, { fill: "none", stroke: mark.ink, line: 2, size: [20, 20], use: "#i-back" }, J(mark));
    await touch("touchEnd");
    await app.until(`!document.querySelector('.u-swb[data-armed]')`, 5_000);
    assert.equal(await refusing(), 0, "let go");
  } finally {
    await app.close();
  }
});

test("on a tablet a swipe in from the edge, begun over the sidebar, draws the mark and moves no pane: let go short it stays, let go past the mark it goes Back", { skip }, async (ctx) => {
  const { app, touch, go } = await phoneApp(ctx, { width: 834, height: 1194 });
  try {
    const project = app.world.projects[0];
    const [a, b] = rows(app.hub, "thread").filter((x) => x.project === project && x.title && !x.parent && x.state !== "archived");
    assert.ok(a && b, "two threads of the project's");
    const thread = (x) => ({ project, screen: { kind: "thread", id: x.id } });
    const on = (x) => `location.hash.includes(${J(`/t/${x.id}`)}) && !!document.querySelector('.app.r27:not(.phn) > .th:not([data-parked])')`;
    // From the project's own page, so Back leads to what a phone draws under its pane: the one a tablet must not.
    await go({ project, screen: { kind: "none" } }, `!!document.querySelector('.app.r27:not(.phn) > .col') && !location.hash.includes('/t/')`);
    await go(thread(a), on(a));
    const now = () => app.run(`(() => { const s = document.querySelector('.app.r27'), m = document.querySelector('.u-swb:not([data-out])'); return { swb: s.dataset.swbActive ?? null, peek: s.dataset.swbPeek ?? null, x: Math.round(s.querySelector(':scope > .th:not([data-parked])').getBoundingClientRect().left), armed: m ? 'armed' in m.dataset : null, open: document.querySelectorAll('li[data-sw]').length }; })()`);
    const rest = await now();
    assert.ok(rest.x > 40, `the sidebar stands beside the thread, over the edge a swipe comes in from: ${J(rest)}`);
    /** A finger in from the edge to `dx`, held there. */
    const hold = async (dx) => {
      await touch("touchStart", 6, 597);
      for (let i = 1; i <= 10; i++) {
        await touch("touchMove", 6 + (dx * i) / 10, 597);
        await sleep(16);
      }
    };

    await hold(240);
    await app.until(`!!document.querySelector('.u-swb[data-armed]:not([data-out])')`, 5_000);
    assert.deepEqual(await now(), { ...rest, armed: true }, "held: the mark alone, armed; no pane moved, no list peeked, no row of the sidebar swiped");
    // Back to the edge before it is let go: nothing goes back.
    await touch("touchMove", 10, 597);
    await app.until(`!document.querySelector('.u-swb[data-armed]')`, 5_000);
    // Stood still there past the 80ms a flick's speed is read over.
    await sleep(120);
    await touch("touchMove", 9, 597);
    await touch("touchEnd");
    await app.until(`!document.querySelector('.u-swb')`, 5_000);
    assert.ok(await app.run(on(a)), "let go short: still on the thread");

    await go(thread(b), on(b));
    await hold(240);
    await app.until(`!!document.querySelector('.u-swb[data-armed]:not([data-out])')`, 5_000);
    await touch("touchEnd");
    await app.until(on(a), 5_000);
    assert.deepEqual(await now(), rest, "Back on the thread before it, nothing of the swipe left");
  } finally {
    await app.close();
  }
});
