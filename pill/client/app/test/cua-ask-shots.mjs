#!/usr/bin/env node
// Computer use setup's contact sheet (CUA Slice 6B; UI Quality Gate, layer 3): every state of a `computer_use` ask on
// its page in Inbox, its row in Inbox's list, its card in a thread, and the thread's recovery card, at Desktop
// (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper). Drawn by
// the lab (test/cua-lab.mjs: the real components and the app's stylesheets, the hub stood in by
// `src/demo/cuaFixtures.ts`), so every state is reached without a machine to put in it. Each frame is also measured:
// no sideways scroll, nothing within 8px of the viewport's sides, every control at least 44px tall on a finger, and none
// of the retired words (a mid-dot, "Node", "Needs you"). The findings go to `audit.json` beside the shots; any is a
// failure (exit 1).
//
//   CHROME=/path/to/chrome node test/cua-ask-shots.mjs --out /tmp/cua-ask-shots [--frames desk,tablet,phone]
//     [--modes ink,paper] [--emit 470000] [--only inbox-off,recovery-ready]
//
// `--emit <bytes>`: also print the shots as `IMG:<name>.jpg:<base64>` lines (a sandbox's job output is where they can
// be read back), cropped to the surface and as JPEG, the ones the Step 1 brief names first, then the others while they
// fit in that many bytes; each in the best quality that fits.

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, HOVER_FLAGS, evalInSession } from "./browser.mjs";
import { labServer } from "./cua-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/cua-ask-shots");
const ONLY_FRAMES = flag("frames", "desk,tablet,phone").split(",");
const ONLY_MODES = flag("modes", "ink,paper").split(",");
const EMIT = Number(flag("emit", "0"));
// `--only a,b`: just these states, by name (a second sheet for what one job's output could not hold).
const ONLY = flag("only", "").split(",").filter(Boolean);
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = ["ink", "paper"].filter((m) => ONLY_MODES.includes(m));
// The states the Step 1 brief names, emitted first: Inbox (off, access missing, restart, the driver), the card in a
// thread, and the recovery card (access missing, the driver, ready).
const FIRST = ["inbox-off", "inbox-needs", "inbox-restart", "inbox-driver-error", "card-needs", "recovery-needs", "recovery-driver-error", "recovery-ready"];
// What each frame draws: its surface and its state, by name.
const SHOTS = [
  ["inbox-off", { surface: "inbox", state: "off" }],
  ["inbox-needs", { surface: "inbox", state: "needs" }],
  ["inbox-needs-asked-automation", { surface: "inbox", state: "needs_extra" }],
  ["inbox-restart", { surface: "inbox", state: "restart" }],
  ["inbox-driver-error", { surface: "inbox", state: "driver_error" }],
  ["inbox-checking", { surface: "inbox", state: "checking" }],
  ["inbox-ready-confirming", { surface: "inbox", state: "ready" }],
  ["inbox-offline", { surface: "inbox", state: "offline" }],
  ["inbox-unknown-machine", { surface: "inbox", state: "unknown" }],
  ["inbox-wayland", { surface: "inbox", state: "wayland" }],
  ["inbox-read-only", { surface: "inbox", state: "needs", ro: "1" }],
  ["inbox-answered-ready", { surface: "inbox", state: "ready", answer: "ready" }],
  ["inbox-answered-not-now", { surface: "inbox", state: "needs", answer: "not_now" }],
  ["inbox-row", { surface: "row", state: "needs" }],
  ["card-off", { surface: "card", state: "off" }],
  ["card-needs", { surface: "card", state: "needs" }],
  ["card-restart", { surface: "card", state: "restart" }],
  ["card-answered-ready", { surface: "card", state: "ready", answer: "ready" }],
  ["recovery-needs", { surface: "recovery", state: "needs", err: "missing_permission" }],
  ["recovery-restart", { surface: "recovery", state: "restart", err: "missing_permission" }],
  ["recovery-driver-error", { surface: "recovery", state: "driver_error", err: "unavailable" }],
  ["recovery-off", { surface: "recovery", state: "off", err: "disabled" }],
  ["recovery-ready", { surface: "recovery", state: "ready", err: "missing_permission" }],
  ["recovery-read-only", { surface: "recovery", state: "needs", err: "missing_permission", ro: "1" }],
];

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await labServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/cua-ask-lab/index.html`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-cua-lab-"));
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
  // A promise is held by the page till it settles (evalInSession); the page's own exception reads as no value, as it
  // always has here.
  const run = (expr) => evalInSession(send, sessionId, expr).catch((e) => (e?.exceptionDetails ? undefined : Promise.reject(e)));
  return { send, run, said, close: () => proc.kill() };
}

const audit = [];
const emits = [];
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((x) => x.finger === finger && ONLY_FRAMES.includes(x.name));
  if (!frames.length) continue;
  const b = await browser(finger);
  for (const f of frames) {
    await b.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await b.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      for (const [name, at] of SHOTS.filter(([n]) => !ONLY.length || ONLY.includes(n))) {
        const url = `${base}?${new URLSearchParams({ mode, ...at })}`;
        b.said.length = 0;
        await b.send("Page.navigate", { url });
        const t0 = Date.now();
        while (!(await b.run("!!window.__cuaLab").catch(() => false))) {
          if (Date.now() - t0 > 30_000) throw new Error(`${name}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
          await sleep(100);
        }
        await b.run("document.fonts.ready.then(() => true)");
        await sleep(250);
        const found = await b.run(`(() => {
          const out = [];
          const vw = innerWidth;
          const de = document.documentElement;
          if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
          const scope = [...document.querySelectorAll(".cua-ap, .cua-part, .cua-rc, li.akr")];
          // Inbox's rows run the list's width by design; the panels keep off the sides.
          for (const el of scope.filter((x) => !x.matches("li.akr"))) {
            const r = el.getBoundingClientRect();
            if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
          }
          const coarse = matchMedia("(pointer: coarse)").matches;
          if (coarse) for (const c of document.querySelectorAll(".cua-ap button, .cua-part button, .cua-rc button, .ask-trail button")) {
            const r = c.getBoundingClientRect();
            if (r.width && r.height < 44) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim()) + " " + Math.round(r.height));
          }
          for (const el of scope) {
            // "Pill Node" is the app as System Settings lists it (CU 8.7): said under Permissions, never as a machine.
            const text = (el.textContent || "").replace(/Pill Node/g, "");
            if (text.includes("\\u00b7")) out.push("mid-dot in " + el.className);
            if (/\\bNodes?\\b/.test(text)) out.push("the word Node in " + el.className);
            if (/Needs you/.test(text)) out.push("Needs you in " + el.className);
            if (el.querySelector("[class*=dot]")) out.push("a status dot in " + el.className);
          }
          if (!scope.length) out.push("nothing drawn");
          return out;
        })()`);
        const errors = [...b.said];
        const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${name}.png`);
        const { contentSize } = await b.send("Page.getLayoutMetrics");
        const height = Math.min(Math.max(f.height, Math.ceil(contentSize.height)), 3200);
        const shot = await b.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: f.width, height, scale: 1 } });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        if (EMIT) {
          // The surface's own box and 16px round it, at one CSS pixel a pixel (1.5 on a phone), as JPEG.
          const phoneWide = f.width <= 600;
          // Its whole height (Step 3, V-P1-3): down to the last thing drawn on the page, the card's foot included.
          const box = await b.run(`(() => { const r = document.querySelector(".akv-a, .akrl, .tl").getBoundingClientRect(); const x = ${phoneWide} ? 0 : Math.max(0, r.left - 16); const end = ${phoneWide} ? innerWidth : Math.min(innerWidth, r.right + 16); const last = Math.max(r.bottom, ...[...document.querySelectorAll(".cua-ap, .cua-part, .cua-rc, .akrl")].map((e) => e.getBoundingClientRect().bottom)); return { x, w: end - x, h: last + scrollY + 24 }; })()`);
          const clip = { x: box.x, y: 0, width: Math.ceil(box.w), height: Math.min(Math.ceil(box.h), 3200), scale: phoneWide ? 0.75 : 0.5 };
          const at = async (quality) => (await b.send("Page.captureScreenshot", { format: "jpeg", quality, captureBeyondViewport: true, clip })).data;
          emits.push({ name: `${mode}-${f.name}-${name}`, first: FIRST.indexOf(name), q: { 72: await at(72), 52: await at(52), 36: await at(36) } });
        }
        audit.push({ file, frame: f.name, mode, shot: name, findings: found ?? ["not measured"], errors });
        console.log(`shot: ${file}${found?.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
      }
    }
  }
  b.close();
}
await server.close();
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
if (EMIT) {
  // The brief's states first, in its order; then the others. Each in the best quality that still fits.
  emits.sort((a, b) => (a.first < 0 ? 99 : a.first) - (b.first < 0 ? 99 : b.first));
  let left = EMIT;
  const said = [];
  for (const e of emits) {
    const q = [72, 52, 36].find((k) => e.q[k].length + e.name.length + 10 <= left);
    if (q === undefined) continue;
    left -= e.q[q].length + e.name.length + 10;
    said.push(`${e.name}@q${q}`);
    console.log(`IMG:${e.name}.jpg:${e.q[q]}`);
  }
  console.log(`EMITTED ${said.length}/${emits.length}: ${said.join(" ")}`);
}
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`cua-ask-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
