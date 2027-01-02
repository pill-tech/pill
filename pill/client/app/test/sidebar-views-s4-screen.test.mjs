// A View on its own screen and a pinned Deliverable in the running app (Sidebar Pages S4, Step 4 of #21329): the fixes
// Review 1 (#22192) asked for, each held in a real browser against the demo hub.
//   1. P1-1: a View's frame fills the pane, takes the measure its manifest asks for (`layout`: full edge to edge, wide
//      960, reading 760) and has the app's own faces (the frame loads fonts from data: alone).
//   2. P2-2: a View left while its bundle is still being read mounts nothing and reports no fault: no frame left
//      behind, no `ready_timeout` in its diagnostics for its agent to chase.
//   3. P2-1: a pin moved to Home from its own screen lands on itself at the address the hub gave it (S7-f re-slugs a
//      pin moved out of its Deliverable's project to an opaque `del-…`), never on "View not found".
//   4. P2-3: a finger reorders a View in the sidebar: held, then dragged, the browser's pan does not cancel it.
// And a View's long name in the sidebar's slot, in either script on either page: cut inside its row, clear of its icon
// (the RTL polish's Review 1, waves/reviews #64413).
//
//   CHROME=… node --test test/sidebar-views-s4-screen.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { openApp, evalInSession } from "./browser.mjs";
import { cmd, hubRead, rows } from "./deliverables-seed.mjs";
import { seedViews, viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let app;
let w;
// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  // A real 2x screen, never an emulated one (openApp's launch scale, browser.mjs DSF): Chrome lays a View's
  // out-of-process frame out at its width divided by an emulated device scale (550px in a 1099px frame at 2x), which no
  // real screen does (job_01MA1G89MD97TZ13258ES9H6TF).
  app = await openApp({ width: 1440, height: 900, signal: stop.signal });
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
  w = seedViews(app.hub);
  assert.ok(w.project, `no project seeded: ${w.said.join("; ")}`);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
});
after(async () => {
  await app?.close();
  stop.abort();
});

const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
const away = async () => {
  await go({ kind: "none" }, null);
  await sleep(300);
};
const viewId = (slug, project = w.project) => rows(app.hub, "sidebar_page").find((r) => r.slug === slug && (r.project ?? null) === (project ?? null))?.id ?? null;

/** Evaluates in the View's own document: its own target when Chrome runs it apart, else an isolated world of the frame. */
async function inFrame(expression) {
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  const t = targetInfos.filter((x) => x.type === "iframe").at(-1);
  if (t) {
    const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
    return evalInSession(app.cdp, sessionId, expression);
  }
  const tree = await app.send("Page.getFrameTree", {});
  const kid = tree.frameTree.childFrames?.at(-1)?.frame;
  assert.ok(kid, "no frame for the View");
  const { executionContextId } = await app.send("Page.createIsolatedWorld", { frameId: kid.id, worldName: "s4-test" });
  // The isolated world's: evaluated, held and polled there (contextId), on the app's own session (app.send's).
  return evalInSession((m, p) => app.send(m, p), undefined, expression, { contextId: executionContextId });
}

test("P1-1: the frame fills the pane, takes its manifest's measure, and has the app's faces", async () => {
  const cases = [
    { slug: "release-board", layout: "full", most: Infinity },
    { slug: "open-bugs", layout: "wide", most: 960 + 32 },
  ];
  for (const c of cases) {
    await away();
    await go({ kind: "view", slug: c.slug });
    await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 30_000);
    await sleep(300);
    const host = await app.run(`(() => {
      const f = document.querySelector('.vw-canvas > iframe');
      const pane = document.querySelector('.vw-screen > .u-body').getBoundingClientRect();
      const box = f.getBoundingClientRect();
      return { pane: Math.round(pane.width), frame: Math.round(box.width), x: Math.round(box.x - pane.x), doc: __pillFrameDoc(f).slice(0, 200000), srcdoc: f.hasAttribute("srcdoc"), src: f.getAttribute("src") };
    })()`);
    // Loaded from the sandbox host page and handed its document, never srcdoc (the app's own policy would hold it).
    assert.equal(host.srcdoc, false, `${c.slug}: the frame has a srcdoc`);
    assert.match(host.src, /^\/sandbox\/frame\.html#[0-9a-f]{32}$/, `${c.slug}: the frame is not on the sandbox host page`);
    assert.ok(Math.abs(host.frame - host.pane) <= 1 && host.x === 0, `${c.slug}: the frame is ${host.frame}px at ${host.x} in a ${host.pane}px pane`);
    assert.match(host.doc, /@font-face\{font-family:"Instrument Sans";src:url\(data:font\/woff2;base64,/, `${c.slug}: no Instrument Sans in the frame`);
    if (c.layout === "full") assert.match(host.doc, /\.u-page:not\(\[data-layout\]\) \{ max-width: none; \}/, "no full measure in the frame");
    if (c.layout === "wide") assert.match(host.doc, /\.u-page:not\(\[data-layout\]\) \{ max-width: calc\(960px \+ 2 \* var\(--u-gutter\)\); \}/, "no wide measure in the frame");
    const inside = await inFrame(`(async () => {
      await document.fonts.ready;
      const m = document.querySelector('main.u-page').getBoundingClientRect();
      return { inner: innerWidth, dpr: devicePixelRatio, main: Math.round(m.width), sans: document.fonts.check('500 13px "Instrument Sans"') };
    })()`);
    assert.equal(inside.dpr, 2, "the frame is on a 2x screen");
    assert.ok(Math.abs(inside.inner - host.frame) <= 1, `${c.slug}: the frame lays out ${inside.inner}px across ${host.frame}px`);
    assert.equal(inside.main, Math.min(inside.inner, c.most), `${c.slug} (${c.layout}): the page is ${inside.main}px of ${inside.inner}px`);
    assert.ok(inside.sans, `${c.slug}: Instrument Sans is not loaded in the frame`);
  }
});

test("P2-2: a View left while its bundle is read mounts nothing and reports no fault", async () => {
  const id = viewId("build-times");
  assert.ok(id, "no Build times View");
  await away();
  // Its bundle answered a second late, the member gone by then (fast sidebar clicks, a phone's Back).
  await app.run(`(() => {
    const p = __pill.the();
    window.__s4Sent = [];
    if (!window.__s4Read) {
      window.__s4Read = p.read.bind(p);
      p.read = (name, args) => (name === "sidebar_page.read" ? new Promise((r) => setTimeout(r, 1500)).then(() => window.__s4Read(name, args)) : window.__s4Read(name, args));
      const send = p.send.bind(p);
      p.send = (name, args, opts) => (window.__s4Sent.push(name), send(name, args, opts));
    }
    return true;
  })()`);
  await go({ kind: "view", slug: "build-times" });
  await app.until("!!document.querySelector('.vw-stage')", 10_000);
  await sleep(150);
  await go({ kind: "none" }, null);
  // Past the bundle's answer and the 5 s a mounted frame would wait for `pill.ready()`.
  await sleep(7500);
  const sent = await app.run("window.__s4Sent.slice()");
  assert.ok(!sent.includes("sidebar_page.report_error"), `a fault was reported for a View no longer open: ${J(sent)}`);
  assert.equal(await app.run("document.querySelectorAll('iframe.u-page-frame').length"), 0, "a frame was mounted after the View was left");
  await app.run("(() => { const p = __pill.the(); p.read = window.__s4Read; delete window.__s4Read; return true; })()");
  const diag = hubRead(app.hub, "sidebar_page.diagnostics", { page: id });
  assert.ok(!J(diag).includes("ready_timeout"), `diagnostics name a timeout: ${J(diag).slice(0, 400)}`);
});

test("P2-1: a pin moved to Home lands on itself at its new address", async () => {
  assert.ok(w.pin, `no pinned Deliverable seeded: ${w.said.join("; ")}`);
  const pin = rows(app.hub, "sidebar_page").find((r) => r.slug === w.pin && (r.project ?? null) === w.project);
  assert.ok(pin, "no pin row");
  await away();
  await go({ kind: "view", slug: w.pin });
  await app.until("!!document.querySelector('.vw-pin section.dlv [aria-label=More]')", 30_000);
  await app.run(`(document.querySelector('.vw-pin section.dlv [aria-label=More]').click(), true)`);
  await app.until("[...document.querySelectorAll('[role=menuitem]')].some((m) => m.textContent.trim() === 'Move to…')", 5_000);
  await app.run(`([...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Move to…').click(), true)`);
  await app.until("!!document.querySelector('.vw-move .vw-pick')", 5_000);
  await app.run(`([...document.querySelectorAll('.vw-move .vw-pick')].find((b) => b.textContent.trim().startsWith('Home')).click(), true)`);
  await app.until(`(() => { const r = __pill.the().row("sidebar_page", ${J(pin.id)}); return !!r && !r.project; })()`, 15_000);
  await sleep(800);
  const moved = rows(app.hub, "sidebar_page").find((r) => r.id === pin.id);
  assert.ok(moved && !moved.project, "the pin did not move to Home");
  assert.notEqual(moved.slug, w.pin, "the hub kept the pin's slug (S7-f gives one moved to Home a new one)");
  const at = await app.run("({ hash: location.hash, missing: !!document.querySelector('.vw-screen .u-bar-t') && document.querySelector('.vw-screen .u-bar-t').textContent.trim() === 'View not found', pin: !!document.querySelector('.vw-pin') })");
  assert.ok(!at.missing, `the screen says View not found at ${at.hash}`);
  assert.ok(at.hash.includes(`view/${encodeURIComponent(moved.slug)}`) && !at.hash.includes("/p/"), `the screen is at ${at.hash}, not Home's ${moved.slug}`);
  assert.ok(at.pin, "the moved pin is not on screen");
});

test("P2-3: a finger holds a View's row in the sidebar, drags it down, and it moves", async () => {
  await away();
  // A tablet held upright and short, so the column scrolls and a vertical move is a pan the browser would take.
  await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 640, deviceScaleFactor: 0, mobile: false });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  // Reloaded with touch on, as a touch screen is from the start: Chrome settles which touches a page may cancel from
  // the touch listeners it knew of with touch on, so listeners from before it was emulated never count
  // (job_01MA1WRBQP1QM2JAA6GY82H2CY: the row held its non-passive listeners and touchstart was still uncancelable).
  await app.send("Page.reload", {});
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
  try {
    await go({ kind: "none" });
    await app.until("document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]').length >= 3", 20_000);
    await sleep(400);
    const before = await app.run("[...document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]')].map((b) => b.dataset.view)");
    const box = await app.run(`(() => {
      const rows = [...document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]')];
      rows[0].scrollIntoView({ block: 'center' });
      const a = rows[0].getBoundingClientRect(), c = rows[2].getBoundingClientRect();
      return { x: Math.round(a.x + a.width / 2), y: Math.round(a.y + a.height / 2), to: Math.round(c.y + c.height * 0.75) };
    })()`);
    await app.run(`(() => { window.__s4Ev = []; for (const t of ["pointerdown", "pointermove", "pointerup", "pointercancel", "touchstart", "touchmove", "touchend", "touchcancel"]) window.addEventListener(t, (e) => { if (window.__s4Ev.length < 80 && (t !== "pointermove" && t !== "touchmove" || window.__s4Ev.filter((x) => x.startsWith(t)).length < 6)) window.__s4Ev.push(t + ":" + (e.pointerType ?? "") + ":" + e.cancelable + ":" + e.defaultPrevented); }, { capture: false }); return true; })()`);
    const touch = (type, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: box.x, y, id: 1 }] });
    await touch("touchStart", box.y);
    await sleep(500);
    for (let y = box.y + 6; y <= box.to; y += 6) {
      await touch("touchMove", y);
      await sleep(16);
    }
    await touch("touchEnd", box.to);
    const first = before[0];
    await app.until(`(() => { const now = [...document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]')].map((b) => b.dataset.view); return now.indexOf(${J(first)}) > 0; })()`, 10_000).catch(() => {});
    const now = await app.run("[...document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]')].map((b) => b.dataset.view)");
    if (now.indexOf(first) <= 0) {
      // What the row holds and what lies under the finger (DevTools' getEventListeners).
      const probe = await app.send("Runtime.evaluate", {
        includeCommandLineAPI: true,
        returnByValue: true,
        expression: `(() => { const b = document.querySelector('.col li.vw-li > button.vw-row[data-view]'); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); const ls = (el, t) => (getEventListeners(el)[t] ?? []).map((l) => l.passive); return { hit: hit ? hit.tagName + "." + hit.className : null, hitInRow: !!hit && b.contains(hit), row: { ts: ls(b, "touchstart"), tm: ls(b, "touchmove") }, doc: { ts: ls(document, "touchstart"), tm: ls(document, "touchmove") }, win: { ts: ls(window, "touchstart"), tm: ls(window, "touchmove") }, ta: getComputedStyle(b).touchAction }; })()`,
      });
      assert.fail(`the held row did not move: ${J(before)} → ${J(now)}; events ${J(await app.run("window.__s4Ev"))}; listeners ${J(probe.result?.value ?? probe)}`);
    }
    assert.ok(!(await app.run("location.hash")).includes("/view/"), "the drag opened the row as well");
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
  }
});

