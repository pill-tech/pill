// Pictures for itm_01MAT5ZQ5CZ0PK22S57XP2EXGP, the UI quality gate's Layer 2 (engineering/ui-quality-gate): a
// self-hosted server Pill's check never reached is said so, never as its key refused. The real app on the demo's hub,
// at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Dark (Ink) and Light
// (Paper):
//
//   setup-connect        DefectDojo's sheet after its check could not connect (`ConnectError`), Details folded
//   setup-connect-open   the same, Details open: what the server's tool said
//   setup-cert           the same sheet after its certificate was not verified (`CERTIFICATE_VERIFY_FAILED`)
//   detail-connect       DefectDojo's page: Last error says what was not reached and where, Details folded
//   detail-cert          the same page after a traceback alone: what it means, the traceback under Details (open)
//
// The page's stand-in (integrations-stand-in.mjs) answers what a machine would; the record is the real hub's. Each
// sheet is also given a key the server refused (HTTP 401), which must still say so (no picture). Not a test, but it
// exits 1 on anything it could not reach, a sentence that is not as asked, a sideways scroll, a finger's target under
// 44px or an error on the page's console; the words on show are kept in manifest.json.
//
//   CHROME=… node test/defectdojo-tls-fail-shots.mjs <folder>   (SHOTS_MODES=ink|paper, SHOTS_VIEWS=desktop,…)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp, saidSince } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { HUB, cmd, createdId, rows, sleep } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "defectdojo-tls-fail-shots");
mkdirSync(out, { recursive: true });
const taken = [];
const missed = [];
const said = {};
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",");
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

const TOOL = "its test tool get_current_user failed: Error executing tool get_current_user: ";
const SENTENCE = "Could not reach DefectDojo at https://localhost:3448 (ConnectError). Check DEFECTDOJO_URL, network access and TLS settings.";
const CERT = "[SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: self-signed certificate (_ssl.c:1032)";
const REFUSED = "DefectDojo did not accept the key.";
/** A key in the shape DefectDojo's are, and nobody's. */
const KEY = "0123456789abcdef".repeat(2) + "01234567";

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
const text = async (app, sel) => String(await app.run(`document.querySelector(${J(sel)})?.innerText ?? ''`)).replace(/\s+/g, " ").trim();

async function shot(app, name) {
  await sleep(500);
  const looks = await app.run(`(() => {
    const sheet = document.querySelector('.u-sheet');
    const small = matchMedia('(pointer: coarse)').matches ? [...document.querySelectorAll('.u-sheet-f .u-btn, .um-int-why-t')].filter((b) => b.getClientRects().length && b.getBoundingClientRect().height < 44).map((b) => b.textContent.trim()) : [];
    return { sideways: document.documentElement.scrollWidth > innerWidth || (sheet ? sheet.scrollWidth > sheet.clientWidth + 1 : false), small };
  })()`);
  if (looks.sideways || looks.small.length) missed.push(`${name}: ${J(looks)}`);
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

async function page(app) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["defectdojo"] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await sleep(400);
}

/** Types into the first visible field in the open sheet that `sel` finds, as a person does. */
async function type(app, sel, value) {
  const at = await until(() => app.run(`(() => { const t = [...document.querySelectorAll(${J(`.u-sheet ${sel}`)})].find((x) => x.getClientRects().length); if (!t) return false; t.scrollIntoView({ block: 'center' }); t.focus(); t.select?.(); return true; })()`), 5_000);
  if (!at) throw new Error(`no ${sel}: ${(await text(app, ".u-sheet")).slice(0, 400)}`);
  await app.send("Input.insertText", { text: value });
  await sleep(150);
}

