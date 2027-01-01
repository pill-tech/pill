// Computer use taken over in the built app, in Chrome, on a real hub with a stand-in machine whose desktop a thread holds
// (PILL_STAND_IN_CUA=1, `POST /__demo/cua-hold`): offered beside the picture where the hub and the machine take it; taken
// over, the agent is said to be held back on the machine's row, and the mouse, the keys, the paste and the fingers reach
// the machine as it is told them (`/__demo/cua-inputs`) and nothing of Pill's; handed back by its button, as the view
// closes, or from the preview, on a desktop, a tablet and a phone. Driven, the picture never moves as the line over the
// composer comes and goes, and a finger's composer steps back for as long. A member who is not the owner (this page's own
// member row, said to be one: the hub's refusal is its own tests') reads who drives and is offered nothing, nor is anyone
// where the hub does not offer it. Input that is refused is said. `PILL_CUA_SHOTS=<dir>` keeps a screenshot of each form,
// Dark and Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import { openApp } from "./browser.mjs";
import { FLOORS_EXPR, UUX_EXPR } from "./layout-lint.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

process.env.PILL_STAND_IN_CUA = "1";
const J = JSON.stringify;
const SHOTS = process.env.PILL_CUA_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const SKIP = process.env.CHROME ? false : "CHROME is not set";
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** A 960x600 PNG of a made-up window. */
function framePng(w = 960, h = 600) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      let c = [250, 251, 253];
      if (y < 44) c = [214, 218, 226];
      else if (x < 220) c = [232, 235, 241];
      else if ((y - 80) % 56 < 28 && y > 80 && x > 260 && x < 860) c = Math.floor((y - 80) / 56) % 3 ? [226, 230, 238] : [92, 124, 250];
      raw.set(c, y * (w * 3 + 1) + 1 + x * 3);
    }
  }
  const chunk = (type, data) => {
    const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const [len, crc] = [Buffer.alloc(4), Buffer.alloc(4)];
    len.writeUInt32BE(data.length);
    crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]).toString("base64");
}
const FRAME = framePng();
const TAKE = `document.querySelector('.cua-big .lsp-takeover')`;
const drawn = (sel) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length)`;

async function world(signal, view, finger, features = "cua_takeover") {
  const app = await withHubEnv({ PILL_HUB_FEATURES: features }, () => openApp({ ...view, quiet: true, signal, hover: !finger, chrome: finger ? FINGER : [] }));
  if (finger) {
    await app.send("Emulation.setDeviceMetricsOverride", { ...view, deviceScaleFactor: 0, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  }
  // One that ran on the stand-in machine: the hub knows no other to drive its desktop.
  const thread = app.world.threads[0];
  await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? null, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
  await app.until(`!!document.querySelector('.th.pane .msgs') && location.hash.includes(${J(thread)})`, 30_000);
  const demo = async (path, body = {}) => {
    const out = await (await fetch(`http://127.0.0.1:${app.port}/__demo/${path}`, { method: "POST", body: J(body) })).json();
    assert.ok(out.ok, `${path}: ${J(out)}`);
    return out;
  };
  const w = {
    app,
    thread,
    hold: () => demo("cua-hold", { thread, png_base64: FRAME, width: 960, height: 600, every_ms: 300 }),
    letGo: () => demo("cua-hold"),
    inputs: async () => (await demo("cua-inputs")).inputs,
    /** The inputs from the `from`th on, once there are `count` of them. */
    got: async (from, count) => {
      for (let i = 0; i < 100; i++) {
        const all = await w.inputs();
        if (all.length >= from + count) return all.slice(from);
        await wait(50);
      }
      assert.fail(`${count} inputs, not ${J((await w.inputs()).slice(from))}`);
    },
    /** The clicks from the `from`th input on, once they come to `total`: two far apart on a slow machine are told alone. */
    clicks: async (from, total) => {
      for (let i = 0; i < 100; i++) {
        const all = (await w.inputs()).slice(from);
        if (all.reduce((sum, e) => sum + (e.count ?? 0), 0) >= total) return all;
        await wait(50);
      }
      assert.fail(`${total} clicks, not ${J((await w.inputs()).slice(from))}`);
    },
    click: async (sel) => assert.ok(await app.run(`(() => { const el = ${drawn(sel)}; el?.click(); return !!el; })()`), `${sel} is drawn`),
    /** Another of the owner's devices: this line's command, with none of this page's own doing. */
    other: async (mode) => {
      const ask = () => app.run(`__pill.the().send("thread.cua_takeover", { thread: ${J(thread)}, mode: ${J(mode)} }).answer`);
      for (let i = 0; i < 50 && !(await ask())?.ok; i++) await wait(100);
    },
    /** This page's member is no owner from here on, and what it sends of a takeover is counted. */
    demote: () =>
      app.run(`(() => { const p = __pill.the(); const w = p.watched.get('r:member:' + p.status.member); if (!w?.value) return false; w.value = { ...w.value, role: 'member' }; for (const fn of w.listeners) fn(w.value, false); globalThis.__tookOver = 0; const send = p.send.bind(p); p.send = (name, ...rest) => (name === 'thread.cua_takeover' && __tookOver++, send(name, ...rest)); return true; })()`),
    /** What is drawn that takes the desktop over, hands it back or drives it. */
    hands: () => app.run(`[...document.querySelectorAll('.lsp-takeover, .lsp-join, .cua-here, .cua-front, .lsp-keys, .map-hand, .cua-drive')].filter((e) => e.getClientRects().length).map((e) => e.className)`),
    /** Driven, the line over the composer comes and goes, and the picture stays where it is, the view over that line. */
    still: async (at) => {
      const was = await w.rect();
      const foot = (on) => app.run(`(() => { const foot = document.querySelector('.th.pane > .th-foot'); ${on ? `const line = document.createElement('div'); line.id = 'a-line'; line.style.height = '48px'; foot.append(line)` : `foot.querySelector('#a-line').remove()`}; return foot.offsetHeight; })()`);
      const before = await app.run(`document.querySelector('.th.pane > .th-foot').offsetHeight`);
      assert.equal(await foot(true), before + 48, `${at}: the line is drawn`);
      for (const step of ["there", "gone"]) {
        // Measured a frame after, and drawn after that.
        await wait(400);
        const now = await w.rect();
        for (const k of ["x", "y", "w", "h"]) assert.ok(Math.abs(now[k] - was[k]) < 0.5, `${at}, the line ${step}: ${J([was, now])}`);
        if (step === "there") await foot(false);
      }
    },
    /** Another thread on screen, and this one's desktop in the mini pill, open. */
    mini: async () => {
      const at = (id) => `(__pill.the().row('thread', ${J(id)})?.project ?? null)`;
      await app.run(`(__pill.go({ project: ${at(app.world.threads[1])}, screen: { kind: "thread", id: ${J(app.world.threads[1])} } }), true)`);
      await app.until(`location.hash.includes(${J(app.world.threads[1])})`, 10_000);
      await app.run(`(__pill.split.detach(${J(thread)}, ${at(thread)}), __pill.split.collapse(false), true)`);
      await app.until(`!!${drawn(".map .map-pic img")}`, 15_000);
    },
    /** A phone's keyboard, up over what is under `top` as iOS says it (a grey band stands for it), or gone. */
    keys: async (width, top) => {
      await app.run(
        top
          ? `(() => { Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${top} }); visualViewport.dispatchEvent(new Event('resize')); const k = document.createElement('div'); k.id = 'sim-kb'; k.textContent = 'keyboard (simulated)'; k.style.cssText = 'position:fixed;left:0;top:${top}px;width:${width}px;bottom:0;z-index:99999;display:grid;place-items:center;background:#8e8e93;color:#fff;font:13px system-ui;pointer-events:none'; document.body.append(k); return true; })()`
          : `(document.activeElement?.blur(), delete visualViewport.height, visualViewport.dispatchEvent(new Event('resize')), document.getElementById('sim-kb')?.remove(), true)`,
      );
      await app.until(top ? `document.documentElement.hasAttribute('data-u-kb') && document.querySelector('.cua-big .lsp-keys')?.getAttribute('aria-pressed') === 'true'` : `!document.documentElement.hasAttribute('data-u-kb')`, 3_000);
      await wait(500);
    },
    composer: () => app.run(`(() => { const c = document.querySelector('.th.pane > .cmp'); return !!c && getComputedStyle(c).visibility === 'visible'; })()`),
    toast: (text) => app.until(`[...document.querySelectorAll('[popover], [role=status], [role=alert]')].some((e) => e.textContent.includes(${J(text)}) && e.getClientRects().length)`, 5_000),
    controller: () => app.run(`(() => { const n = [...document.querySelectorAll('.lsp-takeover')].filter((e) => e.getClientRects().length); return n.map((e) => e.textContent.trim()); })()`),
    big: async () => {
      if (await app.run(`!!${drawn(".cua-fold:not([data-open]) .cua-fb")}`)) await w.click(".cua-fb");
      await app.until(`!!${drawn(".cua-open")} || !!${drawn(".lsp-expand")}`, 5_000);
      await w.click((await app.run(`!!${drawn(".cua-open")}`)) ? ".cua-open" : ".lsp-expand");
      await app.until(`!!document.querySelector('.cua-big .cua-pic-big>img')`, 5_000);
    },
    take: async () => {
      await app.until(`${TAKE}?.textContent.trim() === 'Take over' && ${TAKE}.getAttribute('aria-disabled') !== 'true'`, 10_000);
      await w.click(".cua-big .lsp-takeover");
      await app.until(`${TAKE}?.textContent.trim() === 'Hand back' && !!document.querySelector('.cua-big[data-driving] .cua-drive') && document.activeElement?.classList.contains('lsp-vnc-keys')`, 10_000);
    },
    /** The picture as it is drawn. */
    rect: () => app.run(`(() => { const r = document.querySelector('.cua-pic-big>img').getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`),
    said: () => app.run(`document.querySelector('.cua-big .lsp-said')?.textContent.trim()`),
    key: async (key, code, more = {}) => {
      const text = key.length === 1 && !more.modifiers ? { text: key } : {};
      await app.send("Input.dispatchKeyEvent", { type: text.text ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode: more.vk ?? (key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0), ...text, ...more });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, ...more });
    },
    mouse: (type, x, y, more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, ...more }),
    touch: (type, points) => app.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) }),
    shot: async (name) => {
      if (!SHOTS) return;
      const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 80 });
      writeFileSync(join(SHOTS, `${name}.jpg`), Buffer.from(g.data, "base64"));
    },
    /** Kept in Dark and in Light, turned as another window of the app turns it: nothing on the page is made again. */
    shots: async (name) => {
      if (!SHOTS) return;
      const turn = async (to) => {
        await app.run(`(() => { const [key, newValue] = ['pill.theme', ${J(to)}]; localStorage.setItem(key, newValue); window.dispatchEvent(new StorageEvent('storage', { key, newValue, storageArea: localStorage })); return true; })()`);
        await app.until(`document.documentElement.dataset.mode === ${J(to === "light" ? "paper" : "ink")}`, 5_000);
        await wait(300);
      };
      await w.shot(`${name}-dark`);
      await turn("light");
      await w.shot(`${name}-light`);
      await turn("dark");
    },
    lint: async (at) => {
      // The view is laid over the turns: a control of theirs wholly behind it is not on screen, so it is not measured
      // for a finger. One that shows past the view's edge still is.
      await app.run(`(() => { const big = document.querySelector('.cua-big'); if (!big) return 0; const v = big.getBoundingClientRect(); const behind = [...document.querySelectorAll('.th.pane .msgs button, .th.pane .msgs a[href]')].filter((e) => { const r = e.getBoundingClientRect(); return !e.closest('[inert]') && r.top >= v.top && r.bottom <= v.bottom && r.left >= v.left && r.right <= v.right; }); for (const e of behind) { e.inert = true; e.dataset.behind = ''; } return behind.length; })()`);
      const found = [...((await app.run(FLOORS_EXPR(finger)))?.issues ?? []), ...((await app.run(UUX_EXPR)) ?? [])].filter((f) => /cua|lsp/.test(`${f.key ?? ""} ${f.detail ?? ""}`) || f.rule === "horizontal-overflow");
      await app.run(`(() => { for (const e of document.querySelectorAll('[data-behind]')) { e.inert = false; delete e.dataset.behind; } return true; })()`);
      assert.deepEqual(found, [], at);
      const out = await app.run(`(() => { const big = document.querySelector('.cua-big'); const r = big?.getBoundingClientRect(); return big ? [...big.querySelectorAll('.cua-hd button, .cua-hd .lsp-said')].filter((b) => b.getClientRects().length && b.textContent + b.getAttribute('aria-label')).map((b) => [b, b.getBoundingClientRect()]).filter(([, b]) => b.left < r.left - 0.5 || b.right > r.right + 0.5).map(([b]) => b.textContent) : []; })()`);
      assert.deepEqual(out, [], `${at}: nothing of its head runs past the view`);
      const rows = await app.run(`(() => { const hd = document.querySelector('.cua-big > .cua-hd'); if (!hd) return null; const mid = (e) => { const r = e.getBoundingClientRect(); return Math.round(r.top + r.height / 2); }; const all = [...hd.querySelectorAll('.cua-h, .lsp-said, button')].filter((e) => e.getClientRects().length); return { title: mid(hd.querySelector('.cua-h')), close: mid(hd.querySelector('.cua-big-x')), rows: [...new Set(all.map(mid).sort((a, b) => a - b).filter((y, i, ys) => !i || y - ys[i - 1] > 4))].length }; })()`);
      if (rows) assert.ok(rows.rows <= 2 && Math.abs(rows.close - rows.title) <= 2, `${at}: its close beside its title, its actions on one row at most: ${J(rows)}`);
    },
  };
  return w;
}

