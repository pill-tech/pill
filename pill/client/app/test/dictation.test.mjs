// Dictation and citations, against a real hub (demo/run.mjs): the first mic
// tap opens Settings on Dictation, a verified model downloads (from a
// stand-in) and writes speech down by a stand-in runner, a cloud provider
// (a stand-in on this machine) is chosen and used, cleanup and its prompt
// are set, a CSV is imported and the vocabulary searched and edited, and a
// selection in a thread is added to the vocabulary and cited, then sent
// above the words. At 1440 and 390, with no mid-dot and no raw names.
// The CSV and citation formats are tested on their own first.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";

const { parseVocabCsv, vocabCsv, searchVocab, termable, csvRows } = await load("dictation/vocab");
const { toUpload, encodeWav, resample, mono, isWavType, wantsWav, ffmpegNote, wavOfPcm, RATE } = await load("dictation/wav");
const { Downsampler, PcmUpload, leBytes, toInt16, downmix, hubTakesStreams, mayStream, sendInPieces, streamId, PIECE_BYTES, PIECE_MOST, PCM_MOST, PCM_RATE, RETRY_MOST } = await load("dictation/pcm");
const { startCapture, WORKLET, ADD_MODULE_WAIT_MS } = await load("dictation/capture");
const { createSession, plainError, stoppedAt, RECORD_MOST_MS } = await load("dictation/session");
const { modelView, runnerWhy } = await load("dictation/models");
const { spokenFromOf, validThread, validProject, playAloudPlan } = await load("dictation/context");

/** A WAV's rate, channels, bits and samples, read as the hub reads one. */
function readWav(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (at) => String.fromCharCode(...bytes.subarray(at, at + 4));
  assert.equal(tag(0), "RIFF");
  assert.equal(tag(8), "WAVE");
  assert.equal(v.getUint32(4, true), bytes.length - 8, "the RIFF size");
  assert.equal(v.getUint32(40, true), bytes.length - 44, "the data size");
  const samples = Array.from({ length: (bytes.length - 44) / 2 }, (_, i) => v.getInt16(44 + i * 2, true) / 32767);
  return { format: v.getUint16(20, true), channels: v.getUint16(22, true), rate: v.getUint32(24, true), bits: v.getUint16(34, true), samples };
}
const tone = (rate, seconds) => Float32Array.from({ length: Math.round(rate * seconds) }, (_, i) => 0.5 * Math.sin((2 * Math.PI * 440 * i) / rate));
const rms = (xs) => Math.sqrt(xs.reduce((a, x) => a + x * x, 0) / xs.length);

test("every browser's recording goes to the hub as a 16 kHz mono WAV, needing no ffmpeg there", async () => {
  const recorded = new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 1, 2, 3]);
  // Chrome's WebM (48 kHz stereo), Safari's and iPhone's M4A (44.1 kHz mono), Firefox's Ogg, 16 kHz already.
  for (const [mime, rate, channels] of [
    ["audio/webm;codecs=opus", 48000, 2],
    ["audio/mp4", 44100, 1],
    ["audio/mp4;codecs=mp4a.40.2", 48000, 1],
    ["audio/ogg;codecs=opus", 48000, 1],
    ["audio/webm", 16000, 1],
  ]) {
    let given = null;
    const decode = async (buf) => {
      given = new Uint8Array(buf);
      return { sampleRate: rate, channels: Array.from({ length: channels }, () => tone(rate, 0.5)) };
    };
    const up = await toUpload(recorded, mime, decode);
    assert.deepEqual([...given], [...recorded], `${mime}: the recording is what is decoded`);
    assert.equal(up.mime, "audio/wav", mime);
    assert.ok(!up.empty);
    const wav = readWav(up.bytes);
    assert.deepEqual([wav.format, wav.channels, wav.rate, wav.bits], [1, 1, RATE, 16], `${mime}: PCM, mono, 16 kHz, 16-bit`);
    assert.ok(Math.abs(wav.samples.length - RATE / 2) <= 1, `${mime}: half a second, ${wav.samples.length} samples`);
    assert.ok(Math.abs(rms(wav.samples) - 0.354) < 0.03, `${mime}: the tone kept, RMS ${rms(wav.samples)}`);
  }
});

