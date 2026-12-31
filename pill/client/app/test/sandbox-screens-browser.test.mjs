// A cloud sandbox's screen in the built app, in Chrome, against a stand-in for its VNC server (`src/demo/fakeScreen.ts`):
// drawn by the app's own client over the newest picture, watched with nothing sent, moved to the enlarged view on the same
// line, taken over (its keys, presses, paste and fingers heard by the machine and by nothing of Pill's), and handed back
// by the button, by closing the view, and by the hub. And Settings: Windows allowed by its switch, sent alone.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { cmd, openApp, rows } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** Chrome started as a touch screen, so `(pointer: coarse)` holds. */
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

const shown = (sel) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length)`;
const LIVE = `!!document.querySelector('.lsp-live-wrap[data-streaming]:not([data-dim]) .lsp-vnc canvas')`;
const TAKE = `document.querySelector('.lsp-big .lsp-takeover')`;

// Two apps, each shared by its suite from `before`, whose own signal node:test never aborts: these take the file's.
const stop = new AbortController();
after(() => stop.abort());

async function world(opts) {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "sandbox_screens" }, () => openApp({ ...opts, quiet: true, listen: true, signal: stop.signal }));
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Check the ledger's export", harness: "claude-code" }).answer`);
  assert.equal(made?.ok, true, J(made));
  const thread = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${J(thread)}) && !!__pill.sessions`, 15_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
  const w = {
    app,
    click: (sel) => app.run(`(() => { const el = ${shown(sel)}; el?.click(); return !!el; })()`),
    show: async (name, more = {}) => {
      await app.run(`__pill.sessions.clear()`);
      await app.run(`__pill.sessions.fixture(${J(name)}, ${J({ thread, ...more })}).then(() => true)`);
      await app.until(`!!document.querySelector('.lsp')`, 10_000);
    },
    sent: async (what) => (await app.run(`__pill.sessions.sent()`)).filter(([name]) => !what || name === what).map(([, said]) => said),
    count: async () => (await app.run(`__pill.sessions.sent()`)).length,
    big: async () => {
      if (await app.run(`!!${shown(".lsp.cua-fold:not([data-open])")}`)) await w.click(".lsp .cua-fb");
      if (!(await w.click(".lsp .cua-open"))) await w.click(".lsp .lsp-expand");
      await app.until(`!!document.querySelector('.lsp-big')`, 5_000);
    },
    take: async () => {
      await app.until(`${LIVE} && ${TAKE}?.getAttribute('aria-disabled') !== 'true'`, 10_000);
      await w.click(".lsp-big .lsp-takeover");
      await app.until(`${TAKE}?.textContent.trim() === 'Hand back' && document.activeElement?.classList.contains('lsp-vnc-keys')`, 5_000);
    },
    key: async (key, code, more = {}) => {
      const text = key.length === 1 && !more.modifiers ? { text: key } : {};
      await app.send("Input.dispatchKeyEvent", { type: text.text ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode: more.vk ?? (key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0), ...text, ...more });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, ...more });
    },
    // Once a frame was painted since: what a person sees, and so aims at.
    painted: () => app.run(`new Promise((r) => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = () => r(true); c.port2.postMessage(0); }))`),
    // Where the screen is drawn, in what, and at what size of its own: said beside a press that landed elsewhere.
    drawn: () => app.run(`(() => { const at = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map((n) => Math.round(n * 10) / 10); }; const c = document.querySelector('.lsp-vnc-in>div:not(.lsp-vnc-last) canvas'); return { canvas: at(c), style: c && [c.style.width, c.style.height], own: c && [c.width, c.height], host: at(document.querySelector('.lsp-vnc')), stage: at(document.querySelector('.lsp-big .cua-pic-big')), window: [innerWidth, innerHeight], big: !!document.querySelector('.lsp-big') }; })()`),
    head: () => app.run(`document.querySelector('.lsp-big > .cua-hd')?.innerText.replace(/\\s+/g, ' ').trim()`),
  };
  return w;
}

describe("a cloud sandbox's screen, with a mouse", { skip: process.env.CHROME ? false : "CHROME is not set" }, () => {
  let w;
  before(async () => (w = await world({ hover: true })), { timeout: 120_000 });
  after(() => w?.app.close());

  test("it draws over its picture, sends nothing while it is watched, and moves to the enlarged view on the same line", async () => {
    await w.show("win");
    await w.app.until(LIVE, 10_000);
    const opened = (await w.sent("vnc.open")).length;
    await w.app.until(`getComputedStyle(document.querySelector('.lsp .cua-img')).opacity === '0'`, 3_000);
    assert.equal(await w.app.run(`${shown(".lsp-live-wrap")}.inert`), true);
    await w.big();
    await w.app.until(`${LIVE} && !!document.querySelector('.lsp-big .lsp-vnc canvas')`, 5_000);
    assert.equal((await w.sent("vnc.open")).length, opened, "never connected anew");
    assert.equal(await w.app.run(`document.querySelectorAll('.lsp-vnc').length`), 1, "one viewer a page");
    const at = await w.app.run(`(() => { const r = document.querySelector('.lsp-big canvas').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await w.app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    await w.app.run(`document.querySelector('.lsp-vnc-keys').focus()`);
    await w.key("a", "KeyA");
    await wait(300);
    assert.deepEqual([...(await w.sent("vnc.pointer")), ...(await w.sent("vnc.key"))], [], "a press and a key on a watched screen do nothing");
    assert.match(await w.head(), /^Ledger export check Windows Take over Stop$/, "its label, its OS, and no word for live");
  });

  test("taken over: every key is the machine's, and none of Pill's", async () => {
    await w.show("win");
    await w.big();
    await w.take();
    assert.deepEqual((await w.sent("integration_session.takeover")).at(-1).mode, "human");
    assert.match(await w.head(), /You're in control Hand back Stop$/);
    await w.key("h", "KeyH");
    await w.key("Escape", "Escape", { vk: 27 });
    await w.key("Tab", "Tab", { vk: 9 });
    // Search's own shortcut, heard by Pill anywhere else.
    await w.app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Control", code: "ControlLeft", windowsVirtualKeyCode: 17, modifiers: 2 });
    await w.key("k", "KeyK", { modifiers: 2 });
    await w.app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Control", code: "ControlLeft", windowsVirtualKeyCode: 17 });
    await wait(300);
    const keys = (await w.sent("vnc.key")).map((k) => `${k.down ? "+" : "-"}${k.keysym.toString(16)}`);
    assert.deepEqual(keys, ["+68", "-68", "+ff1b", "-ff1b", "+ff09", "-ff09", "+ffe3", "+6b", "-6b", "-ffe3"]);
    assert.equal(await w.app.run(`!!document.querySelector('.lsp-big') && !document.querySelector('.sch, [role=dialog][aria-modal=true]')`), true, "Escape closed nothing, Search did not open");
    assert.equal(await w.app.run(`document.activeElement?.classList.contains('lsp-vnc-keys')`), true, "Tab kept the keys here");
  });

  test("a press lands where it was made; a paste goes as the person's own", async () => {
    await w.show("win");
    await w.big();
    await w.take();
    await w.painted();
    const before = await w.drawn();
    const r = await w.app.run(`(() => { const r = document.querySelector('.lsp-big canvas').getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
    const at = { x: r.x + r.w / 4, y: r.y + r.h / 2 };
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await w.app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    await wait(200);
    const down = (await w.sent("vnc.pointer")).find((p) => p.buttons === 1);
    assert.ok(down && Math.abs(down.x - 320) <= 3 && Math.abs(down.y - 400) <= 3, `${J(down)} for a press at ${J(at)}; drawn when it was aimed ${J(before)}, now ${J(await w.drawn())}`);
    assert.equal((await w.sent("vnc.pointer")).at(-1).buttons, 0, "let up");
    await w.app.run(`(() => { const d = new DataTransfer(); d.setData("text/plain", "INV-1044"); document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    await wait(200);
    assert.deepEqual((await w.sent("vnc.paste")).map((p) => p.text), ["INV-1044"]);
  });

  test("enlarged and closed again, every frame painted has the screen at its stage's size, so a press at once lands where it was made", async () => {
    await w.show("win");
    await w.app.until(LIVE, 10_000);
    // The canvas beside what holds it, in each of the ten frames after a press, read once the frame was painted.
    const frames = (sel) => w.app.run(`(async () => {
      const seen = [];
      const el = ${shown(sel)};
      if (!el) return null;
      el.click();
      for (let i = 0; i < 10; i++) {
        await new Promise((r) => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = r; c.port2.postMessage(0); }));
        const c = document.querySelector('.lsp-vnc-in>div:not(.lsp-vnc-last) canvas')?.getBoundingClientRect(), h = document.querySelector('.lsp-vnc')?.getBoundingClientRect();
        if (c && h && h.width) seen.push([!!document.querySelector('.lsp-big .lsp-vnc'), Math.round(c.width), Math.round(h.width), Math.round(c.left - h.left), Math.round(c.top - h.top)]);
      }
      return seen;
    })()`);
    const off = (seen) => seen.filter(([, c, h, x, y]) => Math.abs(c - h) > 2 || Math.abs(x) > 2 || Math.abs(y) > 2);
    const card = await w.drawn();
    const opened = await frames((await w.app.run(`!!${shown(".lsp .cua-open")}`)) ? ".lsp .cua-open" : ".lsp .lsp-expand");
    assert.ok(opened?.some(([big]) => big), J(opened));
    assert.ok(opened.at(-1)[2] > card.host[2] * 1.5, `it grew from ${J(card)}: ${J(opened)}`);
    assert.deepEqual(off(opened), [], `enlarged: ${J(opened)}`);
    const closed = await frames(".lsp-big .cua-big-x");
    assert.ok(closed?.some(([big]) => !big), J(closed));
    assert.deepEqual(off(closed), [], `closed: ${J(closed)}`);
  });

  test("left Control and left Alt leave the screen for Hand back; handed back, nothing more is sent", async () => {
    await w.show("win");
    await w.big();
    await w.take();
    await w.app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Control", code: "ControlLeft", windowsVirtualKeyCode: 17, modifiers: 2, location: 1 });
    await w.app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Alt", code: "AltLeft", windowsVirtualKeyCode: 18, modifiers: 3, location: 1 });
    await w.app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Alt", code: "AltLeft", windowsVirtualKeyCode: 18, modifiers: 2, location: 1 });
    await w.app.until(`document.activeElement === ${TAKE}`, 3_000);
    assert.match(await w.app.run(`document.querySelector('.lsp-vnc-keys').getAttribute('aria-description')`), /left Control and left Alt/);
    await w.click(".lsp-big .lsp-takeover");
    await w.app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 5_000);
    assert.equal((await w.sent("integration_session.takeover")).at(-1).mode, "agent");
    assert.equal(await w.app.run(`document.activeElement === ${TAKE}`), true, "the same button, still focused");
    const n = (await w.sent("vnc.key")).length;
    await w.app.run(`document.querySelector('.lsp-vnc-keys').focus()`);
    await w.key("z", "KeyZ");
    await wait(200);
    assert.equal((await w.sent("vnc.key")).length, n);
  });

  test("closing the view hands back; the compact form never says otherwise", async () => {
    await w.show("win");
    await w.big();
    await w.take();
    await w.click(".lsp-big .cua-big-x");
    await w.app.until(`!document.querySelector('.lsp-big')`, 3_000);
    assert.deepEqual((await w.sent("integration_session.takeover")).slice(-2).map((x) => x.mode), ["human", "agent"]);
    await w.app.until(`!!${shown(".lsp .lsp-shots")}`, 3_000);
  });

  test("refused, or never done: back to watching, and said once", async () => {
    await w.show("win", { takes: { human: "refused" } });
    await w.big();
    await w.app.until(`${LIVE} && ${TAKE}?.getAttribute('aria-disabled') !== 'true'`, 10_000);
    await w.click(".lsp-big .lsp-takeover");
    await w.app.until(`document.body.innerText.includes("Couldn't take over")`, 5_000);
    assert.equal(await w.app.run(`${TAKE}.textContent.trim()`), "Take over");
    await w.show("win", { takes: { human: "silent" } });
    await w.big();
    await w.app.until(`${LIVE} && ${TAKE}?.getAttribute('aria-disabled') !== 'true'`, 10_000);
    await w.click(".lsp-big .lsp-takeover");
    await w.app.until(`${TAKE}?.textContent.trim() === 'Taking over' && ${TAKE}.getAttribute('aria-busy') === 'true'`, 2_000);
    await w.app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 12_000);
    assert.equal((await w.sent("integration_session.takeover")).at(-1).mode, "agent", "one still on its way is given back");
    // Closed while it is on its way: given back, and nothing said of a hand back that had nothing to give.
    await w.click(".lsp-big .lsp-takeover");
    await w.click(".lsp-big .cua-big-x");
    await wait(300);
    assert.equal((await w.sent("integration_session.takeover")).at(-1).mode, "agent");
    assert.equal(await w.app.run(`document.body.innerText.includes("Couldn't hand back")`), false);
    await w.big();
    await w.app.until(`${LIVE} && ${TAKE}?.getAttribute('aria-disabled') !== 'true'`, 5_000);
  });

  test("held from another device: said and handed back from the compact form", async () => {
    await w.show("win_control");
    await w.app.until(`${shown(".lsp")}?.innerText.includes("You're in control")`, 5_000);
    assert.equal(await w.app.run(`!!${shown(".lsp .lsp-shots")}`), false);
    await w.click(".lsp .lsp-takeover");
    await w.app.until(`!!${shown(".lsp .lsp-shots")}`, 5_000);
    assert.equal((await w.sent("integration_session.takeover")).at(-1).mode, "agent");
    await w.show("win_shared");
    await w.app.until(`${shown(".lsp")}?.innerText.includes("Shared control")`, 5_000);
  });

  test("taken over elsewhere: nothing goes from here, nor the keys to it, until this device asks for it", async () => {
    await w.show("win");
    await w.big();
    await w.app.until(LIVE, 10_000);
    const told = async () => [...(await w.sent("vnc.key")), ...(await w.sent("vnc.pointer")), ...(await w.sent("vnc.paste"))].length;
    const from = await told();
    const at = await w.app.run(`(() => { const r = document.querySelector('.lsp-big canvas').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await w.app.run(`document.activeElement?.blur()`);
    await w.app.run(`__pill.sessions.control("human")`);
    await w.app.until(`document.querySelector('.lsp-big .lsp-said')?.textContent.trim() === "You're in control"`, 5_000);
    await wait(200);
    assert.equal(await w.app.run(`document.activeElement?.classList.contains('lsp-vnc-keys')`), false, "the keys stay where they were");
    await w.key("a", "KeyA");
    await w.app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
    await w.app.run(`document.querySelector('.lsp-vnc-keys').focus()`);
    await w.key("b", "KeyB");
    await wait(200);
    assert.equal(await told(), from);
    // A press on the screen asks for it: that press is Pill's, the next is the machine's.
    const press = async () => { for (const type of ["mousePressed", "mouseReleased"]) await w.app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 }); };
    await press();
    await w.app.until(`document.activeElement?.classList.contains('lsp-vnc-keys') && !document.querySelector('.lsp-join')`, 3_000);
    assert.deepEqual((await w.sent("vnc.pointer")).filter((p) => p.buttons), [], "never the press that asked");
    assert.equal((await w.sent("integration_session.takeover")).length, 0, "the row is theirs still: nothing asked of the hub");
    await press();
    await w.key("c", "KeyC");
    await wait(200);
    assert.deepEqual((await w.sent("vnc.pointer")).filter((p, i, all) => p.buttons && p.buttons !== all[i - 1]?.buttons).length, 1);
    assert.deepEqual((await w.sent("vnc.key")).filter((k) => k.down).map((k) => k.keysym), [0x63]);
    // Handed back there and taken again: asked for anew here.
    await w.app.run(`__pill.sessions.control("agent")`);
    await w.app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 5_000);
    await w.app.run(`__pill.sessions.control("human")`);
    await w.app.until(`!!document.querySelector('.lsp-join')`, 5_000);
    const then = await told();
    await w.app.run(`document.querySelector('.lsp-vnc-keys').focus()`);
    await w.key("d", "KeyD");
    await wait(200);
    assert.equal(await told(), then);
    // Closed: not this device's to hand back.
    await w.click(".lsp-big .cua-big-x");
    await wait(200);
    assert.equal((await w.sent("integration_session.takeover")).length, 0);
  });

  test("the line lost while a person drives: no press, key or paste goes until it draws again, and none is kept for then", async () => {
    await w.show("win");
    await w.big();
    await w.take();
    await w.key("a", "KeyA");
    await wait(150);
    const at = await w.app.run(`(() => { const r = document.querySelector('.lsp-big canvas').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    const told = async () => [...(await w.sent("vnc.key")), ...(await w.sent("vnc.pointer")), ...(await w.sent("vnc.paste"))].length;
    const from = await told();
    assert.ok(from > 0);
    await w.app.run(`__pill.sessions.lose(4000)`);
    await w.app.until(`document.querySelector('.lsp-big .lsp-said')?.textContent.trim() === 'Reconnecting'`, 3_000);
    assert.equal(await w.app.run(`document.querySelector('.lsp-big').hasAttribute('data-driving') && ${TAKE}.textContent.trim() === 'Hand back'`), true, "the row still says a person drives");
    await w.app.run(`document.querySelector('.lsp-vnc-keys').focus()`);
    const all = async () => {
      await w.key("b", "KeyB");
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await w.app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
      await w.app.run(`(() => { const d = new DataTransfer(); d.setData("text/plain", "INV-1044"); document.querySelector('.lsp-vnc-keys').dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
    };
    await all();
    assert.equal(await w.app.run(`document.querySelector('.lsp-big .lsp-said').textContent.trim()`), "Reconnecting", "all of it while the line was down");
    await w.app.until(`${LIVE} && document.querySelector('.lsp-big .lsp-said')?.textContent.trim() === "You're in control"`, 15_000);
    await wait(300);
    assert.equal(await told(), from, "nothing said, then or after");
    await all();
    await wait(300);
    assert.deepEqual((await w.sent("vnc.key")).filter((k) => k.down).map((k) => k.keysym), [0x61, 0x62]);
    assert.deepEqual((await w.sent("vnc.paste")).map((p) => p.text), ["INV-1044"]);
    assert.equal((await w.sent("vnc.pointer")).some((p) => p.buttons === 1), true);
  });

  test("no room for another viewer, or a line the viewer cannot take: its pictures at once, asked for once, the line closed", async () => {
    for (const [line, closes] of [["full", 0], ["unfit", 1]]) {
      await w.show("win", { line });
      await w.big();
      await w.app.until(`document.querySelector('.lsp-big .lsp-said')?.textContent.trim() === 'Not live'`, 5_000);
      await wait(1_500);
      assert.deepEqual([(await w.sent("vnc.open")).length, (await w.sent("vnc.close")).length], [1, closes], `${line}: opened, and closed by the app`);
    }
  });

  test("lost after it drew: its last frame at half strength; by its pictures alone: Not live, and Screenshots for Take over", async () => {
    await w.show("win_reconnecting");
    await w.big();
    await w.app.until(`document.querySelector('.lsp-big .lsp-said')?.textContent.trim() === 'Reconnecting'`, 10_000);
    const last = await w.app.run(`(() => { const e = document.querySelector('.lsp-big .lsp-vnc-last canvas'); const r = e?.getBoundingClientRect(); return { drawn: !!r && r.width > 300, at: getComputedStyle(document.querySelector('.lsp-big .lsp-vnc')).opacity, off: ${TAKE}.getAttribute('aria-disabled') }; })()`);
    assert.deepEqual(last, { drawn: true, at: "0.5", off: "true" });
    await w.show("win_connecting", { frames: 0 });
    await w.app.until(`${shown(".lsp .lsp-none")}?.textContent.trim() === 'Connecting'`, 5_000);
    await w.show("win_frames");
    await w.big();
    assert.match(await w.head(), /Not live Screenshots \(12\) Stop$/);
    assert.equal(await w.app.run(`!!${TAKE} || !!document.querySelector('.lsp-vnc')?.isConnected || !!${shown(".lsp-live")}`), false);
  });

  test("in its provider's viewer: watched inert with nothing allowed, driven with the clipboard", async () => {
    await w.show("mac", { stream: "iframe" });
    await w.big();
    await w.app.until(`document.querySelector('.lsp-big .lsp-live-wrap[data-streaming] iframe')?.contentDocument?.documentElement.dataset.mode === 'watch'`, 10_000);
    assert.deepEqual(await w.app.run(`(() => { const f = document.querySelector('.lsp-big iframe'); return [f.getAttribute('allow'), f.closest('.lsp-live-wrap').inert, f.getAttribute('sandbox').includes('popups')]; })()`), [null, true, false]);
    await w.click(".lsp-big .lsp-takeover");
    await w.app.until(`document.querySelector('.lsp-big [data-takeover] iframe')?.contentDocument?.documentElement.dataset.mode === 'takeover'`, 10_000);
    assert.equal(await w.app.run(`document.querySelector('.lsp-big iframe').getAttribute('allow')`), "clipboard-read; clipboard-write");
  });

  test("Settings: Windows is off until it is allowed, right under macOS, and sent alone", async () => {
    const add = cmd(w.app.hub, "sandbox_provider.add", { kind: "integrated", plugin: "instabox.sh", key: "ibk_demo_0123456789abcdef" });
    assert.notEqual(add?.ok, false, J(add));
    const id = rows(w.app.hub, "workspace")[0].sandbox_providers.find((p) => p.plugin === "instabox.sh").id;
    await w.app.run(`(location.hash = ${J(`#/settings/places/sandboxes/${id}`)}, true)`);
    const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
    await w.app.until(`!!${row("Allow Windows")}`, 15_000);
    assert.deepEqual(await w.app.run(`[...${row("Supports")}.querySelectorAll('.sbx-chip')].map((c) => c.textContent.trim())`), ["Linux", "macOS", "Windows", "Android", "Screens"]);
    assert.match(await w.app.run(`${row("Allow Windows")}.innerText`), /4c\/8G–16c\/32G · License extra/);
    assert.equal(await w.app.run(`${row("Allow macOS")}.nextElementSibling === ${row("Allow Windows")}`), true);
    const sizing = () => rows(w.app.hub, "workspace")[0].sandbox_providers.find((p) => p.id === id).sizing ?? {};
    assert.equal(sizing().allow_windows, undefined);
    await w.app.run(`(${row("Allow Windows")}.querySelector('input, [role=switch]').click(), true)`);
    for (let i = 0; i < 40 && !sizing().allow_windows; i++) await wait(100);
    assert.deepEqual(sizing(), { allow_windows: true }, "and nothing else");
    // Chips alone stand as far under the name of their row on Add cloud sandboxes as they do under Supports.
    const under = (name) => w.app.run(`(() => { const l = ${row(name)}; return l.querySelector('.sbx-chip').getBoundingClientRect().top - l.querySelector('.us-row-n').getBoundingClientRect().bottom; })()`);
    const supports = await under("Supports");
    await w.app.run(`(location.hash = "#/settings/places/sandboxes/add", true)`);
    await w.app.until(`!!${row("instabox.sh")}?.querySelector('.sbx-chip')`, 15_000);
    const offered = await under("instabox.sh");
    assert.ok(supports >= 5.5 && Math.abs(offered - supports) < 0.6, `${offered}px under a provider's name, ${supports}px under Supports`);
  });

  test("the page said no error", () => {
    const errors = (w.app.said ?? []).filter((x) => x.level === "error" && !/^\[(network|intervention|violation)\]/.test(x.text) && !/Failed (when connecting|while connected)/.test(x.text));
    assert.deepEqual(errors.map((x) => x.text.slice(0, 200)), []);
  });
});

describe("a cloud sandbox's screen, under a finger", { skip: process.env.CHROME ? false : "CHROME is not set" }, () => {
  let w;
  before(async () => (w = await world({ width: 390, height: 844, chrome: FINGER })), { timeout: 120_000 });
  after(() => w?.app.close());
  const touch = (type, ...points) => w.app.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });

  test("a tap clicks, a long press right-clicks, two fingers scroll, a pinch zooms, one finger moves it then", async () => {
    await w.app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await w.show("win");
    assert.equal(await w.app.run(`!!document.querySelector('.lsp-vnc')?.isConnected`), false, "a closed fold draws no stream");
    await w.big();
    const os = () => w.app.run(`document.querySelector('.lsp-big .lsp-os').getBoundingClientRect().left`);
    await w.app.until(LIVE, 10_000);
    const stood = await os();
    await w.take();
    assert.equal(await os(), stood, "its OS stays where it is as the words beside it change");
    const r = await w.app.run(`(() => { const r = document.querySelector('.lsp-big .lsp-vnc').getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
    const at = [r.x + r.w / 2, r.y + r.h / 2];
    const heard = async () => (await w.sent("vnc.pointer")).map((p) => p.buttons);
    // As they change: noVNC says a held button again where it lets it up.
    const pressed = async () => (await heard()).filter((b, i, all) => b !== all[i - 1]).filter(Boolean);
    await touch("touchStart", at);
    await touch("touchEnd");
    await wait(200);
    assert.deepEqual(await pressed(), [1], "one press, and no mouse's after it");
    const mid = (await w.sent("vnc.pointer")).find((p) => p.buttons === 1);
    assert.ok(Math.abs(mid.x - 640) < 8 && Math.abs(mid.y - 400) < 8, J(mid));
    await touch("touchStart", at);
    await wait(650);
    await touch("touchEnd");
    await wait(150);
    assert.deepEqual(await pressed(), [1, 4]);
    const two = (dy, dx = 30) => [[at[0] - dx, at[1] + dy], [at[0] + dx, at[1] + dy]];
    await touch("touchStart", ...two(0));
    for (const dy of [-15, -60, -110]) await touch("touchMove", ...two(dy));
    await touch("touchEnd");
    await wait(200);
    assert.ok((await heard()).filter((b) => b === 8 || b === 16).length > 0, "the wheel");
    const zoom = () => w.app.run(`document.querySelector('.lsp-vnc-in').getBoundingClientRect().width / document.querySelector('.lsp-vnc').getBoundingClientRect().width`);
    const n = (await heard()).length;
    await touch("touchStart", ...two(0, 20));
    for (const dx of [40, 60, 80]) await touch("touchMove", ...two(0, dx));
    await touch("touchEnd");
    await wait(200);
    assert.ok((await zoom()) > 1.5, `zoomed ${await zoom()}`);
    // Zoomed, the screen is drawn at the size it is pressed at, in the very task that zooms it.
    const z = await w.drawn();
    assert.ok(Math.abs(z.canvas[2] / z.host[2] - (await zoom())) < 0.02, J(z));
    const left = () => w.app.run(`document.querySelector('.lsp-vnc-in').getBoundingClientRect().left`);
    const from = await left();
    await touch("touchStart", at);
    for (const dx of [20, 40]) await touch("touchMove", [at[0] + dx, at[1]]);
    await touch("touchEnd");
    assert.ok((await left()) > from + 10, "moved with the finger");
    assert.equal((await heard()).length, n, "none of it told to the machine");
    // The pointer noVNC draws over the page itself, where a tap was: gone as the view moves, and as the screen is handed back.
    const pointer = () => w.app.run(`[...document.querySelectorAll('body > canvas')].filter((c) => c.style.position === 'fixed' && c.style.visibility !== 'hidden').length`);
    const tap = async () => (await touch("touchStart", at), await touch("touchEnd"), await wait(150));
    assert.equal(await pointer(), 0, "moved");
    await tap();
    assert.equal(await pointer(), 1, "a tap shows it");
    await touch("touchStart", at);
    await touch("touchMove", [at[0] - 30, at[1]]);
    await touch("touchEnd");
    assert.equal(await pointer(), 0, "moved with one finger");
    await tap();
    assert.equal(await pointer(), 1);
    await w.click(".lsp-big .lsp-takeover");
    await w.app.until(`${TAKE}?.textContent.trim() === 'Take over'`, 5_000);
    await wait(100);
    assert.equal(await pointer(), 0, "handed back");
    await w.take();
    await tap();
    assert.equal(await pointer(), 1);
    await w.click(".lsp-big .cua-big-x");
    await wait(300);
    assert.equal(await pointer(), 0, "closed");
    await w.big();
    await w.take();
  });

  test("Keyboard raises the phone's; what it writes is typed; every button is a finger's", async () => {
    await w.click(".lsp-big .lsp-keys");
    await w.app.until(`document.activeElement?.classList.contains('lsp-vnc-keys') && document.activeElement.getAttribute('inputmode') === 'text'`, 3_000);
    const n = (await w.sent("vnc.key")).length;
    await w.app.send("Input.insertText", { text: "hi" });
    await wait(200);
    assert.deepEqual((await w.sent("vnc.key")).slice(n).filter((k) => k.down).map((k) => k.keysym), [0x68, 0x69]);
    // The keys up (as iOS says it), the screen has the composer's room; gone, or handed back, the composer is where it was.
    const box = (sel) => w.app.run(`(() => { const e = document.querySelector(${J(sel)}), r = e.getBoundingClientRect(); return { w: r.width, top: r.top, seen: getComputedStyle(e).visibility !== 'hidden' }; })()`);
    const at = await box(".th > .cmp");
    const width = (await box(".lsp-big .lsp-vnc")).w;
    const keys = (up) => w.app.run(up ? `(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => 508 }), visualViewport.dispatchEvent(new Event('resize')), true)` : `(document.activeElement?.blur(), delete visualViewport.height, visualViewport.dispatchEvent(new Event('resize')), true)`);
    await keys(true);
    await w.app.until(`document.documentElement.hasAttribute('data-u-kb') && getComputedStyle(document.querySelector('.th > .cmp')).visibility === 'hidden'`, 3_000);
    await wait(400);
    assert.ok(Math.abs((await box(".lsp-big .lsp-vnc")).w - width) < 1, "as wide as with the keys down");
    assert.equal(await w.app.run(`document.activeElement?.classList.contains('lsp-vnc-keys')`), true, "the keys still the machine's");
    // The same pill puts it away, the field still the one a keyboard of the device's own writes to; and raises it again.
    const pill = () => w.app.run(`[document.querySelector('.lsp-keys').getAttribute('aria-pressed'), document.activeElement?.classList.contains('lsp-vnc-keys') && document.activeElement.getAttribute('inputmode')]`);
    assert.deepEqual(await pill(), ["true", "text"]);
    // The press lands with the keyboard up, and may have taken it down by the time it is a click.
    await w.app.run(`(() => { const b = document.querySelector('.lsp-keys'); b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); return true; })()`);
    await keys(false);
    await w.app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 3_000);
    await w.click(".lsp-big .lsp-keys");
    assert.deepEqual(await pill(), ["false", "none"]);
    await w.click(".lsp-big .lsp-keys");
    assert.deepEqual(await pill(), ["false", "text"], "pressed says where the keyboard is, never what was asked");
    await keys(false);
    await w.app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 3_000);
    await wait(500);
    assert.deepEqual(await box(".th > .cmp"), at);
    const small = await w.app.run(`[...document.querySelectorAll('.lsp-big button')].filter((b) => b.getBoundingClientRect().height < 43.5).map((b) => b.textContent)`);
    assert.deepEqual(small, []);
  });
});
