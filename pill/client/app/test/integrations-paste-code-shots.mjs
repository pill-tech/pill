// Pictures of a sign-in finished with a pasted code (Google Cloud, Firebase) for the UI quality gate's Layer 2
// (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a
// finger), and narrow (360x780, a finger: the session wraps), in Ink (dark) and Paper (light), on the real app against the branch's own hub and stand-in node:
//
//   gcp-1-ready      as it opens: its level, the machine it runs on, "Continue in browser"
//   gcp-3-code       the page open, the field for its code
//   gcp-4-filled     a code pasted: "Finish" ready
//   gcp-5-miss       a code with a space in it, said at the field
//   gcp-6-failed     a code that did not work
//   firebase-3-code  the same step with the session ID its page shows too
//   firebase-8-done  signed in
//   gcp-9-old-hub    on a hub that takes no pasted code: not listed, and its sheet, asked for by name, says so
//   gcp-10-another   a new profile beside another Google account's
//   gitlab-1-ways    a new profile of an integration with two ways in: both offered
//
// The machine's calls are answered in the page (integrations-paste-code-stand-in.mjs): nothing reaches Google.
//
//   CHROME=… node test/integrations-paste-code-shots.mjs [folder]   SHOTS_VIEWS=desktop,tablet,phone,narrow  SHOTS_MODES=ink,paper

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { GOOD, OLD_HUB, PASTE, SESSION } from "./integrations-paste-code-stand-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/paste-code-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const notes = [];
let missed = 0;
const text = `(document.querySelector('.u-sheet')?.innerText ?? '')`;
const FIELD = ".u-sheet .um-int-paste input";

