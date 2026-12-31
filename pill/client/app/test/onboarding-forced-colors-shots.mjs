// Pictures of the setup guide in Windows' High Contrast (`forced-colors: active`), in the running app, for the UI quality
// gate's look by eye (engineering/ui-quality-gate): the welcome, the tour's choices, chips and draft, Harnesses with a
// way in open (its account, pill-router's form, a provider's, the provider picked, Sign out's confirmation), Devices with a
// pairing link, with a device waiting on Approve and with Tailscale's setup open (its box and command; the pill.link switch
// one that cannot be turned, off and, `-switch-on`, on), the Agent step, the miniature's @ menu, a message sent and its asks,
// and a phone's Menu and its phone being paired. Desktop 1440x900 with a mouse, tablet 834x1194 and phone 390x844 with a
// finger, Dark and Light; each also with no forced colors, the control; and some with the app in one mode on the system's
// other palette (`-on-light-hc`, `-on-dark-hc`), as a first run has it: Pill starts Dark whatever the system's.
// Where a scene has something to point at (`point`: Send), also with a real mouse on it (`-hover`), a desktop's alone. And
// Places' Connection, where Tailscale's setup lies flat in its card (`connection`), its Add machine, whose command is the
// same box (`add-machine`), and the rebuilt guide's Phone step with Tailscale's setup open (`flow-phone`).
// The scenes are shared with onboarding-forced-colors.test.mjs. Not a test of the suite.
//
//   CHROME=… [SHOTS_SCENES=menu,tour-draft] [SHOTS_DIST=dist-before SHOTS_TAG=base] node test/onboarding-forced-colors-shots.mjs <folder>
// (SHOTS_SCENES: these alone. SHOTS_DIST: another build of the app, its pictures named with SHOTS_TAG: how it was is
// main's own build, never this one with rules taken out.)

import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { MODES, VIEWS, media, wait } from "./high-contrast-forced-colors-shots.mjs";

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
const OPENCODE = `document.querySelector('.onb .onb-hr[data-harness=opencode]')`;
const ANTIGRAVITY = `document.querySelector('.onb .onb-hr[data-harness=antigravity]')`;
const openHarness = async (app, harness, ready) => {
  await app.run(`(${harness}.classList.contains('open') || ${harness}.querySelector('.onb-hb').click(), true)`);
  await app.until(`!!${harness}.querySelector('${ready}')`, 15_000);
};
const openCodex = (app) => openHarness(app, CODEX, ".onb-seg");
const MINI = `document.querySelector('.onb .onb-side')`;

