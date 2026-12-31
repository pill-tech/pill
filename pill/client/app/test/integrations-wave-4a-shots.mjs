// Pictures for Wave 4A (itm_01MACF59GVDV0B2EW6MREGK5KQ), the UI quality gate's Layer 2 (engineering/ui-quality-gate):
// the real app on the demo's hub, at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a
// finger), in Dark (Ink) and Light (Paper):
//
//   1a-offer-google        Google Workspace not connected: Setup, its steps folded
//   1b-offer-google-steps  the same, the steps open
//   1c-offer-zoho          Zoho Cliq not connected, its steps open
//   2a-sheet-nextcloud     Nextcloud Talk's sheet, two fields and a secret: the guide over them, folded as it opens
//   2b-sheet-nextcloud-steps  the same, the steps open
//   2d-sheet-exa           Exa's sheet: a note alone (the form links to its keys page itself)
//   2e-sheet-telegram      Telegram's sheet, a pasted session string, open: a step with a command to copy
//   2f-sheet-zoho          Zoho Cliq's sheet: a sign-in with the member's own app, its steps left to its body (#57526)
//   3a-health-ok           GitHub: two profiles, all well, their levels apart
//   3b-health-fault        GitHub: one profile signed out by a check, Details open
//   4a-profile-ok          a profile signed in, with one-time access running out
//   4b-profile-fault       a profile signed out by a check, Details open
//   4c-profile-vault       a vault's profile (Bitwarden) that locks itself in 42 minutes
//   4d-profile-hosted      a hosted server's profile (Notion), its machine the hub
//
// The states these leave out (a hosted sign-in, a code or a QR on show, a locked vault, a machine away) are
// integrations-wave-4a-states-shots.mjs's.
//
// What a machine answers is the page's stand-in (integrations-stand-in.mjs); every row is the real hub's. Not a test: it
// says what it could not reach, exits 1 for that, and for a page that overflows or a finger's target under 44px.
//
//   CHROME=… node test/integrations-wave-4a-shots.mjs <folder>   (SHOTS_MODES=ink|paper, SHOTS_VIEWS=desktop,…)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { HUB, cmd, createdId, rows, sleep } from "./integrations-live-node.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "integrations-wave-4a-shots");
mkdirSync(out, { recursive: true });
const taken = [];
const missed = [];
const notes = [];
/** Where the sheet, else the page's column, is in each picture, in CSS pixels: what an image for a review is cropped to. */
const crops = {};
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",");
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

/** What `gh auth status` says of a token that ended, kept by the check as the profile's error. */
const GH_SAID = ["github.com", "  X Failed to log in to github.com account octo-work (default)", "  - Active account: true", "  - The token in GH_TOKEN is invalid.", "You are not logged into any GitHub hosts. To log in, run: gh auth login"].join("\n");

const asHub = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
/** A seed the pictures stand on: refused, it is said and the run fails. */
const must = (what, a) => {
  if (!a || a.ok === false || a.result?.ok === false) missed.push(`seed ${what}: ${J(a).slice(0, 300)}`);
  return a;
};

async function shot(app, name) {
  await sleep(450);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(g.data, "base64"));
  taken.push(`${name}.png`);
}

async function fresh(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await sleep(300);
}

async function page(app, path, wait) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`!!document.querySelector(${J(`.us-page ${wait}`)})`, 20_000);
  await sleep(400);
}

async function openSheet(app, integration, node, guide = true, provider = undefined) {
  await app.run(`(__pill.integrations.openSetup(${J({ integration, node, provider })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet ${guide ? ".um-int-setup-guide" : ".um-int-setup"}')`, 10_000);
  await sleep(500);
  if (!guide && (await app.run(`!!document.querySelector('.u-sheet .um-int-setup-guide')`))) throw new Error("the guide is drawn over a sign-in that draws its own steps");
}

async function closeSheet(app) {
  await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet-f button')].find((b) => /^(Cancel|Close)$/.test(b.textContent.trim())); b?.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5_000);
}

const openAll = (app, sel) => app.run(`(() => { const d = [...document.querySelectorAll(${J(sel)})]; d.forEach((x) => (x.open = true)); return d.length; })()`);

