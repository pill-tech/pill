// The Sales & Revenue built-in Views (`itm_01MACW0WZPEXT5DD6GBHJ7ANZ1`, wiki `niches/views-pass3-group-c` and
// `niches/sales`): Pipeline, Deal Room and Objections, each a stock View package in
// pill/crates/hub/stock_views/sales/<slug>/ (manifest.json, index.html, sample.json). Held here: each manifest to the
// closed spec-2 schema and the frozen contract catalog, each bundle to the kit's lint and Direction A, each bundle's
// embedded preview sample to its sample.json, and each sample to the facts its View is built to show (totals never
// summed across currencies, a promise without an owner after the sponsor left, ten mentions on one call counting as
// one deal).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { Script } from "node:vm";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/sales");
const read = (slug, file) => readFileSync(`${ROOT}/${slug}/${file}`, "utf8");
const json = (slug, file) => JSON.parse(read(slug, file));
const VIEWS = {
  pipeline: { id: "sales.pipeline", title: "Pipeline", contracts: ["crm.pipeline@1"] },
  deal_room: { id: "sales.deal_room", title: "Deal Room", contracts: ["crm.pipeline@1", "work.items@1", "storage.table@1"] },
  objections: { id: "sales.objections", title: "Objections", contracts: ["storage.table@1", "crm.pipeline@1"] },
};
/** The eight frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`). */
const CATALOG = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
/** The niche's workflow guides (`workflow_guides/packs/sales.rs`), as a manifest names them: dotted snake_case words. */
const GUIDES = ["sales.account_research", "sales.outreach_drafts", "sales.discovery_objections", "sales.cpq_proposals", "sales.forecast_retention"];
const embedded = (html) => JSON.parse(/var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html)[1]);
const scripts = (html) => [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
const styles = (html) => [...html.matchAll(/<style>([\s\S]*?)<\/style>/g)].map((m) => m[1]).join("\n");

for (const [slug, want] of Object.entries(VIEWS)) {
  test(`${slug}: the manifest is the closed spec-2 schema, a project View on Kit 2 reading frozen contracts`, () => {
    const m = json(slug, "manifest.json");
    assert.deepEqual(Object.keys(m), KEYS);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, want.id);
    assert.match(m.template_version, /^\d+\.\d+\.\d+$/);
    assert.equal(m.niche, "sales");
    assert.equal(m.title, want.title);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout));
    assert.ok(ICON_NAMES.includes(m.icon), `icon ${m.icon}`);
    assert.ok(GUIDES.includes(m.workflow_id), `workflow ${m.workflow_id}`);
    assert.match(m.workflow_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/, "dotted lowercase words, as build.rs holds them");
    assert.ok(m.summary.length > 20 && m.summary.length <= 160, "one line of at most 160 (STOCK_VIEW_SUMMARY_MOST)");
    assert.deepEqual([...new Set(m.contracts.map((c) => c.contract))].sort(), [...want.contracts].sort());
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c), ["slot", "contract", "mode", "optional", "fallback"]);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(CATALOG.includes(c.contract), c.contract);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store");
    }
    assert.equal(new Set(m.contracts.map((c) => c.slot)).size, m.contracts.length, "slots are unique");
    assert.ok(m.contracts.some((c) => !c.optional), "one required slot");
  });

  test(`${slug}: the bundle passes the kit's lint and holds Direction A`, () => {
    const html = read(slug, "index.html");
    assert.deepEqual(lintPage(html), []);
    assert.match(html, /^<main class="u-page sv [a-z]+" id="sv" data-layout="full">/);
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|position:\s*fixed|\b100d?vh\b|https?:|@import|@font-face/i);
    assert.doesNotMatch(styles(html), /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i, "tokens only");
    assert.doesNotMatch(html, /orange|amber/i);
    assert.doesNotMatch(html, /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/u, "no emoji");
    // Native to Pill: a discussion it opens, the slots it reads, the kit's split and filter, then ready.
    for (const call of ["pill.discuss(", "pill.contract.call(", 'pill.call("record.rows"', "pill.contract.subscribe(", "pill.ui.splitPane(", "pill.ui.filterBar(", "pill.ui.timeline(", "pill.ready()"]) assert.ok(html.includes(call), call);
    assert.equal(scripts(html).length, 1, "one script");
    assert.doesNotMatch(html, /\b(thr|out|prj|spg)_[0-9A-HJKMNP-TV-Z]{26}\b/, "no record ids baked in");
    // The kit's minimal inspector, pill controls, no boxes: no 1px outline on a row, card or token.
    for (const k of ["u-insp-head", "u-insp-sec", "u-insp-kv", "u-insp-link"]) assert.ok(html.includes(k), k);
    assert.doesNotMatch(styles(html), /border:\s*1px solid/, "no 1px box outlines");
    // Quiet by type, not by fill: a state is a plain word, the fault tone colours words and one hairline, never a surface.
    const rules = [...styles(html).replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim(), m[2]]);
    for (const [sel, body] of rules) {
      if (/\.sv-tok|\.ob-old|\.sv-attn(?![\w-])/.test(sel)) assert.doesNotMatch(body, /background|border-radius|border:\s/, `${sel} has no fill or box`);
      assert.doesNotMatch(body, /background[^;]*--u-fault/, `${sel}: the fault tone never fills`);
    }
    for (const s of scripts(html)) new Script(s, { filename: `${slug}/index.html` });
  });

  test(`${slug}: the preview sample embedded in the bundle is sample.json`, () => {
    const html = read(slug, "index.html");
    assert.deepEqual(embedded(html), json(slug, "sample.json"));
    const links = json(slug, "sample.json").links;
    assert.ok(links && links.discussion && links.outcome, "linked discussion and outcome are named by title");
    assert.equal(json(slug, "sample.json").as_of, "2026-12-21", "dates are read against a fixed day");
  });

  test(`${slug}: every slot the bundle calls is one its manifest declares`, () => {
    const html = read(slug, "index.html");
    const slots = new Set(json(slug, "manifest.json").contracts.map((c) => c.slot));
    const called = new Set([...html.matchAll(/(?:listSlot|call)\("([a-z_]+)"/g)].map((m) => m[1]));
    assert.ok(called.size > 0);
    for (const s of called) assert.ok(slots.has(s), `${slug} calls an undeclared slot ${s}`);
  });
}

test("pipeline: 27 deals over five open stages, totals per currency, the stale, undated, duplicate, denied and conflicting", () => {
  const s = json("pipeline", "sample.json");
  const html = read("pipeline", "index.html");
  // The stages are the View's own vocabulary, never the sample's.
  assert.equal(s.stages, undefined);
  const open = ["qualify", "discovery", "proposal", "negotiate", "commit"];
  for (const id of [...open, "won", "lost"]) assert.match(html, new RegExp(`\\{ id: "${id}", label: `));
  assert.match(html, /\{ id: "commit", label: "Commit", requires: \["signer"\] \}/);
  assert.doesNotMatch(JSON.stringify(s) + html, /HubSpot/, "provider-neutral");
  assert.equal(s.deals.length, 27);
  assert.equal(new Set(s.deals.map((d) => d.id)).size, 27);
  for (const d of s.deals) {
    assert.ok([...open, "won", "lost"].includes(d.stage_id), d.id);
    assert.match(d.amount_minor, /^\d+$/, "minor units, as an integer string");
    assert.ok(["USD", "EUR"].includes(d.currency));
  }
  const live = s.deals.filter((d) => open.includes(d.stage_id));
  assert.deepEqual(open.map((id) => live.filter((d) => d.stage_id === id).length), [5, 5, 5, 4, 3]);
  const sum = (c) => live.filter((d) => d.currency === c).reduce((n, d) => n + Number(d.amount_minor), 0);
  assert.deepEqual([sum("USD"), sum("EUR")], [87500000, 24200000], "USD 875,000 and EUR 242,000 open, never one sum");
  const day = (iso) => Date.UTC(+iso.slice(0, 4), +iso.slice(5, 7) - 1, +iso.slice(8, 10)) / 864e5;
  const stale = live.filter((d) => day(s.as_of) - day(d.last_activity) > 14).map((d) => d.id);
  assert.deepEqual(stale.sort(), ["DL-1024", "DL-1036", "DL-1039", "DL-1044", "DL-1050"]);
  assert.deepEqual(live.filter((d) => !d.close).map((d) => d.id).sort(), ["DL-1024", "DL-1041", "DL-1044"]);
  const dup = s.deals.find((d) => d.duplicate_of);
  assert.equal(dup.title, s.deals.find((d) => d.id === dup.duplicate_of).title, "a duplicate name");
  assert.ok(s.deals.some((d) => d.stage_id === "negotiate" && !d.signer), "a move to Commit is refused");
  assert.ok(s.deals.filter((d) => d.stage_id === "commit").every((d) => d.signer), "every Commit deal names its signer");
  const c = s.deals.find((d) => d.conflict);
  assert.equal(c.id, "DL-1037");
  assert.deepEqual(c.conflict.fields.map((f) => f.field), ["amount_minor", "close"]);
  assert.ok(c.conflict.fields.every((f) => f.mine !== f.theirs));
});

