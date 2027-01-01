// Wave 2C (itm_01MAC1E0ACFXVD8M65Z8SXX5MB): a failure said in one plain line with what the tool said under Details
// (`failureCopy.ts`, the sheet's fault, Settings' Last error, Inbox's sign-in part); a Mac's permission check that
// failed is never left blank; a companion added for Uber's sign-in goes when the sheet is called off; a suggested
// integration is never said Connected before a profile of it is ready; GitLab signs in with a device code whose wait
// sits at the sheet's foot, as a QR's does; a QR's wayfinding is the manifest's (`auth.scan_hint`).
//
// The pure parts are imported (a `.tsx` module compiled with its JSX drawing nothing and its imports stood in for);
// what a screen draws is read from its source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const DIR = "settings/integrations";
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import is `stub`. */
async function loadTsx(rel) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy({}, { get: () => globalThis.__w2c_stub });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.__w2c_stub;`)
    .replace(/^export\s+\{[^}]*\}\s+from\s+["'][^"']+["'];?\s*$/gm, "");
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  globalThis.__w2c_stub = stub;
  const out = join(mkdtempSync(join(tmpdir(), "pill-w2c-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const F = await load(`${DIR}/failureCopy`);
const C = await load(`${DIR}/catalog`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);

// ------------------------------------------------------------------ failureCopy: one plain line, the rest under Details

test("a Google API that is off in the project is said as what to do, however Google's answer comes", () => {
  const google = (api, host) => `${api} has not been used in project 123456789012 before or it is disabled. Enable it by visiting https://console.developers.google.com/apis/api/${host}.googleapis.com/overview?project=123456789012 then retry. If you enabled this API recently, wait a few minutes for the action to propagate to our systems and retry.`;
  const off = (api) => `${api} is off in its Google Cloud project. Turn it on, wait a few minutes, then try again.`;
  const admin = google("Google Analytics Admin API", "analyticsadmin");
  const search = google("Google Search Console API", "searchconsole");
  for (const [said, api] of [
    [`its test tool get_account_summaries failed: Error executing tool get_account_summaries: 403 ${admin} [reason: "SERVICE_DISABLED" domain: "googleapis.com"]`, "Google Analytics Admin API"],
    [`its test tool list_sites failed: ${search}`, "Google Search Console API"],
    [`its test tool list_sites failed: ${JSON.stringify({ error: { code: 403, message: search, status: "PERMISSION_DENIED" } })}`, "Google Search Console API"],
    [google("Places API (New)", "places"), "Places API (New)"],
    [google("YouTube Data API v3", "youtube"), "YouTube Data API v3"],
  ]) {
    for (const from of ["hub", "tool"]) {
      const c = F.failureCopy(said, "Signed in, but its check did not pass. Try again.", from);
      assert.equal(c.summary, off(api), from);
      assert.match(c.details, /has not been used in project 123456789012/, "Google's own words, with its link, under Details");
    }
    // Turned off after it was set up: its profile's "Last error" says the same.
    assert.equal(C.healthError({ last_health_error: said }), off(api));
    assert.match(C.healthErrorDetails({ last_health_error: said }), /has not been used in project 123456789012/);
  }
  assert.equal(F.failureCopy("its test tool list_sites failed: 503 failed to connect", "F", "hub").summary, "F", "any other failure as it was");
});

test("Last error says a server not reached or a certificate not verified, never only that the check did not pass (itm_01MAT5ZQ5CZ0PK22S57XP2EXGP)", () => {
  const row = (said) => ({ line: C.healthError({ last_health_error: said }), details: C.healthErrorDetails({ last_health_error: said }) });
  // FastMCP's wrapper round the tool's own sentences: what was not reached and where, on one line. Its exception's class
  // and the variable it says to check are Details' (Design Polish #78697).
  const dojo = "Could not reach DefectDojo at https://localhost:3448 (ConnectError). Check DEFECTDOJO_URL, network access and TLS settings.";
  assert.deepEqual(row(`its test tool get_current_user failed: Error executing tool get_current_user: ${dojo}`), { line: "Could not reach DefectDojo at https://localhost:3448", details: `Error executing tool get_current_user: ${dojo}` });
  // A sentence the member can follow stays; one said already loses nothing but its stop; nothing left is the fallback.
  assert.equal(row("its test failed: Could not reach Acme. Start it first.").line, "Could not reach Acme. Start it first.");
  assert.deepEqual(row("its test failed: could not reach Acme at http://10.0.0.5:8080"), { line: "Could not reach Acme at http://10.0.0.5:8080", details: "" });
  assert.equal(row("its test failed: ACME_URL gave connection refused").line, "Could not reach the server");
  // The sentence left out was the one that said it: the fallback, never the vague words beside it alone.
  for (const [said, line] of [
    ["Something went wrong. Could not reach Acme (SSL_ERROR_SYSCALL).", "Could not reach the server"],
    ["Something went wrong. Please check your setup. Could not reach Acme (SSL_ERROR_SYSCALL).", "Could not reach the server"],
    ["Something went wrong. ACME_URL gave certificate verify failed.", "Could not verify the server's TLS certificate"],
    ["Something went wrong (ConnectError).", "Could not reach the server"],
    // Only the JSON it came with said it.
    ['Something went wrong. Check ACME_URL. {"error":"connection refused"}', "Could not reach the server"],
    // A certificate's, beside one that says only that it was not reached.
    ["Could not reach Acme. ACME_URL gave certificate verify failed.", "Could not verify the server's TLS certificate"],
  ]) assert.deepEqual(row(`its test failed: ${said}`), { line, details: said }, said);
  // Advice on a certificate it may have, left out: what it said of the address stays.
  assert.equal(row("its test failed: Could not reach Acme at https://acme.local (connection refused). If it uses a self-signed certificate, set ACME_VERIFY=false.").line, "Could not reach Acme at https://acme.local (connection refused)");
  // One left that still says it stays, whatever was left out beside it.
  assert.equal(row("its test failed: Something went wrong. Could not reach Acme. Check ACME_URL.").line, "Something went wrong. Could not reach Acme.");
  // Nothing left out: its own words stay, whatever its JSON adds.
  assert.equal(row('its test failed: Something went wrong. {"error":"connection refused"}').line, "Something went wrong");
  // Any other failure keeps its words, a variable's name and all.
  for (const said of ["Check ACME_TOKEN (HTTP 401)", "Bad reply (ValueError)", "Check timed out after 30s"]) assert.equal(row(said).line, said);
  // A traceback or code alone: what kept it from its server, the whole under Details.
  for (const [said, line] of [
    ["its test tool get_current_user failed: Error executing tool get_current_user: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: self-signed certificate (_ssl.c:1032)", "Could not verify the server's TLS certificate"],
    ['its test failed: Traceback (most recent call last): File "/app/x.py", line 12, in get httpcore.ConnectError: [Errno 111] Connection refused', "Could not reach the server"],
    ["its test failed: TypeError: fetch failed at node:internal/deps/undici/undici:13510:13 { code: 'DEPTH_ZERO_SELF_SIGNED_CERT' }", "Could not verify the server's TLS certificate"],
  ]) {
    const got = row(said);
    assert.equal(got.line, line, said);
    assert.ok(got.details.length > line.length, `the whole under Details: ${said}`);
  }
  // Any other failure with nothing plain in it: the fallback, as before.
  for (const said of ['its test failed: {"message":"Bad credentials"}', "pill_node::integrations::probe failed", 'its test failed: {"code":401,"message":"connection refused"}']) assert.equal(row(said).line, C.HEALTH_ERROR_FALLBACK(), said);
  assert.equal(F.saysNoMore(`Error executing tool get_current_user: ${dojo}`, dojo), true);
  assert.equal(F.saysNoMore(`Error executing tool get_current_user: ${dojo}`, "Could not reach DefectDojo"), false);
});

