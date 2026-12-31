// A View open as the app's window goes, in a real browser against the demo hub: its frame hears the window go too and
// says `leave`, now and then before the app hears of it, and that was told against the View as "the page left for another
// document" (views/leaveReport.ts). Here a window with a healthy View is closed over and over, each way a browser closes
// one, and the hub keeps no error; a View that does navigate is still ended at once and told on a settle later; a reset
// is told at once; and the frame is never moved as the window goes from a phone's size to a desktop's (moved, it would
// load again). The parts on their own: view-leave-report.test.mjs.
//
//   CHROME=… node --test test/view-close-leave-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { evalInSession, openApp } from "./browser.mjs";
import { cmd, hubRead, rows } from "./deliverables-seed.mjs";
import { viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const LEFT = "the page left for another document"; // shell/frameGuard.ts
const SETTLE = 1000; // UNLOAD_SETTLE_MS, there
const PHONE = { width: 390, height: 844, mobile: true };
const DESKTOP = { width: 1440, height: 900, mobile: false };
const READY = "!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe.u-page-frame')";
const CLOSES = 24;

let app;
let project;
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 1440, height: 900, signal: stop.signal });
  project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(app.hub, "project")[0].id;
});
after(async () => {
  await app?.close();
  stop.abort();
});

/** Publishes a healthy View; its id. */
function publish(slug) {
  cmd(app.hub, "sidebar_page.upsert", { project, slug, title: slug, icon: "activity", html: viewHtml(slug, [["Open", "4"]]) });
  return rows(app.hub, "sidebar_page").find((r) => r.slug === slug && r.project === project).id;
}
const errorsOf = (page) => hubRead(app.hub, "sidebar_page.diagnostics", { page }).errors ?? [];

/** A window of its own (its own browser context) with the View open in it, ready. */
async function openWindow(slug, size) {
  const { browserContextId } = await app.cdp("Target.createBrowserContext", {});
  const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank", browserContextId });
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params = {}) => app.cdp(method, params, sessionId);
  const run = (expression) => evalInSession(app.cdp, sessionId, expression);
  const until = async (expression, ms = 30_000) => {
    const end = Date.now() + ms;
    while (!(await run(expression).catch(() => null))) {
      stop.signal.throwIfAborted();
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await sleep(50);
    }
  };
  const resize = (to) => send("Emulation.setDeviceMetricsOverride", { ...to, deviceScaleFactor: 0 });
  /** Runs in the View's own document, in a task of its own: what it does may take the document with it. */
  const inView = async (code) => {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    const frames = targetInfos.filter((t) => t.type === "iframe" && t.browserContextId === browserContextId);
    assert.equal(frames.length, 1, `the View's frame in a process of its own: ${J(targetInfos.map((t) => [t.type, t.url]))}`);
    const { sessionId: at } = await app.cdp("Target.attachToTarget", { targetId: frames[0].targetId, flatten: true });
    const r = await app.cdp("Runtime.evaluate", { expression: `(setTimeout(() => { ${code} }, 0), true)`, returnByValue: true }, at);
    assert.ok(!r.exceptionDetails, J(r.exceptionDetails));
  };
  const dispose = () => app.cdp("Target.disposeBrowserContext", { browserContextId });
  await resize(size);
  await send("Page.enable");
  await send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" });
  await send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/p/${project}/view/${slug}` });
  await until(READY);
  return { targetId, send, run, until, resize, inView, dispose };
}

/** The ways a window goes: its context with it (Playwright's `context.close()`), its tab at once, its tab as a person closes it. */
const WAYS = {
  context: (w) => w.dispose(),
  tab: async (w) => {
    await app.cdp("Target.closeTarget", { targetId: w.targetId });
    await w.dispose();
  },
  asked: async (w) => {
    await w.send("Page.close");
    const end = Date.now() + 10_000;
    while ((await app.cdp("Target.getTargets", {})).targetInfos.some((t) => t.targetId === w.targetId)) {
      assert.ok(Date.now() < end, "the tab did not close");
      await sleep(20);
    }
    await w.dispose();
  },
};

/** Notes, by the page's clock, the frame gone, the fault shown and each error told to the hub, from now on. */
const WATCH = `(() => {
  const seen = (window.__leave = { gone: 0, fault: 0, told: [] });
  const p = __pill.the();
  const send = p.send;
  p.send = function (name, args, ...rest) {
    if (name === "sidebar_page.report_error") seen.told.push({ at: performance.now(), message: args.message });
    return send.call(this, name, args, ...rest);
  };
  const look = () => {
    if (!seen.gone && !document.querySelector("iframe.u-page-frame")) seen.gone = performance.now();
    if (!seen.fault && document.querySelector(".vw-stage[data-state=fault]")) seen.fault = performance.now();
  };
  new MutationObserver(look).observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-state"] });
  return true;
})()`;

test(`a healthy View's window closed ${CLOSES} times, resized from a phone's to a desktop's first: no error is kept`, async () => {
  const id = publish("closing");
  for (let i = 0; i < CLOSES; i++) {
    const way = Object.keys(WAYS)[i % 3];
    const w = await openWindow("closing", PHONE);
    await w.resize(DESKTOP);
    await w.until(`innerWidth === ${DESKTOP.width} && ${READY}`);
    await WAYS[way](w);
    const errors = errorsOf(id);
    assert.deepEqual(errors, [], `closed ${i + 1} times, last by ${way}`);
  }
  // Past any report that would still be on its way.
  await sleep(SETTLE + 500);
  assert.deepEqual(errorsOf(id), []);
});

