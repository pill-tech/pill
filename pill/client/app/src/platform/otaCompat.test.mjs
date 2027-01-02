// The web client in an app older than it. Every release's screens are offered to iOS and Android apps installed long
// before (`min_native_version` in `pill/mobile/ota-compat.json`), so what the page asks of `PillNative` may not be there.
// Here the bridge runs over a stand-in for such an app: the methods `pill/mobile/bridge-contract.json` says it has answer,
// and any newer one is refused as Capacitor refuses it (`UNIMPLEMENTED`), or is not there at all.
//
// A method marked `fallback_safe` in the contract has a case in `FALLBACK`: what the page makes of an app without it. One
// marked so with no case fails here, so the mark is never only said.
//
//   node --test src/platform/otaCompat.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "../../test/ts.mjs";
import { check, compareVersions, introducedIn, webProblems } from "../../../../scripts/check-mobile-ota-compat.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const MOBILE = resolve(HERE, "../../../../mobile");
const json = (name) => JSON.parse(readFileSync(resolve(MOBILE, name), "utf8"));
const [COMPAT, CONTRACT] = [json("ota-compat.json"), json("bridge-contract.json")];
const MIN = COMPAT.min_native_version;

/** The folder's `index.ts`, which the loader takes by its own name alone. */
const PLATFORM = { "../platform": 'import { getPlatform, isConnectOnly } from "../platform/index";' };
const [platform, native, boot, logic, stream, front] = await loadMany(["platform/index", "platform/native", "shell/mobileOtaBoot", "shell/mobileOtaLogic", "files/relayStream", "platform/foreground"], PLATFORM);

const STAGED = { version: "1.0.7", commit: "0123456789ab", manifestSeq: 9, headline: "New", notes: "## New", publishedAt: 1_798_000_000 };
const UUID = "0f0e0d0c-0b0a-4908-8706-050403020100";
const TOKEN = "ab".repeat(32);
const STREAM = `https://hub.example.com/files/stream/${TOKEN}`;
const CAPTURE = { host: "127.0.0.1", port: 1455, path: "/cb", state: "s", ttl_ms: 60_000 };

const SIGN_IN = "https://auth.example.com/authorize?state=s";

/** What an app that has a method answers it, where the page reads the answer. */
const ANSWERS = {
  vaultGet: { value: "tok" },
  pushPermission: { state: "granted" },
  quickAnswersTake: { answers: [{ askId: "ask_1", value: "yes", at: 1 }] },
  quickRepliesRead: { replies: [] },
  notifyLocal: { shown: true },
  biometricsAvailable: { kind: "face", secure: false },
  biometricsAuthenticate: { ok: true },
  qrScan: { text: "pill://pair" },
  shareOut: { completed: true },
  getPendingShare: { share: { text: "words", batchId: UUID, files: [{ id: UUID, name: "a.txt", mime: "text/plain", size: 2 }] } },
  shareFileReadChunk: { data: "aGk=", eof: true },
  getPendingIntent: { intent: { action: "inbox" } },
  keyboardInset: { height: 300 },
  voiceRequestPermission: { state: "granted" },
  appUrlOpen: { url: "pill://inbox/ask_1" },
  setSelectionActions: { supported: true },
  fileSaveFromUrl: { completed: true },
  fileSaveBegin: { id: UUID },
  fileSaveFinish: { completed: true },
  mediaProxyInfo: { port: 40123, token: TOKEN },
  hubBridgeInfo: { port: 40124, token: TOKEN },
  oauthCaptureStart: { status: "listening", id: "c1", port: 1455 },
  oauthCaptureCancel: { cancelled: true },
  oauthLinkReady: { ready: true },
  oauthAuthSessionStart: { status: "caught", query: "code=c&state=s" },
  widgetsSync: { ok: true },
  widgetsClear: { ok: true },
  otaGetState: { enabled: true, channel: "stable", nativeVersion: MIN, bundledVersion: MIN, activeVersion: MIN, usingOta: false, checking: false, staged: STAGED, lastCheckedAt: 1, lastError: null, rolledBackFrom: null },
  otaApplyStaged: { applied: true },
  otaConfirmBoot: { confirmed: true },
  otaRollbackToBundled: { rolledBack: true },
  clipboardWrite: { ok: true },
  clipboardRead: { status: "ok", text: "words" },
  buildNotices: { notices: [{ file: "NOTICES-app.txt", name: "App", text: "words" }] },
  requestReview: { requested: true },
  offstageOpen: { sessionId: "s1", drawn: true, title: "", blurb: "" },
  offstagePaint: { pngBase64: "AAAA" },
};
ANSWERS.otaCheckNow = ANSWERS.otaGetState;

