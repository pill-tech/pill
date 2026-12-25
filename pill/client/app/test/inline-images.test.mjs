// Pictures an agent's reply shows in place (`![alt](src)`): only a file where the thread runs, read through the hub
// with the thread, or an attachment the hub keeps, is ever drawn; a raster picture from a blob of its own, an SVG
// (only from a file named `.svg`) from a `data:` address, never a `blob:` one. A remote picture (http, https, //host,
// data:, javascript:, blob:) is never an <img> and never fetched. Pictures share a small cache: one read and one
// address per source, a few reads at once, an address let go once nothing shows it and it has left the cache.
// The pure parts first (what a source names, the renderer's hook, telling a picture by its bytes), then the words as a
// thread draws them, at iPad width, against a real hub.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { cmd, rows, seedTextDeliverable, uploadKept } from "./deliverables-seed.mjs";

const R = await load("md/imageRef");
const F = await load("attach/format");
const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const ATT_WORDS = /att_[0-9A-HJKMNP-TV-Z]{26}/;
const EVIL = [
  "http://evil.com/t.png",
  "https://evil.com/pixel.gif",
  "//evil.com/x.png",
  "data:image/png;base64,iVBORw0KGgo=",
  "javascript:alert(1)",
  "JaVaScRiPt:alert(1)",
  "vbscript:msgbox(1)",
  "blob:http://evil.com/1b2c",
  "file://evil.com/share/x.png",
  "file:////evil.com/share/x.png",
  "\\\\evil.com\\share\\x.png",
  "/\\evil.com/x.png",
  "\\/evil.com/x.png",
  "%5C/evil.com/x.png",
  "/%5Cevil.com/x.png",
  "ht%74ps://evil.com/x.png",
  "%2F%2Fevil.com/x.png",
  "pill-att://att_bad",
  "pill-att://evil.com/x.png",
  "mailto:a@evil.com",
  "#pill-img:https%3A%2F%2Fevil.com%2Fx.png",
  "",
];

test("a picture's source: only a file where the thread runs or an attachment the hub keeps", () => {
  assert.deepEqual(R.imageRef("chart.png"), { kind: "file", path: "chart.png", name: "chart.png", picture: true });
  assert.deepEqual(R.imageRef("./out/summary.webp"), { kind: "file", path: "./out/summary.webp", name: "summary.webp", picture: true });
  assert.deepEqual(R.imageRef("/tmp/chart.png"), { kind: "file", path: "/tmp/chart.png", name: "chart.png", picture: true });
  assert.deepEqual(R.imageRef("file:///tmp/a%20b.JPG"), { kind: "file", path: "/tmp/a b.JPG", name: "a b.JPG", picture: true });
  assert.deepEqual(R.imageRef("file://localhost/tmp/x.gif"), { kind: "file", path: "/tmp/x.gif", name: "x.gif", picture: true });
  assert.deepEqual(R.imageRef("lamp.svg"), { kind: "file", path: "lamp.svg", name: "lamp.svg", picture: true });
  assert.deepEqual(R.imageRef("C:\\work\\chart.png"), { kind: "file", path: "C:\\work\\chart.png", name: "chart.png", picture: true });
  // A file that is not a picture is still a file: linked to, never drawn.
  assert.deepEqual(R.imageRef("notes.pdf"), { kind: "file", path: "notes.pdf", name: "notes.pdf", picture: false });
  assert.deepEqual(R.imageRef(`pill-att://${ATT}`), { kind: "att", id: ATT, name: ATT });
  assert.deepEqual(R.imageRef(ATT), { kind: "att", id: ATT, name: ATT });
  for (const u of EVIL) {
    assert.equal(R.imageRef(u), null, u);
    assert.equal(R.imageSrc(u), null, u);
  }
  assert.equal(R.imageSrc("chart.png"), `${R.IMG_HASH}chart.png`);
  assert.equal(R.srcOfMarker(R.imageSrc("/tmp/a b.png")), "/tmp/a b.png");
  assert.equal(R.srcOfMarker("#pill-img:%E0%A4%A"), null, "a broken escape");
});

test("the renderer's <img> hook only ever makes an empty placeholder, never an <img>", () => {
  const img = (src, alt = "") => `<img data-markdown="img" src="${src}" alt="${alt}" loading="lazy">`;
  const out = R.imgHook(img(R.imageSrc("chart.png"), "Revenue &quot;Q3&quot; &lt;b&gt;"));
  assert.equal(out, `<span class="limg" data-limg="${R.IMG_HASH}chart.png" data-alt="Revenue &#34;Q3&#34; &#60;b&#62;"></span>`);
  for (const u of EVIL) assert.equal(R.imgHook(img(u, "x")), "", u);
  // A marker that holds a remote address is refused as well, however it got there.
  assert.equal(R.imgHook(img(`${R.IMG_HASH}${encodeURIComponent("https://evil.com/x.png")}`)), "");
  assert.equal(R.imgHook(img(`${R.IMG_HASH}${encodeURIComponent("ht%74ps://evil.com/x.png")}`)), "");
  assert.equal(R.imgHook(`<img data-markdown="img" alt="no source">`), "");
  // A quote in a source cannot break out of the placeholder's attribute.
  assert.doesNotMatch(R.imgHook(img(R.imageSrc(`a"onload="x.png`))), /"onload/);
});

test("a picture is told by its bytes, never by its name, and an SVG only from a file named .svg", () => {
  const b = (...v) => new Uint8Array(v);
  const s = (t) => new TextEncoder().encode(t);
  assert.equal(R.sniff(b(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0)), "image/png");
  assert.equal(R.sniff(b(0xff, 0xd8, 0xff, 0xe0)), "image/jpeg");
  assert.equal(R.sniff(s("GIF89a....")), "image/gif");
  assert.equal(R.sniff(s("RIFF\0\0\0\0WEBPVP8 ")), "image/webp");
  assert.equal(R.sniff(s("\0\0\0\x1cftypavif")), "image/avif");
  assert.equal(R.sniff(s('<svg xmlns="http://www.w3.org/2000/svg"/>')), "image/svg+xml");
  assert.equal(R.sniff(s('\uFEFF<?xml version="1.0"?>\n<!-- made -->\n<!DOCTYPE svg>\n<svg width="1">')), "image/svg+xml");
  // Illustrator: a doctype with an internal subset whose entities hold `>`.
  const illustrator = `<?xml version="1.0" encoding="utf-8"?>
<!-- Generator: Adobe Illustrator 27.0.0, SVG Export Plug-In . SVG Version: 6.00 Build 0)  -->
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
	<!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
	<!ENTITY ns_ai "http://ns.adobe.com/AdobeIllustrator/10.0/">
]>
<svg version="1.1" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10"/></svg>`;
  assert.equal(R.sniff(s(illustrator)), "image/svg+xml");
  for (const t of ["hello", "<html><svg></svg></html>", "%PDF-1.7", "<script>alert(1)</script><svg>", "<!-- never closed <svg>", "<!DOCTYPE svg [ never closed <svg>", ""]) {
    assert.equal(R.sniff(s(t)), null, t);
  }
  // An SVG only from a file named `.svg`: a `.png`, or an attachment, never becomes a drawing.
  const svg = s("<svg/>");
  assert.equal(R.pictureType(R.imageRef("a.svg"), svg), "image/svg+xml");
  assert.equal(R.pictureType(R.imageRef("A.SVG"), svg), "image/svg+xml");
  assert.equal(R.pictureType(R.imageRef("a.png"), svg), null);
  assert.equal(R.pictureType(R.imageRef(ATT), svg), null);
  assert.equal(R.pictureType(R.imageRef(ATT), b(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a)), "image/png");
});

test("telling an SVG takes linear time, however its comments are made", () => {
  const s = (t) => new TextEncoder().encode(t);
  for (const t of ["<!---->".repeat(600) + "x", "<!--".repeat(4000), "<!DOCTYPE " + "[".repeat(4000), "<?xml " + "<!--".repeat(4000), " ".repeat(16000) + "<!--"]) {
    const at = performance.now();
    assert.equal(R.sniff(s(t)), null);
    const took = performance.now() - at;
    assert.ok(took < 50, `${took.toFixed(1)}ms for ${JSON.stringify(t.slice(0, 20))}…`);
  }
  // Comments before it, many and closed, are still read through.
  assert.equal(R.sniff(s("<!---->".repeat(600) + "<svg/>")), "image/svg+xml");
});

test("an SVG's address is data:, made a piece at a time however large", () => {
  const svg = new TextEncoder().encode(`<svg xmlns="http://www.w3.org/2000/svg">${"<rect/>".repeat(300_000)}</svg>`);
  const url = R.svgUrl(svg);
  assert.ok(url.startsWith("data:image/svg+xml;base64,"));
  assert.equal(Buffer.from(url.slice("data:image/svg+xml;base64,".length), "base64").toString(), new TextDecoder().decode(svg));
  assert.equal(R.base64(new Uint8Array([0, 255, 1])), "AP8B");
});

test("a file's address on this device: an SVG's is data: and at most SVG_MOST bytes, never blob:; any other's a blob: let go with dropUrl", () => {
  const made = [], revoked = [];
  const make = URL.createObjectURL, revoke = URL.revokeObjectURL;
  URL.createObjectURL = (b) => (made.push(b.type), `blob:test/${made.length}`);
  URL.revokeObjectURL = (u) => void revoked.push(u);
  try {
    const svg = new TextEncoder().encode("<svg/>");
    assert.match(R.fileUrl(svg, R.SVG), /^data:image\/svg\+xml;base64,/);
    assert.throws(() => R.fileUrl(new Uint8Array(R.SVG_MOST + 1), R.SVG), /Too large to show/);
    assert.deepEqual(made, [], "never a blob: for an SVG");
    const png = R.fileUrl(new Uint8Array([0x89, 0x50]), "image/png");
    assert.equal(png, "blob:test/1");
    assert.deepEqual(made, ["image/png"]);
    R.dropUrl(png);
    R.dropUrl(R.svgUrl(svg));
    R.dropUrl(null);
    assert.deepEqual(revoked, [png], "only a blob: address is let go");
  } finally {
    URL.createObjectURL = make;
    URL.revokeObjectURL = revoke;
  }
});

test("no SVG is ever made a blob: anywhere in the app", async () => {
  const { readdirSync, readFileSync } = await import("node:fs");
  const { join } = await import("node:path");
  const src = new URL("../src", import.meta.url).pathname;
  const files = readdirSync(src, { recursive: true }).filter((f) => /\.(ts|tsx)$/.test(f) && !f.includes("vendor"));
  const bad = [];
  for (const f of files) {
    const text = readFileSync(join(src, f), "utf8");
    if (/new Blob\([^)]*(image\/svg\+xml|type:\s*SVG\b)/.test(text)) bad.push(f);
  }
  assert.deepEqual(bad, [], "an SVG made a blob");
});

// Its own test (`#38144` Minor 1): the reader's SVG read is checked even while the scan above fails on another file.
test("Files' reader shows an SVG through fileUrl under SVG_MOST; bytes held on this device are never a blob:", async () => {
  const { readFileSync } = await import("node:fs");
  const { join } = await import("node:path");
  const src = new URL("../src", import.meta.url).pathname;
  // Files' reader is the Deliverable Surface (DELIVERABLES_UNIFIED_SPEC 11.3): its picture adapter reads an SVG's bytes
  // up to SVG_MOST and draws them from fileUrl's data: address; bytes held on this device for it are never a blob:.
  const image = readFileSync(join(src, "deliverables/adapters/ImageAdapter.tsx"), "utf8");
  // Structure, not spelling (`#38144` M3): the bytes are read only when the plan says `data`, from the file's address
  // (a memo of it, whatever it is called), and never past SVG_MOST.
  assert.match(image, /useBytes\(\s*\(\)\s*=>\s*\(\s*\w+\(\)(?:\.via)?\s*===\s*"data"\s*\?\s*\w+(?:\(\)|\.fileUrl)\s*:\s*""\s*\)\s*,\s*SVG_MOST\s*(?:,\s*\w+\s*)?\)/);
  assert.match(image, /setSvg\(\{ s: "ok", src: fileUrl\(bytes, SVG\) \}\)/);
  const held = readFileSync(join(src, "deliverables/localBytes.ts"), "utf8");
  assert.match(held, /if \(isHeldSvg\(blob, hint\)\) \{\s*const url = `local:svg-\$\{\+\+heldSvgs\}`;/);
  assert.match(held, /const url = URL\.createObjectURL\(typed\);/, "any other a typed blob: address");
  // Over the line, an SVG preview is read to SVG_MOST at most (`overLineCap`, DL-2C follow-up R3 and its Step 3 ruling).
  assert.match(readFileSync(join(src, "deliverables/hubBridge.ts"), "utf8"), /if \(SVG_EXT\.has\(ext\) \|\| mime === "image\/svg\+xml"\) return SVG_MOST;/);
});

test("a comment on a picture: its anchor names the file or the attachment's own address, and is shown by its words, never an id", () => {
  const att = (id) => ({ on: "image", name: `pill-att://${id}`, shape: { shape: "box", x: 0, y: 0, w: 1, h: 1 } });
  assert.equal(F.placeOf(att(ATT)), "Picture");
  assert.equal(F.placeOf({ on: "image", name: ATT }), "Picture");
  assert.equal(F.placeOf(att(ATT), "Q3 chart"), "Q3 chart");
  assert.equal(F.placeOf(att(ATT), "Picture"), "Picture");
  // A file's comments are on its path, as before: even one under a thread's own folder.
  assert.equal(F.placeOf({ on: "image", name: "shots/home.png" }), "shots/home.png");
  const deep = "/Users/a/.pill/node/threads/thr_01M9A3PJ5RCCG7QN39RPS4P3A3/chart.png";
  assert.equal(F.placeOf({ on: "image", name: deep }), deep);
  // The title stays on the device: the agent gets the anchor alone, each attachment's address its own.
  const notes = [
    { id: "n1", anchor: att(ATT), text: "one", title: "Picture" },
    { id: "n2", anchor: att("att_01ARZ3NDEKTSV4RRFFQ69G5FA2"), text: "two", title: "Picture" },
  ];
  const sent = F.sendArgs("thr_x", "hi", notes, []);
  assert.deepEqual(sent.notes.map((n) => Object.keys(n).sort()), [["anchor", "text"], ["anchor", "text"]]);
  assert.notEqual(sent.notes[0].anchor.name, sent.notes[1].anchor.name);
  assert.equal(sent.notes[0].anchor.name, `pill-att://${ATT}`);
});

// ------------------------------------------------------------------ in the app

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#888"/></svg>`;
const SVG_HOSTILE = `<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><script>window.parent.__pwned = 1; window.__pwned = 1</script><image href="https://evil.com/svg-inner.png" width="10" height="10"/><rect width="40" height="20" fill="#888" onload="window.__pwned = 1"/></svg>`;
const SVG_DATA = /^data:image\/svg\+xml;base64,/;
// A PNG by its first bytes that no browser can decode.
const BROKEN_PNG = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.from("not really a picture at all")]).toString("base64");

