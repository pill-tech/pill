// Accounting stock Views (`itm_01MACW0ZHKH08Z28H00XX381Q8`, wiki `niches/accounting`, `niches/views-pass3-group-c`):
// Books, Reconcile, Close Board, Bills & Invoices and Cash Planner under `crates/hub/stock_views/accounting/<slug>/`.
// Each package holds the closed spec-2 manifest, passes the publish lint (all 19 rules), carries its sample.json
// verbatim as the preview fallback, wires `pill.discuss`, `pill.contract.call` and `pill.ready` and reads only slots
// it declares. The samples are one company's books: every journal entry balances, each currency's balance sheet
// closes to 0.00, and Reconcile, Bills & Invoices and Cash Planner agree with Books where they meet.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { HEvent, runBundle } from "./stock-view-harness.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../../../crates/hub/stock_views/accounting");
const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

/** The eight frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`), and the ones that only read. */
const CATALOG = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const READ_ONLY_MAJORS = ["accounting.ledger@1"];
const ROSTER = {
  books: { title: "Books", contracts: ["accounting.ledger@1"] },
  reconcile: { title: "Reconcile", contracts: ["accounting.ledger@1", "storage.table@1"] },
  close_board: { title: "Close Board", contracts: ["work.items@1", "storage.table@1"] },
  bills_invoices: { title: "Bills & Invoices", contracts: ["accounting.ledger@1", "storage.table@1"] },
  cash_planner: { title: "Cash Planner", contracts: ["accounting.ledger@1", "storage.table@1"] },
};
/** The kit each is made for: those on kit 3 (wiki `stock-views-kit-3-retrofit`) are at 2.0.0, and run on the shared harness. */
const KIT = { books: 2, reconcile: 2, close_board: 2, bills_invoices: 3, cash_planner: 2 };
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];

const read = (slug, file) => readFileSync(join(ROOT, slug, file), "utf8");
const pkg = (slug) => ({ manifest: JSON.parse(read(slug, "manifest.json")), html: read(slug, "index.html"), sample: JSON.parse(read(slug, "sample.json")) });
/** An exact decimal string as whole cents; never a float sum. */
const cents = (s) => {
  const t = String(s).trim();
  const neg = t.startsWith("-");
  const [w, f = ""] = t.replace(/^[-+]/, "").split(".");
  assert.match(t, /^-?\d+(\.\d{1,2})?$/, `exact decimal: ${s}`);
  const v = Number(w) * 100 + Number((f + "00").slice(0, 2));
  return neg ? -v : v;
};
const P = Object.fromEntries(Object.keys(ROSTER).map((s) => [s, pkg(s)]));

test("accounting: exactly the five packages, each a manifest, an index.html and a sample.json (kit 3: its settings' ids too)", () => {
  const dirs = readdirSync(ROOT).filter((d) => statSync(join(ROOT, d)).isDirectory()).sort();
  assert.deepEqual(dirs, Object.keys(ROSTER).sort());
  for (const d of dirs) assert.deepEqual(readdirSync(join(ROOT, d)).sort(), [...(KIT[d] === 3 ? ["customize.ids.json"] : []), "index.html", "manifest.json", "sample.json"], d);
});

