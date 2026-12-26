// A dictated message, signed for the agent and marked for the member (waves/active #19297): the signature is one
// paragraph at the very end of the member's own words, read off again wherever the words are shown, recalled, edited
// or given back; and the composer's live level meter, read on the recording's own audio context (never a second one),
// let go the moment the recording stops or is cancelled, and flat (never a throw) where the browser has no analyser.
// Pure: no page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const S = await load("dictation/signature");
const M = await load("dictation/meter");
const { startCapture } = await load("dictation/capture");
const { createSession } = await load("dictation/session");
const { readCitations, withCitations } = await load("dictation/cite");
const { readAttached } = await load("attach/format");
const { withBrief, splitBrief } = await load("thread/brief");
const H = await load("thread/composerHistory");
const { takeBackOf } = await load("thread/takeBack");
const ENTITIES = `const entityOf = () => undefined; const resolveIds = () => Promise.resolve(new Map()); const titleNow = () => "";`;
const D = await load("drafts", { "./attach/entities": ENTITIES });

const SIG = S.DICTATION_SIGNATURE;
/** The comments and references block the hub lists after a message's words (`attach/format.ts` `readAttached`). */
const attachedAfter = (words, refs = [{ kind: "thread", id: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV", title: "Payments" }]) =>
  `${words}\n\nAttached:\n- Payments (thread)\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, notes: [], refs })}\n\`\`\``;

// ------------------------------------------------------------------------------------------------ the signature

test("the signature is the agent's instruction, one bracketed line with no mid-dot", () => {
  assert.equal(SIG, "[Sent with dictation — transcribed from speech; infer obvious speech-to-text typos or homophones from context and clarify anything ambiguous.]");
  assert.ok(!SIG.includes("\n"));
  assert.ok(!SIG.includes("·"));
});

test("signed after a blank line, read back exactly, never twice, and blank words stay blank", () => {
  const words = "lets ship the hot fix to the hub tomorrow";
  const signed = S.withDictationSignature(words);
  assert.equal(signed, `${words}\n\n${SIG}`);
  assert.deepEqual(S.readDictationSignature(signed), { text: words, dictated: true });
  assert.equal(S.withDictationSignature(signed), signed, "idempotent");
  assert.equal(S.withDictationSignature(`${signed}\n\n`), `${signed}\n\n`, "trailing blank lines: still signed once");
  assert.deepEqual(S.readDictationSignature(`${signed}\n \n`), { text: words, dictated: true });
  for (const blank of ["", "   ", "\n\n"]) assert.equal(S.withDictationSignature(blank), blank);
  // Trailing spaces on the words are not kept before the signature.
  assert.equal(S.withDictationSignature("hi there  \n"), `hi there\n\n${SIG}`);
  assert.equal(S.signedIf(words, false), words);
  assert.equal(S.signedIf(words, true), signed);
  assert.equal(S.withoutDictationSignature(signed), words);
  assert.equal(S.hasDictationSignature(signed), true);
  // The signature alone (spoken words that were all taken out): read off to nothing.
  assert.deepEqual(S.readDictationSignature(SIG), { text: "", dictated: true });
});

test("only the last paragraph, on a line of its own, is the signature: words about dictation stay the member's", () => {
  const typed = [
    "I sent this with dictation yesterday",
    `Quoting it: ${SIG}`,
    `${SIG}\n\nand then more words after it`,
    `${SIG} trailing`,
    `inline ${SIG}`,
    "[Sent with dictation]",
  ];
  for (const t of typed) assert.deepEqual(S.readDictationSignature(t), { text: t, dictated: false }, t);
  // After a single line break it is still its own line (a hand-trimmed blank line).
  assert.deepEqual(S.readDictationSignature(`one\n${SIG}`), { text: "one", dictated: true });
});

test("a new thread's title never holds it: the hub reads the first line, and the signature is the last", () => {
  const firstLine = (t) => t.split("\n").find((l) => l.trim())?.trim() ?? "";
  const signed = S.withDictationSignature("Plan the release notes\nfor the december build");
  assert.equal(firstLine(signed), "Plan the release notes");
  assert.ok(!firstLine(S.withDictationSignature("one line only")).includes("dictation"));
});

test("composed in order: citations above, the words, the signature, then what goes after (comments and references, a brief)", () => {
  const cites = [{ id: "c1", excerpt: "the queue drains slowly", comment: "why" }];
  const typed = "can we look at the queue";
  const body = withCitations(cites, S.withDictationSignature(typed));
  assert.ok(body.startsWith('> "the queue drains slowly"\nComment: why\n\n'));
  assert.ok(body.endsWith(SIG));
  // Read as Thread.tsx `Said` reads it: the block after, the signature, then the citations.
  const sent = attachedAfter(body);
  const a = readAttached(sent);
  assert.ok(a, "the block is read");
  const d = S.readDictationSignature(a.words);
  assert.equal(d.dictated, true);
  const r = readCitations(d.text);
  assert.deepEqual(r.cites.map((c) => c.excerpt), ["the queue drains slowly"]);
  assert.equal(r.rest, typed);
  // A brief after the words: split first, the signature still the words' last paragraph.
  const briefed = withBrief(S.withDictationSignature(typed), { kind: "Add a role", subject: "Reviewer", instruction: "Add a reviewer role.", facts: [] });
  const b = splitBrief(briefed);
  assert.ok(b, "the brief is read");
  assert.deepEqual(S.readDictationSignature(b.words), { text: typed, dictated: true });
  assert.ok(!b.head.includes("dictation") && !b.body.includes("dictation"));
});

test("recalled with Up, a dictated message comes back as written, with no signature", () => {
  const typed = "deploy the hub after lunch";
  assert.equal(H.recallable(S.withDictationSignature(typed)), typed);
  assert.equal(H.recallable(attachedAfter(S.withDictationSignature(typed))), typed);
  assert.equal(H.recallable(withCitations([{ id: "c", excerpt: "x", comment: "" }], S.withDictationSignature(typed))), typed);
  // A typed message that mentions dictation is recalled whole.
  assert.equal(H.recallable("dictation is fine"), "dictation is fine");
});

test("taken back from the queue, dictated words come back clean and mark the draft as spoken", () => {
  const me = { kind: "member", member: "mem_1" };
  const q = [
    { id: "q1", by: me, text: S.withDictationSignature("first spoken") },
    { id: "q2", by: me, text: "then typed" },
  ];
  const { back } = takeBackOf("thr_1", q);
  assert.equal(back.words, "first spoken\n\nthen typed");
  assert.equal(back.dictated, true);
  const typedOnly = takeBackOf("thr_1", [{ id: "q3", by: me, text: "typed" }]).back;
  assert.equal(typedOnly.dictated, undefined, "never said for typed words");
  assert.equal(takeBackOf("thr_1", [{ id: "q4", by: me, text: attachedAfter(S.withDictationSignature("with a ref")) }]).back.words, "with a ref");
});

test("a draft keeps its dictated mark with its words, and loses it when they are emptied or thrown away", () => {
  const store = new Map();
  globalThis.localStorage = { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
  const key = "thr_dictated";
  assert.equal(D.dictatedOf(key), false);
  D.keepDraft(key, "spoken words");
  D.keepDictated(key, true);
  assert.equal(D.dictatedOf(key), true);
  assert.equal(store.get(`pill:dictated:${key}`), "1");
  D.keepDraft(key, "spoken words, edited");
  assert.equal(D.dictatedOf(key), true, "an edit keeps it");
  D.keepDraft(key, "   ");
  assert.equal(D.dictatedOf(key), false, "emptied: gone");
  D.keepDraft(key, "again");
  D.keepDictated(key, true);
  D.clearDraft(key);
  assert.equal(D.dictatedOf(key), false, "thrown away whole");
  assert.ok(![...store.keys()].some((k) => k.endsWith(key)));
  D.keepDraft(key, "x");
  D.keepDictated(key, true);
  D.keepDictated(key, false);
  assert.equal(D.dictatedOf(key), false, "taken off by its ×");
});

// ------------------------------------------------------------------------------------------------ the meter

test("a level is the RMS past the room's noise, curved so speech moves the bar and only a loud voice fills it", () => {
  assert.equal(M.amplitudeOf(0), 0);
  assert.equal(M.amplitudeOf(M.NOISE_FLOOR), 0, "the room is flat");
  assert.equal(M.amplitudeOf(NaN), 0);
  assert.equal(M.amplitudeOf(1), 1);
  assert.equal(M.amplitudeOf(M.FULL_RMS), 1);
  // Normal speech (RMS around 0.03 to 0.1) lands in the lively middle, never pegged, never flat.
  for (const rms of [0.03, 0.06, 0.1]) {
    const v = M.amplitudeOf(rms);
    assert.ok(v > 0.15 && v < 0.85, `${rms} → ${v}`);
  }
  // Monotonic.
  let last = -1;
  for (let r = 0; r <= 0.3; r += 0.005) {
    const v = M.amplitudeOf(r);
    assert.ok(v >= last, `monotonic at ${r}`);
    last = v;
  }
  const sine = Float32Array.from({ length: 256 }, (_, i) => 0.5 * Math.sin((2 * Math.PI * i) / 32));
  assert.ok(Math.abs(M.rmsOfFloats(sine) - 0.3536) < 0.001);
  const bytes = Uint8Array.from(sine, (x) => Math.round(128 + x * 128));
  assert.ok(Math.abs(M.rmsOfBytes(bytes) - 0.3536) < 0.01);
  assert.equal(M.rmsOfBytes(new Uint8Array(256).fill(128)), 0);
  assert.equal(M.rmsOfFloats([]), 0);
});

/** An analyser stood in: a waveform of `amp`, read as floats or (no float reader) bytes; what was done to it, logged. */
function fakeAnalyser(log, amp = 0.1, floats = true) {
  const a = {
    fftSize: 2048,
    smoothingTimeConstant: 0.8,
    amp,
    disconnect: () => log.push("analyser.disconnect"),
    getByteTimeDomainData: (into) => into.forEach((_, i) => (into[i] = Math.round(128 + a.amp * 127 * Math.sin(i / 3)))),
  };
  if (floats) a.getFloatTimeDomainData = (into) => into.forEach((_, i) => (into[i] = a.amp * Math.sin(i / 3)));
  return a;
}

test("a meter on a capture's own context and source: one analyser joined to that source, never a second context", () => {
  for (const floats of [true, false]) {
    const log = [];
    let made = null;
    const audio = { createAnalyser: () => ((made = fakeAnalyser(log, 0.1, floats)), log.push("createAnalyser"), made) };
    const source = { connect: (to) => log.push(to === made ? "source→analyser" : "source→?"), disconnect: () => log.push("source.disconnect") };
    const m = M.meterOn(audio, source);
    assert.ok(m);
    assert.equal(made.fftSize, M.FFT_SIZE);
    assert.equal(made.smoothingTimeConstant, M.SMOOTHING);
    assert.deepEqual(log, ["createAnalyser", "source→analyser"]);
    const v = m.level();
    assert.ok(v > 0.2 && v < 1, `a voice reads lively (${floats ? "floats" : "bytes"}): ${v}`);
    made.amp = 0.001;
    assert.equal(m.level(), 0, "silence is flat");
    m.close();
    m.close();
    assert.deepEqual(log.slice(2), ["analyser.disconnect"], "closed once: the analyser only, never the source");
    assert.equal(m.level(), 0, "closed: flat");
  }
  // No analyser in this browser, or one that throws: no meter, nothing thrown.
  assert.equal(M.meterOn({}, { connect() {}, disconnect() {} }), null);
  assert.equal(M.meterOn({ createAnalyser: () => { throw new Error("no"); } }, { connect() {}, disconnect() {} }), null);
});

test("a recorder's meter opens a small context of its own and closes it with the meter; none where there is none", () => {
  const log = [];
  const audio = {
    createAnalyser: () => fakeAnalyser(log),
    createMediaStreamSource: () => ({ connect: () => log.push("source.connect"), disconnect: () => log.push("source.disconnect") }),
    close: async () => void log.push("context.close"),
  };
  let contexts = 0;
  const m = M.openMeter({}, () => (contexts++, audio));
  assert.ok(m);
  assert.equal(contexts, 1);
  assert.ok(m.level() > 0);
  m.close();
  m.close();
  assert.deepEqual(log, ["source.connect", "analyser.disconnect", "source.disconnect", "context.close"]);
  // No context (no AudioContext), one that throws, or one with no analyser: no meter; a context opened is closed.
  assert.equal(M.openMeter({}, () => null), null);
  assert.equal(M.openMeter({}, () => { throw new Error("no audio"); }), null);
  const bare = [];
  assert.equal(M.openMeter({}, () => ({ createMediaStreamSource: () => ({ connect() {}, disconnect() {} }), close: async () => void bare.push("close") })), null);
  assert.deepEqual(bare, ["close"]);
});

test("a streamed capture reads its level on its own context and lets the analyser go with the rest", async () => {
  const log = [];
  let contexts = 0;
  const audio = {
    state: "running",
    destination: {},
    audioWorklet: { addModule: async () => {} },
    createMediaStreamSource: () => ({ connect: (to) => log.push(to?.fftSize ? "source→analyser" : "source→node"), disconnect: () => log.push("source.disconnect") }),
    createAnalyser: () => fakeAnalyser(log),
    resume: async () => {},
    close: async () => void log.push("context.close"),
  };
  const port = { onmessage: null, postMessage: (m) => m === "flush" && port.onmessage?.({ data: "flushed" }) };
  const node = { port, connect: () => log.push("node.connect"), disconnect: () => log.push("node.disconnect") };
  const hub = { begin: async () => {}, chunk: async () => {}, end: async () => ({ ok: true, text: "words" }), abort: () => {}, whole: async () => ({ ok: true, text: "" }) };
  const cap = await startCapture({ getTracks: () => [] }, { context: () => (contexts++, audio), node: () => node, worklet: "/w.js", hub: () => hub, id: () => "rec-m", waits: { addModule: 40, resume: 40, flush: 40 } });
  assert.ok(cap && cap.meter, "a meter comes with the capture");
  assert.equal(contexts, 1, "one context on the microphone");
  assert.ok(log.includes("source→analyser"));
  assert.ok(cap.meter.level() > 0);
  cap.cancel();
  assert.ok(log.includes("analyser.disconnect") && log.includes("source.disconnect") && log.includes("context.close"), log.join(" "));
  assert.equal(cap.meter.level(), 0);
  // A context with no analyser: the capture streams as before, with no meter.
  const plain = { ...audio, createAnalyser: undefined };
  const cap2 = await startCapture({ getTracks: () => [] }, { context: () => plain, node: () => node, worklet: "/w.js", hub: () => hub, id: () => "rec-n", waits: { addModule: 40, resume: 40, flush: 40 } });
  assert.ok(cap2);
  assert.equal(cap2.meter, undefined);
  cap2.cancel();
});

/** The session's rig (`dictation.test.mjs`), with the meters it makes and the view's meter logged. */
function rig(extra = {}) {
  const later = () => {
    let done;
    const p = new Promise((r) => (done = r));
    return { p, done };
  };
  const log = { streams: [], recorders: [], meters: [], view: { phase: "idle", meter: null, meters: [] } };
  const deps = {
    can: () => true,
    getStream: () => {
      const s = { live: true, tracks: [{ stop: () => (s.live = false) }], getTracks: () => s.tracks, wait: later() };
      log.streams.push(s);
      return s.wait.p.then(() => s);
    },
    type: () => "audio/webm;codecs=opus",
    recorder: () => {
      const r = { state: "inactive", mimeType: "audio/webm", ondataavailable: null, onstop: null, start() { this.state = "recording"; }, stop() { this.state = "inactive"; this.ondataavailable?.({ data: { size: 5 } }); this.onstop?.(); } };
      log.recorders.push(r);
      return r;
    },
    send: async () => ({ ok: true, text: "said" }),
    meter: () => {
      const m = { closed: 0, level: () => (m.closed ? 0 : 0.5), close: () => void m.closed++ };
      log.meters.push(m);
      return m;
    },
    now: () => 0,
    ...extra,
  };
  const view = { phase: (p) => (log.view.phase = p), owner: () => {}, since: () => {}, said: () => {}, meter: (m) => (log.view.meter = m, log.view.meters.push(m)) };
  return { log, session: createSession(deps, view) };
}
const tick = () => new Promise((r) => setTimeout(r, 0));

test("the session hands the view a meter only while it records, and closes it at stop, cancel and every end", async () => {
  // The recorder's: opened as it records, closed as it stops (before the words are written down).
  {
    const { log, session } = rig();
    void session.toggle("mic-a", true, () => {}, () => {});
    assert.equal(log.meters.length, 0, "no meter while the microphone is asked for");
    log.streams[0].wait.done();
    await tick();
    assert.equal(log.view.phase, "recording");
    assert.equal(log.meters.length, 1);
    assert.equal(log.view.meter, log.meters[0]);
    session.stop();
    assert.equal(log.meters[0].closed, 1, "closed at stop");
    assert.equal(log.view.meter, null);
    await tick();
    assert.equal(log.view.phase, "idle");
    assert.equal(log.meters[0].closed, 1, "closed once");
  }
  // Cancelled while it records: closed at once.
  {
    const { log, session } = rig();
    void session.toggle("mic-a", true, () => {}, () => {});
    log.streams[0].wait.done();
    await tick();
    session.cancel();
    assert.equal(log.meters[0].closed, 1);
    assert.equal(log.view.meter, null);
  }
  // A streamed capture's own meter, handed on, and closed when the member stops.
  {
    const cm = { closed: 0, level: () => 0.4, close: () => void cm.closed++ };
    const { log, session } = rig({ capture: async () => ({ meter: cm, finish: async (release) => (release?.(), { ok: true, text: "x" }), cancel: () => {} }) });
    void session.toggle("mic-a", true, () => {}, () => {});
    log.streams[0].wait.done();
    await tick();
    assert.equal(log.view.meter, cm);
    assert.equal(log.meters.length, 0, "never a second meter on the recorder's path");
    session.stop();
    assert.equal(cm.closed, 1);
    assert.equal(log.view.meter, null);
  }
  // A meter that cannot open (or throws): the recording goes on, flat.
  {
    const { log, session } = rig({ meter: () => { throw new Error("no AudioContext"); } });
    void session.toggle("mic-a", true, () => {}, () => {});
    log.streams[0].wait.done();
    await tick();
    assert.equal(log.view.phase, "recording");
    assert.equal(log.view.meter, null);
    session.cancel();
  }
});

test("the waveform scrolls from the right, eases each level in, and draws only what fits", () => {
  const w = new M.Wave(4);
  for (const v of [1, 1, 1, 1, 1, 1]) w.push(v);
  assert.equal(w.all().length, 4, "older levels go out at the left");
  assert.ok(w.all().at(-1) > 0.99);
  const e = new M.Wave();
  e.push(1);
  assert.ok(Math.abs(e.all()[0] - 0.65) < 1e-9, "eased from silence, never a jump to the top");
  e.push(-3);
  e.push(NaN);
  assert.ok(e.all().every((v) => v >= 0 && v <= 1));
  e.room(1);
  assert.equal(e.all().length, 1);
  // Bars across a width, and a drawing that fills every bar right-aligned, ticks where there is no level yet.
  assert.equal(M.barsFor(0), 0);
  assert.equal(M.barsFor(M.BAR_W), 1);
  assert.equal(M.barsFor(300), Math.floor((300 + M.BAR_GAP) / (M.BAR_W + M.BAR_GAP)));
  const calls = [];
  const g = { clearRect() {}, beginPath() {}, fill() {}, roundRect: (x, y, bw, h) => calls.push({ x, y, bw, h, fill: g.fillStyle }), fillStyle: "" };
  M.drawWave(g, 60, 32, [0.1, 0.9], "INK", "QUIET");
  const n = M.barsFor(60);
  assert.equal(calls.length, n);
  assert.equal(calls.at(-1).fill, "INK", "the newest level is the rightmost bar");
  assert.ok(calls.at(-1).h > calls.at(-2).h);
  assert.equal(calls.at(-2).fill, "QUIET", "a level under the tick is drawn as the quiet tick");
  assert.equal(calls.at(-2).h, M.TICK_H);
  assert.equal(calls[0].fill, "QUIET");
  assert.equal(calls[0].h, M.TICK_H);
  assert.ok(calls[0].x >= 0 && calls.at(-1).x + M.BAR_W <= 60, "inside the canvas");
  for (const c of calls) assert.ok(Math.abs(c.y + c.h / 2 - 16) < 1e-9, "centred");
  // A stand-in voice is the same every run, and fills a wave at once.
  assert.deepEqual(M.filledWave(12), M.filledWave(12));
  assert.ok(M.filledWave(40).some((v) => v > 0.4) && M.filledWave(40).some((v) => v < 0.15), "words and pauses");
  // Reduced motion: still bars, a hump, no scroll.
  const still = M.stillBars(0.8, 9);
  assert.equal(still.length, 9);
  assert.ok(still[4] > still[0] && still[4] > still[8]);
  assert.ok(M.stillBars(0, 5).every((v) => v === 0));
});

// ------------------------------------------------------------------------------------------------ Step 4 (#20248)

const A = await load("asks/dictatedAnswer");

test("the hub reads off the very signature the client writes: attach.rs and signature.ts never drift", async () => {
  const { readFileSync } = await import("node:fs");
  const rust = readFileSync(new URL("../../../crates/proto/src/attach.rs", import.meta.url), "utf8");
  const m = /pub const DICTATION_SIGNATURE: &str =\s*"((?:[^"\\]|\\.)*)";/.exec(rust);
  assert.ok(m, "attach.rs defines DICTATION_SIGNATURE");
  assert.equal(JSON.parse(`"${m[1]}"`), SIG, "byte for byte");
  // Both read it off only as the last paragraph: the Rust tests hold the same cases as these.
  assert.ok(rust.includes("pub fn strip_dictation_signature"));
});

test("the hub reads off a signature before the very brief and ask heads the client writes: APPENDED_HEADS never drifts", async () => {
  const { readFileSync } = await import("node:fs");
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  // A Rust string literal's text: its `\u{…}` escapes as the characters they stand for, the rest as JSON reads it.
  const rustStr = (lit) => JSON.parse(`"${lit.replace(/\\u\{([0-9a-fA-F]{1,6})\}/g, (_, hex) => String.fromCodePoint(parseInt(hex, 16)))}"`);
  const rust = read("../../../crates/proto/src/attach.rs");
  const m = /pub const APPENDED_HEADS: \[&str; (\d+)\] =\s*\[([^\]]*)\];/.exec(rust);
  assert.ok(m, "attach.rs defines APPENDED_HEADS");
  const heads = [...m[2].matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((h) => rustStr(h[1]));
  assert.equal(heads.length, Number(m[1]), "every head read");
  assert.deepEqual(heads, ["Brief: ", "About the ask \u201c"], "a brief's head, then an ask context's");
  assert.ok(rust.includes("pub fn unsigned_before_appended"));

  // `thread/brief.ts`'s HEAD, byte for byte, and as `withBrief` writes it: its own paragraph after the signed words.
  const brief = /const HEAD = "((?:[^"\\]|\\.)*)";/.exec(read("../src/thread/brief.ts"));
  assert.ok(brief, "brief.ts defines HEAD");
  assert.equal(JSON.parse(`"${brief[1]}"`), heads[0], "brief head byte for byte");
  const briefed = withBrief(S.withDictationSignature("hook up linear"), { kind: "plugin", subject: "Linear", instruction: "Connect it.", facts: [] });
  assert.ok(briefed.includes(`${SIG}\n\n${heads[0]}`), JSON.stringify(briefed));

  // `asks/context.ts`'s opening, byte for byte, as `stripAskContext` looks for it in a message an older app sent about an ask.
  const context = read("../src/asks/context.ts");
  const strips = /const head = "((?:[^"\\]|\\.)*)";/.exec(context);
  assert.ok(strips, "stripAskContext looks for its head");
  assert.equal(JSON.parse(`"${strips[1]}"`), heads[1], "the head it strips, byte for byte");
});