let app;
let T;
// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 820, height: 1180, signal: stop.signal });
  await app.listen();
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Pictures", harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, JSON.stringify(made));
  T = made.output.row.id;
  // The hub's `files` and `attachment.picture` reads, watched and stood in for (but for the last test); every picture
  // element ever added (even for a moment), every blob address made and let go, and every resource the page asked for.
  await app.run(`(() => {
    const W = (window.__iw = { calls: [], files: {}, hold: {}, made: [], revoked: [], imgs: [], inflight: 0, most: 0, attReads: [], att: null });
    const p = __pill.the();
    W.realFiles = p.files;
    W.realRead = p.read;
    W.fake = async (args) => {
      if (args.what === "file") W.calls.push({ thread: args.thread, path: args.path });
      W.inflight++;
      W.most = Math.max(W.most, W.inflight);
      try {
        const h = W.hold[args.path];
        if (h) await h.promise;
        const f = W.files[args.path];
        if (f === undefined) return { piece: { error: "No such file" } };
        // The engine's own refusal, never the hub's: no line open (\`offline\`), or it went before the answer.
        if (typeof f === "object" && f.reject) throw new Error(f.reject);
        if (typeof f === "object") return { piece: f };
        return { piece: { size: atob(f).length, base64: f } };
      } finally {
        W.inflight--;
      }
    };
    p.files = W.fake;
    // The hub's read of a kept picture: a hub that has none refuses, as one from before attachment.picture does.
    p.read = async function (name, args) {
      if (name !== "attachment.picture") return W.realRead.call(p, name, args);
      W.attReads.push(args);
      if (!W.att) throw new Error("unknown read: attachment.picture");
      return { attachment: args.attachment, media_type: "image/png", bytes_b64: W.att, size: atob(W.att).length };
    };
    const make = URL.createObjectURL, revoke = URL.revokeObjectURL;
    URL.createObjectURL = (b) => { const u = make.call(URL, b); W.made.push(u); return u; };
    URL.revokeObjectURL = (u) => { W.revoked.push(u); return revoke.call(URL, u); };
    new MutationObserver((ms) => {
      for (const m of ms) for (const n of m.addedNodes) {
        if (n.nodeType !== 1) continue;
        for (const i of [n, ...n.querySelectorAll('img')]) if (i.tagName === 'IMG' && i.closest('.iw-host')) W.imgs.push(i.getAttribute('src'));
      }
    }).observe(document.body, { childList: true, subtree: true });
    W.held = (path) => { let resolve; const promise = new Promise((r) => (resolve = r)); W.hold[path] = { promise, resolve }; };
    W.release = (path) => { W.hold[path].resolve(); delete W.hold[path]; };
    W.mounts = [];
    W.mount = (text, opts = {}) => {
      const host = document.createElement('div');
      host.className = opts.outside ? 'iw-host' : 'th iw-host';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:5;background:var(--ground)';
      // Inside the app's own root, where its theme's tokens are.
      (document.querySelector('.pd') ?? document.body).append(host);
      const m = __pillWords.mount(host, { text, thread: opts.thread === undefined ? ${JSON.stringify(T)} : opts.thread, messageable: true, live: !!opts.live, ...(opts.still ? { hubImages: true, stillImages: true } : {}), ...(opts.hubImages ? { hubImages: true } : {}), ...(opts.noteTo !== undefined ? { noteTo: opts.noteTo } : {}) });
      const k = { host, ...m, close() { m.stop(); host.remove(); } };
      W.mounts.push(k);
      return W.mounts.length - 1;
    };
    // Each test starts with nothing shown and nothing kept.
    W.clear = () => { for (const m of W.mounts) m.close(); W.mounts = []; __pillWords.resetImageCache(); W.calls.length = 0; W.imgs.length = 0; W.most = 0; W.attReads.length = 0; };
    return true;
  })()`);
  await app.run(`(() => {
    const W = __iw, png = ${JSON.stringify(PNG)};
    for (const f of ["chart.png", "/tmp/chart.png", "/tmp/out/c.webp", "a.png", "b.png", "slow.png", "sa.png", "sb.png", "c1.png", "c2.png", "c3.png", "c4.png", "c5.png", "c6.png"]) W.files[f] = png;
    W.files["./out/lamp.svg"] = btoa(${JSON.stringify(SVG)});
    W.files["hostile.svg"] = btoa(${JSON.stringify(SVG_HOSTILE)});
    W.files["trick.png"] = btoa(${JSON.stringify(SVG)});
    W.files["fake.png"] = btoa("hello, not a picture");
    W.files["huge.png"] = { size: 40 << 20, base64: png };
    W.files["huge.svg"] = { size: 5 << 20, base64: btoa(${JSON.stringify(SVG)}) };
    // A file whose machine is away: what the hub says for a thread's sandbox that slept.
    W.files["away.png"] = { error: "the thread's sandbox is away" };
    // A picture far wider than the column.
    const c = document.createElement('canvas'); c.width = 2000; c.height = 40;
    const g = c.getContext('2d'); g.fillStyle = '#5A5C54'; g.fillRect(0, 0, 2000, 40);
    W.files["wide.png"] = c.toDataURL('image/png').split(',')[1];
    return true;
  })()`);
});
after(async () => {
  await app?.close();
  stop.abort();
});

const host = (n = "__iw.mounts.length - 1") => `__iw.mounts[${n}].host`;
/** The Deliverable Overlay a picture opens in: its title, its picture's address, whether it takes notes, and all its words. */
const overlay = `(() => { const o = document.querySelector('.dlo'); if (!o) return null; const i = o.querySelector('img.dla-img'); return { title: (o.querySelector('.dlv-title')?.textContent ?? '').trim(), src: i?.getAttribute('src') ?? null, drawn: !!i && i.complete && i.naturalWidth > 0, notes: !!o.querySelector('.dlo-count'), text: o.innerText, labels: [...o.querySelectorAll('[aria-label]')].map((e) => e.getAttribute('aria-label')).join(' ') }; })()`;
const shownIn = (app) => app.until(`(() => { const o = ${overlay}; return o && o.drawn ? o : null; })()`, 15_000);
async function closeOverlay(app) {
  await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-back')).click()`);
  await app.until(`!document.querySelector('.dlo')`);
}
/** Pictures drawn in a mount, once each has decoded. */
const drawn = (n) => `[...${host()}.querySelectorAll('img.limg-i')].filter((i) => i.complete && i.naturalWidth > 0).length === ${n}`;
const evilLoads = `performance.getEntriesByType('resource').filter((e) => /evil/.test(e.name)).map((e) => e.name)`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("a file where the thread runs is drawn in place: relative, absolute and file:// paths, read through the hub with the thread", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("Here it is.\n\n![Revenue by month](chart.png)\n\n![](/tmp/chart.png)\n\n![](file:///tmp/out/c.webp)\n\n![Lamp](./out/lamp.svg)\n\nend.")})`);
  await app.until(drawn(4), 15_000);
  const got = await app.run(`(() => ({
    srcs: [...${host()}.querySelectorAll('img')].map((i) => i.getAttribute('src')),
    alts: [...${host()}.querySelectorAll('img')].map((i) => i.alt),
    captions: [...${host()}.querySelectorAll('.limg-c')].map((c) => [c.textContent, c.getAttribute('aria-hidden')]),
    labels: [...${host()}.querySelectorAll('button.limg-b')].map((b) => b.getAttribute('aria-label')),
    calls: __iw.calls,
    max: getComputedStyle(${host()}.querySelector('img.limg-i')).maxHeight,
    border: getComputedStyle(${host()}.querySelector('.limg-b')).borderTopWidth,
    target: (() => { const r = ${host()}.querySelector('.limg-b').getBoundingClientRect(); return [r.width, r.height]; })(),
  }))()`);
  assert.ok(got.srcs.slice(0, 3).every((s) => s.startsWith("blob:")), JSON.stringify(got.srcs));
  assert.match(got.srcs[3], SVG_DATA, "an SVG never from a blob: address");
  assert.deepEqual(got.alts, ["Revenue by month", "chart.png", "c.webp", "Lamp"]);
  assert.deepEqual(got.captions, [["Revenue by month", "true"], ["Lamp", "true"]], "words under a picture only when they say more than its name, read once");
  assert.deepEqual(got.labels, ["Open Revenue by month", "Open chart.png", "Open c.webp", "Open Lamp"]);
  assert.deepEqual(got.calls.map((c) => c.path).sort(), ["./out/lamp.svg", "/tmp/chart.png", "/tmp/out/c.webp", "chart.png"]);
  assert.ok(got.calls.every((c) => c.thread === T), "read with the thread, so only inside what it may read");
  assert.equal(got.max, "480px");
  assert.equal(got.border, "1px");
  assert.ok(got.target[0] >= 44 && got.target[1] >= 44, `a 1px picture still a 44px target: ${got.target}`);
});

test("a picture wider than the column fits it", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![](wide.png)")})`);
  await app.until(drawn(1), 15_000);
  const [img, col] = await app.run(`[${host()}.querySelector('img.limg-i').getBoundingClientRect().width, ${host()}.querySelector('.pz-w').getBoundingClientRect().width]`);
  assert.ok(img <= col + 0.5, `${img} in ${col}`);
  assert.equal(await app.run(`${host()}.scrollWidth <= ${host()}.clientWidth`), true, "nothing wider than the screen");
});

