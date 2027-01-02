// A hosted MCP server at the member's own address (`auth.remote_mcp_api_key.allow_custom_host`, Splunk's): the catalog
// says its server is the member's own, never a vendor host and never a template's brace; a template whose host is filled
// from a select (`{region.mcp}`) keeps its host for `serverHost`; and the sheet finishes and checks the address as the
// hub does (`https://` put in front of a bare one, `HTTPS://` read as `https://`, no slash at its end, the manifest's
// pattern matched whole), so what the sheet takes is what the hub's `check_profile_values_of` takes.
//
// Run with `node --test test/integrations-custom-host.test.mjs` (no page, no hub).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const DIR = "settings/integrations";
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import is `stub` but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__wch_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-wch-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const C = await load(`${DIR}/catalog`);
const T = await load(`${DIR}/types`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);
const F = await loadTsx(`${DIR}/SetupFields`, { "./catalog": C, "./types": T });
const A = await loadTsx(`${DIR}/AccessSheet`, { "./catalog": C, "../../ui": { str }, "../../shell/refusals": { plainWords: (r, f) => r || f } });
const D = await loadTsx(`${DIR}/Detail`, { "./catalog": C, "../../ui": { str }, "./AccessSheet": A });

test("Splunk's server is the member's own: no vendor host, never a brace", () => {
  const splunk = byId("splunk");
  assert.ok(splunk, "Splunk is in the bundled roster");
  assert.equal(splunk.tier, "remote");
  assert.equal(splunk.runs.customHost, true);
  assert.equal(splunk.runs.host, undefined, "no vendor host for a server at the member's own address");
  assert.equal(C.serverHost(splunk.runs.host, splunk.setup), "", "nothing to draw in a <code>");
  const mac = { id: "m", name: "Mac Studio", os: "macOS", connected: true, hub: false, sandboxes: false, screen: true };
  assert.equal(C.runsOn(splunk, { default_node_id: "m" }, [], [mac]), "Your server", "never the machine its connection names");
  assert.deepEqual(C.serverRow(splunk), { says: "Your server", address: false });
});

test("every other hosted server keeps its vendor host and words", () => {
  const bu = byId("browser-use-cloud");
  assert.equal(bu.runs.customHost, false);
  assert.equal(bu.runs.host, "api.browser-use.com");
  for (const e of CAT.filter((e) => e.id !== "splunk")) assert.equal(e.runs.customHost, false, e.id);
  // A host filled from a select's part stays a template for `serverHost` to fill (PayPal's `{environment.host}`).
  const paypal = byId("paypal");
  assert.match(paypal.runs.host ?? "", /^\{environment\.host\}$/);
  assert.equal(C.serverHost(paypal.runs.host, paypal.setup), "mcp.paypal.com");
  assert.equal(C.serverHost(paypal.runs.host, paypal.setup, { environment: "sandbox" }), "mcp.sandbox.paypal.com");
});

test("hostOf: a template naming an input a member types has no host; a select's part is kept", () => {
  assert.equal(C.hostOf("https://{endpoint}"), "");
  assert.equal(C.hostOf("https://{endpoint}", [{ fields: [{ name: "endpoint", type: "url" }] }]), "");
  assert.equal(C.hostOf("https://{server}/api/agent_builder/mcp", [{ fields: [{ name: "server", type: "url" }] }]), "");
  assert.equal(C.hostOf("https://{host}:{port}/services/mcp", [{ fields: [{ name: "host", type: "host", port: { name: "port", default: 8089 } }] }]), "");
  assert.equal(C.hostOf("https://{region.mcp}/mcp", [{ fields: [{ name: "region", type: "select", options: [] }] }]), "{region.mcp}");
  // A select of a later way in (`providers[]`) counts too.
  assert.equal(C.hostOf("https://mcp.{region.domain}/mcp", [{}, { fields: [{ name: "region", type: "select" }] }]), "mcp.{region.domain}");
  assert.equal(C.hostOf("https://{region}x}/mcp", [{ fields: [{ name: "region", type: "select" }] }]), "", "a stray brace");
  assert.equal(C.hostOf("https://api.browser-use.com/v3/mcp"), "api.browser-use.com");
  assert.equal(C.hostOf("https://acme.splunkcloud.com:8089/services/mcp"), "acme.splunkcloud.com:8089");
  // One typed name before a fixed domain is kept, for `serverHost`: a text field alone, before two names or more.
  const typed = (type) => [{ fields: [{ name: "subdomain", ...(type ? { type } : {}) }] }];
  assert.equal(C.hostOf("https://{subdomain}.bamboohr.com/api/mcp", typed()), "{subdomain}.bamboohr.com");
  assert.equal(C.hostOf("https://{subdomain}.bamboohr.com/api/mcp", typed("host")), "");
  assert.equal(C.hostOf("https://{subdomain}.com/mcp", typed()), "");
  assert.equal(C.hostOf("https://{subdomain}/mcp", typed()), "");
  assert.equal(C.hostOf("https://api.{subdomain}.com/mcp", typed()), "");
  assert.equal(C.hostOf(undefined), "");
  assert.equal(C.hostOf("not an address"), "");
});

