// What the Android app holds the page's frames to (`SandboxedFrames.kt`, `CleartextGuardClient.kt`), read from the files:
//
//   - an address a frame goes to is never opened in another app. Capacitor's own client does that, whichever frame asked,
//     and Chromium asks it before it reads the page's `frame-src`;
//   - the sandbox host page is served under the hub's own policy for it, which Capacitor's server does not say.
//
// The rules themselves are tested on the JVM (`SandboxedFramesTest.kt`). iOS has neither. Capacitor's client there opens
// another app for the page's own navigations and new windows alone, never for a frame's. And its asset handler cannot be
// given the headers: Capacitor makes it and hands it to the web view itself (`CAPBridgeViewController`'s `loadView`, which
// is final, and its private `prepareWebView`), and a web view takes one handler a scheme. There the frame's own `sandbox`
// attribute and the `<meta>` policy of the page written into it hold alone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { kotlinCode } from "./kotlin-source.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const read = (rel) => readFileSync(join(MOBILE, rel), "utf8");
const CAPACITOR_ANDROID = join(MOBILE, "node_modules/@capacitor/android/capacitor/src/main/java/com/getcapacitor");

/** The `{ … }` body after the first match of `decl` in blanked code, or null. */
function bodyAfter(code, decl) {
  const m = decl.exec(code);
  const open = m ? code.indexOf("{", m.index + m[0].length) : -1;
  if (open === -1) return null;
  let depth = 0;
  for (let j = open; j < code.length; j++) {
    if (code[j] === "{") depth++;
    else if (code[j] === "}" && --depth === 0) return code.slice(open + 1, j);
  }
  return null;
}

/** What is wrong with the web view client's answer to a frame's navigation: an empty list when Capacitor is never asked about one. */
function frameNavigationProblems(src) {
  const body = bodyAfter(kotlinCode(src), /\boverride\s+fun\s+shouldOverrideUrlLoading\s*\(\s*view: WebView,\s*request: WebResourceRequest\s*\)\s*:\s*Boolean/);
  if (body === null) return ["no override of shouldOverrideUrlLoading(WebView, WebResourceRequest)"];
  const said = body.replace(/\s+/g, " ").trim();
  const want = "if (!request.isForMainFrame) return !SandboxedFrames.mayLoad(request.url.scheme, request.url.path) return super.shouldOverrideUrlLoading(view, request)";
  return said === want ? [] : [`a frame's navigation may reach Capacitor: ${said}`];
}

test("Android never opens another app for a frame of the page, whatever address it goes to", () => {
  const src = read("android/app/src/main/java/dev/pill/app/CleartextGuardClient.kt");
  assert.deepEqual(frameNavigationProblems(src), []);
  const guard = "if (!request.isForMainFrame) return";
  assert.ok(src.includes(guard));
  for (const lost of [src.replace(guard, `// ${guard}`), src.replace(guard, "if (request.isForMainFrame) return"), src.replace("override fun shouldOverrideUrlLoading", "fun other"), src.replace(guard, `bridge.launchIntent(request.url); ${guard}`)]) {
    assert.equal(frameNavigationProblems(lost).length, 1);
  }
  // Nothing in the frames' own rules opens anything either.
  for (const file of ["CleartextGuardClient", "SandboxedFrames"]) assert.doesNotMatch(kotlinCode(read(`android/app/src/main/java/dev/pill/app/${file}.kt`)), /launchIntent|startActivity|\bIntent\b/, file);
  // Why the guard stands: Capacitor's own client asks the bridge, with no word of the frame. Should that change, look again.
  const client = bodyAfter(kotlinCode(readFileSync(join(CAPACITOR_ANDROID, "BridgeWebViewClient.java"), "utf8")), /public boolean shouldOverrideUrlLoading\(WebView view, WebResourceRequest request\)/);
  assert.match(client, /return bridge\.launchIntent\(url\);/);
  assert.doesNotMatch(client, /isForMainFrame/);
  // Every route Capacitor keeps for itself is one a frame may not go to.
  const bridge = readFileSync(join(CAPACITOR_ANDROID, "Bridge.java"), "utf8");
  const routes = [...new Set(bridge.match(/\bCAPACITOR_\w+_START\b/g))].sort();
  assert.deepEqual(routes, ["CAPACITOR_CONTENT_START", "CAPACITOR_FILE_START", "CAPACITOR_HTTP_INTERCEPTOR_START"]);
  const frames = kotlinCode(read("android/app/src/main/java/dev/pill/app/SandboxedFrames.kt"));
  for (const route of routes) assert.match(frames, new RegExp(`\\bBridge\\.${route}\\b`));
});

test("Android serves the sandbox host page under the hub's own policy for it, word for word", () => {
  const front = readFileSync(join(MOBILE, "../crates/hub/src/front.rs"), "utf8");
  const policy = /pub const SANDBOX_FRAME_CSP: &str = "([^"]+)";/.exec(front)[1];
  const [, name, value] = /pub const SANDBOX_FRAME_CONNECTIONS: \(&str, &str\) = \("([^"]+)", "([^"]+)"\);/.exec(front);
  const src = read("android/app/src/main/java/dev/pill/app/SandboxedFrames.kt");
  const said = [...src.matchAll(/^ +"([^"]+)" to "([^"]+)",$/gm)].map((m) => [m[1].toLowerCase(), m[2]]);
  assert.deepEqual(said, [["content-security-policy", policy], [name, value]]);
  assert.match(src, /const val PAGE = "\/sandbox\/frame\.html"/);
  assert.ok(existsSync(join(MOBILE, "../client/app/public/sandbox/frame.html")), "the page is there");
  const body = bodyAfter(kotlinCode(read("android/app/src/main/java/dev/pill/app/CleartextGuardClient.kt")), /\boverride\s+fun\s+shouldInterceptRequest\b/);
  assert.match(body, /val response = super\.shouldInterceptRequest\(view, request\) \?: return null\s+if \(SandboxedFrames\.isPage\(url\.path\)\) response\.responseHeaders = SandboxedFrames\.headersFor\(url\.path, response\.responseHeaders\)\s+return response/);
});
