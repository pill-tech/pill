// Pieces kept on their way (attach/transfer.ts), and the line's flags each caller gives it:
//   - `readKeptPieces` asks the next read as soon as any read is in, not only once the oldest is: a slow answer never
//     holds the rest back (the hub answers reads in any order). What came in is taken in order; a short piece is
//     followed by a read of the rest; `ReadStopped` and a failed read end it, and nothing left on its way is unhandled.
//   - `uploadFile` sends pieces pipelined from the first where the hub said `pipelined_upload`; else the first goes
//     alone, as ever.
//   - Through a relay that agreed 512 KiB fragments (`fragment`) on a binary line: each piece and its command one
//     fragment, eight on their way at first, up to twelve; a 256 KiB or 16 KiB line keeps its numbers.
//   - The app's other uploads and kept reads say which way their line goes, as the composer's do.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const T = await load("attach/transfer");
const KiB = 1024;
const MiB = 1024 * KiB;
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const tick = () => new Promise((r) => setTimeout(r, 0));
async function settle(n = 5) {
  for (let i = 0; i < n; i++) await tick();
}

function bytesOf(n) {
  const b = Buffer.alloc(n);
  for (let i = 0; i < n; i++) b[i] = (i * 31 + 7) & 255;
  return b;
}

/**
 * A kept file of `size` whose reads the test answers (`answer(offset)`, `refuse(offset, error)`): each read noted, the
 * first (the probe) answered at once. `short`: offsets whose answer holds only this many bytes.
 */
function heldReads(size, short = {}) {
  const whole = bytesOf(size);
  const reads = [];
  const read = (args) =>
    new Promise((ok, no) => {
      const r = { offset: args.offset, length: args.length, settled: false };
      const piece = () => {
        const n = Math.min(short[args.offset] ?? args.length, args.length);
        const part = whole.subarray(args.offset, Math.min(size, args.offset + n));
        return { name: "a.bin", media_type: "application/octet-stream", size, offset: args.offset, bytes: new Uint8Array(part), eof: args.offset + part.length >= size };
      };
      r.answer = () => ((r.settled = true), ok(piece()));
      r.refuse = (e) => ((r.settled = true), no(e));
      reads.push(r);
      if (args.offset === 0) r.answer();
    });
  const at = (offset) => reads.find((r) => r.offset === offset && !r.settled);
  return { whole, reads, read, at, pending: () => reads.filter((r) => !r.settled) };
}

test("a read that comes in out of order asks the next at once, while the oldest is still on its way", async () => {
  const P = T.RELAY_READ_BYTES;
  const h = heldReads(8 * P + 5);
  // A narrow relay: two on their way at once.
  const done = T.readKeptPieces(h.read, { attachment: "att_o" }, { relay: true, wide: false });
  await settle();
  assert.deepEqual(h.pending().map((r) => r.offset), [P, 2 * P], "two on their way after the probe");
  // The second is in before the first: a third is asked straight away, the first still on its way.
  h.at(2 * P).answer();
  await settle();
  assert.deepEqual(h.pending().map((r) => r.offset), [P, 3 * P], "the next asked before the oldest is in");
  h.at(3 * P).answer();
  await settle();
  assert.deepEqual(h.pending().map((r) => r.offset), [P, 4 * P]);
  // Never more than two on their way, whatever came in.
  assert.ok(h.pending().length <= T.NARROW_RELAY_READS_AHEAD);
  // The oldest in at last: what came in after it is taken in order, and the rest is read.
  h.at(P).answer();
  let finished = false;
  done.then(
    () => (finished = true),
    () => (finished = true),
  );
  for (let guard = 0; !finished && guard < 200; guard++) {
    await settle();
    for (const r of h.pending().reverse()) r.answer();
  }
  const got = await done;
  assert.equal(got.complete, true);
  assert.ok(Buffer.from(await got.blob.arrayBuffer()).equals(h.whole), "the same bytes, in order");
});

