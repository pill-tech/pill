// Two shared parts of the sign-in sheet, each drawn from the components themselves with no page (their JSX read as a
// tree, the kit stood in for): a page whose address waits on a field says which field, beside the page's own note and in
// the numbered steps alike; and a
// hosted server whose Read-only is Pill's alone says that its sign-in may ask for more. The last reads what the bundled
// roster keeps of `auth.remote_mcp_oauth`, held here to every manifest.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const PLUGINS = resolve(HERE, "../../../plugins/integrations");
const DIR = "settings/integrations";
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

// ------------------------------------------------------------------ the components, drawn as a tree

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () {} : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx`: each element is `{ t, p, kids }`, every import is `stub` but those named in `real`. */
async function loadTsx(rel, real) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__isp_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-isp-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = (t, p, ...kids) => ({ t, p: p ?? {}, kids }); const __F = "fragment";\n${body}`);
  return import(pathToFileURL(out).href);
}

const Show = function Show() {};
const For = function For() {};
const Facts = function Facts() {};
const signal = (v) => {
  let s = v;
  return [() => s, (n) => (s = typeof n === "function" ? n(s) : n)];
};
const solid = { Show, For, createSignal: signal, createMemo: (f) => f, createEffect: () => {}, onCleanup: () => {} };

/** Every element drawn, in order, with the text under it; `Show` and `For` as Solid draws them. */
function draw(node) {
  const seen = [];
  const walk = (n) => {
    if (n === stub || n == null || typeof n === "boolean") return "";
    if (Array.isArray(n)) return n.map(walk).join("");
    if (typeof n !== "object") return String(n);
    const { t, p, kids } = n;
    if (t === Show) return p.when ? walk(kids.map((k) => (typeof k === "function" ? k(() => p.when) : k))) : walk(p.fallback);
    if (t === For) return walk((p.each ?? []).map((e, i) => kids[0](e, () => i)));
    if (t === stub) return walk(kids.filter((k) => typeof k !== "function"));
    const el = { is: typeof t === "string" ? t : t.name, class: p.class ?? "", p, text: "" };
    seen.push(el);
    if (typeof t === "function" && t !== Facts) el.text = walk(t({ ...p, children: kids }));
    else el.text = walk(kids);
    return el.text;
  };
  walk(node);
  return seen;
}

