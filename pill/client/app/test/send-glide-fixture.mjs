// What send-glide-browser.test.mjs and send-glide-shots.mjs share: a long thread told into the demo's real hub, the app
// in Chrome or Playwright's WebKit as one `page`, and every frame of a Send read as it is about to be drawn.

import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { ownThread } from "./browser.mjs";

const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const MSGS = `document.querySelector('.th .msgs')`;
export const JUMP = ".th .desk-dn";
export const SENT = `document.querySelector('.th .msgs > .live > .tk[data-sent]')`;

/** Where the thread stands, the message holding `mark` on its screen (`reply`: one is drawn under it, not only the sender
 * drawn before it, `data-ahead`), and how much of the
 * screen is a spacer alone. */
export const STATE = (mark) => `(() => {
  const s = ${MSGS}, b = s.getBoundingClientRect();
  const me = [...s.querySelectorAll(':scope > article.me')].filter((a) => a.textContent.includes(${J(mark)})).pop();
  const blank = [...s.querySelectorAll(':scope > .vsp')].reduce((n, v) => { const r = v.getBoundingClientRect(); return n + Math.max(0, Math.min(r.bottom, b.bottom) - Math.max(r.top, b.top)); }, 0);
  const tk = s.querySelector(':scope > .live > .tk'), r = me?.getBoundingClientRect(), q = tk?.getBoundingClientRect();
  return { t: Math.round(performance.now()), top: Math.round(s.scrollTop), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), view: s.clientHeight, blank: Math.round(blank),
    me: r ? Math.round(r.top - b.top) : null, inset: Math.round(parseFloat(getComputedStyle(s).paddingTop)), anchor: s.dataset.anchor ?? null, jump: !!document.querySelector(${J(JUMP)}),
    says: tk?.textContent.trim() ?? null, kind: tk?.dataset.sent ?? null, head: document.querySelector('.th .th-word')?.textContent.trim() ?? null, bar: /Try again/.test(document.querySelector('.app')?.textContent ?? ''), tkUnder: q && r ? Math.round((q.top - r.bottom) * 10) / 10 : null, tkH: q ? q.height : null,
    reply: !!me && [...s.querySelectorAll(':scope > article.ag:not([data-ahead])')].some((a) => me.compareDocumentPosition(a) & Node.DOCUMENT_POSITION_FOLLOWING) };
})()`;
/** The thread's header: how tall, on how many lines its title is, and how many times `word` can be read on screen. */
export const HEAD = (word) => `(() => {
  const h = document.querySelector('.th .thh'), words = document.createRange();
  words.selectNodeContents(h.querySelector('.th-title-tx'));
  const lines = new Set([...words.getClientRects()].filter((r) => r.width > 0).map((r) => Math.round(r.top)));
  const text = document.createTreeWalker(document.querySelector('.app'), NodeFilter.SHOW_TEXT), said = [];
  for (let n = text.nextNode(); n; n = text.nextNode()) {
    if (!n.data.includes(${J(word)}) || !n.parentElement.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    words.selectNodeContents(n);
    const r = words.getBoundingClientRect();
    if (r.width > 1 && r.height > 1 && r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth) said.push(n.parentElement.closest('.thh') ? 'header' : n.parentElement.closest('.live') ? 'line' : n.parentElement.className);
  }
  return { tall: h.getBoundingClientRect().height, lines: lines.size, said };
})()`;
/** Every frame from here on, read after the page's own layout and its watches (a resize watch made after them). */
export const FRAMES_ON = (mark) => `(() => {
  window.__sg && (window.__sg.on = false);
  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;left:0;top:0;height:1px;width:1px;opacity:0;pointer-events:none';
  document.body.append(box);
  const w = (window.__sg = { on: true, frames: [] });
  new ResizeObserver(() => { if (w.on) w.frames.push(${STATE(mark)}); }).observe(box);
  let n = 0;
  const tick = () => { box.style.width = ((++n % 2) + 1) + 'px'; if (w.on) requestAnimationFrame(tick); else box.remove(); };
  requestAnimationFrame(tick);
  return true;
})()`;
export const FRAMES_OFF = `(window.__sg.on = false, window.__sg.frames)`;

