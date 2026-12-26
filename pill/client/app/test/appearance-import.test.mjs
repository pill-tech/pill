// A theme as a file (src/appearance/importExport.ts): Pill's own JSON out and in with nothing lost, a VS Code color theme
// read as VS Code reads it, and nothing a file says ever leaving as anything but `#RRGGBB`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { APP, load, random, randomHex } from "./appearance-lib.mjs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const I = await load("appearance/importExport.ts");
const P = await load("appearance/palettes.ts");
const S = await load("appearance/prefs.ts");
const { isHex } = await load("appearance/color.ts");

const DARK = { ground: "#2E3440", panel: "#3B4252", control: "#454E60", text: "#E6ECF7", text_muted: "#BEC5D3", syntax: { key: "#A7C8E9" } };
const LIGHT = { ground: "#ECEFF4", panel: "#E0E4EB", control: "#ECEFF4", text: "#2E3440", text_muted: "#4C566A" };
const NORD = { name: "Nord copy", base: "nord", dark: DARK, light: LIGHT };
/** Every string a theme holds, but its name and base. */
const colors = (t) => ["dark", "light"].flatMap((k) => [...Object.entries(t[k]).filter(([f]) => f !== "syntax").map(([, v]) => v), ...Object.values(t[k].syntax ?? {})]);

test("Pill's file: out and in again with no change, only what the theme says written", () => {
  const text = I.exportTheme(NORD);
  assert.deepEqual(JSON.parse(text), { format: "pill-theme", version: 1, ...NORD });
  const got = I.importTheme(text);
  assert.ok(got.ok);
  assert.equal(got.from, "pill");
  assert.deepEqual(got.original, NORD);
  assert.equal(I.exportTheme(got.original), text);
  assert.equal(I.exportName("Nord/copy"), "Nord-copy.pill-theme.json");
  const rnd = random(1);
  for (let i = 0; i < 200; i++) {
    const half = () => ({ ground: randomHex(rnd), panel: randomHex(rnd), control: randomHex(rnd), text: randomHex(rnd), text_muted: randomHex(rnd), ...(rnd() < 0.5 ? { fault: randomHex(rnd), syntax: { added: randomHex(rnd) } } : {}) });
    const t = { name: `T ${i}`, dark: half(), light: half() };
    const back = I.importTheme(I.exportTheme(t));
    assert.deepEqual(back.original, t);
    // What is added is the fixed one: exported and read again it stays as it is.
    const again = I.importTheme(I.exportTheme(back.fixed));
    assert.deepEqual([again.fixed, again.adjusted], [back.fixed, 0]);
  }
});

test("Pill's file: a newer one, one with a color missing, and one that is no theme are refused", () => {
  const with_ = (o) => I.importTheme(JSON.stringify({ ...JSON.parse(I.exportTheme(NORD)), ...o }));
  assert.deepEqual(with_({ version: 2 }), { ok: false, why: "Made by a newer Pill" });
  assert.equal(with_({ version: "1" }).why, "Not a theme file");
  assert.equal(with_({ dark: { ...DARK, text: undefined } }).why, "Not a theme file");
  assert.equal(with_({ light: null }).why, "Not a theme file");
  assert.ok(with_({ extra: 1, dark: { ...DARK, sparkle: "x" } }).ok, "a key not known is passed over");
  assert.equal(with_({ base: "unknown" }).original.base, undefined);
  for (const text of ["", "[]", "null", "7", '"x"', "{}", "{", "not json", '{"name":"x"}']) assert.equal(I.importTheme(text).why, "Not a theme file", text);
  assert.equal(I.importTheme(" ".repeat(I.IMPORT_MOST + 1)).why, "Too large, 1 MB at most");
  assert.equal(I.importTheme(`"${"é".repeat(I.IMPORT_MOST / 2 + 8)}"`).why, "Too large, 1 MB at most", "bytes, not characters");
});

