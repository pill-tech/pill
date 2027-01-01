// Persona wave P1's screens (waves/active #89694) in the built app on a real hub, for the UI quality gate: desktop
// 1440x900 with a mouse, tablet 834x1194 and phone 390x844 with a finger, Dark and Light. Each is checked as it is taken;
// exits 1 when one is not as asked. Each mode has an app of its own, so both start from the same workspace.
//
//   connect            the rebuilt guide's Connect: privacy facts, Bring an API key   connect-key  that pressed
//   connect-installed  a machine that has OpenCode: Installed here, and under More what installs on first use. What the
//                      machine answers is made up on the page (the stand-in machine does not look around)
//   home               Home's first steps with no harness yet: one way in, Connect AI
//   home-installed     the same with an OpenCode on the machine: its one-tap Add over Connect AI
//   connect-outdated   Connect there, the OpenCode too old for Pill and all there is: Updates on first use, and the two
//                      suggested beside it
//   home-added         Home with a harness added and not set up yet: the one row names it
//   token              an account's sign-in started: Use a token or auth file, under the wait
//   np-folded, np-open New project, its team folded, then open                   np-setup     where Create lands
//   np-two-harnesses, np-two-models   its team folded: one model on two harnesses, and two models; whole on every width
//   remote-connect     Connect at https://app.pill.link (connected-route.mjs): its files by the hub's computer's name
//   remote-listening, remote-help   Codex's sign-in there: the paste offered from the start
//
//   CHROME=… node test/persona-p1-shots.mjs [folder] [only,these,walks]     a walk is a WALKS name, or home (with
//                                                                            home-installed, connect-outdated, home-added)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { APP, appOrigin } from "./connected-route.mjs";
import { closePicker, openPicker, search } from "./model-picker-ui.mjs";
import { TEAM } from "./np-team.mjs";
import { rows } from "./deliverables-seed.mjs";
import { DEVICE } from "./oauth-capture-device.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "/tmp/persona-p1-shots");
mkdirSync(out, { recursive: true });
const only = process.argv[3]?.split(",");
const wanted = (name) => !only || only.includes(name);
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const VIEWS = [["desktop", 1440, 900], ["tablet", 834, 1194], ["phone", 390, 844]];
const cmd = (app, name, args) => {
  try {
    return execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
  } catch {
    return "";
  }
};

/** What is wrong with what is drawn in `root`: a target under 44 for a finger, a line round anything, a page that scrolls sideways. */
const FAULTS = (root, controls) => `(() => {
  const seen = (e) => e.checkVisibility?.({ visibilityProperty: true }) ?? e.getClientRects().length > 0;
  const r = document.querySelector(${J(root)});
  if (!r) return ["not there"];
  const all = [...r.querySelectorAll(${J(controls)})].filter(seen);
  const bad = all.length ? [] : ["nothing to press"];
  for (const e of all) {
    const b = e.getBoundingClientRect(), s = getComputedStyle(e), what = e.textContent.trim().slice(0, 30);
    if (matchMedia('(pointer: coarse)').matches && b.height < 43.5) bad.push('under 44: ' + what + ' ' + b.height);
    if (s.boxShadow !== 'none') bad.push('shadow: ' + what);
    if (b.left < -0.5 || b.right > innerWidth + 0.5) bad.push('off the side: ' + what);
  }
  if (document.documentElement.scrollWidth > innerWidth) bad.push('sideways');
  return bad;
})()`;