/** A new sheet, filled in and tested, its check answering `reason`: the fault it shows. */
async function failSetup(app, node, reason) {
  await app.run(`(__pill.integrations.openSetup(${J({ integration: "defectdojo", node })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
  await sleep(400);
  await app.run(`(globalThis.__wbFail['integration.profile_test'] = ${J(reason)}, true)`);
  await type(app, `input[placeholder*="defectdojo"]`, "https://localhost:3448");
  await type(app, "textarea.um-secret-in", KEY);
  if (!(await click(app, ".u-sheet", /^(Test and connect|Connect)$/))) throw new Error(`no Test and connect: ${(await text(app, ".u-sheet")).slice(0, 400)}`);
  await until(() => app.run(`!!document.querySelector('.u-sheet .um-int-fault')`), 15_000);
  await app.run(`(document.querySelector('.u-sheet .um-int-fault')?.scrollIntoView({ block: 'center' }), true)`);
  return text(app, ".u-sheet .um-int-fault-b > span");
}

/** Cancel, then the profile the sheet made taken back on the hub: leaving the page sooner would cut that short. */
async function closeSheet(app) {
  await click(app, ".u-sheet", /^(Cancel|Close)$/);
  if (!(await until(async () => !(await app.run(`!!document.querySelector('.u-sheet')`)), 5_000))) throw new Error("the sheet did not close");
  if (!(await until(() => !rows(app.hub, "integration_profile").some((p) => p.integration_id === "defectdojo"), 15_000))) throw new Error("the cancelled sheet left its profile behind");
}

const openDetails = (app, scope) =>
  app.run(`(() => { const d = document.querySelector(${J(`${scope} details.um-int-why`)}); if (!d) return ''; d.open = true; d.scrollIntoView({ block: 'center' }); return d.innerText; })()`);

for (const [view, width, height, finger] of VIEWS) {
  let app;
  try {
    app = await openApp({ width, height, plugins: true });
    const hub = app.hub;
    const own = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const studio = own.find((n) => /studio/i.test(String(n.name))) ?? own[0];
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: studio?.id }) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.listen();
    const mark = async (tag, name, work) => {
      const since = saidSince(app.said);
      try {
        await work();
      } catch (e) {
        missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 500)}`);
      }
      const errors = since().filter((s) => s.level === "error").map((s) => s.text.slice(0, 300));
      if (errors.length) missed.push(`${name}-${tag}: console: ${errors.join(" | ")}`);
    };
    const same = (key, got, want) => {
      said[key] = got;
      if (got !== want) throw new Error(`says ${J(got)}, not ${J(want)}`);
    };
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      // Nothing of DefectDojo's is kept as the sheet opens: its first sign-in, every time.
      for (const p of rows(hub, "integration_profile").filter((r) => r.integration_id === "defectdojo")) cmd(hub, "integration.profile_remove", { profile: p.id });
      await mark(tag, "setup-connect", async () => {
        await fresh(app, mode);
        await page(app);
        const line = await failSetup(app, studio?.id, TOOL + SENTENCE);
        same(`setup-connect-${tag}`, line, "Could not reach DefectDojo. Check the address, network, and TLS certificate.");
        await shot(app, `setup-connect-${tag}`);
        const details = await openDetails(app, ".u-sheet");
        said[`setup-connect-open-${tag}`] = details;
        if (!details.includes(SENTENCE)) throw new Error(`Details: ${J(details)}`);
        await shot(app, `setup-connect-open-${tag}`);
        if ((await text(app, ".u-sheet")).includes("did not accept")) throw new Error("the sheet says the key was refused");
        await closeSheet(app);
      });
      await mark(tag, "setup-cert", async () => {
        await fresh(app, mode);
        await page(app);
        same(`setup-cert-${tag}`, await failSetup(app, studio?.id, TOOL + CERT), "Could not verify DefectDojo's TLS certificate.");
        await shot(app, `setup-cert-${tag}`);
        await closeSheet(app);
      });
      await mark(tag, "setup-refused", async () => {
        await fresh(app, mode);
        await page(app);
        same(`setup-refused-${tag}`, await failSetup(app, studio?.id, `${TOOL}DefectDojo rejected the api_key (HTTP 401)`), REFUSED);
        await closeSheet(app);
      });
      // Its page, set up and then not reached by a check.
      cmd(hub, "integration.connect", { integration_id: "defectdojo", default_node: studio?.id });
      const made = cmd(hub, "integration.profile_add", { integration_id: "defectdojo", name: "Security", slug: "security", capability_tier: "read_only", fields: { server: "https://localhost:3448", allow_writes: "false" } });
      const profile = createdId(made);
      if (!profile) missed.push(`${tag}: no profile: ${J(made).slice(0, 300)}`);
      for (const [name, reason, want, open] of [
        ["detail-connect", TOOL + SENTENCE, "Could not reach DefectDojo at https://localhost:3448", false],
        ["detail-cert", TOOL + CERT, "Could not verify the server's TLS certificate", true],
      ]) {
        await mark(tag, name, async () => {
          execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile, auth_state: "unreachable", reason }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"] });
          await fresh(app, mode);
          await page(app);
          await until(() => app.run(`!!document.querySelector('.us-page .um-int-err')`), 10_000);
          const row = await text(app, ".us-page .um-int-err");
          said[`${name}-${tag}`] = row;
          if (row !== `Last error ${want}`) throw new Error(`Last error says ${J(row)}, not ${J(want)}`);
          if (/Check did not pass|Error executing tool/.test(row)) throw new Error(`Last error: ${row}`);
          await app.run(`(document.querySelector('.us-page .um-int-err')?.scrollIntoView({ block: 'center' }), true)`);
          if (!(await app.run(`!!document.querySelector('.us-page details.um-int-why')`))) throw new Error("no Details");
          if (open) {
            const details = await openDetails(app, ".us-page");
            said[`${name}-details-${tag}`] = details;
            if (!details.includes("CERTIFICATE_VERIFY_FAILED")) throw new Error(`Details: ${J(details)}`);
          }
          await shot(app, `${name}-${tag}`);
        });
      }
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 400)}`);
  } finally {
    await app?.close();
  }
}

writeFileSync(join(out, "manifest.json"), J({ taken, missed, said }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
if (missed.length) console.log(`shots: not as asked:\n  ${missed.join("\n  ")}`);
process.exitCode = missed.length ? 1 : 0;
