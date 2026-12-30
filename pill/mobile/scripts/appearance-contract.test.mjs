// The ink and the 3:1 the web app (`toneOf` in `appearance/color.ts`) and Android's bars (`barIconsDark` in
// `PillNativePlugin.kt`) each measure a ground by, kept the same: apart, the bars' icons and the page's words would turn
// on different grounds. The Kotlin can't be run here, so both sources are read; its arithmetic is held by
// `AppearanceAndKeyboardTest.kt`.
//
//   node --test scripts/appearance-contract.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const MOBILE = resolve(import.meta.dirname, "..");
const code = (path) => readFileSync(resolve(MOBILE, path), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"\\])\/\/[^\n]*/g, "$1");
const WEB = code("../client/app/src/appearance/color.ts");
const KT = code("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt");

/** What `re` captures in `src`, which must have it exactly once: a rename fails here, never passes unread. */
const only = (src, re, what) => {
  const found = [...src.matchAll(new RegExp(re, "g"))];
  assert.equal(found.length, 1, `${what}: found ${found.length} times, not once`);
  return found[0][1];
};

test("Android's two inks are the web app's", () => {
  const ink = only(WEB, /\bconst INK\b[^=]*=\s*\{([^}]*)\}/, "color.ts's INK");
  for (const [shade, name] of [["light", "INK_ON_LIGHT"], ["dark", "INK_ON_DARK"]]) {
    const web = only(ink, new RegExp(`\\b${shade}:\\s*"#([0-9A-Fa-f]{6})"`), `INK.${shade}`);
    const android = only(KT, new RegExp(`\\bconst val ${name} = 0xFF([0-9A-Fa-f]{6})\\.toInt\\(\\)`), name);
    assert.equal(android.toUpperCase(), web.toUpperCase(), `${name} and INK.${shade}: change both together`);
  }
});

test("both turn at the same contrast", () => {
  const web = only(WEB, /\bconst toneOf\b[^;]*?contrast\(INK\[shade\], ground\) >= ([\d.]+)/, "toneOf's least contrast");
  const light = only(KT, /contrast\(INK_ON_LIGHT, ground\) >= ([\d.]+)/, "barIconsDark's on Light");
  const dark = only(KT, /contrast\(INK_ON_DARK, ground\) < ([\d.]+)/, "barIconsDark's on Dark");
  assert.deepEqual([Number(light), Number(dark)], [Number(web), Number(web)]);
});
