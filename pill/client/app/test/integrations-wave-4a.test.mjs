// Wave 4A (itm_01MACF59GVDV0B2EW6MREGK5KQ): the setup guidance a manifest authors (`setup_note`, `setup_url`,
// `setup_steps`) on the sign-in sheet and on the page of an integration not connected yet, and Health and Sign-in as one
// labelled fact a row.
//
// The components are drawn here with no page: a `.tsx` module compiled with a JSX that keeps its tree, `Show`, `For` and
// the ledger's parts stood in for, and the area's own modules real. What is asserted is what a member would read.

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
const HOUR = 3_600_000;

// ------------------------------------------------------------------ a page that is only its tree

/** Anything: callable, any property. As a component it draws nothing. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () {} : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
});
const h = (type, props, ...children) => ({ type, props: { ...(props ?? {}), ...(children.length ? { children: children.length === 1 ? children[0] : children } : {}) } });
const Fragment = (p) => p.children;
/** A tree of plain `{ tag, props, kids }` and strings, every component drawn. */
function draw(n) {
  if (Array.isArray(n)) return n.flatMap(draw);
  if (n === null || n === undefined || typeof n === "boolean") return [];
  if (typeof n === "string" || typeof n === "number") return [String(n)];
  if (typeof n === "function") return n === stub ? [] : draw(n());
  if (n.type === stub) return [];
  if (typeof n.type === "function") return draw(n.type(n.props));
  const { children, ...props } = n.props;
  return [{ tag: n.type, props, kids: draw(children) }];
}
const words = (nodes) => nodes.map((n) => (typeof n === "string" ? n : words(n.kids))).join("");
const all = (nodes, pick) => nodes.flatMap((n) => (typeof n === "string" ? [] : [...(pick(n) ? [n] : []), ...all(n.kids, pick)]));
const byTag = (nodes, tag) => all(nodes, (n) => n.tag === tag);

/** What the drawn components let go of as they leave (a paired browser's page looks every 10 seconds). */
const leaving = [];
/** Draws one component, then takes it down again. */
const visit = (n) => {
  try {
    return draw(n);
  } finally {
    for (const f of leaving.splice(0)) f();
  }
};

const SOLID = {
  Show: (p) => (p.when ? (typeof p.children === "function" ? p.children(() => p.when) : p.children) : p.fallback),
  For: (p) => (p.each?.length ? p.each.map((x) => p.children(p.keyed ? () => x : x)) : p.fallback),
  createMemo: (f) => f,
  createSignal: (v) => [() => v, () => {}],
  onCleanup: (f) => void leaving.push(f),
};
/** The ledger's parts, as what they say. */
const LEDGER = {
  LPage: (p) => p.children,
  LRows: (p) => p.children,
  LSection: (p) => h("section", { name: p.name, action: p.action?.label }, p.children),
  LRow: (p) => h("row", { name: p.name, line: p.line || undefined, fault: !!p.fault, opens: !!p.onOpen }, p.value, p.end),
  LEmpty: (p) => p.text,
  OutLink: (p) => h("a", { class: p.class, href: p.href }, p.children),
};