test("what came in early waits for the oldest: never more than twice the reads ahead asked past what is taken", async () => {
  const P = T.RELAY_READ_BYTES;
  const h = heldReads(20 * P);
  const done = T.readKeptPieces(h.read, { attachment: "att_b" }, { relay: true, wide: false });
  await settle();
  // The oldest never comes in: every other one does, as soon as it is asked.
  for (let i = 0; i < 10; i++) {
    for (const r of h.pending()) if (r.offset !== P) r.answer();
    await settle();
  }
  const asked = h.reads.filter((r) => r.offset > 0);
  assert.equal(asked.length, 2 * T.NARROW_RELAY_READS_AHEAD, "the oldest and three in after it; no more");
  h.at(P).answer();
  let finished = false;
  done.then(
    () => (finished = true),
    () => (finished = true),
  );
  for (let guard = 0; !finished && guard < 200; guard++) {
    await settle();
    for (const r of h.pending()) r.answer();
  }
  assert.ok(Buffer.from(await (await done).blob.arrayBuffer()).equals(h.whole));
});

test("straight to the hub (4 MiB pieces): never more than one past the reads ahead held, so a phone holds little", async () => {
  const P = T.CHUNK_BYTES;
  const h = heldReads(8 * P);
  const done = T.readKeptPieces(h.read, { attachment: "att_d" }, { relay: false });
  await settle();
  for (let i = 0; i < 10; i++) {
    for (const r of h.pending()) if (r.offset !== P) r.answer();
    await settle();
  }
  const asked = h.reads.filter((r) => r.offset > 0);
  assert.equal(asked.length, T.READS_AHEAD + 1, "the oldest and the reads ahead past it; no more");
  h.at(P).answer();
  let finished = false;
  done.then(
    () => (finished = true),
    () => (finished = true),
  );
  for (let guard = 0; !finished && guard < 200; guard++) {
    await settle();
    for (const r of h.pending()) r.answer();
  }
  assert.ok(Buffer.from(await (await done).blob.arrayBuffer()).equals(h.whole));
});

test("a piece shorter than asked, in among pieces out of order: the rest read from where it got to, all in order", async () => {
  const P = T.RELAY_READ_BYTES;
  const size = 9 * P + 17;
  // The third piece comes short; the ones after it come in first.
  const h = heldReads(size, { [3 * P]: 1000 });
  const done = T.readKeptPieces(h.read, { attachment: "att_s" }, { relay: true, wide: true });
  let finished = false;
  done.then(
    () => (finished = true),
    () => (finished = true),
  );
  for (let guard = 0; !finished && guard < 400; guard++) {
    await settle(2);
    // The latest first, always.
    h.pending().sort((a, b) => b.offset - a.offset)[0]?.answer();
  }
  const got = await done;
  assert.equal(got.complete, true);
  assert.ok(Buffer.from(await got.blob.arrayBuffer()).equals(h.whole), "the same bytes, in order");
  assert.ok(h.reads.some((r) => r.offset === 3 * P + 1000), "the rest read from where the short piece ended");
});

test("stopped while reads are on their way: ReadStopped, and nothing left on its way goes unhandled", async () => {
  const unhandled = [];
  const note = (e) => unhandled.push(e);
  process.on("unhandledRejection", note);
  try {
    const P = T.RELAY_READ_BYTES;
    const h = heldReads(10 * P);
    let stopped = false;
    const done = T.readKeptPieces(h.read, { attachment: "att_x" }, { relay: true, wide: false, stopped: () => stopped });
    done.catch(() => {});
    await settle();
    assert.equal(h.pending().length, T.NARROW_RELAY_READS_AHEAD);
    stopped = true;
    // One in, out of order: the next would be asked, and is not.
    h.at(2 * P).answer();
    await assert.rejects(done, T.ReadStopped);
    const before = h.reads.length;
    // What was still on its way ends after, one failing: never an unhandled rejection.
    h.at(P).refuse(new Error("line closed"));
    await settle();
    assert.equal(h.reads.length, before, "nothing more asked");
  } finally {
    await settle();
    process.off("unhandledRejection", note);
  }
  assert.deepEqual(unhandled, []);
});

