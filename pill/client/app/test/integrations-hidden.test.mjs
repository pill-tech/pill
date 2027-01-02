// Settings → Integrations: the built-ins held back until their sign-in is ready (itm_01MAH8FHDSXN8VZ3WCQF44M3PQ). They
// ship (their manifests stay in the roster) and no member is offered one: not on a shelf, not by a search, not by the
// hub's own answer. The hub refuses to connect them, from a list of its own: the two are held 1:1 here.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const items = CAT.map(C.findableEntry);

const HELD = ["drata", "microsoft-sentinel", "quickbooks"];
/** Held back until they signed in on their vendors' hosted servers, and offered again since. */
const BACK = ["confluence", "datadog", "jira", "linear", "neon", "posthog", "sentry", "stripe", "supabase", "todoist"];

test("the three held back, each by its catalog id and its manifest's, and no other", () => {
  assert.equal(HELD.length, 3);
  assert.deepEqual([...C.HIDDEN_CATALOG_IDS].sort(), HELD.flatMap((id) => [id, `dev.pill.${id}`]).sort());
  for (const id of ["cloudflare", "dev.pill.cloudflare", "vdirsyncer", "dev.pill.vdirsyncer", "figma", "dev.pill.figma", "google-analytics", "dev.pill.google-search-console", "figma-code-connect", "stripe-link", "flyctl", "railway", "netlify", "heroku", "planetscale", "dev.pill.flyctl", "dev.pill.figma-code-connect", "dev.pill.stripe-link", ...BACK.flatMap((id) => [id, `dev.pill.${id}`])]) assert.equal(C.hidden(id), false, id);
});

test("the app and the hub hold back the same ones (HIDDEN_BUILT_IN_INTEGRATIONS)", () => {
  const rust = readFileSync(resolve(here, "../../../crates/hub/src/integrations.rs"), "utf8");
  const body = /pub const HIDDEN_BUILT_IN_INTEGRATIONS: &\[&str\] = &\[([^\]]*)\];/.exec(rust)?.[1];
  assert.ok(body, "the hub's list");
  const hub = [...body.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(hub, [...hub].sort(), "sorted");
  assert.deepEqual(hub.flatMap((id) => [id, `dev.pill.${id}`]).sort(), [...C.HIDDEN_CATALOG_IDS].sort());
});

/** The staged ones by the feature each waits for, sorted by catalog id. */
const CLIS = "integration_dev_clis_native_login";
const CALENDAR = "integration_vdirsyncer";
const STAGED_BY = [["flyctl", CLIS], ["heroku", CLIS], ["netlify", CLIS], ["planetscale", CLIS], ["railway", CLIS], ["vdirsyncer", CALENDAR]];
const STAGED = STAGED_BY.map(([id]) => id);

