// Connecting to another device's Pill, and choosing again, screen by screen on the real app and a real hub, for looking
// at: the guide's two screens in every state, Settings' row and its question, and the desktop app with no Pill to show.
// The app must be a review build (`VITE_PILL_REVIEW=on npm run build`): its stand-in shell (`?shell=`,
// onboarding/flow/sampleShell.ts) opens the page as the desktop app would, and its hand on the pairing puts each state
// up. The approval on the other device is a real one, and so is the other device where Settings is connected to it: a hub
// reached through a relay, by the same stand-in shell as the browser test's (`desk-shell.mjs`). Each size is taken as the
// device it is (`device-agents.mjs`).
//
//   CHROME=… node test/onboarding-join-shots.mjs <folder> [guide|settings|leaving|modes] [device[:theme]…]
//
// guide: the setup guide and choosing again (screens 1 to 8, 10 to 12). settings: 7's other side, 9, 13 to 19.
// leaving: 9 alone, which settings has too. modes: High Contrast, right to left, less motion, 360px and a phone's keys up.

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { deskShell } from "./desk-shell.mjs";
import { as, asScript } from "./device-agents.mjs";
import { AUDIT_EXPR } from "./layout-lint.mjs";

process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "redpill,onboarding_flow,onboarding_join", PILL_HUB_TAILSCALE_URL: "off" });
const out = resolve(process.argv[2] ?? "shots/onboarding-join");
const asked = process.argv.slice(3);
const PARTS = ["guide", "settings", "leaving", "modes"];
const parts = asked.filter((a) => PARTS.includes(a));
const only = asked.filter((a) => !PARTS.includes(a));
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const DEVICES = { desktop: { width: 1440, height: 900 }, tablet: { width: 834, height: 1194, finger: true }, phone: { width: 390, height: 844, finger: true }, small: { width: 360, height: 640, finger: true } };
const LINK = "https://pill.link/pair/k7wq2mxd4tzrn8vb#k=nJ2sVb0cXqYw7RkT4mLzE9hUa6PdG1oF3iNxQ5vC8sM&t=pd_7Yk2mQ";