test("a CLI's terminal sign-in hint is never the line: gh, az, cf; what is left of the sentence is", () => {
  const gh = F.failureCopy("You are not logged into any GitHub hosts. To log in, run: gh auth login", "GitHub did not accept that sign-in.");
  assert.equal(gh.summary, "You are not logged into any GitHub hosts");
  assert.match(gh.details, /gh auth login/, "kept under Details");
  const only = F.failureCopy("To get started with GitHub CLI, please run:  gh auth login\nAlternatively, populate the GH_TOKEN environment variable with a GitHub API authentication token.", "GitHub did not accept that sign-in.");
  assert.equal(only.summary, "GitHub did not accept that sign-in.", "a hint and an env hint alone: the kind's own words");
  for (const [said, tool] of [
    ["ERROR: Please run 'az login' to setup account.", "az"],
    ["Not logged in. Run `cf auth login` to sign in.", "cf"],
    ["Unable to locate credentials. You can configure credentials by running \"aws configure\".", "aws"],
  ]) {
    const c = F.failureCopy(said, "fallback");
    assert.doesNotMatch(c.summary, new RegExp(`\\b${tool}\\b`), `${tool}'s hint is not said: ${c.summary}`);
  }
});

test("a box-drawn panel is read as its sentence; JSON as its message; logs and escapes are left out", () => {
  const panel = F.failureCopy("╭─ error ──────────────────────────╮\n│                                  │\n│  Authorization is required to    │\n│  continue.                       │\n╰──────────────────────────────────╯", "F");
  assert.equal(panel.summary, "Authorization is required to continue");
  assert.doesNotMatch(panel.summary, /[\u2500-\u257F]/, "no box-drawing glyph in the line");
  assert.match(panel.details, /Authorization is required to\ncontinue\.$/, "the panel's words are under Details, a line each");
  assert.doesNotMatch(panel.details, /[\u2500-\u257F]/, "its frame is left off: it is drawn for a terminal's width");
  assert.equal(F.failureCopy('{"error":{"code":401,"message":"Invalid API key provided"}}', "F").summary, "Invalid API key provided");
  const logs = F.failureCopy("2026-12-22T10:00:01Z DEBUG starting\nlevel=info msg=dialing\n\u001b[31mError:\u001b[0m connection refused by api.example.com", "F");
  assert.equal(logs.summary, "Connection refused by api.example.com");
  assert.doesNotMatch(logs.details, /\u001b/, "Details holds no terminal escape");
});

test("Details never holds a secret-shaped word, and says nothing where the line said it all", () => {
  const c = F.failureCopy("2026-12-22T10:00:01Z DEBUG dialing\ntoken ghp_abcdefghijklmnopqrstuvwxyz0123456789 was refused\nAuthorization: Bearer abcdefghijklmnop1234", "F");
  assert.doesNotMatch(c.details, /ghp_abcdef|abcdefghijklmnop1234/);
  assert.doesNotMatch(c.summary, /ghp_abcdef|abcdefghijklmnop1234/);
  assert.match(c.details, /•••/);
  assert.deepEqual(F.failureCopy("Unauthorized", "F"), { summary: "Unauthorized", details: "" });
  assert.equal(F.failureCopy("", "Nothing said").summary, "Nothing said");
  assert.ok(F.cleanDetails("x".repeat(9000)).length <= F.DETAILS_MOST);
});

