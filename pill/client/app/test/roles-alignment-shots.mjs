// Pictures of a project's Roles page for looking at by eye (the UI Quality Gate's Layer 2, waves/active #51429): the
// ledger at its every shape against the real app and a real hub, with the states a row can be in: a description long
// enough to clamp (More, then opened), No limit beside a number (30) and a starved role (1 / 1 and turns waiting), a
// place of its own beside ones that inherit, a Read only role, and long words and model ids as a real project has them.
// At the desktop (1440x900, a mouse), an iPad portrait (834x1194, a finger), an iPad landscape (1376x1032, a finger),
// the two-band widths between them and a phone (390x844, a finger), in Ink and Paper, then the Add manually and Edit
// sheets, and the phone right to left. The pals are drawn (software WebGL), as a person sees them; PILL_SHOTS_FLAT=1
// leaves WebGL out, for the capsule each shows until then. PILL_SHOTS_ONLY=<view,...> shoots those views alone. Not a
// test: a state the demo cannot reach is said (`skip ...`) and the rest shot.
// CHROME=… node test/roles-alignment-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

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
const cmdAs = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--as-thread-id", thread, "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;

// [name, width, height, finger, modes, the sidebar's width when not its own default]
const VIEWS = [
  ["desktop", 1440, 900, false, ["ink", "paper"]],
  ["ipad-portrait", 834, 1194, true, ["ink", "paper"]],
  ["ipad-landscape", 1376, 1032, true, ["ink", "paper"]],
  // The two bands (a list of 601 to 979): an 11-inch iPad beside its sidebar, a 13-inch one beside a sidebar drawn wide
  // (a list of about 936, just short of five columns), and a small desktop window.
  ["ipad-medium", 1194, 834, true, ["ink", "paper"]],
  ["ipad-wide-sidebar", 1376, 1032, true, ["ink", "paper"], 355],
  ["desktop-medium", 1100, 800, false, ["ink", "paper"]],
  ["phone", 390, 844, true, ["ink", "paper"]],
];
const COARSE = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];
// Long enough to be cut at every width.
const HIVE_TEXT = "Coordinates the project: writes the specs, starts and reviews the other roles' threads, audits every change and merges verified work into the release train. Folds small related fixes into one wave, hands every role a short brief with its receipts, keeps the board and the wiki true, and brings the owner only what is the owner's to decide.";
const TESTER_TEXT = "Takes every change that touches payments, payouts or the bank file encoder before merge, and runs the full payout suite against a fresh ledger.";

const FLAT = process.env.PILL_SHOTS_FLAT === "1";
/** Every pal in sight drawn (its picture, or its live stage's first frame). */
const DRAWN = `[...document.querySelectorAll('.rlp .rls')].filter((s) => { const r = s.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }).every((s) => s.querySelector('.pps.on, .ab-av[data-pal="3d"]'))`;

