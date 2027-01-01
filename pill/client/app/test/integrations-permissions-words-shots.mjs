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
//   - Fly.io's browser sign-in, Better Stack's and Bitwarden's at each level, and OpenBao's and Docker's at Read-only and
//     Standard: held the same at Standard and Admin.
//   - Fly.io's API token, PlanetScale's service token and AWS's IAM Identity Center at Standard: one way of several.
//   - OpenBao's and WordPress's own page, what each says it does, and WordPress's Add sheet: nothing to sign in to, so no
//     level is asked.
//   - Resend's and Stripe's at Read-only and Standard (Stripe's Read-only with its sign-in's own line under it), Microsoft
//     365's, Stripe Link's, WhatsApp's and Replicate's: a key, a device code and a QR, each with words of its own.
//   - DefectDojo's, and Stripe Link's with Financial insights alone: a list short enough to look thin.
//   - Heroku's, Netlify's, Airtable's and Vercel's at Read-only: the most blank space under a short list, the room its
//     longest level takes. What each picture leaves blank is said, and more than BLANK of it is missed. Not QuickBooks',
//     held back from the catalog (HIDDEN_CATALOG_IDS), nor Helm's, which keeps no profile, so its sheet asks no level.
//   - GitHub's, Buildkite's, Docker's, Hetzner Cloud's, Forgejo's, Grafana's, Replicate's, Telegram's and Stripe Link's
//     profile page, "Can do": connected first through the hub's own commands.
//
// The choice of a level never moves as it is made: one that did is said among what was missed.
//
// SHOTS_VIEWS=desktop,tablet,phone and SHOTS_IDS=flyctl,docker picture those alone.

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
/** The room left blank under each picture's list, in px, and the most a phone's may leave (design polish #87622). */
const blank = {};
const BLANK = 90;

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return { ok: false, error: String(e.stdout || e.stderr || e.message).slice(0, 300) };
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const IDS = process.env.SHOTS_IDS?.split(",");
const wants = (id) => !IDS || IDS.includes(id);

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
async function connectSheet(app, id, name, levels, tag, way = "", key = id, then = null) {
  if (!wants(id)) return;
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
    await then?.();
  } catch (e) {
    missed.push(`connect-${key}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
    return;
  }
  // A phone's sheet slides up into place: measured on the way, it would seem to have moved with the level.
  await wait(600);
  let stood = null;
  for (const [level, word] of levels) {
    const part = `[...(${CAN}).querySelectorAll('button, [role="radio"], label')].find((b) => b.textContent.trim() === ${J(word)})`;
    const kept = await app.run(`(() => { const b = ${part}; if (!b) return null; b.focus(); const had = document.activeElement; b.click(); return new Promise((r) => setTimeout(() => r(had === b && b.isConnected && document.activeElement === b), 200)); })()`);
    if (kept === false) missed.push(`connect-${key}-${level}-${tag}: the level's control lost its focus`);
    // Against the sheet's own body, which a picture may have scrolled.
    const top = await app.run(`(() => { const seg = (${CAN}).querySelector('.u-seg')?.getBoundingClientRect().top; const s = ${SHEET}.getBoundingClientRect(); return seg === undefined ? null : [Math.round(s.top), Math.round(s.height)].join(); })()`);
    if (top !== null && stood !== null && top !== stood) missed.push(`connect-${key}-${level}-${tag}: the sheet grew or shrank with the level: ${stood} then ${top}`);
    stood ??= top;
    await shot(app, `connect-${key}-${level}-${tag}`, `!!(${CAN})?.querySelector('.um-int-scopes li')`, CAN);
    const left = await app.run(`(() => { const room = (${CAN})?.querySelector('.um-int-room'); const last = room?.firstElementChild?.lastElementChild; return last ? Math.round(room.getBoundingClientRect().bottom - last.getBoundingClientRect().bottom) : null; })()`);
    if (left !== null) blank[`connect-${key}-${level}-${tag}`] = left;
    if (left > BLANK && tag.startsWith("phone")) missed.push(`connect-${key}-${level}-${tag}: ${left}px left blank under its list`);
  }
  await app.run(`document.querySelector('.um-int-sheet .u-sheet-x')?.click()`).catch(() => {});
  await wait(300);
}

