// What the swipe back's fidelity suite and its pictures share (board waves/active #55421): a demo with a long list, a
// finger, and one reading of everything that must not move between a peek and the list landed on.

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMorePages, openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

/** The page's own readings: the list's parts, its rows by where they stand, and a sampler of what is painted. */
const PAGE = String.raw`window.__f = {
  app: () => document.querySelector('.app.r27'),
  part: (c) => document.querySelector('.app.r27 > .' + c),
  y: (n) => Math.round(n * 100) / 100,
  // Everything of the list that must stand as it lands: up and down only, a peek being on its way in sideways.
  list() {
    const col = __f.part('col'), s = getComputedStyle(col), at = (e) => { const r = e.getBoundingClientRect(); return [__f.y(r.top), __f.y(r.height)]; };
    const box = col.getBoundingClientRect(), dock = document.querySelector('.u-dock');
    const rows = {};
    for (const li of col.querySelectorAll('li:not([data-spacer])')) {
      const r = li.getBoundingClientRect();
      if (r.height > 0 && r.bottom > box.top && r.top < box.bottom) rows[li.dataset.threadId ?? li.textContent.trim().slice(0, 40)] = __f.y(r.top);
    }
    return {
      display: s.display, gap: s.rowGap, top: col.scrollTop, length: col.scrollHeight, width: col.clientWidth, height: col.clientHeight,
      col: at(col), head: at(__f.part('sh')), rail: at(__f.part('rail')),
      tools: [...__f.part('sh').querySelectorAll(':scope > .tn:not(.sh-back)')].filter((e) => e.checkVisibility()).length,
      dockClass: __f.app().classList.contains('dock'), dock: dock ? at(dock) : null, uDock: document.documentElement.dataset.uDock ?? null,
      foot: getComputedStyle(__f.app()).paddingBottom, tab: dock?.querySelector('[aria-current=page]')?.dataset.tab ?? null, rows,
    };
  },
  // How much of the list its spacers stand for: 0 for one drawn whole.
  spacers: () => Math.round([...__f.part('col').querySelectorAll('li[data-spacer]')].reduce((n, e) => n + e.getBoundingClientRect().height, 0)),
  // Drawn and not to be seen: held back for a moment, itself or what it is in (NeedsYou.tsx).
  unseen: (el) => { for (let at = el; at; at = at.parentElement) if (Number(getComputedStyle(at).opacity) === 0) return true; return false; },
  // The swipe's own layers, and anything of it left on what stays.
  layers: () => [...__f.app().querySelectorAll(':scope > :is(.u-swb-scrim, .u-swb-plate, .u-swb-lift, [data-swb-pane])')].length,
  styles: () => ['th', 'main', 'sh', 'rail', 'col', 'u-dock'].flatMap((c) => __f.part(c) ? [[c, ['transform', 'transition', 'opacity', 'will-change'].filter((k) => __f.part(c).style.getPropertyValue(k)).join(' ')]] : []).filter(([, s]) => s).concat(Object.keys(__f.app().dataset).filter((k) => k.startsWith('swb')).map((k) => ['app', k])),
  scrollerOf(el) {
    for (let at = el; at; at = at.parentElement) if (/(auto|scroll)/.test(getComputedStyle(at).overflowY)) return at;
    return null;
  },
  // Each frame as it is painted: read by a size watch made in that very frame, so it is told last of all of them, after
  // layout and after every put-back the app makes on being told, with nothing but the paint to come. (A task after the
  // frame may come after another's change to the page, and would read a layout that was never painted.) It reads in the
  // second round of watches, which the first's own changes are told in.
  sample(read) {
    const out = { stop: false, seen: [] };
    const box = document.createElement('div'), deep = document.createElement('div');
    box.style.cssText = 'position:fixed;width:1px;height:1px;visibility:hidden;contain:strict';
    box.append(deep);
    document.body.append(box);
    const once = (el, then) => { const ro = new ResizeObserver(() => { ro.disconnect(); then(); }); ro.observe(el); };
    const tick = () => {
      if (out.stop) return void box.remove();
      once(box, () => once(deep, () => { const v = read(); if (v !== null) out.seen.push(v); }));
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    window.__fs = out;
    return true;
  },
  sampled() { window.__fs.stop = true; return window.__fs.seen; },
};`;

