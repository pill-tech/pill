// A headless Chrome spoken to over its own debugging protocol (CDP), on a raw
// WebSocket: the same way client/app/test/browser.mjs and layout-lint.mjs do
// it. No browser-automation library is imported or installed, ever.
//
// The browser is found from the environment first (PILL_CHROME_BIN, PILL_CHROME,
// CHROME, CHROME_PATH), then on the PATH, then at the usual install places of
// Chrome, Chromium and chrome-headless-shell on Linux, macOS and Windows.

import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { evalInSession } from "../../client/app/test/eval-in-session.mjs";

const PATH_NAMES = ["chrome-headless-shell", "google-chrome-stable", "google-chrome", "chromium", "chromium-browser", "chrome"];

/** Where Chrome, Chromium and the headless shell are installed by default, per platform. */
export function systemChromePaths(platform = process.platform, env = process.env) {
  if (platform === "darwin") {
    const apps = ["Google Chrome.app/Contents/MacOS/Google Chrome", "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing", "Chromium.app/Contents/MacOS/Chromium"];
    return [...apps.map((a) => join("/Applications", a)), ...(env.HOME ? apps.map((a) => join(env.HOME, "Applications", a)) : [])];
  }
  if (platform === "win32") {
    const roots = [env.PROGRAMFILES, env["PROGRAMFILES(X86)"], env.LOCALAPPDATA].filter(Boolean);
    return roots.flatMap((r) => [join(r, "Google", "Chrome", "Application", "chrome.exe"), join(r, "Chromium", "Application", "chrome.exe")]);
  }
  return ["/usr/bin/chrome-headless-shell", "/usr/bin/google-chrome-stable", "/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser", "/snap/bin/chromium", "/opt/google/chrome/chrome"];
}

/** A file there (not a folder); a path that's missing or can't be read is not one. */
export function isFile(path) {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

/**
 * The browser to start: PILL_CHROME_BIN, PILL_CHROME, CHROME, CHROME_PATH, then
 * the PATH (`PATH_NAMES` in order, in each folder), then `systemChromePaths`.
 * Only files count: a folder at any of them is passed over.
 */
export function findChrome(env = process.env, platform = process.platform, exists = isFile) {
  for (const v of [env.PILL_CHROME_BIN, env.PILL_CHROME, env.CHROME, env.CHROME_PATH]) if (v && exists(v)) return v;
  const ext = platform === "win32" ? [".exe"] : [""];
  for (const dir of String(env.PATH ?? "").split(platform === "win32" ? ";" : ":").filter(Boolean)) {
    for (const name of PATH_NAMES) for (const e of ext) if (exists(join(dir, name + e))) return join(dir, name + e);
  }
  for (const p of systemChromePaths(platform, env)) if (exists(p)) return p;
  return null;
}

/** How long one CDP call may take before it is given up (PILL_E2E_CDP_TIMEOUT_MS overrides). */
export const CDP_TIMEOUT_MS = Number(process.env.PILL_E2E_CDP_TIMEOUT_MS ?? 30_000);

const SOCKET_CLOSED = "the browser closed its debugging socket";

/** The CDP client over one WebSocket (or anything with send/onmessage/onclose: the tests hand it a fake). */
export class Cdp {
  constructor(ws, { timeoutMs = CDP_TIMEOUT_MS } = {}) {
    this.ws = ws;
    this.n = 0;
    this.timeoutMs = timeoutMs;
    this.waiting = new Map();
    this.listeners = new Set();
    // Kept from the close itself: a socket that has closed drops what it is sent without a word.
    this.closed = false;
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data));
      if (m.id !== undefined) {
        const w = this.waiting.get(m.id);
        if (!w) return;
        this.waiting.delete(m.id);
        clearTimeout(w.timer);
        m.error ? w.reject(new Error(`${w.method}: ${m.error.message}`)) : w.resolve(m.result);
      } else {
        for (const l of this.listeners) l(m);
      }
    };
    ws.onclose = () => {
      this.closed = true;
      for (const w of this.waiting.values()) {
        clearTimeout(w.timer);
        w.reject(new Error(SOCKET_CLOSED));
      }
      this.waiting.clear();
    };
  }
  /** One call; rejects after `timeoutMs` (default the client's) if the browser never answers, at once if its socket has closed. */
  send(method, params = {}, sessionId, { timeoutMs = this.timeoutMs } = {}) {
    if (this.closed) return Promise.reject(new Error(SOCKET_CLOSED));
    return new Promise((resolve, reject) => {
      const id = ++this.n;
      const timer = setTimeout(() => {
        if (!this.waiting.delete(id)) return;
        reject(new Error(`${method}: no answer from the browser in ${timeoutMs} ms`));
      }, timeoutMs);
      this.waiting.set(id, { resolve, reject, method, timer });
      try {
        this.ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
      } catch (e) {
        clearTimeout(timer);
        this.waiting.delete(id);
        reject(e);
      }
    });
  }
  on(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }
}