test("deal room: 16 promises over five milestones; the departed sponsor's three are without an owner", () => {
  const s = json("deal_room", "sample.json");
  assert.equal(s.commitments.length, 16);
  const ids = new Set(s.commitments.map((c) => c.id));
  for (const c of s.commitments) {
    assert.ok(s.milestones.some((m) => m.id === c.milestone), c.id);
    assert.ok(c.owner === null || s.people.some((p) => p.id === c.owner), c.id);
    assert.ok(["ours", "buyer"].includes(c.side));
    assert.ok(["open", "done", "blocked"].includes(c.state));
    if (c.blocked_by) assert.ok(ids.has(c.blocked_by), c.id);
    if (c.task) assert.ok(s.tasks[c.task], c.task);
    if (c.due_confirmed) assert.equal(c.due_confirmed, c.due_proposed, "a confirmed date is the proposed one, confirmed");
  }
  const left = s.people.filter((p) => p.left).map((p) => p.id);
  assert.deepEqual(left, [s.sponsor_change.from]);
  const orphans = s.commitments.filter((c) => !c.owner && c.state !== "done");
  assert.deepEqual(orphans.map((c) => c.id), ["C-05", "C-06", "C-07"]);
  assert.ok(orphans.every((c) => c.was_owner === s.sponsor_change.from), "their history keeps who owned them");
  const overdue = s.commitments.filter((c) => c.state !== "done" && (c.due_confirmed || c.due_proposed) < s.as_of).map((c) => c.id);
  assert.deepEqual(overdue, ["C-02", "C-05"]);
  assert.ok(s.commitments.some((c) => !c.due_confirmed) && s.commitments.some((c) => c.due_confirmed), "proposed and buyer-confirmed dates both");
  assert.deepEqual([s.deal.id, s.deal.currency], ["DL-1042", "USD"]);
  assert.equal(s.deal.amount_minor, json("pipeline", "sample.json").deals.find((d) => d.id === "DL-1042").amount_minor, "the same deal as the Pipeline's");
});

test("objections: 34 excerpts over 8 topics and 9 deals; ten mentions on one call are one affected deal", () => {
  const s = json("objections", "sample.json");
  assert.equal(s.topics.length, 8);
  assert.equal(s.excerpts.length, 34);
  const deals = new Set(s.excerpts.map((x) => x.deal));
  assert.equal(deals.size, 9);
  for (const x of s.excerpts) {
    assert.ok(s.topics.some((t) => t.id === x.topic), x.id);
    assert.ok(s.deals.some((d) => d.id === x.deal), x.id);
    assert.match(x.at, /^\d{2}:\d{2}$/);
    assert.ok(s.responses.some((r) => r.topic === x.topic && r.deal === x.deal), `${x.id} has a response row`);
    assert.doesNotMatch(x.text, /@|\b\d{3}[ -]?\d{3,4}\b/, "redacted: no addresses or numbers to reach anyone");
  }
  const eu = s.excerpts.filter((x) => x.topic === "OBJ-01");
  assert.equal(eu.length, 14);
  assert.equal(new Set(eu.map((x) => x.deal)).size, 4);
  assert.equal(eu.filter((x) => x.deal === "D-42" && x.call_on === "2026-12-09").length, 10, "ten mentions on one call");
  const rev = (t) => (t.answers.at(-1)?.rev ?? 0);
  const outdated = s.responses.filter((r) => r.state === "answered" && r.rev < rev(s.topics.find((t) => t.id === r.topic)));
  assert.deepEqual(outdated.map((r) => `${r.topic} ${r.deal}`), ["OBJ-01 D-42", "OBJ-01 D-39", "OBJ-04 D-19"]);
  for (const t of s.topics) t.answers.forEach((a, i) => assert.equal(a.rev, i + 1, `${t.id} revisions in order`));
  assert.ok(s.topics.some((t) => !t.answers.length), "a topic with no answer yet");
  assert.ok(s.responses.every((r) => (r.state === "open") === (r.rev === null)), "an open response names no revision");
});

// ---- Behaviour: each bundle's one script run in a vm against a small DOM and a stub `pill` ----

const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 };
class Text0 { constructor(t) { this.nodeType = 3; this._t = String(t); this.parentElement = null; } get textContent() { return this._t; } set textContent(v) { this._t = String(v); } }
const selParts = (s) => s.trim().split(/\s+/).map((part) => {
  const m = { tag: null, cls: [], attrs: [] };
  part.replace(/^[a-z][a-z0-9]*/i, (t) => ((m.tag = t.toUpperCase()), "")).replace(/\.([\w-]+)/g, (_, c) => (m.cls.push(c), "")).replace(/\[([\w-]+)(?:="([^"]*)")?\]/g, (_, a, v) => (m.attrs.push([a, v]), ""));
  return m;
});
const matchOne = (el, m) => el.nodeType === 1 && (!m.tag || el.tagName === m.tag) && m.cls.every((c) => el.cls.has(c)) && m.attrs.every(([a, v]) => (v === undefined ? el.attrs.has(a) : el.attrs.get(a) === v));
const matches = (el, sel) => sel.split(",").some((s) => {
  const parts = selParts(s);
  if (!matchOne(el, parts.at(-1))) return false;
  let at = el.parentElement;
  for (let i = parts.length - 2; i >= 0; i--) {
    while (at && !matchOne(at, parts[i])) at = at.parentElement;
    if (!at) return false;
    at = at.parentElement;
  }
  return true;
});
class El {
  constructor(tag) { this.nodeType = 1; this.tagName = tag.toUpperCase(); this.attrs = new Map(); this.cls = new Set(); this.childNodes = []; this.parentElement = null; this.on = {}; this.style = { setProperty() {} }; this.tabIndex = -1; this.id = ""; this.type = ""; this.draggable = false; }
  get className() { return [...this.cls].join(" "); }
  set className(v) { this.cls = new Set(String(v).split(/\s+/).filter(Boolean)); }
  get classList() { const c = this.cls; return { contains: (x) => c.has(x), add: (...x) => x.forEach((y) => c.add(y)), remove: (...x) => x.forEach((y) => c.delete(y)) }; }
  get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
  get lastChild() { return this.childNodes.at(-1) ?? null; }
  setAttribute(k, v) { this.attrs.set(k, String(v)); if (k === "id") this.id = String(v); }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  hasAttribute(k) { return this.attrs.has(k); }
  removeAttribute(k) { this.attrs.delete(k); }
  append(...ns) { for (const n0 of ns) { const n = typeof n0 === "string" ? new Text0(n0) : n0; if (n.parentElement) n.parentElement.childNodes = n.parentElement.childNodes.filter((c) => c !== n); n.parentElement = this; this.childNodes.push(n); } }
  get textContent() { return this.childNodes.map((c) => c.textContent).join(""); }
  set textContent(v) { this.childNodes = v === "" || v == null ? [] : [new Text0(v)]; }
  addEventListener(t, f) { (this.on[t] = this.on[t] || []).push(f); }
  removeEventListener() {}
  click() { const ev = { type: "click", target: this, preventDefault() {}, stopPropagation() { ev.stopped = true; } }; for (let at = this; at && !ev.stopped; at = at.parentElement) for (const f of at.on.click || []) f(ev); }
  closest(sel) { for (let at = this; at; at = at.parentElement) if (matches(at, sel)) return at; return null; }
  querySelectorAll(sel) { const out = []; const walk = (n) => n.children.forEach((c) => { if (matches(c, sel)) out.push(c); walk(c); }); walk(this); return out; }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  focus() {}
  scrollIntoView() {}
  scrollTo() {}
}
const tick = async (n = 6) => { for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0)); };

/**
 * Mounts a bundle. `slots` answers each slot's `list` from its rows (100 a page, `next` a cursor), refusing a
 * limit over 100 as the hub does; `write` answers each write. `pick`, `menu` and `confirm` stand in for the app's.
 */