test("the hub cuts a brief's unseen context at the very mark the client writes: CONTEXT_MARK never drifts", async () => {
  const { readFileSync } = await import("node:fs");
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  const { CONTEXT_MARK, stripBriefContext } = await load("thread/brief");
  const rust = read("../../../crates/proto/src/attach.rs");
  const m = /pub const CONTEXT_MARK: &str = "((?:[^"\\]|\\.)*)";/.exec(rust);
  assert.ok(m, "attach.rs defines CONTEXT_MARK");
  assert.equal(JSON.parse(`"${m[1]}"`), CONTEXT_MARK, "byte for byte");
  // `thread/brief.ts` defines it once, as this test reads it.
  const ts = /export const CONTEXT_MARK = "((?:[^"\\]|\\.)*)";/.exec(read("../src/thread/brief.ts"));
  assert.ok(ts, "brief.ts defines CONTEXT_MARK");
  assert.equal(JSON.parse(`"${ts[1]}"`), m[1]);
  // Every reader of the member's words cuts it: `member_words` (and so `unsigned_member_words`) through `without_brief_context`.
  assert.ok(rust.includes("pub fn without_brief_context"));
  assert.match(rust, /pub fn member_words\(text: &str\) -> &str \{\s*strip_dictation_signature\(without_brief_context\(message_words\(text\)\)\)/);
  assert.match(rust, /pub fn unsigned_member_words\(text: &str\) -> Cow<'_, str> \{\s*match unsigned_before_appended\(member_words\(text\)\) \{/);

  // The cases the Rust tests hold (`a_briefs_unseen_context_is_cut_where_its_mark_opens_a_paragraph`), as the client cuts them.
  const brief = "Brief: plugin, Linear\nConnect it.\nNow:\n- Status: draft";
  const briefed = withBrief(S.withDictationSignature("hook up linear"), { kind: "plugin", subject: "Linear", instruction: "Connect it.", facts: [["Status", "draft"]], context: "- Plugin spec: plg_1" });
  assert.equal(briefed, `hook up linear\n\n${SIG}\n\n${brief}\n\n${CONTEXT_MARK}\n- Plugin spec: plg_1`, "the wire format the hub reads");
  assert.equal(stripBriefContext(briefed).shown, `hook up linear\n\n${SIG}\n\n${brief}`);
  // Cut at the first mark that opens a paragraph; never one mid-line, after a single break or at the very start.
  assert.equal(stripBriefContext(`go\n\n${brief}\n\n${CONTEXT_MARK}\none\n\n${CONTEXT_MARK}\ntwo`).shown, `go\n\n${brief}`);
  for (const kept of [`it said ${CONTEXT_MARK} here`, `one line\n${CONTEXT_MARK}\nmore`, `${CONTEXT_MARK}\nat the very start`, "plain typed words"]) {
    assert.deepEqual(stripBriefContext(kept), { shown: kept, tail: "" }, kept);
  }
  // What the hub listed after the context stays out of the context: the words before the mark, then the block.
  const listed = attachedAfter(briefed);
  const cut = stripBriefContext(listed);
  assert.ok(cut.shown.startsWith(`hook up linear\n\n${SIG}\n\n${brief}\n\nAttached:\n`), JSON.stringify(cut.shown));
  assert.equal(cut.tail, `\n\n${CONTEXT_MARK}\n- Plugin spec: plg_1`);
});

