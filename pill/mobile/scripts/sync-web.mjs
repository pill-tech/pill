#!/usr/bin/env node
// Puts the web client into the apps: checks `../client/app/dist` is a whole, self-contained build, runs
// `cap sync` (which copies it into `ios/App/App/public` and `android/app/src/main/assets/public`, with the config
// beside it), then checks what Capacitor wrote: bundled assets only, no remote `server.url`. The iOS app also gets the
// root its in-app UI updates are signed under, the stable channel's unless PILL_OTA_CHANNEL=redpill (Android's comes
// from Gradle).
//
//   node scripts/sync-web.mjs            both apps
//   node scripts/sync-web.mjs ios        one
//
// It never builds the web client itself: `npm run build` in pill/client/app does, on the build sandbox.

import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const MOBILE = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const DIST = resolve(MOBILE, "../client/app/dist");
export const APP_ID = "dev.pill.app";

/** Where `cap sync` writes each app's copy of the config. */
export const GENERATED = {
  ios: resolve(MOBILE, "ios/App/App/capacitor.config.json"),
  android: resolve(MOBILE, "android/app/src/main/assets/capacitor.config.json"),
};

/** Each channel's root, and where the iOS app carries the one it trusts (ios/project.yml). */
export const OTA_ROOTS = {
  stable: resolve(MOBILE, "../crates/release/keys/root.json"),
  redpill: resolve(MOBILE, "../crates/release/keys/redpill-root.json"),
};
const IOS_OTA_ROOT = resolve(MOBILE, "ios/App/App/pill-ota-root.json");

// The start of a tag, one attribute of it (its name, then its value quoted either way or not at all), and an address
// that is a plain path of the app's own: pack-web-ui.py's TAG, ATTRIBUTE and OWN_PATH, letter for letter, read by the
// same few lines (pill/scripts/tests/pack-web-ui.sh holds the two alike). Spaces are HTML's own five.
const TAG = /<([a-zA-Z][^\t\n\f\r />]*)/;
const ATTRIBUTE = /[\t\n\f\r /]*(=?[^\t\n\f\r />=]*)(?:[\t\n\f\r ]*=[\t\n\f\r ]*(?:"([^"]*)"|'([^']*)'|([^\t\n\f\r >]*)))?/;
const OWN_PATH = /(?:\.{0,2}\/)?[A-Za-z0-9._@~+-]+(?:\/[A-Za-z0-9._@~+-]+)*/;

/**
 * Why a page may run code or styles that are not the app's own files, in words; null when it cannot. App Review (2.5.2)
 * and the bundled-only rule both refuse one.
 *
 * Every `<` before a letter is read as a tag, in a comment or a script's text too: each tag a browser sees is among
 * them, whatever it makes of the rest. And an address is taken only as a plain path, so none needs decoding as a browser
 * would (entities, backslashes, spaces, a scheme).
 */
export function foreignCode(html) {
  const attribute = new RegExp(ATTRIBUTE, "y");
  const ownPath = new RegExp(`^(?:${OWN_PATH.source})$`);
  for (const found of html.matchAll(new RegExp(TAG, "g"))) {
    const tag = found[1].toLowerCase();
    let at = found.index + found[0].length;
    let own = false;
    if (["base", "iframe", "frame", "object", "embed"].includes(tag)) return `holds a <${tag}>`;
    while (at < html.length && html[at] !== ">") {
      attribute.lastIndex = at;
      const read = attribute.exec(html);
      at = attribute.lastIndex;
      const name = read[1].toLowerCase();
      const value = read[2] ?? read[3] ?? read[4] ?? "";
      if (name.startsWith("on")) return `holds a handler (${name}) of its own`;
      if ((tag === "script" && ["src", "href", "xlink:href"].includes(name)) || (tag === "link" && name === "href")) {
        if (!ownPath.test(value)) return `loads ${JSON.stringify(value)}, which may be from another origin`;
        own = true;
      }
    }
    if (tag === "script" && !own) return "holds a script of its own, which may load one from another origin";
  }
  return null;
}

