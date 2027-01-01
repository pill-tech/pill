// The Terminal under a finger, for its browser tests and pictures (`terminal-v3-e2e.test.mjs`, `terminal-v3-shots.mjs`):
// what is asked of the hub, a keyboard of the test's own, touches, the foot's panels, and what is wrong with its targets.
//
// The keyboard stands over the page (the visual viewport, as iOS has it) while a field a press gave the focus takes
// letters. As iOS's it goes for `inputmode="none"` alone; as Android's (`__kb.android`) it goes by the focus and nothing
// else, and a field let go and taken again in one turn never lets it go (both as seen on devices, 2026-12-27).

import assert from "node:assert/strict";
import { sleep } from "./integrations-live-node.mjs";
import { activeKey, press, until } from "./terminal-page.mjs";

const J = JSON.stringify;
export const KB = { up: 336, side: 209 };

/** What is asked of the hub from here on, each with when, and the test's keyboard. */
export const WATCH = `(() => {
  if (globalThis.__asked) return true;
  const p = __pill.the();
  globalThis.__asked = [];
  for (const m of ["terminalInput", "terminalResize", "terminalClipboardRead"]) {
    const real = p[m].bind(p);
    p[m] = (req) => (__asked.push({ m, id: req.terminalId, at: performance.now(), ...(req.dataB64 ? { bytes: atob(req.dataB64) } : {}), ...(req.cols ? { cols: req.cols, rows: req.rows } : {}) }), globalThis.__stall ? new Promise(() => {}) : real(req));
  }
  return true;
})()`;
export const KEYBOARD = `(() => {
  if (globalThis.__kb) return true;
  const kb = (globalThis.__kb = { up: false, h: ${KB.up}, on: false });
  const set = (up) => {
    if (up === kb.up) return;
    kb.up = up;
    if (up) Object.defineProperty(visualViewport, "height", { configurable: true, get: () => innerHeight - kb.h });
    else delete visualViewport.height;
    visualViewport.dispatchEvent(new Event("resize"));
  };
  const taken = () => { const a = document.activeElement; return a && /^(TEXTAREA|INPUT)$/.test(a.tagName) ? a : null; };
  const letters = () => { const a = taken(); return a && a.inputMode !== "none" ? a : null; };
  /** What keeps it up once it is: on Android, any field with the focus, whatever its \`inputmode\` has become. */
  const field = () => (kb.android ? taken() : letters());
  document.addEventListener("focusin", () => { if (kb.on && letters() && navigator.userActivation.isActive) setTimeout(() => letters() && set(true), 30); });
  document.addEventListener("focusout", () => setTimeout(() => field() || set(false), 30));
  new MutationObserver(() => field() || set(false)).observe(document, { subtree: true, attributes: true, attributeFilter: ["inputmode"] });
  kb.away = () => (document.activeElement?.blur?.(), set(false));
  kb.off = () => ((kb.on = false), set(false));
  return true;
})()`;
/** Every turn the page gives an interval of `ms` from here on, counted in `__turns`: on a busy machine fewer than the clock
 * has room for. */
export const TURNS = (ms) => `(() => {
  const real = globalThis.setInterval;
  globalThis.__turns = 0;
  globalThis.setInterval = (fn, every, ...a) => real(every === ${ms} ? () => (globalThis.__turns++, fn()) : fn, every, ...a);
  return true;
})()`;
/** The next press on a page stopped for 600 ms just behind it: the timer of `ms` it starts is overdue and run first, the
 * finger's lift heard only behind that. `__late`: how late the timer was. */