test("manifests: the closed spec-2 shape, project scope, frozen contracts, project-store fallback, curated icons", () => {
  for (const [slug, want] of Object.entries(ROSTER)) {
    const m = P[slug].manifest;
    assert.deepEqual(Object.keys(m), KEYS, `${slug}: keys in order, nothing else`);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, KIT[slug]);
    assert.equal(m.template_id, `accounting.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.equal(m.template_version, KIT[slug] === 3 ? "2.0.0" : "1.0.0");
    assert.equal(m.niche, "accounting");
    assert.equal(m.title, want.title);
    assert.ok(m.title.length <= 24 && !/dashboard$/i.test(m.title), `${slug}: a sidebar label`);
    assert.ok(ICON_NAMES.includes(m.icon), `${slug}: icon ${m.icon}`);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout));
    assert.match(m.workflow_id, /^accounting\.[a-z][a-z0-9_]*$/);
    assert.ok(typeof m.summary === "string" && m.summary.length > 40 && [...m.summary].length <= 160 && !/\n/.test(m.summary) && m.summary.trim() === m.summary, `${slug}: one line of at most 160 characters`);
    assert.ok(m.contracts.length >= 1 && m.contracts.length <= 8);
    const slots = new Set();
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c), ["slot", "contract", "mode", "optional", "fallback"], `${slug}: slot keys`);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(!slots.has(c.slot), `${slug}: slot ${c.slot} once`);
      slots.add(c.slot);
      assert.ok(CATALOG.includes(c.contract), `${slug}: ${c.contract} is a frozen major`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      if (READ_ONLY_MAJORS.includes(c.contract)) assert.equal(c.mode, "read_only", `${slug}: ${c.contract} only reads`);
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store");
    }
    assert.deepEqual([...new Set(m.contracts.map((c) => c.contract))].sort(), [...want.contracts].sort(), `${slug}: contracts`);
  }
});

test("bundles: pass the publish lint, stay in budget, carry no h1, hex, shadow, gradient, address or emoji", () => {
  for (const slug of Object.keys(ROSTER)) {
    const { html } = P[slug];
    assert.deepEqual(lintPage(html, { kit: KIT[slug] }), [], `${slug}: lint`);
    assert.ok(Buffer.byteLength(html) < 256 * 1024, `${slug}: bundle size`);
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|\/\/[a-z]/i, slug);
    assert.doesNotMatch(html, /\p{Extended_Pictographic}/u, `${slug}: emoji`);
    assert.match(html, KIT[slug] === 3 ? /^<script type="application\/json" id="pill-customize">[^<]*<\/script>\n<main class="u-page u-wb sk ac[^"]*" id="ac" data-layout="full">/ : /^<main class="u-page ac[^"]*" id="ac" data-layout="full">/, `${slug}: one main page`);
  }
});

test("bundles: the embedded preview data is sample.json, and the script runs, reads only declared slots and hands off to Pill", () => {
  for (const slug of Object.keys(ROSTER)) {
    const { html, sample, manifest } = P[slug];
    // A kit 3 View's settings are a block of data, not a script.
    const scripts = [...html.matchAll(/<script\b(?! type="application\/json")[^>]*>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
    assert.equal(scripts.length, 1, `${slug}: one script`);
    const embedded = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(scripts[0]);
    assert.ok(embedded, `${slug}: sample embedded between its markers`);
    assert.deepEqual(JSON.parse(embedded[1]), sample, `${slug}: embedded sample equals sample.json`);
    assert.match(scripts[0], /callContract\(slot, "list", cursor \? \{ limit: 100, cursor: cursor \} : \{ limit: 100 \}\)/, `${slug}: lists 100 rows a page and follows \`next\``);
    assert.match(scripts[0], /\{ key: freshKey\(\), expectedRev: rev \|\| "0" \}/, `${slug}: a fresh idempotency key per write`);
    assert.doesNotMatch(JSON.stringify(sample), /"(thr|out|prj|itm|del|spg)_[0-9A-HJKMNP-TV-Z]{26}"/, `${slug}: no baked record ids`);
    assert.doesNotThrow(() => new vm.Script(scripts[0], { filename: `${slug}/index.html` }), `${slug}: script parses`);
    for (const call of ["pill.ready()", "pill.discuss(", "pill.contract.call(", "pill.contract.subscribe(", "record.rows", "pill.ui.splitPane(", ...(KIT[slug] === 3 ? ["sk-dl", "skDots(", "pill.ui.tabs(", "skSearch(", "skSec(", "skCall(", "skAttn(", "skMenu("] : ["u-insp-kv", "pill.ui.filterBar(", "u-insp-head", "u-insp-sec"])]) assert.ok(scripts[0].includes(call), `${slug}: ${call}`);
    const read = [...scripts[0].matchAll(/readSlot\("([a-z_]+)"\)/g)].map((m) => m[1]);
    const declared = manifest.contracts.map((c) => c.slot);
    assert.ok(read.length >= 1, `${slug}: reads a slot`);
    for (const s of read) assert.ok(declared.includes(s), `${slug}: reads ${s}, which it declares`);
    for (const s of declared) assert.ok(read.includes(s), `${slug}: declares ${s}, which it reads`);
    const writes = [...scripts[0].matchAll(/(?:putRow|write)\("([a-z_]+)"/g)].map((m) => m[1]);
    for (const s of writes) assert.equal(manifest.contracts.find((c) => c.slot === s)?.mode, "read_write", `${slug}: writes ${s} only through a read_write slot`);
    assert.doesNotMatch(scripts[0], /navigator\.clipboard|eval\(|new Function|innerHTML|position:\s*fixed/, slug);
  }
});

// ---- the books themselves --------------------------------------------------------------------------------------
const books = P.books.sample;
const ACC = Object.fromEntries(books.accounts.map((a) => [a.code, a]));
const balances = () => {
  const b = Object.fromEntries(books.accounts.map((a) => [a.code, 0]));
  for (const j of books.journal) for (const l of j.lines) b[l.account] += cents(l.debit) - cents(l.credit);
  return b;
};

test("books: every entry balances in its one currency, and each currency's balance sheet closes to 0.00", () => {
  for (const j of books.journal) {
    const dr = j.lines.reduce((n, l) => n + cents(l.debit), 0);
    const cr = j.lines.reduce((n, l) => n + cents(l.credit), 0);
    assert.equal(dr, cr, `${j.id} balances`);
    assert.ok(dr > 0, `${j.id} moves money`);
    for (const l of j.lines) assert.equal(ACC[l.account]?.currency, j.currency, `${j.id}: ${l.account} is a ${j.currency} account`);
  }
  assert.equal(new Set(books.journal.map((j) => j.id)).size, books.journal.length, "entry ids unique");
  const b = balances();
  for (const ccy of ["USD", "EUR"]) {
    const sum = (type) => books.accounts.filter((a) => a.currency === ccy && a.type === type).reduce((n, a) => n + b[a.code], 0);
    const assets = sum("asset"), liab = -sum("liability"), equity = -sum("equity"), net = -sum("income") - sum("expense");
    assert.equal(assets - (liab + equity + net), 0, `${ccy}: A − (L + E) = 0.00`);
    const dr = books.accounts.filter((a) => a.currency === ccy && b[a.code] > 0).reduce((n, a) => n + b[a.code], 0);
    const cr = books.accounts.filter((a) => a.currency === ccy && b[a.code] < 0).reduce((n, a) => n - b[a.code], 0);
    assert.equal(dr, cr, `${ccy}: trial balance`);
  }
  assert.equal(b["1000"], cents("38526.40"), "Operating closes at 38,526.40");
  assert.equal(b["1010"], cents("30.00"), "the 30.00 Stripe fee is left in clearing");
});

test("books: the second book differs on the 30.00 fee alone (clearing and fees), every other account agrees", () => {
  const b = balances();
  const off = books.parity.balances.filter((p) => cents(p.balance) !== b[p.account]);
  assert.deepEqual(off.map((p) => p.account).sort(), ["1010", "5400"]);
  for (const p of off) assert.equal(Math.abs(b[p.account] - cents(p.balance)), 3000);
  assert.equal(books.parity.balances.length, books.accounts.length);
});

test("reconcile: drafts never over-allocate a line or reuse a posting, and the fee stays unexplained", () => {
  const r = P.reconcile.sample;
  const line = Object.fromEntries(r.statement.map((l) => [l.id, l]));
  const post = Object.fromEntries(r.ledger.map((p) => [p.id, p]));
  const usedLine = {}, usedPost = {};
  for (const m of r.matches) {
    assert.ok(line[m.line] && post[m.entry], `${m.line} → ${m.entry} exist`);
    assert.equal(line[m.line].account, post[m.entry].account, `${m.line}: same account`);
    assert.equal(Math.sign(cents(m.amount)), Math.sign(cents(line[m.line].amount)), `${m.line}: same sign`);
    usedLine[m.line] = (usedLine[m.line] ?? 0) + cents(m.amount);
    usedPost[m.entry] = (usedPost[m.entry] ?? 0) + cents(m.amount);
  }
  for (const [id, v] of Object.entries(usedLine)) assert.ok(Math.abs(v) <= Math.abs(cents(line[id].amount)), `${id} not over-allocated`);
  for (const [id, v] of Object.entries(usedPost)) assert.ok(Math.abs(v) <= Math.abs(cents(post[id].amount)), `${id} not reused`);
  assert.equal(usedLine["B-03"], cents("6000.00"), "B-03 is a split left half done");
  for (const p of r.ledger) assert.ok(books.journal.some((j) => j.id === p.entry), `${p.entry} is a Books entry`);
  const opening = books.journal.find((j) => j.id === "JE-1101").lines.find((l) => l.account === "1000").debit;
  assert.equal(r.accounts.find((a) => a.account === "1000").opening, opening, "statement opens where the books do");
  const fee = line["P-03"];
  assert.equal(fee.amount, "-30.00");
  assert.ok(!r.ledger.some((p) => p.account === "1010" && cents(p.amount) === -3000), "no book entry for the 30.00 fee");
});

test("close board: one cell per step and entity, dependencies point back, two sign-offs are stale", () => {
  const c = P.close_board.sample;
  assert.equal(c.cells.length, c.steps.length * c.entities.length);
  for (const s of c.steps) for (const e of c.entities) assert.equal(c.cells.filter((x) => x.step === s.id && x.entity === e.id).length, 1, `${s.id} ${e.id}`);
  c.steps.forEach((s, i) => s.depends.forEach((d) => assert.ok(c.steps.findIndex((x) => x.id === d) < i, `${s.id} after ${d}`)));
  const stale = c.cells.filter((x) => x.state === "signed" && x.receipts.length && x.receipts.at(-1).rev < x.rev).map((x) => `${x.step} ${x.entity}`);
  assert.deepEqual(stale, ["CL-01 DE", "CL-10 UK"]);
  for (const x of c.cells) {
    for (const r of x.receipts) assert.ok(r.rev <= x.rev && r.by && r.at, `${x.step} ${x.entity} receipt`);
    if (x.state === "signed") assert.ok(x.receipts.length, `${x.step} ${x.entity}: signed needs a receipt`);
    assert.ok(["open", "in_progress", "blocked", "review", "signed", "na"].includes(x.state));
    if (x.state === "blocked") assert.ok(x.blocker, `${x.step} ${x.entity}: says why`);
  }
  assert.ok(c.entities.every((e) => e.lock === "Open"), "the ledger is never locked from here");
});

test("bills & invoices: open balances tie to the ledger, but for the one duplicate bill", () => {
  const s = P.bills_invoices.sample;
  const b = balances();
  const open = (x) => cents(x.gross) - [...x.credits, ...x.allocations].reduce((n, y) => n + cents(y.amount), 0);
  const total = (side, ccy) => s.items.filter((x) => x.side === side && x.currency === ccy).reduce((n, x) => n + open(x), 0);
  for (const x of s.items) {
    assert.ok(open(x) >= 0, `${x.id}: never over-settled`);
    assert.equal(cents(x.net) + cents(x.tax), cents(x.gross), `${x.id}: net + tax = gross`);
    if (x.disputed) assert.ok(cents(x.disputed.amount) <= open(x), `${x.id}: disputed within open`);
  }
  assert.equal(cents(s.control.invoice.USD), b["1100"]);
  assert.equal(cents(s.control.invoice.EUR), b["1110"]);
  assert.equal(cents(s.control.bill.USD), -b["2000"]);
  assert.equal(cents(s.control.bill.EUR), -b["2010"]);
  assert.equal(total("invoice", "USD"), b["1100"]);
  assert.equal(total("invoice", "EUR"), b["1110"]);
  assert.equal(total("bill", "EUR"), -b["2010"]);
  const dup = s.items.find((x) => x.duplicate_of);
  assert.equal(dup.id, "B-3311");
  assert.equal(total("bill", "USD") - -b["2000"], open(dup), "payables differ by exactly the duplicate");
});

test("cash planner: opens at the books' balance, 13 contiguous weeks, the slip scenario alone breaks the reserve", () => {
  const c = P.cash_planner.sample;
  assert.equal(cents(c.opening.amount), balances()["1000"]);
  assert.equal(c.weeks.length, 13);
  c.weeks.forEach((w, i) => { assert.equal(w.n, i + 1); if (i) assert.equal((Date.parse(w.from) - Date.parse(c.weeks[i - 1].from)) / 86400000, 7); });
  for (const f of c.flows) {
    const w = c.weeks[f.week - 1];
    assert.ok(f.date >= w.from && f.date <= w.to, `${f.id} dated in W${f.week}`);
    assert.ok(cents(f.amount) > 0 && ["in", "out"].includes(f.kind) && ["actual", "estimate"].includes(f.basis));
    if (f.basis === "actual") assert.ok(f.week <= c.actual_through && f.ref, `${f.id}: an actual is locked with its reference`);
  }
  const run = (moves) => {
    let bal = cents(c.opening.amount);
    return c.weeks.map((w) => {
      for (const f of c.flows) if ((moves.find((m) => m.flow === f.id)?.week ?? f.week) === w.n) bal += (f.kind === "in" ? 1 : -1) * cents(f.amount);
      return bal;
    });
  };
  const reserve = cents(c.reserve);
  assert.deepEqual(run([]).filter((v) => v < reserve), [], "baseline keeps the reserve");
  const scen = run(c.scenarios[0].moves);
  assert.deepEqual(scen.map((v, i) => (v < reserve ? i + 1 : 0)).filter(Boolean), [7, 8], "the slipped deposit breaks it in W7 and W8");
  for (const m of c.scenarios[0].moves) assert.equal(c.flows.find((f) => f.id === m.flow).basis, "estimate", "only estimates move");
});

// ---- behaviour: each View's script run on a stand-in DOM against a stand-in `pill` ------------------------------
const { DISCUSS_MOST } = await load("sidebar-pages/types");

class Ev {
  constructor(type, o = {}) { this.type = type; Object.assign(this, o); }
  preventDefault() {}
  stopPropagation() { this.stopped = true; }
}
const one = (el, sel) => {
  const m = /^([a-z0-9-]+)?(#[\w-]+)?((?:\.[\w-]+)*)((?:\[[^\]]+\])*)$/i.exec(sel);
  if (!m) throw new Error(`the stand-in DOM reads no selector ${sel}`);
  if (m[1] && el.tagName !== m[1].toLowerCase()) return false;
  if (m[2] && el.getAttribute("id") !== m[2].slice(1)) return false;
  for (const c of m[3].match(/\.[\w-]+/g) || []) if (!el.classList.contains(c.slice(1))) return false;
  for (const a of m[4].match(/\[[^\]]+\]/g) || []) {
    const [, k, v] = /^\[([\w-]+)(?:="([^"]*)")?\]$/.exec(a);
    if (!el.hasAttribute(k) || (v !== undefined && el.getAttribute(k) !== v)) return false;
  }
  return true;
};
const fits = (el, sel) =>
  sel.split(",").some((s) => {
    const parts = s.trim().split(/\s+/);
    if (!one(el, parts.at(-1))) return false;
    let p = el.parentNode, i = parts.length - 2;
    while (i >= 0 && p) { if (p.tagName && p.tagName !== "#text" && one(p, parts[i])) i--; p = p.parentNode; }
    return i < 0;
  });
class Node {
  constructor(doc, tag) {
    this.ownerDocument = doc; this.tagName = tag; this.children = []; this.attrs = {}; this.on = {}; this.parentNode = null; this._text = ""; this.tabIndex = -1;
    this.style = { props: {}, setProperty(k, v) { this.props[k] = v; }, removeProperty(k) { delete this.props[k]; } };
    const self = this;
    this.classList = { add: (...c) => (self.className = [...new Set([...self.className.split(/\s+/).filter(Boolean), ...c])].join(" ")), remove: (...c) => (self.className = self.className.split(/\s+/).filter((x) => x && !c.includes(x)).join(" ")), contains: (c) => self.className.split(/\s+/).includes(c) };
  }
  get className() { return this.attrs.class || ""; }
  set className(v) { this.attrs.class = v; }
  get id() { return this.attrs.id || ""; }
  set id(v) { this.attrs.id = v; }
  get type() { return this.attrs.type; }
  set type(v) { this.attrs.type = v; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  removeAttribute(k) { delete this.attrs[k]; }
  append(...ns) { for (const n of ns) { const x = typeof n === "string" ? this.ownerDocument.createTextNode(n) : n; if (x.parentNode) x.parentNode.children = x.parentNode.children.filter((c) => c !== x); x.parentNode = this; this.children.push(x); } }
  insertBefore(n, ref) { if (n.parentNode) n.parentNode.children = n.parentNode.children.filter((c) => c !== n); n.parentNode = this; const i = this.children.indexOf(ref); if (i < 0) this.children.push(n); else this.children.splice(i, 0, n); }
  get lastChild() { return this.children.at(-1) ?? null; }
  get textContent() { return this.tagName === "#text" ? this._text : this.children.map((c) => c.textContent).join(" "); }
  set textContent(v) { if (this.tagName === "#text") { this._text = String(v); return; } this.children.forEach((c) => (c.parentNode = null)); this.children = []; if (v !== "" && v != null) this.append(this.ownerDocument.createTextNode(String(v))); }
  addEventListener(t, f, cap) { (this.on[t] ??= []).push({ f, cap: !!cap }); }
  removeEventListener() {}
  click() {
    const e = new Ev("click"); e.target = this;
    const path = []; for (let n = this; n; n = n.parentNode) path.push(n);
    for (const x of [...path].reverse()) for (const l of x.on.click || []) if (l.cap) l.f(e);
    for (const x of path) { for (const l of x.on.click || []) if (!l.cap) l.f(e); if (e.stopped) break; }
  }
  closest(sel) { for (let n = this; n && n.tagName; n = n.parentNode) if (n.tagName !== "#text" && fits(n, sel)) return n; return null; }
  querySelectorAll(sel) { const out = []; const walk = (n) => { for (const c of n.children) { if (c.tagName !== "#text" && fits(c, sel)) out.push(c); walk(c); } }; walk(this); return out; }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  focus() {} scrollIntoView() {} scrollTo() {}
  getBoundingClientRect() { return { width: 1000, height: 600, top: 0, left: 0, right: 1000, bottom: 600 }; }
}
class Doc {
  constructor() { this.documentElement = new Node(this, "html"); this.body = new Node(this, "body"); this.documentElement.append(this.body); }
  createElement(t) { return new Node(this, t.toLowerCase()); }
  createTextNode(t) { const n = new Node(this, "#text"); n._text = t; return n; }
  getElementById(id) { return this.documentElement.querySelector(`[id="${id}"]`); }
  querySelectorAll(s) { return this.documentElement.querySelectorAll(s); }
  addEventListener() {}
}
const settle = async () => { for (let i = 0; i < 12; i++) await new Promise((r) => setImmediate(r)); };

/**
 * A kit 3 View run on the shared harness (its own markup), read through the names the others are: `bar()` its tabs,
 * `raw().onChange` a search and a tab as a person makes them, `text("ac-top")` what stands over the rows.
 */
async function runKit3(slug, pill, narrow, timers) {
  let bar = null;
  const { doc, win, ui } = await runBundle(P[slug].html, pill, { narrow, width: narrow ? 390 : 1440, clock: { now: () => Date.now(), set: (f, ms) => timers.push(ms), clear() {} } });
  win.crypto = globalThis.crypto;
  const $ = (sel) => doc.querySelectorAll(sel);
  // Words a space apart, as the stand-in DOM above says them.
  const words = (n) => (n.nodeType === 3 ? n.data : n.childNodes.map(words).join(" "));
  const text = (id) => (id === "ac-top" ? ["ac-side", "ac-ccy", "ac-src", "ac-figs"] : [id]).map((x) => words(doc.getElementById(x))).join(" ").replace(/\s+/g, " ").trim();
  const [tabs] = ui.tabs;
  bar = {
    get tabs() { return tabs.opts.tabs; },
    onChange({ query, tab }) {
      const q = doc.getElementById("ac-q");
      q.value = query;
      q.dispatchEvent(new HEvent("input"));
      if (tab && tab !== tabs.active) tabs.pick(tab);
    },
  };
  return { doc, ui, $, text, raw: () => bar, bar: () => ({ tabs: JSON.parse(JSON.stringify(tabs.opts.tabs)) }) };
}

/**
 * Runs one View. `contract(slot, op, input, opts)` answers its contract calls (default: nothing bound); every call to
 * `pill` is kept in `calls`. `pick` answers `pill.select`, `menu` `pill.menu` (default its first option).
 */
async function runView(slug, { contract = () => ({ ok: false, code: "unavailable" }), pick = (o) => o.options[0].id, menu = null, narrow = false } = {}) {
  const calls = [], subs = {}, timers = [];
  let bar = null;
  const said = (name, v) => (...a) => { calls.push([name, ...a]); return Promise.resolve(typeof v === "function" ? v(...a) : v); };
  const pill = {
    ready: () => calls.push(["ready"]), toast: (t) => calls.push(["toast", t]),
    discuss: said("discuss", null), open: said("open", null), menu: said("menu", (items) => (menu ? menu(items) : items[0].id)), confirm: said("confirm", true), select: said("select", pick),
    clipboard: { write: said("clip", true) }, export: { csv: said("csv", true) },
    store: { get: said("store.get", null), set: said("store.set", true) },
    call: said("call", (tool, args) => ({ tool, read: true, answer: { rows: args.collection === "threads" ? [{ id: "thr_1", title: "November close" }] : [{ id: "out_1", title: "Close November books" }], next_cursor: null } })),
    contract: { call: (...a) => { calls.push(["contract", ...a]); return Promise.resolve(contract(...a)); }, subscribe: (slot, cb) => { calls.push(["subscribe", slot]); (subs[slot] ??= []).push(cb); return () => {}; } },
    ui: {
      timeline: (el, o) => { assert.ok(o.label && Array.isArray(o.events)); for (const e of o.events) assert.ok(e.id && e.title, "a timeline event has an id and a title"); },
    },
  };
  /* What the View handed out, as plain values of this realm (its arrays are the vm's). */
  const plain = (x) => JSON.parse(JSON.stringify(x));
  /* A slot's event, as the host sends one; the View's retries are recorded (`timers`), never left running. */
  const fire = async (slot) => { for (const cb of subs[slot] || []) cb({ seq: 1, kind: "invalidate" }); await settle(); };
  const kept = { fire, timers, settle, calls: new Proxy(calls, { get: (t, k) => (k === "filter" ? (f) => plain(t.filter(f)) : t[k]) }) };
  if (KIT[slug] === 3) { const v = await runKit3(slug, pill, narrow, timers); await settle(); return { ...kept, ...v }; }
  Object.assign(pill.ui, {
    filterBar: (el, o) => { bar = o; return { update(x) { Object.assign(bar, x); }, focus() {}, destroy() {} }; },
    splitPane: (el) => { if (narrow) el.setAttribute("data-stack", ""); return { show(w) { el.setAttribute("data-show", w); }, update() {}, focus() {}, destroy() {} }; },
  });
  const html = P[slug].html;
  const script = /<script>\n([\s\S]*?)<\/script>/.exec(html)[1];
  const doc = new Doc();
  const mk = (tag, id, cls, parent) => { const e = doc.createElement(tag); if (id) e.id = id; if (cls) e.className = cls; parent.append(e); return e; };
  const main = mk("main", "ac", "u-page ac", doc.body);
  mk("header", "ac-top", "ac-top", main);
  mk("div", "ac-note", "ac-note", main).setAttribute("hidden", "");
  if (html.includes('id="cp-weeks"')) mk("div", "cp-weeks", "cp-weeks", main);
  const split = mk("div", "ac-split", "ac-split", main);
  const list = mk("section", "ac-list", "u-split-list ac-list", split);
  mk("div", "ac-filter", null, mk("div", null, "ac-tool", list));
  mk("ul", "ac-rows", "ac-rows", list);
  mk("aside", "ac-insp", "u-split-detail ac-insp", split);
  const win = { document: doc, pill, innerWidth: narrow ? 390 : 1440, addEventListener() {}, setTimeout: (f, ms) => timers.push(ms), CSS: { escape: (v) => String(v) }, crypto: globalThis.crypto, Uint32Array, Date, Math, JSON, String, Number, Array, Promise, Object, RegExp, parseInt };
  win.window = win;
  vm.runInContext(script, vm.createContext(win), { filename: `${slug}/index.html` });
  await settle();
  const $ = (sel) => doc.querySelectorAll(sel);
  return { ...kept, doc, $, bar: () => plain(bar), raw: () => bar, text: (id) => doc.getElementById(id).textContent.replace(/\s+/g, " ") };
}

/** A brief as the bridge holds it (`bridge.ts` `case "discuss"`): it refuses, never cuts. */
const briefFits = (b) => {
  const M = DISCUSS_MOST, line = (v, n) => typeof v === "string" && v.trim().length >= 1 && v.length <= n && !/[\u0000-\u001f\u007f]/.test(v);
  const why = [];
  if (!line(b.title, M.title)) why.push("title");
  for (const k of ["subject", "kind", "prompt"]) if (b[k] !== undefined && !line(b[k], M[k])) why.push(k);
  for (const k of ["instruction", "context"]) if (b[k] !== undefined && !(typeof b[k] === "string" && b[k].trim() && b[k].length <= M[k])) why.push(k);
  if (b.facts !== undefined) {
    if (!Array.isArray(b.facts) || b.facts.length > M.facts) why.push(`${b.facts?.length} facts`);
    else b.facts.forEach((f, i) => { if (!(Array.isArray(f) && f.length === 2 && line(f[0], M.fact) && line(f[1], M.fact))) why.push(`fact ${i} ${JSON.stringify(f)}`); });
  }
  for (const k of Object.keys(b)) if (!["title", "subject", "kind", "facts", "instruction", "prompt", "context"].includes(k)) why.push(`key ${k}`);
  return why;
};

/** Every row of every tab, under every choice of the strip's switches: its inspector's Discuss pressed. */
async function discussEverything(slug) {
  const v = await runView(slug);
  // Its switches: a kit 3 View's are tabs of their own, pressed by their place.
  const segs = () => (KIT[slug] === 3 ? v.ui.tabs.slice(1).map((t) => ({ children: t.opts.tabs.map(({ id }) => ({ click: () => t.pick(id) })) })) : v.$(".ac-top .ac-seg"));
  const combos = [[]];
  for (let g = 0; g < segs().length; g++) for (const c of combos.splice(0)) for (let b = 0; b < segs()[g].children.length; b++) combos.push([...c, b]);
  let rows = 0;
  for (const combo of combos) {
    combo.forEach((b, g) => segs()[g].children[b].click());
    await v.settle();
    for (const t of v.bar().tabs.map((x) => x.id)) {
      v.raw().onChange({ query: "", tab: t });
      const keys = v.$("#ac-rows .ac-row[data-key]").map((r) => r.getAttribute("data-key"));
      for (const k of keys) {
        const r = v.$(`#ac-rows .ac-row[data-key="${k}"]`)[0];
        if (!r) continue;
        r.click(); rows++;
        const d = v.$("#ac-insp .ac-acts .u-btn.pri")[0];
        assert.ok(d, `${slug} ${k}: a Discuss action`);
        d.click();
      }
    }
  }
  await v.settle();
  return { briefs: v.calls.filter((c) => c[0] === "discuss").map((c) => c[1]), rows, v };
}

test("behaviour: every sample row's Discuss brief fits the bridge's DISCUSS_MOST, in every View", async () => {
  assert.deepEqual(DISCUSS_MOST, { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 });
  const least = { books: 40, reconcile: 16, close_board: 12, bills_invoices: 17, cash_planner: 40 };
  for (const slug of Object.keys(ROSTER)) {
    const { briefs, rows } = await discussEverything(slug);
    assert.ok(rows >= least[slug] && briefs.length >= rows, `${slug}: ${rows} rows, ${briefs.length} briefs`);
    for (const b of briefs) assert.deepEqual(briefFits(b), [], `${slug}: ${b.title}`);
    /* The app shows a brief's facts and instruction and drops its `context` (views/discuss.ts): none may carry one. */
    for (const b of briefs) assert.ok(!("context" in b), `${slug}: ${b.title} says nothing the member cannot see`);
  }
  const { briefs } = await discussEverything("books");
  const opening = briefs.find((b) => /^JE-1101/.test(b.title));
  const entry = P.books.sample.journal.find((j) => j.id === "JE-1101");
  const said = opening.facts.map((f) => f.join(" ")).join("\n") + "\n" + opening.instruction;
  assert.ok(entry.lines.length === 9 && opening.facts.length === 12, "the 9-line opening entry fills its 12 facts");
  for (const l of entry.lines) assert.match(said, new RegExp(`${l.account} `), `JE-1101: ${l.account} is in what the member reads`);
});

/** A ledger of `n` postings served 100 a page; a `list` over 100 is refused as the hub refuses it. */
const ledgerOf = (n, ccy = "USD", amount = (i) => (i % 2 ? "-" : "") + String(1000 + i)) =>
  Array.from({ length: n }, (_, i) => ({ id: `gl-${String(i).padStart(4, "0")}`, rev: "1", posted_on: `2026-11-${String((i % 28) + 1).padStart(2, "0")}`, account_ref: `acct-${i % 7}`, amount_minor: amount(i), currency: ccy }));
const pagedFrom = (bySlot, { endless = false } = {}) => (slot, op, input) => {
  if (op !== "list") return { ok: false, code: "unsupported" };
  if (input.limit > 100) return { ok: false, code: "invalid" };
  const rows = bySlot[slot];
  if (!rows) return { ok: false, code: "unavailable" };
  const at = input.cursor ? Number(input.cursor) : 0, page = rows.slice(at, at + input.limit);
  const next = endless || at + input.limit < rows.length ? String(at + input.limit) : null;
  return { ok: true, data: { items: endless && !page.length ? rows.slice(0, input.limit) : page, next }, rev: "g1" };
};

test("behaviour: Books reads a bound ledger past 100 rows, page by page, and claims nothing it cannot know", async () => {
  const v = await runView("books", { contract: pagedFrom({ ledger: ledgerOf(250) }) });
  const lists = v.calls.filter((c) => c[0] === "contract" && c[2] === "list");
  assert.deepEqual(lists.map((c) => [c[3].limit, c[3].cursor ?? null]), [[100, null], [100, "100"], [100, "200"]], "three pages of 100, each cursor followed");
  const journal = v.bar().tabs.find((t) => t.id === "journal");
  assert.equal(journal.count, 250, "every posting of every page");
  assert.deepEqual(v.bar().tabs.map((t) => t.id), ["trial", "accounts", "journal"], "no balance sheet or P&L from untyped accounts");
  const top = v.text("ac-top");
  assert.match(top, /Unmapped 7/);
  assert.doesNotMatch(top, /A − \(L \+ E\)|Halden|Nov 2026|Accrual|Partial/, "no sample entity, period or basis, no false balance check");
  assert.match(v.text("ac-note"), /Unmapped/);
  v.raw().onChange({ query: "", tab: "journal" });
  v.$("#ac-rows .ac-row[data-key]")[0].click();
  assert.doesNotMatch(v.text("ac-insp"), /Out of balance|Balanced/, "a ledger row is a posting, never an entry out of balance");
  const endless = await runView("books", { contract: pagedFrom({ ledger: ledgerOf(100) }, { endless: true }) });
  assert.equal(endless.calls.filter((c) => c[0] === "contract" && c[2] === "list").length, 20, "a page cap");
  assert.match(endless.text("ac-top"), /Partial/, "a capped read says so");
  assert.ok(v.calls.some((c) => c[0] === "subscribe" && c[1] === "ledger"), "it follows the slot");
});

test("behaviour: amounts keep their currency's ISO 4217 minor units", async () => {
  const jpy = await runView("books", { contract: pagedFrom({ ledger: ledgerOf(2, "JPY", (i) => (i ? "-1500" : "1500")) }) });
  assert.match(jpy.text("ac-top"), /Debits JPY 1,500(?![.\d])/);
  const kwd = await runView("books", { contract: pagedFrom({ ledger: ledgerOf(2, "KWD", (i) => (i ? "-1500" : "1500")) }) });
  assert.match(kwd.text("ac-top"), /Debits KWD 1\.500/);
});

/** Reconcile's one shelf: an account row, statement lines and a match row together, as both slots read it. */
const shelf = [
  { id: "acct", rev: "1", cells: { kind: "account", account: "op", label: "Operating", currency: "USD", statement: "Bank Dec", opening: "100.00" } },
  { id: "L1", rev: "3", cells: { kind: "statement", account: "op", date: "2026-12-02", description: "Rent", amount: "-40.00", ref: "R1" } },
  { id: "L2", rev: "2", cells: { kind: "statement", account: "op", date: "2026-12-03", description: "Sale", amount: "25.00", ref: "S1" } },
  { id: "m-L2", rev: "7", cells: { kind: "match", line: "L2", entries: "gl-b=25.00", by: "A. Rowe", at: "2026-12-03T10:00:00Z" } },
];
const books2 = [
  { id: "gl-a", rev: "1", posted_on: "2026-12-02", account_ref: "op", amount_minor: "-4000", currency: "USD" },
  { id: "gl-b", rev: "1", posted_on: "2026-12-03", account_ref: "op", amount_minor: "2500", currency: "USD" },
];

test("behaviour: Reconcile reads its shared shelf by kind and drafts into its own m-<line> rows, never a statement row", async () => {
  const writes = [];
  const contract = (slot, op, input, opts) => {
    if (op === "list") return pagedFrom({ statement: shelf, matches: shelf, ledger: books2 })(slot, op, input);
    writes.push({ slot, op, input, opts });
    return { ok: true, rev: String(Number(opts.expectedRev) + 1) };
  };
  const v = await runView("reconcile", { contract });
  assert.deepEqual(v.$("#ac-rows .ac-row[data-key]").map((r) => r.getAttribute("data-key")).sort(), ["L1", "L2"], "statement lines only: no account or match row as a line");
  assert.match(v.text("ac-top"), /Bound/);
  v.$('#ac-rows .ac-row[data-key="L1"]')[0].click();
  v.$("#ac-insp button").find((b) => b.textContent.trim() === "Allocate").click();
  await v.settle();
  assert.equal(writes.length, 1);
  assert.deepEqual([writes[0].slot, writes[0].op, writes[0].input.id, writes[0].input.cells.kind, writes[0].input.cells.line, writes[0].input.cells.entries, writes[0].opts.expectedRev], ["matches", "patch", "m-L1", "match", "L1", "gl-a=-40.00", "0"], "a new match row, made");
  assert.ok(writes[0].opts.key && writes[0].opts.key !== "m-L1", "a fresh key, never the row id");
  v.$('#ac-rows .ac-row[data-key="L2"]')[0].click();
  v.$("#ac-insp button").find((b) => b.textContent.trim() === "Clear").click();
  await v.settle();
  assert.deepEqual([writes[1].input.id, writes[1].opts.expectedRev, writes[1].input.cells.entries], ["m-L2", "7", null], "the existing match row, against its revision");
  assert.ok(writes.every((w) => !["L1", "L2", "acct"].includes(w.input.id)), "never a statement or account row");
});

test("behaviour: a conflict reloads and says so; an unknown outcome says it may have saved; neither claims success", async () => {
  for (const [code, said] of [["conflict", "Changed elsewhere · reloading"], ["unknown_outcome", "May have saved · reloading"]]) {
    const contract = (slot, op, input) => (op === "list" ? pagedFrom({ statement: shelf, matches: shelf, ledger: books2 })(slot, op, input) : { ok: false, code });
    const v = await runView("reconcile", { contract });
    const before = v.calls.filter((c) => c[0] === "contract" && c[2] === "list").length;
    v.$('#ac-rows .ac-row[data-key="L1"]')[0].click();
    v.$("#ac-insp button").find((b) => b.textContent.trim() === "Allocate").click();
    await v.settle();
    const toasts = v.calls.filter((c) => c[0] === "toast").map((c) => c[1]);
    assert.ok(toasts.includes(said), `${code}: ${JSON.stringify(toasts)}`);
    assert.ok(v.calls.filter((c) => c[0] === "contract" && c[2] === "list").length > before, `${code}: read again`);
    assert.match(v.text("ac-rows"), /Rent.*Unmatched/, `${code}: the line is not shown allocated`);
  }
});

test("behaviour: Close Board signs off as a new receipt row and keeps the earlier receipts", async () => {
  const board = [
    { id: "c1", rev: "1", cells: { kind: "cell", step: "S-1", step_title: "Bank reconciliation", entity: "US", workpaper: "Bank rec", rev: 3, state: "review", preparer: "M. Okafor", reviewer: "A. Rowe", period: "Dec 2026" } },
    { id: "c2", rev: "1", cells: { kind: "cell", step: "S-2", step_title: "Flux review", entity: "US", workpaper: "Flux", rev: 1, state: "review", depends: "S-1" } },
    { id: "s-old", rev: "1", cells: { kind: "signoff", step: "S-1", entity: "US", by: "A. Rowe", at: "2026-12-01T09:00:00Z", rev: 2 } },
  ];
  const writes = [];
  const contract = (slot, op, input, opts) => {
    if (op === "list") return pagedFrom({ steps: [], signoffs: board })(slot, op, input);
    writes.push({ slot, op, input, opts });
    return { ok: true, rev: "1" };
  };
  const v = await runView("close_board", { contract });
  assert.deepEqual(v.$("#ac-rows .ac-row[data-key]").map((r) => r.getAttribute("data-key")), ["S-1", "S-2"]);
  assert.match(v.text("ac-rows"), /Bank reconciliation.*Stale/, "a receipt older than the workpaper is stale");
  v.$('#ac-rows .ac-row[data-key="S-2"]')[0].click();
  v.$("#ac-insp .ac-acts button").find((b) => b.textContent.trim() === "Sign off").click();
  await v.settle();
  const confirm = v.calls.filter((c) => c[0] === "confirm").at(-1)[1];
  assert.match(confirm.body, /Not signed off yet: S-1/, "a prerequisite not signed off is said in the confirm");
  assert.equal(confirm.confirm, "Sign off anyway");
  v.$('#ac-rows .ac-row[data-key="S-1"]')[0].click();
  v.$("#ac-insp .ac-acts button").find((b) => b.textContent.trim() === "Sign off").click();
  await v.settle();
  assert.equal(writes.length, 2);
  for (const w of writes) {
    assert.equal(w.slot, "signoffs");
    assert.match(w.input.id, /^s-k/, "a fresh receipt id");
    assert.equal(w.input.cells.kind, "signoff");
    assert.equal(w.opts.expectedRev, "0", "made, never patched over an earlier receipt");
  }
  assert.equal(writes[1].input.cells.rev, 3);
  assert.match(v.text("ac-insp"), /Sign-off receipts 2/, "the earlier receipt stays beside the new one");
});

test("behaviour: a View with nothing bound stays on its sample and still follows its slots", async () => {
  for (const slug of Object.keys(ROSTER)) {
    const v = await runView(slug);
    assert.match(v.text("ac-top"), /Sample/, slug);
    for (const c of P[slug].manifest.contracts) assert.ok(v.calls.some((x) => x[0] === "subscribe" && x[1] === c.slot), `${slug}: follows ${c.slot}`);
    assert.ok(v.calls.filter((x) => x[0] === "contract" && x[2] === "list").every((x) => x[3].limit <= 100), `${slug}: never lists over 100`);
  }
});

test("behaviour: Bills & Invoices and Cash Planner round-trip their scalar cells, and draw no sample beside bound rows", async () => {
  const items = [
    { id: "i1", rev: "4", cells: { kind: "item", side: "invoice", party: "Fenwick Audio", currency: "EUR", gross: "1200.00", issued: "2026-10-01", due: "2026-10-31", paid: "400.00", paid_ref: "SEPA 1", disputed: "160.00", dispute_reason: "Billed twice", dispute_since: "2026-11-02" } },
    { id: "i2", rev: "1", cells: { kind: "item", side: "invoice", party: "Tessel Studio", currency: "EUR", gross: "300.00", issued: "2026-11-01", due: "2026-12-01" } },
    { id: "k1", rev: "1", cells: { kind: "control", side: "invoice", currency: "EUR", account: "ar-eur" } },
  ];
  const writes = [];
  const said = (slot, op, input, opts) => (op === "list" ? pagedFrom({ open_items: items, ledger: [{ id: "g1", rev: "1", posted_on: "2026-11-01", account_ref: "ar-eur", amount_minor: "120000", currency: "EUR" }] })(slot, op, input) : (writes.push({ slot, op, input, opts }), { ok: true, rev: "5" }));
  const b = await runView("bills_invoices", { contract: said, pick: (o) => o.options[1].id });
  assert.doesNotMatch(b.text("ac-rows"), /Quarry|Larkspur|Pellam/, "no sample item beside bound ones");
  assert.match(b.text("ac-rows"), /Fenwick Audio.*Disputed 160\.00/, "a dispute read back from its cells");
  assert.match(b.text("ac-note"), /Control differs by −100\.00 Ledger 1,200\.00 · Open list 1,100\.00/, "the control from the account the table names");
  b.$("#ac-note button")[0].click();
  assert.deepEqual(b.calls.filter((c) => c[0] === "discuss").at(-1)[1].facts[0], ["Ledger", "1,200.00 EUR · Bound ledger"], "the brief still says whose figure it is");
  b.$('#ac-rows .ac-row[data-key="i2"]')[0].click();
  b.$("#ac-insp .ac-acts button").find((x) => x.textContent.trim() === "Dispute").click();
  await b.settle();
  const w = writes.at(-1);
  assert.deepEqual([w.slot, w.op, w.input.id, w.opts.expectedRev, w.input.cells.disputed, w.input.cells.dispute_reason], ["open_items", "patch", "i2", "1", "300.00", "Delivery"]);
  assert.ok(Object.values(w.input.cells).every((c) => c === null || ["string", "number", "boolean"].includes(typeof c)), "one value a cell");

  const plan = [
    { id: "p", rev: "1", cells: { kind: "plan", start: "2027-01-04", weeks: 4, opening: "1000.00", reserve: "500.00", currency: "USD", account: "Operating", scenario_name: "Slip" } },
    { id: "f1", rev: "2", cells: { kind: "flow", name: "Deposit", dir: "in", amount: "800.00", date: "2027-01-05", basis: "estimate", scenario_week: 3 } },
    { id: "f2", rev: "1", cells: { kind: "flow", name: "Payroll", dir: "out", amount: "900.00", date: "2027-01-12", basis: "estimate" } },
  ];
  const cw = [];
  const c = await runView("cash_planner", { contract: (slot, op, input, opts) => (op === "list" ? pagedFrom({ plan })(slot, op, input) : (cw.push({ input, opts }), { ok: true, rev: "3" })), pick: (o) => o.options.at(-1).id });
  assert.equal(c.bar().tabs.find((t) => t.id === "moved").count, 1, "a scenario week read back from its cell");
  assert.match(c.text("ac-top"), /Bound.*Opening .*1,000\.00/);
  assert.doesNotMatch(c.text("ac-top"), /Halden|30,000\.00/, "no sample plan");
  c.raw().onChange({ query: "", tab: "est" });
  c.$('#ac-rows .ac-row[data-key="f:f2"]')[0].click();
  c.$("#ac-insp .ac-acts button").find((x) => x.textContent.trim() === "Move").click();
  await c.settle();
  assert.deepEqual([cw.at(-1).input.id, cw.at(-1).opts.expectedRev, cw.at(-1).input.cells.scenario_week], ["f2", "1", 4]);
});

test("behaviour: live stays live through a failed reload, with a bounded backoff, and keeps its last rows", async () => {
  let down = false;
  const rows = ledgerOf(250), served = pagedFrom({ ledger: rows });
  const v = await runView("books", { contract: (...a) => (down ? { ok: false, code: "unavailable" } : served(...a)) });
  assert.equal(v.bar().tabs.find((t) => t.id === "journal").count, 250);
  down = true;
  await v.fire("ledger");
  assert.equal(v.bar().tabs.find((t) => t.id === "journal").count, 250, "the last live rows kept");
  assert.match(v.text("ac-top"), /Ledger/, "still live, never back to the sample");
  assert.doesNotMatch(v.text("ac-top"), /Halden/);
  assert.deepEqual([...v.timers], [2000], "a retry after 2 s");
  await v.fire("ledger");
  assert.deepEqual([...v.timers], [2000, 4000], "then 4 s");
  down = false;
  await v.fire("ledger");
  assert.deepEqual([...v.timers], [2000, 4000], "an answer ends the backoff");
  const unbound = await runView("reconcile");
  await unbound.fire("statement");
  assert.deepEqual([...unbound.timers], [], "a slot never bound is not retried");
});

test("behaviour: a View goes live from its own slot, never from the project's shared rows alone", async () => {
  const tasks = [{ id: "w1", rev: "1", title: "Someone else's task", state: "open" }];
  const close = await runView("close_board", { contract: pagedFrom({ steps: tasks }) });
  assert.match(close.text("ac-top"), /Sample/, "shared work items alone leave Close Board on its sample");
  const ledger = ledgerOf(3);
  for (const [slug, slot] of [["reconcile", "statement"], ["bills_invoices", "open_items"], ["cash_planner", "plan"]]) {
    const v = await runView(slug, { contract: pagedFrom({ ledger }) });
    assert.match(v.text("ac-top"), /Sample/, `${slug}: a bound ledger alone never makes it live`);
    assert.doesNotMatch(v.text("ac-top"), KIT[slug] === 3 ? /Live/ : /Bound/, `${slug}: no live token beside sample rows (${slot} unbound)`);
  }
  const board = [
    { id: "c1", rev: "1", cells: { kind: "cell", step: "S-1", step_title: "Bank reconciliation", entity: "US", rev: 1, state: "open", task_id: "w2" } },
    { id: "c2", rev: "1", cells: { kind: "cell", step: "S-2", step_title: "Flux review", entity: "US", rev: 1, state: "open", task: "Someone else's task" } },
  ];
  const joined = await runView("close_board", { contract: pagedFrom({ steps: [...tasks, { id: "w2", rev: "1", title: "Bank rec US", state: "done" }], signoffs: board }) });
  assert.match(joined.text("ac-rows"), /Bank reconciliation.*Review/, "a task joins by the id its cell names");
  assert.match(joined.text("ac-rows"), /Flux review.*Open/, "never by a title that happens to match");
});

test("behaviour (4b): a sparse board, a JPY reconciliation, an unbound matches slot and a denied write", async () => {
  // N1: a bound board may leave out a step for an entity; the inspector never falls over it.
  const sparse = [
    { id: "a", rev: "1", cells: { kind: "cell", step: "S-1", step_title: "Bank reconciliation", entity: "US", rev: 1, state: "review" } },
    { id: "b", rev: "1", cells: { kind: "cell", step: "S-1", step_title: "Bank reconciliation", entity: "UK", rev: 1, state: "open" } },
    { id: "c", rev: "1", cells: { kind: "cell", step: "S-2", step_title: "VAT workpaper", entity: "UK", rev: 1, state: "review" } },
  ];
  for (const narrow of [false, true]) {
    const cb = await runView("close_board", { contract: pagedFrom({ signoffs: sparse }), narrow });
    cb.$('#ac-rows .ac-row[data-key="S-2"]')[0].click();
    assert.match(cb.text("ac-insp"), /VAT workpaper/, `sparse board, ${narrow ? "phone" : "desk"}: the step opens on the entity it has`);
    assert.match(cb.text("ac-insp"), /UK Review/);
    assert.ok(cb.$("#ac-insp .ac-ent button").find((b) => /^US/.test(b.textContent.trim())).hasAttribute("disabled"), "no cell, no switch to it");
    if (narrow) assert.equal(cb.doc.getElementById("ac-split").getAttribute("data-show"), "detail", "the phone detail opens");
  }
  // N2: a JPY account's saved match reads in yen, not in cents.
  const yen = [
    { id: "acct", rev: "1", cells: { kind: "account", account: "jp", label: "Tokyo", currency: "JPY", statement: "Bank", opening: "0" } },
    { id: "L1", rev: "1", cells: { kind: "statement", account: "jp", date: "2026-12-02", description: "Rent", amount: "-1500" } },
    { id: "m-L1", rev: "2", cells: { kind: "match", line: "L1", entries: "gl-a=-1500", by: "A. Rowe", at: "2026-12-03T10:00:00Z" } },
  ];
  const jp = await runView("reconcile", { contract: pagedFrom({ statement: yen, matches: yen, ledger: [{ id: "gl-a", rev: "1", posted_on: "2026-12-02", account_ref: "jp", amount_minor: "-1500", currency: "JPY" }] }) });
  assert.match(jp.text("ac-rows"), /Rent.*Matched.*−1,500(?![.\d])/, "matched in yen");
  assert.match(jp.text("ac-top"), /Cleared −1,500 .*Difference 0(?![.\d])/);
  // N3: statement bound, matches not: nothing to keep a draft in, so none is offered.
  const writes = [];
  const half = await runView("reconcile", { contract: (slot, op, input, opts) => (op === "list" ? pagedFrom({ statement: shelf.filter((r) => r.cells.kind !== "match"), ledger: books2 })(slot, op, input) : (writes.push(input), { ok: true, rev: "1" })) });
  assert.match(half.text("ac-top"), /Matches not bound/);
  half.$('#ac-rows .ac-row[data-key="L1"]')[0].click();
  for (const label of ["Allocate", "Exclude", "Clear"]) assert.ok(half.$("#ac-insp button").filter((b) => b.textContent.trim() === label).every((b) => b.hasAttribute("disabled")), `${label} is off`);
  await half.fire("statement");
  assert.equal(writes.length, 0, "nothing written");
  assert.ok(!half.calls.some((c) => c[0] === "store.set"), "nothing stashed where a reload would drop it");
  // A denied write: said so, nothing shown as done, no reload.
  const denied = await runView("reconcile", { contract: (slot, op, input) => (op === "list" ? pagedFrom({ statement: shelf, matches: shelf, ledger: books2 })(slot, op, input) : { ok: false, code: "denied" }) });
  const lists = denied.calls.filter((c) => c[0] === "contract" && c[2] === "list").length;
  denied.$('#ac-rows .ac-row[data-key="L1"]')[0].click();
  denied.$("#ac-insp button").find((b) => b.textContent.trim() === "Allocate").click();
  await denied.settle();
  assert.ok(denied.calls.some((c) => c[0] === "toast" && c[1] === "Not saved · denied"));
  assert.equal(denied.calls.filter((c) => c[0] === "contract" && c[2] === "list").length, lists, "a refusal is not a reason to reload");
  assert.match(denied.text("ac-rows"), /Rent.*Unmatched/);
});

test("behaviour (4b): a long line id keeps its match row within 64 characters", async () => {
  const long = "L-" + "x".repeat(70);
  const rows = [
    { id: "acct", rev: "1", cells: { kind: "account", account: "op", label: "Op", currency: "USD", statement: "Bank", opening: "0" } },
    { id: long, rev: "1", cells: { kind: "statement", account: "op", date: "2026-12-02", description: "Rent", amount: "-40.00" } },
  ];
  const writes = [];
  const v = await runView("reconcile", { contract: (slot, op, input, opts) => (op === "list" ? pagedFrom({ statement: rows, matches: rows, ledger: books2 })(slot, op, input) : (writes.push(input), { ok: true, rev: "1" })) });
  v.$("#ac-rows .ac-row[data-key]")[0].click();
  v.$("#ac-insp button").find((b) => b.textContent.trim() === "Allocate").click();
  await v.settle();
  assert.equal(writes.length, 1);
  assert.ok(writes[0].id.length <= 64 && writes[0].id.startsWith("m-"), writes[0].id);
  assert.equal(writes[0].cells.line, long, "the row names its line in full");
});

test("behaviour (polish): a picker's title and labels are clipped to the bridge's caps, never refused", async () => {
  const long = "Q".repeat(400);
  const v = await runView("bills_invoices", { contract: pagedFrom({ open_items: [{ id: `i-${long}`, rev: "1", cells: { kind: "item", side: "invoice", party: long, currency: "USD", gross: "10.00", issued: "2026-11-01", due: "2026-11-05" } }] }) });
  v.$("#ac-rows .ac-row[data-key]")[0].click();
  v.$("#ac-insp .ac-acts button").find((b) => b.textContent.trim() === "Dispute").click();
  await v.settle();
  const asked = v.calls.filter((c) => c[0] === "select").map((c) => c[1]);
  assert.equal(asked.length, 1);
  assert.ok(asked[0].title.length <= 120 && /…$/.test(asked[0].title), "the title clipped to 120");
  for (const o of asked[0].options) assert.ok(o.id && o.label.length <= 200, "each label within 200");
  for (const slug of Object.keys(ROSTER)) assert.match(P[slug].html, /pill\.select\(\{ title: clip\(title, 120\)/, `${slug}: the shared picker clips`);
});

test("craft: state is a word (no fill, outline or dot), figures stay in ink, the one strong action is Discuss", async () => {
  const shared = (slug) => /<style>([\s\S]*?)<\/style>/.exec(P[slug].html)[1];
  for (const slug of Object.keys(ROSTER)) {
    // The shared sheet has a test of its own (stock-views-kit3-shared.test.mjs): what the View adds is held here.
    const css = shared(slug).replace(/\/\*sheet:begin\*\/[\s\S]*\/\*sheet:end\*\//, "");
    const rules = [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim(), m[2]]);
    for (const [sel, body] of rules) {
      if (/\.ac-tok(?!.*::)/.test(sel)) assert.doesNotMatch(body, /background|border|padding/, `${slug}: ${sel} is plain type`);
      if (/--u-fault/.test(body)) assert.doesNotMatch(body, /background[^;]*--u-fault/, `${slug}: ${sel} never fills with the fault tone`);
      if (/\.(ac-(v|num|big|sum)|sk-(sum|figs|big)|u-num)\b/.test(sel)) assert.doesNotMatch(body, /--u-fault/, `${slug}: ${sel} is a figure, in ink`);
    }
    const v = await runView(slug);
    assert.equal(v.$("#ac-insp .u-btn.pri").filter((b) => b.closest(".ac-acts")).length, 1, `${slug}: one strong action`);
    for (const b of v.$("#ac-insp .ac-acts .u-btn")) assert.ok(/\b(pri|quiet)\b/.test(b.className), `${slug}: ${b.textContent.trim()} is quiet beside Discuss`);
  }
});

/** A `grid-template-columns` value's tracks: split outside brackets, `repeat(n, x)` written out. */
const tracks = (v) => {
  const out = [];
  let at = "", deep = 0;
  for (const ch of `${v} `) {
    if (ch === "(") deep++;
    if (ch === ")") deep--;
    if (/\s/.test(ch) && !deep) { if (at) out.push(at); at = ""; } else at += ch;
  }
  return out.flatMap((t) => { const m = /^repeat\((\d+),\s*(.+)\)$/.exec(t); return m ? Array(Number(m[1])).fill(m[2]) : [t]; });
};

/** A kit 3 ledger's own columns: an icon, the name, then `--sk-cols`, said again at a phone's width. */
async function fillsItsColumns(slug, contract) {
  const css = /<style>([\s\S]*?)<\/style>/.exec(P[slug].html)[1];
  const cols = [...css.matchAll(/--sk-cols: ([^;}]+)[;}]/g)].map((m) => 2 + tracks(m[1].trim()).length);
  assert.equal(cols.length, 3, "a desk's columns, a phone's and a small one's");
  for (const [mode, opts] of [["sample", {}], ["bound", { contract }]]) {
    const v = await runView(slug, opts);
    assert.match(v.text("ac-top"), mode === "sample" ? /Sample/ : /Live/, `${slug}: ${mode}`);
    let rows = 0;
    for (const tab of v.bar().tabs.map((t) => t.id)) {
      v.raw().onChange({ query: "", tab });
      for (const line of [...v.$("#ac-cols"), ...v.$(".sk-row")].filter((l) => !l.hidden)) {
        rows++;
        for (const [screen, want, hidden] of [["desk", cols[0], "sk-slim"], ["phone", cols[1], "sk-wide"], ["small phone", cols[2], "sk-wide"]]) {
          const cells = line.children.filter((c) => !c.classList.contains(hidden)).length;
          assert.equal(cells, want, `${slug} ${mode} ${tab} ${screen}: "${line.textContent.slice(0, 40)}" has ${cells} cells for ${want} columns`);
        }
      }
    }
    assert.ok(rows > 2, `${slug} ${mode}: ${rows} rows measured`);
  }
}

test("layout: every row, head, line and total fills its grid's columns, in every tab, on the sample and bound, on a desk and a phone", async () => {
  assert.deepEqual(tracks("2.6em minmax(0, 1fr) repeat(2, 5em) minmax(7.6em, max-content)"), ["2.6em", "minmax(0, 1fr)", "5em", "5em", "minmax(7.6em, max-content)"]);
  const cell = (id, cells) => ({ id, rev: "1", cells });
  const bound = {
    books: { ledger: ledgerOf(9) },
    reconcile: { statement: shelf, matches: shelf, ledger: books2 },
    close_board: { steps: [], signoffs: [cell("c1", { kind: "cell", step: "S-1", step_title: "Bank reconciliation", entity: "US", rev: 1, state: "review" }), cell("c2", { kind: "cell", step: "S-2", step_title: "Flux review", entity: "UK", rev: 1, state: "open", depends: "S-1" })] },
    bills_invoices: { open_items: [cell("i1", { kind: "item", side: "invoice", party: "Fenwick Audio", currency: "EUR", gross: "1200.00", paid: "400.00", disputed: "160.00", issued: "2026-10-01", due: "2026-10-31" }), cell("i2", { kind: "item", side: "invoice", party: "Tessel Studio", currency: "EUR", gross: "300.00", paid: "300.00", issued: "2026-11-01", due: "2026-12-01" })] },
    cash_planner: { plan: [cell("p", { kind: "plan", start: "2027-01-04", weeks: 4, opening: "1000.00", reserve: "500.00", currency: "USD", scenario_name: "Slip" }), cell("f1", { kind: "flow", name: "Deposit", dir: "in", amount: "800.00", date: "2027-01-05", basis: "estimate", scenario_week: 3 }), cell("f2", { kind: "flow", name: "Payroll", dir: "out", amount: "900.00", date: "2027-01-12", basis: "estimate" })] },
  };
  for (const slug of Object.keys(ROSTER)) {
    if (KIT[slug] === 3) { await fillsItsColumns(slug, pagedFrom(bound[slug])); continue; }
    for (const [mode, opts] of [["sample", {}], ["bound", { contract: pagedFrom(bound[slug]) }]]) {
      const v = await runView(slug, opts);
      assert.match(v.text("ac-top"), mode === "sample" ? /Sample/ : /Bound|Ledger/, `${slug}: ${mode}`);
      const list = v.$("#ac-rows")[0];
      let rows = 0;
      for (const tab of v.bar().tabs.map((t) => t.id)) {
        v.raw().onChange({ query: "", tab });
        for (const li of list.children.filter((c) => /\bac-(row|head|line|tot)\b/.test(c.className))) {
          rows++;
          for (const [screen, cols, seen] of [["desk", "--ac-cols", () => true], ["phone", "--ac-cols-n", (c) => !c.hasAttribute("data-wide")]]) {
            const wide = (c) => (c.classList.contains("ac-span2") && !(screen === "phone" && c.hasAttribute("data-mid")) ? 2 : 1);
            const cells = li.children.filter((c) => !c.classList.contains("ac-chev") && seen(c)).reduce((n, c) => n + wide(c), 0);
            const want = tracks(list.style.props[cols]).length;
            assert.equal(cells, want, `${slug} ${mode} ${tab} ${screen}: ${li.className} "${li.textContent.slice(0, 40)}" has ${cells} cells for ${want} columns`);
          }
        }
      }
      assert.ok(rows > 2, `${slug} ${mode}: ${rows} rows measured`);
    }
  }
});

/* ---- Bills & Invoices on kit 3: a ledger ---- */

test("Bills & Invoices, kit 3: Terms says nothing the detail already said: no age, no currency, and a proof only when it is there", async () => {
  const v = await runView("bills_invoices");
  const terms = (id) => {
    v.$(`#ac-rows .ac-row[data-key="${id}"]`)[0].click();
    return v.$("#ac-body .u-isec").find((s) => s.getAttribute("aria-label") === "Terms").querySelectorAll("dt").map((d) => d.textContent);
  };
  assert.deepEqual(terms("INV-2033"), ["Issued", "Due", "Bucket", "Next follow-up", "Reference"]);
  assert.match(v.text("ac-body"), /Missing proof/, "a callout says that one");
  assert.deepEqual(terms("INV-2040"), ["Issued", "Due", "Bucket", "Next follow-up", "Proof", "Reference"]);
});

test("Bills & Invoices, kit 3: a long amount widens its column by the type's own size, and the ageing goes to two columns", async () => {
  const item = (gross) => ({ open_items: [{ id: "i1", rev: "1", cells: { kind: "item", side: "invoice", party: "Fenwick Audio", currency: "USD", gross, issued: "2026-10-01", due: "2026-10-31" } }] });
  for (const [gross, factor, wide] of [["999999.00", "6.10", false], ["1234567.00", "7.32", true]]) {
    const v = await runView("bills_invoices", { contract: pagedFrom(item(gross)) });
    assert.equal(v.doc.getElementById("ac").style.props["--ac-fig"], `max(96px, calc(var(--u-fs) * ${factor}))`);
    assert.equal(v.doc.getElementById("ac-figs").hasAttribute("data-wide"), wide, gross);
  }
});

test("Bills & Invoices, kit 3: on one pane the first row is Tab's until one is opened, and Enter opens the row it is on", async () => {
  const v = await runView("bills_invoices", { narrow: true });
  const stops = () => v.$("#ac-rows .ac-row").filter((r) => r.tabIndex === 0).map((r) => r.getAttribute("data-key"));
  assert.deepEqual([stops(), v.$('#ac-rows [aria-selected="true"]').length], [["INV-2033"], 0]);
  const first = v.$("#ac-rows .ac-row")[0];
  first.focus();
  first.dispatchEvent(new HEvent("keydown", { key: "ArrowDown" }));
  assert.deepEqual([stops(), v.ui.splitPanes[0].shown], [["INV-2039"], "list"], "the arrows walk on from it, and open nothing");
  v.$("#ac-rows .ac-row")[1].dispatchEvent(new HEvent("keydown", { key: "Enter" }));
  assert.deepEqual([v.ui.splitPanes[0].shown, v.doc.getElementById("ac-title").textContent], ["detail", "Fenwick Audio"]);
});

test("Bills & Invoices, kit 3: an item gone from its source while it is open on one pane goes back to the list, never a name over nothing", async () => {
  const item = (id, party) => ({ id, rev: "1", cells: { kind: "item", side: "invoice", party, currency: "USD", gross: "10.00", issued: "2026-10-01", due: "2026-10-31" } });
  const slots = { open_items: [item("i1", "Fenwick Audio"), item("i2", "Tessel Studio")] };
  const v = await runView("bills_invoices", { contract: (...a) => pagedFrom(slots)(...a), narrow: true });
  v.$('#ac-rows .ac-row[data-key="i2"]')[0].click();
  v.doc.getElementById("ac-back").focus();
  assert.deepEqual([v.ui.splitPanes[0].shown, v.doc.getElementById("ac-title").textContent], ["detail", "Tessel Studio"]);
  slots.open_items = [item("i1", "Fenwick Audio")];
  await v.fire("open_items");
  assert.deepEqual([v.ui.splitPanes[0].shown, v.doc.getElementById("ac-title").textContent, v.doc.getElementById("ac-foot").hidden, v.doc.getElementById("ac-more").hidden], ["list", "Pick a row", true, true]);
  assert.equal(v.doc.activeElement?.getAttribute("data-key"), "i1", "the keyboard was in the detail: it is on the list");
  // One only left out by a tab is still there to read.
  v.$('#ac-rows .ac-row[data-key="i1"]')[0].click();
  v.raw().onChange({ query: "", tab: "settled" });
  assert.deepEqual([v.ui.splitPanes[0].shown, v.doc.getElementById("ac-title").textContent], ["detail", "Fenwick Audio"]);
});

test("Bills & Invoices, kit 3: the ageing in figures, a zero quiet; each row its icon, its need in its tone, its figure in ink", async () => {
  const v = await runView("bills_invoices");
  assert.deepEqual(v.$("#ac-figs dt").map((d, i) => [d.textContent, v.$("#ac-figs dd")[i].textContent, v.$("#ac-figs dd")[i].hasAttribute("data-zero")]), [
    ["Open", "26,300.00", false], ["Current", "17,300.00", false], ["1–30", "5,250.00", false], ["31–60", "3,750.00", false], ["61–90", "0.00", true], ["90+", "0.00", true],
  ]);
  const rows = () => v.$("#ac-rows .sk-row").map((r) => { const i = r.querySelector("pill-icon"); return [r.getAttribute("data-key"), i.getAttribute("name"), i.getAttribute("data-tone"), i.getAttribute("label"), r.querySelector(".u-num").textContent]; });
  assert.deepEqual(rows(), [
    ["INV-2033", "alert-circle", "fault", "No proof", "3,750.00"], ["INV-2039", "alert-triangle", "warn", "Disputed", "800.00"], ["INV-2040", "clock", "warn", "Overdue", "4,450.00"],
    ["INV-2041", "clock", "muted", "Not due", "12,500.00"], ["INV-2042", "clock", "muted", "Not due", "4,800.00"],
  ]);
  assert.ok(v.$(".u-num").every((n) => !n.hasAttribute("data-tone")), "no hue on a figure");
  // A disputed sum: the word has the tone, its figure none, in its own column and under the figure on a phone.
  const said = v.$('#ac-rows .ac-row[data-key="INV-2039"] .sk-w').filter((w) => /Disputed/.test(w.textContent));
  assert.deepEqual(said.map((w) => [w.textContent, w.hasAttribute("data-tone"), w.querySelectorAll("[data-tone]").map((t) => [t.textContent, t.getAttribute("data-tone")])]), Array(2).fill(["Disputed 160.00", false, [["Disputed", "warn"]]]));
  assert.match(v.text("ac-sum"), /^Total open USD 26,300\.00$/);
  assert.match(v.$("#ac-body .sk-lead")[0].textContent, /^INV-2033 · Invoice · 46 days late · Halden & Rowe Inc$/, "whose books, out of the header");
  // The same need stands under the figure on a phone.
  assert.deepEqual(v.$("#ac-rows .sk-row")[0].querySelectorAll(".sk-w").filter((w) => w.textContent === "No proof").map((w) => w.classList.contains("sk-slim")), [false, true]);
  // The bills in USD differ from the ledger by the one duplicate, which Review opens.
  assert.equal(v.doc.getElementById("ac-note").hidden, true);
  v.ui.tabs[1].pick("bill");
  assert.match(v.text("ac-note"), /^Control differs by \+1,640\.00 Ledger 6,400\.00 · Open list 8,040\.00 · Books Nov 2026$/);
  v.$("#ac-note button")[0].click();
  assert.match(v.text("ac-insp"), /Northgate Print.*Possible duplicate.*B-3309/);
});

test("Bills & Invoices, kit 3: a follow-up is chosen under its button, the one set checked; a settled item takes none", async () => {
  const v = await runView("bills_invoices", { menu: () => "7" });
  const act = (label) => v.$("#ac-acts button").find((b) => b.textContent.trim() === label);
  act("Follow-up").click();
  await v.settle();
  const [menu] = v.ui.menus;
  assert.equal(menu.anchor, act("Follow-up"));
  assert.deepEqual(menu.items.map((i) => (i === "-" ? i : [i.label, i.hint ?? null, i.checked])), [["In 3 days", "Dec 3", false], ["In 7 days", "Dec 7", false], ["In 14 days", "Dec 14", false], "-", ["No follow-up", null, false]]);
  assert.ok(v.calls.filter((c) => c[0] === "toast").some((c) => c[1] === "INV-2033 · follow up Dec 7"));
  assert.match(v.text("ac-body"), /Next follow-up 2026-12-07/);
  v.raw().onChange({ query: "", tab: "settled" });
  assert.deepEqual(["Discuss", "Follow-up", "Dispute"].map((l) => !!act(l).disabled), [false, true, true]);
});

test("Bills & Invoices, kit 3: it opens on the member's tab, and Balance and Activity may be left out, Terms never", async () => {
  const { html } = P.bills_invoices;
  const pill = { ready() {}, toast() {}, store: { get: async () => null, set: async () => null } };
  const { doc, ui } = await runBundle(html.replace('{"v":1,', '{"v":1,"values":{"start":"disputed","sections":[]},'), pill);
  assert.equal(ui.tabs[0].active, "disputed");
  assert.deepEqual(doc.querySelectorAll("#ac-rows .sk-row").map((r) => r.getAttribute("data-key")), ["INV-2039"]);
  assert.deepEqual(doc.querySelectorAll("#ac-body .u-isec-t").map((t) => t.textContent), ["Terms"]);
  assert.ok(doc.querySelector("#ac-body .sk-call"), "what waits on a decision is no section");
});