test("Step 4b P2-3: a brief on a phone keeps Not sent in sight, folded and opened, with nothing clipped or overlapping", async () => {
  await away();
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
  try {
    await go({ kind: "views" });
    const newView = "[...document.querySelectorAll('.vw-index button')].find((b) => b.getAttribute('aria-label') === 'New view' || b.textContent.trim() === 'New view')";
    await app.until(`!!document.querySelector('.app.phn') && !!(${newView})`, 20_000);
    await app.run(`((${newView}).click(), true)`);
    // The shapes a new one starts from, then the brief with none of them.
    const blank = "[...document.querySelectorAll('.vw-new button')].find((b) => b.textContent.trim() === 'Start blank')";
    await app.until(`!!(${blank})`, 10_000);
    await app.run(`((${blank}).click(), true)`);
    await app.until("document.querySelector('.brc .brk')?.textContent === 'New view'", 15_000);
    // The header as a phone draws it: each part in sight, none over another, none past the screen's edge.
    const measure = `(() => {
      const box = (el) => { const r = el.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; };
      const h = document.querySelector('.brc .brh');
      const n = h.querySelector('.brn');
      const parts = { k: h.querySelector('.brk'), n, t: h.querySelector('.brt'), x: h.querySelector(':scope > .ib') };
      const at = Object.fromEntries(Object.entries(parts).map(([k, el]) => [k, el ? box(el) : null]));
      const over = (a, b) => a.l < b.r - 0.5 && b.l < a.r - 0.5 && a.t < b.b - 0.5 && b.t < a.b - 0.5;
      const keys = Object.keys(at);
      const overlaps = [];
      for (let i = 0; i < keys.length; i++) for (let j = i + 1; j < keys.length; j++) if (at[keys[i]] && at[keys[j]] && over(at[keys[i]], at[keys[j]])) overlaps.push(keys[i] + "/" + keys[j]);
      return {
        text: n?.textContent ?? null,
        shown: !!n && n.getClientRects().length > 0 && getComputedStyle(n).display !== 'none' && getComputedStyle(n).visibility !== 'hidden',
        at,
        overlaps,
        inside: Object.values(at).every((r) => r && r.l >= 0 && r.r <= innerWidth + 0.5),
        pageX: document.scrollingElement.scrollWidth - innerWidth,
        headX: h.scrollWidth - h.clientWidth,
        cardX: document.querySelector('.brc').scrollWidth - document.querySelector('.brc').clientWidth,
        // Each on one line: the lines its words take.
        lines: [parts.k, n].map((el) => { const r = document.createRange(); r.selectNodeContents(el); return new Set([...r.getClientRects()].map((c) => Math.round(c.top))).size; }),
        subject: getComputedStyle(h.querySelector('.brt > .one')).textOverflow,
      };
    })()`;
    const check = async (state) => {
      const m = await app.run(measure);
      assert.equal(m.text, "Not sent", `${state}: ${J(m)}`);
      assert.ok(m.shown, `${state}: Not sent is not drawn: ${J(m)}`);
      assert.ok(m.at.n.w > 0 && m.at.n.h > 0, `${state}: Not sent has no box: ${J(m.at.n)}`);
      assert.deepEqual(m.overlaps, [], `${state}: parts of the header overlap: ${J(m.at)}`);
      assert.ok(m.inside, `${state}: a part of the header is past the screen's edge: ${J(m.at)}`);
      assert.ok(m.pageX <= 0 && m.headX <= 0 && m.cardX <= 0, `${state}: overflows sideways: page ${m.pageX}, header ${m.headX}, card ${m.cardX}`);
      assert.deepEqual(m.lines, [1, 1], `${state}: the kind or Not sent wraps`);
      assert.ok(m.at.t.w >= 44 && m.at.t.h >= 44, `${state}: the subject's toggle is under 44×44: ${J(m.at.t)}`);
      assert.ok(m.at.x.w >= 44 && m.at.x.h >= 44, `${state}: Remove is under 44×44: ${J(m.at.x)}`);
      // One row: the subject gives way first (it truncates), never Not sent.
      assert.ok(m.at.n.l >= m.at.t.r - 0.5 && m.at.x.l >= m.at.n.r - 0.5, `${state}: not kind, subject, Not sent, Remove in a row: ${J(m.at)}`);
      assert.equal(m.subject, "ellipsis", `${state}: the subject does not truncate`);
    };
    await check("folded");
    await app.run("(document.querySelector('.brc .brt').click(), true)");
    await app.until("document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'true' && document.querySelector('.brc .bre').getClientRects().length > 0", 5_000);
    await check("opened");
    await app.run(`(document.querySelector('.brc [aria-label="Remove the brief"]').click(), true)`);
    await app.until("!document.querySelector('.brc')", 5_000);
  } finally {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
  }
});

// ------------------------------------------------------------------------------------------------ Views Hardening Wave 2

const text = (sel) => app.run(`(document.querySelector(${J(sel)})?.textContent ?? "").replace(/\\s+/g, " ").trim()`);

test("Wave 2: a View that fails to start shows its last good version under a bar, and the failure is told against the broken one", async () => {
  assert.ok(w.crash, `no View that worked at v1 and fails at v2: ${w.said.join("; ")}`);
  const id = viewId(w.crash);
  await away();
  await go({ kind: "view", slug: w.crash });
  // Past the runtime's 5 s for `pill.ready()`, then v1 read and mounted in its place.
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-fellback') && !!document.querySelector('.vw-canvas > iframe')", 25_000);
  assert.equal(await text(".vw-fellback-t"), "v2 failed Showing v1");
  assert.equal(await app.run("!!document.querySelector('.vw-fault')"), false, "no full fallback while v1 shows");
  const buttons = await app.run("[...document.querySelectorAll('.vw-fellback button')].map((b) => b.textContent.trim())");
  assert.deepEqual(buttons, ["Retry", "Fix with agent"]);
  const doc = await app.run("__pillFrameDoc(document.querySelector('.vw-canvas > iframe'))");
  // The pages' own rows (the document also carries the kit and the faces, whose text may hold any word).
  assert.match(doc, /<span>Quarantined<\/span>/, "the frame shows v1's page");
  assert.doesNotMatch(doc, /<span>Never<\/span>/, "never v2's");
  const diag = hubRead(app.hub, "sidebar_page.diagnostics", { page: id });
  assert.ok((diag.errors ?? []).some((e) => e.version === 2 && e.source === "ready_timeout"), `the failure was told against v2: ${J(diag.errors ?? []).slice(0, 400)}`);
  assert.ok(!(diag.errors ?? []).some((e) => e.version === 1), "nothing told against v1, which showed");
  // v1 shown here is never acknowledged as a new good version, and v2 stays the live one.
  const row = rows(app.hub, "sidebar_page").find((r) => r.id === id);
  assert.equal(row.version, 2);
  assert.equal(row.last_good_version, 1);
  // Retry starts v2 again: the bar goes, and comes back once v2 fails again.
  await app.run("([...document.querySelectorAll('.vw-fellback button')].find((b) => b.textContent.trim() === 'Retry').click(), true)");
  await sleep(200);
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "Retry takes the bar away while v2 starts");
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-fellback')", 25_000);
  assert.equal(await text(".vw-fellback-t"), "v2 failed Showing v1");
  assert.equal(await app.run("document.querySelector('.vw-fellback-t')?.getAttribute('role') ?? ''"), "status", "the words are the live region, never the buttons");
  // Fix with agent from the bar: a brief for v2's failure (it did not finish loading), never v1's.
  await app.run("([...document.querySelectorAll('.vw-fellback button')].find((b) => b.textContent.trim() === 'Fix with agent').click(), true)");
  await app.until("document.querySelector('.brc .brk')?.textContent === 'Fix view'", 15_000);
  const brief = await text(".brc");
  assert.match(brief, /It did not finish loading/, brief.slice(0, 300));
  assert.match(brief, /v2/, brief.slice(0, 300));
});

