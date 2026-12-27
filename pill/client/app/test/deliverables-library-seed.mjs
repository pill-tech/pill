// A Library worth looking at, for its browser tests (deliverables-library-browser.test.mjs, -floors, -gate): the File Format Showcase's files (demo/deliverables-showcase.mjs) and, among
// them, what a few weeks of work leave behind: a file of every family the grid composes for, and the awkward ones (a clear
// ground, a tall screenshot, words that read right to left, a page only its script draws, a kind no one knows). Everything made here and made up: example.com, no real names or figures.

import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32, deflateRawSync, deflateSync } from "node:zlib";
import { cmd, hubRead, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";
import { showcaseFiles } from "../demo/deliverables-showcase.mjs";

/** The settings of a hub told by name to offer the Library's grid (`features.rs`), as one told nothing does. */
export const GRID_ON = { PILL_HUB_FEATURES: "deliverables_library_v2" };
/** And one told to leave it out, as a hub from before it is. */
export const GRID_OFF = { PILL_HUB_FEATURES: "-deliverables_library_v2" };

const J = JSON.stringify;
const sha = (b) => createHash("sha256").update(b).digest("hex");
const idIn = (v, prefix) => J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`))?.[1] ?? null;

// -------------------------------------------------------------------------------------------------- pictures

/** A PNG of `w` by `h` from what `at(x, y)` says of each point: `[r, g, b]` or `[r, g, b, a]`. */
export function png(w, h, at, alpha = false) {
  const n = alpha ? 4 : 3;
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body) >>> 0);
    return Buffer.concat([len, body, crc]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head[8] = 8;
  head[9] = alpha ? 6 : 2;
  const raw = Buffer.alloc((w * n + 1) * h);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const c = at(x, y);
      const i = y * (w * n + 1) + 1 + x * n;
      for (let k = 0; k < n; k++) raw[i + k] = Math.max(0, Math.min(255, Math.round(c[k] ?? 255)));
    }
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", head), chunk("IDAT", deflateSync(raw, { level: 6 })), chunk("IEND", Buffer.alloc(0))]);
}
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
/** How far inside (negative) or outside a rounded box a point is. */
const box = (x, y, cx, cy, w, h, r) => {
  const [dx, dy] = [Math.abs(x - cx) - w / 2 + r, Math.abs(y - cy) - h / 2 + r];
  return Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(Math.max(dx, dy), 0) - r;
};
const over = (d) => Math.max(0, Math.min(1, 0.5 - d));

/** A launch poster: capsules on a graded ground. The second cut cools the ground and adds a fourth. */
export function poster(second) {
  const caps = second
    ? [[330, 470, 190, 74, [196, 206, 214]], [560, 400, 230, 88, [238, 241, 243]], [800, 450, 170, 66, [142, 158, 170]], [975, 420, 90, 44, [104, 120, 134]]]
    : [[400, 440, 190, 74, [204, 202, 194]], [620, 400, 230, 88, [240, 238, 232]], [830, 460, 170, 66, [156, 154, 146]]];
  const tilt = second ? -1.15 : -0.62;
  const [top, foot] = second ? [[28, 36, 44], [58, 74, 88]] : [[46, 45, 42], [92, 90, 84]];
  return png(1200, 800, (x, y) => {
    let c = mix(top, foot, y / 800);
    for (const [cx, cy, half, r, rgb] of caps) {
      const [dx, dy] = [x - cx, y - cy];
      const u = dx * Math.cos(tilt) + dy * Math.sin(tilt);
      const v = -dx * Math.sin(tilt) + dy * Math.cos(tilt);
      const cover = over(Math.hypot(Math.max(Math.abs(u) - half, 0), v) - r);
      if (cover > 0) c = mix(c, rgb.map((q) => q * (1 - 0.34 * Math.max(0, Math.min(1, (v / r + 1) / 2)))), cover);
    }
    return c;
  });
}

/** A phone's whole screen, tall: a settings page, as a person sends one. */
function phoneScreen() {
  const rowsAt = Array.from({ length: 9 }, (_, i) => 330 + i * 128);
  return png(585, 1266, (x, y) => {
    let c = [244, 244, 241];
    if (y < 210) c = mix(c, [18, 19, 17], over(box(x, y, 172, 158, 230, 34, 12)));
    c = mix(c, [231, 231, 226], over(box(x, y, 292, 240, 505, 56, 28)));
    rowsAt.forEach((ry, i) => {
      c = mix(c, [228, 229, 223], over(box(x, y, 78, ry, 60, 60, 18)));
      c = mix(c, [60, 62, 56], over(box(x, y, 122 + (90 + ((i * 53) % 110)) / 2 + 8, ry - 12, 90 + ((i * 53) % 110), 14, 7)));
      c = mix(c, [176, 178, 170], over(box(x, y, 122 + (150 + ((i * 37) % 120)) / 2 + 8, ry + 14, 150 + ((i * 37) % 120), 11, 5.5)));
      const on = i % 3 !== 1;
      c = mix(c, on ? [18, 19, 17] : [205, 206, 200], over(box(x, y, 506, ry, 68, 42, 21)));
      c = mix(c, [255, 255, 255], over(box(x, y, on ? 519 : 493, ry, 32, 32, 16)));
    });
    return c;
  });
}

/** A mark in black ink on nothing: seen only on a light mat. */
const MARK = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 120"><g fill="#121311"><rect x="22" y="38" width="86" height="44" rx="22"/><circle cx="142" cy="60" r="22" fill="none" stroke="#121311" stroke-width="9"/><path d="M176 82V38h9l25 28V38h9v44h-9l-25-28v28z"/></g></svg>`;

// ----------------------------------------------------------------------------------------------------- sound

/** Someone talking, as a wave: phrases, breaths between them, louder toward the end. 16-bit mono at 8 kHz. */
function talking(seconds = 74) {
  const rate = 8000;
  const n = rate * seconds;
  const data = Buffer.alloc(n * 2);
  let [seed, phrase, left, level] = [7, 0, 0, 0];
  const rnd = () => ((seed = (seed * 16807) % 2147483647), seed / 2147483647);
  for (let i = 0; i < n; i++) {
    if (left-- <= 0) {
      phrase = 1 - phrase;
      left = rate * (phrase ? 1.6 + rnd() * 3.8 : 0.35 + rnd() * 0.9);
      level = phrase ? 0.3 + rnd() * 0.55 : 0.02;
    }
    const t = i / rate;
    const syllable = 0.35 + 0.65 * Math.abs(Math.sin(t * 7.3 + Math.sin(t * 1.9) * 2));
    const v = level * syllable * (0.75 + 0.25 * (t / seconds)) * (0.6 * Math.sin(t * 2 * Math.PI * 170) + 0.4 * (rnd() * 2 - 1));
    data.writeInt16LE(Math.round(Math.max(-1, Math.min(1, v)) * 32000), i * 2);
  }
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate * 2, 28);
  head.writeUInt16LE(2, 32);
  head.writeUInt16LE(16, 34);
  head.write("data", 36);
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}