/** Whether an app of `version` on `kind` has a method or an event. */
const has = (entry, kind, version) => entry.platforms.includes(kind) && compareVersions(introducedIn(entry, kind), version) <= 0;

/**
 * An installed app of `version` on `kind`: its methods answer, less those in `without`. The rest are, as `shape` says,
 * `proxy` (Capacitor's plugin proxy: a function for every name, refused when called) or `plain` (not there).
 */
function shell(kind, { version = MIN, without = [], shape = "proxy", answers = {} } = {}) {
  const calls = [];
  const refused = [];
  const listeners = new Map();
  const target = {
    addListener: async (event, fn) => {
      listeners.set(event, fn);
      return { remove: () => listeners.delete(event) };
    },
  };
  for (const [name, entry] of Object.entries(CONTRACT.methods)) {
    if (!has(entry, kind, version) || without.includes(name)) continue;
    target[name] = async (args) => {
      calls.push([name, args]);
      const answer = answers[name] ?? ANSWERS[name] ?? {};
      return typeof answer === "function" ? answer(args) : answer;
    };
  }
  const plugin = shape === "plain" ? target : new Proxy(target, {
    get: (t, name) => t[name] ?? (typeof name === "symbol" || name === "then" ? undefined : async () => {
      refused.push(name);
      throw Object.assign(new Error(`"PillNative.${name}()" is not implemented on ${kind}`), { code: "UNIMPLEMENTED" });
    }),
  });
  const Capacitor = { isNativePlatform: () => true, getPlatform: () => kind, registerPlugin: (name) => (assert.equal(name, "PillNative"), plugin) };
  return { plugin, Capacitor, calls, refused, listeners, bridge: native.createNativeBridge(kind, plugin) };
}

const SHAPES = ["proxy", "plain"];
const KINDS = ["ios", "android"];
const failed = { outcome: "failed" };
const blob = () => new Blob(["hi"]);
const off = { enabled: false, channel: null, nativeVersion: "", bundledVersion: "", activeVersion: "", usingOta: false, checking: false, staged: null, lastCheckedAt: null, lastError: null, rolledBackFrom: null };

/** What the app's view that is never shown is asked; where it has none, or not all of it, the page draws the file itself. */
const DRAWING = { code: "run()", as: "drawing", text: "<svg/>", side: 640, timeoutMs: 5_000 };
const drawsBy = (ask) => async (_, s) => {
  const view = native.phoneOffstage(s.Capacitor);
  return view ? ask(view).then(() => "drawn there", (e) => (assert.match(e.message, /not implemented/), "drawn here")) : "drawn here";
};

