// Saving a file (`files/download.ts`): one way for every screen, on every device. A desktop browser clicks a link it
// attached to the page; an iPhone or iPad (iPadOS's "Macintosh" with touch points too) hands the share sheet a File, holds
// it for the next tap when the tap that asked is too long ago, and hands anything over 80 MiB to Safari's own download
// without reading it into the page; the iOS and Android apps save natively, from the hub's address or in 512 KiB pieces.
//
//   node --test src/files/download.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { loadMany } from "../../test/ts.mjs";

const STUBS = {
  "../sync": "const read = (...a) => globalThis.__dl.read(...a), the = () => globalThis.__dl.the();",
};
/** The app's toasts (`kit/Toast`), which `download.ts` loads when one is first shown: stand-ins that keep what they did. */
const KIT = `data:text/javascript,${encodeURIComponent("const did = (...a) => void globalThis.__kit.push(a); export const toast = (t) => did('up', t.id), updateToast = (id) => did('moved', id), dismissToast = (id) => did('down', id);")}`;
registerHooks({ resolve: (spec, ctx, next) => (spec === "../kit/Toast" ? { url: KIT, shortCircuit: true } : next(spec, ctx)) });
const [D0, N, W, SS, L, I] = await loadMany(["files/download", "platform/native", "platform/web", "files/streamSave", "deliverables/localBytes", "md/imageRef"], STUBS);
// Saving by a ticket is `streamSave.ts`'s; everything else here is `download.ts`'s (one copy of each, shared).
const D = { ...D0, saveStreamTarget: SS.saveStreamTarget };

const ORIGIN = "https://pill.example";
const TICKET = "b".repeat(64);
const HUB_URL = `${ORIGIN}/files/stream/${TICKET}`;
const MiB = 1024 * 1024;
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1";
const IPADOS = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15";
/** The app's `connect-src` as a stand-in: a `blob:` or `data:` fetch is refused, as WebKit refuses it. */
const cspFetch = (url) => {
  if (!/^https?:/i.test(url)) throw new TypeError("CSP blocked");
  return hubFile("x");
};
const hubFile = (body = "", extra = {}) => new Response(body, { status: 200, headers: { "content-disposition": 'attachment; filename="x"', ...extra } });

/**
 * A page for a save to run in: its device (`nav`, `platform`), its links (`clicked`, `appended`), its timers (run by
 * hand), its fetches, and the hub's reads (`tickets`: what `files.stream_ticket` answers). `kit`: its toasts are the
 * app's own (`KIT`), not the page's lists.
 */
function page({ nav = { userAgent: "Mozilla/5.0 (X11; Linux x86_64) Chrome/131" }, platform, fetched = () => hubFile("x"), ticket = { size: 1234, media_type: "video/mp4", name: "clip.mp4" }, media, kit = false } = {}) {
  const s = { clicked: [], appended: [], removed: 0, fetches: [], timers: [], revoked: [], asked: [], toasts: [], updates: [], dismissed: [], now: 1_000_000 };
  globalThis.__dl = {
    toasts: s.toasts,
    dismissed: s.dismissed,
    the: () => ({ status: { line: "open", directHttpOrigin: ORIGIN } }),
    read: async (name, args) => (s.asked.push([name, args]), { url_path: `/files/stream/${TICKET}`, ...ticket }),
  };
  globalThis.location = { origin: ORIGIN };
  // `answers` (the HEAD check) reads the page's own `fetch`.
  globalThis.fetch = async (url, init = {}) => (s.fetches.push([init.method ?? "GET", String(url)]), fetched(String(url), init));
  let blobs = 0;
  if (kit) D.setDownloadEnv({})();
  D.setDownloadEnv({
    platform: () => platform ?? W.createWebBridge({}),
    navigator: () => nav,
    matchMedia: media ? (q) => ({ matches: media(q) }) : undefined,
    document: () => ({
      createElement: () => ({
        href: "",
        download: "",
        rel: "",
        target: "",
        click() {
          s.clicked.push({ href: this.href, download: this.download, rel: this.rel, target: this.target, attached: s.appended.includes(this) });
        },
        remove() {
          s.removed++;
        },
      }),
      body: { append: (a) => s.appended.push(a) },
    }),
    fetch: globalThis.fetch,
    now: () => s.now,
    setTimeout: (fn, ms) => (s.timers.push({ fn, ms, done: false }), s.timers.length),
    clearTimeout: (id) => s.timers[id - 1] && (s.timers[id - 1].done = true),
    createObjectURL: (b) => ((s.lastBlob = b), `blob:${ORIGIN}/${++blobs}`),
    revokeObjectURL: (u) => s.revoked.push(u),
    ...(kit ? {} : { toast: (t) => s.toasts.push(t), updateToast: (id, patch) => s.updates.push([id, patch]), dismissToast: (id) => s.dismissed.push(id) }),
  });
  /** Runs every timer set for `ms`, as if that long went by. */
  s.run = (ms) => {
    for (const t of s.timers) if (t.ms === ms && !t.done) (t.done = true), t.fn();
  };
  return s;
}

/** A share sheet: records what it was handed; `fail` names the error it throws (`AbortError`, `NotAllowedError`). */
function sheet(nav, { fail, canShare = () => true } = {}) {
  const shared = [];
  let failing = fail;
  nav.canShare = (d) => canShare(d.files?.[0]);
  nav.share = async (d) => {
    shared.push(d);
    if (failing) {
      const e = new Error(failing);
      e.name = failing;
      failing = undefined;
      throw e;
    }
  };
  return shared;
}

// ------------------------------------------------------------------ the device

