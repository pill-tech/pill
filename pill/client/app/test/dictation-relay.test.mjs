// Dictation through a pill.link relay (dictation/send.ts, wav.ts, record.ts): one message is held to what fits in
// flight (`RELAY_IN_FLIGHT`, `@pill/sync` `pace.ts`), leaving the reserve for messages typed whole while it goes. A WAV
// too large for that goes as the browser recorded it (smaller), and whatever is larger than a piece goes in pieces, so
// no recording is too long: not on a first try, not on Retry, not where the audio worklet does not load (an iPhone's
// app), and not with no hub there to say what it takes. Only a hub that said it takes no pieces at all may still refuse
// one, before it is sent, and the member reads "That recording is too long", as for a refusal by the engine itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const W = await load("dictation/wav");
const { createSession, dictationHandle, plainError } = await load("dictation/session");
const { DECODE_MOST, fileOf, knownTakes, sendRecorded, takesOf } = await load("dictation/send");
const { startCapture } = await load("dictation/capture");
const P = await load("../../sync/src/pace");

const KiB = 1024;
const tone = (rate, seconds) => Float32Array.from({ length: Math.round(rate * seconds) }, (_, i) => 0.5 * Math.sin((2 * Math.PI * 440 * i) / rate));
/** A decoder that hears `seconds` of a 48 kHz tone in whatever it is given. */
const hears = (seconds) => async () => ({ sampleRate: 48000, channels: [tone(48000, seconds)] });

test("through a relay, one recording carries at most what fits in flight, the reserve kept whole; off it, the hub's 25 MiB", () => {
  assert.equal(W.audioMost(false), W.AUDIO_MOST);
  assert.equal(W.audioMost(true), W.RELAY_AUDIO_MOST);
  assert.equal(W.RELAY_AUDIO_MOST, P.base64Most(P.RELAY_IN_FLIGHT));
  assert.equal(W.RELAY_AUDIO_MOST, 583_068);
  assert.ok(P.base64Cost(W.RELAY_AUDIO_MOST) <= P.RELAY_IN_FLIGHT, "fits in flight");
  assert.ok(P.base64Cost(W.RELAY_AUDIO_MOST + 1) > P.RELAY_IN_FLIGHT, "the most that does");
  // Held at the cap, it leaves the whole reserve for small frames (192 KiB).
  assert.ok(P.RELAY_MESSAGE_MOST - P.base64Cost(W.RELAY_AUDIO_MOST) >= P.RELAY_MESSAGE_MOST - P.RELAY_IN_FLIGHT);
  // About 18 seconds of a 16 kHz mono 16-bit WAV; 10 seconds fit.
  const seconds = (W.RELAY_AUDIO_MOST - 44) / (W.RATE * 2);
  assert.ok(seconds > 17 && seconds < 19, `${seconds} s`);
  assert.ok(44 + 10 * W.RATE * 2 <= W.RELAY_AUDIO_MOST);
  // A relay that agreed wider frames holds more, and one message may carry it.
  assert.equal(W.audioMost(true, P.NARROW_FRAGMENT), W.RELAY_AUDIO_MOST);
  assert.equal(W.audioMost(true, 256 * KiB), P.base64Most(P.RELAY_IN_FLIGHT_WIDE));
  assert.equal(W.audioMost(true, P.WIDEST_FRAGMENT), P.base64Most(P.RELAY_IN_FLIGHT_512));
  assert.equal(W.audioMost(false, P.WIDEST_FRAGMENT), W.AUDIO_MOST);
});