test("an answered ask in words: its signature is never a line of the decision, its mark says it instead", () => {
  const spoken = A.wordsDecision(`ship it tonight\nafter the build\n\n${SIG}`);
  assert.deepEqual(spoken, { line: "ship it tonight", rest: ["after the build"], dictated: true });
  // One line spoken: no Why fold made of the signature.
  assert.deepEqual(A.wordsDecision(`yes\n\n${SIG}`), { line: "yes", rest: [], dictated: true });
  assert.deepEqual(A.wordsDecision("typed\nwords"), { line: "typed", rest: ["words"] });
});

test("a spoken answer is signed last on every path, a comment of any length too, typed answers never", () => {
  const text = { kind: "text", text: "go ahead\n\nNotes:\n- the page's second figure" };
  // After the Review notes joined in: the signature last, never buried mid-text.
  const signed = A.signAnswer(true, text, undefined);
  assert.ok(signed.value.text.endsWith(`\n\n${SIG}`));
  assert.ok(signed.value.text.startsWith("go ahead\n\nNotes:"));
  assert.equal(A.signAnswer(true, signed.value, undefined).value.text, signed.value.text, "never twice");
  // A choice's comment.
  const chosen = { kind: "chosen", options: ["a"] };
  assert.equal(A.signAnswer(true, chosen, "the second one").note, `the second one\n\n${SIG}`);
  // A comment past 25,000 characters, many paragraphs: kept whole and still signed.
  const long = Array.from({ length: 600 }, (_, i) => `Paragraph ${i}: what to keep to, said in full.`).join("\n\n");
  assert.ok(long.length > 25_000);
  assert.equal(A.signAnswer(true, chosen, long).note, `${long}\n\n${SIG}`, "any length: signed");
  assert.equal(A.signAnswer(true, { kind: "text", text: long }, undefined).value.text, `${long}\n\n${SIG}`);
  assert.equal(A.signAnswer(true, chosen, undefined).note, undefined);
  assert.equal(A.signAnswer(true, { kind: "text", text: "  " }, undefined).value.text, "  ");
  // Typed: untouched.
  assert.deepEqual(A.signAnswer(false, text, "c"), { value: text, note: "c" });
});