test("an approval's return address keeps no code and no state under Details, nor in the line", () => {
  // As vdirsyncer 0.21.0 logs Google's redirect, then what Google said to its first call.
  const said = 'info: "GET /?state=Zk3pQmState81&code=4/0AbCdEfGhIjKlMnOpQrStUvWx-yz_12&scope=https://www.googleapis.com/auth/calendar HTTP/1.1" 200 78\nerror: CalDAV API has not been used in project 1234567890 before or it is disabled.';
  for (const [name, text] of Object.entries({ details: F.cleanDetails(said), redacted: F.redact(said), ...F.failureCopy(said, "F") })) {
    assert.doesNotMatch(text, /4\/0AbCd|OpQrStUv|Zk3pQm/, name);
  }
  assert.match(F.cleanDetails(said), /state=•••&code=•••&scope=https:\/\/www\.googleapis\.com/, "the rest of the line stays");
  assert.match(F.cleanDetails(said), /CalDAV API has not been used/);
  assert.doesNotMatch(F.redact("http://localhost:8080/?code=4%2F0AbCdEfGhIjKlMnOp#done"), /AbCdEf/, "its slash escaped");
  assert.doesNotMatch(F.redact("Got 4/0AbCdEfGhIjKlMnOpQrStUvWx back"), /AbCdEf/, "one on its own");
  assert.equal(F.redact("exited with code=1, state=failed"), "exited with code=1, state=failed", "no address: words as they are");
});

test("noisy: a terminal's noise is told from a plain sentence, even one wrapped over lines", () => {
  for (const n of ["╭─ x ─╮", '{"a":1}', "run: gh auth login", "2026-12-22T10:00:01Z DEBUG x", "\u001b[0m x"]) assert.equal(F.noisy(n), true, n);
  for (const p of ["HTTP 503\n from api.example.com", "gh: not found", "connection refused"]) assert.equal(F.noisy(p), false, p);
});

test("Review 1 P2-1: nothing secret-shaped is in the line or under Details, compound names too", () => {
  const cases = [
    ["Error: GITHUB_TOKEN=gho_abcdefghijklmnopqrstuvwxyz12", "gho_abcdefghijklmnopqrstuvwxyz12"],
    ["AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY", "wJalrXUtnFEMIK7MDENGbPxRfiCYEXAMPLEKEY"],
    ["password: hunter2", "hunter2"],
    ["ACCESS_TOKEN=abcd1234 was refused", "abcd1234"],
    ["client_secret=xyz98765 is wrong", "xyz98765"],
    ['{"error":"bad","access_token":"aaaa1111","refresh_token":"bbbb2222"}', "bbbb2222"],
    ["Authorization: Bearer abcdefghijkl1234 was refused", "abcdefghijkl1234"],
    // Base64 with no digit, a value of letters alone after `=` or in quotes, a name inside a value, a camel-case name.
    ["Authorization: Basic dXNlcjpwYXNz was refused", "dXNlcjpwYXNz"],
    ["sent Basic dXNlcjpwYXNz", "dXNlcjpwYXNz"],
    // An Elastic key's own scheme, in a header, in JSON and on its own, in any case.
    ["Authorization: ApiKey ZWxhc3RpYzprZXk was refused", "ZWxhc3RpYzprZXk"],
    ['{"error":"bad","authorization":"ApiKey abcdwxyz"}', "abcdwxyz"],
    ["authorization=apikey abcdwxyz was refused", "abcdwxyz"],
    ["unable to authenticate with ApiKey ZWxhc3RpYzprZXk", "ZWxhc3RpYzprZXk"],
    ["password=opensesame was refused", "opensesame"],
    ['password: "opensesame"', "opensesame"],
    ["password: token: hunter2", "hunter2"],
    ["token: UGpOgvIiPGNQ was refused", "UGpOgvIiPGNQ"],
    ['{"error":"bad","accessToken":"aaaa1111","clientSecret":"bbbbcccc"}', "aaaa1111"],
  ];
  for (const [said, secret] of cases) {
    for (const from of ["hub", "tool"]) {
      const c = F.failureCopy(said, "Fallback", from);
      assert.ok(!c.summary.includes(secret), `${from} line: ${c.summary}`);
      assert.ok(!c.details.includes(secret), `${from} details: ${c.details}`);
    }
    assert.ok(!C.healthError({ last_health_error: said }).includes(secret), `Last error: ${said}`);
    assert.ok(!C.healthErrorDetails({ last_health_error: said }).includes(secret));
  }
  // A status word after a secret's name is no secret, and a word that only holds one is no name.
  assert.equal(F.redact("Token: expired"), "Token: expired");
  assert.equal(F.redact("tokenizer=fast"), "tokenizer=fast");
  assert.equal(F.redact("Authorization: ApiKey ZWxhc3RpYzprZXk was refused"), "Authorization: ApiKey ••• was refused", "the scheme stays, as Bearer does");
});

test("Review 2 P2-A: a sentence that goes on after a secret's name keeps its words, in the line and under Details", () => {
  const cases = [
    ["Failed to refresh token: connection refused", "connection refused"],
    ["Error: failed to get token: exit status 1", "exit status 1"],
    ["error: credentials: exec: executable aws failed with exit code 255", "exec: executable aws failed with exit code 255"],
    ["401: Missing or invalid bearer token", "invalid bearer token"],
    ["Basic authentication is not supported", "Basic authentication is not supported"],
    ["ApiKey authentication is not enabled", "ApiKey authentication is not enabled"],
    ["Missing ApiKey header", "Missing ApiKey header"],
    ["token: invalid_grant", "invalid_grant"],
    // A library's name, a vendor's code or a status has a digit, and is no secret; nor is a plan called Basic.
    ["failed to refresh token: oauth2: cannot fetch token: 400 Bad Request", "oauth2: cannot fetch token: 400 Bad Request"],
    ["failed to get token: x509: certificate signed by unknown authority", "x509: certificate signed by unknown authority"],
    ["refresh token: AADSTS70043: The refresh token has expired", "AADSTS70043: The refresh token has expired"],
    ["failed to get token: GitHub refused it", "GitHub refused it"],
    ["refresh token: ExpiredTokenException: sign in again", "ExpiredTokenException: sign in again"],
    ["credentials: ECONNREFUSED", "ECONNREFUSED"],
    ["Your Basic plan does not include this API", "Basic plan does not include this API"],
    ['WWW-Authenticate: Bearer realm="api", error="invalid_token"', 'Bearer realm="api", error="invalid_token"'],
  ];
  for (const [said, words] of cases) {
    assert.equal(F.redact(said), said, "nothing taken out");
    const c = F.failureCopy(said, "Fallback");
    assert.ok(`${c.summary}\n${c.details}`.includes(words), `${said}: ${JSON.stringify(c)}`);
    const p = { last_health_error: said };
    assert.ok(!`${C.healthError(p)}${C.healthErrorDetails(p)}`.includes("•••"), `Last error: ${C.healthError(p)}`);
  }
  assert.equal(F.failureCopy("Failed to refresh token: connection refused", "F").summary, "Failed to refresh token: connection refused");
});

