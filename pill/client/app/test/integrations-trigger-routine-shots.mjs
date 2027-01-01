// Pictures for the UI quality gate (engineering/ui-quality-gate, Layer 3) of Create routine beside an integration's
// triggers, its sheet (as it opens, and with a check; for Linear too, whose manifest does not say whether its triggers
// take one), and what an Unlisted integration's toast says where its machine would not forget the sign-in. A check is
// pictured where the sheet itself brings it. On the real app and a real hub (demo/run.mjs, target/release/pill-hub),
// Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), Dark and Light. Not a test: what it could not
// reach, or what does not measure as it should, is among the missed (notes.json), and it goes on.
//
//   CHROME=… node test/integrations-trigger-routine-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { HUB, cmd, offerQuickBooks, seedLinear, seedUnlisted } from "./integrations-unlisted-seed.mjs";

const out = resolve(process.argv[2] ?? "integrations-trigger-routine-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
const SHEET = `document.querySelector('.um-int-sheet')`;
const DIALOG = `document.querySelector('[role="alertdialog"]')`;
const TRIGGERS = `document.querySelector('section[aria-labelledby="int-triggers"]')`;
const CREATE = `${TRIGGERS}?.querySelector('button[aria-label="Create routine: Pull request opened"]')`;
const LINEAR = `${TRIGGERS}?.querySelector('button[aria-label="Create routine: New issue"]')`;
const LEAVE = `document.querySelector('button[aria-label="Disconnect QuickBooks"]')`;
// What is still fading or sliding in has landed (a slow machine takes longer than the wait), for 4 s at most.
const LANDED = `Promise.race([Promise.allSettled(document.getAnimations().filter((a) => a.effect?.getComputedTiming().iterations !== Infinity).map((a) => a.finished)), new Promise((r) => setTimeout(r, 4000))]).then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`;
const goTo = (path) => `(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", ...(path ? { path } : {}) })} }), true)`;

for (const [view, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]])
  for (const mode of ["ink", "paper"]) {
    const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
    offerQuickBooks({ PILL_HUB_FEATURES: "integration_trigger_routines" });
    // A hub for each: the last picture disconnects QuickBooks.
    const app = await openApp({ width, height, plugins: true, hover: !finger });
    const check = (what, is, should) => is === should || missed.push(`${tag}: ${what} is ${J(is)}, not ${J(should)}`);
    const shot = async (name) => {
      await wait(700);
      await app.run(LANDED);
      check(`${name}: a sideways scroll`, await app.run(`document.scrollingElement.scrollWidth > innerWidth`), false);
      await app.shot(join(out, `${name}-${tag}.png`));
      taken.push(`${name}-${tag}.png`);
    };
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      seedLinear(app.hub, seedUnlisted(app.hub).project);
      cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Personal", slug: "personal", capability_tier: "read_only" });
      signInSeeded(HUB, app.hub);
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);

      await app.run(goTo(["github"]));
      await app.until(`!!${CREATE}`, 15_000);
      await app.run(`(${TRIGGERS}.scrollIntoView({ block: "center" }), true)`);
      if (finger) check("the button's height", await app.run(`Math.round(${CREATE}.getBoundingClientRect().height)`), 44);
      await shot("triggers");
      await app.run(`(${CREATE}.click(), true)`);
      await app.until(`!!${SHEET}?.querySelector('.um-int-says textarea')`, 10_000);
      await shot("sheet");
      await app.run(`(${SHEET}.querySelector('[role="switch"]').click(), true)`);
      await app.until(`${SHEET}.innerText.includes("Goes ahead when")`, 5_000);
      await shot("sheet-check");
      await app.run(`([...${SHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === "Cancel").click(), true)`);

      await app.run(goTo(["linear"]));
      await app.until(`!!${LINEAR}`, 15_000);
      await app.run(`(${LINEAR}.click(), true)`);
      await app.until(`${SHEET}?.innerText.includes("New issue on Linear")`, 10_000);
      check("Linear's check", await app.run(`!!${SHEET}.querySelector('[role="switch"]')`), true);
      await shot("sheet-linear");
      await app.run(`(${SHEET}.querySelector('[role="switch"]')?.click(), true)`);
      await app.until(`${SHEET}.innerText.includes("Goes ahead when")`, 5_000);
      await shot("sheet-linear-check");
      await app.run(`([...${SHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === "Cancel").click(), true)`);

      await app.run(goTo());
      await app.until(`!!${LEAVE}`, 15_000);
      await app.run(`(${LEAVE}.click(), true)`);
      await app.until(`${DIALOG}?.innerText.includes("Won't run")`, 10_000);
      await shot("confirm-unlisted");
      await app.run(`([...${DIALOG}.querySelectorAll('button')].find((b) => b.textContent.trim() === "Disconnect").click(), true)`);
      await app.until(`document.body.innerText.includes("Pill could not confirm")`, 15_000);
      await shot("toast-unlisted");
    } catch (e) {
      missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
    } finally {
      await app.close();
    }
  }

writeFileSync(join(out, "notes.json"), J({ taken, missed }, null, 1));
console.log(`shots: ${taken.length} taken, ${missed.length} missed`);
if (missed.length) console.log(missed.join("\n"));
