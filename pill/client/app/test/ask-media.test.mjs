// Media an ask shows (`asks/askMedia.ts`), read while the hub's line is down: read again once the line opens again
// (its `link()` count goes up), as a project icon is; what already shows is not read again. Shared by the views that
// show it at once, kept a while (bounded by bytes) once none does, held for Review while it shows it, and typed as the
// asker said when its name has no ending. Read a few at a time, the ones near the screen first; one scrolled away
// before its turn is never read; one that could not be read is read again when asked to.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

// The browser's Solid, so effects run (Node's export is the server build).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const stubs = {
  "solid-js": `import { createEffect, createSignal, onCleanup, untrack } from ${JSON.stringify(SOLID)};`,
  "../pictures": "const { awaitPicture, detectPictureMediaType, loadPicture, pictureInMemory, picturesOnline } = globalThis.__askMedia;",
  "../sync": "const { link, read } = globalThis.__askMedia;",
  "../files/threadFile": "const { readKept, readWhole, readWholeBlob, nodeFor, extOf, PICTURE, MEDIA, safeMediaType, KEPT_PROBE } = globalThis.__askMedia;",
  "../md/imageRef": "const { SVG, SVG_MOST, blobUrl, dropUrl, fileUrl, pictureType } = globalThis.__askMedia;",
};
// The app's own tables of types and endings, so `mimeOf` is tried on what it reads in the app.
const links = await load("files/fileLinks");

const tick = () => new Promise((r) => setTimeout(r, 0));
async function settle(n = 20) {
  for (let i = 0; i < n; i++) {
    solid.flush();
    await tick();
  }
}
async function until(check, what, ms = 5000) {
  const end = Date.now() + ms;
  for (;;) {
    solid.flush();
    if (check()) return;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await tick();
  }
}

/** A client whose line is down until `reconnect()`: every read fails until then. */
async function client() {
  const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
  // What the status says of the line, tracked as the app's is (`picturesOnline`).
  const [online, setOnline] = solid.createSignal(false, { ownedWrite: true });
  let up = false;
  const calls = { picture: 0, file: 0, made: 0, dropped: 0, mimes: [], keptReads: [], reads: [], probes: [], fileMimes: [] };
  // What the hub answers a read (`attachment.picture`) with, when a test says: else it fails, as on a line that is down.
  let onRead = null;
  // The bytes each kept file (`attachment.file`) holds, by its id.
  const kept = {};
  // The kept files `attachment.picture` does not serve (an SVG, an AVIF with no preview, one past its most).
  const noPicture = new Set();
  // How many bytes each file read holds, by its path (1 MiB unless said).
  const sizes = {};
  // The bytes an SVG read whole (`readWhole`) holds, by its path (three bytes unless said).
  const files = {};
  globalThis.__askMedia = {
    link,
    // A test's own answers first; else `attachment.picture` for a kept raster picture while the line is up (never one
    // it does not serve, `noPicture`); anything else refused.
    read: async (name, args) => {
      calls.reads.push([name, args]);
      if (onRead) return onRead(name, args);
      if (name === "attachment.picture" && noPicture.has(args?.attachment)) throw new Error("no picture is kept under that id");
      if (up && name === "attachment.picture" && kept[args?.attachment]) {
        const entry = kept[args.attachment];
        return { bytes_b64: Buffer.from(entry instanceof Uint8Array ? entry : entry.bytes).toString("base64") };
      }
      throw new Error("Not available.");
    },
    loadPicture: async () => {
      calls.picture++;
      return up ? "data:image/png;base64,AA" : null;
    },
    detectPictureMediaType: () => null,
    awaitPicture: () => () => {},
    pictureInMemory: () => null,
    picturesOnline: online,
    readWhole: async (_thread, path, most) => {
      calls.file++;
      calls.most = most;
      if (!up) throw new Error("Not available.");
      return { data: files[path] ?? new Uint8Array([1, 2, 3]) };
    },
    // Anything but an SVG is read into a Blob, never a second copy of it in the page.
    readWholeBlob: async (_thread, path, opts) => {
      calls.file++;
      calls.most = opts?.most;
      if (!up) throw new Error("Not available.");
      return { blob: { size: sizes[path] ?? 1 << 20, type: "" }, size: sizes[path] ?? 1 << 20 };
    },
    nodeFor: () => null,
    extOf: links.extOf,
    PICTURE: links.PICTURE,
    MEDIA: links.MEDIA,
    safeMediaType: links.safeMediaType,
    KEPT_PROBE: 64 * 1024,
    SVG: "image/svg+xml",
    SVG_MOST: 1024,
    dropUrl: () => void calls.dropped++,
    fileUrl: (bytes, mime) => (calls.fileMimes.push(mime), mime === "image/svg+xml" ? `data:image/svg+xml;n=${++calls.made};base64,${Buffer.from(bytes).toString("base64")}` : `blob:test-${++calls.made}`),
    blobUrl: (_blob, mime) => (calls.mimes.push(mime), `blob:test-${++calls.made}`),
    // As `md/imageRef.ts` tells an attachment's type: by its bytes, and never an SVG.
    pictureType: (ref, bytes) => (ref.kind === "att" && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47 ? "image/png" : null),
    // `readKept` (`files/threadFile.ts`): `readKeptPieces` sized and paced for the line it is on.
    // A kept file is its bytes, or `{ bytes, mime }` (the type the hub tells by them). As `readKeptPieces`: a first piece
    // of `probeLength` bytes, and the rest only when `more` (asked once that piece is not all of it) wants it.
    readKept: async (thread, attachment, opts = {}) => {
      calls.keptReads.push(attachment);
      calls.probes.push({ thread, probe: opts.probeLength ?? null });
      if (!up) throw new Error("Not available.");
      const entry = kept[attachment];
      if (!entry) throw new Error("Not available.");
      // The hub's own words when it refuses (`{ throws }`), as `readKeptPieces` passes them on.
      if (entry.throws) throw new Error(entry.throws);
      const bytes = entry instanceof Uint8Array ? entry : entry.bytes;
      const head = { mime: entry.mime ?? "application/octet-stream", name: "", size: "size" in entry ? entry.size : bytes.length };
      const probe = opts.probeLength ?? Infinity;
      if (bytes.length > probe && opts.more && !opts.more(head)) return { ...head, blob: new Blob([bytes.slice(0, probe)], { type: head.mime }), complete: false };
      return { ...head, blob: new Blob([bytes], { type: head.mime }), complete: true };
    },
  };
  const mod = await load("asks/askMedia", stubs);
  const reconnect = () => {
    up = true;
    setOnline(true);
    setLink((n) => n + 1);
  };
  // The line is back, and nobody has said so yet (its `link()` count is as it was).
  const upQuietly = () => void (up = true);
  const mount = (src, most, opts = {}) => {
    let media;
    const dispose = solid.createRoot((d) => {
      media = mod.useAskMedia(() => (opts.drawn?.(), "thread" in opts ? opts.thread : "thr_test"), () => src, () => ("kind" in opts ? opts.kind : "image"), () => most, () => opts.type ?? null);
      return d;
    });
    return { media, dispose };
  };
  // Nothing kept from an earlier test: each starts with none held.
  mod.flushAskMedia();
  return { mod, calls, sizes, files, kept, noPicture, reconnect, upQuietly, bump: () => setLink((n) => n + 1), mount, answer: (fn) => void (onRead = fn) };
}

