#!/usr/bin/env node
// Counts every icon Pill draws, from the source itself, so the inventory can be run again after any change.
//
//   node assets/brand/icon-system/tools/audit-icons.mjs [--json out.json]
//   … --check-coverage               exits 1 when any icon escapes the system: a sprite symbol no master draws (or drawn
//                                    otherwise than its master) and `inventory/foreign-symbols.json` does not name as
//                                    another's, by its id and its drawing; a name the sprite does not have; or a drawing
//                                    outside the sprite that `inventory/outside-sprite.json` does not account for
//   … --diff-baseline <icons.json>   what was added or changed since that inventory was written, and which of it still
//                                    needs a master; exits 1 while any does
//   … --at <ref>                     reads the source of a commit (`origin/main`) and not the working tree; the masters,
//                                    the maps and the list of what may stay outside are always the working tree's
//   … --root <dir>                   reads another checkout
//
// It reads: the app's sprite (symbols, and how often each is named in src), the private icon sets kept outside it,
// every inline <svg>, the project picker's glyphs, the harness marks, the integrations' icons, and the brand and OS files.

import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, statSync, writeFileSync, existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { builtSymbols } from "./build.mjs";
import { drawings, hash, namesIn, plain, sortOut, still, uncommented } from "./drawings.mjs";

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const arg = (n, d) => {
  if (!process.argv.includes(n)) return d;
  const v = process.argv[process.argv.indexOf(n) + 1];
  if (!v || v.startsWith("--")) throw new Error(`${n} wants a value`);
  return v;
};
/** The parts of `ref` this reads, laid out in a folder of their own. */
function checkoutOf(ref) {
  const to = mkdtempSync(join(tmpdir(), "pill-icons-"));
  process.on("exit", () => rmSync(to, { recursive: true, force: true }));
  const tar = execFileSync("git", ["-C", REPO, "archive", ref, "assets/brand", "pill/client/app", "pill/crates/hub/src", "pill/crates/hub/stock_views", "pill/crates/node/src", "pill/crates/release-sign/src", "pill/desktop", "pill/mobile", "pill/plugins"], { maxBuffer: 2 ** 30 });
  execFileSync("tar", ["-x", "-C", to], { input: tar });
  return to;
}
const at = arg("--at", null);
const ROOT = at ? checkoutOf(at) : resolve(arg("--root", REPO));
const APP = join(ROOT, "pill/client/app");
const SRC = join(APP, "src");
const read = (p) => readFileSync(p, "utf8");
const walk = (d, out = []) => {
  if (!existsSync(d)) return out;
  for (const f of readdirSync(d)) {
    if (f === "node_modules" || f === ".git" || f === "dist") continue;
    const p = join(d, f);
    statSync(p).isDirectory() ? walk(p, out) : out.push(p);
  }
  return out;
};

const srcFiles = walk(SRC).filter((f) => [".ts", ".tsx", ".js", ".css"].includes(extname(f)));
/** Each file without its comments: a symbol named only in a comment is not used. */
const text = new Map(srcFiles.map((f) => [f, uncommented(read(f), extname(f))]));

// ---------------------------------------------------------------- the sprite
const sprite = read(join(SRC, "design/sprite.svg"));
const FAMILY = { i: "ui", pg: "harness", mk: "channel mark", pj: "demo project art", ph: "demo picture" };
const symbols = [...sprite.matchAll(/<symbol id="([^"]+)" viewBox="([^"]+)"[^>]*>([\s\S]*?)<\/symbol>/g)].map(([, id, box, body]) => ({ id, box, body }));
// Names built at run time (`i-${f}`): the PDF and deck editors' three format buttons.
const DYNAMIC = new Set(["i-bold", "i-italic", "i-underline"]);
for (const s of symbols) {
  s.family = FAMILY[s.id.split("-")[0]] ?? "ui";
  const re = new RegExp(`(?<![\\w-])${s.id}(?![\\w-])`, "g");
  s.uses = 0;
  s.files = [];
  for (const [f, t] of text) {
    const n = (t.match(re) ?? []).length;
    if (n) (s.uses += n), s.files.push(relative(SRC, f));
  }
  s.dynamic = DYNAMIC.has(s.id);
  const filled = (s.body.match(/fill="currentColor"/g) ?? []).length;
  const shapes = (s.body.match(/<(path|rect|circle|ellipse)\b/g) ?? []).length;
  s.style = s.family !== "ui" ? "art" : filled === 0 ? "outline" : filled === shapes ? "filled" : "outline + filled part";
  s.widths = [...new Set([...s.body.matchAll(/stroke-width="([\d.]+)"/g)].map((m) => Number(m[1])))];
  s.radii = [...new Set([...s.body.matchAll(/\brx="([\d.]+)"/g)].map((m) => Number(m[1])))];
  s.hash = hash(`${s.box} ${plain(s.body)}`);
}