// ------------------------------------------------------------------------------------------- models, archives

/** A spur gear with a hub and a bore, as a binary STL (its bed is x and y, as a slicer has it). */
function gear() {
  const teeth = 18;
  const pts = [];
  for (let i = 0; i < teeth; i++)
    for (const [f, r] of [[0, 21], [0.22, 21], [0.34, 25.5], [0.62, 25.5], [0.74, 21]]) {
      const a = ((i + f) / teeth) * Math.PI * 2;
      pts.push([Math.cos(a) * r, Math.sin(a) * r]);
    }
  const ring = (r) => pts.map(([x, y]) => [(x / Math.hypot(x, y)) * r, (y / Math.hypot(x, y)) * r]);
  const [bore, hub] = [ring(5), ring(10)];
  const tris = [];
  const quad = (a, b, c, d) => tris.push([a, b, c], [a, c, d]);
  const n = pts.length;
  for (let i = 0; i < n; i++) {
    const k = (i + 1) % n;
    const at = (p, z) => [p[0], p[1], z];
    quad(at(pts[i], 0), at(pts[k], 0), at(pts[k], 9), at(pts[i], 9));
    quad(at(hub[i], 9), at(pts[i], 9), at(pts[k], 9), at(hub[k], 9));
    quad(at(hub[i], 9), at(hub[k], 9), at(hub[k], 16), at(hub[i], 16));
    quad(at(bore[i], 16), at(hub[i], 16), at(hub[k], 16), at(bore[k], 16));
    quad(at(bore[k], 0), at(bore[i], 0), at(bore[i], 16), at(bore[k], 16));
    quad(at(pts[i], 0), at(bore[i], 0), at(bore[k], 0), at(pts[k], 0));
  }
  const out = Buffer.alloc(84 + tris.length * 50);
  out.write("Pill demo gear", 0);
  out.writeUInt32LE(tris.length, 80);
  tris.forEach((t, i) => t.flat().forEach((v, j) => out.writeFloatLE(v, 84 + i * 50 + 12 + j * 4)));
  return out;
}