/** What a section says, a row a line, and what is laid out wrong. */
async function look(app, name, scope) {
  const g = await app.run(`(() => {
    const scope = document.querySelector(${J(scope)});
    const seen = (e) => e.getClientRects().length > 0;
    const wide = [document.documentElement, document.querySelector('.u-sheet-b'), document.querySelector('.us-page')].filter((e) => e && e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName);
    const coarse = matchMedia('(pointer: coarse)').matches;
    const small = coarse ? [...document.querySelectorAll('.um-int-setup-guide :is(summary, a), .um-int-why-t')].filter((b) => seen(b) && b.getBoundingClientRect().height < 44).map((b) => b.textContent.trim()) : [];
    // The toggle and the link share a line: they never lie on each other.
    const t = document.querySelector('.um-int-setup-guide-x > summary')?.getBoundingClientRect(), l = document.querySelector('.um-int-setup-guide-u')?.getBoundingClientRect();
    const over = !!t && !!l && t.right > l.left && t.bottom > l.top && l.bottom > t.top && l.right > t.left;
    const box = (document.querySelector('.u-sheet') ?? document.querySelector('.us-page .us-col'))?.getBoundingClientRect();
    return { box: box ? [box.left, box.top, box.width, box.height] : null, says: (scope?.innerText ?? '').replace(/\\s*\\n\\s*/g, ' | ').slice(0, 420), wide, small, over };
  })()`);
  notes.push(`${name}: ${g.says}`);
  crops[name] = { box: g.box };
  if (g.wide.length) missed.push(`${name}: wider than its box: ${g.wide.join(", ")}`);
  if (g.small.length) missed.push(`${name}: under 44px: ${g.small.join(", ")}`);
  if (g.over) missed.push(`${name}: the toggle and the link lie on each other`);
}

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true });
  try {
    const hub = app.hub;
    const own = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const node = (own.find((n) => /studio/i.test(String(n.name))) ?? own[0])?.id;
    const add = (args) => createdId(must(`${args.integration_id}/${args.name}`, cmd(hub, "integration.profile_add", args)));
    for (const id of ["github", "bitwarden", "notion", "google-workspace", "zoho-cliq", "exa", "nextcloud-talk", "telegram"]) {
      const k = rows(hub, "integration_connection").find((c) => c.integration_id === id);
      if (k) cmd(hub, "integration.disconnect", { connection: k.id });
    }
    must("github", cmd(hub, "integration.connect", { integration_id: "github", default_node: node }));
    const work = add({ integration_id: "github", name: "Work", slug: "work", account_label: "octo-work", capability_tier: "standard" });
    add({ integration_id: "github", name: "Personal", slug: "personal", account_label: "octo", capability_tier: "read_only" });
    must("bitwarden", cmd(hub, "integration.connect", { integration_id: "bitwarden", default_node: node, vault: { state: "unlocked", until_ms: Date.now() + 42.4 * 60_000 } }));
    add({ integration_id: "bitwarden", name: "Family", slug: "family", account_label: "sam@northfield.example", capability_tier: "read_only" });
    must("notion", cmd(hub, "integration.connect", { integration_id: "notion" }));
    add({ integration_id: "notion", name: "Northfield", slug: "northfield", account_label: "Northfield workspace", capability_tier: "read_only" });
    const signed = signInSeeded(HUB, hub);
    if (signed.refused.length) missed.push(`${view}: not signed in: ${signed.refused.join("; ")}`);
    // One-time access as a thread gets it: the stand-in agent asks for GitHub ("show me integrations"), the member allows it
    // once. The project has Work read-only, so there is something to ask for.
    const project = app.world?.projects?.[0] ?? null;
    if (project) must("project access", cmd(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: work, max_capability_tier: "read_only" }] }));
    const thread = createdId(must("thread", cmd(hub, "thread.create", { ...(project ? { project } : {}), title: "Checkout errors", harness: "claude-code" })));
    must("ask", cmd(hub, "thread.send", { thread, text: "show me integrations" }));
    const request = () => rows(hub, "integration_access_request").find((r) => r.integration_id === "github");
    for (let i = 0; i < 80 && !request(); i++) await sleep(500);
    if (request()) must("allow once", cmd(hub, "integration.resolve_access_request", { request: request().id, decision: "allow_once" }));
    else missed.push(`${view}: seed: no access request came`);

    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: node }) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    /** Each picture by itself, so one that is not reached never takes the next with it. */
    const each = async (mode, list) => {
      for (const [name, run] of list) {
        const tag = `${name}-${view}-${mode === "ink" ? "dark" : "light"}`;
        try {
          await run(tag);
        } catch (e) {
          missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
        }
      }
    };
    const SETUP = 'section[data-sec-name="Setup"]';
    const HEALTH = 'section[data-sec-name="Health"]';
    const SIGN = 'section[data-sec-name="Sign-in"]';
    const steps = "details.um-int-setup-guide-x";
    const snap = async (tag, scope) => (await look(app, tag, scope), await shot(app, tag));
    const well = (mode) => [
      ["1a-offer-google", async (t) => (await page(app, ["google-workspace"], SETUP), await snap(t, SETUP))],
      ["1b-offer-google-steps", async (t) => (await openAll(app, `.us-page ${steps}`), await snap(t, SETUP))],
      ["1c-offer-zoho", async (t) => (await page(app, ["zoho-cliq"], SETUP), await openAll(app, `.us-page ${steps}`), await snap(t, SETUP))],
      ["2f-sheet-zoho", async (t) => (await openSheet(app, "zoho-cliq", node, false), await snap(t, ".u-sheet"), await closeSheet(app))],
      ["2a-sheet-nextcloud", async (t) => (await page(app, ["nextcloud-talk"], SETUP), await openSheet(app, "nextcloud-talk", node), await snap(t, ".u-sheet"))],
      ["2b-sheet-nextcloud-steps", async (t) => (await openAll(app, `.u-sheet ${steps}`), await snap(t, ".u-sheet"), await closeSheet(app))],
      ["2e-sheet-telegram", async (t) => (await page(app, ["telegram"], SETUP), await openSheet(app, "telegram", node, true, "session_string"), await openAll(app, `.u-sheet ${steps}`), await snap(t, ".u-sheet"), await closeSheet(app))],
      ["2d-sheet-exa", async (t) => (await page(app, ["exa"], SETUP), await openSheet(app, "exa", node), await snap(t, ".u-sheet"), await closeSheet(app))],
      ["3a-health-ok", async (t) => (await page(app, ["github"], HEALTH), await snap(t, HEALTH))],
      ["4a-profile-ok", async (t) => (await page(app, ["github", "work"], SIGN), await snap(t, SIGN))],
      ["4c-profile-vault", async (t) => (await page(app, ["bitwarden", "family"], SIGN), await snap(t, SIGN))],
      ["4d-profile-hosted", async (t) => (await page(app, ["notion", "northfield"], SIGN), await snap(t, SIGN))],
    ];
    const ill = [
      ["3b-health-fault", async (t) => (await page(app, ["github"], ".um-int-err"), await openAll(app, ".us-page details.um-int-why"), await snap(t, HEALTH))],
      ["4b-profile-fault", async (t) => (await page(app, ["github", "work"], ".um-int-err"), await openAll(app, ".us-page details.um-int-why"), await snap(t, SIGN))],
    ];
    for (const mode of MODES) {
      await fresh(app, mode);
      await each(mode, well(mode));
    }
    // Found signed out by a check, whose output is gh's own.
    must("github signed out", asHub(hub, "hub.integration_profile_checked", { profile: work, auth_state: "expired", reason: GH_SAID }));
    for (const mode of MODES) {
      await fresh(app, mode);
      await each(mode, ill);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.stack ?? e).slice(0, 500)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "manifest.json"), J({ taken, missed, crops, notes }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
for (const n of notes) console.log(`note: ${n}`);
if (missed.length) {
  console.log(`shots: wrong or not taken:\n  ${missed.join("\n  ")}`);
  process.exitCode = 1;
}
