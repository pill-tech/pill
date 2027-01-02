// The web view that draws files and is never shown: the web side (`platform/native.ts`), iOS (`PillOffstage.swift`,
// `PillCore/Offstage.swift`), Android (`OffstageService.kt`, `OffstageDesk.kt`), the desktop's twin (`offstage.rs`) and the
// method table kept in step, and the two native views shut as they must be. Neither can be built here, so their sources are
// read; who has the view, and for how long, is each side's own unit tests'.
//
//   node --test scripts/offstage-contract.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (p) => readFileSync(join(MOBILE, p), "utf8");
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"\\])\/\/[^\n]*/g, "$1");
const JAVA = "android/app/src/main/java/dev/pill/app";
const SWIFT = code(read("ios/PillNativePlugin/PillNativePlugin.swift"));
const VIEW = code(read("ios/PillNativePlugin/PillOffstage.swift"));
const CORE = read("ios/PillCore/Sources/PillCore/Offstage.swift");
const KT = code(read(`${JAVA}/PillNativePlugin.kt`));
const SERVICE = code(read(`${JAVA}/OffstageService.kt`));
const DESK = read(`${JAVA}/OffstageDesk.kt`);
const MANIFEST = read("android/app/src/main/AndroidManifest.xml");
const DESKTOP = read("../desktop/src/offstage.rs");
const WEB = read("../client/app/src/platform/native.ts");
const STAGE = read("../client/app/src/deliverables/library/nativeStage.ts");

const ARGS = {
  offstageOpen: ["code", "as", "text", "side", "timeoutMs"],
  offstagePaint: ["sessionId", "across", "down", "x", "y", "w", "h", "timeoutMs"],
  offstageClose: [],
};
const WORDS = ["busy", "timeout", "died", "gone", "refused", "failed", "unavailable"];

test("the web, both apps, the contract and the table name the three methods", () => {
  const contract = JSON.parse(read("bridge-contract.json"));
  for (const [name, required_args] of Object.entries(ARGS)) {
    assert.match(WEB, new RegExp(`plugin\\.${name}!\\(req\\)`), name);
    assert.match(SWIFT, new RegExp(`CAPPluginMethod\\(name: "${name}", returnType: CAPPluginReturnPromise\\)`), name);
    assert.match(SWIFT, new RegExp(`@objc func ${name}\\(_ call: CAPPluginCall\\)`), name);
    assert.match(KT, new RegExp(`@PluginMethod\\s+fun ${name}\\(call: PluginCall\\)`), name);
    assert.match(read("README.md"), new RegExp(`^\\| \`${name}\` \\|`, "m"), name);
    assert.deepEqual(contract.methods[name], { platforms: ["ios", "android"], introduced_in: "1.0.7", fallback_safe: true, required_args }, name);
  }
});

test("every side refuses in the same few words, as the message the page reads", () => {
  for (const word of WORDS) {
    assert.match(CORE, new RegExp(`^ {4}case ${word}$`, "m"), word);
    assert.match(DESK, new RegExp(`^ {4}${word.toUpperCase()}\\("${word}"\\)[,;]$`, "m"), word);
    assert.match(DESKTOP, new RegExp(`=> "${word}"`), word);
    if (word !== "unavailable") assert.ok(STAGE.includes(`case "${word}":`), word);
  }
  assert.match(SWIFT, /call\.reject\(why\.rawValue, why\.rawValue\.uppercased\(\)\)/);
  assert.match(KT, /call\.reject\(told\.why\.word, told\.why\.name\)/);
});

test("the page sends Android no longer a file than Android takes", () => {
  assert.equal(WEB.match(/^const ANDROID_TEXT_MOST = (.*);$/m)?.[1], "8 << 20");
  assert.equal(DESK.match(/^ +const val TEXT_MOST = (.*)$/m)?.[1], "8 shl 20");
  assert.ok(WEB.includes('...(on === "android" ? { textMost: ANDROID_TEXT_MOST } : {})'), "and only Android has the bound");
  assert.match(DESK, /req\.text\.length <= TEXT_MOST/, "in characters, as the page counts them");
  assert.match(read("README.md"), new RegExp(`on Android ${(8 << 20).toLocaleString("en").replaceAll(",", " ")} characters`));
});

