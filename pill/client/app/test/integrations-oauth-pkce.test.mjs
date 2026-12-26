// A program's own OAuth sign-in run by the hub (`oauth_pkce` with `auth.oauth.token_env`): Email's Google and
// Microsoft ways, Zoho Cliq, and the `stdio_mcp` servers Google Analytics and Google Search Console. Which ways the sheet signs in through the hub (`hubSignIn`, the roster's `hub_signin`),
// that the sheet runs the hub's sign-in with the program added first and tested after, that the member's own client is
// shown the addresses to allow, and that lowering such a profile's level asks first (it signs it out). No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const PLUGINS = resolve(HERE, "../../../plugins/integrations");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const KINDS = source("settings/integrations/SetupKinds.tsx");
const PROFILE = source("settings/integrations/Profile.tsx");
const ROSTER = source("settings/integrations/roster.gen.ts");

const types = await load("settings/integrations/catalog");
const manifest = (folder) => JSON.parse(readFileSync(resolve(PLUGINS, folder, "pill-plugin.json"), "utf8"));
const rosterOf = (id) => {
  const line = ROSTER.split("\n").find((l) => l.includes(`"id":"${id}"`));
  assert.ok(line, id);
  return JSON.parse(line.trim().replace(/,$/, ""));
};

test("Google Cloud and Firebase sign in one way, with a pasted code; the roster says it as their manifests do", () => {
  for (const id of ["gcp", "firebase"]) {
    const [m, own] = [rosterOf(`dev.pill.${id}`), manifest(id).auth];
    assert.deepEqual([m.auth.providers, m.auth.secrets, m.auth.fields], [undefined, undefined, undefined], `${id}: one way, no key and no field`);
    assert.ok(types.pastesCode(m.auth) && types.pastesCode(own), id);
    assert.deepEqual([m.auth.login_stdin_code, m.auth.login_complete_args], [own.login_stdin_code, own.login_complete_args], id);
    assert.equal(types.withoutCodeWays(m), null, `${id}: its one way left out, there is none, so it is not listed`);
  }
});

test("on a hub from before pasted codes, a way that needs one is left out where there are others", () => {
  const code = { id: "b", name: "Account", flow: "oauth_pkce", login_stdin_code: true };
  const key = { id: "a", name: "Key", note: "A key", flow: "api_key_guided", secrets: [{ name: "key" }] };
  const two = { id: "x", name: "X", auth: { providers_label: "How to connect", legacy_provider: "a", providers: [code, key] } };
  const old = types.withoutCodeWays(two);
  assert.deepEqual(old.auth, { flow: "api_key_guided", secrets: key.secrets }, "one way, naming no provider");
  // Laid over that hub's own manifest (its flow beside the roster's providers): the same one way.
  assert.deepEqual(types.withoutCodeWays({ ...two, auth: { ...two.auth, flow: "api_key_guided", secrets: key.secrets } }).auth, old.auth);
  assert.equal(two.auth.providers.length, 2, "the manifest given is left as it was");
  const aws = rosterOf("dev.pill.aws");
  assert.equal(types.withoutCodeWays(aws), aws, "no way of its needs one");
  const three = types.withoutCodeWays({ id: "x", name: "X", auth: { providers_label: "How to connect", legacy_provider: "a", providers: [{ id: "a", flow: "api_key_guided" }, { id: "b", flow: "oauth_pkce", login_stdin_code: true }, { id: "c", flow: "device_code" }] } });
  assert.deepEqual([three.auth.providers.map((p) => p.id), three.auth.legacy_provider], [["a", "c"], "a"]);
  const only = { id: "x", name: "X", auth: { providers_label: "How to connect", providers: [code, { ...code, id: "c", login_stdin_code: undefined, login_complete_args: ["login", "{code}"] }] } };
  assert.equal(types.withoutCodeWays(only), null, "every way needs one: no way in");
  const none = { id: "x", name: "X" };
  assert.equal(types.withoutCodeWays(none), none, "a manifest that signs in no way is as it is");
});

