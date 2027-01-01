#!/usr/bin/env node
// AppDrop Slice 2 / NI-P2's contact sheet (UI Quality Gate, layers 2 and 3): the Native App Build Card in every place a
// release deliverable stands (waves/active #35694, section 3), at Desktop (1440x900, mouse), Tablet (834x1194 and
// 1194x834, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper):
//   1. a thread's card: iOS Update #2 with its icon, Tailscale off;
//   2. a thread's card: iOS with its first-time setup open and the Tailscale relay shown and open;
//   3. a thread's card: Android Build #1, the glyph for its icon, "Tap to download & install";
//   4. a thread's card: a Mac build, and an Apple Vision Pro build on an iPhone app's link (visionOS, its own hint);
//   5. the Deliverables panel beside a thread;
//   6. Expanded, and the phone's Full screen;
//   7. Compare: Rev 1 against Rev 2, a ledger of what moved;
//   8. a Notice's page in Inbox with the build delivered;
//   9. the iOS and Android apps (and an iPad's PWA): Install on this device in place of the desktop's QR code.
// Drawn by the lab (test/fixtures/appdrop-release-lab: the real surface and adapter, the app's stylesheets, the hub
// stood in). Each frame is measured: no sideways scroll, nothing within 8px of the viewport's sides, every control at
// least 44px under a finger, no mid-dot, no orange, figures in tabular numerals, no manage or claim link anywhere. The
// findings go to `audit.json` beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/appdrop-release-shots.mjs [--out test/out/appdrop-release] [--only thread-ios]
//     [--modes ink,paper] [--dpr 1]

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { freePort, HOVER_FLAGS, evalInSession, throwDescribed } from "./browser.mjs";
import { LAB_PATH, labServer } from "./fixtures/appdrop-release-lab/lab.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const FRAMES = {
  desk: { name: "desk", width: 1440, height: 900, finger: false },
  tablet: { name: "tablet", width: 834, height: 1194, finger: true },
  "tablet-l": { name: "tablet-l", width: 1194, height: 834, finger: true },
  phone: { name: "phone", width: 390, height: 844, finger: true },
  // Last, so the frames before it keep their numbers: a phone on its side, a phone with room for the link's one bar.
  "phone-l": { name: "phone-l", width: 844, height: 390, finger: true },
};

/** Each shot: its name, where it stands in the lab, and the frames it is drawn at. */
export const SHOTS = [
  ["1-thread-ios", { surface: "thread", state: "ios" }, ["desk", "tablet", "tablet-l", "phone"]],
  ["2-thread-ios-setup-relay", { surface: "thread", state: "ios-setup", tailscale: "on" }, ["desk", "phone"]],
  ["3-thread-android", { surface: "thread", state: "android" }, ["desk", "phone"]],
  ["4-thread-macos", { surface: "thread", state: "macos" }, ["desk", "phone"]],
  ["4-thread-visionos", { surface: "thread", state: "visionos" }, ["desk", "tablet", "phone", "phone-l"]],
  ["5-panel", { surface: "panel", state: "ios" }, ["desk"]],
  ["6-expanded", { surface: "fullpage", state: "ios" }, ["desk", "tablet"]],
  ["6-fullscreen", { surface: "mobile", state: "ios" }, ["phone"]],
  ["7-compare", { surface: "compare", state: "ios" }, ["desk"]],
  ["8-notice", { surface: "notice", state: "ios" }, ["desk", "tablet", "phone"]],
  ["9-app-ios", { surface: "thread", state: "ios", device: "ios" }, ["phone", "tablet"]],
  ["9-app-android", { surface: "thread", state: "android", device: "android" }, ["phone"]],
];