test("a WAV too large for the relay goes as recorded; one still too large is refused in the hub's words, never sent", async () => {
  const most = W.audioMost(true);
  // A short one: a WAV, as ever.
  const short = W.checkSize(await W.toUpload(new Uint8Array(4 * KiB).fill(1), "audio/webm;codecs=opus", hears(5), most), most);
  assert.equal(short.mime, "audio/wav");
  assert.ok(short.bytes.length <= most);
  // Half a minute: the WAV would be about 960 KB; the recording itself (about 120 KB of Opus) goes.
  const recorded = new Uint8Array(120 * KiB).fill(2);
  const long = W.checkSize(await W.toUpload(recorded, "audio/webm;codecs=opus", hears(30), most), most);
  assert.equal(long.mime, "audio/webm;codecs=opus");
  assert.equal(long.bytes.length, recorded.length);
  // Off a relay, the same half minute goes as a WAV.
  const direct = W.checkSize(await W.toUpload(recorded, "audio/webm;codecs=opus", hears(30), W.audioMost(false)), W.audioMost(false));
  assert.equal(direct.mime, "audio/wav");
  // A recording that is itself too large: refused before anything is sent.
  const huge = new Uint8Array(most + 1);
  assert.throws(() => W.checkSize({ bytes: huge, mime: "audio/webm" }, most), (e) => plainError(e) === "That recording is too long");
  // Nothing heard is never refused.
  assert.deepEqual(W.checkSize({ bytes: new Uint8Array(0), mime: "audio/webm", empty: true }, most).empty, true);
});

test("the engine's own refusal of a message too large for the relay reads as a recording too long", () => {
  const reason = `It is ${P.TOO_LARGE_FOR_RELAY}: about 1.2 MB, and at most 960 KB goes at once.`;
  assert.equal(plainError(new Error(reason)), "That recording is too long");
  assert.equal(plainError(reason), "That recording is too long");
  // An older hub's own bound on one streamed to it.
  assert.equal(plainError("a streamed recording is at most 10 minutes"), "That recording is too long");
});

const PIECE = 256 * KiB;
const tick = () => new Promise((r) => setTimeout(r, 0));
/** `n` bytes no two pieces of which are the same. */
const recordedBytes = (n) => Uint8Array.from({ length: n }, (_, i) => (i * 31 + (i >> 8)) % 251);

/**
 * A line through a pill.link relay to a hub that takes recordings as `takes` says: what reached it, each message held to
 * what the relay carries. `drop`: which piece's answer never comes, once.
 */
function relayLine(takes, { drop = null, asWav = false, decode = null, most = W.audioMost(true) } = {}) {
  const log = { begun: [], heard: [], wholes: [], aborts: [], asked: 0, largest: 0 };
  const open = new Map();
  let n = 0;
  const carried = (b64) => {
    const bytes = new Uint8Array(Buffer.from(b64, "base64"));
    log.largest = Math.max(log.largest, bytes.length);
    assert.ok(P.base64Cost(bytes.length) <= P.RELAY_IN_FLIGHT, "never more in a message than fits in flight");
    return bytes;
  };
  const deps = {
    asWav,
    decode,
    most,
    takes: async () => (log.asked++, takes),
    hub: {
      begin: async (id, recorded) => void (log.begun.push({ id, recorded }), open.set(id, [])),
      chunk: async (id, seq, b64) => {
        const bytes = carried(b64);
        if (seq === drop) {
          drop = null;
          throw new Error("the line dropped");
        }
        assert.equal(open.get(id)?.length, seq, "each piece in its turn");
        open.get(id).push(bytes);
      },
      end: async (id) => {
        log.heard.push(Buffer.concat(open.get(id)));
        return { ok: true, text: "every word" };
      },
      abort: (id) => void (log.aborts.push(id), open.delete(id)),
    },
    whole: async (bytes, mime) => {
      W.checkSize({ bytes, mime }, most);
      log.wholes.push({ mime, bytes });
      return { ok: true, text: "in one message" };
    },
    id: () => `rec-${++n}`,
  };
  return { log, deps };
}

test("a recording past what one message carries goes through the relay in pieces, byte for byte, as it was recorded", async () => {
  // Three minutes and more of an iPhone's AAC; then an hour of it.
  for (const size of [W.RELAY_AUDIO_MOST + 1, 3 * 1024 * KiB + 7, 30 * 1024 * KiB]) {
    const { log, deps } = relayLine("recorded");
    const bytes = recordedBytes(size);
    const heard = await sendRecorded(new Blob([bytes]), "audio/mp4;codecs=mp4a.40.2", deps);
    assert.equal(heard.text, "every word", `${size}`);
    assert.deepEqual(log.begun, [{ id: "rec-1", recorded: { mime: "audio/mp4", filename: "speech.mp4" } }]);
    assert.ok(log.heard[0].equals(Buffer.from(bytes)), `${size}: byte for byte`);
    assert.equal(log.largest, PIECE);
    assert.equal(log.wholes.length, 0);
  }
  // One that fits a piece still goes in one message; nothing recorded goes nowhere.
  const { log, deps } = relayLine("recorded");
  assert.equal((await sendRecorded(new Blob([recordedBytes(PIECE)]), "audio/webm;codecs=opus", deps)).text, "in one message");
  assert.deepEqual([log.begun.length, log.wholes[0].bytes.length], [0, PIECE]);
  assert.deepEqual(await sendRecorded(new Blob([]), "audio/webm", deps), { ok: true, text: "" });
  assert.deepEqual(fileOf("audio/webm;codecs=opus"), { mime: "audio/webm", filename: "speech.webm" });
});

