// Static checks for the App Store and Google Play hardening (waves/active #25929), read from the files themselves.
//
//   - iOS bridge guard (A7): `MainViewController` puts `BridgeMessageGuard` in front of Capacitor's "bridge" script
//     message handler before the page loads, and the guard asks `BridgeFrameGuard.allows` (main frame, app origin)
//     before passing anything on. The installed `@capacitor/ios` must still register that handler once, under
//     "bridge", on the delegation handler's content controller, and expose the handler publicly: if a later Capacitor
//     registers it anywhere else, the guard would no longer stand in front of it, and this test fails. Capacitor's own
//     check behind it (9.2.0, GHSA-7h4g-wwcm-g79w) must be there too, and its replies must quote what the page sent.
//   - iOS permissions (A11, B2): no speech recognition, local networking only (never arbitrary loads), and the usage
//     strings App Review reads.
//   - iOS version: the app, its extensions and PillCore all start at iOS 17.4, the first whose WebKit has the web client's
//     CSS `@scope`; below it the app is drawn without styles.
//   - iOS share extension and store declarations (A3, A4, A5): no responder-chain `openURL:`, a saved-or-not card, Safari
//     pages through the preprocessing script, Pill offering the waiting share when it comes to the front; the
//     relay's anonymous analytics in the privacy manifest; standard encryption only.
//   - Android's half of GHSA-7h4g-wwcm-g79w, which Pill has no guard of its own for: the installed `@capacitor/android`
//     sets no cookie for a frame while its cookie plugin is off, and gives camera and microphone to the app's origin only.
//   - Android (A1, A12, B4): the advertising id stripped, the optional hardware features declared, R8 keep rules for
//     the classes the manifest and Capacitor reach by name, and the build script's App Bundle and 16 KB checks.
//   - Android's play and foss flavors: Firebase in play alone, no dependency list or Git commit in a build, the version a
//     release tag stands for, `build-android.sh` run against stand-ins for npm and Gradle, `check-foss-apk.sh` run on
//     made-up archives, and F-Droid's texts and draft recipe.
//   - Pill's own F-Droid repository: `publish-fdroid-repo.sh` run against stand-ins for the Android SDK, the JDK, Docker,
//     fdroidserver and the AWS CLI (`fdroidRepo`), and against the real JDK for the index's signatures, what it refuses, the order it uploads in, and the landing page; and that a mobile
//     app's GitHub release starts neither the hub's mirror nor the web app's deploy.
//   - Store builds: `build-ios-ipa.sh` is run for real against stand-ins for Xcode's tools (`iosBuild`), and what it
//     passes them is checked: the ad hoc default, App Store export and upload, versions, the API key, manual signing,
//     and that a build without the App Group on all four bundles is never uploaded or kept. Android's version
//     overrides are read from the Gradle file.
//
// Swift is read with comments and string text blanked out (`swiftCode`), Kotlin and Java too (`kotlinCode`), so a commented-out line never passes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { missingNotices, shippedLibraries } from "./gradle-libraries.mjs";
import { kotlinCode } from "./kotlin-source.mjs";
import { swiftCode } from "./swift-source.mjs";
import { OTA_ROOTS } from "./sync-web.mjs";
import { atsProblems } from "./transport-rules.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (rel) => readFileSync(join(MOBILE, rel), "utf8");
/** A web build's stamp, as `PILL_APP_VERSION` has it. */
const STAMP = '{"commit":null,"dirty":null,"app_version":"1.0.1-redpill.4+0123456789ab"}\n';
/** A release channel's root, as a play build's code holds it. */
const otaRoot = (channel) => readFileSync(OTA_ROOTS[channel], "utf8");
const CAPACITOR_IOS = join(MOBILE, "node_modules/@capacitor/ios");
const CAPACITOR_ANDROID = join(MOBILE, "node_modules/@capacitor/android/capacitor/src/main/java/com/getcapacitor");

/** The `{ … }` body after the first match of `decl` in blanked code (from just after `{` to its `}`), or null. */
export function bodyAfter(code, decl) {
  const m = decl.exec(code);
  if (!m) return null;
  const open = code.indexOf("{", m.index + m[0].length);
  if (open === -1) return null;
  let depth = 0;
  for (let j = open; j < code.length; j++) {
    if (code[j] === "{") depth++;
    else if (code[j] === "}" && --depth === 0) return code.slice(open + 1, j);
  }
  return null;
}

