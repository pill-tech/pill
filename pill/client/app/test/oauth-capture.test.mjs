// A sign-in's return caught on the member's own machine (`feat:oauth_loopback_capture`): how the two catchers stand
// together (`settings/oauthCapture.ts`), and an account's sign-in with them (`settings/accountCapture.ts`): the port
// tried first, Codex's 1455 taken, a return caught here or by a machine, another device finishing first, what lets a
// port go, and a hub that does not offer it. The integrations' sheet: integrations-remote-mcp-oauth.test.mjs.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { captureBridge } from "./capture-bridge.mjs";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const C = await load("settings/oauthCapture");

const G = (globalThis.__cap = { on: true, kind: "desktop", bridge: null, touch: false, hub: async () => ({ ok: true }), sent: [] });
const [A, HUB] = await loadMany(["settings/accountCapture", "shell/hubSwitch"], {
  "../features": "const hasFeature = (id) => id === 'oauth_loopback_capture' && globalThis.__cap.on;",
  "../files/download": "const isAppleTouch = () => globalThis.__cap.touch;",
  "../platform": "const getPlatform = () => ({ kind: globalThis.__cap.kind, ...globalThis.__cap.bridge }); const isConnectOnly = (k) => k === 'ios' || k === 'android';",
  "../sync": "const send = (name, args) => { globalThis.__cap.sent.push([name, args]); return { answer: Promise.resolve().then(() => globalThis.__cap.hub(name, args)) }; };",
});

// What is still followed at the end is let go: its minute would hold this file open.
after(() => HUB.hubSwitched());

const tick = (ms = 5) => new Promise((r) => setTimeout(r, ms));
/** Past what a panel just left is waited for. */
const leave = () => tick(C.LEFT_MS + 30);
const CODEX = "https://auth.openai.com/oauth/authorize?client_id=x&state=st-1&redirect_uri=" + encodeURIComponent("http://localhost:1455/auth/callback");
const CLAUDE = "https://claude.ai/oauth/authorize?state=st-1&redirect_uri=" + encodeURIComponent("https://console.anthropic.com/oauth/code/callback");
let names = 0;
/** A new account, on a device as given; `link`: the page its sign-in answers with, given the port it was started with. */
function signIn({ kind = "desktop", bridge = captureBridge(), provider = "codex", link = () => CODEX, onStart = () => {} } = {}) {
  const account = `acc-${++names}`;
  Object.assign(G, { on: true, kind, bridge: bridge.bridge, touch: false, hub: async () => ({ ok: true }), sent: [] });
  const ports = [];
  let shown = "";
  return {
    account,
    bridge,
    ports,
    go: () =>
      A.startCaught(account, provider, async (port, still) => {
        ports.push(port);
        await onStart(ports.length, still);
        shown = link(port);
        return { why: "", link: shown, lapsesAt: Date.now() + 600_000 };
      }),
    view: () => A.accountCapture(account, shown || undefined),
    hears: (state, port = 1455) => A.hearCapture({ account, state, port }),
    finishes: () => G.sent.filter(([n]) => n === "account.finish_sign_in").map(([, a]) => a),
  };
}
const stood = (v) => [v.phase, v.word];

test("one catcher that listens is enough; the address is asked for only once neither does, and says why", () => {
  const word = (s) => stood(C.captureStands(s));
  const active = ["listening", "Waiting for sign-in"];
  assert.deepEqual(word({ own: "listening" }), active);
  assert.deepEqual(word({ hub: "listening" }), active);
  // This device's port is taken, a machine of the member's listens: the paste is never shown.
  assert.deepEqual(word({ own: "port_in_use", hub: "listening", port: 1455 }), active);
  assert.deepEqual(word({ own: "listening", hub: "port_in_use", port: 1455 }), active);
  assert.equal(word({ own: "port_in_use", hub: "starting", port: 1455 })[0], "starting", "a machine may still listen");
  assert.equal(word({ hub: "starting", slow: true })[0], "paste", "never waited on for good");
  assert.deepEqual(word({ own: "port_in_use", hub: "none", port: 1455 }), ["paste", "Port 1455 in use"]);
  assert.deepEqual(word({ hub: "port_in_use", port: 5000 }), ["paste", "Port 5000 in use"]);
  assert.deepEqual(word({ own: "timeout" }), ["ended", "Timed out"], "the hub's own time is up with it: page and address are dead");
  assert.deepEqual(word({ own: "cancelled" }), ["idle", "Page closed"], "no address to paste, only the page to open again");
  assert.deepEqual(word({ own: "starting" }), ["starting", ""], "a spinner says it");
  for (const s of [{}, { hub: "none" }, { hub: "unavailable" }, { hub: "from_a_later_hub" }, { own: "unavailable" }, { own: "error" }]) assert.deepEqual(word(s), ["paste", ""], JSON.stringify(s));
  assert.deepEqual(word({ hub: "caught" }), ["finishing", "Signing in"]);
  assert.deepEqual(word({ hub: "caught", refused: true }), ["ended", ""], "its finish was turned away: why is said apart");
  // A phone's browser never comes back to the member's Mac; a return already caught there counts.
  assert.deepEqual(word({ hub: "listening", elsewhere: true }), ["paste", ""]);
  assert.equal(word({ hub: "caught", elsewhere: true })[0], "finishing");
  assert.deepEqual(word({ own: "listening", elsewhere: true }), active);
});

test("a link pasted is held to where the sign-in comes back, and to be whole; the rest is the hub's to say", () => {
  const at = "http://localhost:1455/auth/callback";
  assert.equal(C.linkMiss("", at), "Paste the link first.");
  for (const fine of ["http://localhost:1455/auth/callback?code=c&state=s", "http://127.0.0.1:1455/auth/callback?state=s&code=c", "HTTP://LOCALHOST:1455/?code=c&state=s#x", "localhost:1455/auth/callback?code=c&state=s", "code=c&state=s", '"http://localhost:1455/?error=access_denied&state=s"']) assert.equal(C.linkMiss(fine, at), "", fine);
  for (const other of [CODEX, "http://localhost:1456/auth/callback?code=c", "https://localhost.example.com/?code=c"]) assert.equal(C.linkMiss(other, at), "That's a different link. It should start with localhost:1455.", other);
  assert.equal(C.linkMiss("http://localhost:1/?code=c&state=s", undefined), "", "where it comes back is not known");
  // Cut short: never sent. With no scheme and neither of them the hub would keep it as the account's token.
  for (const cut of ["localhost:1455", "localhost:1455/auth/callback", "http://localhost:1455/auth/callback", "http://localhost:1455/auth/callback?code=c", "http://localhost:1455/auth/callback?code=c&state=", "localhost:1455/?state=s", "?state=s&code=&x=1", "4/0Ab-code", "sk-token"]) assert.equal(C.linkMiss(cut, at), INCOMPLETE, cut);
});

const INCOMPLETE = "That link is incomplete. Copy the whole link from the address bar.";
const ANOTHER = "That link is from a different sign-in. Open the page again, then paste the new link.";
const hubSource = (file) => readFileSync(resolve(SRC, "../../../crates/hub/src", file), "utf8");
/** Each sentence is the hub's own, in every file that says it. */
const refusals = (says, rows) => {
  for (const [sentence, ...files] of rows) {
    assert.equal(C.linkRefused(sentence), says, sentence);
    for (const file of files) assert.ok(hubSource(file).includes(`"${sentence}"`), `${file}: ${sentence}`);
  }
};

test("a link the hub refuses as another sign-in's sends the member back to the page, which still waits", () =>
  refusals(ANOTHER, [
    ["that address is not from this sign-in (its state differs): start the sign-in again and paste the address it lands on", "oauth.rs"],
    ["that address is from another sign-in: paste the one this sign-in sent you to", "remote_mcp_oauth.rs", "integrations/oauth_pkce.rs"],
  ]));

test("a link the hub finds no code in, or not where the sign-in comes back, is said to be incomplete", () =>
  refusals(INCOMPLETE, [
    ["that address carries no sign-in code", "oauth.rs"],
    ["that address carries no sign-in code: paste the whole address from the address bar", "remote_mcp_oauth.rs", "integrations/oauth_pkce.rs"],
    ["that is not a sign-in code: paste the whole address the browser landed on", "oauth.rs"],
    ["that is not the address this sign-in sends you back to", "remote_mcp_oauth.rs", "integrations/oauth_pkce.rs"],
  ]));

test("a link that says an account's sign-in was not approved sends the member back to the page to approve it", () => {
  refusals("That sign-in was not approved. Open the page again to approve it.", [["the sign-in was refused (access_denied)"]]);
  assert.ok(hubSource("oauth.rs").includes('format!("the sign-in was refused ({error})")'));
});

