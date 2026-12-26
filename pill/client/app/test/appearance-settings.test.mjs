// What Appearance's screens work out with no page (src/appearance/themeRows.ts, faces.ts, drafts.ts and
// src/settings/appearance/radio.ts): the builder's rows and chips, the fixes, a preset started from, a color as it is
// typed, drafts kept, and the arrows over a group. And the page's own promises that a source can break by itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { SRC, load, random, randomHex } from "./appearance-lib.mjs";

const kept = new Map();
const heard = [];
globalThis.window = { addEventListener: (k, f) => void (k === "storage" && heard.push(f)) };
globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) };

const R = await load("appearance/themeRows.ts");
const P = await load("appearance/palettes.ts");
const F = await load("appearance/faces.ts");
const D = await load("appearance/drafts.ts");
const I = await load("appearance/importExport.ts");
const { radioStep } = await load("settings/appearance/radio.ts");
const { flush } = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
const src = (f) => readFileSync(join(SRC, f), "utf8");
const TOKENS = R.GROUPS.flatMap((g) => g.rows.map(([t]) => t));

test("a preset started from draws as the preset does, saying no more than it must", () => {
  for (const p of P.PALETTES) {
    const t = R.startFrom(p.id, "Mine");
    const got = P.paletteOfCustom({ id: "x", ...t });
    for (const shade of ["dark", "light"]) for (const k of TOKENS) assert.equal(got[shade][k], p[shade][k], `${p.id} ${shade} ${k}`);
    assert.equal(got.style, p.style);
    assert.equal(R.rowsOf(t, "dark").get("button").auto, true, `${p.id}: the button follows the text`);
    assert.deepEqual([R.lowIn(t, "dark"), R.lowIn(t, "light")], [0, 0], p.id);
  }
});

test("a row says how its color reads: the lowest of its pairs, cut and never rounded up", () => {
  const t = R.startFrom("nord", "Mine");
  const row = R.rowsOf({ ...t, dark: R.withColor(t.dark, "text_muted", "#6B7487") }, "dark").get("text_muted");
  assert.equal(row.chip.level, "Low");
  assert.equal(Number(row.chip.ratio), Math.min(...row.chip.pairs.map((p) => Number(p.ratio))));
  assert.deepEqual(row.chip.pairs.map((p) => p.on), ["Page", "Panel", "Control", "Menu", "Added lines", "Deleted lines"]);
  assert.deepEqual([R.ratioWords(4.4999), R.levelOf(4.4999), R.ratioWords(4.5), R.levelOf(4.5), R.levelOf(7)], ["4.4", "Low", "4.5", "AA", "AAA"]);
  // Text too near its ground is drawn corrected, but the chip says what the theme says.
  assert.equal(R.rowsOf({ ...t, dark: R.withColor(t.dark, "text", "#343B48") }, "dark").get("text").chip.level, "Low");
  const same = R.rowsOf({ ...t, dark: R.withColor(t.dark, "panel", t.dark.ground) }, "dark");
  assert.deepEqual([same.get("panel").chip, same.get("ground").chip], [{ level: "Flat", ratio: null, pairs: [] }, null]);
});

test("Fix moves the one color; Fix all, both modes; neither is ever left with a color that does not read", () => {
  const t = R.startFrom("nord", "Mine");
  const low = { ...t, dark: R.withColor(t.dark, "text_muted", "#6B7487") };
  const one = R.fixRow(low, "dark", "text_muted");
  assert.notEqual(R.rowsOf(one, "dark").get("text_muted").chip.level, "Low");
  assert.deepEqual({ ...one.dark, text_muted: 0 }, { ...low.dark, text_muted: 0 });
  assert.equal(R.fixRow(t, "dark", "text"), t, "one that reads is left alone");
  const rnd = random(7);
  for (let i = 0; i < 300; i++) {
    const half = () => ({ ground: randomHex(rnd), panel: randomHex(rnd), control: randomHex(rnd), text: randomHex(rnd), text_muted: randomHex(rnd), button: randomHex(rnd), on_button: randomHex(rnd), syntax: { key: randomHex(rnd), added: randomHex(rnd) } });
    const wild = { name: "Wild", base: "one", dark: half(), light: half() };
    const all = R.fixAll(wild);
    assert.deepEqual([R.lowIn(all, "dark"), R.lowIn(all, "light")], [0, 0], JSON.stringify(wild));
    const shade = i % 2 ? "dark" : "light";
    for (const [token, row] of R.rowsOf(wild, shade)) if (row.chip?.level === "Low") assert.notEqual(R.rowsOf(R.fixRow(wild, shade, token), shade).get(token).chip.level, "Low", `${token} ${JSON.stringify(wild)}`);
  }
});