test("a remote picture, or any other scheme, is never an <img> and is never fetched", async () => {
  const text = [
    "![a](http://evil.com/t.png)",
    "![b](https://evil.com/pixel.gif)",
    "![c](//evil.com/x.png)",
    "![d](data:image/png;base64,iVBORw0KGgo=)",
    "![e](javascript:alert(1))",
    "![f](vbscript:msgbox(1))",
    "![g](blob:http://evil.com/1b2c)",
    "![h](file://evil.com/share/x.png)",
    "![i](pill-att://evil.com/x.png)",
    "![j](ht%74ps://evil.com/x.png)",
    "![k](%5C/evil.com/x.png)",
    "![l](/%5Cevil.com/x.png)",
    '<img src="https://evil.com/raw.gif">',
    "[![m](https://evil.com/in-link.png)](https://pill.dev)",
    "![n][ref]",
    "",
    "[ref]: https://evil.com/ref.png",
    "",
    "end.",
  ].join("\n\n");
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify(text)})`);
  await app.until(`[...${host()}.querySelectorAll('p')].some((p) => p.textContent.includes('end.'))`, 15_000);
  await sleep(800);
  const got = await app.run(`({ imgs: __iw.imgs, now: ${host()}.querySelectorAll('img').length, holders: ${host()}.querySelectorAll('[data-limg]').length, calls: __iw.calls.length, evil: ${evilLoads}, html: ${host()}.innerHTML.includes('evil.com/t.png') })`);
  assert.deepEqual(got.imgs, [], "no <img>, not even for a moment");
  assert.equal(got.now, 0);
  assert.equal(got.holders, 0);
  assert.equal(got.calls, 0, "nothing read");
  assert.deepEqual(got.evil, [], "nothing fetched");
});

test("a picture outside a thread is not drawn, as before", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![x](chart.png)\n\nend.")}, { outside: true })`);
  await app.until(`${host()}.textContent.includes('end.')`, 15_000);
  await app.run(`__iw.mount(${JSON.stringify("![x](chart.png)\n\nend.")}, { thread: null })`);
  await app.until(`${host()}.textContent.includes('end.')`, 15_000);
  await sleep(400);
  assert.deepEqual(await app.run(`({ imgs: __iw.imgs, calls: __iw.calls.length })`), { imgs: [], calls: 0 });
});

test("a file that is not a picture is a link to it, never an <img>, named by its words", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![The notes](notes.pdf)\n\n![](plan.pdf)\n\nend.")})`);
  await app.until(`${host()}.querySelectorAll('button.limg-f').length === 2`, 15_000);
  assert.deepEqual(await app.run(`[...${host()}.querySelectorAll('button.limg-f')].map((b) => b.textContent)`), ["The notes", "plan.pdf"]);
  assert.deepEqual(await app.run(`({ imgs: __iw.imgs, calls: __iw.calls.length })`), { imgs: [], calls: 0 }, "not read to be drawn");
  // A tap opens it as a link to it does: at once in the Deliverable Overlay over the thread, read there by the surface
  // (a PDF a part at a time), never read whole here first, and never the legacy Review popup.
  await app.run(`${host()}.querySelector('button.limg-f').click()`);
  await app.until(`(() => { const o = ${overlay}; return !!o && o.title === 'notes.pdf'; })()`, 15_000);
  assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "no popup");
  assert.equal(await app.run(`__iw.calls.length`), 0, "never read whole here first");
  await closeOverlay(app);
});

/** Each failed picture's tile in a mount: its name, its status token and its actions, in order. */
const tiles = () => `[...${host()}.querySelectorAll('.limg-err')].map((t) => ({ name: t.querySelector('.limg-err-n').textContent, status: t.querySelector('.limg-err-s').textContent, actions: [...t.querySelectorAll('button')].map((b) => b.textContent), label: t.getAttribute('aria-label'), role: t.getAttribute('role') }))`;

test("a read that fails, bytes that are no picture, an SVG in a .png, or too large: a calm tile with why and Retry, never a broken <img>", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![](missing.png)\n\n![](fake.png)\n\n![](huge.png)\n\n![](trick.png)\n\n![](huge.svg)\n\n![](away.png)\n\nend.")})`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 6`, 15_000);
  const got = await app.run(tiles());
  assert.deepEqual(
    got.map((t) => [t.name, t.status, t.actions]),
    [
      ["missing.png", "Preview unavailable", ["Retry"]],
      ["fake.png", "Preview unavailable", ["Retry"]],
      ["huge.png", "Too large", ["Open file", "Retry"]],
      ["trick.png", "Preview unavailable", ["Retry"]],
      ["huge.svg", "Too large", ["Open file", "Retry"]],
      ["away.png", "Source offline", ["Retry"]],
    ],
  );
  assert.deepEqual(got.map((t) => t.role), Array(6).fill("group"));
  assert.equal(got[5].label, "away.png, Source offline");
  // Never the machine's own words (a path, an OS error, the hub's sentence), and no bare link in its place.
  assert.doesNotMatch(await app.run(`${host()}.innerText`), /sandbox is away|No such file|Too large to show|Not a picture/);
  assert.equal(await app.run(`${host()}.querySelectorAll('button.limg-f').length`), 0, "a picture that fails is never a bare link");
  assert.deepEqual(await app.run(`__iw.imgs`), []);
  assert.equal(await app.run(`${host()}.querySelectorAll('.limg-w').length`), 0, "nothing left waiting");
  // One row, never wider than the column.
  const box = await app.run(`(() => { const t = ${host()}.querySelector('.limg-err'); const r = t.getBoundingClientRect(); return { h: r.height, w: r.width, col: t.closest('.pz-w').getBoundingClientRect().width, over: t.scrollWidth > t.clientWidth }; })()`);
  assert.ok(box.h >= 44 && box.h <= 60, `a compact row: ${box.h}px`);
  assert.ok(box.w <= box.col, `within the column: ${box.w} of ${box.col}`);
  assert.equal(box.over, false);
});

