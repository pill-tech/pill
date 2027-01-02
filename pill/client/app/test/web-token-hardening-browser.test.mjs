// A browser that keeps no token of its hub, in Chrome against the real hub that serves it (`web_token_hardening`;
// `shell/deviceAuth.ts`, `crates/hub/src/device_auth.rs`): paired and signed in before, reloaded, in two tabs, over a
// hub that starts again, one with the feature turned off, signed out here and from elsewhere; and on another origin
// through the real pill.link relay, where it proves its key; over https, and over plain http from another machine's
// address, where a browser keeps no keys. Whatever a script of the page could read is read, and the
// device's token looked for in it.
//
// Not here: a hub and app of an earlier release, which take no part in any of this. What such an app reads is
// `device-auth.test.mjs`'s; the two together are tried with their own builds before this leaves `hidden`.
//
// Needs dist/ and the release builds of `pill-hub` and `pill-link`, as the other tests here do.

import { after, before, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { connect, createServer as createTcp } from "node:net";
import { networkInterfaces, tmpdir } from "node:os";
import { dirname, extname, join, resolve, sep } from "node:path";
import { createServer as createTls } from "node:tls";
import { fileURLToPath } from "node:url";
import { findChrome, launchChrome } from "../../../e2e/lib/chrome.mjs";
import { makeTestTls } from "../../../e2e/sandbox-provider-suite/lib/testtls.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const BIN = resolve(here, "../../../target/release");
const DIST = resolve(here, "../dist");
const J = JSON.stringify;
const FEATURE = "web_token_hardening";

/** The minute a browser signed in before is waited on (`HARDEN_AFTER_MS`), made a moment; every other wait as it is. */
const SOONER = `(() => { const real = window.setTimeout; window.setTimeout = (f, ms, ...a) => real(f, ms > 50000 && ms <= 60000 ? 300 : ms, ...a); })();`;

const clean = (extra = {}) => ({ ...Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith("PILL_"))), ...extra });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(ok, what, ms = 30_000) {
  for (const end = Date.now() + ms; !(await ok()); await wait(50)) if (Date.now() > end) throw new Error(`not in time: ${what}`);
}

const dir = mkdtempSync(join(tmpdir(), "pill-token-"));
const data = join(dir, "hub");
let hub = null;
let hubLog = "";
let port = 0;
let chrome = null;
const stops = [];

async function startHub(features = FEATURE) {
  rmSync(join(data, "clients.addr"), { force: true });
  hubLog = "";
  hub = spawn(join(BIN, "pill-hub"), ["run"], {
    env: clean({ PILL_HUB_DATA: data, PILL_HUB_NODES: "127.0.0.1:0", PILL_HUB_GATEWAY: "off", PILL_HUB_HARNESSES: "off", PILL_HUB_LOCAL_NODE: "off", PILL_HUB_CLIENTS: `127.0.0.1:${port}`, PILL_HUB_RELEASE_CHECK_MS: "0", PILL_HUB_DEMO_SEATS: "1", PILL_HUB_TAILSCALE_URL: "off", PILL_HUB_APP: DIST, PILL_HUB_FEATURES: features }),
    stdio: ["ignore", "ignore", "pipe"],
  });
  hub.stderr.on("data", (d) => (hubLog += d));
  const at = join(data, "clients.addr");
  await until(() => existsSync(at) && readFileSync(at, "utf8").trim() && existsSync(join(data, "hub.sock")), "the hub listening").catch((e) => {
    throw new Error(`${e.message}\n${hubLog.slice(-3000)}`);
  });
  port = Number(readFileSync(at, "utf8").trim().split(":").at(-1));
}
async function stopHub() {
  const ended = new Promise((r) => hub.on("exit", r));
  hub.kill("SIGTERM");
  await ended;
  hub = null;
}
const cli = (...args) => JSON.parse(execFileSync(join(BIN, "pill-hub"), [...args, "--data", data], { env: clean(), maxBuffer: 1 << 28 }).toString());
const cmd = (name, args) => {
  const answer = cli("cmd", name, J(args));
  assert.equal(answer.ok, true, `${name}: ${J(answer)}`);
  return answer.result.output;
};
const rows = (kind) => cli("get", "rows", J({ kind })).result.map((r) => r.row);
const origin = () => `http://localhost:${port}`;

