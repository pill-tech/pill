// A slow line through a pill.link relay (a satellite, a poor cell), and what spares it:
//   - `slowRelayOf` (`sync.ts`): which line is one (what the member set is kept: `hub-config.test.mjs`);
//   - dictation (`dictation/record.ts`, `send.ts`, `pcm.ts`): recorded at 24 kb/s instead of streamed as PCM, sent as it
//     was recorded, in pieces of 64 KiB, and again from its start when the line drops; a hub with no `ffmpeg` to read that
//     still gets PCM, or a WAV made here;
//   - files (`attach/transfer.ts`, `files/threadFile.ts`, `files/relayRange.ts`): pieces of 128 KiB, two on their way.
// Any other line, and an older hub, goes as before.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const KiB = 1024;
const MiB = 1024 * KiB;
const T = await load("attach/transfer");
const P = await load("dictation/pcm");
const S = await load("dictation/send");
const W = await load("dictation/wav");
const { WIDEST_FRAGMENT } = await load("../../sync/src/pace");
const Y = await load("sync", { "@pill/sync": "const Pill = null;" });

const tick = () => new Promise((r) => setTimeout(r, 0));
const bytesOf = (n) => Uint8Array.from({ length: n }, (_, i) => (i * 31 + (i >> 8)) % 251);

// ---------------------------------------------------------------------------------------------------- which line is slow

/** On `kind`, which took `rttMs` to open. */
const on = (kind, rttMs, more = {}) => ({ activeRouteKind: kind, activeRouteId: "a", routes: [{ id: "a", kind, rttMs }], ...more });

test("slowRelayOf: what the member set wins, then what the engine says, either way", () => {
  assert.equal(Y.slowRelayOf(null, "on"), true);
  assert.equal(Y.slowRelayOf(on("lan", 3, { slowLink: false }), "on"), true);
  assert.equal(Y.slowRelayOf(on("relay", 9_000, { slowLink: true }), "off"), false);
  assert.equal(Y.slowRelayOf(on("relay", 200, { slowLink: true }), "auto"), true);
  assert.equal(Y.slowRelayOf({ slowLink: true }, "auto"), true, "one way alone, none raced");
  // Its `false` is a measure of the line as it goes, whatever its way took to open.
  assert.equal(Y.slowRelayOf(on("relay", 9_000, { slowLink: false, rttMs: 80 }), "auto"), false);
});

test("slowRelayOf, the engine saying nothing: only a relay's way in use, by how long the whole open took", () => {
  assert.equal(Y.SLOW_RELAY_OPEN_MS, 1_800);
  assert.equal(Y.slowRelayOf(on("relay", 1_800), "auto"), true, "at the bound");
  assert.equal(Y.slowRelayOf(on("relay", 1_799), "auto"), false);
  assert.equal(Y.slowRelayOf(on("relay", 460), "auto"), false, "a healthy relay: four round trips of 115 ms");
  assert.equal(Y.slowRelayOf(on("relay", undefined), "auto"), false, "not measured");
  // Straight to the hub, however slow to open, with a relay kept beside it (slow itself).
  for (const kind of ["tailscale", "lan", "local", "custom"]) {
    const s = on(kind, 5_000);
    s.routes.push({ id: "r", kind: "relay", rttMs: 9_000 });
    assert.equal(Y.slowRelayOf(s, "auto"), false, kind);
  }
  assert.equal(Y.slowRelayOf({ rttMs: 9_000 }, "auto"), false, "no way said");
  assert.equal(Y.slowRelayOf({ activeRouteId: null, routes: [{ id: "r", kind: "relay", rttMs: 9_000 }] }, "auto"), false, "on none now");
  assert.equal(Y.slowRelayOf(null, "auto"), false, "no status yet");
  assert.deepEqual([Y.lowBandwidthMode(), Y.isSlowRelay()], ["auto", false], "nothing kept, no line");
});

// ------------------------------------------------------------------------------------------------------------ dictation

/**
 * A hub that takes recordings as `takes` says: each piece's size, what it was begun as, and each one sent whole. It says it
 * has `ffmpeg` unless `converts` is given; `answer(mime)`: what it writes down of one that is not a WAV.
 */
