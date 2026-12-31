#!/usr/bin/env node
// Data sources' contact sheet (Foundations F2; UI Quality Gate, layer 3): the View's Data sources sheet in each state
// (a required slot bound to Kept in Pill, read and write; bound to a read-only connection; left unbound; the hub
// refusing the list) at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink)
// and Light (paper). Drawn by the lab (test/data-sources-lab.mjs: the real sheet and the app's stylesheets, the hub
// stood in by its fixture page). Each frame is also measured: no sideways scroll, no slot within 8px of the sheet's
// sides, every control at least 44px tall (a segmented control's parts 38px, as layout-lint holds them) and every field typed in the interface's own 13px on a finger, no status dot and no sentence.
// The findings go to `audit.json` beside the shots; any is a failure (exit 1).
//
//   CHROME=/path/to/chrome node test/data-sources-shots.mjs --out /tmp/data-sources-shots [--modes ink,paper]
//     [--emit 480000]
//
// `--emit <bytes>`: also print each shot as an `IMG:<name>.jpg:<base64>` line (a sandbox's job output is where they can
// be read back), the sheet's own box as JPEG at half a CSS pixel a pixel (three quarters on a phone), each in the best
// quality that still fits in that many bytes together.

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, HOVER_FLAGS, evalInSession } from "./browser.mjs";
import { labServer } from "./data-sources-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/data-sources-shots");
const ONLY_MODES = flag("modes", "ink,paper").split(",");
const EMIT = Number(flag("emit", "0"));
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = ["ink", "paper"].filter((m) => ONLY_MODES.includes(m));
const STATES = ["kept", "readonly", "unbound", "refused"];

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await labServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/data-sources-lab/index.html`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-ds-lab-"));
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
  const b = await browser(finger);
  for (const f of FRAMES.filter((x) => x.finger === finger)) {
    await b.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await b.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      for (const state of STATES) {
        b.said.length = 0;
        await b.send("Page.navigate", { url: `${base}?${new URLSearchParams({ mode, state })}` });
        const t0 = Date.now();
        while (!(await b.run("!!window.__dsLab").catch(() => false))) {
          if (Date.now() - t0 > 30_000) throw new Error(`${state}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
          await sleep(100);
        }
        await b.run("document.fonts.ready.then(() => true)");
        await sleep(400);
        const found = await b.run(`(() => {
          const out = [];
          const vw = innerWidth;
          if (document.documentElement.scrollWidth > vw + 1) out.push("sideways scroll: " + document.documentElement.scrollWidth + " > " + vw);
          const sheet = document.querySelector(".vw-sources");
          if (!sheet) return ["no sheet drawn"];
          const s = sheet.getBoundingClientRect();
          for (const el of sheet.querySelectorAll(".vw-src, .vw-why")) {
            const r = el.getBoundingClientRect();
            if (r.width && (r.left - s.left < 8 || s.right - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left - s.left) + "/" + Math.round(s.right - r.right));
          }
          const coarse = matchMedia("(pointer: coarse)").matches;
          if (coarse) {
            for (const c of sheet.querySelectorAll("button, [role=radio], [role=tab]")) {
              const r = c.getBoundingClientRect();
              // A segmented control's parts hold 38px, as layout-lint holds them; every other target 44px.
              const floor = c.closest("[role=radiogroup], [class*=seg]") ? 38 : 44;
              if (r.width && r.height < floor) out.push("target under " + floor + "px: " + (c.getAttribute("aria-label") || c.textContent.trim()).slice(0, 40) + " " + Math.round(r.height));
            }
            // A field typed in keeps the interface's type; a switch's own radio is no field.
            for (const i of sheet.querySelectorAll("input:not([type=radio]):not([type=checkbox]):not([type=hidden]), select, textarea")) {
              const px = parseFloat(getComputedStyle(i).fontSize);
              if (px >= 16) out.push("input blown up to: " + px);
            }
          }
          if (sheet.querySelector("[class*=dot]")) out.push("a status dot");
          const walker = document.createTreeWalker(sheet, NodeFilter.SHOW_TEXT);
          for (let t = walker.nextNode(); t; t = walker.nextNode()) {
            const words = t.textContent.trim();
            if (/[.!?]$/.test(words) && words.split(/\\s+/).length > 2) out.push("a sentence: " + words.slice(0, 60));
          }
          return out;
        })()`);
        const errors = [...b.said];
        const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${state}.png`);
        const shot = await b.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: f.width, height: f.height, scale: 1 } });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        if (EMIT) {
          const phoneWide = f.width <= 600;
          const box = await b.run(`(() => { const r = document.querySelector(".vw-sources").getBoundingClientRect(); return { x: Math.max(0, r.left - 8), y: Math.max(0, r.top - 8), w: Math.min(innerWidth, r.right + 8) - Math.max(0, r.left - 8), h: Math.min(innerHeight, r.bottom + 8) - Math.max(0, r.top - 8) }; })()`).catch(() => null);
          const clip = box ? { x: box.x, y: box.y, width: Math.ceil(box.w), height: Math.ceil(box.h), scale: phoneWide ? 0.75 : 0.5 } : { x: 0, y: 0, width: f.width, height: f.height, scale: 0.5 };
          const at = async (quality) => (await b.send("Page.captureScreenshot", { format: "jpeg", quality, clip })).data;
          emits.push({ name: `${mode}-${f.name}-${state}`, q: { 70: await at(70), 50: await at(50), 34: await at(34) } });
        }
        audit.push({ file, frame: f.name, mode, state, findings: found ?? ["not measured"], errors });
        console.log(`shot: ${file}${found?.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
      }
    }
  }
  b.close();
}
await server.close();
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
if (EMIT) {
  // An even share of the room for each, in the best quality that fits it; what is left over passes on.
  let left = EMIT;
  const said = [];
  for (const [i, e] of emits.entries()) {
    const share = left / (emits.length - i);
    const q = [70, 50, 34].find((k) => e.q[k].length + e.name.length + 10 <= share) ?? 34;
    if (e.q[q].length + e.name.length + 10 > left) continue;
    left -= e.q[q].length + e.name.length + 10;
    said.push(`${e.name}@q${q}`);
    console.log(`IMG:${e.name}.jpg:${e.q[q]}`);
  }
  console.log(`EMITTED ${said.length}/${emits.length}: ${said.join(" ")}`);
}
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`data-sources-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