test("Retry reads a picture again once its source is back, past the cache, and the tile stays put while it reads", async () => {
  await app.run(`(__iw.clear(), __iw.files["back.png"] = { error: "the thread's sandbox is away" }, __iw.mount(${JSON.stringify("![The chart](back.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  assert.deepEqual((await app.run(tiles())).map((t) => [t.name, t.status]), [["The chart", "Source offline"]]);
  // Still away: Retry asks again, and the tile says so again: the same tile, its Retry still holding the focus.
  const reads = await app.run(`__iw.calls.filter((c) => c.path === 'back.png').length`);
  const retryButton = `[...${host()}.querySelectorAll('.limg-err button')].find((b) => b.textContent === 'Retry')`;
  await app.run(`(() => { ${host()}.querySelector('.limg-err').dataset.tag = 'first'; const b = ${retryButton}; b.focus(); b.click(); return true; })()`);
  await app.until(`__iw.calls.filter((c) => c.path === 'back.png').length > ${reads} && !${host()}.querySelector('.limg-err[aria-busy=true]')`, 15_000);
  assert.equal(await app.run(`${host()}.querySelectorAll('.limg-err').length`), 1);
  assert.equal(await app.run(`${host()}.querySelector('.limg-err').dataset.tag`), "first", "the same tile, never drawn again");
  assert.equal(await app.run(`document.activeElement === ${retryButton}`), true, "Retry keeps the focus");
  // Back, and held while it reads: the tile stays (busy, its Retry not pressed twice), never the big waiting frame.
  await app.run(`(__iw.files["back.png"] = ${JSON.stringify(PNG)}, __iw.held("back.png"), true)`);
  await app.run(`(() => { const b = ${retryButton}; b.focus(); b.click(); return true; })()`);
  await app.until(`!!${host()}.querySelector('.limg-err[aria-busy=true] button[aria-disabled=true]')`, 15_000);
  assert.equal(await app.run(`${host()}.querySelectorAll('.limg-w').length`), 0, "no waiting frame while it is tried again");
  await app.run(`__iw.release("back.png")`);
  await app.until(drawn(1), 15_000);
  assert.equal(await app.run(`${host()}.querySelectorAll('.limg-err').length`), 0);
  assert.equal(await app.run(`${host()}.querySelector('button.limg-b').getAttribute('aria-label')`), "Open The chart");
  // Retry had the focus: the picture that took its place has it, never the page's body.
  await app.until(`document.activeElement === ${host()}.querySelector('button.limg-b')`, 5_000);
});

/** A tapped Retry's busy hold, read from LocalImage.tsx itself so the tests never drift from it. */
const HOLD = Number(/const RETRY_HOLD_MS = (\d+);/.exec(readFileSync(new URL("../src/md/LocalImage.tsx", import.meta.url), "utf8"))?.[1]);
/** The picture's polite status in a mount: outside its tile, never inside a busy group. */
const liveIn = (h) => `${h}.querySelector('.limg-sr[role=status]')`;

test("a Retry that fails at once stays busy a moment, its polite status says Retrying then why, and a second tap is no second read", async () => {
  assert.ok(HOLD >= 300 && HOLD <= 450, `RETRY_HOLD_MS read from the source: ${HOLD}`);
  await app.run(`(__iw.clear(), __iw.files["gone.png"] = { error: "the thread's sandbox is away" }, __iw.mount(${JSON.stringify("![The plan](gone.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  // Polite, empty until a Retry, and outside the tile (the busy group) altogether.
  assert.deepEqual(await app.run(`(() => { const s = ${liveIn(host())}; return { live: s.getAttribute('aria-live'), text: s.textContent, inTile: !!s.closest('.limg-err'), inBusy: !!s.closest('[aria-busy]') }; })()`), { live: "polite", text: "", inTile: false, inBusy: false });
  const got = await app.run(`new Promise((done) => {
    const h = ${host()}, t = h.querySelector('.limg-err'), s = ${liveIn("h")};
    const b = [...t.querySelectorAll('button')].find((x) => x.textContent === 'Retry');
    const reads = () => __iw.calls.filter((c) => c.path === 'gone.png').length;
    const n0 = reads(), cues = [], boxes = [];
    // Each word it says, and how large it is drawn while it says it: never more than a point.
    const mo = new MutationObserver(() => { cues.push(s.textContent); const r = s.getBoundingClientRect(); boxes.push({ text: s.textContent, w: r.width, h: r.height, inBusy: !!s.closest('[aria-busy=true]') }); });
    mo.observe(s, { childList: true, characterData: true, subtree: true });
    const t0 = performance.now();
    b.focus(); b.click();
    // A second tap, as a person makes one: its own task, while the first is still busy.
    setTimeout(() => b.click(), 40);
    let busySeen = false;
    const poll = () => {
      const busy = t.getAttribute('aria-busy') === 'true' && b.getAttribute('aria-disabled') === 'true';
      if (busy) busySeen = true;
      if (busySeen && !busy) {
        mo.disconnect();
        return done({ ms: performance.now() - t0, cues, boxes, cue: s.textContent, same: ${liveIn("h")} === s, reads: reads() - n0, tile: h.querySelector('.limg-err') === t, focus: document.activeElement === b, status: t.querySelector('.limg-err-s').textContent });
      }
      if (performance.now() - t0 > 8000) return (mo.disconnect(), done({ timeout: true, busySeen, cues }));
      setTimeout(poll, 8);
    };
    poll();
  })`);
  assert.ok(!got.timeout, JSON.stringify(got));
  assert.ok(got.ms >= HOLD - 40, `busy long enough to be seen: ${got.ms}ms of ${HOLD}`);
  assert.ok(got.ms < HOLD + 1500, `and no longer than a moment: ${got.ms}ms`);
  assert.equal(got.reads, 1, "the second tap while busy is no second read");
  assert.deepEqual(got.cues, ["Retrying", "Source offline"], "said as it starts, then why: tokens, never a sentence");
  assert.equal(got.cue, "Source offline");
  const saying = got.boxes.find((b) => b.text === "Retrying");
  assert.ok(saying && saying.w <= 1 && saying.h <= 1, `never drawn while it says Retrying: ${JSON.stringify(saying)}`);
  assert.equal(saying.inBusy, false, "never inside the busy tile");
  assert.equal(got.same, true, "the same live region throughout");
  assert.equal(got.status, "Source offline");
  assert.equal(got.tile, true, "the same tile");
  assert.equal(got.focus, true, "Retry keeps the focus");
});

test("a tall picture back on Retry takes the focus where it is: the thread is never scrolled to it", async () => {
  const words = Array.from({ length: 40 }, (_, i) => `Line ${i + 1} of the run's notes.`).join("\n\n");
  await app.run(`(() => {
    const c = document.createElement('canvas'); c.width = 200; c.height = 2000;
    const g = c.getContext('2d'); g.fillStyle = '#5A5C54'; g.fillRect(0, 0, 200, 2000);
    __iw.tall = c.toDataURL('image/png').split(',')[1];
    __iw.clear(); __iw.files["tall.png"] = { error: "the thread's sandbox is away" };
    __iw.mount(${JSON.stringify(`${words}\n\n![The tall chart](tall.png)\n\nend.`)});
    return true;
  })()`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  // The tile just above the bottom of the screen, its Retry focused where it is.
  const before = await app.run(`(() => {
    const h = ${host()}; h.style.overflowAnchor = 'none';
    const t = h.querySelector('.limg-err');
    h.scrollTop += t.getBoundingClientRect().top - (h.clientHeight - 120);
    const b = [...t.querySelectorAll('button')].find((x) => x.textContent === 'Retry');
    b.focus({ preventScroll: true });
    return { top: h.scrollTop, room: h.clientHeight - t.getBoundingClientRect().top };
  })()`);
  assert.ok(before.room > 60 && before.room < 200, `the tile near the bottom: ${JSON.stringify(before)}`);
  await app.run(`(__iw.files["tall.png"] = __iw.tall, [...${host()}.querySelectorAll('.limg-err button')].find((b) => b.textContent === 'Retry').click(), true)`);
  await app.until(drawn(1), 15_000);
  await app.until(`document.activeElement === ${host()}.querySelector('button.limg-b')`, 5_000);
  const after = await app.run(`(() => { const h = ${host()}; return { top: h.scrollTop, tall: h.querySelector('button.limg-b').getBoundingClientRect().bottom > h.clientHeight }; })()`);
  assert.equal(after.tall, true, "the picture runs past the bottom of the screen");
  assert.ok(Math.abs(after.top - before.top) <= 1, `never scrolled: ${before.top} then ${after.top}`);
});

test("a Retry's busy hold goes with its tile: the hold itself is let go as the tile leaves mid-hold, and never fires", async () => {
  await app.run(`(__iw.clear(), __iw.files["gone.png"] = { error: "the thread's sandbox is away" }, __iw.mount(${JSON.stringify("![The plan](gone.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  const got = await app.run(`new Promise((done) => {
    const h = ${host()}, t = h.querySelector('.limg-err');
    const b = [...t.querySelectorAll('button')].find((x) => x.textContent === 'Retry');
    const reads = () => __iw.calls.filter((c) => c.path === 'gone.png').length;
    const n0 = reads();
    // Only the hold: a timer for what is left of ${HOLD}ms after a Retry that failed at once (a few ms in).
    const st = window.setTimeout, ct = window.clearTimeout, holds = new Map();
    let t0 = 0;
    window.setTimeout = function (f, ms, ...a) {
      const lo = ${HOLD} - (performance.now() - t0) - 2;
      const id = st.call(window, (...x) => { const k = holds.get(id); if (k) k.fired = true; return f(...x); }, ms, ...a);
      if (t0 && ms > lo && ms <= ${HOLD}) holds.set(id, { ms, cleared: false, fired: false });
      return id;
    };
    window.clearTimeout = function (id) { const k = holds.get(id); if (k) k.cleared = true; return ct.call(window, id); };
    const back = () => ((window.setTimeout = st), (window.clearTimeout = ct));
    t0 = performance.now();
    b.click();
    const poll = () => {
      if (reads() > n0 && holds.size) {
        const busy = t.getAttribute('aria-busy') === 'true';
        const before = [...holds.values()].map((k) => ({ ...k }));
        __iw.clear();
        // Past the hold: it never fired, and the tile and its live region are gone.
        return st.call(window, () => { back(); done({ busy, before, after: [...holds.values()], tiles: document.querySelectorAll('.iw-host .limg-err').length, live: document.querySelectorAll('.iw-host .limg-sr').length }); }, ${HOLD} + 150);
      }
      if (performance.now() - t0 > 5000) return (back(), done({ timeout: true, reads: reads() - n0, holds: holds.size }));
      st.call(window, poll, 4);
    };
    poll();
  })`);
  assert.ok(!got.timeout, JSON.stringify(got));
  assert.equal(got.busy, true, "still held busy when the tile left");
  assert.equal(got.before.length, 1, `one hold set: ${JSON.stringify(got.before)}`);
  assert.equal(got.before[0].cleared, false, "pending when the tile left");
  assert.deepEqual(got.after.map((k) => [k.cleared, k.fired]), [[true, false]], "let go with its tile, never fired");
  assert.deepEqual([got.tiles, got.live], [0, 0]);
});

test("a line that opens during a tapped Retry's busy hold is never lost: the picture is read again at once and comes back", async () => {
  await app.run(`(__iw.clear(), __iw.files["down.png"] = { reject: "offline" }, __iw.mount(${JSON.stringify("![The map](down.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  assert.deepEqual((await app.run(tiles())).map((t) => [t.name, t.status]), [["The map", "Source offline"]]);
  const got = await app.run(`new Promise((done) => {
    const h = ${host()}, t = h.querySelector('.limg-err');
    const b = [...t.querySelectorAll('button')].find((x) => x.textContent === 'Retry');
    const reads = () => __iw.calls.filter((c) => c.path === 'down.png').length;
    const n0 = reads(), t0 = performance.now();
    b.click();
    const poll = () => {
      // The tap's read refused at once (still offline): held busy. The line opens now, the source with it.
      if (reads() > n0) return setTimeout(() => {
        const busy = t.getAttribute('aria-busy') === 'true', at = performance.now() - t0;
        __iw.files["down.png"] = ${JSON.stringify(PNG)};
        __pill.line.open();
        done({ busy, at });
      }, 30);
      if (performance.now() - t0 > 5000) return done({ timeout: true });
      setTimeout(poll, 4);
    };
    poll();
  })`);
  assert.ok(!got.timeout, JSON.stringify(got));
  assert.equal(got.busy, true, `the line opened during the hold (${got.at}ms)`);
  assert.ok(got.at < HOLD, `within the hold: ${got.at}ms of ${HOLD}`);
  await app.until(drawn(1), 15_000);
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'down.png').length`), 3, "the first read, the tap's, and one more as the line opened");
  assert.equal(await app.run(`${liveIn(host())}.textContent`), "", "back: nothing left said");
});

test("a picture read again by itself as a line comes back says nothing; bytes that do not draw after a tapped Retry are said", async () => {
  await app.run(`(__iw.clear(), __iw.files["quiet.png"] = { reject: "offline" }, __iw.mount(${JSON.stringify("![The quiet one](quiet.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  await app.run(`(() => { const s = ${liveIn(host())}; s.dataset.tag = 'live'; __iw.cues = []; __iw.cueWatch = new MutationObserver(() => __iw.cues.push(s.textContent)); __iw.cueWatch.observe(s, { childList: true, characterData: true, subtree: true }); return true; })()`);
  const reads = () => app.run(`__iw.calls.filter((c) => c.path === 'quiet.png').length`);
  const n0 = await reads();
  // Still down as the line opens: read again by itself, fails again, and says nothing.
  await app.run(`(__pill.line.open(), true)`);
  await app.until(`__iw.calls.filter((c) => c.path === 'quiet.png').length > ${n0} && !${host()}.querySelector('.limg-err[aria-busy=true]')`, 15_000);
  await sleep(HOLD + 100);
  assert.deepEqual(await app.run(`__iw.cues`), [], "a read again by itself is silent");
  // Back as the line opens again: drawn, still silent.
  await app.run(`(__iw.files["quiet.png"] = ${JSON.stringify(PNG)}, __pill.line.open(), true)`);
  await app.until(drawn(1), 15_000);
  assert.deepEqual(await app.run(`__iw.cues`), [], "and coming back by itself is silent too");
  assert.equal(await app.run(`${liveIn(host())}.dataset.tag`), "live", "one live region, kept as the picture took the tile's place");
  await app.run(`(__iw.cueWatch.disconnect(), true)`);

  // Bytes that do not draw: a tapped Retry reads them (ok), the <img> fails to decode, and that is said.
  await app.run(`(__iw.clear(), __iw.files["undrawn.png"] = ${JSON.stringify(BROKEN_PNG)}, __iw.mount(${JSON.stringify("![](undrawn.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  assert.equal(await app.run(`${liveIn(host())}.textContent`), "", "a picture that never drew on its own says nothing");
  await app.run(`(() => { const s = ${liveIn(host())}; s.dataset.tag = 'live'; __iw.cues = []; __iw.cueWatch = new MutationObserver(() => __iw.cues.push(s.textContent)); __iw.cueWatch.observe(s, { childList: true, characterData: true, subtree: true }); __iw.held("undrawn.png"); [...${host()}.querySelectorAll('.limg-err button')].find((b) => b.textContent === 'Retry').click(); return true; })()`);
  // Held while it reads: Retrying is said; then its bytes come, do not draw, and that is said.
  await app.until(`${liveIn(host())}?.textContent === 'Retrying'`, 15_000);
  await app.run(`__iw.release("undrawn.png")`);
  await app.until(`${liveIn(host())}?.textContent === 'Preview unavailable' && ${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  assert.deepEqual(await app.run(`__iw.cues.filter(Boolean)`), ["Retrying", "Preview unavailable"]);
  assert.equal(await app.run(`${liveIn(host())}.dataset.tag`), "live", "the same live region through the tile, the picture and the tile again");
  await app.run(`(__iw.cueWatch.disconnect(), true)`);
});

test("a picture whose bytes do not draw: Retry reads it again past the cache, and the address that did not draw is let go", async () => {
  await app.run(`(__iw.clear(), __iw.files["broken.png"] = ${JSON.stringify(BROKEN_PNG)}, __iw.mount(${JSON.stringify("![](broken.png)\n\nend.")}), true)`);
  // A PNG by its first bytes, so it is kept and drawn: the <img> fails to decode it, and the tile says so.
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  assert.deepEqual((await app.run(tiles())).map((t) => [t.name, t.status]), [["broken.png", "Preview unavailable"]]);
  const bad = await app.run(`__iw.imgs.at(-1)`);
  assert.match(bad, /^blob:/);
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(bad)})`), false, "still kept");
  const reads = await app.run(`__iw.calls.filter((c) => c.path === 'broken.png').length`);
  await app.run(`(__iw.files["broken.png"] = ${JSON.stringify(PNG)}, [...${host()}.querySelectorAll('.limg-err button')].find((b) => b.textContent === 'Retry').click(), true)`);
  await app.until(drawn(1), 15_000);
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'broken.png').length`), reads + 1, "read again, never the cached bytes");
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(bad)})`), true, "the address that did not draw is let go");
  assert.notEqual(await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`), bad);
});

test("a read that fails because this device's line is down says Source offline, and reads again by itself once a line opens", async () => {
  await app.run(`(__iw.clear(), __iw.files["line.png"] = { reject: "offline" }, __iw.files["drop.png"] = { reject: "the line dropped" }, __iw.mount(${JSON.stringify("![](chart.png)\n\n![The line](line.png)\n\n![](drop.png)\n\n![](missing.png)\n\nend.")}), true)`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 3 && ${drawn(1)}`, 15_000);
  // Out of reach, not broken: never Preview unavailable, never the engine's own words.
  assert.deepEqual(
    (await app.run(tiles())).map((t) => [t.name, t.status]),
    [
      ["The line", "Source offline"],
      ["drop.png", "Source offline"],
      ["missing.png", "Preview unavailable"],
    ],
  );
  assert.doesNotMatch(await app.run(`${host()}.innerText`), /the line dropped|^offline$/im);
  const missing = await app.run(`__iw.calls.filter((c) => c.path === 'missing.png').length`);
  await app.run(`(${host()}.querySelector('img.limg-i').dataset.tag = 'shown', true)`);
  // The sources are back and a line opens again: both are read again by themselves, no Retry tapped.
  await app.run(`(__iw.files["line.png"] = ${JSON.stringify(PNG)}, __iw.files["drop.png"] = ${JSON.stringify(PNG)}, __pill.line.open(), true)`);
  await app.until(drawn(3), 15_000);
  assert.deepEqual((await app.run(tiles())).map((t) => [t.name, t.status]), [["missing.png", "Preview unavailable"]]);
  // A picture missing for good is not asked again, and one already shown is never drawn again as the line comes back.
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'missing.png').length`), missing);
  assert.equal(await app.run(`${host()}.querySelector('img.limg-i[data-tag=shown]')?.getAttribute('alt') ?? null`), "chart.png");
});

test("Open file on a picture too large to show opens the file, as a link to it does", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![](huge.png)\n\nend.")})`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 1`, 15_000);
  await app.run(`[...${host()}.querySelectorAll('.limg-err button')].find((b) => b.textContent === 'Open file').click()`);
  await app.until(`(() => { const o = ${overlay}; return !!o && o.title === 'huge.png'; })()`, 15_000);
  await closeOverlay(app);
});

test("a picture inside a link that cannot be shown: only words in the link, never a button inside it", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("[![The chart](away.png)](notes.md)\n\nend.")})`);
  await app.until(`!!${host()}.querySelector('a .limg-xl')`, 15_000);
  const got = await app.run(`(() => { const a = ${host()}.querySelector('a'); const x = a.querySelector('.limg-xl'); return { buttons: ${host()}.querySelectorAll('a button').length, tiles: ${host()}.querySelectorAll('.limg-err').length, name: x.querySelector('.limg-err-n').textContent, status: x.querySelector('.limg-err-s').textContent, label: x.getAttribute('aria-label') }; })()`);
  assert.deepEqual(got, { buttons: 0, tiles: 0, name: "The chart", status: "Source offline", label: "The chart, Source offline" });
  // It reads as the link it is, in a thread (`.th`), a highlight (`.pz-hi`) and a wiki page (`.wk`) alike: its name in
  // the link's own ink, underlined in the link's own underline color; its status token muted and plain.
  for (const place of ["th", "pz-hi", "wk"]) {
    const ink = await app.run(`(() => {
      const h = ${host()}; h.className = ${JSON.stringify(place)} + ' iw-host';
      const a = h.querySelector('a'), x = a.querySelector('.limg-xl'), n = x.querySelector('.limg-err-n'), s = x.querySelector('.limg-err-s');
      const probe = document.createElement('span'); probe.style.color = 'var(--u-text-2)'; h.append(probe);
      const muted = getComputedStyle(probe).color; probe.remove();
      const cs = (e) => getComputedStyle(e);
      return { link: cs(a).color, icon: cs(x.querySelector('.limg-err-i')).color, name: cs(n).color, line: cs(n).textDecorationLine, lineColor: cs(n).textDecorationColor, linkLine: cs(a).textDecorationLine, linkLineColor: cs(a).textDecorationColor, box: cs(x).textDecorationLine, status: cs(s).color, statusLine: cs(s).textDecorationLine, muted };
    })()`);
    assert.equal(ink.linkLine, "underline", `${place}: the link is underlined`);
    assert.equal(ink.name, ink.link, `${place}: the name in the link's ink`);
    assert.equal(ink.icon, ink.link, `${place}: the icon in the link's ink`);
    assert.equal(ink.line, "underline", `${place}: the name underlined`);
    assert.equal(ink.lineColor, ink.linkLineColor, `${place}: in the link's own underline color`);
    assert.equal(ink.box, "none", `${place}: the box draws no underline of its own`);
    assert.equal(ink.statusLine, "none", `${place}: the status token is never underlined`);
    assert.equal(ink.status, ink.muted, `${place}: the status token stays muted`);
    assert.notEqual(ink.status, ink.link, `${place}: muted, apart from the link's ink`);
  }
  await app.run(`(${host()}.className = 'th iw-host', true)`);
});

test("a picture only drawn (no link around it) that cannot be shown: its words stay muted and are never underlined", async () => {
  // Words read with no thread, as Review's own page draws them (`stillImages`): an attachment the hub has none of.
  const att = await app.run(`(() => { const a = __iw.att; __iw.att = null; return a; })()`);
  try {
    await app.run(`(__iw.clear(), __iw.mount(${JSON.stringify(`![The chart](pill-att://${ATT})\n\nend.`)}, { still: true, thread: "", outside: true }), true)`);
    await app.until(`!!${host()}.querySelector('.limg-xl')`, 15_000);
    const got = await app.run(`(() => { const h = ${host()}, x = h.querySelector('.limg-xl'), n = x.querySelector('.limg-err-n'); const probe = document.createElement('span'); probe.style.color = 'var(--u-text-2)'; x.parentElement.append(probe); const muted = getComputedStyle(probe).color; probe.remove(); return { links: h.querySelectorAll('a').length, buttons: h.querySelectorAll('button').length, hub: !!x.closest('.pz-hi'), name: getComputedStyle(n).color, line: getComputedStyle(n).textDecorationLine, muted }; })()`);
    assert.deepEqual(got, { links: 0, buttons: 0, hub: true, name: got.muted, line: "none", muted: got.muted });
  } finally {
    await app.run(`(__iw.att = ${JSON.stringify(att)}, true)`);
  }
});

test("an SVG is drawn only as an <img> from a data: address: its scripts never run and what it names is never fetched", async () => {
  const made = await app.run(`__iw.made.length`);
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![](hostile.svg)\n\nend.")})`);
  await app.until(drawn(1), 15_000);
  await sleep(500);
  assert.match(await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`), SVG_DATA);
  assert.equal(await app.run(`__iw.made.length`), made, "no blob: address made for an SVG");
  assert.deepEqual(await app.run(`({ pwned: !!window.__pwned, svg: ${host()}.querySelectorAll('svg').length, evil: ${evilLoads} })`), { pwned: false, svg: 0, evil: [] });
  // Opened full size too (the Deliverable Overlay): a data: address of its checked bytes, never a blob: one.
  await app.run(`${host()}.querySelector('button.limg-b').click()`);
  const big = await shownIn(app);
  assert.match(big.src, SVG_DATA);
  assert.equal(await app.run(`__iw.made.length`), made);
  assert.deepEqual(await app.run(`({ pwned: !!window.__pwned, evil: ${evilLoads} })`), { pwned: false, evil: [] });
  await closeOverlay(app);
});

test("an attachment the hub keeps: read with attachment.picture, unavailable when the hub has none, and never shown by its id", async () => {
  const text = `![Q3 chart](pill-att://${ATT})\n\n![](${ATT})\n\n![${ATT}](pill-att://${ATT})\n\nend.`;
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify(text)})`);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 3`, 15_000);
  assert.deepEqual((await app.run(tiles())).map((t) => [t.name, t.status]), [["Q3 chart", "Preview unavailable"], ["Picture", "Preview unavailable"], ["Picture", "Preview unavailable"]]);
  assert.doesNotMatch(await app.run(`${host()}.innerText`), ATT_WORDS, "no attachment id on a tile");
  assert.deepEqual(await app.run(`__iw.attReads[0]`), { attachment: ATT, thread: T }, "the hub's own read, with the thread");
  assert.deepEqual(await app.run(`({ imgs: __iw.imgs, calls: __iw.calls.length })`), { imgs: [], calls: 0 });

  // Once the hub has it: the pictures on screen are read again when another reader is set, with no new words.
  await app.run(`(__iw.att = ${JSON.stringify(PNG)}, __pillWords.setAttachmentReader(null), true)`);
  await app.until(drawn(3), 15_000);
  const shown = await app.run(`(() => ({
    alts: [...${host()}.querySelectorAll('img')].map((i) => i.alt),
    labels: [...${host()}.querySelectorAll('button')].map((b) => b.getAttribute('aria-label')),
    text: ${host()}.innerText,
  }))()`);
  assert.deepEqual(shown.alts, ["Q3 chart", "Picture", "Picture"]);
  assert.deepEqual(shown.labels, ["Open Q3 chart", "Open Picture", "Open Picture"]);
  assert.doesNotMatch(JSON.stringify(shown), ATT_WORDS, "no attachment id on screen");
  // Opened full size, its title is its words, never its id.
  await app.run(`[...${host()}.querySelectorAll('button.limg-b')][1].click()`);
  const opened = await shownIn(app);
  assert.equal(opened.title, "Picture");
  assert.doesNotMatch(opened.text + opened.labels, ATT_WORDS);
  await closeOverlay(app);

  // A reader of the app's own, set later, is used for the pictures already on screen.
  await app.run(`(() => {
    __iw.ownReads = [];
    __pillWords.resetImageCache();
    __pillWords.setAttachmentReader(async (thread, id, opts) => { __iw.ownReads.push({ thread, id, most: opts && opts.most }); return Uint8Array.from(atob(${JSON.stringify(PNG)}), (c) => c.charCodeAt(0)); });
    return true;
  })()`);
  try {
    await app.until(`__iw.ownReads.length >= 2`, 15_000);
    assert.deepEqual(await app.run(`__iw.ownReads[0]`), { thread: T, id: ATT, most: 16 << 20 });
  } finally {
    await app.run(`(__pillWords.setAttachmentReader(null), __iw.att = null, true)`);
  }
});

test("two attachments with no words are two pictures in the overlay: each its own comments, both called Picture, no id on screen", async () => {
  const ATT2 = "att_01ARZ3NDEKTSV4RRFFQ69G5FA2";
  const D = JSON.stringify(T);
  const notes = `__pill.canvas.notes(${D})`;
  assert.deepEqual(await app.run(notes), [], "an empty draft to start");
  await app.run(`(__iw.att = ${JSON.stringify(PNG)}, __pillWords.setAttachmentReader(null), __iw.clear(), __iw.mount(${JSON.stringify(`![](pill-att://${ATT})\n\n![](pill-att://${ATT2})\n\nend.`)}), true)`);
  try {
    await app.until(drawn(2), 15_000);
    const comment = async (n, words) => {
      await app.run(`[...${host()}.querySelectorAll('button.limg-b')][${n}].click()`);
      await shownIn(app);
      const field = `document.querySelector('.dlo .dlv-notes-field textarea')`;
      if (!(await app.run(`!!${field}`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
      await app.until(`!!${field}`);
      await app.run(`(() => { const t = ${field}; t.value = ${JSON.stringify(words)}; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
      await app.until(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim() === '1 note'`);
      const seen = await app.run(`(() => { const o = ${overlay}; return { title: o.title, alt: document.querySelector('.dlo img.dla-img').alt, words: [...document.querySelectorAll('.dlo .dlv-notes .dlv-note-body')].map((c) => c.textContent.trim()), all: o.text, labels: o.labels }; })()`);
      await closeOverlay(app);
      return seen;
    };
    const first = await comment(0, "first");
    assert.deepEqual({ title: first.title, alt: first.alt, words: first.words }, { title: "Picture", alt: "Picture", words: ["first"] });
    // The second is another picture: none of the first's comments on it.
    const second = await comment(1, "second");
    assert.deepEqual({ title: second.title, alt: second.alt, words: second.words }, { title: "Picture", alt: "Picture", words: ["second"] }, "the first's comment shown on the second");
    for (const s of [first, second]) assert.doesNotMatch(s.all + s.labels, ATT_WORDS, "no attachment id in the overlay");
    // Each comment is on its own attachment's address (the agent's anchor), called Picture on the device.
    const kept = await app.run(notes);
    assert.deepEqual(kept.map((n) => [n.anchor.on, n.anchor.name, n.title, n.text]), [
      ["image", `pill-att://${ATT}`, "Picture", "first"],
      ["image", `pill-att://${ATT2}`, "Picture", "second"],
    ]);
    assert.deepEqual(kept[0].anchor.shape, { shape: "box", x: 0, y: 0, w: 1, h: 1 }, "a note on the whole picture: a box over all of it");
    // The composer's chips: Picture, twice, and no id.
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${D} } })`);
    await app.until(`document.querySelectorAll('.acs .acw').length === 2`, 15_000);
    const chips = await app.run(`({ words: [...document.querySelectorAll('.acs .acw')].map((c) => c.textContent), all: document.querySelector('.acs').innerText + [...document.querySelectorAll('.acs [aria-label]')].map((e) => e.getAttribute('aria-label')).join(' ') })`);
    // "Picture" is no name (M3): an unnamed picture's chip is where on it alone, never "Picture · Whole image".
    assert.deepEqual(chips.words, ["Whole image", "Whole image"], "each picture's place on it, as a token");
    assert.doesNotMatch(chips.all, ATT_WORDS, "no attachment id in the chips");
    for (let i = 0; i < 2; i++) await app.run(`document.querySelector('.acs button[aria-label^="Remove the comment on"]').click()`), await app.until(`document.querySelectorAll('.acs .acw').length === ${1 - i}`);
    assert.deepEqual(await app.run(notes), []);
  } finally {
    await app.run(`(__pillWords.setAttachmentReader(null), __iw.att = null, __pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  }
});

test("one read and one address for a source however often it is shown, and none again when it is shown again", async () => {
  const made = await app.run(`(__iw.clear(), __iw.made.length)`);
  await app.run(`__iw.mount(${JSON.stringify(Array(5).fill("![](a.png)").join("\n\n"))})`);
  await app.until(drawn(5), 15_000);
  const srcs = await app.run(`[...${host()}.querySelectorAll('img.limg-i')].map((i) => i.getAttribute('src'))`);
  assert.equal(new Set(srcs).size, 1, "one address");
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'a.png').length`), 1, "one read");
  assert.equal(await app.run(`__iw.made.length`), made + 1, "one blob");

  // Gone and drawn again (a list that draws it again): read from the cache, the same address, still good.
  await app.run(`(__iw.mounts.at(-1).close(), __iw.mounts.pop(), true)`);
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(srcs[0])})`), false, "kept while it may be shown again");
  await app.run(`__iw.mount(${JSON.stringify("![](a.png)")})`);
  await app.until(drawn(1), 15_000);
  assert.equal(await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`), srcs[0]);
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'a.png').length`), 1, "no read again");
  assert.equal(await app.run(`__iw.made.length`), made + 1);
});

test("at most four reads at once; the rest wait their turn", async () => {
  await app.run(`(__iw.clear(), ['c1.png', 'c2.png', 'c3.png', 'c4.png', 'c5.png', 'c6.png'].forEach((f) => __iw.held(f)), true)`);
  await app.run(`__iw.mount(${JSON.stringify(["c1", "c2", "c3", "c4", "c5", "c6"].map((c) => `![](${c}.png)`).join("\n\n"))})`);
  await app.until(`__iw.calls.length === 4`, 15_000);
  await sleep(400);
  assert.equal(await app.run(`__iw.calls.length`), 4, "two wait");
  assert.deepEqual(await app.run(`__pillWords.imageCacheState()`), { kept: 6, reading: 4, waiting: 2 });
  await app.run(`(__iw.release('c1.png'), true)`);
  await app.until(`__iw.calls.length === 5`);
  await app.run(`(['c2.png', 'c3.png', 'c4.png', 'c5.png', 'c6.png'].forEach((f) => __iw.release(f)), true)`);
  await app.until(drawn(6), 15_000);
  assert.equal(await app.run(`__iw.most`), 4);
  assert.deepEqual(await app.run(`__pillWords.imageCacheState()`), { kept: 6, reading: 0, waiting: 0 });
});

test("a read whose turn comes once nothing shows it is never made, and is made when the picture is shown again", async () => {
  const held = ["h1.png", "h2.png", "h3.png", "h4.png"];
  await app.run(`(__iw.clear(), [...${JSON.stringify(held)}, 'q.png'].forEach((f) => (__iw.files[f] = __iw.files['a.png'])), ${JSON.stringify(held)}.forEach((f) => __iw.held(f)), true)`);
  await app.run(`__iw.mount(${JSON.stringify(held.map((f) => `![](${f})`).join("\n\n"))})`);
  await app.until(`__iw.calls.length === 4`, 15_000);
  await app.run(`__iw.mount(${JSON.stringify("![](q.png)")})`);
  await app.until(`__pillWords.imageCacheState().waiting === 1`);
  // Gone before its turn.
  await app.run(`(__iw.mounts.at(-1).close(), true)`);
  await app.run(`(${JSON.stringify(held)}.forEach((f) => __iw.release(f)), true)`);
  await app.until(`[...__iw.mounts[0].host.querySelectorAll('img.limg-i')].filter((i) => i.complete && i.naturalWidth > 0).length === 4`, 15_000);
  await app.until(`__pillWords.imageCacheState().reading === 0`);
  assert.deepEqual(await app.run(`__pillWords.imageCacheState()`), { kept: 4, reading: 0, waiting: 0 }, "out of the cache, and its turn handed on");
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'q.png').length`), 0, "never read");
  // Shown again: read, and drawn.
  await app.run(`__iw.mount(${JSON.stringify("![](q.png)")})`);
  await app.until(drawn(1), 15_000);
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'q.png').length`), 1);
});