test("on a desktop: taken over, driven with a mouse and the keys, and handed back", { skip: SKIP, timeout: 240_000 }, async (t) => {
  const w = await world(t.signal, { width: 1440, height: 900 }, false);
  const { app } = w;
  try {
    await w.hold();
    await app.until(`!!${drawn(".cua-open img")}`, 15_000);
    await w.shots("desktop-tile");
    await w.big();
    await app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 5_000);
    // Watched, a press and a key do nothing.
    let r = await w.rect();
    await w.mouse("mousePressed", r.x + 50, r.y + 50);
    await w.mouse("mouseReleased", r.x + 50, r.y + 50);
    await w.shots("desktop-big");
    await w.take();
    assert.equal(await w.said(), "You're in control");
    assert.deepEqual(await w.inputs(), []);
    await w.lint("the enlarged view, driven");
    await w.shots("desktop-big-driving");
    await w.still("a desktop");
    assert.equal(await w.composer(), true, "a mouse's composer stays");

    // A press lands where it is on the picture; one on the ground beside it nowhere.
    r = await w.rect();
    assert.ok(Math.abs(r.w / r.h - 1.6) < 0.02, `the picture whole, in its own shape: ${J(r)}`);
    const near = (a, b) => assert.ok(Math.abs(a - b) < 0.005, `${a} is not ${b}`);
    const press = async (fx, fy, more = {}) => {
      for (const type of ["mousePressed", "mouseReleased"]) await w.mouse(type, r.x + r.w * fx, r.y + r.h * fy, more);
    };
    await press(0.25, 0.5);
    let [one] = await w.got(0, 1);
    assert.deepEqual([one.kind, one.button, one.count], ["click", "left", 1]);
    near(one.x, 0.25);
    near(one.y, 0.5);
    await press(0.5, 0.5);
    await press(0.5, 0.5, { clickCount: 2 });
    const twice = await w.clicks(1, 2);
    await wait(400);
    assert.equal((await w.inputs()).slice(1).reduce((sum, e) => sum + e.count, 0), 2, `two presses are two clicks, never three: ${J(twice)}`);
    let n = (await w.inputs()).length;
    await press(0.5, 0.75, { button: "right" });
    [one] = await w.got(n++, 1);
    assert.deepEqual([one.button, one.count], ["right", 1]);
    await w.mouse("mousePressed", r.x + r.w * 0.1, r.y + r.h * 0.2);
    await w.mouse("mouseMoved", r.x + r.w * 0.3, r.y + r.h * 0.3, { buttons: 1 });
    await w.mouse("mouseReleased", r.x + r.w * 0.6, r.y + r.h * 0.4);
    [one] = await w.got(n++, 1);
    assert.equal(one.kind, "drag");
    near(one.x1, 0.1);
    near(one.y2, 0.4);
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: r.x + r.w / 2, y: r.y + r.h / 2, deltaX: 0, deltaY: 300 });
    [one] = await w.got(n++, 1);
    assert.deepEqual([one.kind, one.dx, one.dy], ["scroll", 0, 3]);

    // The keys are the machine's: none of Pill's shortcuts, Escape among them.
    for (const c of "hey") await w.key(c, `Key${c.toUpperCase()}`);
    await w.key("Enter", "Enter", { vk: 13 });
    await w.key("Escape", "Escape", { vk: 27 });
    await w.key("k", "KeyK", { modifiers: 2 });
    await app.run(`(() => { const d = new DataTransfer(); d.setData('text/plain', 'pasted é'); document.activeElement.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    const typed = await w.got(n, 5);
    assert.deepEqual(typed, [
      { kind: "type_text", text: "hey" },
      { kind: "press_key", key: "enter" },
      { kind: "press_key", key: "escape" },
      { kind: "press_key", key: "k", modifiers: ["ctrl"] },
      { kind: "type_text", text: "pasted é" },
    ]);
    assert.equal(await app.run(`!!document.querySelector('.cua-big') && !document.querySelector('.cmdk, [role="dialog"][aria-modal="true"]')`), true, "the view stays, and no palette opened");

    // What did not go is said; refused as not driving, it is taken over again and sent once.
    n += 5;
    await app.run(`(() => { const p = __pill.the(); const input = p.cuaInput.bind(p); let nth = 0; p.cuaInput = (...a) => (nth++ ? ((p.cuaInput = input), Promise.reject(new Error('Take over this screen first'))) : Promise.reject(new Error('the line dropped'))); return true; })()`);
    await w.key("x", "KeyX");
    await w.toast("Couldn't send input");
    await wait(500);
    await w.shots("desktop-big-not-sent");
    await w.key("y", "KeyY");
    assert.deepEqual(await w.got(n, 1), [{ kind: "type_text", text: "y" }]);
    assert.equal(await w.said(), "You're in control");
    // A long paste goes whole, in its order; one too long not at all, and that is said.
    const paste = (chars) => app.run(`(() => { const d = new DataTransfer(); d.setData('text/plain', 'z'.repeat(${chars})); document.activeElement.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    await paste(8 * 4096 + 1);
    await w.toast("Too long to paste at once");
    await paste(8 * 4096);
    await w.key("Enter", "Enter", { vk: 13 });
    const pieces = await w.got(n + 1, 9);
    assert.deepEqual(pieces.map((e) => e.text?.length ?? e.key), [...Array(8).fill(4096), "enter"]);

    // Out by keyboard, and back to the agent by the button.
    await w.key("Escape", "Escape", { vk: 27, modifiers: 8 });
    await app.until(`document.activeElement === ${TAKE}`, 3_000);
    await w.click(".cua-big .lsp-takeover");
    await app.until(`${TAKE}?.textContent.trim() === 'Take over' && !document.querySelector('.cua-drive')`, 10_000);
    const count = (await w.inputs()).length;
    await press(0.5, 0.5);
    await wait(500);
    assert.equal((await w.inputs()).length, count, "handed back, nothing more is told");

    // Taken again, and the view closed: it goes back by itself.
    await w.take();
    await w.click(".cua-big-x");
    await app.until(`!document.querySelector('.cua-big')`, 3_000);
    await app.until(`!${drawn(".lsp-takeover")}`, 10_000);
    await w.big();
    await app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 10_000);

    // Let go by its thread while it is driven: the view goes with it.
    await w.take();
    await w.letGo();
    await app.until(`!document.querySelector('.cua-big')`, 10_000);
  } finally {
    await app.close();
  }
});

