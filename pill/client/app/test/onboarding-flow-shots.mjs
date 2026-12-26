// The rebuilt setup guide on a real hub with nothing in it, screen by screen, for looking at: desktop, tablet and phone,
// Dark and Light.
//
//   CHROME=… node test/onboarding-flow-shots.mjs <folder> [device[:theme]…]
//
// The app must be a review build (`VITE_PILL_REVIEW=on npm run build`): the capsules are drawn in software here (`?film`),
// and a sign-in and a phone are its samples. FLOW_DIST: that build, where it is not `dist/`.
//
// SHOT_ADDED=1: three moments alone. The first screen's field, come to with Tab; a harness on a leased account with
// pill-router connected, its other ways in under it; and pill.link's switch, on.

import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { LAYER, leasedAntigravity } from "./account-layer.mjs";

const out = resolve(process.argv[2] ?? "shots/onboarding-flow");
const only = process.argv.slice(3);
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
export const DEVICES = {
  desktop: { width: 1440, height: 900, finger: false, scale: 2 },
  tablet: { width: 834, height: 1194, finger: true, scale: 2 },
  phone: { width: 390, height: 844, finger: true, scale: 2 },
  // the edges: a small laptop, a large desk, an iPad on its side, the smallest phone
  laptop: { width: 1280, height: 720, finger: false, scale: 1 },
  desk: { width: 1920, height: 1080, finger: false, scale: 1 },
  landscape: { width: 1194, height: 834, finger: true, scale: 1 },
  small: { width: 360, height: 640, finger: true, scale: 2 },
};
/** The page open on the guide, its clock in our hands. `size`: a window of its own; `finger`, what is on it. `forced`: a
 *  High Contrast ground, "dark" or "light"; `calm`: less motion asked for. */
