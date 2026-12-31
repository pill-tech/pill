// A file read straight from the hub by plain HTTP when the screen reaches it directly (`files/stream.ts`): a ticket's
// address made only where the line is open straight to the hub (none through a relay, or from a hub that makes none),
// a download the browser saves itself, a video that plays from the hub's address on the hub's own origin (read into a
// `blob:` from another), one made again when its ticket runs out; a thread's file opened in the Deliverable Overlay at
// once, never read here first; and a long text (UTF-8, or UTF-16 by its byte-order mark) shown a window at a time, each
// window cut at a character's edge, Load more up to 4 MiB on screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const ORIGIN = "https://pill.example";
const TICKET = "a".repeat(64);
const enc = new TextEncoder();
/** The hub's answer for a file (`file_stream.rs`): it always says the file's `Content-Disposition`. */
const FILE = { "content-disposition": 'inline; filename="clip.mp4"' };
const hubFile = (body = "") => new Response(body, { status: 200, headers: FILE });

/**
 * The world a test runs in: the line's status (`origin`: the hub's direct address, or none), the hub's reads (`reads`:
 * name to a function of its args), a machine's files (`files`: path to bytes), the page's origin, and `fetch`.
 */
function world({ origin = ORIGIN, page = ORIGIN, reads = {}, files = {}, fetched = () => hubFile() } = {}) {
  const asked = [];
  const opened = [];
  const fetches = [];
  const beside = [];
  const went = [];
  const toasts = [];
  globalThis.location = { origin: page };
  globalThis.fetch = async (url, init = {}) => (fetches.push([init.method ?? "GET", String(url)]), fetched(String(url), init));
  globalThis.__s = {
    the: () => ({
      status: { line: origin ? "open" : "offline", directHttpOrigin: origin },
      row: () => undefined,
      files: async (ask) => {
        asked.push(["file", ask.path, ask.offset, ask.length]);
        const bytes = files[ask.path];
        if (!bytes) return { piece: { error: "No such file or directory" } };
        const part = bytes.subarray(ask.offset, ask.offset + ask.length);
        return { piece: { size: bytes.length, base64: Buffer.from(part).toString("base64") } };
      },
    }),
    read: async (name, args) => {
      asked.push([name, args]);
      const fn = reads[name];
      if (!fn) throw new Error(`unknown read ${name}`);
      return fn(args);
    },
    opened,
    beside,
    went,
    toasts,
  };
  return { asked, opened, fetches, beside };
}

const STUBS = {
  "../sync": "const the = () => globalThis.__s.the(), read = (...a) => globalThis.__s.read(...a);",
  "../deliverables/overlayStore": "const openDeliverableOverlay = (r) => globalThis.__s.opened.push(r);",
  "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
  "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = (bytes, mime) => `data:${mime};n=${bytes.length}`;",
  // What the overlay does not show opens in the Deliverable Surface (DL-2C): in Files, or beside its thread.
  "../route": "const go = (p) => globalThis.__s.went.push(p), place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = (fn) => ((globalThis.__leave ??= []).push(fn), () => {});",
  "../kit/Toast": "const toast = (w) => globalThis.__s.toasts.push(w), dismissToast = (id) => (globalThis.__dismissed ??= []).push(id);",
  "../thread/besideStore": "const openBeside = (t, b) => (globalThis.__s.beside.push([t, b]), true);",
};
const S = await load("files/stream", STUBS);
// Saving by a ticket: `streamSave.ts` (a ticket from `stream.ts`, saved the one way every screen saves, `download.ts`).
const D = await load("files/streamSave", STUBS);
const T = await load("files/threadFile", STUBS);

const ticket = (extra = {}) => ({ "files.stream_ticket": () => ({ url_path: `/files/stream/${TICKET}`, ticket: TICKET, size: 1234, media_type: "video/mp4", name: "clip.mp4", ...extra }) });

// ------------------------------------------------------------------ a ticket's address