const UP = `typeof __pill !== 'undefined' && __pill.the()?.status.line === 'open' && __pill.the().status.caughtUp`;
const SIGNED_OUT = `!!document.querySelector('.gate form input')`;
const AUTH = `JSON.parse(localStorage.getItem('pill.hub') ?? 'null')?.auth ?? null`;

/**
 * Everything a script of the page reads: its storages, its cookies, and every database, what a key says of itself in
 * place of the key. Bytes are read as text, so a token written in any of it is found.
 */
const READABLE = `(async () => {
  const text = (v) => typeof CryptoKey !== 'undefined' && v instanceof CryptoKey ? 'key:' + v.type + ':' + v.extractable : v instanceof ArrayBuffer ? String.fromCharCode(...new Uint8Array(v)) : ArrayBuffer.isView(v) ? String.fromCharCode(...new Uint8Array(v.buffer)) : v && typeof v === 'object' ? Object.entries(v).map(([k, x]) => k + '=' + text(x)).join(';') : String(v);
  const out = [JSON.stringify({ ...localStorage }), JSON.stringify({ ...sessionStorage }), document.cookie];
  for (const { name } of await indexedDB.databases()) {
    const db = await new Promise((r, j) => { const o = indexedDB.open(name); o.onsuccess = () => r(o.result); o.onerror = () => j(o.error); });
    for (const s of db.objectStoreNames) out.push(name + '/' + s + ': ' + text(await new Promise((r) => { const g = db.transaction(s).objectStore(s).getAll(); g.onsuccess = () => r(g.result); g.onerror = () => r([]); })));
    db.close();
  }
  return out.join('\\n');
})()`;
/** The sealed token taken out of the browser's store: from here on only what stands in for it can sign it in. */
const DROP_SEALED = `new Promise((r, j) => { const o = indexedDB.open('pill-auth'); o.onsuccess = () => { const db = o.result; const t = db.transaction('devices', 'readwrite'); const s = t.objectStore('devices'); const g = s.getAll(); g.onsuccess = () => { for (const k of g.result) { delete k.sealed; s.put(k); } }; t.oncomplete = () => (db.close(), r(g.result.length)); t.onerror = () => j(t.error); }; o.onerror = () => j(o.error); })`;

/**
 * What a page did (each address it went to and why, each file it could not load, each error it threw), said with a wait
 * of it that runs out.
 */
async function telling(page) {
  const went = [];
  const thrown = new Map();
  const at = Date.now();
  const loading = new Map();
  const heard = {
    "Page.frameNavigated": ({ frame }) => !frame.parentId && frame.url.split("#")[0],
    "Page.frameRequestedNavigation": ({ reason, disposition }) => `asked to go (${reason}, ${disposition})`,
    "Runtime.exceptionThrown": ({ exceptionDetails: e }) => e.exception?.description?.slice(0, 300),
    "Network.requestWillBeSent": ({ requestId, request }) => void loading.set(requestId, new URL(request.url).pathname.slice(0, 120)),
    "Network.loadingFinished": ({ requestId }) => void loading.delete(requestId),
    "Network.loadingFailed": ({ requestId, errorText }) => `could not load ${loading.get(requestId)}: ${errorText}`,
  };
  page.cdp.on((m) => {
    if (m.sessionId !== page.sessionId) return;
    if (m.method === "Runtime.exceptionRevoked") {
      // A rejection handled after all: no error it threw.
      const at = went.indexOf(thrown.get(m.params.exceptionId));
      if (at >= 0) went.splice(at, 1);
      return;
    }
    const said = heard[m.method]?.(m.params);
    if (!said) return;
    const entry = { text: `${Date.now() - at} ms: ${said}` };
    went.push(entry);
    if (m.method === "Runtime.exceptionThrown") thrown.set(m.params.exceptionDetails.exceptionId, entry);
  });
  await page.send("Network.enable");
  const wait = page.until.bind(page);
  page.until = (...args) =>
    wait(...args).catch(async (e) => {
      const now = await page.run(`({ at: location.href.split('#')[0], seen: document.visibilityState, status: typeof __pill === 'undefined' ? 'no app' : (({ line, caughtUp, why, authLost, signedOut, updating, features }) => ({ line, caughtUp, why, authLost, signedOut, updating, hardens: !!features?.includes('feat:${FEATURE}') }))(__pill.the().status), text: document.body?.innerText.slice(0, 300) })`).catch((err) => err.message);
      throw new Error(`${e.message}\nthe page: ${J(now)}\nit went: ${went.map((w) => w.text).join("; ")}\nthe hub (${hub ? "up" : "down"}): ${hubLog.slice(-1500)}`);
    });
}

