// The icon tools' own tests: each rule of `check-icons.mjs` bites, `build.mjs` builds the same sprite every time, and
// `audit-icons.mjs` lets no drawing past it.
//
//   node --test assets/brand/icon-system/tools/icon-tools.test.mjs

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { buildSprite, builtSymbols, symbolMap } from "./build.mjs";
import { broken, FOLDERS } from "./check-icons.mjs";
import { drawingsIn, hash, namesIn, plain, sortOut, uncommented } from "./drawings.mjs";

const HOME = join(dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = join(HOME, "../../..");
const master = (d, n) => readFileSync(join(HOME, d, `${n}.svg`), "utf8");
const run = (file, ...args) => {
  const r = spawnSync(process.execPath, [join(HOME, "tools", file), ...args], { encoding: "utf8" });
  return { code: r.status, out: r.stdout + r.stderr };
};
const temp = [];
after(() => temp.forEach((d) => rmSync(d, { recursive: true, force: true })));

/** A repository of its own, small: the masters, and an app that draws only what they draw. */
function world() {
  const root = mkdtempSync(join(tmpdir(), "icon-tools-")), home = join(root, "assets/brand/icon-system"), app = join(root, "pill/client/app/src");
  temp.push(root);
  for (const d of ["hallmarks", "ui", "editions", "tools"]) cpSync(join(HOME, d), join(home, d), { recursive: true });
  const put = (p, text) => (mkdirSync(dirname(join(root, p)), { recursive: true }), writeFileSync(join(root, p), text));
  put("assets/brand/icon-system/inventory/outside-sprite.json", '[{ "file": "pill/client/app/src/ui.tsx", "match": "class=\\"ic\\"", "why": "<Ic> itself" }]');
  put("assets/brand/icon-system/inventory/foreign-symbols.json", JSON.stringify({ symbols: { "ph-cat": hash(`0 0 9 9 ${plain('<path d="M1 1h4"/>')}`) } }));
  put("pill/client/app/src/ui.tsx", 'export const Ic = (p) => <svg class="ic"><use href={`#${p.i}`} /></svg>;\n');
  put("pill/client/app/src/board/pillPal/icons.ts", "export const ICONS = {\n};\n");
  put("pill/client/app/src/settings/vaultMarks.tsx", "");
  put("pill/client/app/src/page.tsx", 'export const P = () => <Ic i="i-home" />;\n');
  put("pill/client/app/src/design/sprite.svg", '<svg><defs><symbol id="ph-cat" viewBox="0 0 9 9"><path d="M1 1h4"/></symbol></defs></svg>');
  mkdirSync(join(root, "pill/plugins/integrations"), { recursive: true });
  const tool = (file, ...args) => {
    const r = spawnSync(process.execPath, [join(home, "tools", file), ...args], { encoding: "utf8" });
    return { code: r.status, out: r.stdout + r.stderr };
  };
  assert.equal(tool("build.mjs", "--sprite").code, 0);
  return { root, home, app, put, tool, sprite: () => readFileSync(join(app, "design/sprite.svg"), "utf8") };
}

// ---------------------------------------------------------------------------------------------------- check-icons

const LINE = master("ui", "home"), GLYPH = master("ui", "plus"), MARK = master("hallmarks", "pill-hive");

test("every master drawn so far keeps the rules", () => {
  const { code, out } = run("check-icons.mjs");
  assert.equal(code, 0, out);
  for (const d of Object.keys(FOLDERS)) for (const n of ["hallmarks", "ui"].includes(d) ? readdirSync(join(HOME, d)) : []) assert.deepEqual(broken(d, readFileSync(join(HOME, d, n), "utf8")), [], n);
});

test("a line icon or a glyph is right in editor/ as in ui/, and a bare sign in glyphs/", () => {
  for (const d of ["ui", "editor"]) for (const svg of [LINE, GLYPH]) assert.deepEqual(broken(d, svg), []);
  assert.deepEqual(broken("glyphs", GLYPH), []);
  assert.deepEqual(broken("glyphs", GLYPH.replace(' stroke-width="2.5"', "")), []);
});

test("a dot may be up to 3 wide, in a glyph or beside a pill; a line may not", () => {
  const more = GLYPH.replace(/ d="[^"]*" stroke-width="2.5"/, ' d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="3"');
  assert.deepEqual(broken("glyphs", more), []);
  assert.deepEqual(broken("ui", LINE.replace("</svg>", '<path data-part="body" d="M7 17h.01" stroke-width="2.5"/></svg>')), []);
  assert.deepEqual(broken("glyphs", more.replace('"3"', '"3.5"')), ["a dot 3.5 wide, wants 2 to 3"]);
  assert.deepEqual(broken("glyphs", more.replace("M18 12h.01", "M17 12h.1")), ["a line 3 wide, wants 2 to 2.5"]);
});

test("each rule bites", () => {
  const wrong = (dir, svg, why) => assert.ok(broken(dir, svg).some((w) => why.test(w)), `${why}: ${JSON.stringify(broken(dir, svg))}`);
  wrong("hallmarks", LINE, /not on the 48 grid/);
  wrong("ui", MARK, /not on the 24 grid/);
  wrong("ui", LINE.replace('fill="currentColor"', 'fill="#FF4019"'), /a colour of its own/);
  wrong("ui", LINE.replace("</svg>", '<line x1="4" y1="4" x2="8" y2="8"/></svg>'), /<line> is not part/);
  wrong("ui", LINE.replace("</svg>", "<title>Home</title></svg>"), /<title> is not part/);
  wrong("ui", LINE.replace("<rect", '<rect style="opacity:.5"'), /a style of its own/);
  wrong("ui", LINE.replace(/<rect[^>]*>/, ""), /0 pills, wants 1/);
  wrong("ui", LINE.replace(/<rect[^>]*>/, "$&$&"), /2 pills, wants 1/);
  wrong("ui", LINE.replace('width="4" height="8" rx="2"', 'width="3" height="8" rx="1.5"'), /only 3 thick/);
  wrong("ui", LINE.replace('rx="2"', 'rx="1"'), /ends are not round/);
  wrong("ui", LINE.replace('x="10" y="10"', 'x="14.5" y="10"'), /of air by its pill/);
  wrong("ui", LINE.replace("M4 11.2", "M0 11.2"), /outside its live area/);
  wrong("ui", LINE.replace('stroke-width="2"', 'stroke-width="1.6"'), /not the one line/);
  wrong("ui", LINE.replace('data-part="body"', 'data-part="body" stroke-width="2.5"'), /a line 2.5 wide, wants 2/);
  wrong("ui", GLYPH.replace('stroke-width="2.5"', 'stroke-width="3"'), /a line 3 wide, wants 2 to 2.5/);
  wrong("ui", GLYPH.replace('stroke-width="2.5"', 'stroke-linecap="butt"'), /not round/);
  wrong("ui", LINE.replace('width="4" height="8" rx="2"', '$& transform="rotate(30 12 14)"'), /turned 30 degrees/);
  wrong("glyphs", LINE, /no data-part="glyph"/);
  wrong("glyphs", LINE, /1 pills, wants 0/);
  wrong("glyphs", GLYPH.replace('data-part="glyph"', 'data-part="glyph" fill="currentColor"'), /nothing filled/);
  wrong("editor", LINE.replace('rx="2"', 'rx="1"'), /ends are not round/);
  wrong("hallmarks", MARK.replace('width="6" height="12" rx="3"', 'width="6" height="9" rx="3"'), /not 2:1/);
  wrong("hallmarks", MARK.replace("<rect", '<rect stroke="currentColor"'), /solid: no stroke/);
  wrong("ui", GLYPH.replace(/<path[^>]*>/, ""), /draws nothing/);
});

test("glyphs/ and editor/ may not be there yet; a wrong drawing in either, or no ui/, fails", () => {
  const w = world();
  assert.deepEqual([w.tool("check-icons.mjs").code, /glyphs\/: none yet[\s\S]*editor\/: none yet/.test(w.tool("check-icons.mjs").out)], [0, true]);
  w.put("assets/brand/icon-system/editor/bad.svg", LINE.replace('rx="2"', 'rx="1"'));
  const { code, out } = w.tool("check-icons.mjs");
  assert.equal(code, 1);
  assert.match(out, /editor\/bad\.svg: its pill's ends are not round/);
  rmSync(join(w.home, "editor"), { recursive: true }), rmSync(join(w.home, "ui"), { recursive: true });
  assert.match(w.tool("check-icons.mjs").out, /ui\/: no masters/);
});

// ---------------------------------------------------------------------------------------------------- build

test("the app's sprite and the editions are what the masters draw", () => {
  const { code, out } = run("build.mjs", "--check");
  assert.equal(code, 0, out);
});

test("the sprite is built whole from maps: tracks over the first 28, retired ones gone, others left, twice the same", () => {
  const w = world(), had = w.sprite();
  w.put("assets/brand/icon-system/glyphs/plus.svg", GLYPH.replace(' stroke-width="2.5"', ""));
  w.put("assets/brand/icon-system/editor/redact.svg", LINE);
  w.put("assets/brand/icon-system/inventory/track1-map.json", JSON.stringify({ masters: { "glyphs/plus": ["i-plus", "i-add"] }, retired: { "i-loop": "the same as i-rout" }, aliases: {}, views: {}, rtl: [] }));
  w.put("assets/brand/icon-system/inventory/track2-map.json", JSON.stringify({ masters: { "editor/redact": ["i-redact"] }, sources: { "pdf:redact": "i-redact" } }));
  assert.equal(w.tool("build.mjs", "--check").code, 1, "not built yet");
  assert.equal(w.sprite(), had, "--check writes nothing");
  assert.equal(w.tool("build.mjs", "--sprite").code, 0);
  const s = w.sprite();
  assert.match(s, /<symbol id="i-plus" viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"\/><\/symbol>/);
  assert.match(s, /id="i-add"[\s\S]*id="i-redact"/);
  assert.doesNotMatch(s, /i-loop/);
  assert.match(s, /id="ph-cat" viewBox="0 0 9 9"><path d="M1 1h4"\/>/);
  assert.equal(w.tool("build.mjs", "--sprite").code, 0);
  assert.equal(w.sprite(), s);
  assert.equal(w.tool("build.mjs", "--check").code, 0);
  // One whole map takes the place of all three.
  w.put("assets/brand/icon-system/inventory/symbol-map.json", JSON.stringify({ masters: { "ui/home": ["i-home"] } }));
  assert.deepEqual([...symbolMap(w.home).takes], [["i-home", "ui/home"]]);
  assert.match(w.tool("build.mjs", "--check").out, /ui\/bell\.svg draws no symbol: no map names it/);
});

test("a symbol changed by hand, or an edition, is drift", () => {
  const w = world();
  writeFileSync(join(w.app, "design/sprite.svg"), w.sprite().replace('x="10" y="10" width="4"', 'x="9" y="10" width="4"'));
  writeFileSync(join(w.home, "editions/tone/pill-hive.svg"), "");
  const { code, out } = w.tool("build.mjs", "--check");
  assert.equal(code, 1);
  assert.match(out, /sprite\.svg i-home \(ui\/home\.svg\)/);
  assert.match(out, /editions\/tone\/pill-hive\.svg/);
});

test("an alias takes the drawing of the symbol it names, whichever map draws that", () => {
  const w = world();
  w.put("assets/brand/icon-system/inventory/track1-map.json", JSON.stringify({ masters: {}, aliases: { "i-reset": "i-memory", "i-loop": "i-rout" } }));
  const { symbols, wrong } = builtSymbols(w.home);
  assert.deepEqual(wrong, []);
  assert.equal(symbols.get("i-reset").body, symbols.get("i-memory").body);
});

test("a map that is wrong says so, and nothing is written", () => {
  const w = world(), had = w.sprite();
  const says = (map, why, n = "track1-map.json") => {
    w.put(`assets/brand/icon-system/inventory/${n}`, JSON.stringify(map));
    const { code, out } = w.tool("build.mjs", "--sprite");
    assert.equal(code, 1, out);
    assert.match(out, why);
    assert.equal(w.sprite(), had);
  };
  says({ masters: { "ui/none": ["i-none"] } }, /i-none: there is no ui\/none\.svg/);
  says({ masters: { "hallmarks/pill-hive": ["i-hive"] } }, /is not in ui\/, glyphs\/, editor\//);
  says({ masters: { "ui/home": ["home"] } }, /"home", which is not an i- symbol/);
  says({ masters: { "ui/home": [] } }, /draws no symbol/);
  says({ "ui/home": ["i-home"] }, /no "masters"/);
  says({ masters: { "ui/home": ["i-x"] }, retired: { "i-x": "gone" } }, /i-x is retired, and drawn by ui\/home/);
  says({ masters: {}, retired: { "i-new": "" } }, /retired with no why/);
  says({ masters: {}, aliases: { "i-reset": "i-none" } }, /i-reset is an alias of i-none, which no master draws/);
  says({ masters: { "ui/home": ["i-x"] }, aliases: { "i-x": "i-bell" } }, /i-x is an alias of i-bell, and drawn by ui\/home/);
  w.put("assets/brand/icon-system/inventory/track1-map.json", JSON.stringify({ masters: { "ui/home": ["i-x"] } }));
  says({ masters: { "ui/bell": ["i-x"] } }, /i-x is drawn by ui\/home \(track1-map\.json\) and by ui\/bell \(track2-map\.json\)/, "track2-map.json");
});

test("a hallmark's cut pill and a closed body keep the properties the app's states set", () => {
  const { symbols } = builtSymbols();
  assert.match(symbols.get("h-vault").body, /^<g fill="currentColor" stroke="none" style="opacity:var\(--ic-back,1\)">[\s\S]*style="fill:var\(--ic-dose,none\)"\/>$/);
  assert.match(symbols.get("i-home").body, /style="fill:var\(--ic-body,none\)"/);
  assert.throws(() => buildSprite('<defs><symbol id="i-a"></symbol><symbol id="i-a"></symbol></defs>', { symbols: new Map([["i-a", { box: "", body: "" }]]), retired: new Map() }), /2 times/);
});

// ---------------------------------------------------------------------------------------------------- the ratchet

const kinds = (file, text) => drawingsIn(file, text).map((d) => d.kind);

test("a drawing is found however it is written", () => {
  assert.deepEqual(kinds("a.tsx", 'const A = () => <svg viewBox="0 0 24 24"><path d="M4 4h9"/></svg>;'), ["svg"]);
  assert.deepEqual(kinds("a.tsx", "<svg\n  class={a > b ? 'x' : 'y'}\n  onClick={() => go()}\n>\n<path d=\"M1 1h1\"/></svg>"), ["svg"]);
  assert.deepEqual(kinds("a.tsx", '<svg class="a" /> <svg class="b"><path d="M1 1h1"/></svg>'), ["svg", "svg"]);
  assert.deepEqual(kinds("a.ts", 'el.innerHTML = `<svg viewBox="0 0 9 9">${body}</svg>`;'), ["svg"]);
  assert.deepEqual(kinds("a.ts", 'document.createElementNS("http://www.w3.org/2000/svg", "svg")'), ["element"]);
  assert.deepEqual(kinds("a.tsx", '`<svg hidden><symbol id="x" viewBox="0 0 9 9"><path d="M1 1h1"/></symbol></svg>`'), ["symbol"]);
  assert.deepEqual(kinds("a.css", `.a{-webkit-mask:url("data:image/svg+xml,%3Csvg x='1'/%3E");mask:url("data:image/svg+xml,%3Csvg x='1'/%3E")}.b{background:url(data:image/svg+xml;base64,AAAA)}`), ["css", "css"]);
  assert.deepEqual(kinds("a.ts", 'const ICONS = { box: \'<rect x="4" y="4" width="16" height="16"/>\', tick: "m5 12 4 4 9-9", bare: "M4 4-2 1",  ring: [["circle", { cx: "12" }]] };'), ["markup", "shape", "shape", "shape"]);
  assert.deepEqual(kinds("a.html", '<svg viewBox="0 0 9 9"></svg>'), ["svg"]);
  assert.deepEqual(kinds("a.rs", 'const A: &str = r#"<svg viewBox="0 0 9 9"><path d="M1 1h1"/></svg>"#;\n#[cfg(test)]\nmod tests {\n  const B: &str = "<svg a=1></svg>";\n}\n'), ["svg"]);
});

test("an arrow made of two sides of a turned box is a drawing; a box, a rule, a corner or a turned line is not", () => {
  for (const b of ["border:solid red;border-width:1.5px 1.5px 0 0;transform:rotate(45deg)", "border-right:1.5px solid var(--text-2);border-bottom:1.5px solid var(--text-2);transform:rotate(-45deg)", "border-left: 2px solid;\n  border-bottom: 2px solid;\n  transform: rotate(45deg)", "border-block-start:1px solid;border-inline-end:1px solid;rotate:0deg;transform:translateY(1px) rotate(-135deg)"])
    assert.deepEqual(kinds("a.css", `.x{color:red}\n@media print{.a::after{content:"";${b}}}`), ["arrow"], b);
  // Turned by `rotate`, by a turn that is nearly an eighth, or in turns; or a triangle made of a box's borders.
  for (const b of ["border:solid;border-width:0 1.5px 1.5px 0;rotate:45deg", "border-right:1px solid;border-bottom:1px solid;transform:translateY(-1px) rotate(42deg)", "border:solid;border-width:0 1px 1px 0;rotate:.125turn", "width:0;height:0;border:4px solid transparent;border-top-color:red", "inline-size:0;block-size:0;border-inline:4px solid transparent;border-top:6px solid"])
    assert.deepEqual(kinds("a.css", `.a::after{content:"";${b}}`), ["arrow"], b);
  for (const b of ["border:1px solid red;transform:rotate(45deg)", "border-bottom:1px solid red", "border-right:1px solid;border-bottom:1px solid", "border-top:1px solid;border-bottom:1px solid;transform:rotate(45deg)", "height:2px;background:red;transform:rotate(-45deg)", "border:solid red;border-width:0 1px 1px 0;transform:rotate(90deg)"])
    assert.deepEqual(kinds("a.css", `.a::after{content:"";${b}}`), [], b);
  assert.deepEqual(kinds("a.css", "/* .a{border-top:1px solid;border-left:1px solid;transform:rotate(45deg)} */"), []);
});

test("an arrow split over rules, in a page's <style> or in a string of rules is found all the same", () => {
  const sigs = (file, text) => drawingsIn(file, text).map((d) => `${d.kind} ${d.sig}`);
  // Its sides said for several marks at once, its turn in a rule of its own; or its turn where something round it is said.
  assert.deepEqual(sigs("a.css", ".car::after,.back::before{border:solid;border-width:0 1.5px 1.5px 0}\n.car::after{transform:rotate(45deg)}\n.back::before{rotate:135deg}"), ["arrow .car::after", "arrow .back::before"]);
  assert.deepEqual(sigs("a.css", ".car::after{border-right:1px solid;border-bottom:1px solid}\n.menu[open] > .car:hover::after{transform:rotate(45deg)}"), ["arrow .car::after"]);
  assert.deepEqual(sigs("a.css", ".car::after{border-right:1px solid}\n.car::after{border-bottom:1px solid;rotate:45deg}"), ["arrow .car::after"]);
  // One arrow, its open state in another rule: counted once. Two things that share no name are not put together.
  assert.deepEqual(sigs("a.css", ".f::before{border:solid;border-width:0 1px 1px 0;transform:rotate(-45deg)}.f[open]::before{transform:rotate(45deg)}"), ["arrow .f::before"]);
  assert.deepEqual(sigs("a.css", ".cell{border-right:1px solid;border-bottom:1px solid}.x{transform:rotate(45deg)}"), []);
  const RULE = '.a[data-k="b"]::after{border:solid;border-width:0 1px 1px 0;transform:rotate(45deg)}';
  assert.deepEqual(sigs("a.html", `<style>\n/* .z{border-top:1px solid;border-left:1px solid;rotate:45deg} */\n${RULE}</style>`), ['arrow .a[data-k="b"]::after']);
  assert.deepEqual(sigs("a.ts", `const CSS = \`${RULE}\`;`), ['arrow .a[data-k="b"]::after']);
  assert.deepEqual(sigs("a.rs", 'const C: &str = "p{color:red}\n.a::after{border:solid;border-width:0 1px 1px 0;transform:rotate(45deg)}";\nformat!(".b{{border:solid;border-width:0 1px 1px 0;rotate:45deg}}");'), ["arrow .a::after", "arrow .b"]);
});

test("a sign typed where an icon would stand is a drawing; one in words, or a key's name, is not", () => {
  for (const [f, text] of [["a.tsx", '<span aria-hidden="true">\n  →\n</span>'], ["a.tsx", 'const s = up ? "▲" : "";'], ["a.css", '.a::before{content:"▼ "}'], ["a.html", "<b>★</b>"], ["a.tsx", "<b>✓</b>"], ["a.tsx", "<b>⋯</b>"]]) assert.deepEqual(kinds(f, text), ["typed"], text);
  for (const [f, text] of [["a.tsx", "<p>Settings → Vault</p>"], ["a.ts", 'const k = ["⌘", "⇧", "⌥", "⌃", "⌫", "↵", "↩"];'], ["a.tsx", "// →\n<b>+</b>"], ["a.rs", 'let a = "→";']]) assert.deepEqual(kinds(f, text), [], text);
});

test("a sign written as its escape is the sign", () => {
  const typed = [
    ["a.ts", String.raw`b("\u203a")`], ["a.ts", String.raw`b(name + " \u25be", "quiet")`], ["a.tsx", String.raw`<b>{"\u{2192}"}</b>`], ["a.html", String.raw`<script>b("\u22ef")</script>`],
    ["a.css", String.raw`.a::after{content:"\25BE"}`], ["a.css", String.raw`.a::after{content:'\0025be '}`], ["a.html", String.raw`<style>.a::after{content:"\203A"}</style>`], ["a.ts", "const CSS = `.a::after{content:\"\\\\25BE\"}`;"],
    ["a.ts", String.raw`["\u2764\ufe0f"]`], ["a.html", "<b>&rsaquo;</b>"], ["a.html", "<b>&#8250;</b>"], ["a.html", "<b>&#x203A;</b>"],
  ];
  for (const [f, text] of typed) assert.deepEqual(kinds(f, text), ["typed"], text);
  // In words, a letter's or a key's escape, one that is no sign, or a pattern that reads one: none is an icon.
  for (const [f, text] of [["a.ts", String.raw`"Lab \u2192 boat.dev"`], ["a.ts", String.raw`["\u2318", "\u00e9", "\u2026"]`], ["a.css", String.raw`.a::after{content:"\258d"}`], ["a.html", "<b>Settings &rarr; Vault</b><b>&amp;</b>"], ["a.ts", String.raw`s.replace(/ \u25be$/, "")`], ["a.rs", String.raw`"\u{203a}"`]]) assert.deepEqual(kinds(f, text), [], text);
  // Said as the sign, on its own line, and the same drawing however it is written.
  const of = (text) => drawingsIn("a.ts", text)[0];
  assert.deepEqual([of(String.raw`1;${"\n"}b("\u203a")`).line, of(String.raw`b("\u203a")`).sig.slice(0, 1)], [2, "›"]);
  assert.equal(of(String.raw`b("\u203a")`).hash, of('b("›")').hash);
});

test("an SVG part is found when its name is worked out as it runs", () => {
  assert.deepEqual(kinds("a.ts", "document.createElementNS(NS, tag)"), ["element"]);
  assert.deepEqual(kinds("a.ts", "document.createElementNS(NS, 'path')"), ["element"]);
  assert.deepEqual(kinds("a.ts", 'document.createElementNS(NS, "use"); document.createElementNS("http://www.w3.org/1999/xhtml", tag); document.createElementNS(NS, "style");'), []);
});

test("an <svg> let in as the sprite's own <use> is held to it", () => {
  const e = [{ file: "a.tsx", kind: "svg", draws: "use", why: "Reads the sprite" }], at = (inside) => sortOut(drawingsIn("a.tsx", `<svg class="x">${inside}</svg>`), e);
  for (const ok of ['<use href="#i-x" />', "\n  <use href={`#${p.i}`} />\n", '<use href="#i-x"></use>']) assert.deepEqual([at(ok).escaped.length, at(ok).wrong], [0, []], ok);
  for (const bad of ['<use href="#i-x" /><path d="M1 1h4"/>', '<rect width="4" height="4"/>', "{body}"]) assert.match(at(bad).wrong[0], /draws nothing of its own, and does on line 1/, bad);
  assert.match(sortOut(drawingsIn("a.tsx", '<svg innerHTML={d}><use href="#i-x" /></svg>'), e).wrong[0], /does on line 1/);
  assert.match(sortOut(drawingsIn("a.ts", "createElementNS(NS, tag)"), [{ file: "a.ts", kind: "element", draws: "use", why: "" + "x" }]).wrong[0], /does on line 1/);
  assert.match(sortOut(drawingsIn("a.tsx", "<svg/>"), [{ ...e[0], draws: "none" }]).wrong[0], /is "use" or is left out/);
});

test("a hallmark's name is read wherever an icon is asked for, and an alignment's never", () => {
  for (const t of ['<Ic i="h-hvie" />', '<Row icon="h-hvie" />', '{ tab: "a", icon: "h-hvie" }', 'const AREA_ICON = {\n  vault: "h-hvie",\n};', 'const M = {\n  a: "i-gear",\n  b: "h-hvie",\n};', 'icon={failed() ? "i-warn" : "h-hvie"}', 'href="#h-hvie"']) assert.ok(namesIn(t).includes("h-hvie"), t);
  for (const t of ['case "h-left":', '| "h-center"', '{ id: "h-right", label: "Right", radio: "h" }']) assert.deepEqual(namesIn(t), [], t);
});

test("words, charts and comments are no drawings, and a MIME type does not open a comment", () => {
  assert.deepEqual(kinds("a.tsx", '// an <svg> of its own\n/* <svg viewBox="0 0 1 1"/> */\nconst a = "Meet me 2 4 you", m = "m365", n = "M 12", b = `M${x} ${y}h4`, c = `<rect x="${x}"/>`;'), []);
  assert.deepEqual(kinds("a.tsx", 'const ok = "image/*";\nconst A = <svg class="new"/>;\nconst z = "*/";'), ["svg"]);
  assert.equal(uncommented("a /* b\nc */ d", ".ts"), "a     \n     d");
});

test("the list of what may stay outside is exact: more, fewer, gone or unexplained all fail", () => {
  const d = (file, sig, kind = "svg") => ({ file, kind, sig });
  const at = [d("a.tsx", 'class="chart"'), d("a.tsx", 'class="new"'), d("marks.ts", "M1", "shape"), d("marks.ts", "M2", "shape")];
  const e = [{ file: "a.tsx", match: "chart", why: "Chart" }, { file: "marks.ts", why: "Marks" }];
  assert.deepEqual([sortOut(at, e).escaped.map((x) => x.sig), sortOut(at, e).wrong], [['class="new"'], []]);
  // A second drawing under one entry: neither is covered, for which is new cannot be told.
  assert.equal(sortOut(at, [{ file: "a.tsx", kind: "svg", why: "Chart" }, e[1]]).escaped.length, 2);
  assert.match(sortOut(at, [{ file: "a.tsx", kind: "svg", n: 3, why: "Chart" }, e[1]]).wrong[0], /2 drawings, 3 counted: lower its count/);
  assert.match(sortOut(at, [...e, { file: "gone.tsx", why: "Chart" }]).wrong[0], /is not there now/);
  assert.match(sortOut(at, [{ file: "a.tsx", match: "chart" }, e[1]]).wrong[0], /says no why/);
  // A whole file that says its count is held to it.
  const whole = (n) => sortOut(at, [{ file: "a.tsx", kind: "svg", n: 2, why: "Chart" }, { file: "marks.ts", n, why: "Marks" }]).wrong;
  assert.deepEqual(whole(2), []);
  assert.match(whole(1)[0], /marks\.ts: 2 drawings, 1 allowed/);
  assert.match(whole(3)[0], /lower its count/);
});

test("--check-coverage passes a clean app, and fails on each way out of the system", () => {
  const w = world(), cover = () => w.tool("audit-icons.mjs", "--check-coverage");
  assert.equal(cover().code, 0, cover().out);
  const escapes = (p, text, why) => {
    const had = readFileSync(join(w.root, p), "utf8");
    w.put(p, text(had));
    const { code, out } = cover();
    assert.equal(code, 1, `${why}\n${out}`);
    assert.match(out, why);
    w.put(p, had);
  };
  const SPRITE = "pill/client/app/src/design/sprite.svg", PAGE = "pill/client/app/src/page.tsx";
  escapes(SPRITE, (s) => s.replace("</defs>", '<symbol id="i-rogue" viewBox="0 0 24 24"><path d="M4 4h9"/></symbol></defs>'), /Symbols no master draws \(1\)\n {2}i-rogue/);
  escapes(SPRITE, (s) => s.replace("</defs>", '<symbol id="h-rogue" viewBox="0 0 48 48"><path d="M4 4h9"/></symbol></defs>'), /h-rogue/);
  escapes(SPRITE, (s) => s.replace("</defs>", '<symbol viewBox="0 0 24 24" id="i-sly"><path d="M4 4h9"/></symbol></defs>'), /symbols, \d+ read/);
  escapes(SPRITE, (s) => s.replace('x="10" y="10" width="4"', 'x="9" y="10" width="4"'), /drawn otherwise than their master \(1\)\n {2}i-home/);
  escapes(SPRITE, (s) => s.replace(/<symbol id="i-bell"[\s\S]*?<\/symbol>/, ""), /Masters whose symbol is not in the sprite \(1\)\n {2}i-bell/);
  escapes(PAGE, () => 'export const P = () => <Ic i="i-hmoe" />;', /Names the sprite does not have \(1\)\n {2}i-hmoe {2}page\.tsx/);
  escapes(PAGE, () => 'export const P = () => <Ic i="h-hvie" />;', /h-hvie/);
  escapes(PAGE, () => 'const AREA_ICON = { vault: "h-vualt" };', /h-vualt {2}page\.tsx/);
  // Another's mark is let in by its id and its drawing, never by how its name begins.
  escapes(SPRITE, (s) => s.replace("</defs>", '<symbol id="pg-rogue" viewBox="0 0 24 24"><path d="M4 4h9"/></symbol></defs>'), /Symbols no master draws \(1\)\n {2}pg-rogue/);
  escapes(SPRITE, (s) => s.replace('d="M1 1h4"', 'd="M1 1h5"'), /foreign-symbols\.json \(1\)\n {2}ph-cat: drawn otherwise/);
  escapes(SPRITE, (s) => s.replace(/<symbol id="ph-cat"[\s\S]*?<\/symbol>/, ""), /ph-cat: is not in the sprite now/);
  escapes(PAGE, (s) => `${s}const X = <svg viewBox="0 0 24 24"><path d="M1 1h1"/></svg>;`, /Drawings outside the sprite \(1\)\n {2}pill\/client\/app\/src\/page\.tsx:2 {2}svg/);
  escapes("pill/client/app/src/ui.tsx", (s) => s + s.replace("Ic", "Ic2"), /2 drawings, 1 allowed/);
  w.put("pill/client/app/src/new.css", ".a{mask:url(\"data:image/svg+xml,%3Csvg/%3E\")}");
  assert.match(cover().out, /new\.css:1 {2}css/);
  rmSync(join(w.app, "new.css"));
  w.put("pill/client/app/src/new.svg", "<svg/>");
  assert.match(cover().out, /new\.svg:1 {2}file/);
  rmSync(join(w.app, "new.svg"));
  // The Views the hub ships are read as the app is.
  w.put("pill/crates/hub/stock_views/ops/board/index.html", "<style>.c::after{border:solid;border-width:0 1px 1px 0;transform:rotate(45deg)}</style>");
  assert.match(cover().out, /stock_views\/ops\/board\/index\.html:1 {2}arrow/);
  rmSync(join(w.root, "pill/crates"), { recursive: true });
  // An alignment's name is no icon's, and a copy of a mastered symbol stands while it is one.
  const home = /<symbol id="i-home"[\s\S]*?<\/symbol>/.exec(w.sprite())[0];
  w.put(PAGE, `const a = "h-left";\nconst COPY = \`${home}\`;`);
  assert.equal(cover().code, 0, cover().out);
  w.put(PAGE, `const COPY = \`${home.replace('rx="2"', 'rx="1"')}\`;`);
  assert.match(cover().out, /page\.tsx:1 {2}symbol {2}i-home/);
});

test("--diff-baseline says what is new or changed since, and which of it wants a master", () => {
  const w = world(), base = join(w.root, "icons.json"), diff = () => w.tool("audit-icons.mjs", "--diff-baseline", base);
  assert.equal(w.tool("audit-icons.mjs", "--json", base).code, 0);
  assert.deepEqual([diff().code, /0 new, 0 changed since the baseline; nothing to settle/.test(diff().out)], [0, true], diff().out);
  // Moved down its file, or to another, a drawing is the same drawing.
  w.put("pill/client/app/src/ui.tsx", `\n\n${readFileSync(join(w.app, "ui.tsx"), "utf8")}`);
  assert.match(diff().out, /0 new, 0 changed/);

  w.put("pill/client/app/src/design/sprite.svg", w.sprite().replace("</defs>", '<symbol id="i-rogue" viewBox="0 0 24 24"><path d="M4 4h9"/></symbol></defs>').replace('x="10" y="10" width="4"', 'x="9" y="10" width="4"').replace(/<symbol id="i-bell"[\s\S]*?<\/symbol>/, ""));
  w.put("pill/client/app/src/page.tsx", 'export const P = () => <><Ic i="i-rogue" /><svg class="mine"><path d="M1 1h1"/></svg></>;');
  const { code, out } = diff();
  assert.equal(code, 1);
  assert.match(out, /New symbols \(1\)\n {2}i-rogue {2}NEEDS A MASTER {2}\(page\.tsx\)/);
  assert.match(out, /Changed symbols \(1\)\n {2}i-home {2}ui\/home\.svg takes its place: LOOK AGAIN/);
  assert.match(out, /Symbols gone \(1\)\n {2}i-bell/);
  assert.match(out, /New drawings outside the sprite \(1\)\n {2}pill\/client\/app\/src\/page\.tsx:1 {2}svg .* NEEDS A MASTER/);
  assert.match(out, /2 new, 1 changed since the baseline; 3 to settle/);

  const old = JSON.parse(readFileSync(base, "utf8"));
  delete old.drawings;
  writeFileSync(base, JSON.stringify(old));
  assert.match(diff().out, /written before drawings were recorded/);
});

test("the tools run by themselves without `import.meta.main`, which Node 22 has not", () => {
  for (const f of readdirSync(join(HOME, "tools"))) assert.doesNotMatch(readFileSync(join(HOME, "tools", f), "utf8").replace(/\/\/.*|`import\.meta\.main`/g, ""), /import\.meta\.main(?!`)/, f);
  for (const f of ["check-icons.mjs", "build.mjs"]) assert.notEqual(run(f, "--check").out, "", `${f} does its work`);
});

test("nothing drawn on demand is kept beside the masters, and the baseline names this repository alone", () => {
  for (const f of readdirSync(HOME, { recursive: true })) if (!String(f).startsWith("proofs")) assert.doesNotMatch(String(f), /\.(?:png|jpe?g|webp|gif)$/i, String(f));
  const { files, site } = JSON.parse(readFileSync(join(HOME, "inventory/icons.json"), "utf8"));
  assert.equal(site, undefined);
  for (const [k, v] of Object.entries(files)) for (const f of v) assert.match(f, /^(?:assets|pill)\//, `${k}: ${f}`);
});

test("the inventory's baseline is one the diff can read, and the list of what may stay outside is exact today", () => {
  const was = JSON.parse(readFileSync(join(HOME, "inventory/icons.json"), "utf8"));
  assert.ok(was.head.commit && was.sprite.every((s) => s.hash) && was.drawings.every((d) => d.hash));
  const { out } = run("audit-icons.mjs", "--check-coverage", "--root", ROOT);
  assert.doesNotMatch(out, /inventory\/outside-sprite\.json/, "each entry covers what it counts, no more and no fewer");
});