test("an iPhone, an iPad, and iPadOS's Macintosh with touch points are Apple touch devices; a Mac and Android are not", () => {
  assert.equal(D.isAppleTouch({ userAgent: IPHONE }), true);
  assert.equal(D.isAppleTouch({ userAgent: "Mozilla/5.0 (iPad; CPU OS 16_7 like Mac OS X)" }), true);
  assert.equal(D.isAppleTouch({ userAgent: IPADOS, maxTouchPoints: 5 }), true, "iPadOS 13+ says it is a Mac");
  assert.equal(D.isAppleTouch({ userAgent: IPADOS, maxTouchPoints: 0 }), false, "a Mac");
  assert.equal(D.isAppleTouch({ userAgent: IPADOS }), false);
  assert.equal(D.isAppleTouch({ userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel 9)", maxTouchPoints: 5 }), false);
  assert.equal(D.isAppleTouch(undefined), false);
});

test("the installed web app is told by navigator.standalone or its display mode", () => {
  page({ media: (q) => q === "(display-mode: standalone)" });
  assert.equal(D.isStandalonePwa({}), true);
  page({ media: () => false });
  assert.equal(D.isStandalonePwa({ standalone: true }), true);
  assert.equal(D.isStandalonePwa({}), false);
  page();
  assert.equal(D.isStandalonePwa({}), false, "no matchMedia");
});

test("a file's type: the one given, else (none, or generic bytes) its name's ending, else generic", () => {
  assert.equal(D.inferMime("a.pdf", "application/pdf"), "application/pdf");
  assert.equal(D.inferMime("a.pdf", "application/octet-stream"), "application/pdf");
  assert.equal(D.inferMime("clip.MOV"), "video/quicktime");
  assert.equal(D.inferMime("IMG_1.heic", ""), "image/heic");
  assert.equal(D.inferMime("deck.pptx"), "application/vnd.openxmlformats-officedocument.presentationml.presentation");
  assert.equal(D.inferMime("notes.md", null), "text/markdown");
  assert.equal(D.inferMime("blob", undefined), "application/octet-stream");
  assert.equal(D.inferMime("x.bin", " Text/CSV "), "text/csv");
});

/** Names whose endings are what every object inherits: no table's own. */
const INHERITED = ["foo.constructor", "foo.__proto__"];

test("an ending every object inherits is no table's: the type is generic, or the one given", () => {
  for (const name of INHERITED) {
    assert.equal(D.inferMime(name), "application/octet-stream", name);
    assert.equal(D.inferMime(name, "application/octet-stream"), "application/octet-stream", name);
    assert.equal(D.inferMime(name, "text/plain"), "text/plain", name);
  }
});

test("a picture's source with such an ending is a file to link to, never drawn", () => {
  for (const name of INHERITED) assert.deepEqual(I.imageRef(name), { kind: "file", path: name, name, picture: false });
});

test("a file whose ending every object inherits is saved as any other, under its own name", async () => {
  for (const name of INHERITED) {
    for (const mime of [undefined, "application/octet-stream", "text/plain"]) {
      const s = page({ fetched: () => hubFile("words") });
      assert.equal(await D.saveDirectUrl(HUB_URL, name, { mime, size: 5, attachment: true }), "saved", `${name} ${mime}`);
      assert.equal(s.clicked.length, 1, `${name} ${mime}`);
      assert.equal(s.clicked[0].download, name, `${name} ${mime}`);
    }
  }
});

test("a saved file's name: its last part only, no control or bidi characters, no leading dot, its ending kept when cut", () => {
  assert.equal(N.cleanFileName("../../etc/passwd"), "passwd");
  assert.equal(N.cleanFileName("C:\\Users\\me\\report.pdf"), "report.pdf");
  assert.equal(N.cleanFileName("in\u202Egnp.exe"), "ingnp.exe", "a name that reads backwards");
  assert.equal(N.cleanFileName("bad\u0000\u0007name.txt"), "badname.txt");
  assert.equal(N.cleanFileName(".env"), "env");
  assert.equal(N.cleanFileName("..."), "file");
  assert.equal(N.cleanFileName(""), "file");
  assert.equal(N.cleanFileName(null), "file");
  assert.equal(N.cleanFileName('a<b>:"c"|?*.txt'), "a_b___c____.txt");
  const long = N.cleanFileName(`${"x".repeat(400)}.mp4`);
  assert.equal(long.length, 180);
  assert.ok(long.endsWith(".mp4"));
});

// ------------------------------------------------------------------ a desktop browser

test("a desktop browser saves bytes by a link attached to the page, clicked, taken off, its address let go a minute later", async () => {
  const s = page();
  assert.equal(await D.saveFileData({ data: new TextEncoder().encode("a,b\n1,2\n"), name: "rows.csv", mime: "text/csv" }), "saved");
  assert.deepEqual(s.clicked, [{ href: `blob:${ORIGIN}/1`, download: "rows.csv", rel: "noopener noreferrer", target: "", attached: true }]);
  assert.equal(s.removed, 1);
  assert.equal(s.lastBlob.type, "text/csv");
  assert.deepEqual(s.revoked, []);
  s.run(D.BLOB_REVOKE_MS);
  assert.deepEqual(s.revoked, [`blob:${ORIGIN}/1`]);
  assert.deepEqual(s.toasts, []);
});

test("a name with no ending takes its type's (a diagram titled Flow is Flow.svg)", async () => {
  const s = page();
  await D.saveFileData({ data: new Blob(["<svg/>"], { type: "image/svg+xml" }), name: "Flow" });
  assert.equal(s.clicked[0].download, "Flow.svg");
  await D.saveDirectUrl("data:application/pdf;base64,JVBERi0=", "Spec");
  assert.equal(s.clicked[1].download, "Spec.pdf");
  // A CAD file titled for people opens in a CAD program once saved; a name with an ending keeps it.
  const saved = async (name, mime) => (await D.saveFileData({ data: new Uint8Array([1]), name, mime }), s.clicked.at(-1).download);
  assert.equal(await saved("Mounting bracket", "model/step"), "Mounting bracket.step");
  assert.equal(await saved("Mounting bracket", "application/step"), "Mounting bracket.step");
  assert.equal(await saved("Housing", "model/iges"), "Housing.iges");
  assert.equal(await saved("Floor plan", "image/vnd.dxf"), "Floor plan.dxf");
  assert.equal(await saved("Floor plan", "image/x-dxf"), "Floor plan.dxf");
  assert.equal(await saved("Floor plan", "image/vnd.dwg"), "Floor plan.dwg");
  assert.equal(await saved("Hinge pin.stp", "model/step"), "Hinge pin.stp");
  // And a model the 3D view draws.
  for (const [mime, e] of [["model/gltf-binary", "glb"], ["model/gltf+json", "gltf"], ["model/stl", "stl"], ["application/sla", "stl"], ["model/obj", "obj"], ["model/ply", "ply"]]) assert.equal(await saved("Bracket", mime), `Bracket.${e}`, mime);
});

/** What a name is saved as on a desktop browser. */
const savedAs = async (name, mime) => {
  const s = page();
  await D.saveFileData({ data: new Uint8Array([1]), name, mime });
  return s.clicked[0].download;
};

test("a version, a date or a title's own words after a dot are no ending: the type's is added", async () => {
  for (const [name, mime, want] of [
    ["Bracket v1.2", "model/step", "Bracket v1.2.step"],
    ["Bracket.final", "model/step", "Bracket.final.step"],
    ["Bracket v1.2 final", "application/step; charset=binary", "Bracket v1.2 final.step"],
    ["Site 2026.12", "image/vnd.dwg", "Site 2026.12.dwg"],
    ["Release v2.0", "text/markdown", "Release v2.0.md"],
    ["Board deck.final", "application/pdf", "Board deck.final.pdf"],
    ["Acme Inc.Q1", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "Acme Inc.Q1.xlsx"],
    ["Bracket.step.v2", "model/step", "Bracket.step.v2.step"],
  ])
    assert.equal(await savedAs(name, mime), want);
});

test("a name's real ending is kept, never doubled: its type's, another of the same type, or one its type goes by", async () => {
  for (const [name, mime] of [
    ["Bracket v1.2.step", "model/step"],
    ["Bracket.STP", "model/step"],
    ["Site.dwg", "image/vnd.dxf"],
    ["photo.jpeg", "image/jpeg"],
    ["photo.jfif", "image/jpeg"],
    ["clip.m4v", "video/mp4"],
    ["model.xlsm", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
    ["app.apk", "application/zip"],
    ["backup.tgz", "application/gzip"],
    ["feed.rss", "application/xml"],
    ["main.rs", "text/markdown"],
    ["Bracket.final", "application/octet-stream"],
    ["Bracket.final", "application/x-unknown"],
  ])
    assert.equal(await savedAs(name, mime), name, `${name}, ${mime}`);
});

test("a type the hub told by a file's first bytes never adds a second ending: a camera's raw, UTF-16 text, an add-in", async () => {
  const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
  const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
  for (const [name, mime] of [
    ["IMG_0001.CR3", "video/mp4"],
    ["DSC_0001.NEF", "image/tiff"],
    ["IMG_0001.CR2", "image/tiff"],
    ["DSC_0001.ARW", "image/tiff"],
    ["MVI_0001.THM", "image/jpeg"],
    ["IMG_0001.HIF", "image/heic"],
    ["DSC_0001.HIF", "image/heif"],
    ["out.log", "audio/mpeg"],
    ["settings.reg", "audio/mpeg"],
    ["clip.qt", "video/quicktime"],
    ["take.wave", "audio/wav"],
    ["song.mp2", "audio/mpeg"],
    ["addin.xlam", XLSX],
    ["addin.ppam", PPTX],
    ["backup.wbk", "application/msword"],
    ["Bracket.stpx", "model/step"],
  ])
    assert.equal(await savedAs(name, mime), name, `${name}, ${mime}`);
  // A number is still no ending of theirs, nor a title's own word one of a type with its own.
  for (const [name, mime, want] of [
    ["Demo v1.2", "video/mp4", "Demo v1.2.mp4"],
    ["Interview 2026.12", "audio/mpeg", "Interview 2026.12.mp3"],
    ["Scan v1.2", "image/tiff", "Scan v1.2.tif"],
    ["Photo", "image/heic", "Photo.heic"],
    ["Photo", "Image/HEIF; charset=binary", "Photo.heif"],
    ["Photo 2026.12", "image/heic", "Photo 2026.12.heic"],
    ["Bracket v1.2", "model/step", "Bracket v1.2.step"],
    ["Bracket.final", "model/step", "Bracket.final.step"],
    ["Report 2026.12", "application/pdf", "Report 2026.12.pdf"],
    ["Report 2026.12", XLSX, "Report 2026.12.xlsx"],
  ])
    assert.equal(await savedAs(name, mime), want);
});

test("a DXF or DWG with no ending gets its own, by every name its type goes by in the Deliverables list", async () => {
  for (const e of ["dxf", "dwg"]) for (const type of [`image/vnd.${e}`, `image/x-${e}`, `image/${e}`]) assert.equal(await savedAs("Site", type), `Site.${e}`, type);
});

const SPLIT_TYPES = ["application/zip", "application/gzip", "application/x-tar", "application/x-7z-compressed", "application/vnd.rar"];

test("a split archive's part keeps its number, which its unarchiver joins the parts by; a version is still none", async () => {
  for (const type of SPLIT_TYPES) for (const name of ["photos.001", "photos.002", "photos.zip.001", "photos.7z.120", "photos.ZIP.999", "photos.7z.1000", "photos.7z.0001", "photos.zip.00012", "photos.tar.0100", "photos.tgz.0002", "photos.tar.gz.0003", "photos.RAR.0001", "backup-2026.7z.100", "backup-2026.001"]) assert.equal(await savedAs(name, type), name, `${name}, ${type}`);
  assert.equal(await savedAs("photos.001", "Application/Zip; charset=binary"), "photos.001");
  for (const [name, mime, want] of [
    ["Bracket v1.2", "application/zip", "Bracket v1.2.zip"],
    ["Report 2026.12", "application/zip", "Report 2026.12.zip"],
    ["Build 4.120", "application/zip", "Build 4.120.zip"],
    // From .100 up, or of more digits, a title's number or a year unless an archive's own ending is before it.
    ["Results.csv.2026", "application/zip", "Results.csv.2026.zip"],
    ["Plan.pdf.120", "application/x-7z-compressed", "Plan.pdf.120.7z"],
    ["Scan.0001", "application/zip", "Scan.0001.zip"],
    ["Report No.123", "application/zip", "Report No.123.zip"],
    ["Fig.120", "application/x-7z-compressed", "Fig.120.7z"],
    ["Rev.100", "application/vnd.rar", "Rev.100.rar"],
    ["Drawing No.1000", "application/zip", "Drawing No.1000.zip"],
    ["Photos", "application/zip", "Photos.zip"],
    // Not an archive: a number is no ending.
    ["Bracket.001", "model/step", "Bracket.001.step"],
    ["Report.001", "application/pdf", "Report.001.pdf"],
  ])
    assert.equal(await savedAs(name, mime), want, `${name}, ${mime}`);
});

const PPTX_TYPE = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

test("a PowerPoint slide file keeps its ending", async () => {
  for (const name of ["Title.sldx", "Title.SLDX", "Title.sldm"]) assert.equal(await savedAs(name, PPTX_TYPE), name);
  assert.equal(await savedAs("Board deck", PPTX_TYPE), "Board deck.pptx");
});

/** Plain text whose name says all it has to: no ending, or none that is `.txt`. */
const PLAIN = ["Dockerfile", "Makefile", "LICENSE", "Notes v1.2"];
const PLAIN_TYPES = ["text/plain", "text/plain; charset=utf-8", "Text/Plain;charset=UTF-8"];

test("a desktop browser follows a hub address that says attachment; one on another origin that may say inline is read and saved as bytes", async () => {
  let s = page();
  assert.equal(await D.saveDirectUrl(HUB_URL, "clip.mp4", { attachment: true }), "saved");
  assert.deepEqual(s.clicked, [{ href: HUB_URL, download: "clip.mp4", rel: "noopener noreferrer", target: "", attached: true }]);
  assert.deepEqual(s.fetches, []);

  s = page();
  const other = `https://other.example/files/stream/${TICKET}`;
  assert.equal(await D.saveDirectUrl(other, "clip.mp4"), "saved");
  assert.deepEqual(s.fetches, [["GET", other]]);
  assert.match(s.clicked[0].href, /^blob:/, "never a link that takes the app away");

  // Not read (refused): opened in a tab of its own, never in the app's.
  s = page({ fetched: () => new Response("", { status: 403 }) });
  await D.saveDirectUrl(other, "clip.mp4");
  assert.equal(s.clicked[0].target, "_blank");
});

test("a hub file titled with no ending is read and saved under its whole name: the hub's answer would name it by its title", async () => {
  let s = page({ fetched: () => hubFile("ISO-10303-21;") });
  assert.equal(await D.saveDirectUrl(HUB_URL, "Mounting bracket", { mime: "model/step", size: 13, attachment: true }), "saved");
  assert.deepEqual(s.fetches, [["GET", HUB_URL]]);
  assert.equal(s.clicked.length, 1);
  assert.match(s.clicked[0].href, /^blob:/);
  assert.equal(s.clicked[0].download, "Mounting bracket.step");
  assert.equal(await s.lastBlob.text(), "ISO-10303-21;");

  // A version is no ending: the same.
  s = page({ fetched: () => hubFile("ISO-10303-21;") });
  await D.saveDirectUrl(HUB_URL, "Bracket v1.2", { mime: "model/step", size: 13, attachment: true });
  assert.deepEqual([s.fetches, s.clicked[0].download], [[["GET", HUB_URL]], "Bracket v1.2.step"]);

  // A name with its ending is the hub's own: never read here.
  s = page();
  await D.saveDirectUrl(HUB_URL, "Mounting bracket.step", { mime: "model/step", size: 13, attachment: true });
  assert.deepEqual([s.fetches, s.clicked[0].href], [[], HUB_URL]);

  // Too large to read here (known before, or by its answer), or not read: the hub's own download, as before.
  s = page();
  await D.saveDirectUrl(HUB_URL, "Mounting bracket", { mime: "model/step", size: 81 * MiB, attachment: true });
  assert.deepEqual([s.fetches, s.clicked.map((c) => c.href)], [[], [HUB_URL]]);
  for (const fetched of [() => hubFile("", { "content-length": String(90 * MiB) }), () => new Response("", { status: 403 })]) {
    s = page({ fetched });
    assert.equal(await D.saveDirectUrl(HUB_URL, "Mounting bracket", { mime: "model/step", attachment: true }), "saved");
    assert.deepEqual(s.clicked.map((c) => c.href), [HUB_URL]);
  }
});

test("a plain text file with no ending by right (Dockerfile, LICENSE) is the hub's own download, never read here and named .txt", async () => {
  for (const name of PLAIN)
    for (const mime of PLAIN_TYPES) {
      // Bytes the page holds, or read over the line through a relay, keep the name too.
      // Typed as plain bytes: Chrome saves a `text/plain` blob named Dockerfile as Dockerfile.txt.
      let s = page();
      for (const data of ["FROM scratch", new Blob(["FROM scratch"], { type: mime }), new Blob(["FROM scratch"])]) {
        await D.saveFileData({ data, name, mime });
        assert.deepEqual([s.clicked.at(-1).download, s.lastBlob.type, await s.lastBlob.text()], [name, "application/octet-stream", "FROM scratch"], `${name}, ${mime}`);
      }
      s = page();
      assert.equal(await D.saveDirectUrl(HUB_URL, name, { mime, size: 13, attachment: true }), "saved");
      // The hub's address, whose answer names the file by its title.
      assert.deepEqual([s.fetches, s.clicked.map((c) => c.href)], [[], [HUB_URL]], `${name}, ${mime}`);
    }
  // One named .txt keeps its type.
  let s = page();
  await D.saveFileData({ data: "x", name: "notes.txt", mime: "text/plain" });
  assert.deepEqual([s.clicked[0].download, s.lastBlob.type], ["notes.txt", "text/plain"]);
  // Other text with an ending of its own still gets it.
  s = page({ fetched: () => hubFile("# Notes") });
  await D.saveDirectUrl(HUB_URL, "Notes", { mime: "text/markdown", size: 7, attachment: true });
  assert.deepEqual([s.fetches, s.clicked[0].download], [[["GET", HUB_URL]], "Notes.md"]);
});

test("a desktop browser saves from the hub: a ticket that says attachment, checked to answer, then its link", async () => {
  const s = page();
  assert.equal(await D.saveStreamTarget({ kind: "node", node: "nod_1", path: "/srv/clip.mp4" }, "clip.mp4"), true);
  assert.deepEqual(s.asked, [["files.stream_ticket", { target: { kind: "node", node: "nod_1", path: "/srv/clip.mp4" }, disposition: "attachment" }]]);
  assert.deepEqual(s.fetches, [["HEAD", HUB_URL]]);
  assert.equal(s.clicked[0].href, HUB_URL);
  // No direct line: false, and the caller reads it over the line.
  globalThis.__dl.the = () => ({ status: { line: "open", directHttpOrigin: null } });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "a.pdf"), false);
});

// ------------------------------------------------------------------ an iPhone or iPad (Safari, the installed PWA)

test("an iPhone hands the share sheet a File, typed by its name, titled by it", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav);
  const s = page({ nav });
  assert.equal(await D.saveFileData({ data: new Uint8Array([37, 80, 68, 70]), name: "spec.pdf" }), "shared");
  assert.equal(shared.length, 1);
  assert.equal(shared[0].title, "spec.pdf");
  assert.equal(shared[0].files[0].name, "spec.pdf");
  assert.equal(shared[0].files[0].type, "application/pdf");
  assert.deepEqual(s.clicked, [], "no link");
});