test("where a WAV is wanted, a short one is still made here; a long one is never decoded on the phone", async () => {
  const short = relayLine("recorded", { asWav: true, decode: hears(5) });
  await sendRecorded(new Blob([recordedBytes(40 * KiB)]), "audio/mp4", short.deps);
  assert.equal(short.log.wholes[0].mime, "audio/wav");
  // 15 seconds: a WAV past a piece, sent in two.
  const longer = relayLine("recorded", { asWav: true, decode: hears(15) });
  await sendRecorded(new Blob([recordedBytes(120 * KiB)]), "audio/mp4", longer.deps);
  assert.deepEqual(longer.log.begun[0].recorded, { mime: "audio/wav", filename: "speech.wav" });
  assert.equal(longer.log.heard[0].length, 44 + 15 * W.RATE * 2);
  assert.ok(DECODE_MOST <= 2 << 20, "what fits a phone's memory decoded");
  let decoded = 0;
  const counting = async () => (decoded++, { sampleRate: 48000, channels: [tone(48000, 1)] });
  const long = relayLine("recorded", { asWav: true, decode: counting, most: W.AUDIO_MOST });
  await sendRecorded(new Blob([recordedBytes(DECODE_MOST + 1)]), "audio/mp4", long.deps);
  assert.equal(decoded, 0);
  assert.equal(long.log.begun[0].recorded.mime, "audio/mp4");
});

test("an older hub that takes only PCM in pieces gets the recording decoded here; one that takes none refuses it as too long", async () => {
  const size = W.RELAY_AUDIO_MOST + 1;
  const older = relayLine("pcm", { decode: hears(90) });
  assert.equal((await sendRecorded(new Blob([recordedBytes(size)]), "audio/mp4", older.deps)).text, "every word");
  assert.deepEqual(older.log.begun, [{ id: "rec-1", recorded: undefined }], "as PCM: it would take anything else for it");
  assert.equal(older.log.heard[0].length, 90 * W.RATE * 2, "90 seconds of 16 kHz 16-bit mono");
  assert.equal(older.log.largest, PIECE);
  // Nothing it can be made, or a hub that takes no pieces: refused before anything goes, as ever.
  for (const [takes, decode] of [["pcm", null], ["pcm", async () => Promise.reject(new Error("cannot decode"))], ["whole", hears(90)]]) {
    const none = relayLine(takes, { decode });
    await assert.rejects(sendRecorded(new Blob([recordedBytes(size)]), "audio/mp4", none.deps), (e) => plainError(e) === "That recording is too long");
    assert.deepEqual([none.log.begun.length, none.log.wholes.length], [0, 0], takes);
  }
  // One that fits a message goes in one to either.
  const fits = relayLine("pcm", { decode: hears(5) });
  assert.equal((await sendRecorded(new Blob([recordedBytes(400 * KiB)]), "audio/mp4", fits.deps)).text, "in one message");
});

test("no hub there to say what it takes is never one that takes no pieces: only a hub that welcomed this device and answered is", async () => {
  const said = (welcomed, recordings, streams) => takesOf({ welcomed, recordings, streams });
  assert.equal(said(true, true, null), "recorded");
  // Before the welcome: whatever was answered, and nothing was.
  for (const streams of [null, false, true]) assert.equal(said(false, false, streams), "unknown", `${streams}`);
  assert.equal(said(true, false, null), "unknown", "its status timed out, or was refused");
  assert.deepEqual([said(true, false, true), said(true, false, false)], ["pcm", "whole"]);
  // Asked until it has said, for a while; a read that throws or never answers is no answer.
  const answers = [async () => "unknown", async () => Promise.reject(new Error("offline")), async () => "recorded"];
  assert.equal(await knownTakes(() => answers.shift()(), 5_000, { every: 1 }), "recorded");
  assert.equal(await knownTakes(async () => "unknown", 20, { every: 5 }), "unknown");
  assert.equal(await knownTakes(() => new Promise(() => {}), 20), "unknown");
  let asked = 0;
  assert.equal(await knownTakes(async () => (asked++, "unknown"), 60_000, { stopped: () => true }), "unknown");
  assert.equal(asked, 1, "cancelled, it waits no more");
});

