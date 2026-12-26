// The licence texts and notices the app ships (public/licenses, Vite's dist/licenses): every one there, each its
// source's bytes (pill/scripts/client-licenses.mjs), and the notices holding what the licences ask to travel with it.
import assert from "node:assert/strict";
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { STANDARD_TEXTS, copies, problems } from "../../../scripts/client-licenses.mjs";

const APP = resolve(fileURLToPath(new URL("..", import.meta.url)));
const REPO = resolve(APP, "../../..");
const LICENSES = join(APP, "public/licenses");
const text = (name) => readFileSync(join(LICENSES, name), "utf8");

// Said here too, not read off the folders the script looks in, so a source dropped with its copy is seen.
const OFL = [
  "OFL-ArimoCF.txt", "OFL-AtkinsonHyperlegibleNext.txt", "OFL-Caladea.txt", "OFL-Carlito.txt", "OFL-CelebornCF.txt", "OFL-FiraCode.txt",
  "OFL-IBMPlexMono.txt", "OFL-InstrumentSans.txt", "OFL-Inter.txt", "OFL-IntosCF.txt", "OFL-IntosDisplayCF.txt", "OFL-JetBrainsMono.txt",
  "OFL-Liberation.txt", "OFL-Newsreader.txt", "OFL-TinosCF.txt",
  "LICENSE-Caladea.txt", "LICENSE-Carlito.txt", "LICENSE-Liberation.txt", "LICENSE-Vazirmatn.txt",
];
const OTHERS = ["EPL-2.0.txt", "LICENSE-Apache-2.0.txt", "LICENSE-GPL-3.0.txt", "LICENSE-LGPL-3.0.txt", "LICENSE-Unicode-3.0.txt", "LICENSE-cmaps.txt", "LICENSE-standard-fonts.txt", "NOTICE", "NOTICE.txt", "THIRD_PARTY_NOTICES.md"];

test("public/licenses holds every licence text and notice, each its source's bytes", () => {
  assert.deepEqual(problems(), []);
  assert.deepEqual(readdirSync(LICENSES).sort(), [...OFL, ...OTHERS].sort());
  for (const name of OFL) assert.match(text(name), /SIL OPEN FONT LICENSE\s+Version 1\.1/i, name);
  assert.match(text("LICENSE-Apache-2.0.txt"), /Apache License\s+Version 2\.0, January 2004/);
  assert.match(text("EPL-2.0.txt"), /^Eclipse Public License - v 2\.0\n/);
  assert.match(text("LICENSE-Unicode-3.0.txt"), /^UNICODE LICENSE V3\n\nCOPYRIGHT AND PERMISSION NOTICE\n/);
  assert.match(text("LICENSE-GPL-3.0.txt"), /GNU GENERAL PUBLIC LICENSE\s+Version 3, 29 June 2007/);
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

test("THIRD_PARTY_NOTICES.md has IronCalc's Unicode notice as its package gives it", { skip: existsSync(join(APP, "node_modules")) ? false : "no node_modules (npm ci)" }, () => {
  const given = readFileSync(join(APP, "node_modules/@ironcalc/wasm-xlsx/THIRD-PARTY-NOTICES.md"), "utf8");
  const notice = /### Unicode CLDR locale data\n[^]*?```text\n([^]*?)\n```/.exec(given)?.[1];
  assert.match(notice ?? "", /^UNICODE LICENSE V3\n/);
  assert.ok(text("THIRD_PARTY_NOTICES.md").includes(`\n~~~~text\n${notice}\n~~~~\n`));
});

test("THIRD_PARTY_NOTICES.md names each of Pierre's packages, AndroidX Browser and ZXing at the version shipped", () => {
  const notices = text("THIRD_PARTY_NOTICES.md").replace(/\s+/g, " ");
  const { packages } = JSON.parse(readFileSync(join(APP, "package-lock.json"), "utf8"));
  const pierre = Object.entries(packages).filter(([at]) => /(^|\/)node_modules\/@pierre\/[^/]+$/.test(at));
  assert.ok(pierre.length >= 7);
  for (const [at, { version }] of pierre) {
    const name = at.replace(/^.*node_modules\//, "");
    assert.match(notices, new RegExp(`\`${name}\` (?:[\\d.]+ and )?${version.replaceAll(".", "\\.")}(?![\\d.]*\\d)`), `${name} ${version}`);
  }
  const gradle = readFileSync(join(REPO, "pill/mobile/android/variables.gradle"), "utf8");
  const browser = /androidxBrowserVersion = '([\d.]+)'/.exec(gradle)[1];
  assert.ok(notices.includes(`\`androidx.browser:browser\` ${browser},`), `androidx.browser ${browser}`);
  const zxing = /zxingCoreVersion = '([\d.]+)'/.exec(gradle)[1];
  assert.ok(notices.includes(`\`com.google.zxing:core\` ${zxing},`), `zxing ${zxing}`);
});