test("Wave 2: a View that fails with no version that ever worked shows the full fallback, with no Roll back", async () => {
  const slug = "nightly-digest";
  if (!viewId(slug)) cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Nightly digest", icon: "terminal", html: viewHtml("Nightly digest", [["Never", "ready"]], { ready: false }) });
  const row = rows(app.hub, "sidebar_page").find((r) => r.slug === slug && r.project === w.project);
  assert.ok(row, "Nightly digest published");
  assert.ok(!row.last_good_version, `no last good version: ${row.last_good_version}`);
  await away();
  await go({ kind: "view", slug });
  await app.until("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')", 20_000);
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "no bar: nothing to show instead");
  const buttons = await app.run("[...document.querySelectorAll('.vw-fault button')].map((b) => b.textContent.trim())");
  assert.ok(!buttons.includes("Roll back"), `Roll back offered: ${J(buttons)}`);
  assert.ok(buttons.includes("Fix with agent") && buttons.includes("Try again"), J(buttons));
});

test("Wave 2: pill.clipboard.write from a tap in a View puts its text on the app's clipboard", async () => {
  const slug = "copy-links";
  // One copy on a tap, and one the View tries on its own as it opens (no tap): only the first is made.
  const html = `<main class="u-page"><button id="cp" class="u-btn" type="button">Copy link</button></main><script>document.getElementById("cp").addEventListener("click", () => { pill.clipboard.write("Release notes, line 42").then((ok) => { document.body.dataset.copied = String(ok); }); }); pill.ready(); setTimeout(() => { pill.clipboard.write("Copied with no tap").then((ok) => { document.body.dataset.bg = String(ok); }); }, 200);</script>`;
  if (!viewId(slug)) cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Copy links", icon: "bookmark", html });
  await away();
  // A stand-in clipboard in the app's page (a headless page may not write the real one): what was written, kept.
  await app.run(`(() => { window.__copied = []; Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { window.__copied.push(t); } } }); return true; })()`);
  await go({ kind: "view", slug });
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 20_000);
  // The copy with no tap: answered false, nothing on the clipboard.
  let bg = "";
  for (let i = 0; i < 50 && bg === ""; i++) {
    bg = await inFrame("document.body.dataset.bg ?? ''");
    if (bg === "") await sleep(100);
  }
  assert.equal(bg, "false", "a copy with no tap is answered false");
  assert.deepEqual(await app.run("window.__copied.slice()"), [], "and nothing was copied");
  await sleep(300);
  const frame = await app.run("(() => { const r = document.querySelector('.vw-canvas > iframe').getBoundingClientRect(); return { x: r.x, y: r.y }; })()");
  const btn = await inFrame("(() => { const r = document.getElementById('cp').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()");
  const p = { x: frame.x + btn.x, y: frame.y + btn.y };
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  await app.until("window.__copied.length > 0", 10_000);
  assert.deepEqual(await app.run("window.__copied.slice()"), ["Release notes, line 42"]);
  // The View's answer comes back on its port after the copy: read until it lands.
  let said = "";
  for (let i = 0; i < 50 && said === ""; i++) {
    said = await inFrame("document.body.dataset.copied ?? ''");
    if (said === "") await sleep(100);
  }
  assert.equal(said, "true", "the View is answered true");
});

/** Publishes a View at v1 (acknowledged as working, so it is the last good one) then v2, both as given (`extra2`: v2's own). */
function twoVersions(slug, title, v1, v2, extra = {}, extra2 = extra) {
  if (!viewId(slug)) {
    cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title, icon: "terminal", html: v1, ...extra });
    const id = viewId(slug);
    cmd(app.hub, "sidebar_page.ready_ack", { page: id, version: 1 });
    cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title, icon: "terminal", html: v2, ...extra2 });
  }
  const row = rows(app.hub, "sidebar_page").find((r) => r.slug === slug && r.project === w.project);
  assert.ok(row && row.version === 2 && row.last_good_version === 1, `${slug}: v${row?.version} with last good ${row?.last_good_version}`);
  return row;
}
const faultButtons = () => app.run("[...document.querySelectorAll('.vw-fault button')].map((b) => b.textContent.trim())");

test("Wave 2 Step 4: the last good version failing too shows the full fallback, with Roll back and no bar", async () => {
  const row = twoVersions("stuck-board", "Stuck board", viewHtml("Stuck board", [["Old", "never ready"]], { ready: false }), viewHtml("Stuck board", [["New", "never ready"]], { ready: false }));
  await away();
  await go({ kind: "view", slug: "stuck-board" });
  // v2's 5 s, v1 read and mounted, then v1's own 5 s.
  await app.until("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')", 30_000);
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "no bar over the full fallback");
  assert.ok((await faultButtons()).includes("Roll back"), "Roll back stays: a revert brings v1 back whole");
  const errs = hubRead(app.hub, "sidebar_page.diagnostics", { page: row.id }).errors ?? [];
  assert.ok(errs.some((e) => e.version === 2) && errs.some((e) => e.version === 1), `each failure told against its own version: ${J(errs.map((e) => e.version))}`);
  // Still the full fallback a moment later: nothing mounts v2 again on its own.
  await sleep(1500);
  assert.equal(await app.run("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')"), true);
});

test("Wave 2 Step 4: a View that fails after pill.ready() (its document reset) shows the full fallback, never the bar", async () => {
  // Ready, then its document wiped (its own <html> taken away): the runtime's `reset`, a navigation fault after ready.
  const leaves = `<main class="u-page"><ul class="vw-seed"><li class="u-row"><span>Jumpy</span></li></ul></main><script>pill.ready(); setTimeout(() => document.documentElement.remove(), 400);</script>`;
  twoVersions("jumpy-list", "Jumpy list", viewHtml("Jumpy list", [["Steady", "1"]]), leaves);
  await away();
  // Its `ready_ack` never reaches the hub, so v1 stays the last good version when v2 fails: only `pill.ready()` having
  // been said (the screen's own `readied`) keeps it from falling back, never a last good version equal to the failed one.
  await app.run(`(() => {
    const p = __pill.the();
    window.__s4Acks = [];
    window.__s4SendWas = p.send;
    p.send = (name, args, opts) => (name === "sidebar_page.ready_ack" ? (window.__s4Acks.push(args?.version ?? null), { answer: Promise.resolve({ ok: true }) }) : window.__s4SendWas.call(p, name, args, opts));
    return true;
  })()`);
  try {
    await go({ kind: "view", slug: "jumpy-list" });
    await app.until("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')", 20_000);
    // A moment on: nothing reads v1 to show it in v2's place.
    await sleep(1000);
  } finally {
    var acks = await app.run("(() => { const p = __pill.the(); p.send = window.__s4SendWas; delete window.__s4SendWas; return window.__s4Acks.slice(); })()");
  }
  assert.deepEqual(acks, [2], "v2 said pill.ready() (its acknowledgement held back here)");
  const row = rows(app.hub, "sidebar_page").find((r) => r.slug === "jumpy-list" && r.project === w.project);
  assert.equal(row.last_good_version, 1, "v1 is still the last good version");
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "a failure after ready never falls back");
  assert.equal(await app.run("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')"), true, "the full fallback stays");
  assert.equal(await text(".vw-fault h2"), "This view stopped working");
  assert.match(await text(".vw-fault"), /Roll back to v1/);
  assert.ok((await faultButtons()).includes("Roll back"), "Roll back to v1 is offered");
});

test("Wave 2 Step 4: a View with Data Contract slots never falls back on its own: the full fallback offers Roll back", async () => {
  const slots = { contracts: [{ slot: "tasks", contract: "work.items@1", mode: "read_only" }] };
  twoVersions("team-tasks", "Team tasks", viewHtml("Team tasks", [["Open", "4"]]), viewHtml("Team tasks", [["Never", "ready"]], { ready: false }), slots);
  await away();
  // Every View read the app makes, by version: v1 must never be read to be shown.
  await app.run(`(() => {
    const p = __pill.the();
    window.__s4Reads = [];
    window.__s4ReadWas = p.read;
    p.read = (name, args) => (name === "sidebar_page.read" && window.__s4Reads.push(\`\${name}:\${args?.version ?? "live"}\`), window.__s4ReadWas.call(p, name, args));
    return true;
  })()`);
  try {
    await go({ kind: "view", slug: "team-tasks" });
    await app.until("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')", 20_000);
    await sleep(500);
  } finally {
    var reads = await app.run("(() => { const p = __pill.the(); p.read = window.__s4ReadWas; delete window.__s4ReadWas; return window.__s4Reads.slice(); })()");
  }
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "no bar: the hub leases slots for the live version alone");
  assert.ok(!reads.includes("sidebar_page.read:1"), `v1 was never read to be shown: ${J(reads)}`);
  assert.ok((await faultButtons()).includes("Roll back"), "Roll back is how v1 comes back");
});

/** The frame's document as the app handed it, or "" with no frame. */
const frameDoc = () => app.run("(() => { const f = document.querySelector('.vw-canvas > iframe'); return f ? __pillFrameDoc(f) : ''; })()");