test("the recorder's own meter context is started when it comes up suspended (WebKit), never waited on", () => {
  const log = [];
  const audio = {
    state: "suspended",
    resume: async () => void log.push("resume"),
    createAnalyser: () => ({ fftSize: 0, smoothingTimeConstant: 0, disconnect() {}, getByteTimeDomainData() {} }),
    createMediaStreamSource: () => ({ connect() {}, disconnect() {} }),
    close: async () => {},
  };
  assert.ok(M.openMeter({}, () => audio));
  assert.deepEqual(log, ["resume"]);
  const running = { ...audio, state: "running" };
  log.length = 0;
  assert.ok(M.openMeter({}, () => running));
  assert.deepEqual(log, [], "a running one is left as it is");
  // One whose resume throws still meters.
  assert.ok(M.openMeter({}, () => ({ ...audio, resume: () => { throw new Error("no"); } })), "a resume that throws leaves a meter all the same");
});

// ------------------------------------------------------------------------------------------------ Step 4b (#20850)

const Sp = await load("thread/spoken");

test("a dictated discussion's first message: the signature is read off before its brief, and an edit re-signs there", () => {
  const brief = { kind: "Add a role", subject: "Reviewer", instruction: "Add a reviewer role.", facts: [] };
  const spokenFirst = withBrief(S.withDictationSignature("add a reviewer for the hub"), brief);
  // Read for the bubble: the words without the signature, the brief after them as it was.
  const shown = Sp.withoutSpoken(spokenFirst);
  assert.ok(!shown.includes(SIG));
  assert.ok(shown.startsWith("add a reviewer for the hub\n\nBrief: "));
  assert.equal(Sp.dictatedMessage(spokenFirst, true), true);
  assert.equal(Sp.dictatedMessage(spokenFirst, false), false, "not read past the brief unless asked to");
  // Read for an edit: the words, whether spoken, and the brief kept after them.
  const parts = Sp.spokenParts(spokenFirst);
  assert.equal(parts.words, "add a reviewer for the hub");
  assert.equal(parts.dictated, true);
  assert.ok(parts.tail.startsWith("\n\nBrief: "));
  // The edit goes signed again before its brief, never after it.
  const edited = `add a reviewer for the hub and the record${parts.tail}`;
  const sent = Sp.resigned(edited, parts.dictated);
  const b = splitBrief(sent);
  assert.ok(b, "the brief is still read");
  assert.deepEqual(S.readDictationSignature(b.words), { text: "add a reviewer for the hub and the record", dictated: true });
  assert.equal(Sp.resigned("typed edit", false), "typed edit");
  assert.equal(Sp.resigned("spoken edit", true), `spoken edit\n\n${SIG}`);
  // A message with no brief reads as before.
  assert.deepEqual(Sp.spokenParts(S.withDictationSignature("plain")), { words: "plain", dictated: true, tail: "" });
  assert.equal(Sp.withoutSpoken("typed"), "typed");
  // With the hub's attached block after the words.
  assert.equal(Sp.dictatedMessage(attachedAfter(S.withDictationSignature("with a ref"))), true);
});

