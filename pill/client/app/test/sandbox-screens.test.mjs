// A cloud sandbox's screen in the app (wiki architecture/sandbox-screens-and-cua/ui-spec): its names, the shape it is
// framed in, who is said to drive it, which viewer may be framed, the keys and the fingers a person drives it with, the
// way its line goes, and that nothing goes down that line unless the row says a person drives. The rules run as they are;
// what draws them is held by its source. In Chrome, against a stand-in screen: sandbox-screens-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const code = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:])\/\/.*$/gm, "$1");

const [L, S] = await loadMany(["thread/liveSession", "thread/sandboxScreen"]);
const K = await load("thread/vnc/keys");
const T = await load("thread/vnc/touch");
const desk = (os, more = {}) => ({ id: `d-${os}`, kind: "sandbox_desktop", sandbox_os: os, state: "active", started_at: 1, ...more });
const phone = (more = {}) => ({ id: "p", kind: "sandbox_android", sandbox_os: "android", state: "active", started_at: 1, ...more });

test("a desktop is named by what it runs, in words; several are Desktops whatever they run; Android counts with Run Cloud's", () => {
  assert.deepEqual(["windows", "macos", "linux", undefined, "plan9"].map((os) => L.sessionName(desk(os))), ["Windows Desktop", "macOS Desktop", "Linux Desktop", "Desktop", "Desktop"]);
  assert.equal(L.sessionName(phone()), "Android Sim");
  assert.equal(L.sessionName({ kind: "run_cloud_ios" }), "iOS Sim");
  assert.equal(L.summaryName([desk("windows"), desk("macos")]), "2 Desktops");
  assert.equal(L.summaryName([desk("windows")]), "Windows Desktop", "the chrome pill's OS badge is its name");
  assert.equal(L.summaryName([phone(), { kind: "run_cloud_android" }]), "2 Android Sims");
  assert.equal(L.summaryName([phone(), { kind: "run_cloud_ios" }]), "2 Devices");
  assert.equal(L.summaryName([desk("linux"), phone()]), "2 Live");
  assert.equal(L.sessionKindIcon("sandbox_desktop"), "i-cloud");
  assert.equal(L.sessionKindIcon("sandbox_android"), "i-phone");
  assert.equal(L.summaryIcon([desk("windows"), desk("linux")]), "i-cloud");
  assert.equal(L.summaryIcon([desk("windows"), phone()]), "i-layers");
  const [row] = L.popRows([desk("windows", { label: "Ledger export check" })], 60_001);
  assert.deepEqual([row.name, row.kindWord], ["Ledger export check", "Windows Desktop"]);
});

test("the OS chip stands beside a label that does not say it, and nowhere else", () => {
  assert.equal(L.osChip(desk("windows", { label: "Ledger export check" })), "Windows");
  assert.equal(L.osChip(desk("windows", { label: "windows installer" })), "", "the label says it");
  assert.equal(L.osChip(desk("windows")), "", "the name says it");
  assert.equal(L.osChip(phone({ label: "Orders app" })), "");
  assert.equal(L.osChip(desk(undefined, { label: "x" })), "");
  const t = source("thread/LiveSessionPreview.tsx");
  assert.match(t, /\{form\(\) === "tile" \? null : osEl\(\)\}/, "never in the Tile");
});

test("a screen is framed in its row's shape, else its picture's, else a desktop's or a phone's", () => {
  assert.equal(S.sandboxShape(desk("windows", { width: 1920, height: 1080 }), { width: 10, height: 10 }), 1920 / 1080);
  assert.equal(S.sandboxShape(desk("windows"), { width: 1280, height: 800 }), 1.6);
  assert.equal(S.sandboxShape(desk("windows", { width: 0, height: 800 }), null), 1.6);
  assert.equal(S.sandboxShape(phone(), null), 0.5625);
  assert.equal(L.isDevice("sandbox_android"), true, "a phone's shape");
  assert.equal(L.isDevice("sandbox_desktop"), false);
  assert.deepEqual(["run_cloud_ios", "run_cloud_android", "sandbox_android", "sandbox_desktop"].map(L.isRunCloud), [true, true, false, false], "postMessage, sound and the way up are Run Cloud's alone");
});

