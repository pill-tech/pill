// Software Engineering, DevOps & SRE stock Views (`itm_01MACVZJ6C0W9BHN4RG5PWVNEB`, wiki `niches/views-pass3-group-b`,
// `niches/software-devops`): Incident Room, Release Readiness and Service Catalog, each a package under
// `crates/hub/stock_views/software_devops/<slug>/` (waves/active #45218) (manifest.json, index.html, sample.json). Held here: each manifest's
// closed shape and frozen contracts, the sample embedded in the bundle being sample.json exactly, the kit's publish
// lint, and the View's own logic (read from the bundle between its `logic` markers and run alone): the fallback to the
// sample, live rows mapped without inventing fields, statuses derived from evidence, and every Discuss brief within
// the bridge's caps. Then each whole bundle, run (Step 4, waves/active #46425): live writes as CAS patches said only
// once taken, per-slot staleness and retry, the bridged `record.rows` envelope, and the inspector following the list.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { Doc, El, FakeEvent } from "./sidebar-pages-dom.mjs";
import { HEvent, runBundle } from "./stock-view-harness.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");
const { BUNDLE_MOST } = await load("sidebar-pages/cache");
const { makeUi } = await load("sidebar-pages/ui");

const HERE = dirname(fileURLToPath(import.meta.url));
const PILL = resolve(HERE, "../../..");
const NICHE = resolve(PILL, "crates/hub/stock_views/software_devops");
const SLUGS = ["incident_room", "release_readiness", "service_catalog"];
const read = (slug, file) => readFileSync(resolve(NICHE, slug, file), "utf8");
/** The kit each is made for: those on kit 3 (wiki `stock-views-kit-3-retrofit`) are at 2.0.0, and run on the shared harness. */
const KIT = { incident_room: 3, release_readiness: 2, service_catalog: 2 };
const KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
/** The eight frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`). */
const FROZEN = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
/** `DISCUSS_MOST` in sidebar-pages/types.ts. */
const CAPS = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 };
const EXPECT = {
  incident_room: { title: "Incident Room", icon: "activity", contracts: [["incidents", "storage.table@1", "read_write", false], ["tasks", "work.items@1", "read_only", true], ["updates", "comms.inbox@1", "read_only", true]], workflow: "software_devops.incident_response" },
  release_readiness: { title: "Release Readiness", icon: "check-square", contracts: [["matrix", "storage.table@1", "read_write", false]], workflow: "software_devops.release_readiness" },
  service_catalog: { title: "Service Catalog", icon: "layers", contracts: [["services", "storage.table@1", "read_write", false]], workflow: "software_devops.service_ownership" },
};

const between = (text, a, b) => {
  const i = text.indexOf(a);
  const j = text.indexOf(b);
  assert.ok(i >= 0 && j > i, `markers ${a} … ${b}`);
  return text.slice(i + a.length, j);
};
/** The View's pure logic, run alone: no page, no `pill`. */
const logicOf = (slug) => vm.runInNewContext(`${between(read(slug, "index.html"), "/*logic:begin*/", "/*logic:end*/")};LOGIC`, {});
/** A value made in the logic's own realm, as plain JSON here (its arrays and objects have that realm's prototypes). */
const plain = (v) => JSON.parse(JSON.stringify(v));
const sampleOf = (slug) => JSON.parse(read(slug, "sample.json"));
const ok = (items) => ({ ok: true, data: { items, next: null }, rev: "g1" });