test("any other refusal is said as it was, and so is every one that ended an integration's sign-in", () => {
  for (const other of [
    "",
    "the sign-in was refused (server_error)",
    "that address was not sent back by Google: paste the address the browser landed on after signing in",
    "that address carries both a code and an error: start the sign-in again",
    "the sign-in timed out; start the sign-in again",
    "that is not a sign-in code: paste what the provider's page shows",
    // Ended: opening its page again would mend nothing.
    "that address is not from this sign-in (its state differs)",
    "that address is from another sign-in server (its iss differs)",
    "the authorization server refused the sign-in: access_denied",
    "the sign-in server refused the sign-in: access_denied",
    "you did not approve the sign-in",
  ]) assert.equal(C.linkRefused(other), "", other);
});

test("an account's link is checked and refused in a link's words in the form as in the help, a token or file as ever", () => {
  const auth = source("settings/Auth.tsx");
  assert.match(auth, /\(byLink && linkRefused\(r\)\) \|\| plainWords\(r, ""\)/);
  assert.match(auth, /const landedOn = auto\(\) && !paste\(\) && !byFile\(\);\s*const wrong = landedOn \? wrongWith\(pasted\(\)\) : "";\s*setMiss\(wrong\);\s*if \(wrong\) return;/);
  assert.match(auth, /await hand\(args, landedOn\);/);
  assert.match(auth, /await hand\(\{ account: name\(\), pasted: back \}, true\);/);
  assert.match(auth, /byLink = link;\s*if \(await act\("account\.finish_sign_in", args\)\)/);
});

test("the help clock: counted from listening, anew from the page opened, looked at as the member comes back, rung once", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const seen = new Set();
  const was = globalThis.document;
  globalThis.document = { addEventListener: (_n, fn) => seen.add(fn), removeEventListener: (_n, fn) => seen.delete(fn) };
  try {
    let rung = 0;
    const clock = C.helpClock(() => rung++);
    clock.begin();
    t.mock.timers.tick(30_000);
    clock.begin();
    t.mock.timers.tick(29_999);
    assert.equal(rung, 0, "listened for again: not counted anew");
    t.mock.timers.tick(1);
    assert.equal(rung, 1);
    clock.again();
    clock.now();
    t.mock.timers.tick(C.HELP_AFTER_MS);
    assert.equal(rung, 1, "once");
    clock.again(true);
    t.mock.timers.tick(C.HELP_AFTER_MS - 1);
    clock.again();
    t.mock.timers.tick(C.HELP_AFTER_MS - 1);
    assert.equal(rung, 1, "the page opened again: counted from there");
    // A tab in the background whose timers were held: the clock has gone on.
    t.mock.timers.setTime(Date.now() + 5_000);
    for (const fn of [...seen]) fn();
    assert.equal(rung, 2);
    assert.equal(seen.size, 0, "nothing left listening");
    clock.stop();
    clock.begin();
    clock.stop();
    t.mock.timers.tick(C.HELP_AFTER_MS);
    assert.equal(rung, 2);
  } finally {
    globalThis.document = was;
  }
});

test("Not working? comes to an account's sign-in at 60 s, its panel drawn again meanwhile or not, and stays until it ends", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = async () => {
    for (let i = 0; i < 50; i++) await Promise.resolve();
  };
  const s = signIn();
  let panel = A.holdAccount(s.account);
  await s.go();
  t.mock.timers.tick(30_000);
  panel();
  t.mock.timers.tick(50);
  panel = A.holdAccount(s.account);
  await turn();
  t.mock.timers.tick(29_949);
  assert.deepEqual([s.view().phase, s.view().help], ["listening", false], "59.999 s");
  t.mock.timers.tick(1);
  assert.deepEqual([s.view().phase, s.view().help], ["listening", true]);
  A.pageOpened(s.account);
  assert.equal(s.view().help, true, "once there, it stays");
  s.bridge.caught("code=c&state=st-1");
  await turn();
  assert.deepEqual([s.view().phase, s.view().help], ["finishing", false]);
  await A.forgetCapture(s.account);
  // The next one is counted from its own start, and from its page opened.
  await s.go();
  t.mock.timers.tick(40_000);
  A.pageOpened(s.account);
  t.mock.timers.tick(59_999);
  assert.equal(s.view().help, false);
  t.mock.timers.tick(1);
  assert.equal(s.view().help, true);
  await A.forgetCapture(s.account);
  panel();
  // Nowhere to come back to: the link is asked for at once, with nothing to wait for.
  const w = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
  await w.go();
  A.pageOpened(w.account);
  t.mock.timers.tick(C.HELP_AFTER_MS);
  assert.deepEqual([w.view().phase, w.view().help], ["paste", false]);
  // A phone's page closed: at once, and still there once it is opened again.
  const p = signIn({ kind: "ios", bridge: captureBridge({ opens: true }) });
  await p.go();
  assert.equal(p.view().help, false, "its page not opened yet: only that to do");
  await A.openCaught(p.account, CODEX);
  assert.equal(p.view().help, false);
  p.bridge.end("cancelled");
  assert.deepEqual([p.view().word, p.view().help], ["Page closed", true]);
  await A.openCaught(p.account, CODEX);
  assert.deepEqual([p.view().phase, p.view().help], ["listening", true]);
  await A.forgetCapture(p.account);
  // Off: no clock at all.
  G.on = false;
  A.pageOpened(s.account);
  t.mock.timers.tick(C.HELP_AFTER_MS);
  G.on = true;
  assert.equal(A.accountCapture(s.account, CODEX).help, false);
});

test("only a plain http address on this machine, with a state, is listened for", () => {
  assert.deepEqual(C.loopbackOf(CODEX), { host: "localhost", port: 1455, path: "/auth/callback", state: "st-1", redirect: "http://localhost:1455/auth/callback" });
  const at = (redirect, state = "&state=s") => C.loopbackOf(`https://v.example/a?x=1${state}`, redirect);
  assert.equal(at("http://127.0.0.1:51180/").port, 51180);
  assert.equal(at("http://localhost:1024/cb").port, 1024);
  for (const low of ["http://localhost/cb", "http://127.0.0.1:1023/"]) assert.equal(at(low), null, "no port the hub lets a caller name");
  assert.equal(at("http://127.0.0.1:51180/", "&state=s&state=t"), null, "one state, never two");
  for (const no of ["https://localhost:1/", "http://192.168.1.4:51180/", "http://localhost.example.com/", "http://me@localhost/", "http://localhost:1455/?a=1", "http://[::1]:9000/", "", "nope"]) assert.equal(at(no), null, no);
  assert.equal(at("http://127.0.0.1:51180/", ""), null, "no state to hold it to");
  assert.equal(C.loopbackOf(undefined), null);
  assert.equal(C.returnedTo(at("http://127.0.0.1:51180/"), "code=c&state=s"), "http://127.0.0.1:51180/?code=c&state=s");
});

test("the ports tried are the providers' own", () => {
  const of = (id) => JSON.parse(readFileSync(resolve(SRC, `../../../providers/${id}.json`), "utf8")).oauth;
  const codex = new URL(of("codex").redirect_uri);
  assert.deepEqual(A.PROVIDER_PORTS.codex, { host: codex.hostname, port: Number(codex.port) });
  assert.deepEqual(A.PROVIDER_PORTS["google-antigravity"], { host: "127.0.0.1", port: of("google-antigravity").redirect_port, any: true });
});

test("a port is tried and freed; one taken gives another only where any will do", async () => {
  const want = { host: "127.0.0.1", port: 51180 };
  const free = captureBridge();
  assert.deepEqual(await C.portFor(free.bridge, { ...want, any: true }), { port: 51180 }, "the same port while it is free: no client is registered again");
  assert.equal(free.starts.length, 1);
  assert.equal(free.open().length, 0, "let go");
  const taken = captureBridge({ taken: [51180] });
  const other = await C.portFor(taken.bridge, { ...want, any: true });
  assert.ok(other.port >= 1024 && other.port !== 51180);
  assert.deepEqual(taken.starts.map((s) => s.port), [51180, 0]);
  assert.equal(new Set(taken.starts.map((s) => s.state)).size, 2, "a state nobody is ever sent back with");
  assert.deepEqual(await C.portFor(taken.bridge, want), { busy: true });
  assert.equal(await C.portFor(captureBridge({ none: true }).bridge, want), null);
});