test("iPadOS (a Macintosh with touch points) takes the share sheet too", async () => {
  const nav = { userAgent: IPADOS, maxTouchPoints: 5 };
  const shared = sheet(nav);
  page({ nav });
  assert.equal(await D.saveFileData({ data: new Blob(["hi"]), name: "notes.txt" }), "shared");
  assert.equal(shared[0].files[0].type, "text/plain");
});

test("an iPhone and an iPad share a plain text file under its own name, and a versioned title with its type's ending", async () => {
  for (const base of [{ userAgent: IPHONE, maxTouchPoints: 5 }, { userAgent: IPADOS, maxTouchPoints: 5 }]) {
    const saves = [
      ...PLAIN.flatMap((name) => PLAIN_TYPES.map((mime) => [name, mime, name])),
      ["Bracket v1.2", "model/step", "Bracket v1.2.step"],
      ["Bracket.final", "model/step", "Bracket.final.step"],
    ];
    for (const [name, mime, want] of saves)
      for (const save of [() => D.saveDirectUrl(HUB_URL, name, { mime, size: 1, attachment: true }), () => D.saveFileData({ data: "x", name, mime })]) {
        const nav = { ...base };
        const shared = sheet(nav);
        page({ nav });
        assert.equal(await save(), "shared", `${name}, ${mime}`);
        assert.deepEqual([shared[0].files[0].name, shared[0].title], [want, want]);
      }
  }
});

