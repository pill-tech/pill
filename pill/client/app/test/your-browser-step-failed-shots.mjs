// Pictures of a pairing step that failed in Your Browser's sheet (itm_01MAYAAN2B8GNA6RKGKYB3EQM7), in the real app
// against its own hub, for the UI quality gate (engineering/ui-quality-gate): desktop 1440x900 (a mouse), tablet
// 834x1194 and phone 390x844 (a finger), each in Ink (dark) and Paper (light). Not a test: it says what it could not
// reach, and exits 1 for it.
//
//   store-failed   at the machine, Open Chrome Web Store refused as the hub sends it: what failed, and to try again
//   link-failed    the same for Copy link
//   elsewhere      not at the machine (Ruling 44), as it was: where to open Pill, and no Continue
//
// A phone is never at the machine (`isHere` in SetupSheet.tsx), so the first two are not a phone's to see: it has
// `elsewhere` alone, and the set is 14 pictures.
//
//   CHROME=… node test/your-browser-step-failed-shots.mjs [out]    (needs pill/target/release/pill-hub and the stand-ins)

import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "your-browser-step-failed-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]];
const MODES = [["ink", "dark"], ["paper", "light"]];
const SHEET = `document.querySelector('.um-int-sheet')`;
const SAYS = `(${SHEET}?.innerText ?? '')`;
const FAULT = `[...document.querySelectorAll('.um-int-sheet .u-note.fault')].map((n) => n.innerText.trim()).join(' | ')`;
const button = (words) => `[...document.querySelectorAll('.um-int-sheet button')].find((b) => b.getClientRects().length && !b.disabled && ${words}.test(b.textContent.trim()))`;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

async function press(app, words) {
  await app.until(`!!${button(words)}`, 20_000);
  await wait(300);
  await app.run(`(${button(words)}.click(), true)`);
}
async function shot(app, name, tag, ready) {
  const file = `${name}-${tag}.png`;
  await app.until(ready, 15_000).catch(async () => missed.push(`${file}: not ready; it said ${J((await app.run(SAYS)).slice(0, 400))}`));
  await wait(700);
  if (await app.run(`document.scrollingElement.scrollWidth > innerWidth`)) missed.push(`${file}: runs sideways`);
  await app.shot(join(out, file));
  taken.push(file);
}
/** Your Browser's sheet opened on a page loaded afresh. */
async function sheet(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["your-browser"] })} }), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === 'Your Browser'`, 20_000);
  await app.run(`(__pill.integrations.openSetup({ integration: "your-browser" }), true)`);
  await app.until(`!!${SHEET}`, 10_000);
}

for (const [view, width, height, finger] of VIEWS)
  for (const at of view === "phone" ? [false] : [true, false]) {
    const app = await openApp({ width, height, hover: !finger, plugins: true, studioOs: "macOS 26.1" });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const studio = rows(app.hub, "node").find((n) => !n.revoked && !n.sandbox && /studio/i.test(String(n.name)));
      const poll = { kind: "pair_status", helper_installed: true, daemon_running: true, browsers: [], detected_browsers: ["chrome"] };
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ poll, ...(at ? { here: studio.id } : {}) }) });
      for (const [mode, word] of MODES) {
        const tag = `${view}-${word}`;
        await sheet(app, mode);
        if (!at) {
          await shot(app, "elsewhere", tag, `/(Open Pill on|Pill's desktop app on) Studio server/.test(${SAYS}) && !${button("/^Continue$/")}`);
          continue;
        }
        await press(app, "/^Continue$/");
        await app.until(`!!${button("/^Open Chrome Web Store$/")}`, 20_000);
        const fail = (why) => app.run(`(${why ? `globalThis.__wbFail["integration.extension_pair"] = ${J(`the store failed: ${why}`)}` : `delete globalThis.__wbFail["integration.extension_pair"]`}, true)`);
        await fail("chrome did not open the store page");
        await press(app, "/^Open Chrome Web Store$/");
        await shot(app, "store-failed", tag, `${FAULT} === "Chrome Web Store could not be opened. Try again."`);
        await fail("");
        await press(app, "/^Open Chrome Web Store$/");
        await app.until(`!!${button("/^Copy link$/")} && !${FAULT}`, 15_000);
        await fail("the helper could not make a pairing link");
        await press(app, "/^Copy link$/");
        await shot(app, "link-failed", tag, `${FAULT} === "The link could not be made. Try again."`);
      }
    } catch (e) {
      missed.push(`${view}${at ? "" : " elsewhere"}: ${String(e.message ?? e).slice(0, 300)}`);
    } finally {
      await app.close();
    }
  }

console.log(`${taken.length} pictures in ${out}`);
for (const m of missed) console.log(`missed: ${m}`);
process.exit(missed.length ? 1 : 0);