test("Wave 2 follow-up: a last good version with Data Contract slots is never shown in the live one's place; a new version then starts with no frame", async () => {
  // v1 declared slots (leased for the live version alone), v2 declares none and never says it is ready.
  const slots = { contracts: [{ slot: "tasks", contract: "work.items@1", mode: "read_only" }] };
  const row = twoVersions("slot-history", "Slot history", viewHtml("Slot history", [["Open", "4"]]), viewHtml("Slot history", [["Never", "ready"]], { ready: false }), slots, { contracts: [] });
  assert.equal(row.contracts?.length ?? 0, 0, "v2, the live one, declares no slots");
  await away();
  await app.run(`(() => {
    const p = __pill.the();
    window.__s4Reads = [];
    window.__s4ReadWas = p.read;
    p.read = (name, args) => (name === "sidebar_page.read" && window.__s4Reads.push(\`\${name}:\${args?.version ?? "live"}\`), window.__s4ReadWas.call(p, name, args));
    return true;
  })()`);
  try {
    await go({ kind: "view", slug: "slot-history" });
    await app.until("!!document.querySelector('.vw-stage[data-state=fault] .vw-fault')", 25_000);
    await sleep(500);
  } finally {
    var reads = await app.run("(() => { const p = __pill.the(); p.read = window.__s4ReadWas; delete window.__s4ReadWas; return window.__s4Reads.slice(); })()");
  }
  // v1 was read (v2 has no slots, so it may fall back), found to hold slots, and never mounted.
  assert.ok(reads.includes("sidebar_page.read:1"), `v1 was read: ${J(reads)}`);
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "no bar: v1's slots are leased for the live version alone");
  assert.equal(await app.run("document.querySelectorAll('.vw-canvas > iframe').length"), 0, "no frame left mounted");
  assert.ok((await faultButtons()).includes("Roll back"), "Roll back is how v1 comes back");
  // A fixed v3 published with no frame mounted: the screen starts it anew, on its own.
  cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: "slot-history", title: "Slot history", icon: "terminal", html: viewHtml("Slot history", [["Fixed", "v3"]]) });
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe') && !document.querySelector('.vw-fault')", 20_000);
  assert.match(await frameDoc(), /<span>Fixed<\/span>/, "v3 is shown");
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false);
});

test("Wave 2 follow-up: a version published while the frame is still being read is shown once it mounts", async () => {
  const slug = "late-board";
  if (!viewId(slug)) cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Late board", icon: "terminal", html: viewHtml("Late board", [["First", "v1"]]) });
  await away();
  // The live HTML read at once, its answer held 2 s: v2 is published while nothing is mounted.
  await app.run(`(() => {
    const p = __pill.the();
    window.__s4ReadWas = p.read;
    p.read = (name, args) => {
      const got = window.__s4ReadWas.call(p, name, args);
      return name === "sidebar_page.read" && args?.html && args?.version == null ? got.then((r) => new Promise((ok) => setTimeout(() => ok(r), 2000))) : got;
    };
    return true;
  })()`);
  try {
    await go({ kind: "view", slug });
    await app.until("!!document.querySelector('.vw-stage[data-state=loading]')", 10_000);
    await sleep(300);
    cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Late board", icon: "terminal", html: viewHtml("Late board", [["Second", "v2"]]) });
    await app.until(`(() => { const r = __pill.the().row("sidebar_page", ${J(viewId(slug))}); return !!r && r.version === 2; })()`, 10_000);
    // Past the held read of v1 and then of v2.
    await app.until("(() => { const f = document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe'); return !!f && __pillFrameDoc(f).includes('<span>Second</span>'); })()", 20_000);
  } finally {
    await app.run("(() => { const p = __pill.the(); p.read = window.__s4ReadWas; delete window.__s4ReadWas; return true; })()");
  }
  assert.doesNotMatch(await frameDoc(), /<span>First<\/span>/, "never left on v1");
});

test("Wave 2 follow-up: a new measure while the last good version shows mounts it again under the bar, or waits while it holds unsaved work", async () => {
  const bar = "v2 failed Showing v1";
  const marked = "document.querySelector('.vw-canvas > iframe')?.dataset.s4 === 'before'";
  const mark = "(document.querySelector('.vw-canvas > iframe').dataset.s4 = 'before', true)";
  // Clean: the frame goes and v1 comes back at once in the new measure.
  const clean = twoVersions("wobbly-chart", "Wobbly chart", viewHtml("Wobbly chart", [["Steady", "v1"]]), viewHtml("Wobbly chart", [["Never", "ready"]], { ready: false }));
  await away();
  await go({ kind: "view", slug: "wobbly-chart" });
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-fellback') && !!document.querySelector('.vw-canvas > iframe')", 25_000);
  await app.run(mark);
  cmd(app.hub, "sidebar_page.update_meta", { page: clean.id, layout: "full" });
  await app.until(`document.querySelector('.vw-stage')?.dataset.layout === 'full' && !!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe') && !(${marked})`, 20_000);
  assert.equal(await text(".vw-fellback-t"), bar, "still under the bar");
  assert.equal(await app.run("!!document.querySelector('.vw-fresh')"), false, "nothing waits: nothing was typed");
  const doc = await frameDoc();
  assert.match(doc, /<span>Steady<\/span>/, "v1 again");
  assert.match(doc, /\.u-page:not\(\[data-layout\]\) \{ max-width: none; \}/, "in the full measure");
  assert.ok(!(hubRead(app.hub, "sidebar_page.diagnostics", { page: clean.id }).errors ?? []).some((e) => e.version === 1), "nothing told against v1");

  // Unsaved work in v1: "New version ready" waits, the frame kept as it is, until pressed.
  const typed = `<main class="u-page"><ul class="vw-seed"><li class="u-row"><span>Draft</span></li></ul></main><script>pill.ready(); pill.dirty(true);</script>`;
  const dirty = twoVersions("draft-notes", "Draft notes", typed, viewHtml("Draft notes", [["Never", "ready"]], { ready: false }));
  await away();
  await go({ kind: "view", slug: "draft-notes" });
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-fellback') && !!document.querySelector('.vw-canvas > iframe')", 25_000);
  await sleep(300);
  await app.run(mark);
  cmd(app.hub, "sidebar_page.update_meta", { page: dirty.id, layout: "reading" });
  await app.until("document.querySelector('.vw-stage')?.dataset.layout === 'reading' && !!document.querySelector('.vw-fresh')", 20_000);
  await sleep(500);
  assert.equal(await app.run(marked), true, "the frame holding unsaved work is kept");
  assert.equal(await text(".vw-fresh"), "New version ready");
  assert.equal(await text(".vw-fellback-t"), bar);
  await app.run("(document.querySelector('.vw-fresh').click(), true)");
  await app.until(`!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe') && !(${marked}) && !document.querySelector('.vw-fresh')`, 20_000);
  assert.equal(await text(".vw-fellback-t"), bar, "v1 again in the new measure, still under the bar");
  const again = await frameDoc();
  assert.match(again, /<span>Draft<\/span>/, "v1 again");
  // The reading measure is the kit's own: no wide or full override in the frame.
  assert.doesNotMatch(again, /\.u-page:not\(\[data-layout\]\) \{ max-width/, "in the reading measure");

  // Retry with a version waiting: it goes with the frame it waited on, at once, and does not come back with v1.
  cmd(app.hub, "sidebar_page.update_meta", { page: dirty.id, layout: "full" });
  await app.until("document.querySelector('.vw-stage')?.dataset.layout === 'full' && !!document.querySelector('.vw-fresh')", 20_000);
  await app.run("([...document.querySelectorAll('.vw-fellback button')].find((b) => b.textContent.trim() === 'Retry').click(), true)");
  await sleep(200);
  assert.equal(await app.run("!!document.querySelector('.vw-fellback')"), false, "v2 is being tried again");
  assert.equal(await app.run("!!document.querySelector('.vw-fresh')"), false, "Retry lets go of the version that waited");
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-fellback')", 25_000);
  assert.equal(await app.run("!!document.querySelector('.vw-fresh')"), false, "nothing waits once v1 shows again");
});

test("Views residuals: a version read twice, its measure changed meanwhile, is loaded once and never said to be waiting", async () => {
  const page = (word, dirty) => `<main class="u-page"><ul class="vw-seed"><li class="u-row"><span>${word}</span></li></ul></main><script>pill.ready();${dirty ? " pill.dirty(true);" : ""}</script>`;
  for (const { slug, dirty } of [
    { slug: "twin-clean", dirty: false },
    { slug: "twin-dirty", dirty: true },
  ]) {
    const upsert = (html) => cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Twin board", icon: "terminal", html });
    upsert(page("First", false));
    await away();
    await go({ kind: "view", slug });
    await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 20_000);
    // Each read of the live HTML answered only when let go here.
    await app.run(`(() => {
      const p = __pill.the();
      window.__s4Held = [];
      window.__s4ReadWas = p.read;
      p.read = (name, args) => {
        const got = window.__s4ReadWas.call(p, name, args);
        return name === "sidebar_page.read" && args?.html && args?.version == null ? got.then((r) => new Promise((ok) => window.__s4Held.push(() => ok(r)))) : got;
      };
      return true;
    })()`);
    try {
      upsert(page("Second", dirty));
      await app.until("window.__s4Held.length === 1", 10_000);
      cmd(app.hub, "sidebar_page.update_meta", { page: viewId(slug), layout: "full" });
      await app.until("window.__s4Held.length === 2", 10_000);
      await app.run("(window.__s4Held[0](), true)");
      await app.until("(() => { const f = document.querySelector('.vw-stage[data-state=ready][data-layout=full] .vw-canvas > iframe'); return !!f && __pillFrameDoc(f).includes('<span>Second</span>'); })()", 20_000);
      await sleep(300);
      // Every state the stage passes through from here: a second load says "loading" first.
      await app.run(`(() => {
        const stage = document.querySelector('.vw-stage');
        document.querySelector('.vw-canvas > iframe').dataset.s4 = 'once';
        window.__s4States = [];
        window.__s4Watch = new MutationObserver(() => window.__s4States.push(stage.dataset.state));
        window.__s4Watch.observe(stage, { attributes: true, attributeFilter: ["data-state"] });
        window.__s4Held[1]();
        return true;
      })()`);
      await sleep(1000);
      const after = await app.run("({ states: window.__s4States.slice(), same: document.querySelector('.vw-canvas > iframe')?.dataset.s4 === 'once', fresh: !!document.querySelector('.vw-fresh'), reads: window.__s4Held.length })");
      assert.deepEqual(after, { states: [], same: true, fresh: false, reads: 2 }, `${slug}: the second read of v2 changes nothing`);
    } finally {
      await app.run("(() => { const p = __pill.the(); p.read = window.__s4ReadWas; delete window.__s4ReadWas; window.__s4Watch?.disconnect(); for (const go of window.__s4Held) go(); return true; })()");
    }
  }
});