test("a catcher says each word once; a return before the start's answer is kept; stopped, it is let go and says nothing", async () => {
  const at = C.loopbackOf(CODEX);
  const b = captureBridge();
  const said = [];
  const c = C.catchReturn(b.bridge, at, 600_000, (...w) => said.push(w.filter((x) => x !== undefined)));
  // Heard before it is known which catcher is this one's: another's says nothing.
  b.emit({ id: "cap_1", kind: "caught", query: "code=c&state=st-1" });
  b.emit({ id: "cap_other", kind: "caught", query: "code=x" });
  await c.started;
  assert.deepEqual(said, [["starting"], ["listening"], ["caught", "code=c&state=st-1"]]);
  assert.equal(b.listeners(), 0);
  assert.deepEqual(b.starts[0], { host: "localhost", port: 1455, path: "/auth/callback", state: "st-1", ttl_ms: 600_000 });

  for (const early of [true, false]) {
    const s = captureBridge();
    const words = [];
    const own = C.catchReturn(s.bridge, at, 600_000, (w) => words.push(w));
    if (!early) await own.started;
    const was = words.length;
    await own.stop();
    assert.equal(s.open().length, 0, `freed, stopped ${early ? "as it started" : "listening"}`);
    s.emit({ id: "cap_1", kind: "caught", query: "code=c" });
    assert.equal(words.length, was);
  }
  for (const [kind, word, opens = false] of [["timeout", "timeout"], ["error", "error"], ["cancelled", "cancelled", true], ["cancelled", "port_in_use"]]) {
    // A desktop opens no page to be closed: there it is another sign-in that took the port.
    const e = captureBridge({ opens });
    const words = [];
    await C.catchReturn(e.bridge, at, 600_000, (w) => words.push(w)).started;
    e.end(kind);
    assert.equal(words.at(-1), word);
  }
});

test("a start a newer sign-in replaced on a phone reads as a closed page, and opens nothing in the browser", async () => {
  for (const f of ["ios/PillCore/Sources/PillCore/OauthCapture.swift", "android/app/src/main/java/dev/pill/app/OauthCapture.kt"]) assert.ok(readFileSync(resolve(SRC, "../../../mobile", f), "utf8").includes(`"${C.REPLACED}"`), f);
  const b = captureBridge({ opens: true });
  const s = signIn({ kind: "ios", bridge: b });
  await s.go();
  b.bridge.oauthCaptureStart = async () => ({ status: "error", detail: C.REPLACED });
  G.bridge = b.bridge;
  assert.equal(await A.openCaught(s.account, CODEX), true);
  assert.deepEqual(stood(s.view()), ["idle", "Page closed"]);
});

test("a phone catches one at a time: the newer sign-in's return is its own, and the older one's screen closing late leaves it be", async () => {
  const b = captureBridge({ opens: true, one: true });
  const at = (port, state) => C.loopbackOf(`https://v.example/a?state=${state}`, `http://127.0.0.1:${port}/`);
  const [older, newer] = [[], []];
  const a = C.catchReturn(b.bridge, at(1455, "sa"), 600_000, (w) => older.push(w), "https://v.example/a");
  await a.started;
  assert.deepEqual(await C.portFor(b.bridge, { host: "127.0.0.1", port: 51180, any: true }), { port: 51180 });
  await C.catchReturn(b.bridge, at(51180, "sb"), 600_000, (w) => newer.push(w), "https://v.example/b").started;
  await a.stop();
  assert.deepEqual(b.open().map((c) => c.state), ["sb"]);
  b.caught("code=c&state=sb");
  assert.deepEqual(older, ["starting", "listening", "cancelled"]);
  assert.deepEqual(newer, ["starting", "listening", "caught"]);
  assert.equal(b.listeners(), 0);
});

test("a phone slow to open the page: nothing is opened beside it, the wait stays as it is, and its answer still counts", { timeout: 20_000 }, async () => {
  const b = captureBridge({ opens: true });
  const s = signIn({ kind: "ios", bridge: b });
  const release = A.holdAccount(s.account);
  await s.go();
  // Bound to the browser at last, well past what an app with no page to open is given.
  const start = b.bridge.oauthCaptureStart;
  let answer;
  b.bridge.oauthCaptureStart = (r) => new Promise((done) => (answer = () => done(start(r))));
  G.bridge = b.bridge;
  const opened = A.openCaught(s.account, CODEX);
  await tick();
  assert.equal(s.view().phase, "starting");
  assert.equal(await opened, true, "the page is on its way: never opened in the browser too");
  assert.equal(s.view().phase, "starting");
  answer();
  await tick();
  assert.deepEqual(stood(s.view()), ["listening", "Waiting for sign-in"]);
  assert.equal(b.cancels.length, 0, "never called off, however late it answered");
  assert.deepEqual(b.starts.map((r) => r.authorize_url), [CODEX], "one page, opened once");
  release();
  await leave();
  assert.equal(b.open().length, 0);
});

test("opened again after a long wait, the address is not asked for while it starts", async (t) => {
  const b = captureBridge({ opens: true });
  const s = signIn({ kind: "ios", bridge: b });
  await s.go();
  t.mock.timers.enable({ apis: ["setTimeout"] });
  s.hears("starting");
  t.mock.timers.tick(C.STARTING_MOST_MS);
  let answer;
  const start = b.bridge.oauthCaptureStart;
  b.bridge.oauthCaptureStart = (r) => new Promise((done) => (answer = () => done(start(r))));
  G.bridge = b.bridge;
  const opened = A.openCaught(s.account, CODEX);
  for (let i = 0; i < 20 && !answer; i++) await Promise.resolve();
  assert.equal(s.view().phase, "starting");
  // One that never answers is not waited on for good either.
  t.mock.timers.tick(C.STARTING_MOST_MS);
  assert.equal(s.view().phase, "paste");
  answer();
  assert.equal(await opened, true);
  t.mock.timers.reset();
  await A.forgetCapture(s.account);
});

test("a panel closed and opened again after a long listen: starting afresh, the address not asked for", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const turn = async () => {
    for (let i = 0; i < 50; i++) await Promise.resolve();
  };
  const s = signIn();
  const first = A.holdAccount(s.account);
  await s.go();
  // Past what a start is given, while it listens.
  t.mock.timers.tick(C.STARTING_MOST_MS);
  assert.equal(s.view().phase, "listening");
  first();
  t.mock.timers.tick(C.LEFT_MS);
  await turn();
  assert.equal(s.bridge.open().length, 0);
  let answer;
  const start = s.bridge.bridge.oauthCaptureStart;
  s.bridge.bridge.oauthCaptureStart = (r) => new Promise((done) => (answer = () => done(start(r))));
  G.bridge = s.bridge.bridge;
  const again = A.holdAccount(s.account);
  await turn();
  assert.ok(answer, "listened for again");
  assert.equal(s.view().phase, "starting", "never the paste");
  answer();
  await turn();
  assert.equal(s.view().phase, "listening");
  await A.forgetCapture(s.account);
  again();
});

test("an app that never answers does not hold a sign-in up", { timeout: 20_000 }, async () => {
  const words = [];
  const c = C.catchReturn(captureBridge({ silent: true }).bridge, C.loopbackOf(CODEX), 600_000, (w) => words.push(w));
  assert.equal(await c.started, "unavailable");
  assert.deepEqual(words, ["starting", "unavailable"]);
});

test("Codex on the desktop: started for its port, listened for with its state, its return finished as a pasted one is", async () => {
  const s = signIn();
  const release = A.holdAccount(s.account);
  assert.equal(await s.go(), "");
  assert.deepEqual(s.ports, [1455]);
  assert.deepEqual(stood(s.view()), ["listening", "Waiting for sign-in"]);
  assert.equal(s.view().port, 1455);
  assert.equal(s.bridge.open()[0].state, "st-1");
  s.bridge.caught("code=c&state=st-1");
  await tick();
  assert.deepEqual(s.finishes(), [{ account: s.account, pasted: "http://localhost:1455/auth/callback?code=c&state=st-1" }]);
  assert.equal(s.view().phase, "finishing", "until its row moves on");
  release();
});

test("1455 taken: the sign-in names no port, so a machine of the member's may listen; the paste shows only when none does", async () => {
  const s = signIn({ bridge: captureBridge({ taken: [1455] }), onStart: () => s.hears("starting") });
  assert.equal(await s.go(), "");
  assert.deepEqual(s.ports, [undefined], "started once, never for a port that is taken");
  assert.equal(s.view().phase, "starting");
  s.hears("listening");
  assert.deepEqual(stood(s.view()), ["listening", "Waiting for sign-in"], "never the paste while the hub says one listens");
  s.hears("port_in_use");
  assert.deepEqual(stood(s.view()), ["paste", "Port 1455 in use"]);
  assert.deepEqual(s.finishes(), []);
});

