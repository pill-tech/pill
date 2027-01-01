// The Deliverables Library reads files nobody asked to open, so each one here is made to do harm: styles that ask for
// something, an archive that comes to gigabytes or never ends, a picture, a model or a line of JSON that says it is vast,
// words that take a pattern for ever. Each is made harmless or refused, and soon. Pure; what a page does in a browser is
// deliverables-library-hostile.test.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { png, zip } from "./deliverables-library-seed.mjs";
import { loadMany } from "./ts.mjs";

const [B, U, I, K, C, P, T, Q, S] = await loadMany(["deliverables/library/bounds", "deliverables/library/inflate", "deliverables/library/inert", "deliverables/library/pack", "deliverables/library/code", "deliverables/library/prose", "deliverables/library/ledger", "deliverables/library/keep", "deliverables/library/specimen"]);
const J = JSON.stringify;
const bytes = (s) => new TextEncoder().encode(s);
const GIB = 1 << 30;
/** `run`'s answer, which must come within `ms`: what is refused here took minutes, or never came. */
const soon = (what, run, ms = 2_000) => {
  const from = performance.now();
  const got = run();
  const took = performance.now() - from;
  assert.ok(took < ms, `${what}: ${Math.round(took)} ms`);
  return got;
};

// ------------------------------------------------------------------------------------------------ styles