test("a kept picture missed while the line was down is read again once it opens", async () => {
  const c = await client();
  const shown = c.mount(`sha256:${"ab".repeat(32)}`);
  // Nothing from the cache, and no line to ask on: said so in a row's two words, never as if the picture were gone.
  await until(() => shown.media.why() === "Source offline", "not read while down");
  assert.equal(shown.media.url(), null);
  assert.equal(c.calls.picture, 1);
  c.reconnect();
  await until(() => shown.media.url() === "data:image/png;base64,AA", "read once the line opened");
  assert.equal(shown.media.why(), "");
  assert.equal(c.calls.picture, 2);
  c.bump();
  await settle();
  assert.equal(c.calls.picture, 2, "what shows is not read again");
  shown.dispose();
});

// An SVG in the thread's folder is read whole into its own `data:` address (`md/imageRef.ts`), never a Blob held for it:
// the overlay's bytes are read back from that address when it is opened, typed as an SVG.
test("an SVG in the thread's folder keeps its bytes as its data: address, read back typed when opened", async () => {
  const c = await client();
  const SVG_TEXT = '<svg xmlns="http://www.w3.org/2000/svg"><rect width="4" height="4"/></svg>';
  c.files["shots/logo.svg"] = new TextEncoder().encode(SVG_TEXT);
  c.reconnect();
  const shown = c.mount("shots/logo.svg");
  await until(() => !!shown.media.url(), "the SVG, read whole");
  assert.match(shown.media.url(), /^data:image\/svg\+xml/, "an SVG never a blob: address");
  assert.ok(!c.calls.mimes.includes("image/svg+xml"), "no SVG ever given a blob: address");
  assert.equal(c.calls.fileMimes.at(-1), "image/svg+xml");
  const bytes = c.mod.askMediaBytes(shown.media.url());
  assert.ok(bytes, "its bytes there for the overlay");
  assert.equal(bytes.type, "image/svg+xml");
  assert.deepEqual(new Uint8Array(await bytes.arrayBuffer()), new TextEncoder().encode(SVG_TEXT), "the exact bytes read");
  assert.notEqual(c.mod.askMediaBytes(shown.media.url()), bytes, "made anew on each open, never held");
  shown.dispose();
  c.mod.flushAskMedia();
  assert.equal(c.mod.askMediaBytes(shown.media.url()), null, "gone once let go");
});

test("a file in the thread's folder missed while the line was down is read again once it opens, and kept", async () => {
  const c = await client();
  const shown = c.mount("shots/hero.png");
  await until(() => shown.media.why() === "Preview unavailable", "refused while down");
  assert.equal(c.calls.file, 1);
  c.reconnect();
  await until(() => shown.media.url() === "blob:test-1", "read once the line opened");
  assert.equal(c.mod.heldUrls(), 1);
  c.bump();
  await settle();
  assert.equal(c.calls.file, 2, "what shows is not read again");
  assert.equal(shown.media.url(), "blob:test-1", "and its address is kept");
  shown.dispose();
  await settle();
  assert.equal(c.calls.dropped, 0, "kept a while once nothing shows it");
  assert.deepEqual(c.mod.keptMedia(), { count: 1, bytes: 1 << 20 });
  c.mod.flushAskMedia();
  assert.equal(c.calls.dropped, 1, "let go once no longer kept");
  assert.equal(c.mod.heldUrls(), 0);
});

// B66: an ask's card and its full reading show the same picture at once. One read, one address, shared: kept while
// either shows it, let go once neither does; read with the most the view asks for.
test("two views of one file share one read and one address, let go once neither shows it", async () => {
  const c = await client();
  c.reconnect();
  const card = c.mount("shots/hero.png", 12 << 20);
  const full = c.mount("shots/hero.png", 12 << 20);
  await until(() => card.media.url() === "blob:test-1" && full.media.url() === "blob:test-1", "both show it");
  assert.equal(c.calls.file, 1, "read once");
  assert.equal(c.calls.most, 12 << 20, "with the most asked for");
  assert.equal(c.mod.heldUrls(), 1);
  card.dispose();
  await settle();
  assert.equal(c.calls.dropped, 0, "kept while the full reading shows it");
  assert.equal(full.media.url(), "blob:test-1");
  full.dispose();
  await settle();
  assert.equal(c.calls.dropped, 0, "kept a while once neither does");
  // Shown again soon (a card drawn again): the same address, not read again.
  const back = c.mount("shots/hero.png", 12 << 20);
  await until(() => back.media.url() === "blob:test-1", "shown again from what was kept");
  assert.equal(c.calls.file, 1);
  assert.deepEqual(c.mod.keptMedia(), { count: 0, bytes: 0 }, "shown, so no longer only kept");
  back.dispose();
  await settle();
  c.mod.flushAskMedia();
  assert.equal(c.calls.dropped, 1, "let go once no longer kept");
  assert.equal(c.mod.heldUrls(), 0);
  // Shown again later: read anew, never an address let go.
  const again = c.mount("shots/hero.png", 12 << 20);
  await until(() => again.media.url() === "blob:test-2", "read again");
  assert.equal(c.calls.file, 2);
  again.dispose();
  await settle();
  c.mod.flushAskMedia();
  assert.equal(c.mod.heldUrls(), 0);
});

test("a view gone before its read ends leaves nothing held", async () => {
  const c = await client();
  c.reconnect();
  const gone = c.mount("shots/slow.png");
  solid.flush();
  assert.equal(c.calls.file, 1, "asked for");
  gone.dispose();
  await settle();
  assert.equal(c.calls.file, 1);
  assert.equal(c.calls.made, 1);
  assert.deepEqual(c.mod.keptMedia(), { count: 1, bytes: 1 << 20 }, "kept once read, as anything no view shows");
  c.mod.flushAskMedia();
  assert.equal(c.calls.dropped, 1);
  assert.equal(c.mod.heldUrls(), 0);
});

test("what is kept is bounded by bytes: the oldest kept goes first, and one larger than the bound is never kept", async () => {
  const c = await client();
  c.reconnect();
  for (const p of ["a.png", "b.png", "c.png"]) c.sizes[p] = 10 << 20;
  c.sizes["huge.mp4"] = 30 << 20;
  for (const p of ["a.png", "b.png", "c.png"]) {
    const v = c.mount(p, 12 << 20);
    await until(() => !!v.media.url(), `${p} shown`);
    v.dispose();
    await settle();
  }
  assert.equal(c.mod.KEEP_MOST, 24 << 20);
  assert.deepEqual(c.mod.keptMedia(), { count: 2, bytes: 20 << 20 }, "a.png went first");
  assert.equal(c.calls.dropped, 1);
  const a = c.mount("a.png", 12 << 20);
  await until(() => !!a.media.url(), "a.png read again");
  assert.equal(c.calls.file, 4, "the one let go is read again");
  a.dispose();
  await settle();
  const b = c.mount("c.png", 12 << 20);
  await until(() => !!b.media.url(), "c.png shown");
  assert.equal(c.calls.file, 4, "one still kept is not");
  b.dispose();
  await settle();
  const huge = c.mount("huge.mp4", undefined, { kind: "video" });
  await until(() => !!huge.media.url(), "a long clip shown");
  assert.equal(c.calls.most, 32 << 20, "read for no more than 32 MiB");
  const dropped = c.calls.dropped;
  huge.dispose();
  await settle();
  assert.equal(c.calls.dropped, dropped + 1, "too large to keep: let go at once");
  c.mod.flushAskMedia();
  assert.equal(c.mod.heldUrls(), 0);
});

