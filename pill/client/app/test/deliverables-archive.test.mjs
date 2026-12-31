// Archives opened in the app (`src/deliverables/archive`): which files are one, how a zip is listed by range and a tar as
// it comes, and what each does with an archive made to harm (a name that climbs, a size that lies, a bomb). Read as the
// app reads them: the modules themselves, over bytes made in `archive-fixtures.mjs`. The view, in Chrome:
// deliverables-archive-browser.test.mjs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { gzipSync } from "node:zlib";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { loadMany } from "./ts.mjs";
import { launchKit, tar, tarHeader, tgz, unicodePath, zeros, zip } from "./archive-fixtures.mjs";

const A = "deliverables/archive/";
const [F, P, Z, T, S, TR, K, OF, R, O, L, FT, LB, SP, RR, INF, PR, SAFE] = await loadMany([
  ...["formats", "paths", "zipReader", "tarReader", "byteSource", "tree", "entryKind", "offered"].map((n) => A + n),
  "deliverables/adapters/routing", "deliverables/office/officeFormats", "deliverables/library", "deliverables/fileTypes", "deliverables/localBytes", "deliverables/library/specimen",
  "files/relayRange", "deliverables/library/inflate", "deliverables/adapters/pdfRange", "deliverables/adapters/safety",
]);
const MiB = 1 << 20;
const src = (p) => readFileSync(resolve(import.meta.dirname, "../src/deliverables", p), "utf8");

/** Bytes read by range, each read noted. */
const ranged = (bytes, asked = []) => ({ asked, size: async () => bytes.length, read: async (a, b) => (asked.push([a, b]), new Uint8Array(bytes.subarray(a, b))) });
async function* cut(bytes, at = 700) { for (let i = 0; i < bytes.length; i += at) yield new Uint8Array(bytes.subarray(i, i + at)); }
const list = (bytes, opts) => Z.openZip(ranged(bytes), opts);
const untar = (bytes, format = "tar", opts) => T.openTar(cut(bytes, opts?.cut), format, opts);
const text = async (a, e, most = 32 * MiB) => (await F.blobOf(a.extract(e, { most }))).text();
const why = (p) => p.then(() => "opened", (e) => e.why ?? `${e.name}: ${e.message}`);
const paths = (a) => a.entries.map((e) => e.path);

describe("which files are archives", () => {
  test("by the extension first; a zip inside another kind of file is never one, nor is a lone .gz", () => {
    for (const [ext, is] of [["zip", "zip"], ["ZIP", "zip"], ["tar", "tar"], ["tgz", "tar.gz"], ["tar.gz", "tar.gz"]]) assert.equal(F.archiveFormatOf("application/octet-stream", ext), is, ext);
    for (const ext of ["docx", "xlsx", "pptx", "odt", "ods", "odp", "apk", "ipa", "aab", "jar", "epub", "war", "xpi", "gz", "7z", "rar", "pdf"])
      for (const mime of ["application/zip", "application/x-zip-compressed", "application/x-tar", "application/x-tgz"]) assert.equal(F.archiveFormatOf(mime, ext), null, `${ext} as ${mime}`);
    for (const [mime, is] of [["application/zip", "zip"], ["application/x-zip-compressed; x=1", "zip"], ["application/x-tar", "tar"], ["application/tar", "tar"], ["application/x-compressed-tar", "tar.gz"], ["application/x-tgz", "tar.gz"], ["application/gzip", null], ["application/octet-stream", null], ["constructor", null]]) assert.equal(F.archiveFormatOf(mime, ""), is, mime);
    assert.equal(F.archiveFormatOf("", "constructor"), null);
  });

  test("tar.gz is one extension everywhere a file's is read, and .gz stays its own", () => {
    for (const read of [R.extOf, O.extensionOf]) {
      assert.equal(read("site.tar.gz"), "tar.gz");
      assert.equal(read("Site.v2.TAR.GZ"), "tar.gz");
      assert.equal(read("a/b.tar/dump.sql.gz"), "gz");
      assert.equal(read("tar.gz"), "gz", "a file named tar, gzipped");
      assert.equal(read("nottar.gz"), "gz");
    }
    assert.equal(O.extensionOf(".tar.gz"), "tar.gz", "as the surface hands an extension on");
    const of = (name, media_type, path) => O.deliverableExt({ name, media_type, source: path ? { kind: "node", path } : null });
    assert.equal(of("bundle.tar.gz", "application/gzip"), "tar.gz");
    assert.equal(of("The bundle", "application/gzip", "/out/bundle.tar.gz"), "tar.gz");
    assert.equal(of("App", "application/zip", "/out/app.apk"), "apk");
    assert.equal(F.archiveFormatOf("application/zip", of("Report.docx", "application/zip")), null);
    assert.equal(FT.revisedFileError({ name: "a.tar.gz", media_type: "application/gzip" }, { name: "b.tar.gz", type: "" }), "");
    assert.equal(FT.revisedFileError({ name: "a.tar.gz", media_type: "application/gzip" }, { name: "b.tgz", type: "" }), "");
    assert.equal(FT.revisedFileError({ name: "a.tar.gz", media_type: "application/gzip" }, { name: "b.gz", type: "" }), "Choose a .tar.gz file");
  });

  test("one opens only where the hub offers it", () => {
    assert.equal(OF.archivesOffered(), false, "until told");
    assert.equal(L.previewable("kit.zip", "application/zip"), false);
    const off = OF.archivesOfferedBy(() => true);
    for (const n of ["kit.zip", "kit.tar", "kit.tgz", "kit.tar.gz"]) assert.equal(L.previewable(n), true, n);
    for (const n of ["dump.gz", "app.apk", "app.jar", "book.epub", "app.ipa"]) assert.equal(L.previewable(n, "application/zip"), false, n);
    off();
    assert.equal(L.previewable("kit.zip"), false);
    assert.match(src("archive/archiveAdapter.ts"), /canHandle: \(mime, ext\) => archivesOffered\(\) && archiveFormatOf\(mime, ext\) !== null/);
    assert.match(readFileSync(resolve(import.meta.dirname, "../src/features.ts"), "utf8"), /archivesOfferedBy\(\(\) => hasFeature\("deliverable_archive_browser"\)\)/);
  });
});

test("the Library draws each as a pack, one known by its type alone too, and a lone .gz as plain", () => {
  for (const [name, type] of [["a.zip"], ["a.tar"], ["a.tgz"], ["a.TAR.GZ"], ["Kit", "application/zip"], ["Kit", "application/x-tgz"], ["Kit", "application/x-compressed-tar"]]) assert.equal(SP.familyOf(name, type), "pack", `${name} ${type}`);
  assert.equal(SP.familyOf("orders.sql.gz", "application/gzip"), "plain");
  assert.equal(SP.familyOf("Plan.docx", "application/zip"), "prose");
});