function dictationHub(takes, more = {}) {
  const log = { begun: [], pieces: [], wholes: [], decoded: 0, aborts: [], ids: [], paused: [] };
  const { answer = () => null, drop = () => false, ...deps0 } = more;
  let n = 0;
  let going = [];
  let was = "";
  const deps = {
    asWav: true,
    decode: async () => (log.decoded++, { sampleRate: 48_000, channels: [new Float32Array(48_000 * 5)] }),
    most: W.AUDIO_MOST,
    takes: async () => takes,
    converts: async () => true,
    pause: async (ms) => void log.paused.push(ms),
    hub: {
      begin: async (id, recorded) => void (log.ids.push(id), log.begun.push(recorded?.mime), (was = recorded?.mime), (going = [])),
      chunk: async (_id, seq, b64) => {
        if (drop()) throw new Error("the line dropped");
        assert.equal(seq, going.length, "each piece in its turn");
        going.push(Buffer.from(b64, "base64"));
        log.pieces.push(going.at(-1));
      },
      end: async () => ((log.heard = Buffer.concat(going)), answer(was) ?? { ok: true, text: "in pieces" }),
      abort: (id) => void log.aborts.push(id),
    },
    whole: async (bytes, mime) => {
      if (drop()) throw new Error("the line dropped");
      log.wholes.push({ mime, size: bytes.length });
      return answer(mime) ?? { ok: true, text: "whole" };
    },
    id: () => `rec-${++n}`,
    ...deps0,
  };
  return { log, deps };
}

test("on a slow line a recording goes as it was recorded, never made a WAV, in pieces of 64 KiB", async () => {
  assert.equal(S.SLOW_PIECE_MOST, 64 * KiB);
  // About a minute at 24 kb/s.
  const bytes = bytesOf(180 * KiB);
  const { log, deps } = dictationHub("recorded", { lowBandwidth: true });
  assert.equal((await S.sendRecorded(new Blob([bytes]), "audio/webm;codecs=opus", deps)).text, "in pieces");
  assert.deepEqual([log.decoded, log.begun, log.wholes], [0, ["audio/webm"], []]);
  assert.deepEqual(log.pieces.map((p) => p.length), [64 * KiB, 64 * KiB, 52 * KiB]);
  assert.ok(Buffer.concat(log.pieces).equals(Buffer.from(bytes)), "byte for byte");
  // One that fits a piece: one message, as it was recorded.
  const short = dictationHub("recorded", { lowBandwidth: true });
  await S.sendRecorded(new Blob([bytesOf(64 * KiB)]), "audio/mp4", short.deps);
  assert.deepEqual([short.log.decoded, short.log.wholes, short.log.begun], [0, [{ mime: "audio/mp4", size: 64 * KiB }], []]);
  // One past what one message carries.
  const long = dictationHub("recorded", { lowBandwidth: true, most: 100 * KiB });
  await S.sendRecorded(new Blob([bytes]), "audio/mp4", long.deps);
  assert.deepEqual(long.log.pieces.map((p) => p.length), [64 * KiB, 64 * KiB, 52 * KiB]);
});

/** Drops the `nth` thing sent, once. */
const dropAt = (nth) => {
  let sent = 0;
  return () => ++sent === nth;
};

test("a piece the line drops loses nothing: the recording goes again from its start, under a new id", async () => {
  const bytes = bytesOf(180 * KiB);
  const { log, deps } = dictationHub("recorded", { lowBandwidth: true, drop: dropAt(2) });
  let asked = 0;
  deps.takes = async () => (asked++, "recorded");
  assert.deepEqual(await S.sendRecorded(new Blob([bytes]), "audio/webm", deps), { ok: true, text: "in pieces" });
  assert.deepEqual([log.ids, log.aborts], [["rec-1", "rec-2"], ["rec-1"]], "the hub is told to forget the first");
  assert.equal(asked, 2, "the line is waited for");
  assert.deepEqual(log.paused, [S.SLOW_AGAIN_MS]);
  assert.ok(log.heard.equals(Buffer.from(bytes)), "all of it, byte for byte");
  // A short one, in one message, is as safe.
  const short = dictationHub("recorded", { lowBandwidth: true, drop: dropAt(1) });
  assert.equal((await S.sendRecorded(new Blob([bytesOf(20 * KiB)]), "audio/webm", short.deps)).text, "whole");
  assert.equal(short.log.wholes.length, 1);
});

