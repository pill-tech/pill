// Pictures of the hosting CLIs' browser sign-ins (Fly.io, Railway, Netlify, Heroku, PlanetScale) and, beside them, GitHub's
// code sign-in, for the UI quality gate's Layer 2 (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet
// (834x1194, a finger) and phone (390x844, a finger), in Ink (dark) and Paper (light), on the real app against the
// branch's own hub and stand-in node:
//
//   <id>-1-first     as it opens: its two ways, "Get sign-in link" or "Get a code" (Heroku: where it may be approved from)
//   <id>-2-ready     the link or the code its program shows, at its real length
//   <id>-3-again     its page opened once: "Open … again"
//   <id>-4-expired   it ran out
//   <id>-5-failed    it was not approved
//   <id>-6-done      signed in, its profile named
//   <id>-7-token     the token way
//   flyctl-8-filled  a code pasted: "Finish sign-in"
//   flyctl-9-miss    a code Fly.io turned down, said at the field
//   flyctl-10-checking  a pasted code on its way: the field gone until it is answered
//
// The machine's calls are answered in the page (integrations-paste-code-stand-in.mjs): nothing reaches a vendor.
//
//   CHROME=… node test/integrations-dev-clis-shots.mjs [folder]   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_IDS=flyctl,heroku

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { DEVICE, GOOD, PASTE } from "./integrations-paste-code-stand-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/dev-clis-shots");
mkdirSync(out, { recursive: true });
const NAMES = { flyctl: "Fly.io", railway: "Railway", netlify: "Netlify", heroku: "Heroku", planetscale: "PlanetScale", github: "GitHub" };
const IDS = Object.keys(NAMES).filter((id) => !process.env.SHOTS_IDS || process.env.SHOTS_IDS.split(",").includes(id));
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const notes = [];
let missed = 0;
const text = `(document.querySelector('.u-sheet')?.innerText ?? '')`;
const FIELD = ".u-sheet .um-int-paste input";

const hub = (app, name, args) => execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: "ignore" });
const rows = (app, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
function clean(app) {
  for (const p of rows(app, "integration_profile").filter((p) => p.integration_id in NAMES)) hub(app, "integration.profile_remove", { profile: p.id });
  for (const c of rows(app, "integration_connection").filter((c) => c.integration_id in NAMES)) hub(app, "integration.disconnect", { connection: c.id });
}
const click = (app, re) => app.run(`(() => { const re = new RegExp(${J(re.source)}); const b = [...document.querySelectorAll('.u-sheet button')].filter((b) => b.getClientRects().length && !b.disabled && re.test(b.textContent.trim())).at(-1); if (!b) return false; b.click(); return true; })()`);
const paste = async (app, code) => {
  await app.run(`(() => { const f = document.querySelector(${J(FIELD)}); f?.focus(); f?.select(); return true; })()`);
  await app.send("Input.insertText", { text: code });
};

async function shot(app, name, tag, must, never = []) {
  const late = await app.until(must.map((m) => `${text}.includes(${J(m)})`).join(" && "), 12_000).then(() => "", () => "late");
  await wait(400);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}-${tag}.png`), Buffer.from(g.data, "base64"));
  // Nothing clipped, nothing sideways, and a finger's targets where there is a finger.
  const faults = await app.run(`(() => {
    const s = document.querySelector('.u-sheet'); if (!s) return ['no sheet'];
    const out = []; const r = s.getBoundingClientRect(); const coarse = matchMedia('(pointer: coarse)').matches;
    if (document.documentElement.scrollWidth > innerWidth) out.push('sideways');
    const b = s.querySelector('.u-sheet-b'); if (b && b.scrollWidth > b.clientWidth + 1) out.push('body sideways');
    for (const e of s.querySelectorAll('.um-int-paste *, .um-int-code, .um-int-approve, .um-int-approve > *, .um-int-code-m *, .u-seg, .u-seg button, .u-sheet-f button')) { const q = e.getBoundingClientRect(); if (q.width && (q.left < r.left - 1 || q.right > r.right + 1)) out.push('clipped ' + e.className); }
    for (const e of s.querySelectorAll('.u-sheet-f button')) if (e.scrollWidth > e.clientWidth + 1) out.push('cut ' + e.textContent.trim());
    if (coarse) for (const e of s.querySelectorAll('.um-int-paste input, .um-int-code button, .um-int-approve button, .u-seg button, .u-sheet-f button')) { const q = e.getBoundingClientRect(); if (q.width && q.height < 43.5) out.push('short ' + Math.round(q.height) + ' ' + (e.textContent.trim() || e.className)); }
    return out; })()`);
  const now = String(await app.run(text));
  for (const w of never) if (now.includes(w)) faults.push(`says "${w}"`);
  if (late || faults.length) missed++;
  notes.push(`${name}-${tag}: ${late || faults.length ? `FAIL ${[late, ...faults].filter(Boolean).join("; ")} | ${now.replace(/\s+/g, " ").slice(0, 400)}` : "ok"}`);
}

async function open(app, mode, id) {
  clean(app);
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)} && Array.isArray(__pill.the?.()?.status?.features)`, 30_000);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await wait(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
  await wait(300);
}
const ends = (app, state) => app.run(`(globalThis.__deviceEnd = ${J(state)}, true)`);

