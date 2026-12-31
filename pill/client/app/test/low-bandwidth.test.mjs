// Low-bandwidth mode's plain parts (src/lowBandwidth.ts, shell/link.ts, md/PictureTile.tsx, files/threadFile.ts): what is
// said beside the health mark and in what order, a round trip as it is said, a double tap, what a held picture's tile says
// of it, the loads asked for that are stopped together, and that a file's start is all that is read of a large one. The
// tile itself, the cards and the library on the real app: low-bandwidth-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { asEnglish } from "./i18n-english.mjs";
import { load, loadMany } from "./ts.mjs";

const L = await load("lowBandwidth");
const K = await load("shell/link");
const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");

test("beside the health mark: a fault says itself, then the line settling, then Pill updating, then low bandwidth", () => {
  const all = { well: true, syncing: "Syncing 34%", updating: "Updating Pill to 1.0.3", low: "Low bandwidth" };
  assert.equal(K.healthNote({ ...all, well: false }), null, "a fault: its own words stand alone");
  assert.equal(K.healthNote(all), "Syncing 34%");
  assert.equal(K.healthNote({ ...all, syncing: null }), "Updating Pill to 1.0.3");
  assert.equal(K.healthNote({ ...all, syncing: null, updating: null }), "Low bandwidth");
  assert.equal(K.healthNote({ well: true, syncing: null, updating: null, low: null }), null);
});

test("Low bandwidth is said only on an open line, taken as slow, of a hub that offers it", () => {
  const yes = { offered: true, open: true, slow: true };
  assert.equal(K.lowBandwidthNote(yes), "Low bandwidth");
  for (const k of Object.keys(yes)) assert.equal(K.lowBandwidthNote({ ...yes, [k]: false }), null, k);
});

test("beside it: why it is on, and the line's round trip once one was measured", () => {
  assert.deepEqual([K.lowBandwidthFacts("auto", 920), K.lowBandwidthFacts("on", null)], ["Auto · 920 ms", "On"]);
});

test("it is never a fault: the phone's More takes its dot from `well` alone", () => {
  const well = /const well = \(\) => \{[\s\S]*?\n  \};/.exec(src("shell/Sidebar.tsx"))[0];
  assert.doesNotMatch(well, /low|bandwidth/i);
});

test("a round trip as it is said: to the nearest 10 from 100 up, and only while one is known", () => {
  assert.deepEqual([4, 42.4, 99.4, 100, 104, 105, 918, 924, 1234].map(L.roundTrip), [4, 42, 99, 100, 100, 110, 920, 920, 1230]);
  assert.equal(L.lineMs(), null, "no line");
  L.showLowBandwidth({ mode: "auto", slowLink: true, rttMs: 918 });
  assert.equal(L.lineMs(), 920);
  L.showLowBandwidth({ mode: "on", rttMs: null });
  assert.equal(L.lineMs(), null);
  assert.equal(L.lowBandwidth(), true, "on, whatever the line");
  L.showLowBandwidth({ mode: "off", slowLink: true });
  assert.equal(L.lowBandwidth(), false);
  L.showLowBandwidth(null);
  assert.equal(L.lowBandwidth(), false);
});

test("presses within 400 ms of the last taken are the same press", () => {
  let t = 1000;
  const may = L.pressGuard(() => t);
  const at = (ms) => ((t = 1000 + ms), may());
  assert.deepEqual([at(0), at(120), at(399), at(400), at(700), at(801)], [true, false, false, true, false, true]);
});

test("loads asked for are stopped together as their screen is left; one that ended is forgotten", () => {
  const stopped = [];
  L.askedLoad(() => stopped.push("a"));
  const forget = L.askedLoad(() => stopped.push("b"));
  L.askedLoad(() => stopped.push("c"));
  forget();
  L.stopAskedLoads();
  L.stopAskedLoads();
  assert.deepEqual(stopped, ["a", "c"]);
});