/**
 * The app has every part it loads ahead of need. One that does not come has it load the page again
 * (`vite:preloadError`, main.tsx), and with the hub stopped that lands on the browser's own error page: another matter
 * than how it signs in.
 */
const WHOLE = `typeof __pill !== 'undefined' && __pill.whole === true`;

const pages = new Set();
async function open(url, { seed = null, script = SOONER } = {}) {
  const page = await chrome.newPage();
  pages.add(page);
  await telling(page);
  await page.send("Page.addScriptToEvaluateOnNewDocument", { source: script });
  if (seed) {
    await page.navigate(new URL("/healthz", url).href);
    await page.run(`(localStorage.clear(), localStorage.setItem('pill.hub', ${J(J(seed))}), true)`);
  }
  await page.navigate(url);
  return page;
}
const close = (page) => (pages.delete(page), chrome.cdp.send("Target.closeTarget", { targetId: page.targetId }));
/** Every browser's store and cookies as a new profile's: one test from the next. */
async function forget(...origins) {
  await chrome.cdp.send("Storage.clearCookies", {});
  const page = await chrome.newPage();
  for (const at of origins) await page.send("Storage.clearDataForOrigin", { origin: at, storageTypes: "all" });
  await close(page);
}
const cookiesOf = async (page) => (await page.send("Network.getAllCookies")).cookies.filter((c) => /pill_/.test(c.name));
const cookieNames = async (page) => (await cookiesOf(page)).map((c) => c.name);
async function hardened(page, token, ways) {
  await page.until(`(() => { const a = ${AUTH}; return !!a && ${ways.map((w) => `!!a.${w}`).join(" && ")} && JSON.parse(localStorage.getItem('pill.hub')).token === ''; })()`, 30_000);
  const readable = await page.run(READABLE);
  if (token) assert.ok(!readable.includes(token), "the token is nowhere a script reads");
  assert.ok(!/key:(private|secret):true/.test(readable), "no key can be taken out");
  return page.run(AUTH);
}
const reload = async (page) => {
  await page.navigate(await page.run("location.href.split('#')[0]"));
  await page.until(UP, 30_000);
};

before(async () => {
  cli("init", "--workspace", "A workspace", "--owner", "Its owner", "--timezone=UTC");
  await startHub();
  // This run's own certificate is no authority's: this browser, with a profile of its own, takes it all the same.
  const anyCert = join(dir, "chrome.sh");
  writeFileSync(anyCert, `#!/bin/sh\nexec '${findChrome()}' --ignore-certificate-errors "$@"\n`, { mode: 0o700 });
  chrome = await launchChrome({ chrome: anyCert });
});
// What a test that failed left (the hub stopped, its pages, their store and cookies) is not the next one's.
beforeEach(async () => {
  if (!hub) await startHub();
  if (!pages.size) return;
  for (const page of [...pages]) await close(page);
  await forget(origin());
});
after(async () => {
  await chrome?.close();
  for (const stop of stops.reverse()) await stop();
  if (hub) await stopHub();
  rmSync(dir, { recursive: true, force: true });
});