test("a page's styles keep what is written in them, and name no other address, however it is spelt", () => {
  const LEAK = "leak.example";
  for (const css of [
    `a{background:url(https://${LEAK}/a.png)}`, `a{background:url("//${LEAK}/a")}`, `a{background:URL( 'http://${LEAK}/a' )}`, `a{background:u\\72l(https://${LEAK}/a)}`, `a{background:\\000075 rl("https://${LEAK}/a")}`,
    `a{background:url(\\68ttps://${LEAK}/a)}`, `a{background:url("blob:https://${LEAK}/a")}`, `a{background:url(file:///${LEAK})}`, `a{background:url(data:text/html,${LEAK})}`, `a{background:url(javascript:${LEAK})}`,
    `a{background:url("https://${LEAK}/a)b")}`, `a{background:url(https://${LEAK}/\\)x)}`, `a{background:url(https://${LEAK}/a b "c")}`, `a{background:url(https://${LEAK}/never-closed`, `a{background:url("https://${LEAK}/never-closed`,
    `a{background:image-set("https://${LEAK}/a" 1x, url(b) 2x)}`, `a{background:-webkit-image-set(url(https://${LEAK}/a) 1x)}`, `a{background:im\\61ge("https://${LEAK}/a")}`, `a{background:cross-fade(url(https://${LEAK}/a), red)}`,
    `@font-face{font-family:x;src:url(https://${LEAK}/f.woff2) format("woff2")}`, `@font-face{src:src("https://${LEAK}/f")}`, `a{cursor:url(https://${LEAK}/c.cur),auto}`, `a{filter:url(https://${LEAK}/f.svg#x)}`,
    `a{background:url(#x)}b{background:url(/**/https://${LEAK}/a)}`, `a{content:"it's"}b{background:url(https://${LEAK}/a)}`, `a{content:"open\n;background:url(https://${LEAK}/a)}`, `/* url(#x) */a{background:url(https://${LEAK}/a)}`,
  ]) {
    const out = I.cssInert(css);
    assert.doesNotMatch(out, /leak\.example/, `${css}\n${out}`);
  }
  // Words that name an address and ask for nothing stay; what asks by them does not.
  assert.equal(I.cssInert(`a::after{content:"https://${LEAK}"}`), `a::after{content:"https://${LEAK}"}`);
  assert.equal(I.cssInert(`a{--u:"https://${LEAK}";background:image-set(var(--u) 1x);color:red}`), `a{--u:"https://${LEAK}";background:url("data:,");color:red}`);
  for (const rule of [`@import "https://${LEAK}/a.css";`, `@IMPORT url(https://${LEAK}/a.css) screen;`, `@\\69mport 'https://${LEAK}/a.css';`, `@import/**/"https://${LEAK}/a.css";`]) assert.match(I.cssInert(rule), /^@x-import\b/, rule);
  // Nothing left out ever joins what stood on its two sides.
  assert.doesNotMatch(I.cssInert(`a{background:ur/**/l(https://x)}`), /url\(/);
});

test("a page's styles are otherwise as they were written", () => {
  for (const css of [
    "a{color:#123;width:calc((100% - 2px)*3)}", '.x\\:y>b::before{content:"\\\\ ok"}', "@media (max-width:600px){a{margin:-1px auto}}", "a{background:linear-gradient(90deg,rgb(1 2 3 / .5),transparent)}",
    '@font-face{font-family:"A";src:local("A")}', "a{--x:{a:b};grid-area:1/2/3/4}", "svg{fill:url(\"#g\")}",
  ]) assert.equal(I.cssInert(css), css);
  const dot = `data:image/png;base64,${png(2, 2, () => [1, 2, 3]).toString("base64")}`;
  assert.equal(I.cssInert(`a{background:#fff url(${dot}) no-repeat}`), `a{background:#fff url("${dot}") no-repeat}`, "a picture written in the page stays");
  assert.match(I.cssInert("@font-face{src:url(data:font/woff2;base64,d09GMgABAAA=)}"), /data:font\/woff2/);
  assert.equal(I.cssInert("a{f\\69lter:bl\\75 r(2px);--\\61:\\31 23}"), "a{filter:blur(2px);--a:\\31 23}", "a name spelt in escapes is written plainly");
});

test("what a little of can take for ever to draw is written another way for a page drawn on the app's own thread, and only for one", () => {
  const spare = (css) => I.cssInert(css, undefined, true);
  const same = [
    "a{border:1px solid;width:calc(100% - 2px);grid-template-columns:repeat(3,minmax(0,1fr))}",
    ".dashed,#dotted,[data-line=dashed],[lang|=dotted],.quotes{color:red}",
    'a::before{content:"dotted";counter-increment:n}b::before{content:counter(n) "."}',
    "a{transform:rotate(3deg);width:min(9px,clamp(1px,2vw,3px));--dotted:1}",
  ];
  for (const css of same) assert.equal(spare(css), css);
  const written = [
    ["a{border:1px dotted;--l:2px DASHED}u{text-decoration:wavy underline}", "a{border:1px solid;--l:2px solid}u{text-decoration:solid underline}"],
    ["a{border-style:d\\6ftted}", "a{border-style:solid}"],
    ["q{quotes:'a' 'b'}q::before{content:open-quote open-quote}", 'q{x-quotes:"a" "b"}q::before{content:x-open-quote x-open-quote}'],
    ["p{hyphenate-character:'long'}", 'p{x-hyphenate-character:"long"}'],
    ["@counter-style w{symbols:'x'}", '@x-counter-style w{symbols:"x"}'],
    ["@function --f(--x){result:calc(var(--x) * 9)}", "@x-function --f(--x){result:calc(var(--x) * 9)}"],
    ["@FUNCTI\\4fn --f(){result:1}", "@x-function --f(){result:1}"],
    ["*:has(~ .x){top:0}", "*:x-has(~ .x){top:0}"],
    // What is never closed is closed: put before something else by whoever writes it out, it takes none of that in.
    ["a{top:0;--x:([{", "a{top:0;--x:([{}])}"],
    ["--x:(\\", "--x:(\\fffd )"],
    ['--x:("a', '--x:("a")'],
    ["a{grid-row:pow(10,6);content:attr(data-x) counters(n,'.')}", 'a{grid-row:x-pow(10,6);content:x-attr(data-x) x-counters(n,".")}'],
    ["a{grid-template-columns:repeat(auto-fill,minmax(220px,1fr))}", "a{grid-template-columns:repeat(3,minmax(220px,1fr))}"],
    ["a{grid-template-columns:repeat(auto-fit,minmax(min(100%,15rem),1fr))}", "a{grid-template-columns:repeat(3,minmax(min(100%,15rem),1fr))}"],
    ["a{grid-template-rows:repeat(auto-fill,1px)}", "a{grid-template-rows:repeat(12,1px)}"],
    ["a{grid-template-rows:repeat(auto-fill,var(--n))}", "a{grid-template-rows:repeat(3,var(--n))}"],
  ];
  for (const [css, want] of written) {
    assert.equal(spare(css), want);
    // Drawn where it can be stopped, a page is drawn as it was written.
    assert.doesNotMatch(I.cssInert(css), /x-|solid|repeat\((?:3|12)/, css);
  }
  // A great deal of it is as soon read.
  const from = performance.now();
  spare("a{border:1px dotted red}".repeat(100_000));
  assert.ok(performance.now() - from < 1_500, `${performance.now() - from} ms`);
});

test("a word taken out of a page's styles never comes back past the brackets there may be", () => {
  const spare = (css) => I.cssInert(css, undefined, true);
  for (const word of ["dotted", "dashed", "wavy", "auto-fill", "auto-fit", "quotes", "open-quote", "hyphenate-character", "-webkit-hyphenate-character"])
    for (const deep of [0, 30, 31, 32, 33, 60])
      for (const [a, z] of [["var(--n,", ")"], ["(", ")"], ["[", "]"], ["@media all{", "}"]]) {
        const out = spare(`${a.repeat(deep)}x ${word}() ${word}(1) ${word} y${z.repeat(deep)}`);
        assert.doesNotMatch(out, new RegExp(`(?<![-\\w])${word}(?![-\\w(])`), `${deep} ${a}: ${out}`);
      }
});

test("a font in an address is one by how it begins, never by what it is called", () => {
  const own = (u) => I.ownAddress(u, undefined, true);
  const font = (head, type = "font/woff") => inline(Buffer.concat([Buffer.from(head, "latin1"), Buffer.alloc(40)]), type);
  for (const head of ["wOFF", "wOF2", "OTTO", "ttcf", "true", "\x00\x01\x00\x00"]) for (const type of ["font/woff", "font/ttf", "application/font-woff", "application/x-font-ttf"]) assert.equal(own(font(head, type)), font(head, type), `${J(head)}, ${type}`);
  assert.equal(own("data:font/woff,wOFF%00%01"), "data:font/woff,wOFF%00%01");
  const vast = png(2, 2, () => [0, 0, 0]);
  for (const [what, b] of Object.entries({ "a PNG": vast, "a GIF": "GIF89a", "a JPEG": Buffer.from([0xff, 0xd8, 0xff, 0xe0]), "a WebP": "RIFF0000WEBP", "an icon": Buffer.from([0, 0, 1, 0]), "a bitmap": "BM00", "a drawing": '<svg xmlns="http://www.w3.org/2000/svg"/>', nothing: "", "a cut one": "wOF" })) assert.equal(own(inline(b, "font/woff")), null, what);
  assert.equal(I.ownAddress(font("wOFF")), null, "nor any where no font is asked for");
  assert.match(I.cssInert(`b{background:url(${inline(vast, "font/woff")})}`), /url\("data:,"\)/);
});

test("styles are read in one pass, whatever they are", () => {
  for (const s of ["(".repeat(3e6), "\\".repeat(3e6), "url(".repeat(7e5), "'\n".repeat(1e6), "/*".repeat(1e6), "a ".repeat(1.5e6), "image(".repeat(5e5), '"\\'.repeat(1e6)]) soon(s.slice(0, 6), () => I.cssInert(s), 4_000);
});

/** A PNG that says it is `w` by `h`, in a hundred bytes. */
const sized = (w, h = w) => {
  const b = Buffer.from(png(2, 2, () => [0, 0, 0]));
  b.writeUInt32BE(w, 16);
  b.writeUInt32BE(h, 20);
  return b;
};
const inline = (b, type = "image/png") => `data:${type};base64,${Buffer.from(b).toString("base64")}`;

test("a picture in an address is a small one of its own, or nothing", () => {
  const own = (u) => I.ownAddress(u);
  assert.equal(own("#mark"), "#mark");
  assert.equal(own(inline(sized(2))), inline(sized(2)));
  assert.equal(own(inline(sized(60_000))), null, "3.6 billion points in 100 bytes");
  for (const u of ["https://x/a.png", "//x/a.png", "a.png", "", "blob:https://x/1", "javascript:alert(1)", "data:text/html,<b>", "data:,x", "\tjava\nscript:alert(1)", "data:image/png"]) assert.equal(own(u), null, J(u));
  assert.equal(own("data:image/png;base64,AAAA"), null, "one that does not say its size");
  // A line's end is no part of an address: read with it, a size would be read a byte along from the one drawn.
  const gif = (w, h) => `data:image/gif,GIF89a%01%00%01%00%00%00%00,%00%00%00%00${w}${h}%00%02%00;`;
  assert.equal(own(gif("%10%00", "%10%00")), gif("%10%00", "%10%00"));
  assert.equal(own(gif("%10%00", "%10%00").replace("GIF89a", "GIF\n89a")), gif("%10%00", "%10%00"), "given back as it was measured");
  assert.equal(own(gif("%ff%ff", "%ff%ff")), null);
});

test("a page's pictures are held to one bound together, wherever they are written", () => {
  const big = inline(sized(5_000));
  const held = new I.Held();
  assert.deepEqual([1, 2, 3, 4].map(() => I.ownAddress(big, held) !== null), [true, true, false, false], "25 million points each, 64 million in all: the same one is decoded each time it is written");
  assert.equal(held.points, 50_000_000);
  assert.equal(held.short, true);
  assert.match(I.cssInert(`a{background:url(${big})}`, (u) => I.ownAddress(u, held, true)), /url\("data:,"\)/, "nor in its styles");
  assert.ok(I.ownAddress(inline(sized(100)), held), "a small one still has room");
});

test("a part of the page is one it has, by either way its name is read", () => {
  const held = new I.Held((id) => id === "a0" || id === "50%");
  for (const u of ["#a0", "#%61%30", " #a0 ", "#50%"]) assert.equal(I.ownAddress(u, held), u.trim(), u);
  for (const u of ["#b", "#", "#%", "#%2561%2530"]) assert.equal(I.ownAddress(u, held), null, u);
  assert.equal(held.short, false, "one that is not there is no picture left out");
});

test("a drawing in an address is read in plain letters alone, and never where nothing counts it", () => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg"><rect/></svg>';
  const wide = Buffer.from(svg, "utf16le");
  for (const u of [`data:image/svg+xml,${encodeURIComponent(svg)}`, inline(svg, "image/svg+xml"), inline(svg, "image/svg+xml;charset=utf-8"), inline(svg, 'image/svg+xml;charset="UTF-8"'), inline(svg, "image/svg+xml;charset=utf8"), `data:image/svg+xml,${svg}`]) assert.equal(I.drawingIn(u), svg, u.slice(0, 50));
  assert.equal(I.drawingIn(`data:image/svg+xml,${svg.replace("<rect/>", "<title>é</title>")}`), svg.replace("<rect/>", "<title>é</title>"));
  for (const u of [
    inline(wide, "image/svg+xml;charset=utf-16le"), inline(wide, "image/svg+xml;charset=utf-16"), inline(wide, "image/svg+xml"), inline(svg, "image/svg+xml;charset=utf-16le"), inline(svg, "image/svg+xml; CHARSET = 'utf-7'"), inline(svg, "image/svg+xml;charset=utf-8;charset=utf-16"),
    inline(Buffer.concat([Buffer.from([0xff, 0xfe]), wide]), "image/svg+xml"), inline(Buffer.concat([Buffer.from([0xfe, 0xff]), wide.swap16()]), "image/svg+xml"),
    `data:image/svg+xml,${encodeURIComponent('<!DOCTYPE svg [<!ENTITY a "aaaa">]><svg/>')}`, inline("<!doctype svg [<!entity % a 'b'>]><svg/>", "image/svg+xml"),
  ]) assert.equal(I.drawingIn(u), null, u.slice(0, 60));
  // Whoever has no way to count what one draws keeps none.
  assert.equal(I.ownAddress(inline(svg, "image/svg+xml")), null);
  const seen = [];
  const held = new I.Held(undefined, (text) => (seen.push(text), "data:image/svg+xml,counted"));
  assert.equal(I.ownAddress(inline(svg, "image/svg+xml"), held), "data:image/svg+xml,counted", "what is kept is what was counted, never the address as it was written");
  assert.deepEqual(seen, [svg]);
  assert.match(I.cssInert("a{background:-moz-element(#p) , element(#p)}"), /^a\{background:url\("data:,"\) , url\("data:,"\)\}$/, "nor an element drawn again as a picture");
});

// ------------------------------------------------------------------------------------------------ pictures

test("a picture's size is read from its header, in every form a browser opens, and a cut one is nothing", () => {
  const at = (n, ...parts) => {
    const b = Buffer.alloc(n);
    for (const [i, v, how] of parts) typeof v === "string" ? b.write(v, i, "latin1") : b[how](v, i);
    return new Uint8Array(b);
  };
  const size = (b) => Object.values(B.pictureSize(b) ?? {});
  const real = png(37, 21, () => [0, 0, 0]);
  assert.deepEqual(size(new Uint8Array(real)), [37, 21]);
  // Another part before the one that says its size: some browsers read on to the real one, so what stands here is none.
  const other = Buffer.concat([Buffer.from([0, 0, 0, 13]), Buffer.from("tEXt"), Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]), Buffer.alloc(4)]);
  assert.equal(B.pictureSize(new Uint8Array(Buffer.concat([real.subarray(0, 8), other, real.subarray(8)]))), null);
  assert.equal(B.pictureSize(new Uint8Array(real).with(11, 12)), null, "nor one that is not as long as it must be");
  /** A GIF whose screen is `w` by `h`, a colour table and a note before its frames: `[x, y, w, h]`. */
  const gif = (w, h, ...frames) => {
    const n = (...v) => Buffer.from(v.flatMap((x) => [x & 255, x >> 8]));
    return new Uint8Array(Buffer.concat([Buffer.from("GIF89a"), n(w, h), Buffer.from([0x80, 0, 0]), Buffer.alloc(6, 0x2c), Buffer.from([0x21, 0xfe, 3, 0x2c, 0x2c, 0x2c, 0]), ...frames.map((f) => Buffer.concat([Buffer.from([0x2c]), n(...f), Buffer.from([0, 2, 2, 0x4c, 1, 0])])), Buffer.from([0x3b])]));
  };
  assert.deepEqual(size(gif(300, 200, [0, 0, 300, 200])), [300, 200]);
  assert.deepEqual(size(gif(1, 1, [0, 0, 6000, 6000])), [6000, 6000], "its frame, whatever its screen says");
  assert.deepEqual(size(gif(1, 1, [0, 0, 1, 1], [10, 20, 900, 800])), [910, 820], "every frame, where it stands");
  assert.deepEqual(size(gif(1, 1)), [], "with no frame it says nothing");
  assert.deepEqual(size(gif(1, 1, [0, 0, 9, 9]).slice(0, 30)), [], "nor cut before its first");
  assert.deepEqual(size(new Uint8Array(png(1, 1, () => [0, 0, 0])).fill(0, 16, 24)), [], "nor is nought by nought a size");
  /** An icon that says it is 16 by 16, whatever it holds. */
  const icon = (...held) => {
    const head = Buffer.alloc(6 + 16 * held.length);
    head.writeUInt16LE(1, 2);
    head.writeUInt16LE(held.length, 4);
    held.reduce((from, b, i) => (head.writeUInt8(16, 6 + i * 16), head.writeUInt8(16, 7 + i * 16), head.writeUInt32LE(b.length, 14 + i * 16), head.writeUInt32LE(from, 18 + i * 16), from + b.length), head.length);
    return new Uint8Array(Buffer.concat([head, ...held]));
  };
  const bitmap = Buffer.alloc(40);
  [40, 32, 64].forEach((v, i) => bitmap.writeInt32LE(v, i * 4));
  assert.deepEqual(size(icon(bitmap)), [32, 64], "a bitmap and its mask");
  assert.deepEqual(size(icon(bitmap, sized(40_000))), [40_000, 40_000]);
  assert.deepEqual(size(icon()), []);
  assert.deepEqual(size(icon(sized(9)).slice(0, 24)), []);
  assert.deepEqual(size(at(64, [0, "BM"], [14, 40, "writeUInt32LE"], [18, 640, "writeInt32LE"], [22, -480, "writeInt32LE"])), [640, 480]);
  assert.deepEqual(size(at(40, [0, "RIFF"], [8, "WEBPVP8X"], [24, 1919, "writeUInt16LE"], [27, 1079, "writeUInt16LE"])), [1920, 1080]);
  assert.deepEqual(size(at(40, [0, "RIFF"], [8, "WEBPVP8L"], [20, 0x2f, "writeUInt8"], [21, 799 | (599 << 14), "writeUInt32LE"])), [800, 600]);
  assert.deepEqual(size(at(40, [0, "RIFF"], [8, "WEBPVP8 "], [26, 320, "writeUInt16LE"], [28, 240, "writeUInt16LE"])), [320, 240]);
  assert.deepEqual(size(at(64, [0, 0xffd8, "writeUInt16BE"], [2, 0xffe1, "writeUInt16BE"], [4, 20, "writeUInt16BE"], [24, 0xffc2, "writeUInt16BE"], [26, 17, "writeUInt16BE"], [29, 3024, "writeUInt16BE"], [31, 4032, "writeUInt16BE"])), [4032, 3024], "past a camera's notes");
  assert.deepEqual(size(at(96, [4, "ftypavif"], [20, "ispe"], [28, 160, "writeUInt32BE"], [32, 120, "writeUInt32BE"], [50, "ispe"], [58, 9000, "writeUInt32BE"], [62, 6000, "writeUInt32BE"])), [9000, 6000], "its whole, not its thumbnail");
  for (const cut of ["", "GIF8", "GIF89a\x01\0\x01\0", "\0\0\x01\0", "BM", "\x89PNG\r\n\x1a\n", "RIFF0000WEBP", "\xff\xd8\xff"]) assert.equal(B.pictureSize(new Uint8Array(Buffer.from(cut, "latin1"))), null);
  soon("a JPEG of nothing but marks", () => B.pictureSize(new Uint8Array(8 << 20).fill(0xff).with(1, 0xd8)));
});