test("1455 taken between the try and the start: started once more with no port", async () => {
  const s = signIn({ onStart: (n) => (n === 1 ? s.bridge.take(1455) : s.hears("listening")) });
  assert.equal(await s.go(), "");
  assert.deepEqual(s.ports, [1455, undefined]);
  assert.equal(s.view().phase, "listening");
});

test("Antigravity's port taken: another of this device's, as Google takes any", async () => {
  const s = signIn({ provider: "google-antigravity", bridge: captureBridge({ taken: [51121] }), link: (port) => `https://accounts.google.com/o/oauth2/v2/auth?state=g&redirect_uri=${encodeURIComponent(`http://127.0.0.1:${port}/`)}` });
  await s.go();
  assert.ok(s.ports[0] > 1024 && s.ports[0] !== 51121);
  assert.equal(s.bridge.open()[0].port, s.ports[0]);
  assert.equal(s.view().phase, "listening");
  await A.forgetCapture(s.account);
});

test("in a browser: no port is named, and the hub's word is all there is", async () => {
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }), onStart: () => s.hears("listening") });
  await s.go();
  assert.deepEqual(s.ports, [undefined]);
  assert.equal(s.view().phase, "listening");
  s.hears("none");
  assert.deepEqual(stood(s.view()), ["paste", ""]);
  // A phone's browser never comes back to that machine.
  s.hears("listening");
  G.touch = true;
  assert.equal(s.view().phase, "paste");
  Object.assign(G, { touch: false, kind: "ios" });
  assert.equal(s.view().phase, "paste");
});

test("a return a machine caught is finished with nothing pasted, whatever screen is open, and once at a time", async () => {
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
  await s.go();
  let answer;
  G.hub = () => new Promise((r) => (answer = r));
  s.hears("caught");
  s.hears("caught");
  await tick();
  assert.deepEqual(s.finishes(), [{ account: s.account }]);
  assert.equal(s.view().phase, "finishing");
  answer({ ok: true });
  await tick();
  assert.deepEqual(stood(s.view()), ["paste", ""], "taken with no panel to go as its row moves on: nothing of it is kept");
});