test("the hub signs in oauth_pkce ways with a token_env and no login of the program's own", () => {
  const hub = { flow: "oauth_pkce", oauth: { authorize_url: "https://accounts.example.com/auth", token_env: "EX_ACCESS_TOKEN" } };
  assert.equal(types.hubSignIn(hub), true);
  assert.equal(types.hubSignIn({ flow: "oauth_pkce", hub_signin: true }), true, "the roster's own word");
  assert.equal(types.hubSignIn({ ...hub, login_args: ["auth", "login"] }), false, "a program that signs itself in");
  // One finished with a pasted code: as the roster says it (no login_args) and as the hub's catalog does.
  for (const way of [{ flow: "oauth_pkce", login_stdin_code: true }, { flow: "oauth_pkce", login_args: ["login"], login_complete_args: ["login", "{code}"] }]) {
    assert.equal(types.pastesCode(way), true);
    assert.equal(types.hubSignIn(way), false);
  }
  for (const way of [hub, undefined, { flow: "oauth_pkce", login_args: ["login"] }, { flow: "oauth_pkce", login_stdin_code: false, login_complete_args: [] }, { flow: "device_code", login_stdin_code: true }, { flow: "device_code", login_complete_args: ["login", "--code", "{code}"] }]) assert.equal(types.pastesCode(way), false);
  assert.equal(types.hubSignIn({ flow: "oauth_pkce", oauth: { authorize_url: "https://accounts.example.com/auth" } }), false, "no token_env");
  assert.equal(types.hubSignIn({ ...hub, flow: "device_code" }), false);
  assert.equal(types.hubSignIn({ flow: "api_key_guided", hub_signin: true }), false, "only oauth_pkce");
  assert.equal(types.hubSignIn(undefined), false);
});

test("a sign-in that finishes by itself may still take a code (Fly.io), and never moves a kept key's profile to it", () => {
  const ways = (id) => Object.fromEntries((manifest(id).auth.providers ?? []).map((w) => [w.id, w]));
  const five = { flyctl: "api_token", railway: "api_token", netlify: "api_token", heroku: "api_token", planetscale: "service_token" };
  for (const [id, token] of Object.entries(five)) {
    const w = ways(id);
    assert.equal(types.mayPasteCode(w.browser), id === "flyctl", id);
    assert.equal(types.pastesCode(w.browser), false, `${id}: a code is never the only way on`);
    assert.deepEqual([types.keptApart(w[token], w.browser), types.keptApart(w.browser, w[token])], [true, true], `${id}: as the hub refuses to switch it`);
    assert.deepEqual([types.keptApart(w[token], w[token]), types.keptApart(w.browser, w.browser), types.keptApart(undefined, w.browser)], [false, false, false], id);
  }
  // Two ways that each keep a key are one profile's to switch between, as before.
  assert.equal(types.keptApart({ flow: "api_key_guided", secrets: [{ key: "A" }] }, { flow: "service_account_file", secrets: [{ key: "B" }] }), false);
  assert.deepEqual([types.mayPasteCode(undefined), types.mayPasteCode({ flow: "oauth_pkce", login_complete_args: ["login", "{code}"] }), types.mayPasteCode({ flow: "device_code", login_complete_args: [] })], [false, false, false]);
});

test("the roster marks Email's Google and Outlook ways, Google Analytics, Search Console, QuickBooks, Zendesk and Zoho Cliq, and no other way", () => {
  const email = rosterOf("dev.pill.emails");
  const marked = email.auth.providers.filter((w) => w.hub_signin).map((w) => w.id);
  assert.deepEqual(marked, ["google_oauth", "outlook_oauth"]);
  assert.deepEqual(email.auth.providers.map((w) => w.id), ["gmail", "google_oauth", "outlook_oauth", "outlook", "icloud", "fastmail", "custom"], "every app-password way kept, in its place");
  const cliq = rosterOf("dev.pill.zoho-cliq");
  assert.equal(cliq.auth.hub_signin, true);
  assert.equal(cliq.runtime.mode, "cli");
  assert.deepEqual(cliq.runtime.capability_tiers, ["read_only", "standard"]);
  assert.deepEqual(cliq.auth.fields[0].options.map((o) => o.value), ["us", "eu", "in", "au", "ca", "sa", "jp", "ae", "uk"]);
  assert.deepEqual(cliq.triggers.map((t) => t.id), ["messages.new", "chat.message"]);
  assert.deepEqual(cliq.triggers.slice(0, 1), [{ id: "messages.new", name: "New message", kind: "poll", poll_interval_secs: 30, description: "A new message in a chat or channel you are in." }]);
  const zendesk = rosterOf("dev.pill.zendesk");
  assert.equal(zendesk.auth.hub_signin, true);
  assert.deepEqual(zendesk.auth.fields.map((f) => f.name), ["subdomain", "client_id"], "a public client: no secret to type");
  // Every other built-in way is drawn as it was.
  const all = ROSTER.split("\n").filter((l) => l.trim().startsWith('{"id":"')).map((l) => JSON.parse(l.trim().replace(/,$/, "")));
  const others = all.flatMap((m) => [m.auth, ...(m.auth.providers ?? [])].filter((w) => w.hub_signin).map((w) => `${m.id}:${w.id ?? ""}`));
  assert.deepEqual(others.sort(), ["dev.pill.emails:google_oauth", "dev.pill.emails:outlook_oauth", "dev.pill.google-analytics:", "dev.pill.google-search-console:", "dev.pill.quickbooks:", "dev.pill.zendesk:", "dev.pill.zoho-cliq:"].sort());
  // A program that runs its own browser sign-in (vdirsyncer's Google) is not one.
  assert.ok(!rosterOf("dev.pill.vdirsyncer").auth.providers.find((w) => w.id === "google").hub_signin);
});

