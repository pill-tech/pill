// A video, a recording or a PDF over pill.link, read by range as it is shown, never whole first (waves/active #31391):
//
//   - `RelayRangeSource` (`files/relayRange.ts`): aligned 510 KiB blocks, kept a while (16, the first always), one read
//     of the line per block whoever waits on it, the next blocks asked ahead of a stream read on, a read let go at once
//     on its signal; AVPlayer's `bytes=0-1` probe and a faststart header cost no read past the first block, and a `moov`
//     at the file's end is one block.
//   - `readWholeBlob` / `readWhole` (`files/threadFile.ts`): a machine's file through a relay on a binary line in 510 KiB
//     pieces as they came (`piece.bytes`), 8 to 12 on their way at once, put back in order, stopped by a signal.
//   - The stream worker (`public/pill-stream-sw.js`): RFC 7233 ranges, 206 / 416 / 200 / HEAD, bytes pulled from the
//     page a part at a time, and a player's cancel let go of at once.
//   - The loopback bridge (`files/relayStream.ts`): the locked framing with the native proxy (`register`, `range`,
//     `[reqId u32 BE][bytes]`, `end`, `error`, `cancel`, `unregister`), paced on `bufferedAmount`.
//   - `hubBridge.ts`: over the line, a deliverable's video gets a stream address and a PDF a range read, both let go
//     with `dropLocalFile`; a download, or a page with neither way, reads the file whole as before.
//   - `PdfAdapter.tsx` opens a PDF read by range through pdf.js's range transport.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const KiB = 1024;
const MiB = 1024 * KiB;
const BLOCK = 510 * KiB;

const R = await load("files/relayRange");

/** A file's bytes, never UTF-8 (`0xff` every seventh). */
function file(n, seed = 3) {
  const b = new Uint8Array(n);
  for (let i = 0; i < n; i++) b[i] = i % 7 === 0 ? 0xff : (i * 31 + seed) & 255;
  return b;
}

/** A backend over `bytes`: each read noted; `hold` keeps answers back until released; `short` cuts a read. */
function backend(bytes, { mime = null, hold = false, short = null, delay = 0 } = {}) {
  const asked = [];
  const held = [];
  const read = async (offset, length) => {
    asked.push([offset, length]);
    if (delay) await new Promise((r) => setTimeout(r, delay));
    if (hold) await new Promise((r) => held.push(r));
    const n = short ? Math.min(length, short(offset, length)) : length;
    return { bytes: bytes.slice(offset, Math.min(bytes.length, offset + n)), size: bytes.length, mime };
  };
  return { read, asked, release: () => held.splice(0).forEach((r) => r()) };
}

test("the block is 510 KiB, one answer in whole relay fragments, as transfer.ts reads kept files", async () => {
  const T = await load("attach/transfer");
  assert.equal(R.RELAY_BLOCK, BLOCK);
  assert.equal(R.RELAY_BLOCK, T.RELAY_READ_BYTES_BINARY);
  assert.equal(R.CACHE_BLOCKS, 16);
  assert.ok(R.LOOKAHEAD >= 4 && R.LOOKAHEAD <= 8);
});

test("probe reads block 0 once: AVPlayer's bytes=0-1 and a faststart header cost no further read", async () => {
  const bytes = file(200 * MiB / 64); // 3.125 MiB
  const b = backend(bytes, { mime: "video/mp4" });
  const s = new R.RelayRangeSource(b.read);
  const [p1, p2] = await Promise.all([s.probe(), s.probe()]);
  assert.equal(p1, p2, "one probe whoever asks");
  assert.deepEqual([p1.size, p1.mime, p1.block0.length], [bytes.length, "video/mp4", BLOCK]);
  assert.deepEqual(b.asked, [[0, BLOCK]]);
  assert.deepEqual(await s.readRange(0, 2), bytes.slice(0, 2), "bytes=0-1");
  assert.deepEqual(await s.readRange(0, 64 * KiB), bytes.slice(0, 64 * KiB), "the header");
  assert.deepEqual(b.asked, [[0, BLOCK]], "no read past the first block");
  assert.equal(s.reads, 1);
});

test("a moov at the end is one block, the last cut to the file; past the end is nothing", async () => {
  const bytes = file(3 * BLOCK + 1000);
  const b = backend(bytes);
  const s = new R.RelayRangeSource(b.read);
  await s.probe();
  const tail = await s.readRange(bytes.length - 800, bytes.length);
  assert.deepEqual(tail, bytes.slice(bytes.length - 800));
  assert.deepEqual(b.asked, [[0, BLOCK], [3 * BLOCK, 1000]], "the last block, its own length");
  assert.equal((await s.readRange(bytes.length, bytes.length + 10)).length, 0);
  assert.deepEqual(await s.readRange(bytes.length - 10, bytes.length + 99), bytes.slice(bytes.length - 10), "clamped to the file");
});

test("a range across blocks is read whole, each block once; blocks wanted at once are read once", async () => {
  const bytes = file(5 * BLOCK);
  const b = backend(bytes, { delay: 2 });
  const s = new R.RelayRangeSource(b.read, { lookahead: 0 });
  await s.probe();
  const [a, c] = await Promise.all([s.readRange(BLOCK - 5, 3 * BLOCK + 5), s.readRange(2 * BLOCK, 2 * BLOCK + 9)]);
  assert.deepEqual(a, bytes.slice(BLOCK - 5, 3 * BLOCK + 5));
  assert.deepEqual(c, bytes.slice(2 * BLOCK, 2 * BLOCK + 9));
  const offsets = b.asked.map(([o]) => o).sort((x, y) => x - y);
  assert.deepEqual(offsets, [0, BLOCK, 2 * BLOCK, 3 * BLOCK], "block 2, wanted twice at once, read once");
});

test("blocks are kept least-lately-used, 16 of them, the first always", async () => {
  const bytes = file(20 * BLOCK);
  const b = backend(bytes);
  const s = new R.RelayRangeSource(b.read, { lookahead: 0 });
  await s.probe();
  for (let i = 1; i < 20; i++) await s.readRange(i * BLOCK, i * BLOCK + 1);
  assert.equal(b.asked.length, 20);
  // Blocks 4..19 are kept (16); 1..3 went.
  await s.readRange(19 * BLOCK, 19 * BLOCK + 1);
  await s.readRange(4 * BLOCK, 4 * BLOCK + 1);
  await s.readRange(0, 1);
  assert.equal(b.asked.length, 20, "kept: no read");
  await s.readRange(BLOCK, BLOCK + 1);
  assert.equal(b.asked.length, 21, "let go: read again");
});

