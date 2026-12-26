// Pictures of what each level lets an integration do, in words, for looking at by eye: the UI quality gate's screenshot
// pack (engineering/ui-quality-gate, Layer 3). Not a test: it says what it could not reach and goes on, and writes what
// each picture's list says and measures beside it (lists.json).
//
//   CHROME=… node test/integrations-permissions-words-shots.mjs <folder>
//
// Each choice of a level is pressed with the focus on it, and a control that lost it is said among what was missed: a
// choice that draws another control in its place loses it.
//
// On the real app and a real hub (demo/run.mjs, target/release/pill-hub), at desktop 1440x900 (a mouse), tablet 834x1194
// and phone 390x844 (a finger), in Ink and Paper:
//   - GitHub's Connect sheet at Read-only, Standard and Admin.
//   - GitLab's browser sign-in at Standard and Admin, and Neon's and Supabase's at Read-only and Standard.
//   - Slack's and Google Workspace's at Standard: a hosted server's sign-in.
//   - Google Analytics' and Search Console's at Read-only, their one level.
//   - Forgejo's, Buildkite's and Proxmox's "Give it these permissions": a key made on the service's own page.
//   - GitHub's and Buildkite's profile page, "Can do": connected first through the hub's own commands.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "integrations-permissions-words-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
const lists = {};

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return { ok: false, error: String(e.stdout || e.stderr || e.message).slice(0, 300) };
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const settings = (app, ...path) => app.run(`__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} })`);
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`;
const SHEET = `document.querySelector('.um-int-sheet')`;
const CAN = `${SHEET}?.querySelector('[data-k="can"]')`;

/** The list in `root`: its lines, and what would be wrong with how it is drawn. */
const measure = (root) => `(() => {
  const list = (${root})?.querySelector('.um-int-scopes');
  if (!list) return null;
  const items = [...list.children].map((li) => {
    const icon = li.querySelector('.u-ic').getBoundingClientRect();
    const text = li.querySelector('span');
    const r = document.createRange();
    r.selectNodeContents(text);
    const boxes = [...r.getClientRects()];
    const first = boxes[0];
    return {
      says: text.textContent,
      lines: new Set(boxes.map((b) => Math.round(b.top))).size,
      // The tick's middle against the first line's, and the room between them.
      off: Math.round(((icon.top + icon.bottom) / 2 - (first.top + first.bottom) / 2) * 10) / 10,
      gap: Math.round((first.left - icon.right) * 10) / 10,
      cut: boxes.some((b) => b.right > innerWidth || b.left < 0) || text.scrollWidth > text.clientWidth + 1 && getComputedStyle(text).display !== 'inline',
    };
  });
  return { items, code: list.querySelectorAll('code').length, font: getComputedStyle(list).fontFamily.split(',')[0], size: getComputedStyle(list).fontSize, overflowX: document.scrollingElement.scrollWidth > innerWidth };
})()`;

async function shot(app, key, ready, root) {
  try {
    await app.until(ready, 15_000);
    await app.run(`(${root})?.scrollIntoView({ block: 'center' })`);
    await wait(500);
    const file = join(out, `${key}.png`);
    await app.shot(file);
    taken.push(file);
    lists[key] = await app.run(measure(root));
  } catch (e) {
    missed.push(`${key}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