test("a read that fails fails it once every read before it is taken; a later failure is never unhandled", async () => {
  const unhandled = [];
  const note = (e) => unhandled.push(e);
  process.on("unhandledRejection", note);
  try {
    const P = T.RELAY_READ_BYTES;
    const h = heldReads(10 * P);
    const done = T.readKeptPieces(h.read, { attachment: "att_f" }, { relay: true, wide: true });
    let failed = null;
    done.catch((e) => (failed = e));
    await settle();
    // The third fails first, the fourth after it; the first two are still on their way.
    h.at(3 * P).refuse(new Error("third"));
    h.at(4 * P).refuse(new Error("fourth"));
    await settle();
    assert.equal(failed, null, "not before the pieces before it are in");
    h.at(P).answer();
    h.at(2 * P).answer();
    await assert.rejects(done, /third/);
    for (const r of h.pending()) r.refuse(new Error("later"));
  } finally {
    await settle();
    process.off("unhandledRejection", note);
  }
  assert.deepEqual(unhandled, []);
});

/** A hub that keeps pieces, answering each only once the test lets it (`answerAll`). */
function gatedHub() {
  const sent = [];
  const held = [];
  const send = (name, args) =>
    new Promise((ok) => {
      assert.equal(name, "attachment.upload");
      sent.push(args);
      held.push(() => ok(args.upload_id !== undefined && !args.done ? { ok: true, output: { kind: "done" } } : { ok: true, output: { id: "att_p", name: args.name, mime: args.mime } }));
    });
  const answerAll = () => {
    for (const a of held.splice(0)) a();
  };
  return { send, sent, answerAll };
}

async function upGated(opts, size = 4 * T.RELAY_CHUNK_BYTES + 3) {
  const h = gatedHub();
  const done = T.uploadFile(h.send, new Blob([bytesOf(size)]), "p.bin", "application/octet-stream", { relay: true, ...opts });
  await settle(10);
  const early = h.sent.map((a) => a.offset);
  let finished = false;
  done.then(
    () => (finished = true),
    () => (finished = true),
  );
  for (let guard = 0; !finished && guard < 2000; guard++) {
    h.answerAll();
    await tick();
  }
  const kept = await done;
  return { early, kept, sent: h.sent };
}

test("a hub that said pipelined_upload: the first pieces go without waiting for the first's answer", async () => {
  const { early, kept, sent } = await upGated({ pipelined: true });
  assert.equal(kept.id, "att_p");
  assert.deepEqual(early.slice(0, 2), [0, T.RELAY_CHUNK_BYTES], "the first two before any answer");
  assert.equal(early.length, T.RELAY_UPLOAD_PIECES_AHEAD);
  assert.deepEqual(sent.map((a) => a.offset), [0, 1, 2, 3, 4].map((k) => k * T.RELAY_CHUNK_BYTES));
});

test("a hub that did not say so: the first piece alone, as ever", async () => {
  for (const pipelined of [false, undefined, () => false]) {
    const { early, kept } = await upGated(pipelined === undefined ? {} : { pipelined });
    assert.equal(kept.id, "att_p");
    assert.deepEqual(early, [0], `pipelined ${String(pipelined)}`);
  }
});

/**
 * A file of `size` whose pieces read at different speeds: the one at offset 0 takes `slowMs`, every other one a
 * moment. Only what `uploadFile` uses: `size`, `slice`, `arrayBuffer`.
 */
function unevenFile(size, slowMs = 40) {
  const whole = bytesOf(size);
  const part = (start, end) => ({
    size: end - start,
    slice: (a = 0, b = end - start) => part(start + a, Math.min(end, start + b)),
    arrayBuffer: () =>
      new Promise((ok) => setTimeout(() => ok(whole.buffer.slice(whole.byteOffset + start, whole.byteOffset + end)), start === 0 ? slowMs : 1)),
  });
  return { whole, file: part(0, size) };
}

test("pieces read out of order still go to the hub in order: a fast later piece waits for the slow first", async () => {
  const piece = T.pieceBytes(true, true);
  const { whole, file } = unevenFile(2 * piece + 1000);
  const sent = [];
  const send = async (_name, args) => {
    sent.push({ offset: args.offset, bytes: args.data.length, done: args.done });
    return args.done ? { ok: true, output: { id: "att_u", name: args.name, mime: args.mime } } : { ok: true, output: { kind: "done" } };
  };
  const kept = await T.uploadFile(send, file, "u.bin", "application/octet-stream", { relay: true, binary: true, pipelined: true });
  assert.equal(kept.id, "att_u");
  assert.deepEqual(sent.map((s) => s.offset), [0, piece, 2 * piece], "strictly by offset, though the later pieces were read first");
  assert.deepEqual(sent.map((s) => s.bytes), [piece, piece, 1000]);
  assert.equal(sent.at(-1).done, true);
  assert.ok(whole.length === 2 * piece + 1000);
});

