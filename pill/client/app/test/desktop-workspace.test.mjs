// Whose Pill the desktop app shows (`shell/workspace.ts`), with no page: the shell's bridge read or not, the kept hub in
// each mode (`openHub`), what "this computer" is, which way out is offered where, what counts as in use, and the search
// of Settings.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load, loadMany } from "./ts.mjs";
import { englishWords } from "./i18n-english.mjs";

const [L, W] = await loadMany(["shell/link", "shell/workspace"]);
const PAGE = "http://127.0.0.1:7640";
const fn = async () => ({ ok: true });
const shell = (over = {}) => ({ version: 1, mode: "local", computer: "Studio", local: "used", name: null, entry: null, fault: null, connect: fn, disconnect: fn, useThisComputer: fn, retry: fn, rename: fn, ...over });
const win = (over) => ({ __TAURI_INTERNALS__: {}, __PILL_DESKTOP__: { workspace: shell(over) } });
const RELAY = { url: "https://pill.link/pair/hub_1", mode: "relay", relayUrl: "https://pill.link", hubId: "hub_1", hubKey: "Ab9", device: "dev_1" };
const DIRECT = { url: "wss://studio.example/", device: "dev_1" };

test("the shell's part is read whole or not at all", () => {
  assert.equal(W.desktopWorkspace(win()).mode, "local");
  for (const g of [null, {}, { __PILL_DESKTOP__: {} }, win({ version: 2 }), win({ mode: "hosted" }), win({ connect: undefined }), { get __PILL_DESKTOP__() { throw new Error("no"); } }]) assert.equal(W.desktopWorkspace(g), null);
  assert.equal(W.desktopMode({}), "local", "an older shell, or none");
  assert.deepEqual([W.screensBundled(win()), W.screensBundled(win({ mode: "connected" })), W.screensBundled(win({ mode: "choosing" })), W.screensBundled({})], [false, true, true, false]);
  assert.equal(W.otherName({ name: "  " }), "Another device");
});

test("a shell that fails, refuses or says nothing is one that could not", async () => {
  assert.deepEqual(await W.changed(Promise.resolve({ ok: true })), { ok: true });
  assert.deepEqual(await W.changed(Promise.resolve({ ok: false, why: "busy" })), { ok: false, why: "busy" });
  assert.deepEqual(await W.changed(Promise.reject(new Error("not allowed")), "start"), { ok: false, why: "start" });
  assert.deepEqual(await W.changed(undefined), { ok: false, why: "page" });
});

/** `openHub` in a window of the shell's, with this kept and that token handed over: what the app starts from, and what is kept after. */
async function open(mode, { kept, token = "tok", entry = null } = {}) {
  L.resetHubForTest();
  const store = new Map(kept ? [["pill.hub", JSON.stringify(kept)]] : []);
  Object.assign(globalThis, { __pillTakeDeviceToken: () => token, __PILL_DESKTOP__: { workspace: shell({ mode, entry }) } });
  Object.defineProperty(globalThis, "location", { value: { origin: PAGE }, configurable: true });
  try {
    const s = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) };
    const got = await L.openHub(null, s);
    if (got) L.holdHub(JSON.parse(got), s);
    assert.ok(![...store.values()].some((v) => v.includes("tok")), "no token is kept");
    return got && JSON.parse(got);
  } finally {
    delete globalThis.__pillTakeDeviceToken;
    delete globalThis.__PILL_DESKTOP__;
  }
}