test("a leave heard first, then the app's window goes: ended at once, never told", async () => {
  const id = publish("leaves-first");
  for (let i = 0; i < 5; i++) {
    const w = await openWindow("leaves-first", DESKTOP);
    // The app goes in the turn the View is ended in: the order a closing window's frame and app are now and then heard in.
    await w.run(`(new MutationObserver(() => document.querySelector(".vw-stage[data-state=fault]") && location.replace("about:blank")).observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-state"] }), true)`);
    await w.inView(`location.href = "/nowhere"`);
    await w.until(`location.href === "about:blank"`, 10_000);
    await sleep(SETTLE + 300);
    await w.dispose();
  }
  assert.deepEqual(errorsOf(id), []);
});

test("a View that navigates while the app stays: ended at once, and told once the app is seen to stay", async () => {
  const id = publish("navigates");
  const w = await openWindow("navigates", DESKTOP);
  try {
    await w.run(WATCH);
    await w.inView(`location.href = "/nowhere"`);
    await w.until("!!window.__leave.fault", 10_000);
    await w.until("window.__leave.told.length > 0", 10_000);
    await sleep(500);
    const seen = await w.run("window.__leave");
    assert.ok(seen.gone > 0 && seen.fault - seen.gone < 250, `the frame goes and the fault shows together: ${J(seen)}`);
    assert.deepEqual(seen.told.map((t) => t.message), [LEFT], "told once");
    const waited = seen.told[0].at - seen.gone;
    assert.ok(waited > SETTLE - 100, `told ${Math.round(waited)} ms after it was ended, not at once`);
    assert.deepEqual(errorsOf(id).map((e) => [e.source, e.message]), [["runtime", LEFT]], "the hub keeps it");
  } finally {
    await w.dispose();
  }
});

test("a View whose document is reset is told on at once", async () => {
  const id = publish("resets");
  const w = await openWindow("resets", DESKTOP);
  try {
    await w.run(WATCH);
    await w.inView("document.open()");
    await w.until("!!window.__leave.fault && window.__leave.told.length > 0", 10_000);
    const seen = await w.run("window.__leave");
    assert.deepEqual(seen.told.map((t) => t.message), ["the page reset its document"]);
    assert.ok(seen.told[0].at - seen.gone < 250, `with no wait: ${J(seen)}`);
    await sleep(300);
    assert.deepEqual(errorsOf(id).map((e) => e.message), ["the page reset its document"]);
  } finally {
    await w.dispose();
  }
});

test("from a phone's size to a desktop's and back, the View's canvas and frame stay where they are", async () => {
  const id = publish("resized");
  const w = await openWindow("resized", PHONE);
  try {
    await w.run(`(() => {
      const canvas = document.querySelector(".vw-canvas");
      const frame = canvas.querySelector("iframe.u-page-frame");
      const s = (window.__kept = { canvas, frame, moved: 0, loads: 0 });
      frame.addEventListener("load", () => s.loads++);
      new MutationObserver((all) => {
        for (const m of all) for (const n of [...m.removedNodes, ...m.addedNodes]) if (n === canvas || n === frame || n.contains?.(canvas)) s.moved++;
      }).observe(document, { childList: true, subtree: true });
      return true;
    })()`);
    for (const to of [DESKTOP, PHONE, DESKTOP, PHONE]) {
      await w.resize(to);
      await w.until(`innerWidth === ${to.width}`);
      await sleep(400);
      const s = await w.run(`(() => { const s = window.__kept; return { moved: s.moved, loads: s.loads, canvas: document.querySelector(".vw-canvas") === s.canvas, frame: document.querySelector("iframe.u-page-frame") === s.frame, ready: ${READY} }; })()`);
      assert.deepEqual(s, { moved: 0, loads: 0, canvas: true, frame: true, ready: true }, `at ${to.width}px`);
    }
    assert.deepEqual(errorsOf(id), []);
  } finally {
    await w.dispose();
  }
});