/** The hub's own words for a finish that lost to another (`way_in.rs`): read there, so a change of them fails here. */
const WAY_IN = readFileSync(resolve(SRC, "../../../crates/hub/src/way_in.rs"), "utf8");
const LOST = [/const WITH_ITS_PROVIDER: &str = "([^"]+)";/, /const SUPERSEDED: &str = "([^"]+)";/, /Taken::Spent => return Err\(Rejected::conflict\("([^"]+)"\)\)/, /SignInState::Done => (?:Err\(Rejected::conflict\()?"([^"]+)"/].map((re) => re.exec(WAY_IN)?.[1]);

test("another device finished first, or started it again: no failure is said, and its row is followed", async (t) => {
  assert.ok(LOST.every(Boolean), `each of the hub's words found: ${JSON.stringify(LOST)}`);
  for (const other of ["the sign-in has lapsed; start it again", "the sign-in has ended; start it again"]) assert.ok(WAY_IN.includes(other) && !C.finishedElsewhere({ ok: false, reason: other }), "one that ended is no win of another's");
  assert.ok(C.FOLLOW_MOST_MS >= 60_000, "a first Google sign-in's own setup outlasts 20 s");
  for (const reason of LOST) {
    const s = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
    await s.go();
    G.hub = async () => ({ ok: false, reason, rejected: { why: "conflict" } });
    s.hears("caught");
    await tick();
    assert.deepEqual([s.view().phase, s.view().why], ["finishing", ""], reason);
  }
  // One whose row never moves on is said to have failed where it is shown, and forgotten where it is not: it never hangs.
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const panel = A.holdAccount("followed");
  for (const account of ["followed", "not shown"]) A.followFinish(account);
  assert.equal(A.accountCapture("followed", CODEX).phase, "finishing");
  t.mock.timers.tick(C.FOLLOW_MOST_MS);
  assert.deepEqual([A.accountCapture("followed", CODEX).phase, A.accountCapture("followed", CODEX).why], ["ended", "Sign-in failed"]);
  assert.equal(A.accountCapture("not shown", CODEX).phase, "paste");
  panel();
});

test("a finish really refused is over and says why once; a new sign-in starts clean", async () => {
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
  await s.go();
  G.hub = async () => ({ ok: false, reason: "this Google account is already signed in as another", rejected: { why: "invalid" } });
  s.hears("caught");
  await tick();
  assert.deepEqual(stood(s.view()), ["ended", ""]);
  assert.match(s.view().why, /already signed in as another/);
  // The member's own no, and one there are no plain words for: as the page they have just left says it.
  for (const [reason, why] of [["the provider refused the sign-in: access_denied", "Sign-in cancelled"], ["invalid_grant: `x` {}", "Sign-in failed"]]) {
    G.hub = async () => ({ ok: false, reason });
    await A.finishAccount(s.account);
    assert.deepEqual([s.view().phase, s.view().why], ["ended", why]);
  }
  G.hub = async () => ({ ok: true });
  await s.go();
  assert.equal(s.view().why, "");
  assert.deepEqual(stood(s.view()), ["paste", ""]);
});

test("Try again that could not start keeps Try again, as often as it takes; a first start refused asks as it did", async () => {
  for (const how of ["refused", "timed out"]) {
    let why = "";
    const s = signIn({ onStart: () => {} });
    const start = () => A.startCaught(s.account, "codex", async () => (why ? { why } : { why: "", link: CODEX, lapsesAt: Date.now() + 600_000 }));
    const view = () => A.accountCapture(s.account, CODEX);
    const release = A.holdAccount(s.account);
    // Nothing was over before it: its button and its field stay what they were.
    why = "Couldn't reach your hub. Try again.";
    assert.equal(await start(), why);
    assert.equal(view().phase, "paste");
    why = "";
    assert.equal(await start(), "");
    assert.equal(view().phase, "listening");
    if (how === "timed out") s.bridge.end("timeout");
    else {
      G.hub = async () => ({ ok: false, reason: "the provider said no" });
      s.bridge.caught("code=c&state=st-1");
    }
    await tick();
    assert.equal(view().phase, "ended");
    why = "Couldn't reach your hub. Try again.";
    for (let i = 0; i < 2; i++) {
      assert.equal(await start(), why);
      assert.deepEqual([view().phase, view().why, view().asking], ["ended", "", false], `${how}: never the old link's paste, and why is the caller's to say`);
      assert.equal(s.bridge.open().length, 0);
    }
    why = "";
    assert.equal(await start(), "");
    assert.equal(view().phase, "listening", "one that starts is a new one");
    await A.forgetCapture(s.account);
    release();
  }
});

test("a machine that never says how it stands is not waited on for good", async (t) => {
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
  await s.go();
  t.mock.timers.enable({ apis: ["setTimeout"] });
  s.hears("starting");
  assert.equal(s.view().phase, "starting");
  t.mock.timers.tick(C.STARTING_MOST_MS);
  assert.equal(s.view().phase, "paste");
  s.hears("listening");
  assert.equal(s.view().phase, "listening", "heard after all");
});

test("the panel gone, the port is let go; back, it listens again; called off, nothing is left", async () => {
  const s = signIn({ bridge: captureBridge({ holdCancel: true }) });
  const first = A.holdAccount(s.account);
  await s.go();
  assert.equal(s.bridge.open().length, 1);
  const second = A.holdAccount(s.account);
  first();
  first();
  await tick(20);
  assert.equal(s.bridge.open().length, 1, "another still shows it");
  second();
  await tick(C.LEFT_MS + 5);
  // Back while the port is still being let go.
  assert.equal(s.bridge.cancels.length, 2, "the port's own try, then its catcher");
  const again = A.holdAccount(s.account);
  await tick(40);
  assert.equal(s.bridge.open().length, 1, "listening again, on the same port");
  assert.equal(s.view().phase, "listening");
  await A.forgetCapture(s.account);
  assert.equal(s.bridge.open().length, 0);
  assert.equal(s.bridge.listeners(), 0);
  again();
  await tick(20);
  assert.equal(s.bridge.open().length, 0);
  // Signed in again right after: its own old catcher never reads as the port being taken.
  await s.go();
  s.ports.length = 0;
  await s.go();
  assert.deepEqual(s.ports, [1455]);
  await A.forgetCapture(s.account);
});

test("a phone opens the page itself, over the app and listening; closed, there is only the page to open again", async () => {
  const s = signIn({ kind: "ios", bridge: captureBridge({ opens: true }) });
  const release = A.holdAccount(s.account);
  await s.go();
  assert.deepEqual(s.ports, [1455], "the hub is told this device listens");
  assert.deepEqual(s.bridge.starts, [], "its one catcher is held for nothing before the page is pressed");
  assert.deepEqual(stood(s.view()), ["idle", ""], "nor is the address asked for");
  assert.equal(A.opensHere(CODEX), true);
  assert.equal(A.opensHere(CLAUDE), false);
  for (let n = 0; n < 2; n++) {
    assert.deepEqual(await Promise.all([A.openCaught(s.account, CODEX), A.openCaught(s.account, CODEX)]), [true, true], "pressed twice, opened once");
    assert.equal(s.bridge.starts.at(-1).authorize_url, CODEX);
    assert.equal(s.bridge.open().length, 1, "one at a time");
    assert.equal(s.view().phase, "listening");
    s.bridge.end("cancelled");
    assert.deepEqual(stood(s.view()), ["idle", "Page closed"]);
  }
  // The panel left while it listens: let go, and back again it is not said to listen before its page is pressed.
  await A.openCaught(s.account, CODEX);
  release();
  await leave();
  assert.equal(s.bridge.open().length, 0);
  const again = A.holdAccount(s.account);
  await tick();
  assert.deepEqual([...stood(s.view()), s.bridge.open().length], ["idle", "", 0]);
  s.bridge.take(1455);
  assert.equal(await A.openCaught(s.account, CODEX), false, "the link is opened instead");
  again();
  // The desktop's page is opened by its link, in the member's browser.
  const d = signIn();
  await d.go();
  assert.equal(A.opensHere(CODEX), false);
  await A.forgetCapture(d.account);
});

test("a panel drawn again, as a list regroups round it, ends nothing listened for: a phone's page may be open", async () => {
  for (const kind of ["ios", "desktop"]) {
    const s = signIn({ kind, bridge: captureBridge({ opens: kind === "ios" }) });
    const first = A.holdAccount(s.account);
    await s.go();
    if (kind === "ios") await A.openCaught(s.account, CODEX);
    // Its rows are read again before the new one is drawn.
    first();
    await tick(50);
    const second = A.holdAccount(s.account);
    await leave();
    assert.deepEqual([s.view().phase, s.bridge.open().length], ["listening", 1], kind);
    assert.equal(s.bridge.cancels.length, kind === "ios" ? 0 : 1, "never let go, but for the port's own try");
    s.bridge.caught("code=c&state=st-1");
    await tick();
    assert.equal(s.finishes().length, 1, "its return is still caught");
    second();
  }
});

test("a panel left a moment ago never keeps its port from the next account's sign-in", async () => {
  const b = captureBridge();
  const [one, two] = [signIn({ bridge: b }), signIn({ bridge: b, link: () => codexWith("st-2") })];
  const panel = A.holdAccount(one.account);
  await one.go();
  panel();
  const next = A.holdAccount(two.account);
  await two.go();
  assert.deepEqual([two.ports, b.open().map((c) => c.state)], [[1455], ["st-2"]]);
  await leave();
  assert.deepEqual(b.open().map((c) => c.state), ["st-2"]);
  await A.forgetCapture(two.account);
  next();
});

test("from one waiting account to another and back: each listens while it is shown, and neither ends the other's", async () => {
  const b = captureBridge({ last: true });
  const [one, two] = ["st-a", "st-b"].map((state) => signIn({ bridge: b, link: () => codexWith(state) }));
  let panel = A.holdAccount(one.account);
  await one.go();
  panel();
  panel = A.holdAccount(two.account);
  await two.go();
  for (const [shown, state] of [[one, "st-a"], [two, "st-b"], [one, "st-a"]]) {
    panel();
    panel = A.holdAccount(shown.account);
    await tick();
    assert.deepEqual([shown.view().phase, b.open().map((c) => c.state)], ["listening", [state]]);
  }
  await leave();
  assert.deepEqual(b.open().map((c) => c.state), ["st-a"]);
  await Promise.all([one, two].map((s) => A.forgetCapture(s.account)));
  panel();
});

test("called off, started again elsewhere or left while a phone still opens the page: the browser never opens it instead", async () => {
  for (const how of ["called off", "started again", "left"]) {
    const b = captureBridge({ opens: true });
    const s = signIn({ kind: "ios", bridge: b });
    const release = A.holdAccount(s.account);
    await s.go();
    const start = b.bridge.oauthCaptureStart;
    let answer;
    b.bridge.oauthCaptureStart = (r) => new Promise((done) => (answer = () => done(start(r))));
    G.bridge = b.bridge;
    const opened = A.openCaught(s.account, CODEX);
    await tick();
    if (how === "called off") void A.forgetCapture(s.account);
    else if (how === "started again") A.heardLink(s.account, codexWith("st-2"));
    else release(), await leave();
    answer();
    assert.equal(await opened, true, how);
    await tick();
    assert.equal(b.open().length, 0, `${how}: nothing is left listening`);
    release();
  }
});

test("two starts at once: the later one's alone is listened for", async () => {
  const s = signIn();
  await Promise.all([s.go(), s.go()]);
  assert.deepEqual(s.ports, [1455]);
  assert.equal(s.bridge.open().length, 1);
  await A.forgetCapture(s.account);
});

test("a sign-in finished says nothing of the next one, wherever that is started", async () => {
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
  const panel = A.holdAccount(s.account);
  await s.go();
  s.hears("caught");
  await tick();
  assert.equal(s.view().phase, "finishing");
  // Its row moved on, which takes the panel away; another device starts one with its own catcher.
  panel();
  assert.deepEqual(stood(s.view()), ["paste", ""]);
  const later = A.holdAccount(s.account);
  // Refused, then started again elsewhere, which a machine listens for.
  G.hub = async () => ({ ok: false, reason: "the provider said no" });
  s.hears("caught");
  await tick();
  assert.equal(s.view().phase, "ended");
  s.hears("listening");
  assert.deepEqual([s.view().phase, s.view().why], ["listening", ""]);
  later();
});

const codexWith = (state) => CODEX.replace("state=st-1", `state=${state}`);

test("started again on another device: this one's catcher is let go and listens for the new sign-in where a panel shows it", async () => {
  const s = signIn();
  const panel = A.holdAccount(s.account);
  await s.go();
  A.heardLink(s.account, CODEX);
  await tick();
  assert.equal(s.bridge.starts.length, 2, "its own link, told to every device, changes nothing");
  A.heardLink(s.account, codexWith("st-2"));
  await tick();
  assert.deepEqual(s.bridge.open().map((c) => c.state), ["st-2"], "never still listening for the old one");
  s.bridge.caught("code=c&state=st-2");
  await tick();
  assert.deepEqual(s.finishes().map((f) => f.pasted), ["http://localhost:1455/auth/callback?code=c&state=st-2"]);
  panel();
  // With no panel: let go, and nothing held until one is back.
  const t = signIn();
  const first = A.holdAccount(t.account);
  await t.go();
  first();
  A.heardLink(t.account, codexWith("st-3"));
  await tick();
  assert.equal(t.bridge.open().length, 0);
  const back = A.holdAccount(t.account);
  await tick();
  assert.deepEqual(t.bridge.open().map((c) => c.state), ["st-3"]);
  back();
  await A.forgetCapture(t.account);
  // A device that listened for nothing goes by the hub's word of the new one alone.
  const w = signIn({ kind: "web", bridge: captureBridge({ none: true }), onStart: () => w.hears("listening") });
  await w.go();
  A.heardLink(w.account, codexWith("st-4"));
  assert.equal(A.accountCapture(w.account, codexWith("st-4")).phase, "paste", "the last one's word is not this one's");
});

test("a finish is of the sign-in it was sent for: started again meanwhile, how it ends is said of neither", async () => {
  for (const answer of [{ ok: false, reason: LOST[1] }, { ok: false, reason: "the provider refused the sign-in: access_denied" }, { ok: true }]) {
    const s = signIn({ kind: "web", bridge: captureBridge({ none: true }) });
    const panel = A.holdAccount(s.account);
    await s.go();
    const ends = [];
    G.hub = () => new Promise((r) => ends.push(r));
    s.hears("caught");
    await tick();
    A.heardLink(s.account, codexWith("st-2"));
    s.hears("listening");
    ends[0](answer);
    await tick();
    assert.deepEqual([s.view().phase, s.view().why], ["listening", ""], JSON.stringify(answer));
    // Its own return is finished though the first's was still out.
    s.hears("caught");
    await tick();
    assert.equal(s.finishes().length, 2);
    ends[1]({ ok: true });
    await tick();
    panel();
  }
});

test("the line opened again: what a machine was said to do is not taken for granted, and a hub that says nothing more is not waited on", async (t) => {
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }), onStart: () => s.hears("listening") });
  await s.go();
  t.mock.timers.enable({ apis: ["setTimeout"] });
  A.lineOpened();
  assert.equal(s.view().phase, "starting", "no paste flashes up before the hub's greeting");
  s.hears("listening");
  t.mock.timers.tick(C.STARTING_MOST_MS);
  assert.equal(s.view().phase, "listening", "the greeting's word stands");
  // A hub started again holds no catcher, and greets with nothing.
  A.lineOpened();
  t.mock.timers.tick(C.ANSWER_MOST_MS);
  assert.deepEqual(stood(s.view()), ["paste", ""]);
});

