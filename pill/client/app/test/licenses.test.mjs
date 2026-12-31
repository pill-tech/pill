// The licence texts and notices the app ships (public/licenses, Vite's dist/licenses): every one there, each its
// source's bytes (pill/scripts/client-licenses.mjs), and the notices holding what the licences ask to travel with it.
import assert from "node:assert/strict";
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { missingNotices, shippedLibraries } from "../../../mobile/scripts/gradle-libraries.mjs";
import { STANDARD_TEXTS, copies, problems } from "../../../scripts/client-licenses.mjs";

const APP = resolve(fileURLToPath(new URL("..", import.meta.url)));
const REPO = resolve(APP, "../../..");
const LICENSES = join(APP, "public/licenses");
const text = (name) => readFileSync(join(LICENSES, name), "utf8");

// Said here too, not read off the folders the script looks in, so a source dropped with its copy is seen.
const OFL = [
  "OFL-ArimoCF.txt", "OFL-AtkinsonHyperlegibleNext.txt", "OFL-Caladea.txt", "OFL-Carlito.txt", "OFL-CelebornCF.txt", "OFL-FiraCode.txt",
  "OFL-IBMPlexMono.txt", "OFL-InstrumentSans.txt", "OFL-Inter.txt", "OFL-IntosCF.txt", "OFL-IntosDisplayCF.txt", "OFL-JetBrainsMono.txt",
  "OFL-Liberation.txt", "OFL-Newsreader.txt", "OFL-NotoSymbolsCF.txt", "OFL-TinosCF.txt",
  "LICENSE-Caladea.txt", "LICENSE-Carlito.txt", "LICENSE-Liberation.txt", "LICENSE-Vazirmatn.txt",
];
const OTHERS = ["LICENSE-Apache-2.0.txt", "LICENSE-GPL-3.0.txt", "LICENSE-LGPL-3.0.txt", "LICENSE-MPL-2.0.txt", "LICENSE-Unicode-3.0.txt", "LICENSE-cmaps.txt", "LICENSE-standard-fonts.txt", "NOTICE", "NOTICE.txt", "THIRD_PARTY_NOTICES.md"];

test("public/licenses holds every licence text and notice, each its source's bytes", () => {
  assert.deepEqual(problems(), []);
  assert.deepEqual(readdirSync(LICENSES).sort(), [...OFL, ...OTHERS].sort());
  for (const name of OFL) assert.match(text(name), /SIL OPEN FONT LICENSE\s+Version 1\.1/i, name);
  assert.match(text("LICENSE-Apache-2.0.txt"), /Apache License\s+Version 2\.0, January 2004/);
  assert.match(text("LICENSE-Unicode-3.0.txt"), /^UNICODE LICENSE V3\n\nCOPYRIGHT AND PERMISSION NOTICE\n/);
  assert.match(text("LICENSE-GPL-3.0.txt"), /GNU GENERAL PUBLIC LICENSE\s+Version 3, 29 June 2007/);
  assert.match(text("LICENSE-MPL-2.0.txt"), /^Mozilla Public License Version 2\.0\n/);
  assert.match(text("LICENSE-LGPL-3.0.txt"), /GNU LESSER GENERAL PUBLIC LICENSE\s+Version 3, 29 June 2007/);
});

test("the build ships them all", { skip: existsSync(join(APP, "dist/index.html")) ? false : "no dist/ (npm run build)" }, () => {
  assert.deepEqual(problems(join(APP, "dist/licenses")), []);
});

