#!/usr/bin/env node
// Writes the script the desktop shell's hidden view is given (`src/deliverables/library/offstage.frame.ts`), built as the
// app's own build makes it and put as the app puts it (`inlineScript`), for the desktop's tests to run in the real web
// views (`pill/desktop/src/offstage/engine.rs`, which reads it from `PILL_TEST_OFFSTAGE_FRAME`):
//
//   node tools/offstage-frame.mjs <file>

import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const [to] = process.argv.slice(2);
if (!to) {
  console.error("usage: node tools/offstage-frame.mjs <file>");
  process.exit(2);
}
const src = (path) => JSON.stringify(resolve(APP, "src", path));
const dir = mkdtempSync(join(tmpdir(), "pill-offstage-frame-"));
try {
  const entry = join(dir, "entry.ts");
  // The address stands for the script, as in `offstage.ts`: it is one file by itself, whatever else is built with it.
  writeFileSync(entry, `export { inlineScript } from ${src("wiki/diagramFrame.ts")};\nexport { default as address } from ${JSON.stringify(`${resolve(APP, "src/deliverables/library/offstage.frame.ts")}?worker&url`)};\n`);
  const made = await build({
    configFile: false,
    logLevel: "warn",
    root: APP,
    publicDir: false,
    worker: { format: "es" },
    build: { write: false, minify: true, target: "es2022", modulePreload: false, rolldownOptions: { input: entry, preserveEntrySignatures: "strict", output: { entryFileNames: "bundle.js" } } },
  });
  const files = (Array.isArray(made) ? made[0] : made).output;
  const text = (file) => String(file.type === "chunk" ? file.code : file.source);
  const scripts = files.filter((file) => /offstage\.frame[^/]*\.js$/.test(file.fileName));
  if (scripts.length !== 1) throw new Error(`one frame script was to be built, not ${scripts.length}: ${files.map((file) => file.fileName).join(", ")}`);
  const bundle = join(dir, "bundle.mjs");
  writeFileSync(bundle, text(files.find((file) => file.fileName === "bundle.js")));
  const { inlineScript } = await import(bundle);
  const script = inlineScript(text(scripts[0]));
  writeFileSync(resolve(to), script);
  console.error(`the frame's script: ${script.length} characters`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