/** A zip of `[name, bytes]`, deflated. */
export function zip(files) {
  const [locals, centrals] = [[], []];
  let at = 0;
  for (const [name, bytes] of files) {
    const n = Buffer.from(name, "utf8");
    const packed = deflateRawSync(bytes);
    const crc = crc32(bytes) >>> 0;
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(8, 8);
    head.writeUInt32LE(crc, 14);
    head.writeUInt32LE(packed.length, 18);
    head.writeUInt32LE(bytes.length, 22);
    head.writeUInt16LE(n.length, 26);
    const c = Buffer.alloc(46);
    c.writeUInt32LE(0x02014b50, 0);
    c.writeUInt16LE(20, 6);
    c.writeUInt16LE(8, 10);
    c.writeUInt32LE(crc, 16);
    c.writeUInt32LE(packed.length, 20);
    c.writeUInt32LE(bytes.length, 24);
    c.writeUInt16LE(n.length, 28);
    c.writeUInt32LE(at, 42);
    locals.push(head, n, packed);
    centrals.push(c, n);
    at += 30 + n.length + packed.length;
  }
  const dir = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(dir.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...locals, dir, end]);
}
/** Bytes of a size that do not pack to nothing. */
const filler = (n, seed = 3) => {
  const b = Buffer.alloc(n);
  let s = seed;
  for (let i = 0; i < n; i++) b[i] = (s = (s * 16807) % 2147483647) & (i % 3 ? 0x3f : 0xff);
  return b;
};
const brandKit = () =>
  zip([
    ...["mark.svg", "mark-light.svg", "lockup.svg", "lockup-light.svg"].map((n, i) => [`Brand kit/Logos/${n}`, filler(2100 + i * 640, i + 2)]),
    ...["Dark.png", "Light.png", "Store square.png", "Store wide.png", "Partner.png"].map((n, i) => [`Brand kit/Social cards/${n}`, filler(38_000 + i * 9_100, i + 9)]),
    ["Brand kit/Type/InstrumentSans.woff2", filler(61_000, 21)],
    ["Brand kit/Type/JetBrainsMono.woff2", filler(48_000, 22)],
    ["Brand kit/Colours.json", filler(1_900, 23)],
    ["Brand kit/How to use the mark.pdf", filler(84_000, 24)],
    ["Brand kit/Read me first.txt", filler(1_200, 25)],
  ]);

// ------------------------------------------------------------------------------------------------------ deck