test("a type the share sheet refuses is shared again as plain bytes", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav, { canShare: (f) => f.type === "application/octet-stream" });
  page({ nav });
  assert.equal(await D.saveFileData({ data: new Blob(["x"]), name: "model.glb", mime: "model/gltf-binary" }), "shared");
  assert.equal(shared[0].files[0].type, "application/octet-stream");
  assert.equal(shared[0].files[0].name, "model.glb");
});

test("a type with parameters is shared as the type alone (the sheet refuses text/csv;charset=utf-8)", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav, { canShare: (f) => !f.type.includes(";") });
  page({ nav });
  assert.equal(await D.saveFileData({ data: "a,b\n", name: "rows.csv", mime: "text/csv;charset=utf-8" }), "shared");
  assert.equal(shared[0].files[0].type, "text/csv");
});

test("the share sheet put away is a cancel: nothing said", async () => {
  const nav = { userAgent: IPHONE };
  sheet(nav, { fail: "AbortError" });
  const s = page({ nav });
  assert.equal(await D.saveFileData({ data: new Blob(["x"]), name: "a.txt" }), "cancelled");
  assert.deepEqual(s.toasts, []);
  assert.deepEqual(s.clicked, []);
});

test("a tap too long ago for the share sheet (NotAllowedError): the file waits in a toast whose Save opens it inside the next tap", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav, { fail: "NotAllowedError" });
  const s = page({ nav });
  assert.equal(await D.saveFileData({ data: new Blob(["x"]), name: "photo.png" }), "pending");
  assert.equal(s.toasts.length, 1);
  const t = s.toasts[0];
  assert.equal(t.id, D.READY_TOAST);
  assert.equal(t.text, "photo.png ready");
  assert.equal(t.duration, 0, "stays until tapped");
  assert.equal(t.actions.length, 1);
  assert.deepEqual([t.actions[0].label, t.actions[0].primary], ["Save", true]);
  assert.ok(s.timers.some((x) => x.ms === D.HELD_FILE_MS && !x.done), "let go after five minutes");
  // The tap: the sheet is opened synchronously, inside it.
  t.actions[0].run();
  assert.equal(shared.length, 2);
  assert.equal(shared[1].files[0], shared[0].files[0], "the same file, not read again");
  assert.ok(s.timers.every((x) => x.ms !== D.HELD_FILE_MS || x.done), "its expiry put away");
});

for (const ua of [IPHONE, IPADOS]) {
  test(`a held file's Save failing other than a cancel says so (${ua === IPHONE ? "iPhone" : "iPadOS"}); a cancel says nothing`, async () => {
    const nav = { userAgent: ua, maxTouchPoints: 5 };
    const shared = sheet(nav, { fail: "NotAllowedError" });
    let s = page({ nav });
    assert.equal(await D.saveFileData({ data: new Blob(["x"]), name: "photo.png" }), "pending");
    // The next tap's share fails outright (not put away).
    const share = nav.share;
    nav.share = async (d) => {
      shared.push(d);
      throw Object.assign(new Error("share failed"), { name: "DataError" });
    };
    s.toasts.at(-1).actions[0].run();
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(shared.length, 2);
    assert.deepEqual([s.toasts.at(-1).text, s.toasts.at(-1).tone], ["Couldn't save photo.png", "fault"]);

    nav.share = share;
    sheet(nav, { fail: "NotAllowedError" });
    s = page({ nav });
    assert.equal(await D.saveFileData({ data: new Blob(["x"]), name: "photo.png" }), "pending");
    nav.share = async () => {
      throw Object.assign(new Error("put away"), { name: "AbortError" });
    };
    const before = s.toasts.length;
    s.toasts.at(-1).actions[0].run();
    await new Promise((r) => setTimeout(r, 0));
    assert.equal(s.toasts.length, before, "a cancel says nothing");
  });
}

test("an iPhone reads a hub file up to 80 MiB and shares it; past that, Safari downloads it, never read into the page", async () => {
  const nav = { userAgent: IPHONE, userActivation: { isActive: true } };
  const shared = sheet(nav);
  let s = page({ nav, fetched: () => hubFile(new Uint8Array(2048), { "content-type": "video/mp4" }), ticket: { size: 2048, media_type: "video/mp4", name: "clip.mp4" } });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), true);
  assert.deepEqual(s.fetches.map(([m]) => m), ["HEAD", "GET"]);
  assert.equal(shared.length, 1);
  assert.equal(shared[0].files[0].size, 2048);
  assert.equal(shared[0].files[0].type, "video/mp4");

  s = page({ nav, ticket: { size: 81 * MiB, media_type: "video/mp4", name: "long.mp4" } });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_2" }, "long.mp4"), true);
  assert.deepEqual(s.fetches.map(([m]) => m), ["HEAD"], "no GET: the bytes never enter the page");
  assert.deepEqual(s.clicked, [{ href: HUB_URL, download: "long.mp4", rel: "noopener noreferrer", target: "_blank", attached: true }]);
  assert.equal(shared.length, 1);
});

test("a hub file that answers larger than 80 MiB while read is handed to Safari instead", async () => {
  const nav = { userAgent: IPHONE };
  sheet(nav);
  const s = page({ nav, fetched: (u, init) => hubFile("", init.method === "HEAD" ? {} : { "content-length": String(90 * MiB) }), ticket: { size: 0, media_type: "video/mp4", name: "c.mp4" } });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "c.mp4"), true);
  assert.equal(s.clicked[0].target, "_blank");
});

test("a large file asked for long enough ago waits in a toast; its Download clicks inside the tap, its address made again once too old", async () => {
  const nav = { userAgent: IPHONE, userActivation: { isActive: false } };
  sheet(nav);
  const s = page({ nav, ticket: { size: 200 * MiB, media_type: "video/mp4", name: "long.mp4" } });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "long.mp4"), true);
  assert.deepEqual(s.clicked, [], "never clicked once the tap no longer counts");
  const t = s.toasts.at(-1);
  assert.deepEqual([t.id, t.text, t.duration, t.actions[0].label, t.actions[0].primary], [D.READY_TOAST, "long.mp4 ready", 0, "Download", true]);
  t.actions[0].run();
  assert.equal(s.clicked.length, 1);
  assert.equal(s.clicked[0].target, "_blank");

  // Pressed after its ticket may have run out: made again, and offered again for a fresh tap.
  const asked = s.asked.length;
  s.now += D.TICKET_FRESH_MS + 1;
  t.actions[0].run();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(s.asked.length, asked + 1, "a fresh ticket");
  assert.equal(s.asked.at(-1)[1].disposition, "attachment");
  assert.equal(s.clicked.length, 1, "not clicked outside a tap");
  const again = s.toasts.at(-1);
  assert.notEqual(again, t);
  again.actions[0].run();
  assert.equal(s.clicked.length, 2);
});

