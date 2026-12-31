// Open Source Licenses (Settings, General, About; src/settings/licenses): every text in public/licenses is in the list
// and opens whole, from the app's own files alone. The catalog, the text's shape and the reader are compiled and run on
// the real files; licenses-view-browser.test.mjs opens each page in the app.
import assert from "node:assert/strict";
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { licenseIndex } from "../tools/license-index.mjs";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const LICENSES = join(APP, "public/licenses");
const source = (path) => asEnglish(readFileSync(join(APP, "src", path), "utf8"));
const text = (file) => asEnglish(readFileSync(join(LICENSES, file), "utf8"));

// As the build says it (vite.config.ts).
globalThis.__PILL_LICENSES__ = licenseIndex(LICENSES);
const C = await load("settings/licenses/catalog");
const S = await load("settings/licenses/textShape");
const T = await load("settings/licenses/texts");
const F = { ...(await load("settings/find")), ...(await load("settings/findSettings")) };

test("the list is the folder: every file in public/licenses has one entry", () => {
  assert.match(asEnglish(readFileSync(join(APP, "vite.config.ts"), "utf8")), /__PILL_LICENSES__: JSON\.stringify\(licenseIndex\(fileURLToPath\(new URL\("public\/licenses", import\.meta\.url\)\)\)\)/);
  // NOTICE is NOTICE.txt under a name Capacitor does not serve (client-licenses.mjs): the same bytes.
  assert.equal(text("NOTICE"), text("NOTICE.txt"));
  assert.deepEqual(C.LICENSE_TEXTS.map((t) => t.file).sort(), readdirSync(LICENSES).filter((f) => f !== "NOTICE").sort());
  const ids = C.LICENSE_TEXTS.map((t) => t.id);
  assert.equal(new Set(ids).size, ids.length);
  // An id is one step of an address.
  for (const id of ids) assert.equal(encodeURIComponent(id), id);
  // Two rows of one name are never in one section: Office's and PDF's.
  const rows = C.LICENSE_TEXTS.map((t) => `${C.sectionName(t.group)}, ${t.name}`);
  assert.equal(new Set(rows).size, rows.length);
});

