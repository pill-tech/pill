// The Appearance engine with no browser (src/appearance/): what each choice writes on the root, the snapshot the boot
// guard draws the next start from (`public/boot-guard.js`, run here as the page runs it), the two halves of the store
// and the hub it is joined to, and what script reads the sizes for: a turn's height, the turn scrubber, a View's tokens,
// the Terminal's own zoom, a code theme.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import vm from "node:vm";
import { APP, SRC, load } from "./appearance-lib.mjs";

const P = await load("appearance/palettes.ts");
const D = await load("appearance/device.ts");
const A = await load("appearance/apply.ts");
const S = await load("appearance/sheet.ts");
const M = await load("appearance/metrics.ts");
const C = await load("appearance/color.ts");
const { contrast } = C;

/** `@ibm/plex-mono@2.5.0`, `fonts/split/woff2/`: IBM keeps the name "Plex" for its own files, so ours are those. */
const PLEX = [
  "e8993d946649b9d01abb1ed06d574b19d8ea3e66b5c3948602db335c44c18e56",
  "41201b658a328b9d00368215c2f1102770f80b15952ab82631e4006255e6365d",
  "b7acd05041ab65f3b7039e218ddd893065e11a07e85ea85019473152a51b6b7d",
];

const base = { palette: P.PILL, prefs: {}, device: { ...D.DEVICE_DEFAULTS } };
const said = (o) => Object.fromEntries(Object.entries(o).filter(([, v]) => v !== null));

test("at every default nothing is written on the root, no sheet is made and nothing is kept", () => {
  const { attrs, vars } = A.rootOf(base);
  assert.deepEqual([said(attrs), said(vars)], [{}, {}]);
  assert.equal(S.lookOf(P.PILL, null), null);
  assert.equal(A.bootOf(base), null);
  assert.equal(D.keptDevice(D.DEVICE_DEFAULTS), null);
});

test("each choice is one attribute or one number", () => {
  const { attrs, vars } = A.rootOf({ palette: P.presetOf("nord"), prefs: { accent: "rose", ui_font: "inter", reading_font: "newsreader", code_font: "fira_code" }, device: { fontScale: 116, readingScale: 130, codeScale: null, density: "compact", readingWidth: "full", motion: "full" } });
  assert.match(attrs["data-u-look"], /^[a-z0-9]{1,8}$/);
  delete attrs["data-u-look"];
  assert.deepEqual(said(attrs), { "data-u-theme": "nord", "data-u-accent": "", "data-u-font": "inter", "data-u-font-read": "newsreader", "data-u-font-code": "fira_code", "data-u-sized": "", "data-u-density": "compact", "data-u-width": "full", "data-u-motion": "full" });
  assert.deepEqual(said(vars), { "--u-scale": "1.16", "--u-read-scale": "1.3" });
  // An own size of 100% is said: it stays while the text's moves.
  assert.equal(A.rootOf({ ...base, device: { ...base.device, fontScale: 125, codeScale: 100 } }).vars["--u-mono-scale"], "1");
  assert.equal(A.rootOf({ ...base, palette: { ...P.presetOf("nord"), id: "custom:my-secret-name" } }).attrs["data-u-theme"], "custom");
});