test("signed in before: moved off its token, and reloads by its session, then by its key, with no token left at all", async () => {
  const own = cli("device", "A laptop");
  const page = await open(origin(), { seed: { url: `ws://localhost:${port}/`, token: own.token, device: own.device } });
  await page.until(UP, 30_000);
  const auth = await hardened(page, own.token, ["session", "key", "sealed"]);
  assert.equal(auth.device, own.device);
  const [cookie, ...more] = await cookiesOf(page);
  assert.deepEqual([more.length, cookie.httpOnly, cookie.sameSite, cookie.path], [0, true, "Strict", "/session"]);
  assert.equal(await page.run("document.cookie"), "");

  assert.equal(await page.run(DROP_SEALED), 1);
  await reload(page);
  assert.deepEqual(await page.run(`__pill.the().status.authLost`), [], "by its session");
  // Its cookie gone (cleared, or the browser's own doing): the key signs it in, and it is not signed out.
  await chrome.cdp.send("Storage.clearCookies", {});
  await reload(page);
  // The session is given up as soon as the line is up, there being no token to ask for another with: lost, or let go of.
  assert.ok(await page.run(`__pill.the().status.authLost.includes('session') || !(${AUTH})?.session`), "by its key");
  assert.equal(rows("device").filter((d) => d.id === own.device && !d.revoked).length, 1, "the same device throughout");
  await close(page);
  await forget(origin());
});

test("the cookie alone, as a server on another port of this machine is sent it, opens nothing", async () => {
  const own = cli("device", "A desk");
  const page = await open(origin(), { seed: { url: `ws://localhost:${port}/`, token: own.token, device: own.device } });
  await page.until(UP, 30_000);
  const auth = await hardened(page, own.token, ["session"]);
  const heard = [];
  const other = createServer((req, res) => (heard.push(req.headers.cookie ?? ""), res.setHeader("content-type", "text/html"), res.end("<p>a dev server</p>")));
  await new Promise((r) => other.listen(0, "127.0.0.1", r));
  try {
    const there = `http://localhost:${other.address().port}`;
    await page.navigate(`${there}/session/x`);
    const cookie = heard.find(Boolean);
    assert.match(cookie, /^pill_[0-9a-f]{16}_[0-9a-f]{8}=[0-9a-f]{64}$/, "a cookie knows no port: it is sent");
    // The page there, with the browser's own cookies.
    const asked = await page.run(`fetch(${J(`${origin()}/session/token`)}, { method: 'POST', credentials: 'include', headers: { 'x-pill-bind': ${J("0".repeat(64))} } }).then((r) => r.status, () => 'refused')`);
    assert.equal(asked, "refused");
    // Its server, which may say what it likes.
    const ask = (headers) => fetch(`${origin()}/session/token`, { method: "POST", headers: { origin: origin(), ...headers } }).then((r) => r.status);
    assert.equal(await ask({ cookie }), 400);
    assert.equal(await ask({ cookie, "x-pill-bind": "0".repeat(64) }), 401);
    assert.equal(await ask({ "x-pill-bind": auth.bind }), 401);
  } finally {
    other.close();
  }
  await close(page);
  await forget(origin());
});

test("two tabs, a hub that starts again, and the feature turned off and on, their cookie gone meanwhile: signed in throughout", async () => {
  const own = cli("device", "A browser");
  const seed = { url: `ws://localhost:${port}/`, token: own.token, device: own.device };
  const one = await open(origin(), { seed });
  const two = await open(origin());
  for (const page of [one, two]) await page.until(UP, 30_000);
  await hardened(one, own.token, ["session", "key", "sealed"]);
  // Neither tab reads the other's change as another device's sign-in.
  assert.equal(await two.run(`(__pill.the().status.signedOut ?? null)`), null);
  const lines = `__pill.the().status.line === 'open' && __pill.the().status.caughtUp`;
  for (const features of [FEATURE, `-${FEATURE}`, FEATURE]) {
    for (const page of [one, two]) await page.until(WHOLE, 60_000);
    await stopHub();
    for (const page of [one, two]) await page.until(`__pill.the().status.line !== 'open'`, 15_000);
    // With no session to ask with, and a hub that takes no key: the sealed token is what is left.
    if (features !== FEATURE) await chrome.cdp.send("Storage.clearCookies", {});
    await startHub(features);
    for (const page of [one, two]) await page.until(lines, 60_000);
    assert.equal(await one.run(`__pill.the().status.features.includes('feat:${FEATURE}')`), features === FEATURE);
    assert.ok(!(await one.run(READABLE)).includes(own.token), `with ${features}`);
    if (features !== FEATURE) assert.deepEqual(await one.run(`__pill.the().status.authLost`), ["session"], "its key is not taken for lost");
  }
  // What was lost while it was off is mended once it is offered again.
  for (const page of [one, two]) await page.until(`(__pill.the().status.authLost ?? []).length === 0`, 90_000);
  await reload(two);
  assert.equal(rows("device").filter((d) => d.id === own.device && !d.revoked).length, 1);
  await close(one);
  await close(two);
  await forget(origin());
});

