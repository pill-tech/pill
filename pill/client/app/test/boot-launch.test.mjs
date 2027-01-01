// A launch, watched on the built app: until its first screen is drawn the page asks for nothing but that screen's own
// files (chunks.ts); the rest of the app follows by itself, a part at a time, once the launch is over and never while the
// member types; what stands on the first screen is there as it is first drawn, however late the rest comes; and what the
// member reaches for before it is in (a menu, Go to file, Search) opens as it lands. The files' count and size are
// boot-budget.test.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, rows } from "./browser.mjs";
import { cmd, seedDeliverables } from "./deliverables-seed.mjs";
import { load } from "./ts.mjs";
import { bootGraph } from "../tools/boot-graph.mjs";

const DIST = resolve(dirname(fileURLToPath(import.meta.url)), "../dist");
const J = JSON.stringify;
const { LAUNCH_MS, QUIET_MS } = await load("shell/ahead");

/**
 * Put in before the page's own scripts: when the frame's first pane is drawn (`first`), what the pane was then, whether
 * an empty one ever stood there, when each key went down (`keys`), and when words last went in (`typed`). `ASKED`: each
 * script asked for with when it was.
 */
const WATCH = `(() => {
  const w = (window.__launch = { first: 0, pane: '', empty: false, keys: [], typed: 0 });
  addEventListener('keydown', () => w.keys.push(performance.now()), true);
  addEventListener('input', () => (w.typed = performance.now()), true);
  const look = () => {
    const pane = document.querySelector('.scr.app > :is(.th.pane, .main)');
    if (pane && !pane.childElementCount) w.empty = true;
    if (!w.first && pane?.childElementCount) (w.first = performance.now()), (w.pane = pane.className);
  };
  new MutationObserver(look).observe(document, { childList: true, subtree: true });
})()`;
const ASKED = `performance.getEntriesByType('resource').filter((e) => /\\/assets\\/[^/]+\\.(?:js|css)$/.test(e.name)).map((e) => ({ file: 'assets/' + e.name.split('/').pop(), at: e.startTime }))`;