test("Views residuals: a second read of a version that failed meanwhile never mounts it again, nor says it waits", async () => {
  const bar = "v2 failed Showing v1";
  for (const { slug, dirty } of [
    { slug: "late-clean", dirty: false },
    { slug: "late-dirty", dirty: true },
  ]) {
    const upsert = (html) => cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Late twin", icon: "terminal", html });
    upsert(`<main class="u-page"><ul class="vw-seed"><li class="u-row"><span>Good</span></li></ul></main><script>pill.ready();${dirty ? " pill.dirty(true);" : ""}</script>`);
    const id = viewId(slug);
    cmd(app.hub, "sidebar_page.ready_ack", { page: id, version: 1 });
    await away();
    await go({ kind: "view", slug });
    await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 20_000);
    await sleep(300);
    // Each read of the live HTML answered only when let go here (v1's, read by its number, is never held).
    await app.run(`(() => {
      const p = __pill.the();
      window.__s4Held = [];
      window.__s4ReadWas = p.read;
      p.read = (name, args) => {
        const got = window.__s4ReadWas.call(p, name, args);
        return name === "sidebar_page.read" && args?.html && args?.version == null ? got.then((r) => new Promise((ok) => window.__s4Held.push(() => ok(r)))) : got;
      };
      return true;
    })()`);
    try {
      // Its own words: a page any View showed before is kept by its content, and never read again.
      upsert(viewHtml("Late twin", [["Never", slug]], { ready: false }));
      await app.until("window.__s4Held.length === 1", 10_000);
      cmd(app.hub, "sidebar_page.update_meta", { page: id, layout: "full" });
      await app.until("window.__s4Held.length === 2", 10_000);
      await app.run("(window.__s4Held[0](), true)");
      // Unsaved work in v1: v2 is mounted once its button is pressed.
      if (dirty) {
        await app.until("!!document.querySelector('.vw-fresh')", 10_000);
        await app.run("(document.querySelector('.vw-fresh').click(), true)");
      }
      // v2's 5 s for `pill.ready()`, then v1 read and mounted in its place.
      await app.until("!!document.querySelector('.vw-stage[data-state=ready][data-layout=full] .vw-fellback') && !!document.querySelector('.vw-canvas > iframe')", 25_000);
      assert.equal(await text(".vw-fellback-t"), bar);
      await sleep(300);
      await app.run(`(() => {
        const stage = document.querySelector('.vw-stage');
        document.querySelector('.vw-canvas > iframe').dataset.s4 = 'good';
        window.__s4States = [];
        window.__s4Watch = new MutationObserver(() => window.__s4States.push(stage.dataset.state));
        window.__s4Watch.observe(stage, { attributes: true, attributeFilter: ["data-state"] });
        window.__s4Held[1]();
        return true;
      })()`);
      await sleep(1000);
      const after = await app.run("({ states: window.__s4States.slice(), same: document.querySelector('.vw-canvas > iframe')?.dataset.s4 === 'good', fresh: !!document.querySelector('.vw-fresh'), reads: window.__s4Held.length })");
      assert.deepEqual(after, { states: [], same: true, fresh: false, reads: 2 }, `${slug}: the late read of v2 changes nothing`);
      assert.equal(await text(".vw-fellback-t"), bar, `${slug}: v1 still under the bar`);
      assert.match(await frameDoc(), /<span>Good<\/span>/, `${slug}: v1 still shown`);
    } finally {
      await app.run("(() => { const p = __pill.the(); p.read = window.__s4ReadWas; delete window.__s4ReadWas; window.__s4Watch?.disconnect(); for (const go of window.__s4Held) go(); return true; })()");
    }
  }
});

test("Views residuals: a measure changed and changed back over unsaved work leaves nothing waiting", async () => {
  const typed = `<main class="u-page"><ul class="vw-seed"><li class="u-row"><span>Typed</span></li></ul></main><script>pill.ready(); pill.dirty(true);</script>`;
  // The live version shown, then the last good one in the place of a version that failed.
  cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: "back-live", title: "Back live", icon: "terminal", html: typed });
  twoVersions("back-good", "Back good", typed, viewHtml("Back good", [["Never", "ready"]], { ready: false }));
  for (const { slug, fell } of [
    { slug: "back-live", fell: false },
    { slug: "back-good", fell: true },
  ]) {
    const id = viewId(slug);
    await away();
    await go({ kind: "view", slug });
    await app.until(`!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe') && !!document.querySelector('.vw-fellback') === ${fell}`, 25_000);
    await sleep(300);
    const was = await app.run("document.querySelector('.vw-stage').dataset.layout");
    const other = was === "full" ? "reading" : "full";
    await app.run("(document.querySelector('.vw-canvas > iframe').dataset.s4 = 'typed', true)");
    cmd(app.hub, "sidebar_page.update_meta", { page: id, layout: other });
    await app.until(`document.querySelector('.vw-stage')?.dataset.layout === ${J(other)} && !!document.querySelector('.vw-fresh')`, 20_000);
    cmd(app.hub, "sidebar_page.update_meta", { page: id, layout: was });
    await app.until(`document.querySelector('.vw-stage')?.dataset.layout === ${J(was)}`, 20_000);
    await sleep(500);
    const after = await app.run("({ fresh: !!document.querySelector('.vw-fresh'), same: document.querySelector('.vw-canvas > iframe')?.dataset.s4 === 'typed', state: document.querySelector('.vw-stage').dataset.state, bar: !!document.querySelector('.vw-fellback') })");
    assert.deepEqual(after, { fresh: false, same: true, state: "ready", bar: fell }, `${slug}: the frame shows it already, its unsaved work kept`);
  }
});

test("pill.data in a mounted View: the hub answers a filter's state and project past the pages read, and gives the named fields alone", async () => {
  // The one parked before the rest: a thread's read tells the last changed first, so it is the last of them all.
  const made = (title) => {
    cmd(app.hub, "outcome.create", { project: w.project, title });
    return rows(app.hub, "outcome").find((o) => o.title === title);
  };
  const parked = made("Parked long before the rest");
  assert.ok(parked, "no outcome made");
  cmd(app.hub, "outcome.park", { outcome: parked.id, wake: Date.now() + 90 * 86_400_000 });
  const state = rows(app.hub, "outcome").find((o) => o.id === parked.id).state;
  // More than the five pages of about 4 KB `pill.data` reads.
  for (let i = 0; i < 100; i++) cmd(app.hub, "outcome.create", { project: w.project, title: `Filler ${i} ${"of a page ".repeat(12)}`.trim() });
  const list = (q) => inFrame(`window.pill.data.list("outcomes", ${J(q)})`);
  for (const [slug, scope] of [["open-bugs", w.project], ["habits", null]]) {
    await away();
    await go({ kind: "view", slug }, scope);
    await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 30_000);
    await sleep(300);
    assert.deepEqual(await list({ filter: { title: parked.title } }), [], `${slug}: past the pages read, by a filter only the app knows`);
    const found = await list({ filter: { state, project: w.project } });
    assert.ok(found.some((r) => r.id === parked.id), `${slug}: found by its state: ${J(found).slice(0, 400)}`);
    assert.ok(found.every((r) => r.state === state && r.project === w.project), `${slug}: only those asked for`);
    const named = await list({ filter: { state, project: w.project, title: parked.title }, fields: ["id"] });
    assert.deepEqual(named, [{ id: parked.id }], `${slug}: the named field alone`);
    // Every state listed is read on its own: the one parked is found beside more open ones than the pages read.
    const both = await list({ filter: { state: ["open", state], project: w.project }, fields: ["id", "state"] });
    assert.ok(both.length > 1 && both.at(-1).state === state && both.some((r) => r.id === parked.id), `${slug}: ${J(both).slice(0, 400)}`);
    // A name no whole row has is told, a misspelt one and a brief row's alone, in the hub's own words.
    const refused = (collection, fields) => inFrame(`window.pill.data.list(${J(collection)}, { fields: ${J(fields)} }).then(() => "given", (e) => e.message)`);
    assert.match(await refused("outcomes", ["id", "titel"]), /`titel`: no such key in a whole row of `outcomes`/, slug);
    assert.match(await refused("threads", ["id", "updated_at"]), /`updated_at`: no such key in a whole row of `threads`/, slug);
    // A feed's callback is told the same, and none of its names a key as well (the hub's own refusal).
    const fed = (collection, fields) =>
      inFrame(`new Promise((ok) => { const stop = window.pill.data.subscribe(${J(collection)}, { fields: ${J(fields)} }, (v) => { stop(); ok(v.error ? [v.error.code, v.error.message] : ["given", ""]); }); setTimeout(() => ok(["nothing told", ""]), 10000); })`);
    for (const [collection, fields, why] of [["threads", ["id", "updated_at"], /`updated_at`: no such key in a whole row of `threads`/], ["outcomes", ["bogus"], /^`fields`: `bogus` is no key/]]) {
      const [code, message] = await fed(collection, fields);
      assert.equal(code, "bad_args", `${slug}: ${message}`);
      assert.match(message, why, slug);
    }
    assert.deepEqual(await fed("outcomes", ["id"]), ["given", ""], slug);
    // No such project (or one it may not see): no rows, never a refusal.
    assert.deepEqual(await list({ filter: { project: "prj_01JD0000000000000000000009" } }), [], `${slug}: a project it does not see`);
  }
});