test("the kept hub, in each mode", async () => {
  const own = `${PAGE.replace("http", "ws")}/`;
  // local: the hub at the page's own address, and no other.
  assert.deepEqual(await open("local", { kept: { url: own, v: 2, routes: [1], pinned: "x" } }), { url: own, v: 2, routes: [1], pinned: "x", token: "tok" });
  assert.deepEqual(await open("local", { kept: { ...RELAY, v: 2 } }), { url: own, token: "tok" });
  // connected: the one the shell names; the same keeps its ways, its pin and its device.
  const ways = { v: 2, routes: [{ id: "a" }], pinned: "a", cacheName: "c", keys: { hub: "hpk_1" } };
  for (const entry of [RELAY, DIRECT]) {
    assert.deepEqual(await open("connected", { kept: { ...entry, ...ways }, entry }), { ...entry, ...ways, token: "tok" });
    assert.deepEqual(await open("connected", { entry }), { ...entry, token: "tok" }, "nothing kept");
    assert.deepEqual(await open("connected", { kept: { url: own, ...ways }, entry }), { ...entry, token: "tok" }, "another hub's");
    assert.equal(await open("connected", { kept: { ...entry, ...ways }, entry, token: null }), null, "no token: not signed in");
  }
  assert.deepEqual(await open("connected", { kept: { ...RELAY, hubKey: "Zz1", ...ways }, entry: RELAY }), { ...RELAY, token: "tok" }, "another key on the same relay");
  // choosing: none, whatever is there.
  assert.equal(await open("choosing", { kept: { ...RELAY, ...ways } }), null);
});

test("this computer's own hub: the desktop app while Pill runs here, a browser on loopback until it was moved", () => {
  const is = (w, kept = null, origin = PAGE) => L.hubIsThisComputer(origin, w, kept);
  assert.equal(is(win()), true);
  assert.equal(is(win({ mode: "connected" })), false);
  assert.equal(is(win({ mode: "choosing" })), false);
  assert.equal(is({ __TAURI_INTERNALS__: {} }), true, "an older shell");
  assert.equal(is({}), true);
  assert.equal(is({}, { url: "ws://127.0.0.1:7640/" }), true);
  assert.equal(is({}, { url: "ws://localhost:7640/" }), true);
  assert.equal(is({}, { url: "wss://studio.example/" }), false, "moved");
  assert.equal(is({}, RELAY), false);
  assert.equal(is({}, null, "https://app.pill.link"), false);
  // By any name of its own computer, over plain http alone: the Android app's own page is https://localhost.
  for (const at of ["http://127.0.0.1:7640", "http://localhost:7640", "http://[::1]:7640", "http://localhost"]) {
    assert.equal(is({}, null, at), true, at);
    assert.equal(is({}, { url: `${at.replace("http", "ws")}/` }, at), true, `${at}, its own hub kept`);
    assert.equal(is({}, { url: "wss://studio.example/" }, at), false, `${at} moved`);
    assert.equal(is({}, RELAY, at), false, `${at} moved, by a relay`);
  }
  for (const at of ["https://localhost", "https://localhost:7640", "capacitor://localhost", "http://192.168.1.20:7640", "http://studio.tail1.ts.net:7640", "http://localhost.example", "http://pill.localhost:7640", "null", ""]) assert.equal(is({}, null, at), false, at);
});

test("a window that signs itself in again: the desktop app's, never a browser at localhost, which is offered it", () => {
  const signs = (w, kept = null, origin = PAGE) => L.signsItselfIn(origin, w, kept);
  assert.deepEqual([signs(win()), signs(win({ mode: "connected" })), signs(win({ mode: "choosing" }))], [true, false, false]);
  assert.equal(signs({}, { url: "wss://studio.example/" }), false);
  for (const at of ["http://localhost:7640", "http://[::1]:7640", "https://localhost", "https://app.pill.link"]) assert.equal(signs({}, null, at), false, at);
  for (const file of ["shell/HealthPanel.tsx", "shell/InitialSync.tsx"]) {
    const src = readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8");
    assert.ok(src.includes("signsItselfIn()") && !src.includes("hubIsThisComputer"), file);
  }
});