test("the words for who drives: never You're in control while the agent can still click, nor Agent driving once its turn is over", () => {
  const says = (more, working = true) => S.controlWord(desk("windows", more), working);
  assert.equal(says({ controller: "agent" }), "Agent driving");
  assert.equal(says({ controller: "agent" }, false), "");
  assert.equal(says({ controller: "human", agent_paused: true }), "You're in control");
  assert.equal(says({ controller: "human", agent_paused: false }), "Shared control");
  assert.equal(S.controlWord({ kind: "run_cloud_ios", controller: "human" }, true), "", "a sandbox's alone");
  assert.equal(S.humanDrives({ kind: "browser_use_cloud", controller: "human" }), false);
  assert.equal(S.screenStatus("reconnecting", "You're in control"), "Reconnecting");
  assert.equal(S.screenStatus("connecting", "Agent driving"), "Connecting");
  assert.equal(S.screenStatus("frames", "Agent driving"), "Not live");
  assert.equal(S.screenStatus("live", ""), "", "live says nothing of itself");
});

test("a closed line: asked again, given one new ticket, or left to the pictures", () => {
  for (const over of [4410, 4404, 4409, 4429]) assert.equal(S.vncEnd(over, true, false), "frames", String(over));
  assert.equal(S.vncEnd(4429, true, true), "frames", "no room for another viewer: at once, however it was asked");
  assert.equal(S.vncEnd(4403, true, false), "ticket");
  assert.equal(S.vncEnd(4403, true, true), "frames", "once");
  assert.equal(S.vncEnd(4403, false, false), "frames", "no tunnel: a host that is not the hub");
  for (const lost of [0, 1000, 1006, 4502, 4503]) assert.equal(S.vncEnd(lost, true, false), "retry", String(lost));
});