test("a company's own subdomain is drawn once the hub would take what is typed, tidied, and not until then", () => {
  const bamboo = byId("bamboohr");
  assert.equal(bamboo.runs.customHost, false);
  const at = (subdomain) => C.serverHost(bamboo.runs.host, bamboo.setup, subdomain === undefined ? {} : { subdomain });
  assert.equal(at(), "");
  for (const typed of ["acme", " Acme ", "acme.bamboohr.com", "https://acme.bamboohr.com/home"]) assert.equal(at(typed), "acme.bamboohr.com", typed);
  for (const bad of ["", "a.b", "evil.com/", "acme@evil", "acme:1", "-acme", "acme-", "xn--acme-9qa", "a".repeat(64)]) assert.equal(at(bad), "", bad);
  // Until then the sheet and the page say it in words, never as code; once connected, the profile's own host is drawn.
  assert.match(source(`${DIR}/SetupKinds.tsx`), /words=\{host\(\) \? `This server runs outside Pill at \$\{host\(\)\}, [^`]*` : subdomain\(\) \? "This server runs outside Pill at your company's own address, /);
  assert.deepEqual(C.serverRow(bamboo), { says: "Hosted", address: false });
  assert.deepEqual(C.serverRow(bamboo, [{ fields: { subdomain: "acme" } }]), { says: "acme.bamboohr.com", address: true });
  assert.deepEqual(C.serverRow(bamboo, [{ fields: { subdomain: "acme" } }, { fields: { subdomain: "beta" } }]), { says: "2 servers", address: false });
  assert.equal(C.pinnedSubdomain(byId("splunk").runs.host, byId("splunk").setup), undefined);
  assert.equal(C.pinnedSubdomain("mcp.notion.com", {}), undefined);
});

test("a pasted company address is tidied to its subdomain, and anything else is refused before it is sent", () => {
  const bamboo = byId("bamboohr");
  const { input, domain } = C.pinnedSubdomain(bamboo.runs.host, bamboo.setup);
  assert.deepEqual([input, domain], ["subdomain", ".bamboohr.com"]);
  const field = bamboo.setup.fields.find((f) => f.name === input);
  const tidy = (v) => F.tidyValue(field, v, domain);
  const miss = (v) => F.fieldMiss(field, tidy(v));
  for (const typed of ["acme", "Acme", "  acme\n", "acme.bamboohr.com", "ACME.BambooHR.com", "https://acme.bamboohr.com", "http://acme.bamboohr.com/", "https://acme.bamboohr.com/home?tab=1#top"]) {
    assert.equal(tidy(typed), "acme", typed);
    assert.equal(miss(typed), "", typed);
  }
  // Never made into a name it is not: another host, a user, a port, a deeper name.
  const refused = "That does not look like a company subdomain.";
  for (const bad of ["https://evil.com/acme", "acme.bamboohr.com.evil.com", "me@acme.bamboohr.com", "acme.bamboohr.com:8443", "a.acme.bamboohr.com", "evilbamboohr.com", "bamboohr.com", "ac me", "-acme", "ftp://acme.bamboohr.com"]) assert.equal(miss(bad), refused, bad);
  assert.equal(miss(".bamboohr.com"), "Type the company subdomain.");
  // Any other field is tidied as it was: the domain is given for that one input alone.
  assert.equal(F.tidyValue({ name: "client_id", label: "Client ID" }, " AbC "), "AbC");
  assert.match(source(`${DIR}/SetupFields.tsx`), /pinned\?\.input === d\.name \? pinned\.domain : undefined/);
});

test("the page draws 'Your server' for a server at the member's own address", () => {
  const detail = source(`${DIR}/Detail.tsx`);
  assert.match(detail, /const server = \(\) => serverRow\(e\(\), props\.profiles\);/);
  assert.match(detail, /<Show when=\{server\(\)\.address\} fallback=\{<LRow name="Server" value=\{server\(\)\.says\} \/>\}>/, "words, never in a <code>");
  // The roster keeps the flag (and nothing else of the key's spec).
  const gen = readFileSync(resolve(SRC, "../tools/gen-integrations-roster.mjs"), "utf8");
  assert.match(gen, /if \(a\.remote_mcp_api_key\?\.allow_custom_host === true\) w\.remote_mcp_api_key = \{ allow_custom_host: true \};/);
  const raw = BUNDLED_MANIFESTS.find((m) => m.id === "dev.pill.splunk");
  assert.deepEqual(raw.auth.remote_mcp_api_key, { allow_custom_host: true });
  assert.equal(raw.runtime.remote_mcp_url, "https://{endpoint}");
});

test("the sheet finishes and checks Splunk's address as the hub does", () => {
  const field = byId("splunk").setup.fields.find((f) => f.name === "endpoint");
  assert.equal(field.type, "url");
  const tidy = (v) => F.tidyValue(field, v);
  const miss = (v) => F.fieldMiss(field, tidy(v));
  // Both official forms, typed whole or bare, any case of scheme, a slash at the end.
  for (const [typed, kept] of [
    ["https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp", "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp"],
    [" acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp/ ", "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp"],
    ["HTTPS://acme.splunkcloud.com:8089/services/mcp", "https://acme.splunkcloud.com:8089/services/mcp"],
    ["splunk.example.com:8089/services/mcp", "https://splunk.example.com:8089/services/mcp"],
  ]) {
    assert.equal(tidy(typed), kept, typed);
    assert.equal(miss(typed), "", typed);
  }
  // Another scheme, another path, or a pattern matched only in part: refused before it is sent.
  for (const bad of [
    "http://acme.splunkcloud.com:8089/services/mcp",
    "ftp://acme.splunkcloud.com/services/mcp",
    "https://acme.splunkcloud.com/admin",
    "https://acme.splunkcloud.com:8089/services/mcp/../../admin",
    "https://evil.example.com/x?https://acme.splunkcloud.com:8089/services/mcp",
    "https://acme.splunkcloud.com:8089/services/mcp?x=1",
  ]) assert.notEqual(miss(bad), "", bad);
});

test("a field's pattern is matched whole, as the hub's check matches it", () => {
  const field = { name: "org", label: "Organization slug", pattern: "[a-z0-9-]+" };
  assert.equal(F.fieldMiss(field, "acme"), "");
  assert.notEqual(F.fieldMiss(field, "acme corp!"), "", "a part that matches is not the whole");
  assert.equal(F.fieldMiss({ name: "a", label: "A", pattern: "^[0-9]+$" }, "123"), "", "an anchored pattern alike");
  assert.notEqual(F.fieldMiss({ name: "a", label: "A", pattern: "a|b" }, "ab"), "", "alternation inside the group");
  assert.equal(F.fieldMiss({ name: "a", label: "A", pattern: "a|b" }, "b"), "");
});

// Review 1 P2-1: the hub names the member's field by its label when it refuses a custom-host address at save, in plain
// words, so the sheet shows the hub's own reason instead of the generic fallback.
test("a refused custom-host address reaches the member as the hub said it", async () => {
  const { plainWords } = await load("shell/refusals");
  const fallback = "Splunk did not connect.";
  for (const said of [
    "Splunk's profile: MCP server URL points at a private, loopback or link-local address: Pill only calls a public server",
    "Splunk's profile: MCP server URL names a host on this machine or its network: give its full public name",
    "Splunk's profile: MCP server URL writes its host as a number: give its name, or a plain public address",
    "Splunk's profile: MCP server URL has a dot or an empty piece in its path",
  ]) {
    assert.equal(plainWords(said, fallback), said, said);
  }
  // The manifest's key, as before, still falls back.
  assert.equal(plainWords("Splunk's profile: runtime.remote_mcp_url points at a private address", fallback), fallback);
});

// Step 3 P1-4: a long address a profile's row ends with (its MCP server URL) is cut short inside the row's end, never
// drawn back over the row's name on a phone or a tablet, and its whole value is the code's title.
test("a profile's long MCP server URL is cut short with its whole value as the title", () => {
  const css = readFileSync(resolve(SRC, "design/settings2.css"), "utf8");
  const rule = /\.us-row-e > code \{([^}]*)\}/.exec(css)?.[1] ?? "";
  for (const decl of ["min-width: 0", "max-width: 100%", "overflow: hidden", "text-overflow: ellipsis", "white-space: nowrap"]) assert.ok(rule.includes(decl), decl);
  const profile = source(`${DIR}/Profile.tsx`);
  assert.match(profile, /<code title=\{f\.value\}>\{f\.value\}<\/code>/);
  assert.match(profile, /<code title=\{h\(\)\}>\{h\(\)\}<\/code>/);
});

// Step 3 P2-3: the token field says where an encrypted token is made, from the manifest through the roster.
test("Connect Splunk's token field says where an encrypted token is made", () => {
  const roster = source(`${DIR}/roster.gen.ts`);
  assert.ok(roster.includes('"hint":"Create in Splunk MCP Server → Settings → Encrypted Tokens (standard REST tokens return 403)."'));
});
