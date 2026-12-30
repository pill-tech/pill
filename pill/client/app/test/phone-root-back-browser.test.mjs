// A phone's Back is bounded by its roots (waves/active #62368), in a real browser on the demo: no root draws a Back or
// takes an edge swipe whatever was opened before it, the browser's own history has nothing of the app behind one, a
// screen pushed from a root goes back the way it came and stops there, and a desktop and an iPad keep their sidebar's
// Back through every screen. `phone-root-back.test.mjs` holds the stack itself. Each test opens a demo of its own, so
// they run side by side.
//
//   CHROME=… node --test test/phone-root-back-browser.test.mjs      (needs target/release/pill-hub)

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BAR, assistantFaults, pobFaults, popoutFaults, wikiFaults } from "./phone-root-back-read.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const skip = !(existsSync(HUB) && process.env.CHROME) && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const P = (project, screen) => ({ project, screen });

/** The demo in a window under a finger (or a mouse), loaded at `hash`, with what the tests press and read. */
async function opened(t, { width = 390, height = 844, finger = true, hash = "#/", features = null, popout = false } = {}) {
  const { openApp } = await import("./browser.mjs");
  const { withHubEnv } = await import("./integrations-live-node.mjs");
  const start = () => openApp({ width, height, hover: !finger, signal: t.signal });
  const app = await (features ? withHubEnv({ PILL_HUB_FEATURES: features }, start) : start());
  if (finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) });
  }
  const project = app.world.projects[0];
  const threads = rows(app.hub, "thread").filter((t) => t.title && !t.parent && t.state !== "archived");
  const mine = threads.filter((t) => t.project === project);
  const other = threads.find((t) => t.project && t.project !== project);
  assert.ok(mine.length > 1 && other, "two threads of the project's and one of another's");
  const load = async (at) => {
    // The query is another each time, so the address is loaded, never only its hash changed.
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?${popout ? "popout=1&" : ""}at=${Date.now()}${at}` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 > :is(.col, .main, .th)') && __pill.the().status.caughtUp`, 30_000);
    if (finger) await app.until(`matchMedia('(pointer: coarse)').matches`, 5000);
  };
  await load(hash);
  const at = () => app.run(`location.hash`);
  const hashOf = (p) => app.run(`__pillRoute.hashOf(${J(p)})`);
  /** Goes to `p` and waits for its address, any step through the history landed, and its first drawing. */
  const go = async (p) => {
    const want = await hashOf(p);
    await app.run(`(__pill.go(${J(p)}), true)`);
    await app.until(`location.hash === ${J(want)}`, 10_000);
    await sleep(250);
  };
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  const swipe = async () => {
    await touch("touchStart", 6, 420);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 6 + 20 * i, 420);
      await sleep(16);
    }
    await touch("touchEnd");
  };
  /** The ways out drawn in a head: a trail's crumbs, and any Back (there is none). */
  const backs = () => app.run(`[...document.querySelectorAll('.app.r27 :is(button, a):is([aria-label^="Back"], .u-cr-a)')].filter((b) => b.checkVisibility()).map((b) => b.getAttribute('aria-label') ?? b.textContent.trim())`);
  /** Where the browser itself stands in the tab's history. */
  const index = async () => (await app.send("Page.getNavigationHistory", {})).currentIndex;
  const wait = (want, why) => app.until(`location.hash === ${J(want)}`, 5000).catch(async () => assert.fail(`${why}: at ${await at()}, not ${want}`));
  return { app, project, A: P(project, { kind: "thread", id: mine[0].id }), B: P(project, { kind: "thread", id: mine[1].id }), X: P(other.project, { kind: "thread", id: other.id }), load, at, hashOf, go, swipe, backs, index, wait };
}

const roots = (project) => ({
  "Home": P(null, { kind: "none" }),
  "a project's list": P(project, { kind: "none" }),
  "the Inbox": P(null, { kind: "needs" }),
  "a project's Inbox": P(project, { kind: "needs" }),
  "Home's Overview": P(null, { kind: "overview" }),
  "the Assistant": P(null, { kind: "assistant" }),
  "Home's Routines": P(null, { kind: "runs" }),
  "Files": P(null, { kind: "files" }),
  "Usage": P(null, { kind: "usage" }),
  "Home's Views": P(null, { kind: "views" }),
  "Settings": P(null, { kind: "settings-page" }),
});

