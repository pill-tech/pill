// Pictures of the desktop app's update waiting for its restart, on every surface that says it (UI Quality Gate, layers 1
// and 3): the running app on a real hub that hears it from the app's control server (stood in for, `desktop-app.mjs`),
// as a browser, a tablet and a phone show it; and as the desktop app itself does, its shell stood in for in the page.
// Desktop 1440x900 with a mouse, tablet 834x1194 and phone 390x844 with a finger, Dark and Light. Not a test; it exits 1
// when a picture is missing.
//
//   CHROME=… node test/desktop-pending-restart-shots.mjs <folder> [view[,view]]

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { desktopApp, onItsHub } from "./desktop-app.mjs";
import { MODES, VIEWS } from "./settings-phone-section-actions-world.mjs";

const out = resolve(process.argv[2] ?? "desktop-pending-restart-shots");
const only = (process.argv[3] ?? Object.keys(VIEWS).join()).split(",");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const THEME = "pill.theme"; // src/theme.ts
const COARSE = ["hover:none", "pointer:coarse", "any-hover:none", "any-pointer:coarse"];
const FINE = ["hover:hover", "pointer:fine", "any-hover:hover", "any-pointer:fine"];
const media = (list) => list.map((x) => ({ name: x.split(":")[0], value: x.split(":")[1] }));

/** The desktop app's own shell, saying `state` (`shell/desktopUpdater.ts`, `__PILL_TEST_UPDATER__`). */
const SHELL = (state) => `(() => {
  if (window.top !== window) return;
  const s = { current_version: '1.0.2', channel: 'stable', channel_pinned: false, install_mode: 'self_update', phase: 'ready', version: '1.0.3', published_at: Math.floor(Date.now() / 1000) - 7200, notes: null, bytes_done: null, bytes_total: 490000000, checked_at: Math.floor(Date.now() / 1000) - 60, error_code: null, restart_at: null, ...${J(state)} };
  if (s.restart_at) s.restart_at = Date.now() + s.restart_at;
  const say = () => Promise.resolve({ ...s });
  window.__PILL_TEST_UPDATER__ = { version: 1, getState: say, checkNow: say, download: say, cancel: say, restartToUpdate: say, cancelRestart: say, setChannel: say, onState: () => () => {} };
})();`;

const failed = [];
async function frame(app, view, mode, state = null) {
  const { width, height, finger } = VIEWS[view];
  if (app.shell) await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: app.shell });
  app.shell = state && (await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SHELL(state) })).identifier;
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: media(finger ? COARSE : FINE) });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: view === "phone" });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.the()?.status?.caughtUp && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}

const TOAST = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].some((c) => c.textContent.includes('1.0.3 ready'))`;
const go = (hash, there) => async (app) => (await app.run(`(location.hash = ${J(hash)}, true)`), await app.until(there, 15_000));
const home = (app) => app.run(`(__pill.go({ project: null, screen: { kind: 'none' } }), true)`);
const THEIRS = `document.querySelector('.us-page section[data-desktop-remote]')`;
const OWN = `document.querySelector('.us-page section[data-desktop]')`;
const shown = (within, words) => `[...(${within})?.querySelectorAll('button') ?? []].find((b) => b.checkVisibility() && b.textContent.trim() === ${J(words)})`;
/** The toast waved away, as a person does before they look on: what every other place still says is what is pictured. */
const waved = async (app) => {
  await app.until(TOAST, 15_000);
  await app.run(`document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-x').click()`);
  await app.until(`!${TOAST}`, 5_000);
};
/** What says it, brought into view. */
const inView = (app, row) => app.run(`[...document.querySelectorAll(${J(row)})].filter((r) => r.checkVisibility()).find((r) => /Pending restart/.test(r.textContent)).scrollIntoView({ block: 'center' })`);
const SAID = `/1\\.0\\.3 · Pending restart/.test(document.querySelector('.us-page')?.textContent ?? '')`;
const CONFIRM = `document.querySelector('.pcf')`;