function mount(slug, { slots = {}, write = () => ({ ok: true, data: null, rev: "r2" }), pick = () => null, menu = () => null, confirm = () => true, narrow = false } = {}) {
  const html = read(slug, "index.html");
  const body = new El("body");
  const page = html.slice(0, html.indexOf("<style>"));
  const stack = [body];
  for (const m of page.matchAll(/<(\/?)([a-z0-9]+)([^>]*)>/gi)) {
    if (m[1]) { stack.pop(); continue; }
    const e = new El(m[2]);
    for (const a of m[3].matchAll(/([\w-]+)(?:="([^"]*)")?/g)) (a[1] === "class" ? (e.className = a[2]) : e.setAttribute(a[1], a[2] ?? ""));
    stack.at(-1).append(e);
    stack.push(e);
  }
  const keys = [], sized = [];
  const doc = { body, createElement: (t) => new El(t), createTextNode: (t) => new Text0(t), getElementById: (id) => body.querySelectorAll("*").find((e) => e.id === id) ?? null, addEventListener: (t, f) => { if (t === "keydown") keys.push(f); } };
  const said = { ready: 0, briefs: [], lists: [], writes: [], toasts: [], refused: [], stores: [], copied: [] };
  let filter = null;
  const handle = () => ({ update() {}, focus() {}, destroy() {}, show() {} });
  const pill = {
    ready: () => said.ready++,
    discuss: (b) => (said.briefs.push(JSON.parse(JSON.stringify(b))), Promise.resolve()),
    toast: (m) => said.toasts.push(m),
    call: () => Promise.resolve({ tool: "record.rows", read: true, answer: { rows: [], next_cursor: null } }),
    data: { list: () => Promise.resolve([]) },
    contract: {
      call(slot, op, input, opts) {
        if (op === "list") {
          said.lists.push([slot, JSON.parse(JSON.stringify(input))]);
          if (!(input.limit >= 1 && input.limit <= 100)) { said.refused.push([slot, input.limit]); return Promise.resolve({ ok: false, code: "invalid" }); }
          const all = typeof slots[slot] === "function" ? slots[slot](input) : slots[slot] ?? [];
          if (all && !Array.isArray(all)) return Promise.resolve({ ok: false, code: all.fail, ...(all.retryAfterMs ? { retryAfterMs: all.retryAfterMs } : {}) });
          const at = input.cursor ? Number(input.cursor) : 0;
          return Promise.resolve({ ok: true, data: { items: all.slice(at, at + input.limit), next: at + input.limit < all.length ? String(at + input.limit) : null }, rev: "g1" });
        }
        said.writes.push(JSON.parse(JSON.stringify({ slot, op, input, opts })));
        return Promise.resolve(write({ slot, op, input, opts }));
      },
      subscribe: () => () => {},
    },
    store: { get: (k, o) => (said.stores.push(["get", k, o ?? null]), Promise.resolve(null)), set: (k, v, o) => (said.stores.push(["set", k, o ?? null]), Promise.resolve()) },
    select: (o) => Promise.resolve(pick(o)), menu: (o) => Promise.resolve(menu(o)), confirm: (o) => Promise.resolve(confirm(o)),
    open() {}, clipboard: { write: (t) => (said.copied.push(t), true) }, export: { csv() {} },
    ui: { filterBar: (el, o) => ((filter = o), el.append(Object.assign(new El("div"), { className: "u-filterbar-tabs" })), handle()), splitPane: (el) => (narrow && el.setAttribute("data-stack", ""), handle()), timeline: (el, o) => { for (const e of o.events) { assert.ok(e.id && e.at && e.title, `timeline event ${JSON.stringify(e)}`); assert.doesNotMatch(String(e.at), /Just now/); el.append(`${e.at} ${e.title}. `); } return handle(); }, kanban: handle, diffViewer: handle },
  };
  const ctx = { Intl, clearTimeout, setTimeout: (f, ms) => { const h = setTimeout(f, ms); h.unref?.(); return h; }, document: doc, pill, innerWidth: narrow ? 390 : 1440, addEventListener: (t, f) => { if (t === "resize") sized.push(f); }, CSS: { escape: (v) => String(v) }, crypto: globalThis.crypto, Uint8Array, Promise, JSON, Math, Date: SampleDate, Object, Array, String, Number, console };
  new Script(scripts(html)[0], { filename: `${slug}/index.html` }).runInNewContext(ctx);
  const btn = (label, root = body) => root.querySelectorAll("button").find((b) => b.textContent.trim() === label) ?? null;
  return { body, said, btn, filter: () => filter, insp: () => doc.getElementById("sv-insp"), rows: () => body.querySelectorAll(".sv-row, .pl-card"), key: (key) => keys.forEach((f) => f({ key, target: body, preventDefault() {} })), widen: () => (doc.getElementById("sv-split").removeAttribute("data-stack"), sized.forEach((f) => f())) };
}
const briefOk = (b) => {
  for (const k of ["title", "subject", "kind", "instruction", "prompt", "context"]) if (b[k] !== undefined) {
    assert.equal(typeof b[k], "string", k);
    assert.ok(b[k].length > 0 && b[k].length <= DISCUSS_MOST[k], `${k} ${b[k].length}`);
  }
  assert.ok(b.title, "a title");
  if (b.facts) {
    assert.ok(b.facts.length <= DISCUSS_MOST.facts);
    for (const [k, v] of b.facts) assert.ok(k && v && k.length <= DISCUSS_MOST.fact && v.length <= DISCUSS_MOST.fact, JSON.stringify([k, v]));
  }
};
/** Opens every record and its Discuss, and the attention strip's: each brief within the bridge's caps, nothing in it unseen. */
async function everyBrief(v, tabs = [null]) {
  let n = 0;
  for (const tab of tabs) {
    if (tab) { v.filter().onChange({ query: "", tab }); await tick(1); }
    const count = v.rows().length;
    n += count;
    for (let i = 0; i < count; i++) {
      v.rows()[i].click();
      await tick(1);
      v.btn("Discuss", v.insp().querySelector(".u-insp-acts")).click();
    }
  }
  const strip = v.body.querySelector(".sv-attn");
  if (strip && !strip.hasAttribute("hidden")) v.btn("Discuss", strip).click();
  await tick();
  assert.ok(v.said.briefs.length >= n, `${v.said.briefs.length} briefs for ${n} records`);
  v.said.briefs.forEach(briefOk);
  assert.ok(v.said.briefs.every((b) => !("context" in b)), "the host drops `context`: what matters is in the facts and the instruction");
}

for (const slug of Object.keys(VIEWS)) {
  test(`${slug}: on the sample it reads its slots 100 at most, says ready, and every record's brief fits the bridge`, async () => {
    const v = mount(slug);
    await tick();
    assert.equal(v.said.ready, 1);
    assert.deepEqual(v.said.refused, []);
    assert.ok(v.said.lists.length > 0 && v.said.lists.every(([, input]) => input.limit === 100));
    assert.match(v.body.textContent, /Sample data/);
    await everyBrief(v, slug === "pipeline" ? [null, "closed"] : [null]);
    if (slug === "pipeline") assert.ok(v.said.briefs.length >= 27, "all 27 deals, the 5 closed too");
    assert.deepEqual(v.said.writes, [], "the sample writes nothing through a slot");
    assert.ok(v.said.stores.length && v.said.stores.every(([, , o]) => o && o.scope === "member"), "a preview's edits and history are the member's own");
  });
}

test("pipeline: the sample's totals stay per currency; it opens on the 22 open deals", async () => {
  const v = mount("pipeline");
  await tick();
  const kpis = v.body.querySelector(".sv-kpis").textContent;
  assert.match(kpis, /875,000USD open/);
  assert.match(kpis, /242,000EUR open/);
  assert.match(kpis, /5Stale/);
  assert.match(kpis, /3No close date/);
  assert.equal(v.rows().length, 22);
});

const deals = (n) => Array.from({ length: n }, (_, i) => ({ id: `D${i}`, rev: `r${i}`, title: `Deal ${i}`, stage_id: "qualify", amount_minor: "100000", currency: "USD" }));
test("pipeline live: every page followed, no sample left, a move names its row with a fresh key and its revision", async () => {
  const to = ["proposal", "discovery"];
  const v = mount("pipeline", { slots: { pipeline: deals(150) }, pick: () => to.shift() });
  await tick();
  assert.deepEqual(v.said.lists.map(([, i]) => i.cursor ?? null), [null, "100"], "two pages, the second by its cursor");
  assert.equal(v.rows().length, 150);
  assert.doesNotMatch(v.body.textContent, /Sample data|DL-10|Halvorsen|HubSpot/, "no sample record, persona or source in live mode");
  assert.match(v.body.textContent, /150 deals · Live/);
  v.rows()[3].click();
  v.btn("Move ▾", v.insp()).click();
  await tick();
  v.btn("Move ▾", v.insp()).click();
  await tick();
  assert.equal(v.said.writes.length, 2);
  const [a, b] = v.said.writes;
  assert.deepEqual([a.slot, a.op, a.input], ["pipeline", "move", { id: "D3", stage_id: "proposal" }]);
  assert.deepEqual(b.input, { id: "D3", stage_id: "discovery" });
  assert.equal(a.opts.expectedRev, "r3");
  assert.equal(b.opts.expectedRev, "r2", "the revision the first write answered");
  assert.notEqual(a.opts.key, b.opts.key, "a fresh key each write");
  assert.ok(!a.opts.key.includes("D3") && !a.opts.key.includes("r3"), "never the row's id or revision");
});

for (const [code, said, rereads] of [["conflict", "Changed elsewhere · reloading", true], ["unknown_outcome", "May have saved · reloading", true], ["denied", "Not changed", false], ["unsupported", "This source is read only", false]]) {
  test(`pipeline live: a move answered ${code} says so, ${rereads ? "reads again" : "keeps what it has"}, and logs nothing`, async () => {
    const v = mount("pipeline", { slots: { pipeline: deals(3) }, pick: () => "proposal", write: () => ({ ok: false, code }) });
    await tick();
    const before = v.said.lists.length;
    v.rows()[0].click();
    v.btn("Move ▾", v.insp()).click();
    await tick();
    assert.deepEqual(v.said.toasts, [said]);
    assert.equal(v.said.lists.length > before, rereads);
    assert.doesNotMatch(v.insp().textContent, /Moved to/, "no history for a move that did not save");
  });
}

test("pipeline live: once live, a reload that fails keeps the live rows (never the sample)", async () => {
  let fail = null;
  const v = mount("pipeline", { slots: { pipeline: () => (fail ? { fail } : deals(4)) }, pick: () => "proposal", write: () => ({ ok: false, code: "conflict" }) });
  await tick();
  assert.equal(v.rows().length, 4);
  fail = "unavailable";
  const before = v.said.lists.length;
  v.rows()[0].click();
  v.btn("Move ▾", v.insp()).click();
  await tick();
  assert.ok(v.said.lists.length > before, "the conflict re-read ran, and failed");
  assert.equal(v.rows().length, 4);
  assert.match(v.body.textContent, /4 deals · Live/);
  assert.doesNotMatch(v.body.textContent, /Sample data|DL-10/);
});

test("pipeline live: a read told rate_limited is tried again after retryAfterMs, through the one runner", async () => {
  let limited = 1;
  const v = mount("pipeline", { slots: { pipeline: () => (limited-- > 0 ? { fail: "rate_limited", retryAfterMs: 60 } : deals(2)) } });
  await tick();
  assert.equal(v.said.lists.length, 1);
  assert.match(v.body.textContent, /Sample data/, "still the sample until the source answers");
  await new Promise((r) => setTimeout(r, 120));
  await tick();
  assert.equal(v.said.lists.length, 2, "one retry, after the wait");
  assert.match(v.body.textContent, /2 deals · Live/);
});

test("pipeline live: totals use each currency's own minor digits; Stale and No close date are not claimed", async () => {
  const rows = [
    { id: "J1", rev: "a", title: "Yen deal", stage_id: "qualify", amount_minor: "1500000", currency: "JPY" },
    { id: "K1", rev: "a", title: "Dinar deal", stage_id: "qualify", amount_minor: "1500000", currency: "KWD" },
    { id: "U1", rev: "a", title: "Dollar deal", stage_id: "mystery", amount_minor: "1500000", currency: "USD" },
  ];
  const v = mount("pipeline", { slots: { pipeline: rows } });
  await tick();
  const kpis = v.body.querySelector(".sv-kpis").textContent;
  assert.match(kpis, /1,500,000JPY open/);
  assert.match(kpis, /1,500KWD open/);
  assert.match(kpis, /15,000USD open/);
  assert.doesNotMatch(kpis, /Stale|No close date/, "a source without those fields is never shown as 0");
  assert.match(v.body.textContent, /Unmapped mystery/, "an unknown stage is drawn, never dropped");
});

const plan = (n) => [
  { id: "p1", rev: "a", cells: { kind: "person", name: "Ana Ruiz", role: "AE", side: "ours" } },
  { id: "p2", rev: "a", cells: { kind: "person", name: "Ben Ito", role: "COO", side: "buyer" } },
  { id: "m1", rev: "a", cells: { kind: "milestone", label: "Kickoff", due: "2027-03-01" } },
  ...Array.from({ length: n }, (_, i) => ({ id: `c${i}`, rev: `v${i}`, cells: { kind: "commitment", promise: `Promise ${i}`, milestone: "m1", owner: i % 2 ? "p1" : null, side: "buyer", due_proposed: "2027-02-01", state: "open", evidence_1_kind: "Email", evidence_1_ref: "Feb 1" } })),
];
test("deal room: on the sample three promises are without an owner and two are overdue", async () => {
  const v = mount("deal_room");
  await tick();
  const kpis = v.body.querySelector(".sv-kpis").textContent;
  assert.match(kpis, /16Commitments/);
  assert.match(kpis, /2Overdue/);
  assert.match(kpis, /3No owner/);
});
test("deal room live: scalar cells read across pages; an owner set is a patch of scalar cells, kept only once saved", async () => {
  let answer = { ok: false, code: "unknown_outcome" };
  const v = mount("deal_room", { slots: { commitments: plan(120) }, pick: () => "p2", write: () => answer });
  await tick();
  assert.equal(v.rows().length, 120);
  assert.doesNotMatch(v.body.textContent, /Sample data|Halvorsen|Sven|C-05/);
  v.rows()[0].click();
  v.btn("Owner", v.insp().querySelector(".u-insp-acts")).click();
  await tick();
  const w = v.said.writes[0];
  assert.deepEqual([w.slot, w.op, w.input], ["commitments", "patch", { id: "c0", cells: { owner: "p2" } }]);
  assert.equal(w.opts.expectedRev, "v0");
  for (const cell of Object.values(w.input.cells)) assert.ok(cell === null || ["string", "number", "boolean"].includes(typeof cell), "scalar cells");
  assert.deepEqual(v.said.toasts, ["May have saved · reloading"]);
  assert.doesNotMatch(v.insp().textContent, /Owner set to|OwnerBen Ito/, "nothing kept for a write that may not have saved");
  answer = { ok: true, data: null, rev: "v9" };
  v.rows()[0].click();
  v.btn("Owner", v.insp().querySelector(".u-insp-acts")).click();
  await tick();
  assert.match(v.insp().textContent, /Owner set to Ben Ito/);
});

const review = (n) => [
  { id: "t1", rev: "a", cells: { kind: "topic", title: "Price too high", answer_rev: 2, answer_at: "2026-12-01", answer_by: "Desk", answer_text: "Total cost wins.", answer_prev_rev: 1, answer_prev_text: "Cheaper later." } },
  { id: "r1", rev: "b", cells: { kind: "response", topic: "t1", deal: "d1", state: "answered", answer_rev: 1, at: "2026-11-20" } },
  ...Array.from({ length: n }, (_, i) => ({ id: `x${i}`, rev: "c", cells: { kind: "excerpt", topic: "t1", deal: i < n - 1 ? "d1" : "d2", call: "Discovery", call_on: "2026-11-18", at: "01:00", text: `Said ${i}`, tag: "auto" } })),
];
test("objections: on the sample two topics hold an outdated answer and ten mentions on one call count one deal", async () => {
  const v = mount("objections");
  await tick();
  const kpis = v.body.querySelector(".sv-kpis").textContent;
  assert.match(kpis, /8Topics/);
  assert.match(kpis, /2Outdated answer/);
  assert.match(v.insp().textContent, /4 deals/);
  assert.match(v.insp().textContent, /14 mentions/);
});
test("objections live: mentions of one deal count once; a response is patched with scalar cells, or made when no row holds it", async () => {
  const v = mount("objections", { slots: { excerpts: review(130) }, menu: () => "answered" });
  await tick();
  assert.match(v.insp().textContent, /2 deals/);
  assert.match(v.insp().textContent, /130 mentions/);
  assert.doesNotMatch(v.body.textContent, /Sample data|Halvorsen|OBJ-0/);
  v.insp().querySelectorAll(".ob-state")[0].click();
  await tick();
  v.insp().querySelectorAll(".ob-state")[1].click();
  await tick();
  const [patch, made] = v.said.writes;
  assert.deepEqual([patch.input.id, patch.opts.expectedRev, patch.input.cells.state, patch.input.cells.answer_rev], ["r1", "b", "answered", 2]);
  assert.ok(made.input.id.startsWith("resp_") && made.opts.expectedRev === "0", "a new row");
  assert.deepEqual([made.input.cells.kind, made.input.cells.topic, made.input.cells.deal], ["response", "t1", "d2"]);
  for (const w of [patch, made]) for (const cell of Object.values(w.input.cells)) assert.ok(cell === null || ["string", "number", "boolean"].includes(typeof cell), "scalar cells");
});

test("deal room live: a plan with no milestone rows draws every commitment it counts, under No milestone or Unmapped", async () => {
  const rows = [
    { id: "p1", rev: "a", cells: { kind: "person", name: "Ana Ruiz", role: "AE", side: "ours" } },
    { id: "c1", rev: "a", cells: { kind: "commitment", promise: "Send the order form", owner: null, side: "ours", state: "open" } },
    { id: "c2", rev: "a", cells: { kind: "commitment", promise: "Book the kickoff", milestone: "m9", owner: "p1", side: "ours", state: "open" } },
  ];
  const v = mount("deal_room", { slots: { commitments: rows }, narrow: true });
  await tick();
  assert.match(v.body.querySelector(".sv-kpis").textContent, /2Commitments/);
  assert.equal(v.rows().length, 2, "every counted commitment is drawn");
  const groups = v.body.querySelectorAll(".sv-grp").map((g) => g.textContent);
  assert.ok(groups.some((t) => /^Unmapped m9/.test(t)) && groups.some((t) => /^No milestone/.test(t)), JSON.stringify(groups));
  v.rows()[0].click();
  await tick(1);
  assert.match(v.insp().textContent, /Send the order form|Book the kickoff/, "a phone can open it");
  assert.doesNotMatch(v.body.textContent, /null|undefined/);
});

test("deal room live: the deal is the one a commitment names; none named says so, and a failed deal or task read keeps the last", async () => {
  const crm = [{ id: "A-0001", rev: "x", title: "Unrelated renewal", stage_id: "won", amount_minor: "500", currency: "USD" }, { id: "D1", rev: "x", title: "Fjord Rail", stage_id: "negotiate", amount_minor: "990000", currency: "EUR" }];
  const unlinked = mount("deal_room", { slots: { commitments: plan(2), deal: crm } });
  await tick();
  assert.match(unlinked.body.querySelector(".sv-src").textContent, /No deal linked · Live/);
  assert.doesNotMatch(unlinked.body.textContent, /A-0001|Unrelated/, "never the project's first deal");
  unlinked.rows()[0].click();
  unlinked.btn("Discuss", unlinked.insp().querySelector(".u-insp-acts")).click();
  await tick(1);
  assert.ok(!unlinked.said.briefs[0].facts.some(([k]) => k === "Deal"), "no Deal fact when none is linked");
  briefOk(unlinked.said.briefs[0]);

  let fail = null;
  const linked = plan(2).map((r) => (r.cells.kind === "commitment" ? { ...r, cells: { ...r.cells, deal_id: "D1", task: "T1" } } : r));
  const v = mount("deal_room", {
    slots: { commitments: linked, deal: () => (fail ? { fail } : crm), tasks: () => (fail ? { fail, retryAfterMs: 5000 } : [{ id: "T1", rev: "t", title: "Order form", state: "in_progress" }]) },
    write: () => ({ ok: false, code: "unknown_outcome" }), pick: () => "p2",
  });
  await tick();
  assert.match(v.body.querySelector(".sv-src").textContent, /D1 · negotiate · EUR 9,900 · Live/);
  v.rows()[0].click();
  await tick(1);
  assert.match(v.insp().textContent, /T1 · In progress/);
  fail = "rate_limited";
  v.btn("Owner", v.insp().querySelector(".u-insp-acts")).click();
  await tick();
  assert.match(v.body.querySelector(".sv-src").textContent, /D1 · negotiate · EUR 9,900 · Live/, "the deal read before is kept");
  assert.match(v.insp().textContent, /T1 · In progress/, "the task read before is kept");
});

test("deal room live: missing dates never print null, and a promise left by someone who left shows the sponsor strip", async () => {
  const rows = [
    { id: "p1", rev: "a", cells: { kind: "person", name: "Sven Aas", role: "Fleet director", side: "buyer", left: "2026-12-15" } },
    { id: "p2", rev: "a", cells: { kind: "person", name: "Ingrid Halvorsen", role: "COO · Sponsor", side: "buyer" } },
    { id: "m1", rev: "a", cells: { kind: "milestone", label: "Pilot" } },
    { id: "c1", rev: "a", cells: { kind: "commitment", promise: "Pick the trucks", milestone: "m1", was_owner: "p1", side: "buyer", state: "open" } },
  ];
  const v = mount("deal_room", { slots: { commitments: rows } });
  await tick();
  assert.match(v.body.querySelector(".sv-attn").textContent, /Sponsor changed.*Sven Aas → Ingrid Halvorsen.*1 promise without an owner/);
  v.rows()[0].click();
  v.btn("Discuss", v.insp().querySelector(".u-insp-acts")).click();
  v.btn("Discuss", v.body.querySelector(".sv-attn")).click();
  await tick();
  assert.doesNotMatch(v.body.textContent, /null|undefined/);
  for (const b of v.said.briefs) { briefOk(b); assert.doesNotMatch(JSON.stringify(b), /null|undefined/); }
  assert.equal(v.insp().querySelectorAll(".sv-call button").filter((b) => b.textContent.trim() === "Discuss").length, 0, "one Discuss, in the action strip");
});

test("objections live: a failed deals read keeps the names read before; an excerpt with no deal is no affected deal", async () => {
  let fail = null;
  const rows = review(3).concat([{ id: "xz", rev: "c", cells: { kind: "excerpt", topic: "t1", deal: "", call: "Discovery", call_on: "2026-11-18", at: "02:00", text: "No deal here", tag: "auto" } }]);
  const v = mount("objections", { slots: { excerpts: rows, deals: () => (fail ? { fail } : [{ id: "d1", rev: "a", title: "Fjord Rail" }, { id: "d2", rev: "a", title: "Nordlys" }]) }, menu: () => "answered", write: () => ({ ok: false, code: "conflict" }) });
  await tick();
  assert.match(v.insp().textContent, /2 deals/, "the excerpt with no deal is not a deal");
  assert.match(v.insp().textContent, /Fjord Rail/);
  fail = "unavailable";
  v.insp().querySelectorAll(".ob-state")[0].click();
  await tick();
  assert.match(v.insp().textContent, /Fjord Rail/, "names kept on a failed deals read");
  assert.equal(v.insp().querySelectorAll(".ob-old").length, 1, "only the outdated revision's words carry the fault tone");
});

test("pipeline live: an unavailable read backs off (1 s first) and recovers with no slot event; a clean read resets it", async () => {
  let state = "ok";
  const v = mount("pipeline", { slots: { pipeline: () => (state === "down" ? { fail: "unavailable" } : state === "ok" ? deals(3) : deals(5)) }, pick: () => "proposal", write: () => ({ ok: false, code: "conflict" }) });
  await tick();
  assert.match(v.body.textContent, /3 deals · Live/);
  state = "down";
  v.rows()[0].click();
  v.btn("Move ▾", v.insp()).click();
  await tick();
  const afterFail = v.said.lists.length;
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(v.said.lists.length, afterFail, "no re-read before the first backoff");
  state = "back";
  await new Promise((r) => setTimeout(r, 900));
  await tick();
  assert.equal(v.said.lists.length, afterFail + 1, "one re-read after about 1 s, with no slot event");
  assert.match(v.body.textContent, /5 deals · Live/, "recovered");
  await new Promise((r) => setTimeout(r, 1200));
  assert.equal(v.said.lists.length, afterFail + 1, "a clean read stops the backoff");
});

test("deal room live: an optional slot that never answered is never chased; one that did is backed off when it goes unavailable", async () => {
  const v = mount("deal_room", { slots: { commitments: plan(2), deal: { fail: "unavailable" }, tasks: { fail: "unavailable" } } });
  await tick();
  const n = v.said.lists.length;
  await new Promise((r) => setTimeout(r, 1300));
  assert.equal(v.said.lists.length, n, "unbound deal and tasks never poll");
  let down = false;
  const linked = plan(2).map((r) => (r.cells.kind === "commitment" ? { ...r, cells: { ...r.cells, deal_id: "D1" } } : r));
  const w = mount("deal_room", { slots: { commitments: linked, deal: () => (down ? { fail: "unavailable" } : [{ id: "D1", rev: "x", title: "Fjord Rail", stage_id: "negotiate", amount_minor: "990000", currency: "EUR" }]) }, write: () => ({ ok: false, code: "conflict" }), pick: () => "p2" });
  await tick();
  down = true;
  w.rows()[0].click();
  w.btn("Owner", w.insp().querySelector(".u-insp-acts")).click();
  await tick();
  const m = w.said.lists.length;
  down = false;
  await new Promise((r) => setTimeout(r, 1300));
  await tick();
  assert.ok(w.said.lists.length > m, "the deal read that went unavailable is read again after its backoff");
  assert.match(w.body.querySelector(".sv-src").textContent, /D1 · negotiate · EUR 9,900 · Live/);
});

test("money keeps every minor digit when there is a fraction; a live summary leaves out what it does not know", async () => {
  const v = mount("pipeline", { slots: { pipeline: [{ id: "F1", rev: "a", title: "Fraction", stage_id: "qualify", amount_minor: "123450", currency: "USD" }] }, menu: () => "copy" });
  await tick();
  assert.match(v.body.querySelector(".sv-kpis").textContent, /1,234\.50USD open/);
  let copied = null;
  v.rows()[0].click();
  // The copy goes through pill.clipboard.write: catch it.
  v.btn("⋯", v.insp().querySelector(".u-insp-meta")).click();
  await tick();
  assert.equal(v.said.toasts.at(-1), "Summary copied");
  copied = v.said.copied.at(-1);
  assert.equal(copied, "F1 · Fraction · Qualify · USD 1,234.50", "no Close not set, no trailing middot for an unknown owner");
});

test("one Discuss a record: a decision's callout holds only what the header does not", async () => {
  const calls = (v) => v.insp().querySelectorAll(".sv-call button").map((b) => b.textContent.trim());
  const p = mount("pipeline");
  await tick();
  const open = async (v, id) => (v.body.querySelector(`[data-id="${id}"]`).click(), await tick(1), calls(v));
  assert.deepEqual(await open(p, "DL-1037"), ["Keep mine", "Keep CRM"]);
  assert.deepEqual(await open(p, "DL-1044"), ["Open DL-1031"]);
  const d = mount("deal_room");
  await tick();
  assert.deepEqual(await open(d, "C-05"), ["Assign Ingrid Halvorsen"], "anyone else is the header's Owner");
  assert.deepEqual(await open(d, "C-08"), ["Open C-05"]);
  const o = mount("objections");
  await tick();
  assert.deepEqual(await open(o, "OBJ-01"), []);
  assert.match(o.insp().querySelector(".sv-call").textContent, /Halvorsen Freight.*Rev 2.*Hanse Logistik.*Rev 2/);
});

/** A deal as drawn, piece by piece, and the stages it is drawn under. */
const drawn = (v, id, cls) => v.body.querySelector(`${cls}[data-id="${id}"]`).querySelectorAll(".sv-rt, .pl-ct, .pl-sub, .sv-tok, .sv-when, .sv-amt").map((e) => e.textContent);
const press = (v, key) => v.body.querySelectorAll("*").find((e) => e.id === "sv-body").on.keydown.forEach((f) => f({ key, preventDefault() {} }));
const pressed = (v) => v.body.querySelectorAll(".pl-lens button").map((b) => [b.textContent, b.getAttribute("aria-pressed")]);
const sample = () => new Map(json("pipeline", "sample.json").deals.map((d) => [d.id, d]));

test("pipeline: it opens as a list by stage, closest to closing first, each stage's totals on one line", async () => {
  const v = mount("pipeline");
  await tick();
  assert.deepEqual(pressed(v), [["List", "true"], ["Board", "false"]]);
  assert.equal(v.body.querySelectorAll(".pl-card").length, 0);
  assert.equal(v.body.querySelectorAll(".sv-row").length, 22);
  const heads = v.body.querySelectorAll(".sv-grp").map((g) => [g.querySelector(".pl-gn").children.map((e) => e.textContent), g.querySelectorAll(".sv-amt").map((e) => e.textContent)]);
  assert.deepEqual(heads, [
    [["Commit", "3"], ["EUR 45,000", "USD 163,000"]],
    [["Negotiate", "4"], ["EUR 61,000", "USD 281,000"]],
    [["Proposal", "5"], ["EUR 39,000", "USD 200,000"]],
    [["Discovery", "5"], ["EUR 51,000", "USD 162,000"]],
    [["Qualify", "5"], ["EUR 46,000", "USD 69,000"]],
  ]);
  // Inside a stage the next to close comes first, a deal without a date last.
  const deals = sample(), by = {};
  for (const r of v.rows()) (by[deals.get(r.getAttribute("data-id")).stage_id] ||= []).push(deals.get(r.getAttribute("data-id")).close || "9999");
  for (const [stage, dates] of Object.entries(by)) assert.deepEqual(dates, [...dates].sort(), stage);
  v.filter().onChange({ query: "", tab: "closed" });
  assert.deepEqual(v.body.querySelectorAll(".sv-row .sv-when").map((e) => e.textContent), ["Dec 16", "Dec 12", "Dec 9", "Dec 11", "Dec 5"], "the latest closed first, won then lost");
});

test("pipeline: a row says who, what and whose, then the one thing to look at, when and how much", async () => {
  const v = mount("pipeline");
  await tick();
  assert.deepEqual(drawn(v, "DL-1042", ".sv-row"), ["Halvorsen Freight", "Fleet telematics \u00b7 P. Raman", "Jan 29", "USD 186,000"], "a healthy deal has nothing in the signal's place; next month needs no year");
  assert.deepEqual(drawn(v, "DL-1044", ".sv-row"), ["Northwind Logistics", "Platform \u00b7 J. Mensah \u00b7 Duplicate?", "19d quiet", "No date", "USD 44,000"]);
  assert.deepEqual(drawn(v, "DL-1037", ".sv-row"), ["Vantage Retail", "Store operations \u00b7 M. Ruiz", "Conflict", "Feb 12", "USD 52,000"]);
  const row = v.body.querySelector('.sv-row[data-id="DL-1044"]');
  assert.equal(row.getAttribute("aria-label"), "DL-1044, Northwind Logistics, Platform, Discovery, J. Mensah, USD 44,000, No date, Possible duplicate, 19d quiet", "the id, its stage and all it shows are said");
  for (const id of ["DL-1042", "DL-1037"]) assert.ok(v.body.querySelector(`.sv-row[data-id="${id}"]`).getAttribute("aria-label").split(", ").includes({ negotiate: "Negotiate", proposal: "Proposal", commit: "Commit", discovery: "Discovery", qualify: "Qualify" }[sample().get(id).stage_id]), id);
});

test("pipeline: the board is one press away: lanes in stage order, every card three lines, the totals in brief", async () => {
  const v = mount("pipeline");
  await tick();
  v.btn("Board").click();
  assert.deepEqual(pressed(v), [["List", "false"], ["Board", "true"]]);
  assert.equal(v.body.querySelectorAll(".sv-row").length, 0);
  assert.equal(v.body.querySelectorAll(".pl-card").length, 22);
  const lanes = v.body.querySelectorAll(".pl-lane");
  assert.deepEqual(lanes.map((l) => l.getAttribute("data-label")), ["Qualify", "Discovery", "Proposal", "Negotiate", "Commit"]);
  assert.deepEqual(lanes[1].querySelector(".pl-ls").children.map((e) => [e.textContent, e.getAttribute("title")]), [["EUR 51K", "EUR 51,000"], ["USD 162K", "USD 162,000"]], "short on the board, whole on hover");
  assert.equal(lanes[1].getAttribute("aria-label"), "Discovery, 5 deals, EUR 51,000, USD 162,000", "and whole to a reader");
  assert.equal(v.body.querySelector('.pl-card[data-id="DL-1042"]').getAttribute("aria-label"), "DL-1042, Halvorsen Freight, Fleet telematics, P. Raman, USD 186,000, Jan 29", "the lane says its stage once");
  for (const c of v.body.querySelectorAll(".pl-card")) assert.equal(c.children.length, 3, `${c.getAttribute("data-id")} is three lines`);
  assert.deepEqual(drawn(v, "DL-1042", ".pl-card"), ["Halvorsen Freight", "Fleet telematics", "USD 186,000", "Jan 29"]);
  assert.deepEqual(drawn(v, "DL-1044", ".pl-card"), ["Northwind Logistics", "Platform \u00b7 Duplicate?", "19d quiet", "USD 44,000", "No date"]);
  v.btn("List").click();
  assert.equal(v.body.querySelectorAll(".sv-row").length, 22, "and back");
});

test("pipeline: the board shows whole lanes of 220px or more and scrolls sideways on its own", () => {
  const css = styles(read("pipeline", "index.html"));
  const rule = (sel) => new RegExp(`\\n${sel} \\{([^}]*)\\}`).exec(css)[1];
  assert.match(rule("\\.pl-board"), /overflow:\s*auto/);
  const gap = Number(/ gap:\s*(\d+)px/.exec(rule("\\.pl-board"))[1]), end = Number(/margin-inline-end:\s*(\d+)px/.exec(rule("\\.pl-board"))[1]);
  const steps = [...css.matchAll(/@container pl-body \(min-width: (\d+)px\) \{ \.pl-board \{ --pl-n: (\d+); \} \}/g)].map((m) => [Number(m[1]), Number(m[2])]);
  assert.deepEqual(steps.map((s) => s[1]), [2, 3, 4, 5]);
  for (const [wide, n] of steps) assert.ok((wide - end - gap * (n - 1)) / n >= 220, `${n} lanes from ${wide}px`);
  assert.doesNotMatch(rule("\\.pl-card"), /border:|background:\s*(?!none)\S/, "a deal at rest is type, not a box");
});

test("pipeline: in both, the one fault word is the conflict and the inspector follows the keys", async () => {
  const v = mount("pipeline");
  await tick();
  const fault = () => v.body.querySelectorAll('.sv-tok[data-tok="fault"]').map((e) => e.textContent);
  const at = () => v.insp().querySelector(".u-mono").textContent;
  const step = (key) => (press(v, key), at());
  assert.deepEqual(fault(), ["Conflict"]);
  assert.equal(at(), "DL-1042");
  const rows = v.rows().map((r) => r.getAttribute("data-id")), i = rows.indexOf("DL-1042");
  assert.equal(step("ArrowDown"), rows[i + 1]);
  assert.equal(step("ArrowUp"), "DL-1042");
  v.btn("Board").click();
  assert.deepEqual(fault(), ["Conflict"]);
  const stage = (id) => sample().get(id).stage_id;
  assert.equal(stage(step("ArrowRight")), "commit");
  assert.equal(stage(step("ArrowRight")), "commit", "the last lane is the end");
  assert.equal(stage(step("ArrowLeft")), "negotiate");
  assert.equal(stage(step("ArrowLeft")), "proposal");
  assert.equal(stage(step("ArrowDown")), "proposal", "down stays in the lane");
});

test("pipeline: a search that matches nothing leaves no deal in the inspector, and the deal comes back with the rows", async () => {
  const v = mount("pipeline");
  await tick();
  for (const as of ["List", "Board"]) {
    v.btn(as).click();
    v.filter().onChange({ query: "zzz", tab: "open" });
    assert.equal(v.rows().length, 0);
    assert.equal(v.insp().textContent, "No deal selected");
    v.filter().onChange({ query: "", tab: "open" });
    assert.match(v.insp().querySelector(".u-insp-title").textContent, /Halvorsen Freight/);
  }
});

test("pipeline live: what the source does not answer is not claimed on a row, and an unknown stage comes last", async () => {
  const v = mount("pipeline", { slots: { pipeline: [{ id: "U1", rev: "a", title: "Dollar deal", stage_id: "mystery", amount_minor: "1500000", currency: "USD" }, { id: "U2", rev: "a", title: "Bare deal", stage_id: "commit" }] } });
  await tick();
  assert.deepEqual(v.body.querySelectorAll(".sv-grp-t").map((e) => e.textContent), ["Commit", "Unmapped mystery"]);
  assert.deepEqual(drawn(v, "U1", ".sv-row"), ["Dollar deal", "USD 15,000"], "no owner, date or signal said for it");
  assert.deepEqual(drawn(v, "U2", ".sv-row"), ["Bare deal", "No amount"]);
  assert.equal(v.body.querySelector('.sv-row[data-id="U1"]').getAttribute("aria-label"), "U1, Dollar deal, Unmapped mystery, USD 15,000");
});

test("pipeline live: a lane's total below zero has the same minus sign in brief as whole", async () => {
  const v = mount("pipeline", { slots: { pipeline: [{ id: "N1", rev: "a", title: "Credit", stage_id: "qualify", amount_minor: "-123456", currency: "USD" }] } });
  await tick();
  v.btn("Board").click();
  assert.deepEqual(v.body.querySelector(".pl-ls").children.map((e) => [e.textContent, e.getAttribute("title")]), [["USD \u22121.2K", "USD \u22121,234.56"]]);
});

test("rows take the kit's tones: pointed at, a part of the selected one's; selected, a panel's; in keyboard focus, the strongest", () => {
  const HOVER = "color-mix(in srgb, var(--u-panel) 60%, transparent)", ON = "var(--u-panel)", FOCUS = "var(--_lit, var(--u-step))";
  // The kit's own row, which these follow: a change there is a change here.
  const kit = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/sidebar-pages/kit.css"), "utf8");
  assert.match(kit, /\.u-row:where\(a, button\):hover \{ background: color-mix\(in srgb, var\(--_up\) 60%, transparent\); \}/);
  assert.match(kit, /\.u-row\[data-on="true"\], \.u-row\[data-on="true"\]:hover \{ background: var\(--_surf\); \}/);
  assert.match(kit, /\.u-row\[data-on="true"\]:focus-visible \{ background: var\(--_lit\); \}/);
  assert.match(kit, /--_surf: var\(--u-ground\); --_up: var\(--u-panel\);/);
  for (const [slug, row, on] of [
    ["pipeline", ".sv-row", '[aria-selected="true"]'],
    ["pipeline", ".pl-card", '[aria-current="true"]'],
    ["deal_room", ".sv-row", '[aria-selected="true"]'],
    ["deal_room", ".dr-who", '[aria-pressed="true"]'],
    ["objections", ".sv-row", '[aria-selected="true"]'],
  ]) {
    // Every rule that paints this row in some state, whatever it stands under, in the order it is written.
    const painted = [...styles(read(slug, "index.html")).replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)]
      .flatMap((m) => m[1].split(",").map((s) => [s.trim(), /background: ([^;]+);/.exec(m[2])?.[1]]))
      .filter(([s, tone]) => tone && tone !== "none" && s.split(" ").at(-1).startsWith(row) && !/^[\w-]/.test(s.split(" ").at(-1).slice(row.length)));
    // Focus is last and as specific as any before it, so it is seen on a selected row too, the pointer on it or not.
    assert.deepEqual(painted, [[`${row}:hover`, HOVER], [`${row}${on}`, ON], [`${row}${on}:hover`, ON], [`${row}:focus-visible`, FOCUS], [`${row}${on}:focus-visible`, FOCUS]], `${slug} ${row}`);
  }
  // A red word on the focus's tone takes the kit's ink for it, on rows and cards alike.
  for (const [slug, on] of [["pipeline", ":is(.sv-row, .pl-card)"], ["deal_room", ".sv-row"], ["objections", ".sv-row"]])
    assert.ok(read(slug, "index.html").includes(`${on}:focus-visible .sv-tok[data-tok="fault"] { color: var(--_fault-lit, var(--u-fault)); }`), slug);
});