test("a way signed in with Pill's own client gives the member no address to allow", () => {
  const books = rosterOf("dev.pill.quickbooks").auth;
  assert.equal(books.oauth_redirect, "broker");
  assert.equal(types.brokered(books), true);
  assert.equal(types.hubSignIn(books), true);
  assert.deepEqual([books.fields.map((f) => f.name), books.secrets], [["environment"], undefined], "no client ID or secret is asked for");
  // A plugin's own manifest, as the hub answers it.
  assert.equal(types.brokered({ flow: "oauth_pkce", oauth: { broker_url: "https://broker.example.com/x" } }), true);
  assert.equal(types.hubSignIn({ flow: "oauth_pkce", oauth: { discovery_url: "https://x.example.com/d", token_env: "X" } }), true);
  for (const w of [undefined, rosterOf("dev.pill.zoho-cliq").auth, rosterOf("dev.pill.emails").auth.providers.find((p) => p.id === "google_oauth")]) assert.equal(types.brokered(w), false);
});

test("no secret or token variable reaches the sheet, and the manifests agree with the roster", () => {
  for (const [folder, id] of [["emails", "dev.pill.emails"], ["zoho-cliq", "dev.pill.zoho-cliq"]]) {
    const line = ROSTER.split("\n").find((l) => l.includes(`"id":"${id}"`));
    for (const word of ["token_env", "ZOHO_CLIQ_ACCESS_TOKEN", "HIMALAYA_OAUTH_CLIENT_SECRET", "ZOHO_CLIQ_CLIENT_SECRET", "token_url", "authorize_url"]) {
      assert.ok(!line.includes(word), `${id} carries ${word}`);
    }
    const m = manifest(folder);
    const ways = m.auth.providers ?? [m.auth];
    for (const w of ways.filter((w) => w.flow === "oauth_pkce")) assert.ok(w.oauth.token_env && w.oauth.client_secret === "{client_secret}", `${folder}:${w.id}`);
  }
});