test("a text added to the folder is listed with nothing else changed; one no phone could open fails the build", () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-license-index-"));
  try {
    cpSync(LICENSES, dir, { recursive: true });
    const added = { "EPL-2.0.txt": "Eclipse Public License - v 2.0\n", "LICENSE-Unicode-3.0.txt": "UNICODE LICENSE V3\n", "LICENSE-MPL-2.0.txt": "Mozilla Public License Version 2.0\n", "OFL-NewFaceMono.txt": text("OFL-Inter.txt") };
    for (const [name, body] of Object.entries(added)) writeFileSync(join(dir, name), body);
    writeFileSync(join(dir, ".DS_Store"), "x");
    const listed = C.licenseTexts(licenseIndex(dir));
    assert.deepEqual(listed.map((t) => t.file).sort(), readdirSync(dir).filter((f) => f !== "NOTICE" && f !== ".DS_Store").sort());
    const at = (file) => (({ name, group }) => [name, group])(listed.find((t) => t.file === file));
    assert.deepEqual(at("EPL-2.0.txt"), ["EPL-2.0", "texts"], "one the catalog has no name for, under no prefix");
    assert.deepEqual(at("LICENSE-Unicode-3.0.txt"), ["Unicode License 3.0", "texts"]);
    assert.deepEqual(at("LICENSE-MPL-2.0.txt"), ["Mozilla Public License 2.0", "texts"]);
    assert.deepEqual(at("OFL-NewFaceMono.txt"), ["New Face Mono", "fonts"]);
    writeFileSync(join(dir, "COPYING"), "x");
    assert.throws(() => licenseIndex(dir), /COPYING cannot be opened in the app/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("an entry says the licence its file is", () => {
  const says = { "BSD-3-Clause": /Redistributions in binary form must reproduce/, "Apache-2.0": /Apache License\s+Version 2\.0/, "GPL-3.0": /GNU GENERAL PUBLIC LICENSE\s+Version 3/, "LGPL-3.0": /GNU LESSER GENERAL PUBLIC LICENSE\s+Version 3/, "MPL-2.0": /Mozilla Public License Version 2\.0/, "Unicode-3.0": /UNICODE LICENSE V3/i };
  for (const t of C.LICENSE_TEXTS) {
    if (t.spdx === "OFL-1.1") assert.match(text(t.file), /SIL OPEN FONT LICENSE\s+Version 1\.1/i, t.file);
    else if (t.group !== "notices") assert.match(text(t.file), says[t.spdx], t.file);
    // A row says its licence only where neither its section nor its name does.
    assert.equal(C.rowValue(t), t.spdx === "BSD-3-Clause" ? "BSD-3-Clause" : undefined, t.file);
  }
  const fonts = C.LICENSE_TEXTS.filter((t) => t.spdx === "OFL-1.1");
  assert.deepEqual(fonts.filter((t) => t.group === "fonts"), [], "a font no section places: say where the app uses it in catalog.ts");
  assert.ok(fonts.length >= 19);
  for (const name of ["Vazirmatn", "Instrument Sans", "JetBrains Mono", "IBM Plex Mono", "Atkinson Hyperlegible Next", "Arimo CF", "Intos Display CF"]) assert.ok(fonts.some((t) => t.name === name), name);
});

test("each page has its title; an address that names no text is not found", () => {
  assert.equal(C.licensesTitle([]), "Open Source Licenses");
  for (const t of C.LICENSE_TEXTS) assert.equal(C.licensesTitle([t.id]), t.name);
  for (const path of [["none"], ["ofl-inter", "more"], [""], ["constructor"]]) assert.equal(C.licensesTitle(path), "Not found");
});

test("the filter finds a text by its name, its licence and where it is used", () => {
  const found = (q) => C.licenseSections(q).flatMap((s) => s.texts.map((t) => t.id));
  const all = C.licenseSections("");
  assert.deepEqual(all.map((s) => s.name), ["Notices", "App fonts", "Office fonts", "PDF fonts", "Other licenses"]);
  assert.deepEqual(all.map((s) => s.spdx), [undefined, "OFL-1.1", "OFL-1.1", "OFL-1.1", undefined]);
  assert.deepEqual(all[0].texts.map((t) => t.name), ["Pill notice", "Third-party notices"]);
  assert.equal(all.flatMap((s) => s.texts).length, C.LICENSE_TEXTS.length);
  assert.equal(found("  ").length, C.LICENSE_TEXTS.length);
  assert.deepEqual(found("caladea"), ["ofl-caladea", "license-caladea"]);
  assert.deepEqual(found("jetbrains"), ["ofl-jetbrainsmono"]);
  assert.equal(found("ofl").length, all.slice(1, 4).flatMap((s) => s.texts).length);
  assert.deepEqual(found("gpl-3.0"), ["license-gpl-3.0"]);
  assert.deepEqual(found("bsd"), ["license-cmaps", "license-standard-fonts"]);
  assert.deepEqual(found("carlito pdf"), ["license-carlito"]);
  assert.deepEqual(found("nothing like it"), []);
});

test("the app's own texts are listed after Pill's notices, found, titled and opened as the rest are; with none, nothing changes", () => {
  const given = [{ file: "THIRD_PARTY_NOTICES-app-libraries.txt", name: "App libraries", text: "Words\n" }];
  const own = C.ownTexts(given);
  assert.deepEqual(own, [{ id: "third_party_notices-app-libraries", ...given[0], group: "notices" }]);
  assert.equal(encodeURIComponent(own[0].id), own[0].id);
  const names = (q, more) => C.licenseSections(q, more).flatMap((s) => s.texts.map((t) => t.name));
  assert.deepEqual(C.licenseSections("", own)[0].texts.map((t) => t.name), ["Pill notice", "Third-party notices", "App libraries"]);
  assert.equal(names("", own).length, C.LICENSE_TEXTS.length + 1);
  assert.deepEqual([names("app libraries", own), names("app libraries", [])], [["App libraries"], []]);
  assert.deepEqual(C.licenseSections("", []), C.licenseSections(""));
  // Its page: titled once the app has said what it carries, and until then not said to be missing.
  assert.deepEqual([own, null, []].map((o) => C.licensesTitle([own[0].id], o)), ["App libraries", "Open Source Licenses", "Not found"]);
  assert.equal(C.licensesTitle(["ofl-inter"], null), "Inter");
  assert.equal(C.licensesTitle([own[0].id, "more"], null), "Not found");
  // A file of the web client's own name never stands in for it.
  assert.deepEqual(C.ownTexts([{ file: "NOTICE.txt", name: "Another", text: "x" }]), []);
});

test("the app is asked for its own texts once, however often the pages open; again only when it could not read them", async () => {
  const given = { file: "THIRD_PARTY_NOTICES-app-libraries.txt", name: "App libraries", text: "Words\n" };
  const fresh = (platform) => load("settings/licenses/notices", {
    "../../platform": `const getPlatform = () => globalThis.${platform};`,
    "solid-js": "const createSignal = (v) => [() => v, (next) => (v = next)];",
  });
  const answered = () => new Promise((r) => setTimeout(r));
  const names = (N) => N.appNotices()?.map((t) => t.name) ?? null;
  let asked = 0;
  let answer = async () => [given];
  globalThis.__noticesApp = { notices: () => (asked++, answer()) };
  try {
    const N = await fresh("__noticesApp");
    assert.equal(names(N), null, "read before it is asked: not said to be missing");
    assert.equal(asked, 0, "reading them asks nothing");
    N.askNotices();
    N.askNotices();
    await answered();
    N.askNotices();
    assert.deepEqual([asked, names(N)], [1, ["App libraries"]]);
    // An app that has none has said so: not asked again.
    asked = 0;
    answer = async () => [];
    const none = await fresh("__noticesApp");
    none.askNotices();
    await answered();
    none.askNotices();
    assert.deepEqual([asked, names(none)], [1, []]);
    // One that could not read them: none for now, asked again when the pages next open, and by nothing before that.
    asked = 0;
    answer = async () => { throw Object.assign(new Error("no"), { code: "UNREADABLE" }); };
    const failing = await fresh("__noticesApp");
    failing.askNotices();
    failing.askNotices();
    await answered();
    assert.deepEqual([asked, names(failing)], [1, []]);
    answer = async () => [given];
    failing.askNotices();
    await answered();
    failing.askNotices();
    assert.deepEqual([asked, names(failing)], [2, ["App libraries"]]);
    // A browser has no such app.
    globalThis.__noticesApp = {};
    const web = await fresh("__noticesApp");
    web.askNotices();
    assert.deepEqual(names(web), []);
  } finally {
    delete globalThis.__noticesApp;
  }
});

test("a text drawn keeps every character of its file, in order", () => {
  for (const t of C.LICENSE_TEXTS) {
    const whole = text(t.file);
    const parts = t.file.endsWith(".md") ? S.fencedParts(whole).filter((p) => p.fenced).map((p) => p.text) : [whole];
    for (const given of parts) {
      const ps = S.paragraphs(given);
      assert.equal(ps.map((p) => p.text).join(""), given, t.file);
      for (const p of ps) if (!p.gap) assert.equal(p.lines.map((l) => l.text).join(""), p.text, t.file);
    }
  }
});

test("hand-wrapped lines are read as one; what stands on its own line stays there", () => {
  const lines = (s) => S.paragraphs(s).filter((p) => !p.gap).map((p) => p.lines.map((l) => [l.kind, l.text.trim().replace(/\s+/g, " ")]));
  assert.deepEqual(lines("The goals of the Open Font License (OFL) are to stimulate worldwide\ndevelopment of collaborative font projects.\n\nPREAMBLE\nThe goals"), [
    [["text", "The goals of the Open Font License (OFL) are to stimulate worldwide development of collaborative font projects."]],
    [["text", "PREAMBLE"], ["text", "The goals"]],
  ]);
  const two = "Copyright 2026 The Arimo CF Project Authors (https://github.com/compatifont/compatifont)\nCopyright 2026 The Arimo Project Authors (https://github.com/googlefonts/Arimo)\n";
  assert.equal(lines(two)[0].length, 2, "a copyright line is never run into the one above it");
  assert.deepEqual(lines(`${"-".repeat(59)}\nSIL OPEN FONT LICENSE Version 1.1 - 26 February 2007\n${"-".repeat(59)}\n`)[0].map(([k]) => k), ["rule", "text", "rule"]);
  assert.equal(lines("                    GNU GENERAL PUBLIC LICENSE\n                       Version 3, 29 June 2007\n")[0].every(([k]) => k === "centre"), true);
  assert.equal(lines("   * Redistributions of source code must retain the above copyright notice,\n     this list of conditions and the following disclaimer.\n   * Redistributions in binary form")[0].length, 2);
  assert.equal(lines("- libgit2 1.9.7 is compiled into the engine and every pill-node (crates/engine\n  -> fff-search -> git2 with vendored-libgit2)")[0].length, 1, "an arrow is no list's mark");
  assert.deepEqual(lines(text("LICENSE-GPL-3.0.txt"))[1].map(([, l]) => l), ["Copyright (C) 2007 Free Software Foundation, Inc. <https://fsf.org/>", "Everyone is permitted to copy and distribute verbatim copies of this license document, but changing it is not allowed."]);
  const set = (s) => S.paragraphs(s)[0].lines.map((l) => l.indent);
  assert.deepEqual(set("  The licenses for most software and other practical works are designed\nto take away your freedom to share and change the works."), [0], "a first line set in, no paragraph");
  assert.deepEqual(set("      form, that is based on (or derived from) the Work and for which the\n      editorial revisions represent"), [6]);
  // The real ones: no paragraph of the OFL, the GPL or Apache-2.0 is left in its hand-made lines.
  for (const file of ["OFL-Inter.txt", "LICENSE-GPL-3.0.txt", "LICENSE-Apache-2.0.txt"]) {
    const ps = S.paragraphs(text(file)).filter((p) => !p.gap);
    const raw = text(file).split("\n").filter((l) => l.trim()).length;
    assert.ok(ps.flatMap((p) => p.lines).length < raw / 2, `${file} still reads line by line`);
  }
});

test("a text's titles are told from its words", () => {
  const heads = (s) => S.paragraphs(s).flatMap((p) => p.lines.filter((l) => l.head).map((l) => l.text.slice(0, l.head).trim()));
  assert.deepEqual(heads(text("OFL-Inter.txt")), ["SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007", "PREAMBLE", "DEFINITIONS", "PERMISSION & CONDITIONS", "TERMINATION", "DISCLAIMER"]);
  assert.deepEqual(heads(text("LICENSE-Apache-2.0.txt")).slice(0, 5), ["Apache License", "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION", "1. Definitions.", "2. Grant of Copyright License.", "3. Grant of Patent License."]);
  // One text under more names than one, a line each between two rules; words between rules are no names.
  const rule = "=".repeat(80);
  assert.deepEqual(heads(`Said first\n\n${rule}\nDagger\nJSR 250\ngsfclient\n${rule}\n\nWords\n`), ["Dagger", "JSR 250", "gsfclient"]);
  assert.deepEqual(heads(`${rule}\nThis is what the text says of itself.\nAnd more of it.\n${rule}\n`), []);
  assert.deepEqual(heads("MIT License\n\nCopyright (c) 2026 Example\n\nThis is the MIT License\n"), ["MIT License"]);
  assert.equal(heads(text("LICENSE-GPL-3.0.txt")).filter((h) => /^\d/.test(h)).length, 18);
  for (const words of ["THIS SOFTWARE IS PROVIDED BY ERIC YOUNG ``AS IS'' AND\nANY EXPRESS OR IMPLIED WARRANTIES\n", "3. Redistributions must contain a verbatim copy of this document.\n", "OTHER DEALINGS IN THE FONT SOFTWARE.\n", "1) Neither the Font Software nor any of its individual components\n"]) assert.deepEqual(heads(words), [], words);
});

test("the third-party notices: each fenced text is told from the words, and every heading has its part", () => {
  const md = text("THIRD_PARTY_NOTICES.md");
  const parts = S.fencedParts(md);
  assert.ok(parts.filter((p) => p.fenced).length >= 10);
  assert.equal(parts.some((p) => !p.fenced && /^\s*(```|~~~)/m.test(p.text)), false, "a fence left in the words");
  // A fence of another kind inside one is its text (`~~~~` holding ```): @pierre's notices hold Markdown.
  const pierre = parts.find((p) => p.fenced && p.text.startsWith("# Bundled theme licenses"));
  assert.match(pierre.text, /```text[\s\S]*```/);
  // Pierre's five and Jakarta Inject's NOTICE.md are Markdown and read as it; a licence is not.
  const markdown = parts.filter((p) => p.fenced && S.isMarkdown(p.text)).map((p) => p.text);
  assert.equal(markdown.length, 6);
  assert.equal(markdown.filter((s) => s.startsWith("# Notices for Eclipse Jakarta Dependency Injection\n")).length, 1);
  for (const t of C.LICENSE_TEXTS) if (t.file.endsWith(".txt")) assert.equal(S.isMarkdown(text(t.file)), false, t.file);
  // A licence given in full is fenced, so its copyright lines never run into one paragraph of Markdown.
  for (const p of parts) if (!p.fenced) for (const said of p.text.split(/\n\s*\n/)) assert.doesNotMatch(said, /^(?:copyright .*\n){2}|^permission is hereby granted|^\s+Apache License\n/im, "a licence text with no fence");
  // Every line that is not a fence's own is in one part.
  const kept = parts.map((p) => p.text).join("");
  for (const line of md.split("\n")) if (!/^ {0,3}(`{3,}|~{3,})/.test(line)) assert.ok(kept.includes(line), line);
  const heads = parts.filter((p) => !p.fenced).flatMap((p) => S.mdSections(p.text)).filter((s) => s.startsWith("## "));
  for (const h of ["## Git logo", "## three.js in the pill.dev web client", "## LMDB (compiled into the engine and `pill-node`)"]) assert.ok(heads.some((s) => s.startsWith(h)), h);
});

test("a text is read from the app's root and nowhere else, and index.html in its place is a failure", async () => {
  const code = source("settings/licenses/texts.ts");
  assert.deepEqual([...code.matchAll(/fetch\(([^;]+)\);/g)].map((m) => m[1]), ["`/licenses/${file}`"]);
  for (const f of ["Licenses.tsx", "texts.ts", "catalog.ts"]) assert.doesNotMatch(source(`settings/licenses/${f}`), /https?:\/\//, f);
  const asked = [];
  const answers = [new Response("<!DOCTYPE html><html>", { headers: { "content-type": "text/html" } }), new Response("", { status: 200 }), new Response("no", { status: 404 }), new Response(text("OFL-Inter.txt"))];
  const was = globalThis.fetch;
  globalThis.fetch = async (url) => (asked.push(String(url)), answers.shift());
  try {
    for (let i = 0; i < 3; i++) await assert.rejects(T.readLicense("OFL-Inter.txt"));
    assert.equal(await T.readLicense("OFL-Inter.txt"), text("OFL-Inter.txt"), "asked again after a failure");
    assert.equal(await T.readLicense("OFL-Inter.txt"), text("OFL-Inter.txt"));
    assert.deepEqual(asked, Array(4).fill("/licenses/OFL-Inter.txt"), "once it is here it is kept");
  } finally {
    globalThis.fetch = was;
  }
});

test("General's About opens it, and Settings' search finds it", () => {
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /<LSection name="About">[\s\S]{0,400}<LRow name="Open Source Licenses" onOpen=\{\(\) => props\.go\("general", \["licenses"\]\)\}/);
  const finds = F.generalFinds([]);
  const at = finds.find((f) => f.name === "Open Source Licenses");
  assert.deepEqual(at?.path, ["licenses"]);
  for (const q of ["licenses", "open source", "ofl", "third-party", "legal"]) assert.ok(F.wordsFound(`${at.name} ${at.words}`, q), q);
});