test("the page each view loads is the desktop's, but for Android's own way out", () => {
  const between = (src, from, to) => src.slice(src.indexOf(from), src.indexOf(to, src.indexOf(from)) + to.length);
  const lines = (src) => between(src, "<!doctype html>", "</script></body></html>").split("\n").map((l) => l.trim()).filter(Boolean);
  const desktop = lines(DESKTOP);
  assert.ok(desktop.length > 8);
  const swift = lines(CORE).join("\n").replace(/document\.currentScript\.remove\(\);\n"""\nprivate static let tail = """\n/, "document.currentScript.remove();__CODE__\n");
  assert.deepEqual(swift.split("\n"), desktop);
  // Android's page puts away its way out, and the calls between browsers (on iOS a script before every page does).
  const away = ["delete window.$WAY_OUT;", CORE.match(/noCalls = "(.*)"/)[1]];
  assert.ok(away.every((l) => lines(DESK).includes(l)));
  const android = lines(DESK).filter((l) => !away.includes(l)).map((l) => l.replace("window.$WAY_OUT;", "window.webkit.messageHandlers.pillOffstage;").replace("say: (said) => to.say(String(said))", "say: (said) => post(String(said))"));
  assert.deepEqual(android, desktop.filter((l) => !l.startsWith("const post = ")));
});