test("a GitLab deploy token is taken out of a reason as a personal one is", () => {
  for (const start of ["glpat", "gldt"]) {
    const token = [start, "aB3_dE5-gH7_jK9-mN1p"].join("-");
    assert.equal(F.redact(`glab: ${token} was refused`), "glab: ••• was refused", start);
    const c = F.failureCopy(`GitLab refused ${token}.`, "Fallback");
    assert.ok(!`${c.summary}\n${c.details}`.includes("aB3_dE5"), `${start}: ${JSON.stringify(c)}`);
    assert.equal(F.redact(`a ${start}- prefix`), `a ${start}- prefix`, start);
  }
});

test("Review 2 m2: a long reason is read from its start, at once, and never cut through a word", () => {
  const N = 32 * 1024;
  const run = (s) => s.repeat(Math.ceil(N / s.length)).slice(0, N);
  F.failureCopy("warm up: token=abcd1234", "F");
  for (const s of ["_", "-_", "a_", "token_", "0123456789abcdef", "to a "].map(run)) {
    // The best of three: what is held is how the work grows, never how busy the machine is.
    const took = Math.min(...[0, 1, 2].map(() => { const t = performance.now(); F.failureCopy(s, "F"); return performance.now() - t; }));
    assert.ok(took < 50, `${s.slice(0, 12)}…: ${took.toFixed(1)} ms`);
  }
  // A secret across the cut goes whole: what is left of it is no longer known for one.
  const secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
  const cut = F.redact(`${"word ".repeat(F.REASON_MOST / 5 - 2)}${secret}`);
  assert.ok(cut.length <= F.REASON_MOST && !cut.includes("ghp_"), cut.slice(-40));
  assert.equal(F.failureCopy(`Token expired.\n${"x ".repeat(N)}`, "F").details.startsWith("Token expired."), true, "its start is kept");
});

test("Review 1 P2-2: the hub's plain words are said whole, and a vendor's login in a sentence is no terminal hint", () => {
  const whole = [
    ["Acme refused this API key. Check it was copied whole, or make a new one.", "Acme refused this API key. Check it was copied whole, or make a new one."],
    ["Burp Suite did not answer. Check it is up, then try again.", "Burp Suite did not answer. Check it is up, then try again."],
    ["Permission denied: Reminders", "Permission denied: Reminders"],
    ["Not allowed: Calendars", "Not allowed: Calendars"],
    ["Shopify login expired; sign in again.", "Shopify login expired; sign in again"],
    ["Linear login failed: bad key", "Linear login failed: bad key"],
  ];
  for (const [said, line] of whole) {
    assert.equal(F.failureCopy(said, "Fallback", "hub").summary, line, said);
    assert.equal(F.noisy(said), false, said);
  }
  assert.equal(C.healthError({ last_health_error: "Shopify login expired; sign in again." }), "Shopify login expired; sign in again", "never the fallback; its full stop taken off as every row's is");
  // The hub's own timeout is still said as the hub out of reach.
  assert.equal(F.failureCopy("Timeout: no answer from api.linear.app", "Fallback", "hub").summary, "Couldn't reach your hub. Try again.");
  // In a status list on one line, a `key: value` part says nothing alone; outside one, it is the sentence.
  assert.equal(F.failureCopy("github.com X Failed to log in to github.com account octo (default) - Active account: true - The token in GH_TOKEN is invalid. To log in, run: gh auth login", "F").summary, "The token in GH_TOKEN is invalid");
});

test("Review 1 M4: a log the hub kept on one line is read by its failure's own words", () => {
  const one = 'time=2026-12-22T10:00:01Z level=debug msg=starting time=2026-12-22T10:00:02Z level=error msg="401 Unauthorized: token expired"';
  assert.equal(F.failureCopy(one, "F").summary, "401 Unauthorized: token expired");
  assert.equal(C.healthError({ last_health_error: one }), "401 Unauthorized: token expired", "never the fallback");
  assert.equal(F.failureCopy("2026-12-22T10:00:01Z INFO dialing 2026-12-22T10:00:02Z ERROR connection refused by api.example.com", "F").summary, "Connection refused by api.example.com");
  assert.equal(F.failureCopy("time=2026-12-22T10:00:01Z level=info msg=ready", "Fallback").summary, "Fallback", "a log that only tells says nothing");
  assert.equal(F.logReason('level=error msg="bad \\"key\\""'), 'bad "key"');
});

test("Last error: a noisy check says its first plain line; Details holds the rest", () => {
  const p = { last_health_error: "╭──────╮\n│ Invalid API key │\n╰──────╯" };
  assert.equal(C.healthError(p), "Invalid API key");
  assert.equal(C.healthErrorDetails(p), "", "a frame around the one line says no more than it");
  const gh = { last_health_error: "github.com X Failed to log in to github.com account octo-work (default) - Active account: true - The token in GH_TOKEN is invalid. You are not logged into any GitHub hosts. To log in, run: gh auth login" };
  assert.equal(C.healthError(gh), "The token in GH_TOKEN is invalid", "a status list's host and fields are passed over");
  assert.match(C.healthErrorDetails(gh), /gh auth login/);
  assert.equal(C.healthErrorDetails({ last_health_error: "HTTP 503" }), "", "nothing more to say");
  assert.equal(C.healthErrorDetails({}), "");
});

