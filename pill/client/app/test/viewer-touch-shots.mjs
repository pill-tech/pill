// The file viewer's two faults of itm_01MB04DX8ZT7267ERAEFA6QGJF in the running app, High Contrast off: the chosen tab of
// a Word file's Tracked changes under a finger (its ends round, not an egg's), and the bar of an older revision, where a
// long name, `Review proposal`, `Edit Rev 2`, `Read-only` and Compare meet. Its scenes and its reads are
// viewer-touch-browser.test.mjs's too. Not a test of the suite.
//
//   CHROME=… node test/viewer-touch-shots.mjs <folder> [<an older build's dist>]     the pictures, `-before` with the older build
//   CHROME=… node test/viewer-touch-shots.mjs --read [<a dist>]                      what the bar holds, width by width

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { registerKept, seedDeliverables } from "./deliverables-seed.mjs";
import { REFUSE_SAVES } from "./deliverables-short-wide-probe.mjs";
import { DOCX, legalRedline } from "./docs-redline-fixture.mjs";
import { MODES, VIEWS, at, wait } from "./high-contrast-forced-colors-shots.mjs";

const J = JSON.stringify;
export { MODES, VIEWS };
export const MAIN = "section.dlv:not([data-placement=inline])";
export const LONG_NAME = "Regional launch budget and headcount plan, fourth quarter 2026.xlsx";
const seen = (selector) => `[...document.querySelectorAll(${J(selector)})].find((e) => e.getClientRects().length)`;
const HOME = { hash: "", ready: `!!document.querySelector('.col, .main') && __pill.the().status.caughtUp` };