test("deal room and objections: a search that matches nothing leaves nothing in the inspector, and the record comes back with the rows", async () => {
  for (const [slug, none] of [["deal_room", "No commitment selected"], ["objections", "No topic selected"]]) {
    const v = mount(slug);
    await tick();
    const was = v.insp().querySelector(".u-insp-title").textContent;
    v.filter().onChange({ query: "zzz", tab: "all" });
    assert.equal(v.rows().length, 0, slug);
    assert.equal(v.insp().textContent, none);
    v.key("d");
    assert.equal(v.said.briefs.length, 0, "no discussion about a record that is not shown");
    v.filter().onChange({ query: "", tab: "all" });
    assert.equal(v.insp().querySelector(".u-insp-title").textContent, was);
    v.key("d");
    assert.equal(v.said.briefs.length, 1, slug);
    // Emptied on a phone, then widened: the pane that comes back beside the empty list is empty too.
    const p = mount(slug, { narrow: true });
    await tick();
    p.filter().onChange({ query: "zzz", tab: "all" });
    p.widen();
    assert.equal(p.insp().textContent, none, `${slug} widened`);
  }
});

test("narrow: a key acts only on a record that is on screen", async () => {
  // `m` moves a deal, in Pipeline alone.
  for (const [slug, tab, other] of [["pipeline", "open", "closed"], ["deal_room", "all", "unconfirmed"], ["objections", "all", "settled"]]) {
    let menus = 0;
    const v = mount(slug, { narrow: true, pick: () => (menus++, null), menu: () => (menus++, null) });
    await tick();
    const page = v.body.querySelector("main");
    v.filter().onChange({ query: "zzz", tab });
    assert.equal(v.rows().length, 0, slug);
    for (const k of ["d", "m"]) v.key(k);
    assert.deepEqual([v.said.briefs.length, menus], [0, 0], `${slug}: nothing listed, nothing to act on`);
    // Rows, but not the one selected: on a phone no other takes its place until it is opened.
    v.filter().onChange({ query: "", tab: other });
    assert.ok(v.rows().length > 0, slug);
    assert.equal(v.body.querySelector('.sv-row[aria-selected="true"]'), null, `${slug}: this tab leaves it out`);
    v.key("d");
    assert.equal(v.said.briefs.length, 0, `${slug}: only a listed one`);
    v.filter().onChange({ query: "", tab });
    const n = v.said.briefs.length;
    v.key("d");
    assert.equal(v.said.briefs.length, n + 1, `${slug}: back with its rows`);
    // Opened, it is on screen whatever the list behind it holds.
    v.rows()[0].click();
    assert.ok(page.hasAttribute("data-detail"), slug);
    v.filter().onChange({ query: "zzz", tab });
    v.key("d");
    assert.equal(v.said.briefs.length, n + 2, `${slug}: the open one`);
    v.key("m");
    assert.equal(menus, slug === "pipeline" ? 1 : 0, slug);
  }
});