test("each manifest is the closed 12-key shape: spec 2, its kit, project scope, frozen contracts kept in the project store", () => {
  const SNAKE = /^[a-z][a-z0-9]*(?:_[a-z0-9]+)*$/;
  for (const slug of SLUGS) {
    const m = JSON.parse(read(slug, "manifest.json"));
    const e = EXPECT[slug];
    assert.deepEqual(Object.keys(m).sort(), KEYS, slug);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, KIT[slug]);
    if (m.kit === 3) assert.equal(m.template_version, "2.0.0");
    assert.equal(m.template_id, `software_devops.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.match(m.template_version, /^\d+\.\d+\.\d+$/);
    assert.equal(m.niche, "software_devops");
    assert.ok(SNAKE.test(slug), `${slug}: a snake_case folder, as build.rs takes it`);
    assert.equal(m.title, e.title);
    assert.equal(m.icon, e.icon);
    assert.ok(ICON_NAMES.includes(m.icon), `${m.icon} is a kit icon`);
    assert.equal(m.scope, "project");
    assert.equal(m.layout, "full");
    assert.ok(m.summary.length > 0 && m.summary.length <= 200);
    assert.ok(m.workflow_id.split(".").every((w) => SNAKE.test(w)) && m.workflow_id.startsWith("software_devops."), `${m.workflow_id}: dotted snake_case words of its niche`);
    assert.equal(m.workflow_id, e.workflow);
    assert.deepEqual(m.contracts.map((c) => [c.slot, c.contract, c.mode, c.optional]), e.contracts);
    assert.equal(m.contracts[0].contract, "storage.table@1", `${slug}: its own table is its first, required slot`);
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), ["contract", "fallback", "mode", "optional", "slot"]);
      assert.ok(FROZEN.includes(c.contract), `${c.contract} is a frozen F2 major`);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.equal(c.fallback, "project_store");
    }
    assert.equal(m.contracts.filter((c) => !c.optional).length, 1, "one required slot");
  }
});

test("each bundle embeds sample.json exactly, passes the kit's lint and uses tokens, words and the bridge alone", () => {
  for (const slug of SLUGS) {
    const html = read(slug, "index.html");
    const css = between(html, "<style>", "</style>");
    assert.deepEqual(JSON.parse(between(html, "/*sample:begin*/", "/*sample:end*/")), sampleOf(slug), `${slug}: the embedded sample is sample.json`);
    assert.deepEqual(lintPage(html, { kit: KIT[slug] }), [], slug);
    assert.ok(Buffer.byteLength(html) < BUNDLE_MOST, `${slug} fits a bundle`);
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|position:\s*fixed|\d+(?:d|s|l)?vh\b|navigator\.clipboard|innerHTML|\beval\(|orange/i, slug);
    assert.doesNotMatch(html, /\p{Extended_Pictographic}/u, `${slug}: no emoji`);
    if (KIT[slug] === 3) assert.match(html, /^<script type="application\/json" id="pill-customize">[^<]*<\/script>\n<main class="u-page u-wb sk sv" id="sv" data-layout="full">/, `${slug}: its settings, then one page`);
    else assert.match(html, /^<main class="u-page sv" id="sv" data-layout="full">/);
    const bar = KIT[slug] === 3 ? ["pill.ui.tabs(", "pill.ui.groupedList("] : ["pill.ui.filterBar("];
    for (const call of [...bar, "pill.ready()", "pill.discuss(", "pill.contract.call(slot, op, input)", "pill.contract.subscribe(slot", 'pill.call("record.rows", args)', "pill.ui.splitPane(", "pill.store.set(", "pill.open("]) assert.ok(html.includes(call), `${slug} calls ${call}`);
    // Real ISO times, no fault fill, no dashed or 1px outline, escaped ids: on either kit.
    assert.doesNotMatch(css, /color-mix\(in srgb, var\(--u-fault\)/, `${slug}: no fault fill`);
    assert.doesNotMatch(css, /dashed/, `${slug}: no dashed outline`);
    assert.doesNotMatch(html, /Just now/, `${slug}: real ISO times`);
    assert.ok(html.includes("CSS.escape"), `${slug}: selectors escape ids`);
    // In High Contrast alone an edge says what a tone did (kit 3's sheet).
    const drawn = css.replace(/@media \(forced-colors: active\) \{(?:[^{}]*\{[^{}]*\})*\s*\}/g, "");
    assert.doesNotMatch(drawn, /(?:^|[;{\s])border(?:-color)?:\s*1px solid/m, `${slug}: no 1px box outline`);
    assert.doesNotMatch(css, /inset 0 0 0 1px/);
    if (KIT[slug] === 3) {
      // A detail of bars, one callout panel and folding sections; its actions quiet beside Discuss; no 2px rule, no typed sign.
      for (const cls of ["u-bar", "u-bar-back", "u-bar-t", "u-acts", "u-pane-body", "u-insp-links", "u-insp-link"]) assert.match(html, new RegExp(`"[^"]*\\b${cls}\\b[^"]*"`), `${slug} draws ${cls}`);
      for (const call of ["skCall(", "skSec(", "skAttn(", "skSearch(", "skMenu("]) assert.ok(html.split("/*parts:end*/")[1].includes(call), `${slug} uses ${call}`);
      assert.doesNotMatch(html, /border-inline-start/, `${slug}: no rule down a callout's side`);
      assert.doesNotMatch(html, /\\u203a|\\u2039|\\u25be|\\u22ef|[\u203a\u2039\u25be\u22ef]/, `${slug}: a chevron is an icon`);
      assert.match(html, /skButton\("Discuss", "pri"/);
      assert.match(html, /skButton\(a\.label, "quiet"/, `${slug}: its other actions are quiet`);
      continue;
    }
    // The kit's minimal inspector, a 2px rule at a callout's start, and no box: no card or panel class, no 1px outline
    // round a row, cell, token or control, and every control and token a capsule (owner rule, pill geometry).
    for (const cls of ["u-insp-head", "u-insp-meta", "u-insp-title", "u-insp-acts", "u-insp-sec", "u-insp-kv", "u-insp-links", "u-insp-link"]) assert.ok(html.includes(`"${cls}"`), `${slug} draws ${cls}`);
    assert.match(html, /\.sv-call \{[^}]*border-inline-start: 2px solid var\(--u-text-2\)/);
    assert.doesNotMatch(html, /(?<![-\w])u-(?:panel|card)\b/, `${slug}: no kit panel or card`);
    // A contract list asks 100 rows at most (VIEW_CONTRACT_LIST_MOST); pill.data.list is another API (1 to 10000).
    // --u-fault is one word or a 2px rule, never a fill; no dashed outlines; real times, never "Just now" (#45811).
    for (const sel of ["\\.sv-kpi", "\\.sv-tool \\.u-filterbar-q > \\.u-input"]) assert.match(css, new RegExp(`${sel} \\{[^}]*border-radius: var\\(--u-r-pill\\)`), `${slug}: ${sel} is a capsule`);
    assert.match(css, /\.sv-tool \.u-filterbar-q > \.u-input \{[^}]*border-color: transparent/, `${slug}: the search box has no outline`);
    // Severity, state and gaps are words in stepped ink: no rule of a token fills, rounds or outlines it (owner, Group B).
    const tokens = [...css.matchAll(/([^{}]*\.sv-tok[^{}]*)\{([^}]*)\}/g)];
    assert.ok(tokens.length >= 4, `${slug}: tokens are styled`);
    for (const [, sel, body] of tokens) assert.doesNotMatch(body, /background|border|padding/, `${slug}: ${sel.trim()} is ink alone`);
    // The kit's .u-sr is absolute: what holds one is positioned, or its words stretch the page past its scrolling pane.
    if (html.includes('"u-sr"')) assert.match(css, /\.sc-n \{ position: relative;/, `${slug}: screen reader words stay in their pane`);
    // Beside the one primary Discuss the inspector's actions are quiet; a decision's own, inline, are soft.
    assert.match(html, /button\(a\.label, "quiet", a\.run, a\.icon\)/, `${slug}: header actions are quiet`);
    assert.match(html, /"soft"/, `${slug}: a decision's own actions are soft tone-step buttons`);
  }
});

test("the logic falls back to the sample unless a slot answers rows, and never changes the sample it copies", () => {
  for (const slug of SLUGS) {
    const L = logicOf(slug);
    assert.equal(L.pick(null), null);
    assert.equal(L.pick({ ok: false, code: "unavailable" }), null);
    assert.equal(L.pick(ok([])), null, "no rows is the sample");
    assert.deepEqual(plain(L.pick(ok([{ id: "a" }]))), [{ id: "a" }]);
    assert.equal(L.fromLive({}), null, `${slug}: nothing live`);
    // Linked discussions and outcomes are named by title only; ids are never baked in.
    assert.doesNotMatch(read(slug, "sample.json"), /"id":\s*"(?:thr|out|prj)_/);
    const titles = L.linkTitles(sampleOf(slug));
    assert.ok(titles.thread.length + titles.outcome.length > 0, `${slug}: names a discussion or outcome to link`);
    const s = sampleOf(slug);
    const before = JSON.stringify(s);
    const d = L.fromSample(s);
    d.items[0].title = "changed";
    assert.equal(JSON.stringify(s), before, `${slug}: the sample is copied`);
  }
});

test("Incident Room: seven incidents, one SEV1 with four alerts across two regions, a shift change and a late update", () => {
  const L = logicOf("incident_room");
  const d = L.fromSample(sampleOf("incident_room"));
  const n = (t) => d.items.filter((x) => L.inTab(x, t)).length;
  assert.deepEqual(["all", "active", "monitoring", "resolved", "handoff", "review"].map(n), [7, 2, 2, 3, 1, 2]);
  const sev1 = d.items.find((x) => x.sev === "SEV1");
  assert.equal(sev1.id, "INC-2041");
  assert.equal(sev1.events.filter((e) => /^Alert:/.test(e.title)).length, 4);
  assert.equal(sev1.alerts, 4);
  assert.deepEqual(plain(sev1.regions), ["eu-west-1", "us-east-1"]);
  assert.deepEqual(plain(sev1.handoff), { from: "R. Okafor", to: "S. Lindqvist", at: "10:00 UTC", accepted: false });
  assert.ok(sev1.events.some((e) => /late/.test(e.detail)), "a late update keeps its place in order");
  const at = plain(sev1.events.map((e) => e.at));
  assert.deepEqual(at, [...at].sort(), "the timeline is in order");
  assert.equal(L.rank(sev1), 0, "an active SEV1 leads");
  // Live: the View's own table, one row per incident keyed by its row id (the incident key a label only); tasks
  // join by the ids a row names, updates by the key as a whole token (INC-204 never takes INC-2041's).
  assert.equal(L.fromLive({ tasks: [{ id: "w1", rev: "1", title: "SEV-1 review template", state: "open" }] }), null, "shared work items never make it live");
  const live = L.fromLive({
    incidents: [
      { id: "r1", rev: "3", cells: { key: "INC-204", title: "API errors", state: "mitigating", severity: "sev1", commander: "R. Okafor", task_ids: "w1, w9" } },
      { id: "r1", rev: "3", cells: { key: "INC-204", title: "the same row again" } },
      { id: "r2", rev: "1", cells: { key: "INC-2041", title: "Checkout latency", handoff_to: "S. Lindqvist", handoff_at: "2026-12-21T10:00:00Z" } },
      { id: "r3", rev: "1", cells: { key: "INC-2041", title: "follow-up: add pool alarm", state: "done-ish" } },
    ],
    tasks: [{ id: "w1", rev: "1", title: "Add pool alarm", state: "open" }],
    updates: [{ id: "m1", subject: "INC-2041 paged on-call", received_at: "2026-12-21T09:00:00Z", state: "unread" }, { id: "m2", subject: "re INC-204: rollback", received_at: "2026-12-21T09:01:00Z", state: "read" }],
  });
  assert.deepEqual(plain(live.items.map((x) => [x.id, x.key, x.state, x.sev, x.events.map((e) => e.title)])), [
    ["r1", "INC-204", "Mitigating", "SEV1", ["re INC-204: rollback"]],
    ["r2", "INC-2041", "Not supplied", null, ["INC-2041 paged on-call"]],
    ["r3", "INC-2041", "done-ish", null, ["INC-2041 paged on-call"]],
  ], "unique by row id, two rows may share a key, joins on whole tokens, unknown state kept as said");
  assert.deepEqual(plain(live.items[0].tasks), [{ id: "w1", title: "Add pool alarm", state: "Open" }, { id: "w9", title: "Follow-up task", state: "Not found" }]);
  assert.deepEqual(plain([live.items[1].handoff.to, live.items[1].handoff.accepted, live.responders]), ["S. Lindqvist", false, ["R. Okafor", "S. Lindqvist"]]);
  assert.ok(L.numOf({ key: "INC-999" }) < L.numOf({ key: "INC-2041" }), "Newest compares numbers");
});

test("Release Readiness: 24 cells whose status comes from evidence; a changed candidate leaves yesterday's proof behind", () => {
  const L = logicOf("release_readiness");
  const s = sampleOf("release_readiness");
  const d = L.fromSample(s);
  assert.equal(d.items.length, d.services.length * d.environments.length);
  assert.deepEqual([d.services.length, d.environments.length], [6, 4]);
  const by = {};
  for (const c of d.items) by[c.status] = (by[c.status] ?? 0) + 1;
  assert.deepEqual(by, { Ready: 7, Mismatch: 2, "No proof": 1, "Not deployed": 11, "Stale check": 2, Failed: 1 });
  const n = (t) => d.items.filter((x) => L.inTab(x, t)).length;
  assert.deepEqual(["all", "proof", "mismatch", "ready", "pending"].map(n), [24, 4, 2, 7, 11]);
  const cell = d.items.find((c) => c.id === "checkout-api@staging");
  const svc = d.byKey["checkout-api"];
  assert.equal(L.status(cell, svc), "Ready");
  assert.equal(L.status(cell, { ...svc, candidate: { rev: "ffff000", digest: "sha256:0" } }), "Mismatch", "a new candidate: the old build's checks no longer count");
  assert.equal(L.status({ ...cell, rollback: null }, svc), "No proof");
  assert.equal(L.status({ ...cell, checks: [{ ...cell.checks[0], rev: svc.previous.rev }, cell.checks[1]] }, svc), "Stale check");
  assert.equal(L.short(svc.candidate.digest).length, 12);
  const live = L.fromLive({ matrix: [
    { id: "r1", rev: "1", cells: { service: "api", environment: "prod", candidate_rev: "abc1234", observed_rev: "abc1234", check_name: "Smoke", check_rev: "abc1234", check_result: "success", rollback: "argo rollback" } },
    { id: "r1b", rev: "1", cells: { service: "api", environment: "prod", candidate_rev: "zzz", observed_rev: "zzz" } },
    { id: "r2", rev: "1", cells: { service: "api" } },
    { id: "r3", rev: "1", cells: { service: "web", environment: "prod", observed_rev: "w1", check_name: "CI", check_rev: "w1", check_result: "passed", rollback: "r" } },
    { id: "r4", rev: "1", cells: { service: "api", environment: "stg", candidate_rev: "abc1234", observed_rev: "abc1234", checks: "CI | abc1234 | running", rollback: "r" } },
    { id: "r5", rev: "1", cells: { service: "api", environment: "dev", candidate_rev: "abc1234", observed_rev: "abc1234", checks: "CI | abc1234 | failure", rollback: "r" } },
  ] });
  assert.deepEqual(plain(live.items.map((c) => [c.id, c.ref, c.status])), [["api@prod", "r1", "Ready"], ["web@prod", "r3", "No proof"], ["api@stg", "r4", "No proof"], ["api@dev", "r5", "Failed"]],
    "success passes; no candidate, a running check and a row with no environment stay unknown, never a fault; a second api@prod row is left out");
  assert.deepEqual(["passed", "SUCCESS", "failed", "failure", "error", "running", ""].map((v) => L.resultOf(v)), ["Passed", "Passed", "Failed", "Failed", "Failed", "Pending", "Pending"]);
});

test("Service Catalog: reverse links, dangling references, a cycle kept to direct neighbours and review age", () => {
  const L = logicOf("service_catalog");
  const d = L.fromSample(sampleOf("service_catalog"));
  const n = (t) => d.items.filter((x) => L.inTab(x, t)).length;
  assert.deepEqual(["all", "noowner", "outdated", "dangling"].map(n), [13, 2, 3, 2]);
  const k = (key) => d.byKey[key];
  assert.deepEqual(plain(k("user-prefs").used_by), ["cart-service", "auth-service", "notifications"]);
  assert.deepEqual(plain(k("checkout-api").used_by), []);
  assert.deepEqual(plain(k("checkout-api").dangling), ["geo-lookup"]);
  assert.deepEqual(plain(k("fraud-scorer").dangling), ["feature-store"]);
  assert.deepEqual(plain([k("user-prefs").cycle, k("notifications").cycle]), [["notifications"], ["user-prefs"]]);
  assert.equal(k("webhooks").review_age, 102);
  assert.equal(k("webhooks").outdated, true);
  assert.equal(k("cart-service").outdated, false);
  const live = L.fromLive({ services: [{ id: "a", rev: "1", cells: { key: "api", name: "API", team: "Core", depends_on: "db, cache ,db", last_review: "2020-01-01" } }, { id: "b", rev: "1", cells: { key: "db" } }, { id: "c", rev: "1", cells: { key: "api", name: "API again" } }] });
  assert.deepEqual(plain(live.items.map((x) => [x.key, x.ref])), [["api", "a"], ["db", "b"]], "one service per key");
  assert.equal(L.fromLive({ services: [{ id: "x", rev: "1", cells: { name: "no key" } }] }), null, "a row with no key is skipped, never guessed");
  assert.deepEqual(plain(live.byKey.api.depends_on), ["db", "cache"]);
  assert.deepEqual(plain(live.byKey.api.dangling), ["cache"]);
  assert.deepEqual(plain(live.byKey.db.used_by), ["api"]);
  assert.equal(live.byKey.db.team, null);
});

test("every item's Discuss brief is within the bridge's caps and names the item", () => {
  for (const slug of SLUGS) {
    const L = logicOf(slug);
    const d = L.fromSample(sampleOf(slug));
    for (const x of d.items) {
      const b = L.brief(x, d);
      assert.deepEqual(plain(Object.keys(b).filter((k) => !(k in CAPS))), [], `${slug} ${x.id}: only brief keys`);
      for (const key of ["title", "subject", "kind", "instruction", "prompt", "context"]) if (b[key] !== undefined) assert.ok(typeof b[key] === "string" && b[key].length <= CAPS[key], `${slug} ${x.id} ${key}`);
      assert.ok(b.facts.length >= 1 && b.facts.length <= CAPS.facts, `${slug} ${x.id} facts`);
      for (const [label, value] of b.facts) assert.ok(label.length <= CAPS.fact && typeof value === "string" && value.length <= CAPS.fact, `${slug} ${x.id} ${label}`);
      assert.ok(b.title.includes(x.service ?? x.key ?? x.id), `${slug} ${x.id}: the title names it`);
    }
  }
});


// ---------------------------------------------------------------------------------------------------------------
// The whole bundle, run: its own script in a vm on the stand-in DOM with the kit's real Kit 2 helpers, against a
// stub `pill` whose contract refuses any list over 100 rows (`VIEW_CONTRACT_LIST_MOST`), pages by cursor, takes or
// refuses writes as told and tells slot events; `pill.call("record.rows")` answers the bridge's real envelope.

const ATTR = /^\[([^\]=]+)="([^"]*)"\]$/;
El.prototype.querySelector = function (sel) {
  const m = ATTR.exec(sel.trim());
  const all = this.querySelectorAll(m ? `[${m[1]}]` : sel);
  return (m ? all.filter((e) => e.getAttribute(m[1]) === m[2]) : all)[0] ?? null;
};
El.prototype.focus = function () { this.ownerDocument.activeElement = this; };
El.prototype.scrollIntoView = function () {};
if (!("lastChild" in El.prototype)) Object.defineProperty(El.prototype, "lastChild", { get() { return this.children.at(-1) ?? null; } });
const flush = async (n = 16) => { for (let i = 0; i < n; i++) await new Promise((r) => setImmediate(r)); };
const click = (el) => el.dispatchEvent(new FakeEvent("click"));
const buttons = (root, words) => root.querySelectorAll("button").filter((b) => b.textContent.includes(words));

