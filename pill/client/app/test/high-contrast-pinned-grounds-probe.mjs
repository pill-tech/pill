// The pinned bars whose ground is a gradient, in Windows' High Contrast (`forced-colors: active`), which drops a gradient
// unless its box opts out: Add sheet and More at the end of a workbook's row of sheet tabs under a finger
// (deliverables.css), and the rebuilt setup guide's buttons at the foot of a step that scrolls, and the fade under the bar
// at its top on a narrow window (onboarding/flow/flow.css). Shared by high-contrast-pinned-grounds.test.mjs, which holds
// that nothing shows through the first two and that what scrolls under the third fades out, and by
// high-contrast-pinned-grounds-shots.mjs, which takes the pictures. Each bar is pictured with what scrolls under it there
// and with nothing there; the two are compared pixel by pixel.

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { showcaseFiles } from "../demo/deliverables-showcase.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";
import { apart, pngPixels } from "./docs-paper-selection-probe.mjs";
import { at } from "./high-contrast-forced-colors-shots.mjs";
import { MAIN, still as rested } from "./minimal-chrome-probe.mjs";
import { LOOKED, still } from "./onboarding-forced-colors-shots.mjs";

const J = JSON.stringify;
const here = dirname(fileURLToPath(import.meta.url));

/** The part of the page `clip` names, in pixels. */
export const picture = async (app, clip) => pngPixels(Buffer.from((await app.send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 1 } })).data, "base64"));
/** How far apart two pictures of a size are, by the pixel that differs most. */
export function worst(a, b) {
  if (a.w !== b.w || a.h !== b.h) throw new Error(`${a.w}×${a.h} beside ${b.w}×${b.h}`);
  let most = 0;
  for (let y = 0; y < a.h; y++) for (let x = 0; x < a.w; x++) most = Math.max(most, apart(a.rgb(x, y), b.rgb(x, y)));
  return most;
}
/** Takes the rule that keeps a bar's ground out of the page's sheets, wherever it is nested: how many went. `part`: the end of its selector. */
export const without = (app, part) => app.run(`(() => {
  let gone = 0;
  const walk = (of) => { for (let i = of.cssRules.length - 1; i >= 0; i--) { const r = of.cssRules[i]; if (r.selectorText?.endsWith(${J(part)}) && r.style.forcedColorAdjust === "none") { of.deleteRule(i); gone++; } else if (r.cssRules?.length) walk(r); } };
  for (const s of document.styleSheets) walk(s);
  return gone;
})()`);

// ---------------------------------------------------------------------------------------------------- sheet tabs

export const TABS_RULE = ".dlv-tabs::after";
const ROW = `document.querySelector(${J(`${MAIN} .dlv-sheet-foot .dlv-tabs`)})`;
const SHEETS = 18;

/** A workbook of so many sheets that their tabs scroll on a tablet too, kept by the hub: what opens it. */
export async function seedWorkbook(hub) {
  const dir = resolve(here, "../src/deliverables/office/wasm");
  const office = await import(pathToFileURL(join(dir, "pill_office_wasm.js")).href);
  office.initSync({ module: readFileSync(join(dir, "pill_office_wasm_bg.wasm")) });
  const { mime, revisions } = (await showcaseFiles()).find((f) => f.key === "xlsx");
  const more = Array.from({ length: SHEETS - 3 }, (_, i) => ({ op: "xlsx_add_sheet", name: `Region ${i + 1}` }));
  const bytes = Buffer.from(office.apply_operations(revisions[0].bytes, J(more)));
  const project = rows(hub, "project")[0]?.id ?? null, title = "Regions";
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title).id;
  return { project, deliverable: registerKept(hub, { project, thread, name: "Regions.xlsx", mime, bytes }) };
}