export const SIZES = { phone: { w: 390, h: 844, touch: true }, landscape: { w: 844, h: 390, touch: true }, tablet: { w: 834, h: 1194, touch: true }, desktop: { w: 1440, h: 900, touch: false } };

/** The app at a size, its demo at rest: a finger's `drag` and `press`, and `load` (the page again, in a mode). `reduced`: less motion asked. */
export async function fidelityApp(size, { threads = 0, reduced = false, signal = null } = {}) {
  const v = SIZES[size];
  const app = await openApp({ quiet: true, threads, width: v.w, height: v.h, hover: !v.touch, signal });
  try {
    const media = [...(v.touch ? [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]] : []), ...(reduced ? [["prefers-reduced-motion", "reduce"]] : [])];
    if (v.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    if (media.length) await app.send("Emulation.setEmulatedMedia", { features: media.map(([name, value]) => ({ name, value })) });
    // Loaded again under the finger: the swipe back is put in as the shell starts.
    const load = async (query = "") => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${query}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 .col, .app.r27 .main') && matchMedia('(pointer: coarse)').matches === ${v.touch}`, 30_000);
      await app.run(PAGE);
    };
    await load();
    // A thread starting or ending a turn moves between the lists, and every row under it with it.
    let still = 0;
    for (const end = Date.now() + 120_000; still < 8; await sleep(250)) {
      still = rows(app.hub, "thread").some((t) => t.state === "running" || (!!t.turn && t.state !== "queued")) ? 0 : still + 1;
      if (Date.now() > end) throw new Error("the demo did not come to rest");
    }
    const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
    /** The page's own work slowed `rate` times, as an old phone's or a busy machine's is. */
    const slow = (rate) => app.send("Emulation.setCPUThrottlingRate", { rate });
    /** A finger in from the edge, drawn to `x` and held there. */
    const drag = async (x, { from = 6, y = 420, begin = true } = {}) => {
      if (begin) await touch("touchStart", from, y);
      for (let i = 1; i <= 12; i++) {
        await touch("touchMove", from + ((x - from) * i) / 12, y);
        await sleep(16);
      }
      await sleep(60);
    };
    /** A press at an element's middle, as its device makes one. */
    const press = async (el) => {
      const p = await app.run(`(() => { const r = (${el}).getBoundingClientRect(); return { x: r.left + Math.min(r.width / 2, 120), y: r.top + r.height / 2 }; })()`);
      if (v.touch) return void (await touch("touchStart", p.x, p.y), await touch("touchEnd"));
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    };
    return { app, v, load, slow, touch, drag, press };
  } catch (e) {
    await app.close();
    throw e;
  }
}

/** Waits until `length` (an expression for a height) holds for a second. */
export async function settled(app, length) {
  let was = null;
  for (let same = 0, end = Date.now() + 30_000; same < 5; await sleep(200)) {
    const now = await app.run(length);
    same = now !== null && now === was ? same + 1 : 0;
    was = now;
    if (Date.now() > end) throw new Error(`never held still: ${length}`);
  }
  return was;
}

/** The project's list on a phone, all of its discussions out, scrolled to `frac` of its way as a finger does. */
export async function scrolledList(app, project, frac) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
  await app.until(`__f.app().classList.contains('side') && document.querySelectorAll('.col section[aria-label=Discussions] li.trw').length >= 3`, 30_000);
  // "Show N more", then the pages after it (a working set's "Load more").
  await app.run(`(document.querySelector('.col section[aria-label=Discussions] .row.sb-more[data-more-toggle=expand]')?.click(), true)`);
  await settled(app, `__f.part('col').scrollHeight`);
  if (await app.run(`[...document.querySelectorAll('.col section[aria-label=Discussions] .row.mo')].some((b) => /^(Load more|Loading)/.test(b.textContent.trim()))`)) {
    await loadMorePages(app, "Discussions");
    await settled(app, `__f.part('col').scrollHeight`);
  }
  await app.run(`(() => { const c = __f.part('col'); c.dispatchEvent(new WheelEvent('wheel', { bubbles: true })); c.scrollTop = Math.round((c.scrollHeight - c.clientHeight) * ${frac}); })()`);
  await sleep(200);
  await settled(app, `__f.part('col').scrollHeight`);
  return app.run(`__f.list()`);
}