test("the line opened again leaves an address asked for as it is, until the hub says one listens", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const stands of ["port_in_use", "unavailable", "none", "slow to start"]) {
    const s = signIn({ kind: "web", bridge: captureBridge({ none: true }), onStart: () => s.hears(stands === "slow to start" ? "starting" : stands) });
    await s.go();
    if (stands === "slow to start") t.mock.timers.tick(C.STARTING_MOST_MS);
    const before = stood(s.view());
    assert.equal(before[0], "paste", stands);
    A.lineOpened();
    assert.deepEqual(stood(s.view()), before, `${stands}: its field is never folded`);
    t.mock.timers.tick(C.STARTING_MOST_MS);
    assert.deepEqual(stood(s.view()), before);
    s.hears("listening");
    assert.equal(s.view().phase, "listening");
    await A.forgetCapture(s.account);
  }
  // One still starting is given its moment again.
  const s = signIn({ kind: "web", bridge: captureBridge({ none: true }), onStart: () => s.hears("starting") });
  await s.go();
  t.mock.timers.tick(C.STARTING_MOST_MS - 1);
  A.lineOpened();
  t.mock.timers.tick(C.ANSWER_MOST_MS - 1);
  assert.equal(s.view().phase, "starting");
  t.mock.timers.tick(1);
  assert.equal(s.view().phase, "paste");
  await A.forgetCapture(s.account);
});

test("another hub: nothing of the last one's is kept, its port is let go, and an answer still out says nothing", async () => {
  const s = signIn();
  const panel = A.holdAccount(s.account);
  await s.go();
  let answer;
  G.hub = () => new Promise((r) => (answer = r));
  const w = signIn({ kind: "web", bridge: s.bridge, onStart: () => w.hears("caught") });
  G.hub = () => new Promise((r) => (answer = r));
  await w.go();
  A.hearCapture({ flow_id: "rmo_h", state: "listening" });
  HUB.hubSwitched();
  await tick();
  assert.equal(s.bridge.open().length, 0);
  answer({ ok: false, reason: "the provider said no" });
  await tick();
  for (const account of [s.account, w.account]) assert.equal(A.accountCapture(account, undefined).phase, "idle", account);
  const flows = [];
  A.onFlowCapture("rmo_h", (f) => flows.push(f))();
  assert.deepEqual(flows, []);
  panel();
});

test("called off while the port lost in between is started again without: its page and its error are nobody's", async () => {
  for (const after of ["cancel", "again"]) {
    let still;
    const s = signIn({
      onStart: async (n, now) => {
        if (n === 1) return s.bridge.take(1455);
        still ??= now;
        if (n === 2) await tick(20);
      },
    });
    const first = s.go();
    while (s.ports.length < 2) await tick(1);
    const next = after === "cancel" ? A.forgetCapture(s.account) : s.go();
    assert.equal(await first, "");
    assert.equal(still(), false, "the link it answers is not written");
    await next;
    await A.forgetCapture(s.account);
  }
});

test("a port's try answered after it was given up on is let go at once", { timeout: 20_000 }, async () => {
  const b = captureBridge();
  const start = b.bridge.oauthCaptureStart;
  b.bridge.oauthCaptureStart = async (r) => (await tick(C.ANSWER_MOST_MS + 100), start(r));
  assert.equal(await C.portFor(b.bridge, { host: "localhost", port: 1455 }), null);
  await tick(200);
  assert.equal(b.starts.length, 1);
  assert.equal(b.cancels.length, 1);
  assert.equal(b.open().length, 0, "free for a machine that is asked to have it");
});

test("a phone slow to answer a port's try is started for that port all the same; any other device is not", { timeout: 20_000 }, async () => {
  const want = { host: "127.0.0.1", port: 51180, any: true };
  const [phone, desktop] = await Promise.all([true, false].map((opens) => C.portFor(captureBridge({ silent: true, opens }).bridge, want)));
  assert.deepEqual(phone, { port: 51180 });
  assert.equal(desktop, null);
  // One that says it can't is taken at its word.
  assert.equal(await C.portFor(captureBridge({ none: true, opens: true }).bridge, want), null);
});

test("a page is opened in the browser only over https, with no user in it", () => {
  const was = globalThis.window;
  const opened = [];
  globalThis.window = { open: (...a) => opened.push(a) };
  try {
    for (const no of ["http://auth.example.com/", "javascript:alert(1)", "https://me@auth.example.com/", "https://a:b@auth.example.com/", "pill://x", "", "nope"]) assert.equal(C.openPage(no), false, no);
    assert.equal(C.openPage(CODEX), true);
    assert.deepEqual(opened, [[new URL(CODEX).href, "_blank", "noopener,noreferrer"]]);
  } finally {
    globalThis.window = was;
  }
});

/** Every guide a manifest writes: its own (`setup_note`, `setup_steps`), and each way in's (`auth.providers[].setup_steps`). */
const guidesOf = (m) => [{ at: "", note: m.setup_note ?? "", steps: m.setup_steps ?? [] }, ...(m.auth?.providers ?? []).filter((p) => p.setup_steps?.length).map((p) => ({ at: ` (${p.id})`, note: "", steps: p.setup_steps }))];

test("a guide's words carry nothing back by hand on a hub that catches returns, whichever manifest says it", () => {
  const dir = resolve(SRC, "../../../plugins/integrations");
  const BY_HAND = /address (?:back|bar)|(?:does not|doesn't) load|paste (?:its|the|that) (?:whole )?address/i;
  const KEEPS = "Pill keeps the tokens for this profile only.";
  /** How many of its words say to carry it back, each guide of `m` held to saying none of it once reworded. */
  const holds = (folder, m) => {
    let told = 0;
    for (const { at, note, steps } of guidesOf(m)) {
      const where = `${folder}${at}`;
      const kept = C.caughtSteps(steps, m.name);
      for (const said of [note, ...steps.map((s) => s.text)]) {
        const now = C.caughtWords(said, m.name);
        if (BY_HAND.test(said)) told++;
        else assert.equal(now, said.replace(`Continue to ${m.name}`, `Connect ${m.name}`).split(/(?<=[.!?])\s+/).filter((one) => one !== KEEPS).join(" "), `${where}: nothing else is changed`);
        assert.ok(!now.includes(KEEPS), where);
        assert.doesNotMatch(now, BY_HAND, where);
        if (now) assert.match(now, /[.!?):]$|[^\s;,]$/, `${where}: still a sentence: ${now}`);
      }
      assert.equal(kept.length > 0, steps.length > 0, `${where}: steps are left`);
      assert.deepEqual(kept.flatMap((s) => [s.url, s.copy]).filter(Boolean), steps.flatMap((s) => [s.url, s.copy]).filter(Boolean), `${where}: no page or value goes with a step`);
    }
    return told;
  };
  let told = 0;
  for (const folder of readdirSync(dir)) {
    const file = resolve(dir, folder, "pill-plugin.json");
    if (existsSync(file)) told += holds(folder, JSON.parse(readFileSync(file, "utf8")));
  }
  assert.ok(told >= 14, `found where they say it: ${told}`);
  assert.equal(C.caughtWords("Click Continue to BambooHR and sign in; if the page you land on shows an error, paste its address anyway.", "BambooHR"), "Click Connect BambooHR and sign in.");
  // A way in's own steps are held to it as the manifest's are, whether or not one writes any yet.
  const ways = (...steps) => ({ name: "Example", auth: { providers: [{ id: "key" }, { id: "google", setup_steps: steps }] } });
  assert.equal(holds("example", ways({ text: "Create a Desktop client.", url: "https://example.com/" }, { text: "Approve. The page does not load: copy its whole address and paste it back." })), 1);
  assert.throws(() => holds("example", ways({ text: "Create a client." }, { text: "Paste the address back into Pill." })), /example \(google\)/);
});