test("a tap still fresh with no userActivation to ask clicks Safari's download at once", async () => {
  const nav = { userAgent: IPHONE };
  sheet(nav);
  const s = page({ nav, ticket: { size: 120 * MiB, media_type: "application/zip", name: "a.zip" } });
  await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "a.zip");
  assert.equal(s.clicked.length, 1);
  assert.equal(s.toasts.length, 0);
});

test("an iPhone with no share sheet for files saves bytes by a link Safari opens apart, typed as plain bytes", async () => {
  const nav = { userAgent: IPHONE };
  const s = page({ nav });
  assert.equal(await D.saveFileData({ data: new Blob(["<svg onload=alert(1)/>"], { type: "image/svg+xml" }), name: "x.svg" }), "saved");
  assert.equal(s.clicked[0].target, "_blank");
  assert.equal(s.lastBlob.type, "application/octet-stream", "never drawn as the app's own page");
});

test("an address that may say inline is never handed to Safari: read and shared, else said to have failed", async () => {
  const nav = { userAgent: IPHONE };
  sheet(nav);
  const s = page({ nav, fetched: () => new Response("", { status: 410 }) });
  assert.equal(await D.saveDirectUrl(HUB_URL, "clip.mp4"), "failed");
  assert.deepEqual(s.clicked, []);
  assert.deepEqual([s.toasts[0].text, s.toasts[0].tone], ["Couldn't save clip.mp4", "fault"]);
});

/** A hub file of `size` bytes whose body is handed out a piece at a time (`give`); `cancelled` once it is let go. */
function pieces(size, piece) {
  const w = { given: 0, cancelled: false };
  let ctl;
  const body = new ReadableStream({ start: (c) => void (ctl = c), cancel: () => void (w.cancelled = true) });
  w.give = async (n = 1) => {
    for (let i = 0; i < n && w.given < size; i++) {
      const len = Math.min(piece, size - w.given);
      ctl.enqueue(new Uint8Array(len));
      if ((w.given += len) >= size) ctl.close();
    }
    for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
  };
  w.answer = (init) => {
    init?.signal?.addEventListener("abort", () => !w.cancelled && ((w.cancelled = true), ctl.error(Object.assign(new Error("Aborted"), { name: "AbortError" }))));
    return new Response(body, { status: 200, headers: { "content-disposition": "attachment", "content-length": String(size) } });
  };
  return w;
}

test("a download Pill reads itself shows how far it has got with Cancel, once it runs a moment, and goes as it ends", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav);
  const file = pieces(13 * MiB, MiB);
  const s = page({ nav, ticket: { size: 13 * MiB, media_type: "text/html", name: "page.html" }, fetched: (u, init) => (init.method === "HEAD" ? hubFile() : file.answer(init)) });
  const saving = D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "page.html");
  await file.give(4);
  assert.deepEqual(s.toasts, [], "nothing in its first moment");
  s.run(150);
  const [t] = s.toasts;
  assert.equal(t.text, "Downloading page.html");
  assert.deepEqual(t.progress, { loaded: 4 * MiB, total: 13 * MiB });
  assert.equal(t.duration, 0);
  assert.deepEqual(t.actions.map((a) => a.label), ["Cancel"]);
  await new Promise((r) => setTimeout(r, 70));
  await file.give(1);
  assert.deepEqual(s.updates.at(-1), [t.id, { progress: { loaded: 5 * MiB, total: 13 * MiB } }]);
  await file.give(20);
  assert.equal(await saving, true);
  assert.deepEqual(s.dismissed, [t.id]);
  assert.equal(shared.length, 1);
  assert.equal(shared[0].files[0].size, 13 * MiB);
});

test("a download's toast put away stays away as its bytes come in, and comes back, Cancel and all, when it is asked for", () => {
  const s = page();
  const via = D.transfer("page.html");
  via.onProgress({ loaded: 1 * MiB, total: 13 * MiB });
  s.run(150);
  assert.equal(s.toasts.length, 1);
  s.toasts[0].onDismiss();
  via.onProgress({ loaded: 13 * MiB - 1, total: 13 * MiB });
  s.run(300);
  assert.equal(s.toasts.length, 1, "put away: it says no more");
  assert.equal(via.stopped(), false, "and the read goes on");
  via.raise();
  assert.equal(s.toasts.length, 2);
  assert.equal(s.toasts[1].id, s.toasts[0].id);
  assert.deepEqual(s.toasts[1].progress, { loaded: 13 * MiB - 1, total: 13 * MiB }, "as far as it has got by now");
  via.raise();
  assert.equal(s.toasts.length, 2, "up already: one toast");
  s.toasts[1].actions[0].run();
  assert.equal(via.stopped(), true);
  assert.deepEqual(s.dismissed, [s.toasts[0].id]);
  via.raise();
  assert.equal(s.toasts.length, 2, "over: nothing to bring back");
});

test("Download pressed twice in its first moment brings no toast before its time", () => {
  const s = page();
  const via = D.transfer("page.html");
  via.onProgress({ loaded: 1 * MiB, total: 13 * MiB });
  via.raise();
  assert.equal(s.toasts.length, 0, "the second press waits the same moment");
  s.run(150);
  assert.equal(s.toasts.length, 1);
  via.raise();
  assert.equal(s.toasts.length, 1, "up already: one toast");
  const quick = D.transfer("small.html");
  quick.raise();
  quick.done();
  s.run(1000);
  assert.equal(s.toasts.length, 1, "over in its first moment: never one");
});

test("a download's bar is down the moment its read ends, before anything else is said; what is asked as the toasts load is done in order", async () => {
  const did = (globalThis.__kit = []);
  const s = page({ kit: true });
  const start = () => {
    const via = D.transfer("page.html");
    via.onProgress({ loaded: 1 * MiB, total: 13 * MiB });
    s.run(150);
    return via;
  };
  const first = start();
  first.done();
  assert.deepEqual(did, [], "the toasts are loaded when one is first shown");
  await new Promise((r) => setTimeout(r, 50));
  const [[, one]] = did;
  assert.deepEqual(did, [["up", one], ["down", one]], "never left up by a read that ended as they loaded");
  did.length = 0;
  const second = start();
  const [[, two]] = did;
  assert.notEqual(two, one);
  second.done();
  assert.deepEqual(did, [["up", two], ["down", two]], "at once: a failure said next finds no bar");
});

test("Cancel on a download stops its read: nothing saved, nothing handed to Safari, no failure said", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav);
  const file = pieces(13 * MiB, MiB);
  const s = page({ nav, fetched: (u, init) => (init.method === "HEAD" ? hubFile() : file.answer(init)) });
  const saving = D.saveDirectUrl(HUB_URL, "page.html", { attachment: true, size: 13 * MiB });
  await file.give(3);
  s.run(150);
  s.toasts[0].actions[0].run();
  assert.equal(await saving, "cancelled");
  assert.equal(file.cancelled, true);
  assert.deepEqual([shared.length, s.clicked.length, s.toasts.length], [0, 0, 1]);
});

test("a quick download shows no bar, and a desktop browser's own download never does", async () => {
  const nav = { userAgent: IPHONE };
  sheet(nav);
  let s = page({ nav });
  await D.saveDirectUrl(HUB_URL, "a.pdf", { attachment: true, size: 3 });
  s.run(150);
  s.run(D.PREPARING_DELAY_MS);
  assert.deepEqual(s.toasts, []);
  s = page();
  await D.saveDirectUrl(HUB_URL, "a.pdf", { attachment: true, size: 400 * MiB });
  assert.deepEqual([s.clicked.length, s.fetches.length, s.toasts.length, s.timers.length], [1, 0, 0, 0], "a link the browser follows: none of it read here");
});

// ------------------------------------------------------------------ the iOS and Android apps

/** The `PillNative` plugin, recording each call; `answers` gives a method's result (a function of its args), or throws. */
function plugin(answers = {}) {
  const calls = [];
  const listeners = {};
  const p = {
    addListener(ev, fn) {
      (listeners[ev] ??= []).push(fn);
      return { remove: () => (listeners[ev] = listeners[ev].filter((f) => f !== fn)) };
    },
    emit: (ev, data = {}) => (listeners[ev] ?? []).forEach((f) => f(data)),
    calls,
  };
  for (const m of N.FILE_SAVE_METHODS) {
    p[m] = async (args) => {
      calls.push([m, args]);
      const a = answers[m];
      if (a instanceof Error) throw a;
      return typeof a === "function" ? a(args, p) : (a ?? (m === "fileSaveBegin" ? { id: "0f6a1c2e-1111-4a3b-9c2d-123456789abc" } : {}));
    };
  }
  return p;
}