let seq = 0;
/** Imports `src/<rel>.tsx`, its JSX kept as a tree, each import taken from `real` by its path, else `stub`. */
async function loadTsx(rel, real) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const key = `__w4a_${++seq}`;
  globalThis[key] = { real: { "solid-js": SOLID, "../DetailParts": LEDGER, "../../ui": { str: (v) => (typeof v === "string" ? v : ""), Ic: () => null }, ...real }, stub, h, Fragment };
  const body = js
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${key}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${key}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-w4a-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = globalThis.${key}.h; const __F = globalThis.${key}.Fragment;\n${body}`);
  return import(pathToFileURL(out).href);
}

const C = await load(`${DIR}/catalog`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);

/** What the hub's rows hold, set by each test. */
const world = { connections: [], profiles: [], grants: [], machines: [], loaded: true, profilesLoaded: true, policies: [], places: [], features: [] };
const machines = Object.assign(() => world.machines, { loaded: () => world.loaded });
const API = {
  useCatalog: () => () => CAT,
  useMachines: () => machines,
  useRules: () => ({ rows: () => [], loaded: () => true }),
  integrationRows: () => ({ connections: () => world.connections, profiles: () => world.profiles, policies: () => world.policies, grants: () => world.grants, loaded: () => true, profilesLoaded: () => world.profilesLoaded }),
  connectionOf: (rows, id) => rows.find((k) => k.integration_id === id),
  profilesOf: (rows, id) => rows.filter((p) => p.integration_id === id),
  profileBySlug: (rows, id, slug) => rows.find((p) => p.integration_id === id && p.slug === slug),
  lastTested: (_, at) => at,
  browserOnline: () => undefined,
  browserAppOf: () => "",
  pairPoll: async () => {},
  nodeCapabilities: () => undefined,
  sandboxesIntegrations: () => true,
  hostConnected: () => true,
  triggerRuntime: () => false,
};
const parts = await loadTsx(`${DIR}/parts`, { "./catalog": C, "../DetailParts": LEDGER });
const S = await loadTsx(`${DIR}/SetupGuide`, { "./catalog": C });
const ACCESS = { usePlaces: () => () => world.places, toolAccessSays: () => "No access", who: (p) => p.account_label ?? "" };
const GIT = { "../Git": { gitRows: () => ({ accounts: () => [] }) }, "../../sync": { useRows: () => () => [] }, "../../features": { hasFeature: (id) => world.features.includes(id) } };
const WORDS = await load(`${DIR}/lastError`);
/** Each page is drawn once, as it opens: nothing has come before what the rows say then. */
const CAME = { "./rows": { useCameOnce: (loaded) => loaded } };
/** Each place's row of Access, as what it says. */
const ROWS = { AccessRows: (p) => p.places.map((pl) => h("row", { name: pl.name }, p.says(pl))) };
// Your Browser's page is one of its own (BrowserDetail.tsx), which takes its parts from Detail: read when it is drawn.
let BD;
const D = await loadTsx(`${DIR}/Detail`, { "./catalog": C, "./api": API, "./parts": { ...parts, IntegrationIcon: stub }, "./SetupGuide": S, "./AccessSheet": ACCESS, "./AccessRows": ROWS, "./lastError": WORDS, "./BrowserDetail": { BrowserDetail: (p) => BD.BrowserDetail(p) }, ...GIT, ...CAME });
BD = await loadTsx(`${DIR}/BrowserDetail`, { "./catalog": C, "./api": API, "./parts": parts, "./Detail": D, "./AccessSheet": ACCESS, "./AccessRows": ROWS, ...GIT, ...CAME });
const P = await loadTsx(`${DIR}/Profile`, { "./catalog": C, "./api": API, "./parts": parts, "./Detail": D, "./AccessSheet": ACCESS, "./lastError": WORDS, ...GIT });

const mac = (o = {}) => ({ id: "n1", name: "Studio", os: "macOS", connected: true, hub: false, sandboxes: true, screen: true, ...o });
const conn = (integration, o = {}) => ({ id: "ico_1", integration_id: integration, default_node_id: "n1", ...o });
const prof = (integration, o = {}) => ({ id: "ipr_1", integration_id: integration, name: "Work", slug: "work", capability_tier: "standard", auth_state: "ok", ...o });
const set = (o) => Object.assign(world, { connections: [], profiles: [], grants: [], machines: [mac()], loaded: true, profilesLoaded: true, policies: [], places: [], features: [] }, o);
const detailOf = (id) => visit(h(D.IntegrationDetail, { id, go: () => {} }));
const profileOf = (id, slug = "work") => visit(h(P.ProfilePage, { id, profile: slug, go: () => {} }));
const section = (nodes, name) => all(nodes, (n) => n.tag === "section" && n.props.name === name)[0];
/** A section's rows as `[name, value]`, in order. */
const facts = (sec) => byTag(sec.kids, "row").map((r) => [r.props.name, words(r.kids)]);
/** What a section's Status row says: one of the three states, and why under it. */
const status = (sec) => {
  const row = byTag(sec.kids, "row").find((r) => r.props.name === "Status");
  // An unchecked profile's row has Test connection at its end too: the word alone.
  return [words(row.kids.filter((n) => n.tag !== "button")), row.props.line];
};
const fact = (sec, name) => facts(sec).find(([n]) => n === name)?.[1];

// ------------------------------------------------------------------ what the catalog keeps of the guidance

test("the catalog keeps each manifest's note, page and steps with their links", () => {
  const google = byId("google-workspace");
  const raw = BUNDLED_MANIFESTS.find((m) => m.folder === "google-workspace");
  assert.equal(google.setupNote, raw.setup_note);
  assert.equal(google.setupUrl, raw.setup_url);
  assert.deepEqual(google.setupStepItems, raw.setup_steps, "text and url both kept, in order");
  assert.ok(google.setupStepItems[0].url, "the first step's own page");
  assert.deepEqual(google.setupSteps, raw.setup_steps.map((s) => s.text), "the plain texts stay as they were");
  const e = C.toEntry({ ...raw, setup_steps: [{ text: "" }, { text: "Do it.", copy: "http://localhost:3000/callback" }, { text: "Then this.", url: "javascript:alert(1)" }] });
  assert.deepEqual(e.setupStepItems, [{ text: "Do it.", copy: "http://localhost:3000/callback" }, { text: "Then this.", url: "javascript:alert(1)" }], "an empty step is dropped; a link is judged where it is drawn");
  assert.deepEqual(C.toEntry({ ...raw, setup_steps: undefined }).setupStepItems, []);
});

test("setupHref: https with a named host and nothing else", () => {
  assert.equal(C.setupHref(" https://id.atlassian.com/manage-profile "), "https://id.atlassian.com/manage-profile");
  for (const bad of ["http://example.com", "http://localhost:9477/callback", "javascript:alert(1)", "data:text/html,x", "//example.com", "https://", "https://localhost/x", "https://127.0.0.1/", "https://10.0.0.4:8443/x", "https://2130706433/", "https://0x7f.1/", "https://0177.0.0.1/", "https://[::1]/", "https://[2001:db8::1]/x", "https://google.com@evil.example/", "https://user:pw@example.com/", "https://exa mple.com", "https://example.com/a b", "https://example.com/\nx", "", undefined, null, 7, {}])
    assert.equal(C.setupHref(bad), "", String(bad));
  // Every address a built-in authors is one a member is sent to.
  for (const m of BUNDLED_MANIFESTS) for (const u of [m.setup_url, ...(m.setup_steps ?? []).map((s) => s.url)].filter(Boolean)) assert.ok(C.setupHref(u), `${m.id}: ${u}`);
});

// ------------------------------------------------------------------ the guide

const guide = (entry, formLinks, brief) => draw(S.SetupGuide({ entry, formLinks, brief }));
/** The addresses a way's form links to, as the sheet gives them to the guide. */
const formOf = (way) => [...(way.fields ?? []), ...(way.secrets ?? [])].flatMap((d) => d.create_url ?? []);
/** Each way into an entry as its manifest writes it: the bundled roster leaves out a hosted sign-in's own client. */
const waysOf = (e) => {
  const { providers, ...auth } = JSON.parse(readFileSync(resolve(SRC, `../../../plugins/integrations/${e.id}/pill-plugin.json`), "utf8")).auth ?? {};
  return providers?.length > 1 ? providers.map((p) => ({ ...auth, ...p })) : [auth];
};
const IDLE = { working: false, before: false };

test("the guide: its note, its steps folded and counted, each step's own link", () => {
  const g = guide(byId("google-workspace"));
  assert.match(words(g), /^Make your own Google OAuth client/);
  const [details] = byTag(g, "details");
  assert.ok(details && !("open" in details.props), "folded until it is opened");
  assert.equal(words(byTag(details.kids, "summary")), "3 steps");
  const items = byTag(details.kids, "li");
  assert.equal(items.length, 3);
  assert.equal(byTag(details.kids, "ol").length, 1, "an ordered list: its numbers are the list's own");
  const links = byTag(items, "a");
  assert.deepEqual(links.map((a) => [words(a.kids), new URL(a.props.href).host]), [["Open console.cloud.google.com", "console.cloud.google.com"]], "only the step that has a page links to it");
  assert.equal(words(byTag(g, "a").filter((a) => a.props.class.includes("guide-u"))), "Open developers.google.com", "a link says where it goes");
  assert.equal(words(byTag(guide({ setupUrl: "https://www.zoho.com/cliq/help/", setupStepItems: [{ text: "One." }] }), "a")), "Open zoho.com", "without www.");
  assert.equal(words(byTag(guide({ setupStepItems: [{ text: "One." }] }), "summary")), "1 step");
});

test("the guide: each page is linked once, by the form, else beside the steps, else in its step", () => {
  const main = "https://example.com/setup";
  const e = { setupUrl: main, setupStepItems: [{ text: "Open it.", url: `${main}/`.slice(0, -1) }, { text: "Then this.", url: "https://example.com/other" }] };
  assert.deepEqual(byTag(guide(e), "a").map((a) => a.props.href), ["https://example.com/other", main], "the step that has the main page keeps its words alone");
  assert.deepEqual(byTag(guide(e, ["https://example.com/other"]), "a").map((a) => a.props.href), [main], "a step's page the form links to is the form's");
  assert.deepEqual(byTag(guide(e, [main]), "a").map((a) => a.props.href), ["https://example.com/other"], "nor does the step take up what the form links to");
  for (const e of CAT)
    for (const form of [[], ...waysOf(e).map(formOf)]) {
      const hrefs = [...byTag(guide(e, form), "a").map((a) => a.props.href), ...form.map(C.setupHref).filter(Boolean)];
      const guided = byTag(guide(e, form), "a").map((a) => a.props.href);
      assert.equal(new Set(guided).size, guided.length, `${e.id}: a page twice in its guide`);
      for (const h of guided) assert.equal(hrefs.filter((x) => x === h).length, 1, `${e.id}: ${h} is the form's too`);
    }
});

test("the guide's line alone (`brief`): no steps, no link", () => {
  const g = guide(byId("apple-notes"), [], true);
  assert.equal(words(g), byId("apple-notes").setupNote);
  assert.equal(byTag(g, "details").length + byTag(g, "a").length, 0);
});

test("the guide steps back where the sheet leads: its line alone until it waits, for the five kinds that do", () => {
  const e = { setupNote: "A line.", setupUrl: "https://example.com", setupStepItems: [{ text: "Do it." }] };
  for (const flow of ["device_code", "qr_code", "local_permission", "browser_session", "extension_pair"]) {
    assert.equal(S.guideOnSheet(e, { flow }, IDLE), "line", flow);
    assert.equal(S.guideOnSheet(e, { flow }, { working: true, before: false }), "", `${flow}: its code or QR is the one thing to look at`);
    assert.equal(S.guideOnSheet({ ...e, setupNote: undefined }, { flow }, IDLE), "", `${flow}: no line, nothing`);
  }
  for (const flow of ["api_key_guided", "session_vault", "remote_mcp_oauth", "none", undefined]) {
    assert.equal(S.guideOnSheet(e, { flow }, IDLE), "whole", String(flow));
    assert.equal(S.guideOnSheet(e, { flow }, { working: true, before: false }), "whole", `${flow}: its later steps are for the wait`);
  }
  assert.equal(S.guideOnSheet(e, { flow: "oauth_pkce", secrets: [{ name: "client_secret" }] }, IDLE), "", "the kind draws them itself");
  // Signing in again: how it is first set up is not said to one that has signed in before.
  for (const flow of ["device_code", "api_key_guided", "remote_mcp_oauth"]) assert.equal(S.guideOnSheet(e, { flow }, { working: false, before: true }), "", `${flow}: signed in before`);
  assert.match(source(`${DIR}/SetupSheet.tsx`), /before: !!again\?\.health_last_ok_at \}/, "a profile left before its first sign-in still gets it");
});

