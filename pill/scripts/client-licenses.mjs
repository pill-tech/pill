#!/usr/bin/env node
// The licence texts and notices every client ships: pill/client/app/public/licenses, which Vite copies to
// dist/licenses, so the web app, the desktop app and the iOS and Android apps (play and foss) all carry them.
// Each is a byte-for-byte copy of the one kept beside what it covers, or a standard text held to its sha256.
//
//   node pill/scripts/client-licenses.mjs                 write the copies (after a change to a source)
//   node pill/scripts/client-licenses.mjs --check [DIR]   fail when DIR (default: public/licenses; dist/licenses for
//                                                         a build) lacks one, or has one that is empty, changed or
//                                                         of no known source
//
// Offline, no dependencies.
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO = resolve(fileURLToPath(new URL("../..", import.meta.url)));
export const LICENSES_DIR = "pill/client/app/public/licenses";

/** Copies of the repository's own notices. */
export const NOTICES = Object.freeze({
  "THIRD_PARTY_NOTICES.md": "THIRD_PARTY_NOTICES.md",
  NOTICE: "NOTICE",
  // Again, under a name with an extension: Capacitor (iOS and Android) answers a path without one with index.html.
  "NOTICE.txt": "NOTICE",
});

/** Folders of what the client ships, whose licence texts (`OFL-*.txt`, `LICENSE-*.txt`) are copied under their own names. */
export const LICENSED_FOLDERS = Object.freeze([
  "pill/client/app/public/fonts",
  "pill/client/app/src/deliverables/office/fonts",
  "pill/crates/pdf-wasm/assets",
  "pill/crates/pdf-wasm/assets/stamp-fonts",
]);
const LICENSE_TEXT = /^(?:OFL|LICENSE)-.+\.txt$/;

/** Texts kept in public/licenses alone, as their publishers have them, by sha256. */
export const STANDARD_TEXTS = Object.freeze({
  // https://www.eclipse.org/org/documents/epl-2.0/EPL-2.0.txt (elkjs, inside Mermaid's bundle)
  "EPL-2.0.txt": "0becf16567beb77fa252b7664631dd177c8f9a1889e48995b45379c7130e5303",
  // https://www.apache.org/licenses/LICENSE-2.0.txt
  "LICENSE-Apache-2.0.txt": "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
  // https://www.gnu.org/licenses/gpl-3.0.txt and lgpl-3.0.txt: LGPL-3.0 section 4(b) asks for both (libheif-js)
  "LICENSE-GPL-3.0.txt": "3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986",
  "LICENSE-LGPL-3.0.txt": "e3a994d82e644b03a792a930f574002658412f62407f5fee083f2555c5f23118",
  // https://www.unicode.org/license.txt, as of 2026 (ICU4X in F-Office, CLDR data in IronCalc)
  "LICENSE-Unicode-3.0.txt": "e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96",
});

/** Every copy: its name in public/licenses, and the sources (paths in the repository) it must equal. */
export function copies(repo = REPO) {
  const out = new Map(Object.entries(NOTICES).map(([name, source]) => [name, [source]]));
  for (const folder of LICENSED_FOLDERS) {
    for (const name of readdirSync(join(repo, folder)).filter((n) => LICENSE_TEXT.test(n)).sort()) {
      out.set(name, [...(out.get(name) ?? []), `${folder}/${name}`]);
    }
  }
  return out;
}

const read = (path) => {
  try {
    return readFileSync(path);
  } catch (e) {
    if (e.code === "ENOENT") return null;
    throw e;
  }
};

/** What is wrong with the licence texts in `dir`, in words; empty when all are there and right. */
export function problems(dir = join(REPO, LICENSES_DIR), repo = REPO) {
  const out = [];
  const known = copies(repo);
  for (const [name, sources] of known) {
    const copy = read(join(dir, name));
    if (copy === null) out.push(`${name} is missing (a copy of ${sources[0]})`);
    else if (copy.toString("utf8").trim() === "") out.push(`${name} is empty`);
    else for (const source of sources) if (!read(join(repo, source))?.equals(copy)) out.push(`${name} differs from ${source}`);
  }
  for (const [name, sum] of Object.entries(STANDARD_TEXTS)) {
    const text = read(join(dir, name));
    if (text === null) out.push(`${name} is missing`);
    else if (createHash("sha256").update(text).digest("hex") !== sum) out.push(`${name} is not its publisher's text`);
  }
  let held = [];
  try {
    held = readdirSync(dir);
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  for (const name of held.sort()) if (!known.has(name) && !Object.hasOwn(STANDARD_TEXTS, name)) out.push(`${name} has no source`);
  return out;
}

/** Writes every copy. */
export function write(repo = REPO) {
  const dir = join(repo, LICENSES_DIR);
  mkdirSync(dir, { recursive: true });
  for (const [name, sources] of copies(repo)) copyFileSync(join(repo, sources[0]), join(dir, name));
}

function main(args) {
  const check = args[0] === "--check";
  if (check ? args.length > 2 : args.length > 0) {
    console.error("usage: client-licenses.mjs [--check [DIR]]");
    return 2;
  }
  const dir = args[1] ? resolve(args[1]) : join(REPO, LICENSES_DIR);
  if (!check) write();
  const wrong = problems(dir);
  for (const p of wrong) console.error(`FAIL: ${dir}: ${p}`);
  if (wrong.length) {
    console.error("The sources are the originals: change those, then run `node pill/scripts/client-licenses.mjs` and commit the copies.");
    return 1;
  }
  console.log(`client licences: ${copies().size + Object.keys(STANDARD_TEXTS).length} texts, each its source's bytes`);
  return 0;
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = main(process.argv.slice(2));