export const LATE_LIFT = (ms) => `(() => {
  const real = globalThis.setTimeout;
  const not = (e) => e.stopImmediatePropagation();
  let pointerId = 0;
  globalThis.__late = null;
  addEventListener("pointerup", not, true);
  addEventListener("pointerdown", (e) => {
    pointerId = e.pointerId;
    real(() => { const to = performance.now() + 600; while (performance.now() < to); }, 0);
  }, { capture: true, once: true });
  globalThis.setTimeout = (fn, after, ...a) => {
    if (after !== ${ms}) return real(fn, after, ...a);
    globalThis.setTimeout = real;
    const due = performance.now() + after;
    return real(() => {
      const late = performance.now() - due;
      fn();
      real(() => {
        removeEventListener("pointerup", not, true);
        dispatchEvent(new PointerEvent("pointerup", { pointerId, pointerType: "touch" }));
        globalThis.__late = late;
      }, 0);
    }, after);
  };
  return true;
})()`;
export const asked = (app, m) => app.run(`__asked.filter((a) => a.m === ${J(m)})`);
export const clear = (app) => app.run("(__asked.length = 0, true)");
export const inFocus = (app) => app.run("document.activeElement?.classList.contains('xterm-helper-textarea') === true");
export const size = async (app) => ((z) => [z.cols, z.rows])(await app.run(`__pillTerminals[${J(await activeKey(app))}].size()`));
export const at = (app, sel) => app.run(`(() => { const b = [...document.querySelectorAll(${J(sel)})].find((b) => b.getClientRects().length); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
export const touch = (app, type, x, y, id = 1) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id }] });
export const keyTap = async (app, k, hold = 0) => {
  const p = await at(app, `.tm-foot [data-k="${k}"]`);
  assert.ok(p, `no key ${k}`);
  // A tap's two ends go together: with a round trip between them a busy machine makes a hold of it, and the key repeats.
  if (!hold) return void (await Promise.all([touch(app, "touchStart", p.x, p.y), touch(app, "touchEnd")]));
  await touch(app, "touchStart", p.x, p.y);
  await sleep(hold);
  await touch(app, "touchEnd");
};
export const panel = (app) => app.run("document.querySelector('.tm-foot')?.dataset.panel ?? null");
/** At rest: the foot has stood in one place for a moment, the shell's own late looks at the keyboard behind it. */
export const still = async (app) => {
  let was = "";
  let same = 0;
  for (let i = 0; i < 100 && same < 5; i++) {
    const now = await app.run("(() => { const f = document.querySelector('.tm-foot'), r = f?.getBoundingClientRect(); return JSON.stringify([r?.top, r?.height, f?.dataset.moving ?? '', document.documentElement.dataset.uKb !== undefined === (globalThis.__kb?.up ?? false)]); })()");
    same = now === was && now.endsWith("true]") ? same + 1 : 0;
    was = now;
    await sleep(40);
  }
  assert.ok(same >= 5, `the foot never came to rest: ${was}`);
};
export const toDeck = async (app) => {
  await keyTap(app, "controls");
  await app.until("document.querySelector('.tm-foot')?.dataset.panel === 'deck'", 3_000);
  await still(app);
};
export const toLetters = async (app) => {
  await keyTap(app, "controls");
  await app.until("document.querySelector('.tm-foot')?.dataset.panel === 'rest' && __kb.up", 3_000);
  await still(app);
};
/** Every target of the foot: too small, cut or out of the pane; and anything of it that scrolls sideways. */
export const faults = (app) => app.run(`(() => {
  const foot = document.querySelector('.tm-foot'), f = foot.getBoundingClientRect(), out = [];
  for (const b of foot.querySelectorAll('button')) {
    if (b.closest('[data-stowed], [inert]')) continue;
    const r = b.getBoundingClientRect(), name = b.dataset.k || b.getAttribute('aria-label') || b.textContent;
    if (r.width < 43.99 || r.height < 43.99) out.push([name, 'small', r.width, r.height]);
    if (r.left < f.left - 0.5 || r.right > f.right + 0.5 || r.bottom > innerHeight + 0.5) out.push([name, 'out', r.left, r.right, r.bottom, innerHeight]);
    for (const s of b.querySelectorAll('span')) if (s.scrollWidth > b.clientWidth + 0.5) out.push([name, 'cut', s.scrollWidth, b.clientWidth]);
    const c = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    if (!c || !(b === c || b.contains(c))) out.push([name, 'covered', c?.className ?? null]);
  }
  // No key under another, nor past its own track's end.
  const boxes = [...foot.querySelectorAll('button')].filter((b) => !b.closest('[data-stowed], [inert]')).map((b) => [b, b.getBoundingClientRect()]);
  boxes.forEach(([b, r], i) => { for (const [o, q] of boxes.slice(i + 1)) if (Math.min(r.right, q.right) - Math.max(r.left, q.left) > 0.5 && Math.min(r.bottom, q.bottom) - Math.max(r.top, q.top) > 0.5) out.push([b.dataset.k, 'over', o.dataset.k]); });
  for (const g of foot.querySelectorAll('.tm-key-g')) if (!g.closest('[data-stowed], [inert]')) { const t = g.getBoundingClientRect(); for (const b of g.children) { const r = b.getBoundingClientRect(); if (r.left < t.left - 0.5 || r.right > t.right + 0.5) out.push([b.dataset.k, 'past its track', r.right, t.right]); } }
  for (const e of [foot, ...foot.querySelectorAll('div')]) if (e.scrollWidth > e.clientWidth + 1) out.push([e.className, 'scrolls', e.scrollWidth, e.clientWidth]);
  if (document.documentElement.scrollWidth > innerWidth) out.push(['page', 'scrolls']);
  return out;
})()`);

/** What a toast says, once it says `re`. */
export const toast = (app) => app.run("(() => { const c = [...document.querySelectorAll('.u-toast-item:not([data-leaving])')].find((x) => x.getClientRects().length); return c ? c.innerText.replace(/\\s+/g, ' ').trim() : ''; })()");
export const toasts = async (app, re) => {
  const got = await until(async () => ((x) => (re.test(x) ? x : ""))(await toast(app)), 8_000);
  assert.match(got || (await toast(app)), re);
  return got;
};
/** The toast there is, taken down by its own ×. */
export const dismissed = async (app) => {
  if (await toast(app)) await press(app, ".u-toast-item button", /^(Dismiss|Close)/);
  await app.until("!document.querySelector('.u-toast-item')", 9_000);
};
/** The device keeps this much of either side for itself (a phone's notch, on its side): `0` as it is. */
export const sides = (app, px) => app.run(`(${px ? `["l", "r"].forEach((s) => document.documentElement.style.setProperty('--u-safe-' + s, '${px}px'))` : `["l", "r"].forEach((s) => document.documentElement.style.removeProperty('--u-safe-' + s))`}, true)`);

/** A finger's tap low in the terminal. */
export async function tapTerminal(app) {
  const p = await app.run("(() => { const r = document.querySelector('.tm-view[data-active] .tm-x').getBoundingClientRect(); return { x: r.left + r.width * 0.7, y: r.bottom - 12 }; })()");
  await touch(app, "touchStart", p.x, p.y);
  await touch(app, "touchEnd");
}
/** Two taps on a key, close together: one round trip each. */
export async function doubleTap(app, k) {
  const p = await at(app, `.tm-foot [data-k="${k}"]`);
  await Promise.all([touch(app, "touchStart", p.x, p.y), touch(app, "touchEnd"), touch(app, "touchStart", p.x, p.y), touch(app, "touchEnd")]);
}
/** Bytes typed at the terminal by its own way in, whatever is on screen. */
export const typeLineBytes = (app, text) => app.send("Input.insertText", { text });
/** Another terminal's key than `k`, still mounted. */
export const other = (app, k) => app.run(`Object.keys(__pillTerminals).find((x) => x !== ${J(k)})`);
