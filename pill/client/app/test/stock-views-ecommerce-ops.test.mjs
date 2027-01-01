// E-Commerce & Supply Chain built-in Views (`itm_01MACVZRPSXPYB92RKHH6Q6ZDW`, wiki `niches/views-pass3-group-b`,
// `niches/ecommerce-ops`): Exceptions, Stock Cover and Inbound Shipments, each a stock View package in
// `pill/crates/hub/stock_views/ecommerce_ops/<slug>/` (manifest.json, index.html, sample.json). Held here to the locked
// Step 0 spec: the closed manifest schema, the frozen day-0 contracts, the approved icons, the kit's publish lint, sample
// rows in their contracts' exact shapes, the bundle's inlined preview data equal to its sample.json, and Direction A's
// floors (no dots, no raw colours, no h1, 44px phone targets, pill.discuss and pill.contract.call on declared slots).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

const NICHE = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/ecommerce_ops");
/** The eight frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`). */
const FROZEN = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const WORK_STATES = ["open", "in_progress", "blocked", "done"];
const MANIFEST_KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
const SLOT_KEYS = ["contract", "fallback", "mode", "optional", "slot"];
/** What Step 0 assigns each View: its id, its title and the contracts it binds. */
const VIEWS = {
  exceptions: { id: "ecommerce_ops.exceptions", title: "Exceptions", contracts: ["storage.table@1", "work.items@1"] },
  stock_cover: { id: "ecommerce_ops.stock_cover", title: "Stock Cover", contracts: ["storage.table@1"] },
  inbound_shipments: { id: "ecommerce_ops.inbound_shipments", title: "Inbound Shipments", contracts: ["storage.table@1", "work.items@1"] },
};

const read = (slug, file) => readFileSync(join(NICHE, slug, file), "utf8");
const json = (slug, file) => JSON.parse(read(slug, file));
const slotsOf = (m) => Object.fromEntries(m.contracts.map((c) => [c.slot, c]));

test("the niche holds exactly the three Step 0 Views, each a manifest, a bundle and its sample data", () => {
  const dirs = readdirSync(NICHE).filter((d) => statSync(join(NICHE, d)).isDirectory()).sort();
  assert.deepEqual(dirs, Object.keys(VIEWS).sort());
  for (const slug of dirs) assert.deepEqual(readdirSync(join(NICHE, slug)).sort(), ["index.html", "manifest.json", "sample.json"], slug);
});