/** Rows of each View's own table, `n` of them. */
const LIVE = {
  incident_room: { slot: "incidents", row: (i) => ({ id: `r${i}`, rev: "1", cells: { key: `INC-${1000 + i}`, title: `Thing ${i}`, state: "Investigating", commander: "R. Okafor", responders: "S. Lindqvist" } }) },
  release_readiness: { slot: "matrix", row: (i) => ({ id: `r${i}`, rev: "1", cells: { service: `svc${i % 10}`, environment: `env${Math.floor(i / 10)}`, candidate_rev: "aaaaaaa", observed_rev: "aaaaaaa" } }) },
  service_catalog: { slot: "services", row: (i) => ({ id: `s${i}`, rev: "1", cells: { key: `svc${i}`, name: `Service ${i}`, team: i % 2 ? "Core" : "Edge" } }) },
};
const empty = () => ({ ok: true, data: { items: [], next: null }, rev: "g1" });
/** Pages of `n` rows for a View's own table, 100 a page; every other slot empty. */
const paged = (slug, n) => (slot, input) => {
  if (slot !== LIVE[slug].slot) return empty();
  const from = input.cursor ? Number(input.cursor) : 0;
  const items = Array.from({ length: Math.max(0, Math.min(100, n - from)) }, (_, i) => LIVE[slug].row(from + i));
  return { ok: true, data: { items, next: from + 100 < n ? String(from + 100) : null }, rev: "g1" };
};
/** The bridge's answer to a View's `pill.call` read: `{ tool, read, answer: { rows, next_cursor } }`, two pages. */
const ENVELOPE = {
  threads: [["Rollback plan", "Queue permissions"], ["Dev rebuild runbook"]],
  outcomes: [["Release paths tested end to end", "Alerts only fire for real problems"], ["Signed artifacts live"]],
};