/** Each surface: how it is opened, on which views, and the desktop app's word it is drawn from. */
const REMOTE = [
  ["home-toast", async (app) => (await home(app), await app.until(TOAST, 15_000))],
  ["health", async (app, view) => {
    await home(app);
    await waved(app);
    if (view === "phone") {
      await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 10_000);
      await app.run(`document.querySelector('.u-dock-b[data-tab=more]').click()`);
      await app.until(`!!document.querySelector('.u-more .u-more-health')`, 5_000);
      await settled(app);
      await keep(app, `remote-more-sheet-${view}-${app.mode}`);
      await app.run(`document.querySelector('.u-more .u-more-health').click()`);
    } else {
      if (!(await app.run(`!!document.querySelector('.sft .hm')?.checkVisibility()`))) await app.run(`document.querySelector('[aria-label*="idebar"]')?.click()`);
      await app.until(`!!document.querySelector('.sft .hm')?.checkVisibility()`, 5_000);
      await app.run(`document.querySelector('.sft .hm').click()`);
    }
    await app.until(`!!document.querySelector('.hp [data-desktop-update] button')`, 10_000);
  }],
  ["settings-list", async (app, view) => {
    await home(app);
    await waved(app);
    // A phone's list says it in the row; beside a page, the row ends in the count alone.
    await go("#/settings", view === "phone" ? SAID : `!!document.querySelector('.us-side [data-calm] > .us-side-n')`)(app);
    if (view === "phone") await inView(app, ".us-page .us-row");
  }],
  ["places", async (app) => (await home(app), await waved(app), await go("#/settings/places", SAID)(app), await inView(app, ".us-page .us-row"))],
  ["places-hub", async (app) => (await home(app), await waved(app), await go("#/settings/places/hub", SAID)(app), await inView(app, ".us-page .us-row"))],
  ["updates-ready", go("#/settings/updates", `!!${shown(THEIRS, "Restart to update")}`)],
  ["updates-notes-open", async (app) => (await go("#/settings/updates", `!!${THEIRS}?.querySelector('details[data-notes]')`)(app), await app.run(`${THEIRS}.querySelector('summary').click()`))],
  ["updates-confirm", async (app) => (await go("#/settings/updates", `!!${shown(THEIRS, "Restart to update")}`)(app), await app.run(`${shown(THEIRS, "Restart to update")}.click()`), await app.until(`!!${CONFIRM}`, 5_000))],
];
const COUNTS = `!!document.querySelector('.u-sheet.dcd [data-seconds]')?.checkVisibility()`;
const counts = async (app) => app.until(COUNTS, 15_000);
const escape = async (app) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
};
/** The countdown's window and then its toast put away, the update's section `within` left to say it. */
const alone = async (app, within) => {
  const toast = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => c.textContent.includes('Restarting to install'))`;
  await escape(app);
  await app.until(`!!${toast}`, 5_000);
  await app.run(`${toast}.querySelector('.u-toast-x').click()`);
  await app.until(`!${toast} && !!${shown(within, "Cancel")}`, 5_000);
};
/** One that counts down, or waits to be taken: the app's word moved for the picture alone. */
const MOVED = [
  ["updates-available", { phase: "available" }, "available"],
  ["updates-downloading", { phase: "downloading", downloaded_bytes: 206_000_000 }, "downloading"],
  ["updates-settling", { can_restart: false, unproven: true }, "ready"],
  ["updates-error", { phase: "error", fault: "verify_failed" }, "error"],
];
const LOCAL = [
  ["home-toast", REMOTE[0][1]],
  ["updates-ready", go("#/settings/updates", `!!${shown(OWN, "Restart to update")}`)],
  ["updates-confirm", async (app) => (await go("#/settings/updates", `!!${shown(OWN, "Restart to update")}`)(app), await app.run(`${shown(OWN, "Restart to update")}.click()`), await app.until(`!!${CONFIRM}`, 5_000))],
];

const settled = (app) => app.run(`new Promise((done) => setTimeout(() => done(true), 700))`);
const keep = async (app, name) => (await app.shot(join(out, `${name}.png`)), console.log(`shot: ${name}`));
async function take(app, name, view, open) {
  try {
    await open(app, view);
    await settled(app);
    await keep(app, name);
  } catch (err) {
    failed.push(name);
    console.error(`missing: ${name}: ${err?.message ?? err}`);
    await app.shot(join(out, `FAILED-${name}.png`)).catch(() => {});
  }
}

// A hub and a browser for each view, side by side: the last picture of each ends its hub's lines.
await Promise.all(
  only.map(async (view) => {
    const desktop = await desktopApp();
    let app;
    try {
      app = await onItsHub(desktop, () => openApp({ width: VIEWS[view].width, height: VIEWS[view].height }));
      // The seed's one machine that never comes back would be all that Health and its marks have to say.
      for (const n of rows(app.hub, "node").filter((n) => n.name === "Home server" && !n.revoked)) cmd(app.hub, "node.revoke", { node: n.id });
      for (const [mode, data] of Object.entries(MODES)) {
        app.mode = mode;
        for (const [name, open] of REMOTE) {
          await frame(app, view, data);
          await take(app, `remote-${name}-${view}-${mode}`, view, open);
        }
        for (const [name, says, phase] of MOVED) {
          desktop.move(says);
          await frame(app, view, data);
          await take(app, `remote-${name}-${view}-${mode}`, view, go("#/settings/updates", `${THEIRS}?.dataset.desktopRemote === ${J(phase)}${says.unproven ? ` && /Settling/.test(${THEIRS}.textContent)` : ""}`));
        }
        desktop.move({ phase: "available" });
        await frame(app, view, data);
        await take(app, `remote-updates-available-confirm-${view}-${mode}`, view, async () => (await go("#/settings/updates", `!!${shown(THEIRS, "Update")}`)(app), await app.run(`${shown(THEIRS, "Update")}.click()`), await app.until(`!!${CONFIRM}`, 5_000)));
        // Counting down: over Home, over Updates, and put away to its toast.
        const soon = () => desktop.move({ restart_at: Date.now() + 30_000 });
        for (const [name, open] of [
          ["countdown", async (app) => (await home(app), soon(), await counts(app))],
          // Its window and its toast put away: what is left to call it off with is the page's own.
          ["countdown-updates", async (app) => {
            await go("#/settings/updates", `!!${THEIRS}`)(app);
            soon();
            await counts(app);
            await alone(app, THEIRS);
          }],
          ["countdown-put-away", async (app) => {
            await home(app);
            soon();
            await counts(app);
            await escape(app);
            await app.until(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].some((c) => /restarts in/.test(c.textContent))`, 5_000);
          }],
        ]) {
          desktop.move({ phase: "available" });
          await frame(app, view, data);
          await take(app, `remote-${name}-${view}-${mode}`, view, open);
        }
        desktop.move({});
        // The desktop app is a desktop's.
        for (const [name, open] of view === "desktop" ? LOCAL : []) {
          await frame(app, view, data, {});
          await take(app, `desktop-app-${name}-${view}-${mode}`, view, open);
        }
        if (view === "desktop") {
          await frame(app, view, data, { restart_at: 30_000 });
          await take(app, `desktop-app-countdown-${view}-${mode}`, view, async (app) => (await home(app), await counts(app)));
          await frame(app, view, data, { restart_at: 30_000 });
          await take(app, `desktop-app-countdown-updates-${view}-${mode}`, view, async (app) => (await go("#/settings/updates", `!!${OWN}`)(app), await counts(app), await alone(app, OWN)));
          await frame(app, view, data, { phase: "available" });
          await take(app, `desktop-app-updates-available-${view}-${mode}`, view, go("#/settings/updates", `!!${shown(OWN, "Update")}`));
        }
        // Last of all, once for the two: the hub says goodbye for good.
        if (mode === Object.keys(MODES).at(-1)) {
          await frame(app, view, data);
          await take(app, `remote-updating-hub-${view}-${mode}`, view, async () => (await home(app), desktop.move({ phase: "restarting" }), await app.until(`!!document.querySelector('.uph[data-updating]') && !${TOAST}`, 10_000)));
          // No page loads from a hub that has gone: the other theme is taken as from another window of the app.
          await take(app, `remote-updating-hub-${view}-dark`, view, async () => (await app.run(`(window.dispatchEvent(new StorageEvent('storage', { key: ${J(THEME)}, newValue: 'dark', storageArea: localStorage })), true)`), await app.until(`document.documentElement.dataset.mode === ${J(MODES.dark)}`, 5_000)));
        }
      }
    } catch (err) {
      failed.push(view);
      console.error(`${view}: ${err?.stack ?? err}`);
    } finally {
      await app?.close();
      desktop.close();
    }
  }),
);
if (failed.length) {
  console.error(`missing: ${failed.join(", ")}`);
  process.exit(1);
}
