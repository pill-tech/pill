// The signs a View types where an icon would stand (▾ ⋯ → …): public/fonts/InstrumentSans-view-signs.woff2 for its words and
// JetBrainsMono-view-signs.woff2 for its code, made by tools/fonts/instrument-view-signs.py from Pill's icons. Every sign it has is asked for in a View's frame, in words and in code, and
// nothing a stock View types is in no face of the frame's: what no face has is an empty box on a machine without it.
import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliDecompressSync } from "node:zlib";
import { load } from "./ts.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const STOCK = resolve(APP, "../../crates/hub/stock_views");
const SIGNS = "←→↔↗⋮⋯▴▸▾◂";
/** The ones the app takes from the same files. */
const ARROWS = "←→↔↗";
const chars = (s) => new Set([...s].map((c) => c.codePointAt(0)));

/** The code points a WOFF2 file draws: its `cmap`, formats 4 and 12 (WOFF2 stores that table as it is). */
const drawn = (file) => drawnIn(readFileSync(join(APP, "public", file)));
function drawnIn(b) {
  assert.equal(b.toString("latin1", 0, 4), "wOF2");
  let at = 48;
  const base128 = () => { for (let v = 0; ; ) { const x = b[at++]; v = v * 128 + (x & 127); if (x < 128) return v; } };
  let offset = 0, cmap = null;
  for (let i = 0; i < b.readUInt16BE(12); i++) {
    const flags = b[at++], known = flags & 63;
    const tag = known === 63 ? b.toString("latin1", at, (at += 4)) : known;
    const size = base128();
    // `glyf` (10) and `loca` (11) are transformed unless their version says 3; any other only where it says so.
    const packed = (tag === 10 || tag === 11 ? flags >> 6 !== 3 : flags >> 6 !== 0) ? base128() : size;
    if (tag === 0) cmap = offset; // the first known tag is `cmap`
    offset += packed;
  }
  const t = brotliDecompressSync(b.subarray(at, at + b.readUInt32BE(20))).subarray(cmap);
  const out = new Set();
  for (let i = 0; i < t.readUInt16BE(2); i++) {
    const s = t.subarray(t.readUInt32BE(8 + i * 8)), format = s.readUInt16BE(0);
    if (format === 12) for (let g = 0; g < s.readUInt32BE(12); g++) for (let c = s.readUInt32BE(16 + g * 12); c <= s.readUInt32BE(20 + g * 12); c++) out.add(c);
    if (format !== 4) continue;
    const n = s.readUInt16BE(6), end = 14, start = 16 + n, delta = start + n, range = delta + n;
    for (let k = 0; k < n; k += 2) for (let c = s.readUInt16BE(start + k); c <= s.readUInt16BE(end + k) && c !== 0xffff; c++) {
      const r = s.readUInt16BE(range + k);
      const g = r ? s.readUInt16BE(range + k + r + 2 * (c - s.readUInt16BE(start + k))) : c;
      if (g && (g + s.readUInt16BE(delta + k)) & 0xffff) out.add(c);
    }
  }
  return out;
}
const rangeOf = (r) => new Set(r.split(",").flatMap((x) => { const [a, b = a] = x.slice(2).split("-").map((h) => parseInt(h, 16)); return Array.from({ length: b - a + 1 }, (_, i) => a + i); }));

/** Each file as its tool makes and checks it (the last line it prints for one is this hash), by the family it stands in. */
const FILES = {
  "Instrument Sans": ["/fonts/InstrumentSans-view-signs.woff2", "6040e6a977db9536fed7fe137c2573fb4daabdacc31d8fc35c585c1408381125"],
  "JetBrains Mono": ["/fonts/JetBrainsMono-view-signs.woff2", "0a9a436cdff9283e2b39b41ea0099e790194e7844a71c261e594ef874ff79c2a"],
};

test("the signs' faces: ten signs each, in every View's frame, one beside its words and one beside its code", async () => {
  const { FACES } = await load("views/fonts");
  const own = FACES.filter((f) => /view-signs/.test(f.file));
  assert.deepEqual(own.map((f) => [f.family, f.file]), Object.entries(FILES).map(([family, [file]]) => [family, file]));
  for (const f of own) {
    assert.deepEqual(rangeOf(f.unicodeRange), chars(SIGNS), f.family);
    // A face of other weights would be the better match for some words, and the other face never looked at.
    assert.equal(f.weight, FACES.find((x) => x.family === f.family).weight);
    assert.deepEqual(drawn(f.file), chars(SIGNS), f.file);
    const file = readFileSync(join(APP, "public", f.file));
    assert.ok(file.length <= 3 * 1024, `${f.file}: ${file.length} bytes`);
    assert.equal(createHash("sha256").update(file).digest("hex"), FILES[f.family][1], f.file);
  }
  for (const f of FACES) if (!own.includes(f)) for (const c of drawn(f.file)) assert.ok(!SIGNS.includes(String.fromCodePoint(c)), `${f.file} draws U+${c.toString(16)} itself now: take it out of the signs`);
});