// ------------------------------------------------------------------------------------------------ archives

test("a zip entry is never read past what is asked, whatever it says its size is", async () => {
  const whole = zip([["preview.jpg", Buffer.alloc(4 << 20)]]);
  const lie = Buffer.from(whole);
  const dir = lie.indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
  lie.writeUInt32LE(10, dir + 24);
  const [e] = K.zipEntries(new Uint8Array(lie));
  assert.equal(e.size, 10);
  assert.equal(await K.zipRead(new Uint8Array(lie), e, 1 << 20), null, "4 MB behind 10 bytes");
  // Kept as it is, not packed: held to the same.
  assert.equal(await K.zipRead(new Uint8Array(lie), { ...e, method: 0 }, 100), null);
  assert.equal(await K.zipRead(new Uint8Array(lie), { ...e, at: 4e9 }, 1 << 20), null, "a header past its end");
  assert.equal(await K.zipRead(new Uint8Array(lie), { ...e, packed: 4e9 }, 1 << 20), null, "more bytes than there are");
  assert.equal(B.unpacksTo(K.zipEntries(new Uint8Array(zip([["a", Buffer.alloc(9)], ["b", Buffer.alloc(5)]])))), 14);
});

test("a directory that lies is read as far as it is one", () => {
  const z = new Uint8Array(zip([["a.txt", bytes("a")], ["b.txt", bytes("b")]]));
  const end = z.length - 22;
  const claim = z.slice();
  new DataView(claim.buffer).setUint16(end + 10, 65_535, true);
  assert.equal(K.zipEntries(claim).length, 2, "more entries than there are");
  const away = z.slice();
  new DataView(away.buffer).setUint32(end + 16, 0xffffffff, true);
  assert.deepEqual(K.zipEntries(away), []);
  for (const n of [0, 3, 21, 22, 45]) soon(`${n} bytes`, () => K.zipEntries(z.slice(0, n)));
  const long = K.readPack(K.zipEntries(new Uint8Array(zip([["n".repeat(60_000), bytes("a")]]))), 1);
  assert.ok(long.entries[0].name.length <= 160, "a name of 60,000 letters");
  const deep = Array.from({ length: 20_000 }, (_, i) => ({ name: "d/".repeat(500) + i, size: 1 }));
  assert.equal(soon("20,000 files 500 folders down", () => K.readPack(deep, 1)).files, 20_000);
});

