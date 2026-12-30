// ProMotion iPhones hold an app's own animations to 60Hz unless its Info.plist sets
// `CADisableMinimumFrameDurationOnPhone` to true. An iPad needs no key.
//
// Info.plist is written by hand (`GENERATE_INFOPLIST_FILE: NO` in `ios/project.yml`), so the key is read there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const MOBILE = resolve(import.meta.dirname, "..");
const KEY = "CADisableMinimumFrameDurationOnPhone";

/** Every boolean a plist gives `key`, comments left out: `[true]` when it is set once, to true. */
export function plistBooleans(xml, key) {
  const noComments = xml.replace(/<!--[\s\S]*?-->/g, "");
  return [...noComments.matchAll(new RegExp(`<key>${key}</key>\\s*<(true|false)\\s*/>`, "g"))].map((m) => m[1] === "true");
}

test("Info.plist lets a ProMotion iPhone run past 60Hz", () => {
  assert.deepEqual(plistBooleans(readFileSync(join(MOBILE, "ios/App/App/Info.plist"), "utf8"), KEY), [true]);
});

test("the check refuses a missing, false, string or commented-out key", () => {
  assert.deepEqual(plistBooleans(`<dict>\n\t<key>${KEY}</key>\n\t<true/>\n</dict>`, KEY), [true]);
  assert.deepEqual(plistBooleans("<dict></dict>", KEY), []);
  assert.deepEqual(plistBooleans(`<dict><key>${KEY}</key><false/></dict>`, KEY), [false]);
  assert.deepEqual(plistBooleans(`<dict><key>${KEY}</key><string>true</string></dict>`, KEY), []);
  assert.deepEqual(plistBooleans(`<dict><!-- <key>${KEY}</key><true/> --></dict>`, KEY), []);
});