test("a View's long name in the sidebar, in either script on either page: cut inside its row, clear of its icon, the column never wider", async () => {
  // As long as a member may give one (60 characters).
  const names = [["Release signing pipeline checksums for every shipped build", "ltr"], ["خط توقيع الإصدارات ومجموع الاختبار لكل ملف يصل إلى الأجهزة", "rtl"]];
  await away();
  await go({ kind: "none" });
  await app.until("document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]').length >= 2", 20_000);
  const ids = await app.run("[...document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]')].slice(0, 2).map((b) => b.dataset.view)");
  const were = ids.map((id) => rows(app.hub, "sidebar_page").find((r) => r.id === id).title);
  const row = (id) => `document.querySelector('.col li.vw-li > button.vw-row[data-view="${id}"]')`;
  try {
    ids.forEach((id, i) => cmd(app.hub, "sidebar_page.update_meta", { page: id, title: names[i][0] }));
    await app.until(ids.map((id, i) => `${row(id)}?.querySelector('.one')?.textContent === ${J(names[i][0])}`).join(" && "), 20_000);
    for (const page of ["ltr", "rtl"]) {
      await app.run(`(document.documentElement.dir = ${J(page)}, true)`);
      await sleep(300);
      for (const [i, id] of ids.entries()) {
        const m = await app.run(`(() => {
          const b = ${row(id)}; const n = b.querySelector('.one'); const s = getComputedStyle(n); const t = n.firstChild; const col = b.closest('.col');
          const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom }; };
          const at = (k) => { const r = document.createRange(); r.setStart(t, k); r.setEnd(t, k + 1); return box(r); };
          const o = box(n); const inside = (r) => r.l >= o.l - 1 && r.r <= o.r + 1;
          col.scrollLeft = ${page === "ltr" ? 80 : -80}; const slid = col.scrollLeft; col.scrollLeft = 0;
          return { way: s.direction, row: box(b), name: o, words: { l: o.l + parseFloat(s.paddingLeft), r: o.r - parseFloat(s.paddingRight) }, icon: box(b.querySelector('.nvi')), cut: n.scrollWidth > n.clientWidth + 1, how: s.textOverflow, first: inside(at(0)), last: inside(at(t.length - 1)), slid, wide: col.scrollWidth - col.clientWidth };
        })()`);
        const at = `${names[i][1]} name, ${page} page: ${J(m)}`;
        assert.equal(m.way, names[i][1], at);
        assert.ok(m.name.l >= m.row.l - 0.5 && m.name.r <= m.row.r + 0.5, `inside its row: ${at}`);
        assert.ok(m.cut && m.how === "ellipsis" && m.first && !m.last, `cut at its own end with an ellipsis, its first letter kept: ${at}`);
        // Its icon leads, on the built-in rows' own column. A name against the page has 12px of empty padding towards it
        // (sidebar-ux.css), so the gap is measured to where its words may stand.
        assert.ok((page === "ltr" ? m.words.l - m.icon.r : m.icon.l - m.words.r) >= 7.5, `8px clear of its icon: ${at}`);
        assert.ok(page === "ltr" ? m.icon.l >= m.row.l : m.icon.r <= m.row.r, `its icon in the row: ${at}`);
        assert.deepEqual([m.wide, m.slid], [0, 0], `the column does not scroll sideways: ${at}`);
      }
    }
  } finally {
    await app.run("(document.documentElement.removeAttribute('dir'), true)");
    ids.forEach((id, i) => cmd(app.hub, "sidebar_page.update_meta", { page: id, title: were[i] }));
  }
});

// ------------------------------------------------------------------------------------------------ Kit 3, W3: the host

const MERGE_LINES = [{ id: "squash", label: "Squash and merge", checked: true, hint: "Default" }, { id: "rebase", label: "Rebase and merge", checked: false }, "-", { id: "queue", label: "Add to merge queue", hint: "3 ahead" }, { id: "close", label: "Close pull request", danger: true }];
/** A View with one button that asks for a menu under itself, its answer left on the page; `kept` says something is typed in it. */
const mergeHtml = (title) =>
  `<main class="u-page"><div style="display:flex;justify-content:flex-end;gap:8px"><button id="mg" class="u-btn" type="button" aria-haspopup="menu">Merge</button></div><p>${title}</p></main><script>const b = document.getElementById("mg"); b.addEventListener("click", () => { const r = b.getBoundingClientRect(); pill.menu({ items: ${J(MERGE_LINES)}, anchor: { x: r.x, y: r.y, w: r.width, h: r.height } }).then((v) => { document.body.dataset.said = String(v); }); }); pill.ready();</script>`;
const publishMerge = (slug) => {
  if (!viewId(slug)) cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Merge desk", icon: "git-pull-request", html: mergeHtml("First") });
};
const DEVICE = {
  desktop: { width: 1440, height: 900, touch: false },
  tablet: { width: 834, height: 1194, touch: true },
  phone: { width: 390, height: 844, touch: true },
};
/** The app as `name` has it, loaded afresh there, as a device is from the start. */
async function onDevice(name) {
  const d = DEVICE[name];
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: name === "phone" });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: d.touch, maxTouchPoints: d.touch ? 5 : 1 });
  await app.send("Page.reload", {});
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && __pill.whole !== false && !!document.querySelector('.col')", 30_000);
}
const openMerge = async (slug) => {
  await away();
  await go({ kind: "view", slug });
  await app.until("!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')", 30_000);
  await sleep(300);
};
const mouse = async (x, y) => {
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
};
const tap = async (x, y) => {
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
};
const rectOf = (sel) => app.run(`(() => { const r = document.querySelector(${J(sel)})?.getBoundingClientRect(); return r ? { left: r.left, top: r.top, right: r.right, bottom: r.bottom } : null; })()`);
/** The Merge button's box in the window. */
const mergeBox = async () => {
  const f = await rectOf(".vw-canvas > iframe");
  const b = await inFrame("(() => { const r = document.getElementById('mg').getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; })()");
  return { left: f.left + b.x, top: f.top + b.y, right: f.left + b.x + b.w, bottom: f.top + b.y + b.h, x: f.left + b.x + b.w / 2, y: f.top + b.y + b.h / 2 };
};
const MENU = ".cxm-layer:not([data-u-leave]) > .cxm[data-placed]";
const menuGone = () => app.until(`!document.querySelector(${J(MENU)}) && !document.querySelector('.vw-menu-over')`, 5_000);
const saidIn = async (key = "said") => {
  for (let i = 0; i < 50; i++) {
    const v = await inFrame(`document.body.dataset.${key} ?? ''`);
    if (v !== "") return v;
    await sleep(100);
  }
  return "nothing";
};
const pressMerge = async (touch) => {
  await inFrame("(delete document.body.dataset.said, true)");
  const b = await mergeBox();
  await (touch ? tap : mouse)(b.x, b.y);
  await app.until(`!!document.querySelector(${J(MENU)})`, 10_000);
  // Past the opening's own movement (its scale), so a box read is where it stands.
  await sleep(300);
  return b;
};
const esc = async () => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
};

test("Kit 3 W3: pill.menu with an anchor opens the app's menu under its button on a desktop and a tablet, held inside the View", async () => {
  publishMerge("merge-desk");
  try {
    for (const device of ["desktop", "tablet"]) {
      await onDevice(device);
      await openMerge("merge-desk");
      const touch = DEVICE[device].touch;
      const b = await pressMerge(touch);
      const f = await rectOf(".vw-canvas > iframe");
      const m = await rectOf(MENU);
      const inside = (r, how) => assert.ok(r.left >= f.left + 7.5 && r.top >= f.top + 7.5 && r.right <= f.right - 7.5 && r.bottom <= f.bottom - 7.5, `${device}, ${how}: ${J(r)} is not inside ${J(f)}`);
      inside(m, "under Merge");
      assert.ok(Math.abs(m.top - (b.bottom + 4)) <= 1, `${device}: the menu's top is ${m.top}, 4px under ${b.bottom}`);
      assert.ok(Math.abs(m.right - b.right) <= 1, `${device}: no room from its button's left edge, so their right edges in line (${J(m)}, ${J(b)})`);
      assert.equal(await app.run("!!document.querySelector('.vw-ov-menu')"), false, `${device}: no sheet as well`);
      const drawn = await app.run(`[...document.querySelector(${J(MENU)}).querySelector(":scope > .cxm-rows").children].map((e) => e.getAttribute("role") === "separator" ? "-" : [e.getAttribute("role"), e.querySelector(".cxm-l").textContent, e.getAttribute("aria-checked"), e.querySelector(".cxm-h")?.textContent ?? null, !!e.querySelector(".cxm-chk"), e.classList.contains("danger")])`);
      assert.deepEqual(drawn, [["menuitemcheckbox", "Squash and merge", "true", "Default", true, false], ["menuitemcheckbox", "Rebase and merge", "false", null, false, false], "-", ["menuitem", "Add to merge queue", null, "3 ahead", false, false], ["menuitem", "Close pull request", null, null, false, true]]);

      // A row chosen answers its id.
      const row = await rectOf(`${MENU} [data-id=queue]`);
      await (touch ? tap : mouse)((row.left + row.right) / 2, (row.top + row.bottom) / 2);
      assert.equal(await saidIn(), "queue", device);
      await menuGone();

      // Escape, then a press elsewhere in the View (its own button too, which does not open it again).
      await pressMerge(touch);
      await esc();
      assert.equal(await saidIn(), "null", `${device}: Escape`);
      await menuGone();
      for (const [how, at] of [["the View", { x: f.left + 40, y: f.bottom - 60 }], ["its own button", b]]) {
        await pressMerge(touch);
        await (touch ? tap : mouse)(at.x, at.y);
        assert.equal(await saidIn(), "null", `${device}: a press on ${how}`);
        await sleep(400);
        await menuGone();
      }

      // Wherever the View says the box is, the menu stays off the bar and the sidebar.
      for (const anchor of [{ x: -4000, y: -4000, w: 10, h: 10 }, { x: 9000, y: 9000, w: 10, h: 10 }, { x: -300, y: 200, w: 40, h: 20 }, { x: 20, y: -52, w: 40, h: 20 }, { x: 20, y: f.bottom - f.top - 30, w: 40, h: 20 }]) {
        await inFrame(`(pill.menu({ items: ${J(MERGE_LINES)}, anchor: ${J(anchor)} }).catch(() => {}), true)`);
        await app.until(`!!document.querySelector(${J(MENU)})`, 10_000);
        await sleep(300);
        inside(await rectOf(MENU), J(anchor));
        await esc();
        await menuGone();
      }
      // More rows than fit: it scrolls inside itself, still inside the View.
      await inFrame(`(pill.menu({ items: Array.from({ length: 40 }, (_, i) => ({ id: "r" + i, label: "Row " + i })), anchor: { x: 20, y: 300, w: 40, h: 20 } }).catch(() => {}), true)`);
      await app.until(`!!document.querySelector(${J(MENU)})`, 10_000);
      await sleep(300);
      inside(await rectOf(MENU), "40 rows");
      const long = await app.run(`(() => { const m = document.querySelector(${J(MENU)}), l = m.querySelector(":scope > .cxm-rows"); l.scrollTop = 1e6; const r = l.lastElementChild.getBoundingClientRect(), b = m.getBoundingClientRect(); return { box: m.scrollTop, rows: l.scrollTop, whole: r.top >= b.top && r.bottom <= b.bottom }; })()`);
      assert.ok(long.box === 0 && long.rows > 0 && long.whole, `${device}: its rows scroll inside its box, to the last: ${J(long)}`);
      await esc();
      await menuGone();
    }
  } finally {
    await onDevice("desktop");
  }
});

