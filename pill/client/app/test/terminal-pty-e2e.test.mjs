// The standalone Terminal (Wave 2, `#/terminal`) against a real hub and a real `pill-node` with a real PTY
// (`integrations-live-node.mjs`; the stand-in node has none), in the built app:
// - the hub offers the Terminal (`feat:terminal`): Home's "···" menu opens it, and neither the list nor the rail has it;
//   Search's Go to finds it, and a thread's More has no Terminal (its drawer gives way to the screen);
// - `#/terminal/<node>?cwd=` opens a real login shell there, and the address becomes the session's;
// - `cd` holds across a route switch (Home and back), and its output is there again; ANSI colours are drawn from the
//   palette; Ctrl+C interrupts a running program; Find (Ctrl+Shift+F off Apple) counts its matches;
// - two tabs, the second from + New terminal; Split shows both side by side; closing a busy one asks first, naming its
//   program; an idle one closes at once; `exit` leaves Exited 0 with Restart and Close;
// - a reload (the line again) lists the terminals again and replays their output;
// - Files' folder header and Places' machine page open the Terminal on that machine (in that folder);
// - a finger (phone 390x844): no dock, the touch keys at the foot, each 44px, sticky Ctrl folding the next key; the
//   session pill opens the sheet of terminals; More lists Terminal under Files.
// What a program's output can't do here (its own test): read the clipboard, or have this device answer for it, live or as
// it is drawn again; and how the screen stands through a lag, a refused watch, a close elsewhere, a machine that can't be
// typed into, a restart beside another, a close its machine can't speak for.
// And on a hub that does not offer it, as every hub until told to: no way to it anywhere, its address drawn as Home and
// kept, nothing of it asked of the hub, xterm.js never loaded, and a thread's More → Terminal drawer as it was.
// With PILL_TERMINAL_SHOTS set, pictures of each surface (Desktop 1440x900, Tablet 834x1194 and Phone 390x844 by a
// finger, Dark and Light) are written there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, liveNode, missing, rows, sleep, withHubEnv } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const why = missing();
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_TERMINAL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const shots = [];

const until = async (ok, ms = 20_000, every = 100) => {
  for (let i = 0; i < ms / every; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(every);
  }
  return ok();
};

/** The app on a demo hub that offers the Terminal (`on`), or one as it comes, which does not. */
const appOn = (t, on, opts) => withHubEnv(on ? { PILL_HUB_FEATURES: "terminal" } : null, () => openApp({ ...opts, signal: t.signal }));

/** The session the address names (`#/terminal/<node>/<id>`), or null. */
const addressed = (app) => app.run(`(() => { const m = /^#\\/terminal\\/([^/?]+)\\/([^/?]+)/.exec(location.hash); return m ? { node: decodeURIComponent(m[1]), id: decodeURIComponent(m[2]) } : null; })()`);
/** The text the active pane's terminal holds (the test hook, whichever renderer drew it). */
const textOf = (app, key) => app.run(`(() => { const t = globalThis.__pillTerminals?.[${J(key)}]; return t ? t.text() : null; })()`);
/** The session the address names, else the one the active pane shows (`#/terminal` shows the last one, unnamed). */
const activeKey = async (app) => {
  const a = await addressed(app);
  if (a) return `${a.node}/${a.id}`;
  return app.run(`(() => { const v = document.querySelector('.tm-view[data-active]') || document.querySelector('.tm-view'); return v ? v.dataset.node + '/' + v.dataset.terminal : null; })()`);
};
const named = async (app) => {
  const a = await addressed(app);
  return a ? `${a.node}/${a.id}` : null;
};
const focusPane = (app) => app.run(`(() => { const ta = document.querySelector('.tm-view[data-active] .xterm-helper-textarea') || document.querySelector('.tm-view .xterm-helper-textarea'); ta?.focus(); return !!ta; })()`);
const key = (app, k, code, vk, modifiers = 0, text) =>
  (async () => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
    if (text) await app.send("Input.dispatchKeyEvent", { type: "char", key: k, code, text, unmodifiedText: text, windowsVirtualKeyCode: vk, modifiers });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
  })();