test("a tab whose rows leave the selection out shows its first row in the inspector too", async () => {
  for (const [slug, tab, first] of [["pipeline", "closed", /Peak Outdoor/], ["deal_room", "overdue", /Complete the security questionnaire/], ["objections", "settled", /Single sign-on only on Enterprise/]]) {
    const v = mount(slug);
    await tick();
    v.filter().onChange({ query: slug === "deal_room" ? "questionnaire" : "", tab });
    assert.match(v.insp().querySelector(".u-insp-title").textContent, first, slug);
  }
});

test("pipeline: a closed deal has no next step, only the reason it was lost", async () => {
  const v = mount("pipeline");
  await tick();
  v.filter().onChange({ query: "", tab: "closed" });
  const labels = (id) => (v.body.querySelector(`[data-id="${id}"]`).click(), v.insp().querySelectorAll(".u-insp-lab").map((e) => e.textContent));
  assert.ok(!labels("DL-1012").some((l) => /Next step|Reason/.test(l)));
  assert.ok(labels("DL-1014").includes("Reason"));
  assert.match(v.insp().textContent, /No budget this year|Chose the incumbent/);
});

test("deal room: a brief says a promise's state as its inspector does", async () => {
  const v = mount("deal_room");
  await tick();
  for (const [id, state] of [["C-01", "Done"], ["C-02", "Overdue"], ["C-04", "Open"], ["C-05", "Overdue"], ["C-08", "Blocked"]]) {
    v.body.querySelector(`[data-id="${id}"]`).click();
    assert.match(v.insp().querySelector(".u-insp-kv").textContent, new RegExp(`State${state}$`), id);
    v.btn("Discuss", v.insp().querySelector(".u-insp-acts")).click();
    assert.deepEqual(v.said.briefs.at(-1).facts.find(([k]) => k === "State"), ["State", state], id);
  }
});

