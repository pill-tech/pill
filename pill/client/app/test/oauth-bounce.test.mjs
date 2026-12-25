// A sign-in that comes back to the app's own static page (public/oauth/callback.html) where the screen has no straight
// line to its hub (app.pill.link): the page's script, run here as a browser would, says how it went, takes the code
// out of the address and hands the return to its own origin alone; `oauthBounce.ts` offers that page only where it may
// take a return and hears nothing but it; and `api.ts` finishes the sign-in it is of, once. The page under its headers
// in a real browser: static-host.test.mjs. The page's look, byte for byte: pill-proto's `oauth_page`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import vm from "node:vm";
import { loadMany } from "./ts.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const HTML = readFileSync(resolve(APP, "public/oauth/callback.html"), "utf8");
const SCRIPT = /<script>([\s\S]*?)<\/script>/.exec(HTML)[1];
const hub = (file) => readFileSync(resolve(APP, "../../crates/hub/src", file), "utf8");

const [api, bounce] = await loadMany(["settings/integrations/api", "settings/integrations/oauthBounce"], {
  "../../features": "const hasFeature = (id) => (globalThis.__obFeatures ?? []).includes(id);",
  "../../sync": "const send = (name, args) => ({ answer: Promise.resolve(globalThis.__obHub(name, args)) }); const read = async () => ({}); const hubTakesSignInCodes = () => true; const useHealth = () => ({}); const useRow = () => undefined; const useRows = () => []; const useRowsLoaded = () => true;",
  "@pill/sync": "const keptOffDevice = () => true;",
  "../areaPage": "const shared = (f) => f;",
  "../../files/stream": "const directOrigin = () => globalThis.__obDirect ?? null;",
  "./roster.gen": "const BUNDLED_MANIFESTS = [];",
  "./catalog": "const buildCatalog = () => []; const osWord = (o) => o;",
  "./types": "const LEVELS = [];",
});

const ORIGIN = "https://app.pill.link";
const tick = (ms = 5) => new Promise((r) => setTimeout(r, ms));
async function until(pred, label) {
  for (const end = Date.now() + 2000; !pred(); await tick()) assert.ok(Date.now() < end, `in time: ${label}`);
}

/** The page's script on `search`: what it showed, said and did, in order. */
function opened(search, { opener = true, channel = true } = {}) {
  const did = [];
  const el = {};
  const document = { title: "Sign-in failed", querySelector: (q) => (el[q] ??= { textContent: "" }) };
  const location = { search, pathname: "/oauth/callback", origin: ORIGIN };
  const timers = [];
  const window = { location, close: () => did.push(["close"]), opener: opener ? { postMessage: (data, to) => did.push(["opener", { ...data }, to]) } : null };
  class BroadcastChannel {
    constructor(name) {
      if (!channel) throw new Error("no channel here");
      this.name = name;
    }
    postMessage(data) {
      did.push(["channel", this.name, { ...data }]);
    }
    close() {
      did.push(["channel closed"]);
    }
  }
  const history = { replaceState: (state, title, to) => did.push(["address", state, title, to]) };
  vm.runInNewContext(SCRIPT, { window, document, location, history, BroadcastChannel, setTimeout: (fn, ms) => timers.push([fn, ms]) }, { timeout: 1000 });
  return { did, title: document.title, h1: el.h1?.textContent, p: el.p?.textContent, timers };
}

