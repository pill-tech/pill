// Pictures of the setup guide in Windows' High Contrast (`forced-colors: active`), in the running app, for the UI quality
// gate's look by eye (engineering/ui-quality-gate): the welcome, the tour's choices, chips and draft, Harnesses with a
// way in open (its account, pill-router's form, a provider's, the provider picked, Sign out's confirmation), Devices with a
// pairing link and with a device waiting on Approve, the Agent step, the miniature's @ menu, a message sent and its asks,
// and a phone's Menu and its phone being paired. Desktop 1440x900 with a mouse, tablet 834x1194 and phone 390x844 with a
// finger, Dark and Light; each also as it was (`-before`: onboarding.css's own forced-colors rules taken out of the page)
// and with no forced colors, the control; and some with the app in one mode on the system's other palette (`-on-light-hc`,
// `-on-dark-hc`), as a first run has it: Pill starts Dark whatever the system's.
// The scenes are shared with onboarding-forced-colors.test.mjs. Not a test of the suite.
//
//   CHROME=… node test/onboarding-forced-colors-shots.mjs <folder>

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { MODES, VIEWS, at, wait } from "./high-contrast-forced-colors-shots.mjs";

// The setup guide as it was is drawn only on a hub that does not offer the rebuilt one (`onboarding/flow/on.ts`): the
// demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-onboarding_flow" });

const J = JSON.stringify;
const on = (step, h = "") => `document.querySelector('.onb .onb-stage')?.dataset.step === ${J(step)} && ${h ? `document.querySelector('.onb #onb-h')?.textContent.trim() === ${J(h)}` : `!!document.querySelector('.onb #onb-h')`}`;
const CODEX = `document.querySelector('.onb .onb-hr[data-harness=codex]')`;
/** The button, choice or row in `within` that says `words`. */
const named = (within, words) => `[...(${within})?.querySelectorAll('button, a, summary, .u-row') ?? []].find((b) => b.textContent.trim() === ${J(words)} || (b.matches('.u-row') && b.querySelector('.u-row-n')?.textContent.trim() === ${J(words)}))`;
const press = async (app, within, words, ready) => {
  await app.until(`!!${named(within, words)}`, 15_000);
  await app.run(`(${named(within, words)}.click(), true)`);
  await app.until(ready, 20_000);
};
const ANTIGRAVITY = `document.querySelector('.onb .onb-hr[data-harness=antigravity]')`;
const openHarness = async (app, harness, ready) => {
  await app.run(`(${harness}.classList.contains('open') || ${harness}.querySelector('.onb-hb').click(), true)`);
  await app.until(`!!${harness}.querySelector('${ready}')`, 15_000);
};
const openCodex = (app) => openHarness(app, CODEX, ".onb-seg");
const MINI = `document.querySelector('.onb .onb-side')`;