test("a zip that does not say what it unpacks to is never taken for small", () => {
  const z = new Uint8Array(zip([["a.txt", Buffer.alloc(9)], ["b.txt", Buffer.alloc(5)]]));
  assert.equal(K.zipUnpacks(z), 14);
  const end = z.length - 22;
  const first = Buffer.from(z).indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
  const wrong = (at, value, wide = true) => {
    const b = z.slice();
    const v = new DataView(b.buffer);
    wide ? v.setUint32(at, value, true) : v.setUint16(at, value, true);
    return b;
  };
  for (const [what, b] of [
    ["no zip", bytes("PK, or so it says")], ["nothing", new Uint8Array()], ["an empty one", new Uint8Array(zip([]))], ["a cut one", z.slice(0, end)],
    ["entries counted elsewhere", wrong(end + 10, 0xffff, false)], ["a directory kept elsewhere", wrong(end + 16, 0xffffffff)], ["a size kept elsewhere", wrong(first + 24, 0xffffffff)], ["bytes kept elsewhere", wrong(first + 20, 0xffffffff)], ["an entry kept elsewhere", wrong(first + 42, 0xffffffff)],
    ["more entries than it has", wrong(end + 10, 3, false)], ["a directory that stops", wrong(first + 28, 60_000, false)],
  ]) assert.equal(K.zipUnpacks(b), null, what);
  const many = new Uint8Array(zip(Array.from({ length: 20_001 }, (_, i) => [`${i}`, Buffer.alloc(0)])));
  assert.equal(K.zipUnpacks(many), null, "more than are read");
});

/** A tar's header block. */
const header = (name, size, kind = "0") => {
  const b = Buffer.alloc(512);
  b.write(name, 0, 100, "latin1");
  typeof size === "string" ? b.write(size, 124, 12, "latin1") : b.write(size.toString(8).padStart(11, "0"), 124, "latin1");
  b.write(kind, 156, "latin1");
  b.write("ustar", 257, "latin1");
  return b;
};
const padded = (b) => Buffer.concat([b, Buffer.alloc((512 - (b.length % 512)) % 512)]);

test("a tar is read by its headers: long names, folders, and never back over itself", () => {
  const long = `${"folder/".repeat(20)}file.txt`;
  const tar = Buffer.concat([header("a.txt", 5), padded(Buffer.from("hello")), header("dir", 0, "5"), header("././@LongLink", long.length + 1, "L"), padded(Buffer.from(`${long}\0`)), header("cut", 3), padded(Buffer.from("abc")), Buffer.alloc(1024)]);
  assert.deepEqual(K.tarEntries(new Uint8Array(tar)), [{ name: "a.txt", size: 5 }, { name: "dir/", size: 0 }, { name: long, size: 3 }]);
  // A size below nought took the reader back to where it was: for ever, on the page's own thread.
  for (const back of ["-1000\0", "-2000\0", "-777777777\0"]) {
    const loops = new Uint8Array(Buffer.concat([header("first", 0), header("x", back, "x"), header("last", 0)]));
    assert.deepEqual(soon(back, () => K.tarEntries(loops)).map((e) => e.name), ["first"]);
  }
  const eight = header("big.bin", 0);
  eight.fill(0, 124, 136);
  eight[124] = 0x80;
  eight.writeUInt32BE(3, 128);
  assert.deepEqual(K.tarEntries(new Uint8Array(eight)), [{ name: "big.bin", size: 3 * 2 ** 32 }], "past 8 GB, in the form it has for that");
  assert.equal(soon("a long name of 8 GB", () => K.tarEntries(new Uint8Array(Buffer.concat([header("L", 0o77777777777, "L"), Buffer.alloc(4096, 65)])))).length, 0);
});