/** Enough turns that those at its end are not drawn from its top (virtual.ts draws a few screens around the reader). */
const TURNS = 36;
/** A thread of its own holding a long talk, at rest. */
export async function longThread(app, title) {
  const { id } = await ownThread(app, title);
  const member = { kind: "member", member: await app.run(`__pill.the().status.member`) };
  const entries = Array.from({ length: TURNS }, (_, i) => [
    { kind: "message", from: member, text: `Is rack ${i + 1} ready for the new release?` },
    { kind: "text", text: `Rack ${i + 1} is ready. Every host on it is healthy.\n\n${Array.from({ length: 2 + (i % 4) }, (_, k) => `- Host ${k + 1} has room beside it for the new release, and its last check passed.`).join("\n")}\n\nNothing on it needs a restart first.` },
  ]).flat();
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", headers: { "content-type": "application/json" }, body: J({ thread: id, entries, every_ms: 2, chunk: 4000 }) }).then((r) => r.json());
  if (!said.ok) throw new Error(`say: ${J(said)}`);
  return id;
}

/** Opens `id` in `page` and waits for it to rest at its end, past the time a thread opening is held there. */
export async function openAt(page, id) {
  await page.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await page.until(`(() => { const s = ${MSGS}; return !!s && location.hash.includes(${J(id)}) && !!document.querySelector('.th #msg')?.__api && s.textContent.includes('Rack ${TURNS} ') && s.scrollHeight - s.scrollTop - s.clientHeight <= 2 && !['running', 'queued'].includes(__pill.the().row('thread', ${J(id)})?.state); })()`, 60_000);
  await sleep(1_500);
}

/** The reader scrolls up to `up` px above the end (Infinity: the top), by an input of their own, and rests there. */
export async function readUp(page, up) {
  await page.run(`(() => { const s = ${MSGS}; s.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true })); return true; })()`);
  // The top is left a little short of, so no older turns are asked for.
  await page.run(`(() => { const s = ${MSGS}; s.scrollTop = ${up === Infinity ? "400" : `s.scrollHeight - s.clientHeight - ${up}`}; return true; })()`);
  await page.until(`!!document.querySelector(${J(JUMP)})`, 5_000);
  await sleep(1_500);
}

/**
 * What the worker tells the page kept back from here on, then all told at once (`ALL_TOLD`): a turn begun and ended
 * meanwhile reaches the page in one update, as after a stall.
 */
export const HOLD_BACK = `(() => {
  const p = __pill.the(), w = (window.__back = { said: [], frames: new Map(), raf: window.requestAnimationFrame, caf: window.cancelAnimationFrame });
  p.receive = (m) => void w.said.push(m);
  return true;
})()`;
/** The page's frames kept back too, from here until `ALL_TOLD`: a glide asked for, or on its way, stays where it is. */
export const FRAMES_BACK = `(() => {
  const w = window.__back;
  let n = 1e9;
  window.requestAnimationFrame = (fn) => (w.frames.set(++n, fn), n);
  window.cancelAnimationFrame = (id) => (w.frames.delete(id) ? undefined : w.caf.call(window, id));
  return true;
})()`;
export const ALL_TOLD = `(async () => {
  const p = __pill.the(), w = window.__back;
  delete p.receive;
  for (const m of w.said) p.receive(m);
  // Drawn, before any frame kept back is let on.
  await new Promise((r) => setTimeout(r));
  const at = ${MSGS}.dataset.anchor ?? null;
  window.requestAnimationFrame = w.raf;
  window.cancelAnimationFrame = w.caf;
  for (const fn of w.frames.values()) requestAnimationFrame(fn);
  return { said: w.said.length, at };
})()`;

