#!/usr/bin/env node
// Integration health's contact sheet (IH-2; UI Quality Gate, layers 2 and 3): Inbox's sign-in part (an open ask signed
// out, one no longer allowed, one the record answered by itself, one from before the integrations, and its card in a
// thread) and Settings → Integrations (an integration's Health in every `ProfileAuthState`, Assistant auto re-sign-in
// on, a hosted server's Test connection, and a profile's Sign-in) at Desktop (1440x900, mouse), Tablet (834x1194,
// finger) and Phone (390x844, finger), in Dark (ink) and Light (paper). Drawn by the lab
// (test/integration-health-lab.mjs: the real components and the app's stylesheets, the hub stood in), so every state
// IH-1 records is reached without a machine to put in it. Each frame is also measured: no sideways scroll, nothing
// within 8px of the viewport's sides, every control at least 44px tall on a finger, and none of the retired words (a
// mid-dot, "Node", "Needs you") or a status dot. The findings go to `audit.json` beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/integration-health-shots.mjs --out /tmp/ih-shots [--frames desk,tablet,phone]
//     [--modes ink,paper] [--only inbox-expired,detail-missing-binary] [--dpr 1]

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, HOVER_FLAGS, evalInSession } from "./browser.mjs";
import { labServer } from "./integration-health-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/ih-shots");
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
const FIRST = [];
// What each frame draws: its surface and its state, by name.
const SHOTS = [
  ["inbox-expired", { surface: "inbox", state: "expired" }],
  ["inbox-revoked", { surface: "inbox", state: "permission_revoked", integration: "imessage" }],
  ["inbox-resolved", { surface: "inbox", state: "ok", answer: "resolved" }],
  ["inbox-legacy-connection", { surface: "inbox", target: "connection" }],
  ["inbox-missing-binary", { surface: "inbox", state: "missing_binary" }],
  ["inbox-ok-test", { surface: "inbox", state: "ok" }],
  ["card-expired", { surface: "card", state: "expired" }],
  ["inbox-held-back-expired", { surface: "inbox", state: "expired", integration: "jira" }],
  ["inbox-held-back-missing-binary", { surface: "inbox", state: "missing_binary", integration: "jira" }],
  ["inbox-held-back-machine-gone", { surface: "inbox", state: "expired", integration: "jira", machine: "gone" }],
  ["detail-ok-reauth-on", { surface: "detail", state: "ok", reauth: "1" }],
  ["detail-reauth-some", { surface: "detail", state: "expired", reauth: "some" }],
  ["detail-reauth-ignored", { surface: "detail", state: "expired", reauth: "ignored" }],
  ["detail-expired", { surface: "detail", state: "expired" }],
  ["detail-revoked", { surface: "detail", state: "permission_revoked", integration: "imessage" }],
  ["detail-missing-binary", { surface: "detail", state: "missing_binary" }],
  ["detail-unreachable", { surface: "detail", state: "unreachable" }],
  ["detail-locked", { surface: "detail", state: "locked" }],
  ["detail-unchecked", { surface: "detail", state: "unchecked" }],
  ["detail-remote-mcp", { surface: "detail", state: "ok", integration: "notion" }],
  ["profile-missing-binary", { surface: "profile", state: "missing_binary", reauth: "1" }],
  ["profile-unreachable", { surface: "profile", state: "unreachable" }],
];

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await labServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/integration-health-lab/index.html`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-ih-lab-"));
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
    await b.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: Number(flag("dpr", "1")), mobile: f.finger });
    if (f.finger) await b.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      for (const [name, at] of SHOTS.filter(([n]) => !ONLY.length || ONLY.includes(n))) {
        const url = `${base}?${new URLSearchParams({ mode, ...at })}`;
        b.said.length = 0;
        await b.send("Page.navigate", { url });
        const t0 = Date.now();
        while (!(await b.run("!!window.__ihLab").catch(() => false))) {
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
          const scope = [...document.querySelectorAll(".cnp, section[data-sec-name]")];
          for (const el of scope) {
            const r = el.getBoundingClientRect();
            if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
          }
          const coarse = matchMedia("(pointer: coarse)").matches;
          // As layout-lint measures it (test/layout-lint.mjs, 5): the area that takes the tap, a ::before or a negative
          // margin included, probed at the floor's distance; a segmented control's part needs 38px.
          if (coarse) for (const c of document.querySelectorAll(".cnp button, .ask-trail button, section[data-sec-name] :is(button, a[href], [role=switch], [role=radio], [data-slot=segmented-control-item])")) {
            if (!c.getBoundingClientRect().width) continue;
            // Brought into view first: a probe off the screen finds nothing.
            c.scrollIntoView({ block: "center", inline: "nearest" });
            const r = c.getBoundingClientRect();
            if (!r.width || !r.height) continue;
            const need = c.matches("[data-slot=segmented-control-item], .seg *, [role=radio]") ? 38 : 44;
            const x = r.left + r.width / 2, y = r.top + r.height / 2;
            const hits = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === c || c.contains(h)); };
            const okH = r.height + 0.5 >= need || (hits(x, y - need / 2 + 1) && hits(x, y + need / 2 - 1));
            const okW = r.width + 0.5 >= need || (hits(x - need / 2 + 1, y) && hits(x + need / 2 - 1, y));
            if (!okH || !okW) out.push("target under " + need + "px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.className) + " " + Math.round(r.width) + "x" + Math.round(r.height));
          }
          for (const el of scope) {
            const text = el.textContent || "";
            if (text.includes("\\u00b7")) out.push("mid-dot in " + el.className);
            if (/\\bNodes?\\b/.test(text)) out.push("the word Node in " + el.className);
            if (/Needs you/.test(text)) out.push("Needs you in " + el.className);
            if (el.querySelector("[class*=dot]:not(.u-ic):not(svg)")) out.push("a status dot in " + el.className);
            // A state is a word: Not installed and Unreachable never read as signed in or connected.
            const st = document.querySelector(".cnp")?.dataset.state || "";
            if ((st === "missing_binary" || st === "unreachable") && /\bSigned in\b|\bConnected\b/.test(el.querySelector(".cnp-who")?.textContent ?? "")) out.push("a fault said as healthy in " + el.className);
          }
          if (!scope.length) out.push("nothing drawn");
          scrollTo(0, 0);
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
          const box = await b.run(`(() => { const r = document.querySelector(".akv-a, .us-col, .tl").getBoundingClientRect(); const x = ${phoneWide} ? 0 : Math.max(0, r.left - 16); const end = ${phoneWide} ? innerWidth : Math.min(innerWidth, r.right + 16); const last = Math.max(r.bottom, ...[...document.querySelectorAll(".cnp, .us-col")].map((e) => e.getBoundingClientRect().bottom)); return { x, w: end - x, h: last + scrollY + 24 }; })()`);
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
console.log(`integration-health-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
