// Built-In Views · Scientific Research & Data (`itm_01MACW199MCAAXJCZ3J071C4W7`, wiki `niches/views-pass3-group-d`): the three
// stock View packages under `crates/hub/stock_views/research_science/` (Literature Review, Run Ledger, Submission Board).
// Each package's manifest is held to the closed stock-View schema, the frozen contract catalog and the page icons (both
// read from the Rust sources the hub checks them against); its page to the kit's lint and the Direction A floors; its
// sample data to the cells a `storage.table@1` slot keeps and to the facts the spec names. Then each page's own script
// runs on a small stand-in DOM with a stand-in `pill`: the sample when its slot is empty, the slot's rows when it has
// some, a `pill.discuss` brief inside the bridge's caps, and a write that names its row, cells, key and revision.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const PILL = resolve(HERE, "../../..");
const NICHE = join(PILL, "crates/hub/stock_views/research_science");
const read = (p) => readFileSync(p, "utf8");
const { lintPage } = await load("sidebar-pages/lint");

/** The page icons and the frozen contract majors, as the hub's own sources name them. */
const rustList = (file, name) => {
  const text = read(join(PILL, file));
  const at = text.indexOf(name);
  assert.ok(at >= 0, `${name} in ${file}`);
  const body = text.slice(at, text.indexOf("];", at));
  return body;
};
const ICONS = [...rustList("crates/proto/src/sidebar_page.rs", "pub const SIDEBAR_PAGE_ICONS").matchAll(/"([a-z-]+)"/g)].map((m) => m[1]);
const CATALOG = [...rustList("crates/proto/src/view_contracts.rs", "pub static STARTER_CONTRACTS").matchAll(/contract: "([a-z_.]+@\d+)"/g)].map((m) => m[1]);
const WORKFLOWS = [...read(join(PILL, "crates/hub/src/workflow_guides/packs/research_science.rs")).matchAll(/id: "(science\.[a-z-]+)"/g)].map((m) => m[1]);
/** A package's workflow id, `research_science.<words>`, names the shipped guide `science.<words-with-hyphens>`. */
const guideOf = (id) => id.replace(/^research_science\./, "science.").replace(/_/g, "-");
const WORK_STATES = ["open", "in_progress", "blocked", "done"];

const VIEWS = {
  literature_review: { title: "Literature Review", icon: "book-open", workflow: "research_science.lit_review", contracts: [["records", "storage.table@1", "read_write", false], ["tasks", "work.items@1", "read_only", true]] },
  run_ledger: { title: "Run Ledger", icon: "activity", workflow: "research_science.ml_proofs", contracts: [["runs", "storage.table@1", "read_only", false]] },
  submission_board: { title: "Submission Board", icon: "check-square", workflow: "research_science.manuscript", contracts: [["requirements", "storage.table@1", "read_write", false], ["tasks", "work.items@1", "read_only", true]] },
};
const pkg = (slug) => {
  const dir = join(NICHE, slug);
  return { dir, manifest: JSON.parse(read(join(dir, "manifest.json"))), html: read(join(dir, "index.html")), sample: JSON.parse(read(join(dir, "sample.json"))) };
};
const embedded = (html) => {
  const m = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html);
  assert.ok(m, "the page carries its sample between the markers");
  return m[1];
};

