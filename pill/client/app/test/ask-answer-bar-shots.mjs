// The foot of an open ask and an open notice on the running app, for the UI gate's visual pass: every window of
// ask-answer-bar-lib.mjs in Dark and Light, an ask that offers Always at rest, a tall one scrolled half way under the bar,
// one of two questions, a secret and a notice. Not a test (ask-answer-bar.test.mjs is):
//
//   CHROME=… node test/ask-answer-bar-shots.mjs <folder> [--dist <built app>]
//
// Writes <folder>/<window>-<ask>-<dark|light>.png and <folder>/measures.json (where the bar stands in each).

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { BAR, CELLS, NOTICE_BAR, SECRET_BAR, measure, openAsk, paneOf, seed, setCell } from "./ask-answer-bar-lib.mjs";

const args = process.argv.slice(2);
const distAt = args.indexOf("--dist");
const dist = distAt >= 0 ? resolve(args[distAt + 1]) : undefined;
const out = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist") ?? "ask-answer-bar-shots");
mkdirSync(out, { recursive: true });

const measures = {};
for (const cell of CELLS) {
  const app = await openApp({ width: cell.width, height: cell.height, hover: !cell.finger, ...(dist ? { dist } : {}) });
  try {
    const s = seed(app.hub);
    for (const mode of ["ink", "paper"]) {
      await setCell(app, cell, mode);
      for (const which of ["always", "tall", "multi", "secret", "notice"]) {
        const bar = { secret: SECRET_BAR, notice: NOTICE_BAR }[which] ?? BAR;
        await openAsk(app, cell, s, s[which], `${bar} button`);
        if (which === "tall") await app.run(`(() => { const v = ${paneOf(s.tall)}; v.scrollTop = ${cell.phone ? "v.scrollHeight" : "(v.scrollHeight - v.clientHeight) / 2"}; return new Promise((r) => setTimeout(() => r(true), 300)); })()`);
        const name = `${cell.name}-${which}-${mode === "ink" ? "dark" : "light"}`;
        await app.shot(join(out, `${name}.png`));
        measures[name] = await measure(app, s[which], bar);
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "measures.json"), `${JSON.stringify(measures, null, 1)}\n`);
console.log(`shots: ${Object.keys(measures).length}`);
