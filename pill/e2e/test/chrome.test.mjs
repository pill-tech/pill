// The app's debug hooks (window.__pill) exist in a built app only when the page
// sets __PILL_TEST__ before it loads: every page the harness opens does.

import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { Cdp, findChrome, isFile, Page, systemChromePaths, TEST_HOOKS } from "../lib/chrome.mjs";

test("Page.init sets __PILL_TEST__ before the app's own scripts run", async () => {
  const sent = [];
  const page = new Page({ send: async (method, params, sessionId) => (sent.push({ method, params, sessionId }), {}) }, "s1", "t1");
  await page.init();
  const scripts = sent.filter((c) => c.method === "Page.addScriptToEvaluateOnNewDocument").map((c) => c.params.source);
  assert.ok(scripts.includes(TEST_HOOKS), "the test-hooks script is added on every new document");
  assert.ok(sent.findIndex((c) => c.method === "Page.enable") < sent.findIndex((c) => c.params?.source === TEST_HOOKS));
  assert.ok(sent.every((c) => c.sessionId === "s1"));
  const g = {};
  new Function("globalThis", TEST_HOOKS)(g);
  assert.equal(g.__PILL_TEST__, true);
});

// findChrome: the environment, then the PATH, then the usual install places, and only files count.

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), "pill-e2e-find-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = (...parts) => {
    const at = join(dir, ...parts);
    mkdirSync(join(at, ".."), { recursive: true });
    writeFileSync(at, "");
    return at;
  };
  const folder = (...parts) => {
    const at = join(dir, ...parts);
    mkdirSync(at, { recursive: true });
    return at;
  };
  return { dir, file, folder };
}

test("isFile: a file is one, a folder or a missing path is not", (t) => {
  const s = scratch(t);
  assert.equal(isFile(s.file("chrome")), true);
  assert.equal(isFile(s.folder("app")), false);
  assert.equal(isFile(join(s.dir, "missing")), false);
});

test("findChrome takes PILL_CHROME_BIN, then PILL_CHROME, then CHROME, then CHROME_PATH", (t) => {
  const s = scratch(t);
  const env = { PILL_CHROME_BIN: s.file("a"), PILL_CHROME: s.file("b"), CHROME: s.file("c"), CHROME_PATH: s.file("d"), PATH: "" };
  assert.equal(findChrome(env, "linux", isFile), env.PILL_CHROME_BIN);
  assert.equal(findChrome({ ...env, PILL_CHROME_BIN: "" }, "linux", isFile), env.PILL_CHROME);
  assert.equal(findChrome({ ...env, PILL_CHROME_BIN: "", PILL_CHROME: undefined }, "linux", isFile), env.CHROME);
  assert.equal(findChrome({ CHROME_PATH: env.CHROME_PATH, PATH: "" }, "linux", isFile), env.CHROME_PATH);
});

test("findChrome passes over a folder or a missing path in the environment", (t) => {
  const s = scratch(t);
  const chrome = s.file("chrome");
  assert.equal(findChrome({ PILL_CHROME_BIN: s.folder("Chrome.app"), PILL_CHROME: join(s.dir, "gone"), CHROME: chrome, PATH: "" }, "linux", isFile), chrome);
});

test("findChrome: the environment before the PATH, the PATH before the install places", (t) => {
  const s = scratch(t);
  const onPath = s.file("bin", "chromium");
  const env = s.file("env-chrome");
  assert.equal(findChrome({ CHROME_PATH: env, PATH: join(s.dir, "bin") }, "linux", isFile), env);
  const installed = systemChromePaths("linux", {})[0];
  const exists = (p) => p === onPath || p === installed;
  assert.equal(findChrome({ PATH: join(s.dir, "bin") }, "linux", exists), onPath);
});

test("findChrome on the PATH: folders in order, names in order within one, folders named like Chrome passed over", (t) => {
  const s = scratch(t);
  const first = join(s.dir, "first");
  const second = join(s.dir, "second");
  s.folder("first", "chrome-headless-shell");
  const chromium = s.file("first", "chromium");
  s.file("second", "google-chrome");
  assert.equal(findChrome({ PATH: [first, second].join(":") }, "linux", isFile), chromium);
  const stable = s.file("first", "google-chrome-stable");
  assert.equal(findChrome({ PATH: [first, second].join(":") }, "linux", isFile), stable);
  assert.equal(findChrome({ PATH: [second, first].join(":") }, "linux", isFile), join(second, "google-chrome"));
});

test("findChrome falls back to the usual install places, or finds nothing", () => {
  const installed = systemChromePaths("linux", {});
  const last = installed[installed.length - 1];
  assert.equal(findChrome({ PATH: "" }, "linux", (p) => p === last), last);
  assert.equal(findChrome({ PATH: "" }, "linux", () => false), null);
  const mac = systemChromePaths("darwin", { HOME: "/Users/someone" });
  assert.equal(findChrome({ HOME: "/Users/someone", PATH: "" }, "darwin", (p) => p === mac[mac.length - 1]), mac[mac.length - 1]);
});

