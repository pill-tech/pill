// ProMotion iPhones hold an app's own animations to 60Hz unless its Info.plist sets
// `CADisableMinimumFrameDurationOnPhone` to true. An iPad needs no key.
// The key is all this reads: the frame rate WKWebView gives the page is not measured here.
//
// Info.plist is written by hand (`GENERATE_INFOPLIST_FILE: NO` in `ios/project.yml`), so the key is read there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const MOBILE = resolve(import.meta.dirname, "..");
const KEY = "CADisableMinimumFrameDurationOnPhone";

/** Every boolean a plist's top-level dict gives `key`, comments left out: `[true]` when it is set once, to true. */
export function plistBooleans(xml, key) {
  const noComments = xml.replace(/<!--[\s\S]*?-->/g, "");
  const found = [];
  let depth = 0; // dicts and arrays open here; iOS reads the key only at 1. An empty `<dict/>` opens nothing.
  for (const [, close, open, bool] of noComments.matchAll(
    new RegExp(`<(?:(/(?:dict|array))|(dict|array))\\s*>|<key>${key}</key>\\s*<(true|false)\\s*/>`, "g"),
  )) {
    if (open) depth++;
    else if (close) depth--;
    else if (depth === 1) found.push(bool === "true");
  }
  return found;
}

test("Info.plist sets the top-level key that lifts the 60Hz cap on a ProMotion iPhone's native animations", () => {
  assert.deepEqual(plistBooleans(readFileSync(join(MOBILE, "ios/App/App/Info.plist"), "utf8"), KEY), [true]);
});

test("the check refuses a missing, false, string or commented-out key", () => {
  assert.deepEqual(plistBooleans(`<dict>\n\t<key>${KEY}</key>\n\t<true/>\n</dict>`, KEY), [true]);
  assert.deepEqual(plistBooleans("<dict></dict>", KEY), []);
  assert.deepEqual(plistBooleans(`<dict><key>${KEY}</key><false/></dict>`, KEY), [false]);
  assert.deepEqual(plistBooleans(`<dict><key>${KEY}</key><string>true</string></dict>`, KEY), []);
  assert.deepEqual(plistBooleans(`<dict><!-- <key>${KEY}</key><true/> --></dict>`, KEY), []);
});

test("the check refuses a key nested in another dict or array", () => {
  const set = `<key>${KEY}</key><true/>`;
  assert.deepEqual(plistBooleans(`<dict><key>NSAppTransportSecurity</key><dict>${set}</dict></dict>`, KEY), []);
  assert.deepEqual(plistBooleans(`<dict><key>CFBundleURLTypes</key><array><dict>${set}</dict></array></dict>`, KEY), []);
  // Back at the top level once a nested value closes, an empty one included.
  assert.deepEqual(plistBooleans(`<dict><key>A</key><dict><key>B</key><array/></dict><key>C</key><dict/>${set}</dict>`, KEY), [true]);
});