/** Codex on one of two API providers the hub keeps (one alone is said, not picked), as a member who added them has it; taken away again after. */
const PROVIDER = "OpenRouter";
const OTHER = "Acme Router";
function pickProvider(app) {
  cmd(app.hub, "api_provider.add", { name: PROVIDER, preset: "openrouter", wire: "openai_compatible", models: { "GPT-6 Sol": "openai/gpt-6-sol" }, harnesses: ["codex"], verify: false, key: "demo-openrouter" });
  cmd(app.hub, "api_provider.add", { name: OTHER, preset: "custom", base_url: "https://router.example/v1", wire: "openai_compatible", models: { "gpt-6-sol": "" }, harnesses: ["codex"], verify: false, key: "demo-acme-router" });
  cmd(app.hub, "harness.set_auth", { harness: "codex", mode: "api", provider: PROVIDER });
  return () => {
    cmd(app.hub, "harness.set_auth", { harness: "codex", mode: "account" });
    for (const name of [PROVIDER, OTHER]) cmd(app.hub, "api_provider.remove", { name });
  };
}
/** OpenCode added, which speaks more than one format, so a provider's form asks which; taken away again after. */
function addOpenCode(app) {
  cmd(app.hub, "harness.add", { name: "opencode", version: "1" });
  return () => cmd(app.hub, "harness.remove", { harness: "opencode" });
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
/** Tailscale picked of the other ways, and its setup opened. */
const pickTailscale = async (app) => {
  await app.run(`([...document.querySelectorAll('.onb .onb-opts.two > button')].find((b) => b.textContent.includes('Tailscale')).click(), true)`);
  await app.until(`!!document.querySelector('.onb .onb-pairw details.ptsu')`, 20_000);
  await app.run(`(document.querySelector('.onb .onb-pairw details.ptsu').open = true, true)`);
};
/** Tailscale's way on a hub it runs beside and does not serve yet: its setup, open. */
const showTailscale = async (app) => {
  if (!(await app.run(`!!document.querySelector('.onb .onb-opts.two')?.checkVisibility()`))) await press(app, `document.querySelector('.onb .onb-body')`, "Other ways to connect", `!!document.querySelector('.onb .onb-opts.two')?.checkVisibility()`);
  await pickTailscale(app);
  // The switch as it stands while it cannot be turned.
  await app.run(`(document.querySelector('.onb .onb-relay [role=switch]').disabled = true, true)`);
};
const showAsks = async (app) => {
  if (!(await app.run(`!!document.querySelector('.onb .onb-opts')`))) await press(app, `document.querySelector('.onb .onb-body')`, "Inbox", `!!document.querySelector('.onb .onb-opts')`);
};

/**
 * Each: the guide's step (and idea) it opens, what says it is drawn, what opens the rest of it (`act`), and the part the picture is centred on
 * (`look`, else the page's top). `seed`: what it needs in the hub before the page opens, answering how to take it away.
 * `phone`: on a phone alone. `point`: what a mouse is on, in a picture more. `clash`: also pictured with the app's mode against the system's palette.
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
    name: "tour-draft", open: ["how", 5], ready: on("how", "Plug in anything"), point: `document.querySelector('.onb button.onb-snd')`,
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
    name: "harness-provider", open: ["harnesses"], ready: `${on("harnesses")} && !!${OPENCODE}`, look: `${OPENCODE}.querySelector('.acx-add form.stf')`, seed: addOpenCode,
    act: async (app) => {
      await openHarness(app, OPENCODE, ".onb-seg");
      await press(app, OPENCODE, "API provider", `!!${OPENCODE}.querySelector('.hx-api')`);
      await press(app, OPENCODE, "Add provider", `!!${OPENCODE}.querySelector('.acx-add .acx-preset')`);
      await press(app, OPENCODE, "Custom", `!!${OPENCODE}.querySelector('.acx-add form.stf select')`);
    },
  },
  {
    name: "devices", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-relay [role=switch]')`,
    act: pairLocal,
  },
  { name: "devices-asking", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-relay [role=switch]')`, seed: askToPair, look: `document.querySelector('.onb .ppa')`, clash: true, act: async (app) => (await pairLocal(app), await app.until(`!!document.querySelector('.onb .onb-pairw .ppa .btn.ton')`, 20_000)) },
  { name: "devices-tailscale", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-relay [role=switch]')`, act: showTailscale, look: `document.querySelector('.onb .onb-pairw')`, clash: true },
  { name: "devices-phone", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-solo .onb-phone')`, look: `document.querySelector('.onb .onb-solo .onb-phone')`, act: pairLocal, phone: true },
  { name: "agent", open: ["agent"], ready: `${on("agent")} && !!document.querySelector('.onb .onb-prompt pre')?.textContent` },
  {
    name: "menu", open: ["devices"], ready: `${on("devices")} && !!document.querySelector('.onb .onb-menu-b')`, phone: true, clash: true,
    act: async (app) => {
      await app.run(`(document.querySelector('.onb .onb-menu-b').click(), true)`);
      await app.until(`!!document.querySelector('.onb .onb-sheet-in .onb-st')`, 10_000);
    },
  },
];

/** The app at `hash`, from a blank page, waited on until `ready`: as high-contrast-forced-colors-shots.mjs' `at`, its pause left to `still`. */
async function load(app, { hash, ready, ...o }) {
  await app.send("Emulation.setTouchEmulationEnabled", o.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: media(o) });
  await app.send("Emulation.setDeviceMetricsOverride", { width: o.width, height: o.height, deviceScaleFactor: 0, mobile: o.width <= 600 });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${o.mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(o.mode)} && matchMedia('(forced-colors: active)').matches === ${!!o.forced}`, 30_000);
  await app.until(ready, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
}

/** Places' Connection, outside the guide: Tailscale's setup and the local network's, each in its card, open. */
export const CONNECTION = { name: "connection", hash: "#/settings/places/connection", ready: `!!document.querySelector('.us-page .pcn details.ptsu')` };
/** Places' Add machine: the command that joins one, in the setup's own command box. */
const ADD = { name: "add-machine", hash: "#/settings/places/add", ready: `!!document.querySelector('.us-page .pdb.pan .pcm')` };
export async function openPage(app, page, o) {
  await load(app, { ...o, ...page });
  await app.run(`(__pill.onboarding.close(), document.querySelectorAll('.us-page .pcn details.ptsu').forEach((d) => (d.open = true)), document.activeElement?.blur?.(), true)`);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  await still(app, ".us-page");
}

/** The rebuilt guide (a hub that offers it: `openGuide`'s `flow`) at its Phone step, Tailscale's way picked and its setup open. */
export const FLOW = { name: "flow-phone" };
export async function openFlow(app, o) {
  await load(app, { ...o, hash: "#/", ready: `!!__pill.the()` });
  await app.run(LOOKED);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  await app.run(`(__pill.onboarding.reset(), __pill.onboarding.open('devices'), true)`);
  await app.until(`document.querySelector('.ofl .ofl-main')?.dataset.step === 'devices'`, 20_000);
  await press(app, `document.querySelector('.ofl .ofl-more')`, "Other ways", `!!document.querySelector('.ofl .onb-opts.two')?.checkVisibility()`);
  await pickTailscale(app);
  await app.run(`(document.activeElement?.blur?.(), document.querySelector('.ofl .onb-pairw').scrollIntoView({ block: 'center' }), true)`);
  await still(app);
}

/** A `tailscale` that runs on the hub's machine and serves nothing to it, so the hub says the line that would. */
let tailscale;
function tailscaleHere() {
  if (tailscale) return tailscale;
  tailscale = mkdtempSync(join(tmpdir(), "pill-ts-"));
  process.once("exit", () => rmSync(tailscale, { recursive: true, force: true }));
  writeFileSync(join(tailscale, "tailscale"), `#!/bin/sh\ncase "$1" in\n  status) echo '{"BackendState":"Running","Self":{"DNSName":"studio.tail1234.ts.net."}}' ;;\n  serve) echo '{}' ;;\n  *) exit 1 ;;\nesac\n`);
  chmodSync(join(tailscale, "tailscale"), 0o755);
  return tailscale;
}