// Page.run over a stand-in socket: a promise held from the page and asked after, and the socket closing under it.

/** A socket whose page answers each evaluate with `answer(params)`, and each hold with a handle. `readyState` is not there, as it need not be. */
function fakeSocket(answer) {
  const ws = { sent: [] };
  ws.send = (text) => {
    const m = JSON.parse(text);
    ws.sent.push(m);
    const result = m.method === "Runtime.evaluate" ? answer(m.params) : m.method === "Runtime.callFunctionOn" ? { result: { type: "string", value: "token:1" } } : {};
    if (result) setImmediate(() => ws.onmessage({ data: JSON.stringify({ id: m.id, result }) }));
  };
  return ws;
}
const promise = { result: { type: "object", subtype: "promise", objectId: "o1" } };
const value = (v) => ({ result: { type: typeof v, value: v } });
const polls = (ws) => ws.sent.filter((m) => m.params.expression?.includes("__pillEval"));
const timers = () => process.getActiveResourcesInfo().filter((r) => r === "Timeout").length;

test("Page.run: a promise is held and asked after, never awaited over CDP, and every evaluate has the page's own limit", async () => {
  let asked = 0;
  const ws = fakeSocket(({ expression }) => (expression === "soon()" ? promise : value(++asked < 3 ? 0 : asked === 3 ? 1 : "done")));
  const cdp = new Cdp(ws, { timeoutMs: 5_000 });
  const before = timers();
  assert.equal(await new Page(cdp, "s1", "t1").run("soon()", { pollMs: 1 }), "done");
  const evaluates = ws.sent.filter((m) => m.method === "Runtime.evaluate");
  assert.equal(evaluates.length, 5, "the expression, three looks, the take");
  assert.ok(evaluates.every((m) => m.params.awaitPromise === false && m.params.timeout === 5_000 && m.sessionId === "s1"));
  await new Promise((r) => setImmediate(r));
  assert.equal(cdp.waiting.size, 0);
  assert.equal(timers(), before, "no timer left");
});

test("Page.run: the page's exception is thrown with its details, and a promise that never settles ends at timeoutMs", async () => {
  const exceptionDetails = { exceptionId: 1, text: "Uncaught", exception: { description: "TypeError: nope" } };
  const threw = new Page(new Cdp(fakeSocket(() => ({ result: {}, exceptionDetails })), { timeoutMs: 5_000 }), "s1", "t1");
  await assert.rejects(threw.run("bad()"), (e) => e.message === JSON.stringify(exceptionDetails) && e.exceptionDetails.text === "Uncaught");
  const ws = fakeSocket(({ expression }) => (expression === "never()" ? promise : value(0)));
  await assert.rejects(new Page(new Cdp(ws), "s1", "t1").run("never()", { timeoutMs: 40, pollMs: 5 }), /^Error: timed out after 40ms\n {2}while running: never\(\)/);
  assert.match(ws.sent.at(-1).params.expression, /held\.delete\(id\); return true;/, "and is let go");
  await new Promise((r) => setTimeout(r, 5));
});

test("the socket closing between two looks at a promise fails the wait at once, saying so, with nothing left waiting", async () => {
  const ws = fakeSocket(({ expression }) => (expression === "never()" ? promise : value(0)));
  const cdp = new Cdp(ws);
  const page = new Page(cdp, "s1", "t1");
  const before = timers();
  const at = Date.now();
  const wait = page.run("never()", { pollMs: 50 }).catch((e) => e);
  while (!polls(ws).length || cdp.waiting.size) await new Promise((r) => setTimeout(r, 1));
  // Nothing in flight for the close to reject, and what a closed socket is sent goes nowhere.
  ws.send = (text) => void ws.sent.push(JSON.parse(text));
  const sent = ws.sent.length;
  ws.onclose();
  const e = await wait;
  assert.match(e.message, /^the browser closed its debugging socket\n {2}while running: never\(\)$/);
  assert.ok(Date.now() - at < 2_000, "not at the 30 s deadline");
  assert.equal(ws.sent.length, sent, "nothing sent to a closed socket");
  assert.equal(cdp.waiting.size, 0);
  assert.equal(timers(), before, "no timer to keep Node up");
  await assert.rejects(cdp.send("Browser.getVersion"), /^Error: the browser closed its debugging socket$/);
  await assert.rejects(page.until("ready()", 30_000), /the browser closed its debugging socket/);
  assert.ok(Date.now() - at < 2_000, "until does not wait for a page that is gone");
});