test("Kit 3 W3: the press that gives a View its focus opens its menu, which stays open", async () => {
  publishMerge("merge-first");
  try {
    for (const device of ["tablet", "desktop"]) {
      await onDevice(device);
      await openMerge("merge-first");
      const { touch } = DEVICE[device];
      for (let i = 1; i <= 8; i++) {
        // The app has the focus, not the View: the frame's word that it has it comes after the View has asked.
        await app.run("(window.focus(), document.activeElement?.blur(), true)");
        await app.until("document.activeElement === document.body", 2_000);
        await sleep(100);
        await pressMerge(touch);
        assert.equal(await inFrame("document.body.dataset.said ?? ''"), "", `${device}, press ${i}: not answered yet`);
        assert.equal(await app.run(`!!document.querySelector(${J(MENU)})`), true, `${device}, press ${i}: still open`);
        await esc();
        assert.equal(await saidIn(), "null", `${device}, press ${i}`);
        await menuGone();
      }
    }
  } finally {
    await onDevice("desktop");
  }
});

test("Kit 3 W3: a menu goes with a route change and with a new version of the View, and is answered", async () => {
  publishMerge("merge-moves");
  await openMerge("merge-moves");
  await pressMerge(false);
  // The View writes its own route: the address moves under the menu.
  await inFrame(`(pill.route.set({ tab: "files" }), true)`);
  assert.equal(await saidIn(), "null", "the address moved");
  await menuGone();
  // Another screen altogether.
  await pressMerge(false);
  await go({ kind: "views" });
  await menuGone();
  // A new version takes the frame's place under an open menu, and one under an open sheet.
  for (const [n, ask] of [["Second", () => pressMerge(false)], ["Third", async () => {
    await inFrame(`(pill.menu(${J(MERGE_LINES)}).catch(() => {}), true)`);
    await app.until("!!document.querySelector('.vw-ov-menu')", 10_000);
  }]]) {
    await openMerge("merge-moves");
    await ask();
    cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: "merge-moves", title: "Merge desk", icon: "git-pull-request", html: mergeHtml(n) });
    await app.until(`(() => { const f = document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe'); return !!f && __pillFrameDoc(f).includes('<p>${n}</p>'); })()`, 20_000);
    await menuGone();
    await app.until("!document.querySelector('.vw-ov-menu')", 5_000);
  }
});

test("Kit 3 W3: on a phone, and with no anchor anywhere, the menu is the sheet, with its tick, its word and its rule", async () => {
  publishMerge("merge-sheet");
  const sheet = () =>
    app.run(`[...document.querySelectorAll('.vw-ov-menu ul')].map((ul) => [...ul.querySelectorAll('button')].map((b) => [b.querySelector('.vw-ln').textContent, b.getAttribute('aria-pressed'), b.querySelector('.vw-tag')?.textContent ?? null, !!b.querySelector('.vw-le svg'), b.classList.contains('danger')]))`);
  const want = [
    [["Squash and merge", "true", "Default", true, false], ["Rebase and merge", "false", null, false, false]],
    [["Add to merge queue", null, "3 ahead", false, false], ["Close pull request", null, null, false, true]],
  ];
  try {
    await openMerge("merge-sheet");
    await inFrame(`(pill.menu(${J(MERGE_LINES)}).then((v) => { document.body.dataset.said = String(v); }), true)`);
    await app.until("!!document.querySelector('.vw-ov-menu button.vw-pick')", 10_000);
    assert.deepEqual(await sheet(), want, "desktop, no anchor");
    assert.equal(await app.run(`!!document.querySelector(${J(MENU)})`), false);
    await sleep(400);
    await esc();
    assert.equal(await saidIn(), "null", "Escape");

    await onDevice("phone");
    await openMerge("merge-sheet");
    const b = await mergeBox();
    await tap(b.x, b.y);
    await app.until("!!document.querySelector('.vw-ov-menu button.vw-pick')", 10_000);
    assert.deepEqual(await sheet(), want, "phone, its anchor passed over");
    assert.equal(await app.run(`!!document.querySelector(${J(MENU)})`), false, "no menu on a phone");
    await sleep(500);
    await app.run("([...document.querySelectorAll('.vw-ov-menu button.vw-pick')].find((x) => x.textContent.includes('Rebase')).click(), true)");
    assert.equal(await saidIn(), "rebase");
  } finally {
    await onDevice("desktop");
  }
});

// A hint as long as one may be, with a tick, and one that fits.
const LONG_HINT = "Waiting on 3 checks and 2 more approvals";
const HINT_LINES = [{ id: "close", label: "Close pull request", hint: LONG_HINT, checked: true }, { id: "queue", label: "Close pull request", hint: LONG_HINT }, { id: "squash", label: "Squash", hint: "3" }];
/** Each row's words and hint: how wide they are drawn, how wide they want to be, and whether they end inside the row. */
const hintsIn = (box, label, hint) =>
  app.run(`(() => {
    const box = document.querySelector(${J(box)});
    return { width: Math.round(box.getBoundingClientRect().width), over: box.scrollWidth - box.clientWidth, rows: [...box.querySelectorAll("button:has(${hint})")].map((b) => {
      const [l, h, r] = [b.querySelector(${J(label)}), b.querySelector(${J(hint)}), b.getBoundingClientRect()];
      const inside = [...b.querySelectorAll("*")].every((e) => { const x = e.getBoundingClientRect(); return !x.width || (x.right <= r.right + 0.5 && x.left >= r.left - 0.5); });
      return { label: l.clientWidth, labelWants: l.scrollWidth, hint: h.clientWidth, hintWants: h.scrollWidth, inside };
    }) };
  })()`);

test("Kit 3 W3: a long hint is cut before the action's own name, in a menu 320 and 224 wide and on a phone's sheet", async () => {
  publishMerge("merge-hints");
  const holds = (at, m) => {
    console.log(`# ${at}: ${J(m)}`);
    assert.equal(m.rows.length, 3, at);
    assert.ok(m.over <= 0, `${at}: nothing past its side`);
    for (const r of m.rows) assert.ok(r.label > 40 && r.labelWants <= r.label && r.inside, `${at}: the action's name whole: ${J(r)}`);
    for (const r of m.rows.slice(0, 2)) assert.ok(r.hint >= 20 && r.hint < r.hintWants, `${at}: the hint cut, and still there: ${J(r)}`);
    assert.ok(m.rows[2].hintWants <= m.rows[2].hint, `${at}: a short one whole`);
  };
  try {
    for (const device of ["desktop", "tablet"])
      for (const [narrow, wide] of [[false, 320], [true, 224]]) {
        await onDevice(device);
        await openMerge("merge-hints");
        // The least frame a menu opens in, whatever the screen.
        if (narrow) await app.run("(document.querySelector('.vw-canvas > iframe').style.width = '240px', true)");
        await inFrame(`(pill.menu({ items: ${J(HINT_LINES)}, anchor: { x: 20, y: 20, w: 60, h: 28 } }).catch(() => {}), true)`);
        await app.until(`!!document.querySelector(${J(MENU)})`, 10_000);
        await sleep(300);
        const m = await hintsIn(MENU, ".cxm-l", ".cxm-h");
        assert.equal(m.width, wide, device);
        holds(`${device}, ${wide}px`, m);
        await esc();
        await menuGone();
      }
    await onDevice("phone");
    await openMerge("merge-hints");
    await inFrame(`(pill.menu(${J(HINT_LINES)}).catch(() => {}), true)`);
    await app.until("!!document.querySelector('.vw-ov-menu button.vw-pick')", 10_000);
    await sleep(500);
    holds("phone's sheet", await hintsIn(".vw-ov-menu ul", ".vw-ln", ".vw-tag"));
  } finally {
    await onDevice("desktop");
  }
});

/** The iPad app as the page sees it: Capacitor's global, and Face ID that says yes once `__owner` is set. */
const IPAD = `(() => { const plugin = { biometricsAvailable: async () => ({ kind: "face", secure: true }), biometricsAuthenticate: async () => ({ ok: window.__owner === true }), pushPermission: async () => ({ state: "prompt" }), qrScan: async () => ({ text: null }), keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }), quickAnswersTake: async () => ({ answers: [] }), getPendingShare: async () => ({ share: null }), addListener: () => ({ remove() {} }) }; window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin }; })();`;