/** A kit 3 bundle run on the shared harness (its own markup), read through the same names as the others. */
async function runKit3(slug, pill, seen, narrow) {
  const clock = { now: () => Date.now(), set: (f, ms) => seen.timers.push({ f, ms }), clear() {} };
  const { doc, win, ui } = await runBundle(read(slug, "index.html"), { ...pill, ui: { timeline: makeUi().timeline } }, { narrow, clock });
  win.crypto = globalThis.crypto;
  const $ = (id) => doc.getElementById(id);
  const [list] = ui.groupedLists;
  const chips = () => $("sv-src").children.filter((c) => c.classList.contains("u-chip"));
  const said = (tone) => chips().filter((c) => c.getAttribute("data-tone") === tone).map((c) => c.textContent);
  return {
    doc, ui, list, $, insp: $("sv-insp"), ids: new Proxy({}, { get: (_, id) => $(id) }),
    rows: () => list.groups.reduce((n, g) => n + g.rows.length, 0),
    // Its chip, its words, then what is missing from it: one line, as the others say it.
    source: () => [...said("muted"), $("sv-src").lastChild.textContent, ...said("warn")].join(" "),
    key: (key) => doc.body.dispatchEvent(new HEvent("keydown", { key })),
    title: () => $("sv-title").textContent,
    stands: () => $("sv-overview").querySelector(".sk-lead").textContent,
  };
}

async function mountBundle(slug, { answer = () => empty(), write = () => ({ ok: true, rev: "2" }), stored = null, choose = null, wide = true } = {}) {
  const doc = new Doc();
  doc.createTextNode = (t) => { const n = new El(doc, "#text"); n._text = String(t); return n; };
  const ids = {};
  const mk = (tag, id, cls, role) => { const e = doc.createElement(tag); if (id) { e.setAttribute("id", id); ids[id] = e; } if (cls) e.className = cls; if (role) e.setAttribute("role", role); return e; };
  const main = mk("main", "sv", "u-page sv");
  const top = mk("header", null, "sv-top"); const src = mk("div", null, "sv-src");
  src.append(mk("span", "sv-src-t"), mk("button", "sv-csv", "u-btn quiet"));
  top.append(mk("div", "sv-kpis", "sv-kpis"), src);
  const split = mk("div", "sv-split", "sv-split");
  // A desk's frame: the kit's split pane stacks under 860 px (a phone's list alone, no selection moved by a tab).
  split.clientWidth = wide ? 1200 : 640;
  const list = mk("section", "sv-list", "u-split-list sv-list"); const tool = mk("div", null, "sv-tool");
  tool.append(mk("div", "sv-filter")); list.append(tool, mk("ul", "sv-rows", "sv-rows", slug === "release_readiness" ? null : "listbox"));
  split.append(list, mk("aside", "sv-insp", "u-split-detail sv-insp"));
  main.append(top, mk("div", "sv-attn", "sv-attn"), split);
  doc.body.append(main);
  doc.getElementById = (id) => ids[id] ?? null;
  const seen = { lists: [], writes: [], tools: [], briefs: [], toasts: [], stores: [], picks: [], ready: 0, subs: {}, timers: [] };
  let answerNow = answer;
  const pill = {
    ui: makeUi(),
    ready() { seen.ready++; },
    discuss(b) { seen.briefs.push(b); return Promise.resolve(true); },
    toast(t) { seen.toasts.push(t); },
    open() { return Promise.resolve(true); },
    menu(items) { return Promise.resolve(choose && choose.menu ? choose.menu : null); },
    select(o) { seen.picks.push(o); return Promise.resolve(choose && choose.pick ? choose.pick : null); },
    confirm() { seen.confirms = (seen.confirms ?? 0) + 1; return Promise.resolve(true); },
    clipboard: { write: () => Promise.resolve(true) }, export: { csv: () => Promise.resolve(true) },
    store: { get: (k, o) => Promise.resolve(stored ? { value: stored } : null), set: (k, v, o) => { seen.stores.push({ k, v, o }); return Promise.resolve(true); } },
    call(tool, args) {
      seen.tools.push({ tool, args });
      if (tool !== "record.rows") return Promise.reject(new Error("unexpected tool"));
      const pages = ENVELOPE[args.collection] ?? [[]];
      const at = args.cursor ? Number(args.cursor) : 0;
      const rows = (pages[at] ?? []).map((title, i) => ({ id: `${args.collection}-${at}-${i}`, title }));
      return Promise.resolve({ tool: "record.rows", read: true, answer: { rows, next_cursor: at + 1 < pages.length ? String(at + 1) : null } });
    },
    contract: {
      call(slot, op, input, opts) {
        if (op !== "list") { seen.writes.push({ slot, op, input, opts }); return Promise.resolve(write(slot, op, input, opts)); }
        seen.lists.push({ slot, op, input });
        if (!(input.limit >= 1 && input.limit <= 100)) return Promise.resolve({ ok: false, code: "invalid" });
        return Promise.resolve(answerNow(slot, input));
      },
      subscribe(slot, fn) { seen.subs[slot] = fn; return () => {}; },
    },
  };
  const held = {
    fire: (slot, kind = "invalidate") => seen.subs[slot]({ seq: 1, kind }),
    answer: (f) => { answerNow = f; },
    /** The View's own retries, apart from each page's 15 s read timeout. */
    retries: () => seen.timers.filter((t) => t.ms !== 15000),
  };
  if (KIT[slug] === 3) {
    const v = await runKit3(slug, pill, seen, !wide);
    return { ...held, ...v, seen, discuss: () => { v.key("d"); return seen.briefs.at(-1); } };
  }
  const html = read(slug, "index.html");
  const script = between(html, "<script>\n", "\n</script>");
  vm.runInNewContext(script, { document: doc, pill, innerWidth: 1440, addEventListener() {}, setTimeout: (f, ms) => { seen.timers.push({ f, ms }); return seen.timers.length; }, clearTimeout() {}, CSS: { escape: (v) => String(v) }, crypto: globalThis.crypto, console });
  return {
    ...held, seen, ids, insp: ids["sv-insp"],
    rows: () => ids["sv-rows"].querySelectorAll("[data-id]").length,
    source: () => ids["sv-src-t"].textContent,
    discuss: () => { const e = new FakeEvent("keydown", { key: "d" }); e.target = doc.body; doc.dispatchEvent(e); return seen.briefs.at(-1); },
    title: () => ids["sv-insp"].querySelectorAll(".u-insp-title")[0]?.textContent ?? null,
  };
}
const WRITE_KEY = /^w[0-9a-f]{24}$/;

