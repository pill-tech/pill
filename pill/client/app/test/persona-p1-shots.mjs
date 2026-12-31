// Persona wave P1's screens (waves/active #89694) in the built app on a real hub, for the UI quality gate: desktop
// 1440x900 with a mouse, tablet 834x1194 and phone 390x844 with a finger, Dark and Light. Each is checked as it is taken;
// exits 1 when one is not as asked. Each mode has an app of its own, so both start from the same workspace.
//
//   connect            the rebuilt guide's Connect: privacy facts, Bring an API key   connect-key  that pressed
//   connect-installed  a machine that has OpenCode: Installed here, and under More what installs on first use. What the
//                      machine answers is made up on the page (the stand-in machine does not look around)
//   connect-outdated   the same machine with an OpenCode too old for Pill: its row stays, Updates on first use
//   home               Home's first steps with no harness yet: one way in, Connect AI
//   home-added         the same row with a harness added and not set up yet, named at its end
//   token              an account's sign-in started: Use a token or auth file, under the wait
//   np-folded, np-open New project, its team folded, then open                   np-setup     where Create lands
//   remote-connect     Connect at https://app.pill.link (connected-route.mjs): its files by the hub's computer's name
//   remote-listening, remote-help   Codex's sign-in there: the paste offered from the start
//
//   CHROME=… node test/persona-p1-shots.mjs [folder] [only,these,walks]     a walk is a WALKS name, or home

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { APP, appOrigin } from "./connected-route.mjs";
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
    await app.run(`(() => { __pill.onboarding.close(); const p = __pill.the(), read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [{ harness: 'opencode', installed: true, version: '2.6.7', signed_in: null, error: null }] }] }) : read(name, args)); __pill.onboarding.open('harnesses'); return true; })()`);
    await connectUp(app);
    await app.run(`document.querySelector('.ofl .ofl-more .onb-lk').click()`);
    await app.until(`document.querySelector('.ofl .ofl-more').innerText.includes('Installs on first use')`, 10_000);
    await app.run(`(document.querySelector('.ofl .onb-hr[data-harness=opencode]').scrollIntoView({ block: 'start', behavior: 'instant' }), true)`);
    await shot(app, "connect-installed", tag, ".ofl-pane", ".onb-key, .onb-hr .onb-btn", ["OpenCode Installed here", "Installs on first use"]);
  },
  async outdated(app, mode, tag) {
    await open(app, mode);
    await app.run(`(() => { __pill.onboarding.close(); const p = __pill.the(), read = p.read.bind(p); p.read = (name, args) => (name === 'memory.detect' ? Promise.resolve({ machines: [{ node: 'n', name: 'This Mac', connected: true, harnesses: [{ harness: 'opencode', installed: true, version: '1.4.0', signed_in: null, error: 'OpenCode 2.3.1 or later is required' }] }] }) : read(name, args)); __pill.onboarding.open('harnesses'); return true; })()`);
    await connectUp(app);
    await app.run(`(document.querySelector('.ofl .onb-hr[data-harness=opencode]').scrollIntoView({ block: 'center', behavior: 'instant' }), true)`);
    await shot(app, "connect-outdated", tag, ".ofl-pane", ".onb-key, .onb-hr .onb-btn", ["OpenCode Updates on first use"]);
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
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `globalThis.__PILL_TEST__ = true; if (location.origin === '${APP}') { ${DEVICE} }` });
      await held(app, view, width, height);
      for (const [name, walk] of Object.entries(WALKS)) if (wanted(name)) await take(app, name, tag, walk, mode);
    } finally {
      await app.close();
      await remote.close();
    }
    if (!wanted("home")) continue;
    // A workspace with nothing in it: Home's first steps, the guide closed.
    const bare = await openApp({ width, height, hover, bare: true });
    try {
      for (const a of rows(bare.hub, "account")) cmd(bare, "account.remove", { account: a.name });
      for (const h of rows(bare.hub, "harness").filter((x) => x.state !== "available")) cmd(bare, "harness.remove", { harness: h.name });
      await bare.run(`(localStorage.setItem('pill.welcome-seen', '1'), true)`);
      await held(bare, view, width, height);
      await take(bare, "home", tag, async () => {
        await open(bare, mode);
        await bare.until(`[...document.querySelectorAll('.gs button.gr .one')].map((e) => e.textContent.trim()).join() === 'Connect AI'`, 20_000);
        await shot(bare, "home", tag, ".gs", "button.gr", ["Connect AI"]);
        // Added and not set up: named at the end of the same row, never a second one.
        cmd(bare, "harness.add", { name: "claude-code", version: "latest" });
        await bare.until(`document.querySelector('.gs button.gr .gv')?.textContent.trim() === 'Claude'`, 20_000);
        const ways = await bare.run(`document.querySelectorAll('.gs .gs-steps > li').length`);
        if (ways !== 1) missed.push(`home-added-${tag}: ${ways} rows`);
        await shot(bare, "home-added", tag, ".gs", "button.gr", ["Connect AI", "Claude"]);
      }, mode);
    } finally {
      await bare.close();
    }
  }
}
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
process.exitCode = missed.length ? 1 : 0;