const EVIL = ["red", "#12345", "#1234567", "#GGGGGG", "url(https://x.example/a)", "#121311;}body{background:url(//x.example)", "#121311\n", " #121311", "var(--x)", "rgb(0 0 0)", "expression(alert(1))", "</style><script>", "#12131１", 0x121311, {}, [], ["#121311"], true];

test("no value but a color ever comes out: a Pill file with any other is refused, a VS Code one passes it over", () => {
  for (const bad of EVIL) {
    for (const [at, dark] of [["ground", { ...DARK, ground: bad }], ["fault", { ...DARK, fault: bad }], ["syntax", { ...DARK, syntax: { key: bad } }]]) {
      assert.equal(I.importTheme(JSON.stringify({ format: "pill-theme", version: 1, name: "x", dark, light: LIGHT })).ok, false, `${at}: ${JSON.stringify(bad)}`);
    }
    const got = I.importTheme(JSON.stringify({ type: "dark", colors: { "editor.background": "#101010", "editor.foreground": bad, "panel.border": bad, "sideBar.background": bad }, tokenColors: [{ scope: "string", settings: { foreground: bad } }] }));
    assert.ok(got.ok);
    for (const t of [got.original, got.fixed]) for (const c of colors(t)) assert.ok(isHex(c), JSON.stringify(c));
    assert.equal(I.importTheme(JSON.stringify({ colors: { "editor.background": bad } })).ok, false);
  }
});

test("a file cannot reach what is not its own, nor name itself anything but one plain line", () => {
  const text = `{"format":"pill-theme","version":1,"name":"\\u202eevil\\n\\u0000 <b>name</b> ${"x".repeat(80)}","__proto__":{"polluted":1},"constructor":{"prototype":{"polluted":1}},"dark":${JSON.stringify(DARK)},"light":${JSON.stringify(LIGHT)}}`;
  const got = I.importTheme(text);
  assert.ok(got.ok);
  assert.equal({}.polluted, undefined);
  assert.deepEqual(Object.keys(got.original).sort(), ["dark", "light", "name"]);
  assert.doesNotMatch(got.original.name, /[\u0000-\u001f\u202e]/);
  assert.ok([...got.original.name].length <= 48);
  assert.equal(I.importTheme('{"format":"pill-theme","version":1,"dark":{"__proto__":{"ground":"#000000"}},"light":{}}').ok, false, "no inherited color");
});

test("JSON as VS Code writes it: comments and trailing commas out, what stands in a string kept", () => {
  assert.deepEqual(JSON.parse(I.plainJson('\ufeff{ // a\n "a": "// not, a /* comment */ ,]", /* b, */ "c": [1, 2, ], "d": "\\"," , }')), { a: "// not, a /* comment */ ,]", c: [1, 2], d: '",' });
  const began = performance.now();
  I.plainJson(`{"a":[${"1,".repeat(200_000)}]}`);
  I.plainJson("/*".repeat(200_000));
  assert.ok(performance.now() - began < 5000, "a long file is read in one pass");
});

test("a file near the limit made of brackets is read in one pass as well", () => {
  const timed = (text) => {
    const began = performance.now();
    const out = I.plainJson(text);
    return { out, ms: performance.now() - began };
  };
  const deep = "[".repeat(128 * 1024) + "]".repeat(128 * 1024);
  const commas = `[${"[ , ] ,\n".repeat(32 * 1024)}]`;
  for (const [text, want] of [[deep, deep], [commas, null]]) {
    assert.equal(text.length >= 256 * 1024, true);
    const { out, ms } = timed(text);
    if (want !== null) assert.equal(out, want);
    else assert.equal(JSON.parse(out).length, 32 * 1024, "each comma with nothing after it is out");
    assert.ok(ms < 1000, `${text.length} characters took ${Math.round(ms)} ms`);
  }
  const began = performance.now();
  assert.equal(I.importTheme("[".repeat(I.IMPORT_MOST / 2) + "]".repeat(I.IMPORT_MOST / 2)).ok, false);
  assert.ok(performance.now() - began < 5000);
});