test("a sign-in whose page shows a code to paste back gets the line alone until it waits (Review 2 Minor 1)", () => {
  for (const id of ["gcp", "firebase"]) {
    const e = byId(id);
    const [way] = waysOf(e);
    assert.equal(C.pastesCode(way), true, id);
    assert.equal(S.guideOnSheet(e, way, IDLE), "line", `${id}: its line before it starts`);
    assert.equal(S.guideOnSheet(e, way, { working: true, before: false }), "", `${id}: the code's field is the one thing to look at`);
    assert.equal(S.guideOnSheet(e, way, { working: false, before: true }), "", `${id}: signed in before`);
  }
  // Asked before the kinds that draw their own steps: a code pasted back is `oauth_pkce` as well.
  const steps = { setupNote: "A line.", setupStepItems: [{ text: "Do it." }] };
  const both = { flow: "oauth_pkce", login_stdin_code: true, secrets: [{ name: "client_secret" }] };
  assert.equal(S.hasInlineSetupGuide(steps, both), true);
  assert.equal(S.guideOnSheet(steps, both, IDLE), "line");
});

test("Telegram: its QR or phone gets the line alone, a pasted session string every step", () => {
  const e = byId("telegram");
  const way = (id) => waysOf(e).find((w) => w.id === id);
  assert.equal(S.guideOnSheet(e, way("telegram_login"), IDLE), "line");
  assert.equal(S.guideOnSheet(e, way("session_string"), IDLE), "whole");
  assert.equal(e.setupStepItems.length, 3);
  assert.match(e.setupStepItems[1].copy, /^TELEGRAM_API_ID=<api_id> .* telegram-mcp-generate-session --qr$/, "the command is copied, never read out of a sentence");
});

test("what the manifests say reads true on the page and on the sheet alike (Review 1 P2-1, polish M9)", () => {
  let whole = 0;
  let own = 0;
  for (const e of CAT) {
    const ways = waysOf(e);
    // Every sign-in with the member's own app: its words are #57526's. Where only some are, the note stands over the others.
    if (ways.every((w) => S.hasInlineSetupGuide(e, w))) {
      own++;
      continue;
    }
    const says = [e.setupNote ?? "", ...e.setupSteps];
    if (ways.some((w) => S.guideOnSheet(e, w, IDLE) === "whole")) whole++;
    for (const t of says) {
      assert.doesNotMatch(t, /\bpress connect\b/i, `${e.id}: the sheet's button says something else: ${t}`);
      assert.doesNotMatch(t, /\bbelow\b/i, `${e.id}: the page has nothing below: ${t}`);
      assert.doesNotMatch(t, /(?<![\w./-])pill(?![\w./-])/, `${e.id}: Pill has a capital: ${t}`);
      assert.doesNotMatch(t, /\b(?:the|this) node\b|\bLinux nodes\b|\bturn Pill on\b/, `${e.id}: a machine, and Pill Node where macOS lists it: ${t}`);
    }
  }
  assert.ok(whole > 150 && own >= 9, `read ${whole} with the whole guide, left ${own}`);
});

test("the guide: an address that is not safe is never a link, and its step keeps its words", () => {
  const g = guide({ setupNote: "A plugin's note.", setupUrl: "javascript:alert(1)", setupStepItems: [{ text: "Open it.", url: "http://example.com" }, { text: "Go.", url: "https://google.com@evil.example/" }] });
  assert.equal(byTag(g, "a").length, 0);
  assert.deepEqual(byTag(g, "li").map((l) => words(l.kids)), ["Open it.", "Go."]);
  assert.equal(S.guided({ plugin: true, setupUrl: "http://example.com", setupStepItems: [] }), false, "nothing safe to say: no guide");
  assert.equal(S.guided({ setupStepItems: [] }), false);
  // A built-in has to name a page, so a page alone says nothing; a member's own plugin names one to send them there.
  const page = { setupUrl: "https://example.com", setupStepItems: [] };
  assert.equal(S.guided(page), false);
  assert.equal(S.guided({ ...page, plugin: true }), true);
  assert.deepEqual(CAT.filter((e) => !S.guided(e)).map((e) => e.id).sort(), ["aws", "circleci", "cloudflare", "contabo", "digitalocean", "dropbox-sign", "emails", "figma", "figma-code-connect", "gitlab", "govinfo", "heroku", "hetzner-cloud", "hostinger", "linode", "microsoft-365", "netlify", "railway", "sanity", "vultr", "zotero"], "every other built-in has guidance");
});

test("a plugin whose page is all it says gets no empty guide where its form links to that page", () => {
  const page = "https://example.com/settings/tokens";
  const own = (more) => ({ plugin: true, setupUrl: page, setupStepItems: [], ...more });
  const key = { flow: "api_key_guided", secrets: [{ name: "token", create_url: page }] };
  const on = (e, way = key) => [S.guideOnSheet(e, way, IDLE, formOf(way)), guide(e, formOf(way))];
  assert.deepEqual(on(own()), ["", []], "nothing left to say, nothing drawn");
  assert.deepEqual(on(own(), { flow: "api_key_guided", fields: [{ name: "id", create_url: page }] }), ["", []], "a plain input's page counts too");
  // A page the form does not link to, a line or a step is still said, in one panel.
  for (const [e, way, says] of [
    [own({ setupUrl: "https://docs.example.com/start" }), key, "Open docs.example.com"],
    [own(), { flow: "api_key_guided", secrets: [{ name: "token" }] }, "Open example.com"],
    [own({ setupNote: "Make a read-only token." }), key, "Make a read-only token."],
    [own({ setupStepItems: [{ text: "Open Tokens." }] }), key, "1 stepOpen Tokens."],
  ]) {
    const [at, drawn] = on(e, way);
    assert.equal(at, "whole", says);
    assert.equal(drawn.length, 1, says);
    assert.equal(words(drawn), says);
  }
  // Its own page has no form, so the page is linked there.
  assert.equal(S.guided(own()), true);
  assert.equal(words(guide(own())), "Open example.com");
  // Nothing at all to say, whoever asks: no panel, its line alone (`brief`) included.
  assert.deepEqual(guide({ setupStepItems: [] }), []);
  assert.deepEqual(guide(own(), [], true), []);
  assert.match(source(`${DIR}/SetupSheet.tsx`), /guideOnSheet\(e, wayOf\(provider\(\)\), \{[^}]*\}, formLinks\(\)\)/, "the sheet asks with its form's own links");
});

test("built-ins whose ways each say their own setup have no line over them all (#75467)", () => {
  // Read from the manifest: vdirsyncer is held back from the catalog until its hub offers it (`STAGED_BUILT_INS`).
  const shipped = (id) => C.toEntry(BUNDLED_MANIFESTS.find((m) => m.folder === id));
  for (const id of ["aws", "cloudflare", "gitlab", "heroku", "microsoft-365", "netlify", "railway"]) {
    const e = shipped(id);
    assert.equal(e.setupNote, undefined, id);
    assert.equal(S.guided(e), false, `${id}: no Setup section on its page`);
    assert.ok(waysOf(e).length > 1, id);
    for (const w of waysOf(e)) assert.equal(S.guideOnSheet(e, w, IDLE, formOf(w)), "", `${id}:${w.id}`);
  }
  // Calendar & Contacts keeps one, true of every way and naming none; what only one way needs is said on that way.
  const calendars = shipped("vdirsyncer");
  assert.ok(calendars.setupNote && !/browser opens twice/i.test(calendars.setupNote));
  for (const w of waysOf(calendars)) assert.ok(!calendars.setupNote.toLowerCase().includes(w.name.toLowerCase()), `${w.id}: ${calendars.setupNote}`);
  const twice = waysOf(calendars).filter((w) => /Approve Calendar, then Contacts, with the same Google account\./.test(JSON.stringify(w)));
  assert.deepEqual(twice.map((w) => w.id), ["google"]);
  // Beside the link that makes the key, and not again under its field.
  const [key] = waysOf(byId("aws")).find((w) => w.id === "access_key").fields;
  assert.equal(key.name, "access_key_id");
  assert.match(key.create_note, /IAM user scoped/);
  assert.equal(key.hint, undefined);
  assert.match(waysOf(byId("gitlab"))[0].fields[0].hint, /own GitLab/);
  // Whose access a token has is said at the token.
  for (const [id, says] of [["netlify", /^Acts as your Netlify user/], ["railway", /^Acts as your Railway account/]]) assert.match(waysOf(shipped(id)).find((w) => w.id === "api_token").secrets[0].hint, says);
  // These two keep their line: each way reaches different organizations, which is what the choice is about.
  for (const [id, one] of [["flyctl", /org-scoped deploy token works in one/], ["planetscale", /service token works in one/]]) {
    assert.match(shipped(id).setupNote, /^Browser sign-in works in all your organizations\./, id);
    assert.match(shipped(id).setupNote, one);
  }
});