/** In the page: the row, how far it is scrolled, the two pinned buttons' box (`clip`), a spot of the foot under it (`beside`) and every tab whose face is in the box. */
const TABS = `(() => {
  const row = ${ROW}, R = (v) => Math.round(v * 10) / 10;
  if (!row) return null;
  const adds = [...row.querySelectorAll(".dlv-tab-add")].map((e) => e.getBoundingClientRect());
  if (adds.length !== 2) return null;
  const x = Math.ceil(Math.min(...adds.map((b) => b.left))), y = Math.ceil(adds[0].top), right = Math.floor(Math.max(...adds.map((b) => b.right))), foot = Math.floor(adds[0].bottom);
  const under = [...row.querySelectorAll("[role=tab]")].filter((e) => { const b = e.getBoundingClientRect(); return b.right > x + 1 && b.left < right - 1; });
  const s = getComputedStyle(row, "::after"), end = Math.floor(row.closest(".dlv-sheet-foot").getBoundingClientRect().bottom);
  return { beside: { x: x + 20, y: end - 4, width: 3, height: 3 }, tabs: row.querySelectorAll("[role=tab]").length, at: R(row.scrollLeft), most: row.scrollWidth - row.clientWidth, clip: { x, y, width: right - x, height: foot - y }, under: under.map((e) => e.textContent.trim()), on: under.some((e) => e.getAttribute("aria-selected") === "true"), position: s.position, ground: s.backgroundImage };
})()`;
const tabs = (app, what, ok = () => true) => rested(app, TABS, { ok: (v) => !!v && ok(v), scope: `${MAIN} .dlv-sheet-foot`, what, reads: 4, ms: 15_000 });

/** The workbook, open under a finger, on a sheet whose tab can be scrolled under both buttons: a function that puts it under one. */
export async function openTabs(app, book, o) {
  await at(app, { ...o, hash: "#/", ready: "true" });
  await app.run(`(document.documentElement.dir = ${J(o.rtl ? "rtl" : "ltr")}, __pill.go({ project: ${J(book.project)}, screen: { kind: "deliverable", id: ${J(book.deliverable)} } }), true)`);
  await app.until(`${ROW}?.querySelectorAll("[role=tab]").length === ${SHEETS} && !!document.querySelector(${J(`${MAIN} .dlv-grid td`)})`, 45_000);
  await tabs(app, "the row of tabs");
  const name = await app.run(`(() => {
    const row = ${ROW}, rtl = getComputedStyle(row).direction === "rtl", mid = (e) => { const b = e.getBoundingClientRect(); return (b.left + b.right) / 2; }, end = mid(row.querySelector(".dlv-tab-more"));
    const tab = [...row.querySelectorAll("[role=tab]")].find((e) => (rtl ? end - mid(e) : mid(e) - end) > 4);
    tab.click();
    return tab.textContent.trim();
  })()`);
  await app.until(`${ROW}.querySelector('[role=tab][aria-selected=true]').textContent.trim() === ${J(name)}`, 10_000);
  await tabs(app, `${name} picked`);
  return {
    name,
    /** The selected tab's middle on the middle of Add sheet or of More. */
    under: async (button) => {
      await app.run(`(() => { const row = ${ROW}, mid = (e) => { const b = e.getBoundingClientRect(); return (b.left + b.right) / 2; }; row.scrollLeft += mid(row.querySelector("[role=tab][aria-selected=true]")) - mid(row.querySelector(${J(button === "More" ? ".dlv-tab-more" : ".dlv-tab-add:not(.dlv-tab-more)")})); return true; })()`);
      return tabs(app, `${name} under ${button}`, (v) => v.on);
    },
    /** The row at its far end, where no tab is under them. */
    end: async () => {
      await app.run(`((row) => (row.scrollLeft = (getComputedStyle(row).direction === "rtl" ? -1 : 1) * row.scrollWidth, true))(${ROW})`);
      return tabs(app, "the row at its end", (v) => !v.under.length);
    },
  };
}

// ---------------------------------------------------------------------------------------------- the setup guide's buttons

