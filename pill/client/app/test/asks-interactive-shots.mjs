#!/usr/bin/env node
// Interactive asks' contact sheet (slice 2; UI Quality Gate, layer 3): a `model` part (its picker shut and open), a text
// part's proposal, a bundle of proposed settings edited in place, and a whole new project's setup for accounting (with an
// icon) and for engineering (asked from a sealed side), on Inbox's ask page, Inbox's list and a thread's
// card, at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink)
// and Light (paper). Drawn by the lab (test/asks-interactive-lab.mjs: the real components and the app's stylesheets,
// the hub stood in by `src/demo/asksInteractiveFixtures.ts`). Each frame is also measured: no sideways scroll, nothing
// within 8px of the viewport's sides, every control at least 44px tall on a finger, and none of the retired words (a
// mid-dot, "Node", "Needs you") nor a status dot. The findings go to `audit.json` beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/asks-interactive-shots.mjs --out /tmp/aki-shots [--frames desk,tablet,phone]
//     [--modes ink,paper] [--only inbox-model,row]

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, HOVER_FLAGS, evalInSession } from "./browser.mjs";
import { labServer } from "./asks-interactive-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/aki-shots");
const ONLY_FRAMES = flag("frames", "desk,tablet,phone").split(",");
const ONLY_MODES = flag("modes", "ink,paper").split(",");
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
// What each frame draws: its surface, its ask, whether the member's edits are made, and what is opened once drawn.
const SHOTS = [
  ["inbox-model", { surface: "inbox", scene: "model" }],
  ["inbox-model-open", { surface: "inbox", scene: "model" }, ".aki-model .u-mp-chip"],
  ["inbox-model-picked", { surface: "inbox", scene: "model", edited: "1" }],
  ["inbox-text-edited", { surface: "inbox", scene: "text", edited: "1" }],
  ["inbox-bundle-edited", { surface: "inbox", scene: "bundle", edited: "1" }],
  ["inbox-setup-accounting", { surface: "inbox", scene: "setup-acct" }],
  ["inbox-setup-engineering-edited", { surface: "inbox", scene: "setup-eng", edited: "1" }],
  ["row", { surface: "row", scene: "model" }],
  ["card-setup-engineering", { surface: "card", scene: "setup-eng" }],
  ["card-model", { surface: "card", scene: "model" }],
];
const SCOPE = ".aki-ps, .aki-ed-box, .aki-prop, .aki-model, li.akr";

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await labServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/asks-interactive-lab/index.html`;
/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-aki-lab-"));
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
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((x) => x.finger === finger && ONLY_FRAMES.includes(x.name));
  if (!frames.length) continue;
  const b = await browser(finger);
  for (const f of frames) {
    await b.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await b.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      for (const [name, at, open] of SHOTS.filter(([n]) => !ONLY.length || ONLY.includes(n))) {
        const url = `${base}?${new URLSearchParams({ mode, ...at })}`;
        b.said.length = 0;
        await b.send("Page.navigate", { url });
        const t0 = Date.now();
        while (!(await b.run("!!window.__akiLab").catch(() => false))) {
          if (Date.now() - t0 > 30_000) throw new Error(`${name}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
          await sleep(100);
        }
        await b.run("document.fonts.ready.then(() => true)");
        if (open) {
          await b.run(`(() => { const el = document.querySelector(${J(open)}); el?.scrollIntoView({ block: "center" }); el?.click(); return !!el; })()`);
          await sleep(400);
        }
        await sleep(300);
        const found = await b.run(`(() => {
          const out = [];
          const vw = innerWidth;
          const de = document.documentElement;
          if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
          const scope = [...document.querySelectorAll(${J(SCOPE)})];
          for (const el of scope.filter((x) => !x.matches("li.akr"))) {
            const r = el.getBoundingClientRect();
            if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
            if (r.width && el.scrollWidth > el.clientWidth + 1) out.push("overflow inside " + el.className);
          }
          const coarse = matchMedia("(pointer: coarse)").matches;
          if (coarse) for (const c of document.querySelectorAll(".aki-ps :is(button, input, textarea), .aki-ed-box :is(button, input, textarea), .aki-prop :is(button, textarea), .aki-model button")) {
            const r = c.getBoundingClientRect();
            if (r.width && r.height < 44 && !c.closest(".nst")) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.tagName) + " " + Math.round(r.height));
          }
          for (const el of [...scope, ...document.querySelectorAll(".u-mp, [role=dialog]")]) {
            const text = el.textContent || "";
            if (text.includes("\u00b7")) out.push("mid-dot in " + el.className);
            if (/\bNodes?\b/.test(text)) out.push("the word Node in " + el.className);
            if (/Needs you/.test(text)) out.push("Needs you in " + el.className);
            // The kit picker's effort slider marks its stops (".u-mp-dot"): a slider's, never a status dot.
            if (el.querySelector("[class*=dot]:not(.u-mp-dot)")) out.push("a status dot in " + el.className);
          }
          if (!scope.length) out.push("nothing drawn");
          return out;
        })()`);
        const errors = [...b.said];
        const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${name}.png`);
        const { contentSize } = await b.send("Page.getLayoutMetrics");
        const height = Math.min(Math.max(f.height, Math.ceil(contentSize.height)), 4000);
        const shot = await b.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: f.width, height, scale: 1 } });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        audit.push({ file, frame: f.name, mode, shot: name, findings: found ?? ["not measured"], errors });
        console.log(`shot: ${file}${found?.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
      }
    }
  }
  b.close();
}
await server.close();
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`asks-interactive-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