test("bundles run: sample first, ready once, every slot followed, Discuss within DISCUSS_MOST and marked [Sample]", async () => {
  for (const slug of SLUGS) {
    const v = await mountBundle(slug);
    await flush();
    assert.equal(v.seen.ready, 1, `${slug}: pill.ready once`);
    assert.equal(v.rows(), { incident_room: 7, release_readiness: 24, service_catalog: 13 }[slug], `${slug}: the sample's rows`);
    assert.match(v.source(), /^Sample/);
    assert.ok(v.seen.lists.length > 0 && v.seen.lists.every((c) => c.input.limit <= 100), `${slug}: lists ask 100 at most`);
    for (const slot of JSON.parse(read(slug, "manifest.json")).contracts.map((c) => c.slot)) assert.equal(typeof v.seen.subs[slot], "function", `${slug}: follows ${slot}, empty or not`);
    const b = v.discuss();
    assert.ok(b && b.title.startsWith("[Sample] ") && b.title.length <= CAPS.title && b.facts.every(([k, val]) => k && val && val.length <= CAPS.fact), `${slug}: a sample brief says so, within the caps`);
  }
});

test("Linked in Pill reads the bridge's record.rows envelope, page by page by next_cursor", async () => {
  for (const slug of SLUGS) {
    const v = await mountBundle(slug);
    await flush();
    const reads = v.seen.tools.filter((t) => t.tool === "record.rows");
    assert.ok(reads.every((t) => JSON.stringify(t.args.fields) === '["id","title"]' && t.args.limit === 100), `${slug}: ids and titles, 100 a page`);
    assert.ok(reads.some((t) => t.args.cursor === "1"), `${slug}: followed next_cursor`);
    assert.match(v.insp.textContent, /Linked in Pill/, `${slug}: found through the envelope`);
  }
  // Service Catalog's discussion sits on the second page alone.
  const sc = await mountBundle("service_catalog");
  await flush();
  assert.match(sc.insp.textContent, /Dev rebuild runbook/);
});

test("bundles run live: every page at 100, sticky once live, a refused reload keeps rows as Stale and retries, an emptied table live and empty", async () => {
  for (const slug of SLUGS) {
    const v = await mountBundle(slug, { answer: paged(slug, 120) });
    await flush();
    assert.equal(v.rows(), 120, `${slug}: both pages`);
    assert.match(v.source(), /^Live/);
    const own = v.seen.lists.filter((c) => c.slot === LIVE[slug].slot);
    assert.deepEqual(plain(own.map((c) => c.input)), [{ limit: 100 }, { limit: 100, cursor: "100" }], `${slug}: paged by cursor`);
    assert.ok(!v.discuss().title.startsWith("[Sample]"), `${slug}: a live brief is not marked sample`);
    v.answer(() => ({ ok: false, code: "rate_limited", retryAfterMs: 2500 }));
    v.fire(LIVE[slug].slot); await flush();
    assert.equal(v.rows(), 120, `${slug}: the last good rows stay`);
    assert.match(v.source(), /^Live .*Stale$/, `${slug}: said stale`);
    assert.equal(v.retries().at(-1)?.ms, 2500, `${slug}: waits as told`);
    // Its retry reads again; the source is back.
    v.answer(paged(slug, 120));
    const before = v.seen.lists.length;
    v.retries().at(-1).f(); await flush();
    assert.ok(v.seen.lists.length > before, `${slug}: retried`);
    assert.doesNotMatch(v.source(), /Stale|Unavailable/);
    v.answer(() => empty());
    v.fire(LIVE[slug].slot); await flush();
    assert.equal(v.rows(), 0, `${slug}: live and empty`);
    assert.match(v.source(), /^Live/);
    // `unavailable` events keep what is shown: no read for them.
    const n = v.seen.lists.length;
    v.fire(LIVE[slug].slot, "unavailable"); await flush();
    assert.equal(v.seen.lists.length, n, `${slug}: no reload on an unavailable event`);
  }
});

test("an empty bound table keeps the sample until its first event; a source never reached stays plainly Sample and is retried", async () => {
  for (const slug of SLUGS) {
    const v = await mountBundle(slug);
    await flush();
    assert.match(v.source(), /^Sample/);
    v.answer(paged(slug, 3));
    v.fire(LIVE[slug].slot); await flush();
    assert.equal(v.rows(), 3, `${slug}: its first rows turn it live`);
    const down = await mountBundle(slug, { answer: () => ({ ok: false, code: "unavailable" }) });
    await flush();
    assert.match(down.source(), /^Sample/, `${slug}: still the sample`);
    assert.doesNotMatch(down.source(), /Stale|Unavailable/, `${slug}: a preview is not said broken`);
    assert.deepEqual(down.retries().map((t) => t.ms), [1000], `${slug}: an unavailable source is retried too, after 1 s`);
  }
});

test("Incident Room: one failed slot keeps its last good rows (an update stays on the timeline) and the View says Stale", async () => {
  let updates = () => ({ ok: true, data: { items: [{ id: "m1", subject: "INC-1000 paged on-call", received_at: "2026-12-21T09:00:00Z", state: "unread" }], next: null }, rev: "g1" });
  const v = await mountBundle("incident_room", { answer: (slot, input) => (slot === "updates" ? updates() : paged("incident_room", 1)(slot, input)) });
  await flush();
  assert.match(v.insp.textContent, /INC-1000 paged on-call/);
  updates = () => ({ ok: false, code: "unavailable" });
  v.fire("updates"); await flush();
  assert.match(v.insp.textContent, /INC-1000 paged on-call/, "kept");
  assert.match(v.source(), /^Live .*Updates stale$/, "the optional slot is named, the View's own table is fine");
  assert.equal(v.retries().length, 1, "retried");
  const before = v.seen.lists.length;
  v.retries().at(-1).f(); await flush();
  assert.deepEqual(v.seen.lists.slice(before).map((c) => c.slot), ["updates"], "a retry reads the failed slot alone");
});

/** Each View's own write, from its inspector, and what it is expected to send. */
const ACT = {
  incident_room: { choose: { menu: "Monitoring" }, run: (v) => click(buttons(v.insp, "State")[0]), cells: { state: "Monitoring" }, said: /^INC-1000 · Monitoring$/, logged: /Marked monitoring/ },
  release_readiness: { run: (v) => click(buttons(v.insp, "Mark reviewed")[0]), cells: (c) => typeof c.reviewed === "string" && /^\d{4}-\d{2}-\d{2}T/.test(c.reviewed), said: /reviewed$/, logged: /Reviewed/ },
  service_catalog: { run: (v) => click(buttons(v.insp, "Mark reviewed")[0]), cells: (c) => /^\d{4}-\d{2}-\d{2}$/.test(c.last_review), said: /reviewed$/, logged: /Reviewed/ },
};

