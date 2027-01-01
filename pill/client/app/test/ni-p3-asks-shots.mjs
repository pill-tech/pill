#!/usr/bin/env node
// NI-P3's contact sheet (Typed Inbox pre-flight and secret lease parts; UI Quality Gate, layers 2 and 3): an outward
// draft (an email open, edited, a calendar invite, sent), a pre-flight approval (PandaDoc with its Deliverable and
// signing order, a journal balanced and out of balance, an invoice, a deploy, a pull request, settled) and a secret
// lease (locked with Face ID, locked on the web, unlocked with its clock, active with Revoke, denied, expired), on an
// ask's page in Inbox and on its card in a thread, at Desktop (1440x900, mouse), Tablet (834x1194 and 1194x834,
// finger) and Phone (390x844 and 844x390, finger), in Dark (ink) and Light (paper). Drawn by the lab
// (test/ni-p3-asks-lab.mjs: the real components and the app's stylesheets, the hub stood in). Each frame is also
// measured: no sideways scroll, nothing within 8px of the viewport's sides, every control at least 44px under a finger,
// no table, no subgrid, no orange, figures in tabular numerals, no secret value drawn, and none of the retired words (a
// mid-dot, "Node", "Needs you", "grant broker", "Sidebar page") or a status dot. The findings go to `audit.json`
// beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/ni-p3-asks-shots.mjs [--out test/out/ni-p3-asks] [--frames desk,tablet,phone]
//     [--modes ink,paper] [--only od-email,card-sl-locked] [--dpr 1]

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { freePort, HOVER_FLAGS, evalInSession } from "./browser.mjs";
import { labServer } from "./ni-p3-asks-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(flag("out", resolve(APP, "test/out/ni-p3-asks")));
const ONLY_FRAMES = flag("frames", "desk,tablet,tablet-l,phone,phone-l").split(",");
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
  { name: "tablet-l", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "phone-l", width: 844, height: 390, finger: true },
];
const MODES = ["ink", "paper"].filter((m) => ONLY_MODES.includes(m));
const FIRST = [];
// What each frame draws: its surface and its state, by name.
const SHOTS = [
  ["od-email", { surface: "inbox", state: "od-email" }],
  ["od-edited", { surface: "inbox", state: "od-edited" }],
  ["od-invite", { surface: "inbox", state: "od-invite" }],
  ["od-sent", { surface: "inbox", state: "od-sent" }],
  // On a hub that does not send a draft itself: its card from before NI-W5.
  ["od-before-email", { surface: "inbox", state: "od-email", drafts: "before" }],
  ["od-before-invite", { surface: "inbox", state: "od-invite", drafts: "before" }],
  ["od-before-sent", { surface: "inbox", state: "od-sent", drafts: "before" }],
  ["card-od-before-email", { surface: "card", state: "od-email", drafts: "before" }],
  ["pf-pandadoc", { surface: "inbox", state: "pf-pandadoc" }],
  ["pf-balanced", { surface: "inbox", state: "pf-balanced" }],
  ["pf-fault", { surface: "inbox", state: "pf-fault" }],
  ["pf-payment", { surface: "inbox", state: "pf-payment" }],
  ["pf-deploy", { surface: "inbox", state: "pf-deploy" }],
  ["pf-pr", { surface: "inbox", state: "pf-pr" }],
  ["pf-settled", { surface: "inbox", state: "pf-settled" }],
  ["sl-locked", { surface: "inbox", state: "sl-locked", bio: "face" }],
  ["sl-locked-web", { surface: "inbox", state: "sl-locked" }],
  ["sl-unlocked", { surface: "inbox", state: "sl-unlocked", bio: "face" }],
  ["sl-openbao", { surface: "inbox", state: "sl-openbao" }],
  ["sl-error", { surface: "inbox", state: "sl-error" }],
  ["sl-active", { surface: "inbox", state: "sl-active" }],
  ["sl-used", { surface: "inbox", state: "sl-used" }],
  ["sl-revoked", { surface: "inbox", state: "sl-revoked" }],
  ["sl-denied", { surface: "inbox", state: "sl-denied" }],
  ["sl-expired", { surface: "inbox", state: "sl-expired" }],
  ["card-od-email", { surface: "card", state: "od-email" }],
  ["card-pf-balanced", { surface: "card", state: "pf-balanced" }],
  ["card-sl-locked", { surface: "card", state: "sl-locked", bio: "face" }],
  ["card-sl-active", { surface: "card", state: "sl-active" }],
  ["card-sl-used", { surface: "card", state: "sl-used" }],
];