test("Sanity says where its token is made once: beside the link, not over the form or again under the field", () => {
  const e = byId("sanity");
  assert.equal(e.setupNote, undefined);
  assert.equal(S.guided(e), false, "no Setup section on its page");
  const [token] = waysOf(e)[0].secrets;
  assert.match(token.create_note, /under API, Tokens, choose Add API token/);
  assert.equal(token.hint, undefined);
  // The role to give it is said for each level, so no line has to name one.
  assert.deepEqual(token.permissions, { read_only: ["Viewer"], standard: ["Editor"], admin: ["Editor"] });
});

test("built-ins with one way in say where its key is made once, at its link (#83438, #87392)", () => {
  const key = (id) => waysOf(byId(id))[0].secrets[0];
  for (const [id, where] of [
    ["hetzner-cloud", /Security, API tokens/],
    ["figma", /Under Security, choose Generate new token/],
    ["figma-code-connect", /Under Security, choose Generate new token/],
    ["hostinger", /choose New token and pick an expiry\. The token is shown only once\./],
    ["vultr", /enable the API, then copy the token/],
    ["linode", /set each scope/],
    ["circleci", /It acts with your own CircleCI access/],
    ["dropbox-sign", /Under API, generate a key/],
    ["govinfo", /shown on the page and emailed/],
  ]) {
    assert.equal(byId(id).setupNote, undefined, id);
    assert.deepEqual(byId(id).setupStepItems, [], id);
    assert.equal(S.guided(byId(id)), false, `${id}: no Setup section on its page`);
    assert.match(key(id).create_note, where);
  }
  // What to give a key is said for each level, never under its field too: a read-only one needs no Code Connect write.
  // Setup asks Figma itself about both its tokens (`SITE_CHECKS`), so neither says it can't.
  for (const id of ["hetzner-cloud", "figma", "figma-code-connect", "circleci"]) assert.equal(key(id).hint, undefined, id);
  assert.deepEqual(key("hetzner-cloud").permissions, { read_only: ["Read"], standard: ["Read & Write"], admin: ["Read & Write"] });
  assert.deepEqual(key("figma").permissions, { read_only: ["File content: Read", "Dev resources: Read"] });
  assert.deepEqual(key("figma-code-connect").permissions, { read_only: ["File content: Read"], standard: ["File content: Read", "Code Connect: Write"] });
});

test("Contabo's keys come from one page, whose step says all three: its first input's note is the one drawn", () => {
  const contabo = byId("contabo");
  assert.equal(S.guided(contabo), false, "no Setup section on its page");
  const [way] = waysOf(contabo);
  const linked = [...way.fields, ...way.secrets].filter((d) => d.create_url);
  assert.deepEqual(linked.map((d) => d.name), ["client_id", "client_secret", "api_password"]);
  assert.equal(new Set(linked.map((d) => d.create_url)).size, 1);
  assert.equal(linked[0].create_label, "Open your Contabo API details");
  for (const what of [/Client ID/, /Client Secret/, /set an API password \(not your login password\)/]) assert.match(linked[0].create_note, what);
  for (const d of linked) assert.equal(d.hint, undefined, d.name);
});

test("DigitalOcean's token has no line over it: its step names it, and its scopes are said for each level", () => {
  const e = byId("digitalocean");
  assert.equal(e.setupNote, undefined);
  assert.equal(S.guided(e), false, "no Setup section on its page");
  const [{ secrets: [token] }] = waysOf(e);
  assert.equal(token.label, "Personal access token");
  assert.deepEqual(Object.keys(token.permissions), ["read_only", "standard", "admin"]);
});

test("Zotero's page is named for its key, not its user ID, and no line says setup can't check it", () => {
  const zotero = byId("zotero");
  assert.equal(zotero.setupNote, undefined, "the hub asks Zotero about the key (`SITE_CHECKS`)");
  assert.equal(S.guided(zotero), false, "no Setup section on its page");
  const [way] = waysOf(zotero);
  const linked = [...way.fields, ...way.secrets].filter((d) => d.create_url);
  assert.deepEqual(linked.map((d) => d.name), ["library_id", "api_key"]);
  assert.equal(new Set(linked.map((d) => d.create_url)).size, 1);
  // One step for the page, in its first input's words: left out, it reads "Create an User ID".
  assert.equal(linked[0].create_label, "Create a new private key");
  // The key is saved before the form gets to step 2, so its page points there.
  assert.equal(linked[0].create_note, "Give it only the permissions in step 2.");
  assert.deepEqual([linked[1].create_label, linked[1].create_note], [undefined, undefined], "words here are never drawn");
});

test("Google Places keeps the line that says to turn its two APIs on, which its form does not", () => {
  const [{ secrets: [key] }] = waysOf(byId("google-places"));
  assert.equal(byId("google-places").setupNote, "In Google Cloud, turn on Places API (New) and Routes API.");
  assert.doesNotMatch(key.create_note, /turn on|enable/i);
  // Its note points at the two APIs its permissions name.
  assert.match(key.create_note, /pick the two below\.$/);
  assert.deepEqual(key.permissions, { read_only: ["Places API (New)", "Routes API"] });
});

test("no built-in has steps without a line over them: a panel that holds only a toggle (#87392)", () => {
  assert.deepEqual(BUNDLED_MANIFESTS.filter((m) => m.setup_steps?.length && !m.setup_note?.trim()).map((m) => m.id), []);
});

test("Email's ways guide themselves, and a recommendation never stands over a guide: one panel at most (#57499)", () => {
  assert.equal(waysOf(byId("emails")).length, 7);
  for (const w of waysOf(byId("emails"))) assert.equal(S.guideOnSheet(byId("emails"), w, IDLE), "", w.id);
  for (const e of CAT) for (const w of waysOf(e)) if (w.instead) assert.equal(S.guideOnSheet(e, w, IDLE), "", `${e.id}:${w.id}`);
});

test("the guide: a page the form under it links to already is not linked twice", () => {
  const exa = byId("exa");
  const form = [...(exa.setup.fields ?? []), ...(exa.setup.secrets ?? [])].flatMap((d) => d.create_url ?? []);
  assert.ok(form.includes(exa.setupUrl), "Exa's keys page is its form's own link");
  assert.equal(byTag(guide(exa, form), "a").length, 0, "on the sheet the form's link stands alone");
  assert.equal(byTag(guide(exa), "a").length, 1, "on its page, with no form, the guide links to it");
  assert.equal(S.guideLink({ setupUrl: "https://example.com" }, ["https://example.com/"]), "", "the same page, written two ways");
});

