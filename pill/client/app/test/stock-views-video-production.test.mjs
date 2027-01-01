// Built-in Views for Video & Audio Production (`itm_01MACW008GRCMM5MA5TFBSZD27`, wiki `niches/views-pass3-group-a`):
// Selects Board, Caption Timing and Delivery Matrix, each a stock View package under
// `crates/hub/stock_views/video_production/<slug>/` (manifest.json, index.html, sample.json). Held here: each manifest's
// closed shape (wiki convention waves/active #45218: frozen F2 contracts, an approved icon, project scope with the
// project store behind every slot); each bundle passing the page lint with nothing banned in it (no box outlines, no
// raw colour, no baked ids), embedding its own sample.json word for word between its `sample:begin`/`sample:end`
// markers and reading only the slots its manifest declares; and each sample carrying the scenario the View is built to
// answer, so the numbers the live-app pictures show are the numbers the data adds up to. And each View run on its own
// script in node:vm (a stub DOM and a stub `pill`, waves/active #45811 and Review 1 #46199): every list 100 rows a page
// and paged on, read once and every slot followed; live only on the View's own rows (or, for Delivery, its own stored
// matrix), each slot keeping its last rows when a reload fails, none of the sample in live; writes as patches to the
// View's own table with a fresh key and the row's rev, said only once taken (conflict, doubt, refusal each said);
// the store compare-and-set on entry_rev, capped, read again on a race; Caption Timing's own settings, drafts, Source
// changed, the field being typed kept through a reload, overlaps against the furthest-reaching cue; and every brief
// within DISCUSS_MOST.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/video_production");
/** The eight frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`, in its order). */
const CATALOG = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
const SLOT_KEYS = ["slot", "contract", "mode", "optional", "fallback"];
/* The slot each View writes, its own per-View table; every other slot is read only. */
const WRITES = { selects_board: "takes", caption_timing: "cues", delivery_matrix: null };
const VIEWS = {
  selects_board: { title: "Selects Board", prefix: "sb", contracts: ["media.assets@1", "storage.table@1"] },
  caption_timing: { title: "Caption Timing", prefix: "ct", contracts: ["storage.table@1", "media.assets@1"] },
  delivery_matrix: { title: "Delivery Matrix", prefix: "dm", contracts: ["media.assets@1", "work.items@1"] },
};
const read = (slug, file) => readFileSync(join(ROOT, slug, file), "utf8");
const json = (slug, file) => JSON.parse(read(slug, file));
/** What a View adds to the shared sheet and script, which have a test of their own (stock-views-kit3-shared.test.mjs). */
const ownOf = (html) => html.replace(/\/\*sheet:begin\*\/[\s\S]*\/\*sheet:end\*\//, "").replace(/\/\*parts:begin\*\/[\s\S]*\/\*parts:end\*\//, "");
// The sample a bundle embeds, between its `sample:begin` and `sample:end` comment markers in its one script.
const embedded = (html) => {
  const m = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html);
  assert.ok(m, "no sample:begin/sample:end markers");
  return JSON.parse(m[1]);
};