async function shoot(app, name) {
  if (!FLAT) await app.until(DRAWN, 30_000).catch(() => console.log(`note ${name}: a pal still its capsule`));
  await wait(450);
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
const cap = (s) => s[0].toUpperCase() + s.slice(1);

/** Where the Add and Edit sheets are shot: one of each surface. */
const SHEETS = ["desktop", "ipad-portrait", "phone"];
/** Working roles as a real project has them: every one says at length when to use it, on a model known by its id. */
const WORKING = [
  ["Primary implementer for a wave's first step and its fix round. Works in isolated worktrees, writes targeted tests, batches heavy builds into one remote command and commits cleanly on a feature branch.", "claude-opus-5-5", "claude-code", "high"],
  ["Adversarial, strictly read-only code reviewer for the second and fifth steps. Audits diffs and the code around them against the spec, and sorts what it finds into blockers, should-fixes and notes.", "claude-opus-5-5", "claude-code", "xhigh"],
  ["Browser and desktop walkthroughs across a desktop, an iPad and a phone, dark and light. Verifies forms and flows end to end and brings back screenshots against the locked spec.", "gpt-6.1-terra", "codex", "high"],
];

/** The states a row can be in, set once per app (each view opens a fresh hub). */
async function seed(app) {
  const project = app.world.projects[0];
  const roles = rows(app.hub, "role").filter((r) => r.scope?.project === project);
  const hive = roles.find((r) => r.project_role === "hive");
  const tester = roles.find((r) => r.name === "Tester");
  const others = roles.filter((r) => r !== hive && r !== tester);
  cmd(app.hub, "role.update", { role: hive.id, text: HIVE_TEXT, clear: ["at_once"] });
  if (tester) cmd(app.hub, "role.update", { role: tester.id, text: TESTER_TEXT });
  if (others[0]) cmd(app.hub, "role.update", { role: others[0].id, at_once: 30 });
  if (others[1]) cmd(app.hub, "role.update", { role: others[1].id, reads_only: true, at_once: 4 });
  WORKING.forEach(([text, model, harness, effort], i) => others[i] && cmd(app.hub, "role.update", { role: others[i].id, text, model, harness, effort }));
  // A place of its own on Tester, the rest inheriting.
  const targets = await app.run(`__pill.the().read('places.targets', { project: ${J(project)} })`);
  const offered = (targets?.groups ?? []).flatMap((g) => g.targets).filter((t) => t.available);
  const machine = offered.find((t) => t.kind === "node");
  if (tester && machine) cmd(app.hub, "role.update", { role: tester.id, target: machine.target });
  // Starved: Tester at once 1, one turn running and one waiting for its room (the places given room of their own).
  await attempt("starved", async () => {
    for (const place of rows(app.hub, "place")) cmd(app.hub, "place.update", { place: place.id, at_once: 64 });
    cmd(app.hub, "role.update", { role: tester.id, at_once: 1, model: "Sonnet 5.5", harness: "claude-code" });
    const discussion = rows(app.hub, "thread").find((t) => t.project === project && t.role === hive.id && t.state !== "archived");
    if (!discussion) throw new Error("no Hive discussion to start threads from");
    for (const title of ["Payout retries", "Bank file names"]) {
      const id = madeId(cmdAs(app.hub, "thread.create", { project, title, role: tester.id }, discussion.id));
      if (id) cmd(app.hub, "thread.send", { thread: id, text: "Run the payout tests." });
    }
    // Read from the hub (the page is not open yet): one running in Tester's room and a turn waiting for it.
    const held = () => rows(app.hub, "queue_entry").some((e) => e.waits_for?.kind === "role" && e.waits_for.role === tester.id);
    for (let i = 0; i < 600 && !held(); i++) await wait(100);
    if (!held()) throw new Error("the hub held no turn for Tester's room");
  });
  return { project, hiveName: cap(hive.name), tester: !!tester };
}

const ONLY = (process.env.PILL_SHOTS_ONLY ?? "").split(",").filter(Boolean);
for (const [view, width, height, finger, modes, sidebar] of VIEWS.filter(([v]) => !ONLY.length || ONLY.includes(v))) {
  const app = await openApp({ width, height, hover: !finger, webgl: !FLAT });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    // An iPad's and a phone's scrollbars lie over the page and take none of its width, as a headless Chrome's do.
    if (finger) await app.send("Emulation.setScrollbarsHidden", { hidden: true });
    await app.send("Emulation.setEmulatedMedia", { features: finger ? COARSE : [] });
    if (sidebar) {
      await app.run(`localStorage.setItem('pill.sidebar.width.v1', '${sidebar}'); location.reload(); true`).catch(() => {});
      await app.until(`document.readyState === 'complete' && !!window.__pill`, 20_000);
    }
    const { project, hiveName } = await seed(app);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}`);
    await app.until(`document.querySelectorAll('.rlp .rlc .rl-at select').length >= 3 && !!${card(hiveName)}?.querySelector('.rl-more')`, 20_000);
    await app.until(`/waiting/.test(${card("Tester")}?.querySelector('.rl-ld')?.textContent ?? '')`, 10_000).catch(() => console.log(`skip ${view} starved readout: not shown`));
    const top = `(document.querySelector('.main.rlp') ?? document.scrollingElement).scrollTo?.(0, 0); window.scrollTo(0, 0); true`;
    // Right to left first, while the demo's turns still run (Tester starved).
    if (view === "phone") {
      await mode(app, "ink");
      await attempt("phone-ink-rtl", async () => {
        await app.run(`document.documentElement.dir = 'rtl'; true`);
        await app.run(top);
        await shoot(app, "phone-ink-rtl-roles");
        await app.run(`${card("Tester")}.scrollIntoView({ block: 'center' }); true`);
        await shoot(app, "phone-ink-rtl-roles-tester");
        await app.run(`document.documentElement.removeAttribute('dir'); true`);
      });
    }
    for (const m of modes) {
      const tag = (s) => `${view}-${m}-${s}`;
      await mode(app, m);
      await attempt(tag("roles"), async () => {
        await app.run(top);
        await shoot(app, tag("roles"));
      });
      await attempt(tag("roles-tester"), async () => {
        await app.run(`${card("Tester")}.scrollIntoView({ block: 'center' }); true`);
        await shoot(app, tag("roles-tester"));
      });
      await attempt(tag("roles-more-open"), async () => {
        await app.run(top);
        await app.run(`${card(hiveName)}.querySelector('.rl-more').click(); true`);
        await app.until(`${card(hiveName)}.querySelector('.rl-more').textContent.trim() === 'Show less'`);
        await shoot(app, tag("roles-more-open"));
        await app.run(`${card(hiveName)}.querySelector('.rl-more').click(); true`);
      });
      if (!SHEETS.includes(view)) continue;
      await attempt(tag("add-sheet"), async () => {
        await app.run(`[...document.querySelectorAll('.rlp .btn')].find((b) => b.textContent.trim() === 'Add manually').click()`);
        await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
        await shoot(app, tag("add-sheet"));
        await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
        await app.until(`!${sheet}`);
      });
      await attempt(tag("edit-sheet"), async () => {
        await app.run(`${card("Tester")}.querySelector('[aria-label="Edit Tester"]').click()`);
        await app.until(`!!${sheet}?.querySelector('.rl-at select')`);
        await shoot(app, tag("edit-sheet"));
        await app.run(`[...${sheet}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
        await app.until(`!${sheet}`);
      });
    }
  } finally {
    await app.close();
  }
}