test("a gzipped tar is read past and never held, and one that comes to gigabytes is refused", async () => {
  const files = Buffer.concat([header("app/a.bin", 3 << 20), Buffer.alloc(3 << 20), header("app/b.txt", 2), padded(Buffer.from("hi")), Buffer.alloc(1024)]);
  const gz = new Uint8Array(gzipSync(files));
  assert.deepEqual(await K.tarGzEntries(gz, 8 << 20), [{ name: "app/a.bin", size: 3 << 20 }, { name: "app/b.txt", size: 2 }]);
  await assert.rejects(K.tarGzEntries(gz, 1 << 20), (e) => e instanceof B.TooLarge);
  // No tar: known by its first block, the rest never unpacked.
  const bomb = new Uint8Array(gzipSync(Buffer.alloc(64 << 20)));
  assert.ok(bomb.length < 100_000);
  assert.equal(await K.tarGzEntries(bomb, GIB), null);
  await assert.rejects(K.tarGzEntries(gz, GIB, AbortSignal.abort()), { name: "AbortError" });
  await assert.rejects(K.tarGzEntries(gz.slice(0, 40), GIB), (e) => !Q.passing(e), "a cut file is damaged, not the line down");
});

// ------------------------------------------------------------------------------------------------ words, code, tables

test("no words take a pattern for ever", () => {
  const wide = " ".repeat(47_000);
  soon("a heading of spaces", () => P.readMarkdown(`# a${wide}b`, "a.md"));
  soon("a heading of marks", () => P.readMarkdown(`# ${"#".repeat(47_000)}b`, "a.md"));
  soon("a list line of spaces", () => P.readMarkdown(`- ${wide}a`, "a.md"));
  soon("a rule of dashes", () => P.readMarkdown(`${"- ".repeat(23_000)}x`, "a.md"));
  soon("a table's rule of spaces", () => P.readMarkdown(`a|b\n${wide}|`, "a.md"));
  soon("a table of bars", () => P.readMarkdown(`${"|".repeat(40_000)}\n|--|--|`, "a.md"));
  soon("a paragraph of spaces", () => P.readText(`- ${wide}a\nb`, "a.txt"));
  soon("a page of blank lines", () => P.readText(`${"\n \t".repeat(16_000)}x`, "a.txt"));
  soon("RTF of brackets", () => P.rtfText("{".repeat(4 << 20)));
  soon("a comment never closed", () => C.readCode(`/*\n${"\n".repeat(60_000)}`, "a.js"));
  soon("a const of spaces", () => C.readCode(`const ${" ".repeat(60_000)}x`, "a.js"));
  soon("a change of tabs", () => C.readDiff(`--- a\n+++ ${"\t".repeat(4 << 20)}\u2028\n`));
  soon("a change on one line", () => C.readDiff(`+${"a".repeat(4 << 20)}`));
});

test("JSON nested deep is never laid out to gigabytes", () => {
  const bomb = `${"[".repeat(4_000)}${"1,".repeat(400_000)}1${"]".repeat(4_000)}`;
  assert.equal(B.laysOut(bomb), false);
  assert.equal(soon("802 KB of JSON", () => C.layOutJson(bomb)), bomb);
  assert.equal(B.laysOut('{"a":[1,"]]]{{{,,,",2]}'), true);
  assert.equal(C.layOutJson('{"a":[1]}'), '{\n  "a": [\n    1\n  ]\n}');
  soon("a string never closed", () => B.laysOut(`"${"a".repeat(2_000_000)}`));
});

test("what a tile is given to draw is never as long as its file", () => {
  const long = "word ".repeat(9_000);
  const sizeOf = (s) => J(s).length;
  for (const s of [
    P.readMarkdown(`# ${long}\n\n${long}\n\n| ${long} | b |\n|---|---|\n| ${long} | ${long} |`, "a.md"),
    P.readText(long, "a.txt"),
    T.readLedger({ columns: [long, "Orders"], rows: Array.from({ length: 9 }, (_, i) => [long + i, String(i)]) }),
    C.readCode(`let a = "${long}";`, "a.js"),
    C.readDiff(`--- a/x\n+++ b/${long}\n@@ -1 +1 @@ ${long}\n+${long}`),
  ]) assert.ok(sizeOf(s) < 12_000, `${s.k}: ${sizeOf(s)}`);
  assert.equal(P.readMarkdown("# About C# #\n\nx", "a.md").title, "About C#", "the marks that close a heading go, never its own");
});

// ------------------------------------------------------------------------------------------------ whose turn, and what is kept

/** A device's own store, and a clock that is moved by hand. */
const device = () => {
  const kept = new Map();
  return { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), said: () => JSON.parse(kept.get("pill.deliverables.slow") ?? "{}") };
};

test("a drawing that held the app up is not drawn again on this device, until its file is another", async () => {
  const store = device();
  let at = 1_000;
  const tab = () => Q.slowly(() => store, () => at);
  const one = tab();
  const takes = (ms) => async () => ((at += ms), "drawn");
  assert.equal(await one.during("a|1", takes(1_900)), "drawn");
  assert.equal(one.told("a|1"), null);
  await assert.rejects(one.during("b|1", takes(2_100)), (e) => e instanceof Q.Slow && !Q.passing(e));
  await assert.rejects(one.during("c|1", async () => ((at += 9_000), Promise.reject(new Error("Damaged")))), /Damaged/, "one that failed, and took as long");
  for (const t of [one, tab()]) assert.deepEqual(["a|1", "b|1", "c|1", "b|2"].map(t.told), [null, "slow", "slow", null], "in this tab, and in the next");
  // It was put away meanwhile: no word of the drawing.
  assert.equal(await one.during("e|1", async () => (one.rest(true), (at += 9_000), one.rest(false), "drawn")), "drawn");
  assert.equal(one.told("e|1"), null);
  assert.deepEqual(store.said().begun, []);
});

test("one that held the app up is known though the app is left for it: what a person does then is heard before its end is", async () => {
  // Reloaded, or closed: nothing of this tab runs again.
  const store = device();
  let at = 1_000;
  const tab = () => Q.slowly(() => store, () => at);
  const left = tab();
  void left.during("a|1", () => new Promise(() => {}));
  at += 30_000;
  left.rest(true);
  assert.deepEqual(store.said(), { slow: ["a|1"], begun: [] });
  assert.equal(tab().told("a|1"), "slow", "in the next");
  // Put away, and it comes to its end behind that; or the app is back before it does.
  for (const [key, back] of [["b|1", false], ["c|1", true]]) {
    const one = tab();
    await assert.rejects(one.during(key, async () => ((at += 30_000), one.rest(true), back && one.rest(false), "drawn")), (e) => e instanceof Q.Slow, key);
    assert.deepEqual([one.told(key), tab().told(key)], ["slow", "slow"], key);
  }
  // Put away soon after it was begun, twice over: how long it took from there on is not told.
  const soon = tab();
  assert.equal(await soon.during("d|1", async () => ((at += 1_900), soon.rest(true), (at += 30_000), soon.rest(true), soon.rest(false), "drawn")), "drawn");
  assert.equal(soon.told("d|1"), null);
  // A page says it is there as it first opens, which is no coming back.
  const first = tab();
  await assert.rejects(first.during("e|1", async () => (first.rest(false), (at += 30_000), "drawn")), (e) => e instanceof Q.Slow);
  assert.deepEqual(store.said().begun, []);
});