test("a line that keeps dropping is given up after a few tries; one that is gone a while is waited for", async () => {
  const lost = dictationHub("recorded", { lowBandwidth: true, drop: () => true });
  await assert.rejects(S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", lost.deps), /the line dropped/);
  assert.equal(lost.log.ids.length, S.SLOW_TRIES);
  assert.deepEqual(lost.log.paused, [1, 2, 4].map((n) => n * S.SLOW_AGAIN_MS));
  const said = ["recorded", "unknown", "recorded"];
  const back = dictationHub("recorded", { lowBandwidth: true, drop: dropAt(1), takes: async () => said.shift() });
  assert.equal((await S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", back.deps)).text, "in pieces");
  const away = ["recorded"];
  const gone = dictationHub("recorded", { lowBandwidth: true, drop: () => true, takes: async () => away.shift() ?? "unknown" });
  await assert.rejects(S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", gone.deps), new RegExp(P.NOT_CONNECTED));
  assert.equal(gone.log.ids.length, 1);
});

test("cancelled once a piece was dropped, nothing more of it goes; what the hub answers is not asked again", async () => {
  const off = new AbortController();
  const { log, deps } = dictationHub("recorded", { lowBandwidth: true, drop: dropAt(2), signal: off.signal, pause: async () => off.abort() });
  assert.deepEqual(await S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", deps), { ok: true, text: "" });
  assert.equal(log.ids.length, 1);
  const busy = dictationHub("recorded", { lowBandwidth: true, answer: () => ({ ok: false, error: "the provider answered 429" }) });
  assert.equal((await S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", busy.deps)).ok, false);
  assert.deepEqual([busy.log.ids.length, busy.log.decoded], [1, 0]);
});

test("only a lost line is tried again: what the hub refuses is said at once", async () => {
  const sent = async (size, why) => {
    const { log, deps } = dictationHub("recorded", { lowBandwidth: true });
    let tries = 0;
    const refuse = async () => (tries++, Promise.reject(new Error(why)));
    if (size > S.SLOW_PIECE_MOST) deps.hub.chunk = refuse;
    else deps.whole = refuse;
    await assert.rejects(S.sendRecorded(new Blob([bytesOf(size)]), "audio/webm", deps), { message: why });
    return [tries, log.paused.length];
  };
  const hub = (file) => readFileSync(new URL(`../../../crates/hub/src/${file}.rs`, import.meta.url), "utf8");
  const word = (file, name) => hub(file).match(new RegExp(`const ${name}: &str = "([^"]+)"`))[1];
  const engine = readFileSync(new URL("../../sync/src/engine.ts", import.meta.url), "utf8");
  const refusals = [word("dictation_segments", "NO_ROOM"), "a recording is at most 4 hours", "`audio/x` is not audio the hub takes", "members only"];
  // The engine's own words for a line, then the hub's as it stops, and of a recording begun on the line before.
  const lost = ["the line dropped", "offline", "the hub is stopping", word("dictation", "NO_SUCH_STREAM")];
  for (const said of lost.slice(0, 2)) assert.ok(engine.includes(`failed: "${said}"`), said);
  assert.ok(hub("clients").includes(`"${lost[2]}"`));
  for (const size of [20 * KiB, 180 * KiB]) {
    for (const why of refusals) assert.deepEqual(await sent(size, why), [1, 0], `${size}: ${why}`);
    for (const why of lost) assert.deepEqual(await sent(size, why), [S.SLOW_TRIES, S.SLOW_TRIES - 1], `${size}: ${why}`);
  }
});

const WAV_BYTES = 44 + 5 * W.RATE * 2;

test("a hub that has not said it has ffmpeg is sent a WAV made here, in small pieces, as nothing else would be read", async () => {
  for (const converts of [async () => false, undefined, async () => Promise.reject(new Error("the line dropped"))]) {
    for (const size of [15 * KiB, 180 * KiB]) {
      const { log, deps } = dictationHub("recorded", { lowBandwidth: true, converts, answer: (mime) => (mime === "audio/wav" ? null : assert.fail(`sent ${mime}`)) });
      assert.equal((await S.sendRecorded(new Blob([bytesOf(size)]), "audio/webm", deps)).text, "in pieces");
      assert.deepEqual([log.decoded, log.begun, log.heard.length], [1, ["audio/wav"], WAV_BYTES]);
      assert.ok(log.pieces.every((p) => p.length <= 64 * KiB));
    }
  }
  // Where no WAV is wanted (a cloud transcription), it needs none, and is not asked.
  const cloud = dictationHub("recorded", { lowBandwidth: true, asWav: false, converts: async () => assert.fail("asked") });
  await S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", cloud.deps);
  assert.deepEqual([cloud.log.decoded, cloud.log.begun], [0, ["audio/webm"]]);
});

test("a hub that turns out to have no ffmpeg, or is still fetching it, is sent the WAV after all", async () => {
  // In the hub's own words (`dictation.rs` `NO_FFMPEG`, `FFMPEG_INSTALLING`).
  const rust = readFileSync(new URL("../../../crates/hub/src/dictation.rs", import.meta.url), "utf8");
  const words = ["NO_FFMPEG", "FFMPEG_INSTALLING"].map((name) => rust.match(new RegExp(`pub const ${name}: &str = "([^"]+)"`))[1]);
  for (const error of [...words, `this recording could not be made ready for a provider: ${words[0]}`]) {
    for (const size of [15 * KiB, 180 * KiB]) {
      const { log, deps } = dictationHub("recorded", { lowBandwidth: true, answer: (mime) => (mime === "audio/wav" ? null : { ok: false, error }) });
      assert.deepEqual(await S.sendRecorded(new Blob([bytesOf(size)]), "audio/webm", deps), { ok: true, text: "in pieces" }, error);
      assert.deepEqual([log.decoded, log.begun.at(-1), log.heard.length], [1, "audio/wav", WAV_BYTES]);
    }
  }
  // One this browser cannot decode either: the hub's own words.
  const none = dictationHub("recorded", { lowBandwidth: true, decode: null, answer: () => ({ ok: false, error: words[0] }) });
  assert.equal((await S.sendRecorded(new Blob([bytesOf(15 * KiB)]), "audio/webm", none.deps)).error, words[0]);
});

test("on any other line, and to an older hub on a slow one, a recording goes as before", async () => {
  const fast = dictationHub("recorded");
  await S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", fast.deps);
  assert.deepEqual([fast.log.decoded, fast.log.wholes], [1, [{ mime: "audio/wav", size: 44 + 5 * W.RATE * 2 }]]);
  const large = dictationHub("recorded", { asWav: false });
  await S.sendRecorded(new Blob([bytesOf(600 * KiB)]), "audio/webm", large.deps);
  assert.deepEqual(large.log.pieces.map((p) => p.length), [P.PIECE_MOST, P.PIECE_MOST, 88 * KiB]);
  const older = dictationHub("pcm", { lowBandwidth: true });
  await S.sendRecorded(new Blob([bytesOf(180 * KiB)]), "audio/webm", older.deps);
  assert.deepEqual([older.log.decoded, older.log.wholes[0].mime], [1, "audio/wav"], "it takes no recording in pieces as recorded");
});

test("a piece is never larger than the hub takes, whatever is asked", async () => {
  const { log, deps } = dictationHub("recorded");
  await P.sendInPieces(deps.hub, "a", 300 * KiB, (from, to) => new Uint8Array(to - from), { pieceMost: 1 * MiB });
  assert.deepEqual(log.pieces.map((p) => p.length), [P.PIECE_MOST, 44 * KiB]);
});

/** `record.ts` as the app wires it, over a line that is `slow` or not to a hub with these `features` and `ffmpeg` or not: what a press starts. */
async function press({ slow, features, takesRate = true, ffmpeg = true, refusesStart = () => false, captures = true, first = true }) {
  const seen = { asked: 0, recorders: [], started: 0, closed: 0, captures: 0, begun: [], dictated: [], line: 1 };
  const put = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  put("navigator", { mediaDevices: { getUserMedia: async () => ({ getTracks: () => [{ stop: () => void seen.closed++ }] }) } });
  put("MediaRecorder", class {
    static isTypeSupported = (t) => t === "audio/webm;codecs=opus";
    state = "inactive";
    mimeType = "audio/webm;codecs=opus";
    constructor(_stream, options) {
      if (!takesRate && options && "audioBitsPerSecond" in options) throw new Error("NotSupportedError");
      seen.recorders.push(options);
      this.options = options;
    }
    start() {
      if (refusesStart(this.options)) throw new Error("NotSupportedError");
      seen.started++;
      this.state = "recording";
    }
    stop() {
      this.state = "inactive";
      this.ondataavailable?.({ data: new Blob([bytesOf(100 * KiB)]) });
      this.onstop?.();
    }
  });
  put("AudioWorkletNode", class {});
  put("AudioContext", class {
    decodeAudioData() {
      return Promise.reject(new Error("decoded here"));
    }
  });
  const pill = {
    dictationStatus: async () => (seen.asked++, { status: { streaming_pcm: true, ffmpeg: typeof ffmpeg === "function" ? await ffmpeg() : ffmpeg } }),
    dictationWarm: () => {},
    dictationBegin: async (_id, opts) => void seen.begun.push(opts.mimeType),
    dictationChunk: async () => {},
    dictationEnd: async () => ({ ok: true, text: "words" }),
    dictationAbort: async () => {},
    dictate: async (_b64, mime) => (seen.dictated.push(mime), { ok: true, text: "words" }),
  };
  globalThis.__slow = {
    startCapture: async () => (captures ? (seen.captures++, { meter: null, stop: async () => ({ ok: true, text: "streamed" }), cancel() {} }) : null),
    sync: {
      status: () => ({ line: "open", features }),
      hubSaidFeatures: () => true,
      hubTakesRecordings: () => features.includes("dictation_chunked_audio"),
      link: () => seen.line,
      mayCrossRelay: () => true,
      isSlowRelay: () => slow,
      started: () => pill,
      the: () => pill,
    },
  };
  const R = await load("dictation/record", {
    "../sync": "const { hubSaidFeatures, hubTakesRecordings, isSlowRelay, link, mayCrossRelay, started, status, the } = globalThis.__slow.sync;",
    "../files/stream": "const relayFragment = () => 0;",
    "./capture": 'const WORKLET = "w", startCapture = globalThis.__slow.startCapture;',
    "./meter": "const demoLevel = () => 0, openMeter = () => null;",
    "./pcm-worklet.ts?worker&url": 'const workletUrl = "/assets/w.js";',
  });
  const words = [];
  const again = async () => {
    void R.toggle("mic", ROW, (w) => words.push(w), () => {});
    for (let i = 0; i < 10; i++) await tick();
  };
  if (first) await again();
  return { R, seen, words, again };
}

const ROW = { transcription: { mode: "local", local_model: "m" } };

const NEW_HUB = ["dictation_chunked_audio"];

test("a mic pressed on a slow line records at 24 kb/s instead of streaming PCM, and what it records goes as it is", async () => {
  const { R, seen, words } = await press({ slow: true, features: NEW_HUB });
  assert.equal(seen.captures, 0, "no PCM");
  assert.deepEqual(seen.recorders, [{ mimeType: "audio/webm;codecs=opus", audioBitsPerSecond: 24_000 }]);
  R.stop();
  for (let i = 0; i < 20 && !words.length; i++) await tick();
  assert.deepEqual([words, seen.begun, seen.dictated], [["words"], ["audio/webm"], []], "in pieces, as recorded");
});

test("a browser that refuses the rate records at its own", async () => {
  const { seen } = await press({ slow: true, features: NEW_HUB, takesRate: false });
  assert.deepEqual(seen.recorders, [{ mimeType: "audio/webm;codecs=opus" }]);
});

test("a rate refused only as the recorder starts: it records at the browser's own, and nothing is said of the microphone", async () => {
  const { R, seen, words } = await press({ slow: true, features: NEW_HUB, refusesStart: (o) => "audioBitsPerSecond" in o });
  assert.deepEqual(seen.recorders, [{ mimeType: "audio/webm;codecs=opus", audioBitsPerSecond: 24_000 }, { mimeType: "audio/webm;codecs=opus" }]);
  assert.deepEqual([seen.started, seen.closed, R.phase(), R.said()], [1, 0, "recording", null], "on the same microphone, still open");
  R.stop();
  for (let i = 0; i < 20 && !words.length; i++) await tick();
  assert.deepEqual([words, seen.begun, seen.closed], [["words"], ["audio/webm"], 1], "what it heard goes");
});

test("a start refused with no rate asked for is the microphone's, and is not tried again on a fast line", async () => {
  for (const [slow, made] of [[true, 2], [false, 1]]) {
    // On the fast line the browser's recorder is used where a capture cannot start.
    const { R, seen } = await press({ slow, features: slow ? NEW_HUB : [], refusesStart: () => true, captures: false, first: false });
    await R.toggle("mic", ROW, () => {}, () => {});
    assert.deepEqual([seen.recorders.length, seen.started, seen.closed, R.phase(), R.said()?.why], [made, 0, 1, "idle", "No microphone access"], `slow ${slow}`);
  }
});

test("a mic shown on a slow line asks the hub ahead: the first press records compact speech, however long the answer took", async () => {
  let answer;
  const { R, seen, again } = await press({ slow: true, features: NEW_HUB, ffmpeg: () => new Promise((r) => (answer = r)), first: false });
  // Nothing to ask where no speech is written down, or where no WAV is made of it.
  for (const row of [null, {}, { transcription: { mode: "off" } }, { transcription: { mode: "api", model: "m", base_url: "https://a" } }]) R.askAhead(row);
  assert.equal(seen.asked, 0);
  R.askAhead(ROW);
  R.askAhead(ROW);
  assert.equal(seen.asked, 1, "once a line, however many mics are shown");
  await new Promise((r) => setTimeout(r, 1_100));
  answer(true);
  await tick();
  await again();
  assert.deepEqual([seen.asked, seen.captures, seen.recorders.length], [1, 0, 1]);
  R.cancel();
});

test("a line that comes back and has not answered yet: what the hub said on the one before stands", async () => {
  const said = [true];
  const { R, seen, again } = await press({ slow: true, features: NEW_HUB, ffmpeg: () => said.shift() ?? new Promise(() => {}) });
  R.cancel();
  seen.line = 2;
  await again();
  await new Promise((r) => setTimeout(r, 1_100));
  assert.deepEqual([seen.asked, seen.captures, seen.recorders.length], [2, 0, 2]);
  R.cancel();
});

test("the mic's button asks ahead on a slow line alone, each time one opens", () => {
  const button = readFileSync(new URL("../src/dictation/VoiceButton.tsx", import.meta.url), "utf8");
  assert.match(button, /s\?\.line === "open" && s\.features && slowRelayOf\(s, lowBandwidthMode\(\)\) \? link\(\) : 0/);
  assert.match(button, /if \(now\.line > 0\) askAhead\(now\.row\)/);
});

test("a fast line, and an older hub or one with no ffmpeg on a slow one, still stream what the mic hears", async () => {
  for (const [slow, features, ffmpeg] of [[false, NEW_HUB, true], [true, [], true], [true, NEW_HUB, false], [true, NEW_HUB, null]]) {
    const { seen } = await press({ slow, features, ffmpeg });
    assert.deepEqual([seen.captures, seen.recorders], [1, []], `slow ${slow}, ${features}, ffmpeg ${ffmpeg}`);
    if (!slow) assert.equal(seen.asked, 0, "a fast line asks nothing more of the hub");
  }
});

test("whether the hub has ffmpeg is asked once a line, and again at the next press where it had none", async () => {
  const said = [false, true, true];
  const { R, seen, again } = await press({ slow: true, features: NEW_HUB, ffmpeg: () => said.shift() });
  assert.deepEqual([seen.asked, seen.captures, seen.recorders.length], [1, 1, 0]);
  R.cancel();
  // Installed since.
  await again();
  assert.deepEqual([seen.asked, seen.captures, seen.recorders.length], [2, 1, 1]);
  R.cancel();
  await again();
  assert.deepEqual([seen.asked, seen.recorders.length], [2, 2]);
  R.cancel();
});

test("a hub that does not say in time is taken for one with none: the mic is not held", async () => {
  const { R, seen } = await press({ slow: true, features: NEW_HUB, ffmpeg: () => new Promise(() => {}) });
  assert.deepEqual([seen.captures, seen.recorders.length], [0, 0], "still asked");
  await new Promise((r) => setTimeout(r, 1_100));
  assert.deepEqual([seen.captures, seen.recorders.length], [1, 0], "streamed, as before");
  R.cancel();
});

test("a recorder on a fast line is made as before: its type alone, or nothing asked", async () => {
  const { R } = await press({ slow: false, features: NEW_HUB });
  const made = [];
  class Recorder {
    constructor(...args) {
      made.push(args.slice(1));
    }
  }
  R.openRecorder(Recorder, {}, "audio/mp4", false);
  R.openRecorder(Recorder, {}, "", false);
  R.openRecorder(Recorder, {}, "", true);
  assert.deepEqual(made, [[{ mimeType: "audio/mp4" }], [undefined], [{ audioBitsPerSecond: R.SLOW_SPEECH_BITS }]]);
});

// ---------------------------------------------------------------------------------------------------------------- files

/** Uploads `size` bytes: each piece's size, and the most on their way at once. */
async function upload(size, opts) {
  const pieces = [];
  let going = 0;
  let most = 0;
  const bytes = bytesOf(size);
  const got = [];
  const send = async (_name, args) => {
    const data = typeof args.data === "string" ? Buffer.from(args.data, "base64") : Buffer.from(args.data);
    pieces.push(data.length);
    got.push(data);
    most = Math.max(most, ++going);
    await tick();
    await tick();
    going--;
    return args.done === false ? { ok: true, output: { kind: "done" } } : { ok: true, output: { id: "att_1", name: args.name, mime: args.mime } };
  };
  await T.uploadFile(send, new Blob([bytes]), "f.bin", "application/octet-stream", { pipelined: true, ...opts });
  assert.ok(Buffer.concat(got).equals(Buffer.from(bytes)), "put together, the file");
  return { pieces, most };
}

test("an upload on a slow line through a relay goes in 128 KiB pieces, two on their way; a fast one, and a direct one, as before", async () => {
  assert.deepEqual([T.RELAY_SLOW_CHUNK_BYTES, T.RELAY_SLOW_CONCURRENCY], [128 * KiB, 2]);
  const size = 4 * MiB;
  const slow = await upload(size, { relay: true, slow: true });
  assert.deepEqual([new Set(slow.pieces), slow.most], [new Set([128 * KiB]), 2]);
  // However wide the relay, and with bytes as they are: a piece and its command are 128 KiB.
  const wide = await upload(size, { relay: true, slow: true, binary: true, fragment: WIDEST_FRAGMENT });
  assert.deepEqual([wide.pieces[0], wide.most], [128 * KiB - T.BINARY_ENVELOPE, 2]);
  const older = await upload(size, { relay: true, slow: true, pipelined: false });
  assert.deepEqual([older.pieces[0], older.most], [128 * KiB, 1], "a hub that takes one piece at a time");
  for (const slowFlag of [false, undefined]) {
    const fast = await upload(size, { relay: true, slow: slowFlag });
    assert.deepEqual([new Set(fast.pieces), fast.most], [new Set([512 * KiB]), T.RELAY_UPLOAD_PIECES_AHEAD]);
  }
  const direct = await upload(20 * MiB, { relay: false, slow: true });
  assert.deepEqual([new Set(direct.pieces), direct.most], [new Set([T.CHUNK_BYTES]), T.UPLOAD_PIECES_AHEAD]);
});

test("a line that slows mid-upload sends the rest in small pieces", async () => {
  let asked = 0;
  const { pieces } = await upload(2 * MiB, { relay: true, slow: () => ++asked > 3, pipelined: false });
  assert.equal(pieces[0], 512 * KiB);
  assert.equal(pieces.at(-1), 128 * KiB);
});

/** Reads a kept file of `size`: each read's length, and the most on their way at once. */
async function readKept(size, opts) {
  const lengths = [];
  let going = 0;
  let most = 0;
  const whole = bytesOf(size);
  const read = async ({ offset, length }) => {
    lengths.push(length);
    most = Math.max(most, ++going);
    await tick();
    going--;
    const bytes = whole.slice(offset, offset + length);
    return { name: "f", media_type: "application/octet-stream", size, offset, bytes, eof: offset + bytes.length >= size };
  };
  const got = await T.readKeptPieces(read, { attachment: "att_1" }, opts);
  assert.ok(Buffer.from(await got.blob.arrayBuffer()).equals(Buffer.from(whole)));
  return { lengths: new Set(lengths), most };
}

test("a kept file on a slow line through a relay is read 128 KiB at a time, two at once; others as before", async () => {
  const size = 3 * MiB + 5;
  assert.deepEqual(await readKept(size, { relay: true, wide: true, slow: true }), { lengths: new Set([128 * KiB]), most: 2 });
  assert.deepEqual(await readKept(size, { relay: true, binary: true, fragment: WIDEST_FRAGMENT, slow: () => true }), { lengths: new Set([128 * KiB - T.BINARY_ENVELOPE]), most: 2 });
  for (const slow of [false, undefined]) {
    const fast = await readKept(size, { relay: true, wide: true, slow });
    assert.deepEqual(fast.lengths, new Set([T.RELAY_READ_BYTES]));
    assert.ok(fast.most > 2);
  }
  assert.deepEqual((await readKept(9 * MiB, { relay: false, slow: true })).lengths, new Set([T.CHUNK_BYTES]));
});

const F = await load("files/threadFile", {
  "../sync": "const the = () => ({ status: globalThis.__f.status, files: globalThis.__f.files }), read = () => {}, pairedRelay = () => false, lineTakesBytes = () => true, lineTakesFileBytes = () => true, isSlowRelay = () => globalThis.__f.slow;",
  "../review/Review": "const openReview = () => {};",
  "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
  "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = () => 'data:';",
  "../route": "const go = () => {}, place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = () => () => {};",
  "../kit/Toast": "const toast = () => {}, dismissToast = () => {};",
  "../thread/besideStore": "const openBeside = () => {};",
  "./heicDecode": "const decodeHeic = () => null;",
});

test("a machine's file on a slow line through a relay is read 128 KiB at a time, two at once; straight to the hub as before", async () => {
  const size = 2 * MiB;
  const run = async (kind, slow) => {
    const lengths = [];
    let going = 0;
    let most = 0;
    globalThis.__f = {
      slow,
      status: { activeRouteKind: kind, relayWide: true, relayFragment: WIDEST_FRAGMENT },
      files: async (ask) => {
        lengths.push(ask.length);
        most = Math.max(most, ++going);
        await tick();
        going--;
        return { piece: { size, bytes: new Uint8Array(Math.min(ask.length, size - ask.offset)), node: "nod_1" } };
      },
    };
    assert.equal((await F.readWholeBlob(null, "/a.bin", { node: "nod_1" })).blob.size, size);
    return { first: lengths[0], most };
  };
  assert.deepEqual(await run("relay", true), { first: 128 * KiB - T.BINARY_ENVELOPE, most: 2 });
  const fast = await run("relay", false);
  assert.equal(fast.first, F.RELAY_PIECE_BYTES);
  assert.ok(fast.most > 2);
  assert.equal((await run("lan", true)).first, 1 * MiB);
});

test("a file read by range on a slow line: blocks as large as a kept file's reads there, two on their way", async () => {
  const R = await load("files/relayRange");
  assert.equal(R.SLOW_RANGE.block, T.pieceBytes(true, true, true));
  const size = 40 * R.SLOW_RANGE.block;
  let going = 0;
  let most = 0;
  const source = new R.RelayRangeSource(async (offset, length) => {
    assert.equal(length, R.SLOW_RANGE.block);
    most = Math.max(most, ++going);
    await tick();
    going--;
    return { bytes: new Uint8Array(Math.min(length, size - offset)), size };
  }, R.SLOW_RANGE);
  assert.equal((await source.readAll()).size, size);
  assert.equal(most, T.RELAY_SLOW_CONCURRENCY);
});