/** An integration's own page, not connected: its intro. */
async function intro(app, id, name, tag) {
  if (!wants(id)) return;
  await settings(app, id);
  await shot(app, `page-${id}-${tag}`, `${TITLE} === ${J(name)} && !!document.querySelector('.us-page .um-int-intro .um-int-connect')`, `document.querySelector('.us-page .um-int-intro')`);
}

/** The Add sheet of an integration with nothing to sign in to, opened from its page: one that asks a level is missed. */
async function addSheet(app, id, name, tag) {
  if (!wants(id)) return;
  await settings(app, id);
  const add = `document.querySelector('.us-page .um-int-intro .um-int-connect')`;
  try {
    await app.until(`${TITLE} === ${J(name)} && !!${add}`, 15_000);
    await app.run(`${add}.click()`);
  } catch (e) {
    missed.push(`add-${id}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
    return;
  }
  await shot(app, `add-${id}-${tag}`, `[...(${SHEET}?.querySelectorAll('button') ?? [])].some((b) => b.textContent.trim() === 'Add')`, SHEET);
  if (await app.run(`!!(${CAN})`)) missed.push(`add-${id}-${tag}: it asks for a level`);
  await app.run(`document.querySelector('.um-int-sheet .u-sheet-x')?.click()`).catch(() => {});
  await wait(300);
}

const PROFILE = `document.getElementById('int-can')?.closest('section')`;
async function profile(app, id, slug, name, tag) {
  if (!wants(id)) return;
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
// Fly.io and PlanetScale are drawn only where the hub says it offers them.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "integration_dev_clis_native_login", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });
const MODES = [["ink", "dark"], ["paper", "light"]];
/** Ways that once showed the level's plain line alone on their profile: the level each is kept at, and its way in. */
const WORDED = [
  ["forgejo", "read_only", {}],
  ["grafana", "standard", {}],
  ["replicate", "admin", {}],
  ["telegram", "standard", { provider: "telegram_login" }],
  ["stripe-link", "admin", { provider: "payments" }],
].filter(([id]) => wants(id));
const RO = ["read-only", "Read-only"];
const ST = ["standard", "Standard"];
const AD = ["admin", "Admin"];

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, hover: !finger });
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [mode, theme] of MODES) {
      const tag = `${view}-${theme}`;
      await open(app, mode, finger);
      await connectSheet(app, "github", "GitHub", [RO, ST, AD], tag);
      await connectSheet(app, "gitlab", "GitLab", [ST, AD], tag, "Browser sign-in");
      await connectSheet(app, "neon", "Neon", [RO, ST], tag);
      await connectSheet(app, "supabase", "Supabase", [RO, ST], tag);
      await connectSheet(app, "slack", "Slack", [ST], tag);
      await connectSheet(app, "google-workspace", "Google Workspace", [ST], tag);
      await connectSheet(app, "google-analytics", "Google Analytics", [RO], tag);
      await connectSheet(app, "google-search-console", "Google Search Console", [RO], tag);
      await connectSheet(app, "forgejo", "Forgejo", [ST], tag);
      await connectSheet(app, "buildkite", "Buildkite", [ST], tag);
      await connectSheet(app, "proxmox", "Proxmox VE", [ST], tag);
      await connectSheet(app, "flyctl", "Fly.io", [RO, ST, AD], tag, "Browser sign-in");
      await connectSheet(app, "flyctl", "Fly.io", [ST], tag, "API token", "flyctl-token");
      await connectSheet(app, "planetscale", "PlanetScale", [ST], tag, "Service token", "planetscale-token");
      await connectSheet(app, "aws", "AWS", [ST], tag, "IAM Identity Center", "aws-sso");
      await connectSheet(app, "better-stack", "Better Stack", [RO, ST, AD], tag);
      await connectSheet(app, "bitwarden", "Bitwarden", [RO, ST, AD], tag);
      await connectSheet(app, "openbao", "OpenBao", [RO, ST], tag);
      await connectSheet(app, "docker", "Docker", [RO, ST], tag);
      await intro(app, "openbao", "OpenBao", tag);
      await intro(app, "wp-cli", "WordPress", tag);
      await addSheet(app, "wp-cli", "WordPress", tag);
      await connectSheet(app, "resend", "Resend", [RO, ST], tag);
      await connectSheet(app, "stripe", "Stripe", [RO, ST], tag);
      await connectSheet(app, "microsoft-365", "Microsoft 365", [RO, ST], tag);
      await connectSheet(app, "stripe-link", "Stripe Link", [RO, ST, AD], tag);
      // Financial insights on, then payments off: never both off, so in that order.
      const flip = (label) => app.run(`(() => { const row = [...${SHEET}.querySelectorAll('.slink-scopes .us-tog, .slink-scopes label, .slink-scopes > *')].find((r) => r.textContent.trim().startsWith(${J(label)})); const sw = row?.querySelector('[role=switch], input') ?? row; sw?.click(); return !!sw; })()`);
      const insightsAlone = async () => {
        await flip("Financial insights");
        await wait(400);
        await flip("Agentic payments");
        await app.until(`/See balances/.test((${CAN})?.innerText ?? '') && !/Ask to buy/.test((${CAN})?.innerText ?? '')`, 5_000);
      };
      await connectSheet(app, "stripe-link", "Stripe Link", [RO, ST, AD], tag, "", "stripe-link-insights", insightsAlone);
      await connectSheet(app, "defectdojo", "DefectDojo", [RO, ST], tag);
      await connectSheet(app, "heroku", "Heroku", [RO, ST], tag, "Browser sign-in");
      await connectSheet(app, "netlify", "Netlify", [RO, ST], tag, "Browser sign-in");
      await connectSheet(app, "airtable", "Airtable", [RO, ST], tag);
      await connectSheet(app, "vercel", "Vercel", [RO, ST], tag);
      await connectSheet(app, "uber", "Uber", [RO, ST], tag);
      await connectSheet(app, "wacli", "WhatsApp", [RO, ST], tag);
      await connectSheet(app, "replicate", "Replicate", [RO, ST, AD], tag);
    }
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const studio = nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
    for (const [what, name, args] of [
      ["connect github", "integration.connect", { integration_id: "github", default_node: studio?.id }],
      ["github Work", "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "admin" }],
      ["connect buildkite", "integration.connect", { integration_id: "buildkite", default_node: studio?.id }],
      ["buildkite Work", "integration.profile_add", { integration_id: "buildkite", name: "Work", account_label: "northfield", capability_tier: "standard" }],
      ["connect docker", "integration.connect", { integration_id: "docker", default_node: studio?.id }],
      ["docker Work", "integration.profile_add", { integration_id: "docker", name: "Work", capability_tier: "standard" }],
      ["connect hetzner", "integration.connect", { integration_id: "hetzner-cloud", default_node: studio?.id }],
      ["hetzner Work", "integration.profile_add", { integration_id: "hetzner-cloud", name: "Work", account_label: "northfield", capability_tier: "read_only" }],
      ...WORDED.flatMap(([id, capability_tier, more]) => [
        [`connect ${id}`, "integration.connect", { integration_id: id, default_node: studio?.id }],
        [`${id} Work`, "integration.profile_add", { integration_id: id, name: "Work", capability_tier, ...more }],
      ]),
    ]) {
      const o = cmd(app.hub, name, args);
      if (o?.ok === false || o?.result?.ok === false) missed.push(`${view} seed ${what}: ${J(o).slice(0, 300)}`);
    }
    const { refused } = signInSeeded(HUB, app.hub, (p) => ["github", "buildkite", "docker", "hetzner-cloud", ...WORDED.map(([id]) => id)].includes(p.integration_id));
    if (refused.length) missed.push(`${view} sign in: ${refused.join("; ")}`);
    for (const [mode, theme] of MODES) {
      const tag = `${view}-${theme}`;
      await open(app, mode, finger);
      await profile(app, "github", "work", "Work", tag);
      await profile(app, "buildkite", "work", "Work", tag);
      await profile(app, "docker", "work", "Work", tag);
      await profile(app, "hetzner-cloud", "work", "Work", tag);
      for (const [id] of WORDED) await profile(app, id, "work", "Work", tag);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "lists.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, lists, blank }, null, 1));
console.log(`blank under the list: ${Object.entries(blank).filter(([k]) => k.endsWith("phone-dark") || k.endsWith("desktop-dark")).map(([k, n]) => `${k.slice(8)} ${n}`).join(", ")}`);
console.log(`shots: ${taken.length} taken in ${out}`);
for (const [k, l] of Object.entries(lists)) if (!l || l.code || l.overflowX || l.items.some((i) => i.cut || Math.abs(i.off) > 1.5)) console.log(`look at ${k}: ${J(l)}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