test("with the preview hidden the agent is still held back from its line, and a hub that does not offer it shows none", { skip: SKIP, timeout: 240_000 }, async (t) => {
  const w = await world(t.signal, { width: 1440, height: 900 }, false);
  const { app } = w;
  try {
    await app.run(`(localStorage.setItem('pill.cua.hidden', ${J(J([w.thread]))}), location.reload(), true)`);
    await app.until(`!!document.querySelector('.th.pane .msgs')`, 30_000);
    await w.hold();
    const BAR = `document.querySelector('.cua-wl .lsp-takeover')`;
    await app.until(`${BAR}?.textContent.trim() === 'Take over'`, 15_000);
    await w.shots("desktop-hidden");
    await w.click(".cua-wl .lsp-takeover");
    await app.until(`${BAR}?.textContent.trim() === 'Hand back' && document.querySelector('.cua-wl-t').textContent.trim() === "You're in control"`, 10_000);
    await w.lint("the hidden preview's line");
    await w.shots("desktop-hidden-held");
    await w.click(".cua-wl .lsp-takeover");
    await app.until(`${BAR}?.textContent.trim() === 'Take over'`, 10_000);
  } finally {
    await app.close();
  }
  const off = await world(t.signal, { width: 1440, height: 900 }, false, "-cua_takeover");
  try {
    await off.hold();
    await off.app.until(`!!${drawn(".cua-open img")}`, 15_000);
    await off.big();
    assert.equal(await off.app.run(`!!document.querySelector('.lsp-takeover, .cua-big.lsp-big, .cua-drive')`), false, "as it was before it");
    // Taken over all the same (from before the hub stopped offering it): said, and nothing of it is the owner's to press.
    await off.other("human");
    await off.app.until(`document.querySelector('.cua-big .lsp-said')?.textContent.trim() === 'Taken over'`, 10_000);
    assert.deepEqual(await off.hands(), []);
    await off.click(".cua-big-x");
    await off.app.until(`${drawn(".cua-pv .cua-line")}?.textContent.trim() === 'Taken over'`, 5_000);
    assert.deepEqual(await off.hands(), []);
  } finally {
    await off.app.close();
  }
});

