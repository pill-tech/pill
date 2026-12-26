#!/usr/bin/env node
// From the hand-drawn masters (hallmarks/, ui/, glyphs/, editor/): the editions, and the app sprite's symbols.
//
//   node tools/build.mjs            writes editions/{tone,signal-on-dark,signal-on-light}/
//   node tools/build.mjs --sprite   also puts every mastered symbol into pill/client/app/src/design/sprite.svg, and takes
//                                   the retired ones out. The other symbols (vendors' marks, demo art, any icon with no
//                                   master yet) stay as they are, each where it stands; new ones go last, by name.
//                                   Then the copies kept where the sprite cannot be read: a View's `<pill-icon>`
//                                   (sidebar-pages/icons.ts, by the map's "views") and the releases site's few.
//   node tools/build.mjs --check    writes nothing; exits 1 when an edition or the sprite is not what it would write
//
// Which symbols a master draws: `inventory/symbol-map.json` alone where there is one, else the first 28 below with
// `inventory/track1-map.json` and `track2-map.json` over them. A map is
//
//   { "masters": { "ui/home": ["i-home"], "glyphs/chev": ["i-chev"] }, "retired": { "i-new": "why it goes" } }
//
// It may also give a symbol another's drawing, "aliases": { "i-reset": "i-memory" }, and name a View's icons,
// "views": { "folder": "i-folder" }. Whatever else it says ("sources", "board") is a note for people: nothing here reads it.
// Hallmarks are not in a map: `hallmarks/pill-hive.svg` is always `h-hive`.
//
// tone: the body one step back (40%), the pill full: empty states and large quiet uses, in the app too.
// signal-*: the pill in Signal, for marketing alone (never inside the app).

import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { still } from "./drawings.mjs";

const HOME = join(dirname(fileURLToPath(import.meta.url)), "..");
const SPRITE = "../../../pill/client/app/src/design/sprite.svg";
const KIT = "../../../pill/client/app/src/sidebar-pages/icons.ts";
const RELEASES = "../../../pill/crates/release-sign/src/pages.rs";
/** The folders of masters a map may name, beside `hallmarks/`. */
export const LINE_FOLDERS = ["ui", "glyphs", "editor"];
const mastersIn = (home, d) => (existsSync(join(home, d)) ? readdirSync(join(home, d)).filter((n) => n.endsWith(".svg")).sort().map((n) => [n.slice(0, -4), readFileSync(join(home, d, n), "utf8")]) : []);
/** The pill painted `attrs`; one that was cut out of its body is filled in. */
export const dosed = (svg, attrs) => svg.replace(/(<[^>]*data-part="dose"[^>]*?)(?: fill="none")?\/>/, `$1 ${attrs}/>`);
export const tone = (svg) => dosed(svg, 'fill="currentColor"').replace(/<g data-part="body"/, '<g data-part="body" opacity=".4"');
export const signal = (svg, ink) => dosed(svg, 'fill="#FF4019"').replace('fill="currentColor"', `fill="${ink}"`);

/** The symbols the first 28 drawings take the place of. */
const FIRST = {
  home: ["i-home"], threads: ["i-bubble"], files: ["i-folder"], search: ["i-search"], settings: ["i-gear"], compose: ["i-compose"], send: ["i-send"],
  routines: ["i-rout", "i-loop"], usage: ["i-chart"], overview: ["i-overview"], views: ["i-layers"], clock: ["i-clock"], page: ["i-doc"], plus: ["i-plus"], check: ["i-check"],
  person: ["i-user"], roles: ["i-users"], integrations: ["i-plug"], memory: ["i-memory"], voice: ["i-mic"], places: ["i-server"], devices: ["i-laptop"], updates: ["i-dl"],
  bell: ["i-bell"], models: ["i-models"], skills: ["i-skills"], lock: ["i-lock"], key: ["i-key"],
};
const inner = (svg) => svg.replace(/<!--[\s\S]*?-->/g, "").replace(/^[\s\S]*?<svg[^>]*>/, "").replace(/<\/svg>\s*$/, "").replace(/\n\s*/g, "");
/** A line icon's closed body takes its fill from `--ic-body` (none at rest, a tone step while its place is open); an open line has none to take. */
const line = (svg) => inner(svg).replace(/<(\w+) data-part="body"([^>]*)\/>/g, (_, tag, rest) => `<${tag}${tag === "path" && !/z"/i.test(rest) ? "" : ' style="fill:var(--ic-body,none)"'}${rest}/>`).replace(/ data-part="\w+"/g, "");
/** A hallmark is one symbol for both its looks: `--ic-back` steps the body back, `--ic-dose` fills a cut-out pill. */
const solid = (svg) => inner(svg)
  .replace('<g data-part="body">', '<g fill="currentColor" stroke="none" style="opacity:var(--ic-back,1)">')
  .replace(/(<[^>]*data-part="dose"[^>]*?) data-cut="true"([^>]*?) fill="none"\/>/, '$1$2 stroke="none" style="fill:var(--ic-dose,none)"/>')
  .replace(/data-part="dose"(?![^>]*style)/, 'fill="currentColor" stroke="none"')
  .replace(/ data-part="\w+"/g, "");