describe("a name made safe", () => {
  test("no way up, no root, no drive, nothing unseen", () => {
    for (const [raw, is] of [
      ["../../etc/passwd", "etc/passwd"], ["/etc/passwd", "etc/passwd"], ["..\\..\\win.ini", "win.ini"], ["C:\\Users\\a.txt", "Users/a.txt"], ["/C:/a.txt", "a.txt"],
      ["a/./b//c/", "a/b/c"], ["a\0.png/../b", "a.png/b"], ["x\u202egnp.exe", "xgnp.exe"], ["a\nb\u0007.txt", "ab.txt"], ["ok/ /b", "ok/b"], ["ab:c.txt", "ab:c.txt"],
      ["C:foo/bar", "foo/bar"], ["C:D:/x", "x"], [".. /a", "a"], [". /a/ .. /b", "a/b"], ["..\u200b/a", "a"], ["pay\u200bpal.txt", "paypal.txt"], ["%2e%2e/a", "%2e%2e/a"],
      ["..", null], ["/", null], ["", null], ["\0", null], ["../..", null],
    ]) assert.equal(P.cleanPath(raw), is, JSON.stringify(raw));
    for (const [path, is] of [["a/report.pdf", "report.pdf"], ["a/foo.", "foo"], ["a/foo. . ", "foo"], ["CON", "_CON"], ["x/nul.txt", "_nul.txt"], ["com1.tar.gz", "_com1.tar.gz"], ["console.log", "console.log"], ["...", "file"], [" a.txt", "a.txt"]]) assert.equal(P.saveNameOf(path), is, path);
    assert.ok(P.partsOf(Array.from({ length: 5000 }, () => "a").join("/")).length <= P.DEPTH_MOST);
  });

  test("a zip's names: UTF-8 where said or plainly so, its Unicode field, else the old PC set", async () => {
    const raw = Buffer.from([0x63, 0x61, 0x66, 0x82, 0x2e, 0x74, 0x78, 0x74]);
    const a = await list(zip([
      { name: "naïve.txt", data: "1" },
      { name: "日本.txt", data: "2", flags: 0 },
      { name: raw, data: "3", flags: 0 },
      { name: "plain.txt", data: "4", flags: 0, extra: unicodePath("plain.txt", "élan.txt") },
      { name: "kept.txt", data: "5", flags: 0, extra: unicodePath("another.txt", "stale.txt") },
      { name: "up.txt", data: "6", extra: unicodePath("up.txt", "../../up.txt") },
    ]));
    assert.deepEqual(paths(a), ["naïve.txt", "日本.txt", "café.txt", "élan.txt", "kept.txt", "up.txt"]);
  });
});