test("the attributes the engine writes are the ones the stylesheet reads", () => {
  const css = readFileSync(join(SRC, "appearance/appearance.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const values = (k) => new Set([...css.matchAll(new RegExp(`\\[${k}="([a-z_]+)"\\]`, "g"))].map((m) => m[1]));
  assert.deepEqual([...values("data-u-font")].sort(), ["atkinson", "inter", "system"]);
  assert.deepEqual([...values("data-u-font-read")].sort(), ["atkinson", "instrument_sans", "inter", "newsreader", "system"]);
  assert.deepEqual([...values("data-u-font-code")].sort(), ["fira_code", "ibm_plex_mono", "system_mono"]);
  assert.deepEqual([...values("data-u-density")].sort(), ["comfortable", "compact"]);
  assert.deepEqual([...values("data-u-width")].sort(), ["full", "narrow", "wide"]);
});

test("a palette's sheet holds colors alone, for Dark and for Light, over the page's own rules", () => {
  for (const p of P.PALETTES) {
    for (const accent of [null, "teal", "#FF00FF"]) {
      const css = S.sheetCss(S.lookOf(p, accent));
      if (p.id === "pill" && !accent) {
        assert.equal(css, "");
        continue;
      }
      assert.match(css, /^html\[data-u-look\]\[data-u-look\]:not\(\[data-mode="paper"\]\),[^{]+\{[^{}]*\}html\[data-u-look\]\[data-u-look\]\[data-mode="paper"\],[^{]+\{[^{}]*\}$/);
      for (const m of css.matchAll(/[{;](--[\w-]+):([^;}]+)/g)) assert.ok(S.safeVar(m[1], m[2]), m[0]);
    }
  }
  assert.equal(S.safeVar("--u-ground", "url(x)"), false);
  assert.equal(S.safeVar("--u-ground;x", "#000000"), false);
  // An accent over Pill Default says only what an accent takes.
  assert.deepEqual(Object.keys(S.lookOf(P.PILL, "teal").dark), ["--u-button", "--u-on-button", "--u-caret", "--u-select", "--u-current"]);
  // A name on the agent board reads on every surface of every palette; the hues are design/app.css's own.
  const board = readFileSync(join(SRC, "design/app.css"), "utf8");
  for (const [mode, shade] of [["ink", "dark"], ["paper", "light"]]) {
    assert.ok(board.includes(`.scr[data-mode=${mode}]{${S.NAME_HUES[shade].map((c, i) => `--u${i}:${c}`).join(";")}}`), mode);
    for (const p of P.PALETTES.slice(1)) for (let i = 0; i < 10; i++) for (const bg of ["ground", "panel", "float"]) assert.ok(contrast(S.lookOf(p, null)[shade][`--u${i}`], p[shade][bg]) >= 4.5, `${p.id} ${shade} --u${i} on ${bg}`);
  }
  const code = S.lookOf(P.presetOf("dracula"), null).dark;
  assert.deepEqual([code["--u-key"], code["--u-tint-added"], code["--a1"]], ["#FF93CE", "#374D3A", "#FF7872"]);
});

// ------------------------------------------------------------------------------------------------ the boot guard

const GUARD = readFileSync(join(APP, "public/boot-guard.js"), "utf8");

/** The page as far as the boot guard draws on one. */
function guardPage({ store = {}, search = "", light = false } = {}) {
  const attrs = {};
  const style = {};
  const head = [];
  const meta = { content: "#121311", setAttribute: (k, v) => (meta[k] = v) };
  const el = (tag) => ({ tag });
  const doc = { documentElement: { setAttribute: (k, v) => (attrs[k] = v), style: { setProperty: (k, v) => (style[k] = v) } }, head: { append: (x) => head.push(x) }, createElement: el, querySelector: () => meta, getElementById: () => null };
  const window = { addEventListener() {}, removeEventListener() {}, matchMedia: () => ({ matches: light }) };
  const ctx = { document: doc, window, localStorage: { getItem: (k) => store[k] ?? null }, location: { search, protocol: "https:", host: "x", href: "https://x/" }, URLSearchParams, URL, console };
  vm.runInNewContext(GUARD, ctx);
  return { attrs, style, head, meta, armed: typeof window.__pillBootGuard?.off === "function" };
}

test("boot: the first paint is the mode kept and the same attributes, sizes and sheet the app then draws", () => {
  const drawn = { palette: P.presetOf("tokyo-night"), prefs: { accent: "amber", ui_font: "inter" }, device: { ...D.DEVICE_DEFAULTS, fontScale: 125, density: "comfortable", motion: "reduced" } };
  const { attrs, vars } = A.rootOf(drawn);
  const page = guardPage({ store: { "pill.theme": "light", [A.BOOT_KEY]: A.bootOf(drawn) } });
  assert.deepEqual({ ...page.attrs }, { "data-mode": "paper", ...said(attrs) });
  assert.deepEqual({ ...page.style }, said(vars));
  const sheet = page.head.find((x) => x.tag === "style");
  assert.equal(sheet.id, S.SHEET_ID);
  assert.equal(sheet.textContent, S.sheetCss(S.lookOf(drawn.palette, "amber")), "byte for byte, so the app finds nothing to change");
  assert.equal(page.meta.content, "#E1E2E7", "the title bar in the palette's own ground");
  const font = page.head.find((x) => x.tag === "link");
  assert.deepEqual([font.rel, font.as, font.href, font.crossOrigin], ["preload", "font", "/fonts/Inter-latin.woff2", "anonymous"]);
  assert.ok(existsSync(join(APP, "public", font.href)));
  assert.ok(page.armed, "the guard under it still stands");
});

test("boot: with nothing kept only the mode is said; the address, the choice and the device as theme.ts reads them", () => {
  const none = guardPage();
  assert.deepEqual([{ ...none.attrs }, { ...none.style }, none.head.length, none.meta.content], [{ "data-mode": "ink" }, {}, 0, "#121311"]);
  assert.equal(guardPage({ store: { "pill.theme": "system" }, light: true }).attrs["data-mode"], "paper");
  assert.equal(guardPage({ store: { "pill.theme": "system" } }).attrs["data-mode"], "ink");
  assert.equal(guardPage({ store: { "pill.theme": "dark" }, light: true }).attrs["data-mode"], "ink");
  assert.equal(guardPage({ search: "?mode=paper", store: { "pill.theme": "dark" } }).attrs["data-mode"], "paper");
  assert.equal(guardPage({ store: { "pill.theme": "light" } }).meta.content, "#f4f4f1");
});

test("boot: a typeface no file is named for asks for none, a name every object has with it", () => {
  for (const name of ["constructor", "tostring", "__proto__", "valueof", "system"]) {
    const page = guardPage({ store: { [A.BOOT_KEY]: JSON.stringify({ v: 1, attrs: { "data-u-font": name } }).replace("tostring", "toString") } });
    assert.deepEqual(page.head, [], name);
    assert.ok(page.armed);
  }
});

test("boot: a snapshot tampered with writes nothing but colors, and one that does not read never stops the app", () => {
  const evil = { v: 1, attrs: { "data-u-theme": 'x"]{}', onload: "alert(1)", "data-u-font": "../../x", "data-mode": "paper" }, vars: { "--u-scale": "1;color:red", "--u-read-scale": "99", background: "url(x)" }, look: { dark: { "--u-ground": "#000000}body{background:url(//x.example)", "--u-text": "#FFFFFF", "x}y": "#000000" }, light: "}" } };
  const page = guardPage({ store: { [A.BOOT_KEY]: JSON.stringify(evil) } });
  assert.deepEqual([{ ...page.attrs }, { ...page.style }], [{ "data-mode": "ink" }, {}]);
  assert.match(page.head[0].textContent, /^[^{]+\{--u-text:#FFFFFF\}[^{]+\{\}$/);
  for (const bad of ["{", "null", "7", "[]", '{"v":2,"attrs":{"data-u-theme":"nord"}}', '{"v":1,"look":7}', '{"v":1,"attrs":null,"look":{"dark":null}}']) {
    const p = guardPage({ store: { [A.BOOT_KEY]: bad } });
    assert.ok(p.armed, bad);
    assert.deepEqual({ ...p.attrs }, { "data-mode": "ink" }, bad);
  }
});

// ------------------------------------------------------------------------------------------------ sizes

test("this device's choices: any value reads as one offered, and only what is not a default is kept", () => {
  assert.deepEqual(D.readDevice("{"), D.DEVICE_DEFAULTS);
  assert.deepEqual(D.cleanDevice({ fontScale: 110, readingScale: "big", codeScale: 1e9, density: "tiny", readingWidth: "wide", motion: 1 }), { fontScale: 108, readingScale: null, codeScale: 135, density: "default", readingWidth: "wide", motion: "system" });
  assert.equal(D.keptDevice({ ...D.DEVICE_DEFAULTS, readingWidth: "wide" }), '{"readingWidth":"wide"}');
  assert.deepEqual([D.stepText(100, 1), D.stepText(100, -1), D.stepText(125, 1), D.stepText(85, -1), D.stepText(116, 0)], [108, 92, 125, 85, 100]);
});

test("Cmd +, − and 0 (Ctrl off Apple) step the text; a Terminal's, a browser tab's and other chords are left alone", async () => {
  const K = await load("appearance/keys.ts");
  const press = (key, o = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, ...o });
  assert.deepEqual(["+", "=", "-", "_", "0", "1"].map((k) => K.zoomOf(press(k, { metaKey: true }), true)), [1, 1, -1, -1, 0, null]);
  assert.equal(K.zoomOf(press("+", { ctrlKey: true }), true), null);
  assert.equal(K.zoomOf(press("+", { ctrlKey: true }), false), 1);
  assert.equal(K.zoomOf(press("+"), true), null);
  assert.equal(K.zoomOf(press("-", { metaKey: true, altKey: true }), true), null);
  let on;
  let offered = true;
  let at = null;
  let now = 116;
  const log = [];
  const stop = K.installTextKeys({ addEventListener: (_k, f) => (on = f), removeEventListener: () => (on = null) }, () => at, true, { offered: () => offered, now: () => now, set: (n) => (log.push(n), (now = n)), say: (n) => log.push(`${n}%`) });
  const key = (k) => {
    let kept = true;
    on({ ...press(k, { metaKey: true }), preventDefault: () => (kept = false) });
    return kept;
  };
  assert.equal(key("+"), false);
  assert.equal(key("+"), false, "at the end the page's own zoom stays put too");
  assert.deepEqual(log.splice(0), [125, "125%", "125%"]);
  at = { closest: (s) => (s.includes(".xterm") ? {} : null) };
  assert.equal(key("-"), true, "the Terminal has the keyboard");
  at = null;
  offered = false;
  assert.equal(key("-"), true, "a hub that does not offer it, or a browser tab");
  assert.deepEqual(log, []);
  stop();
  assert.equal(on, null);
});

test("a turn's height before it is drawn grows with the size it is read at, and is worked out again for it", async () => {
  const H = await load("thread/turnHeight.ts");
  const words = "word ".repeat(300);
  const turn = { kind: "ag", key: "t", blocks: [{ kind: "text", key: "x", text: `${words}\n\n\`\`\`\n${"code\n".repeat(20)}\`\`\``, open: true }] };
  const guess = H.turnEstimator();
  const at = (d) => (M.setMetrics({ ...D.DEVICE_DEFAULTS, ...d }), guess(turn, 800));
  const plain = at({});
  assert.equal(guess(turn, 800), plain);
  const large = at({ fontScale: 125 });
  assert.ok(large > plain * 1.3 && large < plain * 1.75, `${plain} to ${large}`);
  assert.ok(at({ readingScale: 130 }) > plain, "what is read alone");
  assert.ok(at({ codeScale: 135 }) > plain, "code alone");
  assert.ok(at({ fontScale: 85 }) < plain);
  assert.equal(at({ density: "comfortable" }) - plain, 8, "28px between two turns, not 20");
  const me = { kind: "me", key: "m", text: words, files: [] };
  const mine = (d) => (M.setMetrics({ ...D.DEVICE_DEFAULTS, ...d }), H.turnHeight(me, 1400));
  assert.ok(mine({ readingWidth: "narrow" }) > mine({}) && mine({ readingWidth: "full" }) < mine({}), "a bubble as wide as the reading width lets it be");
  assert.equal(at({}), plain, "back at the default, the same as ever");
});

test("the turn scrubber and the Tile stand clear of the words at every reading width", async () => {
  const R = await load("thread/turnScrubberModel.ts");
  const U = await load("thread/cua.ts");
  const set = (readingWidth) => M.setMetrics({ ...D.DEVICE_DEFAULTS, readingWidth });
  const shown = (width, coarse) => R.railShown({ phone: false, covered: false, width, coarse, landmarks: 5 });
  set("default");
  assert.deepEqual([shown(880, false), shown(879, false), shown(896, true), shown(895, true)], [true, false, true, false], "as it was");
  assert.deepEqual([R.gutterOf(1400), R.railEnd(1400, 28), U.formFor({ pane: 1264, coarse: false, phone: false }), U.formFor({ pane: 1263, coarse: false, phone: false })], [316, 16, "tile", "wide"]);
  for (const choice of ["narrow", "default", "wide", "full"]) {
    set(choice);
    for (const coarse of [false, true]) {
      const size = R.RAIL_SIZE[coarse ? "coarse" : "fine"].w;
      for (let width = 600; width <= 2600; width += 7) {
        if (!shown(width, coarse)) continue;
        const words = (width - D.columnOf(choice, width, coarse)) / 2;
        assert.ok(R.railEnd(width, size, coarse) + size <= words, `${choice} ${coarse ? "finger" : "mouse"} ${width}: the rail ends ${R.railEnd(width, size, coarse) + size} in, the words ${words}`);
      }
    }
  }
  set("wide");
  assert.equal(U.formFor({ pane: 1400, coarse: false, phone: false }), "wide");
  assert.equal(U.formFor({ pane: 1460, coarse: false, phone: false }), "tile");
  set("full");
  assert.equal(U.formFor({ pane: 2600, coarse: false, phone: false }), "wide", "no gutter for a Tile");
  set("default");
});

// ------------------------------------------------------------------------------------------------ the parts that follow

test("Terminal: every color a program prints reads on its ground in all twelve, Pill Default's the ones it always had", async () => {
  const T = await load("terminal/theme.ts");
  for (const p of P.PALETTES) {
    for (const mode of ["ink", "paper"]) {
      for (const back of [false, true]) {
        const t = T.termColors(mode, back, p);
        const need = p.id === "high-contrast" ? 7 : 4.5;
        for (const k of T.TEXT_COLORS) assert.ok(contrast(t[k], t.background) >= need, `${p.id} ${mode}${back ? " back" : ""} ${k} ${contrast(t[k], t.background).toFixed(2)}`);
      }
    }
  }
  const was = { black: "#2A2B27", red: "#EB5A78", green: "#3DB06C", yellow: "#D9C77A", blue: "#7FAEDB", magenta: "#B584AA", cyan: "#86C7C0", white: "#D6D8CF", brightBlack: "#9FA197", brightRed: "#EE889C", brightGreen: "#8FCB9E", brightYellow: "#E1D59E", brightBlue: "#9CC0E4", brightMagenta: "#C8A6BF", brightCyan: "#A7D5CF", brightWhite: "#F4F4F1" };
  const now = T.termColors("ink");
  assert.deepEqual(Object.fromEntries(Object.keys(was).map((k) => [k, now[k]])), was);
  assert.deepEqual([T.termColors("paper").black, T.termColors("paper").green, T.termColors("paper").brightWhite], ["#2A2B27", "#196236", "#33352F"]);
});

test("Terminal: a zoom of its own stays; without one it follows the code size", async () => {
  const T = await load("terminal/theme.ts");
  const store = new Map();
  globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) };
  try {
    assert.equal(T.keptFontPct(), null);
    store.set("pill.terminal.font", "100");
    assert.equal(T.keptFontPct(), null, "a plain 100, as every Terminal kept it, is no zoom");
    store.set("pill.terminal.font", "160");
    assert.equal(T.keptFontPct(), 160, "above the code size's own range, and still 160");
    T.keepFontPct(null, 116);
    assert.equal(store.size, 0);
    T.keepFontPct(100, 125);
    assert.equal(T.keptFontPct(), 100, "100 chosen while code is 125 is a choice");
    T.keepFontPct(100, 100);
    assert.equal(T.keptFontPct(), null);
    assert.deepEqual([T.fontStep(116, 1), T.fontStep(116, -1), T.fontStep(125, 1), T.fontStep(135, -1)], [125, 110, 140, 125]);
  } finally {
    delete globalThis.localStorage;
  }
});

test("a View is told the palette, the accent's wash and the text size; at the defaults, what it always was", async () => {
  const V = await load("sidebar-pages/tokens.ts");
  const s = { mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 0 };
  assert.deepEqual(V.tokensFor({ ...s, palette: P.PILL, accent: null, scale: 1 }), V.tokensFor(s));
  assert.deepEqual(V.tokensFor(s)["--u-ok"], "#2E9E5B");
  const g = P.presetOf("gruvbox");
  const t = V.tokensFor({ ...s, palette: g, accent: P.accentOn("teal", g.dark, "dark"), scale: 1.25 });
  assert.deepEqual([t["--u-ground"], t["--u-ok"], t["--u-select"], t["--u-fs"], t["--u-fs-input"]], ["#282828", g.dark.added, "rgb(100 176 175 / 0.24)", "16.5px", "16.5px"]);
  for (const v of Object.values(t)) assert.ok(V.safeValue(v), v);
  assert.equal(V.tokensFor({ ...s, frame: "phone", pointer: "coarse", scale: 0.85 })["--u-fs-input"], "13px", "a field its frame's own size, with no 16px floor under a finger");
});

test("code: Pill Default's theme object itself; a hued palette's keywords in its key, its properties in its name", async () => {
  const T = await import("../src/design/pill-theme.mjs");
  assert.equal(T.buildPierreTheme(P.PILL, "dark"), T.pillInk);
  assert.equal(T.treeVars(P.PILL), T.PILL_TREE_VARS);
  const d = P.presetOf("dracula");
  const syn = T.buildPierreTheme(d, "dark").zed.style.syntax;
  assert.deepEqual([syn.keyword, syn.property, syn.attribute, syn.tag], [{ color: d.dark.key, font_weight: 400 }, { color: d.dark.name }, { color: d.dark.name }, { color: d.dark.key }]);
  assert.deepEqual(syn.comment, { color: d.dark.text_muted, font_style: "italic" });
  const quiet = T.buildPierreTheme(P.presetOf("true-black"), "light").zed.style.syntax;
  assert.deepEqual([quiet.keyword, quiet.property], [{ color: "#121311", font_weight: 600 }, { color: "#33352F" }]);
  const names = new Set(P.PALETTES.flatMap((p) => ["dark", "light"].map((m) => T.buildPierreTheme(p, m).name)));
  assert.equal(names.size, 24, "each its own name: the highlighter keeps what it drew by it");
  assert.equal(T.buildPierreTheme(d, "dark", "x").textmate.name, "x");
});

test("less motion: the member's choice over the device's, both ways", async () => {
  const { lessMotion } = await load("appearance/motion.ts");
  const view = (device, choice) => ({ matchMedia: () => ({ matches: device }), document: { documentElement: { dataset: choice ? { uMotion: choice } : {} } } });
  assert.deepEqual([lessMotion(view(true)), lessMotion(view(false)), lessMotion(view(true, "full")), lessMotion(view(false, "reduced"))], [true, false, false, true]);
  assert.equal(lessMotion({}), false);
  assert.equal(lessMotion({ matchMedia: () => { throw new Error("no"); } }), false);
});

test("the faces are in the app with their licenses, IBM's own files unchanged, and none is asked for by default", async () => {
  const { createHash } = await import("node:crypto");
  const css = readFileSync(join(SRC, "design/fonts.css"), "utf8");
  const urls = [...css.matchAll(/url\(([^)]+)\)/g)].map((m) => m[1]);
  assert.equal(urls.length, 9);
  for (const u of urls) {
    assert.match(u, /^\/fonts\/[\w-]+\.woff2$/, "from the app alone");
    assert.ok(statSync(join(APP, "public", u)).size < 70_000, u);
    assert.equal(readFileSync(join(APP, "public", u)).subarray(0, 4).toString("latin1"), "wOF2");
  }
  // Under a name of ours: a document or a brand page that names Inter keeps the reader's own, at its own size. The two
  // the app is drawn in are named as they always were.
  const faces = [...css.matchAll(/@font-face\{font-family:"([^"]+)"/g)].map((m) => m[1]);
  assert.equal(faces.length, css.match(/@font-face/g).length - (css.match(/@font-face\b(?!\{)/g)?.length ?? 0));
  assert.deepEqual([...new Set(faces)], ["JetBrains Mono", "Pill Inter", "Pill Atkinson Hyperlegible Next", "Pill Newsreader", "Pill Fira Code", "Pill IBM Plex Mono"]);
  const stacks = readFileSync(join(SRC, "appearance/appearance.css"), "utf8");
  for (const f of new Set(faces.slice(1))) assert.ok(stacks.includes(`: "${f}",`), `${f} is what its choice draws with`);
  assert.doesNotMatch(stacks, /"(?:Inter|Atkinson[^"]*|Newsreader|Fira Code|IBM Plex Mono)"/);
  for (const f of ["Inter", "AtkinsonHyperlegibleNext", "Newsreader", "FiraCode", "IBMPlexMono", "InstrumentSans", "JetBrainsMono"]) assert.match(readFileSync(join(APP, `public/fonts/OFL-${f}.txt`), "utf8"), /SIL OPEN FONT LICENSE Version 1\.1/i, f);
  const sum = (f) => createHash("sha256").update(readFileSync(join(APP, "public/fonts", f))).digest("hex");
  assert.deepEqual(["Regular", "Medium", "SemiBold"].map((w) => sum(`IBMPlexMono-${w}-Latin1.woff2`)), PLEX);
  const html = readFileSync(join(APP, "index.html"), "utf8");
  assert.deepEqual([...html.matchAll(/\/fonts\/([\w-]+)\.woff2/g)].map((m) => m[1]), ["InstrumentSans-latin", "InstrumentSans-latin"]);
});