async function walk(app, tag, mode, id) {
  const who = NAMES[id];
  const github = id === "github";
  const says = DEVICE[id];
  const first = says.device_code ? "Get a code" : "Get sign-in link";
  const start = /^Get sign-in link$|^Get a code$|^Try again$|^Get a new (link|code)$/;
  const clock = says.expires_in_secs ? ["Expires in"] : [];
  const noClock = says.expires_in_secs ? [] : ["Expires in"];
  const shown = says.device_code ? [says.device_code, github ? "Enter it at" : "Confirm it at"] : ["Copy link", id === "heroku" ? "'s network" : "Approve access in your browser"];
  await open(app, mode, id);
  await shot(app, `${id}-1-first`, tag, [first, ...(id === "heroku" ? ["same network"] : [])], ["Pill gets", "Pill asks", "Expires in"]);
  await click(app, start);
  await shot(app, `${id}-2-ready`, tag, [...shown, `Open ${who}`, "Stop waiting", ...clock, ...(id === "flyctl" ? ["paste it here"] : [])], [...noClock, `Open ${who} again`]);
  if (id === "flyctl") {
    await paste(app, GOOD);
    await shot(app, "flyctl-8-filled", tag, ["Finish sign-in"]);
    await paste(app, "fly-too-early");
    await click(app, /^Finish sign-in$/);
    await shot(app, "flyctl-9-miss", tag, ["That code did not work"], ["exit code", "Error:"]);
    await app.run("(globalThis.__pasteSlow = 6000, true)");
    await paste(app, GOOD);
    await click(app, /^Finish sign-in$/);
    await shot(app, "flyctl-10-checking", tag, ["Checking code", "Stop waiting"], ["paste it here", "Waiting"]);
    await open(app, mode, id);
    await click(app, start);
    await app.until(`${text}.includes(${J(`Open ${who}`)})`, 12_000);
  }
  await click(app, new RegExp(`^Open ${who.replace(".", "\\.")}$`));
  await shot(app, `${id}-3-again`, tag, [...shown, `Open ${who} again`]);
  await ends(app, "expired");
  await shot(app, `${id}-4-expired`, tag, [says.device_code ? "Get a new code" : "Get a new link"]);
  await ends(app, "failed");
  await click(app, start);
  await shot(app, `${id}-5-failed`, tag, ["The sign-in was not approved.", "Try again", ...(id === "heroku" ? ["same network"] : [])], ["exit code"]);
  await ends(app, "done");
  await click(app, start);
  await shot(app, `${id}-6-done`, tag, ["Connected", "Profile name", "Done"]);
  await ends(app, "");
  await open(app, mode, id);
  const token = await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet [data-k=provider] .u-seg [data-slot=segmented-control-item]')].find((b) => /token/i.test(b.textContent)); if (!b) return false; b.click(); return true; })()`);
  if (token) await shot(app, `${id}-7-token`, tag, ["oken"]);
  else notes.push(`${id}-7-token-${tag}: no token way beside it`);
}

const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]].filter(([v]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(v));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "integration_dev_clis_native_login" });
for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PASTE });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES)
      for (const id of IDS) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode, id).catch((e) => (missed++, notes.push(`${id}-${view}-${mode}: FAIL ${String(e.message ?? e).slice(0, 300)}`)));
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n`);
console.log(notes.join("\n"));
console.log(missed ? `shots: ${missed} not as asked` : "shots: every picture as asked");
process.exitCode = missed ? 1 : 0;