test("a recording past what one message carries, with no hub there: not sent, never too long, and Retry sends all of it", async () => {
  for (const asWav of [false, true]) {
    const { log, deps } = relayLine("unknown", { asWav, decode: hears(5) });
    const bytes = recordedBytes(W.RELAY_AUDIO_MOST + 40_000);
    const send = () => sendRecorded(new Blob([bytes]), "audio/mp4", deps);
    const handle = dictationHandle({ run: send, retry: send });
    while (handle.active()) await tick();
    assert.deepEqual([handle.state(), handle.error(), handle.canRetry()], ["error", "Not connected to the hub. Try again.", true]);
    assert.deepEqual([log.begun.length, log.wholes.length], [0, 0]);
    // Welcomed since.
    deps.takes = async () => "recorded";
    handle.retry();
    while (handle.active()) await tick();
    assert.deepEqual([handle.state(), handle.text()], ["done", "every word"]);
    assert.ok(log.heard[0].equals(Buffer.from(bytes)));
  }
});

test("cancelled while the hub is asked, or while it is decoded, nothing is read, decoded or sent", async () => {
  for (const takes of ["pcm", "whole", "recorded", "unknown"]) {
    const off = new AbortController();
    const { log, deps } = relayLine(takes, { decode: async () => assert.fail("decoded once cancelled") });
    const blob = new Blob([recordedBytes(W.RELAY_AUDIO_MOST + 1)]);
    blob.arrayBuffer = async () => assert.fail("read once cancelled");
    const heard = await sendRecorded(blob, "audio/mp4", { ...deps, signal: off.signal, takes: async () => (off.abort(), takes) });
    assert.deepEqual([heard, log.begun.length, log.wholes.length], [{ ok: true, text: "" }, 0, 0], takes);
  }
  for (const decoded of [true, false]) {
    const off = new AbortController();
    const { log, deps } = relayLine("pcm", { decode: async () => (off.abort(), decoded ? hears(5)() : Promise.reject(new Error("cannot"))) });
    assert.deepEqual(await sendRecorded(new Blob([recordedBytes(W.RELAY_AUDIO_MOST + 1)]), "audio/mp4", { ...deps, signal: off.signal }), { ok: true, text: "" });
    assert.deepEqual([log.begun.length, log.wholes.length], [0, 0]);
  }
});

/** The app's own wiring (`record.ts`), its line and its browser stood in: a recorder that hands over `bytes` once stopped. */
async function recordOn(line, bytes) {
  globalThis.__line = line;
  const put = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  put("navigator", { mediaDevices: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) } });
  const seen = { modules: 0, recorders: 0 };
  put("MediaRecorder", class {
    static isTypeSupported = (t) => t === "audio/mp4";
    state = "inactive";
    mimeType = "audio/mp4";
    constructor() {
      seen.recorders++;
    }
    start() {
      this.state = "recording";
    }
    stop() {
      this.state = "inactive";
      this.ondataavailable?.({ data: new Blob([bytes]) });
      this.onstop?.();
    }
  });
  put("AudioWorkletNode", class {});
  put("AudioContext", class {
    state = "running";
    destination = {};
    audioWorklet = { addModule: async () => (seen.modules++, Promise.reject(new Error("no worklet here"))) };
    createMediaStreamSource = () => ({ connect() {}, disconnect() {} });
    resume = async () => {};
    close = async () => {};
  });
  const R = await load("dictation/record", {
    "../sync": "const { hubSaidFeatures, hubTakesRecordings, link, mayCrossRelay, status, the } = globalThis.__line, isSlowRelay = () => false, started = the;",
    "../files/stream": "const relayFragment = () => 0;",
    "./pcm-worklet.ts?worker&url": 'const workletUrl = "/assets/w.js";',
  });
  return { R, seen };
}

