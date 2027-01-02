// Pictures of Linear, Sentry and Supabase on their vendors' own servers (`remote_mcp_oauth`, run by the hub) for the UI
// quality gate, at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink
// (dark) and Paper (light), against the branch's own hub and the built app:
//
//   catalog-<id>      its row on its shelf of Settings → Integrations
//   page-<id>         its page, not connected
//   sheet-<id>        its Connect sheet as it opens: nothing to type, Standard chosen, one press to the vendor
//   readonly-<id>     the same with Read-only chosen
//   waiting-<id>      the wait once the vendor's page is open
//   paste-supabase    the same with "Paste address instead" pressed
//   page-courtlistener  another vendor that publishes its server's source: Source is Public
//   health-*, signin-*  (phone) Supabase's page and a profile's, connected, no sheet over them: signed in, then two
//                     profiles signed out, one with a long name. The section's action is the button in its head.
//
// Each sheet is also held to what the picture is for: no field at all, no key, token or slug asked for, two levels and
// never Admin, its button whole and inside the screen, nothing sideways. A miss is printed, and the run exits 1.
//
// Only the hosted sign-in's own calls are answered in the page (as integrations-remote-mcp-oauth-shots.mjs answers
// them), so nothing reaches a vendor and no tab opens; everything else is the real hub's.
//
//   CHROME=… node test/integrations-hosted-trio-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/hosted-trio-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_ONLY=linear,sentry,supabase

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

// The sheet where the member may bring the address back: every hub catches it itself now, unless told not to.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-oauth_loopback_capture" });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");

const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/hosted-trio-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const picked = (name, all) => all.filter((x) => !process.env[name] || process.env[name].split(",").includes(Array.isArray(x) ? x[0] : x));

const TRIO = picked("SHOTS_ONLY", [
  ["linear", "Linear", "Projects & Tasks", "mcp.linear.app"],
  ["sentry", "Sentry", "Software & Cloud", "mcp.sentry.dev"],
  ["supabase", "Supabase", "Software & Cloud", "mcp.supabase.com"],
]);
const VIEWS = picked("SHOTS_VIEWS", [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
]);
const MODES = picked("SHOTS_MODES", ["ink", "paper"]);
const missed = [];
let taken = 0;

/** A command to the demo's own hub, as its owner or (`asHub`) as the hub itself. */
const cmd = (app, name, args, asHub = false) => {
  const said = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(asHub ? ["--as-hub"] : []), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  if (said?.ok === false) throw new Error(`${name}: ${J(said).slice(0, 300)}`);
  return said?.result?.output?.row?.id ?? said?.output?.row?.id ?? said?.result?.row?.id ?? "";
};