/** The composer's sync (`composerSync.ts`), and both parts of it a hub may offer. */
const SYNC = /\/composerSync-/;
const SYNCED = ["synced_drafts", "synced_snippets"];
const HUB_ENV = process.env.PILL_DEMO_HUB_ENV;
/** `PILL_HUB_FEATURES`: what this run's own settings name, then `more`. */
const features = (...more) => [HUB_ENV && JSON.parse(HUB_ENV).PILL_HUB_FEATURES, ...more].filter(Boolean).join(",");
/** The app on a hub told `more` features by name, whatever its track offers. */
async function openOffering(more, o) {
  process.env.PILL_DEMO_HUB_ENV = J({ ...(HUB_ENV ? JSON.parse(HUB_ENV) : {}), PILL_HUB_FEATURES: features(...more) });
  try {
    return await openApp(o);
  } finally {
    if (HUB_ENV === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = HUB_ENV;
  }
}

test("the first screen waits for its own files alone; the rest comes after it, by itself", { timeout: 180_000 }, async (t) => {
  const boot = new Set([...bootGraph(DIST).js, ...bootGraph(DIST).css].map((f) => f.file));
  const app = await openApp({ signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
    const launch = async (hash, ready) => {
      await app.run(`(window.__old = true, location.hash = ${J(hash)}, location.reload(), true)`).catch(() => {});
      await app.until(`!window.__old && ${ready}`, 30_000);
      // What every later screen shares has come too, asked for by nobody.
      await app.until(`${ASKED}.some((r) => /\\/frame-/.test(r.file))`, 20_000);
      return { ...(await app.run("window.__launch")), asked: await app.run(ASKED) };
    };

    const home = await launch("#/", "!!document.querySelector('.home-th .cmp [contenteditable]')");
    // The sync worker is the line's; Markdown's renderer (`@pierre/words/html`) is asked for as the app starts, beside
    // the first screen and never waited for (`loadWords`, main.tsx).
    const early = home.asked.filter((r) => r.at < home.first && !boot.has(r.file) && !/\/(?:worker|html)-/.test(r.file));
    assert.deepEqual(early, [], `asked for before Home was drawn at ${Math.round(home.first)} ms`);
    assert.ok(home.asked.some((r) => /\/thread-/.test(r.file) && r.at > home.first), "the thread pane follows by itself");
    // One script at a time: the frame's is asked for once the thread's is read, never in one go.
    const [pane, frame] = await app.run(`['thread', 'frame'].map((n) => performance.getEntriesByType('resource').find((e) => e.name.includes('/assets/' + n + '-') && e.name.endsWith('.js'))).map((e) => ({ from: e.startTime, to: e.responseEnd }))`);
    assert.ok(frame.from >= pane.to, `the frame's script asked for at ${Math.round(frame.from)} ms, the thread's in at ${Math.round(pane.to)}`);

    const id = await app.run(`(__pill.the().list({ kind: 'thread', limit: 1 }) ?? [])[0] ?? __pill.the().list({ kind: 'thread' })?.[0]`);
    assert.ok(id, "the demo has a thread");
    const thread = await launch(`#/t/${id}`, "!!document.querySelector('.th.pane #th-title')");
    assert.match(thread.pane, /\bth\b.*\bpane\b/, "drawn first with its pane");
    assert.equal(thread.empty, false, "never an empty pane first");

    // Sheets that came late stand at their rank, so a rule never wins by arriving last.
    const ranks = await app.run(`[...document.querySelectorAll('link[rel="stylesheet"]')].map((l) => Number(/\\/s(\\d\\d)-/.exec(l.href)?.[1] ?? 100))`);
    assert.ok(ranks.length > 12, `the late sheets are in: ${J(ranks)}`);
    assert.deepEqual(ranks, [...ranks].sort((a, b) => a - b));

    // ⌘K as the first screen is drawn, Search not here yet: it opens as it lands.
    await app.run(`(window.__old = true, location.hash = '#/', location.reload(), true)`).catch(() => {});
    await app.until("!window.__old && !!document.querySelector('.home-th .cmp [contenteditable]')", 30_000);
    await app.run("(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', code: 'KeyK', ctrlKey: true, bubbles: true, cancelable: true })), true)");
    await app.until("!!document.querySelector('.srw, .srp')", 15_000);
  } finally {
    await app.close();
  }
});

/**
 * Put in before the page's own scripts: what stands in the frame it first paints (`first`), and on every frame after
 * whether a phone's rail showed its Files button (`files`).
 */
const FIRST_PAINT = `(() => {
  const w = (window.__paint = { at: 0, files: 0, frames: 0 });
  const shows = (e) => !!e && getComputedStyle(e).display !== 'none' && e.getBoundingClientRect().width > 0;
  const frame = () => {
    const drawn = !!document.querySelector('.scr.app')?.childElementCount;
    if (drawn) {
      w.frames++;
      if (shows(document.querySelector('.rail .fxr'))) w.files++;
      if (!w.at) {
        w.at = performance.now();
        w.guide = shows(document.querySelector('.onbw .onb'));
        w.panes = [...document.querySelectorAll('.app.r27>.th.pane')].filter(shows).map((e) => Math.round(e.getBoundingClientRect().width));
        w.pill = shows(document.querySelector('.map'));
        w.rail = shows(document.querySelector('.rail'));
      }
    }
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
})()`;

test("the first screen is whole as it is first drawn, with the rest of the app held back: the setup guide, a split, the floating thread, a phone's rail", { timeout: 240_000 }, async (t) => {
  const graph = bootGraph(DIST);
  const boot = new Set([...graph.js, ...graph.css].map((f) => f.file.split("/").pop()));
  const app = await openApp({ signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: FIRST_PAINT });
    const [one, two] = app.world.threads.map((id) => rows(app.hub, "thread").find((t) => t.id === id)).map((t) => ({ id: t.id, project: t.project ?? null }));
    assert.ok(one && two, "the demo has two threads");
    // Every script and sheet the first load does not link comes a second and a half late, until `slow` is over.
    let held = [];
    let slow = true;
    app.on("Fetch.requestPaused", ({ requestId, request }) => {
      const file = request.url.split("/").pop();
      const late = /\.(?:js|css)$/.test(file) && !boot.has(file) && !/^(?:worker|html)-/.test(file);
      if (late) held.push(file);
      setTimeout(() => app.send("Fetch.continueRequest", { requestId }).catch(() => {}), late && slow ? 1500 : 0);
    });
    await app.send("Network.enable");
    await app.send("Network.setCacheDisabled", { cacheDisabled: true });
    await app.send("Fetch.enable", { patterns: [{ urlPattern: "*/assets/*" }] });
    const launch = async (hash, kept = {}) => {
      held = [];
      await app.run(`(sessionStorage.removeItem('pill.split.v1'), sessionStorage.removeItem('pill.minipill.v1'), Object.entries(${J(kept)}).forEach(([k, v]) => sessionStorage.setItem(k, JSON.stringify(v))), window.__old = true, location.hash = ${J(hash)}, setTimeout(() => location.reload(), 0), true)`).catch(() => {});
      await app.until("!window.__old && window.__paint?.at > 0", 40_000);
      const seen = await app.run("({ ...window.__paint })");
      return { ...seen, held: [...held] };
    };

    const guide = await launch("#/onboarding");
    const split = await launch(one.project ? `#/p/${one.project}/t/${one.id}` : `#/t/${one.id}`, { "pill.split.v1": { open: true, secondary: two } });
    const pill = await launch("#/", { "pill.minipill.v1": one });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    const phone = await launch("#/");
    // Watched until everything is in: no Files button before the late sheets come, and none of them brings it back. Held
    // back up to the frame's script and every sheet asked for by then. What is left is asked for one part after another
    // (ahead.ts), some fifty of them: held back too, they take over a minute, and longer with each screen the app gains.
    await app.until("performance.getEntriesByType('resource').some((e) => /\\/assets\\/frame-[^/]+\\.js$/.test(e.name))", 30_000);
    const sheets = [...new Set(held.filter((f) => /^s\d\d-.*\.css$/.test(f)))];
    assert.ok(sheets.length > 12, `the late sheets were held back: ${J(sheets)}`);
    await app.until(`((links) => ${J(sheets)}.every((f) => links.some((l) => l.sheet && l.href.endsWith('/' + f))))([...document.querySelectorAll('link[rel="stylesheet"]')])`, 30_000);
    const styled = await app.run("({ ...window.__paint })");
    assert.ok(styled.frames > 20, `${styled.frames} frames watched before they were in`);
    slow = false;
    await app.until("__pill?.whole === true", 60_000);
    // Counted from here: the last parts' sheets are in only now.
    const whole = await app.run("window.__paint.frames");
    await app.until(`window.__paint.frames > ${whole + 20}`, 10_000);
    const over = await app.run("({ ...window.__paint })");
    assert.deepEqual(
      {
        "the guide, never Home alone": guide.guide,
        "a split's two panes, each at its own width": split.panes.length === 2 && Math.abs(split.panes[0] - split.panes[1]) < 40,
        "the floating thread": pill.pill,
        "a phone's rail": phone.rail,
        "frames with a Files button on it": over.files,
      },
      { "the guide, never Home alone": true, "a split's two panes, each at its own width": true, "the floating thread": true, "a phone's rail": true, "frames with a Files button on it": 0 },
      J({ guide, split, pill, phone, over }),
    );
  } finally {
    await app.close();
  }
});

test("as the member has it (no test hooks): nothing more while the launch is on or while they type; a right click and ⌘P before the rest is in open as they land", { timeout: 240_000 }, async (t) => {
  const graph = bootGraph(DIST);
  const boot = new Set([...graph.js, ...graph.css].map((f) => f.file));
  const app = await openOffering(SYNCED, { signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "delete globalThis.__PILL_TEST__" });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
    const launch = async () => {
      await app.run("(window.__old = true, location.hash = '#/', setTimeout(() => location.reload(), 0), true)").catch(() => {});
      await app.until("!window.__old && !!document.querySelector('.home-th .cmp [contenteditable]')", 30_000);
    };
    const late = async () => (await app.run(ASKED)).filter((r) => !boot.has(r.file) && !/\/(?:worker|html)-/.test(r.file));
    const at = (sel) => app.run(`(() => { const r = document.querySelector(${J(sel)})?.getBoundingClientRect(); return r && { x: r.left + Math.min(60, r.width / 2), y: r.top + r.height / 2 }; })()`);
    const mouse = (type, p, o = {}) => app.send("Input.dispatchMouseEvent", { type, ...p, ...o });

    await launch();
    const words = await at(".home-th .cmp [contenteditable]");
    await mouse("mousePressed", words, { button: "left", clickCount: 1 });
    await mouse("mouseReleased", words, { button: "left", clickCount: 1 });
    // Typed until a key lands a second past the launch's own wait, by the page's clock, then no more: the next part waits
    // on typing for so long only (`QUIET_MOST`), which a set count of keys could outlast on a slow run. The key's own time,
    // not the time now: a slow run may be past it with its last key still short of it.
    do {
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "a", code: "KeyA", text: "a", windowsVirtualKeyCode: 65 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
      await new Promise((r) => setTimeout(r, 100));
    } while (await app.run(`window.__launch.keys.at(-1) <= window.__launch.first + ${LAUNCH_MS + 1000}`));
    await app.until(`${ASKED}.some((r) => /\\/frame-/.test(r.file))`, 20_000);
    // By the page's own clock: nothing asked for while the launch is on, nor with a key just pressed, and the sync first. A
    // slow run may leave a pause between two keys as long as the one a part waits for (`QUIET_MS`, to the millisecond), or
    // one before the first key: a part that came then is right.
    const { first, keys } = await app.run("window.__launch");
    const key = keys.at(-1);
    const came = await late();
    const under = came.filter((r) => r.at <= first + LAUNCH_MS || (r.at <= key && r.at - (keys.findLast((k) => k <= r.at) ?? -Infinity) < QUIET_MS - 1));
    assert.ok(key > first + LAUNCH_MS, `typed past the launch: the last key at ${Math.round(key)} ms, the first screen drawn at ${Math.round(first)}`);
    assert.deepEqual(under, [], `typing asks for nothing, and nothing comes under it: the last key at ${Math.round(key)} ms`);
    assert.match(came[0].file, SYNC, "the composer's sync waited too, and is the first to come");

    await launch();
    await app.until("!!document.querySelector('.col li.trw .row, .home-th li.swr')", 10_000);
    const row = await at(".col li.trw .row, .home-th li.swr");
    await mouse("mouseMoved", row);
    await mouse("mousePressed", row, { button: "right", buttons: 2, clickCount: 1 });
    await mouse("mouseReleased", row, { button: "right", clickCount: 1 });
    await app.until("!!document.querySelector('.cxm')", 15_000);

    await launch();
    await app.run("(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', code: 'KeyP', ctrlKey: true, bubbles: true, cancelable: true })), true)");
    await app.until("!!document.querySelector('.fx-goto, .fx-gw [role=dialog]')", 15_000);
  } finally {
    await app.close();
  }
});