test("a held picture's words: its dimensions and size, each only while known, and its Load by name", async () => {
  const T = await load("md/PictureTile", { "../ui": "const Ic = () => null;", "../kit/StreamProgressBar": "const StreamTrack = () => null;" });
  const facts = { size: 3.4 * 1024 * 1024, w: 2880, h: 1800 };
  assert.deepEqual(T.heldWords(facts), ["2880 × 1800", "3.4 MB"]);
  assert.equal(T.heldName("pricing-desktop.png", facts), "pricing-desktop.png, 2880 × 1800, 3.4 MB");
  assert.equal(T.heldLoad("pricing-desktop.png", facts), "Load pricing-desktop.png, 3.4 MB");
  assert.deepEqual(T.heldWords({ size: 812 }), ["812 B"]);
  assert.deepEqual(T.heldWords({ size: null }), []);
  assert.deepEqual(T.heldWords(null), []);
  assert.equal(T.heldName("Picture", null), "Picture");
  assert.equal(T.heldLoad("Picture", { size: null }), "Load Picture");
  assert.deepEqual([T.heldStart({ size: 10 }), T.heldStart({ size: null }), T.heldStart(null)], [{ loaded: 0, total: 10 }, null, null]);
});

test("a file's start: 4 KiB and no more of a large one, and all of a small one, read on from there", async () => {
  const asked = [];
  const files = {};
  globalThis.__start = {
    the: () => ({
      row: () => undefined,
      files: async (a) => {
        asked.push([a.offset, a.length]);
        const f = files[a.path];
        return f ? { piece: { size: f.length, bytes: f.subarray(a.offset, a.offset + a.length) } } : { piece: { error: "No such file" } };
      },
    }),
  };
  const [F] = await loadMany(["files/threadFile"], {
    "../sync": "const the = () => globalThis.__start.the(), read = () => {}, pairedRelay = () => false, lineTakesBytes = () => true, lineTakesFileBytes = () => true, isSlowRelay = () => true;",
    "../paging": "const threadOrFetched = async () => null;",
    "../route": "const go = () => {}, onLeave = () => () => {}, place = () => ({ project: null, screen: { kind: 'none' } });",
    "../kit/Toast": "const toast = () => {}, dismissToast = () => {};",
    "../thread/besideStore": "const openBeside = () => {};",
    "../deliverables/overlayStore": "const openDeliverableOverlay = () => {};",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : '');",
    "./download": "const saveFileData = () => {}, transfer = () => {};",
    "./heicDecode": "const decodeHeic = () => null;",
    "./explorer": "const markFile = () => {};",
  });
  const bytes = (n) => Uint8Array.from({ length: n }, (_, i) => i % 251);
  Object.assign(files, { "big.png": bytes(300_000), "small.png": bytes(20_000), "edge.png": bytes(32 * 1024), "over.png": bytes(32 * 1024 + 1), "tiny.png": bytes(900) });
  const start = (path) => ((asked.length = 0), F.readStart("thr_1", path, { probe: L.HELD_PROBE, most: L.HELD_OVER, node: null }));
  const big = await start("big.png");
  assert.deepEqual([big.size, big.head.length, big.all], [300_000, 4096, null]);
  assert.deepEqual(asked, [[0, 4096]], "nothing past its first 4 KiB");
  const small = await start("small.png");
  assert.deepEqual(small.all, files["small.png"], "all of it, byte for byte");
  assert.deepEqual(asked, [[0, 4096], [4096, 20_000 - 4096]], "never its start twice");
  assert.deepEqual((await start("edge.png")).all, files["edge.png"], "at 32 KiB it is read");
  assert.equal((await start("over.png")).all, null, "a byte past, it is held");
  assert.deepEqual((await start("tiny.png")).all, files["tiny.png"]);
  assert.deepEqual(asked, [[0, 4096]]);
  await assert.rejects(start("gone.png"), /No such file/);
});

test("the words are the spec's, and none of the line's own ever reach the screen", () => {
  const drawn = ["settings/DeviceConnections.tsx", "md/PictureTile.tsx", "md/LocalImage.tsx", "asks/ReviewBlocks.tsx", "shell/link.ts", "shell/Sidebar.tsx", "shell/HealthPanel.tsx"].map((f) => asEnglish(src(f))).join("\n").replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");
  for (const w of ['"Low-bandwidth mode"', '"Active" : "Inactive"', '"Low bandwidth"', "Change low-bandwidth mode", '"Load"', '"Loading"', '"Auto" : "On"']) assert.ok(drawn.includes(w), w);
  const words = [...drawn.matchAll(/"([^"\n]*)"|>\s*([A-Z][^<>{}\n]*)</g)].map((m) => m[1] ?? m[2]);
  for (const bad of [/\bRTT\b/, /slow link/i, /throttl/i, /\bdeferred\b/i, /Load image/]) assert.deepEqual(words.filter((w) => bad.test(w)), [], String(bad));
});