// ---------------------------------------------------------------- the two gates
const outside = drawings(ROOT);
/**
 * Not Pill's to redraw: harness marks, channel marks, demo pictures and demo project art, each named by its id and the
 * drawing it had when it was let in (`"pg-codex": "hash"`). All else needs a master, whatever its name begins with.
 */
const FOREIGN = new Map(Object.entries(JSON.parse(read(join(REPO, "assets/brand/icon-system/inventory/foreign-symbols.json"))).symbols));
const ours = (id) => !FOREIGN.has(id);
const said = (d) => `${d.file}:${d.line}  ${d.kind}  ${d.sig.slice(0, 90)}`;
const listed = (title, rows) => {
  if (!rows.length) return;
  console.log(`\n${title} (${rows.length})`);
  for (const r of rows) console.log(`  ${r}`);
};
if (process.argv.includes("--check-coverage") || process.argv.includes("--diff-baseline")) {
  const HOME = join(REPO, "assets/brand/icon-system");
  const { symbols: built, retired, wrong } = builtSymbols(HOME);
  const same = (s) => built.has(s.id) && built.get(s.id).box === s.box && plain(built.get(s.id).body) === plain(s.body);
  // A page that cannot reach the app's sprite (a View's own frame, the releases site) may keep a copy, while it is one.
  const bodies = new Set([...built.values()].map((b) => plain(still(b.body))));
  const { escaped, wrong: listWrong } = sortOut(outside.filter((d) => !(d.body !== undefined && bodies.has(plain(still(d.body))))), JSON.parse(read(join(HOME, "inventory/outside-sprite.json"))));
  let bad = 0;
  const failing = (title, rows) => ((bad += rows.length), listed(title, rows));

  if (process.argv.includes("--check-coverage")) {
    const own = symbols.filter((s) => ours(s.id)), have = new Set(symbols.map((s) => s.id));
    failing("The maps are wrong", wrong);
    const tags = sprite.match(/<symbol\b/g)?.length ?? 0;
    failing("sprite.svg", tags === symbols.length && have.size === tags ? [] : [`${tags} symbols, ${have.size} read: each is <symbol id="…" viewBox="…"> and there once`]);
    failing("inventory/foreign-symbols.json", [...FOREIGN].flatMap(([id, was]) => {
      const s = symbols.find((x) => x.id === id);
      return !s ? [`${id}: is not in the sprite now, so its entry goes`] : built.has(id) ? [`${id}: a master draws it, so its entry goes`] : s.hash !== was ? [`${id}: drawn otherwise than when it was let in (${s.hash}, not ${was})`] : [];
    }));
    failing("Symbols no master draws", own.filter((s) => !built.has(s.id)).map((s) => `${s.id}${retired.has(s.id) ? "  retired: build.mjs --sprite takes it out" : s.uses ? `  named ${s.uses}×` : "  named nowhere"}`));
    failing("Symbols drawn otherwise than their master", symbols.filter((s) => built.has(s.id) && !same(s)).map((s) => `${s.id}  ${built.get(s.id).master}.svg: run build.mjs --sprite`));
    failing("Masters whose symbol is not in the sprite", [...built].filter(([id]) => !have.has(id)).map(([id, b]) => `${id}  ${b.master}.svg: run build.mjs --sprite`));
    const named = new Map();
    for (const [f, t] of text) for (const id of namesIn(t)) if (!have.has(id)) named.set(id, [...(named.get(id) ?? []), relative(SRC, f)]);
    failing("Names the sprite does not have", [...named].map(([id, fs]) => `${id}  ${[...new Set(fs)].join(", ")}`));
    failing("Drawings outside the sprite", escaped.map(said));
    failing("inventory/outside-sprite.json", listWrong);
    console.log(bad ? `\n${bad} escape the icon system` : `every icon is drawn from a master: ${own.length} symbols, and ${outside.length} drawings outside the sprite, each accounted for`);
  }

  const base = arg("--diff-baseline", null);
  if (base) {
    const was = JSON.parse(readFileSync(resolve(base), "utf8"));
    if (!was.drawings || !was.sprite.every((s) => s.hash)) throw new Error(`${base} was written before drawings were recorded: write it again with --at <its commit> --json ${base}`);
    const before = new Map(was.sprite.map((s) => [s.id, s])), now = new Map(symbols.map((s) => [s.id, s]));
    const fate = (s) => (!ours(s.id) ? "out of scope" : retired.has(s.id) ? "retired" : !built.has(s.id) ? null : same(s) ? `drawn from ${built.get(s.id).master}.svg` : `${built.get(s.id).master}.svg takes its place`);
    const added = symbols.filter((s) => !before.has(s.id)), changed = symbols.filter((s) => before.has(s.id) && before.get(s.id).hash !== s.hash);
    const row = (s) => `${s.id}  ${fate(s) ?? "NEEDS A MASTER"}${s.files.length ? `  (${s.files.slice(0, 3).join(", ")}${s.files.length > 3 ? `, ${s.files.length - 3} more` : ""})` : ""}`;
    console.log(`since ${base}${was.head.commit ? ` (${was.head.commit})` : ""}, in ${at ?? ROOT}`);
    listed("New symbols", added.map(row));
    // Drawn by hand since, over a master made from the older drawing: only an eye can say the master still holds.
    listed("Changed symbols", changed.map((s) => `${row(s)}${ours(s.id) && built.has(s.id) && !same(s) ? ": LOOK AGAIN, it was changed by hand" : ""}`));
    listed("Symbols gone", was.sprite.filter((s) => !now.has(s.id)).map((s) => s.id));

    // The same drawing, wherever its file or line went, is not news.
    const left = [...was.drawings], owing = new Set(escaped);
    const unmatched = (ds, is) => ds.filter((d) => {
      const i = left.findIndex((b) => b.kind === d.kind && is(b, d));
      if (i >= 0) left.splice(i, 1);
      return i < 0;
    });
    const news = unmatched(unmatched(outside, (b, d) => b.hash === d.hash && b.file === d.file), (b, d) => b.hash === d.hash);
    const fresh = unmatched(news, (b, d) => b.file === d.file && b.sig === d.sig), redrawn = news.filter((d) => !fresh.includes(d));
    // Other companies' marks come and go by the hundred: those that may stay are counted, file by file.
    const rows = (ds) => [...ds.filter((d) => owing.has(d)).map((d) => `${said(d)}  NEEDS A MASTER`), ...[...Map.groupBy(ds.filter((d) => !owing.has(d)), (d) => d.file)].map(([f, v]) => `${f}  ${v.length}, may stay outside`)];
    listed("New drawings outside the sprite", rows(fresh));
    listed("Changed drawings outside the sprite", rows(redrawn));
    listed("Drawings gone from outside the sprite", left.map(said));
    const owed = [...added, ...changed].filter((s) => !fate(s)).length + changed.filter((s) => ours(s.id) && built.has(s.id) && !same(s)).length + [...fresh, ...redrawn].filter((d) => owing.has(d)).length;
    bad += owed;
    console.log(`\n${added.length + fresh.length} new, ${changed.length + redrawn.length} changed since the baseline; ${owed ? `${owed} to settle before the merge` : "nothing to settle"}`);
  }
  process.exit(bad ? 1 : 0);
}