test("iOS: a view of its own that loads nothing, keeps nothing, and has nothing of Capacitor's", () => {
  for (const has of [
    "if let pool { config.processPool = pool }",
    "store = WKWebsiteDataStore.nonPersistent()",
    ".websiteDataStore = store",
    'ProxyConfiguration(socksv5Proxy: .hostPort(host: "127.0.0.1", port: 1))',
    "nowhere.allowFailover = false",
    "store.proxyConfigurations = [nowhere]",
    "WKUserScript(source: OffstageShut.noCalls, injectionTime: .atDocumentStart, forMainFrameOnly: false)",
    ".javaScriptCanOpenWindowsAutomatically = false",
    ".inactiveSchedulingPolicy = .none",
    "message.frameInfo.isMainFrame",
    "removeScriptMessageHandler(forName:",
  ]) assert.ok(VIEW.includes(has), has);
  assert.doesNotMatch(VIEW, /import Capacitor|\bbridge\b|CAPPlugin|uiDelegate|isInspectable = true|"_/);
  assert.equal(VIEW.match(/\.add\(self, name:/g).length, 1, "one way out");
  // A file is stopped at its time, not when it suits the system.
  assert.match(VIEW, /makeTimerSource\(flags: \.strict, queue: \.main\)[\s\S]*?leeway: \.nanoseconds\(0\)\)/);
  assert.doesNotMatch(VIEW, /asyncAfter/);
  // Nothing is loaded before the rules are there.
  assert.ok(VIEW.indexOf(".add(rules)") > 0 && VIEW.indexOf(".add(rules)") < VIEW.indexOf("loadHTMLString(page, baseURL: nil)"));
  assert.doesNotMatch(SWIFT, /OffstageView/, "the plugin itself makes none");
  // To make a pool holds up the app for half a second: it has the page's, and nothing else of the page's.
  assert.doesNotMatch(VIEW + SWIFT, /WKProcessPool\(\)/);
  assert.match(SWIFT, /PillOffstage\(pool: \{ \[weak self\] in self\?\.bridge\?\.webView\?\.configuration\.processPool \}\)/);
  // Asked on the bridge's thread and told of a page's leaving on the main one: there before either, not made by whichever is first.
  assert.match(SWIFT, /private var offstage: PillOffstage!/);
  assert.match(SWIFT, /override public func load\(\) \{\s+offstage = PillOffstage\(/);
  assert.match(VIEW, /init\(pool: [^{]*\{\s+self\.pool = pool\s+desk = OffstageDesk\(stage: self\)\s+\}/);
  assert.doesNotMatch(SWIFT + VIEW, /lazy var (offstage|desk)\b/);
  // Whose turn it is is taken as the command comes, before it is looked over on a thread of its own.
  assert.match(VIEW, /let turn = desk\.turn\s+queue\.async \{[\s\S]*?desk\.ask\(ask, turn: turn, tell\)/);
});

test("Android: a view of its own in a process of its own, shut", () => {
  const [service] = MANIFEST.match(/<service\s+android:name="\.OffstageService"[^>]*>/) ?? [];
  assert.match(service, /android:process=":offstage"/);
  assert.match(service, /android:exported="false"/);
  // Android 11 and on gives that process no socket of the internet; it installs no app that runs in one the list has not got.
  const listed = MANIFEST.match(/<processes>([\s\S]*?)<\/processes>/)?.[1].replace(/\s+/g, " ").trim();
  assert.equal(listed, '<process android:process="${applicationId}" /> <process android:process=":offstage"> <deny-permission android:name="android.permission.INTERNET" /> </process>');
  assert.equal(MANIFEST.replace(/<processes>[\s\S]*?<\/processes>/, "").match(/android:process=/g).length, 1, "nothing else is in it");
  for (const has of [
    "allowFileAccess = false",
    "allowContentAccess = false",
    "databaseEnabled = false",
    "domStorageEnabled = false",
    "javaScriptCanOpenWindowsAutomatically = false",
    "blockNetworkLoads = true",
    "blockNetworkImage = true",
    "cacheMode = WebSettings.LOAD_NO_CACHE",
    "shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = true",
    '403, "Forbidden"',
  ]) assert.ok(SERVICE.includes(has), has);
  assert.equal(SERVICE.match(/addJavascriptInterface\(/g).length, 1, "one way out");
  assert.equal(SERVICE.match(/@JavascriptInterface/g).length, 1);
  assert.doesNotMatch(SERVICE, /com\.getcapacitor|setWebContentsDebuggingEnabled/);
  // Before the first web view of the process, and no web view is made outside the service.
  const [app, view] = SERVICE.split("class OffstageService : Service()");
  assert.ok(view.indexOf('setDataDirectorySuffix("offstage")') > 0 && view.indexOf('setDataDirectorySuffix("offstage")') < view.indexOf("return WebView(this)"));
  assert.doesNotMatch(app, /\bWebView\(/);
  assert.match(app, /unbind\(\)\s+endProcess\(\)/);
  // What a view that has ended still says is not waited for with its pipe open, and a system with no such service stops nothing.
  assert.match(app, /@Volatile private var ended = false/);
  assert.match(app, /if \(ended\) drop\(pipe\)\s+else back\.execute \{ if \(ended\) drop\(pipe\) else /);
  assert.ok(app.includes("running?.runningAppProcesses.orEmpty()"));
  assert.match(read("android/app/proguard-rules.pro"), /^-keep class dev\.pill\.app\.OffstageService \{ public <init>\(\); \}$/m);
});

test("the view goes with the page that asked and as the app goes to the back, and nothing of a file is logged", () => {
  assert.equal(SWIFT.match(/offstage\??\.left\(\)/g).length, 3);
  assert.equal(KT.match(/^ +offstageLeft\(\)$/gm).length, 4);
  for (const [what, src] of [["iOS", VIEW], ["its core", code(CORE)], ["Android", SERVICE], ["its desk", code(DESK)]]) assert.doesNotMatch(src, /\b(print|NSLog|os_log|Log\.[a-z]|Logger|println|printStackTrace|URLSession\.shared|HttpURLConnection)\b/, what);
});