// Step 4 (M3): Review shows what a view shows from the same address. Held for Review, it is never let go under it,
// however the view that opened it is drawn again; given back once Review closes.
test("an address held for Review outlives the view that opened it, and is given back once Review closes", async () => {
  const c = await client();
  c.reconnect();
  const v = c.mount("out/take.wav", undefined, { kind: "audio" });
  await until(() => v.media.url() === "blob:test-1", "shown");
  const release = v.media.hold();
  v.dispose();
  await settle();
  assert.deepEqual(c.mod.keptMedia(), { count: 0, bytes: 0 }, "still shown, by Review");
  assert.equal(c.calls.dropped, 0);
  release();
  release();
  assert.deepEqual(c.mod.keptMedia(), { count: 1, bytes: 1 << 20 }, "given back once, then kept as any other");
  c.mod.flushAskMedia();
  assert.equal(c.calls.dropped, 1);
  assert.equal(c.mod.heldUrls(), 0);
  // Nothing shown yet: nothing to hold, nothing to give back.
  const none = c.mount(null);
  none.media.hold()();
  none.dispose();
});

test("a file whose name has no ending is typed as its asker said, when it is a type shown here", async () => {
  const c = await client();
  c.reconnect();
  assert.equal(c.mod.mimeOf("/tmp/voiceover", "audio", "audio/mpeg"), "audio/mpeg");
  assert.equal(c.mod.mimeOf("out/voice.opus", "audio"), "audio/ogg", "every recording the app plays, by its ending");
  assert.equal(c.mod.mimeOf("out/voice.weba", "audio"), "audio/webm");
  assert.equal(c.mod.mimeOf("out/take.mp3", "audio", "video/mp4"), "audio/mpeg", "an ending wins over what is said");
  assert.equal(c.mod.mimeOf("/tmp/page", "image", "text/html"), "application/octet-stream", "never a page");
  assert.equal(c.mod.mimeOf("/tmp/logo", "image", "image/svg+xml"), "application/octet-stream", "never an SVG");
  assert.equal(c.mod.mimeOf("/tmp/scan", "pdf"), "application/pdf");
  for (const name of ["foo.constructor", "foo.__proto__"]) assert.equal(c.mod.mimeOf(name, "image"), "application/octet-stream", `${name}: no table's own ending`);
  const v = c.mount("/tmp/voiceover", undefined, { kind: "audio", type: "audio/mpeg" });
  await until(() => !!v.media.url(), "shown");
  assert.deepEqual(c.calls.mimes, ["audio/mpeg"], "its address typed so Safari plays it");
  v.dispose();
  await settle();
  c.mod.flushAskMedia();
});

test("a picture the hub keeps by its hash is read with no thread (a task's or a routine's ask); a file is not", async () => {
  const c = await client();
  c.reconnect();
  const kept = c.mount(`sha256:${"cd".repeat(32)}`, undefined, { thread: null });
  await until(() => kept.media.url() === "data:image/png;base64,AA", "drawn");
  const file = c.mount("shots/hero.png", undefined, { thread: null });
  await until(() => file.media.why() === "Preview unavailable", "named, not read");
  const clip = c.mount("vo/take.wav", undefined, { thread: null, kind: "audio" });
  await until(() => clip.media.why() === "Playback unavailable", "a recording: named, not played");
  assert.equal(c.calls.file, 0);
  kept.dispose();
  file.dispose();
  clip.dispose();
});

test("why a thing is not shown is said in two words, as a row's own faults, never a sentence", async () => {
  const c = await client();
  assert.equal(c.mod.NOT_SHOWN(), "Preview unsupported");
  assert.equal(c.mod.unavailable("image"), "Preview unavailable");
  assert.equal(c.mod.unavailable("pdf"), "Preview unavailable");
  assert.equal(c.mod.unavailable(null), "Preview unavailable");
  assert.equal(c.mod.unavailable("audio"), "Playback unavailable");
  assert.equal(c.mod.unavailable("video"), "Playback unavailable");
  for (const w of [c.mod.NOT_SHOWN(), c.mod.unavailable("image"), c.mod.unavailable("audio")]) assert.match(w, /^[A-Z][a-z]+ [a-z]+$/, w);
});

// Step 4: an ask changing around a view (a note, its context) draws it again with the same source. One that could not
// be read is not asked for again then: only once the line opens again, or for something else.
test("a file that could not be read is not read again when its view is drawn again, only once the line opens again", async () => {
  // The line is down: every read is refused until it opens again.
  const c = await client();
  const [drawn, redraw] = solid.createSignal(0, { ownedWrite: true });
  const v = c.mount("out/missing.png", 12 << 20, { drawn });
  await until(() => v.media.why() === "Preview unavailable", "refused");
  assert.equal(c.calls.file, 1);
  redraw((n) => n + 1);
  await settle();
  redraw((n) => n + 1);
  await settle();
  assert.equal(c.calls.file, 1, "drawn again: not read again");
  assert.equal(v.media.why(), "Preview unavailable", "and still says why");
  c.reconnect();
  await until(() => !!v.media.url(), "read once the line opened");
  assert.equal(c.calls.file, 2);
  v.dispose();
  await settle();
  c.mod.flushAskMedia();
  assert.equal(c.mod.heldUrls(), 0);
});

/** A client whose every file read waits until the test ends it (`finish`, `refuse`): what started, and how many at most at once. */
async function gated() {
  const [link] = solid.createSignal(0, { ownedWrite: true });
  const reads = { started: [], running: 0, most: 0, ends: new Map() };
  globalThis.__askMedia = {
    link,
    read: async () => {
      throw new Error("Not available.");
    },
    loadPicture: async () => null,
    detectPictureMediaType: () => null,
    readWhole: async () => ({ data: new Uint8Array([1]) }),
    readWholeBlob: (_thread, path) => {
      // A reader that throws at once, before any promise: its turn must still be given back.
      if (path.startsWith("throws/")) throw new Error("Broke at once.");
      reads.started.push(path);
      reads.running += 1;
      reads.most = Math.max(reads.most, reads.running);
      return new Promise((resolve, reject) => {
        const end = (ok) => {
          reads.running -= 1;
          reads.ends.delete(path);
          if (ok) resolve({ blob: { size: 1, type: "" }, size: 1 });
          else reject(new Error("Not available."));
        };
        reads.ends.set(path, end);
      });
    },
    nodeFor: () => null,
    extOf: links.extOf,
    PICTURE: links.PICTURE,
    MEDIA: links.MEDIA,
    safeMediaType: links.safeMediaType,
    KEPT_PROBE: 64 * 1024,
    SVG: "image/svg+xml",
    SVG_MOST: 1024,
    dropUrl: () => {},
    fileUrl: () => "blob:x",
    blobUrl: (_blob, _mime) => `blob:${Math.random()}`,
  };
  const mod = await load("asks/askMedia", stubs);
  mod.flushAskMedia();
  const mount = (src, priority) => {
    let media;
    const dispose = solid.createRoot((d) => {
      media = mod.useAskMedia(() => "thr_test", () => src, () => "image", () => undefined, () => null, priority);
      return d;
    });
    solid.flush();
    return { media, dispose };
  };
  const finish = async (path) => {
    await until(() => reads.ends.has(path), `${path} read`);
    reads.ends.get(path)(true);
    await settle();
  };
  const refuse = async (path) => {
    await until(() => reads.ends.has(path), `${path} read`);
    reads.ends.get(path)(false);
    await settle();
  };
  return { mod, reads, mount, finish, refuse };
}