/** Each method the page can do without: what it asks, and what it makes of an app that has not got it. */
const FALLBACK = {
  pushPermission: [(b) => b.push.permission(true), "denied"],
  pushRegister: [(b) => b.push.register("hub_1", "dev_1"), null],
  pushUnregister: [(b) => b.push.unregister(), false],
  quickAnswersTake: [(b) => b.push.takeQuickAnswers(), []],
  // Not read, which is not the same as none waiting.
  quickRepliesRead: [(b) => b.push.quickReplies("hub_1"), null],
  quickRepliesDone: [(b) => b.push.quickRepliesDone({ sent: [], refused: [] }), undefined],
  notifyLocal: [(b) => b.push.notifyLocal({ title: "Hi", body: "" }), false],
  biometricsAvailable: [async (b) => [await b.biometrics.available(), await b.biometrics.deviceSecure()], ["none", true]],
  biometricsAuthenticate: [(b) => b.biometrics.authenticate("why"), false],
  // Said as a scan that failed, which the sign-in page catches (`QrScanError`); not there at all, as one put away.
  qrScan: [(b) => b.scanQr().catch((e) => (assert.ok(e instanceof platform.QrScanError), e.reason)), { proxy: "error", plain: null }],
  hapticsImpact: [(b) => b.haptics.impact(), undefined],
  hapticsNotify: [(b) => b.haptics.notify("success"), undefined],
  hapticsSelection: [(b) => b.haptics.selection(), undefined],
  shareOut: [(b) => b.share.out({ text: "words" }), false],
  getPendingShare: [(b) => b.share.pending(), null],
  // The words come; the file that could not be read is counted, never dropped in silence.
  shareFileReadChunk: [(b) => b.share.pending(), { text: "words", missingFiles: 1 }],
  shareFileRelease: [async (b) => (await b.share.pending()).text, "words"],
  // Not kept: the pictures that went with it are not counted as sent.
  syncShareTargets: [(b) => b.share.syncTargets({ projects: [] }), false],
  getPendingIntent: [(b) => b.intents.pending(), null],
  keyboardInset: [(b) => b.keyboard.inset(), 0],
  voiceRequestPermission: [(b) => b.voice.requestPermission(), "denied"],
  appUrlOpen: [(b) => b.links.launch(), null],
  setAppearance: [(b) => b.appearance.setMode("ink", true, "#101010"), undefined],
  setSelectionActions: [async (b) => (await b.selectionMenu?.setActions({ cite: true, vocab: true })) ?? false, false],
  fileSaveFromUrl: [(b) => b.files.saveFromUrl({ url: STREAM, name: "a.txt" }), failed],
  fileSaveBegin: [(b) => b.files.saveBlob({ blob: blob(), name: "a.txt" }), failed],
  fileSaveChunk: [(b) => b.files.saveBlob({ blob: blob(), name: "a.txt" }), failed],
  fileSaveFinish: [(b) => b.files.saveBlob({ blob: blob(), name: "a.txt" }), failed],
  // Asked for only once a save has failed. The five go together: not there at all, the page saves by itself.
  fileSaveAbort: [(b) => b.files.saveBlob({ blob: blob(), name: "a.txt" }), failed, { fileSaveChunk: () => Promise.reject(new Error("WRITE")) }],
  mediaProxyInfo: [(_, s) => stream.mediaProxyInfo({ Capacitor: s.Capacitor }), null],
  hubBridgeInfo: [async (b) => (await b.plainWay?.()) ?? null, null],
  oauthCaptureStart: [(b) => b.oauthCaptureStart(CAPTURE), { status: "unavailable" }],
  oauthCaptureCancel: [(b) => b.oauthCaptureCancel("c1"), { cancelled: false }],
  // Not ready, so its sign-in comes back to loopback, and the page asks no app from before it to open one by its link.
  oauthLinkReady: [async (b) => (await b.oauthLink?.ready()) ?? false, false],
  oauthAuthSessionStart: [async (b) => (await b.oauthLink?.open(SIGN_IN)) ?? { status: "error" }, { status: "error" }],
  widgetsSync: [async (b) => (await b.widgets?.sync("{}")) ?? false, false],
  widgetsClear: [(b) => b.widgets.clear(), false],
  otaGetState: [(b) => b.otaGetState(), off],
  // The state is still read where the check itself is refused.
  otaCheckNow: [async (b) => (await b.otaCheckNow()).staged?.version, STAGED.version],
  otaApplyStaged: [(b) => b.otaApplyStaged(), { applied: false }],
  otaRollbackToBundled: [(b) => b.otaRollbackToBundled(), { rolledBack: false }],
  clipboardWrite: [async (b) => (await b.clipboard?.write("words", true)) ?? null, null],
  clipboardRead: [async (b) => (await b.clipboard?.read()) ?? null, null],
  // No row for them in Open Source Licenses, and nothing said.
  buildNotices: [async (b) => (await b.notices?.()) ?? [], []],
  requestReview: [async (b) => (await b.review?.request()) ?? false, false],
  offstageOpen: [drawsBy((v) => v.open(DRAWING)), "drawn here"],
  offstagePaint: [drawsBy((v) => v.paint({ sessionId: "s1", across: 8, down: 8, x: 0, y: 0, w: 8, h: 8, timeoutMs: 5_000 })), "drawn here"],
  offstageClose: [drawsBy((v) => v.close({ kill: true })), "drawn here"],
};
/** `fallback_safe`, and called by nothing in the web app: a case is needed as soon as one is. */
const UNUSED = [];