test("the app saves a hub file itself, from its address, straight to disk: no HEAD, nothing read into the page", async () => {
  const p = plugin({ fileSaveFromUrl: { completed: true, destination: "downloads" } });
  const s = page({ platform: N.createNativeBridge("android", p), ticket: { size: 10, media_type: "application/pdf", name: "report.pdf" } });
  assert.equal(await D.saveStreamTarget({ kind: "node", node: "nod_1", path: "/srv/report.pdf" }, "report.pdf"), true);
  assert.deepEqual(s.fetches, []);
  assert.deepEqual(p.calls, [["fileSaveFromUrl", { url: HUB_URL, name: "report.pdf", mime: "application/pdf" }]]);
  assert.deepEqual([s.toasts.at(-1).text, s.toasts.at(-1).tone], ["Saved report.pdf to Downloads", "ok"]);
});

test("the apps keep a plain text file's own name, handed over as plain bytes: Android's Downloads would add .txt for the type", async () => {
  for (const kind of ["ios", "android"])
    for (const name of PLAIN)
      for (const mime of PLAIN_TYPES) {
        const why = `${kind}, ${name}, ${mime}`;
        const fresh = () => {
          const p = plugin({ fileSaveFromUrl: { completed: true }, fileSaveFinish: { completed: true } });
          page({ platform: N.createNativeBridge(kind, p), ticket: { size: 1, media_type: mime, name } });
          return p;
        };
        // From the hub's address: a deliverable's, then a file's by its ticket.
        let p = fresh();
        assert.equal(await D.saveDirectUrl(HUB_URL, name, { mime, attachment: true }), "shared", why);
        assert.deepEqual(p.calls, [["fileSaveFromUrl", { url: HUB_URL, name, mime: "application/octet-stream", shareMime: "text/plain" }]], why);
        p = fresh();
        assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, name), true, why);
        assert.deepEqual(p.calls, [["fileSaveFromUrl", { url: HUB_URL, name, mime: "application/octet-stream", shareMime: "text/plain" }]], why);
        // Bytes read over the line (a relay has no address to fetch).
        p = fresh();
        assert.equal(await D.saveFileData({ data: "x", name, mime }), "shared", why);
        assert.deepEqual(p.calls[0], ["fileSaveBegin", { name, mime: "application/octet-stream", shareMime: "text/plain", size: 1 }], why);
      }
  // One named .txt is typed as it is.
  const p = plugin({ fileSaveFinish: { completed: true } });
  page({ platform: N.createNativeBridge("android", p) });
  await D.saveFileData({ data: "x", name: "notes.TXT", mime: "text/plain" });
  assert.deepEqual(p.calls[0], ["fileSaveBegin", { name: "notes.TXT", mime: "text/plain", size: 1 }]);
});

const XLSX_TYPE = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const TEMPLATE = "application/vnd.openxmlformats-officedocument";
/** Files whose name has an ending that isn't the type they are given: Android's Downloads would add that type's. */
const OTHER_ENDING = [
  ...SPLIT_TYPES.flatMap((t) => [["photos.001", t], ["photos.7z.120", t], ["photos.7z.1000", t], ["photos.7z.0001", t]]),
  ["Title.sldx", PPTX_TYPE],
  ["model.xlsm", XLSX_TYPE],
  ["app.apk", "application/zip"],
  ["comic.cb7", "application/x-7z-compressed"],
  ["photos.r00", "application/vnd.rar"],
  ["IMG_0001.CR3", "video/mp4"],
  ["DSC_0001.NEF", "image/tiff"],
  ["IMG_0001.HIF", "image/heic"],
  ["photo.jfif", "image/jpeg"],
  ["main.rs", "text/markdown"],
  ["feed.rss", "application/xml"],
  ["feed.rss", "text/xml"],
  ["run.ipynb", "application/json"],
  ["out.log", "audio/mpeg"],
  ["rows.csv", "application/vnd.ms-excel"],
  ["Site.dwg", "image/vnd.dxf"],
];
/** Files whose name's ending is their type's, or that no table here can tell apart: typed as they are. */
const OWN_ENDING = [
  ["photos.zip", "application/zip"],
  ["photos.7z", "application/x-7z-compressed"],
  ["photos.rar", "application/vnd.rar"],
  ["Board deck.PPTX", PPTX_TYPE],
  ["report.pdf", "application/pdf"],
  ["clip.m4v", "video/mp4"],
  ["photo.jpeg", "image/jpeg"],
  ["IMG_0001.HEIC", "image/heic"],
  ["page.htm", "text/html"],
  ["Bracket.stp", "application/step"],
  ["Site.dxf", "image/x-dxf"],
  // A template's or a slide's own type.
  ["Budget.xltx", `${TEMPLATE}.spreadsheetml.template`],
  ["Letter.dotx", `${TEMPLATE}.wordprocessingml.template`],
  ["Title.sldx", `${TEMPLATE}.presentationml.slide`],
  // No ending, and a type none here has one for: the device may know it.
  ["Report", "application/vnd.oasis.opendocument.text"],
];

test("the apps save a file whose ending isn't its type's as plain bytes (Android's Downloads would add the type's), its own type kept for the share sheet", async () => {
  const ANY = "application/octet-stream";
  for (const kind of ["ios", "android"])
    for (const [list, own] of [[OTHER_ENDING, false], [OWN_ENDING, true]])
      for (const [name, mime] of list) {
        const p = plugin({ fileSaveFromUrl: { completed: true }, fileSaveFinish: { completed: true } });
        page({ platform: N.createNativeBridge(kind, p), ticket: { size: 1, media_type: mime, name } });
        await D.saveDirectUrl(HUB_URL, name, { mime, attachment: true });
        await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, name);
        await D.saveFileData({ data: "x", name, mime });
        const sent = p.calls.filter(([m]) => /FromUrl|Begin/.test(m)).map(([, a]) => [a.name, a.mime, a.shareMime]);
        const want = own ? [name, mime, undefined] : [name, ANY, mime];
        assert.deepEqual(sent, [want, want, want], `${kind}, ${name}, ${mime}`);
      }
});

test("a browser's blob: link is typed the same way: plain bytes for an ending that isn't the type's, else the file's own", async () => {
  for (const [list, own] of [[OTHER_ENDING, false], [OWN_ENDING, true]])
    for (const [name, mime] of list) {
      const s = page();
      assert.equal(await D.saveFileData({ data: new Blob(["x"], { type: mime }), name, mime }), "saved");
      assert.equal(s.clicked[0].download, name);
      assert.equal(s.lastBlob.type, own ? mime : "application/octet-stream", `${name}, ${mime}`);
      assert.equal(await s.lastBlob.text(), "x");
    }
});

test("the apps save a title with a version under its whole name, by any way", async () => {
  const p = plugin({ fileSaveFromUrl: { completed: true }, fileSaveFinish: { completed: true } });
  page({ platform: N.createNativeBridge("android", p), ticket: { size: 1, media_type: "model/step", name: "Bracket v1.2" } });
  await D.saveDirectUrl(HUB_URL, "Bracket v1.2", { mime: "model/step", attachment: true });
  await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "Bracket v1.2");
  await D.saveFileData({ data: "x", name: "Bracket.final", mime: "model/step" });
  assert.deepEqual(p.calls.filter(([m]) => /FromUrl|Begin/.test(m)).map(([, a]) => [a.name, a.mime]), [["Bracket v1.2.step", "model/step"], ["Bracket v1.2.step", "model/step"], ["Bracket.final.step", "model/step"]]);
});

test("the iOS share sheet's save says nothing more; a cancel says nothing; a failure leaves it to the line", async () => {
  let p = plugin({ fileSaveFromUrl: { completed: true } });
  let s = page({ platform: N.createNativeBridge("ios", p) });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), true);
  assert.deepEqual(s.toasts, []);

  p = plugin({ fileSaveFromUrl: { completed: false } });
  s = page({ platform: N.createNativeBridge("ios", p) });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), true);
  assert.deepEqual(s.toasts, []);

  p = plugin({ fileSaveFromUrl: new Error("ATS refused") });
  s = page({ platform: N.createNativeBridge("ios", p) });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), false, "the caller reads it over the line");
  assert.deepEqual(s.toasts, []);
});