const hub = (app, name, args) => execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: "ignore" });
const rows = (app, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
function clean(app) {
  for (const id of ["gcp", "firebase", "gitlab"]) {
    for (const p of rows(app, "integration_profile").filter((p) => p.integration_id === id)) hub(app, "integration.profile_remove", { profile: p.id });
    for (const c of rows(app, "integration_connection").filter((c) => c.integration_id === id)) hub(app, "integration.disconnect", { connection: c.id });
  }
}
const click = (app, re) => app.run(`(() => { const re = new RegExp(${J(re.source)}); const b = [...document.querySelectorAll('.u-sheet button')].filter((b) => b.getClientRects().length && !b.disabled && re.test(b.textContent.trim())).at(-1); if (!b) return false; b.click(); return true; })()`);
const SEG = ".u-sheet [data-k=provider] .u-seg [data-slot=segmented-control-item]";
/** The way chosen, as the control says it; "" where there is none to choose. */
const picked = (app) => app.run(`[...document.querySelectorAll(${J(SEG)})].filter((b) => ['aria-checked', 'aria-pressed', 'aria-selected'].some((a) => b.getAttribute(a) === 'true')).map((b) => b.textContent.trim()).join()`);
const paste = async (app, code) => {
  await app.run(`(() => { const f = document.querySelector(${J(FIELD)}); f?.focus(); f?.select(); return true; })()`);
  await app.send("Input.insertText", { text: code });
};

async function shot(app, name, tag, must, way = "") {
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
    for (const e of s.querySelectorAll('.um-int-paste *, .u-seg, .u-seg button, .u-sheet-f button')) { const q = e.getBoundingClientRect(); if (q.width && (q.left < r.left - 1 || q.right > r.right + 1)) out.push('clipped ' + e.className); }
    if (coarse) for (const e of s.querySelectorAll('.um-int-paste button, .um-int-paste input, .u-seg button, .u-sheet-f button')) { const q = e.getBoundingClientRect(); if (q.width && q.height < 43.5) out.push('short ' + Math.round(q.height) + ' ' + (e.textContent.trim() || e.className)); }
    return out; })()`);
  const chose = await picked(app);
  if (chose !== way) faults.push(`${chose || "no way"} chosen, not ${way || "none"}`);
  if (/[Ss]ervice account|Default project/.test(await app.run(text))) faults.push("asks for a key or a default project");
  // The row under the field: the page's button starts on the field's edge, the session's pill ends on its other one, and
  // the two are drawn one height (a finger's keep a clear edge inside their target).
  const row = await app.run(`(() => {
    const f = document.querySelector(${J(FIELD)}), b = document.querySelector('.u-sheet .um-int-paste-row > .u-btn'), c = document.querySelector('.u-sheet .um-int-session');
    if (!f || !b) return [];
    const out = [], r = (e) => e.getBoundingClientRect(), drawn = (e) => { const s = getComputedStyle(e); return r(e).height - (s.backgroundClip === 'padding-box' ? parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth) : 0); };
    if (Math.abs(r(b).left - r(f).left) > 1) out.push('Open the page again ' + (r(b).left - r(f).left) + "px off the field's edge");
    if (c && Math.abs(r(c).right - r(f).right) > 1) out.push('Session ID ' + (r(c).right - r(f).right) + "px off the field's end");
    if (c && Math.abs(drawn(b) - drawn(c)) > 0.5) out.push('the row is drawn ' + drawn(b) + ' and ' + drawn(c) + ' high');
    if (c && innerWidth < 390) {
      const k = c.querySelector('.u-ib');
      if (r(c).top < r(b).bottom) out.push('the row does not wrap');
      if (Math.abs(r(c).left - r(f).left) > 1) out.push('Session ID ' + (r(c).left - r(f).left) + "px off the field's edge");
      if (Math.abs(r(k).right - r(c).right) > 1) out.push('its copy ' + (r(k).right - r(c).right) + "px off the pill's end");
    } else if (c && Math.abs(r(b).top - r(c).top) > 1) out.push('the row wraps');
    return out; })()`);
  faults.push(...row);
  if (/Connected as (Firebase|Google Cloud)/.test(await app.run(text))) faults.push("connected as the product");
  if (late || faults.length) missed++;
  notes.push(`${name}-${tag}: ${late || faults.length ? `FAIL ${[late, ...faults].filter(Boolean).join("; ")} | ${String(await app.run(text)).replace(/\s+/g, " ").slice(0, 400)}` : "ok"}`);
}

async function open(app, mode, id, seed, oldHub = false) {
  clean(app);
  seed?.();
  await app.run(`(${oldHub ? `sessionStorage.setItem(${J(OLD_HUB)}, "1")` : `sessionStorage.removeItem(${J(OLD_HUB)})`}, true)`);
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)} && Array.isArray(__pill.the?.()?.status?.features)`, 30_000);
  // Where it is not listed it has no page: its sheet is asked for from the area's first.
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: oldHub ? [] : [id] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await wait(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: id })}), true)`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
  await wait(300);
}

async function walk(app, tag, mode) {
  await open(app, mode, "gcp");
  await shot(app, "gcp-1-ready", tag, ["Connect Google Cloud", "Continue in browser"]);
  await click(app, /^Continue in browser$/);
  await shot(app, "gcp-3-code", tag, ["Verification code", "Open the page again", "Stop waiting"]);
  await paste(app, GOOD);
  await shot(app, "gcp-4-filled", tag, ["Finish"]);
  await paste(app, "4/0Ab two");
  await click(app, /^Finish$/);
  await shot(app, "gcp-5-miss", tag, ["with no spaces"]);
  await paste(app, "4/wrong");
  await click(app, /^Finish$/);
  await shot(app, "gcp-6-failed", tag, ["That code did not work", "Try again"]);
  await open(app, mode, "gcp", null, true);
  await shot(app, "gcp-9-old-hub", tag, ["not in the catalog", "Close"]);
  await open(app, mode, "firebase");
  await click(app, /^Continue in browser$/);
  await shot(app, "firebase-3-code", tag, ["Session ID", SESSION, "Verification code"]);
  await paste(app, GOOD);
  await click(app, /^Finish$/);
  await shot(app, "firebase-8-done", tag, ["Connected", "Profile name", "Done"]);
  const beside = (id, more) => () => {
    hub(app, "integration.connect", { integration_id: id, default_node: rows(app, "node").find((n) => !n.revoked && !n.sandbox)?.id });
    hub(app, "integration.profile_add", { integration_id: id, name: "Servers", ...more });
  };
  await open(app, mode, "gcp", beside("gcp", {}));
  await shot(app, "gcp-10-another", tag, ["New Google Cloud profile", "Continue in browser"]);
  await open(app, mode, "gitlab", beside("gitlab", { provider: "token" }));
  await shot(app, "gitlab-1-ways", tag, ["New GitLab profile", "Access token"], "Browser sign-in");
}

const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true], ["narrow", 360, 780, true]].filter(([v]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(v));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));
for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB() });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PASTE });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode).catch((e) => (missed++, notes.push(`${view}-${mode}: FAIL ${String(e.message ?? e).slice(0, 300)}`)));
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n`);
console.log(notes.join("\n"));
console.log(missed ? `shots: ${missed} not as asked` : "shots: every picture as asked");
process.exitCode = missed ? 1 : 0;