async function studio(device, opts = {}) {
  const d = DEVICES[device];
  const app = await openApp({ bare: true, width: d.width, height: d.height, hover: !d.finger, scale: 2, webgl: true, quiet: true, ...opts });
  if (opts.bare !== false) for (const h of rows(app.hub, "harness").filter((x) => x.state !== "available")) cmd(app.hub, "harness.remove", { harness: h.name });
  if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await as(app, device);
  const look = ({ forced, calm } = {}) => {
    const m = (name, value) => ({ name, value });
    return app.send("Emulation.setEmulatedMedia", {
      features: [
        ...(d.finger ? [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] : []),
        ...(forced ? [m("forced-colors", "active"), m("prefers-color-scheme", forced)] : []),
        ...(calm ? [m("prefers-reduced-motion", "reduce")] : []),
      ],
    });
  };
  await look();
  const motion = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "if (!matchMedia('(prefers-reduced-motion: reduce)').matches) globalThis.__PILL_MOTION__ = true" });
  void motion;
  /** `shell`: the desktop app in that mode; none, a browser. `film`: the capsules' clock is ours. */
  const open = async (theme, hash, { shell, film = true, ready } = {}) => {
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${theme === "light" ? "paper" : "ink"}${film ? "&film&capsule=on" : ""}${shell ? `&shell=${shell}` : ""}${hash}` });
    await app.until(ready ?? `!!document.querySelector('.ofl #onb-h')`, 120_000);
    await app.run(`document.fonts.ready.then(() => true)`);
    if (film) await app.until(`!!window.__film && !!document.querySelector('.ofl-cv[data-on]')`, 120_000);
  };
  const pass = (ms) => app.run(`(async () => { __film.hand(); __film.blind(true); for (let t = 0; t < ${ms}; t += 16) { __film.step(16); if (t % 160 === 0) await new Promise(requestAnimationFrame); } __film.blind(false); __film.step(1); __film.step(1); await new Promise(requestAnimationFrame); return true; })()`);
  /** The page's clock is held: a question over it comes in as that is stepped. */
  const asked = async () => {
    await app.until(`!!document.querySelector('.u-confirm')`, 20_000);
    await pass(900);
  };
  const sweep = () => app.run(`(() => { for (const a of document.getAnimations()) if (a.animationName === 'sy-sweep') { a.pause(); a.currentTime = 800; } return true; })()`);
  const picture = async (name) => {
    await app.run(`(document.querySelectorAll('.cft-bar').forEach((b) => (b.style.display = 'none')), true)`);
    await wait(300);
    await sweep();
    // Nothing past the window's sides, and nothing cut.
    const wide = await app.run(`[...document.querySelectorAll('.ofl :is(h1, p, button, a, input, b, span), .u-confirm *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1 && (r.left < -1 || r.right > innerWidth + 1) && getComputedStyle(e).visibility !== 'hidden'; }).map((e) => (e.className || e.tagName) + ' ' + e.textContent.slice(0, 40))`);
    const low = await app.run(`(() => { const b = document.querySelector('.ofl-have, .ofl-acts')?.getBoundingClientRect(); return b && b.bottom > innerHeight + 1 ? Math.round(b.bottom - innerHeight) : 0; })()`);
    if (low) (console.error(`LOW ${name}: ${low}px under the window`), (process.exitCode = 1));
    if (wide.length) (console.error(`WIDE ${name}: ${wide.slice(0, 4).join(" | ")}`), (process.exitCode = 1));
    // Layout-lint's own rules, which walks none of these screens; High Contrast's colours are the system's.
    if (!/contrast|FAIL/.test(name)) {
      const audit = await app.run(AUDIT_EXPR).catch((e) => [{ rule: "audit", detail: String(e).slice(0, 200) }]);
      if (audit.length) (console.error(`AUDIT ${name}: ${J(audit.slice(0, 5)).slice(0, 900)}`), (process.exitCode = 1));
    }
    writeFileSync(join(out, `${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  };
  const stage = (s) => app.run(`(__film.onboarding.join(${J(s)}), true)`).then(() => wait(1700));
  const put = (text) => app.run(`(() => { const i = document.querySelector('.ofl-link input'); i.value = ${J(text)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); i.blur(); return true; })()`);
  return { app, d, look, open, pass, picture, stage, put, asked };
}

/** The connect screen, in each state; `at` names the pictures. */
const STAGES = {
  "4-unpaired": { at: "fault", fault: "unpaired" },
  "4-near-only": { at: "fault", fault: "nearOnly" },
  "4-not-saved": { at: "fault", fault: "notSaved" },
  "4-not-left": { at: "fault", fault: "notLeft" },
  "5-server": { at: "confirm", relay: { relay: "https://pairing-relay.eu-central-1.harbour-studio.example:8443", hub: "k7wq2mxd4tzrn8vbaf3cjy6h5ps9legu" } },
  "6-connecting": { at: "connecting" },
  "7-waiting": null,
  "8-connected": { at: "paired" },
};
const stageOf = (name) => STAGES[name] ?? { at: "waiting", expiresAt: Date.now() + 162_000 };

async function guide(s, theme, at) {
  const { open, pass, picture, put, stage, app } = s;
  await open(theme, "#/onboarding", { shell: "local" });
  await pass(4200);
  await picture(`1-welcome-${at}`);
  await open(theme, "#/onboarding/join", { shell: "local" });
  await pass(2600);
  await picture(`2-connect-${at}`);
  await put(LINK);
  await picture(`3-pasted-${at}`);
  for (const name of Object.keys(STAGES)) {
    // each from the screen at rest: a landed one is not taken back by the next
    if (["4-not-saved", "4-not-left", "5-server"].includes(name)) (await open(theme, "#/onboarding/join", name === "4-not-left" ? {} : { shell: "local" }), await pass(2600));
    if (name === "6-connecting") (await open(theme, "#/onboarding/join", { shell: "local" }), await pass(2600), await put(LINK));
    await stage(stageOf(name));
    await pass(2600);
    await picture(`${name}-${at}`);
  }
  for (const [name, shell, make] of [
    ["10-choosing-used", "choosing"],
    ["11-choosing-unused", "choosing:unused"],
    ["12-starting", "choosing:slow", ".ofl-acts .pri"],
    ["12-failed", "choosing:fails", ".ofl-acts .pri"],
    ["12-locked", "connected:locked"],
  ]) {
    await open(theme, "", { shell });
    await pass(4200);
    if (make) (await app.run(`(document.querySelector(${J(make)}).click(), true)`), await wait(1200));
    await picture(`${name}-${at}`);
    if (name !== "12-locked") continue;
    // Choose again asks first, there too.
    await app.run(`([...document.querySelectorAll('.ofl-acts button')].find((b) => b.textContent.trim() === 'Choose again').click(), true)`);
    await s.asked();
    await picture(`16-disconnect-locked-${at}`);
  }
  await open(theme, "#/onboarding", {});
  await pass(4200);
  await picture(`1-welcome-browser-${at}`);
}

const SETTINGS = (area, path = []) => `(__pill.go({ project: null, screen: { kind: 'settings-page', area: '${area}', path: ${J(path)} } }), true)`;
const APP = `typeof __pill !== 'undefined' && !!document.querySelector('.app.r27') && !document.querySelector('.isg')`;

/** Two more devices signed in, as people have them: paired by real links, each approved. */
async function devices(app) {
  const pages = [];
  for (const [name, device] of [["Maya's iPhone", "phone"], ["Studio iPad", "tablet"]]) {
    const link = J(cmd(app.hub, "device.pair_link", { via: "local" })).match(/#k=[^"\\]+/)[0];
    const page = await app.page(`http://127.0.0.1:${app.port}/${link}`, { script: named(name, device) });
    await approve(app);
    pages.push(page);
  }
  await wait(1500);
  for (const p of pages) await p.close();
}
const named = (name, device) => `${asScript(device)}window.__PILL_DESKTOP__ = { version: 2, workspace: { version: 1, mode: 'local', computer: ${J(name)}, local: 'used', name: null, entry: null, fault: null, connect() {}, disconnect() {}, useThisComputer() {}, retry() {}, rename() {} } };`;
async function waiting(app) {
  for (let i = 0; i < 200; i++) {
    const w = rows(app.hub, "workspace")[0].pairing_requests?.findLast((r) => r.state === "waiting");
    if (w) return w;
    await wait(100);
  }
  throw new Error("nobody asked to be let in");
}
/**
 * This computer connected to another one, as a person does it: `app`'s hub on a relay is the other, and this computer has
 * no Pill of its own to show. `at` is where its app is served; `script` is what each of its pages runs first.
 */
async function elsewhere(app) {
  const port = await new Promise((r) => { const s = createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => r(port)); }); });
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith("PILL_")));
  const relay = spawn(resolve("../../target/release/pill-link"), [], { env: { ...env, PILL_LINK_LISTEN: `127.0.0.1:${port}`, RUST_LOG: "warn" }, stdio: "ignore" });
  const shell = await deskShell("http://127.0.0.1:1");
  const end = async () => (relay.kill("SIGKILL"), await shell.close());
  try {
    const hubs = async () => (await fetch(`http://127.0.0.1:${port}/healthz`).then((r) => r.json(), () => null))?.hubs;
    for (let i = 0; i < 100 && (await hubs()) === undefined; i++) await wait(100);
    cmd(app.hub, "workspace.set_connection", { relay_url: `http://127.0.0.1:${port}`, relay: true });
    for (let i = 0; i < 200 && (await hubs()) !== 1; i++) await wait(100);
    if ((await hubs()) !== 1) throw new Error("the other hub is not on the relay");
    shell.state.mode = "choosing";
    const page = await app.page(`${shell.page()}/#/onboarding/join`, { width: 1440, height: 900, script: `${asScript("desktop")}${shell.script}` });
    const press = (words) => `([...document.querySelectorAll('.ofl button')].find((b) => b.textContent.trim() === ${J(words)}).click(), true)`;
    const heading = (h) => page.until(`document.querySelector('.ofl #onb-h')?.textContent === ${J(h)}`, 40_000);
    await page.until(`!!document.querySelector('.ofl-link input')`, 40_000);
    const url = J(cmd(app.hub, "device.pair_link", { via: "relay" })).match(/https?:[^"\\]+#k=[^"\\]+/)[0];
    await page.run(`(() => { const i = document.querySelector('.ofl-link input'); i.value = ${J(url)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await wait(300);
    await page.run(press("Connect"));
    await heading("Check this link");
    await wait(700);
    await page.run(press("Connect"));
    await heading("Approve it on your other device");
    await approve(app);
    for (let i = 0; i < 200 && shell.state.mode !== "connected"; i++) await wait(100);
    if (shell.state.mode !== "connected") throw new Error("not connected to the other hub");
    await page.close();
    // A demo's hub runs no machine of its own to be named by: as the shell keeps it once one was heard.
    shell.state.name = "Studio Mac";
    return { shell, end };
  } catch (e) {
    await end();
    throw e;
  }
}
/** `f` with the other computer there: `s.away(theme)` opens the app as it is while this one is connected to it. */
async function withOther(s, f) {
  const { app } = s;
  const { shell, end } = await elsewhere(app);
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: shell.script });
    s.away = async (theme) => {
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `${shell.page()}/?mode=${theme === "light" ? "paper" : "ink"}` });
      await app.until(APP, 120_000);
      await app.until(`__pill.the().status?.line === 'open'`, 60_000);
      await app.run(`document.fonts.ready.then(() => true)`);
    };
    await f();
  } finally {
    await end();
  }
}
const approve = async (app) => cmd(app.hub, "device.approve_pairing", { request: (await waiting(app)).id });

/** Two threads run, whenever the picture is taken: a demo's own start and end all the while. */
const HELD = `(() => {
  const wait = setInterval(() => {
    const p = window.__pill?.the?.();
    if (!p) return;
    clearInterval(wait);
    const [list, watch] = [p.list.bind(p), p.watchList.bind(p)];
    const running = (spec) => spec?.kind === "thread" && spec.where?.state === "running";
    p.list = (spec) => (running(spec) ? list(spec)?.slice(0, 2) : list(spec));
    p.watchList = (spec, fn) => watch(spec, running(spec) ? (keys) => fn(keys.slice(0, 2)) : fn);
    window.__held = true;
  }, 1);
})();`;

const into = (app, sel) => app.run(`(document.querySelector(${J(sel)})?.scrollIntoView({ block: 'center' }), true)`);
/** The device this demo is looked at from, called `name`: this computer, or the other one, whichever the picture is of. */
async function called(s, name) {
  await s.open("dark", "", { film: false, ready: APP });
  const device = await s.app.until(`__pill.the().status?.device`, 20_000);
  cmd(s.app.hub, "device.rename", { device, name });
}
/** Settings' row, in General and in Devices: `which` Pill it is on. */
async function row(s, which, at) {
  const { app, picture } = s;
  for (const [n, area] of [[13, "general"], [14, "devices"]]) {
    await app.run(SETTINGS(area));
    await app.until(`!!document.querySelector('[data-connected-to]')`, 20_000);
    await into(app, "[data-connected-to]");
    await wait(500);
    await picture(`${n}-${area}-${which}-${at}`);
  }
}

/** 9: everything that stops here. */
async function leaving(s, theme, at) {
  const { app, open, pass, picture } = s;
  await open(theme, "#/onboarding/join", { shell: "local" });
  await app.until(`window.__held === true`, 20_000);
  // What this screen reads it read before that was held: left, and come to again.
  await app.run(`(location.hash = '#/settings/general', true)`);
  await pass(900);
  await app.until(`!document.querySelector('.ofl')`, 20_000);
  await app.run(`(location.hash = '#/onboarding/join', true)`);
  await app.until(`!!document.querySelector('.ofl-link input')`, 20_000);
  await pass(2600);
  await s.put(LINK);
  await wait(1500);
  await app.run(`(document.querySelector('.ofl-acts .pri').click(), true)`);
  await s.asked();
  const now = () => app.run(`document.querySelector('.u-confirm').textContent.match(/(\\d+) threads? stops?/)?.[1]`);
  await app.until(`/Working now/.test(document.querySelector('.u-confirm').textContent)`, 20_000);
  await picture(`9-leaving-${at}`);
  if ((await now()) !== "2") throw new Error(`9-leaving-${at} says ${await now()} threads, not the 2 held`);
}

/** While Pill runs here. */
async function here(s, theme, at) {
  const { app, open, pass, picture } = s;
  await leaving(s, theme, at);
  // 19: the same in a browser.
  await open(theme, "#/onboarding/join", {});
  await pass(2600);
  await s.put(LINK);
  await wait(1500);
  await app.run(`(document.querySelector('.ofl-acts .pri').click(), true)`);
  await s.asked();
  await picture(`19-leaving-browser-${at}`);
  await open(theme, "", { shell: "local", film: false, ready: APP });
  await row(s, "here", at);
}

/** 7, the other device's side: a real request, waiting to be let in. */
async function asks(s, theme, at) {
  const { app, open, picture } = s;
  await open(theme, "", { film: false, ready: APP });
  const link = J(cmd(app.hub, "device.pair_link", { via: "local" })).match(/#k=[^"\\]+/)[0];
  const page = await app.page(`http://127.0.0.1:${app.port}/${link}`, { script: named("Maya's MacBook", "desktop") });
  try {
    const request = await waiting(app);
    await app.run(SETTINGS("devices"));
    await app.until(`document.querySelector('.scr').textContent.includes("Maya's MacBook")`, 20_000);
    await wait(700);
    await picture(`7-other-side-${at}`);
    cmd(app.hub, "device.deny_pairing", { request: request.id });
  } finally {
    await page.close();
  }
}

/** While this computer is connected to the other one. */
async function settings(s, theme, at) {
  const { app, picture } = s;
  const scroll = (sel) => into(app, sel);
  await s.away(theme);
  await row(s, "connected", at);
  const me = await app.run(`__pill.the().status?.device ?? JSON.parse(localStorage.getItem('pill.hub')).device ?? ''`);
  if (me) {
    await app.run(SETTINGS("devices", [me]));
    await app.until(`!!document.querySelector('[data-sign-out-here]')`, 20_000);
    await scroll("[data-sign-out-here]");
    await wait(500);
    await picture(`15-this-device-${at}`);
  } else console.error(`NONE 15-this-device-${at}: this device has no id`);
  await app.run(SETTINGS("general"));
  await app.until(`!!document.querySelector('.sys-change')`, 20_000);
  await scroll(".sys-change");
  await app.run(`(document.querySelector('.sys-change').click(), true)`);
  await app.until(`!!document.querySelector('.u-confirm')`, 10_000);
  await wait(500);
  await picture(`16-disconnect-${at}`);
  await app.run(`([...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === 'Cancel').click(), true)`);
  await wait(500);
  // 18: what a person would type. On a phone the search is on Settings' first page.
  await app.run(`(__pill.go({ project: null, screen: { kind: 'settings-page'${s.d.width < 700 ? "" : ", area: 'general', path: []"} } }), true)`);
  const FIND = `document.querySelector('input[placeholder="Search settings"], input[aria-label="Search settings"]')`;
  await app.until(`!!${FIND}`, 20_000);
  await app.run(`(() => { const i = ${FIND}; i.focus(); i.value = 'reset'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await wait(900);
  await picture(`18-search-${at}`);
  // 17: never reached.
  await s.away(theme);
  await app.run(`__pill.showSync({ phase: 'offline', initial: true, down: true, gate: true })`);
  await app.until(`!!document.querySelector('.isg')`, 10_000);
  // its capsule has come to rest
  await wait(3000);
  await app.until(`document.querySelector('.isg h1').textContent === "Can't reach Studio Mac"`, 10_000);
  await picture(`17-out-of-reach-${at}`);
  await app.run(`([...document.querySelectorAll('.isg button')].find((b) => b.textContent.trim() === 'Choose again').click(), true)`);
  await app.until(`!!document.querySelector('.u-confirm')`, 10_000);
  await wait(600);
  await picture(`17-out-of-reach-asked-${at}`);
}

/** The dialog with changes not sent: the hub held still, so two of them wait. The last thing done with a hub. */
async function unsent(s, theme, at) {
  const { app, picture } = s;
  await s.away(theme);
  await app.run(SETTINGS("general"));
  await app.until(`!!document.querySelector('.sys-change')`, 20_000);
  const pids = execFileSync("pgrep", ["-f", "pill-hub.* run"]).toString().split("\n").filter(Boolean);
  for (const p of pids) execFileSync("kill", ["-STOP", p]);
  try {
    await app.run(`(__pill.the().send('workspace.name_assistant', { name: 'Otto' }), __pill.the().send('workspace.name_assistant', { name: 'Ada' }), true)`);
    await wait(900);
    await app.run(`(document.querySelector('.sys-change').click(), true)`);
    await app.until(`document.querySelector('.u-confirm .u-sheet-d')?.textContent.startsWith('2 changes not sent yet are lost.')`, 10_000);
    await wait(500);
    await picture(`16-disconnect-unsent-${at}`);
  } finally {
    for (const p of pids) execFileSync("kill", ["-CONT", p]);
  }
}

async function modes(s, device) {
  const { app, look, open, pass, picture, stage } = s;
  const some = async (at, theme, list) => {
    if (list.includes(1)) (await open(theme, "#/onboarding", { shell: "local" }), await pass(4200), await picture(`1-welcome-${at}`));
    if (list.includes(2)) (await open(theme, "#/onboarding/join", { shell: "local" }), await pass(2600), await picture(`2-connect-${at}`));
    if (list.includes(4)) (await stage(stageOf("4-near-only")), await pass(1500), await picture(`4-near-only-${at}`));
    if (list.includes(7)) (await stage(stageOf("7-waiting")), await pass(2600), await picture(`7-waiting-${at}`));
    if (list.includes(8)) (await stage(stageOf("8-connected")), await pass(2600), await picture(`8-connected-${at}`));
    if (list.includes(9)) {
      await open(theme, "#/onboarding/join", { shell: "local" });
      await pass(2600);
      await s.put(LINK);
      await app.run(`(document.querySelector('.ofl-acts .pri').click(), true)`);
      await s.asked().then(() => picture(`9-leaving-${at}`), () => console.error(`NONE 9-leaving-${at}`));
    }
    if (list.includes(10)) (await open(theme, "", { shell: "choosing" }), await pass(4200), await picture(`10-choosing-used-${at}`));
    if (list.includes(13)) {
      await s.away(theme);
      await app.run(SETTINGS("general"));
      await app.until(`!!document.querySelector('[data-connected-to]')`, 20_000);
      await app.run(`(document.querySelector('[data-connected-to]').scrollIntoView({ block: 'center' }), true)`);
      await picture(`13-general-connected-${at}`);
    }
  };
  if (device === "small") return some("small-360-dark", "dark", [1, 2, 4, 7]);
  for (const forced of ["dark", "light"]) (await look({ forced }), await some(`contrast-${device}-${forced}`, forced, [1, 2, 4, 7, 9, 10]));
  await look({ calm: true });
  await some(`calm-${device}-dark`, "dark", [2, 8]);
  await look();
  const rtl = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `addEventListener('DOMContentLoaded', () => (document.documentElement.dir = 'rtl')); document.documentElement && (document.documentElement.dir = 'rtl');` });
  await some(`rtl-${device}-dark`, "dark", [1, 2, 7]);
  await withOther(s, async () => {
    await some(`rtl-${device}-dark`, "dark", [13]);
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: rtl.identifier });
    for (const forced of ["dark", "light"]) (await look({ forced }), await some(`contrast-${device}-${forced}`, forced, [13]));
    await look();
  });
  if (device === "phone") {
    await open("dark", "#/onboarding/join", { shell: "local" });
    await pass(2600);
    await app.run(`(() => { const r = document.documentElement; r.setAttribute('data-u-kb', ''); r.style.setProperty('--app-h', '508px'); return true; })()`);
    await pass(900);
    await picture(`2-connect-keys-phone-dark`);
  }
}

const themesOf = (device) => ["dark", "light"].filter((t) => !only.length || only.includes(device) || only.includes(`${device}:${t}`));
const doing = (p) => !parts.length || parts.includes(p);
async function take(what, device, opts, f) {
  let s;
  try {
    s = await studio(device, opts);
    await f(s);
  } catch (e) {
    console.error(`FAIL ${what} ${device}: ${e?.stack ?? e}`);
    process.exitCode = 1;
    await s?.picture(`FAIL-${what}-${device}`).catch(() => {});
  } finally {
    await s?.app.close();
  }
}
for (const device of ["desktop", "tablet", "phone"]) {
  const themes = themesOf(device);
  if (!themes.length) continue;
  if (doing("guide")) await take("guide", device, {}, async (s) => { for (const t of themes) (await guide(s, t, `${device}-${t}`), console.log(`guide ${device}-${t}`)); });
  if (parts.includes("leaving"))
    await take("leaving", device, { bare: false, realistic: true, quiet: false }, async (s) => {
      await s.app.send("Page.addScriptToEvaluateOnNewDocument", { source: HELD });
      await devices(s.app);
      await called(s, "Maya's MacBook");
      for (const t of themes) await leaving(s, t, `${device}-${t}`);
    });
  if (doing("settings"))
    await take("settings", device, { bare: false, realistic: true, quiet: false }, async (s) => {
      await s.app.send("Page.addScriptToEvaluateOnNewDocument", { source: HELD });
      await devices(s.app);
      await called(s, "Maya's MacBook");
      for (const t of themes) await here(s, t, `${device}-${t}`);
      await called(s, "Studio Mac");
      for (const t of themes) await asks(s, t, `${device}-${t}`);
      await withOther(s, async () => {
        for (const t of themes) (await settings(s, t, `${device}-${t}`), console.log(`settings ${device}-${t}`));
        for (const t of themes) await unsent(s, t, `${device}-${t}`);
      });
    });
}
if (doing("modes")) for (const device of ["desktop", "phone", "small"]) if (!only.length || only.includes(device)) await take("modes", device, { bare: device === "small" }, (s) => modes(s, device));
