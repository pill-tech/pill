// No focus outlines anywhere (owner, 2026-12-15: "Native apps do not get focus outlines"; waves/active #14745), in the
// page (CHROME): the project's menu opened by a click, a real Tab walk, every control on the app's screens focused after
// a keyboard's press, the palette, a Page's frame and the desktop's page, each with no ring on the focused element, its
// ::before / ::after, its wrappers or the face beside it; the state outlines and the inline rename's surface still drawn.
// The same rules read as source (no browser, so on every PR) are no-focus-outline-static.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const PILL = resolve(HERE, "../../..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const live = !!process.env.CHROME;
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");

// ------------------------------------------------------------------ in the page

/**
 * Page code: `el` focused, the rings that came with the focus, as `[where, style width]` (the element, its ::before /
 * ::after, each ancestor and the next sibling, the one a hidden input's face is); a ring drawn before the focus as well
 * (a state outline) is not one. `focus` focuses it, or it is already.
 */
const RINGS = `(() => {
  const look = (e, p) => { const s = getComputedStyle(e, p); return s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0 ? s.outlineStyle + ' ' + s.outlineWidth : ''; };
  const name = (e) => e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + (typeof e.className === 'string' && e.className ? '.' + e.className.trim().split(/\\s+/).slice(0, 3).join('.') : '');
  const parts = (el) => { const out = [[el, null], [el, '::before'], [el, '::after']]; for (let e = el.parentElement; e && e !== document.documentElement; e = e.parentElement) out.push([e, null]); if (el.nextElementSibling) out.push([el.nextElementSibling, null]); return out; };
  const doc = (el) => el.ownerDocument;
  window.__rings = (el, focus = true) => {
    if (focus) {
      doc(el).activeElement?.blur?.();
      const before = parts(el).map(([e, p]) => look(e, p));
      el.focus({ preventScroll: true });
      if (doc(el).activeElement !== el) return null;
      return parts(el).flatMap(([e, p], i) => { const now = look(e, p); return now && now !== before[i] ? [[name(e) + (p ?? ''), now]] : []; });
    }
    return parts(el).flatMap(([e, p], i) => { const now = look(e, p); return now && (i < 3 || e.matches(':focus-within, :has(:focus)')) ? [[name(e) + (p ?? ''), now]] : []; });
  };
  return true;
})()`;
/** Page code: every control shown that takes the focus. */
const SHOWN = `[...document.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea, summary, [tabindex]:not([tabindex="-1"]), [contenteditable=true], [role=menuitem], [role=option], [role=tab]')].filter((e) => !e.disabled && e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden')`;
/** Page code: every control shown that takes the focus, each focused in turn: the ones that drew a ring, at most `cap`. */
const SWEEP = (cap = 160) => `(() => {
  const shown = ${SHOWN}.slice(0, ${cap});
  const bad = [];
  let tried = 0;
  for (const e of shown) { const r = __rings(e); if (r === null) continue; tried++; if (r.length) bad.push(r); }
  document.activeElement?.blur?.();
  return { tried, bad: bad.slice(0, 12) };
})()`;
const key = async (app, k, code, vk, modifiers = 0) => {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
};
/**
 * Waits for the screen to settle: the count of controls shown holds for `still` ms (a screen mounts its parts over a
 * few frames, the phone's New screen its composer's controls and the Dock after `#msg`), `ms` at most; that count.
 */
async function settled(app, { still = 600, ms = 10_000 } = {}) {
  const end = Date.now() + ms;
  let n = -1, since = Date.now();
  for (;;) {
    const now = await app.run(`${SHOWN}.length`);
    if (now !== n) (n = now), (since = Date.now());
    else if (Date.now() - since >= still || Date.now() >= end) return n;
    await sleep(100);
  }
}
/** A real Tab press: the browser's own keyboard modality, and main.tsx's `data-kbd`, as a keyboard sets them. */
const tab = (app, shift = false) => key(app, "Tab", "Tab", 9, shift ? 8 : 0);
async function mode(app, m) {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr, .pd').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await sleep(150);
}