/** Codex on an API provider the hub keeps, as a member who added one has it; taken away again after. */
const PROVIDER = "OpenRouter";
function pickProvider(app) {
  cmd(app.hub, "api_provider.add", { name: PROVIDER, preset: "openrouter", wire: "openai_compatible", models: { "GPT-6 Sol": "openai/gpt-6-sol" }, harnesses: ["codex"], verify: false, key: "demo-openrouter" });
  cmd(app.hub, "harness.set_auth", { harness: "codex", mode: "api", provider: PROVIDER });
  return () => {
    cmd(app.hub, "harness.set_auth", { harness: "codex", mode: "account" });
    cmd(app.hub, "api_provider.remove", { name: PROVIDER });
  };
}
/** A second screen that opened a pairing link of the hub's, so it waits on Approve or Deny; turned away after. */
async function askToPair(app) {
  const url = (J(cmd(app.hub, "device.pair_link", { via: "local" })).match(/https?:[^"\\]*#k=[^"\\]+/) ?? [""])[0];
  if (!url) throw new Error("the hub made no pairing link");
  const second = await app.page(`http://127.0.0.1:${app.port}/${url.slice(url.indexOf("#"))}`);
  const waiting = () => (rows(app.hub, "workspace")[0]?.pairing_requests ?? []).filter((r) => r.state === "waiting");
  for (let tries = 0; !waiting().length; tries++) {
    if (tries > 100) throw new Error("the second screen never asked to be let in");
    await wait(200);
  }
  return async () => {
    for (const r of waiting()) cmd(app.hub, "device.deny_pairing", { request: r.id });
    await second.close();
  };
}
/** Pairing over the local network, its link drawn. */
const pairLocal = async (app) => {
  if (!(await app.run(`!!document.querySelector('.onb .onb-opts.two')?.checkVisibility()`))) await press(app, `document.querySelector('.onb .onb-body')`, "Other ways to connect", `!!document.querySelector('.onb .onb-opts.two')?.checkVisibility()`);
  await app.run(`([...document.querySelectorAll('.onb .onb-opts.two > button')].find((b) => b.textContent.includes('Local')).click(), true)`);
  await app.until(`!!document.querySelector('.onb .onb-pairw .pqr svg')`, 20_000);
};
const showAsks = async (app) => {
  if (!(await app.run(`!!document.querySelector('.onb .onb-opts')`))) await press(app, `document.querySelector('.onb .onb-body')`, "Inbox", `!!document.querySelector('.onb .onb-opts')`);
};

/**
 * Each: the guide's step (and idea) it opens, what says it is drawn, what opens the rest of it (`act`), and the part the picture is centred on
 * (`look`, else the page's top). `seed`: what it needs in the hub before the page opens, answering how to take it away.
 * `phone`: on a phone alone. `clash`: also pictured with the app's mode against the system's palette.
 */
