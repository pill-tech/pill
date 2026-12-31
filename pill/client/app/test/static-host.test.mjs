// The app as https://app.pill.link serves it: a static Cloudflare Pages host with no hub behind it, every file under
// dist/_headers. Pages answers /pill.json with the app's own index.html (its SPA fallback, 200), so a bare visit is
// a calm sign-in page, never an error about an address nobody typed; pill.link's redirect
// (`?relay=…&hub=…#k=…&t=…`) goes straight to pairing. The same headers on a hub's own address boot the whole app:
// its sync worker, the Markdown renderer's WebAssembly, the 3D board, an html-view, a wiki diagram and a Sidebar View,
// with no CSP violation. The app's own page runs no inline script; a view, a diagram and a Sidebar View run theirs in
// the sandbox host page
// (/sandbox/frame.html), under a policy of its own that takes the app's off, an opaque origin even opened on its own.
// dist/ itself passes pill/scripts/deploy-app-pages.py's check, and a dist/ Pages would mis-serve does not.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createHash, generateKeyPairSync } from "node:crypto";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp, evalInSession } from "./browser.mjs";
import { parseHeaders, servedHeaders } from "../demo/pagesHeaders.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const DIST = resolve(here, "../dist");
const DEPLOY = resolve(here, "../../../scripts/deploy-app-pages.py");
const HUB = resolve(here, "../../../target/release/pill-hub");
const step = (what) => console.log(`step: ${what}`);
const q = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The sandbox host page's own policy, as _headers and the hub (front.rs, SANDBOX_FRAME_CSP) say it. */
const SANDBOX_CSP = "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'";

/**
 * Evaluates `expression` in the sandboxed frame whose address ends `#<channel>`: Chrome runs a sandboxed frame in a
 * process of its own, a target of its own, attached to here.
 */
async function inFrame(app, channel, expression) {
  let target;
  let seen = [];
  for (let tries = 0; tries < 200 && !target; tries++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    seen = targetInfos.map((t) => `${t.type} ${t.url}`);
    target = targetInfos.find((t) => t.type === "iframe" && t.url.endsWith(`#${channel}`));
    if (!target) await sleep(50);
  }
  assert.ok(target, `no frame on ${channel} in ${q(seen)}`);
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: target.targetId, flatten: true });
  return evalInSession(app.cdp, sessionId, expression);
}

/** dist/_headers as Pages reads it: {pattern: {lowercased name: value}}; a pattern named again replaces its rule. */
function headers() {
  const rules = {};
  let at = null;
  for (const line of readFileSync(join(DIST, "_headers"), "utf8").split("\n")) {
    if (!line.trim() || line.trimStart().startsWith("#")) continue;
    if (!/^\s/.test(line)) at = rules[line.trim()] = {};
    else if (at && line.includes(":")) at[line.slice(0, line.indexOf(":")).trim().toLowerCase()] = line.slice(line.indexOf(":") + 1).trim();
  }
  return rules;
}

/** A CSP as {directive: [sources]}. */
const policy = (csp) => Object.fromEntries(csp.split(";").map((p) => p.trim().split(/\s+/)).filter((w) => w[0]).map(([d, ...s]) => [d, s]));