for (const view of [
  { name: "tablet", width: 834, height: 1194, keys: 404 },
  { name: "phone", width: 390, height: 844, keys: 336 },
]) {
  test(`on a ${view.name}: taken over and driven with fingers`, { skip: SKIP, timeout: 240_000 }, async (t) => {
    const w = await world(t.signal, { width: view.width, height: view.height }, true);
    const { app } = w;
    try {
      await w.hold();
      await app.until(`!!${drawn(".cua-stop")}`, 15_000);
      await w.shots(`${view.name}-rest`);
      if (view.name === "phone") {
        await w.click(".cua-fb");
        await app.until(`!!${drawn(".lsp-expand")}`, 5_000);
        await w.lint("the opened fold");
        await w.shots("phone-open");
        await w.click(".cua-fb");
      }
      await w.big();
      assert.equal(await w.composer(), true, "watched, the composer stays");
      await w.take();
      assert.equal(await w.composer(), false, "driven with a finger, it steps back");
      await w.still(view.name);
      await w.lint(`${view.name}, driven`);
      await w.shots(`${view.name}-driving`);
      const small = await app.run(`[...document.querySelectorAll('.cua-big button')].filter((b) => b.getClientRects().length && b.getBoundingClientRect().height < 43.5).map((b) => b.textContent || b.getAttribute('aria-label'))`);
      assert.deepEqual(small, [], "a finger's targets");

      // The keyboard up: the picture as wide as it was, all of it and of its buttons over the keys.
      const r = await w.rect();
      await w.click(".cua-big .lsp-keys");
      await w.keys(view.width, view.height - view.keys);
      assert.equal(await w.composer(), false);
      const over = await w.rect();
      assert.ok(Math.abs(over.w - r.w) < 1 && over.y >= 0 && over.y + over.h <= view.height - view.keys, `over the keys: ${J([r, over])}`);
      const under = await app.run(`[...document.querySelectorAll('.cua-big button')].filter((b) => b.getClientRects().length && b.getBoundingClientRect().bottom > ${view.height - view.keys}).map((b) => b.textContent || b.getAttribute('aria-label'))`);
      assert.deepEqual(under, [], "no button under the keys");
      await w.lint(`${view.name}, driven with the keyboard up`);
      await w.shots(`${view.name}-driving-keyboard`);
      await w.keys();
      const back = await w.rect();
      for (const k of ["x", "y", "w", "h"]) assert.ok(Math.abs(back[k] - r[k]) < 0.5, `the keys gone, as it was: ${J([r, back])}`);

      const at = (fx, fy) => [r.x + r.w * fx, r.y + r.h * fy];
      const tap = async (p) => (await w.touch("touchStart", [p]), await w.touch("touchEnd", []));
      await tap(at(0.5, 0.5));
      const [one] = await w.got(0, 1);
      assert.deepEqual([one.kind, one.button, one.count], ["click", "left", 1]);
      assert.ok(Math.abs(one.x - 0.5) < 0.01 && Math.abs(one.y - 0.5) < 0.01, J(one));
      await wait(500);
      await tap(at(0.5, 0.5));
      await tap(at(0.5, 0.5));
      await w.clicks(1, 2);
      await wait(400);
      assert.equal((await w.inputs()).slice(1).reduce((sum, e) => sum + e.count, 0), 2, "two taps are two clicks, never three");
      let n = (await w.inputs()).length;
      // A long press is the other button; one finger drags; two scroll what is under them.
      await w.touch("touchStart", [at(0.4, 0.4)]);
      await wait(650);
      await w.touch("touchEnd", []);
      assert.deepEqual((await w.got(n++, 1)).map((e) => e.button), ["right"]);
      await w.touch("touchStart", [at(0.2, 0.2)]);
      await w.touch("touchMove", [at(0.4, 0.3)]);
      await w.touch("touchMove", [at(0.6, 0.4)]);
      await w.touch("touchEnd", []);
      assert.equal((await w.got(n++, 1))[0].kind, "drag");
      const two = (dy) => [[r.x + r.w * 0.4, r.y + r.h * 0.6 - dy], [r.x + r.w * 0.6, r.y + r.h * 0.6 - dy]];
      await w.touch("touchStart", two(0));
      for (const dy of [20, 50, 80]) await w.touch("touchMove", two(dy));
      await w.touch("touchEnd", []);
      const scrolled = (await w.got(n, 1))[0];
      assert.ok(scrolled.kind === "scroll" && scrolled.dy > 0, `fingers up scroll down: ${J(scrolled)}`);

      // Pinched larger, a tap still lands where it is seen.
      await w.touch("touchStart", [at(0.45, 0.5), at(0.55, 0.5)]);
      for (const by of [0.1, 0.15, 0.2]) await w.touch("touchMove", [at(0.5 - by, 0.5), at(0.5 + by, 0.5)]);
      await w.touch("touchEnd", []);
      const big = await w.rect();
      assert.ok(big.w > r.w * 1.5, `zoomed: ${J([r, big])}`);
      const before = (await w.inputs()).length;
      await tap(at(0.5, 0.5));
      const [zoomed] = await w.got(before, 1);
      const want = [(r.x + r.w * 0.5 - big.x) / big.w, (r.y + r.h * 0.5 - big.y) / big.h];
      assert.ok(Math.abs(zoomed.x - want[0]) < 0.01 && Math.abs(zoomed.y - want[1]) < 0.01, `${J(zoomed)} is not ${J(want)}`);

      // Its keyboard types into the machine, Backspace too.
      await w.click(".cua-big .lsp-keys");
      await app.until(`document.activeElement?.getAttribute('inputmode') === 'text'`, 3_000);
      const from = (await w.inputs()).length;
      await app.send("Input.insertText", { text: "hi" });
      await app.run(`(() => { const f = document.activeElement; f.value = f.value.slice(0, -1); f.dispatchEvent(new InputEvent('input', { inputType: 'deleteContentBackward', bubbles: true })); return true; })()`);
      assert.deepEqual(await w.got(from, 2), [{ kind: "type_text", text: "hi" }, { kind: "press_key", key: "backspace" }]);
      await w.click(".cua-big .lsp-takeover");
      await app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 10_000);
      assert.equal(await w.composer(), true, "and is back with the agent's turn");

      // Another device drives it: the composer is this one's still.
      await w.other("human");
      await app.until(`document.querySelector('.cua-big .lsp-said')?.textContent.trim() === 'Taken over elsewhere' && !!document.querySelector('.cua-big .cua-here')`, 10_000);
      assert.equal(await w.composer(), true);
      await w.lint(`${view.name}, taken over elsewhere`);
      await w.shots(`${view.name}-big-elsewhere`);
      await w.click(".cua-big-x");
      await app.until(`!document.querySelector('.cua-big')`, 3_000);
      await w.lint(`${view.name}'s preview, taken over elsewhere`);
      await w.shots(`${view.name}-elsewhere`);
    } finally {
      await app.close();
    }
  });
}