test("each local model shows its bar, its one line and its buttons for how it and its runner stand", () => {
  const base = { id: "p", label: "Parakeet", language: "English", note: "", runtime: "parakeet_onnx", recommended: true, bytes: 1000 };
  const show = (m, inUse = false, runners = {}) => {
    const v = modelView({ ...base, ...m }, inUse, runners);
    return { bar: v.fetching ? v.pct : null, line: v.line && `${v.line.error ? "!" : ""}${v.line.text}`, tag: v.tag, buttons: v.actions.map((a) => `${a.label}:${a.act}`) };
  };
  // Not there yet: one tap installs it and its runner, and uses it.
  assert.deepEqual(show({ state: "not_installed", runner: "auto_installable" }), { bar: null, line: null, tag: false, buttons: ["Install and use:install"] });
  // No runner the hub can install: downloaded only, never put in use, and said before.
  assert.deepEqual(show({ state: "not_installed", runner: "missing" }), { bar: null, line: "Needs a Parakeet runner on the hub", tag: false, buttons: ["Download:download"] });
  assert.deepEqual(show({ state: "failed", runner: "missing", error: "x" }).buttons, ["Try again:download"]);
  assert.deepEqual(show({ state: "failed", runner: "auto_installable", error: "x" }), { bar: null, line: "!Download failed", tag: false, buttons: ["Try again:install"] });
  // On its way, the runner's bytes counted in: the bar never past 100.
  assert.deepEqual(show({ state: "downloading", received: 600, total_bytes: 2000, runner: "downloading" }), { bar: 30, line: null, tag: false, buttons: ["Cancel:cancel"] });
  assert.equal(show({ state: "downloading", received: 5000, total_bytes: 2000 }).bar, 100);
  // Installed, its runner on its way: the runner's bar, and Cancel stops only the runner.
  assert.deepEqual(show({ state: "installed", received: 50, total_bytes: 200, runner: "downloading" }, true), { bar: 25, line: null, tag: false, buttons: ["Cancel:cancel_runner"] });
  // Its runner failed: why, in words, and Try again, in use or not.
  const failed = { state: "installed", runner: "failed", runner_error: "the runner does not start on this machine: ./whisper-cli: error while loading shared libraries: libgomp.so.1: cannot open shared object file" };
  assert.deepEqual(show(failed, true), { bar: null, line: "!The runner can't start on the hub: it needs libgomp.so.1", tag: false, buttons: ["Try again:install"] });
  assert.deepEqual(show(failed, false).buttons, ["Try again:install", "Remove:remove"]);
  // In use: its tag (a runner there is left out of `runner`, named in `runners`), or the runner to install.
  assert.deepEqual(show({ state: "installed" }, true, { parakeet_onnx: "/hub/runners/parakeet_onnx/bin/sherpa-onnx-offline" }), { bar: null, line: null, tag: true, buttons: [] });
  assert.deepEqual(show({ state: "installed" }, true, { command: "my-stt" }).tag, true);
  assert.deepEqual(show({ state: "installed", runner: "auto_installable" }, true).buttons, ["Install runner:install"]);
  assert.deepEqual(show({ state: "installed", runner: "missing" }, true), { bar: null, line: "Needs a Parakeet runner on the hub", tag: true, buttons: [] });
  // Not in use: Use and Remove; with no runner at all, Remove alone.
  assert.deepEqual(show({ state: "installed", runner: "auto_installable" }).buttons, ["Use:use", "Remove:remove"]);
  assert.deepEqual(show({ state: "installed", runner: "missing" }).buttons, ["Remove:remove"]);
  // An older hub says only where it found runners.
  assert.deepEqual(show({ state: "installed" }, false, { parakeet_onnx: "/usr/bin/sherpa-onnx-offline" }).buttons, ["Use:use", "Remove:remove"]);
  assert.equal(modelView({ ...base, state: "installed" }, false, {}).runner, "missing");
  // Why a runner failed, never as the hub says it.
  assert.equal(runnerWhy("the parakeet_onnx runner did not match its pinned checksum (12 bytes, sha256 ab); nothing was kept"), "The runner download didn't match");
  assert.equal(runnerWhy("the file is larger than its pinned size"), "The runner download didn't match");
  assert.equal(runnerWhy("https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/x.tar.bz2: client error (Connect)"), "The runner download didn't finish");
  assert.equal(runnerWhy("the runner does not start on this machine: ./whisper-cli: symbol lookup error: ./libggml.so.1: undefined symbol: ggml_backend_load"), "The runner can't start on the hub");
  assert.equal(runnerWhy("https://github.com/x did not answer"), "The runner download didn't finish");
  assert.equal(runnerWhy("the runner does not start on this machine: /lib/libc.so.6: version 'GLIBC_2.34' not found (required by ./sherpa-onnx-offline)"), "The runner can't start on the hub: it needs a newer libc.so.6");
  assert.equal(runnerWhy("the runner does not start on this machine: it was stopped by signal 9"), "The runner can't start on the hub");
  assert.equal(runnerWhy(undefined), "The runner didn't install");
  for (const m of [{ state: "installed", runner: "failed", runner_error: "the runner does not start on this machine: `x`" }]) assert.ok(!/`|_|sha256/.test(show(m).line), show(m).line);
});

test("a recording the browser cannot decode goes as it was recorded; nothing recorded goes nowhere", async () => {
  const recorded = new Uint8Array([1, 2, 3, 4]);
  const failing = async () => {
    throw new Error("EncodingError: Unable to decode audio data");
  };
  assert.deepEqual(await toUpload(recorded, "audio/mp4", failing), { bytes: recorded, mime: "audio/mp4" });
  // No decoder at all (no Web Audio): as recorded.
  assert.deepEqual(await toUpload(recorded, "audio/webm;codecs=opus", null), { bytes: recorded, mime: "audio/webm;codecs=opus" });
  // A WAV already is sent as it is: the hub makes any WAV 16 kHz mono itself.
  let asked = false;
  const wav = encodeWav(tone(48000, 0.1), 48000);
  const up = await toUpload(wav, "audio/wav", async () => ((asked = true), { sampleRate: 1, channels: [] }));
  assert.equal(up.bytes, wav);
  assert.equal(asked, false);
  // Empty bytes, or a recording that decodes to no samples: nothing to send.
  assert.equal((await toUpload(new Uint8Array(0), "audio/webm", failing)).empty, true);
  assert.equal((await toUpload(recorded, "audio/webm", async () => ({ sampleRate: 48000, channels: [new Float32Array(0)] }))).empty, true);
  // A decode that says nothing of its rate or channels: as recorded.
  assert.equal((await toUpload(recorded, "audio/webm", async () => ({ sampleRate: 0, channels: [tone(48000, 0.1)] }))).mime, "audio/webm");
  // A WAV larger than the hub takes: the recording, which is smaller.
  const big = await toUpload(recorded, "audio/webm", async () => ({ sampleRate: 16000, channels: [tone(16000, 1)] }), 1000);
  assert.equal(big.mime, "audio/webm");
  assert.ok(isWavType("audio/x-wav") && isWavType("Audio/WAV; codecs=1") && !isWavType("audio/webm"));
});

test("only a local model or chat audio gets a WAV; a cloud transcriptions endpoint gets the recording", async () => {
  assert.equal(wantsWav({ transcription: { mode: "local", local_model: "m", wire_format: "audio_transcriptions" } }), true);
  assert.equal(wantsWav({ transcription: { mode: "api", wire_format: "chat_input_audio" } }), true);
  assert.equal(wantsWav({ transcription: { mode: "api", wire_format: "audio_transcriptions" } }), false);
  assert.equal(wantsWav({ transcription: { mode: "off" } }), false);
  assert.equal(wantsWav(null), false);
  // Not decoded at all: the recording goes as it was, in its own format.
  const recorded = new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 1, 2, 3]);
  const up = await toUpload(recorded, "audio/webm;codecs=opus", null);
  assert.equal(up.bytes, recorded);
  assert.equal(up.mime, "audio/webm;codecs=opus");
  assert.equal((await toUpload(new Uint8Array(0), "audio/webm", null)).empty, true, "nothing recorded still goes nowhere");
});

test("Settings says a channel's voice notes need ffmpeg only when the hub has none and would make a WAV of one", () => {
  // As the hub sends the row: the format is always there, whatever the mode.
  const local = { transcription: { mode: "local", local_model: "m", wire_format: "audio_transcriptions" } };
  const chat = { transcription: { mode: "api", wire_format: "chat_input_audio" } };
  const endpoint = { transcription: { mode: "api", wire_format: "audio_transcriptions" } };
  assert.equal(ffmpegNote(local, false, 1), true);
  assert.equal(ffmpegNote(chat, false, 2), true);
  // A transcriptions endpoint takes a voice note as it came.
  assert.equal(ffmpegNote(endpoint, false, 1), false);
  // No channel: nothing but the app's own recordings, which reach the hub as WAV.
  assert.equal(ffmpegNote(local, false, 0), false);
  // The hub has ffmpeg, or has not said (an older hub).
  assert.equal(ffmpegNote(local, true, 1), false);
  assert.equal(ffmpegNote(local, undefined, 1), false);
  assert.equal(ffmpegNote({ transcription: { mode: "off" } }, false, 1), false);
  // Turned off after a chat-audio provider (OpenRouter's format): the format stays, but nothing makes a WAV.
  assert.equal(ffmpegNote({ transcription: { mode: "off", wire_format: "chat_input_audio" } }, false, 1), false);
  assert.equal(ffmpegNote(null, false, 1), false);
});

test("resampling and downmixing keep a recording's length and level", () => {
  assert.equal(resample(new Float32Array(48000), 48000, 16000).length, 16000);
  assert.equal(resample(new Float32Array(44100), 44100, 16000).length, 16000);
  assert.equal(resample(new Float32Array(8000), 8000, 16000).length, 16000);
  assert.ok(resample(new Float32Array(48000).fill(0.25), 48000, 16000).every((s) => Math.abs(s - 0.25) < 1e-6));
  assert.deepEqual([...mono([Float32Array.of(1, 0.5), Float32Array.of(0, 0.5)])], [0.5, 0.5]);
  // Out-of-range and broken samples are clipped or silenced, never wrapped.
  const wav = readWav(encodeWav(Float32Array.of(2, -2, NaN), 16000));
  assert.deepEqual(wav.samples.map((s) => Math.round(s)), [1, -1, 0]);
});

test("what is missing on the hub is said apart from a recording it could not read", () => {
  // Missing runner: said as the runner, never as an unreadable recording (the hub checks it first).
  assert.equal(plainError("no Parakeet runner is installed on the hub's machine: install sherpa-onnx (`sherpa-onnx-offline`) or parakeet-mlx, or set PILL_LOCAL_STT_CMD"), "The hub needs a Parakeet runner");
  assert.equal(plainError("no Whisper runner is installed on the hub's machine: install whisper.cpp (`whisper-cli`), or set PILL_LOCAL_STT_CMD"), "The hub needs a Whisper runner");
  // The hub installing the runner itself: said as setting up, never as missing.
  assert.equal(plainError("the model's runner is still installing on the hub: try again once it is done"), "Still setting up the model on the hub");
  // Missing converter, for a recording that is not WAV, directly or for a cloud model.
  const noFfmpeg = "ffmpeg is needed on the hub's machine to read recordings that are not WAV (install it, for example `apt install ffmpeg` or `brew install ffmpeg`)";
  assert.equal(plainError(noFfmpeg), "The hub needs ffmpeg to read this recording");
  assert.equal(plainError(`this recording could not be made ready for OpenAI: ${noFfmpeg}`), "The hub needs ffmpeg to read this recording");
  // A runner that ran and failed.
  assert.equal(plainError("the local runner failed: Segmentation fault"), "The model failed on the hub. Try again.");
  assert.equal(plainError("the local runner did not start: No such file or directory"), "The model failed on the hub. Try again.");
  // Only a recording that truly could not be read is said to be one.
  for (const unreadable of [
    "the recording could not be read as a WAV: it holds no audio",
    "ffmpeg could not read the audio: Invalid data found when processing input",
    "this recording could not be made ready for OpenAI: ffmpeg could not read the audio: EBML header parsing failed",
    "`video/x-foo` is not audio the hub takes",
  ]) {
    assert.equal(plainError(unreadable), "The hub could not read this recording", unreadable);
  }
  assert.equal(plainError("ffmpeg took over 60 s to read the audio"), "It took too long. Try again.");
  // The hub still downloading its own ffmpeg past the wait: a retry, never an unreadable recording.
  assert.equal(plainError("the wait for ffmpeg timed out: it is being downloaded on the hub to read this recording; try again in a moment"), "It took too long. Try again.");
});

const { withCitations, readCitations, citationBlock, excerptOf } = await load("dictation/cite");
const { placed, roomOver, screenRoom } = await load("thread/placed");

test("a vocabulary CSV: a header or none, quotes, aliases, and back again", () => {
  const read = parseVocabCsv('Term,Aliases,Note\nKubernetes,"kuber netties; cube",container system\n"Smith, J.",smith jay|jay smith,\n,orphan,\nkubernetes,k8s,again\n');
  assert.equal(read.header, true);
  assert.equal(read.skipped, 1);
  assert.deepEqual(read.entries, [
    { term: "kubernetes", aliases: ["k8s"], note: "again" },
    { term: "Smith, J.", aliases: ["smith jay", "jay smith"], note: "" },
  ]);
  const bare = parseVocabCsv("Pill\nAnthropic,anthropik\n");
  assert.equal(bare.header, false);
  assert.deepEqual(bare.entries.map((e) => e.term), ["Pill", "Anthropic"]);
  const out = vocabCsv([{ term: 'Say "hi"', aliases: ["a", "b"], note: "x, y" }]);
  assert.equal(out, 'term,aliases,note\n"Say ""hi""\",a; b,"x, y"\n');
  assert.deepEqual(parseVocabCsv(out).entries, [{ term: 'Say "hi"', aliases: ["a", "b"], note: "x, y" }]);
  assert.deepEqual(csvRows('a,"line\none"\r\nb,c'), [["a", "line\none"], ["b", "c"]]);
  assert.deepEqual(searchVocab([{ term: "Pill", aliases: ["pil"], note: "" }, { term: "Hub", aliases: [], note: "the server" }], "SERVER").map((e) => e.term), ["Hub"]);
  assert.equal(termable("Kubernetes"), true);
  assert.equal(termable("two\nlines"), false);
  assert.equal(termable("x".repeat(81)), false);
});

test("a vocabulary CSV is read and written as the hub reads and writes it", async () => {
  const { readFileSync } = await import("node:fs");
  const cases = JSON.parse(readFileSync(new URL("../../../crates/proto/src/vocab_cases.json", import.meta.url), "utf8"));
  for (const c of cases.read) {
    const read = parseVocabCsv(c.csv);
    assert.deepEqual(read.entries, c.entries, c.name);
    assert.equal(read.skipped, c.skipped, c.name);
  }
  for (const c of cases.write) {
    assert.equal(vocabCsv(c.entries), c.csv, c.name);
    assert.deepEqual(parseVocabCsv(vocabCsv(c.entries)).entries, c.entries, `${c.name} reads back`);
  }
  // A formula is never written as one: a spreadsheet shows it.
  for (const start of ["=", "+", "-", "@", "\t", "\r"]) {
    const line = vocabCsv([{ term: `${start}1`, aliases: [], note: "" }]).split("\n")[1];
    assert.ok(line.startsWith("'") || line.startsWith('"\''), JSON.stringify(line));
  }
});

/** A microphone, a recorder and a hub for the session, each answered when the test says. */
function rig(extra = {}) {
  const later = () => {
    let done;
    const p = new Promise((r) => (done = r));
    return { p, done };
  };
  const log = { streams: [], recorders: [], sends: [], ctxs: [], view: { phase: "idle", owner: null, said: null } };
  const deps = {
    can: () => true,
    getStream: () => {
      const s = { live: true, tracks: [{ stop: () => (s.live = false) }], getTracks: () => s.tracks, wait: later() };
      log.streams.push(s);
      return s.wait.p.then(() => s);
    },
    type: () => "audio/webm;codecs=opus",
    recorder: () => {
      const r = { state: "inactive", mimeType: "audio/webm;codecs=opus", ondataavailable: null, onstop: null, start() { this.state = "recording"; }, stop() { this.state = "inactive"; this.ondataavailable?.({ data: { size: 5 } }); this.onstop?.(); } };
      log.recorders.push(r);
      return r;
    },
    send: (_chunks, _type, ctx) => {
      log.ctxs.push(ctx);
      const w = later();
      log.sends.push(w);
      return w.p;
    },
    now: () => 0,
    ...extra,
  };
  const view = { phase: (p) => (log.view.phase = p), owner: (o) => (log.view.owner = o), since: () => {}, said: (s) => (log.view.said = s) };
  return { log, session: createSession(deps, view) };
}
const tick = () => new Promise((r) => setTimeout(r, 0));

test("a recording cancelled while the microphone is asked for lets it go at once", async () => {
  const { log, session } = rig();
  const words = [];
  void session.toggle("mic-a", true, (w) => words.push(w), () => {});
  assert.equal(log.view.phase, "starting");
  session.cancel();
  assert.equal(log.view.phase, "idle");
  // The browser answers after the cancel: its stream is closed, nothing records.
  log.streams[0].wait.done();
  await tick();
  assert.equal(log.streams[0].live, false, "the microphone is let go");
  assert.equal(log.recorders.length, 0);
  assert.equal(log.view.phase, "idle");
  // Unmounted mid-recording: the recorder stopped, the stream closed, nothing sent.
  void session.toggle("mic-a", true, (w) => words.push(w), () => {});
  log.streams[1].wait.done();
  await tick();
  assert.equal(log.view.phase, "recording");
  session.cancel();
  assert.equal(log.recorders[0].state, "inactive");
  assert.equal(log.streams[1].live, false);
  assert.equal(log.sends.length, 0, "a cancelled recording is not sent");
  assert.deepEqual(words, []);
});

test("a recording cancelled while it is written down drops its words, and the next one is its own", async () => {
  const { log, session } = rig();
  const words = [];
  void session.toggle("mic-a", true, (w) => words.push(`a:${w}`), () => {});
  log.streams[0].wait.done();
  await tick();
  session.stop();
  await tick();
  assert.equal(log.view.phase, "working");
  assert.equal(log.streams[0].live, false, "the microphone is let go once it stops");
  session.cancel();
  assert.equal(log.view.phase, "idle");
  // Another starts at once, on another mic.
  void session.toggle("mic-b", true, (w) => words.push(`b:${w}`), () => {});
  log.streams[1].wait.done();
  await tick();
  assert.equal(log.view.owner, "mic-b");
  // The first's words come back now: dropped, and the second is untouched.
  log.sends[0].done({ ok: true, text: "old words" });
  await tick();
  assert.deepEqual(words, []);
  assert.equal(log.view.phase, "recording");
  assert.equal(log.view.owner, "mic-b");
  session.stop();
  await tick();
  log.sends[1].done({ ok: true, text: "new words" });
  await tick();
  assert.deepEqual(words, ["b:new words"]);
  assert.equal(log.view.phase, "idle");
});

test("each recording is sent with where it was spoken from as it stood when it started, and none leaks to the next", async () => {
  const { log, session } = rig();
  const record = async (who, ctx) => {
    void session.toggle(who, true, () => {}, () => {}, ctx);
    log.streams.at(-1).wait.done();
    await tick();
    return ctx;
  };
  // Changed while recording (the member moved to another thread): the start's place goes.
  const ctx = await record("mic-a", { project: "prj_1", thread: "thr_1" });
  ctx.project = "prj_2";
  ctx.thread = "thr_2";
  session.stop();
  await tick();
  log.sends[0].done({ ok: true, text: "one" });
  await tick();
  // The next, from nowhere in particular, carries nothing of the first.
  await record("mic-b", undefined);
  session.stop();
  await tick();
  log.sends[1].done({ ok: true, text: "two" });
  await tick();
  // A project alone, and empty fields dropped.
  await record("mic-c", { project: "prj_3", thread: "" });
  session.stop();
  await tick();
  log.sends[2].done({ ok: true, text: "three" });
  await tick();
  assert.deepEqual(log.ctxs, [{ project: "prj_1", thread: "thr_1" }, undefined, { project: "prj_3" }]);
});

test("the hub is warmed as the mic opens, once a while for a place, and a warm that throws or a session without one changes nothing", async () => {
  let clock = 0;
  const warms = [];
  const { log, session } = rig({ now: () => clock, warm: (ctx) => warms.push(ctx) });
  const record = async (who, ctx) => {
    void session.toggle(who, true, () => {}, () => {}, ctx);
    // Not before the microphone is open: a refused one warms nothing.
    assert.equal(warms.length, warmsBefore);
    log.streams.at(-1).wait.done();
    await tick();
    session.stop();
    await tick();
    log.sends.at(-1).done({ ok: true, text: "words" });
    await tick();
  };
  let warmsBefore = 0;
  await record("mic-a", { project: "prj_1", thread: "thr_1" });
  assert.deepEqual(warms, [{ project: "prj_1", thread: "thr_1" }]);
  // Again at once from the same place: passed over.
  warmsBefore = warms.length;
  clock += 500;
  await record("mic-a", { project: "prj_1", thread: "thr_1" });
  assert.equal(warms.length, 1);
  // Another place at once, then the same place once the while is over.
  await record("mic-a", { project: "prj_2" });
  warmsBefore = warms.length;
  clock += 2_000;
  await record("mic-a", { project: "prj_2" });
  assert.deepEqual(warms, [{ project: "prj_1", thread: "thr_1" }, { project: "prj_2" }, { project: "prj_2" }]);
  // A microphone refused: no warm at all.
  clock += 2_000;
  const refused = rig({ now: () => clock, getStream: () => Promise.reject(new Error("denied")), warm: (ctx) => warms.push(ctx) });
  await refused.session.toggle("mic-z", true, () => {}, () => {}, { thread: "thr_9" });
  assert.equal(warms.length, 3);
  assert.deepEqual(refused.log.view.said, { owner: "mic-z", why: "No microphone access" });
  // A warm that throws (an older hub, no line) is passed over: the words still come.
  const words = [];
  const throwing = rig({ warm: () => { throw new Error("no hub"); } });
  void throwing.session.toggle("mic-t", true, (w) => words.push(w), () => {});
  throwing.log.streams[0].wait.done();
  await tick();
  assert.equal(throwing.log.view.phase, "recording");
  throwing.session.stop();
  await tick();
  throwing.log.sends[0].done({ ok: true, text: "still heard" });
  await tick();
  assert.deepEqual(words, ["still heard"]);
  assert.equal(throwing.log.view.said, null);
});

test("a mic is spoken from a real thread or project, its caller's before the screen's, and a scoped one never from the screen", () => {
  const T = "thr_01JD0000000000000000000001";
  const P = "prj_01JD0000000000000000000002";
  const SCREEN_T = "thr_01JD00000000000000000000SC";
  const SCREEN_P = "prj_01JD00000000000000000000SC";
  let looked = 0;
  const screen = () => (looked++, { project: SCREEN_P, screen: { kind: "thread", id: SCREEN_T } });
  assert.equal(validThread(T), T);
  assert.equal(validProject(P), P);
  for (const bad of ["ask_01JD0000000000000000000003", "thr_short", "thr_01jd0000000000000000000001", ` ${T}`, "", null, undefined, 7, P]) {
    assert.equal(validThread(bad), undefined, String(bad));
  }
  assert.equal(validProject("ask_01JD0000000000000000000003"), undefined);
  assert.equal(validProject(T), undefined);
  // The caller's own target, never mixed with the screen's.
  assert.deepEqual(spokenFromOf({ thread: T, project: P }, screen), { project: P, thread: T });
  assert.deepEqual(spokenFromOf({ thread: T }, screen), { thread: T });
  assert.deepEqual(spokenFromOf({ project: P }, screen), { project: P });
  assert.equal(looked, 0, "the screen is not read when the caller gives its target");
  // An ask's id is not a thread: not given, so the screen's (unscoped) or nothing (scoped).
  assert.deepEqual(spokenFromOf({ thread: "ask_01JD0000000000000000000003" }, screen), { project: SCREEN_P, thread: SCREEN_T });
  assert.deepEqual(spokenFromOf({ thread: "ask_01JD0000000000000000000003", scoped: true }, screen), {});
  assert.deepEqual(spokenFromOf({ scoped: true }, screen), {});
  assert.deepEqual(spokenFromOf({ scoped: true, thread: "nope", project: P }, screen), { project: P });
  // Neither given, not scoped: the screen, its ids checked too.
  assert.deepEqual(spokenFromOf({}, screen), { project: SCREEN_P, thread: SCREEN_T });
  assert.deepEqual(spokenFromOf({}, () => ({ project: null, screen: { kind: "board" } })), {});
  assert.deepEqual(spokenFromOf({}, () => ({ project: "junk", screen: { kind: "thread", id: "ask_x" } })), {});
});

test("Play aloud listens after only where an answer has somewhere to go, and where it is spoken from never sends", () => {
  const T = "thr_01JD0000000000000000000001";
  const P = "prj_01JD0000000000000000000002";
  // An ask that takes no words: where it is from is given, but nothing listens, nothing is sent.
  const noWords = playAloudPlan({ onAnswer: undefined, thread: undefined, from: { thread: T, project: P } });
  assert.equal(noWords.listenAfter, false);
  assert.equal(noWords.sendTo, undefined, "never thread.send into the ask's thread");
  assert.deepEqual(noWords.from, { thread: T, project: P, scoped: true });
  // An ask that takes words: it listens, the words go to `onAnswer`, spoken from the ask's place alone.
  const words = playAloudPlan({ onAnswer: () => {}, from: { thread: T, project: P } });
  assert.equal(words.listenAfter, true);
  assert.equal(words.sendTo, undefined);
  assert.deepEqual(words.from, { thread: T, project: P, scoped: true });
  // An agent's reply in a thread: the answer is sent into it, spoken from it.
  const reply = playAloudPlan({ thread: T });
  assert.deepEqual(reply, { listenAfter: true, sendTo: T, from: { thread: T } });
  // Nothing given: nothing to answer, spoken from the screen.
  assert.deepEqual(playAloudPlan({}), { listenAfter: false, from: {} });
});

test("what the hub says is never shown as it says it", async () => {
  const { log, session } = rig();
  void session.toggle("mic-a", true, () => {}, () => {});
  log.streams[0].wait.done();
  await tick();
  session.stop();
  await tick();
  log.sends[0].done({ ok: false, error: "the transcription model answered 400 Bad Request: {\"error\":{\"message\":\"whisper-base-en-q5_1 `input_audio.format` audio/webm\"}}" });
  await tick();
  assert.equal(log.view.said.why, "Not written down. Try again.");
  const raw = /`|whisper-|audio\/|dictation\.|_[a-z]|\{|object Object/;
  for (const said of [
    "OpenAI needs an API key: add it in Settings, Dictation",
    "whisper-base-en-q5_1 is not downloaded on the hub yet: download it first",
    "the transcription model answered 401 Unauthorized: bad key",
    "ffmpeg is needed on the hub's machine to read recordings that are not WAV (install it, for example `apt install ffmpeg` or `brew install ffmpeg`)",
    "no Parakeet runner is installed on the hub's machine: install sherpa-onnx (`sherpa-onnx-offline`) or parakeet-mlx, or set PILL_LOCAL_STT_CMD",
    "the local runner failed: thread 'main' panicked at src/main.rs:1",
    "a recording is at most 25 MB",
    "`key_ref` names a dictation key: `dictation:` and a name",
    "a provider's address is https://, or http:// to this machine",
    "`whisper-x` is not a verified local model; dictation.status lists them",
    "claude-code does not run `codex-only`: choose one of its models",
    "a CSV is at most 1 MB",
    "`Kubernetes` is in the vocabulary already",
    { toString: () => "[object Object]" },
    new Error("socket closed"),
  ]) {
    const plain = plainError(said);
    assert.ok(!raw.test(plain), `${String(said)} -> ${plain}`);
  }
  assert.equal(plainError("a CSV is at most 1 MB"), "The file is too large");
  assert.equal(plainError("a recording is at most 25 MB"), "That recording is too long");
  assert.equal(plainError({}), "");
  // No hub there is never a recording at fault.
  for (const why of ["offline", "the line dropped", "not connected to the hub"]) assert.equal(plainError(new Error(why)), "Not connected to the hub. Try again.");
  assert.equal(plainError("the hub has no room for this recording just now: try again in a moment"), "The hub is busy. Try again.");
});

test("the box beside a selection is wholly on the screen, at 390 and wide", () => {
  for (const [mid, width, screen] of [[10, 400, 390], [380, 400, 390], [195, 240, 390], [5, 240, 1440], [1435, 400, 1440], [700, 400, 1440]]) {
    const left = placed(mid, width, screenRoom(screen));
    const w = Math.min(width, screen - 24);
    assert.ok(left >= 12 && left + w <= screen - 12, `${mid},${width},${screen} -> ${left}`);
  }
  assert.equal(placed(700, 400, screenRoom(1440)), 500, "centred where it fits");
});

test("the box beside a selection keeps to the column its words are in, never over the sidebar", () => {
  const was = globalThis.getComputedStyle;
  globalThis.getComputedStyle = (el) => el.pad;
  /** A column as the page draws it: its box from `left`, `width` inside its scrollbar, `pad` at both ends. */
  const column = (left, width, pad = 0) => ({ getBoundingClientRect: () => ({ left }), clientLeft: 0, clientWidth: width, pad: { paddingLeft: `${pad}px`, paddingRight: `${pad}px` } });
  try {
    // An ask on an iPad (834): its words from 341, the sidebar before them. Centred on the words the box began at 315.
    const ask = roomOver(column(341, 462), 834);
    assert.deepEqual(ask, { left: 341, right: 803 });
    assert.equal(placed(515, 400, ask), 341, "level with the words' own edge");
    assert.equal(placed(790, 240, ask), 563, "and with their end");
    // A thread's scroller spans its pane: its padding is what stands between the sidebar and the words.
    assert.deepEqual(roomOver(column(324, 500, 16), 834), { left: 340, right: 808 });
    // A phone: the page's own 16, never past the screen's edges; a column with no padding still keeps the screen's 12.
    assert.deepEqual(roomOver(column(0, 390, 16), 390), { left: 16, right: 374 });
    assert.deepEqual(roomOver(column(0, 390), 390), screenRoom(390));
    // No column, or one too narrow to hold a box: the screen.
    assert.deepEqual(roomOver(undefined, 390), screenRoom(390));
    assert.deepEqual(roomOver(column(600, 200), 834), screenRoom(834));
  } finally {
    globalThis.getComputedStyle = was;
  }
});


// ---------------------------------------------------- streamed as it is heard

/** `seconds` of a 440 Hz tone at 16 kHz as the little-endian 16-bit PCM the worklet hands over. */
const tonePcm = (seconds) => leBytes(toInt16(tone(RATE, seconds)));

/**
 * A hub for a streamed recording: each call logged; `fail` says which calls fail (`begin`, `chunk:<seq>`, `end`),
 * `hold` holds every piece's answer until it is let go, so what is in flight can be counted. `pieces`: whether the hub
 * still takes pieces when a recording goes again (an older one it moved to meanwhile does not); `fail` is of the first
 * recording alone, or of every one with `always`.
 */
function streamHub({ fail = [], hold = false, pieces = true, always = false } = {}) {
  const log = { calls: [], pieces: [], inflight: 0, most: 0, aborts: 0, wholes: [], held: [] };
  const no = (what) => Promise.reject(new Error(`${what} refused`));
  let nth = 0;
  const fails = (what) => (always || nth === 1) && fail.includes(what);
  const hub = {
    takesPieces: async () => pieces,
    begin: async (id) => {
      nth++;
      log.calls.push(`begin:${id}`);
      // A recording of its own: what came of one before it is forgotten.
      log.earlier = [...(log.earlier ?? []), ...log.pieces];
      log.pieces = [];
      return fails("begin") ? no("begin") : undefined;
    },
    chunk: (id, seq, b64) => {
      log.calls.push(`chunk:${seq}`);
      log.pieces.push({ seq, bytes: Buffer.from(b64, "base64") });
      log.inflight++;
      log.most = Math.max(log.most, log.inflight);
      const answer = () => {
        log.inflight--;
        return fails(`chunk:${seq}`) ? no(`chunk ${seq}`) : undefined;
      };
      if (!hold) return Promise.resolve().then(answer);
      return new Promise((ok, bad) => log.held.push(() => Promise.resolve().then(answer).then(ok, bad)));
    },
    end: async () => {
      log.calls.push("end");
      if (fails("end")) return no("end");
      const total = log.pieces.reduce((a, p) => a + p.bytes.length, 0);
      return { ok: true, text: `streamed ${total}` };
    },
    abort: () => {
      log.calls.push("abort");
      log.aborts++;
    },
    whole: async (pcm) => {
      log.calls.push("whole");
      log.wholes.push(Uint8Array.from(pcm));
      return { ok: true, text: `whole ${pcm.length}` };
    },
  };
  return { hub, log };
}
/** No try to stream again while the member speaks: what `finish` does then. */
const never = () => () => {};
/** Waits held until `next` is called: what `after` is given, and how long each was to be. */
function waits() {
  const w = { ms: [], due: [], after: (ms, fn) => (w.ms.push(ms), w.due.push(fn), () => void w.due.splice(w.due.indexOf(fn), 1)), next: () => w.due.shift()?.() };
  return w;
}
const joined = (pieces) => Buffer.concat(pieces.map((p) => p.bytes));
/** Feeds `pcm` as the worklet does: a tenth of a second at a time. */
async function speak(upload, pcm) {
  for (let at = 0; at < pcm.length; at += 3_200) {
    upload.push(pcm.subarray(at, at + 3_200));
    await tick();
  }
}

test("the mic's samples are made 16 kHz a block at a time exactly as a whole recording is, at any rate", () => {
  for (const rate of [48000, 44100, 22050, 16000, 8000]) {
    const x = tone(rate, 1.3);
    const whole = toInt16(resample(x, rate, RATE));
    const down = new Downsampler(rate);
    const parts = [];
    for (let at = 0; at < x.length; at += 128) parts.push(down.push(x.subarray(at, at + 128)));
    parts.push(down.flush());
    const streamed = Int16Array.from(parts.flatMap((p) => [...p]));
    assert.equal(streamed.length, whole.length, `${rate} Hz: as many samples`);
    let off = 0;
    for (let i = 0; i < whole.length; i++) off = Math.max(off, Math.abs(streamed[i] - whole[i]));
    assert.ok(off <= 1, `${rate} Hz: within one step of the whole (${off})`);
  }
  // Stereo is averaged; the bytes are little-endian whatever the machine.
  assert.deepEqual([...downmix([Float32Array.of(1, 0), Float32Array.of(0, 0, 9)])], [0.5, 0]);
  assert.deepEqual([...leBytes(Int16Array.of(1, -2))], [1, 0, 0xfe, 0xff]);
  assert.deepEqual([...toInt16([2, -2, NaN, 0.5])], [32767, -32767, 0, 16384]);
});

test("a recording streamed as it is heard: 25 seconds in turn, one piece in flight, and the hub's WAV is the samples", async () => {
  const { hub, log } = streamHub({ hold: true });
  const upload = new PcmUpload(hub, "rec-1");
  const pcm = tonePcm(25);
  assert.ok(pcm.length > 768 * 1024 * 0.75, "past what one message carries whole through a pill.link relay");
  // Spoken while the hub is slow: what waits goes together in the next piece, never two at once.
  const speaking = speak(upload, pcm);
  for (let i = 0; i < 2000 && (log.held.length || log.inflight || upload.kept < pcm.length); i++) {
    log.held.shift()?.();
    await tick();
  }
  await speaking;
  const finished = upload.finish();
  for (let i = 0; i < 2000 && upload.went === null; i++) {
    log.held.shift()?.();
    await tick();
  }
  const heard = await finished;
  assert.equal(log.most, 1, "one piece in flight at a time");
  assert.deepEqual(log.pieces.map((p) => p.seq), log.pieces.map((_, i) => i), "every piece in turn, none missing");
  assert.ok(log.pieces.every((p) => p.bytes.length % 2 === 0 && p.bytes.length <= PIECE_MOST), "whole samples, never past a piece's most");
  assert.ok(log.pieces.slice(0, -1).every((p) => p.bytes.length >= PIECE_BYTES), "a piece goes once half a second is heard");
  assert.deepEqual(joined(log.pieces), Buffer.from(pcm), "every sample, in order");
  assert.equal(heard.text, `streamed ${pcm.length}`);
  assert.equal(upload.went, "streamed");
  assert.deepEqual(log.calls.filter((c) => !c.startsWith("chunk")), ["begin:rec-1", "end"], "no abort, nothing sent whole");
  assert.equal(upload.kept, 0, "let go once written down");
  // What the hub makes of it, as `wavOfPcm` does here: the samples, 16 kHz mono 16-bit.
  const wav = readWav(wavOfPcm(pcm));
  assert.deepEqual([wav.format, wav.channels, wav.rate, wav.bits, wav.samples.length], [1, 1, RATE, 16, pcm.length / 2]);
  assert.ok(Math.abs(rms(wav.samples) - 0.354) < 0.03);
});

test("a piece refused mid-recording stops the streaming, and every sample goes again in pieces when the member stops", async () => {
  // 25 seconds: past the 18 one message carries through a pill.link relay.
  const { hub, log } = streamHub({ fail: ["chunk:3"] });
  const upload = new PcmUpload(hub, "rec-2", { after: never });
  const pcm = tonePcm(25);
  await speak(upload, pcm);
  assert.equal(upload.streaming, false);
  assert.equal(log.aborts, 1, "the hub is told to forget it, once");
  assert.equal(log.pieces.at(-1).seq, 3, "nothing more streamed after the refusal");
  const heard = await upload.finish();
  assert.equal(upload.went, "again");
  assert.equal(heard.text, `streamed ${pcm.length}`);
  assert.deepEqual(joined(log.pieces), Buffer.from(pcm), "every sample kept, the ones heard after the refusal too");
  assert.deepEqual(log.pieces.map((p) => p.seq), [0, 1, 2, 3], "from its start, in the largest pieces a relay takes well");
  assert.ok(log.pieces.every((p) => p.bytes.length <= PIECE_MOST));
  assert.deepEqual(log.calls.filter((c) => !c.startsWith("chunk")), ["begin:rec-2", "abort", "begin:rec-2-1", "end"], "a recording of its own, never one message");
  assert.equal(upload.kept, 0);
});

test("a hub that will not begin, or never answers the end, still gets the whole recording, in pieces", async () => {
  for (const fail of [["begin"], ["end"]]) {
    const { hub, log } = streamHub({ fail });
    const upload = new PcmUpload(hub, "rec-3", { after: never });
    const pcm = tonePcm(20);
    await speak(upload, pcm);
    if (fail[0] === "begin") assert.equal(log.pieces.length, 0, "nothing streamed to a hub that would not begin");
    const heard = await upload.finish();
    assert.equal(upload.went, "again", fail[0]);
    assert.equal(heard.text, `streamed ${pcm.length}`, fail[0]);
    assert.deepEqual(joined(log.pieces), Buffer.from(pcm), fail[0]);
    assert.equal(log.wholes.length, 0, fail[0]);
  }
});

test("only a hub that takes no pieces is sent the recording in one message", async () => {
  const { hub, log } = streamHub({ fail: ["chunk:1"], pieces: false });
  const upload = new PcmUpload(hub, "rec-old", { after: never });
  const pcm = tonePcm(4);
  await speak(upload, pcm);
  const heard = await upload.finish();
  assert.equal(upload.went, "whole");
  assert.equal(heard.text, `whole ${pcm.length}`);
  assert.deepEqual(Buffer.from(log.wholes[0]), Buffer.from(pcm));
});

/** A second of PCM no other second is: said over, its samples say where they are from. */
const second = (n) => leBytes(Int16Array.from({ length: PCM_RATE }, (_, i) => ((n * 7 + i) % 20_000) - 10_000));

test("a recording past ten minutes is streamed whole, and one that fails goes again whole, by itself or by Retry", async () => {
  assert.equal(PCM_MOST, 4 * 3_600 * RATE * 2, "as long as the hub takes");
  const spoken = Buffer.concat(Array.from({ length: 660 }, (_, n) => second(n)));
  const say = async (upload) => {
    for (let n = 0; n < 660; n++) {
      upload.push(second(n));
      if (n % 8 === 0) await tick();
    }
  };
  const { hub, log } = streamHub();
  const upload = new PcmUpload(hub, "rec-11min");
  await say(upload);
  assert.equal((await upload.finish()).text, `streamed ${spoken.length}`);
  assert.ok(joined(log.pieces).equals(spoken), "nothing dropped at ten minutes");
  // The line drops part-way, and again as it goes again: kept, and Retry sends all of it.
  const twice = streamHub({ fail: ["chunk:5"], always: true });
  const up = new PcmUpload(twice.hub, "rec-11min-b", { after: never });
  await say(up);
  await assert.rejects(up.finish(), /chunk 5 refused/);
  assert.equal(up.retained, true);
  assert.equal(twice.log.aborts, 2, "each one it began is called off");
  twice.hub.chunk = hub.chunk;
  twice.hub.end = hub.end;
  log.pieces = [];
  assert.equal((await up.retryWhole()).text, `streamed ${spoken.length}`);
  assert.ok(joined(log.pieces).equals(spoken), "every word, from its start");
  assert.ok(log.pieces.every((p) => p.bytes.length <= PIECE_MOST), "never more than a relay takes well at once");
  assert.equal(twice.log.wholes.length, 0);
});

test("past half an hour only what the hub has is let go, and such a recording is never sent again in part", async () => {
  assert.equal(RETRY_MOST, 1_800 * RATE * 2);
  const block = PIECE_MOST;
  // The bounds in small: four blocks kept.
  const { hub, log } = streamHub();
  const upload = new PcmUpload(hub, "rec-long", { retryMost: 4 * block });
  const spoken = [];
  for (let n = 0; n < 100; n++) {
    spoken.push(second(n));
    upload.push(second(n));
    await tick();
    assert.ok(upload.kept <= 5 * block + PCM_RATE * 2, `bounded: ${upload.kept}`);
  }
  assert.equal(upload.retained, false, "its start is let go");
  assert.equal((await upload.finish()).text, `streamed ${100 * PCM_RATE * 2}`);
  assert.ok(joined(log.pieces).equals(Buffer.concat(spoken)), "the hub has every sample");
  // A hub that takes nothing: nothing is let go, however long it gets.
  const stuck = streamHub({ hold: true });
  const all = new PcmUpload(stuck.hub, "rec-stuck", { retryMost: 4 * block });
  for (let n = 0; n < 100; n++) all.push(second(n));
  await tick();
  assert.equal(all.kept, 100 * PCM_RATE * 2, "only what the hub took may go");
  assert.equal(all.retained, true);
  all.cancel();
  // Refused, or its line dropped, with its start let go: said as failed, never half of it written down as if it were all.
  for (const fail of [["end"], ["chunk:60"]]) {
    const lost = streamHub({ fail });
    const up = new PcmUpload(lost.hub, "rec-lost", { retryMost: 4 * block });
    for (let n = 0; n < 100; n++) {
      up.push(second(n));
      await tick();
    }
    await assert.rejects(up.finish(), /no longer kept/, fail[0]);
    assert.equal(up.retained, false);
    assert.equal(lost.log.calls.filter((c) => c.startsWith("begin")).length, 1, `${fail[0]}: not begun again`);
    assert.equal(lost.log.wholes.length, 0);
  }
});

test("a line that drops early costs a long recording nothing: all of it is kept past half an hour, and written down", async () => {
  // 5 minutes in, the hub drops what it had taken; 31 minutes in all: past what is kept of one the hub still has.
  const minutes = 31;
  const spoken = Buffer.concat(Array.from({ length: minutes * 60 }, (_, n) => second(n)));
  assert.ok(spoken.length > RETRY_MOST);
  const drops = () => {
    const h = streamHub();
    const chunk = h.hub.chunk;
    h.dropped = false;
    h.hub.chunk = (id, seq, b64) => {
      if (id === "rec-drop" && h.dropped) return Promise.reject(new Error("the line dropped"));
      return chunk(id, seq, b64);
    };
    return h;
  };
  // Never back while they speak: from its start once they stop.
  const a = drops();
  const ended = [];
  const up = new PcmUpload(a.hub, "rec-drop", { after: never, ended: (by) => ended.push(by) });
  for (let n = 0; n < minutes * 60; n++) {
    if (n === 300) a.dropped = true;
    up.push(second(n));
    if (n % 8 === 0 || (n > 298 && n < 304)) await tick();
  }
  assert.equal(up.streaming, false);
  assert.equal(up.kept, spoken.length, "nothing is let go on the word of a hub that dropped it");
  assert.equal(up.retained, true);
  assert.equal((await up.finish()).text, `streamed ${spoken.length}`);
  assert.equal(up.went, "again");
  assert.ok(joined(a.log.pieces).equals(spoken), "every sample");
  assert.deepEqual(ended, [], "nothing was lost, and it was never said to be");

  // Back a minute later: streamed again from its start, so what is kept is bounded again.
  const b = drops();
  const w = waits();
  const back = new PcmUpload(b.hub, "rec-drop", { after: w.after });
  for (let n = 0; n < minutes * 60; n++) {
    if (n === 300) b.dropped = true;
    if (n === 360) w.next();
    back.push(second(n));
    if (n % 8 === 0 || (n > 298 && n < 304) || n >= 360) await tick();
  }
  assert.deepEqual(w.ms, [2_000]);
  assert.equal(back.streaming, true, "streamed again while they speak");
  assert.ok(back.kept < spoken.length && back.kept <= RETRY_MOST + 2 * PIECE_MOST, `bounded: ${back.kept}`);
  assert.equal((await back.finish()).text, `streamed ${spoken.length}`);
  assert.equal(back.went, "streamed");
  assert.deepEqual(b.log.calls.filter((c) => !c.startsWith("chunk")), ["begin:rec-drop", "abort", "begin:rec-drop-1", "end"]);
  assert.ok(joined(b.log.pieces).equals(spoken), "every sample, from its start");
});

test("a second blip, before the stream begun again has caught up, costs nothing: all of it is still here", async () => {
  // Dropped at 5 minutes, the line back at 40, and gone again three pieces later.
  const seconds = 40 * 60;
  const spoken = Buffer.concat(Array.from({ length: seconds }, (_, n) => second(n)));
  for (const stopped of [false, true]) {
    const h = streamHub();
    const chunk = h.hub.chunk;
    let dropped = false;
    h.hub.chunk = (id, seq, b64) => ((id === "rec-blip" && dropped) || (id === "rec-blip-1" && seq === 3) ? Promise.reject(new Error("the line dropped")) : chunk(id, seq, b64));
    const w = waits();
    const ended = [];
    const up = new PcmUpload(h.hub, "rec-blip", { after: w.after, ended: (by) => ended.push(by) });
    for (let n = 0; n < seconds; n++) {
      if (n === 300) dropped = true;
      up.push(second(n));
      if (n % 8 === 0 || (n > 298 && n < 304)) await tick();
    }
    const what = stopped ? "stopped, then the blip" : "the blip while they speak";
    assert.deepEqual([up.streaming, up.kept], [false, spoken.length], what);
    w.next();
    let heard;
    if (stopped) {
      // Begun again as they stop; and no line after it.
      while (!h.log.calls.includes("begin:rec-blip-1")) await Promise.resolve();
      h.hub.takesPieces = async () => null;
      await assert.rejects(up.finish(), (e) => plainError(e) === "Not connected to the hub. Try again.", what);
      assert.equal(h.log.pieces.length, 3, `${what}: three pieces went`);
      assert.deepEqual([up.retained, up.kept], [true, spoken.length], `${what}: kept for Retry`);
      h.hub.takesPieces = async () => true;
      heard = await up.retryWhole();
    } else {
      while (up.streaming || !h.log.calls.includes("begin:rec-blip-1")) await tick();
      assert.equal(h.log.pieces.length, 3, `${what}: three pieces went`);
      assert.deepEqual([up.retained, up.kept, ended], [true, spoken.length, []], `${what}: never said to be lost`);
      heard = await up.finish();
    }
    assert.equal(heard.text, `streamed ${spoken.length}`, what);
    assert.ok(joined(h.log.pieces).equals(spoken), `${what}: every sample`);
  }
});

test("a stream that keeps failing is tried again ever less often, and no more after the last; with no line, nothing is tried", async () => {
  const w = waits();
  const stuck = streamHub({ fail: ["begin"], always: true });
  const up = new PcmUpload(stuck.hub, "rec-stuck", { after: w.after });
  for (let i = 0; i < 20; i++) {
    up.push(second(i));
    await tick();
    w.next();
    await tick();
  }
  assert.deepEqual(w.ms, [2_000, 4_000, 8_000, 16_000, 30_000, 30_000, 30_000, 30_000]);
  assert.equal(stuck.log.calls.filter((c) => c.startsWith("begin")).length, 9);
  assert.equal(up.kept, 20 * PCM_RATE * 2, "all of it kept meanwhile");
  up.cancel();
  // No line: asked for, and not one of its tries.
  const off = waits();
  const none = streamHub({ fail: ["chunk:0"], pieces: null });
  const out = new PcmUpload(none.hub, "rec-off", { after: off.after });
  out.push(second(0));
  await tick();
  for (let i = 0; i < 12; i++) {
    off.next();
    await tick();
  }
  assert.ok(off.ms.length === 13 && off.ms.every((ms) => ms === 2_000), `${off.ms}`);
  assert.equal(none.log.calls.filter((c) => c.startsWith("begin")).length, 1);
  // Stopped with no line: said so, kept, and Retry sends it once there is one.
  await assert.rejects(out.finish(), (e) => plainError(e) === "Not connected to the hub. Try again.");
  assert.equal(off.due.length, 0, "no try is left waiting");
  assert.deepEqual([out.retained, none.log.wholes.length], [true, 0], "never in one message to a hub that has said nothing");
  none.hub.takesPieces = async () => true;
  assert.equal((await out.retryWhole()).text, `streamed ${PCM_RATE * 2}`);
});

test("a stream that fails once its start was let go says so at once, and hears no more; one as long as it may be ends, whole", async () => {
  const lost = streamHub({ fail: ["chunk:60"] });
  const ended = [];
  const w = waits();
  const up = new PcmUpload(lost.hub, "rec-gone", { retryMost: 4 * PIECE_MOST, after: w.after, ended: (by) => ended.push([by, up.kept]) });
  let at = 0;
  for (let n = 0; n < 100; n++) {
    up.push(second(n));
    await tick();
    if (ended.length && !at) at = n;
  }
  assert.equal(ended.length, 1, "said once");
  assert.equal(ended[0][0], "lost");
  assert.ok(at < 70, `as it failed, not at the end: ${at}`);
  assert.equal(up.kept, ended[0][1], "nothing more is taken");
  assert.equal(w.ms.length, 0, "never streamed again in part");
  await assert.rejects(up.finish(), (e) => plainError(e) === "Connection lost during a long recording");

  const full = streamHub();
  const most = 10 * PCM_RATE * 2;
  const said = [];
  const long = new PcmUpload(full.hub, "rec-full", { most, ended: (by) => said.push(by) });
  for (let n = 0; n < 12; n++) {
    long.push(second(n));
    await tick();
  }
  assert.deepEqual(said, ["full"]);
  assert.equal((await long.finish()).text, `streamed ${most}`, "what fits is written down");
});

test("recordings sent in pieces take turns, so a few at once never meet what the hub holds of one screen", async () => {
  const log = { open: 0, unwritten: 0, mostOpen: 0, mostUnwritten: 0, texts: [] };
  const ends = [];
  const hub = {
    begin: async () => {
      if (log.open >= 1) throw new Error("at most 2 recordings stream at once from one screen");
      log.open++;
      log.unwritten++;
      log.mostOpen = Math.max(log.mostOpen, log.open);
      log.mostUnwritten = Math.max(log.mostUnwritten, log.unwritten);
    },
    chunk: () => tick(),
    end: (id) => {
      log.open--;
      return new Promise((r) => ends.push(() => (log.unwritten--, r({ ok: true, text: id }))));
    },
    abort: () => assert.fail("nothing is called off"),
  };
  const bytes = new Uint8Array(3 * PIECE_MOST);
  const sends = ["a", "b", "c", "d"].map((id) => sendInPieces(hub, id, bytes.length, (from, to) => bytes.subarray(from, to)).then((h) => log.texts.push(h.text)));
  for (let i = 0; i < 400 && log.texts.length < 4; i++) {
    await tick();
    if (i % 20 === 19) ends.shift()?.();
  }
  await Promise.all(sends);
  assert.deepEqual([log.mostOpen, log.mostUnwritten, log.texts], [1, 2, ["a", "b", "c", "d"]]);
});

test("a hub with no room just now is asked again for a while; called off, a recording goes no further and is never read", async () => {
  const calls = [];
  let refusals = 3;
  const hub = {
    begin: async () => {
      calls.push("begin");
      if (refusals-- > 0) throw new Error("the hub is taking as many streamed recordings as it can: try again in a moment");
    },
    chunk: async () => void calls.push("chunk"),
    end: async () => (calls.push("end"), { ok: true, text: "in the end" }),
    abort: () => void calls.push("abort"),
  };
  const read = () => new Uint8Array(8);
  const waited = [];
  assert.equal((await sendInPieces(hub, "a", 8, read, { pause: async (ms) => void waited.push(ms) })).text, "in the end");
  assert.deepEqual([calls, waited], [["begin", "begin", "begin", "begin", "chunk", "end"], [2_000, 2_000, 2_000]]);
  // Not for ever; and never for another refusal.
  refusals = Infinity;
  await assert.rejects(sendInPieces(hub, "a", 8, read, { pause: async () => {} }), (e) => plainError(e) === "The hub is busy. Try again.");
  const other = { ...hub, begin: async () => Promise.reject(new Error("`x` is not audio the hub takes")) };
  await assert.rejects(sendInPieces(other, "a", 8, read, { pause: async () => assert.fail("not asked again") }), /not audio/);

  // Called off while the hub answers its begin: the samples are gone by then, and nothing reads them.
  calls.length = 0;
  let answer;
  const slow = { ...hub, begin: () => (calls.push("begin"), new Promise((r) => (answer = r))) };
  let off = false;
  const going = sendInPieces(slow, "a", 8, () => assert.fail("read once called off"), { stopped: () => off });
  await tick();
  off = true;
  answer();
  assert.deepEqual(await going, { ok: true, text: "" });
  assert.deepEqual(calls, ["begin", "abort"]);

  // Called off while a piece is on its way: no more is read then either.
  calls.length = 0;
  let taken;
  let reads = 0;
  off = false;
  const midway = sendInPieces({ ...hub, begin: async () => void calls.push("begin"), chunk: () => (calls.push("chunk"), new Promise((r) => (taken = r))) }, "a", 3 * PIECE_MOST, () => (assert.equal(off, false, "read once called off"), reads++, new Uint8Array(8)), { stopped: () => off });
  await tick();
  off = true;
  taken();
  assert.deepEqual(await midway, { ok: true, text: "" });
  assert.deepEqual([calls, reads], [["begin", "chunk", "abort"], 1]);

  // Called off while it is written down: the hub is told, and nobody waits for it.
  calls.length = 0;
  refusals = 0;
  const ctl = new AbortController();
  const written = sendInPieces({ ...hub, end: () => (calls.push("end"), new Promise(() => {})) }, "a", 8, read, { signal: ctl.signal });
  await tick();
  ctl.abort();
  assert.deepEqual(await written, { ok: true, text: "" });
  assert.deepEqual(calls, ["begin", "chunk", "end", "abort"]);
  // So is a streamed one, sent again and cancelled then.
  const again = streamHub({ fail: ["chunk:0"] });
  again.hub.end = () => (again.log.calls.push("end"), new Promise(() => {}));
  const up = new PcmUpload(again.hub, "rec-off", { after: never });
  up.push(tonePcm(1));
  await tick();
  void up.finish();
  for (let i = 0; i < 20 && !again.log.calls.includes("end"); i++) await tick();
  up.cancel();
  assert.deepEqual(again.log.calls.filter((c) => !c.startsWith("chunk")), ["begin:rec-off", "abort", "begin:rec-off-1", "end", "abort"]);
});

test("a streamed recording cancelled is called off on the hub and sends nothing; one with nothing heard is nothing", async () => {
  const { hub, log } = streamHub({ hold: true });
  const upload = new PcmUpload(hub, "rec-4");
  await speak(upload, tonePcm(1.5));
  upload.cancel();
  upload.cancel();
  assert.equal(log.aborts, 1);
  assert.equal(upload.kept, 0, "nothing kept");
  log.held.forEach((go) => go());
  await tick();
  assert.equal((await upload.finish()).text, "");
  assert.ok(!log.calls.includes("end") && !log.calls.includes("whole"));
  const quiet = streamHub();
  const none = new PcmUpload(quiet.hub, "rec-5");
  assert.deepEqual(await none.finish(), { ok: true, text: "" });
  assert.equal(none.went, "nothing");
  assert.deepEqual(quiet.log.calls, ["begin:rec-5", "abort"], "begun, then forgotten");
  // Past the most the hub takes of one recording (an older hub: ten minutes), what is heard is not taken.
  const long = new PcmUpload(streamHub().hub, "rec-6", { most: 10 });
  long.push(new Uint8Array(8));
  long.push(new Uint8Array(8));
  assert.equal(long.kept, 10);
});

test("only a WAV to a hub that says it takes it, in a browser with a worklet, is streamed; an older hub says nothing, so no", () => {
  assert.equal(hubTakesStreams({ streaming_pcm: true, ffmpeg: false }), true);
  assert.equal(hubTakesStreams({ status: { streaming_pcm: true } }), true);
  assert.equal(hubTakesStreams({ configured: true, ffmpeg: true }), false, "an older hub's status");
  assert.equal(hubTakesStreams({ streaming_pcm: false }), false);
  assert.equal(hubTakesStreams(null), false);
  assert.equal(mayStream({ wav: true, worklet: true, hub: true }), true);
  assert.equal(mayStream({ wav: true, worklet: true, hub: false }), false, "an older hub: the recorder");
  assert.equal(mayStream({ wav: true, worklet: false, hub: true }), false, "no audio worklet: the recorder");
  // A cloud transcriptions endpoint takes the recording as recorded: never streamed.
  const cloud = { transcription: { mode: "api", wire_format: "audio_transcriptions" } };
  assert.equal(mayStream({ wav: wantsWav(cloud), worklet: true, hub: true }), false);
  assert.equal(mayStream({ wav: wantsWav({ transcription: { mode: "local", local_model: "m" } }), worklet: true, hub: true }), true);
  assert.equal(mayStream({ wav: wantsWav({ transcription: { mode: "api", wire_format: "chat_input_audio" } }), worklet: true, hub: true }), true);
  // An id the hub takes, different every time.
  assert.match(streamId(), /^[A-Za-z0-9_-]{1,64}$/);
  assert.notEqual(streamId(), streamId());
  assert.equal(streamId(() => "a b/c.d"), "abcd");
});

test("a recording called off before the hub answers its begin is called off only once it has, so the abort never overtakes it", async () => {
  let answer;
  const calls = [];
  const hub = {
    begin: () => (calls.push("begin"), new Promise((r) => (answer = r))),
    chunk: async () => void calls.push("chunk"),
    end: async () => (calls.push("end"), { ok: true }),
    abort: () => calls.push("abort"),
    whole: async () => (calls.push("whole"), { ok: true }),
  };
  const upload = new PcmUpload(hub, "rec-7");
  upload.push(tonePcm(1));
  upload.cancel();
  await tick();
  assert.deepEqual(calls, ["begin"], "no abort while the begin is unanswered");
  calls.push("begin answered");
  answer();
  await tick();
  assert.deepEqual(calls, ["begin", "begin answered", "abort"], "the abort strictly after the begin, and no piece");
  // A begin the hub refused holds nothing there: nothing to call off.
  let refuse;
  const refused = [];
  const u2 = new PcmUpload({ ...hub, begin: () => (refused.push("begin"), new Promise((_, no) => (refuse = no))), abort: () => refused.push("abort") }, "rec-8");
  u2.cancel();
  refuse(new Error("refused"));
  await tick();
  assert.deepEqual(refused, ["begin"]);
  // Once begun, the abort goes at once.
  const { hub: h3, log: l3 } = streamHub();
  const u3 = new PcmUpload(h3, "rec-9");
  await tick();
  u3.cancel();
  assert.deepEqual(l3.calls, ["begin:rec-9", "abort"]);
});

/** An audio context, worklet node and port for `startCapture`, each step logged; `onPost` answers what the page posts. */
function fakeAudio({ addModule = async () => {}, state = "running", resumes = true, sourceThrows = false } = {}) {
  const log = [];
  const port = {
    onmessage: null,
    onPost: null,
    postMessage(m) {
      log.push(`post:${m}`);
      port.onPost?.(m);
    },
  };
  const node = { port, connect: () => log.push("node.connect"), disconnect: () => log.push("node.disconnect") };
  const audio = {
    state,
    closed: false,
    destination: {},
    audioWorklet: { addModule: (url) => (log.push(`addModule:${url}`), addModule(url)) },
    createMediaStreamSource: () => {
      if (sourceThrows) throw new Error("not a MediaStream");
      return { connect: () => log.push("source.connect"), disconnect: () => log.push("source.disconnect") };
    },
    resume: async () => void (resumes && (audio.state = "running")),
    close: async () => void (log.push("close"), (audio.closed = true)),
  };
  return { audio, node, port, log };
}
const micStream = () => ({ getTracks: () => [] });
const captureDeps = (f, hub, extra = {}) => ({ context: () => f.audio, node: () => f.node, worklet: "/assets/pcm-worklet-x.js", hub: () => hub, id: () => "rec-c", waits: { addModule: 40, resume: 40, flush: 40 }, ...extra });

test("a worklet that does not load in time, a context that will not start, or anything that throws leaves nothing running and begins nothing", async () => {
  assert.equal(ADD_MODULE_WAIT_MS, 1_500);
  const cases = {
    "a stalled module fetch": fakeAudio({ addModule: () => new Promise(() => {}) }),
    "a module refused (CSP, MIME)": fakeAudio({ addModule: async () => { throw new Error("blocked"); } }),
    "a stream that is not a MediaStream": fakeAudio({ sourceThrows: true }),
    "a context that will not start": fakeAudio({ state: "suspended", resumes: false }),
  };
  for (const [why, f] of Object.entries(cases)) {
    let hubs = 0;
    const started = Date.now();
    const cap = await startCapture(micStream(), captureDeps(f, null, { hub: () => (hubs++, streamHub().hub) }));
    assert.equal(cap, null, why);
    assert.ok(Date.now() - started < 1_000, `${why}: given up on at once (${Date.now() - started} ms)`);
    assert.ok(f.audio.closed, `${why}: the context closed`);
    assert.equal(hubs, 0, `${why}: nothing begun on the hub`);
  }
  // The hub not reachable (no line yet): the graph let go and the context closed, nothing left running.
  const f = fakeAudio();
  const cap = await startCapture(micStream(), captureDeps(f, null, { hub: () => { throw new Error("not started"); } }));
  assert.equal(cap, null);
  assert.ok(f.audio.closed && f.log.includes("source.disconnect") && f.log.includes("node.disconnect"), f.log.join(" "));
  // A stalled fetch at the real wait: the recorder records instead within the bound.
  const stalled = fakeAudio({ addModule: () => new Promise(() => {}) });
  const t0 = Date.now();
  assert.equal(await startCapture(micStream(), captureDeps(stalled, null, { waits: {} })), null);
  const took = Date.now() - t0;
  assert.ok(took >= 1_400 && took < 3_000, `the real bound: ${took} ms`);
});

test("a capture hands over what the worklet still holds before the microphone is let go, then the hub writes it down", async () => {
  const f = fakeAudio();
  const { hub, log } = streamHub();
  const cap = await startCapture(micStream(), captureDeps(f, hub));
  assert.ok(cap);
  assert.deepEqual(f.log, ["addModule:/assets/pcm-worklet-x.js", "source.connect", "node.connect"]);
  await tick();
  assert.deepEqual(log.calls, ["begin:rec-c"]);
  // A second of speech from the worklet; on "flush" it hands over the rest, then says so.
  f.port.onmessage({ data: new Int16Array(PCM_RATE).fill(5) });
  f.port.onPost = (m) =>
    m === "flush" &&
    setTimeout(() => {
      f.port.onmessage?.({ data: new Int16Array(800).fill(7) });
      f.log.push("worklet:flushed");
      f.port.onmessage?.({ data: "flushed" });
    }, 5);
  const heard = await cap.finish(() => f.log.push("release"));
  const at = (e) => f.log.indexOf(e);
  assert.ok(at("post:flush") < at("worklet:flushed") && at("worklet:flushed") < at("release") && at("release") < at("close"), f.log.join(" "));
  assert.equal(heard.text, `streamed ${(PCM_RATE + 800) * 2}`, "the last tenth of a second too");
  assert.equal(log.calls.at(-1), "end");
  // A worklet that never answers the flush: the microphone is let go after the wait all the same.
  const quiet = fakeAudio();
  const q = streamHub();
  const qc = await startCapture(micStream(), captureDeps(quiet, q.hub));
  quiet.port.onmessage({ data: new Int16Array(PCM_RATE).fill(5) });
  let released = 0;
  assert.equal((await qc.finish(() => released++)).text, `streamed ${PCM_RATE * 2}`);
  assert.equal(released, 1);
  assert.ok(quiet.audio.closed);
  // The worklet registers the name the page asks for.
  assert.ok(readFileSync(new URL("../src/dictation/pcm-worklet.ts", import.meta.url), "utf8").includes(`"${WORKLET}"`));
});

test("a capture cancelled lets everything go at once, and calls the recording off once its begin is answered", async () => {
  let answer;
  const calls = [];
  const hub = { begin: () => (calls.push("begin"), new Promise((r) => (answer = r))), chunk: async () => void calls.push("chunk"), end: async () => ({ ok: true }), abort: () => calls.push("abort"), whole: async () => ({ ok: true }) };
  const f = fakeAudio();
  const cap = await startCapture(micStream(), captureDeps(f, hub));
  f.port.onmessage({ data: new Int16Array(PCM_RATE).fill(5) });
  cap.cancel();
  assert.ok(f.audio.closed && f.log.includes("source.disconnect"), "stopped at once");
  assert.equal(f.port.onmessage, null, "the worklet heard no more");
  await tick();
  assert.deepEqual(calls, ["begin"]);
  answer();
  await tick();
  assert.deepEqual(calls, ["begin", "abort"]);
});

test("stopping a streamed recording lets the microphone go only once the capture has what it still holds", async () => {
  let release;
  let done;
  const c = { finished: 0, cancelled: 0, finish: (r) => ((c.finished++, (release = r)), new Promise((ok) => (done = ok))), cancel: () => void c.cancelled++ };
  const { log, session } = rig({ capture: async () => c });
  const words = [];
  void session.toggle("mic-a", true, (w) => words.push(w), () => {});
  log.streams[0].wait.done();
  await tick();
  session.stop();
  await tick();
  assert.equal(log.view.phase, "working");
  assert.equal(log.streams[0].live, true, "the microphone still open while the worklet hands over the rest");
  release();
  assert.equal(log.streams[0].live, false, "let go once it has");
  done({ ok: true, text: "every word" });
  await tick();
  assert.deepEqual(words, ["every word"]);
});

/** A capture for the session: what it was asked, and what it gives when it finishes. */
function fakeCapture(heard = { ok: true, text: "streamed words" }) {
  const c = { finished: 0, cancelled: 0, finish: async (release) => (c.finished++, release?.(), heard), cancel: () => void c.cancelled++ };
  return c;
}

test("the session streams where a capture starts, warms first, and gives the words once the member stops", async () => {
  const captures = [];
  const warms = [];
  const { log, session } = rig({
    warm: (ctx) => warms.push(ctx),
    capture: async (_stream, ctx) => {
      const c = fakeCapture();
      c.ctx = ctx;
      captures.push(c);
      return c;
    },
  });
  const words = [];
  void session.toggle("mic-a", true, (w) => words.push(w), () => {}, { thread: "thr_1" });
  log.streams[0].wait.done();
  await tick();
  assert.equal(log.view.phase, "recording");
  assert.deepEqual(warms, [{ thread: "thr_1" }], "the mic-down warm still goes");
  assert.deepEqual(captures[0].ctx, { thread: "thr_1" });
  assert.equal(log.recorders.length, 0, "no recorder");
  // The same mic again stops it.
  void session.toggle("mic-a", true, () => {}, () => {});
  await tick();
  await tick();
  assert.equal(log.streams[0].live, false, "the microphone is let go once it stops");
  assert.deepEqual(words, ["streamed words"]);
  assert.equal(captures[0].finished, 1);
  assert.equal(log.view.phase, "idle");
  assert.equal(log.sends.length, 0, "nothing sent whole by the session");
});

test("a recording that ends by itself says why: lost, the mic is let go at once; as long as it may be, its words are given", async () => {
  // Through the capture itself: the stream fails once its start was let go.
  const f = fakeAudio();
  let cap;
  const { hub } = streamHub();
  const { log, session } = rig({ capture: async (stream) => (cap = await startCapture(stream, captureDeps(f, hub, { most: 20 * 60 * PCM_RATE * 2 }))) });
  const words = [];
  const start = async (r, mic) => {
    void r.session.toggle(mic, true, (w) => words.push(w), () => {});
    r.log.streams.at(-1).wait.done();
    for (let i = 0; i < 5; i++) await tick();
    assert.equal(r.log.view.phase, "recording");
  };
  await start({ log, session }, "mic-a");
  // Twenty minutes, the most this hub takes: stopped there, written down, and said.
  f.port.onPost = () => f.port.onmessage?.({ data: "flushed" });
  for (let n = 0; n < 1_200; n++) {
    f.port.onmessage?.({ data: new Int16Array(PCM_RATE).fill(n % 100) });
    if (n % 50 === 0) await tick();
  }
  assert.equal(log.view.phase, "working", "stopped though nobody stopped it");
  assert.deepEqual(log.view.said, { owner: "mic-a", why: "Stopped at the 20-minute limit" });
  for (let i = 0; i < 200 && log.view.phase !== "idle"; i++) await tick();
  assert.deepEqual(words, [`streamed ${1_200 * PCM_RATE * 2}`], "all that fits");
  assert.deepEqual(log.view.said, { owner: "mic-a", why: "Stopped at the 20-minute limit" }, "still said beside its words");
  assert.equal(log.streams[0].live, false);
  assert.ok(cap);
  assert.deepEqual([stoppedAt(600), stoppedAt(14_400)], ["Stopped at the 10-minute limit", "Stopped at the 4-hour limit"]);

  // Lost: never a mic left open for what cannot be written down.
  let tell;
  const c = { ...fakeCapture(), watch: (fn) => (tell = fn) };
  c.cancel = () => void c.cancelled++;
  const r2 = rig({ capture: async () => c });
  await start(r2, "mic-b");
  words.length = 0;
  tell({ why: "lost" });
  assert.deepEqual([r2.log.view.phase, r2.log.streams[0].live, c.cancelled], ["idle", false, 1]);
  assert.deepEqual(r2.log.view.said, { owner: "mic-b", why: "Connection lost during a long recording" });
  tell({ why: "full", seconds: 600 });
  assert.equal(r2.log.view.phase, "idle", "over already");
  // Told so before anyone listened: said all the same.
  const early = rig({ capture: async () => ({ ...fakeCapture(), watch: (fn) => fn({ why: "lost" }) }) });
  void early.session.toggle("mic-c", true, () => {}, () => {});
  early.log.streams[0].wait.done();
  await tick();
  assert.deepEqual([early.log.view.phase, early.log.view.said?.why], ["idle", "Connection lost during a long recording"]);
  assert.deepEqual(words, []);
});

test("a recording with nothing of it left to send is never said to be worth trying again", async () => {
  for (const [canRetry, busy, unknown] of [[true, "The provider is busy. Try again.", "Not written down. Try again."], [false, "The provider is busy", "Not written down"]]) {
    for (const [error, why] of [["the transcription model answered 429 Too Many Requests: slow down", busy], ["something else", unknown]]) {
      for (const finish of [async () => ({ ok: false, error }), async () => Promise.reject(new Error(error))]) {
        const { log, session } = rig({ capture: async () => ({ ...fakeCapture(), finish, retry: finish, canRetry: () => canRetry }) });
        const start = async () => {
          void session.toggle("mic-a", true, () => {}, () => {});
          log.streams.at(-1).wait.done();
          await tick();
        };
        await start();
        session.stop();
        await tick();
        assert.deepEqual(log.view.said, { owner: "mic-a", why });
        await start();
        const handle = session.stopAndDetach("mic-a");
        await tick();
        assert.deepEqual([handle.error(), handle.canRetry()], [why, canRetry]);
      }
    }
  }
});

test("the recorder too stops at the longest the hub writes down, and says so", async () => {
  let now = 0;
  const { log, session } = rig({ now: () => now });
  const words = [];
  void session.toggle("mic-a", true, (w) => words.push(w), () => {});
  log.streams[0].wait.done();
  await tick();
  const r = log.recorders[0];
  now = RECORD_MOST_MS - 1;
  r.ondataavailable({ data: { size: 5 } });
  assert.equal(log.view.phase, "recording");
  now = RECORD_MOST_MS;
  r.ondataavailable({ data: { size: 5 } });
  assert.deepEqual([r.state, log.view.phase, log.streams[0].live], ["inactive", "working", false]);
  await tick();
  log.sends[0].done({ ok: true, text: "four hours of words" });
  await tick();
  assert.deepEqual(words, ["four hours of words"]);
  assert.deepEqual(log.view.said, { owner: "mic-a", why: "Stopped at the 4-hour limit" });
});

test("where no capture starts (an older hub, no worklet, a cloud endpoint, or one that throws) the recorder records as before", async () => {
  for (const capture of [async () => null, async () => { throw new Error("no worklet"); }]) {
    const { log, session } = rig({ capture });
    const words = [];
    void session.toggle("mic-a", true, (w) => words.push(w), () => {});
    log.streams[0].wait.done();
    await tick();
    assert.equal(log.view.phase, "recording");
    assert.equal(log.recorders.length, 1, "the recorder records");
    session.stop();
    await tick();
    log.sends[0].done({ ok: true, text: "recorded words" });
    await tick();
    assert.deepEqual(words, ["recorded words"]);
  }
});

test("a streamed recording cancelled lets the mic go and calls it off; nothing heard is said so", async () => {
  const c = fakeCapture();
  const { log, session } = rig({ capture: async () => c });
  const words = [];
  void session.toggle("mic-a", true, (w) => words.push(w), () => {});
  log.streams[0].wait.done();
  await tick();
  session.cancel();
  assert.equal(c.cancelled, 1, "called off");
  assert.equal(log.streams[0].live, false, "the microphone is let go");
  assert.equal(log.view.phase, "idle");
  session.stop();
  await tick();
  assert.equal(c.finished, 0);
  // Cancelled while the capture starts: it is called off once it has.
  let started;
  const late = fakeCapture();
  const slow = rig({ capture: () => new Promise((r) => (started = () => r(late))) });
  void slow.session.toggle("mic-b", true, () => {}, () => {});
  slow.log.streams[0].wait.done();
  await tick();
  assert.equal(slow.log.view.phase, "starting");
  slow.session.cancel();
  started();
  await tick();
  assert.equal(late.cancelled, 1);
  assert.equal(slow.log.view.phase, "idle");
  // Nothing heard: said so.
  const quiet = rig({ capture: async () => fakeCapture({ ok: true, text: "" }) });
  void quiet.session.toggle("mic-c", true, () => {}, () => {});
  quiet.log.streams[0].wait.done();
  await tick();
  quiet.session.stop();
  await tick();
  await tick();
  assert.deepEqual(quiet.log.view.said, { owner: "mic-c", why: "Nothing heard" });
  assert.deepEqual(words, []);
});

test("citations: quoted above the words, read back for the thread", () => {
  const cites = [
    { id: "a", excerpt: "the   hub keeps\nkeys", comment: "is that so?" },
    { id: "b", excerpt: "second", comment: "" },
  ];
  const text = withCitations(cites, "Please check.");
  assert.equal(text, '> "the hub keeps keys"\nComment: is that so?\n\n> "second"\n\nPlease check.');
  assert.equal(withCitations(cites.slice(0, 1), ""), '> "the hub keeps keys"\nComment: is that so?');
  assert.equal(withCitations([], "just words"), "just words");
  const back = readCitations(text);
  assert.deepEqual(back.cites, [
    { kind: "cite", excerpt: "the hub keeps keys", comment: "is that so?" },
    { kind: "cite", excerpt: "second", comment: "" },
  ]);
  assert.equal(back.rest, "Please check.");
  assert.deepEqual(readCitations("no quote here"), { cites: [], rest: "no quote here" });
  // Only leading blocks, as they are written: a quote the words run on
  // from, or one typed later in the words, is the member's own.
  for (const own of ['> "a quote of mine"\nand what I think', 'My words.\n\n> "a quote later"']) {
    assert.deepEqual(readCitations(own), { cites: [], rest: own });
  }
  assert.equal(citationBlock({ id: "x", excerpt: "e", comment: "one\ntwo" }), '> "e"\nComment: one two');
  assert.equal(excerptOf("y".repeat(3000)).length, 2000);
});

// ---------------------------------------------------------------- the app

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MODEL = Buffer.from("a stand-in for a whisper model\n".repeat(64));
const heard = [];

/** The model's file, and a provider that writes down anything it is sent. */
const standin = createServer((req, res) => {
  let body = [];
  req.on("data", (d) => body.push(d));
  req.on("end", () => {
    body = Buffer.concat(body);
    if (req.url === "/m/ggml-base.en-q5_1.bin") {
      res.writeHead(200, { "content-length": MODEL.length });
      return res.end(MODEL);
    }
    if (req.url === "/v1/audio/transcriptions") {
      const part = /filename="[^"]*"\r\nContent-Type: ([^\r\n]+)/.exec(body.toString("latin1"));
      heard.push({ type: req.headers["content-type"], part: part?.[1] ?? "", bytes: body.length, auth: req.headers.authorization ?? "" });
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ text: "spoken through the cloud" }));
    }
    res.writeHead(404);
    res.end();
  });
});
await new Promise((r) => standin.listen(0, "127.0.0.1", r));
const at = `http://127.0.0.1:${standin.address().port}`;
const scratch = mkdtempSync(join(tmpdir(), "pill-dictation-"));
const catalog = join(scratch, "catalog.json");
writeFileSync(
  catalog,
  JSON.stringify([
    {
      id: "whisper-base-en-q5_1",
      label: "Whisper Base",
      language: "English",
      note: "Lightest",
      runtime: "whisper_ggml",
      recommended: false,
      files: [{ name: "ggml-base.en-q5_1.bin", url: `${at}/m/ggml-base.en-q5_1.bin`, sha256: createHash("sha256").update(MODEL).digest("hex"), bytes: MODEL.length }],
    },
  ]),
);
process.env.PILL_HUB_DICTATION_CATALOG = catalog;
// The stand-in runner keeps what it is handed: the upload as it came, and
// the WAV the hub made of it. Each step must work or the runner fails, so a
// missing $PILL_STT_WAV is a failed dictation, never a pass on an earlier
// run's files (each run also starts with none).
const handed = { audio: join(scratch, "handed-audio"), wav: join(scratch, "handed.wav") };
const forgetHanded = () => Object.values(handed).forEach((f) => rmSync(f, { force: true }));
process.env.PILL_LOCAL_STT_CMD = `cp "$PILL_STT_AUDIO" '${handed.audio}' && cp "$PILL_STT_WAV" '${handed.wav}' && printf "%s" "spoken on the hub"`;
test.after(() => standin.close());