describe("a phone's roots", { concurrency: 3 }, () => {
  test("each root, opened from two threads deep: no Back, an edge swipe stays, nothing of the app behind it in the browser", { skip }, async (t) => {
    const { app, project, A, X, go, swipe, backs, index, at, hashOf } = await opened(t);
    try {
      const first = await index();
      for (const [name, root] of Object.entries(roots(project))) {
        await go(A);
        await go(X);
        assert.equal(await index(), first + 2, `${name}: two screens on`);
        await go(root);
        assert.equal(await index(), first, `${name}: the browser is back on the stack's first entry`);
        // A project's own Inbox stands under the project; nothing stands above the rest.
        assert.deepEqual(await backs(), root.project && root.screen.kind !== "none" ? ["Cobalt"] : [], `${name}: no Back`);
        await swipe();
        await sleep(350);
        assert.equal(await at(), await hashOf(root), `${name}: an edge swipe stays`);
        assert.equal(await app.run(`!!document.querySelector('.u-swb:not([data-out]), .app.r27[data-swb-active]')`), false, `${name}: nor shows itself`);
        assert.equal(await app.run(`__pill.nav.back()`), false, `${name}: Android's Back is the device's`);
      }
    } finally {
      await app.close();
    }
  });

  test("the dock and More, pressed: every switch writes over the one entry; every root's title stands on the 16px edge", { skip }, async (t) => {
    const { app, index, wait } = await opened(t);
    try {
      const first = await index();
      const title = `(() => { const h = [...document.querySelectorAll('.app.r27 > .main h1')].find((e) => e.checkVisibility()); const r = document.createRange(); r.selectNodeContents(h); const b = r.getBoundingClientRect(); return { text: h.textContent.trim(), left: Math.round(b.left), mid: Math.round((b.top + b.bottom) / 2), size: getComputedStyle(h).fontSize }; })()`;
      const tab = (name) => app.run(`(document.querySelector('.u-dock-b[data-tab=${name}]').click(), true)`);
      const seen = [];
      for (const [row, hash] of [["Overview", "#/overview"], ["Usage", "#/usage"], ["Routines", "#/runs"], ["Views", "#/views"], ["Settings", "#/settings"]]) {
        await tab("needs");
        await wait("#/inbox", "the dock's Inbox");
        await tab("more");
        const ROW = `[...document.querySelectorAll('.u-more .u-more-b')].find((b) => b.innerText.trim().split('\\n')[0] === ${J(row)})`;
        await app.until(`!!(${ROW})`, 5000);
        await sleep(300);
        await app.run(`((${ROW}).click(), true)`);
        await wait(hash, `More's ${row}`);
        await app.until(`!document.querySelector('.u-more .u-more-b') && !!document.querySelector('.app.r27 > .main h1')`, 5000);
        await sleep(300);
        seen.push({ row, ...(await app.run(title)) });
        assert.equal(await index(), first, `${row}: no entry of its own`);
      }
      assert.ok(seen.every((s) => s.left === 16), J(seen));
      const usage = seen.find((s) => s.row === "Usage");
      const overview = seen.find((s) => s.row === "Overview");
      assert.ok(Math.abs(overview.mid - usage.mid) <= 1 && overview.size === usage.size, `Overview's title as the other roots': ${J(seen)}`);
      await tab("home");
      await wait("#/", "the dock's Home");
      assert.equal(await index(), first);
    } finally {
      await app.close();
    }
  });

  test("Inbox, an ask, its thread: Back, Back, and stop; Home, a thread found elsewhere: Back, and stop", { skip }, async (t) => {
    const { app, A, X, go, swipe, backs, wait, at } = await opened(t);
    try {
      const ask = rows(app.hub, "ask").find((a) => a.state === "open" || a.state === "waiting") ?? rows(app.hub, "ask")[0];
      assert.ok(ask, "an ask in the demo");
      const INBOX = P(null, { kind: "needs" });
      const ASK = P(null, { kind: "needs", ask: ask.id });
      await go(INBOX);
      await go(ASK);
      const askAt = await at();
      await go(A);
      const up = await backs();
      assert.ok(up.length >= 1 && !up.some((b) => /^Back/.test(b)), `the thread's trail, and no Back: ${J(up)}`);
      await swipe();
      await wait(askAt, "a swipe back from the thread");
      await sleep(400);
      await swipe();
      await wait("#/inbox", "a swipe back from the ask");
      await sleep(400);
      assert.deepEqual(await backs(), []);
      await swipe();
      await sleep(400);
      assert.equal(await at(), "#/inbox", "and stop");

      await go(P(null, { kind: "none" }));
      await app.run(`(__pill.go(${J(X)}, { via: "jump" }), true)`);
      await app.until(`location.hash.includes(${J(X.screen.id)}) && !!document.querySelector('.th .thh .u-cr-it[data-parent]>.u-cr-a')`, 10_000);
      await sleep(400);
      await swipe();
      await wait("#/", "a swipe back from the thread");
      await sleep(400);
      await swipe();
      await sleep(400);
      assert.equal(await at(), "#/", "and stop");
    } finally {
      await app.close();
    }
  });

  test("a project's own screens are pushed from its list, each with a Back; opened cold, Back climbs to the list and stops", { skip }, async (t) => {
    const { app, project, A, load, go, backs, wait, hashOf, at } = await opened(t);
    try {
      const list = await hashOf(P(project, { kind: "none" }));
      for (const kind of ["overview", "runs", "wiki", "views", "roles"]) {
        await go(P(project, { kind: "none" }));
        await go(P(project, { kind }));
        assert.equal((await backs()).length, 1, `${kind}: one Back, ${J(await backs())}`);
        assert.equal(await app.run(`__pill.nav.back()`), true);
        await wait(list, `Back from the project's ${kind}`);
      }
      await load(await hashOf(A));
      assert.equal(await app.run(`__pill.nav.back()`), true, "a notification's thread");
      await wait(list, "up to its project");
      await sleep(300);
      assert.deepEqual([await backs(), await app.run(`__pill.nav.back()`), await at()], [[], false, list]);
    } finally {
      await app.close();
    }
  });

  test("the Terminal, opened from More with no dock under it: Home in its trail; the system's Back and an edge swipe go to the root it was opened from; cold, each to Home", { skip }, async (t) => {
    const { app, go, load, wait, backs, swipe } = await opened(t, { features: "terminal" });
    try {
      const TERM = P(null, { kind: "terminal" });
      const up = `!!document.querySelector('.tm-host .u-cr-it[data-parent]>.u-cr-a')?.checkVisibility()`;
      const press = () => app.run(`(document.querySelector('.tm-host .u-cr-it[data-parent]>.u-cr-a').click(), true)`);
      for (const how of ["Back", "a swipe"]) {
        await go(P(null, { kind: "usage" }));
        await go(TERM);
        await app.until(up, 15_000);
        assert.equal(await app.run(`!!document.querySelector('.u-dock')?.checkVisibility()`), false, "no dock");
        await sleep(400);
        await (how === "a swipe" ? swipe() : app.run("(history.back(), true)"));
        await wait("#/usage", how);
        await sleep(400);
        assert.deepEqual([await backs(), await app.run(`__pill.nav.back()`)], [[], false], "then the root");
      }
      for (const how of ["its trail", "a swipe", "Android's Back"]) {
        await load("#/terminal");
        await app.until(up, 15_000);
        await sleep(400);
        if (how === "a swipe") await swipe();
        else if (how === "its trail") await press();
        else assert.equal(await app.run(`__pill.nav.back()`), true, "never out of the app");
        await wait("#/", `opened cold, ${how}`);
        await sleep(400);
        assert.equal(await app.run(`!!document.querySelector('.u-dock')?.checkVisibility()`), true, `${how}: Home, with its dock`);
        assert.equal(await app.run(`__pill.nav.back()`), false, `${how}: and stop`);
      }
    } finally {
      await app.close();
    }
  });

  test("a file link to a machine Files does not list: back on the thread it was pressed in, said why; opened cold, a machine it has", { skip }, async (t) => {
    const { app, project, A, go, load, backs, wait, hashOf, at, index } = await opened(t);
    try {
      const FILE = P(null, { kind: "files", node: "nod_01MAKGONE00000000000000000", path: "/srv/work/notes.md" });
      const DEEPER = P(null, { kind: "files", node: FILE.screen.node, path: "/srv/work/old/plan.md" });
      const press = (...places) => app.run(`(${J(places)}.forEach((p) => __pill.go(p)), true)`);
      const [list, thread] = [await hashOf(P(project, { kind: "none" })), await hashOf(A)];
      const said = `[...document.querySelectorAll('.u-toast-item')].map((e) => e.textContent).join(' | ')`;
      // One link, then a file opened from another on that machine: over both, to the thread.
      for (const [places, name] of [[[FILE], "notes.md"], [[FILE, DEEPER], "plan.md"]]) {
        await go(P(project, { kind: "none" }));
        const first = await index();
        await go(A);
        await press(...places);
        await app.until(`(${said}).includes(${J(`Machine not available. ${name} not opened.`)})`, 10_000).catch(async (e) => assert.fail(`${e.message}: ${await at()}, said ${J(await app.run(said))}`));
        await wait(thread, "back on the thread");
        await sleep(300);
        assert.equal(await index(), first + 1, "on the thread's own entry");
        assert.equal((await backs()).length, 1);
        assert.equal(await app.run(`__pill.nav.back()`), true);
        await wait(list, "and Back from it goes where it did");
      }
      // Come back to by a Back the browser is slow to land: Files, put up at once, asks what is behind once it has.
      await go(P(project, { kind: "none" }));
      await go(A);
      await app.run(`(window.__go = history.go, history.go = (n) => void setTimeout(() => window.__go.call(history, n), 300), true)`);
      const before = await index();
      await press(FILE, P(project, { kind: "roles" }));
      await sleep(300);
      assert.equal(await app.run(`__pill.nav.back()`), true, "from the project's Roles");
      await wait(thread, "back on the thread, once the step landed");
      await app.until(`(${said}).includes("Machine not available. notes.md not opened.")`, 5000);
      await sleep(700);
      assert.deepEqual([await at(), await index()], [thread, before], "on its own entry");
      assert.equal(await app.run(`(history.go = window.__go, __pill.nav.back())`), true);
      await wait(list, "and Back from it goes where it did");
      await load(await hashOf(FILE));
      await app.until(`location.hash.startsWith('#/files/nod_') && !location.hash.includes(${J(FILE.screen.node)})`, 10_000).catch(async (e) => assert.fail(`${e.message}: ${await at()}`));
      await sleep(300);
      assert.deepEqual([await backs(), await app.run(`__pill.nav.back()`)], [[], false], "a machine's root");
    } finally {
      await app.close();
    }
  });

  test("the Assistant's bar and a project's Wiki's on a phone, either way round: on the other bars' edges", { skip }, async (t) => {
    const { app, project, go } = await opened(t);
    try {
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await go(P(null, { kind: "assistant" }));
        await app.until(`!!document.querySelector('.asx .amh .amm .u-mp-chip') && !!document.querySelector('.asx .amh .atabs')`, 10_000);
        assert.deepEqual(assistantFaults(await app.run(BAR)), [], `the Assistant, ${dir}`);
        await go(P(project, { kind: "views" }));
        const views = await app.run(BAR);
        await go(P(project, { kind: "wiki" }));
        await app.until(`!!document.querySelector('.wk .wk-bar .wk-new') && !!document.querySelector('.wk .wk-search')`, 10_000);
        assert.deepEqual(wikiFaults(await app.run(BAR), views), [], `the Wiki, ${dir}`);
      }
      await app.run(`(document.documentElement.dir = 'ltr', document.querySelector('.wk .wk-bar .wk-new').click(), true)`);
      await app.until(`document.querySelector('.wk .wk-bar .wk-pushn')?.textContent === 'New doc'`, 10_000);
      assert.deepEqual(await app.run(`(() => { const h = document.querySelector('.wk .wk-bar .wk-pushn'); let after = h, tools = 0; while ((after = after.nextElementSibling)) if (after.checkVisibility()) tools++; return [tools, innerWidth - h.getBoundingClientRect().right, getComputedStyle(h).paddingInlineEnd]; })()`), [0, 0, "16px"], "with no tool after it, its name keeps the gutter");
    } finally {
      await app.close();
    }
  });

  test("a pop-out 480px wide, with no dock: every root gone on to from its thread leads back to it; the first screen has no trail", { skip }, async (t) => {
    const { app, project, A, load, go, backs, wait, hashOf } = await opened(t, { width: 480, height: 800, finger: false, popout: true });
    try {
      const thread = await hashOf(A);
      await load(thread);
      const called = rows(app.hub, "project").find((p) => p.id === project).name;
      const title = rows(app.hub, "thread").find((t) => t.id === A.screen.id).title.trim();
      // The list of projects may come just after the rest has caught up, and its name in the bar with it.
      const named = () => app.until(`!!document.querySelector('.pob .pob-prj')`, 10_000);
      await named();
      const inThread = await app.run(BAR);
      assert.deepEqual([pobFaults(inThread), inThread.pob.toks.length, inThread.pob.projects], [[], 2, [called]], "a thread's window: what it is and its project");
      assert.deepEqual(await app.run(`(() => { const a = document.querySelector('.app.r27'); return [a.classList.contains('popout'), a.classList.contains('phn'), !!document.querySelector('.u-dock')]; })()`), [true, true, false]);
      for (const [name, root] of Object.entries(roots(project))) {
        await go(A);
        await go(root);
        await app.until(`!!document.querySelector('.app.r27 > .main h1')?.checkVisibility()`, 10_000).catch(() => assert.fail(`${name}: an empty window`));
        const names = await backs();
        assert.deepEqual(names, [title], `${name}: under the screen the window was opened on, and that alone`);
        const m = await app.run(`(() => { const a = document.querySelector('.app.r27'), b = [...a.querySelectorAll('nav.u-cr .u-cr-a')].find((e) => e.checkVisibility()), r = b.getBoundingClientRect(), s = b.querySelector('.u-cr-l').getBoundingClientRect(); return { bar: document.querySelector('.pob').getBoundingClientRect().height, foot: getComputedStyle(a).paddingBottom, wide: document.documentElement.scrollWidth - innerWidth, box: [Math.round(r.width), Math.round(r.height)], left: r.left, glyph: s.left }; })()`);
        assert.equal(m.bar, 36, `${name}: the window's bar at its full height`);
        assert.equal(m.foot, "0px", `${name}: no room kept for a dock`);
        assert.ok(m.wide <= 0 && m.left >= 0 && m.box[0] >= 32 && m.box[1] >= 32, `${name}: ${J(m)}`);
        // One bar for them all: a root's title after its trail, the window's bar naming no project its page names (the Inbox's pill does).
        assert.deepEqual(popoutFaults(await app.run(BAR)), [], name);
        if (name === "a project's list") {
          assert.equal(await app.run(`document.querySelector('.app.r27 > .main h1').textContent.trim()`), called, "the page's own title says it");
          const line = async (top) => (await app.run(`(document.querySelector('.app.r27 > .main').scrollTop = ${top}, true)`), await sleep(400), (await app.run(BAR)).line);
          assert.deepEqual([await line(200), await line(0)], [true, false], "its bar's line, only with something under it");
        }
        await app.run(`([...document.querySelectorAll('.app.r27 nav.u-cr .u-cr-a')].find((e) => e.checkVisibility()).click(), true)`);
        await wait(thread, `${name}: its trail`);
        await sleep(250);
      }
      // A project's icon in the window's bar, whichever kind it is: a picture, a glyph, its letter, a capsule.
      const { cmd } = await import("./deliverables-seed.mjs");
      const KIND = `(() => { const i = document.querySelector('.pob .pob-pi'); return !i ? null : i.matches('.cap') ? 'capsule' : i.matches('.ltr') ? 'letter' : i.matches('img') ? 'picture' : 'glyph'; })()`;
      const kinds = new Set();
      for (const p of rows(app.hub, "project").filter((p) => app.world.projects.includes(p.id))) {
        const want = p.icon?.kind ?? "letter";
        await go(P(p.id, { kind: "wiki" }));
        await app.until(`${KIND} === ${J(want)}`, 10_000);
        assert.deepEqual(pobFaults(await app.run(BAR)), [], `${p.name}: ${want}`);
        kinds.add(want);
      }
      assert.deepEqual([...kinds].sort(), ["glyph", "letter", "picture"]);
      cmd(app.hub, "project.set_icon", { project, icon: { kind: "glyph", glyph: "capsule_butter" } });
      await go(P(project, { kind: "wiki" }));
      await app.until(`${KIND} === 'capsule'`, 10_000);
      assert.deepEqual(pobFaults(await app.run(BAR)), [], "a capsule");
      // As wide as a thread's own window opens: the same flat pills, and the project's page names it once there too.
      await app.send("Emulation.setDeviceMetricsOverride", { width: 880, height: 800, deviceScaleFactor: 0, mobile: false });
      await load(thread);
      await named();
      const open = await app.run(BAR);
      assert.deepEqual([await app.run(`document.querySelector('.app.r27').classList.contains('phn')`), pobFaults(open, { wide: true }), open.pob.toks.length, open.pob.projects], [false, [], 2, [called]], "a wide window");
      await go(P(project, { kind: "none" }));
      assert.deepEqual((await app.run(BAR)).pob.projects, [], "the project's own page, wide");
      // Wide, a root leads back there too: the Inbox's list and Home are other screens than a phone's.
      for (const root of [P(null, { kind: "needs" }), P(project, { kind: "needs" }), P(null, { kind: "none" }), P(null, { kind: "usage" }), P(null, { kind: "settings-page" })]) {
        await go(A);
        await go(root);
        await app.until(`!!document.querySelector('.app.r27 > :is(.main, .th) h1')?.checkVisibility()`, 10_000);
        await sleep(300);
        assert.deepEqual(await backs(), [title], `wide, ${J(root)}: under the screen the window was opened on`);
        await app.run(`([...document.querySelectorAll('.app.r27 nav.u-cr .u-cr-a')].find((e) => e.checkVisibility()).click(), true)`);
        await wait(thread, `wide, ${J(root)}: its trail`);
      }
      await app.send("Emulation.setDeviceMetricsOverride", { width: 480, height: 800, deviceScaleFactor: 0, mobile: true });
      // Opened on a root, or gone up to one with nothing behind: no trail, and never a blank window.
      for (const root of [P(null, { kind: "needs" }), P(null, { kind: "settings-page" }), P(project, { kind: "none" }), P(null, { kind: "none" })]) {
        await load(await hashOf(root));
        await app.until(`!!document.querySelector('.app.r27 > .main h1')?.checkVisibility()`, 10_000);
        assert.deepEqual([await backs(), await app.run(`__pill.nav.back()`)], [[], false], J(root));
      }
    } finally {
      await app.close();
    }
  });

  for (const [name, width, height, finger] of [["an iPad", 834, 1194, true], ["a desktop", 1440, 900, false]]) {
    test(`${name}: the browser's Back takes every screen in turn, roots too, and Forward goes on again; no Back in the sidebar`, { skip }, async (t) => {
      const { app, project, A, go, index, wait, hashOf } = await opened(t, { width, height, finger });
      try {
        const walk = [P(project, { kind: "none" }), A, P(null, { kind: "needs" }), P(null, { kind: "usage" }), P(project, { kind: "wiki" }), P(null, { kind: "views" })];
        const first = await index();
        for (const p of walk) await go(p);
        assert.equal(await index(), first + walk.length, "an entry each");
        const BACK = `document.querySelector('.app.r27:not(.phn) > .sh [aria-label^="Back"]')`;
        for (const p of [P(null, { kind: "none" }), ...walk].reverse().slice(1)) {
          assert.equal(await app.run(`!!${BACK}`), false, "the sidebar has no Back");
          await app.run(`(history.back(), true)`);
          await wait(await hashOf(p), "Back");
          await sleep(250);
        }
        await app.run(`(history.forward(), true)`);
        await wait(await hashOf(walk[0]), "Forward");
        // A file link to a machine Files does not list: another machine, the thread still behind it.
        await go(A);
        await app.run(`(__pill.go(${J(P(null, { kind: "files", node: "nod_01MAKGONE00000000000000000", path: "/srv/notes.md" }))}), true)`);
        await app.until(`location.hash.startsWith('#/files/nod_') && !location.hash.includes('GONE')`, 10_000);
        await sleep(300);
        await app.run(`(history.back(), true)`);
        await wait(await hashOf(A), "Back to the thread");
      } finally {
        await app.close();
      }
    });
  }
});