/** A fresh workspace with Codex and Claude Code added and none signed in. `signal`: a test's own, which stops it all. `dist`: another build. `flow`: its hub offers the rebuilt guide. */
export async function openGuide(v, { signal = null, dist = "", flow = false } = {}) {
  const { PATH: path, PILL_DEMO_HUB_ENV: env } = process.env;
  process.env.PATH = `${tailscaleHere()}${delimiter}${path}`;
  if (flow) process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "none,capsules,onboarding_flow" });
  let app;
  try {
    app = await openApp({ bare: true, width: v.width, height: v.height, hover: !v.finger, signal, dist });
  } finally {
    process.env.PATH = path;
    if (flow && env === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else if (flow) process.env.PILL_DEMO_HUB_ENV = env;
  }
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
export const LOOKED = `(() => { __pill.onboarding.close(); const p = __pill.the(), read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [] }] }) : read(name, args)); return true; })()`;

/** What the scene before left in the hub, taken away. */
export async function clear(app) {
  const undo = app.undo;
  app.undo = null;
  await undo?.();
}

/** In the page: every fade and move in the guide (never the pals', nor one that runs for ever) at its end, whatever that starts too. */
export const SETTLE = `(() => {
  for (let tries = 0; tries < 20; tries++) {
    const on = document.getAnimations().filter((a) => a.playState !== 'finished' && !a.effect?.target?.closest?.('.onb-desk') && Number.isFinite(a.effect?.getComputedTiming().endTime));
    if (!on.length) return true;
    for (const a of on) a.finish();
  }
  return false;
})()`;
export async function settled(app) {
  if (!(await app.run(SETTLE))) throw new Error("the page never settled");
}

/** Nothing on its way: what `within` holds, and how tall it stands, the same for a third of a second, every fade over. */
export async function still(app, within = ".onb") {
  let was = null;
  for (let same = 0, tries = 0; same < 4; tries++) {
    if (tries > 150) throw new Error(`${within} never came to rest`);
    await settled(app);
    const now = await app.run(`(() => { const all = [...document.querySelectorAll('${within} *')].filter((e) => !e.closest('.onb-desk')); return [all.length, Math.round(all.reduce((h, e) => h + e.getBoundingClientRect().height, 0))].join(); })()`);
    same = now === was ? same + 1 : 0;
    was = now;
    await wait(80);
  }
}

/** The media changed in the page as it is, nothing opened again: the forced colors and the system's palette. */
export async function repaint(app, o) {
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await app.send("Emulation.setEmulatedMedia", { features: media(o) });
  await app.until(`matchMedia('(forced-colors: active)').matches === ${!!o.forced} && matchMedia('(prefers-color-scheme: dark)').matches === ${(o.scheme ?? o.mode) === "ink"}`, 5_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  await settled(app);
}

/** One scene from the guide's start (its tour and progress are kept on the device), opened and still, its part in view. */
export async function openScene(app, scene, o) {
  await clear(app);
  app.undo = await scene.seed?.(app);
  await load(app, { ...o, hash: "#/", ready: `!!__pill.the()` });
  await app.run(LOOKED);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  await app.run(`(__pill.onboarding.reset(), __pill.onboarding.open(...${J(scene.open)}), true)`);
  await app.until(scene.ready, 20_000);
  await still(app);
  await scene.act?.(app);
  await app.run(`(document.activeElement?.blur?.(), ${scene.look ? `(${scene.look}).scrollIntoView({ block: 'center' })` : `(document.querySelector('.onbw').scrollTop = 0)`}, true)`);
  await still(app);
}

async function main() {
  const out = resolve(process.argv[2] ?? "onboarding-forced-colors-shots");
  mkdirSync(out, { recursive: true });
  const only = (process.env.SHOTS_SCENES ?? "").split(",").filter(Boolean);
  const dist = process.env.SHOTS_DIST ? resolve(process.env.SHOTS_DIST) : "";
  const tag = process.env.SHOTS_TAG ? `-${process.env.SHOTS_TAG}` : "";
  const missed = [];
  let taken = 0;
  for (const v of VIEWS) {
    const app = await openGuide(v, { dist });
    const shoot = async (name, of = app) => (await of.shot(join(out, `${name}${tag}.png`)), taken++, console.log(`shot ${name}${tag}.png`));
    const attempt = async (name, fn) => {
      try {
        await fn();
      } catch (e) {
        missed.push(`${name}: ${String(e.message).slice(0, 300)}`);
      }
    };
    const scenes = SCENES.filter((s) => (!s.phone || v.view === "phone") && (!only.length || only.includes(s.name)));
    try {
      for (const mode of MODES)
        for (const forced of [true, false]) {
          const kind = forced ? "hc" : "normal";
          const of = (scene) => `${scene.name}-${v.view}-${mode === "ink" ? "dark" : "light"}`;
          for (const scene of scenes)
            await attempt(`${of(scene)} ${kind}`, async () => {
              await openScene(app, scene, { ...v, mode, forced });
              await shoot(`${of(scene)}-${kind}`);
              if (scene.point && !v.finger) {
                const [x, y] = await app.run(`(() => { const e = ${scene.point}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
                await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
                await app.until(`(${scene.point}).matches(':hover')`, 5_000);
                await still(app);
                await shoot(`${of(scene)}-${kind}-hover`);
                await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
              }
              if (scene.name === "devices-tailscale") {
                // On, and said to be: as it stands while it is being turned off.
                await app.run(`(document.querySelector('.onb .onb-relay [role=switch]').setAttribute('aria-checked', 'true'), document.querySelector('.onb .onb-relay [role=status]').textContent = 'Connected', true)`);
                await still(app);
                await shoot(`${of(scene)}-${kind}-switch-on`);
              }
            });
          for (const page of [CONNECTION, ADD].filter((p) => !only.length || only.includes(p.name)))
            await attempt(`${of(page)} ${kind}`, async () => {
              await openPage(app, page, { ...v, mode, forced });
              await shoot(`${of(page)}-${kind}`);
            });
        }
      // The app in one mode, the system's palette the other.
      for (const mode of MODES)
        for (const scene of scenes.filter((s) => s.clash)) {
          const name = `${scene.name}-${v.view}-${mode === "ink" ? "dark-on-light" : "light-on-dark"}-hc`;
          await attempt(name, async () => {
            await openScene(app, scene, { ...v, mode, scheme: mode === "ink" ? "paper" : "ink", forced: true });
            await shoot(name);
          });
        }
    } finally {
      await clear(app).catch(() => {});
      await app.close();
    }
    if (only.length && !only.includes(FLOW.name)) continue;
    const flow = await openGuide(v, { dist, flow: true });
    try {
      for (const mode of MODES)
        for (const forced of [true, false]) {
          const name = `${FLOW.name}-${v.view}-${mode === "ink" ? "dark" : "light"}-${forced ? "hc" : "normal"}`;
          await attempt(name, async () => {
            await openFlow(flow, { ...v, mode, forced });
            await shoot(name, flow);
          });
        }
    } finally {
      await flow.close();
    }
  }
  console.log(`onboarding high contrast shots: ${taken} in ${out}, ${missed.length} missed`);
  for (const m of missed) console.log(`MISS ${m}`);
  process.exit(missed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
