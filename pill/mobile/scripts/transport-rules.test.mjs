// Where the app may speak plain http, as each shell's own config says it (`transport-rules.mjs`): this machine, the
// local network and the tailnet, never arbitrary loads. Read from the files; the Kotlin allowlist itself is tested on
// the JVM (`AllowedCleartextHostsTest.kt`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { TAILNET_RANGES, atsProblems } from "./transport-rules.mjs";

const ROOT = resolve(fileURLToPath(new URL(".", import.meta.url)), "..");
const read = (p) => readFileSync(resolve(ROOT, p), "utf8");
const ANDROID = "android/app/src/main";

test("iOS, iPadOS and the Mac: local networking and plain http to the tailnet's two ranges, nothing looser", () => {
  for (const p of ["ios/App/App/Info.plist", "../desktop/Info.plist"]) assert.deepEqual(atsProblems(read(p)), [], p);
  assert.deepEqual(TAILNET_RANGES, ["100.64.0.0/10", "fd7a:115c:a1e0::/48"]);
});

test("atsProblems catches every way of loosening ATS further", () => {
  const plist = read("ios/App/App/Info.plist");
  assert.match(atsProblems(plist.replace("<key>NSAllowsLocalNetworking</key>", "<key>NSAllowsArbitraryLoads</key><true/><key>NSAllowsLocalNetworking</key>")).join(), /NSAllowsArbitraryLoads/);
  assert.match(atsProblems(plist.replace("<key>NSAllowsLocalNetworking</key>", "<key>NSAllowsArbitraryLoadsInWebContent</key><true/><key>NSAllowsLocalNetworking</key>")).join(), /NSAllowsArbitraryLoads/);
  assert.match(atsProblems(plist.replace("100.64.0.0/10", "0.0.0.0/0")).join(), /exception domains/);
  assert.match(atsProblems(plist.replace("<key>NSExceptionAllowsInsecureHTTPLoads</key>", "<key>NSIncludesSubdomains</key><true/><key>NSExceptionAllowsInsecureHTTPLoads</key>")).join(), /NSIncludesSubdomains/);
  // A third domain loosened by ATS's temporary keys, beside the two ranges: still caught.
  const temp = plist.replace("<key>100.64.0.0/10</key>", "<key>hub.example.com</key><dict><key>NSTemporaryExceptionAllowsInsecureHTTPLoads</key><true/></dict><key>100.64.0.0/10</key>");
  assert.match(atsProblems(temp).join(), /NSTemporaryExceptionAllowsInsecureHTTPLoads/);
  assert.match(atsProblems(temp).join(), /other exception domains \["hub.example.com"\]/);
  assert.match(atsProblems(plist.replace("<key>NSExceptionAllowsInsecureHTTPLoads</key>", "<key>NSTemporaryExceptionMinimumTLSVersion</key><string>TLSv1.0</string><key>NSExceptionAllowsInsecureHTTPLoads</key>")).join(), /NSTemporary/);
  assert.deepEqual(atsProblems("<plist><dict></dict></plist>"), ["no NSAppTransportSecurity"]);
});