/** A hub that answers each piece a moment later, noting how many were on their way at once. */
function timedHub() {
  const sent = [];
  let inFlight = 0;
  let most = 0;
  const send = async (_name, args) => {
    sent.push(args);
    inFlight++;
    most = Math.max(most, inFlight);
    await new Promise((r) => setTimeout(r, 3));
    inFlight--;
    return args.upload_id !== undefined && !args.done ? { ok: true, output: { kind: "done" } } : { ok: true, output: { id: "att_t", name: args.name, mime: args.mime } };
  };
  return { send, sent, most: () => most };
}

test("through a 512 KiB relay on a binary line: a piece and its command one fragment, eight on their way, up to twelve", async () => {
  assert.equal(T.RELAY_UPLOAD_PIECES_AHEAD_512, 8);
  assert.equal(T.RELAY_UPLOAD_PIECES_AHEAD_512_MOST, 12);
  const piece = T.pieceBytes(true, true);
  assert.ok(piece + T.BINARY_ENVELOPE <= 512 * KiB, "one 512 KiB fragment");
  const size = 30 * piece + 11;
  const h = timedHub();
  const kept = await T.uploadFile(h.send, new Blob([bytesOf(size)]), "w.bin", "application/octet-stream", { relay: true, binary: true, pipelined: true, fragment: () => 512 * KiB });
  assert.equal(kept.id, "att_t");
  assert.ok(h.sent.slice(0, -1).every((a) => a.data.length === piece));
  assert.ok(h.most() > T.RELAY_UPLOAD_PIECES_AHEAD_BINARY && h.most() <= T.RELAY_UPLOAD_PIECES_AHEAD_512_MOST, `in flight at most ${h.most()}`);

  // A 256 KiB line, a 16 KiB one, one not known, or base64: the numbers they had.
  for (const [opts, most] of [
    [{ binary: true, fragment: 256 * KiB }, T.RELAY_UPLOAD_PIECES_AHEAD_BINARY],
    [{ binary: true, fragment: 16 * KiB }, T.RELAY_UPLOAD_PIECES_AHEAD_BINARY],
    [{ binary: true }, T.RELAY_UPLOAD_PIECES_AHEAD_BINARY],
    [{ fragment: 512 * KiB }, T.RELAY_UPLOAD_PIECES_AHEAD],
  ]) {
    const o = timedHub();
    await T.uploadFile(o.send, new Blob([bytesOf(12 * T.RELAY_CHUNK_BYTES)]), "o.bin", "application/octet-stream", { relay: true, pipelined: true, ...opts });
    assert.ok(o.most() <= most, `${JSON.stringify(opts)}: in flight at most ${o.most()}`);
    const first = o.sent[0].data;
    assert.equal(typeof first === "string" ? Buffer.from(first, "base64").length : first.length, T.pieceBytes(true, !!opts.binary));
  }
});

