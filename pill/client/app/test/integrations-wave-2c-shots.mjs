// Pictures for Wave 2C (itm_01MAC1E0ACFXVD8M65Z8SXX5MB), the UI quality gate's Layer 2 (engineering/ui-quality-gate):
// the real app on the demo's hub, at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a
// finger), in Dark (Ink) and Light (Paper):
//
//   a1-error-sheet        DigitalOcean's sheet after a key its check refused: one plain line, Details folded
//   a2-error-sheet-open   the same, Details open: what the CLI said (its panel, its log, its `doctl auth init` hint)
//   a3-error-profile      GitHub's profile page, signed out by a check: Last error in one line, Details open
//   b-local-permission    Apple Notes' sheet on the Studio after a permission check that said nothing plain: the
//                         plain fallback first, each permission "Unchecked", Check again as the primary
//   c-gitlab-device       GitLab's browser sign-in on a real `pill-node` (glab's stand-in): the code, its page, and
//                         "Waiting…" at the foot, one line beside its buttons (a phone: "Waiting for approval…" under the code)
//   d-suggest-unchecked   a thread's suggested integration (Better Stack) connected with only an Unchecked profile:
//                         listed as "Unchecked", never "Connected", and never asked to connect again
//
// a, b and d run with the page's stand-in for what a machine answers (integrations-stand-in.mjs); c with a real node
// (integrations-live-node.mjs). Not a test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-wave-2c-shots.mjs <folder>   (SHOTS_MODES=ink|paper, SHOTS_VIEWS=desktop,…)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { HUB, cmd, createdId, liveNode, rows, sleep } from "./integrations-live-node.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "integrations-wave-2c-shots");
mkdirSync(out, { recursive: true });
const taken = [];
const missed = [];
const notes = [];
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",");
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

/** What DigitalOcean's CLI says to a refused token, as a CLI frames it: a panel, a debug log, its own sign-in hint. */
const DO_SAID = [
  "its test failed:",
  "╭─ Error ──────────────────────────────────────────────╮",
  "│ Unable to authenticate you (HTTP 401)                 │",
  "│ The access token you provided is not valid.           │",
  "╰───────────────────────────────────────────────────────╯",
  "2026-12-22T09:14:03Z DEBUG doctl: GET /v2/account -> 401",
  "Run `doctl auth init` to sign in, or set DIGITALOCEAN_ACCESS_TOKEN.",
].join("\n");
/** A token in the shape DigitalOcean's are, and nobody's. */
const E2E_TOKEN = `dop_v1_${"0123456789abcdef".repeat(4)}`;
/** What `gh auth status` says of a token that ended, kept by the check as the profile's error. */
const GH_SAID = [
  "github.com",
  "  X Failed to log in to github.com account octo-work (default)",
  "  - Active account: true",
  "  - The token in GH_TOKEN is invalid.",
  "You are not logged into any GitHub hosts. To log in, run: gh auth login",
].join("\n");