const UP = (mode) => `typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .app') && !!__pill.the().status?.member`;
const features = (finger, still, contrast = "") => [
  ...(finger ? [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]] : []).map(([name, value]) => ({ name, value })),
  { name: "prefers-reduced-motion", value: still ? "reduce" : "no-preference" },
  // Windows' High Contrast, its dark or its light one.
  ...(contrast ? [["forced-colors", "active"], ["prefers-color-scheme", contrast]] : [["forced-colors", "none"]]).map(([name, value]) => ({ name, value })),
];

/** The app in Chrome (`openApp`), as a page the cases drive. */
export function chromePage(app) {
  let touched = false;
  const page = {
    run: (e) => app.run(e),
    until: (e, ms = 10_000) => app.until(e, ms),
    size: async ({ width, height, finger = false }, mode = "ink", still = false, contrast = "") => {
      if (touched && !finger) await app.renew();
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: features(finger, still, contrast) });
      touched = finger;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(UP(mode), 60_000);
    },
    type: async (text) => {
      await app.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
      await app.send("Input.insertText", { text });
      await app.until(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000);
    },
    press: async (sel) => {
      const p = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      if (touched) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        return;
      }
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
    },
    /** The wheel over the middle of the thread, as a mouse's or a trackpad's is told. */
    wheel: async (dy) => {
      const p = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", ...p, deltaX: 0, deltaY: dy });
    },
    shot: (file) => app.shot(file),
    close: async () => {},
  };
  return page;
}

/** The same app in Playwright's WebKit (`dir`: a folder with playwright in its node_modules, as test/webkit-qa/boat.sh). */
export async function webkitPage(app, dir) {
  const { webkit } = createRequire(join(resolve(dir), "package.json"))("playwright");
  const browser = await webkit.launch();
  let ctx;
  let p;
  return {
    version: browser.version(),
    run: (e) => p.evaluate(e),
    until: async (e, ms = 10_000) => (await p.waitForFunction(e, null, { timeout: ms, polling: 50 })).jsonValue(),
    size: async ({ width, height, finger = false }, mode = "ink", still = false) => {
      await ctx?.close();
      ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2, hasTouch: finger, isMobile: finger, reducedMotion: still ? "reduce" : "no-preference" });
      p = await ctx.newPage();
      await p.addInitScript(() => {
        globalThis.__PILL_TEST__ = true;
        // WebKit on Linux asks the machine whether it has a network; one that says no (a sandbox) would have the app say
        // Offline the moment its line goes, where it reconnects.
        globalThis.__onLine = navigator.onLine;
        Object.defineProperty(Navigator.prototype, "onLine", { configurable: true, get: () => true });
      });
      await p.goto(`http://127.0.0.1:${app.port}/?mode=${mode}`);
      await p.waitForFunction(UP(mode), null, { timeout: 60_000, polling: 100 });
    },
    type: async (text) => {
      await p.evaluate(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
      await p.keyboard.insertText(text);
      await p.waitForFunction(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, null, { timeout: 5_000 });
    },
    press: (sel) => p.locator(sel).first().click(),
    wheel: async (dy) => {
      const at = await p.evaluate(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await p.mouse.move(at.x, at.y);
      await p.mouse.wheel(0, dy);
    },
    shot: (path) => p.screenshot({ path }),
    close: () => browser.close(),
  };
}

/**
 * The page told its line to the hub is `line` (sync/src/line.ts: `offline`, `dialling`) until `LINE_BACK`, whatever the engine says meanwhile. With the hub paused
 * (hub-pid.mjs) its own copy of a message is all there is, as with the line really down.
 */
export const LINE_SAYS = (line) => `(() => { const p = __pill.the(); const real = (window.__realLine ??= [...p.statusListeners]); p.statusListeners.clear(); const say = (s) => { for (const fn of real) fn({ ...s, line: ${J(line)} }); }; p.statusListeners.add(say); say(p.status); return true; })()`;
export const LINE_BACK = `(() => { const p = __pill.the(); p.statusListeners.clear(); for (const fn of window.__realLine) { p.statusListeners.add(fn); fn(p.status); } delete window.__realLine; return true; })()`;