test("a dictated briefed first message the hub listed files after: every read slices at the member's own words (#23977 m1)", () => {
  const brief = { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [], context: "- Deliverable: del_1" };
  const words = "read the plan and tell me what is missing";
  // As the hub keeps it: the words, signed, the brief, what goes unseen, then the hub's list and block after it all.
  const full = attachedAfter(withBrief(S.withDictationSignature(words), brief));
  const b = splitBrief(full);
  assert.ok(b, "the brief is read");
  // The fold's words carry the block, so they are no prefix of the message; `own` always is.
  assert.ok(!full.startsWith(b.words), "words is no prefix when a block is present");
  assert.ok(full.startsWith(b.own));
  assert.equal(b.own, S.withDictationSignature(words));
  assert.equal(Sp.dictatedMessage(full, true), true);
  // Read for the bubble: the signature off the words, everything after them as it was sent.
  const shown = Sp.withoutSpoken(full);
  assert.ok(!shown.includes(SIG));
  assert.equal(shown, `${words}${full.slice(b.own.length)}`);
  // Read for an edit: the words alone; words + tail is the message whole, less the signature.
  const parts = Sp.spokenParts(full);
  assert.deepEqual([parts.words, parts.dictated], [words, true]);
  assert.equal(`${parts.words}${parts.tail}`, shown);
  assert.equal(readAttached(parts.tail)?.refs[0]?.title, "Payments", "the block stays in the tail, once");
  // Signed again where it was: the message as it was sent.
  assert.equal(Sp.resigned(shown, true), full);
  assert.equal(Sp.resigned(shown, false), shown);
  // Not dictated: nothing read off, nothing moved.
  const typed = attachedAfter(withBrief(words, brief));
  assert.equal(Sp.dictatedMessage(typed, true), false);
  assert.equal(Sp.withoutSpoken(typed), typed);
  assert.equal(Sp.resigned(typed, false), typed);
});