test("the contract holds for this web client, and every fallback it claims has a case here", () => {
  assert.deepEqual(check().problems, []);
  const safe = Object.entries(CONTRACT.methods).filter(([, m]) => m.fallback_safe).map(([n]) => n);
  assert.deepEqual([...Object.keys(FALLBACK), ...UNUSED].sort(), safe.sort());
  const src = ["platform/native.ts", "files/relayStream.ts"].map((p) => readFileSync(resolve(HERE, "..", p), "utf8")).join("\n");
  for (const n of UNUSED) assert.ok(!src.includes(n), `${n} is called now: give it a case`);
});

test("the oldest app here is that app as it was built", () => {
  // Out of the contract's versions above, and out of the commit it was built from (`native-shells.json`).
  const { shells } = json("native-shells.json");
  assert.ok(shells[MIN], `${MIN} is an app that is out`);
  for (const [version, built] of Object.entries(shells)) {
    for (const kind of KINDS) {
      for (const list of ["methods", "events"]) assert.deepEqual(Object.entries(CONTRACT[list]).filter(([, e]) => has(e, kind, version)).map(([n]) => n).sort(), [...built[kind][list]].sort(), `${version} ${kind} ${list}`);
    }
  }
});

for (const [name, [ask, want, answers]] of Object.entries(FALLBACK)) {
  test(`an app without ${name}: the page does without it`, async () => {
    for (const kind of KINDS) {
      for (const shape of SHAPES) {
        const s = shell(kind, { without: [name], shape, answers });
        const expected = want && typeof want === "object" && "proxy" in want ? want[shape] : want;
        assert.deepEqual(await ask(s.bridge, s), expected, `${kind}, ${shape}`);
        // It was that method the page went without: refused when asked, or seen not to be there.
        assert.ok(s.refused.every((n) => n === name), `${kind}, ${shape}: ${s.refused}`);
        assert.ok(!s.calls.some(([n]) => n === name));
        if (shape === "proxy" && CONTRACT.methods[name].platforms.includes(kind)) assert.deepEqual([...new Set(s.refused)], [name], kind);
      }
    }
  });
}

test("with the method there each case asks for it, so none passes by asking nothing", async () => {
  for (const kind of KINDS) {
    for (const [name, [ask, , answers]] of Object.entries(FALLBACK)) {
      if (!CONTRACT.methods[name].platforms.includes(kind)) continue;
      const s = shell(kind, { version: COMPAT.current_native_version, answers });
      await ask(s.bridge, s);
      assert.ok(s.calls.some(([n]) => n === name), `${kind}: ${name} was never asked for`);
    }
  }
});