test("paired by a link: the token is never written down; signed out here, nothing of it is left, and the device is gone", async () => {
  const link = cmd("device.pair_link", { via: "local" });
  // Every config this page ever wrote.
  const watch = `${SOONER}(() => { window.__wrote = []; const set = Storage.prototype.setItem; Storage.prototype.setItem = function (k, v) { if (k === 'pill.hub') window.__wrote.push(v); return set.call(this, k, v); }; })();`;
  const page = await open(`${origin()}/#k=${link.hub_key}&t=${link.token}`, { script: watch });
  await page.until(`document.querySelector('.gpw[data-pairing]')?.dataset.pairing === 'waiting'`, 30_000);
  const [request] = rows("workspace")[0].pairing_requests.filter((r) => r.state === "waiting");
  cmd("device.approve_pairing", { request: request.id });
  await page.until(UP, 30_000);
  const auth = await hardened(page, null, ["session", "key", "sealed"]);
  const wrote = await page.run("window.__wrote");
  assert.ok(wrote.length > 0 && wrote.every((v) => !JSON.parse(v).token), "in no write");

  await page.navigate(`${origin()}/`);
  await page.until(UP, 30_000);
  // "Sign out this device" does this once its confirm is answered (`shell/leave.ts`).
  cmd("device.revoke", { device: auth.device });
  await page.until(`!!__pill.the().status.signedOut`, 15_000);
  const again = [...(await page.run(`[...document.querySelectorAll('button')].map((b) => b.textContent.trim())`))].find((t) => /^Sign in again$/.test(t));
  if (again) await page.run(`([...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Sign in again').click(), true)`);
  else await page.run(`(localStorage.removeItem('pill.hub'), location.reload(), true)`);
  await page.until(SIGNED_OUT, 30_000);
  assert.equal(await page.run(`localStorage.getItem('pill.hub')`), null);
  if (again) {
    assert.deepEqual(await cookieNames(page), [], "its cookie taken back");
    assert.ok(!(await page.run(READABLE)).includes(auth.id), "and its keys gone");
  }
  await close(page);
  await forget(origin());
});

test("on another origin, through the relay: its key alone signs it in, and a hub's sign-out reaches it", async () => {
  // The app as a static host serves it, with no hub at its address.
  const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json", ".wasm": "application/wasm", ".woff2": "font/woff2" };
  const host = createServer((req, res) => {
    const path = new URL(req.url, "http://x").pathname;
    const file = join(DIST, path);
    const there = file.startsWith(DIST + sep) && existsSync(file) && statSync(file).isFile();
    if (!there && extname(path)) return res.writeHead(404).end();
    const at = there ? file : join(DIST, "index.html");
    res.writeHead(200, { "content-type": TYPES[extname(at)] ?? "application/octet-stream" }).end(readFileSync(at));
  });
  await new Promise((r) => host.listen(0, "127.0.0.1", r));
  stops.push(() => host.close());
  const probe = createServer();
  const relayPort = await new Promise((r) => probe.listen(0, "127.0.0.1", () => { const p = probe.address().port; probe.close(() => r(p)); }));
  const relay = spawn(join(BIN, "pill-link"), [], { env: clean({ PILL_LINK_LISTEN: `127.0.0.1:${relayPort}`, RUST_LOG: "warn" }), stdio: "ignore" });
  stops.push(() => relay.kill("SIGTERM"));
  const relayUrl = `http://127.0.0.1:${relayPort}`;
  const hubs = () => fetch(`${relayUrl}/healthz`).then((r) => r.json()).then((h) => h.hubs, () => -1);
  await until(async () => (await hubs()) >= 0, "the relay listening");
  cmd("workspace.set_connection", { relay_url: relayUrl, relay: true });
  await until(async () => (await hubs()) === 1, "the hub at the relay");
  const link = new URL(cmd("device.pair_link", { via: "relay" }).url);
  const hubId = link.pathname.split("/").filter(Boolean).at(-1);
  const hubKey = new URLSearchParams(link.hash.slice(1)).get("k");

  const own = cli("device", "A phone's browser");
  const there = `http://localhost:${host.address().port}`;
  const page = await open(`${there}/`, { seed: { url: `${relayUrl}/pair/${hubId}`, token: own.token, device: own.device, mode: "relay", relayUrl, hubId, hubKey } });
  await page.until(UP, 60_000);
  const auth = await hardened(page, own.token, ["key", "sealed"]);
  assert.equal(auth.session, undefined);
  assert.deepEqual(await cookieNames(page), []);
  assert.equal(await page.run(DROP_SEALED), 1);
  await reload(page);
  assert.deepEqual(await page.run(`__pill.the().status.authLost`), []);
  cmd("device.revoke", { device: own.device });
  await page.until(`!!__pill.the().status.signedOut`, 15_000);
  await close(page);
});