test("Claude's code page has nothing to catch, and a sign-in started elsewhere asks for nothing yet", async () => {
  const s = signIn({ provider: "claude", link: () => CLAUDE });
  await s.go();
  assert.equal(s.view().phase, "off");
  assert.equal(s.bridge.starts.length, 0);
  assert.equal(A.accountCapture("never-seen", undefined).phase, "idle");
});

test("a hub that does not offer it: nothing is tried, heard, sent or drawn", async () => {
  const s = signIn();
  G.on = false;
  await s.go();
  assert.deepEqual(s.ports, [undefined], "no `redirect_port`");
  assert.equal(s.bridge.starts.length, 0, "the device is asked nothing");
  s.hears("caught");
  await tick();
  assert.deepEqual(G.sent, []);
  assert.equal(s.view().phase, "off");
  G.on = true;
  assert.equal(A.accountCapture(s.account, undefined).phase, "idle", "nor kept for later");
});

test("an integration's flow is told what was said before its start was answered, and lets it go after", () => {
  G.on = true;
  A.hearCapture({ flow_id: "rmo_9", state: "listening", port: 51180 });
  const got = [];
  const stop = A.onFlowCapture("rmo_9", (s) => got.push(s.state));
  A.hearCapture({ flow_id: "rmo_9", state: "caught", port: 51180 });
  A.hearCapture({ flow_id: "rmo_8", state: "caught" });
  assert.deepEqual(got, ["listening", "caught"]);
  stop();
  A.hearCapture({ flow_id: "rmo_9", state: "none" });
  assert.equal(got.length, 2);
});

// ------------------------------------------------------------ the panel itself, run with no page

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () {} : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});
/** `src/<rel>.tsx`, its JSX handed to `h`, every import `stub` but those in `real`. `patch` changes its source first. */
async function loadTsx(rel, real, h, patch = (s) => s) {
  const js = ts.transpileModule(patch(source(`${rel}.tsx`)), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__oac_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub, h };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-oac-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = (...a) => globalThis.${deps}.h(...a); const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

/**
 * `SignInPanel` of a Codex account whose sign-in waits, drawn again by `draw` as often as asked: what its form, its link
 * field, its token field, "Not working?" and the help were given. Its signals are plain, its effects run by `draw`.
 */
async function panelOf({ link, on = true, answer = async () => ({ ok: true }) } = {}) {
  const account = `panel-${++names}`;
  Object.assign(G, { on, kind: "web", bridge: captureBridge({ none: true }).bridge, touch: false, hub: answer, sent: [] });
  const effects = [];
  const solid = {
    createSignal: (v) => [() => v, (n) => (v = typeof n === "function" ? n(v) : n)],
    createMemo: (f) => f,
    createEffect: (of, then, o) => {
      const e = { of, then, last: of() };
      effects.push(e);
      if (!o?.defer) e.end = then(e.last);
    },
    onCleanup: () => {},
  };
  const refusals = await load("shell/refusals");
  const ui = { str: (v) => (typeof v === "string" ? v : "") };
  const send = (name, args) => (G.sent.push([name, args]), { answer: Promise.resolve().then(() => G.hub(name, args)) });
  const Form = await loadTsx("settings/Form", { "solid-js": solid, "../sync": { send }, "../ui": ui, "../shell/refusals": refusals }, () => null);
  const [Sheet, TextIn, KitSheet, NotWorking, PasteHelp] = ["Sheet", "TextIn", "KitSheet", "NotWorking", "PasteHelp"].map((name) => Object.assign(() => null, { is: name }));
  let now = {};
  const h = (type, props) => {
    if (type?.is === "TextIn") now[/link|address/.test(props.placeholder) ? "landing" : props.placeholder === "Token or auth file" ? "token" : "other"] = props;
    else if (type?.is) now[type.is] = props;
    else if (type === "details" && props?.onToggle) now.fold = props;
    return null;
  };
  const AUTH = await loadTsx(
    "settings/Auth",
    {
      "solid-js": solid,
      "../sync": { send },
      "../ui": ui,
      "../shell/refusals": refusals,
      "./Form": { useAct: Form.useAct, Sheet, TextIn },
      // A phone: no caret is moved, which there is no page here to do.
      "../kit/frame": { phone: () => true },
      "../kit/Sheet": { Sheet: KitSheet },
      "./CaptureStatus": { NotWorking, PasteHelp, helpTitle: () => "" },
      "./accountCapture": A,
      "./oauthCapture": C,
      "./authModel": { signInMode: () => "browser_address" },
    },
    h,
    (s) => {
      const drawn = 'return (\n    <Show\n      when={mode() !== "device"}';
      assert.equal(s.split(drawn).length, 2, "the panel's own drawing");
      return s.replace(drawn, drawn.replace("return (", "return () => ("));
    },
  );
  const opened = (page) => AUTH.setLinks({ [account]: { link: page } });
  if (link) opened(link);
  const drawn = AUTH.SignInPanel({ account: { name: account }, sub: { id: "codex", name: "OpenAI / Codex" }, row: { state: "waiting" } });
  const draw = () => {
    for (let i = 0; i < 3; i++) for (const e of effects) {
      const v = e.of();
      if (v !== e.last) (e.last = v), e.then(v);
    }
    now = {};
    drawn();
    return now;
  };
  return {
    account,
    draw,
    opened,
    hears: (state) => A.hearCapture({ account, state, port: 1455 }),
    sent: (name) => G.sent.filter(([n]) => n === name).map(([, a]) => a),
    done: async () => {
      for (const e of effects) e.end?.();
      await A.forgetCapture(account);
      G.on = true;
    },
  };
}
const turns = async () => {
  for (let i = 0; i < 400; i++) await Promise.resolve();
};
/** One that waits, "Not working?" pressed. */
async function askedFor(t, more) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const p = await panelOf(more);
  p.hears("listening");
  assert.equal(p.draw().NotWorking.shown, false);
  t.mock.timers.tick(C.HELP_AFTER_MS);
  assert.equal(p.draw().NotWorking.shown, true);
  p.draw().NotWorking.onClick();
  assert.equal(p.draw().KitSheet.open, true);
  return p;
}
const WHOLE = "http://localhost:1455/auth/callback?code=c&state=another";
const NEXT = CODEX.replace("st-1", "st-2");

test("a page loaded since has no page to open again: the help's button starts one new sign-in, whose page the panel then has", async (t) => {
  const p = await askedFor(t, { answer: async (name) => (name === "account.sign_in" ? { ok: true, output: { link: NEXT, lapses_at: Date.now() + 600_000 } } : { ok: true }) });
  assert.equal(p.draw().PasteHelp.site, "", "none is known here");
  p.draw().PasteHelp.onOpen();
  await turns();
  assert.deepEqual(p.sent("account.sign_in"), [{ account: p.account }]);
  assert.equal(p.draw().KitSheet.open, false, "of the last one");
  assert.equal(p.draw().PasteHelp.site, "localhost:1455");
  await p.done();
});

test("what is no whole link is never sent to the hub, which would keep it as the account's token; a token is, from its own field", async (t) => {
  const none = ["hunter2", "correct-horse-battery", "ABCD-1234", "sk-token", "localhost:1455/auth/callback", "http://localhost:1455/auth/callback", "?code=c", "state=s"];
  const p = await askedFor(t, { link: CODEX });
  for (const typed of none) {
    p.draw().PasteHelp.onInput(typed);
    p.draw().PasteHelp.onFinish();
    await turns();
    assert.equal(p.draw().PasteHelp.error, INCOMPLETE, typed);
    assert.equal(p.draw().Sheet.why, "", "said in the help alone");
  }
  assert.deepEqual(p.sent("account.finish_sign_in"), []);
  await p.done();
  // Nothing listens: its field is in the form.
  const f = await panelOf({ link: CODEX });
  f.hears("none");
  for (const typed of none) {
    f.draw().landing.onInput(typed);
    f.draw().Sheet.onSubmit();
    await turns();
    assert.equal(f.draw().Sheet.why, INCOMPLETE, typed);
  }
  assert.deepEqual(f.sent("account.finish_sign_in"), []);
  f.draw().landing.onInput(WHOLE);
  assert.equal(f.draw().Sheet.why, "", "typed again: no word of the last");
  f.draw().Sheet.onSubmit();
  await turns();
  f.draw().fold.onToggle({ currentTarget: { open: true } });
  f.draw().token.onInput("sk-token");
  f.draw().Sheet.onSubmit();
  await turns();
  assert.deepEqual(f.sent("account.finish_sign_in").map((a) => a.pasted), [WHOLE, "sk-token"]);
  await f.done();
});