const C = await load(`${DIR}/catalog`);
const T = await load(`${DIR}/types`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const F = await loadTsx(`${DIR}/SetupFields`, { "solid-js": solid, "./catalog": C, "./types": T, "../../kit": { Facts } });
const authOf = (id) => BUNDLED_MANIFESTS.find((m) => m.folder === id).auth;

// ------------------------------------------------------------------ a page whose address waits on a field

/** What a way's steps say with these values typed: the sentences beside its pages, and the links. */
const where = (way, values = {}) => {
  const all = draw(F.Inputs({ way, ways: null, name: "It", who: "It", values: () => values, setValue: () => {}, level: () => "read_only", can: () => null, ref: () => {} }));
  return { says: all.filter((e) => e.class === "um-int-say").map((e) => e.text), links: all.filter((e) => e.class === "um-int-link").map((e) => e.p.href) };
};

test("a page whose address waits on a field says which, beside the page's own note; typed, the link takes its place", () => {
  const note = "Under Access tokens, give it a name, pick its permissions and choose Generate token.";
  assert.deepEqual(where(authOf("forgejo")), { says: ["Type the server address above first.", note], links: [] });
  assert.deepEqual(where(authOf("forgejo"), { server: "git.example.com" }), { says: [note], links: ["https://git.example.com/user/settings/applications"] });
});

test("every built-in page named over a field that waits on an empty one says so, whether or not it has a note", () => {
  const waits = new Set();
  for (const m of BUNDLED_MANIFESTS)
    for (const way of [m.auth, ...(m.auth.providers ?? [])]) {
      for (const step of F.stepsOf(way.fields ?? [], way.secrets ?? [])) {
        // `{server}`, or a chosen option's own part (`{region.app}`).
        const name = step.url.match(/\{([a-z][a-z0-9_]*)(?:\.[a-z][a-z0-9_]*)?\}/)?.[1];
        if (!name) continue;
        const on = (way.fields ?? []).find((f) => f.name === name);
        assert.ok(on, `${m.folder}: ${step.url} names no field of its own`);
        waits.add(m.folder);
        const asked = { ...way, fields: [on, ...way.fields.filter((f) => f !== on)] };
        const { says, links } = where(asked);
        const label = (on.label ?? on.name).replace(/\s*\(optional\)$/i, "");
        assert.ok(says.includes(`Type the ${F.noun(label)} above first.`), `${m.folder}: ${says.join(" | ")}`);
        if (step.note) assert.ok(says.includes(step.note), `${m.folder}: its note is kept`);
        assert.ok(!links.some((l) => l.includes("{")), `${m.folder}: no link with a name left in it`);
        // One that starts filled in (a region, gitlab.com) has its page from the start.
        const start = on.default ?? (on.type === "select" ? on.options?.[0]?.value : undefined);
        if (start === undefined) continue;
        const filled = where(asked, { [name]: String(start) });
        assert.ok(filled.links.length && !filled.says.some((s) => /above first/.test(s)), `${m.folder}: ${JSON.stringify(filled)}`);
      }
    }
  for (const id of ["forgejo", "nextcloud-files", "planetscale", "zendesk", "pagerduty", "zoho-cliq"]) assert.ok(waits.has(id), `${id}: its page waits on a field`);
});

test("a page with no note says the field alone, and one that waits on nothing says only its note", () => {
  const way = (create_url, create_note) => ({ flow: "api_key_guided", fields: [{ name: "sub", label: "Subdomain" }], secrets: [{ name: "key", label: "API token", create_url, create_note }] });
  assert.deepEqual(where(way("https://{sub}.example.com/keys")), { says: ["Type the subdomain above first."], links: [] });
  assert.deepEqual(where(way("https://{sub}.example.com/keys"), { sub: "acme" }), { says: [], links: ["https://acme.example.com/keys"] });
  assert.deepEqual(where(way("https://example.com/keys", "Choose New.")), { says: ["Choose New."], links: ["https://example.com/keys"] });
});

// ------------------------------------------------------------------ the hosted sign-in, before it is pressed

/** `RemoteKind` drawn at rest. `hub`: the hub's own address the callback sits at, or none. */
async function remote({ way, level = "read_only", cli = false, hub = "https://hub.example.com", steps = [], values = {}, guided = false, again }) {
  const api = { REMOTE_MCP_CALLBACK_PATH: "/oauth/remote-mcp/callback", REMOTE_MCP_PASTE_REDIRECT: "http://127.0.0.1:51180/", hubCallbackOrigin: () => hub };
  const K = await loadTsx(`${DIR}/SetupKinds`, { "solid-js": solid, "./catalog": C, "./types": T, "./api": api, "./SetupFields": { waitsOn: F.waitsOn, permissionsOf: F.permissionsOf, asksAnything: () => guided, Inputs: ({ guide }) => guide?.() ?? null }, "../../kit": { Facts } });
  const x = { vendor: "Attio", who: "Attio", entry: { id: "attio", name: "Attio", runs: { host: "" }, setupStepItems: steps }, way, ways: null, provider: "", stage: () => "idle", values: () => values, level: () => level, hostName: () => "Mac", use: () => {}, pressed: () => {}, again, Can: (p) => (again ? null : [{ t: "i", p: { class: "can" }, kids: ["Can do"] }, p?.note?.level === level ? p.note.draw() : null]) };
  const all = draw(K.RemoteKind({ x, cli }));
  return { K, says: all.filter((e) => e.class === "um-int-say").map((e) => e.text), links: all.filter((e) => e.class === "um-int-link").map((e) => e.p.href), wrap: all.find((e) => e.class === "um-int-can-wrap"), notes: all.filter((e) => /um-int-ro-note/.test(e.class)).map((e) => e.text) };
}

test("a numbered step whose page waits on a field says which; typed, its link takes the place", async () => {
  const { setupStepItems: steps } = C.toEntry(BUNDLED_MANIFESTS.find((m) => m.folder === "zendesk"));
  const zendesk = { way: authOf("zendesk"), cli: true, guided: true, steps };
  const empty = await remote(zendesk);
  assert.deepEqual([empty.says, empty.links], [["Type the subdomain above first."], []], "said once, in the step that opens the page");
  const typed = await remote({ ...zendesk, values: { subdomain: "acme" } });
  assert.deepEqual([typed.says, typed.links], [[], ["https://acme.zendesk.com/admin/apps-integrations/apis/oauth-clients"]]);
});

test("waitsOn: only an empty field the address names, by its whole name", () => {
  const f = [{ name: "site", label: "Site" }, { name: "site_id", label: "Subdomain" }];
  assert.equal(F.waitsOn("https://{site_id}.example.com", f, {}), "Type the subdomain above first.", "never another field its name starts with");
  assert.equal(F.waitsOn("https://{site.host}/x", f, {}), "Type the site above first.");
  assert.equal(F.waitsOn("https://{site}.example.com", f, { site: "a" }), "");
  assert.equal(F.waitsOn("https://example.com", f, {}), "");
  assert.equal(F.waitsOn(undefined, f, {}), "");
});

test("Read-only held by Pill alone says its sign-in may ask for more, under Can do and nowhere else", async () => {
  const says = "Sign-in may ask for write access. Pill blocks writes.";
  for (const id of ["attio", "notion", "ashby"]) {
    const on = await remote({ way: authOf(id) });
    assert.deepEqual(on.notes, [says], id);
    assert.equal(on.wrap.text, `Can do${says}`, `${id}: with Can do, in one part`);
  }
  assert.deepEqual((await remote({ way: authOf("attio"), level: "standard" })).notes, []);
  assert.deepEqual((await remote({ way: authOf("attio"), level: "admin" })).notes, []);
  assert.deepEqual((await remote({ way: authOf("attio"), level: null })).notes, []);
  for (const id of ["slack", "monarch", "xero", "amplitude"]) assert.deepEqual((await remote({ way: authOf(id) })).notes, [], `${id}: its sign-in asks for less`);
  assert.deepEqual((await remote({ way: authOf("zoho-cliq"), cli: true })).notes, [], "a program's own sign-in");
});

test("a Read-only profile signed in again says nothing of it: its sheet draws no Can do row", async () => {
  for (const id of ["attio", "notion", "ashby"])
    for (const health_last_ok_at of [1, undefined]) {
      const on = await remote({ way: authOf(id), again: { id: "prf", name: "Work", capability_tier: "read_only", health_last_ok_at } });
      assert.deepEqual(on.notes, [], id);
      assert.equal(on.wrap.text, "", `${id}: nothing left where the row was`);
    }
});

test("toolAnnotationsReadOnly: the hub's own default, and only a hosted sign-in", async () => {
  const { K } = await remote({ way: authOf("attio") });
  const is = (way) => K.toolAnnotationsReadOnly(way);
  assert.equal(is(undefined), false);
  assert.equal(is({ flow: "remote_mcp_oauth" }), true, "left out, tool annotations hold it (`ReadOnlyEnforcement`'s default)");
  assert.equal(is({ flow: "remote_mcp_oauth", remote_mcp_oauth: { read_only_enforcement: "tool_annotations" } }), true);
  for (const e of ["oauth_scopes", "both"]) assert.equal(is({ flow: "remote_mcp_oauth", remote_mcp_oauth: { read_only_enforcement: e } }), false, e);
  assert.equal(is({ flow: "oauth_pkce" }), false);
  assert.match(readFileSync(resolve(HERE, "../../../crates/plugin/src/integration.rs"), "utf8"), /pub enum ReadOnlyEnforcement \{\n(?:\s+\/\/\/[^\n]*\n)*\s+#\[default\]\n\s+ToolAnnotations,/, "the hub's default is still tool annotations");
});

// ------------------------------------------------------------------ what the roster keeps of it

test("the roster says of each hosted sign-in what its manifest does, and never its secret, scopes or audiences", () => {
  const KEEPS = ["registration", "client_id", "redirect_uri", "fallback_redirect_uri", "read_only_enforcement"];
  let kept = 0;
  for (const folder of readdirSync(PLUGINS).filter((d) => existsSync(join(PLUGINS, d, "pill-plugin.json")))) {
    const { auth } = JSON.parse(readFileSync(join(PLUGINS, folder, "pill-plugin.json"), "utf8"));
    const ours = authOf(folder);
    [auth, ...(auth?.providers ?? [])].forEach((own, i) => {
      const got = i ? ours.providers[i - 1] : ours;
      const want = Object.fromEntries(KEEPS.filter((k) => own?.remote_mcp_oauth?.[k] != null).map((k) => [k, own.remote_mcp_oauth[k]]));
      assert.deepEqual(got.remote_mcp_oauth ?? {}, want, folder);
      if (Object.keys(want).length) kept += 1;
    });
  }
  assert.ok(kept >= 50, `${kept} hosted sign-ins say something of themselves`);
});