test("a hub file the app refuses BUSY (a sheet already up) is handled, said once, and never read over the line", async () => {
  const busy = Object.assign(new Error("Another sheet is open"), { code: "BUSY" });
  let p = plugin({ fileSaveFromUrl: busy });
  let s = page({ platform: N.createNativeBridge("ios", p) });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "clip.mp4"), true, "the caller reads nothing more");
  assert.deepEqual(p.calls.map(([m]) => m), ["fileSaveFromUrl"]);
  assert.deepEqual(s.toasts.filter((t) => t.tone === "fault").map((t) => t.text), ["Couldn't save clip.mp4"]);

  // Android's chooser refuses the same way.
  p = plugin({ fileSaveFromUrl: busy });
  s = page({ platform: N.createNativeBridge("android", p) });
  assert.equal(await D.saveStreamTarget({ kind: "node", node: "nod_1", path: "/srv/report.pdf" }, "report.pdf"), true);
  assert.deepEqual(s.toasts.filter((t) => t.tone === "fault").map((t) => t.text), ["Couldn't save report.pdf"]);
});

test("the app's sheet coming up takes Preparing… down", async () => {
  let finish;
  const p = plugin({ fileSaveFromUrl: (args, me) => new Promise((r) => (finish = () => r({ completed: true })), me.emit("fileSaveReady")) });
  const s = page({ platform: N.createNativeBridge("ios", p) });
  const saving = D.saveDirectUrl(HUB_URL, "clip.mp4");
  for (let i = 0; i < 10 && !finish; i++) await new Promise((r) => setTimeout(r, 0));
  s.run(D.PREPARING_DELAY_MS);
  assert.deepEqual(s.toasts, [], "ready before 300 ms: never shown");
  finish();
  assert.equal(await saving, "shared");
});

test("bytes the page holds go to the app in 512 KiB pieces of base64, then it finishes", async () => {
  const bytes = new Uint8Array(N.FILE_SAVE_CHUNK * 2 + 1234).map((_, i) => (i * 31) & 0xff);
  const p = plugin({ fileSaveFinish: { completed: true, destination: "downloads" } });
  const s = page({ platform: N.createNativeBridge("android", p) });
  assert.equal(await D.saveFileData({ data: bytes, name: "../dump.bin" }), "saved");
  const names = p.calls.map(([m]) => m);
  assert.deepEqual(names, ["fileSaveBegin", "fileSaveChunk", "fileSaveChunk", "fileSaveChunk", "fileSaveFinish"]);
  assert.deepEqual(p.calls[0][1], { name: "dump.bin", mime: "application/octet-stream", size: bytes.length });
  const pieces = p.calls.filter(([m]) => m === "fileSaveChunk").map(([, a]) => Buffer.from(a.data, "base64"));
  assert.deepEqual(pieces.map((b) => b.length), [N.FILE_SAVE_CHUNK, N.FILE_SAVE_CHUNK, 1234]);
  assert.deepEqual(new Uint8Array(Buffer.concat(pieces)), bytes, "byte for byte");
  assert.ok(p.calls.slice(1).every(([, a]) => a.id === "0f6a1c2e-1111-4a3b-9c2d-123456789abc"));
  assert.equal(s.toasts.at(-1).text, "Saved dump.bin to Downloads");
});

test("a piece the app refuses aborts the save: nothing half-written is left, and it says so", async () => {
  const p = plugin({ fileSaveChunk: new Error("disk full") });
  const s = page({ platform: N.createNativeBridge("android", p) });
  assert.equal(await D.saveFileData({ data: new Blob(["x".repeat(10)]), name: "a.txt" }), "failed");
  assert.deepEqual(p.calls.map(([m]) => m), ["fileSaveBegin", "fileSaveChunk", "fileSaveAbort"]);
  assert.deepEqual(p.calls[2][1], { id: "0f6a1c2e-1111-4a3b-9c2d-123456789abc" });
  assert.deepEqual([s.toasts.at(-1).text, s.toasts.at(-1).tone], ["Couldn't save a.txt", "fault"]);
});

test("bytes held here (a held local: or blob: address, a data: one) go to the app in pieces, never fetched", async () => {
  const p = plugin({ fileSaveFinish: { completed: true } });
  const s = page({ platform: N.createNativeBridge("ios", p), fetched: cspFetch });
  const held = L.holdLocalFile(new Blob(["<svg/>"], { type: "image/svg+xml" }), { name: "Diagram.svg" });
  assert.match(held, /^local:/, "an SVG is held under an address of its own");
  assert.equal(await D.saveDirectUrl(held, "Diagram"), "shared");
  assert.deepEqual(p.calls[0], ["fileSaveBegin", { name: "Diagram.svg", mime: "image/svg+xml", size: 6 }]);
  p.calls.length = 0;
  assert.equal(await D.saveDirectUrl("data:text/csv,a%2Cb%0A1%2C2", "rows"), "shared");
  assert.deepEqual(p.calls[0], ["fileSaveBegin", { name: "rows.csv", mime: "text/csv", size: 7 }]);
  assert.deepEqual(s.fetches, [], "nothing fetched");
  // A blob: address not held here: the app's web view ignores a link to it; said, never fetched.
  p.calls.length = 0;
  assert.equal(await D.saveDirectUrl("blob:capacitor://localhost/9", "a.png"), "failed");
  assert.deepEqual([p.calls, s.fetches], [[], []]);
  assert.equal(s.toasts.at(-1).tone, "fault");
  L.dropLocalFile(held);
});

test("the app could not fetch the hub's address: the bytes another way, in pieces", async () => {
  const p = plugin({ fileSaveFromUrl: new Error("offline"), fileSaveFinish: { completed: true } });
  page({ platform: N.createNativeBridge("ios", p) });
  assert.equal(await D.saveDirectUrl(HUB_URL, "a.pdf", { fallbackRead: async () => new Blob(["%PDF"]) }), "shared");
  assert.deepEqual(p.calls.map(([m]) => m), ["fileSaveFromUrl", "fileSaveBegin", "fileSaveChunk", "fileSaveFinish"]);
});

test("the app refusing the hub's address BUSY (a sheet already up) is never read again over the line: said once", async () => {
  const busy = Object.assign(new Error("Another sheet is open"), { code: "BUSY" });
  const p = plugin({ fileSaveFromUrl: busy, fileSaveFinish: { completed: true } });
  const s = page({ platform: N.createNativeBridge("ios", p) });
  let read = 0;
  assert.equal(await D.saveDirectUrl(HUB_URL, "a.pdf", { fallbackRead: async () => (read++, new Blob(["%PDF"])) }), "failed");
  assert.equal(read, 0, "no second download into a second BUSY");
  assert.deepEqual(p.calls.map(([m]) => m), ["fileSaveFromUrl"]);
  assert.deepEqual(s.toasts.filter((t) => t.tone === "fault").map((t) => t.text), ["Couldn't save a.pdf"]);
});

test("any other failure of the app's own fetch still reads the bytes over the line", async () => {
  const p = plugin({ fileSaveFromUrl: Object.assign(new Error("offline"), { code: "HTTP" }), fileSaveFinish: { completed: true } });
  const s = page({ platform: N.createNativeBridge("ios", p) });
  let read = 0;
  assert.equal(await D.saveDirectUrl(HUB_URL, "a.pdf", { fallbackRead: async () => (read++, new Blob(["%PDF"])) }), "shared");
  assert.equal(read, 1);
  assert.deepEqual(s.toasts.filter((t) => t.tone === "fault"), []);
});

test("an older app with no file-save methods is left to the page", async () => {
  const bridge = N.createNativeBridge("ios", { shareOut: async () => ({ completed: true }) });
  assert.equal(bridge.files.nativeSave, false);
  const s = page({ platform: bridge });
  await D.saveFileData({ data: new Blob(["x"]), name: "a.txt" });
  assert.equal(s.clicked.length, 1, "a link, as in a browser");
});

// ------------------------------------------------------------------ Step 4: CSP, chunked answers, one toast each

const SVG_DATA = "data:image/svg+xml;base64," + Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>').toString("base64");