/**
 * A microphone and recorder for a headless page, which has neither: what it
 * "records" is half a second of a 440 Hz tone at 48 kHz in stereo, as a mic
 * gives it, typed as Chrome types its WebM. Chrome's decoder reads it by its
 * bytes, so the page's own decode, the 16 kHz WAV it sends and the hub's
 * reading of that WAV all run here.
 */
const FAKE_MIC = `(() => {
  navigator.mediaDevices.getUserMedia = async () => ({ getTracks: () => [{ stop() {} }] });
  class FakeRecorder {
    static isTypeSupported(t) { return t === 'audio/webm;codecs=opus' || t === 'audio/webm'; }
    constructor(stream, opts) { this.stream = stream; this.mimeType = (opts && opts.mimeType) || 'audio/webm'; this.state = 'inactive'; }
    start() { this.state = 'recording'; }
    stop() {
      if (this.state === 'inactive') return;
      this.state = 'inactive';
      const rate = 48000, ch = 2, n = rate / 2;
      const v = new DataView(new ArrayBuffer(44 + n * ch * 2));
      const tag = (at, s) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
      tag(0, 'RIFF'); v.setUint32(4, 36 + n * ch * 2, true); tag(8, 'WAVE'); tag(12, 'fmt ');
      v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, ch, true); v.setUint32(24, rate, true);
      v.setUint32(28, rate * ch * 2, true); v.setUint16(32, ch * 2, true); v.setUint16(34, 16, true);
      tag(36, 'data'); v.setUint32(40, n * ch * 2, true);
      for (let i = 0; i < n; i++) for (let c = 0; c < ch; c++) v.setInt16(44 + (i * ch + c) * 2, Math.round(16000 * Math.sin((2 * Math.PI * 440 * i) / rate)), true);
      const bytes = new Uint8Array(v.buffer);
      setTimeout(() => {
        this.ondataavailable && this.ondataavailable({ data: new Blob([bytes], { type: this.mimeType }) });
        this.onstop && this.onstop();
      }, 10);
    }
  }
  window.MediaRecorder = FakeRecorder;
})();`;