// An ask of many pictures never takes every read the hub gives this client: the rest of the app reads beside it.
test("an ask of many files reads at most MEDIA_CONCURRENCY at once, and every one in the end", async () => {
  const g = await gated();
  assert.equal(g.mod.MEDIA_CONCURRENCY, 4);
  const views = Array.from({ length: 10 }, (_, i) => g.mount(`shots/${i}.png`));
  await settle();
  assert.equal(g.reads.started.length, 4, "four at once");
  assert.deepEqual(g.mod.mediaReads(), { running: 4, waiting: 6 });
  for (let i = 0; i < 10; i++) await g.finish(`shots/${i}.png`);
  await until(() => views.every((v) => !!v.media.url()), "every one shown");
  assert.equal(g.reads.most, 4, "never more than four at once");
  assert.deepEqual(g.reads.started, Array.from({ length: 10 }, (_, i) => `shots/${i}.png`), "in the order asked, each once");
  assert.deepEqual(g.mod.mediaReads(), { running: 0, waiting: 0 });
  for (const v of views) v.dispose();
  await settle();
  g.mod.flushAskMedia();
});

test("one near the screen is read before those further away, and one scrolled near goes ahead of them", async () => {
  const g = await gated();
  const busy = [0, 1, 2, 3].map((i) => g.mount(`busy/${i}.png`));
  const far = [0, 1, 2].map((i) => g.mount(`far/${i}.png`, () => "low"));
  const near = g.mount("near.png", () => "high");
  const [where, setWhere] = solid.createSignal("low", { ownedWrite: true });
  const scrolled = g.mount("scrolled.png", where);
  await settle();
  assert.deepEqual(g.mod.mediaReads(), { running: 4, waiting: 5 });
  await g.finish("busy/0.png");
  assert.equal(g.reads.started[4], "near.png", "near the screen first, though asked for last but one");
  setWhere("high");
  await settle();
  await g.finish("busy/1.png");
  assert.equal(g.reads.started[5], "scrolled.png", "scrolled near: ahead of those further away");
  await g.finish("busy/2.png");
  await g.finish("busy/3.png");
  assert.deepEqual(g.reads.started.slice(6), ["far/0.png", "far/1.png"], "then the rest, in the order asked");
  // Wanted soon by a second view: the one waiting goes ahead too.
  const again = g.mount("far/2.png", () => "high");
  assert.equal(g.mod.mediaReads().waiting, 1);
  for (const p of ["near.png", "scrolled.png", "far/0.png", "far/1.png", "far/2.png"]) await g.finish(p);
  for (const v of [...busy, ...far, near, scrolled, again]) v.dispose();
  await settle();
  g.mod.flushAskMedia();
});

// Navigating away from an ask of twenty pictures: the ones that had not started are never read.
test("a view gone while its read waits its turn is never read", async () => {
  const g = await gated();
  const busy = [0, 1, 2, 3].map((i) => g.mount(`busy/${i}.png`));
  const gone = g.mount("gone.png");
  const twice = [g.mount("shared.png"), g.mount("shared.png")];
  await settle();
  assert.deepEqual(g.mod.mediaReads(), { running: 4, waiting: 2 }, "two views of one file wait as one");
  gone.dispose();
  twice[0].dispose();
  await settle();
  assert.deepEqual(g.mod.mediaReads(), { running: 4, waiting: 1 }, "let go before its turn; the shared one still wanted");
  for (let i = 0; i < 4; i++) await g.finish(`busy/${i}.png`);
  await g.finish("shared.png");
  assert.ok(!g.reads.started.includes("gone.png"), "never read");
  assert.ok(twice[1].media.url(), "the one still wanted is shown");
  // Shown again later: read anew.
  const back = g.mount("gone.png");
  await g.finish("gone.png");
  assert.ok(back.media.url());
  assert.equal(g.reads.started.filter((p) => p === "gone.png").length, 1);
  for (const v of [...busy, twice[1], back]) v.dispose();
  await settle();
  g.mod.flushAskMedia();
  assert.equal(g.mod.heldUrls(), 0);
});

test("a read that fails frees its turn, and Try again reads it anew at once", async () => {
  const g = await gated();
  const v = g.mount("flaky.png");
  await g.refuse("flaky.png");
  await until(() => v.media.why() === "Preview unavailable", "refused");
  assert.deepEqual(g.mod.mediaReads(), { running: 0, waiting: 0 }, "its turn given back");
  v.media.retry();
  await g.finish("flaky.png");
  await until(() => !!v.media.url(), "read again when asked");
  assert.equal(v.media.why(), "");
  assert.equal(g.reads.started.length, 2);
  v.media.retry();
  await settle();
  assert.equal(g.reads.started.length, 2, "what shows is not read again");
  v.dispose();
  await settle();
  g.mod.flushAskMedia();
});

test("Try again reads a file again without waiting for the line to open again; never one that may not be shown", async () => {
  const c = await client();
  const v = c.mount("shots/hero.png");
  await until(() => v.media.why() === "Preview unavailable", "refused while down");
  assert.equal(c.calls.file, 1);
  c.upQuietly();
  v.media.retry();
  await until(() => !!v.media.url(), "read again at once");
  assert.equal(c.calls.file, 2);
  const never = c.mount("https://example.com/a.png");
  await until(() => never.media.why() === c.mod.NOT_SHOWN(), "not shown");
  never.media.retry();
  await settle();
  assert.equal(never.media.why(), c.mod.NOT_SHOWN());
  assert.equal(c.calls.file, 2, "nothing read for it");
  v.dispose();
  never.dispose();
  await settle();
  c.mod.flushAskMedia();
});

test("a read that throws before it returns anything still gives its turn back", async () => {
  const g = await gated();
  const broke = Array.from({ length: 6 }, (_, i) => g.mount(`throws/${i}.png`));
  await until(() => broke.every((v) => v.media.why() === "Preview unavailable"), "each says why, in its own two words");
  assert.deepEqual(g.mod.mediaReads(), { running: 0, waiting: 0 }, "no turn kept");
  const after = g.mount("fine.png");
  await g.finish("fine.png");
  assert.ok(after.media.url(), "the next read still has a turn");
  for (const v of [...broke, after]) v.dispose();
  await settle();
  g.mod.flushAskMedia();
});