test("a color taken back is worked out again, and one the theme must say is never taken", () => {
  const t = R.startFrom("one", "Mine");
  const own = R.withColor(R.withColor(t.dark, "key", "#FF0000"), "button", "#00FF00");
  assert.deepEqual([R.saidIn(own, "key"), R.saidIn(own, "button")], ["#FF0000", "#00FF00"]);
  assert.deepEqual(R.withColor(R.withColor(own, "key", null), "button", null), t.dark);
  assert.equal(R.withColor(t.dark, "ground", null), t.dark);
  assert.ok(R.sameTheme({ ...t, dark: R.withColor(R.withColor(t.dark, "key", "#FF0000"), "key", null) }, t));
  // What is exported says the member's colors alone.
  assert.equal(JSON.parse(I.exportTheme(t)).dark.button, undefined);
});

test("a color as it is typed", () => {
  for (const [v, want] of [["#abc", "#AABBCC"], ["abc", "#AABBCC"], [" #aabbcc ", "#AABBCC"], ["AABBCC", "#AABBCC"], ["#abcd", null], ["red", null], ["", null], ["#ggg", null], ["#aabbcc;", null]]) assert.equal(R.typedHex(v), want, v);
});

test("drafts are kept on this device as they are made, and read back as untrusted", async () => {
  const t = R.startFrom("nord", "Nord copy");
  D.putDraft(D.NEW, t);
  D.putDraft("mine", { ...t, name: "Mine" });
  assert.deepEqual([D.draftNow(D.NEW), D.draftNow("mine").name], [t, "Mine"]);
  const raw = JSON.parse(kept.get("pill.appearance.drafts"));
  kept.set("pill.appearance.drafts", JSON.stringify({ ...raw, bad: { name: "x" }, worse: 3 }));
  const again = await window2("again");
  assert.deepEqual([again.draftNow(D.NEW), again.draftNow("bad"), again.draftNow("worse")], [t, null, null]);
  D.putDraft(D.NEW, null);
  D.putDraft("mine", null);
  assert.equal(kept.has("pill.appearance.drafts"), false);
});

/** Another copy of the drafts, over the same storage: a second window of the app, or the next start. */
const window2 = async (name) => {
  const at = heard.length;
  const mod = await import(`${pathToFileURL(join(SRC, "appearance/drafts.ts")).href}?${name}`);
  const told = heard.splice(at);
  return { ...mod, told: (key = "pill.appearance.drafts") => told.forEach((f) => f({ key })) };
};

