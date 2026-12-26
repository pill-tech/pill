// Pictures of the Wave 4A states integrations-wave-4a-shots.mjs leaves out (Opus 5.6 design polish, waves/integrations
// #58862), at the same three sizes in Dark and Light, on the real app and the demo's hub:
//
//   s1-sheet-notion-steps    a hosted sign-in's sheet, its steps open
//   s2-sheet-line            pdfcpu's sheet: a line alone, no steps (its page is the tool's own: no link)
//   s3-sheet-permission      Apple Notes' sheet, its permission refused: the guide's line alone
//   s4-health-locked         a locked vault (Bitwarden), and s5-profile-locked its profile
//   s6-health-mute           a browser that does not answer, and s7-profile-mute its profile
//   s8-device-idle, -code    GitHub signing in again on a real node: before its code, and with it on show
//   s9-qr-idle, -code        WhatsApp the same, with its QR
//   s10-health-away          GitHub signed in, its machine stopped two minutes ago, and s11-profile-away its profile
//   s12-gcp-idle, -waiting   Google Cloud's sheet: its line, then the field for the code its page shows and no guide
//   s13-firebase-idle, -waiting   Firebase's the same
//
// s1 to s7 stand a machine's answers in the page (integrations-stand-in.mjs), s12 and s13 a pasted code's sign-in too
// (integrations-paste-code-stand-in.mjs: nothing reaches Google); s8 to s11 run a real `pill-node`
// (integrations-live-node.mjs), then stop it. Not a test: it exits 1 for a picture it could not reach, a page that
// overflows, a finger's target under 44px, or a guide where the sheet is to have none.
//
//   CHROME=… node test/integrations-wave-4a-states-shots.mjs <folder>   (SHOTS_MODES=ink|paper, SHOTS_VIEWS=desktop,…)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { PASTE } from "./integrations-paste-code-stand-in.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { HUB, cmd, createdId, liveNode, rows, seedSignedOut, sleep } from "./integrations-live-node.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "integrations-wave-4a-states-shots");
mkdirSync(out, { recursive: true });
const taken = [];
const missed = [];
const notes = [];
const crops = {};
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",");
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const NOT_ALLOWED = "Pill Node is not allowed to control Notes: turn it on in System Settings \u203a Privacy & Security \u203a Automation, then check again";

const until = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};
const must = (what, a) => {
  if (!a || a.ok === false || a.result?.ok === false) missed.push(`seed ${what}: ${J(a).slice(0, 300)}`);
  return a;
};
/** Presses the last button in `scope` whose words match, once there is one. */
const press = async (app, scope, re) => {
  const did = await until(() => app.run(`(() => { const re = new RegExp(${J(re.source)}); const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && re.test(b.textContent.trim())).at(-1); if (!b) return false; b.click(); return true; })()`));
  if (!did) throw new Error(`no ${re.source} in ${scope}: ${String(await app.run(`document.querySelector(${J(scope)})?.innerText ?? ''`)).replace(/\s+/g, " ").slice(0, 240)}`);
};

/** `guide`: "whole", "line", "" (none), or left out where there is no sheet. */
async function shot(app, name, guide) {
  await sleep(450);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(g.data, "base64"));
  taken.push(`${name}.png`);
  const m = await app.run(`(() => {
    const sheet = document.querySelector('.u-sheet');
    const box = (sheet ?? document.querySelector('.us-page .us-col'))?.getBoundingClientRect();
    const own = sheet?.querySelector('.um-int-setup-guide');
    const t = own?.querySelector('summary')?.getBoundingClientRect(), l = own?.querySelector('.um-int-setup-guide-u')?.getBoundingClientRect();
    return {
      box: box ? [box.left, box.top, box.width, box.height] : null,
      guide: own ? (own.querySelector('.um-int-setup-guide-a') ? 'whole' : 'line') : '',
      wide: [document.documentElement, document.querySelector('.u-sheet-b'), document.querySelector('.us-page')].filter((e) => e && e.scrollWidth > e.clientWidth + 1).map((e) => e.className || e.tagName),
      small: matchMedia('(pointer: coarse)').matches ? [...document.querySelectorAll('.um-int-setup-guide :is(summary, a), .u-sheet-f .u-btn')].filter((b) => b.getClientRects().length && b.getBoundingClientRect().height < 44).map((b) => b.textContent.trim()) : [],
      over: !!t && !!l && t.right > l.left,
      says: ((sheet ?? document.querySelector('.us-page'))?.innerText ?? '').replace(/\\s*\\n\\s*/g, ' | ').slice(0, 420),
    };
  })()`);
  crops[name] = { box: m.box };
  notes.push(`${name}: ${m.says}`);
  if (guide !== undefined && m.guide !== guide) missed.push(`${name}: the guide is "${m.guide}", not "${guide}"`);
  if (m.wide.length) missed.push(`${name}: wider than its box: ${m.wide.join(", ")}`);
  if (m.small.length) missed.push(`${name}: under 44px: ${m.small.join(", ")}`);
  if (m.over) missed.push(`${name}: the toggle and the link lie on each other`);
}