async function shot(app, name, tag, root, controls, says = []) {
  await wait(500);
  writeFileSync(join(out, `${name}-${tag}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  const bad = await app.run(FAULTS(root, controls));
  const text = String(await app.run(`(document.querySelector(${J(root)})?.innerText ?? '').replace(/\\s+/g, ' ')`));
  for (const w of says) if (!text.includes(w)) bad.push(`missing "${w}"`);
  console.log(`${name}-${tag}: ${bad.length ? `FAIL ${bad.join("; ")}\n  it said: ${text.slice(0, 600)}` : "ok"}`);
  if (bad.length) missed.push(`${name}-${tag}`);
}

async function open(app, mode, { at = `http://127.0.0.1:${app.port}`, q = "", hash = "#/" } = {}) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `${at}/?mode=${mode}${q}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && document.documentElement.dataset.mode === '${mode}'`, 40_000);
  await wait(400);
}

/** Connect up, Pill's capsule drawn (a browser drawing in software takes seconds) and the words' way in over. */
async function connectUp(app) {
  await app.until(`!!document.querySelector('.ofl .onb-key') && !!document.querySelector('.ofl .onb-hr')`, 20_000);
  await app.until(`!!document.querySelector('.ofl-cv[data-on]')`, 60_000);
  await wait(1800);
}
/** The privacy facts, on one line. */
async function oneLine(app, name) {
  const h = await app.run(`document.querySelector('.ofl .onb-priv').getBoundingClientRect().height`);
  if (h > 21) missed.push(`${name}: the privacy facts take ${h}px, not one line`);
}
/** New project's body, scrolling none of it. */
async function whole(app, name) {
  const [h, c, ring] = await app.run(`(() => { const b = document.querySelector('.np-sh .u-sheet-b'); return [b.scrollHeight, b.clientHeight, Math.round(document.querySelector('.np-sh .cft-ring')?.getBoundingClientRect().height ?? 0)]; })()`);
  console.log(`${name}: body ${h} in ${c}, capsules ${ring}`);
  if (h > c + 1) missed.push(`${name}: the body scrolls, ${h} in ${c}`);
}

/** The folded team line, whole: none of it cut off. */
async function lineWhole(app, name, words) {
  const [said, full, room] = await app.run(`(() => { const e = document.querySelector('.np-sh .np-sum'); return [[...e.querySelectorAll('.np-sum-i')].map((x) => x.textContent).join(' · '), e.scrollWidth, e.clientWidth]; })()`);
  console.log(`${name}: "${said}" ${full} in ${room}`);
  if (full > room) missed.push(`${name}: the team line is cut off, ${full} in ${room}`);
  if (words && said !== words) missed.push(`${name}: the team line says "${said}", not "${words}"`);
}
/** What the machine has, made up on the page: the stand-in does not look around. */
const machineHas = (harness) => `(() => { const p = __pill.the(), read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [${J(harness)}] }] }) : read(name, args)); return true; })()`;
const GOOD = { harness: "opencode", installed: true, version: "2.6.7", signed_in: null, error: null };
const OLD = { ...GOOD, version: "1.4.0", error: "OpenCode 2.3.1 or later is required" };
/** New project's team open, the Workhorse put on `model` by `harness`, and folded again. */
async function workhorseOn(app, harness, model) {
  await app.until(`${TEAM} && document.querySelectorAll('.np-role .nst').length === 2`, 15_000);
  const chip = `document.querySelector('.np-role[data-role=workhorse] .u-mp-chip')`;
  await openPicker(app, chip);
  await search(app, model);
  // A row's key: its harness, then its model.
  const row = `[...document.querySelectorAll('.u-mp .u-mp-row')].find((r) => { const [h, m] = (r.dataset.k ?? '').split('\\u0001'); return h === ${J(harness)} && m === ${J(model)}; })`;
  await app.until(`!!${row}`, 15_000).catch(async () => {
    throw new Error(`no ${model} on ${harness}: ${J(await app.run(`[...document.querySelectorAll('.u-mp .u-mp-row')].map((r) => r.dataset.k)`))}`);
  });
  await app.run(`${row}.querySelector('.u-mp-pick').click()`);
  await wait(400);
  await closePicker(app);
  await app.run(`document.querySelector('.np-sh .np-fold > .u-fold-t').click()`);
  await app.until(`document.querySelector('.np-sh .np-fold > .u-fold-t').getAttribute('aria-expanded') === 'false'`, 5_000);
  await app.run(`(document.activeElement?.blur?.(), true)`);
  await wait(1200);
}

const WALKS = {
  async connect(app, mode, tag) {
    await open(app, mode);
    await app.run(`__pill.onboarding.open('harnesses')`);
    await connectUp(app);
    await oneLine(app, `connect-${tag}`);
    await shot(app, "connect", tag, ".ofl-pane", ".onb-key, .onb-hr .onb-btn, .ofl-acts .onb-btn", ["Connect your AI", "Files stay on this computer", "Sent only to your AI", "Bring an API key"]);
    await app.run(`document.querySelector('.ofl .onb-key').click()`);
    await app.until(`!!document.querySelector('.ofl .onb-hr[data-harness=pi].open .onb-hx .acx-add, .ofl .onb-hr[data-harness=pi].open .acx-preset')`, 20_000);
    await wait(1200);
    await shot(app, "connect-key", tag, ".ofl-pane", ".onb-hr[data-harness=pi] .acx-preset .u-row", ["Pi"]);
    const sight = await app.run(`(() => { const top = document.querySelector('.ofl-bar').getBoundingClientRect().bottom, foot = document.querySelector('.ofl-acts').getBoundingClientRect().top; return [...document.querySelectorAll('.ofl .onb-hr[data-harness=pi] .acx-preset')].filter((e) => { const r = e.getBoundingClientRect(); return r.top >= top - 0.5 && r.bottom <= foot + 0.5; }).length; })()`);
    if (sight < 6) missed.push(`connect-key-${tag}: ${sight} providers in sight`);
  },
  async installed(app, mode, tag) {
    await open(app, mode);
    await app.run(`(__pill.onboarding.close(), true)`);
    await app.run(machineHas(GOOD));
    await app.run(`(__pill.onboarding.open('harnesses'), true)`);
    await connectUp(app);
    await app.run(`document.querySelector('.ofl .ofl-more .onb-lk').click()`);
    await app.until(`document.querySelector('.ofl .ofl-more').innerText.includes('Installs on first use')`, 10_000);
    await app.run(`(document.querySelector('.ofl .onb-hr[data-harness=opencode]').scrollIntoView({ block: 'start', behavior: 'instant' }), true)`);
    await shot(app, "connect-installed", tag, ".ofl-pane", ".onb-key, .onb-hr .onb-btn", ["OpenCode Installed here", "Installs on first use"]);
  },
  async token(app, mode, tag) {
    await open(app, mode, { hash: "#/settings/models/codex" });
    await app.until(`!!document.querySelector('.us-page .acx-go')`, 20_000);
    await app.run(`document.querySelector('.us-page .acx-go').click()`);
    await app.until(`[...document.querySelectorAll('.us-page details.psx > summary')].some((e) => e.checkVisibility() && e.textContent.trim() === 'Use a token or auth file')`, 20_000);
    await shot(app, "token", tag, ".us-page", ".us-page details.psx > summary", ["Use a token or auth file"]);
  },
  async project(app, mode, tag) {
    await open(app, mode);
    // The sheet's code comes after the first screen's: a slow box is caught up before it is there.
    await app.until(`!!window.__pillNewProject`, 20_000);
    await app.run(`__pillNewProject.open()`);
    await app.until(`!!document.querySelector('.np-sh .np-sum')?.textContent.trim()`, 20_000);
    await whole(app, `np-folded-${tag}`);
    await lineWhole(app, `np-folded-${tag}`, "Sonnet 5.5 · Claude");
    await shot(app, "np-folded", tag, ".np-sh", ".u-fold-t, .u-sheet-f .u-btn", ["Team & models"]);
    await app.until(`${TEAM} && document.querySelectorAll('.np-role .nst').length === 2`, 15_000);
    await wait(1500);
    await whole(app, `np-open-${tag}`);
    await shot(app, "np-open", tag, ".np-sh", ".u-fold-t, .u-mp-chip, .u-sheet-f .u-btn", ["Hive", "Workhorse"]);
    await app.run(`(() => { const i = document.querySelector('.np-name'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'Harbor ${tag}'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await app.run(`document.querySelector('.np-create').click()`);
    const landed = await app.until(`!document.querySelector('.np-sh') && !!document.querySelector('.comp')`, 20_000).then(() => true, () => false);
    if (!landed) missed.push(`np-setup-${tag}: lands in its setup discussion`);
    // A new thread waits a moment for its slot: taken once it has one, the same in both modes.
    const runs = await app.until(`document.querySelector('.th')?.innerText.includes('Running')`, 45_000).then(() => true, () => false);
    if (!runs) missed.push(`np-setup-${tag}: its first turn is running`);
    await shot(app, "np-setup", tag, "body", ".comp button", []);
  },
  async teams(app, mode, tag) {
    // The same model on a second harness, and a second model on the first: after the rest, which have neither.
    for (const [name, args] of [
      ["harness.add", { name: "opencode", version: "1" }],
      ["account.turn_on", { account: "OpenRouter" }],
      ["account.set_model", { account: "OpenRouter", model: "Sonnet 5.5", id: "anthropic/claude-sonnet-5.5", enabled: true, caps: { supports_tools: true } }],
      ["harness.set_auth", { harness: "opencode", mode: "api", provider: "OpenRouter" }],
      ["model.update", { model: "Sonnet 5.5", names: { harnesses: ["claude-code", "opencode"].map((harness) => ({ harness, name: "sonnet-5.5" })) } }],
      ["account.set_model", { account: "Anthropic", model: "Opus 5.5", id: "claude-opus-5-5", enabled: true }],
    ])
      if (!cmd(app, name, args)) console.log(`teams-${tag}: ${name} refused ${J(args)}`);
    for (const [name, harness, model, says] of [["np-two-harnesses", "opencode", "Sonnet 5.5", "Sonnet 5.5 · Claude, OpenCode"], ["np-two-models", "claude-code", "Opus 5.5", "Sonnet 5.5, Opus 5.5"]]) {
      await open(app, mode);
      await app.until(`!!window.__pillNewProject`, 20_000);
      await app.run(`(__pillNewProject.open(), true)`);
      await workhorseOn(app, harness, model);
      await whole(app, `${name}-${tag}`);
      await lineWhole(app, `${name}-${tag}`, says);
      await shot(app, name, tag, ".np-sh", ".u-fold-t, .u-sheet-f .u-btn", ["Team & models"]);
    }
  },
  async remote(app, mode, tag) {
    await open(app, mode, { at: APP, q: "&nobridge" });
    await app.run(`__pill.onboarding.open('harnesses')`);
    await connectUp(app);
    await oneLine(app, `remote-connect-${tag}`);
    await shot(app, "remote-connect", tag, ".ofl-pane", ".onb-key", ["Files stay on ", "Sent only to your AI"]);
    if (await app.run(`document.querySelector('.ofl .onb-priv').textContent.includes('this computer')`)) missed.push(`remote-connect-${tag}: says this computer`);
    await open(app, mode, { at: APP, q: "&nobridge", hash: "#/settings/models/codex" });
    await app.until(`!!document.querySelector('.us-page .acx-go')`, 20_000);
    await app.run(`document.querySelector('.us-page .acx-go').click()`);
    await app.until(`!!document.querySelector('.us-page .oac')`, 20_000);
    await app.run(`(__oac.hub({ account: 'codex', state: 'listening', port: 1455 }), true)`);
    await app.until(`[...document.querySelectorAll('.oac-late[data-on] button')].some((b) => b.textContent.trim() === 'Paste the link instead')`, 8_000);
    await shot(app, "remote-listening", tag, ".us-page", ".oac-late button, .oac-go > a.btn", ["Waiting for sign-in", "Paste the link instead"]);
    await app.run(`document.querySelector('.oac-late[data-on] button').click()`);
    await app.until(`!!document.querySelector('.oac-help .um-int-steps')`, 8_000);
    await shot(app, "remote-help", tag, ".oac-help", ".u-btn", ["Paste the link instead", "It's fine if that page doesn't load."]);
  },
};

process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "oauth_loopback_capture,onboarding_flow" });
const take = async (app, name, tag, walk, mode) =>
  walk(app, mode, tag).catch(async (e) => {
    missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 300)}`);
    writeFileSync(join(out, `FAILED-${name}-${tag}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  });
/** As the device holds it: its size, and a finger or a mouse. */
async function held(app, view, width, height) {
  if (view !== "desktop") {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) });
  }
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: view === "phone" });
}
for (const [view, width, height] of VIEWS) {
  for (const mode of ["ink", "paper"]) {
    const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
    const hover = view === "desktop";
    let app;
    const remote = await appOrigin(() => app.port);
    app = await openApp({ width, height, hover, plugins: true, webgl: true, chrome: remote.flags });
    try {
      // Codex on its own account, signed out; Pi not added yet.
      cmd(app, "account.remove", { account: "codex" });
      cmd(app, "harness.set_auth", { harness: "codex", mode: "account" });
      cmd(app, "harness.remove", { harness: "pi" });
      // One default model in every picture.
      cmd(app, "workspace.set_default_model", { model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" });
      const now = rows(app.hub, "workspace")[0]?.default_model;
      if (now?.model !== "Sonnet 5.5" || now?.harness !== "claude-code") missed.push(`${tag}: the default model is ${J(now)}`);
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `globalThis.__PILL_TEST__ = true; if (location.origin === '${APP}') { ${DEVICE} }` });
      await held(app, view, width, height);
      for (const [name, walk] of Object.entries(WALKS)) if (wanted(name)) await take(app, name, tag, walk, mode);
    } finally {
      await app.close();
      await remote.close();
    }
    if (!wanted("home")) continue;
    // A workspace with nothing in it: Home's first steps, the guide closed.
    const bare = await openApp({ width, height, hover, bare: true, webgl: true });
    try {
      for (const a of rows(bare.hub, "account")) cmd(bare, "account.remove", { account: a.name });
      for (const h of rows(bare.hub, "harness").filter((x) => x.state !== "available")) cmd(bare, "harness.remove", { harness: h.name });
      await bare.run(`(localStorage.setItem('pill.welcome-seen', '1'), true)`);
      await held(bare, view, width, height);
      await take(bare, "home", tag, async () => {
        await open(bare, mode);
        await bare.until(`[...document.querySelectorAll('.gs button.gr .one')].map((e) => e.textContent.trim()).join() === 'Connect AI'`, 20_000);
        await shot(bare, "home", tag, ".gs", "button.gr", ["Connect AI"]);
      }, mode);
      await take(bare, "home-installed", tag, async () => {
        await open(bare, mode);
        await bare.run(machineHas(GOOD));
        // Home drawn anew, so it asks the machine again.
        await bare.run(`(location.hash = '#/settings/models', true)`);
        await bare.until(`!!document.querySelector('.us-page') && !document.querySelector('.gs')`, 15_000);
        await bare.run(`(location.hash = '#/', true)`);
        await bare.until(`[...document.querySelectorAll('.gs .gr .one')].map((e) => e.textContent.trim()).join() === 'OpenCode,Connect AI'`, 20_000);
        await shot(bare, "home-installed", tag, ".gs", "button.gr, .gr > .btn", ["OpenCode Add Connect AI"]);
      }, mode);
      await take(bare, "connect-outdated", tag, async () => {
        await open(bare, mode);
        await bare.run(`(__pill.onboarding.close(), true)`);
        await bare.run(machineHas(OLD));
        await bare.run(`(__pill.onboarding.open('harnesses'), true)`);
        await connectUp(bare);
        await bare.run(`(document.querySelector('.ofl .onb-hr[data-harness=opencode]').scrollIntoView({ block: 'center', behavior: 'instant' }), true)`);
        await shot(bare, "connect-outdated", tag, ".ofl-pane", ".onb-key, .onb-hr .onb-btn", ["Claude Installs on first use", "ChatGPT Installs on first use", "OpenCode Updates on first use"]);
        await bare.run(`(__pill.onboarding.close(), true)`);
      }, mode);
      await take(bare, "home-added", tag, async () => {
        await open(bare, mode);
        // Added and not set up: the same row by its name, never a second one.
        cmd(bare, "harness.add", { name: "claude-code", version: "latest" });
        await bare.until(`[...document.querySelectorAll('.gs button.gr')].map((e) => e.textContent.trim()).join() === 'Connect Claude'`, 20_000);
        const ways = await bare.run(`document.querySelectorAll('.gs .gs-steps > li').length`);
        if (ways !== 1) missed.push(`home-added-${tag}: ${ways} rows`);
        await shot(bare, "home-added", tag, ".gs", "button.gr", ["Connect Claude"]);
      }, mode);
    } finally {
      await bare.close();
    }
  }
}
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
process.exitCode = missed.length ? 1 : 0;