const btn = (scope, text) => `[...${scope}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${JSON.stringify(text)})`;
// Settings is a place (UNIFIED_SPEC 7.12): Voice's pages at `#/settings/voice` (Cleanup, Read aloud),
// `/transcription` (the hub's models, Cloud) and `/vocabulary`, each a `.us-page` with its name in `#us-t`.
const dlg = `document.querySelector('.us-page')`;
const part = `document.querySelector('.us-page .u-set-voice')`;
const pageTitle = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const voiceAt = (...path) => `__pill.go({ project: null, screen: { kind: "settings-page", area: "voice"${path.length ? `, path: ${JSON.stringify(path)}` : ""} } })`;
const modelLi = (scope, label) => `[...${scope}.querySelectorAll('ul[aria-label=Models] > li')].find((l) => l.querySelector('.u-row-n')?.textContent === ${JSON.stringify(label)})`;
/** Nothing on a page of Voice is a raw name, a mid-dot or wider than the screen. */
async function plainPage(app, where) {
  const shown = await app.run(`${dlg}.textContent`);
  assert.ok(!shown.includes("·"), `a mid-dot on ${where}`);
  assert.ok(!/dictation\.|set_transcription|key_ref|wire_format|whisper-base-en|chat_input_audio/.test(shown), `a raw name on ${where}: ${shown.slice(0, 400)}`);
  assert.ok(await app.run(`document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1`), `${where} scrolls sideways`);
  // A ledger (7.12): no boxed card of the retired window, no legacy list, every section the ledger's own.
  const legacy = await app.run(`${part} ? [...${part}.querySelectorAll('.sec.sys, .dk, .jl, .stf, .dkt, .dka, .dkq')].map((e) => e.className) : []`);
  assert.deepEqual(legacy, [], `a boxed card or a legacy list on ${where}`);
  assert.ok(await app.run(`[...${part}.querySelectorAll('section')].every((s) => s.classList.contains('u-set-sec') && s.parentElement === ${part})`), `a section of ${where} off the ledger`);
  await fingerTargets(app, where);
}
/**
 * On a phone, every control on a page of Voice a finger presses is at least 44px tall. A switch takes its 44 from its
 * `::before`, so it is not measured; a choice of a segmented control is pressed over its track, so the track is; a
 * box of a pixel or less (a segmented control's input for a screen reader) is no finger's target.
 */
