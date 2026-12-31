// The checks of appearance-settings-probes.mjs in Playwright's WebKit (the engine of Safari, the iOS app and the Mac app's
// web view) and Chromium, over the demo's hub, one engine after the other as they are one member's:
//
//   PLAYWRIGHT=playwright node test/appearance-settings-engines.mjs [webkit|chromium …] [--frame desktop|iPad|phone] [--shots <folder>]
//
// Each with a mouse in Dark, as an iPad and a phone (a finger) in Light, and on an Android phone's 2.625x screen in Dark.
// Exits 1 when a check fails, 2 when it could not run.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { demoEnv, ephemeralTmpdir, parseAppPort } from "./browser.mjs";
import { CHECKS, FRACTION } from "./appearance-settings-probes.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const at = args.indexOf("--shots");
const shots = at >= 0 ? resolve(args.splice(at, 2)[1]) : "";
if (shots) mkdirSync(shots, { recursive: true });
const only = args.indexOf("--frame");
const frame1 = only >= 0 ? args.splice(only, 2)[1] : "";
const engines = args.length ? args : ["webkit", "chromium"];
const playwright = await import(process.env.PLAYWRIGHT || "playwright");
/** What WebKit's console says of a request a reload cut off, which Playwright hands on as an error of the page, less its
 *  start. Nothing was thrown, and nothing in the page can keep it from being said. This file alone, so any other counts. */
const CUT_OFF = /^\/127\.0\.0\.1:\d+\/whats-new\.json due to access control checks\.?$/;
const tmp = ephemeralTmpdir();
let code = 0;
const FRAMES = [
  { frame: "desktop", width: 1440, height: 900, touch: false, theme: "dark" },
  { frame: "iPad", width: 834, height: 1194, touch: true, theme: "light" },
  { frame: "phone", width: FRACTION.width, height: FRACTION.height, scale: FRACTION.scale, touch: true, theme: "dark", checks: [FRACTION.check] },
].filter((f) => !frame1 || f.frame === frame1);
if (!FRAMES.length) throw new Error(`no frame ${frame1}`);
for (const engine of engines) {
  const dir = mkdtempSync(join(tmp, "pill-looks-"));
  const demo = spawn(process.execPath, [resolve(HERE, "../demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0"], { env: { ...(demoEnv(tmp) ?? process.env), PILL_DEMO_HUB_ENV: JSON.stringify({ PILL_HUB_FEATURES: "appearance_customization" }) }, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  let browser = null;
  try {
    const port = await new Promise((res, rej) => {
      let said = "";
      demo.stdout.on("data", (d) => ((said += d), parseAppPort(said) && res(parseAppPort(said))));
      demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
      setTimeout(() => rej(new Error(`the demo said no port in 60s: ${log.slice(-2000)}`)), 60_000);
    });
    browser = await playwright[engine].launch();
    for (const { frame, width, height, scale = 2, touch, theme, checks = CHECKS } of FRAMES) {
      const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, hasTouch: touch, isMobile: touch, reducedMotion: "reduce" });
      await ctx.addInitScript(`globalThis.__PILL_TEST__ = true; try { localStorage.setItem('pill.theme', '${theme}') } catch {}`);
      const page = await ctx.newPage();
      const thrown = [];
      page.on("pageerror", (e) => {
        const said = String(e.message ?? e);
        if (engine === "webkit" && CUT_OFF.test(said)) console.log(`     (a reload cut a request off: ${said})`);
        else thrown.push(said);
      });
      const ready = () => page.waitForFunction("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", null, { timeout: 40_000, polling: 100 });
      await page.goto(`http://127.0.0.1:${port}/`);
      await ready();
      const who = `${engine} ${browser.version()} ${frame} ${theme}`;
      const app = {
        name: who,
        hub: join(dir, "hub"),
        touch,
        run: (e) => page.evaluate(e),
        until: (e, ms) => page.waitForFunction(e, null, { timeout: ms, polling: 50 }).then((h) => h.jsonValue()),
        size: (w, h) => page.setViewportSize({ width: w, height: h }),
        tab: (back) => page.keyboard.press(back ? "Shift+Tab" : "Tab"),
        // WebKit's Tab stops at no color well but on iOS.
        skips: engine === "webkit" ? "input[type=color]" : undefined,
        reload: async (whole = true) => {
          await page.reload();
          if (whole) await ready();
        },
        shot: shots ? (name) => page.screenshot({ path: join(shots, `${engine}-${name}.png`) }) : undefined,
      };
      for (const c of checks) {
        try {
          await c.run(app);
          if (thrown.length) throw new Error(`the page threw: ${thrown.splice(0).join(" | ")}`);
          console.log(`ok   ${who}: ${c.name}`);
        } catch (e) {
          code = 1;
          console.log(`FAIL ${who}: ${c.name}\n     ${String(e.message ?? e).replaceAll("\n", "\n     ").slice(0, 2400)}`);
          thrown.length = 0;
          await page.evaluate("(localStorage.removeItem('pill.appearance.drafts'), fetch('/__demo/hub-away', { method: 'POST', body: '{}' }).then(() => __pillAppearance.changeAppearance({ theme: null, accent: null, code_wrap: null, custom_themes: null })))").catch(() => {});
          await page.reload().then(ready).catch(() => {});
        }
      }
      await ctx.close();
    }
  } catch (e) {
    console.error(e.stack || e);
    code = 2;
  } finally {
    await browser?.close().catch(() => {});
    demo.kill("SIGTERM");
    await new Promise((r) => setTimeout(r, 1000));
    rmSync(dir, { recursive: true, force: true });
  }
}
process.exit(code);
