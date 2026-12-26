// The in-app UI update's rules that no unit test of one side holds: which build trusts which release root, what each build
// script refuses, and that both apps answer the page's five methods and load an update before the first paint. The
// scripts are run for real against stand-ins for Xcode, Gradle and npm. The checks of a signature, an archive and the
// engine itself are `OtaTests.swift` and `OtaTest.kt`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { swiftCode } from "./swift-source.mjs";
import { foreignCode, OTA_ROOTS } from "./sync-web.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (rel) => readFileSync(join(MOBILE, rel), "utf8");
const METHODS = ["otaGetState", "otaCheckNow", "otaApplyStaged", "otaConfirmBoot", "otaRollbackToBundled"];

/** Runs a build script in a copy of the tree with no tools: only what it says before it looks for one. */
function refused(t, script, args, env = {}) {
  const root = mkdtempSync(join(tmpdir(), "pill-ota-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "pill/mobile/scripts"), { recursive: true });
  copyFileSync(join(MOBILE, "scripts", script), join(root, "pill/mobile/scripts", script));
  const r = spawnSync("bash", [join(root, "pill/mobile/scripts", script), ...args], { encoding: "utf8", env: { PATH: process.env.PATH, HOME: root, ...env } });
  assert.notEqual(r.status, 0, `${script} ${args.join(" ")}`);
  return r.stderr;
}

test("store builds refuse the redpill channel", (t) => {
  for (const args of [["--app-store"], ["--app-store", "--upload"]]) {
    for (const order of [[...args, "--ota-channel", "redpill"], ["--ota-channel", "redpill", ...args]]) {
      assert.match(refused(t, "build-ios-ipa.sh", order, { PILL_IOS_BUILD_NUMBER: "4" }), /--ota-channel redpill is for ad hoc dogfood builds/);
    }
  }
  assert.match(refused(t, "build-ios-ipa.sh", ["--ota-channel", "redpill"], { PILL_IOS_EXPORT_METHOD: "app-store-connect" }), /ad hoc dogfood builds/);
  for (const channel of ["beta", ""]) assert.match(refused(t, "build-ios-ipa.sh", ["--ota-channel", channel]), /stable or redpill/);

  for (const args of [["--bundle"], ["--aab"]]) assert.match(refused(t, "build-android.sh", [...args, "--ota-channel", "redpill"]), /App Bundle goes to Google Play/);
  assert.match(refused(t, "build-android.sh", ["--ota-channel", "redpill"], { PILL_ANDROID_FORMAT: "aab" }), /App Bundle/);
  assert.match(refused(t, "build-android.sh", ["--bundle"], { PILL_OTA_CHANNEL: "redpill" }), /App Bundle/);
  assert.match(refused(t, "build-android.sh", ["--flavor", "foss", "--ota-channel", "redpill"]), /does not go with foss/);
  assert.match(refused(t, "build-android.sh", ["--ota-channel", "beta"]), /stable or redpill/);
});

test("the apps, the packer and sync-web refuse the same pages", () => {
  const { refused, taken } = JSON.parse(read("test-vectors/ota-page-vectors.json"));
  assert.ok(refused.length >= 27 && taken.length >= 5);
  for (const page of refused) assert.notEqual(foreignCode(page), null, page);
  for (const page of taken) assert.equal(foreignCode(page), null, page);
  // The lists are pack-web-ui.sh's: one added there is added here.
  const lists = spawnSync("python3", ["-I", "-c", `import json, re, sys
text = open(sys.argv[1], encoding="utf-8").read()
said = {}
for name in ("REMOTE", "OWN"): exec(re.search(r"^%s = \\[\\n.*?^\\]" % name, text, re.S | re.M)[0], said)
print(json.dumps([said["REMOTE"], said["OWN"]]))`, resolve(MOBILE, "../scripts/tests/pack-web-ui.sh")], { encoding: "utf8" });
  assert.equal(lists.status, 0, lists.stderr);
  assert.deepEqual(JSON.parse(lists.stdout), [refused, taken]);
  // And the same patterns, letter for letter.
  const js = read("scripts/sync-web.mjs");
  const pattern = (name) => new RegExp(`^const ${name} = /(.*)/;$`, "m").exec(js)[1].replaceAll("\\/", "/");
  const [swift, kotlin] = [read("ios/PillCore/Sources/PillCore/OtaZip.swift"), read("android/app/src/play/java/dev/pill/app/OtaZip.kt")];
  for (const name of ["TAG", "ATTRIBUTE", "OWN_PATH"]) for (const src of [swift, kotlin]) assert.ok(src.includes(pattern(name)), name);
});

test("each channel has a root of its own, and the two share no key", () => {
  const [stable, redpill] = ["stable", "redpill"].map((c) => JSON.parse(readFileSync(OTA_ROOTS[c], "utf8")));
  assert.match(OTA_ROOTS.stable, /keys\/root\.json$/);
  assert.match(OTA_ROOTS.redpill, /keys\/redpill-root\.json$/);
  assert.ok(stable.keys.length > 0 && stable.keys.every((k) => k.require_uv === true && /^(sk-ssh-ed25519@openssh\.com|webauthn-es256) /.test(k.key)));
  const keys = new Set(stable.keys.map((k) => k.key));
  assert.ok(redpill.keys.every((k) => !keys.has(k.key)));
  assert.ok(!stable.test && !redpill.test);
});

test("iOS: stable unless the build script says otherwise, and one root in the app", () => {
  const plist = read("ios/App/App/Info.plist");
  assert.match(plist, /<key>PillOtaEnabled<\/key>\s*<true\/>/);
  assert.match(plist, /<key>PillOtaChannel<\/key>\s*<string>\$\(PILL_OTA_CHANNEL\)<\/string>/);
  assert.match(plist, /<key>PillOtaReleasesBase<\/key>\s*<string>https:\/\/releases\.pill\.dev<\/string>/);
  const project = read("ios/project.yml");
  assert.deepEqual(project.match(/^\s*PILL_OTA_CHANNEL:.*$/gm)?.map((l) => l.trim()), ["PILL_OTA_CHANNEL: stable"]);
  assert.match(project, /- path: App\/pill-ota-root\.json\n\s+buildPhase: resources/);
  assert.doesNotMatch(project, /redpill-root|keys\/root/);
  // Never checked in: it is whichever channel's was built last.
  assert.match(read("ios/.gitignore"), /^App\/App\/pill-ota-root\.json$/m);
});

test("Android: foss has no updates, no root and no address; play takes one channel's root", () => {
  const gradle = read("android/app/build.gradle.kts");
  const flavor = (name) => {
    const at = gradle.indexOf(`create("${name}") {`);
    return gradle.slice(at, gradle.indexOf("\n        }\n", at));
  };
  assert.match(flavor("play"), /"PILL_OTA_ENABLED", "true"/);
  assert.match(flavor("play"), /"PILL_OTA_ROOT", literal\(otaRoot\(\)\)/);
  assert.match(flavor("foss"), /"PILL_OTA_ENABLED", "false"/);
  assert.doesNotMatch(flavor("foss"), /otaRoot|https:|PILL_OTA_(CHANNEL|ROOT|RELEASES_BASE)/);
  // The updater is src/play's: main has the seam alone, foss a stub, and neither an address. Its HTTP client is play's too.
  for (const at of ["main", "foss"]) {
    const files = readdirSync(join(MOBILE, `android/app/src/${at}/java`), { recursive: true }).filter((f) => f.endsWith(".kt"));
    assert.deepEqual(files.filter((f) => /(^|\/)Ota/.test(f)), at === "main" ? ["dev/pill/app/OtaBridge.kt"] : []);
    for (const f of files) assert.doesNotMatch(read(`android/app/src/${at}/java/${f}`), /releases\.pill\.dev|githubusercontent|okhttp3|OtaManager\b(?!`)/, f);
  }
  assert.deepEqual(gradle.split("\n").filter((l) => /okhttp/.test(l)).map((l) => l.trim()), ['"playImplementation"("com.squareup.okhttp3:okhttp:${libVersion("okhttpVersion")}")']);
  assert.match(gradle, /setting\("PILL_OTA_CHANNEL", "pillOtaChannel"\) \?: "stable"/);
  // Gradle refuses what the script does, for a build that runs it alone. The tasks it names, as AGP names them.
  const refuses = new RegExp(`^(?:${/val refused = Regex\("([^"]+)"\)/.exec(gradle)[1]})$`);
  for (const task of ["bundlePlayRelease", "bundleRelease", "bundle", "packagePlayReleaseBundle", "signPlayReleaseBundle", "assembleFossRelease", "packageFossDebug"]) assert.match(task, refuses);
  for (const task of ["assemblePlayRelease", "packagePlayRelease", "testPlayReleaseUnitTest", "bundlePlayReleaseClassesToRuntimeJar"]) assert.doesNotMatch(task, refuses);
});

test("both apps answer the page's five methods, and tell it of a change", () => {
  const swift = read("ios/PillNativePlugin/PillNativePlugin.swift");
  const kotlin = read("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt");
  for (const name of METHODS) {
    assert.match(swift, new RegExp(`CAPPluginMethod\\(name: "${name}", returnType: CAPPluginReturnPromise\\)`), name);
    assert.match(swiftCode(swift), new RegExp(`@objc func ${name}\\(_ call: CAPPluginCall\\)`), name);
    assert.match(kotlin, new RegExp(`@PluginMethod\\s+fun ${name}\\(call: PluginCall\\)`), name);
  }
  for (const src of [swift, kotlin]) assert.match(src, /notifyListeners\("otaStateChanged"/);
  const readme = read("README.md");
  for (const name of [...METHODS, "otaStateChanged"]) assert.ok(readme.includes(`\`${name}\``), `README.md says nothing of ${name}`);
});

test("an update in use is the first page the web view loads", () => {
  const controller = swiftCode(read("ios/App/App/MainViewController.swift"));
  assert.match(controller, /override func updateAppLocationIfNeeded\(\)\s*\{\s*PillOta\.shared\.attach\(self\)\s*\}/);
  // Capacitor still asks it between making the bridge and loading the page.
  const capacitor = swiftCode(readFileSync(join(MOBILE, "node_modules/@capacitor/ios/Sources/Capacitor/CAPBridgeViewController.swift"), "utf8"));
  assert.match(capacitor, /capacitorDidLoad\(\)\s*updateAppLocationIfNeeded\(\)/);
  assert.match(capacitor, /func viewDidLoad\(\)\s*\{\s*super\.viewDidLoad\(\)\s*loadWebView\(\)/);

  const activity = read("android/app/src/main/java/dev/pill/app/MainActivity.kt");
  const path = activity.indexOf("bridgeBuilder.setServerPath(");
  assert.ok(path > 0 && path < activity.indexOf("super.onCreate(savedInstanceState)"), "the folder is set before the bridge is made");
  const bridge = readFileSync(join(MOBILE, "node_modules/@capacitor/android/capacitor/src/main/java/com/getcapacitor/Bridge.java"), "utf8");
  assert.match(bridge, /if \(serverPath != null\) \{[\s\S]{0,300}setServerBasePath\(serverPath\.getPath\(\)\);[\s\S]{0,80}\} else \{[\s\S]{0,80}webView\.loadUrl\(appUrl\);/);
});

test("sync-web gives the iOS app the root of the channel asked for, and no other word for one", () => {
  const src = read("scripts/sync-web.mjs");
  assert.match(src, /process\.env\.PILL_OTA_CHANNEL \|\| "stable"/);
  assert.match(src, /if \(p === "ios"\) copyFileSync\(OTA_ROOTS\[channel\], IOS_OTA_ROOT\)/);
});

test("an update's requests say which app version asks, and nothing of the person, the phone or the install", () => {
  const swift = read("ios/PillCore/Sources/PillCore/OtaManager.swift");
  const kotlin = read("android/app/src/play/java/dev/pill/app/OtaManager.kt");
  const headers = (src, re) => [...src.matchAll(re)].map((m) => m[1]).sort();
  // iOS: `*` in place of the phone's languages, which URLSession says by itself.
  assert.deepEqual(headers(swift, /forHTTPHeaderField: "([^"]+)"/g), ["Accept-Encoding", "Accept-Language", "User-Agent"]);
  assert.match(swift, /setValue\("identity", forHTTPHeaderField: "Accept-Encoding"\)/);
  assert.match(swift, /setValue\("\*", forHTTPHeaderField: "Accept-Language"\)/);
  assert.deepEqual(headers(kotlin, /\.header\("([^"]+)", /g), ["Accept-Encoding", "User-Agent"]);
  // Android: never `HttpURLConnection`, which takes the web view's cookies from Capacitor (`CookieHandler.setDefault`).
  assert.match(kotlin, /\.cookieJar\(CookieJar\.NO_COOKIES\)\s*\.cache\(null\)/);
  assert.doesNotMatch(kotlin, /import java\.net|openConnection/);
  assert.match(swift, /URLSessionConfiguration\.ephemeral[\s\S]{0,200}httpCookieStorage = nil[\s\S]{0,80}httpShouldSetCookies = false/);
  assert.match(read("ios/PillNativePlugin/PillOta.swift"), /OtaHTTPFetcher\(userAgent: "pill-mobile\/\\\(version\)"\)/);
  assert.match(read("android/app/src/play/java/dev/pill/app/PillOta.kt"), /OtaHttpFetcher\("pill-mobile\/\$\{BuildConfig\.VERSION_NAME\}"\)/);
  for (const src of [swift, kotlin]) assert.doesNotMatch(src, /identifierForVendor|ANDROID_ID|UIDevice|Build\.(MODEL|SERIAL)|If-None-Match/);
});

test("Android's web view loads from the app itself or a checked update's folder, never what an intent or the page says", () => {
  const activity = read("android/app/src/main/java/dev/pill/app/MainActivity.kt");
  assert.equal(activity.match(/setServerPath\(/g).length, 1);
  assert.match(activity, /PillOta\.firstFolder\(this\)\?\.let \{ bridgeBuilder\.setServerPath\(ServerPath\(ServerPath\.PathType\.BASE_PATH, it\)\) \}/);
  // Capacitor's own kept folder, which the page could write, is forgotten before the bridge reads it.
  assert.ok(activity.indexOf("remove(CapacitorWebView.CAP_SERVER_PATH)") < activity.indexOf("super.onCreate(savedInstanceState)"));
  const ota = read("android/app/src/play/java/dev/pill/app/PillOta.kt");
  assert.doesNotMatch(ota, /Intent|loadUrl/);
});