export const ACTS_RULE = ".ofl-acts::before";
const codex = `document.querySelector('.ofl .onb-hr[data-harness=codex]')`;
const KEY = `[...document.querySelectorAll('.ofl button')].find((b) => b.textContent.trim() === 'Bring an API key')`;
const more = async (app) => {
  await app.until(`!!document.querySelector('.ofl .ofl-more button')`, 15_000);
  await app.run(`(document.querySelector('.ofl .ofl-more button').click(), true)`);
};
/** The guide's steps as a new member meets them, and what they may open there. */
export const STEPS = [
  { name: "name", step: "assistant" },
  { name: "connect", step: "harnesses", ready: `!!${codex}` },
  {
    name: "connect-codex", step: "harnesses", ready: `!!${codex}`,
    act: async (app) => {
      await app.run(`(${codex}.classList.contains('open') || ${codex}.querySelector('.onb-hb').click(), true)`);
      await app.until(`!!${codex}.querySelector('.onb-hx button')`, 15_000);
    },
  },
  {
    // The longest a person meets: every provider a key may be from, laid out in Pi's row.
    name: "connect-key", step: "harnesses", ready: `!!${KEY}`,
    act: async (app) => {
      await app.run(`(${KEY}.click(), true)`);
      await app.until(`document.querySelectorAll('.ofl .onb-hr[data-harness=pi] .acx-preset').length > 1`, 15_000);
    },
  },
  { name: "phone", step: "devices" },
  { name: "phone-ways", step: "devices", act: more },
  { name: "agent", step: "agent" },
];

/** In the page: the bar, what scrolls it and by how much, the part of it that is all ground (`clip`), a spot of the page next to that (`beside`), and the words of the step in that part. */
const ACTS = `(() => {
  const bar = document.querySelector('.ofl .ofl-acts'), b = bar.getBoundingClientRect(), s = getComputedStyle(bar), g = getComputedStyle(bar, '::before');
  let of = bar.parentElement;
  while (of && !(/auto|scroll/.test(getComputedStyle(of).overflowY) && of.scrollHeight > of.clientHeight + 1)) of = of.parentElement;
  const x = Math.ceil(b.left), y = Math.ceil(b.top) + 29, right = Math.floor(b.right), foot = Math.floor(Math.min(b.bottom, innerHeight));
  const words = [...document.querySelectorAll('.ofl .ofl-body *')].filter((e) => !e.children.length && e.textContent.trim() && e.checkVisibility());
  const under = words.filter((e) => { const w = e.getBoundingClientRect(); return w.bottom > y + 2 && w.top < foot - 2 && w.right > x && w.left < right; }).map((e) => e.textContent.trim().slice(0, 40));
  const hit = [...bar.querySelectorAll('.onb-btn')].map((e) => { const w = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(w.left + w.width / 2, w.top + w.height / 2)); });
  return { position: s.position, adjust: s.forcedColorAdjust, ground: g.content === 'none' ? null : g.backgroundImage, scrolls: of ? of.scrollHeight - of.clientHeight : 0, at: Math.round(of?.scrollTop ?? 0), clip: { x, y, width: right - x, height: foot - y }, beside: { x: x - 8, y: foot - 8, width: 3, height: 3 }, under, hit, buttons: [...bar.querySelectorAll('.onb-btn')].map((e) => e.textContent.trim()) };
})()`;
export const readActs = (app) => app.run(ACTS);