/** The app with the long-named workbook (Rev 1, Rev 2, a proposal) and a contract in redline, in one thread. */
export async function openViewer({ width, height, finger, dist = "", signal = null }) {
  const app = await openApp({ width, height, hover: !finger, dist, signal });
  try {
    const w = seedDeliverables(app.hub, { name: LONG_NAME, plain: true });
    const plain = seedDeliverables(app.hub, { name: `Second ${LONG_NAME}`, plain: true, proposal: false, in: w.thread, askTitle: "Sign off the second plan" });
    app.viewer = { ...w, plain: plain.deliverable, redline: registerKept(app.hub, { project: w.project, thread: w.thread, name: "Services Agreement.docx", mime: DOCX, bytes: Buffer.from(legalRedline()) }) };
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

const click = async (app, expr) => {
  await app.until(`!!(${expr})`, 20_000);
  await app.run(`(${expr}).click(), true`);
  await wait(350);
};
const go = (app, screen) => app.run(`(__pill.go(${J({ project: app.viewer.project, screen })}), true)`);
const drawn = (app) => app.until(`!!document.querySelector(${J(`${MAIN} .dlv-grid td`)})`, 45_000);

/** The page loaded at `v`, in `mode`, forced colors or none. */
export const load = (app, v, mode, forced = false) => at(app, { ...v, mode, forced, ...HOME });
/** The workbook open whole, among its project's files, so the bar has `‹` and `›`; `which`: the one with a proposal, or `plain`. */
export async function openBook(app, which = "deliverable") {
  await go(app, { kind: "deliverable", id: app.viewer[which] });
  await drawn(app);
  await wait(700);
}
/** A revision of it, by Version history's row. */
export async function pick(app, seq) {
  await click(app, seen(`${MAIN} .dlv-bar .dlv-rev-btn`));
  await click(app, `[...document.querySelectorAll('[role=menu][aria-label="Version history"] .dlv-rev-row')].find((x) => (x.querySelector('.dlv-rev-seq')?.textContent ?? '').trim() === 'Rev ${seq}')`);
  await app.until(`new RegExp('Rev ${seq}|rev ${seq}').test(document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev`)})?.textContent ?? '')`, 15_000);
  await drawn(app);
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await wait(700);
}
/** The workbook open, a cell of it edited, and the save refused: Save failed in the bar, and its line with Retry under it. */
export async function openFailed(app) {
  await app.run(REFUSE_SAVES);
  await openBook(app);
  const cell = `document.querySelector(${J(`${MAIN} .dlv-grid td[data-cell="1:1"]`)})`, input = `document.querySelector(${J(`${MAIN} .dlv-formula input[aria-label="Cell contents"]`)})`;
  for (let i = 0; i < 6 && !(await app.run(`!!${input} && !${input}.disabled`)); i++) {
    const at = await app.run(`((b) => ({ x: b.left + b.width / 2, y: b.top + b.height / 2, button: "left", buttons: 1, clickCount: 1 }))(${cell}.getBoundingClientRect())`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at });
    await wait(500);
  }
  await app.run(`(${input}.focus(), ${input}.select(), true)`);
  await app.send("Input.insertText", { text: "4300" });
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, ...(type === "keyDown" ? { text: "\r" } : {}) });
  await app.until(`!!document.querySelector(${J(`${MAIN} > .dlv-bar .dlv-save.is-error`)}) && !!document.querySelector(${J(`${MAIN} .dlv-save-notice`)})`, 45_000);
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await wait(500);
}
const MENU = `document.querySelector('[role=menu][aria-label="Version history"]')`;
/** Version history open, over whatever the bar shows. */
export async function openHistory(app) {
  await click(app, seen(`${MAIN} .dlv-bar .dlv-rev-btn`));
  await app.until(`!!${MENU}`, 5_000);
  await wait(300);
}
/** What Version history offers, row by row; closed again after. */
export async function history(app) {
  await openHistory(app);
  const rows = await app.run(`[...${MENU}.querySelectorAll(".dlv-rev-row")].map((e) => e.textContent.replace(/\\s+/g, " ").trim())`);
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.until(`!${MENU}`, 5_000);
  await wait(200);
  return rows;
}
/** The contract, with Tracked changes open. */
export async function openRedline(app) {
  await go(app, { kind: "deliverable", id: app.viewer.redline });
  await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-office-doc .dlv-para`)})`, 45_000);
  await wait(700);
  if (!(await app.run(`!!(${seen(`${MAIN} .dlv-redline`)})`))) await click(app, seen(`${MAIN} .dlv-rl-open`));
  await app.until(`!!(${seen(`${MAIN} .dlv-redline .seg.dlv-seg`)})`, 20_000);
  await wait(900);
}

/**
 * In the page: the bar as it is drawn. Each thing in it, in order, by what is seen of it (a finger's button by its face,
 * without its clear edge; words by their own line), `over`: those that run over one another or out of the bar, `least`:
 * the least room between two, `name`: the width the file's name is given, `has`: what a person sees there and can press
 * (`‹` and `›` by what is at their middle), and `called`: the revision's button as it is read out.
 */
export const BAR = `(() => {
  const s = document.querySelector(${J(MAIN)}), bar = s.querySelector(":scope > .dlv-bar"), px = parseFloat, B = bar.getBoundingClientRect();
  const hid = (e) => { const c = getComputedStyle(e); return !e.getClientRects().length || c.visibility === "hidden" || c.clipPath === "inset(50%)"; };
  const all = [...bar.querySelectorAll(":scope > .dlv-bar-slot > *")].flatMap((e) => (e.matches(".dlv-lead, .dlv-sibs, .dlv-tools") ? [...e.querySelectorAll("button, .dlv-sibs-n")] : [e])).filter((e) => !hid(e) && e.getBoundingClientRect().width > 1 && (e.textContent.trim() || e.querySelector("svg")));
  const items = all.map((e) => {
    const face = e.querySelector(".dlv-pill-plate, .dlv-sig-face") ?? e, b = face.getBoundingClientRect(), c = getComputedStyle(face);
    return { is: [...e.classList].find((n) => /^dlv-(?!btn|icon)/.test(n)) ?? e.className, words: (e.getAttribute("aria-label") ?? e.textContent).trim().slice(0, 40), left: b.left + px(c.borderLeftWidth), right: b.right - px(c.borderRightWidth), top: b.top, bottom: b.bottom };
  });
  const over = [];
  let least = 1e9;
  for (const [i, a] of items.entries()) {
    if (a.left < B.left - 0.5 || a.right > B.right + 0.5) over.push(a.is + " out of the bar");
    for (const b of items.slice(i + 1)) {
      if (Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) < 2) continue;
      const gap = Math.max(b.left - a.right, a.left - b.right);
      least = Math.min(least, gap);
      if (gap < -0.5) over.push(a.is + " over " + b.is + " by " + Math.round(-gap));
    }
  }
  const t = items.find((i) => i.is === "dlv-title");
  const drawn = (sel) => { const e = bar.querySelector(sel); return !!e && !hid(e) && !(e.parentElement.closest(".dlv-btn, button") && hid(e.parentElement)) && e.getBoundingClientRect().width > 1; };
  const hit = (sel) => { const e = bar.querySelector(sel); if (!e || hid(e)) return false; const b = e.getBoundingClientRect(), at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return !!at && (e === at || e.contains(at)); };
  const has = { close: hit(".dlv-close"), previous: hit('[data-step="-1"]'), next: hit('[data-step="1"]'), count: drawn(".dlv-sibs-n"), title: drawn(".dlv-title"), revision: drawn(".dlv-rev-btn"), review: drawn(".dlv-proposal-pill"), edit: drawn(".dlv-head-btn"), editWords: drawn(".dlv-head-word"), compare: drawn(".dlv-compare-btn"), compareWord: drawn(".dlv-compare-word"), notes: drawn(".dlv-notes-btn"), more: drawn("[data-does=more]"), word: drawn(".dlv-save") };
  return { has, called: bar.querySelector(".dlv-rev-btn")?.getAttribute("aria-label") ?? "", surface: Math.round(s.getBoundingClientRect().width), placement: s.dataset.placement, steps: !!bar.dataset.steps, over, least: Math.round(least * 10) / 10, name: t ? Math.round(t.right - t.left) : 0, items: items.map((i) => i.is.replace("dlv-", "") + " " + Math.round(i.left - B.left) + "-" + Math.round(i.right - B.left)), said: (bar.querySelector(".dlv-save")?.textContent ?? "").trim() };
})()`;
/** The surface held at a width of its own, whatever the window's is (a Side Panel dragged, a window split), or let go. */
export const hold = async (app, width) => {
  await app.run(`(() => { const s = document.querySelector(${J(MAIN)}); s.style.width = ${J(width ? `${width}px` : "")}; return true; })()`);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 120))))`);
};

