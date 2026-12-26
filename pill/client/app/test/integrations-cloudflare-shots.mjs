// Pictures of Cloudflare's two ways to connect (its account, by a one-time code, and an API token) for the UI quality
// gate's Layer 3 (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone
// (390x844, a finger), in Ink (dark) and Paper (light), in the real app against the branch's own hub:
//
//   a-connect-account    the setup sheet for a first profile, as it opens: the account sign-in
//   a-connect-token      the same sheet, API token picked: its page, its permissions by level, the key
//   b-account-code       "Get a code" pressed: the live sign-in's code and page, as cf 1.3.0 prints them
//   b-account-code-opened  the page opened: "Open Cloudflare again"
//   d-code-*             look-alike characters, run out, a new one in one press, turned down
//   d-sign-in-again      a signed-out profile's sheet
//   b-account-connected  the sign-in approved: the sheet's last stage
//   c-profile-account    an account profile's page
//   c-profile-signed-out the same profile, its sign-in ended: "Sign in again"
//   c-profile-token      a profile from before the two ways: its page reads as the API token it signs in with
//
// and, since every one-time-code sign-in is drawn by the same sheet, GitHub's and Stripe Link's too, each as
//   github-*, link-*     start, code (Link: phrase), opened, connected
//
// The machine's calls are answered in the page, on its line to the sync worker (integrations-stand-in.mjs the first
// ones, this file the live sign-in's), so nothing reaches Cloudflare and no tab opens. The record's own commands go to
// the real hub. Not a test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-cloudflare-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/cloudflare-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>
//   SHOTS_FOR=cloudflare,github,stripe-link   (all three by default)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { STUB as MACHINE } from "./integrations-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/cloudflare-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const notes = [];

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return { ok: false, error: String(e.stdout || e.stderr || e.message).slice(0, 300) };
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const CODE = "JaH6TtUh";
const PAGE = "https://dash.cloudflare.com/oauth2/device/verify";
const SAID = `To authorize cf, please visit:\n\n  ${PAGE}\n\nand enter the code:\n\n  ${CODE}\n\nYou have 5 minutes to approve this request.\n\n`;

/**
 * The live sign-in's three calls, answered in the page (wrapping the machine stand-in's Worker): the start gives a
 * session, each poll the code and page as the machine reads them, then "done" once `__cfApproved` is set. While
 * `cf-shots-signed-out` is in localStorage at load, the account profile's row reads as the hub marks an ended sign-in.
 */
