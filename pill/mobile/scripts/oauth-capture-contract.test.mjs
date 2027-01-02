// A sign-in's return caught on the phone (wiki architecture/zero-paste-oauth-capture, Wave 2), kept in step across iOS,
// Android and the desktop (`desktop/src/oauth_capture.rs`, the reference), read from the files:
//
//   - The three `PillNative` methods and the `oauthCapture` event exist on both platforms, and the README lists them.
//   - The listener is bound to 127.0.0.1 alone, never advertised, and the app asks for nothing more for it: no new local
//     network reason, no Bonjour service, no arbitrary loads.
//   - `state` is compared in constant time; the first return taken closes the listener before it is answered.
//   - The page the browser is left on is the desktop's, letter for letter, with its headers and limits, and its policy
//     lets it have that one style and run that one script (the code and the state off its address), by their SHA-256.
//   - The bridge stays the main frame's alone, and nothing here is logged.
//
//   node --test scripts/oauth-capture-contract.test.mjs      (in pill/mobile)

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { kotlinCode } from "./kotlin-source.mjs";
import { swiftCode } from "./swift-source.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (rel) => readFileSync(resolve(MOBILE, rel), "utf8");
const KOTLIN = "android/app/src/main/java/dev/pill/app";
const swift = read("ios/PillCore/Sources/PillCore/OauthCapture.swift");
const swiftPlugin = read("ios/PillNativePlugin/PillNativePlugin.swift");
const kotlin = read(`${KOTLIN}/OauthCapture.kt`);
const kotlinPlugin = read(`${KOTLIN}/PillNativePlugin.kt`);
const kotlinTab = read(`${KOTLIN}/SignInTab.kt`);
const KOTLIN_SOURCES = new Set([kotlin, kotlinPlugin, kotlinTab]);
const rust = read("../desktop/src/oauth_capture.rs").split("#[cfg(test)]\nmod tests")[0];
const README = read("README.md");
const manifest = read("android/app/src/main/AndroidManifest.xml");

/** As `assert.match`, without printing a whole source file when it fails. */
const match = (src, re, what) => assert.ok(re.test(src), `${what ?? "expected"}: ${re}`);
const noMatch = (src, re, what) => assert.ok(!re.test(src), `${what ?? "unexpected"}: ${re}`);
/** A function's code from its name to the next declaration at the same indent, comments and strings blanked. */
function body(src, name) {
  const code = (KOTLIN_SOURCES.has(src) ? kotlinCode : swiftCode)(src);
  const at = code.search(new RegExp(`\\bfunc?t?i?o?n? ${name}\\b|\\bfun ${name}\\b`));
  assert.notEqual(at, -1, `${name} is there`);
  const indent = /[^\n]*$/.exec(code.slice(0, at))[0].match(/^ */)[0];
  const end = code.indexOf(`\n${indent}}\n`, at);
  return code.slice(at, end === -1 ? undefined : end);
}

