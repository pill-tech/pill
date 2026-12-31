// Pictures of a new project's setup for the owner's visual sign-off (waves/active #44907; UI Quality Gate L2): the real
// app with its pals drawn live in WebGL (SwiftShader), at Desktop 1440x900 (mouse), iPad landscape 1180x820 and portrait
// 820x1180 and phone 390x844 (a finger), Dark and Light. In each: New project with a name typed (no "What this project
// covers"), then Create, landed in its Project setup discussion (the sidebar's Discussions beside it; on the phone, the
// sidebar's drawer is a picture of its own). Each picture's checks are written to notes.txt, FAIL lines first; it
// exits 1 when one fails. Not a test (npm test runs test/*.test.mjs only).
//   CHROME=… node test/project-setup-shots.mjs <folder> [--dist <built app>]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { LIVE } from "./pillpal.mjs";
import { MEASURE, SHEET, layoutFaults } from "./new-project-layout.mjs";
import { TEAM } from "./np-team.mjs";

const args = process.argv.slice(2);
const di = args.indexOf("--dist");
const dist = di >= 0 ? resolve(args[di + 1]) : "";
const out = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist") ?? "/tmp/project-setup-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const checks = [];
const notes = [];
const check = (what, ok, data) => checks.push(`${ok ? "PASS" : "FAIL"} ${what}${ok ? "" : `: ${J(data)}`}`);
const PALS = `[...document.querySelectorAll('.np-pal canvas.pps-cv')]`;
const IDLE = `(() => { const c = ${PALS}; return c.length === 2 && !!window.__pillStage && c.every((cv) => { const p = __pillStage.pose(cv); return p && p.frames > 1 && p.clip === 'idle' && !cv.parentElement.classList.contains('pps-jump'); }); })()`;
const typeIn = (sel, value) => `(() => { const i = ${SHEET}.querySelector(${J(sel)}); if (!i) return false; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(value)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
// What the thread on screen shows of its setup discussion `id`: its title, its system rows (each folded or open, and
// whether its words are drawn), and where the sidebar lists it.
const setupFacts = (id) => `(() => {
  const t = document.querySelector('.th h1')?.textContent.trim() ?? null;
  const sys = [...document.querySelectorAll('.th .msgs .sys')].map((e) => ({ said: e.textContent.trim().slice(0, 60), open: e.hasAttribute('data-open'), body: !!e.querySelector('.sys-body') }));
  const sections = [...document.querySelectorAll('section[aria-label]')].map((s) => s.getAttribute('aria-label'));
  const row = document.querySelector('li.trw[data-thread-id=${J(id)}]');
  const rowIn = row?.closest('section[aria-label]')?.getAttribute('aria-label') ?? null;
  // The project's Discussions, or Working while its turn runs: never Agent discussions.
  return { t, sys, listed: rowIn === 'Discussions' || rowIn === 'Working', rowIn, sections, unlisted: document.querySelector('.th-unl')?.textContent.trim() ?? null, hash: location.hash };
})()`;
// A system row's words start with what a screen reader is told it is ("System message: "), then its summary.
const opening = (f) => f.sys.find((x) => x.said.includes("Project setup started"));
const landedOk = (f) => f.t === "Project setup" && !!opening(f) && f.listed;
/**
 * Waits until the setup discussion `id` is on screen as it should be; else fails with what was there. The thread is a
 * virtual list held at its end while its turn writes (follow.ts), let go of by a reader's own input alone: a turn the
 * demo's node runs at once can carry the opening out of the rows drawn, and a scroll set by script is put back. So it
 * scrolls up as a reader does, with the wheel over the thread, until the opening is drawn.
 */
const landed = async (app, id, ms = 30_000, sidebar = true) => {
  const end = Date.now() + ms;
  let f;
  while (Date.now() < end) {
    f = await app.run(setupFacts(id));
    if (f && landedOk({ ...f, listed: f.listed || !sidebar })) return f;
    const at = await app.run(`(() => { const r = document.querySelector('.th .msgs')?.getBoundingClientRect(); return r && r.height > 0 ? { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) } : null; })()`);
    if (at) await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: -4000 });
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`not landed in Project setup: ${JSON.stringify(f)}`);
};

const VIEWS = [
  { view: "desktop", width: 1440, height: 900, finger: false },
  { view: "ipad-landscape", width: 1180, height: 820, finger: true },
  { view: "ipad-portrait", width: 820, height: 1180, finger: true },
  { view: "phone", width: 390, height: 844, finger: true },
];
// The layout's own rules are the New project sheet's 620 wide at the tablets it was measured at; the iPad sizes here
// are the owner's, so only what this change is about is held to them: no field for what the project covers.
const ours = (faults) => faults.filter((f) => /what the project covers|no sheet/.test(f));

let n = 0;
for (const v of VIEWS) {
  const { view, width, height, finger } = v;
  const app = await openApp({ width, height, webgl: true, realistic: true, hover: !finger, ...(dist ? { dist } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const media = finger ? ["none", "coarse"] : ["hover", "fine"];
    for (const [mode, theme] of [
      ["ink", "dark"],
      ["paper", "light"],
    ]) {
      const name = `${view}-${theme}`;
      try {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: media[0] }, { name: "pointer", value: media[1] }, { name: "any-hover", value: media[0] }, { name: "any-pointer", value: media[1] }] });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
        await app.run(`__pill.the().until((s) => !!s.member)`);

        // 1. New project, a name typed.
        await app.run(`location.hash = '#/settings/projects/add', true`);
        await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role .nst').length === 2`, 20_000);
        await app.until(IDLE, 60_000).catch(() => null);
        const title = `Harbor guides ${++n}`;
        await app.run(typeIn(".np-name", title));
        await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`);
        await wait(900);
        await app.until(IDLE, 20_000).catch(() => null);
        const m = await app.run(MEASURE);
        check(`${name}: New project has no field for what the project covers`, ours(layoutFaults(m, v)).length === 0 && !m.covers, m?.covers);
        check(`${name}: Set up with an agent kept`, await app.run(`[...${SHEET}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Set up with an agent')`), null);
        await app.shot(join(out, `${name}-1-new-project.png`));

        // 2. Create: landed in its Project setup discussion.
        await app.run(`${SHEET}.querySelector('.np-create').click()`);
        const hash = await app.until(`!${SHEET} && /^#\\/p\\/prj_[^/]+\\/t\\/thr_[^/]+$/.test(location.hash) ? location.hash : null`, 20_000);
        const [, project, setup] = hash.match(/^#\/p\/([^/]+)\/t\/([^/]+)$/);
        const f = await landed(app, setup, 20_000, view !== "phone").catch(async (e) => ({ failed: String(e.message).slice(0, 600) }));
        check(`${name}: landed in Project setup, opened by "Project setup started", no Reply or pin`, !f.failed && f.unlisted === null, f);
        check(`${name}: the hub's opening is folded (no instructions shown)`, !f.failed && !opening(f).open && !opening(f).body, f);
        await wait(700);
        if (view !== "phone") {
          const listed = await app.until(`!!document.querySelector('section[aria-label="Discussions"] li.trw[data-thread-id=${J(setup)}], section[aria-label="Working"] li.trw[data-thread-id=${J(setup)}]')`, 10_000).then(() => true, () => false);
          check(`${name}: listed under the sidebar's Discussions`, listed, null);
        }
        await app.shot(join(out, `${name}-2-project-setup.png`));

        // On the phone, the sidebar is a drawer of its own: its Discussions, the setup discussion in them.
        if (view === "phone") {
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
          const BACK = `document.querySelector('.main .u-cr .u-cr-it[data-parent]>.u-cr-a')`;
          await app.until(`!!document.querySelector('.app.side') || !!${BACK}`, 20_000).catch(() => null);
          await app.run(`(document.querySelector('.app.side') || ${BACK}?.click(), true)`);
          const listed = await app.until(`!!document.querySelector('section[aria-label="Discussions"] li.trw[data-thread-id=${J(setup)}], section[aria-label="Working"] li.trw[data-thread-id=${J(setup)}]')`, 15_000).then(() => true, () => false);
          check(`${name}: listed under the drawer's Discussions`, listed, null);
          await wait(500);
          await app.shot(join(out, `${name}-3-discussions.png`));
        }
        notes.push(`${name}: project ${project}, setup ${setup}`);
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
if (fails.length) {
  console.log(fails.join("\n"));
  process.exit(1);
}