/** What is wrong with the app's bridge guard: an empty list when it is installed first and checks before forwarding. */
export function bridgeGuardProblems(src) {
  const code = swiftCode(src);
  const problems = [];

  const didLoad = bodyAfter(code, /\boverride\s+func\s+capacitorDidLoad\s*\(\s*\)/);
  if (didLoad === null) return ["no override of capacitorDidLoad()"];
  const sup = didLoad.search(/\bsuper\s*\.\s*capacitorDidLoad\s*\(\s*\)/);
  const install = didLoad.search(/(^|[^.\w])guardBridgeMessages\s*\(\s*\)/);
  const register = didLoad.search(/\bregisterPluginInstance\s*\(/);
  if (install === -1) problems.push("capacitorDidLoad() does not call guardBridgeMessages()");
  else {
    if (sup === -1 || install < sup) problems.push("guardBridgeMessages() runs before super.capacitorDidLoad() creates the bridge");
    if (register !== -1 && register < install) problems.push("guardBridgeMessages() runs after PillNative is registered");
  }

  const guardFn = bodyAfter(code, /\bfunc\s+guardBridgeMessages\s*\(\s*\)/);
  if (guardFn === null) problems.push("no func guardBridgeMessages()");
  else {
    if (!/\bwebViewDelegationHandler\b/.test(guardFn)) problems.push("guardBridgeMessages() does not take Capacitor's webViewDelegationHandler");
    const remove = guardFn.search(/\.removeScriptMessageHandler\s*\(\s*forName\s*:\s*name\s*\)/);
    const add = guardFn.search(/\.add\s*\(\s*BridgeMessageGuard\s*\(/);
    if (remove === -1) problems.push("guardBridgeMessages() does not remove Capacitor's handler");
    if (add === -1) problems.push("guardBridgeMessages() does not add BridgeMessageGuard");
    if (remove !== -1 && add !== -1 && add < remove) problems.push("BridgeMessageGuard is added before Capacitor's handler is removed");
    if (!/\bname\s*=\s*BridgeFrameGuard\s*\.\s*handlerName\b/.test(guardFn)) problems.push("guardBridgeMessages() does not use BridgeFrameGuard.handlerName");
  }

  const handler = bodyAfter(code, /\bclass\s+BridgeMessageGuard\b[^{]*\bWKScriptMessageHandler\b/);
  if (handler === null) problems.push("no BridgeMessageGuard: WKScriptMessageHandler");
  else {
    if (!/\bweak\s+var\s+forward\b/.test(handler)) problems.push("BridgeMessageGuard holds Capacitor's handler strongly");
    const receive = bodyAfter(handler, /\bfunc\s+userContentController\s*\([^)]*didReceive\s+message\s*:\s*WKScriptMessage\s*\)/);
    if (receive === null) problems.push("BridgeMessageGuard has no userContentController(_:didReceive:)");
    else {
      const check = receive.search(/\bguard\s+BridgeFrameGuard\s*\.\s*allows\s*\(/);
      const forward = receive.search(/\bforward\s*\??\s*\.\s*userContentController\s*\(/);
      if (check === -1) problems.push("BridgeMessageGuard does not guard on BridgeFrameGuard.allows");
      if (!/\bisMainFrame\s*:\s*frame\s*\.\s*isMainFrame\b/.test(receive)) problems.push("BridgeMessageGuard does not pass the frame's isMainFrame");
      if (!/\bsecurityOrigin\b/.test(receive)) problems.push("BridgeMessageGuard does not read the frame's securityOrigin");
      if (forward === -1) problems.push("BridgeMessageGuard never forwards to Capacitor");
      if (check !== -1 && forward !== -1 && forward < check) problems.push("BridgeMessageGuard forwards before it checks");
      if ((receive.match(/\bforward\s*\??\s*\.\s*userContentController\s*\(/g) ?? []).length > 1) problems.push("BridgeMessageGuard forwards on more than one path");
    }
  }
  return problems;
}

/** Every Swift source under the installed `@capacitor/ios`, by file name (path kept for messages). */
function capacitorSources() {
  assert.ok(existsSync(CAPACITOR_IOS), `${CAPACITOR_IOS} is missing: run npm ci in pill/mobile first`);
  const found = [];
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (name === "node_modules") continue;
      if (statSync(p).isDirectory()) walk(p);
      else if (name.endsWith(".swift")) found.push({ name, path: p, src: readFileSync(p, "utf8") });
    }
  };
  walk(CAPACITOR_IOS);
  return found;
}

/** What is wrong with Capacitor for the guard: an empty list when its one script message handler is where the guard
 *  replaces it. `files` is `[{ name, path, src }]`. */
export function capacitorHandlerProblems(files) {
  const problems = [];
  const adds = [];
  for (const f of files) {
    const code = swiftCode(f.src);
    // `add(_:name:)`, `add(_:contentWorld:name:)` and `addScriptMessageHandler(_:contentWorld:name:)`, any handler.
    for (const m of code.matchAll(/\.\s*add\s*\(\s*[\w.]+\s*,\s*(contentWorld\s*:[^,]*,\s*)?name\s*:|\baddScriptMessageHandler\s*\(/g)) adds.push(f.name);
  }
  if (adds.length !== 1) problems.push(`expected Capacitor to add one script message handler, found ${adds.length}: ${adds.join(", ")}`);
  const delegation = files.find((f) => f.name === "WebViewDelegationHandler.swift");
  if (!delegation) return [...problems, "no WebViewDelegationHandler.swift"];
  if (!/\bprivate\s+let\s+handlerName\s*=\s*"bridge"/.test(delegation.src)) problems.push('WebViewDelegationHandler no longer names its handler "bridge"');
  const init = bodyAfter(swiftCode(delegation.src), /\binit\s*\(\s*\)/);
  if (!init || !/\bcontentController\s*\.\s*add\s*\(\s*self\s*,\s*name\s*:\s*handlerName\s*\)/.test(init)) problems.push("WebViewDelegationHandler no longer adds itself to contentController in init()");
  if (!/\bopen\s+fileprivate\s*\(\s*set\s*\)\s+var\s+contentController\b/.test(swiftCode(delegation.src))) problems.push("WebViewDelegationHandler.contentController is no longer readable");
  const bridge = files.find((f) => f.name === "CapacitorBridge.swift");
  if (!bridge || !/\bpublic\s+(private\s*\(\s*set\s*\)\s+)?var\s+webViewDelegationHandler\s*:\s*WebViewDelegationHandler\b/.test(swiftCode(bridge.src))) problems.push("CapacitorBridge.webViewDelegationHandler is no longer public");
  const controller = files.find((f) => f.name === "CAPBridgeViewController.swift");
  const loadView = controller && bodyAfter(swiftCode(controller.src), /\bfunc\s+loadView\s*\(\s*\)/);
  if (!loadView || !/\bcapacitorDidLoad\s*\(\s*\)/.test(loadView)) problems.push("CAPBridgeViewController.loadView() no longer calls capacitorDidLoad() (the guard would come too late)");
  return problems;
}

/** The value after `<key>name</key>` in a plist: the raw element text, or undefined when the key is absent. */
export function plistValue(xml, name) {
  const m = new RegExp(String.raw`<key>${name}</key>\s*(<string>([^<]*)</string>|<true/>|<false/>|<dict>[\s\S]*?</dict>)`).exec(xml);
  if (!m) return undefined;
  return m[2] ?? m[1];
}

// The checks themselves.

const GUARD = `final class MainViewController: CAPBridgeViewController {
    override func capacitorDidLoad() {
        super.capacitorDidLoad()
        guardBridgeMessages()
        bridge?.registerPluginInstance(PillNativePlugin())
    }
    private func guardBridgeMessages() {
        let name = BridgeFrameGuard.handlerName
        let handler = capacitor.webViewDelegationHandler
        handler.contentController.removeScriptMessageHandler(forName: name)
        handler.contentController.add(BridgeMessageGuard(forward: handler, appOrigins: origins), name: name)
    }
}
final class BridgeMessageGuard: NSObject, WKScriptMessageHandler {
    private weak var forward: WKScriptMessageHandler?
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        let frame = message.frameInfo
        let origin = frame.securityOrigin
        guard BridgeFrameGuard.allows(isMainFrame: frame.isMainFrame, scheme: origin.protocol, host: origin.host, port: origin.port, appOrigins: appOrigins) else { return }
        forward?.userContentController(userContentController, didReceive: message)
    }
}`;

test("the bridge guard check passes a sound guard and refuses each way it can be lost", () => {
  assert.deepEqual(bridgeGuardProblems(GUARD), []);
  const fails = (src, re) => assert.ok(bridgeGuardProblems(src).some((p) => re.test(p)), `${re} for:\n${src}\n${bridgeGuardProblems(src).join("\n")}`);
  fails(GUARD.replace("        guardBridgeMessages()\n", "        // guardBridgeMessages()\n"), /does not call guardBridgeMessages/);
  fails(GUARD.replace("        super.capacitorDidLoad()\n        guardBridgeMessages()", "        guardBridgeMessages()\n        super.capacitorDidLoad()"), /before super/);
  fails(GUARD.replace("        guardBridgeMessages()\n        bridge?.registerPluginInstance(PillNativePlugin())", "        bridge?.registerPluginInstance(PillNativePlugin())\n        guardBridgeMessages()"), /after PillNative/);
  fails(GUARD.replace("handler.contentController.removeScriptMessageHandler(forName: name)", ""), /does not remove/);
  fails(GUARD.replace("BridgeMessageGuard(forward", "Other(forward"), /does not add BridgeMessageGuard/);
  fails(GUARD.replace("guard BridgeFrameGuard.allows", "_ = BridgeFrameGuard.allows"), /does not guard/);
  fails(GUARD.replace("isMainFrame: frame.isMainFrame", "isMainFrame: true"), /isMainFrame/);
  fails(GUARD.replace("private weak var forward", "private var forward"), /strongly/);
  fails(GUARD.replace("        guard BridgeFrameGuard", "        forward?.userContentController(userContentController, didReceive: message)\n        guard BridgeFrameGuard"), /forwards before it checks|more than one path/);
  fails(GUARD.replace("guard BridgeFrameGuard.allows(", "/* guard BridgeFrameGuard.allows( */ ("), /does not guard/);
});

test("the Capacitor check finds the one handler where the guard replaces it", () => {
  const delegation = { name: "WebViewDelegationHandler.swift", path: "d", src: `open class WebViewDelegationHandler: NSObject {
    open fileprivate(set) var contentController = WKUserContentController()
    private let handlerName = "bridge"
    override public init() {
        super.init()
        contentController.add(self, name: handlerName)
    }
}` };
  const bridge = { name: "CapacitorBridge.swift", path: "b", src: "public private(set) var webViewDelegationHandler: WebViewDelegationHandler" };
  const controller = { name: "CAPBridgeViewController.swift", path: "c", src: "override public final func loadView() {\n    capacitorDidLoad()\n}" };
  assert.deepEqual(capacitorHandlerProblems([delegation, bridge, controller]), []);
  const another = { name: "Other.swift", path: "o", src: "webView.configuration.userContentController.add(self, name: \"x\")" };
  assert.match(capacitorHandlerProblems([delegation, bridge, controller, another])[0], /found 2/);
  const renamed = { ...delegation, src: delegation.src.replace('"bridge"', '"capacitor"') };
  assert.ok(capacitorHandlerProblems([renamed, bridge, controller]).some((p) => /"bridge"/.test(p)));
  const hidden = { ...bridge, src: "var webViewDelegationHandler: WebViewDelegationHandler" };
  assert.ok(capacitorHandlerProblems([delegation, hidden, controller]).some((p) => /no longer public/.test(p)));
});

test("MainViewController guards the bridge before the page loads", () => {
  assert.deepEqual(bridgeGuardProblems(read("ios/App/App/MainViewController.swift")), []);
});

test("@capacitor/ios still registers its one bridge handler where the guard replaces it", () => {
  assert.deepEqual(capacitorHandlerProblems(capacitorSources()), []);
});

/** What is wrong with Capacitor's own fix for GHSA-7h4g-wwcm-g79w: empty when its handler drops a message from any frame but
 *  a trusted main one before it reads it, and no reply puts what the page sent between quotes of its own. */
export function capacitorBridgeFixProblems(files) {
  const problems = [];
  const source = (name) => files.find((f) => f.name === name)?.src ?? "";
  const receive = bodyAfter(swiftCode(source("WebViewDelegationHandler.swift")), /\bfunc\s+userContentController\s*\([^)]*didReceive\b[^)]*\)/);
  const check = receive?.search(/\bguard\s+message\s*\.\s*frameInfo\s*\.\s*isMainFrame\s*,\s*isTrusted\s*\(\s*message\s*\.\s*frameInfo\s*\.\s*securityOrigin\s*\)\s*else\s*\{[^}]*\breturn\b/) ?? -1;
  const body = receive?.search(/\bmessage\s*\.\s*body\b/) ?? -1;
  if (check === -1) problems.push("Capacitor's handler does not check the frame and its origin");
  else if (body !== -1 && body < check) problems.push("Capacitor's handler reads the message before it checks the frame");
  const replies = source("CapacitorBridge.swift").match(/\b(?:callbackId|pluginId|methodName): [^\n,]+/g) ?? [];
  const sent = replies.filter((r) => /\\\(/.test(r));
  if (sent.length < 6) problems.push(`expected the two replies' six fields, found ${sent.length}`);
  for (const r of sent) if (!/: \\\(Self\.jsStringLiteral\(/.test(r)) problems.push(`a reply quotes a value itself: ${r}`);
  return problems;
}

test("@capacitor/ios holds the fix for GHSA-7h4g-wwcm-g79w behind Pill's own guard", () => {
  assert.deepEqual(capacitorBridgeFixProblems(capacitorSources()), []);
  // As 9.1.1 had it: no check, and the values between quotes.
  const old = [
    { name: "WebViewDelegationHandler.swift", src: "func userContentController(_ c: WKUserContentController, didReceive message: WKScriptMessage) {\n    let body = message.body\n}" },
    { name: "CapacitorBridge.swift", src: "callbackId: '\\(r.callbackID)',\npluginId: '\\(r.pluginID)',\nmethodName: '\\(r.methodName)',\n".repeat(2) },
  ];
  const problems = capacitorBridgeFixProblems(old);
  assert.match(problems[0], /does not check the frame/);
  assert.equal(problems.length, 7, problems.join("\n"));
});

/** What is wrong with the Android half of the same fix: empty when `setCookie`, which every frame can call, does nothing
 *  while the cookie plugin is off, and an origin that is not the app's is denied before camera or microphone is asked for. */
export function capacitorAndroidFixProblems({ cookies, chrome }) {
  const problems = [];
  const setCookie = bodyAfter(kotlinCode(cookies), /@JavascriptInterface\s+public\s+void\s+setCookie\s*\([^)]*\)/) ?? "";
  if (!/^\s*if\s*\(\s*!\s*isEnabled\s*\(\s*\)\s*\)\s*\{\s*return\s*;\s*\}/.test(setCookie)) problems.push("setCookie does not ask isEnabled() first");
  const asked = bodyAfter(kotlinCode(chrome), /\bvoid\s+onPermissionRequest\s*\([^)]*\)/) ?? "";
  const check = asked.search(/\bif\s*\(\s*!\s*bridge\s*\.\s*isTrustedOrigin\s*\(\s*request\s*\.\s*getOrigin\s*\(\s*\)\s*\)\s*\)\s*\{\s*request\s*\.\s*deny\s*\(\s*\)\s*;\s*return\s*;\s*\}/);
  const grant = asked.search(/\brequest\s*\.\s*grant\s*\(|\bpermissionLauncher\s*\.\s*launch\s*\(/);
  if (check === -1) problems.push("onPermissionRequest does not deny an untrusted origin");
  else if (grant === -1 || grant < check) problems.push("onPermissionRequest grants before it checks the origin");
  return problems;
}

test("@capacitor/android holds its half of the fix for GHSA-7h4g-wwcm-g79w", () => {
  const java = (path) => readFileSync(join(CAPACITOR_ANDROID, path), "utf8");
  const now = { cookies: java("plugin/CapacitorCookies.java"), chrome: java("BridgeWebChromeClient.java") };
  assert.deepEqual(capacitorAndroidFixProblems(now), []);
  // The cookie plugin is off unless a config turns it on, and Pill's does not.
  assert.match(now.cookies, /getPluginConfiguration\("CapacitorCookies"\);\s*return pluginConfig\.getBoolean\("enabled", false\);/);
  assert.doesNotMatch(read("capacitor.config.ts"), /CapacitorCookies/);
  // As 9.1.1 had them, and with the check left in a comment.
  const old = {
    cookies: "@JavascriptInterface\npublic void setCookie(String domain, String action) {\n    // if (!isEnabled()) { return; }\n    cookieManager.setCookie(domain, action);\n}",
    chrome: "public void onPermissionRequest(final PermissionRequest request) {\n    if (!permissionList.isEmpty()) {\n        permissionLauncher.launch(permissions);\n    } else {\n        request.grant(request.getResources());\n    }\n}",
  };
  assert.deepEqual(capacitorAndroidFixProblems(old), ["setCookie does not ask isEnabled() first", "onPermissionRequest does not deny an untrusted origin"]);
  const late = old.chrome.replace("public void onPermissionRequest(final PermissionRequest request) {", "$&\n    request.grant(all);\n    if (!bridge.isTrustedOrigin(request.getOrigin())) { request.deny(); return; }");
  assert.deepEqual(capacitorAndroidFixProblems({ ...now, chrome: late }), ["onPermissionRequest grants before it checks the origin"]);
});

test("Capacitor's fold polyfill stays off in both apps", () => {
  // On (its default), it adds a JavaScript interface to every frame on Android and a script to every frame on iOS.
  const off = (config) => JSON.parse(config).displayFeatures?.polyfill === false;
  assert.match(read("capacitor.config.ts").replace(/^\s*\/\/.*$/gm, ""), /^ {2}displayFeatures: \{ polyfill: false \},$/m);
  for (const path of ["ios/App/App/capacitor.config.json", "android/app/src/main/assets/capacitor.config.json"]) {
    if (existsSync(join(MOBILE, path))) assert.ok(off(read(path)), path);
  }
  // Each still reads that key, and makes the polyfill only when it is on.
  const ios = (name) => capacitorSources().find((f) => f.name === name)?.src ?? "";
  assert.match(ios("CAPInstanceDescriptor.swift"), /config\[keyPath: "displayFeatures\.polyfill"\] as\? Bool/);
  assert.match(ios("CapacitorBridge.swift"), /if configuration\.displayFeaturesPolyfillEnabled, /);
  assert.match(readFileSync(join(CAPACITOR_ANDROID, "CapConfig.java"), "utf8"), /getBoolean\(configJSON, "displayFeatures\.polyfill", /);
  assert.match(readFileSync(join(CAPACITOR_ANDROID, "Bridge.java"), "utf8"), /if \(config\.isDisplayFeaturesPolyfillEnabled\(\)\) \{\s*installDisplayFeatures\(/);
});

test("every library the installed @capacitor/android brings into the app has its notice", () => {
  const gradle = readFileSync(join(MOBILE, "node_modules/@capacitor/android/capacitor/build.gradle"), "utf8");
  const names = shippedLibraries(gradle).map((l) => l.name);
  for (const name of ["androidx.webkit:webkit", "androidx.window:window", "androidx.window:window-java"]) assert.ok(names.includes(name), name);
  assert.deepEqual(missingNotices(read("../../THIRD_PARTY_NOTICES.md"), gradle, read("android/variables.gradle")), []);
});

/** What is wrong with how MainActivity puts Pill's theme back on the bars after Capacitor's SystemBars: empty when both
 *  repaints are posted after `super`, where SystemBars posts its own, and do nothing once the activity is going away. */
export function chromeRepaintProblems(src) {
  const code = kotlinCode(src);
  const problems = [];
  const after = (fn, sup, post, where) => {
    const body = bodyAfter(code, fn) ?? "";
    const from = body.search(sup);
    if (from === -1 || body.search(post) < from) problems.push(`${where} does not post the repaint after super`);
  };
  after(/\boverride\s+fun\s+onCreate\s*\([^)]*\)/, /\bsuper\s*\.\s*onCreate\s*\(/, /\bHandler\s*\(\s*Looper\s*\.\s*getMainLooper\s*\(\s*\)\s*\)\s*\.\s*post\s*\{\s*repaintChrome\s*\(\s*\)\s*\}/, "onCreate");
  after(/\boverride\s+fun\s+onConfigurationChanged\s*\([^)]*\)/, /\bsuper\s*\.\s*onConfigurationChanged\s*\(/, /\bwindow\s*\.\s*decorView\s*\.\s*post\s*\{\s*repaintChrome\s*\(\s*\)\s*\}/, "onConfigurationChanged");
  const repaint = bodyAfter(code, /\bfun\s+repaintChrome\s*\(\s*\)/) ?? "";
  if (!/^\s*if\s*\(\s*isDestroyed\s*\|\|\s*isFinishing\s*\)\s*return\b/.test(repaint)) problems.push("repaintChrome paints an activity that is going away");
  if (!/\bpaintChrome\s*\(\s*this\s*,[^\n]*\bsavedAppearanceIsLight\s*\(\s*\)\s*\)/.test(repaint)) problems.push("repaintChrome does not paint the theme kept");
  return problems;
}

test("Android puts Pill's theme back on the bars after Capacitor's SystemBars dresses them, at launch and on a configuration change", () => {
  const src = read("android/app/src/main/java/dev/pill/app/MainActivity.kt");
  assert.deepEqual(chromeRepaintProblems(src), []);
  const without = (line) => {
    assert.ok(src.includes(line), line);
    return chromeRepaintProblems(src.replace(line, `// ${line}`));
  };
  assert.deepEqual(without("Handler(Looper.getMainLooper()).post { repaintChrome() }"), ["onCreate does not post the repaint after super"]);
  assert.deepEqual(without("window.decorView.post { repaintChrome() }"), ["onConfigurationChanged does not post the repaint after super"]);
  assert.deepEqual(without("if (isDestroyed || isFinishing) return"), ["repaintChrome paints an activity that is going away"]);
  // SystemBars posts inside super each time, on the main looper as it loads and on the decor view after a change: tasks
  // posted in one place run in the order they were posted.
  const bars = readFileSync(join(CAPACITOR_ANDROID, "plugin/SystemBars.java"), "utf8");
  assert.match(bodyAfter(bars, /\bvoid initSystemBars\(\)/), /getBridge\(\)\.executeOnMainThread\(\(\) -> \{\s*setStyle\(/);
  assert.match(readFileSync(join(CAPACITOR_ANDROID, "Bridge.java"), "utf8"), /void executeOnMainThread\(Runnable runnable\) \{\s*Handler mainHandler = new Handler\(context\.getMainLooper\(\)\);\s*mainHandler\.post\(runnable\);/);
  assert.match(bars, /void handleOnConfigurationChanged\(Configuration newConfig\) \{\s*super\.handleOnConfigurationChanged\(newConfig\);\s*getActivity\(\)\s*\.getWindow\(\)\s*\.getDecorView\(\)\s*\.post\(\(\) -> \{\s*setStyle\(/);
});

/** What is wrong with `setAppearance`: empty when it paints no activity that is going away (Capacitor's `getActivity()`
 *  still answers with one), and resolves whether it painted or not, so the page's promise never hangs. */
export function setAppearanceProblems(src) {
  const body = bodyAfter(kotlinCode(src), /\bfun\s+setAppearance\s*\([^)]*\)/) ?? "";
  const posted = bodyAfter(body, /\bbridge\s*\.\s*executeOnMainThread\b/) ?? "";
  const problems = [];
  const guarded = /\bif\s*\(\s*act\s*!=\s*null\s*&&\s*!\s*act\s*\.\s*isDestroyed\s*&&\s*!\s*act\s*\.\s*isFinishing\s*\)\s*\{\s*paintChrome\s*\(\s*act\s*,[^{}]*\}/;
  if (!guarded.test(posted) || /\bpaintChrome\b/.test(body.replace(guarded, ""))) problems.push("setAppearance paints an activity that is going away");
  // What runs whichever way the guard goes: without what any parentheses or braces hold.
  let always = posted.replace(guarded, ";");
  for (const [held, left] of [[/\([^()]*\)/g, ""], [/\{[^{}]*\}/g, ";"]]) while (always.search(held) !== -1) always = always.replace(held, left);
  if (/\breturn\b/.test(posted) || !/(?:^|[\n;])\s*(?<!\b(?:else|if)\s*)call\s*\.\s*resolve\b/.test(always)) problems.push("setAppearance does not always resolve");
  return problems;
}

test("setAppearance paints no activity that is going away, and resolves all the same", () => {
  const src = read("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt");
  assert.deepEqual(setAppearanceProblems(src), []);
  const guard = "if (act != null && !act.isDestroyed && !act.isFinishing) {";
  const as = (line) => {
    assert.ok(src.includes(guard));
    return setAppearanceProblems(src.replace(guard, line));
  };
  for (const line of ["if (act != null) {", "if (act != null && !act.isDestroyed) {", "if (act != null && !act.isFinishing) {", "if (act != null) { // && !act.isDestroyed && !act.isFinishing"]) assert.deepEqual(as(line), ["setAppearance paints an activity that is going away"], line);
  assert.deepEqual(as(`if (act == null || act.isDestroyed) return@executeOnMainThread\n            ${guard}`), ["setAppearance does not always resolve"]);
  // Only when it did not paint, only when it did, or only on some other condition.
  const end = "\n            }\n            call.resolve(JSObject())\n";
  const at = src.indexOf(end, src.indexOf(guard));
  assert.equal(at, src.indexOf("\n            }\n", src.indexOf(guard)), "the resolve comes right after the guard");
  for (const tail of [
    "\n            } else {\n                call.resolve(JSObject())\n            }\n",
    "\n            } else call.resolve(JSObject())\n",
    "\n            } else\n                call.resolve(JSObject())\n",
    "\n                call.resolve(JSObject())\n            }\n",
    "\n            }\n            if (act == null)\n                call.resolve(JSObject())\n",
    "\n            }\n            if (act == null) {\n                call.resolve(JSObject())\n            }\n",
  ]) assert.deepEqual(setAppearanceProblems(src.slice(0, at) + tail + src.slice(at + end.length)), ["setAppearance does not always resolve"], tail);
  // An `else` of its own takes nothing from a resolve after it.
  assert.deepEqual(setAppearanceProblems(src.replace(guard + src.slice(src.indexOf(guard) + guard.length, at) + end, (whole) => whole.replace(end, `\n            } else {\n                skipped()\n            }${end.slice(end.indexOf("}") + 1)}`))), []);
});

test("iOS asks for no speech recognition and dictates through the microphone only", () => {
  const plist = read("ios/App/App/Info.plist");
  assert.equal(plistValue(plist, "NSSpeechRecognitionUsageDescription"), undefined);
  assert.equal(plistValue(plist, "NSMicrophoneUsageDescription"), "Pill uses the microphone when you dictate a message to your Hub.");
  const plugin = swiftCode(read("ios/PillNativePlugin/PillNativePlugin.swift"));
  assert.doesNotMatch(plugin, /\bimport\s+Speech\b/);
  assert.doesNotMatch(plugin, /\bSFSpeech\w*/);
  // The method the web client calls stays, microphone only, as on Android.
  assert.match(plugin, /\bfunc\s+voiceRequestPermission\s*\(/);
});

test("iOS allows local networking and plain http to the tailnet only, never arbitrary loads, and says why it asks", () => {
  const plist = read("ios/App/App/Info.plist");
  const ats = plistValue(plist, "NSAppTransportSecurity");
  assert.ok(ats, "no NSAppTransportSecurity");
  assert.equal(plistValue(ats, "NSAllowsLocalNetworking"), "<true/>");
  assert.deepEqual(atsProblems(plist), []);
  // A plist that loosens more than that is caught.
  assert.notDeepEqual(atsProblems(plist.replace("<key>NSAllowsLocalNetworking</key>", "<key>NSAllowsArbitraryLoads</key><true/><key>NSAllowsLocalNetworking</key>")), []);
  assert.notDeepEqual(atsProblems(plist.replace("100.64.0.0/10", "0.0.0.0/0")), []);
  assert.equal(plistValue(plist, "NSLocalNetworkUsageDescription"), "Pill uses the local network to connect directly to your Hub on the same Wi-Fi.");
  assert.equal(plistValue(plist, "NSPhotoLibraryAddUsageDescription"), "Pill saves images you choose to your photo library.");
  assert.equal(plistValue(plist, "NSCameraUsageDescription"), "Pill uses the camera to scan pairing codes and attach photos.");
});

/** YAML without its comments: a `#` that starts a line or follows a space, outside quotes. */
const yamlCode = (yml) => yml.replace(/("(?:[^"\\\n]|\\.)*"|'[^'\n]*')|(?<=^|[ \t])#.*$/gm, (_, quoted) => quoted ?? "").replace(/[ \t]+$/gm, "");
/** Every iOS version an XcodeGen spec sets, for the project or a target, comments aside. */
const iosTargets = (yml) =>
  [...yamlCode(yml).matchAll(/\b(?:deploymentTarget|iOS|IPHONEOS_DEPLOYMENT_TARGET(?:\[[^\]]*\])?)["']?\s*:\s*["']?(\d+(?:\.\d+)*)/g)].map((m) => m[1]);
/** Whether an iOS version is 17.4 or later. */
const from17_4 = (version) => {
  const [major, minor = 0] = version.split(".").map(Number);
  return major > 17 || (major === 17 && minor >= 4);
};

/** The iOS version `options.deploymentTarget` sets, whatever platforms are named beside it. */
const projectTarget = (yml) => /^options:\n(?:(?: .*)?\n)*?  deploymentTarget:\n(?:(?:    .*)?\n)*?    iOS: "([\d.]+)"$/m.exec(yamlCode(yml))?.[1];
/** The iOS version `settings.base` sets. */
const baseTarget = (yml) => /^settings:\n  base:\n(?:(?:    .*)?\n)*?    IPHONEOS_DEPLOYMENT_TARGET: "([\d.]+)"$/m.exec(yamlCode(yml))?.[1];
/** The iOS version a Package.swift starts at, written `.iOS("17.4")` or `.iOS(.v18)`, comments aside. */
const packageTarget = (src) => {
  // Found in the code alone, then read from the source: `swiftCode` blanks the text of a string and keeps its place.
  const at = /\bplatforms:\s*\[[^\]]*?\.iOS\(/d.exec(swiftCode(src))?.indices[0][1];
  const [, text, major, minor] = (at !== undefined && /^\s*(?:"([\d.]+)"|\.v(\d+)(?:_(\d+))?)\s*\)/.exec(src.slice(at))) || [];
  return text ?? (major && `${major}.${minor ?? 0}`);
};

test("the app, its extensions and PillCore start at iOS 17.4, and no target below it", () => {
  const yml = read("ios/project.yml");
  const project = projectTarget(yml);
  const base = baseTarget(yml);
  assert.ok(project && from17_4(project), `options.deploymentTarget.iOS: ${project}`);
  assert.ok(base && from17_4(base), `settings.base.IPHONEOS_DEPLOYMENT_TARGET: ${base}`);
  assert.deepEqual(iosTargets(yml).filter((v) => !from17_4(v)), []);
  // A target that sets a lower one of its own is caught, whichever way it is written.
  for (const [line, lower] of [
    ['    deploymentTarget: "17.0"', "17.0"],
    ["    deploymentTarget: { iOS: 16.4 }", "16.4"],
    ['    settings:\n      base:\n        IPHONEOS_DEPLOYMENT_TARGET: "17"', "17"],
  ]) assert.deepEqual(iosTargets(yml.replace("  PillWidgets:\n", (at) => `${at}${line}\n`)).filter((v) => !from17_4(v)), [lower], line);
  const core = packageTarget(read("ios/PillCore/Package.swift"));
  assert.ok(core && from17_4(core), `PillCore: ${core}`);
  // Capacitor's CLI writes the project's major version alone (`cap sync`).
  assert.equal(packageTarget(read("ios/App/CapApp-SPM/Package.swift")), `${project.split(".")[0]}.0`, "CapApp-SPM");
});

test("the iOS floor is read past comments, other platforms and a later version, and a lower one is still caught", () => {
  const options = (lines) => `options:\n  bundleIdPrefix: dev.pill\n  deploymentTarget:\n${lines}\n  developmentLanguage: en\n`;
  const settings = (line) => `settings:\n  base:\n    SWIFT_VERSION: "5.0"\n    ${line}\n`;
  for (const [yml, project, all] of [
    // An older version in a trailing comment is not one the project sets.
    [options('    iOS: "17.4" # was iOS: 16.0'), "17.4", ["17.4"]],
    [options('    # iOS: "16.0"\n    iOS: "17.4"'), "17.4", ["17.4"]],
    // Another platform before it, or after.
    [options('    macOS: "13.0"\n    iOS: "17.4"'), "17.4", ["17.4"]],
    [options('    tvOS: "16.0" # iOS: 15\n\n    iOS: "18.0"\n    macOS: "13.0"'), "18.0", ["18.0"]],
    // Lower ones, still.
    [options('    iOS: "16.0" # iOS: "17.4"'), "16.0", ["16.0"]],
    [options('    macOS: "14.0"\n    iOS: "17.3"'), "17.3", ["17.3"]],
    // None: another platform's is not taken for it, nor one outside the block.
    [options('    macOS: "17.4"'), undefined, []],
    [`${options('    macOS: "17.4"')}targets:\n  App:\n    iOS: "17.4"\n`, undefined, ["17.4"]],
  ]) {
    assert.equal(projectTarget(yml), project, yml);
    assert.deepEqual(iosTargets(yml), all, yml);
  }
  assert.equal(baseTarget(settings('IPHONEOS_DEPLOYMENT_TARGET: "17.4" # 16.0 until the app needed @scope')), "17.4");
  assert.equal(baseTarget(settings('IPHONEOS_DEPLOYMENT_TARGET: "16.0" # not "17.4"')), "16.0");
  assert.equal(baseTarget(settings('# IPHONEOS_DEPLOYMENT_TARGET: "17.4"')), undefined);
  // A `#` inside quotes, or inside a word, starts no comment.
  assert.deepEqual(iosTargets('a: "x # y"\nb: c#d\ndeploymentTarget: { note: "#", iOS: "16.4" }\n'), ["16.4"]);

  const core = (platforms) => `let package = Package(\n    name: "PillCore",\n    platforms: ${platforms},\n    products: [])\n`;
  for (const [platforms, version, ok] of [
    ['[.iOS("17.4"), .macOS(.v13)]', "17.4", true],
    ["[.macOS(.v13), .iOS(.v18)]", "18.0", true],
    ["[.iOS(.v26)]", "26.0", true],
    ['[.iOS("17.4") /* was .iOS(.v16) */]', "17.4", true],
    ['[\n        // .iOS(.v18)\n        .iOS("16.0"),\n    ]', "16.0", false],
    // `.v17` is 17.0.
    ["[.iOS(.v17)]", "17.0", false],
    ["[.iOS(.v16)] /* .iOS(.v18) */", "16.0", false],
  ]) {
    assert.equal(packageTarget(core(platforms)), version, platforms);
    assert.equal(from17_4(version), ok, platforms);
  }
  assert.equal(packageTarget(core("[.macOS(.v13)]")), undefined);
});

test("the QR scanner keeps its preview upright in every orientation", () => {
  const plugin = swiftCode(read("ios/PillNativePlugin/PillNativePlugin.swift"));
  const scanner = bodyAfter(plugin, /\bclass\s+QRScannerViewController\b/);
  assert.ok(scanner);
  assert.match(scanner, /\bAVCaptureDevice\s*\.\s*RotationCoordinator\s*\(/);
  // The angle the coordinator starts at is applied too, not only later changes.
  assert.match(scanner, /observe\s*\(\s*\\\.videoRotationAngleForHorizonLevelPreview\s*,\s*options\s*:\s*\[\s*\.initial\s*,\s*\.new\s*\]/);
  assert.match(scanner, /\.videoRotationAngle\s*=/);
  assert.match(bodyAfter(scanner, /\bfunc\s+viewDidLayoutSubviews\s*\(\s*\)/) ?? "", /\bapplyRotation\s*\(\s*\)/);
  assert.match(bodyAfter(scanner, /\bfunc\s+viewWillTransition\s*\(/) ?? "", /\bapplyRotation\s*\(\s*\)/);
});

test("a dismiss in the notification service never relies on empty content", () => {
  const code = swiftCode(read("ios/PillNotificationService/NotificationService.swift"));
  const dismiss = bodyAfter(code, /\bfunc\s+dismiss\s*\(/);
  assert.ok(dismiss);
  assert.match(dismiss, /\bPushPresentation\s*\.\s*dismissArrivedAsAlert\s*\(/);
  assert.doesNotMatch(dismiss, /\bUNMutableNotificationContent\s*\(\s*\)/);
});

test("Android strips the advertising id and declares optional hardware", () => {
  const manifest = read("android/app/src/main/AndroidManifest.xml");
  assert.match(manifest, /xmlns:tools="http:\/\/schemas\.android\.com\/tools"/);
  assert.match(manifest, /<uses-permission\s+android:name="com\.google\.android\.gms\.permission\.AD_ID"\s+tools:node="remove"\s*\/>/);
  for (const feature of ["android.hardware.camera", "android.hardware.camera.autofocus", "android.hardware.microphone"]) {
    const re = new RegExp(String.raw`<uses-feature\s+android:name="${feature.replaceAll(".", "\\.")}"\s+android:required="false"\s*/>`);
    assert.match(manifest, re, feature);
  }
});

test("R8 keeps what the manifest and Capacitor reach by name", () => {
  const rules = read("android/app/proguard-rules.pro")
    .split("\n")
    .filter((l) => !l.trim().startsWith("#"))
    .join("\n");
  for (const cls of ["SyncWorker", "PillFirebaseMessagingService", "QuickApproveReceiver", "PillNativePlugin", "share.ShareTargetActivity"]) {
    assert.match(rules, new RegExp(String.raw`-keep[^\n]*\bdev\.pill\.app\.${cls}\b`), cls);
  }
  assert.match(rules, /-keep[^\n]*com\.google\.crypto\.tink\./);
  assert.match(rules, /-keep[^\n]*org\.json\./);
  assert.match(rules, /@com\.getcapacitor\.annotation\.CapacitorPlugin/);
  assert.match(rules, /@com\.getcapacitor\.PluginMethod/);
});

test("the Android build makes an App Bundle and checks 16 KB page alignment", () => {
  const script = read("scripts/build-android.sh");
  assert.match(script, /Pill\.aab/);
  assert.match(script, /PILL_ANDROID_FORMAT/);
  assert.match(script, /check-elf-alignment\.sh/);
  const check = read("scripts/check-elf-alignment.sh");
  assert.match(check, /16384/);
  assert.match(check, /libimage_processing_util_jni\.so/);
});

test("the share extension saves and confirms, never opening Pill through the responder chain", () => {
  const code = swiftCode(read("ios/PillShareExtension/ShareViewController.swift"));
  assert.doesNotMatch(code, /\bunsafeBitCast\b/);
  assert.doesNotMatch(code, /openURL|NSSelectorFromString|\.open\s*\(/);
  assert.match(code, /\bShareInbox\s*\.\s*save\s*\(/);
  assert.match(code, /\bUTType\s*\.\s*propertyList\b/);
  assert.match(code, /\bNSExtensionJavaScriptPreprocessingResultsKey\b/);
  assert.match(code, /\bUTType\s*\.\s*url\b/);
  assert.match(code, /\bUTType\s*\.\s*plainText\b/);
  assert.match(code, /\bcompleteRequest\s*\(/);
  // The sheet the extension hosts (SwiftUI) holds to the same: nothing in the extension opens anything.
  const sheet = swiftCode(read("ios/PillShareExtension/ShareSheetView.swift"));
  assert.doesNotMatch(sheet, /\bunsafeBitCast\b/);
  assert.doesNotMatch(sheet, /openURL|NSSelectorFromString|\.open\s*\(|\bimport\s+Speech\b/);
  const plist = read("ios/PillShareExtension/Info.plist");
  assert.equal(plistValue(plist, "NSExtensionJavaScriptPreprocessingFile"), "SharePreprocessing");
  // A declarative activation rule (never TRUEPREDICATE, which App Review refuses): words, links, a Safari page,
  // pictures and files, each capped.
  const rule = plistValue(plist, "NSExtensionActivationRule");
  assert.ok(rule && rule.startsWith("<dict>"), "NSExtensionActivationRule is a dictionary");
  assert.doesNotMatch(plist, /TRUEPREDICATE/);
  const counts = Object.fromEntries([...rule.matchAll(/<key>NSExtensionActivation(\w+)<\/key>\s*<(?:integer>(\d+)<\/integer|(true)\/)>/g)].map((m) => [m[1], m[2] ? Number(m[2]) : true]));
  assert.deepEqual(counts, { SupportsText: true, SupportsWebURLWithMaxCount: 5, SupportsWebPageWithMaxCount: 1, SupportsImageWithMaxCount: 10, SupportsFileWithMaxCount: 10 });
  const js = read("ios/PillShareExtension/SharePreprocessing.js");
  assert.match(js, /var ExtensionPreprocessingJS\s*=/);
  assert.match(js, /completionFunction\(\{\s*url:/);
  // Bundled as a resource, never compiled as a source.
  const project = read("ios/project.yml");
  assert.match(project, /- path: \.\.\/PillShareExtension\/SharePreprocessing\.js\n\s+buildPhase: resources/);
  // A page without a web address falls through to the same attachment's link or text.
  const loop = bodyAfter(code, /\bfor\s+provider\s+in\b/) ?? "";
  assert.match(loop, /\bif\s+ShareInbox\s*\.\s*pageHasWebAddress\s*\(\s*page\s*\)\s*\{\s*continue\s*\}/);
  assert.doesNotMatch(loop, /\}\s*else\s+if\s+url\s*==\s*nil/, "the link must not be an else of the page");
  // The outcome is SwiftUI in Pill's tones (`ShareOutcomeView`): the Saved pill, 20 in from both edges for large text
  // and 10 above the bottom safe area, goes away by itself; a message sheet stays until Close.
  assert.match(code, /\bShareOutcomeView\s*\(\s*outcome\s*:/);
  assert.match(code, /guard\s+outcome\s*\.\s*dismissesItself\s+else\s*\{\s*return\s*\}\s*DispatchQueue\s*\.\s*main\s*\.\s*asyncAfter/);
  assert.match(sheet, /struct\s+ShareOutcomeView\s*:\s*View\b/);
  assert.match(sheet, /\.padding\(\.horizontal, 20\)\s*\.padding\(\.bottom, 10\)/);
  // Saved: the extension tells a Pill already in the front, by the App Group-scoped Darwin notification.
  // (and keeps a save to a project as the newest recent, `share.recents`, right after)
  assert.match(code, /if\s+outcome\s*==\s*\.saved\s*\{\s*Self\s*\.\s*announceSaved\s*\(\s*\)\s*(\}|try\?\s*ShareRecents\s*\.\s*record\s*\()/);
  assert.match(code, /\bCFNotificationCenterPostNotification\s*\(\s*CFNotificationCenterGetDarwinNotifyCenter\s*\(\s*\)/);
  assert.match(code, /\bShareInbox\s*\.\s*savedNotificationName\s*\(/);
  // Pill takes a waiting share when it loads, comes to the front, or hears the extension.
  const plugin = swiftCode(read("ios/PillNativePlugin/PillNativePlugin.swift"));
  assert.match(bodyAfter(plugin, /\bfunc\s+didBecomeActive\s*\(/) ?? "", /\bofferPendingShare\s*\(\s*\)/);
  assert.match(bodyAfter(plugin, /\bfunc\s+offerPendingShare\s*\(\s*\)/) ?? "", /\bPendingShare\s*\.\s*isWaiting\s*\(/);
  const load = bodyAfter(plugin, /\boverride\s+public\s+func\s+load\s*\(\s*\)/) ?? "";
  const linked = load.search(/PillLinks\s*\.\s*shared\s*\.\s*plugin\s*=\s*self/);
  const offered = load.search(/(^|[^.\w])offerPendingShare\s*\(\s*\)\s*$/m);
  assert.ok(linked !== -1 && offered > linked, "load() offers the waiting share after PillLinks knows the plugin");
  assert.match(load, /\bCFNotificationCenterAddObserver\s*\(\s*CFNotificationCenterGetDarwinNotifyCenter\s*\(\s*\)/);
  assert.match(bodyAfter(plugin, /\bdeinit\b/) ?? "", /\bCFNotificationCenterRemoveEveryObserver\s*\(/);
  assert.match(plugin, /\bShareInbox\s*\.\s*savedNotificationName\s*\(\s*appGroup\s*:\s*AppGroupKeychain\s*\.\s*accessGroup\s*\)/);
});

test("Android takes shares in its own sheet, reads only content another app grants, and keeps files out of the vault", () => {
  const manifest = read("android/app/src/main/AndroidManifest.xml").replace(/<!--[\s\S]*?-->/g, "");
  const activities = [...manifest.matchAll(/<activity\b[\s\S]*?<\/activity>|<activity\b[^>]*\/>/g)].map((m) => m[0]);
  const main = activities.find((a) => /android:name="\.MainActivity"/.test(a)) ?? "";
  const share = activities.find((a) => /android:name="\.share\.ShareTargetActivity"/.test(a)) ?? "";
  // One "Pill" in the share sheet: MainActivity takes no SEND any more.
  assert.doesNotMatch(main, /android\.intent\.action\.SEND/);
  assert.match(share, /android:exported="true"/);
  assert.match(share, /android:excludeFromRecents="true"/);
  assert.match(share, /android:taskAffinity=""/);
  assert.match(share, /android\.intent\.action\.SEND"/);
  assert.match(share, /android\.intent\.action\.SEND_MULTIPLE"/);
  for (const mime of ["text/plain", "image/*", "application/pdf", "audio/*"]) assert.ok(share.includes(`android:mimeType="${mime}"`), mime);
  // The staged files are never something the app's FileProvider hands out.
  assert.doesNotMatch(read("android/app/src/main/res/xml/file_paths.xml"), /pill-share-inbox/);
  const activity = kotlinCode(read("android/app/src/main/java/dev/pill/app/share/ShareTargetActivity.kt"));
  const readable = bodyAfter(activity, /\bprivate\s+fun\s+readable\s*\(/) ?? "";
  assert.match(readable, /\buri\s*\.\s*scheme\s*!=\s*ContentResolver\s*\.\s*SCHEME_CONTENT\b/, "content:// only, never file://");
  assert.match(readable, /\bresolveContentProvider\s*\(/, "never one of Pill's own providers");
  // Pill opens on pill://share; the extras another app sends are read one at a time.
  assert.match(activity, /\bFLAG_ACTIVITY_NEW_TASK\s+or\s+Intent\s*\.\s*FLAG_ACTIVITY_CLEAR_TOP\s+or\s+Intent\s*\.\s*FLAG_ACTIVITY_SINGLE_TOP\b/);
  const plugin = kotlinCode(read("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt"));
  for (const m of ["getPendingShare", "shareFileReadChunk", "shareFileRelease", "syncShareTargets", "getPendingIntent"]) {
    assert.match(plugin, new RegExp(String.raw`@PluginMethod\s+fun\s+${m}\s*\(`), m);
  }
  // A link the app opens on is a VIEW link only: what is shared in arrives through the sheet, as pill://share.
  const linkFrom = /\bprivate\s+fun\s+linkFrom\s*\([^)]*\)[^=]*=([\s\S]*?)\n\n/.exec(plugin)?.[1] ?? "";
  assert.match(linkFrom, /\bACTION_VIEW\b/);
  assert.doesNotMatch(linkFrom, /\bACTION_SEND\b/, "MainActivity's plugin no longer takes SEND");
});

test("Android keeps Capacitor's main-frame, origin-checked bridge (no legacy JavaScript interface)", () => {
  // Capacitor Android 9.2.1 gates androidBridge on isMainFrame and the allowed origins through addWebMessageListener;
  // useLegacyBridge falls back to addJavascriptInterface, which every frame (a sandboxed HtmlView too) can call.
  const config = read("capacitor.config.ts")
    .split("\n")
    .filter((l) => !l.trim().startsWith("//"))
    .join("\n");
  assert.doesNotMatch(config, /useLegacyBridge/);
  const generated = join(MOBILE, "android/app/src/main/assets/capacitor.config.json");
  if (existsSync(generated)) assert.notEqual(JSON.parse(readFileSync(generated, "utf8")).android?.useLegacyBridge, true);
});

test("iOS declares its standard encryption and the relay's anonymous analytics", () => {
  const plist = read("ios/App/App/Info.plist");
  assert.equal(plistValue(plist, "ITSAppUsesNonExemptEncryption"), "<false/>");
  const privacy = read("ios/App/App/PrivacyInfo.xcprivacy");
  assert.equal(plistValue(privacy, "NSPrivacyTracking"), "<false/>");
  const types = [...privacy.matchAll(/<key>NSPrivacyCollectedDataType<\/key>\s*<string>([^<]+)<\/string>([\s\S]*?)<\/dict>/g)];
  assert.deepEqual(types.map((m) => m[1]).sort(), ["NSPrivacyCollectedDataTypeCoarseLocation", "NSPrivacyCollectedDataTypeOtherUsageData"]);
  for (const [, , rest] of types) {
    assert.match(rest, /<key>NSPrivacyCollectedDataTypeLinked<\/key>\s*<false\/>/);
    assert.match(rest, /<key>NSPrivacyCollectedDataTypeTracking<\/key>\s*<false\/>/);
    assert.match(rest, /<key>NSPrivacyCollectedDataTypePurposes<\/key>\s*<array>\s*<string>NSPrivacyCollectedDataTypePurposeAnalytics<\/string>\s*<\/array>/);
  }
});

/**
 * What both build scripts read the apps' versions from, in the copy at `root`, and what they hold an app that ships to: the
 * guard itself, over the registries copied there and this checkout's own sources, which are linked and never written to.
 */
function nativeVersions(root) {
  for (const dir of ["pill/mobile/scripts", "pill/mobile/android/app", "pill/scripts"]) mkdirSync(join(root, dir), { recursive: true });
  for (const name of ["scripts/native-version.sh", ...REGISTRIES]) copyFileSync(join(MOBILE, name), join(root, "pill/mobile", name));
  // As it is once the version the apps are at may ship: this checkout may only have begun it.
  writeFileSync(join(root, "pill/mobile/native-shells.json"), JSON.stringify({ ...SHELLS, shells: { ...SHELLS.shells, [NOW]: SHELLS.shells[NOW] ?? bridge() } }));
  for (const path of ["pill/scripts/check-mobile-ota-compat.mjs", "pill/mobile/ios", "pill/mobile/android/app/src", "pill/mobile/capacitor.config.ts", "pill/mobile/package.json"]) symlinkSync(join(MOBILE, "../..", path), join(root, path));
}
const REGISTRIES = ["ota-compat.json", "bridge-contract.json", "native-shells.json"];
const [COMPAT, CONTRACT, SHELLS] = REGISTRIES.map((name) => JSON.parse(read(name)));
const NOW = COMPAT.current_native_version;
/** `ota-compat.json` with an oldest app newer than a build that says no version. */
const RAISED = JSON.stringify({ ...COMPAT, min_native_version: NOW });
/** The version after the one the apps are at, and the registries once it is begun: with its bridge written down as `entry` makes it, or not. */
const NEXT = NOW.replace(/\d+$/, (n) => Number(n) + 1);
const begun = (entry = null) => ({
  "pill/mobile/ota-compat.json": JSON.stringify({ ...COMPAT, current_native_version: NEXT }),
  "pill/mobile/native-shells.json": JSON.stringify({ ...SHELLS, shells: { ...SHELLS.shells, ...(entry && { [NEXT]: entry }) } }),
});
/** The bridge `bridge-contract.json` gives each app, as `native-shells.json` keeps one; `change` alters it. */
const bridge = (change = () => {}) => {
  const names = (kind, platform) => Object.entries(CONTRACT[kind]).filter(([, e]) => e.platforms.includes(platform)).map(([n]) => n);
  const kept = { commit: "ab".repeat(20), ...Object.fromEntries(["ios", "android"].map((p) => [p, { methods: names("methods", p), events: names("events", p) }])) };
  change(kept);
  return kept;
};
/** Why a build of NEXT stops, by what of its registries was not brought up to it. */
const UNKEPT = [
  [{}, new RegExp(`version ${NEXT} is not ${NOW}, the version an app that ships is of \\(current_native_version in ota-compat\\.json\\)`.replace(/(\d)\.(?=\d)/g, "$1\\."))],
  [begun(), /native-shells\.json: no \d+\.\d+\.\d+, the app being built: add its bridge/],
  [begun(bridge((b) => b.ios.methods.splice(b.ios.methods.indexOf("shareOut"), 1))), /\.ios\.methods lacks shareOut, which the app being built has/],
  [begun(bridge((b) => b.android.events.push("oldEvent"))), /\.android\.events has oldEvent, which the app being built does not/],
];

/** A stand-in for the brand icon gate in the copy at `root`: says it ran, and fails when `STUB_ICONS` is `off`. */
function brandIconGate(root) {
  mkdirSync(join(root, "pill/scripts"), { recursive: true });
  writeFileSync(join(root, "pill/scripts/check-brand-icons.mjs"), 'console.log("brand icons checked", ...process.argv.slice(2));\nif (process.env.STUB_ICONS === "off") process.exit(1);\n');
}

test("each app's build runs the brand icon gate first, and stops when it fails", (t) => {
  for (const build of [(env) => iosBuild(t, { env }), (env) => androidBuild(t, [], env)]) {
    const good = build({});
    assert.equal(good.status, 0, good.output);
    assert.ok(good.output.indexOf("brand icons checked\n") < good.output.indexOf("==> Syncing the web build"), good.output);
    const off = build({ STUB_ICONS: "off" });
    assert.equal(off.status, 1, off.output);
    assert.match(off.output, /the brand icon gate failed/);
    assert.doesNotMatch(off.output, /==> Syncing/);
    assert.ok(!off.calls?.length && !off.gradle && !off.built?.length, "nothing built");
  }
  // The mobile checks run the same gate, with nothing left out.
  assert.match(read("scripts/boat-mobile-check.sh"), /^  node "\$PILL\/scripts\/check-brand-icons\.mjs"$/m);
});

// `build-ios-ipa.sh`, run in a copy of its folders with stand-ins for the macOS tools.

/** Runs the script with `args` and `env` (over a clean environment), from the folder above pill/ and by its relative
 *  path with `relative`; `files` are written there first, by path; `bare` leaves out what only a build needs (Xcode's
 *  tools, the web build, Capacitor). The signatures `codesign` reads carry `STUB_APP_GROUP`, but for the bundle named
 *  in `STUB_OMIT_APP_GROUP` (none at all) or `STUB_WRONG_APP_GROUP` (`<group>.other`), in the archive and the .ipa, or
 *  `STUB_EXPORT_OMIT_APP_GROUP`, in the .ipa alone; `STUB_UNSIGNED` has no signature, `STUB_MISSING` is not there;
 *  `STUB_ENTITLEMENTS` is what `codesign` prints as every bundle's entitlements. `realUnzip` unpacks with this
 *  machine's own unzip, not the stand-in.
 *  `calls` are xcodebuild's arguments, call by call; `plists` the export options by method; `file` reads what it left,
 *  by path from pill/mobile, or null. */
function iosBuild(t, { args = [], env = {}, failMethod = "", files = {}, relative = false, bare = false, realUnzip = false } = {}) {
  const root = mkdtempSync(join(tmpdir(), "pill-ios-build-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const mobile = join(root, "pill/mobile");
  for (const dir of ["pill/mobile/scripts", "bin", "calls", "tmp"]) mkdirSync(join(root, dir), { recursive: true });
  if (!bare) {
    for (const dir of ["pill/mobile/node_modules/@capacitor/ios", "pill/client/app/dist"]) mkdirSync(join(root, dir), { recursive: true });
    writeFileSync(join(root, "pill/client/app/dist/index.html"), "");
    writeFileSync(join(root, "pill/client/app/dist/pill-build.json"), STAMP);
  }
  mkdirSync(join(root, "pill/crates/release/keys"), { recursive: true });
  for (const name of ["root", "redpill-root"]) writeFileSync(join(root, `pill/crates/release/keys/${name}.json`), `the ${name}\n`);
  writeFileSync(join(root, "key.p8"), "KEY-CONTENTS");
  copyFileSync(join(MOBILE, "scripts/build-ios-ipa.sh"), join(mobile, "scripts/build-ios-ipa.sh"));
  brandIconGate(root);
  nativeVersions(root);
  for (const [rel, text] of Object.entries(files)) {
    mkdirSync(join(root, rel, ".."), { recursive: true });
    writeFileSync(join(root, rel), text);
  }
  const tool = (name, body) => writeFileSync(join(root, "bin", name), `#!/usr/bin/env bash\n${body}\n`, { mode: 0o755 });
  tool("uname", "echo Darwin");
  // The app and its extensions, as folders in $1, with the update channel xcodebuild was given and the root npm's sync put there.
  tool("bundles", `mkdir -p "$1/App.app/PlugIns/"{PillNotificationService,PillShareExtension,PillWidgets}.appex
version="$(cat "$HOME/said-version" 2>/dev/null || echo 1.0)" build="$(cat "$HOME/said-build" 2>/dev/null || echo 1)"
said="$(cat "$HOME/said-channel" 2>/dev/null || echo stable)" root="$(cat "$HOME/synced-channel" 2>/dev/null || true)"
printf '<plist version="1.0"><dict><key>PillOtaEnabled</key><%s/><key>PillOtaReleasesBase</key><string>%s</string><key>PillOtaChannel</key><string>%s</string><key>CFBundleShortVersionString</key><string>%s</string><key>CFBundleVersion</key><string>%s</string></dict></plist>' "\${STUB_OTA_ENABLED:-true}" "\${STUB_OTA_BASE:-https://releases.pill.dev}" "\${STUB_SAID_CHANNEL:-$said}" "$version" "$build" >"$1/App.app/Info.plist"
[[ "\${STUB_ROOT:-$root}" == redpill ]] && root=redpill-root || root=root
cp "$HOME/pill/crates/release/keys/$root.json" "$1/App.app/pill-ota-root.json"
[[ -z "\${STUB_MISSING:-}" ]] || find "$1" -depth -name "$STUB_MISSING" -exec rm -r {} \\;`);
  // As the real one: the entitlements on stdout (nothing when there are none), the rest on stderr.
  tool("codesign", `bundle="\${@: -1}" name="$(basename "\${@: -1}")"
[[ -d "$bundle" && "$name" != "\${STUB_UNSIGNED:-}" ]] || { echo "$bundle: code object is not signed at all" >&2; exit 1; }
echo "Executable=$bundle/x" >&2
[[ "$*" == "-d --entitlements - --xml $bundle" ]] || exit 0
[[ -z "\${STUB_ENTITLEMENTS:-}" ]] || { printf '%s' "$STUB_ENTITLEMENTS"; exit 0; }
[[ "$name" != "\${STUB_OMIT_APP_GROUP:-}" ]] || exit 0
[[ "$name" != "\${STUB_EXPORT_OMIT_APP_GROUP:-}" || "$bundle" == *.xcarchive/* ]] || exit 0
group="\${STUB_APP_GROUP:-group.dev.pill.app}"
[[ "$name" != "\${STUB_WRONG_APP_GROUP:-}" ]] || group="$group.other"
cat <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>application-identifier</key><string>TEAM123456.dev.pill.app</string><key>com.apple.security.application-groups</key><array><string>$group</string></array></dict></plist>
EOF`);
  // Unpacks what the export stand-in wrote, "built", as the app; anything else is no zip.
  if (!realUnzip) tool("unzip", `[[ "$1 $3" == "-q -d" ]] && grep -qx built "$2" || exit 9
bundles "$4/Payload"`);
  if (!bare) {
    tool("npm", 'printf %s "$PILL_OTA_CHANNEL" >"$HOME/synced-channel"');
    tool("xcodegen", "exit 0");
    // Records its arguments, then does as an archive does, or an export: writes App.ipa, or nothing for an upload.
    tool("xcodebuild", `printf '%s\\0' "$@" >"$STUB_CALLS/$(ls "$STUB_CALLS" | wc -l | tr -d ' ')"
if [[ "$1" == archive ]]; then
  for arg in "$@"; do
    case "$arg" in
      PILL_OTA_CHANNEL=*) printf %s "\${arg#*=}" >"$HOME/said-channel" ;;
      MARKETING_VERSION=*) printf %s "\${arg#*=}" >"$HOME/said-version" ;;
      CURRENT_PROJECT_VERSION=*) printf %s "\${arg#*=}" >"$HOME/said-build" ;;
    esac
  done
  while [[ "$1" != -archivePath ]]; do shift; done
  exec bundles "$2/Products/Applications"
fi
while [[ $# -gt 0 ]]; do
  case "$1" in -exportPath) out="$2" ;; -exportOptionsPlist) plist="$2" ;; esac
  shift
done
[[ -z "$STUB_FAIL_METHOD" ]] || ! grep -q "<string>$STUB_FAIL_METHOD</string>" "$plist" || exit 70
mkdir -p "$out"
grep -q '<string>upload</string>' "$plist" || echo built >"$out/App.ipa"`);
  }
  const run = spawnSync("bash", [join(relative ? "pill/mobile" : mobile, "scripts/build-ios-ipa.sh"), ...args], {
    cwd: root,
    encoding: "utf8",
    env: { PATH: `${join(root, "bin")}:${process.env.PATH}`, HOME: root, TMPDIR: join(root, "tmp"), STUB_CALLS: join(root, "calls"), STUB_FAIL_METHOD: failMethod, PILL_IOS_TEAM_ID: "TEAM123456", ...env },
  });
  const calls = readdirSync(join(root, "calls")).sort().map((n) => readFileSync(join(root, "calls", n), "utf8").split("\0").slice(0, -1));
  const file = (rel) => (existsSync(join(mobile, rel)) ? readFileSync(join(mobile, rel), "utf8") : null);
  const plists = Object.fromEntries(["release-testing", "ad-hoc", "app-store-connect"].map((m) => [m, file(`build/ios/ExportOptions-${m}.plist`)]).filter(([, xml]) => xml !== null));
  assert.deepEqual(readdirSync(join(root, "tmp")), [], "nothing unpacked is left behind");
  return { status: run.status, output: run.stdout + run.stderr, calls, plists, file, root, mobile };
}

/** The argument after `flag`, or undefined. */
const after = (call, flag) => (call.includes(flag) ? call[call.indexOf(flag) + 1] : undefined);

const ASC = { PILL_ASC_API_KEY_PATH: "key.p8", PILL_ASC_API_KEY_ID: "KEYID12345", PILL_ASC_API_ISSUER_ID: "issuer-uuid" };
const MANUAL = {
  PILL_IOS_SIGN_IDENTITY: "Apple Distribution: Example (TEAM123456)",
  PILL_IOS_PROFILE_APP: "Pill & App",
  PILL_IOS_PROFILE_NOTIF: "Pill Notifications",
  PILL_IOS_PROFILE_SHARE: "Pill Share",
  PILL_IOS_PROFILE_WIDGETS: "Pill Widgets",
};

test("the iOS build is ad hoc by default, exactly as before the App Store options", (t) => {
  const b = iosBuild(t);
  assert.equal(b.status, 0, b.output);
  const out = join(b.mobile, "build/ios");
  assert.deepEqual(b.calls, [
    ["archive", "-project", join(b.mobile, "ios/App/App.xcodeproj"), "-scheme", "App", "-configuration", "Release", "-destination", "generic/platform=iOS", "-archivePath", join(out, "Pill.xcarchive"), "-allowProvisioningUpdates", "DEVELOPMENT_TEAM=TEAM123456", "PILL_IOS_BUNDLE_ID=dev.pill.app", "PILL_IOS_APP_GROUP=group.dev.pill.app", "PILL_OTA_CHANNEL=stable", `MARKETING_VERSION=${NOW}`],
    ["-exportArchive", "-archivePath", join(out, "Pill.xcarchive"), "-exportPath", join(out, "export"), "-exportOptionsPlist", join(out, "ExportOptions-release-testing.plist"), "-allowProvisioningUpdates"],
  ]);
  assert.deepEqual(b.plists, {
    "release-testing": `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key>
	<string>release-testing</string>
	<key>teamID</key>
	<string>TEAM123456</string>
	<key>signingStyle</key>
	<string>automatic</string>
	<key>compileBitcode</key>
	<false/>
	<key>thinning</key>
	<string>&lt;none&gt;</string>
</dict>
</plist>
`,
  });
  assert.equal(b.file("build/ios/Pill.ipa"), "built\n");
});

/** A web build made without PILL_APP_VERSION. */
const UNVERSIONED = { "pill/client/app/dist/pill-build.json": '{"commit":null,"dirty":null,"app_version":""}\n' };

test("a dogfood build takes its in-app updates from redpill under its root alone, and every other from stable", (t) => {
  const dogfood = iosBuild(t, { args: ["--ota-channel", "redpill"] });
  assert.equal(dogfood.status, 0, dogfood.output);
  assert.ok(dogfood.calls[0].includes("PILL_OTA_CHANNEL=redpill"));
  assert.match(dogfood.output, /takes in-app UI updates from redpill/);
  assert.doesNotMatch(dogfood.output, /warning/);
  // A channel left in the environment changes no build.
  for (const args of [[], ["--app-store"], ["--ota-channel", "stable"]]) {
    const b = iosBuild(t, { args, env: { PILL_OTA_CHANNEL: "redpill" } });
    assert.equal(b.status, 0, b.output);
    assert.ok(b.calls[0].includes("PILL_OTA_CHANNEL=stable"));
    assert.match(b.output, /takes in-app UI updates from stable/);
  }
  // The app itself is read: another channel in it, or another's root, is never exported.
  for (const [env, why] of [[{ STUB_SAID_CHANNEL: "redpill" }, /from redpill, not stable/], [{ STUB_ROOT: "redpill" }, /does not hold the stable channel's root/],
    [{ STUB_OTA_ENABLED: "false" }, /PillOtaEnabled is not true/], [{ STUB_OTA_BASE: "https://releases.pill.dev.example" }, /PillOtaReleasesBase is 'https:\/\/releases\.pill\.dev\.example'/]]) {
    const b = iosBuild(t, { args: ["--app-store"], env });
    assert.deepEqual([b.status, b.calls.length, b.file("build/ios/Pill-AppStore.ipa")], [1, 1, null], b.output);
    assert.match(b.output, why);
  }
});

test("a build that ships says its web client's version, or it could never take an update", (t) => {
  const store = { PILL_IOS_BUILD_NUMBER: "42" };
  for (const how of [{}, { args: ["--ota-channel", "redpill"] }, { args: ["--app-store"] }, { args: ["--app-store", "--upload"], env: store }, { env: { ...store, PILL_IOS_EXPORT_METHOD: "app-store-connect", PILL_IOS_UPLOAD: "1" } }]) {
    const b = iosBuild(t, { ...how, files: UNVERSIONED });
    assert.deepEqual([b.status, b.calls.length], [1, 0], JSON.stringify(how));
    assert.match(b.output, /build pill\/client\/app with PILL_APP_VERSION set/);
  }

  for (const [args, env] of [[["--bundle"], {}], [["--aab"], {}], [[], { PILL_ANDROID_FORMAT: "aab" }], [["--ota-channel", "redpill"], {}], [[], KEYSTORE]]) {
    const b = androidBuild(t, args, { ...env, STUB_UNVERSIONED: "1" });
    assert.deepEqual([b.status, b.gradle], [1, undefined], args.join(" "));
    assert.match(b.output, /build pill\/client\/app with PILL_APP_VERSION set/);
  }
  const local = androidBuild(t, [], { STUB_UNVERSIONED: "1" });
  assert.equal(local.status, 0, local.output);
  assert.match(local.output, /warning: the web build does not say its version/);
  // foss takes no updates, so it has nothing to say.
  const foss = androidBuild(t, ["--flavor", "foss", "--bundle"], { STUB_UNVERSIONED: "1" });
  assert.equal(foss.status, 0, foss.output);
  assert.doesNotMatch(foss.output, /does not say its version/);
});

test("a built play app is read for the channel it takes updates from, a foss one for any updater", (t) => {
  const dex = (channel) => realZip({ "classes.dex": otaRoot(channel) });
  const redpill = androidBuild(t, ["--ota-channel", "redpill"], {}, dex("redpill"));
  assert.equal(redpill.status, 0, redpill.output);
  assert.match(redpill.output, /in-app updates from redpill, under its 1 keys alone/);
  for (const [args, apk, why] of [
    [[], dex("redpill"), /it lacks the stable key yubikey-primary[\s\S]*it holds the redpill key redpill-release-primary/],
    [["--bundle"], dex("redpill"), /is no stable build/],
    [["--ota-channel", "redpill"], dex("stable"), /it holds the stable key yubikey-web-backup/],
    [[], realZip({ "classes.dex": otaRoot("stable"), "classes2.dex": otaRoot("redpill") }), /it holds the redpill key/],
  ]) {
    const b = androidBuild(t, args, {}, apk);
    assert.equal(b.status, 1, args.join(" "));
    assert.match(b.output, why);
    assert.match(b.output, /does not take in-app updates from/);
  }
  for (const [text, why] of [
    ["Ldev/pill/app/OtaManager;", /names 1 updater classes: dev\/pill\/app\/OtaManager/],
    ["Ldev/pill/app/OtaZip$Entry;", /updater classes/],
    ["https://releases.pill.dev/", /names an updater's address: releases\.pill\.dev/],
    ["https://release-assets.githubusercontent.com/", /updater's address/],
    ["https://objects.githubusercontent.com/", /updater's address/],
  ]) {
    const b = androidBuild(t, ["--flavor", "foss"], {}, realZip({ "classes.dex": text }));
    assert.equal(b.status, 1, text);
    assert.match(b.output, why);
  }
  const seam = androidBuild(t, ["--flavor", "foss"], {}, realZip({ "classes.dex": "Ldev/pill/app/OtaBridge; Ldev/pill/app/OtaBridge$DefaultImpls; Ldev/pill/app/OtaBridgeKt; Ldev/pill/app/PillOta;" }));
  assert.equal(seam.status, 0, seam.output);
});

test("an older Xcode still gets the ad-hoc method; a failed App Store export is not tried again", (t) => {
  const old = iosBuild(t, { failMethod: "release-testing" });
  assert.equal(old.status, 0, old.output);
  assert.deepEqual(Object.keys(old.plists), ["release-testing", "ad-hoc"]);
  assert.equal(old.file("build/ios/Pill.ipa"), "built\n");
  const store = iosBuild(t, { args: ["--app-store", "--upload"], env: { PILL_IOS_BUILD_NUMBER: "42" }, failMethod: "app-store-connect" });
  assert.equal(store.status, 1);
  assert.equal(store.calls.length, 2, "one archive, one export");
});

test("--app-store exports for App Store Connect, and --upload sends it", (t) => {
  for (const how of [{ args: ["--app-store"] }, { env: { PILL_IOS_EXPORT_METHOD: "app-store-connect" } }]) {
    const b = iosBuild(t, how);
    assert.equal(b.status, 0, b.output);
    assert.deepEqual(Object.keys(b.plists), ["app-store-connect"]);
    const plist = b.plists["app-store-connect"];
    assert.equal(plistValue(plist, "method"), "app-store-connect");
    assert.equal(plistValue(plist, "destination"), "export");
    assert.equal(plistValue(plist, "signingStyle"), "automatic");
    assert.equal(plistValue(plist, "manageAppVersionAndBuildNumber"), "<false/>", "Xcode keeps the build number it is given");
    assert.equal(b.file("build/ios/Pill-AppStore.ipa"), "built\n");
    assert.equal(b.file("build/ios/Pill.ipa"), null, "never under the ad hoc build's name");
  }
  for (const how of [{ args: ["--app-store", "--upload"] }, { args: ["--app-store"], env: { PILL_IOS_UPLOAD: "1" } }]) {
    const b = iosBuild(t, { ...how, env: { ...how.env, PILL_IOS_BUILD_NUMBER: "42" } });
    assert.equal(b.status, 0, b.output);
    assert.equal(plistValue(b.plists["app-store-connect"], "destination"), "upload");
    assert.ok(b.calls[0].includes("CURRENT_PROJECT_VERSION=42"));
    assert.equal(b.file("build/ios/Pill-AppStore.ipa"), null);
    assert.equal(b.file("build/ios/Pill.ipa"), null);
  }
  const elsewhere = iosBuild(t, { args: ["--app-store"], env: { PILL_IOS_OUT: "cuts/Store.ipa" } });
  assert.equal(elsewhere.status, 0, elsewhere.output);
  assert.equal(readFileSync(join(elsewhere.root, "cuts/Store.ipa"), "utf8"), "built\n");
  assert.equal(elsewhere.file("build/ios/Pill-AppStore.ipa"), null);
});

test("the iOS version and build number reach the archive when set", (t) => {
  const b = iosBuild(t, { env: { PILL_IOS_MARKETING_VERSION: NOW, PILL_IOS_BUILD_NUMBER: "42" } });
  assert.equal(b.status, 0, b.output);
  assert.ok(b.calls[0].includes(`MARKETING_VERSION=${NOW}`));
  assert.ok(b.calls[0].includes("CURRENT_PROJECT_VERSION=42"));
});

test("a dogfood iOS build is of a version updates are offered to, each with a build number above the last", (t) => {
  const redpill = (env = {}) => iosBuild(t, { args: ["--ota-channel", "redpill"], env });
  const setting = (b, name) => b.calls[0].filter((a) => a.startsWith(`${name}=`)).map((a) => a.slice(name.length + 1));
  const stamp = () => Number(new Date().toISOString().replace(/\D/g, "").slice(0, 12));
  const from = stamp();
  const b = redpill();
  assert.equal(b.status, 0, b.output);
  assert.deepEqual(setting(b, "MARKETING_VERSION"), [NOW]);
  const [number, ...more] = setting(b, "CURRENT_PROJECT_VERSION");
  assert.deepEqual(more, []);
  assert.match(number, /^\d{12}$/);
  assert.ok(from <= Number(number) && Number(number) <= stamp(), `${number} is the time in UTC`);
  // Read back from the .ipa, for the install page.
  assert.ok(b.output.includes(`==> Version ${NOW} (${number})\n`), b.output);
  assert.ok(b.output.includes(`manifest.plist bundle-version: ${number}\n`));

  const given = redpill({ PILL_IOS_MARKETING_VERSION: NOW, PILL_IOS_BUILD_NUMBER: "42" });
  assert.deepEqual([setting(given, "MARKETING_VERSION"), setting(given, "CURRENT_PROJECT_VERSION")], [[NOW], ["42"]]);
  assert.ok(given.output.includes(`==> Version ${NOW} (42)\n`), given.output);

  for (const [env, why] of [
    // As iOS reads one: each of these is 1, or less.
    ...["0", "01", "1", "1.0", "1.0.0", "0.9", "0.0.5"].map((n) => [{ PILL_IOS_BUILD_NUMBER: n }, new RegExp(`needs a build number above the last one's, not ${n.replaceAll(".", "\\.")}:`)]),
    ...["0", "0.9", "1.0", "9.1"].map((v) => [{ PILL_IOS_MARKETING_VERSION: v }, new RegExp(`version ${v} is not ${NOW}, the version an app that ships is of`)]),
  ]) {
    const no = redpill(env);
    assert.deepEqual([no.status, no.calls.length], [1, 0], JSON.stringify(env));
    assert.match(no.output, why);
  }
  for (const n of ["2", "1.1", "1.0.1"]) assert.equal(redpill({ PILL_IOS_BUILD_NUMBER: n }).status, 0, n);
  // A store build is of the same version, with the build number it is given.
  const store = iosBuild(t, { args: ["--app-store"] });
  assert.equal(store.status, 0, store.output);
  assert.deepEqual([setting(store, "MARKETING_VERSION"), setting(store, "CURRENT_PROJECT_VERSION")], [[NOW], []]);
  assert.ok(store.output.includes(`==> Version ${NOW} (1)\n`), store.output);
  // So is an ad hoc one of stable: it is signed, and goes to phones as well.
  const adHoc = iosBuild(t);
  assert.deepEqual([adHoc.status, setting(adHoc, "MARKETING_VERSION"), setting(adHoc, "CURRENT_PROJECT_VERSION")], [0, [NOW], []], adHoc.output);
  assert.match(adHoc.output, /==> Checking that the bridge of app \S+ is written down/);
  for (const v of ["1.0", "9.1.0", "1.2-beta"]) {
    const no = iosBuild(t, { env: { PILL_IOS_MARKETING_VERSION: v } });
    assert.deepEqual([no.status, no.calls.length], [1, 0], v);
    assert.ok(no.output.includes(`version ${v} is not ${NOW}, the version an app that ships is of`), no.output);
  }
  for (const compat of ["{}", '{"min_native_version":"1.0.0","current_native_version":"1.0"}']) {
    const no = iosBuild(t, { files: { "pill/mobile/ota-compat.json": compat } });
    assert.deepEqual([no.status, no.calls.length], [1, 0]);
    assert.match(no.output, /ota-compat\.json does not say current_native_version/);
  }
});

test("an app for phones is built only when its version's bridge is written down as it is built", (t) => {
  const ios = (args, env = {}) => (files) => {
    const b = iosBuild(t, { args, files, env: { PILL_IOS_BUILD_NUMBER: "42", PILL_IOS_MARKETING_VERSION: NEXT, ...env } });
    return { ...b, made: b.calls.length > 0 };
  };
  const android = (args, env = {}, channel = "stable") => (files) => {
    const b = androidBuild(t, args, { PILL_ANDROID_VERSION_NAME: NEXT, PILL_ANDROID_VERSION_CODE: "42", ...env }, realZip({ "classes.dex": otaRoot(channel) }), files);
    return { ...b, made: b.gradle !== undefined };
  };
  for (const [name, build] of Object.entries({
    "iOS ad hoc": ios([]),
    "iOS redpill": ios(["--ota-channel", "redpill"]),
    "App Store": ios(["--app-store"]),
    "App Store, sent": ios(["--app-store", "--upload"]),
    "App Store, by the variable": ios([], { PILL_IOS_EXPORT_METHOD: "app-store-connect" }),
    "Android redpill": android(["--ota-channel", "redpill"], {}, "redpill"),
    "App Bundle": android(["--bundle"]),
    "App Bundle, signed": android(["--aab"], KEYSTORE),
    "signed APK": android([], KEYSTORE),
    "signed APK, by its tag": android(["--tag", `v${NEXT}`], { ...KEYSTORE, PILL_ANDROID_VERSION_NAME: "" }),
  })) {
    for (const [files, why] of UNKEPT) {
      const no = build(files);
      assert.deepEqual([no.status, no.made], [1, false], `${name}\n${no.output}`);
      assert.match(no.output, why, name);
      assert.doesNotMatch(no.output, /==> Syncing/, name);
    }
    const good = build(begun(bridge()));
    assert.deepEqual([good.status, good.made], [0, true], `${name}\n${good.output}`);
  }
  // The bridge is the native code's own, not only what the registries say of it to each other.
  const added = JSON.stringify({ ...CONTRACT, methods: { ...CONTRACT.methods, newThing: { platforms: ["ios"], introduced_in: NEXT, fallback_safe: true, required_args: [] } } });
  const said = { ...begun(bridge((b) => b.ios.methods.push("newThing"))), "pill/mobile/bridge-contract.json": added };
  assert.match(ios(["--app-store"])(said).output, /PillNativePlugin\.swift: no method newThing/);
  // foss takes no updates, and a build that goes nowhere holds no one to anything.
  for (const [args, env] of [[["--flavor", "foss"], KEYSTORE], [["--flavor", "foss", "--bundle"], {}], [[], {}], [["--release"], {}]]) {
    for (const [files] of UNKEPT) {
      const b = android(args, env)(files);
      assert.equal(b.status, 0, `${args.join(" ")}\n${b.output}`);
      assert.doesNotMatch(b.output, /is written down/);
    }
  }
});

test("a dogfood Android build is of a version updates are offered to", (t) => {
  const redpill = (args = [], env = {}) => androidBuild(t, ["--ota-channel", "redpill", ...args], env, realZip({ "classes.dex": otaRoot("redpill") }));
  const version = (b) => b.gradle?.split(" ").slice(-2);
  // The code is the time, whichever way the version is said: a rebuild of one version is newer than the last.
  const minutes = () => Math.floor(Date.now() / 60_000);
  for (const [name, args, env] of [[NOW, [], {}], [NOW, ["--tag", `v${NOW}`], {}], [NOW, [], { PILL_ANDROID_VERSION_NAME: NOW }]]) {
    const from = minutes();
    const b = redpill(args, env);
    assert.equal(b.status, 0, b.output);
    const [said, code] = version(b);
    assert.equal(said, name);
    assert.ok(from <= Number(code) && Number(code) <= minutes(), `${code} is the minutes since 1970`);
    assert.ok(b.output.includes(`==> Version ${name} (${code})\n`), b.output);
  }
  // Above every code a dogfood build has had: v1.0.2's.
  assert.ok(minutes() > 10_002_900);
  assert.deepEqual(version(redpill([], { PILL_ANDROID_VERSION_CODE: "7" })), [NOW, "7"]);
  for (const code of ["0", "1", "01", "-5", "1.5", "x"]) {
    const no = redpill([], { PILL_ANDROID_VERSION_CODE: code });
    assert.deepEqual([no.status, no.gradle], [1, undefined], code);
    assert.ok(no.output.includes(`needs a version code above the last one's, not ${code}:`), no.output);
  }
  // A pre-release is another version: the apps read it as the release, whose bridge may not be done.
  for (const [args, env, said] of [[["--tag", "v0.9.9"], {}, "0.9.9"], [["--tag", `v${NOW}-rc.1`], {}, `${NOW}-rc.1`], [[], { PILL_ANDROID_VERSION_NAME: "1.0" }, "1.0"], [[], { PILL_ANDROID_VERSION_NAME: "9.1.0" }, "9.1.0"]]) {
    const no = redpill(args, env);
    assert.deepEqual([no.status, no.gradle], [1, undefined]);
    assert.ok(no.output.includes(`version ${said} is not ${NOW}, the version an app that ships is of`), no.output);
  }
  // So is any other that ships, with that version's own code. A local one keeps its own, and foss takes no updates.
  const apk = realZip({ "classes.dex": otaRoot("stable") });
  const local = androidBuild(t);
  assert.deepEqual([local.status, version(local)], [0, ["-", "-"]]);
  assert.doesNotMatch(local.output, /is below/);
  for (const [args, env] of [[["--bundle"], {}], [[], KEYSTORE]]) {
    const b = androidBuild(t, args, env);
    const code = String(androidVersion(`v${NOW}`).code);
    assert.deepEqual([b.status, version(b)], [0, [NOW, code]], b.output);
    assert.ok(b.output.includes(`==> Version ${NOW} (${code})\n`), "from no tag it was told of");
    assert.equal(androidBuild(t, args, { ...env, PILL_ANDROID_VERSION_NAME: `${NOW}-rc.1` }).status, 1);
    // Its name alone leaves the code at Gradle's 1: said, or taken from the tag, or refused.
    const named = { ...env, PILL_ANDROID_VERSION_NAME: NOW };
    const no = androidBuild(t, args, named);
    assert.deepEqual([no.status, no.gradle], [1, undefined], no.output);
    assert.ok(no.output.includes(`PILL_ANDROID_VERSION_NAME says ${NOW} and nothing says its version code, which would be 1`), no.output);
    assert.deepEqual(version(androidBuild(t, args, { ...named, PILL_ANDROID_VERSION_CODE: "42" })), [NOW, "42"]);
    assert.deepEqual(version(androidBuild(t, [...args, "--tag", `v${NOW}`], named)), [NOW, code]);
  }
  const raised = { "pill/mobile/ota-compat.json": RAISED };
  const old = androidBuild(t, [], {}, apk, raised);
  assert.equal(old.status, 0, old.output);
  assert.ok(old.output.includes(`warning: version 1.0 is below ${NOW}`), old.output);
  assert.doesNotMatch(androidBuild(t, ["--flavor", "foss", "--bundle"], {}, apk, raised).output, /is below/);
});

test("the build scripts compare versions as the apps do", () => {
  const below = (a, b) => spawnSync("bash", ["-euc", 'source "$1"; if version_below "$2" "$3"; then echo below; else echo not; fi', "_", join(MOBILE, "scripts/native-version.sh"), a, b], { encoding: "utf8" }).stdout.trim();
  for (const [a, b, want] of [["1.0", "1.0.2", "below"], ["1", "1.0.0", "not"], ["1.0.2", "1.0.2", "not"], ["1.0.10", "1.0.9", "not"], ["1.0.9", "1.0.10", "below"], ["2.0", "1.9.9", "not"], ["1.0.2-rc.1", "1.0.2", "not"], ["1.0.1+5", "1.0.2", "below"], ["1.08.0", "1.9.0", "below"]]) {
    assert.equal(below(a, b), want, `${a} ${b}`);
  }
});

test("an App Store Connect API key signs in the archive and the export, whole or not at all", (t) => {
  const b = iosBuild(t, { args: ["--app-store"], env: ASC });
  assert.equal(b.status, 0, b.output);
  assert.equal(b.calls.length, 2);
  for (const call of b.calls) {
    assert.ok(call.includes("-allowProvisioningUpdates"));
    assert.match(after(call, "-authenticationKeyPath"), /^\/.*\/key\.p8$/, "xcodebuild takes an absolute path");
    assert.equal(after(call, "-authenticationKeyID"), "KEYID12345");
    assert.equal(after(call, "-authenticationKeyIssuerID"), "issuer-uuid");
  }
  assert.doesNotMatch(b.output, /KEY-CONTENTS|key\.p8|KEYID12345|issuer-uuid/);
  for (const missing of Object.keys(ASC)) {
    const part = iosBuild(t, { args: ["--app-store"], env: { ...ASC, [missing]: "" } });
    assert.equal(part.status, 1, missing);
    assert.deepEqual(part.calls, [], missing);
    assert.match(part.output, new RegExp(String.raw`missing: ${missing}\n`));
    assert.doesNotMatch(part.output, /key\.p8|KEYID12345|issuer-uuid/);
  }
});

test("CDPATH does not change which API key or app the iOS build uses", (t) => {
  // A decoy at the same relative path, which a `cd` through CDPATH would find first.
  const files = { "keys/asc.p8": "KEY", "decoy/keys/asc.p8": "DECOY", "decoy/pill/mobile/scripts/x": "" };
  for (const CDPATH of ["decoy", "."]) {
    const b = iosBuild(t, { args: ["--app-store"], relative: true, files, env: { ...ASC, PILL_ASC_API_KEY_PATH: "keys/asc.p8", CDPATH } });
    assert.equal(b.status, 0, b.output);
    assert.equal(b.calls.length, 2);
    for (const call of b.calls) {
      const key = after(call, "-authenticationKeyPath");
      assert.match(key, /^\/[^\n]*\/keys\/asc\.p8$/);
      assert.equal(readFileSync(key, "utf8"), "KEY");
    }
    assert.equal(b.file("build/ios/Pill-AppStore.ipa"), "built\n");
  }
});

test("manual signing gives each of the four bundles its own profile, whole or not at all", (t) => {
  const b = iosBuild(t, { args: ["--app-store"], env: { ...MANUAL, PILL_IOS_BUNDLE_ID: "com.example.pill" } });
  assert.equal(b.status, 0, b.output);
  const [archive, exported] = b.calls;
  assert.ok(archive.includes("CODE_SIGN_STYLE=Manual"));
  assert.ok(archive.includes(`CODE_SIGN_IDENTITY=${MANUAL.PILL_IOS_SIGN_IDENTITY}`));
  assert.ok(!archive.includes("-allowProvisioningUpdates") && !exported.includes("-allowProvisioningUpdates"));
  // By target name, so a Swift package gets none; every signed target of ios/project.yml has its own.
  assert.ok(archive.includes("PROVISIONING_PROFILE_SPECIFIER=$(PILL_PROFILE_$(TARGET_NAME))"));
  const project = read("ios/project.yml");
  const targets = [...project.slice(project.indexOf("\ntargets:")).matchAll(/^  (\w+):\n    type: /gm)].map((m) => m[1]);
  const profiles = Object.fromEntries(archive.filter((a) => a.startsWith("PILL_PROFILE_")).map((a) => a.slice("PILL_PROFILE_".length).split("=")));
  assert.deepEqual(profiles, { App: "Pill & App", PillNotificationService: "Pill Notifications", PillShareExtension: "Pill Share", PillWidgets: "Pill Widgets" });
  assert.deepEqual(Object.keys(profiles).sort(), targets.sort());
  const plist = b.plists["app-store-connect"];
  assert.equal(plistValue(plist, "signingStyle"), "manual");
  assert.equal(plistValue(plist, "signingCertificate"), MANUAL.PILL_IOS_SIGN_IDENTITY, "the export signs with the archive's certificate");
  const mapped = [...plistValue(plist, "provisioningProfiles").matchAll(/<key>([^<]+)<\/key>\s*<string>([^<]+)<\/string>/g)].map((m) => [m[1], m[2]]);
  assert.deepEqual(mapped, [
    ["com.example.pill", "Pill &amp; App"],
    ["com.example.pill.notification-service", "Pill Notifications"],
    ["com.example.pill.share", "Pill Share"],
    ["com.example.pill.widgets", "Pill Widgets"],
  ]);
  for (const missing of Object.keys(MANUAL)) {
    const part = iosBuild(t, { env: { ...MANUAL, [missing]: "" } });
    assert.equal(part.status, 1, missing);
    assert.deepEqual(part.calls, [], missing);
    assert.match(part.output, new RegExp(String.raw`missing: ${missing}\n`));
  }
});

test("manual signing takes any certificate name or its SHA-1, the same in the archive and the export", (t) => {
  for (const [identity, xml] of [
    ["0123456789ABCDEF0123456789ABCDEF01234567", "0123456789ABCDEF0123456789ABCDEF01234567"],
    ["iPhone Distribution: Example & <Sons> (TEAM123456)", "iPhone Distribution: Example &amp; &lt;Sons&gt; (TEAM123456)"],
  ]) {
    const b = iosBuild(t, { args: ["--app-store"], env: { ...MANUAL, PILL_IOS_SIGN_IDENTITY: identity } });
    assert.equal(b.status, 0, b.output);
    assert.ok(b.calls[0].includes(`CODE_SIGN_IDENTITY=${identity}`));
    assert.equal(plistValue(b.plists["app-store-connect"], "signingCertificate"), xml);
  }
});

test("the iOS build refuses options that do not go together before it builds anything", (t) => {
  for (const [how, re] of [
    [{ args: ["--upload"] }, /--upload needs --app-store/],
    [{ env: { PILL_IOS_UPLOAD: "1" } }, /--upload needs --app-store/],
    [{ env: { PILL_IOS_UPLOAD: "yes" } }, /PILL_IOS_UPLOAD must be 0 or 1/],
    [{ args: ["--appstore"] }, /unknown argument: --appstore/],
    [{ env: { PILL_IOS_EXPORT_METHOD: "enterprise" } }, /PILL_IOS_EXPORT_METHOD must be/],
    [{ args: ["--app-store", "--upload"] }, /--upload needs PILL_IOS_BUILD_NUMBER/],
    [{ args: ["--app-store"], env: { PILL_IOS_UPLOAD: "1", PILL_IOS_BUILD_NUMBER: "" } }, /--upload needs PILL_IOS_BUILD_NUMBER/],
    [{ args: ["--app-store", "--upload"], env: { PILL_IOS_OUT: "x.ipa" } }, /PILL_IOS_OUT has no use/],
    [{ env: { PILL_IOS_OUT: "cuts/" } }, /must be a path ending in \.ipa/],
    [{ env: { PILL_IOS_BUILD_NUMBER: "1.2.3.4" } }, /PILL_IOS_BUILD_NUMBER must be/],
    [{ env: { ...ASC, PILL_ASC_API_KEY_PATH: "gone.p8" } }, /PILL_ASC_API_KEY_PATH is not a file/],
    [{ args: ["--verify-ipa"] }, /--verify-ipa needs the path/],
    [{ args: ["--verify-ipa", "--app-store"] }, /--verify-ipa needs the path/],
    [{ args: ["--verify-ipa", "x.ipa", "--app-store"] }, /does not go with --app-store/],
    [{ args: ["--upload", "--verify-ipa", "x.ipa"] }, /does not go with --upload/],
    [{ args: ["--verify-ipa", "x.ipa", "y.ipa"] }, /unknown argument: y\.ipa/],
    [{ args: ["--verify-ipa", "x.ipa", "--verify-ipa", "y.ipa"] }, /takes one \.ipa/],
  ]) {
    const b = iosBuild(t, how);
    assert.equal(b.status, 1, String(re));
    assert.match(b.output, re);
    assert.deepEqual(b.calls, [], String(re));
  }
});

const BUNDLES = ["App.app", "PillNotificationService.appex", "PillShareExtension.appex", "PillWidgets.appex"];
/** The refusal of `bundle` for not having `group`. */
const lacks = (bundle, group = "group.dev.pill.app") => new RegExp(`${bundle} is not signed with the App Group ${group} \\(`.replaceAll(".", "\\."));

test("a bundle archived without the App Group stops the iOS build before it is exported or uploaded", (t) => {
  const upload = { args: ["--app-store", "--upload"], env: { PILL_IOS_BUILD_NUMBER: "42" } };
  for (const bundle of BUNDLES) {
    for (const how of [{}, upload]) {
      const b = iosBuild(t, { ...how, env: { ...how.env, STUB_OMIT_APP_GROUP: bundle } });
      assert.equal(b.status, 1, bundle);
      assert.match(b.output, lacks(bundle));
      assert.match(b.output, /wildcard profile cannot carry App Groups/);
      assert.deepEqual(b.calls.map((c) => c[0]), ["archive"], bundle);
      assert.equal(b.file("build/ios/Pill.ipa"), null, bundle);
    }
  }
  for (const [env, re] of [
    [{ STUB_MISSING: "PillWidgets.appex" }, /PillWidgets\.appex is missing from the build/],
    [{ STUB_UNSIGNED: "PillShareExtension.appex" }, /cannot read the signature of PillShareExtension\.appex: .*not signed at all/],
  ]) {
    const b = iosBuild(t, { env });
    assert.equal(b.status, 1, String(re));
    assert.match(b.output, re);
    assert.equal(b.calls.length, 1);
  }
});

test("the App Group is matched whole, and is the one the build was given", (t) => {
  const longer = iosBuild(t, { env: { STUB_WRONG_APP_GROUP: "PillWidgets.appex" } });
  assert.equal(longer.status, 1);
  assert.match(longer.output, lacks("PillWidgets.appex"));
  assert.match(longer.output, /group\.dev\.pill\.app\.other/, "says what it has instead");
  assert.equal(longer.file("build/ios/Pill.ipa"), null);
  const PILL_IOS_APP_GROUP = "group.example.pill";
  const own = iosBuild(t, { env: { PILL_IOS_APP_GROUP, STUB_APP_GROUP: PILL_IOS_APP_GROUP } });
  assert.equal(own.status, 0, own.output);
  assert.equal(own.file("build/ios/Pill.ipa"), "built\n");
  const other = iosBuild(t, { env: { PILL_IOS_APP_GROUP } });
  assert.equal(other.status, 1);
  assert.match(other.output, lacks("App.app", PILL_IOS_APP_GROUP));
});

test("an export that strips the App Group never reaches the .ipa's place", (t) => {
  for (const bundle of BUNDLES) {
    for (const [args, ipa] of [[[], "Pill.ipa"], [["--app-store"], "Pill-AppStore.ipa"]]) {
      const b = iosBuild(t, { args, env: { STUB_EXPORT_OMIT_APP_GROUP: bundle } });
      assert.equal(b.status, 1, bundle);
      assert.match(b.output, lacks(bundle));
      assert.equal(b.calls.length, 2, "the archive passed");
      assert.equal(b.file(`build/ios/${ipa}`), null, bundle);
    }
  }
});

test("--verify-ipa checks an .ipa with no team, Xcode or web build", (t) => {
  const verify = (path, env = {}) => iosBuild(t, { bare: true, args: ["--verify-ipa", path], files: { "cuts/My App.ipa": "built\n", "cuts/App.zip": "built\n", "cuts/bad.ipa": "no zip" }, env: { PILL_IOS_TEAM_ID: "", ...env } });
  const ok = verify("cuts/My App.ipa");
  assert.equal(ok.status, 0, ok.output);
  assert.match(ok.output, /signed with the App Group group\.dev\.pill\.app\n/);
  assert.equal(verify("cuts/My App.ipa", { PILL_IOS_APP_GROUP: "group.example.pill", STUB_APP_GROUP: "group.example.pill" }).status, 0);
  assert.match(ok.output, /takes in-app UI updates from stable/);
  const dogfood = verify("cuts/My App.ipa", { STUB_SAID_CHANNEL: "redpill", STUB_ROOT: "redpill" });
  assert.equal(dogfood.status, 0, dogfood.output);
  assert.match(dogfood.output, /takes in-app UI updates from redpill/);
  for (const [path, env, re] of [
    ["cuts/My App.ipa", { STUB_SAID_CHANNEL: "redpill" }, /does not hold the redpill channel's root/],
    ["cuts/My App.ipa", { STUB_ROOT: "redpill" }, /does not hold the stable channel's root/],
    ["cuts/My App.ipa", { STUB_SAID_CHANNEL: "beta" }, /names no channel/],
    ["cuts/My App.ipa", { STUB_OTA_ENABLED: "false" }, /PillOtaEnabled is not true/],
    ["cuts/My App.ipa", { STUB_OTA_BASE: "http://releases.pill.dev" }, /PillOtaReleasesBase is/],
    ...BUNDLES.map((bundle) => ["cuts/My App.ipa", { STUB_OMIT_APP_GROUP: bundle }, lacks(bundle)]),
    ["cuts/My App.ipa", { PILL_IOS_APP_GROUP: "group.example.pill" }, lacks("App.app", "group.example.pill")],
    ["cuts/My App.ipa", { STUB_MISSING: "App.app" }, /no Payload\/App\.app in/],
    ["cuts/gone.ipa", {}, /not an \.ipa file: cuts\/gone\.ipa/],
    ["cuts/App.zip", {}, /not an \.ipa file/],
    ["cuts/bad.ipa", {}, /could not unpack/],
  ]) {
    const b = verify(path, env);
    assert.equal(b.status, 1, String(re));
    assert.match(b.output, re);
  }
});

test("entitlements that cannot be read, or whose App Groups are no list, are refused", (t) => {
  const plist = (value) => `<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0">${value}</plist>`;
  const groups = (value) => plist(`<dict><key>com.apple.security.application-groups</key>${value}</dict>`);
  const verify = (STUB_ENTITLEMENTS) => iosBuild(t, { bare: true, args: ["--verify-ipa", "x.ipa"], files: { "x.ipa": "built\n" }, env: { STUB_ENTITLEMENTS } });
  const ok = verify(groups("<array><string>group.dev.pill.app</string></array>"));
  assert.equal(ok.status, 0, ok.output);
  for (const [entitlements, why] of [
    ["not a plist", /\(unreadable entitlements: ./],
    [groups("<array><string>group.dev.pill.app</string>"), /\(unreadable entitlements: ./],
    [plist("<array><string>group.dev.pill.app</string></array>"), /\(unreadable entitlements: ./],
    // The very group, and a longer one that contains it, as text.
    [groups("<string>group.dev.pill.app</string>"), /\(it has group\.dev\.pill\.app\)/],
    [groups("<string>group.dev.pill.app.other</string>"), /\(it has group\.dev\.pill\.app\.other\)/],
    [groups("<dict><key>group.dev.pill.app</key><true/></dict>"), /\(it has \{/],
  ]) {
    const b = verify(entitlements);
    assert.equal(b.status, 1, entitlements);
    assert.match(b.output, lacks("App.app"));
    assert.match(b.output, why);
    assert.doesNotMatch(b.output, /Traceback/);
  }
});

/** A real zip of `entries` (text by path), as bytes. */
function realZip(entries) {
  const zip = spawnSync("python3", ["-I", "-c", `import io, json, sys, zipfile
out = io.BytesIO()
with zipfile.ZipFile(out, "w") as z:
    for path, text in json.load(sys.stdin).items(): z.writestr(path, text)
sys.stdout.buffer.write(out.getvalue())`], { input: JSON.stringify(entries) });
  assert.equal(zip.status, 0, String(zip.stderr));
  return zip.stdout;
}

/** A real .ipa of the app and its extensions but `without`, as bytes. */
const realIpa = (without = "") =>
  realZip({
    ...Object.fromEntries(BUNDLES.filter((b) => b !== without).map((b) => [`Payload/App.app/${b === "App.app" ? "" : `PlugIns/${b}/`}Info.plist`, ""])),
    "Payload/App.app/Info.plist": '<plist version="1.0"><dict><key>PillOtaEnabled</key><true/><key>PillOtaReleasesBase</key><string>https://releases.pill.dev</string><key>PillOtaChannel</key><string>stable</string></dict></plist>',
    "Payload/App.app/pill-ota-root.json": "the root\n",
  });

const noUnzip = spawnSync("unzip", ["-v"]).error ? "no unzip on this machine" : false;
test("--verify-ipa checks the .ipa it was given, never one its name matches as a pattern", { skip: noUnzip }, (t) => {
  const good = realIpa();
  const bad = realIpa("PillWidgets.appex");
  for (const [name, neighbour] of [["Pill [1].ipa", "Pill 1.ipa"], ["Pill*.ipa", "Pill 1.ipa"], ["Pill ?.ipa", "Pill 1.ipa"], ["cuts [1]/Pill [1].ipa", "cuts [1]/Pill 1.ipa"]]) {
    const verify = (files) => iosBuild(t, { bare: true, realUnzip: true, args: ["--verify-ipa", name], files });
    const refused = verify({ [name]: bad, [neighbour]: good });
    assert.equal(refused.status, 1, name);
    assert.match(refused.output, /PillWidgets\.appex is missing from the build/);
    const corrupt = verify({ [name]: "no zip", [neighbour]: good });
    assert.equal(corrupt.status, 1, name);
    assert.ok(corrupt.output.includes(`could not unpack ${name}`), corrupt.output);
    const passed = verify({ [name]: good, [neighbour]: bad });
    assert.equal(passed.status, 0, passed.output);
  }
});

// Given `c.ipa` that is no zip, unzip opens `c.ipa.zip` beside it. Escaping the name would not stop that; the link does.
test("--verify-ipa refuses a corrupt .ipa even with a good .ipa.zip beside it", { skip: noUnzip }, (t) => {
  const b = iosBuild(t, { bare: true, realUnzip: true, args: ["--verify-ipa", "c.ipa"], files: { "c.ipa": "no zip", "c.ipa.zip": realIpa() } });
  assert.equal(b.status, 1, b.output);
  assert.ok(b.output.includes("could not unpack c.ipa"), b.output);
});

/** Runs an Android checker, `scripts/<script>`, on `name` with this machine's own unzip, in a folder holding `files`
 *  (by path). Stand-ins read what the archives hold: `dexdump` prints a dex as it is, `llvm-readelf` a LOAD segment
 *  aligned to the library's text, and `zipalign` finds every zip aligned. `sdk` is the Android SDK it is given: a path,
 *  relative to the temporary folder that holds the stand-ins. */
function androidCheck(t, script, name, files, sdk = "sdk") {
  const root = mkdtempSync(join(tmpdir(), "pill-android-check-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const dir of ["bin", "tmp", "sdk/build-tools/1.0.0", "no-dexdump/build-tools/1.0.0", "empty-sdk", "cuts"]) mkdirSync(join(root, dir), { recursive: true });
  const tool = (rel, body) => writeFileSync(join(root, rel), `#!/usr/bin/env bash\n${body}\n`, { mode: 0o755 });
  tool("sdk/build-tools/1.0.0/dexdump", 'cat "$1"');
  tool("bin/llvm-readelf", 'echo "  LOAD 0x0 0x0 0x0 0x0 0x0 R E $(cat "$2")"');
  tool("bin/zipalign", "exit 0");
  for (const [rel, bytes] of Object.entries(files)) {
    mkdirSync(join(root, "cuts", rel, ".."), { recursive: true });
    writeFileSync(join(root, "cuts", rel), bytes);
  }
  const run = (path) => {
    const r = spawnSync("bash", [join(MOBILE, "scripts", script), path], {
      cwd: join(root, "cuts"),
      encoding: "utf8",
      env: { PATH: `${join(root, "bin")}:${process.env.PATH}`, HOME: root, TMPDIR: join(root, "tmp"), ANDROID_HOME: resolve(root, sdk) },
    });
    assert.deepEqual(readdirSync(join(root, "tmp")), [], "nothing unpacked is left behind");
    return { status: r.status, output: r.stdout + r.stderr };
  };
  const relative = run(name);
  const absolute = run(join(root, "cuts", name));
  assert.equal(absolute.status, relative.status, absolute.output);
  return relative;
}

/** What `dexdump` prints of the classes and constructors check-release-dex.sh wants, but the class `without`. */
function dexDump(without = "") {
  const script = read("scripts/check-release-dex.sh");
  const ctx = /^CTX = "(.+)"$/m.exec(script)[1];
  const want = [...script.matchAll(/^ {4}"(L[^"]+;)": \[(?:f?"([^"]+)")?\],$/gm)];
  assert.ok(want.length > 10, "the classes the script wants are read");
  return want
    .filter(([, c]) => c !== without)
    .map(([, c, init]) => `  Class descriptor  : '${c}'\n${init ? `      name          : '<init>'\n      type          : '${init.replace("{CTX}", ctx)}'\n` : ""}`)
    .join("");
}

test("the Android checkers read the archive they were given, never one unzip takes its name for", { skip: noUnzip }, (t) => {
  const libs = (align) => ({ "lib/arm64-v8a/libpill.so": align });
  const bundleLibs = (align) => ({ "base/lib/arm64-v8a/libpill.so": align });
  const lost = "Landroidx/work/impl/WorkDatabase_Impl;";
  for (const { script, ext, good, bad, found, corrupt, corruptStatus } of [
    { script: "check-release-dex.sh", ext: "apk", good: { "classes.dex": dexDump() }, bad: { "classes.dex": dexDump(lost) }, found: `${lost} (class)`, corrupt: "could not unpack the dex of", corruptStatus: 1 },
    { script: "check-elf-alignment.sh", ext: "apk", good: libs("0x4000"), bad: libs("0x1000"), found: "FAIL  lib/arm64-v8a/libpill.so: LOAD align 4096", corrupt: "not a zip archive:", corruptStatus: 2 },
    { script: "check-elf-alignment.sh", ext: "aab", good: bundleLibs("0x4000"), bad: bundleLibs("0x1000"), found: "FAIL  base/lib/arm64-v8a/libpill.so: LOAD align 4096", corrupt: "not a zip archive:", corruptStatus: 2 },
  ]) {
    const [goodZip, badZip] = [realZip(good), realZip(bad)];
    // A name that is a pattern matching its neighbour, then NAME.zip beside NAME.
    for (const [name, neighbour] of [["Pill [1]", "Pill 1"], ["Pill*", "Pill 1"], ["Pill ?", "Pill 1"], ["cuts [1]/Pill [1]", "cuts [1]/Pill 1"], ["Pill", null]]) {
      const file = `${name}.${ext}`;
      const other = neighbour === null ? `${file}.zip` : `${neighbour}.${ext}`;
      const what = `${script} ${file}`;
      const refused = androidCheck(t, script, file, { [file]: badZip, [other]: goodZip });
      assert.equal(refused.status, 1, `${what}\n${refused.output}`);
      assert.ok(refused.output.includes(found), refused.output);
      const unread = androidCheck(t, script, file, { [file]: "no zip", [other]: goodZip });
      assert.equal(unread.status, corruptStatus, `${what}\n${unread.output}`);
      assert.ok(unread.output.includes(`${corrupt} ${file}`), unread.output);
      const passed = androidCheck(t, script, file, { [file]: goodZip, [other]: badZip });
      assert.equal(passed.status, 0, `${what}\n${passed.output}`);
    }
    const gone = androidCheck(t, script, `gone.${ext}`, { [`gone.${ext}.zip`]: goodZip });
    assert.notEqual(gone.status, 0, script);
    assert.ok(gone.output.includes(`no such file: gone.${ext}`), gone.output);
  }
});

test("the release dex check says so when the Android SDK has no dexdump", (t) => {
  for (const sdk of ["/nope", "empty-sdk", "no-dexdump"]) {
    const b = androidCheck(t, "check-release-dex.sh", "Pill.apk", { "Pill.apk": "not read" }, sdk);
    assert.equal(b.status, 1, `${sdk}\n${b.output}`);
    assert.match(b.output, /^check-release-dex: no dexdump under \/.+\/build-tools$/m, sdk);
    assert.ok(b.output.includes(`${sdk}/build-tools`), b.output);
  }
});

test("Android takes its version code and name from the environment, else 1 and 1.0", () => {
  const gradle = read("android/app/build.gradle.kts");
  assert.match(gradle, /\bversionCode = appVersionCode\n/);
  assert.match(gradle, /\bversionName = appVersionName\n/);
  // The environment first, then F-Droid's Gradle property; an empty one is unset.
  assert.match(gradle, /fun setting\(env: String, property: String\): String\? =\n\s+System\.getenv\(env\)\?\.takeIf \{ it\.isNotEmpty\(\) \} \?: \(findProperty\(property\) as String\?\)\?\.takeIf \{ it\.isNotEmpty\(\) \}\n/);
  const code = /\bval appVersionCode: Int = ([\s\S]*?)\nval /.exec(gradle)?.[1] ?? "";
  assert.match(code, /^setting\("PILL_ANDROID_VERSION_CODE", "pillVersionCode"\)\?\.let \{/);
  assert.match(code, /toIntOrNull\(\)\?\.takeIf \{ code -> code in 1\.\.2_100_000_000 \}/);
  assert.match(code, /\?: throw GradleException\(/);
  assert.match(code, /\} \?: 1$/);
  const name = /\bval appVersionName: String = ([\s\S]*?)\n\nandroid \{/.exec(gradle)?.[1] ?? "";
  assert.match(name, /^setting\("PILL_ANDROID_VERSION_NAME", "pillVersionName"\)\?\.let \{/);
  assert.match(name, /\bit\.trim\(\)\.takeIf \{ name -> Regex\(.*\)\.matches\(name\) \}\n/);
  assert.match(name, /\?: throw GradleException\(/);
  assert.match(name, /\} \?: "1\.0"$/);
  // The pattern itself: Kotlin's `matches` takes the whole string, and this syntax reads the same in JavaScript.
  const pattern = new RegExp(`^(?:${/Regex\("""(.*?)"""\)/.exec(name)?.[1] ?? "(?!)"})$`);
  for (const ok of ["1", "1.0", "1.2.0", "10.20.30", "1.2.0-beta.1", "1.2.0-rc-1+build.7", "1.2.0+42"]) assert.match(ok, pattern);
  for (const bad of ["", " ", "v1.2.0", "1.", "1.2.3.4", "1.2 beta", "1.2.0-", "1.2.0-beta..1", "1.2.0+", "1.2.0\n", "beta"]) assert.doesNotMatch(bad, pattern);
});

// Android's two flavors: play (Google Play, dogfood) and foss (F-Droid, stores without Google services).

const GOOGLE = /com\.google\.(?:firebase|android\.gms|android\.play|gms)/;
const noComments = (src) => src.replace(/<!--[\s\S]*?-->/g, "").split("\n").filter((l) => !l.trim().startsWith("//")).join("\n");

/** Every file under `rel` (from pill/mobile), by path from there. */
const filesUnder = (rel) => readdirSync(join(MOBILE, rel), { recursive: true, withFileTypes: true }).filter((e) => e.isFile()).map((e) => join(e.parentPath, e.name).slice(MOBILE.length + 1));

test("Firebase and Google Play services reach the play flavor alone", () => {
  const app = noComments(read("android/app/build.gradle.kts"));
  assert.match(app, /flavorDimensions \+= "store"/);
  assert.match(app, /create\("play"\) \{\s*dimension = "store"\s*isDefault = true\s*(buildConfigField\(.*\)\s*)*\}/);
  assert.match(app, /create\("foss"\) \{\s*dimension = "store"\s*((for \(name in .*\) )?buildConfigField\(.*\)\s*)*\}/);
  const google = app.split("\n").filter((l) => GOOGLE.test(l)).map((l) => l.trim());
  assert.equal(google.length, 4, google.join("\n"));
  assert.match(google[0], /^"playImplementation"\(platform\("com\.google\.firebase:firebase-bom:/);
  assert.match(google[1], /^"playImplementation"\("com\.google\.firebase:firebase-messaging"\)$/);
  // Google Play's rating sheet. Its install referrer library is in no build: which listing link an install came by is Play Console's to say.
  assert.match(google[2], /^"playImplementation"\("com\.google\.android\.play:review:\$\{libVersion\("playReviewVersion"\)\}"\)$/);
  assert.equal(google[3], 'apply(plugin = "com.google.gms.google-services")');
  assert.doesNotMatch(app, /installreferrer/i);
  assert.match(app, /if \(rootProject\.extra\["googleServices"\] as Boolean\) \{\s*apply\(plugin = "com\.google\.gms\.google-services"\)\s*tasks\.configureEach \{ if \(Regex\("process\.\*Foss\.\*GoogleServices"\)/);
  // The plugin itself: not even resolved without a google-services.json, or once a foss task is asked for.
  const root = noComments(read("android/build.gradle.kts"));
  assert.deepEqual(root.split("\n").filter((l) => GOOGLE.test(l)).map((l) => l.trim()), ['if (googleServices) classpath("com.google.gms:google-services:4.5.0")']);
  assert.match(root, /val hasConfig = file\("app\/google-services\.json"\)\.exists\(\)\n\s*val googleServices by project\.extra\(hasConfig && !foss\)/);
  // With the file there, a run that names foss and would ship play is refused, `bundleRelease assembleFossRelease` too:
  // Gradle's own plan is read, since such a task never names play. The JVM tests' tasks are let through.
  const guard = bodyAfter(root, /if \(hasConfig && foss\)/) ?? "";
  assert.match(guard, /if \(tasks\.any \{ it\.contains\("play", ignoreCase = true\) \}\) throw GradleException\(refusal\)/);
  assert.match(guard, /gradle\.taskGraph\.whenReady \{ if \(allTasks\.any \{ shipsPlay\.matches\(it\.name\) \}\) throw GradleException\(refusal\) \}/);
  const ships = new RegExp(`^(?:${/shipsPlay = Regex\("(.*)"\)/.exec(guard)?.[1] ?? "(?!)"})$`);
  for (const task of ["packagePlayRelease", "packagePlayDebug", "packagePlayReleaseBundle", "packagePlayReleaseUniversalApk", "bundlePlayRelease", "assemblePlayRelease"]) assert.match(task, ships);
  for (const task of ["packageFossRelease", "bundleFossRelease", "bundlePlayReleaseClassesToRuntimeJar", "packagePlayReleaseResources", "testPlayReleaseUnitTest"]) assert.doesNotMatch(task, ships);
  assert.match(read("android/.gitignore"), /^google-services\.json$/m);

  // Only src/play (and its tests) names a Google class; AD_ID is named in the shared manifest to strip it.
  for (const f of [...filesUnder("android/app/src/main/java"), ...filesUnder("android/app/src/foss")]) assert.doesNotMatch(read(f), GOOGLE, f);
  const main = noComments(read("android/app/src/main/AndroidManifest.xml"));
  assert.doesNotMatch(main.replace("com.google.android.gms.permission.AD_ID", ""), /com\.google\.|firebase|MessagingService/i);
  const play = noComments(read("android/app/src/play/AndroidManifest.xml"));
  assert.match(play, /<service\s+android:name="\.PillFirebaseMessagingService"\s+android:exported="false">\s*<intent-filter>\s*<action android:name="com\.google\.firebase\.MESSAGING_EVENT" \/>/);
  for (const [name, value] of [
    ["firebase_messaging_auto_init_enabled", 'value="false"'],
    ["firebase_analytics_collection_deactivated", 'value="true"'],
    ["delivery_metrics_exported_to_big_query_enabled", 'value="false"'],
    ["com.google.firebase.messaging.default_notification_channel_id", 'value="notices"'],
    ["com.google.firebase.messaging.default_notification_icon", 'resource="@drawable/ic_stat_pill"'],
  ]) assert.match(play, new RegExp(`<meta-data\\s+android:name="${name.replaceAll(".", "\\.")}"\\s+android:${value}`), name);
  // Both flavors answer the same interface, and the plugin goes through it.
  for (const flavor of ["play", "foss"]) for (const [name, seam] of [["FlavorPush", "PushBridge"], ["FlavorReview", "ReviewBridge"]]) {
    assert.match(read(`android/app/src/${flavor}/java/dev/pill/app/${name}.kt`), new RegExp(`internal object ${name} : ${seam} \\{`));
  }
  const plugin = kotlinCode(read("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt"));
  for (const call of ["available", "register", "unregister"]) assert.match(plugin, new RegExp(`\\bFlavorPush\\.${call}\\b`), call);
  assert.match(plugin, /\bFlavorReview\.request\(activity, \{ inFront \}\)/);
});

test("an Android build carries no dependency list and no Git commit", () => {
  const app = noComments(read("android/app/build.gradle.kts"));
  assert.match(app, /dependenciesInfo \{\s*includeInApk = false\s*includeInBundle = false\s*\}/);
  assert.match(bodyAfter(app, /getByName\("release"\)/) ?? "", /^\s*vcsInfo\.include = false$/m);
});

test("the JVM tests run on the release build, and under the names they had before the flavors", () => {
  assert.match(read("android/gradle.properties"), /^android\.onlyEnableUnitTestForTheTestedBuildType=false$/m);
  assert.match(read("android/app/build.gradle.kts"), /for \(type in listOf\("Debug", "Release"\)\) tasks\.register\("test\$\{type\}UnitTest"\) \{ dependsOn\("testPlay\$\{type\}UnitTest"\) \}/);
});

/** A signed APK's bytes, as `zip` with a signing block holding `ids` before its central directory. */
function withSigningBlock(zip, ids) {
  const end = zip.lastIndexOf("PK\x05\x06", undefined, "latin1");
  const directory = zip.readUInt32LE(end + 16);
  const pairs = Buffer.concat(ids.map((id) => {
    const pair = Buffer.alloc(16);
    pair.writeBigUInt64LE(8n, 0);
    pair.writeUInt32LE(id, 8);
    return pair;
  }));
  const size = Buffer.alloc(8);
  size.writeBigUInt64LE(BigInt(pairs.length + 24));
  const block = Buffer.concat([size, pairs, size, Buffer.from("APK Sig Block 42")]);
  const out = Buffer.concat([zip.subarray(0, directory), block, zip.subarray(directory)]);
  out.writeUInt32LE(directory + block.length, end + block.length + 16);
  return out;
}

/** A zip with two entries of one name, as bytes. */
function twice(name, first, second) {
  const zip = spawnSync("python3", ["-I", "-W", "ignore", "-c", `import io, sys, zipfile
out = io.BytesIO()
with zipfile.ZipFile(out, "w") as z:
    for text in sys.argv[2:]: z.writestr(sys.argv[1], text)
sys.stdout.buffer.write(out.getvalue())`, name, first, second]);
  assert.equal(zip.status, 0, String(zip.stderr));
  return zip.stdout;
}

/** The first line of the notices inside Google's libraries, as Pill Legal gave it. */
const NOTICES_FROM = "Upstream third-party open-source notices extracted verbatim from Google Play services and Firebase SDK archives bundled in the Google Play build of Pill.";

test("the notices inside Google's libraries are gathered for play alone, outside the web client, and none is in the repository", () => {
  const gradle = noComments(read("android/app/build.gradle.kts"));
  assert.ok(gradle.includes(`"${NOTICES_FROM}\\n"`), "the first line, word for word");
  const wired = bodyAfter(gradle, /^androidComponents \{/m);
  assert.match(gradle, /^    onVariants\(selector\(\)\.withFlavor\("store" to "play"\)\) \{ variant ->/m);
  assert.equal(gradle.match(/register<GoogleNotices>/g).length, 1);
  assert.match(wired, /register<GoogleNotices>/);
  assert.match(wired, /variant\.sources\.assets!!\.addGeneratedSourceDirectory\(notices, GoogleNotices::assets\)/);
  // Every library that has notices, by no list of names: Firebase brings in one that is neither its own nor Play services'.
  assert.match(wired, /componentFilter \{ it is ModuleComponentIdentifier \}/);
  assert.match(gradle, /file\("play-licenses\/THIRD_PARTY_NOTICES-google-play-services\.txt"\)/);
  assert.match(read("android/app/src/play/java/dev/pill/app/BuildNotices.kt"), /const val FILE = "THIRD_PARTY_NOTICES-google-play-services\.txt"/);
  assert.match(noComments(read("android/app/src/foss/java/dev/pill/app/BuildNotices.kt")), /List<BuildNotice> = emptyList\(\)/);
  // The web client is one for every app, and an in-app UI update is that alone: it has neither the file nor its name.
  const app = join(MOBILE, "../client/app");
  for (const name of readdirSync(join(app, "public/licenses"))) {
    assert.doesNotMatch(name, /google|\bplay\b/i);
    assert.ok(!readFileSync(join(app, "public/licenses", name), "utf8").includes(NOTICES_FROM), name);
  }
  for (const f of ["settings/licenses/catalog.ts", "settings/licenses/notices.ts", "settings/licenses/Licenses.tsx", "platform/native.ts"]) assert.doesNotMatch(readFileSync(join(app, "src", f), "utf8"), /google-play-services|play-licenses/, f);
});

test("the play check wants the notices of Google's libraries whole, once, and the same in two builds", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "pill-play-notices-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const check = (...files) => {
    const paths = files.map((bytes, i) => (writeFileSync(join(dir, `Pill-${i}`), bytes), join(dir, `Pill-${i}`)));
    const r = spawnSync("bash", [join(MOBILE, "scripts/check-play-notices.sh"), ...paths], { encoding: "utf8" });
    return { status: r.status, output: r.stdout + r.stderr };
  };
  const rule = "=".repeat(80);
  const at = "assets/play-licenses/THIRD_PARTY_NOTICES-google-play-services.txt";
  const titles = [["Animal Sniffer"], ["Checker Framework Annotations"], ["Dagger"], ["Dagger", "Guava JDK5"], ["J2ObjC"], ["JSR 305"], ["Kotlin"], ["Kotlin"], ["Protocol Buffers for Java"]];
  const text = (list = titles) => `${NOTICES_FROM}\n${list.map((names) => `\n${rule}\n${names.join("\n")}\n${rule}\n\n${names.join() === "Dagger" ? "Copyright 2012 The Dagger Authors" : "Words."}\n`).join("")}`;
  const good = realZip({ [at]: text() });
  assert.match(check(good).output, /^check-play-notices: \d+ bytes, sha256 [0-9a-f]{64}\n$/);
  assert.equal(check(realZip({ [`base/${at}`]: text() })).status, 0, "a bundle");
  assert.match(check(good, realZip({ [at]: text(), "classes.dex": "x" })).output, /the same in both/);
  for (const [what, files, why] of [
    ["none", [realZip({ "classes.dex": "" })], /should be there once, and there is: none/],
    ["the web client's", [realZip({ "assets/public/licenses/THIRD_PARTY_NOTICES-google-play-services.txt": text() })], /should be there once, and there is: assets\/public/],
    ["another beside it", [realZip({ [at]: text(), "assets/public/licenses/THIRD_PARTY_NOTICES-google-play-services.txt": text() })], /should be there once/],
    ["no first line", [realZip({ [at]: text().slice(1) })], /does not say where it is from/],
    ["CRLF", [realZip({ [at]: text().replaceAll("\n", "\r\n") })], /do not all end in LF/],
    ["one missing", [realZip({ [at]: text(titles.filter(([n]) => n !== "J2ObjC")) })], /no notice of J2ObjC$/m],
    ["Dagger's own missing, its name there", [realZip({ [at]: text(titles.filter((names) => names.join() !== "Dagger")) })], /no "Copyright 2012 The Dagger Authors"$/m],
    ["two that differ", [good, realZip({ [at]: `${text()}\n` })], /do not have the same notices/],
  ]) {
    const r = check(...files);
    assert.equal(r.status, 1, `${what}\n${r.output}`);
    assert.match(r.output, why, what);
  }
  assert.equal(check("no zip").status, 1);
});

test("the foss check refuses Google classes and build metadata, in an APK and a bundle", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "pill-foss-check-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const check = (bytes) => {
    writeFileSync(join(dir, "Pill-foss"), bytes);
    const r = spawnSync("bash", [join(MOBILE, "scripts/check-foss-apk.sh"), join(dir, "Pill-foss")], { encoding: "utf8" });
    return { status: r.status, output: r.stdout + r.stderr };
  };
  // Tink and ZXing are Google's too, and free software: only the proprietary packages are refused.
  const dex = "Lcom/google/crypto/tink/subtle/X25519; Lcom/google/zxing/Reader; com.google.android.gms";
  const good = realZip({ "classes.dex": dex, "classes2.dex": dex });
  assert.deepEqual([check(good).status, /not signed/.test(check(good).output)], [0, true]);
  assert.equal(check(withSigningBlock(good, [0xf05368c0])).status, 0, "v3");
  const signed = check(withSigningBlock(good, [0x7109871a]));
  assert.equal(signed.status, 0, signed.output);
  assert.match(signed.output, /signing block: 0x7109871a/);
  for (const [what, bytes, why] of [
    ["Firebase", realZip({ "classes.dex": dex, "classes2.dex": "Lcom/google/firebase/FirebaseApp;" }), /classes2\.dex names 1 Google classes: com\/google\/firebase\/FirebaseApp/],
    ["Play services", realZip({ "classes.dex": "Lcom/google/android/gms/tasks/Task;" }), /com\/google\/android\/gms\/tasks\/Task/],
    ["Google Play's libraries", realZip({ "classes.dex": "Lcom/google/android/play/core/review/ReviewManager;" }), /com\/google\/android\/play\/core\/review\/ReviewManager/],
    ["ML Kit", realZip({ "classes.dex": "Lcom/google/mlkit/vision/barcode/BarcodeScanner;" }), /com\/google\/mlkit\/vision\/barcode\/BarcodeScanner/],
    ["a Firebase library's file", realZip({ "classes.dex": dex, "firebase-messaging.properties": "" }), /a Google library's file: firebase-messaging\.properties/],
    ["a Play services library's file, in a bundle", realZip({ "base/dex/classes.dex": dex, "base/root/play-services-tasks.properties": "" }), /a Google library's file: base\/root\/play-services-tasks\.properties/],
    ["the notices of Google's libraries", realZip({ "classes.dex": dex, "assets/play-licenses/x.txt": "" }), /the notices of Google's libraries: assets\/play-licenses\/x\.txt/],
    ["their words under another name", realZip({ "classes.dex": dex, "assets/public/licenses/a.txt": `${NOTICES_FROM}\n` }), /the notices of Google's libraries: assets\/public\/licenses\/a\.txt/],
    ["a bundle's dex", realZip({ "base/dex/classes.dex": "Lcom/google/android/datatransport/Event;" }), /base\/dex\/classes\.dex names/],
    ["the signing block's list", withSigningBlock(good, [0x7109871a, 0x504b4453]), /DependencyInfoBlock, 0x504b4453/],
    ["a bundle's list", realZip({ "base/dex/classes.dex": dex, "BUNDLE-METADATA/com.android.tools.build.libraries/dependencies.pb": "" }), /build metadata: .*dependencies\.pb/],
    ["the Git commit", realZip({ "classes.dex": dex, "META-INF/version-control-info.textproto": "" }), /build metadata: .*version-control-info/],
    ["no dex", realZip({ "a.txt": "" }), /no classes\.dex to check/],
    ["a v1 signature alone", withSigningBlock(good, [0x42726577]), /no v2 or v3 signature/],
    // One name twice: the first is what an old Android runs, the last what most tools read.
    ["a second classes.dex", twice("classes.dex", "Lcom/google/firebase/FirebaseApp;", dex), /more than one classes\.dex[\s\S]*classes\.dex names 1 Google classes/],
  ]) {
    const r = check(bytes);
    assert.equal(r.status, 1, `${what}\n${r.output}`);
    assert.match(r.output, why, what);
  }
  assert.equal(check("no zip").status, 2);
  // Other libraries' files are fine, and a signing block whose sizes lie is refused in words, never a crash.
  assert.equal(check(realZip({ "classes.dex": dex, "kotlin-tooling.properties": "", "META-INF/androidx.core_core.version": "" })).status, 0);
  const block = withSigningBlock(good, [0x7109871a]);
  const magic = block.lastIndexOf("APK Sig Block 42", undefined, "latin1");
  const [size, pair, end] = [magic - 8, magic - 24, block.lastIndexOf("PK\x05\x06", undefined, "latin1")];
  const lie = (write) => {
    const bytes = Buffer.from(block);
    write(bytes);
    return check(bytes);
  };
  for (const [what, write, why] of [
    ["a size of nothing", (b) => b.writeBigUInt64LE(0n, size), /its size is wrong/],
    ["a size past the start of the file", (b) => b.writeBigUInt64LE(1n << 40n, size), /its size is wrong/],
    ["a size its first copy does not repeat", (b) => b.writeBigUInt64LE(41n, size), /its size is wrong/],
    ["a part of no length", (b) => b.writeBigUInt64LE(0n, pair), /a part of it has a wrong length/],
    ["a part longer than the block", (b) => b.writeBigUInt64LE(1n << 40n, pair), /a part of it has a wrong length/],
  ]) {
    const r = lie(write);
    assert.equal(r.status, 1, `${what}\n${r.output}`);
    assert.match(r.output, new RegExp(`the signing block cannot be read: ${why.source}`), what);
    assert.doesNotMatch(r.output, /Traceback/, what);
  }
  // Nor is a central directory placed past the end of the file ever taken for "not signed".
  const lost = lie((b) => b.writeUInt32LE(0xfffffff0, end + 16));
  assert.notEqual(lost.status, 0, lost.output);
});

/** What `android-version.sh` says of a tag: `{ name, code }`, or `{ refused }`. */
function androidVersion(tag, script = join(MOBILE, "scripts/android-version.sh")) {
  const r = spawnSync("bash", [script, tag], { encoding: "utf8" });
  if (r.status !== 0) return { refused: r.stderr };
  const [, name, code] = /^PILL_ANDROID_VERSION_NAME=(.*)\nPILL_ANDROID_VERSION_CODE=(\d+)\n$/.exec(r.stdout);
  return { name, code: Number(code) };
}

test("a release tag stands for one Android version, a later one always for a higher code", () => {
  assert.deepEqual(androidVersion("mobile-v1.2.0"), { name: "1.2.0", code: 10200900 });
  assert.deepEqual(androidVersion("v1.2.0"), androidVersion("mobile-v1.2.0"));
  assert.deepEqual(androidVersion("mobile-v1.2.0-beta.3"), { name: "1.2.0-beta.3", code: 10200303 });
  const order = ["v0.0.1", "v0.1.0", "v1.0.0-alpha.1", "v1.0.0-alpha.99", "v1.0.0-beta.1", "v1.0.0-rc.1", "v1.0.0-rc.99", "v1.0.0", "v1.0.1-alpha.1", "v1.0.99", "v1.1.0", "v1.99.99", "v2.0.0", "v10.0.0", "v209.99.99"];
  const codes = order.map((t) => androidVersion(t).code);
  for (let i = 1; i < codes.length; i++) assert.ok(codes[i] > codes[i - 1], `${order[i]} is above ${order[i - 1]}`);
  assert.ok(codes[0] >= 1 && codes.at(-1) <= 2_100_000_000);
  assert.ok(androidVersion("v0.0.1").code > 2, "above the codes already in the stores");
  for (const bad of ["1.2.0", "v1.2", "v1.2.3.4", "v01.2.3", "v1.100.0", "v1.0.100", "v210.0.0", "v1.0.0-beta", "v1.0.0-beta.0", "v1.0.0-beta.100", "v1.0.1-redpill.2", "v1.0.0+1", "mobile-1.0.0", "v1.0.0\nv2.0.0", ""]) {
    assert.ok(androidVersion(bad).refused, JSON.stringify(bad));
  }
});

test("HEAD reads the tag on the commit, a mobile-v one first, and never guesses", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-android-version-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const script = join(root, "android-version.sh");
  copyFileSync(join(MOBILE, "scripts/android-version.sh"), script);
  const git = (...args) => assert.equal(spawnSync("git", ["-C", root, "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "tag.gpgSign=false", "-c", "commit.gpgSign=false", ...args]).status, 0, args.join(" "));
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "-m", "one");
  git("tag", "v1.0.1-redpill.2");
  assert.match(androidVersion("HEAD", script).refused, /no mobile-vX\.Y\.Z or vX\.Y\.Z tag on this commit/);
  git("tag", "v1.4.0");
  assert.equal(androidVersion("HEAD", script).name, "1.4.0");
  git("tag", "mobile-v1.2.0");
  assert.equal(androidVersion("HEAD", script).name, "1.2.0");
  git("tag", "mobile-v1.2.1");
  assert.match(androidVersion("HEAD", script).refused, /more than one release tag on this commit \(mobile-v1\.2\.0 mobile-v1\.2\.1\)/);
  git("commit", "-q", "--allow-empty", "-m", "two");
  assert.match(androidVersion("HEAD", script).refused, /no mobile-v/);
});

/** Runs `build-android.sh` in a copy of its folders, with stand-ins for npm, java and Gradle, which writes the file its
 *  task would and records its arguments and version. `apk` is what that file holds; `files` are written there first, by path. */
function androidBuild(t, args = [], env = {}, apk = realZip({ "classes.dex": otaRoot("stable") }), files = {}) {
  const root = mkdtempSync(join(tmpdir(), "pill-android-build-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const mobile = join(root, "pill/mobile");
  for (const dir of ["bin", "pill/client/app/dist", "pill/mobile/scripts", "pill/mobile/node_modules/@capacitor/android"]) mkdirSync(join(root, dir), { recursive: true });
  cpSync(join(MOBILE, "../crates/release/keys"), join(root, "pill/crates/release/keys"), { recursive: true });
  for (const name of ["build-android.sh", "android-version.sh", "check-foss-apk.sh", "check-ota-channel.sh"]) {
    copyFileSync(join(MOBILE, "scripts", name), join(mobile, "scripts", name));
    chmodSync(join(mobile, "scripts", name), 0o755);
  }
  brandIconGate(root);
  nativeVersions(root);
  for (const [rel, text] of Object.entries(files)) writeFileSync(join(root, rel), text);
  writeFileSync(join(root, "pill/client/app/dist/index.html"), "");
  if (!env.STUB_UNVERSIONED) writeFileSync(join(root, "pill/client/app/dist/pill-build.json"), STAMP);
  writeFileSync(join(root, "release.jks"), "");
  writeFileSync(join(root, "built"), apk);
  const tool = (rel, body) => writeFileSync(join(root, rel), `#!/usr/bin/env bash\n${body}\n`, { mode: 0o755 });
  tool("bin/npm", "exit 0");
  tool("bin/java", "exit 0");
  tool("pill/mobile/scripts/check-elf-alignment.sh", 'echo "elf $(basename "$1")"');
  tool("pill/mobile/scripts/check-play-notices.sh", 'echo "notices $(basename "$1")"');
  tool("pill/mobile/android/gradlew", `echo "gradle $* \${PILL_ANDROID_VERSION_NAME:--} \${PILL_ANDROID_VERSION_CODE:--}"
out() { mkdir -p "app/build/outputs/$(dirname "$1")" && cp "${root}/built" "app/build/outputs/$1"; }
[[ -n "\${PILL_ANDROID_KEYSTORE:-}" ]] && unsigned="" || unsigned=-unsigned
case "\${@: -1}" in
  assemblePlayDebug) out apk/play/debug/app-play-debug.apk ;;
  assembleFossDebug) out apk/foss/debug/app-foss-debug.apk ;;
  assemblePlayRelease) out "apk/play/release/app-play-release$unsigned.apk" ;;
  assembleFossRelease) out "apk/foss/release/app-foss-release$unsigned.apk" ;;
  bundlePlayRelease) out bundle/playRelease/app-play-release.aab ;;
  bundleFossRelease) out bundle/fossRelease/app-foss-release.aab ;;
esac`);
  const r = spawnSync("bash", [join(mobile, "scripts/build-android.sh"), ...args], {
    cwd: root,
    encoding: "utf8",
    env: { PATH: `${join(root, "bin")}:${process.env.PATH}`, HOME: root, ...env },
  });
  const out = join(mobile, "build/android");
  return { status: r.status, output: r.stdout + r.stderr, gradle: /^gradle (.*)$/m.exec(r.stdout)?.[1], built: existsSync(out) ? readdirSync(out) : [] };
}

const KEYSTORE = { PILL_ANDROID_KEYSTORE: "release.jks", PILL_ANDROID_KEYSTORE_PASSWORD: "x", PILL_ANDROID_KEYSTORE_ALIAS: "pill" };

test("the Android build is play unless asked, under the names it always had; foss is a file of its own", (t) => {
  for (const [args, env, task, file] of [
    [[], {}, "assemblePlayDebug", "Pill.apk"],
    [[], KEYSTORE, "assemblePlayRelease", "Pill.apk"],
    [["--bundle"], {}, "bundlePlayRelease", "Pill.aab"],
    [["--aab"], KEYSTORE, "bundlePlayRelease", "Pill.aab"],
    [[], { PILL_ANDROID_FORMAT: "aab" }, "bundlePlayRelease", "Pill.aab"],
    [["--apk"], { PILL_ANDROID_FORMAT: "aab" }, "assemblePlayDebug", "Pill.apk"],
    [["--release"], {}, "assemblePlayRelease", "Pill.apk"],
    [["--flavor", "play"], { PILL_ANDROID_FLAVOR: "foss" }, "assemblePlayDebug", "Pill.apk"],
    [["--flavor", "foss"], {}, "assembleFossDebug", "Pill-foss.apk"],
    [["--flavor", "foss", "--release"], {}, "assembleFossRelease", "Pill-foss.apk"],
    [[], { ...KEYSTORE, PILL_ANDROID_FLAVOR: "foss" }, "assembleFossRelease", "Pill-foss.apk"],
    [["--bundle", "--flavor", "foss"], {}, "bundleFossRelease", "Pill-foss.aab"],
  ]) {
    const what = `${args.join(" ")} ${JSON.stringify(env)}`;
    const b = androidBuild(t, args, env);
    assert.equal(b.status, 0, `${what}\n${b.output}`);
    const ships = file.startsWith("Pill.") && (file.endsWith(".aab") || env === KEYSTORE);
    assert.equal(b.gradle, `--no-daemon ${task} ${ships ? `${NOW} ${androidVersion(`v${NOW}`).code}` : "- -"}`, what);
    assert.deepEqual(b.built, [file], what);
    assert.ok(b.output.includes(`elf ${file}`), "16 KB pages are checked for every build");
    assert.equal(/check-foss-apk: 1 dex/.test(b.output), file.startsWith("Pill-foss"), `${what}: foss alone is checked for Google code`);
    assert.equal(b.output.includes(`notices ${file}`), !file.startsWith("Pill-foss"), `${what}: play alone is checked for the notices of Google's libraries`);
  }
  const google = androidBuild(t, ["--flavor", "foss"], {}, realZip({ "classes.dex": "Lcom/google/firebase/FirebaseApp;" }));
  assert.equal(google.status, 1);
  assert.match(google.output, /Pill-foss\.apk is not fit for a foss store/);
  for (const [args, why] of [[["--flavor", "huawei"], /the flavor must be play or foss, not huawei/], [["--flavor"], /--flavor needs a value/], [["--tag"], /--tag needs a value/], [["--nope"], /unknown argument: --nope/], [["--tag", "v1.0"], /not a release tag: v1\.0/]]) {
    const b = androidBuild(t, args);
    assert.deepEqual([b.status, b.gradle], [1, undefined], args.join(" "));
    assert.match(b.output, why);
  }
});

test("the Android build takes its version from a tag only when asked, and the variables win over it", (t) => {
  const version = (args, env) => androidBuild(t, args, env).gradle?.split(" ").slice(-2).join(" ");
  assert.equal(version(["--tag", "mobile-v1.2.0"]), "1.2.0 10200900");
  assert.equal(version([], { PILL_ANDROID_VERSION_TAG: "v1.2.0-rc.1" }), "1.2.0-rc.1 10200501");
  assert.equal(version(["--tag", "v1.2.0"], { PILL_ANDROID_VERSION_CODE: "7" }), "1.2.0 7");
  assert.equal(version(["--tag", "v1.2.0"], { PILL_ANDROID_VERSION_NAME: "9.0", PILL_ANDROID_VERSION_CODE: "7" }), "9.0 7");
  assert.equal(version([], { PILL_ANDROID_VERSION_NAME: "1.0.0", PILL_ANDROID_VERSION_CODE: "2" }), "1.0.0 2");
  assert.equal(version([]), "- -");
});

test("the version line names the tag only when the tag gave the whole version", (t) => {
  const line = (env) => /^==> Version .*$/m.exec(androidBuild(t, ["--tag", "mobile-v1.2.0"], env).output)?.[0];
  assert.equal(line({}), "==> Version 1.2.0 (10200900), from mobile-v1.2.0");
  assert.equal(line({ PILL_ANDROID_VERSION_CODE: "7" }), "==> Version 1.2.0 (7)");
  assert.equal(line({ PILL_ANDROID_VERSION_NAME: "9.0" }), "==> Version 9.0 (10200900)");
});

test("the check script says why apt gave no JDK, and takes only the exact Corretto it expects", (t) => {
  /** `boat-mobile-check.sh tools` on a machine of `machine` type where apt fails and curl fetches the wrong file. */
  const tools = (machine) => {
    const root = mkdtempSync(join(tmpdir(), "pill-boat-check-"));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    mkdirSync(join(root, "bin"));
    const tool = (name, body) => writeFileSync(join(root, "bin", name), `#!/usr/bin/env bash\n${body}\n`, { mode: 0o755 });
    tool("dpkg", "echo none");
    tool("uname", `echo ${machine}`);
    tool("sudo", 'shift; exec "$@"');
    tool("apt-get", 'echo "E: no such package, says apt" >&2; exit 100');
    tool("curl", 'echo "${@: -1}" >>"$HOME/fetched"; while [[ "$1" != -o ]]; do shift; done; echo wrong >"$2"');
    const r = spawnSync("bash", [join(MOBILE, "scripts/boat-mobile-check.sh"), "tools"], {
      encoding: "utf8",
      env: { PATH: `${join(root, "bin")}:${process.env.PATH}`, HOME: root, PILL_MOBILE_CACHE: join(root, "cache") },
    });
    const fetched = existsSync(join(root, "fetched")) ? readFileSync(join(root, "fetched"), "utf8").trim().split("\n") : [];
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stderr, /apt-get could not install openjdk-21-jdk-headless[^\n]*\nE: no such package, says apt/);
    assert.ok(!existsSync(join(root, "cache/jdk21")), "nothing unchecked is unpacked");
    return { fetched, output: r.stderr };
  };
  for (const [machine, arch] of [["x86_64", "x64"], ["aarch64", "aarch64"], ["arm64", "aarch64"]]) {
    const { fetched, output } = tools(machine);
    assert.equal(fetched.length, 1);
    assert.match(fetched[0], new RegExp(`^https://corretto\\.aws/downloads/resources/(21\\.[\\d.]+)/amazon-corretto-\\1-linux-${arch}\\.tar\\.gz$`));
    assert.match(output, new RegExp(`Corretto 21\\.[\\d.]+ for ${arch} is not the file expected \\(SHA-256\\)`));
  }
  const other = tools("riscv64");
  assert.deepEqual(other.fetched, []);
  assert.match(other.output, /no JDK 21 to fetch for riscv64/);
});

/** The store texts and pictures, a folder for each language, from pill/mobile. */
const STORE_TEXTS = "../../fastlane/metadata/android";

/** Every language's folder in `dir`, as `locales` in repo.py finds them: no file (a Mac's .DS_Store), nothing hidden. */
const storeLocales = (dir) => readdirSync(dir, { withFileTypes: true }).filter((e) => e.isDirectory() && !e.name.startsWith(".")).map((e) => e.name).sort();

/** A store text as it is in its file. Bytes that are not UTF-8 throw. */
const storeText = (file) => new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(readFileSync(file));

/**
 * A store text without its last line break, refused if it is over `limit`: in characters as Python counts them, and
 * without that line break, as fdroidserver cuts what is past the limit and so keeps a text of just that many whole.
 */
const storeTextWithin = (file, limit) => {
  const all = storeText(file);
  const length = [...all.replace(/\n$/, "")].length;
  assert.ok(all.trim() && length <= limit, `${file}: ${length} characters, of ${limit}`);
  assert.doesNotMatch(all, /^\s|[^\S\n]$|\n\n$|\uFEFF|\uFFFD/, `${file}: a space around it, or a character lost`);
  return all.trim();
};

test("F-Droid's texts are where it reads them, in every language, within its limits, under the plain name Pill", () => {
  // `fdroid update` looks under fastlane/ at the repository's root, never in pill/mobile.
  const locales = storeLocales(join(MOBILE, STORE_TEXTS));
  for (const locale of ["en-US", "zh-CN", "zh-TW"]) assert.ok(locales.includes(locale), locale);
  for (const locale of locales) {
    assert.match(locale, /^[a-z]{2,3}(-([A-Z][A-Za-z]+|\d+|[a-z]+))*$/, "named as `fdroid lint` knows a language");
    const within = (name, limit) => storeTextWithin(join(MOBILE, STORE_TEXTS, locale, name), limit);
    assert.equal(storeText(join(MOBILE, STORE_TEXTS, locale, "title.txt")), "Pill\n", locale);
    const short = within("short_description.txt", 80);
    assert.doesNotMatch(short, /\n|[.!?]$|[a-z0-9][.!?] |open source|free software|android/i, `${locale}: what \`fdroid lint\` refuses`);
    const full = within("full_description.txt", 4000);
    for (const word of [/pill-hub/, /\bMIT\b/, ...(locale === "en-US" ? [/self-hosted/i, /no in-app telemetry/i, /no push/i] : [])]) assert.match(full, word, locale);
    const changelogs = join(MOBILE, STORE_TEXTS, locale, "changelogs");
    assert.ok(locale !== "en-US" || existsSync(changelogs), "the changelogs every language falls back on");
    for (const f of existsSync(changelogs) ? readdirSync(changelogs) : []) {
      assert.match(f, /^[1-9]\d*\.txt$/, `${locale}: named by version code`);
      within(`changelogs/${f}`, 500);
    }
  }
});

test("a store text may have as many characters as its limit, and only folders are taken for languages", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-store-texts-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const file = join(root, "text.txt");
  const within = (text, limit) => {
    writeFileSync(file, text);
    return storeTextWithin(file, limit);
  };
  for (const limit of [80, 500, 4000]) {
    // One character each, of one, three and four bytes.
    for (const c of ["a", "智", "🤖"]) {
      const full = c.repeat(limit);
      assert.equal(within(`${full}\n`, limit), full);
      assert.equal(within(full, limit), full);
      assert.throws(() => within(`${full}${c}\n`, limit), new RegExp(`${limit + 1} characters, of ${limit}`));
      assert.throws(() => within(`${full}${c}`, limit), new RegExp(`${limit + 1} characters, of ${limit}`));
    }
    // The last line break alone is left out of the count.
    assert.throws(() => within(`${"a".repeat(limit)}\n\n`, limit), new RegExp(`${limit + 1} characters, of ${limit}`));
  }
  assert.throws(() => within("\n", 80), /0 characters, of 80/);

  for (const dir of ["zh-CN", "en-US", ".cache"]) mkdirSync(join(root, "store", dir), { recursive: true });
  for (const name of [".DS_Store", "README.md"]) writeFileSync(join(root, "store", name), "");
  assert.deepEqual(storeLocales(join(root, "store")), ["en-US", "zh-CN"]);
});

test("the draft F-Droid recipe builds the foss flavor, at the version its tag stands for", () => {
  const recipe = read("docs/dev.pill.app.yml");
  assert.match(recipe, /^ {4}gradle:\n {6}- foss$/m);
  assert.match(recipe, /^ {4}subdir: pill\/mobile\/android\/app$/m);
  const name = /^ {2}- versionName: (.+)$/m.exec(recipe)[1];
  assert.deepEqual({ name, code: Number(/^ {4}versionCode: (\d+)$/m.exec(recipe)[1]) }, androidVersion(`mobile-v${name}`));
  // The version reaches Gradle as the properties the build file reads.
  assert.match(recipe, /pillVersionName=\$\$VERSION\$\$/);
  assert.match(recipe, /pillVersionCode=\$\$VERCODE\$\$/);
});

const workflow = (name) => read(`../../.github/workflows/${name}`);

/** Whether a workflow's first job runs for an event: its `if`, read as GitHub does (`contains` and `startsWith` ignore case). */
function jobRuns(name, event, tag, prerelease = false) {
  const condition = /^ {4}if: >-\n((?: {6}.*\n)+)/m.exec(workflow(name))[1].trim();
  const expression = /^\$\{\{([\s\S]+)\}\}$/.exec(condition)[1];
  const release = event === "release" ? { tag_name: tag, prerelease } : undefined;
  // A property of nothing is null to GitHub, an error to JavaScript.
  const js = expression.replaceAll("github.event.release.", "github.event.release?.").replaceAll(/([^=!])==([^=])/g, "$1===$2");
  const text = (v) => String(v ?? "").toLowerCase();
  return Boolean(new Function("github", "inputs", "contains", "startsWith", `return (${js});`)(
    { event_name: event, event: { release } },
    { tag: event === "workflow_dispatch" ? tag : undefined },
    (a, b) => text(a).includes(text(b)),
    (a, b) => text(a).startsWith(text(b)),
  ));
}

test("a mobile app's release starts neither the mirror nor the web app's deploy, and a run by hand still refuses its tag", () => {
  // The mirror is run by hand alone: no release published starts it.
  const triggers = (name) => [.../^on:\n((?: {2}.*\n)+)/m.exec(workflow(name))[1].matchAll(/^ {2}(\w+):/gm)].map((m) => m[1]);
  assert.deepEqual(triggers("mirror.yml"), ["workflow_dispatch"]);
  assert.deepEqual(triggers("deploy-app-pages.yml"), ["release", "workflow_dispatch"]);
  for (const name of ["mirror.yml", "deploy-app-pages.yml"]) {
    for (const [event, tag, runs] of [
      ...(name === "mirror.yml" ? [] : [
        ["release", "v1.2.0", true],
        ["release", "v1.2.0-redpill.3", false],
        ["release", "mobile-v1.0.1", false],
        ["release", "mobile-v1.0.1-beta.1", false],
        ["release", "vmobile-v1", true], // its tag check then fails it, out loud
      ]),
      ["workflow_dispatch", "v1.2.0", true],
      ["workflow_dispatch", "mobile-v1.0.1", true],
    ]) assert.equal(jobRuns(name, event, tag), runs, `${name}: ${event} ${tag}`);
    const line = /^ {10}(\[\[ "\$tag" =~ .+)$/m.exec(workflow(name))[1];
    const taken = (tag) => spawnSync("bash", ["-c", `tag="$1"; ${line}`, "bash", tag]).status === 0;
    assert.ok(taken("v1.2.0"), name);
    for (const tag of ["mobile-v1.0.1", "vmobile-v1", "1.2.0", "v1.2", "main"]) assert.ok(!taken(tag), `${name}: ${tag}`);
  }
  assert.equal(jobRuns("deploy-app-pages.yml", "release", "v1.2.0", true), false, "a prerelease is still skipped");
  assert.equal(jobRuns("mirror.yml", "workflow_dispatch", "v1.2.0-redpill.3"), false, "a Redpill build is still never mirrored, by hand either");
});

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const APK_KEY = "a1".repeat(32);
const REPO_PASS = "repo-store-secret";

/** A foss APK as the stand-ins below read it: signed (a signing block, and the certificate `key`), of one version. */
function fossApk({ key = APK_KEY, code = 10001900, name = "1.0.1", id = "dev.pill.app", dex = dexDump(), signed = true, files = {}, more = "" } = {}) {
  const zip = realZip({ "classes.dex": dex, "lib/arm64-v8a/libpill.so": "0x4000", key, badging: `package: name='${id}' versionCode='${code}' versionName='${name}' platformBuildVersionName='17'\n${more}`, ...files });
  return signed ? withSigningBlock(zip, [0x7109871a]) : zip;
}

/** A repository's key made by the real keytool, as bytes. `dates` are its -startdate and -validity. */
function repoKey(name, dates = ["-validity", "10000"]) {
  const dir = mkdtempSync(join(tmpdir(), "pill-fdroid-key-"));
  try {
    const r = spawnSync("keytool", ["-genkeypair", "-keystore", "k.p12", "-storetype", "PKCS12", "-alias", "pill-fdroid-repo", "-keyalg", "RSA", "-keysize", "2048", "-dname", `CN=${name}`, "-storepass", REPO_PASS, ...dates], { cwd: dir, encoding: "utf8" });
    assert.equal(r.status, 0, r.stdout + r.stderr);
    return readFileSync(join(dir, "k.p12"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Runs `publish-fdroid-repo.sh` with stand-ins for every tool that reads a real APK, signs, or uploads. A keystore is its own
 *  certificate here, unless `key` is a real one (`repoKey`): then the JDK's own tools sign and verify. `docker` runs what the
 *  script mounts as fdroidserver, with only the variables it is passed; that writes the index a real one would of what it
 *  was given, but for what `breaks` names. `aws` keeps a bucket in a folder and logs each call. `args` and `env` are added to a
 *  good dry run's; null drops one. The script is run from a copy that expects the stand-in's SHA-256, beside the real rest. */
function fdroidRepo(t, { key, apk = fossApk(), args = {}, env = {}, breaks = "", root = mkdtempSync(join(tmpdir(), "pill-fdroid-repo-")), files = {}, flags = [] } = {}) {
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const dir of ["bin", "tmp", "bucket", "sdk/build-tools/1.0.0"]) mkdirSync(join(root, dir), { recursive: true });
  for (const dir of ["tree/pill/mobile/scripts", "tree/fastlane", "tree/pill/client", "src/fdroidserver-2.4.6"]) mkdirSync(join(root, dir), { recursive: true });
  const tool = (rel, body, by = "bash") => writeFileSync(join(root, rel), `#!/usr/bin/env ${by}\n${body}\n`, { mode: 0o755 });
  const entry = 'entry() { python3 -I -c "import sys, zipfile; sys.stdout.write(zipfile.ZipFile(sys.argv[1]).read(sys.argv[2]).decode())" "$@"; }';
  tool("bin/llvm-readelf", 'echo "  LOAD 0x0 0x0 0x0 0x0 0x0 R E $(cat "$2")"');
  tool("bin/zipalign", "exit 0");
  tool("sdk/build-tools/1.0.0/dexdump", 'cat "$1"');
  tool("sdk/build-tools/1.0.0/aapt2", `${entry}\nentry "$3" badging`);
  tool("sdk/build-tools/1.0.0/apksigner", `${entry}\n[[ "$1 $2 $3" == "verify --min-sdk-version 26" ]] || exit 99
key="$(entry "\${@: -1}" key)"
[[ "$key" != tampered ]] || { echo "DOES NOT VERIFY"; exit 1; }
for k in $key; do echo "Signer #1 certificate SHA-256 digest: $k"; echo "Signer #1 public key SHA-256 digest: ${"0".repeat(64)}"; done
echo "Source Stamp Signer certificate SHA-256 digest: ${"f".repeat(64)}"`);
  if (!key) tool("bin/keytool", `${entry}
if [[ "$1" == -exportcert ]]; then
  [[ "$*" == *"-storepass:env PILL_FDROID_REPO_KEYSTORE_PASS"* && "$PILL_FDROID_REPO_KEYSTORE_PASS" == ${REPO_PASS} ]] || { echo "password was incorrect"; exit 1; }
  while [[ "$1" != -keystore ]]; do shift; done; store="$2"; while [[ "$1" != -file ]]; do shift; done; cp "$store" "$2"
else
  while [[ "$1" != -jarfile ]]; do shift; done
  python3 -I -c "import hashlib, sys, zipfile; h = hashlib.sha256(zipfile.ZipFile(sys.argv[1]).read('META-INF/KEY')).hexdigest().upper(); print('\\t SHA1: 00\\n\\t SHA256: ' + ':'.join(h[i:i + 2] for i in range(0, 64, 2)))" "$2"
fi`);
  if (!key) tool("bin/jarsigner", `${entry}\n[[ "$*" == *" -verify -strict "* ]] || exit 99
status="$(entry "\${@: -1}" META-INF/STATUS)"\n[[ "$status" != 4 ]] || echo "Reason: PKIX path building failed"\nexit "$status"`);
  const fdroid = `import glob, hashlib, json, os, re, subprocess, sys, time, zipfile
assert sys.argv[1:] == ["update", "--pretty"]
config = dict(line.split(": ", 1) for line in open("config.yml").read().splitlines())
config = {k: json.loads(v) for k, v in config.items()}
assert os.stat("config.yml").st_mode & 0o77 == 0
assert "AWS_SECRET_ACCESS_KEY" not in os.environ
keystore = os.environ.get("KEYSTORE", config["keystore"])
def jar(name, held, breaks):
    """A jar of the index, signed as the stand-ins or the JDK read it, with its "breaks" done to it."""
    path = f"repo/{name}.jar"
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(f"{name}.json", held)
        if breaks == "and more": z.writestr("more.json", "{}")
        if "REAL" not in os.environ:
            z.writestr("META-INF/KEY", b"another key" if breaks == "another signer" else open(keystore, "rb").read())
            z.writestr("META-INF/STATUS", {"not signed": "0", "a bad signature": "1"}.get(breaks, "4"))
    if "REAL" in os.environ and breaks != "not signed":
        hash = "SHA1" if name == "index-v1" else "SHA256"
        subprocess.run(["jarsigner", "-keystore", "/".join([os.environ["HOME"], "other.p12"]) if breaks == "another signer" else keystore, "-storepass:env", "PILL_FDROID_REPO_KEYSTORE_PASS", "-digestalg", hash, "-sigalg", hash + "withRSA", path, config["repo_keyalias"]], check=True, stdout=subprocess.DEVNULL)
for k in ("keystorepass", "keypass"): assert os.environ[config[k]["env"]]
breaks = os.environ.get("BREAKS", "")
sha = lambda p: hashlib.sha256(open(p, "rb").read()).hexdigest()
def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    open(path, "w").write(text)
versions = {}
for f in sorted(f for f in os.listdir("repo") if f.endswith(".apk")):
    z = zipfile.ZipFile("repo/" + f)
    m = re.search(r"versionCode='(\\d+)' versionName='([^']*)'", z.read("badging").decode())
    versions[sha("repo/" + f)] = {"file": {"name": "/" + f, "sha256": sha("repo/" + f)}, "manifest": {"versionCode": int(m[1]), "versionName": m[2], "signer": {"sha256": [z.read("key").decode()]}}}
if breaks == "drops an APK": versions.pop(min(versions))
write("repo/icons/" + config["repo_icon"], open(config["repo_icon"], "rb").read().hex())
write("repo/icons-640/dev.pill.app.10001900.png", "icon")
write("repo/dev.pill.app/en-US/featureGraphic.png", "art")
for shot in glob.glob("metadata/dev.pill.app/*/images/*Screenshots/*.*"):
    _, _, locale, _, kind, name = shot.split("/")
    write(f"repo/dev.pill.app/{locale}/{kind}/{name}", open(shot).read())
write("repo/dev.pill.app/en-US/featureGraphic_" + "x" * 43 + "=.png", "art")
yml = open("metadata/dev.pill.app.yml").read()
metadata = {k[0].lower() + k[1:]: json.loads(v) if v[0] == '"' else v for k, v in re.findall(r"^(\\w+): (.+)$", yml, re.M)}
metadata["categories"] = re.findall(r"^  - (?!versionName)(.+)$", yml, re.M)
for field, file, limit in (("name", "title.txt", 50), ("summary", "short_description.txt", 80), ("description", "full_description.txt", 4000)):
    metadata[field] = {l: open(f"metadata/dev.pill.app/{l}/{file}", encoding="utf-8").read()[:limit] for l in os.listdir("metadata/dev.pill.app")}
if breaks == "drops a language": del metadata["summary"]["zh-CN"]
if breaks == "garbles a language": metadata["description"]["zh-TW"] = metadata["description"]["zh-TW"].encode().decode("ascii", "replace")
write("repo/dev.pill.app/en-US/icon_" + "x" * 43 + "=.png", open("metadata/dev.pill.app/en-US/images/icon.png", "rb").read().hex())
if breaks != "no icon": metadata["icon"] = {"en-US": {"name": "/dev.pill.app/en-US/icon_" + "x" * 43 + "=.png", "sha256": sha("repo/dev.pill.app/en-US/icon_" + "x" * 43 + "=.png")}}
if breaks == "no author's email": del metadata["authorEmail"]
stamp = 1 if breaks == "an old clock" else int(time.time() * 1000)
index = {"repo": {"address": config["repo_url"], "timestamp": stamp, "icon": {"en-US": {"name": "/icons/" + config["repo_icon"], "sha256": sha("repo/icons/" + config["repo_icon"])}}}, "packages": {"dev.pill.app": {"metadata": metadata, "versions": versions}}}
write("repo/index-v2.json", json.dumps(index))
v1 = json.dumps({"password": os.environ["PILL_FDROID_REPO_KEYSTORE_PASS"]} if breaks == "a leaked password" else {"apps": []})
write("repo/index-v1.json", v1)
jar("index-v1", "{}" if breaks == "index-v1.jar: another index" else v1, breaks.removeprefix("index-v1.jar: "))
for f in ("status/update.json", "status/running.json", "index.html", "index.css", "index.png", "index.xml", "index.jar", "altstore-index.json"): write("repo/" + f, "x")
if breaks == "an unknown file": write("repo/notes.md", "x")
write("repo/entry.json", json.dumps({"index": {"name": "/index-v2.json", "sha256": "0" * 64 if breaks == "another index" else sha("repo/index-v2.json"), "size": os.stat("repo/index-v2.json").st_size + (breaks == "another size")}}))
jar("entry", open("repo/entry.json").read(), breaks.removeprefix("entry.jar: "))`;
  tool("bin/fdroid", fdroid, "python3");
  writeFileSync(join(root, "src/fdroidserver-2.4.6/fdroid"), fdroid);
  const packed = spawnSync("tar", ["-czf", "fdroidserver.tar.gz", "-C", "src", "fdroidserver-2.4.6"], { cwd: root, encoding: "utf8" });
  assert.equal(packed.status, 0, packed.stderr);
  tool("bin/curl", `[[ "$*" == "--proto =https --tlsv1.2 "*" https://files.pythonhosted.org/"* ]] || exit 99
while [[ "$1" != -o ]]; do shift; done
if [[ "$BREAKS" == "another fdroidserver" ]]; then echo wrong >"$2"; else cp "$HOME/fdroidserver.tar.gz" "$2"; fi`);
  tool("bin/docker", `import os, subprocess, sys
args, mounts, env, flags = sys.argv[1:], {}, {}, []
open(os.environ["HOME"] + "/docker.log", "a").write(" ".join(args) + "\\n")
assert args.pop(0) == "run"
while args[0].startswith("-"):
    flag = args.pop(0)
    if flag == "--rm": continue
    value = args.pop(0)
    if flag == "--mount":
        parts = dict(p.split("=", 1) for p in value.split(",") if "=" in p)
        mounts[parts["dst"]] = parts["src"]
    elif flag == "-e":
        name, given, text = value.partition("=")
        env[name] = text if given else os.environ[name]
    else: flags.append(flag + " " + value)
for f in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges", "-w /build"): assert f in flags, f
image, python, program, *rest = args
assert "@sha256:" in image and python == "python3"
home = os.environ["HOME"]
env.update(PATH=os.environ["PATH"], HOME=home, KEYSTORE=mounts["/repo.keystore"], **{k: os.environ[k] for k in ("BREAKS", "REAL") if k in os.environ})
sys.exit(subprocess.run([python, program.replace("/fdroidserver", mounts["/fdroidserver"], 1), *rest], cwd=mounts["/build"], env=env).returncode)`, "python3");
  tool("bin/aws", `[[ "$1 $2" == "s3 cp" && -n "$AWS_ACCESS_KEY_ID" && "$AWS_DEFAULT_REGION $AWS_REQUEST_CHECKSUM_CALCULATION $AWS_RESPONSE_CHECKSUM_VALIDATION" == "auto when_required when_required" ]] || exit 99
[[ "$*" == *"--endpoint-url https://r2.example.com --only-show-errors"* ]] || exit 98
from="$3" to="$4" cache="" type=""; shift 4
while [[ $# -gt 0 ]]; do case "$1" in --cache-control) cache="$2"; shift ;; --content-type) type="$2"; shift ;; esac; shift; done
bucket="$HOME/bucket"
if [[ "$from" == s3://* ]]; then
  echo "get \${from#s3://fdroid-pill-dev/}" >>"$HOME/aws.log"
  [[ "$BREAKS" != "a refused read" ]] || { echo "An error occurred (403) when calling the HeadObject operation: Forbidden" >&2; exit 1; }
  file="$bucket/\${from#s3://fdroid-pill-dev/}"
  [[ -f "$file" ]] || { echo "An error occurred (404) when calling the HeadObject operation: Key \\"x\\" does not exist" >&2; exit 1; }
  cp "$file" "$to"
else
  key="\${to#s3://fdroid-pill-dev/}"
  printf 'put %s\\t%s\\t%s\\n' "$key" "$cache" "$type" >>"$HOME/aws.log"
  [[ "$BREAKS" != "a failed upload" || "$key" != repo/index-v2.json ]] || exit 1
  mkdir -p "$(dirname "$bucket/$key")"
  cp "$from" "$bucket/$key"
  [[ "$BREAKS" != "a corrupted upload" || "$key" != repo/entry.jar ]] || echo x >>"$bucket/$key"
fi`);
  writeFileSync(join(root, "Pill-foss.apk"), apk);
  writeFileSync(join(root, "repo.p12"), key ?? "the repository's certificate");
  // The checkout as the script finds it from where it is: links to the real one, but for the hash it expects.
  const link = (from, to) => { rmSync(join(root, "tree", to), { recursive: true, force: true }); symlinkSync(from, join(root, "tree", to)); };
  link(join(MOBILE, "../../fastlane"), "fastlane");
  link(join(MOBILE, "../client"), "pill/client");
  for (const name of ["fdroid", "docs", "scripts/check-foss-apk.sh", "scripts/check-elf-alignment.sh", "scripts/check-release-dex.sh"]) link(join(MOBILE, name), `pill/mobile/${name}`);
  const pinned = /^FDROIDSERVER_SHA256=[0-9a-f]{64}$/m;
  assert.match(read("scripts/publish-fdroid-repo.sh"), pinned);
  const script = join(root, "tree/pill/mobile/scripts/publish-fdroid-repo.sh");
  writeFileSync(script, read("scripts/publish-fdroid-repo.sh").replace(pinned, `FDROIDSERVER_SHA256=${sha256(readFileSync(join(root, "fdroidserver.tar.gz")))}`));
  for (const [rel, bytes] of Object.entries(files)) {
    mkdirSync(join(root, rel, ".."), { recursive: true });
    writeFileSync(join(root, rel), bytes);
  }
  rmSync(join(root, "aws.log"), { force: true });
  const given = { "--apk": "Pill-foss.apk", "--repo-keystore": "repo.p12", "--out": "site", ...args };
  const vars = { PILL_FDROID_REPO_KEYSTORE_PASS: REPO_PASS, ...env };
  const r = spawnSync("bash", [script, ...flags, ...Object.entries(given).filter(([, v]) => v !== null).flat()], {
    cwd: root,
    encoding: "utf8",
    env: { PATH: `${join(root, "bin")}:${process.env.PATH}`, HOME: root, TMPDIR: join(root, "tmp"), ANDROID_HOME: join(root, "sdk"), BREAKS: breaks, ...(key ? { REAL: "1" } : {}), ...Object.fromEntries(Object.entries(vars).filter(([, v]) => v !== null)) },
  });
  assert.deepEqual(readdirSync(join(root, "tmp")), [], "nothing is left behind");
  const log = existsSync(join(root, "aws.log")) ? readFileSync(join(root, "aws.log"), "utf8").trim().split("\n") : [];
  const out = join(root, given["--out"] ?? "site");
  return { status: r.status, output: r.stdout + r.stderr, root, out, log, puts: log.filter((l) => l.startsWith("put ")).map((l) => l.slice(4).split("\t")) };
}

const R2 = { R2_ENDPOINT: "https://r2.example.com", AWS_ACCESS_KEY_ID: "id", AWS_SECRET_ACCESS_KEY: "r2-secret-value", PILL_FDROID_APK_SIGNING_SHA256: APK_KEY };
const noJdk = ["keytool", "jarsigner"].some((tool) => spawnSync(tool, ["-help"]).error) ? "no JDK on this machine" : false;
const noPublisher = noUnzip || (process.features.typescript ? false : "this Node does not read TypeScript");

test("the F-Droid repository is built whole by a dry run, which uploads nothing", { skip: noPublisher }, (t) => {
  const apk = fossApk();
  const b = fdroidRepo(t, { apk });
  assert.equal(b.status, 0, b.output);
  assert.deepEqual(b.log, []);
  assert.match(b.output, /nothing says that this is the right key/);
  assert.match(b.output, /Dry run: nothing uploaded/);
  assert.deepEqual(readdirSync(b.out).sort(), ["icon.png", "index.html", "repo", "repo-qr.svg", "robots.txt"]);
  // Neither fdroid's own pages nor its record of the run (status/).
  assert.deepEqual(readdirSync(join(b.out, "repo")).sort(), ["dev.pill.app", "dev.pill.app_10001900.apk", "entry.jar", "entry.json", "icons", "icons-640", "index-v1.jar", "index-v1.json", "index-v2.json"]);
  assert.deepEqual(readFileSync(join(b.out, "repo/dev.pill.app_10001900.apk")), apk);
  for (const e of readdirSync(b.out, { recursive: true, withFileTypes: true })) {
    if (e.isFile()) assert.ok(!readFileSync(join(e.parentPath, e.name)).includes(REPO_PASS), e.name);
  }
  const metadata = JSON.parse(readFileSync(join(b.out, "repo/index-v2.json"), "utf8")).packages["dev.pill.app"].metadata;
  assert.match(metadata.icon["en-US"].name, /^\/dev\.pill\.app\/en-US\/icon_/, "the app is listed with its icon");
  delete metadata.icon;
  const locales = storeLocales(join(MOBILE, STORE_TEXTS));
  for (const [field, file] of [["name", "title.txt"], ["summary", "short_description.txt"], ["description", "full_description.txt"]]) {
    assert.deepEqual(metadata[field], Object.fromEntries(locales.map((l) => [l, read(`${STORE_TEXTS}/${l}/${file}`)])), `the ${field} in every language`);
    delete metadata[field];
  }
  assert.deepEqual(metadata, {
    // What Pill Legal approved for the listing (F-04, F-05).
    authorName: "Pill Technologies OÜ",
    authorEmail: "support@pill.dev",
    license: "MIT",
    webSite: "https://pill.dev",
    sourceCode: "https://github.com/pill-tech/pill",
    issueTracker: "https://github.com/pill-tech/pill/issues",
    changelog: "https://github.com/pill-tech/pill/releases",
    categories: ["Development", "Remote Access"],
    autoName: "Pill",
    allowedAPKSigningKeys: APK_KEY,
    currentVersion: "1.0.1",
    currentVersionCode: "10001900",
  });
  // The key may be written as keytool and Play write it. A dry run may take the fdroid on PATH, with the same result.
  const expected = fdroidRepo(t, { flags: ["--local-fdroid"], args: { "--expected-apk-sha256": APK_KEY.toUpperCase().match(/../g).join(":") } });
  assert.equal(expected.status, 0, expected.output);
  assert.doesNotMatch(expected.output, /nothing says/);
  assert.ok(!existsSync(join(expected.root, "docker.log")), "no container then");
  assert.deepEqual(readdirSync(join(expected.out, "repo")).sort(), readdirSync(join(b.out, "repo")).sort());
});

test("the F-Droid repository takes no APK that is unsigned, of another key or app, or unfit for F-Droid", { skip: noPublisher }, (t) => {
  const google = "Lcom/google/firebase/FirebaseApp;";
  for (const [what, options, why] of [
    ["unsigned", { apk: fossApk({ signed: false }) }, /the APK is not signed/],
    ["changed after it was signed", { apk: fossApk({ key: "tampered" }) }, /signature does not verify[\s\S]*DOES NOT VERIFY/],
    ["the wrong key", { apk: fossApk({ key: "b2".repeat(32) }), env: { PILL_FDROID_APK_SIGNING_SHA256: APK_KEY } }, /signed with the wrong key/],
    ["the wrong key, by the option", { args: { "--expected-apk-sha256": "b2".repeat(32) } }, /signed with the wrong key/],
    ["two signers", { apk: fossApk({ key: `${APK_KEY} ${"b2".repeat(32)}` }) }, /2 signing certificates, not one/],
    ["Google's classes", { apk: fossApk({ dex: dexDump() + google }) }, /names 1 Google classes[\s\S]*not fit for F-Droid/],
    ["the dependency list", { apk: withSigningBlock(fossApk({ signed: false }), [0x7109871a, 0x504b4453]) }, /DependencyInfoBlock/],
    ["a v1 signature alone", { apk: withSigningBlock(fossApk({ signed: false }), [0x42726577]) }, /no v2 or v3 signature/],
    ["another app", { apk: fossApk({ id: "dev.pill.other" }) }, /it is dev\.pill\.other, not dev\.pill\.app/],
    ["a debuggable build", { apk: fossApk({ more: "application-debuggable\n" }) }, /debuggable/],
    ["a version name that is markup", { apk: fossApk({ name: "<b>1" }) }, /version name/],
    ["4 KB pages", { apk: fossApk({ files: { "lib/arm64-v8a/libpill.so": "0x1000" } }) }, /not 16 KB aligned/],
    ["a class R8 dropped", { apk: fossApk({ dex: dexDump("Landroidx/work/impl/WorkDatabase_Impl;") }) }, /lacks classes the app needs/],
    ["no zip", { apk: "no zip" }, /not a zip archive/],
    ["no password", { env: { PILL_FDROID_REPO_KEYSTORE_PASS: null } }, /PILL_FDROID_REPO_KEYSTORE_PASS is not set/],
    ["a wrong password", { env: { PILL_FDROID_REPO_KEYSTORE_PASS: "nope-nope" } }, /keytool cannot read pill-fdroid-repo/],
    ["one key for both", { apk: fossApk({ key: sha256("the repository's certificate") }) }, /they must be two keys/],
    ["a folder in use", { files: { "site/keep.txt": "mine" } }, /is not empty/],
    ["a URL that is no repository", { args: { "--repo-url": "http://fdroid.pill.dev/repo" } }, /--repo-url must be https/],
    ["a URL that climbs", { args: { "--repo-url": "https://fdroid.pill.dev/a/../repo" } }, /--repo-url must be https/],
    ["no APK", { args: { "--apk": null } }, /--apk, --repo-keystore and --out are needed/],
  ]) {
    const b = fdroidRepo(t, options);
    assert.equal(b.status, 1, `${what}\n${b.output}`);
    assert.match(b.output, why, what);
    assert.doesNotMatch(b.output, /Traceback|nope-nope/, what);
    assert.ok(!existsSync(join(b.out, "repo")), `${what}: no site is made`);
  }
  // Made-up APKs can go without the two checks that need a real build, but never to be published.
  const bare = { apk: fossApk({ dex: "Ldev/pill/app/Main;", files: { "lib/arm64-v8a/libpill.so": "0x1000" } }), flags: ["--skip-elf-check", "--skip-dex-check"] };
  assert.equal(fdroidRepo(t, bare).status, 0);
  assert.match(fdroidRepo(t, { ...bare, env: R2, flags: [...bare.flags, "--publish"] }).output, /--publish takes no --skip/);
});

test("the F-Droid repository is refused when the index is not the one asked for, or not signed as it must be", { skip: noPublisher }, (t) => {
  for (const [breaks, why] of [
    ["drops an APK", /the index has 0 versions, not the 1 given/],
    ["no author's email", /the index has authorEmail None, not 'support@pill\.dev'/],
    ["no icon", /the index has no icon for the app/],
    ["drops a language", /the index does not have the zh-CN summary as it is in short_description\.txt/],
    ["garbles a language", /the index does not have the zh-TW description as it is in full_description\.txt/],
    ["another index", /entry\.jar does not name this index-v2\.json/],
    ["another size", /entry\.jar does not name this index-v2\.json/],
    ["entry.jar: and more", /entry\.jar holds entry\.json, more\.json, not entry\.json alone/],
    ["entry.jar: another signer", /entry\.jar is not signed with pill-fdroid-repo/],
    ["entry.jar: not signed", /entry\.jar's signature does not verify \(jarsigner: 0\)/],
    ["entry.jar: a bad signature", /entry\.jar's signature does not verify \(jarsigner: 1\)/],
    ["index-v1.jar: another index", /index-v1\.jar and index-v1\.json differ/],
    ["a leaked password", /repo\/index-v1\.jar holds the value of PILL_FDROID_REPO_KEYSTORE_PASS/],
    ["an unknown file", /no rule for repo\/notes\.md/],
  ]) {
    const b = fdroidRepo(t, { breaks, env: R2, flags: ["--publish"] });
    assert.equal(b.status, 1, `${breaks}\n${b.output}`);
    assert.match(b.output, why, breaks);
    assert.doesNotMatch(b.output, /Traceback/, breaks);
    assert.ok(!b.output.includes(REPO_PASS), breaks);
    assert.deepEqual(b.log, [], `${breaks}: nothing reaches the bucket`);
  }
});

test("every language's store texts are laid out for F-Droid, with the icon and the changelogs in en-US", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-fdroid-locales-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const png = Buffer.from("89504e470d0a1a0a", "hex");
  const texts = (l) => ({ [`${l}/title.txt`]: "Pill\n", [`${l}/short_description.txt`]: `short ${l} 智能体\n`, [`${l}/full_description.txt`]: `full ${l}\n` });
  const store = { ...texts("en-US"), ...texts("zh-CN"), ...texts("zh-TW"), "en-US/changelogs/2.txt": "First\n", "en-US/changelogs/10001900.txt": "New\n" };
  writeFileSync(join(root, "app.apk"), "apk");
  writeFileSync(join(root, "web.png"), png);
  writeFileSync(join(root, "apks.tsv"), `${join(root, "app.apk")}\t10001900\t1.0.1\t${sha256("apk")}\t${APK_KEY}\n`);
  let runs = 0;
  /** `repo.py prepare` on a folder of these files (null: left out): what it said, and each file it laid out for the app. */
  const prepare = (files, under = "") => {
    const dir = join(root, String(++runs));
    for (const [rel, bytes] of Object.entries({ ...store, ...files })) {
      if (bytes === null) continue;
      mkdirSync(join(dir, "store", rel, ".."), { recursive: true });
      writeFileSync(join(dir, "store", rel), bytes);
    }
    writeFileSync(join(dir, "options.json"), JSON.stringify({ url: "https://fdroid.pill.dev/repo", keystore: "k", alias: "a", icon: join(root, "web.png"), fastlane: join(dir, "store", under), existing: "", recipe: join(MOBILE, "docs/dev.pill.app.yml") }));
    const r = spawnSync("python3", ["-I", join(MOBILE, "fdroid/repo.py"), "prepare", join(dir, "work"), join(root, "apks.tsv"), join(dir, "options.json")], { encoding: "utf8" });
    const app = join(dir, "work/metadata/dev.pill.app");
    const laid = r.status === 0 ? readdirSync(app, { recursive: true, withFileTypes: true }).filter((e) => e.isFile()).map((e) => join(e.parentPath, e.name).slice(app.length + 1)) : [];
    return { status: r.status, said: r.stdout + r.stderr, app, laid: laid.sort() };
  };

  const plain = prepare({ "README.md": "no language", ".DS_Store": "", ".cache/x": "" });
  assert.deepEqual([plain.status, plain.said], [0, ""]);
  // The others get no icon or changelog of their own: F-Droid falls back on en-US.
  assert.deepEqual(plain.laid, [...Object.keys(store), "en-US/images/icon.png"].sort());
  for (const [rel, bytes] of Object.entries(store)) assert.equal(readFileSync(join(plain.app, rel), "utf8"), bytes, rel);
  assert.deepEqual(readFileSync(join(plain.app, "en-US/images/icon.png")), png);

  // What a language does have is its own. A language may be named by a script or a number.
  const own = { ...texts("es-419"), ...texts("zh-Hant-HK"), "en-US/images/icon.png": "its icon", "zh-CN/changelogs/10001900.txt": "新\n", "zh-CN/images/phoneScreenshots/1.png": "zh" };
  const more = prepare({ ...own, "zh-TW/images/phoneScreenshots/1.PNG": "tw", "zh-CN/images/notes.txt": "x", "zh-CN/changelogs/default.txt": "x" });
  assert.equal(more.status, 0, more.said);
  const shot = (rel, bytes) => rel.replace(/\.png$/i, `.${sha256(bytes).slice(0, 16)}.png`);
  const laid = Object.keys({ ...store, ...own }).map((rel) => (rel.includes("Screenshots/") ? shot(rel, own[rel]) : rel));
  assert.deepEqual(more.laid, [...laid, shot("zh-TW/images/phoneScreenshots/1.PNG", "tw")].sort());
  assert.equal(readFileSync(join(more.app, "en-US/images/icon.png"), "utf8"), "its icon");

  // Another picture under a screenshot's name is another file, and they stay in the order of the names they had.
  const names = ["1.png", "1-wide.png", "10.png", "2.png", "a.b.jpg"];
  const shots = (bytes) => {
    const r = prepare(Object.fromEntries(names.map((n) => [`en-US/images/tenInchScreenshots/${n}`, bytes(n)])));
    assert.equal(r.status, 0, r.said);
    return r.laid.filter((f) => f.includes("Screenshots/")).map((f) => f.split("/").at(-1));
  };
  const before = shots((n) => n), after = shots((n) => `another ${n}`);
  for (const laid of [before, after]) assert.deepEqual(laid.map((f) => f.replace(/\.[0-9a-f]{16}(?=\.\w+$)/, "")), names.toSorted());
  assert.deepEqual(before.filter((f) => after.includes(f)), [], "no name is used again");
  assert.deepEqual(shots((n) => n), before, "the same picture keeps its name");

  // Only en-US's changelog is asked for, and a translated one does not stand in for it.
  const quiet = prepare({ "en-US/changelogs/10001900.txt": null, "zh-CN/changelogs/10001900.txt": "新\n" });
  assert.equal(quiet.status, 0);
  assert.match(quiet.said, /^warning: no en-US\/changelogs\/10001900\.txt/);

  for (const [what, files, why, under] of [
    ["one language's own folder", {}, /must be the folder that holds en-US and the other languages: .*en-US$/m, "en-US"],
    ["no en-US", { "en-US/title.txt": null, "en-US/short_description.txt": null, "en-US/full_description.txt": null, "en-US/changelogs/2.txt": null, "en-US/changelogs/10001900.txt": null }, /must be the folder that holds en-US/],
    ["a language by another name", texts("zh_CN"), /not named as a language is, as en-US: .*zh_CN$/m],
    ["a text missing", { "zh-TW/full_description.txt": null }, /no full_description\.txt in .*zh-TW$/m],
    ["an empty text", { "zh-CN/short_description.txt": "\n" }, /nothing in .*zh-CN\/short_description\.txt$/m],
    ["another encoding", { "zh-CN/title.txt": Buffer.from([0xd6, 0xd0]) }, /not UTF-8: .*zh-CN\/title\.txt$/m],
    ["a changelog in another encoding", { "zh-CN/changelogs/10001900.txt": Buffer.from([0xd6, 0xd0]) }, /not UTF-8: .*zh-CN\/changelogs\/10001900\.txt$/m],
  ]) {
    const r = prepare(files, under);
    assert.equal(r.status, 1, `${what}\n${r.said}`);
    assert.match(r.said, why, what);
    assert.doesNotMatch(r.said, /Traceback/, what);
  }
});

test("the F-Droid repository's icon is the en-US one of --fastlane-dir, else the web client's", { skip: noPublisher }, (t) => {
  const web = fdroidRepo(t);
  assert.equal(web.status, 0, web.output);
  assert.deepEqual(readFileSync(join(web.out, "icon.png")), readFileSync(join(MOBILE, "../client/app/public/icon-512.png")));
  const icon = Buffer.from("89504e470d0a1a0a00", "hex");
  const texts = Object.fromEntries(["en-US", "zh-CN"].flatMap((l) => ["title", "short_description", "full_description"].map((n) => [`store/${l}/${n}.txt`, "Pill\n"])));
  const own = fdroidRepo(t, { args: { "--fastlane-dir": "store" }, files: { ...texts, "store/en-US/images/icon.png": icon, "store/zh-CN/images/icon.png": "not this one" } });
  assert.equal(own.status, 0, own.output);
  assert.deepEqual(readFileSync(join(own.out, "icon.png")), icon);
});

test("a leaked secret is named by the first file that holds it, in the same order on every machine", (t) => {
  const site = mkdtempSync(join(tmpdir(), "pill-fdroid-secrets-"));
  t.after(() => rmSync(site, { recursive: true, force: true }));
  mkdirSync(join(site, "repo"));
  const secret = "a-made-up-password";
  // Made in the reverse of the order they must be read in: a folder lists its files in any order.
  for (const [name, text] of [
    ["z-first-created.json", secret],
    ["index-v1.json", `{"password":"${secret}"}`],
    ["a-last-created.jar", `PK ${secret}`],
    ["app.apk", secret],
    ["00-clean.json", "{}"],
  ]) writeFileSync(join(site, "repo", name), text);
  const secrets = () => spawnSync("python3", ["-I", join(MOBILE, "fdroid/repo.py"), "secrets", site, "PILL_TEST_SECRET"], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, PILL_TEST_SECRET: secret },
  });
  for (const name of ["a-last-created.jar", "index-v1.json", "z-first-created.json"]) {
    const r = secrets();
    assert.equal(r.status, 1, `${name}\n${r.stderr}`);
    // The whole of what it says, so never the secret itself.
    assert.equal(r.stdout + r.stderr, `repo/${name} holds the value of PILL_TEST_SECRET\n`);
    rmSync(join(site, "repo", name));
  }
  // An APK is not read: it was built before the secret was given.
  assert.deepEqual(readdirSync(join(site, "repo")).sort(), ["00-clean.json", "app.apk"]);
  const clean = secrets();
  assert.equal(clean.status, 0, clean.stderr);
  assert.equal(clean.stdout + clean.stderr, "");
});

// The one test that reads the signatures for real: with CI set it fails without a JDK, never passes by leaving it out. ci.yml
// installs one if there is none. pill-merge-train.mjs sets CI=1 too but installs none: where it verifies has to have keytool and
// jarsigner already.
test("both signed jars of the index are read by the JDK itself: their signature, their signer and its dates", { skip: !process.env.CI && (noPublisher || noJdk) }, (t) => {
  assert.ok(!noPublisher && !noJdk, `CI has to run this test: ${noPublisher || noJdk}`);
  const key = repoKey("repo");
  const other = { "other.p12": repoKey("other") };
  const good = fdroidRepo(t, { key, env: R2, flags: ["--publish"] });
  assert.equal(good.status, 0, good.output);
  for (const [what, options, why] of [
    ["index-v1.jar: not signed", { key }, /index-v1\.jar's signature does not verify \(jarsigner: 0\)/],
    ["index-v1.jar: another signer", { key, files: other }, /index-v1\.jar is not signed with pill-fdroid-repo/],
    ["index-v1.jar: another index", { key }, /index-v1\.jar and index-v1\.json differ/],
    ["entry.jar: not signed", { key }, /entry\.jar's signature does not verify \(jarsigner: 0\)/],
    ["entry.jar: another signer", { key, files: other }, /entry\.jar is not signed with pill-fdroid-repo/],
    // Java answers 4 for these three as well, with the same words about the path beside them.
    ["an expired certificate", { key: repoKey("old", ["-startdate", "-400d", "-validity", "30"]) }, /entry\.jar is signed with a certificate that has expired/],
    ["a certificate of tomorrow", { key: repoKey("new", ["-startdate", "+30d", "-validity", "400"]) }, /entry\.jar is signed with a certificate that .*is not valid yet/],
    ["a certificate of keytool's own 90 days", { key: repoKey("short", []) }, /entry\.jar is signed with a certificate that expires within six months: .*-validity 10000/],
  ]) {
    const b = fdroidRepo(t, { ...options, breaks: what, env: R2, flags: ["--publish"] });
    assert.equal(b.status, 1, `${what}\n${b.output}`);
    assert.match(b.output, why, what);
    assert.deepEqual(b.log, [], `${what}: nothing reaches the bucket`);
  }
});

test("the F-Droid repository is uploaded with entry.jar last, then read back, then the landing page", { skip: noPublisher }, (t) => {
  for (const missing of ["R2_ENDPOINT", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "PILL_FDROID_APK_SIGNING_SHA256"]) {
    const b = fdroidRepo(t, { env: { ...R2, [missing]: null }, flags: ["--publish"] });
    assert.equal(b.status, 1);
    assert.match(b.output, missing.startsWith("PILL") ? /--publish needs --expected-apk-sha256/ : new RegExp(`--publish needs .*${missing}`));
    assert.deepEqual(b.log, []);
  }
  const local = fdroidRepo(t, { env: R2, flags: ["--publish", "--local-fdroid"] });
  assert.equal(local.status, 1);
  assert.match(local.output, /--publish takes no --local-fdroid/);
  // Screenshots too, which fdroidserver publishes under the names it is given.
  const store = Object.fromEntries([...["title", "short_description", "full_description"].map((n) => [`store/en-US/${n}.txt`, "Pill\n"]), ["store/en-US/images/phoneScreenshots/1.png", "one"]]);
  const b = fdroidRepo(t, { env: R2, flags: ["--publish"], args: { "--fastlane-dir": "store" }, files: store });
  assert.equal(b.status, 0, b.output);
  assert.ok(b.puts.some(([path]) => path === `repo/dev.pill.app/en-US/phoneScreenshots/1.${sha256("one").slice(0, 16)}.png`), "a screenshot's name has its hash");
  const at = (path) => {
    const i = b.log.findIndex((l) => l.startsWith(`put ${path}\t`));
    assert.notEqual(i, -1, path);
    return i;
  };
  const entry = at("repo/entry.jar");
  const repoPuts = b.log.map((l, i) => [l, i]).filter(([l]) => l.startsWith("put repo/")).map(([, i]) => i);
  assert.equal(Math.max(...repoPuts), entry, "entry.jar is the last of the repository");
  assert.deepEqual(b.log.slice(entry + 1, entry + 3), ["get repo/entry.jar", "get repo/index-v2.json"], "read back at once");
  const landing = ["icon.png", "index.html", "repo-qr.svg", "robots.txt"];
  assert.deepEqual(b.log.slice(entry + 3).map((l) => l.slice(4).split("\t")[0]), landing);
  const index = ["repo/index-v2.json", "repo/index-v1.json", "repo/index-v1.jar", "repo/entry.json"];
  const assets = ["repo/dev.pill.app_10001900.apk", "repo/icons-640/dev.pill.app.10001900.png", "repo/dev.pill.app/en-US/featureGraphic.png"];
  assert.equal(Math.max(...index.map(at)), at("repo/entry.json"), "entry.json comes after the index it names");
  assert.ok(Math.max(...assets.map(at)) < Math.min(...index.map(at)), "what the index names is there before it");
  // Forever is for a name no other bytes will have.
  for (const [path, cache, type] of b.puts) {
    const forever = /\.apk$|\.10001900\.png$|_x{43}=\.png$|\/icon-[0-9a-f]{16}\.png$/.test(path);
    assert.equal(cache, path === "repo/entry.jar" ? "no-cache" : forever ? "public, max-age=31536000, immutable" : "public, max-age=300", path);
    assert.equal(type, { apk: "application/vnd.android.package-archive", png: "image/png", json: "application/json", jar: "application/java-archive", html: "text/html; charset=utf-8", svg: "image/svg+xml", txt: "text/plain; charset=utf-8" }[path.split(".").at(-1)], path);
  }
  const files = readdirSync(b.out, { recursive: true, withFileTypes: true }).filter((e) => e.isFile()).map((e) => join(e.parentPath, e.name).slice(b.out.length + 1));
  assert.deepEqual(b.puts.map(([path]) => path).sort(), files.sort(), "every file, once");
  for (const [breaks, why, last] of [
    ["a refused read", /could not read repo\/entry\.jar from fdroid-pill-dev; nothing uploaded/, "get repo/entry.jar"],
    ["a failed upload", /repo\/index-v2\.json was not uploaded/, "put repo/index-v2.json"],
    ["a corrupted upload", /repo\/entry\.jar in fdroid-pill-dev is not what was uploaded/, "get repo/entry.jar"],
  ]) {
    const broken = fdroidRepo(t, { breaks, env: R2, flags: ["--publish"] });
    assert.equal(broken.status, 1, breaks);
    assert.match(broken.output, why);
    assert.equal(broken.log.at(-1).split("\t")[0], last, `${breaks}: it stops there`);
  }
});

test("the live F-Droid repository keeps its key and its versions, and only moves forward", { skip: noPublisher }, (t) => {
  const first = fdroidRepo(t, { env: R2, flags: ["--publish"] });
  assert.equal(first.status, 0, first.output);
  const next = fossApk({ code: 10002900, name: "1.0.2" });
  const again = (options) => fdroidRepo(t, { root: first.root, apk: next, env: R2, flags: ["--publish"], ...options });
  for (const [what, options, why] of [
    ["the old version forgotten", { args: { "--out": "a" } }, /versions this one lacks[^\n]*\(10001900\)/],
    ["another repository key", { args: { "--out": "b", "--existing-repo": "site/repo", "--repo-keystore": "other.p12" }, files: { "other.p12": "another certificate" } }, /the live repository is signed with another key/],
    ["another address", { args: { "--out": "e", "--existing-repo": "site/repo", "--repo-url": "https://typo.example/repo" } }, /the live repository is https:\/\/fdroid\.pill\.dev\/repo, not https:\/\/typo\.example\/repo/],
    ["an index no newer", { args: { "--out": "c", "--existing-repo": "site/repo" }, breaks: "an old clock" }, /the live index is not older/],
  ]) {
    const b = again(options);
    assert.equal(b.status, 1, `${what}\n${b.output}`);
    assert.match(b.output, why, what);
    assert.deepEqual(b.puts, [], what);
  }
  const b = again({ args: { "--out": "d", "--existing-repo": "site/repo" } });
  assert.equal(b.status, 0, b.output);
  assert.deepEqual(readdirSync(join(b.out, "repo")).filter((f) => f.endsWith(".apk")).sort(), ["dev.pill.app_10001900.apk", "dev.pill.app_10002900.apk"]);
  assert.match(readFileSync(join(b.out, "index.html"), "utf8"), /href="repo\/dev\.pill\.app_10002900\.apk"/);
  // A bucket with an index and no entry.jar is not an empty one.
  rmSync(join(first.root, "bucket/repo/entry.jar"));
  const half = again({ args: { "--out": "f", "--existing-repo": "d/repo" } });
  assert.equal(half.status, 1, half.output);
  assert.match(half.output, /has an index-v2\.json and no entry\.jar; nothing uploaded/);
  assert.deepEqual(half.puts, []);
  // What is kept is checked as the new one is, and a version is one file for good.
  for (const [what, old, why] of [
    ["the same version, another file", fossApk({ code: 10002900, files: { "a.txt": "" } }), /version code 10002900 is already in the repository, as another file/],
    ["a later version", fossApk({ code: 10003900 }), /version code 10002900 is below 10003900/],
    ["another signer", fossApk({ key: "b2".repeat(32) }), /signed with another key/],
    ["not signed", fossApk({ signed: false }), /an APK of --existing-repo is not signed/],
  ]) {
    const r = fdroidRepo(t, { apk: next, files: { "old/any.apk": old }, args: { "--existing-repo": "old" } });
    assert.equal(r.status, 1, `${what}\n${r.output}`);
    assert.match(r.output, why, what);
  }
});

test("fdroidserver runs in a pinned container with no network, and only the release it expects", { skip: noPublisher }, (t) => {
  const script = read("scripts/publish-fdroid-repo.sh");
  assert.match(script, /^IMAGE="registry\.gitlab\.com\/fdroid\/fdroidserver:buildserver-trixie@sha256:[0-9a-f]{64}"$/m);
  assert.match(script, /docker run --rm --platform linux\/amd64 --network none /);
  assert.match(script, /--cap-drop ALL --security-opt no-new-privileges /);
  // A password is passed by the variable's name, never its value, which a process list would show.
  assert.match(script, /-e PILL_FDROID_REPO_KEYSTORE_PASS -e PILL_FDROID_REPO_KEY_PASS /);
  // A stalled download fails the run rather than hanging it.
  assert.match(script, /^ *curl .*--connect-timeout 30 --max-time 300 .*"\$FDROIDSERVER_URL"/m);
  const b = fdroidRepo(t, { breaks: "another fdroidserver" });
  assert.equal(b.status, 1);
  assert.match(b.output, /fdroidserver 2\.4\.6 is not the file expected \(SHA-256\)/);
  assert.ok(!existsSync(join(b.root, "docker.log")), "nothing of it is run");
});

test("the F-Droid landing page names this build, loads nothing from elsewhere, and keeps to Pill's look", { skip: noPublisher }, async (t) => {
  const apk = fossApk();
  const b = fdroidRepo(t, { apk });
  assert.equal(b.status, 0, b.output);
  const page = readFileSync(join(b.out, "index.html"), "utf8");
  const key = sha256("the repository's certificate").toUpperCase();
  assert.ok(page.includes(`href="fdroidrepos://fdroid.pill.dev/repo?fingerprint=${key}">Add to F-Droid</a>`));
  assert.match(page, /href="repo\/dev\.pill\.app_10001900\.apk">Download APK <small>1\.0\.1 · \d+\.\d MiB</);
  for (const text of [key, key.match(/.{4}/g).join(" "), sha256(apk), sha256(apk).match(/.{4}/g).join(" "), "1.0.1 (10001900)", "https://fdroid.pill.dev/repo", "No Google services, no push notifications."]) assert.ok(page.includes(text), text);
  assert.doesNotMatch(page, /__[A-Z]/, "every placeholder is filled in");
  // The code is the web client's own, of the same address as the button's.
  const { qrSvg } = await import("../../client/app/src/qr.ts");
  assert.equal(readFileSync(join(b.out, "repo-qr.svg"), "utf8"), `${qrSvg(`https://fdroid.pill.dev/repo?fingerprint=${key}`, { label: "Add https://fdroid.pill.dev/repo to F-Droid" })}\n`);
  // Nothing is fetched: what is not a link is in the page or beside it.
  assert.match(page, /http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self'; font-src data:;/);
  const script = /<script>([\s\S]*?)<\/script>/.exec(page)[1];
  assert.ok(page.includes(` script-src 'sha256-${createHash("sha256").update(script).digest("base64")}';`), "the policy runs the page's one script alone");
  assert.doesNotMatch(page, /<script[^>]+src=|<link[^>]+stylesheet|@import|<iframe|fetch\(|sendBeacon|XMLHttpRequest/);
  for (const [, url] of page.matchAll(/(?:src|srcset)="([^"]*)"|url\(([^)]{0,40})/g)) if (url) assert.doesNotMatch(url, /^(https?:)?\/\//, url);
  assert.deepEqual([...page.matchAll(/ href="(https:[^"]+)"/g)].map((m) => m[1]).sort(), ["https://f-droid.org/", "https://github.com/pill-tech/pill", "https://github.com/pill-tech/pill/blob/main/LICENSE", "https://pill.dev/", "https://pill.dev/discord", "https://pill.dev/privacy/"]);
  // HTML lets a <dl> hold <div>s, and each of those only <dt> and <dd>.
  const lists = [...page.matchAll(/<dl>([\s\S]*?)<\/dl>/g)].map((m) => m[1]);
  assert.equal(lists.length, 2);
  for (const list of lists) assert.equal(list.replace(/<div[^>]*><dt>[^<]*<\/dt><dd>(?:(?!<\/?d(?:iv|[dtl])\b)[\s\S])*<\/dd><\/div>/g, "").trim(), "");
  const css = read("fdroid/index.html.tmpl").split("<style>")[1].split("</style>")[0];
  assert.match(css, /prefers-color-scheme: dark/);
  for (const colour of ["#121311", "#F4F4F1", "#FF4019"]) assert.ok(css.includes(colour), colour);
  assert.equal(css.match(/var\(--signal\)/g).length, 1, "one use of Signal");
  assert.doesNotMatch(css, /box-shadow|border:\s*[1-9]/, "tones, not boxes");
});