/** The hub at another address, as a proxy in front of it gives it one: every byte passed on as it is. Its port. */
async function fronted(make, host) {
  const front = make((from) => {
    const to = connect(port, "127.0.0.1");
    for (const [a, b] of [[from, to], [to, from]]) a.on("error", () => b.destroy()).on("close", () => b.destroy()).pipe(b);
  });
  await new Promise((r) => front.listen(0, host, r));
  stops.push(() => front.close());
  return front.address().port;
}

test("over https: paired by a link, its cookie is this host's alone and never sent in the clear, and either way in is enough", async () => {
  const { cert, key } = makeTestTls(join(dir, "tls"), { quiet: true });
  const at = `https://pill.localhost:${await fronted((on) => createTls({ cert: readFileSync(cert), key: readFileSync(key) }, on), "127.0.0.1")}`;
  const link = cmd("device.pair_link", { via: "local" });
  const page = await open(`${at}/#k=${link.hub_key}&t=${link.token}`);
  await page.until(`document.querySelector('.gpw[data-pairing]')?.dataset.pairing === 'waiting'`, 30_000);
  const [request] = rows("workspace")[0].pairing_requests.filter((r) => r.state === "waiting");
  cmd("device.approve_pairing", { request: request.id });
  await page.until(UP, 30_000);
  const auth = await hardened(page, null, ["session", "key", "sealed"]);
  assert.equal(auth.session.origin, at);
  const [cookie, ...more] = await cookiesOf(page);
  assert.match(cookie.name, /^__Host-pill_[0-9a-f]{16}_[0-9a-f]{8}$/);
  assert.deepEqual([more.length, cookie.secure, cookie.httpOnly, cookie.sameSite, cookie.path, cookie.domain], [0, true, true, "Strict", "/", "pill.localhost"]);
  assert.equal(await page.run("document.cookie"), "");

  assert.equal(await page.run(DROP_SEALED), 1);
  await reload(page);
  assert.deepEqual(await page.run(`__pill.the().status.authLost`), [], "by its session");
  await chrome.cdp.send("Storage.clearCookies", {});
  await reload(page);
  // The session is given up as soon as the line is up, there being no token to ask for another with: lost, or let go of.
  assert.ok(await page.run(`__pill.the().status.authLost.includes('session') || !(${AUTH})?.session`), "by its key");
  await close(page);
  await forget(at);
});

/** The hub over https, as a proxy in front of it gives it: its address. */
async function secured() {
  const { cert, key } = makeTestTls(mkdtempSync(join(dir, "tls-")), { quiet: true });
  return `https://pill.localhost:${await fronted((on) => createTls({ cert: readFileSync(cert), key: readFileSync(key) }, on), "127.0.0.1")}`;
}

/** Pairs by a link this hub makes, in `page` (one on its sign-in page already) or a page of its own. */
async function paired(at, page = null) {
  const link = cmd("device.pair_link", { via: "local" });
  const to = `${at}/#k=${link.hub_key}&t=${link.token}`;
  if (page) await page.run(`(location.href = ${J(to)}, true)`);
  else page = await open(to);
  await page.until(`document.querySelector('.gpw[data-pairing]')?.dataset.pairing === 'waiting'`, 30_000);
  const [request] = rows("workspace")[0].pairing_requests.filter((r) => r.state === "waiting");
  cmd("device.approve_pairing", { request: request.id });
  return page;
}

