// The hover of the app's filled controls, pictured in the running app and measured on every page: for the UI quality gate's
// look by eye, and a before and after (`--dist` names another build). Each control is under a real pointer: a mouse at
// 1440x900, an iPad's trackpad at 834x1194; the phone's finger hovers nothing, so its pictures are the row at rest.
// `audit.json`: what `hovered` found on every page (button-hover-browser.mjs). Not a test of the suite.
//
//   CHROME=… node test/button-hover-shots.mjs <folder> [--dist <built app>] [--frames desktop,tablet,phone] [--audit-only | --shots-only]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { WAKE_ROOM, openApp } from "./browser.mjs";
import { FRAMES, POINTER, hovered, open, pages, wait } from "./button-hover-browser.mjs";
import { looksOf, seedChips } from "./button-hover-seed.mjs";

const args = process.argv.slice(2);
const take = (flag) => { const i = args.indexOf(flag); return i >= 0 ? args.splice(i, 2)[1] : ""; };
const has = (flag) => { const i = args.indexOf(flag); return i >= 0 && !!args.splice(i, 1); };
const dist = take("--dist"), frames = (take("--frames") || "desktop,tablet,phone").split(",");
const auditOnly = has("--audit-only"), shotsOnly = has("--shots-only");
const out = resolve(args[0] ?? "button-hover-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;

/** What is pictured under the pointer: the page, the control, and the look over it. */
const SHOTS = [
  { name: "vm-chip", page: "vm-chip", at: ".comp .u-mp-place", whole: true },
  { name: "count-chip", page: "count-chip", at: ".comp .u-mp-place" },
  { name: "model-chip", page: "discussion", at: ".comp .u-mp-chip" },
  { name: "send", page: "draft", at: ".comp .sendc > .snd", whole: true },
  { name: "send-emerald", page: "draft", at: ".comp .sendc > .snd", look: "+emerald" },
  { name: "stop", page: "running", at: ".comp .sendc > .stp", whole: true },
  { name: "steer", page: "steer", at: ".comp .sendc > .snd-st" },
  { name: "retry", page: "failed-send", at: ".me-up-retry-in" },
  { name: "mini-expand", page: "mini-pill", at: ".map .map-exp" },
  { name: "delete-question", page: "machine", at: ".us-page .nsto-ask", into: true },
  { name: "ask-secondary", page: "inbox-ask", at: ".ask .btn:not(.pri), .akv .btn:not(.pri), .akv .u-btn:not(.pri,.quiet)" },
  { name: "ask-primary-emerald", page: "inbox-ask", at: ".akv .btn.pri, .akv .u-btn.pri", look: "+emerald" },
  { name: "settings-button", page: "settings-places", at: ".us-page .u-btn:not(.pri,.quiet), .us-page .btn:not(.pri)" },
  { name: "roles-chip", page: "project-roles", at: ".rlp .btn, .rlp .u-btn" },
];

const report = [];
for (const name of frames) {
  const frame = FRAMES[name];
  const app = await openApp({ width: frame.width, height: frame.height, rich: true, room: WAKE_ROOM, dist: dist ? resolve(dist) : "", chrome: [`--blink-settings=${POINTER[frame.pointer]}`] });
  try {
    const ids = await seedChips(app);
    const list = pages(ids);
    const box = (sel) => app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => { const r = x.getBoundingClientRect(); return r.width > 8 && r.top >= 0 && r.bottom <= innerHeight && r.right <= innerWidth && !x.matches(':disabled') && x.checkVisibility({ opacityProperty: true, visibilityProperty: true }); }); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, cls: e.className }; })()`);
    // A look just put on, or a label just called up, eases in: a picture waits for it, never past 1.5s (a reply being written
    // eases its words in without end).
    const eased = () => app.run(`Promise.race([Promise.allSettled(document.getAnimations().filter((a) => a.effect?.getComputedTiming().endTime !== Infinity).map((a) => a.finished)), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
    for (const mode of ["ink", "paper"]) {
      if (!shotsOnly) {
        const looks = await looksOf(name === "phone" ? [""] : ["", "github", "+emerald"]);
        for (const page of list) {
          try {
            await open(app, frame, mode, page);
            for (const r of await hovered(app, looks, page.within)) report.push({ frame: name, mode, page: page.name, ...r });
          } catch (e) {
            report.push({ frame: name, mode, page: page.name, missed: String(e.message).split("\n")[0].slice(0, 160) });
          }
        }
      }
      if (auditOnly) continue;
      for (const s of SHOTS) {
        const tag = `${name}-${mode}-${s.name}`;
        try {
          if (s.page === "inbox-ask") {
            await open(app, frame, mode, { hash: "#/inbox" });
            await app.run(`(() => { document.querySelector('.main.akn button.ar[data-ask], .mbi button[data-ask], button.ar[data-ask]')?.click(); return true; })()`);
            await wait(900);
          } else await open(app, frame, mode, list.find((p) => p.name === s.page));
          const [look] = await looksOf([s.look ?? ""]);
          if (look.css) await app.run(`(() => { document.documentElement.dataset.uLook = 'hv'; document.head.append(Object.assign(document.createElement('style'), { textContent: ${J(look.css)} })); return true; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: frame.width - 2, y: frame.height - 2 }).catch(() => {});
          if (s.into) await app.run(`(document.querySelector(${J(s.at)})?.scrollIntoView({ block: "center" }), true)`), await wait(200);
          const b = await box(s.at);
          if (!b) throw new Error("not on the page");
          const clip = { x: Math.max(0, b.x - 60), y: Math.max(0, b.y - 36), width: Math.min(frame.width, b.w + 120), height: b.h + 72, scale: 2 };
          const save = async (what, c) => writeFileSync(join(out, `${tag}-${what}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png", ...(c ? { clip: c } : {}) })).data, "base64"));
          await eased();
          await save("rest", clip);
          if (frame.pointer !== "finger") {
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x + b.w / 2, y: b.y + b.h / 2, pointerType: "mouse" });
            await wait(700);
            await eased();
            await save("hover", clip);
          }
          if (s.whole) await save("whole");
        } catch (e) {
          report.push({ frame: name, mode, shot: s.name, missed: String(e.message).split("\n")[0].slice(0, 160) });
        }
      }
    }
    ids.chain.done();
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "audit.json"), JSON.stringify(report, null, 1));
const read = report.filter((r) => r.words !== undefined);
const sum = (f) => read.reduce((n, r) => n + f(r), 0);
console.log(J({ out, pages: read.length, controls: sum((r) => r.count), words: sum((r) => r.words), lost: sum((r) => r.lost.length), faded: sum((r) => r.faded.length), moved: sum((r) => r.moved), still: sum((r) => r.still.length), twice: sum((r) => r.twice.length), halo: sum((r) => r.halo.length), missed: report.filter((r) => r.missed).map((r) => `${r.frame} ${r.mode} ${r.page ?? r.shot}: ${r.missed}`) }));