test("one that never came to its end is known by having been begun; one another tab is drawing now is not known yet", async () => {
  const store = device();
  let at = 1_000;
  const tab = () => Q.slowly(() => store, () => at);
  const gone = tab();
  void gone.during("a|1", () => new Promise(() => {}));
  assert.equal(gone.told("a|1"), null, "its own is no news to it");
  const next = tab();
  at += 500;
  assert.equal(next.told("a|1"), "begun");
  at += 5_000;
  assert.equal(next.told("a|1"), "slow");
  assert.equal(tab().told("a|1"), "slow");
  // Left in the middle of one, as a tab is: it did not stop there.
  void next.during("b|1", () => new Promise(() => {}));
  next.rest(true);
  at += 60_000;
  assert.equal(tab().told("b|1"), null);
});

test("what is known to be slow is bounded, the longest unasked for forgotten first, and a store that fails is none", async () => {
  const store = device();
  let at = 0;
  const one = Q.slowly(() => store, () => at);
  for (let i = 0; i < 64; i++) await one.during(`f${i}`, async () => void (at += 3_000)).catch(() => {});
  assert.equal(one.told("f0"), "slow", "asked for, and so the last to go");
  await one.during("f64", async () => void (at += 3_000)).catch(() => {});
  assert.deepEqual(["f0", "f1", "f2", "f64"].map(one.told), ["slow", null, "slow", "slow"]);
  assert.equal(store.said().slow.length, 64);
  for (const bad of [null, { getItem: () => { throw new Error("No"); }, setItem: () => { throw new Error("Full"); } }, ...["{", "null", "7", '{"slow":7,"begun":[7,["a"],["a","b"]]}'].map((s) => ({ getItem: () => s, setItem: () => {} }))]) {
    const t = Q.slowly(() => bad, () => at);
    assert.equal(t.told("a"), null);
    assert.equal(await t.during("a", async () => 7), 7);
  }
});

test("how long a drawing will take is told by trials of it: a moment's delay is not taken for harm, nor harm for a moment", async () => {
  /** What `ms` says of a drawing 720 across, and how wide it was tried. */
  const told = async (ms) => {
    const at = [];
    let took = 0;
    const got = await Q.foretold(async (side) => (at.push(side), (took += ms(side)), ms(side)), 96, 720);
    return [got, at, took];
  };
  /** So much whatever its size, and so much for each part of it that a trial 96 across draws. */
  const costs = (fixed, area) => (side) => fixed + area * (side / 96) ** 2;
  assert.deepEqual(await told(costs(5, 2)), [true, [96], 7]);
  assert.deepEqual((await told(costs(400, 0))).slice(0, 2), [true, [96, 192]]);
  // As WebKit draws a chart whose every step has a shadow: as long at any size, give or take.
  for (const ms of [{ 96: 215, 192: 343, 384: 286 }, { 96: 227, 192: 360, 384: 330 }, { 96: 88, 192: 200, 384: 201 }, { 96: 300, 192: 440, 384: 500 }, { 96: 610, 192: 700, 384: 640 }]) assert.deepEqual((await told((side) => ms[side])).slice(0, 2), [true, [96, 192, 384]], J(ms));
  for (const [fixed, area] of [[0, 40], [0, 200], [0, 699], [100, 60], [300, 40], [200, 45], [0, 701], [0, 9_000]]) {
    const [got, , took] = await told(costs(fixed, area));
    assert.equal(got, false, `${fixed} + ${area}`);
    assert.ok(took < 3_500 || area > 700, `${fixed} + ${area}: known in ${took} ms`);
  }
  // A small one (a slide in a deck) is never tried larger than it will be drawn.
  const at = [];
  assert.equal(await Q.foretold(async (side) => (at.push(side), 300 + side), 96, 200), true);
  assert.ok(Math.max(...at) <= 200);
});

test("when an engine is stopped, each file it held is asked for once more, alone: only the one that stops it is lost", async () => {
  /** An engine that answers what it holds a moment later, and drops all of it when one of them stops it. */
  class Stopped extends Error {}
  let held = [];
  const seen = [];
  const engine = (name, bad) =>
    new Promise((ok, no) => {
      seen.push(`${name}${held.length ? "+" : ""}`);
      held.push({ ok, no });
      setTimeout(() => {
        const mine = held.find((h) => h.ok === ok);
        if (!mine) return;
        if (bad) (held.forEach((h) => h.no(new Stopped())), (held = []));
        else (held = held.filter((h) => h !== mine)), ok(name);
      }, bad ? 5 : 10);
    });
  const ask = Q.oneByOne((e) => e instanceof Stopped);
  const got = [["a"], ["bad", true], ["b"], ["c"]].map(([name, bad]) => ask(() => engine(name, bad)));
  await new Promise((r) => setTimeout(r, 7));
  const late = ask(() => engine("late"));
  assert.deepEqual((await Promise.allSettled([...got, late])).map((r) => r.value ?? r.reason.constructor.name), ["a", "Stopped", "b", "c", "late"]);
  assert.deepEqual(seen, ["a", "bad+", "b+", "c+", "a", "bad", "b", "c", "late"], "each alone, and once; one that came meanwhile waits");
  // Any other failure is its own answer.
  let asked = 0;
  await assert.rejects(ask(async () => (asked++, Promise.reject(new Error("Refused")))), /Refused/);
  assert.equal(asked, 1);
  assert.equal(await ask(() => engine("after")), "after");
});

// ------------------------------------------------------------------------------------------------ models