test("two windows: an edit in one never takes away the other's, and each follows the other", async (t) => {
  t.after(D.clearDrafts);
  const mine = R.startFrom("nord", "Mine");
  const theirs = R.startFrom("one", "Theirs");
  const other = await window2("two");
  D.putDraft(D.NEW, mine);
  // Not told of it yet: a write goes over what storage holds, never over what this window last knew.
  other.putDraft("theirs", theirs);
  assert.deepEqual(Object.keys(JSON.parse(kept.get("pill.appearance.drafts"))).sort(), [D.NEW, "theirs"]);
  assert.equal(D.draftNow("theirs"), null);
  heard.forEach((f) => f({ key: "pill.appearance.drafts" }));
  flush();
  assert.deepEqual([D.draftNow("theirs"), D.draftOf("theirs"), D.draftNow(D.NEW)], [theirs, theirs, mine]);
  other.putDraft(D.NEW, null);
  assert.deepEqual([JSON.parse(kept.get("pill.appearance.drafts"))[D.NEW], other.draftNow("theirs")], [undefined, theirs]);
  // Signed out in one: gone in both, and an edit after it brings none of them back.
  D.clearDrafts();
  other.putDraft("later", mine);
  assert.deepEqual(Object.keys(JSON.parse(kept.get("pill.appearance.drafts"))), ["later"]);
  assert.equal(other.draftNow("theirs"), null);
  other.clearDrafts();
  flush();
  assert.deepEqual([D.draftNow(D.NEW), D.draftOf("theirs"), kept.has("pill.appearance.drafts"), D.draftsWiped()], [null, null, false, 1]);
});

test("a name every object has is no draft, and what storage says is never taken for one", async (t) => {
  t.after(D.clearDrafts);
  const theme = R.startFrom("nord", "Constructor");
  for (const key of ["constructor", "toString", "__proto__", "hasOwnProperty", "valueOf"]) assert.deepEqual([D.draftOf(key), D.draftNow(key)], [null, null], key);
  // A theme the member called "Constructor" has that id: its draft is one like any other.
  const id = I.themeId("Constructor", []);
  assert.equal(id, "constructor");
  for (const key of [id, "__proto__"]) {
    D.putDraft(key, theme);
    flush();
    assert.deepEqual([D.draftOf(key), D.draftNow(key), D.draftNow("dark"), D.draftNow("toString")], [theme, theme, null, null], key);
    assert.deepEqual((await window2(`own${key}`)).draftNow(key), theme);
    D.putDraft(key, null);
    assert.equal(D.draftNow(key), null);
  }
  for (const key of ["", "Nord", "a b", "x".repeat(33), "+other"]) {
    D.putDraft(key, theme);
    assert.equal(D.draftNow(key), null, `"${key}" is no theme's`);
  }
  assert.equal(kept.has("pill.appearance.drafts"), false);
  const bad = `{"__proto__":${JSON.stringify(theme)},"No Id":${JSON.stringify(theme)},"list":[],"words":"x","none":null,"fine":${JSON.stringify(theme)}}`;
  kept.set("pill.appearance.drafts", bad);
  const read = await window2("bad");
  assert.deepEqual(["name", "dark", "No Id", "list", "words", "none", "fine", "__proto__"].map((k) => !!read.draftNow(k)), [false, false, false, false, false, false, true, true]);
  for (const words of ["[]", '"x"', "{", "null"]) {
    kept.set("pill.appearance.drafts", words);
    assert.equal((await window2(`w${words.length}${words.charCodeAt(0)}`)).draftNow("0"), null);
  }
});

test("a half's rows are worked out once, however many parts of the builder ask, and an edit works out its own half alone", () => {
  const t = R.startFrom("nord", "Mine");
  const rows = R.rowsOf(t, "dark");
  assert.equal(R.rowsOf({ ...t, name: "Renamed" }, "dark"), rows);
  const light = R.rowsOf(t, "light");
  const edited = { ...t, dark: R.withColor(t.dark, "text", "#FFFFFF") };
  assert.equal(R.rowsOf(edited, "light"), light);
  assert.notEqual(R.rowsOf(edited, "dark"), rows);
  assert.equal(R.rowsOf(edited, "dark").get("text").color, "#FFFFFF");
  // The same half under another base is worked out from that one, and never as the other mode.
  const own = R.startFrom("one", "x").dark;
  assert.notDeepEqual([...R.rowsOf({ name: "x", base: "one", dark: own, light: own }, "dark")], [...R.rowsOf({ name: "x", base: "dracula", dark: own, light: own }, "dark")]);
  assert.notEqual(R.rowsOf({ name: "x", base: "one", dark: own, light: own }, "light"), R.rowsOf({ name: "x", base: "one", dark: own, light: own }, "dark"));
});