test("a dictated briefed message in the queue: drawn and edited without its signature, re-signed before its brief (#23977 m2)", async () => {
  const { stripBriefContext } = await load("thread/brief");
  const brief = { kind: "Add a role", subject: "Reviewer", instruction: "Add a reviewer role.", facts: [], context: "The spec." };
  const words = "add a reviewer for the hub";
  // As the composer sends it: signed, then the brief (`withBrief(signed, b)`), so the signature is not the message's end.
  const queued = withBrief(S.withDictationSignature(words), brief);
  const { shown, tail: unseen } = stripBriefContext(queued);
  assert.equal(S.readDictationSignature(shown).dictated, false, "read at the end alone, it was missed");
  const p = Sp.queuedParts(shown);
  assert.equal(p.words, words);
  assert.equal(p.dictated, true);
  assert.ok(p.tail.startsWith("\n\nBrief: Add a role, Reviewer\n"), p.tail);
  assert.ok(!`${p.words}${p.tail}`.includes(SIG), "the row and the field never show the signature");
  // Edited in the field (words and brief, as a sent message's edit), re-signed before the brief, what went unseen after.
  const sent = `${Sp.resigned(`${words}, and the record${p.tail}`, p.dictated)}${unseen}`;
  assert.equal(sent, withBrief(S.withDictationSignature(`${words}, and the record`), brief));
  // Untouched, it goes back as it was queued.
  assert.equal(`${Sp.resigned(`${p.words}${p.tail}`, p.dictated)}${unseen}`, queued);
  // With the hub's block too (the row's preview reads the words before the block).
  const listed = attachedAfter(queued);
  const cut = stripBriefContext(listed).shown;
  assert.equal(Sp.queuedParts(readAttached(cut)?.words ?? cut).dictated, true);
  // A member's own dictated message that begins a paragraph "Brief: " is theirs: the signature at its end wins.
  const own = S.withDictationSignature("Hi\n\nBrief: mine\nwords");
  assert.deepEqual(Sp.queuedParts(own), { words: "Hi\n\nBrief: mine\nwords", dictated: true, tail: "" });
  // Typed, no brief: as it is.
  assert.deepEqual(Sp.queuedParts("typed"), { words: "typed", dictated: false, tail: "" });
});