test("a ticket's address is made on a direct line, from the hub's own address and the ticket's path", async () => {
  const { asked } = world({ reads: ticket() });
  const got = await S.mintStreamUrl({ kind: "node", node: "nod_1", path: "/srv/clip.mp4", thread: undefined }, "attachment");
  assert.deepEqual(got, { url: `${ORIGIN}/files/stream/${TICKET}`, size: 1234, media_type: "video/mp4", name: "clip.mp4" });
  assert.deepEqual(asked, [["files.stream_ticket", { target: { kind: "node", node: "nod_1", path: "/srv/clip.mp4" }, disposition: "attachment" }]], "nothing empty sent");
});

test("no address through a relay or the local network, from a hub that makes no tickets, or from an answer that is not one", async () => {
  // Through a relay (or end to end on the local network) the engine says no direct address: nothing is asked.
  let { asked } = world({ origin: null, reads: ticket() });
  assert.equal(await S.mintStreamUrl({ kind: "attachment", attachment: "att_1" }), null);
  assert.deepEqual(asked, [], "the hub is not asked");
  // An older hub: the read is refused.
  ({ asked } = world({ reads: {} }));
  assert.equal(await S.mintStreamUrl({ kind: "attachment", attachment: "att_1" }), null);
  assert.equal(asked.length, 1);
  // An answer whose path is not a ticket's.
  for (const url_path of ["/elsewhere", `https://evil.example/files/stream/${TICKET}`, "/files/stream/../x", 7]) {
    world({ reads: ticket({ url_path }) });
    assert.equal(await S.mintStreamUrl({ kind: "attachment", attachment: "att_1" }), null, String(url_path));
  }
  // A status with no line, or nothing that reads as an address.
  world({ origin: "javascript:alert(1)", reads: ticket() });
  assert.equal(S.directOrigin(), null);
});

test("a video plays from the hub's address only on the hub's own origin", () => {
  assert.equal(S.playsFrom("https://hub.tail", "https://hub.tail"), true);
  assert.equal(S.playsFrom("http://127.0.0.1:7777", "http://127.0.0.1:7777"), true);
  assert.equal(S.playsFrom("https://hub.tail", "https://app.pill.link"), false);
  assert.equal(S.playsFrom("http://127.0.0.1:7777", "http://127.0.0.1:5173"), false, "another port is another origin");
  assert.equal(S.playsFrom("https://hub.tail/hub", "https://hub.tail"), true, "a hub under a path is still this origin");
  assert.equal(S.playsFrom(null, "https://hub.tail"), false);
});

// ------------------------------------------------------------------ downloads

