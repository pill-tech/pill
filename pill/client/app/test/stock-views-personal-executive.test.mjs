// Built-In Views, niche 16 `personal_executive` (Home only, `itm_01MACW1GEB96XWSEREA350GCK6`; wiki `niches/views-pass3-group-d`,
// `niches/personal-executive`): Renewals, Trips, Spending & Cash Flow and Reading & Bookmarks, each a stock View package
// under `pill/crates/hub/stock_views/personal_executive/<slug>/` (manifest.json, index.html, sample.json).
//
// Held here: each manifest is the closed Step 0 schema, on Home with the member's own store as its fallback (never a
// project's), its contracts from the frozen catalog and its icon one of the View icons; each bundle passes the kit's
// publish lint clean and carries an exact copy of its sample.json; every sample row is the shape its contract keeps;
// the samples hold the cases each View exists for (a connection short of its buffer, a category swing, a trial inside its
// notice window, a link saved twice); and each bundle, run against a stand-in page and bridge, draws its list and
// inspector, says ready once, opens a discussion with a brief the bridge takes, and writes through its contract when
// connected.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../../..");
const NICHE = join(REPO, "crates/hub/stock_views/personal_executive");
const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

/** What the hub itself holds a View to, read from its source: the icons and the frozen contract catalog. */
const RUST_ICONS = (() => {
  const src = readFileSync(join(REPO, "crates/proto/src/sidebar_page.rs"), "utf8");
  const body = /pub const SIDEBAR_PAGE_ICONS: &\[&str\] = &\[([\s\S]*?)\];/.exec(src)[1];
  return [...body.matchAll(/"([a-z-]+)"/g)].map((m) => m[1]);
})();
const CATALOG = (() => {
  const src = readFileSync(join(REPO, "crates/proto/src/view_contracts.rs"), "utf8");
  const body = /pub static STARTER_CONTRACTS: &\[ContractSpec\] = &\[([\s\S]*?)\n\];/.exec(src)[1];
  return [...body.matchAll(/contract: "([a-z.]+@\d+)"/g)].map((m) => m[1]);
})();

const OF = { renewals: "renewals", trips: "trips", spending_cash_flow: "spending", reading_bookmarks: "reading" };
const VIEWS = {
  renewals: { title: "Renewals", contracts: [["renewals", "storage.table@1"], ["prefs", "storage.kv@1"]] },
  trips: { title: "Trips", contracts: [["legs", "storage.table@1"]] },
  spending_cash_flow: { title: "Spending & Cash Flow", contracts: [["ledger", "accounting.ledger@1"], ["entries", "storage.table@1"]] },
  reading_bookmarks: { title: "Reading & Bookmarks", contracts: [["queue", "storage.table@1"], ["progress", "storage.kv@1"]] },
};
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
const SNAKE = /^[a-z][a-z0-9_]{0,31}$/;
const ROW_ID = /^[A-Za-z0-9_-]{1,64}$/;
const read = (slug, file) => readFileSync(join(NICHE, slug, file), "utf8");
const manifest = (slug) => JSON.parse(read(slug, "manifest.json"));
const sample = (slug) => JSON.parse(read(slug, "sample.json"));
const html = (slug) => read(slug, "index.html");
const embedded = (h) => {
  const m = /\/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\//.exec(h);
  assert.ok(m, "the sample sits between its markers");
  return JSON.parse(m[1]);
};
const scriptOf = (h) => {
  const all = [...h.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  assert.equal(all.length, 1, "one inline script");
  return all[0][1];
};

test("the niche ships exactly its four Views, each a manifest, a bundle and its sample", () => {
  assert.deepEqual(readdirSync(NICHE).sort(), Object.keys(VIEWS).sort());
  for (const slug of Object.keys(VIEWS)) assert.deepEqual(readdirSync(join(NICHE, slug)).sort(), ["index.html", "manifest.json", "sample.json"], slug);
});

test("manifests: the closed schema, on Home with the member's own store, frozen contracts and a View icon", () => {
  assert.ok(CATALOG.length === 8 && CATALOG.includes("storage.table@1"), `the catalog read from source: ${CATALOG}`);
  for (const [slug, want] of Object.entries(VIEWS)) {
    const m = manifest(slug);
    assert.deepEqual(Object.keys(m).sort(), [...KEYS].sort(), `${slug}: exactly the schema's keys`);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, `personal_executive.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.equal(m.template_version, "1.0.0");
    assert.equal(m.niche, "personal_executive");
    assert.equal(m.title, want.title);
    assert.ok(ICON_NAMES.includes(m.icon) && RUST_ICONS.includes(m.icon), `${slug}: ${m.icon} is a View icon on both sides`);
    assert.equal(m.scope, "home", `${slug}: Home only`);
    assert.ok(["wide", "reading", "full"].includes(m.layout));
    assert.match(m.workflow_id, /^personal_executive\.[a-z][a-z0-9_]*$/);
    assert.ok(typeof m.summary === "string" && m.summary.length >= 40 && m.summary.length <= 160 && !/\n/.test(m.summary), `${slug}: the summary is one line of at most 160 characters`);
    assert.deepEqual(m.contracts.map((c) => [c.slot, c.contract]), want.contracts, `${slug}: its slots`);
    assert.equal(m.contracts[0].optional, false, `${slug}: its first slot is required`);
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), ["contract", "fallback", "mode", "optional", "slot"]);
      assert.match(c.slot, SNAKE);
      assert.ok(CATALOG.includes(c.contract), `${slug}.${c.slot}: ${c.contract} is in the frozen catalog`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "member_store", `${slug}.${c.slot}: a Home View falls back to the member's own store`);
    }
    assert.equal(new Set(m.contracts.map((c) => c.slot)).size, m.contracts.length, "slots are unique");
    assert.doesNotMatch(read(slug, "manifest.json") + html(slug), /project_store/, `${slug}: no project store anywhere`);
  }
});

test("bundles: the kit's publish lint passes clean, one script, and the View speaks Pill's bridge", () => {
  for (const slug of Object.keys(VIEWS)) {
    const h = html(slug);
    assert.deepEqual(lintPage(h), [], `${slug}: ${JSON.stringify(lintPage(h))}`);
    assert.ok(h.startsWith('<main class="u-page pe"'), `${slug}: one main page`);
    const s = scriptOf(h);
    for (const call of ["pill.ready(", "pill.discuss(", "pill.contract.call(", "pill.store.get(", "pill.ui.filterBar(", "pill.ui.splitPane(", "pill.ui.timeline("]) assert.ok(s.includes(call), `${slug}: ${call}`);
    assert.doesNotMatch(h, /<h1\b|navigator\.clipboard|https?:|\/\/[a-z]/i, slug);
    assert.doesNotMatch(h, /\b(spg|del|thr|prj|ask|nod|out|itm|rol)_[0-9A-HJKMNP-TV-Z]{20,}\b/, `${slug}: no raw Pill ids`);
    assert.ok(Buffer.byteLength(h) < 128 * 1024, `${slug}: ${Buffer.byteLength(h)} bytes`);
  }
});