test("Android: the web view loads no mixed content, and its guard lets plain http to this phone alone", () => {
  assert.match(read("capacitor.config.ts"), /allowMixedContent:\s*false/);
  const main = read(`${ANDROID}/java/dev/pill/app/MainActivity.kt`);
  assert.match(main, /settings\.mixedContentMode = WebSettings\.MIXED_CONTENT_NEVER_ALLOW/);
  assert.doesNotMatch(main, /MIXED_CONTENT_(ALWAYS_ALLOW|COMPATIBILITY_MODE)/);
  assert.match(main, /setWebViewClient\(CleartextGuardClient\(bridge\)\)/);
  const guard = read(`${ANDROID}/java/dev/pill/app/CleartextGuardClient.kt`);
  assert.match(guard, /class CleartextGuardClient\(bridge: Bridge\) : BridgeWebViewClient\(bridge\)/);
  assert.match(guard, /if \(!AllowedCleartextHosts\.allowsWebView\(url\.scheme, url\.host\)\) return refused\(\)/);
  assert.match(guard, /WebResourceResponse\("text\/plain", "utf-8", 403,/);
});

test("Android: nothing leaves in the clear but through the hub bridge, which asks the allowlist first", () => {
  const bridge = read(`${ANDROID}/java/dev/pill/app/LoopbackHubBridge.kt`);
  assert.match(bridge, /private val allowed: \(String\) -> Boolean = AllowedCleartextHosts::isAllowed/);
  assert.ok(bridge.indexOf("if (!goes(to.host)") > 0 && bridge.indexOf("if (!goes(to.host)") < bridge.indexOf("hub.connect("), "asked before it connects");
  assert.match(bridge, /ServerSocket\(0, 50, InetAddress\.getByName\("127\.0\.0\.1"\)\)/);
  assert.doesNotMatch(bridge, /\bLog\.|println/);
  const plugin = read(`${ANDROID}/java/dev/pill/app/PillNativePlugin.kt`);
  assert.match(plugin, /@PluginMethod\s+fun hubBridgeInfo\(call: PluginCall\)/);
  // Every fetch native code makes goes by it.
  assert.equal(plugin.match(/\.openConnection\(/g).length, 1);
  assert.match(plugin, /val asked = LoopbackHubBridge\.shared\.carry\(url\)\s+val conn = asked\.openConnection\(\)/);
});

test("Android: the network security config allows cleartext to this phone alone, with the system's CAs only, and the manifest names it", () => {
  const manifest = read(`${ANDROID}/AndroidManifest.xml`);
  assert.match(manifest, /android:networkSecurityConfig="@xml\/network_security_config"/);
  assert.doesNotMatch(manifest, /usesCleartextTraffic/);
  const config = read(`${ANDROID}/res/xml/network_security_config.xml`);
  assert.match(config, /<base-config cleartextTrafficPermitted="false">/);
  const open = [...config.matchAll(/<domain-config cleartextTrafficPermitted="true">([\s\S]*?)<\/domain-config>/g)].map((m) => m[1]);
  assert.equal(config.match(/cleartextTrafficPermitted="true"/g).length, 1);
  assert.deepEqual([...open[0].matchAll(/<domain includeSubdomains="(\w+)">([^<]+)<\/domain>/g)].map((m) => [m[1], m[2]]), [["false", "127.0.0.1"], ["false", "localhost"]]);
  assert.match(config, /<certificates src="system" \/>/);
  assert.doesNotMatch(config, /src="user"|<debug-overrides>|overridePins/);
  // The ranges the bridge goes to are the hub's (`api.rs` `near_host`) and the client's (`sync/src/tailnet.ts`).
  const hosts = read(`${ANDROID}/java/dev/pill/app/AllowedCleartextHosts.kt`);
  assert.match(hosts, /a == 100 && b in 64\.\.127/);
  assert.match(hosts, /a == 172 && b in 16\.\.31/);
  // iOS's own fetches keep the same table (`PillCore`), tested as this one is.
  assert.match(read("ios/PillNativePlugin/PillNativePlugin.swift"), /scheme == "https" \|\| AllowedCleartextHosts\.isAllowed\(host\) else/);
  // No leading-zero octet (`010.0.0.1` reads as octal to some resolvers), as `tailnet.ts` `IPV4` refuses it.
  assert.match(hosts, /if \(p\.length > 1 && p\[0\] == '0'\) return null/);
});

test("Android: the installed Capacitor has the hooks the guard uses", { skip: !existsSync(resolve(ROOT, "node_modules/@capacitor/android")) && "@capacitor/android is not installed" }, () => {
  const src = resolve(ROOT, "node_modules/@capacitor/android/capacitor/src/main/java/com/getcapacitor");
  assert.match(readFileSync(resolve(src, "Bridge.java"), "utf8"), /public void setWebViewClient\(BridgeWebViewClient client\)/);
  assert.match(readFileSync(resolve(src, "BridgeWebViewClient.java"), "utf8"), /public WebResourceResponse shouldInterceptRequest\(WebView view, WebResourceRequest request\)/);
});