describe("a zip, by range", () => {
  test("stored and deflated entries list and open", async () => {
    const a = await list(zip([{ name: "a/", method: 0 }, { name: "a/one.txt", data: "stored", method: 0 }, { name: "a/two.txt", data: "deflated ".repeat(5000) }, { name: "none.txt" }]));
    assert.deepEqual(a.entries.map((e) => [e.path, e.kind, e.size]), [["a", "folder", 0], ["a/one.txt", "file", 6], ["a/two.txt", "file", 45000], ["none.txt", "file", 0]]);
    assert.equal(await text(a, a.entries[1]), "stored");
    assert.equal(await text(a, a.entries[2]), "deflated ".repeat(5000));
    assert.equal(await text(a, a.entries[3]), "");
    assert.equal(a.more, null);
  });

  test("a large one is never read whole: its end, then only the entry opened", async () => {
    const big = Buffer.from(Array.from({ length: 3 * MiB }, (_, i) => (i * 2654435761) >>> 24));
    const bytes = zip([{ name: "big.bin", data: big, method: 0 }, { name: "note.txt", data: "here" }]);
    const r = ranged(bytes);
    const a = await Z.openZip(r);
    const read = () => r.asked.reduce((n, [x, y]) => n + y - x, 0);
    assert.ok(read() < 70_000, `the list: ${read()}`);
    assert.equal(await text(a, a.entries[1]), "here");
    assert.ok(read() < 200_000, `the list and a note: ${read()}`);
    assert.deepEqual(Buffer.from(await (await F.blobOf(a.extract(a.entries[0], { most: 32 * MiB }))).arrayBuffer()), big);
  });

  test("ZIP64: sizes, places and the end record", async () => {
    const files = [{ name: "a.txt", data: "wide", zip64: true }, { name: "b.txt", data: "also", zip64: true, method: 0 }];
    for (const opts of [{}, { zip64End: true }, { zip64End: true, comment: "made by a test" }, { zip64End: true, prefix: "#!/bin/sh\n" }]) {
      const a = await list(zip(files, opts));
      assert.deepEqual(paths(a), ["a.txt", "b.txt"], JSON.stringify(opts));
      assert.equal(await text(a, a.entries[0]), "wide");
      assert.equal(await text(a, a.entries[1]), "also");
    }
    const huge = await list(zip([{ name: "film.mp4", data: "x", zip64: true, claim: { size: 6 * 1024 ** 3, packed: 6 * 1024 ** 3 } }]));
    assert.equal(huge.entries[0].size, 6 * 1024 ** 3);
    assert.equal(await why(text(huge, huge.entries[0])), "entry-too-large");
  });

  test("a comment, one that holds an end record's mark, and bytes put before it", async () => {
    const one = [{ name: "a.txt", data: "in" }];
    const fake = Buffer.concat([Buffer.from([0x50, 0x4b, 5, 6]), Buffer.alloc(30, 7)]);
    for (const opts of [{ comment: "hello" }, { comment: fake }, { prefix: Buffer.alloc(5000, 65) }]) {
      const a = await list(zip(one, opts));
      assert.equal(await text(a, a.entries[0]), "in", Object.keys(opts)[0]);
    }
  });

  test("an empty one is empty; what is no zip, or is cut short, is not one", async () => {
    assert.deepEqual((await list(zip([]))).entries, []);
    const whole = zip([{ name: "a.txt", data: "abc" }, { name: "b.txt", data: "def" }]);
    for (const [name, bytes] of [["nothing", Buffer.alloc(0)], ["words", Buffer.from("not a zip at all, only words")], ["cut", whole.subarray(0, whole.length - 30)], ["a directory past the file", zip([{ name: "a", data: "x" }], { cdSize: 1 << 30 })], ["a place past the file", zip([{ name: "a", data: "x" }], { cdAt: 0xfffffff0 })], ["fewer than it says", zip([{ name: "a", data: "x" }], { count: 9 })]])
      assert.equal(await why(list(bytes)), "corrupt", name);
  });

  test("locked entries, by a password or by AES, and compressions this can't open, say so", async () => {
    const a = await list(zip([{ name: "a.pdf", data: "x", encrypted: true }, { name: "b.pdf", data: "x", method: 99, raw: Buffer.from("x") }, { name: "c.txt", data: "x", method: 14, raw: Buffer.from("x") }, { name: "d.txt", data: "x", method: 9, raw: Buffer.from("x") }, { name: "e.txt", data: "x", method: 77, raw: Buffer.from("x") }, { name: "f.txt", data: "x", localFlags: 0x801 }]));
    assert.deepEqual(a.entries.map((e) => [e.encrypted, e.unsupported]), [[true, null], [true, null], [false, "LZMA"], [false, "Deflate64"], [false, "Method 77"], [false, null]]);
    assert.deepEqual(await Promise.all(a.entries.map((e) => why(text(a, e)))), ["encrypted", "encrypted", "unsupported", "unsupported", "unsupported", "encrypted"]);
  });

  test("a bomb is stopped: by what it says, and by what comes out of it whatever it says", async () => {
    const said = await list(zip([{ name: "bomb.txt", data: zeros(40) }]));
    assert.equal(await why(text(said, said.entries[0])), "entry-too-large");
    const lying = await list(zip([{ name: "bomb.txt", data: zeros(40), claim: { size: 1000 } }]));
    assert.equal(K.planOf(lying.entries[0]), "read", "its header says it is small");
    let out = 0;
    const read = (async () => { for await (const b of lying.extract(lying.entries[0], { most: 32 * MiB })) out += b.byteLength; })();
    assert.equal(await why(read), "entry-too-large");
    assert.ok(out <= 32 * MiB, `nothing past the most is given: ${out}`);
    // Next to nothing out of a great deal in: never read either.
    const wide = await list(zip([{ name: "a.txt", data: "x", zip64: true, claim: { packed: 2 * 1024 ** 3 } }]));
    assert.equal(await why(text(wide, wide.entries[0])), "entry-too-large");
  });

  test("bytes that are not what it says are never shown as if they were", async () => {
    const one = (f) => list(zip([{ name: "a.txt", data: "the words", ...f }]));
    for (const [name, f] of [["a CRC", { claim: { crc: 1 } }], ["a size", { claim: { size: 4 } }], ["no deflate", { raw: Buffer.from([255, 255, 255, 255]) }], ["cut deflate", { raw: Buffer.from([0x4b]) }], ["a place outside", { claim: { at: 0x7fffffff } }], ["another header", { localSig: 0x11111111 }], ["stored, two sizes", { method: 0, claim: { size: 3 } }]]) {
      const a = await one(f);
      assert.equal(await why(text(a, a.entries[0])), "corrupt", name);
    }
  });

  test("pipes, sockets and devices are no files", async () => {
    const a = await list(zip([0o010644, 0o020644, 0o060644, 0o140755, 0o100644].map((mode, i) => ({ name: `n${i}`, data: "x", mode }))));
    assert.deepEqual(a.entries.map((e) => e.kind), ["link", "link", "link", "link", "file"]);
  });

  test("links are listed and never followed; folders are told by their mark or their mode", async () => {
    const a = await list(zip([{ name: "to", data: "/etc/passwd", mode: 0o120777, method: 0 }, { name: "dir", mode: 0o040755, method: 0 }, { name: "run.sh", data: "#!", mode: 0o100755 }]));
    assert.deepEqual(a.entries.map((e) => e.kind), ["link", "folder", "file"]);
    assert.equal(await why(text(a, a.entries[0])), "corrupt");
  });

  test("the first 10,000 are listed, however many there are, and a card reads no more than a MiB of directory", async () => {
    const many = zip(Array.from({ length: 12_000 }, (_, i) => ({ name: `f/${String(i).padStart(90, "0")}.txt`, method: 0 })));
    const a = await list(many);
    assert.equal(a.entries.length, 10_000);
    assert.equal(a.more, 12_000);
    assert.equal(await why(list(many, { card: true })), "directory-too-large");
    assert.equal((await list(zip(launchKit()), { card: true })).entries.length, 17);
  });

  test("a read let go stops, and one that broke off is worth another try", async () => {
    const bytes = zip([{ name: "a.bin", data: Buffer.from(Array.from({ length: 3 * MiB }, (_, i) => (i * 2654435761) >>> 24)) }]);
    const ctl = new AbortController();
    const r = ranged(bytes);
    const a = await Z.openZip(r);
    const n = r.asked.length;
    const run = (async () => { for await (const _ of a.extract(a.entries[0], { most: 32 * MiB, signal: ctl.signal })) ctl.abort(); })();
    await assert.rejects(run, { name: "AbortError" });
    assert.ok(r.asked.length - n < 4, "the rest is never asked for");
    const down = { size: async () => bytes.length, read: async (x, y) => { if (x < 100) throw new TypeError("Failed to fetch"); return new Uint8Array(bytes.subarray(x, y)); } };
    const b = await Z.openZip(down);
    assert.equal(await why(text(b, b.entries[0])), "dropped");
    assert.equal(await why(Z.openZip({ size: async () => { throw new TypeError("no line"); } })), "dropped");
  });
});

test("the inflater is never handed more than a few KB at once: what it is handed it unpacks whole, before any of it is counted", async () => {
  const Real = globalThis.DecompressionStream;
  const fed = [];
  globalThis.DecompressionStream = class {
    constructor(form) {
      const real = new Real(form);
      const to = real.writable.getWriter();
      this.readable = real.readable;
      this.writable = new WritableStream({ write: (b) => (fed.push(b.byteLength), to.write(b)), close: () => to.close(), abort: (e) => to.abort(e) });
    }
  };
  try {
    const bomb = await list(zip([{ name: "bomb.txt", data: zeros(300), claim: { size: 1000 } }]));
    assert.equal(await why(text(bomb, bomb.entries[0])), "entry-too-large");
    // 32 MiB is 33 KB of it: the rest is never handed over.
    assert.ok(fed.length > 0 && Math.max(...fed) <= 4096, String(Math.max(...fed)));
    assert.ok(fed.reduce((a, b) => a + b, 0) < 80_000, `stopped near the most: ${fed.reduce((a, b) => a + b, 0)}`);
    fed.length = 0;
    const tgzBomb = gzipSync(Buffer.concat([tarHeader({ name: "z", size: 300 * MiB }), zeros(300), Buffer.alloc(1024)]));
    assert.equal(await why(untar(tgzBomb, "tar.gz", { cut: MiB })), "too-large-unpacked");
    assert.ok(Math.max(...fed) <= 4096 && fed.reduce((a, b) => a + b, 0) < 160_000);
  } finally {
    globalThis.DecompressionStream = Real;
  }
});