test("a picture's blob address is let go once nothing shows it and it has left the cache, and a read nobody wants is let go at once", async () => {
  // Out of the cache while still shown: kept until it leaves the screen.
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![](chart.png)")})`);
  await app.until(drawn(1), 15_000);
  const url = await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`);
  await app.run(`(__pillWords.resetImageCache(), true)`);
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(url)})`), false, "still shown");
  await app.run(`(__iw.mounts.at(-1).close(), true)`);
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(url)})`), true, "let go when it leaves");

  // Gone while it was read, and out of the cache: the address made for it is let go at once, and nothing is drawn.
  await app.run(`(__iw.clear(), __iw.held('slow.png'), __iw.mount(${JSON.stringify("![](slow.png)")}), true)`);
  await app.until(`__iw.calls.some((c) => c.path === 'slow.png')`);
  const before = await app.run(`__iw.made.length`);
  await app.run(`(__iw.mounts.at(-1).stop(), __pillWords.resetImageCache(), __iw.release('slow.png'), true)`);
  await app.until(`__iw.made.length === ${before + 1}`);
  await app.until(`__iw.revoked.includes(__iw.made.at(-1))`);
  assert.equal(await app.run(`${host()}.querySelectorAll('img').length`), 0);

  // Its source changed while the first was read: the second is drawn and keeps its address.
  await app.run(`(__iw.clear(), __iw.held('sa.png'), __iw.mount(${JSON.stringify("![](sa.png)")}), true)`);
  await app.until(`__iw.calls.some((c) => c.path === 'sa.png')`);
  await app.run(`(__iw.mounts.at(-1).set({ text: ${JSON.stringify("![](sb.png)")} }), true)`);
  await app.until(drawn(1), 15_000);
  const shown = await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`);
  const n = await app.run(`__iw.made.length`);
  await app.run(`(__iw.release('sa.png'), true)`);
  await app.until(`__iw.made.length === ${n + 1}`);
  await sleep(200);
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(shown)})`), false, "the picture on screen keeps its address");
  assert.equal(await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`), shown);
  // Nothing shows the first: emptying the cache lets it go.
  const first = await app.run(`__iw.made.at(-1)`);
  await app.run(`(__pillWords.resetImageCache(), true)`);
  assert.equal(await app.run(`__iw.revoked.includes(${JSON.stringify(first)})`), true);
});