const until = async (ok, ms = 20_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};
/** Clicks the last visible, enabled button in `scope` whose words match. */
const click = (app, scope, re) =>
  app.run(`(() => { const re = new RegExp(${J(re.source)}, ${J(re.flags)}); const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true' && re.test((b.textContent || '').trim())).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
const text = (app, sel) => app.run(`document.querySelector(${J(sel)})?.innerText ?? ''`);
/** Opens every Details in `scope`, and brings the first into view. */
const openDetails = (app, scope) =>
  app.run(`(() => { const all = [...document.querySelectorAll(${J(`${scope} details.um-int-why`)})]; all.forEach((d) => (d.open = true)); all[0]?.scrollIntoView({ block: 'center' }); return all.length; })()`);

async function shot(app, name) {
  await sleep(500);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  const file = join(out, `${name}.png`);
  writeFileSync(file, Buffer.from(g.data, "base64"));
  taken.push(file);
}

async function fresh(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await sleep(300);
}

async function page(app, path) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`!!document.querySelector('.us-page')?.textContent`, 20_000);
  await sleep(400);
}

async function closeSheet(app) {
  await click(app, ".u-sheet", /^(Cancel|Close)$/);
  await app.run(`(document.querySelector('.u-sheet') && document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
  await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`)), 5_000);
}

async function openSheet(app, args) {
  await app.run(`(__pill.integrations.openSetup(${J(args)}), true)`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
  await sleep(400);
}

/** What the page lays out wrong, as the gate reads it: overflow, and a finger's target under 44px. */
const looks = (app) =>
  app.run(`(() => {
    const sheet = document.querySelector('.u-sheet');
    const coarse = matchMedia('(pointer: coarse)').matches;
    const small = coarse ? [...document.querySelectorAll('.u-sheet-f .u-btn, .um-int-why-t, .um-int-code > .u-btn')].filter((b) => b.getClientRects().length && b.getBoundingClientRect().height < 44).map((b) => b.textContent.trim()) : [];
    return { overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth || (sheet ? sheet.scrollWidth > sheet.clientWidth + 1 : false), small };
  })()`);

/** The demo's own machine that the stand-in answers for ("Mac Studio"), and the project the demo opened. */
const studioOf = (hub) => {
  const own = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
  return own.find((n) => /studio/i.test(String(n.name))) ?? own[0];
};

// ------------------------------------------------------------------ a, b, d: on the page's stand-in for a machine

async function stood(view, width, height, finger) {
  const app = await openApp({ width, height, plugins: true });
  try {
    const hub = app.hub;
    const studio = studioOf(hub);
    notes.push(`${view}: studio ${studio?.id} (${studio?.os ?? "?"})`);
    // GitHub, signed in, then found signed out by a check whose output is gh's own.
    cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
    const work = createdId(cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", slug: "work", account_label: "octo-work", capability_tier: "standard" }));
    signInSeeded(HUB, hub);
    const checked = JSON.parse(execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile: work, auth_state: "expired", reason: GH_SAID }), "--as-hub", "--data", hub]).toString());
    notes.push(`${view}: github checked: ${J(checked).slice(0, 160)}`);
    // Better Stack connected, its one profile never checked: what a thread's suggestion of it must not call Connected.
    cmd(hub, "integration.connect", { integration_id: "better-stack", default_node: studio?.id });
    cmd(hub, "integration.profile_add", { integration_id: "better-stack", name: "Checkout", slug: "checkout", account_label: "", capability_tier: "read_only" });
    notes.push(`${view}: better-stack profiles ${J(rows(hub, "integration_profile").filter((p) => p.integration_id === "better-stack").map((p) => p.auth_state))}`);
    const project = app.world?.projects?.[0] ?? null;
    const thread = createdId(cmd(hub, "thread.create", { project, title: "Checkout errors", harness: "claude-code" }));
    if (thread) cmd(hub, "thread.send", { thread, text: "show me integrations" });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: studio?.id }) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      // a1, a2: DigitalOcean's key refused by its check.
      try {
        await fresh(app, mode);
        for (const p of rows(hub, "integration_profile").filter((r) => r.integration_id === "digitalocean")) cmd(hub, "integration.profile_remove", { profile: p.id });
        await page(app, ["digitalocean"]);
        await openSheet(app, { integration: "digitalocean", node: studio?.id });
        await app.run(`(globalThis.__wbFail['integration.profile_test'] = ${J(DO_SAID)}, true)`);
        const box = await app.run(`(() => { const t = document.querySelector('.u-sheet textarea.um-secret-in'); if (!t) return false; t.scrollIntoView({ block: 'center' }); t.focus(); return true; })()`);
        if (!box) throw new Error(`no sealed field: ${(await text(app, ".u-sheet")).slice(0, 300)}`);
        await app.send("Input.insertText", { text: E2E_TOKEN });
        await sleep(200);
        if (!(await click(app, ".u-sheet", /^(Test and connect|Connect)$/))) throw new Error("no Test and connect");
        await until(() => app.run(`!!document.querySelector('.u-sheet .um-int-fault')`), 15_000);
        notes.push(`a1-${tag}: ${J((await text(app, ".u-sheet .um-int-fault")).replace(/\s+/g, " ").slice(0, 200))} ${J(await looks(app))}`);
        await app.run(`document.querySelector('.u-sheet .um-int-fault')?.scrollIntoView({ block: 'center' })`);
        await shot(app, `a1-error-sheet-${tag}`);
        await openDetails(app, ".u-sheet");
        await shot(app, `a2-error-sheet-open-${tag}`);
        await app.run(`(globalThis.__wbFail = {}, true)`);
        await closeSheet(app);
      } catch (e) {
        missed.push(`a1-a2 ${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
      // a3: GitHub's profile page, Last error with its Details.
      try {
        await fresh(app, mode);
        await page(app, ["github", "work"]);
        await until(() => app.run(`!!document.querySelector('.um-int-err')`), 10_000);
        notes.push(`a3-${tag}: ${J((await text(app, ".um-int-err")).replace(/\s+/g, " "))}`);
        await openDetails(app, ".us-page");
        await app.run(`document.querySelector('.um-int-err')?.scrollIntoView({ block: 'center' })`);
        await shot(app, `a3-error-profile-${tag}`);
      } catch (e) {
        missed.push(`a3 ${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
      // b: Apple Notes' permission check said nothing plain.
      try {
        await fresh(app, mode);
        await app.run(`(globalThis.__wbFail['integration.owner_step'] = "its check did not pass", true)`);
        await page(app, ["apple-notes"]);
        await openSheet(app, { integration: "apple-notes", node: studio?.id });
        await until(() => app.run(`!!document.querySelector('.u-sheet .um-int-fault')`), 15_000);
        notes.push(`b-${tag}: ${J((await text(app, ".u-sheet")).replace(/\s+/g, " ").slice(0, 300))} ${J(await looks(app))}`);
        await shot(app, `b-local-permission-${tag}`);
        await app.run(`(globalThis.__wbFail = {}, true)`);
        await closeSheet(app);
      } catch (e) {
        missed.push(`b ${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
      // d: the thread's suggestion of Better Stack, whose one profile is Unchecked.
      try {
        if (!thread) throw new Error("no thread");
        await fresh(app, mode);
        await app.run(`(__pill.go({ project: ${J(project)}, screen: ${J({ kind: "thread", id: thread })} }), true)`);
        const card = `details[data-kind="integration_suggest"]`;
        await until(() => app.run(`!!document.querySelector(${J(card)})`), 60_000);
        await app.run(`(() => { const c = document.querySelector(${J(card)}); if (c) { c.open = true; c.scrollIntoView({ block: 'center' }); } return true; })()`);
        await sleep(600);
        const says = await text(app, card);
        notes.push(`d-${tag}: ${J(says.replace(/\s+/g, " ").slice(0, 300))}`);
        if (/Connect Better Stack\?/.test(says)) missed.push(`d ${tag}: the card asks to connect Better Stack again`);
        if (/\bBetter Stack\b[^\n]*\bConnected\b/.test(says)) missed.push(`d ${tag}: the card says Better Stack is Connected`);
        await shot(app, `d-suggest-unchecked-${tag}`);
      } catch (e) {
        missed.push(`d ${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
    }
  } catch (e) {
    missed.push(`${view} (stand-in): ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

// ------------------------------------------------------------------ c: GitLab's device code on a real node

async function live(view, width, height, finger) {
  const app = await openApp({ width, height, plugins: true });
  let node;
  try {
    node = await liveNode(app);
    const c = cmd(app.hub, "integration.connect", { integration_id: "gitlab", default_node: node.id, way: "browser" });
    if (c?.ok === false) throw new Error(`connect gitlab: ${J(c)}`);
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      try {
        for (const p of rows(app.hub, "integration_profile").filter((r) => r.integration_id === "gitlab")) cmd(app.hub, "integration.profile_remove", { profile: p.id });
        await fresh(app, mode);
        await page(app, ["gitlab"]);
        await openSheet(app, { integration: "gitlab", node: node.id });
        // Two ways in: the browser's.
        await click(app, ".u-sheet", /Browser sign-in/);
        await sleep(400);
        if (!(await click(app, ".u-sheet", /^Get a code$/))) throw new Error(`no Get a code: ${(await text(app, ".u-sheet")).slice(0, 300)}`);
        await until(() => app.run(`!!document.querySelector('.u-sheet .um-int-code-v')`), 20_000);
        await sleep(400);
        const foot = await text(app, ".u-sheet-f");
        notes.push(`c-${tag}: code ${J(await text(app, ".u-sheet .um-int-code-v"))}, foot ${J(foot.replace(/\s+/g, " "))} ${J(await looks(app))}`);
        await shot(app, `c-gitlab-device-${tag}`);
        await click(app, ".u-sheet", /^Stop waiting$/);
        await sleep(300);
        await closeSheet(app);
      } catch (e) {
        missed.push(`c ${tag}: ${String(e.message ?? e).slice(0, 300)}${node ? `\n${node.log().slice(-600)}` : ""}`);
      }
    }
  } catch (e) {
    missed.push(`${view} (live node): ${String(e.message ?? e).slice(0, 300)}${node ? `\n${node.log().slice(-800)}` : ""}`);
  } finally {
    await node?.stop();
    await app.close();
  }
}

for (const [view, width, height, finger] of VIEWS) {
  await stood(view, width, height, finger);
  await live(view, width, height, finger);
}

writeFileSync(join(out, "manifest.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, notes }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
for (const n of notes) console.log(`note: ${n}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
