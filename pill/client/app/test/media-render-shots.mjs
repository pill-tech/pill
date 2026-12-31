#!/usr/bin/env node
// Metered media and 3D renders' contact sheet (NI-W7; UI Quality Gate, layer 2): the thread's render cards (a pre-flight,
// a live 3D render, a working asset, a Deliverable, a failed one) with the background group opened on their rows, and the
// Deliverable Surface's banner region (a working asset's banner, a Deliverable's working-assets strip), at Desktop
// (1440x900, mouse), Tablet (834x1194 and 1194x834, finger) and Phone (390x844 and 844x390, finger), in Dark (ink) and
// Light (paper). Drawn by the lab (test/media-render-lab.mjs: the real components and the app's stylesheets, the hub
// stood in, answering as the hub does). On a phone the surface fills the screen, so its two frames are shot one at a
// time (`phone-banner-…`, `phone-strip-…`). Each frame is measured: no sideways scroll, nothing within 8px of the
// viewport's sides, nothing overflowing its card or the surface's bar slots, every control at least 44px on a finger,
// no raw id on screen. Then the presses are driven for real: Approve pressed twice fast (the second never cancels), a
// live render's Cancel to its end and its token, a working asset's card with Preview and no Promote anywhere (in the
// thread, on the surface's banner or strip: the agent promotes), and a background row that takes the focus to its card.
// Findings go to `audit.json` beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/media-render-shots.mjs [--out .qa-shots/ni-w7]

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { freePort, HOVER_FLAGS, evalInSession, throwDescribed } from "./browser.mjs";
import { APP, labServer } from "./media-render-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = resolve(APP, flag("out", ".qa-shots/ni-w7"));
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false, shots: [["thread", "desktop-1440x900"], ["surface", "desktop-surface-1440x900"]] },
  { name: "tablet", width: 834, height: 1194, finger: true, shots: [["thread", "tablet-834x1194"], ["surface", "tablet-surface-834x1194"]] },
  { name: "tablet-land", width: 1194, height: 834, finger: true, shots: [["thread", "tablet-1194x834"]] },
  { name: "phone", width: 390, height: 844, finger: true, shots: [["thread", "phone-390x844"], ["surface", "phone-banner-390x844", "banner"], ["surface", "phone-strip-390x844", "strip"]] },
  { name: "phone-land", width: 844, height: 390, finger: true, shots: [["thread", "phone-844x390"]] },
];
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await labServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/media-render-lab/index.html`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-mrl-lab-"));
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
    new Promise((res, rej) => {
      const id = ++n;
      waiting.set(id, { resolve: res, reject: rej });
      ws.send(J({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params = {}) => raw(method, params, sessionId);
  await send("Page.enable");
  await send("Runtime.enable");
  const run = (expr) => evalInSession(send, sessionId, expr).catch(throwDescribed);
  return { send, run, said, close: () => proc.kill() };
}

/** Opens one surface in one mode and waits for the lab to say it drew. */
async function open(b, surface, mode, part = "both") {
  b.said.length = 0;
  await b.send("Page.navigate", { url: `${base}?${new URLSearchParams({ surface, mode, part })}` });
  const t0 = Date.now();
  while (!(await b.run("!!window.__mrlLab").catch(() => false))) {
    if (Date.now() - t0 > 30_000) throw new Error(`${surface}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
    await sleep(100);
  }
  await b.run("document.fonts.ready.then(() => true)");
  await sleep(200);
}