test("through a 512 KiB relay on a binary line: reads of one fragment each, eight on their way, up to twelve", async () => {
  assert.equal(T.RELAY_READS_AHEAD_512, 8);
  assert.equal(T.RELAY_READS_AHEAD_512_MOST, 12);
  assert.ok(T.RELAY_READ_BYTES_BINARY + T.BINARY_ENVELOPE <= 512 * KiB, "each answer one 512 KiB fragment");
  const size = 40 * T.RELAY_READ_BYTES_BINARY + 9;
  const whole = bytesOf(size);
  const run = async (opts) => {
    const lengths = [];
    let inFlight = 0;
    let most = 0;
    const read = async (args) => {
      lengths.push(args.length);
      inFlight++;
      most = Math.max(most, inFlight);
      await new Promise((r) => setTimeout(r, 2));
      inFlight--;
      const part = whole.subarray(args.offset, Math.min(size, args.offset + args.length));
      return { size, offset: args.offset, bytes: new Uint8Array(part), eof: args.offset + part.length >= size };
    };
    const got = await T.readKeptPieces(read, { attachment: "att_w" }, { relay: true, ...opts });
    assert.ok(Buffer.from(await got.blob.arrayBuffer()).equals(whole));
    return { lengths, most };
  };
  const widest = await run({ wide: true, binary: true, fragment: 512 * KiB });
  assert.ok(widest.lengths.every((n) => n === T.RELAY_READ_BYTES_BINARY), String(widest.lengths));
  assert.ok(widest.most > T.RELAY_READS_AHEAD_512 && widest.most <= T.RELAY_READS_AHEAD_512_MOST, `at most ${widest.most}`);
  // Said only by its fragment, it is wide all the same.
  const bySize = await run({ binary: () => true, fragment: () => 512 * KiB });
  assert.ok(bySize.lengths.every((n) => n === T.RELAY_READ_BYTES_BINARY));
  // A 256 KiB line: eight; a narrow one: two of 256 KiB; base64 through a 512 KiB one: as a wide one.
  assert.ok((await run({ wide: true, binary: true, fragment: 256 * KiB })).most <= T.RELAY_READS_AHEAD_BINARY);
  const narrow = await run({ wide: false, binary: true, fragment: 16 * KiB });
  assert.ok(narrow.most <= T.NARROW_RELAY_READS_AHEAD && narrow.lengths.every((n) => n === T.RELAY_READ_BYTES));
  const base64 = await run({ wide: true, fragment: 512 * KiB });
  assert.ok(base64.lengths.every((n) => n === T.RELAY_READ_BYTES) && base64.most <= T.RELAY_READS_AHEAD);
});

/** A source as the build reads it: no comments. */
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/.*$/gm, "$1");

test("the app's other uploads say which way their line goes, as the composer's do", () => {
  const asks = code(source("asks/fileUploads.ts"));
  for (const flag of [/relay: mayCrossRelay/, /binary: lineTakesBytes/, /direct: directUpload\(\)/, /pipelined: hubPipelinesUploads/, /slow: isSlowRelay/]) assert.match(asks, flag, `asks: ${flag}`);
  const wiki = code(source("wiki/assetUpload.ts"));
  for (const flag of [/relay: via\.relay/, /binary: via\.binary/, /pipelined: via\.pipelined/, /direct: via\.direct\(\)/, /binary: lineTakesBytes/, /pipelined: hubPipelinesUploads/, /direct: directUpload/, /slow: via\.slow/, /slow: isSlowRelay/]) {
    assert.match(wiki, flag, `wiki: ${flag}`);
  }
  const bridge = code(source("deliverables/hubBridge.ts"));
  const save = bridge.slice(bridge.indexOf("export function deliverableSaveSink"));
  for (const flag of [/relay: mayCrossRelay/, /binary: lineTakesBytes/, /pipelined: hubPipelinesUploads/, /direct: directUpload\(\)/, /slow: isSlowRelay/]) assert.match(save, flag, `save: ${flag}`);
  for (const path of ["thread/uploadSend.ts", "deliverables/notes/noteAttachRegistry.tsx", "chat/InAppChat.tsx"]) {
    for (const flag of [/relay: mayCrossRelay/, /binary: lineTakesBytes/, /pipelined: hubPipelinesUploads/, /fragment: relayFragment/, /slow: isSlowRelay/]) assert.match(code(source(path)), flag, `${path}: ${flag}`);
  }
});

test("kept files an ask shows or downloads are read for the line they are on (readKept: relay, wide, binary)", () => {
  assert.match(code(source("files/threadFile.ts")), /readKeptPieces\([^;]*relay: viaRelay, wide: relayWide, binary: takesBytes/);
  for (const path of ["asks/askMedia.ts", "asks/FileUpload.tsx"]) {
    const text = code(source(path));
    assert.doesNotMatch(text, /readKeptPieces\(/, `${path}: never a read that does not say its line`);
    assert.match(text, /readKept\(null, /, path);
  }
});