/** A pill.link hub's key and id, as a relay link names them. */
function relayHub() {
  const raw = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const digest = createHash("sha256").update("pill-link/v1/hub-id").update(raw).digest().subarray(0, 20);
  const abc = "abcdefghijklmnopqrstuvwxyz234567";
  let out = "";
  let buffer = 0;
  let bits = 0;
  for (const b of digest) {
    buffer = (buffer << 8) | b;
    bits += 8;
    while (bits >= 5) {
      out += abc[(buffer >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }
  return { k: raw.toString("base64url"), hub: out };
}

/** Connect on the relay's question, pressed until it is taken: a press in its first half second is let go (SignIn.tsx, `UNREAD_MS`). */
const CONNECT = `(() => { const q = document.querySelector('.gate [data-relay-confirm]'); [...(q?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Connect')?.click(); return !q; })()`;

/** The rules of the pages that may ask for no camera, microphone or location, each with a path it is served at. */
const ASK_NOTHING = [...["/sandbox/frame.html", "/sandbox/frame", "/sandbox/draw.html", "/sandbox/draw", "/oauth/callback.html", "/oauth/callback", "/secret"].map((p) => [p, p]), ["/secret/*", "/secret/one"]];

// Every CSP violation a document sees, kept where the test reads it.
const WATCH = `window.__csp = []; document.addEventListener('securitypolicyviolation', (e) => window.__csp.push(e.effectiveDirective + ' ' + e.blockedURI + ' ' + (e.sourceFile || '') + ':' + e.lineNumber));`;

test("dist/ is what Pages needs: _headers with the security and cache headers, hashed assets, no 404.html", () => {
  const h = headers();
  const every = h["/*"];
  assert.ok(every, "_headers has a /* rule");
  assert.equal(every["strict-transport-security"], "max-age=31536000; includeSubDomains");
  assert.equal(every["x-content-type-options"], "nosniff");
  assert.equal(every["referrer-policy"], "no-referrer");
  // Other sites never frame the app; its own frames (a PDF's blob: one) are shown: a blob: document inherits this
  // policy's frame-ancestors, and WebKit (Safari, iOS, Tauri's WKWebView) left every PDF blank under 'none' / DENY.
  assert.equal(every["x-frame-options"], "SAMEORIGIN");
  // Dictation records from the microphone and the sign-in page scans a pairing code: this origin's pages may ask for
  // them, another's frames may not; location never.
  assert.equal(every["permissions-policy"], "camera=(self), geolocation=(), microphone=(self)");
  // What shows other people's pages, what a sign-in comes back to and the secret intake form, never: said over the
  // app's, which is taken off.
  for (const [rule, page] of ASK_NOTHING) {
    assert.match(readFileSync(join(DIST, "_headers"), "utf8"), new RegExp(`^${rule.replace(/[./*]/g, "\\$&")}\\n(?:  .+\\n)*  ! Permissions-Policy\\n  Permissions-Policy: camera=\\(\\), geolocation=\\(\\), microphone=\\(\\)\\n`, "m"), page);
    assert.equal(servedHeaders(parseHeaders(readFileSync(join(DIST, "_headers"), "utf8")), "app.pill.link", page)["permissions-policy"], "camera=(), geolocation=(), microphone=()", page);
  }
  const csp = policy(every["content-security-policy"]);
  assert.deepEqual(csp["default-src"], ["'self'"]);
  assert.deepEqual(csp["object-src"], ["'none'"]);
  assert.deepEqual(csp["base-uri"], ["'none'"]);
  assert.deepEqual(csp["frame-ancestors"], ["'self'"]);
  assert.ok(csp["frame-src"].includes("blob:"), "PDFs open in a blob: frame");
  // Stricter than a hub's own pages (front.rs APP_CSP, which frames Google's Docs, Sheets and Slides paths for DL-4's
  // live view): here no Google page is framed, and the live view opens on its panel (`ProviderAdapter.tsx`).
  assert.ok(!csp["frame-src"].some((s) => s.includes("google")), "no Google page is framed from the static host");
  // A live view (Browser Use's viewer, a Run Cloud simulator's signed viewer, a cloud sandbox's screen) frames here too: those hosts alone, never
  // the bare run.cloud, and no other wildcard.
  assert.deepEqual(csp["frame-src"].filter((s) => /^https:/.test(s)), ["https://live.browser-use.com", "https://*.run.cloud", "https://dashboard.instabox.sh"]);
  assert.ok(csp["script-src"].includes("'wasm-unsafe-eval'"), "the Markdown parser is WebAssembly");
  assert.ok(!csp["script-src"].includes("'unsafe-eval'"), "no eval for JavaScript");
  // No inline script in the app's page: one injected into it never runs. Views and diagrams run theirs in the sandbox
  // host page, under its own policy.
  assert.deepEqual(csp["script-src"], ["'self'", "'wasm-unsafe-eval'"]);
  // Nothing beside it lets inline script back in, for <script> elements or for handlers.
  assert.equal(csp["script-src-elem"], undefined);
  assert.equal(csp["script-src-attr"], undefined);
  const page = readFileSync(join(DIST, "index.html"), "utf8");
  assert.doesNotMatch(page, /<script\b(?![^>]*(?<![\w-])src\s*=)[^>]*>/i, "index.html holds no inline script");
  assert.doesNotMatch(page, /<[a-z][^>]*\son[a-z]+\s*=/i, "index.html holds no inline handler");
  // The sandbox host page, at both addresses Pages answers it at (/sandbox/frame.html redirects to /sandbox/frame):
  // the app's policy taken off first (`!`), or Pages sends both and the browser holds the page to each.
  // And its twin a file is drawn in, which alone has a process of its own.
  for (const file of ["frame.html", "draw.html"]) assert.ok(existsSync(join(DIST, "sandbox", file)), `dist/sandbox/${file}`);
  for (const page of ["/sandbox/frame.html", "/sandbox/frame", "/sandbox/draw.html", "/sandbox/draw"]) {
    assert.equal(h[page]?.["document-isolation-policy"], page.includes("draw") ? "isolate-and-credentialless" : undefined, page);
    assert.match(readFileSync(join(DIST, "_headers"), "utf8"), new RegExp(`^${page.replace(/[./]/g, "\\$&")}\\n  ! Content-Security-Policy\\n`, "m"), page);
    assert.equal(h[page]?.["content-security-policy"], SANDBOX_CSP, page);
    assert.equal(h[page]?.["cache-control"], "no-store, no-cache, must-revalidate", page);
    // A list of no address, said as one: a blank value is no policy at all.
    assert.equal(h[page]?.["connection-allowlist"], "()", page);
  }
  assert.equal(every["connection-allowlist"], undefined, "the app's own pages reach their hub");
  // The hub serves the same page under the same policy, and its own app pages under one with no inline script either.
  const front = readFileSync(resolve(here, "../../../crates/hub/src/front.rs"), "utf8");
  assert.equal(/pub const SANDBOX_FRAME_CSP: &str = "([^"]+)";/.exec(front)?.[1], SANDBOX_CSP, "front.rs's SANDBOX_FRAME_CSP");
  assert.deepEqual(policy(/pub const APP_CSP: &str = "([^"]+)";/.exec(front)?.[1] ?? "")["script-src"], ["'self'", "'wasm-unsafe-eval'"], "front.rs's APP_CSP");
  assert.ok(!csp["script-src"].some((s) => /^https?:|^\*$/.test(s)), "scripts from this origin only");
  assert.ok(csp["connect-src"].includes("wss:") && csp["connect-src"].includes("https:"), "the line to pill.link, a relay or a hub");
  assert.ok(!csp["connect-src"].includes("ws:") && !csp["connect-src"].includes("http:"), "plain http only to this machine");
  // Pages' default `Access-Control-Allow-Origin: *` taken off, and the pages.dev alias kept out of search.
  assert.match(readFileSync(join(DIST, "_headers"), "utf8"), /^\/\*\n(?:  .*\n)*  ! Access-Control-Allow-Origin\n/m);
  assert.equal(h["https://:project.pages.dev/*"]?.["x-robots-tag"], "noindex");
  assert.match(h["/assets/*"]["cache-control"], /max-age=31536000, immutable/);
  // The page that names them, and the manifest, are never stored: an iOS home-screen app showed a kept copy again. Nor
  // is the boot loader's guard, which is not hashed and must match the main.tsx the page names.
  for (const page of ["/", "/index.html", "/site.webmanifest", "/boot-guard.js"]) {
    assert.equal(h[page]?.["cache-control"], "no-store, no-cache, must-revalidate", page);
    assert.equal(h[page]?.["pragma"], "no-cache", page);
  }

  const index = readFileSync(join(DIST, "index.html"), "utf8");
  const named = [...index.matchAll(/(?:src|href)="(\/assets\/[^"]+)"/g)].map((m) => m[1]);
  assert.ok(named.some((n) => /^\/assets\/.+-[A-Za-z0-9_-]{8}\.js$/.test(n)), `a hashed entry script: ${JSON.stringify(named)}`);
  for (const n of named) assert.ok(existsSync(join(DIST, n)), `${n} is in dist/`);
  assert.ok(readdirSync(join(DIST, "assets")).some((f) => /^worker-.+\.js$/.test(f)), "the sync worker, hashed under /assets/");
  assert.ok(!existsSync(join(DIST, "404.html")), "no 404.html: Pages serves index.html for every other path");
});

test("the desktop app's bundled page (tauri.conf.json) names no address, frames nothing and is framed by nothing", () => {
  const conf = JSON.parse(readFileSync(resolve(here, "../../../desktop/tauri.conf.json"), "utf8"));
  const csp = Object.fromEntries(Object.entries(conf.app.security.csp).map(([d, s]) => [d, s.split(/\s+/)]));
  // Tauri's CSP covers the page it bundles alone (ui/, "Pill could not start"); the app it opens from a hub, with its PDF
  // frames and live views, is served under front.rs's headers, which its own unit test holds.
  for (const d of ["frame-ancestors", "frame-src", "object-src", "form-action", "base-uri"]) assert.deepEqual(csp[d], ["'none'"], d);
  assert.deepEqual(Object.values(csp).flat().filter((s) => /127\.0\.0\.1|localhost|^https?:|^wss?:/.test(s)), ["http://ipc.localhost"], "the shell's own IPC alone");
});

test("deploy-app-pages.py --check takes this dist/ and refuses one Pages would mis-serve", () => {
  const ok = spawnSync("python3", ["-I", DEPLOY, "--dist", DIST, "--check"], { encoding: "utf8" });
  assert.equal(ok.status, 0, ok.stderr + ok.stdout);
  assert.match(ok.stdout, /is ready for Pages/);
  // As a release's build is checked (deploy-app-pages.yml): against its own public/ folder, byte for byte.
  const released = spawnSync("python3", ["-I", DEPLOY, "--dist", DIST, "--check", "--source", resolve(here, "../public")], { encoding: "utf8" });
  assert.equal(released.status, 0, released.stderr);
  const copy = mkdtempSync(join(tmpdir(), "pill-pages-"));
  try {
    cpSync(DIST, copy, { recursive: true });
    writeFileSync(join(copy, "404.html"), "<!doctype html>");
    writeFileSync(
      join(copy, "_headers"),
      readFileSync(join(DIST, "_headers"), "utf8")
        .replace("Permissions-Policy: camera=(self), geolocation=(), microphone=(self)", "Permissions-Policy: camera=(self), geolocation=(), microphone=()")
        .replace("frame-src 'self' blob:", "frame-src 'self'")
        .replace("; frame-ancestors 'self'", "; frame-ancestors 'none'")
        .replace("/index.html\n  Cache-Control: no-store, no-cache, must-revalidate", "/index.html\n  Cache-Control: public, max-age=0, must-revalidate"),
    );
    const bad = spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" });
    assert.notEqual(bad.status, 0);
    assert.match(bad.stderr, /404\.html: Pages would serve it/);
    assert.match(bad.stderr, /_headers \/: Permissions-Policy is 'camera=\(self\), geolocation=\(\), microphone=\(\)', not camera=\(self\).* and microphone=\(self\)/);
    assert.match(bad.stderr, /the CSP's frame-src lacks blob:/);
    assert.match(bad.stderr, /the CSP's frame-ancestors is "'none'", not exactly 'self'/);
    assert.match(bad.stderr, /_headers: \/index\.html may be stored/);
    assert.doesNotMatch(bad.stderr, /_headers: \/ may be stored/);
    rmSync(join(copy, "_headers"));
    assert.match(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).stderr, /_headers is missing/);
    cpSync(join(DIST, "_headers"), join(copy, "_headers"));
    rmSync(join(copy, "404.html"));
    assert.equal(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).status, 0, "the copy is ready before each change below");
    // The sources that keep the app unframed, plugin-free and on its own base are held exactly: one more is refused,
    // and so is a directive named twice (a browser keeps the first, so a strict second one guards nothing).
    const headersFile = readFileSync(join(DIST, "_headers"), "utf8");
    for (const [loose, said] of [
      [headersFile.replace("; frame-ancestors 'self'", "; frame-ancestors 'self' https:"), /the CSP's frame-ancestors is "'self' https:", not exactly 'self'/],
      [headersFile.replace("object-src 'none'", "object-src 'none' data:"), /the CSP's object-src is "'none' data:", not exactly 'none'/],
      [headersFile.replace("base-uri 'none'", "base-uri 'self'"), /the CSP's base-uri is "'self'", not exactly 'none'/],
      [headersFile.replace("default-src 'self'; ", "default-src 'self'; frame-ancestors *; "), /the CSP names frame-ancestors more than once \(browsers keep only the first\)/],
      [headersFile.replace("default-src 'self'; ", "default-src 'self'; object-src *; "), /the CSP names object-src more than once/],
      // A value is printed as written: an unquoted keyword is a host named "self", not the 'self' keyword.
      [headersFile.replace("; frame-ancestors 'self'", "; frame-ancestors self"), /the CSP's frame-ancestors is "self", not exactly 'self'/],
      // A comma starts a second policy: its loose frame-ancestors would hide inside form-action's sources here.
      [headersFile.replace("form-action 'self'; frame-ancestors 'self'", "form-action 'self' , frame-ancestors *; frame-ancestors 'self'"), /the CSP holds a comma \(browsers read a second policy\)/],
      [headersFile.replace("form-action 'self';", "form-action 'self',frame-ancestors *;"), /the CSP holds a comma/],
      // An inline script in the app's page would run again.
      [headersFile.replace("script-src 'self' 'wasm-unsafe-eval'", "script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'"), /_headers \/: the CSP's script-src is "'self' 'unsafe-inline' 'wasm-unsafe-eval'", not exactly 'self' 'wasm-unsafe-eval'/],
      // Nor any other way back in: a directive that takes script-src's place, or a nonce in a public file.
      [headersFile.replace("script-src 'self' 'wasm-unsafe-eval';", "script-src 'self' 'wasm-unsafe-eval'; script-src-attr 'unsafe-inline';"), /_headers \/: the CSP names script-src-attr, which takes script-src's place for inline handlers/],
      [headersFile.replace("script-src 'self' 'wasm-unsafe-eval';", "script-src 'self' 'wasm-unsafe-eval'; script-src-elem 'self' 'unsafe-inline';"), /_headers \/index\.html: the CSP names script-src-elem, which takes script-src's place for <script> elements/],
      [headersFile.replace("script-src 'self' 'wasm-unsafe-eval';", "script-src 'self' 'wasm-unsafe-eval' 'nonce-abc123';"), /_headers \/threads\/1: the CSP's script-src is "'self' 'wasm-unsafe-eval' 'nonce-abc123'", not exactly/],
      // Read as Pages serves each path (every matching rule in file order, its `! ` names taken off before its own
      // added): a later rule taking the policy off the host page, or the app's own page, ...
      [`${headersFile}/sandbox/*\n  ! Content-Security-Policy\n`, /_headers \/sandbox\/frame: no Content-Security-Policy \(the sandbox host page would run unsandboxed/],
      [headersFile.replace("\n/\n  Cache-Control", "\n/\n  ! Content-Security-Policy\n  Cache-Control"), /_headers \/: no Content-Security-Policy \(the app's page would run under none\)/],
      // ... a detach with no space (Pages drops it, and sends both policies), ...
      [headersFile.replace("/sandbox/frame\n  ! Content-Security-Policy", "/sandbox/frame\n  !Content-Security-Policy"), /_headers line \d+: '!Content-Security-Policy' is neither `Name: value` nor `! Name`/],
      // ... and the host page's rules above /*, whose policy Pages then adds after theirs.
      [(() => {
        const at = headersFile.indexOf("/sandbox/frame.html\n");
        const top = headersFile.indexOf("/*\n");
        return headersFile.slice(0, top) + headersFile.slice(at) + headersFile.slice(top, at);
      })(), /_headers \/sandbox\/frame\.html: the CSP holds a comma \(browsers read a second policy\)/],
      // The sandbox host page with the app's policy beside its own, loosened, or not named at all.
      [headersFile.replace("/sandbox/frame\n  ! Content-Security-Policy\n", "/sandbox/frame\n"), /_headers \/sandbox\/frame: lacks `! Content-Security-Policy`/],
      [headersFile.replace("/sandbox/frame.html\n  ! Content-Security-Policy\n  Content-Security-Policy: sandbox allow-scripts allow-forms; ", "/sandbox/frame.html\n  ! Content-Security-Policy\n  Content-Security-Policy: "), /_headers \/sandbox\/frame\.html: the CSP's sandbox is not exactly allow-scripts allow-forms/],
      // More than scripts and forms (its own origin back), or forms able to send what a View holds away.
      [headersFile.replace("/sandbox/frame.html\n  ! Content-Security-Policy\n  Content-Security-Policy: sandbox allow-scripts allow-forms; ", "/sandbox/frame.html\n  ! Content-Security-Policy\n  Content-Security-Policy: sandbox allow-scripts allow-forms allow-same-origin; "), /_headers \/sandbox\/frame\.html: the CSP's sandbox is not exactly allow-scripts allow-forms/],
      [headersFile.replace("base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'\n  Cache-Control: no-store, no-cache, must-revalidate\n  Pragma: no-cache\n  Connection-Allowlist: ()\n  ! Permissions-Policy\n  Permissions-Policy: camera=(), geolocation=(), microphone=()\n/sandbox/frame\n", "base-uri 'none'; form-action *; frame-src 'none'; frame-ancestors 'self'\n  Cache-Control: no-store, no-cache, must-revalidate\n  Pragma: no-cache\n  Connection-Allowlist: ()\n  ! Permissions-Policy\n  Permissions-Policy: camera=(), geolocation=(), microphone=()\n/sandbox/frame\n"), /_headers \/sandbox\/frame\.html: the CSP's form-action is not exactly 'none'/],
      [headersFile.replace("connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'\n  Cache-Control: no-store, no-cache, must-revalidate\n  Pragma: no-cache\n  Connection-Allowlist: ()\n  ! Permissions-Policy\n  Permissions-Policy: camera=(), geolocation=(), microphone=()\n/sandbox/frame\n", "connect-src *; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors *\n  Cache-Control: no-store, no-cache, must-revalidate\n  Pragma: no-cache\n  Connection-Allowlist: ()\n  ! Permissions-Policy\n  Permissions-Policy: camera=(), geolocation=(), microphone=()\n/sandbox/frame\n"), /_headers \/sandbox\/frame\.html: the CSP's frame-ancestors is not exactly 'self'/],
      // The page a sign-in comes back to: its own rule at both addresses, its script pinned as it is, never stored.
      [headersFile.replace("\n/oauth/callback\n", "\n/oauth/elsewhere\n"), /_headers: no \/oauth\/callback rule with `! Content-Security-Policy`/],
      [headersFile.replace("/oauth/callback\n  ! Content-Security-Policy\n", "/oauth/callback\n"), /_headers: no \/oauth\/callback rule with `! Content-Security-Policy`/],
      [headersFile.replace(/(\/oauth\/callback\n  ! Content-Security-Policy\n.*script-src )'sha256-[^']+'/, "$1'unsafe-inline'"), /_headers \/oauth\/callback: the CSP is .*'unsafe-inline'/],
      [headersFile.replace(/(\/oauth\/callback\.html\n  ! Content-Security-Policy\n.*\n)  Cache-Control: [^\n]+\n/, "$1"), /_headers: \/oauth\/callback\.html may be stored/],
      // The files that give that page's link to the phone apps: JSON, or no phone reads them.
      [headersFile.replace("/.well-known/apple-app-site-association\n  Content-Type: application/json", "/.well-known/apple-app-site-association\n  X-Robots-Tag: noindex"), /_headers \/\.well-known\/apple-app-site-association: content-type is None, not 'application\/json'/],
      [headersFile.replace("\n/sandbox/frame\n", "\n/sandbox/elsewhere\n"), /_headers: no \/sandbox\/frame rule/],
      [headersFile.replace("\n/sandbox/draw\n", "\n/sandbox/elsewhere\n"), /_headers: no \/sandbox\/draw rule/],
      [headersFile.replace("  Document-Isolation-Policy: isolate-and-credentialless\n", ""), /_headers \/sandbox\/draw\.html: document-isolation-policy is None/],
      // The camera: the app's own pages keep it (the sign-in page's scan), and nobody else's; the host page, the page a
      // sign-in comes back to and the secret intake form have neither it nor the microphone, the app's own taken off first.
      [headersFile.replace("Policy: camera=(self)", "Policy: camera=()"), /_headers \/: Permissions-Policy is 'camera=\(\), .*, not camera=\(self\)/],
      [headersFile.replace("Policy: camera=(self)", "Policy: camera=*"), /_headers \/index\.html: Permissions-Policy is 'camera=\*, .*, not camera=\(self\)/],
      [headersFile.replace("Policy: camera=(self)", "Policy: camera=(self), camera=*"), /_headers \/threads\/1: Permissions-Policy is .*, not camera=\(self\)/],
      ...ASK_NOTHING.flatMap(([rule, page]) => {
        const [before, after] = headersFile.split(`\n${rule}\n`);
        const [named, said] = [rule, page].map((p) => p.replace(/[./*]/g, "\\$&"));
        return [
          [`${before}\n${rule}\n${after.replace("  ! Permissions-Policy\n", "")}`, new RegExp(`_headers: no ${named} rule with \`! Permissions-Policy\``)],
          [`${before}\n${rule}\n${after.replace("camera=()", "camera=(self)")}`, new RegExp(`_headers ${said}: Permissions-Policy is 'camera=\\(self\\), geolocation=\\(\\), microphone=\\(\\)', not camera=\\(\\)`)],
          [`${before}\n${rule}\n${after.replace("microphone=()", "microphone=(self)")}`, new RegExp(`_headers ${said}: Permissions-Policy is .*, not camera=\\(\\), geolocation=\\(\\) and microphone=\\(\\)`)],
        ];
      }),
      // A path named twice: Pages keeps only the last rule for it (at the first one's place, nothing merged), so a
      // second /* saying only X-Robots-Tag takes the CSP, HSTS and X-Frame-Options off every page.
      [`${headersFile}\n/*\n  X-Robots-Tag: noindex\n`, /_headers line \d+: \/\* is named again \(first at line \d+\): Pages keeps only its last rule/],
      [`${headersFile}\n/*\n  X-Robots-Tag: noindex\n`, /_headers \/: no Content-Security-Policy \(the app's page would run under none\)/],
      [`${headersFile}\n/*\n  X-Robots-Tag: noindex\n`, /_headers \/threads\/1: strict-transport-security is None/],
      [`${headersFile}\n/sandbox/frame\n  X-Robots-Tag: noindex\n`, /_headers \/sandbox\/frame: lacks `! Content-Security-Policy`/],
      // A rule for a host applies at that address: app.pill.link's own, and the project's pages.dev one.
      [`${headersFile}\nhttps://app.pill.link/*\n  ! Content-Security-Policy\n`, /_headers \/: no Content-Security-Policy \(the app's page would run under none\)/],
      [`${headersFile}\nhttps://app.pill.link/sandbox/*\n  ! Content-Security-Policy\n`, /_headers \/sandbox\/frame\.html: no Content-Security-Policy/],
      [`${headersFile}\nhttps://:sub.pill.link/*\n  ! X-Frame-Options\n`, /_headers \/index\.html: x-frame-options is None, not 'SAMEORIGIN'/],
      [`${headersFile}\nhttps://pill-app.pages.dev/*\n  ! Content-Security-Policy\n`, /_headers https:\/\/pill-app\.pages\.dev\/: no Content-Security-Policy/],
      [headersFile.replace("https://:project.pages.dev/*\n  X-Robots-Tag: noindex", "https://:project.pages.dev/*\n  X-Robots-Tag: noindex\n  ! Strict-Transport-Security"), /_headers https:\/\/pill-app\.pages\.dev\/assets\/test\.js: strict-transport-security is None/],
      // Each deployment and preview branch is served at <hash>.<project>.pages.dev / <branch>.<project>.pages.dev too.
      [`${headersFile}\nhttps://:sub.pill-app.pages.dev/*\n  ! Content-Security-Policy\n`, /_headers https:\/\/f00dcafe\.pill-app\.pages\.dev\/: no Content-Security-Policy/],
      [`${headersFile}\nhttps://*.pill-app.pages.dev/\n  ! Content-Security-Policy\n`, /_headers https:\/\/f00dcafe\.pill-app\.pages\.dev\/: no Content-Security-Policy/],
      // A host placeholder is one label wherever it sits in the host, after another placeholder too: `:rest` never
      // spans pages.dev, so this rule never gives pill-app.pages.dev back the policy the one above it took off.
      [headersFile.replace("https://:project.pages.dev/*\n  X-Robots-Tag: noindex\n", `https://:project.pages.dev/*\n  X-Robots-Tag: noindex\nhttps://pill-app.pages.dev/*\n  ! Content-Security-Policy\nhttps://:p-app.:rest/*\n  Content-Security-Policy: ${/^  Content-Security-Policy: (default-src .*)$/m.exec(headersFile)[1]}\n`), /_headers https:\/\/pill-app\.pages\.dev\/: no Content-Security-Policy/],
      [`${headersFile}\nhttps://:a.pill.:b/*\n  ! X-Frame-Options\n`, /_headers \/index\.html: x-frame-options is None, not 'SAMEORIGIN'/],
      // A name workerd's Headers refuses: Pages hands it over as written after `! ` (or trimmed before `:`), and every
      // request the rule matches fails. A detach with two spaces is the likely typo.
      [headersFile.replace("/sandbox/frame\n  ! Content-Security-Policy", "/sandbox/frame\n  !  Content-Security-Policy"), /_headers line \d+: '!  Content-Security-Policy' takes off ' Content-Security-Policy', which is no header name/],
      [headersFile.replace("/sandbox/frame\n  ! Content-Security-Policy\n", "/sandbox/frame\n  ! Content-Security-Policy\n  ! X Foo\n"), /_headers line \d+: '! X Foo' takes off 'X Foo', which is no header name/],
      [headersFile.replace("/sandbox/frame\n  ! Content-Security-Policy\n", "/sandbox/frame\n  ! Content-Security-Policy\n  X(Foo): v\n"), /_headers line \d+: 'X\(Foo\): v' is no header workerd takes/],
      [headersFile.replace("/sandbox/frame\n  ! Content-Security-Policy\n", "/sandbox/frame\n  ! Content-Security-Policy\n  X-Snow: \u2603\n"), /_headers line \d+: 'X-Snow: \u2603' is no header workerd takes/],
      // Paths Pages refuses (and skips the headers under), or would hold under another name than the one written.
      [`${headersFile}\n/sandbox/*/frame*\n  X-Robots-Tag: noindex\n`, /_headers line \d+: '\/sandbox\/\*\/frame\*' holds more than one `\*` \(Pages refuses it\)/],
      [`${headersFile}\n/*:splat\n  X-Robots-Tag: noindex\n`, /holds both `\*` and `:splat`/],
      [`${headersFile}\nhttps://app.pill.link:443/*\n  ! Content-Security-Policy\n`, /'https:\/\/app\.pill\.link:443\/\*' names a port \(Pages refuses it\)/],
      [`${headersFile}\nhttp://app.pill.link/*\n  X-Robots-Tag: noindex\n`, /'http:\/\/app\.pill\.link\/\*' is neither `\/…` nor `https:\/\/host\/…`/],
      [`${headersFile}\n/sandbox/../*\n  ! Content-Security-Policy\n`, /'\/sandbox\/\.\.\/\*' is a path Pages would read as another/],
      [`${headersFile}\n/:a/:ab\n  X-Robots-Tag: noindex\n`, /\/:a\/:ab is a pattern Pages can't compile/],
      // The 2000-character limit is on the trimmed line: one over it is dropped however it is indented.
      [headersFile.replace("  Pragma: no-cache\n/index.html", `  Pragma: no-cache\n  X-Long: ${"a".repeat(2000)}\n/index.html`), /_headers line \d+ is over 2000 characters/],
      // ... counted in UTF-16 code units, as JavaScript counts: 1,000 emoji are 2,000 of them.
      [headersFile.replace("  Pragma: no-cache\n/index.html", `  Pragma: no-cache\n  X-Long: ${"\u{1F600}".repeat(1000)}\n/index.html`), /_headers line \d+ is over 2000 characters \(UTF-16 code units/],
      // Trimmed as JavaScript trims: U+0085 stays, so `\x85/*` is no path to Pages, and the /* rule is never read.
      [headersFile.replace("\n/*\n", "\n\u0085/*\n"), /_headers line \d+: '\\x85\/\*' comes before any path/],
    ]) {
      assert.notEqual(loose, headersFile);
      writeFileSync(join(copy, "_headers"), loose);
      const got = spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" });
      assert.notEqual(got.status, 0, String(said));
      assert.match(got.stderr, said);
    }
    // Taken as Pages takes them: a long comment, a line under 2000 characters once trimmed, a pages.dev rule only
    // adding a header, and a host rule for another address altogether.
    for (const fine of [
      `# ${"x".repeat(3000)}\n${headersFile}`,
      headersFile.replace("  Pragma: no-cache\n/index.html", `  Pragma: no-cache\n  X-Long: ${"a".repeat(1980)}${" ".repeat(40)}\n/index.html`),
      `${headersFile}\nhttps://example.com/*\n  ! Content-Security-Policy\n`,
    ]) {
      writeFileSync(join(copy, "_headers"), fine);
      const got = spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" });
      assert.equal(got.status, 0, got.stderr);
    }
    // No sandbox host page: no view or diagram would be drawn.
    writeFileSync(join(copy, "_headers"), headersFile);
    renameSync(join(copy, "sandbox", "frame.html"), join(copy, "sandbox", "gone.html"));
    assert.match(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).stderr, /sandbox\/frame\.html is missing/);
    renameSync(join(copy, "sandbox", "gone.html"), join(copy, "sandbox", "frame.html"));
    // The page a sign-in comes back to: there, and the very one whose script its policy pins.
    const bounce = join(copy, "oauth", "callback.html");
    const bounced = readFileSync(bounce, "utf8");
    rmSync(bounce);
    assert.match(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).stderr, /oauth\/callback\.html is missing/);
    for (const [page, said] of [
      [bounced.replace("8192", "8193"), /_headers \/oauth\/callback: the CSP is /],
      [bounced.replace("text-align:center", "text-align:left"), /_headers \/oauth\/callback\.html: the CSP is /],
      [bounced.replace("</body>", "<script>1</script></body>"), /oauth\/callback\.html does not hold exactly one plain <script>/],
      [bounced.replace("<main>", '<main onclick="1">'), /oauth\/callback\.html holds an inline handler/],
    ]) {
      assert.notEqual(page, bounced);
      writeFileSync(bounce, page);
      assert.match(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).stderr, said);
    }
    writeFileSync(bounce, bounced);
    // An inline script or handler in index.html, which the app's policy would never run (`data-src` is no `src`).
    const index = readFileSync(join(copy, "index.html"), "utf8");
    for (const [inline, said] of [
      ["<script>window.x = 1</script>", /index\.html holds an inline <script>/],
      ['<script data-src="a">window.x = 1</script>', /index\.html holds an inline <script>/],
      ['<img alt="" src="/favicon.svg" onerror="window.x = 1">', /index\.html holds an inline handler/],
    ]) {
      writeFileSync(join(copy, "index.html"), index.replace("</head>", `${inline}</head>`));
      assert.match(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).stderr, said, inline);
    }
    writeFileSync(join(copy, "index.html"), index);
    assert.equal(spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" }).status, 0, "the copy is ready again");
    // Nothing from outside dist/, no dotfiles, no Functions it would silently drop.
    symlinkSync(join(copy, "index.html"), join(copy, "host.txt"));
    symlinkSync(join(copy, "gone.txt"), join(copy, "dangling.txt"));
    writeFileSync(join(copy, ".env"), "SECRET=1");
    writeFileSync(join(copy, "_worker.js"), "export default {}");
    const refused = spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" });
    assert.notEqual(refused.status, 0);
    assert.match(refused.stderr, /host\.txt is a symlink/);
    assert.match(refused.stderr, /dangling\.txt is a symlink/, "a broken link is refused in a line, not a traceback");
    assert.doesNotMatch(refused.stderr, /Traceback/);
    assert.match(refused.stderr, /\.env: a dotfile/);
    assert.match(refused.stderr, /_worker\.js: Pages Functions/);
    assert.doesNotMatch(refused.stderr, /SECRET/);
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
});

test("the static host (demo/run.mjs --pages) serves _headers as Pages does: a path named again replaces its rule, host rules apply at their address", () => {
  const file = readFileSync(join(DIST, "_headers"), "utf8");
  const at = (text, host, path) => servedHeaders(parseHeaders(text), host, path);
  const app = (text, path) => at(text, "app.pill.link", path);
  // As written: the app's policy on its pages, the host page's own policy alone, noindex on pages.dev alone.
  assert.match(app(file, "/")["content-security-policy"], /frame-ancestors 'self'$/);
  assert.match(app(file, "/sandbox/frame")["content-security-policy"], /^sandbox allow-scripts allow-forms; /);
  assert.equal(app(file, "/")["x-robots-tag"], undefined);
  assert.equal(at(file, "pill-app.pages.dev", "/")["x-robots-tag"], "noindex");
  assert.equal(at(file, "pill-app.pages.dev", "/")["content-security-policy"], app(file, "/")["content-security-policy"]);
  // A second /* replaces the first, at its place: nothing it said is sent.
  const dup = app(`${file}\n/*\n  X-Robots-Tag: noindex\n`, "/threads/1");
  assert.equal(dup["x-robots-tag"], "noindex");
  for (const gone of ["content-security-policy", "strict-transport-security", "x-frame-options"]) assert.equal(dup[gone], undefined, gone);
  assert.deepEqual(parseHeaders(`${file}\n/*\n  X-Robots-Tag: noindex\n`).map((r) => r.path), parseHeaders(file).map((r) => r.path), "kept at the first one's place");
  // A host rule takes the policy off at its address alone.
  const host = `${file}\nhttps://app.pill.link/*\n  ! Content-Security-Policy\n`;
  assert.equal(app(host, "/")["content-security-policy"], undefined);
  assert.ok(at(host, "pill-app.pages.dev", "/")["content-security-policy"]);
  assert.equal(app(`${file}\nhttps://:sub.pill.link/*\n  ! X-Frame-Options\n`, "/")["x-frame-options"], undefined);
  // Paths Pages refuses take nothing, nor the lines under them; one it reads as another is held under that one.
  for (const refused of ["/sandbox/*/frame*", "/*:splat", "https://app.pill.link:443/*", "http://app.pill.link/*"]) {
    assert.ok(app(`${file}\n${refused}\n  ! Content-Security-Policy\n`, "/")["content-security-policy"], refused);
  }
  assert.equal(app(`${file}\n/sandbox/../*\n  ! Content-Security-Policy\n`, "/")["content-security-policy"], undefined);
  assert.equal(app(`${file}\n/:a/:ab\n  X-Robots-Tag: noindex\n`, "/x/y")["x-robots-tag"], undefined, "never matched");
  // A deployment's own address: a host rule for every <hash>.pill-app.pages.dev applies there, not on pill-app.pages.dev.
  const sub = `${file}\nhttps://:sub.pill-app.pages.dev/*\n  ! Content-Security-Policy\n`;
  assert.equal(at(sub, "f00dcafe.pill-app.pages.dev", "/")["content-security-policy"], undefined);
  assert.ok(at(sub, "pill-app.pages.dev", "/")["content-security-policy"]);
  // A name Pages' Headers refuses throws on every path its rule matches, as the request fails there; others are served.
  for (const [line, path] of [
    ["/sandbox/frame\n  !  Content-Security-Policy", "/sandbox/frame"],
    ["/sandbox/frame\n  ! X Foo", "/sandbox/frame"],
    ["/sandbox/frame\n  X(Foo): v", "/sandbox/frame"],
  ]) {
    const text = `${file}\n${line}\n`;
    assert.throws(() => app(text, path), TypeError, line);
    assert.ok(app(text, "/")["content-security-policy"], line);
  }
  // Trimmed as JavaScript trims: `\x85/*` is no path.
  assert.equal(app("\u0085/*\n  X-A: a\n", "/")["x-a"], undefined);
  // The 2000-character limit is on the trimmed line, in UTF-16 code units; comments are skipped first.
  // (Read, not served: a value over U+00FF is no ByteString, and Headers refuses it.)
  assert.equal(parseHeaders(`/*\n  X-A: ${"\u{1F600}".repeat(997)}\n`)[0]?.set[0][1].length, 1994);
  assert.equal(parseHeaders(`/*\n  X-A: ${"\u{1F600}".repeat(998)}\n  X-B: b\n`)[0]?.set.map(([n]) => n).join(), "X-B");
  assert.throws(() => app("/*\n  X-A: \u2603\n", "/"), TypeError);
  assert.equal(app(`/*\n  X-A: ${"a".repeat(1980)}${" ".repeat(40)}\n`, "/")["x-a"]?.length, 1980);
  assert.equal(app(`/*\n  X-A: ${"a".repeat(2000)}\n  X-B: b\n`, "/")["x-a"], undefined);
  assert.equal(app(`# ${"x".repeat(3000)}\n/*\n  X-B: b\n`, "/")["x-b"], "b");
});

test("deploy-app-pages.py publishes the two files that give the sign-in page's link to Pill's own apps, exactly, and no other dotfile", () => {
  const copy = mkdtempSync(join(tmpdir(), "pill-pages-links-"));
  const check = () => spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--check"], { encoding: "utf8" });
  const at = (name) => join(copy, ".well-known", name);
  try {
    cpSync(DIST, copy, { recursive: true });
    assert.equal(check().status, 0, "as built");
    const [apple, android] = ["apple-app-site-association", "assetlinks.json"].map((name) => readFileSync(at(name), "utf8"));
    for (const [name, text, said] of [
      ["apple-app-site-association", apple.replace("/oauth/callback", "/*"), /does not give \/oauth\/callback, and it alone/],
      ["apple-app-site-association", apple.replaceAll("dev.pill.app", "com.evil.app"), /does not give \/oauth\/callback, and it alone/],
      ["apple-app-site-association", JSON.stringify({ applinks: JSON.parse(apple).applinks }), /applinks and webcredentials/],
      ["apple-app-site-association", "<!doctype html>", /can't be read as JSON/],
      ["assetlinks.json", android.replace("dev.pill.app", "com.evil.app"), /does not name dev\.pill\.app alone/],
      ["assetlinks.json", android.replace("99:C3", "00:00"), /exactly the certificates it is signed with/],
      ["assetlinks.json", JSON.stringify([...JSON.parse(android), ...JSON.parse(android)]), /does not name dev\.pill\.app alone/],
      ["assetlinks.json", "[]", /does not name dev\.pill\.app alone/],
    ]) {
      const was = readFileSync(at(name), "utf8");
      writeFileSync(at(name), text);
      assert.match(check().stderr, said, `${name}: ${text.slice(0, 60)}`);
      writeFileSync(at(name), was);
    }
    writeFileSync(at("security.txt"), "x");
    assert.match(check().stderr, /not one of the two files published under \.well-known\//);
    rmSync(at("security.txt"));
    writeFileSync(join(copy, ".env"), "x");
    assert.match(check().stderr, /\.env: a dotfile, refused/);
    rmSync(join(copy, ".env"));
    rmSync(at("assetlinks.json"));
    assert.match(check().stderr, /assetlinks\.json is missing/);
    writeFileSync(at("assetlinks.json"), android);
    const sent = spawnSync("python3", ["-I", DEPLOY, "--dist", copy, "--dry-run"], { encoding: "utf8" });
    for (const name of ["apple-app-site-association", "assetlinks.json"]) assert.ok(sent.stdout.includes(`/.well-known/${name}`), `${name} is sent`);
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
});

test("deploy-app-pages.py and pagesHeaders.mjs build each rule's regex as Pages' generateRuleRegExp does", () => {
  // [pattern, [address, whether Pages matches it]]: null where Pages' own regex fails to compile, so it never matches.
  const cases = [
    // A host placeholder is one label wherever it sits in the host, after another placeholder too.
    ["https://:a.pill.:b/*", [["https://app.pill.link/", true], ["https://app.pill.link.evil/x", false]]],
    ["https://:p-app.:rest/*", [["https://pill-app.dev/", true], ["https://pill-app.pages.dev/", false]]],
    // A path placeholder is one segment, dots and all, though the host holds one too.
    ["https://:a/:c.x", [["https://h/a.b.x", true], ["https://h/ab.x", true], ["https://h.i/ab.x", false]]],
    ["https://:a.:b/:c.:d", [["https://x.y/a.b.c", true], ["https://x.y.z/a.b", false]]],
    ["https://*.pill-app.pages.dev/", [["https://f00dcafe.pill-app.pages.dev/", true], ["https://pill-app.pages.dev/", false]]],
    ["/:a/:ab", null],
  ];
  const probe = [
    "import importlib.util, json, sys",
    "spec = importlib.util.spec_from_file_location('deploy_app_pages', sys.argv[1])",
    "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)",
    "out = []",
    "for pattern, urls in json.loads(sys.argv[2]):",
    "    rx = m.rule_regex(pattern)",
    "    out.append(None if rx is None else [rx.match(u) is not None for u in urls])",
    "print(json.dumps(out))",
  ].join("\n");
  const urls = cases.map(([pattern, want]) => [pattern, (want ?? [["https://h/x/y", false]]).map(([u]) => u)]);
  const py = spawnSync("python3", ["-I", "-B", "-c", probe, DEPLOY, q(urls)], { encoding: "utf8" });
  assert.equal(py.status, 0, py.stderr);
  const fromPython = JSON.parse(py.stdout);
  cases.forEach(([pattern, want], i) => {
    const [rule] = parseHeaders(`${pattern}\n  X-A: a\n`);
    assert.equal(rule.path, pattern);
    if (want === null) {
      assert.equal(rule.re, null, pattern);
      assert.equal(fromPython[i], null, pattern);
      return;
    }
    assert.deepEqual(want.map(([u]) => rule.re.test(rule.path.startsWith("https://") ? u : new URL(u).pathname)), want.map(([, m]) => m), `pagesHeaders.mjs: ${pattern}`);
    assert.deepEqual(fromPython[i], want.map(([, m]) => m), `deploy-app-pages.py: ${pattern}`);
  });
});

test("deploy-app-pages.py --dry-run prints the manifest it would upload, with no auth and nothing sent", () => {
  const env = { ...process.env, CLOUDFLARE_API_TOKEN: "", PATH: "/usr/bin:/bin" };
  const got = spawnSync("python3", ["-I", DEPLOY, "--dist", DIST, "--dry-run"], { encoding: "utf8", env });
  assert.equal(got.status, 0, got.stderr);
  const manifest = JSON.parse(got.stdout);
  assert.equal(manifest["/index.html"].type, "text/html");
  assert.ok(Object.keys(manifest).some((p) => /^\/assets\/worker-.+\.js$/.test(p) && manifest[p].type === "application/javascript"));
  assert.match(manifest["/index.html"].key, /^[0-9a-f]{32}$/);
  assert.equal(manifest["/_headers"], undefined, "_headers goes as Pages' configuration, not as a file");
  assert.equal(manifest["/pill-build.json"], undefined, "the build's stamp is read, never published");
  const stamp = JSON.parse(readFileSync(join(DIST, "pill-build.json"), "utf8"));
  assert.deepEqual(Object.keys(stamp).sort(), ["app_version", "commit", "dirty"]);
  assert.equal(typeof stamp.app_version, "string", "the version the bundle is built as, empty when none");
});

test("deploy-app-pages.py publishes to production only a clean build of HEAD on main, outside GitHub Actions", () => {
  // A repository of its own, with the script where it lives, so HEAD and main are this test's.
  const repo = mkdtempSync(join(tmpdir(), "pill-pages-repo-"));
  try {
    const g = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8" }).trim();
    mkdirSync(join(repo, "pill", "scripts"), { recursive: true });
    cpSync(DEPLOY, join(repo, "pill", "scripts", "deploy-app-pages.py"));
    g("init", "-q", "-b", "main");
    g("add", "-A");
    g("commit", "-q", "-m", "one");
    const head = g("rev-parse", "HEAD");
    const dist = join(repo, "dist");
    cpSync(DIST, dist, { recursive: true });
    const stamp = (v) => (v === null ? rmSync(join(dist, "pill-build.json"), { force: true }) : writeFileSync(join(dist, "pill-build.json"), JSON.stringify(v)));
    const run = (env = {}) => spawnSync("python3", ["-I", join(repo, "pill", "scripts", "deploy-app-pages.py"), "--dist", dist, "--branch", "main", "--account", "acc"], { encoding: "utf8", env: { PATH: "/usr/bin:/bin", HOME: tmpdir(), ...env } });
    const refusal = /^deploy-app-pages: not published to production: /;

    stamp(null);
    assert.match(run().stderr, /has no readable pill-build\.json/);
    stamp({ commit: null, dirty: null });
    assert.match(run().stderr, /built where git couldn't say its commit/);
    stamp({ commit: "a".repeat(40), dirty: false });
    assert.match(run().stderr, new RegExp(`built from aaaaaaaaa, but HEAD is ${head.slice(0, 9)}`));
    stamp({ commit: head, dirty: true });
    assert.match(run().stderr, /with uncommitted changes in pill\/client or pill\/docs/);
    // A build that names its commit loosely, or says nothing of its changes (PILL_BUILD_DIRTY unset on Boat).
    stamp({ commit: head.slice(0, 9), dirty: false });
    assert.match(run().stderr, new RegExp(`names '${head.slice(0, 9)}' as its commit, not a full commit`));
    stamp({ commit: head.toUpperCase(), dirty: false });
    assert.match(run().stderr, /not a full commit/);
    stamp({ commit: 7, dirty: false });
    assert.match(run().stderr, /names '7' as its commit, not a full commit/);
    stamp({ commit: head, dirty: null });
    assert.match(run().stderr, /without saying whether pill\/client or pill\/docs differed from it \(PILL_BUILD_DIRTY\)/);
    stamp({ commit: head, dirty: "false" });
    assert.match(run().stderr, /without saying whether/);
    assert.match(run().stderr, refusal);

    // A clean build of HEAD on main passes the guard; it stops only for want of a sign-in, here. A Boat build stamped
    // from PILL_BUILD_COMMIT and PILL_BUILD_DIRTY (vite.config.ts) is this same stamp.
    stamp({ commit: head, dirty: false });
    assert.match(run().stderr, /^deploy-app-pages: no CLOUDFLARE_API_TOKEN and no `cf` CLI on PATH/);

    // HEAD off main: refused though the build is of it.
    g("checkout", "-q", "-b", "side");
    g("commit", "-q", "--allow-empty", "-m", "two");
    const side = g("rev-parse", "HEAD");
    stamp({ commit: side, dirty: false });
    assert.match(run().stderr, new RegExp(`HEAD \\(${side.slice(0, 9)}\\) is not on main`));
    // GitHub Actions checks the tag's build itself (deploy-app-pages.yml); --force is a person's say-so.
    stamp({ commit: "a".repeat(40), dirty: true });
    assert.match(run({ GITHUB_ACTIONS: "true" }).stderr, /no CLOUDFLARE_API_TOKEN/);
    assert.match(spawnSync("python3", ["-I", join(repo, "pill", "scripts", "deploy-app-pages.py"), "--dist", dist, "--branch", "main", "--account", "acc", "--force"], { encoding: "utf8", env: { PATH: "/usr/bin:/bin", HOME: tmpdir() } }).stderr, /no CLOUDFLARE_API_TOKEN/);
    // A bare PAGES_COMMIT no longer turns the guard off.
    assert.match(run({ PAGES_COMMIT: side }).stderr, refusal);
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

test("deploy-app-pages.py says why it could not deploy in one line, never with the token or a traceback", () => {
  const run = (env) => spawnSync("python3", ["-I", DEPLOY, "--dist", DIST, "--branch", "preview", "--account", "acc"], { encoding: "utf8", env: { PATH: "/usr/bin:/bin", HOME: tmpdir(), ...env } });
  const noAuth = run({});
  assert.notEqual(noAuth.status, 0);
  assert.match(noAuth.stderr, /^deploy-app-pages: no CLOUDFLARE_API_TOKEN and no `cf` CLI on PATH/);
  // Cloudflare out of reach (a proxy nothing answers): the reason, not the token.
  const unreached = run({ CLOUDFLARE_API_TOKEN: "tok-secret-123", https_proxy: "http://127.0.0.1:9", HTTPS_PROXY: "http://127.0.0.1:9" });
  assert.notEqual(unreached.status, 0);
  assert.match(unreached.stderr, /^deploy-app-pages: GET https:\/\/api\.cloudflare\.com\/client\/v4\/accounts\/acc\/pages\/projects\/pill-app\/upload-token: /);
  assert.doesNotMatch(unreached.stderr, /tok-secret-123|Traceback/);
});

test("on a static host: a bare visit is a calm sign-in page, pill.link's redirect pairs, and the whole app boots under the same headers", async (t) => {
  const app = await openApp({ pages: true, signal: t.signal });
  try {
    step("a bare visit: no hub here, nothing wrong, where a pairing link is made");
    const bare = await app.page(`http://127.0.0.1:${app.port}/`, { script: WATCH });
    try {
      await bare.until(`!!document.querySelector('.gate .gc h1')`, 30_000);
      assert.equal(await bare.run(`fetch('/pill.json').then((r) => r.headers.get('content-type'))`), "text/html", "the SPA's page where a hub's answer would be");
      assert.match(await bare.run(`fetch('/').then((r) => r.headers.get('content-security-policy'))`), /frame-ancestors 'self'/);
      assert.equal(await bare.run(`document.querySelector('.gate h1').textContent`), "Sign in");
      assert.equal(await bare.run(`document.querySelector('.gate #si-e')`), null, "nothing said against an address nobody typed");
      assert.equal(await bare.run(`document.querySelector('.gate input').value`), "");
      assert.equal(await bare.run(`document.querySelector('.gate input').getAttribute('aria-invalid')`), null);
      assert.equal(await bare.run(`document.querySelector('#si-h').textContent.trim()`), "Make a pairing link in Settings, Devices on a signed-in screen");
      assert.equal(await bare.run(`document.querySelector('.gate input').getAttribute('aria-describedby')`), "si-h");
      assert.equal(await bare.run(`localStorage.getItem('pill.hub')`), null);
      assert.deepEqual(await bare.run(`window.__csp`), []);
      // The browser's own reading of the header: this page may ask for the camera, to scan a code, and says so.
      assert.deepEqual(await bare.run(`['camera', 'microphone', 'geolocation'].map((f) => document.featurePolicy.allowsFeature(f))`), [true, true, false]);
      assert.deepEqual(await bare.run(`[...document.querySelectorAll('.gate .gc button')].map((b) => b.textContent.trim())`), ["Continue", "Scan QR code"]);

      step("a pill.link link after its redirect through another relay, pasted: asked first, then the pairing screen");
      const { k, hub } = relayHub();
      const pasted = `https://app.pill.link/?relay=${encodeURIComponent("http://127.0.0.1:1")}&hub=${hub}#k=${k}&t=pd_x`;
      await bare.run(`(() => { const f = document.querySelector('.gate form'); const i = f.querySelector('input'); i.value = ${JSON.stringify(pasted)}; i.dispatchEvent(new Event('input', { bubbles: true })); f.requestSubmit(); return true; })()`);
      await bare.until(`!!document.querySelector('.gate [data-relay-confirm]')`, 10_000);
      assert.equal(await bare.run(`document.querySelector('[data-relay]').textContent`), "http://127.0.0.1:1");
      await bare.until(CONNECT);
      await bare.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      assert.deepEqual(await bare.run(`window.__csp`), []);
    } finally {
      await bare.close();
    }

    step("opened at a redirect through another relay: the link leaves the address at once, and nothing pairs until confirmed");
    const { k, hub } = relayHub();
    // Every relay socket the page opens, counted, so "nothing dialled before Connect" is seen, not assumed. The
    // address asked for is what is kept; a socket to anywhere but this machine is opened to a port that refuses it
    // instead, so no run of this test ever reaches the real pill.link (or any relay a link names).
    const DIALS = `window.__dials = []; { const W = window.WebSocket; const here = (u) => /^wss?:\\/\\/(127\\.0\\.0\\.1|localhost|\\[::1\\])[:/]/.test(u); window.WebSocket = function (u, p) { const url = String(u); window.__dials.push(url); return new W(here(url) ? url : 'ws://127.0.0.1:1/', p); }; window.WebSocket.prototype = W.prototype; Object.assign(window.WebSocket, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 }); }`;
    const opened = await app.page(`http://127.0.0.1:${app.port}/?mode=paper&relay=${encodeURIComponent("http://127.0.0.1:1")}&hub=${hub}#k=${k}&t=pd_x`, { script: WATCH + DIALS });
    try {
      await opened.until(`!!document.querySelector('.gate [data-relay-confirm]')`, 30_000);
      assert.equal(await opened.run(`location.hash`), "", "the secret is gone from the address while it asks");
      assert.equal(await opened.run(`location.search`), "?mode=paper", "the redirect's relay and hub go too; any other query stays");
      assert.doesNotMatch(await opened.run(`location.href`), /pd_x|#k=/);
      assert.equal(await opened.run(`document.querySelector('[data-relay]').textContent`), "http://127.0.0.1:1");
      assert.equal(await opened.run(`document.querySelector('[data-hub]').textContent`), hub.slice(0, 8));
      assert.equal(await opened.run(`document.querySelector('[data-hub]').dataset.hub`), hub);
      assert.equal(await opened.run(`document.querySelector('[data-relay]').tagName`), "CODE", "the relay in monospace, as written");
      assert.deepEqual(await opened.run(`[...document.querySelectorAll('.gate [data-relay-confirm] button')].map((b) => b.textContent.trim())`), ["Connect", "Cancel"]);
      // Said to a screen reader as it opens: focus on the question (never on Connect, so a stray Enter cannot
      // confirm), named by its prompt, and Connect described by the prompt and the relay.
      await opened.until(`document.activeElement === document.querySelector('.gate [data-relay-confirm]')`, 5_000);
      assert.equal(await opened.run(`document.activeElement.getAttribute('aria-labelledby')`), "rc-d");
      assert.equal(await opened.run(`document.querySelector('.gate [data-relay-confirm] .btn.pri').getAttribute('aria-describedby')`), "rc-d rc-r");
      assert.equal(await opened.run(`document.getElementById('rc-r').textContent`), "http://127.0.0.1:1");
      await opened.run(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })), true)`);
      await new Promise((r) => setTimeout(r, 300));
      assert.ok(await opened.run(`!!document.querySelector('.gate [data-relay-confirm]')`), "Enter on the question confirms nothing");
      assert.deepEqual(await opened.run(`window.__dials`), [], "and dials nothing");
      assert.deepEqual(await opened.run(`window.__dials`), [], "nothing dialled before it is confirmed");
      assert.equal(await opened.run(`localStorage.getItem('pill.hub')`), null);

      step("connected: through the relay it names; Retry tries the same link, from memory, and the address stays clean");
      await opened.until(CONNECT);
      await opened.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      const dialled = await opened.run(`window.__dials.length`);
      assert.ok(dialled > 0, "the relay was dialled once confirmed");
      assert.ok((await opened.run(`window.__dials`)).every((u) => u.startsWith("ws://127.0.0.1:1/")), "only the relay the link names");
      await opened.run(`(document.querySelector('.gate .gpr .btn.pri').click(), true)`);
      await opened.until(`window.__dials.length > ${dialled}`, 30_000);
      assert.equal(await opened.run(`!!document.querySelector('.gate [data-relay-confirm]')`), false, "Retry does not ask again");
      await opened.until(`document.querySelector('#si-e')?.textContent === 'No answer'`, 30_000);
      assert.equal(await opened.run(`location.search + location.hash`), "?mode=paper");
      assert.equal(await opened.run(`localStorage.getItem('pill.hub')`), null);
      // Only the relay's own failure: the policy let the line be tried.
      assert.deepEqual(await opened.run(`window.__csp`), []);

      step("reloaded after a failed try: the link is gone from the address, so a reload is the plain sign-in page");
      await opened.run(`(location.reload(), true)`);
      await opened.until(`!!document.querySelector('.gate form input')`, 30_000);
      assert.equal(await opened.run(`!!document.querySelector('.gate .gpr')`), false);
      assert.deepEqual(await opened.run(`window.__dials`), []);
    } finally {
      await opened.close();
    }

    step("Cancel: the link is dropped and the sign-in page opens, with nothing dialled");
    {
      const { k, hub } = relayHub();
      const cancel = await app.page(`http://127.0.0.1:${app.port}/?relay=${encodeURIComponent("https://relay.example.com")}&hub=${hub}#k=${k}&t=pd_x`, { script: WATCH + DIALS });
      try {
        await cancel.until(`!!document.querySelector('.gate [data-relay-confirm]')`, 30_000);
        assert.equal(await cancel.run(`document.querySelector('[data-relay]').textContent`), "https://relay.example.com");
        assert.equal(await cancel.run(`location.search + location.hash`), "");
        await cancel.run(`([...document.querySelectorAll('.gate [data-relay-confirm] button')].find((b) => b.textContent.trim() === 'Cancel').click(), true)`);
        await cancel.until(`!!document.querySelector('.gate form input')`, 10_000);
        assert.equal(await cancel.run(`document.querySelector('.gate input').value`), "", "never this page's own address as a hub's");
        assert.equal(await cancel.run(`document.querySelector('.gate #si-e')`), null, "nothing said against it: the person chose");
        assert.equal(await cancel.run(`!!document.querySelector('.gate .gpr')`), false);
        assert.deepEqual(await cancel.run(`window.__dials`), []);
        assert.equal(await cancel.run(`localStorage.getItem('pill.hub')`), null);
      } finally {
        await cancel.close();
      }
    }

    step("opened at pill.link's own redirect: pairing at once, with no question, the address clean");
    {
      const { k, hub } = relayHub();
      const def = await app.page(`http://127.0.0.1:${app.port}/?relay=${encodeURIComponent("https://pill.link")}&hub=${hub}#k=${k}&t=pd_x`, { script: WATCH + DIALS });
      try {
        await def.until(`window.__dials.length > 0`, 30_000);
        // Asked for pill.link with no click; the spy sent the socket to a refused local port, not to pill.link.
        assert.ok((await def.run(`window.__dials`)).every((u) => u.startsWith("wss://pill.link/")), "dialled pill.link with no click");
        assert.equal(await def.run(`!!document.querySelector('.gate [data-relay-confirm]')`), false, "never asked");
        assert.equal(await def.run(`location.search + location.hash`), "");
      } finally {
        await def.close();
      }
    }

    step("a redirected link the relay refuses (another hub's): the sign-in page, empty, where a pairing link is made");
    {
      const { k } = relayHub();
      const { hub: other } = relayHub();
      const refused = await app.page(`http://127.0.0.1:${app.port}/?relay=${encodeURIComponent("http://127.0.0.1:1")}&hub=${other}#k=${k}&t=pd_x`, { script: WATCH });
      try {
        await refused.until(`document.querySelector('.gate #si-e')?.textContent === 'This link is for a different device. Copy a new one.'`, 30_000);
        assert.equal(await refused.run(`document.querySelector('.gate input').value`), "", "never this page's own address as a hub's");
        assert.equal(await refused.run(`document.querySelector('#si-h')?.textContent.trim()`), "Make a pairing link in Settings, Devices on a signed-in screen");
        assert.equal(await refused.run(`document.querySelector('.gate input').getAttribute('aria-describedby')`), "si-e si-h");
        assert.equal(await refused.run(`location.search + location.hash`), "", "the link is dropped from the address");
        await refused.run(`(document.querySelector('.gate form').requestSubmit(), true)`);
        await refused.until(`document.querySelector('.gate #si-e')?.textContent !== 'This link is for a different device. Copy a new one.'`, 10_000);
        const said = await refused.run(`document.querySelector('.gate #si-e').textContent`);
        assert.notEqual(said, "This address isn\u2019t a pill.dev hub");
        assert.equal(said, "That isn't a pairing link.");
        assert.ok(await refused.run(`!!document.querySelector('#si-h')`), "the hint stays with any fault here");
        assert.deepEqual(await refused.run(`window.__csp`), []);
      } finally {
        await refused.close();
      }
    }

    step("this page's own address answering 503 (a hub restarting): not reached, never taken for a page with no hub");
    {
      const RESTARTING = `{ const f = window.fetch; window.fetch = (u, o) => String(u?.url ?? u).endsWith('/pill.json') ? Promise.resolve(new Response('{"url":"/","restarting":true}', { status: 503, headers: { 'content-type': 'application/json' } })) : f(u, o); }`;
      const restarting = await app.page(`http://127.0.0.1:${app.port}/`, { script: RESTARTING });
      try {
        await restarting.until(`!!document.querySelector('.gate #si-e')`, 30_000);
        assert.equal(await restarting.run(`document.querySelector('.gate #si-e').textContent`), "No answer. Check that Pill is open on your other device.");
        assert.equal(await restarting.run(`document.querySelector('.gate input').value`), `127.0.0.1:${app.port}`);
      } finally {
        await restarting.close();
      }
    }

    step("a hub's own address under the same headers: the whole app, its worker's line open");
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
    await app.send("Page.navigate", { url: `http://localhost:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.line === 'open'`, 30_000);
    assert.match(await app.run(`fetch('/').then((r) => r.headers.get('content-security-policy'))`), /wasm-unsafe-eval/);
    assert.equal(await app.run(`WebAssembly.compile(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0])).then(() => 'compiled', (e) => String(e))`), "compiled", "WebAssembly compiles (the Markdown parser)");

    step("the board, with its 3D pals");
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "board" } })`);
    await new Promise((r) => setTimeout(r, 3_000));

    step("the app's own page runs no inline script: one put into it is blocked");
    {
      const ran = await app.run(`new Promise((done) => {
        const s = document.createElement('script');
        s.textContent = 'window.__injected = true';
        document.head.append(s);
        setTimeout(() => done({ ran: window.__injected === true, blocked: window.__csp.filter((v) => v.startsWith('script-src')).length }), 300);
      })`);
      assert.deepEqual(ran, { ran: false, blocked: 1 }, "an injected inline script ran in the app's page");
      await app.run(`(window.__csp = [], true)`);
    }

    step("a sign-in comes back: the static page hands its return to this tab alone, says so, and keeps no code in its address");
    {
      const got = await app.run(`fetch('/oauth/callback.html').then((r) => ({ redirected: r.redirected, path: new URL(r.url).pathname, csp: r.headers.get('content-security-policy'), cache: r.headers.get('cache-control'), referrer: r.headers.get('referrer-policy'), sniff: r.headers.get('x-content-type-options') }))`);
      assert.deepEqual(got, { redirected: true, path: "/oauth/callback", csp: headers()["/oauth/callback"]["content-security-policy"], cache: "no-store, no-cache, must-revalidate", referrer: "no-referrer", sniff: "nosniff" });
      await app.run(`(window.__back = [], window.__ch = new BroadcastChannel("pill:oauth-callback"), window.__ch.onmessage = (e) => window.__back.push(e.data), true)`);
      const query = "code=a%2Fb&state=st-1";
      // A tab of the app's own browser profile, as the vendor's page is: `app.page` is another device, which hears nothing.
      const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank" });
      try {
        const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
        await app.cdp("Page.enable", {}, sessionId);
        // Kept open to be read: it closes itself otherwise.
        await app.cdp("Page.addScriptToEvaluateOnNewDocument", { source: "window.close = () => {};" }, sessionId);
        await app.cdp("Page.navigate", { url: `${await app.run("location.origin")}/oauth/callback?${query}` }, sessionId);
        await app.until(`window.__back.length > 0`, 10_000);
        assert.deepEqual(await app.run(`window.__back`), [{ type: "pill-oauth-callback", query }]);
        const { result } = await app.cdp("Runtime.evaluate", { expression: `({ title: document.title, at: location.pathname + location.search, h1: document.querySelector("h1").textContent, p: document.querySelector("p").textContent, said: document.body.textContent.includes("st-1") })`, returnByValue: true }, sessionId);
        assert.deepEqual(result.value, { title: "Sign-in received", at: "/oauth/callback", h1: "Sign-in received", p: "You can close this tab and return to Pill.", said: false });
      } finally {
        await app.cdp("Target.closeTarget", { targetId });
        await app.run(`(window.__ch.close(), true)`);
      }
    }

    step("the sandbox host page: its own policy alone, at the address Pages redirects it to, never stored");
    {
      const got = await app.run(`fetch('/sandbox/frame.html').then((r) => ({ redirected: r.redirected, path: new URL(r.url).pathname, csp: r.headers.get('content-security-policy'), cache: r.headers.get('cache-control') }))`);
      assert.deepEqual(got, { redirected: true, path: "/sandbox/frame", csp: SANDBOX_CSP, cache: "no-store, no-cache, must-revalidate" });
    }

    step("an html-view: drawn in the sandbox host page, its inline scripts run there, and what it sends reaches the app");
    {
      const thread = (await app.run(`__pill.the().send("thread.create", { project: ${q(project)}, title: "Canvas", harness: "claude-code" }).answer`)).output.row.id;
      // The copy holds a project's threads once the project is open (Home watches only its own): open it, then wait.
      await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "thread", id: ${q(thread)} } })`);
      await app.until(`!!__pill.the().row('thread', ${q(thread)}) && !!document.querySelector('#th-title')`, 15_000);
      assert.equal((await app.run(`__pill.the().send("thread.send", { thread: ${q(thread)}, text: "Show me the canvas" }).answer`)).ok, true);
      const frame = `[...document.querySelectorAll('.th .vhv iframe')].at(-1)`;
      await app.until(`!!${frame}`, 45_000);
      const src = await app.run(`${frame}.getAttribute('src')`);
      assert.match(src, /^\/sandbox\/frame\.html#[0-9a-f]{24}$/, "loaded by address, never srcdoc");
      assert.equal(await app.run(`${frame}.hasAttribute('srcdoc')`), false);
      assert.equal(await app.run(`${frame}.getAttribute('sandbox')`), "allow-scripts");
      const channel = src.split("#")[1];
      await app.run(`(${frame}.scrollIntoView({ block: 'center' }), true)`);
      // Its bridge and its own script ran (inline, under the host's policy and the view's own); it has an opaque
      // origin, no storage and no network.
      const inside = await inFrame(app, channel, `(async () => {
        for (let i = 0; i < 100 && typeof window.pill?.send !== 'function'; i++) await new Promise((r) => setTimeout(r, 50));
        let storage = 'open'; try { localStorage.length; } catch (e) { storage = e.name; }
        let net = 'open'; try { await fetch('/'); } catch { net = 'blocked'; }
        return { pill: typeof window.pill?.send, origin: window.origin, path: location.pathname, storage, net, team: !!document.getElementById('team') };
      })()`);
      assert.deepEqual(inside, { pill: "function", origin: "null", path: "/sandbox/frame", storage: "SecurityError", net: "blocked", team: true });
      // The host page's policy allows forms, but a frame gets only the flags its own sandbox attribute says too: an
      // html-view's form is never submitted, so never even hears `submit`.
      const forms = await inFrame(app, channel, `(async () => {
        const f = document.createElement('form');
        let heard = 0;
        f.addEventListener('submit', (e) => (heard++, e.preventDefault()));
        document.body.append(f);
        f.requestSubmit();
        await new Promise((r) => setTimeout(r, 200));
        f.remove();
        return heard;
      })()`);
      assert.equal(forms, 0, "an html-view gained forms from the host page's policy");
      // An event it sends goes up by postMessage and is held under the view.
      await inFrame(app, channel, `(document.getElementById('team').click(), true)`);
      await app.until(`${frame}.closest('.vhv').querySelector('.vev .vec')?.textContent === '1 choice to send'`, 10_000);
      assert.equal(await app.run(`!!${frame}.closest('.vhv').querySelector('.vgo')`), false, "the view was closed as if it had left");

      // A frame whose host page never says it is ready (here, given no time to before the theme's rebuild) is said
      // to have not loaded, never left blank.
      const view = `[...document.querySelectorAll('.th .vhv')].at(-1)`;
      const was = await app.run(`document.documentElement.dataset.mode ?? null`);
      await app.run(`(window.__pillViewStartMs = 0, document.documentElement.dataset.mode = ${q(was === "paper" ? "ink" : "paper")}, true)`);
      try {
        await app.until(`${view}.querySelector('.vgo')?.textContent.includes('couldn’t be loaded')`, 10_000);
        assert.equal(await app.run(`${view}.querySelector('iframe')`), null, "its frame taken down");
      } finally {
        await app.run(`(delete window.__pillViewStartMs, ${was === null ? "delete document.documentElement.dataset.mode" : `document.documentElement.dataset.mode = ${q(was)}`}, true)`);
      }
    }

    step("a wiki diagram: Mermaid drawn in the sandbox host page, where its page's own nonce policy still holds");
    {
      const body = "Before.\n\n```mermaid\nflowchart TD\n  accTitle: Release flow\n  A[Start] --> B{Ready?}\n```\n";
      const w = JSON.parse(execFileSync(HUB, ["cmd", "wiki.write", q({ project, slug: "csp-diagram", title: "Diagram", summary: "Diagram, for the test", body, expected_version: 0, change_summary: "New page" }), "--data", app.hub]).toString());
      assert.equal(w.ok, true, q(w));
      await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: "csp-diagram" } })`);
      await app.until(`document.querySelector('.wk .wk-body .wk-mmd')?.dataset.state === 'ok'`, 60_000);
      assert.match(await app.run(`document.querySelector('.wk .wk-mmd img').getAttribute('src')`), /^data:image\/svg\+xml/);
      const src = await app.run(`document.querySelector('iframe.wk-mmd-frame').getAttribute('src')`);
      assert.match(src, /^\/sandbox\/frame\.html#[0-9a-f]{32}$/);
      assert.equal(await app.run(`document.querySelector('iframe.wk-mmd-frame').getAttribute('sandbox')`), "allow-scripts", "the diagram frame never gains forms");
      const channel = src.split("#")[1];
      // Mermaid's two nonced scripts ran; a script without the nonce, put into the page, does not: the page's own
      // policy holds beside the host's `script-src 'unsafe-inline'`.
      const inside = await inFrame(app, channel, `new Promise((done) => {
        const s = document.createElement('script');
        s.textContent = 'window.__injected = true';
        document.body.append(s);
        setTimeout(() => done({ mermaid: typeof window.mermaid?.render, injected: window.__injected === true, origin: window.origin }), 300);
      })`);
      assert.deepEqual(inside, { mermaid: "function", injected: false, origin: "null" });
      const blocked = await app.run(`__pillDiagram.blocked()`);
      assert.ok(blocked.some((b) => b.startsWith("script-src")), `the frame's policy blocked the un-nonced script: ${q(blocked)}`);
    }

    step("a Sidebar View: mounted in the sandbox host page under the app's own policy, ready, its form's submit heard and kept in the page");
    {
      // A View publishes through the hub as the member would. Its own script, stamped with the mount's nonce, runs;
      // its form's submit is heard (the frame and the host page both allow forms) and kept in the page by its handler.
      const html = '<main class="u-page"><form id="csp-form" action="/csp-form-sent" method="get"><input name="q" value="hello" aria-label="Query"><button id="csp-go" type="submit">Send</button></form><p id="csp-out">Waiting</p></main>' +
        '<script>window.__ran = true; window.__submits = 0; document.getElementById("csp-form").addEventListener("submit", (e) => { e.preventDefault(); window.__submits++; document.getElementById("csp-out").textContent = "Submitted"; }); pill.ready();</script>';
      cmd(app.hub, "sidebar_page.upsert", { project, slug: "csp-view", title: "CSP view", icon: "bug", html });
      assert.ok(rows(app.hub, "sidebar_page").some((r) => r.slug === "csp-view" && r.project === project), "the View was not published");
      await app.run(`(__pill.go({ project: ${q(project)}, screen: { kind: "view", slug: "csp-view" } }), true)`);
      const frame = `document.querySelector('.vw-canvas > iframe')`;
      await app.until(`!!document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe')`, 30_000);
      const host = await app.run(`({ src: ${frame}.getAttribute('src'), srcdoc: ${frame}.hasAttribute('srcdoc'), sandbox: ${frame}.getAttribute('sandbox') })`);
      assert.match(host.src, /^\/sandbox\/frame\.html#[0-9a-f]{32}$/, "loaded by address, never srcdoc");
      assert.equal(host.srcdoc, false);
      assert.equal(host.sandbox, "allow-scripts allow-forms");
      assert.match(await app.run(`fetch('/').then((r) => r.headers.get('content-security-policy'))`), /script-src 'self' 'wasm-unsafe-eval';/, "the app's page is under its own policy, which runs no inline script");
      const channel = host.src.split("#")[1];
      const inside = await inFrame(app, channel, `(async () => {
        const seen = [];
        document.addEventListener('securitypolicyviolation', (e) => seen.push(e.effectiveDirective));
        // A script without the mount's nonce, put into the page: not run.
        const s = document.createElement('script');
        s.textContent = 'window.__injected = true';
        document.body.append(s);
        let net = 'open';
        try { await fetch('/'); } catch { net = 'blocked'; }
        // The View's own form: its handler hears the submit and keeps it in the page. (A real submit is refused by
        // form-action 'none' and, as any leaving does, ends the mount: sidebar-pages-browser.test.mjs #10 holds that.)
        document.getElementById('csp-go').click();
        await new Promise((r) => setTimeout(r, 600));
        return { ran: window.__ran === true, pill: typeof window.pill?.ready, injected: window.__injected === true, net, submits: window.__submits, out: document.getElementById('csp-out').textContent, path: location.pathname, origin: window.origin, seen: [...new Set(seen)].sort() };
      })()`);
      assert.deepEqual(
        { ...inside, seen: undefined },
        { ran: true, pill: "function", injected: false, net: "blocked", submits: 1, out: "Submitted", path: "/sandbox/frame", origin: "null", seen: undefined },
        q(inside),
      );
      for (const d of ["script-src-elem", "connect-src"]) assert.ok(inside.seen.includes(d), `no ${d} violation in the View: ${q(inside.seen)}`);
      assert.ok(!inside.seen.includes("form-action"), `a submit its handler keeps in the page is no navigation to refuse: ${q(inside.seen)}`);
      await sleep(400);
      // The handled submit left the View where it was: the same frame, still ready, no fault.
      const after = await app.run(`({ ready: !!document.querySelector('.vw-stage[data-state=ready]'), src: ${frame}?.getAttribute('src') ?? null })`);
      assert.deepEqual(after, { ready: true, src: host.src });
      assert.equal(await inFrame(app, channel, `document.getElementById('csp-out').textContent`), "Submitted", "the View's document is the one written, not another");
    }

    step("the sandbox host page opened on its own: an opaque origin, no storage, nothing written");
    {
      const alone = await app.page(`http://localhost:${app.port}/sandbox/frame.html#${"ab".repeat(16)}`);
      try {
        await alone.until(`document.readyState === 'complete'`, 10_000);
        const got = await alone.run(`(() => { let storage = 'open'; try { localStorage.getItem('pill.hub'); } catch (e) { storage = e.name; } let cookie = 'open'; try { document.cookie; } catch (e) { cookie = e.name; } return { origin: window.origin, storage, cookie, path: location.pathname, title: document.title }; })()`);
        assert.deepEqual(got, { origin: "null", storage: "SecurityError", cookie: "SecurityError", path: "/sandbox/frame", title: "Pill sandbox frame" });
        assert.deepEqual(await alone.run(`['camera', 'microphone', 'geolocation'].map((f) => document.featurePolicy.allowsFeature(f))`), [false, false, false]);
      } finally {
        await alone.close();
      }
    }

    step("the secret intake form's page: the browser gives it no camera and no microphone, unlike the app's own");
    for (const path of ["/secret", "/secret/one"]) {
      const form = await app.page(`http://localhost:${app.port}${path}`);
      try {
        await form.until(`document.readyState === 'complete' && location.pathname === ${JSON.stringify(path)}`, 10_000);
        assert.deepEqual(await form.run(`['camera', 'microphone', 'geolocation'].map((f) => document.featurePolicy.allowsFeature(f))`), [false, false, false], path);
      } finally {
        await form.close();
      }
    }

    // Chrome does not apply an inherited frame-ancestors to a blob: frame (WebKit does), so this holds frame-src blob:
    // and a clean policy; frame-ancestors 'self' is held by the header assertions above, --check and front.rs's test.
    step("a PDF in a blob: frame of the app's own, as Review and Files open one: allowed by frame-src, no CSP violation");
    {
      // The smallest PDF a viewer takes: one empty page.
      const pdf = ["%PDF-1.4", "1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj", "2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj", "3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj", "trailer<</Root 1 0 R>>", "%%EOF"].join("\n");
      // Loaded, and this origin's own document (an error page a refused frame shows is another origin's).
      const framed = (type, body) => `new Promise((done) => {
        const f = document.createElement('iframe');
        f.className = 'blob-probe';
        const url = URL.createObjectURL(new Blob([${JSON.stringify(body)}], { type: ${JSON.stringify(type)} }));
        const t = setTimeout(() => (URL.revokeObjectURL(url), f.remove(), done('no load')), 10000);
        f.onload = () => { clearTimeout(t); let at; try { at = f.contentWindow.location.href; } catch (e) { at = 'refused: ' + e.name; } f.remove(); URL.revokeObjectURL(url); done(at.split(':')[0]); };
        f.src = url;
        document.body.append(f);
      })`;
      // The PDF's frame is sent to a blob: address of this origin's own holding it. A browser with a PDF viewer (full
      // Chrome) shows it there as this origin's document. chrome-headless-shell (sync/bench/chrome.sh) has no PDF viewer
      // in any version: it aborts the frame's load and hands the PDF to the browser as a download, so there it is the
      // browser that is given the frame's blob: address, and what it saves is the PDF. Which of the two is the
      // browser's to say, never the test's to accept either.
      {
        const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
        const viewer = await app.run("navigator.pdfViewerEnabled");
        const expected = viewer ? "shown" : "taken";
        const saved = mkdtempSync(join(tmpdir(), "pill-pdf-"));
        try {
          await app.cdp("Browser.setDownloadBehavior", { behavior: "allowAndName", downloadPath: saved, eventsEnabled: true });
          // Kept until the browser has said which, so a download can still read the blob.
          const blob = await app.run(`(() => {
            const f = document.createElement('iframe');
            f.className = 'blob-probe';
            const url = URL.createObjectURL(new Blob([${JSON.stringify(pdf)}], { type: 'application/pdf' }));
            window.__pdf = { f, url };
            f.src = url;
            document.body.append(f);
            return url;
          })()`);
          try {
            // Loaded, and this origin's own document (an error page a refused frame shows is another origin's).
            const shown = `(() => { try { const d = window.__pdf.f.contentDocument; return d.URL.split('#')[0] === ${JSON.stringify(blob)} && d.contentType === 'application/pdf'; } catch { return false; } })()`;
            const taken = () => app.downloads.find((d) => d.url.split("#")[0] === blob && d.state === "completed");
            let how = null;
            for (const end = Date.now() + 15_000; Date.now() < end; await sleep(50)) {
              how = (await app.run(shown).catch(() => false)) ? "shown" : taken() ? "taken" : null;
              if (how) break;
            }
            if (how !== expected) {
              const frame = await app.run(`(() => { try { const d = window.__pdf.f.contentDocument; return { url: d.URL, type: d.contentType }; } catch (e) { return String(e); } })()`).catch((e) => String(e));
              const csp = await app.run(`window.__csp`).catch((e) => String(e));
              assert.fail(`the PDF's frame went ${how ?? "nowhere"}, not ${expected}: ${JSON.stringify({ viewer, expected, how, blob, downloads: app.downloads, frame, csp })}`);
            }
            if (how === "taken") assert.equal(readFileSync(join(saved, taken().guid)).subarray(0, 5).toString("latin1"), "%PDF-", "the PDF's own bytes");
          } finally {
            await app.run(`(window.__pdf && (window.__pdf.f.remove(), URL.revokeObjectURL(window.__pdf.url)), delete window.__pdf, true)`).catch(() => {});
          }
        } finally {
          await app.cdp("Browser.setDownloadBehavior", { behavior: "default" }).catch(() => {});
          rmSync(saved, { recursive: true, force: true });
        }
      }
      assert.equal(await app.run(framed("text/html", "<!doctype html><p>page</p>")), "blob", "a blob: page's frame is shown");
      assert.deepEqual(await app.run(`window.__csp`), [], "no CSP violation: frame-src allows blob:");
    }

    step("a deploy replaced the chunks an open page asks for: the page loads again once, and never in a loop");
    {
      // The Assistant's stand-in, a chunk of its own the page has not loaded yet.
      const chunk = readdirSync(join(DIST, "assets")).find((f) => f.endsWith(".js") && readFileSync(join(DIST, "assets", f), "utf8").includes("01JDAS"));
      assert.ok(chunk, "the stand-in's chunk");
      const at = join(DIST, "assets", chunk);
      renameSync(at, `${at}.gone`);
      try {
        assert.equal(await app.run(`fetch('/assets/${chunk}').then((r) => r.headers.get('content-type'))`), "text/html", "Pages' fallback for a file it no longer holds");

        // A reload would lose something, or land nowhere: the import fails as it is, the page stays, and "Update
        // ready" offers the reload. Each case waves the offer away, and the next failure offers it again.
        const kept = async (why) => {
          assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready]')`), false, `${why}: no offer up yet`);
          const got = await app.run(`(window.__page = ${JSON.stringify(why)}, __pill.assistant.clear().then(() => 'loaded', (e) => 'failed: ' + e))`);
          assert.match(got, /^failed: /, why);
          await app.until(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready]')`, 10_000);
          await new Promise((r) => setTimeout(r, 1_500));
          assert.equal(await app.run(`window.__page`), why, `${why}: no reload`);
          assert.equal(await app.run(`sessionStorage.getItem('pill.chunk-reload')`), null, why);
          await app.run(`(document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready] button[aria-label=Dismiss]').click(), true)`);
          await app.until(`!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=ready]')`, 5_000);
        };
        await app.run(`(sessionStorage.removeItem('pill.chunk-reload'), __pill.showUpdate(null), true)`);
        step("a vanished chunk with words typed and not kept: no reload, the update banner");
        await app.run(`(() => { const i = document.createElement('input'); i.type = 'text'; i.id = 'typed-here'; document.body.append(i); i.focus(); i.value = 'half a thought'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        await kept("typed");
        assert.equal(await app.run(`document.getElementById('typed-here').value`), "half a thought", "the words are still there");
        await app.run(`(document.getElementById('typed-here').remove(), true)`);
        step("a vanished chunk while a screen holds the page: no reload, the update banner");
        await app.run(`(() => { const d = document.createElement('div'); d.id = 'held-here'; d.dataset.unsaved = ''; document.body.append(d); return true; })()`);
        await kept("held");
        await app.run(`(document.getElementById('held-here').remove(), true)`);
        step("a vanished chunk while offline, the hub elsewhere: no reload into a page that cannot load, the update banner");
        // This page is at `localhost`, so its hub is taken for this computer's own until `pill.hub` names another's.
        const before = await app.run(`localStorage.getItem('pill.hub')`);
        await app.run(`(localStorage.setItem('pill.hub', JSON.stringify({ url: 'https://studio.example' })), Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => false }), true)`);
        await kept("offline");
        await app.run(`(${before === null ? "localStorage.removeItem('pill.hub')" : `localStorage.setItem('pill.hub', ${JSON.stringify(before)})`}, delete navigator.onLine, navigator.onLine)`);

        step("nothing to lose and online: the page loads again");
        await app.run(`(window.__page = 1, sessionStorage.removeItem('pill.chunk-reload'), __pill.assistant.clear().catch(() => {}), true)`);
        await app.until(`typeof __pill !== 'undefined' && window.__page === undefined && !!sessionStorage.getItem('pill.chunk-reload')`, 30_000);
        // Failing again at once: left to fail, the page stays.
        const second = await app.run(`(window.__page = 2, __pill.assistant.clear().then(() => 'loaded', (e) => 'failed: ' + e))`);
        assert.match(second, /^failed: /);
        await new Promise((r) => setTimeout(r, 1_500));
        assert.equal(await app.run(`window.__page`), 2, "no second reload");

        step("said to be offline, the hub on this computer: the page loads again all the same");
        await app.run(`(Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => false }), true)`);
        await app.run(`(window.__page = 3, sessionStorage.removeItem('pill.chunk-reload'), __pill.assistant.clear().catch(() => {}), true)`);
        await app.until(`typeof __pill !== 'undefined' && window.__page === undefined && !!sessionStorage.getItem('pill.chunk-reload')`, 30_000);
      } finally {
        renameSync(`${at}.gone`, at);
      }
      // A page of the new build names chunks this browser never asked for. Here the same name comes back, so the
      // fallback page cached under it (`/assets/*` is immutable) is dropped first, as a new name never has one.
      await app.send("Network.clearBrowserCache");
      await app.send("Page.navigate", { url: `http://localhost:${app.port}/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      assert.equal(await app.run(`__pill.assistant.clear().then(() => 'loaded', (e) => 'failed: ' + e)`), "loaded");
    }
    assert.deepEqual(await app.run(`window.__csp`), [], "no CSP violation anywhere in the app");
  } finally {
    await app.close();
  }
});