test("the check names a copy that is missing, empty, changed or of no known source", () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-licenses-"));
  try {
    cpSync(LICENSES, dir, { recursive: true });
    assert.deepEqual(problems(dir), []);
    rmSync(join(dir, "LICENSE-Vazirmatn.txt"));
    rmSync(join(dir, "LICENSE-GPL-3.0.txt"));
    writeFileSync(join(dir, "NOTICE"), "\n");
    writeFileSync(join(dir, "THIRD_PARTY_NOTICES.md"), `${text("THIRD_PARTY_NOTICES.md")}x`);
    writeFileSync(join(dir, "LICENSE-Apache-2.0.txt"), text("LICENSE-Apache-2.0.txt").trim());
    writeFileSync(join(dir, "OFL-Gone.txt"), "x");
    assert.deepEqual(problems(dir).sort(), [
      "LICENSE-Apache-2.0.txt is not its publisher's text",
      "LICENSE-GPL-3.0.txt is missing",
      "LICENSE-Vazirmatn.txt is missing (a copy of pill/crates/pdf-wasm/assets/LICENSE-Vazirmatn.txt)",
      "NOTICE is empty",
      "OFL-Gone.txt has no source",
      "THIRD_PARTY_NOTICES.md differs from THIRD_PARTY_NOTICES.md",
    ]);
    assert.equal(problems(join(dir, "none")).length, copies().size + Object.keys(STANDARD_TEXTS).length, "no folder: every one is missing");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("THIRD_PARTY_NOTICES.md has the NOTICE of every Apache-2.0 package shipped, in full (section 4(d))", { skip: existsSync(join(APP, "node_modules")) ? false : "no node_modules (npm ci)" }, () => {
  const notices = text("THIRD_PARTY_NOTICES.md");
  const { packages } = JSON.parse(readFileSync(join(APP, "package-lock.json"), "utf8"));
  const seen = [];
  for (const [at, { dev, license }] of Object.entries(packages)) {
    if (!at || dev || !/apache/i.test(license ?? "")) continue;
    for (const file of readdirSync(join(APP, at)).filter((f) => /^notice(?:\.|$)/i.test(f))) {
      const given = readFileSync(join(APP, at, file), "utf8").trimEnd();
      assert.ok(notices.includes(`\n~~~~text\n${given}\n~~~~\n`), `${at}/${file} is not in THIRD_PARTY_NOTICES.md word for word`);
      seen.push(at.replace(/^.*node_modules\//, ""));
    }
  }
  for (const name of ["@pierre/highlights", "@pierre/theme", "@pierre/trees", "@pierre/words"]) assert.ok(seen.includes(name), `${name} has its NOTICE`);
});

test("THIRD_PARTY_NOTICES.md says Mermaid's bundle is as published, and names each project whose notice the bundle starts with", { skip: existsSync(join(APP, "node_modules")) ? false : "no node_modules (npm ci)" }, () => {
  const section = /\n## Mermaid in the pill\.dev web client\n([^]*?)\n## /.exec(text("THIRD_PARTY_NOTICES.md"))?.[1].replace(/\s+/g, " ") ?? "";
  assert.match(section, /\(`mermaid\/dist\/mermaid\.min\.js`\), unmodified,/);
  const { version } = JSON.parse(readFileSync(join(APP, "node_modules/mermaid/package.json"), "utf8"));
  assert.ok(section.includes(` ${version} (MIT)`), `the version shipped, ${version}`);
  // The bundle's own list, its first comment: a heading is a name over a line of dashes.
  const bundle = readFileSync(join(APP, "node_modules/mermaid/dist/mermaid.min.js"), "utf8");
  assert.match(bundle, /^\/\*!\s*Third-party notices for mermaid\n/);
  assert.match(section, /license texts are at the start of the bundle,/);
  const named = [...bundle.slice(0, bundle.indexOf("*/")).matchAll(/\n([^\n]+)\n-{3,}\n/g)].map((m) => m[1]);
  assert.ok(named.length >= 10, `read: ${named.join(", ")}`);
  assert.deepEqual(named.filter((name) => !section.includes(name)), []);
  // No package of anyone else's comes with it.
  const { packages } = JSON.parse(readFileSync(join(APP, "package-lock.json"), "utf8"));
  const seen = new Set(["mermaid"]);
  for (const name of seen) for (const dep of Object.keys(packages[`node_modules/${name}`]?.dependencies ?? {})) seen.add(dep);
  assert.deepEqual([...seen].filter((name) => name !== "mermaid" && !name.startsWith("@mermaid-js/")), []);
});

test("THIRD_PARTY_NOTICES.md has IronCalc's Unicode notice as its package gives it", { skip: existsSync(join(APP, "node_modules")) ? false : "no node_modules (npm ci)" }, () => {
  const given = readFileSync(join(APP, "node_modules/@ironcalc/wasm-xlsx/THIRD-PARTY-NOTICES.md"), "utf8");
  const notice = /### Unicode CLDR locale data\n[^]*?```text\n([^]*?)\n```/.exec(given)?.[1];
  assert.match(notice ?? "", /^UNICODE LICENSE V3\n/);
  assert.ok(text("THIRD_PARTY_NOTICES.md").includes(`\n~~~~text\n${notice}\n~~~~\n`));
});

test("THIRD_PARTY_NOTICES.md names each of Pierre's packages at the version shipped", () => {
  const notices = text("THIRD_PARTY_NOTICES.md").replace(/\s+/g, " ");
  const { packages } = JSON.parse(readFileSync(join(APP, "package-lock.json"), "utf8"));
  const pierre = Object.entries(packages).filter(([at]) => /(^|\/)node_modules\/@pierre\/[^/]+$/.test(at));
  assert.ok(pierre.length >= 7);
  for (const [at, { version }] of pierre) {
    const name = at.replace(/^.*node_modules\//, "");
    assert.match(notices, new RegExp(`\`${name}\` (?:[\\d.]+ and )?${version.replaceAll(".", "\\.")}(?![\\d.]*\\d)`), `${name} ${version}`);
  }
});

test("THIRD_PARTY_NOTICES.md names Capacitor and every library the Android app's build asks for, in either flavor, at the version shipped", () => {
  const notices = text("THIRD_PARTY_NOTICES.md");
  const flat = notices.replace(/\s+/g, " ");
  const { packages } = JSON.parse(readFileSync(join(REPO, "pill/mobile/package-lock.json"), "utf8"));
  for (const name of ["@capacitor/android", "@capacitor/ios"]) {
    const { version } = packages[`node_modules/${name}`];
    assert.match(flat, new RegExp(`\`${name}\` ${version.replaceAll(".", "\\.")}(?![\\d.]*\\d)`), `${name} ${version}`);
  }
  // The libraries Capacitor's own build adds are held to the installed package by pill/mobile's store-hardening test.
  const android = join(REPO, "pill/mobile/android");
  const build = readFileSync(join(android, "app/build.gradle.kts"), "utf8");
  const variables = readFileSync(join(android, "variables.gradle"), "utf8");
  const shipped = shippedLibraries(build).map((l) => l.name);
  for (const name of ["androidx.core:core", "com.google.crypto.tink:tink-android", "com.google.firebase:firebase-messaging", "com.squareup.okhttp3:okhttp"]) assert.ok(shipped.includes(name), name);
  assert.ok(!shipped.includes("junit:junit"), "a test's own library is not shipped");
  assert.deepEqual(missingNotices(notices, build, variables), []);
  // What is in them under another licence, or with a NOTICE, whose terms ask for its words.
  for (const words of [
    "Copyright 2011 The LibYuv Project Authors. All rights reserved. Redistribution and use in source and binary forms",
    "Copyright 2008 Google Inc. All rights reserved. Redistribution and use in source and binary forms",
    "MIT License Copyright (c) 2017-present Drifty Co. Permission is hereby granted",
    "Copyright 2015 The Chromium Authors Redistribution and use in source and binary forms",
    "Checker Framework qualifiers Copyright 2004-present by the Checker Framework developers MIT License: Permission is hereby granted",
    "# Notices for Eclipse Jakarta Dependency Injection",
  ]) assert.ok(flat.includes(`~~~~text ${words}`), words);
  assert.match(flat, /kotlinx\.coroutines library\. Copyright 2016-2025 JetBrains s\.r\.o and contributors ~~~~/);
  assert.match(flat, /kotlinx\.atoimcfu library\. Copyright 2017 JetBrains s\.r\.o and respective authors and developers ~~~~/, "atomicfu's, spelled as upstream has it");
});

test("a library asked for by one flavor, a platform or another version is not passed over", () => {
  const block = (...lines) => `dependencies {\n${lines.map((l) => `    ${l}\n`).join("")}}\n`;
  const variables = "ext {\n    aVersion = '1.2.0'\n}\n";
  const notices = "`androidx.a:a` 1.2.0, `androidx.b:b`\n2.0.";
  const missing = (...lines) => missingNotices(notices, block(...lines), variables);
  assert.deepEqual(missing('implementation("androidx.a:a:${libVersion("aVersion")}")', "implementation \"androidx.a:a:$aVersion\"", "api 'androidx.b:b:2.0' // why", '"playImplementation"(platform("androidx.b:b:2.0"))', 'implementation(project(":capacitor-android"))'), []);
  assert.deepEqual(missing('"playImplementation"("androidx.c:c:1.0")', 'fossImplementation("androidx.d:d")', 'releaseRuntimeOnly("androidx.a:a:1.2")'), ["androidx.c:c 1.0", "androidx.d:d", "androidx.a:a 1.2"]);
  assert.deepEqual(missing('implementation("androidx.a:a:${libVersion("gone")}")'), ["androidx.a:a: no gone in variables.gradle"]);
  assert.deepEqual(missing('testImplementation("junit:junit:4")', 'androidTestImplementation("androidx.e:e:1")', 'compileOnly("androidx.f:f:1")', '// implementation("androidx.g:g:1")'), []);
  for (const line of ['add("playImplementation", "androidx.c:c:1.0")', "implementation(libs.androidx.c)", 'implementation(group = "androidx.c", name = "c", version = "1.0")']) assert.throws(() => missing(line), /not read here/, line);
});

test("a library in a second top-level dependencies block is not passed over", () => {
  const first = 'dependencies {\n    implementation("androidx.a:a:1.0")\n}\n';
  const rest = '\nandroid {\n    namespace = "a"\n}\n\n';
  const missing = (second) => missingNotices("`androidx.a:a` 1.0", first + rest + second, "");
  assert.deepEqual(missing(first), []);
  assert.deepEqual(missing('dependencies {\n    "fossImplementation"("androidx.b:b:2.0")\n}\n'), ["androidx.b:b 2.0"]);
  assert.deepEqual(missing('dependencies{\n    implementation("androidx.b:b:2.0")\n}\n'), ["androidx.b:b 2.0"], "however it is spaced");
  for (const second of ['dependencies { implementation("androidx.b:b:2.0") }\n', 'dependencies.add("implementation", "androidx.b:b:2.0")\n']) assert.throws(() => missing(second), /not read here/, second);
});