test("only a sandbox's own signed viewer is framed, whole, and never opened in a tab", () => {
  const ok = "https://dashboard.instabox.sh/desktop/m_1-Z#token=abc.DEF-1_2~%2B=";
  for (const interactive of [true, false]) assert.equal(L.liveEmbedUrl(ok, { interactive, fit: true }), ok, "no switch added: what it may do is the address's own");
  // As the hub's own `sandbox_viewer_url` refuses them (crates/proto/src/integration_sessions.rs).
  for (const not of [
    "http://dashboard.instabox.sh/desktop/m_1#token=t", "https://dashboard.instabox.sh:443/desktop/m_1#token=t", "https://x@dashboard.instabox.sh/desktop/m_1#token=t",
    "https://dashboard.instabox.sh.evil.example/desktop/m_1#token=t", "https://evil.dashboard.instabox.sh/desktop/m_1#token=t", "https://instabox.sh/desktop/m_1#token=t",
    "https://dashboard.instabox.sh/desktop/#token=t", "https://dashboard.instabox.sh/desktop/../api-keys#token=t", "https://dashboard.instabox.sh/desktop/m_1/x#token=t",
    "https://dashboard.instabox.sh/desktop/m_1?view=1#token=t", "https://dashboard.instabox.sh/desktop/m%2F1#token=t", "https://dashboard.instabox.sh/desktop/m_1", "https://dashboard.instabox.sh/desktop/m_1#token=",
    "https://dashboard.instabox.sh/desktop/m_1#token=t&view=0", "https://dashboard.instabox.sh/desktop/m_1#a=1&token=t", "https://dashboard.instabox.sh/desktop/m_1#token=t#x", 'https://dashboard.instabox.sh/desktop/m_1#token=t"onload',
  ]) assert.equal(L.liveEmbedUrl(not, { interactive: false }), null, not);
  assert.equal(L.liveProviderOf(ok), "sandbox");
  assert.equal(L.providerOfKind("sandbox_desktop"), "sandbox");
  assert.equal(L.providerOfKind("vault_unlock"), null);
  assert.equal(L.refusesLiveFrame({ effectiveDirective: "frame-src", blockedURI: "https://dashboard.instabox.sh" }, ok), true);
  assert.match(source("thread/LiveSessionPreview.tsx"), /const openUrl = \(\) => \(sandbox\(\) \? null : /);
  // One by VNC has no address, so none is asked for again and again; one in its provider's viewer does.
  assert.equal(L.lacksLiveView(desk("windows", { live_stream_mode: "vnc" }), false, false), false);
  assert.equal(L.lacksLiveView(desk("windows", { live_stream_mode: "iframe" }), false, false), true);
  assert.equal(L.lacksLiveView(phone({ live_stream_mode: "frames" }), false, false), false);
});

/** A keyboard, and what the machine was told: `+` a key down, `-` up, by its keysym in hex. */
function board({ mac = false, toMac = false } = {}) {
  const out = [];
  const w = { out, left: 0 };
  w.k = K.createKeyboard({ mac, toMac: () => toMac, send: (x) => out.push(`${x.down ? "+" : "-"}${x.keysym.toString(16)}`), leaves: () => w.left++ });
  w.took = () => out.splice(0).join(" ");
  const held = {};
  const mods = (more) => ({ metaKey: !!held.Meta, altKey: !!held.Alt, ctrlKey: !!held.Control, ...more });
  w.down = (key, codeOf, more) => ((held[key] = true), w.k.down({ key, code: codeOf, ...mods(more) }));
  w.up = (key, codeOf, more) => ((held[key] = false), w.k.up({ key, code: codeOf, ...mods(more) }));
  return w;
}

test("every key goes to the machine, Escape and Tab among them, let up as it was pressed", () => {
  const b = board();
  b.down("a", "KeyA");
  b.up("a", "KeyA");
  assert.equal(b.took(), "+61 -61");
  for (const [key, codeOf, sym] of [["Escape", "Escape", "ff1b"], ["Tab", "Tab", "ff09"], ["Enter", "Enter", "ff0d"], ["Backspace", "Backspace", "ff08"], ["ArrowUp", "ArrowUp", "ff52"], ["F5", "F5", "ffc2"], ["F12", "F12", "ffc9"], ["Shift", "ShiftRight", "ffe2"]]) {
    assert.equal(b.down(key, codeOf), true, key);
    b.up(key, codeOf);
    assert.equal(b.took(), `+${sym} -${sym}`, key);
  }
  // Shift let up first: the letter is let up as it went down.
  b.down("Shift", "ShiftLeft");
  b.down("A", "KeyA");
  b.up("Shift", "ShiftLeft");
  b.up("a", "KeyA");
  assert.equal(b.took(), "+ffe1 +41 -ffe1 -41");
  assert.equal(b.down("é", "Digit2"), true);
  assert.equal(b.took(), "+e9");
  b.k.release();
  assert.equal(b.took(), "-e9", "the focus gone: nothing stays down");
  assert.equal(b.down("€", "KeyE"), true);
  assert.equal(b.took(), "+10020ac", "any other character by its number");
  for (const none of ["Unidentified", "Process", "Dead", "AudioVolumeUp"]) assert.equal(b.down(none, ""), false, `${none}: read from the field instead`);
});

test("a Mac's Command is Control on Linux and Windows and Command on macOS; a PC's Windows key is Command there", () => {
  const b = board({ mac: true });
  b.down("Meta", "MetaLeft");
  b.down("c", "KeyC");
  b.up("Meta", "MetaLeft");
  assert.equal(b.took(), "+ffe3 +63 -63 -ffe3", "pressed and let go at once: a Mac never says the key was let up");
  const m = board({ mac: true, toMac: true });
  m.down("Meta", "MetaLeft");
  m.up("Meta", "MetaLeft");
  assert.equal(m.took(), "+ffeb -ffeb");
  const pc = board({ toMac: true });
  pc.down("Meta", "MetaLeft");
  pc.up("Meta", "MetaLeft");
  assert.equal(pc.took(), "+ffeb -ffeb");
});

test("what Option or AltGr types is typed as itself; Option with a letter is Alt with it", () => {
  const b = board({ mac: true });
  b.down("Alt", "AltLeft");
  b.took();
  b.down("@", "KeyL");
  assert.equal(b.took(), "-ffe9 +40 -40 +ffe9", "a German Mac's Option+L");
  b.down("ƒ", "KeyF");
  assert.equal(b.took(), "+66", "Alt+F, a menu");
  const w = board();
  w.down("Control", "ControlLeft");
  w.down("AltGraph", "AltRight", { altGraph: true });
  w.took();
  w.down("@", "KeyQ", { altGraph: true });
  assert.equal(w.took(), "-ffe3 -fe03 +40 -40 +ffe3 +fe03");
});

test("left Control and left Alt alone leave the screen; with any other key, or AltGr's, they do not", () => {
  const b = board();
  b.down("Control", "ControlLeft");
  b.down("Alt", "AltLeft");
  assert.equal(b.left, 0, "not until one is let go");
  b.up("Alt", "AltLeft");
  assert.equal(b.left, 1);
  assert.equal(b.took(), "+ffe3 +ffe9 -ffe9 -ffe3", "neither left down on the machine");
  b.down("Control", "ControlLeft");
  b.down("Alt", "AltLeft");
  b.down("Delete", "Delete");
  b.up("Delete", "Delete");
  b.up("Alt", "AltLeft");
  b.up("Control", "ControlLeft");
  assert.equal(b.left, 1, "Control+Alt+Delete is the machine's");
  b.down("Control", "ControlLeft");
  b.down("AltGraph", "AltRight", { altGraph: true });
  b.up("AltGraph", "AltRight");
  b.up("Control", "ControlLeft");
  assert.equal(b.left, 1, "AltGr");
});

test("a phone's keyboard is read from what it writes", () => {
  assert.deepEqual(K.typedInto("____", "____hi"), { back: 0, text: "hi" });
  assert.deepEqual(K.typedInto("____", "___"), { back: 1, text: "" });
  assert.deepEqual(K.typedInto("____teh", "____the"), { back: 2, text: "he" }, "a word it corrected");
  const b = board();
  b.k.type("a\n");
  assert.equal(b.took(), "+61 -61 +ff0d -ff0d");
});

/** Fingers, and what they were said to mean. */
function hand({ zoomed = false } = {}) {
  const said = [];
  let due = null;
  const t = T.createTouch({ zoomed: () => zoomed, say: (w) => said.push(w), after: (_, fn) => ((due = fn), () => (due = null)) });
  const f = (...at) => t.fingers(at.map(([x, y], id) => ({ id, x, y })));
  return { f, said, rest: () => due?.(), took: () => said.splice(0) };
}

test("a tap clicks, a long press right-clicks, one finger drags, two scroll", () => {
  const h = hand();
  h.f([10, 10]);
  h.f([13, 12]);
  h.f();
  assert.deepEqual(h.took(), [{ kind: "tap", x: 10, y: 10 }]);
  h.f([10, 10]);
  h.rest();
  h.f();
  assert.deepEqual(h.took(), [{ kind: "press", x: 10, y: 10 }], "and no tap after it");
  h.f([10, 10]);
  h.f([40, 10]);
  h.f();
  assert.deepEqual(h.took().map((w) => [w.kind, w.phase, w.x]), [["drag", "start", 10], ["drag", "move", 40], ["drag", "end", 40]]);
  h.f([10, 10]);
  h.f([10, 10], [50, 10]);
  h.f([10, 60], [50, 60]);
  h.f([10, 60]);
  h.f([90, 90]);
  h.f();
  assert.deepEqual(h.took().map((w) => [w.kind, w.phase, w.dy]), [["scroll", "start", 0], ["scroll", "move", 50], ["scroll", "end", 50]], "the finger left does nothing");
});

test("a pinch zooms the view from 1x to 4x, never past its edges; one finger then moves it", () => {
  const h = hand({ zoomed: true });
  h.f([100, 100], [140, 100]);
  h.f([80, 100], [160, 100]);
  h.f([60, 100], [180, 100]);
  const [z] = h.took().slice(-1);
  assert.deepEqual([z.kind, z.by, z.x], ["zoom", 1.5, 120]);
  h.f();
  h.f([10, 10]);
  h.f([30, 10]);
  assert.deepEqual(h.took(), [{ kind: "pan", dx: 20, dy: 0 }]);
  const box = { width: 400, height: 250 };
  assert.deepEqual(T.zoomAt(T.WHOLE, 2, { x: 100, y: 50 }, { dx: 0, dy: 0 }, box), { zoom: 2, x: -100, y: -50 }, "what is under the fingers stays there");
  assert.equal(T.zoomAt(T.WHOLE, 9, { x: 0, y: 0 }, { dx: 0, dy: 0 }, box).zoom, 4);
  assert.deepEqual(T.zoomAt({ zoom: 2, x: -100, y: -50 }, 0.1, { x: 0, y: 0 }, { dx: 5, dy: 5 }, box), { zoom: 1, x: 0, y: 0 });
  assert.deepEqual(T.heldIn({ zoom: 2, x: 50, y: -900 }, box), { zoom: 2, x: 0, y: -250 });
});

const KEY = "A".repeat(42) + "A";
const V = (await loadMany(["thread/vnc/line"], {
  "@pill/sync": `const e2eSocket = (key) => (globalThis.__vnc.sealed("e2e", key)), relaySocket = (relay) => (globalThis.__vnc.sealed("relay", relay)), isE2eKey = (k) => /^[A-Za-z0-9_-]{43}$/.test(k ?? ""), e2eUrlOf = (u) => new URL("e2e", u).href;`,
  "../../deliverables/hubBridge": "const streamOrigin = (s) => s?.direct ?? null;",
  "../../sync": "const hubConfig = () => globalThis.__vnc.config, status = () => globalThis.__vnc.status, read = (...a) => globalThis.__vnc.read(...a);",
}))[0];
const config = (more = {}) => ({ url: "wss://hub.example/", routes: [], keys: { e2e: KEY }, ...more });

test("the screen's line goes in the clear only where the hub takes it so, else sealed, else not at all", () => {
  assert.deepEqual(V.vncWay({ direct: "https://hub.tail" }, config(), null, true), { kind: "plain", origin: "https://hub.tail" });
  assert.deepEqual(V.vncWay({}, config(), null, true), { kind: "e2e", key: KEY, url: "wss://hub.example/e2e" }, "an owner's own address: sealed");
  const lan = { activeRouteKind: "lan", activeRouteId: "lan:x", routes: [{ id: "lan:x", kind: "lan", url: "ws://192.168.1.4:7443/" }] };
  assert.deepEqual(V.vncWay(lan, config(), null, true), { kind: "e2e", key: KEY, url: "ws://192.168.1.4:7443/e2e" });
  assert.equal(V.vncWay(lan, config({ keys: {} }), null, true), null, "no key of the hub's: never in the clear");
  assert.equal(V.vncWay(lan, config(), null, false), null, "no WebCrypto to seal it");
  const relay = { relayUrl: "https://pill.link", hubKey: KEY };
  const by = { activeRouteKind: "relay", activeRouteId: "relay:r", routes: [{ id: "relay:r", kind: "relay", url: "https://pill.link/pair/hub" }] };
  assert.deepEqual(V.vncWay(by, config({ routes: [{ id: "relay:r", kind: "relay", url: "https://pill.link/pair/hub", relay }] }), null, true), { kind: "relay", relay, url: "https://pill.link/pair/hub" });
  assert.deepEqual(V.vncWay({}, config({ mode: "relay", ...relay }), null, true), { kind: "relay", relay, url: "wss://hub.example/" }, "a single line, through a relay");
});

test("each connection asks a ticket of its own: among the subprotocols in the clear, first in a sealed stream, never in an address", async (t) => {
  const was = globalThis.WebSocket;
  t.after(() => ((globalThis.WebSocket = was), delete globalThis.__vnc));
  const made = [];
  class Sock {
    readyState = 0;
    sent = [];
    constructor(url, protocols) {
      Object.assign(this, { url: String(url), protocols });
      made.push(this);
    }
    send(x) {
      this.sent.push(x);
    }
    close() {}
  }
  globalThis.WebSocket = Sock;
  const ticket = "f".repeat(64);
  const path = "/api/integration-sessions/ise_1/vnc";
  const w = (globalThis.__vnc = {
    config: config(), status: { direct: "https://hub.tail" }, asked: [], sealed: () => Sock,
    read: async (...a) => (w.asked.push(a), { session_id: "ise_1", path, ticket, protocols: ["pill.vnc.v1", `pill.ticket.${ticket}`], expires_in_ms: 30_000 }),
  });
  await V.openVnc("ise_1");
  assert.deepEqual(w.asked, [["integration_session.vnc_ticket", { session_id: "ise_1" }]]);
  assert.equal(made[0].url, `wss://hub.tail${path}`);
  assert.deepEqual(made[0].protocols, ["pill.vnc.v1", `pill.ticket.${ticket}`]);
  w.status = {};
  const line = await V.openVnc("ise_1");
  assert.equal(w.asked.length, 2, "a new ticket each time");
  assert.equal(made[1].url.includes(ticket), false);
  assert.deepEqual(made[1].sent, [], "nothing before the hub proved its key");
  made[1].onopen();
  assert.deepEqual(JSON.parse(made[1].sent[0]), { t: "session_vnc", session_id: "ise_1", ticket });
  // What it sends is a copy: noVNC writes its next message over the last one's bytes, and a sealed stream may read it later.
  const bytes = new Uint8Array([1, 2, 3, 4]);
  line.send(bytes.subarray(1, 3));
  bytes.fill(9);
  assert.deepEqual([...made[1].sent[1]], [2, 3]);
  made[1].onclose({ code: 4410 });
  assert.deepEqual([line.code, line.opened, line.readyState], [4410, true, 3]);
  // Refused by the hub: never asked again and again; the line down: asked again.
  w.read = async () => { throw new Error("that screen is not shown by VNC"); };
  await assert.rejects(V.openVnc("ise_1"), V.NoVnc);
  w.read = async () => { throw new Error("offline"); };
  await assert.rejects(V.openVnc("ise_1"), (e) => !(e instanceof V.NoVnc));
  w.read = async () => ({ path: "/api/elsewhere", ticket, protocols: ["x"] });
  await assert.rejects(V.openVnc("ise_1"), V.NoVnc);
});

/** noVNC's own reader of a line, as `RFB` gives it one: it takes a channel by the names on it and on its class alone. */
globalThis.window ??= globalThis; // its log asks for one as it loads
const { default: Websock } = await import(pathToFileURL(resolve(HERE, "../node_modules/@novnc/novnc/core/websock.js")).href);
delete globalThis.window;
const attached = (channel) => {
  const ws = new Websock();
  ws.attach(channel);
  return ws;
};
/** A socket under the screen's line, kept in `made`: what was sent on it, and how often it was closed. */
const socketsIn = (made) =>
  class {
    readyState = 0;
    sent = [];
    closed = 0;
    constructor(url) {
      this.url = String(url);
      made.push(this);
    }
    send(x) {
      this.sent.push(x);
    }
    close() {
      this.closed++;
    }
  };

test("noVNC takes every way's line: in the clear, sealed end to end, and through a relay", async (t) => {
  const was = globalThis.WebSocket;
  t.after(() => ((globalThis.WebSocket = was), delete globalThis.__vnc));
  const made = [];
  const Sock = socketsIn(made);
  globalThis.WebSocket = Sock;
  const ticket = "e".repeat(64);
  const relay = { relayUrl: "https://pill.link", hubKey: KEY };
  const w = (globalThis.__vnc = { ways: [], sealed: (kind) => (w.ways.push(kind), Sock), read: async () => ({ path: "/api/integration-sessions/ise_1/vnc", ticket, protocols: ["pill.vnc.v1", `pill.ticket.${ticket}`] }) });
  for (const [way, status, conf] of [["plain", { direct: "https://hub.tail" }, config()], ["e2e", {}, config()], ["relay", {}, config({ mode: "relay", ...relay })]]) {
    Object.assign(w, { status, config: conf, ways: [] });
    const { line, viewer } = V.seat(await V.openVnc("ise_1"), attached);
    assert.deepEqual(w.ways, way === "plain" ? [] : [way]);
    const under = made.at(-1);
    assert.equal(under.closed, 0, way);
    let opened = 0;
    let heard = null;
    viewer.on("open", () => opened++);
    viewer.on("message", () => (heard = viewer.rQshiftStr(viewer._rQlen)));
    under.readyState = 1;
    under.onopen();
    assert.equal(opened, 1, `${way}: noVNC hears it open`);
    if (way !== "plain") assert.deepEqual(JSON.parse(under.sent.shift()), { t: "session_vnc", session_id: "ise_1", ticket }, `${way}: the ticket first`);
    under.onmessage({ data: new TextEncoder().encode("RFB 003.008\n").buffer });
    assert.equal(heard, "RFB 003.008\n", way);
    viewer.sQpushString("RFB 003.008\n");
    viewer.flush();
    assert.equal(new TextDecoder().decode(under.sent[0]), "RFB 003.008\n", `${way}: and is heard`);
    viewer.close();
    assert.equal(under.closed, 1, way);
    assert.equal(line.readyState, 2);
  }
});

test("a line the viewer cannot take is closed, once, and never asked again: a provider has few places for one", () => {
  const made = [];
  const Sock = socketsIn(made);
  assert.throws(() => V.seat(new Sock("wss://hub"), () => attached({ send() {} })), (e) => e instanceof V.NoVnc && /missing property/.test(e.message), "noVNC's own refusal");
  assert.equal(made[0].closed, 1);
  assert.throws(() => V.seat(new V.VncLine(new Sock("wss://hub"), "hello"), () => attached({})), V.NoVnc);
  assert.deepEqual([made[1].closed, made[1].sent], [1, []], "a sealed one too, its ticket never said");
  const v = code(source("thread/vnc/screen.ts"));
  assert.match(v, /= seat\(socket, \(channel\) => new Rfb\(inner, channel, \{ shared: true \}\)\);/);
  assert.match(v, /lost\(e instanceof NoVnc \? "frames" : "retry"\)/);
});

test("two panes that drive a screen each keep every key pressed in them", async (t) => {
  const was = [globalThis.window, globalThis.Node];
  const page = new EventTarget();
  class El {
    constructor(...kids) {
      this.kids = kids;
    }
    contains(x) {
      return x === this || this.kids.some((k) => k.contains(x));
    }
  }
  Object.assign(globalThis, { window: page, Node: El });
  t.after(() => Object.assign(globalThis, { window: was[0], Node: was[1] }));
  const M = await load("thread/machineKeys");
  const pills = [];
  page.addEventListener("keydown", (e) => pills.push(e.key), true);
  const heard = { a: [], b: [] };
  const [a, b, inA] = [new El(), new El(), new El()];
  a.kids.push(inA);
  const press = (target, key) => page.dispatchEvent(Object.defineProperty(Object.assign(new Event("keydown"), { key }), "target", { value: target }));
  const freeA = M.holdKeys(a, (e) => heard.a.push(e.key));
  const freeB = M.holdKeys(b, (e) => heard.b.push(e.key));
  press(inA, "Escape");
  press(b, "k");
  press(new El(), "j");
  assert.deepEqual([heard, pills], [{ a: ["Escape"], b: ["k"] }, ["j"]], "each its own; Pill hears what is pressed elsewhere alone");
  freeB();
  press(a, "x");
  press(b, "y");
  assert.deepEqual([heard, pills], [{ a: ["Escape", "x"], b: ["k"] }, ["j", "y"]]);
  // Held anew before the last hold was let go: the old one's end takes nothing away.
  M.holdKeys(a, (e) => heard.b.push(e.key));
  freeA();
  press(a, "z");
  assert.deepEqual(heard.b, ["k", "z"]);
});

test("watching sends nothing: view-only from the first byte, and driven only as the row says and this device asked, in the enlarged view", () => {
  const v = code(source("thread/vnc/screen.ts"));
  assert.match(v, /next\.viewOnly = !\(untrack\(o\.driving\) && untrack\(live\)\);/, "before it says a word");
  assert.match(v, /\(\) => o\.driving\(\) && live\(\),\s*\(on\) => \{\s*if \(!rfb\) return;\s*if \(!on\) letUp\(\);\s*rfb\.viewOnly = !on;/, "what is held is let up while it may still be said");
  assert.equal(v.match(/viewOnly =/g).length, 2);
  assert.match(v, /next\.focusOnClick = false;/, "noVNC never takes the keys: they are Pill's to say");
  assert.match(v, /const \{ default: Rfb \} = await import\("@novnc\/novnc"\);/, "a chunk of its own");
  const p = code(source("thread/LiveSessionPreview.tsx"));
  assert.match(p, /const human = \(\) => humanDrives\(current\(\)\);/, "the row's word, never a flag kept here");
  assert.match(p, /const held = \(\) => active\(\) && human\(\) && asking\(\) !== "agent";/, "a hand back stops the input at once");
  assert.match(p, /const driving = \(\) => big\(\) && \(sandbox\(\) \? held\(\) && here\(\) === sessionId\(\) : takeover\(\)\);/);
  // Asked for here by two presses alone, Take over's and one on the screen; and by a hand back that did not happen.
  assert.deepEqual([...p.matchAll(/setHere\((?!null)([^)]*\)?)\)/g)].map((m) => m[1]).sort(), ["id", "id", "sessionId()"]);
  assert.match(p, /const giveBack = \(\) => \{\s*setHere\(null\);/, "closed, another shown, or gone: asked for no more");
  assert.match(p, /inert=\{inBig && driving\(\) \? undefined : true\}/);
  for (const [why, at] of [["closed", /const closeBig = [\s\S]{0,120}?giveBack\(\);/], ["another session", /resetDevice\(\), giveBack\(\)\)/], ["the preview gone", /onCleanup\(giveBack\);/], ["the thread put away", /onPark\(parked, giveBack\);/]]) assert.match(p, at, why);
  assert.doesNotMatch(p, /visibilitychange|"hidden"/, "never as the page is hidden");
  const sync = readFileSync(resolve(SRC, "../../sync/src/disk.ts"), "utf8");
  assert.match(sync, /\n  "integration_session\.takeover",\n/, "never kept to be sent again");
});

test("only a hub that offers them shows these sessions", () => {
  assert.match(source("thread/sessionStore.ts"), /const offered = createMemo\(\(\) => hasFeature\("sandbox_screens"\)\);[\s\S]{0,220}?filter\(\(r\) => !isSandboxScreen\(r\.kind\)\)/);
});

test("no shimmer, no Live, no box drawn round: flat tones, 120ms of opacity, noVNC's own colours nowhere", () => {
  const css = source("thread/cua-preview.css");
  const mine = css.slice(css.indexOf("/* A cloud sandbox's screen. Its OS"));
  assert.ok(mine.length > 1_000);
  assert.doesNotMatch(mine, /shimmer|animation|box-shadow|border:(?!0)|filter|#[0-9a-f]{3,8}\b|\b32px\b/i);
  for (const m of mine.matchAll(/transition:([^;}]*)/g)) assert.equal(m[1], "opacity var(--u-fast,120ms) linear");
  const said = Object.values(JSON.parse(`{${/"live\.takeOver"[\s\S]*?"live\.leaveKeys": "[^"]*"/.exec(readFileSync(resolve(SRC, "i18n/catalogs/en/thread.ts"), "utf8"))[0]}}`));
  assert.ok(!said.includes("Live"));
});