/** Types a line into the focused terminal, then Enter. */
async function typeLine(app, line) {
  await focusPane(app);
  await app.send("Input.insertText", { text: line });
  await key(app, "Enter", "Enter", 13, 0, "\r");
}
/** Waits for `re` in the active terminal's text. */
async function sees(app, re, ms = 20_000) {
  const k = await activeKey(app);
  const got = await until(async () => {
    const t = await textOf(app, k);
    return t && re.test(t) ? t : null;
  }, ms);
  assert.ok(got, `the terminal shows ${re}: ${(await textOf(app, k))?.slice(-1500)}`);
  return got;
}
/** Presses the visible button whose name or words match, as a mouse does. */
async function press(app, selector, words) {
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
const tap = async (app, selector, words) => {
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
/** The boxes of what `selectors` name, as drawn. */
const boxes = (app, ...selectors) => app.run(`${J(selectors)}.map((s) => { const e = document.querySelector(s); if (!e) return null; const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; })`);
/** The words of the terminal in use that a finger's bar cuts short. By a single pixel is cut: the ellipsis takes two letters. */
const cutWords = (app) => app.run(`[...document.querySelectorAll('.tm-sess .tm-words > span')].filter((w) => w.scrollWidth > w.clientWidth).map((w) => [w.textContent, w.scrollWidth, w.clientWidth])`);
async function picture(app, name, facts) {
  if (!SHOTS) return;
  await sleep(500);
  const file = join(SHOTS, `${String(shots.length + 1).padStart(2, "0")}-${name}.png`);
  await app.shot(file);
  shots.push({ file, ...facts });
}
/** The page's theme, changed as another window of the app would, with nothing loaded again. */
const themed = (app, theme) => app.run(`(window.dispatchEvent(new StorageEvent("storage", { key: "pill.theme", newValue: ${J(theme)}, storageArea: localStorage })), true)`);
/** The same picture in Dark and in Light. */
async function pictures(app, name, facts) {
  if (!SHOTS) return;
  await picture(app, `desktop-dark-${name}`, { surface: "desktop", viewport: "1440x900", theme: "dark", ...facts });
  await themed(app, "light");
  await picture(app, `desktop-light-${name}`, { surface: "desktop", viewport: "1440x900", theme: "light", ...facts });
  await themed(app, "dark");
}
const HOME_MENU = "document.querySelector('.col > .pj [data-slot=menu-trigger][aria-label=\"Home menu\"]')";
const MENU_ITEMS = "[...document.querySelectorAll('.pj [data-slot=menu-content]:popover-open .mi')]";
/** Home's "···" menu opened: what it lists. */
async function homeMenu(app) {
  await app.until(`!!${HOME_MENU}`, 20_000);
  await app.run(`(${HOME_MENU}.click(), true)`);
  await app.until(`${MENU_ITEMS}.length > 0`, 8_000);
  return app.run(`${MENU_ITEMS}.map((m) => m.textContent.trim())`);
}
/** What of the rail and of the list beside it is the Terminal's. */
const inSidebar = (app) => app.run(`[...document.querySelectorAll('.rail button, .hmi, .col li')].map((b) => (b.getAttribute('aria-label') || b.textContent).trim()).filter((t) => /^Terminal/.test(t))`);
/** The page again at `size`, by a finger or a mouse, Dark (`ink`) or Light (`paper`), at `hash`. */
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
async function frame(app, { width, height, finger, mode, hash, ua = "" }) {
  if (ua) await app.send("Emulation.setUserAgentOverride", { userAgent: ua, platform: "iPhone" });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: !!finger, maxTouchPoints: finger ? 5 : 1 });
  await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }, { name: "any-hover", value: "hover" }, { name: "any-pointer", value: "fine" }] });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}${hash}` });
  await app.until("typeof __pill !== 'undefined' && (!!document.querySelector('.col') || !!document.querySelector('.tm-host'))", 30_000);
}

test("the standalone Terminal on a real PTY: shell, cd across routes, Ctrl+C, colours, Find, tabs, Split, busy close, replay, launchers, a finger's keys", { skip: why || false, timeout: 600_000 }, async (t) => {
  const app = await appOn(t, true, { width: 1440, height: 900, listen: true, webgl: true });
  let node;
  const work = mkdtempSync(join(tmpdir(), "pill-term-work-"));
  writeFileSync(join(work, "marker.txt"), "here\n");
  try {
    node = await liveNode(app);
    const on = cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true });
    assert.notEqual(on?.ok, false, `remote commands on: ${J(on)}`);
    await app.until(`(() => { const r = __pill.the(); return true; })()`);

    step("Home's ··· menu opens the Terminal; neither the list nor the rail has it");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.hmi.fxr[aria-label="Files"]')`, 20_000);
    assert.deepEqual(await homeMenu(app), ["Overview", "Deliverables", "Terminal"]);
    assert.deepEqual(await inSidebar(app), []);
    await pictures(app, "home-menu");
    assert.ok(await press(app, ".pj [data-slot=menu-content]:popover-open .mi", /^Terminal$/), "Terminal chosen");
    await app.until(`location.hash === "#/terminal" && !!document.querySelector('.tm-host')`, 15_000);
    assert.deepEqual(await inSidebar(app), [], "none while it is open either");
    assert.equal(await app.run(`document.querySelector('.rail [aria-current=page]')?.getAttribute('aria-label') ?? null`), "Home", "it is Home's, as Deliverables is");

    step("a thread's More has no Terminal: its drawer gives way to the screen");
    const threadId = app.world.threads?.[0];
    if (threadId) {
      const t = rows(app.hub, "thread").find((r) => r.id === threadId);
      await app.run(`__pill.go({ project: ${J(t?.project ?? null)}, screen: { kind: "thread", id: ${J(threadId)} } })`);
      await app.until(`!!document.querySelector('.thh [aria-label="More"]')`, 20_000);
      assert.ok(await press(app, ".thh button", /^More$/), ".thh button" + " pressed");
      await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open .mi')`, 8_000);
      const items = await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].map((m) => m.textContent.trim())`);
      assert.ok(!items.some((t) => /^Terminal/.test(t)), `no Terminal in a thread's More: ${J(items)}`);
      assert.equal(await app.run(`document.querySelectorAll('.term, .tri, .trj').length`), 0);
      await key(app, "Escape", "Escape", 27);
    }

    step("Search: Go to Terminal");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await key(app, "k", "KeyK", 75, 2);
    await app.until(`!!document.querySelector('.pal input, [role=dialog] input[type=search], .pal-i')`, 8_000).catch(() => {});
    await app.send("Input.insertText", { text: "Termin" });
    const hit = await until(() => app.run(`[...document.querySelectorAll('.pal [role=option], .pal li, [role=listbox] [role=option]')].some((o) => /Terminal/.test(o.textContent))`), 8_000);
    assert.ok(hit, "Search's Go to offers Terminal");
    // Escape clears the words first, then closes: closed, nothing of it left over the page.
    await key(app, "Escape", "Escape", 27);
    await key(app, "Escape", "Escape", 27);
    await app.until(`!document.querySelector('.srw .veil')`, 5_000);

    step("#/terminal/<node>?cwd= opens a real shell there; the address becomes the session's");
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, cwd: ${J(work)} } })`);
    const first = await until(() => addressed(app), 30_000);
    assert.ok(first && first.node === node.id, `the address names the new session: ${await app.run("location.hash")}`);
    const k1 = `${first.node}/${first.id}`;
    await until(() => textOf(app, k1).then((t) => t !== null), 20_000);
    // The pane is the terminal: at 1440 its columns fill it, and the shell was told its size.
    const fit = await until(async () => {
      const z = await app.run(`__pillTerminals[${J(k1)}].size()`);
      return z && z.cols >= 100 && z.sent && z.sent.cols === z.cols ? z : null;
    }, 15_000);
    console.log("size:", J(await app.run(`__pillTerminals[${J(k1)}].size()`)));
    assert.ok(fit, `the terminal fills its pane and its shell knows its size: ${J(await app.run(`__pillTerminals[${J(k1)}].size()`))}`);
    await typeLine(app, "echo PILL_PWD_$(pwd)");
    await sees(app, new RegExp(`PILL_PWD_${work.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`));
    const tab1 = await app.run(`document.querySelector('.tm-tab[data-on] .tm-tab-b')?.getAttribute('title')`);
    assert.match(tab1, /^Live studio, \S+, pill-term-work-/, `the tab's tokens: ${tab1}`);
    assert.equal(await app.run(`document.querySelectorAll('.u-dock').length && getComputedStyle(document.querySelector('.u-dock')).display !== 'none' ? 1 : 0`), 0, "no dock on the desktop");

    step("WebGL draws it on a desktop; no native scrollbar is left at the pane's edge");
    assert.equal(await app.run(`__pillTerminals[${J(k1)}].renderer()`), "webgl");
    assert.equal(await app.run(`(() => { const v = document.querySelector('.tm-x .xterm-viewport'); return v.offsetWidth - v.clientWidth; })()`), 0, "a native scrollbar");

    step("ANSI colours, from the palette");
    await typeLine(app, "printf '\\033[31mRED_OK\\033[0m \\033[32mGREEN_OK\\033[0m\\n'");
    await sees(app, /RED_OK GREEN_OK/);
    const red = await app.run(`__pillTerminals[${J(k1)}].fgOf('RED_OK')`);
    const green = await app.run(`__pillTerminals[${J(k1)}].fgOf('GREEN_OK')`);
    assert.deepEqual(red, { mode: "palette", color: 1 }, `red: ${J(red)}`);
    assert.deepEqual(green, { mode: "palette", color: 2 }, `green: ${J(green)}`);

    step("cd holds across a route switch, and the output is there again");
    await typeLine(app, "cd /tmp && echo CD_DONE");
    await sees(app, /CD_DONE/);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!document.querySelector('.tm-view')`, 10_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal" } })`);
    await app.until(`!!document.querySelector('.tm-view')`, 15_000);
    assert.equal(await named(app), null, "#/terminal names no session");
    assert.equal(await activeKey(app), k1, "#/terminal shows the last one shown");
    await until(() => textOf(app, k1).then((t) => t && /CD_DONE/.test(t)), 15_000);
    await typeLine(app, "echo PILL_NOW_$(pwd)");
    await sees(app, /PILL_NOW_\/tmp/).catch(async () => {
      // #/terminal shows the kept one under its own address once a tab is pressed.
      assert.fail(`cd held: ${(await textOf(app, k1))?.slice(-800)}`);
    });
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(first.node)}, session: ${J(first.id)} } })`);

    step("Ctrl+C interrupts a running program; closing it while busy asks first, naming the program");
    await typeLine(app, "sleep 300");
    await until(() => app.run(`!!document.querySelector('.tm-tab[data-on] .tm-tab-busy')`), 10_000);
    assert.ok(await press(app, ".tm-tab[data-on] .tm-tab-x", /Close/), "the busy tab's ×");
    await app.until(`!!document.querySelector('.u-confirm')`, 8_000).catch(async (e) => {
      console.log("close:", J(await app.run(`(() => { const b = document.querySelector('.tm-tab[data-on] .tm-tab-x'); const r = b?.getBoundingClientRect(); const at = r ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null; return { found: !!b, rect: r && [r.left, r.top, r.width, r.height], at: at && (at.className?.baseVal ?? at.className) + ' ' + at.tagName, dialogs: document.querySelectorAll('[role=alertdialog],[role=dialog]').length }; })()`)));
      throw e;
    });
    const asked = await app.run(`document.querySelector('.u-confirm').innerText`);
    assert.match(asked, /sleep/, `the confirm names the program: ${asked}`);
    await pictures(app, "busy-close");
    assert.ok(await press(app, ".u-confirm button", /^Cancel$/), ".u-confirm button" + " pressed");
    await app.until(`!document.querySelector('.u-confirm')`, 8_000);
    await focusPane(app);
    await key(app, "c", "KeyC", 67, 2);
    await typeLine(app, "echo AFTER_INT_$?");
    await sees(app, /AFTER_INT_\d+/);

    step("Find (Ctrl+Shift+F off Apple): its count");
    await focusPane(app);
    await key(app, "F", "KeyF", 70, 2 | 8);
    await app.until(`document.activeElement?.classList.contains('tm-find-i')`, 5_000);
    await app.send("Input.insertText", { text: "RED_OK" });
    const count = await until(() => app.run(`document.querySelector('.tm-find-n')?.textContent.trim() || ''`), 5_000);
    assert.match(count, /^\d+\/\d+$|^\d+$/, `Find counts: ${J(await app.run(`({ count: document.querySelector('.tm-find-n')?.textContent, value: document.querySelector('.tm-find-i')?.value, active: document.activeElement?.className })`))}`);
    const [bar, shell, tools] = await boxes(app, ".tm-find", ".tm-view", ".tm-tools");
    assert.ok(bar.b <= shell.t && bar.w >= 300 && bar.l >= tools.l && bar.r <= tools.r, `Find stands in the page's bar, over none of the terminal: ${J({ bar, shell, tools })}`);
    await picture(app, "desktop-dark-shell-find", { surface: "desktop", viewport: "1440x900", theme: "dark" });
    await key(app, "Escape", "Escape", 27);
    await app.until(`!document.querySelector('.tm-find')`, 5_000);

    step("a second tab from + New terminal");
    assert.ok(await press(app, ".tm-new", /New terminal/), "+ New terminal");
    await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open')`, 5_000);
    const picked = await app.run(`(() => { const it = [...document.querySelectorAll('[data-slot=menu-content]:popover-open [role=menuitem]')].find((m) => /Live studio/.test(m.textContent)); it?.click(); return !!it; })()`);
    assert.ok(picked, "the picker lists the live machine");
    await app.until(`document.querySelectorAll('.tm-tab').length >= 2`, 20_000);
    const tabs = await app.run(`[...document.querySelectorAll('.tm-tab .tm-tab-b')].map((b) => [...b.querySelectorAll('.tm-words > span')].map((w) => w.textContent))`);
    assert.ok(tabs.length >= 2 && tabs.every((t) => t.length === 3 && t[0] === "Live studio"), `tabs: ${J(tabs)}`);

    const gaps = await app.run(`[...document.querySelectorAll('.tm-tab .tm-words')].map((w) => [...w.children].slice(1).map((c, i) => Math.round(c.getBoundingClientRect().left - w.children[i].getBoundingClientRect().right)))`);
    assert.ok(gaps.every((g) => g.every((x) => x >= 6)), `each word of a tab stands apart from the next: ${J(gaps)}`);

    step("Split: both side by side");
    assert.ok(await press(app, ".tm-tool", /^Split$/), "Split");
    await app.until(`document.querySelectorAll('.tm-panes[data-split] .tm-view').length === 2`, 15_000);
    const grounds = await app.run(`[...document.querySelectorAll('.tm-view')].map((v) => [v.hasAttribute('data-active'), getComputedStyle(v).backgroundColor])`);
    assert.ok(grounds[0][0] !== grounds[1][0] && grounds[0][1] !== grounds[1][1], `the pane with the keyboard stands on a tone of its own: ${J(grounds)}`);
    await picture(app, "desktop-dark-split", { surface: "desktop", viewport: "1440x900", theme: "dark" });
    assert.ok(await press(app, ".tm-tool", /^Split$/), ".tm-tool" + " pressed");
    await app.until(`document.querySelectorAll('.tm-view').length === 1`, 10_000);

    step("exit leaves Exited 0 with Restart and Close; Close takes the tab");
    const second = (await app.run(`[...document.querySelectorAll('.tm-tab')].map((t) => t.querySelector('.tm-tab-b').getAttribute('title'))`)).length;
    const k2 = await (async () => {
      await app.run(`[...document.querySelectorAll('.tm-tab .tm-tab-b')].at(-1).click()`);
      await sleep(400);
      return activeKey(app);
    })();
    assert.notEqual(k2, k1);
    await until(() => textOf(app, k2).then((t) => t !== null), 15_000);
    await typeLine(app, "exit");
    await app.until(`!!document.querySelector('.tm-exit')`, 20_000);
    assert.match(await app.run(`document.querySelector('.tm-exit').innerText`), /Exited 0[\s\S]*Restart[\s\S]*Close/);
    await pictures(app, "exited");
    assert.ok(await press(app, ".tm-exit button", /^Close$/), ".tm-exit button" + " pressed");
    await app.until(`document.querySelectorAll('.tm-tab').length === ${second - 1}`, 15_000);

    step("a reload (the line again): the terminals listed again, their output replayed");
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.tm-host')", 30_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(first.node)}, session: ${J(first.id)} } })`);
    await until(() => textOf(app, k1).then((t) => t && /CD_DONE/.test(t) && /AFTER_INT_/.test(t)), 20_000);
    const replay = await textOf(app, k1);
    assert.match(replay, /CD_DONE[\s\S]*AFTER_INT_/, `replayed: ${replay?.slice(-600)}`);
    // The same cells with the font not yet loaded (the first open) and loaded (now): measured by the brand's mono both times.
    const cell = (z) => [z.cellW, z.cellH];
    const now = await until(async () => {
      const z = await app.run(`__pillTerminals[${J(k1)}].size()`);
      return J(cell(z)) === J(cell(fit)) ? z : null;
    }, 5_000);
    assert.ok(now, `one cell size: first ${J(cell(fit))}, after a reload ${J(cell(await app.run(`__pillTerminals[${J(k1)}].size()`)))}`);
    await picture(app, "desktop-dark-shell", { surface: "desktop", viewport: "1440x900", theme: "dark" });

    step("an idle terminal closes at once");
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } })`);
    await app.until(`document.querySelectorAll('.tm-tab').length === 2`, 20_000);
    const k3 = await until(() => activeKey(app), 10_000);
    await until(() => textOf(app, k3).then((t) => t !== null), 15_000);
    await sleep(1500);
    assert.ok(await press(app, ".tm-tab[data-on] .tm-tab-x", /Close/), ".tm-tab[data-on] .tm-tab-x" + " pressed");
    await app.until(`document.querySelectorAll('.tm-tab').length === 1 && !document.querySelector('.u-confirm')`, 15_000);

    step("Files' folder header opens the Terminal there");
    await app.run(`__pill.go({ project: null, screen: { kind: "files", node: ${J(node.id)}, path: ${J(work)} } })`);
    await app.until(`!!document.querySelector('.fx-term')`, 30_000);
    assert.ok(await press(app, ".fx-term", /Open in Terminal/), ".fx-term" + " pressed");
    const fromFiles = await until(() => addressed(app), 20_000);
    assert.ok(fromFiles && fromFiles.node === node.id && `${fromFiles.node}/${fromFiles.id}` !== k1, `a new session from Files: ${await app.run("location.hash")}`);
    await until(() => textOf(app, `${fromFiles.node}/${fromFiles.id}`).then((t) => t !== null), 15_000);
    await typeLine(app, "ls marker.txt && echo IN_FOLDER");
    await sees(app, /marker\.txt[\s\S]*IN_FOLDER/);

    step("Places' machine page opens the Terminal on that machine");
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: [${J(node.id)}] } })`);
    const placed = await until(() => press(app, ".us-page button, .us-page [role=button], .us-page a", /^Terminal/), 20_000);
    assert.ok(placed, "Places' machine page has Terminal");
    const placedAt = await until(async () => ((a) => (a && ![k1, `${fromFiles.node}/${fromFiles.id}`].includes(`${a.node}/${a.id}`) ? a : null))(await addressed(app)), 20_000);
    assert.ok(placedAt && placedAt.node === node.id, `a new session from Places: ${await app.run("location.hash")}`);

    step("gone elsewhere before a new terminal has opened: it is a tab, and never takes the page back");
    await app.run("(() => { const p = __pill.the(); const real = p.terminalOpen; globalThis.__slow = real; p.terminalOpen = async (...a) => { const got = await real.apply(p, a); await new Promise((r) => setTimeout(r, 1500)); return got; }; return true; })()");
    const tabsNow = () => app.run("document.querySelectorAll('.tm-tab').length");
    for (const away of [{ kind: "terminal", node: first.node, session: first.id }, { kind: "needs" }]) {
      await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(first.node)}, session: ${J(first.id)} } })`);
      await app.until("document.querySelectorAll('.tm-tab').length > 0", 10_000);
      const had = await tabsNow();
      await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } })`);
      await sleep(400);
      await app.run(`__pill.go(${J({ project: null, screen: away })})`);
      await sleep(300);
      const stays = await app.run("location.hash");
      await sleep(3_000);
      assert.equal(await app.run("location.hash"), stays, "still where they went");
      await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(first.node)}, session: ${J(first.id)} } })`);
      assert.ok(await until(async () => (await tabsNow()) === had + 1, 15_000), `the new one is a tab: ${had} then ${await tabsNow()}`);
    }
    await app.run("(__pill.the().terminalOpen = globalThis.__slow, true)");

    step("the wheel scrolls back through what scrolled off");
    // In the shell Files opened, so the first keeps its output for what follows.
    const kf = `${fromFiles.node}/${fromFiles.id}`;
    const atFiles = { project: null, screen: { kind: "terminal", node: fromFiles.node, session: fromFiles.id } };
    const scroll = () => app.run(`globalThis.__pillTerminals?.[${J(kf)}]?.scroll() ?? null`);
    const middle = () => app.run(`(() => { const r = document.querySelector('.tm-x').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    await app.run(`__pill.go(${J(atFiles)})`);
    assert.ok(await until(() => scroll(), 15_000), "Files' shell shown again");
    await typeLine(app, "seq 1 300; echo SEQ_DONE");
    await sees(app, /\n300\nSEQ_DONE/);
    const foot = await until(async () => ((z) => (z.end > 200 && z.at === z.end ? z : null))(await scroll()), 5_000);
    assert.ok(foot, `at the foot of what it kept: ${J(await scroll())}`);
    const mid = await middle();
    // Six notches: xterm.js moves 50px for each (two lines or so), and Chrome counts a synthetic wheel event as one.
    await app.run(`(globalThis.__wheel = [], window.addEventListener("wheel", (e) => __wheel.push([e.deltaY, e.wheelDeltaY]), true), true)`);
    for (let i = 0; i < 6; i++) (await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: mid.x, y: mid.y, deltaX: 0, deltaY: -120 }), await sleep(80));
    const wheeled = await until(async () => (await scroll()).at <= foot.at - 10, 5_000);
    console.log("size: wheel", J({ heard: await app.run("__wheel"), scroll: await scroll() }));
    assert.ok(wheeled, `the wheel scrolled back: ${J(await scroll())}`);

    if (SHOTS) {
      step("pictures: Desktop light, Tablet and Phone by a finger, Dark and Light");
      const at = `#/terminal/${encodeURIComponent(first.node)}/${encodeURIComponent(first.id)}`;
      for (const mode of ["paper"]) {
        await frame(app, { width: 1440, height: 900, finger: false, mode, hash: at });
        await until(() => textOf(app, k1).then((t) => t && /CD_DONE/.test(t)), 20_000);
        await picture(app, "desktop-light-shell", { surface: "desktop", viewport: "1440x900", theme: "light" });
        await focusPane(app);
        await key(app, "F", "KeyF", 70, 2 | 8);
        await app.until(`document.activeElement?.classList.contains('tm-find-i')`, 5_000);
        await app.send("Input.insertText", { text: "RED_OK" });
        await picture(app, "desktop-light-shell-find", { surface: "desktop", viewport: "1440x900", theme: "light" });
        await key(app, "Escape", "Escape", 27);
        // A new shell, waited for by its own address: other tabs are open already, and the tools are drawn only once it is.
        await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } })`);
        const beside = await until(async () => {
          const k = await named(app);
          return k && k !== k1 && (await textOf(app, k)) !== null ? k : null;
        }, 20_000);
        assert.ok(beside, `a new shell to split: ${await app.run("location.hash")}`);
        assert.ok(await press(app, ".tm-tool", /^Split$/), "Split, light");
        await app.until(`document.querySelectorAll('.tm-panes[data-split] .tm-view').length === 2`, 15_000);
        const strip = await app.run(`(() => { const s = document.querySelector('.tm-tabs-l').getBoundingClientRect(), x = document.querySelector('.tm-tab[data-on] .tm-tab-x').getBoundingClientRect(); return { strip: [s.left, s.right], x: [x.left, x.right] }; })()`);
        assert.ok(strip.x[0] >= strip.strip[0] && strip.x[1] <= strip.strip[1] + 0.5, `the tab in use is whole, its × with it: ${J(strip)}`);
        await picture(app, "desktop-light-split", { surface: "desktop", viewport: "1440x900", theme: "light" });
        assert.ok(await press(app, ".tm-tool", /^Split$/), ".tm-tool" + " pressed");
      }
      for (const mode of ["ink", "paper"]) {
        const theme = mode === "ink" ? "dark" : "light";
        await frame(app, { width: 834, height: 1194, finger: true, mode, hash: at });
        await until(() => textOf(app, k1).then((t) => t && /CD_DONE/.test(t)), 20_000);
        await app.until(`!!document.querySelector('.tm-keys')`, 10_000);
        const [bar, sess, find] = await boxes(app, ".tm-bar", ".tm-sess", '.tm-tool[aria-label="Find"]');
        assert.ok(sess.h >= 44 && find.h >= 44 && find.w >= 44, `a finger's targets: ${J({ sess, find })}`);
        assert.ok(find.l - sess.r >= 8 && sess.t >= bar.t && sess.b <= bar.b, `the bar's pills stand apart: ${J({ bar, sess, find })}`);
        const cut = await cutWords(app);
        assert.deepEqual(cut, [], `the terminal's name is whole: ${J(cut)}`);
        assert.deepEqual(await inSidebar(app), [], "a tablet's sidebar");
        await picture(app, `tablet-${theme}-shell-keys`, { surface: "tablet", viewport: "834x1194", theme, pointer: "coarse" });
        assert.ok(await tap(app, ".tm-tool", /^Find$/), "Find pressed");
        await app.until(`document.activeElement?.classList.contains('tm-find-i')`, 5_000);
        await app.send("Input.insertText", { text: "RED_OK" });
        await until(() => app.run(`document.querySelector('.tm-find-n')?.textContent.trim() || ''`), 5_000);
        const [low, over] = await boxes(app, ".tm-find", ".tm-view");
        assert.ok(low.t >= over.b, `at the foot, over none of the terminal: ${J({ low, over })}`);
        await picture(app, `tablet-${theme}-find`, { surface: "tablet", viewport: "834x1194", theme, pointer: "coarse" });
        assert.ok(await tap(app, ".tm-find-b", /^Close find$/), "Close find pressed");
        await app.until("!document.querySelector('.tm-find')", 5_000);
        assert.ok(await tap(app, ".tm-sess", /./), ".tm-sess pressed");
        await app.until(`!!document.querySelector('.tm-sheet .tm-seg')`, 8_000);
        await picture(app, `tablet-${theme}-session-sheet`, { surface: "tablet", viewport: "834x1194", theme, pointer: "coarse" });
        await key(app, "Escape", "Escape", 27);
        await app.until("!document.querySelector('.tm-sheet')", 5_000);
      }
    }

    step("a finger on a phone: no dock, the touch keys (44px), sticky Ctrl, the session sheet; More lists Terminal under Files");
    await frame(app, { width: 390, height: 844, finger: true, mode: "ink", hash: `#/terminal/${encodeURIComponent(first.node)}/${encodeURIComponent(first.id)}`, ua: IPHONE });
    await app.until(`!!document.querySelector('.tm-keys')`, 20_000);
    await until(() => textOf(app, k1).then((t) => t && /CD_DONE/.test(t)), 20_000);
    assert.equal(await app.run(`__pillTerminals[${J(k1)}].renderer()`), "dom", "an iPhone draws with the DOM, never WebGL");
    // Kept output, written at a desktop's width, wrapped for this one: the first prompt's row is not repeated at once. A
    // shell resized to several widths may still leave a row of an old prompt: its node keeps no note of where each change
    // of size came in what it kept.
    const top = await until(async () => {
      const l = (await textOf(app, k1))?.split("\n");
      return l && l[0] && l[0] !== l[1] ? l : null;
    }, 5_000);
    assert.ok(top, `one first prompt: ${J((await textOf(app, k1))?.split("\n").slice(0, 4))}`);
    const dock = await app.run(`(() => { const d = document.querySelector('.u-dock'); return !!d && d.getClientRects().length > 0 && getComputedStyle(d).visibility !== 'hidden'; })()`);
    assert.equal(dock, false, "the dock steps aside for the touch keys");
    const keys = await app.run(`[...document.querySelectorAll('.tm-key')].map((b) => ({ k: b.textContent.trim(), h: b.getBoundingClientRect().height, w: b.getBoundingClientRect().width }))`);
    assert.deepEqual(keys.map((k) => k.k), ["Esc", "Tab", "Ctrl", "Alt", "↑", "↓", "←", "→", "/", "-", "|", "~", "Paste"]);
    for (const k of keys) assert.ok(k.h >= 44 && k.w >= 44, `${k.k} is a finger's target: ${J(k)}`);
    const [back, pill, glass, right] = await boxes(app, ".tm-bar .u-bar-back", ".tm-sess", '.tm-tool[aria-label="Find"]', ".tm-key[data-k=right]");
    assert.ok(pill.l - back.r >= 8 && glass.l - pill.r >= 8, `the terminal's pill stands clear of Back and Find: ${J({ back, pill, glass })}`);
    const short = await cutWords(app);
    assert.ok(short.length <= 1 && /^pill-term-work-/.test(short[0]?.[0] ?? "pill-term-work-"), `the folder alone gives way to the bar's width: ${J(short)}`);
    assert.ok(right.r <= 390, `every arrow in reach unscrolled: ${J(right)}`);
    await picture(app, "phone-dark-shell-keys", { surface: "phone", viewport: "390x844", theme: "dark", pointer: "coarse" });
    await typeLine(app, "sleep 300");
    await sleep(800);
    assert.ok(await tap(app, ".tm-key", /^Ctrl$/), ".tm-key" + " pressed");
    assert.equal(await app.run(`document.querySelector('.tm-key[data-k=ctrl]').getAttribute('aria-pressed')`), "true", "Ctrl held");
    await focusPane(app);
    await app.send("Input.insertText", { text: "c" });
    await sleep(300);
    assert.equal(await app.run(`document.querySelector('.tm-key[data-k=ctrl]').getAttribute('aria-pressed')`), "false", "Ctrl let go after one key");
    await typeLine(app, "echo PHONE_INT_$?");
    await sees(app, /PHONE_INT_\d+/);
    step("a phone's Find: room for the words, every control a finger's");
    const phoneFind = async (theme) => {
      assert.ok(await tap(app, ".tm-tool", /^Find$/), "Find pressed");
      await app.until(`document.activeElement?.classList.contains('tm-find-i')`, 5_000);
      await app.send("Input.insertText", { text: "RED_OK" });
      assert.match(await until(() => app.run(`document.querySelector('.tm-find-n')?.textContent.trim() || ''`), 5_000), /^\d+\/\d+$/, "it counts");
      const bar = await app.run(`(() => { const r = (e) => { const b = e.getBoundingClientRect(); return { w: b.width, h: b.height, l: b.left, r: b.right }; }; return { input: r(document.querySelector('.tm-find-i')), bar: r(document.querySelector('.tm-find')), buttons: [...document.querySelectorAll('.tm-find button')].map(r) }; })()`);
      assert.ok(bar.input.w >= 180, `the words have room: ${J(bar)}`);
      const [find, shell] = await boxes(app, ".tm-find", ".tm-view");
      assert.ok(find.t >= shell.b, `at the foot, over none of the terminal: ${J({ find, shell })}`);
      assert.ok(bar.buttons.length === 5 && bar.buttons.every((b) => b.w >= 44 && b.h >= 44 && b.l >= bar.bar.l && b.r <= bar.bar.r + 0.5), `its buttons: ${J(bar)}`);
      await picture(app, `phone-${theme}-find`, { surface: "phone", viewport: "390x844", theme, pointer: "coarse" });
      assert.ok(await tap(app, ".tm-find-b", /^Close find$/), "Close find pressed");
      await app.until("!document.querySelector('.tm-find')", 5_000);
    };
    await phoneFind("dark");
    assert.ok(await tap(app, ".tm-sess", /./), ".tm-sess" + " pressed");
    await app.until(`!!document.querySelector('.tm-sheet .tm-sheet-b')`, 8_000);
    const marked = await app.run(`(() => { const on = document.querySelector('.tm-sheet .tm-sheet-r[data-on]'), s = document.querySelector('.tm-sheet'); return { on: on && getComputedStyle(on).backgroundColor, sheet: getComputedStyle(s).backgroundColor }; })()`);
    assert.ok(marked.on && marked.on !== marked.sheet, `the terminal in use stands out on the sheet: ${J(marked)}`);
    await picture(app, "phone-dark-session-sheet", { surface: "phone", viewport: "390x844", theme: "dark", pointer: "coarse" });
    await key(app, "Escape", "Escape", 27);
    if (SHOTS) {
      await frame(app, { width: 390, height: 844, finger: true, mode: "paper", hash: `#/terminal/${encodeURIComponent(first.node)}/${encodeURIComponent(first.id)}` });
      await app.until(`!!document.querySelector('.tm-keys')`, 20_000);
      await until(() => textOf(app, k1).then((t) => t && /CD_DONE/.test(t)), 20_000);
      await picture(app, "phone-light-shell-keys", { surface: "phone", viewport: "390x844", theme: "light", pointer: "coarse" });
      await phoneFind("light");
      assert.ok(await tap(app, ".tm-sess", /./), ".tm-sess" + " pressed");
      await app.until(`!!document.querySelector('.tm-sheet .tm-sheet-b')`, 8_000);
      await picture(app, "phone-light-session-sheet", { surface: "phone", viewport: "390x844", theme: "light", pointer: "coarse" });
      await key(app, "Escape", "Escape", 27);
    }
    step("a finger's drag scrolls back too");
    await app.run(`__pill.go(${J(atFiles)})`);
    const low = await until(async () => ((z) => (z && z.end > 200 && z.at === z.end ? z : null))(await scroll()), 20_000);
    assert.ok(low, `its output replayed, at the foot: ${J(await scroll())}`);
    const m = await middle();
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: m.x, y: m.y, id: 1 }] });
    for (let i = 1; i <= 10; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: m.x, y: m.y + i * 20, id: 1 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    assert.ok(await until(async () => (await scroll()).at < low.at - 3, 5_000), `the drag scrolled back: ${J(await scroll())}`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 15_000);
    assert.ok(await tap(app, ".u-dock-b[data-tab=more]", /More/), ".u-dock-b[data-tab=more]" + " pressed");
    await app.until(`!!document.querySelector('.u-more .u-more-b')`, 8_000);
    const more = await app.run(`[...document.querySelectorAll('.u-more .u-more-l:not(.u-more-foot) .u-more-b')].map((b) => b.textContent.trim())`);
    assert.equal(more[more.indexOf("Files") + 1], "Terminal", `More: ${J(more)}`);
    assert.ok(await tap(app, ".u-more-b", /^Terminal$/), ".u-more-b" + " pressed");
    await app.until(`/^#\\/terminal/.test(location.hash) && !!document.querySelector('.tm-host')`, 10_000);

    if (SHOTS) {
      step("pictures: the empty state, none online and none open (Desktop, Dark and Light)");
      // None open: every terminal closed, then the screen as it stands.
      for (const t of await app.run(`__pill.the().terminalList().then((g) => g.sessions.map((s) => [s.node, s.id]))`)) await app.run(`__pill.the().terminalClose({ node: ${J(t[0])}, terminalId: ${J(t[1])} }).catch(() => null)`);
      for (const mode of ["ink", "paper"]) {
        await frame(app, { width: 1440, height: 900, finger: false, mode, hash: "#/terminal" });
        await app.until(`!!document.querySelector('.tm-host .u-empty .tm-pill')`, 20_000);
        const tone = await app.run(`({ pill: getComputedStyle(document.querySelector('.tm-host .u-empty .tm-pill')).backgroundColor, page: getComputedStyle(document.querySelector('.tm-page')).backgroundColor })`);
        assert.notEqual(tone.pill, tone.page, `a machine's pill stands out on the page, ${mode}: ${J(tone)}`);
        // The demo's stand-in machines can't have a terminal: each says so on its own pill, after the one that can.
        const starts = await until(async () => ((l) => (l.some((x) => x.note) ? l : null))(await app.run(`[...document.querySelectorAll('.tm-start')].map((b) => ({ name: b.querySelector('.one').textContent, note: b.querySelector('.tm-start-q')?.textContent ?? "" }))`)), 10_000);
        assert.ok(starts, "what stands in the way is said on a machine's pill");
        assert.equal(starts[0].name, "Live studio", `the one that is ready first: ${J(starts)}`);
        assert.ok(starts.every((x) => x.note.split(" ").length <= 3 && !/[.']/.test(x.note)), `tokens, never a sentence: ${J(starts)}`);
        await picture(app, `desktop-${mode === "ink" ? "dark" : "light"}-empty`, { surface: "desktop", viewport: "1440x900", theme: mode === "ink" ? "dark" : "light" });
      }
      assert.ok(await press(app, ".tm-start[data-note]", /Update needed/), "a machine too old for a terminal");
      await app.until("/^#\\/settings\\/updates/.test(location.hash)", 10_000);
      writeFileSync(join(SHOTS, "manifest.json"), J({ shots }, null, 2));
    }
  } catch (e) {
    // What the page said and showed, so a failure says why.
    const facts = await Promise.race([
      app.run(`({ hash: location.hash, toasts: [...document.querySelectorAll('.u-toast, [role=status]')].map((t) => t.textContent.trim()).filter(Boolean).slice(0, 8), tm: document.querySelector('.tm-host')?.innerText.slice(0, 800) ?? null, terms: Object.keys(globalThis.__pillTerminals ?? {}) })`),
      sleep(5000).then(() => "the page did not answer in 5 s"),
    ]).catch((err) => String(err));
    console.log("page:", J(facts));
    console.log("said:", J((app.said ?? []).filter((x) => x.level === "error" || /terminal|xterm/i.test(x.text)).slice(-30).map((x) => x.text.slice(0, 400))));
    console.log("node log:", node?.log().slice(-2500));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

test("how a terminal stands: Reconnecting while its machine is away, its shell running on; Watch only with remote commands off", { skip: why || false, timeout: 300_000 }, async (t) => {
  const app = await appOn(t, true, { width: 1440, height: 900, listen: true, webgl: true });
  let node;
  try {
    node = await liveNode(app, { relay: true });
    const remote = (enabled) => assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled })?.ok, false, `remote commands ${enabled}`);
    const strip = () => app.run(`document.querySelector('.tm-strip')?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
    remote(true);
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } })`);
    assert.ok(await until(() => addressed(app), 30_000), "a shell opened");
    await until(async () => (await textOf(app, await activeKey(app))) !== null, 15_000);
    await typeLine(app, "echo READY_$((40+2))");
    await sees(app, /READY_42/);
    assert.equal(await strip(), "", "nothing said while all is well");

    step("its machine away: Reconnecting; back, what it printed meanwhile comes, once");
    await typeLine(app, "sleep 4; echo AWAY_$((40+3))");
    await sleep(500);
    node.cut();
    assert.ok(await until(async () => /Reconnecting/.test(await strip()), 60_000), `Reconnecting: ${await strip()}`);
    await pictures(app, "reconnecting");
    await sleep(5_000);
    assert.doesNotMatch(await textOf(app, await activeKey(app)), /AWAY_43/, "not heard while it was away");
    node.mend();
    const back = await sees(app, /AWAY_43/, 90_000);
    assert.equal(back.match(/AWAY_43/g).length, 1, `once: ${back.slice(-600)}`);
    assert.ok(await until(async () => (await strip()) === "", 15_000), `the strip gone: ${await strip()}`);
    assert.ok(await until(async () => !/sleep/.test(await app.run(`document.querySelector('.tm-tab[data-on] .tm-tab-b').textContent`)), 10_000), "the tab names no program that ended while it was away");
    await typeLine(app, "echo SAME_$((40+4))");
    await sees(app, /SAME_44/);

    step("opened while its machine is away: Reconnecting; live once it is back, with nothing typed or opened again");
    const away = await addressed(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(2_500);
    node.cut();
    await until(async () => !J(await app.run("__pill.the().terminalList()").catch(() => null)).includes(away.id), 60_000, 500);
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(away.node)}, session: ${J(away.id)} } })`);
    assert.ok(await until(async () => /Reconnecting/.test(await strip()), 20_000), `Reconnecting: ${await strip()}`);
    // Longer than two of the lists asked for every 15 s, none of which speaks of a machine that is away.
    await sleep(34_000);
    assert.match(await strip(), /Reconnecting/, "still there, still Reconnecting");
    assert.equal(await app.run("document.querySelectorAll('.tm-tab').length"), 1, "its tab too");
    node.mend();
    assert.ok(await until(async () => (await strip()) === "" && /SAME_44/.test((await textOf(app, `${away.node}/${away.id}`)) ?? ""), 90_000), `live again: ${await strip()}`);
    await typeLine(app, "echo WOKE_$((40+9))");
    await sees(app, /WOKE_49/);

    step("remote commands off: Watch only: still heard, never typed into; its settings one press away");
    await typeLine(app, "(sleep 6; echo HEARD_$((40+5))) &");
    await sees(app, /\[1\] \d+/);
    remote(false);
    assert.ok(await until(async () => /Watch only/.test(await strip()), 20_000), `Watch only: ${await strip()}`);
    await pictures(app, "watch-only");
    assert.ok(await press(app, ".tm-tool", /^Find$/), "Find pressed");
    await app.until(`document.activeElement?.classList.contains('tm-find-i')`, 5_000);
    await app.send("Input.insertText", { text: "HEARD" });
    const [find, how] = await boxes(app, ".tm-find", ".tm-strip");
    assert.ok(how.t >= find.b, `Find covers none of how it stands: ${J({ find, how })}`);
    await pictures(app, "watch-only-find");
    await key(app, "Escape", "Escape", 27);
    await app.until(`!document.querySelector('.tm-find')`, 5_000);
    await typeLine(app, "echo TYPED_$((40+6))");
    await sees(app, /HEARD_45/);
    assert.doesNotMatch(await textOf(app, await activeKey(app)), /TYPED_/, "nothing typed reached the shell");
    const at = await addressed(app);
    assert.ok(await press(app, ".tm-strip .tm-pill", /^Turn on$/), "Turn on pressed");
    await app.until(`/^#\\/settings\\/places\\/[^/]+\\/remote-commands/.test(location.hash)`, 10_000);

    step("on again: typed into again; off, it can still be closed");
    remote(true);
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, session: ${J(at.id)} } })`);
    assert.ok(await until(async () => (await textOf(app, await activeKey(app))) !== null && (await strip()) === "", 20_000), `typed into again: ${await strip()}`);
    await typeLine(app, "echo AGAIN_$((40+7))");
    await sees(app, /AGAIN_47/);
    remote(false);
    assert.ok(await until(async () => /Watch only/.test(await strip()), 20_000), `Watch only: ${await strip()}`);
    remote(true);
    assert.ok(await until(async () => (await strip()) === "", 20_000), `on again with the pane left open: ${await strip()}`);
    await typeLine(app, "echo INPLACE_$((40+8))");
    await sees(app, /INPLACE_48/);
    remote(false);
    assert.ok(await until(async () => /Watch only/.test(await strip()), 20_000), `Watch only: ${await strip()}`);
    assert.ok(await press(app, ".tm-tab[data-on] .tm-tab-x", /Close/), "its × pressed");
    await app.until(`document.querySelectorAll('.tm-tab').length === 0`, 15_000);
  } catch (e) {
    console.log("page:", J(await app.run(`({ hash: location.hash, tm: document.querySelector('.tm-host')?.innerText.slice(0, 300) ?? null })`).catch(String)));
    console.log("said:", J(await textOf(app, await activeKey(app).catch(() => null)).then((t) => t?.slice(-600), String)));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

test("a program's output never reads the clipboard nor answers for this device, live or drawn again; a lag, a refused watch, a close elsewhere, a restart beside another, a machine that can't be typed into", { skip: why || false, timeout: 420_000 }, async (t) => {
  const app = await appOn(t, true, { width: 1440, height: 900, listen: true, webgl: true });
  const work = mkdtempSync(join(tmpdir(), "pill-term-ask-"));
  let node;
  try {
    node = await liveNode(app);
    const remote = (enabled) => assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled })?.ok, false, `remote commands ${enabled}`);
    remote(true);
    // All this page types into any terminal, and all it does with the clipboard.
    await app.run(`(() => {
      const p = __pill.the();
      const typed = (globalThis.__typed = []), clip = (globalThis.__clip = { reads: 0, writes: [] });
      const input = p.terminalInput;
      p.terminalInput = (req) => (typed.push(atob(req.dataB64)), input.call(p, req));
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText: async () => (clip.reads++, "SECRET"), writeText: async (t) => void clip.writes.push(t) } });
      return true;
    })()`);
    const typed = () => app.run("globalThis.__typed.join('')");
    const forget = () => app.run("(globalThis.__typed.length = 0, true)");
    const clip = () => app.run("globalThis.__clip");
    const hook = (k, what) => app.run(`globalThis.__pillTerminals?.[${J(k)}]?.${what} ?? null`);
    const settled = (k) => until(async () => (await hook(k, "replaying()")) === false, 20_000);
    const strip = () => app.run(`document.querySelector('.tm-strip')?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
    const say = (at, event) => app.run(`(__pill.the().terminalEvent({ node: ${J(at.node)}, terminal_id: ${J(at.id)}, event: ${J(event)} }), true)`);
    const go = (screen) => app.run(`(__pill.go({ project: null, screen: ${J(screen)} }), true)`);
    const shell = (at) => go({ kind: "terminal", node: at.node, session: at.id });
    const open = async (...not) => {
      await go({ kind: "terminal", node: node.id });
      const at = await until(async () => ((a) => (a && !not.includes(a.id) ? a : null))(await addressed(app)), 30_000);
      assert.ok(at, `a shell opened: ${await app.run("location.hash")}`);
      assert.ok(await settled(`${at.node}/${at.id}`), "its first window drawn");
      return at;
    };

    step("a file that asks everything: nothing is answered, the clipboard is never read, its copy is made once");
    const ST = "\x1b\\";
    const asks = ["\x1b[c", "\x1b[>c", "\x1b[=c", "\x1b[5n", "\x1b[6n", "\x1b[?6n", "\x1b[?2026$p", "\x1b[4$p", `\x1bP$q q${ST}`, "\x1b]4;1;?\x07", "\x1b]10;?;?\x07", "\x1b]11;?\x07", "\x1b]12;?\x07", "\x1b]52;c;?\x07", "\x1b[?1004h", "\x1b[?1004l", `\x1b]52;c;${Buffer.from("copied by a program").toString("base64")}\x07`];
    const file = join(work, "asks.bin");
    writeFileSync(file, `${asks.join("")}ASKED_ALL\n`);
    const a = await open();
    const ka = `${a.node}/${a.id}`;
    // What the node answers is read off the line, so none of it is left at the prompt.
    await typeLine(app, `cat ${file}; IFS= read -rs -t 1 -d '' _; echo DONE_$((40+2))`);
    await sees(app, /ASKED_ALL[\s\S]*DONE_42/);
    const live = (await typed()).replace(/^[\s\S]*?DONE_\$\(\(40\+2\)\)\r/, "");
    assert.ok(["", "\x1b[I", "\x1b[O"].includes(live), `live, its focus report at most: ${J(live)}`);
    assert.deepEqual(await clip(), { reads: 0, writes: ["copied by a program"] });

    step("drawn again: a pane put back at once, and one watched afresh; nothing typed, nothing copied");
    for (const [what, ms] of [["at once", 200], ["afresh", 2_500]]) {
      await go({ kind: "none" });
      await app.until("!document.querySelector('.tm-view')", 10_000);
      await forget();
      await sleep(ms);
      await shell(a);
      assert.ok(await settled(ka), `${what}: drawn`);
      await sees(app, /ASKED_ALL[\s\S]*DONE_42/);
      await sleep(400);
      assert.equal(await typed(), "", `${what}: nothing typed`);
      assert.deepEqual(await clip(), { reads: 0, writes: ["copied by a program"] }, what);
    }

    step("a lag: Catching up, then the window alone, with nothing of what was still to be drawn");
    const before = await textOf(app, ka);
    await app.run(`(() => {
      const p = __pill.the(), at = { node: ${J(a.node)}, terminal_id: ${J(a.id)} };
      globalThis.__strips = [];
      const seen = new MutationObserver(() => globalThis.__strips.push(document.querySelector('.tm-strip')?.innerText ?? ''));
      seen.observe(document.querySelector('.tm-view'), { subtree: true, childList: true, characterData: true });
      p.terminalEvent({ ...at, event: { kind: "data", seq: 900000001, data_b64: btoa("STALE_ROW\\r\\n".repeat(400)) } });
      p.terminalEvent({ ...at, event: { kind: "lagged", earliest_seq: 1 } });
      return true;
    })()`);
    assert.ok(await until(() => app.run("globalThis.__strips.some((s) => /Catching up/.test(s))"), 5_000), "Catching up was said");
    assert.ok(await until(async () => (await strip()) === "" && (await hook(ka, "replaying()")) === false, 20_000), `caught up: ${await strip()}`);
    const after = await textOf(app, ka);
    assert.doesNotMatch(after, /STALE_ROW/, "nothing from before it");
    assert.equal(after.match(/ASKED_ALL/g).length, before.match(/ASKED_ALL/g).length, "the window once");
    assert.equal(await typed(), "", "nothing typed");
    assert.deepEqual((await clip()).writes, ["copied by a program"]);
    await typeLine(app, "echo LAGGED_$((40+3))");
    await sees(app, /LAGGED_43/);

    step("a watch refused for now: Reconnecting, then typed into as before");
    await go({ kind: "none" });
    await sleep(2_500);
    await app.run(`(() => { const p = __pill.the(); const real = p.terminalAsk; let left = 2; p.terminalAsk = (...x) => (left-- > 0 ? Promise.reject(new Error("The terminal did not answer in time")) : ((p.terminalAsk = real), real.apply(p, x))); return true; })()`);
    await shell(a);
    assert.ok(await until(async () => /Reconnecting/.test(await strip()), 5_000, 20), `Reconnecting: ${await strip()}`);
    assert.ok(await until(async () => (await strip()) === "", 20_000), `well again: ${await strip()}`);
    await typeLine(app, "echo PASSED_$((40+4))");
    await sees(app, /PASSED_44/);

    step("Restart in the second pane: the new shell is in the second pane, the first as it was");
    const b = await open(a.id);
    await shell(a);
    await app.until(`document.querySelectorAll('.tm-tab').length === 2`, 10_000);
    assert.ok(await press(app, ".tm-tool", /^Split$/), "Split");
    const panes = () => app.run("[...document.querySelectorAll('.tm-pane .tm-view')].map((v) => v.dataset.terminal)");
    assert.ok(await until(async () => J(await panes()) === J([a.id, b.id]), 10_000), `side by side: ${J(await panes())}`);
    await app.run("(document.querySelectorAll('.tm-pane')[1].querySelector('.xterm-helper-textarea').focus(), true)");
    await until(() => app.run("document.querySelectorAll('.tm-view')[1].hasAttribute('data-active')"), 5_000);
    await app.send("Input.insertText", { text: "exit" });
    await key(app, "Enter", "Enter", 13, 0, "\r");
    await app.until("!!document.querySelectorAll('.tm-pane')[1]?.querySelector('.tm-exit')", 15_000);
    assert.ok(await press(app, ".tm-exit button", /^Restart$/), "Restart");
    const now = await until(async () => ((p) => (p.length === 2 && p[0] === a.id && ![a.id, b.id].includes(p[1]) ? p : null))(await panes()), 20_000);
    assert.ok(now, `its new shell beside the first: ${J(await panes())}`);
    assert.equal((await addressed(app)).id, a.id, "the address is the first's");
    assert.ok(await press(app, ".tm-tool", /^Split$/), "Split off");
    await app.until("document.querySelectorAll('.tm-view').length === 1", 10_000);

    step("closed on another device: it reads as ended here, with Restart and Close");
    const c = { node: node.id, id: now[1] };
    await shell(c);
    assert.ok(await settled(`${c.node}/${c.id}`), "drawn");
    await say(c, { kind: "status", busy: false, exited: true });
    await app.until("!!document.querySelector('.tm-exit')", 5_000);
    await forget();
    await focusPane(app);
    await app.send("Input.insertText", { text: "x" });
    await sleep(200);
    assert.equal(await typed(), "", "nothing typed into it");
    assert.ok(await press(app, ".tm-exit button", /^Close$/), "Close");
    await app.until("document.querySelectorAll('.tm-tab').length === 1", 10_000);

    step("a close its machine can't speak for asks; Cancel leaves it");
    await shell(a);
    await app.run(`(() => { const p = __pill.the(); globalThis.__status = p.terminalStatus; p.terminalStatus = () => Promise.reject(new Error("The terminal did not answer in time")); return true; })()`);
    assert.ok(await press(app, ".tm-tab .tm-tab-x", /Close/), "its ×");
    await app.until("!!document.querySelector('.u-confirm')", 5_000);
    assert.match(await app.run("document.querySelector('.u-confirm').innerText"), /Status\s+Unknown/);
    await pictures(app, "close-unknown");
    assert.ok(await press(app, ".u-confirm button", /^Cancel$/), "Cancel");
    await app.until("!document.querySelector('.u-confirm')", 5_000);
    await app.run("(__pill.the().terminalStatus = globalThis.__status, true)");
    assert.equal(await app.run("document.querySelectorAll('.tm-tab').length"), 1, "still open");

    step("remote commands off: a launcher shows what is open there; with nothing open, where they are turned on; no error");
    remote(false);
    assert.ok(await until(async () => /Watch only/.test(await strip()), 20_000), `Watch only: ${await strip()}`);
    const places = async () => {
      await go({ kind: "settings-page", area: "places", path: [node.id] });
      assert.ok(await until(() => press(app, ".us-page button, .us-page [role=button], .us-page a", /^Terminal/), 20_000), "Places' Terminal row");
    };
    await places();
    assert.ok(await until(async () => (await addressed(app))?.id === a.id, 15_000), `the one open there: ${await app.run("location.hash")}`);
    assert.ok(await press(app, ".tm-tab .tm-tab-x", /Close/), "its ×");
    await app.until("document.querySelectorAll('.tm-tab').length === 0", 15_000);
    await places();
    assert.ok(await until(() => app.run("/^#\\/settings\\/places\\/[^/]+\\/remote-commands/.test(location.hash)"), 15_000), `where they are turned on: ${await app.run("location.hash")}`);
    assert.equal(await app.run("document.querySelectorAll('.u-toast-item').length"), 0, "no error said");
  } catch (e) {
    console.log("page:", J(await app.run(`({ hash: location.hash, typed: globalThis.__typed?.slice(-5), clip: globalThis.__clip, toasts: [...document.querySelectorAll('.u-toast-item')].map((t) => t.textContent), views: [...document.querySelectorAll('.tm-view')].map((v) => [v.dataset.terminal, v.hasAttribute('data-active'), !!v.querySelector('.tm-exit')]), strip: document.querySelector('.tm-strip')?.innerText ?? null, page: document.querySelector('.bd')?.innerText.slice(0, 500) ?? null })`).catch(String)));
    console.log("said:", J(await textOf(app, await activeKey(app).catch(() => null)).then((t) => t?.slice(-800), String)));
    console.log("said:", J((app.said ?? []).filter((x) => x.level === "error").slice(-12).map((x) => x.text.slice(0, 300))));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

test("on a hub that does not offer the Terminal: no way to it, its address drawn as Home, nothing asked, and a thread's drawer as it was", { skip: why || false, timeout: 300_000 }, async (t) => {
  const app = await appOn(t, false, { width: 1440, height: 900, listen: true });
  let node;
  try {
    node = await liveNode(app);
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false, "remote commands on");
    // Heard from the page's first line on, a reload of the Terminal's own address: all it asks of the hub (its worker's
    // messages), and all it fetches.
    await app.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `(() => { const sent = (globalThis.__sent = []); const Real = globalThis.Worker; globalThis.Worker = class extends Real { postMessage(m, ...rest) { try { sent.push(JSON.stringify(m) ?? ""); } catch { sent.push("?"); } return super.postMessage(m, ...rest); } }; })()`,
    });
    await app.send("Network.enable", {});
    const address = `#/terminal/${encodeURIComponent(node.id)}`;
    await app.run(`(location.hash = ${J(address)}, true)`);
    app.requests.length = 0;
    await app.send("Page.reload", {});
    const caughtUp = "typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true";
    await app.until(caughtUp, 30_000);
    assert.ok(!(await app.run("(__pill.the().status.features ?? []).includes('feat:terminal')")), "this hub does not offer it");

    step("its address opened cold: Home, the address kept");
    await app.until("!!document.querySelector('.hmi.fxr[aria-label=Files]')", 20_000);
    await sleep(1_000);
    assert.equal(await app.run("location.hash"), address, "the address is left as it was");
    assert.equal(await app.run("document.querySelectorAll('.tm-host, .tm-page, .tm-view').length"), 0, "no Terminal screen");
    assert.ok(await app.run("!!document.querySelector('.home-th')?.getClientRects().length"), "Home is drawn there");

    step("not in Home's menu, the rail, Home's column, Search, Files or Places");
    assert.deepEqual(await homeMenu(app), ["Overview", "Deliverables"], "Home's menu");
    await key(app, "Escape", "Escape", 27);
    await app.until(`${MENU_ITEMS}.length === 0`, 5_000);
    assert.ok(!(await app.run(`[...document.querySelectorAll('.hmi, .col li')].some((b) => /^Terminal/.test(b.getAttribute('aria-label') || b.textContent.trim()))`)), "rail and column");
    await key(app, "k", "KeyK", 75, 2);
    await app.until("!!document.querySelector('.srw input[aria-label=Search]')", 10_000);
    await app.run("(document.querySelector('.srw input[aria-label=Search]').focus(), true)");
    const found = (word) => app.run(`[...document.querySelectorAll('.srw [role=option] .rn')].some((n) => (n.firstChild?.textContent ?? '').trim() === ${J(word)})`);
    await app.send("Input.insertText", { text: "Files" });
    assert.ok(await until(() => found("Files"), 10_000), "Go to offers Files");
    await app.run("(document.querySelector('.srw input[aria-label=Search]').select(), true)");
    await app.send("Input.insertText", { text: "Terminal" });
    await sleep(1_000);
    assert.equal(await found("Terminal"), false, "Go to offers no Terminal");
    await key(app, "Escape", "Escape", 27);
    await key(app, "Escape", "Escape", 27);
    await app.until("!document.querySelector('.srw .veil')", 5_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "files", node: ${J(node.id)}, path: "/tmp" } })`);
    await app.until("!!document.querySelector('.main :is(.fx-t, .fx-rows)')", 30_000);
    await sleep(500);
    assert.equal(await app.run("document.querySelectorAll('.fx-term').length"), 0, "Files' folder header");
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: [${J(node.id)}] } })`);
    await app.until("/Remote commands/.test(document.querySelector('.us-page')?.innerText ?? '')", 20_000);
    assert.ok(!(await app.run("[...document.querySelectorAll('.us-page button, .us-page a, .us-page [role=button]')].some((b) => /^Terminal/.test(b.textContent.trim()))")), "Places' machine page");

    step("nothing of it asked of the hub, xterm.js never fetched");
    const sent = await app.run("globalThis.__sent.length");
    assert.ok(sent > 0, "the page's messages were heard");
    assert.deepEqual(await app.run("globalThis.__sent.filter((m) => /\"terminal[_.]|\"what\":\"terminal/.test(m)).map((m) => m.slice(0, 160))"), [], "no terminal ask");
    const scripts = app.requests.map((r) => r.url).filter((u) => /\.(js|css)(\?|$)/.test(u));
    assert.ok(scripts.length > 0, "the page's fetches were heard");
    assert.deepEqual(scripts.filter((u) => /TerminalScreen|TerminalView|xterm/i.test(u)), [], "no Terminal chunk");

    step("a thread's More → Terminal: the drawer, as it was");
    const thread = await (async () => {
      for (const t of rows(app.hub, "thread").filter((t) => t.project && !t.archived).slice(0, 12)) {
        await app.run(`__pill.go({ project: ${J(t.project)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
        if (!(await app.until(`!!document.querySelector('.thh [aria-label="More"]')`, 10_000).then(() => true, () => false))) continue;
        assert.ok(await press(app, ".thh button", /^More$/), "More pressed");
        await app.until("!!document.querySelector('[data-slot=menu-content]:popover-open .mi')", 8_000);
        if (await app.run("!!document.querySelector('[data-slot=menu-content]:popover-open .mi[value=terminal], [data-slot=menu-content]:popover-open .mi[data-value=terminal]') || [...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].some((m) => m.textContent.trim() === 'Terminal')")) return t.id;
        await key(app, "Escape", "Escape", 27);
      }
      return null;
    })();
    assert.ok(thread, "a thread's More has Terminal");
    await app.run("[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Terminal').click()");
    await app.until("!!document.querySelector('section.term[aria-label=Terminal] .tri input')", 8_000);
    await picture(app, "desktop-dark-off-thread-drawer", { surface: "desktop", viewport: "1440x900", theme: "dark" });
    assert.ok(await press(app, ".term button", /^Close the terminal$/), "its × pressed");
    await app.until("!document.querySelector('section.term')", 8_000);

    step("a phone: no Terminal in More");
    await frame(app, { width: 390, height: 844, finger: true, mode: "ink", hash: "#/" });
    await app.until("!!document.querySelector('.u-dock-b[data-tab=more]')", 15_000);
    assert.ok(await tap(app, ".u-dock-b[data-tab=more]", /More/), "More pressed");
    await app.until("!!document.querySelector('.u-more .u-more-b')", 8_000);
    const more = await app.run("[...document.querySelectorAll('.u-more .u-more-l:not(.u-more-foot) .u-more-b')].map((b) => b.textContent.trim())");
    assert.ok(more.some((m) => /^Files/.test(m)) && !more.some((m) => /^Terminal/.test(m)), `More: ${J(more)}`);
  } catch (e) {
    console.log("page:", J(await app.run("({ hash: location.hash, page: document.querySelector('.bd')?.innerText.slice(0, 400) ?? null })").catch(String)));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});