test("a page on its hub's own computer: a plain browser by any name of it too, never one that shows another device's Pill", () => {
  const on = (w, kept = null, origin = PAGE) => L.onHubsComputer(origin, w, kept);
  assert.deepEqual([on(win()), on(win({ mode: "connected" })), on(win({ mode: "choosing" }))], [true, false, false]);
  for (const at of ["http://localhost:7640", "http://127.0.0.1:7640", "http://[::1]:7640"]) {
    assert.equal(on({}, null, at), true, at);
    for (const url of ["ws://localhost:7640/", "ws://127.0.0.1:7640/", "ws://[::1]:7640/"]) assert.equal(on({}, { url }, at), true, `${at} ${url}`);
    assert.equal(on({}, { url: "wss://studio.example/" }, at), false, `${at} moved`);
    assert.equal(on({}, RELAY, at), false, `${at} moved, by a relay`);
  }
  for (const at of ["https://app.pill.link", "http://192.168.1.20:7640", "http://studio.tail1.ts.net:7640", "http://localhost.example", ""]) assert.equal(on({}, null, at), false, at);
  // Every place that offers something of that computer's own asks this, and none the page's address alone.
  for (const file of ["settings/DeviceConnections.tsx", "onboarding/flow/Agent.tsx", "onboarding/AgentStep.tsx"]) {
    const src = readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8");
    assert.ok(src.includes("onHubsComputer()") && !src.includes("location.hostname"), file);
  }
});

test("choosing again where the sign-in could not be read lets go of all that is kept of the other device", async () => {
  const store = (kept) => ({ kept, getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) });
  const s = store(new Map([["pill.hub", JSON.stringify({ ...RELAY, cacheName: "copy-1" })]]));
  const deleted = [], cleared = [];
  const idb = { deleteDatabase: (n) => { deleted.push(n); const r = {}; setTimeout(() => r.onsuccess?.(), 0); return r; } };
  L.resetHubForTest();
  L.noteKeptHub(s);
  await L.signOutHere({ revoke: null, device: null, store: s, idb, copy: L.keptCopyName, clearDrafts: () => cleared.push("drafts"), clearCaches: () => cleared.push("pictures"), clearFrecency: () => cleared.push("recent"), reload: (another) => cleared.push(another) });
  assert.equal(s.kept.size, 0);
  assert.deepEqual(deleted, ["pill-sync:copy-1", "pill-sidebar-pages"]);
  assert.deepEqual(cleared, ["drafts", "pictures", "recent", false]);
  L.noteKeptHub({ getItem() { throw new Error("blocked"); } });
  L.resetHubForTest();
});

test("what letting go of the other device means, in one paragraph", () => {
  assert.equal(W.leaveWords("Studio Mac", 0, "this Mac"), "Everything stays on Studio Mac. This Mac has to be paired again to reconnect.");
  assert.equal(W.leaveWords("Studio Mac", 1, "this Mac"), "1 change not sent yet is lost. Everything else stays on Studio Mac. This Mac has to be paired again to reconnect.");
  assert.equal(W.leaveWords("the other device", 2, "this PC"), "2 changes not sent yet are lost. Everything else stays on the other device. This PC has to be paired again to reconnect.");
});

test("no pairing that still holds is let go of unasked", () => {
  const read = (file) => readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8");
  for (const file of ["onboarding/flow/Choosing.tsx", "shell/InitialSync.tsx", "settings/ConnectedTo.tsx", "settings/Devices.tsx"]) assert.ok(read(file).includes("<DisconnectOther ") && !read(file).includes("leaveOther"), file);
});

test("a way out wherever the Pill is another device's, and none that would not hold", () => {
  const out = (w, own, phone = false, origin = PAGE) => L.offersSignOutHere(phone, origin, w, own);
  assert.deepEqual([out(win(), true), out(win(), false)], [false, false], "Pill runs here");
  assert.deepEqual([out(win({ mode: "connected" }), true), out(win({ mode: "connected" }), false)], [true, false], "this device's own page alone");
  assert.equal(out({}, false, true, "capacitor://localhost"), true);
  assert.equal(out({}, false, false, "https://app.pill.link"), true);
  assert.equal(L.showSignInAgain("Signed out", false), true);
  assert.equal(L.showSignInAgain("Signed out", true), false);
  assert.equal(L.showSignInAgain("Offline", false), false);
});

