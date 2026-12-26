// Pictures of the app with the focus on things and no focus outline drawn (waves/active #14745), for the UI Quality
// Gate's look by eye: the project's "..." menu opened by a click (its first item holding the focus: Overview, or on a
// phone Agent Activity), the composer focused, a button reached by Tab, and a Settings field focused, at the desktop (1440x900, a mouse), a tablet
// (834x1194, a finger) and a phone (390x844, a finger, its Dock), each in Ink (Dark) and Paper (Light). Not a test.
// CHROME=… node test/no-focus-outline-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
const shots = [];
const misses = [];

async function shoot(app, name, look) {
  await wait(350);
  // What the picture holds: the focused element and every ring on it, its wrappers or its face (there should be none).
  const said = await app.run(`(() => {
    const a = document.activeElement;
    const ring = (e, p) => { const s = getComputedStyle(e, p); return s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0 ? s.outlineStyle + ' ' + s.outlineWidth : ''; };
    const rings = [];
    if (a && a !== document.body) for (const [e, p] of [[a, null], [a, '::before'], [a, '::after'], ...(function* () { for (let e = a.parentElement; e && e !== document.documentElement; e = e.parentElement) yield [e, null]; })(), ...(a.nextElementSibling ? [[a.nextElementSibling, null]] : [])]) { const r = ring(e, p); if (r && (e === a || e.matches(':focus-within') || p)) rings.push((e.className?.baseVal ?? e.className ?? e.tagName) + (p ?? '') + ' ' + r); }
    return { focus: a && a !== document.body ? a.tagName.toLowerCase() + ' ' + String(a.getAttribute('aria-label') ?? a.textContent ?? '').trim().slice(0, 40) : null, visible: !!a?.matches?.(':focus-visible'), kbd: document.documentElement.dataset.kbd ?? null, rings };
  })()`);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  shots.push(`${name}.png`);
  console.log(`shot ${name}.png ${look ?? ""} ${J(said)}`);
  if (said.rings.length) console.log(`RING ${name}: ${J(said.rings)}`);
}

async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(name);
    console.log(`skip ${name}: ${String(e.message).slice(0, 300)}`);
  }
}

async function mode(app, m) {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr, .pd').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await wait(250);
}
const key = async (app, k, code, vk) => {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
};
async function press(app, expr, finger) {
  const r = await app.run(`(() => { const e = ${expr}; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (finger) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: r.x, y: r.y }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } else {
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: r.x, y: r.y });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: r.x, y: r.y, button: "left", buttons: 1, clickCount: 1 });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: r.x, y: r.y, button: "left", buttons: 0, clickCount: 1 });
  }
}

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, scale: 1 });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const project = app.world.projects[0];
    for (const m of ["ink", "paper"]) {
      const tag = (s) => `${view}-${m === "ink" ? "dark" : "light"}-${s}`;

      // The project's "..." menu, opened by a click or a tap: its first item (Overview; a phone's, Agent Activity) takes the focus.
      await attempt(tag("project-menu"), async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
        const trigger = `document.querySelector('.pj [data-slot=menu-trigger]')`;
        await app.until(`!!${trigger} && ${trigger}.getClientRects().length > 0`, 15_000);
        await mode(app, m);
        await press(app, trigger, finger);
        await app.until(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].some((i) => i.textContent.trim() === 'Agent Activity')`, 5_000);
        await shoot(app, tag("project-menu"), "(opened by a click/tap)");
        // The keyboard on Overview: what a menu opened from the keyboard shows.
        if (!finger) {
          await key(app, "Escape", "Escape", 27);
          await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`, 3_000);
          await key(app, "Tab", "Tab", 9);
          await app.run(`(${trigger}.focus(), true)`);
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, text: "\r", unmodifiedText: "\r" });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
          await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open .mi')`, 3_000);
          await shoot(app, tag("project-menu-keyboard"), "(opened by Enter)");
          await key(app, "ArrowDown", "ArrowDown", 40);
          await shoot(app, tag("project-menu-keyboard-arrow"), "(ArrowDown: the keyboard's item tinted, no ring)");
        }
        await key(app, "Escape", "Escape", 27);
        await wait(200);
      });

      // The composer focused (the box draws nothing round it), then a button reached by Tab.
      await attempt(tag("composer-focus"), async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
        await app.until(`!!document.querySelector('#msg')`, 15_000);
        await mode(app, m);
        await press(app, `document.querySelector('#msg')`, finger);
        await app.until(`document.activeElement === document.querySelector('#msg') || document.activeElement?.closest?.('#msg')`, 3_000);
        await shoot(app, tag("composer-focus"));
        if (!finger) {
          let on = null;
          for (let i = 0; i < 8 && !on; i++) {
            await key(app, "Tab", "Tab", 9);
            on = await app.run(`(() => { const a = document.activeElement; return a?.matches?.('button') && a.closest('form.comp, .cmp') ? a.getAttribute('aria-label') ?? a.textContent : null; })()`);
          }
          if (!on) throw new Error("Tab reached no composer button");
          await shoot(app, tag("tab-button"), `(Tab on ${on})`);
        }
      });

      // A Settings field focused (by Tab from the page, as a keyboard does).
      await attempt(tag("settings-focus"), async () => {
        let field = null;
        for (const area of ["general", "voice", "memory", "places", "models"]) {
          await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)} } })`);
          await app.until(`!!document.querySelector('.main')`, 15_000).catch(() => {});
          await wait(500);
          field = await app.run(`(() => { const e = [...document.querySelectorAll('.main select, .main input:not([type=checkbox]):not([type=radio]):not([type=hidden]), .main textarea')].find((e) => !e.disabled && e.getClientRects().length); if (!e) return null; e.scrollIntoView({ block: 'center' }); window.__nfoField = e; return ${J(area)}; })()`);
          if (field) break;
        }
        if (!field) throw new Error("no Settings field shown");
        await mode(app, m);
        await key(app, "Tab", "Tab", 9);
        await app.run(`(window.__nfoField.focus({ preventScroll: true }), true)`);
        await shoot(app, tag(`settings-focus-${field}`));
      });

      // The phone's Dock: a tab focused by the keyboard.
      if (view === "phone") {
        await attempt(tag("dock-focus"), async () => {
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
          await app.until(`!!document.querySelector('.u-dock-b')`, 10_000);
          await mode(app, m);
          await key(app, "Tab", "Tab", 9);
          await app.run(`(document.querySelector('.u-dock-b').focus(), true)`);
          await shoot(app, tag("dock-focus"));
        });
      }
    }
  } finally {
    await app.close();
  }
}
console.log(`SHOTS ${shots.length}: ${shots.join(" ")}`);
if (misses.length) console.log(`MISSED ${misses.length}: ${misses.join(" ")}`);