/** The showcase's deck, given a look: two dark slides round four pale ones, its titles large and to the left, a few drawn bars. */
export async function styledDeck(bytes) {
  const dir = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/office/wasm");
  const office = await import(`${dir}/pill_office_wasm.js`);
  office.initSync({ module: readFileSync(`${dir}/pill_office_wasm_bg.wasm`) });
  const apply = (b, ops) => Buffer.from(office.apply_operations(b, J(ops)));
  const slides = office.inspect_document(bytes).deck.slides;
  const ops = [];
  slides.forEach((s, i) => {
    const dark = i === 0 || i === slides.length - 1;
    const [title, sub] = s.shapes;
    const at = (shape, box, text) => {
      ops.push({ op: "pptx_set_shape_transform", slide_index: i, shape: { id: shape.shape_id }, ...box });
      ops.push({ op: "pptx_set_shape_style", slide_index: i, shape: { id: shape.shape_id }, style: { alignment: "left", text } });
    };
    ops.push({ op: "pptx_set_slide_background", slide_index: i, color: dark ? "16302F" : "F3F1EA" });
    at(title, i === 0 ? { x: 840_000, y: 2_350_000, cx: 6_300_000, cy: 1_500_000 } : { x: 840_000, y: 640_000, cx: 9_600_000, cy: 1_150_000 }, { size_pt: i === 0 ? 66 : 48, bold: true, color: dark ? "F3F1EA" : "16302F" });
    at(sub, i === 0 ? { x: 840_000, y: 3_900_000, cx: 6_300_000, cy: 800_000 } : { x: 840_000, y: 2_100_000, cx: 7_400_000, cy: 3_000_000 }, { size_pt: 28, color: dark ? "9DB8B0" : "4B5F5A" });
    const pill = (x, y, cx, cy, fill) => ops.push({ op: "pptx_add_shape", slide_index: i, preset: "round_rect", x, y, cx, cy, fill, outline_color: fill });
    if (i === 0) for (const [k, fill] of ["2E5C57", "7FB5A6", "F3F1EA"].entries()) pill(7_900_000 + k * 1_180_000, [2_500_000, 1_500_000, 2_050_000][k], 960_000, [2_300_000, 3_900_000, 3_100_000][k], fill);
    else if (i === 1) for (const [k, h] of [1_300_000, 2_000_000, 1_700_000, 3_000_000].entries()) pill(8_500_000 + k * 760_000, 5_900_000 - h, 560_000, h, k === 3 ? "2E5C57" : "BFD3CA");
    else if (i === 3) for (const [k, w] of [2_900_000, 1_900_000, 900_000].entries()) pill(8_300_000, 2_300_000 + k * 900_000, w, 560_000, ["2E5C57", "7FB5A6", "BFD3CA"][k]);
  });
  return apply(bytes, ops);
}

// ----------------------------------------------------------------------------------------------------- words