/** What each frame is measured for, in the page: its findings, none when it is clean. */
export const AUDIT = `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  const cards = [...document.querySelectorAll(".rbc, .rlc-delta")];
  if (!cards.length) out.push("nothing drawn");
  for (const el of cards) {
    const r = el.getBoundingClientRect();
    // Never cut off by a box round it that hides what runs past it (a crop, a frame).
    for (let a = el.parentElement; a; a = a.parentElement) {
      const o = getComputedStyle(a).overflowY;
      if ((o === "hidden" || o === "clip") && a.getBoundingClientRect().bottom + 1 < r.bottom) { out.push("clipped by " + (a.className || a.tagName)); break; }
    }
    if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
    for (const c of el.querySelectorAll("*")) {
      const cr = c.getBoundingClientRect();
      if (cr.width && cr.right > r.right + 1 && getComputedStyle(c).position !== "absolute") { out.push("overflow: " + (c.className?.baseVal ?? c.className ?? c.tagName) + " " + Math.round(cr.right - r.right) + "px"); break; }
    }
  }
  const coarse = matchMedia("(pointer: coarse)").matches;
  if (coarse) for (const c of document.querySelectorAll(".rbc :is(button, a[href], summary)")) {
    const r0 = c.getBoundingClientRect();
    if (!r0.width) continue;
    c.scrollIntoView({ block: "center", inline: "nearest" });
    const r = c.getBoundingClientRect();
    if (r.height + 0.5 < 44 || r.width + 0.5 < 44) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim()) + " " + Math.round(r.width) + "x" + Math.round(r.height));
  }
  const orange = (v) => {
    const m = /rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/.exec(v);
    if (!m || (m[4] !== undefined && Number(m[4]) < 0.05)) return false;
    const [r, g, b] = [m[1], m[2], m[3]].map((n) => Number(n) / 255);
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
    if (d < 0.2 || mx !== r) return false;
    const h = (60 * ((g - b) / d) + 360) % 360;
    return h >= 18 && h <= 48;
  };
  const text = document.body.innerText || "";
  if (text.includes("\\u00b7")) out.push("a mid-dot on the page");
  if (/\\/manage|\\/claim|mk_/.test(document.body.innerHTML)) out.push("a manage or claim link in the page");
  for (const el of cards) {
    for (const c of [el, ...el.querySelectorAll("*")]) {
      const cs = getComputedStyle(c);
      if (orange(cs.backgroundColor) || orange(cs.color) || (cs.borderTopStyle !== "none" && parseFloat(cs.borderTopWidth) > 0 && orange(cs.borderTopColor))) out.push("orange: " + (c.className?.baseVal ?? c.className));
      if (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0) out.push("an outline: " + c.className);
    }
    for (const n of el.querySelectorAll(".num")) if (!/tabular-nums/.test(getComputedStyle(n).fontVariantNumeric)) out.push("figures not tabular: " + n.textContent.trim());
    for (const d of el.querySelectorAll("details")) { const g = getComputedStyle(d); if (g.display === "grid" && g.rowGap !== "normal" && g.rowGap !== "0px") out.push("a gap on <details>"); }
    for (const i of el.querySelectorAll("img, a[href]")) if (i.getAttribute("draggable") !== "false") out.push("draggable: " + i.tagName);
  }
  for (const c of document.querySelectorAll(".dlv-canvas")) if (c.querySelector(".rba") && c.scrollWidth > c.clientWidth + 1) out.push("the canvas scrolls sideways: " + c.scrollWidth + " > " + c.clientWidth);
  // The measures scrolled each control into view: every scroller back to its start before the picture.
  for (const e of document.querySelectorAll("*")) if (e.scrollLeft || e.scrollTop) (e.scrollLeft = 0), (e.scrollTop = 0);
  scrollTo(0, 0);
  return out;
})()`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
export async function browser(chrome, finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-rl-lab-"));
  const pointer = finger ? ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"] : HOVER_FLAGS;
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...pointer, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(url);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const raw = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(J({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params = {}) => raw(method, params, sessionId);
  await send("Page.enable");
  await send("Runtime.enable");
  // The page's own exception said as its description (its details kept); a promise is held by the page till it
  // settles (evalInSession).
  const run = (expr) => evalInSession(send, sessionId, expr, { userGesture: true }).catch(throwDescribed);
  /** Sizes the page as a frame says, with a finger's touch where it has one. */
  const frame = async (f, dpr = 1) => {
    await send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: dpr, mobile: f.finger });
    if (f.finger) await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  };
  /**
   * Sends the page to `url`, `said` begun again. Its garbage is collected first: until then the renderer can keep the
   * shared memory the last page's modules came through, about 1 GB a load of a lab. A few loads in a row fill /dev/shm,
   * and Chrome then hangs or refuses the next one's modules (ERR_INSUFFICIENT_RESOURCES). Seen on Playwright's Chromium
   * 151; the pinned Chrome 159 does not do it, and loses nothing by this. A page that has not done it in 5 s, or cannot,
   * is left all the same.
   */
  const goto = async (url) => {
    let timer;
    await Promise.race([send("HeapProfiler.collectGarbage").catch(() => {}), new Promise((r) => (timer = setTimeout(r, 5_000)))]);
    clearTimeout(timer);
    said.length = 0;
    await send("Page.navigate", { url });
  };
  /** Opens the lab at `at` and waits until it says it drew. */
  const open = async (base, at) => {
    await goto(`${base}?${new URLSearchParams(at)}`);
    const t0 = Date.now();
    while (!(await run("!!window.__rlLab").catch(() => false))) {
      if (Date.now() - t0 > 30_000) throw new Error(`${J(at)}: the lab did not draw (${said.join(" | ").slice(0, 2000)})`);
      await sleep(100);
    }
    await run("document.fonts.ready.then(() => true)");
    await sleep(200);
    return run("window.__rlLab");
  };
  return { send, run, said, frame, goto, open, close: () => proc.kill() };
}