test("live member actions are CAS patches on the View's own table, said and logged only once taken", async () => {
  for (const slug of SLUGS) {
    const a = ACT[slug];
    const cases = { ok: { ok: true, rev: "2" }, conflict: { ok: false, code: "conflict" }, unknown_outcome: { ok: false, code: "unknown_outcome" }, denied: { ok: false, code: "denied" } };
    for (const [name, res] of Object.entries(cases)) {
      const v = await mountBundle(slug, { answer: paged(slug, 1), write: () => res, choose: a.choose });
      await flush();
      const lists = v.seen.lists.length;
      a.run(v); await flush();
      assert.equal(v.seen.writes.length, 1, `${slug} ${name}: one write`);
      const w = v.seen.writes[0];
      assert.equal(w.slot, LIVE[slug].slot);
      assert.equal(w.op, "patch");
      assert.deepEqual(Object.keys(w.input).sort(), ["cells", "id"]);
      assert.equal(w.input.id, LIVE[slug].row(0).id, `${slug}: the row's own id`);
      assert.ok(typeof a.cells === "function" ? a.cells(w.input.cells) : JSON.stringify(w.input.cells) === JSON.stringify(a.cells), `${slug}: ${JSON.stringify(w.input.cells)}`);
      assert.match(w.opts.key, WRITE_KEY, `${slug}: a fresh write key`);
      assert.equal(w.opts.expectedRev, "1", `${slug}: at the revision read`);
      const said = v.seen.toasts.join(" | ");
      if (name === "ok") {
        assert.match(said, a.said); assert.match(v.insp.textContent, a.logged); assert.ok(v.seen.lists.length > lists, "read again");
      } else {
        assert.doesNotMatch(v.insp.textContent, a.logged, `${slug} ${name}: no history without a write`);
        if (name === "unknown_outcome") assert.match(said, /May have saved · reloading/);
        if (name === "conflict") assert.match(said, /changed at its source · reloading/);
        if (name === "denied") assert.match(said, /was not changed$/);
        // By the name people know it by, never its row's id.
        if (slug === "incident_room" && name !== "unknown_outcome") assert.match(said, /^INC-1000 /);
        assert.equal(v.seen.lists.length > lists, name !== "denied", `${slug} ${name}: reads again unless denied`);
      }
      assert.equal(v.seen.stores.length, 0, `${slug} ${name}: nothing stored over live rows`);
    }
    // Two writes, two keys.
    const v = await mountBundle(slug, { answer: paged(slug, 1), choose: a.choose });
    await flush();
    a.run(v); await flush(); a.run(v); await flush();
    assert.notEqual(v.seen.writes[0].opts.key, v.seen.writes[1].opts.key);
  }
});

test("sample edits stay the member's own (member scope, no contract write); stored edits of another shape are let go", async () => {
  const v = await mountBundle("service_catalog");
  await flush();
  click(buttons(v.insp, "Mark reviewed")[0]); await flush();
  assert.equal(v.seen.writes.length, 0);
  assert.deepEqual(plain(v.seen.stores.map((s) => s.o)), [{ scope: "member" }]);
  const bad = await mountBundle("incident_room", { stored: { patch: { "INC-2041": { events: null, state: "Bogus", handoff: "x", commander: "M. Haddad" } }, log: { "INC-2041": "nope" } } });
  await flush();
  assert.match(bad.insp.textContent, /M\. Haddad/, "a field of the right shape is taken");
  assert.match(bad.insp.textContent, /Impact.*Details/, "a malformed one is not: the detail still draws");
  assert.doesNotMatch(bad.insp.textContent, /Bogus/);
});

test("the inspector follows the list: a tab, a search or a reload that moves the selection redraws it", async () => {
  const v = await mountBundle("incident_room");
  await flush();
  v.list.select("INC-2037"); await flush();
  assert.match(v.title(), /image resizer/);
  v.ui.tabs[0].pick("active"); await flush();
  assert.equal(v.list.selected, "INC-2041");
  assert.match(v.title(), /Checkout latency/);
  assert.match(v.discuss().title, /INC-2041/);
  // A search that matches nothing: no list round a note and a Clear button, which brings the rows back.
  const input = v.ids["sv-q"];
  input.value = "zzz-nothing"; input.dispatchEvent(new FakeEvent("input")); await flush();
  assert.deepEqual([v.rows(), v.ids["sv-rows"].hidden, v.ids["sv-none"].hidden], [0, true, false]);
  assert.equal(buttons(v.ids["sv-none"], "Clear filters").length, 1);
  click(buttons(v.ids["sv-none"], "Clear filters")[0]); await flush();
  assert.deepEqual([v.rows(), v.ids["sv-rows"].hidden, v.ids["sv-none"].hidden], [7, false, true]);
});

test("Release Readiness: button cells say aria-current, never aria-selected; the Sort reorders the matrix", async () => {
  const v = await mountBundle("release_readiness", { choose: { pick: "Status" } });
  await flush();
  const cells = v.ids["sv-rows"].querySelectorAll("[data-id]");
  assert.ok(cells.length && cells.every((c) => !c.hasAttribute("aria-selected") && c.hasAttribute("aria-current")));
  const order = () => [...new Set(v.ids["sv-rows"].querySelectorAll("[data-id]").map((c) => c.getAttribute("data-id").split("@")[0]))].slice(0, 2);
  assert.deepEqual(order(), ["checkout-api", "payments-gw"], "by service, as the data lists them");
  click(buttons(v.ids["sv-filter"], "Sort")[0]); await flush();
  assert.deepEqual(order(), ["checkout-api", "ledger-writer"], "by status: the two with a Mismatch first");
});

test("Service Catalog: Assign team with no team named says so and opens no empty picker", async () => {
  const v = await mountBundle("service_catalog", { answer: (slot, input) => (slot === "services" ? { ok: true, data: { items: [{ id: "s0", rev: "1", cells: { key: "api" } }], next: null }, rev: "g1" } : empty()) });
  await flush();
  for (const b of buttons(v.insp, "Assign team")) { click(b); await flush(); }
  assert.equal(v.seen.picks.length, 0);
  assert.ok(v.seen.toasts.length >= 1 && v.seen.toasts.every((t) => t === "No teams named in this View"));
});

test("the page cap says Partial: past 20 pages the View stops and says so", async () => {
  const L = logicOf("service_catalog");
  const call = (slot, op, input) => Promise.resolve(input.limit > 100 ? { ok: false, code: "invalid" } : { ok: true, data: { items: [{ id: input.cursor || "0" }], next: String(Number(input.cursor || 0) + 1) }, rev: "g" });
  const r = await L.listAll(call, "services");
  assert.deepEqual(plain([r.ok, r.partial, r.rows.length]), [true, true, 20]);
  const refused = await L.listAll(() => Promise.resolve({ ok: false, code: "denied" }), "services");
  assert.deepEqual(plain([refused.ok, refused.code, refused.rows.length]), [false, "denied", 0]);
  const thrown = await L.listAll(() => Promise.reject(new Error("x")), "services");
  assert.equal(thrown.ok, false);
});

test("Incident Room live: the timeline is in time order, joined updates included; Follow-ups show no ids and say their state in words", async () => {
  const L = logicOf("incident_room");
  const d = L.fromLive({
    _partial: { tasks: true },
    incidents: [{ id: "r1", rev: "1", cells: { key: "INC-1", timeline: "2026-12-21T08:31:00Z | Deployed 4.18.0\nlater that hour | A note with no time\n2026-12-21T09:20:00Z | Alert: burn 6x", task_ids: "itm_01ABCDEFGHJKMNPQRSTVWXYZ01, w2" } }],
    tasks: [{ id: "w2", rev: "1", title: "Add pool alarm", state: "in_progress" }],
    updates: [{ id: "m1", subject: "INC-1 paged on-call", received_at: "2026-12-21T08:45:00Z", state: "unread" }],
  });
  assert.deepEqual(plain(d.items[0].events.map((e) => e.title)), ["Deployed 4.18.0", "A note with no time", "INC-1 paged on-call", "Alert: burn 6x"]);
  assert.deepEqual(plain(d.items[0].tasks.map((t) => [t.title, t.state])), [["Follow-up task", "Not loaded"], ["Add pool alarm", "In progress"]]);
  const full = L.fromLive({ incidents: [{ id: "r1", rev: "1", cells: { key: "INC-1", task_ids: "w9" } }], tasks: [{ id: "w1", rev: "1", title: "x", state: "open" }] });
  assert.equal(full.items[0].tasks[0].state, "Not found", "a task the whole read did not hold is Not found");
  // Drawn: the update between the two lines, and no id or raw state anywhere.
  const v = await mountBundle("incident_room", { answer: (slot) => slot === "incidents" ? { ok: true, data: { items: [{ id: "r1", rev: "1", cells: { key: "INC-1", title: "Thing", timeline: "2026-12-21T08:31:00Z | Deployed gateway\n2026-12-21T09:20:00Z | Budget burn page", task_ids: "itm_01ABCDEFGHJKMNPQRSTVWXYZ01, w2" } }], next: null }, rev: "g" }
    : slot === "updates" ? { ok: true, data: { items: [{ id: "m1", subject: "INC-1 paged", received_at: "2026-12-21T08:45:00Z", state: "unread" }], next: null }, rev: "g" }
    : { ok: true, data: { items: [{ id: "w2", rev: "1", title: "Add pool alarm", state: "in_progress" }], next: null }, rev: "g" } });
  await flush();
  const text = v.insp.textContent;
  const at = (w) => text.indexOf(w);
  assert.ok(at("Deployed gateway") >= 0 && at("Deployed gateway") < at("INC-1 paged") && at("INC-1 paged") < at("Budget burn page"), "08:31, 08:45, 09:20");
  assert.doesNotMatch(text, /itm_|in_progress/);
  assert.match(text, /In progress/);
});