export const SCENES = [
  { name: "welcome", open: ["welcome"], ready: on("welcome"), clash: true },
  {
    name: "tour-facts", open: ["how", 1], ready: on("how", "One hive mind"),
    act: async (app) => {
      await app.run(`(document.querySelector('.onb .onb-body .onb-chip:not([aria-disabled=true])')?.click(), true)`);
      await app.until(`!!document.querySelector('.onb .onb-who .trk i.k')`, 10_000);
    },
  },
  {
    name: "tour-inbox", open: ["how", 2], ready: on("how", "Two calm places"),
    act: showAsks,
  },
  { name: "tour-asks", open: ["how", 2], ready: on("how", "Two calm places"), act: showAsks, look: MINI, phone: true },
  {
    name: "tour-at", open: ["how", 3], ready: `${on("how", "Home and projects")} && !!document.querySelector('.onb [aria-label="Pick who answers"]')`, look: MINI,
    act: async (app) => {
      await app.run(`(document.querySelector('.onb [aria-label="Pick who answers"]').click(), true)`);
      await app.until(`!!document.querySelector('.onb .onb-menu button')`, 10_000);
    },
  },
  {
    name: "tour-draft", open: ["how", 5], ready: on("how", "Plug in anything"),
    act: async (app) => {
      await app.run(`(document.querySelector('.onb .onb-body .onb-chip[aria-pressed=false]')?.click(), true)`);
      await app.until(`!!document.querySelector('.onb .onb-body .onb-chip[aria-pressed=true]') && !!document.querySelector('.onb button.onb-snd:not([aria-disabled=true])')`, 10_000);
    },
  },
  {
    name: "tour-sent", open: ["how", 5], ready: on("how", "Plug in anything"), look: MINI,
    act: async (app) => {
      await app.run(`(document.querySelector('.onb .onb-body .onb-chip[aria-pressed=false]')?.click(), true)`);
      await app.until(`!!document.querySelector('.onb button.onb-snd:not([aria-disabled=true])')`, 10_000);
      await app.run(`(document.querySelector('.onb button.onb-snd').click(), true)`);
      await app.until(`!!document.querySelector('.onb .onb-msg.me') && !!document.querySelector('.onb .onb-mb .onb-li') && !document.querySelector('.onb .onb-mini .onb-wait')`, 10_000);
    },
  },
  { name: "harness-account", open: ["harnesses"], ready: `${on("harnesses")} && !!${CODEX}`, look: CODEX, act: openCodex, clash: true },
  {
    name: "harness-picked", open: ["harnesses"], ready: `${on("harnesses")} && !!${CODEX}`, look: CODEX, seed: pickProvider, clash: true,
    act: async (app) => {
      await openCodex(app);
      await app.until(`${CODEX}.querySelector('.hx-sel > select')?.value === ${J(PROVIDER)}`, 15_000);
    },
  },
  {
    name: "harness-sign-out", open: ["harnesses"], ready: `${on("harnesses")} && !!${ANTIGRAVITY}`, look: ANTIGRAVITY,
    act: async (app) => {
      await openHarness(app, ANTIGRAVITY, ".acx-acct");
      await press(app, ANTIGRAVITY, "Sign out", `!!document.querySelector('.onb .pcf .btn.pri.dng')`);
    },
  },
  {
    name: "harness-router", open: ["harnesses"], ready: `${on("harnesses")} && !!document.querySelector('.onb .onb-adv button')`, look: `document.querySelector('.onb .onb-pr')`,
    act: async (app) => {
      await app.run(`(document.querySelector('.onb .onb-pr')?.checkVisibility() || document.querySelector('.onb .onb-adv button').click(), true)`);
      await app.until(`document.querySelector('.onb .onb-pr')?.checkVisibility()`, 10_000);
      await app.run(`(document.querySelector('.onb .onb-pr [aria-label="Connect pill-router"]').click(), true)`);
      await app.until(`document.querySelectorAll('.onb .onb-pr .onb-in').length === 2`, 10_000);
    },
  },
  {
    name: "harness-provider", open: ["harnesses"], ready: `${on("harnesses")} && !!${CODEX}`, look: `${CODEX}.querySelector('.acx-capsx')`,
    act: async (app) => {
      await openCodex(app);
      await press(app, CODEX, "API provider", `!!${CODEX}.querySelector('.hx-api')`);
      await press(app, CODEX, "Add a provider", `!!${CODEX}.querySelector('.acx-add .acx-preset')`);
      await press(app, CODEX, "Custom", `!!${CODEX}.querySelector('.acx-add form.stf select') && !!${CODEX}.querySelector('.pks .chip')`);
      await app.run(`(${CODEX}.querySelector('.pks .chip[aria-pressed=false]')?.click(), true)`);
      await app.until(`!!${CODEX}.querySelector('.pks .chip[aria-pressed=true]')`, 5_000);
    },
  },
  {
    name: "devices", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-relay [role=switch]')`,
    act: pairLocal,
  },
  { name: "devices-asking", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-relay [role=switch]')`, seed: askToPair, look: `document.querySelector('.onb .ppa')`, clash: true, act: async (app) => (await pairLocal(app), await app.until(`!!document.querySelector('.onb .onb-pairw .ppa .btn.ton')`, 20_000)) },
  { name: "devices-phone", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-solo .onb-phone')`, look: `document.querySelector('.onb .onb-solo .onb-phone')`, act: pairLocal, phone: true },
  { name: "agent", open: ["agent"], ready: `${on("agent")} && !!document.querySelector('.onb .onb-prompt pre')?.textContent` },
  {
    name: "menu", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-menu-b')`, phone: true,
    act: async (app) => {
      await app.run(`(document.querySelector('.onb .onb-menu-b').click(), true)`);
      await app.until(`!!document.querySelector('.onb .onb-sheet-in .onb-st')`, 10_000);
    },
  },
];

/** A fresh workspace with Codex and Claude Code added and none signed in. `signal`: a test's own, which stops it all. */
export async function openGuide(v, { signal = null } = {}) {
  const app = await openApp({ bare: true, width: v.width, height: v.height, hover: !v.finger, signal });
  try {
    for (const name of ["codex", "claude-code"]) if (!rows(app.hub, "harness").some((h) => h.name === name && h.state !== "available")) cmd(app.hub, "harness.add", { name, version: "1" });
    // The demo adds Antigravity and its account itself, once it is up: waited for, so no scene gains a row.
    for (let tries = 0; !(rows(app.hub, "harness").some((h) => h.name === "antigravity") && rows(app.hub, "account").some((a) => a.provider === "google-antigravity")); tries++) {
      if (tries > 150) throw new Error("the demo never added Antigravity");
      await wait(200);
    }
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

/** The look for harnesses on each machine, answered on the page: late, it would draw the harnesses' rows anew mid-scene. */
const LOOKED = `(() => { __pill.onboarding.close(); const p = __pill.the(), read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [] }] }) : read(name, args)); return true; })()`;

/** What the scene before left in the hub, taken away. */
export async function clear(app) {
  const undo = app.undo;
  app.undo = null;
  await undo?.();
}

/** One scene from the guide's start (its tour and progress are kept on the device), opened and still, its part in view. */
export async function openScene(app, scene, o) {
  await clear(app);
  app.undo = await scene.seed?.(app);
  await at(app, { ...o, hash: "#/", ready: `!!__pill.the()` });
  await app.run(LOOKED);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  await app.run(`(__pill.onboarding.reset(), __pill.onboarding.open(...${J(scene.open)}), true)`);
  await app.until(scene.ready, 20_000);
  await wait(900);
  await scene.act?.(app);
  await app.run(`(document.activeElement?.blur?.(), ${scene.look ? `(${scene.look}).scrollIntoView({ block: 'center' })` : `(document.querySelector('.onbw').scrollTop = 0)`}, true)`);
  await wait(900);
}

/** The page as it was: onboarding.css's forced-colors rules taken out of its stylesheets; how many went. */
export const BEFORE = `(() => {
  let gone = 0;
  for (const sheet of document.styleSheets) for (let i = sheet.cssRules.length - 1; i >= 0; i--) {
    const r = sheet.cssRules[i];
    if (r instanceof CSSMediaRule && /forced-colors/.test(r.conditionText) && /\\.onb\\b/.test(r.cssText)) { sheet.deleteRule(i); gone++; }
  }
  return gone;
})()`;

async function main() {
  const out = resolve(process.argv[2] ?? "onboarding-forced-colors-shots");
  mkdirSync(out, { recursive: true });
  const missed = [];
  let taken = 0;
  for (const v of VIEWS) {
    const app = await openGuide(v);
    try {
      for (const mode of MODES)
        for (const forced of [true, false])
          for (const scene of SCENES.filter((s) => !s.phone || v.view === "phone")) {
            const name = `${scene.name}-${v.view}-${mode === "ink" ? "dark" : "light"}`;
            const shoot = async (kind) => (await app.shot(join(out, `${name}-${kind}.png`)), taken++, console.log(`shot ${name}-${kind}.png`));
            try {
              await openScene(app, scene, { ...v, mode, forced });
              await shoot(forced ? "hc" : "normal");
              if (!forced) continue;
              if (!(await app.run(BEFORE))) throw new Error("no rule of this change in the page");
              await wait(450);
              await shoot("hc-before");
            } catch (e) {
              missed.push(`${name} ${forced ? "hc" : "normal"}: ${String(e.message).slice(0, 300)}`);
            }
          }
      // The app in one mode, the system's palette the other.
      for (const mode of MODES)
        for (const scene of SCENES.filter((s) => s.clash)) {
          const name = `${scene.name}-${v.view}-${mode === "ink" ? "dark-on-light" : "light-on-dark"}-hc`;
          try {
            await openScene(app, scene, { ...v, mode, scheme: mode === "ink" ? "paper" : "ink", forced: true });
            await app.shot(join(out, `${name}.png`));
            taken++;
            console.log(`shot ${name}.png`);
          } catch (e) {
            missed.push(`${name}: ${String(e.message).slice(0, 300)}`);
          }
        }
    } finally {
      await app.close();
    }
  }
  console.log(`onboarding high contrast shots: ${taken} in ${out}, ${missed.length} missed`);
  for (const m of missed) console.log(`MISS ${m}`);
  process.exit(missed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
