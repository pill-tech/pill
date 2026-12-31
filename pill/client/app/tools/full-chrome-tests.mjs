#!/usr/bin/env node
// Runs the swipe-back browser suites in a full Chrome. `npm test` runs them
// too, in whatever CHROME names: on the build server the headless shell, which
// has no overscroll Back of its own, so it passes where a real Chrome leaves
// the page on an edge swipe (board waves/active #73938).
//
//   node tools/full-chrome-tests.mjs      (needs target/release/pill-hub and a built dist/)
//
// Chrome is the pinned one of ../sync/bench/chrome.sh --full, whatever CHROME
// says. The suites skip themselves without a hub, and node --test passes over a
// missing file in silence, so either is a failure here.
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { FULL_CHROME, runPasses } from "./run-tests.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const HUB = resolve(APP, "../../target/release/pill-hub");

const missing = [HUB, ...FULL_CHROME.map((f) => join(APP, f))].filter((f) => !existsSync(f));
if (missing.length) {
  console.error(`full-chrome-tests: not there: ${missing.join(", ")}`);
  process.exit(1);
}
const chrome = execFileSync("sh", [resolve(APP, "../sync/bench/chrome.sh"), "--full"], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();
console.log(`full-chrome-tests: ${chrome}`);
process.env.CHROME = process.env.PILL_CHROME_BIN = chrome;
process.exit(runPasses([{ name: "full Chrome", files: FULL_CHROME, concurrency: 1 }]) ? 0 : 1);