test("a model that says it is vast is never parsed", () => {
  const gltf = (doc) => bytes(J({ asset: { version: "2.0" }, ...doc }));
  const fits = (doc) => B.modelFits("gltf", gltf(doc));
  const mesh = { accessors: [{ count: 300, type: "VEC3", componentType: 5126 }], meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }] };
  assert.equal(fits({ ...mesh, nodes: [{ mesh: 0 }] }), true);
  assert.equal(fits({ ...mesh, accessors: [{ count: 1e9, type: "VEC3", componentType: 5126 }], nodes: [{ mesh: 0 }] }), false, "12 GB of noughts in a line of JSON");
  assert.equal(fits({ ...mesh, accessors: [{ count: 9e6, type: "VEC3", componentType: 5121 }], nodes: Array.from({ length: 50 }, () => ({ mesh: 0 })) }), false, "one mesh stood in fifty places");
  assert.equal(fits({ ...mesh, nodes: Array.from({ length: 30_000 }, () => ({})) }), false);
  // Names every object has, taken for a kind of number, made the sum no number: more than nothing, and less than any bound.
  for (const kind of ["toString", "valueOf", "constructor", "__proto__", "hasOwnProperty"]) {
    const far = { count: 1e8, type: "VEC3", componentType: 5126 };
    assert.equal(fits({ ...mesh, accessors: [far, { count: 1, type: kind, componentType: 5126 }], nodes: [{ mesh: 0 }] }), false, kind);
    assert.equal(fits({ ...mesh, accessors: [far, { count: 1, type: "VEC3", componentType: kind }], nodes: [{ mesh: 0 }] }), false, kind);
    assert.equal(fits({ ...mesh, accessors: [...mesh.accessors, { count: 1, type: kind }], nodes: [{ mesh: 0 }] }), true, `${kind}: no harm in a small one`);
  }
  const stood = (attributes, more = {}) => ({ ...mesh, ...more, nodes: [{ mesh: 0, extensions: { EXT_mesh_gpu_instancing: { attributes } } }] });
  assert.equal(fits(stood({ TRANSLATION: 1 }, { accessors: [...mesh.accessors, { count: 5e6, type: "SCALAR", componentType: 5121 }] })), false, "one mesh stood five million times");
  for (const odd of ["x", 7, null, []]) assert.equal(fits(stood(odd)), true, J(odd));
  // Each read once: seen to take two seconds on four busy cores.
  assert.equal(soon("half a million names", () => fits(stood(Object.fromEntries(Array.from({ length: 500_000 }, (_, i) => [`_${i}`, 0])))), 6_000), true);
  const vast = sized(50_000);
  assert.equal(fits({ images: [{ uri: inline(vast) }] }), false);
  assert.equal(fits({ images: [{ uri: inline(sized(6_000)) }, { uri: inline(sized(6_000)) }] }), false, "nor two that are too much together");
  assert.equal(fits({ images: [{ uri: inline(sized(6_000)) }, { uri: "texture.png" }] }), true, "one that is elsewhere is never opened");
  assert.equal(fits({ images: [{ uri: inline('<svg xmlns="http://www.w3.org/2000/svg"/>', "image/svg+xml") }] }), false, "one that does not say its size");
  for (const uri of ["blob:https://app.example/1", " BLOB:x"]) for (const part of ["images", "buffers"]) assert.equal(fits({ [part]: [{ uri }] }), false, "an address of the app's own");
  // The loader takes a number written as words, and a list written as names, for what they stand for.
  const far = { count: 1e9, type: "VEC3", componentType: 5126 };
  const beyond = { buffers: [{ uri: inline(vast, "application/octet-stream") }], bufferViews: [{ buffer: 0, byteLength: vast.length }] };
  for (const [what, doc] of [
    ["a count", { ...mesh, accessors: [{ ...far, count: "1e9" }], nodes: [{ mesh: 0 }] }], ["a list", { ...mesh, accessors: { 0: far }, nodes: [{ mesh: 0 }] }],
    ["a mesh", { ...mesh, accessors: [{ ...mesh.accessors[0], count: 2e7 }], nodes: [{ mesh: "0" }] }], ["a picture's place", { ...beyond, images: [{ bufferView: "0" }] }],
    ["where it starts", { ...beyond, bufferViews: [{ buffer: 0, byteOffset: "4", byteLength: vast.length }], images: [{ bufferView: 0 }] }],
  ]) assert.throws(() => fits(doc), /damaged/, what);
  assert.equal(fits({ images: [{ uri: "data:image/gif,GIF\n89a%01%00%01%00%00%00%00,%00%00%00%00%ff%ff%ff%ff%00%02%00;" }] }), false, "nor does a line's end hide a size");
  // In a `.gltf`, a picture among the bytes of a buffer written in it.
  const beside = Buffer.concat([Buffer.alloc(4), vast]);
  assert.equal(fits({ images: [{ bufferView: 0 }], bufferViews: [{ buffer: 0, byteOffset: 4, byteLength: vast.length }], buffers: [{ uri: inline(beside, "application/octet-stream") }] }), false);
  assert.equal(fits({ images: [{ bufferView: 9 }] }), false);
  // The same picture in a `.glb`, beside its JSON.
  const doc = Buffer.from(gltf({ images: [{ bufferView: 0 }], bufferViews: [{ byteLength: vast.length }] }));
  const pad = Buffer.concat([doc, Buffer.alloc((4 - (doc.length % 4)) % 4, 32)]);
  const head = Buffer.alloc(20);
  head.write("glTF", 0, "latin1");
  head.writeUInt32LE(2, 4);
  head.writeUInt32LE(28 + pad.length + vast.length, 8);
  head.writeUInt32LE(pad.length, 12);
  head.write("JSON", 16, "latin1");
  const bin = Buffer.alloc(8);
  bin.writeUInt32LE(vast.length, 0);
  bin.write("BIN", 4, "latin1");
  assert.equal(B.modelFits("glb", new Uint8Array(Buffer.concat([head, pad, bin, vast]))), false);
  assert.throws(() => B.modelFits("glb", bytes("glTF")));

  const stl = Buffer.alloc(84 + 50);
  stl.writeUInt32LE(1, 80);
  assert.equal(B.modelFits("stl", new Uint8Array(stl)), true);
  stl.writeUInt32LE(1e8, 80);
  assert.equal(B.modelFits("stl", new Uint8Array(stl)), false);
  const ply = (body) => B.modelFits("ply", bytes(`ply\nformat binary_little_endian 1.0\n${body}end_header\n${"0".repeat(64)}`));
  assert.equal(ply("element vertex 4\nproperty float x\n"), true);
  assert.equal(ply("element vertex 4000000000\nproperty float x\n"), false);
  assert.equal(ply("element vertex 90\n"), false, "ninety of nothing");
  assert.equal(ply("comment end_header\n  element vertex 4000000000\nproperty float x\n"), false, "a word in a note ends nothing");
  assert.equal(ply("element vertex +4000000000\nproperty float x\n"), false);
  assert.equal(ply(`${`comment ${"x".repeat(100)}\n`.repeat(650)}element vertex 4000000000\nproperty float x\n`), false, "a header past what is read of one");
  assert.equal(B.modelFits("ply", bytes("ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\n")), false, "one with no end");
});

// ------------------------------------------------------------------------------------------------ what is made is let go

const folio = (n) => ({ k: "folio", src: `blob:${n}`, pages: 1, ratio: 1 });

test("a picture made for a file that failed, or whose tile has gone, is let go: at once, or as it comes", () => {
  const dropped = [];
  const failed = Q.tray((u) => dropped.push(u));
  assert.equal(failed.hold("blob:a"), "blob:a");
  failed.spill();
  assert.deepEqual(dropped, ["blob:a"]);
  assert.throws(() => failed.hold("blob:late"), { name: "AbortError" });
  assert.deepEqual(dropped, ["blob:a", "blob:late"], "one that outlived its turn too");
  const read = Q.tray((u) => dropped.push(u));
  read.hold("blob:b");
  read.hold("blob:c");
  read.keep(folio("b"));
  read.spill();
  assert.deepEqual(dropped.slice(2), ["blob:c"], "what was read keeps its own, and no other");
});

test("what is kept is bounded by what it holds as well as by how many", () => {
  const s = Q.shelf(100, () => {}, 1_000);
  const site = (n) => ({ k: "site", title: "", src: `data:${"x".repeat(n)}`, blurb: "" });
  assert.equal(S.heldAt(site(395)), 400);
  for (const k of ["a", "b", "c", "d"]) s.keep(k, site(395));
  assert.equal(s.size(), 2);
  assert.equal(s.hold("a"), null);
  s.hold("d").letGo();
  s.keep("whole", site(5_000));
  const one = s.hold("whole");
  assert.ok(one, "one past it all is drawn");
  one.letGo();
  assert.equal(s.size(), 0, "and let go with its tile");
});

