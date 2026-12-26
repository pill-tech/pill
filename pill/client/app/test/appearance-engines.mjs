// The checks of appearance-probes.mjs in Playwright's WebKit (the engine of Safari, the iOS app and the Mac app's web view)
// and Chromium, over the demo's hub:
//
//   PLAYWRIGHT=playwright node test/appearance-engines.mjs [webkit|chromium …] [--dist <built app>]
//
// Each with a mouse in Dark and as an iPad (a finger) in Light. Exits 1 when a check fails, 2 when it could not run.

import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { demoEnv, ephemeralTmpdir, parseAppPort } from "./browser.mjs";
import { CHECKS, WATCH } from "./appearance-probes.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const at = args.indexOf("--dist");
const dist = at >= 0 ? args.splice(at, 2)[1] : "";
const engines = args.length ? args : ["webkit", "chromium"];
const playwright = await import(process.env.PLAYWRIGHT || "playwright");
const tmp = ephemeralTmpdir();
const dir = mkdtempSync(join(tmp, "pill-looks-"));
const demo = spawn(process.execPath, [resolve(HERE, "../demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0", ...(dist ? ["--dist", resolve(dist)] : [])], { env: { ...(demoEnv(tmp) ?? process.env), PILL_DEMO_HUB_ENV: JSON.stringify({ PILL_HUB_FEATURES: "appearance_customization" }) }, stdio: ["ignore", "pipe", "pipe"] });
let log = "";
demo.stderr.on("data", (d) => (log += d));
let code = 0;
try {
  const port = await new Promise((res, rej) => {
    let said = "";
    demo.stdout.on("data", (d) => ((said += d), parseAppPort(said) && res(parseAppPort(said))));
    demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
    setTimeout(() => rej(new Error(`the demo said no port in 60s: ${log.slice(-2000)}`)), 60_000);
  });
  // One engine at a time: they are the same member on the same hub, and what one chooses the other would draw.
  for (const engine of engines) {
    const browser = await playwright[engine].launch();
    try {
      for (const [touch, theme] of [[false, "dark"], [true, "light"]]) {
        const ctx = await browser.newContext({ viewport: touch ? { width: 834, height: 1194 } : { width: 1440, height: 900 }, deviceScaleFactor: 2, hasTouch: touch, isMobile: touch, reducedMotion: "no-preference" });
        await ctx.addInitScript(`try { localStorage.setItem('pill.theme', '${theme}') } catch {}\n${WATCH}`);
        const page = await ctx.newPage();
        const ready = () => page.waitForFunction(`typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true && !!document.querySelector('.scr.pd .col')`, null, { timeout: 40_000, polling: 100 });
        await page.goto(`http://127.0.0.1:${port}/`);
        await ready();
        const driver = { touch: touch && (await page.evaluate("matchMedia('(pointer: coarse)').matches")), run: (e) => page.evaluate(e), until: (e, ms) => page.waitForFunction(e, null, { timeout: ms }), reduce: (on) => page.emulateMedia({ reducedMotion: on ? "reduce" : "no-preference" }), reload: async () => (await page.reload(), await ready()) };
        for (const c of CHECKS) {
          const who = `${engine} ${browser.version()} ${touch ? "iPad" : "desktop"} ${theme}`;
          try {
            await c.run(driver);
            console.log(`ok   ${who}: ${c.name}`);
          } catch (e) {
            code = 1;
            console.log(`FAIL ${who}: ${c.name}\n     ${String(e.message ?? e).replaceAll("\n", "\n     ").slice(0, 1800)}`);
          }
        }
        await ctx.close();
      }
    } finally {
      await browser.close();
    }
  }
} catch (e) {
  console.error(e.stack || e);
  code = 2;
} finally {
  demo.kill("SIGTERM");
  await new Promise((r) => setTimeout(r, 1000));
  rmSync(dir, { recursive: true, force: true });
}
process.exit(code);