// What a frame is held to: no sideways scroll, nothing kissing the viewport's edge, nothing overflowing its card or
// the surface's slots, a finger's 44px on every control, and no raw id said anywhere.
const MEASURE = `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  // A phone's surface is the whole screen (its bar and banners run edge to edge, their words on the gutter): what is
  // held off the sides there is what they hold.
  const boxes = [...document.querySelectorAll(".mrc, .mrc-list, .tray, .dlv:not([data-placement=mobile]), .dlv:not([data-placement=mobile]) .dlv-banner, .dlv[data-placement=mobile] .dlv-banner :is(button:not(.dlv-was-h), .dlv-wa-k)")];
  for (const el of boxes) {
    const r = el.getBoundingClientRect();
    if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
  }
  for (const el of document.querySelectorAll(".mrc, .mrc-h, .mrc-f, .mrc-a, .mrc-toks, .mrc-ledger, .mrc-row, .mrc-prog, .dlv-bar, .dlv-bar-slot, .dlv-banner, .dlv-wa-words, .dlv-banner-actions, .dlv-was-r, .dlv-was-a, .tray-l")) {
    if (el.scrollWidth > el.clientWidth + 1) out.push("overflow inside " + el.className + " " + el.scrollWidth + ">" + el.clientWidth);
    const r = el.getBoundingClientRect();
    const p = el.parentElement?.getBoundingClientRect();
    if (p && r.width && (r.right > p.right + 1 || r.left < p.left - 1) && !el.matches(".dlv, .mrc-list")) out.push("clipped: " + el.className);
  }
  // Every button inside a card, a banner, a strip or the tray stands inside its row.
  for (const c of document.querySelectorAll(".mrc button, .dlv-banner button, .tray button")) {
    const r = c.getBoundingClientRect();
    const host = c.closest(".mrc, .dlv-banner, .tray").getBoundingClientRect();
    if (r.width && (r.right > host.right + 1 || r.left < host.left - 1)) out.push("button out of its card: " + c.textContent.trim());
  }
  if (matchMedia("(pointer: coarse)").matches) for (const c of document.querySelectorAll(".mrc-btn, .mrc-link, .dlv-banner .dlv-btn, .dlv-was-h, .tray-h, .tray-r")) {
    const r = c.getBoundingClientRect();
    if (r.width && (r.height < 44 || r.width < 44)) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.tagName) + " " + Math.round(r.width) + "x" + Math.round(r.height));
  }
  const words = document.body.innerText;
  const raw = words.match(/\\b(rnd|del|dlv|thr|prj)_[0-9A-Z]{26}\\b/);
  if (raw) out.push("a raw id on screen: " + raw[0]);
  for (const [sel, want] of [[".mrc", 5], [".mrc-bar", 1]]) if (document.querySelector(".th") && document.querySelectorAll(sel).length < want) out.push("missing " + sel);
  return out;
})()`;

