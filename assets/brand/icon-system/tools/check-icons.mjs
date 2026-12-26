#!/usr/bin/env node
// The icon system's rules as checks: an icon that breaks one does not pass. `node tools/check-icons.mjs`
// `hallmarks/` and `ui/` must be there; `glyphs/` and `editor/` are held to the rules once they are.
//
//   every icon      one pill, and only one (`data-part="dose"`), or none in a glyph (`data-part="glyph"`: plus, check);
//                   `currentColor` alone; no gradient, filter, mask, shadow, text or image; inside its live area
//                   drawn with path, rect, circle and ellipse alone, which is all the phone glyphs can be made from
//   hallmarks/      48 grid, 3 of margin, solid, no stroke; its pill 2:1, and at least 6 thick (2px at 16)
//   ui/, editor/    24 grid, 1 of margin, one line of 2 with round ends; its pill at least 3.5 thick, or no pill in a glyph
//   glyphs/         24 grid, 1 of margin, bare signs alone: strokes with round ends, no pill, nothing filled
//   weight          no line has a width of its own, but a glyph's may be up to 2.5 (a plus, a tick), and a dot's, which
//                   has no line to match, up to 3 in any line icon
//   angle           upright, level or 45 degrees
//   the gap         clear air around the pill: 3 in a hallmark, 1.5 in a line icon. A line may join the pill (a clock's
//                   hand, a key's bow), or stand off it; what it may not do is nearly touch, which is a smudge at 16px

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { shapes } from "./raster.mjs";

const HOME = join(dirname(fileURLToPath(import.meta.url)), "..");
const EPS = 0.06;
/** Each folder's grid and margin, and whether it has to be there. */
export const FOLDERS = { hallmarks: { grid: 48, margin: 3, must: true }, ui: { grid: 24, margin: 1, must: true }, glyphs: { grid: 24, margin: 1 }, editor: { grid: 24, margin: 1 } };
/** A path that is dots alone: each a line of no length, its round ends the dot. */
const DOTS = / d="(?:\s*[Mm][^a-zA-Z"]+h0?(?:\.01)?(?=[\sMm"]))+\s*"/;
const SHAPES = ["path", "rect", "circle", "ellipse"];

const bounds = (svg) => {
  const { out } = shapes(svg);
  let b = [1e9, 1e9, -1e9, -1e9];
  for (const s of out) for (const { p } of s.subs) for (const [x, y] of p) {
    if (s.fill === "none" && s.stroke === "none") continue;
    const r = s.stroke === "none" ? 0 : s.w / 2;
    b = [Math.min(b[0], x - r), Math.min(b[1], y - r), Math.max(b[2], x + r), Math.max(b[3], y + r)];
  }
  return b;
};
const away = ([x, y], [ax, ay], [bx, by]) => {
  const dx = bx - ax, dy = by - ay, l = dx * dx + dy * dy, t = l ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / l)) : 0;
  return Math.hypot(x - ax - t * dx, y - ay - t * dy);
};
/** The least air between the pill and each other line or edge of `svg`: below nothing where one runs into the pill. */
const gaps = (svg) => {
  const cut = (s) => shapes(`${svg.match(/<svg[^>]*>/)[0]}${s}</svg>`).out, pill = cut(svg.match(/<[^>]*data-part="dose"[^>]*>/)[0])[0].subs[0].p;
  const spine = pill.flatMap((a, i) => { const b = pill[(i + 1) % pill.length], n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / 0.25)); return Array.from({ length: n }, (_, k) => [a[0] + ((b[0] - a[0]) * k) / n, a[1] + ((b[1] - a[1]) * k) / n]); });
  const mid = [0, 1].map((e) => (Math.min(...pill.map((q) => q[e])) + Math.max(...pill.map((q) => q[e]))) / 2), out = [];
  for (const s of cut(svg.replace(/<[^>]*data-part="dose"[^>]*>/, "").replace(/^[\s\S]*?<svg[^>]*>|<\/svg>\s*$/g, ""))) for (const { p, closed } of s.subs) {
    if (p.length < 2) continue;
    const r = s.stroke === "none" ? 0 : s.w / 2, ends = closed ? [...p, p[0]] : p;
    let least = 1e9;
    for (let i = 1; i < ends.length; i++) for (const q of [...spine, mid]) least = Math.min(least, away(q, ends[i - 1], ends[i]) - r);
    out.push(least);
  }
  return out;
};