test("the niche ships exactly its three packages, each a manifest, a page and its sample", () => {
  assert.deepEqual(readdirSync(NICHE).sort(), Object.keys(VIEWS).sort());
  for (const slug of Object.keys(VIEWS)) assert.deepEqual(readdirSync(join(NICHE, slug)).sort(), ["index.html", "manifest.json", "sample.json"], slug);
  assert.equal(ICONS.length >= 25, true);
  assert.deepEqual(CATALOG.slice(0, 8), ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"]);
});

test("each manifest is the closed stock-View schema: spec 2, kit 2, a project View on the frozen contracts", () => {
  const KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
  for (const [slug, want] of Object.entries(VIEWS)) {
    const { manifest: m } = pkg(slug);
    assert.deepEqual(Object.keys(m).sort(), KEYS, slug);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, `research_science.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.equal(m.template_version, "1.0.0");
    assert.equal(m.niche, "research_science");
    assert.equal(m.title, want.title);
    assert.ok(m.title.length <= 32, "a sidebar label");
    assert.equal(m.icon, want.icon);
    assert.ok(ICONS.includes(m.icon), `${m.icon} is a page icon`);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout));
    assert.equal(m.workflow_id, want.workflow);
    assert.match(m.workflow_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/, "dotted lowercase words, as validate_packages holds it");
    assert.ok(WORKFLOWS.includes(guideOf(m.workflow_id)), `${m.workflow_id} serves the shipped guide ${guideOf(m.workflow_id)}`);
    assert.ok(m.summary.length > 0 && m.summary.length <= 160 && m.summary.trim() === m.summary && !m.summary.includes("\n"), "one line of at most 160");
    assert.deepEqual(m.contracts.map((c) => [c.slot, c.contract, c.mode, c.optional]), want.contracts);
    assert.equal(new Set(m.contracts.map((c) => c.slot)).size, m.contracts.length, "each slot once");
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), ["contract", "fallback", "mode", "optional", "slot"]);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(CATALOG.includes(c.contract), `${c.contract} is a frozen major`);
      assert.equal(c.fallback, "project_store");
    }
  }
});

test("each page passes the kit's lint and the Direction A floors, and reads its slots through pill", () => {
  for (const slug of Object.keys(VIEWS)) {
    const { html } = pkg(slug);
    assert.deepEqual(lintPage(html), [], slug);
    assert.ok(Buffer.byteLength(html) < 2 * 1024 * 1024);
    assert.match(html, /^<main class="u-page [a-z]+" id="[a-z]+" data-layout="full">/);
    assert.doesNotMatch(html, /<h1|box-shadow|text-shadow|gradient|#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(|https?:|100[dsl]?vh|position:\s*fixed|orange/i, slug);
    assert.doesNotMatch(html, /[-_]dot\b|\bdot[-_]|status-dot/i, "no status dots");
    for (const m of html.matchAll(/<pill-icon name="([^"]+)"/g)) assert.ok(ICONS.includes(m[1]), m[1]);
    assert.equal((html.match(/<script>/g) || []).length, 1, "one script");
    assert.doesNotMatch(html, /<script type=/);
    for (const cls of ["u-insp", "u-insp-head", "u-insp-meta", "u-insp-title", "u-insp-acts", "u-insp-sec", "u-insp-lab", "u-insp-kv", "u-insp-links", "u-insp-link"]) assert.ok(html.includes(`"${cls}`) || html.includes(` ${cls}"`) || html.includes(`"${cls} `), `${slug} uses the kit's .${cls}`);
    assert.doesNotMatch(html, /border:\s*1px (solid|dashed)/, "no 1px box outlines");
    for (const m of html.matchAll(/border-radius:\s*([^;}]+)/g)) assert.ok(["12px", "var(--u-r-pill)"].includes(m[1].trim()), `radius ${m[1]}: soft containers 12px, controls the kit's pills`);
    for (const call of ["pill.ready()", "pill.discuss(", "pill.contract.call(", "pill.ui.splitPane(", "pill.ui.filterBar(", "pill.ui.timeline(", 'pill.call("record.rows"', "{ limit: 100 }", "{ limit: 100, cursor: cursor }"]) assert.ok(html.includes(call), `${slug} uses ${call}`);
    for (const slot of VIEWS[slug].contracts.map((c) => c[0])) assert.ok(html.includes(`listAll("${slot}")`), `${slug} lists ${slot}`);
    assert.doesNotMatch(html, /limit: 200|pill\.data\.list\(|"Just now"/, "no refused limit, no capped data.list, no made-up times");
    assert.doesNotMatch(html, /background[^;]*--u-fault/, "the fault tone is one word or a 2px edge, never a fill");
    assert.doesNotMatch(html, /key: [a-z]+\.id \+ "@"/, "never a row-derived write key");
    assert.match(html, /font-variant-numeric: tabular-nums/);
  }
});

test("the page's inline sample is sample.json, and the sample is what its slots keep", () => {
  const RAW_ID = /\b(spg|del|thr|prj|ask|nod|out|itm|vcl)_[0-9A-HJKMNP-TV-Z]{20,}\b/;
  for (const [slug, want] of Object.entries(VIEWS)) {
    const { html, sample, dir } = pkg(slug);
    const inline = embedded(html);
    assert.doesNotMatch(inline, /</, "no markup inside the data island");
    assert.deepEqual(JSON.parse(inline), sample, `${slug}: index.html carries sample.json`);
    const text = read(join(dir, "sample.json"));
    assert.doesNotMatch(text, RAW_ID);
    assert.doesNotMatch(text, /https?:|@[a-z0-9-]+\.[a-z]{2,}/i, "no addresses");
    for (const [slot, contract] of want.contracts) {
      const items = sample[slot]?.items;
      assert.ok(Array.isArray(items) && items.length, `${slug}.${slot} has rows`);
      const ids = new Set();
      for (const it of items) {
        assert.match(it.id, /^[A-Za-z0-9_-]{1,64}$/);
        assert.ok(!ids.has(it.id), `${it.id} once`);
        ids.add(it.id);
        assert.equal(typeof it.rev, "string");
        if (contract === "storage.table@1") {
          assert.deepEqual(Object.keys(it).sort(), ["cells", "id", "rev"]);
          const cells = Object.entries(it.cells);
          assert.ok(cells.length <= 64);
          for (const [name, v] of cells) {
            assert.match(name, /^[a-z][a-z0-9_]{0,31}$/, `${slug} cell ${name}`);
            assert.ok(v === null || ["boolean", "number"].includes(typeof v) || (typeof v === "string" && Buffer.byteLength(v) <= 4096), `${slug} ${it.id}.${name}`);
          }
        } else {
          assert.deepEqual(Object.keys(it).sort(), ["id", "rev", "state", "title"]);
          assert.ok(WORK_STATES.includes(it.state));
          assert.ok(it.title.length <= 512);
        }
      }
    }
  }
});

test("Literature Review sample: 20 identified, 4 duplicates folded into kept records, 3 conflicts, 2 revised sources", () => {
  const recs = pkg("literature_review").sample.records.items.map((r) => r.cells);
  const refs = new Set(recs.map((r) => r.ref));
  const dups = recs.filter((r) => r.stage === "duplicate");
  assert.equal(recs.length, 20);
  assert.equal(dups.length, 4);
  for (const d of dups) assert.ok(refs.has(d.dup_of) && recs.find((r) => r.ref === d.dup_of).stage !== "duplicate", `${d.ref} folds into a kept record`);
  const unique = recs.filter((r) => r.stage !== "duplicate");
  const conflicts = unique.filter((r) => !r.adjudicated && r.rev_a && r.rev_b && r.rev_a !== r.rev_b);
  assert.deepEqual(conflicts.map((r) => r.ref).sort(), ["R-03", "R-08", "R-14"]);
  assert.deepEqual(unique.filter((r) => r.stale).map((r) => r.ref).sort(), ["R-02", "R-06"]);
  for (const r of unique.filter((x) => x.outcome)) assert.ok(r.locator && r.quote, `${r.ref}: every extracted value has its passage`);
  for (const r of unique.filter((x) => x.stage === "excluded")) assert.ok(pkg("literature_review").sample.meta.reasons.includes(r.reason), `${r.ref} excluded for a protocol reason`);
  // Incompatible units stay apart: both kinds of electricity effect are present, never converted.
  assert.deepEqual([...new Set(unique.filter((r) => r.outcome === "Annual electricity use").map((r) => r.unit))].sort(), ["%", "kWh/yr"]);
});

test("Run Ledger sample: 13 runs; 8 compare with R-101, 3 differ or are unknown in split or scorer, 2 failed", () => {
  const runs = pkg("run_ledger").sample.runs.items.map((r) => r.cells);
  const base = runs.find((r) => r.run === "R-101");
  const failed = (r) => r.status !== "completed" || JSON.parse(r.checks).some((c) => c.result !== "pass");
  const blocked = (r) => r !== base && (!r.split_hash || r.split_hash !== base.split_hash || r.scorer !== base.scorer);
  assert.equal(runs.length, 13);
  assert.deepEqual(runs.filter(failed).map((r) => r.run), ["R-111", "R-112"]);
  assert.deepEqual(runs.filter((r) => !failed(r) && blocked(r)).map((r) => r.run), ["R-109", "R-110", "R-113"]);
  assert.equal(runs.filter((r) => !failed(r) && !blocked(r)).length, 8);
  for (const r of runs) {
    const p = JSON.parse(r.params);
    assert.deepEqual(Object.keys(p).sort(), ["batch", "dropout", "lr", "warmup"], `${r.run} params`);
    for (const k of ["code_rev", "env_rev", "dataset_hash", "split", "scorer", "metric", "seed"]) assert.ok(r[k] !== undefined, `${r.run}.${k}`);
  }
});

test("Submission Board sample: 4 packets by 6 pieces; replacing the shared budget flags only the packets that reviewed v2", () => {
  const cells = pkg("submission_board").sample.requirements.items.map((r) => r.cells);
  const st = (c) => (c.decision === "na" ? "na" : !c.file ? "missing" : c.decision === "approved" ? (c.reviewed_rev && c.reviewed_rev !== c.file_rev ? "superseded" : "approved") : c.decision === "changes" ? "changes" : "awaiting");
  assert.equal(cells.length, 24);
  assert.equal(new Set(cells.map((c) => `${c.sub}|${c.requirement}`)).size, 24, "keyed by submission and piece");
  const by = (s) => cells.filter((c) => st(c) === s).map((c) => `${c.sub} ${c.requirement}`).sort();
  assert.equal(cells.filter((c) => st(c) !== "na").length, 17);
  assert.deepEqual(by("superseded"), ["S1 Budget", "S2 Budget", "S3 Figures"]);
  assert.deepEqual(by("missing"), ["S2 Biosketch", "S4 Letters", "S4 Narrative"]);
  assert.deepEqual(by("awaiting"), ["S1 Letters", "S2 Narrative", "S3 Narrative", "S4 Budget"]);
  const budget = cells.filter((c) => c.file === "budget-shared.xlsx");
  assert.ok(budget.every((c) => c.file_rev === "v3"), "one current revision of the shared file");
  assert.equal(st(budget.find((c) => c.sub === "S4")), "awaiting", "a packet that only ever saw v3 is not flagged");
  for (const c of cells) assert.match(c.due, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/, "a deadline with its zone's offset");
});

// ---- the pages' own scripts, on a stand-in DOM ----

class Node {
  constructor(tag, doc) {
    this.tagName = String(tag).toUpperCase();
    this.ownerDocument = doc;
    this.children = [];
    this.parentNode = null;
    this.attrs = {};
    this.listeners = {};
    this.text = "";
    this.tabIndex = -1;
  }
  get className() { return this.attrs.class ?? ""; }
  set className(v) { this.attrs.class = String(v); }
  get id() { return this.attrs.id ?? ""; }
  get classList() { const n = this; return { contains: (c) => n.className.split(/\s+/).includes(c) }; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  removeAttribute(k) { delete this.attrs[k]; }
  append(...nodes) { for (const n of nodes) { n.parentNode = this; this.children.push(n); } }
  get textContent() { return this.text + this.children.map((c) => c.textContent).join(""); }
  set textContent(v) { this.children = []; this.text = String(v); }
  get innerText() { return this.textContent; }
  addEventListener(t, fn) { (this.listeners[t] ??= []).push(fn); }
  dispatch(type, init = {}) {
    let stopped = false;
    const e = { type, target: this, key: init.key, metaKey: false, ctrlKey: false, altKey: false, preventDefault() {}, stopPropagation() { stopped = true; } };
    for (let n = this; n && !stopped; n = n.parentNode) for (const fn of n.listeners[type] ?? []) fn(e);
    if (!stopped) for (const fn of this.ownerDocument.listeners[type] ?? []) fn(e);
  }
  click() { this.dispatch("click"); }
  focus() {}
  scrollIntoView() {}
  scrollTo() {}
  matches(sel) { return sel.split(",").some((one) => matchOne(this, one.trim())); }
  closest(sel) { for (let n = this; n; n = n.parentNode) if (n.matches && n.matches(sel)) return n; return null; }
  walk(out = []) { for (const c of this.children) { out.push(c); c.walk(out); } return out; }
  querySelectorAll(sel) { return this.walk().filter((n) => n.matches(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
}
/** One compound selector: a tag, `.class`es and `[attr]` / `[attr="v"]`. */
function matchOne(n, sel) {
  const m = /^([a-z0-9]*)((?:\.[\w-]+)*)((?:\[[\w-]+(?:="[^"]*")?\])*)$/i.exec(sel);
  if (!m) throw new Error(`stand-in DOM: unsupported selector ${sel}`);
  if (m[1] && n.tagName !== m[1].toUpperCase()) return false;
  const cls = n.className.split(/\s+/);
  for (const c of m[2].split(".").filter(Boolean)) if (!cls.includes(c)) return false;
  for (const a of m[3].matchAll(/\[([\w-]+)(?:="([^"]*)")?\]/g)) {
    if (!n.hasAttribute(a[1])) return false;
    if (a[2] !== undefined && n.getAttribute(a[1]) !== a[2]) return false;
  }
  return true;
}
/** The page's static markup (its `<main>`), as stand-in nodes. */
function mount(html, doc) {
  const main = html.slice(0, html.indexOf("</main>") + 7);
  const root = new Node("body", doc);
  const stack = [root];
  for (const t of main.matchAll(/<(\/?)([a-z0-9]+)([^>]*)>|([^<]+)/gi)) {
    const top = stack[stack.length - 1];
    if (t[4] !== undefined) { if (t[4].trim()) top.append(Object.assign(new Node("#text", doc), { text: t[4] })); continue; }
    if (t[1]) { stack.pop(); continue; }
    const n = new Node(t[2], doc);
    for (const a of t[3].matchAll(/([\w-]+)(?:="([^"]*)")?/g)) n.setAttribute(a[1], a[2] ?? "");
    top.append(n);
    stack.push(n);
  }
  return root;
}
const scriptOf = (html) => [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => m[1]).join("\n");
const tick = () => new Promise((r) => setTimeout(r, 0));
/** What a brief may carry, and its caps. No `context`: these Views never send one, so nothing a brief says is hidden. */
const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };


/**
 * Runs a page with a stand-in `pill` holding the hub's rules: `list` takes `limit` 1..100 and an opaque `cursor`, nothing
 * else (else `invalid`), and pages 100 rows at a time; a write needs `{ id, … }`, a key and an expected revision.
 * `slots` fills a slot (none: the slot answers `unavailable`), `writes` answers writes in turn (default ok), `choose`
 * answers `pill.select` (an option id, or the first), `menu` answers `pill.menu`, `store` seeds the member store.
 */
async function run(slug, { width = 1440, slots = {}, lists = {}, writes = [], choose = null, menu = null, store = {} } = {}) {
  const { html } = pkg(slug);
  const doc = { listeners: {}, createElement: (t) => new Node(t, doc), createTextNode: (t) => Object.assign(new Node("#text", doc), { text: String(t) }), addEventListener: (t, fn) => (doc.listeners[t] ??= []).push(fn) };
  const body = mount(html, doc);
  doc.body = body;
  doc.getElementById = (id) => body.walk().find((n) => n.id === id) ?? null;
  const calls = { ready: 0, discuss: [], lists: [], writes: [], toast: [], storeSet: [], storeGet: [], selects: [], open: null, rows: [] };
  const answers = [...writes];
  const pill = {
    ready: () => { calls.ready++; },
    toast: (t) => { calls.toast.push(t); return Promise.resolve(null); },
    discuss: (b) => { calls.discuss.push(b); return Promise.resolve(null); },
    open: (t) => { calls.open = t; return Promise.resolve(null); },
    call: (tool, args) => {
      assert.equal(tool, "record.rows");
      assert.equal(JSON.stringify(args.fields), JSON.stringify(["id", "title"]));
      assert.ok(args.limit <= 100);
      calls.rows.push(args.collection);
      const all = lists[args.collection] ?? [];
      const at = args.cursor ? Number(args.cursor) : 0;
      return Promise.resolve({ tool, read: true, answer: { rows: all.slice(at, at + args.limit), next_cursor: at + args.limit < all.length ? String(at + args.limit) : null } });
    },
    menu: () => Promise.resolve(menu),
    select: (o) => { calls.selects.push(o.title); const ids = o.options.map((x) => x.id); return Promise.resolve(choose && ids.includes(choose) ? choose : ids[0] ?? null); },
    confirm: () => Promise.resolve(false),
    clipboard: { write: () => Promise.resolve(true) },
    export: { csv: () => Promise.resolve(null) },
    store: {
      get: (k, o) => { calls.storeGet.push([k, o]); return Promise.resolve(k in store ? { value: store[k] } : null); },
      set: (k, v, o) => { calls.storeSet.push([k, v, o]); store[k] = v; return Promise.resolve(null); },
    },
    contract: {
      call: (slot, op, input, opts) => {
        if (op === "list") {
          calls.lists.push({ slot, input, opts });
          const keys = Object.keys(input ?? {});
          if (opts !== undefined || keys.some((k) => k !== "limit" && k !== "cursor") || !(input.limit >= 1 && input.limit <= 100)) return Promise.resolve({ ok: false, code: "invalid" });
          const rows = slots[slot];
          if (!rows) return Promise.resolve({ ok: false, code: "unavailable" });
          const at = input.cursor ? Number(input.cursor.slice(1)) : 0;
          const next = at + input.limit < rows.length ? `c${at + input.limit}` : null;
          return Promise.resolve({ ok: true, data: { items: rows.slice(at, at + input.limit), next }, rev: "g1" });
        }
        calls.writes.push({ slot, op, input, opts });
        if (!input || typeof input.id !== "string" || !opts || typeof opts.key !== "string" || typeof opts.expectedRev !== "string") return Promise.resolve({ ok: false, code: "invalid" });
        return Promise.resolve(answers.length ? answers.shift() : { ok: true, data: null, rev: String(Number(opts.expectedRev) + 1) });
      },
      subscribe: () => () => {},
    },
    ui: {
      filterBar: (el, o) => { assert.ok(o.label); return { update() {}, focus() {}, destroy() {} }; },
      splitPane: (el, o) => { if (width < o.stack) el.setAttribute("data-stack", ""); el.setAttribute("data-show", o.show || "list"); return { show: (w) => el.setAttribute("data-show", w), update() {}, focus() {}, destroy() {} }; },
      timeline: (el, o) => { assert.ok(o.label); el.events = o.events; for (const e of o.events) assert.ok(e.id && e.at && e.title, "an event has its id, time and words"); return { update() {}, destroy() {} }; },
    },
  };
  const ctx = vm.createContext({ document: doc, pill, innerWidth: width, addEventListener() {}, console, setTimeout, Promise, JSON, Date: SampleDate, Math, crypto: globalThis.crypto, Uint32Array });
  vm.runInContext(scriptOf(html), ctx, { filename: `${slug}/index.html` });
  await settle();
  return { body, doc, calls, store, find: (sel) => body.querySelectorAll(sel), byText: (sel, words) => body.querySelectorAll(sel).find((n) => n.textContent.trim() === words), text: (id) => doc.getElementById(id).textContent };
}
const settle = async () => { for (let i = 0; i < 12; i++) await tick(); };
const keyDoc = (r, key) => { for (const fn of r.doc.listeners.keydown ?? []) fn({ key, target: r.doc.body, metaKey: false, ctrlKey: false, altKey: false, preventDefault() {} }); };
const briefOk = (b, what = "") => {
  assert.ok(Object.keys(b).every((k) => k in DISCUSS_MOST), `brief keys ${Object.keys(b)}`);
  for (const k of ["title", "subject", "kind", "instruction", "prompt"]) if (b[k] !== undefined) assert.ok(typeof b[k] === "string" && b[k].length > 0 && b[k].length <= DISCUSS_MOST[k], `${what} ${k}: ${b[k]?.length}`);
  assert.ok(Array.isArray(b.facts) && b.facts.length <= DISCUSS_MOST.facts, `${what} facts`);
  for (const [l, v] of b.facts) assert.ok(typeof l === "string" && typeof v === "string" && l.trim() && v.trim() && l.length <= DISCUSS_MOST.fact && v.length <= DISCUSS_MOST.fact, `${what} fact ${l}: ${v}`);
};
/** Every row's brief, opened from its own selection. */
const everyBrief = async (r, rowSel) => {
  for (const n of r.find(rowSel)) { n.click(); keyDoc(r, "d"); briefOk(r.calls.discuss.at(-1), n.getAttribute("data-id")); }
};
const items = (slug, slot) => structuredClone(pkg(slug).sample[slot].items);

test("lists ask at most 100 rows and follow `next`; a View goes live on its first page of rows and stays live", async () => {
  const many = items("literature_review", "records");
  for (let i = 0; i < 130; i++) many.push({ id: `x-${i}`, rev: "1", cells: { ref: `X-${String(i).padStart(3, "0")}`, title: `Extra record ${i}`, stage: "screen", protocol: "v4" } });
  const r = await run("literature_review", { slots: { records: many } });
  const reads = r.calls.lists.filter((c) => c.slot === "records");
  assert.deepEqual(JSON.parse(JSON.stringify(reads.map((c) => c.input))), [{ limit: 100 }, { limit: 100, cursor: "c100" }]);
  assert.equal(r.find(".lr-row").length, 146, "both pages, duplicates folded");
  assert.match(r.text("lr-flow"), /^150 identified · 4 duplicates · 4 excluded · Protocols v3, v4$/, "live, no Sample, protocols from the rows");
  // Bound and filled, then a reload fails: the rows stay, never the sample.
  delete r.calls.lists;
  const p = await run("run_ledger", { slots: { runs: items("run_ledger", "runs").slice(0, 3) } });
  assert.doesNotMatch(p.text("rl-base"), /^Sample/);
  // Over 20 pages: what was read is shown and said to be partial.
  const huge = Array.from({ length: 2050 }, (_, i) => ({ id: `r-${i}`, rev: "1", cells: { run: `R-${i}`, status: "completed", value: 50, seed: 1, params: "{}", checks: "[]", split: "s", split_hash: "h", scorer: "sc", metric: "m", started: "2026-12-01T00:00:00Z" } }));
  const big = await run("run_ledger", { slots: { runs: huge } });
  assert.equal(big.calls.lists.length, 20);
  assert.match(big.text("rl-base"), /· Partial$/);
});

test("Literature Review: a conflict leads; Maybe never adjudicates; Include adjudicates its stage, names its decider, keeps both originals", async () => {
  const r = await run("literature_review");
  assert.equal(r.calls.ready, 1);
  assert.equal(r.find(".lr-row").length, 16, "16 unique records, duplicates folded");
  assert.equal(r.text("lr-flow"), "Sample · 20 identified · 4 duplicates · 4 excluded · Protocol v3");
  assert.deepEqual(r.find(".lr-kpi").map((k) => k.textContent), ["16Records", "3Conflicts", "2Stale", "4Included"]);
  assert.equal(r.body.querySelector('.lr-row[aria-selected="true"]').getAttribute("data-id"), "lr-03");
  assert.ok(r.byText("span", "Decision conflict"));
  keyDoc(r, "d");
  briefOk(r.calls.discuss[0]);
  assert.match(r.calls.discuss[0].instruction, /^Help me adjudicate R-03: .* against protocol v3/);
  // Maybe on the conflict: a note in its history, the conflict stays.
  const m = await run("literature_review", { menu: "maybe" });
  m.byText("button", "Decide \u25be").click();
  await settle();
  assert.deepEqual(m.find(".lr-kpi").map((k) => k.textContent)[1], "3Conflicts", "Maybe leaves the conflict open");
  assert.equal(m.calls.writes.length, 0, "the sample is never written");
  assert.equal(m.calls.storeSet.length, 0, "nor saved to a store");

  const live = await run("literature_review", { slots: { records: items("literature_review", "records").slice(0, 3) }, choose: "S. Brandt" });
  assert.doesNotMatch(live.text("lr-flow"), /Sample/);
  live.byText("button", "Keep include").click();
  await settle();
  assert.deepEqual(live.calls.selects, ["Adjudicate R-03 as"]);
  const w = live.calls.writes[0];
  assert.equal(w.slot, "records");
  assert.equal(w.op, "patch");
  assert.deepEqual(Object.keys(w.input).sort(), ["cells", "id"]);
  assert.equal(w.input.id, "lr-03");
  assert.equal(w.opts.expectedRev, "1");
  assert.match(w.opts.key, /^w-[0-9a-z]{8,}$/);
  const c = w.input.cells;
  assert.deepEqual([c.adjudicated, c.adjudicated_stage, c.adjudicated_by, c.adjudicated_protocol, c.stage], ["include", "screen", "S. Brandt", "v3", "full_text"]);
  assert.match(c.adjudicated_at, /^\d{4}-\d{2}-\d{2}T/);
  assert.equal(c.rev_a, undefined, "both original decisions untouched");
  const hist = JSON.parse(c.history);
  assert.match(hist.at(-1).title, /^Adjudicated · Include · S\. Brandt$/);
  assert.match(hist.at(-1).at, /^\d{4}-\d{2}-\d{2}T/);
  assert.equal(live.find(".lr-kpi").map((k) => k.textContent)[1], "0Conflicts");
  // A second, different edit on the same row gets its own key.
  live.byText("button", "Decide \u25be").click();
});

test("writes: fresh keys per intent; conflict and unknown_outcome reload, never 'not saved' for an unknown outcome", async () => {
  const recs = items("literature_review", "records").slice(0, 3);
  const a = await run("literature_review", { slots: { records: recs }, writes: [{ ok: false, code: "unknown_outcome" }, { ok: false, code: "conflict" }] });
  a.byText("button", "Keep include").click();
  await settle();
  assert.match(a.calls.toast.at(-1), /^R-03 may have saved · reloading$/);
  const before = a.calls.lists.length;
  a.byText("button", "Keep exclude").click();
  await settle();
  assert.match(a.calls.toast.at(-1), /^R-03 changed elsewhere · reloaded$/);
  assert.ok(a.calls.lists.length > before, "re-listed");
  const keys = a.calls.writes.map((w) => w.opts.key);
  assert.equal(new Set(keys).size, keys.length, "a new key for each intent");
  assert.ok(keys.every((k) => !k.includes("lr-03")), "never derived from the row");
  assert.ok(!a.calls.toast.some((t) => /not saved/.test(t)));
});

test("every sample record's Discuss brief, and a 300-character title, stay inside the bridge's caps", async () => {
  for (const [slug, sel] of [["literature_review", ".lr-row"], ["run_ledger", ".rl-row"], ["submission_board", ".sb-cell"]]) await everyBrief(await run(slug), sel);
  const recs = items("literature_review", "records").slice(0, 2);
  recs[0].cells.title = "A".repeat(300);
  recs[0].cells.quote = "B".repeat(9000);
  recs[0].cells.reviewer_a = "C".repeat(200);
  const r = await run("literature_review", { slots: { records: recs } });
  r.body.querySelector('.lr-row[data-id="lr-01"]').click();
  keyDoc(r, "d");
  const b = r.calls.discuss.at(-1);
  briefOk(b);
  assert.ok(b.title.endsWith("\u2026") && b.title.length === 120);
  assert.equal(b.context, undefined, "no hidden context");
  assert.match(b.instruction, /Table 3, p\. 9: \u201cB+\u2026\u201d$/, "the passage is in the words the member reads, cut to fit");
});

test("Run Ledger: Score ranks comparable runs only; the baseline is the member's own and a failed one is dropped", async () => {
  const r = await run("run_ledger", { choose: "value" });
  assert.deepEqual(r.find(".rl-kpi").map((k) => k.textContent), ["13Runs", "8Comparable", "3Not comparable", "2Failed"]);
  assert.equal(r.body.querySelector('.rl-row[aria-selected="true"]').getAttribute("data-id"), "run-101");
  const rowText = (id) => r.body.querySelector(`.rl-row[data-id="${id}"]`).textContent;
  assert.match(rowText("run-104"), /72\.6 %\+1\.2 vs R-101/);
  assert.match(rowText("run-109"), /Split differs/);
  assert.match(rowText("run-113"), /Split unknown/);
  keyDoc(r, "d");
  assert.match(r.calls.discuss.at(-1).instruction, /^Help me check that R-101 is a sound baseline/);
  r.byText("button", "Sort: Configuration \u25be").click();
  await settle();
  const order = r.find(".rl-row").map((n) => n.getAttribute("data-id"));
  assert.deepEqual(order.slice(0, 8), ["run-106", "run-104", "run-107", "run-103", "run-105", "run-101", "run-108", "run-102"], "comparable runs by score");
  assert.deepEqual(order.slice(8), ["run-109", "run-110", "run-113", "run-111", "run-112"], "the rest after, unranked");
  // Newest by its recorded instant, not its words.
  const n = await run("run_ledger", { choose: "newest" });
  n.byText("button", "Sort: Configuration \u25be").click();
  await settle();
  assert.equal(n.find(".rl-row")[0].getAttribute("data-id"), "run-113");
  // On the sample a new baseline stays in the preview; live it goes to the member's own store.
  r.body.querySelector('.rl-row[data-id="run-110"]').click();
  r.byText("button", "Use as baseline").click();
  assert.equal(r.calls.storeSet.length, 0);
  const runs = items("run_ledger", "runs");
  const live = await run("run_ledger", { slots: { runs }, store: { run_ledger_baseline_v1: { base: "run-111" } } });
  assert.ok(live.calls.storeGet.every(([, o]) => o && o.scope === "member"), "read from the member store");
  assert.match(live.text("rl-base"), /^Baseline R-101/, "a stored baseline that failed is dropped");
  live.body.querySelector('.rl-row[data-id="run-110"]').click();
  live.byText("button", "Use as baseline").click();
  await settle();
  const set = live.calls.storeSet.find(([k]) => k === "run_ledger_baseline_v1");
  assert.deepEqual(JSON.parse(JSON.stringify(set)), ["run_ledger_baseline_v1", { base: "run-110" }, { scope: "member" }]);
  const log = live.calls.storeSet.find(([k]) => k === "run_ledger_log_v1");
  assert.equal(log[2].scope, "member");
  assert.match(log[1].log.at(-1).at, /^\d{4}-\d{2}-\d{2}T/);
  assert.equal(live.calls.writes.length, 0, "the runs slot is never written");
});

test("Submission Board: a new approval names its own decider and time, keeps the earlier one in history; old Changes await review", async () => {
  const r = await run("submission_board");
  assert.equal(r.find(".sb-cell").length, 17);
  assert.equal(r.find("th").length, 1 + 6 + 4);
  assert.deepEqual(r.find(".sb-kpi").map((k) => k.textContent), ["17Required", "3Missing", "4Awaiting", "3Superseded"]);
  assert.equal(r.find('.sb-cell[aria-pressed="true"]')[0].getAttribute("data-id"), "s1-budget");
  assert.equal(r.find(".sb-cell[aria-selected]").length, 0, "a button is pressed, never selected");
  assert.ok(r.byText("span", "Reviewed revision replaced"));
  assert.deepEqual(r.body.querySelector(".sb-field-a").children.map((b) => [b.className, b.textContent]), [["u-btn quiet", "Approve v3"], ["u-btn quiet", "Request changes"]], "two ghost answers, never a second primary");
  assert.match(r.text("sb-sum"), /^Sample · 4 submissions · 6 of 17 approved · Next due JGR Earth Surface Jan 8 · 23:59 UTC$/);

  const phone = await run("submission_board", { width: 390 });
  assert.equal(phone.find(".sb-row").length, 17);
  assert.equal(phone.find(".sb-gh").length, 4);
  phone.body.querySelector('[role="option"]').click();
  assert.equal(phone.doc.getElementById("sb-split").getAttribute("data-show"), "detail", "the first option opens a piece");

  const cells = items("submission_board", "requirements");
  const live = await run("submission_board", { slots: { requirements: cells }, choose: "R. Haas" });
  assert.doesNotMatch(live.text("sb-sum"), /^Sample/);
  live.byText("button", "Approve v3").click();
  await settle();
  assert.deepEqual(live.calls.selects, ["Approve v3 as"]);
  const w = live.calls.writes[0];
  assert.equal(w.slot, "requirements");
  assert.equal(w.input.id, "s1-budget");
  const c = w.input.cells;
  assert.deepEqual([c.decision, c.reviewed_rev, c.reviewer], ["approved", "v3", "R. Haas"], "the decider chosen, never the earlier reviewer");
  assert.match(c.decided_at, /^\d{4}-\d{2}-\d{2}T/);
  const hist = JSON.parse(c.history);
  assert.deepEqual(hist.slice(-2).map((h) => h.title), ["Earlier · Approved v2", "Approved v3 · R. Haas"]);
  assert.equal(hist.at(-2).detail, "A. Ilunga · Dec 9");
  // Changes asked on v3, then v4 lands: it waits for a fresh review.
  const moved = items("submission_board", "requirements");
  moved.find((x) => x.id === "s1-data-plan").cells.file_rev = "v4";
  const m = await run("submission_board", { slots: { requirements: moved } });
  assert.deepEqual(m.find(".sb-kpi").map((k) => k.textContent)[2], "5Awaiting");
});

test("live rows never carry the sample's tasks, personas or protocol; links come from record.rows by title", async () => {
  const recs = items("literature_review", "records").map((x) => ({ ...x, cells: { ...x.cells, protocol: undefined } }));
  recs.forEach((x) => delete x.cells.protocol);
  const r = await run("literature_review", { slots: { records: recs } });
  assert.doesNotMatch(r.text("lr-flow"), /Protocol/);
  r.body.querySelector('.lr-row[data-id="lr-02"]').click();
  assert.equal(r.find(".u-insp-link").length, 0, "no sample tasks on live rows");
  keyDoc(r, "d");
  assert.ok(!r.calls.discuss.at(-1).facts.some(([l]) => l === "Protocol"));
  assert.doesNotMatch(r.calls.discuss.at(-1).instruction, /v3/);
  const lists = { threads: Array.from({ length: 130 }, (_, i) => ({ id: `t-${i}`, title: i === 120 ? "Heat pump evidence review" : `Thread ${i}` })), outcomes: [{ id: "o-1", title: "Heat pump retrofit evidence synthesis" }] };
  const s = await run("literature_review", { lists });
  assert.ok(s.calls.rows.filter((c) => c === "threads").length === 2, "followed next_cursor");
  const link = s.find(".u-insp-link").find((b) => b.textContent.startsWith("Discussion"));
  assert.match(link.textContent, /Heat pump evidence review/);
  link.click();
  assert.deepEqual({ ...s.calls.open }, { kind: "thread", id: "t-120" });
  for (const slug of Object.keys(VIEWS)) assert.doesNotMatch(pkg(slug).html, /thread: "t|outcome: "o/, `${slug} bakes no record id`);
});

test("one filter by state: the counts narrow each View, and the one that is on says so", async () => {
  for (const [slug, p, id] of [["literature_review", "lr", "lr-kpis"], ["run_ledger", "rl", "rl-kpis"], ["submission_board", "sb", "sb-kpis"]]) {
    const { html } = pkg(slug);
    assert.doesNotMatch(html, /tabs: |s\.tab\b/, `${slug}: no second set of tabs with the same counts`);
    const r = await run(slug);
    r.find(`.${p}-kpi`)[1].click();
    assert.deepEqual(r.find(`.${p}-kpi`).map((k) => k.getAttribute("aria-pressed")), ["false", "true", "false", "false"], id);
  }
  const lr = await run("literature_review");
  lr.find(".lr-kpi")[1].click();
  assert.deepEqual(lr.find(".lr-row").map((n) => n.getAttribute("data-id")), ["lr-03", "lr-14", "lr-08"]);
});

test("Literature Review: the queue in sections, what each record says so far, and an effect beside its own kind alone", async () => {
  const r = await run("literature_review");
  assert.deepEqual(r.find(".lr-gh").map((n) => n.textContent), ["Conflicts3", "Source revised2", "Screen1", "Full text1", "Extract2", "Included3", "Excluded4"]);
  assert.ok(r.find(".lr-gh").every((n) => n.getAttribute("role") === "presentation"), "a heading is never an option");
  const read = (id) => r.body.querySelector(`.lr-row[data-id="${id}"]`).children.find((n) => n.className === "lr-read").children.map((n) => n.textContent);
  assert.deepEqual(read("lr-03"), ["Include \u00b7 Exclude", "Co-intervention"]);
  assert.deepEqual(read("lr-07"), ["1,840 kWh/yr", "1,510 to 2,170"], "thousands apart");
  assert.deepEqual(read("lr-01"), ["\u221218.4 %", "\u221222.1 to \u221214.7"], "a true minus");
  assert.deepEqual(read("lr-10"), ["\u22129.6 %", "No interval"], "a missing interval is said");
  assert.deepEqual([read("lr-19"), read("lr-15"), read("lr-04")], [["1 of 2 decided"], ["0 of 2 decided"], ["Wrong population"]]);
  r.body.querySelector('.lr-row[data-id="lr-07"]').click();
  assert.deepEqual(r.find(".lr-cmp-r").map((n) => n.children[0].textContent), ["R-06", "R-07"], "kWh/yr beside kWh/yr, never beside a percentage");
  assert.deepEqual(r.find(".lr-quote")[0].children.map((n) => [n.tagName, n.textContent])[1], ["B", "1,840"], "the number taken from the passage, where it stands");
  r.find(".lr-cmp-r")[0].click();
  assert.equal(r.body.querySelector('.lr-row[aria-selected="true"]').getAttribute("data-id"), "lr-06");
  r.body.querySelector('.lr-row[data-id="lr-02"]').click();
  assert.equal(r.find(".lr-cmp-r").length, 0, "nothing to compare, nothing drawn");
  // A reviewer who said maybe chose neither: Include is made, not kept.
  r.body.querySelector('.lr-row[data-id="lr-14"]').click();
  assert.deepEqual(r.body.querySelector(".lr-field-a").children.map((n) => n.textContent), ["Include", "Keep exclude"]);
});

test("Run Ledger: seeds under their mean, a gain in ink only outside the baseline's own spread, no tick for a run that cannot compare", async () => {
  const r = await run("run_ledger");
  const heads = r.find(".rl-gh");
  assert.deepEqual(heads.map((n) => n.children[0]?.children[0]?.textContent ?? n.textContent), ["Baseline settings", "lr 1e-4", "warmup 1000", "Not comparable", "Failed"]);
  assert.match(heads[0].textContent, /mean of 3 seeds71\.37 %$/);
  assert.match(heads[1].textContent, /mean of 3 seeds72\.43 %\+1\.07 vs R-101$/);
  assert.match(heads[2].textContent, /mean of 2 seeds71\.55 %\+0\.18 vs R-101$/);
  const out = (n) => n.walk().find((x) => x.className === "rl-dl").hasAttribute("data-out");
  assert.deepEqual([out(heads[1]), out(heads[2])], [true, false], "72.43 is past the baseline's 70.9 to 71.8, 71.55 inside it");
  assert.deepEqual(r.find(".rl-row").slice(0, 3).map((n) => n.getAttribute("data-id")), ["run-101", "run-102", "run-103"], "the baseline's seeds together");
  const ticks = (id) => r.body.querySelector(`.rl-row[data-id="${id}"]`).walk().filter((n) => n.tagName === "B").length;
  assert.deepEqual(["run-104", "run-109", "run-111", "run-112"].map(ticks), [1, 0, 0, 0]);
  r.body.querySelector('.rl-row[data-id="run-110"]').click();
  assert.ok(!r.find(".rl-bd").length, "its delta is held back");
  assert.ok(!r.byText("button", "Set as baseline"), "one way to make it the baseline, not two");
  r.body.querySelector('.rl-row[data-id="run-104"]').click();
  keyDoc(r, "d");
  const facts = Object.fromEntries(r.calls.discuss.at(-1).facts);
  assert.equal(facts["Exact match"], "72.6 % \u00b7 +1.2 vs R-101");
  assert.equal(facts["Changed from R-101"], "lr 3e-4 \u2192 1e-4", "what the hidden context held is a fact");
});

test("Submission Board: days left lead each row; what is open follows by deadline and opens its piece", async () => {
  const r = await run("submission_board");
  assert.deepEqual(r.find(".sb-left").map((n) => n.textContent), ["19days", "25days", "33days", "45days"]);
  const next = r.find(".sb-next");
  assert.equal(next.length, 11, "every required piece not yet approved");
  assert.deepEqual(next.slice(0, 3).map((n) => n.children.map((c) => c.textContent)), [
    ["19 days", "Figures", "JGR Earth Surface", "Review v5, approved on v4", "R. Haas"],
    ["19 days", "Narrative", "JGR Earth Surface", "Review v2", "R. Haas"],
    ["25 days", "Budget", "NSF CAREER", "Review v3, approved on v2", "A. Ilunga"],
  ]);
  r.find(".sb-next").find((n) => n.getAttribute("data-next") === "s2-biosketch").click();
  assert.equal(r.body.querySelector('.sb-cell[aria-pressed="true"]').getAttribute("data-id"), "s2-biosketch", "both places show the same piece");
  assert.deepEqual(r.find('.sb-next[aria-current="true"]').map((n) => n.getAttribute("data-next")), ["s2-biosketch"]);
  const late = items("submission_board", "requirements").filter((x) => x.cells.sub === "S4");
  for (const x of late) x.cells.due = "2020-01-01T12:00:00+00:00";
  const l = await run("submission_board", { slots: { requirements: late } });
  assert.match(l.find(".sb-left")[0].textContent, /^\d+d late$/);
  assert.ok(l.find(".sb-left")[0].hasAttribute("data-late"));
});

test("on a phone each list has one Tab stop before anything is picked, and a piece with no past shows no empty history", async () => {
  for (const [slug, sel] of [["literature_review", ".lr-row"], ["run_ledger", ".rl-row"], ["submission_board", ".sb-row"]]) {
    const r = await run(slug, { width: 390 });
    assert.deepEqual(r.find(sel).map((n) => n.tabIndex).filter((t) => t === 0).length, 1, `${slug}: the list can be reached from the keyboard`);
    assert.equal(r.find(sel)[0].tabIndex, 0, slug);
  }
  const r = await run("submission_board");
  r.body.querySelector('.sb-cell[data-id="s4-letters"]').click();
  assert.ok(r.byText("span", "No file attached"));
  assert.ok(!r.byText("span", "History"));
});

test("a filter that leaves the picked row out shows the row it moves to, in the list and beside it alike", async () => {
  for (const [slug, p, row, on, kpi] of [["literature_review", "lr", ".lr-row", "aria-selected", 3], ["run_ledger", "rl", ".rl-row", "aria-selected", 3], ["submission_board", "sb", ".sb-cell", "aria-pressed", 1]]) {
    const r = await run(slug);
    const was = r.body.querySelector(".u-insp-title").textContent;
    r.find(`.${p}-kpi`)[kpi].click();
    const id = r.body.querySelector(`${row}[${on}="true"]`).getAttribute("data-id");
    const shown = r.body.querySelector(".u-insp-title").textContent;
    assert.notEqual(shown, was, `${slug}: the inspector moved with the list`);
    r.body.querySelector(`${row}[data-id="${id}"]`).click();
    assert.equal(r.body.querySelector(".u-insp-title").textContent, shown, `${slug}: to the very row that is marked`);
  }
});

test("stacked: a filter that hides the picked row leaves the Tab stop on a shown one, and the keys act on that one", async () => {
  const CASES = [
    ["literature_review", 390, ".lr-row", "lr-kpi", "lr-07", 1, "All records"],
    ["literature_review", 700, ".lr-row", "lr-kpi", "lr-07", 1, "All records"],
    ["run_ledger", 390, ".rl-row", "rl-kpi", "run-104", 3, "All runs"],
    ["run_ledger", 700, ".rl-row", "rl-kpi", "run-104", 3, "All runs"],
    ["submission_board", 390, ".sb-row", "sb-kpi", "s3-narrative", 1, "All pieces"],
    ["submission_board", 700, ".sb-cell", "sb-kpi", "s3-narrative", 1, "All pieces"],
  ];
  for (const [slug, width, sel, kpi, pick, filter, label] of CASES) {
    const what = `${slug} at ${width}`;
    const r = await run(slug, { width });
    const stops = () => r.find(sel).filter((n) => n.tabIndex === 0);
    const open = () => r.doc.getElementById(`${kpi.slice(0, 2)}-split`).getAttribute("data-show");
    const back = () => r.byText("button", `\u2039 ${label}`).click();
    const brief = () => JSON.stringify(r.calls.discuss.at(-1));
    r.body.querySelector(`${sel}[data-id="${pick}"]`).click();
    keyDoc(r, "d");
    const hidden = brief();
    back();
    assert.equal(stops()[0].getAttribute("data-id"), pick, `${what}: back on the row that was picked`);
    r.find(`.${kpi}`)[filter].click();
    assert.equal(stops().length, 1, `${what}: one Tab stop`);
    const stop = stops()[0], id = stop.getAttribute("data-id");
    assert.notEqual(id, pick, what);
    assert.ok(!stop.hasAttribute("data-dim"), `${what}: on a row the filter keeps`);
    // Discuss from the list is about the row with the Tab stop, focused or not, never the hidden one.
    keyDoc(r, "d");
    const listed = brief();
    assert.notEqual(listed, hidden, `${what}: d never discusses a row the filter hides`);
    stop.dispatch("keydown", { key: "d" });
    assert.equal(brief(), listed, what);
    stop.dispatch("keydown", { key: "Enter" });
    assert.equal(open(), "detail", what);
    keyDoc(r, "d");
    assert.equal(brief(), listed, `${what}: Enter opened the very row that had the Tab stop`);
    back();
    // Another pick hidden the same way: an arrow goes on from the focused row, not from the hidden one.
    if (sel !== ".sb-cell") {
      r.find(`.${kpi}`)[0].click();
      r.body.querySelector(`${sel}[data-id="${pick}"]`).click();
      back();
      r.find(`.${kpi}`)[filter].click();
      stops()[0].dispatch("keydown", { key: "ArrowDown" });
      assert.equal(stops()[0].getAttribute("data-id"), r.find(sel)[1].getAttribute("data-id"), `${what}: down to the second row shown`);
    }
  }
});

test("stacked: Enter with nothing picked opens the row it is on; a link to a hidden row leaves the list its Tab stop", async () => {
  for (const [slug, sel] of [["literature_review", ".lr-row"], ["run_ledger", ".rl-row"], ["submission_board", ".sb-row"]]) {
    const r = await run(slug, { width: 390 });
    keyDoc(r, "d");
    assert.equal(r.calls.discuss.length, 0, `${slug}: nothing picked, nothing to discuss`);
    r.find(sel)[0].dispatch("keydown", { key: "Enter" });
    assert.ok(r.body.querySelector(".u-insp-title"), `${slug}: a record, never an empty page`);
    assert.equal(r.find(`${sel}[aria-selected="true"]`)[0], r.find(sel)[0], slug);
  }
  const r = await run("run_ledger", { width: 390 });
  r.find(".rl-kpi")[3].click();
  r.body.querySelector('.rl-row[data-id="run-111"]').click();
  r.find(".u-insp-link").find((b) => b.textContent.startsWith("Parent run")).click();
  assert.match(r.body.querySelector(".u-insp-title").textContent, /^Baseline/, "R-101, which Failed hides");
  r.byText("button", "\u2039 All runs").click();
  assert.deepEqual(r.find(".rl-row").filter((n) => n.tabIndex === 0).map((n) => n.getAttribute("data-id")), ["run-111"]);
  // On a desk a dimmed piece can still be picked: the Tab stop goes with it, so Tab leaves the board from there.
  const s = await run("submission_board");
  s.find(".sb-kpi")[1].click();
  s.body.querySelector('.sb-cell[data-id="s1-narrative"]').click();
  assert.deepEqual(s.find(".sb-cell").filter((n) => n.tabIndex === 0).map((n) => n.getAttribute("data-id")), ["s1-narrative"]);
});

test("Run Ledger: a live score that is blank or not a number is no score: the axis, the band and every mean stand as without it", async () => {
  const drawn = (r) => r.find(".rl-row").filter((n) => /^run-1/.test(n.getAttribute("data-id"))).map((n) => [n.getAttribute("data-id"), n.textContent, n.walk().map((x) => x.getAttribute("style")).filter(Boolean)]);
  const heads = (r) => r.find(".rl-gh").map((n) => n.textContent);
  const good = items("run_ledger", "runs");
  good.find((x) => x.id === "run-104").cells.value = "72.6";
  const without = await run("run_ledger", { slots: { runs: good } });
  assert.match(heads(without)[1], /72\.43 %\+1\.07/, "a score written as text still counts");
  const odd = ["", "  ", "n/a", "NaN", "Infinity", null, true].map((value, i) => {
    const x = structuredClone(good.find((g) => g.id === (i % 2 ? "run-101" : "run-104")));
    return { ...x, id: `odd-${i}`, cells: { ...x.cells, run: `X-${i}`, value } };
  });
  const r = await run("run_ledger", { slots: { runs: [...good, ...odd] }, store: { run_ledger_baseline_v1: { base: "odd-1" } } });
  assert.deepEqual(drawn(r), drawn(without), "every other run is drawn as before");
  assert.deepEqual(heads(r), heads(without));
  assert.equal(r.text("rl-cols"), without.text("rl-cols"), "the same ends of the axis");
  assert.match(r.text("rl-base"), /^Baseline R-101/, "a run with no score is no baseline");
  assert.deepEqual(r.find(".rl-kpi").map((k) => k.textContent), ["20Runs", "8Comparable", "3Not comparable", "9Failed"]);
  for (const x of odd) {
    const n = r.body.querySelector(`.rl-row[data-id="${x.id}"]`);
    assert.match(n.textContent, /\u2013No score/, `${JSON.stringify(x.cells.value)} is no score`);
    n.click();
    assert.equal(r.body.querySelector(".rl-field-h").children[0].textContent, "No score", "said as it is: no check failed");
    assert.equal(r.find(".rl-big").length, 0);
    keyDoc(r, "d");
    briefOk(r.calls.discuss.at(-1), x.id);
    assert.doesNotMatch(JSON.stringify(r.calls.discuss.at(-1)), /NaN|Infinity/);
  }
  assert.doesNotMatch(r.body.textContent + r.body.walk().map((n) => n.getAttribute("style") ?? "").join(), /NaN|Infinity/);
});
