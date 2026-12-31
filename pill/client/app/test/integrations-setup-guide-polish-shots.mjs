// Pictures of built-ins that say their setup once (waves/active #75467, #77907, #83438, #87392, #87565): several ways in and no
// line over them all, or one way whose line is not said again at its link and under its field. For the UI quality gate's
// Layer 3 (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet (834x1194, a finger) and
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
//   m-heroku-browser       Heroku, Browser sign-in
//   n-heroku-token         Heroku, API token
//   o-netlify-browser      Netlify, Browser sign-in
//   p-netlify-token        Netlify, API token
//   q-railway-browser      Railway, Browser sign-in
//   r-railway-token        Railway, API token
//   s-sanity-token         Sanity, its one way: where the token is made is said once
//   t-page-heroku          Heroku's page, not connected: no Setup section
//   u-page-netlify         Netlify's page, not connected: no Setup section
//   v-page-railway         Railway's page, not connected: no Setup section
//   w-page-sanity          Sanity's page, not connected: no Setup section
//   aa-hetzner-token       Hetzner Cloud, its one way, and so on to ak: where a key is made is said at its link
//   ab-figma-code-connect  Figma Code Connect
//   ac-figma-token         Figma: its scopes are ticks, as Figma Code Connect's are
//   ad-hostinger-token     Hostinger
//   ae-contabo-keys        Contabo: the page its three keys come from is said once, over them
//   af-vultr-token         Vultr
//   ag-linode-token        Linode
//   ah-circleci-token      CircleCI
//   ai-dropbox-sign-key    Dropbox Sign
//   aj-google-places-key   Google Places: keeps the line that says to turn the two APIs on
//   ak-govinfo-key         GovInfo
//   al-zotero-key          Zotero: its one page is named for the key, not the user ID
//   am-digitalocean-token  DigitalOcean: its scopes are said for each level alone
//   ba-page-hetzner        Hetzner Cloud's page, not connected: no Setup section
//   bb-page-figma          Figma's page, not connected: no Setup section
//   bc-page-google-places  Google Places's page, not connected: its line and its guide's link
//   bd-page-contabo        Contabo's page, not connected: no Setup section
//   be-page-zotero         Zotero's page, not connected: no Setup section
//   bf-page-digitalocean   DigitalOcean's page, not connected: no Setup section
//
// Not here, as the app draws no sheet for either: Calendar & Contacts (vdirsyncer), held back (`STAGED_BUILT_INS`), and
// a plugin of the member's own, which the sheet's catalog does not list. integrations-wave-4a.test.mjs holds both.
//
// Each picture is checked as it is taken: that no guide is drawn but where one is asked for, by its words, that the old
// line is not said, and that nothing runs sideways, over the right integration's page. How far a sheet scrolls is said beside it. An error the
// page says fails the run. Nothing reaches a vendor.
//
//   CHROME=… node test/integrations-setup-guide-polish-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/setup-guide-polish-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_NAMES=m,n,s (by letter)  SHOTS_DIST=<built app>
//   A run that takes no picture fails.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/setup-guide-polish-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wanted = (name) => !process.env.SHOTS_NAMES || process.env.SHOTS_NAMES.split(",").includes(name.split("-")[0]);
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