test("the composer's sync (no test hooks): never asked for where the hub offers no part of it; where it does, first of all that comes after the launch, with the words typed before it carried", { timeout: 240_000 }, async (t) => {
  const app = await openOffering(SYNCED.map((f) => `-${f}`), { signal: t.signal, restartable: true });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "delete globalThis.__PILL_TEST__" });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
    const launch = async () => {
      await app.run("(window.__old = true, location.hash = '#/', setTimeout(() => location.reload(), 0), true)").catch(() => {});
      await app.until("!window.__old && !!document.querySelector('.home-th .cmp [contenteditable]')", 30_000);
    };
    const asked = () => app.run(ASKED);
    const last = `${ASKED}.some((r) => /\\/InAppChat-/.test(r.file))`;

    await launch();
    await app.until(last, 60_000);
    assert.deepEqual((await asked()).filter((r) => SYNC.test(r.file)), [], "neither part offered: not asked for, everything else in");

    // The hub, updated, offers both: this very page has it then, with no reload.
    await app.run("(window.__same = true)");
    await app.restartHub("", { PILL_HUB_FEATURES: features(...SYNCED) });
    await app.until(`${ASKED}.some((r) => ${SYNC}.test(r.file))`, 60_000);
    assert.equal(await app.run("window.__same === true"), true, "the same page");

    await launch();
    await app.run("(document.querySelector('.home-th .cmp [contenteditable]').focus(), true)");
    await app.send("Input.insertText", { text: "Typed before it came" });
    await app.until(`[${SYNC}, /\\/thread-/, /\\/frame-/].every((name) => ${ASKED}.some((r) => name.test(r.file) && r.file.endsWith('.js')))`, 60_000);
    const all = await asked();
    const at = (name) => Math.round(all.find((r) => name.test(r.file) && r.file.endsWith(".js")).at);
    const { first, typed } = await app.run("window.__launch");
    assert.ok(typed > 0 && typed < at(SYNC), `the words went in at ${Math.round(typed)} ms, before the sync was asked for at ${at(SYNC)}: later, and this run shows nothing of what was typed before it`);
    assert.ok(at(SYNC) > first + LAUNCH_MS, `asked for at ${at(SYNC)} ms, the first screen drawn at ${Math.round(first)}`);
    for (const name of [/\/thread-/, /\/frame-/]) assert.ok(at(SYNC) < at(name), `asked for at ${at(SYNC)} ms, ${name} at ${at(name)}`);
    const end = Date.now() + 15_000;
    const carried = () => rows(app.hub, "composer_draft").some((r) => r.words === "Typed before it came");
    while (!carried() && Date.now() < end) await new Promise((r) => setTimeout(r, 200));
    assert.ok(carried(), "the hub has the words");
  } finally {
    await app.close();
  }
});