test("the app has its arrows from the same two files, and no other sign of them: it draws icons there", () => {
  const css = readFileSync(join(APP, "src/design/fonts.css"), "utf8");
  const html = readFileSync(join(APP, "index.html"), "utf8");
  const rules = [...(html + css).matchAll(/@font-face\{([^}]+)\}/g)].map((m) => Object.fromEntries(m[1].split(";").map((d) => [d.slice(0, d.indexOf(":")), d.slice(d.indexOf(":") + 1)])));
  const own = rules.filter((r) => r.src.includes("view-signs"));
  assert.deepEqual(own.map((r) => [r["font-family"], r.src]), Object.entries(FILES).map(([family, [file]]) => [`"${family}"`, `url(${file}) format("woff2")`]));
  for (const r of own) {
    assert.deepEqual(rangeOf(r["unicode-range"]), chars(ARROWS), r["font-family"]);
    assert.equal(r["font-display"], "swap", "words wait on no second file");
    // As the companion's: with other weights or widths than the face it stands in, one of the two is never looked at.
    const main = rules.find((x) => x["font-family"] === r["font-family"] && /-latin\.woff2/.test(x.src));
    assert.deepEqual([r["font-weight"], r["font-stretch"]], [main["font-weight"], main["font-stretch"]], r["font-family"]);
    // Said after it: of two faces that hold a letter, the later is asked first.
    assert.ok(rules.indexOf(r) > rules.indexOf(main), r["font-family"]);
  }
});