test("a write the source took wins over a read begun before it (newest wins), and its new revision is the next write's", async () => {
  let hold = null;
  let answer = paged("incident_room", 1);
  const choose = { menu: "Monitoring" };
  const v = await mountBundle("incident_room", { answer: (slot, input) => answer(slot, input), write: () => ({ ok: true, rev: "2" }), choose });
  await flush();
  // A read starts and hangs with the old row...
  answer = (slot, input) => (slot === "incidents" ? new Promise((r) => { hold = () => r(paged("incident_room", 1)(slot, input)); }) : empty());
  v.fire("incidents"); await flush();
  // ...the member's write is taken; the source now holds the new row...
  click(buttons(v.insp, "State")[0]); await flush();
  const after = { ok: true, data: { items: [{ id: "r0", rev: "2", cells: { key: "INC-1000", title: "Thing 0", state: "Monitoring", commander: "R. Okafor" } }], next: null }, rev: "g2" };
  answer = (slot) => (slot === "incidents" ? after : empty());
  // ...and the old read lands late: never drawn.
  hold(); await flush();
  assert.match(v.insp.textContent, /Monitoring/);
  assert.doesNotMatch(v.stands(), /Investigating/);
  // The state it is in is checked, and choosing it again writes nothing: another is chosen.
  click(buttons(v.insp, "State")[0]); await flush();
  assert.equal(v.seen.writes.length, 1);
  choose.menu = "Mitigating";
  click(buttons(v.insp, "State")[0]); await flush();
  assert.equal(v.seen.writes.at(-1).opts.expectedRev, "2");
});

test("an optional slot that stays down is named, retried alone at most 5 times, then waits for an event", async () => {
  const v = await mountBundle("incident_room", { answer: (slot, input) => (slot === "updates" ? { ok: false, code: "unavailable" } : paged("incident_room", 1)(slot, input)) });
  await flush();
  assert.match(v.source(), /^Live .*Updates unavailable$/);
  for (let i = 0; i < 8; i++) { const r = v.retries().at(-1); if (!r || r.done) break; r.done = true; r.f(); await flush(); }
  assert.deepEqual(v.retries().map((t) => t.ms), [1000, 2000, 4000, 8000, 16000], "five, then none");
  const n = v.seen.lists.length;
  v.fire("updates"); await flush();
  assert.ok(v.seen.lists.length > n, "a slot event reads again");
});

test("each page has its own timeout, and a superseded read stops paging", async () => {
  const L = logicOf("service_catalog");
  let alive = true, calls = 0;
  const call = (slot, op, input) => { calls++; alive = false; return Promise.resolve({ ok: true, data: { items: [{ id: String(calls) }], next: "x" }, rev: "g" }); };
  const r = await L.listAll(call, "services", () => alive);
  assert.deepEqual(plain([r.ok, r.code, calls]), [false, "superseded", 1]);
  assert.equal(L.COMMON.PAGE_MS, 15000);
});

test("Discuss briefs carry no context; a live Resolve is confirmed once, by the host's own write sheet", async () => {
  for (const slug of SLUGS) {
    const L = logicOf(slug);
    const d = L.fromSample(sampleOf(slug));
    for (const x of d.items) assert.equal(L.brief(x, d, true).context, undefined, `${slug} ${x.id}`);
  }
  const live = await mountBundle("incident_room", { answer: paged("incident_room", 1), choose: { menu: "Resolved" } });
  await flush();
  click(buttons(live.insp, "State")[0]); await flush();
  assert.equal(live.seen.confirms ?? 0, 0, "no frame confirm when live");
  assert.equal(live.seen.writes.length, 1);
  const sample = await mountBundle("incident_room", { choose: { menu: "Resolved" } });
  await flush();
  click(buttons(sample.insp, "State")[0]); await flush();
  assert.equal(sample.seen.confirms, 1, "the sample asks here");
});

test("Release Readiness names a write's cell as service in environment", async () => {
  const v = await mountBundle("release_readiness", { answer: paged("release_readiness", 1), write: () => ({ ok: false, code: "conflict" }) });
  await flush();
  click(buttons(v.insp, "Mark reviewed")[0]); await flush();
  assert.ok(v.seen.toasts.includes("svc0 in env0 changed at its source · reloading"), JSON.stringify(v.seen.toasts));
});

test("each inspector says where its item stands once, over its ledgers; Discuss is its one primary, said once", async () => {
  const VITALS = {
    incident_room: "INC-2041 \u00b7 Mitigating \u00b7 SEV1 \u00b7 R. Okafor \u00b7 Next update 09:45 UTC",
    release_readiness: ["StatusMismatch", "BuildDiffers", "Checks passed0 of 1", "RollbackRecorded"],
    service_catalog: ["TeamIdentity", "On callS. Lindqvist", "Last review40 days ago", "TierTier 1"],
  };
  for (const slug of SLUGS) {
    const v = await mountBundle(slug);
    await flush();
    if (KIT[slug] === 3) {
      assert.deepEqual(v.insp.querySelectorAll(".sk-lead").map((p) => p.textContent), [VITALS[slug]], slug);
      // One bar of actions, a phone's foot too: Discuss is there once.
      assert.deepEqual(buttons(v.insp, "Discuss").filter((b) => !b.textContent.startsWith("Discussion")).map((b) => [b.textContent, b.className]), [["Discuss", "u-btn pri"]], `${slug}: no second Discuss in a callout`);
      continue;
    }
    const strip = v.insp.querySelectorAll(".sv-vit");
    assert.equal(strip.length, 1, slug);
    assert.deepEqual(strip[0].children.map((c) => c.textContent), VITALS[slug], slug);
    // One in the header, one at a phone's foot (only one of the two is ever shown).
    const talk = buttons(v.insp, "Discuss").filter((b) => !b.textContent.startsWith("Discussion"));
    assert.deepEqual(talk.map((b) => [b.textContent, b.className]), [["Discuss", "u-btn pri"], ["Discuss", "u-btn pri"]], `${slug}: no second Discuss in a callout`);
  }
});

test("Release Readiness: a check still running is quiet, never the fault ink; a failed one is; the brief says both digests", async () => {
  const row = (id, checks) => ({ id, rev: "1", cells: { service: id, environment: "prod", candidate_rev: "abc1234", candidate_digest: "sha256:aa", observed_rev: "abc1234", observed_digest: "sha256:aa", checks, rollback: "r" } });
  const tone = async (checks) => {
    const v = await mountBundle("release_readiness", { answer: () => ({ ok: true, data: { items: [row("api", checks)], next: null }, rev: "g1" }) });
    await flush();
    const words = v.insp.querySelectorAll(".sv-tok").filter((t) => /^(Pending|Failed|Passed)$/.test(t.textContent));
    return words.map((t) => [t.textContent, t.getAttribute("data-tone")]);
  };
  assert.deepEqual((await tone("CI | abc1234 | running")).at(-1), ["Pending", "quiet"]);
  assert.deepEqual((await tone("CI | abc1234 | failure")).at(-1), ["Failed", "fault"]);
  assert.deepEqual((await tone("CI | 0000000 | passed")).at(-1), ["Passed", "quiet"], "passed, but on another build");
  const L = logicOf("release_readiness");
  const d = L.fromSample(sampleOf("release_readiness"));
  const facts = Object.fromEntries(plain(L.brief(d.items.find((c) => c.id === "checkout-api@prod-us"), d).facts));
  assert.match(facts.Candidate, /^a41c9e2 · sha256:[0-9a-f]{64}$/);
  assert.match(facts.Observed, /^c7d0e13 · sha256:[0-9a-f]{64}$/, "what the hidden context held is a fact the member reads");
});

