// Pictures and geometry of Compare with a long proposal summary (waves/active #77180; the 4-layer UI gate's layer 3): a
// workbook's proposal at the gate's five sizes, in Dark and in Light. Not a test: compare-head-browser.test.mjs is.
//
//   CHROME=… [COMPARE_DIST=<another build>] node test/compare-head-shots.mjs <folder>
//
// Writes <size>-<mode>.png and geometry.json (what each picture measured).

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { SIZES, openCompare } from "./compare-head-probe.mjs";

const out = resolve(process.argv[2] ?? "compare-head-shots");
mkdirSync(out, { recursive: true });
const all = {};
for (const touch of [false, true]) {
  const c = await openCompare({ touch, dist: process.env.COMPARE_DIST ? resolve(process.env.COMPARE_DIST) : "" });
  try {
    for (const mode of ["dark", "light"]) {
      await c.theme(mode);
      for (const d of SIZES.filter((x) => !!x.touch === touch)) {
        await c.size(d);
        await c.compare();
        const name = `${d.name}-${mode}`;
        all[name] = await c.read();
        await c.app.shot(join(out, `${name}.png`));
        console.log(`shot ${name}`);
      }
    }
  } finally {
    await c.app.close();
  }
}
writeFileSync(join(out, "geometry.json"), JSON.stringify(all, null, 1));