async function fresh(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await sleep(300);
}
async function page(app, path, says) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`(document.querySelector('.us-page')?.textContent ?? '').includes(${J(says)})`, 30_000);
  await sleep(400);
}
async function sheet(app, args) {
  await app.run(`(__pill.integrations.openSetup(${J(args)}), true)`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-setup')`, 10_000);
  await sleep(500);
}
async function close(app) {
  await app.run(`(document.querySelector('.u-sheet-x')?.click(), true)`);
  await app.until(`!document.querySelector('.u-sheet')`, 8_000);
}
const openSteps = (app) => app.run(`(() => { const d = [...document.querySelectorAll('.u-sheet details.um-int-setup-guide-x')]; d.forEach((x) => (x.open = true)); return d.length; })()`);
/** Each picture by itself, so one that is not reached never takes the next with it. */
const each = async (view, mode, list) => {
  for (const [name, run] of list) {
    const tag = `-${view}-${mode === "ink" ? "dark" : "light"}`;
    try {
      await run((part = "") => `${name}${part}${tag}`);
    } catch (e) {
      missed.push(`${name}${tag}: ${String(e.message ?? e).slice(0, 320)}`);
      await close(run.app).catch(() => {});
    }
  }
};
const on = (app, run) => Object.assign((n) => run(n), { app });

async function stood(view, width, height, finger) {
  const app = await openApp({ width, height, plugins: true });
  try {
    const hub = app.hub;
    const own = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const node = (own.find((n) => /studio/i.test(String(n.name))) ?? own[0])?.id;
    for (const id of ["bitwarden", "your-browser", "notion", "pdfcpu", "apple-notes"]) {
      const k = rows(hub, "integration_connection").find((c) => c.integration_id === id);
      if (k) cmd(hub, "integration.disconnect", { connection: k.id });
    }
    must("bitwarden", cmd(hub, "integration.connect", { integration_id: "bitwarden", default_node: node, vault: { state: "locked" } }));
    must("Family", cmd(hub, "integration.profile_add", { integration_id: "bitwarden", name: "Family", slug: "family", account_label: "sam@northfield.example", capability_tier: "read_only" }));
    must("your-browser", cmd(hub, "integration.connect", { integration_id: "your-browser", default_node: node }));
    for (const [name, slug] of [["Chrome", "chrome"], ["Edge", "edge"]])
      must(name, cmd(hub, "integration.profile_add", { integration_id: "your-browser", name, slug, node, capability_tier: "standard", fields: { browser_id: `${slug}-1`, browser_name: name, browser_app: name === "Edge" ? "Microsoft Edge" : "Google Chrome" } }));
    const signed = signInSeeded(HUB, hub);
    if (signed.refused.length) missed.push(`${view}: not signed in: ${signed.refused.join("; ")}`);
    const browser = (slug, name, online) => ({ browser_id: `${slug}-1`, name, app: name, paired: true, online });
    const poll = { kind: "pair_status", helper_installed: true, daemon_running: true, extension_connected: true, paired: true, browsers: [browser("chrome", "Chrome", true), browser("edge", "Edge", false)], detected_browsers: [] };
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: node, poll }) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const pageOf = (path, says) => on(app, async (n) => (await page(app, path, says), await sleep(700), await shot(app, n())));
    for (const mode of MODES) {
      await fresh(app, mode);
      await each(view, mode, [
        ["s1-sheet-notion-steps", on(app, async (n) => { await page(app, ["notion"], "Connect"); await sheet(app, { integration: "notion", node }); await openSteps(app); await shot(app, n(), "whole"); await close(app); })],
        ["s2-sheet-line", on(app, async (n) => { await page(app, ["pdfcpu"], "What runs"); await sheet(app, { integration: "pdfcpu", node }); await shot(app, n(), "line"); await close(app); })],
        ["s3-sheet-permission", on(app, async (n) => { await app.run(`(globalThis.__wbFail['integration.owner_step'] = ${J(NOT_ALLOWED)}, true)`); await page(app, ["apple-notes"], "What runs"); await sheet(app, { integration: "apple-notes", node }); await sleep(700); await shot(app, n(), "line"); await app.run(`(globalThis.__wbFail = {}, true)`); await close(app); })],
        ["s4-health-locked", pageOf(["bitwarden"], "Locked")],
        ["s5-profile-locked", pageOf(["bitwarden", "family"], "Locked")],
        ["s6-health-mute", pageOf(["your-browser"], "extension is off")],
        ["s7-profile-mute", pageOf(["your-browser", "edge"], "extension is off")],
      ]);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.stack ?? e).slice(0, 500)}`);
  } finally {
    await app.close();
  }
}

async function live(view, width, height, finger) {
  const app = await openApp({ width, height, plugins: true });
  let node;
  try {
    node = await liveNode(app);
    const { github } = seedSignedOut(app.hub, node.id);
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const again = async (id, slug) => {
      await page(app, [id, slug], "Sign in again");
      await press(app, ".us-page", /^Sign in again$/);
      await app.until(`!!document.querySelector('.u-sheet .um-int-setup')`, 10_000);
      await sleep(400);
    };
    for (const mode of MODES) {
      await fresh(app, mode);
      await each(view, mode, [
        ["s8-device", on(app, async (n) => { await again("github", "work"); await shot(app, n("-idle"), "line"); await press(app, ".u-sheet-f", /^Get a code$/); await app.until(`!!document.querySelector('.u-sheet .um-int-code-v')`, 20_000); await shot(app, n("-code"), ""); await close(app); })],
        ["s9-qr", on(app, async (n) => { await again("wacli", "phone"); await shot(app, n("-idle"), "line"); await press(app, ".u-sheet-f", /QR code$/); await app.until(`!!document.querySelector('.u-sheet .um-int-qr')?.firstElementChild`, 20_000); await shot(app, n("-code"), ""); await close(app); })],
      ]);
    }
    // Signed in, as its check would find it, before its machine goes: a sign-in that failed is another state's picture.
    must("github's account", cmd(app.hub, "integration.profile_update", { profile: github, account_label: "sam-northfield" }));
    must("github signed in", JSON.parse(execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile: github, auth_state: "ok" }), "--as-hub", "--data", app.hub]).toString()));
    await node.stop();
    node = null;
    // Long enough away that "Last seen" is a time, never "just now".
    await sleep(125_000);
    for (const mode of MODES) {
      await fresh(app, mode);
      const gone = (path) => on(app, async (n) => (await page(app, path, "Not answering"), await shot(app, n())));
      await each(view, mode, [
        ["s10-health-away", gone(["github"])],
        ["s11-profile-away", gone(["github", "work"])],
      ]);
    }
  } catch (e) {
    missed.push(`${view} (live node): ${String(e.stack ?? e).slice(0, 500)}`);
  } finally {
    await node?.stop();
    await app.close();
  }
}

async function pasted(view, width, height, finger) {
  const app = await openApp({ width, height, plugins: true });
  try {
    const node = rows(app.hub, "node").find((n) => !n.revoked && !n.sandbox)?.id;
    /** Not connected: a sign-in stopped in the last mode can leave its profile, and the sheet is then a new profile's. */
    const clear = (id) => {
      for (const p of rows(app.hub, "integration_profile").filter((p) => p.integration_id === id)) cmd(app.hub, "integration.profile_remove", { profile: p.id });
      for (const k of rows(app.hub, "integration_connection").filter((c) => c.integration_id === id)) cmd(app.hub, "integration.disconnect", { connection: k.id });
    };
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: node }) });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PASTE });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const signIn = (id, name) => on(app, async (n) => {
      clear(id);
      await page(app, [id], "What runs");
      await sheet(app, { integration: id, node });
      await app.until(`(document.querySelector('.u-sheet')?.textContent ?? '').includes(${J(`Connect ${name}`)})`, 10_000);
      await shot(app, n("-idle"), "line");
      await press(app, ".u-sheet-f", /^Continue in browser$/);
      await app.until(`!!document.querySelector('.u-sheet .um-int-paste input')`, 20_000);
      await shot(app, n("-waiting"), "");
      await close(app);
    });
    for (const mode of MODES) {
      await fresh(app, mode);
      await each(view, mode, [["s12-gcp", signIn("gcp", "Google Cloud")], ["s13-firebase", signIn("firebase", "Firebase")]]);
    }
  } catch (e) {
    missed.push(`${view} (pasted code): ${String(e.stack ?? e).slice(0, 500)}`);
  } finally {
    await app.close();
  }
}

for (const [view, width, height, finger] of VIEWS) {
  await stood(view, width, height, finger);
  await live(view, width, height, finger);
  await pasted(view, width, height, finger);
}
writeFileSync(join(out, "manifest.json"), J({ taken, missed, crops, notes }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
for (const n of notes) console.log(`note: ${n}`);
if (missed.length) {
  console.log(`shots: wrong or not taken:\n  ${missed.join("\n  ")}`);
  process.exitCode = 1;
}
