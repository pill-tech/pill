// The store's own rating sheet: the web side (`platform/native.ts`), iOS and Android (`PillNativePlugin`, and each flavor's
// `FlavorReview`) and the method table (`README.md`) kept in step. Neither native side can be built here, so their sources
// are read. When it is asked for is the web side's, and tested there (`platform/reviewPrompt.test.mjs`).
//
//   node --test scripts/review-contract.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (p) => readFileSync(join(MOBILE, p), "utf8");
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"\\])\/\/[^\n]*/g, "$1");
const SWIFT = code(read("ios/PillNativePlugin/PillNativePlugin.swift"));
const KT = code(read("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt"));
const SEAM = code(read("android/app/src/main/java/dev/pill/app/ReviewBridge.kt"));
const PLAY = code(read("android/app/src/play/java/dev/pill/app/FlavorReview.kt"));
const FOSS = code(read("android/app/src/foss/java/dev/pill/app/FlavorReview.kt"));
const WEB = readFileSync(resolve(MOBILE, "../client/app/src/platform/native.ts"), "utf8");
/** A function from its name to the brace that closes it, by its indent. */
const body = (src, from) => {
  const at = src.indexOf(from);
  assert.notEqual(at, -1, from);
  return src.slice(at, src.indexOf("\n    }\n", at));
};
const swift = body(SWIFT, "@objc func requestReview(");
const kotlin = body(KT, "fun requestReview(");

test("the web, both apps, the contract and the table name the one method", () => {
  assert.match(WEB, /call\("requestReview"\)/);
  assert.match(SWIFT, /CAPPluginMethod\(name: "requestReview", returnType: CAPPluginReturnPromise\)/);
  assert.match(SWIFT, /@objc func requestReview\(_ call: CAPPluginCall\)/);
  assert.match(KT, /@PluginMethod\s+fun requestReview\(call: PluginCall\)/);
  assert.match(read("README.md"), /^\| `requestReview` \|/m);
  assert.deepEqual(JSON.parse(read("bridge-contract.json")).methods.requestReview, { platforms: ["ios", "android"], introduced_in: "1.0.6", fallback_safe: true, required_args: [] });
});

test("iOS asks StoreKit on the main thread, over a scene in front, and with none says so", () => {
  assert.match(SWIFT, /^import StoreKit$/m);
  assert.match(swift, /DispatchQueue\.main\.async \{/);
  assert.match(swift, /\.foregroundActive/);
  assert.match(swift, /AppStore\.requestReview\(in: scene\)/);
  assert.doesNotMatch(SWIFT, /SKStoreReviewController/, "gone from the iOS SDK's own advice since 18");
  assert.ok(swift.indexOf('call.resolve(["requested": false])') > 0 && swift.indexOf('call.resolve(["requested": false])') < swift.indexOf("AppStore.requestReview"));
  assert.ok(swift.indexOf('call.resolve(["requested": true])') > swift.indexOf("AppStore.requestReview"));
});

test("Android asks by its flavor: Google Play in play, nothing in foss", () => {
  assert.match(SEAM, /internal interface ReviewBridge \{\s*fun request\(activity: Activity\?, inFront: \(\) -> Boolean, done: \(requested: Boolean\) -> Unit\)\s*\}/);
  assert.match(kotlin, /FlavorReview\.request\(activity, \{ inFront \}\) \{ requested -> call\.resolve\(JSObject\(\)\.put\("requested", requested\)\) \}/);
  assert.match(kotlin, /executeOnMainThread/);
  assert.match(PLAY, /internal object FlavorReview : ReviewBridge \{/);
  for (const call of ["ReviewManagerFactory.create(activity)", ".requestReviewFlow()", ".launchReviewFlow(activity, "]) assert.ok(PLAY.includes(call), call);
  assert.match(FOSS, /internal object FlavorReview : ReviewBridge \{\s*override fun request\(activity: Activity\?, inFront: \(\) -> Boolean, done: \(requested: Boolean\) -> Unit\) = done\(false\)\s*\}/);
  for (const [what, src] of [["the plugin", KT], ["the seam", SEAM], ["foss", FOSS]]) assert.doesNotMatch(src, /com\.google\.android\.play/, what);
});

test("Android asks only while it is in front, and looks again before the sheet is opened", () => {
  // Play answers the first call later: the member may have left by then, and the sheet would open over another app.
  const [before, after] = PLAY.split(".requestReviewFlow()");
  assert.match(before, /if \(activity == null \|\| !inFront\(\) \|\| [^\n]*\) return done\(false\)/);
  assert.match(after.slice(0, after.indexOf(".launchReviewFlow(")), /if \(!asked\.isSuccessful \|\| !inFront\(\) \|\| [^\n]*\) return@addOnCompleteListener done\(false\)/);
  for (const [fun, now] of [["handleOnResume", "true"], ["handleOnPause", "false"], ["handleOnStop", "false"]]) assert.match(body(KT, `override fun ${fun}(`), new RegExp(`\\binFront = ${now}\\b`), fun);
});

test("it is never an error, and nothing of it is logged or sent", () => {
  for (const [what, src] of [["iOS", swift], ["Android", kotlin], ["play", PLAY], ["foss", FOSS]]) {
    assert.doesNotMatch(src, /\bcall\.reject\b|\bthrow\b/, what);
    assert.doesNotMatch(src, /\b(print|NSLog|os_log|Log\.[a-z]|Logger|println|printStackTrace|URLSession|OkHttpClient|HttpURLConnection)\b/, what);
    assert.doesNotMatch(src, /\.message\b|localizedDescription|\.exception\b/, `${what}: the store's own error goes no further`);
  }
});

test("no library reads which link an install came by", () => {
  for (const f of ["android/app/build.gradle.kts", "android/variables.gradle", "android/app/src/main/AndroidManifest.xml", "android/app/src/play/AndroidManifest.xml"]) assert.doesNotMatch(read(f), /install_?referrer/i, f);
});