test(`an app of ${MIN}, the oldest an update is offered to, has every method the page cannot do without`, async () => {
  const needed = Object.entries(CONTRACT.methods).filter(([, m]) => !m.fallback_safe).map(([n]) => n);
  assert.ok(needed.includes("vaultGet") && needed.includes("otaConfirmBoot"));
  for (const kind of KINDS) {
    const { bridge: b, calls, refused } = shell(kind);
    assert.equal(await b.vault.set("hub.token", "tok"), true);
    assert.equal(await b.vault.get("hub.token"), "tok");
    assert.equal(await b.vault.delete("hub.token"), true);
    assert.deepEqual(await b.otaConfirmBoot(), { confirmed: true });
    assert.deepEqual([...new Set(calls.map(([n]) => n))].sort(), needed.sort(), "each needed method is asked for here");
    assert.deepEqual(refused, []);
  }
});

test("an app without a needed method says so, and never as if it had worked", async () => {
  for (const kind of KINDS) {
    for (const shape of SHAPES) {
      const { bridge: b } = shell(kind, { shape, without: ["vaultGet", "vaultSet", "vaultDelete", "otaConfirmBoot"] });
      assert.equal(await b.vault.set("hub.token", "tok"), false);
      assert.equal(await b.vault.get("hub.token"), null);
      assert.equal(await b.vault.delete("hub.token"), false);
      assert.deepEqual(await b.otaConfirmBoot(), { confirmed: false });
    }
  }
  // And no release may ask for one the oldest app lacks: the guard stops it, until the floor is raised.
  const later = structuredClone(CONTRACT);
  later.methods.vaultGet.introduced_in = "9.0.0";
  const uses = [["native.ts", { methods: new Set(["vaultGet"]), events: new Set(), problems: [] }]];
  assert.match(webProblems(uses, later, COMPAT).join("\n"), /calls vaultGet, which apps before 9\.0\.0 lack/);
  assert.deepEqual(webProblems(uses, later, { ...COMPAT, min_native_version: "9.0.0" }), []);
});

test("an app with no method at all, or no plugin: every call settles, none throws but the scan it says of", async () => {
  const all = Object.keys(CONTRACT.methods);
  for (const kind of KINDS) {
    const apps = [...SHAPES.map((shape) => shell(kind, { shape, without: all })), { bridge: native.createNativeBridge(kind, null), Capacitor: undefined }];
    for (const s of apps) {
      for (const [name, [ask]] of Object.entries(FALLBACK)) {
        // Nothing is waiting to be read, or cleared, where the app has none of it.
        if (["shareFileRelease", "widgetsClear"].includes(name)) continue;
        await ask(s.bridge, s);
      }
      assert.deepEqual(await s.bridge.otaCheckNow(), off);
      assert.equal((await s.bridge.widgets?.clear()) ?? false, false);
    }
  }
});

test("a listener for an event an app never sends is quiet, and is taken off", async () => {
  for (const kind of KINDS) {
    const { bridge: b, listeners, plugin } = shell(kind);
    const none = () => assert.fail("nothing was sent");
    const offs = [b.push.onQuickReply(none), b.push.onTokenChange(none), b.keyboard.onInset(none), b.links.onOpen(none), b.selectionMenu.onAction(none), b.onOauthCapture(none), b.onResume(none), b.onBackground(none), b.onOtaStateChanged(none)];
    await new Promise((r) => setTimeout(r, 0));
    // `fileSaveReady` is listened for only while a file is saved.
    assert.deepEqual([...listeners.keys(), "fileSaveReady"].sort(), Object.keys(CONTRACT.events).sort());
    offs.forEach((undo) => undo());
    assert.equal(listeners.size, 0);
    // An app whose bridge refuses the listener itself.
    for (const addListener of [undefined, () => Promise.reject(new Error("no")), () => { throw new Error("no"); }]) {
      const undo = native.createNativeBridge(kind, { ...plugin, addListener }).onOtaStateChanged(none);
      await new Promise((r) => setTimeout(r, 0));
      undo();
    }
  }
});