/** "Disconnect & sign out this device", as a person does it: in Settings, and its confirm. */
async function signOut(page) {
  // Gone to until it is there: a page that only now paired may still be settling where it is.
  const to = J("#/settings/general");
  await page.until(`(location.hash === ${to} || (location.hash = ${to}), !!document.querySelector('[data-sign-out-here] button'))`, 30_000);
  await page.run(`(document.querySelector('[data-sign-out-here] button').click(), true)`);
  const ok = `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Sign out')`;
  await page.until(`!!${ok}`, 15_000);
  await page.run(`(${ok}.click(), true)`);
  await page.until(SIGNED_OUT, 30_000);
}

/** The devices whose keys the browser holds, read on a connection of its own; longer than `ms` is a store held up. */
const keysKept = (page, ms = 5_000) =>
  page.run(`new Promise((r, j) => { setTimeout(() => j(new Error('pill-auth held up')), ${ms}); const o = indexedDB.open('pill-auth'); o.onerror = () => j(o.error); o.onsuccess = () => { const db = o.result; const end = (v) => (db.close(), r(v)); if (!db.objectStoreNames.contains('devices')) return end([]); const g = db.transaction('devices').objectStore('devices').getAll(); g.onsuccess = () => end(g.result.map((k) => k.device)); g.onerror = () => end(null); }; })`);

test("signed out with a second tab open, and paired again beside it: signed in, and again once reloaded, its keys read at once", async () => {
  const at = await secured();
  const one = await paired(at);
  await one.until(UP, 30_000);
  const was = await hardened(one, null, ["session", "key", "sealed"]);
  const two = await open(`${at}/`);
  await two.until(UP, 30_000);
  await signOut(one);
  await two.until(`!!__pill.the().status.signedOut`, 15_000);
  for (const page of [one, two]) {
    await page.navigate(`${at}/`);
    await page.until(SIGNED_OUT, 30_000);
  }
  assert.deepEqual(await keysKept(one), [], "nothing is left of the device signed out");
  assert.ok(rows("device").find((d) => d.id === was.device)?.revoked, "the hub has it signed out");

  // The second tab stays on its sign-in page throughout.
  await paired(at, one);
  await one.until(UP, 30_000);
  const now = await hardened(one, null, ["session", "key", "sealed"]);
  assert.notEqual(now.device, was.device);
  // The record its key was made beside goes last: loaded again before that, it would stay until it is swept (`sweepKeys`).
  await until(async () => (await keysKept(one)).length === 1, "one record of the device's keys");
  await one.navigate(`${at}/`);
  await one.until(UP, 30_000);
  assert.deepEqual(await one.run(`__pill.the().status.authLost`), []);
  for (const page of [one, two]) assert.deepEqual(await keysKept(page), [now.device]);
  assert.equal(await two.run(SIGNED_OUT), true, "not reloaded, it is where it was");
  // By its key too, which is read from that store: with no cookie, and no token sealed, there is no other way in.
  assert.equal(await one.run(DROP_SEALED), 1);
  await chrome.cdp.send("Storage.clearCookies", {});
  await one.navigate(`${at}/`);
  await one.until(UP, 30_000);
  assert.equal(await one.run(`__pill.the().status.device`), now.device);
  // And the second tab, once it is loaded again, is the device the first one paired.
  await two.navigate(`${at}/`);
  await two.until(UP, 30_000);
  assert.equal(await two.run(`__pill.the().status.device`), now.device);
  await close(one);
  await close(two);
  await forget(at);
});