test("the page says how the return went as every Pill page does, and never what it was sent", () => {
  // The cases of pill-proto's `a_return_reads_as_the_desktop_apps_does`.
  for (const [query, title] of [
    ["code=c&state=s", "Sign-in received"],
    ["code=1&error=", "Sign-in received"],
    ["c%6Fde=1", "Sign-in received"],
    ["error=access_denied&state=s", "Sign-in cancelled"],
    ["code=1&error=access%5Fdenied", "Sign-in cancelled"],
    ["error=x&code=1", "Sign-in failed"],
    ["code=1&err%6Fr=x", "Sign-in failed"],
    ["error=x&code=", "Sign-in failed"],
    ["error=x&error_description=%3Cb%3Eboom%3C%2Fb%3E", "Sign-in failed"],
    ["code=", "Sign-in failed"],
    ["state=s", "Sign-in failed"],
    ["%zz=1&code=%zz", "Sign-in received"],
    ["", "Sign-in failed"],
  ]) {
    const page = opened(query && `?${query}`);
    assert.equal(page.title, title, query);
    // As served, the page already says it failed: nothing is written over it then.
    assert.equal(page.h1, title === "Sign-in failed" ? undefined : title, query);
    assert.equal(page.p, title === "Sign-in failed" ? undefined : "You can close this tab and return to Pill.", query);
  }
});

test("the code leaves the address first, then goes to this origin alone, and the page closes itself", () => {
  const query = "code=a%2Fb&state=st-1&iss=https%3A%2F%2Fauth.example.com";
  const message = { type: "pill-oauth-callback", query };
  const page = opened(`?${query}`);
  assert.deepEqual(page.did, [["address", null, "", "/oauth/callback"], ["channel", "pill:oauth-callback", message], ["channel closed"], ["opener", message, ORIGIN]]);
  assert.deepEqual(page.timers.map(([, ms]) => ms), [600]);
  page.timers[0][0]();
  assert.deepEqual(page.did.at(-1), ["close"]);
  assert.equal(opened(`?${query}`, { opener: false, channel: false }).title, "Sign-in received", "no channel and no opener: still said");
  // A no is handed on too, so the waiting sheet ends; nothing, or more than the hub takes, is not.
  assert.equal(opened("?error=access_denied&state=s").did.length, 4);
  for (const none of ["", `?code=c&state=${"s".repeat(8192)}`]) {
    const kept = opened(none);
    assert.deepEqual([kept.did.length, kept.title], [1, "Sign-in failed"]);
  }
});

