// A menu's rows under a finger: 44px on an iPad as on a phone (tablet-touch.css, board9c.css), the compact 32px with a
// mouse. Read on the project's More menu in the sidebar (ProjectHead), the menu the iPad's Layer 3 pass found at 32px,
// and on a thread's More (9–10 rows) in a short landscape window under a finger, where the menu is held to the window
// and scrolls inside itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;

/** Opens Cobalt's More menu and returns each row's label and height, and whether the menu lies inside the window. */
async function projectMenu(app, count) {
  const project = app.world.projects[0];
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
  await app.until(`document.querySelector('.pjn')?.textContent === 'Cobalt'`, 15_000);
  await app.run(`document.querySelector('.pj [data-slot=menu-trigger], .pj .ib').click()`);
  // Eight items (Decisions and Group discussions by outcome left, 18 Dec 2026; Views left, 19 Dec 2026; Deliverables
  // came, 22 Dec 2026; Overview, 25 Dec 2026), seven on a phone, whose list has Overview: each a row. Terminal is one more
  // where the hub offers it (28 Dec 2026).
  const terminal = await app.run(`(__pill.the().status.features ?? []).includes('feat:terminal')`);
  await app.until(`document.querySelectorAll('[role=menu] .mi').length === ${count + (terminal ? 1 : 0)}`, 10_000);
  return app.run(`(() => {
    const menu = document.querySelector('[role=menu]').getBoundingClientRect();
    return {
      rows: [...document.querySelectorAll('[role=menu] .mi')].map((m) => ({ label: m.textContent.trim(), h: m.getBoundingClientRect().height })),
      inside: menu.left >= 0 && menu.top >= 0 && menu.right <= innerWidth && menu.bottom <= innerHeight,
    };
  })()`);
}

async function byTouch(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  assert.equal(await app.run(`matchMedia('(any-hover: none) and (pointer: coarse)').matches`), true, "the page is a touch screen");
}

test("an iPad by touch: the project menu's rows are 44px, the menu inside the window", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await byTouch(app);
    assert.equal(await app.run(`document.querySelector('.app.r27')?.classList.contains('phn')`), false, "the sidebar's frame, not a phone's");
    const m = await projectMenu(app, 8);
    assert.ok(m.rows.every((r) => r.h >= 44), J(m.rows));
    assert.equal(m.inside, true, J(m));
  } finally {
    await app.close();
  }
});

test("a phone by touch: the project menu's rows stay 44px", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await byTouch(app);
    const m = await projectMenu(app, 7);
    assert.ok(m.rows.every((r) => r.h >= 44), J(m.rows));
    assert.equal(m.inside, true, J(m));
  } finally {
    await app.close();
  }
});

test("a desktop with a mouse: the project menu's rows keep their compact 32px", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    assert.equal(await app.run(`matchMedia('(any-hover: hover) and (pointer: fine)').matches`), true, "a mouse");
    const m = await projectMenu(app, 8);
    assert.ok(m.rows.every((r) => Math.abs(r.h - 32) < 0.5), J(m.rows));
    assert.equal(m.inside, true, J(m));
  } finally {
    await app.close();
  }
});