test("while the words around it stream, a picture is read once and stays the same picture", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("Here:\n\n![Chart](chart.png)\n\nThe")}, { live: true })`);
  await app.until(drawn(1), 15_000);
  await app.run(`(${host()}.querySelector('img.limg-i').__kept = true)`);
  let text = "Here:\n\n![Chart](chart.png)\n\nThe";
  for (const w of [" chart", " shows", " revenue", " by", " month", ".\n\n```js\nconst a = 1;\n```\n\nDone."]) {
    text += w;
    await app.run(`(__iw.mounts.at(-1).set({ text: ${JSON.stringify(text)}, live: true }), true)`);
    await sleep(60);
  }
  await app.run(`(__iw.mounts.at(-1).set({ text: ${JSON.stringify(text)}, live: false }), true)`);
  await app.until(`${host()}.textContent.includes('Done.')`);
  await sleep(600);
  assert.equal(await app.run(`${host()}.querySelector('img.limg-i')?.__kept === true`), true, "the same picture, never drawn again");
  assert.equal(await app.run(`__iw.calls.filter((c) => c.path === 'chart.png').length`), 1, "read once");
  assert.equal(await app.run(`${host()}.querySelectorAll('img').length`), 1);
});

test("a tap opens the picture in the Deliverable Overlay, where comments go on the thread's draft", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("![Revenue](chart.png)")})`);
  await app.until(drawn(1), 15_000);
  await app.run(`${host()}.querySelector('button.limg-b').click()`);
  const shown = await shownIn(app);
  const src = shown.src;
  assert.match(src, /^blob:/);
  assert.notEqual(src, await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`), "the overlay's own address");
  assert.equal(shown.notes, true, "takes notes: the thread takes messages");
  assert.equal(await app.run(`location.hash.includes('pill-img')`), false, "never an address");
  assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "never the legacy Review");
  assert.equal(shown.title, "chart.png");
  await closeOverlay(app);
  // The overlay's address is let go once it closes; the picture in the reply keeps its own.
  await app.until(`__iw.revoked.includes(${JSON.stringify(src)})`);
  assert.equal(await app.run(`__iw.revoked.includes(${host()}.querySelector('img.limg-i').getAttribute('src'))`), false);
});

test("a picture inside a link is only drawn there: no button inside the link, and a tap or a key opens what the link names", async () => {
  await app.run(`__iw.clear(), __iw.mount(${JSON.stringify("[![The chart](chart.png)](notes.md)\n\nend.")})`);
  await app.until(drawn(1), 15_000);
  const got = await app.run(`(() => { const a = ${host()}.querySelector('a'); return { img: !!a.querySelector('img.limg-i'), buttons: a.querySelectorAll('button').length, inA: ${host()}.querySelectorAll('a button').length, href: a.getAttribute('href') }; })()`);
  assert.deepEqual(got, { img: true, buttons: 0, inA: 0, href: "#pill-file:notes.md" });
  await app.run(`(() => { const a = ${host()}.querySelector('a'); __iw.linkClicks = 0; a.addEventListener('click', (e) => { e.preventDefault(); __iw.linkClicks++; }); return true; })()`);
  // A tap on the picture is the link's.
  await app.run(`${host()}.querySelector('a img.limg-i').click()`);
  assert.equal(await app.run(`__iw.linkClicks`), 1);
  // Enter on the focused link is the link's too.
  await app.run(`(${host()}.querySelector('a').focus(), document.activeElement === ${host()}.querySelector('a'))`);
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await app.until(`__iw.linkClicks === 2`);
  assert.equal(await app.run(`!!document.querySelector('.rvx')`), false, "never Review of its own");
});

test("in Files, an SVG is shown from a data: address, never a blob: one, and one over SVG_MOST is never read whole", async () => {
  const p = `__pill.the()`;
  // The hub's own reads, watched: each file read counted by its path.
  await app.run(`(() => { __iw.clear(); const p = ${p}; p.files = async (args) => { if (args.what === 'file') __iw.calls.push({ path: args.path }); return __iw.realFiles.call(p, args); }; return true; })()`);
  // An SVG larger than one may be (SVG_MOST is 4 MiB), on the machine itself: the reader reads the file, not the row.
  const { writeFileSync, rmSync } = await import("node:fs");
  const { dirname, join } = await import("node:path");
  const big = join(dirname(app.hub), "files", "Film", "Big poster.svg");
  writeFileSync(big, `<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><!--${"x".repeat(5 << 20)}--></svg>`);
  // The folder the project sends: a row of the root's Projects (U4-F, spec 7.6), named for its project, its path in
  // its label. Opening it from the root reads it again.
  const projectRow = (name) => `[...document.querySelectorAll('.main .fx-root .fx-far .u-row')].find((b) => (b.getAttribute('aria-label') ?? '').endsWith(${JSON.stringify(`/${name}`)}))`;
  const row = (name) => `[...document.querySelectorAll('.main .fx-t .fx-n')].find((b) => b.textContent.trim() === ${JSON.stringify(name)})`;
  // The reader a file opens in: the Deliverable Surface (DELIVERABLES_UNIFIED_SPEC 11.3), beside the list when the pane
  // is wide enough, else in its place (820px is no phone); what Files says in its place when it cannot show the file.
  const reader = `document.querySelector('.main section.dlv[data-context=files]')`;
  const readerWords = `(document.querySelector('.main .fx-read, .main .fx-split')?.textContent ?? '')`;
  const openFilm = async () => {
    await app.run(`__pill.go({ project: null, screen: { kind: "files" } })`);
    await app.until(`!${row("Poster.svg")} && !!${projectRow("Film")}`, 20_000);
    await app.run(`${projectRow("Film")}.click()`);
    await app.until(`!!${row("Poster.svg")}`, 20_000);
  };
  // Clicked once it is there: a row drawn again as the folder's read lands is found again, never clicked while gone.
  const click = (name) => app.until(`(() => { const b = ${row(name)}; if (!b) return false; b.click(); return true; })()`, 20_000);
  try {
    await openFilm();
    const made = await app.run(`__iw.made.length`);
    await click("Poster.svg");
    await app.until(`!!${reader}?.querySelector('img') && ${reader}.querySelector('img').naturalWidth > 0`, 20_000);
    assert.match(await app.run(`${reader}.querySelector('img').getAttribute('src')`), SVG_DATA);
    assert.equal(await app.run(`__iw.made.length`), made, "no blob: address made for an SVG");
    // The reader closes; one larger than an SVG may be: told so, never drawn, never read past its first piece.
    await app.run(`${reader}.querySelector('.dlv-bar button[aria-label="Close file"]').click()`);
    await app.until(`!${reader}`);
    await app.run(`(__iw.calls.length = 0, true)`);
    await openFilm();
    await click("Big poster.svg");
    const state = `JSON.stringify({ words: ${readerWords}.slice(0, 240), hash: location.hash, reads: __iw.calls })`;
    await app.until(`/too large to show/i.test(${readerWords})`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}\n${await app.run(state)}`);
    });
    assert.equal(await app.run(`!!document.querySelector('.main .fx-read img, .main section.dlv[data-context=files] img')`), false, "never drawn");
    assert.ok((await app.run(`__iw.calls.filter((c) => /Big poster\\.svg$/.test(c.path)).length`)) <= 1, `at most its first piece read: ${await app.run(state)}`);
    assert.equal(await app.run(`__iw.made.length`), made);
  } finally {
    rmSync(big, { force: true });
    // A file's reader still open closes before the app leaves Files.
    await app.run(`(document.querySelector('.main section.dlv[data-context=files] .dlv-bar button[aria-label="Close file"]')?.click(), true)`);
    await app.run(`(${p}.files = __iw.fake, __pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  }
});

test("a picture in words read with no thread (a page, a notice, an ask's brief) opens read-only with no Notes and no empty rail", async () => {
  await app.run(`(__iw.att = ${JSON.stringify(PNG)}, __pillWords.setAttachmentReader(null), __iw.clear(), __iw.mount(${JSON.stringify(`![Q3 chart](pill-att://${ATT})`)}, { outside: true, thread: "", hubImages: true }), true)`);
  try {
    await app.until(drawn(1), 15_000);
    await app.run(`${host()}.querySelector('button.limg-b').click()`);
    const o = await shownIn(app);
    assert.equal(o.title, "Q3 chart");
    // Nothing to write and nothing to read: no Notes button, no rail or sheet, no notes count in the foot.
    const seen = await app.run(`({ btn: !!document.querySelector('.dlo .dlv-notes-btn'), rail: !!document.querySelector('.dlo .dlv-notes'), count: !!document.querySelector('.dlo .dlo-count'), open: document.querySelector('.dlo .dlv')?.getAttribute('data-notes') ?? null, words: document.querySelector('.dlo').innerText })`);
    assert.deepEqual({ btn: seen.btn, rail: seen.rail, count: seen.count, open: seen.open }, { btn: false, rail: false, count: false, open: "closed" }, JSON.stringify(seen));
    assert.doesNotMatch(seen.words, /No notes yet|Open 0|Resolved 0/);
    await closeOverlay(app);
  } finally {
    await app.run(`(__iw.clear(), __iw.att = null, true)`);
  }
});

test("a picture in words that say where its notes go takes notes there, named and placed on the picture", async () => {
  const D = JSON.stringify(T);
  const notes = `__pill.canvas.notes(${D})`;
  assert.deepEqual(await app.run(notes), [], "an empty draft to start");
  // A notice's words, say, read with no thread of their own: their pictures' notes go on the thread's draft they name.
  await app.run(`(__iw.att = ${JSON.stringify(PNG)}, __pillWords.setAttachmentReader(null), __iw.clear(), __iw.mount(${JSON.stringify(`![Q3 chart](pill-att://${ATT})`)}, { outside: true, thread: "", hubImages: true, noteTo: ${D} }), true)`);
  try {
    await app.until(drawn(1), 15_000);
    await app.run(`${host()}.querySelector('button.limg-b').click()`);
    await shownIn(app);
    assert.equal(await app.run(`!!document.querySelector('.dlo .dlv-notes-btn')`), true, "Notes is offered");
    const field = `document.querySelector('.dlo .dlv-notes-field textarea')`;
    if (!(await app.run(`!!${field}`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn').click()`);
    await app.until(`!!${field}`);
    await app.run(`(() => { const t = ${field}; t.value = "Label the axes"; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
    await app.until(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim() === '1 note'`);
    await closeOverlay(app);
    const kept = await app.run(notes);
    assert.deepEqual(kept.map((n) => [n.anchor.on, n.anchor.name, n.title, n.text]), [["image", `pill-att://${ATT}`, "Q3 chart", "Label the axes"]]);
    // The draft's chip names the picture and where on it.
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${D} } })`);
    await app.until(`document.querySelectorAll('.acs .acw').length === 1`, 15_000);
    assert.equal(await app.run(`document.querySelector('.acs .acw').textContent`), "Q3 chart · Whole image");
    await app.run(`document.querySelector('.acs button[aria-label^="Remove the comment on"]').click()`);
    await app.until(`document.querySelectorAll('.acs .acw').length === 0`);
  } finally {
    await app.run(`(__iw.clear(), __iw.att = null, __pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  }
});