for (const [device, nav] of [
  ["an iPhone", { userAgent: IPHONE }],
  ["iPadOS", { userAgent: IPADOS, maxTouchPoints: 5 }],
]) {
  test(`${device} under the app's CSP: a diagram's data: SVG and held bytes are shared without a fetch`, async () => {
    const n = { ...nav };
    const shared = sheet(n);
    const s = page({ nav: n, fetched: cspFetch });
    assert.equal(await D.saveDirectUrl(SVG_DATA, "Flow"), "shared");
    assert.equal(shared[0].files[0].name, "Flow.svg");
    assert.equal(shared[0].files[0].type, "image/svg+xml");
    assert.equal(await shared[0].files[0].text(), '<svg xmlns="http://www.w3.org/2000/svg"/>');
    const pdf = L.holdLocalFile(new Blob(["%PDF-1.7"], { type: "application/pdf" }), { name: "spec.pdf" });
    assert.equal(await D.saveDirectUrl(pdf, "spec.pdf"), "shared");
    assert.equal(shared[1].files[0].size, 8);
    assert.deepEqual(s.fetches, [], "never fetched");
    assert.deepEqual(s.toasts, []);
    L.dropLocalFile(pdf);
  });
}

test("an iPhone handed a blob: address it does not hold opens it apart, never fetches it", async () => {
  const nav = { userAgent: IPHONE };
  sheet(nav);
  const s = page({ nav, fetched: cspFetch });
  assert.equal(await D.saveDirectUrl("blob:https://pill.example/77", "clip.mp4"), "saved");
  assert.deepEqual(s.fetches, []);
  assert.deepEqual([s.clicked[0].href, s.clicked[0].target], ["blob:https://pill.example/77", "_blank"]);
});

test("a data: address decodes: base64, percent-escaped bytes, its type; a malformed one is none", async () => {
  const b = D.decodeDataUrl("data:application/octet-stream;base64,AAEC/w==");
  assert.deepEqual([...new Uint8Array(await b.arrayBuffer())], [0, 1, 2, 255]);
  assert.equal(b.type, "application/octet-stream");
  const t = D.decodeDataUrl("data:,a%20b%FF");
  assert.deepEqual([...new Uint8Array(await t.arrayBuffer())], [97, 32, 98, 255]);
  assert.equal(t.type, "text/plain");
  assert.equal(await D.decodeDataUrl("data:text/plain;charset=utf-8,caf%C3%A9").text(), "café");
  assert.equal(D.decodeDataUrl("data:;base64,@@@"), null);
  assert.equal(D.decodeDataUrl("https://x/y"), null);
});

test("an answer with no length is read a piece at a time and let go past 80 MiB: Safari takes it instead", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav);
  const piece = new Uint8Array(4 * MiB);
  let given = 0;
  let cancelled = false;
  const chunked = () =>
    new ReadableStream({
      pull(c) {
        given += piece.length;
        c.enqueue(piece);
      },
      cancel() {
        cancelled = true;
      },
    });
  const s = page({ nav, fetched: (u, init) => (init.method === "HEAD" ? hubFile() : new Response(chunked(), { status: 200, headers: { "content-disposition": "attachment" } })), ticket: { size: 0, media_type: "video/mp4", name: "long.mp4" } });
  assert.equal(await D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "long.mp4"), true);
  assert.equal(cancelled, true, "the read let go");
  assert.ok(given <= D.IOS_SHARE_MAX_BYTES + 3 * piece.length, `read on past the most: ${given}`);
  assert.equal(shared.length, 0);
  assert.deepEqual([s.clicked[0].href, s.clicked[0].target], [HUB_URL, "_blank"]);
});

test("one Preparing… for saves at once: down only once the last is ready", async () => {
  const finish = [];
  const p = plugin({ fileSaveFromUrl: () => new Promise((r) => finish.push(() => r({ completed: true }))) });
  const s = page({ platform: N.createNativeBridge("ios", p) });
  const a = D.saveDirectUrl(HUB_URL, "a.pdf");
  const b = D.saveDirectUrl(HUB_URL, "b.pdf");
  for (let i = 0; i < 10 && finish.length < 2; i++) await new Promise((r) => setTimeout(r, 0));
  s.run(D.PREPARING_DELAY_MS);
  assert.equal(s.toasts.filter((t) => t.id === D.PREPARING_TOAST).length, 2);
  finish[0]();
  await a;
  assert.deepEqual(s.dismissed, [], "b still preparing");
  finish[1]();
  await b;
  assert.deepEqual(s.dismissed, [D.PREPARING_TOAST]);
});

test("a newer file held for a tap takes the older's place, and its expiry with it", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav, { fail: "NotAllowedError" });
  const s = page({ nav });
  await D.saveFileData({ data: new Blob(["a"]), name: "a.txt" });
  const share = nav.share;
  nav.share = async (d) => {
    shared.push(d);
    const e = new Error("NotAllowedError");
    e.name = "NotAllowedError";
    throw e;
  };
  await D.saveFileData({ data: new Blob(["b"]), name: "b.txt" });
  nav.share = share;
  const held = s.timers.filter((t) => t.ms === D.HELD_FILE_MS);
  assert.equal(held.length, 2);
  assert.deepEqual(held.map((t) => t.done), [true, false], "the older's expiry put away");
  held[1].fn();
  assert.deepEqual(s.dismissed, [D.READY_TOAST]);
});

// ------------------------------------------------------------------ Step 4b: pictures and files Review shows from blob:

for (const kind of ["ios", "android"]) {
  test(`the ${kind} app saves an ask's picture or PDF shown from a blob: address made here, never fetched`, async () => {
    const p = plugin({ fileSaveFinish: { completed: true } });
    const s = page({ platform: N.createNativeBridge(kind, p), fetched: cspFetch });
    const pic = I.blobUrl(new Blob(["PNG-8byt"]), "image/png");
    assert.equal(await D.saveDirectUrl(pic, "shot.png"), "shared");
    assert.deepEqual(p.calls[0], ["fileSaveBegin", { name: "shot.png", mime: "image/png", size: 8 }]);
    p.calls.length = 0;
    const pdf = I.fileUrl(new TextEncoder().encode("%PDF-1.7"), "application/pdf");
    assert.equal(await D.saveDirectUrl(pdf, "brief.pdf"), "shared");
    assert.deepEqual(p.calls[0], ["fileSaveBegin", { name: "brief.pdf", mime: "application/pdf", size: 8 }]);
    assert.deepEqual(s.fetches, [], "never fetched");
    assert.equal(s.toasts.filter((t) => t.tone === "fault").length, 0);
    I.dropUrl(pic);
    I.dropUrl(pdf);
  });
}

for (const [device, nav] of [
  ["an iPhone", { userAgent: IPHONE }],
  ["iPadOS", { userAgent: IPADOS, maxTouchPoints: 5 }],
]) {
  test(`${device} under the app's CSP shares a picture Review shows from a blob: address, never fetched`, async () => {
    const n = { ...nav };
    const shared = sheet(n);
    const s = page({ nav: n, fetched: cspFetch });
    const pic = I.blobUrl(new Blob(["GIF89a"]), "image/gif");
    assert.equal(await D.saveDirectUrl(pic, "loop.gif"), "shared");
    assert.equal(shared[0].files[0].type, "image/gif");
    assert.equal(shared[0].files[0].size, 6);
    assert.deepEqual([s.fetches, s.clicked], [[], []]);
    I.dropUrl(pic);
  });
}

test("a blob: address let go is held no longer", () => {
  const url = I.blobUrl(new Blob(["x"]), "image/png");
  assert.equal(I.blobOf(url)?.size, 1);
  I.dropUrl(url);
  assert.equal(I.blobOf(url), null);
  assert.equal(I.blobOf("data:image/png;base64,AA=="), null);
  assert.equal(I.blobOf(null), null);
});

test("a hub answer that says its length (within the most) is read a piece at a time, its size said as it comes", async () => {
  const nav = { userAgent: IPHONE };
  const shared = sheet(nav);
  const file = pieces(20 * MiB, MiB);
  const s = page({ nav, fetched: (u, init) => (init.method === "HEAD" ? hubFile() : file.answer(init)), ticket: { size: 20 * MiB, media_type: "video/mp4", name: "c.mp4" } });
  const saving = D.saveStreamTarget({ kind: "attachment", attachment: "att_1" }, "c.mp4");
  await file.give(20);
  assert.equal(await saving, true);
  assert.equal(shared[0].files[0].size, 20 * MiB, "every piece, once, in one File");
  assert.deepEqual(s.toasts, []);
});