test("six more are offered only where the hub says each one's own feature: the same ones, by the same, as the hub's (STAGED_BUILT_IN_INTEGRATIONS)", async () => {
  const rust = readFileSync(resolve(here, "../../../crates/hub/src/integrations.rs"), "utf8");
  const consts = Object.fromEntries([...rust.matchAll(/^pub const ([A-Z_]+): &str = "([^"]+)";/gm)].map(([, name, value]) => [name, value]));
  const hub = [.../pub const STAGED_BUILT_IN_INTEGRATIONS: &\[\(&str, &str\)\] = &\[([^\]]*)\];/.exec(rust)[1].matchAll(/\("([^"]+)", ([A-Z_]+)\)/g)].map(([, id, name]) => [id, consts[name]]);
  assert.deepEqual(hub, STAGED_BY);
  assert.deepEqual(C.STAGED_BUILT_INS, STAGED_BY);
  assert.deepEqual([...C.STAGED_CATALOG_FEATURES], STAGED_BY.flatMap(([id, feature]) => [[id, feature], [`dev.pill.${id}`, feature]]));
  assert.deepEqual(C.STAGED_FEATURES, [CLIS, CALENDAR]);
  assert.ok(STAGED.every((id) => !HELD.includes(id)), "each on one list");
  const A = await load("settings/integrations/api", {
    "../../sync": "const status = () => null, hubTakesSignInCodes = () => true, link = () => 0, send = () => ({ answer: Promise.resolve({ ok: true, output: {} }) }), read = async () => ({}), useHealth = () => () => null, useRow = () => () => null, useRows = () => () => [], useRowsLoaded = () => () => true;",
    "./sync": "const status = () => null;",
    "../areaPage": "const shared = (f) => f;",
    "@pill/sync": "const keptOffDevice = () => true;",
  });
  const none = () => false;
  const answer = BUNDLED_MANIFESTS.filter((m) => STAGED.includes(m.folder) || m.folder === "github");
  // An older hub, or one on Stable, answers without them, or (one from before they were held back) with them; before
  // any answer the bundled roster is drawn. None of these draws one, and an app ahead of its hub never offers a sheet
  // that hub refuses.
  for (const [where, said] of [["no answer yet", null], ["a hub that leaves them out", answer.filter((m) => m.folder === "github")], ["a hub that lists them", answer]]) {
    const off = A.catalogOf(BUNDLED_MANIFESTS, said, true, true, none);
    for (const id of STAGED) for (const by of [id, `dev.pill.${id}`]) assert.equal(C.entryOf(off, by), undefined, `${where}: ${by}`);
    assert.ok(C.entryOf(off, "github"), where);
    const on = A.catalogOf(BUNDLED_MANIFESTS, said, true, true, () => true);
    assert.ok(STAGED.every((id) => C.entryOf(on, id)), `${where}, offered`);
    assert.deepEqual(on.filter((e) => !STAGED.includes(e.id)).map((e) => e.id), off.map((e) => e.id), "nothing else moves");
    // One feature offers its own alone: Calendar & Contacts with no hosting CLI, and those without it.
    for (const only of [CLIS, CALENDAR]) {
      const one = A.catalogOf(BUNDLED_MANIFESTS, said, true, true, (feature) => feature === only);
      for (const [id, feature] of STAGED_BY) for (const by of [id, `dev.pill.${id}`]) assert.equal(!!C.entryOf(one, by), feature === only, `${where}, ${only} alone: ${by}`);
    }
  }
  // One connected before is still named by what asks for it, and links to no page there; offered, it has its page.
  const off = A.catalogOf(BUNDLED_MANIFESTS, null, true, true, none);
  const named = C.namedEntry(off, "flyctl");
  assert.deepEqual([named?.name, C.settingsPathOf(named)], ["Fly.io", []]);
  assert.equal(C.namedEntry(off, "dev.pill.flyctl")?.id, "flyctl");
  assert.deepEqual(C.settingsPathOf(C.namedEntry(CAT, "flyctl")), ["flyctl"]);
  // Nor is it said to be retired: it ships, and only is not offered here.
  assert.deepEqual(C.removedOf(STAGED.map((id) => ({ id: `icn_${id}`, integration_id: id, tier: "standard" })), C.shippedIds(BUNDLED_MANIFESTS)), []);
  // It is listed Unlisted, with its Disconnect, only once the hub has said what it offers and that is not among it: never
  // while that is not known, nor where it has its page.
  const kept = STAGED.flatMap((id) => [id, `dev.pill.${id}`]).map((id) => ({ id: `icn_${id}`, integration_id: id, tier: "standard" }));
  assert.deepEqual(C.unlistedOf(kept, off).map(({ k, e }) => [k.id, e.id]), kept.map((k) => [k.id, k.integration_id.replace("dev.pill.", "")]));
  assert.deepEqual([C.unlistedOf(kept), C.unlistedOf(kept, CAT), C.unlistedOf([{ id: "k", integration_id: "railway", tier: "custom" }], off)], [[], [], []]);
  assert.deepEqual(C.unlistedOf([{ id: "k", integration_id: "quickbooks" }], CAT).map((x) => x.e.id), ["quickbooks"], "one held back everywhere is, whatever the catalog");
  // Settings' own search is one list for every hub: it names none of them.
  assert.ok(C.withoutStaged(CAT).every((e) => !STAGED.includes(e.id)), "by default, none");
  assert.match(asEnglish(readFileSync(resolve(here, "../src/settings/findSettings.ts"), "utf8")), /withoutStaged\(buildCatalog\(BUNDLED_MANIFESTS\)\)/);
});

test("each still ships, and none is in the catalog, by either id, bundled or as a hub answers it", () => {
  // A hub from before still lists them: its answer never brings one back.
  const answered = C.buildCatalog(BUNDLED_MANIFESTS, BUNDLED_MANIFESTS.filter((m) => HELD.includes(m.folder)));
  for (const id of HELD) {
    const m = BUNDLED_MANIFESTS.find((x) => x.folder === id);
    assert.equal(m?.id, `dev.pill.${id}`, `${id} ships`);
    assert.ok(C.toEntry(m), `${id} still reads`);
    for (const cat of [CAT, answered]) for (const by of [id, m.id]) assert.equal(C.entryOf(cat, by), undefined, by);
  }
  assert.equal(CAT.length, BUNDLED_MANIFESTS.length - HELD.length);
  for (const id of ["cloudflare", "figma", "google-analytics", "google-search-console", "figma-code-connect", "stripe-link", "flyctl", "railway", "netlify", "heroku", "planetscale", ...BACK]) assert.ok(C.entryOf(CAT, id), `${id} is offered`);
});

test("no search finds one, by its name, its tool or another name", () => {
  for (const id of HELD) {
    const e = C.toEntry(BUNDLED_MANIFESTS.find((m) => m.folder === id));
    for (const q of [e.name, id, ...C.others(e)]) assert.ok(!C.search(items, q).some((f) => f.key === id), `${q} finds ${id}`);
  }
});

test("nothing offered leans on one: no sign-in needs it, no page points to it instead", () => {
  for (const e of CAT) {
    assert.ok(!(e.setup.requires_integrations ?? []).some(C.hidden), `${e.id} signs in with one held back`);
    assert.ok(!e.instead || !C.hidden(e.instead.id), `${e.id} points to one held back`);
  }
});

// ------------------------------------------------------------------ one connected before, asked for

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/**
 * Runs `src/<rel>.tsx` with no page, handing out `names` it does not export: every import is stood in for but those in
 * `real`, and an element is the words and links in it.
 */
async function open(rel, names, real) {
  const js = ts.transpileModule(asEnglish(readFileSync(resolve(here, `../src/${rel}.tsx`), "utf8")), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__held_${Math.random().toString(36).slice(2)}`;
  const Show = (p) => { const on = typeof p.when === "function" ? p.when() : p.when; const kid = p.children[0]; return on ? (typeof kid === "function" ? kid(() => on) : p.children) : (p.fallback ?? []); };
  const h = (type, props, ...children) => (type === Show ? Show({ ...props, children }) : [props?.href ? `href:${props.href}` : "", ...children].flat(9).filter((x) => typeof x === "string" && x));
  globalThis[deps] = { stub, h, real: { "solid-js": { createMemo: (f) => f, createSignal: (v) => [() => v, () => {}], Show }, ...real } };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, list, spec) => {
      const own = list.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${own.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-held-")), "m.mjs");
  writeFileSync(out, `const __h = globalThis.${deps}.h; const __F = null;\n${body}\nexport { ${names.map((n) => `${n} as __${n}`).join(", ")} };`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : "");
const asked = (id) => ({ id: "irq_1", integration_id: id, thread: "thr_1", place: { kind: "home" }, requested_tier: "standard", state: "open", reason: "" });
/** The hub's rows with `id` connected on another machine than the thread's, turned off for others by its owner. */
const rowsWith = (id) => ({ connections: () => [{ id: "icn_1", integration_id: id, default_node_id: "nod_a", proxy_allowed: false }], profiles: () => [], policies: () => [], policiesLoaded: () => true, profilesLoaded: () => true });
const apiFor = (id) => ({
  useCatalog: () => () => CAT,
  integrationRows: () => rowsWith(id),
  useMachines: () => Object.assign(() => [{ id: "nod_a", name: "Mac Studio" }], { loaded: () => true }),
  useAccessRequest: () => () => asked(id),
  connectionOf: (rows, x) => rows.find((k) => k.integration_id === x),
  profilesOf: (rows, x) => rows.filter((p) => p.integration_id === x),
  sandboxesIntegrations: () => true,
});
const shared = { "../../ui": { cap: C.cap }, "../ui": { str, cap: C.cap }, "../../model": { useModel: () => ({ projects: () => [] }) }, "../model": { useModel: () => ({ projects: () => [] }) } };
const cardFor = (id) =>
  open("settings/integrations/AccessRequestCard", ["useRequest", "Made", "OnlyOn"], {
    ...shared,
    "./api": apiFor(id),
    "./catalog": C,
    "./ThreadSuggestCard": { runsWhere: () => ({ node: "nod_b", sandbox: false }) },
    "../../route": { hashOf: (x) => `#${x}`, settingsAt: (...p) => p.join("/") },
  });

test("a request for one connected before it was held back names it, on its card and in the phone's Inbox (Review 1 P2-1)", async () => {
  for (const [id, name] of [["quickbooks", "QuickBooks"], ["microsoft-sentinel", "Microsoft Sentinel"], ["github", "GitHub"]]) {
    assert.equal(!!C.entryOf(CAT, id), id === "github", `${id}: the catalog itself is unchanged`);
    const card = await cardFor(id);
    const q = card.__useRequest(() => "irq_1");
    assert.equal(q.name(), name);
    assert.equal(q.title(), card.requestTitle(card.placeWord({ kind: "home" }, []), name, undefined));
    assert.ok(q.title().includes(name) && !q.title().includes("An integration"), q.title());
    // The rest of the card reads the entry too: its owner's switch for other machines is still said.
    assert.ok(q.onlyOn().includes("Mac Studio"), `${id}: ${q.onlyOn()}`);

    const inbox = await open("asks/MobileInbox", ["RequestRow"], { ...shared, "../settings/integrations/api": apiFor(id), "../settings/integrations/catalog": C, "../settings/integrations/AccessRequestCard": card });
    const row = inbox.__RequestRow({ request: asked(id), showProject: false });
    assert.ok(row.includes(q.title()), `${id}: ${JSON.stringify(row)}`);
  }
});

test("one held back has no page in Settings, so its card links to none; one offered keeps its links", async () => {
  const card = await cardFor("quickbooks");
  const parts = (id) => {
    const entry = C.namedEntry(CAT, id);
    return {
      made: card.__Made({ entry, profile: undefined, decision: "grant_to_project", level: "standard" }),
      only: card.__OnlyOn({ says: "Only on Mac Studio", entry, on: false, busy: false, cannot: "", onChange() {} }),
    };
  };
  const held = parts("quickbooks");
  assert.deepEqual(held.made, []);
  assert.ok(!held.only.join(" ").includes("Open"), JSON.stringify(held.only));
  const offered = parts("github");
  assert.ok(offered.made.includes("href:#integrations/github"), JSON.stringify(offered.made));
  assert.ok(offered.only.join(" ").includes("GitHub"), JSON.stringify(offered.only));
  assert.deepEqual([C.settingsPathOf(C.namedEntry(CAT, "microsoft-sentinel"), { id: "ipf_1", slug: "work" }), C.settingsPathOf(C.namedEntry(CAT, "github"), { id: "ipf_1", slug: "work" }), C.settingsPathOf(undefined)], [[], ["github", "work"], []]);
});

test("one held back is listed as connected only where a connection of it is kept, and stays out of the catalog then too", () => {
  assert.deepEqual(C.unlistedOf([]), []);
  assert.deepEqual(C.unlistedOf(CAT.map((e) => ({ id: e.id, integration_id: e.id }))), [], "nothing offered is Unlisted");
  for (const id of HELD) {
    for (const by of [id, `dev.pill.${id}`]) assert.deepEqual(C.unlistedOf([{ id: "k", integration_id: by }]).map((x) => x.e.id), [id], by);
    assert.equal(C.entryOf(CAT, id), undefined);
    assert.ok(!items.some((f) => f.key === id), id);
    assert.deepEqual(C.settingsPathOf(C.namedEntry(CAT, id)), [], `${id} has no page`);
  }
});

test("each held back keeps what signing in again needs: its way in, its fields and its secrets, as it ships", () => {
  for (const id of HELD) {
    const e = C.namedEntry(CAT, id);
    const m = BUNDLED_MANIFESTS.find((x) => x.folder === id);
    assert.deepEqual(e.setup, m.auth, id);
    assert.ok(e.auth, `${id} says how it signs in`);
  }
});

test("a past request for one held back names it in the Inbox's History", () => {
  const src = asEnglish(readFileSync(resolve(here, "../src/asks/InboxHistory.tsx"), "utf8"));
  assert.match(src, /namedEntry\(catalog\(\), e\.integration\)\?\.name/);
});

test("namedEntry: either id, the same entry each time, and nothing for what never shipped", () => {
  for (const id of HELD) {
    const e = C.namedEntry(CAT, id);
    assert.equal(e?.id, id);
    assert.equal(C.namedEntry(CAT, `dev.pill.${id}`)?.id, id);
    assert.equal(C.namedEntry(CAT, id), e, "read once");
  }
  assert.equal(C.namedEntry(CAT, "github"), C.entryOf(CAT, "github"));
  assert.deepEqual([C.namedEntry(CAT, "no-such-tool"), C.namedEntry(CAT, undefined)], [undefined, undefined]);
});