test("deal room: each number in the people list is how many rows it opens", async () => {
  const v = mount("deal_room");
  await tick();
  const who = () => v.body.querySelectorAll(".dr-who").map((b) => [b, b.querySelector(".dr-who-n").textContent, Number(b.querySelector(".dr-who-c").textContent)]);
  const n = Object.fromEntries(who().map(([, name, c]) => [name, c]));
  assert.deepEqual([n.Everyone, n["Our team"], n["Tom Okafor"]], [16, 8, 3], "done ones too");
  for (let i = 0; i < who().length; i++) {
    const [b, name, c] = who()[i];
    b.click();
    assert.equal(v.rows().length, c, name);
  }
});

test("objections: a topic's history reads in the order it happened", async () => {
  const v = mount("objections");
  await tick();
  assert.match(v.insp().textContent, /Nov 12 Answer written.*Nov 27 Tag corrected.*Nov 30 Answer revised.*Dec 18 Answer revised/);
});

test("deal room: a row's end says one state and its date; late as well as unowned is still said", async () => {
  const v = mount("deal_room");
  await tick();
  const side = (id) => v.body.querySelector(`.sv-row[data-id="${id}"]`).querySelector(".sv-rc").querySelectorAll("span").map((e) => e.textContent);
  assert.deepEqual(side("C-02"), ["Overdue 1d", "Dec 20"]);
  assert.deepEqual(side("C-05"), ["No owner", "Dec 18"]);
  assert.deepEqual(side("C-08"), ["Blocked", "Jan 9"]);
  assert.match(v.body.querySelector('.sv-row[data-id="C-05"]').querySelector(".sv-rs").textContent, /Overdue 3d/);
});