test("in use: anything that would stop, and anything not known yet", () => {
  const none = { ready: false, threads: 0, projects: 0, others: 0 };
  assert.equal(W.inUse(none), false);
  for (const k of Object.keys(none)) assert.equal(W.inUse({ ...none, [k]: undefined }), true, `${k} not known`);
  for (const [k, v] of [["ready", true], ["threads", 1], ["projects", 2], ["others", 1]]) assert.equal(W.inUse({ ...none, [k]: v }), true, k);
});

test("what stops here, a line for each kind there is", async () => {
  const src = readFileSync(new URL("../src/onboarding/flow/here.tsx", import.meta.url), "utf8");
  const from = src.indexOf("const names = "), to = src.indexOf("/** Signed out of the hub this browser is on");
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(src.slice(from, to), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  // Its words in English, as the catalog has them, and the names one after another as `listOf` joins them.
  const words = Object.fromEntries([...englishWords()].filter(([key]) => /^onboarding\.(?:stops|list)\.|^common\.routines$/.test(key)));
  const says = `const words = ${JSON.stringify(words)}; const t = (key, given = {}) => words[key].replace(/\\{(\\w+)\\}/g, (_, p) => given[p]); const listOf = (names) => names.join(t("onboarding.list.sep"));`;
  const { stopsHere } = await import(`data:text/javascript,${encodeURIComponent(`${says}\n${js}`)}`);
  const nothing = { working: 0, routines: 0, channels: [], devices: [] };
  assert.deepEqual(stopsHere(nothing), []);
  assert.deepEqual(stopsHere({ working: 3, routines: 5, channels: ["Telegram", "WhatsApp", "Telegram"], devices: ["iPhone", "iPad"] }), [
    { k: "Working now", v: "3 threads stop" },
    { k: "Routines", v: "5 pause" },
    { k: "Channels", v: "Telegram, WhatsApp stop replying" },
    { k: "Other devices", v: "iPhone, iPad disconnect" },
  ]);
  assert.deepEqual(stopsHere({ working: 1, routines: 1, channels: ["Telegram"], devices: ["iPhone"] }).map((r) => r.v), ["1 thread stops", "1 pauses", "Telegram stops replying", "iPhone disconnects"]);
});

test("a channel stops replying only where it does reply", async () => {
  const src = readFileSync(new URL("../src/settings/channelPlugins.ts", import.meta.url), "utf8");
  const pick = (name) => src.match(new RegExp(`export const ${name} = [^\\n]+`))[0].replace(/\(channel: Row\): boolean/, "(channel)").replace(/ as Row/g, "");
  const { channelReplies } = await import(`data:text/javascript,${encodeURIComponent(`const str = (v) => (typeof v === "string" ? v : "");\n${pick("placedAway")}\n${pick("channelReplies")}`)}`);
  assert.equal(channelReplies({}), true);
  assert.equal(channelReplies({ line: { paused: false } }), true);
  assert.equal(channelReplies({ line: { paused: true } }), false, "off");
  assert.equal(channelReplies({ setting_up: true }), false, "still being set up");
  assert.equal(channelReplies({ place: "plc_1" }), false, "set to a place, where it does not run");
});

test("Settings' search finds Connected to only where General draws it", async () => {
  const { generalFinds } = await load("settings/findSettings");
  const row = { name: "Connected to", words: "connect another device computer change switch reset start over choose again sign out disconnect log out", path: [] };
  const names = (opts) => generalFinds([], opts).map((f) => f.name);
  assert.ok(names({ connected: row, signOutHere: false }).includes("Connected to"));
  assert.equal(names({ connected: row }).filter((n) => n === "Connected to").length, 1);
  assert.ok(!readFileSync(new URL("../src/settings/Devices.tsx", import.meta.url), "utf8").includes("CONNECTED_FINDS"), "and once: Devices lists none of its own");
  assert.ok(!names({ connected: null }).includes("Connected to") && !names().includes("Connected to"));
});