/**
 * Which master draws which symbol: `takes` (symbol → `folder/name`), `retired` (symbol → why), and `wrong`, what the
 * maps get wrong. A track's map wins over the first 28; two tracks may not both draw one symbol.
 */
export function symbolMap(home = HOME) {
  const wrong = [], takes = new Map(), retired = new Map(), from = new Map(), aliases = [], views = new Map();
  const read = (n) => {
    const p = join(home, "inventory", n);
    if (!existsSync(p)) return null;
    const m = JSON.parse(readFileSync(p, "utf8"));
    if (!m.masters) wrong.push(`${n}: no "masters"`);
    return [n, m];
  };
  const whole = read("symbol-map.json");
  const first = Object.fromEntries(Object.entries(FIRST).map(([n, ids]) => [`ui/${n}`, ids]));
  for (const [name, m] of whole ? [whole] : [["the first 28", { masters: first }], read("track1-map.json"), read("track2-map.json")].filter(Boolean)) {
    for (const [master, ids] of Object.entries(m.masters ?? {})) {
      const known = LINE_FOLDERS.includes(master.split("/")[0]) && master.split("/").length === 2;
      if (!known) wrong.push(`${name}: ${master} is not in ${LINE_FOLDERS.map((d) => `${d}/`).join(", ")}`);
      if (!Array.isArray(ids) || !ids.length) wrong.push(`${name}: ${master} draws no symbol`);
      else for (const id of ids) {
        if (!/^i-[a-z0-9-]+$/.test(id)) wrong.push(`${name}: ${master} draws "${id}", which is not an i- symbol`);
        if (takes.has(id) && from.get(id) !== "the first 28") wrong.push(`${id} is drawn by ${takes.get(id)} (${from.get(id)}) and by ${master} (${name})`);
        takes.set(id, master), from.set(id, name);
      }
    }
    for (const [id, as] of Object.entries(m.aliases ?? {})) aliases.push([name, id, as]);
    for (const [view, id] of Object.entries(m.views ?? {})) views.set(view, id);
    for (const [id, why] of Object.entries(m.retired ?? {})) {
      if (!why) wrong.push(`${name}: ${id} is retired with no why`);
      retired.set(id, why);
    }
  }
  // Once every map is read: what an alias points at may be drawn by another's.
  for (const [name, id, as] of aliases) {
    if (!takes.has(as)) wrong.push(`${name}: ${id} is an alias of ${as}, which no master draws`);
    else if (takes.has(id) && takes.get(id) !== takes.get(as)) wrong.push(`${name}: ${id} is an alias of ${as}, and drawn by ${takes.get(id)}`);
    else takes.set(id, takes.get(as)), from.set(id, name);
  }
  for (const id of retired.keys()) {
    if (from.get(id) === "the first 28") takes.delete(id);
    if (takes.has(id)) wrong.push(`${id} is retired, and drawn by ${takes.get(id)}`);
  }
  for (const [id, master] of takes) if (!existsSync(join(home, `${master}.svg`))) wrong.push(`${id}: there is no ${master}.svg`);
  return { takes, retired, wrong, views };
}

/** Every symbol the masters draw, by id: its `box`, its `body`, the `master` it comes from. */
export function builtSymbols(home = HOME) {
  const { takes, retired, wrong, views } = symbolMap(home), symbols = new Map();
  for (const [id, master] of [...takes].sort(([a], [b]) => (a < b ? -1 : 1))) {
    const p = join(home, `${master}.svg`);
    if (existsSync(p)) symbols.set(id, { box: "0 0 24 24", body: line(readFileSync(p, "utf8")), master });
  }
  for (const [n, svg] of mastersIn(home, "hallmarks")) symbols.set(n.replace("pill-", "h-"), { box: "0 0 48 48", body: solid(svg), master: `hallmarks/${n}` });
  const drawn = new Set(takes.values());
  const idle = LINE_FOLDERS.flatMap((d) => mastersIn(home, d).map(([n]) => `${d}/${n}`)).filter((m) => !drawn.has(m));
  for (const [view, id] of views) if (!symbols.has(id)) wrong.push(`the View icon ${view} is ${id}, which no master draws`);
  return { symbols, retired, wrong, idle, views };
}