test("a theme with a base of its own is checked and fixed as it is drawn: over that base", () => {
  const core = { ground: "#F6F8FA", panel: "#D0D7DE", control: "#FFFFFF", text: "#1F2328", text_muted: "#3A4048" };
  const seen = new Set();
  for (const p of P.PALETTES) {
    const t = { name: "x", base: p.id, dark: I.presetAsCustom(p.id, "dark"), light: core };
    const got = I.importTheme(I.exportTheme(t));
    assert.equal(got.ok, true);
    const drawn = P.paletteOfCustom({ id: "x", ...got.fixed });
    for (const shade of ["dark", "light"]) for (const r of P.contrastRows(drawn[shade])) assert.ok(r.least >= 4.5, `${p.id} ${shade} ${r.token} ${r.least.toFixed(2)}`);
    assert.deepEqual(I.lowColors(got.fixed), { dark: 0, light: 0 }, p.id);
    seen.add(JSON.stringify(got.fixed.light));
  }
  assert.ok(seen.size > 1, "the same half is fixed otherwise over another base");
});

test("a scope takes an exact rule, then the longest prefix, and among equals the last; an alpha is laid over the ground", () => {
  const got = I.importTheme(
    JSON.stringify({
      type: "dark",
      colors: { "editor.background": "#000", "editor.foreground": "#FFFFFF80", "gitDecoration.addedResourceForeground": "#0f0f" },
      tokenColors: [
        { scope: "string", settings: { foreground: "#111111" } },
        { scope: ["string", "constant"], settings: { foreground: "#222222" } },
        { scope: "constant.numeric", settings: { foreground: "#333333" } },
        { scope: "source.js string", settings: { foreground: "#444444" } },
        { scope: "keyword, storage", settings: { foreground: "#555555" } },
        { scope: "keyword", settings: { fontStyle: "bold" } },
      ],
    }),
  );
  const { dark } = got.original;
  assert.deepEqual([dark.ground, dark.text, dark.syntax.string, dark.syntax.number, dark.syntax.key, dark.syntax.added], ["#000000", "#808080", "#222222", "#333333", "#555555", "#00FF00"]);
  assert.equal(got.filled, "light");
  assert.deepEqual([got.original.light.ground, got.original.light.text], [P.PILL.light.ground, P.PILL.light.text], "the mode it has not is Pill Default's");
});

test("a theme that leaves its ground to another file says so", () => {
  assert.deepEqual(I.importTheme('{"include":"./dark_vs.json","tokenColors":[]}'), { ok: false, why: "Needs its base theme" });
});

const REAL = { dracula: ["dark", "#282A36", "#FF79C6"], "one-light": ["light", "#FAFAFA", "#A626A4"], nord: ["dark", "#2E3440", "#81A1C1"], "github-dark": ["dark", "#24292E", "#F97583"], "tokyo-night": ["dark", "#1A1B26", "#BB9AF7"], "solarized-light": ["light", "#FDF6E3", "#859900"], "gruvbox-dark-medium": ["dark", "#282828", "#FB4934"], "catppuccin-latte": ["light", "#EFF1F5", "#8839EF"], "rose-pine": ["dark", "#191724", "#31748F"] };