test("the page, its policy, the module and the hub name one address, channel, message and limit", () => {
  const csp = `script-src 'sha256-${createHash("sha256").update(SCRIPT).digest("base64")}'`;
  assert.equal(readFileSync(resolve(APP, "public/_headers"), "utf8").split(csp).length, 3, "both rules pin the script there is");
  assert.ok(hub("front.rs").includes(csp), "and the hub's own policy");
  assert.ok(hub("remote_mcp_oauth.rs").includes(`BOUNCE_CALLBACK_PATH: &str = "${bounce.OAUTH_BOUNCE_PATH}";`));
  for (const said of [`"${bounce.OAUTH_BOUNCE_CHANNEL}"`, `"${bounce.OAUTH_BOUNCE_MESSAGE}"`, `<= ${bounce.OAUTH_BOUNCE_QUERY_MOST}`]) assert.ok(SCRIPT.includes(said), said);
  assert.doesNotMatch(SCRIPT, /["']\*["']|localStorage|sessionStorage|console|fetch\(|innerHTML/);
});

test("the static page is offered only to a browser on https, with the feature on and no address of the hub's", () => {
  const at = (origin, more = {}) => ({ location: { origin, protocol: new URL(origin).protocol }, ...more });
  globalThis.__obFeatures = ["oauth_loopback_capture"];
  try {
    assert.equal(bounce.bounceCallbackOrigin(at(ORIGIN)), ORIGIN);
    assert.equal(bounce.bounceCallbackOrigin(at(ORIGIN, { navigator: { standalone: false } })), ORIGIN);
    for (const [what, g] of [
      ["plain http", at("http://app.example.com")],
      ["the phone app", at("capacitor://localhost", { Capacitor: { isNativePlatform: () => true, getPlatform: () => "ios" } })],
      ["the phone app on https", at("https://localhost", { Capacitor: { isNativePlatform: () => true, getPlatform: () => "android" } })],
      ["the desktop app", at(ORIGIN, { __PILL_DESKTOP__: {} })],
      ["Tauri", at(ORIGIN, { __TAURI_INTERNALS__: {} })],
      ["an iPhone's Home Screen", at(ORIGIN, { navigator: { standalone: true } })],
      ["no page", {}],
    ]) assert.equal(bounce.bounceCallbackOrigin(g), undefined, what);
    globalThis.__obDirect = "https://hub.tail";
    assert.equal(bounce.bounceCallbackOrigin(at(ORIGIN)), undefined, "the hub's own callback takes it");
    globalThis.__obDirect = undefined;
    globalThis.__obFeatures = [];
    assert.equal(bounce.bounceCallbackOrigin(at(ORIGIN)), undefined, "a hub that does not offer it");
  } finally {
    globalThis.__obFeatures = globalThis.__obDirect = undefined;
  }
});

/** A page at `ORIGIN` for `fn`: its window's message listener, called by hand. */
async function onPage(fn) {
  const listeners = new Set();
  const was = Object.fromEntries(["location", "addEventListener", "removeEventListener"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  const put = (k, value) => Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  put("location", { origin: ORIGIN, protocol: "https:" });
  put("addEventListener", (type, l) => type === "message" && listeners.add(l));
  put("removeEventListener", (type, l) => type === "message" && listeners.delete(l));
  try {
    await fn({ listeners, message: (origin, data) => listeners.forEach((l) => l({ origin, data })) });
  } finally {
    for (const [k, d] of Object.entries(was)) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
  }
}

test("only the page's own message is heard, from this origin or its channel, as the address it came back to", () =>
  onPage(async ({ listeners, message }) => {
    const heard = [];
    const stop = bounce.onOauthBounceCallback((url) => heard.push(url));
    const good = { type: "pill-oauth-callback", query: "code=c&state=s" };
    message("https://evil.example", good);
    message("null", good);
    for (const bad of [null, "pill-oauth-callback", { type: "callback" }, { type: good.type }, { ...good, query: 7 }, { ...good, query: "" }, { ...good, query: "code=c&state=s#x" }, { ...good, query: "code=c\r\nstate=s" }, { ...good, query: "a b" }, { ...good, query: "x".repeat(8193) }]) message(ORIGIN, bad);
    assert.deepEqual(heard, []);
    message(ORIGIN, good);
    assert.deepEqual(heard, [`${ORIGIN}/oauth/callback?code=c&state=s`]);
    const page = new BroadcastChannel(bounce.OAUTH_BOUNCE_CHANNEL);
    page.postMessage({ ...good, query: "code=2&state=s" });
    await until(() => heard.length === 2, "the channel's");
    assert.equal(heard[1], `${ORIGIN}/oauth/callback?code=2&state=s`);
    stop();
    assert.equal(listeners.size, 0);
    page.postMessage(good);
    await tick(30);
    page.close();
    assert.equal(heard.length, 2, "it stops listening");
  }));

test("a page that has no origin to come back to hears nothing", async () => {
  const was = Object.getOwnPropertyDescriptor(globalThis, "location");
  Object.defineProperty(globalThis, "location", { value: undefined, configurable: true, writable: true });
  const heard = [];
  const stop = bounce.onOauthBounceCallback((url) => heard.push(url));
  const page = new BroadcastChannel(bounce.OAUTH_BOUNCE_CHANNEL);
  try {
    page.postMessage({ type: "pill-oauth-callback", query: "code=c&state=s" });
    await tick(30);
    assert.deepEqual(heard, []);
  } finally {
    page.close();
    stop();
    was ? Object.defineProperty(globalThis, "location", was) : delete globalThis.location;
  }
});

/** A hub that starts one sign-in as `mode`; `finish` answers each finish in turn. */
function answering(mode, finish = []) {
  const sent = [];
  globalThis.__obHub = async (name, args) => {
    const what = name.replace("integration.remote_mcp_oauth_", "");
    sent.push([what, args]);
    if (what === "start") return { ok: true, output: { flow_id: "rmo_1", authorize_url: "https://auth.example.com/authorize?x=1&state=mine", redirect_uri: `${ORIGIN}/oauth/callback`, callback_mode: mode, expires_in_secs: 600 } };
    if (what === "finish") return finish.shift() ?? { ok: true, output: { flow_id: "rmo_1", state: "done", tool_count: 1 } };
    if (what === "cancel") return { ok: true, output: { flow_id: "rmo_1", cancelled: true } };
    return { ok: true, output: { flow_id: "rmo_1", state: "pending" } };
  };
  return { sent, of: (what) => sent.filter(([n]) => n === what).map(([, args]) => args) };
}

test("a sign-in that bounces is finished by the tab it is of, once, and one that never reached the hub is sent again", () =>
  onPage(async ({ listeners, message }) => {
    globalThis.__obFeatures = ["oauth_loopback_capture"];
    try {
      const back = (state) => ({ type: "pill-oauth-callback", query: `code=c&state=${state}` });
      let hubs = answering("bounce", [{ ok: false, reason: "" }]);
      await api.remoteMcpOauthStart({ integration: "better-stack" });
      assert.deepEqual(hubs.of("start"), [{ integration_id: "better-stack", bounce_origin: ORIGIN }]);
      let w = api.waitRemoteMcpOauth("rmo_1", 20);
      message(ORIGIN, back("another-tabs"));
      await tick(30);
      assert.equal(hubs.of("finish").length, 0, "another sign-in's is left to its own tab");
      message(ORIGIN, back("mine"));
      message(ORIGIN, back("mine"));
      assert.equal((await w.done).state, "done");
      const returned_url = `${ORIGIN}/oauth/callback?code=c&state=mine`;
      assert.deepEqual(hubs.of("finish"), [{ flow_id: "rmo_1", returned_url }, { flow_id: "rmo_1", returned_url }], "lost once, sent again, and no more");
      assert.equal(listeners.size, 0, "it stops listening as it ends");

      // Refused by the hub: said once, never sent again; the sign-in is waited on as before.
      hubs = answering("bounce", [{ ok: false, reason: "that address is from another sign-in" }]);
      await api.remoteMcpOauthStart({ integration: "better-stack" });
      w = api.waitRemoteMcpOauth("rmo_1", 10);
      message(ORIGIN, back("mine"));
      await tick(80);
      assert.equal(hubs.of("finish").length, 1);
      w.cancel();
      assert.equal((await w.done).state, "cancelled");

      // Called off: nothing after it is taken.
      hubs = answering("bounce");
      await api.remoteMcpOauthStart({ integration: "better-stack" });
      w = api.waitRemoteMcpOauth("rmo_1", 60_000);
      assert.equal(listeners.size, 1);
      w.cancel();
      message(ORIGIN, back("mine"));
      assert.equal((await w.done).state, "cancelled");
      assert.equal(hubs.of("finish").length, 0);

      // A server that refused the page's address: pasted, as before.
      hubs = answering("paste");
      await api.remoteMcpOauthStart({ integration: "better-stack" });
      w = api.waitRemoteMcpOauth("rmo_1", 60_000);
      assert.equal(listeners.size, 0);
      w.cancel();
      // The hub's own address, and a hub that does not offer it.
      await api.remoteMcpOauthStart({ integration: "better-stack", origin: "https://hub.tail" });
      globalThis.__obFeatures = [];
      await api.remoteMcpOauthStart({ integration: "better-stack" });
      assert.deepEqual(hubs.of("start").slice(1), [{ integration_id: "better-stack", callback_origin: "https://hub.tail" }, { integration_id: "better-stack" }]);
    } finally {
      globalThis.__obFeatures = undefined;
    }
  }));