test("the typefaces a picker draws are the ones the page takes", () => {
  const css = src("appearance/appearance.css");
  const rule = (attr, value) => new RegExp(`html\\[${attr}="${value}"\\] \\{\\s*--u-[a-z-]+: ([^;]+);`).exec(css)?.[1];
  for (const [attr, faces, none] of [["data-u-font", F.UI_FACES, "instrument_sans"], ["data-u-font-read", F.READING_FACES, "same"], ["data-u-font-code", F.CODE_FACES, "jetbrains_mono"]])
    for (const f of faces) if (f.value !== none) assert.equal(rule(attr, f.value), f.stack, `${attr} ${f.value}`);
  const unified = src("design/unified.css");
  assert.ok(unified.includes(`--u-sans: ${F.UI_FACES[0].stack};`) && unified.includes(`--u-mono: ${F.CODE_FACES[0].stack};`));
  // Opened, a picker asks for the app's own files, never for the system's.
  const asked = [];
  F.loadFaces([...F.READING_FACES, ...F.CODE_FACES], { load: async (f) => void asked.push(f) });
  assert.ok(asked.some((f) => f.includes("Pill Newsreader")) && !asked.some((f) => /system-ui|Segoe/.test(f)), asked.join());
  assert.doesNotThrow(() => F.loadFaces(F.UI_FACES, { load: async () => Promise.reject(new Error("offline")) }));
});

test("the arrows over a grid of radios", () => {
  // Fourteen in fours: the last row has two.
  assert.deepEqual([radioStep("ArrowRight", 13, 14, 4), radioStep("ArrowLeft", 0, 14, 4), radioStep("ArrowDown", 1, 14, 4), radioStep("ArrowDown", 13, 14, 4), radioStep("ArrowUp", 1, 14, 4), radioStep("ArrowUp", 3, 14, 4), radioStep("ArrowDown", 11, 14, 4)], [0, 13, 5, 1, 13, 11, 3]);
  assert.deepEqual([radioStep("ArrowRight", 0, 4, 1, true), radioStep("Home", 2, 4), radioStep("End", 0, 4), radioStep("a", 0, 4)], [3, 0, 3, null]);
});

test("nothing but Save sends a theme being made; every choice waits for a hub that offers them", () => {
  const builder = src("settings/appearance/Builder.tsx");
  assert.doesNotMatch(builder, /\b(?:choose|changeAppearance|setMemberUiPrefs)\b/);
  assert.doesNotMatch(src("appearance/drafts.ts"), /from "\.\/store"|from "\.\.\/sync"/);
  assert.match(src("settings/appearance/acts.ts"), /if \(!untrack\(syncedLive\)\) return/);
  const settings = src("settings/Settings.tsx");
  assert.match(settings, /<Show when=\{!appearanceListed\(\)\}>\s*<LChoice seg name="Appearance"/, "an older hub's General keeps the mode");
  // The preview's colors are its own element's, and a color that stands for a token is never one the member may choose by chance in it.
  assert.match(src("settings/appearance/Preview.tsx"), /role="img" aria-label="Preview"/);
});

test("where code is drawn, long lines wrap when the member chose it", () => {
  for (const f of ["md/Code.tsx", "md/Words.tsx", "deliverables/adapters/CodeAndDocsAdapter.tsx", "thread/Changes.tsx"]) assert.match(src(f), /prefsInForce\(\)\.code_wrap === true/, f);
  // A text too large to highlight, whole or a window at a time.
  const plain = src("deliverables/adapters/CodeAndDocsAdapter.tsx").match(/<pre class="out dla-plain"[^>]*>/g);
  assert.equal(plain.length, 2);
  for (const tag of plain) assert.match(tag, /data-wrap=\{plainWraps\(\)\}/);
});