test("real VS Code themes: their own ground and keywords, every color readable once added, the same after a round trip", async () => {
  for (const [name, [shade, ground, key]] of Object.entries(REAL)) {
    const theme = (await import(pathToFileURL(resolve(APP, `node_modules/@shikijs/themes/dist/${name}.mjs`)).href)).default;
    const got = I.importTheme(JSON.stringify(theme));
    assert.ok(got.ok, name);
    assert.deepEqual([got.from, got.filled], ["vscode", shade === "dark" ? "light" : "dark"], name);
    assert.deepEqual([got.original[shade].ground, got.original[shade].syntax.key], [ground, key], name);
    assert.ok(got.adjusted > 0 && got.adjusted < got.colors, `${name}: ${got.adjusted} of ${got.colors}`);
    const low = P.contrastRows(P.wholeCustom(got.fixed[shade], shade)).filter((r) => r.least < 4.5);
    assert.deepEqual(low, [], name);
    const back = I.importTheme(I.exportTheme(got.fixed));
    assert.deepEqual([back.original, back.adjusted], [got.fixed, 0], name);
    // The hub takes it: every bound of the record's.
    assert.deepEqual(S.cleanTheme({ id: I.themeId(got.fixed.name, []), ...got.fixed })?.dark, got.fixed.dark, name);
  }
});

test("Add Light: a second file's mode into the first's theme", () => {
  const one = (type, bg) => I.importTheme(JSON.stringify({ name: type, type, colors: { "editor.background": bg } }));
  const both = I.addHalf(one("dark", "#101010").fixed, one("light", "#FAFAFA"));
  assert.deepEqual([both.name, both.dark.ground, both.light.ground], ["dark", "#101010", "#FAFAFA"]);
  assert.equal(I.addHalf(both, I.importTheme(I.exportTheme(NORD))), null, "a Pill file has both already");
});

test("a copy's name and a new theme's id are ones no other has", () => {
  assert.equal(I.copyName("Nord", []), "Nord copy");
  assert.equal(I.copyName("Nord", ["Nord copy", "Nord copy 2"]), "Nord copy 3");
  assert.ok([...I.copyName("x".repeat(48), [])].length <= 48);
  assert.equal(I.themeId("Rosé Pine!", []), "rose-pine");
  assert.equal(I.themeId("Rosé Pine!", ["rose-pine"]), "rose-pine-2");
  for (const n of ["", "日本", "-", "x".repeat(90)]) assert.match(I.themeId(n, []), /^[a-z0-9_-]{1,32}$/, n);
});

test("what the hub or this device kept is read as untrusted: a field not known is its default, a bad theme is dropped", () => {
  assert.deepEqual(S.cleanPrefs({ theme: "nord", accent: "#a1b2c3", ui_font: "comic", code_font: "fira_code", reading_font: "same", code_wrap: "yes", terminal_sync: true, later: 1 }), { theme: "nord", accent: "#A1B2C3", code_font: "fira_code" });
  assert.deepEqual(S.cleanPrefs({ theme: "x;}", accent: "url(x)", custom_themes: [{ id: "A B", ...NORD }, { id: "ok", ...NORD }, { id: "ok", ...NORD }, { id: "bad", ...NORD, dark: { ...DARK, text: "red" } }] }), { custom_themes: [{ id: "ok", ...NORD }] });
  // One color that does not read is dropped alone, as the hub drops it: the theme stays, that color worked out again.
  const odd = S.cleanTheme({ id: "odd", ...NORD, dark: { ...DARK, float: "red", fault: "#abcdef", syntax: { key: "url(x)", string: "#112233" } } });
  assert.deepEqual([odd.dark.float, odd.dark.fault, odd.dark.syntax], [undefined, "#ABCDEF", { string: "#112233" }]);
  for (const v of [null, 3, "x", [], undefined]) assert.deepEqual(S.cleanPrefs(v), {});
  const mine = { theme: "custom:ok", custom_themes: [{ id: "ok", ...NORD }] };
  assert.deepEqual(S.patched(mine, { accent: "rose" }), { ...mine, accent: "rose" });
  assert.deepEqual(S.patched(mine, { custom_themes: [] }), {}, "the theme in use deleted: Pill Default");
  assert.deepEqual(S.patched({ accent: "rose", code_wrap: true }, { accent: null, code_wrap: undefined }), { code_wrap: true });
});
