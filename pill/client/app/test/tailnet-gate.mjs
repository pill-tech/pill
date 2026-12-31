// The demo's gate (the sign-in page, no hub held) in a Chrome of its own, with an https stand-in origin
// (`https://pill.test`, proxied to the demo through the browser's Fetch domain) so a page that refuses plain http
// (mixed content) can be met: for the tailnet pictures (`tailnet-loading-shots.mjs`) and their test
// (`tailnet-loading.test.mjs`).

import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseAppPort, evalInSession } from "./browser.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
export const wait = (ms = 400) => new Promise((r) => setTimeout(r, ms));
export const J = JSON.stringify;
/** The hub's tailnet address, as a person types it. */
export const TAIL = "100.64.0.10:7420";
/** A hub's key, as a direct pairing link names it. */
export const KEY = "hpk_0123456789abcdef0123";
/** The https stand-in origin. */
export const SECURE = "https://pill.test";

/**
 * Stand-ins put in each page before it runs, by its query: `stall` (no fetch ever answers: the page waits), `waitpair`
 * (the hub's `/pill.json` answers and the pairing line says the hub waits on an approval), `stallpair` (the page's ask
 * for a pairing link never reaches the worker).
 */
export const STANDINS = `(() => {
  const q = new URLSearchParams(location.search);
  if (q.has("stall")) window.fetch = () => new Promise(() => {});
  if (q.has("waitpair")) {
    window.fetch = async () => new Response(JSON.stringify({ url: "/" }), { status: 200, headers: { "content-type": "application/json" } });
    const frame = (body) => { const j = new TextEncoder().encode(JSON.stringify(body)); const o = new Uint8Array(j.length + 2); o[0] = 1; o.set(j, 2); return o.buffer; };
    window.WebSocket = class { constructor() { this.binaryType = "arraybuffer"; setTimeout(() => this.onopen?.(), 30); }
      send() { setTimeout(() => this.onmessage?.({ data: frame({ t: "pair_waiting", request: "prq_demo", expires_at: Date.now() + 900000 }) }), 60); }
      close() {} };
  }
  const held = [q.has("stallpair") && "device.pair_link", q.has("stalljoin") && "node.join_token"].filter(Boolean);
  if (held.length) {
    const pm = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (m, ...rest) { try { const t = JSON.stringify(m); if (held.some((h) => t.includes(h))) return; } catch {} return pm.call(this, m, ...rest); };
  }
})();`;

/** Types into an input as a person does (the browser's own key input, so every handler sees it) and submits its form. */
export async function typeAndSubmit(app, selector, text) {
  await app.run(`(() => { const i = document.querySelector(${J(selector)}); i.focus(); i.select?.(); return true; })()`);
  await app.send("Input.insertText", { text });
  await wait(150);
  await app.run(`(document.querySelector(${J(selector)}).form.requestSubmit(), true)`);
}

/** A Chrome of this script's own on the demo's gate (no hub held), with the https stand-in origin proxied to it. */
export async function gate(width, height) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const dir = await mkdtemp(join(tmpdir(), "pill-tail-"));
  // Port 0: the demo binds a free one and says which (as `openApp` does), so suites side by side never collide.
  const demo = spawn(process.execPath, [resolve(here, "../demo/run.mjs"), "--port", "0", "--dir", dir, "--gate"], { stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  let said = "";
  const port = await new Promise((res, rej) => {
    demo.stdout.on("data", (d) => {
      log += d;
      said += d;
      const bound = parseAppPort(said);
      if (bound) res(bound);
    });
    demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
  });
  const profile = await mkdtemp(join(tmpdir(), "pill-tail-chrome-"));
  const browser = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", `--window-size=${width},${height}`, "--force-device-scale-factor=2", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let t = "";
    browser.stderr.on("data", (d) => ((t += d), t.match(/DevTools listening on (ws:\/\/\S+)/) && res(t.match(/DevTools listening on (ws:\/\/\S+)/)[1])));
    browser.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  let session = "";
  const send = (method, params = {}, s = session) =>
    new Promise((res, rej) => {
      const id = ++n;
      waiting.set(id, { res, rej });
      ws.send(JSON.stringify({ id, method, params, ...(s ? { sessionId: s } : {}) }));
    });
  // The https stand-in: every request to it answered from the demo's own address, as it answered it.
  const proxy = async ({ requestId, request }) => {
    const u = new URL(request.url);
    try {
      const r = await fetch(`http://127.0.0.1:${port}${u.pathname}${u.search}`, { method: request.method, headers: { ...request.headers, host: `127.0.0.1:${port}` } });
      const body = Buffer.from(await r.arrayBuffer()).toString("base64");
      const headers = [...r.headers].filter(([k]) => !/^(content-encoding|content-length|transfer-encoding)$/i.test(k)).map(([name, value]) => ({ name, value }));
      await send("Fetch.fulfillRequest", { requestId, responseCode: r.status, responseHeaders: headers, body });
    } catch {
      await send("Fetch.failRequest", { requestId, errorReason: "Failed" }).catch(() => {});
    }
  };
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Fetch.requestPaused") return void proxy(m.params);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.rej(new Error(m.error.message)) : w.res(m.result);
  };
  const { targetId } = await send("Target.createTarget", { url: "about:blank" }, "");
  ({ sessionId: session } = await send("Target.attachToTarget", { targetId, flatten: true }, ""));
  await send("Page.enable");
  await send("Page.addScriptToEvaluateOnNewDocument", { source: `globalThis.__PILL_TEST__ = true;${STANDINS}` });
  await send("Fetch.enable", { patterns: [{ urlPattern: `${SECURE}/*`, requestStage: "Request" }] });
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, session, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await wait(50);
    }
  };
  const shot = async (path) => writeFileSync(path, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  return {
    send,
    run,
    until,
    shot,
    origin: `http://127.0.0.1:${port}`,
    async close() {
      ws.close();
      browser.kill("SIGKILL");
      demo.kill("SIGTERM");
      await wait(300);
      await rm(profile, { recursive: true, force: true }).catch(() => {});
      await rm(dir, { recursive: true, force: true }).catch(() => {});
    },
  };
}