test("a file that stopped the app is not opened again in that tab, and one the app was only left with is", async () => {
  const kept = new Map();
  const store = () => ({ getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) });
  const never = () => new Promise(() => {});
  const first = Q.watch(store);
  await first.during("read", async () => 1);
  await assert.rejects(first.during("damaged", async () => Promise.reject(new Error("damaged"))));
  void first.during("stops it", never);
  // The app is gone, nothing said. Opened again in the same tab.
  const second = Q.watch(store);
  assert.deepEqual(["read", "damaged", "stops it"].map(second.shut), [false, false, true]);
  assert.deepEqual(["stops it"].map(Q.watch(store).shut), [true], "nor the time after");
  // Left while a file was being read: no fault of the file's.
  void second.during("slow", never);
  second.rest(true);
  assert.equal(Q.watch(store).shut("slow"), false);
  second.rest(false);
  assert.equal(Q.watch(store).shut("slow"), true, "back, and still at it");
  // One file in two lists is open until both are done.
  kept.clear();
  const both = Q.watch(store);
  let done;
  void both.during("twice", never);
  const other = both.during("twice", () => new Promise((r) => (done = r)));
  done();
  await other;
  assert.equal(Q.watch(store).shut("twice"), true);
  // A tab that keeps nothing, or keeps something else there.
  for (const odd of [() => null, () => { throw new Error("denied"); }, () => ({ getItem: () => "[", setItem: () => { throw new Error("full"); } }), () => ({ getItem: () => '{"open":7,"shut":[1,null]}', setItem() {} }), () => ({ getItem: () => "null", setItem() {} })]) {
    const w = Q.watch(odd);
    assert.equal(w.shut("a"), false);
    assert.equal(await w.during("a", async () => 2), 2);
  }
});

test("a slip over a damaged file is the file's, never the line's", () => {
  for (const said of ["Failed to fetch", "NetworkError when attempting to fetch resource.", "Load failed", "Failed to fetch dynamically imported module: x", "error loading dynamically imported module", "Importing a module script failed."]) assert.equal(Q.passing(new TypeError(said)), true, said);
  for (const said of ["Cannot read properties of undefined (reading 'count')", "The compressed data was not valid: incorrect header check."]) assert.equal(Q.passing(new TypeError(said)), false, said);
});

test("what is packed is handed over a few KB at a time, counted before more is given, and the page has its turn", async () => {
  const bomb = new Uint8Array(gzipSync(Buffer.alloc(256 << 20)));
  let out = 0;
  // A browser unpacks all it is handed in one go: what comes out of one piece is what the page is held for.
  const given = [];
  const DS = globalThis.DecompressionStream;
  globalThis.DecompressionStream = class {
    constructor(form) {
      const count = new TransformStream({ transform: (c, to) => (given.push(c.byteLength), to.enqueue(c)) }, { highWaterMark: 1 }, { highWaterMark: 0 });
      this.writable = count.writable;
      this.readable = count.readable.pipeThrough(new DS(form));
    }
  };
  let beats = 0;
  const beat = setInterval(() => beats++, 1);
  try {
    await U.inflate(bomb, "gzip", GIB, (p) => void (out += p.byteLength));
    assert.equal(out, 256 << 20);
    assert.ok(Math.max(...given) <= 4_096, `${Math.max(...given)} bytes at once`);
    assert.ok(beats > 3, `the page had ${beats} turns`);
    given.length = 0;
    await assert.rejects(U.inflated(bomb, "gzip", 1 << 20), (e) => e instanceof B.TooLarge);
    const handed = given.length;
    assert.ok(handed * 4_096 < bomb.length, `${handed} pieces: past its bound, the rest is never handed over`);
    await new Promise((r) => setTimeout(r, 50));
    assert.equal(given.length, handed, "nor any more of it later");
  } finally {
    clearInterval(beat);
    globalThis.DecompressionStream = DS;
  }
});

test("a .glb is its JSON, then at most one run of bytes, and nothing after: the one drawn is the one that was read", () => {
  const n = (...v) => Buffer.from(new Uint32Array(v).buffer);
  const [JSON_PART, BIN_PART] = [0x4e4f534a, 0x004e4942];
  const glb = (parts, more = Buffer.alloc(0), said) => {
    const body = Buffer.concat(parts.flatMap(([kind, b]) => [n(b.length, kind), b]));
    return new Uint8Array(Buffer.concat([Buffer.from("glTF"), n(2, said ?? 12 + body.length + more.length), body, more]));
  };
  const doc = (count, more = {}) => {
    const s = J({ asset: { version: "2.0" }, accessors: [{ count, type: "VEC3", componentType: 5126 }], meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }], nodes: [{ mesh: 0 }], ...more });
    return Buffer.from(s.padEnd(Math.ceil(s.length / 4) * 4));
  };
  const [fair, vast, bin] = [doc(3), doc(4e7), Buffer.alloc(36)];
  const fits = (b) => {
    try {
      return B.modelFits("glb", b);
    } catch {
      return false;
    }
  };
  assert.equal(fits(glb([[JSON_PART, fair]])), true);
  assert.equal(fits(glb([[JSON_PART, fair], [BIN_PART, bin]])), true);
  assert.equal(fits(glb([[JSON_PART, vast]])), false);
  const named = doc(3, { images: [{ uri: "blob:https://app.example/1" }] });
  for (const [what, b] of Object.entries({
    "a fair JSON, then a vast one": glb([[JSON_PART, fair], [JSON_PART, vast]]),
    "the same, with bytes between": glb([[JSON_PART, fair], [BIN_PART, bin], [JSON_PART, vast]]),
    "a second that names an address of the app's": glb([[JSON_PART, fair], [JSON_PART, named]]),
    "two runs of bytes": glb([[JSON_PART, fair], [BIN_PART, bin], [BIN_PART, bin]]),
    "bytes before its JSON": glb([[BIN_PART, bin], [JSON_PART, fair]]),
    "a part of no known kind": glb([[JSON_PART, fair], [7, bin]]),
    "one before its JSON": glb([[7, bin], [JSON_PART, fair]]),
    "more after it": glb([[JSON_PART, fair]], Buffer.alloc(8)),
    "more after what it says is all of it": glb([[JSON_PART, fair]], Buffer.concat([n(vast.length, JSON_PART), vast]), 20 + fair.length),
    "a cut one": glb([[JSON_PART, fair], [BIN_PART, bin]]).slice(0, -4),
    "nothing in it": glb([]),
  })) assert.equal(fits(b), false, what);
});

test("what reads all of a page's styles looks behind nothing: WebKit takes forty times as long to", () => {
  const costs = /^const COSTS = (.*);$/m.exec(readFileSync(new URL("../src/deliverables/library/still.ts", import.meta.url), "utf8"))?.[1];
  assert.ok(costs, "the words that have a price");
  assert.doesNotMatch(costs, /\(\?<[=!]/);
});