test("on a phone every action is in reach: Incident Room's State at the foot, Service Catalog's Mark reviewed in its menu", async () => {
  const ir = await mountBundle("incident_room", { wide: false });
  await flush();
  assert.deepEqual(ir.insp.querySelector(".u-acts").querySelectorAll("button").map((b) => b.textContent.trim()), ["Discuss", "Hand off", "State"]);
  // Its third hides at 350px and under, so the menu has it too.
  click(ir.ids["sv-more"]); await flush();
  assert.deepEqual(plain(ir.ui.menus.at(-1).items.map((i) => i.label ?? i)), ["Copy status update", "Export timeline CSV", "State", "-", "Resolve"]);
  const sc = await mountBundle("service_catalog", { wide: false, choose: { menu: "rev" } });
  await flush();
  click(sc.insp.querySelectorAll(".sv-pbar")[0].querySelectorAll("button")[1]); await flush();
  assert.ok(sc.seen.toasts.some((t) => /reviewed$/.test(t)), JSON.stringify(sc.seen.toasts));
});

/* ---- Incident Room on kit 3: a workbench ---- */

const customized = (html, values) => html.replace('{"v":1,', `{"v":1,"values":${JSON.stringify(values)},`);

test("Incident Room, kit 3: three groups, the sort inside each; an icon is the state and a word the severity, never one hue for both", async () => {
  const v = await mountBundle("incident_room");
  await flush();
  const shown = () => plain(v.list.groups.filter((g) => g.rows.length).map((g) => [g.label, g.rows.map((r) => r.id)]));
  const PRIORITY = [["Active", ["INC-2041", "INC-2040"]], ["Monitoring", ["INC-2039", "INC-2037"]], ["Resolved", ["INC-2035", "INC-2031", "INC-2028"]]];
  assert.deepEqual(shown(), PRIORITY);
  const rows = plain(v.list.groups.flatMap((g) => g.rows));
  assert.deepEqual(Object.fromEntries(rows.map((r) => [r.icon.label, [r.icon.name, r.icon.tone]])), { Mitigating: ["alert-triangle", "warn"], Investigating: ["alert-circle", "fault"], Monitoring: ["eye", "info"], Resolved: ["check-circle", "muted"] });
  assert.deepEqual(rows[0].meta, ["checkout-api, payments-gw", "", { text: "SEV1", tone: "fault" }, "R. Okafor", "58 min"]);
  assert.ok(rows.slice(1).every((r) => r.meta[2].tone === undefined), "SEV1 alone takes the fault's ink");
  // A state its source words its own way is still listed, and says that word.
  const odd = await mountBundle("incident_room", { answer: (slot) => (slot === "incidents" ? { ok: true, data: { items: [{ id: "r1", rev: "1", cells: { key: "INC-1", title: "Thing", state: "Paused" } }], next: null }, rev: "g" } : empty()) });
  await flush();
  const [other] = plain(odd.list.groups.filter((g) => g.rows.length));
  assert.deepEqual([other.label, other.rows[0].icon, other.rows[0].meta[1]], ["Other states", { name: "minus-circle", tone: "muted", label: "Paused" }, "Paused"]);
});

test("Incident Room, kit 3: the filter's menu counts what is no tab, checks what is on, and sorts; All lets it go", async () => {
  const choose = { menu: "review" };
  const v = await mountBundle("incident_room", { choose });
  await flush();
  const sort = v.ids["sv-sort"];
  click(sort); await flush();
  const menu = v.ui.menus.at(-1);
  assert.equal(menu.anchor, sort, "under its button");
  assert.deepEqual(plain(menu.items), [
    { id: "handoff", label: "Handoffs open", checked: false, hint: "1" }, { id: "review", label: "Reviews due", checked: false, hint: "2" }, "-",
    { id: "priority", label: "Priority", checked: true }, { id: "severity", label: "Severity", checked: false }, { id: "id", label: "Newest", checked: false },
  ]);
  assert.deepEqual(plain(v.list.groups.flatMap((g) => g.rows.map((r) => r.id))), ["INC-2035", "INC-2028"]);
  assert.deepEqual([sort.getAttribute("aria-pressed"), sort.getAttribute("aria-label"), v.ui.tabs[0].active], ["true", "Sort and filter: Reviews due", "all"]);
  click(v.ids["sv-tabs"]); await flush();
  assert.deepEqual([v.rows(), sort.getAttribute("aria-pressed")], [7, "false"]);
  choose.menu = "id";
  click(sort); await flush();
  assert.deepEqual(plain(v.list.groups[0].rows.map((r) => r.id)), ["INC-2041", "INC-2040"]);
  assert.deepEqual(plain(v.list.groups.at(-1).rows.map((r) => r.id)), ["INC-2035", "INC-2031", "INC-2028"], "newest first in its group");
});

test("Incident Room, kit 3: `d` is of the row lit, before the list has told of it; the source line says when it is as of", async () => {
  const v = await mountBundle("incident_room");
  await flush();
  assert.match(v.source(), /^Sample As of Dec 21 09:40 UTC \u00b7 7 incidents$/);
  const lit = v.doc.createElement("div");
  for (const [k, val] of [["class", "u-wrow"], ["data-key", "INC-2039"], ["aria-selected", "true"]]) lit.setAttribute(k, val);
  v.ids["sv-rows"].append(lit);
  assert.match(v.discuss().title, /INC-2039/);
});

test("Incident Room, kit 3: j and k walk the rows as drawn, past a folded group; the tabs count what is there", async () => {
  const v = await mountBundle("incident_room");
  await flush();
  assert.deepEqual(plain(v.ui.tabs[1].opts.tabs.map((t) => [t.label, t.count])), [["Overview", null], ["Timeline", 9], ["Follow-ups", null]], "a tab with nothing in it says no number");
  const walked = [];
  for (const k of ["j", "j", "k"]) { v.key(k); walked.push(v.list.selected); }
  assert.deepEqual(walked, ["INC-2040", "INC-2039", "INC-2040"]);
  v.list.opts.onFold("monitoring", false);
  v.key("j");
  assert.equal(v.list.selected, "INC-2035");
  assert.match(v.title(), /Login rate limits/);
});

test("Incident Room, kit 3: it opens on the member's settings, and a change to one leaves the others where they were set here", async () => {
  const html = read("incident_room", "index.html");
  const pill = { ready() {}, toast() {}, store: { get: async () => null, set: async () => null } };
  const { doc, ui } = await runBundle(customized(html, { start: "resolved", sort: "id", sections: ["impact"] }), pill);
  const ids = () => plain(ui.groupedLists[0].groups.flatMap((g) => g.rows.map((r) => r.id)));
  assert.deepEqual([ui.tabs[0].active, ids()], ["resolved", ["INC-2035", "INC-2031", "INC-2028"]]);
  const heads = () => doc.getElementById("sv-overview").querySelectorAll(".u-isec-t").map((t) => t.textContent);
  assert.deepEqual(heads(), ["Impact", "Details"], "Hypotheses left out; Details never is");
  ui.tabs[0].pick("active");
  const block = doc.getElementById("pill-customize");
  block.textContent = JSON.stringify({ ...JSON.parse(block.textContent), values: { start: "resolved", sort: "id", sections: ["impact", "hypotheses"] } });
  doc.dispatchEvent(new HEvent("pill:customize"));
  assert.equal(ui.tabs[0].active, "active", "the tab chosen here stays");
  assert.deepEqual(heads(), ["Impact", "Hypotheses", "Details"]);
});