test("a check that failed on its JSON is never said in the check's own terms: the sheet and the row use their own words", () => {
  for (const said of [
    "its test's JSON does not say `tokenValid` is true: it says false",
    "its test's JSON does not say `tokenValid` is true",
    "its test's JSON says nothing of `tokenValid`",
    "its test's JSON does not say `authenticated` is true: it says false",
    "its test did not print one JSON value",
    "its test output was truncated before it could be checked",
  ]) {
    const plain = !said.includes("JSON");
    const sheet = F.failureCopy(said, "Cloudflare did not accept the token.").summary;
    if (!plain) assert.equal(sheet, "Cloudflare did not accept the token.", said);
    const row = C.healthError({ last_health_error: said });
    if (!plain) assert.equal(row, C.HEALTH_ERROR_FALLBACK(), said);
    for (const line of [sheet, row]) assert.doesNotMatch(line, /JSON|tokenValid|authenticated|`/, said);
  }
});

test("Design polish: Details starts with the tool's own words, a list is a line an item, and it never repeats the line", () => {
  // The check's lead-in is the row's own news; a line that was frame alone leaves no gap.
  const cf = F.cleanDetails("its test failed:\n╭─ Error ─────╮\n│ Not valid.  │\n╰─────────────╯\n2026-12-22T09:14:03Z DEBUG cf: GET /verify -> 401");
  assert.equal(cf, "Error\nNot valid.\n2026-12-22T09:14:03Z DEBUG cf: GET /verify -> 401");
  assert.equal(F.cleanDetails("one\n\ntwo"), "one\n\ntwo", "a blank line the tool wrote stays");
  // gh's status list, its line ends made spaces by the record.
  const gh = "github.com X Failed to log in to github.com account octo-work (default) - Active account: true - The token in GH_TOKEN is invalid.";
  assert.equal(F.cleanDetails(gh), "github.com X Failed to log in to github.com account octo-work (default)\n- Active account: true\n- The token in GH_TOKEN is invalid.");
  assert.equal(F.cleanDetails("Bad key - Try again"), "Bad key - Try again", "one dash is a sentence's");
  // The same news with its lead-in or its full stop is no more than the line.
  for (const said of ["its test failed: Token expired.", "its test timed out after 30s", "Token expired."]) assert.equal(C.healthErrorDetails({ last_health_error: said }), "", said);
  assert.deepEqual(F.failureCopy("its test failed: token expired", "F"), { summary: "Token expired", details: "" }, "the lead-in is no part of the sheet's line either");
  assert.equal(F.failureCopy("its test failed: osascript: Not authorized to send Apple events to Notes.", "F").summary, "osascript: Not authorized to send Apple events to Notes", "a program keeps its own first letter");
});

test("a stack trace is never the line: no frame, nor a part of one (itm_01MAHAW26T6ESMWCB8HX8CNXGQ)", () => {
  const NODE = "at GetAddrInfoReqWrap.onlookup [as oncomplete] (node:dns:120:26)";
  const traces = [
    // Node and JavaScript.
    NODE,
    `    ${NODE}`,
    `Error: getaddrinfo ENOTFOUND api.example.invalid\n    ${NODE}`,
    `exit status 1: Error: getaddrinfo ENOTFOUND api.example.invalid\n    ${NODE}`,
    "at node:internal/timers:514:7",
    "at process.processTicksAndRejections (node:internal/process/task_queues:95:5)",
    "at async node:internal/deps/undici/undici:12:3",
    "at async Promise.all (index 0)",
    "at Object.<anonymous> (<anonymous>:1:1)",
    "at new Client (/app/a b/client.js:3:9)",
    "at eval (eval at run (/app/main.js:1:2), <anonymous>:1:1)",
    "at Array.map (<anonymous>)",
    "at file:///app/main.mjs:3:9",
    "(node:dns:120:26)",
    "node:internal/process/promises:12:3",
    // Python, with the source it quotes and what joins two traces.
    'Traceback (most recent call last):\n  File "/app/main.py", line 123, in <module>\n    run it - Now\n    ^^^^^^',
    'File "/app/main.py", line 123, in main',
    'Traceback (most recent call last): File "/app/main.py", line 3, in run rows[0] - Now go',
    "During handling of the above exception, another exception occurred:",
    // Go.
    "goroutine 1 [running]:\nmain.(*Server).Run(0xc000010000)\n\t/app/main.go:12 +0x1d\ncreated by net/http.(*Server).Serve in goroutine 1\n\t/usr/lib/go/server.go:33 +0x4c",
    // Rust.
    "stack backtrace:\n   0: rust_begin_unwind\n   1: 0x55d0c1 - std::panicking::begin\n   2: main\n             at src/main.rs:12:5",
    "0: crate::fn",
    "at src/main.rs:12:5",
    // Java.
    "at com.foo.Bar.baz(Bar.java:42)\n\tat java.base/java.lang.Thread.run(Thread.java:829)\n\t... 5 more",
    "at sun.Reflect.invoke(Native Method)",
  ];
  for (const said of traces) {
    for (const from of ["tool", "hub"]) assert.equal(F.failureCopy(said, "Fallback", from).summary, "Fallback", `${from}: ${said}`);
    // A row's line reads the record's text with its line ends made spaces.
    assert.doesNotMatch(C.healthError({ last_health_error: said.replace(/\s+/g, " ") }), /node:|onlookup|\.(?:js|py|go|rs|java):/, said);
  }
});

test("a plain message before or after a stack trace is still said, on its own lines or on one, and the trace is in Details", () => {
  const NODE = "    at GetAddrInfoReqWrap.onlookup [as oncomplete] (node:dns:120:26)\n    at node:internal/timers:514:7";
  for (const [said, line] of [
    [`Token expired\n${NODE}`, "Token expired"],
    [`Token expired.\n${NODE}`, "Token expired"],
    [`Token expired ${NODE.replace(/\s+/g, " ").trim()}`, "Token expired"],
    ["Access denied at run (/app/main.js:12:5) at main (/app/main.js:2:1)", "Access denied"],
    ['Traceback (most recent call last):\n  File "/app/main.py", line 3, in run\n    raise Refused(why)\nToken expired', "Token expired"],
    ["Token expired\n\ngoroutine 1 [running]:\nmain.main()\n\t/app/main.go:12 +0x1d", "Token expired"],
    ["Token expired\n\tat com.foo.Bar.baz(Bar.java:42)\n\t... 5 more", "Token expired"],
    ["Token expired\n   0: crate::fn\n             at src/main.rs:12:5", "Token expired"],
    ['time=2026-12-22T10:00:01Z level=error msg="Token expired at run (/app/main.js:12:5)"', "Token expired"],
  ]) {
    for (const from of ["tool", "hub"]) assert.equal(F.failureCopy(said, "Fallback", from).summary, line, `${from}: ${said}`);
  }
  // A tool's own code is said by the tool's words and not by the hub's, as with no trace; the trace stays, redacted.
  const dns = `Error: getaddrinfo ENOTFOUND gitlab.example.com\n${NODE}\n{"token":"glpat-abcdefghijklmnop1234"}`;
  const tool = F.failureCopy(dns, "Fallback");
  assert.equal(tool.summary, "Getaddrinfo ENOTFOUND gitlab.example.com");
  assert.equal(F.failureCopy(dns, "Fallback", "hub").summary, "Fallback");
  assert.match(tool.details, /onlookup \[as oncomplete\] \(node:dns:120:26\)\nat node:internal\/timers:514:7/);
  assert.doesNotMatch(tool.details, /glpat-/);
});

test("words that only look like a frame are still said", () => {
  for (const said of [
    "Refused at the login (HTTP 401)",
    "Closed at the usual time (UTC 10:30:15)",
    "No route to host at 10.0.0.1:443",
    "Your file is at line 12",
    "404: Not Found",
    "HTTP 503\n at the gateway",
  ]) {
    assert.equal(F.failureCopy(said, "Fallback").summary, said.replace(/\s+/g, " "));
  }
  // However long, a line of near frames is read at once.
  for (const s of ["at a ", "at a [as ", "at (", "a.a", "at x (a:1", "(a:1:"]) {
    const long = s.repeat(Math.ceil(F.REASON_MOST / s.length));
    const took = Math.min(...[0, 1, 2].map(() => { const t = performance.now(); F.failureCopy(long, "F"); return performance.now() - t; }));
    assert.ok(took < 50, `${s}…: ${took.toFixed(1)} ms`);
  }
});

// ------------------------------------------------------------------ the sheet, the profile's page and the area draw it

test("the sheet's fault, a needed tool's failure and a Mac's check draw the plain line with Details", () => {
  const SHEET = source(`${DIR}/SetupSheet.tsx`);
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  const PARTS = source(`${DIR}/parts.tsx`);
  assert.match(SHEET, /<FaultNote text=\{fault\(\)\} details=\{faultDetails\(\)\} \/>/);
  assert.match(SHEET, /if \(s === "working"\) raws\.clear\(\);/, "a new try lets the last one's Details go");
  assert.match(KINDS, /<FaultNote text=\{why\(\)\} details=\{x\.detailsOf\(why\(\)\)\} \/>/);
  assert.match(KINDS, /<FaultNote text=\{probeError\(\)\} details=\{x\.detailsOf\(probeError\(\)\)\} \/>/);
  // A disclosure inside a group, never inside a paragraph; its toggle a pill.
  assert.match(PARTS, /<div class="u-note fault um-int-fault">/);
  assert.match(PARTS, /<details class="um-int-why">/);
  const CSS = source("design/integrations.css");
  const toggle = CSS.slice(CSS.indexOf(".um-int-why-t {"), CSS.indexOf("}", CSS.indexOf(".um-int-why-t {")));
  assert.match(toggle, /border-radius: var\(--u-r-pill\)/, "the Details toggle is a pill");
  assert.doesNotMatch(CSS.slice(CSS.indexOf("A failure said plainly")), /border:\s*1px|inset 0 0 0 1px/, "no outline: a flat tone step");
  assert.match(source(`${DIR}/Profile.tsx`), /<ErrorDetailsRow details=\{healthErrorDetails\(props\.p\)\} \/>/);
  // Review 1 P2-3: both Last error rows of an integration's page (its Health, and a browser's pairing) fold Details.
  assert.equal((source(`${DIR}/Detail.tsx`).match(/<ErrorDetailsRow details=\{e\(\)\.details\} \/>/g) ?? []).length, 2);
  // Review 1 M5: Inbox's sign-in part folds them too, beside its plain line.
  const part = source("asks/ConnectPart.tsx");
  assert.match(part, /out\.push\(\["Last error", err, p \? healthErrorDetails\(p\) : ""\]\)/);
  assert.match(part, /<WhyDetails details=\{more\} \/>/);
  // Review 1 M7: the box takes the code type whole, and the keyboard reaches it to scroll.
  // Review 2 m5: but in a sheet, where the box is as tall as its words and the sheet scrolls, it is no stop.
  assert.match(PARTS, /<pre class="um-int-why-raw" tabindex=\{props\.whole \? undefined : 0\}/);
  assert.match(PARTS.slice(PARTS.indexOf("export function FaultNote")), /<span>\{props\.text\}<\/span>\s*<WhyDetails details=\{props\.details\} whole \/>/);
  assert.equal((PARTS.match(/<WhyDetails [^>]*whole \/>/g) ?? []).length, 1, "a page's and Inbox's still scroll");
  const raw = CSS.slice(CSS.indexOf(".um-int-why-raw {"), CSS.indexOf("}", CSS.indexOf(".um-int-why-raw {")));
  assert.match(raw, /font: var\(--u-t-code\);/);
  assert.doesNotMatch(raw, /font-size/);
  // Step 3: on the page's ground the toggle and box take the ground's control step (Light's paper); in a sheet the box
  // grows with the sheet's own scroll, never a scroller inside a scroller.
  assert.match(CSS, /\.um-int-err-x :is\(\.um-int-why-t, \.um-int-why-raw\) \{\s*background: var\(--u-control-g\);/);
  assert.match(CSS, /\.um-int-fault \.um-int-why-raw \{\s*max-height: none;\s*overflow: visible;/);
});

test("a Mac's permission check that failed in no words of its own says so, and Check again stays", () => {
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  const body = KINDS.slice(KINDS.indexOf("export function LocalKind"));
  assert.doesNotMatch(body, /x\.toolWords\(a\.reason, ""\)/, "never an empty line");
  assert.match(body, /const probeFailed = \(\) => `Couldn't check permissions for \$\{name\} on \$\{x\.hostName\(\)\}\./);
  // Step 3: a failed check puts Check again first (the primary), never under a Connect held off; Connect comes back
  // once the check answers.
  assert.match(body, /const stuck = \(\) => !!probeError\(\) && !ready\(\) && !notInstalled\(\);/);
  assert.match(body, /: stuck\(\) \? checkAgain : \{ label: "Connect", on: connectIt, disabled: !ready\(\) \}/);
  assert.match(body, /alt: \(\) => \(working\(x\) \|\| installing\(\) \|\| notAsked\(\) \|\| \(stuck\(\) && !pane\(\)\) \? null : notInstalled\(\) \? checkAgain : ready\(\) \? null : pane\(\) && paneError\(\) \? openIt\(\) : checkAgain\)/);
});

test("Design polish: a permission's state is on its row, and a check that failed never says it is not allowed", () => {
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  const body = KINDS.slice(KINDS.indexOf("export function LocalKind"));
  assert.match(body, /notInstalled\(\) \? \(notFound\(\) \? AUTH_STATE_WORD\.unchecked : "Install first"\) : allowed\(\)\[id\] \? "Allowed" : unknown\(\) \? AUTH_STATE_WORD\.unchecked : answered\(\) \? "Not allowed yet" : undefined/);
  assert.match(body, /if \(ready\(\) \|\| unknown\(\) \|\| notInstalled\(\)\) return "";/, "the fault's own way on stands alone, as Install & check does");
  // Review 2 m1: known only where the check passed or macOS refused it (driven in integrations-wave-b-setup.test.mjs).
  assert.match(body, /setAnswered\(a\.ok \|\| isPermissionReason\(a\.reason\)\);/);
  assert.match(body, /const unknown = \(\) => stuck\(\) && !answered\(\);/);
  assert.ok(body.indexOf("<FaultNote") < body.indexOf("<LRows"), "what went wrong comes first");
});

test("Design polish: flat tone steps, 44px to a finger, and the code on one plate", () => {
  const CSS = source("design/integrations.css");
  const rule = (sel, from = 0) => CSS.slice(CSS.indexOf(`${sel} {`, from), CSS.indexOf("}", CSS.indexOf(`${sel} {`, from)));
  assert.doesNotMatch(CSS, /\.um-int-setup-sheet \.u-sheet-f > \.u-btn:not\(\.pri\)/, "no ring round the foot's quiet buttons");
  assert.match(rule(".um-int-why-raw"), /background: var\(--u-step\);[\s\S]*font-variant-ligatures: none;/);
  assert.match(rule(".um-int-fault-b > span"), /overflow-wrap: anywhere;/, "a host the vendor's server chose never widens the sheet");
  assert.match(rule("\n.um-int-code"), /--u-step: var\(--u-panel\);[\s\S]*border-radius: var\(--u-r-panel\);\s*background: var\(--u-control\);/);
  assert.match(CSS, /\.um-int-why > \.um-int-why-t,\s*\.um-int-code > \.u-btn \{[^}]*height: 44px;[^}]*background-clip: padding-box;/);
  assert.ok(CSS.indexOf(".um-int-why > .um-int-why-t,") > CSS.indexOf(".um-int-err-x :is(.um-int-why-t, .um-int-why-raw)"), "after the ground's background, which sets the clip back");
  assert.match(rule("\n.um-int-code:has(> .um-int-code-v)"), /padding: 16px;/, "even room round a code");
  assert.match(rule("\n.um-int-code-wait"), /justify-content: space-between;/, "whom it waits on and how long it lasts, a fact on each edge");
  assert.match(rule("\n.um-int-code-wait > .um-int-say"), /margin-inline-start: auto;/, "the clock keeps its edge while a pasted code is checked");
});

// ------------------------------------------------------------------ Uber: the companion added for a called-off sheet goes

test("a companion added for a sign-in is taken back when the sheet is called off; one there before never is", async () => {
  const K = await loadTsx(`${DIR}/SetupKinds`);
  const gone = [];
  const remove = async (id) => (gone.push(id), { ok: true });
  assert.equal(await K.takeBackAdded(undefined, remove), false, "none added: nothing removed");
  assert.deepEqual(gone, []);
  assert.equal(await K.takeBackAdded("con_web", remove), true);
  assert.deepEqual(gone, ["con_web"]);
  assert.equal(await K.takeBackAdded("con_x", async () => { throw new Error("away"); }), false, "never throws");
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  const browser = KINDS.slice(KINDS.indexOf("function BrowserKind"), KINDS.indexOf("// ---", KINDS.indexOf("function BrowserKind")));
  assert.match(browser, /if \(made\?\.ok && asked\) addedHere = made\.output\.id;/, "only a connection this sheet's press made, none there as it opened");
  assert.match(browser, /cancel: \(\) => takeBackAdded\(addedHere, disconnect\),/);
});

// ------------------------------------------------------------------ a suggestion is Connected only once it is ready

test("Design polish: a card with nothing left to connect never asks to connect it", () => {
  const CARD = source(`${DIR}/ThreadSuggestCard.tsx`);
  assert.match(CARD, /pending\(\)\.length && !off\(\)\.length \? "pending"/, "connected and not ready: its own state");
  assert.match(CARD, /askOf\(off\(\)\.length \? off\(\) : all\(\)\)/, "asked of what is not connected alone");
  assert.match(CARD, /state\(\) === "pending" && !open\(\) && pending\(\)\.length === 1/, "its word is said once: on its row open, at the head folded");
  assert.match(CARD, /<span class="u-chip ue-kid-s" data-fault=/, "a state is a chip, a ready one's level plain words");
});

test("a suggested integration whose profiles are all Unchecked is listed with its word, never Connected", async () => {
  const S = await loadTsx(`${DIR}/ThreadSuggestCard`);
  const all = [{ id: "sentry" }, { id: "linear" }, { id: "github" }];
  const ready = new Set(["linear"]);
  const split = S.splitCard(all, new Set(["sentry", "linear"]), new Set(), (x) => ready.has(x.id));
  assert.deepEqual(split.on.map((x) => x.id), ["linear"]);
  assert.deepEqual(split.pending.map((x) => x.id), ["sentry"], "connected, not ready: pending");
  assert.deepEqual(split.off.map((x) => x.id), ["github"]);
  const made = S.splitCard(all, new Set(["sentry"]), new Set(["sentry"]), () => false);
  assert.deepEqual(made.on.map((x) => x.id), ["sentry"], "connected from this card: the record's word");
  // Ready is Settings' own reading: a connection with only an Unchecked profile is not ready.
  const sentry = byId("sentry") ?? byId("github");
  const k = { id: "con_1", integration_id: sentry.id, enabled: true };
  const h = C.health(sentry, k, [{ id: "ipr_1", name: "Work", auth_state: "unchecked", integration_id: sentry.id }], []);
  assert.equal(C.readyHealth(h), false);
  const CARD = source(`${DIR}/ThreadSuggestCard.tsx`);
  assert.match(CARD, /return !!h && readyHealth\(h\) && !h\.fault;/);
});

// ------------------------------------------------------------------ GitLab's device code and a QR's wayfinding

test("GitLab's browser way signs in with a device code, and the code's wait is said once, beside its clock", () => {
  const gitlab = BUNDLED_MANIFESTS.find((m) => m.id === "dev.pill.gitlab");
  assert.ok(gitlab, "gitlab is bundled");
  assert.equal(gitlab.auth.providers.find((w) => w.id === "browser")?.flow, "device_code");
  const manifest = JSON.parse(readFileSync(resolve(SRC, "../../../plugins/integrations/gitlab/pill-plugin.json"), "utf8"));
  const browser = manifest.auth.providers.find((w) => w.id === "browser");
  assert.equal(browser.oauth?.device_url, "https://{host}/oauth/authorize_device");
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  const device = KINDS.slice(KINDS.indexOf("function DeviceKind"), KINDS.indexOf("// ---", KINDS.indexOf("function DeviceKind")));
  assert.match(device, /<div class="um-int-code-wait">\s*<Show when=\{working\(x\) && !paste\.sent\(\)\}>\s*<Wait>Waiting for \{who\}\.<\/Wait>\s*<\/Show>\s*\{lasts\(\)\}\s*<\/div>/, "whom it waits on, then how long it lasts, right under the address");
  // Never at the foot, nor under the code on a phone, as well: a link with no code keeps those.
  assert.match(device, /status: \(\) => \(working\(x\) && ready\(\) && !found\(\)\.code && !paste\.sent\(\) && !phone\(\) \? <span class="um-int-foot-status">\{waiting\("Waiting…"\)\}<\/span> : null\)/);
  assert.match(device, /<Show when=\{phone\(\) && !found\(\)\.code && !paste\.sent\(\)\}>\s*<p class="um-int-qr-wait">\{waiting\(\)\}<\/p>/);
  // The address is said whole for a code, which is typed on another device; a Link phrase is approved in its app.
  assert.match(device, /const site = \(\) => \(link \? siteOf\(found\(\)\.url\) : pageOf\(found\(\)\.url\)\);/);
});

test("a QR's wayfinding is the manifest's own (`auth.scan_hint`), never one integration's words in the sheet", () => {
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  assert.doesNotMatch(KINDS, /x\.entry\.id === "wacli"/);
  assert.match(KINDS, /const where = \(x\.way\.scan_hint \?\? ""\)\.trim\(\);/);
  const wacli = BUNDLED_MANIFESTS.find((m) => m.id === "dev.pill.wacli");
  assert.equal(wacli.auth.scan_hint, "In WhatsApp, open Linked Devices and tap Link a Device.");
});

// ------------------------------------------------------------------ a keyless hosted server is reached before Connected

test("a hosted server with nothing to sign in to is made a profile and tested, never added untested (CoinGecko, Kiwi)", () => {
  const KINDS = source(`${DIR}/SetupKinds.tsx`);
  const none = KINDS.slice(KINDS.indexOf("function NoneKind"), KINDS.indexOf("// ---", KINDS.indexOf("function NoneKind")));
  assert.match(none, /const hosted = x\.entry\.tier === "remote";/);
  const branch = none.slice(none.indexOf("if (hosted) {"), none.indexOf("return;", none.indexOf("if (hosted) {")));
  assert.doesNotMatch(branch, /noProfile|noTest/, "a profile is made, and its test runs (the hub's handshake)");
  for (const id of ["coingecko", "kiwi"]) {
    const e = byId(id);
    if (e) assert.equal(e.tier, "remote", `${id} is a hosted server`);
  }
});