test("in the page: the project's menu, a Tab walk and every control on the app's screens draw no focus ring; state outlines stay", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ hover: true, width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await app.run(RINGS);
    const project = app.world.projects[0];
    const thread = app.world.threads?.[0];

    for (const m of ["ink", "paper"]) {
      // 1. The project's "..." menu, opened by a click: its first item (Overview) takes the focus, then the
      //    keyboard moves down it.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`!!document.querySelector('.pj [data-slot=menu-trigger]')`, 15_000);
      await mode(app, m);
      await app.run(`document.querySelector('.pj [data-slot=menu-trigger]').click()`);
      await app.until(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].some((i) => i.textContent.trim() === 'Agent Activity')`);
      await sleep(250);
      const menu = await app.run(`(() => {
        const items = [...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')];
        const a = document.activeElement, agent = items.find((i) => i.textContent.trim() === 'Agent Activity');
        return { focusIn: items.includes(a) || !!a?.closest?.('[data-slot=menu-content]'), rings: items.flatMap((i) => __rings(i, false)), active: a ? __rings(a, false) : [], trigger: __rings(document.querySelector('.pj [data-slot=menu-trigger]'), false), agent: !!agent };
      })()`);
      assert.equal(menu.agent, true, `${m}: Agent Activity in the project's menu`);
      assert.deepEqual([menu.rings, menu.active, menu.trigger], [[], [], []], `${m}: no ring in the project's menu opened by a click: ${J(menu)}`);
      for (let i = 0; i < 3; i++) {
        await key(app, "ArrowDown", "ArrowDown", 40);
        await sleep(80);
        const r = await app.run(`(() => { const a = document.activeElement; return { on: a?.textContent?.trim() ?? null, rings: a ? __rings(a, false) : [], items: [...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].flatMap((i) => __rings(i, false)) }; })()`);
        assert.deepEqual([r.rings, r.items], [[], []], `${m}: no ring on ${r.on} as the keyboard moves down the menu: ${J(r)}`);
      }
      await key(app, "Escape", "Escape", 27);
      await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`, 3_000);

      // 2. A real Tab walk from the top of the page: each stop, its wrappers and its face (the next sibling, as an
      //    input + span's is), no ring: each stop focused again where it is, the keyboard's modality kept.
      await app.run(`(document.activeElement?.blur?.(), true)`);
      const walk = [];
      for (let i = 0; i < 40; i++) {
        await tab(app);
        await sleep(30);
        const r = await app.run(`(() => { const a = document.activeElement; if (!a || a === document.body) return null; return { on: a.tagName + '.' + String(a.className).slice(0, 40), kbd: document.documentElement.dataset.kbd ?? null, visible: a.matches(':focus-visible'), rings: __rings(a, true) ?? [] }; })()`);
        if (r) walk.push(r);
      }
      assert.ok(walk.length >= 10, `${m}: Tab moves through the page (${walk.length} stops)`);
      assert.ok(walk.every((w) => w.kbd === "1"), `${m}: a keyboard's Tab is known (data-kbd)`);
      assert.ok(walk.some((w) => w.visible), `${m}: the browser sees a keyboard's focus (:focus-visible)`);
      assert.deepEqual(walk.filter((w) => w.rings.length), [], `${m}: no ring on any Tab stop`);
    }

    // 3. Every control on the app's screens, focused after a keyboard's Tab (so :focus-visible holds), Dark then Light.
    const screens = [
      ["project home", `{ project: ${J(project)}, screen: { kind: "none" } }`, ".col"],
      ["new thread composer", `{ project: ${J(project)}, screen: { kind: "new" } }`, "#msg"],
      ...(thread ? [["thread", `{ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }`, ".thh"]] : []),
      ["inbox", `{ project: null, screen: { kind: "needs" } }`, ".main"],
      ["files", `{ project: null, screen: { kind: "files" } }`, ".main"],
      ["wiki", `{ project: ${J(project)}, screen: { kind: "wiki" } }`, ".main"],
      ["board", `{ project: ${J(project)}, screen: { kind: "board" } }`, ".main"],
      ["agent activity", `{ project: ${J(project)}, screen: { kind: "agent-discussions" } }`, ".main"],
      ["usage", `{ project: null, screen: { kind: "usage" } }`, ".main"],
      ["settings general", `{ project: null, screen: { kind: "settings-page", area: "general" } }`, ".main"],
      ["settings models", `{ project: null, screen: { kind: "settings-page", area: "models" } }`, ".main"],
      ["settings voice", `{ project: null, screen: { kind: "settings-page", area: "voice" } }`, ".main"],
      ["settings places", `{ project: null, screen: { kind: "settings-page", area: "places" } }`, ".main"],
      ["settings memory", `{ project: null, screen: { kind: "settings-page", area: "memory" } }`, ".main"],
      ["project settings", `{ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } }`, ".main"],
    ];
    let tried = 0;
    const bad = [];
    for (const m of ["ink", "paper"]) {
      for (const [what, at, ready] of screens) {
        await app.run(`__pill.go(${at})`);
        const there = await app.until(`!!document.querySelector(${J(ready)})`, 15_000).then(() => true, () => false);
        if (!there) continue;
        await settled(app);
        await mode(app, m);
        await tab(app);
        const r = await app.run(SWEEP());
        tried += r.tried;
        for (const b of r.bad) bad.push(`${m} ${what}: ${J(b)}`);
      }
    }
    assert.ok(tried >= 200, `controls focused across the screens: ${tried}`);
    assert.deepEqual(bad, [], "a focused control (or its wrapper, or its face) drew a ring");

    // 4. The palette (Cmd+K): its field focused on open, by a keyboard too; nothing round its box.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await tab(app);
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true }))`);
    const pal = await app.until(`(() => { const a = document.activeElement; return a && a.matches('input, textarea') && a.closest('[role=dialog], .pal') ? a : null; })() && true`, 5_000).then(() => true, () => false);
    if (pal) {
      const r = await app.run(`(() => { const a = document.activeElement; return { kbd: document.documentElement.dataset.kbd ?? null, rings: __rings(a, false) }; })()`);
      assert.deepEqual(r.rings, [], `no ring round the palette's field: ${J(r)}`);
      await key(app, "Escape", "Escape", 27);
    }

    // 5. State outlines are drawn still, and the inline rename's surface. (A contact thread's answering bubble, .atm.aon,
    //    is no more: Find paints its match instead, Wave F.)
    const state = await app.run(`(() => {
      const host = document.querySelector('.bd .app') ?? document.body;
      const d = document.createElement('div');
      d.innerHTML = '<div class="pdr"><label class="popt on">A</label></div>';
      host.append(d);
      const out = { popt: __rings(d.querySelector('.popt'), false) };
      d.remove();
      return out;
    })()`);
    assert.ok(state.popt.some(([, v]) => /solid/.test(v)), `a picked option's outline stays: ${J(state)}`);
    if (thread) {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      const btn = `document.querySelector('#th-title>.th-title-btn')`;
      if (await app.until(`!!${btn}`, 15_000).then(() => true, () => false)) {
        await app.run(`${btn}.click()`);
        await app.until(`document.activeElement?.matches('.th-title-in')`, 5_000);
        const f = await app.run(`(() => { const s = getComputedStyle(document.activeElement); return { outline: s.outlineStyle, ring: s.boxShadow, ground: s.backgroundColor }; })()`);
        assert.equal(f.outline, "none", J(f));
        assert.equal(f.ring, "none", J(f));
        assert.match(f.ground, /^rgb\(/, `the rename field keeps its own ground: ${J(f)}`);
        await key(app, "Escape", "Escape", 27);
      }
    }
  } finally {
    await app.close();
  }
});