test("Google Analytics and Search Console: a stdio_mcp server signed in through the member's own Desktop client, no key file", () => {
  const PERSONAL = "https://console.cloud.google.com/auth/overview/personal?clientType=desktop";
  for (const [folder, scope, tool] of [
    ["google-analytics", "https://www.googleapis.com/auth/analytics.readonly", "get_account_summaries"],
    ["google-search-console", "https://www.googleapis.com/auth/webmasters.readonly", "list_sites"],
  ]) {
    const m = manifest(folder);
    const r = rosterOf(`dev.pill.${folder}`);
    assert.equal(r.runtime.mode, "stdio_mcp", folder);
    assert.deepEqual(r.runtime.capability_tiers, ["read_only"], folder);
    // What the hub is told: Google's credentials file, a loopback return, reading alone, no access of the client's added.
    const o = m.auth.oauth;
    assert.deepEqual([o.token_env, o.token_format, o.redirect, o.client_id, o.client_secret], ["GOOGLE_APPLICATION_CREDENTIALS", "google_authorized_user_file", "loopback", "{client_id}", "{client_secret}"], folder);
    assert.deepEqual(o.scopes, { read_only: [scope] }, folder);
    assert.deepEqual(o.extra_params, { access_type: "offline", prompt: "consent", include_granted_scopes: "false" }, folder);
    assert.equal(m.auth.test_mcp_tool.name, tool, folder);
    // What the sheet draws: the client's ID and secret (sealed, asked for), the loopback address, the hub's sign-in.
    assert.equal(types.hubSignIn(r.auth), true, folder);
    assert.equal(types.cliRedirect(r.auth, "https://hub.example.com", "/oauth/remote-mcp/callback"), "http://127.0.0.1:51180/", folder);
    assert.deepEqual(r.auth.fields.map((f) => [f.name, f.label, f.create_url]), [["client_id", "OAuth client ID", PERSONAL]], folder);
    assert.deepEqual(r.auth.secrets.map((s) => [s.name, s.label, s.kind ?? "text", s.required]), [["client_secret", "OAuth client secret", "text", true]], folder);
    assert.equal(new RegExp(r.auth.fields[0].pattern).test(r.auth.fields[0].placeholder), true, folder);
    // Four steps of one sentence, the APIs one press away, a personal and a work account each with its own page, and the
    // button named as it reads; a client made for an AI agent is Google Workspace's alone.
    assert.deepEqual(r.setup_steps.map((s) => s.url?.replace(/apiid=.*/, "apiid=")), ["https://console.cloud.google.com/flows/enableapi?apiid=", PERSONAL, "https://console.cloud.google.com/auth/clients", undefined], folder);
    for (const s of r.setup_steps) assert.doesNotMatch(s.text, /\. [A-Z]|[Pp]ress |127\.0\.0\.1|redirect/i, `${folder}: one sentence, and nothing to register`);
    assert.match(r.setup_steps[1].text, /personal account.*Personal Mode.*Desktop OAuth client/, folder);
    assert.match(r.setup_steps[2].text, /Workspace work account.*Audience Internal.*Desktop OAuth client/, folder);
    assert.match(r.setup_steps[3].text, new RegExp(`click Continue to ${r.name}\\.$`), folder);
    // One client for the two that call Google's ordinary APIs, said where it is asked for.
    const other = folder === "google-analytics" ? "Google Search Console" : "Google Analytics";
    assert.match(r.auth.fields[0].hint, new RegExp(`^Reuse one from ${other} in the same Google Cloud project, but not Google Workspace's\\.$`), folder);
    assert.doesNotMatch(JSON.stringify(r), /Calendar & Contacts/, `${folder}: names nothing that is held back`);
    assert.equal(r.setup_url, PERSONAL, folder);
    // A client from before the steps were drawn: the API to turn on is said beside the client's link.
    assert.match(r.auth.fields[0].create_note, /Turn on the Google .* API in its project\.$/, folder);
    const line = ROSTER.split("\n").find((l) => l.includes(`"id":"dev.pill.${folder}"`));
    for (const word of ["service account", "service_account", "serviceaccounts", "isAgent", "GOOGLE_APPLICATION_CREDENTIALS", "GOOGLE_OAUTH_CLIENT_SECRET", "token_format"]) assert.ok(!line.toLowerCase().includes(word.toLowerCase()), `${folder} carries ${word}`);
  }
});