test("the setup page is linked only where the member connects to a brand, never a tool's own page", () => {
  // The chip beside the steps, as it is drawn: a step's own link is another.
  const chip = (e) => byTag(guide(e), "a").filter((a) => a.props.class.includes("guide-u")).map((a) => a.props.href);
  // Held-back ones too, read as they will be once they are offered.
  const ALL = BUNDLED_MANIFESTS.map(C.toEntry).filter(Boolean);
  const any = (id) => ALL.find((e) => e.id === id);
  for (const id of ["your-browser", "dia", "agent-browser", "ffmpeg", "apple-notes", "imessage", "emails", "inbody", "flighty", "amazon-sp", "wp-cli"]) {
    assert.ok(C.setupHref(any(id).setupUrl), `${id} has a page that is safe to link`);
    assert.deepEqual(chip(any(id)), [], id);
  }
  // Calendar & Contacts names no page at all: each of its ways links its own.
  assert.deepEqual([any("vdirsyncer").setupUrl ?? "", chip(any("vdirsyncer"))], ["", []]);
  for (const id of ["google-workspace", "stripe", "exa", "github", "gitlab", "telegram", "nextcloud-files"]) assert.deepEqual(chip(byId(id)), [C.setupHref(byId(id).setupUrl)], id);
  let linked = 0;
  for (const e of ALL) {
    const [href] = chip(e);
    if (!href) continue;
    linked++;
    assert.ok(!["none", "local_permission", "extension_pair"].includes(e.auth), `${e.id}: nobody signs in, so there is no brand`);
    const host = new URL(href).hostname.replace(/^www\./, "");
    if (/^(?:github\.com|gitlab\.com|codeberg\.org|npmjs\.com|pypi\.org|crates\.io)$/.test(host)) assert.equal(host.split(".")[0], e.id, `${e.id}: a code host that is not its brand`);
  }
  assert.ok(linked > 130, `every brand keeps its page: ${linked}`);
  // The repository by its path, not by how it starts; a self-hosted forge's own page is not one of these hosts.
  const runs = (o) => ({ customHost: false, ...o });
  const at = (setupUrl, o) => S.guideLink({ setupUrl, id: "x", name: "X", auth: "api_key_guided", ...o });
  assert.equal(at("https://git.example.com/a/tool/#readme", { runs: runs({ source: "https://git.example.com/A/tool/" }) }), "");
  assert.notEqual(at("https://git.example.com/a/toolbox", { runs: runs({ source: "https://git.example.com/a/tool" }) }), "");
  assert.equal(at("https://www.npmjs.com/package/x", {}), "");
  // With only a tool's page there is nothing to say: no empty Setup section.
  assert.equal(S.guided({ auth: "none", setupUrl: "https://example.com", setupStepItems: [] }), false);
  // A step keeps its link: it says what to do there.
  const steps = (id) => byTag(byTag(guide(byId(id)), "li"), "a").map((a) => new URL(a.props.href).hostname);
  assert.ok(steps("freecad").includes("github.com"));
  assert.ok(steps("kicad").includes("www.kicad.org"), "its page is in the step that opens it");
});

test("the setup page's link says what opens where the manifest names it, else its site", () => {
  const link = (e, form) => byTag(guide(e, form), "a").filter((a) => a.props.class.includes("guide-u")).map((a) => words(a.kids));
  const proxmox = byId("proxmox");
  assert.deepEqual(link(proxmox), ["Proxmox API token guide"], "on its page");
  assert.deepEqual(link(proxmox, formOf(waysOf(proxmox)[0])), ["Proxmox API token guide"], "on its sheet");
  assert.deepEqual(link({ ...proxmox, setupLabel: undefined }), ["Open pve.proxmox.com"], "an older hub's, with no label");
  assert.deepEqual(link(byId("exa")), ["Open dashboard.exa.ai"]);
  // The whole address stays on hover, whatever the link says.
  assert.equal(byTag(guide(proxmox), "a")[0].props.href, proxmox.setupUrl);
  assert.equal(byTag(byTag(guide(proxmox), "a")[0].kids, "span")[0].props.title, proxmox.setupUrl);
  // A label never makes a link of a tool's own page (the owner's rule).
  const flighty = byId("flighty");
  assert.equal(flighty.setupLabel, undefined, "its page is a repository, never linked: nothing to name");
  assert.deepEqual(link(flighty), []);
  assert.deepEqual(link({ ...flighty, setupLabel: "Flighty token guide" }), []);
  // A member's own plugin says where it goes first, whatever its label claims.
  const own = { plugin: true, setupUrl: "https://www.example.com/keys", setupStepItems: [], setupLabel: "Your bank" };
  assert.deepEqual(link(own), ["example.com · Your bank"]);
  assert.deepEqual(link({ ...own, setupLabel: undefined }), ["Open example.com"]);
});

test("the sheet draws the guide over the fields, and never while listing ways, done, or with its machine gone", () => {
  const sheet = source(`${DIR}/SetupSheet.tsx`);
  assert.match(sheet, /const guide = \(\) => \(listing\(\) \|\| stage\(\) === "done" \|\| gone\(\)[^?]*\? "" : guideOnSheet\(e, wayOf\(provider\(\)\), /);
  assert.match(sheet, /<Show when=\{guide\(\)\}>\s*<SetupGuide entry=\{e\} formLinks=\{formLinks\(\)\} brief=\{guide\(\) === "line"\} \/>\s*<\/Show>/);
  assert.ok(sheet.indexOf("<SetupGuide ") < sheet.indexOf("<For each={wayKey()}>"), "over the kind's own body");
  assert.match(sheet, /<div class="um-int-setup-held" hidden=\{nowhere\(\)\}/, "hidden with the fields where no machine can keep it");
});

test("the sheet leaves the steps to a sign-in with the member's own app, which draws them itself (#57526)", () => {
  const steps = { setupStepItems: [{ text: "Do it." }] };
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "remote_mcp_oauth", remote_mcp_oauth: { client_id: "{client_id}" } }), true);
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "remote_mcp_oauth", fields: [{ name: "region" }] }), false, "a server that registers Pill itself has none of its own, a member's own plugin's included");
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "oauth_pkce", secrets: [{ name: "client_secret" }] }), true);
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "oauth_pkce", hub_signin: true }), true, "one the hub runs");
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "oauth_pkce", oauth: { authorize_url: "https://example.com/authorize", token_env: "TOKEN" } }), true, "a plugin's own that the hub runs, said by its endpoints");
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "remote_mcp_oauth", hub_signin: true }), false, "the hub's word counts for a program's own sign-in alone");
  assert.equal(S.hasInlineSetupGuide(steps, { flow: "oauth_pkce" }), false);
  for (const flow of ["api_key_guided", "device_code", "session_vault", "local_permission", "qr_code", "none"]) assert.equal(S.hasInlineSetupGuide(steps, { flow, secrets: [{ name: "k" }] }), false, flow);
  assert.equal(S.hasInlineSetupGuide({ setupStepItems: [] }, { flow: "oauth_pkce", secrets: [{ name: "k" }] }), false, "with no steps the kind draws nothing: the note still shows");
  for (const id of ["zoho-cliq", "whoop"]) assert.equal(S.hasInlineSetupGuide(byId(id), byId(id).setup), byId(id).setupStepItems.length > 0, id);
  for (const id of ["contabo", "notion", "apple-notes"]) assert.equal(S.hasInlineSetupGuide(byId(id), byId(id).setup), false, id);
});

test("the steps are drawn once: this rule and the kinds' own (`showsInlineSetupGuide`) agree on every way of every built-in", async () => {
  const K = await loadTsx(`${DIR}/SetupKinds`, { "./catalog": C, "./SetupFields": { asksAnything: (w) => !!(w?.fields?.length || w?.secrets?.length) } });
  let own = 0;
  for (const m of BUNDLED_MANIFESTS) {
    const e = C.toEntry(m);
    for (const w of e.setup.providers ?? [e.setup]) {
      assert.equal(S.hasInlineSetupGuide(e, w), K.showsInlineSetupGuide(e, w), `${e.id} ${w.id ?? ""}`);
      own += S.hasInlineSetupGuide(e, w) ? 1 : 0;
    }
  }
  assert.ok(own >= 9, `${own} draw their own`);
});

test("a value the sheet fills in as it signs in is never shown as its placeholder", () => {
  const steps = [{ text: "Save it with this redirect URI:", copy: "{redirect_uri}" }];
  const g = guide({ setupStepItems: steps });
  assert.deepEqual(byTag(g, "li").map((l) => words(l.kids)), ["Save it with this redirect URI, shown when you connect."]);
  assert.equal(byTag(g, "code").length, 0);
  let filled = 0;
  for (const e of CAT) {
    filled += e.setupStepItems.some((s) => /[{}]/.test(s.copy ?? "")) ? 1 : 0;
    assert.doesNotMatch(words(guide(e)), /[{}]/, e.id);
  }
  assert.ok(filled >= 5, `${filled} have one`);
});