/** An integration's Connect sheet, opened from its page, pictured at each of `levels`. */
async function connectSheet(app, id, name, levels, tag, way = "") {
  try {
    await settings(app, id);
    const add = `document.querySelector('.us-page .um-int-intro .um-int-connect')`;
    await app.until(`${TITLE} === ${J(name)} && !!${add}`, 15_000);
    await app.run(`${add}.click()`);
    // Several ways in: the one wanted is picked first, where the sheet did not open on it.
    if (way) {
      const pick = `[...(${SHEET}?.querySelectorAll('button, [role="radio"]') ?? [])].find((b) => b.textContent.includes(${J(way)}))`;
      await app.until(`!!(${CAN}) || !!(${pick})`, 15_000);
      await app.run(`(${pick})?.click()`);
    }
    await app.until(`!!(${CAN})`, 15_000);
  } catch (e) {
    missed.push(`connect-${id}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
    return;
  }
  for (const [level, word] of levels) {
    const part = `[...(${CAN}).querySelectorAll('button, [role="radio"], label')].find((b) => b.textContent.trim() === ${J(word)})`;
    const kept = await app.run(`(() => { const b = ${part}; if (!b) return null; b.focus(); const had = document.activeElement; b.click(); return new Promise((r) => setTimeout(() => r(had === b && b.isConnected && document.activeElement === b), 200)); })()`);
    if (kept === false) missed.push(`connect-${id}-${level}-${tag}: the level's control lost its focus`);
    await shot(app, `connect-${id}-${level}-${tag}`, `!!(${CAN})?.querySelector('.um-int-scopes li')`, CAN);
  }
  await app.run(`document.querySelector('.um-int-sheet .u-sheet-x')?.click()`).catch(() => {});
  await wait(300);
}

const PROFILE = `document.getElementById('int-can')?.closest('section')`;
async function profile(app, id, slug, name, tag) {
  await settings(app, id, slug);
  await shot(app, `profile-${id}-${tag}`, `${TITLE}.includes(${J(name)}) && !!(${PROFILE})?.querySelector('.um-int-scopes li')`, PROFILE);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

const open = async (app, mode, wanted) => {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
  if (wanted && !(await app.run(`matchMedia('(pointer: coarse)').matches`))) missed.push(`${mode}: no coarse pointer where one was wanted`);
};
const MODES = [["ink", "dark"], ["paper", "light"]];
const RO = ["read-only", "Read-only"];
const ST = ["standard", "Standard"];

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, hover: !finger });
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [mode, theme] of MODES) {
      const tag = `${view}-${theme}`;
      await open(app, mode, finger);
      await connectSheet(app, "github", "GitHub", [RO, ST, ["admin", "Admin"]], tag);
      await connectSheet(app, "gitlab", "GitLab", [ST, ["admin", "Admin"]], tag, "Browser sign-in");
      await connectSheet(app, "neon", "Neon", [RO, ST], tag);
      await connectSheet(app, "supabase", "Supabase", [RO, ST], tag);
      await connectSheet(app, "slack", "Slack", [ST], tag);
      await connectSheet(app, "google-workspace", "Google Workspace", [ST], tag);
      await connectSheet(app, "google-analytics", "Google Analytics", [RO], tag);
      await connectSheet(app, "google-search-console", "Google Search Console", [RO], tag);
      await connectSheet(app, "forgejo", "Forgejo", [ST], tag);
      await connectSheet(app, "buildkite", "Buildkite", [ST], tag);
      await connectSheet(app, "proxmox", "Proxmox VE", [ST], tag);
    }
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const studio = nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
    for (const [what, name, args] of [
      ["connect github", "integration.connect", { integration_id: "github", default_node: studio?.id }],
      ["github Work", "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "admin" }],
      ["connect buildkite", "integration.connect", { integration_id: "buildkite", default_node: studio?.id }],
      ["buildkite Work", "integration.profile_add", { integration_id: "buildkite", name: "Work", account_label: "northfield", capability_tier: "standard" }],
    ]) {
      const o = cmd(app.hub, name, args);
      if (o?.ok === false || o?.result?.ok === false) missed.push(`${view} seed ${what}: ${J(o).slice(0, 300)}`);
    }
    const { refused } = signInSeeded(HUB, app.hub, (p) => ["github", "buildkite"].includes(p.integration_id));
    if (refused.length) missed.push(`${view} sign in: ${refused.join("; ")}`);
    for (const [mode, theme] of MODES) {
      const tag = `${view}-${theme}`;
      await open(app, mode, finger);
      await profile(app, "github", "work", "Work", tag);
      await profile(app, "buildkite", "work", "Work", tag);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "lists.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, lists }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
for (const [k, l] of Object.entries(lists)) if (!l || l.code || l.overflowX || l.items.some((i) => i.cut || Math.abs(i.off) > 1.5)) console.log(`look at ${k}: ${J(l)}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
