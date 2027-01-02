// A View open as the app's window goes, in a real browser against the demo hub: its frame hears the window go too and
// says `leave`, now and then before the app hears of it, and that was told against the View as "the page left for another
// document" (views/leaveReport.ts). Here a window with a healthy View is closed over and over, each way a browser closes
// one, and the hub keeps no error; a View that does navigate is still ended at once and told on a settle later; a reset
// is told at once; an app that goes to a page slow to answer, its `beforeunload` long settled by its `pagehide`, ends no
// healthy View, and one that navigates meanwhile is told on; and the frame is never moved as the window goes from a
// phone's size to a desktop's (moved, it would load again). The parts on their own: view-leave-report.test.mjs.
//
//   CHROME=… node --test test/view-close-leave-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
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
// Counts each `load` of a View's frame from its creation, on the frame (`__loads`). It has two: its host page, then the
// View written in its place. The second may be heard only after the View says it is ready: a count begun then is a race.
const COUNT_LOADS = `document.addEventListener("load", (e) => { if (e.target.matches?.("iframe.u-page-frame")) e.target.__loads = (e.target.__loads ?? 0) + 1; }, true);`;
const CLOSES = 24;
const SLOW = 4 * SETTLE; // how long the page the app goes to takes to answer: its `pagehide` comes that long after its `beforeunload`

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
  await send("Page.addScriptToEvaluateOnNewDocument", { source: `globalThis.__PILL_TEST__ = true; ${COUNT_LOADS}` });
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

/** A server whose page answers only after `SLOW`, and that keeps what the app posts to it (`goSlowly`). */
async function slowPlace() {
  const notes = [];
  const server = createServer(async (req, res) => {
    if (req.method === "POST") {
      let body = "";
      for await (const part of req) body += part;
      notes.push(JSON.parse(body));
      return void res.writeHead(204).end();
    }
    if (req.url !== "/slow") return void res.writeHead(404).end();
    setTimeout(() => res.writeHead(200, { "content-type": "text/html" }).end("<title>slow</title>here"), SLOW);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const close = () => (server.closeAllConnections(), server.close());
  return { at: `http://127.0.0.1:${server.address().port}`, notes, close };
}

/**
 * Sends the app to the slow page; what it noted of itself (`WATCH`'s own, and how the View was with the settle well past),
 * posted from its `pagehide`. Nothing is asked of the app meanwhile: an evaluate sent then is answered by the next page.
 */
async function goSlowly(w, slow) {
  const had = slow.notes.length;
  await w.run(WATCH);
  await w.run(`(() => {
    const seen = window.__leave;
    addEventListener("beforeunload", () => {
      seen.asked = performance.now();
      setTimeout(() => (seen.midway = { at: performance.now(), gone: seen.gone, ready: ${READY} }), ${2 * SETTLE});
    }, { capture: true, once: true });
    addEventListener("pagehide", () => navigator.sendBeacon("${slow.at}/notes", JSON.stringify({ ...seen, went: performance.now() })), { capture: true, once: true });
    setTimeout(() => (location.href = "${slow.at}/slow"), 0);
    return true;
  })()`);
  const end = Date.now() + SLOW + 15_000;
  while (slow.notes.length === had) {
    stop.signal.throwIfAborted();
    assert.ok(Date.now() < end, "the app never said it went");
    await sleep(50);
  }
  const seen = slow.notes[had];
  assert.ok(seen.midway && seen.midway.at - seen.asked > SETTLE && seen.went > seen.midway.at, `beforeunload settled well before pagehide: ${J(seen)}`);
  return seen;
}

test("the app goes to a page slow to answer: a healthy View stays until the app goes, and nothing is told", async () => {
  const id = publish("slow-going");
  const slow = await slowPlace();
  try {
    for (let i = 0; i < 3; i++) {
      const w = await openWindow("slow-going", DESKTOP);
      const seen = await goSlowly(w, slow);
      assert.deepEqual([seen.midway.gone, seen.midway.ready], [0, true], `still there, its own leave excused: ${J(seen)}`);
      // The leave it says as the app goes may be heard just before the app's own pagehide: ended then, and no sooner, never told.
      assert.ok(!seen.gone || seen.went - seen.gone < 250, `there until the app goes: ${J(seen)}`);
      assert.deepEqual(seen.told, []);
      await sleep(SETTLE + 300);
      assert.deepEqual(errorsOf(id), [], `gone ${i + 1} times`);
      await w.dispose();
    }
  } finally {
    slow.close();
  }
});

test("a View that navigates while the app waits on a page slow to answer: ended at once, and told once, before the app goes", async () => {
  const id = publish("slow-navigates");
  const slow = await slowPlace();
  let w;
  try {
    w = await openWindow("slow-navigates", DESKTOP);
    // Once the app's own going was heard in the View, and the leave it says for that excused.
    await w.inView(`addEventListener("beforeunload", () => setTimeout(() => { location.href = "/nowhere"; }, 300), { once: true })`);
    await sleep(200);
    const seen = await goSlowly(w, slow);
    const ended = seen.gone - seen.asked;
    assert.ok(seen.gone > 0 && ended > 200 && ended < SETTLE, `ended by its own leave, not the app's: ${J(seen)}`);
    assert.deepEqual(seen.told.map((t) => t.message), [LEFT], "told once");
    const waited = seen.told[0].at - seen.gone;
    assert.ok(waited > SETTLE - 100 && seen.told[0].at < seen.went, `told ${Math.round(waited)} ms after it was ended, the app still here`);
    await sleep(SETTLE + 300);
    assert.deepEqual(errorsOf(id).map((e) => [e.source, e.message]), [["runtime", LEFT]], "the hub keeps it");
  } finally {
    slow.close(); // first: left open, it would keep this file from ending
    await w?.dispose();
  }
});

test("from a phone's size to a desktop's and back, the View's canvas and frame stay where they are", async () => {
  const id = publish("resized");
  const w = await openWindow("resized", PHONE);
  try {
    // Its two loads both in, before anything is resized: any after them is a load again.
    await w.until("document.querySelector('iframe.u-page-frame').__loads >= 2");
    await w.run(`(() => {
      const canvas = document.querySelector(".vw-canvas");
      const frame = canvas.querySelector("iframe.u-page-frame");
      const s = (window.__kept = { canvas, frame, moved: 0 });
      new MutationObserver((all) => {
        for (const m of all) for (const n of [...m.removedNodes, ...m.addedNodes]) if (n === canvas || n === frame || n.contains?.(canvas)) s.moved++;
      }).observe(document, { childList: true, subtree: true });
      return true;
    })()`);
    for (const to of [DESKTOP, PHONE, DESKTOP, PHONE]) {
      await w.resize(to);
      await w.until(`innerWidth === ${to.width}`);
      await sleep(400);
      const s = await w.run(`(() => { const s = window.__kept; return { moved: s.moved, loads: s.frame.__loads, canvas: document.querySelector(".vw-canvas") === s.canvas, frame: document.querySelector("iframe.u-page-frame") === s.frame, ready: ${READY} }; })()`);
      assert.deepEqual(s, { moved: 0, loads: 2, canvas: true, frame: true, ready: true }, `at ${to.width}px`);
    }
    assert.deepEqual(errorsOf(id), []);
  } finally {
    await w.dispose();
  }
});