/** Script put in every page before its own: long tasks and frames, counted. */
const PERF_PROBE = `(() => {
  if (window.__e2e) return;
  const e = (window.__e2e = { longTasks: [], frames: [], inputs: [] });
  try {
    new PerformanceObserver((l) => { for (const t of l.getEntries()) e.longTasks.push({ start: t.startTime, ms: t.duration }); }).observe({ type: "longtask", buffered: true });
  } catch {}
  try {
    new PerformanceObserver((l) => { for (const t of l.getEntries()) e.inputs.push({ name: t.name, ms: t.duration, processing: t.processingEnd - t.processingStart, delay: t.processingStart - t.startTime }); }).observe({ type: "event", buffered: true, durationThreshold: 16 });
  } catch {}
})()`;

/**
 * Put in every page before its own: the app exposes its debug hooks
 * (`window.__pill`: go, marks, openSystem...) in a shipped build only when a
 * test harness sets `__PILL_TEST__` before it loads (client/app/src/main.tsx).
 */
export const TEST_HOOKS = "globalThis.__PILL_TEST__ = true;";

export class Page {
  constructor(cdp, sessionId, targetId) {
    this.cdp = cdp;
    this.sessionId = sessionId;
    this.targetId = targetId;
    this.width = 1440;
    this.height = 900;
  }
  send(method, params = {}, opts) {
    return this.cdp.send(method, params, this.sessionId, opts);
  }
  async init() {
    await this.send("Page.enable");
    await this.send("Runtime.enable");
    await this.send("Performance.enable", { timeDomain: "timeTicks" }).catch(() => {});
    await this.send("Page.addScriptToEvaluateOnNewDocument", { source: TEST_HOOKS });
    await this.send("Page.addScriptToEvaluateOnNewDocument", { source: PERF_PROBE });
  }
  async setViewport(width, height, { mobile = width <= 600, scale = 2 } = {}) {
    this.width = width;
    this.height = height;
    await this.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile });
  }
  /** light | dark, for prefers-color-scheme. The app's own Ink/Paper mode is its `?mode=` and `data-mode`. */
  async setTheme(theme) {
    await this.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme === "light" ? "light" : "dark" }] });
  }
  async navigate(url, { waitMs = 30_000 } = {}) {
    const loaded = new Promise((res) => {
      const off = this.cdp.on((m) => {
        if (m.sessionId === this.sessionId && m.method === "Page.loadEventFired") {
          off();
          res(true);
        }
      });
      setTimeout(() => {
        off();
        res(false);
      }, waitMs);
    });
    const r = await this.send("Page.navigate", { url });
    if (r.errorText) throw new Error(`navigate ${url}: ${r.errorText}`);
    return loaded;
  }
  /**
   * Evaluates in the page, a promise's value once it settles: held from the page and asked after every `pollMs`, never
   * awaited over CDP, which lets the GC take it. `timeoutMs` bounds the whole wait, and is Chrome's own limit on the
   * script too, so a loop that never ends is stopped in the page as well as given up here.
   */
  run(expression, { timeoutMs = this.cdp.timeoutMs, pollMs } = {}) {
    const send = (method, params) => this.send(method, method === "Runtime.evaluate" ? { ...params, timeout: timeoutMs } : params, { timeoutMs: timeoutMs + 2_000 });
    return evalInSession(send, this.sessionId, expression, { timeoutMs, pollMs });
  }
  async until(expression, ms = 15_000, every = 50) {
    const end = Date.now() + ms;
    for (;;) {
      const v = await this.run(expression).catch((e) => {
        // No page left to come right.
        if (this.cdp.closed) throw e;
        return null;
      });
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time (${ms} ms): ${expression.slice(0, 200)}`);
      await new Promise((r) => setTimeout(r, every));
    }
  }
  /** A longer evaluation (frame loops, many switches): a minute and more, asked after seldom, as each look takes the page's time. */
  runLong(expression, timeoutMs = Math.max(120_000, this.cdp.timeoutMs)) {
    return this.run(expression, { timeoutMs, pollMs: 100 });
  }
  /** A PNG; the whole page when `fullPage`. */
  async screenshot(path, { fullPage = false } = {}) {
    const params = { format: "png" };
    if (fullPage) {
      const m = await this.send("Page.getLayoutMetrics");
      const size = m.cssContentSize ?? m.contentSize;
      params.captureBeyondViewport = true;
      params.clip = { x: 0, y: 0, width: Math.ceil(size.width), height: Math.min(Math.ceil(size.height), 16_384), scale: 1 };
    }
    const g = await this.send("Page.captureScreenshot", params);
    const buf = Buffer.from(g.data, "base64");
    if (path) writeFileSync(path, buf);
    return buf;
  }
  /** Chrome's own counters: JS heap, DOM nodes, layouts, script time. */
  async metrics() {
    const { metrics } = await this.send("Performance.getMetrics");
    const m = Object.fromEntries(metrics.map((x) => [x.name, x.value]));
    return {
      jsHeapUsedMB: +((m.JSHeapUsedSize ?? 0) / 1048576).toFixed(2),
      jsHeapTotalMB: +((m.JSHeapTotalSize ?? 0) / 1048576).toFixed(2),
      domNodes: m.Nodes ?? null,
      documents: m.Documents ?? null,
      layoutCount: m.LayoutCount ?? null,
      recalcStyleCount: m.RecalcStyleCount ?? null,
      scriptDurationS: m.ScriptDuration ?? null,
      taskDurationS: m.TaskDuration ?? null,
    };
  }
  /** What the probe has gathered since the page loaded (or since `resetPerf`). */
  async perf() {
    return this.run(`(() => { const e = window.__e2e || { longTasks: [], inputs: [] }; return { longTasks: e.longTasks.slice(), inputs: e.inputs.slice(), domNodes: document.getElementsByTagName('*').length }; })()`);
  }
  async resetPerf() {
    await this.run(`(() => { if (window.__e2e) { window.__e2e.longTasks.length = 0; window.__e2e.inputs.length = 0; } return true; })()`);
  }
  /** Frame times (ms) over `frames` animation frames while `stepExpr` runs each frame. */
  async frameTimes(stepExpr, frames = 120) {
    return this.runLong(`(async () => {
      const out = []; let last = performance.now();
      for (let i = 0; i < ${frames}; i++) {
        ${stepExpr};
        await new Promise((r) => requestAnimationFrame(r));
        const now = performance.now(); out.push(now - last); last = now;
      }
      return out;
    })()`);
  }
  async close() {
    await this.cdp.send("Target.closeTarget", { targetId: this.targetId }).catch(() => {});
  }
}

// Every browser still open, killed once when the process exits: one listener for all of them.
const openBrowsers = new Set();
let exitHooked = false;
function trackBrowser(kill) {
  openBrowsers.add(kill);
  if (!exitHooked) {
    exitHooked = true;
    process.on("exit", () => {
      for (const k of openBrowsers) k();
    });
  }
  return () => openBrowsers.delete(kill);
}
export const openBrowserCount = () => openBrowsers.size;

/**
 * Starts the browser. `chrome` defaults to findChrome(); its profile goes in
 * `tmp` (the run passes the sandbox's tmp, so it goes with the sandbox).
 * @returns {Promise<{ chrome: string, newPage: (opts?: {width?: number, height?: number}) => Promise<Page>, close: () => Promise<void>, version: () => Promise<any> }>}
 */
export async function launchChrome({ chrome = findChrome(), width = 1440, height = 900, env = process.env, tmp = tmpdir() } = {}) {
  if (!chrome) throw new Error("no headless Chrome: set PILL_CHROME_BIN (or PILL_CHROME, CHROME, CHROME_PATH) to Chrome, Chromium or chrome-headless-shell");
  const profile = mkdtempSync(join(tmp, "pill-e2e-chrome-"));
  const args = [
    "--headless",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-sync",
    "--metrics-recording-only",
    `--window-size=${width},${height}`,
    ...(env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]),
    "about:blank",
  ];
  const browser = spawn(chrome, args, { stdio: ["ignore", "ignore", "pipe"], detached: true });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    const t = setTimeout(() => rej(new Error(`the browser did not open its debugging port in 30 s: ${text.slice(-800)}`)), 30_000);
    browser.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) {
        clearTimeout(t);
        res(m[1]);
      }
    });
    browser.on("exit", (c) => {
      clearTimeout(t);
      rej(new Error(`the browser stopped (${c}): ${text.slice(-800)}`));
    });
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = () => rej(new Error("could not open the browser's debugging socket"));
  });
  const cdp = new Cdp(ws);
  const kill = () => {
    try {
      process.kill(-browser.pid, "SIGKILL");
    } catch {
      try {
        browser.kill("SIGKILL");
      } catch {}
    }
  };
  const untrack = trackBrowser(kill);
  return {
    chrome,
    cdp,
    async version() {
      return cdp.send("Browser.getVersion");
    },
    async newPage({ width: w = width, height: h = height } = {}) {
      const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
      const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
      const page = new Page(cdp, sessionId, targetId);
      await page.init();
      await page.setViewport(w, h);
      return page;
    },
    async close() {
      try {
        ws.close();
      } catch {}
      kill();
      untrack();
      await new Promise((r) => setTimeout(r, 200));
      rmSync(profile, { recursive: true, force: true });
    },
  };
}