test("a refusal is said in the help while it is open; one that comes once the member has gone back to waiting is said nowhere", async (t) => {
  let say;
  const p = await askedFor(t, { link: CODEX, answer: () => new Promise((r) => (say = () => r({ ok: false, reason: "that address is not from this sign-in (its state differs): start the sign-in again and paste the address it lands on" }))) });
  const send = async () => {
    p.draw().PasteHelp.onInput(WHOLE);
    p.draw().PasteHelp.onFinish();
    await turns();
  };
  await send();
  say();
  await turns();
  assert.deepEqual([p.draw().PasteHelp.error, p.draw().Sheet.why], [ANOTHER, ""]);
  await send();
  p.draw().KitSheet.onClose();
  say();
  await turns();
  assert.deepEqual([p.draw().KitSheet.open, p.draw().Sheet.why], [false, ""]);
  p.draw().NotWorking.onClick();
  assert.deepEqual([p.draw().KitSheet.open, p.draw().PasteHelp.error, p.draw().PasteHelp.value], [true, "", ""], "nor as it is opened again");
  await p.done();
});

test("what is wrong with a link goes as the token field is opened, whoever said it; why a token was refused stays", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const p = await panelOf({ link: CODEX, answer: async () => ({ ok: false, reason: "that address is not from this sign-in (its state differs): start the sign-in again and paste the address it lands on" }) });
  p.hears("port_in_use");
  const submit = async (open) => {
    p.draw().Sheet.onSubmit();
    await turns();
    assert.ok(p.draw().Sheet.why);
    p.draw().fold.onToggle({ currentTarget: { open } });
    return p.draw().Sheet.why;
  };
  p.draw().landing.onInput("hunter2");
  assert.equal(await submit(true), "", "said here");
  assert.equal(p.sent("account.finish_sign_in").length, 0);
  p.draw().fold.onToggle({ currentTarget: { open: false } });
  p.draw().landing.onInput(WHOLE);
  assert.equal(await submit(true), "", "said by the hub");
  p.draw().token.onInput("a-token");
  assert.ok(await submit(false), "a token's own");
  await p.done();
});

test("a link left in the form goes with the sign-in it was pasted for, and hides no help of the next; with the feature off it stays", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const p = await panelOf({ link: CODEX });
  p.hears("none");
  p.draw().landing.onInput(WHOLE);
  assert.equal(p.draw().landing.value, WHOLE);
  p.opened(NEXT);
  p.hears("listening");
  t.mock.timers.tick(C.HELP_AFTER_MS);
  assert.equal(p.draw().landing.value, "");
  assert.equal(p.draw().NotWorking.shown, true);
  await p.done();
  const off = await panelOf({ link: CODEX, on: false });
  off.draw().landing.onInput(WHOLE);
  off.opened(NEXT);
  off.draw();
  assert.equal(off.draw().landing.value, WHOLE);
  await off.done();
});

test("the panel: gated, one line while it waits, the link's help beside the form, and its catcher held only while it is shown", () => {
  const auth = source("settings/Auth.tsx");
  const panel = auth.slice(auth.indexOf("export function SignInPanel"), auth.indexOf("// ------------------------------------------------------------ adding"));
  assert.match(source("settings/accountCapture.ts"), /captureOffered = \(\): boolean => hasFeature\("oauth_loopback_capture"\) === true;/);
  assert.match(panel, /mode\(\) === "browser_address" \? accountCapture\(name\(\), link\(\)\?\.link\) : NOT_CAUGHT/);
  assert.match(panel, /createEffect\(name, \(account\) => holdAccount\(account\)\);/);
  assert.match(panel, /const cancel = \(\) => \{\s*clear\(\);\s*void forgetCapture\(name\(\)\);/);
  // The link's field is in the form where it is the one way on, and gone with its opener once there is nothing to paste.
  assert.match(panel, /const pasteShown = \(\) => pastable\(\) && \(capture\(\)\.phase === "paste" \|\| !!landed\(\)\);/);
  assert.match(panel, /<Show when=\{capture\(\)\.phase !== "finishing"\}>\{opener\(\)\}<\/Show>/);
  assert.match(panel, /capture\(\)\.phase === "ended" \? "Try again" : openWords\(props\.sub\)/);
  // The help is the form's sibling (Enter in its field would send both), closed by itself as there is nothing to paste
  // or the sign-in is another, and a refusal is said in one of the two.
  assert.match(panel, /<\/Sheet>\s*(?:\{\/\*[^*]*\*\/\}\s*)?<KitSheet\s+class="oac-help"\s+open=\{helping\(\)\}/);
  // The guide's own size for an account's buttons is not the help's, a finger's any more than a mouse's.
  const guide = source("onboarding/flow/flow.css");
  assert.equal(guide.split(".acx-one :is(.u-btn,.btn.acx-go)").length, 3);
  assert.equal(guide.split(".acx-one :is(.u-btn,.btn.acx-go):where(:not(.oac-help *)){").length, 3);
  // Under a finger it draws them as a Settings page does, which is not round it there.
  const [touch] = source("design/settings2.css").match(/:root :is\(\.us-page,\.pjp,\.rlp\) :is\(\.u-btn,\.btn\)[^{]*\{[^}]*\}/);
  for (const at of [":root", 'html[data-u-at="phone"]']) {
    const drawn = [".u-btn", ".um-int-steps .u-btn"].map((what) => source("design/oauth-capture.css").split(`${at} .oac-help ${what} {`)[1].split("}")[0]).join("");
    const all = (body) => body.split(";").map((d) => d.replace(/\s+/g, "")).filter(Boolean).sort();
    assert.deepEqual(all(drawn), all(touch.slice(touch.indexOf("{") + 1, -1)), at);
  }
  assert.match(panel, /const helping = \(\) => asked\(\) && auto\(\) && pastable\(\);/);
  assert.match(panel, /const helpedWith = createMemo\(\(\) => `\$\{pastable\(\)\} \$\{name\(\)\} \$\{link\(\)\?\.link \?\? ""\}`\);\s*createEffect\(helpedWith, \(\) => void \(captureOffered\(\) && closeHelp\(\)\), \{ defer: true \}\);/, "on a memo: a sync of its row closes nothing");
  assert.match(panel, /why=\{\(helping\(\) \? "" : miss\(\) \|\| why\(\)\) \|\|/);
  assert.match(panel, /onClose=\{closeHelp\}/);
  const close = panel.slice(panel.indexOf("const closeHelp"), panel.indexOf("createEffect(", panel.indexOf("const closeHelp")));
  assert.doesNotMatch(close, /cancel|forget|act\(/, "nothing called off");
  // The row over it is silent while the panel says how it stands.
  assert.match(auth, /if \(w && panelSays\(\)\) return \{ line: "" \};/);
  // Why it ended is said once, never in the form's own line too.
  assert.equal(panel.split("capture().why").length, 3);
  assert.match(panel, /<p class="oac-why" role="alert">\s*\{capture\(\)\.why\}/);
  assert.match(panel, /\.then\(\(ok\) => ok \|\| openPage\(page\)\)/);
  assert.doesNotMatch(panel, /window\.open\(/);
  assert.match(auth, /if \(str\(out\.link\) && still\(\)\) setLinks/);
  assert.match(auth, /onHubSwitch\(\(\) => setLinks\(\{\}\)\);/);
  const css = source("design/oauth-capture.css");
  assert.match(css, /\.oac-line,\s*\.oac-wait \{[^}]*min-height: var\(--u-tap\);/, "as high as the button from the start");
  assert.match(css, /\.oac-late \{[^}]*visibility: hidden;/, "whose place is kept");
  for (const gone of ["PasteFold", "pasteOpen", "ByHand", "oac-paste"]) for (const f of ["settings/Auth.tsx", "settings/CaptureStatus.tsx", "settings/oauthCapture.ts", "settings/integrations/SetupKinds.tsx", "design/oauth-capture.css"]) assert.doesNotMatch(source(f), new RegExp(`\\b${gone}\\b`), f);
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /from\.onOauthCapture\(hearCapture\);\s*from\.onLineOpen\(lineOpened\);/);
  assert.match(settings, /heardLink\(l\.account, l\.link\);\s*setLinks/, "before the panel draws the new page");
  assert.match(settings, /createEffect\(link, \(\) => listenForSignIns\(\)\);/, "an engine started on another hub is heard too");
  // The bridge is reached through the platform alone, by its real name.
  for (const f of ["settings/oauthCapture.ts", "settings/accountCapture.ts", "settings/Auth.tsx", "settings/integrations/SetupKinds.tsx"]) assert.doesNotMatch(source(f), /__PILL_DESKTOP__|__pillDesktop/, f);
});