test("what older apps leave out of an answer or an event is read as it always was", async () => {
  const { bridge: b, listeners } = shell("ios", { answers: { biometricsAvailable: { kind: "face" }, otaGetState: { enabled: true, channel: "stable", activeVersion: "1.0.2", staged: { version: "1.0.7" } } } });
  assert.equal(await b.biometrics.deviceSecure(), true);
  // The update's state with no more than its first fields, and one of an app that takes none at all.
  assert.deepEqual(await b.otaGetState(), { ...off, enabled: true, channel: "stable", activeVersion: "1.0.2", staged: { version: "1.0.7", commit: "", manifestSeq: 0, headline: null, notes: null, publishedAt: 0 } });
  const got = [];
  b.onResume((how) => got.push(how));
  b.keyboard.onInset((...said) => got.push(said));
  b.onOtaStateChanged((state) => got.push(state));
  await new Promise((r) => setTimeout(r, 0));
  listeners.get("resume")({});
  listeners.get("keyboardInset")({ height: 300 });
  for (const odd of [{}, null, { enabled: "yes" }]) listeners.get("otaStateChanged")(odd);
  assert.deepEqual(got, [{ fromBackground: true }, [300, undefined]]);
});

test("every app that is out, none of which says it was put away: iOS's grace ending says it, and the page's own word on both", async () => {
  const shells = Object.keys(json("native-shells.json").shells);
  assert.ok(shells.length >= 3);
  for (const version of [...shells, COMPAT.current_native_version]) {
    for (const kind of KINDS) {
      const { plugin, listeners } = shell(kind, { version });
      const page = Object.assign(new EventTarget(), { visibilityState: "visible" });
      const win = new EventTarget();
      const fg = front.createForeground(() => ({ document: page, window: win, platform: native.createNativeBridge(kind, plugin, win) }));
      const got = [];
      const undo = fg.onEvent((e) => got.push(e.kind));
      await new Promise((r) => setTimeout(r, 0));
      const at = `${kind} ${version}`;
      const see = (v) => ((page.visibilityState = v), page.dispatchEvent(new Event("visibilitychange")));
      see("hidden");
      listeners.get("resume")({ fromBackground: true });
      assert.equal(fg.isForeground(), true, `${at}: the app is believed over its page`);
      if (has(CONTRACT.events.background, kind, version)) {
        listeners.get("background")({});
        assert.equal(fg.isForeground(), false, `${at}: said at once`);
      }
      if (kind === "ios") {
        win.dispatchEvent(new Event("pillbackgroundexpiring"));
        assert.equal(fg.isForeground(), false, `${at}: said as the grace ends, at the latest`);
      }
      // The page's own word, on every app.
      see("visible");
      assert.equal(fg.isForeground(), true, at);
      see("hidden");
      assert.equal(fg.isForeground(), false, at);
      see("visible");
      win.dispatchEvent(new Event("pagehide"));
      assert.equal(fg.isForeground(), false, at);
      undo();
      assert.equal(listeners.size, 0, `${at}: let go`);
    }
  }
});

test("foss, which takes no updates, is read as off and offered none, whatever it says beside it", async () => {
  // As `src/foss`'s PillOta says it.
  const state = { enabled: false, nativeVersion: "1.0.2", bundledVersion: "1.0.2", activeVersion: "1.0.2", usingOta: false, checking: false, channel: null, staged: null, lastCheckedAt: null, lastError: null, rolledBackFrom: null };
  for (const said of [state, { ...state, staged: STAGED }]) {
    const { bridge: b, listeners } = shell("android", { answers: { otaGetState: said, otaCheckNow: said, otaApplyStaged: { applied: false }, otaConfirmBoot: { confirmed: false }, otaRollbackToBundled: { rolledBack: false } } });
    assert.deepEqual([await b.otaGetState(), await b.otaCheckNow()], [off, off]);
    assert.deepEqual([await b.otaApplyStaged(), await b.otaConfirmBoot(), await b.otaRollbackToBundled()], [{ applied: false }, { confirmed: false }, { rolledBack: false }]);
    const { prompter, prompts } = offers(b);
    b.onOtaStateChanged((s) => prompter.heard(s));
    await new Promise((r) => setTimeout(r, 0));
    listeners.get("otaStateChanged")(said);
    assert.ok(prompts.length && prompts.every((p) => p.staged === null));
  }
});