/** What is wrong with a web build folder, in words; empty when it may be bundled. */
export function webBuildProblems(dist) {
  if (!existsSync(dist)) return [`no web build at ${dist}: run \`npm run build\` in pill/client/app first`];
  const index = join(dist, "index.html");
  if (!existsSync(index)) return [`${dist} has no index.html`];
  const problems = [];
  let html;
  try {
    html = new TextDecoder("utf-8", { fatal: true }).decode(readFileSync(index));
  } catch {
    // A browser takes a UTF-16 page as one, whose tags would not be read here.
    return ["index.html is not UTF-8"];
  }
  const foreign = foreignCode(html);
  if (foreign) problems.push(`index.html ${foreign}: the app bundles everything`);
  if (!/<script\b[^>]*type=["']module["'][^>]*src=["']\/?assets\//i.test(html)) problems.push("index.html names no bundled module script under assets/");
  const assets = join(dist, "assets");
  if (!existsSync(assets) || readdirSync(assets).length === 0) problems.push("dist/assets is empty");
  return problems;
}

/** What is wrong with the config `cap sync` wrote for an app, in words; empty when it is bundled-only. */
export function configProblems(text) {
  let config;
  try {
    config = JSON.parse(text);
  } catch {
    return ["the generated capacitor.config.json is not JSON"];
  }
  const problems = [];
  if (config.appId !== APP_ID) problems.push(`appId is ${JSON.stringify(config.appId)}, not ${APP_ID}`);
  if (config.server?.url) problems.push("server.url is set: the app must load its bundled web client, never a remote one");
  if (config.server?.cleartext) problems.push("server.cleartext is set");
  if (config.android?.allowMixedContent) problems.push("android.allowMixedContent is set");
  // Capacitor logs every plugin call with its arguments (vault values among them) unless told not to.
  if (config.loggingBehavior !== "none") problems.push(`loggingBehavior is ${JSON.stringify(config.loggingBehavior)}, not "none"`);
  for (const p of ["ios", "android"]) {
    if (config[p]?.webContentsDebuggingEnabled !== false) problems.push(`${p}.webContentsDebuggingEnabled is not false`);
  }
  for (const [name, plugin] of Object.entries(config.plugins ?? {})) {
    if (/update|live|ota|deploy/i.test(name)) problems.push(`plugin ${name} looks like an in-app update: Pill's own is the only one`);
    if (plugin && typeof plugin === "object" && "url" in plugin) problems.push(`plugin ${name} names a url`);
  }
  return problems;
}

function fail(problems) {
  for (const p of problems) console.error(`sync-web: ${p}`);
  process.exit(1);
}

function main(args) {
  const platforms = args.length ? args : ["ios", "android"];
  for (const p of platforms) if (!(p in GENERATED)) fail([`unknown platform ${p}: ios or android`]);
  const problems = webBuildProblems(DIST);
  if (problems.length) fail(problems);
  const channel = process.env.PILL_OTA_CHANNEL || "stable";
  if (!Object.hasOwn(OTA_ROOTS, channel)) fail([`PILL_OTA_CHANNEL is stable or redpill, not ${channel}`]);
  const cap = resolve(MOBILE, "node_modules/.bin/cap");
  if (!existsSync(cap)) fail(["no Capacitor CLI: run `npm ci` in pill/mobile first"]);
  for (const p of platforms) {
    const run = spawnSync(cap, ["sync", p], { cwd: MOBILE, stdio: "inherit" });
    if (run.status !== 0) fail([`cap sync ${p} failed (exit ${run.status})`]);
    if (!existsSync(GENERATED[p])) fail([`cap sync ${p} wrote no ${GENERATED[p]}`]);
    const bad = configProblems(readFileSync(GENERATED[p], "utf8"));
    if (bad.length) fail(bad.map((b) => `${p}: ${b}`));
    if (p === "ios") copyFileSync(OTA_ROOTS[channel], IOS_OTA_ROOT);
    console.log(`sync-web: ${p} has the bundled web client`);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main(process.argv.slice(2));