/** The lab served for a browser: its page's address and a way to stop it. */
export async function serveLab() {
  const port = await freePort();
  const server = await labServer({ port });
  await server.listen();
  return { base: `http://127.0.0.1:${port}${LAB_PATH}`, close: () => server.close() };
}

async function main() {
  const argv = process.argv.slice(2);
  const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
  const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const OUT = resolve(flag("out", resolve(APP, "test/out/appdrop-release")));
  const MODES = flag("modes", "ink,paper").split(",");
  const ONLY = flag("only", "").split(",").filter(Boolean);
  const dpr = Number(flag("dpr", "1"));
  mkdirSync(OUT, { recursive: true });
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const lab = await serveLab();
  const audit = [];
  let count = 0;
  for (const finger of [false, true]) {
    const b = await browser(chrome, finger);
    for (const f of Object.values(FRAMES).filter((x) => x.finger === finger)) {
      await b.frame(f, dpr);
      for (const mode of MODES) {
        for (const [name, at, frames] of SHOTS.filter(([n, , fr]) => fr.includes(f.name) && (!ONLY.length || ONLY.includes(n)))) {
          const drew = await b.open(lab.base, { mode, ...at });
          const found = await b.run(AUDIT);
          if (at.state === "ios-setup" && !(await b.run(`document.querySelectorAll(".rlc-more[open]").length === 2`))) found.push("setup and relay not both open");
          const errors = [...b.said];
          const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${name}.png`);
          const { contentSize } = await b.send("Page.getLayoutMetrics");
          const height = Math.min(Math.max(f.height, Math.ceil(contentSize.height)), 3200);
          const shot = await b.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: f.width, height, scale: 1 } });
          writeFileSync(file, Buffer.from(shot.data, "base64"));
          audit.push({ file, frame: f.name, mode, shot: name, drew, findings: found ?? ["not measured"], errors });
          console.log(`shot: ${file}${found?.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
        }
      }
    }
    b.close();
  }
  await lab.close();
  writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
  const bad = audit.filter((a) => a.findings.length || a.errors.length);
  console.log(`appdrop-release-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
  process.exit(bad.length ? 1 : 0);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