test("in the page, on a tablet and a phone (a finger): the project's menu, the composer and the Dock draw no focus ring", { skip: !live && "CHROME is not set" }, async (t) => {
  for (const [width, height] of [[834, 1194], [390, 844]]) {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      await app.run(RINGS);
      const project = app.world.projects[0];
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
      await app.until(`!!document.querySelector('#msg')`, 15_000);
      const shown = await settled(app);
      await tab(app);
      const r = await app.run(SWEEP());
      assert.ok(r.tried > 5, `${width}: controls focused (${r.tried} of ${shown} shown)`);
      assert.deepEqual(r.bad, [], `${width}: no ring on a focused control: ${J(r)}`);
      const trigger = `document.querySelector('.pj [data-slot=menu-trigger]')`;
      if (await app.until(`!!${trigger} && ${trigger}.getClientRects().length > 0`, 3_000).then(() => true, () => false)) {
        await app.run(`${trigger}.click()`);
        await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open .mi')`, 3_000);
        await sleep(250);
        const menu = await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].flatMap((i) => __rings(i, false))`);
        assert.deepEqual(menu, [], `${width}: no ring in the project's menu`);
        await key(app, "Escape", "Escape", 27);
      }
    } finally {
      await app.close();
    }
  }
});

test("in the page: a Page's frame (kit.css), an html-view and the desktop's startup page draw no focus ring", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1024, height: 768, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await app.run(RINGS);
    const kit = source("sidebar-pages/kit.css");
    const desk = readFileSync(resolve(PILL, "desktop/ui/index.html"), "utf8").replace(/<script[\s\S]*?<\/script>/g, "");
    // An agent's html-view, as viz/view.ts writes its page (its bridge script left out: the frame here runs none).
    const { load } = await import("./ts.mjs");
    const V = await load("viz/view");
    const view = V.viewPage({ id: "v", html: '<input aria-label="Name"> <button>Go</button> <a href="#x">Link</a>', height: 120 }, null, "tok", true).replace(/<script>[\s\S]*?<\/script>/g, "");
    assert.ok(view.includes(V.NO_RING), "the view's page starts with no ring");
    const frames = {
      view,
      kit: `<!doctype html><html data-frame="side"><head><style>${kit}</style></head><body><main class="u-page"><button class="u-btn">Go</button> <a href="#x">Link</a> <input class="u-input" aria-label="Name"> <select class="u-select" aria-label="Pick"><option>One</option></select><div class="u-chart-plot" tabindex="0">plot</div></main></body></html>`,
      desktop: desk,
    };
    for (const [what, html] of Object.entries(frames)) {
      await app.run(`(() => { const f = document.createElement('iframe'); f.id = 'nfo-frame'; f.style.cssText = 'position:fixed;left:0;top:0;width:600px;height:400px;z-index:99;border:0'; f.srcdoc = ${J(html)}; document.body.append(f); return true; })()`);
      await app.until(`document.querySelector('#nfo-frame')?.contentDocument?.readyState === 'complete' && !!document.querySelector('#nfo-frame').contentDocument.querySelector('button')`, 5_000);
      await tab(app);
      const r = await app.run(`(() => {
        const d = document.querySelector('#nfo-frame').contentDocument;
        const shown = [...d.querySelectorAll('button, a[href], input, select, [tabindex]')];
        const out = { tried: 0, bad: [], line: null };
        for (const e of shown) { const r = __rings(e); if (r === null) continue; out.tried++; if (r.length) out.bad.push(r); if (e.matches('.u-input')) out.line = getComputedStyle(e).borderTopColor; }
        return out;
      })()`);
      await app.run(`(document.querySelector('#nfo-frame').remove(), true)`);
      assert.ok(r.tried >= 1, `${what}: its controls focused (${J(r)})`);
      assert.deepEqual(r.bad, [], `${what}: no ring on a focused control: ${J(r)}`);
      if (what === "kit") assert.ok(r.line && !/rgba\(\d+, \d+, \d+, 0\)|transparent/.test(r.line), `a focused field keeps its line: ${J(r)}`);
    }
  } finally {
    await app.close();
  }
});