test("a download on a direct line is saved by the browser from the hub's address, checked first; else it is the line's", async () => {
  const clicked = [];
  globalThis.document = { createElement: () => ({ click() { clicked.push({ href: this.href, download: this.download, rel: this.rel }); } }) };
  let { asked, fetches } = world({ reads: ticket() });
  assert.equal(await D.streamDownload({ kind: "attachment", attachment: "att_1", thread: "thr_1" }, "clip.mp4"), true);
  assert.deepEqual(asked[0], ["files.stream_ticket", { target: { kind: "attachment", attachment: "att_1", thread: "thr_1" }, disposition: "attachment" }]);
  assert.deepEqual(fetches, [["HEAD", `${ORIGIN}/files/stream/${TICKET}`]]);
  assert.deepEqual(clicked, [{ href: `${ORIGIN}/files/stream/${TICKET}`, download: "clip.mp4", rel: "noopener noreferrer" }]);

  // The address does not answer (a browser that keeps the page from it, a proxy that drops the path): not clicked.
  ({ fetches } = world({ reads: ticket(), fetched: () => new Response("", { status: 404 }) }));
  assert.equal(await D.streamDownload({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), false);
  assert.equal(clicked.length, 1);
  world({ reads: ticket(), fetched: () => Promise.reject(new TypeError("Failed to fetch")) });
  assert.equal(await D.streamDownload({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), false);
  // Through a relay: nothing asked, nothing fetched.
  ({ asked, fetches } = world({ origin: null, reads: ticket() }));
  assert.equal(await D.streamDownload({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), false);
  assert.deepEqual([asked, fetches], [[], []]);
});

test("a server in front of the hub that passes on the line alone answers the path with its own page: never taken for the file", async () => {
  // A proxy or static host with a single-page fallback: 200, its index.html, no Content-Disposition.
  const page = () => new Response("<!doctype html><html></html>", { status: 200, headers: { "content-type": "text/html" } });
  const clicked = [];
  globalThis.document = { createElement: () => ({ click() { clicked.push(this.href); } }) };
  world({ reads: ticket(), fetched: page });
  assert.equal(await S.answers(`${ORIGIN}/files/stream/${TICKET}`), false);
  assert.equal(await D.streamDownload({ kind: "attachment", attachment: "att_1" }, "spec.pdf"), false, "the line saves it instead");
  assert.deepEqual(clicked, []);
  world({ reads: ticket({ media_type: "application/pdf" }), fetched: page });
  assert.equal(await S.streamBlob({ kind: "node", path: "out/spec.pdf" }, "application/pdf"), null, "read over the line instead");
  assert.equal(S.isFileAnswer(hubFile()), true);
  assert.equal(S.isFileAnswer(new Response("", { status: 404, headers: FILE })), false);
});

// ------------------------------------------------------------------ video, pictures, PDFs

test("a thread's video, picture or PDF opens in the Deliverable Overlay at once: nothing is read or fetched here first", async () => {
  for (const [path, page, origin] of [
    ["out/clip.mp4", ORIGIN, ORIGIN],
    ["out/spec.pdf", ORIGIN, ORIGIN],
    // From another origin (the Pages app): the surface reads it (a PDF by range, a video from its address).
    ["out/spec.pdf", "https://app.pill.link", ORIGIN],
    ["out/shot.png", "https://app.pill.link", ORIGIN],
    // With no direct line: the surface reads it over the line itself.
    ["out/clip.mp4", ORIGIN, null],
  ]) {
    const { opened, fetches, asked, beside } = world({ page, origin, reads: ticket({ size: 200 << 20 }), files: { [path]: new Uint8Array(16) } });
    await T.openThreadFile("thr_1", path);
    assert.equal(opened.length, 1, path);
    assert.deepEqual(opened[0].target, { kind: "node", node: null, path, thread: "thr_1" }, path);
    assert.deepEqual(opened[0].noteSink, { kind: "draft", thread: "thr_1", subjectName: path, title: path.split("/").pop() }, "notes on its path, on the thread's draft");
    assert.deepEqual([asked, fetches, beside], [[], [], []], `${path}: never read whole first`);
  }
});

test("a video or a PDF the hub keeps opens in the overlay after its first piece alone: the surface reads the rest", async () => {
  const head = Buffer.alloc(64 * 1024, 1).toString("base64");
  for (const [mime, name, page] of [
    ["video/mp4", "clip.mp4", ORIGIN],
    ["video/mp4", "clip.mp4", "https://app.pill.link"],
    ["application/pdf", "report.pdf", "https://app.pill.link"],
  ]) {
    const { asked, opened, fetches, beside } = world({
      page,
      reads: {
        ...ticket({ size: 50 << 20 }),
        "attachment.file": (args) => ({ bytes_b64: head, media_type: mime, name, size: 50 << 20, offset: args.offset, eof: false }),
      },
    });
    await T.openKeptFile("thr_1", "att_vid", name);
    assert.equal(opened.length, 1, name);
    assert.deepEqual(opened[0].target, { kind: "artifact", attachment: "att_vid", name, mime, thread: "thr_1" });
    assert.equal(asked.filter(([n]) => n === "attachment.file").length, 1, "one probe, nothing more over the line");
    assert.equal(asked.some(([n]) => n === "files.stream_ticket"), false, "its address is the surface's to mint");
    assert.deepEqual([fetches, beside], [[], []]);
  }
});

test("a player whose ticket ran out is given a new address and goes on where it was, playing if it was", async () => {
  const listeners = {};
  const el = {
    currentTime: 93.5,
    paused: false,
    ended: false,
    src: "old",
    played: 0,
    addEventListener: (ev, fn) => (listeners[ev] = fn),
    load() {},
    play() {
      this.played++;
      return Promise.resolve();
    },
  };
  let failed = 0;
  S.rearm(el, async () => "https://pill.example/files/stream/new", () => failed++);
  // A second failure while the first is being mended is let fail.
  S.rearm(el, async () => "x", () => failed++);
  assert.equal(failed, 1);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(el.src, "https://pill.example/files/stream/new");
  el.currentTime = 0;
  listeners.loadedmetadata();
  assert.equal(el.currentTime, 93.5);
  assert.equal(el.played, 1);
  // No way to make it again (a blob:), or none made: `failed`.
  S.rearm({ ...el }, undefined, () => failed++);
  assert.equal(failed, 2);
  const lone = { ...el, addEventListener() {}, load() {} };
  S.rearm(lone, async () => null, () => failed++);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(failed, 3);
  // A way that keeps failing is let fail after a few tries.
  const tired = { currentTime: 1, paused: true, ended: false, addEventListener: (ev, fn) => fn(), load() {}, play: () => Promise.resolve() };
  for (let i = 0; i < 12; i++) {
    S.rearm(tired, async () => "y", () => failed++);
    await new Promise((r) => setTimeout(r, 0));
  }
  assert.equal(failed, 3 + 4);
});

// ------------------------------------------------------------------ a long text, a window at a time

const W = 256 << 10;

/** A file's bytes as a range reader, counting its reads. */
function ranged(bytes) {
  const reads = [];
  const range = async (offset, length) => (reads.push([offset, length]), { bytes: bytes.subarray(offset, offset + length), size: bytes.length });
  return { range, reads };
}

test("a window is cut at a character's edge wherever a two-, three- or four-byte character falls across it", async () => {
  for (const ch of ["é", "中", "😀"]) {
    const n = enc.encode(ch).length;
    for (let shift = 0; shift <= n; shift++) {
      // The character starts `shift` bytes before the window's end: every way it can straddle bytes 262,143-262,145.
      const text = "a".repeat(W - shift) + ch + "b".repeat(100) + ch;
      const bytes = enc.encode(text);
      const { range } = ranged(bytes);
      const first = await S.firstWindow(range);
      assert.ok(first.loaded <= W && first.loaded >= W - 3, `${ch} at ${shift}: ${first.loaded}`);
      assert.equal(enc.encode(first.text).length, first.loaded);
      assert.ok(!first.text.includes("�"), "never a broken character");
      const all = await S.nextWindow(first, range);
      assert.equal(all.text, text, `${ch} at ${shift}`);
      assert.equal(all.loaded, bytes.length);
      assert.equal(S.moreToShow(all), false);
    }
  }
  // A file's own last bytes are kept whole: a cut character at its end is the file's, and not words.
  assert.equal(S.utf8Edge(new Uint8Array([0x61, 0xe4, 0xb8]), true), 3);
  assert.equal(S.utf8Edge(new Uint8Array([0x61, 0xe4, 0xb8]), false), 1);
  assert.equal(S.utf8Edge(new Uint8Array([0x61, 0xe4, 0xb8, 0xad]), false), 4);
  assert.throws(() => S.wordsOf(new Uint8Array([0x61, 0xe4, 0xb8]), 0, 3), S.NotText);
  assert.throws(() => S.wordsOf(new Uint8Array([0xff, 0x00, 0x41]), 0, 3), S.NotText);
});

test("Load more adds a window at a time to the file's very end, past 4 MiB", async () => {
  const line = "2026-12-12T10:00:00Z INFO a line of a long log, with a 🚀 now and then\n";
  const big = enc.encode(line.repeat(Math.ceil((6 << 20) / enc.encode(line).length)));
  const { range, reads } = ranged(big);
  let view = await S.firstWindow(range);
  // Cut after its last whole line: never a line cut in two on screen.
  assert.ok(view.loaded <= W && view.loaded > W - enc.encode(line).length, String(view.loaded));
  assert.ok(view.text.endsWith("\n"));
  assert.equal(view.size, big.length);
  assert.equal(S.moreToShow(view), true);
  let steps = 0;
  while (S.moreToShow(view)) {
    const before = view.loaded;
    view = await S.nextWindow(view, range);
    assert.ok(view.loaded > before, "always further on");
    assert.ok(view.text.endsWith("\n"), "each window ends with its last whole line");
    steps++;
  }
  assert.equal(view.loaded, view.size, "all of it");
  assert.equal(steps, reads.length - 1);
  assert.equal(new TextDecoder().decode(big.subarray(0, view.loaded)), view.text, "byte for byte what was read");
  // Asked again once it is all on screen: nothing read.
  const again = await S.nextWindow(view, range);
  assert.equal(again, view);
  assert.equal(reads.length, steps + 1);
  // A file that shrank meanwhile: ends where it is.
  const shrunk = await S.nextWindow({ text: "x", loaded: 1, size: 10 }, async () => ({ bytes: new Uint8Array(0), size: 1 }));
  assert.deepEqual(shrunk, { text: "x", loaded: 1, size: 1 });
});

test("a window ends after its last line; one with no line end in it (a minified file) at its last character's edge", () => {
  // Lines: the window stops after the last newline in it, and the next one starts with the line that was cut.
  const lines = enc.encode("first line\nsecond line\nthird, cut her");
  const a = S.wordsOf(lines, 0, 1000);
  assert.equal(a.text, "first line\nsecond line\n");
  assert.equal(a.used, 23);
  // The file's own end is kept whole, line end or not.
  assert.equal(S.wordsOf(lines, 0, lines.length).text, "first line\nsecond line\nthird, cut her");
  // No line end at all: at the last character's edge, a split character left for the next window.
  const minified = enc.encode("var a=1;var b='中");
  const b = S.wordsOf(minified.subarray(0, minified.length - 1), 0, 1000);
  assert.equal(b.text, "var a=1;var b='");
  // A byte-order mark is the file's own only at its start: one at a later window's start is a character of the text.
  assert.equal(S.wordsOf(enc.encode("\uFEFFabc\n"), 0, 1000).text, "abc\n");
  assert.equal(S.wordsOf(enc.encode("\uFEFFabc\n"), 4096, 9000).text, "\uFEFFabc\n");
  // Bytes that are not words say how large their file is.
  assert.throws(() => S.wordsOf(new Uint8Array([0xff, 0x0a, 0x41]), 0, 77), (e) => e instanceof S.NotText && e.size === 77);
});

/** `text` in UTF-16, its byte-order mark first. */
const utf16 = (text, be) => {
  const units = Buffer.from("\uFEFF" + text, "utf16le");
  return new Uint8Array(be ? units.swap16() : units);
};

for (const be of [false, true]) {
  const name = be ? "utf-16be" : "utf-16le";

  test(`a large ${name} text is read to its end a window at a time, in the encoding its byte-order mark names`, async () => {
    // U+0A00 and U+000A hold the same two bytes the other way round: only a whole unit is a line end.
    const text = "INFO a line, café 日本語 \u0A00\u0A0A 🚀\r\n".repeat(Math.ceil((5 << 20) / 60));
    const bytes = utf16(text, be);
    assert.ok(bytes.length > 4 << 20);
    const { range } = ranged(bytes);
    let view = await S.firstWindow(range);
    assert.equal(view.encoding, name);
    assert.ok(view.text.startsWith("INFO"), "the mark is not in the text");
    while (S.moreToShow(view)) {
      assert.equal(view.loaded % 2, 0, "on a whole unit");
      assert.ok(view.text.endsWith("\r\n"), "after a whole line");
      const next = await S.nextWindow(view, range);
      assert.ok(next.loaded > view.loaded, "always further on");
      view = next;
    }
    assert.equal(view.loaded, bytes.length);
    assert.ok(view.text === text, "the whole file, every line once");
  });

  test(`a ${name} window with no line end is never cut inside a unit or a surrogate pair`, async () => {
    // The pair starts `shift` units before the window's end (the mark is the first unit).
    for (let shift = 0; shift <= 2; shift++) {
      const text = "a".repeat(W / 2 - 1 - shift) + "🚀" + "b".repeat(100);
      const { range } = ranged(utf16(text, be));
      const first = await S.firstWindow(range);
      assert.equal(first.loaded, shift === 1 ? W - 2 : W);
      const all = await S.nextWindow(first, range);
      assert.ok(all.text === text, `shift ${shift}`);
      assert.equal(S.moreToShow(all), false);
    }
    // A read that ends inside a unit leaves its first byte for the next.
    const odd = S.wordsOf(utf16("abc", be).subarray(0, 7), 0, 100);
    assert.deepEqual([odd.text, odd.used], ["ab", 6]);
    // A mark at a later window's start is a character of the text.
    assert.equal(S.wordsOf(utf16("abc\n", be), 4096, 9000, name).text, "\uFEFFabc\n");
  });

  test(`a stray surrogate or a cut last byte in ${name} shows as U+FFFD; bytes that are not words are refused`, () => {
    const line = "a line of words\n".repeat(400);
    const stray = S.wordsOf(utf16(`${line}\uD83Dx \uFFFD\n`, be), 0, 1 << 20);
    assert.equal(stray.text, `${line}\uFFFDx \uFFFD\n`);
    // The file's own end, one byte short of a unit.
    const whole = utf16(line, be);
    assert.equal(S.wordsOf(whole.subarray(0, whole.length - 1), 0, whole.length - 1).text, `${line.slice(0, -1)}\uFFFD`);
    // Broken and with a NUL unit, or broken all over: not words, whatever its first two bytes.
    assert.throws(() => S.wordsOf(utf16(`${line}\uD83Dx\0\n`, be), 0, 1 << 20), S.NotText);
    assert.throws(() => S.wordsOf(utf16("\uD83Dabcdefghijklmnopqrstuvwxyzabcde".repeat(400), be), 0, 1 << 20), S.NotText);
  });
}

test("a recording plays on past any number of tickets: the count of failures starts over once it plays again", async () => {
  const listeners = {};
  const el = { currentTime: 5, paused: false, ended: false, src: "a", addEventListener: (ev, fn) => (listeners[ev] = fn), load() {}, play: () => Promise.resolve() };
  let failed = 0;
  // Twenty tickets run out over a long recording, each mended and played on: never let fail.
  for (let i = 0; i < 20; i++) {
    S.rearm(el, async () => `https://pill.example/files/stream/${i}`, () => failed++);
    await new Promise((r) => setTimeout(r, 0));
    listeners.loadedmetadata();
    listeners.playing();
  }
  assert.equal(failed, 0);
});

test("a picture or a PDF read from the hub's address stops when it is let go (another file, or closed)", async () => {
  const { fetches } = world({ reads: ticket({ media_type: "application/pdf" }) });
  const stop = new AbortController();
  stop.abort();
  assert.equal(await S.streamBlob({ kind: "node", path: "out/spec.pdf" }, "application/pdf", Infinity, stop.signal), null);
  assert.deepEqual(fetches, [], "nothing fetched once stopped");
  // Stopped while it is read: let go, nothing shown.
  const later = new AbortController();
  world({ reads: ticket({ media_type: "application/pdf" }), fetched: (url, init) => new Promise((_, no) => init.signal.addEventListener("abort", () => no(new DOMException("stopped", "AbortError")))) });
  const reading = S.streamBlob({ kind: "node", path: "out/spec.pdf" }, "application/pdf", Infinity, later.signal);
  setTimeout(() => later.abort(), 5);
  assert.equal(await reading, null);
});