/** What `svg`, a master in the folder `dir`, breaks: a line for each rule. */
export function broken(dir, svg) {
  const out = [], say = (why) => out.push(why), { grid, margin } = FOLDERS[dir], hallmark = dir === "hallmarks";
  svg = svg.replace(/<!--[\s\S]*?-->/g, "");
  if (!svg.includes(`viewBox="0 0 ${grid} ${grid}"`)) return [`not on the ${grid} grid`];
  for (const m of svg.matchAll(/(?:fill|stroke)="([^"]+)"/g)) if (!["none", "currentColor"].includes(m[1])) say(`a colour of its own: ${m[1]}`);
  for (const t of new Set([...svg.matchAll(/<([\w:-]+)/g)].map((m) => m[1]))) if (!["svg", "g", ...SHAPES].includes(t)) say(`<${t}> is not part of the language`);
  if (/\s(?:style|class|filter|mask|clip-path)=/.test(svg)) say("a style of its own");
  const shapesIn = svg.match(/<(?:path|rect|circle|ellipse)\b[^>]*>/g) ?? [];
  if (!shapesIn.length) return [...out, "draws nothing"];
  const glyph = svg.includes('data-part="glyph"'), doses = svg.match(/<[^>]*data-part="dose"[^>]*>/g) ?? [];
  if (dir === "glyphs" && !glyph) say('no data-part="glyph"');
  if (hallmark && glyph) say("a hallmark is no glyph");
  if (doses.length !== (glyph || dir === "glyphs" ? 0 : 1)) say(`${doses.length} pills, wants ${glyph || dir === "glyphs" ? 0 : 1}`);
  if (glyph && shapesIn.some((s) => /fill="currentColor"/.test(s))) say("a glyph is strokes alone: nothing filled");
  const [x0, y0, x1, y1] = bounds(svg);
  if (Math.min(x0, y0) < margin - EPS || Math.max(x1, y1) > grid - margin + EPS) say(`outside its live area: ${[x0, y0, x1, y1].map((n) => n.toFixed(2)).join(" ")}`);
  for (const [, a] of svg.matchAll(/rotate\(\s*(-?[\d.]+)/g)) if (Number(a) % 45) say(`turned ${a} degrees: upright, level or 45 alone`);
  const d = doses[0]?.match(/ width="([\d.]+)" height="([\d.]+)"/);
  if (d) {
    const [w, h] = [Number(d[1]), Number(d[2])], thick = Math.min(w, h);
    if (hallmark && Math.abs(Math.max(w, h) / thick - 2) > 0.01) say(`its pill is ${w}×${h}, not 2:1`);
    if (thick < (hallmark ? 6 : 3.5)) say(`its pill is only ${thick} thick`);
    if (Number(doses[0].match(/ rx="([\d.]+)"/)?.[1]) !== thick / 2) say("its pill's ends are not round");
  }
  const want = hallmark ? 3 : 1.5;
  if (doses.length === 1 && !doses[0].includes("data-cut")) for (const g of gaps(svg)) if (g > 0.02 && g < want - EPS) say(`only ${g.toFixed(2)} of air by its pill, wants ${want}`);
  if (hallmark && /stroke/.test(svg)) say("a hallmark is solid: no stroke");
  if (!hallmark) {
    if (!/<svg[^>]* stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/.test(svg)) say("not the one line (2, round, round)");
    const inside = svg.replace(/<svg[^>]*>/, "");
    for (const [tag, w] of inside.matchAll(/<[^>]*stroke-width="([^"]*)"[^>]*>/g)) {
      const dot = DOTS.test(tag), most = dot ? 3 : glyph ? 2.5 : 2;
      if (!(Number(w) >= 2 && Number(w) <= most)) say(`a ${dot ? "dot" : "line"} ${w} wide, wants 2${most > 2 ? ` to ${most}` : ""}`);
    }
    if (/stroke-line(?:cap|join)="(?!round")/.test(inside)) say("a line's end or corner that is not round");
  }
  return out;
}

// Run by itself, not imported: `import.meta.main` is not there before Node 24.
if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  const i = process.argv.indexOf("--home"), home = i > 0 ? resolve(process.argv[i + 1]) : HOME;
  let bad = 0, seen = 0;
  const say = (f, why) => (bad++, console.error(`${f}: ${why}`));
  for (const [dir, { must }] of Object.entries(FOLDERS)) {
    const names = existsSync(join(home, dir)) ? readdirSync(join(home, dir)).filter((n) => n.endsWith(".svg")).sort() : [];
    if (!names.length) must ? say(`${dir}/`, "no masters") : console.log(`${dir}/: none yet`);
    for (const name of names) {
      seen++;
      for (const why of broken(dir, readFileSync(join(home, dir, name), "utf8"))) say(`${dir}/${name}`, why);
    }
  }
  console.log(bad ? `${bad} broken rules in ${seen} icons` : `${seen} icons, every rule holds`);
  process.exit(bad ? 1 : 0);
}