test("a step's value to copy is shown whole", () => {
  const g = guide({ setupStepItems: [{ text: "Add this.", copy: "http://localhost:3000/callback" }] });
  assert.equal(words(byTag(g, "code")), "http://localhost:3000/callback");
  assert.equal(byTag(g, "a").length, 0, "a value, never a link");
});

test("a page not connected yet has Setup over What runs", () => {
  set({});
  const page = detailOf("zoho-cliq");
  const names = byTag(page, "section").map((s) => s.props.name);
  assert.ok(names.includes("Setup") && names.indexOf("Setup") < names.indexOf("What runs"), names.join());
  assert.match(words(section(page, "Setup").kids), /^Pick your Zoho data center/);
  set({ connections: [conn("zoho-cliq")] });
  assert.equal(section(detailOf("zoho-cliq"), "Setup"), undefined, "connected: its page is about how it is, not how to begin");
});

test("the guide's look: flat, soft, pills, and a finger's 44px", () => {
  const css = source("design/integrations.css");
  const own = css.slice(css.indexOf("/* ── How it is set up"));
  assert.match(own, /\.um-int-setup-guide \{[^}]*border-radius: var\(--u-r-panel\);\s*background: var\(--u-step\);/);
  assert.match(own, /\.um-int-setup-guide-l \{[^}]*border-radius: var\(--u-r-pill\);/);
  assert.doesNotMatch(own, /box-shadow|border: |1px/, "no outline, no shadow");
  assert.match(own, /@media \(pointer: coarse\) \{[\s\S]*min-height: 44px;\s*margin-block: -4px;/, "44px to a finger, the panel's padding even");
  assert.match(own, /\.um-int-setup-guide-n,\s*\.um-int-setup-guide-x > \.um-int-steps \{\s*max-width: 76ch;/, "the line and the steps end on one edge");
  assert.match(own, /\.um-int-setup-guide-steps ~ \.um-int-inputs > \.um-int-steps > li::before \{\s*content: none;/, "one numbered list on a sheet");
});

// ------------------------------------------------------------------ Sign-in: a fact a row

test("a profile's Sign-in: status, the machine under it, then when it was last checked; its level is Can do's alone", () => {
  set({ connections: [conn("github")], profiles: [prof("github", { account_label: "octo-work", last_tested_at: Date.now() - 4 * 60_000 })] });
  const s = section(profileOf("github"), "Sign-in");
  assert.deepEqual(facts(s).filter(([n]) => n !== "Signs in with" && n !== "Server"), [
    ["Account", "octo-work"],
    ["Status", "Connected"],
    ["Machine", "Studio"],
    ["Last checked", "4 min ago"],
    ...(C.autoReauthEligible(byId("github")) ? [["Assistant auto re-sign-in", "Off"]] : []),
  ]);
  assert.equal(s.props.action, "Test connection");
});

test("Machine: the hub for a hosted server, the machine for any other, and never a guess", () => {
  const named = [mac({ hub: true, name: "Home server" })];
  const facts4 = (e, k, p, ms = [mac()], loaded = true) => P.machineFacts(e, k, p, ms, loaded).map((f) => [f.name, f.value]);
  assert.deepEqual(facts4(byId("notion"), conn("notion", { default_node_id: undefined }), prof("notion"), named), [["Sign-in kept on", "Home server"]], "by the name the integration's page gives it");
  assert.deepEqual(facts4(byId("notion"), conn("notion"), prof("notion"), []), [["Sign-in kept on", "This hub"]]);
  assert.deepEqual(facts4({ tier: "plugin", raw: { runtime: { mode: "remote_mcp" } } }, conn("x"), prof("x"), named), [["Sign-in kept on", "Home server"]], "a member's own hosted plugin too");
  for (const id of ["coingecko", "kiwi"]) assert.deepEqual(facts4(byId(id), conn(id), prof(id), named), [], `${id} signs in to nothing: no sign-in is said to be kept`);
  const mixed = { tier: "remote", auth: "providers", setup: { providers: [{ id: "open", flow: "none" }, { id: "key", flow: "api_key" }] } };
  assert.deepEqual(facts4(mixed, conn("x"), prof("x", { provider: "open" }), named), [], "by the profile's own way");
  assert.deepEqual(facts4(mixed, conn("x"), prof("x", { provider: "key" }), named), [["Sign-in kept on", "Home server"]]);
  assert.deepEqual(facts4(byId("docker"), conn("docker", { default_node_id: "other" }), prof("docker", { node_id: "n1" })), [["Machine", "Studio"]], "its own machine over the connection's");
  assert.deepEqual(facts4(byId("github"), conn("github", { default_node_id: undefined }), prof("github")), [["Machine", "No machine yet"]]);
  assert.deepEqual(facts4(byId("github"), conn("github"), prof("github"), [], false), [], "the machines have not come: nothing is said of it");
  assert.deepEqual(facts4(byId("github"), conn("github"), prof("github"), [], true), [["Machine", C.GONE()]]);
  // Away: when it was last seen too, from a week on by its date; no row where that is no moment.
  const now = new Date(2026, 11, 27, 12).getTime();
  const gone = (seen) => P.machineFacts(byId("github"), conn("github"), prof("github"), [mac({ connected: false, seen })], true, now).map((f) => [f.name, f.value]);
  assert.deepEqual(gone(now - 5_000), [["Machine", "Studio"], ["Last seen", "Just now"]]);
  assert.deepEqual(gone(now - 14 * 24 * HOUR), [["Machine", "Studio"], ["Last seen", "13 Dec"]]);
  for (const seen of [undefined, 0, Number.NaN]) assert.deepEqual(gone(seen), [["Machine", "Studio"]], String(seen));
  // Every runtime a machine runs has the row, not a paired browser alone.
  for (const id of ["github", "docker", "imessage", "your-browser", "bitwarden"]) {
    set({ connections: [conn(id)], profiles: [prof(id)] });
    const machineRows = profileOf(id).flatMap((n) => (n.tag === "section" ? facts(n) : [])).filter(([n]) => n === "Machine");
    assert.deepEqual(machineRows, [["Machine", "Studio"]], `${id}: once`);
  }
});

test("a browser that does not answer: one short line, and what and where as rows", () => {
  const mute = prof("your-browser", { name: "Edge", slug: "edge", node_id: "n1", fields: { browser_id: "e1" } });
  const chrome = prof("your-browser", { id: "ipr_2", name: "Chrome", slug: "chrome", node_id: "n1", fields: { browser_id: "c1" } });
  const heard = (p) => (p.id === mute.id ? false : true);
  const one = C.health(byId("your-browser"), conn("your-browser"), [mute], [mac()], Date.now(), heard);
  assert.deepEqual([one.word, one.status, one.line, one.facts], ["Needs attention", "Not answering", "Closed, or its extension is off.", [{ name: "Machine", value: "Studio" }]]);
  const two = C.health(byId("your-browser"), conn("your-browser"), [mute, chrome], [mac()], Date.now(), heard);
  assert.deepEqual(two.facts, [{ name: "Affects", value: "Edge" }, { name: "Machine", value: "Studio" }]);
  assert.equal(P.signInState(byId("your-browser"), conn("your-browser"), mute, [mac()], false).why, one.line, "the profile's page says the same");
});

test("Your Browser's page, Dia among its browsers: the same rows, naming the browsers of both", () => {
  const chrome = prof("your-browser", { name: "Chrome", slug: "chrome", node_id: "n1" });
  const dia = prof("dia", { id: "ipr_2", name: "Default", slug: "default", node_id: "n1", capability_tier: "read_only", auth_state: "permission_revoked" });
  const both = { connections: [conn("your-browser"), conn("dia", { id: "ico_2" })], profiles: [chrome, dia] };
  set({ ...both, grants: [{ id: "g", thread: "t1", integration_id: "dia", profile: "ipr_2", expires_at: Date.now() + 2 * HOUR }] });
  const s = section(detailOf("your-browser"), "Health");
  assert.deepEqual(status(s), ["Needs attention", "Not allowed"]);
  assert.deepEqual(facts(s).map(([n]) => n), ["Status", "Affects", "Last checked", "One-time access", "Access level"]);
  assert.deepEqual(["Affects", "One-time access", "Access level"].map((n) => fact(s, n)), ["Dia", "Expires in 2 hours", "Read-only, Standard"]);
  set({ ...both, machines: [mac({ connected: false, seen: Date.now() - 12 * 60_000 })] });
  const away = section(detailOf("your-browser"), "Health");
  assert.deepEqual(status(away), ["Needs attention", "Not answering"]);
  assert.deepEqual(facts(away).slice(1, 3), [["Machine", "Studio"], ["Last seen", "12 min ago"]], "once, with both browsers on it");
});

test("a machine that is away: its rows, never a sentence under Status", () => {
  const away = mac({ connected: false, seen: Date.now() - 12 * 60_000 });
  set({ connections: [conn("github")], profiles: [prof("github")], machines: [away] });
  for (const [page, name] of [[profileOf("github"), "Sign-in"], [detailOf("github"), "Health"]]) {
    const s = section(page, name);
    assert.deepEqual(status(s), ["Needs attention", "Not answering"], name);
    assert.equal(fact(s, "Machine"), "Studio", name);
    assert.equal(fact(s, "Last seen"), "12 min ago", name);
    const names = facts(s).map(([n]) => n);
    assert.deepEqual(names.slice(names.indexOf("Status"), names.indexOf("Status") + 4), ["Status", "Machine", "Last seen", "Last checked"], `${name}: the machine right under it`);
  }
});

test("a failed check: one plain line, the tool's own output only under Details, and one way on", () => {
  const raw = "You are not logged into any GitHub hosts. To log in, run: gh auth login";
  set({ connections: [conn("github")], profiles: [prof("github", { auth_state: "expired", auth_reason: raw, last_health_error: raw })] });
  for (const [page, name] of [[profileOf("github"), "Sign-in"], [detailOf("github"), "Health"]]) {
    const s = section(page, name);
    assert.equal(s.props.action, "Sign in again", name);
    assert.deepEqual(status(s), ["Needs attention", "Signed out"], name);
    const [details] = byTag(s.kids, "details");
    assert.ok(details && !("open" in details.props), `${name}: folded`);
    assert.match(words(details.kids), /gh auth login/, name);
    const lines = byTag(s.kids, "row").flatMap((r) => [r.props.line ?? "", words(r.kids)]).join("\n");
    assert.doesNotMatch(lines, /gh auth login/, `${name}: never on a row`);
  }
});

test("Health names what a state is about, as a row, where there are several profiles", () => {
  const two = [prof("github"), prof("github", { id: "ipr_2", name: "Home", slug: "home", auth_state: "expired" })];
  set({ connections: [conn("github")], profiles: two });
  const s = section(detailOf("github"), "Health");
  assert.equal(fact(s, "Affects"), "Home");
  assert.deepEqual(status(s), ["Needs attention", "Signed out"], "whose it is, not said again under Status");
  set({ connections: [conn("github")], profiles: [two[1]] });
  assert.equal(fact(section(detailOf("github"), "Health"), "Affects"), undefined, "with one, the page is about it already");
});

// ------------------------------------------------------------------ access level, and what ends by itself

test("Last error on the integration's page: never its Status again, nor the way to the page it is on; what says more stays", () => {
  const HERE = "sign in again in Settings \u2192 Integrations";
  const last = (id, ...profiles) => {
    set({ connections: [conn(id)], profiles: profiles.map((o, i) => prof(id, { id: `ipr_${i}`, name: ["Work", "Home"][i], ...o })) });
    const s = section(detailOf(id), "Health");
    assert.equal(status(s)[1], "Signed out");
    return byTag(s.kids, "row").filter((r) => r.props.name.startsWith("Last error")).map((r) => [r.props.name, r.props.line]);
  };
  const out = (last_health_error) => ({ auth_state: "expired", last_health_error });
  assert.deepEqual(last("rippling", out(`Rippling is not signed in \u2014 ${HERE}`)), [], "Signed out, said once");
  assert.deepEqual(last("rippling", out(`Linear moved to hosted sign-in \u2014 ${HERE}`)), [["Last error", "Linear moved to hosted sign-in"]], "sent nowhere: it is here");
  assert.deepEqual(last("github", out("The server refused the sign-in")), [["Last error", "The server refused the sign-in"]]);
  // More in Details: its row stays, with them under it.
  assert.deepEqual(last("github", out("You are not logged into any GitHub hosts. To log in, run: gh auth login")).map(([n]) => n)[0], "Last error");
  // Of two, one that says nothing new gives way to one that does; another's error is not the signed-out one's Status.
  assert.deepEqual(last("rippling", out(`Rippling is not signed in \u2014 ${HERE}`), { auth_state: "unreachable", last_health_error: "Connection timed out" }), [["Last error: Home", "Connection timed out"]]);
  assert.deepEqual(D.lastErrorOf([prof("rippling", { auth_state: "expired" }), prof("rippling", { id: "ipr_2", name: "Home", last_health_error: "Rippling is not signed in" })], "Signed out")?.name, "Last error: Home");
});

test("a level kept above what is offered now is the highest offered, on the integration's page as on the profile's; one under them all stays its own", () => {
  const two = byId("linear");
  assert.deepEqual(two.levels, ["read_only", "standard"], "Admin is not offered");
  const says = (e, capability_tier) => [D.profileState(e, conn(e.id), prof(e.id, { capability_tier }), [mac()]).word, C.accessLevelSays(e, [{ capability_tier }])];
  assert.deepEqual(says(two, "admin"), ["Standard", "Standard"], "an old Admin");
  assert.deepEqual(says(two, "read_only"), ["Read-only", "Read-only"]);
  assert.deepEqual(says(two, undefined), ["Standard", "Standard"], "kept without one: the hub's own default");
  const high = byId("opentofu");
  assert.deepEqual(high.levels, ["standard", "admin"], "Read-only is not offered");
  assert.deepEqual(says(high, "read_only"), ["Read-only", "Read-only"], "never raised unasked");
  assert.deepEqual(says(high, "admin"), ["Admin", "Admin"]);
  assert.equal(D.profileState({ auth: "none", tier: "open" }, conn("x"), prof("x", { capability_tier: "admin" }), [mac()]).word, "Admin", "what it offers not known: as it is kept");
  set({ connections: [conn("linear")], profiles: [prof("linear", { capability_tier: "admin" })] });
  const page = detailOf("linear");
  assert.deepEqual([fact(section(page, "Profiles"), "Work"), fact(section(page, "Health"), "Access level")], ["Standard", "Standard"]);
});

test("before the machines have come none is said to be gone: Health stays well, and Pair browser is there to press", () => {
  const at = (id, o) => {
    set({ connections: [conn(id)], machines: [], ...o });
    const s = section(detailOf(id), "Health");
    return [...status(s), s.props.action];
  };
  const github = { profiles: [prof("github")] };
  assert.deepEqual(at("github", { ...github, loaded: false }), ["Connected", undefined, "Test connection"]);
  assert.deepEqual(at("github", github), ["Needs attention", "Not answering", "Test connection"], "come, and it is not among them");
  assert.deepEqual(at("your-browser", { loaded: false }), ["Disconnected", "Not paired", "Pair browser"]);
  assert.deepEqual(at("your-browser", {}), ["Needs attention", "Not answering", undefined]);
});

test("before the profiles have come, a place given some of them is never said to have none", () => {
  const places = [{ key: "atlas", name: "Atlas", place: { kind: "project", project: "atlas" } }, { key: "home", name: "Personal & Home", place: { kind: "home" } }];
  const given = (integration, profile) => ({ integration_id: integration, place: places[0].place, all_profiles: false, profiles: [{ profile, max_capability_tier: "standard" }] });
  const says = (id, o) => {
    set({ places, connections: [conn(id)], ...o });
    return facts(section(detailOf(id), "Access"));
  };
  for (const [id, name] of [["github", "Work"], ["your-browser", "Chrome"]]) {
    const policies = [given(id, "ipr_1")];
    assert.deepEqual(says(id, { policies, profilesLoaded: false }), [["Atlas", ""], ["Personal & Home", "No access"]], `${id}: on their way`);
    assert.deepEqual(says(id, { policies, profiles: [prof(id, { name })] }), [["Atlas", `${name}, standard`], ["Personal & Home", "No access"]], `${id}: come`);
    assert.deepEqual(says(id, { policies })[0], ["Atlas", "No access"], `${id}: come, and the one it was given is gone`);
  }
});

test("Access level: each level the profiles hold, lowest first; nothing where none is offered", () => {
  const gh = byId("github");
  assert.equal(C.accessLevelSays(gh, [{ capability_tier: "read_only" }]), "Read-only");
  assert.equal(C.accessLevelSays(gh, [{ capability_tier: "standard" }, {}]), "Standard", "one kept without a level is standard");
  assert.equal(C.accessLevelSays(gh, [{ capability_tier: "read_only" }, { capability_tier: "standard" }]), "Read-only, Standard");
  assert.equal(C.accessLevelSays(gh, [{ capability_tier: "admin" }, { capability_tier: "read_only" }, { capability_tier: "admin" }]), "Read-only, Admin");
  assert.equal(C.accessLevelSays(gh, []), "");
  assert.equal(C.accessLevelSays({ levels: [] }, [{ capability_tier: "standard" }]), "");
  set({ connections: [conn("github")], profiles: [prof("github"), prof("github", { id: "ipr_2", name: "Home", slug: "home", capability_tier: "read_only" })] });
  assert.equal(fact(section(detailOf("github"), "Health"), "Access level"), "Read-only, Standard");
  assert.equal(fact(section(profileOf("github"), "Sign-in"), "Access level"), undefined, "a profile's own page says it once, as Can do's control");
  set({ connections: [conn("your-browser")], profiles: [prof("your-browser", { name: "Chrome", node_id: "n1" })] });
  assert.equal(fact(section(detailOf("your-browser"), "Health"), "Access level"), "Standard", "a paired browser's Health too");
  // The choice of a level stays in Can do alone.
  assert.equal(source(`${DIR}/Profile.tsx`).match(/<SegRow name="Level"/g).length, 1);
});

test("what ends by itself: a vault's lock and one-time access, only while there is an end", () => {
  const now = Date.now();
  const at = (k, ps, grants) => D.endsOf({ id: "bitwarden" }, k, ps, grants, now).map((f) => [f.name, f.value, f.line]);
  const ok = [prof("bitwarden")];
  const open = (until_ms) => ({ vault_state: { state: "unlocked", ...(until_ms ? { until_ms } : {}) } });
  assert.deepEqual(at({}, ok, []), [], "no end kept: nothing said");
  assert.deepEqual(at(open(now + 42 * 60_000), ok, []), [["Auto-lock", "In 42 minutes", undefined]]);
  assert.deepEqual(at(open(0), ok, []), [["Auto-lock", "Off", undefined]]);
  assert.deepEqual(at(open(now - 1), ok, []), [], "its time ran out");
  assert.deepEqual(at({ vault_state: { state: "locked" } }, ok, []), []);
  assert.deepEqual(at(open(now + HOUR), [prof("bitwarden", { auth_state: "locked" })], []), []);
  const grant = (o) => ({ id: "g", thread: "t1", integration_id: "bitwarden", profile: "ipr_1", expires_at: now + 2 * HOUR, ...o });
  assert.deepEqual(at({}, ok, [grant({})]), [["One-time access", "Expires in 2 hours", undefined]]);
  assert.deepEqual(at({}, ok, [grant({}), grant({ id: "g2", thread: "t2", expires_at: now + HOUR })]), [["One-time access", "First expires in 60 minutes", "2 threads"]]);
  assert.deepEqual(at({}, ok, [grant({ expires_at: now }), grant({ profile: "ipr_9" }), grant({ integration_id: "github" })]), [], "ended, another profile's, another integration's");
  assert.equal(at({}, ok, [grant({ profile: undefined })]).length, 1, "one given for the whole integration covers it");
});

test("a vault whose time ran out reads Locked on its profile, as it does on the integration", () => {
  const until_ms = Date.now() - 1000;
  const k = conn("bitwarden", { vault_state: { state: "unlocked", until_ms } });
  set({ connections: [k], profiles: [prof("bitwarden")] });
  const locked = ["Disconnected", "Locked. Pill cannot unlock it from here yet."];
  assert.deepEqual(status(section(profileOf("bitwarden"), "Sign-in")), locked);
  assert.deepEqual(status(section(detailOf("bitwarden"), "Health")), locked);
  world.connections = [{ ...k, vault_state: { state: "unlocked", until_ms: Date.now() + 42 * 60_000 } }];
  const s = section(profileOf("bitwarden"), "Sign-in");
  assert.deepEqual(status(s), ["Connected", undefined]);
  assert.equal(fact(s, "Auto-lock"), "In 42 minutes");
});

test("a vault that unlocks per lease reads Connected, and what a profile of it has of its own to say is said (NI-W4)", () => {
  const bw = byId("bitwarden");
  const shut = conn("bitwarden", { vault_state: { state: "locked" } });
  const says = (auth_state) => {
    const p = prof("bitwarden", { auth_state, capability_tier: "admin" });
    const s = P.signInState(bw, shut, p, [mac()], undefined, true);
    return [C.health(bw, shut, [p], [mac()], Date.now(), undefined, true).word, D.profileState(bw, shut, p, [mac()], undefined, true).word, s.word, s.fix];
  };
  for (const st of ["ok", "locked"]) assert.deepEqual(says(st), ["Connected", "Admin", "Connected", undefined], `${st}: its Vault row says the lock`);
  assert.deepEqual(says("unchecked"), ["Disconnected", "Disconnected", "Disconnected", "Sign in"]);
  assert.deepEqual(says("unreachable"), ["Disconnected", "Disconnected", "Disconnected", undefined]);
  assert.match(source(`${DIR}/Profile.tsx`), /endsOf\(props\.entry, hasFeature\("vault_lease"\) && isLeaseVault\(props\.entry\) \? undefined : props\.k, /, "its Vault row and an Auto-lock row are never both drawn");
});

test("Locked is said alike on every screen, whatever a profile of the vault last checked as (Review 1 Minor 3)", () => {
  const shut = conn("bitwarden", { vault_state: { state: "unlocked", until_ms: Date.now() - 1000 } });
  const stateOf = (k, auth_state) => {
    set({ connections: [k], profiles: [prof("bitwarden", { auth_state })] });
    const listed = byTag(section(detailOf("bitwarden"), "Profiles").kids, "row").find((r) => r.props.name === "Work");
    return [status(section(detailOf("bitwarden"), "Health")), [words(listed.kids), listed.props.line], status(section(profileOf("bitwarden"), "Sign-in"))];
  };
  const why = "Locked. Pill cannot unlock it from here yet.";
  for (const st of ["ok", "locked", "unreachable", "unchecked"]) assert.deepEqual(stateOf(shut, st), [["Disconnected", why], ["Disconnected", "Locked"], ["Disconnected", why]], st);
  // Only a setup left before it finished has a sign-in to go on with.
  const fixOf = (auth_state) => {
    set({ connections: [shut], profiles: [prof("bitwarden", { auth_state })] });
    return section(profileOf("bitwarden"), "Sign-in").props.action;
  };
  assert.equal(fixOf("unchecked"), "Sign in", "Locked, and its sign-in still offered (Review 2 Minor 3)");
  assert.equal(fixOf("ok"), "Test connection", "a vault that is only locked has nothing to sign in to");
  // What Health says before Locked, the profile's row and page say too.
  assert.deepEqual(stateOf(shut, "missing_binary"), Array(3).fill(["Needs attention", "Not installed"]));
  assert.deepEqual(stateOf(shut, "permission_revoked"), Array(3).fill(["Needs attention", "Not allowed"]));
  assert.equal(C.profileLocked(shut, { auth_state: "expired" }), false, "signed out: its own fault and fix");
  assert.equal(C.profileLocked(conn("bitwarden"), { auth_state: "ok" }), false, "no vault state kept: open");
});