/** In the page: each chosen tab of Tracked changes: its face's height, and each corner of the face, across and down. */
export const THUMBS = `[...document.querySelectorAll(${J(`${MAIN} .dlv-redline .seg.dlv-seg > [role=radio][aria-checked=true]`)})].filter((e) => e.getClientRects().length).map((e) => {
  const s = getComputedStyle(e), px = parseFloat, b = e.getBoundingClientRect();
  // Corners too large for the box are all scaled down as one, as Chrome draws them.
  const said = [["Top", "Left"], ["Top", "Right"], ["Bottom", "Right"], ["Bottom", "Left"]].map(([y, x]) => { const [across, down = across] = s["border" + y + x + "Radius"].split(" ").map(px); return [across, down, x, y]; });
  const fit = Math.min(1, b.width / (said[0][0] + said[1][0]), b.width / (said[2][0] + said[3][0]), b.height / (said[0][1] + said[3][1]), b.height / (said[1][1] + said[2][1]));
  return { words: e.textContent.trim(), target: b.height, tall: b.height - px(s.borderTopWidth) - px(s.borderBottomWidth), corners: said.map(([across, down, x, y]) => [across * fit - px(s["border" + x + "Width"]), down * fit - px(s["border" + y + "Width"])]) };
})`;

/** Every width a rule of the bar starts or ends at, and between them a step no rule falls through; from the widest. */
export const widths = (max, least = 600) => {
  const all = new Set([max, ...[600, 619, 620, 639, 640, 659, 660, 699, 700, 719, 720, 739, 740, 799, 800, 879, 880, 899, 900, 919, 920, 1099, 1100, 1129, 1130].filter((w) => w <= max)]);
  for (let w = max; w >= least; w -= w > 1100 ? 40 : 9) all.add(w);
  return [...all].sort((x, y) => y - x);
};

/** In the page: the bar's words at their longest: two figures in the revision, the way back and the count. */
const LONGEST = `(() => { const bar = document.querySelector(${J(`${MAIN} > .dlv-bar`)}), old = !!bar.querySelector(".dlv-head-btn"); for (const [sel, words] of [[".dlv-rev-word", old ? "Rev 11 of 14" : "Rev 14"], [".dlv-head-word", "Edit Rev 14"], [".dlv-sibs-n", "10 of 12"]]) { const e = bar.querySelector(sel); if (e) e.textContent = words; } return true; })()`;
/** In the page: the bar's state word as the surface writes it, for a state no press here leads to. */
const SAID = { failed: ["is-error", "Save failed"], uploading: ["is-uploading", "Uploading 100%"] };
const say = (word) => `(() => { const e = document.querySelector(${J(`${MAIN} > .dlv-bar .dlv-save`)}); e.className = "dlv-save ${SAID[word][0]}"; e.textContent = ${J(SAID[word][1])}; return true; })()`;
/**
 * Every state of the bar this is about, on the page as it is loaded: whether proposals wait (`proposal`), an older revision
 * is in view (`older`), and the word in the bar (`word`). `real`: said by the app itself, not put into the page.
 */