for (const [slug, want] of Object.entries(VIEWS)) {
  test(`${slug}: the manifest is the closed spec-2 schema, on a project sidebar, binding only frozen contracts`, () => {
    const m = json(slug, "manifest.json");
    assert.deepEqual(Object.keys(m).sort(), MANIFEST_KEYS);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, want.id);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.equal(m.template_id.split(".")[1], slug, "the folder is the template's slug");
    assert.match(m.template_version, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/);
    assert.equal(m.niche, "ecommerce_ops");
    assert.equal(m.title, want.title);
    assert.ok(m.title.length <= 24, "a sidebar label is at most 24 characters");
    assert.equal(m.scope, "project");
    assert.equal(m.layout, "full", "a split-pane View fills the frame");
    assert.ok(ICON_NAMES.includes(m.icon), `icon ${m.icon} is one of the approved View icons`);
    assert.match(m.workflow_id, /^ecommerce_ops\.[a-z][a-z0-9_]*$/);
    assert.ok(m.summary.length > 0 && m.summary.length <= 200);
    assert.ok(m.contracts.length >= 1 && m.contracts.length <= 8);
    const seen = new Set();
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), SLOT_KEYS, c.slot);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(!seen.has(c.slot), `slot ${c.slot} once`);
      seen.add(c.slot);
      assert.ok(FROZEN.includes(c.contract), `${c.contract} is a frozen day-0 major`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store", "a project View falls back to the project's Kept-in-Pill store");
    }
    assert.deepEqual([...new Set(m.contracts.map((c) => c.contract))].sort(), want.contracts);
  });

  test(`${slug}: sample.json holds each slot's rows in its contract's exact shape, dated and deterministic`, () => {
    const text = read(slug, "sample.json");
    assert.ok(Buffer.byteLength(text) < 1024 * 1024, "under the 1 MiB dataset ceiling");
    const s = JSON.parse(text);
    assert.match(s.as_of, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);
    const m = json(slug, "manifest.json");
    assert.deepEqual(Object.keys(s.slots).sort(), m.contracts.map((c) => c.slot).sort(), "one row list per declared slot");
    for (const c of m.contracts) {
      const rows = s.slots[c.slot];
      assert.ok(Array.isArray(rows) && rows.length > 0 && rows.length <= 100, `${c.slot}: one list page of rows`);
      const ids = new Set();
      for (const r of rows) {
        assert.match(r.id, /^[A-Za-z0-9._:\/-]{1,64}$/, `${c.slot}: an opaque row id`);
        assert.ok(!ids.has(r.id), `${c.slot}: ${r.id} once`);
        ids.add(r.id);
        assert.equal(typeof r.rev, "string");
        assert.ok(Buffer.byteLength(JSON.stringify(r)) <= 64 * 1024);
        if (c.contract === "storage.table@1") {
          assert.deepEqual(Object.keys(r).sort(), ["cells", "id", "rev"]);
          const cells = Object.entries(r.cells);
          assert.ok(cells.length <= 64, `${r.id}: at most 64 cells`);
          for (const [k, v] of cells) {
            assert.match(k, /^[a-z][a-z0-9_]{0,31}$/, `${r.id}: cell ${k}`);
            assert.ok(v === null || ["boolean", "number"].includes(typeof v) || (typeof v === "string" && Buffer.byteLength(v) <= 4096), `${r.id}.${k} is a scalar`);
          }
          assert.equal(typeof r.cells.row, "string", `${r.id}: says what kind of row it is`);
        } else if (c.contract === "work.items@1") {
          assert.deepEqual(Object.keys(r).sort(), ["id", "rev", "state", "title"]);
          assert.ok(r.title.length > 0 && Buffer.byteLength(r.title) <= 512);
          assert.ok(WORK_STATES.includes(r.state), `${r.id}: ${r.state}`);
        }
      }
    }
    assert.doesNotMatch(text, /\b(?:thr|prj|out|itm|spg|del)_[0-9A-HJKMNP-TV-Z]{26}\b/, "no real Pill ids in sample data");
    assert.deepEqual(Object.keys(s.links).sort(), ["discussion", "outcome"], "the discussion and outcome it belongs to, by title");
    for (const t of Object.values(s.links)) assert.ok(typeof t === "string" && t.length > 0 && t.length <= 120);
  });

  test(`${slug}: the bundle passes the kit's publish lint and keeps Direction A's floors`, () => {
    const html = read(slug, "index.html");
    assert.deepEqual(lintPage(html), [], "0 findings on every publish-lint rule");
    const style = html.slice(html.indexOf("<style>"), html.indexOf("</style>"));
    assert.ok(html.startsWith('<main class="u-page eo" id="eo" data-layout="'), "one u-page root");
    assert.ok(Buffer.byteLength(html) < 2 * 1024 * 1024);
    assert.equal(html.match(/<script>/g).length, 1, "one inline script");
    assert.doesNotMatch(html, /<h1\b/i);
    assert.doesNotMatch(style, /#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(/, "no raw colour in the styles");
    assert.doesNotMatch(html, /border-radius:\s*(?:50%|999px|9999px)/, "no round status dots or pills");
    assert.doesNotMatch(html, /\borange\b|--u-ok\b/i, "achromatic: no orange, no success green");
    assert.doesNotMatch(html, /box-shadow|linear-gradient|radial-gradient|backdrop-filter/);
    assert.doesNotMatch(style, /(?:^|[;{\s])border:\s*1px|inset 0 0 0 1px|outline:\s*1px solid/, "no 1px box outlines: surfaces part by tone steps and hairlines");
    assert.doesNotMatch(style, /border-radius:\s*(?:[1-5]px|var\(--u-r-s\))/, "no square controls: controls are the kit's pills, containers 12px");
    for (const cls of ["u-insp", "u-insp-head", "u-insp-meta", "u-insp-title", "u-insp-acts", "u-insp-sec", "u-insp-lab", "u-insp-kv", "u-insp-links", "u-insp-link"]) assert.ok(html.includes(`"${cls}`) || html.includes(` ${cls}"`) || html.includes(` ${cls} `), `uses the kit's .${cls}`);
    assert.match(html, /button\("Discuss", "pri"/, "one strong action: Discuss");
    assert.match(html, /button\("[^"]+", "quiet"/, "every other action is a ghost: an icon and words, no fill, no outline");
    assert.doesNotMatch(html, /button\("[^"]*", "(?:soft|line)\b/, "no filled or outlined secondary button");
    assert.match(style, /\.u-filterbar-q > \.u-input \{[^}]*border-color: transparent;[^}]*background: var\(--u-panel\)/, "search is a flat tone step, never an outlined box");
    assert.match(html, /font-variant-numeric:\s*tabular-nums/, "tabular numerals");
    assert.match(html, /\.eo\[data-narrow\][^{]*\{[^}]*min-height:\s*44px/, "44px targets on a phone");
    assert.doesNotMatch(html, /\.u-input \{[^}]*font-size:\s*16px/, "a phone's fields keep the kit's type");
    const doc = html.replace(/<style>[\s\S]*?<\/style>|<script>[\s\S]*?<\/script>/g, "").replace(/<[^>]*>/g, "");
    assert.doesNotMatch(doc, /[^\s<>]/, "everything drawn comes from the script: no static prose");
  });

  test(`${slug}: the bundle's preview data is its sample.json, and it reads and writes only its declared slots`, () => {
    const html = read(slug, "index.html");
    const m = json(slug, "manifest.json");
    const slots = slotsOf(m);
    const inlined = /\nvar SAMPLE = \/\*sample:begin\*\/(.*)\/\*sample:end\*\/;\n/.exec(html);
    assert.ok(inlined, "sample.json is inlined as SAMPLE between its markers");
    assert.deepEqual(JSON.parse(inlined[1]), json(slug, "sample.json"), "inlined preview data equals sample.json");
    const script = html.slice(html.indexOf("<script>"), html.indexOf("</script>"));
    for (const call of ["pill.ready()", "pill.discuss(", "pill.ui.splitPane(", "pill.ui.filterBar(", "pill.contract.call(", "pill.store.set(", "pill.export.csv(", "pill.clipboard.write(", "pill.menu("]) assert.ok(script.includes(call), call);
    assert.doesNotMatch(script, /navigator\.clipboard|localStorage|fetch\(|XMLHttpRequest|WebSocket/);
    const declared = [...script.matchAll(/\{ slot: "([a-z_]+)"/g)].map((x) => x[1]).sort();
    assert.deepEqual(declared, Object.keys(slots).sort(), "SLOTS names every declared slot and nothing else");
    assert.match(script, /SLOTS\.forEach\(function \(s\) \{ try \{ pill\.contract\.subscribe\(s\.slot/, "follows every slot");
    for (const [name, sl] of Object.entries(slots)) if (sl.optional) assert.match(script, new RegExp(`slot: "${name}"[^}]*optional: true`), `${name} is read as optional`);
    const writes = [...script.matchAll(/(?:write|pill\.contract\.call)\("([a-z_]+)", "(set_state|patch|put|move|triage|rename|mark_read)"/g)].map((x) => [x[1], x[2]]);
    for (const [slot, op] of writes) {
      assert.ok(slots[slot], `${slot} is declared`);
      assert.equal(slots[slot].mode, "read_write", `${slot} is written (${op}), so it is read_write`);
      assert.equal(op === "set_state", slots[slot].contract === "work.items@1", `${op} belongs to ${slots[slot].contract}`);
    }
    for (const [name, s] of Object.entries(slots)) if (s.mode === "read_only") assert.ok(!writes.some((w) => w[0] === name), `${name} is read only and never written`);
    if (writes.length) assert.match(script, /expectedRev/, "writes name the revision they read");
    else assert.ok(m.contracts.every((c) => c.mode === "read_only"), "a View that never writes binds read only");
    assert.match(script, /pill\.contract\.call\(slot, "list", input\)/);
    assert.match(script, /var input = \{ limit: 100 \}/, "a list asks at most 100 rows, the most one call gives, and pages on");
    assert.match(script, /pill\.data\.list\(collection/, "linked discussion and outcome found by title");
    for (const m2 of script.matchAll(/pill\.contract\.call\("([a-z_]+)", "([a-z_]+)", \{([^}]*)\}/g)) if (m2[2] !== "list") assert.match(m2[3], /\bid:/, `${m2[1]}.${m2[2]} names its row's id in its input`);
    for (const m2 of script.matchAll(/write\("([a-z_]+)", "([a-z_]+)", \{([^}]*)\}/g)) assert.match(m2[3], /\bid:/, `${m2[1]}.${m2[2]} names its row's id in its input`);
  });

  test(`${slug}: Discuss hands Pill a prefilled brief within pill.discuss's caps, never a sent message`, () => {
    const script = read(slug, "index.html");
    const at = script.indexOf("brief({");
    assert.ok(at > 0, "a brief object");
    const brief = script.slice(at, at + 1600);
    for (const k of ["title:", "subject:", "kind:", "facts:", "instruction:", "prompt:"]) assert.ok(brief.includes(k), k);
    assert.doesNotMatch(script, /thread\.send/, "the View never sends for the member");
    for (const m of script.matchAll(/pill\.call\("([^"]+)"/g)) assert.equal(m[1], "record.rows", "its only host call is a read");
  });
}

test("the shared queue, inspector and phone chrome are one set of rules across the three Views", () => {
  // Each View says the shared rules first, then its own under a comment with its name.
  const base = read("exceptions", "index.html").match(/<style>\n\/\*[^\n]*\*\/\n([\s\S]*?)\n\/\* Exceptions: /)[1];
  assert.ok(base.length > 4000);
  for (const slug of ["stock_cover", "inbound_shipments"]) assert.ok(read(slug, "index.html").includes(base), `${slug} shares the queue and inspector styles`);
});

test("the three Views share a project's Kept-in-Pill store (one `default` namespace per contract) without colliding", () => {
  const kinds = {};
  const ids = {};
  for (const slug of Object.keys(VIEWS)) {
    const m = json(slug, "manifest.json");
    const s = json(slug, "sample.json");
    kinds[slug] = new Set();
    for (const c of m.contracts) {
      for (const r of s.slots[c.slot]) {
        (ids[c.contract] = ids[c.contract] || []).push(r.id);
        if (r.cells) kinds[slug].add(r.cells.row);
      }
    }
    const script = read(slug, "index.html");
    const branched = new Set([...script.matchAll(/c\.row === "([a-z_]+)"/g)].map((x) => x[1]));
    assert.deepEqual([...branched].sort(), [...kinds[slug]].sort(), `${slug} reads only its own row kinds`);
  }
  const all = Object.values(kinds).flatMap((k) => [...k]);
  assert.equal(new Set(all).size, all.length, "no row kind is two Views'");
  for (const [contract, list] of Object.entries(ids)) assert.equal(new Set(list).size, list.length, `${contract}: no row id is two Views'`);
  assert.match(read("exceptions", "index.html"), /\(cases \|\| \[\]\)\.filter\(function \(w\) \{ return w && w\.id && !!byCase\[w\.id\]; \}\)/, "Exceptions shows only the work items an exception row names");
});

// ------------------------------------------------------------------------------------------------ behaviour
// Each bundle run as the frame runs it (`vm`, a small stand-in DOM, a `pill` that answers like the bridge): the figures
// its sample computes, every record's Discuss brief held to DISCUSS_MOST, and the live path (paging, writes and their
// outcomes, sticky reloads) against a contract stub that refuses what proto refuses (`limit` over 100).

import vm from "node:vm";

const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };
/** As the bridge's `discuss` case: a part out of bounds, empty or not text is refused, never trimmed. `context` is refused
 *  here too: the host drops it (views/discuss.ts), so a View says what matters in its facts and instruction. */
function briefRefusal(b) {
  const one = (v, n) => typeof v === "string" && v.length <= n && v.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ").trim() !== "";
  if (!b || typeof b !== "object") return "not an object";
  const extra = Object.keys(b).filter((k) => !["title", "subject", "kind", "facts", "instruction", "prompt"].includes(k));
  if (extra.length) return `keys ${extra}`;
  if (!one(b.title, DISCUSS_MOST.title)) return `title ${JSON.stringify(b.title)}`;
  for (const k of ["subject", "kind", "prompt", "instruction"]) if (b[k] !== undefined && !one(b[k], DISCUSS_MOST[k])) return `${k} (${String(b[k]).length})`;
  if (b.facts !== undefined) {
    if (!Array.isArray(b.facts) || b.facts.length > DISCUSS_MOST.facts) return "facts count";
    for (const p of b.facts) if (!Array.isArray(p) || p.length !== 2 || !one(p[0], DISCUSS_MOST.fact) || !one(p[1], DISCUSS_MOST.fact)) return `fact ${JSON.stringify(p)}`;
  }
  return null;
}

class N {
  constructor(tag, doc) { this.tagName = String(tag).toUpperCase(); this.ownerDocument = doc; this.children = []; this.attrs = {}; this.className = ""; this.ls = {}; this._t = ""; this.value = ""; this.disabled = false; this.tabIndex = -1; this.parent = null; }
  append(...ns) { for (const n of ns) { const c = typeof n === "string" ? Object.assign(new N("#text", this.ownerDocument), { _t: n }) : n; c.parent = this; this.children.push(c); } }
  setAttribute(k, v) { this.attrs[k] = String(v); if (k === "class") this.className = String(v); }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  removeAttribute(k) { delete this.attrs[k]; }
  addEventListener(t, f) { (this.ls[t] = this.ls[t] || []).push(f); }
  get lastChild() { return this.children[this.children.length - 1] ?? null; }
  set textContent(v) { this.children = []; this._t = String(v); }
  get textContent() { return this._t + this.children.map((c) => c.textContent).join(""); }
  get classes() { return this.className.split(/\s+/).filter(Boolean); }
  matches(sel) { return sel.startsWith(".") && this.classes.includes(sel.slice(1)); }
  querySelectorAll(sel) { const out = []; const walk = (n) => { for (const c of n.children) { if (c.matches(sel)) out.push(c); walk(c); } }; walk(this); return out; }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  closest() { return null; }
  focus() {} scrollIntoView() {} scrollTo() {}
  click() { for (const f of this.ls.click ?? []) f({ stopPropagation() {}, preventDefault() {}, target: this }); }
}

/** Runs a View's bundle; `contract(slot, op, input, opts)` answers its slots (left out: nothing serves them). */
async function mount(slug, { contract = null, select = null, store = {}, records = {} } = {}) {
  const html = read(slug, "index.html");
  const script = html.slice(html.indexOf("<script>") + 8, html.lastIndexOf("</script>"));
  const doc = { activeElement: null, addEventListener() {} };
  const ids = {};
  for (const m of html.matchAll(/id="([\w-]+)"/g)) ids[m[1]] = Object.assign(new N("div", doc), { id: m[1] });
  Object.assign(doc, { createElement: (t) => new N(t, doc), createElementNS: (_, t) => new N(t, doc), createTextNode: (t) => Object.assign(new N("#text", doc), { _t: String(t) }), getElementById: (id) => ids[id] ?? null });
  const seen = { toasts: [], briefs: [], calls: [], sets: [], over: [], subs: {} };
  const pill = {
    ui: {
      splitPane: (el) => ({ show: (w) => el.setAttribute("data-show", w), update() {} }),
      filterBar: () => ({ update() {} }),
      timeline: (el, o) => el.append(o.events.map((e) => `${e.at} ${e.title}`).join("\n")),
    },
    ready() {},
    toast: (m) => { assert.ok(typeof m === "string" && m.length <= 200, `toast within 200: ${m}`); seen.toasts.push(m); return Promise.resolve(); },
    discuss: (b) => { seen.briefs.push(b); return Promise.resolve(); },
    select: (o) => Promise.resolve(select ? select(o) : null),
    menu: () => Promise.resolve(null),
    confirm: () => Promise.resolve(true),
    open: () => Promise.resolve(),
    export: { csv: () => Promise.resolve() },
    clipboard: { write: () => Promise.resolve(true) },
    store: {
      get: (k) => Promise.resolve({ value: store[k] }),
      set: (k, v, o) => { seen.sets.push({ k, v: JSON.parse(JSON.stringify(v)), o }); store[k] = v; return Promise.resolve(); },
    },
    call: (tool, args) => {
      if (tool !== "record.rows") return Promise.reject(new Error("unknown"));
      return Promise.resolve({ tool, read: true, answer: { rows: (records[args.collection] ?? []).slice(0, args.limit ?? 100), next_cursor: null } });
    },
    contract: {
      call: (slot, op, input, opts) => {
        seen.calls.push({ slot, op, input: JSON.parse(JSON.stringify(input ?? {})), opts: JSON.parse(JSON.stringify(opts ?? {})) });
        if (op === "list" && (typeof input?.limit !== "number" || input.limit < 1 || input.limit > 100)) { seen.over.push(input); return Promise.resolve({ ok: false, code: "invalid" }); }
        return Promise.resolve(contract ? contract(slot, op, input ?? {}, opts ?? {}) : { ok: false, code: "unavailable" });
      },
      subscribe: (slot, cb) => { (seen.subs[slot] = seen.subs[slot] || []).push(cb); return () => {}; },
    },
  };
  const ctx = { document: doc, pill, innerWidth: 1440, addEventListener() {}, setTimeout, clearTimeout, console, Intl, Date: SampleDate, Math, JSON, Promise, Array, Object, String, Number, isFinite, parseFloat, parseInt, RegExp, Error };
  vm.runInNewContext(script, ctx, { filename: `${slug}/index.html` });
  const settle = async (ms = 40) => { for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, ms / 8)); };
  await settle();
  const rowsEl = () => ids["eo-rows"].querySelectorAll(".eo-row");
  const api = {
    ids, seen, settle,
    rows: () => rowsEl().map((li) => ({ id: li.getAttribute("data-id"), text: li.textContent })),
    row: (id) => rowsEl().find((li) => li.getAttribute("data-id") === id) ?? null,
    open: (id) => { const li = api.row(id); assert.ok(li, `row ${id}`); li.click(); return ids["eo-insp"].textContent; },
    press: (label) => { const b = ids["eo-insp"].querySelector(".u-insp-acts").children.find((c) => c.textContent.trim() === label || c.textContent.trim().startsWith(label)); assert.ok(b, `button ${label}`); b.click(); },
    text: (id) => ids[id].textContent,
    emit: (slot) => (seen.subs[slot] ?? []).forEach((cb) => cb({ seq: 1, kind: "invalidate" })),
  };
  return api;
}
/** What a track draws, in order: each fill or pin's kind with where it starts and how wide it is, in per cent. */
const marks = (root) => { const out = []; const walk = (n) => { for (const c of n.children) { const k = c.getAttribute("data-k"); if (c.tagName === "I" && k && k !== "all") { const s = c.getAttribute("style") ?? ""; out.push([k, Number(/inset-inline-start:([\d.]+)%/.exec(s)?.[1]), Number(/width:([\d.]+)%/.exec(s)?.[1] ?? NaN)]); } walk(c); } }; walk(root); return out; };
const near = (a, b) => Math.abs(a - b) < 0.02;
const W = (id, title, state, rev = "1") => ({ id, rev, title, state });
const T = (id, cells, rev = "1") => ({ id, rev, cells });

test("behaviour · Exceptions on its sample: urgency order, the at-risk total, and every record's brief within DISCUSS_MOST", async () => {
  const v = await mount("exceptions");
  const rows = v.rows();
  assert.equal(rows.length, 12, "12 open exceptions");
  assert.deepEqual(rows.slice(0, 4).map((r) => r.id), ["EXC-2029", "EXC-2038", "EXC-2040", "EXC-2041"], "overdue, then due today, then by days left");
  assert.match(v.text("eo-src"), /At risk \$1,341\.50/);
  assert.match(v.text("eo-src"), /Sample/);
  for (const r of rows) { v.open(r.id); v.press("Discuss"); }
  assert.equal(v.seen.briefs.length, 12);
  for (const b of v.seen.briefs) assert.equal(briefRefusal(b), null, b.title);
  assert.equal(v.seen.over.length, 0, "no list over 100");
});

test("behaviour · Exceptions live: paging, same-day money order past $999, clipped briefs, live owners, write outcomes and sticky reloads", async () => {
  const long = "Chargeback ".repeat(60);
  const cases = [W("C-1", "Small claim", "open"), W("C-2", long, "open"), W("C-3", "Mid dispute", "open"), W("OTHER", "Someone else's task", "open")];
  const facts = [
    T("f-1", { row: "exception", case: "C-1", kind: "claim", amount_minor: 150000, currency: "USD", due: "2027-03-01", owner: "Dana" }),
    T("f-2", { row: "exception", case: "C-2", kind: "dispute", amount_minor: 500000, currency: "USD", due: "2027-03-01", owner: "Eli", next: "x".repeat(4000) }),
    T("f-3", { row: "exception", case: "C-3", kind: "dispute", amount_minor: 120000, currency: "JPY", due: "2027-03-05", owner: null }),
  ];
  let failing = null, writes = [];
  const answer = { patch: { ok: true, rev: "2" } };
  const v = await mount("exceptions", {
    select: (o) => o.options[0],
    contract: (slot, op, input) => {
      if (op === "list") {
        if (failing) return failing;
        const all = slot === "cases" ? cases : facts;
        const at = input.cursor ? Number(input.cursor) : 0;
        const page = all.slice(at, at + 2);
        return { ok: true, data: { items: page, next: at + 2 < all.length ? String(at + 2) : null } };
      }
      writes.push({ slot, op, input });
      return answer[op] ?? { ok: true, rev: "2" };
    },
  });
  await v.settle(200);
  const lists = v.seen.calls.filter((c) => c.op === "list");
  assert.ok(lists.some((c) => c.input.cursor), "follows `next`");
  assert.ok(lists.every((c) => c.input.limit <= 100));
  assert.deepEqual(v.rows().map((r) => r.id), ["C-2", "C-1", "C-3"], "same day: $5,000 before $1,500; the shared work item not shown");
  assert.match(v.text("eo-src"), /Live/);
  assert.match(v.text("eo-src"), /\$6,500\.00 · ¥120,000/, "totals per currency, JPY with no minor digits");
  v.open("C-2"); v.press("Discuss");
  const b = v.seen.briefs.at(-1);
  assert.equal(briefRefusal(b), null);
  assert.ok(b.title.length <= 120 && b.title.endsWith("…"));
  // Assign offers the live owners, never the sample's people, and writes the row id with a fresh key and the rev read.
  let offered = null;
  v.seen.calls.length = 0;
  const pick = (o) => { offered = o.options.map((x) => x.label); return o.options.find((x) => x.label === "Unassigned"); };
  const v2 = await mount("exceptions", { select: pick, contract: (s, op, input) => (op === "list" ? { ok: true, data: { items: s === "cases" ? cases : facts, next: null } } : (writes.push({ s, op, input }), { ok: true, rev: "9" })) });
  await v2.settle(120);
  v2.open("C-1"); v2.press("Assign"); await v2.settle(80);
  assert.deepEqual(JSON.parse(JSON.stringify(offered)), ["Dana", "Eli", "Unassigned"]);
  const w = v2.seen.calls.find((c) => c.op === "patch");
  assert.deepEqual(w.input, { id: "f-1", cells: { owner: null } }, "Unassigned clears the cell");
  assert.equal(w.opts.expectedRev, "1");
  assert.ok(w.opts.key && w.opts.key !== "f-1" && w.opts.key !== "C-1", "a fresh idempotency key");
  // Outcomes: denied says so; conflict and unknown outcome list again.
  for (const [code, words] of [["denied", /Not yours/], ["conflict", /Changed elsewhere/], ["unknown_outcome", /May have saved/]]) {
    answer.patch = { ok: false, code };
    const before = v.seen.calls.filter((c) => c.op === "list").length;
    v.open("C-3"); v.press("Assign"); await v.settle(120);
    assert.match(v.seen.toasts.at(-1), words, code);
    if (code !== "denied") assert.ok(v.seen.calls.filter((c) => c.op === "list").length > before, `${code} lists again`);
  }
  // A failing reload keeps the live rows (never the sample), and a later good one lands.
  failing = { ok: false, code: "rate_limited", retryAfterMs: 5 };
  v.emit("cases"); v.emit("facts"); v.emit("cases");
  await v.settle(120);
  assert.equal(v.rows().length, 3, "still the live rows");
  assert.match(v.text("eo-src"), /Live/);
  failing = null;
  await v.settle(200);
  assert.equal(v.rows().length, 3);
  assert.equal(v.seen.over.length, 0);
});

test("behaviour · Exceptions: a bound slot that starts empty is followed, and its first rows switch the View to live", async () => {
  let items = [];
  const v = await mount("exceptions", { contract: (s, op) => (op === "list" ? { ok: true, data: { items: s === "cases" ? items : items.length ? [T("f", { row: "exception", case: "N-1", kind: "shipping", due: "2027-01-01" })] : [], next: null } } : { ok: true }) });
  await v.settle(80);
  assert.match(v.text("eo-src"), /Sample/, "empty slot: the sample, labelled so");
  assert.ok(v.seen.subs.cases?.length && v.seen.subs.facts?.length, "subscribed even while empty");
  items = [W("N-1", "New parcel problem", "open")];
  v.emit("cases"); await v.settle(300);
  assert.deepEqual(v.rows().map((r) => r.id), ["N-1"]);
  assert.match(v.text("eo-src"), /Live/);
});

test("behaviour · Stock Cover on its sample: day 0 is charged, cover and stockout per position, absolute draft dates, briefs", async () => {
  const v = await mount("stock_cover");
  const r = (id) => v.row(id).textContent;
  assert.match(r("p-06"), /Cover 12 d/, "CF-600 Brooklyn: 6 at 0.5/d");
  assert.match(r("p-06"), /Out Jan 2/);
  assert.match(r("p-08"), /Cover 9 d/, "GR-HAND Reno: 9 at 1/d");
  assert.match(r("p-08"), /Out Dec 30/);
  assert.match(r("p-04"), /Out Dec 28/, "FP-100 Reno runs out before its Dec 30 receipt");
  assert.match(r("p-10"), /Demand missing/);
  // Five, with day 0 charged: GR-HAND Leeds (22 at 1.5/d) is at -0.5 on day 14, a day before its Jan 5 receipt.
  assert.match(v.text("eo-kpis"), /5Out before lead time/);
  assert.match(r("p-07"), /Out Jan 4/);
  assert.equal(v.rows()[0].id, "p-04");
  for (const row of v.rows()) { v.open(row.id); v.press("Discuss"); }
  for (const b of v.seen.briefs) assert.equal(briefRefusal(b), null, b.title);
  v.open("p-01"); v.press("Draft receipt"); await v.settle();
  const set = v.seen.sets.at(-1);
  const added = set.v["p-01"].added[0];
  assert.match(added.due, /^\d{4}-\d{2}-\d{2}$/, "a draft keeps its own date");
  assert.equal(added.due, "2026-12-31", "lead 10 d from Dec 21");
  assert.equal(added.off, undefined);
  assert.deepEqual(JSON.parse(JSON.stringify(set.o)), { scope: "member" }, "drafts are the member's own");
});

test("behaviour · Inbound Shipments on its sample: each receipt once, unit mismatch, unmatched, KPIs that are not the tabs, briefs", async () => {
  const v = await mount("inbound_shipments");
  assert.match(v.row("PO-1048/1").textContent, /44 \/ 60 ea/);
  assert.match(v.open("PO-1048/1"), /Duplicate.*GR-5501 counted once/);
  assert.match(v.row("PO-1053/1").textContent, /0 \/ 50 ea/);
  assert.match(v.open("PO-1053/1"), /Unit mismatch/);
  assert.match(v.row("GR-5550").textContent, /Unmatched/);
  const k = v.text("eo-kpis");
  assert.match(k, /456 eaOpen units/);
  assert.match(k, /9 dLongest late/);
  assert.match(k, /1Unmatched receipts/);
  assert.match(k, /Dec 23Next arrival/);
  assert.doesNotMatch(k, /Overdue|Flags|Complete/, "no tab repeated in the strip");
  for (const row of v.rows()) { v.open(row.id); v.press("Discuss"); }
  for (const b of v.seen.briefs) assert.equal(briefRefusal(b), null, b.title);
});

test("behaviour · Inbound live: line receipts with no shipment close it, and an ETA draft never hides the source's lateness", async () => {
  const lines = [
    T("l1", { row: "po_line", line: "PO-9/1", supplier: "Acme", sku: "A", name: "Widget", unit: "ea", ordered: 10, site: "Leeds", eta: "2026-12-01" }),
    T("s1", { row: "po_shipment", shipment: "S-1", line: "PO-9/1", qty: 10, site: "Leeds", eta: "2026-12-01" }),
    T("r1", { row: "po_receipt", line: "PO-9/1", qty: 6, unit: "ea", site: "Leeds", at: "2026-12-02T10:00:00Z" }),
    T("r2", { row: "po_receipt", line: "PO-9/1", qty: 4, unit: "ea", site: "Leeds", at: "2026-12-03T10:00:00Z" }),
    T("l2", { row: "po_line", line: "PO-9/2", supplier: "Acme", sku: "B", name: "Gadget", unit: "ea", ordered: 5, site: "Leeds", eta: "2026-12-01" }),
    T("s2", { row: "po_shipment", shipment: "S-2", line: "PO-9/2", qty: 5, site: "Leeds", eta: "2026-12-01" }),
  ];
  const store = { ecommerce_ops_inbound_shipments_v2: { etas: { "S-2": { eta: "2099-01-01", from: "2026-12-01" } } } };
  const v = await mount("inbound_shipments", { store, contract: (s, op) => (op === "list" ? { ok: true, data: { items: s === "lines" ? lines : [], next: null } } : { ok: true }) });
  await v.settle(120);
  assert.match(v.row("PO-9/1").textContent, /10 \/ 10 ea/);
  assert.match(v.row("PO-9/1").textContent, /Complete/, "receipts without a shipment allocated to it: not late");
  assert.match(v.open("PO-9/1"), /Receipts without a shipment · 2/);
  assert.match(v.row("PO-9/2").textContent, /d late/, "a draft ETA leaves the source's lateness in place");
  assert.match(v.open("PO-9/2"), /draft Jan 1/);
});

test("behaviour · Exceptions goes live from its own table only, never from the project's shared work items (invariant 10)", async () => {
  const v = await mount("exceptions", { contract: (s, op) => (op === "list" ? { ok: true, data: { items: s === "cases" ? [W("X-1", "Another View's task", "open")] : [], next: null } } : { ok: true }) });
  await v.settle(120);
  assert.match(v.text("eo-src"), /Sample/, "a shared work item alone is not this View's data");
  assert.equal(v.rows().length, 12, "the sample, whole");
});

test("behaviour · Exceptions keeps each slot's last live rows when that slot's read fails, and reads it again (invariant 9)", async () => {
  const cases = [W("C-1", "Parcel stuck", "open")];
  const facts = [T("f-1", { row: "exception", case: "C-1", kind: "shipping", due: "2027-02-01", amount_minor: 1000, currency: "USD", owner: "Dana" })];
  let casesFail = null, caseReads = 0;
  const v = await mount("exceptions", { contract: (s, op) => {
    if (op !== "list") return { ok: true };
    if (s === "cases") { caseReads++; if (casesFail) return casesFail; return { ok: true, data: { items: cases, next: null } }; }
    return { ok: true, data: { items: facts, next: null } };
  } });
  await v.settle(150);
  assert.deepEqual(v.rows().map((r) => r.id), ["C-1"]);
  casesFail = { ok: false, code: "unavailable" };
  facts[0] = T("f-1", { row: "exception", case: "C-1", kind: "shipping", due: "2027-02-01", amount_minor: 2500, currency: "USD", owner: "Dana" }, "2");
  const before = caseReads;
  v.emit("facts");
  await v.settle(600);
  assert.deepEqual(v.rows().map((r) => r.id), ["C-1"], "the work item kept from the last good read");
  assert.match(v.row("C-1").textContent, /\$25\.00/, "the slot that answered is replaced");
  assert.ok(caseReads >= before + 2, "the failed slot is read again on its own");
  casesFail = null;
  await v.settle(1500);
  assert.match(v.text("eo-src"), /Live/);
});

test("behaviour · Exceptions groups the queue by deadline with each group's money, and counts the proof a case has", async () => {
  const v = await mount("exceptions");
  const groups = v.ids["eo-rows"].querySelectorAll(".eo-group").map((g) => g.textContent);
  assert.deepEqual(groups, ["Overdue1$234.00", "Due in 48 h3$289.50", "Later8$818.00"], "the summary's own buckets, their totals adding up to the $1,341.50 at risk");
  const segs = (n) => n.querySelector(".eo-segs")?.children.map((i) => (i.hasAttribute("data-on") ? 1 : 0)) ?? null;
  assert.deepEqual(segs(v.row("EXC-2029")), [1, 1, 0], "two of the three papers UPS asked for");
  assert.equal(segs(v.row("EXC-2038")), null, "a parcel with no proof asked for shows none");
  // A narrow line hides the middots: every fact is an element of its own, or two of them would run together.
  assert.deepEqual(v.ids["eo-attn"].querySelector(".eo-attn-w").children.map((c) => [c.tagName, c.textContent]), [["SPAN", "Carrier claim, crushed in transit"], ["SPAN", " · "], ["SPAN", "$234.00"], ["SPAN", " · "], ["SPAN", "Invoice copy from supplier"]]);
  const text = v.open("EXC-2029");
  assert.match(text, /Day 12 of 11/, "a day past the claim's window");
  assert.match(text, /2 of 3 attachedSupplier invoiceMissing/, "what is missing comes first");
  assert.ok(marks(v.ids["eo-insp"]).some((m) => m[0] === "late"), "the day over is drawn");
  v.press("Discuss");
  const b = v.seen.briefs.at(-1);
  assert.match(b.instruction, /\n\nEvents, newest first\nDec 20 00:00 · Claim window passed \(No invoice yet\)/, "the events are in the words the member reads");
});

test("behaviour · Stock Cover draws each position's days of stock, its lead time and what lands when", async () => {
  const v = await mount("stock_cover");
  const D = 43;
  // FP-100 Reno: 44 at 6 a day is out on day 7, 120 land on day 9 (its lead time) and last to day 26.
  const run = marks(v.row("p-04").querySelector(".sc-run"));
  assert.deepEqual(run.map((m) => m[0]), ["ink", "mid", "mark", "cut"]);
  assert.ok(near(run[0][1], 0) && near(run[0][2], (7 / D) * 100), "ink to the stockout");
  assert.ok(near(run[1][1], (9 / D) * 100), "stock again from the day the receipt lands");
  assert.ok(near(run[2][1], (9 / D) * 100), "the lead time's mark");
  assert.ok(near(run[3][1], (7 / D) * 100), "cut in the fault ink where stock ends short of it");
  assert.match(v.row("p-04").textContent, /\+120/);
  const covered = v.rows().filter((r) => /Covered/.test(r.text)).map((r) => v.row(r.id));
  assert.ok(covered.length && covered.every((li) => !marks(li).some((m) => m[0] === "cut")), "nothing in the fault ink on a covered one");
  assert.deepEqual(marks(v.row("p-10")), [], "a missing input draws no projection");
  v.open("p-01"); v.press("Discuss");
  assert.match(v.seen.briefs.at(-1).instruction, /\n\nReceipts\nDec 24 · 8 units · PO-1042 · confirmed\nJan 9 · 100 units · PO-1061$/, "the receipts are in the words the member reads");
});

test("behaviour · Inbound shows a shipment's legs from the days its source gave, and only those", async () => {
  const v = await mount("inbound_shipments");
  const legs = () => v.ids["eo-insp"].querySelectorAll(".in-legs").map((ol) => ol.children.map((li) => li.children.slice(1).map((c) => c.textContent).join(" ")));
  v.open("PO-1042/1");
  assert.deepEqual(legs()[1], ["Shipped Dec 12", "Customs Held Dec 18", "ETA Dec 19", "Received 0 of 40"]);
  v.open("PO-1051/1");
  assert.deepEqual(legs()[0], ["Shipped Dec 20", "ETA Dec 27", "Received 0 of 144"], "no customs on a domestic one");
  v.open("PO-1042/1"); v.press("Discuss");
  const said = v.seen.briefs.at(-1).instruction;
  assert.match(said, /\n\nFlags\nOverdue: SH-889/);
  assert.match(said, /SH-889 · 40 ea · DHL Freight · shipped Dec 12 · customs held Dec 18 · ETA Dec 19 · received 0/);
  // A source that names neither dispatch nor customs, or a word that is no customs state: the ETA and what arrived.
  const lines = [
    T("l1", { row: "po_line", line: "PO-9/1", supplier: "Acme", sku: "A", name: "Widget", unit: "ea", ordered: 10, site: "Leeds", eta: "2099-01-04" }),
    T("s1", { row: "po_shipment", shipment: "S-1", line: "PO-9/1", qty: 10, site: "Leeds", eta: "2099-01-04", customs: "constructor", shipped_on: "soon" }),
  ];
  const live = await mount("inbound_shipments", { contract: (s, op) => (op === "list" ? { ok: true, data: { items: s === "lines" ? lines : [], next: null } } : { ok: true }) });
  await live.settle(120);
  live.open("PO-9/1");
  assert.deepEqual(live.ids["eo-insp"].querySelector(".in-legs").children.map((li) => li.children.slice(1).map((c) => c.textContent).join(" ")), ["ETA Jan 4", "Received 0 of 10"]);
});