test("a first block read asks nothing ahead (a card's metadata costs one block); reads in order ask more, up to LOOKAHEAD", async () => {
  assert.equal(R.READS_MOST, 6, "two of the hub's eight reads a line left for the chat");
  assert.deepEqual([0, 1, 2, 3, 4, 9].map((n) => R.aheadFor(n)), [0, 2, 4, 6, 6, 6]);
  const bytes = file(40 * BLOCK);
  const b = backend(bytes);
  const s = new R.RelayRangeSource(b.read);
  await s.probe();
  // `preload="metadata"`: bytes=0-1, then bytes=0- of which the player takes one chunk and lets go.
  for await (const _ of s.chunks(0, 2)) void _;
  const it = s.chunks(0, bytes.length);
  assert.deepEqual((await it.next()).value, bytes.slice(0, BLOCK));
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(b.asked, [[0, BLOCK]], "the first block alone: nothing read ahead");
  await it.return(undefined);
  // Played on in order: block 1 asks 2 ahead, block 2 asks 4, block 3 asks 6, as the player takes them.
  const play = s.chunks(BLOCK, bytes.length);
  await play.next();
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(b.asked.slice(1).map(([o]) => o / BLOCK), [1, 2, 3]);
  await play.next();
  await play.next();
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual([...new Set(b.asked.map(([o]) => o / BLOCK))].sort((x, y) => x - y), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
  await play.return(undefined);
});

test("AVPlayer's bounded ranges one after another are in order too: read ahead past each range's end", async () => {
  const bytes = file(20 * BLOCK);
  const b = backend(bytes);
  const s = new R.RelayRangeSource(b.read);
  await s.probe();
  for (let i = 1; i <= 3; i++) await s.readRange(i * BLOCK, (i + 1) * BLOCK).catch(() => undefined);
  // readRange asks nothing ahead (a PDF's parts); a player's ranges do, as chunks.
  for (let i = 4; i <= 6; i++) for await (const _ of s.chunks(i * BLOCK, (i + 1) * BLOCK)) void _;
  await new Promise((r) => setTimeout(r, 5));
  assert.ok(b.asked.some(([o]) => o >= 8 * BLOCK), `ahead of the last range asked: ${b.asked.map(([o]) => o / BLOCK)}`);
});

test("every block a reader waits on is read before any read ahead; a seek lets the waiting reads ahead go at once", async () => {
  const bytes = file(40 * BLOCK);
  const b = backend(bytes, { hold: true });
  const s = new R.RelayRangeSource(b.read, { readsMost: 1 });
  const tick = () => new Promise((r) => setTimeout(r, 0));
  const probing = s.probe();
  await tick();
  b.release();
  await probing;
  const ctl = new AbortController();
  const it = s.chunks(BLOCK, bytes.length, ctl.signal);
  const first = it.next();
  await tick();
  b.release();
  await first;
  // Block 2 follows in order: it runs, and blocks 3 and 4 are asked ahead, waiting their turn.
  const second = it.next();
  await tick();
  assert.deepEqual(s.queued, { demand: 0, ahead: 2 });
  // The player seeks far on: the old stream is let go with its waiting reads ahead, and the sought block goes first.
  ctl.abort();
  await assert.rejects(second, (e) => e.name === "AbortError");
  assert.deepEqual(s.queued, { demand: 0, ahead: 0 }, "let go before they started");
  const seek = s.readRange(30 * BLOCK, 30 * BLOCK + 10);
  await tick();
  assert.deepEqual(s.queued, { demand: 1, ahead: 0 });
  for (let k = 0; k < 3; k++) {
    b.release();
    await tick();
  }
  assert.deepEqual(await seek, bytes.slice(30 * BLOCK, 30 * BLOCK + 10));
  assert.deepEqual(b.asked.map(([o]) => o / BLOCK), [0, 1, 2, 30], "blocks 3 and 4 never read");
});

test("a read ahead still waiting that a reader comes to wait on is put first and never let go with its stream", async () => {
  const bytes = file(12 * BLOCK);
  const b = backend(bytes, { hold: true });
  const s = new R.RelayRangeSource(b.read, { readsMost: 1 });
  const probing = s.probe();
  await new Promise((r) => setTimeout(r, 0));
  b.release();
  await probing;
  const ctl = new AbortController();
  const it = s.chunks(BLOCK, 12 * BLOCK, ctl.signal);
  const first = it.next();
  await new Promise((r) => setTimeout(r, 0));
  b.release();
  await first;
  const second = it.next(); // block 2 (a reader's) running; 3, 4 ahead waiting
  await new Promise((r) => setTimeout(r, 0));
  const three = s.readRange(3 * BLOCK, 3 * BLOCK + 5); // a reader now waits on block 3
  ctl.abort();
  await assert.rejects(second, (e) => e.name === "AbortError");
  for (let k = 0; k < 4; k++) {
    b.release();
    await new Promise((r) => setTimeout(r, 0));
  }
  assert.deepEqual(await three, bytes.slice(3 * BLOCK, 3 * BLOCK + 5), "kept for the reader, never let go");
});

test("a read let go by its signal fails at once; what was asked lands in the cache for the next", async () => {
  const bytes = file(3 * BLOCK);
  const b = backend(bytes, { hold: true });
  const s = new R.RelayRangeSource(b.read, { lookahead: 0 });
  const probing = s.probe();
  await new Promise((r) => setTimeout(r, 0));
  b.release();
  await probing;
  const ctl = new AbortController();
  const reading = s.readRange(BLOCK, BLOCK + 10, ctl.signal);
  await new Promise((r) => setTimeout(r, 0));
  ctl.abort();
  await assert.rejects(reading, (e) => e.name === "AbortError");
  b.release();
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(await s.readRange(BLOCK, BLOCK + 10), bytes.slice(BLOCK, BLOCK + 10));
  assert.equal(b.asked.length, 2, "the block was read once");
  await assert.rejects(s.readRange(0, 1, AbortSignal.abort()), (e) => e.name === "AbortError", "already let go");
});

test("a short answer (text cut at a character's edge) is read on from where it ended", async () => {
  const bytes = file(2 * BLOCK + 7);
  const b = backend(bytes, { short: (offset) => (offset === BLOCK ? 1000 : Infinity) });
  const s = new R.RelayRangeSource(b.read);
  assert.deepEqual(await s.readRange(BLOCK, 2 * BLOCK), bytes.slice(BLOCK, 2 * BLOCK));
  assert.deepEqual(b.asked.filter(([o]) => o >= BLOCK && o < 2 * BLOCK), [[BLOCK, BLOCK], [BLOCK + 1000, BLOCK - 1000]]);
});

test("a file smaller than a block, an empty one, and readAll", async () => {
  const small = file(1234);
  const s = new R.RelayRangeSource(backend(small, { mime: "application/pdf" }).read);
  assert.deepEqual((await s.probe()).size, 1234);
  assert.deepEqual(new Uint8Array(await (await s.readAll()).arrayBuffer()), small);
  assert.equal((await s.readAll()).type, "application/pdf");
  const empty = new R.RelayRangeSource(backend(new Uint8Array(0)).read);
  assert.equal((await empty.probe()).size, 0);
  assert.equal((await empty.readRange(0, 10)).length, 0);
});

test("a closed source reads nothing more; a failed probe is asked again", async () => {
  const s = new R.RelayRangeSource(backend(file(2 * BLOCK)).read);
  await s.probe();
  s.close();
  await assert.rejects(s.readRange(BLOCK, BLOCK + 1), (e) => e.name === "AbortError");
  let n = 0;
  const flaky = new R.RelayRangeSource(async (offset, length) => {
    if (n++ === 0) throw new Error("Studio: did not answer");
    return { bytes: file(10).slice(offset, offset + length), size: 10 };
  });
  await assert.rejects(flaky.probe(), /did not answer/);
  assert.equal((await flaky.probe()).size, 10);
});

test("keptBackend reads attachment.file by offset and length, bytes as they are or base64", async () => {
  const bytes = file(3000);
  const calls = [];
  const read = async (args) => {
    calls.push(args);
    const slice = bytes.slice(args.offset, args.offset + args.length);
    return args.offset === 0 ? { bytes: slice, size: 3000, media_type: "video/mp4" } : { bytes_b64: Buffer.from(slice).toString("base64"), size: 3000 };
  };
  const k = R.keptBackend(read, { attachment: "att_01K", thread: "thr_01T" });
  const a = await k(0, 1000);
  assert.deepEqual([a.bytes, a.size, a.mime], [bytes.slice(0, 1000), 3000, "video/mp4"]);
  assert.deepEqual((await k(1000, 1000)).bytes, bytes.slice(1000, 2000));
  assert.deepEqual(calls, [{ attachment: "att_01K", thread: "thr_01T", offset: 0, length: 1000 }, { attachment: "att_01K", thread: "thr_01T", offset: 1000, length: 1000 }]);
  await assert.rejects(R.keptBackend(async () => ({}), { attachment: "att_01K" })(0, 1), /File unavailable/);
});

test("nodeBackend reads every block after the first on the machine that answered it; a machine's words fail it", async () => {
  const bytes = file(3000);
  const asks = [];
  const files = async (ask) => {
    asks.push(ask);
    if (ask.path === "gone.mp4") return { piece: { error: "No such file" } };
    const slice = bytes.slice(ask.offset, ask.offset + ask.length);
    return { piece: ask.offset === 0 ? { size: 3000, bytes: slice, node: "nod_found" } : { size: 3000, base64: Buffer.from(slice).toString("base64"), node: "nod_found" } };
  };
  const n = R.nodeBackend(files, { path: "out/clip.mp4", thread: "thr_01T" });
  assert.deepEqual((await n(0, 100)).bytes, bytes.slice(0, 100));
  assert.deepEqual((await n(100, 100)).bytes, bytes.slice(100, 200));
  assert.deepEqual(asks, [
    { what: "file", path: "out/clip.mp4", offset: 0, length: 100, thread: "thr_01T" },
    { what: "file", path: "out/clip.mp4", offset: 100, length: 100, thread: "thr_01T", node: "nod_found" },
  ]);
  await assert.rejects(R.nodeBackend(files, { path: "gone.mp4" })(0, 1), /No such file/);
});

// ------------------------------------------------------------------------------------------ threadFile, pipelined

const TF = await load("files/threadFile", {
  "../sync": "const the = () => globalThis.__tf.the(), read = (...a) => globalThis.__tf.read(...a), pairedRelay = () => false, lineTakesBytes = () => globalThis.__tf.binary === true, lineTakesFileBytes = () => globalThis.__tf.binary === true && globalThis.__tf.files !== false;",
  "../review/Review": "const openReview = () => {};",
  "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
  "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = () => 'data:';",
  "../route": "const go = () => {}, place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = () => () => {};",
  "../kit/Toast": "const toast = () => {}, dismissToast = () => {};",
  "../thread/besideStore": "const openBeside = () => {};",
  "./heicDecode": "const decodeHeic = () => null;",
});

/** A machine's file over a relay that agreed 512 KiB fragments, on a binary line; answers in reverse order of asking. */
function machine(bytes, { binary = true, files = true, fragment = 512 * KiB, wide = true, shortAt = null } = {}) {
  const asks = [];
  let inFlight = 0;
  let most = 0;
  globalThis.__tf = {
    binary,
    files,
    the: () => ({
      status: { activeRouteKind: "relay", relayWide: wide, relayFragment: fragment },
      row: () => undefined,
      files: async (ask) => {
        asks.push(ask);
        inFlight++;
        most = Math.max(most, inFlight);
        // Later asks answer first: the pieces must be put back in order.
        await new Promise((r) => setTimeout(r, Math.max(0, 20 - asks.length)));
        inFlight--;
        let n = Math.max(0, Math.min(ask.length, bytes.length - ask.offset));
        if (shortAt !== null && ask.offset === shortAt) n = Math.min(n, 999);
        const slice = bytes.slice(ask.offset, ask.offset + n);
        return { piece: binary && files ? { size: bytes.length, bytes: slice, node: "nod_01A" } : { size: bytes.length, base64: Buffer.from(slice).toString("base64"), node: "nod_01A" } };
      },
    }),
    read: async () => ({}),
  };
  return { asks, most: () => most };
}

test("through a 512 KiB relay on a binary line: 510 KiB pieces as they came, 8 to 12 on their way, in order", async () => {
  assert.equal(TF.RELAY_PIECE_BYTES, BLOCK);
  const bytes = file(40 * BLOCK + 99);
  const m = machine(bytes);
  const got = await TF.readWholeBlob(null, "/a/clip.mp4", { node: "nod_01A" });
  assert.equal(got.size, bytes.length);
  assert.deepEqual(new Uint8Array(await got.blob.arrayBuffer()), bytes);
  assert.ok(m.asks.every((a) => a.length <= BLOCK), "510 KiB a piece");
  assert.equal(m.asks.length, 41);
  assert.ok(m.most() >= 8 && m.most() <= 12, `pipelined: ${m.most()} at once`);
  const whole = await TF.readWhole(null, "/a/clip.mp4", 64 * MiB, "nod_01A");
  assert.deepEqual(whole.data, bytes);
});

test("a hub that said binary_bytes alone (no binary_files) sends pieces in base64: read 256 KiB a piece, as before", async () => {
  const bytes = file(2 * MiB);
  const m = machine(bytes, { files: false });
  const got = await TF.readWholeBlob(null, "/a/clip.mp4", { node: "nod_01A" });
  assert.deepEqual(new Uint8Array(await got.blob.arrayBuffer()), bytes);
  assert.ok(m.asks.every((a) => a.length === 256 * KiB), String(m.asks.map((a) => a.length)));
});

test("a short piece is read on from where it ended; the reads after it are let go", async () => {
  const bytes = file(6 * BLOCK);
  machine(bytes, { shortAt: 2 * BLOCK });
  const got = await TF.readWholeBlob(null, "/a/clip.mp4", { node: "nod_01A" });
  assert.deepEqual(new Uint8Array(await got.blob.arrayBuffer()), bytes);
});

test("an older line (base64) through a narrow relay reads 256 KiB pieces as before", async () => {
  const bytes = file(MiB);
  const m = machine(bytes, { binary: false, fragment: 0, wide: false });
  const got = await TF.readWholeBlob(null, "/a/clip.mp4", { node: "nod_01A" });
  assert.deepEqual(new Uint8Array(await got.blob.arrayBuffer()), bytes);
  assert.ok(m.asks.every((a) => a.length === 256 * KiB), String(m.asks.map((a) => a.length)));
  assert.ok(m.most() <= 2, "two ahead on a narrow relay");
});

test("readWholeBlob stops at once on its signal", async () => {
  machine(file(30 * BLOCK));
  const ctl = new AbortController();
  const reading = TF.readWholeBlob(null, "/a/clip.mp4", { node: "nod_01A", signal: ctl.signal });
  setTimeout(() => ctl.abort(), 5);
  await assert.rejects(reading, (e) => e.name === "ReadStopped" || e.constructor.name === "ReadStopped");
  await assert.rejects(TF.readWholeBlob(null, "/a/clip.mp4", { node: "nod_01A", signal: AbortSignal.abort() }));
});

// ------------------------------------------------------------------------------------------ the stream worker

/** Runs `public/pill-stream-sw.js` with a `self` of its own: its handlers and its tested helpers. */
function worker(clientsList) {
  const handlers = {};
  const exported = {};
  const self = {
    __pillStreamTest: exported,
    location: { origin: "https://app.pill.link" },
    addEventListener: (type, fn) => (handlers[type] = fn),
    skipWaiting: () => {},
    clients: {
      claim: () => Promise.resolve(),
      get: async (id) => clientsList.find((c) => c.id === id) ?? null,
      matchAll: async () => clientsList,
    },
  };
  const code = readFileSync(resolve(HERE, "../public/pill-stream-sw.js"), "utf8");
  new Function("self", "clients", code)(self, self.clients);
  return { handlers, ...exported };
}

/** A page that holds one stream, answering the worker as `answerWorker` does. */
const RS = await load("files/relayStream");
function page(id, streamId, source, size, mime) {
  const lookup = (s) => (s === streamId ? { source, size, mime } : undefined);
  return { id, postMessage: (data, ports) => RS.answerWorker(data, ports?.[0], lookup) };
}

test("the worker reads Range as RFC 7233 says: closed, open, suffix, 0-1, past the end", () => {
  const { parseRange } = worker([]);
  const size = 1000;
  assert.deepEqual(parseRange("bytes=0-1", size), { start: 0, end: 1 });
  assert.deepEqual(parseRange("bytes=100-199", size), { start: 100, end: 199 });
  assert.deepEqual(parseRange("bytes=900-", size), { start: 900, end: 999 });
  assert.deepEqual(parseRange("bytes=-100", size), { start: 900, end: 999 });
  assert.deepEqual(parseRange("bytes=-5000", size), { start: 0, end: 999 });
  assert.deepEqual(parseRange("bytes=990-5000", size), { start: 990, end: 999 }, "clamped to the file");
  assert.equal(parseRange("bytes=1000-", size), "unsatisfiable");
  assert.equal(parseRange("bytes=-0", size), "unsatisfiable");
  assert.equal(parseRange("bytes=0-", 0), "unsatisfiable");
  assert.equal(parseRange(null, size), null, "no Range: whole");
  assert.equal(parseRange("items=0-1", size), null, "not bytes: whole");
  assert.equal(parseRange("bytes=5-3", size), null, "not understood: whole");
  assert.equal(parseRange("bytes=0-1,5-9", size), null, "several ranges: whole");
});

test("the worker answers 206 by Range, 200 whole, HEAD with no body, 416 past the end, 404 for no stream", async () => {
  const bytes = file(3 * BLOCK + 17);
  const streamId = "0123456789abcdef0123456789abcdef";
  const source = new R.RelayRangeSource(backend(bytes, { mime: "video/mp4" }).read);
  await source.probe();
  const w = worker([page("c1", streamId, source, bytes.length, "video/mp4")]);
  const req = (method, range, id = streamId) => ({ method, url: `https://app.pill.link/__pill_stream/${id}`, headers: new Headers(range ? { range } : {}) });

  const probe = await w.answer(req("GET", "bytes=0-1"), "c1");
  assert.equal(probe.status, 206);
  assert.equal(probe.headers.get("content-range"), `bytes 0-1/${bytes.length}`);
  assert.equal(probe.headers.get("content-length"), "2");
  assert.equal(probe.headers.get("accept-ranges"), "bytes");
  assert.equal(probe.headers.get("content-type"), "video/mp4");
  assert.equal(probe.headers.get("cache-control"), "no-store");
  assert.deepEqual(new Uint8Array(await probe.arrayBuffer()), bytes.slice(0, 2));

  const moov = await w.answer(req("GET", "bytes=-1000"), "c1");
  assert.deepEqual(new Uint8Array(await moov.arrayBuffer()), bytes.slice(bytes.length - 1000), "the moov at the end");

  const across = await w.answer(req("GET", `bytes=${BLOCK - 3}-${2 * BLOCK + 3}`), "c1");
  assert.deepEqual(new Uint8Array(await across.arrayBuffer()), bytes.slice(BLOCK - 3, 2 * BLOCK + 4));

  const whole = await w.answer(req("GET", null), "");
  assert.equal(whole.status, 200, "no client named: the windows are asked");
  assert.equal((await whole.arrayBuffer()).byteLength, bytes.length);

  const head = await w.answer(req("HEAD", null), "c1");
  assert.equal(head.status, 200);
  assert.equal(head.headers.get("content-length"), String(bytes.length));
  assert.equal(head.body, null);

  const past = await w.answer(req("GET", `bytes=${bytes.length}-`), "c1");
  assert.equal(past.status, 416);
  assert.equal(past.headers.get("content-range"), `bytes */${bytes.length}`);

  assert.equal((await w.answer(req("GET", null, "ffffffffffffffffffffffffffffffff"), "c1")).status, 404);
  assert.equal((await w.answer(req("GET", null, "../etc"), "c1")).status, 404);
});

test("the worker hands the player's cancel to the page, which stops reading at once", async () => {
  const bytes = file(30 * BLOCK);
  const streamId = "fedcba9876543210fedcba9876543210";
  const b = backend(bytes, { delay: 3 });
  const source = new R.RelayRangeSource(b.read, { lookahead: 2 });
  await source.probe();
  const w = worker([page("c1", streamId, source, bytes.length, "video/mp4")]);
  const res = await w.answer({ method: "GET", url: `https://app.pill.link/__pill_stream/${streamId}`, headers: new Headers({ range: "bytes=0-" }) }, "c1");
  assert.equal(res.status, 206);
  const reader = res.body.getReader();
  const first = await reader.read();
  assert.deepEqual(first.value, bytes.slice(0, BLOCK));
  await reader.cancel();
  await new Promise((r) => setTimeout(r, 40));
  const asked = b.asked.length;
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(b.asked.length, asked, "nothing more read once let go");
  assert.ok(asked <= 1 + 3, `only the blocks ahead were asked (${asked})`);
});

test("the worker passes every other request by, and answers only its own path on its own origin", () => {
  const w = worker([]);
  const seen = [];
  const ev = (url, method = "GET") => ({ request: { url, method }, clientId: "c1", respondWith: (r) => seen.push([url, r]) });
  w.handlers.fetch(ev("https://app.pill.link/assets/index.js"));
  w.handlers.fetch(ev("https://app.pill.link/"));
  w.handlers.fetch(ev("https://evil.example/__pill_stream/0123456789abcdef0123456789abcdef"));
  w.handlers.fetch(ev("https://app.pill.link/__pill_stream/0123456789abcdef0123456789abcdef", "POST"));
  assert.deepEqual(seen, []);
  w.handlers.fetch(ev("https://app.pill.link/__pill_stream/0123456789abcdef0123456789abcdef"));
  assert.equal(seen.length, 1);
});

// ------------------------------------------------------------------------------------------ the loopback bridge

class FakeSocket {
  constructor(url) {
    this.url = url;
    this.readyState = 0;
    this.bufferedAmount = 0;
    this.sent = [];
    FakeSocket.last = this;
    setTimeout(() => {
      this.readyState = 1;
      this.onopen?.({});
    }, 0);
  }
  send(data) {
    this.sent.push(typeof data === "string" ? JSON.parse(data) : new Uint8Array(data));
  }
  close() {
    this.readyState = 3;
    this.onclose?.({});
  }
  /** The native side says something. */
  say(msg) {
    this.onmessage?.({ data: JSON.stringify(msg) });
  }
}

const INFO = { port: 49152, token: "a".repeat(64) };

test("the shell's mediaProxyInfo is taken only as a loopback port and a hex token; an older shell gives none", async () => {
  assert.deepEqual(RS.proxyInfoOf({ port: 49152, token: "ab".repeat(32) }), { port: 49152, token: "ab".repeat(32) });
  assert.deepEqual(RS.proxyInfoOf({ port: "49152", token: "ab".repeat(32) }), { port: 49152, token: "ab".repeat(32) });
  for (const bad of [null, {}, { port: 0, token: "ab".repeat(32) }, { port: 70000, token: "ab".repeat(32) }, { port: 1.5, token: "ab".repeat(32) }, { port: 1, token: "not hex!" }, { port: 1, token: "ab" }]) assert.equal(RS.proxyInfoOf(bad), null, JSON.stringify(bad));
  const cap = (impl) => ({ Capacitor: { isNativePlatform: () => true, registerPlugin: () => ({ mediaProxyInfo: impl }) } });
  assert.deepEqual(await RS.mediaProxyInfo(cap(async () => INFO)), INFO);
  assert.equal(await RS.mediaProxyInfo(cap(async () => Promise.reject(Object.assign(new Error("not implemented"), { code: "UNIMPLEMENTED" })))), null, "an older app shell");
  assert.deepEqual(await RS.mediaProxyInfo({ __TAURI_INTERNALS__: { invoke: async (cmd) => (cmd === "media_proxy_info" ? INFO : null) } }), INFO, "the desktop app");
  assert.equal(await RS.mediaProxyInfo({}), null, "a browser");
});

test("the bridge registers a stream, answers a range in [reqId u32 BE][bytes] frames, then end; cancel stops it", async () => {
  const bytes = file(3 * BLOCK + 5);
  const source = new R.RelayRangeSource(backend(bytes, { mime: "video/mp4" }).read);
  await source.probe();
  const streamId = RS.newStreamId();
  assert.match(streamId, /^[0-9a-f]{32}$/);
  const registered = { source, size: bytes.length, mime: "video/mp4" };
  const bridge = new RS.LoopbackBridge(INFO, (url) => new FakeSocket(url), (id) => (id === streamId ? registered : undefined));
  await bridge.open();
  const ws = FakeSocket.last;
  assert.equal(ws.url, `ws://127.0.0.1:49152/bridge?t=${"a".repeat(64)}`);
  bridge.register(streamId);
  assert.deepEqual(ws.sent.shift(), { op: "register", streamId, size: bytes.length, mime: "video/mp4" });
  assert.equal(bridge.streamUrl(streamId), `http://127.0.0.1:49152/m/${streamId}?t=${"a".repeat(64)}`);

  // AVPlayer's probe: 2 bytes, inclusive end.
  await bridge.serve(7, streamId, 0, 1);
  const frame = ws.sent.shift();
  assert.equal(new DataView(frame.buffer).getUint32(0), 7, "reqId, big-endian");
  assert.deepEqual(frame.subarray(4), bytes.slice(0, 2));
  assert.deepEqual(ws.sent.shift(), { op: "end", reqId: 7 });

  // A range across blocks: frames of at most FRAME_BYTES, in order, all of it.
  await bridge.serve(0xfffffffe, streamId, BLOCK - 10, 2 * BLOCK + 9);
  const frames = ws.sent.splice(0);
  assert.deepEqual(frames.pop(), { op: "end", reqId: 0xfffffffe });
  assert.ok(frames.every((f) => f.length - 4 <= RS.FRAME_BYTES && new DataView(f.buffer).getUint32(0) === 0xfffffffe));
  const body = Buffer.concat(frames.map((f) => f.subarray(4)));
  assert.deepEqual(new Uint8Array(body), bytes.slice(BLOCK - 10, 2 * BLOCK + 10));

  // A stream not registered: an error before any byte, with its status.
  await bridge.serve(9, "0".repeat(32), 0, 1);
  assert.deepEqual(ws.sent.shift(), { op: "error", reqId: 9, status: 404, message: "no such stream" });

  // Paced on bufferedAmount; a cancel while it waits sends nothing more, not even end.
  ws.bufferedAmount = 8 * MiB;
  ws.say({ op: "range", reqId: 11, streamId, start: 0, end: bytes.length - 1 });
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(ws.sent.length, 0, "nothing sent while the socket holds 8 MiB");
  ws.say({ op: "cancel", reqId: 11 });
  ws.bufferedAmount = 0;
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(ws.sent.length, 0, "cancelled: no frame, no end");

  bridge.unregister(streamId);
  assert.deepEqual(ws.sent.shift(), { op: "unregister", streamId });
  assert.equal(ws.readyState, 3, "no stream left: the bridge closes");
});

test("a bridge that drops asks the shell again: the same port reopens and registers again; a new port retires it", async () => {
  const source = new R.RelayRangeSource(backend(file(BLOCK)).read);
  await source.probe();
  const streamId = RS.newStreamId();
  const lookup = () => ({ source, size: BLOCK, mime: "video/mp4" });
  // The listener came back where it was (a brief drop).
  let now = INFO;
  const same = new RS.LoopbackBridge(INFO, (url) => new FakeSocket(url), lookup, async () => now);
  await same.open();
  same.register(streamId);
  const first = FakeSocket.last;
  first.close();
  await new Promise((r) => setTimeout(r, 450));
  assert.notEqual(FakeSocket.last, first, "opened again");
  assert.deepEqual(FakeSocket.last.sent, [{ op: "register", streamId, size: BLOCK, mime: "video/mp4" }], "its streams registered again");
  assert.equal(same.isClosed, false);
  // iOS tore the listener down on suspend: it is back on a new port, the same token.
  now = { port: INFO.port + 1, token: INFO.token };
  const before = FakeSocket.last;
  before.close();
  await new Promise((r) => setTimeout(r, 450));
  assert.equal(FakeSocket.last, before, "never the old port again");
  assert.equal(same.isClosed, true, "retired: the next mint opens a bridge to the new port");
});

test("a read that fails says error: 502 with the bytes sent so far kept", async () => {
  const streamId = RS.newStreamId();
  let n = 0;
  const source = new R.RelayRangeSource(async (offset, length) => {
    if (n++ > 0) throw new Error("Studio is offline");
    return { bytes: file(BLOCK), size: 3 * BLOCK };
  });
  await source.probe();
  const bridge = new RS.LoopbackBridge(INFO, (url) => new FakeSocket(url), () => ({ source, size: 3 * BLOCK, mime: "video/mp4" }));
  await bridge.open();
  bridge.register(streamId);
  const ws = FakeSocket.last;
  ws.sent.length = 0;
  await bridge.serve(3, streamId, 0, 3 * BLOCK - 1);
  const last = ws.sent.pop();
  assert.deepEqual(last, { op: "error", reqId: 3, status: 502, message: "The file could not be read" });
  assert.ok(ws.sent.length >= 1, "the first block's frames went before it");
  bridge.close();
});

test("openRelayStream: the proxy first, else the worker, else none (and nothing read); close lets go", async () => {
  const bytes = file(2 * BLOCK);
  const make = () => {
    const b = backend(bytes, { mime: "video/mp4" });
    return { b, source: new R.RelayRangeSource(b.read) };
  };
  const bridge = new RS.LoopbackBridge(INFO, (url) => new FakeSocket(url));
  let s = make();
  const viaProxy = await RS.openRelayStream(s.source, { mime: "video/mp4", ways: { proxy: async () => INFO, bridge: async () => (await bridge.open(), bridge), worker: async () => true, origin: () => "https://app.pill.link" } });
  assert.equal(viaProxy.kind, "loopback");
  assert.match(viaProxy.url, /^http:\/\/127\.0\.0\.1:49152\/m\/[0-9a-f]{32}\?t=a{64}$/);
  assert.deepEqual(s.b.asked, [[0, BLOCK]], "block 0 read before the address is given");
  assert.deepEqual(FakeSocket.last.sent.at(-1), { op: "register", streamId: /\/m\/([0-9a-f]{32})\?/.exec(viaProxy.url)[1], size: bytes.length, mime: "video/mp4" });
  assert.equal(RS.openStreams(), 1);
  viaProxy.close();
  assert.equal(RS.openStreams(), 0);
  assert.equal(s.source.isClosed, true);

  s = make();
  const viaWorker = await RS.openRelayStream(s.source, { ways: { proxy: async () => null, worker: async () => true, origin: () => "https://app.pill.link" } });
  assert.equal(viaWorker.kind, "sw");
  assert.match(viaWorker.url, /^https:\/\/app\.pill\.link\/__pill_stream\/[0-9a-f]{32}$/);
  viaWorker.close();

  s = make();
  const none = await RS.openRelayStream(s.source, { ways: { proxy: async () => null, worker: async () => false, origin: () => "https://app.pill.link" } });
  assert.equal(none, null);
  assert.deepEqual(s.b.asked, [], "neither way: nothing read, the caller reads it whole");
  assert.equal(s.source.isClosed, true);
  assert.equal(RS.openStreams(), 0);
});

test("a proxy that does not answer where it was: the shell is asked again and the bridge opened there (#31391 B#6)", async () => {
  const s = new R.RelayRangeSource(backend(file(BLOCK)).read);
  const asked = [];
  let tries = 0;
  const moved = { port: INFO.port + 7, token: INFO.token };
  const stream = await RS.openRelayStream(s, {
    ways: {
      proxy: async () => (asked.push(1), asked.length === 1 ? INFO : moved),
      bridge: async (info) => {
        tries++;
        if (info.port === INFO.port) throw new Error("connection refused");
        const b = new RS.LoopbackBridge(info, (url) => new FakeSocket(url));
        await b.open();
        return b;
      },
      worker: async () => false,
      origin: () => null,
    },
  });
  assert.equal(stream.kind, "loopback");
  assert.match(stream.url, new RegExp(`^http://127\\.0\\.0\\.1:${moved.port}/m/`));
  assert.deepEqual([asked.length, tries], [2, 2]);
  stream.close();
});

test("the last stream let go while another's first block is read never closes the bridge under it", async () => {
  const b = new RS.LoopbackBridge(INFO, (url) => new FakeSocket(url));
  await b.open();
  const one = new R.RelayRangeSource(backend(file(BLOCK)).read);
  const first = await RS.openRelayStream(one, { ways: { proxy: async () => INFO, bridge: async () => b } });
  const slow = backend(file(BLOCK), { hold: true });
  const opening = RS.openRelayStream(new R.RelayRangeSource(slow.read), { ways: { proxy: async () => INFO, bridge: async () => b } });
  await new Promise((r) => setTimeout(r, 0));
  first.close(); // the only registered stream goes while the second probes
  assert.equal(b.isClosed, false, "held open for the stream on its way");
  slow.release();
  const second = await opening;
  assert.equal(second.kind, "loopback");
  assert.equal(b.isClosed, false);
  assert.deepEqual(FakeSocket.last.sent.at(-1).op, "register");
  second.close();
  assert.equal(b.isClosed, true, "closed once none is left or on its way");
});

test("a bridge that drops while a stream's first block is read opens again and registers it there (#32211 M1)", async () => {
  const b = new RS.LoopbackBridge(INFO, (url) => new FakeSocket(url), undefined, async () => INFO);
  await b.open();
  const dropped = FakeSocket.last;
  const slow = backend(file(BLOCK), { mime: "video/mp4", hold: true });
  const opening = RS.openRelayStream(new R.RelayRangeSource(slow.read), { ways: { proxy: async () => INFO, bridge: async () => b } });
  await new Promise((r) => setTimeout(r, 0));
  dropped.close(); // no stream registered yet: only the one on its way
  slow.release();
  const stream = await opening;
  assert.equal(stream.kind, "loopback");
  await new Promise((r) => setTimeout(r, 450));
  assert.notEqual(FakeSocket.last, dropped, "opened again for the stream on its way");
  const streamId = /\/m\/([0-9a-f]{32})\?/.exec(stream.url)[1];
  assert.deepEqual(FakeSocket.last.sent, [{ op: "register", streamId, size: BLOCK, mime: "video/mp4" }], "registered on the new socket");
  assert.equal(b.isClosed, false);
  stream.close();
  assert.equal(b.isClosed, true);
});

test("a port that takes the connection but never upgrades it fails the open in time; the stream goes by the worker (#32211 M2)", async () => {
  const stale = [];
  // Takes the connection, never opens: a fake without its own open.
  const make = (url) => {
    const ws = Object.create(FakeSocket.prototype);
    Object.assign(ws, { url, readyState: 0, bufferedAmount: 0, sent: [] });
    stale.push(ws);
    return ws;
  };
  const lone = new RS.LoopbackBridge(INFO, make);
  const t0 = Date.now();
  await assert.rejects(lone.open(), /did not answer/);
  const took = Date.now() - t0;
  assert.ok(took >= RS.BRIDGE_OPEN_MOST - 50 && took < RS.BRIDGE_OPEN_MOST + 1000, `failed after ${took} ms`);
  assert.equal(stale[0].readyState, 3, "the stale socket let go");
  assert.equal(stale[0].onopen, null, "a late upgrade is never taken");
  assert.equal(lone.isClosed, false, "nothing on it: no reopen tries, the next open starts over");

  const s = new R.RelayRangeSource(backend(file(BLOCK)).read);
  const stream = await RS.openRelayStream(s, {
    ways: {
      proxy: async () => INFO,
      bridge: async (info) => {
        const b = new RS.LoopbackBridge(info, make);
        await b.open();
        return b;
      },
      worker: async () => true,
      origin: () => "https://app.pill.link",
    },
  });
  assert.equal(stream.kind, "sw", "P2-1's retry, then the worker");
  assert.equal(stale.length, 3);
  assert.ok(stale.every((ws) => ws.readyState === 3));
  stream.close();
});

test("the page that asked is given time to say what a stream is while busy with its first load (#32211 M3)", async () => {
  const bytes = file(1000);
  const streamId = "0123456789abcdef0123456789abcdef";
  const source = new R.RelayRangeSource(backend(bytes, { mime: "video/mp4" }).read);
  await source.probe();
  const busy = page("c1", streamId, source, bytes.length, "video/mp4");
  const post = busy.postMessage;
  busy.postMessage = (data, ports) => (data.op === "meta" ? setTimeout(() => post(data, ports), 3000) : post(data, ports));
  const w = worker([busy]);
  const res = await w.answer({ method: "GET", url: `https://app.pill.link/__pill_stream/${streamId}`, headers: new Headers({ range: "bytes=0-1" }) }, "c1");
  assert.equal(res.status, 206, "answered late, never a 404 the player cannot re-mint");
  // Read to its end: an unread body holds the worker's port (and the test's process) open.
  assert.deepEqual(new Uint8Array(await res.arrayBuffer()), bytes.slice(0, 2));
  const code = readFileSync(resolve(HERE, "../public/pill-stream-sw.js"), "utf8");
  const first = Number(/const META_FIRST_MOST = (\d+);/.exec(code)[1]);
  const others = Number(/const META_OTHERS_MOST = (\d+);/.exec(code)[1]);
  assert.ok(first >= 5000 && first <= 6000, `META_FIRST_MOST ${first}`);
  assert.equal(others, 3000);
});

test("the worker's answers are sandboxed as a page; a page it runs but does not control asks to be claimed", async () => {
  const bytes = file(1000);
  const streamId = "abcdefabcdefabcdefabcdefabcdefab";
  const source = new R.RelayRangeSource(backend(bytes).read);
  await source.probe();
  const w = worker([page("c1", streamId, source, bytes.length, "audio/mpeg")]);
  const res = await w.answer({ method: "GET", url: `https://app.pill.link/__pill_stream/${streamId}`, headers: new Headers({ range: "bytes=0-9" }) }, "c1");
  assert.equal(res.headers.get("content-security-policy"), "sandbox");
  await res.arrayBuffer();
  let claimed = null;
  w.handlers.message({ data: { pillStream: 1, op: "claim" }, waitUntil: (p) => (claimed = p) });
  assert.ok(claimed instanceof Promise, "clients.claim() waited on");
  claimed = null;
  w.handlers.message({ data: { op: "claim" }, waitUntil: (p) => (claimed = p) });
  assert.equal(claimed, null, "only the app's own ask");
  const rs = readFileSync(resolve(HERE, "../src/files/relayStream.ts"), "utf8");
  assert.match(rs, /reg\?\.active\?\.postMessage\(\{ pillStream: 1, op: "claim" \}\);/);
  assert.match(rs, /sw\.removeEventListener\?\.\("controllerchange"/);
});

// ------------------------------------------------------------------------------------------ hubBridge

const SVG_MOST = 2 * MiB;
const [HB, LB, OFFERED] = await loadMany(["deliverables/hubBridge", "deliverables/localBytes", "deliverables/archive/offered"], {
  "../sync":
    "const read = (...a) => globalThis.__hb.read(...a); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => globalThis.__hb.status; const the = () => ({ files: (ask) => globalThis.__hb.files(ask) }); const link = () => 0; const lineTakesBytes = () => true; const mayCrossRelay = () => true; const isSlowRelay = () => globalThis.__hb.slow === true;",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload')); class ReadStopped extends Error { constructor() { super('Stopped reading'); this.name = 'ReadStopped'; } }",
  "../files/threadFile":
    "const readKept = async (thread, attachment) => (globalThis.__hb.calls.push(['kept', thread, attachment]), { blob: new Blob(['kept']) }); const readWholeBlob = async (thread, path, opts) => (globalThis.__hb.calls.push(['whole', thread, path]), { blob: new Blob(['node']) });",
  "../md/imageRef": `const SVG_MOST = ${SVG_MOST};`,
});

function hubWorld(bytes) {
  const asks = [];
  globalThis.__hb = {
    calls: [],
    status: { activeRouteKind: "relay", sync: { viaRelay: true } },
    read: async (name, args) => {
      if (name === "files.stream_ticket") throw new Error("no ticket through a relay");
      asks.push([name, args.offset, args.length]);
      return { bytes: bytes.slice(args.offset, args.offset + args.length), size: bytes.length, media_type: "application/pdf" };
    },
    files: async (ask) => {
      asks.push(["file", ask.offset, ask.length]);
      return { piece: { size: bytes.length, bytes: bytes.slice(ask.offset, ask.offset + ask.length), node: "nod_01A" } };
    },
  };
  return asks;
}

test("a deliverable read by range asks 126 KiB blocks on a slow line through a relay, 510 KiB on any other", async () => {
  for (const [slow, block] of [[true, 126 * 1024], [false, BLOCK]]) {
    const asks = hubWorld(file(3 * BLOCK));
    globalThis.__hb.slow = slow;
    const range = HB.rangeSourceOf({ kind: "kept", attachment: "att_1", thread: null }, "application/pdf");
    await range.probe();
    range.close();
    assert.deepEqual(asks, [["attachment.file", 0, block]]);
  }
});

test("over pill.link a deliverable's video plays from a stream address after one block; let go, it unregisters", async () => {
  const bytes = file(200 * BLOCK);
  const asks = hubWorld(bytes);
  globalThis.__TAURI_INTERNALS__ = { invoke: async (cmd) => (cmd === "media_proxy_info" ? INFO : null) };
  globalThis.WebSocket = FakeSocket;
  try {
    const d = { id: "del_01A", name: "presentation.mp4", media_type: "video/mp4", thread: "thr_01T", head_revision: "rev_02", source: { kind: "node", node: "nod_01A", path: "/out/presentation.mp4" } };
    const a = await HB.fileAddressOf(d, { id: "rev_02", content_ref: { kind: "node_snapshot", node: "nod_01A", path: "/out/presentation.mp4" } });
    assert.match(a.url, /^http:\/\/127\.0\.0\.1:49152\/m\/[0-9a-f]{32}\?t=/);
    assert.deepEqual([a.local, a.stream], [true, true]);
    assert.deepEqual(asks, [["file", 0, BLOCK]], "one 510 KiB block of a 100 MiB file, nothing whole");
    assert.deepEqual(globalThis.__hb.calls, []);
    assert.equal(LB.isHeldStream(a.url), true);
    assert.ok(LB.localRangeOf(a.url), "its source held with it, for the page's own readers");
    const ws = FakeSocket.last;
    LB.dropLocalFile(a.url);
    assert.equal(LB.isHeldStream(a.url), false);
    assert.deepEqual(ws.sent.find((m) => m.op === "unregister")?.op, "unregister", "let go with the view");
  } finally {
    delete globalThis.__TAURI_INTERNALS__;
    delete globalThis.WebSocket;
  }
});

test("over pill.link a kept PDF is a range read pdf.js opens part by part; its download is read whole", async () => {
  const bytes = file(4 * BLOCK);
  const asks = hubWorld(bytes);
  const a = await HB.keptFileAddress("att_01K", "thr_01T", "deck.pdf", { mediaType: "application/pdf" });
  assert.match(a.url, /^local:range-\d+$/);
  assert.equal(a.stream, true);
  const range = LB.localRangeOf(a.url);
  assert.deepEqual(await range.readRange(3 * BLOCK + 1, 3 * BLOCK + 11), bytes.slice(3 * BLOCK + 1, 3 * BLOCK + 11));
  assert.deepEqual(asks.map(([n, o]) => [n, o]), [["attachment.file", 0], ["attachment.file", 3 * BLOCK]]);
  LB.dropLocalFile(a.url);
  assert.equal(LB.localRangeOf(a.url), null);
  const save = await HB.keptFileAddress("att_01K", "thr_01T", "deck.pdf", { mediaType: "application/pdf" }, "attachment");
  assert.match(save.url, /^blob:/);
  assert.deepEqual(globalThis.__hb.calls, [["kept", "thr_01T", "att_01K"]]);
});

test("over pill.link an archive is a range read: a zip's first block says it can be read, a card and a tar ask for nothing", async () => {
  const off = OFFERED.archivesOfferedBy(() => true);
  try {
    const bytes = file(80 * BLOCK);
    let asks = hubWorld(bytes);
    const a = await HB.keptFileAddress("att_01K", "thr_01T", "kit.zip", { mediaType: "application/zip" });
    assert.match(a.url, /^local:range-\d+$/);
    assert.equal(asks.length, 1, "one block of 40 MiB");
    LB.dropLocalFile(a.url);
    asks = hubWorld(bytes);
    for (const [name, opts] of [["kit.zip", { card: true }], ["kit.tar.gz", {}], ["kit.tgz", { card: true }]]) {
      const b = await HB.keptFileAddress("att_01K", "thr_01T", name, { mediaType: "application/octet-stream", ...opts });
      assert.match(b.url, /^local:range-\d+$/, name);
      assert.deepEqual(asks, [], name);
      // A card (a Library tile) never reads one whole past what any card's is over the line; opened, it has its own bound.
      if (opts.card) assert.deepEqual(await LB.readHeldBounded(b.url, 1 << 30, new AbortController().signal), { s: "big", size: bytes.length }, name);
      asks.length = 0;
      LB.dropLocalFile(b.url);
    }
    const save = await HB.keptFileAddress("att_01K", "thr_01T", "kit.zip", { mediaType: "application/zip" }, "attachment");
    assert.match(save.url, /^blob:/, "its download is read whole");
    for (const name of ["a.docx", "a.apk", "a.jar", "dump.gz"]) assert.equal(HB.rangeKindOf("application/zip", { name }), null, name);
    assert.equal(HB.rangeKindOf("application/zip", { name: "Launch kit" }), "archive");
  } finally {
    off();
  }
  assert.equal(HB.rangeKindOf("application/zip", { name: "kit.zip" }), null, "a hub that does not offer them: read as before");
});

test("with no proxy and no stream worker, a video is read whole as before; anything else is never ranged", async () => {
  const asks = hubWorld(file(3 * BLOCK));
  const v = await HB.nodeFileAddress("nod_01A", "/a/clip.mp4", null, { mediaType: "video/mp4" });
  assert.match(v.url, /^blob:/);
  assert.deepEqual(asks, [], "nothing read by range");
  const doc = await HB.nodeFileAddress("nod_01A", "/a/notes.docx", null, { mediaType: "application/vnd.openxmlformats-officedocument.wordprocessingml.document" });
  assert.match(doc.url, /^blob:/);
  assert.deepEqual(HB.rangeKindOf("audio/mpeg"), "media");
  assert.deepEqual(HB.rangeKindOf("application/x-pdf"), "pdf");
  assert.deepEqual(HB.rangeKindOf("image/png"), null);
});

test("DeliverableView mints with the record's type and never saves a stream's address as bytes", () => {
  const src = readFileSync(resolve(HERE, "../src/deliverables/DeliverableView.tsx"), "utf8");
  assert.match(src, /const opts = \{ \.\.\.following, mediaType: r\.media_type \?\? null \};/);
  assert.match(src, /if \(v\?\.address\.local && !v\.address\.stream\) return saveHeld\(v\.address\.url\);/);
});

test("PdfAdapter opens a range read through pdf.js's range transport, its first block as the initial data", () => {
  const src = readFileSync(resolve(HERE, "../src/deliverables/adapters/PdfAdapter.tsx"), "utf8");
  assert.match(src, /const ranged = localRangeOf\(url\);\s*if \(ranged\) \{/);
  assert.match(src, /range: rangeTransport\(p, heldRangeReader\(ranged, ctl\), size, block0\.slice\(\),/);
  assert.match(src, /read: \(begin: number, end: number\) => range\.readRange\(begin, end, ctl\.signal\)/);
  assert.match(src, /heldReads\?\.abort\(\);/, "let go with the document");
  assert.match(src, /signal: AbortSignal = wholeReads\.signal\)[\s\S]*?const held = await readHeldPdfBytes\(url, signal\);\s*if \(held\) return held;/, "Compare and Edit read it whole only then (size-guarded, #40215), let go with the view");
  assert.match(src, /onCleanup\(\(\) => wholeReads\.abort\(\)\);/);
});

test("the stream worker is served never stored, on app.pill.link as on the hub", () => {
  const headers = readFileSync(resolve(HERE, "../public/_headers"), "utf8");
  assert.match(headers, /\n\/pill-stream-sw\.js\n  Cache-Control: no-store, no-cache, must-revalidate\n  Pragma: no-cache\n/);
});

test("a recording's waveform reads a held stream's source, never fetching its token-bearing address", async () => {
  const bytes = file(3 * BLOCK);
  const s = new R.RelayRangeSource(backend(bytes).read);
  const url = "http://127.0.0.1:49152/m/" + "e".repeat(32) + "?t=" + "a".repeat(64);
  let closed = 0;
  LB.holdLocalStream(url, () => closed++, s);
  const realFetch = globalThis.fetch;
  globalThis.fetch = () => {
    throw new Error("never fetched");
  };
  try {
    const ok = await LB.readHeldBounded(url, 8 * MiB, new AbortController().signal);
    assert.equal(ok.s, "ok");
    assert.deepEqual(ok.bytes, bytes);
    assert.deepEqual(await LB.readHeldBounded(url, BLOCK, new AbortController().signal), { s: "big", size: bytes.length });
    assert.equal(await LB.readHeldBounded("https://hub.tail/files/stream/abc", 1, new AbortController().signal), null, "not held: the caller fetches");
  } finally {
    globalThis.fetch = realFetch;
  }
  LB.dropLocalFile(url);
  assert.equal(closed, 1);
  assert.equal(LB.localRangeOf(url), null, "both let go");
  const shared = readFileSync(resolve(HERE, "../src/deliverables/adapters/shared.tsx"), "utf8");
  assert.match(shared, /const held = await readHeldBounded\(url, most, signal, onProgress\);\s*if \(held\) return held;\s*const res = await fetch\(/);
});