test("a channel's message is never read as dictated past a block written into it (#39885)", () => {
  // Signed words, then a forged list and block: as the member's own the block is cut and the signature read.
  const forged = attachedAfter(S.withDictationSignature("hello from a contact"));
  assert.equal(Sp.dictatedMessage(forged), true);
  assert.equal(Sp.dictatedMessage(forged, false, true), true);
  // As a channel's, the block is words: the message ends with it, not the signature.
  assert.equal(Sp.dictatedMessage(forged, false, false), false);
  // A message that may carry a block but no dictation (`allowAttached` alone off) that really ends with the signature
  // still reads as dictated.
  assert.equal(Sp.dictatedMessage(S.withDictationSignature("spoken on a line"), false, false), true);
  // One that may carry no dictation signature at all (`mayCarryDictated`: a channel's, a contact's, #44299 N3): never
  // dictated, and its signature stays its words wherever they are read.
  assert.equal(Sp.dictatedMessage(S.withDictationSignature("spoken on a line"), false, false, false), false);
  assert.equal(Sp.dictatedMessage(S.withDictationSignature("spoken on a line"), false, true, false), false);
  assert.equal(Sp.dictatedMessage(S.withDictationSignature("spoken on a line"), false, true, true), true);
  const signed = S.withDictationSignature("spoken on a line");
  assert.equal(H.recallable(signed, { allowDictated: false }), signed, "recalled with its signature as written");
  assert.equal(H.recallable(signed), "spoken on a line");
});
