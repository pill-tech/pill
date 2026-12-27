// Pictures of where a role runs (waves/active #15651, Slice A) for looking at by eye, as the UI Quality Gate asks: a
// project's Roles page with a fixed role (Hive) and a custom one (Tester) each set to a place of its own beside ones
// that inherit the project's, then the Add a role and Edit Tester sheets with their "Runs on" row, at the desktop
// (1440x900, a mouse), an iPad landscape (1376x1032, a finger: the owner's own frame, #26944), an iPad portrait
// (834x1194, a finger) and a phone (390x844, a finger), each in Ink and Paper. At their longest (#26944): the Hive's
// own place a 60-character machine, the project's inherited place the hub's auto chain (said "Home Sandbox", "+1 failover").
// Not a test.
// CHROME=… node test/role-target-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { addChain } from "./failover-world.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["ipad-landscape", 1376, 1032, true],
  ["ipad-portrait", 834, 1194, true],
  ["phone", 390, 844, true],
];
const LONG_NAME = "Rowan's MacBook Pro — Studio Rack Unit 7 (Long Name Test)";
const COARSE = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];

async function shoot(app, name) {
  await wait(400);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  console.log(`shot ${name}`);
}

async function mode(app, m) {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await wait(250);
}

async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    console.log(`skip ${name}: ${String(e.message).slice(0, 300)}`);
  }
}

const card = (name) => `[...document.querySelectorAll('.rlp .rlc')].find((li) => li.querySelector('.rlh > b')?.textContent === ${J(name)})`;
const sheet = `document.querySelector('.u-sheet.rl-sh')`;

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger });
  let chain = null;
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: finger ? COARSE : [] });
    const project = app.world.projects[0];
    const roles = rows(app.hub, "role").filter((r) => r.scope?.project === project);
    const hive = roles.find((r) => r.project_role === "hive");
    const tester = roles.find((r) => r.name === "Tester");
    const hiveName = hive.name[0].toUpperCase() + hive.name.slice(1);
    // Two places of their own (a fixed role and a custom one), read from what Places offers this project.
    const targets = await app.run(`__pill.the().read('places.targets', { project: ${J(project)} })`);
    const offered = (targets?.groups ?? []).flatMap((g) => g.targets).filter((t) => t.available);
    const machine = offered.find((t) => t.kind === "node") ?? offered[0];
    // The project's own place, the hub's auto chain: two providers that run threads, tried in order. The Hive on the
    // 60-character machine; Tester and the rest inherit the chain.
    chain = addChain(app.hub, ["Home Sandbox", "boat.dev"]);
    if (machine) cmd(app.hub, "node.rename", { node: machine.target.slice(machine.target.indexOf(":") + 1), name: LONG_NAME });
    if (machine) cmd(app.hub, "role.update", { role: hive.id, target: machine.target });
    cmd(app.hub, "role.update", { role: tester.id, clear: ["target"] });
    cmd(app.hub, "project.set_target", { project, target: "sandbox:auto" });
    console.log(`places: ${J(offered.map((t) => t.label))}`);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rlc .rl-at select').length >= 3`, 20_000);
    for (const m of ["ink", "paper"]) {
      const tag = (s) => `${view}-${m}-${s}`;
      await mode(app, m);
      await attempt(tag("roles"), async () => {
        await app.run(`(document.querySelector('.main.rlp') ?? document.scrollingElement).scrollTo?.(0, 0); window.scrollTo(0, 0); true`);
        await shoot(app, tag("roles"));
      });
      await attempt(tag("roles-cards"), async () => {
        await app.run(`${card("Tester")}.scrollIntoView({ block: 'center' }); true`);
        await shoot(app, tag("roles-cards"));
        await app.run(`${card(hiveName)}.scrollIntoView({ block: 'center' }); true`);
        await shoot(app, tag("roles-hive"));
      });
      await attempt(tag("add-sheet"), async () => {
        await app.run(`[...document.querySelectorAll('.rlp .btn')].find((b) => b.textContent.trim() === 'Add manually').click()`);
        await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
        await app.run(`${sheet}.querySelector('.rl-at').closest('.rl-shr').scrollIntoView({ block: 'center' }); true`);
        await shoot(app, tag("add-sheet"));
        await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
        await app.until(`!${sheet}`);
      });
      await attempt(tag("edit-sheet"), async () => {
        await app.run(`${card("Tester")}.querySelector('[aria-label="Edit Tester"]').click()`);
        await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
        await app.run(`${sheet}.querySelector('.rl-at').closest('.rl-shr').scrollIntoView({ block: 'center' }); true`);
        await shoot(app, tag("edit-sheet"));
        await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
        await app.until(`!${sheet}`);
      });
    }
  } finally {
    chain?.done();
    await app.close();
  }
}
