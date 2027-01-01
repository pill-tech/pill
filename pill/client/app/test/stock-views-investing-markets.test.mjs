// The Investing, VC & Markets built-in Views (`itm_01MACW1CM9R54TWF1BG0YACGY8`, wiki `niches/views-pass3-group-d`,
// `niches/investing-markets`): Thesis Ledger, Portfolio Review, Deal Pipeline and Catalysts, each a stock View package
// under pill/crates/hub/stock_views/investing_markets/<slug>/ (manifest.json, index.html, sample.json; `build.rs` embeds
// them, convention waves/active #45218). Held here: the closed manifest schema and its frozen Day-0 contracts, each bundle
// passing the kit's publish lint and calling only its declared slots, its `/*sample:begin*/…/*sample:end*/` being its
// sample.json with no record id baked in, and the sample telling the truth (a missing report stays
// missing, a restated cell keeps its original, a moved date keeps its first one, a tentative one is never confirmed).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { SAMPLE_NOW, dateAt } from "./stock-view-harness.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/investing_markets");
const FROZEN = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
const SLOT_KEYS = ["slot", "contract", "mode", "optional", "fallback"];
const TODAY = "2026-12-21";

/** Each View as the brief names it: its slug, id, title and the contracts it declares, in order. */
const VIEWS = [
  { slug: "thesis_ledger", title: "Thesis Ledger", contracts: ["storage.table@1"] },
  { slug: "portfolio_review", title: "Portfolio Review", contracts: ["storage.table@1", "accounting.ledger@1"] },
  { slug: "deal_pipeline", title: "Deal Pipeline", contracts: ["crm.pipeline@1", "storage.table@1"] },
  { slug: "catalysts", title: "Catalysts", contracts: ["storage.table@1", "work.items@1"] },
];
const pkg = (slug) => {
  const dir = resolve(ROOT, slug);
  const text = (f) => readFileSync(resolve(dir, f), "utf8");
  return { manifest: JSON.parse(text("manifest.json")), html: text("index.html"), sampleText: text("sample.json"), sample: JSON.parse(text("sample.json")) };
};
const scripts = (html) => [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
const embedded = (html) => {
  const m = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html);
  assert.ok(m, "the bundle embeds its sample between the markers");
  return JSON.parse(m[1]);
};
const ymd = (s) => Date.UTC(+s.slice(0, 4), +s.slice(5, 7) - 1, +s.slice(8, 10) || 1);
const daysBetween = (a, b) => Math.round((ymd(b) - ymd(a)) / 864e5);
const DATE = /^\d{4}-\d{2}-\d{2}$/;