test("the app opened with no line: a recording is made with no bound guessed for it, waits for the hub, and is never called too long", async (t) => {
  const bytes = recordedBytes(W.RELAY_AUDIO_MOST + 200_000);
  const got = { begun: [], pieces: [] };
  // No welcome yet, though a status is answered: what an older hub would say is not taken for this one's word.
  const status = { line: "dialling" };
  const pill = {
    dictationStatus: async () => ({ status: { streaming_pcm: true } }),
    dictationWarm: () => {},
    dictationBegin: async (id, opts) => void got.begun.push(opts.mimeType),
    dictationChunk: async (_id, _seq, b64) => void got.pieces.push(Buffer.from(b64, "base64")),
    dictationEnd: async () => ({ ok: true, text: "every word" }),
    dictationAbort: async () => {},
    dictate: async () => assert.fail("in one message"),
  };
  const line = {
    status: () => status,
    hubSaidFeatures: () => Array.isArray(status.features),
    hubTakesRecordings: () => status.features?.includes("dictation_chunked_audio") === true,
    link: () => 1,
    mayCrossRelay: () => true,
    the: () => pill,
  };
  const { R, seen } = await recordOn(line, bytes);
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const settle = async (ms) => {
    for (let at = 0; at <= ms; at += 250) {
      t.mock.timers.tick(250);
      for (let i = 0; i < 4; i++) await new Promise((r) => setImmediate(r));
    }
  };
  const row = { transcription: { mode: "local", local_model: "m" } };
  void R.toggle("mic", row, () => {}, () => {});
  await settle(2_000);
  const handle = R.stopAndDetach("mic");
  assert.ok(handle, "it records");
  assert.deepEqual([seen.recorders, seen.modules], [1, 0], "by the recorder: never streamed as to an older hub, stopped at ten minutes");
  await settle(5_000);
  assert.equal(handle.state(), "transcribing", "the line is waited for");
  await settle(20_000);
  assert.deepEqual([handle.state(), handle.error(), handle.canRetry()], ["error", "Not connected to the hub. Try again.", true]);
  assert.equal(got.begun.length, 0);
  // Retried, and the line comes back with the welcome a moment later.
  handle.retry();
  await settle(3_000);
  assert.equal(handle.state(), "transcribing");
  status.line = "open";
  status.features = ["dictation_chunked_audio"];
  await settle(1_000);
  assert.deepEqual([handle.state(), handle.text()], ["done", "every word"]);
  assert.deepEqual(got.begun, ["audio/mp4"]);
  assert.ok(Buffer.concat(got.pieces).equals(Buffer.from(bytes)), "byte for byte");
});

test("a piece lost calls the recording off, and Retry sends all of it in pieces again; cancelled, no more of it goes", async () => {
  const { log, deps } = relayLine("recorded", { drop: 2 });
  const bytes = recordedBytes(5 * PIECE + 11);
  const send = () => sendRecorded(new Blob([bytes]), "audio/mp4", deps);
  const handle = dictationHandle({ run: send, retry: send });
  while (handle.active()) await tick();
  assert.deepEqual([handle.state(), handle.canRetry()], ["error", true]);
  assert.deepEqual(log.aborts, ["rec-1"], "the hub is told to forget it");
  handle.retry();
  while (handle.active()) await tick();
  assert.deepEqual([handle.state(), handle.text()], ["done", "every word"]);
  assert.ok(log.heard[0].equals(Buffer.from(bytes)));
  // A capture whose start is let go cannot send all of it: no Retry is offered.
  const long = dictationHandle({ run: async () => ({ ok: false, error: "the provider answered 429" }), retry: send, canRetry: () => false });
  await tick();
  assert.deepEqual([long.state(), long.canRetry(), long.error()], ["error", false, "The provider is busy"]);
  // Cancelled part-way.
  const off = relayLine("recorded");
  let pieces = 0;
  const chunk = off.deps.hub.chunk;
  off.deps.hub.chunk = (...a) => (pieces++, chunk(...a));
  const heard = await sendRecorded(new Blob([bytes]), "audio/mp4", { ...off.deps, stopped: () => pieces >= 2 });
  assert.deepEqual(heard, { ok: true, text: "" });
  assert.deepEqual([pieces, off.log.aborts, off.log.heard.length], [2, ["rec-1"], 0]);
});