const state = (name, { older = false, proposal = false, longest = false, word = "", real = false }) => ({
  name, older, proposal, word, real,
  open: async (app) => {
    if (real) await openFailed(app);
    else await openBook(app, proposal ? "deliverable" : "plain");
    if (older) await pick(app, 1);
    if (longest) await app.run(LONGEST);
    if (word && !real) await app.run(say(word));
  },
});
export const STATES = [
  state("older", { older: true, proposal: true }),
  state("older-longest", { older: true, proposal: true, longest: true }),
  state("older-failed", { older: true, proposal: true, longest: true, word: "failed" }),
  state("older-uploading", { older: true, proposal: true, longest: true, word: "uploading" }),
  state("older-plain", { older: true }),
  state("older-plain-longest", { older: true, longest: true }),
  state("older-plain-failed", { older: true, longest: true, word: "failed" }),
  state("older-plain-uploading", { older: true, longest: true, word: "uploading" }),
  state("head", { proposal: true }),
  state("head-failed", { proposal: true, longest: true, word: "failed", real: true }),
  state("head-uploading", { proposal: true, longest: true, word: "uploading" }),
  state("head-plain-failed", { longest: true, word: "failed" }),
  state("head-plain-uploading", { longest: true, word: "uploading" }),
];
const scene = (name) => STATES.find((s) => s.name === name).open;

async function read(dist) {
  for (const v of [VIEWS[1], { ...VIEWS[1], view: "tablet-side", width: 1194, height: 834 }, VIEWS[0], VIEWS[2]]) {
    const app = await openViewer({ ...v, dist });
    try {
      for (const st of STATES) {
        await load(app, v, "ink");
        await st.open(app);
        console.log(`${v.view} ${st.name} as it stands: ${J(await app.run(BAR))}`);
        if (v.view === "phone") continue;
        const max = await app.run(`Math.floor(document.querySelector(${J(MAIN)}).getBoundingClientRect().width)`);
        for (const w of widths(max, 420)) {
          await hold(app, w);
          const b = await app.run(BAR);
          console.log(`${v.view} ${st.name} ${b.surface}: least ${b.least} name ${b.name}${b.over.length ? ` OVER ${b.over.join("; ")}` : ""} | ${b.items.join(", ")}`);
        }
        await hold(app, 0);
      }
      await load(app, v, "ink");
      await openRedline(app);
      console.log(`${v.view} tabs: ${J(await app.run(THUMBS))}`);
    } finally {
      await app.close();
    }
  }
}

/** Between a phone and an iPad upright: an iPad mini upright, and an iPad's window made smaller. */
const NARROW = [744, 680, 620].map((width) => ({ view: `touch${width}`, width, height: 1133, finger: true }));
const SCENES = [
  ["tabs", openRedline, THUMBS],
  ["older", scene("older"), BAR],
  ["older-plain", scene("older-plain"), BAR],
  ["head", scene("head"), BAR],
  ["failed", openFailed, BAR],
  ["history", async (app) => (await scene("older")(app), await openHistory(app)), BAR],
];
async function shoot(out, older) {
  mkdirSync(out, { recursive: true });
  const taken = [];
  for (const [mark, dist] of [["", ""], ...(older ? [["-before", resolve(older)]] : [])])
    for (const v of [...VIEWS, { view: "narrow", width: 834, height: 900, finger: false }, ...NARROW]) {
      const app = await openViewer({ ...v, dist });
      try {
        for (const mode of MODES)
          for (const forced of [false, true])
            for (const [name0, open, what] of SCENES) {
              if (NARROW.includes(v) ? name0 === "tabs" : !["tabs", "older", "older-plain"].includes(name0)) continue;
              if (forced && (mode === "paper" || !["tabs", "older"].includes(name0))) continue;
              const name = `${name0}-${v.view}-${forced ? "hc-" : ""}${mode === "ink" ? "dark" : "light"}${mark}`;
              // A refused save leaves its edit behind it: an app of its own, so no other picture is of that.
              const on = open === openFailed ? await openViewer({ ...v, dist }) : app;
              try {
                await load(on, v, mode, forced);
                await open(on);
                await on.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: v.width / 2, y: v.height - 120, button: "none", buttons: 0 });
                await on.until(`!document.querySelector(".u-toasts .u-toast-item")`, 12_000).catch(() => {});
                await wait(500);
                writeFileSync(join(out, `${name}.png`), Buffer.from((await on.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
                taken.push({ name, read: await on.run(what) });
                console.log(`shot ${name}`);
              } catch (e) {
                console.log(`MISSED ${name}: ${e.message}`);
                process.exitCode = 1;
              } finally {
                if (on !== app) await on.close();
              }
            }
      } finally {
        await app.close();
      }
    }
  writeFileSync(join(out, "manifest.json"), J(taken, null, 1));
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [first, dist] = process.argv.slice(2);
  if (!first) throw new Error("say a folder, or --read");
  await (first === "--read" ? read(dist ? resolve(dist) : "") : shoot(resolve(first), dist));
}