for (const v of VIEWS) {
  test(`${v.slug}: the manifest is the closed spec 2 schema, a project View of kit 2 on frozen Day-0 contracts`, () => {
    const { manifest: m } = pkg(v.slug);
    assert.deepEqual(Object.keys(m), KEYS, "exactly the closed keys, in order");
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, `investing_markets.${v.slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    // A changed bundle is a new version, or a View already made of it is never offered the change.
    assert.equal(m.template_version, v.slug === "portfolio_review" ? "1.0.1" : "1.0.0");
    assert.equal(m.niche, "investing_markets");
    assert.equal(m.title, v.title);
    assert.ok(m.title.length <= 24 && !/dashboard$/i.test(m.title), "a sidebar label of at most 24 characters, no Dashboard");
    assert.ok(ICON_NAMES.includes(m.icon), `icon ${m.icon} is one of the kit's`);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout));
    assert.match(m.workflow_id, /^investing_markets\.[a-z][a-z0-9_]*$/, "dotted snake_case words of its niche");
    assert.ok(typeof m.summary === "string" && m.summary.length > 20 && [...m.summary].length <= 160 && m.summary.trim() === m.summary && !/\n/.test(m.summary), "one line of at most 160 characters");
    assert.ok(m.contracts.length >= 1 && m.contracts.length <= 8);
    assert.deepEqual([...m.contracts.map((c) => c.contract)].sort(), [...v.contracts].sort(), "the contracts the brief names");
    const slots = new Set();
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c), SLOT_KEYS);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(!slots.has(c.slot), `slot ${c.slot} once`);
      slots.add(c.slot);
      assert.ok(FROZEN.includes(c.contract), `${c.contract} is a frozen F2 major`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store");
    }
    assert.ok(m.contracts.some((c) => c.contract === "storage.table@1" && !c.optional), "its own rows are a required storage.table@1 slot");
  });

  test(`${v.slug}: the bundle passes the kit's publish lint and calls only its declared slots, natively`, () => {
    const { manifest: m, html } = pkg(v.slug);
    assert.ok(html.startsWith('<main class="u-page iv" id="iv" data-layout="full">'), "one self-contained page, starting at its <main>");
    assert.deepEqual(lintPage(html, { declaredSlots: m.contracts.map((c) => c.slot) }), []);
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|position:\s*fixed|\b\d+d?vh\b|https?:|navigator\.clipboard|\beval\(|new Function/i);
    assert.doesNotMatch(html, /#[0-9a-f]{3,8}\b(?![-\w])/i, "no raw hex colour");
    assert.doesNotMatch(html, /\b(spg|del|thr|prj|ask|nod|out|itm)_[0-9A-HJKMNP-TV-Z]{20,}\b/, "no raw id");
    assert.doesNotMatch(html, /\p{Extended_Pictographic}\uFE0F|\p{Emoji_Presentation}/u, "no emoji");
    assert.doesNotMatch(html, /status-dot|dot-indicator|state-dot|data-dot/, "no status dots");
    assert.doesNotMatch(html, /Sidebar page|Needs You/, "no retired words");
    const code = scripts(html);
    assert.equal(code.length, 1, "one script");
    assert.doesNotThrow(() => new vm.Script(code[0]), "the script parses");
    assert.doesNotMatch(html, /<script type=/, "the sample lives in the one script");
    // Lists read a page of at most 100 rows and follow `data.next` (the hub refuses more than 100).
    const called = [...code[0].matchAll(/pill\.contract\.call\("([a-z0-9_]+)", "list", o\)/g)].map((x) => x[1]);
    assert.match(code[0], /\{ limit: 100, cursor: cursor \} : \{ limit: 100 \}/, "pages of 100, following the cursor");
    assert.doesNotMatch(code[0], /limit: (?:[2-9]\d\d|1[0-9][1-9]|10[1-9]|\d{4,})/, "no list asks for more than 100");
    // Writes name the row's id in the input and a fresh key per intent, never the row id; only read_write tables.
    assert.doesNotMatch(code[0], /key: r\.id/, "the row id is never the idempotency key");
    const writes = [...code[0].matchAll(/pill\.contract\.call\("([a-z0-9_]+)", "([a-z_]+)", \{ id: r\.id, cells: cells \}, \{ key: key, expectedRev: r\.rev \}\)/g)];
    assert.equal(writes.length, m.contracts.some((c) => c.mode === "read_write") ? 1 : 0, "one write path when a slot is writable, none otherwise");
    for (const w of writes) {
      assert.equal(w[2], "patch", "a table is written by patch");
      assert.ok(m.contracts.some((c) => c.slot === w[1] && c.mode === "read_write" && c.contract === "storage.table@1"), `writes only its read_write table (${w[1]})`);
    }
    assert.equal((code[0].match(/pill\.contract\.call\(/g) || []).length, called.length + writes.length, "no other contract call");
    assert.deepEqual([...new Set(called)].sort(), m.contracts.map((c) => c.slot).sort(), "it reads every declared slot and no other");
    for (const api of ["pill.discuss(", "pill.ready()", 'pill.call("record.rows"', "pill.contract.subscribe(", "pill.store.get(", "pill.store.set(", "pill.ui.splitPane(", "pill.ui.filterBar(", "pill.ui.timeline(", "pill.export.csv(", "pill.clipboard.write(", "pill.open(", "pill.menu("]) {
      assert.ok(code[0].includes(api), `uses ${api}`);
    }
    assert.match(code[0], /\u2039 " \+ V\.back|"\\u2039 " \+ V\.back/, "a phone's detail has its own back");
  });

  test(`${v.slug}: the embedded sample is its sample.json, deterministic and dated`, () => {
    const { html, sample, sampleText } = pkg(v.slug);
    assert.deepEqual(embedded(html), sample);
    assert.equal(sampleText, JSON.stringify(sample, null, 2) + "\n", "written as one canonical JSON");
    assert.equal(sample.source.today, TODAY);
    for (const k of ["label", "revision", "coverage", "as_of"]) assert.ok(typeof sample.source[k] === "string" && sample.source[k], `source ${k}`);
    assert.doesNotMatch(sampleText, /https?:|@[a-z0-9-]+\.[a-z]{2,}/i, "no addresses");
    assert.doesNotMatch(sampleText, /"id": null|\b[a-z]{3}_[0-9A-HJKMNP-TV-Z]{26}\b/, "no record id baked in: links are found by title");
  });
}

test("thesis ledger: frozen cases, at most three metrics, facts, estimates and opinions apart, falsifier states named", () => {
  const { sample } = pkg("thesis_ledger");
  const T = sample.theses;
  assert.equal(new Set(T.map((t) => t.id)).size, T.length);
  assert.equal(sample.source.coverage, `${T.length} positions`);
  for (const t of T) {
    assert.ok(t.frozen.version >= 1 && DATE.test(t.frozen.on) && t.frozen.case.length > 20, `${t.id} frozen case`);
    assert.ok(t.metrics.length >= 1 && t.metrics.length <= 3, `${t.id}: up to three headline metrics`);
    assert.deepEqual([...new Set(t.claims.map((c) => c.type))].sort(), ["Estimate", "Fact", "Opinion"], `${t.id}: each kind of claim, kept apart`);
    for (const f of t.falsifiers) assert.ok(["Intact", "Watching", "At risk", "Tripped"].includes(f.state), `${t.id} falsifier ${f.state}`);
    assert.ok(["Holding", "Weakened", "Under review", "Closed"].includes(t.state));
    if (t.state === "Closed") assert.ok(t.closed && t.next_review === null);
    else assert.ok(DATE.test(t.next_review) && daysBetween(TODAY, t.next_review) >= 0, `${t.id} reviews ahead`);
    for (const m of t.metrics) assert.ok(typeof m.entry === "number" && typeof m.latest === "number" && m.unit && m.basis, `${t.id} ${m.name}`);
  }
  const tripped = T.filter((t) => t.falsifiers.some((f) => f.state === "Tripped"));
  assert.deepEqual(tripped.map((t) => [t.id, t.state]), [["THS-104", "Under review"]], "a tripped falsifier opens a review");
  assert.ok(T.filter((t) => t.state === "Weakened").every((t) => t.falsifiers.some((f) => f.state === "At risk")), "weakened means a falsifier at risk");
});

test("portfolio review: missing stays missing, reported zero stays zero, exceptions tie to the grid and the ledger closes", () => {
  const { sample } = pkg("portfolio_review");
  const { periods: P, companies: C, exceptions: X } = sample;
  assert.deepEqual(P, ["2026-07", "2026-08", "2026-09", "2026-10", "2026-11", "2026-12"]);
  assert.equal(C.length, 12);
  assert.deepEqual([...new Set(C.map((c) => c.currency))].sort(), ["EUR", "USD"], "two currencies");
  for (const c of C) {
    for (const k of ["cash", "burn", "arr"]) assert.equal(c.series[k].length, P.length, `${c.code} ${k}`);
    assert.ok(["cash", "burn", "arr"].every((k) => c.series[k][5] === null), `${c.code}: December is not due yet`);
    for (let i = 1; i < 5; i++) {
      const raise = c.code === "SLK" && P[i] === "2026-10" ? 6000 : 0;
      if (c.series.cash[i] !== null && c.series.cash[i - 1] !== null) assert.equal(c.series.cash[i], c.series.cash[i - 1] + raise - c.series.burn[i], `${c.code} ${P[i]}: cash closes on burn`);
    }
  }
  const late = X.filter((x) => x.kind === "late");
  assert.equal(late.length, 2);
  for (const x of late) {
    const c = C.find((y) => y.id === x.company);
    const i = P.indexOf(x.period);
    assert.ok(["cash", "burn", "arr"].every((k) => c.series[k][i] === null), `${c.code}: a late report is missing, never 0`);
    assert.equal(c.received[i], null);
    assert.ok(daysBetween(x.due, TODAY) > 0, "past due");
  }
  assert.ok(C.find((c) => c.code === "OMB").series.arr.slice(0, 5).every((v) => v === 0), "a reported zero is kept as 0");
  for (const x of X.filter((y) => y.kind !== "late")) {
    const c = C.find((y) => y.id === x.company);
    assert.ok(c, `${x.id} names a company`);
    assert.equal(x.value, c.series[x.kpi][P.indexOf(x.period)], `${x.id}: one value, as the grid shows it`);
  }
  for (const x of X.filter((y) => y.kind === "restated")) assert.ok(x.prior !== x.value && x.reason && x.reopens, `${x.id} keeps its original`);
  for (const x of X.filter((y) => y.kind === "disputed")) {
    assert.equal(x.entries.reduce((n, e) => n + e[1], 0), x.ledger, `${x.id}: the ledger rows sum to the ledger`);
    assert.notEqual(x.ledger, x.value);
  }
  assert.ok(X.some((x) => x.kind === "basis" && x.basis_prior !== x.basis_now), "a changed basis is not compared");
  assert.deepEqual([...new Set(X.map((x) => x.id))].length, X.length);
});

test("deal pipeline: five stages, distinct rounds, combined intros, a decision names the terms it reviewed", () => {
  const { sample } = pkg("deal_pipeline");
  assert.deepEqual(sample.stages, ["Sourcing", "Diligence", "IC", "Invested", "Pass"]);
  const R = sample.deals;
  assert.equal(new Set(R.map((d) => d.id)).size, R.length);
  for (const d of R) {
    assert.ok(sample.stages.includes(d.stage), d.id);
    assert.ok(d.intros.length >= 1 && d.intros.every((i) => DATE.test(i.on)), `${d.id} intros`);
    for (const x of d.diligence) assert.ok(["Done", "In review", "Missing"].includes(x.state));
    for (const x of d.decisions) assert.ok(x.terms_rev >= 1 && x.terms_rev <= d.terms.rev && ["Invest", "Pass"].includes(x.decision), `${d.id} decision on terms rev ${x.terms_rev}`);
    if (d.stage === "IC") assert.ok(DATE.test(d.ic) && daysBetween(TODAY, d.ic) >= 0, `${d.id} has its IC`);
    if (d.stage === "Invested" || d.stage === "Pass") assert.ok(d.decisions.length >= 1 || d.stage === "Pass", `${d.id} closed with a decision`);
    if (d.terms.before) assert.equal(d.terms.before.length, d.terms.now.length);
  }
  const ferrous = R.find((d) => d.id === "DL-031");
  assert.ok(ferrous.terms.rev > ferrous.memo.terms_rev, "the memo reviewed older terms");
  assert.ok(R.some((d) => d.intros.length > 1 && d.stage === "Sourcing"), "duplicate intros combined into one round");
  assert.equal(R.filter((d) => d.company === "Ferrous Labs").length, 1, "rounds are not merged or duplicated");
});

test("catalysts: moved dates keep their original, tentative is never confirmed, a past event without a result says so", () => {
  const { sample } = pkg("catalysts");
  const E = sample.events;
  assert.equal(new Set(E.map((e) => e.id)).size, E.length);
  for (const e of E) {
    assert.ok(DATE.test(e.date), e.id);
    assert.ok(["Confirmed", "Tentative", "Moved", "Held"].includes(e.status));
    assert.equal(e.time === null, e.zone === null, `${e.id}: a time carries its zone`);
    if (e.status === "Moved") {
      assert.ok(e.original && e.original.date !== e.date && DATE.test(e.moved_on) && daysBetween(e.moved_on, TODAY) >= 0, `${e.id} keeps its first date`);
      assert.ok(e.revision >= 2, "a moved event's revision counts the move");
    }
    if (e.status === "Tentative") assert.ok(e.basis && !/confirmed/i.test(e.source), `${e.id} says why it is tentative`);
    if (e.status === "Held") assert.ok(daysBetween(e.date, TODAY) > 0, `${e.id} is past`);
    else assert.ok(daysBetween(TODAY, e.date) >= 0, `${e.id} is ahead`);
  }
  assert.ok(E.filter((e) => e.status === "Held" && !e.result).length >= 1, "a held event without a result");
  const halden = E.find((e) => e.id === "CAT-206");
  assert.deepEqual([halden.original.date, halden.date], ["2027-02-04", "2027-02-11"]);
  assert.equal(halden.checks.length, 2, "the reviews a move reopens");
  const thisWeek = E.filter((e) => daysBetween(TODAY, e.date) >= 0 && daysBetween(TODAY, e.date) < 7);
  assert.ok(thisWeek.length >= 3, "the week view opens on events");
});

// ---- Behaviour: each bundle run in a small stand-in DOM with a scripted `pill` (no browser). ----

const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 };
/** A brief as the bridge holds it: refused (never cut) when a field is empty, undefined or over its cap. */
const briefFaults = (b) => {
  const bad = [];
  const line = (k, v, most) => { if (v === undefined) return; if (typeof v !== "string" || !v.trim() || v.length > most || /undefined|NaN/.test(v)) bad.push(`${k} ${JSON.stringify(v)}`); };
  line("title", b.title, DISCUSS_MOST.title);
  if (b.title === undefined) bad.push("no title");
  line("subject", b.subject, DISCUSS_MOST.subject);
  line("kind", b.kind, DISCUSS_MOST.kind);
  line("instruction", b.instruction, DISCUSS_MOST.instruction);
  line("prompt", b.prompt, DISCUSS_MOST.prompt);
  line("context", b.context, DISCUSS_MOST.context);
  if (b.facts !== undefined) {
    if (!Array.isArray(b.facts) || b.facts.length > DISCUSS_MOST.facts) bad.push("facts");
    for (const f of b.facts || []) { line("fact label", f[0], DISCUSS_MOST.fact); line("fact value", f[1], DISCUSS_MOST.fact); }
  }
  return bad;
};

class N { constructor() { this.parent = null; this.on = {}; } addEventListener(t, f) { (this.on[t] ||= []).push(f); } removeEventListener() {} fire(t, init = {}) { const e = { type: t, target: this, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {}, ...init }; let n = this; while (n) { for (const f of n.on[t] || []) f(e); n = n.parent; } return e; } }
class T extends N { constructor(t) { super(); this.t = String(t); } get textContent() { return this.t; } }
const matchOne = (e, s) => {
  const m = /^([a-z0-9-]*)((?:\.[\w-]+)*)((?:\[[^\]]+\])*)$/i.exec(s);
  if (!m) throw new Error(`selector ${s}`);
  if (m[1] && e.tagName !== m[1].toUpperCase()) return false;
  for (const c of m[2].split(".").filter(Boolean)) if (!e.classList.contains(c)) return false;
  for (const a of m[3].match(/\[[^\]]+\]/g) || []) { const [, k, v] = /^\[([\w-]+)(?:="([^"]*)")?\]$/.exec(a); if (!e.hasAttribute(k) || (v !== undefined && e.getAttribute(k) !== v)) return false; }
  return true;
};
class E extends N {
  constructor(tag) { super(); this.tagName = tag.toUpperCase(); this.attrs = {}; this.kids = []; this.style = { setProperty() {}, removeProperty() {} }; this.hidden = false; this.type = ""; this.scope = ""; }
  get children() { return this.kids.filter((k) => k instanceof E); }
  get className() { return this.attrs.class || ""; } set className(v) { this.attrs.class = String(v); }
  get id() { return this.attrs.id || ""; }
  get tabIndex() { return this.hasAttribute("tabindex") ? Number(this.attrs.tabindex) : -1; } set tabIndex(v) { this.attrs.tabindex = String(v); }
  get classList() { return { contains: (c) => this.className.split(/\s+/).includes(c), add: (c) => { if (!this.classList.contains(c)) this.className = `${this.className} ${c}`.trim(); }, remove: (c) => { this.className = this.className.split(/\s+/).filter((x) => x !== c).join(" "); } }; }
  setAttribute(k, v) { this.attrs[k] = String(v); } getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; } hasAttribute(k) { return k in this.attrs; } removeAttribute(k) { delete this.attrs[k]; }
  append(...ns) { for (let n of ns) { if (typeof n === "string") n = new T(n); if (n.parent) n.parent.kids = n.parent.kids.filter((x) => x !== n); n.parent = this; this.kids.push(n); } }
  remove() { if (this.parent) this.parent.kids = this.parent.kids.filter((x) => x !== this); this.parent = null; }
  get textContent() { return this.kids.map((c) => c.textContent).join(""); } set textContent(v) { this.kids = []; if (v !== "" && v != null) this.append(new T(v)); }
  focus() { this.ownerFocus?.(this); } scrollIntoView() {} scrollTo() {}
  getBoundingClientRect() { return { width: E.width, height: 800, top: 100, left: 0, right: E.width, bottom: 900 }; }
  all() { const out = []; const walk = (n) => n.kids.forEach((c) => { if (c instanceof E) { out.push(c); walk(c); } }); walk(this); return out; }
  matches(sel) { return sel.split(",").some((s) => { const parts = s.trim().split(/\s+/); if (!matchOne(this, parts.pop())) return false; let n = this.parent; while (parts.length && n instanceof E) { if (matchOne(n, parts.at(-1))) parts.pop(); n = n.parent; } return !parts.length; }); }
  querySelectorAll(sel) { return this.all().filter((e) => e.matches(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  closest(sel) { let n = this; while (n instanceof E) { if (n.matches(sel)) return n; n = n.parent; } return null; }
}
const tick = () => new Promise((r) => setTimeout(r, 0));
const settle = async (n = 12) => { for (let i = 0; i < n; i++) await tick(); };

/**
 * Mounts a bundle. `source(slot, op, input, opts)` answers contract calls (default: not bound); `threads`/`outcomes`
 * are what `record.rows` holds; the returned harness records briefs, toasts, calls and keys.
 */
const mount = async (slug, { width = 1200, source = null, threads = [], outcomes = [], menuPick = null, now = null } = {}) => {
  E.width = width;
  const { html } = pkg(slug);
  const doc = new E("html");
  const body = new E("body");
  doc.append(body);
  const top = html.slice(0, html.indexOf("<style>"));
  let at = body;
  for (const t of top.matchAll(/<(\/?)([a-z0-9-]+)([^>]*)>|([^<]+)/gi)) {
    if (t[4]) { at.append(new T(t[4])); continue; }
    if (t[1]) { at = at.parent; continue; }
    const e = new E(t[2]);
    for (const a of t[3].matchAll(/([\w-]+)(?:="([^"]*)")?/g)) e.setAttribute(a[1], a[2] ?? "");
    at.append(e);
    at = e;
  }
  const h = { briefs: [], toasts: [], calls: [], listLimits: [], ready: 0, subscribed: [], emits: [], delays: [] };
  const document = Object.assign(new N(), { documentElement: doc, body, getElementById: (id) => doc.all().find((e) => e.id === id) ?? null, createElement: (t) => new E(t), createTextNode: (t) => new T(t) });
  const pill = {
    ready: () => { h.ready++; },
    discuss: (b) => { h.briefs.push(b); const bad = briefFaults(b); return bad.length ? Promise.reject(new Error(bad.join("; "))) : Promise.resolve(); },
    toast: (t) => { h.toasts.push(t); },
    store: { get: () => Promise.resolve(null), set: (k, v) => (JSON.stringify(v).length > 64 * 1024 ? Promise.reject(new Error("over 64 KiB")) : Promise.resolve(true)) },
    contract: {
      call: (slot, op, input = {}, opts = {}) => {
        h.calls.push({ slot, op, input, opts });
        if (op === "list") { h.listLimits.push(input.limit); if (!(input.limit >= 1 && input.limit <= 100)) return Promise.resolve({ ok: false, code: "invalid" }); }
        return Promise.resolve(source ? source(slot, op, input, opts) : { ok: false, code: "unsupported" });
      },
      subscribe: (slot, cb) => { h.subscribed.push(slot); h.emit = cb; h.emits.push(cb); return () => {}; },
    },
    call: (tool, args) => {
      if (tool !== "record.rows") return Promise.resolve(null);
      h.recordCalls = (h.recordCalls || 0) + 1;
      const rows = args.collection === "threads" ? threads : args.collection === "outcomes" ? outcomes : [];
      return Promise.resolve({ tool, read: true, answer: { rows: rows.map((row) => ({ row })), next_cursor: null } });
    },
    menu: (items) => Promise.resolve(menuPick ? menuPick(items) : items.find((i) => !i.disabled && !i.danger)?.id ?? null),
    select: (o) => Promise.resolve(o.options[0].id),
    confirm: () => Promise.resolve(true),
    open: () => Promise.resolve(), export: { csv: () => Promise.resolve() }, clipboard: { write: () => Promise.resolve(true) },
    ui: {
      splitPane: (el, o) => { el.setAttribute("data-show", o.show || "list"); if (width < o.stack) el.setAttribute("data-stack", ""); return { show: (w) => el.setAttribute("data-show", w), update() {} }; },
      filterBar: (el, o) => { el.fb = o; return { update() {} }; },
      timeline: (el, o) => { assert.ok(o.label && Array.isArray(o.events)); for (const e of o.events) assert.doesNotMatch(String(e.at), /undefined|NaN|Just now/); return { update() {} }; },
      diffViewer: (el, o) => { assert.ok(o.label && o.before && o.after); return { update() {} }; },
    },
  };
  const code = scripts(html)[0];
  /* A fixed clock (the View's "today" once live), the samples' day unless asked for another, and timers that run at once but say how long they asked for. */
  const today = now === null ? SAMPLE_NOW : Date.parse(now);
  const timer = (f, ms) => { h.delays.push(ms); return setTimeout(f, 0); };
  const ctx = vm.createContext({ document, pill, innerWidth: width, addEventListener() {}, setTimeout: timer, clearTimeout, console, Date: dateAt(() => today), CSS: { escape: (s) => String(s).replace(/"/g, '\\"') }, crypto: globalThis.crypto, TextEncoder });
  vm.runInContext(code, ctx);
  await settle();
  h.$ = (id) => document.getElementById(id);
  h.text = () => doc.textContent;
  h.doc = doc;
  return h;
};
const optionIds = (h) => h.$("iv-rows").querySelectorAll('[role="option"][data-id]').map((e) => e.getAttribute("data-id"));
const click = (el) => el.fire("click");
/** Presses a filter of the summary strip, the register's one set of tabs. */
const tab = (h, id) => click(h.$("iv-kpis").querySelector(`[data-tab="${id}"]`));

/** A live row as `storage.table@1` keeps it: scalar cells, nested values as JSON text. */
const asTable = (r, rev = "r1") => ({ id: r.id, rev, cells: Object.fromEntries(Object.entries(r).filter(([k]) => k !== "id").map(([k, v]) => [k, v !== null && typeof v === "object" ? JSON.stringify(v) : v])) });
const rowsOf = (sample) => sample.theses || sample.companies || sample.deals || sample.events;
const MAIN = { thesis_ledger: "theses", portfolio_review: "portfolio", deal_pipeline: "deals", catalysts: "events" };

for (const v of VIEWS) {
  test(`${v.slug}: every sample row opens, every action runs, and every Discuss brief fits the bridge`, async () => {
    for (const width of [1200, 390]) {
      const h = await mount(v.slug, { width });
      assert.equal(h.ready, 1, "it says ready once");
      assert.doesNotMatch(h.text(), /undefined|NaN/);
      const targets = h.$("iv-rows").querySelectorAll(".iv-row, .iv-co-b, .iv-cell");
      assert.ok(targets.length > 0);
      for (const t of targets) {
        click(t);
        await settle(2);
        const insp = h.$("iv-insp");
        click(insp.querySelector(".u-insp-acts .u-btn.pri"));
        for (const b of insp.querySelectorAll(".iv-call-a .u-btn, .u-insp-acts .u-btn.quiet")) { click(b); await settle(3); }
        for (const b of insp.querySelectorAll(".iv-more")) { click(b); await settle(3); }
        assert.doesNotMatch(h.$("iv-insp").textContent, /undefined|NaN/, `inspector of ${t.getAttribute("data-id")}`);
        assert.doesNotMatch(h.$("iv-rows").textContent, /undefined|NaN/);
      }
      assert.ok(h.briefs.length >= targets.length);
      for (const b of h.briefs) assert.deepEqual(briefFaults(b), [], JSON.stringify(b).slice(0, 200));
      assert.ok(h.listLimits.length && h.listLimits.every((n) => n <= 100), `list limits ${h.listLimits}`);
    }
  });

  test(`${v.slug}: live rows page in 100 at a time, win over the sample, and stay when a reload fails`, async () => {
    const S = rowsOf(pkg(v.slug).sample);
    const rows = S.map((r) => asTable(r));
    let fail = false;
    const h = await mount(v.slug, {
      source: (slot, op, input) => {
        if (op !== "list") return { ok: false, code: "invalid" };
        if (slot !== MAIN[v.slug]) return { ok: true, data: { items: [], next: null } };
        if (fail) return { ok: false, code: "unavailable" };
        const from = input.cursor ? Number(input.cursor) : 0;
        const page = rows.slice(from, from + 5);
        return { ok: true, data: { items: page, next: from + 5 < rows.length ? String(from + 5) : null } };
      },
    });
    const lists = h.calls.filter((c) => c.slot === MAIN[v.slug] && c.op === "list");
    assert.equal(lists.length, Math.ceil(rows.length / 5), "every page followed");
    assert.ok(lists.slice(1).every((c) => c.input.cursor && c.input.limit === 100));
    assert.match(h.$("iv-src-t").textContent, new RegExp(`^Live · ${rows.length} `), "the source line says live, with the count");
    assert.doesNotMatch(h.$("iv-src-t").textContent, /Sample|Kept in Pill/);
    assert.ok(h.subscribed.includes(MAIN[v.slug]), "it follows its slot");
    fail = true;
    h.emit({ seq: 2, kind: "invalidate" });
    await settle();
    assert.match(h.$("iv-src-t").textContent, /^Live/, "a failed reload keeps the live rows");
  });

  test(`${v.slug}: one bad live row is dropped alone, not the whole source`, async () => {
    const S = rowsOf(pkg(v.slug).sample);
    const items = S.slice(0, 3).map((r) => asTable(r)).concat([{ id: "bad", rev: "r1", cells: { nonsense: true } }]);
    const h = await mount(v.slug, { source: (slot, op) => (op === "list" && slot === MAIN[v.slug] ? { ok: true, data: { items, next: null } } : { ok: true, data: { items: [], next: null } }) });
    assert.match(h.$("iv-src-t").textContent, /^Live · 3 .*1 unreadable/);
  });
}

for (const slug of ["thesis_ledger", "deal_pipeline", "catalysts"]) {
  test(`${slug}: a write names the row in its input, a fresh key each time, its revision; outcomes are honest`, async () => {
    const S = rowsOf(pkg(slug).sample);
    let answer = { ok: true, rev: "r2" };
    const h = await mount(slug, {
      source: (slot, op) => (op === "list" ? { ok: true, data: { items: slot === MAIN[slug] ? S.map((r) => asTable(r, "r1")) : [], next: null } } : answer),
      menuPick: (items) => items.find((i) => !i.disabled)?.id ?? null,
    });
    const act = async () => {
      for (const t of h.$("iv-rows").querySelectorAll(".iv-row")) {
        click(t); await settle(2);
        const b = h.$("iv-insp").querySelectorAll(".iv-call-a .u-btn, .u-insp-acts .u-btn.quiet").find((x) => /Decision|Stage|Confirm date|Record result|Thesis broken|Still holding/.test(x.textContent));
        if (b) { click(b); await settle(4); return; }
      }
      throw new Error("no action to take");
    };
    await act();
    await act();
    const writes = h.calls.filter((c) => c.op === "patch");
    assert.ok(writes.length >= 2, "two writes");
    for (const w of writes) {
      assert.equal(w.slot, MAIN[slug]);
      assert.equal(typeof w.input.id, "string");
      assert.ok(w.input.cells && Object.values(w.input.cells).every((c) => c === null || ["string", "number", "boolean"].includes(typeof c)), "scalar cells");
      assert.notEqual(w.opts.key, w.input.id, "the key is not the row id");
      assert.ok(["r1", "r2"].includes(w.opts.expectedRev));
    }
    assert.equal(new Set(writes.map((w) => w.opts.key)).size, writes.length, "a fresh key per write");
    const listed = () => h.calls.filter((c) => c.op === "list" && c.slot === MAIN[slug]).length;
    for (const [code, said] of [["conflict", /reloading/], ["unknown_outcome", /^May have saved · reloading$/], ["denied", /read-only/]]) {
      answer = { ok: false, code };
      const before = listed();
      const toasts = h.toasts.length;
      await act();
      await settle();
      assert.match(h.toasts.slice(toasts).join(" | "), said, code);
      if (code !== "denied") assert.ok(listed() > before, `${code} re-lists`);
    }
  });
}

test("thesis ledger: closing dates the close; a missing metric is missing, never a change from 0", async () => {
  const h = await mount("thesis_ledger", { menuPick: (items) => items.find((i) => i.id === "Closed")?.id ?? null });
  click(h.$("iv-rows").querySelector('[data-id="THS-107"]'));
  await settle(2);
  click(h.$("iv-insp").querySelector(".u-insp-acts .u-btn.quiet"));
  await settle(6);
  tab(h, "closed");
  assert.match(h.$("iv-rows").querySelector('[data-id="THS-107"]').textContent, /THS-107Long24 moP\. Nair.*Closed Dec 21/);
  const S = pkg("thesis_ledger").sample.theses.map((r) => (r.id === "THS-104" ? { ...r, metrics: [{ name: "Intermodal volume y/y", unit: "%", entry: 6.4, latest: null, basis: "Reported" }] } : r));
  const live = await mount("thesis_ledger", { source: (slot, op) => (op === "list" ? { ok: true, data: { items: S.map((r) => asTable(r)), next: null } } : { ok: false }) });
  click(live.$("iv-rows").querySelector('[data-id="THS-104"]'));
  await settle(2);
  const txt = live.$("iv-insp").textContent;
  assert.match(txt, /Intermodal volume y\/yReported6\.4%––/, "latest missing: no latest, no change");
  assert.doesNotMatch(txt, /−6\.4/);
});

test("portfolio review: a cash-positive month has no runway to count and is never Late", async () => {
  const S = pkg("portfolio_review").sample;
  const c = { ...S.companies.find((x) => x.code === "OMB") };
  c.series = { ...c.series, burn: c.series.burn.map((v) => (v === null ? null : -50)) };
  const h = await mount("portfolio_review", { source: (slot, op) => (op === "list" && slot === "portfolio" ? { ok: true, data: { items: [asTable(c)], next: null } } : { ok: true, data: { items: [], next: null } }) });
  click(h.$("iv-kseg").querySelectorAll("button").find((b) => b.textContent === "Runway"));
  await settle(2);
  const cells = h.$("iv-rows").querySelectorAll(".iv-cell");
  assert.ok(cells.length);
  assert.ok(cells.slice(0, 5).every((b) => b.textContent === "No burn" && b.getAttribute("data-state") === "ok"), cells.map((b) => `${b.textContent}/${b.getAttribute("data-state")}`).join(","));
});

test("catalysts: the week opens on an event in it, keyboard-reachable, and arrows move between its events", async () => {
  const h = await mount("catalysts");
  click(h.$("iv-vseg").querySelectorAll("button").find((b) => b.textContent === "Week"));
  await settle(2);
  const ids = optionIds(h);
  assert.ok(ids.length >= 3, "events this week");
  const focusable = h.$("iv-rows").querySelectorAll('[role="option"][tabindex="0"]');
  assert.equal(focusable.length, 1, "one tab stop");
  assert.ok(ids.includes(focusable[0].getAttribute("data-id")), "the selection is in the week");
  const first = focusable[0].getAttribute("data-id");
  h.$("iv-rows").fire("keydown", { key: "ArrowRight" });
  await settle(2);
  const now = h.$("iv-rows").querySelector('[role="option"][aria-selected="true"]').getAttribute("data-id");
  assert.notEqual(now, first, "arrows move the selection");
  assert.ok(ids.includes(now));
});

test("linked in Pill: discussions and outcomes are found by title through record.rows", async () => {
  const h = await mount("thesis_ledger", { threads: [{ id: "thr_x", title: "Halden Q3 read-through" }], outcomes: [{ id: "out_x", title: "Q1 portfolio review" }] });
  click(h.$("iv-rows").querySelector('[data-id="THS-104"]'));
  await settle(4);
  assert.equal(h.$("iv-insp").querySelectorAll("button.u-insp-link").length, 2);
});


// ---- Step 4b regressions (Review 2 #47149) ----

const listOf = (items) => ({ ok: true, data: { items, next: null } });
const empty = listOf([]);

test("portfolio review (P1): live rows bring their own months; the axis, selection and due dates follow them", async () => {
  const months = ["2026-10", "2026-11", "2026-12", "2027-01", "2027-02"];
  const row = { id: "ACME", code: "ACME", name: "Acme Robotics", currency: "USD", periods: months, series: { cash: [900, 850, 800, 760, null], burn: [50, 50, 40, 40, null], arr: [300, 310, 320, 330, null] }, received: ["2026-11-05", "2026-12-05", "2027-01-05", "2027-02-05", null] };
  const keyed = { id: "BOLT", code: "BOLT", name: "Bolt Grid", currency: "EUR", series: { cash: { "2027-01": 500, "2027-02": 480 }, burn: { "2027-01": 20, "2027-02": 20 }, arr: { "2027-01": 90, "2027-02": 95 } } };
  const h = await mount("portfolio_review", { now: "2027-03-02T09:00:00Z", source: (slot, op) => (op === "list" && slot === "portfolio" ? listOf([asTable(row), asTable(keyed)]) : empty) });
  const head = h.$("iv-rows").querySelectorAll("th").map((t) => t.textContent);
  assert.deepEqual(head.slice(1, 6), ["Oct", "Nov", "Dec", "Jan", "Feb"], "the live months label the grid");
  const cells = h.$("iv-rows").querySelectorAll(".iv-cell");
  assert.ok(!cells.some((c) => c.textContent === "Late"), "no reported month reads Late; February is due Mar 15, after today");
  assert.match(h.$("iv-insp").textContent, /Jan 2027/, "the selection is the latest reported month");
  assert.match(h.$("iv-rows").textContent, /760/);
});

test("retry (P2-1): an unavailable first read backs off 1 s, 2 s, then goes live; a failed optional slot keeps its last good join", async () => {
  const S = pkg("deal_pipeline").sample.deals.map((r) => (r.id === "DL-031" ? { ...r, crm_id: "crm-1" } : r));
  let fails = 2, crmUp = true;
  const h = await mount("deal_pipeline", {
    source: (slot, op) => {
      if (op !== "list") return { ok: false, code: "invalid" };
      if (slot === "deals") return fails-- > 0 ? { ok: false, code: "unavailable" } : listOf(S.map((r) => asTable(r)));
      return crmUp ? listOf([{ id: "crm-1", rev: "1", title: "Ferrous Labs", stage_id: "due_diligence" }, { id: "crm-2", rev: "1", title: "Ferrous Labs", stage_id: "closed_won" }]) : { ok: false, code: "unavailable" };
    },
  });
  await settle(30);
  assert.deepEqual(h.delays.filter((d) => d >= 1000).slice(0, 2), [1000, 2000], "bounded exponential backoff");
  assert.match(h.$("iv-src-t").textContent, /^Live/);
  click(h.$("iv-rows").querySelector('[data-id="DL-031"]'));
  await settle(2);
  assert.match(h.$("iv-insp").textContent, /Linked · Due diligence/, "joined by crm_id, stage spelled out");
  crmUp = false;
  for (const cb of h.emits) cb({ seq: 3, kind: "invalidate" });
  await settle(30);
  click(h.$("iv-rows").querySelector('[data-id="DL-031"]'));
  await settle(2);
  assert.match(h.$("iv-insp").textContent, /Linked · Due diligence/, "a failed CRM read keeps the last good stage");
  click(h.$("iv-rows").querySelector('[data-id="DL-034"]'));
  await settle(2);
  assert.match(h.$("iv-insp").textContent, /CRMNot linked/, "a round without crm_id is never joined by its title");
});

test("retry (P2-1): at most five attempts in a row", async () => {
  const h = await mount("thesis_ledger", { source: (slot, op) => (op === "list" ? { ok: false, code: "rate_limited" } : empty) });
  await settle(60);
  assert.deepEqual(h.delays.filter((d) => d >= 1000), [1000, 2000, 4000, 8000, 16000]);
  assert.match(h.$("iv-src-t").textContent, /^Sample/);
});

test("joins (P2-2): Catalysts checks join work items by work_id only; colliding titles and ids never attach", async () => {
  const ev = { ...pkg("catalysts").sample.events.find((e) => e.id === "CAT-206"), id: "EV-1", checks: [{ title: "Intermodal falsifier review", work_id: "w-1", thesis: "THS-104", due: "2027-02-12", owner: "M. Chen" }, { title: "Contract renewals read", thesis: "THS-104", due: "2027-02-12", owner: "M. Chen" }] };
  const work = [{ id: "w-1", rev: "1", title: "something else", state: "in_progress" }, { id: "w-12", rev: "1", title: "EV-12 follow-up", state: "blocked" }, { id: "w-9", rev: "1", title: "Contract renewals read", state: "done" }];
  const h = await mount("catalysts", { source: (slot, op) => (op !== "list" ? { ok: false } : slot === "events" ? listOf([asTable(ev)]) : listOf(work)) });
  click(h.$("iv-rows").querySelector('[data-id="EV-1"]'));
  await settle(2);
  const t = h.$("iv-insp").textContent;
  assert.match(t, /Intermodal falsifier reviewTHS-104 · M\. Chen · In progress/);
  assert.match(t, /Contract renewals readTHS-104 · M\. Chen(?! · Done)/, "a matching title without work_id is not joined");
  assert.doesNotMatch(t, /EV-12|Blocked/, "no substring match on the event id");
});

test("joins (P2-2): Portfolio ledger postings join only the accounts the row names", async () => {
  const months = ["2027-01", "2027-02"];
  const row = { id: "ACME", code: "ACME", name: "Acme Robotics", currency: "JPY", periods: months, series: { cash: [9000, 8800], burn: [100, 100], arr: [10, 11] }, ledger_accounts: ["acct-7"] };
  const ledger = [{ id: "p1", rev: "1", posted_on: "2027-02-10", account_ref: "acct-7", amount_minor: "1500000", currency: "JPY" }, { id: "p2", rev: "1", posted_on: "2027-02-11", account_ref: "ACME:cash", amount_minor: "999", currency: "JPY" }, { id: "p3", rev: "1", posted_on: "2027-02-12", account_ref: "acct-77", amount_minor: "5", currency: "JPY" }];
  const h = await mount("portfolio_review", { now: "2027-03-02T09:00:00Z", source: (slot, op) => (op !== "list" ? { ok: false } : slot === "portfolio" ? listOf([asTable(row)]) : listOf(ledger)) });
  await settle(4);
  const t = h.$("iv-insp").textContent;
  assert.match(t, /Ledger/);
  assert.match(t, /acct-71,500\.0/, "0-decimal JPY: 1,500,000 yen is 1,500.0 k");
  assert.doesNotMatch(t, /ACME:cash|acct-77/, "no prefix or substring joins");
});

test("links (P2-3): Linked in Pill resolves the live rows' titles after they load", async () => {
  const live = pkg("thesis_ledger").sample.theses.map((r) => (r.id === "THS-104" ? { ...r, links: [{ kind: "thread", title: "Live THS-104 notes" }] } : r));
  const h = await mount("thesis_ledger", { threads: [{ id: "thr_live", title: "Live THS-104 notes" }], source: (slot, op) => (op === "list" ? listOf(live.map((r) => asTable(r))) : { ok: false }) });
  await settle(6);
  click(h.$("iv-rows").querySelector('[data-id="THS-104"]'));
  await settle(2);
  assert.equal(h.$("iv-insp").querySelectorAll("button.u-insp-link").length, 1);
});

test("week (P2-4): the first live load opens the week on the live today", async () => {
  const ev = { ...pkg("catalysts").sample.events.find((e) => e.id === "CAT-201"), id: "EV-9", date: "2027-03-03", status: "Confirmed" };
  const h = await mount("catalysts", { now: "2027-03-02T09:00:00Z", source: (slot, op) => (op === "list" && slot === "events" ? listOf([asTable(ev)]) : empty) });
  click(h.$("iv-vseg").querySelectorAll("button").find((b) => b.textContent === "Week"));
  await settle(2);
  assert.match(h.$("iv-wnav").textContent, /Mar 1–Mar 7/);
  assert.deepEqual(optionIds(h), ["EV-9"]);
});

test("minors: unknown states drop the row (counted) or show verbatim; a fully unreadable first read says so; no context in briefs", async () => {
  const S = pkg("thesis_ledger").sample.theses;
  const rows = [{ ...S[0], state: "Parked" }, { ...S[1], falsifiers: [{ text: "Odd test", state: "tripped" }, { text: "Other", state: "Under watch" }] }];
  const h = await mount("thesis_ledger", { source: (slot, op) => (op === "list" ? listOf(rows.map((r) => asTable(r))) : { ok: false }) });
  assert.match(h.$("iv-src-t").textContent, /^Live · 1 thesis · 1 unreadable/);
  click(h.$("iv-rows").querySelector(`[data-id="${S[1].id}"]`));
  await settle(2);
  assert.match(h.$("iv-insp").textContent, /Falsifier tripped/, "a lower-case known state is read as itself");
  assert.match(h.$("iv-insp").textContent, /Under watch/, "an unknown state is shown verbatim");
  const all = await mount("thesis_ledger", { source: (slot, op) => (op === "list" ? listOf([{ id: "x", rev: "1", cells: { nope: 1 } }]) : { ok: false }) });
  assert.match(all.$("iv-src-t").textContent, /^Sample data .*1 live row unreadable$/);
  const moved = { ...pkg("catalysts").sample.events.find((e) => e.id === "CAT-206") };
  delete moved.original;
  const c = await mount("catalysts", { source: (slot, op) => (op === "list" && slot === "events" ? listOf([asTable(moved), asTable(pkg("catalysts").sample.events[0])]) : empty) });
  assert.match(c.$("iv-src-t").textContent, /^Live · 1 event · 1 unreadable/, "a move without its first date is dropped, not Confirmed");
  for (const slug of ["thesis_ledger", "portfolio_review", "deal_pipeline", "catalysts"]) {
    const m = await mount(slug);
    click(m.$("iv-insp").querySelector(".u-insp-acts .u-btn.pri"));
    await settle(2);
    assert.ok(m.briefs.length && m.briefs.every((b) => !("context" in b)), `${slug} sends no context`);
  }
});


// ---- Step 4c regressions (Review 2b #47421) ----

test("portfolio review (4c P2): the axis spans exception months and every month between; a gap is never compared across", async () => {
  const a = { id: "ACME", code: "ACME", name: "Acme Robotics", currency: "USD", periods: ["2026-10", "2026-12", "2027-01"], series: { cash: [900, 800, 760], burn: [50, 40, 40], arr: [300, 320, 330] } };
  const b = { id: "BOLT", code: "BOLT", name: "Bolt Grid", currency: "EUR", periods: ["2027-01"], series: { cash: [500], burn: [20], arr: [90] }, exceptions: [{ id: "EX-B", period: "2027-02", kpi: "all", kind: "late", due: "2027-03-15", last: "2027-01" }] };
  const h = await mount("portfolio_review", { now: "2027-03-20T09:00:00Z", source: (slot, op) => (op === "list" && slot === "portfolio" ? listOf([asTable(a), asTable(b)]) : empty) });
  const head = h.$("iv-rows").querySelectorAll("th").map((t) => t.textContent);
  assert.deepEqual(head.slice(1, 6), ["Oct", "Nov", "Dec", "Jan", "Feb"], "continuous months, February from the exception");
  assert.match(h.$("iv-kpis").textContent, /1Late/, "the explicit February late report counts");
  click(h.$("iv-rows").querySelectorAll(".iv-cell").find((c) => /^Acme Robotics, Dec 2026/.test(c.getAttribute("aria-label"))));
  await settle(2);
  const t = h.$("iv-insp").textContent;
  assert.match(t, /Nov 2026Late–/, "the skipped month stays a row");
  assert.match(t, /Dec 2026800–/, "December is not compared across the gap with October");
  assert.match(t, /Jan 2027760−40/);
});

test("deal pipeline (4c minor): an opaque numeric CRM stage id reads Linked, never the raw id", async () => {
  const S = pkg("deal_pipeline").sample.deals.map((r) => (r.id === "DL-031" ? { ...r, crm_id: "crm-9" } : r));
  const h = await mount("deal_pipeline", { source: (slot, op) => (op !== "list" ? { ok: false } : slot === "deals" ? listOf(S.map((r) => asTable(r))) : listOf([{ id: "crm-9", rev: "1", title: "Ferrous Labs", stage_id: "stage20261" }])) });
  click(h.$("iv-rows").querySelector('[data-id="DL-031"]'));
  await settle(2);
  assert.match(h.$("iv-insp").textContent, /CRMLinked(?! ·)/);
  assert.doesNotMatch(h.$("iv-insp").textContent, /stage20261|Stage20261/);
});

test("portfolio review (4c minor): postings in different currencies are never added together", async () => {
  const row = { id: "ACME", code: "ACME", name: "Acme Robotics", currency: "JPY", periods: ["2027-01", "2027-02"], series: { cash: [9000, 8800], burn: [100, 100], arr: [10, 11] }, ledger_accounts: ["acct-7", "acct-8"] };
  const ledger = [{ id: "p1", rev: "1", posted_on: "2027-02-10", account_ref: "acct-7", amount_minor: "1500000", currency: "JPY" }, { id: "p2", rev: "1", posted_on: "2027-02-11", account_ref: "acct-8", amount_minor: "250000", currency: "USD" }];
  const h = await mount("portfolio_review", { now: "2027-03-02T09:00:00Z", source: (slot, op) => (op !== "list" ? { ok: false } : slot === "portfolio" ? listOf([asTable(row)]) : listOf(ledger)) });
  await settle(4);
  const t = h.$("iv-insp").textContent;
  assert.match(t, /mixed currencies/);
  assert.match(t, /Net postings · JPY\+1,500\.0/);
  assert.match(t, /Net postings · USD\+2\.5/);
});

test("links (4c minor): the lookup is not repeated for unchanged titles, only after a slot event", async () => {
  const S = pkg("thesis_ledger").sample.theses.map((r) => (r.id === "THS-104" ? { ...r, links: [{ kind: "thread", title: "Not in this project" }] } : r));
  let answer = { ok: false, code: "conflict" };
  const h = await mount("thesis_ledger", { source: (slot, op) => (op === "list" ? listOf(S.map((r) => asTable(r))) : answer) });
  await settle(6);
  const after = h.recordCalls;
  click(h.$("iv-rows").querySelector('[data-id="THS-104"]'));
  await settle(2);
  click(h.$("iv-insp").querySelector(".iv-call-a .u-btn"));
  await settle(10);
  assert.ok(h.calls.filter((c) => c.op === "list" && c.slot === "theses").length >= 2, "the conflict re-listed");
  assert.equal(h.recordCalls, after, "same titles, no new lookup");
  h.emit({ seq: 5, kind: "invalidate" });
  await settle(10);
  assert.ok(h.recordCalls > after, "a slot event asks again");
});


// ---- Design polish (the owner's Group D review): one set of filters, figures in columns, a calm inspector. ----

for (const v of VIEWS) {
  test(`${v.slug}: the summary strip is the one set of tabs, moved along by arrows, and the inspector follows the filter`, async () => {
    const h = await mount(v.slug);
    assert.equal(h.$("iv-filter").fb.tabs, undefined, "the search bar repeats no filter");
    const tabs = () => h.$("iv-kpis").querySelectorAll('[role="tab"]');
    assert.equal(h.$("iv-kpis").getAttribute("role"), "tablist");
    assert.equal(tabs().length, 4);
    assert.deepEqual(tabs().map((b) => b.tabIndex), [0, -1, -1, -1], "one tab stop");
    h.$("iv-kpis").fire("keydown", { key: "ArrowRight" });
    assert.deepEqual(tabs().map((b) => b.tabIndex), [-1, 0, -1, -1], "an arrow moves along the strip");
    h.$("iv-kpis").fire("keydown", { key: "End" });
    assert.deepEqual(tabs().map((b) => b.tabIndex), [-1, -1, -1, 0]);
    for (const b of tabs().map((x) => x.getAttribute("data-tab"))) {
      tab(h, b);
      await settle(2);
      const on = tabs().filter((x) => x.getAttribute("aria-selected") === "true");
      assert.deepEqual(on.map((x) => x.getAttribute("data-tab")), [b]);
      const drawn = h.$("iv-rows").querySelectorAll(".iv-row, .iv-mx tbody tr").length;
      assert.equal(on[0].textContent.match(/^\d+/)[0], String(drawn), `${b}: the count is what the register shows`);
      const picked = h.$("iv-rows").querySelector('.iv-row[aria-selected="true"], tr[data-on] .iv-co-b');
      const code = picked.getAttribute("data-id");
      assert.ok(h.$("iv-insp").querySelector(".iv-pid").textContent === code, `${b}: the inspector shows ${code}, the row selected`);
    }
  });

  test(`${v.slug}: one strong action, quiet ones beside it, a borderless search and no faked italic`, async () => {
    const h = await mount(v.slug);
    const acts = h.$("iv-insp").querySelector(".u-insp-acts").querySelectorAll(".u-btn");
    assert.equal(acts.filter((b) => b.classList.contains("pri")).length, 1);
    assert.equal(acts[0].textContent, "Discuss");
    assert.ok(acts.slice(1).every((b) => b.classList.contains("quiet")));
    const css = /<style>([\s\S]*?)<\/style>/.exec(pkg(v.slug).html)[1];
    assert.match(css, /\.u-filterbar-q > \.u-input \{[^}]*border-color: transparent;[^}]*background: var\(--u-panel\)/);
    assert.doesNotMatch(css, /italic|oblique/, "the frame carries no italic face");
    assert.doesNotMatch(css.replace(/\.iv-(?:kpi|caret|chev|call)[^{]*\{[^}]*\}/g, ""), /border: 1px|outline: 1px/, "no outlined boxes");
  });
}

test("thesis ledger: rows group by state; a metric keeps one precision; a fact's source stands apart from the claim", async () => {
  const h = await mount("thesis_ledger");
  assert.deepEqual(h.$("iv-rows").querySelectorAll(".iv-gh").map((g) => g.textContent), ["Under review1", "Weakened2", "Holding5"]);
  assert.match(h.$("iv-rows").querySelector('[data-id="THS-104"]').textContent, /6\.4%1\.8%\u22124\.6 ptsIntermodal volume y\/yReview Dec 23Falsifiertripped/);
  assert.match(h.$("iv-rows").querySelector('[data-id="THS-104"]').getAttribute("aria-label"), /^Halden Freight, Long, 18 mo, .*, Review Dec 23, Falsifier tripped$/);
  assert.match(h.$("iv-rows").querySelector('[data-id="THS-114"]').textContent, /2\.31%2\.34%\+0\.03 pts/, "two decimals, for the change too");
  const insp = h.$("iv-insp");
  assert.match(insp.textContent, /Contract renewals.*97%96%\u22121 pts/);
  const kinds = insp.querySelectorAll(".iv-claim").map((c) => [c.getAttribute("data-kind"), c.querySelectorAll(".s").map((s) => s.textContent)]);
  assert.deepEqual(kinds, [["fact", ["FY25 annual report, p. 38"]], ["estimate", []], ["opinion", []]]);
});

test("portfolio review: a figure's note is lettered, and a sample update is in its history the day it was received", async () => {
  const h = await mount("portfolio_review");
  const at = (label) => h.$("iv-rows").querySelectorAll(".iv-cell").find((c) => c.getAttribute("aria-label").startsWith(label));
  assert.equal(at("Norvik Pay, Oct 2026").textContent, "4,940r");
  assert.equal(at("Marlow Freight, Nov 2026").textContent, "2,630d");
  assert.equal(at("Pellucid AI, Nov 2026").textContent, "Late");
  const { sample } = pkg("portfolio_review");
  const M = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  for (const c of sample.companies) for (const e of c.history) {
    const m = /^(\w+) update received$/.exec(e.title);
    if (!m) continue;
    const day = c.received[sample.periods.indexOf(`2026-${String(M.indexOf(m[1]) + 1).padStart(2, "0")}`)];
    assert.equal(e.at, `${M[+day.slice(5, 7) - 1].slice(0, 3)} ${+day.slice(8)}`, `${c.code} ${e.title}`);
  }
});

test("portfolio review (Review 2c minor): an exception past the current month never pushes reported months off the grid", async () => {
  const months = ["2026-10", "2026-11", "2026-12", "2027-01", "2027-02"];
  const row = { id: "ACME", code: "ACME", name: "Acme Robotics", currency: "USD", periods: months, series: { cash: [900, 850, 800, 760, 720], burn: [50, 50, 50, 40, 40], arr: [300, 310, 320, 330, 340] }, exceptions: [{ id: "EX-F", period: "2029-01", kpi: "arr", kind: "basis", basis_prior: "Contracted ARR", basis_now: "Recognized ARR" }] };
  const h = await mount("portfolio_review", { now: "2027-03-20T09:00:00Z", source: (slot, op) => (op === "list" && slot === "portfolio" ? listOf([asTable(row)]) : empty) });
  assert.deepEqual(h.$("iv-rows").querySelectorAll("th").map((t) => t.textContent).slice(1, 6), ["Oct", "Nov", "Dec", "Jan", "Feb"]);
  assert.match(h.$("iv-rows").textContent, /720/);
  assert.match(h.$("iv-src-t").textContent, /1 unreadable/, "it is counted, not hidden");
});

test("portfolio review: arrow keys reach every month the grid shows, and only those a narrow one has room for", async () => {
  const at = (h) => h.$("iv-rows").querySelector(".iv-cell[data-on]").getAttribute("aria-label").split(", ")[1];
  const walk = async (h, key) => { for (let i = 0; i < 8; i++) { h.$("iv-rows").querySelector("table").fire("keydown", { key }); await settle(1); } return at(h); };
  const h = await mount("portfolio_review", { width: 830 });
  assert.equal(await walk(h, "ArrowLeft"), "Jul 2026", "a stacked but wide grid shows all six");
  assert.equal(await walk(h, "ArrowRight"), "Dec 2026");
  const p = await mount("portfolio_review", { width: 390 });
  p.$("iv-rows").clientWidth = 358;
  assert.equal(await walk(p, "ArrowLeft"), "Sep 2026");
  assert.equal(await walk(p, "ArrowRight"), "Nov 2026", "December is owed by no one yet");
});

test("portfolio review: a dispute's history says its difference with the panel's own sign", () => {
  const { sample } = pkg("portfolio_review");
  for (const x of sample.exceptions.filter((e) => e.kind === "disputed")) {
    const said = sample.companies.find((c) => c.id === x.company).history.find((h) => h.title === "Ledger export compared").detail;
    const d = x.value - x.ledger;
    assert.equal(said, `Difference ${d < 0 ? "\u2212" : "+"}${Math.abs(d)}`, x.id);
  }
});

test("deal pipeline: terms compare as one table by name, changes apart from what stayed; only bare figures are set as figures", async () => {
  const h = await mount("deal_pipeline");
  const insp = h.$("iv-insp");
  assert.equal(insp.querySelectorAll(".iv-cmp").length, 0);
  click(insp.querySelector(".iv-call-a .u-btn"));
  await settle(2);
  const rows = insp.querySelector(".iv-cmp").querySelectorAll("tbody tr");
  assert.deepEqual(rows.map((r) => [r.hasAttribute("data-same") ? "same" : "changed", ...r.querySelectorAll("td").map((d) => d.textContent)]), [
    ["same", "Raise", "$14M", "$14M"], ["changed", "Pre-money", "$48M", "$52M"], ["changed", "Pro rata", "10%", "8%"], ["same", "Board", "1 seat", "1 seat"], ["same", "Option pool", "10% post", "10% post"],
  ]);
  assert.match(insp.querySelector(".iv-cmp").getAttribute("aria-label"), /^Terms rev 2 against rev 3 for Ferrous Labs$/);
  tab(h, "closed");
  await settle(2);
  assert.match(h.$("iv-rows").querySelector('[data-id="DL-022"]').textContent, /4 of 4 diligence/, "a closed round's diligence reads as its inspector's");
  const terms = insp.querySelectorAll(".iv-tbl td").filter((d) => /^(1 seat|\u20ac16M|10%)$/.test(d.textContent));
  assert.deepEqual(terms.map((d) => [d.textContent, d.classList.contains("t")]), [["\u20ac16M", false], ["10%", false], ["1 seat", true]]);
});

test("deal pipeline: what is missing leads the diligence, and the terms' own figures are not said twice", async () => {
  const h = await mount("deal_pipeline");
  const insp = h.$("iv-insp");
  assert.deepEqual(insp.querySelectorAll(".iv-check").map((c) => c.querySelector(".iv-tok").textContent), ["Missing", "Missing", "In review", "Done", "Done", "Done", "Done"]);
  assert.equal(insp.querySelectorAll("dt").filter((d) => /^(Raise|Pre-money)$/.test(d.textContent)).length, 0);
  assert.deepEqual(insp.querySelector(".iv-call-r").querySelectorAll("div").map((d) => d.textContent), ["Pre-money $48M \u2192 $52M", "Pro rata 10% \u2192 8%"], "a changed term a line");
});

test("catalysts: a date is said once a day, and a move is told once", async () => {
  const h = await mount("catalysts");
  const day = (id) => h.$("iv-rows").querySelector(`[data-id="${id}"]`).querySelector(".iv-day").textContent;
  assert.deepEqual([day("CAT-201"), day("CAT-202"), day("CAT-203")], ["Dec 22Tue", "", "Dec 23Wed"]);
  assert.match(h.$("iv-rows").querySelector('[data-id="CAT-202"]').getAttribute("aria-label"), /Tue Dec 22/, "its name still says the day");
  assert.equal(h.$("iv-rows").querySelectorAll(".iv-gh").map((g) => g.textContent)[0], "This week4");
  click(h.$("iv-rows").querySelector('[data-id="CAT-206"]'));
  await settle(2);
  assert.equal(h.$("iv-insp").textContent.match(/Thu Feb 4/g).length, 1);
  click(h.$("iv-rows").querySelector('[data-id="CAT-199"]'));
  await settle(2);
  assert.match(h.$("iv-insp").textContent, /ResultLaunched · list price \+8%/, "a held event with a result still says when and what");
});


// ---- Polish delta review (#50021) ----

/** Every row of a table slot, live; the other slots empty. */
const liveRows = (slug, rows, opts = {}) => mount(slug, { ...opts, source: (slot, op) => (op === "list" && slot === MAIN[slug] ? listOf(rows.map((r) => asTable(r))) : op === "list" ? empty : { ok: false }) });

test("thesis ledger (#50021 P2): a metric's own precision is held to 0..2 decimals; one bad one never hides the other rows", async () => {
  const S = pkg("thesis_ledger").sample.theses;
  for (const [dp, said] of [[-1, /10%9%\u22121 pts|10%9%0 pts/], [101, /9\.80%9\.30%\u22120\.50 pts/], [3, /9\.80%9\.30%\u22120\.50 pts/], [1.6, /9\.80%9\.30%\u22120\.50 pts/]]) {
    const h = await liveRows("thesis_ledger", S.map((r) => (r.id === "THS-109" ? { ...r, metrics: r.metrics.map((m) => ({ ...m, dp })) } : r)));
    assert.equal(h.$("iv-rows").querySelectorAll(".iv-row").length, 8, `dp ${dp}: every open thesis is drawn`);
    assert.match(h.$("iv-rows").querySelector('[data-id="THS-109"]').textContent, said, `dp ${dp}`);
    click(h.$("iv-rows").querySelector('[data-id="THS-109"]'));
    await settle(2);
    assert.equal(h.$("iv-insp").querySelector(".iv-pid").textContent, "THS-109", `dp ${dp}: its inspector opens`);
  }
});

test("a numeric date cell (#50021) sorts and draws: live rows never stay behind the sample's", async () => {
  const T = pkg("thesis_ledger").sample.theses.map((r) => (r.state === "Closed" ? r : { ...r, next_review: 46040 }));
  const h = await liveRows("thesis_ledger", T);
  assert.match(h.$("iv-src-t").textContent, /^Live · 9 theses/);
  assert.equal(h.$("iv-rows").querySelectorAll(".iv-row").length, 8);
  assert.doesNotMatch(h.$("iv-rows").textContent, /Dec 23/, "none of the sample's dates are left");
  const D = pkg("deal_pipeline").sample.deals.map((r) => ({ ...r, ic: 46040 }));
  const d = await liveRows("deal_pipeline", D);
  assert.match(d.$("iv-src-t").textContent, /^Live · 12 rounds/);
  assert.equal(d.$("iv-rows").querySelectorAll(".iv-row").length, 8);
  assert.doesNotMatch(d.$("iv-rows").textContent, /Dec 23/);
});

test("a number or a flag in a text cell (#50021 minor 1) is drawn in its own span, like any other value", async () => {
  const D = pkg("deal_pipeline").sample.deals.map((r) => (r.id === "DL-022" ? { ...r, round: 7, lead: 0, decisions: [{ ...r.decisions[0], decision: 1 }] } : r));
  const h = await liveRows("deal_pipeline", D);
  tab(h, "closed");
  await settle(2);
  const row = h.$("iv-rows").querySelector('[data-id="DL-022"]');
  assert.deepEqual(row.querySelector(".iv-rs").children.map((c) => [c.tagName, c.textContent]).slice(1), [["SPAN", "7"], ["SPAN", "0"]]);
  assert.ok(row.querySelectorAll(".iv-c2").some((c) => c.textContent === "1"), "a decision's number is its cell's note");
});

test("portfolio review (#50021 minor 2): a stray old month, an exception's or a report's, never moves the six months shown", async () => {
  const row = { id: "ACME", code: "ACME", name: "Acme Robotics", currency: "USD", periods: ["2026-10", "2026-11", "2026-12", "2027-01", "2027-02"], series: { cash: [900, 850, 800, 760, 720], burn: [50, 50, 50, 40, 40], arr: [300, 310, 320, 330, 340] } };
  const months = (h) => h.$("iv-rows").querySelectorAll("th").filter((t) => t.scope === "col").map((t) => t.textContent).slice(1);
  const old = await liveRows("portfolio_review", [{ ...row, exceptions: [{ id: "EX-0", period: "1970-01", kpi: "arr", kind: "basis", basis_prior: "A", basis_now: "B" }] }], { now: "2027-03-20T09:00:00Z" });
  assert.deepEqual(months(old), ["Oct", "Nov", "Dec", "Jan", "Feb"], "the exception has no month to sit in");
  assert.match(old.$("iv-rows").textContent, /720/);
  assert.match(old.$("iv-src-t").textContent, /1 unreadable/, "it is counted");
  const far = await liveRows("portfolio_review", [{ ...row, periods: ["1970-01", ...row.periods.slice(1)] }], { now: "2027-03-20T09:00:00Z" });
  assert.deepEqual(months(far), ["Sep", "Oct", "Nov", "Dec", "Jan", "Feb"]);
  assert.match(far.$("iv-rows").textContent, /720/, "the reported months are the ones shown");
});

for (const v of VIEWS) {
  test(`${v.slug} (#50021 minor 3): a search with no match empties the inspector; clearing it brings a row back to both`, async () => {
    const h = await mount(v.slug);
    const search = async (query) => { h.$("iv-filter").fb.onChange({ query, tab: null }); await settle(2); };
    assert.ok(h.$("iv-insp").querySelector(".iv-pid"));
    await search("zzzz");
    assert.equal(h.$("iv-insp").querySelector(".iv-pid"), null, "no row, no inspector");
    assert.match(h.$("iv-insp").textContent, /^Pick an? /);
    await search("");
    const picked = h.$("iv-rows").querySelector('.iv-row[aria-selected="true"], tr[data-on] .iv-co-b').getAttribute("data-id");
    assert.equal(h.$("iv-insp").querySelector(".iv-pid").textContent, picked);
  });
}
