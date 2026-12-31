// Pictures of New project for the owner's visual sign-off (itm_01MAC1VXYFHXX1ACW7J2S0RGXX, waves/active #43105; UI
// Quality Gate L2): the real app with its pals drawn live in WebGL (SwiftShader), the workspace's model a real one,
// at Desktop 1440x900 (mouse), iPad landscape 1194x834 (the owner's report), iPad portrait 834x1194 and phone 390x844
// (all three a finger), Dark and Light; then iPad landscape Dark filled in (an icon, a name, a long
// model and effort). Each picture's layout is read too (new-project-layout.mjs) and written to notes.txt, FAIL lines
// first; it exits 1 when a check fails. Not a test (npm test runs test/*.test.mjs only).
//   CHROME=… node test/new-project-clean-shots.mjs <folder> [--dist <built app>]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { LIVE } from "./pillpal.mjs";
import { MEASURE, SHEET, VIEWS, layoutFaults } from "./new-project-layout.mjs";
import { TEAM } from "./np-team.mjs";

const args = process.argv.slice(2);
const di = args.indexOf("--dist");
const dist = di >= 0 ? resolve(args[di + 1]) : "";
const out = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist") ?? "shots/new-project-clean");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const notes = [];
const check = (what, ok, data) => checks.push(`${ok ? "PASS" : "FAIL"} ${what}${ok ? "" : `: ${J(data)}`}`);
const PALS = `[...document.querySelectorAll('.np-pal canvas.pps-cv')]`;
const IDLE = `(() => { const c = ${PALS}; return c.length === 2 && !!window.__pillStage && c.every((cv) => { const p = __pillStage.pose(cv); return p && p.frames > 1 && p.clip === 'idle' && !cv.parentElement.classList.contains('pps-jump'); }); })()`;
const typeIn = (sel, value) => `(() => { const i = ${SHEET}.querySelector(${J(sel)}); if (!i) return false; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(value)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
// The demo's models are named as people read them (demo/seed.mjs: "Opus 5.5" on Claude Code). Filled in, the workspace's
// model is a long one at Extra high (`xhigh`), added for the picture, so the line is tried at its longest.
const LONG = "Claude Opus 5.5 Extended Context";
const answer = (send) => `${send}.answer.then((a) => a, (e) => ({ ok: false, error: String(e) }))`;
const addLong = answer(`__pill.the().send("model.add", { name: ${J(LONG)}, names: { harnesses: [{ harness: "claude-code", name: "claude-opus-5-5" }] }, efforts: ["High", "xhigh"] })`);
const setModel = (filled) => answer(`__pill.the().send("workspace.set_default_model", ${J(filled ? { model: LONG, harness: "claude-code", effort: "xhigh" } : { model: "Opus 5.5", harness: "claude-code", effort: "High" })})`);
const chips = `[...${SHEET}.querySelectorAll('.np-role .u-mp-chip')].map((c) => c.textContent.trim())`;

for (const v of VIEWS) {
  const { view, width, height, finger } = v;
  const app = await openApp({ width, height, webgl: true, realistic: true, hover: !finger, ...(dist ? { dist } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const media = finger ? ["none", "coarse"] : ["hover", "fine"];
    const states = [
      ["ink", "dark", false],
      ["paper", "light", false],
      ...(view === "ipad-landscape" ? [["ink", "dark", true]] : []),
    ];
    for (const [mode, theme, filled] of states) {
      const name = `${view}${filled ? "-filled" : ""}-${theme}`;
      try {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: media[0] }, { name: "pointer", value: media[1] }, { name: "any-hover", value: media[0] }, { name: "any-pointer", value: media[1] }] });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
        await app.run(`__pill.the().until((s) => !!s.member)`);
        if (filled) {
          // Added, or already there from an earlier run of the same hub: either way the long model is in the set.
          const added = await app.run(addLong);
          check(`${name}: the long model added`, added?.ok === true || /exist/i.test(J(added) ?? ""), added);
          notes.push(`${name}: long model added: ${J(added)}`);
        }
        const set = await app.run(setModel(filled));
        check(`${name}: the workspace's model set`, set?.ok === true, set);
        notes.push(`${name}: default model set: ${J(set)}`);
        await app.run(`location.hash = '#/settings/projects/add', true`);
        await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role .nst').length === 2`, 20_000);
        const live = await app.until(IDLE, 60_000).then(() => true, () => false);
        check(`${name}: both pals drawn live and at rest`, live, await app.run(`${PALS}.length`));
        if (filled) {
          await app.run(typeIn(".np-name", "Harbor launch"));
          await app.run(`${SHEET}.querySelector('.np-tile').click()`);
          if (await app.until(`document.querySelectorAll('.np-ik .ikc').length > 2`, 5_000).then(() => true, () => false)) {
            await app.run(`[...document.querySelectorAll('.np-ik .ikc')].find((b) => b.getAttribute('aria-label') === 'Leaf')?.click()`);
            await app.until(`!document.querySelector('.np-ik .ikc')`, 5_000).catch(() => null);
          }
        }
        await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`);
        await wait(900);
        await app.until(IDLE, 20_000).catch(() => null);
        const m = await app.run(MEASURE);
        const f = layoutFaults(m, v);
        check(`${name}: layout`, f.length === 0, f);
        const said = await app.run(chips);
        check(`${name}: each role's chip names a real model`, said.length === 2 && said.every((t) => /opus/i.test(t)), said);
        if (filled) check(`${name}: the long model and effort on one line with the limit`, Math.abs(m.workhorse.chipTop - m.workhorse.stTop) <= 2 && Math.abs(m.hive.chipTop - m.hive.stTop) <= 2, { hive: m.hive, workhorse: m.workhorse });
        notes.push(`${name}: chips ${J(said)}; ${J(m)}`);
        await app.shot(join(out, `${name}.png`));
      } catch (e) {
        check(`${name}: drawn`, false, String(e?.message ?? e).slice(0, 400));
      }
    }
  } finally {
    await app.close();
  }
}

const fails = checks.filter((c) => c.startsWith("FAIL"));
writeFileSync(join(out, "notes.txt"), [...fails, ...checks.filter((c) => c.startsWith("PASS")), "", ...notes].join("\n") + "\n");
console.log(`${checks.length - fails.length}/${checks.length} checks pass; pictures in ${out}`);
for (const c of fails) console.log(c);
process.exit(fails.length ? 1 : 0);