test("samples: the bundle's embedded copy is sample.json, and every row is the shape its contract keeps", () => {
  for (const [slug, want] of Object.entries(VIEWS)) {
    const s = sample(slug);
    assert.deepEqual(embedded(html(slug)), s, `${slug}: the bundle carries sample.json exactly`);
    assert.ok(Buffer.byteLength(read(slug, "sample.json")) < 1024 * 1024);
    assert.match(s.as_of, /^\d{4}-\d{2}-\d{2}/);
    assert.deepEqual(Object.keys(s.slots).sort(), want.contracts.map((c) => c[0]).sort(), `${slug}: a sample per slot`);
    for (const [slot, contract] of want.contracts) {
      const items = s.slots[slot].items;
      assert.ok(Array.isArray(items) && items.length > 0 && items.length <= 100, `${slug}.${slot}: one page of rows`);
      assert.equal(new Set(items.map((i) => i.id)).size, items.length, `${slug}.${slot}: ids unique`);
      for (const it of items) {
        const at = `${slug}.${slot}.${it.id}`;
        assert.match(it.id, ROW_ID, at);
        assert.equal(typeof it.rev, "string", at);
        if (contract === "storage.table@1") {
          assert.deepEqual(Object.keys(it).sort(), ["cells", "id", "rev"], at);
          assert.equal(it.cells.of, OF[slug], `${at}: a shared Kept-in-Pill table row says which View it is for`);
          assert.ok(Object.keys(it.cells).length <= 64, at);
          for (const [k, v] of Object.entries(it.cells)) {
            assert.match(k, SNAKE, `${at}.${k}`);
            assert.ok(v === null || ["boolean", "number"].includes(typeof v) || (typeof v === "string" && v.length <= 4096), `${at}.${k}`);
          }
        } else if (contract === "storage.kv@1") {
          assert.deepEqual(Object.keys(it).sort(), ["id", "key", "rev", "value"], at);
          assert.ok(typeof it.key === "string" && it.key.length >= 1 && it.key.length <= 128 && it.key.startsWith(`${OF[slug]}.`), `${at}: its key carries the View's prefix`);
          assert.ok(JSON.stringify(it.value).length <= 64 * 1024, at);
        } else if (contract === "accounting.ledger@1") {
          assert.deepEqual(Object.keys(it).sort(), ["account_ref", "amount_minor", "currency", "id", "posted_on", "rev"], at);
          assert.match(it.posted_on, /^\d{4}-\d{2}-\d{2}$/, at);
          assert.match(it.account_ref, /^[A-Za-z0-9._:/-]{1,256}$/, at);
          assert.match(it.amount_minor, /^-?(0|[1-9]\d{0,17})$/, at);
          assert.match(it.currency, /^[A-Z]{3}$/, at);
        } else assert.fail(`${at}: no shape for ${contract}`);
      }
    }
    // Private Home data, even made up: no addresses, card numbers or web links.
    const text = read(slug, "sample.json");
    assert.doesNotMatch(text, /@[a-z0-9-]+\.[a-z]|\b\d{12,19}\b|https?:|\/\//i, `${slug}: nothing personal-looking`);
  }
});

test("samples hold the cases each View exists for", () => {
  // Trips: booked 14:05, estimated 14:40, train 15:00, buffer 30: 55 min booked, 20 now, 10 short.
  const legs = Object.fromEntries(sample("trips").slots.legs.items.map((i) => [i.id, i.cells]));
  const min = (a, b) => (Date.parse(b) - Date.parse(a)) / 6e4;
  const a = legs.l1, b = legs[a.connects_to];
  assert.equal(min(a.arr_sched, b.dep_sched), 55);
  assert.equal(min(a.arr_est, b.dep_sched), 20);
  assert.equal(a.buffer_min - min(a.arr_est, b.dep_sched), 10);
  assert.ok(Object.values(legs).some((l) => l.duplicate_of), "a duplicate import");
  assert.ok(Object.values(legs).some((l) => l.state === "corrected"), "a hand correction");
  assert.ok(Object.values(legs).some((l) => /-05:00$/.test(l.dep_sched) && /\+00:00$/.test(l.arr_sched)), "an overnight zone crossing home");
  assert.ok(Object.values(legs).some((l) => /\+04:00$/.test(l.dep_sched) && /-05:00$/.test(l.arr_sched) && l.dep_sched.slice(0, 10) !== l.arr_sched.slice(0, 10)), "an overnight crossing from +04:00 to -05:00");
  // Spending: Dining EUR 271.60 in November, 486.20 in December; a transfer pair, a duplicate, pending rows, a short account.
  const s = sample("spending_cash_flow").slots;
  const ent = Object.fromEntries(s.entries.items.map((i) => [i.id, i.cells]));
  const dining = (m) => -s.ledger.items.filter((p) => p.posted_on.startsWith(m) && ent[`e_${p.id}`]?.category === "Dining").reduce((t, p) => t + Number(p.amount_minor), 0);
  assert.equal(dining("2026-11"), 27160);
  assert.equal(dining("2026-12"), 48620);
  assert.ok(Object.values(ent).some((e) => e.transfer_of && !e.transfer_state), "an unconfirmed transfer pair");
  assert.ok(Object.values(ent).some((e) => e.duplicate_of), "a duplicate import");
  assert.equal(Object.values(ent).filter((e) => e.kind === "pending").length, 2);
  assert.deepEqual([...new Set(s.ledger.items.map((p) => p.currency))].sort(), ["EUR", "USD"]);
  assert.ok(Object.values(ent).some((e) => e.kind === "account" && e.covered_to < "2026-12-19"), "an account short of the month");
  // Renewals: a trial inside its notice window, unconfirmed charges, more than one currency, an ID expiry with no number.
  const r = sample("renewals").slots.renewals.items.map((i) => i.cells);
  assert.ok(r.some((x) => x.kind === "trial" && x.notice_by >= "2026-12-21" && x.notice_by <= "2026-12-28"));
  assert.equal(r.filter((x) => !x.confirmed).length, 2);
  assert.deepEqual([...new Set(r.map((x) => x.currency).filter(Boolean))].sort(), ["EUR", "USD"]);
  assert.ok(r.some((x) => x.kind === "document" && x.amount_minor === null && !/\d{5,}/.test(JSON.stringify(x))));
  // Reading: one link saved twice, each copy with its own place and highlights.
  const q = sample("reading_bookmarks").slots;
  const twin = q.queue.items.find((i) => i.cells.duplicate_of);
  const orig = q.queue.items.find((i) => i.id === twin.cells.duplicate_of);
  assert.equal(twin.cells.ref, orig.cells.ref);
  assert.notEqual(twin.cells.state, orig.cells.state);
  const hl = (id) => q.progress.items.find((x) => x.key === `reading.highlights:${id}`)?.value ?? [];
  assert.ok(hl(twin.id).length && hl(orig.id).length && hl(twin.id)[0].text !== hl(orig.id)[0].text);
});

// ------------------------------------------------------------------ the bundles, run

/** A page as small as these bundles need: elements, text, attributes, listeners, form fields and a few selectors. */
class N {
  constructor(tag) { this.tagName = tag; this.childNodes = []; this.parentNode = null; this.attrs = {}; this.className = ""; this.on = {}; this.text = ""; this.tabIndex = -1; this.type = ""; this.value = ""; this.hidden = false; }
  get children() { return this.childNodes.filter((c) => c instanceof N && c.tagName !== "#text"); }
  get firstChild() { return this.childNodes[0] ?? null; }
  get lastChild() { return this.childNodes[this.childNodes.length - 1] ?? null; }
  get previousElementSibling() { const sib = this.parentNode ? this.parentNode.children : []; const i = sib.indexOf(this); return i > 0 ? sib[i - 1] : null; }
  get classList() { const me = this; return { contains: (c) => me.className.split(/\s+/).includes(c) }; }
  get textContent() { return this.tagName === "#text" ? this.text : this.childNodes.map((c) => c.textContent).join(""); }
  set textContent(v) { if (this.tagName === "#text") this.text = String(v); else { this.childNodes = []; if (v !== "" && v !== null && v !== undefined) this.append(String(v)); } }
  append(...xs) { for (const x of xs) { const n = typeof x === "string" ? T(x) : x; n.parentNode = this; this.childNodes.push(n); } }
  insertBefore(n, ref) { n.parentNode = this; const i = this.childNodes.indexOf(ref); this.childNodes.splice(i < 0 ? this.childNodes.length : i, 0, n); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  removeAttribute(k) { delete this.attrs[k]; }
  addEventListener(t, f) { (this.on[t] ??= []).push(f); }
  fire(t, e = {}) { for (const f of this.on[t] ?? []) f({ target: this, preventDefault() {}, stopPropagation() {}, ...e }); }
  focus() {}
  scrollTo() {}
  scrollIntoView() {}
  closest() { return null; }
  getBoundingClientRect() { return { top: 0, bottom: 0, left: 0, right: 0, width: 0, height: 0 }; }
  get all() { return this.children.flatMap((c) => [c, ...c.all]); }
  matches(sel) {
    return sel.split(",").some((one) => {
      one = one.trim();
      if (/^[a-z]+$/.test(one)) return this.tagName === one;
      const m = /^\.([\w-]+)(?:\.([\w-]+))?(?:\[([\w-]+)="([^"]*)"\])?$/.exec(one);
      if (!m) throw new Error(`stand-in page: no selector ${one}`);
      const cls = this.className.split(/\s+/);
      return cls.includes(m[1]) && (!m[2] || cls.includes(m[2])) && (!m[3] || this.getAttribute(m[3]) === m[4]);
    });
  }
  querySelectorAll(sel) { return this.all.filter((e) => e.matches(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
}
const T = (s) => { const t = new N("#text"); t.text = s; return t; };
const IDS = ["pe", "pe-period", "pe-kpis", "pe-src-t", "pe-csv", "pe-attn", "pe-split", "pe-filter", "pe-rows", "pe-insp"];
function page() {
  const els = Object.fromEntries(IDS.map((id) => [id, new N(id === "pe-csv" ? "button" : "div")]));
  const src = new N("div");
  src.append(els["pe-src-t"], els["pe-csv"]);
  els.src = src;
  const doc = { createElement: (t) => new N(t), createTextNode: T, getElementById: (id) => els[id] ?? null, addEventListener() {} };
  return { doc, els };
}
const ui = {
  filterBar: (el, o) => { assert.ok(o.label && o.tabs.length); el.opts = o; return { update(n) { Object.assign(el.opts, n); } }; },
  splitPane: (el, o) => { assert.ok(o.label); return { update() {}, show(w) { el.setAttribute("data-show", w); } }; },
  timeline: (el, o) => { assert.ok(o.label && Array.isArray(o.events)); el.setAttribute("data-events", String(o.events.length)); el.events = o.events; },
};
const tick = (ms = 20) => new Promise((r) => setTimeout(r, ms));
/** The local day `n` days from the Views' now, as a cell keeps it. */
const isoIn = (n) => { const d = new SampleDate(); d.setDate(d.getDate() + n); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };
const plain = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
/**
 * Runs a bundle's script with a stand-in bridge. `slots`: what each slot's `list` answers (left out: nothing connected,
 * `unavailable`); an array is that slot's rows, paged after the first row. `answer(slot, op, input)`: a write's answer
 * (default `{ ok, rev: "9" }`). `threads`: Home discussions `record.rows` gives.
 */
async function run(slug, { slots = null, threads = [], answer = null, pick = null } = {}) {
  const { doc, els } = page();
  const said = { ready: 0, briefs: [], calls: [], toasts: [], stored: [], subs: [], rowsAsked: [] };
  let ready;
  const readyNow = new Promise((r) => (ready = r));
  const pill = {
    ui,
    ready: () => { said.ready++; ready(); },
    discuss: (b) => { said.briefs.push(b); return null; },
    contract: {
      call: async (slot, op, input, opts) => {
        said.calls.push({ slot, op, input: plain(input), opts: plain(opts) });
        if (op !== "list") return answer ? answer(slot, op, input) : { ok: true, rev: "9" };
        if (!(input.limit >= 1 && input.limit <= 100)) return { ok: false, code: "invalid" };
        const got = slots?.[slot];
        if (!got) return { ok: false, code: "unavailable" };
        if (got.length > 1 && !input.cursor) return { ok: true, data: { items: got.slice(0, 1), next: "c1" } };
        return { ok: true, data: { items: input.cursor ? got.slice(1) : got, next: null } };
      },
      subscribe: (slot) => { said.subs.push(slot); return () => {}; },
    },
    call: async (tool, args) => { said.rowsAsked.push([tool, plain(args)]); return { tool, read: true, answer: { rows: threads, next_cursor: null } }; },
    store: { get: async () => null, set: async (k, v) => { said.stored.push([k, plain(v)]); return true; } },
    toast: (m) => said.toasts.push(m),
    menu: async () => null, select: async (o) => (pick ? pick(o) : null), confirm: async () => false,
    export: { csv: async () => true }, clipboard: { write: async () => true }, open: async (t) => { said.opened = t; return null; },
  };
  const ctx = vm.createContext({ pill, document: doc, innerWidth: 1440, addEventListener() {}, setTimeout, clearTimeout, Node: N, console, Date: SampleDate });
  vm.runInContext(scriptOf(html(slug)), ctx, { filename: `${slug}/index.html` });
  await Promise.race([readyNow, new Promise((_, no) => setTimeout(() => no(new Error(`${slug}: never said ready`)), 4000))]);
  await tick();
  const insp = els["pe-insp"];
  const btn = (root, text) => root.all.find((b) => b.tagName === "button" && b.textContent === text) ?? null;
  const tab = (t) => { els["pe-filter"].opts.onChange({ query: "", tab: t }); };
  const pickRow = (id) => els["pe-rows"].querySelector(`.pe-row[data-id="${id}"]`).fire("click");
  return { els, said, insp, btn, tab, pickRow };
}
const MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };
const briefOk = (b, at) => {
  assert.ok(b.title.length >= 1 && b.title.length <= MOST.title, `${at}: title`);
  assert.ok(!b.subject || (b.subject.length >= 1 && b.subject.length <= MOST.subject), `${at}: subject`);
  assert.ok(b.kind && b.kind.length <= MOST.kind, `${at}: kind`);
  assert.ok(Array.isArray(b.facts) && b.facts.length <= MOST.facts, `${at}: facts`);
  for (const [k, v] of b.facts) assert.ok(k.length >= 1 && k.length <= MOST.fact && String(v).length >= 1 && String(v).length <= MOST.fact && v !== "undefined", `${at}: ${k}`);
  assert.ok(b.instruction.length >= 1 && b.instruction.length <= MOST.instruction && /Draft only|only|no payments/i.test(b.instruction), `${at}: instruction`);
  assert.ok(!b.prompt || b.prompt.length <= MOST.prompt, `${at}: prompt`);
  // Everything a brief holds is shown to the member: no hidden context, nothing else.
  assert.deepEqual(Object.keys(b).filter((k) => !["title", "subject", "kind", "facts", "instruction", "prompt"].includes(k)), [], at);
};

test("each bundle, with nothing connected, draws its sample: summary, rows, a selected item's inspector, ready once", async () => {
  const ROWS = { renewals: 13, trips: 10, spending_cash_flow: 27, reading_bookmarks: 5 };
  for (const slug of Object.keys(VIEWS)) {
    const { els, said, insp } = await run(slug);
    assert.equal(said.ready, 1, `${slug}: ready once`);
    const lists = said.calls.filter((c) => c.op === "list");
    assert.deepEqual(lists.map((c) => c.slot), VIEWS[slug].contracts.map((c) => c[0]), `${slug}: every slot read`);
    for (const c of lists) assert.deepEqual(c.input, { limit: 100 });
    assert.deepEqual(said.subs, [], `${slug}: a preview follows no slot`);
    const rows = els["pe-rows"].querySelectorAll(".pe-row");
    assert.equal(rows.length, ROWS[slug], `${slug}: rows drawn in the first tab`);
    assert.equal(els["pe-rows"].querySelectorAll('.pe-row[aria-selected="true"]').length, 1, `${slug}: one selected`);
    assert.ok(els["pe-kpis"].children.length >= 3, `${slug}: a summary`);
    assert.match(els["pe-src-t"].textContent, /^Sample/, `${slug}: says it is the sample`);
    assert.equal(insp.querySelectorAll(".u-insp-title").length, 1, `${slug}: the inspector's title`);
    assert.ok(insp.querySelectorAll(".pe-call").length <= 1, `${slug}: at most one callout`);
    assert.ok(insp.querySelectorAll(".u-insp-sec").length >= 2, `${slug}: hairline sections`);
    assert.doesNotMatch(insp.textContent + els["pe-kpis"].textContent, /undefined|NaN|null|\[object|Just now/, `${slug}: no leaked values`);
    for (const r of rows) for (const s of r.querySelectorAll(".pe-rs")) for (const c of s.children) assert.doesNotMatch(c.textContent, /^\s*\u00b7|\u00b7\s*$/, slug);
    // One left-rule callout at most: connection lines are tone steps, not rules.
    assert.ok(!/border-left/.test(/\.pe-after \{[^}]*\}/.exec(html(slug))[0]), `${slug}: no left rule on connection lines`);
    insp.querySelector(".pri").fire("click");
    assert.equal(said.briefs.length, 1, `${slug}: Discuss opens one discussion`);
    briefOk(said.briefs[0], slug);
    assert.match(said.briefs[0].title, /^\[Sample\] /, `${slug}: a preview's brief says Sample`);
  }
});

test("every sample record's Discuss brief fits the bridge's caps", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const v = await run(slug);
    v.tab("all");
    const ids = v.els["pe-rows"].querySelectorAll(".pe-row").map((r) => r.getAttribute("data-id"));
    assert.ok(ids.length >= 5, slug);
    for (const id of ids) {
      v.pickRow(id);
      v.insp.querySelector(".pri").fire("click");
      briefOk(v.said.briefs.at(-1), `${slug}/${id}`);
    }
  }
  // A long title is clipped, never refused.
  const long = sample("reading_bookmarks").slots.queue.items.map((i) => (i.id === "q02" ? { ...i, cells: { ...i.cells, title: "A".repeat(300), source: null, kind: "podcast" } } : i));
  const r = await run("reading_bookmarks", { slots: { queue: long, progress: sample("reading_bookmarks").slots.progress.items } });
  r.pickRow("q02");
  r.insp.querySelector(".pri").fire("click");
  briefOk(r.said.briefs.at(-1), "long title");
  assert.equal(r.said.briefs.at(-1).title.length, 120);
});

test("Renewals opens on the trial inside its notice window; Trips on the connection short of its buffer", async () => {
  const r = await run("renewals");
  assert.match(r.insp.querySelector(".u-insp-title").textContent, /Figma Professional/);
  assert.match(r.insp.querySelector(".pe-call").textContent, /Trial converts Dec 24/);
  assert.match(r.els["pe-attn"].textContent, /Notice in 2 days.*Figma Professional.*trial converts Dec 24/);
  assert.match(r.els["pe-kpis"].textContent, /USD [\d.,]+ kept apart/, "currencies never added together");
  const t = await run("trips");
  const call = t.insp.querySelector(".pe-call");
  assert.match(call.textContent, /Connection at risk.*Short 10 min/);
  assert.equal(t.btn(call, "Edit buffer"), null, "Edit buffer once, in the header");
  assert.match(t.els["pe-attn"].textContent, /Short 10 min.*BA 500 arrives 14:40.*Alfa Pendular 133 departs 15:00/);
  assert.match(t.els["pe-rows"].querySelector('.pe-row[data-id="l7"]').textContent, /Stale/);
  assert.match(t.els["pe-rows"].querySelector('.pe-row[data-id="l6"]').textContent, /Not compared/, "a stale estimate is never compared");
  assert.match(t.els["pe-rows"].querySelector('.pe-row[data-id="l6"]').textContent, /05:45 \+1/, "the overnight crossing lands the next local day");
  const q = await run("reading_bookmarks");
  assert.match(q.els["pe-attn"].textContent, /Saved twice.*Rail across Portugal/);
});

test("Spending: possible transfers stay out of totals, coverage is said before the net, Not a transfer counts it again", async () => {
  const s = await run("spending_cash_flow");
  const k = s.els["pe-kpis"].textContent;
  assert.match(k, /Out · EUR3,046\.64/, "December out without the 500.00 possible transfer");
  assert.match(k, /In · EUR4,874\.99/, "December in without the 500.00 possible transfer");
  assert.match(k, /2 possible transfers · not counted/);
  assert.match(k, /Incomplete · to Dec 19/);
  assert.match(s.els["pe-attn"].textContent, /Dining \+214\.60.*486\.20 in Dec.*271\.60 in Nov/);
  // November's confirmed transfer, said not to be one, counts again under its category.
  assert.match(s.els["pe-period"].textContent, /December 2026/, "the month heads the page");
  s.tab("transfers");
  s.pickRow("p40");
  const call = s.insp.querySelector(".pe-call");
  assert.match(call.textContent, /Possible transfer.*Not in totals/);
  s.btn(call, "Not a transfer").fire("click");
  await tick();
  assert.match(s.insp.textContent, /CategoryUncategorised/);
  assert.match(s.insp.textContent, /CountedIn/, "the Savings side counts as money in again");
  assert.match(s.said.toasts.at(-1), /Not a transfer · counted/);
});

test("Spending: one toolbar holds the account and category pickers; the month picker redraws the month", async () => {
  const s = await run("spending_cash_flow", { pick: (o) => (o.title === "Month" ? "2026-11" : o.title === "Category" ? "Dining" : null) });
  const picks = s.els["pe-filter"].children.filter((b) => /pe-pick/.test(b.className));
  assert.deepEqual(picks.map((b) => b.getAttribute("aria-label")), ["Account: Account", "Category: Category"]);
  assert.ok(picks.every((b) => b.getAttribute("data-on") === "false"));
  assert.equal(s.els.src.children.some((b) => /pe-pick/.test(b.className)), false, "no filters beside the source");
  s.els["pe-period"].fire("click");
  await tick();
  assert.match(s.els["pe-period"].textContent, /November 2026/);
  picks[1].fire("click");
  await tick();
  assert.equal(picks[1].getAttribute("data-on"), "true");
  assert.match(picks[1].textContent, /Dining/);
  const rows = s.els["pe-rows"].querySelectorAll(".pe-row");
  assert.ok(rows.length > 0 && rows.every((r) => /Dining/.test(r.textContent)), "only that category's rows");
});

test("Spending coverage: Complete only through the month's last day; unknown without account rows", async () => {
  const L = (id, d, amt) => ({ id, rev: "1", posted_on: d, account_ref: "acct_a", amount_minor: amt, currency: "EUR" });
  const acct = (to) => ({ id: "acct_a", rev: "1", cells: { kind: "account", label: "Main", currency: "EUR", covered_to: to } });
  const feb = [L("f1", "2027-02-03", "-1000"), L("f2", "2027-02-27", "5000")];
  const full = await run("spending_cash_flow", { slots: { ledger: feb, entries: [acct("2027-02-28")] } });
  assert.match(full.els["pe-kpis"].textContent, /Complete/, "February ends on the 28th");
  const short = await run("spending_cash_flow", { slots: { ledger: feb, entries: [acct("2027-02-27")] } });
  assert.match(short.els["pe-kpis"].textContent, /Incomplete · to Feb 27/);
  const none = await run("spending_cash_flow", { slots: { ledger: feb, entries: [] } });
  assert.match(none.els["pe-kpis"].textContent, /Coverage unknown/);
  assert.doesNotMatch(none.els["pe-kpis"].textContent, /Complete/);
});

test("a tab that leaves the selection out moves it, and the inspector with it", async () => {
  const q = await run("reading_bookmarks");
  assert.match(q.insp.querySelector(".u-insp-title").textContent, /Why calendars lie/);
  q.tab("next");
  const on = q.els["pe-rows"].querySelectorAll('.pe-row[aria-selected="true"]');
  assert.equal(on.length, 1);
  assert.equal(q.insp.querySelector(".u-insp-title").textContent, on[0].querySelector(".pe-rt").textContent, "the inspector shows what the list has selected");
});

test("Trips: a ticket's times; a stale estimate is last seen, never measured against its booking", async () => {
  const t = await run("trips");
  assert.match(t.insp.querySelector(".pe-ends").textContent, /Departs LHR12:00Booked 11:25Arrives LIS14:40Booked 14:05/);
  assert.match(t.els["pe-rows"].querySelector('.pe-row[data-id="l1"]').textContent, /35 min later/);
  t.pickRow("l7");
  assert.match(t.insp.querySelector(".pe-ends").textContent, /Last seen \u00b7 booked 07:00/);
  assert.doesNotMatch(t.insp.textContent + t.els["pe-rows"].querySelector('.pe-row[data-id="l7"]').textContent, /min (?:later|earlier)|\+\d+ min/);
  t.pickRow("l3");
  assert.match(t.insp.querySelector(".pe-ends").textContent, /Check-in15:00Sun Dec 27Check-out11:00Wed Dec 30/);
});

test("the inspector says only what is known: no rows of dashes", async () => {
  for (const [slug, ids] of [["renewals", ["r12", "r13", "r11"]], ["trips", ["l7", "l8", "l9"]], ["reading_bookmarks", ["q03"]]]) {
    const v = await run(slug);
    v.tab("all");
    for (const id of ids) {
      v.pickRow(id);
      for (const dd of v.insp.querySelector(".u-insp-kv").all.filter((e) => e.tagName === "dd")) assert.notEqual(dd.textContent, "\u2014", `${slug}/${id}`);
    }
  }
  const r = await run("renewals");
  r.pickRow("r13");
  assert.doesNotMatch(r.insp.textContent, /Recurring/, "a passport does not recur");
  r.pickRow("r03");
  assert.match(r.insp.textContent, /RecurringInferred/, "a charge not confirmed says so");
});

test("Renewals: months head the list, each with what is sure to be charged, currencies apart", async () => {
  const r = await run("renewals");
  const heads = r.els["pe-rows"].querySelectorAll(".pe-grp").map((h) => h.textContent);
  assert.deepEqual(heads, ["December Confirmed EUR 66.45", "January 2027 Confirmed EUR 418.98 \u00b7 USD 249.00", "February 2027 Confirmed USD 15.00", "March 2027", "May 2027"], "no trial, refund or unconfirmed charge in a sum");
  // A notice may fall in the month before: the row stands where it needs the member, its charge in the month it is made.
  const items = sample("renewals").slots.renewals.items.map((i) => (i.id === "r10" ? { ...i, cells: { ...i.cells, notice_by: "2099-12-21", next_due: "2100-01-20" } } : { ...i, cells: { ...i.cells, notice_by: null, next_due: i.id === "r06" ? "2100-01-03" : "2099-12-28", state: i.id === "r06" || i.id === "r02" ? "active" : "ended" } }));
  const n = await run("renewals", { slots: { renewals: items } });
  assert.deepEqual(n.els["pe-rows"].querySelectorAll(".pe-grp").map((h) => h.textContent), ["December 2099 Confirmed EUR 66.45", "January 2100 Confirmed EUR 329.99"], "the insurance, noticed in December, is January's charge");
  assert.equal(n.els["pe-rows"].querySelectorAll(".pe-row").map((r) => r.getAttribute("data-id")).join(), "r10,r02,r06");
});

test("a row whose date is missing or no date still draws, says so and comes last; the View says ready", async () => {
  const SPOIL = { renewals: ["renewals", "r06", ["next_due"]], trips: ["legs", "l2", ["dep_sched", "arr_sched"]], spending_cash_flow: ["entries", "e_x1", ["date"]], reading_bookmarks: ["queue", "q02", ["saved_on", "last_opened"]] };
  for (const [slug, [slot, id, keys]] of Object.entries(SPOIL)) {
    const s = sample(slug).slots;
    const target = s[slot].items.find((i) => i.id === id) ?? s[slot].items.find((i) => i.cells.kind === "pending");
    for (const key of keys) for (const bad of [undefined, null, 20270102, "soon", true]) {
      const at = `${slug}.${key} = ${JSON.stringify(bad)}`;
      const slots = Object.fromEntries(Object.entries(s).map(([k, v]) => [k, v.items.map((i) => {
        if (i.id !== target.id) return i;
        const cells = { ...i.cells, [key]: bad };
        if (bad === undefined) delete cells[key];
        return { ...i, cells };
      })]));
      const v = await run(slug, { slots });
      assert.equal(v.said.ready, 1, `${at}: ready`);
      v.tab("all");
      const rows = v.els["pe-rows"].querySelectorAll(".pe-row");
      assert.ok(rows.length > 1, at);
      const words = () => v.els["pe-rows"].textContent + v.insp.textContent + v.els["pe-kpis"].textContent + v.els["pe-attn"].textContent;
      assert.doesNotMatch(words(), /undefined|NaN|Infinity|\[object/, at);
      if (slug === "renewals" || (slug === "trips" && key === "dep_sched")) {
        assert.equal(rows.at(-1).getAttribute("data-id"), id, `${at}: last`);
        assert.match(v.els["pe-rows"].querySelectorAll(".pe-grp").at(-1).textContent, /^No date/, `${at}: under No date`);
      }
      if (rows.some((r) => r.getAttribute("data-id") === target.id)) {
        v.pickRow(target.id);
        assert.doesNotMatch(words(), /undefined|NaN|Infinity|\[object/, `${at}: opened`);
        v.insp.querySelector(".pri").fire("click");
        briefOk(plain(v.said.briefs.at(-1)), at);
      }
    }
  }
});

test("Renewals: an ID document with its notice ahead keeps its expiry, and no price it does not have", async () => {
  const doc = [{ id: "d1", rev: "1", cells: { name: "Passport", kind: "document", cadence: "none", next_due: "2100-05-18", notice_by: isoIn(10), state: "active", confirmed: true, evidence: "Expiry date only" } }];
  const v = await run("renewals", { slots: { renewals: doc } });
  assert.match(v.insp.querySelector(".pe-call").textContent, /ExpiresMay 18, 2100/);
  assert.doesNotMatch(v.insp.textContent, /Renews May 18|\u2014/);
});

test("a state is a word, never a filled badge; red is text alone; focus shows without an outline", () => {
  for (const slug of Object.keys(VIEWS)) {
    const css = /<style>([\s\S]*?)<\/style>/.exec(html(slug))[1];
    for (const m of css.matchAll(/\.pe-tok[^{]*\{([^}]*)\}/g)) assert.doesNotMatch(m[1], /background|border|padding/, `${slug}: ${m[0]}`);
    assert.doesNotMatch(css, /(?:background|border)[^;:}]*:[^;}]*--u-fault/, `${slug}: red never fills or boxes`);
    assert.doesNotMatch(css, /outline:/, `${slug}: the kit draws no outlines, so focus is a tone step`);
    assert.match(css, /\.pe-row:focus-visible \{ background/, slug);
  }
});

test("Reading: a brief shows the highlights it is about, the last five of them", async () => {
  const q = await run("reading_bookmarks");
  q.pickRow("q01");
  q.insp.querySelector(".pri").fire("click");
  const b = plain(q.said.briefs.at(-1));
  assert.equal(b.context, undefined);
  assert.ok(b.facts.some(([k, v]) => k === "Highlight p. 3" && /every open thread asks/.test(v)));
  const items = sample("reading_bookmarks").slots.progress.items.map((i) => (i.key === "reading.highlights:q01" ? { ...i, value: Array.from({ length: 9 }, (_, n) => ({ at: `p. ${n + 1}`, text: `Passage ${n + 1}`, new: false })) } : i));
  const many = await run("reading_bookmarks", { slots: { queue: sample("reading_bookmarks").slots.queue.items, progress: items } });
  many.pickRow("q01");
  many.insp.querySelector(".pri").fire("click");
  const m = plain(many.said.briefs.at(-1));
  briefOk(m, "nine highlights");
  assert.deepEqual(m.facts.filter(([k]) => /^Highlight /.test(k)).map(([, v]) => v), [5, 6, 7, 8, 9].map((n) => `Passage ${n}`));
  assert.ok(m.facts.some(([k, v]) => k === "Highlights" && v === "9 \u00b7 last 5 below"));
});

test("Renewals: Not recurring is never recorded as confirmed", async () => {
  const r = await run("renewals");
  r.tab("unconfirmed");
  r.pickRow("r03");
  r.btn(r.insp.querySelector(".pe-call"), "Not recurring").fire("click");
  await tick();
  r.tab("ended");
  r.pickRow("r03");
  assert.match(r.insp.textContent, /RecurringNo/);
  assert.doesNotMatch(r.insp.textContent, /RecurringConfirmed/);
  const saved = r.said.stored.at(-1)[1].cells.renewals.r03;
  assert.equal(saved.recurring, "no");
  assert.notEqual(saved.confirmed, true);
});

test("Trips: a negative connection gap keeps its sign", async () => {
  const leg = (id, dep, arr, extra = {}) => ({ id, rev: "1", cells: { trip: "t", trip_title: "Test", mode: "train", carrier: id.toUpperCase(), from: "A", to: "B", dep_sched: dep, arr_sched: arr, state: "booked", ...extra } });
  const t = await run("trips", { slots: { legs: [leg("a1", "2030-01-01T10:00+00:00", "2030-01-01T12:15+00:00", { connects_to: "b1", buffer_min: 20 }), leg("b1", "2030-01-01T12:00+00:00", "2030-01-01T14:00+00:00")] } });
  const row = t.els["pe-rows"].querySelector('.pe-row[data-id="a1"]').textContent;
  assert.match(row, /Connection −15 min/);
  assert.match(row, /Short 35 min/);
  assert.doesNotMatch(row, /missed/i);
});

test("connected: rows come from the contract, every page read 100 at a time, a change writes through it", async () => {
  const items = [{ id: "x1", rev: "4", cells: { name: "Gym", kind: "membership", amount_minor: "5000", currency: "EUR", cadence: "monthly", next_due: "2099-01-01", notice_by: null, state: "active", confirmed: false, account: "Card", evidence: "Contract" } }];
  // A row another writer marked for another View is never this one's; an unmarked row is.
  const foreign = { id: "y1", rev: "1", cells: { of: "trips", carrier: "BA 1" } };
  const v = await run("renewals", { slots: { renewals: [foreign, ...items] } });
  assert.match(v.els["pe-src-t"].textContent, /^Kept in Pill/);
  assert.equal(v.els["pe-rows"].querySelectorAll(".pe-row").length, 1, "only this View's row");
  const reads = v.said.calls.filter((c) => c.slot === "renewals" && c.op === "list").map((c) => c.input);
  assert.deepEqual(reads, [{ limit: 100 }, { limit: 100, cursor: "c1" }]);
  assert.deepEqual(v.said.subs, ["renewals", "prefs"], "a live View follows every slot");
  v.btn(v.insp, "Confirm recurring").fire("click");
  await tick();
  const w = v.said.calls.find((c) => c.op === "patch");
  assert.deepEqual(w.input, { id: "x1", cells: { confirmed: true, recurring: null } });
  assert.equal(w.opts.expectedRev, "4");
  assert.match(w.opts.key, /^k[a-z0-9]{8,}$/);
  assert.match(v.said.toasts.at(-1), /confirmed recurring/);
  assert.equal(v.said.stored.at(-1)[1].log.x1.at(-1).title, "Confirmed as recurring");
  assert.match(v.said.stored.at(-1)[1].log.x1.at(-1).at, /^\d{4}-\d{2}-\d{2}T/, "a real timestamp, never Just now");
});

test("connected writes: denied reverts with no History, conflict and unknown_outcome read the slot again", async () => {
  const items = [{ id: "x1", rev: "4", cells: { name: "Gym", kind: "membership", next_due: "2099-01-01", state: "active", confirmed: false, evidence: "Contract" } }];
  for (const code of ["denied", "conflict", "unknown_outcome"]) {
    const v = await run("renewals", { slots: { renewals: items }, answer: () => ({ ok: false, code }) });
    const before = v.said.calls.filter((c) => c.op === "list").length;
    v.btn(v.insp, "Confirm recurring").fire("click");
    await tick(40);
    const logged = v.said.stored.some(([, m]) => m.log && m.log.x1 && m.log.x1.length);
    assert.equal(logged, false, `${code}: no History note`);
    const relisted = v.said.calls.filter((c) => c.op === "list").length > before;
    if (code === "denied") {
      assert.match(v.said.toasts.at(-1), /Not saved · declined/);
      assert.equal(relisted, false);
      assert.match(v.insp.textContent, /RecurringInferred/, "the row reverts");
    } else {
      assert.match(v.said.toasts.at(-1), code === "conflict" ? /Changed elsewhere · reloaded/ : /May have saved · reloading/);
      assert.ok(relisted, `${code}: the slot is read again`);
      assert.match(v.insp.querySelector(".u-insp-title").textContent, /Gym/, `${code}: the selection holds`);
    }
  }
});

test("Reading's highlights write with storage.kv's own put", async () => {
  const q = await run("reading_bookmarks", { slots: { queue: sample("reading_bookmarks").slots.queue.items, progress: sample("reading_bookmarks").slots.progress.items } });
  q.pickRow("q01");
  const mark = q.btn(q.insp, "Mark all read");
  assert.ok(mark, "q01 has new highlights");
  mark.fire("click");
  await tick();
  const put = q.said.calls.find((c) => c.op === "put");
  assert.ok(put, "a put was sent");
  assert.equal(put.slot, "progress");
  assert.deepEqual(Object.keys(put.input).sort(), ["id", "key", "value"]);
  assert.equal(put.input.key, "reading.highlights:q01");
  assert.ok(put.input.value.length === 5 && put.input.value.every((h) => h.new === false));
  assert.match(q.said.toasts.at(-1), /Highlights marked read/);
});

test("bound and empty: an honest empty state, + Add makes a real row, the sample only as a labelled preview", async () => {
  for (const slug of ["renewals", "trips", "reading_bookmarks"]) {
    const first = VIEWS[slug].contracts[0][0];
    const v = await run(slug, { slots: { [first]: [] } });
    assert.equal(v.els["pe-rows"].querySelectorAll(".pe-row").length, 0, `${slug}: no sample rows pretending to be live`);
    assert.match(v.els["pe-rows"].textContent, /yet/, `${slug}: says nothing is kept yet`);
    assert.ok(v.btn(v.els["pe-rows"], "Preview with sample"), `${slug}: a sample preview on request`);
    v.btn(v.els["pe-rows"], `+ Add ${slug === "trips" ? "leg" : slug === "renewals" ? "renewal" : "item"}`).fire("click");
    const form = v.insp.querySelector(".pe-form");
    assert.ok(form, `${slug}: the add form`);
    const set = (k, val) => { const i = form.all.find((e) => e.name === k); assert.ok(i, `${slug}: field ${k}`); i.value = val; };
    if (slug === "renewals") { set("name", "Gym"); set("kind", "membership"); set("next_due", "2099-02-01"); set("amount", "45.50"); set("currency", "eur"); set("cadence", "monthly"); }
    if (slug === "trips") { set("trip_title", "Rome"); set("mode", "train"); set("carrier", "FR 9500"); set("from", "Milan"); set("to", "Rome"); set("dep", "2099-03-01T09:00"); set("dep_off", "+01:00"); set("arr", "2099-03-01T12:10"); set("arr_off", "+01:00"); }
    if (slug === "reading_bookmarks") { set("title", "Notes on maps"); set("kind", "article"); set("ref", "https://maps.example/notes"); }
    v.btn(form, `Add ${slug === "trips" ? "leg" : slug === "renewals" ? "renewal" : "item"}`).fire("click");
    await tick();
    const w = v.said.calls.find((c) => c.op === "patch");
    assert.ok(w, `${slug}: a patch made the row`);
    assert.equal(w.slot, first);
    assert.equal(w.opts.expectedRev, "0", `${slug}: "0" makes a row`);
    assert.match(w.input.id, /^[A-Za-z0-9_-]{1,64}$/);
    for (const [k, c] of Object.entries(w.input.cells)) {
      assert.match(k, /^[a-z][a-z0-9_]{0,31}$/, `${slug}: cell ${k}`);
      assert.ok(c === null || ["string", "number", "boolean"].includes(typeof c), `${slug}: cell ${k} is a scalar`);
    }
    if (slug === "renewals") { assert.equal(w.input.cells.amount_minor, "4550"); assert.equal(w.input.cells.currency, "EUR"); }
    if (slug === "reading_bookmarks") assert.equal(w.input.cells.ref, "maps.example/notes", "no scheme kept");
    assert.equal(v.els["pe-rows"].querySelectorAll(".pe-row").length, 1, `${slug}: the new row is drawn`);
  }
  // Read-only Spending: guidance, no add, and a preview that says it is one.
  const s = await run("spending_cash_flow", { slots: { ledger: [], entries: [] } });
  assert.equal(s.els["pe-rows"].querySelectorAll(".pe-row").length, 0);
  assert.match(s.els["pe-rows"].textContent, /No postings yet.*Data sources/);
  assert.equal(s.btn(s.els["pe-rows"], "+ Add transaction"), null, "a ledger is never written by the View");
  s.btn(s.els["pe-rows"], "Preview with sample").fire("click");
  await tick();
  assert.ok(s.els["pe-rows"].querySelectorAll(".pe-row").length > 0);
  assert.match(s.els["pe-src-t"].textContent, /^Sample preview/);
});

test("Linked in Pill: Home discussions found by title through record.rows, opened by id, none baked in", async () => {
  const l = await run("renewals", { threads: [{ id: "t-1", title: "Renewal: Figma Professional" }, { id: "t-2", title: "Groceries" }] });
  assert.deepEqual(l.said.rowsAsked[0], ["record.rows", { collection: "threads", fields: ["id", "title"], limit: 100 }]);
  const links = l.insp.querySelectorAll(".u-insp-link");
  assert.equal(links.length, 1);
  assert.match(links[0].textContent, /Discussion.*Renewal: Figma Professional/);
  links[0].fire("click");
  await tick(10);
  assert.deepEqual(plain(l.said.opened), { kind: "thread", id: "t-1" });
});

test("a preview never takes real rows: + Add only where rows are kept, a pointer to Data sources instead", async () => {
  for (const slug of ["renewals", "trips", "reading_bookmarks"]) {
    const v = await run(slug);
    const add = v.els.src.children.find((e) => /pe-add/.test(e.className));
    const connect = v.els.src.children.find((e) => /pe-connect/.test(e.className));
    assert.ok(add && add.hidden, `${slug}: + Add hidden on the sample`);
    assert.ok(connect && !connect.hidden, `${slug}: the Data sources pointer shows`);
    assert.equal(connect.textContent, "Connect · View menu › Data sources › Kept in Pill");
    add.fire("click");
    assert.equal(v.insp.querySelector(".pe-form"), null, `${slug}: no add form on the sample`);
    const live = await run(slug, { slots: { [VIEWS[slug].contracts[0][0]]: [] } });
    assert.equal(live.els.src.children.find((e) => /pe-add/.test(e.className)).hidden, false, `${slug}: + Add where rows are kept`);
    assert.equal(live.els.src.children.find((e) => /pe-connect/.test(e.className)).hidden, true);
  }
  const s = await run("spending_cash_flow");
  assert.equal(s.els.src.children.find((e) => /pe-add|pe-connect/.test(e.className)), undefined, "a read-only ledger offers neither");
});

test("Trips' filter tab says Short, as its connection rows do; the KPI keeps At risk", async () => {
  const t = await run("trips");
  assert.deepEqual(plain(t.els["pe-filter"].opts.tabs.map((x) => x.label)), ["All", "Changed", "Short", "Stale"]);
  assert.match(t.els["pe-kpis"].textContent, /At risk1/);
});

test("Renewals: a row said not to recur never reads Unconfirmed again, even running", async () => {
  const items = [{ id: "n1", rev: "2", cells: { name: "Notion", kind: "subscription", amount_minor: "1000", currency: "USD", cadence: "monthly", next_due: "2099-01-09", state: "active", confirmed: false, recurring: "no", evidence: "Statement" } }];
  const v = await run("renewals", { slots: { renewals: items } });
  assert.doesNotMatch(v.els["pe-rows"].textContent, /Unconfirmed/);
  assert.match(v.els["pe-kpis"].textContent, /Unconfirmed0/);
  assert.equal(v.els["pe-filter"].opts.tabs.find((x) => x.id === "unconfirmed").count, 0);
  assert.doesNotMatch(v.insp.textContent, /Recurring charge not confirmed/);
  assert.match(v.insp.textContent, /RecurringNo/);
});

test("Spending: filing a row under Transfer confirms it as one, so it leaves the totals and can be undone", async () => {
  const s = await run("spending_cash_flow", { pick: (o) => (/^Category for/.test(o.title) ? "Transfer" : null) });
  s.pickRow("p30");
  const before = s.els["pe-kpis"].textContent;
  s.btn(s.insp, "Category ▾").fire("click");
  await tick();
  const saved = s.said.stored.at(-1)[1].cells.entries.e_p30;
  assert.equal(saved.transfer_state, "confirmed");
  assert.equal(saved.category, "Transfer");
  assert.ok(saved.prev_category && saved.prev_category !== "Transfer", "the category before is kept to undo");
  assert.notEqual(s.els["pe-kpis"].textContent, before, "it left the totals");
});

test("money keeps each currency's own decimals: JPY none, KWD three", async () => {
  const items = [
    { id: "j1", rev: "1", cells: { name: "Rail pass", kind: "subscription", amount_minor: "1200", currency: "JPY", cadence: "monthly", next_due: "2099-01-01", state: "active", confirmed: true } },
    { id: "k1", rev: "1", cells: { name: "Gym", kind: "membership", amount_minor: "12500", currency: "KWD", cadence: "monthly", next_due: "2099-01-02", state: "active", confirmed: true } },
  ];
  const v = await run("renewals", { slots: { renewals: items } });
  assert.match(v.els["pe-rows"].textContent, /JPY 1,200\/mo/);
  assert.match(v.els["pe-rows"].textContent, /KWD 12\.500\/mo/);
  v.els.src.children.find((e) => /pe-add/.test(e.className)).fire("click");
  const form = v.insp.querySelector(".pe-form");
  const set = (k, val) => { form.all.find((e) => e.name === k).value = val; };
  set("name", "Bento box"); set("next_due", "2099-02-01"); set("currency", "JPY"); set("amount", "12.5");
  v.btn(form, "Add renewal").fire("click");
  await tick();
  assert.match(form.querySelector(".pe-form-err").textContent, /whole JPY/);
  set("amount", "1500");
  v.btn(form, "Add renewal").fire("click");
  await tick();
  const w = v.said.calls.find((c) => c.op === "patch");
  assert.equal(w.input.cells.amount_minor, "1500");
  assert.equal(w.input.cells.currency, "JPY");
});
