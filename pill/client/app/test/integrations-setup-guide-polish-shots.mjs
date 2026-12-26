// Pictures of built-ins with several ways in and no line over them all (waves/active #75467), for the UI
// quality gate's Layer 3 (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet (834x1194, a finger) and
// phone (390x844, a finger), in Ink (dark) and Paper (light), on the running app against the branch's own hub and
// stand-in node:
//
//   c-m365-personal        Microsoft 365, Personal
//   d-m365-work            Microsoft 365, Work or school
//   e-aws-sso              AWS, IAM Identity Center
//   f-aws-key              AWS, Access key
//   g-cloudflare-oauth     Cloudflare, its account
//   h-cloudflare-token     Cloudflare, API token
//   i-gitlab-browser       GitLab, Browser sign-in
//   j-gitlab-token         GitLab, Access token
//   k-page-aws             AWS's page, not connected: no Setup section
//   l-page-m365            Microsoft 365's page, not connected: no Setup section
//
// Not here, as the app draws no sheet for either: Calendar & Contacts (vdirsyncer), held back (`HIDDEN_CATALOG_IDS`), and
// a plugin of the member's own, which the sheet's catalog does not list. integrations-wave-4a.test.mjs holds both.
//
// Each picture is checked as it is taken: that no guide is drawn, that the old line is not said, and
// that nothing runs sideways, over the right integration's page. How far a sheet scrolls is said beside it. An error the
// page says fails the run. Nothing reaches a vendor.
//
//   CHROME=… node test/integrations-setup-guide-polish-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/setup-guide-polish-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/setup-guide-polish-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const notes = [];

/** What the sheet on show, else the page, says, and the guides drawn on it. */
const LOOK = `(() => {
  const sheet = [...document.querySelectorAll(".u-sheet")].filter((s) => s.getClientRects().length).at(-1);
  const at = sheet ?? document.querySelector(".us-page");
  return {
    sheet: !!sheet,
    words: at?.innerText ?? "",
    guides: [...(at?.querySelectorAll(".um-int-setup-guide") ?? [])].map((g) => g.innerText.trim()),
    setup: !!document.getElementById("int-setup"),
    sideways: document.documentElement.scrollWidth - innerWidth,
    /** How far the sheet's body scrolls, in CSS pixels: 0 where it all fits. */
    over: Math.max(0, ...[...(sheet?.querySelectorAll(".u-sheet-b") ?? [])].map((b) => b.scrollHeight - b.clientHeight)),
    inside: !!sheet && [...sheet.querySelectorAll(".u-sheet-b")].some((b) => b.scrollWidth > b.clientWidth),
  };
})()`;

async function shot(app, name, tag, { ready, sheet = true, never = [] }) {
  const file = `${name}-${tag}.png`;
  try {
    const late = await app.until(ready, 15_000).then(() => "", () => "not ready in 15s");
    await wait(450);
    await app.until(`(() => { const s = document.querySelector(".u-sheet"); return !s || document.getAnimations().every((a) => a.playState !== "running" || !a.effect?.target?.contains(s)); })()`, 3000).catch(() => {});
    const l = await app.run(LOOK);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    const words = l.words.replace(/\s+/g, " ");
    const bad = [
      late,
      l.sheet === sheet ? "" : sheet ? "no sheet" : "a sheet over the page",
      l.guides.length ? `a guide: ${J(l.guides)}` : "",
      !sheet && l.setup ? "a Setup section" : "",
      ...never.map((s) => (words.includes(s) ? `says ${J(s)}` : "")),
      l.sideways > 0 ? `sideways ${l.sideways}px` : "",
      l.inside ? "the sheet scrolls sideways" : "",
    ].filter(Boolean);
    notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}${sheet ? `, scrolls ${l.over}px` : ""}`);
    if (bad.length) {
      notes.push(`  it said: ${words.slice(0, 700)}`);
      missed.push(`${file}: ${bad.join("; ")}`);
    }
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

async function walk(app, tag, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== "undefined" && !!document.querySelector(".col") && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
  /** Whether the page on show is this integration's own, by its title: the one before it has a title and a What runs too. */
  const on = (title) => `document.querySelector(".us-page #us-t")?.textContent.trim() === ${J(title)}`;
  const page = async (title, id) => {
    await app.run(`(() => { for (const b of document.querySelectorAll(".u-sheet .u-sheet-x")) b.click(); return true; })()`);
    await app.until(`!document.querySelector(".u-sheet")`, 5000).catch(() => {});
    await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} }), true)`);
    await app.until(on(title), 20_000).catch(() => {});
    await wait(300);
  };
  /** A sheet over its integration's own page, on the way named, ready once it says `ready`. */
  const sheet = async (name, [title, id], provider, ready, more) => {
    await page(title, id);
    await app.run(`(__pill.integrations.openSetup(${J({ integration: id, provider })}), true)`);
    await shot(app, name, tag, { ready: `${on(title)} && (document.querySelector(".u-sheet")?.innerText ?? "").includes(${J(ready)})`, ...more });
  };
  const M365 = ["Microsoft 365", "microsoft-365"];
  const AWS = ["AWS", "aws"];
  const CLOUDFLARE = ["Cloudflare", "cloudflare"];
  const GITLAB = ["GitLab", "gitlab"];
  await sheet("c-m365-personal", M365, "personal", "Get a code", { never: ["Pick your account type", "enter the code"] });
  await sheet("d-m365-work", M365, "work", "Directory (tenant) ID", { never: ["Pick your account type", "enter the code"] });
  await sheet("e-aws-sso", AWS, "sso", "AWS access portal URL", { never: ["or paste an access key"] });
  await sheet("f-aws-key", AWS, "access_key", "Secret access key", { never: ["Sign in through your AWS access portal", "Prefer a key for an IAM user", "temporary credentials only"] });
  await sheet("g-cloudflare-oauth", CLOUDFLARE, "oauth", "Get a code", { never: ["or paste an API token"] });
  await sheet("h-cloudflare-token", CLOUDFLARE, "api_token", "User and account API tokens", { never: ["Sign in with your Cloudflare account"] });
  await sheet("i-gitlab-browser", GITLAB, "browser", "Server", { never: ["or paste a personal access token"] });
  await sheet("j-gitlab-token", GITLAB, "token", "Personal access token", { never: ["Sign in through your browser"] });
  for (const [name, [title, id]] of [["k-page-aws", AWS], ["l-page-m365", M365]]) {
    await page(title, id);
    await shot(app, name, tag, { sheet: false, ready: `${on(title)} && !!document.getElementById("int-runs")` });
  }
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.listen?.();
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "window.open = () => null;" });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const from = app.said?.length ?? 0;
    for (const mode of MODES) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
    const errors = (app.said ?? []).slice(from).filter((s) => s.level === "error");
    notes.push(`${view}: ${errors.length} errors said by the page`);
    for (const e of errors.slice(0, 10)) missed.push(`${view}: the page said: ${e.text.slice(0, 300)}`);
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
process.exitCode = missed.length ? 1 : 0;