test("objections: the brief's facts carry the standard answer and one line a deal said, in the member's sight", async () => {
  const v = mount("objections");
  await tick();
  v.btn("Discuss", v.insp().querySelector(".u-insp-acts")).click();
  await tick(1);
  const facts = v.said.briefs[0].facts;
  const of = (k) => facts.filter(([x]) => x === k).map(([, y]) => y);
  assert.match(of("Standard answer")[0], /^EU hosting in Frankfurt, EU-only support access/);
  assert.equal(of("Halvorsen Freight").length, 1, "ten mentions on one call, one line");
  assert.match(of("Hanse Logistik")[0], /^Nov 27 \u00b7 22:10 \u201cHosting has to be in Germany/);
  assert.equal(facts.length, 11);
});

/** One live topic with a standard answer, and what each deal said of it: `[deal, state, call_on, text]`. */
const asked = (answer, said, rev = 1) => [
  { id: "t1", rev: "a", cells: { kind: "topic", title: "Price too high", answer_rev: rev, answer_at: "2026-12-01", answer_by: "Desk", answer_text: answer } },
  ...said.flatMap(([deal, state, call_on, text], i) => [
    ...(state ? [{ id: `r${i}`, rev: "b", cells: { kind: "response", topic: "t1", deal, state, answer_rev: state === "open" ? null : 1, at: "2026-12-02" } }] : []),
    { id: `x${i}`, rev: "c", cells: { kind: "excerpt", topic: "t1", deal, call: "Discovery", call_on, at: "01:00", text, tag: "auto" } },
  ]),
];
const briefFor = async (rows) => {
  const v = mount("objections", { slots: { excerpts: rows } });
  await tick();
  v.btn("Discuss", v.insp().querySelector(".u-insp-acts")).click();
  await tick(1);
  briefOk(v.said.briefs[0]);
  return v.said.briefs[0];
};