test("a sent picture's own preview (useKeptPicture): read in its turn and shared, drawn only when its bytes are a raster picture, never an SVG or HEIC or one too large", async () => {
  const c = await client();
  c.reconnect();
  const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);
  const SVG_BYTES = new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>');
  c.kept.att_png = PNG;
  c.kept.att_svg = SVG_BYTES;
  c.kept.att_lie = SVG_BYTES;
  const view = (id, mime, size) => {
    let url;
    const dispose = solid.createRoot((d) => {
      url = c.mod.useKeptPicture(() => id, () => mime, () => size);
      return d;
    });
    return { url, dispose };
  };
  const png = view("att_png", "image/png", PNG.length);
  await until(() => png.url() !== null, "the PNG's preview");
  assert.match(png.url(), /^blob:test-/);
  assert.equal(c.calls.mimes.at(-1), "image/png", "typed by its bytes");
  const again = view("att_png", "image/png", PNG.length);
  await until(() => again.url() !== null, "the same picture in a second view");
  assert.equal(again.url(), png.url(), "one address, shared");
  // Sent as an SVG, a HEIC or larger than the bound: never read. Sent as a PNG whose bytes are an SVG: read, never drawn.
  const svg = view("att_svg", "image/svg+xml", SVG_BYTES.length);
  const lie = view("att_lie", "image/png", SVG_BYTES.length);
  const heic = view("att_heic", "image/heic", 10);
  const big = view("att_big", "image/png", c.mod.KEPT_PICTURE_MOST + 1);
  await settle();
  for (const [what, v] of [["svg", svg], ["png that is an svg", lie], ["heic", heic], ["too large", big]]) assert.equal(v.url(), null, what);
  assert.deepEqual([...c.calls.keptReads].sort(), ["att_lie", "att_png"], "one read of the PNG; none of what is never drawn");
  assert.ok(!c.calls.mimes.includes("image/svg+xml"), "no SVG ever given a blob: address");
  for (const v of [png, again, svg, lie, heic, big]) v.dispose();
  await settle();
  // The gate itself, as the sent file's type and size say.
  assert.equal(c.mod.keptPictureShown("image/png", null), true, "a size not known yet");
  assert.equal(c.mod.keptPictureShown("IMAGE/JPEG", 10), true);
  for (const [mime, size] of [["image/svg+xml", 10], [" image/svg+xml ", 10], ["image/heic", 10], ["image/heif", 10], ["image/vnd.dwg", 10], ["application/pdf", 10], ["image/png", c.mod.KEPT_PICTURE_MOST + 1]]) assert.equal(c.mod.keptPictureShown(mime, size), false, `${mime} ${size}`);
  c.mod.flushAskMedia();
});

// #37192: a kept file a block names by its id alone (`pill-att://att_…`, no `mime`, no `media_kind`) is told by its bytes
// once read: a picture drawn, a clip or a recording played, a PDF told by its first piece and never read further.
const PNG_B64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const pngSniff = (b64) => (b64.startsWith("iVBORw0KGgo") ? "image/png" : null);

test("a bare pill-att:// picture (no type said) is told a picture by its bytes, drawn, and stays told when drawn again from what is kept", async () => {
  const c = await client();
  globalThis.__askMedia.detectPictureMediaType = pngSniff;
  c.answer(async (name) => (name === "attachment.picture" ? { bytes_b64: PNG_B64, media_type: "image/png" } : null));
  c.reconnect();
  const src = "pill-att://att_01MA9ZYV0000000000000000AA";
  const a = c.mount(src, undefined, { kind: null });
  assert.equal(a.media.kind(), null, "nothing told before it is read");
  await until(() => a.media.url() !== null, "drawn");
  assert.equal(a.media.kind(), "image");
  assert.equal(a.media.mime(), "image/png");
  assert.match(a.media.url(), /^blob:test-/);
  assert.deepEqual(c.calls.reads.map(([n]) => n), ["attachment.picture"], "one read, its drawable copy");
  assert.equal(c.calls.keptReads.length, 0, "never read again as a file");
  // A second view at once, and one drawn again once both let go (from `kept`): the same address, told the same.
  const b = c.mount(src, undefined, { kind: null });
  await until(() => b.media.url() !== null, "shared");
  assert.equal(b.media.url(), a.media.url());
  assert.equal(b.media.kind(), "image");
  a.dispose();
  b.dispose();
  await settle();
  assert.equal(c.mod.keptMedia().count, 1, "kept once no view shows it");
  const again = c.mount(src, undefined, { kind: null });
  await until(() => again.media.url() !== null, "drawn again from what is kept");
  assert.equal(again.media.kind(), "image", "told again, never back to nothing");
  assert.equal(again.media.mime(), "image/png");
  assert.equal(c.calls.reads.length, 1, "not read again");
  again.dispose();
  // With a trailing slash (the hub keeps none, but the client takes one as ReviewBlocks does), and for an ask with no
  // thread (a member's own upload): read too.
  const slash = c.mount(`${src}/`, undefined, { kind: null, thread: null });
  await until(() => slash.media.url() !== null, "a trailing slash and no thread");
  assert.equal(slash.media.kind(), "image");
  assert.deepEqual(c.calls.reads.at(-1), ["attachment.picture", { attachment: "att_01MA9ZYV0000000000000000AA" }], "no thread sent when there is none");
  slash.dispose();
  c.mod.flushAskMedia();
});

test("a bare pill-att:// PDF is told by its first piece and read no further; a clip and a recording are played; anything else is not shown", async () => {
  const c = await client();
  // No drawable copy: the hub keeps no picture under these ids.
  c.answer(async () => {
    throw new Error("");
  });
  c.reconnect();
  const big = (n) => new Uint8Array(n).fill(7);
  c.kept.att_pdf = { bytes: big(200_000), mime: "application/pdf" };
  c.kept.att_mp4 = { bytes: big(1000), mime: "video/mp4" };
  c.kept.att_mp3 = { bytes: big(1000), mime: "audio/mpeg" };
  c.kept.att_zip = { bytes: big(200_000), mime: "application/zip" };
  const pdf = c.mount("pill-att://att_pdf", undefined, { kind: null });
  await until(() => pdf.media.kind() === "pdf", "told a PDF");
  assert.equal(pdf.media.url(), null, "never read whole: it opens in the overlay, read by range there");
  assert.equal(pdf.media.mime(), "application/pdf");
  assert.equal(pdf.media.why(), "", "told, not failed");
  assert.deepEqual(c.calls.probes.at(-1), { thread: "thr_test", probe: 64 * 1024 }, "one small first read");
  const mp4 = c.mount("pill-att://att_mp4", undefined, { kind: null });
  await until(() => mp4.media.url() !== null, "the clip");
  assert.equal(mp4.media.kind(), "video");
  assert.equal(mp4.media.mime(), "video/mp4");
  assert.equal(c.calls.mimes.at(-1), "video/mp4", "typed as the hub told it, so Safari plays it");
  const mp3 = c.mount("pill-att://att_mp3", undefined, { kind: null });
  await until(() => mp3.media.url() !== null, "the recording");
  assert.equal(mp3.media.kind(), "audio");
  const zip = c.mount("pill-att://att_zip", undefined, { kind: null });
  await until(() => zip.media.why() !== "", "not shown");
  assert.equal(zip.media.url(), null);
  assert.equal(zip.media.kind(), null);
  assert.equal(zip.media.why(), "Preview unavailable", "in the row's two words, never a path or the hub's words");
  // A PDF told once is kept told: drawn again, never read again.
  const before = c.calls.keptReads.length;
  pdf.dispose();
  await settle();
  const pdf2 = c.mount("pill-att://att_pdf", undefined, { kind: null });
  await until(() => pdf2.media.kind() === "pdf", "told again");
  assert.equal(c.calls.keptReads.length, before, "not read again");
  // Said to be a clip by its block: read as a file at once, never asked for as a picture.
  const pictureReads = c.calls.reads.length;
  const said = c.mount("pill-att://att_mp4", undefined, { kind: "video" });
  await until(() => said.media.url() !== null, "a clip said so");
  assert.equal(said.media.kind(), "video");
  assert.equal(c.calls.reads.length, pictureReads, "no picture read for a clip");
  for (const v of [pdf2, mp4, mp3, zip, said]) v.dispose();
  c.mod.flushAskMedia();
});