test("where the audio worklet does not load (an iPhone's app), a long recording is recorded and still goes through the relay", async () => {
  const { log, deps: line } = relayLine("recorded", { asWav: true, decode: hears(1) });
  const bytes = recordedBytes(2 * 1024 * KiB);
  const audio = {
    state: "running",
    destination: {},
    closed: false,
    audioWorklet: { addModule: async () => Promise.reject(new TypeError("Unable to load a worklet's module.")) },
    createMediaStreamSource: () => ({ connect() {}, disconnect() {} }),
    resume: async () => {},
    close: async () => void (audio.closed = true),
  };
  const recorder = {
    state: "inactive",
    mimeType: "audio/mp4",
    start() {
      this.state = "recording";
    },
    stop() {
      this.state = "inactive";
      this.ondataavailable?.({ data: new Blob([bytes]) });
      this.onstop?.();
    },
  };
  const session = createSession(
    {
      can: () => true,
      getStream: async () => ({ getTracks: () => [] }),
      type: () => "audio/mp4",
      recorder: () => recorder,
      capture: (stream) => startCapture(stream, { context: () => audio, node: () => assert.fail("no node without its module"), worklet: "capacitor://localhost/assets/w.js", hub: () => assert.fail("nothing begun") }),
      send: (chunks, type, _ctx, signal) => sendRecorded(new Blob(chunks), type, { ...line, stopped: () => signal.aborted }),
      now: () => 0,
    },
    { phase: () => {}, owner: () => {}, since: () => {}, said: (s) => s && assert.fail(s.why) },
  );
  const words = [];
  await session.toggle("ask", true, (w) => words.push(w), () => {});
  assert.equal(session.phase(), "recording");
  assert.ok(audio.closed);
  session.stop();
  for (let i = 0; i < 200 && session.phase() !== "idle"; i++) await tick();
  assert.deepEqual(words, ["every word"]);
  assert.ok(log.heard[0].equals(Buffer.from(bytes)));
});

test("a recorder's recording cancelled while it goes up is told to stop", async () => {
  let signal;
  const recorder = { state: "inactive", mimeType: "audio/mp4", start() { this.state = "recording"; }, stop() { this.state = "inactive"; this.ondataavailable?.({ data: { size: 5 } }); this.onstop?.(); } };
  const session = createSession(
    { can: () => true, getStream: async () => ({ getTracks: () => [] }), type: () => "", recorder: () => recorder, send: (_c, _t, _x, s) => ((signal = s), new Promise(() => {})), now: () => 0 },
    { phase: () => {}, owner: () => {}, since: () => {}, said: () => {} },
  );
  await session.toggle("mic", true, () => {}, () => {});
  session.stop();
  await tick();
  assert.equal(signal.aborted, false);
  session.cancel();
  assert.equal(signal.aborted, true);
});

test("a recording refused as too long (a hub that takes no pieces) is said where the mic was, and the mic is let go", async () => {
  const said = [];
  let phase = "idle";
  const stream = { live: true, getTracks: () => [{ stop: () => (stream.live = false) }] };
  const deps = {
    can: () => true,
    getStream: async () => stream,
    type: () => "audio/webm",
    recorder: () => ({
      state: "inactive",
      mimeType: "audio/webm",
      ondataavailable: null,
      onstop: null,
      start() {
        this.state = "recording";
      },
      stop() {
        this.state = "inactive";
        this.ondataavailable?.({ data: { size: 5 } });
        this.onstop?.();
      },
    }),
    // What record.ts does with a recording over the relay's most.
    send: async () => W.checkSize({ bytes: new Uint8Array(W.RELAY_AUDIO_MOST + 1), mime: "audio/webm" }, W.RELAY_AUDIO_MOST),
    now: () => 0,
  };
  const view = { phase: (p) => (phase = p), owner: () => {}, since: () => {}, said: (s) => s && said.push(s) };
  const session = createSession(deps, view);
  const words = [];
  await session.toggle("mic-a", true, (w) => words.push(w), () => {});
  assert.equal(phase, "recording");
  session.stop();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(phase, "idle");
  assert.deepEqual(said, [{ owner: "mic-a", why: "That recording is too long" }]);
  assert.deepEqual(words, []);
  assert.equal(stream.live, false);
});
