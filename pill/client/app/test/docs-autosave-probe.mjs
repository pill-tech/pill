// Typing in Docs as it saves itself, on the real app over a real hub (test/browser.mjs), for docs-autosave-browser.test.mjs
// and, run by hand, for timing one build against another (itm_01MAGTK697JYXCJS12QYDSYDGP, waves/active #69030, #69246):
//
//   CHROME=… node test/docs-autosave-probe.mjs <a built app>     one line a save: how long the page stood still, and for
//                                                                how long any list item was without its marker

import { basename, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows } from "./deliverables-seed.mjs";
import { CLOSING, DOCX, docWith, paraXml, tableXml } from "./docs-rtl-fixture.mjs";

const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const MAIN = "section.dlv:not([data-placement=inline])";
export const MOUSE = { name: "mouse", width: 1440, height: 900, touch: false, mobile: false };
export const FINGER = { name: "finger", width: 834, height: 1194, touch: true, mobile: false };

export const list = (n) => Array.from({ length: n }, (_, i) => paraXml({ text: `Item ${i + 1} of the list`, list: i % 2 ? 12 : 11 })).join("") + paraXml({ text: CLOSING });
export const COSTS = paraXml({ text: "Costs" }) + tableXml([["Region", "Owner", "Note"], ["Gulf", "Noor", "Open"], ["Levant", "Sami", "Shut"]]) + paraXml({ text: CLOSING });

/** The app (`dist`: a build of its own) and what a person does in it. */
export async function openDocs({ dist = "", signal = null } = {}) {
  const app = await openApp({ width: 1440, height: 900, signal, ...(dist ? { dist } : {}) });
  try {
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const title = `Typing ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title).id;
    /** A file of `body`, or one made already. */
    const make = async (name, body) => registerKept(app.hub, { project, thread, name: `${name}.docx`, mime: DOCX, bytes: typeof body === "string" ? await docWith(body) : Buffer.from(body) });
    /** The file the hub keeps now. */
    const kept = (id) => Buffer.from(hubRead(app.hub, "attachment.file", { attachment: hubRead(app.hub, "deliverables.get", { deliverable: id }).head.content_ref.attachment }).bytes_b64, "base64");
    const go = (screen) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
    const device = async (d) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    };
    /** A file opened to be edited, `ready` in it. */
    const open = async (id, ready) => {
      await go({ kind: "thread", id: thread });
      await sleep(300);
      await go({ kind: "deliverable", id });
      await app.until(`!!document.querySelector(${J(`${MAIN} ${ready}`)})`, 60_000);
      await sleep(600);
    };
    /** One press as a person makes it, held a moment: what a box does as it closes happens under it. */
    const press = async (d, sel) => {
      const at = await app.run(`(() => { const r = document.querySelector(${J(`${MAIN} ${sel}`)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      if (d.touch) await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
      else await app.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount: 1 });
      await sleep(70);
      if (d.touch) await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      else await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", buttons: 0, clickCount: 1 });
    };
    const type = (text) => app.send("Input.insertText", { text });
    const escape = async () => {
      for (const t of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type: t, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    };
    /** Whether the box in `sel` has the keys, within `ms`. */
    const typing = (sel, ms = 4_000) => app.until(`!!document.activeElement?.matches(${J(`${MAIN} ${sel} :is(input, textarea)`)})`, ms).then(() => true, () => false);
    const words = (sel) => app.run(`(() => { const e = document.querySelector(${J(`${MAIN} ${sel}`)}); return (e?.querySelector("input, textarea")?.value ?? e?.textContent ?? null); })()`);
    return { app, make, kept, open, device, press, type, escape, typing, words };
  } catch (e) {
    await app.close();
    throw e;
  }
}

/**
 * Watches the page frame by frame from now: `stop()` gives the frames' gaps over 50 ms (`[when, how long]`), how long
 * fewer list items than at first had their marker (in a build that draws none, were set as one), the fewest there were,
 * and how many paragraphs were made anew.
 */
export const watch = async (app) => {
  await app.run(`(() => {
    const root = document.querySelector(${J(`${MAIN} .dlv-office-doc`)}), had = root.querySelector("[data-marker]") ? "[data-marker]" : ".dlv-para.is-list", marks = () => root.querySelectorAll(had).length;
    const paras = [...root.querySelectorAll(".dlv-para")], item = root.querySelectorAll(had)[7]?.closest(".dlv-para");
    const at = () => Math.round((item?.isConnected ? item : root.querySelector('[data-block="' + item?.dataset.block + '"]'))?.querySelector("[data-text]")?.getBoundingClientRect().left ?? -1);
    const w = (window.__watch = { on: true, start: performance.now(), last: performance.now(), gaps: [], full: marks(), least: marks(), away: 0, left: at(), moved: 0, paras });
    const step = (now) => {
      if (!w.on) return;
      const gap = now - w.last, n = marks();
      if (gap > 50) w.gaps.push([Math.round(w.last - w.start), Math.round(gap)]);
      if (w.short) w.away += gap;
      w.short = n < w.full;
      w.least = Math.min(w.least, n);
      w.moved = Math.max(w.moved, Math.abs(at() - w.left));
      w.last = now;
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
    return true;
  })()`);
  return () =>
    app.run(`(() => { const w = window.__watch; w.on = false; return { frozen: w.gaps.reduce((n, g) => n + g[1], 0), longest: Math.max(0, ...w.gaps.map((g) => g[1])), away: Math.round(w.away), full: w.full, least: w.least, moved: w.moved, remade: w.paras.filter((p) => !p.isConnected).length, gaps: w.gaps }; })()`);
};

/** Until the page has stood no frame up for a second and a half since what was typed was staged, `most` ms at most. */
export const quiet = async (app, most) => {
  await sleep(1_800);
  await app.until(`(() => { const w = window.__watch, g = w.gaps.at(-1); return performance.now() - w.last < 200 && performance.now() - w.start - (g ? g[0] + g[1] : 0) > 1500; })()`, most).catch(() => {});
};

async function time(dist) {
  const d = await openDocs({ dist: resolve(dist) });
  try {
    await d.device(MOUSE);
    for (const [n, most] of [[100, 5_000], [600, 12_000]]) {
      const id = await d.make(`List ${n}`, list(n));
      await d.open(id, `[data-block="${n - 1}"].is-list`);
      await sleep(1_500);
      await d.press(MOUSE, '[data-block="3"] [data-text]');
      if (!(await d.typing('[data-block="3"]', 15_000))) throw new Error("the item did not open");
      await sleep(1_000);
      for (let k = 0; k < 4; k++) {
        const stop = await watch(d.app);
        await d.type(" more");
        await quiet(d.app, most);
        console.log(`PERF ${basename(dist)} list${n} ${k} ${J(await stop())}`);
      }
      await d.escape();
    }
  } finally {
    await d.app.close();
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await time(process.argv[2] ?? resolve(dirname(fileURLToPath(import.meta.url)), "../dist"));
  process.exit(0);
}