test("signed out from elsewhere with a second tab frozen on its signed-out screen: the copy is deleted, and paired again, without waiting for it", async (t) => {
  const at = await secured();
  const one = await paired(at);
  await one.until(UP, 30_000);
  const was = await hardened(one, null, ["session", "key", "sealed"]);
  const two = await open(`${at}/`);
  await two.until(UP, 30_000);
  const copies = `indexedDB.databases().then((all) => all.map((d) => d.name).filter((n) => n.startsWith('pill-sync:')))`;
  assert.equal((await one.run(copies)).length, 1, "one copy, which both tabs hold");
  cmd("device.revoke", { device: was.device });
  for (const page of [one, two]) await page.until(`!!__pill.the().status.signedOut`, 15_000);
  // Each lets go of the copy as it says so: a moment for that, then the second tab runs nothing more.
  await wait(1_000);
  await two.send("Page.setWebLifecycleState", { state: "frozen" });

  // Marks the copy, and deletes it as the page starts again (`wipePending`): held open by any tab, its mark would stay.
  const again = `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Sign in again')`;
  await one.run(`(document.querySelector('.sft .hm').click(), true)`);
  await one.until(`!!${again}`, 15_000);
  const asked = Date.now();
  await one.run(`(${again}.click(), true)`);
  await one.until(SIGNED_OUT, 30_000);
  t.diagnostic(`its sign-in page after ${Date.now() - asked} ms`);
  assert.equal(await one.run(`localStorage.getItem('pill.wipe')`), null, "the copy's delete waits for no tab");
  assert.deepEqual(await one.run(copies), []);

  await paired(at, one);
  await one.until(UP, 30_000);
  const now = await hardened(one, null, ["session", "key", "sealed"]);
  assert.notEqual(now.device, was.device);
  const loaded = Date.now();
  await one.navigate(`${at}/`);
  await one.until(UP, 30_000);
  t.diagnostic(`signed in again, loaded in ${Date.now() - loaded} ms`);
  assert.equal(await one.run(`localStorage.getItem('pill.wipe')`), null);
  assert.equal(await one.run(`__pill.the().status.device`), now.device);

  // Thawed, the second tab takes nothing of the first's from it; loaded again, it is the same device.
  await two.send("Page.setWebLifecycleState", { state: "active" });
  await two.navigate(`${at}/`);
  for (const page of [two, one]) {
    await page.until(UP, 30_000);
    assert.equal(await page.run(`__pill.the().status.device`), now.device);
  }
  await close(one);
  await close(two);
  await forget(at);
});

test("over plain http from another machine's address: a session alone, and signed out once that is gone", async (t) => {
  const lan = Object.values(networkInterfaces()).flat().find((i) => i.family === "IPv4" && !i.internal)?.address;
  if (!lan) return t.skip("this machine has no address but its own");
  const at = `http://${lan}:${await fronted(createTcp, lan)}`;
  const own = cli("device", "A tablet");
  const page = await open(`${at}/`, { seed: { url: `${at.replace("http", "ws")}/`, token: own.token, device: own.device } });
  await page.until(UP, 30_000);
  assert.equal(await page.run("isSecureContext"), false, "as a browser takes such a page");
  const auth = await hardened(page, own.token, ["session"]);
  assert.deepEqual([auth.key, auth.sealed], [undefined, undefined], "no keys are to be had here");
  const [cookie] = await cookiesOf(page);
  assert.deepEqual([cookie.secure, cookie.httpOnly, cookie.sameSite, cookie.path], [false, true, "Strict", "/session"]);
  await reload(page);
  assert.deepEqual(await page.run(`__pill.the().status.authLost`), []);
  // The feature turned off: its session is all it has, and is still taken.
  await page.until(WHOLE, 60_000);
  await stopHub();
  await page.until(`__pill.the().status.line !== 'open'`, 15_000);
  await startHub(`-${FEATURE}`);
  await page.until(UP, 60_000);
  assert.equal(await page.run(`__pill.the().status.features.includes('feat:${FEATURE}')`), false);
  await reload(page);
  assert.deepEqual(await page.run(`__pill.the().status.authLost`), []);
  await stopHub();
  await startHub();
  await page.until(UP, 60_000);
  // Nothing else is left to it: it says so, and does not go on dialling for good.
  await chrome.cdp.send("Storage.clearCookies", {});
  await page.navigate(`${at}/`);
  await page.until(`typeof __pill !== 'undefined' && !!__pill.the()?.status.signedOut || ${SIGNED_OUT}`, 30_000);
  await close(page);
  await forget(at);
});
