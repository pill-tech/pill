// Pictures of #45188 for the UI quality gate's Layer 2 (engineering/ui-quality-gate): GitHub's "Sign in again", its
// device code approved on a real `pill-node` (integrations-live-node.mjs), then its check answered 401 with GitHub's
// JSON (the stand-in's `api-401`). The sheet says the sign-in finished and the check did not pass, never "GitHub
// turned the request down.". Desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger),
// in Dark (Ink) and Light (Paper). Not a test: it says what it could not reach and goes on; each sheet's words are
// kept in the manifest. Then (itm_01MAD0VGE81JJTW3RSH5FKSFTF) the failed sheet with its spent code taken off and Try
// again, and the profile's and the integration's Last error rows with GitHub's JSON taken off.
//
//   CHROME=… node test/setup-test-fail-copy-shots.mjs <folder>      (SHOTS_MODES=ink|paper, SHOTS_VIEWS=desktop,…)

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { liveNode, seedSignedOut, sleep } from "./integrations-live-node.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "setup-test-fail-shots");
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
const WANT = "Signed in, but GitHub's check did not pass. Try again.";
const REFUSED = "The sign-in was not approved.";

const until = async (ok, ms = 20_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};
const click = (app, scope, re) =>
  app.run(`(() => { const re = new RegExp(${J(re.source)}, ${J(re.flags)}); const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && re.test((b.textContent || '').trim())).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
const sheetText = (app) => app.run(`document.querySelector('.u-sheet')?.innerText ?? ''`);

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

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true });
  let node;
  try {
    node = await liveNode(app);
    seedSignedOut(app.hub, node.id);
    // Every check from here on is GitHub's 401, the sign-in finished or not.
    node.approve("api-401");
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      try {
        await fresh(app, mode);
        await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["github", "work"] })} }), true)`);
        await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
        if (!(await until(() => click(app, ".us-page", /^Sign in again$/)))) throw new Error("no Sign in again");
        await app.until(`!!document.querySelector('.u-sheet')`, 10_000);
        await sleep(300);
        if (!(await click(app, ".u-sheet", /^Get a code$/))) throw new Error("no Get a code");
        if (!(await until(async () => (await sheetText(app)).includes("E2E7-C0DE")))) throw new Error(`no code: ${await sheetText(app)}`);
        node.approve();
        const text = await until(async () => {
          const t = await sheetText(app);
          return t.includes(WANT) || t.includes(REFUSED) ? t : "";
        }, 40_000);
        said[tag] = text;
        if (!text.includes(WANT)) throw new Error(`sheet says: ${text}`);
        // The spent code is off the sheet (itm_01MAD0VGE81JJTW3RSH5FKSFTF): no code, Copy or clock, and a retry, never
        // "Open GitHub" over a code that no longer works.
        await sleep(300);
        const failed = await sheetText(app);
        said[`${tag}-failed`] = failed;
        for (const gone of ["E2E7-C0DE", "Copy code", "Expires in", "Open GitHub"]) if (failed.includes(gone)) throw new Error(`failed sheet still says ${J(gone)}: ${failed}`);
        if (!/\bTry again\b/.test(await app.run(`[...document.querySelectorAll('.u-sheet button')].map((b) => b.textContent).join('|')`))) throw new Error(`no Try again: ${failed}`);
        await shot(app, `setup-test-fail-github-${tag}`);
        // Its Last error, on the profile's page and the integration's: the tool's sentence, never GitHub's JSON.
        if (!(await click(app, ".u-sheet", /^Cancel$/))) throw new Error("no Cancel");
        await app.until(`!document.querySelector('.u-sheet')`, 10_000);
        for (const [page, path] of [
          ["profile", ["github", "work"]],
          ["detail", ["github"]],
        ]) {
          await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
          const row = await until(() => app.run(`[...document.querySelectorAll('.us-page .um-int-err')].map((r) => r.innerText).join('\\n')`));
          said[`${tag}-${page}-last-error`] = row;
          if (!row) throw new Error(`${page}: no Last error row`);
          if (/[{}]|documentation_url|docs\.github\.com/.test(row)) throw new Error(`${page}: Last error raw: ${row}`);
          // The tool's sentence alone, as gh wrote it: never the node's "its test failed:" lead-in (#48816 M2).
          if (/\bits test\b/i.test(row)) throw new Error(`${page}: Last error keeps the node's lead-in: ${row}`);
          if (!row.includes("gh: Bad credentials (HTTP 401)")) throw new Error(`${page}: Last error is not gh's sentence: ${row}`);
          await app.run(`(document.querySelector('.us-page .um-int-err')?.scrollIntoView({ block: 'center' }), true)`);
          await shot(app, `last-error-github-${page}-${tag}`);
        }
      } catch (e) {
        missed.push(`${tag}: ${String(e.message ?? e).slice(0, 400)}`);
      }
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}${node ? `\n${node.log().slice(-800)}` : ""}`);
  } finally {
    await node?.stop();
    await app.close();
  }
}

writeFileSync(join(out, "manifest.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, said }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
process.exitCode = missed.length ? 1 : 0;