test("bytes made to open to nothing leave the page its turn, and stop when asked", async () => {
  // Empty stored blocks, none the last: in without end, nothing out.
  const nothing = Buffer.alloc(45 * MiB);
  for (let i = 0; i < nothing.length; i += 5) nothing.writeUInt16BE(0xffff, Math.min(i + 3, nothing.length - 2));
  const gz = Buffer.concat([gzipSync("").subarray(0, 10), nothing]);
  // A view, made before the clock starts: 45 MiB copied under it would be the page's time.
  const whole = new Uint8Array(gz.buffer, gz.byteOffset, gz.byteLength);
  const ways = {
    "a file of a zip": (signal) => (async () => { for await (const _ of Z.inflated(cut(nothing, MiB), "deflate-raw", signal)) assert.fail("it gives nothing"); })(),
    "a gzipped tar": (signal) => T.openTar(cut(gz, MiB), "tar.gz", { signal }),
    "one held whole": (signal) => INF.inflated(whole, "gzip", MiB, signal),
  };
  const Real = globalThis.DecompressionStream;
  // Node unpacks off the page's thread, so the page has turns there whether it is given them or not. A browser unpacks on
  // it: this one does, a tenth of a millisecond a piece (over a second for all of it), and gives nothing back.
  const OnThread = class extends TransformStream {
    constructor() {
      super({ transform() { for (const from = performance.now(); performance.now() - from < 0.1; ); } });
    }
  };
  try {
    for (const [where, Stream] of [["off the page's thread", Real], ["on the page's thread", OnThread]]) {
      globalThis.DecompressionStream = Stream;
      for (const [way, run] of Object.entries(ways)) {
        const name = `${way}, ${where}`;
        const ctl = new AbortController();
        let turns = 0;
        const began = performance.now();
        // Stopped by the page's second turn, not by a clock a busy machine can run out first: with no turns, nothing stops it.
        const tick = setInterval(() => {
          if (++turns >= 2) {
            clearInterval(tick);
            ctl.abort();
          }
        }, 1);
        try {
          await assert.rejects(run(ctl.signal), { name: "AbortError" }, name);
        } finally {
          clearInterval(tick);
        }
        assert.ok(performance.now() - began < 1500, `${name}: at once`);
        assert.ok(turns >= 2, `${name}: the page had ${turns} turns`);
      }
    }
  } finally {
    globalThis.DecompressionStream = Real;
  }
});