for (const view of [
  { name: "desktop", width: 1440, height: 900 },
  { name: "phone", width: 390, height: 844, finger: true },
]) {
  test(`on a ${view.name}, a member who is not the owner reads who drives and is offered nothing`, { skip: SKIP, timeout: 240_000 }, async (t) => {
    const w = await world(t.signal, { width: view.width, height: view.height }, !!view.finger);
    const { app } = w;
    try {
      await w.hold();
      await app.until(`!!${drawn(".cua-stop")}`, 15_000);
      await w.other("human");
      await app.until(`!!${drawn(".lsp-takeover")}`, 10_000);
      assert.equal(await w.demote(), true);
      await app.until(`!${drawn(".lsp-takeover")}`, 5_000);
      const said = (sel) => app.run(`${drawn(sel)}?.textContent`);
      assert.match(await said(view.finger ? ".cua-fold .cua-fh" : ".cua-pv .cua-line"), /Taken over(?! elsewhere)/);
      assert.deepEqual(await w.hands(), [], "its preview");
      await w.lint("a member's preview, taken over");
      await w.shots(`member-${view.name}-held`);
      if (view.finger) {
        await w.click(".cua-fb");
        await app.until(`!!${drawn(".lsp-expand")}`, 5_000);
        assert.deepEqual(await w.hands(), [], "its fold, open");
        await w.shots(`member-${view.name}-open-held`);
        await w.click(".cua-fb");
      }
      await w.big();
      assert.equal(await w.said(), "Taken over");
      assert.deepEqual(await w.hands(), [], "its enlarged view");
      await w.lint("a member's enlarged view, taken over");
      await w.shots(`member-${view.name}-big-held`);
      // A press on the picture, where the owner's joins.
      const r = await w.rect();
      for (const type of ["mousePressed", "mouseReleased"]) await w.mouse(type, r.x + r.w / 2, r.y + r.h / 2);
      await w.click(".cua-big-x");
      if (!view.finger) {
        await w.click(".cua-min");
        await app.until(`!!${drawn(".cua-bar")}`, 5_000);
        assert.match(await said(".cua-bar"), /Taken over(?! elsewhere)/);
        assert.deepEqual(await w.hands(), [], "its bar");
        await w.mini();
        assert.match(await said(".map-cap"), /Taken over/);
        assert.deepEqual(await w.hands(), [], "the mini pill");
      }
      await wait(500);
      assert.equal(await app.run("__tookOver"), 0, "nothing was asked of the hub");
      assert.deepEqual(await w.inputs(), []);
      // And while its agent drives: nothing to take over with either.
      await app.run(`(__pill.the().send("thread.cua_takeover", { thread: ${J(w.thread)}, mode: "agent" }).answer.then(() => true))`);
      await wait(1_000);
      assert.deepEqual(await w.hands(), []);
    } finally {
      await app.close();
    }
  });
}