async function shot(app, name, tag, { ready, sheet = true, never = [], guide }) {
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
      guide ? (l.guides.length === 1 && guide.every((s) => l.guides[0].replace(/\s+/g, " ").includes(s)) ? "" : `not the guide asked for: ${J(l.guides)}`) : l.guides.length ? `a guide: ${J(l.guides)}` : "",
      !sheet && l.setup !== !!guide ? (guide ? "no Setup section" : "a Setup section") : "",
      ...never.map((s) => (words.includes(s) ? `says ${J(s)}` : "")),
      l.sideways > 0 ? `sideways ${l.sideways}px` : "",
      l.inside ? "the sheet scrolls sideways" : "",
    ].filter(Boolean);
    if (guide) notes.push(`${file}: its guide says ${J(l.guides)}`);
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
    if (!wanted(name)) return;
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
  const HEROKU = ["Heroku", "heroku"];
  const NETLIFY = ["Netlify", "netlify"];
  const RAILWAY = ["Railway", "railway"];
  const SANITY = ["Sanity", "sanity"];
  const both = { never: ["both act as your"] };
  await sheet("m-heroku-browser", HEROKU, "browser", "Get sign-in link", both);
  await sheet("n-heroku-token", HEROKU, "api_token", "Authorization token", both);
  await sheet("o-netlify-browser", NETLIFY, "browser", "Get sign-in link", both);
  await sheet("p-netlify-token", NETLIFY, "api_token", "Acts as your Netlify user", both);
  await sheet("q-railway-browser", RAILWAY, "browser", "Get a code", both);
  await sheet("r-railway-token", RAILWAY, "api_token", "Acts as your Railway account", both);
  await sheet("s-sanity-token", SANITY, undefined, "choose Add API token", { never: ["Project, API, Tokens, Add API token", "Viewer for reading"] });
  const FIGMA = ["Figma", "figma"];
  const DROPBOX_SIGN = ["Dropbox Sign", "dropbox-sign"];
  const GOVINFO = ["GovInfo", "govinfo"];
  const CONTABO = ["Contabo", "contabo"];
  const HETZNER = ["Hetzner Cloud", "hetzner-cloud"];
  const PLACES = ["Google Places", "google-places"];
  const APIS_ON = ["turn on Places API (New) and Routes API.", "Open developers.google.com"];
  await sheet("aa-hetzner-token", HETZNER, undefined, "Open the project, then Security, API tokens.", { never: ["and create a token (Read", "Read for read-only use"] });
  await sheet("ab-figma-code-connect", ["Figma Code Connect", "figma-code-connect"], undefined, "Code Connect: Write", { never: ["Create a token with File content", "Under Security, generate a token", "Setup can't check it"] });
  await sheet("ac-figma-token", FIGMA, undefined, "Dev resources: Read", { never: ["Read only", "Paste a Figma personal access token", "A Figma personal access token", "Files it can open", "Scopes:"] });
  await sheet("ad-hostinger-token", ["Hostinger", "hostinger"], undefined, "The token is shown only once.", { never: ["In hPanel", "copy it once"] });
  await sheet("ae-contabo-keys", CONTABO, undefined, "set an API password (not your login password)", { never: ["Under API, copy", "Create a client ID", "Kept on this machine", "keeps the rest of your account"] });
  await sheet("af-vultr-token", ["Vultr", "vultr"], undefined, "the machine under Runs on", { never: ["enable the API and copy", "your node", "API key reaches"] });
  await sheet("ag-linode-token", ["Linode", "linode"], undefined, "set each scope", { never: ["the scopes this profile needs"] });
  await sheet("ah-circleci-token", ["CircleCI", "circleci"], undefined, "It acts with your own CircleCI access", { never: ["in CircleCI's User Settings", "which can do what your account can", "Read-only is held by"] });
  await sheet("ai-dropbox-sign-key", DROPBOX_SIGN, undefined, "generate a key and copy it", { never: ["and create an API key", "Pill keeps it encrypted"] });
  await sheet("aj-google-places-key", PLACES, undefined, "Under API restrictions, pick the two below.", { never: ["then create an API key restricted"], guide: APIS_ON });
  await sheet("ak-govinfo-key", GOVINFO, undefined, "shown on the page and emailed", { never: ["it arrives by email", "One key works across", "Pill sends it only to"] });
  const ZOTERO = ["Zotero", "zotero"];
  const DIGITALOCEAN = ["DigitalOcean", "digitalocean"];
  await sheet("al-zotero-key", ZOTERO, undefined, "Give it only the permissions in step 2.", { never: ["leave notes and write access off", "Create an User ID", "fails on first use", "Create a read-only Zotero key"] });
  await sheet("am-digitalocean-token", DIGITALOCEAN, undefined, "Create a personal access token", { never: ["the scopes this profile needs"] });
  for (const [name, at, guide] of [["ba-page-hetzner", HETZNER], ["bb-page-figma", FIGMA], ["bc-page-google-places", PLACES, APIS_ON], ["bd-page-contabo", CONTABO], ["be-page-zotero", ZOTERO], ["bf-page-digitalocean", DIGITALOCEAN]]) {
    if (!wanted(name)) continue;
    await page(...at);
    await shot(app, name, tag, { sheet: false, guide, ready: `${on(at[0])} && !!document.getElementById("int-runs")` });
  }
  for (const [name, [title, id]] of [["k-page-aws", AWS], ["l-page-m365", M365], ["t-page-heroku", HEROKU], ["u-page-netlify", NETLIFY], ["v-page-railway", RAILWAY], ["w-page-sanity", SANITY]]) {
    if (!wanted(name)) continue;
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

if (!taken.length) missed.push(`no picture taken: SHOTS_NAMES=${process.env.SHOTS_NAMES ?? ""} SHOTS_VIEWS=${process.env.SHOTS_VIEWS ?? ""} SHOTS_MODES=${process.env.SHOTS_MODES ?? ""}`);
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}\n` : "\nevery picture as asked\n"}`);
console.log(notes.join("\n"));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
process.exitCode = missed.length ? 1 : 0;
