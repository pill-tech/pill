// Builds `pill-agent.mjs`: `src/` and the parts of `pill/client/sync` it is built on, as one ES module for Node 20
// with no imports but Node's own. The built file is committed, since the hub and pill.link serve it as it is;
// `--check` fails when it is not what the sources build; `--inputs` only prints the files it is built from, as JSON.

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { build } from "esbuild";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "pill-agent.mjs");
const { version } = JSON.parse(readFileSync(join(here, "package.json"), "utf8"));

const { outputFiles, metafile } = await build({
  absWorkingDir: here,
  entryPoints: ["src/main.ts"],
  bundle: true,
  write: false,
  metafile: true,
  format: "esm",
  platform: "node",
  target: "node20",
  charset: "utf8",
  legalComments: "none",
  loader: { ".md": "text" },
  define: { AGENT_VERSION: JSON.stringify(version) },
  banner: {
    js: [
      "#!/usr/bin/env node",
      "// pill-agent: connects an external agent to a Pill hub. Built from pill/agent-skill/src by build.mjs; do not edit.",
      "// https://github.com/pill-tech/pill, MIT license.",
    ].join("\n"),
  },
});

const foreign = Object.keys(metafile.inputs).filter((path) => path.includes("node_modules"));
if (foreign.length) throw new Error(`pill-agent.mjs has no dependencies, but this build took in ${foreign.join(", ")}`);

const built = outputFiles[0].text;
if (process.argv.includes("--inputs")) {
  console.log(JSON.stringify(Object.keys(metafile.inputs)));
} else if (process.argv.includes("--check")) {
  let kept = "";
  try {
    kept = readFileSync(out, "utf8");
  } catch {
    // Not built yet: said below.
  }
  if (kept !== built) {
    console.error("pill-agent.mjs is not what src/ builds: run `npm run build` in pill/agent-skill and commit it.");
    process.exit(1);
  }
} else {
  writeFileSync(out, built, { mode: 0o755 });
  console.log(`pill-agent.mjs ${version}: ${(built.length / 1024).toFixed(0)} KiB`);
}
