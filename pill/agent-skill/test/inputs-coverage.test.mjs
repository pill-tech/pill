// Every file this package is built from, checked against or tested with plans its check in the merge train
// (`touchesAgentSkill`), so none can change and leave pill-agent.mjs behind. Here and not in the train's own tests,
// which a branch that adds an import does not run. One file is left out, and what it imports: pill-merge-train.mjs, which
// this test imports. A change to either runs the train's own tests, which hold it to what this one needs of it.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { build } from "esbuild";

import { AGENT_SKILL_PKG, touchesAgentSkill } from "../../scripts/pill-merge-train.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const pkg = join(here, "..");
const root = join(pkg, "../..");
const TRAIN = join(root, "pill/scripts/pill-merge-train.mjs");
const node = (...args) => execFileSync(process.execPath, args, { cwd: pkg, encoding: "utf8" });
/** Paths as esbuild and tsc give them, from the package or absolute, as the repository's; none of node_modules. */
const inRepo = (paths) => paths.map((p) => relative(root, resolve(pkg, p)).split(sep).join("/")).filter((p) => !p.includes("node_modules/"));

function covered(files, how) {
  const missed = files.filter((file) => !touchesAgentSkill(file));
  assert.deepEqual(missed, [], `${how}: touchesAgentSkill in pill/scripts/pill-merge-train.mjs must say so`);
}

test("every file bundled into pill-agent.mjs plans this package's check", () => {
  const files = inRepo(JSON.parse(node("build.mjs", "--inputs")));
  for (const file of [`${AGENT_SKILL_PKG}/src/main.ts`, `${AGENT_SKILL_PKG}/SKILL.md`, "pill/client/sync/src/frames.ts"]) assert.ok(files.includes(file), `${file} in ${files.join()}`);
  covered(files, "bundled into pill-agent.mjs");
});

test("so does every file typechecked with it, those imported for their types alone too", () => {
  const files = inRepo(node("node_modules/typescript/bin/tsc", "-p", ".", "--listFilesOnly").split(/\r?\n/).filter(Boolean));
  assert.ok(files.includes(`${AGENT_SKILL_PKG}/src/env.d.ts`), files.join());
  covered(files, "typechecked by tsc -p .");
});

test("and every file its tests import or load", async () => {
  const names = readdirSync(here).filter((n) => n.endsWith(".mjs"));
  const entryPoints = new Set(names.map((name) => `test/${name}`));
  for (const name of names) {
    for (const [, path] of readFileSync(join(here, name), "utf8").matchAll(/\bload\("([^"]+)"\)/g)) entryPoints.add(path);
  }
  assert.ok(entryPoints.has("src/pair.ts"), [...entryPoints].join());
  const { metafile } = await build({ absWorkingDir: pkg, entryPoints: [...entryPoints], bundle: true, write: false, metafile: true, outdir: "out", format: "esm", platform: "node", packages: "external", external: [TRAIN], loader: { ".md": "text" } });
  covered(inRepo(Object.keys(metafile.inputs)), "imported or loaded by a test");
});