test("against the hub's own reads: the picture a turn made is drawn from where the thread runs, and opened as data:", async () => {
  await app.run(`(__iw.clear(), __pill.the().files = __iw.realFiles, __pill.the().read = __iw.realRead, true)`);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(T)} } })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(T)}, text: "Draw me a lamp" }).answer`);
  assert.equal(sent.ok, true, JSON.stringify(sent));
  await app.until(`[...document.querySelectorAll('.th .ag')].some((a) => a.querySelector('.fdv iframe'))`, 45_000);
  // The picture the turn made, by the absolute path its reply links to (in the folder the project sends).
  const lampLink = `[...document.querySelectorAll('.th .ag a[href^="#pill-file:"]')].find((a) => a.textContent === 'lamp.svg')`;
  const lamp = await app.run(`decodeURIComponent(${lampLink}.getAttribute('href').slice('#pill-file:'.length))`);
  assert.match(lamp, /^\/.*\/lamp\.svg$/);
  await app.run(`__iw.mount(${JSON.stringify(`![Lamp](${lamp})\n\n![](nowhere.png)\n\n![Kept](pill-att://${ATT})`)})`);
  await app.until(drawn(1), 20_000);
  await app.until(`${host()}.querySelectorAll('.limg-err').length === 2`, 20_000);
  assert.match(await app.run(`${host()}.querySelector('img.limg-i').getAttribute('src')`), SVG_DATA);
  assert.deepEqual(
    (await app.run(tiles())).map((t) => [t.name, t.status]),
    [["nowhere.png", "Preview unavailable"], ["Kept", "Preview unavailable"]],
    "a file not there, and a hub with no attachment.picture: unavailable, calmly",
  );
  assert.deepEqual(await app.run(evilLoads), []);
  // The reply's own link to the SVG opens it in the Deliverable Surface beside the thread (DELIVERABLES_UNIFIED_SPEC
  // 2.5), drawn from a data: address too, with no blob: address made for it.
  const made = await app.run(`(__iw.clear(), __iw.made.length)`);
  await app.run(`${lampLink}.click()`);
  const beside = `document.querySelector('.dlp section.dlv[data-placement=panel]')`;
  await app.until(`!!${beside}?.querySelector('img') && ${beside}.querySelector('img').naturalWidth > 0`, 15_000);
  assert.match(await app.run(`${beside}.querySelector('img').getAttribute('src')`), SVG_DATA);
  assert.equal(await app.run(`__iw.made.length`), made, "no blob: address made for an SVG");
  await app.run(`${beside}.querySelector('.dlv-bar button[aria-label="Close"]').click()`);
  await app.until(`!${beside}`);
});

test("two pictures with the same words in a Markdown deliverable are two: each its own notes, pins and pick; Resolve kept by the hub", async () => {
  const J = JSON.stringify;
  await app.run(`(__iw.clear(), __pill.the().files = __iw.realFiles, __pill.the().read = __iw.realRead, true)`);
  // Two captures the hub keeps, told apart by their colour; the first's words carry the hub's chip mark after them.
  const capture = (fill) => app.run(`(() => { const c = document.createElement('canvas'); c.width = 800; c.height = 500; const g = c.getContext('2d'); g.fillStyle = ${J(fill)}; g.fillRect(0, 0, 800, 500); return c.toDataURL('image/png').split(',')[1]; })()`);
  const a = uploadKept(app.hub, "shot-a.png", "image/png", Buffer.from(await capture("#2a4d6e"), "base64"));
  const b = uploadKept(app.hub, "shot-b.png", "image/png", Buffer.from(await capture("#6e2a4d"), "base64"));
  const { deliverable, project } = seedTextDeliverable(app.hub, { name: "Twins.md", mime: "text/markdown", text: `# Twins\n\n![Shot (${a})](pill-att://${a})\n\nBetween the two.\n\n![Shot](pill-att://${b})\n\nEnd.`, title: `Twins ${Date.now().toString(36)}` });
  const notesOf = () => rows(app.hub, "deliverable_note").filter((n) => n.deliverable === deliverable);
  /** Waits, here in Node, until what the hub keeps says so. */
  const poll = async (ok, ms, why) => {
    const end = Date.now() + ms;
    while (!ok()) {
      if (Date.now() > end) throw new Error(`not in time: ${why}: ${JSON.stringify(notesOf())}`);
      await sleep(250);
    }
  };
  const pics = `[...document.querySelectorAll('.dlv .dla-md-body .limg-v')]`;
  const overlayOpen = `!!document.querySelector('.dlo .dla-img') && document.querySelector('.dlo .dla-img').naturalWidth > 0`;
  const openPicture = async (n) => {
    await app.run(`${pics}[${n}].querySelector('.limg-b').scrollIntoView({ block: 'center' })`);
    await sleep(200);
    await app.run(`${pics}[${n}].querySelector('.limg-b').click()`);
    await app.until(overlayOpen, 15_000);
  };
  const overlayNotes = async () => {
    if (!(await app.run(`!!document.querySelector('.dlo .dlv-notes')`))) await app.run(`document.querySelector('.dlo .dlv-notes-btn')?.click()`);
    await app.until(`!!document.querySelector('.dlo .dlv-notes')`, 10_000);
  };
  const overlayHeads = `[...document.querySelectorAll('.dlo .dlv-notes .dlv-note-head')].map((h) => h.textContent.trim().replace(/\\s+/g, ' '))`;
  try {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(deliverable)} } })`);
    await app.until(`${pics}.filter((v) => v.querySelector('img.limg-i')?.naturalWidth > 0).length === 2`, 30_000);
    // Named in the document's order, the repeat numbered, the hub's mark never a name (R1-P1).
    await app.until(`${J(J(["Shot", "Shot 2"]))} === JSON.stringify(${pics}.map((v) => v.dataset.noteLabel))`, 5_000);

    // A box on the second picture, noted.
    await openPicture(1);
    await overlayNotes();
    const r = await app.run(`(() => { const r = document.querySelector('.dlo .dla-img').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()`);
    const [x1, y1, x2, y2] = [r[0] + r[2] * 0.2, r[1] + r[3] * 0.3, r[0] + r[2] * 0.6, r[1] + r[3] * 0.7];
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
    for (let i = 1; i <= 8; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1 + ((x2 - x1) * i) / 8, y: y1 + ((y2 - y1) * i) / 8, button: "left", buttons: 1 });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x2, y: y2, button: "left", buttons: 0, clickCount: 1 });
    await app.until(`(document.querySelector('.dlo .dlv-target')?.dataset.anchor ?? '') === 'geometry'`, 5_000);
    await app.run(`(() => { const t = document.querySelector('.dlo .dlv-notes-field textarea'); t.value = "The second shot's box"; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.run(`document.querySelector('.dlo .dlv-notes-field button[type=submit]').click()`);
    await app.until(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim() === '1 note'`, 10_000);
    // The overlay's own foot counts the draft: no second tray beside it (#49019 R1 P1-1).
    assert.equal(await app.run(`!!document.querySelector('.dlo .dlv-tray-foot')`), false, "no tray beside the overlay's count");
    await closeOverlay(app);
    // Kept on the deliverable, named by the second picture alone.
    await poll(() => notesOf().length === 1, 10_000, "the note kept on the deliverable");
    const kept = notesOf();
    assert.equal(kept.length, 1, J(kept));
    assert.equal(kept[0].selector.kind, "geometry");
    assert.equal(kept[0].selector.label, "Shot 2");

    // The deliverable's own Notes lists it by that name and where on it; picked, it marks the second picture only.
    if (!(await app.run(`!!document.querySelector('.dlv .dlv-notes')`))) await app.run(`document.querySelector('.dlv .dlv-notes-btn')?.click()`);
    const head = `[...document.querySelectorAll('.dlv .dlv-notes .dlv-note-head')].find((h) => h.textContent.includes('Shot 2, area'))`;
    await app.until(`!!${head}`, 15_000);
    await app.run(`${head}.click()`);
    await app.until(`${pics}[1].hasAttribute('data-picked')`, 5_000);
    assert.equal(await app.run(`${pics}[0].hasAttribute('data-picked')`), false, "never the first picture, though it has the same words");

    // The first picture opened: none of the second's notes.
    await openPicture(0);
    assert.notEqual(await app.run(`(document.querySelector('.dlo .dlo-count')?.textContent ?? '').trim()`), "1 note");
    await overlayNotes();
    assert.deepEqual(await app.run(overlayHeads), [], "the second picture's note is not on the first");
    await closeOverlay(app);

    // Sent with the deliverable's own Send, then resolved from the second picture's overlay: the hub keeps it resolved.
    // The deliverable's tray Send (its Steer bar's is gone, 346574b).
    await app.until(`!!document.querySelector('.dlv .dlv-tray-foot button[aria-label="Send updates to thread"]')`, 10_000);
    await app.run(`document.querySelector('.dlv .dlv-tray-foot button[aria-label="Send updates to thread"]').click()`);
    await poll(() => notesOf()[0]?.batch_state === "sent", 20_000, "the note sent with the deliverable's Send");
    await openPicture(1);
    await overlayNotes();
    await app.until(`${overlayHeads}.length === 1`, 10_000);
    assert.match((await app.run(overlayHeads))[0], /Area/);
    await app.run(`[...document.querySelectorAll('.dlo .dlv-notes .dlv-note-head')][0].click()`);
    const resolve = `[...document.querySelectorAll('.dlo .dlv-notes .dlv-link')].find((l) => l.textContent.trim() === 'Resolve')`;
    await app.until(`!!${resolve}`, 10_000);
    await app.run(`${resolve}.click()`);
    await poll(() => notesOf()[0]?.status === "resolved", 15_000, "the note resolved from the picture's overlay");
    await closeOverlay(app);
  } finally {
    await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-back'))?.click(), __pill.go({ project: null, screen: { kind: "needs" } }), true`).catch(() => {});
  }
});

test("a picture's Notes list only its own replies and never send them; the deliverable's Send carries them all, Reply & reopen kept by the hub (#49019 M1, M2)", async () => {
  const J = JSON.stringify;
  await app.run(`(__iw.clear(), __pill.the().files = __iw.realFiles, __pill.the().read = __iw.realRead, true)`);
  const capture = (fill) => app.run(`(() => { const c = document.createElement('canvas'); c.width = 800; c.height = 500; const g = c.getContext('2d'); g.fillStyle = ${J(fill)}; g.fillRect(0, 0, 800, 500); return c.toDataURL('image/png').split(',')[1]; })()`);
  const a = uploadKept(app.hub, "shot-a.png", "image/png", Buffer.from(await capture("#2a6e4d"), "base64"));
  const b = uploadKept(app.hub, "shot-b.png", "image/png", Buffer.from(await capture("#6e4d2a"), "base64"));
  const { deliverable, project } = seedTextDeliverable(app.hub, { name: "Replies.md", mime: "text/markdown", text: `# Replies\n\n![Shot A](pill-att://${a})\n\nBetween the two.\n\n![Shot B](pill-att://${b})\n\nEnd.`, title: `Replies ${Date.now().toString(36)}` });
  const notesOf = () => rows(app.hub, "deliverable_note").filter((n) => n.deliverable === deliverable);
  // A sent note on the document itself, and a sent note on Shot B, resolved.
  cmd(app.hub, "deliverable.note_add", { deliverable, selector: { kind: "whole" }, body: "The intro runs long.", send: true });
  cmd(app.hub, "deliverable.note_add", { deliverable, selector: { kind: "geometry", x: 0.2, y: 0.3, w: 0.4, h: 0.4, label: "Shot B" }, body: "Shot B's box is off.", send: true });
  const doc = notesOf().find((n) => n.body === "The intro runs long.");
  const pic = notesOf().find((n) => n.body === "Shot B's box is off.");
  assert.ok(doc && pic, J(notesOf()));
  cmd(app.hub, "deliverable.note_update", { note: pic.id, status: "resolved" });
  assert.equal(notesOf().find((n) => n.id === pic.id).status, "resolved");
  assert.equal(doc.batch_state, "sent");
  assert.equal(pic.batch_state, "sent");
  const DOC_REPLY = "Trimmed it to two lines.";
  const PIC_REPLY = "Still off by a few pixels.";

  /** Waits, here in Node, until what the hub keeps says so. */
  const poll = async (ok, ms, why) => {
    const end = Date.now() + ms;
    while (!ok()) {
      if (Date.now() > end) throw new Error(`not in time: ${why}: ${J(notesOf())}`);
      await sleep(250);
    }
  };
  const pics = `[...document.querySelectorAll('.dlv .dla-md-body .limg-v')]`;
  const openPicture = async (n) => {
    await app.run(`${pics}[${n}].querySelector('.limg-b').scrollIntoView({ block: 'center' })`);
    await sleep(200);
    await app.run(`${pics}[${n}].querySelector('.limg-b').click()`);
    await app.until(`!!document.querySelector('.dlo .dla-img') && document.querySelector('.dlo .dla-img').naturalWidth > 0`, 15_000);
  };
  const notesIn = async (root) => {
    if (!(await app.run(`!!document.querySelector('${root} .dlv-notes')`))) await app.run(`document.querySelector('${root} .dlv-notes-btn')?.click()`);
    await app.until(`!!document.querySelector('${root} .dlv-notes')`, 10_000);
  };
  const segment = (root, word) => app.run(`[...document.querySelectorAll('${root} .dlv-seg [role=radio], ${root} .dlv-seg button')].find((b) => /^${word}/.test(b.textContent.trim()))?.click()`);
  /** Writes a reply on a note's card in `root` (Reply, or Reply & reopen on a resolved one) and queues it. */
  const reply = async (root, note, action, words) => {
    const card = `document.querySelector('${root} .dlv-notes li.dlv-note[data-note="${note}"]')`;
    const act = `[...(${card}?.querySelectorAll('.dlv-note-acts .dlv-link') ?? [])].find((l) => l.textContent.trim() === ${J(action)})`;
    await app.until(`!!${act}`, 10_000);
    await app.run(`${act}.click()`);
    await app.until(`!!${card}.querySelector('.dlv-reply-compose textarea')`, 5_000);
    await app.run(`(() => { const t = ${card}.querySelector('.dlv-reply-compose textarea'); t.value = ${J(words)}; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.until(`!${card}.querySelector('.dlv-reply-compose button[type=submit]').disabled`, 5_000);
    await app.run(`${card}.querySelector('.dlv-reply-compose button[type=submit]').click()`);
    await app.until(`!!${card}.querySelector('[data-reply="waiting"]')`, 5_000);
  };
  /** What a picture's overlay says waits: its tray (and whether it offers a send) and Notes' "Ready to send". */
  const overlayTray = () => app.run(`(() => { const f = document.querySelector('.dlo .dlv-tray-foot'); return { tray: f ? (f.querySelector('.dlv-tray-summary')?.textContent ?? '').trim() : null, send: !!f?.querySelector('button.is-primary'), ready: !!document.querySelector('.dlo .dlv-ready') }; })()`);
  try {
    await app.run(`(() => { const p = __pill.the(); window.__m2Send = p.send; window.__m2Sent = []; p.send = function (name, args, opts) { if (String(name).startsWith('deliverable.')) window.__m2Sent.push({ name, args: JSON.parse(JSON.stringify(args ?? null)) }); return window.__m2Send.call(this, name, args, opts); }; return true; })()`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(deliverable)} } })`);
    await app.until(`${pics}.filter((v) => v.querySelector('img.limg-i')?.naturalWidth > 0).length === 2`, 30_000);
    await app.until(`${J(J(["Shot A", "Shot B"]))} === JSON.stringify(${pics}.map((v) => v.dataset.noteLabel))`, 5_000);

    // A reply on the document's own note, queued on the document.
    await notesIn(".dlv");
    await reply(".dlv", doc.id, "Reply", DOC_REPLY);
    await app.until(`(document.querySelector('.dlv .dlv-tray-foot .dlv-tray-summary')?.textContent ?? '').trim() === '1 reply'`, 5_000);

    // Shot A (no notes) and Shot B (its note, no reply yet): the document's reply is not theirs. No tray, no empty
    // "Ready to send" in their Notes (M2).
    for (const n of [0, 1]) {
      await openPicture(n);
      await notesIn(".dlo");
      await sleep(300);
      assert.deepEqual(await overlayTray(), { tray: null, send: false, ready: false }, `Shot ${"AB"[n]}`);
      await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-back')).click()`);
      await app.until(`!document.querySelector('.dlo')`);
    }

    // Shot B's resolved note: Reply & reopen, queued with the document (M1).
    await openPicture(1);
    await notesIn(".dlo");
    await segment(".dlo", "Resolved");
    await reply(".dlo", pic.id, "Reply & reopen", PIC_REPLY);
    // Waiting on its card; no tray beside the overlay's own foot, no Send and no Start thread: the document's Send carries it.
    assert.equal(await app.run(`!!document.querySelector('.dlo .dlv-notes li.dlv-note[data-note="${pic.id}"] [data-reply="waiting"]')`), true);
    assert.equal(await app.run(`document.querySelector('.dlo .dlv-tray-foot') === null`), true, "no second tray beside the overlay's foot");
    assert.equal(await app.run(`[...document.querySelectorAll('.dlo button')].some((x) => /^(Start thread|Send updates)/.test((x.getAttribute('aria-label') ?? x.textContent).trim()))`), false);
    assert.equal(await app.run(`window.__m2Sent.filter((c) => c.name === 'deliverable.note_send_batch').length`), 0, "nothing sent from the picture");
    await app.run(`(document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-back')).click()`);
    await app.until(`!document.querySelector('.dlo')`);

    // The document's tray: both replies, and its Send.
    const send = `document.querySelector('.dlv .dlv-tray-foot button[aria-label="Send updates to thread"]')`;
    await app.until(`(document.querySelector('.dlv .dlv-tray-foot .dlv-tray-summary')?.textContent ?? '').trim() === '2 replies' && !!${send}`, 10_000);
    await app.run(`${send}.click()`);
    await app.until(`window.__m2Sent.some((c) => c.name === 'deliverable.note_send_batch')`, 15_000);
    const batch = (await app.run(`window.__m2Sent.filter((c) => c.name === 'deliverable.note_send_batch')`)).map((c) => c.args);
    assert.equal(batch.length, 1, J(batch));
    assert.equal(batch[0].deliverable, deliverable);
    const replies = [...(batch[0].replies ?? [])].sort((x, y) => (x.note < y.note ? -1 : 1));
    assert.deepEqual(
      replies.map((r) => ({ note: r.note, body: r.body, reopen: !!r.reopen })),
      [
        { note: doc.id, body: DOC_REPLY, reopen: false },
        { note: pic.id, body: PIC_REPLY, reopen: true },
      ].sort((x, y) => (x.note < y.note ? -1 : 1)),
    );

    // Kept by the hub: Shot B's note open again with its reply, the document's with its own.
    await poll(() => {
      const [d, p] = [doc.id, pic.id].map((id) => notesOf().find((n) => n.id === id));
      return p?.status === "open" && (p.replies ?? []).some((r) => r.body === PIC_REPLY) && (d?.replies ?? []).some((r) => r.body === DOC_REPLY);
    }, 20_000, "both replies kept, Shot B's note reopened");
    await app.until(`!document.querySelector('.dlv .dlv-tray-foot')`, 10_000);
  } finally {
    await app.run(`(window.__m2Send && (__pill.the().send = window.__m2Send), delete window.__m2Send, delete window.__m2Sent, (document.querySelector('.dlo .dlo-done') ?? document.querySelector('.dlo .dlv-back'))?.click(), __pill.go({ project: null, screen: { kind: "needs" } }), true)`).catch(() => {});
  }
});

test("drawing the pictures said nothing wrong: no error from the page, none about an owner", async () => {
  const bad = app.said.filter((s) => s.level === "error" && /PRIMITIVE_IN|owner|LocalImage|limg|imageRef/i.test(s.text));
  assert.deepEqual(bad, []);
});
