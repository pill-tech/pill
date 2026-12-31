// Pictures of a web page's zoom for design polish and sign-off (#59658), on the real app against a real hub:
// a page of five screenshots across, pinned in an ask.
//
//   a-ask-panel            in the ask's column, at 100%
//   b-ask-expanded         Expanded (a phone: Full screen), at 100%
//   c-ask-expanded-zoomed  the same file, never loaded again, at 195%, panned and scrolled into the grid
//   d-ask-panel-back       back in the column, still at 195%
//
// on a desktop (1440 by 900), a tablet (834 by 1194, a finger) and a phone (390 by 844, a finger), in Dark and Light; and
//
//   e-thread-beside         beside its thread, at 100%        (desktop)
//   f-thread-beside-zoomed  the same, at 195%                 (desktop)
//   g-files-expanded-zoomed Expanded from Files, at 195%      (desktop)
//   h-ask-source            Source, the page's tools dimmed   (desktop)
//   i-ask-stage-out         Mobile on its stage, at 50%       (desktop)
//   j-ask-stage-in          Mobile on its stage, at 195%      (desktop)
//   k-ask-expanded          Expanded, at 100%                 (tablet on its side, 1024 by 768)
//   l-ask-expanded          Full screen, at 100%              (phone on its side, 844 by 390)
//
// Each picture's facts go to manifest.json. Not a test: what is wrong is still shot, and named.
//
//   CHROME=… node test/deliverables-html-zoom-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { seedHtml } from "./deliverables-html-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "deliverables-html-zoom-shots");
mkdirSync(out, { recursive: true });

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  { name: "tablet-landscape", width: 1024, height: 768, touch: true, mobile: false, wide: "k" },
  { name: "phone-landscape", width: 844, height: 390, touch: true, mobile: true, wide: "l" },
];
const S = "section.dlv:not([data-placement=inline])";
const VIEW = `${S} .dla-html-live>.viz>.vpw`;
const CAPSULE = `[...document.querySelectorAll(${J(`${S} .dla-zoomer`)})].find((e) => e.getClientRects().length)`;
const COARSE = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