const LIVE = `(() => {
  window.open = (u) => ((globalThis.__cfOpened = globalThis.__cfOpened || []).push(String(u)), null);
  const signedOut = localStorage.getItem("cf-shots-signed-out") === "1";
  const sent = (globalThis.__cfSent = []);
  const events = (more) => ({ kind: "integration_owner_step_events", session_id: "ostep_shots", seq: 1, chunks: [], parsed: { device_code: globalThis.__cfCode || ${J(CODE)}, verification_uri: globalThis.__cfPage || ${J(PAGE)}, expires_in_secs: globalThis.__cfSecs || 300 }, ...more });
  const answer = (name, args) => {
    if (name === "integration.owner_step_start") return { output: { kind: "integration_owner_step_started", session_id: "ostep_shots" } };
    if (name === "integration.owner_step_cancel") return { output: { kind: "integration_owner_step_cancelled", session_id: "ostep_shots", cancelled: true } };
    if (name !== "integration.owner_step_poll") return null;
    if (globalThis.__cfFailed) return { output: events({ state: "failed", exit_code: 1, error: "cf ended with exit code 1" }) };
    if (globalThis.__cfApproved) return { output: events({ state: "done", exit_code: 0 }) };
    if (Number(args.after_seq || 0) >= 1) return { output: events({ state: "running" }), delay: 800 };
    return { output: events({ state: "running", chunks: [{ seq: 1, stream: "stderr", text: ${J(SAID)} }] }) };
  };
  const mark = (v, depth = 0) => {
    if (!signedOut || !v || typeof v !== "object" || depth > 10) return;
    if (Array.isArray(v)) return void v.forEach((x) => mark(x, depth + 1));
    if (v.integration_id === "cloudflare" && v.slug === "work" && "capability_tier" in v) v.auth_state = "expired";
    for (const k in v) if (v[k] && typeof v[k] === "object") mark(v[k], depth + 1);
  };
  const wrap = (fn, self) => (ev) => {
    try {
      mark(ev.data);
    } catch {}
    return fn.call(self, ev);
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, ...rest) {
      return super.addEventListener(type, type === "message" && typeof fn === "function" ? wrap(fn, this) : fn, ...rest);
    }
    set onmessage(fn) {
      super.onmessage = typeof fn === "function" ? wrap(fn, this) : fn;
    }
    get onmessage() {
      return super.onmessage;
    }
    postMessage(m, ...rest) {
      try {
        const a = m && m.op === "cmd" && typeof m.name === "string" ? answer(m.name, m.args || {}) : null;
        if (a) {
          sent.push(m.name);
          const data = { op: "answer", answer: { id: m.id, ok: true, rev: 0, output: a.output } };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), a.delay ?? 40);
          return;
        }
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const text = (scope) => `(document.querySelector(${J(scope)})?.innerText ?? '')`;
/** Clicks the last visible, enabled button (or segment) in `scope` whose words match. */
const click = (app, scope, re) =>
  app.run(`(() => { const re = new RegExp(${J(re.source)}, ${J(re.flags)}); const b = [...document.querySelectorAll(${J(`${scope} button, ${scope} [role=radio], ${scope} label`)})].filter((b) => b.getClientRects().length && !b.disabled && re.test((b.textContent || '').trim())).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);

async function open(app, mode, signedOut = false) {
  await app.run(`(localStorage.${signedOut ? `setItem("cf-shots-signed-out", "1")` : `removeItem("cf-shots-signed-out")`}, true)`).catch(() => {});
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

/** One picture, as PNG; with what the page must say, and must never. */
async function shot(app, name, tag, { ready, scope = ".u-sheet", must = [], never = [] }) {
  const file = `${name}-${tag}.png`;
  try {
    const late = ready ? await app.until(ready, 15_000).then(() => "", () => "not ready in 15s") : "";
    await wait(500);
    const words = String(await app.run(text(scope)));
    const sideways = await app.run(`document.documentElement.scrollWidth - innerWidth`);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    const bad = [...(late ? [late] : []), ...must.filter((m) => !words.includes(m)).map((m) => `missing "${m}"`), ...never.filter((n) => words.includes(n)).map((n) => `says "${n}"`), ...(sideways > 0 ? [`sideways ${sideways}px`] : [])];
    notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"} | ${words.replace(/\s+/g, " ").slice(0, 700)}`);
    if (bad.length) missed.push(`${file}: ${bad.join("; ")}`);
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await wait(300);
};
const toPage = async (app, path) => {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
  await wait(400);
};
const openSheet = async (app, id = "cloudflare") => {
  await toPage(app, [id]);
  await app.run(`__pill.integrations.openSetup({ integration: ${J(id)} })`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000).catch(() => {});
  await wait(400);
};

function unseed(app, id = "cloudflare") {
  for (const p of rows(app.hub, "integration_profile").filter((p) => p.integration_id === id)) cmd(app.hub, "integration.profile_remove", { profile: p.id });
  const c = rows(app.hub, "integration_connection").find((c) => c.integration_id === id);
  if (c) cmd(app.hub, "integration.disconnect", { connection: c.id });
}

/** An account profile, and one kept from before the two ways (no way named: its token). */
function seed(app) {
  const node = rows(app.hub, "node").find((n) => !n.revoked)?.id;
  const made = [
    cmd(app.hub, "integration.connect", { integration_id: "cloudflare", ...(node ? { default_node: node } : {}) }),
    cmd(app.hub, "integration.profile_add", { integration_id: "cloudflare", name: "Work", slug: "work", capability_tier: "standard", provider: "oauth" }),
    cmd(app.hub, "integration.profile_add", { integration_id: "cloudflare", name: "DNS only", slug: "dns-only", account_label: "", capability_tier: "read_only" }),
  ];
  for (const m of made) if (m?.ok === false || m?.result?.ok === false) missed.push(`seed: ${J(m).slice(0, 300)}`);
  notes.push(`seed: signed in ${J(signInSeeded(HUB, app.hub, (p) => p.integration_id === "cloudflare"))}`);
}

async function walk(app, tag, mode) {
  unseed(app);
  await open(app, mode);
  await openSheet(app);
  await shot(app, "a-connect-account", tag, { ready: `${text(".u-sheet")}.includes('Get a code')`, must: ["Cloudflare account", "API token", "Get a code"], never: ["Sign in at Cloudflare with", "Give it these permissions", "Open Cloudflare"] });
  if (!(await click(app, ".u-sheet", /^API token$/))) missed.push(`a-${tag}: no API token segment`);
  await shot(app, "a-connect-token", tag, { ready: `!!document.querySelector('.u-sheet input[type=password], .u-sheet .um-int-steps')`, must: ["API token", "Give it these permissions", "Zone: Edit"], never: ["Open Cloudflare\n"] });
  await closeSheets(app);

  await openSheet(app);
  if (!(await click(app, ".u-sheet", /^Get a code$/))) missed.push(`b-${tag}: no Get a code`);
  await shot(app, "b-account-code", tag, { ready: `${text(".u-sheet")}.includes(${J(CODE)})`, must: [CODE, "Copy code", "dash.cloudflare.com", "Expires in", "Open Cloudflare", "Stop waiting"], never: ["Open Cloudflare again", "5:01"] });
  await click(app, ".u-sheet", /^Open Cloudflare$/);
  await shot(app, "b-account-code-opened", tag, { must: ["Open Cloudflare again"] });
  notes.push(`${tag}: opened ${J(await app.run(`globalThis.__cfOpened ?? []`))}`);
  await app.run(`(globalThis.__cfApproved = true)`);
  await app.until(`!${text(".u-sheet")}.includes(${J(CODE)})`, 15_000).catch(() => missed.push(`b-${tag}: the code stayed after approval`));
  await wait(900);
  await shot(app, "b-account-connected", tag, { scope: "body", must: ["Connected", "Profile name"], never: [CODE, "Connected as"] });
  notes.push(`${tag}: live calls ${J(await app.run(`globalThis.__cfSent ?? []`))}`);
  await closeSheets(app);

  // Look-alike characters; the code run out, and asked for again in one press; turned down.
  unseed(app);
  await open(app, mode);
  await openSheet(app);
  await app.run(`(globalThis.__cfCode = "Il1O0oB8", true)`);
  await click(app, ".u-sheet", /^Get a code$/);
  await shot(app, "d-code-lookalikes", tag, { ready: `${text(".u-sheet")}.includes("Il1O0oB8")`, must: ["Il1O0oB8"] });
  await closeSheets(app);
  await openSheet(app);
  await app.run(`(globalThis.__cfSecs = 3, true)`);
  await click(app, ".u-sheet", /^Get a code$/);
  await shot(app, "d-code-expired", tag, { ready: `${text(".u-sheet")}.includes("This code ran out")`, must: ["This code ran out.", "Get a new code"], never: ["Copy code", "Expires in"] });
  await app.run(`(globalThis.__cfSecs = 300, globalThis.__cfCode = "Nw7KpQ2x", true)`);
  await click(app, ".u-sheet", /^Get a new code$/);
  await shot(app, "d-code-renewed", tag, { ready: `${text(".u-sheet")}.includes("Nw7KpQ2x")`, must: ["Nw7KpQ2x", "Expires in"] });
  await app.run(`(globalThis.__cfFailed = true)`);
  await shot(app, "d-code-failed", tag, { ready: `${text(".u-sheet")}.includes("Try again")`, must: ["The sign-in was not approved.", "Try again"], never: ["Copy code", "exit code"] });
  await closeSheets(app);

  unseed(app);
  seed(app);
  await open(app, mode);
  await toPage(app, ["cloudflare", "work"]);
  await shot(app, "c-profile-account", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('Cloudflare account')`, must: ["Work", "Cloudflare account"] });
  await toPage(app, ["cloudflare", "dns-only"]);
  await shot(app, "c-profile-token", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('DNS only')`, must: ["DNS only", "API token"], never: ["Cloudflare account"] });
  await open(app, mode, true);
  await toPage(app, ["cloudflare", "work"]);
  const again = async () => {
    await click(app, ".us-page", /^Sign in again$/);
    await shot(app, "d-sign-in-again", tag, { ready: `!!document.querySelector('.u-sheet')`, must: ["Cloudflare account"] });
    await closeSheets(app);
  };
  await shot(app, "c-profile-signed-out", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('Sign in again')`, must: ["Work", "Signed out", "Sign in again"] });
  await again();
  unseed(app);
}

/** Another one-time-code sign-in on the same sheet, start to end: GitHub's code, Stripe Link's phrase. */
const OTHERS = [
  { id: "github", as: "github", name: "GitHub", get: "Get a code", open: "Open GitHub", code: "E2E7-C0DE", page: "https://github.com/login/device", secs: 900, intro: "Get a code" },
  { id: "stripe-link", as: "link", name: "Stripe Link", get: "Get a phrase", open: "Open in Link", code: "fond-won-champ-praise", page: "https://app.link.com/device/setup?code=fond-won-champ-praise", secs: 300, intro: "verification phrase" },
];
async function walkOther(app, tag, mode, o) {
  unseed(app, o.id);
  await open(app, mode);
  await openSheet(app, o.id);
  await app.run(`(globalThis.__cfCode = ${J(o.code)}, globalThis.__cfPage = ${J(o.page)}, globalThis.__cfSecs = ${o.secs}, true)`);
  await shot(app, `${o.as}-start`, tag, { ready: `${text(".u-sheet")}.includes(${J(o.get)})`, must: [o.get, o.intro], never: [o.open] });
  if (!(await click(app, ".u-sheet", new RegExp(`^${o.get}$`)))) missed.push(`${o.as}-${tag}: no ${o.get}`);
  await shot(app, `${o.as}-code`, tag, { ready: `${text(".u-sheet")}.includes(${J(o.code)})`, must: [o.code, "Expires in", o.open, "Stop waiting"], never: [`${o.open} again`] });
  await click(app, ".u-sheet", new RegExp(`^${o.open}$`));
  await shot(app, `${o.as}-opened`, tag, { must: [`${o.open} again`] });
  notes.push(`${o.as}-${tag}: opened ${J(await app.run(`globalThis.__cfOpened ?? []`))}`);
  await app.run(`(globalThis.__cfApproved = true)`);
  await app.until(`!${text(".u-sheet")}.includes(${J(o.code)})`, 15_000).catch(() => missed.push(`${o.as}-${tag}: the code stayed after approval`));
  await wait(900);
  await shot(app, `${o.as}-connected`, tag, { scope: "body", must: ["Connected", "Profile name"], never: [o.code, "Connected as"] });
  await closeSheets(app);
  unseed(app, o.id);
}

const FOR = (process.env.SHOTS_FOR ?? "cloudflare,github,stripe-link").split(",");
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: MACHINE() });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      const said = (e) => missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      if (FOR.includes("cloudflare")) await walk(app, tag, mode).catch(said);
      for (const o of OTHERS) if (FOR.includes(o.id)) await walkOther(app, tag, mode, o).catch(said);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}\n` : "\nevery picture as asked\n"}`);
console.log(notes.join("\n"));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