test("Kit 3 W3: the App lock coming up takes a View's menu, sheet and confirm with it, and none opens over it", async () => {
  publishMerge("merge-locked");
  const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: IPAD });
  // Put away, as the lock hears it (`followAppLock`): the page hidden, then the owner refused.
  const lock = async () => {
    await app.run(`(() => { window.__owner = false; localStorage.setItem("pill.appLock", "1"); Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true }); document.dispatchEvent(new Event("visibilitychange")); delete document.visibilityState; return true; })()`);
    await app.until("!!document.querySelector('.alk')", 5_000);
  };
  const unlock = async () => {
    await app.run("(window.__owner = true, document.querySelector('.alk .alk-go').click(), true)");
    await app.until("!document.querySelector('.alk')", 5_000);
    // Going to the back just after the owner was asked locks nothing (`PROMPT_GRACE_MS`).
    await sleep(1_800);
  };
  const over = "[...document.querySelectorAll('.cxm-layer:not([data-u-leave]) > .cxm, .vw-menu-over, [class*=vw-ov-], [role=alertdialog]')].map((e) => e.className)";
  const lockHolds = async (how) => {
    await sleep(400);
    assert.deepEqual(await app.run(over), [], `${how}: nothing of the View's is left`);
    assert.equal(await app.run("[[0.5, 0.5], [0.8, 0.12], [0.5, 0.95]].every(([x, y]) => !!document.elementFromPoint(innerWidth * x, innerHeight * y)?.closest('.alk'))"), true, `${how}: a press lands on the lock`);
    assert.equal(await app.run("!!document.activeElement?.closest('.cxm, .vw-canvas, [class*=vw-ov-]')"), false, `${how}: the View has no focus`);
  };
  const ASKS = [
    ["a menu under its button", `pill.menu({ items: ${J(MERGE_LINES)}, anchor: { x: 40, y: 40, w: 60, h: 28 } })`, MENU, "null"],
    ["a menu as the sheet", `pill.menu(${J(MERGE_LINES)})`, ".vw-ov-menu button.vw-pick", "null"],
    ["a confirm", `pill.confirm({ title: "Close it?" })`, "[role=alertdialog]", "false"],
  ];
  const put = (ask) => inFrame(`(delete document.body.dataset.said, ${ask}.then((v) => { document.body.dataset.said = String(v); }), true)`);
  try {
    await onDevice("tablet");
    assert.equal(await app.run("window.Capacitor?.getPlatform()"), "ios");
    await openMerge("merge-locked");
    for (const [how, ask, sel, dismissed] of ASKS) {
      await put(ask);
      await app.until(`!!document.querySelector(${J(sel)})`, 10_000);
      await sleep(400);
      await lock();
      assert.equal(await saidIn(), dismissed, `${how}, open as the lock comes up`);
      await lockHolds(how);
      // The View's script runs on behind it: asked again, it is answered at once and nothing is drawn.
      await put(ask);
      assert.equal(await saidIn(), dismissed, `${how}, asked behind the lock`);
      await lockHolds(`${how}, asked behind the lock`);
      await unlock();
    }
    // Unlocked, a press opens it as before.
    await pressMerge(true);
    await app.run(`(document.querySelector(${J(`${MENU} [data-id=queue]`)}).click(), true)`);
    assert.equal(await saidIn(), "queue");
  } finally {
    await app.run(`(localStorage.removeItem("pill.appLock"), true)`);
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    await onDevice("desktop");
  }
});

/** The View's versions as if made for the kits named (`{ 2: 4 }`), laid over its row in this page's copy: no hub stamps a kit newer than its own app's. */
const kitsOf = (id, kits) =>
  app.run(`(() => {
    const p = __pill.the();
    window.__w3Kits = { ...(window.__w3Kits ?? {}), [${J(id)}]: ${J(kits)} };
    if (window.__w3Watch) return true;
    const over = (row) => {
      const kits = row && window.__w3Kits[row.id];
      return kits ? { ...row, kit_version: kits[row.version] ?? 2, versions: (row.versions ?? []).map((x) => ({ ...x, kit_version: kits[x.version] ?? 2 })) } : row;
    };
    window.__w3Watch = p.watchRow;
    window.__w3Row = p.row;
    p.watchRow = (kind, key, fn) => window.__w3Watch.call(p, kind, key, kind === "sidebar_page" ? (row, ...more) => fn(over(row), ...more) : fn);
    p.row = (kind, key) => (kind === "sidebar_page" ? over(window.__w3Row.call(p, kind, key)) : window.__w3Row.call(p, kind, key));
    return true;
  })()`);
const kitsBack = () => app.run("(() => { const p = __pill.the(); if (window.__w3Watch) { p.watchRow = window.__w3Watch; p.row = window.__w3Row; delete window.__w3Watch; delete window.__w3Row; delete window.__w3Kits; } return true; })()");
const NEWER = "document.querySelector('.vw-stage[data-state=newer] .vw-over')?.textContent.includes('This view needs a newer Pill') === true && !document.querySelector('.vw-canvas > iframe')";
const showing = (word) => `(() => { const f = document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe'); return !!f && __pillFrameDoc(f).includes('<span>${word}</span>'); })()`;

test("Kit 3 W3: a new version made for a newer kit is never loaded into the open frame, and a revert brings the View back", async () => {
  const slug = "kit-ahead";
  const put = (word) => cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Kit ahead", icon: "terminal", html: viewHtml("Kit ahead", [[word, "1"]]) });
  put("Mine");
  const id = viewId(slug);
  await away();
  await kitsOf(id, { 2: 4, 3: 2, 4: 4, 5: 5 });
  try {
    await go({ kind: "view", slug });
    await app.until(showing("Mine"), 30_000);
    // (a) v2 needs kit 4: said in the frame's place, nothing of it ever run.
    put("Ahead");
    await app.until(NEWER, 15_000);
    assert.ok(!(hubRead(app.hub, "sidebar_page.diagnostics", { page: id }).errors ?? []).length, "nothing told against it");
    // A change that is no new version, or another version as far ahead, leaves it said.
    cmd(app.hub, "sidebar_page.update_meta", { page: id, layout: "full" });
    await app.until("document.querySelector('.vw-stage')?.dataset.layout === 'full'", 10_000);
    await sleep(400);
    assert.equal(await app.run(NEWER), true, "a new measure alone starts nothing");
    // (b) Reverted to v1 (a v3 of its own, kit 2): shown again with no reload.
    cmd(app.hub, "sidebar_page.revert", { page: id, version: 1 });
    await app.until(showing("Mine"), 20_000);
    // And round again, by two versions ahead one after the other.
    put("Ahead again");
    await app.until(NEWER, 15_000);
    put("Further ahead");
    await app.until(`(() => { const r = __pill.the().row("sidebar_page", ${J(id)}); return !!r && r.version === 5; })()`, 10_000);
    await sleep(400);
    assert.equal(await app.run(NEWER), true);
  } finally {
    await away();
    await kitsBack();
  }
});

test("Kit 3 W3: a version waiting on unsaved work that needs a newer kit is said to when pressed, and the frame stays with what was typed", async () => {
  const slug = "kit-waiting";
  const put = (html) => cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Kit waiting", icon: "terminal", html });
  put(`<main class="u-page"><input id="d" aria-label="Draft"><span>Mine</span></main><script>document.getElementById("d").value = "half a thought"; pill.ready(); pill.dirty(true);</script>`);
  const id = viewId(slug);
  await away();
  await kitsOf(id, { 2: 4 });
  try {
    await go({ kind: "view", slug });
    await app.until(showing("Mine"), 30_000);
    await sleep(300);
    await inFrame("(document.getElementById('d').value = 'typed since', true)");
    put(viewHtml("Kit waiting", [["Ahead", "1"]]));
    await app.until("!!document.querySelector('.vw-fresh')", 15_000);
    for (const press of ["once", "again"]) {
      await app.run("(document.querySelector('.vw-fresh').click(), true)");
      await app.until("document.body.textContent.includes('This view needs a newer Pill')", 5_000);
      await sleep(500);
      assert.equal(await app.run(showing("Mine")), true, `${press}: the frame stays`);
      assert.equal(await inFrame("document.getElementById('d').value"), "typed since", `${press}: with what was typed`);
      assert.equal(await app.run("!!document.querySelector('.vw-fresh')"), true, `${press}: and the version still waits`);
    }
  } finally {
    await away();
    await kitsBack();
  }
});

test("Kit 3 W3: an earlier version is looked at by its own kit, not the live one's", async () => {
  const slug = "kit-history";
  const put = (word) => cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug, title: "Kit history", icon: "terminal", html: viewHtml("Kit history", [[word, "1"]]) });
  for (const word of ["Oldest", "Middle", "Newest"]) put(word);
  const id = viewId(slug);
  const preview = async (n) => {
    await app.run("(document.querySelector('.vw-screen [aria-label=\"View actions\"]').click(), true)");
    await app.until("[...document.querySelectorAll('[role=menuitem]')].some((m) => m.textContent.trim() === 'History')", 5_000);
    await app.run("([...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'History').click(), true)");
    const find = `[...document.querySelectorAll('.vw-history button')].find((b) => b.getAttribute('aria-label') === 'Preview v${n}')`;
    await app.until(`!!${find}`, 10_000);
    await sleep(300);
    await app.run(`(${find}.click(), true)`);
  };
  try {
    // The live one is ahead, an earlier one is not: refused before, for the live one's kit.
    await away();
    await kitsOf(id, { 3: 4 });
    await go({ kind: "view", slug });
    await app.until(NEWER, 20_000);
    await preview(1);
    await app.until(showing("Oldest"), 20_000);
    assert.match(await text(".vw-previewing"), /v1/);
    // Back to the live one: it still needs a newer app.
    await app.run("([...document.querySelectorAll('.vw-fellback button')].find((b) => b.textContent.trim().startsWith('Back to')).click(), true)");
    await app.until(NEWER, 20_000);

    // The other way round: the live one is shown, and an earlier one that is ahead is said to be, never mounted.
    await away();
    await kitsOf(id, { 2: 4 });
    await go({ kind: "view", slug });
    await app.until(showing("Newest"), 20_000);
    await preview(2);
    await app.until("document.body.textContent.includes('This view needs a newer Pill')", 5_000);
    await sleep(500);
    assert.equal(await app.run(showing("Newest")), true, "the live one stays");
    assert.equal(await app.run("!!document.querySelector('.vw-previewing')"), false);
  } finally {
    await away();
    await kitsBack();
  }
});
