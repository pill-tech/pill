// The browser a Playwright-driven test runs in (sandbox-frames-browser.test.mjs, sidebar-pages-browser.test.mjs), as
// `npm test`'s browser lane has it and as a person asks for another engine:
//
//   - `PLAYWRIGHT_DIR=<folder with node_modules/playwright>`: that Playwright and its own browsers, `BROWSER` naming
//     which (chromium, the default; webkit for Safari, the PWA on iOS and iPadOS and the apps' WKWebView; firefox).
//     `BROWSER` is read only here: xdg-utils, Python's webbrowser, gh and VS Code terminals set it for their own ends;
//   - else, for Chromium, the headless Chrome `CHROME` names (as every other browser test in `npm test` runs on, from
//     `sh pill/client/sync/bench/chrome.sh`), driven by the app's own playwright-core (a devDependency, pinned to the
//     revision @anomaly/tear-browser uses; it downloads no browser of its own);
//   - else a `playwright` the test can import.
//
// Nothing found fails the test, never skips it: these are the only real-browser proofs of the sandbox frames' guards.

import { accessSync, constants, statSync } from "node:fs";
import { createRequire } from "node:module";
import { delimiter, join, resolve } from "node:path";
import { chromeAt } from "./browser.mjs";

const ENGINES = ["chromium", "webkit", "firefox"];

/**
 * The engine `env` asks for: `BROWSER` with `PLAYWRIGHT_DIR` (the only route to WebKit or Firefox), else chromium.
 * `BROWSER=webkit` or `firefox` without `PLAYWRIGHT_DIR` is said through `warn` (never thrown: xdg may set
 * `BROWSER=firefox`), so a run meant for WebKit is not read as one; any other `BROWSER` is someone else's, silently.
 */
export function browserFrom(env, warn = console.warn) {
  if (!env.PLAYWRIGHT_DIR) {
    const asked = (env.BROWSER ?? "").trim().toLowerCase();
    if (asked === "webkit" || asked === "firefox") warn(`BROWSER=${env.BROWSER} is ignored without PLAYWRIGHT_DIR: running Chromium`);
    return "chromium";
  }
  const browser = env.BROWSER || "chromium";
  if (!ENGINES.includes(browser)) throw new Error(`BROWSER (with PLAYWRIGHT_DIR) is ${ENGINES.join(", ")}, not ${browser}`);
  return browser;
}

export const BROWSER = browserFrom(process.env);

/**
 * `chrome` (`CHROME`) as a path Playwright can launch, checked by `chromeAt`: a name `chromeAt` found on `PATH` becomes
 * that file's absolute path, since Playwright looks for `executablePath` as given (from the current folder), never on PATH.
 */
export function chromeExecutable(chrome = process.env.CHROME) {
  const found = chromeAt(chrome);
  if (found.includes("/")) return resolve(found);
  for (const d of (process.env.PATH ?? "").split(delimiter)) {
    if (!d) continue;
    const path = resolve(join(d, found));
    try {
      if (statSync(path).isFile()) {
        accessSync(path, constants.X_OK);
        return path;
      }
    } catch {}
  }
  throw new Error(`CHROME=${chrome}: on PATH a moment ago, gone now`);
}

/**
 * Launches `BROWSER` headless, Chromium with these `flags` too; the caller closes it. `whole`: from `PLAYWRIGHT_DIR`, all
 * of Chromium and not its headless shell (`npx playwright install chromium` fetches both), for what the shell leaves out.
 */
export async function launchBrowser({ flags = [], whole = false } = {}) {
  const dir = process.env.PLAYWRIGHT_DIR;
  const chromium = BROWSER === "chromium" ? { args: ["--no-sandbox", ...flags] } : {};
  if (dir) return createRequire(join(resolve(dir), "package.json"))("playwright")[BROWSER].launch(whole && BROWSER === "chromium" ? { ...chromium, channel: "chromium" } : chromium);
  if (process.env.CHROME) {
    const executablePath = chromeExecutable(process.env.CHROME);
    const { chromium: pw } = await import("playwright-core");
    return pw.launch({ ...chromium, executablePath });
  }
  let pw;
  try {
    pw = await import("playwright");
  } catch {
    throw new Error("no browser for this test: set CHROME to a headless Chrome (`sh pill/client/sync/bench/chrome.sh` prints one) or PLAYWRIGHT_DIR to a folder where `npm i playwright` ran (with BROWSER=webkit or firefox for those engines)");
  }
  return pw.chromium.launch(chromium);
}