// A short landscape window under a finger (844×390, short-landscape-shell's SHORT[0]: a phone on its side) is a phone,
// drawn in the phone's frame (UX-01), whose menus take the 44px rows too. A thread's More (Thread.tsx: Rename, Pin,
// Copy thread ID, Move to, Terminal, 3–4 Snooze rows, Settle) is then taller than the window: the menu stays inside the
// window and scrolls inside itself, so each row, Settle last, can be scrolled to and lies wholly inside menu and window.
test("a short landscape window by touch: a thread's More keeps 44px rows, inside the window, each row reached by scrolling the menu", async (t) => {
  const app = await openApp({ width: 844, height: 390, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 844, height: 390, deviceScaleFactor: 2, mobile: true });
    await byTouch(app);
    // A phone on its side: the phone's frame, drawn a moment after the window's new size (100-270 ms), so waited for.
    await app.until(`!!document.querySelector('.app.r27.phn')`, 15_000);
    const id = app.world.threads[0];
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`!!document.querySelector('#th-title') && !!document.querySelector('.app.r27>.th>.thh [aria-label=More]')`, 15_000);
    await app.run(`document.querySelector('.app.r27>.th>.thh [aria-label=More]').click()`);
    const MENU = `document.querySelector('[data-slot=menu-content]:popover-open')`;
    await app.until(`(${MENU})?.querySelectorAll('.mi').length >= 9`, 10_000);
    await app.until(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`, 5_000);
    const got = await app.run(`(() => {
      const m = ${MENU};
      const box = (e) => e.getBoundingClientRect();
      const r = box(m), cs = getComputedStyle(m);
      const rows = [...m.querySelectorAll('.mi')];
      const out = {
        role: m.getAttribute('role'), upop: m.classList.contains('upop'), n: rows.length, labels: rows.map((x) => x.textContent.trim()),
        box: { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right) },
        vw: innerWidth, vh: innerHeight, overflowY: cs.overflowY, scrollH: m.scrollHeight, clientH: m.clientHeight,
        short: [], unreached: [],
      };
      out.inside = r.left >= -0.5 && r.top >= -0.5 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5;
      for (const x of rows) { const h = box(x).height; if (h < 43.5) out.short.push(x.textContent.trim() + ' ' + h); }
      // Each row scrolled to the menu's foot, as a finger scrolls it there: then wholly inside the menu's box and the window.
      const pad = m.getBoundingClientRect().top + m.clientTop;
      for (const x of rows) {
        m.scrollTop = 0;
        const end = box(x).bottom - pad;
        m.scrollTop = Math.max(0, end - m.clientHeight);
        const b = box(x), mb = box(m);
        const ok = b.top >= mb.top - 0.5 && b.bottom <= mb.bottom + 0.5 && b.top >= -0.5 && b.bottom <= innerHeight + 0.5;
        if (!ok) out.unreached.push(x.textContent.trim() + ' ' + Math.round(b.top) + '..' + Math.round(b.bottom));
      }
      m.scrollTop = 0;
      return out;
    })()`);
    console.log(`short landscape More: ${J(got)}`);
    assert.equal(got.role, "menu", J(got));
    assert.equal(got.upop, true, J(got));
    assert.ok(got.n >= 9, J(got));
    assert.deepEqual(got.short, [], J(got));
    assert.equal(got.inside, true, J(got));
    // The case the cap is for: the rows are taller than the room the menu has, and the menu scrolls to them.
    assert.ok(got.scrollH > got.clientH, J(got));
    assert.ok(["auto", "scroll"].includes(got.overflowY), J(got));
    assert.deepEqual(got.unreached, [], J(got));
  } finally {
    await app.close();
  }
});

// The cap above holds a menu to the room its side leaves, so it stays safe only while ui-sdk measures a menu uncapped
// before it picks a side (each open mounts it fresh, `showPopover()` before the first `position()`). Were the cap read
// first, a menu opened from a low trigger would measure as "fitting" the sliver below it and be squeezed there instead
// of flipping up. Pinned here: in the same 844×390 window under a finger, a thread's More moved low (its button drawn
// 40px above the window's foot, `position:relative` so nothing else moves) opens above its button, inside the window,
// each 44px row reached by scrolling the menu.
test("a short landscape window by touch: a menu opened from a low trigger flips above it, inside the window, each row reached", async (t) => {
  const app = await openApp({ width: 844, height: 390, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 844, height: 390, deviceScaleFactor: 2, mobile: true });
    await byTouch(app);
    const id = app.world.threads[0];
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    const MORE = `document.querySelector('.app.r27>.th>.thh [aria-label=More]')`;
    await app.until(`!!document.querySelector('#th-title') && !!${MORE}`, 15_000);
    const low = await app.run(`(() => {
      const b = ${MORE};
      const r = b.getBoundingClientRect();
      b.style.position = 'relative';
      b.style.top = (innerHeight - 40 - r.bottom) + 'px';
      return b.getBoundingClientRect().bottom;
    })()`);
    assert.ok(Math.abs(low - (390 - 40)) < 1, `the More button's foot at ${low}`);
    await app.run(`${MORE}.click()`);
    const MENU = `document.querySelector('[data-slot=menu-content]:popover-open')`;
    await app.until(`(${MENU})?.querySelectorAll('.mi').length >= 9`, 10_000);
    await app.until(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`, 5_000);
    const got = await app.run(`(() => {
      const m = ${MENU}, t = ${MORE};
      const box = (e) => e.getBoundingClientRect();
      const r = box(m), tr = box(t);
      const rows = [...m.querySelectorAll('.mi')];
      const out = {
        side: m.getAttribute('data-side'), n: rows.length,
        box: { top: Math.round(r.top), bottom: Math.round(r.bottom) }, trigger: { top: Math.round(tr.top), bottom: Math.round(tr.bottom) },
        scrollH: m.scrollHeight, clientH: m.clientHeight, short: [], unreached: [],
      };
      out.above = r.bottom <= tr.top + 0.5;
      out.inside = r.left >= -0.5 && r.top >= -0.5 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5;
      // Not squeezed into the sliver under the button: the menu takes the larger room above it.
      out.roomUsed = r.height >= Math.min(m.scrollHeight, tr.top - 16) - 1;
      for (const x of rows) { const h = box(x).height; if (h < 43.5) out.short.push(x.textContent.trim() + ' ' + h); }
      const pad = r.top + m.clientTop;
      for (const x of rows) {
        m.scrollTop = 0;
        m.scrollTop = Math.max(0, box(x).bottom - pad - m.clientHeight);
        const b = box(x), mb = box(m);
        const ok = b.top >= mb.top - 0.5 && b.bottom <= mb.bottom + 0.5 && b.top >= -0.5 && b.bottom <= innerHeight + 0.5;
        if (!ok) out.unreached.push(x.textContent.trim() + ' ' + Math.round(b.top) + '..' + Math.round(b.bottom));
      }
      m.scrollTop = 0;
      return out;
    })()`);
    console.log(`low trigger More: ${J(got)}`);
    assert.ok(got.n >= 9, J(got));
    assert.equal(got.above, true, `the menu opens above its low trigger: ${J(got)}`);
    assert.equal(got.inside, true, J(got));
    assert.equal(got.roomUsed, true, `the menu fills the room above, not the sliver below: ${J(got)}`);
    assert.deepEqual(got.short, [], J(got));
    assert.deepEqual(got.unreached, [], J(got));
  } finally {
    await app.close();
  }
});