// An SVG whose `<svg` comes after a long prolog (an XML declaration, an exporter's comments, a doctype) past its first
// 512 bytes is still told by its bytes: its whole prolog is read, up to 16 KiB (8 KiB and more), and never anything
// that only names an SVG later. An attachment so told is still never a drawing (`pictureType`): only the hub types
// one it keeps (`attachment.file`), and the ask draws it from a `data:` address.
test("an SVG is told past a prolog longer than 512 bytes, up to 16 KiB; text that is not one never is", async () => {
  const R = await load("md/imageRef");
  const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FA1";
  const s = (t) => new TextEncoder().encode(t);
  const prolog = (n) => `<?xml version="1.0" encoding="UTF-8"?>\n<!-- ${"exported by a design tool; ".repeat(Math.ceil(n / 27)).slice(0, n)} -->\n`;
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1"/></svg>';
  for (const n of [600, 1100, 4000, 8000, 15_000]) {
    const t = prolog(n) + svg;
    assert.ok(t.indexOf("<svg") > 512, "the premise: <svg past the first 512 bytes");
    assert.equal(R.sniff(s(t)), "image/svg+xml", `a ${n}-byte prolog`);
    assert.equal(R.pictureType(R.imageRef("logo.svg"), s(t)), "image/svg+xml", `a .svg file with a ${n}-byte prolog`);
    assert.equal(R.pictureType(R.imageRef(ATT), s(t)), null, "an attachment never turns into a drawing by its bytes");
  }
  // Past what is read: never guessed.
  assert.equal(R.sniff(s(prolog(17_000) + svg)), null);
  for (const t of [prolog(1100) + "<html><body><svg/></body></html>", prolog(1100) + "just words", prolog(1100) + "<script>alert(1)</script><svg/>", "<!DOCTYPE html>\n" + " ".repeat(600) + "<html><svg/></html>"]) {
    assert.equal(R.sniff(s(t)), null, t.slice(-40));
  }
});

// A kept SVG whose `<svg` comes after a long prolog (past its first 512 bytes, an exporter's comments) is drawn in
// place as any other the hub typed: never "Preview unavailable", and from a `data:` address alone.
test("a kept SVG with a prolog longer than 512 bytes is drawn in place, from a data: address", async () => {
  const c = await client();
  c.answer(async () => {
    throw new Error("");
  });
  c.reconnect();
  const prolog = `<?xml version="1.0" encoding="UTF-8"?>\n<!-- ${"exported by a design tool; ".repeat(22)} -->\n`;
  const text = `${prolog}<svg xmlns="http://www.w3.org/2000/svg"/>`;
  assert.ok(text.indexOf("<svg") > 512 && text.length < 1024, "the premise: past 512 bytes, within what a kept SVG may be here");
  c.kept.att_long = { bytes: new TextEncoder().encode(text), mime: "image/svg+xml" };
  for (const [kind, type] of [[null, undefined], ["image", undefined], ["image", "image/svg+xml"]]) {
    const v = c.mount("pill-att://att_long", undefined, type ? { kind, type } : { kind });
    await until(() => v.media.url() !== null || !!v.media.why(), "drawn or not");
    assert.equal(v.media.why() ?? "", "", `${kind} ${type}: never unavailable`);
    assert.match(v.media.url(), /^data:image\/svg\+xml/);
    v.dispose();
    await settle();
    c.mod.flushAskMedia();
  }
  assert.ok(!c.calls.mimes.includes("image/svg+xml"), "no SVG ever given a blob: address");
});