test("a drawing squeezed again inside an archive opens to no more than any other file there, and never by itself", async () => {
  const drawing = Buffer.concat([Buffer.from('<svg xmlns="http://www.w3.org/2000/svg">'), Buffer.alloc(40 * MiB, 32), Buffer.from("</svg>")]);
  const squeezed = gzipSync(drawing);
  const a = await list(zip([{ name: "a.svgz", data: squeezed }, { name: "b.txt", data: "words" }]));
  assert.equal(K.planOf(a.entries[0]), "read", "small, by what the archive says");
  assert.equal(K.firstShown(TR.treeOf(a.entries, false)).path, "b.txt");
  assert.equal(K.firstShown(TR.treeOf(a.entries.slice(0, 1), false)), null);
  // An `.svg` that proves to be gzipped is let go of, and no drawing is tried after it.
  const two = TR.treeOf((await list(zip([{ name: "a.svg", data: squeezed }, { name: "b.txt", data: "words" }]))).entries, false);
  assert.equal(K.firstShown(two).path, "a.svg");
  assert.equal(K.firstShown(two, false).path, "b.txt");
  assert.match(src("archive/EntryPane.tsx"), /unpackMost: \{ value: PREVIEW_ENTRY_MOST/);

  // Six times what is let through, so a reader that stops there leaves most of it unread, whatever the stream holds ahead.
  const bomb = gzipSync(Buffer.concat([Buffer.from('<svg xmlns="http://www.w3.org/2000/svg">'), Buffer.alloc(192 * MiB, 32), Buffer.from("</svg>")]));
  const Real = globalThis.DecompressionStream;
  let most = 0, fed = 0;
  globalThis.DecompressionStream = class {
    constructor(form) {
      const real = new Real(form);
      const to = real.writable.getWriter();
      this.readable = real.readable;
      this.writable = new WritableStream({ write: (b) => ((most = Math.max(most, b.byteLength)), (fed += b.byteLength), to.write(b)), close: () => to.close(), abort: (e) => to.abort(e) });
    }
  };
  try {
    await assert.rejects(SAFE.svgBytes(new Uint8Array(bomb), false, F.PREVIEW_ENTRY_MOST), SAFE.OpensPast);
    assert.ok(most > 0 && most <= 4096, `fed ${most} at once`);
    assert.ok(fed < bomb.length / 2, `the rest is never unpacked: fed ${fed} of ${bomb.length}`);
  } finally {
    globalThis.DecompressionStream = Real;
  }
  assert.equal((await SAFE.svgBytes(new Uint8Array(squeezed), false)).byteLength, drawing.length, "a file of its own keeps its own bound");
});

describe("a tar, as it comes", () => {
  const files = [{ name: "kit/", type: "5" }, { name: "kit/a.txt", data: "alpha" }, { name: "kit/b.bin", data: Buffer.alloc(3000, 9) }, { name: "kit/none" }];
  test("plain or gzipped, told by its bytes, cut anywhere", async () => {
    for (const [bytes, format] of [[tar(files), "tar"], [tgz(files), "tar.gz"], [tar(files), "tar.gz"], [tgz(files), "tar"]])
      for (const at of [1, 511, 513, 1 << 20]) {
        const a = await untar(bytes, format, { cut: at });
        assert.deepEqual(a.entries.map((e) => [e.path, e.kind, e.size]), [["kit", "folder", 0], ["kit/a.txt", "file", 5], ["kit/b.bin", "file", 3000], ["kit/none", "file", 0]], `${format} ${at}`);
        assert.equal(await text(a, a.entries[1]), "alpha");
        assert.equal((await F.blobOf(a.extract(a.entries[2], { most: MiB }))).size, 3000);
      }
  });

  test("long names: USTAR's prefix, PAX for one and for all, GNU's; and a size only PAX or base 256 can say", async () => {
    const long = `${"deep/".repeat(40)}name.txt`;
    const wide = Buffer.alloc(12);
    wide[0] = 0x80;
    wide[11] = 4;
    const a = await untar(tar([
      { name: "name.txt", prefix: "some/prefix", data: "1" },
      { name: "short", pax: { path: long }, data: "2" },
      { name: "cut", gnuLong: `gnu/${long}`, magic: "ustar  \0", data: "3" },
      { name: "sized", size: 0, pax: { size: "4" }, data: "four" },
      { name: "wide", sizeField: wide, data: "wide" },
      { name: "after", data: "5" },
    ], { global: { comment: "a commit" } }));
    assert.deepEqual(paths(a), ["some/prefix/name.txt", long, `gnu/${long}`, "sized", "wide", "after"]);
    assert.equal(await text(a, a.entries[3]), "four");
    assert.equal(await text(a, a.entries[4]), "wide");
    assert.equal(await text(a, a.entries[5]), "5");
    const all = await untar(tar([{ name: "x", data: "1" }], { global: { path: "said/for/all" } }));
    assert.deepEqual(paths(all), ["said/for/all"]);
  });

  test("links, devices and sparse files are listed and never opened; names that climb are cleaned", async () => {
    const a = await untar(tar([{ name: "s", type: "2", link: "/etc/passwd" }, { name: "h", type: "1", link: "../x" }, { name: "dev", type: "3" }, { name: "../../up.txt", data: "up" }, { name: "x", pax: { path: "/../abs.txt" }, data: "abs" }, { name: "sp", data: "z", pax: { "GNU.sparse.major": "1", "GNU.sparse.name": "holes.img", "GNU.sparse.realsize": "9000" } }, { name: "..", data: "" }]));
    assert.deepEqual(a.entries.map((e) => [e.path, e.kind, e.unsupported]), [["s", "link", null], ["h", "link", null], ["dev", "link", null], ["up.txt", "file", null], ["abs.txt", "file", null], ["holes.img", "file", "Sparse"]]);
    assert.deepEqual([await why(text(a, a.entries[0])), await why(text(a, a.entries[5]))], ["corrupt", "unsupported"]);
  });

  test("the most read, and the most it opens to, hold whatever it says", async () => {
    let given = 0;
    async function* endless() { for (;;) { given += MiB; yield new Uint8Array(MiB); } }
    assert.equal(await why(T.openTar(endless(), "tar")), "opened", "all blank: its end mark is its first two blocks");
    given = 0;
    async function* wide() { yield new Uint8Array(tarHeader({ name: "a", size: 8 ** 10 })); yield* endless(); }
    assert.equal(await why(T.openTar(wide(), "tar")), "too-large");
    assert.ok(given <= 51 * MiB, String(given));
    const bomb = gzipSync(Buffer.concat([tarHeader({ name: "zeros", size: 110 * MiB }), zeros(110), Buffer.alloc(1024)]));
    assert.ok(bomb.length < MiB);
    assert.equal(await why(untar(bomb, "tar.gz", { cut: 1 << 16 })), "too-large-unpacked");
    const near = gzipSync(Buffer.concat([tarHeader({ name: "zeros", size: 60 * MiB }), zeros(60), Buffer.alloc(1024)]));
    const a = await untar(near, "tar.gz", { cut: 1 << 16 });
    assert.equal(K.planOf({ ...a.entries[0], path: "zeros.txt" }), "big");
    assert.equal(await why(text(a, a.entries[0])), "entry-too-large");
  });

  test("cut short, no tar, or a header that does not add up", async () => {
    const whole = tar(files);
    for (const [name, bytes, format] of [["nothing", Buffer.alloc(0), "tar"], ["words", Buffer.from("words ".repeat(200)), "tar"], ["mid file", whole.subarray(0, 2500), "tar"], ["mid gzip", tgz(files).subarray(0, 90), "tar.gz"], ["a lone gzip", gzipSync("-- a dump\n".repeat(100)), "tar.gz"], ["a sum", tar([{ name: "a", sum: 1 }]), "tar"], ["a size below nothing", tar([{ name: "a", sizeField: Buffer.alloc(12, 255) }]), "tar"]])
      assert.equal(await why(untar(bytes, format)), "corrupt", name);
    assert.equal((await untar(tar(files, { end: false }))).entries.length, 4, "an end mark left off");
    assert.equal((await untar(Buffer.concat([tgz(files), Buffer.alloc(200)]), "tar.gz")).entries.length, 4, "padding after the gzip");
    assert.deepEqual((await untar(tar([]))).entries, []);
  });

  test("what is said for every entry after it is held to a name's worth, however often it is said", async () => {
    const said = (i) => tar([], { end: false, global: { [`k${i}`]: "v".repeat(400_000) } });
    assert.equal((await untar(Buffer.concat([said(1), said(1), said(1), said(1), tar([{ name: "a" }])]), "tar", { cut: 1 << 16 })).entries.length, 1, "the same one again takes no more");
    assert.equal(await why(untar(Buffer.concat([said(1), said(2), said(3), tar([{ name: "a" }])]), "tar", { cut: 1 << 16 })), "corrupt");
  });

  test("past 10,000 entries the rest are counted alone", async () => {
    const a = await untar(tar(Array.from({ length: 10_050 }, (_, i) => ({ name: `f${i}` }))), "tar", { cut: 1 << 16 });
    assert.equal(a.entries.length, 10_000);
    assert.equal(a.more, 10_050);
  });
});

describe("where its bytes come from", () => {
  const bytes = zip([{ name: "a.txt", data: "from afar" }, { name: "pad.bin", data: Buffer.alloc(200_000, 3), method: 0 }]);
  /** A stream address as the hub answers one: parts, its ticket good for `good` alone. */
  const hub = (body, { good = "/t1", flaky = 0, plain = false } = {}) => {
    const seen = [];
    let bad = flaky;
    return { seen, fetch: async (url, init) => {
      const range = /bytes=(\d+)-(\d+)/.exec(init.headers?.Range ?? "");
      seen.push([url, range ? [Number(range[1]), Number(range[2])] : null]);
      if (url !== good) return new Response("gone", { status: 404 });
      if (bad-- > 0) return new Response("", { status: 503 });
      if (!range || plain) return new Response(new Uint8Array(body), { status: 200, headers: { "content-length": String(body.length) } });
      const end = Math.min(Number(range[2]), body.length - 1);
      return new Response(new Uint8Array(body.subarray(Number(range[1]), end + 1)), { status: 206, headers: { "Content-Range": `bytes ${range[1]}-${end}/${body.length}` } });
    } };
  };
  const quick = { sleep: async () => undefined };

  test("a stream address, by parts: its ticket minted again when it ran out, a gateway's hiccup tried again", async () => {
    const h = hub(bytes, { good: "/t2", flaky: 1 });
    let minted = 0;
    const s = new S.ArchiveSource("/t1", { ...quick, fetch: h.fetch, remint: async () => (minted++, "/t2") });
    const a = await Z.openZip(s);
    assert.equal(await text(a, a.entries[0]), "from afar");
    assert.equal(minted, 1);
    assert.equal(s.url, "/t2");
    assert.ok(h.seen.every(([, r]) => r), "every read is a part");
  });

  test("a server that gives no parts is never read whole where the file is large", async () => {
    const h = hub(Buffer.alloc(9 * MiB), { plain: true });
    assert.equal(await why(Z.openZip(new S.ArchiveSource("/t1", { ...quick, fetch: h.fetch }))), "dropped");
    const small = hub(bytes, { plain: true });
    assert.equal((await Z.openZip(new S.ArchiveSource("/t1", { ...quick, fetch: small.fetch }))).entries.length, 2);
  });

  test("a tar past the most is refused before its body is read, from an address, a range and a Blob", async () => {
    let pulled = 0;
    const fetch = async () => new Response(new ReadableStream({ pull(c) { pulled++; c.enqueue(new Uint8Array(1024)); } }, { highWaterMark: 0 }), { status: 200, headers: { "content-length": String(60 * MiB) } });
    const ctl = new AbortController();
    const open = (s) => why(T.openTar(s.pieces(F.TAR_MOST, ctl.signal), "tar.gz"));
    assert.equal(await open(new S.ArchiveSource("/t1", { ...quick, fetch })), "too-large");
    assert.equal(pulled, 0);
    let whole = 0;
    const url = LB.holdLocalRange({ probe: async () => ({ size: 60 * MiB, mime: "", block0: new Uint8Array() }), readRange: async () => new Uint8Array(), readAll: async () => (whole++, new Blob()) }, () => undefined);
    assert.equal(await open(new S.ArchiveSource(url)), "too-large");
    assert.equal(whole, 0);
    LB.dropLocalFile(url);
  });

  test("bytes held here, and a range read over a line, are read from here and never fetched", async () => {
    const fetch = () => assert.fail("fetched");
    const held = LB.holdLocalFile(new Blob([bytes]), { name: "kit.zip" });
    const range = LB.holdLocalRange({ probe: async () => ({ size: bytes.length, mime: "", block0: new Uint8Array() }), readRange: async (a, b) => new Uint8Array(bytes.subarray(a, b)), readAll: async () => new Blob([bytes]) }, () => undefined);
    for (const url of [held, range]) {
      const a = await Z.openZip(new S.ArchiveSource(url, { fetch }));
      assert.equal(await text(a, a.entries[0]), "from afar");
      LB.dropLocalFile(url);
    }
  });

  test("a part that is not the one asked for, or longer than it says, is never taken as if it were", async () => {
    const body = Buffer.alloc(3 * MiB, 7);
    let pulled = 0;
    const endless = () => new ReadableStream({ pull(c) { pulled += 65_536; c.enqueue(new Uint8Array(65_536)); } }, { highWaterMark: 0 });
    /** The first part as it should be; those after it as `then` gives them. */
    const after = (then) => async (_url, init) => {
      const [, a, b] = /bytes=(\d+)-(\d+)/.exec(init.headers.Range).map(Number);
      if (a > 0) return then(a, b);
      return new Response(new Uint8Array(body.subarray(a, b + 1)), { status: 206, headers: { "Content-Range": `bytes ${a}-${b}/${body.length}` } });
    };
    const part = (range, b = new Uint8Array(100)) => new Response(b, { status: 206, headers: range ? { "Content-Range": range } : {} });
    const lies = {
      "no Content-Range": () => part(null),
      "words for one": () => part("bytes */100"),
      "another start": (a, b) => part(`bytes ${a - 1}-${b - 1}/${body.length}`),
      "a longer part": (a, b) => part(`bytes ${a}-${b + 1}/${body.length}`),
      "a body that never ends": (a, b) => part(`bytes ${a}-${b}/${body.length}`, endless()),
    };
    for (const [name, then] of Object.entries(lies)) {
      pulled = 0;
      const s = new S.ArchiveSource("/t1", { ...quick, fetch: after(then) });
      assert.equal(await s.size(), body.length);
      await assert.rejects(s.read(MiB, MiB + 1000), undefined, `${name}, for an archive`);
      const pdf = new PR.RangeReader("/t1", { ...quick, retryDelays: [], fetch: after(then) });
      await pdf.open();
      await assert.rejects(pdf.read(MiB, MiB + 1000), undefined, `${name}, for a PDF`);
      assert.ok(pulled <= 4 * 65_536, `${name}: ${pulled} bytes taken`);
    }
    // The first part, forged: no part of an archive's is read on from it, and its fallback is held to what is read whole.
    for (const first of [() => part(null, endless()), () => part(`bytes 0-65535/${body.length}`, endless()), () => new Response(endless(), { status: 200, headers: { "content-length": "100" } })]) {
      pulled = 0;
      assert.equal(await why(Z.openZip(new S.ArchiveSource("/t1", { ...quick, fetch: async () => first() }))), "dropped");
      assert.ok(pulled <= 9 * MiB, String(pulled));
    }
  });

  test("a ticket that runs out as the file moves to pill.link: read on from there, whoever hears of it first, and never fetched", async () => {
    const kit = zip([{ name: "a.bin", data: Buffer.alloc(300_000, 1), method: 0 }, { name: "note.txt", data: "here" }, { name: "z.bin", data: Buffer.alloc(300_000, 2), method: 0 }]);
    const archives = { zip: kit, tar: tar([{ name: "note.txt", data: "here" }]) };
    for (const [kind, body] of Object.entries(archives))
      for (const first of ["the reader", "the view"]) {
        const at = `${kind}, ${first} first`;
        const h = hub(body, { good: "/t1" });
        let out = kind === "tar";
        const fetch = async (url, init) => {
          assert.equal(url, "/t1", `${at}: ${url} is never fetched`);
          return out ? new Response("", { status: 404 }) : h.fetch(url, init);
        };
        const range = new RR.RelayRangeSource(async (from, n) => ({ bytes: new Uint8Array(body.subarray(from, from + n)), size: body.length }));
        const local = LB.holdLocalRange(range, () => range.close());
        let minted = 0;
        const s = new S.ArchiveSource("/t1", { ...quick, fetch, remint: async () => {
          minted++;
          if (first === "the view") s.adopt(local);
          await new Promise((r) => setTimeout(r, 1));
          return local;
        } });
        const a = kind === "zip" ? await Z.openZip(s) : await T.openTar(s.pieces(F.TAR_MOST, new AbortController().signal), "tar");
        out = true;
        const note = a.entries.find((e) => e.path === "note.txt");
        // Several at once wait on the one address.
        assert.deepEqual(await Promise.all([text(a, note), text(a, note)]), ["here", "here"], at);
        if (first === "the reader") s.adopt(local);
        assert.equal(await text(a, note), "here", `${at}: and after`);
        assert.equal(minted, 1, at);
        assert.equal(s.url, local, at);
        assert.equal(s.reminting, false, at);
        LB.dropLocalFile(local);
      }
    // A PDF's reader, which the same address may be given to, fetches none either.
    const asked = [];
    const pdf = new PR.RangeReader("/t1", { ...quick, retryDelays: [], fetch: async (url) => (asked.push(url), new Response("", { status: 404 })), remint: async () => "local:range-9" });
    await assert.rejects(pdf.open());
    assert.deepEqual(asked, ["/t1"]);
  });

  test("a file on its way to being saved is read to its end over a relay, though its view lets go of the address", async () => {
    const big = Buffer.from(Array.from({ length: 4 * MiB }, (_, i) => (i * 2654435761) >>> 24));
    const kit = zip([{ name: "big.bin", data: big, method: 0 }, { name: "note.txt", data: "here" }]);
    const fetch = () => assert.fail("an address held here is never fetched");
    const open = async () => {
      const range = new RR.RelayRangeSource(async (at, n) => (await new Promise((r) => setTimeout(r, 2)), { bytes: new Uint8Array(kit.subarray(at, at + n)), size: kit.length }));
      const url = LB.holdLocalRange(range, () => range.close());
      const s = new S.ArchiveSource(url, { ...quick, fetch });
      return { range, url, s, a: await Z.openZip(s) };
    };
    /** Reads the big one, its view gone a MiB in. */
    const run = async ({ url, s, a }) => {
      const parts = [];
      let got = 0;
      for await (const b of a.extract(a.entries[0], { most: 32 * MiB })) {
        parts.push(b);
        if (got < MiB && (got += b.byteLength) >= MiB) (LB.dropLocalFile(url), s.close());
      }
      return Buffer.concat(parts);
    };
    const kept = await open();
    const done = kept.s.keep();
    assert.ok((await run(kept)).equals(big), "whole");
    assert.equal(LB.localRangeOf(kept.url), null, "and nothing new finds the address");
    assert.equal(kept.range.isClosed, false, "open while it is kept");
    done();
    done();
    assert.equal(kept.range.isClosed, true, "closed as the last lets go");
    // Not kept, it ends where its view did: never on to a fetch of `local:…`.
    const left = await open();
    await assert.rejects(run(left));
    assert.equal(left.range.isClosed, true);
    // Let go of before it was ever read.
    assert.equal(await why(Z.openZip(new S.ArchiveSource(left.url, { ...quick, fetch }))), "dropped");
    assert.equal(await why(Z.openZip(new S.ArchiveSource("blob:https://x/gone", { ...quick, fetch }))), "dropped");
    // A fresh address while one is being saved: the new one is held, the old let go of.
    const [one, two] = [await open(), await open()];
    const over = one.s.keep();
    one.s.adopt(two.url);
    LB.dropLocalFile(one.url);
    LB.dropLocalFile(two.url);
    assert.deepEqual([one.range.isClosed, two.range.isClosed], [true, false]);
    assert.equal(await text(one.a, one.a.entries[1]), "here");
    over();
    assert.equal(two.range.isClosed, true);
  });

  test("closed, its reads end", async () => {
    const h = hub(bytes);
    const s = new S.ArchiveSource("/t1", { ...quick, fetch: h.fetch });
    const a = await Z.openZip(s);
    s.close();
    await assert.rejects(text(a, a.entries[1]), { name: "AbortError" });
  });
});

describe("the list", () => {
  const kit = async () => (await list(zip(launchKit()))).entries;
  test("folders first, names as they are read, macOS's own files left out and counted", async () => {
    const t = TR.treeOf(await kit(), false);
    assert.deepEqual(t.top.map((n) => n.name), ["brand", "docs", "site", "firmware.bin", "old-assets.zip", "README.md"]);
    assert.equal(t.counts.files, 14);
    assert.equal(t.counts.folders, 4);
    assert.equal(t.hidden, 3);
    const all = TR.treeOf(await kit(), true);
    assert.equal(all.counts.files, 17);
    const numbered = TR.treeOf(["p10", "p2", "P1"].map((path, id) => ({ id, path, kind: "file", size: 1, encrypted: false, unsupported: null })), false);
    assert.deepEqual(numbered.top.map((n) => n.name), ["P1", "p2", "p10"]);
    const only = TR.treeOf([{ id: 0, path: "__MACOSX/._a", kind: "file", size: 1, encrypted: false, unsupported: null }], false);
    assert.equal(only.onlyNoise, true);
    assert.equal(only.files.length, 1, "never falsely empty");
  });

  test("a run of single folders is one row; a small archive starts open, a large one at its lone root", () => {
    const f = (path, id) => ({ id, path, kind: "file", size: 1, encrypted: false, unsupported: null });
    const t = TR.treeOf(["src/main/java/A.java", "src/main/java/B.java"].map(f), false);
    assert.deepEqual(TR.rowsOf(t, TR.openAtFirst(t)).map((r) => [r.node.name, r.depth, r.at, r.of]), [["src/main/java", 0, 1, 1], ["A.java", 1, 1, 2], ["B.java", 1, 2, 2]]);
    assert.equal(t.counts.folders, 3);
    assert.deepEqual(TR.foldersOver(t.files[0]), [t.top[0].id]);
    const large = TR.treeOf(Array.from({ length: 60 }, (_, i) => f(`root/d${i % 6}/f${i}.txt`, i)), false);
    assert.equal(TR.rowsOf(large, TR.openAtFirst(large)).length, 7);
    const proto = TR.treeOf(["__proto__/a", "constructor/b"].map(f), false);
    assert.equal(proto.files.length, 2);
    // What macOS left is shown closed, wherever it is asked for; where there is nothing else, open as any other.
    const noisy = (paths) => { const n = TR.treeOf(paths.map((path, id) => ({ id, path, kind: "file", size: 1, encrypted: false, unsupported: null })), true); return [...TR.openAtFirst(n)]; };
    assert.deepEqual(noisy(["d/a.txt", "__MACOSX/d/._a.txt"]), ["d:d"]);
    assert.deepEqual(noisy(["__MACOSX/._a.txt"]), ["d:__MACOSX"]);
    // Looked for once while nothing opens by itself, not at each width the list is given.
    assert.match(src("archive/ArchiveView.tsx"), /const waits = createMemo\(\(\) => split\(\) && chosen\(\) === null\);\s*createEffect\(\s*\(\) => \(waits\(\) \?/);
  });

  test("a tar made on a Mac: each file's twin is macOS's own, left out and counted", () => {
    const t = TR.treeOf(["a.txt", "._a.txt", "d/._b.png", "d/b.png", "._.DS_Store", ".DS_Store", ".env", "a._b"].map((path, id) => ({ id, path, kind: "file", size: 1, encrypted: false, unsupported: null })), false);
    assert.deepEqual(t.files.map((n) => n.path).sort(), [".env", "a._b", "a.txt", "d/b.png"]);
    assert.equal(t.hidden, 4);
  });

  test("a link counts as a file, in the figures as in the filter", () => {
    const t = TR.treeOf([["a", "file"], ["b", "link"]].map(([path, kind], id) => ({ id, path, kind, size: kind === "file" ? 5 : 0, encrypted: false, unsupported: null })), false);
    assert.deepEqual([t.counts.files, t.files.length, t.counts.size], [2, 2, 5]);
  });

  test("no more than 20,000 folders are built, and every file is still listed", () => {
    const entries = Array.from({ length: 10_000 }, (_, i) => ({ id: i, path: `${Array.from({ length: 31 }, (_, k) => `${i}-${k}`).join("/")}/f${i}`, kind: "file", size: 1, encrypted: false, unsupported: null }));
    const t = TR.treeOf(entries, false);
    assert.equal(t.counts.folders, TR.FOLDERS_MOST);
    assert.equal(t.files.length, 10_000);
    assert.equal(t.files.find((n) => n.entry.id === 9_999).path, entries[9_999].path);
    // A folder of its own past the most never takes another's place.
    const more = TR.treeOf([...entries, { id: 10_000, path: "late/one", kind: "folder", size: 0, encrypted: false, unsupported: null }], false);
    assert.equal(more.counts.folders, TR.FOLDERS_MOST);
  });

  test("the filter: every word somewhere in the path, a name's own first, what matched marked", async () => {
    const t = TR.treeOf(await kit(), false);
    const found = (q) => TR.matchesOf(t, TR.wordsOf(q)).map((r) => r.node.path);
    assert.deepEqual(found("site  PR"), ["site/data/pricing.csv"]);
    assert.deepEqual(found("brief"), ["docs/brief.pdf"]);
    assert.deepEqual(found("brand"), ["brand/hero.png", "brand/mark.svg"]);
    assert.deepEqual(found("nope"), []);
    assert.deepEqual(TR.marksIn("pricing.csv", ["pri", "csv"]), [{ text: "pri", on: true }, { text: "cing.", on: false }, { text: "csv", on: true }]);
    assert.deepEqual(TR.marksIn("İx", ["x"]), [{ text: "İx", on: false }]);
  });

  test("what opens first: a README, else index.html, else the first there is to read, never a heavy, locked or hidden one", async () => {
    const e = (path, over = {}, id = path) => ({ id, path, kind: "file", size: 10, encrypted: false, unsupported: null, ...over });
    const first = (...es) => K.firstShown(TR.treeOf(es, false))?.path ?? null;
    assert.equal(first(...(await kit())), "README.md");
    assert.equal(first(e("a.ts"), e("index.html")), "index.html");
    assert.equal(first(e("kit/a.ts"), e("kit/readme")), "kit/readme");
    assert.equal(first(e("a/deep.md"), e("z.csv")), "z.csv");
    assert.equal(first(e(".env"), e("film.mp4"), e("x.glb"), e("s.pdf", { encrypted: true }), e("b.csv", { size: 9 * MiB }), e("in.zip"), e("raw.bin"), e("l.md", { kind: "link" })), null);
  });

  test("what is shown of each", () => {
    const e = (path, over = {}) => K.planOf({ id: 0, path, kind: "file", size: 10, encrypted: false, unsupported: null, ...over });
    const off = OF.archivesOfferedBy(() => true);
    assert.deepEqual(["a.md", "a.zip", "a.tar.gz", "a.7z", "a.bin", "LICENSE", ".gitignore", "a.docx", "a.gz"].map((p) => e(p)), ["read", "nested", "nested", "nested", "none", "read", "read", "read", "none"]);
    off();
    assert.equal(e("a.zip", { encrypted: true }), "encrypted");
    assert.equal(e("a.md", { unsupported: "LZMA" }), "unsupported");
    assert.equal(e("a.md", { size: 0 }), "empty");
    assert.equal(e("a.mp4", { size: 33 * MiB }), "big");
    const film = { id: 0, path: "a.mp4", kind: "file", size: 200 * MiB, encrypted: false, unsupported: null };
    assert.equal(K.savable(film), true);
    assert.equal(K.savable(film, null, F.SAVE_ENTRY_MOST_TOUCH), false, "a phone makes no file that large in memory");
  });
});

describe("the open file keeps to itself", () => {
  const pane = src("archive/EntryPane.tsx");
  test("its bytes are held as any read over a line are, and nothing in an archive is a page of the app's", () => {
    for (const [name, is] of [["a.html", "application/octet-stream"], ["a.xhtml", "application/octet-stream"], ["a.xml", "application/octet-stream"], ["a.png", "image/png"]]) {
      const url = LB.holdLocalFile(new Blob(["<script>1</script>"]), { name, type: K.entryMime(name) });
      assert.equal(LB.localFileOf(url).type, is, name);
      LB.dropLocalFile(url);
      assert.equal(LB.localFileOf(url), null);
    }
    const svg = LB.holdLocalFile(new Blob(["<svg/>"]), { name: "a.svg", type: K.entryMime("a.svg") });
    assert.match(svg, /^local:svg-/);
    LB.dropLocalFile(svg);
    assert.match(pane, /onCleanup\(\(\) => dropLocalFile\(url\)\)/);
  });

  test("its viewer reads alone, and tells the surface nothing", () => {
    assert.match(pane, /readOnly=\{true\}\s+notes=\{\[\]\}/);
    assert.match(pane, /notesOpen=\{false\}/);
    for (const say of ["onSelectAnchor", "onNoteSelect", "onSaveStateChange", "onOutlineChange"]) assert.match(pane, new RegExp(`${say}=\\{nothing\\}`));
    assert.match(pane, /saveSink: \{ value: null/);
    assert.match(pane, /"remintFileUrl", "navMount", "guardClose", "flushEdits"\]\.map\(\(k\) => \[k, \{ value: undefined/);
    assert.match(pane, /"registerFind", "findBarMount", "findFootMount"\] as const\)\.map\(\(k\) => \[k, \{ get: \(\) => \(props\.alone \? outer\?\.\[k\] : undefined\)/);
    assert.match(src("archive/ArchiveView.tsx"), /useViewerSaveState\(props\)/);
  });

  test("one Download: the head's steps aside for a card that has one, and every such button says so", () => {
    const css = src("archive/archive.css");
    assert.match(css, /\.dlva-preview:has\(\.dlv-fallback-actions \[data-download\]\) \.dlva-dl\{display:none\}/);
    assert.match(css, /\.dlva-preview\{container:dlv\/inline-size/);
    assert.match(css, /\.dla\.dlva\{[^}]*container:dlva\/inline-size/);
    assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), /--dlv-on/);
    assert.match(src("FallbackCard.tsx"), /data-download="" aria-disabled=\{host\?\.downloading/);
  });
});
