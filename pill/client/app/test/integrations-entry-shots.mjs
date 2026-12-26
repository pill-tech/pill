// Pictures of one built-in integration before it is connected, for its visual sign-off (the UI quality gate's Layer 3):
// at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), dark and light, in the
// app itself against the branch's own hub and stand-in node:
//
//   a-shelf    its row on its category's page
//   b-search   the search for its name
//   c-page     its own page, from the top
//   d-page-end the rest of that page
//   e-connect  its sign-in sheet
//
// Not a test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-entry-shots.mjs <folder> [out]     (<folder> under plugins/integrations)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const id = process.argv[2];
if (!/^[a-z0-9-]+$/.test(id ?? "")) throw new Error("name an integration's folder: node test/integrations-entry-shots.mjs <folder> [out]");
const manifest = JSON.parse(readFileSync(join(here, "../../../plugins/integrations", id, "pill-plugin.json"), "utf8"));
const name = manifest.display_name ?? manifest.name;
const out = resolve(process.argv[3] ?? `/tmp/integrations-entry-shots/${id}`);
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const said = (scope) => `(document.querySelector(${J(scope)})?.innerText ?? '')`;
const taken = [];
const missed = [];

async function shot(app, what, tag, ready) {
  const file = `${what}-${tag}.png`;
  try {
    await app.until(ready, 15_000);
    await app.until(`!/Update ready/.test(document.body.innerText)`, 15_000).catch(() => {});
    await wait(500);
    const sideways = await app.run(`document.documentElement.scrollWidth - innerWidth`);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    if (sideways > 0) missed.push(`${file}: sideways ${sideways}px`);
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

const go = (app, ...path) => app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) })} }), true)`);
/** The last thing in the page that says `text`, brought to its middle. */
const toWords = (app, scope, text) =>
  app.run(`(() => { const e = [...document.querySelectorAll(${J(scope)})].filter((e) => e.getClientRects().length && (e.innerText || '').includes(${J(text)})).at(-1); e?.scrollIntoView({ block: 'center' }); return !!e; })()`);

async function walk(app, tag, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);

  await go(app, "all", manifest.category);
  await app.until(`${said(".um-int-root")}.includes(${J(name)})`, 15_000).catch(() => {});
  await toWords(app, ".um-int-root button, .um-int-root a", name);
  await shot(app, "a-shelf", tag, `${said(".um-int-root")}.includes(${J(name)})`);

  await go(app);
  await app.until(`!!document.querySelector('.um-int-top input')`, 15_000).catch(() => {});
  await app.run(`(() => { const i = document.querySelector('.um-int-top input'); i?.focus(); return !!i; })()`);
  await app.send("Input.insertText", { text: name });
  await shot(app, "b-search", tag, `${said("#um-int-found")}.includes(${J(name)})`);

  await go(app, id);
  const page = `document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(name)} && !!document.querySelector('.us-page .um-int-intro')`;
  await shot(app, "c-page", tag, page);
  await app.run(`(() => { const s = document.querySelector('.us-page .us-sec:last-of-type') ?? document.querySelector('.us-page .us-col')?.lastElementChild; s?.scrollIntoView({ block: 'end' }); return !!s; })()`);
  await shot(app, "d-page-end", tag, page);

  await app.run(`__pill.integrations.openSetup(${J({ integration: id })})`);
  await shot(app, "e-connect", tag, `!!document.querySelector('.u-sheet .um-secret-in, .u-sheet input') && ${said(".u-sheet")}.includes(${J(name)})`);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, plugins: true });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