const manifest = [];
let missed = 0;
// A finger's Chrome is another Chrome: what `pointer: coarse` says is settled as it starts.
for (const touch of [false, true]) {
  const app = await openApp({ width: 1440, height: 900, listen: true, ...(touch ? { chrome: COARSE } : { hover: true }) });
  try {
    // Loads counted from before the page's first line: a frame's own first one may come after it is drawn.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `window.__all = new WeakMap(); document.addEventListener("load", (e) => { if (e.target instanceof HTMLIFrameElement) window.__all.set(e.target, (window.__all.get(e.target) ?? 0) + 1); }, true);` });
    const w = seedHtml(app.hub);
    const wait = (expr, ms = 20_000) => app.until(expr, ms).then(() => true, () => false);
    const press = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; e.click(); return true; })()`);
    const facts = () =>
      app.run(`(() => {
        const s = document.querySelector(${J(S)}), v = document.querySelector(${J(VIEW)}), f = v?.querySelector("iframe"), row = s?.querySelector(".dla-page-tools"), strip = row?.closest(".dlv-tool-row, .dlv-bottom, .dlv-bar-slot"), title = s?.querySelector(".dlv-title"), c = ${CAPSULE};
        const mids = [...(row?.children ?? [])].map((e) => e.getBoundingClientRect()).filter((b) => b.width > 0).map((b) => b.top + b.height / 2);
        return { placement: s?.dataset.placement ?? null, zoom: c?.querySelector(".dla-zoomer-n bdi")?.textContent ?? null, over: !!c?.classList.contains("dla-zoom-foot"), sameFrame: !!f && f === window.__frame, loads: f ? (window.__all.get(f) ?? 0) - (window.__was ?? 0) : null,
          tools: row ? Math.round(row.getBoundingClientRect().height) : null, toolLines: mids.length && Math.max(...mids) - Math.min(...mids) > 8 ? 2 : 1,
          past: strip ? Math.max(strip.scrollWidth - strip.clientWidth, row.scrollWidth - row.clientWidth) : null, width: s ? Math.round(s.getBoundingClientRect().width) : null, title: title ? { w: title.clientWidth, needs: title.scrollWidth } : null,
          pan: v ? Math.round(v.scrollLeft) : null, middle: v?.scrollWidth ? Math.round(((v.scrollLeft + v.clientWidth / 2) / v.scrollWidth) * 1000) / 10 : null, coarse: matchMedia("(pointer: coarse)").matches, overflowX: document.scrollingElement.scrollWidth > innerWidth + 1 };
      })()`);
    for (const d of DEVICES.filter((x) => x.touch === touch)) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      for (const mode of ["dark", "light"]) {
        const shot = async (name, wrong) => {
          await sleep(500);
          const at = await facts();
          const said = app.said.splice(0).filter((x) => x.level === "error").map((x) => x.text.slice(0, 300));
          const file = `${name}-${d.name}-${mode}.png`;
          const { data } = await app.send("Page.captureScreenshot", { format: "png" });
          writeFileSync(join(out, file), Buffer.from(data, "base64"));
          if (!wrong && at.toolLines !== 1) wrong = "the tools wrap";
          if (!wrong && at.past > 0) wrong = `the tools run ${at.past}px past their line`;
          if (wrong || said.length) missed++;
          manifest.push({ file, wrong: wrong ?? null, facts: at, said });
          console.log(`SHOT ${file}${wrong ? ` WRONG: ${wrong}` : ""} ${J(at)}${said.length ? ` said=${J(said)}` : ""}`);
        };
        const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
        const fresh = async () => {
          await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
          await app.send("Page.reload", { ignoreCache: false });
          await sleep(500);
          await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .scr, .app')", 30_000);
        };
        /** The page drawn and its frame's loads settled, counted from here. */
        const settled = async () => {
          const drawn = await wait(`!!document.querySelector(${J(`${VIEW} iframe`)}) && !!${CAPSULE}`, 30_000);
          await app.run(`(() => { const v = document.querySelector(${J(VIEW)}); if (!v) return false; v.scrollIntoView({ block: "center" }); window.__frame = v.querySelector("iframe"); return true; })()`);
          await wait(`(window.__all.get(window.__frame) ?? 0) > 0`);
          // The view's host page, then the page written in its place: both come before anything is counted.
          await sleep(2500);
          await app.run(`(window.__was = window.__all.get(window.__frame) ?? 0, true)`);
          return drawn;
        };
        const step = async (label, times) => {
          for (let i = 0; i < times; i++) await app.run(`(${CAPSULE}.querySelector('[aria-label=${J(label)}]').click(), true)`);
          await sleep(200);
        };
        const expand = async () => {
          await press(`${S} .dlv-expand`);
          return wait(`document.querySelector(${J(S)})?.dataset.placement === ${J(d.mobile ? "mobile" : "fullpage")}`, 8_000);
        };
        const zoomedTo = async (z) => {
          const at = await facts();
          return at.zoom === z && at.sameFrame && at.loads === 0 ? null : `zoom ${at.zoom}, same frame ${at.sameFrame}, loads ${at.loads}`;
        };
        await fresh();
        await go({ kind: "needs", ask: w.ask });
        const drawn = await settled();
        if (d.wide) {
          const big = await expand();
          await shot(`${d.wide}-ask-expanded`, drawn && big ? null : "it did not open big");
          continue;
        }
        await shot("a-ask-panel", drawn ? null : "the file never drew");
        const big = await expand();
        await shot("b-ask-expanded", big ? null : "it did not open big");
        await step("Zoom in", 3);
        await app.run(`(() => { const v = document.querySelector(${J(VIEW)}); v.scrollLeft = v.clientWidth * 0.3; return true; })()`);
        const mid = await app.run(`(() => { const r = document.querySelector(${J(VIEW)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: mid.x, y: mid.y, button: "none" });
        await sleep(300);
        for (let i = 0; i < 4; i++) {
          await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: mid.x, y: mid.y, deltaX: 0, deltaY: 50, button: "none" });
          await sleep(120);
        }
        const middle = (await facts()).middle;
        await shot("c-ask-expanded-zoomed", await zoomedTo("195%"));
        await press(`${S} .dlv-bar .dlv-close`);
        await wait(`document.querySelector(${J(S)})?.dataset.placement === "panel"`, 8_000);
        await sleep(300);
        const back = (await facts()).middle;
        await shot("d-ask-panel-back", (await zoomedTo("195%")) ?? (Math.abs(back - middle) <= 0.3 ? null : `the middle moved, ${middle}% to ${back}%`));
        if (touch) continue;

        const part = (word) => `[...document.querySelectorAll(${J(`${S} .dla-page-tools button`)})].find((e) => (e.textContent.trim() || e.getAttribute("aria-label")) === ${J(word)})`;
        await fresh();
        await go({ kind: "thread", id: w.thread });
        const card = `.dlc[data-deliverable=${J(w.deliverable)}]`;
        await wait(`!!document.querySelector(${J(card)})`, 30_000);
        await sleep(800);
        await app.run(`(() => { const c = document.querySelector(${J(card)}); if (!c) return false; c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c).click(); return true; })()`);
        await shot("e-thread-beside", (await settled()) ? null : "the file never drew");
        await step("Zoom in", 3);
        await shot("f-thread-beside-zoomed", await zoomedTo("195%"));

        await fresh();
        await go({ kind: "files", node: w.node, path: w.filePath }, null);
        await settled();
        const whole = await expand();
        await step("Zoom in", 3);
        await shot("g-files-expanded-zoomed", whole ? await zoomedTo("195%") : "it did not open big");

        await fresh();
        await go({ kind: "needs", ask: w.ask });
        await settled();
        await expand();
        await app.run(`(${part("Source")}.click(), true)`);
        await wait(`!document.querySelector(${J(VIEW)})`, 5_000);
        await sleep(800);
        await shot("h-ask-source", (await app.run(`[...${CAPSULE}.querySelectorAll("button")].every((e) => e.disabled)`)) ? null : "its zoom is not dimmed");
        await app.run(`(${part("Preview")}.click(), true)`);
        await wait(`!!document.querySelector(${J(`${VIEW} iframe`)})`);
        await app.run(`(${part("Mobile")}.click(), true)`);
        const staged = await wait(`!!document.querySelector(${J(`${VIEW}[data-staged]`)})`, 5_000);
        await settled();
        await step("Zoom out", 4);
        await shot("i-ask-stage-out", staged ? await zoomedTo("50%") : "no stage");
        await app.run(`(${CAPSULE}.querySelector(".dla-zoomer-n").click(), true)`);
        await step("Zoom in", 3);
        await shot("j-ask-stage-in", staged ? await zoomedTo("195%") : "no stage");
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
console.log(`${manifest.length} pictures in ${out}; ${missed} with something wrong`);
process.exit(missed ? 3 : 0);