/** One step of the rebuilt guide, opened from its start and still: how its bar stands. */
export async function openStep(app, one, o) {
  await at(app, { ...o, hash: "#/", ready: "!!__pill.the()" });
  await app.run(LOOKED);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  await app.run(`(__pill.onboarding.reset(), __pill.onboarding.open(${J(one.step)}), true)`);
  await app.until(`document.querySelector('.ofl .ofl-main')?.dataset.step === ${J(one.step)} && !!document.querySelector('.ofl .ofl-acts .onb-btn')${one.ready ? ` && ${one.ready}` : ""}`, 20_000);
  await one.act?.(app);
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await still(app);
  return readActs(app);
}
/** Scrolled so that a line of the step's words is `down` px into the bar's own ground, under it: how the bar stands, or null where no line comes there. */
export async function underActs(app, down) {
  const there = await app.run(`(() => {
    const v = ${ACTS}, bar = document.querySelector('.ofl .ofl-acts'), mid = (e) => { const b = e.getBoundingClientRect(); return (b.top + b.bottom) / 2; };
    let of = bar.parentElement;
    while (of && !(/auto|scroll/.test(getComputedStyle(of).overflowY) && of.scrollHeight > of.clientHeight + 1)) of = of.parentElement;
    if (!of) return false;
    of.scrollTop = 0;
    const most = of.scrollHeight - of.clientHeight, to = bar.getBoundingClientRect().top + 29 + ${Number(down)};
    const by = [...document.querySelectorAll('.ofl .ofl-body *')].filter((e) => !e.children.length && e.textContent.trim() && e.checkVisibility()).map((e) => mid(e) - to).filter((d) => d >= 0 && d < most).sort((a, b) => a - b)[0];
    if (by === undefined) return false;
    of.scrollTop = by;
    return true;
  })()`);
  if (!there) return null;
  await still(app);
  return readActs(app);
}
/** The step's own words and rows and the picture over them taken out of sight, nothing moved; or shown again. */
export const hideStep = (app, on) => app.run(`(() => {
  const body = document.querySelector('.ofl .ofl-body'), picture = document.querySelectorAll('.ofl :is(.ofl-flats, .ofl-cv, .ofl-seat)');
  ${on ? "body.style.setProperty('opacity', '0', 'important')" : "body.style.removeProperty('opacity')"};
  for (const e of picture) ${on ? "e.style.setProperty('visibility', 'hidden', 'important')" : "e.style.removeProperty('visibility')"};
  return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))));
})()`);

// --------------------------------------------------------------------------------- the fade under the setup guide's top bar

export const BAR_RULE = ".ofl-bar::after";
/** The narrowest window the guide's words stand beside its picture in (flow.css): under it the page scrolls as one, below the bar. */
export const WIDE = 1000;
/** Half of a 1920×1080 screen, as Windows snaps a window to it: a narrow guide, under a mouse. */
export const HALF = { view: "half-window", width: 960, height: 1032, finger: false };

/**
 * The guide scrolled so that a line of the step's words is half under the bar at its top, or where the page is too short for
 * that the coloured half of the capsule over them (the other half is near white, so a cut through it hardly shows on a light
 * page): what it is, the fade there, and the first 2px under the bar (`clip`), where next to nothing may be left of it. Null
 * where nothing comes there.
 */
export async function underBar(app) {
  const what = await app.run(`(() => {
    const of = document.querySelector('.ofl .ofl-main'), foot = document.querySelector('.ofl .ofl-bar').getBoundingClientRect().bottom;
    of.scrollTop = 0;
    const most = of.scrollHeight - of.clientHeight, mid = (e) => { const b = e.getBoundingClientRect(); return (b.top + b.bottom) / 2 - foot; };
    const words = [...document.querySelectorAll('.ofl .ofl-body *')].filter((e) => !e.children.length && e.textContent.trim() && e.checkVisibility());
    const one = [...words, ...document.querySelectorAll('.ofl .ofl-flat>i')].find((e) => mid(e) > 0 && mid(e) <= most);
    if (!one) return null;
    of.scrollTop = mid(one);
    return one.textContent.trim().slice(0, 40) || 'the capsule';
  })()`);
  if (what === null) return null;
  await still(app);
  return app.run(`(() => {
    const bar = document.querySelector('.ofl .ofl-bar'), b = bar.getBoundingClientRect(), s = getComputedStyle(bar, '::after');
    return { what: ${J(what)}, at: Math.round(document.querySelector('.ofl .ofl-main').scrollTop), adjust: getComputedStyle(bar).forcedColorAdjust, ground: s.backgroundImage, tall: s.height, shown: s.opacity, clip: { x: 0, y: Math.round(b.bottom), width: innerWidth, height: 2 } };
  })()`);
}