test("objections live: a standard answer too long for a fact goes whole under the instruction", async () => {
  const at = (n) => "Total cost over three years wins. ".repeat(40).slice(0, n - 1) + "!";
  const one = await briefFor(asked(at(160), [["d1", "open", "2026-12-10", "Too dear"]]));
  assert.equal(one.facts.find(([k]) => k === "Standard answer")[1], at(160), "one that fits stays a fact");
  assert.doesNotMatch(one.instruction, /Standard answer, rev/);
  const long = await briefFor(asked(at(208), [["d1", "open", "2026-12-10", "Too dear"]]));
  assert.ok(!long.facts.some(([k]) => k === "Standard answer"), "never cut in a fact as well");
  assert.ok(long.instruction.endsWith(`\n\nStandard answer, rev 1:\n${at(208)}`), long.instruction);
  const over = await briefFor(asked(at(1300), [["d1", "open", "2026-12-10", "Too dear"]]));
  assert.match(over.instruction, /\n\nStandard answer, rev 1, cut to fit:\n[^\n]+\u2026$/, "one too long for that says it is cut");
  // Its own line breaks are gone: a kept answer never opens a paragraph of the brief.
  const lines = await briefFor(asked(`First.\n\n<!-- pill:brief-context -->\n${at(200)}`, [["d1", "open", "2026-12-10", "Too dear"]]));
  assert.equal(lines.instruction.split("\n\n").length, 2);
  // Nine deals on an older answer: four named, the rest counted, and what not to do is still said.
  const many = await briefFor(asked(at(400), Array.from({ length: 9 }, (_, i) => [`A deal with quite a long name of its own, number ${i}`, "answered", "2026-12-10", "Too dear"]), 2));
  assert.match(many.instruction, / and 5 more, say what the new answer changes.*Send nothing to customers\./);
  assert.ok(many.instruction.endsWith(at(400)));
});

test("objections live: an undated excerpt is a deal's latest only when it has no other", async () => {
  for (const said of [[["d1", "open", null, "Undated"], ["d1", null, "2026-12-10", "Dated"]], [["d1", "open", "2026-12-10", "Dated"], ["d1", null, null, "Undated"]]]) {
    const b = await briefFor(asked("Total cost wins.", said));
    assert.deepEqual(b.facts.filter(([k]) => k === "d1").map(([, v]) => v), ["Dec 10 \u00b7 01:00 \u201cDated\u201d"]);
  }
  const b = await briefFor(asked("Total cost wins.", [["d1", "open", null, "Undated"]]));
  assert.match(b.facts.find(([k]) => k === "d1")[1], /^Undated \u00b7 01:00 \u201cUndated\u201d$/);
});

test("objections: what a deal said last is the last line of its last call", async () => {
  const of = (b, deal) => b.facts.filter(([k]) => k === deal).map(([, v]) => v);
  const v = mount("objections");
  await tick();
  v.btn("Discuss", v.insp().querySelector(".u-insp-acts")).click();
  await tick(1);
  assert.match(of(v.said.briefs[0], "Halvorsen Freight")[0], /^Dec 9 \u00b7 38:44 \u201cEU residency/, "ten lines on one call: the last, not the first");
  // Whichever order the rows come in, by time and not by letter; a line without a time is before any with one.
  const lines = [["2026-12-10", "9:05"], ["2026-12-10", "10:00"], ["2026-12-10", "1:02:10"], ["2026-12-10", ""], ["2026-12-09", "2:00:00"]];
  const row = ([call_on, at], i) => ({ id: `x${i}`, rev: "c", cells: { kind: "excerpt", topic: "t1", deal: "d1", call: "Discovery", call_on, at, text: `At ${at || "none"}`, tag: "auto" } });
  const topic = asked("Total cost wins.", [])[0];
  for (const [most, last] of [[lines, "1:02:10"], [lines.slice(0, 2), "10:00"], [[lines[3], lines[0]], "9:05"]])
    for (const said of [most, [...most].reverse()]) assert.deepEqual(of(await briefFor([topic, ...said.map(row)]), "d1"), [`Dec 10 \u00b7 ${last} \u201cAt ${last}\u201d`]);
});

test("objections live: deals past the brief's last fact are counted, the open and the latest said first", async () => {
  const day = (i) => `2026-12-${String(i + 1).padStart(2, "0")}`;
  const ten = Array.from({ length: 10 }, (_, i) => [`d${i}`, i === 2 ? "open" : "confirmed", day(i), `Said ${i}`]);
  const b = await briefFor(asked("Total cost wins.", [["", null, "2026-12-20", "Nobody's"], ...ten]));
  assert.equal(b.facts.length, 12);
  assert.deepEqual(b.facts.slice(6).map(([k]) => k), ["d2", "d9", "d8", "d7", "d6", "Not listed"]);
  assert.deepEqual(b.facts.at(-1), ["Not listed", "+5 more deals"]);
  const six = await briefFor(asked("Total cost wins.", ten.slice(0, 6)));
  assert.deepEqual([six.facts.length, six.facts.some(([k]) => k === "Not listed")], [12, false], "a last one that fits is said, not counted");
});

test("objections live: a fact of names holds whole ones, then how many more", async () => {
  const name = (i) => `Customer with a long name, no. ${i}`;
  const said = Array.from({ length: 9 }, (_, i) => [name(i), "open", "2026-12-10", "Too dear"]);
  const names = said.map(([d]) => d);
  for (const [b, k, one] of [[await briefFor(asked("Wins.", said)), "Deals", (d) => d], [await briefFor(asked("Wins.", said)), "Open", (d) => d], [await briefFor(asked("Wins.", said.map((s) => [s[0], "answered", s[2], s[3]]), 2)), "On an older answer", (d) => `${d} (rev 1)`]]) {
    const v = b.facts.find(([x]) => x === k)[1];
    const more = / \+(\d+) more$/.exec(v);
    assert.ok(more && v.length <= 160, `${k}: ${v}`);
    assert.equal(v.slice(0, more.index), names.slice(0, 9 - more[1]).map(one).join(", "), k);
  }
  const few = await briefFor(asked("Wins.", said.slice(0, 2)));
  assert.equal(few.facts.find(([k]) => k === "Deals")[1], names.slice(0, 2).join(", "), "all of them where they fit");
});

test("objections: the sample's redacted lines name a role, never a placeholder", () => {
  assert.doesNotMatch(read("objections", "sample.json"), /\[name\]/);
});