/** What each frame is measured for, in the page: its findings, none when it is clean. */
const AUDIT = `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  const scope = [...document.querySelectorAll(".nip")];
  if (!scope.length) out.push("nothing drawn");
  // The member's edit (a recipient added, an attachment taken off, the subject changed in one go) is kept whole.
  if (/state=od-edited/.test(location.search)) {
    const to = document.querySelector(".nip-od .od-row[data-edit] .od-v")?.textContent.split(",").map((n) => n.trim()) ?? [];
    if (to.length !== 3 || !to.includes("lee.wong@northfield.example")) out.push("edit lost a recipient: " + to.join(","));
    if (document.querySelector(".nip-od textarea.od-title")?.value !== "Q4 renewal: signed order form") out.push("edit lost the subject");
    if (document.querySelectorAll(".nip-od .od-file").length !== 1) out.push("edit lost the removed attachment");
  }
  for (const el of scope) {
    const r = el.getBoundingClientRect();
    if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.dataset.kind + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
    // Nothing inside runs past the part's own box.
    for (const c of el.querySelectorAll("*")) {
      const cr = c.getBoundingClientRect();
      if (cr.width && cr.right > r.right + 1 && getComputedStyle(c).position !== "absolute") { out.push("overflow: " + (c.className || c.tagName) + " " + Math.round(cr.right - r.right) + "px"); break; }
    }
  }
  const coarse = matchMedia("(pointer: coarse)").matches;
  // As layout-lint measures it (test/layout-lint.mjs, 5): the area that takes the tap, a ::before included, probed at
  // the floor's distance.
  if (coarse) for (const c of document.querySelectorAll(".nip :is(button, input, textarea, a[href]), .ask-trail button")) {
    if (!c.getBoundingClientRect().width) continue;
    c.scrollIntoView({ block: "center", inline: "nearest" });
    const r = c.getBoundingClientRect();
    if (!r.width || !r.height) continue;
    const need = 44;
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    const hits = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === c || c.contains(h)); };
    const okH = r.height + 0.5 >= need || (hits(x, y - need / 2 + 1) && hits(x, y + need / 2 - 1));
    const okW = r.width + 0.5 >= need || (hits(x - need / 2 + 1, y) && hits(x + need / 2 - 1, y));
    if (!okH || !okW) out.push("target under " + need + "px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.className) + " " + Math.round(r.width) + "x" + Math.round(r.height));
  } else for (const c of document.querySelectorAll(".nip :is(button.u-btn, button.nip-file, button.od-file-o)")) {
    const r = c.getBoundingClientRect();
    if (r.width && r.height + 0.5 < 32) out.push("target under 32px: " + c.textContent.trim() + " " + Math.round(r.height));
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
  for (const el of scope) {
    const text = el.textContent || "";
    const kind = el.dataset.kind;
    if (text.includes("\\u00b7")) out.push("mid-dot in " + kind);
    if (/\\bNodes?\\b/.test(text)) out.push("the word Node in " + kind);
    if (/Needs you|grant broker|Sidebar page/i.test(text)) out.push("a retired word in " + kind);
    if (text.includes("NEVER_SHOWN") || [...el.querySelectorAll("input, textarea")].some((i) => i.value.includes("NEVER_SHOWN"))) out.push("a secret value drawn in " + kind);
    if (el.querySelector("table")) out.push("a table in " + kind);
    // An id the record keeps (an outward action's, a lease's) is never drawn as words.
    const raw = (el.innerText || "").match(/\\b(oac|slse)_[0-9A-Z]{26}\\b/);
    if (raw) out.push("a raw id drawn in " + kind + ": " + raw[0]);
    if (el.querySelector("[class*=dot]:not(.u-ic):not(svg)")) out.push("a status dot in " + kind);
    for (const c of [el, ...el.querySelectorAll("*")]) {
      const cs = getComputedStyle(c);
      if (/subgrid/.test(cs.gridTemplateColumns + cs.gridTemplateRows)) out.push("subgrid in " + kind + ": " + c.className);
      if (orange(cs.backgroundColor) || (cs.borderTopStyle !== "none" && parseFloat(cs.borderTopWidth) > 0 && orange(cs.borderTopColor))) out.push("orange in " + kind + ": " + c.className);
    }
    for (const n of el.querySelectorAll(".num")) if (!/tabular-nums/.test(getComputedStyle(n).fontVariantNumeric)) out.push("figures not tabular in " + kind + ": " + n.textContent.trim());
  }
  scrollTo(0, 0);
  return out;
})()`;

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await labServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/ni-p3-asks-lab/index.html`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-nip-lab-"));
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
        // The last page's shared memory let go of first, as in `openLab` (ni-p3-asks-lab.mjs): on Playwright's Chromium 151 a
        // few loads in a row fill /dev/shm. A page that has not done it in 5 s, or cannot, is left all the same.
        let timer;
        await Promise.race([b.send("HeapProfiler.collectGarbage").catch(() => {}), new Promise((r) => (timer = setTimeout(r, 5_000)))]);
        clearTimeout(timer);
        b.said.length = 0;
        await b.send("Page.navigate", { url });
        const t0 = Date.now();
        while (!(await b.run("!!window.__nipLab").catch(() => false))) {
          if (Date.now() - t0 > 30_000) throw new Error(`${name}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
          await sleep(100);
        }
        await b.run("document.fonts.ready.then(() => true)");
        await sleep(250);
        const found = await b.run(AUDIT);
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
          const box = await b.run(`(() => { const r = document.querySelector(".akv-a, .tl").getBoundingClientRect(); const x = ${phoneWide} ? 0 : Math.max(0, r.left - 16); const end = ${phoneWide} ? innerWidth : Math.min(innerWidth, r.right + 16); const last = Math.max(r.bottom, ...[...document.querySelectorAll(".nip")].map((e) => e.getBoundingClientRect().bottom)); return { x, w: end - x, h: last + scrollY + 24 }; })()`);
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
console.log(`ni-p3-asks-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