test("a terminal is measured as its letters come and again as its arrows do: xterm.js keeps each as it first drew it", () => {
  const view = readFileSync(join(APP, "src/terminal/TerminalView.tsx"), "utf8");
  assert.match(view, /document\.fonts\?\.check\?\.\(face, "0→"\)/);
  assert.match(view, /for \(const c of \["0", "0→"\]\) void document\.fonts\?\.load\?\.\(face, c\)\.then\(again, /);
});

test("the chevrons' face: `‹` and `›` alone, in the kit itself, and only its buttons and row ends ask for it", async () => {
  const kit = readFileSync(join(APP, "src/sidebar-pages/kit.css"), "utf8").replace(/\/\*[^]*?\*\//g, "");
  const faces = [...kit.matchAll(/@font-face \{([^}]*)\}/g)].map((m) => m[1]);
  assert.equal(faces.length, 1);
  const [, b64] = /font-family: "Pill Chevrons"; src: url\(data:font\/woff2;base64,([\w+/=]+)\)/.exec(faces[0]);
  const file = Buffer.from(b64, "base64");
  assert.ok(file.length <= 1024, `${file.length} bytes`);
  assert.equal(createHash("sha256").update(file).digest("hex"), "b46ebf886b1bddb2a1548a3db728fb89e0d3788fa194084c580de8b875ecf1f1");
  assert.deepEqual(drawnIn(file), chars("‹›"));
  assert.deepEqual(rangeOf(/unicode-range: ([^;]+);/.exec(faces[0])[1]), chars("‹›"), "with a space in its range it would be the face a line is measured by");
  // In words the two are quotation marks (French, German): the words' own faces draw them, under their own names.
  const { FACES } = await load("views/fonts");
  assert.ok(FACES.every((f) => f.family !== "Pill Chevrons"));
  assert.deepEqual(FACES.filter((f) => drawn(f.file).has(0x2039)).map((f) => f.file), ["/fonts/InstrumentSans-latin.woff2", "/fonts/JetBrainsMono-latin.woff2"]);
  const rules = [...kit.matchAll(/([^{}]+)\{([^{}]*"Pill Chevrons"[^{}]*)\}/g)].map((m) => m[1].trim()).filter((s) => s !== "@font-face");
  assert.deepEqual(rules, [".u-btn", ':where(.u-insp-link > :last-child, [class$="-chev"], [class$="-link-c"], .sv-irow-v > :last-child, .sh-tray-c)']);
});

test("every back and row chevron a stock View types stands where the kit draws it as one", () => {
  // How many there are is not said: a View may draw Pill's icon in its place.
  const left = [];
  for (const niche of readdirSync(STOCK)) for (const slug of readdirSync(join(STOCK, niche))) {
    const text = readFileSync(join(STOCK, niche, slug, "index.html"), "utf8").replace(/\\u(2039|203a)/gi, (_, h) => String.fromCodePoint(parseInt(h, 16)));
    for (const m of text.matchAll(/‹/g)) if (!/button\("$/.test(text.slice(0, m.index))) left.push(`${niche}/${slug}: ${text.slice(m.index - 60, m.index + 20)}`);
    for (const m of text.matchAll(/›/g)) {
      const before = text.slice(0, m.index), line = before.slice(before.lastIndexOf("\n") + 1);
      // A path in a sentence ("View menu › Data sources") is words.
      if (/View menu $|Data sources $/.test(before)) continue;
      const inLink = /u-insp-link|sv-irow-v|add\("(?:Discussion|Outcome)"/.test(text.slice(Math.max(0, m.index - 900), m.index));
      if (!/button\("$/.test(before) && !/"[\w-]*(?:-chev|-link-c|sh-tray-c)", "$/.test(line) && !inLink) left.push(`${niche}/${slug}: ${text.slice(m.index - 60, m.index + 20)}`);
    }
  }
  assert.deepEqual(left, []);
});

test("the icons the signs were cut from are the icons Pill draws", () => {
  const icons = readFileSync(join(APP, "src/sidebar-pages/icons.ts"), "utf8");
  for (const [name, body] of Object.entries({
    "chevron-down": '<path d="m6.5 9.5 5.5 5.5 5.5-5.5"/>',
    "chevron-up": '<path d="m6.5 14.5 5.5-5.5 5.5 5.5"/>',
    "chevron-right": '<path d="m9.5 6.5 5.5 5.5-5.5 5.5"/>',
    more: '<path d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="3"/>',
  })) {
    const now = new RegExp(`^  "?${name}"?: '(.+)',$`, "m").exec(icons)?.[1];
    assert.equal(now, body, `${name} is drawn anew: run tools/fonts/instrument-view-signs.py, then change it and the files' hashes here`);
  }
  // An icon that states no line has this one at 14px and under, as a sign's chevron has.
  const css = readFileSync(join(APP, "src/design/icon-system.css"), "utf8");
  assert.match(css, /--ic-w-s:\s*2\.25\b/);
});

test("no stock View types a character no face of its frame has", async () => {
  const { FACES } = await load("views/fonts");
  const has = new Set(FACES.filter((f) => f.family === "Instrument Sans").flatMap((f) => [...drawn(f.file)]));
  // A letter every system has (Greek), and what is only ever in a pattern, never drawn: controls, joiners, marks of direction.
  const passed = (c) => c < 0x20 || (c >= 0x7f && c <= 0x9f) || c === 0x0394 || /[\p{Cf}\p{Cs}\p{Cn}\p{Zl}\p{Zp}]/u.test(String.fromCodePoint(c));
  const missing = [];
  let read = 0;
  for (const niche of readdirSync(STOCK)) for (const slug of readdirSync(join(STOCK, niche))) for (const name of ["index.html", "sample.json"]) {
    const text = readFileSync(join(STOCK, niche, slug, name), "utf8")
      .replace(/\\+u\{([0-9a-f]+)\}|\\+u([0-9a-f]{4})|&#x([0-9a-f]+);/gi, (_, a, b, c) => String.fromCodePoint(parseInt(a ?? b ?? c, 16)))
      .replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(+n))
      // A style's own: `content: "\25BE"`, with one space after it if there is one.
      .replace(/(content\s*:\s*)("[^"\n]*"|'[^'\n]*')/g, (_, at, said) => at + said.replace(/\\([0-9a-f]{1,6})\s?/gi, (_, h) => String.fromCodePoint(parseInt(h, 16))));
    read++;
    for (const c of chars(text)) if (!has.has(c) && !passed(c)) missing.push(`${niche}/${slug}/${name}: U+${c.toString(16).toUpperCase().padStart(4, "0")} ${String.fromCodePoint(c)}`);
  }
  assert.ok(read >= 112, `${read} files`);
  assert.deepEqual(missing, []);
});