test("in the mini pill: taken over is said, and handed back from there", { skip: SKIP, timeout: 240_000 }, async (t) => {
  const w = await world(t.signal, { width: 1440, height: 900 }, false);
  const { app } = w;
  try {
    await w.hold();
    await app.until(`!!${drawn(".cua-open img")}`, 15_000);
    await w.other("human");
    await app.until(`!!${drawn(".cua-pv .lsp-takeover")}`, 10_000);
    await w.mini();
    await app.until(`${drawn(".map .map-held")}?.textContent.trim() === 'Taken over' && !!${drawn(".map .map-hand")}`, 5_000);
    await w.shots("desktop-mini-held");
    await w.click(".map .map-hand");
    await app.until(`!${drawn(".map .map-hand")} && !${drawn(".map .map-held")}`, 10_000);
  } finally {
    await app.close();
  }
});

test("taken over elsewhere: said so, joined by a press, and handed back from the preview", { skip: SKIP, timeout: 240_000 }, async (t) => {
  const w = await world(t.signal, { width: 1100, height: 900 }, false);
  const { app } = w;
  try {
    await w.hold();
    await app.until(`!!${drawn(".cua-open img")}`, 15_000);
    const { other } = w;
    await other("human");
    await app.until(`${drawn(".cua-pv .lsp-takeover")}?.textContent.trim() === 'Hand back' && ${drawn(".cua-pv .cua-line")}?.textContent.trim() === 'Taken over elsewhere'`, 10_000);
    await w.lint("the strip, taken over elsewhere");
    await w.shots("desktop-strip-elsewhere");
    await w.big();
    assert.equal(await w.said(), "Taken over elsewhere");
    assert.equal(await app.run(`!!document.querySelector('.cua-drive')`), false, "watched alone until this device takes it too");
    await w.click(".lsp-join");
    await app.until(`!!document.querySelector('.cua-big[data-driving] .cua-drive')`, 10_000);
    assert.equal(await w.said(), "You're in control");
    await other("agent");
    await app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 10_000);
    await w.click(".cua-big-x");
    await other("human");
    await app.until(`!!${drawn(".cua-pv .lsp-takeover")}`, 10_000);
    await w.click(".cua-pv .lsp-takeover");
    await app.until(`!${drawn(".cua-pv .lsp-takeover")}`, 10_000);
  } finally {
    await app.close();
  }
});