async function fingerTargets(app, where) {
  if ((await app.run(`innerWidth`)) > 430) return;
  const small = await app.run(`[...${part}.querySelectorAll('button, select, input:not([type=hidden]), textarea')]
    .filter((e) => e.getClientRects().length && !e.matches('[role=switch]'))
    .filter((e) => { const r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1; })
    .map((e) => ({ e, box: (e.matches('[data-slot=segmented-control-item]') ? e.closest('.u-seg') ?? e : e).getBoundingClientRect() }))
    .filter(({ box }) => box.height < 43.5)
    .map(({ e, box }) => \`\${e.tagName.toLowerCase()} "\${(e.getAttribute('aria-label') || e.textContent.trim() || e.getAttribute('placeholder') || e.className).slice(0, 40)}" \${Math.round(box.height)}px\`)`);
  assert.deepEqual(small, [], `a target under 44px on ${where} at the phone's width`);
}
/**
 * At the phone's width, Cleanup's model chip shows its whole name and ends inside Voice's column; a name far longer
 * than the row's end has room for is cut with an ellipsis and still ends inside it. Last on the page: the long name is
 * written into the chip by hand, and the page is drawn again when it is next opened.
 */
async function chipFits(app, cleanup) {
  const chip = `${cleanup}.querySelector('.u-mp-chip')`;
  const read = `(() => {
    const c = ${chip}, n = c.querySelector('.u-mp-chip-n'), col = ${part};
    const r = (e) => { const b = e.getBoundingClientRect(); return [Math.round(b.left * 10) / 10, Math.round(b.right * 10) / 10]; };
    return { clipped: n.scrollWidth > n.clientWidth, inside: c.getBoundingClientRect().right <= col.getBoundingClientRect().right + 0.5, name: n.textContent,
      rects: { col: r(col), end: r(c.closest('.u-row-e')), holder: r(c.parentElement), chip: r(c), name: r(n) }, widths: { scroll: n.scrollWidth, client: n.clientWidth } };
  })()`;
  const now = await app.run(read);
  assert.ok(!now.clipped && now.inside, `the model chip at the phone's width: ${JSON.stringify(now)}`);
  await app.run(`(() => { ${chip}.querySelector('.u-mp-chip-n').textContent = ${JSON.stringify("Long model name ".repeat(4).slice(0, 60))}; return true; })()`);
  const long = await app.run(read);
  assert.ok(long.clipped && long.inside, `a 60-character model name at the phone's width: ${JSON.stringify(long)}`);
}
const mic = `document.querySelector('.cmp .vb button[aria-pressed]')`;
const msg = `document.querySelector('#msg')`;
const typeInto = (sel, value) => `(() => { const el = ${sel}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set; set.call(el, ${JSON.stringify(value)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
const inputBy = (scope, placeholder) => `${scope}.querySelector('input[placeholder=${JSON.stringify(placeholder)}]')`;

/**
 * A device with a voice of its own (as `canvas-ui.test.mjs` stands it in): headless Chrome has none, and with none Read
 * aloud says only that it can't, so its Voice, Try, Pace and Listen rows are never drawn, nor measured.
 */
const FAKE_VOICES = `(() => {
  const local = { name: 'Local voice', lang: 'en-US', localService: true, voiceURI: 'local', default: true };
  window.SpeechSynthesisUtterance = class { constructor(text) { this.text = text; } };
  speechSynthesis.getVoices = () => [local];
  speechSynthesis.speak = (u) => setTimeout(() => u.onend && u.onend(new Event('end')), 5);
  speechSynthesis.cancel = () => {};
  speechSynthesis.dispatchEvent(new Event('voiceschanged'));
  return true;
})()`;

/** What the member never reads: a model's id, a command's or a field's name, an object's. */
const RAW = /dictation\.|set_transcription|vocab_add|key_ref|wire_format|whisper-base-en|chat_input_audio|audio\/|`|object Object|\{"/;

/** Counts the page's live intervals by period from here on (armed and not yet cleared); once per page. */
const INTERVALS = `(() => {
  if (window.__intervals) return true;
  const set = window.setInterval.bind(window), clear = window.clearInterval.bind(window);
  const live = new Map();
  window.setInterval = (fn, ms, ...rest) => { const id = set(fn, ms, ...rest); live.set(id, Number(ms) || 0); return id; };
  window.clearInterval = (id) => { live.delete(id); return clear(id); };
  window.__intervals = (ms) => [...live.values()].filter((m) => m === ms).length;
  return true;
})()`;

/** Taps the composer's mic, speaks a moment, taps it again: the words it puts in the field. */
async function dictate(app) {
  await app.run(INTERVALS);
  await app.run(`${msg}.value = ''; ${msg}.dispatchEvent(new Event('input', { bubbles: true })); true`);
  await app.run(`${mic}.click()`);
  await app.until(`${mic}.getAttribute('aria-pressed') === 'true'`);
  // The clock runs while it records (its 500 ms interval is armed only then): it moves past 0:00.
  await app.until(`(() => { const t = document.querySelector('.cmp .vbt')?.textContent; return !!t && t !== '0:00'; })()`, 15_000);
  assert.ok((await app.run(`__intervals(500)`)) >= 1, "the recording's clock");
  await app.run(`${mic}.click()`);
  await app.until(`${msg}.value.trim() || document.querySelector('.cmp .vbw')?.textContent`, 30_000);
  assert.equal(await app.run(`__intervals(500)`), 0, "the clock's interval is cleared once the recording stops");
  const said = await app.run(`document.querySelector('.cmp .vbw')?.textContent ?? ''`);
  assert.ok(!RAW.test(said), `a raw name in the mic's status: ${said}`);
  const words = await app.run(`${msg}.value.trim()`);
  assert.ok(words, `the mic said: ${said}`);
  return words;
}

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`dictation and citations at ${width}px`, async (t) => {
    heard.length = 0;
    forgetHanded();
    const app = await openApp({ width, height, threads: 1, signal: t.signal });
    try {
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: FAKE_MIC });
      await app.run(FAKE_MIC);
      const project = app.world.projects[0];
      const thread = app.world.threads[0];
      // Settings is left for the thread by its address: no window to close.
      const toThread = `__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`;
      await app.run(toThread);
      await app.until(`!!${msg} && [...document.querySelectorAll('.th .ag p')].some((p) => p.textContent.includes('only the edge'))`, 30_000);
      await app.run(FAKE_MIC);

      // The first tap, with nothing set: Voice's page "Transcription", saying why (7.12, "Ways in").
      await app.run(`${mic}.click()`);
      await app.until(`!!${part} && ${pageTitle} === 'Transcription'`, 15_000);
      assert.equal(await app.run(`location.hash`), "#/settings/voice/transcription");
      assert.equal(await app.run(`${part}.querySelector('.u-set-lead[role=status]')?.textContent.trim()`), "Choose a transcription model to start dictating.");
      await app.until(`${part}.querySelectorAll('ul[aria-label=Models] > li').length === 4`, 15_000);

      // A verified model: downloaded from the stand-in, checked, used.
      const whisper = modelLi(part, "Whisper Base");
      // One tap installs it and puts it in use once it is there: no Use to tap after.
      await app.run(`${btn(whisper, "Install and use")}.click()`);
      await app.until(`!['not_installed', 'downloading'].includes(${whisper}.dataset.state)`, 30_000);
      assert.equal(await app.run(`${whisper}.dataset.state`), "installed", await app.run(`${whisper}.textContent`));
      await app.until(`${whisper}.querySelector('.u-set-v')?.textContent === 'In use'`, 10_000);
      assert.equal(await app.run(`${whisper}.dataset.runner`), "available", "the stand-in runner is the hub's");
      // A model the hub holds is one row to its page, with no button of its own; in use, its page offers no Remove.
      assert.ok(!(await app.run(`!!${whisper}.querySelector('button.u-row button')`)), "a button inside the held model's row");
      await app.run(`${whisper}.querySelector('button.u-row').click()`);
      await app.until(`${pageTitle} === 'Whisper Base'`, 10_000);
      await app.until(`[...${part}.querySelectorAll('.u-set-lead')].some((p) => p.textContent.trim() === 'In use. To remove it, choose another model first.')`, 10_000);
      assert.ok(!(await app.run(`!!${btn(part, "Remove Whisper Base")}`)), "the model in use offers no Remove");
      await app.run(voiceAt("transcription"));
      await app.until(`${pageTitle} === 'Transcription' && !!${whisper}`, 10_000);
      // The hub's status is read again every few seconds: a model's button stays the same element
      // across reads, so its keyboard focus (and a press in progress) is kept.
      const parakeet = modelLi(part, "Parakeet TDT 0.6B v2");
      assert.ok(await app.run(`(() => { const b = ${btn(parakeet, "Install and use")}; window.__kept = b; b.focus(); return document.activeElement === b; })()`), "the button takes focus");
      await app.run(`(() => { const p = __pill.the(); const o = p.dictationStatus.bind(p); window.__reads = 0; p.dictationStatus = (...a) => o(...a).then((r) => (window.__reads++, r)); return true; })()`);
      await app.until(`window.__reads >= 2`, 15_000);
      await sleep(100);
      assert.ok(await app.run(`${btn(parakeet, "Install and use")} === window.__kept && window.__kept.isConnected`), "the button was made again on a status read");
      const kept = await app.run(`document.activeElement === window.__kept`);
      if (!kept) {
        const seen = await app.run(`({ active: document.activeElement?.outerHTML.slice(0, 160) ?? null, hash: location.hash, inert: !!document.querySelector('.app[inert]') })`);
        assert.fail(`focus was lost on a status read: ${JSON.stringify(seen)}`);
      }
      // The ffmpeg line shows only when the hub has none (the demo has a channel): app recordings need none.
      const ffmpegLine = await app.until(`(async () => { const s = await __pill.the().dictationStatus(); const st = s.status ?? s; const note = ${part}.querySelector('p[role=note]'); return typeof st.ffmpeg === 'boolean' && !!note === (st.ffmpeg === false) && { ffmpeg: st.ffmpeg, note: note?.textContent.trim() ?? null }; })()`, 10_000);
      assert.equal(ffmpegLine.note, ffmpegLine.ffmpeg ? null : "Voice notes from channels need ffmpeg on the hub.");

      // Back in the thread: the mic writes speech down at the cursor.
      await app.run(toThread);
      await app.until(`!${dlg} && !!${msg} && !!${mic}`, 15_000);
      assert.ok(!existsSync(handed.audio) && !existsSync(handed.wav), "the runner was handed nothing yet");
      assert.equal(await dictate(app), "spoken on the hub");
      // The page decoded what it recorded and sent a 16 kHz mono WAV; the
      // hub read it as one (no ffmpeg) and handed its runner the same.
      for (const [what, file] of [["sent", handed.audio], ["handed the runner", handed.wav]]) {
        const got = readWav(new Uint8Array(readFileSync(file)));
        assert.deepEqual([got.format, got.channels, got.rate, got.bits], [1, 1, RATE, 16], `${what}: 16 kHz mono 16-bit PCM`);
        assert.ok(Math.abs(got.samples.length - RATE / 2) <= 16, `${what}: half a second, ${got.samples.length} samples`);
        assert.ok(rms(got.samples) > 0.2, `${what}: the tone, not silence (RMS ${rms(got.samples)})`);
      }

      // A cloud provider: a stand-in at this machine's address, any model id.
      await app.run(voiceAt("transcription"));
      await app.until(`!!${part} && ${part}.querySelectorAll('ul[aria-label=Models] > li').length === 4`, 10_000);
      assert.ok(!(await app.run(`!!${part}.querySelector('.u-set-lead[role=status]')`)), "the first-time line once set");
      await app.run(`[...${part}.querySelectorAll('[data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Cloud').click()`);
      const cloud = `${part}.querySelector('form[aria-label="Cloud transcription"]')`;
      await app.until(`!!${cloud}`);
      await app.run(`(() => { const s = ${cloud}.querySelector('select'); s.value = 'custom'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      await app.until(`!!${inputBy(cloud, "https://")}`);
      await app.run(typeInto(inputBy(cloud, "https://"), `${at}/v1`));
      await app.run(typeInto(inputBy(cloud, "whisper-1"), "any-model-at-all"));
      await app.run(typeInto(`${cloud}.querySelector('input[type=password]')`, "sk-test-not-a-real-key"));
      await app.run(`${btn(cloud, "Use this provider")}.click()`);
      await app.until(`(${btn(cloud, "Save")} && ${cloud}.querySelector('input[type=password]').placeholder === 'Kept on the hub') || ${cloud}.querySelector('.why')`, 10_000);
      assert.ok(await app.run(`!!${btn(cloud, "Save")} && ${cloud}.querySelector('input[type=password]').placeholder === 'Kept on the hub'`), `the cloud form: ${await app.run(`${cloud}.textContent`)}`);
      assert.equal(await app.run(`${cloud}.querySelector('input[type=password]').value`), "", "the key leaves the screen once kept");
      assert.ok(!(await app.run(`document.body.innerHTML`)).includes("sk-test-not-a-real-key"), "the key on the page");
      // A new address: the hub forgets the key on saving it, so the form asks for it again.
      const keyHint = `${cloud}.querySelector('input[type=password]').placeholder`;
      await app.run(typeInto(inputBy(cloud, "https://"), `${at}/v2`));
      await app.until(`${keyHint} === ''`, 5_000);
      await app.run(typeInto(inputBy(cloud, "https://"), `${at}/v1/`));
      await app.until(`${keyHint} === 'Kept on the hub'`, 5_000);
      await plainPage(app, "Transcription");

      // Cleanup, on Voice's own page: on with a harness model the demo has, a prompt of its own, then the default again.
      await app.run(FAKE_VOICES);
      await app.run(voiceAt());
      await app.until(`${pageTitle} === 'Voice'`, 10_000);
      // Read aloud draws its rows for a device with a voice: Voice and Try, Pace, Listen for an answer.
      const readAloud = `[...${part}.querySelectorAll('section')].find((s) => s.querySelector('h2')?.textContent === 'Read aloud')`;
      await app.until(`${readAloud}?.querySelectorAll('select').length === 2 && !!${btn(readAloud, "Try")} && !!${readAloud}.querySelector('[role=switch]')`, 10_000);
      const cleanup = `[...${part}.querySelectorAll('section')].find((s) => s.querySelector('h2')?.textContent === 'Cleanup')`;
      await app.run(`${cleanup}.querySelector('[role=switch]').click()`);
      await app.until(`${cleanup}.querySelector('[role=switch]').getAttribute('aria-checked') === 'true'`, 10_000);
      const field = `${cleanup}.querySelector('textarea')`;
      const saveOff = `${btn(cleanup, "Save prompt")}.disabled`;
      await app.run(typeInto(field, "Keep it short.\n"));
      // The hub's status is read again every few seconds: a read made after the typing, bringing the same prompt,
      // leaves the draft be. Counted from here: only a read that starts now.
      await app.run(`(() => { const p = __pill.the(); if (!p.__statusSpy) { const o = p.dictationStatus.bind(p); p.__statusSpy = true; window.__statusEpoch = 0; p.dictationStatus = (...a) => { const e = window.__statusEpoch; return o(...a).then((r) => (e === window.__statusEpoch && window.__statusRead++, r)); }; } window.__statusEpoch++; window.__statusRead = 0; return true; })()`);
      await app.until(`window.__statusRead >= 1`, 10_000);
      await sleep(100);
      assert.equal(await app.run(`${field}.value`), "Keep it short.\n", "the draft prompt was put back to the hub's");
      // Save is held while turning Cleanup on is still being sent. Saved, the field reads as the hub keeps it: trimmed.
      await app.until(`!${saveOff}`, 10_000);
      await app.run(`${btn(cleanup, "Save prompt")}.click()`);
      await app.until(`!!${btn(cleanup, "Reset default")} && ${field}.value === 'Keep it short.' && ${saveOff}`, 10_000);
      // Reset with an edit not saved: the default, not the edit.
      await app.run(typeInto(field, "Keep it shorter."));
      await app.until(`!${saveOff}`);
      await app.run(`${btn(cleanup, "Reset default")}.click()`);
      await app.until(`!${btn(cleanup, "Reset default")} && ${field}.value.length > 100 && ${saveOff}`, 10_000);
      // An emptied prompt saved is the default again, said in the field.
      await app.run(typeInto(field, "Brief."));
      await app.until(`!${saveOff}`);
      await app.run(`${btn(cleanup, "Save prompt")}.click()`);
      await app.until(`!!${btn(cleanup, "Reset default")} && ${field}.value === 'Brief.' && ${saveOff}`, 10_000);
      await app.run(typeInto(field, ""));
      await app.until(`!${saveOff}`);
      await app.run(`${btn(cleanup, "Save prompt")}.click()`);
      await app.until(`!${btn(cleanup, "Reset default")} && ${field}.value.length > 100 && ${saveOff}`, 10_000);
      // The read made after a save, held by the test: status reads wait while `hold` is on, and a read that starts
      // once the hub has answered the save (`acked`) is counted as started and done, or lost when `lose` says so.
      await app.run(`(() => { const p = __pill.the(); const g = (window.__gate ??= { hold: false, acked: 0, started: 0, done: 0, lose: 0, held: [] }); if (!p.__gateSpy) { p.__gateSpy = true; const read = p.dictationStatus.bind(p); p.dictationStatus = (...a) => { const after = g.acked > 0; const run = () => (after && g.started++, (after && g.lose > 0 ? (g.lose--, Promise.reject(new Error('read lost'))) : read(...a)).finally(() => after && g.done++)); return g.hold ? new Promise((go) => g.held.push({ after, go })).then(run) : run(); }; const send = p.send.bind(p); p.send = (n, a, x) => { const s = send(n, a, x); if (n === 'dictation.set_cleanup') s.answer.then(() => g.acked++, () => {}); return s; }; } return true; })()`);
      const gate = () => app.run(`(() => { Object.assign(window.__gate, { hold: true, acked: 0, started: 0, done: 0, lose: 0, held: [] }); return true; })()`);
      const heldAfterSave = `window.__gate.held.some((h) => h.after)`;
      // Lets the held reads go (losing `lose` of them), then waits for every read started after the save to end.
      const release = async (lose = 0) => {
        await app.run(`(() => { const g = window.__gate; g.hold = false; g.lose = ${lose}; g.held.splice(0).forEach((h) => h.go()); return true; })()`);
        await app.until(`window.__gate.started >= 1 && window.__gate.done === window.__gate.started`, 10_000);
        await sleep(100);
      };
      // Nothing typed while the read is out: the field takes the hub's prompt, trimmed.
      await gate();
      await app.run(typeInto(field, "Be brief.\n"));
      await app.until(`!${saveOff}`);
      await app.run(`${btn(cleanup, "Save prompt")}.click()`);
      await app.until(heldAfterSave, 10_000);
      await release();
      await app.until(`${field}.value === 'Be brief.' && ${saveOff}`, 10_000);
      // Words typed while the read is out are kept over the hub's prompt, and can be saved.
      await gate();
      await app.run(typeInto(field, "Be kind.\n"));
      await app.until(`!${saveOff}`);
      await app.run(`${btn(cleanup, "Save prompt")}.click()`);
      await app.until(heldAfterSave, 10_000);
      await app.run(typeInto(field, "Be kind.\nAnd quick."));
      await release();
      assert.equal(await app.run(`${field}.value`), "Be kind.\nAnd quick.", "typing after Save was put back to the hub's prompt");
      assert.equal(await app.run(saveOff), false, "the words typed after Save can be saved");
      // A reset takes the default, even over words typed while its read is out.
      await gate();
      await app.run(`${btn(cleanup, "Reset default")}.click()`);
      await app.until(heldAfterSave, 10_000);
      await app.run(typeInto(field, "Typed over."));
      await release();
      await app.until(`!${btn(cleanup, "Reset default")} && ${field}.value.length > 100 && ${saveOff}`, 10_000);
      // Every read made right after a save lost: the next one brings the hub's prompt, and Save is off again.
      await gate();
      await app.run(typeInto(field, "Be calm.\n"));
      await app.until(`!${saveOff}`);
      await app.run(`${btn(cleanup, "Save prompt")}.click()`);
      await app.until(heldAfterSave, 10_000);
      const lost = await app.run(`window.__gate.held.filter((h) => h.after).length`);
      await release(lost);
      await app.until(`${field}.value === 'Be calm.' && ${saveOff}`, 10_000);
      assert.equal(await app.run(`window.__gate.lose`), 0, "the held reads were lost");
      // Opened again with the first status read held: the field is empty until the hub's prompt comes, and Save is
      // off, since saving the empty field would clear the prompt kept.
      await app.run(toThread);
      await app.until(`!${dlg} && !!${msg}`, 15_000);
      await gate();
      await app.run(`__pill.openSystem('Dictation', null, true)`);
      await app.until(`!!${part} && !!${cleanup} && !!${field} && window.__gate.held.length >= 1`, 10_000);
      assert.equal(await app.run(`${field}.value`), "", "the field before the first read");
      assert.equal(await app.run(saveOff), true, "Save over the empty field before the first read");
      await app.run(`(() => { const g = window.__gate; g.hold = false; g.held.splice(0).forEach((h) => h.go()); return true; })()`);
      await app.until(`${field}.value === 'Be calm.' && ${saveOff}`, 10_000);
      await app.run(typeInto(field, "Be calmer."));
      await app.until(`!${saveOff}`);
      await app.run(typeInto(field, "Be calm."));
      await app.until(saveOff);
      await app.run(`${btn(cleanup, "Reset default")}.click()`);
      await app.until(`!${btn(cleanup, "Reset default")} && ${field}.value.length > 100 && ${saveOff}`, 10_000);
      await app.run(`${cleanup}.querySelector('[role=switch]').click()`);
      await app.until(`${cleanup}.querySelector('[role=switch]').getAttribute('aria-checked') === 'false'`, 10_000);
      await plainPage(app, "Voice");
      if ((await app.run(`innerWidth`)) <= 430) await chipFits(app, cleanup);

      // The vocabulary, on its own page: a CSV pasted and merged, its summary, a search, an edit.
      await app.run(voiceAt("vocabulary"));
      await app.until(`${pageTitle} === 'Vocabulary'`, 10_000);
      const vocab = `[...${part}.querySelectorAll('section')].find((s) => s.querySelector('h2')?.textContent === 'Terms')`;
      const terms = `${vocab}.querySelectorAll('ul[aria-label=Terms] > li')`;
      await app.run(`${btn(vocab, "Import CSV")}.click()`);
      await app.until(`!!${vocab}.querySelector('form[aria-label="Import CSV"] textarea')`);
      const rows = ["term,aliases,note", "Kubernetes,kuber netties; cube,containers", '"Smith, J.",jay smith,', ",nothing,"];
      for (let i = 0; i < 12; i++) rows.push(`Term ${i},,`);
      await app.run(typeInto(`${vocab}.querySelector('form[aria-label="Import CSV"] textarea')`, rows.join("\n")));
      await app.until(`${vocab}.querySelector('form[aria-label="Import CSV"] [role=status]')?.textContent.includes('14 terms')`);
      await app.run(`${btn(vocab, "Import")}.click()`);
      await app.until(`${vocab}.querySelector('.u-set-vdone')?.textContent.includes('14 added')`, 10_000);
      assert.match(await app.run(`${vocab}.querySelector('.u-set-vdone').textContent`), /14 added, 0 changed, 1 skipped\. 14 terms now\./);
      await app.run(`${btn(vocab, "Done")}.click()`);
      await app.until(`${terms}.length === 14`, 10_000);
      await app.run(typeInto(`${vocab}.querySelector('input[type=search]')`, "cube"));
      await app.until(`${terms}.length === 1`);
      await app.run(`${vocab}.querySelector('ul[aria-label=Terms] button[aria-label="Edit Kubernetes"]').click()`);
      await app.run(typeInto(inputBy(vocab, "Note"), "the container system"));
      await app.run(`${btn(vocab, "Save")}.click()`);
      await app.until(`${vocab}.querySelector('ul[aria-label=Terms] > li .u-row-s')?.textContent.includes('the container system')`, 10_000);
      assert.ok(await app.run(`!!${btn(vocab, "Export CSV")} && !${btn(vocab, "Export CSV")}.disabled`));
      // Replace all over 14 terms is never one tap: the button asks again in place, and nothing is sent yet.
      await app.run(`(() => { window.__vocabImports = 0; const p = __pill.the(); if (!p.__vocabSpy) { const o = p.send.bind(p); p.__vocabSpy = true; p.send = (n, a, x) => (n === 'dictation.vocab_import_csv' && window.__vocabImports++, o(n, a, x)); } return true; })()`);
      await app.run(`${btn(vocab, "Import CSV")}.click()`);
      await app.until(`!!${vocab}.querySelector('form[aria-label="Import CSV"] textarea')`);
      await app.run(typeInto(`${vocab}.querySelector('form[aria-label="Import CSV"] textarea')`, "Only,,"));
      await fingerTargets(app, "Vocabulary with Import CSV open");
      await app.run(`[...${vocab}.querySelectorAll('[data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Replace all').click()`);
      await app.until(`!!${vocab}.querySelector('form[aria-label="Import CSV"] button[type=submit]') && ${vocab}.querySelector('form[aria-label="Import CSV"] button[type=submit]').textContent.trim() === 'Replace all'`);
      await app.run(`${vocab}.querySelector('form[aria-label="Import CSV"] button[type=submit]').click()`);
      await app.until(`${vocab}.querySelector('form[aria-label="Import CSV"] button[type=submit]').textContent.trim() === 'Replace 14 terms?'`);
      assert.equal(await app.run(`window.__vocabImports`), 0, "Replace all sent on one tap");
      // It goes back to Replace all after a few seconds.
      await app.until(`${vocab}.querySelector('form[aria-label="Import CSV"] button[type=submit]').textContent.trim() === 'Replace all'`, 8_000);
      assert.equal(await app.run(`window.__vocabImports`), 0);
      await app.run(`${btn(vocab, "Cancel")}.click()`);
      await app.until(`!${vocab}.querySelector('form[aria-label="Import CSV"]')`);

      // Nothing on Settings is a raw name, a mid-dot or wider than the screen.
      await plainPage(app, "Vocabulary");
      await app.run(toThread);
      await app.until(`!${dlg} && !!${msg} && !!${mic}`, 15_000);

      // The cloud writes it down, sent the audio and the kept key.
      assert.equal(await dictate(app), "spoken through the cloud");
      assert.equal(heard.length, 1);
      assert.match(heard[0].type, /^multipart\/form-data/);
      assert.equal(heard[0].part, "audio/webm", "a transcriptions endpoint gets the recording as recorded, not a WAV");
      assert.equal(heard[0].auth, "Bearer sk-test-not-a-real-key");

      // A selection in the thread: added to the vocabulary, then cited with a comment.
      const pick = (text) => `(() => {
        const root = document.querySelector('.msgs');
        const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        for (let n; (n = walk.nextNode()); ) {
          const at = n.textContent.indexOf(${JSON.stringify(text)});
          if (at < 0) continue;
          const r = document.createRange();
          r.setStart(n, at);
          r.setEnd(n, at + ${text.length});
          const s = getSelection();
          s.removeAllRanges();
          s.addRange(r);
          return true;
        }
        return false;
      })()`;
      const word = await app.run(`(() => { const t = [...document.querySelectorAll('.msgs .ag p')].map((p) => p.textContent).join(' '); return (t.match(/[A-Za-z]{6,}/) ?? [''])[0]; })()`);
      assert.ok(word, "a word in the thread to select");
      assert.ok(await app.run(pick(word)));
      await app.until(`!!document.querySelector('.slm .slb')`, 5_000);
      await app.run(`${btn("document.querySelector('.slm')", "Add to vocabulary")}.click()`);
      await app.until(`document.querySelector('.slm [role=status]')?.textContent === 'Added to vocabulary'`, 10_000);
      // Added: the menu goes by itself.
      await app.until(`!document.querySelector('.slm')`, 5_000);
      // Added again: said plainly, never the hub's words.
      assert.ok(await app.run(pick(word)));
      await app.until(`!!document.querySelector('.slm .slb')`, 5_000);
      await app.run(`${btn("document.querySelector('.slm')", "Add to vocabulary")}.click()`);
      await app.until(`!!document.querySelector('.slm [role=status]')`, 10_000);
      const again = await app.run(`document.querySelector('.slm [role=status]').textContent`);
      assert.equal(again, "Already in vocabulary");
      assert.ok(!RAW.test(again), again);
      // On a phone or wide, the menu is wholly on the screen.
      assert.ok(await app.run(`(() => { const r = document.querySelector('.slm').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; })()`), "the menu off the screen");
      await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!document.querySelector('.slm')`, 5_000);
      const passage = await app.run(`(() => { const p = [...document.querySelectorAll('.msgs .ag p')].map((p) => p.textContent).find((t) => t.length > 30); return p ? p.slice(0, 30) : ''; })()`);
      assert.ok(passage, "a passage in the thread to cite");
      assert.ok(await app.run(pick(passage)));
      await app.until(`!!${btn("document.querySelector('.slm')", "Cite")}`, 5_000);
      await app.run(`${btn("document.querySelector('.slm')", "Cite")}.click()`);
      await app.until(`!!document.querySelector('.slm .slc textarea')`);
      assert.ok(await app.run(`!!document.querySelector('.slm .slc .vb button')`), "the comment box has a mic");
      await app.run(typeInto(`document.querySelector('.slm .slc textarea')`, "why this?"));
      await app.run(`document.querySelector('.slm .slc textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!document.querySelector('.slm')`);
      // Each quote goes into the words as a chip on its own line, where the caret stood (Track 5): never a strip above.
      const quotes = `document.querySelectorAll('#msg .ich[data-type=quote]')`;
      assert.equal(await app.run(`${quotes}.length`), 0, "Escape attaches nothing");
      // From an empty draft (the words dictated above taken off), so the message is the quotes and the reply alone.
      await app.run(`${msg}.value = ''; ${msg}.dispatchEvent(new Event('input', { bubbles: true })); true`);
      for (const [i, comment] of [[0, "why this?"], [1, ""]].entries()) {
        assert.ok(await app.run(pick(passage)));
        await app.until(`!!${btn("document.querySelector('.slm')", "Cite")}`, 5_000);
        await app.run(`${btn("document.querySelector('.slm')", "Cite")}.click()`);
        await app.until(`!!document.querySelector('.slm .slc textarea')`);
        assert.ok(await app.run(`(() => { const r = document.querySelector('.slm').getBoundingClientRect(); return r.left >= 11 && r.right <= innerWidth - 11; })()`), `the cite box off the screen at ${width}`);
        await app.run(typeInto(`document.querySelector('.slm .slc textarea')`, comment[1]));
        await app.run(`document.querySelector('.slm .slc form, .slm form').requestSubmit()`);
        await app.until(`${quotes}.length === ${i + 1}`);
        assert.equal(await app.run(`document.querySelectorAll('.cts').length`), 0, "no strip of citations above the composer");
        // The reply to the first quote typed right under it, before the second is quoted.
        if (i === 0) await app.run(`${msg}.__api.insertText("first reply")`);
      }
      const interleaved = await app.run(`${msg}.value`);
      assert.match(interleaved, /^> ".+"\nComment: why this\?\n\nfirst reply\n\n> ".+"\n*$/, `the quotes in place: ${JSON.stringify(interleaved)}`);
      // Kept with the draft through a reload, each where it stood.
      await app.send("Page.reload", {});
      await app.until(`!!${msg} && ${quotes}.length === 2`, 30_000);
      assert.equal(await app.run(`${msg}.value`), interleaved, "the draft read back as written");
      await app.run(FAKE_MIC);
      // One removed by its ×, the other's comment changed in the quote opened: the note editor (waves/active #38259),
      // the quote above its words, Save keeps them.
      await app.run(`${quotes}[1].querySelector('.icx').click()`);
      await app.until(`${quotes}.length === 1`);
      await app.run(`${quotes}[0].click()`);
      await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
      assert.ok(await app.run(`document.querySelector('.icq-pop .nec .ctq').getClientRects().length > 0`), "the quote in view while editing");
      await app.run(typeInto(`document.querySelector('.icq-pop .nec textarea')`, "is this right?"));
      await app.run(`document.querySelector('.icq-pop .nec-ok').click()`);
      await app.until(`!document.querySelector('.icq-pop') && ${msg}.value.includes('Comment: is this right?')`);
      // Opened again and Escape: what was typed is let go, the comment as it was.
      await app.run(`${quotes}[0].click()`);
      await app.until(`!!document.querySelector('.icq-pop .nec textarea')`);
      await app.run(typeInto(`document.querySelector('.icq-pop .nec textarea')`, "throwaway"));
      await app.run(`document.querySelector('.icq-pop .nec textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!document.querySelector('.icq-pop')`);
      assert.ok((await app.run(`${msg}.value`)).includes("Comment: is this right?") && !(await app.run(`${msg}.value`)).includes("throwaway"), "Escape keeps nothing");

      // Sent: the quote and its comment, then the reply under it.
      await app.run(`document.querySelector('.cmp button[aria-label=Send]').click()`);
      await app.until(`${quotes}.length === 0`);
      // The thread waits on an ask: the message is queued, as written, and the strip reads it cleanly.
      const queuedText = await app.until(`(__pill.the().row('thread', ${JSON.stringify(thread)})?.queued ?? []).map((m) => m.text).find((t) => t.includes('is this right?'))`, 15_000);
      assert.match(queuedText, /^> ".+"\nComment: is this right\?\n\nfirst reply$/);
      assert.ok(queuedText.startsWith(`> "${passage.trim().slice(0, 20)}`), queuedText);
      // The queue is folded under its "Queued" head (U2-A): opened, as a person opens it, to read the row.
      await app.until(`!!document.querySelector('.qs .qh')`, 15_000);
      await app.run(`(() => { const h = document.querySelector('.qs .qh'); if (h.getAttribute('aria-expanded') !== 'true') h.click(); return true; })()`);
      await app.until(`[...document.querySelectorAll('.qs .qt')].some((t) => t.textContent.includes('is this right?'))`, 10_000);
      const strip = await app.run(`[...document.querySelectorAll('.qs .qt')].map((t) => t.textContent).find((t) => t.includes('is this right?')) ?? ''`);
      assert.ok(strip.includes("is this right?") && strip.includes("first reply") && !strip.includes('> "') && !strip.includes("Comment:"), `the queued strip: ${strip}`);
      // Approved, the run goes on and takes the message: drawn as a citation.
      await app.run(`[...document.querySelectorAll('.msgs .ask button')].find((b) => b.textContent.trim() === 'Approve').click()`);
      // Read in one go: the message is drawn again as the turn takes it, so a second look may find it mid-redraw.
      const shownCite = `(() => {
        const f = [...document.querySelectorAll('.me .cte')].findLast((f) => f.querySelector('figcaption')?.textContent === 'is this right?');
        return f ? { cited: f.querySelector('blockquote')?.textContent ?? '', after: f.nextElementSibling?.textContent ?? '', last: [...document.querySelectorAll('.me')].at(-1)?.textContent ?? '' } : null;
      })()`;
      const sent = await app.until(shownCite, 30_000).catch(() => null);
      // Not drawn: what the thread was doing, and what still waited, says whether its turn never came or never took it.
      assert.ok(sent, `the sent citation: ${await app.run(`JSON.stringify({ me: [...document.querySelectorAll('.me')].slice(-2).map((m) => m.innerHTML), queued: document.querySelector('.qs')?.textContent ?? null, thread: ((r) => r && { state: r.state, turn: r.turn ?? null, queued: (r.queued ?? []).map((m) => m.by?.kind) })(__pill.the().row('thread', ${JSON.stringify(thread)})) })`)}`);
      assert.ok(sent.cited.startsWith(passage.trim().slice(0, 20)), `the cited passage: ${sent.cited}`);
      assert.equal(sent.after.trim(), "first reply", "the reply drawn under the quote it answers");
      assert.ok(!sent.last.includes('> "'), "the raw quote mark in the thread");
      assert.ok(!(await app.run(`document.querySelector('.th, .main')?.textContent ?? ''`)).includes("·"), "a mid-dot in the thread");
      assert.ok(await app.run(`document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1`), "the thread scrolls sideways");
    } finally {
      await app.close();
    }
  });
}

