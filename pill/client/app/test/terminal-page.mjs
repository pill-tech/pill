// What the Terminal's browser tests do on its page, by a mouse, a keyboard or a finger (`terminal-pty-e2e.test.mjs`,
// `terminal-sandbox-e2e.test.mjs`): the session shown and its text, a line typed, a press, a tap, the page at a size.

import assert from "node:assert/strict";
import { sleep } from "./integrations-live-node.mjs";

const J = JSON.stringify;

export const until = async (ok, ms = 20_000, every = 100) => {
  for (let i = 0; i < ms / every; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(every);
  }
  return ok();
};

/** The session the address names (`#/terminal/<node>/<id>`), or null. */
export const addressed = (app) => app.run(`(() => { const m = /^#\\/terminal\\/([^/?]+)\\/([^/?]+)/.exec(location.hash); return m ? { node: decodeURIComponent(m[1]), id: decodeURIComponent(m[2]) } : null; })()`);
/** The text the active pane's terminal holds (the test hook, whichever renderer drew it). */
export const textOf = (app, key) => app.run(`(() => { const t = globalThis.__pillTerminals?.[${J(key)}]; return t ? t.text() : null; })()`);
/** The session the address names, else the one the active pane shows (`#/terminal` shows the last one, unnamed). */
export const activeKey = async (app) => {
  const a = await addressed(app);
  if (a) return `${a.node}/${a.id}`;
  return app.run(`(() => { const v = document.querySelector('.tm-view[data-active]') || document.querySelector('.tm-view'); return v ? v.dataset.node + '/' + v.dataset.terminal : null; })()`);
};
export const named = async (app) => {
  const a = await addressed(app);
  return a ? `${a.node}/${a.id}` : null;
};
export const focusPane = (app) => app.run(`(() => { const ta = document.querySelector('.tm-view[data-active] .xterm-helper-textarea') || document.querySelector('.tm-view .xterm-helper-textarea'); ta?.focus(); return !!ta; })()`);
export const key = (app, k, code, vk, modifiers = 0, text) =>
  (async () => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
    if (text) await app.send("Input.dispatchKeyEvent", { type: "char", key: k, code, text, unmodifiedText: text, windowsVirtualKeyCode: vk, modifiers });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
  })();
/** Types a line into the focused terminal, then Enter. */
export async function typeLine(app, line) {
  await focusPane(app);
  await app.send("Input.insertText", { text: line });
  await key(app, "Enter", "Enter", 13, 0, "\r");
}
/** Waits for `re` in the active terminal's text. */
export async function sees(app, re, ms = 20_000) {
  const k = await activeKey(app);
  const got = await until(async () => {
    const t = await textOf(app, k);
    return t && re.test(t) ? t : null;
  }, ms);
  assert.ok(got, `the terminal shows ${re}: ${(await textOf(app, k))?.slice(-1500)}`);
  return got;
}
/** Presses the visible button whose name or words match, as a mouse does. */
export async function press(app, selector, words) {
  const at = await app.run(`(() => {
    const re = new RegExp(${J(words.source)}, ${J(words.flags)});
    const b = [...document.querySelectorAll(${J(selector)})].filter((b) => b.getClientRects().length && !b.disabled).find((b) => re.test((b.textContent || '').trim()) || re.test(b.getAttribute('aria-label') || ''));
    if (!b) return null;
    b.scrollIntoView({ block: 'center', inline: 'center' });
    const r = b.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);
  if (!at) return false;
  // A mouse as Chrome reports one: moved with no button held, pressed with the left one held, then let go.
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y, button: "none", buttons: 0 });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", buttons: 0, clickCount: 1 });
  return true;
}
/**
 * A finger's tap on the visible element whose words or name match: the touch itself (touch emulation on, as
 * ask-dismiss's `tap`). Where Chrome makes no click of it in a moment, the element is clicked, and it is said so: never
 * both, which would press a toggle twice.
 */
export const tap = async (app, selector, words) => {
  const sel = `[...document.querySelectorAll(${J(selector)})].filter((b) => b.getClientRects().length).find((b) => new RegExp(${J(words.source)}, ${J(words.flags)}).test((b.textContent || '').trim()) || new RegExp(${J(words.source)}, ${J(words.flags)}).test(b.getAttribute('aria-label') || ''))`;
  // Where it is once it stands still: a sheet still rising is measured where it no longer is as the finger lands.
  const where = () => app.run(`(() => { const b = ${sel}; if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  let was = null;
  const at = await until(async () => {
    const now = await where();
    const still = !!now && !!was && Math.abs(now.x - was.x) < 0.5 && Math.abs(now.y - was.y) < 0.5;
    was = now;
    return still ? now : null;
  }, 5_000);
  if (!at) return false;
  await app.run(`(() => { const b = ${sel}; globalThis.__tapped = 0; b.addEventListener("click", () => globalThis.__tapped++, { once: true, capture: true }); return true; })()`);
  const t = Date.now() / 1000;
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y, id: 1 }], timestamp: t });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [], timestamp: t + 0.06 });
  const clicked = await until(() => app.run("globalThis.__tapped"), 700, 50);
  if (!clicked) (console.log(`size: tap ${words} made no click; clicked by script`), await app.run(`(${sel})?.click()`));
  return true;
};
/** The page's theme, changed as another window of the app would, with nothing loaded again. */
export const themed = (app, theme) => app.run(`(window.dispatchEvent(new StorageEvent("storage", { key: "pill.theme", newValue: ${J(theme)}, storageArea: localStorage })), true)`);
/** The page again at `size`, by a finger or a mouse, Dark (`ink`) or Light (`paper`), at `hash`. */
export const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
export async function frame(app, { width, height, finger, mode, hash, ua = "" }) {
  if (ua) await app.send("Emulation.setUserAgentOverride", { userAgent: ua, platform: "iPhone" });
  await sized(app, { width, height, finger });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}${hash}` });
  await app.until("typeof __pill !== 'undefined' && (!!document.querySelector('.col') || !!document.querySelector('.tm-host'))", 30_000);
}
/** The page at `size`, by a finger or a mouse, with nothing loaded again. */
export async function sized(app, { width, height, finger }) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: !!finger, maxTouchPoints: finger ? 5 : 1 });
  await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }, { name: "any-hover", value: "hover" }, { name: "any-pointer", value: "fine" }] });
}