test("a bare pill-att:// SVG is drawn from a data: address, never a blob: one", async () => {
  const c = await client();
  c.answer(async () => {
    throw new Error("");
  });
  c.reconnect();
  c.kept.att_svg = { bytes: new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg"/>'), mime: "image/svg+xml" };
  const v = c.mount("pill-att://att_svg", undefined, { kind: null });
  await until(() => v.media.url() !== null, "drawn");
  assert.match(v.media.url(), /^data:image\/svg\+xml/);
  assert.equal(v.media.kind(), "image");
  assert.ok(!c.calls.mimes.includes("image/svg+xml"), "no SVG ever given a blob: address");
  v.dispose();
  c.mod.flushAskMedia();
});

test("what a bare pill-att:// is told to be never reads it again: one read as its kind goes from nothing to a picture", async () => {
  const c = await client();
  globalThis.__askMedia.detectPictureMediaType = pngSniff;
  c.answer(async () => ({ bytes_b64: PNG_B64, media_type: "image/png" }));
  c.reconnect();
  // As ReviewBlocks.tsx reads it: the block's own kind goes in (`staticKind`), the told one is drawn with.
  let media;
  const seen = [];
  const dispose = solid.createRoot((d) => {
    const staticKind = () => null;
    media = c.mod.useAskMedia(() => "thr_test", () => "pill-att://att_loop", staticKind, () => undefined, () => null);
    const kind = () => staticKind() ?? media.kind();
    solid.createEffect(kind, (k) => void seen.push(k));
    return d;
  });
  await until(() => media.url() !== null, "drawn");
  await settle(40);
  assert.equal(c.calls.reads.length, 1, "read once");
  assert.equal(seen.at(-1), "image");
  assert.equal(c.mod.mediaKindFromMime("IMAGE/PNG; q=1"), "image");
  assert.equal(c.mod.mediaKindFromMime("video/quicktime"), "video");
  assert.equal(c.mod.mediaKindFromMime("audio/mpeg"), "audio");
  assert.equal(c.mod.mediaKindFromMime("application/pdf"), "pdf");
  for (const no of ["application/zip", "text/html", "image/vnd.dxf", "Image/X-DWG; q=1", "", null, undefined]) assert.equal(c.mod.mediaKindFromMime(no), null, String(no));
  assert.equal(c.mod.mayShow("pill-att://att_loop/"), true, "a trailing slash, as ReviewBlocks reads it");
  dispose();
  c.mod.flushAskMedia();
});

// #37192 Step 4: what goes wrong reading a bare pill-att:// is said in its kind's two words, never the hub's sentence; a
// file the hub told as something not shown here is never read further, whatever its block said; and one read whole is
// never kept larger than it may be.
test("a bare pill-att:// the hub refuses is said in its kind's two words, never the hub's own sentence", async () => {
  const c = await client();
  c.answer(async () => {
    throw new Error("no picture is kept under that id");
  });
  c.reconnect();
  c.kept.att_gone = { throws: "no file is kept under that id" };
  c.kept.att_short = { throws: "File ended early" };
  const gone = c.mount("pill-att://att_gone", undefined, { kind: null });
  const short = c.mount("pill-att://att_short", undefined, { kind: "audio" });
  await until(() => gone.media.why() !== "" && short.media.why() !== "", "refused");
  assert.equal(gone.media.why(), "Preview unavailable");
  assert.equal(short.media.why(), "Playback unavailable");
  for (const v of [gone, short]) v.dispose();
  c.mod.flushAskMedia();
});

test("a bare pill-att:// said to be a clip is read as one only when the hub could not tell it; one too large is never kept", async () => {
  const c = await client();
  c.reconnect();
  const big = (n) => new Uint8Array(n).fill(7);
  // The hub told a zip and a page by their bytes: never read further as the clip their blocks said.
  c.kept.att_zipclip = { bytes: big(200_000), mime: "application/zip" };
  c.kept.att_page = { bytes: big(200_000), mime: "text/html" };
  // The hub could not tell this one: read as the recording its block said.
  c.kept.att_untold = { bytes: big(1000), mime: "application/octet-stream" };
  // No size said, and larger once read than this view may hold.
  c.kept.att_nosize = { bytes: big(1000), mime: "video/mp4", size: null };
  const zip = c.mount("pill-att://att_zipclip", undefined, { kind: "video" });
  const page = c.mount("pill-att://att_page", undefined, { kind: "audio" });
  const untold = c.mount("pill-att://att_untold", undefined, { kind: "audio" });
  const nosize = c.mount("pill-att://att_nosize", 500, { kind: "video" });
  await until(() => [zip, page, nosize].every((v) => v.media.why() !== "") && untold.media.url() !== null, "settled");
  for (const [what, v] of [["a zip", zip], ["a page", page], ["too large once read", nosize]]) {
    assert.equal(v.media.url(), null, what);
    assert.equal(v.media.why(), "Playback unavailable", what);
  }
  assert.equal(untold.media.kind(), "audio", "as its block said, when the hub could not tell");
  assert.ok(!c.calls.mimes.includes("application/zip") && !c.calls.mimes.includes("text/html"), "never given an address");
  for (const v of [zip, page, untold, nosize]) v.dispose();
  c.mod.flushAskMedia();
});

// The owner's case: a machine's or the hub's words (a path in a sandbox, an OS error) never reach the screen; a source
// away says so, anything else is its kind's two words.
test("why media could not be read is said in a row's words, never a path or an OS error", async () => {
  const c = await client();
  const gone = new Error("/workspace/vc3-shots-4b/vc3-step4b-shots/002-ink-desk-form-card-filled.png: No such file or directory (os error 2)");
  assert.equal(c.mod.mediaErrorText(gone, "image"), "Preview unavailable");
  assert.equal(c.mod.mediaErrorText(new Error("/Users/me/clip.mp4: Permission denied (os error 13)"), "video"), "Playback unavailable");
  assert.equal(c.mod.mediaErrorText(new Error("no picture is kept under that id"), "image"), "Preview unavailable");
  assert.equal(c.mod.mediaErrorText(new Error("no file is kept under that id"), "audio"), "Playback unavailable");
  for (const away of ["the thread's sandbox is away", "the studio is away", "the machine went away", "the machine did not answer", "no machine is connected", "Mac mini is offline"]) {
    assert.equal(c.mod.mediaErrorText(new Error(away), "image"), c.mod.SOURCE_OFFLINE(), away);
  }
  assert.equal(c.mod.SOURCE_OFFLINE(), "Source offline");
  assert.equal(c.mod.mediaErrorText(new Error(), null), "Preview unavailable");
  assert.equal(c.mod.mediaErrorText("weird", "pdf"), "Preview unavailable");
  assert.equal(c.mod.mediaErrorText(null, "video"), "Playback unavailable");
  for (const w of [c.mod.SOURCE_OFFLINE()]) assert.match(w, /^[A-Z][a-z]+ [a-z]+$/, w);
});

test("a file a machine says is gone shows its kind's words, never the machine's", async () => {
  await client();
  // The machine's own words for a file gone from a sandbox, then for its sandbox away.
  let said = "/workspace/vc3/002.png: No such file or directory (os error 2)";
  globalThis.__askMedia.readWholeBlob = async () => {
    throw new Error(said);
  };
  const mod = await load("asks/askMedia", stubs);
  mod.flushAskMedia();
  let media;
  const dispose = solid.createRoot((d) => {
    media = mod.useAskMedia(() => "thr_test", () => "/workspace/vc3/002.png", () => "image");
    return d;
  });
  await until(() => media.why() !== "", "refused");
  assert.equal(media.why(), "Preview unavailable");
  said = "the thread's sandbox is away";
  media.retry();
  await until(() => media.why() === "Source offline", "its sandbox away, said so");
  dispose();
  mod.flushAskMedia();
});

// An attachment the hub keeps with an ask (`pill-att://`): a raster picture drawn through `attachment.picture`; an SVG
// (which it never serves so), a clip and a recording read as the files they are (`attachment.file`), typed as the hub
// tells them by their bytes, else as the ask says.
test("an ask's kept attachments show whatever they are: a picture, an SVG, a clip, a recording", async () => {
  const c = await client();
  c.reconnect();
  const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);
  c.kept.att_01PNG = PNG;
  c.kept.att_01SVG = { bytes: new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg"/>'), mime: "image/svg+xml" };
  c.noPicture.add("att_01SVG");
  c.kept.att_01MP4 = new Uint8Array([0, 0, 0, 24, 102, 116, 121, 112]);
  c.kept.att_01MP3 = { bytes: new Uint8Array([73, 68, 51, 4]), mime: "audio/mpeg" };
  const pic = c.mount("pill-att://att_01PNG", undefined, { kind: "image", type: "image/png" });
  await until(() => !!pic.media.url(), "the picture");
  const svg = c.mount("pill-att://att_01SVG", undefined, { kind: "image", type: "image/svg+xml" });
  await until(() => !!svg.media.url(), "the SVG");
  assert.match(svg.media.url(), /^data:image\/svg\+xml/, "an SVG never a blob: address");
  const clip = c.mount("pill-att://att_01MP4", undefined, { kind: "video", type: "video/mp4" });
  await until(() => !!clip.media.url(), "the clip");
  const voice = c.mount("pill-att://att_01MP3", undefined, { kind: "audio" });
  await until(() => !!voice.media.url(), "the recording");
  // Told only by its type: a clip.
  c.kept.att_01MOV = new Uint8Array([0, 0, 0, 20, 102, 116, 121, 112]);
  const untold = c.mount("pill-att://att_01MOV", undefined, { kind: null, type: "video/quicktime" });
  await until(() => !!untold.media.url(), "a clip told by its type");
  assert.deepEqual([...new Set(c.calls.keptReads)].sort(), ["att_01MOV", "att_01MP3", "att_01MP4", "att_01SVG"], "each non-raster read as its file");
  assert.ok(!c.calls.reads.some(([name, args]) => name === "attachment.picture" && ["att_01MP4", "att_01MP3"].includes(args?.attachment)), "a clip or a recording never asked of attachment.picture");
  assert.deepEqual(c.calls.mimes.slice(-3), ["video/mp4", "audio/mpeg", "video/quicktime"], "typed so a browser plays it");
  for (const v of [pic, svg, clip, voice, untold]) assert.ok(c.mod.askMediaBytes(v.media.url()), "its bytes kept for the overlay");
  // An SVG's bytes are read back from its own `data:` address, typed as an SVG (the overlay holds it as `local:svg-N`).
  const svgBytes = c.mod.askMediaBytes(svg.media.url());
  assert.equal(svgBytes.type, "image/svg+xml");
  assert.equal(await svgBytes.text(), '<svg xmlns="http://www.w3.org/2000/svg"/>');
  assert.equal(c.mod.askMediaBytes("data:image/svg+xml;base64,PHN2Zy8+"), null, "only an address this module holds");
  // Gone from the hub: its kind's words, and Try again reads it anew.
  const gone = c.mount("pill-att://att_01GONE", undefined, { kind: "video", type: "video/mp4" });
  await until(() => gone.media.why() === "Playback unavailable", "said in its words");
  c.kept.att_01GONE = new Uint8Array([1, 2, 3]);
  gone.media.retry();
  await until(() => !!gone.media.url(), "read again when asked");
  for (const v of [pic, svg, clip, voice, untold, gone]) v.dispose();
  await settle();
  c.mod.flushAskMedia();
});

// A kept picture `attachment.picture` does not serve (an SVG an ask brings as a picture, a picture the hub made no
// preview of, a PNG past what it serves so): read as the file it is and drawn when the hub tells it is a picture; never
// left unavailable for what the hub keeps. One that is no picture says so in its words.
test("a kept picture attachment.picture does not serve is read as the file it is: an SVG, a large PNG", async () => {
  const c = await client();
  c.reconnect();
  c.kept.att_01SVGPIC = { bytes: new TextEncoder().encode('<?xml version="1.0"?>\n<!-- logo --><svg xmlns="http://www.w3.org/2000/svg"/>'), mime: "image/svg+xml" };
  c.kept.att_01BIGPNG = { bytes: new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]), mime: "image/png" };
  c.kept.att_01NOTPIC = { bytes: new TextEncoder().encode("plain words, no picture"), mime: "text/plain" };
  for (const id of ["att_01SVGPIC", "att_01BIGPNG", "att_01NOTPIC"]) c.noPicture.add(id);
  // As a picture the ask brings reads it: its kind an image, no type said.
  const svg = c.mount("pill-att://att_01SVGPIC", undefined, { kind: "image" });
  await until(() => !!svg.media.url(), "the SVG, drawn");
  assert.match(svg.media.url(), /^data:image\/svg\+xml/);
  const png = c.mount("pill-att://att_01BIGPNG", undefined, { kind: "image" });
  await until(() => !!png.media.url(), "the large PNG, drawn");
  assert.ok(c.calls.mimes.includes("image/png"), "typed by its bytes");
  const not = c.mount("pill-att://att_01NOTPIC", undefined, { kind: "image" });
  await until(() => not.media.why() === "Preview unavailable", "not a picture: said so, in its words");
  assert.deepEqual([...new Set(c.calls.keptReads)].sort(), ["att_01BIGPNG", "att_01NOTPIC", "att_01SVGPIC"]);
  for (const v of [svg, png, not]) v.dispose();
  await settle();
  c.mod.flushAskMedia();
});