/**
 * The real capture path, end to end: Chrome's own fake microphone (no stand-in for `getUserMedia` or the recorder),
 * the `pill-pcm16` audio worklet the build ships, the pieces streamed to a real hub, which makes the WAV itself and
 * hands it to its local runner. Nothing is sent whole.
 */
test("a real microphone streams through the audio worklet: the hub writes down a WAV it made itself, and nothing is sent whole", async (t) => {
  forgetHanded();
  const app = await openApp({ threads: 1, chrome: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--autoplay-policy=no-user-gesture-required"], signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    const toThread = `__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`;
    // A local model in use, as Settings puts one in use.
    await app.run(voiceAt("transcription"));
    await app.until(`!!${part} && ${part}.querySelectorAll('ul[aria-label=Models] > li').length === 4`, 30_000);
    const whisper = modelLi(part, "Whisper Base");
    await app.run(`${btn(whisper, "Install and use")}.click()`);
    await app.until(`${whisper}.dataset.state === 'installed' && ${whisper}.querySelector('.u-set-v')?.textContent === 'In use'`, 30_000);
    await app.run(toThread);
    await app.until(`!${dlg} && !!${msg} && !!${mic}`, 30_000);
    assert.ok(await app.run(`(async () => { const s = await __pill.the().dictationStatus(); return (s.status ?? s).streaming_pcm === true; })()`), "the hub says it takes streamed recordings");
    assert.equal(await app.run(`__pill.the().hasFeature("dictation_chunked_audio")`), true, "and, in its welcome, of any length");
    // What the page asks of the hub, counted.
    await app.run(`(() => {
      const p = __pill.the();
      window.__asked = { begin: 0, chunk: 0, end: 0, abort: 0, dictate: 0, status: 0 };
      window.__streamed = 0;
      for (const [k, m] of [["begin", "dictationBegin"], ["chunk", "dictationChunk"], ["end", "dictationEnd"], ["abort", "dictationAbort"], ["dictate", "dictate"], ["status", "dictationStatus"]]) {
        const o = p[m].bind(p);
        p[m] = (...a) => (window.__asked[k]++, k === "chunk" && (window.__streamed += Math.floor((a[2].length * 3) / 4)), o(...a));
      }
      return true;
    })()`);
    await app.run(`${msg}.value = ''; ${msg}.dispatchEvent(new Event('input', { bubbles: true })); true`);
    await app.run(`${mic}.click()`);
    await app.until(`${mic}.getAttribute('aria-pressed') === 'true'`, 30_000);
    // Spoken until a second and a half of it has reached the hub, however fast this machine's audio thread renders the
    // fake microphone (a loaded headless sandbox renders it slower than the clock), and never past half a minute.
    await sleep(2_000);
    await app.until(`window.__streamed >= ${RATE * 2 * 1.5}`, 30_000);
    await app.run(`${mic}.click()`);
    await app.until(`${msg}.value.trim() || document.querySelector('.cmp .vbw')?.textContent`, 30_000);
    const asked = await app.run(`window.__asked`);
    const said = await app.run(`document.querySelector('.cmp .vbw')?.textContent ?? ''`);
    assert.equal(await app.run(`${msg}.value.trim()`), "spoken on the hub", `the mic said "${said}"; asked ${JSON.stringify(asked)}`);
    // Streamed: begun once, in pieces, ended once; never sent whole (no dictation_transcribe), never called off. How
    // many pieces depends on how soon the hub answers the begin (what waits goes together, up to 256 KiB): at least one.
    assert.equal(asked.dictate, 0, `sent whole: ${JSON.stringify(asked)}`);
    assert.deepEqual([asked.begin, asked.end, asked.abort], [1, 1, 0], JSON.stringify(asked));
    assert.equal(asked.status, 0, "what the hub takes is known from its welcome: the press asks and waits for nothing");
    assert.ok(asked.chunk >= 1, `pieces: ${JSON.stringify(asked)}`);
    // The hub's latency line: streamed, and no base64 recording decoded. Said just before the transcript, it reaches
    // the demo's output a moment after (demo/run.mjs relays hub.log as it grows): waited for, up to five seconds.
    const latency = () =>
      app
        .demoLog()
        .split("\n")
        .find((l) => l.includes("dictation: latency") && l.includes("stream=true"));
    for (const until = Date.now() + 5_000; !latency() && Date.now() < until; ) await sleep(50);
    const line = latency();
    assert.ok(line, `no streamed latency line in: ${app.demoLog().split("\n").filter((l) => l.includes("dictation")).join("\n").slice(-2000)}`);
    assert.match(line, /outcome=ok/);
    assert.match(line, new RegExp(`stream_chunks=${asked.chunk}\\b`), "every piece the page sent, and no other");
    assert.match(line, /base64_decode_ms=-/);
    // The runner was handed the WAV the hub made: 16 kHz mono 16-bit, about the two seconds spoken.
    for (const [what, file] of [["uploaded", handed.audio], ["handed the runner", handed.wav]]) {
      const got = readWav(new Uint8Array(readFileSync(file)));
      assert.deepEqual([got.format, got.channels, got.rate, got.bits], [1, 1, RATE, 16], `${what}: 16 kHz mono 16-bit PCM`);
      const seconds = got.samples.length / RATE;
      assert.ok(seconds >= 1.5 && seconds <= 35, `${what}: ${seconds} s, at least what was streamed before the stop`);
    }
  } finally {
    await app.close();
  }
});