const audit = [];
let count = 0;
for (const finger of [false, true]) {
  const b = await browser(finger);
  try {
    for (const f of FRAMES.filter((x) => x.finger === finger)) {
      await b.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 1, mobile: f.finger });
      if (f.finger) await b.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const [mode, word] of MODES) {
        for (const [surface, stem, part] of f.shots) {
          await open(b, surface, mode, part);
          if (surface === "thread") {
            // The background group opened on the renders' rows, under the cards.
            await b.run(`(() => { const h = document.querySelector(".tray-h"); h?.click(); return !!h; })()`);
            await sleep(250);
          }
          const found = (await b.run(MEASURE)) ?? ["not measured"];
          if (surface === "thread") {
            const rows = await b.run(`document.querySelectorAll(".tray-l [data-tray-key]").length`);
            if (rows !== 2) found.push(`the background group holds ${rows} renders, not 2 (one running, one in Pre-flight)`);
          }
          const errors = [...b.said];
          const file = join(OUT, `${stem}-${word}.png`);
          const { contentSize } = await b.send("Page.getLayoutMetrics");
          const height = Math.min(Math.max(f.height, Math.ceil(contentSize.height)), 4000);
          const shot = await b.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: f.width, height, scale: 1 } });
          writeFileSync(file, Buffer.from(shot.data, "base64"));
          count++;
          audit.push({ file, frame: f.name, mode, surface, findings: found, errors });
          console.log(`shot: ${file}${found.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}`);
        }
      }
      // The presses, driven for real once a frame (Dark): what each sends, and what it leaves on screen.
      const presses = [];
      const check = (ok, what) => void (ok || presses.push(what));
      const until = async (expr, ms = 3000) => {
        const t0 = Date.now();
        while (Date.now() - t0 < ms) {
          if (await b.run(expr).catch(() => false)) return true;
          await sleep(100);
        }
        return false;
      };
      await open(b, "thread", "ink");
      // Approve pressed twice fast, where the pointer was: the second press never cancels what the first approved.
      await b.run(`(() => {
        const c = [...document.querySelectorAll(".mrc")].find((x) => x.dataset.kind === "preflight");
        const a = [...c.querySelectorAll("button")].find((x) => x.textContent.trim() === "Approve");
        const r = a.getBoundingClientRect();
        window.__mrlAt = [r.left + r.width / 2, r.top + r.height / 2, c.dataset.renderKey];
        a.click();
        return true;
      })()`);
      await sleep(150);
      await b.run(`(() => { const [x, y] = window.__mrlAt; const el = document.elementFromPoint(x, y)?.closest("button"); el?.click(); return true; })()`);
      await sleep(250);
      check(await b.run(`__mrl.sent.some(([n, a]) => n === "media_render.approve" && a.render === window.__mrlAt[2])`), "Approve sent no media_render.approve");
      check(await b.run(`!__mrl.sent.some(([n, a]) => n === "media_render.cancel" && a.render === window.__mrlAt[2])`), "a second press on Approve cancelled what it approved");
      check(await until(`![...document.querySelectorAll(".mrc")].some((x) => x.dataset.kind === "preflight")`), "the pre-flight card stayed after Approve");
      // A live render cancelled: it ends, and says its provider run may finish.
      check(await b.run(`(() => { const c = [...document.querySelectorAll(".mrc")].find((x) => x.dataset.kind === "live" && x.querySelector(".mrc-bar[aria-valuenow]")); if (!c) return false; window.__mrlLive = c.dataset.renderKey; [...c.querySelectorAll("button")].find((x) => x.textContent.trim() === "Cancel").click(); return true; })()`), "no live render with progress to cancel (did the second Approve press land on it?)");
      check(await b.run(`__mrl.sent.some(([n, a]) => n === "media_render.cancel" && a.render === window.__mrlLive)`), "Cancel sent no media_render.cancel");
      check(await until(`(() => { const c = document.querySelector('[data-render-key="' + window.__mrlLive + '"]'); return c?.dataset.state === "canceled" && /Tracking stopped · provider run may finish/.test(c.textContent); })()`), "a cancelled live render did not end Canceled with its token");
      // A working asset's card: Preview, and no Promote anywhere in the thread (the agent promotes, `deliverable_promote`).
      check(await b.run(`(() => { const c = [...document.querySelectorAll(".mrc")].find((x) => x.dataset.kind === "asset"); return !!c && [...c.querySelectorAll("button")].some((x) => x.textContent.trim() === "Preview"); })()`), "no working asset's card with Preview");
      check(await b.run(`![...document.querySelectorAll("button")].some((x) => /Promote/.test(x.textContent) || /Promote/.test(x.getAttribute("aria-label") ?? ""))`), "a Promote button in the thread");
      await b.run(`(() => { if (!document.querySelector(".tray-l [data-tray-key]")) document.querySelector(".tray-h")?.click(); return true; })()`);
      await sleep(250);
      const rows = await b.run(`document.querySelectorAll(".tray-l [data-tray-key]").length`);
      if (rows > 0) {
        await b.run(`(() => { const r = [...document.querySelectorAll(".tray-r")][0]; r?.click(); return !!r; })()`);
        await sleep(400);
        check(await b.run(`document.activeElement?.classList.contains("mrc") && document.activeElement.dataset.renderKey === document.querySelector("[data-focused]").dataset.focused`), "a background row did not take the focus to its card itself");
      }
      for (const part of f.name === "phone" ? ["banner", "strip"] : ["both"]) {
        await open(b, "surface", "ink", part);
        if (part !== "strip") check(await b.run(`!!document.querySelector(".dlv-wa") && /Working asset/.test(document.querySelector(".dlv-wa").textContent)`), "the surface's working-asset banner is missing");
        check(await b.run(`![...document.querySelectorAll(".dlv-wa button, .dlv-was button")].some((x) => /Promote/.test(x.textContent) || /Promote/.test(x.getAttribute("aria-label") ?? ""))`), "a Promote button on the surface's banner or strip");
        check(await b.run(`!__mrl.sent.some(([n]) => n === "deliverable.promote")`), "the app sent deliverable.promote (only the agent promotes)");
        if (part !== "banner") check(await b.run(`document.querySelectorAll(".dlv-was-r").length === 2`), "the strip does not list the Deliverable's two working assets");
      }
      audit.push({ file: null, frame: f.name, mode: "ink", surface: "presses", findings: presses, errors: [...b.said] });
      console.log(`presses ${f.name}: ${presses.length ? presses.join("; ") : "ok"}`);
    }
  } finally {
    b.close();
  }
}
await server.close();
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
const bad = audit.filter((a) => a.findings.length || a.errors.length);
console.log(`media-render-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