const norm = (b) => b.replace(/(\d)\.?0+(?=[^\d.]|$)/g, "$1").replace(/\s+/g, " ").replace(/"\/><path d="/g, "");
const byBody = new Map();
for (const s of symbols) byBody.set(norm(s.body), [...(byBody.get(norm(s.body)) ?? []), s.id]);

// ---------------------------------------------------------------- the private sets
/** A source file, or nothing once its set has moved into the sprite and the file is gone. */
const src = (file) => (existsSync(join(SRC, file)) ? read(join(SRC, file)) : "");
const objectKeys = (file, name) => {
  const t = src(file);
  const at = t.indexOf(name);
  if (at < 0) return [];
  const open = t.indexOf("{", t.indexOf("=", at));
  const end = t.indexOf("\n}", open);
  return [...t.slice(open, end).matchAll(/^\s+"?([\w-]+)"?:\s*(?:"|')/gm)].map((m) => m[1]);
};
const sets = [
  { set: "Agent board sprite", file: "board/icons.tsx", grid: 16, ids: [...src("board/icons.tsx").matchAll(/symbol id="([^"]+)"/g)].map((m) => m[1]) },
  { set: "Views kit <pill-icon>", file: "sidebar-pages/icons.ts", grid: 24, ids: objectKeys("sidebar-pages/icons.ts", "export const ICONS") },
  { set: "PDF editor", file: "deliverables/pdf/pdfIcons.tsx", grid: 20, ids: objectKeys("deliverables/pdf/pdfIcons.tsx", "const PATHS") },
  { set: "Sheets editor", file: "deliverables/office/SpreadsheetEditor.tsx", grid: 24, ids: objectKeys("deliverables/office/SpreadsheetEditor.tsx", "const GLYPHS") },
  { set: "Docs editor", file: "deliverables/office/DocumentEditor.tsx", grid: 24, ids: [...objectKeys("deliverables/office/DocumentEditor.tsx", "const GLYPHS_1E"), "bullets", "clear", "menus"] },
  // Drawn by functions, one branch each: named by hand from centerGlyph, alignUnsetGlyph, shapeGlyph, orderGlyph, layoutGlyph, menusButton.
  { set: "Slides editor", file: "deliverables/office/PresentationEditor.tsx", grid: "20 and 24", ids: ["center-h", "center-v", "align-unset", "rect", "round-rect", "ellipse", "line", "right-arrow", "shapes", "front", "back", "forward", "backward", "layout-blank", "layout-title", "layout-title-body", "layout-two-columns", "layout-section", "menus"] },
  { set: "Sheet borders", file: "deliverables/office/sheetEditorModel.ts", grid: 24, ids: [...src("deliverables/office/sheetEditorModel.ts").matchAll(/\{ id: "(\w+)", label: "[^"]*[Bb]orders?", d: "/g)].map((m) => `border-${m[1]}`) },
  { set: "Integration stand-ins", file: "settings/integrations/parts.tsx", grid: 24, ids: [...src("settings/integrations/parts.tsx").matchAll(/^ {2}(\w+): \{ attrs: LINE, nodes:/gm)].map((m) => m[1]) },
  { set: "Tapbacks", file: "chat/InAppChat.tsx", grid: 16, ids: ["love", "like", "dislike", "laugh", "emphasize", "question"] },
  // One-offs, each its own <svg> beside the code that shows it.
  { set: "One-offs", file: "(12 files)", grid: "10 to 48", ids: ["onboarding/parts:phone", "wiki/WikiFolder:pin", "tray/TrayPopover:pill-mark", "dictation/DictatedBadge:waveform", "shell/SidebarResize:chevron", "kit/ModelPicker:bolts", "deliverables/MediaAdapter:play", "deliverables/ImageAdapter:picture", "md/LocalImage:picture-off", "SpreadsheetEditor:filter", "SpreadsheetEditor:chevron", "assistant/DonePane:check", "asks/Options:check", "kit/Toast:tick"] },
  { set: "CSS masks", file: "(css)", grid: "16 and 24", ids: [] },
];
for (const [f, t] of text) {
  if (!f.endsWith(".css")) continue;
  const n = new Set([...t.matchAll(/mask(?:-image)?:\s*url\(("|')data:image\/svg\+xml,([\s\S]*?)\1\)/g)].map((m) => m[2]));
  [...n].forEach((_, i) => sets.at(-1).ids.push(`${relative(SRC, f)}#${i + 1}`));
}

// ---------------------------------------------------------------- inline <svg> call sites
const inline = [];
for (const [f, t] of text) if (/\.tsx?$/.test(f)) { const n = (t.match(/<svg[\s>]/g) ?? []).length; if (n) inline.push({ file: relative(SRC, f), n }); }

// ---------------------------------------------------------------- stroke weights the CSS sets on icons
const strokes = new Map();
for (const [f, t] of text) {
  if (!f.endsWith(".css")) continue;
  for (const [, sel, body] of t.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/\.(ic|u-ic|ab-i|pdfe-ic|onb-ic|vw-ic|bi)\b|\bsvg\b|pill-icon/.test(sel)) continue;
    const w = body.match(/stroke-width:\s*([\d.]+)/);
    if (w) strokes.set(Number(w[1]), (strokes.get(Number(w[1])) ?? 0) + 1);
  }
}

// ---------------------------------------------------------------- picker, harness marks, integrations
const ui = read(join(SRC, "ui.tsx"));
const glyphs = [...ui.slice(ui.indexOf("GLYPH_DRAWINGS"), ui.indexOf("glyphSprite")).matchAll(/^\s+(\w+): \["([^"]+)", "([^"]+)"\]/gm)].map((m) => ({ name: m[1], sprite: m[3] }));
const capsules = new Set(walk(join(SRC, "craft/art")).map((f) => f.split("/").at(-1).replace(/-(dark|light)\.webp$/, "")));
const pal = read(join(SRC, "board/pillPal/icons.ts"));
const harness = [...pal.slice(pal.indexOf("export const ICONS")).matchAll(/^ {2}'?([\w-]+)'?: \{$/gm)].map((m) => m[1]);
const vaultMarks = [...read(join(SRC, "settings/vaultMarks.tsx")).matchAll(/^ {2}(\w+): mark\(/gm)].map((m) => m[1]);
const INTEG = join(ROOT, "pill/plugins/integrations");
const integrations = readdirSync(INTEG).filter((d) => existsSync(join(INTEG, d, "icon.svg"))).map((id) => {
  const s = read(join(INTEG, id, "icon.svg"));
  const colours = new Set([...s.matchAll(/#[0-9a-fA-F]{3,8}/g)].map((m) => m[0].toLowerCase()));
  return { id, line: /stroke-width/.test(s), text: /currentColor/.test(s), colours: colours.size };
});
const channels = readdirSync(join(ROOT, "pill/plugins")).filter((d) => existsSync(join(ROOT, "pill/plugins", d, "icon.svg")));

// ---------------------------------------------------------------- brand and OS files
const PIC = /\.(svg|png|ico|icns|webp|xml)$/;
const pics = (d, ok = () => true) => walk(d).filter((f) => PIC.test(f) && !f.includes("/icon-system/") && (!f.endsWith(".xml") || /drawable\//.test(f)) && ok(f)).map((f) => relative(ROOT, f));
const files = {
  "assets/brand": pics(join(ROOT, "assets/brand")),
  "app lockups, wordmarks and mascot": [...pics(join(SRC, "design"), (f) => /pill-dev-/.test(f)), ...pics(join(SRC, "usage"), (f) => /pill-dev-/.test(f))],
  "app favicons and PWA icons": pics(join(APP, "public")),
  "app capsule art": pics(join(SRC, "craft/art")),
  "desktop icons": pics(join(ROOT, "pill/desktop/icons")),
  "mobile brand sources": [...pics(join(ROOT, "pill/mobile/share-brand")), ...pics(join(ROOT, "pill/mobile/widgets-brand"))],
  "Android launcher and drawables": pics(join(ROOT, "pill/mobile/android")),
  "iOS app icon and imagesets": pics(join(ROOT, "pill/mobile/ios")),
};
const native = [...files["Android launcher and drawables"], ...files["iOS app icon and imagesets"]].map((f) => f.split("/").at(-1)).filter((f) => /^(share|widget)?_?(glyph|icon)_/.test(f) && /\.(svg|xml)$/.test(f));

/** The commit that was read, where Git can say. */
const commitOf = () => {
  try {
    return execFileSync("git", ["-C", at ? REPO : ROOT, "rev-parse", at ?? "HEAD"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return null;
  }
};
const uiSymbols = symbols.filter((s) => s.family === "ui");
const unused = symbols.filter((s) => s.uses === 0 && !s.dynamic).map((s) => s.id);
const setTotal = sets.reduce((n, s) => n + s.ids.length, 0);
const out = {
  head: { commit: commitOf(), symbols: symbols.length, ui: uiSymbols.length, uiUses: uiSymbols.reduce((n, s) => n + s.uses, 0) },
  sprite: symbols.map(({ body, ...s }) => ({ ...s, inPicker: glyphs.some((g) => g.sprite === s.id) })),
  unused,
  duplicates: [...byBody.values()].filter((v) => v.length > 1),
  sets, setTotal,
  drawings: outside,
  inline, inlineTotal: inline.reduce((n, i) => n + i.n, 0),
  strokes: Object.fromEntries([...strokes].sort((a, b) => a[0] - b[0])),
  picker: glyphs, capsules: [...capsules], harness, vaultMarks, channels,
  // Other companies' marks are counted, never named: they come and go by the hundred.
  integrations: { total: integrations.length, line: integrations.filter((i) => i.line).length },
  files, native: { total: native.length, names: [...new Set(native.map((f) => f.replace(/^(share|widget)_/, "").replace(/\.\w+$/, "")))] },
};
const to = arg("--json", null);
/** One line a record, so a later count's change reads as the records it changes. */
const lines = (o) => `{\n${Object.entries(o).map(([k, v]) => `${JSON.stringify(k)}: ${Array.isArray(v) && v.length && typeof v[0] === "object" ? `[\n${v.map((x) => ` ${JSON.stringify(x)}`).join(",\n")}\n]` : JSON.stringify(v)}`).join(",\n")}\n}\n`;
if (to) writeFileSync(resolve(to), lines(out));
console.log(`sprite: ${symbols.length} symbols, ${uiSymbols.length} UI, ${out.head.uiUses} uses in src`);
console.log(`  families: ${Object.entries(Object.groupBy(symbols, (s) => s.family)).map(([k, v]) => `${k} ${v.length}`).join(", ")}`);
console.log(`  styles: ${Object.entries(Object.groupBy(uiSymbols, (s) => s.style)).map(([k, v]) => `${k} ${v.length}`).join(", ")}`);
console.log(`  unused: ${unused.join(" ") || "none"}`);
console.log(`  same drawing twice: ${out.duplicates.map((d) => d.join("=")).join(" ") || "none"}`);
console.log(`private sets: ${setTotal} drawings  (${sets.map((s) => `${s.set} ${s.ids.length}`).join(", ")})`);
console.log(`inline <svg> sites: ${out.inlineTotal} in ${inline.length} files`);
console.log(`icon stroke weights set in CSS: ${Object.entries(out.strokes).map(([k, v]) => `${k}×${v}`).join(" ")}`);
console.log(`picker: ${glyphs.length} glyphs + ${capsules.size} capsules + first letter`);
console.log(`harness marks: ${harness.length} (${harness.join(", ")})`);
console.log(`vault marks: ${vaultMarks.length} (${vaultMarks.join(", ")})`);
console.log(`integrations: ${integrations.length}, channel plugins: ${channels.length}`);
for (const [k, v] of Object.entries(files)) console.log(`files, ${k}: ${v.length}`);
console.log(`native glyph files: ${native.length} files of ${out.native.names.length} drawings`);