// Two untitled screenshots the hub keeps are never the same thing to the notes on them: each is anchored by its own
// address, and called by its title, its caption or its file's name.
test("kept media are anchored by their own address and called by their title, caption or name", async () => {
  const c = await client();
  const one = { src: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1" };
  const two = { src: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA2" };
  assert.notEqual(c.mod.mediaSubject(one), c.mod.mediaSubject(two), "never one anchor for two files");
  assert.equal(c.mod.mediaSubject(one), one.src);
  assert.equal(c.mod.mediaSubject({ src: `sha256:${"ab".repeat(32)}` }), `sha256:${"ab".repeat(32)}`);
  assert.equal(c.mod.mediaSubject({ src: "shots/hero.png" }), "hero.png", "a file where its thread runs, by its name as ever");
  assert.equal(c.mod.mediaSubject({ src: "shots/hero.png", title: "Hero" }), "Hero");
  assert.equal(c.mod.mediaTitle({ ...one, title: "002-ink-desk.png" }), "002-ink-desk.png");
  assert.equal(c.mod.mediaTitle({ ...one, caption: "The bold one" }), "The bold one");
  assert.equal(c.mod.mediaTitle({ ...one, title: "Hero", caption: "The bold one" }), "Hero");
  assert.equal(c.mod.mediaTitle(one, "Clip"), "Clip");
});

// The overlay a kept file opens in, and the file it downloads as, are called as it is on screen: a caption with no
// title names it (never "Picture"), a title before its caption, its file's name, else its kind's word.
test("kept media open and download by their title, caption or name, as they are called on screen", async () => {
  const c = await client();
  const kept = { src: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1" };
  assert.equal(c.mod.mediaLabel({ ...kept, caption: "The bold one" }, "image"), "The bold one", "a caption, no title: never Picture");
  assert.equal(c.mod.mediaLabel({ ...kept, caption: "  The bold one  " }, null), "The bold one");
  assert.equal(c.mod.mediaLabel({ ...kept, title: "Hero", caption: "The bold one" }, "image"), "Hero", "a title before its caption");
  assert.equal(c.mod.mediaLabel({ src: "shots/hero.png" }, "image"), "hero.png", "a file where its thread runs: its name");
  assert.equal(c.mod.mediaLabel({ ...kept, caption: "The walk" }, "video"), "The walk");
  for (const [kind, word] of [["image", "Picture"], [null, "Picture"], ["video", "Clip"], ["audio", "Recording"], ["pdf", "Document"]]) {
    assert.equal(c.mod.mediaLabel(kept, kind), word, `untitled ${kind}`);
    assert.equal(c.mod.mediaFallback(kind), word);
  }
  // What the overlay opens (`mediaTarget`), as it opens it: a kept file is opened, and saved, by the name it is called
  // on screen (the overlay's record of an attachment or a local file is named by the target's own `name`).
  const fromDataUrl = (url) => (url.startsWith("data:") ? new Blob(["x"], { type: "image/png" }) : null);
  const target = (m, k = null, url = null, thread = "thr_1") => c.mod.mediaTarget(m, url, thread, fromDataUrl, k);
  const att = "att_01ARZ3NDEKTSV4RRFFQ69G5FA1";
  assert.deepEqual(target({ ...kept, caption: "The bold one" }, "image"), { kind: "artifact", attachment: att, name: "The bold one", thread: "thr_1" }, "caption only");
  assert.equal(target({ ...kept, title: "Hero", caption: "The bold one" }, "image").name, "Hero", "title and caption");
  assert.equal(target({ ...kept, title: "002-ink-desk.png" }).name, "002-ink-desk.png", "a title that is a file's name");
  assert.equal(target(kept, "image").name, "Picture", "unnamed picture");
  assert.equal(target(kept, "video").name, "Clip", "unnamed clip");
  assert.deepEqual(target(kept, "pdf"), { kind: "artifact", attachment: att, name: "Document", mime: "application/pdf", thread: "thr_1" }, "unnamed document");
  assert.equal(target({ ...kept, mime: "image/png", caption: "Shot" }).mime, "image/png", "the type it was given goes with it");
  // A picture kept by its hash: the file its data: address holds, by the same name.
  const hash = { src: `sha256:${"ab".repeat(32)}`, caption: "By hash" };
  const local = target(hash, "image", "data:image/png;base64,eA==");
  assert.equal(local.kind, "local");
  assert.equal(local.name, "By hash");
  assert.equal(target(hash, "image", null), null, "no address: nothing to open");
  // A file where its thread runs: read there, by its path (saved by its file's name, its title over it on screen).
  assert.deepEqual(target({ src: "shots/hero.png", caption: "The bold one" }, "image"), { kind: "node", node: null, path: "shots/hero.png", thread: "thr_1" });
  assert.equal(target({ src: "shots/hero.png" }, "image", null, null), null, "no thread: nowhere to read it");
});

test("a CAD drawing the hub calls a picture is none: no browser draws one, whatever its block says it is", async () => {
  const c = await client();
  const kind = c.mod.mediaKindOf;
  // As the hub keeps a file its asker typed `image/vnd.dxf`: its address, its type, and `media_kind: image` from that type.
  for (const mime of ["image/vnd.dxf", "Image/Vnd.DXF; charset=utf-8", "image/x-dwg", "image/dwg"])
    for (const src of ["pill-att://att_plan", "plans/site.dxf", `sha256:${"ab".repeat(32)}`]) assert.equal(kind({ src, mime, media_kind: "image" }), null, `${mime} at ${src}`);
  // A picture said to be one stays one, typed or not; what else a block says still comes first.
  for (const mime of ["image/png", "image/svg+xml", "", undefined]) assert.equal(kind({ src: "pill-att://att_shot", mime, media_kind: "image" }), "image", String(mime));
  for (const media_kind of ["video", "audio", "pdf"]) assert.equal(kind({ src: "pill-att://att_x", mime: "image/vnd.dxf", media_kind }), media_kind);
});