/** Put in before the page's own scripts: the launch never ends, so what no one asks for by name never comes. */
const NEVER_OVER = `(() => { const wait = window.setTimeout; window.setTimeout = (run, ms, ...rest) => wait(run, ms === ${LAUNCH_MS} ? 3600000 : ms, ...rest); })()`;

test("as the member has it (no test hooks): a file is drawn without waiting for the launch to be over, at its own address, a pin's, gone to with no press, or from its chip in the composer", { timeout: 300_000 }, async (t) => {
  const graph = bootGraph(DIST);
  const boot = new Set([...graph.js, ...graph.css].map((f) => f.file));
  const app = await openApp({ signal: t.signal });
  try {
    const { project, deliverable } = seedDeliverables(app.hub);
    cmd(app.hub, "sidebar_page.upsert", { deliverable, ...(project ? { project } : { home: true }) });
    const pin = rows(app.hub, "sidebar_page").find((v) => v.deliverable === deliverable);
    assert.ok(pin?.slug, "the file is pinned");
    const at = `#/${project ? `p/${project}/` : ""}`;
    for (const source of ["delete globalThis.__PILL_TEST__", NEVER_OVER]) await app.send("Page.addScriptToEvaluateOnNewDocument", { source });
    const HOME = "!!document.querySelector('.home-th .cmp [contenteditable], .col li.trw')";
    const DRAWN = `[...document.querySelectorAll('section.dlv:not([data-placement=inline]) .dlv-grid td')].some((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.top < innerHeight && !e.closest('[inert]'); })`;
    const launch = async (hash, ready) => {
      await app.run(`(window.__old = true, location.hash = ${J(hash)}, setTimeout(() => location.reload(), 0), true)`).catch(() => {});
      await app.until(`!window.__old && ${ready}`, 30_000);
    };
    const late = async () => (await app.run(ASKED)).filter((r) => !boot.has(r.file) && !/\/(?:worker|html)-/.test(r.file));
    const size = (width, height, mobile) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile });

    for (const [width, height, mobile] of [[1440, 900, false], [390, 844, true]]) {
      await size(width, height, mobile);
      await launch(`${at}view/${pin.slug}`, DRAWN);
      await launch(`${at}d/${deliverable}`, DRAWN);
      // Gone to with no press, as a tapped notification does: from a screen that asked for none of it.
      for (const to of [`view/${pin.slug}`, `d/${deliverable}`]) {
        await launch("#/", HOME);
        await app.run(`(location.hash = ${J(at + to)}, true)`);
        await app.until(DRAWN, 30_000);
      }
    }

    await size(1440, 900, false);
    await launch("#/", "!!document.querySelector('.home-th .cmp [contenteditable]')");
    await new Promise((r) => setTimeout(r, LAUNCH_MS + 1000));
    assert.deepEqual(await late(), [], "the launch is held: nothing comes by itself");
    await app.run(`(() => {
      const field = document.querySelector('.home-th .cmp [contenteditable]');
      field.focus();
      const data = new DataTransfer();
      data.items.add(new File([Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0))], 'pasted.png', { type: 'image/png' }));
      field.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }));
      return true;
    })()`);
    const chip = await app.until(`(() => { const r = document.querySelector('.home-th .cmp .ich[data-token-type=att] .icht')?.getBoundingClientRect(); return !!r?.width && { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`, 15_000);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...chip, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
    await app.until("!!document.querySelector('.dlo .dlv')", 15_000);
  } finally {
    await app.close();
  }
});