/** The site each is approved on, as its wait says it. */
const AT = { linear: "mcp.linear.app", sentry: "mcp.sentry.dev", supabase: "api.supabase.com" };
/** The page's stand-in for the hub's hosted sign-in calls: a start at the vendor's address, then pending. */
const STUB = `(() => {
  window.open = () => null;
  const AT = { linear: "https://mcp.linear.app/authorize", sentry: "https://mcp.sentry.dev/oauth/authorize", supabase: "https://api.supabase.com/v1/oauth/authorize" };
  const answer = (name, args) => {
    const flow_id = "rmf_shots";
    if (name.endsWith("_start")) return { kind: "integration_remote_mcp_oauth_started", flow_id, authorize_url: AT[args.integration_id] + "?client_id=pill&state=shots", redirect_uri: (args.callback_origin || location.origin) + "/oauth/remote-mcp/callback", callback_mode: "hub", expires_in_secs: 600 };
    if (name.endsWith("_cancel")) return { kind: "integration_remote_mcp_oauth_cancelled", flow_id, cancelled: true };
    return { kind: "integration_remote_mcp_oauth", flow_id, state: "pending" };
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      if (m && m.op === "cmd" && typeof m.name === "string" && m.name.startsWith("integration.remote_mcp_oauth_")) {
        const data = { op: "answer", answer: { id: m.id, ok: true, rev: 0, output: answer(m.name, m.args || {}) } };
        setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 40);
        return;
      }
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const SHEET = ".u-sheet";
const text = (scope) => `(document.querySelector(${J(scope)})?.innerText ?? '')`;
/**
 * An expression that presses something, run as a person's own press (`userGesture`): a script's bare `click()` is none,
 * and the sheet then says the vendor's page is still to be opened, as it would be in a browser that held it back.
 */
const press = async (app, expression) => (await app.send("Runtime.evaluate", { expression, returnByValue: true, userGesture: true })).result?.value;
const click = (app, scope, words) =>
  press(app, `(() => { const b = [...document.querySelectorAll(${J(`${scope} button, ${scope} [role=radio], ${scope} [role=tab]`)})].filter((b) => b.getClientRects().length && !b.disabled && (b.textContent || '').trim().startsWith(${J(words)})).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center', inline: 'center' }); b.click(); return true; })()`);

/** What is wrong on the page as it stands: words missing or never to be said, anything sideways, and `more`'s own. */
async function shot(app, name, { ready, scope, must = [], never = [], more = "[]" }) {
  const late = await app.until(ready, 15_000).then(() => [], () => ["not ready in 15s"]);
  await wait(500);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(g.data, "base64"));
  taken++;
  const words = String(await app.run(text(scope)));
  const sideways = await app.run("document.documentElement.scrollWidth - innerWidth");
  const bad = [...late, ...must.filter((w) => !words.includes(w)).map((w) => `missing "${w}"`), ...never.filter((re) => re.test(words)).map((re) => `says ${re}`), ...(sideways > 0 ? [`sideways ${sideways}px`] : []), ...(await app.run(more))];
  if (bad.length) missed.push(`${name}: ${bad.join("; ")}\n    it said: ${words.replace(/\s+/g, " ").slice(0, 500)}`);
}

/** The open sheet, held to one press: no field to fill, its button whole and in sight. */
const ONE_PRESS = `(() => {
  const s = document.querySelector('${SHEET}'); if (!s) return ['no sheet'];
  const bad = [];
  const fields = [...s.querySelectorAll('input:not([type=radio]):not([type=checkbox]), textarea, select')].filter((f) => f.getClientRects().length);
  if (fields.length) bad.push(fields.length + ' field(s) to fill');
  const b = [...s.querySelectorAll('button')].find((b) => /^Continue to /.test((b.textContent || '').trim()));
  const r = b?.getBoundingClientRect();
  if (!r) bad.push('no Continue button');
  else if (r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight) bad.push('its button is out of the screen');
  else if (b.scrollWidth > b.clientWidth + 1) bad.push('its button is cut');
  for (const e of s.querySelectorAll('p, code, button, span')) if (e.getClientRects().length && e.getBoundingClientRect().right > s.getBoundingClientRect().right + 1) { bad.push('past the sheet: ' + (e.textContent || '').trim().slice(0, 40)); break; }
  return bad;
})()`;

const go = (app, ...path) => app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) })} }), true)`);
/** The page's "What runs": its Source word, and its server's address in the app's own monospace. */
const WHAT_RUNS = (source) => `(() => {
  const rows = [...document.querySelectorAll('.us-sec[aria-labelledby="int-runs"] .us-row')];
  const row = (name) => rows.find((r) => (r.innerText || '').trim().startsWith(name));
  const bad = [];
  if (!(row('Source')?.innerText || '').includes(${J(source)})) bad.push('Source is not ${source}');
  const font = getComputedStyle(row('Server')?.querySelector('code') ?? document.body).fontFamily;
  if (!/JetBrains/i.test(font)) bad.push('the address is set in ' + font);
  return bad;
})()`;
/** A section's action on a phone: the button in its head, whole and in the column, and no bare row under it. */
const HEAD_BUTTON = (id) => `(() => {
  const s = document.querySelector('.us-sec[aria-labelledby="${id}"]'); if (!s) return ['no ${id} section'];
  const shown = (e) => !!e && e.getClientRects().length > 0;
  const bad = [];
  const b = s.querySelector(':scope > .us-sec-h > .us-sec-a');
  if (!shown(b)) bad.push('no button in its head');
  else {
    const r = b.getBoundingClientRect(); const c = s.getBoundingClientRect();
    if (r.right > c.right + 1 || r.left < c.left) bad.push('its button leaves the column');
    if (r.height < 32) bad.push('its button is ' + Math.round(r.height) + 'px tall');
  }
  if ([...s.querySelectorAll(':scope > .us-row.us-add')].some(shown)) bad.push('its bare row still shows');
  return bad;
})()`;
/** The paste line's words on the column's edge, where the wait's own line starts, and 44px tall under a finger. */
const PASTE_EDGE = `(() => {
  const b = document.querySelector('.um-int-f[data-k="paste"] > .um-int-way'); const w = document.querySelector('.um-int-wait');
  if (!b || !w) return ['no paste line'];
  const off = b.getBoundingClientRect().left + parseFloat(getComputedStyle(b).paddingLeft) - w.getBoundingClientRect().left;
  const bad = Math.abs(off) > 1.5 ? ['its words start ' + off.toFixed(1) + 'px off the column'] : [];
  if (matchMedia('(pointer: coarse)').matches && b.getBoundingClientRect().height < 44) bad.push('under a finger it is ' + b.getBoundingClientRect().height + 'px tall');
  return bad;
})()`;
const ASKS = [/api key/i, /access token/i, /auth token/i, /\bslug\b/i, /paste/i, /\bAdmin\b/];

async function walk(app, [id, name, shelf, host], tag) {
  await go(app);
  await app.until(`!!document.querySelector('.us-page [role=tab]')`, 20_000);
  if (!(await click(app, ".us-page", shelf))) missed.push(`catalog-${id}-${tag}: no ${shelf} tab`);
  const row = `[...document.querySelectorAll('.us-page .um-int-row')].find((r) => (r.innerText || '').trim().split('\\n')[0].trim() === ${J(name)})`;
  await app.until(`!!(${row})`, 15_000).catch(() => {});
  await app.run(`(${row})?.scrollIntoView({ block: 'center' }), true`);
  await shot(app, `catalog-${id}-${tag}`, { ready: `!!(${row})`, scope: ".us-page", must: [name] });

  await go(app, id);
  await shot(app, `page-${id}-${tag}`, { ready: `document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(name)}`, scope: ".us-page", must: [name, "Pill cannot inspect it"], never: [/api key/i, /\bslug\b/i, /cannot check/], more: WHAT_RUNS("Pill cannot inspect it") });

  await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
  const idle = { ready: `${text(SHEET)}.includes(${J(`Continue to ${name}`)})`, scope: SHEET, must: [`Continue to ${name}`, "This server runs outside Pill at ", host, "Read-only", "Standard", ", so Pill cannot inspect its code."], never: [...ASKS, /cannot check/], more: ONE_PRESS };
  await shot(app, `sheet-${id}-${tag}`, idle);
  if (!(await click(app, SHEET, "Read-only"))) missed.push(`readonly-${id}-${tag}: no Read-only to choose`);
  await shot(app, `readonly-${id}-${tag}`, idle);
  if (!(await click(app, SHEET, `Continue to ${name}`))) missed.push(`waiting-${id}-${tag}: no Continue`);
  await shot(app, `waiting-${id}-${tag}`, { ready: `${text(SHEET)}.includes('Waiting for sign-in')`, scope: SHEET, must: ["Waiting for sign-in", AT[id], "Stop waiting"], never: [/api key/i, /\bslug\b/i], more: PASTE_EDGE });
  if (id === "supabase") {
    if (!(await click(app, SHEET, "Paste address instead"))) missed.push(`paste-${id}-${tag}: no Paste address instead`);
    await shot(app, `paste-${id}-${tag}`, { ready: `!!document.querySelector('.u-sheet input[type=url]')`, scope: SHEET, must: ["Waiting for sign-in", AT[id], "Address you were sent to", "Copy it from the address bar after you approve.", "Open the page again", "Finish", "Stop waiting"] });
  }
  await click(app, SHEET, "Stop waiting");
  await wait(400);
  await app.run(`(document.querySelector('.u-sheet .u-sheet-x')?.click(), true)`);
  await app.until(`!document.querySelector('.u-sheet')`, 5_000).catch(() => {});
}

/** Supabase connected, on a phone, with no sheet over it: two profiles signed in, then both signed out. */
async function connected(app, open) {
  cmd(app, "integration.connect", { integration_id: "supabase" });
  const long = "Northfield production databases, Europe";
  const add = (name, slug) => cmd(app, "integration.profile_add", { integration_id: "supabase", name, slug, account_label: "", capability_tier: "standard" });
  const made = [add("Work", "work"), add(long, "northfield")];
  for (const [state, word] of [["ok", "in"], ["expired", "out"]]) {
    for (const profile of made) cmd(app, "hub.integration_profile_checked", { profile, auth_state: state, ...(state === "ok" ? {} : { auth_reason: "it is not signed in" }) }, true);
    for (const mode of MODES) {
      await open(mode);
      const tag = `${word}-phone-${mode === "ink" ? "dark" : "light"}`;
      await go(app, "supabase");
      await shot(app, `health-signed-${tag}`, { ready: `!!document.querySelector('.us-sec[aria-labelledby="int-health"]')`, scope: ".us-page", must: ["Health", "Work", long, "New profile", state === "ok" ? "Test connection" : "Sign in"], more: HEAD_BUTTON("int-health") });
      await go(app, "supabase", "northfield");
      await app.until(`!!document.querySelector('.us-sec[aria-labelledby="int-sign-in"]')`, 15_000).catch(() => {});
      await app.run(`(document.querySelector('.us-sec[aria-labelledby="int-sign-in"]')?.scrollIntoView({ block: 'center' }), true)`);
      await shot(app, `signin-signed-${tag}`, { ready: `!!document.querySelector('.us-sec[aria-labelledby="int-sign-in"]')`, scope: ".us-page", must: [long], more: HEAD_BUTTON("int-sign-in") });
    }
  }
}

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const open = async (mode) => {
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
    };
    for (const mode of MODES) {
      await open(mode);
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      for (const one of TRIO) await walk(app, one, tag).catch((e) => missed.push(`${one[0]}-${tag}: ${String(e.message ?? e).slice(0, 300)}`));
      await go(app, "courtlistener");
      await shot(app, `page-courtlistener-${tag}`, { ready: `document.querySelector('.us-page #us-t')?.textContent.trim() === "CourtListener"`, scope: ".us-page", must: ["CourtListener"], more: WHAT_RUNS("Pill cannot inspect it") });
    }
    if (view === "phone") await connected(app, open);
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

const said = `shots: ${taken} taken in ${out}\n${missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked"}`;
writeFileSync(join(out, "notes.txt"), `${said}\n`);
console.log(said);
process.exitCode = missed.length ? 1 : 0;
