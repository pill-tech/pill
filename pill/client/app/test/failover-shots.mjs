// Pictures of a failover chain said short (itm_01MAJJHHSFGSF9CDMNDTWDKQF9), for the UI Quality Gate and the owner's
// sign-off: the real app on a real hub with four cloud sandbox providers tried in order. The composer's place chip
// alone (a project) and beside the model (Home), the open "Where it runs", Places' "Where new runs start", a project's
// Roles with a role's sheet, a task's one-off target, and the places in a project's settings; at the desktop (1440x900, a mouse), a tablet (834x1194, a
// finger) and a phone (390x844, a finger), each in Dark (ink) and Light (paper). Not a test: failover-picker.test.mjs
// holds the words. Needs target/release/pill-hub.
// CHROME=… node test/failover-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { addChain, must, rows } from "./failover-world.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const out = resolve(process.argv[2] ?? "shots/failover");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const CHIP = `document.querySelector('.comp .pkc.plc')`;
const PLACES = `document.querySelector('.main .pjp .ppl')`;
const SHEET = `document.querySelector('.u-sheet.rl-sh')`;
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
let failed = 0;

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, quiet: true });
  let chain = null;
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: view === "phone" });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    chain = addChain(app.hub);
    must(app.hub, "workspace.set_target", { target: "sandbox:auto" });
    const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project" && app.world.projects.includes(r.scope.project));
    const project = hive.scope.project;
    must(app.hub, "role.update", { role: hive.id, target: "sandbox:auto" });
    const outcome = rows(app.hub, "outcome").find((o) => o.project === project && o.state !== "closed");
    const TASK = "Try the build in three places";
    must(app.hub, "item.file", { project, outcome: outcome.id, title: TASK, target: `sandbox:${chain.ids["boat.dev"]},${chain.ids["Home Sandbox"]},${chain.ids["Home Sandbox Heavy 1"]}`, auto_dispatch: false });
    const item = rows(app.hub, "item").find((i) => i.title === TASK);

    for (const m of ["ink", "paper"]) {
      const tag = `${view}-${width}x${height}-${m === "ink" ? "dark" : "light"}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${m}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${m}' && __pill.the().status.caughtUp`, 30_000);
      if (finger) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] });
      // The screen as it stands, or `box` (an element) with 16 round it, drawn twice as large so 11px words can be read.
      const shot = async (name, box = "") => {
        await wait(500);
        const clip = { x: 0, y: 0, width, height, scale: box ? 2 : 1 };
        if (box) {
          const r = await app.run(`(() => { const r = (${box}).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
          clip.x = Math.max(0, r.x - 16);
          clip.y = Math.max(0, r.y - 16);
          clip.width = Math.min(width - clip.x, r.w + 32);
          clip.height = Math.min(height - clip.y, r.h + 32);
        }
        const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false, clip });
        writeFileSync(join(out, `${tag}-${name}.png`), Buffer.from(data, "base64"));
        console.log(`shot ${tag}-${name}`);
      };
      const scene = async (name, f) => {
        try {
          await f();
        } catch (e) {
          failed++;
          console.log(`FAIL ${tag}-${name}: ${String(e?.message ?? e).slice(0, 300)}`);
          await shot(`${name}-FAILED`).catch(() => {});
        }
      };
      const chip = () => app.until(`!!${CHIP}?.querySelector('.u-mp-place-b')`, 25_000);

      for (const [name, at] of [["1-project-chip", { project, screen: { kind: "new" } }], ["2-home-chip", { project: null, screen: { kind: "new" } }]]) {
        await scene(name, async () => {
          await app.run(`__pill.go(${J(at)})`);
          await chip();
          await app.run(`document.activeElement?.blur(); true`);
          await shot(name);
          await shot(`${name}-close`, `document.querySelector('.comp')`);
          await app.run(`${CHIP}.click()`);
          await app.until(`document.querySelectorAll('.pkp.plp .u-mp-place-b').length === 2`, 10_000);
          await shot(`${name}-open`);
          await shot(`${name}-open-close`, `document.querySelector('.pkp.plp')`);
          await app.run(`${CHIP}.click()`);
          await app.until(`!document.querySelector('.pkp.plp')`, 5_000);
        });
      }
      await scene("3-places", async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: [] } })`);
        await app.until(`document.querySelector('#pl-def-t')?.value === 'sandbox:auto'`, 20_000);
        await app.run(`document.querySelector('#pl-def').scrollIntoView({ block: 'center' }); true`);
        await shot("3-places");
        await shot("3-places-close", `document.querySelector('#pl-def')`);
      });
      await scene("4-roles", async () => {
        await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
        await app.until(`!!document.querySelector('.rlp .rl-sum-ch') && document.querySelectorAll('.rlp .rl-at select').length > 1`, 20_000);
        await shot("4-roles");
        await shot("4-roles-close", `document.querySelector('.rlp .rl-sum')`);
        await app.run(`[...document.querySelectorAll('.rlp button')].find((b) => /^Edit /.test(b.getAttribute('aria-label') ?? '') && !/hive/i.test(b.getAttribute('aria-label'))).click()`);
        await app.until(`!!${SHEET}?.querySelector('.rl-at select')`, 10_000);
        await app.run(`${SHEET}.querySelector('.rl-at').scrollIntoView({ block: 'center' }); true`);
        await shot("5-role-sheet");
        await shot("5-role-sheet-close", `${SHEET}.querySelector('.rl-at').parentElement.parentElement`);
        await app.run(`[...${SHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
        await app.until(`!${SHEET}`, 10_000);
      });
      await scene("6-task", async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)}, item: ${J(item.id)} } })`);
        await app.until(`!!document.querySelector('.tk-target .u-mp-place-b')`, 25_000);
        await shot("6-task");
        await shot("6-task-close", `document.querySelector('.tk-target').parentElement`);
      });
      await scene("7-project-places", async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
        await app.until(`!!${PLACES}?.querySelector('.ppr .u-mp-place-b') && ${PLACES}.querySelectorAll('.ppr').length > 5`, 25_000);
        await wait(700);
        await app.run(`${PLACES}.scrollIntoView({ block: 'center' }); true`);
        await shot("7-project-places");
        await shot("7-project-places-close", PLACES);
      });
    }
  } catch (e) {
    failed++;
    console.log(`FAIL ${view}: ${String(e?.message ?? e).slice(0, 400)}`);
  } finally {
    chain?.done();
    await app.close();
  }
}
console.log(failed ? `${failed} failed` : "all drawn");
process.exit(failed ? 1 : 0);