/* ---- the harness ---- */
// A stub DOM and a stub `pill`, enough to run a stock View's own script in node:vm (no browser): the page's markup
// parsed into elements, `pill.ui` helpers that keep the frame's attributes, `pill.contract` refusing what the bridge
// refuses (`limit` over 100) and answering writes as each test says, `pill.store` compare-and-set on `entry_rev`, and
// everything the View asked for kept for the test to read.
const VOID = new Set(["input", "br", "img", "meta", "link", "hr"]);
class Text {
  constructor(t) { this.nodeType = 3; this.data = String(t); this.parentNode = null; }
  get textContent() { return this.data; }
  set textContent(v) { this.data = String(v); }
}
class El {
  constructor(doc, tag) {
    this.ownerDocument = doc; this.nodeType = 1; this.tagName = tag.toUpperCase(); this.localName = tag.toLowerCase();
    this.childNodes = []; this.parentNode = null; this.attrs = new Map(); this.listeners = {};
    this.style = { setProperty() {} }; this.tabIndex = -1; this.value = ""; this.disabled = false; this.type = "";
    this.scrollTop = 0; this.scrollHeight = 0; this.clientHeight = 0; this.rows = 0; this.placeholder = "";
    const self = this;
    this.classList = {
      add: (...c) => { const s = new Set(self.cls()); c.forEach((x) => s.add(x)); self.setAttribute("class", [...s].join(" ")); },
      remove: (...c) => self.setAttribute("class", self.cls().filter((x) => !c.includes(x)).join(" ")),
      contains: (c) => self.cls().includes(c),
      toggle: (c, on) => ((on ?? !self.cls().includes(c)) ? self.classList.add(c) : self.classList.remove(c)),
    };
  }
  cls() { return (this.getAttribute("class") || "").split(/\s+/).filter(Boolean); }
  get className() { return this.getAttribute("class") || ""; }
  set className(v) { this.setAttribute("class", v); }
  get id() { return this.getAttribute("id") || ""; }
  set id(v) { this.setAttribute("id", v); }
  get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
  get lastChild() { return this.childNodes[this.childNodes.length - 1] ?? null; }
  get firstChild() { return this.childNodes[0] ?? null; }
  get isConnected() { let e = this; while (e.parentNode) e = e.parentNode; return e === this.ownerDocument; }
  setAttribute(k, v) { this.attrs.set(k, String(v)); }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  hasAttribute(k) { return this.attrs.has(k); }
  removeAttribute(k) { this.attrs.delete(k); }
  get hidden() { return this.hasAttribute("hidden"); }
  set hidden(v) { if (v) this.setAttribute("hidden", ""); else this.removeAttribute("hidden"); }
  prepend(...nodes) { const rest = this.childNodes.slice(); for (const n of rest) n.parentNode = null; this.childNodes = []; this.append(...nodes, ...rest); }
  replaceChildren(...nodes) { this.textContent = ""; this.append(...nodes); }
  append(...nodes) {
    for (let n of nodes) {
      if (typeof n === "string") n = new Text(n);
      if (n.parentNode) n.parentNode.childNodes.splice(n.parentNode.childNodes.indexOf(n), 1);
      n.parentNode = this; this.childNodes.push(n);
    }
  }
  appendChild(n) { this.append(n); return n; }
  remove() { if (this.parentNode) { this.parentNode.childNodes.splice(this.parentNode.childNodes.indexOf(this), 1); this.parentNode = null; } }
  get textContent() { return this.childNodes.map((n) => n.textContent).join(""); }
  set textContent(v) { for (const n of this.childNodes) n.parentNode = null; this.childNodes = []; if (v !== "" && v !== null && v !== undefined) this.append(String(v)); }
  get innerText() { return this.textContent; }
  descendants() { const out = []; const walk = (e) => { for (const c of e.children) { out.push(c); walk(c); } }; walk(this); return out; }
  matches(sel) { return sel.split(",").some((one) => matchChain(this, one.trim().split(/\s+/))); }
  querySelectorAll(sel) { return this.descendants().filter((e) => e.matches(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  closest(sel) { let e = this; while (e && e.nodeType === 1) { if (e.matches(sel)) return e; e = e.parentNode; } return null; }
  addEventListener(t, f) { (this.listeners[t] ??= []).push(f); }
  removeEventListener(t, f) { this.listeners[t] = (this.listeners[t] ?? []).filter((x) => x !== f); }
  dispatch(type, init = {}) { const e = { type, target: this, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {}, ...init }; for (const f of this.listeners[type] ?? []) f(e); return e; }
  click(init) { return this.dispatch("click", init); }
  focus() { const d = this.ownerDocument; if (d.activeElement && d.activeElement !== this) d.activeElement.dispatch("blur"); d.activeElement = this; this.dispatch("focus"); }
  blur() { const d = this.ownerDocument; if (d.activeElement === this) d.activeElement = d.body; this.dispatch("blur"); }
  scrollIntoView() {} scrollTo() {}
  getBoundingClientRect() { return { top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0 }; }
}
/** One compound selector (`tag.a.b[k="v"][k]`, `:not([k])`) against one element. */
const matchOne = (el, sel) => {
  if (!sel || el.nodeType !== 1) return false;
  const not = /^(.*):not\((.+)\)$/.exec(sel);
  if (not) return matchOne(el, not[1] || "*") && !matchOne(el, not[2]);
  if (sel === "*") return true;
  const m = /^([a-zA-Z][a-zA-Z0-9-]*)?/.exec(sel);
  if (m[1] && el.localName !== m[1].toLowerCase()) return false;
  let rest = sel.slice(m[0].length);
  const re = /^(?:\.([a-zA-Z0-9_-]+)|#([a-zA-Z0-9_-]+)|\[([a-zA-Z0-9_-]+)(?:="((?:[^"\\]|\\.)*)")?\])/;
  while (rest) {
    const t = re.exec(rest);
    if (!t) throw new Error(`stub DOM: selector ${sel}`);
    if (t[1] && !el.cls().includes(t[1])) return false;
    if (t[2] && el.id !== t[2]) return false;
    if (t[3] && (t[4] === undefined ? !el.hasAttribute(t[3]) : el.getAttribute(t[3]) !== t[4].replace(/\\(.)/g, "$1"))) return false;
    rest = rest.slice(t[0].length);
  }
  return true;
};
const matchChain = (el, parts) => {
  if (!matchOne(el, parts[parts.length - 1])) return false;
  if (parts.length === 1) return true;
  for (let a = el.parentNode; a && a.nodeType === 1; a = a.parentNode) if (matchChain(a, parts.slice(0, -1))) return true;
  return false;
};
class Doc extends El {
  constructor() { super(null, "#document"); this.ownerDocument = this; this.body = new El(this, "body"); this.documentElement = new El(this, "html"); this.documentElement.append(this.body); this.append(this.documentElement); this.activeElement = this.body; }
  createElement(t) { return new El(this, t); }
  createTextNode(t) { return new Text(t); }
  getElementById(id) { return this.descendants().find((e) => e.id === id) ?? null; }
}
/** The page's markup (its `<main>`), parsed into the stub DOM. */
const parse = (doc, html) => {
  const stack = [doc.body];
  for (const t of html.matchAll(/<(\/?)([a-zA-Z][a-zA-Z0-9-]*)([^>]*)>|([^<]+)/g)) {
    if (t[4] !== undefined) { if (t[4].trim()) stack[stack.length - 1].append(t[4]); continue; }
    if (t[1]) { stack.pop(); continue; }
    const e = doc.createElement(t[2]);
    for (const a of t[3].matchAll(/([a-zA-Z_:-][a-zA-Z0-9_:.-]*)(?:="([^"]*)")?/g)) e.setAttribute(a[1], a[2] ?? "");
    stack[stack.length - 1].append(e);
    if (!VOID.has(t[2].toLowerCase()) && !/\/\s*$/.test(t[3])) stack.push(e);
  }
};

const LIMIT_MOST = 100;
const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };
const settle = (ms = 30) => new Promise((r) => setTimeout(r, ms));
const plain = (v) => JSON.parse(JSON.stringify(v));
/** A page of `items[slot]`, `input.limit` at a time from `input.cursor`, with `next` while more remain. */
const page = (items, size = 100) => (slot, input) => {
  const at = input.cursor ? Number(input.cursor) : 0;
  // Copies: what a View does to rows it holds never reaches the fixture (a test's write stub says what lands).
  const rows = plain((items[slot] ?? []).slice(at, at + Math.min(size, input.limit)));
  const next = at + rows.length < (items[slot] ?? []).length ? String(at + rows.length) : null;
  return { ok: true, data: { items: rows, next }, rev: "g1" };
};

/**
 * Runs `html`'s View. `contract(slot, input)` answers each `list`; `write(slot, op, input, opts)` each write (default:
 * taken, the row's rev moved on); `store` is the page store's start (`{ key: value }`, each at entry_rev 1);
 * `storeRefuse(key)` refuses a set; `select` answers `pill.select`; `narrow` stacks the split pane (a phone).
 */
async function run(html, o = {}) {
  const doc = new Doc();
  // Its settings, as the page holds them, then its markup.
  const settings = doc.createElement("script");
  settings.id = "pill-customize"; settings.textContent = /<script type="application\/json" id="pill-customize">([\s\S]*?)<\/script>/.exec(html)[1];
  doc.body.append(settings);
  parse(doc, html.slice(html.indexOf("<main"), html.indexOf("</main>") + 7));
  const script = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].pop()[1];
  const did = { lists: [], refused: [], writes: [], discuss: [], toasts: [], subs: {}, storeSubs: {}, ready: 0, calls: [], sets: [], dirty: [], store: {}, menus: [] };
  for (const [k, v] of Object.entries(o.store ?? {})) did.store[k] = { value: plain(v), entry_rev: 1 };
  let answer = o.contract ?? (() => ({ ok: true, data: { items: [], next: null } }));
  let write = o.write ?? ((slot, op, input, opts) => ({ ok: true, data: { id: input.id, rev: String(Number(opts.expectedRev) + 1 || 2) }, rev: "g2" }));
  const keyOf = (k, opts) => (opts && opts.scope === "member" ? "member:" : "") + k;
  const pill = {
    ui: {
      splitPane: (el) => { if (o.narrow) el.setAttribute("data-stack", ""); el.setAttribute("data-show", "list"); return { show: (w) => el.setAttribute("data-show", w), update() {}, destroy() {} }; },
      // Kit 3's: the tabs over the list, what they count, and a list in its groups.
      tabs: (el, opts) => { did.bar = { ...opts }; return { update(n) { Object.assign(did.bar, n); }, focus() {}, destroy() {} }; },
      groupedList: (el, opts) => { did.groups = { ...opts }; return { update(n) { Object.assign(did.groups, n); }, focus() {}, destroy() {} }; },
      splitButton: () => ({ update() {}, focus() {}, destroy() {} }),
      timeline: (el, opts) => { did.timeline = opts; return { update() {}, destroy() {} }; },
      diffViewer: () => ({ update() {}, destroy() {}, changes: () => 0 }),
    },
    contract: {
      call: async (slot, op, input = {}, opts = {}) => {
        if (op !== "list") { did.writes.push(plain({ slot, op, input, opts })); return write(slot, op, input, opts); }
        if (typeof input.limit === "number" && input.limit > LIMIT_MOST) { did.refused.push({ slot, input }); return { ok: false, code: "invalid" }; }
        did.lists.push(plain({ slot, input }));
        return answer(slot, input);
      },
      subscribe: (slot, cb) => { did.subs[slot] = cb; return () => {}; },
    },
    store: {
      get: async (k, opts) => { const e = did.store[keyOf(k, opts)]; return { key: k, value: e ? e.value : null, entry_rev: e ? e.entry_rev : 0, rev: 1 }; },
      set: async (k, v, opts = {}) => {
        const key = keyOf(k, opts);
        did.sets.push(plain({ key, expectedRev: opts.expectedRev }));
        if (o.race && o.race(key)) { const e = did.store[key] ?? { value: null, entry_rev: 0 }; did.store[key] = { value: e.value, entry_rev: e.entry_rev + 1 }; }
        if (o.storeRefuse && o.storeRefuse(key)) throw new Error("refused");
        const cur = did.store[key]?.entry_rev ?? 0;
        if (opts.expectedRev !== undefined && opts.expectedRev !== cur) throw new Error("conflict");
        did.store[key] = { value: plain(v), entry_rev: cur + 1 };
        return { kind: "sidebar_page_store", key: k, entry_rev: cur + 1 };
      },
      subscribe: (k, cb) => { did.storeSubs[k] = cb; return () => {}; },
    },
    call: async (tool, args) => { did.calls.push({ tool, args }); const rows = (o.records?.[args.collection] ?? []).map((r) => Object.fromEntries((args.fields ?? Object.keys(r)).map((f) => [f, r[f]]))); return { tool, read: true, answer: { rows, next_cursor: null } }; },
    data: { list: async () => [] },
    discuss: async (b) => { did.discuss.push(plain(b)); return true; },
    menu: async (m) => { did.menus.push(plain(m.items)); return o.menu ?? null; }, select: async () => o.select ?? null, confirm: async () => true,
    toast: (m) => did.toasts.push(m), export: { csv: async () => true }, clipboard: { write: async (t) => { did.copied = t; return true; } }, open: async () => true,
    dirty: (d) => did.dirty.push(d !== false), saved: () => did.dirty.push(false),
    ready: () => { did.ready++; },
  };
  // The View's timers (backoff retries) never hold the test process open.
  const later = (f, ms) => { const t = setTimeout(f, ms); if (t && t.unref) t.unref(); return t; };
  const ctx = { document: doc, pill, innerWidth: o.narrow ? 390 : 1440, addEventListener() {}, removeEventListener() {}, scrollTo() {}, setTimeout: later, clearTimeout, console, crypto: globalThis.crypto, TextEncoder, Date: SampleDate };
  ctx.window = ctx;
  vm.createContext(ctx);
  new vm.Script(script, { filename: "index.html" }).runInContext(ctx);
  for (let i = 0; i < 40 && !did.ready; i++) await settle(50);
  await settle(80);
  return {
    doc, did,
    text: () => doc.body.textContent,
    $$: (sel) => doc.querySelectorAll(sel),
    $: (sel) => doc.querySelector(sel),
    /** Whether it says its rows are made up: the chip its source line opens with. */
    sample: () => doc.querySelector(".sk-src .u-chip")?.textContent === "Sample",
    /** What a tab counts. */
    tally: (id) => did.bar.tabs.find((t) => t.id === id).count,
    btn: (sel, label) => doc.querySelectorAll(sel).find((b) => b.textContent.trim() === label) ?? null,
    key: (k, more = {}) => doc.dispatch("keydown", { key: k, target: doc.body, ...more }),
    /** A slot's feed told something changed, with new answers from here on. */
    tell: async (slot, next) => { if (next) answer = next; did.subs[slot]?.({ seq: 1, kind: "invalidate" }); await settle(120); },
    answerWrites: (next) => { write = next; },
    pushStore: async (key, value) => { const e = did.store[key] ?? { entry_rev: 0 }; did.store[key] = { value: plain(value), entry_rev: e.entry_rev + 1 }; did.storeSubs[key]?.({ key, value: plain(value), entry_rev: e.entry_rev + 1, removed: false }); await settle(60); },
  };
}

/** Why a brief is refused by the bridge (`DISCUSS_MOST`), or null. A `context` is refused too: the app strips it, so what it said would be lost. */
const briefWhy = (b) => {
  const M = DISCUSS_MOST;
  const keys = ["title", "subject", "kind", "facts", "instruction", "prompt"];
  for (const k of Object.keys(b)) if (!keys.includes(k)) return `unknown key ${k}`;
  const line = (v, n, what) => (typeof v !== "string" || !v.trim() || v.length > n || /[\u0000-\u001f]/.test(v) ? `${what} (${JSON.stringify(v)?.slice(0, 60)})` : null);
  if (line(b.title, M.title, "title")) return line(b.title, M.title, "title");
  for (const [k, n] of [["subject", M.subject], ["kind", M.kind], ["prompt", M.prompt]]) if (b[k] !== undefined && line(b[k], n, k)) return line(b[k], n, k);
  if (b.instruction !== undefined && (typeof b.instruction !== "string" || !b.instruction.trim() || b.instruction.length > M.instruction)) return "instruction";
  if (b.facts !== undefined) {
    if (!Array.isArray(b.facts) || b.facts.length > M.facts) return "facts";
    for (const f of b.facts) if (!Array.isArray(f) || f.length !== 2 || line(f[0], M.fact, "fact label") || line(f[1], M.fact, "fact value")) return `fact ${JSON.stringify(f)}`;
  }
  return null;
};

for (const [slug, want] of Object.entries(VIEWS)) {
  test(`${slug}: the manifest is the closed stock-View shape, on frozen contracts with the project store behind each slot`, () => {
    const m = json(slug, "manifest.json");
    assert.deepEqual(Object.keys(m), KEYS);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 3);
    assert.equal(m.template_version, "2.0.0", "a changed bundle is a new version, or a View already made of it is never offered the change");
    assert.equal(m.template_id, `video_production.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.ok(m.template_id.length <= 96);
    assert.match(m.template_version, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/);
    assert.equal(m.niche, "video_production");
    assert.equal(m.title, want.title);
    assert.ok(m.title.length <= 24 && !/dashboard$/i.test(m.title));
    assert.ok(ICON_NAMES.includes(m.icon), `icon ${m.icon}`);
    assert.equal(m.scope, "project");
    assert.ok(["reading", "wide", "full"].includes(m.layout));
    assert.match(m.workflow_id, /^video_production\.[a-z_]+$/);
    assert.ok(m.summary.length > 0 && m.summary.length <= 160 && m.summary.trim() === m.summary && !m.summary.includes("\n"), "one line of at most 160");
    assert.deepEqual(m.contracts.map((c) => c.contract).sort(), [...want.contracts].sort());
    const slots = m.contracts.map((c) => c.slot);
    assert.equal(new Set(slots).size, slots.length, "slot names are unique");
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c), SLOT_KEYS);
      assert.ok(CATALOG.includes(c.contract), c.contract);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      // The View's own table (takes, cues) is written back, one patch at a time; shared project rows are only read.
      assert.equal(c.mode, WRITES[slug] === c.slot ? "read_write" : "read_only", `${slug}.${c.slot}`);
      assert.equal(c.optional, true);
      assert.equal(c.fallback, "project_store");
    }
  });

  test(`${slug}: the bundle passes the page lint, holds nothing banned and embeds its sample verbatim`, () => {
    const html = read(slug, "index.html");
    const m = json(slug, "manifest.json");
    assert.deepEqual(lintPage(html, { kit: 3 }), []);
    const own = ownOf(html);
    assert.ok(Buffer.byteLength(html) < 256 * 1024, "one small file");
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|position:\s*fixed|\d+d?vh\b|rgba?\(|hsla?\(/i);
    assert.doesNotMatch(html, /orange|amber/i, "no orange outside the logo");
    assert.doesNotMatch(html, /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/u, "no emoji");
    assert.doesNotMatch(html, /\b(spg|del|thr|prj|ask|nod|out|itm)_[0-9A-HJKMNP-TV-Z]{20,}\b/, "no raw id");
    assert.doesNotMatch(html, /Sidebar page|\bNode\b/, "no retired word");
    assert.match(html, /^<script type="application\/json" id="pill-customize">[^<]*<\/script>\n<main class="u-page u-wb sk /, "its settings, then its page");
    assert.equal((html.match(/<script>/g) ?? []).length, 1, "one script");
    assert.deepEqual(embedded(html), json(slug, "sample.json"));
    // Linked in Pill is found by title in the View's own project, never by a baked id.
    const links = json(slug, "sample.json").links;
    assert.ok(links && links.discussion && links.outcome);
    assert.ok(html.includes('pill.call("record.rows", args)'), "Linked in Pill through record.rows");
    assert.ok(html.includes('fields: ["id", "title"], limit: 100') && html.includes("next_cursor"), "ids and titles, a page at a time");
    // Pill geometry and flat tone steps: no box outlines or rings anywhere; separation is tone or a hairline rule.
    assert.doesNotMatch(own, /border:\s*1px|inset 0 0 0|outline:\s*1px/);
    assert.ok(html.includes(`id="${want.prefix}-insp"`) && own.includes('"sk-dl"') && html.includes("u-insp-links"), "a detail of facts and links");
    for (const call of ["pill.discuss(", "pill.contract.call(", "pill.ready()", "pill.ui.splitPane(", "pill.ui.tabs("]) assert.ok(html.includes(call), call);
    // It reads exactly the slots its manifest declares, and lists them (never writes them).
    assert.ok(html.includes("var input = { limit: 100 };") && !/limit: 200/.test(html), "100 rows a page, never more");
    const slots = JSON.parse(/var SLOTS = (\[[^\]]*\]);/.exec(html)[1]);
    assert.deepEqual([...slots].sort(), m.contracts.map((c) => c.slot).sort(), "it reads exactly its declared slots");
    // Only the View's own table is ever written, and only by patch (`writeRow`); shared rows never.
    assert.deepEqual([...html.matchAll(/pill\.contract\.call\(slot, "list"|pill\.contract\.call\(slot, "patch"/g)].length, 2);
    assert.doesNotMatch(html, /"(put|rename|set_state|mark_read|triage|move)"/);
    if (WRITES[slug]) assert.ok(html.includes(`writeRow("${WRITES[slug]}"`), "writes its own table"); else assert.doesNotMatch(html, /writeRow\("/);
    // P2-8: phone inputs keep the kit's type (no font shorthand on a field). M1: the fault tone only on a fault word.
    assert.doesNotMatch(html, /(textarea|input|select)[^{}]*\{[^}]*\bfont:/);
    if (slug === "delivery_matrix") assert.match(own, /skAttn\(byId\("attn"\), stale\.length \? \{[^}]*tone: "warn"/, "Master m7 is no fault");
    // Phone: its own back bar and a foot of actions; the inspector never boxes its sections.
    assert.match(html, new RegExp(`<button type="button" class="u-ib u-bar-back" id="${want.prefix}-back" aria-label="Back to all [a-z]+">`), "a back bar names what it returns to");
    assert.match(html, new RegExp(`id="${want.prefix}-foot" data-foot><div class="u-acts" id="${want.prefix}-acts">`));
  });
}

test("selects_board: 14 shots over 46 takes; 2 need a take, 3 a pick, 2 picks went stale (a pickup round and a relinked clip)", () => {
  const s = json("selects_board", "sample.json");
  const media = Object.fromEntries(s.media.items.map((m) => [m.id, m]));
  const takes = s.takes.items.map((r) => r.cells);
  assert.ok(takes.length >= 40, "a round worth a board: 40 or more takes");
  assert.equal(takes.length, 46);
  for (const r of s.takes.items) {
    assert.ok(r.id && r.rev && media[r.cells.clip], `${r.id} names a clip in the media slot`);
    assert.ok(Object.keys(r.cells).length <= 64 && Object.keys(r.cells).every((k) => /^[a-z][a-z0-9_]{0,31}$/.test(k)), "storage.table cells");
    for (const v of Object.values(r.cells)) assert.ok(v === null || ["string", "number", "boolean"].includes(typeof v), "cells are scalars");
  }
  for (const m of s.media.items) assert.match(m.mime, /^[a-z]+\/[a-z0-9.+-]+$/);
  const by = {};
  for (const t of takes) (by[t.shot] ??= []).push(t);
  const status = Object.fromEntries(
    Object.entries(by).map(([shot, ts]) => {
      const pref = ts.find((t) => t.pick === "preferred");
      const rounds = Math.max(...ts.map((t) => t.round));
      if (!ts.some((t) => t.usable)) return [shot, "gap"];
      if (!pref) return [shot, "pick"];
      if (rounds > pref.round || media[pref.clip].rev !== pref.picked_rev) return [shot, "stale"];
      return [shot, "ok"];
    }),
  );
  const of = (st) => Object.keys(status).filter((k) => status[k] === st);
  assert.equal(Object.keys(status).length, 14);
  assert.deepEqual(of("gap"), ["1-04", "3-02"]);
  assert.deepEqual(of("pick"), ["2-01", "2-04", "3-04"]);
  assert.deepEqual(of("stale"), ["1-03", "2-05"]);
  assert.equal(of("ok").length, 7);
  for (const ts of Object.values(by)) {
    assert.ok(ts.filter((t) => t.pick === "preferred").length <= 1 && ts.filter((t) => t.pick === "alternate").length <= 1);
    for (const t of ts) if (t.pick) assert.equal(t.usable, true, "only a usable take is picked");
  }
});

test("caption_timing: 36 cues in 45 s at 24 fps; cue 24 starts at frame 713 inside cue 23; one flicker gap, one fast line, one missing French line", () => {
  const s = json("caption_timing", "sample.json");
  const set = s.cues.items.find((r) => r.cells.kind === "settings").cells;
  const [fps, frames, max_cps, min_gap, languages] = [Number(set.fps), set.duration_f, set.max_cps, set.min_gap, set.languages.split(",")];
  assert.equal(set.source, s.source.items[0].id, "the source is named by id, never taken as the first asset");
  assert.deepEqual([fps, frames, languages], [24, 1080, ["EN", "FR"]]);
  const cues = s.cues.items.map((r) => r.cells).filter((c) => c.kind === "cue").sort((a, b) => a.start_f - b.start_f);
  assert.equal(cues.length, 36);
  assert.deepEqual(cues.map((c) => c.idx), Array.from({ length: 36 }, (_, i) => i + 1), "in order on the timeline");
  for (const c of cues) assert.ok(c.start_f >= 0 && c.end_f > c.start_f && c.end_f <= frames, `cue ${c.idx} inside picture`);
  const issues = { overlap: [], gap: [], fast: [], missing: [] };
  cues.forEach((c, i) => {
    const p = cues[i - 1];
    if (p && c.start_f < p.end_f) issues.overlap.push(c.idx);
    if (p && c.start_f >= p.end_f && c.start_f - p.end_f < min_gap) issues.gap.push(c.idx);
    const secs = (c.end_f - c.start_f) / fps;
    if (["en", "fr"].some((l) => c[l].length / secs > max_cps)) issues.fast.push(c.idx);
    if (["en", "fr"].some((l) => !c[l].trim())) issues.missing.push(c.idx);
  });
  assert.deepEqual(issues, { overlap: [24], gap: [13], fast: [12], missing: [30] });
  assert.equal(cues[23].start_f, 713);
  assert.equal(cues[22].end_f, 720);
  assert.equal(s.source.items.length, 1);
  assert.match(s.source.items[0].mime, /^video\//);
});

test("delivery_matrix: 17 deliveries on master m7; 8 checked, 4 stale on m6, 3 missing, 2 unchecked; every reference resolves", () => {
  const s = json("delivery_matrix", "sample.json");
  const { master, destinations, languages, cells } = s.matrix;
  const out = Object.fromEntries(s.outputs.items.map((o) => [o.id, o]));
  const chk = Object.fromEntries(s.checks.items.map((c) => [c.id, c]));
  assert.deepEqual([master.current, master.previous], ["m7", "m6"]);
  assert.equal(cells.length, 17);
  const seen = new Set();
  for (const c of cells) {
    const d = destinations.find((x) => x.id === c.dest);
    assert.ok(d && d.langs.includes(c.lang) && languages.includes(c.lang), `${c.dest} ${c.lang} is required`);
    assert.ok(!seen.has(`${c.dest}:${c.lang}`)); seen.add(`${c.dest}:${c.lang}`);
    if (c.output) assert.ok(out[c.output], c.output);
    if (c.check) assert.ok(chk[c.check] && ["open", "in_progress", "blocked", "done"].includes(chk[c.check].state), c.check);
  }
  assert.equal(seen.size, destinations.reduce((n, d) => n + d.langs.length, 0), "every required pair has a cell");
  const st = (c) => (!c.output ? "missing" : c.checked_on !== master.current ? "stale" : chk[c.check].state === "done" ? "ok" : "open");
  const n = (k) => cells.filter((c) => st(c) === k).length;
  assert.deepEqual([n("ok"), n("stale"), n("missing"), n("open")], [8, 4, 3, 2]);
  for (const c of cells.filter((x) => st(x) === "stale")) assert.equal(out[c.output].rev, master.previous, "a stale file is the earlier master's");
  for (const c of cells.filter((x) => st(x) === "missing")) assert.equal(c.measured, null, "nothing measured for a file that is not there");
  for (const o of s.outputs.items) assert.match(o.mime, /^video\//);
});


/* ---- behaviour: each View's own script, run ---- */
const html = (slug) => read(slug, "index.html");
const ROWS = { selects_board: ".sb-row", caption_timing: ".ct-row", delivery_matrix: ".dm-cell" };
const KEY = /^w[0-9a-f]{24}$/;

for (const slug of Object.keys(VIEWS)) {
  const m = json(slug, "manifest.json");
  const slots = m.contracts.map((c) => c.slot).sort();
  test(`${slug}: unbound, it draws its sample, reads each slot once 100 a page, follows every slot and writes nothing`, async () => {
    const h = await run(html(slug));
    assert.equal(h.did.ready, 1);
    assert.ok(h.$$(ROWS[slug]).length > 0);
    assert.equal(h.sample(), true);
    assert.deepEqual(h.did.refused, []);
    assert.ok(h.did.lists.every((l) => l.input.limit === 100));
    assert.deepEqual([...new Set(h.did.lists.map((l) => l.slot))].sort(), slots);
    // M12: one first read of each slot, never a second one racing it.
    for (const s of slots) assert.equal(h.did.lists.filter((l) => l.slot === s).length, 1, `${s} read once`);
    assert.deepEqual(Object.keys(h.did.subs).sort(), slots, "every slot followed, even empty");
    assert.deepEqual(h.did.writes, []);
    // M11: the sample looks its links up one page each, never twenty.
    assert.ok(h.did.calls.length <= 2);
  });
  test(`${slug}: every row's Discuss brief is within DISCUSS_MOST`, async () => {
    const h = await run(html(slug));
    const rows = h.$$(ROWS[slug]);
    for (const r of rows) { r.click(); h.key("d"); }
    assert.equal(h.did.discuss.length, rows.length);
    for (const b of h.did.discuss) assert.equal(briefWhy(b), null, JSON.stringify(b).slice(0, 300));
  });
}

/* Selects Board, live: two shots of its own. */
const take = (i, shot, extra = {}) => ({ id: `t${i}`, rev: "1", cells: { scene: 1, shot, beat: `Beat ${shot}`, kind: "picture", take: i, clip: `c${i}`, round: 1, usable: true, pick: "", fps: 25, tc_in: "01:00:00:00", tc_out: "01:00:04:00", frames: 100, note: "", ...extra } });
const clip_ = (i, rev = "r1") => ({ id: `c${i}`, rev, title: `L${i}.mov`, mime: "video/quicktime", preview_ref: null });
const SB_LIVE = { takes: [take(1, "L-1", { pick: "preferred", picked_rev: "r1", picked_seen: 1 }), take(2, "L-1"), take(3, "L-2"), take(4, "L-2")], media: [clip_(1), clip_(2), clip_(3), clip_(4)] };
const roleBtn = (h, n, label) => h.$$(".sb-take")[n - 1].querySelectorAll(".sb-role button").find((b) => b.textContent === label);

test("selects_board: live, it pages through 130 takes, shows none of the sample, and a failed reload keeps them", async () => {
  const takes = Array.from({ length: 130 }, (_, i) => take(i, `L-${String(Math.floor(i / 2)).padStart(3, "0")}`, { take: 1 + (i % 2), clip: null }));
  const h = await run(html("selects_board"), { contract: page({ takes, media: [] }) });
  assert.equal(h.$$(".sb-row").length, 65);
  assert.deepEqual(h.did.lists.filter((l) => l.slot === "takes").map((l) => l.input), [{ limit: 100 }, { limit: 100, cursor: "100" }]);
  assert.match(h.text(), /Live/);
  assert.equal(h.sample(), false);
  assert.doesNotMatch(h.text(), /Night Ferry|Mara|A00\d_C/);
  assert.match(h.text(), /4\.0 s/, "seconds at the rows' own 25 fps, never a fixed 24");
  await h.tell("takes", () => ({ ok: false, code: "unavailable" }));
  assert.equal(h.$$(".sb-row").length, 65, "a failed reload keeps the live rows");
  assert.equal(h.sample(), false);
});

test("selects_board P1: live, a pick is a patch to the take's own row (id, fresh key, its rev), the old pick cleared after; said only once taken", async () => {
  const h = await run(html("selects_board"), { contract: page(SB_LIVE) });
  h.$('.sb-row[data-id="L-1"]').click();
  roleBtn(h, 2, "Preferred").click();
  await settle(60);
  assert.equal(h.did.writes.length, 2);
  const [a, b] = h.did.writes;
  assert.deepEqual([a.slot, a.op, a.input.id, a.input.cells.pick, a.input.cells.picked_rev, a.opts.expectedRev], ["takes", "patch", "t2", "preferred", "r1", "1"]);
  assert.match(a.input.cells.picked_at, /^\d{4}-\d{2}-\d{2}T/);
  assert.deepEqual([b.input.id, b.input.cells.pick], ["t1", null]);
  for (const w of h.did.writes) { assert.match(w.opts.key, KEY); assert.ok(!w.opts.key.includes(w.input.id)); }
  assert.notEqual(a.opts.key, b.opts.key, "a fresh key per write");
  assert.ok(h.did.toasts.some((t) => /T2 preferred/.test(t)));
  assert.equal(roleBtn(h, 2, "Preferred").getAttribute("aria-pressed"), "true");
  assert.equal(roleBtn(h, 1, "Preferred").getAttribute("aria-pressed"), "false");
});

test("selects_board P1: a refused, raced or unknown write says so, changes nothing it was not told of, and reloads on conflict or doubt", async () => {
  for (const [code, said, reloads] of [["conflict", /changed elsewhere/, true], ["unknown_outcome", /May have saved/, true], ["denied", /^Not changed$/, false], ["invalid", /Not saved/, false]]) {
    const h = await run(html("selects_board"), { contract: page(SB_LIVE), write: () => ({ ok: false, code }) });
    h.$('.sb-row[data-id="L-2"]').click();
    const lists = h.did.lists.length;
    roleBtn(h, 1, "Preferred").click();
    await settle(160);
    assert.equal(h.did.writes.length, 1, code);
    assert.ok(h.did.toasts.some((t) => said.test(t)), `${code}: ${h.did.toasts}`);
    assert.ok(!h.did.toasts.some((t) => /T3 preferred/.test(t)), `${code}: no success said`);
    assert.equal(roleBtn(h, 1, "Preferred").getAttribute("aria-pressed"), "false", code);
    assert.equal(h.did.lists.length > lists, reloads, `${code} reloads`);
  }
});

test("selects_board P2-1/P2-2: live only from its own takes; a slot that fails keeps its last rows", async () => {
  const onlyMedia = await run(html("selects_board"), { contract: page({ takes: [], media: [clip_(9)] }) });
  assert.equal(onlyMedia.sample(), true, "shared media alone never flips it live");
  const h = await run(html("selects_board"), { contract: page(SB_LIVE) });
  h.$('.sb-row[data-id="L-1"]').click();
  assert.match(h.text(), /L1\.mov/);
  await h.tell("media", (slot, input) => (slot === "media" ? { ok: false, code: "unavailable" } : page(SB_LIVE)(slot, input)));
  assert.equal(h.$$(".sb-row").length, 2);
  assert.match(h.text(), /L1\.mov/, "media's last rows kept");
  await h.tell("takes", (slot, input) => (slot === "takes" ? { ok: false, code: "rate_limited", retryAfterMs: 5000 } : page(SB_LIVE)(slot, input)));
  assert.equal(h.$$(".sb-row").length, 2, "takes' last rows kept");
});

test("selects_board: Keep pick on the sample's pickup shot is the member's own, compare-and-set; refused, it says so and keeps nothing", async () => {
  const h = await run(html("selects_board"));
  assert.equal(h.tally("stale"), 2);
  h.btn("#sb-acts .u-btn", "Keep pick").click();
  await settle();
  assert.equal(h.tally("stale"), 1);
  assert.match(h.$("#sb-attn").textContent, /2-05/);
  assert.deepEqual(h.did.writes, [], "the sample never writes a contract");
  const kept = h.did.store["member:selects_board_v1:sample"];
  assert.equal(kept.value.picks["1-03"].seen, 2);
  assert.equal(h.did.sets[0].expectedRev, 0);
  const no = await run(html("selects_board"), { storeRefuse: () => true });
  no.btn("#sb-acts .u-btn", "Keep pick").click();
  await settle(80);
  assert.ok(no.did.toasts.includes("Not saved \u00b7 Retry"));
  assert.ok(!no.did.toasts.some((t) => /kept/.test(t)));
  // m2: a refused save leaves the board as it was.
  assert.equal(no.tally("stale"), 2);
});

/* Caption Timing, live: a settings row and cues of its own. */
const settingsRow = (cells = {}) => ({ id: "settings", rev: "1", cells: { kind: "settings", fps: "24", languages: "EN,FR", max_cps: 20, min_gap: 2, ...cells } });
const cue = (i, s, e, extra = {}) => ({ id: `c${i}`, rev: "1", cells: { kind: "cue", idx: i, speaker: "A", start_f: s, end_f: e, en: `Line ${i}`, fr: `Ligne ${i}`, ...extra } });

test("caption_timing: live, it pages through 130 cues on its own settings; none of the sample", async () => {
  const cues = [settingsRow()].concat(Array.from({ length: 130 }, (_, i) => cue(i + 1, i * 30, i * 30 + 24)));
  const live = await run(html("caption_timing"), { contract: page({ cues, source: [] }) });
  assert.equal(live.$$(".ct-row").length, 130);
  assert.match(live.text(), /Live/);
  assert.equal(live.sample(), false);
  assert.doesNotMatch(live.text(), /night-ferry|Dernier ferry/);
});

test("caption_timing P2-3: timing comes from its own settings row: none, a ratio rate, other languages, the missing one named", async () => {
  const unset = await run(html("caption_timing"), { contract: page({ cues: [cue(1, 0, 24)], source: [] }) });
  assert.match(unset.text(), /Timing not set/);
  assert.match(unset.text(), /Frame rate not set/);
  assert.equal(unset.$$(".ct-row").length, 0);
  const ntsc = await run(html("caption_timing"), { contract: page({ cues: [settingsRow({ fps: "30000/1001", languages: "EN,DE" }), cue(1, 30, 90, { de: "Zeile" }), cue(2, 120, 180, { de: "" })], source: [] }) });
  assert.match(ntsc.text(), /29\.97 fps/);
  assert.match(ntsc.text(), /00:00:01:00/, "frame 30 at 30000/1001 is one second of timecode");
  assert.match(ntsc.text(), /No DE line/);
  assert.doesNotMatch(ntsc.text(), /FR/);
});

test("caption_timing P2-2: its source is the asset its settings name, never the project's first", async () => {
  const assets = [{ id: "a1", rev: "1", title: "other-view.mov", mime: "video/quicktime", preview_ref: null }, { id: "a2", rev: "v3", title: "episode-2.mov", mime: "video/quicktime", preview_ref: null }];
  const h = await run(html("caption_timing"), { contract: page({ cues: [settingsRow({ source: "a2" }), cue(1, 0, 24)], source: assets }) });
  assert.match(h.text(), /episode-2\.mov/);
  assert.doesNotMatch(h.text(), /other-view\.mov/);
  const shared = await run(html("caption_timing"), { contract: page({ cues: [], source: assets }) });
  assert.equal(shared.sample(), true, "shared assets alone never flip it live");
});

test("caption_timing P1: a nudge is a draft (dirty) until Save, which patches the cue's own row with its rev; then clean", async () => {
  const h = await run(html("caption_timing"), { contract: page({ cues: [settingsRow(), cue(1, 0, 24), cue(2, 40, 64)], source: [] }) });
  h.$('.ct-row[data-id="c1"]').click();
  h.$$(".ct-nudge")[1].querySelectorAll(".u-btn").find((b) => b.textContent === "+1f").click();
  assert.equal(h.did.dirty.at(-1), true);
  assert.deepEqual(h.did.writes, [], "nothing written by a nudge");
  assert.match(h.text(), /Draft/);
  h.btn("#ct-acts .u-btn", "Save").click();
  await settle(60);
  assert.equal(h.did.writes.length, 1);
  const w = h.did.writes[0];
  assert.deepEqual([w.slot, w.op, w.input.id, w.input.cells, w.opts.expectedRev], ["cues", "patch", "c1", { end_f: 25 }, "1"]);
  assert.match(w.opts.key, KEY);
  assert.equal(h.did.dirty.at(-1), false);
  assert.ok(h.did.toasts.includes("Cue 1 saved"));
});

test("caption_timing P2-4/P2-5: a row changed under a draft says Source changed and holds Save; a line being typed survives a reload", async () => {
  const base = [settingsRow(), cue(1, 0, 24), cue(2, 40, 64)];
  const h = await run(html("caption_timing"), { contract: page({ cues: base, source: [] }) });
  h.$('.ct-row[data-id="c1"]').click();
  const ta = h.$$(".ct-line textarea")[1];
  ta.focus();
  ta.value = "Ligne une";
  ta.dispatch("input");
  await h.tell("cues");
  assert.equal(ta.isConnected, true, "the field being typed is never rebuilt");
  assert.equal(ta.value, "Ligne une");
  ta.dispatch("change");
  ta.blur();
  const moved = [settingsRow(), cue(1, 0, 24, { rev: "2" }), cue(2, 40, 64)];
  moved[1].rev = "2";
  await h.tell("cues", page({ cues: moved, source: [] }));
  h.$('.ct-row[data-id="c1"]').click();
  assert.match(h.text(), /Source changed/);
  assert.equal(h.btn("#ct-acts .u-btn", "Save").disabled, true);
  h.btn(".sk-call .sk-acts .u-btn", "Keep mine").click();
  assert.equal(h.btn("#ct-acts .u-btn", "Save").disabled, false);
});

test("caption_timing P2-6: an overlap two cues back is caught; Fix overlap trims the cue that ends last", async () => {
  const h = await run(html("caption_timing"), { contract: page({ cues: [settingsRow(), cue(1, 0, 100), cue(2, 10, 20), cue(3, 30, 40)], source: [] }) });
  assert.equal(h.tally("overlap"), 2);
  h.$('.ct-row[data-id="c3"]').click();
  h.btn(".sk-call .sk-acts .u-btn", "Fix overlap").click();
  h.$("#ct-save").click();
  await settle(60);
  assert.deepEqual(h.did.writes.map((w) => [w.input.id, w.input.cells]), [["c1", { end_f: 28 }]]);
  assert.equal(h.tally("overlap"), 1, "cue 2 still lies inside cue 1");
});

test("caption_timing: Fix overlap in the sample trims cue 23 to 711; Undo (Ctrl+Z too) puts it back; Save keeps it the member's own", async () => {
  const h = await run(html("caption_timing"));
  assert.equal(h.tally("overlap"), 1);
  h.btn("#ct-attn .u-btn", "Fix overlap").click();
  assert.equal(h.tally("overlap"), 0);
  h.key("z", { ctrlKey: true });
  assert.equal(h.tally("overlap"), 1);
  h.btn("#ct-attn .u-btn", "Fix overlap").click();
  h.$("#ct-save").click();
  await settle(60);
  assert.equal(h.did.store["member:caption_timing_v1:sample"].value.saved["cue-23"].end_f, 711);
  assert.deepEqual(h.did.writes, []);
  // M9: one tab stop along the strip.
  assert.equal(h.$$(".ct-seg").filter((s) => s.tabIndex === 0).length, 1);
});

test("caption_timing M5/M6: an SRT is numbered as written, a cue with no line skipped, its arrows and blank lines kept out; a nudge that cannot move adds no Undo", async () => {
  const h = await run(html("caption_timing"), { contract: page({ cues: [settingsRow({ duration_f: 64 }), cue(1, 0, 24, { fr: "" }), cue(2, 40, 64, { fr: "Deux -->\n\nfin" })], source: [] }), menu: "srt-FR" });
  h.$("#ct-vtt").click();
  await settle();
  assert.equal(h.did.copied, "1\n00:00:01,667 --> 00:00:02,667\nDeux \u2192\nfin\n");
  h.$('.ct-row[data-id="c2"]').click();
  h.$$(".ct-nudge")[1].querySelectorAll(".u-btn").find((b) => b.textContent === "+1f").click();
  assert.equal(h.btn("#ct-acts .u-btn", "Undo").disabled, true, "already at the end of picture: nothing to undo");
  assert.ok(!h.did.dirty.includes(true), "nothing was drafted");
});

/* Delivery Matrix: live only on its own stored matrix. */
const MATRIX = { episode: "Ep 2", master: { current: "m2", previous: "m1", locked: "2026-12-20T18:10:00Z", change: "Recut", duration: "00:00:30:00" }, languages: ["EN"], destinations: [{ id: "web", name: "Web", format: "MP4", frame: "1920\u00d71080", aspect: "16:9", audio: "Stereo", loudness: "\u221214 LUFS", peak: "\u22121.0 dBTP", captions: "VTT sidecar", langs: ["EN"] }], cells: [{ dest: "web", lang: "EN", output: "o7", check: null, checked_on: "m2", measured: null, receipt: null }] };
const OUTS = Array.from({ length: 120 }, (_, i) => ({ id: `o${i}`, rev: "m2", title: `out-${i}.mp4`, mime: "video/mp4", preview_ref: null }));

test("delivery_matrix P2-2/P2-7: shared outputs never flip it live; Set up, Destination and Language build the matrix by compare-and-set", async () => {
  const h = await run(html("delivery_matrix"), { contract: page({ outputs: OUTS, checks: [] }) });
  assert.equal(h.sample(), true);
  assert.equal(h.did.lists.filter((l) => l.slot === "outputs").length, 2, "paged on");
  h.btn("#dm-setup .u-btn", "Set up for this project").click();
  await settle(60);
  assert.match(h.text(), /No deliveries set up/);
  assert.match(h.text(), /Live/);
  assert.equal(h.sample(), false);
  assert.doesNotMatch(h.text(), /Night Ferry|YouTube/);
  h.btn("#dm-setup .u-btn", "Destination").click();
  h.$("#dm-setup input").value = "Web";
  h.btn("#dm-setup .u-btn", "Add").click();
  await settle(60);
  h.btn("#dm-setup .u-btn", "Language").click();
  h.$("#dm-setup input").value = "de";
  h.btn("#dm-setup .u-btn", "Add").click();
  await settle(60);
  assert.deepEqual(h.did.sets.map((s) => s.expectedRev), [0, 1, 2]);
  assert.equal(h.$$(".dm-cell").length, 1);
  assert.match(h.$(".dm-cell").textContent, /Missing/);
  assert.deepEqual(h.did.store["delivery_matrix_v1:live"].value.matrix.destinations[0].langs, ["DE"]);
});

test("delivery_matrix P1: a raced set reads again and applies once more; refused it says Not saved; over the cap it says so", async () => {
  let once = true;
  const raced = await run(html("delivery_matrix"), { contract: page({ outputs: OUTS, checks: [] }), store: { "delivery_matrix_v1:live": { matrix: MATRIX } }, race: () => { const r = once; once = false; return r; } });
  raced.btn("#dm-setup .u-btn", "Language").click();
  raced.$("#dm-setup input").value = "FR";
  raced.btn("#dm-setup .u-btn", "Add").click();
  await settle(80);
  assert.deepEqual(raced.did.sets.map((s) => s.expectedRev), [1, 2], "read again at the raced entry_rev");
  assert.ok(raced.did.toasts.includes("FR added"));
  const refused = await run(html("delivery_matrix"), { store: { "delivery_matrix_v1:live": { matrix: MATRIX } }, storeRefuse: () => true });
  refused.btn("#dm-setup .u-btn", "Language").click();
  refused.$("#dm-setup input").value = "FR";
  refused.btn("#dm-setup .u-btn", "Add").click();
  await settle(80);
  assert.ok(refused.did.toasts.includes("Not saved \u00b7 Retry"));
  assert.ok(!refused.did.toasts.includes("FR added"));
  const big = await run(html("delivery_matrix"), { store: { "delivery_matrix_v1:live": { matrix: { ...MATRIX, episode: "x".repeat(50000) } } } });
  big.btn("#dm-setup .u-btn", "Language").click();
  big.$("#dm-setup input").value = "FR";
  big.btn("#dm-setup .u-btn", "Add").click();
  await settle(80);
  assert.ok(big.did.toasts.includes("Too large to save"));
  assert.equal(big.did.sets.length, 0);
});

test("delivery_matrix P2-7: a kept matrix naming what it never declared is made safe; another's change lands live", async () => {
  const bad = { ...MATRIX, cells: MATRIX.cells.concat([{ dest: "ghost", lang: "EN", output: "o1" }, { dest: "web", lang: "XX", output: "o2" }]) };
  const h = await run(html("delivery_matrix"), { contract: page({ outputs: OUTS, checks: [] }), store: { "delivery_matrix_v1:live": { matrix: bad } } });
  assert.equal(h.$$(".dm-cell").length, 1);
  h.$("#dm-q").value = "web";
  h.$("#dm-q").dispatch("input");
  assert.equal(h.$$(".dm-cell").length, 1);
  await h.pushStore("delivery_matrix_v1:live", { matrix: { ...MATRIX, languages: ["EN", "FR"], destinations: [{ ...MATRIX.destinations[0], langs: ["EN", "FR"] }] } });
  assert.equal(h.$$(".dm-cell").length, 2);
});

test("delivery_matrix M4/M1: the true peak is held to its destination's ceiling; the state tabs dim the rest", async () => {
  const h = await run(html("delivery_matrix"));
  h.$('.dm-cell[data-id="broadcast:FR"]').click();
  const off = h.$$(".dm-mr [data-off]").map((e) => e.textContent);
  assert.ok(off.some((t) => /dBTP/.test(t)), `Broadcast's \u22122.0 dBTP ceiling flags ${off}`);
  h.did.bar.onChange("missing");
  await settle();
  assert.equal(h.$$(".dm-cell").length, 11);
  assert.equal(h.$$(".dm-cell[data-dim]").length, 8);
  assert.equal(h.$$("#dm-grid tr").length, 4, "a header row and one per destination shown");
});

/* ---- Step 4b (Review 2 #46751): half-done picks, first reads, the setup bar ---- */
/* A write stub that lands each patch on the fixture (as the hub would) and answers `fail(n)` for the n-th write. */
const landing = (fx, fail = () => null) => {
  let n = 0;
  return (slot, op, input, opts) => {
    n++;
    const no = fail(n);
    if (no && no !== "landed") return { ok: false, code: no };
    const row = fx[slot].find((r) => r.id === input.id);
    for (const [k, v] of Object.entries(input.cells)) { if (v === null) delete row.cells[k]; else row.cells[k] = v; }
    row.rev = String(Number(row.rev) + 1);
    return no === "landed" ? { ok: false, code: "unknown_outcome" } : { ok: true, data: { id: row.id, rev: row.rev }, rev: "g2" };
  };
};

test("selects_board P2-A: a pick whose second sheet is cancelled says what was taken and what stands, reloads, and shows 2 preferred to choose from", async () => {
  const fx = plain(SB_LIVE);
  const h = await run(html("selects_board"), { contract: page(fx), write: landing(fx, (n) => (n === 2 ? "denied" : null)) });
  h.$('.sb-row[data-id="L-1"]').click();
  const lists = h.did.lists.length;
  roleBtn(h, 2, "Preferred").click();
  await settle(200);
  assert.equal(h.did.writes.length, 2);
  assert.ok(h.did.toasts.includes("L-1 \u00b7 T2 preferred \u00b7 T1 still preferred"), String(h.did.toasts));
  assert.ok(!h.did.toasts.includes("Not changed"));
  assert.ok(h.did.lists.length > lists, "read again");
  h.$('.sb-row[data-id="L-1"]').click();
  assert.match(h.text(), /2 preferred \u00b7 choose one/);
  assert.match(h.$('.sb-row[data-id="L-1"]').textContent, /2 preferred/);
  assert.match(h.$$(".sb-pick")[0].textContent, /None/, "never the lowest take shown as the pick");
});

test("P2-B: a first read that fails is read again through the backoff (Selects goes live); Delivery applies a first read that lands late or fails", async () => {
  let first = true;
  const sb = await run(html("selects_board"), { contract: (slot, input) => { if (slot === "takes" && first) { first = false; return { ok: false, code: "unavailable" }; } return page(SB_LIVE)(slot, input); } });
  assert.equal(sb.sample(), true);
  await settle(2600);
  assert.equal(sb.$$(".sb-row").length, 2);
  assert.match(sb.text(), /Live/);
  const slow = await run(html("delivery_matrix"), { contract: (slot, input) => (slot === "outputs" ? new Promise((r) => setTimeout(() => r(page({ outputs: OUTS })(slot, input)), 1500)) : page({ checks: [] })(slot, input)), store: { "delivery_matrix_v1:live": { matrix: MATRIX } } });
  assert.match(slow.$(".dm-cell").textContent, /Waiting/, "n2: before the outputs land, waiting, never a false Missing");
  await settle(1900); // two pages of outputs, each answered 1.5 s late
  assert.match(slow.$(".dm-cell").textContent, /Unchecked/, "the late first read applied");
  let once = true;
  const failed = await run(html("delivery_matrix"), { contract: (slot, input) => { if (slot === "outputs" && once) { once = false; return { ok: false, code: "unavailable" }; } return page({ outputs: OUTS, checks: [] })(slot, input); }, store: { "delivery_matrix_v1:live": { matrix: MATRIX } } });
  assert.match(failed.$(".dm-cell").textContent, /Waiting/);
  await settle(2600);
  assert.match(failed.$(".dm-cell").textContent, /Unchecked/, "read again and applied");
});

test("delivery_matrix P2-C: a reload or another's change never takes what is being typed in the setup bar", async () => {
  const h = await run(html("delivery_matrix"), { contract: page({ outputs: OUTS, checks: [] }), store: { "delivery_matrix_v1:live": { matrix: MATRIX } } });
  h.btn("#dm-setup .u-btn", "Destination").click();
  const input = h.$("#dm-setup input");
  assert.equal(h.doc.activeElement, input, "focused as the form opens");
  input.value = "Festival screen";
  h.$('.dm-cell[data-id="web:EN"]').focus();
  await h.tell("checks");
  await h.pushStore("delivery_matrix_v1:live", { matrix: { ...MATRIX, episode: "Ep 3" } });
  assert.equal(input.isConnected, true);
  assert.equal(input.value, "Festival screen");
  assert.notEqual(h.doc.activeElement, input, "never takes focus back");
  h.btn("#dm-setup .u-btn", "Add").click();
  await settle(60);
  assert.ok(h.did.toasts.includes("Festival screen added"));
});

test("delivery_matrix m1/m6: a destination with no ceiling says Not set; the cap counts UTF-8 bytes", async () => {
  const bare = { ...MATRIX, destinations: [{ ...MATRIX.destinations[0], peak: "" }] };
  const h = await run(html("delivery_matrix"), { store: { "delivery_matrix_v1:live": { matrix: bare } } });
  h.$('.dm-cell[data-id="web:EN"]').click();
  assert.doesNotMatch(h.$("#dm-insp").textContent, /1\.0 dBTP/);
  assert.match(h.$(".dm-mr").textContent, /True peak\u2013Not set/);
  const wide = await run(html("delivery_matrix"), { store: { "delivery_matrix_v1:live": { matrix: { ...MATRIX, episode: "\u20ac".repeat(17000) } } } });
  wide.btn("#dm-setup .u-btn", "Language").click();
  wide.$("#dm-setup input").value = "FR";
  wide.btn("#dm-setup .u-btn", "Add").click();
  await settle(80);
  assert.ok(wide.did.toasts.includes("Too large to save"), "17,000 three-byte characters are over 48 KiB");
});

test("caption_timing m5: a save whose answer was lost but landed is no draft after the reload (no Source changed, clean)", async () => {
  const fx = { cues: [settingsRow(), cue(1, 0, 24), cue(2, 40, 64)], source: [] };
  const h = await run(html("caption_timing"), { contract: page(fx), write: landing(fx, () => "landed") });
  h.$('.ct-row[data-id="c1"]').click();
  h.$$(".ct-nudge")[1].querySelectorAll(".u-btn").find((b) => b.textContent === "+1f").click();
  h.btn("#ct-acts .u-btn", "Save").click();
  await settle(250);
  assert.ok(h.did.toasts.some((t) => /May have saved/.test(t)));
  h.$('.ct-row[data-id="c1"]').click();
  assert.doesNotMatch(h.text(), /Source changed/);
  assert.equal(h.did.dirty.at(-1), false);
  assert.match(h.$('.ct-row[data-id="c1"]').textContent, /00:00:01:01/, "the row's own new out point");
});

/* ---- Step 4c (Review 2b #47386): newest read wins; a lost later write said honestly; focus kept ---- */
test("P2-D: a slow first read that lands after a newer reload is skipped (the 4 takes stay, not the first read's 2)", async () => {
  let first = true;
  const h = await run(html("selects_board"), {
    contract: (slot, input) => {
      if (slot === "takes" && first) { first = false; return new Promise((r) => setTimeout(() => r(page({ takes: SB_LIVE.takes.slice(0, 2) })(slot, input)), 1500)); }
      return page(SB_LIVE)(slot, input);
    },
  });
  await h.tell("takes");
  assert.equal(h.$$(".sb-row").length, 2, "the reload's 4 takes: 2 shots");
  await settle(500);
  assert.equal(h.$$(".sb-row").length, 2, "the late first read (1 shot) never replaces them");
});

test("selects_board n1/n3: a later write lost or raced is said as may have landed or changed elsewhere; the pressed control keeps focus", async () => {
  for (const [code, said] of [["unknown_outcome", "L-1 \u00b7 T2 preferred \u00b7 T1 may have been cleared \u00b7 reloading"], ["conflict", "L-1 \u00b7 T2 preferred \u00b7 T1 changed elsewhere \u00b7 reloading"]]) {
    const fx = plain(SB_LIVE);
    const h = await run(html("selects_board"), { contract: page(fx), write: landing(fx, (n) => (n === 2 ? code : null)) });
    h.$('.sb-row[data-id="L-1"]').click();
    await settle(160);
    roleBtn(h, 2, "Preferred").focus();
    roleBtn(h, 2, "Preferred").click();
    await settle(200);
    assert.ok(h.did.toasts.includes(said), `${code}: ${h.did.toasts}`);
    assert.ok(!h.did.toasts.some((t) => /still preferred/.test(t)), code);
    const a = h.doc.activeElement;
    assert.equal(a.textContent, "Preferred", `${code}: focus kept`);
    assert.equal(a.closest(".sb-take").getAttribute("data-take"), "t2");
  }
});

/* ---- The visual polish: one mark per meaning, held where a picture alone would not hold it ---- */
for (const slug of Object.keys(VIEWS)) {
  test(`${slug}: the fault tone is a word, an icon or a hairline, never a fill; its search has no line; no brief carries a context`, () => {
    const css = /<style>([\s\S]*?)<\/style>/.exec(ownOf(html(slug)))[1].replace(/\/\*[\s\S]*?\*\//g, "");
    const faults = [...css.matchAll(/([^{}]+)\{([^{}]*--u-fault[^{}]*)\}/g)];
    // A state's tone is the shared sheet's (`data-tone`); what is left is drawn by the View: the strip's lines, a figure off its limit.
    assert.equal(faults.length, { selects_board: 0, caption_timing: 3, delivery_matrix: 1 }[slug]);
    for (const [, sel, body] of faults) for (const d of body.split(";").filter((x) => x.includes("--u-fault"))) assert.match(d, /^\s*(?:color: var\(--u-fault\)|border-(?:inline-start|bottom):\s*[23]px solid var\(--u-fault\))$/, `${sel.trim()} {${d}}`);
    assert.match(html(slug), /<div class="u-bar-q" id="[a-z]+-find" hidden><input class="u-input"/, "the bar's own search");
    assert.doesNotMatch(css, /u-bar-q|\.u-input[^{]*\{[^}]*border/, "which the View draws no line on");
    assert.doesNotMatch(html(slug), /\bcontext\b/);
  });
}

test("selects_board: a shot's takes are marked in the list, its picks said as slates, each role one column; the brief says the takes it asks about", async () => {
  const h = await run(html("selects_board"));
  const marks = h.$$('.sb-row[data-id="1-03"] .sb-n');
  assert.deepEqual(marks.map((n) => n.textContent), ["1", "2", "3", "4", "5", "6", "7"]);
  const of = (k, v) => marks.filter((n) => (v ? n.getAttribute(k) === v : n.hasAttribute(k))).map((n) => n.textContent);
  assert.deepEqual([of("data-role", "preferred"), of("data-role", "alternate"), of("data-new").length], [["3"], ["2"], 1]);
  assert.match(h.$('.sb-row[data-id="1-03"] .sb-strip').getAttribute("aria-label"), /T3 preferred/);
  h.$('.sb-row[data-id="1-03"]').click();
  const [pref, alt] = h.$$(".sb-pick").map((e) => e.textContent);
  assert.match(pref, /^PreferredT3\d+\.\d s.*\d\d:\d\d:\d\d:\d\d \u2192 \d\d:\d\d:\d\d:\d\d.+\.mov r1$/);
  assert.match(alt, /^AlternateT2/);
  assert.equal(h.$$('.sb-role [aria-pressed="true"]').length, 2, "one mark in each column");
  assert.deepEqual(h.$$(".sb-round").map((e) => e.textContent), ["Round 1", "Round 2 pickups"]);
  h.key("d");
  const facts = h.did.discuss.at(-1).facts.map((f) => f[0]);
  assert.ok(facts.includes("T3 preferred") && facts.includes("T2 alternate") && facts.some((f) => / pickup$/.test(f)), String(facts));
  // Relinked since it was picked: the slate says both revisions.
  h.$('.sb-row[data-id="2-05"]').click();
  assert.match(h.$$(".sb-pick")[0].textContent, /\.mov r1 to r2$/);
});

test("caption_timing: every line in the list says its reading speed, the one over the limit marked; the strip has a time under it", async () => {
  const h = await run(html("caption_timing"));
  assert.equal(h.$$(".ct-v").length, 71, "36 cues in two languages, one French line missing");
  const over = h.$$(".ct-v[data-over]");
  assert.deepEqual([...new Set(over.map((e) => e.closest(".ct-row").getAttribute("data-id")))], ["cue-12"]);
  assert.deepEqual(h.$$(".ct-tick").map((e) => e.textContent), ["00:00", "00:05", "00:10", "00:15", "00:20", "00:25", "00:30", "00:35", "00:40"]);
  assert.match(h.$(".sk-call .sk-dl").textContent, /Cue 23 ends00:00:30:00Cue 24 starts00:00:29:17Over by7 frames/);
  const two = await run(html("caption_timing"), { contract: page({ cues: [settingsRow(), cue(1, 0, 96, { en: "First line\nand the second" })], source: [] }) });
  assert.equal(two.$('.ct-row[data-id="c1"] .ct-lt').textContent, "First line\nand the second", "a line break is kept as written");
  assert.match(two.$(".ct-line-h").textContent, /2 lines, longest 14/);
  // What a missing or a fast line has room for is said beside it: 20 frames at 24 fps, 20 characters a second.
  h.$('.ct-row[data-id="cue-30"]').click();
  assert.match(h.$(".sk-call .sk-dl").textContent, /FR lineNoneRoom for16 chars/);
});

test("delivery_matrix: a language says how many of its deliveries are checked, a destination shows its picture shape, a checked cell is told from one that needs work", async () => {
  const h = await run(html("delivery_matrix"));
  const cells = json("delivery_matrix", "sample.json").matrix.destinations;
  const heads = h.$$("#dm-grid thead th").slice(1);
  assert.deepEqual(heads.map((e) => e.textContent.replace(/\d+\//, "/")), ["EN", "FR", "DE", "AR"].map((l) => `${l}/${cells.filter((d) => d.langs.includes(l)).length}`));
  assert.equal(heads.reduce((n, e) => n + Number(/(\d+)\//.exec(e.textContent)[1]), 0), 8, "the 8 checked, split by language");
  const reels = h.$$(".dm-ar i").map((i) => [parseInt(i.style.width, 10), parseInt(i.style.height, 10)]);
  assert.equal(reels.length, 6);
  assert.ok(reels[0][0] > reels[0][1] && reels[1][0] < reels[1][1] && reels[4][0] === reels[4][1], "16:9 lies, 9:16 stands, 1:1 is square");
  assert.equal(h.$$('.dm-cell[data-st="ok"]').length, 8);
  assert.match(h.$('.dm-cell[data-id="youtube:AR"]').textContent, /MissingNo file/);
  // The sheet names each requirement once: the specification under it never repeats one.
  h.$('.dm-cell[data-id="youtube:FR"]').click();
  assert.deepEqual(h.$$(".sk-dl").at(-1).querySelectorAll("dt").map((e) => e.textContent), ["Format", "Audio", "Aspect", "Languages"]);
  h.key("d");
  assert.ok(h.did.discuss.at(-1).facts.some((f) => f[0] === "Required" && /LUFS/.test(f[1])));
});

/* Owner note on the Group A sign-off ("Text sizing is not uniform", Delivery's Evidence): one value size a panel. */
test("inspector rows: every value is one size and one face, never the frame's own size (13px on a desk, 15px on a phone) beside it", async () => {
  // The shared sheet sets a detail's facts (`.sk-dl`); a View sizes none of them again, and its own figures are the page's size.
  for (const slug of Object.keys(VIEWS)) {
    const css = /<style>([\s\S]*?)<\/style>/.exec(ownOf(html(slug)))[1].replace(/\/\*[\s\S]*?\*\//g, "");
    assert.doesNotMatch(css, /\.sk-dl/, slug);
    const own = { selects_board: [], caption_timing: [".ct-at"], delivery_matrix: [] }[slug];
    for (const rule of own) assert.match(css, new RegExp(`\\${rule} \\{[^}]*font: 500 var\\(--u-fs\\)/20px var\\(--u-mono\\)`), `${slug} ${rule}`);
    if (slug === "delivery_matrix") assert.doesNotMatch(css, /\.dm-(?:mr|code|cs)(?: :is\([^)]*\))? \{[^}]*font(?:-size)?: /, "measured figures too");
  }
  const h = await run(html("delivery_matrix"));
  for (const id of ["youtube:EN", "youtube:FR", "youtube:AR"]) {
    h.$(`.dm-cell[data-id="${id}"]`).click();
    const vals = h.$$('.u-isec[aria-label="Evidence"] .sk-dl dd');
    assert.equal(vals.length, 3, `${id}: Output, Check, Receipt`);
    assert.ok(vals.every((v) => !v.className || v.className === "u-mono"), `${id}: one size, an id in mono`);
  }
});

/* Post-rollout polish m1-m3 (waves/active #50197); measured in Chrome by stock-views-video-production-browser.test.mjs. */
test("a narrow split pane is measured by the list's own width, never on a phone; a caption is as tall as its lines without field-sizing", async () => {
  for (const slug of ["selects_board", "caption_timing", "delivery_matrix"]) assert.ok(ownOf(html(slug)).includes(".u-split:not([data-stack]) > .u-split-list { container: u-page / inline-size; }"), slug);
  // The matrix scrolls inside its own frame, never the page: a language is at least 104px, its heads and its destinations stay.
  assert.match(html("delivery_matrix"), /#dm-grid \{ flex: 1 1 auto; min-height: 0; overflow: auto;/);
  assert.match(html("delivery_matrix"), /\n\.dm-mx \{ min-width: calc\(200px \+ 104px \* var\(--dm-langs, 4\)\)/);
  assert.match(html("delivery_matrix"), /\.dm-mx tbody th \{ position: sticky; inset-inline-start: 0;/);
  const h = await run(html("caption_timing"), { contract: page({ cues: [settingsRow(), cue(1, 0, 48)], source: [] }) });
  h.$('.ct-row[data-id="c1"]').click();
  const ta = h.$$(".ct-line textarea")[0];
  assert.equal(ta.rows, ta.value.split("\n").length);
  for (const [said, rows] of [["One\nTwo", 2], ["One\nTwo\nThree", 3], ["", 1]]) {
    ta.value = said;
    ta.dispatch("input");
    assert.equal(ta.rows, rows, JSON.stringify(said));
  }
});