test("both plugins offer the methods and the event, and the README says them", () => {
  for (const m of ["oauthCaptureStart", "oauthCaptureCancel", "oauthAuthSessionStart", "oauthLinkReady"]) {
    match(swiftPlugin, new RegExp(`CAPPluginMethod\\(name: "${m}", returnType: CAPPluginReturnPromise\\)`), `iOS registers ${m}`);
    match(swiftPlugin, new RegExp(`@objc func ${m}\\(_ call: CAPPluginCall\\)`), `iOS implements ${m}`);
    match(kotlinPlugin, new RegExp(`@PluginMethod\\s+fun ${m}\\(call: PluginCall\\)`), `Android implements ${m}`);
    match(README, new RegExp(`^\\| \`${m}\` \\|`, "m"), `README lists ${m}`);
  }
  for (const [side, src] of [["iOS", swiftPlugin], ["Android", kotlinPlugin]]) {
    match(src, /notifyListeners\("oauthCapture"/, `${side} tells how it ended`);
    for (const word of ["listening", "port_in_use", "error", "caught", "cancelled"]) match(src, new RegExp(`"${word}"`), `${side} says ${word}`);
    for (const arg of ["host", "port", "path", "state", "ttl_ms", "authorize_url", "callback_scheme", "callback_url"]) match(src, new RegExp(`"${arg}"`), `${side} reads ${arg}`);
  }
  match(README, /`oauthCapture` `\{ id, kind, query\?, detail\? \}`/);
  match(swift, /case caught, timeout, cancelled, error\b/);
  for (const word of ["caught", "timeout", "cancelled", "error"]) match(kotlin, new RegExp(`\\("${word}"\\)`), `Android's ${word}`);
});

test("the listener is bound to 127.0.0.1 alone, and never advertised", () => {
  const ios = swiftCode(swift);
  assert.equal(ios.match(/\bNWListener\(/g)?.length, 1, "one listener");
  assert.equal(ios.match(/requiredLocalEndpoint\s*=/g)?.length, 1);
  match(ios, /params\.requiredLocalEndpoint = \.hostPort\(host: \.ipv4\(\.loopback\), port:/);
  match(ios, /guard let engine, Self\.isLoopback\(connection\.endpoint\) else \{ return connection\.cancel\(\) \}/, "each peer checked");
  // With it, iOS 27 drops every loopback connection unheard (found on a simulator; macOS lets them through).
  noMatch(ios, /acceptLocalOnly/);
  noMatch(ios, /\.service\b|NWListener\.Service|NetService|includePeerToPeer = true|\.any\)\)|IPv4Address\.any|IPv6Address\.any/);
  const android = kotlinCode(kotlin);
  assert.equal(android.match(/\bServerSocket\(/g)?.length, 1, "one listener");
  match(kotlin, /val server = ServerSocket\(\)\n[\s\S]{0,300}?server\.bind\(InetSocketAddress\(InetAddress\.getByName\("127\.0\.0\.1"\), ask\.port\)/);
  assert.equal(android.match(/\.bind\(/g)?.length, 1);
  for (const [side, src] of [["iOS", swift], ["Android", kotlin]]) noMatch(src, /0\.0\.0\.0|"::"|INADDR_ANY|getLocalHost|anyLocal/i, side);
});

test("the app asks for nothing more: no new local network reason, Bonjour service or arbitrary loads", () => {
  const plist = read("ios/App/App/Info.plist");
  // The one reason there was before: a Hub on the same Wi-Fi. The loopback needs none (Apple TN3179).
  const reasons = [...plist.matchAll(/<key>NSLocalNetworkUsageDescription<\/key>\s*<string>([^<]*)<\/string>/g)].map((m) => m[1]);
  assert.deepEqual(reasons, ["Pill uses the local network to connect directly to your Hub on the same Wi-Fi."]);
  for (const src of [plist, read("ios/App/App/PrivacyInfo.xcprivacy")]) noMatch(src, /NSAllowsArbitraryLoads|NSBonjourServices/);
  noMatch(read("ios/App/App/PrivacyInfo.xcprivacy"), /LocalNetwork/);
  noMatch(manifest, /ACCESS_LOCAL_NETWORK|NEARBY_WIFI|FOREGROUND_SERVICE"\s*\/>|QUERY_ALL_PACKAGES/);
  // Custom Tabs are found by their service alone.
  match(manifest, /<queries>\s*<intent>\s*<action android:name="android\.support\.customtabs\.action\.CustomTabsService" \/>\s*<\/intent>[\s\S]*<\/queries>/);
});

test("state is compared in constant time, and nothing compares it otherwise", () => {
  match(body(swift, "isReturn"), /MediaProxyToken\.matches\(given, expected:/);
  match(body(read("ios/PillCore/Sources/PillCore/LoopbackMediaProxy.swift"), "matches"), /for i in 0\.\.<expected\.count \{\s*diff \|=/);
  match(body(kotlin, "isReturn"), /MessageDigest\.isEqual\(state\./);
  match(rust, /ct_eq\(expected\.state\.as_bytes\(\)\)/);
  for (const [side, src] of [["iOS", swiftCode(swift)], ["Android", kotlinCode(kotlin)]]) noMatch(src, /(ask|expected)\.state\s*[!=]=|[!=]=\s*(ask|expected)\.state\b/, side);
  // A link back is held to the same check on both.
  match(body(swift, "returned"), /OauthQuery\.isReturn\(query, state: state\)/);
  match(body(kotlin, "returned"), /OauthCapture\.isReturn\(it, state\)/);
});

test("the first return closes the listener before it is answered, is told after, and neither with its page gone", () => {
  const take = body(swift, "take");
  const order = [/stop\(\)/, /taken\?\(\)/, /guard hasPage\(\) else \{ return answer\(conn, OauthHTTP\.refusal\(400\)\) \}/, /if hasPage\(\) \{ answered\?\(query\) \}/, /answer\(conn, OauthHTTP\.completionPage\(query\)\)/].map((re) => take.search(re));
  assert.ok(order.every((at, i) => at !== -1 && (i === 0 || at > order[i - 1])), `iOS: ${order}`);
  match(swiftCode(swift), /onTaken = \{[\s\S]{0,300}?if self\.current === capture \{ self\.current = nil \}\s*self\.letGo\(capture\)/);
  const conn = body(kotlin, "connection");
  const steps = [/take\(capture\.id\)/, /letGo\(taken\)/, /if \(!hasPage\(taken\)\) return answer\(socket, refusal\(400, said\)\)/, /write\(completion\(query, said\)\)/, /flush\(\)/, /if \(hasPage\(taken\)\) tell\(Event\(/].map((re) => conn.search(re));
  assert.ok(steps.every((at, i) => at !== -1 && (i === 0 || at > steps[i - 1])), `Android: ${steps}`);
});

test("the page the browser is left on is the desktop's, with its headers and limits", () => {
  const style = /const PAGE_STYLE: &str = "([\s\S]*?)";/.exec(rust)[1].replace(/\\\n\s*/g, "");
  const wordmark = /const WORDMARK: &str = r##"([\s\S]*?)"##;/.exec(rust)[1];
  assert.ok(style.length > 500 && wordmark.startsWith("<svg "));
  assert.ok(swift.includes(`static let pageStyle = "${style}"`), "iOS: the style");
  assert.ok(swift.includes(`static let wordmark = ##"${wordmark}"##`), "iOS: the wordmark");
  assert.ok(kotlin.includes(`const val PAGE_STYLE = "${style}"`), "Android: the style");
  assert.ok(kotlin.includes(`const val WORDMARK = """${wordmark}"""`), "Android: the wordmark");
  const words = [...rust.matchAll(/\("(Sign-in \w+)", "(You can close[^"]*)"\)/g)].map((m) => [m[1], m[2]]);
  // One may be said in two places (a return that failed, and one refused), in the same words.
  assert.deepEqual([...new Set(words.map((w) => w.join(": ")))].map((w) => w.split(":")[0]).sort(), ["Sign-in cancelled", "Sign-in failed", "Sign-in received"]);
  for (const [title, line] of words) {
    assert.ok(swift.includes(`("${title}", "${line}")`) || swift.includes(`(title: "${title}", line: "${line}")`), `iOS: ${title}`);
    assert.ok(kotlin.includes(`"${title}" to "${line}"`), `Android: ${title}`);
  }
  // The policy pins the style and the script by their hashes: either changed without its own is one the browser drops.
  const sha256 = (text) => createHash("sha256").update(text, "utf8").digest("base64");
  const one = (src, re, what) => {
    const found = [...src.matchAll(new RegExp(re, "g"))].map((m) => m[1]);
    assert.equal(found.length, 1, what);
    return found[0];
  };
  const STYLE = "+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc=";
  const SCRIPT = "JVgBvf/txvxtn0ROWp9MAGvuA9VtP+9LSYJmGJ9Xkqk=";
  const SCRUB = 'try{history.replaceState(null,"",location.pathname.replace(/^\\/+/,"/"))}catch(e){}';
  assert.equal(sha256(style), STYLE, "desktop: the style is the one pinned");
  assert.equal(one(rust, /const PAGE_STYLE_SHA256: &str = "([^"]+)";/, "desktop: the style's pin"), STYLE);
  assert.equal(sha256(one(swift, /static let pageStyle = "([^"]*)"/, "iOS: the style")), one(swift, /static let pageStyleSha256 = "([^"]+)"/, "iOS: its pin"));
  assert.equal(sha256(one(kotlin, /const val PAGE_STYLE = "([^"]*)"/, "Android: the style")), one(kotlin, /const val PAGE_STYLE_SHA256 = "([^"]+)"/, "Android: its pin"));
  for (const [side, script, pin] of [
    ["iOS", one(swift, /static let scrubUrlScript = #"(.*?)"#\n/, "iOS: the script"), one(swift, /static let scrubUrlScriptSha256 = "([^"]+)"/, "iOS: its pin")],
    ["Android", one(kotlin, /const val SCRUB_URL_SCRIPT = """(.*?)"""\n/, "Android: the script"), one(kotlin, /const val SCRUB_URL_SCRIPT_SHA256 = "([^"]+)"/, "Android: its pin")],
  ]) {
    assert.equal(script, SCRUB, `${side}: the script`);
    assert.deepEqual([sha256(script), pin], [SCRIPT, SCRIPT], `${side}: the script is the one pinned`);
  }
  // Each side's own words for the header, its pins put in, are what goes out: the same policy, letter for letter.
  const policy = (src, ...names) => names.reduce((csp, [name, pin]) => csp.replace(name, () => pin), one(src, /(Content-Security-Policy: .*?)\\r\\n/, "one policy"));
  const csp = `Content-Security-Policy: default-src 'none'; script-src 'sha256-${SCRIPT}'; style-src 'sha256-${STYLE}'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`;
  assert.equal(policy(swift, ["\\(pageStyleSha256)", STYLE], ["\\(scrubUrlScriptSha256)", SCRIPT]), csp, "iOS: the policy");
  assert.equal(policy(kotlin, ["$PAGE_STYLE_SHA256", STYLE], ["$SCRUB_URL_SCRIPT_SHA256", SCRIPT]), csp, "Android: the policy");
  assert.equal(JSON.parse(one(rust, /const SCRUB_URL_SCRIPT: &str = ("(?:[^"\\]|\\.)*");/, "desktop: the script")), SCRUB);
  assert.equal(one(rust, /const SCRUB_URL_SCRIPT_SHA256: &str = "([^"]+)";/, "desktop: the script's pin"), SCRIPT);
  assert.equal(policy(rust, ["{PAGE_STYLE_SHA256}", STYLE], ["{SCRUB_URL_SCRIPT_SHA256}", SCRIPT]), csp, "desktop: the policy");
  for (const [side, src] of [["desktop", rust], ["iOS", swift], ["Android", kotlin]]) noMatch(src, /unsafe-inline/, side);
  for (const [side, src] of [["iOS", swift], ["Android", kotlin]]) {
    for (const header of ["Cache-Control: no-store", "Referrer-Policy: no-referrer", "X-Content-Type-Options: nosniff", "Permissions-Policy: camera=(), geolocation=(), microphone=()", "Allow: GET"]) assert.ok(src.includes(header), `${side}: ${header}`);
    noMatch(src, /Signed in\b/, `${side} never says it is signed in`);
    // 8 KiB of query, 32 KiB of head, 64 connections, a 512-byte path, a 1024-byte state.
    for (const limit of [/= 8 \* 1024/, /= 32 \* 1024/, /MAX_?CONNECTIONS = 64/i, /MAX_?PATH = 512/i, /MAX_?STATE = 1024/i]) match(src, limit, side);
  }
  // The whole page, the same on both: nothing of one platform's own (no button, no redirect a browser would follow unseen).
  const page = "<main>W<h1>T</h1><p>L</p></main><script>S</script></body></html>";
  const drawn = (w, t, l, x) => page.replace("W", () => w).replace("T", () => t).replace("L", () => l).replace("S", () => x);
  assert.ok(swift.includes(drawn("\\(wordmark)", "\\(said.title)", "\\(said.line)", "\\(scrubUrlScript)")), "iOS: the body");
  assert.ok(kotlin.includes(drawn("$WORDMARK", "$title", "$line", "$SCRUB_URL_SCRIPT")), "Android: the body");
  assert.ok(rust.includes(drawn("{WORDMARK}", "{title}", "{line}", "{SCRUB_URL_SCRIPT}")), "desktop: the body");
  assert.ok(kotlin.includes("<style>$PAGE_STYLE</style>") && swift.includes("<style>\\(pageStyle)</style>"), "no style of its own");
  for (const [side, src] of [["iOS", swift], ["Android", kotlin]]) {
    assert.equal(src.match(/<script/g).length, 1, `${side}: no script of its own`);
    assert.equal(src.match(/"Sign-in failed"/g).length, 1, `${side}: a refusal's page and a failed return's are one`);
  }
  // Refused, a browser is left on that page too; what is no GET gets a bare status.
  match(swift, /static func refusal\(_ status: Int\) -> Data \{\s*if status == 405 \{ return response\(status, type: "text\/plain", extra: "Allow: GET\\r\\n", body: reason\(status\)\) \}\s*return response\(status, type: "text\/html", body: page\(failed\)\)\s*\}/, "iOS: a refusal");
  match(kotlin, /fun refusal\(status: Int, words: PageWords = PageWords\.ENGLISH\): ByteArray =\s*if \(status == 405\) response\(status, "text\/plain", "Allow: GET\\r\\n", reason\(status\)\) else response\(status, "text\/html", "", page\(words\.failed, words\.lang\)\)/, "Android: a refusal");
  match(body(kotlin, "completion"), /return response\(\s*200,/);
  for (const src of [kotlinCode(kotlin), swiftCode(swift)]) noMatch(src, /\b30[1-8]\b/);
  for (const src of [swift, kotlin]) noMatch(src, /Location:|Refresh:|Open Pill/);
});

test("a sign-in's links stay native: never the page's, on either side", () => {
  for (const src of [swift, kotlin]) for (const link of ["pill://oauth-callback", "pill://oauth-done"]) assert.ok(src.includes(`"${link}"`), link);
  match(swiftCode(swiftPlugin), /if OauthLink\.isReturn\(text\) \{ return DispatchQueue\.main\.async \{ self\.signInLinkCame\(text, url\) \} \}\s*DispatchQueue\.main\.async \{ PillLinks\.shared\.open\(text\) \}/);
  match(kotlinCode(kotlinPlugin), /if \(OauthLink\.isReturn\(url\)\) return signInReturned\(url\)[\s\S]*?notifyListeners\(/);
  match(kotlinPlugin, /launchUrl = linkFrom\(launch\)\?\.takeUnless \{ OauthLink\.isReturn\(it\) \}/);
  match(manifest, /<data android:scheme="pill" \/>/);
});

test("the app's own page's link is one address, on both sides and in the files that give it, and neither app asks for it yet", () => {
  const page = "https://app.pill.link/oauth/callback";
  match(swift, /appHost = "app\.pill\.link"\n\s*public static let appPath = "\/oauth\/callback"/);
  match(kotlin, /APP_ORIGIN = "https:\/\/app\.pill\.link"\n\s*private const val APP_PATH = "\/oauth\/callback"/);
  assert.ok(read("../client/app/src/platform/native.ts").includes(`const OAUTH_LINK = "${page}";`));
  // Not until a stable release has the two files below live at app.pill.link: an iPhone keeps a missing one for days, and
  // Android 11 and older then verify no link at all, pill.link's with it. itm_01MAVNBR8JZCPH9V8K64T8JY6Z turns it on:
  // `applinks:` and `webcredentials:app.pill.link`, `oauthLinkReady` from iOS 17.4, and Android's own verified filter.
  const domains = [...read("ios/App/App/App.entitlements").matchAll(/<string>((?:applinks|webcredentials):[^<]*)<\/string>/g)].map((m) => m[1]);
  assert.deepEqual(domains, ["applinks:pill.link"]);
  match(read("ios/PillNativePlugin/PillNativePlugin.swift"), /@objc func oauthLinkReady\(_ call: CAPPluginCall\) \{\s*call\.resolve\(\["ready": false\]\)\s*\}/, "iOS offers it to no sign-in");
  match(body(kotlinPlugin, "oauthLinkReady"), /opens == context\.packageName/, "Android only once the system gives it the link");
  // What takes it stays, for then.
  match(swiftCode(swiftPlugin), /callback: \.https\(host: OauthLink\.appHost, path: OauthLink\.appPath\)/);
  // iOS says "cancelled" of a page it never showed, too: told apart by the reason it gives.
  match(swiftCode(swiftPlugin), /else if OauthLink\.isClosed\(error as NSError\?, domain: ASWebAuthenticationSessionError\.errorDomain, cancelled: ASWebAuthenticationSessionError\.Code\.canceledLogin\.rawValue\)/);
  const filters = [...manifest.matchAll(/<intent-filter android:autoVerify="true">([\s\S]*?)<\/intent-filter>/g)].map((m) => [...m[1].matchAll(/<data android:(\w+)="([^"]*)"/g)].map((d) => `${d[1]}=${d[2]}`));
  assert.deepEqual(filters, [["scheme=https", "host=pill.link", "pathPrefix=/pair"]]);
  noMatch(manifest, /android:host="app\.pill\.link"/, "in no other filter either");
  // What the page's own host will say of it: the same app and address, and nothing more.
  const apple = JSON.parse(read("../client/app/public/.well-known/apple-app-site-association"));
  assert.deepEqual(apple.applinks.details.map((d) => [d.appIDs, d.components.map((c) => c["/"])]), [[["3GZZD2DPDP.dev.pill.app"], ["/oauth/callback"]]]);
  assert.deepEqual(apple.webcredentials.apps, ["3GZZD2DPDP.dev.pill.app"]);
  const android = JSON.parse(read("../client/app/public/.well-known/assetlinks.json"));
  assert.deepEqual(android.map((a) => a.target.package_name), ["dev.pill.app"]);
  // A return no sign-in here waits for was begun in the browser: given back to it, by name on Android, and once.
  match(body(swiftPlugin, "signInLinkCame"), /if authLink\?\(text\) == true \{ return \}\s*guard OauthLink\.browsers\(text\) != nil, linkGivenBack != text else \{ return \}\s*linkGivenBack = text\s*UIApplication\.shared\.open\(url\)/);
  match(body(kotlinPlugin, "giveBack"), /if \(link == linkGivenBack\) return[\s\S]*\.setPackage\(browser\)/);
  // Only to a browser: the app Android says it came from is whatever that app says it is.
  match(body(kotlinPlugin, "giveBack"), /for \(browser in OauthLink\.handBackTo\(from, default, browsers, context\.packageName\)\)/);
  match(body(kotlinPlugin, "browsersHere"), /fromParts\([\s\S]*CATEGORY_BROWSABLE[\s\S]*queryIntentActivities\(anyPage, PackageManager\.MATCH_ALL\)/);
  match(manifest, /<queries>[\s\S]*<action android:name="android\.intent\.action\.VIEW" \/>\s*<category android:name="android\.intent\.category\.BROWSABLE" \/>\s*<data android:scheme="https" \/>[\s\S]*<\/queries>/, "it may ask which apps are browsers");
});

test("the sign-in page opens in the system's browser, and iOS keeps listening through an app switch", () => {
  const ios = swiftCode(swiftPlugin);
  match(ios, /SFSafariViewController\(url: page\)/);
  match(ios, /prefersEphemeralWebBrowserSession = false/);
  match(ios, /beginBackgroundTask\(/);
  match(body(swiftPlugin, "enteringForeground"), /oauthCapture\.enteringForeground\(\)/);
  match(body(swiftPlugin, "safariViewControllerDidFinish"), /oauthCapture\.end\(/);
  match(kotlinCode(kotlinPlugin), /CustomTabsIntent\.Builder\(session\)/);
  // A reload ends a sign-in, an iframe's load does not (`isLoading` is on for both).
  match(ios, /webView\.navigationDelegate = watch/);
  match(body(swiftPlugin, "webView"), /onStart\(\)\s*forward\?\.webView\?\(webView, didStartProvisionalNavigation: navigation\)/);
  noMatch(ios, /\.isLoading\b/);
  for (const src of [ios, kotlinCode(kotlinPlugin), kotlinCode(kotlin)]) noMatch(src, /\bUIWebView\b|WKWebView\(|\bWebView\(context/, "never a web view of the app's own");
});

test("the browser keeps Pill alive behind a sign-in's tab, through a service that does nothing", () => {
  match(kotlinTab, /KEEP_ALIVE = "android\.support\.customtabs\.extra\.KEEP_ALIVE"/);
  match(kotlinCode(kotlinPlugin), /SignInKeepAliveService\.keepAlive\(context, tab\.intent\)/);
  const service = /<service\s+android:name="\.SignInKeepAliveService"[^>]*\/>/.exec(manifest)?.[0];
  assert.ok(service, "declared, with no intent filter of its own");
  match(service, /android:exported="true"/, "the browser is another app");
  // All any app gets by binding it is Pill running: no messenger, no call it answers.
  const code = kotlinCode(kotlinTab);
  // Started rather than bound, it stops at once and is never started again.
  match(
    code,
    /private val nothing = Binder\(\)\s*override fun onBind\(intent: Intent\?\): IBinder = nothing\s*override fun onStartCommand\(intent: Intent\?, flags: Int, startId: Int\): Int \{\s*stopSelf\(startId\)\s*return START_NOT_STICKY\s*\}\s*companion/,
  );
  assert.equal(code.match(/onStartCommand/g).length, 1);
  noMatch(code, /START_STICKY|START_REDELIVER_INTENT|Messenger|onTransact|startForeground/);
  for (const told of ["onNavigationEvent", "onMinimized", "onUnminimized"]) match(code, new RegExp(`override fun ${told}\\(`));
  // The browser may keep the callback for as long as Pill runs: it holds no activity, and no sign-in once closed.
  match(code, /class SignInBrowser\(context: Context\)[^{]*\{\s*private val context: Context = context\.applicationContext/);
  match(body(kotlinTab, "close"), /latch = null/);
});

test("the bridge stays the main frame's alone, and nothing here is logged", () => {
  // `store-hardening.test.mjs` proves the guard itself; this feature adds no way round it.
  match(read("ios/App/App/MainViewController.swift"), /controller\.add\(BridgeMessageGuard\(forward: handler, appOrigins: origins\), name: name\)/);
  for (const src of [swiftCode(swift), swiftCode(swiftPlugin)]) noMatch(src, /WKScriptMessageHandler|addScriptMessageHandler|userContentController/);
  for (const src of [kotlinCode(kotlin), kotlinCode(kotlinPlugin)]) noMatch(src, /addJavascriptInterface|addWebMessageListener/);
  // Capacitor would log each call's arguments (the state) and each event (the code).
  match(read("capacitor.config.ts"), /^\s*loggingBehavior: "none",$/m);
  for (const src of [swiftCode(swift), kotlinCode(kotlin), kotlinCode(kotlinTab)]) noMatch(src, /\bprint\(|NSLog|os_log|Logger\b|\bLog\.|println/);
  const section = (src, from, to) => src.slice(src.indexOf(from), src.indexOf(to));
  noMatch(swiftCode(section(swiftPlugin, "// MARK: - Sign-ins", "// MARK: - Links and lifecycle")), /\bprint\(|NSLog|os_log|CAPLog/);
  noMatch(kotlinCode(section(kotlinPlugin, "-- sign-ins", "-- keyboard")), /\bLog\.|Logger\.|println/);
});