export async function studio(device, { scale, size, finger, forced, calm } = {}) {
  const d = { ...(size ? { ...size, finger: false, scale: 2 } : DEVICES[device]), ...(finger === undefined ? {} : { finger }), ...(scale ? { scale } : {}) };
  const app = await openApp({ bare: true, width: d.width, height: d.height, hover: !d.finger, scale: d.scale, webgl: true, quiet: true, dist: process.env.FLOW_DIST ?? "" });
  // as Pill is first opened: nothing added
  for (const h of rows(app.hub, "harness").filter((x) => x.state !== "available")) cmd(app.hub, "harness.remove", { harness: h.name });
  if (d.finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const m = (name, value) => ({ name, value });
    await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
  }
  // SHOT_FORCED=1: as Windows' High Contrast draws it
  if (process.env.SHOT_FORCED) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: "dark" }] });
  if (forced) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: forced }] });
  if (calm) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  else await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_MOTION__ = true" });
  /** `more`: said in the address too, such as the shell it is opened in (`shell=local`, sampleShell.ts). */
  const load = async (theme, hash = "#/onboarding", more = "") => {
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${theme === "light" ? "paper" : "ink"}&film&capsule=on${more && `&${more}`}${hash}` });
    await app.until(`typeof __pill !== 'undefined' && !!window.__film && !!document.querySelector('.app.r27')`, 30_000);
    await app.run(`document.fonts.ready.then(() => true)`);
    await app.until(`!!document.querySelector('.ofl-cv[data-on]')`, 40_000);
  };
  const picture = async (name) => writeFileSync(join(out, `${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  /** On by `ms`, drawn only at its end. */
  const pass = (ms) => app.run(`(async () => { __film.hand(); __film.blind(true); for (let t = 0; t < ${ms}; t += 16) { __film.step(16); if (t % 160 === 0) await new Promise(requestAnimationFrame); } __film.blind(false); __film.step(1); __film.step(1); await new Promise(requestAnimationFrame); return true; })()`);
  return { app, d, device, load, picture, pass };
}

/** A pill-router that answers as one with Antigravity's grant broker does (`/v1/capabilities`). */
const routed = () =>
  new Promise((done) => {
    const caps = { service: "pill-router", version: "0.2.0", auth: { data_plane_protected: false }, grant_brokers: { antigravity: { available: true } }, models: [] };
    const server = createServer((req, res) => {
      const known = req.url === "/v1/capabilities";
      res.writeHead(known ? 200 : 404, { "content-type": "application/json" }).end(known ? JSON.stringify(caps) : "{}");
    });
    server.listen(0, "127.0.0.1", () => done({ url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() }));
  });
/** The screen at its end, where nothing is left under its own button; `parts` are what the picture is of, all in sight. */
async function toEnd(app, parts) {
  await app.run(`(document.querySelectorAll('.ofl-main, .ofl-pane').forEach((e) => e.scrollTo({ top: e.scrollHeight })), true)`);
  await wait(300);
  const hid = await app.run(`(() => { const all = ${parts}; return all.length ? all.filter((e) => { const r = e.getBoundingClientRect(); return !e.contains(document.elementFromPoint(r.left + r.width / 2, r.bottom - 2)); }).map((e) => e.outerHTML.slice(0, 120)) : ['none there']; })()`);
  if (hid.length) throw new Error(`not in sight: ${hid.join(", ")}`);
}
/** The three moments of SHOT_ADDED=1. */
async function added({ app, load, pass, picture }, theme, at) {
  await load(theme);
  await pass(4200);
  const field = `document.querySelector('.ofl-cp input')`;
  for (let i = 0; i < 12 && !(await app.run(`document.activeElement === ${field}`)); i++)
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  if (!(await app.run(`${field}.matches(':focus-visible') && document.documentElement.dataset.kbd === '1'`))) throw new Error("Tab never came to the field");
  await wait(300);
  await pass(300);
  await picture(`added-focus-${at}`);
  // out of the guide: what it watches is watched afresh once the leased account is stood in (account-layer.mjs)
  await app.run(`(document.querySelector('.ofl-later').click(), true)`);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  const router = await routed();
  try {
    cmd(app.hub, "harness.add", { name: "antigravity", version: "latest" });
    if (!(await app.run(`__pill.the().send('pill_router.connect', { url: ${JSON.stringify(router.url)} }).answer.then((a) => a.ok !== false)`))) throw new Error("pill-router was not connected");
    await app.run(LAYER);
    await app.run(`(window.__shot.account('antigravity-broker', ${JSON.stringify(leasedAntigravity)}), window.__shot.auth.antigravity = { mode: 'account', account: 'antigravity-broker' }, window.__shot.tell())`);
    await app.run(`__film.openOnboarding('harnesses')`);
    const row = `document.querySelector('.ofl .onb-hr[data-harness="antigravity"]')`;
    await app.until(`!!${row}`, 15_000);
    await pass(2600);
    await app.run(`(${row}.classList.contains('open') || ${row}.querySelector('.onb-hb').click(), true)`);
    await app.until(`(() => { const b = [...${row}.querySelectorAll('.onb-hx button')].map((x) => x.textContent.trim()); return !!${row}.querySelector('.acx-acct [role=switch]') && b.includes('Use an API key') && b.includes('Use pill-router'); })()`, 15_000);
    await pass(900);
    await toEnd(app, `[...${row}.querySelectorAll('.onb-way')]`);
    await picture(`added-leased-${at}`);
  } finally {
    await app.run(`__pill.the().send('pill_router.disconnect', {}).answer.then(() => true)`).catch(() => {});
    router.close();
  }
  cmd(app.hub, "harness.remove", { harness: "antigravity" });
  await app.run(`(__film.openOnboarding('devices'), __film.sampleRelay(true), true)`);
  await app.until(`!!document.querySelector('.ofl .ofl-more .onb-lk')`, 15_000);
  await pass(2600);
  await app.run(`(document.querySelector('.ofl .ofl-more .onb-lk').click(), true)`);
  await app.until(`document.querySelector('.ofl .onb-relay .u-switch')?.getAttribute('aria-checked') === 'true'`, 15_000);
  await pass(900);
  await toEnd(app, `[document.querySelector('.ofl .onb-relay .u-switch')]`);
  await picture(`added-switch-${at}`);
  await app.run(`(__film.sampleRelay(false), true)`);
}

/** Only looked at: the three that are signed off are the first. */
if (process.argv[1]?.endsWith("onboarding-flow-shots.mjs")) {
  for (const device of Object.keys(DEVICES)) {
    const themes = ["dark", "light"].filter((t) => !only.length || only.includes(device) || only.includes(`${device}:${t}`));
    if (!themes.length) continue;
    const s = await studio(device);
    const { app, picture, pass } = s;
    try {
      for (const theme of themes) {
        const at = `${device}-${theme}`;
        const to = async (step) => (await app.run(`__film.openOnboarding('${step}')`), await wait(250), await pass(2600), await wait(150));
        await app.run(`localStorage.clear()`).catch(() => {});
        if (process.env.SHOT_ADDED) {
          await added(s, theme, at);
          console.log(`shots ${at}`);
          continue;
        }
        await s.load(theme);
        await pass(4200);
        await picture(`1-welcome-${at}`);
        await to("assistant");
        await picture(`2-name-${at}`);
        // its own Continue: the name is kept
        await app.run(`document.querySelector('.ofl-acts .onb-btn.pri').click()`);
        await app.until(`document.querySelector('.ofl-main').dataset.step === 'harnesses'`, 10_000);
        await wait(200);
        await pass(2600);
        await picture(`3-connect-${at}`);
        await app.run(`document.querySelector('.onb-hr .onb-add')?.click()`);
        await app.until(`!!document.querySelector('.onb-hr.open .acx-go')`, 15_000).catch((e) => console.error(String(e)));
        await pass(900);
        await picture(`3-connect-open-${at}`);
        // SHOT_SIGN_IN=1: the sign-in under way, and an API key instead, each called off again
        if (process.env.SHOT_SIGN_IN) {
          const say = (words) => app.run(`[...document.querySelectorAll('.onb-hr.open .onb-hx button')].find((b) => b.textContent.trim() === ${JSON.stringify(words)})?.click()`);
          for (const [words, there, what] of [["Sign in with Claude", ".acx-one :is(.stf, .acx-dev)", "signing"], ["Use an API key", ".acx-preset", "key"]]) {
            await say(words);
            await app.until(`!!document.querySelector('.onb-hr.open ${there}')`, 15_000).catch((e) => console.error(String(e)));
            await pass(900);
            await picture(`3-connect-${what}-${at}`);
            await say("Cancel");
            await app.until(`!!document.querySelector('.onb-hr.open .acx-one > .acx-go')`, 15_000).catch((e) => console.error(String(e)));
            await pass(300);
          }
          await app.run(`document.querySelector('.onb-hr[data-harness=codex] .onb-add')?.click()`);
          await app.until(`!!document.querySelector('.onb-hr[data-harness=codex].open .acx-go')`, 15_000).catch((e) => console.error(String(e)));
          await pass(900);
          await picture(`3-connect-codex-${at}`);
          // the same one button where an agent does the rest
          await to("agent");
          await app.until(`!!document.querySelector('.ofl-ck .acx-one > .acx-go')`, 10_000).catch((e) => console.error(String(e)));
          await pass(300);
          await picture(`6-agent-sign-in-${at}`);
          await to("harnesses");
          await app.run(`document.querySelector('.onb-hr[data-harness="claude-code"]:not(.open) .onb-hb')?.click()`);
          await app.until(`!!document.querySelector('.onb-hr[data-harness="claude-code"].open .acx-go')`, 15_000).catch((e) => console.error(String(e)));
          await pass(500);
        }
        await app.run(`__film.sampleSignIn('claude-code')`);
        await wait(200);
        await pass(1800);
        await picture(`3-connected-${at}`);
        await to("devices");
        await picture(`4-phone-${at}`);
        await app.run(`document.querySelector('.ofl-acts .onb-btn.pri')?.click()`);
        await wait(300);
        await app.run(`__film.sampleRelay(true)`);
        await app.until(`!!document.querySelector('.onb .pqr svg')`, 15_000).catch((e) => console.error(String(e)));
        await pass(1500);
        await picture(`4-phone-code-${at}`);
        await app.run(`__film.setSamplePaired({ id: 'sample', name: "Maya's iPhone", os: 'iOS 27' })`);
        await wait(200);
        await pass(2200);
        await picture(`4-phone-paired-${at}`);
        await to("ready");
        await picture(`5-ready-${at}`);
        await to("agent");
        await picture(`6-agent-${at}`);
        await app.run(`__film.setSamplePaired(null), __film.sampleRelay(false)`);
        for (const h of rows(app.hub, "harness").filter((x) => x.state !== "available")) cmd(app.hub, "harness.remove", { harness: h.name });
        cmd(app.hub, "workspace.set_connection", { relay: false });
        console.log(`shots ${at}`);
      }
    } catch (e) {
      console.error(`FAIL ${device}: ${e?.stack ?? e}`);
      process.exitCode = 1;
      await picture(`FAIL-${device}`).catch(() => {});
    } finally {
      await app.close();
    }
  }
}