/** The page's offer of a staged update, over a bridge. */
function offers(bridge) {
  const prompts = [];
  const prompter = logic.makeOtaPrompter({ held: () => false, apply: () => bridge.otaApplyStaged(), changed: (p) => prompts.push(p), lost: () => prompts.push("lost"), later: () => () => {} });
  return { prompter, prompts };
}

test("a staged update is offered and taken in the oldest app, and one that cannot put it in says it failed", async () => {
  for (const kind of KINDS) {
    const { bridge: b } = shell(kind);
    const taken = offers(b);
    taken.prompter.heard(await b.otaGetState());
    assert.deepEqual(taken.prompts.at(-1), { staged: STAGED, phase: "idle" });
    await taken.prompter.update();
    assert.equal(taken.prompts.at(-1).phase, "applying", "the new screens load over this page");

    const { bridge: old } = shell(kind, { without: ["otaApplyStaged"] });
    const stuck = offers(old);
    stuck.prompter.heard(await old.otaGetState());
    await stuck.prompter.update();
    assert.deepEqual(stuck.prompts.at(-1), { staged: STAGED, phase: "failed" });
  }
});

test("the page says once that it started, and an app that does not take it stops nothing", async () => {
  const boots = async (Capacitor) => {
    // Its own copy of the modules: a page says it once.
    const [p, m] = await loadMany(["platform/index", "shell/mobileOtaBoot"], PLATFORM);
    globalThis.Capacitor = Capacitor;
    p.resetPlatform();
    try {
      m.confirmMobileOtaBoot();
      m.confirmMobileOtaBoot();
      await new Promise((r) => setTimeout(r, 0));
      return p.getPlatform().kind;
    } finally {
      delete globalThis.Capacitor;
    }
  };
  const unhandled = [];
  const heard = (e) => unhandled.push(e);
  process.on("unhandledRejection", heard);
  try {
    for (const kind of KINDS) {
      const oldest = shell(kind);
      assert.equal(await boots(oldest.Capacitor), kind);
      assert.deepEqual(oldest.calls, [["otaConfirmBoot", {}]]);
      for (const shape of SHAPES) {
        const before = shell(kind, { shape, without: Object.keys(CONTRACT.methods).filter((n) => n.startsWith("ota")) });
        assert.equal(await boots(before.Capacitor), kind);
        assert.deepEqual(before.calls, []);
      }
      // One that never answers holds nothing up: nobody waits on it.
      assert.equal(await boots(shell(kind, { answers: { otaConfirmBoot: () => new Promise(() => {}) } }).Capacitor), kind);
    }
    await new Promise((r) => setTimeout(r, 0));
    assert.deepEqual(unhandled, []);
  } finally {
    process.off("unhandledRejection", heard);
  }
  // In a browser it says nothing.
  assert.equal(typeof boot.confirmMobileOtaBoot, "function");
  assert.doesNotThrow(() => boot.confirmMobileOtaBoot());
});

test("what the page waits for as it starts ends by itself, though the app never answers", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const never = () => new Promise(() => {});
  const s = shell("android", { answers: { hubBridgeInfo: never, mediaProxyInfo: never } });
  const waits = [s.bridge.plainWay(), stream.mediaProxyInfo({ Capacitor: s.Capacitor })];
  await Promise.resolve();
  t.mock.timers.tick(60_000);
  assert.deepEqual(await Promise.all(waits), [null, null]);
});