test("the sheet runs the hub's sign-in for such a way, the program added first and tested after", () => {
  assert.match(KINDS, /function OauthKind\(p: \{ x: Setup \}\): JSX\.Element \{\n(\s*\/\/.*\n)*\s*if \(hubSignIn\(p\.x\.way\)\) return <RemoteKind x=\{p\.x\} cli \/>;/);
  const kind = KINDS.slice(KINDS.indexOf("function RemoteKind("), KINDS.indexOf("// ------------------------------------------------------------------ browser_session"));
  const install = kind.indexOf("await x.install()");
  const connection = kind.indexOf("await x.connection()");
  const start = kind.indexOf("remoteMcpOauthStart(");
  const tested = kind.indexOf("profileTest(x.entry.id, made.id, x.host())");
  assert.ok(install > 0 && install < connection && connection < start && start < tested, "install, connection, sign-in, test");
  assert.match(kind, /if \(cli\) \{\n\s+const added = await x\.install\(\);/, "the program put on its machine at every sign-in, a sign-in again too");
  assert.match(kind, /if \(cli && !x\.conn\(\)\?\.default_node_id && x\.host\(\)\) \{\n\s+const placed = await updateConnection\(\{ connection: k\.id, default_node: x\.host\(\) \}\);/, "a profile moved from a hosted sign-in gets its machine");
  assert.match(kind, /if \(cli\) return brokered\(x\.way\) \? \[\] : \[cliRedirect\(x\.way, hubCallbackOrigin\(\), REMOTE_MCP_CALLBACK_PATH\)\];/, "the one address the hub sends, alone");
  assert.match(kind, /redirects\(\)\.length === 1 \? "Redirect URI" : "Redirect URIs"/, "one address, said as one");
  assert.match(kind, /<Show when=\{!cli\}>\s*<div class="um-int-f" data-k="whose">/, "no closed-server line for Pill's own program");
});

test("a Desktop client is shown its steps and no redirect address; every other client of the member's own keeps one", () => {
  // A line of its own, over the address the hub sends: Google's page for a Desktop client has no field to put one in.
  assert.match(KINDS, /if \(cli && pagesOf\(x\.way\)\.some\(\(u\) => readyMade\(u, undefined\)\)\) return \[\];\n\s*\/\/[^\n]*\n\s*if \(cli\) return brokered\(x\.way\) \? \[\] : \[cliRedirect\(/);
  assert.doesNotMatch(KINDS, /Allow this in your app's settings/);
  const desktop = (w) => [...(w.fields ?? []), ...(w.secrets ?? [])].some((d) => /[?&]clientType=desktop(?:&|$)/.test(d.create_url ?? ""));
  const ways = ROSTER.split("\n").filter((l) => l.trim().startsWith('{"id":"')).map((l) => JSON.parse(l.trim().replace(/,$/, ""))).flatMap((m) => [m.auth, ...(m.auth.providers ?? [])].filter((w) => w.hub_signin).map((w) => [`${m.id}:${w.id ?? ""}`, desktop(w)]));
  assert.deepEqual(ways.filter(([, d]) => d).map(([id]) => id).sort(), ["dev.pill.google-analytics:", "dev.pill.google-search-console:"]);
});

test("\"Can do\" says what Google's Read-only programs read, in words: never the scope, nor the level again", () => {
  for (const id of ["google-analytics", "google-search-console"]) {
    const { permissions } = rosterOf(`dev.pill.${id}`).auth;
    assert.deepEqual(Object.keys(permissions), ["read_only"], id);
    assert.ok(permissions.read_only.length >= 2, `${id}: a list, not one line`);
    for (const line of permissions.read_only) assert.doesNotMatch(line, /googleapis|\.readonly|read[- ]only|^Reads only$/i, `${id}: ${line}`);
  }
});

test("the redirect shown is the one the hub sends: loopback where pinned or where no vendor takes the hub's name", () => {
  const PATH = "/oauth/remote-mcp/callback";
  const google = rosterOf("dev.pill.emails").auth.providers.find((w) => w.id === "google_oauth");
  const outlook = rosterOf("dev.pill.emails").auth.providers.find((w) => w.id === "outlook_oauth");
  assert.equal(google.oauth_redirect, "loopback", "Google's Desktop clients take loopback alone");
  assert.equal(types.cliRedirect(google, "https://hub.example.com", PATH), "http://127.0.0.1:51180/");
  assert.equal(types.cliRedirect(outlook, "https://hub.example.com", PATH), "https://hub.example.com/oauth/remote-mcp/callback");
  for (const origin of ["https://hub.tail", "https://hub.local", "https://box.internal", "https://single"]) assert.equal(types.cliRedirect(outlook, origin, PATH), "http://127.0.0.1:51180/", origin);
  assert.equal(types.cliRedirect(outlook, "http://127.0.0.1:8790", PATH), "http://127.0.0.1:8790/oauth/remote-mcp/callback", "on this machine");
  assert.equal(types.cliRedirect(outlook, undefined, PATH), "http://127.0.0.1:51180/");
  assert.equal(types.cliRedirect(outlook, "http://192.168.1.4:8790", PATH), "http://127.0.0.1:51180/", "a screen the callback cannot sit on: pasted back");
  for (const origin of ["https://192.168.1.4", "https://10.0.0.1:8443", "https://pill.example.com.", "https://pill..example.com", "https://-bad.example.com", "https://user@hub.example.com", "https://hub.example.com/path"]) {
    assert.equal(types.cliRedirect(outlook, origin, PATH), "http://127.0.0.1:51180/", `${origin}: the hub's callback cannot sit there`);
  }
  assert.equal(types.cliRedirect(outlook, "https://hub.example.com:8443", PATH), "https://hub.example.com:8443/oauth/remote-mcp/callback", "a port of its own");
});

test("an expired program sign-in shows the hub's own reason alone, never a test's output", () => {
  assert.match(PROFILE, /HUB_SIGN_OUT_REASONS = \["Sign-in ended, sign in again", "Level lowered, sign in again"\]/);
  assert.match(PROFILE, /hubSignIn\(wayOf\(\{ setup: e\.setup \}, p\)\) && HUB_SIGN_OUT_REASONS\.includes\(reason\) \? reason : ""/);
});

test("lowering such a profile's level asks first: it signs it out", () => {
  assert.match(PROFILE, /=== "remote_mcp_oauth" \|\| hubSignIn\(wayOf\(e, p\)\)/);
});