/** Enough of everything for the Inbox, an outcome and Routines each to scroll on the tallest screen. */
export function fillLists(app) {
  const project = app.world.projects[0];
  const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title && t.state !== "archived").id;
  for (let i = 0; i < 34; i++) cmd(app.hub, "ask.raise", { thread, title: `Kept question ${i + 1}`, parts: [{ kind: "text", question: `What should number ${i + 1} say?` }] });
  for (let i = 0; i < 8; i++) cmd(app.hub, "notice.post", { project, text: `Kept notice ${i + 1}`, key: `kept-${i}` });
  cmd(app.hub, "outcome.create", { project, title: "Kept outcome" });
  const outcome = rows(app.hub, "outcome").find((o) => o.project === project && o.title === "Kept outcome").id;
  for (let i = 0; i < 44; i++) cmd(app.hub, "item.file", { project, outcome, title: `Kept task ${i + 1}`, closes_on: { kind: "manual" }, auto_dispatch: false });
  for (let i = 0; i < 40; i++) cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: `Kept routine ${i + 1}`, when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } } });
  return {
    project,
    lists: [
      { what: "the Inbox", place: { project, screen: { kind: "needs" } }, row: ".main .akrl > li[data-ask-id] > .ar, .mbi-l > li[data-ask-id] > .ar", opened: "/needs/" },
      { what: "an outcome", place: { project, screen: { kind: "outcome", id: outcome } }, row: ".main.s10e button.ar[data-item]", opened: null },
      { what: "Routines", place: { project, screen: { kind: "runs" } }, row: ".rt-host .rt-phl > li a, .rt-host .rt-phl > li button, .rt-host a.rt-row", opened: "/runs/" },
    ],
  };
}

/** Opens a list with every row out, scrolled `frac` of its way; what was read of it at rest. */
export async function openList(app, list, frac) {
  await app.run(`__pill.go(${J(list.place)})`);
  const ROWS = `[...document.querySelectorAll(${J(list.row)})].filter((e) => e.checkVisibility())`;
  const S = `__f.scrollerOf((${ROWS})[0])`;
  // Every fold opened and every "Show N more" there is, pressed as they come.
  const FOLDS = `[...document.querySelectorAll('.app.r27 > .main :is(button.fw, button.fold)[aria-expanded=false]')].filter((e) => e.checkVisibility())`;
  await app.until(`(${ROWS}).length > 0 || (${FOLDS}).length > 0`, 30_000);
  for (let i = 0; i < 4 && (await app.run(`(() => { const f = ${FOLDS}; f.forEach((b) => b.click()); return f.length; })()`)); i++) await sleep(300);
  await app.until(`(${ROWS}).length > 0`, 30_000);
  for (let i = 0; i < 6; i++) {
    await settled(app, `${S}?.scrollHeight ?? null`);
    if (!(await app.run(`(() => { const b = [...document.querySelectorAll('.app.r27 > .main button')].filter((x) => x.checkVisibility() && /^Show [\\d,]+ more$/.test(x.textContent.trim())); b.forEach((x) => x.click()); return b.length; })()`))) break;
  }
  await settled(app, `${S}?.scrollHeight ?? null`);
  await app.run(`(() => { const s = ${S}; s.dispatchEvent(new WheelEvent('wheel', { bubbles: true })); s.scrollTop = Math.round((s.scrollHeight - s.clientHeight) * ${frac}); })()`);
  await sleep(300);
  const READ = `(() => { const r = (${ROWS})[0]; const s = r && ${S}; if (!s) return null; const b = s.getBoundingClientRect(); const first = (${ROWS}).find((e) => e.getBoundingClientRect().top >= b.top); return { top: s.scrollTop, length: s.scrollHeight, room: s.scrollHeight - s.clientHeight, row: first ? first.closest('[data-ask-id]')?.dataset.askId ?? first.dataset.item ?? first.textContent.trim().slice(0, 40) : null, y: first ? __f.y(first.getBoundingClientRect().top) : null }; })()`;
  return { READ, S, ROWS, at: await app.run(READ) };
}