/** The sprite with every mastered symbol in it and every retired one gone. Run on its own result it changes nothing. */
export function buildSprite(sprite, { symbols, retired }) {
  let s = sprite;
  const re = (id) => new RegExp(`<symbol id="${id}"[\\s\\S]*?</symbol>`, "g");
  for (const id of retired.keys()) s = s.replace(re(id), "");
  for (const [id, { box, body }] of symbols) {
    const sym = `<symbol id="${id}" viewBox="${box}">${body}</symbol>`, has = s.match(re(id))?.length ?? 0;
    if (has > 1) throw new Error(`${id} is in the sprite ${has} times`);
    s = has ? s.replace(re(id), () => sym) : s.replace("</defs>", () => `${sym}</defs>`);
  }
  return s;
}

/** `sidebar-pages/icons.ts` with its three tables written from the map's `views`: each name's symbol, body at rest and grid. */
export function buildKit(text, { symbols, views }) {
  const table = (t, name, rows) => t.replace(new RegExp(`(export const ${name}: [^=]+ = \\{\\n)[\\s\\S]*?(\\};\\n)`), (_, open, shut) => open + rows.map(([k, v]) => `  ${/^[a-z]+$/.test(k) ? k : JSON.stringify(k)}: ${v},\n`).join("") + shut);
  const at = [...views].map(([view, id]) => [view, id, symbols.get(id)]);
  let t = table(text, "ICON_SYMBOLS", at.map(([view, id]) => [view, JSON.stringify(id)]));
  t = table(t, "ICONS", at.map(([view, , s]) => [view, `'${still(s.body)}'`]));
  return table(t, "ICON_BOXES", at.filter(([, , s]) => s.box !== "0 0 24 24").map(([view, , s]) => [view, JSON.stringify(s.box)]));
}
/** The releases site's own few symbols, each at rest. It takes no new one. */
export const buildReleases = (text, { symbols }) => text.replace(/<symbol id="([^"]+)"[^>]*>[\s\S]*?<\/symbol>/g, (was, id) => (symbols.has(id) ? `<symbol id="${id}" viewBox="${symbols.get(id).box}">${still(symbols.get(id).body)}</symbol>` : was));

/** The editions' files: path under `home`, and text. */
export const editions = (home = HOME) => mastersIn(home, "hallmarks").flatMap(([n, svg]) => [["tone", tone], ["signal-on-dark", (s) => signal(s, "#F4F4F1")], ["signal-on-light", (s) => signal(s, "#121311")]].map(([ed, make]) => [`editions/${ed}/${n}.svg`, make(svg)]));

// Run by itself, not imported: `import.meta.main` is not there before Node 24.
if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  const i = process.argv.indexOf("--home"), home = i > 0 ? resolve(process.argv[i + 1]) : HOME;
  const check = process.argv.includes("--check"), SVG = resolve(home, SPRITE);
  const built = builtSymbols(home), files = editions(home);
  const sprite = readFileSync(SVG, "utf8"), next = buildSprite(sprite, built);
  if (built.wrong.length) {
    for (const w of built.wrong) console.error(w);
    process.exit(1);
  }
  /** Each copy: its path, its text, and that text as built. */
  const copies = [[KIT, buildKit], [RELEASES, buildReleases]].map(([p, make]) => [resolve(home, p), make]).filter(([p]) => existsSync(p)).map(([p, make]) => [p, readFileSync(p, "utf8"), make(readFileSync(p, "utf8"), built)]);
  for (const m of built.idle) console.log(`${m}.svg draws no symbol: no map names it`);
  if (check) {
    const off = files.filter(([p, text]) => !existsSync(join(home, p)) || readFileSync(join(home, p), "utf8") !== text).map(([p]) => p);
    const at = (s, id) => s.match(new RegExp(`<symbol id="${id}"[\\s\\S]*?</symbol>`))?.[0];
    for (const id of [...built.symbols.keys(), ...built.retired.keys()]) if (at(sprite, id) !== at(next, id)) off.push(`sprite.svg ${id}${built.symbols.has(id) ? ` (${built.symbols.get(id).master}.svg)` : " (retired)"}`);
    for (const [p, was, now] of copies) if (was !== now) off.push(relative(resolve(home, "../../.."), p));
    for (const f of off) console.error(`not what its master draws: ${f}`);
    console.log(off.length ? `${off.length} to build again: node assets/brand/icon-system/tools/build.mjs --sprite` : `sprite: ${built.symbols.size} symbols, editions: ${files.length} files, all as their masters`);
    process.exit(off.length ? 1 : 0);
  }
  for (const [p, text] of files) {
    mkdirSync(dirname(join(home, p)), { recursive: true });
    writeFileSync(join(home, p), text);
  }
  if (process.argv.includes("--sprite")) {
    writeFileSync(SVG, next);
    for (const [p, was, now] of copies) if (was !== now) writeFileSync(p, now);
    console.log(`sprite: ${built.symbols.size} symbols${built.retired.size ? `, ${built.retired.size} retired` : ""}`);
  }
  console.log(`editions: ${files.length / 3} marks × 3`);
}
