// Pictures of Settings → Integrations for the UI quality gate (engineering/ui-quality-gate), in the real app against its own
// hub: desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (a finger), each in Ink (dark) and Paper (light), and
// a sheet for each group and size (integrations-browser-minors-shots.mjs, integrations-detail-followups-shots.mjs).
//
// A picture is named `<n>-<group>-<state>`; `shot` holds it to what it should show and says where it does not.
// SHOTS_VIEWS=desktop,tablet,phone and SHOTS_ONLY=1,4 (the groups) draw some alone.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { DIALOGS, HELD, J, MAC_OS, hold, nodeCalled, see, sleep, until } from "./integrations-browser-minors-lib.mjs";

const asked = (env, of) => !process.env[env] || process.env[env].split(",").includes(of);
const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]].filter(([v]) => asked("SHOTS_VIEWS", v));
const MODES = [["ink", "dark"], ["paper", "light"]];
/** In the page: a section's words, the page's, the top dialog's and the toasts'. */
export const SEC = (n) => `(document.querySelector('section[data-sec-name="${n}"]')?.innerText ?? '')`;
export const PAGE = `(document.querySelector('.us-page')?.innerText ?? '')`;
export const DIALOG = `([...document.querySelectorAll('${DIALOGS}')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? '')`;
export const TOASTS = `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((c) => c.innerText).join(' ').replace(/\\s+/g, ' ')`;

/** A folder of pictures: `scene` draws a group, `shot` takes one, `finish` puts them on sheets and says how it went. */
export function gallery(out) {
  mkdirSync(join(out, "sheets"), { recursive: true });
  const taken = [];
  const missed = [];

  async function shot(app, name, tag, ready, middle = "") {
    const file = `${name}-${tag}.png`;
    try {
      await app.until(ready, 15_000);
    } catch {
      missed.push(`${file}: not as asked; it said ${J(await app.run(`(${DIALOG} || document.querySelector('.main')?.innerText || '').slice(0, 500)`))}`);
    }
    if (middle) await see(app, middle);
    await sleep(700);
    if (await app.run(`document.scrollingElement.scrollWidth > innerWidth`)) missed.push(`${file}: runs sideways`);
    await app.shot(join(out, file));
    taken.push(file);
  }

  /** One workspace a group is seeded in, drawn in both modes at every view. */
  async function scene(group, { also = "", seed = () => {}, script = () => "", draw }) {
    if (!asked("SHOTS_ONLY", group)) return;
    for (const [view, width, height, finger] of VIEWS) {
      let app;
      try {
        app = await openApp({ width, height, hover: !finger, plugins: true, studioOs: MAC_OS, ...(also ? { alsoNode: also } : {}) });
        if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        const studio = await until(() => nodeCalled(app.hub, "Studio server"));
        const second = also ? await until(() => nodeCalled(app.hub, also.split("|")[0])) : undefined;
        const seeded = await seed(app, studio, second);
        const more = script(seeded, app);
        if (more) await app.send("Page.addScriptToEvaluateOnNewDocument", { source: more });
        await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HELD });
        await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: studio.id, poll: { kind: "pair_status", helper_installed: true, daemon_running: true, browsers: [], detected_browsers: ["chrome", "dia"] } }) });
        for (const [mode, word] of MODES) {
          const load = async ({ held = "", stay = false } = {}) => {
            if (held) await hold(app, held);
            await app.run(`(sessionStorage.setItem("__toastsStay", ${J(stay ? "1" : "")}), true)`);
            await app.send("Page.navigate", { url: "about:blank" });
            await sleep(300);
            await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
            await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
            await sleep(400);
          };
          const tag = `${view}-${word}`;
          await draw({ app, tag, studio, second, seeded, load }).catch((e) => missed.push(`${group} ${tag}: ${String(e.message ?? e).slice(0, 400)}`));
        }
      } catch (e) {
        missed.push(`${group} ${view}: ${String(e.message ?? e).slice(0, 400)}`);
      } finally {
        await app?.close();
      }
    }
  }

  /** A sheet for each group and size, every state in Dark and Light side by side, drawn by a Chrome of its own. */
  async function sheets() {
    const groups = new Map();
    for (const f of taken) {
      const [, n, group, state, view, word] = /^(\d)-([a-z]+)-(.+)-(desktop|tablet|phone)-(dark|light)\.png$/.exec(f);
      const key = `${n}-${group}-${view}`;
      if (!groups.has(key)) groups.set(key, { view, states: new Map() });
      const at = groups.get(key).states;
      at.set(state, { ...at.get(state), [word]: f });
    }
    const app = await openApp({ width: 1600, height: 1000, bare: true, scale: 1 });
    try {
      const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank" });
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
      await app.cdp("Page.enable", {}, sessionId);
      for (const [key, { view, states }] of groups) {
        const col = { desktop: 960, tablet: 560, phone: 390 }[view];
        const across = { desktop: 1, tablet: 1, phone: 2 }[view];
        const width = 48 + across * (2 * col + 12) + (across - 1) * 28;
        const img = (f) => (f ? `<img src="data:image/png;base64,${readFileSync(join(out, f)).toString("base64")}" style="width:${col}px;display:block">` : `<div style="width:${col}px;height:200px;color:#f88">missing</div>`);
        const cells = [...states].map(([state, v]) => `<figure style="margin:0;display:grid;gap:8px"><figcaption style="font:600 16px system-ui;color:#ddd">${state}</figcaption><div style="display:flex;gap:12px;align-items:start">${img(v.dark)}${img(v.light)}</div></figure>`);
        const html = `<!doctype html><body style="margin:0;padding:24px;background:#26272a"><h1 style="font:700 20px system-ui;color:#fff;margin:0 0 20px">${key}</h1><div style="display:grid;grid-template-columns:repeat(${across},max-content);gap:28px">${cells.join("")}</div></body>`;
        const { frameTree } = await app.cdp("Page.getFrameTree", {}, sessionId);
        await app.cdp("Emulation.setDeviceMetricsOverride", { width, height: 1000, deviceScaleFactor: 1, mobile: false }, sessionId);
        await app.cdp("Page.setDocumentContent", { frameId: frameTree.frame.id, html }, sessionId);
        await sleep(900);
        const { cssContentSize } = await app.cdp("Page.getLayoutMetrics", {}, sessionId);
        const pic = await app.cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width, height: Math.ceil(cssContentSize.height), scale: 1 } }, sessionId);
        writeFileSync(join(out, "sheets", `${key}.png`), Buffer.from(pic.data, "base64"));
      }
      console.log(`sheets: ${groups.size}`);
    } finally {
      await app.close();
    }
  }
  /** The sheets drawn, and what was missed said: the process then exits 1. */
  async function finish() {
    await sheets().catch((e) => missed.push(`sheets: ${String(e.message ?? e).slice(0, 300)}`));
    writeFileSync(join(out, "notes.json"), J({ taken, missed }, null, 2));
    console.log(`shots: ${taken.length} taken, ${missed.length} not as asked`);
    for (const m of missed) console.log(`  ${m}`);
    process.exitCode = missed.length ? 1 : 0;
  }

  return { scene, shot, missed, finish };
}