const SITE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Checkout walkthrough</title><meta name="description" content="Four steps from basket to receipt, and what each one asks for.">
<style>
:root{--ink:#14201b;--soft:#5b6b63;--line:#dfe7e2;--go:#1f6f50}
*{box-sizing:border-box}body{margin:0;background:#f6faf7;color:var(--ink);font:16px/1.5 ui-sans-serif,system-ui,sans-serif}
header{display:flex;justify-content:space-between;align-items:center;padding:22px 44px;border-bottom:1px solid var(--line)}
header b{font-size:19px}nav a{margin-left:22px;color:var(--soft);text-decoration:none}
main{display:grid;grid-template-columns:1.15fr 1fr;gap:44px;padding:44px;max-width:1080px;margin:auto}
h1{margin:0 0 12px;font-size:42px;line-height:1.08;letter-spacing:-.02em;animation:rise .8s both}
@keyframes rise{from{opacity:0;transform:translateY(20px)}}
p{margin:0 0 22px;color:var(--soft);font-size:18px}.go{display:inline-block;padding:13px 26px;border-radius:99px;background:var(--go);color:#fff;font-weight:600}
ol{margin:0;padding:0;list-style:none;display:grid;gap:12px}li{display:flex;gap:14px;align-items:center;padding:15px 18px;border-radius:14px;background:#fff}
li i{display:grid;place-items:center;width:30px;height:30px;border-radius:99px;background:#e3efe8;color:var(--go);font-style:normal;font-weight:700}li span{margin-left:auto;color:var(--soft)}
</style></head><body onload="track()"><header><b>Alder Post</b><nav><a href="https://example.com/plans">Plans</a><a href="https://example.com/help">Help</a></nav></header>
<main><section><h1>Four steps from basket to receipt</h1><p>What each one asks for, and how long people take over it.</p><a class="go" href="https://example.com/start">Start the walkthrough</a></section>
<ol><li><i>1</i>Address<span>18 s</span></li><li><i>2</i>Delivery<span>9 s</span></li><li><i>3</i>Payment<span>26 s</span></li><li><i>4</i>Receipt<span>4 s</span></li></ol></main>
<script>function track(){document.title="changed by its script"}</script></body></html>`;
const SCRIPTED = `<!doctype html><title>Orders dashboard</title><meta name="description" content="Live orders by region, with the slowest carrier called out."><div id="root"></div><script>document.getElementById("root").textContent="drawn by script"</script>`;

const NOTES = `# Interview notes

Five calls, forty minutes each. The same three things came up every time, in nearly the same words.

## What people said

- Returns cost them more than shipping
- Nobody trusts the arrival date
- A named person beats a queue

## What to try first

1. Show the date as a range, and keep it
2. Put a name on every reply
`;
const RTL = `# ملاحظات المقابلات

خمس مكالمات، أربعون دقيقة لكل واحدة. تكررت الأمور الثلاثة نفسها في كل مرة.

## ما قاله الناس

- تكلفة الإرجاع أعلى من تكلفة الشحن
- لا أحد يثق بتاريخ الوصول
- اسم شخص أفضل من طابور
`;
const ROUTER = `#!/usr/bin/env python3
# Copyright 2026 Alder Post. All rights reserved.
"""Which carrier takes a parcel."""
import json
from dataclasses import dataclass

@dataclass
class Carrier:
    name: str
    days: int
    price: float

def cheapest(carriers, within=3):
    """The cheapest that still arrives in time."""
    ok = [c for c in carriers if c.days <= within]
    if not ok:
        raise LookupError("nobody gets there in time")
    return min(ok, key=lambda c: c.price)

def load(path="carriers.json"):
    with open(path) as f:
        return [Carrier(**row) for row in json.load(f)]
`;
const FLAGS = J({ release: "2026.12", rollout: { gulf: 100, levant: 50, nile: 25, maghreb: 0 }, checkout: { steps: 4, express: true, guest: false }, support: { hours: "08:00-20:00", queue: "all-regions" }, owners: ["ops@example.com", "web@example.com"] });
const DIFF = `diff --git a/src/rates.ts b/src/rates.ts
index 3f1c2aa..9be04d1 100644
--- a/src/rates.ts
+++ b/src/rates.ts
@@ -4,7 +4,9 @@ export const plans = {
   solo: 12,
-  team: 11,
+  team: 9.8,
   business: 18,
 };
 
-export const rate = (plan) => plans[plan];
+export function rate(plan: Plan, seats: number) {
+  return plans[plan] * stepFor(seats);
+}
 
@@ -21,2 +23,3 @@ export function stepFor(seats: number) {
   if (seats >= 20) return 0.9;
+  if (seats >= 10) return 0.95;
   return 1;
`;
const SIGNUPS = Array.from({ length: 41 }, (_, i) => J({ day: `Dec ${i % 28 + 1}`, source: ["Search", "Partner", "Direct", "Events"][i % 4], signups: 40 + ((i * 37) % 160), paid: 4 + ((i * 11) % 30) })).join("\n");
const LOG = Array.from({ length: 60 }, (_, i) => `12:${String(4 + (i >> 3)).padStart(2, "0")}:${String((i * 7) % 60).padStart(2, "0")} ${["info ", "info ", "warn ", "info "][i % 4]} ${["carrier quote ok in 84 ms", "label printed for order 20417", "slow answer from quotes (1.9 s)", "pickup booked for tomorrow"][i % 4]}`).join("\n");

// ------------------------------------------------------------------------------------------------------ seed

/**
 * Seeds it all into the hub at `hub`, newest first in the order the grid is meant to be seen in: its first three rows of
 * four are one file of each family. Gives back `{ project, files }`, each file's id by its name, and what was `missed`.
 * `film`: a film's path to show as the second cut, else the showcase's own. `many`: that many plain files behind them all.
 */
export async function seedLibrary(hub, { film = "", many = 0, log = () => {} } = {}) {
  const own = Object.fromEntries((await showcaseFiles()).map((f) => [f.key, f]));
  own.pptx.revisions = [{ ...own.pptx.revisions[0], bytes: await styledDeck(own.pptx.revisions[0].bytes) }];
  const [project, other] = rows(hub, "project").map((p) => p.id);
  const w = { project, files: {}, missed: [] };
  const step = (what, fn) => {
    try {
      return fn();
    } catch (e) {
      w.missed.push(`${what}: ${String(e?.message ?? e).slice(0, 300)}`);
      log(`missed ${w.missed.at(-1)}`);
      return null;
    }
  };
  const threads = {};
  const threadOf = (title, p) =>
    (threads[title] ??= (() => {
      cmd(hub, "thread.create", { project: p, title, harness: "claude-code" });
      return rows(hub, "thread").filter((t) => t.title === title).at(-1)?.id;
    })());
  /** One file: `revisions` its committed bytes in order, `proposed` one that waits, `notes` open on its head. */
  const put = (title, name, mime, revisions, { proposed = null, notes = [], p = project } = {}) =>
    step(name, () => {
      const t = threadOf(title, p);
      const cuts = revisions.map((b) => (Buffer.isBuffer(b) ? b : Buffer.from(b, "utf8")));
      if (cuts.length === 1 && !proposed && !notes.length) return void (w.files[name] = registerKept(hub, { project: p, thread: t, name, mime, bytes: cuts[0] }));
      const first = uploadKept(hub, name, mime, cuts[0]);
      const id = idIn(cmd(hub, "deliverable.register", { project: p, thread: t, name, media_type: mime, source: { kind: "artifact", attachment: first } }, t), "del");
      const headOf = () => hubRead(hub, "deliverables.get", { deliverable: id }).head?.id;
      [...cuts, ...(proposed ? [proposed] : [])].forEach((bytes, i) => {
        const att = i === 0 ? first : uploadKept(hub, name, mime, bytes);
        const head = i === 0 ? null : headOf();
        cmd(hub, "deliverable.commit_revision", { deliverable: id, ...(i >= cuts.length ? { state: "proposed" } : {}), content_ref: { kind: "attachment", attachment: att }, sha256: sha(bytes), byte_size: bytes.length, summary: `Cut ${i + 1}`, ...(head ? { expect_head: head } : {}) }, t);
      });
      for (const [body, selector] of notes) cmd(hub, "deliverable.note_add", { deliverable: id, revision: headOf(), selector: selector ?? { kind: "whole" }, body, send: true }, t);
      w.files[name] = id;
    });
  const showcase = (title, key, more = {}) => put(title, own[key].name, own[key].mime, own[key].revisions.map((r) => r.bytes), { proposed: own[key].proposed?.bytes ?? null, ...more });

  const [SITE_T, OPS, RESEARCH, ART, PACK] = ["Site copy and rates", "Carrier routing service", "Partner research, second pass", "Launch art direction", "Launch pack for the board"];
  // Oldest first: what is registered last stands first in the grid.
  if (other) {
    put(SITE_T, "Rates.csv", "text/csv", ["Plan,Seats,Monthly\nSolo,1,12\nTeam,12,118\nBusiness,40,372\n"], { p: other });
    put(SITE_T, "Homepage copy.md", "text/markdown", ["# Homepage copy\n\nOne line a person can repeat.\n\n## Under the fold\n\nThree proofs, each with a number.\n"], { p: other });
  }
  const kinds = [
    (i) => [`Week ${i} summary.md`, "text/markdown", `# Week ${i}\n\n${NOTES.slice(20)}`],
    (i) => [`Week ${i} orders.csv`, "text/csv", `Region,Orders,Revenue\n${["Gulf", "Levant", "Nile", "Sahel", "Horn"].map((r, k) => `${r},${20 + ((i * 13 + k * 7) % 60)},${1200 + ((i * 331 + k * 97) % 4000)}`).join("\n")}\n`],
    (i) => [`week_${i}.py`, "text/x-python", ROUTER.replace("within=3", `within=${i}`)],
    (i) => [`Week ${i}.png`, "image/png", png(320, 240, (x, y) => mix([30 + ((i * 7) % 90), 60, 74], [190, 204, 210 - ((i * 5) % 60)], (x + y) / 560))],
    (i) => [`Week ${i}.html`, "text/html", SITE.replace("Four steps", `Week ${i}`)],
    (i) => [`week-${i}.json`, "application/json", FLAGS],
  ];
  for (let i = 0; i < many; i++) {
    const [name, mime, bytes] = kinds[i % kinds.length](i);
    put("Weekly exports", name, mime, [bytes]);
  }

  put(OPS, "carrier.log", "text/plain", [LOG]);
  put(OPS, "Floor plan.dwg", "image/vnd.dwg", [Buffer.concat([Buffer.from("AC1032\0\0\0\0\0"), filler(48_000, 77)])]);
  put(OPS, "Handover.txt", "text/plain", ["Handover\n\nThe rota is in the wiki. Keys are with the front desk until nine.\n\n- Water the plants\n- Say hello to the new person on the second floor\n"]);
  put(OPS, "Orders dashboard.html", "text/html", [SCRIPTED]);
  showcase(ART, "mp4");
  put(RESEARCH, "Partner shortlist.csv", "text/csv", ["Partner,Region,Fit,Contact\nAlder Freight,Gulf,High,ops@example.com\nBrightline,Levant,High,hello@example.com\nCoral Post,Nile,Medium,team@example.com\nDune Parcel,Maghreb,Medium,info@example.com\n"]);
  put(ART, "Mark, ink.svg", "image/svg+xml", [MARK]);
  put(RESEARCH, "ملاحظات المقابلات.md", "text/markdown", [RTL]);
  showcase(PACK, "rtf");
  put(OPS, "Signups.jsonl", "application/x-ndjson", [SIGNUPS]);
  put(OPS, "router.py", "text/x-python", [ROUTER]);
  put(ART, "Settings on a phone.png", "image/png", [phoneScreen()]);
  showcase(ART, "mp3");
  showcase(ART, "glb");
  put(OPS, "release flags.json", "application/json", [FLAGS]);
  put(RESEARCH, "Interview notes.md", "text/markdown", [NOTES]);
  showcase(ART, "png");
  put(OPS, "Volume steps.diff", "text/x-diff", [DIFF]);
  showcase(PACK, "csv");
  showcase(PACK, "docx", { notes: [["The table stops at five regions on purpose."]] });
  showcase(OPS, "other");
  put(ART, "Brand kit.zip", "application/zip", [brandKit()]);
  put(OPS, "Drive gear.stl", "model/stl", [gear()]);
  put(RESEARCH, "Checkout walkthrough.html", "text/html", [SITE]);
  showcase(PACK, "pdf");
  if (film && existsSync(film)) put(ART, "Unboxing, second cut.mp4", "video/mp4", [readFileSync(film)]);
  put(RESEARCH, "Founder interview.wav", "audio/wav", [talking()]);
  showcase(OPS, "ts");
  showcase(PACK, "pptx");
  put(ART, "Launch poster.png", "image/png", [poster(false), poster(true)], {
    notes: [["This one carries the whole poster. Can it stand a little taller?", { kind: "geometry", x: 0.4, y: 0.3, w: 0.16, h: 0.42 }], ["Export a square cut as well for the store page."]],
  });
  showcase(PACK, "xlsx");
  showcase(PACK, "md", { notes: [["Say the date here, not the rule."]] });
  return w;
}
