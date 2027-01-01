// The Real Estate & Property Ops stock Views (`itm_01MACW1G3G2K77PJJT0Y9Q7V0Y`, wiki `niches/real-estate`,
// `niches/views-pass3-group-d`): Critical Dates, Rent Roll, Repairs & Turns and Comps, each a package of its own under
// `crates/hub/stock_views/real_estate/<slug>/` (manifest.json, index.html, sample.json). Held here: the manifest's
// closed schema and frozen Day-0 contracts, the sample's rows against those contracts, the page against the kit's lint
// and the Direction A rules, the page's embedded preview being the sample itself, and the facts each demo is built to
// show (the $50 rent exception, the missing after photo, the bids over cap, the excluded and outlying comps).

import { test, after } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/real_estate");
/** The eight frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`), with each one's row fields. */
const CATALOG = {
  "work.items@1": { title: "text", state: ["open", "in_progress", "blocked", "done"] },
  "crm.pipeline@1": { title: "text", stage_id: "ref", amount_minor: "int?", currency: "currency?" },
  "security.findings@1": { title: "text", severity: ["critical", "high", "medium", "low", "info"], state: ["new", "triaged", "accepted", "resolved", "false_positive"], evidence_ref: "ref?" },
  "accounting.ledger@1": { posted_on: "date", account_ref: "ref", amount_minor: "int", currency: "currency" },
  "storage.table@1": { cells: "cells" },
  "storage.kv@1": { key: "text", value: "json" },
  "media.assets@1": { title: "text", mime: "mime", preview_ref: "ref?" },
  "comms.inbox@1": { subject: "text", received_at: "utc", state: ["unread", "read", "archived"] },
};
const VIEWS = {
  critical_dates: { title: "Critical Dates", contracts: ["storage.table@1", "work.items@1"] },
  rent_roll: { title: "Rent Roll", contracts: ["accounting.ledger@1", "storage.table@1"] },
  repairs_turns: { title: "Repairs & Turns", contracts: ["work.items@1", "storage.table@1"] },
  comps: { title: "Comps", contracts: ["storage.table@1"] },
};
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
const SLOT_KEYS = ["slot", "contract", "mode", "optional", "fallback"];
const DOTTED = /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/;
const SLOT = /^[a-z][a-z0-9_]{0,31}$/;
const ROW_ID = /^[A-Za-z0-9_-]{1,64}$/;

const read = (slug) => {
  const dir = join(ROOT, slug);
  return {
    files: readdirSync(dir).sort(),
    manifest: JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8")),
    sample: JSON.parse(readFileSync(join(dir, "sample.json"), "utf8")),
    html: readFileSync(join(dir, "index.html"), "utf8"),
  };
};
const V = Object.fromEntries(Object.keys(VIEWS).map((slug) => [slug, read(slug)]));
/** The sample the page shows unconnected: the JSON between its markers (as the hub's own test reads Findings'). */
const embedded = (html) => {
  const a = html.indexOf("/*sample:begin*/");
  const b = html.indexOf("/*sample:end*/");
  return a < 0 || b < a ? undefined : JSON.parse(html.slice(a + 16, b));
};
const scriptOf = (html) => {
  const all = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  return all.length ? all[all.length - 1][1] : "";
};
const styleOf = (html) => (/<style>([\s\S]*?)<\/style>/.exec(html) ?? [, ""])[1];

/** Why `value` is not a field of `kind`, or null. Mirrors `FieldKind::check`. */
const fieldWhy = (kind, value) => {
  const opt = typeof kind === "string" && kind.endsWith("?");
  const k = opt ? kind.slice(0, -1) : kind;
  if (value === null || value === undefined) return opt ? null : "missing";
  if (Array.isArray(k)) return k.includes(value) ? null : `not one of ${k.join(", ")}`;
  if (k === "text") return typeof value === "string" && value.length > 0 && value.length <= 512 && !/[\u0000-\u001f]/.test(value) ? null : "not text";
  if (k === "ref") return typeof value === "string" && /^[A-Za-z0-9._:/-]{1,256}$/.test(value) ? null : "not an opaque ref";
  if (k === "int") return typeof value === "string" && /^-?(0|[1-9]\d{0,17})$/.test(value) && value !== "-0" ? null : "not a whole number as text";
  if (k === "date") return typeof value === "string" && /^\d{4}-\d{2}-\d{2}$/.test(value) && !Number.isNaN(Date.parse(value)) ? null : "not a date";
  if (k === "currency") return typeof value === "string" && /^[A-Z]{3}$/.test(value) ? null : "not a currency";
  if (k === "cells") {
    if (!value || typeof value !== "object" || Array.isArray(value)) return "not cells";
    const names = Object.keys(value);
    if (names.length > 64) return "more than 64 cells";
    for (const n of names) {
      if (!SLOT.test(n)) return `cell name ${n}`;
      const c = value[n];
      if (!(c === null || typeof c === "boolean" || typeof c === "number" || (typeof c === "string" && Buffer.byteLength(c) <= 4096))) return `cell ${n}`;
    }
    return null;
  }
  return null;
};

test("each package is a manifest, a page and its sample, and nothing else", () => {
  assert.deepEqual(readdirSync(ROOT).sort(), Object.keys(VIEWS).sort());
  for (const [slug, v] of Object.entries(V)) assert.deepEqual(v.files, ["index.html", "manifest.json", "sample.json"], slug);
});

test("manifests: the closed spec-2 schema, kit 2, Project scope, frozen contracts kept in the project store", () => {
  for (const [slug, { manifest: m }] of Object.entries(V)) {
    assert.deepEqual(Object.keys(m), KEYS, `${slug}: keys and their order`);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, `real_estate.${slug}`);
    assert.match(m.template_id, DOTTED);
    assert.equal(m.template_version, "1.0.0");
    assert.equal(m.niche, "real_estate");
    assert.equal(m.title, VIEWS[slug].title);
    assert.ok(m.title.length <= 60);
    assert.ok(ICON_NAMES.includes(m.icon), `${slug}: icon ${m.icon} is a View icon`);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout));
    assert.match(m.workflow_id, DOTTED);
    assert.ok(typeof m.summary === "string" && m.summary.length > 20 && [...m.summary].length <= 160 && m.summary.trim() === m.summary && !m.summary.includes("\n"), `${slug}: summary, one line of at most 160`);
    assert.deepEqual(m.contracts.map((c) => c.contract), VIEWS[slug].contracts, `${slug}: contracts`);
    assert.ok(m.contracts.length <= 8);
    const slots = new Set();
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c), SLOT_KEYS, `${slug}: slot keys`);
      assert.match(c.slot, SLOT);
      assert.ok(!slots.has(c.slot), `${slug}: slot ${c.slot} once`);
      slots.add(c.slot);
      assert.ok(Object.hasOwn(CATALOG, c.contract), `${slug}: ${c.contract} is a frozen major`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store");
      // A read-only contract (the ledger) is never bound read-write.
      if (c.contract === "accounting.ledger@1") assert.equal(c.mode, "read_only");
    }
  }
  assert.equal(new Set(Object.values(V).map((v) => v.manifest.icon)).size, 4, "four distinct icons");
});

test("samples: every slot's rows hold to its contract, ids are stable and unique, the clock is fixed", () => {
  for (const [slug, { manifest: m, sample: s }] of Object.entries(V)) {
    assert.equal(s.spec, 2);
    assert.equal(s.template_id, m.template_id);
    assert.match(s.as_of, /^\d{4}-\d{2}-\d{2}$/);
    assert.match(s.currency, /^[A-Z]{3}$/);
    assert.deepEqual(Object.keys(s.slots).sort(), m.contracts.map((c) => c.slot).sort(), `${slug}: a sample per slot`);
    for (const c of m.contracts) {
      const slot = s.slots[c.slot];
      assert.equal(slot.contract, c.contract);
      assert.ok(slot.items.length > 0, `${slug}.${c.slot}: rows`);
      const fields = CATALOG[c.contract];
      const ids = new Set();
      for (const row of slot.items) {
        assert.match(row.id, ROW_ID, `${slug}.${c.slot}: id ${row.id}`);
        assert.ok(!ids.has(row.id), `${slug}.${c.slot}: ${row.id} once`);
        ids.add(row.id);
        assert.equal(typeof row.rev, "string");
        for (const k of Object.keys(row)) if (k !== "id" && k !== "rev") assert.ok(Object.hasOwn(fields, k), `${slug}.${c.slot}.${row.id}: ${k} is no field of ${c.contract}`);
        for (const [k, kind] of Object.entries(fields)) assert.equal(fieldWhy(kind, row[k]), null, `${slug}.${c.slot}.${row.id}.${k}`);
        assert.ok(JSON.stringify(row).length <= 64 * 1024);
      }
      assert.ok(slot.items.length <= 10_000);
    }
  }
});

test("pages: 0 findings on the kit's lint, one script under its cap, no h1, and the preview is the sample", () => {
  for (const [slug, { html, sample }] of Object.entries(V)) {
    assert.deepEqual(lintPage(html), [], `${slug}: lint`);
    assert.ok(html.startsWith('<main class="u-page rv '), `${slug}: a Kit page`);
    assert.ok(Buffer.byteLength(html) < 2 * 1024 * 1024);
    const script = scriptOf(html);
    assert.ok(Buffer.byteLength(script) < 256 * 1024, `${slug}: script size`);
    assert.doesNotThrow(() => new vm.Script(script, { filename: `${slug}/index.html` }), `${slug}: the script parses`);
    assert.doesNotMatch(html, /<h1\b/i);
    assert.deepEqual(embedded(html), sample, `${slug}: the embedded preview is sample.json, word for word`);
    assert.equal(html.split("/*sample:begin*/").length, 2, `${slug}: one embedded sample`);
    assert.ok(script.includes("var SAMPLE = /*sample:begin*/"), `${slug}: the sample sits in the page's one script`);
    assert.doesNotMatch(script, /\b(thr|out|prj|itm)_[0-9A-HJKMNP-TV-Z]{26}\b/, `${slug}: no record id baked in`);
    assert.ok(sample.links && sample.links.discussion && sample.links.outcome, `${slug}: linked discussion and outcome found by title`);
    for (const call of ["pill.discuss(", "pill.contract.call(", "pill.ready()", "pill.data.list(", "pill.ui.splitPane(", "pill.ui.filterBar(", "pill.ui.timeline(", "pill.store.set(", "pill.export.csv(", "pill.menu("]) assert.ok(script.includes(call), `${slug}: ${call}`);
    for (const [, name] of script.matchAll(/icon\("([a-z-]+)"\)/g)) assert.ok(ICON_NAMES.includes(name), `${slug}: icon ${name}`);
  }
});

test("Direction A: tokens only, tabular figures, no dot, no orange, no shadow, quiet callouts, no prose status", () => {
  for (const [slug, { html }] of Object.entries(V)) {
    const css = styleOf(html);
    assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i, `${slug}: raw colour`);
    assert.doesNotMatch(css, /box-shadow|text-shadow|gradient\(/, `${slug}: shadow or gradient`);
    assert.doesNotMatch(css, /border-radius:\s*50%/, `${slug}: a round mark is a dot`);
    assert.doesNotMatch(css, /position:\s*fixed|\d+d?vh\b/, `${slug}: fixed or viewport height`);
    assert.match(css, /font-variant-numeric: tabular-nums/);
    // The inspector is the kit's minimal panel (hairline sections, borderless facts, plain link rows); a callout is a
    // 2px rule at its start. Nothing is boxed: no 1px outline anywhere, every radius a pill or a 12px soft container.
    const script = scriptOf(html);
    for (const k of ["u-insp-head", "u-insp-meta", "u-insp-title", "u-insp-acts", "u-insp-sec", "u-insp-sec-h", "u-insp-lab", "u-insp-kv", "u-insp-links", "u-insp-link"]) assert.ok(script.includes(`"${k}`) || html.includes(`${k} `) || html.includes(`${k}"`), `${slug}: ${k}`);
    assert.match(css, /\.rv-call \{[^}]*border-inline-start: 2px solid/);
    assert.doesNotMatch(css, /border:\s*1px|border-style|dashed|inset 0 0 0/, `${slug}: a boxed part`);
    for (const [, r] of css.matchAll(/border-radius:\s*([^;}]+)/g)) assert.ok(["12px", "var(--u-r-pill)"].includes(r.trim()), `${slug}: radius ${r}`);
    // One filled action (Discuss); every other one is a borderless ghost capsule, filled only under the pointer or focus.
    assert.match(script, /button\("Discuss", "pri"/);
    assert.match(script, /button\(a\.label, "quiet"/);
    assert.doesNotMatch(script, /"(?:u-btn )?(?:soft|line)\b/, `${slug}: a filled or outlined secondary action`);
    // A signal is a word in its ink: no badge, token or cell has a fill of its own, and the fault ink fills nothing but
    // a track's 2px mark.
    for (const [rule, sel] of css.matchAll(/([^{}]*)\{[^}]*\}/g)) if (/\.rv-(?:tok|c|fig|attn-k|src-m)\b[^,{]*(?:,|\s*$)/.test(sel)) assert.doesNotMatch(rule, /background/, `${slug}: ${sel.trim()} is filled`);
    assert.equal((css.match(/background:[^;}]*--u-fault/g) ?? []).length, 1, `${slug}: the fault ink as a fill`);
    // Every middot is drawn between two parts, never typed at the end of one.
    // and never one opening a wrapped line: each part leads with its dot, and the first 14px of every line is clipped.
    assert.match(css, /> span::before \{ content: "\\00b7"; display: inline-block; width: 14px;/);
    assert.match(css, /margin-inline-start: -14px; clip-path: inset\(0 0 0 14px\)/);
    // and a part of several lines keeps its words: the dot's 14px is the part's own padding, on every line of it.
    assert.match(css, /> span \{ min-width: 0; padding-inline-start: 14px;/);
    // A `font` shorthand resets the figures, so they are set to one width again last.
    assert.match(css, /\.u-page\.rv \* \{ font-variant-numeric: tabular-nums; \}/);
    assert.doesNotMatch(html, /Used by|Not used yet|There (is|are) no/);
    // Phone: a back of its own, 44px targets from the kit, the tabs fit (five at most).
    assert.match(scriptOf(html), /"\\u2039 " \+ V\.back/);
  }
  for (const [slug, v] of Object.entries(V)) {
    const tabs = /tabs: \[(\[[^\]]+\](?:, )?)+\]/.exec(scriptOf(v.html))?.[0] ?? "";
    const n = (tabs.match(/\["/g) ?? []).length;
    assert.ok(n >= 4 && n <= 5, `${slug}: ${n} filter tabs`);
  }
});

test("Critical Dates: one clause conflict waiting, nearest deadline first, tasks linked by id", () => {
  const { sample: s } = V.critical_dates;
  const dates = s.slots.dates.items;
  const tasks = new Set(s.slots.tasks.items.map((t) => t.id));
  const conflicts = dates.filter((d) => d.cells.conflict_due && d.cells.conflict_clause);
  assert.equal(conflicts.length, 1);
  assert.ok(conflicts[0].cells.conflict_due > conflicts[0].cells.due);
  for (const d of dates) {
    assert.ok(d.cells.opens <= d.cells.due, `${d.id}: the window opens before it closes`);
    assert.ok(d.cells.excerpt && d.cells.clause && d.cells.page, `${d.id}: cited`);
    if (d.cells.task) assert.ok(tasks.has(d.cells.task), `${d.id}: task ${d.cells.task}`);
  }
  assert.ok(dates.some((d) => d.cells.state === "served" && !d.cells.verified), "a served date waiting on its proof");
  assert.ok(dates.some((d) => d.cells.due < s.as_of && d.cells.state === "open"), "a lapsed window");
});

test("Rent Roll: 24 units, two vacant, one superseded rent, the $50 exception and an unallocated receipt kept apart", () => {
  const { sample: s } = V.rent_roll;
  const units = s.slots.units.items;
  const ledger = s.slots.ledger.items;
  assert.equal(units.length, 24);
  assert.equal(units.filter((u) => u.cells.occupancy === "vacant").length, 2);
  assert.equal(units.filter((u) => u.cells.supersedes).length, 1);
  const b4 = units.find((u) => u.cells.code === "HC-4B").cells;
  assert.equal(b4.rent_minor, 155000);
  assert.equal(b4.prior_rent_minor, 150000);
  const dec = (ref) => ledger.filter((e) => e.account_ref === ref && e.posted_on.startsWith("2026-12")).reduce((a, e) => a + Number(e.amount_minor), 0);
  assert.equal(dec("rent.charge:hc-4b"), 150000, "billed 1,500 against a signed 1,550");
  assert.equal(dec("rent.receipt:unallocated"), 118000);
  assert.equal(dec("rent.receipt:mp-2"), 0, "the unallocated receipt is never counted as MP-2's payment");
  assert.equal(dec("rent.charge:mp-2"), 118000);
  for (const e of ledger) assert.match(e.account_ref, /^rent\.(charge|receipt):[a-z0-9-]+$/);
  assert.ok(ledger.every((e) => e.currency === "USD"));
});

test("Repairs & Turns: 9 orders, 28 photos, one missing after shot, two bids over cap together", () => {
  const { sample: s } = V.repairs_turns;
  const orders = s.slots.orders.items;
  const recs = s.slots.records.items.map((r) => r.cells);
  assert.equal(orders.length, 9);
  const defects = recs.filter((c) => c.kind === "defect");
  assert.equal(defects.reduce((a, d) => a + (d.before ? 1 : 0) + (d.after ? 1 : 0), 0), 28);
  assert.equal(defects.filter((d) => !d.after && !d.no_visit).length, 1);
  const ids = new Set(orders.map((o) => o.id));
  for (const c of recs) assert.ok(ids.has(c.order), `${c.kind} of ${c.order}`);
  assert.equal(recs.filter((c) => c.kind === "order").length, 9);
  const bids = recs.filter((c) => c.kind === "bid");
  assert.equal(bids.length, 2);
  assert.equal(new Set(bids.map((b) => b.order)).size, 1);
  const cap = recs.find((c) => c.kind === "order" && c.order === bids[0].order).cap_minor;
  assert.ok(bids.every((b) => b.amount_minor < cap) && bids.reduce((a, b) => a + b.amount_minor, 0) > cap, "each under the cap, together over it");
  for (const d of defects) assert.ok(["pending", "checked", "reopened"].includes(d.review));
});

test("Comps: one subject, named scenarios, sales, asks and rents apart, one excluded with its reason", () => {
  const { sample: s } = V.comps;
  const rows = s.slots.comps.items.map((r) => r.cells);
  assert.equal(rows.filter((c) => c.kind === "subject").length, 1);
  assert.deepEqual(rows.filter((c) => c.kind === "scenario").map((c) => c.code), ["In-place", "Stabilized"]);
  const comps = rows.filter((c) => c.kind === "comp");
  assert.deepEqual([...new Set(comps.map((c) => c.event))].sort(), ["asking", "closed", "leased"]);
  const out = comps.filter((c) => c.included === false);
  assert.equal(out.length, 1);
  assert.ok(out[0].exclusion_reason && out[0].excluded_on);
  for (const c of comps) assert.ok(c.source && c.verification && c.area_sf > 0 && c.price_minor > 0, c.code);
  // The renovated sale stands more than 15% above the rest of the closed set, so the View flags it.
  const per = (c) => c.price_minor / 100 / c.area_sf + ["size", "condition", "time", "location"].reduce((a, k) => a + (c[`adj_${k}`] ?? 0), 0);
  const closed = comps.filter((c) => c.event === "closed" && c.included !== false).map(per).sort((a, b) => a - b);
  const top = closed.pop();
  const mid = closed[Math.floor(closed.length / 2)];
  assert.ok(top / mid > 1.15);
});

// ---- A stand-in DOM and Pill for running a stock View's script in node:vm (no browser). ----
class FakeNode {
  constructor(doc, tag, text) {
    this.ownerDocument = doc; this.nodeType = tag ? 1 : 3; this.tagName = tag ? tag.toUpperCase() : "#text";
    this.children = []; this.parentNode = null; this.attrs = new Map(); this.listeners = {}; this._text = text ?? "";
    this.className = ""; this.style = { setProperty() {}, removeProperty() {} }; this.tabIndex = -1; this.type = ""; this.disabled = false; this.title = "";
  }
  get textContent() { return this.nodeType === 3 ? this._text : this.children.map((c) => c.textContent).join(""); }
  set textContent(v) { if (this.nodeType === 3) this._text = String(v); else { for (const c of this.children) c.parentNode = null; this.children = []; if (v !== "" && v !== null && v !== undefined) this.append(String(v)); } }
  get innerText() { return this.textContent; }
  append(...nodes) { for (let n of nodes) { if (typeof n === "string") n = new FakeNode(this.ownerDocument, null, n); if (n.parentNode) n.parentNode.children = n.parentNode.children.filter((c) => c !== n); n.parentNode = this; this.children.push(n); } }
  appendChild(n) { this.append(n); return n; }
  remove() { if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((c) => c !== this); this.parentNode = null; }
  get lastChild() { return this.children[this.children.length - 1] ?? null; }
  get firstChild() { return this.children[0] ?? null; }
  setAttribute(k, v) { if (k === "class") this.className = String(v); else this.attrs.set(k, String(v)); }
  getAttribute(k) { return k === "class" ? this.className : this.attrs.has(k) ? this.attrs.get(k) : null; }
  hasAttribute(k) { return k === "class" ? !!this.className : this.attrs.has(k); }
  removeAttribute(k) { this.attrs.delete(k); }
  get classList() {
    const self = this; const list = () => self.className.split(/\s+/).filter(Boolean);
    return { add: (...c) => { self.className = [...new Set([...list(), ...c])].join(" "); }, remove: (...c) => { self.className = list().filter((x) => !c.includes(x)).join(" "); }, contains: (c) => list().includes(c), toggle: (c, f) => { const on = f ?? !list().includes(c); if (on) self.classList.add(c); else self.classList.remove(c); return on; } };
  }
  addEventListener(t, f) { (this.listeners[t] ??= []).push(f); }
  removeEventListener() {}
  dispatch(type, extra = {}) { const e = { type, target: this, defaultPrevented: false, stopPropagation() {}, preventDefault() { this.defaultPrevented = true; }, ...extra }; for (const f of this.listeners[type] ?? []) f(e); return e; }
  click() { return this.dispatch("click"); }
  focus() {} scrollIntoView() {} scrollTo() {}
  getBoundingClientRect() { return { width: 0, height: 0, top: 0, left: 0, right: 0, bottom: 0 }; }
  matches(sel) { return sel.split(",").some((one) => matchOne(this, one.trim())); }
  closest(sel) { let n = this; while (n) { if (n.nodeType === 1 && n.matches(sel)) return n; n = n.parentNode; } return null; }
  *walk() { for (const c of this.children) { if (c.nodeType === 1) { yield c; yield* c.walk(); } } }
  querySelectorAll(sel) { return [...this.walk()].filter((n) => n.matches(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
}
function matchOne(n, sel) {
  const m = /^([a-z][a-z0-9-]*)?((?:\.[\w-]+)*)((?:\[[\w-]+(?:="[^"]*")?\])*)$/i.exec(sel);
  if (!m) throw new Error(`stand-in DOM: no selector ${sel}`);
  if (m[1] && n.tagName !== m[1].toUpperCase()) return false;
  const classes = (m[2] || "").split(".").filter(Boolean);
  const own = n.className.split(/\s+/);
  if (!classes.every((c) => own.includes(c))) return false;
  for (const [, k, v] of (m[3] || "").matchAll(/\[([\w-]+)(?:="([^"]*)")?\]/g)) { if (!n.hasAttribute(k)) return false; if (v !== undefined && n.getAttribute(k) !== v) return false; }
  return true;
}
const IDS = ["rv", "rv-kpis", "rv-src-m", "rv-src-t", "rv-csv", "rv-attn", "rv-band", "rv-split", "rv-filter", "rv-rows", "rv-insp"];
function makeDocument() {
  const doc = { listeners: {} };
  const byId = {};
  doc.createElement = (tag) => new FakeNode(doc, tag);
  doc.createTextNode = (t) => new FakeNode(doc, null, String(t));
  doc.addEventListener = (t, f) => { (doc.listeners[t] ??= []).push(f); };
  doc.body = new FakeNode(doc, "body");
  for (const id of IDS) { const e = new FakeNode(doc, id === "rv-rows" || id === "rv-split" ? "div" : "div"); e.attrs.set("id", id); byId[id] = e; doc.body.append(e); }
  byId["rv-split"].append(byId["rv-rows"], byId["rv-insp"]);
  doc.getElementById = (id) => byId[id] ?? null;
  return doc;
}
/** What the bridge refuses (never cuts) of a `pill.discuss` brief: why, or null. */
const briefWhy = (b) => {
  const MOST = { title: 120, subject: 120, kind: 40, instruction: 1000, prompt: 200, context: 8000 };
  if (!b || typeof b.title !== "string" || !b.title.trim()) return "no title";
  for (const [k, n] of Object.entries(MOST)) if (k in b && (typeof b[k] !== "string" || !b[k].trim() || b[k].length > n)) return `${k} ${String(b[k]).length}`;
  if (b.facts && (b.facts.length > 12 || b.facts.some((f) => !Array.isArray(f) || f.length !== 2 || f.some((x) => typeof x !== "string" || !x.trim() || x.length > 160)))) return "facts";
  return null;
};
/**
 * A Pill whose contract slots answer from `items` (paged by `page`) when live, refuse when not, and record every call.
 * `answer(slot, input, n)` may answer a list call itself (n counts that slot's calls); `delay` holds every live answer.
 */
function makePill({ live = false, items = {}, page = 7, write = () => ({ ok: true, rev: "2" }), threads = [], outcomes = [], answer = null, delay = 0, refuseBriefs = false, choose = null } = {}) {
  const calls = [], writes = [], toasts = [], briefs = [], refused = [], subs = {}, stores = [], counts = {};
  const state = { live, failLists: false, ready: false };
  const later = (v) => (delay ? new Promise((r) => setTimeout(() => r(v), delay)) : Promise.resolve(v));
  const pill = {
    contract: {
      call(slot, op, input = {}, opts = {}) {
        calls.push({ slot, op, input, opts });
        if (op === "list") {
          if (input.limit !== undefined && (input.limit < 1 || input.limit > 100)) return Promise.resolve({ ok: false, code: "invalid", limitRefused: input.limit });
          counts[slot] = (counts[slot] ?? 0) + 1;
          const own = answer ? answer(slot, input, counts[slot]) : undefined;
          if (own !== undefined) return own && typeof own.then === "function" ? own : Promise.resolve(own);
          // An unbound slot answers `unavailable`, as the hub does (a read needs a binding).
          if (!state.live || state.failLists) return Promise.resolve({ ok: false, code: "unavailable" });
          const all = items[slot] ?? []; const at = input.cursor ? Number(input.cursor) : 0; const size = Math.min(input.limit ?? 50, page);
          const next = at + size < all.length ? String(at + size) : null;
          return later({ ok: true, data: { items: JSON.parse(JSON.stringify(all.slice(at, at + size))), next }, rev: "g1" });
        }
        writes.push({ slot, op, input, opts });
        return Promise.resolve(write({ slot, op, input, opts }));
      },
      subscribe(slot, cb) { (subs[slot] ??= []).push(cb); return () => {}; },
    },
    store: { get: () => Promise.resolve({ value: null }), set: (k, v) => { stores.push([k, v]); return Promise.resolve(true); } },
    ready() { state.ready = true; },
    discuss(b) { const why = refuseBriefs ? "refused" : briefWhy(b); if (why) { refused.push({ b, why }); return Promise.reject(Object.assign(new Error(why), { code: "invalid" })); } briefs.push(b); return Promise.resolve(true); },
    toast(m) { toasts.push(String(m)); },
    confirm: () => Promise.resolve(true),
    menu: (opts) => Promise.resolve((opts.find((o) => !o.disabled) ?? {}).id ?? null),
    select: (o) => Promise.resolve(choose ? choose(o) : o.options[0]),
    clipboard: { write: () => Promise.resolve(true) },
    export: { csv: () => Promise.resolve(true) },
    open: () => Promise.resolve(true),
    call: (tool, args) => Promise.resolve(tool === "record.rows" ? { tool, read: true, answer: { rows: args.collection === "threads" ? threads : outcomes, next_cursor: null } } : null),
    data: { list: () => Promise.resolve([]) },
    ui: {
      splitPane: (el, o) => { el.setAttribute("data-show", o.show || "list"); return { show: (w) => el.setAttribute("data-show", w), update() {}, focus() {}, destroy() {} }; },
      filterBar: (el, o) => { const h = { opts: o, update: (u) => Object.assign(h.opts, u), focus() {}, destroy() {} }; return h; },
      timeline: () => ({ update() {}, focus() {}, destroy() {} }),
      diffViewer: () => ({ update() {}, focus() {}, destroy() {}, changes: () => 0 }),
    },
  };
  return { pill, calls, writes, toasts, briefs, refused, subs, stores, state };
}
async function runView(vm, script, made) {
  const document = makeDocument();
  // Real timers, every one kept so the run can clear what a View left waiting (retries, the read timeout).
  const timer = (f, ms) => { const t = setTimeout(() => { TIMERS.delete(t); f(); }, ms); TIMERS.add(t); return t; };
  const clear = (t) => { TIMERS.delete(t); clearTimeout(t); };
  const ctx = { document, pill: made.pill, innerWidth: 1440, addEventListener() {}, CSS: { escape: (s) => String(s).replace(/["\\]/g, "\\$&") }, setTimeout: timer, clearTimeout: clear, console, Intl, Date: SampleDate, Math, JSON, Promise, crypto: globalThis.crypto, Uint32Array };
  vm.createContext(ctx);
  vm.runInContext(script, ctx);
  await settle();
  return { document, ...made };
}
const TIMERS = new Set();
after(() => { for (const t of TIMERS) clearTimeout(t); TIMERS.clear(); });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (n = 30) => { for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0)); };

/* ---- behavioural: each View's script run in node:vm on the stand-in DOM and Pill above ---- */
const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 };
const itemsOf = (sample) => Object.fromEntries(Object.entries(sample.slots).map(([k, v]) => [k, v.items]));
const run = (slug, opts = {}) => runView(vm, scriptOf(V[slug].html), makePill({ items: itemsOf(V[slug].sample), ...opts }));
const $ = (d, id) => d.getElementById(id);
const rowsShown = (d) => $(d, "rv-rows").querySelectorAll(".rv-row");
const buttonIn = (root, words) => root.querySelectorAll("button").find((b) => b.textContent.trim() === words) ?? null;
/** The write each View's first decision leads to, from its inspector: Verify, Mark explained, Mark checked, Exclude as outlier. */
/** A second write each View offers once its first has landed. */
const SECOND = { critical_dates: "Mark served", rent_roll: "Explained", repairs_turns: "Mark checked", comps: "Exclude" };
const WRITE = { critical_dates: ["Verify", "dates", "patch"], rent_roll: ["Mark explained", "units", "patch"], repairs_turns: ["Mark checked", "records", "patch"], comps: ["Exclude as outlier", "comps", "patch"] };

test("behaviour: unconnected, each View draws its preview, says ready, follows its slots and reads at most 100 a page", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const v = await run(slug);
    assert.equal(v.state.ready, true, `${slug}: ready`);
    assert.equal($(v.document, "rv-src-m").textContent, "Preview", slug);
    assert.ok(rowsShown(v.document).length > 0, `${slug}: rows`);
    assert.deepEqual(Object.keys(v.subs).sort(), V[slug].manifest.contracts.map((c) => c.slot).sort(), `${slug}: a feed per slot, bound or not`);
    for (const c of v.calls.filter((x) => x.op === "list")) assert.ok(c.input.limit >= 1 && c.input.limit <= 100, `${slug}: list limit ${c.input.limit}`);
  }
});

test("behaviour: live, every page is followed at limit 100 and the rows are the slot's own; a failing reload stays live", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const preview = rowsShown((await run(slug)).document).length;
    const v = await run(slug, { live: true, page: 7 });
    assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", slug);
    assert.equal(rowsShown(v.document).length, preview, `${slug}: the same rows, read live`);
    for (const [slot, items] of Object.entries(itemsOf(V[slug].sample))) {
      const lists = v.calls.filter((c) => c.op === "list" && c.slot === slot);
      assert.equal(lists.length, Math.max(1, Math.ceil(items.length / 7)), `${slug}.${slot}: every page`);
      assert.ok(lists.every((c) => c.input.limit === 100), `${slug}.${slot}: limit 100`);
      assert.ok(lists.slice(1).every((c) => typeof c.input.cursor === "string"), `${slug}.${slot}: the cursor followed`);
    }
    // A slot event while the binding is down: one reload, which fails; the View keeps its live rows and never shows the sample.
    v.state.failLists = true;
    for (const cbs of Object.values(v.subs)) for (const cb of cbs) cb({ seq: 1, kind: "invalidate" });
    await settle();
    assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", `${slug}: sticky live`);
    assert.equal(rowsShown(v.document).length, preview, `${slug}: rows kept`);
  }
});

test("behaviour: a write names its row's id and rev with a fresh random key; conflict, unknown outcome and denied are told apart", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const [words, slot, op] = WRITE[slug];
    const v = await run(slug, { live: true });
    const b = buttonIn($(v.document, "rv-insp"), words);
    assert.ok(b, `${slug}: a ${words} action`);
    b.click();
    await settle();
    assert.equal(v.writes.length, 1, `${slug}: one write`);
    const w = v.writes[0];
    assert.equal(w.slot, slot); assert.equal(w.op, op);
    assert.ok(itemsOf(V[slug].sample)[slot].some((x) => x.id === w.input.id), `${slug}: the input names its row`);
    assert.equal(w.opts.expectedRev, "1", `${slug}: the rev read`);
    assert.ok(typeof w.opts.key === "string" && w.opts.key.length >= 12 && w.opts.key !== w.input.id && !w.opts.key.includes(w.input.id), `${slug}: a fresh key, never the row id`);
    if (op === "patch") assert.ok(Object.values(w.input.cells).every((c) => c === null || ["string", "number", "boolean"].includes(typeof c)), `${slug}: scalar cells`);
    for (const [code, said] of [["conflict", "Changed elsewhere \u00b7 reloaded"], ["unknown_outcome", "May have saved \u00b7 reloading"], ["denied", "Not saved \u00b7 denied"]]) {
      const x = await run(slug, { live: true, write: () => ({ ok: false, code }) });
      const before = x.calls.filter((c) => c.op === "list").length;
      buttonIn($(x.document, "rv-insp"), words).click();
      await settle();
      assert.ok(x.toasts.includes(said), `${slug} ${code}: ${JSON.stringify(x.toasts)}`);
      const relisted = x.calls.filter((c) => c.op === "list").length > before;
      assert.equal(relisted, code !== "denied", `${slug} ${code}: listed again`);
    }
    // Two writes, two keys, in every View.
    const y = await run(slug, { live: true });
    buttonIn($(y.document, "rv-insp"), words).click(); await settle();
    const again = buttonIn($(y.document, "rv-insp"), SECOND[slug]);
    assert.ok(again, `${slug}: a second write, ${SECOND[slug]}`);
    again.click(); await settle();
    assert.ok(y.writes.length >= 2, `${slug}: two writes`);
    assert.equal(new Set(y.writes.map((w) => w.opts.key)).size, y.writes.length, `${slug}: a fresh key for each`);
  }
});

test("behaviour: every sample row's Discuss brief holds to DISCUSS_MOST, with no empty part", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const v = await run(slug);
    const d = v.document;
    const seen = new Set();
    for (const k of [null, ...$(d, "rv-kpis").querySelectorAll(".rv-kpi")]) {
      if (k) { k.click(); await settle(2); }
      for (const r of rowsShown(d)) {
        const id = r.getAttribute("data-id");
        if (seen.has(id)) continue;
        r.click(); await settle(2);
        buttonIn($(d, "rv-insp").querySelector(".u-insp-acts"), "Discuss").click(); await settle(2);
        seen.add(id);
      }
    }
    assert.ok(seen.size >= rowsShown(d).length && v.briefs.length === seen.size, `${slug}: ${seen.size} briefs`);
    for (const b of v.briefs) {
      for (const k of Object.keys(b)) assert.ok(k in DISCUSS_MOST, `${slug}: ${k}`);
      for (const k of ["title", "subject", "kind", "instruction", "prompt", "context"]) if (k in b) assert.ok(typeof b[k] === "string" && b[k].trim() && b[k].length <= DISCUSS_MOST[k], `${slug}: ${k} ${String(b[k]).length}`);
      assert.ok(b.title && b.kind, `${slug}: titled`);
      assert.ok(!b.facts || (b.facts.length <= 12 && b.facts.every(([l, x]) => String(l).trim() && String(x).trim() && l.length <= 160 && x.length <= 160)), `${slug}: facts`);
    }
  }
});

test("behaviour: live mode borrows nothing of the sample: links come from the rows, the zone from the data", async () => {
  const links = V.critical_dates.sample.links;
  const threads = [{ id: "t1", title: links.discussion }], outcomes = [{ id: "o1", title: links.outcome }];
  const preview = await run("critical_dates", { threads, outcomes });
  assert.equal($(preview.document, "rv-insp").querySelectorAll(".u-insp-link").length, 3, "preview: task, discussion and outcome found by title");
  const live = await run("critical_dates", { live: true, threads, outcomes });
  assert.equal($(live.document, "rv-insp").querySelectorAll(".u-insp-link").length, 1, "live: the sample's titles are not the project's");
  const dates = itemsOf(V.critical_dates.sample).dates.map((x) => ({ ...x, cells: { ...x.cells, zone: "Europe/London", discussion: "Lease desk" } }));
  const own = await run("critical_dates", { live: true, items: { ...itemsOf(V.critical_dates.sample), dates }, threads: [{ id: "t9", title: "Lease desk" }] });
  assert.match($(own.document, "rv-src-t").textContent, /London time/);
  assert.doesNotMatch($(own.document, "rv-src-t").textContent, /New York/);
  assert.equal($(own.document, "rv-insp").querySelectorAll(".u-insp-link").length, 2, "live: the row's own discussion");
  // A shared work.items@1 row no order names is not one of Repairs & Turns' orders.
  const it = itemsOf(V.repairs_turns.sample);
  const rt = await run("repairs_turns", { live: true, items: { ...it, orders: [...it.orders, { id: "wi-x", rev: "1", title: "Someone else's task", state: "open" }] } });
  assert.equal(rowsShown(rt.document).length, it.orders.length);
});

test("behaviour: the domain figures add up from the rows", async () => {
  const rr = V.rent_roll.sample.slots.ledger.items.filter((e) => e.posted_on.startsWith("2026-12"));
  const sum = (re) => rr.filter((e) => re.test(e.account_ref)).reduce((a, e) => a + Number(e.amount_minor), 0) / 100;
  const r = await run("rent_roll");
  const src = $(r.document, "rv-src-t").textContent;
  assert.ok(src.includes(`Billed $${sum(/^rent\.charge:/).toLocaleString("en-US")}`), src);
  assert.ok(src.includes(`Received $${sum(/^rent\.receipt:(?!unallocated)/).toLocaleString("en-US")}`), src);
  assert.match(src, /Unallocated \$1,180/);
  assert.match($(r.document, "rv-kpis").textContent, /2Short/);
  const cd = await run("critical_dates");
  assert.ok(rowsShown(cd.document).find((x) => x.getAttribute("data-id") === "cd-104").textContent.includes("10d"), "CD-104: 10 days left on Dec 21");
  const rt = await run("repairs_turns");
  const recs = V.repairs_turns.sample.slots.records.items.map((x) => x.cells);
  const done = new Set(V.repairs_turns.sample.slots.orders.items.filter((o) => o.state === "done").map((o) => o.id));
  const blocking = recs.filter((c) => c.kind === "defect" && c.blocking && c.review !== "checked" && !done.has(c.order)).length;
  assert.match($(rt.document, "rv-kpis").textContent, new RegExp(`${blocking}Blocking defects`));
  const cp = await run("comps");
  const band = $(cp.document, "rv-band").textContent;
  const comps = V.comps.sample.slots.comps.items.map((x) => x.cells).filter((c) => c.kind === "comp" && c.event === "closed" && c.included !== false);
  const adj = comps.map((c) => c.price_minor / 100 / c.area_sf + ["size", "condition", "time", "location"].reduce((a, k) => a + (c[`adj_${k}`] ?? 0), 0)).sort((a, b) => a - b);
  const med = adj.length % 2 ? adj[(adj.length - 1) / 2] : (adj[adj.length / 2 - 1] + adj[adj.length / 2]) / 2;
  assert.ok(band.includes(`Median$${Math.round(med)}`), band);
  assert.ok(band.includes(`Implied value$${Math.round((med * 3960) / 1000)}k`), band);
});

/* ---- Step 4 (Review 1 #46421): one behavioural test per finding ---- */
const unit = (code, building, rent) => ({ id: code.toLowerCase(), rev: "1", cells: { code, building, unit: code, lease: "L-" + code, occupancy: "occupied", rent_minor: rent * 100, lease_start: "2026-01-01", lease_end: "2027-12-31", tenant: "T " + code } });
const entry = (id, date, ref, dollars) => ({ id, rev: "1", posted_on: date, account_ref: ref, amount_minor: String(dollars * 100), currency: "USD" });

test("P1-1: a required slot live with an optional slot unbound, busy or slow is live, the optional one empty", async () => {
  for (const code of ["unavailable", "rate_limited", "slow"]) {
    const v = await run("critical_dates", { live: true, answer: (slot) => (slot !== "tasks" ? undefined : code === "slow" ? new Promise(() => {}) : { ok: false, code }) });
    if (code === "slow") await wait(2700);
    assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", code);
    assert.equal(rowsShown(v.document).length, V.critical_dates.sample.slots.dates.items.length, `${code}: the live dates`);
    assert.ok(!$(v.document, "rv-insp").textContent.includes("Confirm deadline and prepare"), `${code}: no sample task`);
  }
});

test("P1-2: a binding slower than the ready window paints the preview, then switches live when it lands", async () => {
  const v = await run("comps", { live: true, delay: 3000, page: 100 });
  assert.equal($(v.document, "rv-src-m").textContent, "", "not painted before the window");
  await wait(2700);
  assert.equal(v.state.ready, true);
  assert.equal($(v.document, "rv-src-m").textContent, "Preview", "the preview at the window");
  await wait(600); await settle();
  assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", "live once the slow read lands");
});

test("P1-2: a failed read is tried again with backoff, honouring the rate limit's wait", async () => {
  for (const [code, retry] of [["unavailable", 0], ["rate_limited", 1800]]) {
    let fail = false;
    const v = await run("comps", { live: true, answer: (slot, input, n) => (fail && n < 6 ? { ok: false, code, retryAfterMs: retry || undefined } : undefined) });
    const before = v.calls.filter((c) => c.op === "list").length;
    fail = true;
    for (const cb of v.subs.comps) cb({ seq: 1, kind: "invalidate" });
    await settle();
    const t0 = v.calls.filter((c) => c.op === "list").length;
    assert.equal(t0, before + 1, `${code}: the event's read`);
    await wait(retry ? 1200 : 500);
    assert.equal(v.calls.filter((c) => c.op === "list").length, t0, `${code}: not before the wait`);
    await wait(retry ? 900 : 1100);
    assert.ok(v.calls.filter((c) => c.op === "list").length > t0, `${code}: read again`);
    fail = false;
    await wait(2200); await settle();
    assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", `${code}: still live`);
  }
});

test("P1-3: another View's ledger rows never make Rent Roll's period", async () => {
  const it = itemsOf(V.rent_roll.sample);
  const v = await run("rent_roll", { live: true, items: { ...it, ledger: [...it.ledger, entry("je-x", "2027-01-04", "opex.utilities", 900)] } });
  const src = $(v.document, "rv-src-t").textContent;
  assert.match(src, /Dec 2026/);
  assert.doesNotMatch(src, /Jan 2027/);
  assert.doesNotMatch($(v.document, "rv-attn").textContent, /HC-1A/);
});

test("P1-4: Repairs' owner ask and dispatch draft go through the brief's caps, and a refusal says so", async () => {
  const it = itemsOf(V.repairs_turns.sample);
  const records = it.records.map((r) => (r.cells.kind === "order" && r.cells.order === "wo-309" ? { ...r, cells: Object.fromEntries(Object.entries(r.cells).filter(([k]) => k !== "entry")) } : r));
  for (let i = 0; i < 11; i++) records.push({ id: `bx-${i}`, rev: "1", cells: { kind: "bid", order: "wo-309", vendor: `Vendor ${i}`, scope: "x".repeat(150), amount_minor: 20000, received: "2026-12-16" } });
  const v = await run("repairs_turns", { live: true, items: { ...it, records } });
  rowsShown(v.document).find((x) => x.getAttribute("data-id") === "wo-309").click(); await settle();
  buttonIn($(v.document, "rv-insp"), "Ask owner").click(); await settle();
  $(v.document, "rv-insp").querySelector(".rv-more").click(); await settle();
  assert.equal(v.refused.length, 0, JSON.stringify(v.refused.map((x) => x.why)));
  assert.equal(v.briefs.length, 2, "owner ask and dispatch draft opened");
  assert.ok(v.briefs.every((b) => briefWhy(b) === null && !JSON.stringify(b).includes("undefined")));
  assert.match($(v.document, "rv-insp").textContent, /13 bids on one incident pass the cap together/);
  const no = await run("repairs_turns", { refuseBriefs: true });
  rowsShown(no.document).find((x) => x.getAttribute("data-id") === "wo-309").click(); await settle();
  buttonIn($(no.document, "rv-insp"), "Ask owner").click(); await settle();
  assert.ok(no.toasts.includes("A discussion could not open from here"));
});

test("P2-1: Rent Roll groups by its own buildings in every sort, receipts last; Repairs says the bid count", async () => {
  const ledger = [entry("je-1", "2026-12-01", "rent.charge:oak-1", 1000), entry("je-2", "2026-12-02", "rent.receipt:oak-1", 1000), entry("je-3", "2026-12-01", "rent.charge:bay-1", 1200), entry("je-4", "2026-12-03", "rent.receipt:unallocated", 50), entry("je-5", "2026-12-03", "rent.receipt:unallocated", 60)];
  const units = [unit("OAK-1", "Oak Tower", 1000), unit("BAY-1", "Bay Plaza", 1200), unit("ELM-1", "Elm Yard", 900), unit("OAK-2", "Oak Tower", 1100)];
  for (const sort of ["building", "gap", "rent"]) {
    const v = await run("rent_roll", { live: true, items: { ledger, units }, choose: (o) => o.options.find((x) => x.id === sort) ?? o.options[0] });
    if (sort !== "building") { buttonIn($(v.document, "rv-filter"), "Sort: Building \u25be").click(); await settle(); }
    const heads = $(v.document, "rv-rows").querySelectorAll(".rv-group").map((g) => g.querySelector("b").textContent);
    assert.deepEqual(heads, ["Bay Plaza", "Elm Yard", "Oak Tower", "Unallocated receipts"], sort);
    const codes = rowsShown(v.document).map((r) => r.querySelector(".rv-code").textContent);
    assert.ok(codes.includes("RCPT-1203-1") && codes.includes("RCPT-1203-2"), `${sort}: same-day receipts told apart ${codes}`);
  }
  const it = itemsOf(V.repairs_turns.sample);
  const one = it.records.filter((r) => !(r.cells.kind === "bid" && r.id === "bd-2")).map((r) => (r.id === "bd-1" ? { ...r, cells: { ...r.cells, amount_minor: 160000 } } : r));
  const v = await run("repairs_turns", { live: true, items: { ...it, records: one } });
  rowsShown(v.document).find((x) => x.getAttribute("data-id") === "wo-309").click(); await settle();
  assert.match($(v.document, "rv-insp").textContent, /The bid passes the cap/);
  assert.doesNotMatch($(v.document, "rv-insp").textContent, /bids on one incident/i);
});

test("P2-2: Comps speaks the data's currency everywhere", async () => {
  const it = itemsOf(V.comps.sample);
  const comps = it.comps.map((r) => (r.cells.kind === "subject" ? { ...r, cells: { ...r.cells, currency: "EUR" } } : r));
  const v = await run("comps", { live: true, items: { comps } });
  const text = $(v.document, "rv").textContent + $(v.document, "rv-band").textContent + $(v.document, "rv-rows").textContent + $(v.document, "rv-insp").textContent;
  assert.match(text, /EUR 233\.17\/sf/);
  assert.doesNotMatch(text, /\$/);
});

test("P2-3: a low outlier is said as below the rest", async () => {
  const it = itemsOf(V.comps.sample);
  const comps = it.comps.map((r) => (r.id === "c-07" ? { ...r, cells: { ...r.cells, price_minor: 54000000, adj_condition: 0 } } : r));
  const v = await run("comps", { live: true, items: { comps } });
  const attn = $(v.document, "rv-attn").textContent;
  assert.match(attn, /% below the rest/);
  assert.doesNotMatch(attn + $(v.document, "rv-insp").textContent, /-\d+% above|\+-|\+\u2212/);
  assert.match($(v.document, "rv-insp").textContent, /Below the rest\u2212\d+%/);
});

test("P2-4: a comp with its distance missing or as text still draws, said as a dash", async () => {
  const it = itemsOf(V.comps.sample);
  const comps = it.comps.map((r) => (r.id === "c-04" ? { ...r, cells: Object.fromEntries(Object.entries(r.cells).filter(([k]) => k !== "distance_mi")) } : r.id === "c-01" ? { ...r, cells: { ...r.cells, distance_mi: "0.4" } } : r));
  const v = await run("comps", { live: true, items: { comps } });
  assert.equal(v.state.ready, true);
  assert.equal(rowsShown(v.document).length, 6);
  const rows = $(v.document, "rv-rows").textContent;
  assert.match(rows, /\u2014/);
  assert.match(rows, /0\.4 mi/);
});

test("P2-5: history stays within one store value however many decisions are made", async () => {
  const v = await run("comps");
  for (let i = 0; i < 220; i++) {
    const b = buttonIn($(v.document, "rv-insp"), "Exclude") ?? buttonIn($(v.document, "rv-insp"), "Include");
    b.click(); await settle(3);
  }
  const [key, value] = v.stores[v.stores.length - 1];
  assert.equal(key, "comps_v1_preview");
  const entries = Object.values(value.log).reduce((a, l) => a + l.length, 0);
  assert.ok(entries <= 350, `${entries} entries`);
  assert.ok(JSON.stringify(value).length <= 64 * 1024, `${JSON.stringify(value).length} bytes`);
});

test("minors: preview edits survive a preview read, Critical Dates serves without a method, phone KPIs are pills, no second Discuss", async () => {
  const v = await run("comps");
  buttonIn($(v.document, "rv-insp"), "Exclude as outlier").click(); await settle();
  for (const cb of v.subs.comps) cb({ seq: 1, kind: "invalidate" });
  await settle();
  assert.equal($(v.document, "rv-src-m").textContent, "Preview");
  $(v.document, "rv-kpis").querySelectorAll(".rv-kpi").find((k) => /Excluded/.test(k.textContent)).click(); await settle();
  assert.ok(rowsShown(v.document).some((r) => r.getAttribute("data-id") === "c-07"), "the exclusion kept across a preview read");
  const cp = await run("comps");
  const callout = $(cp.document, "rv-insp").querySelector(".rv-call");
  assert.equal(buttonIn(callout, "Discuss"), null, "one Discuss, in the action strip");
  const it = itemsOf(V.critical_dates.sample);
  const dates = it.dates.map((r) => (r.id === "cd-104" ? { ...r, cells: Object.fromEntries(Object.entries(r.cells).filter(([k]) => k !== "method")) } : r));
  const cd = await run("critical_dates", { live: true, items: { ...it, dates } });
  buttonIn($(cd.document, "rv-insp"), "Mark served").click(); await settle();
  assert.equal(cd.writes.length >= 1, true, "served");
  for (const slug of Object.keys(VIEWS)) assert.match(styleOf(V[slug].html), /\.rv\[data-narrow\] \.rv-kpi \{[^}]*border-radius: var\(--u-r-pill\)/);
});

/* ---- Step 4b (Review 2 #47153) ---- */
const pageOf = (all, input) => { const at = input.cursor ? Number(input.cursor) : 0; const size = Math.min(input.limit ?? 50, 100); const next = at + size < all.length ? String(at + size) : null; return { ok: true, data: { items: JSON.parse(JSON.stringify(all.slice(at, at + size))), next }, rev: "g1" }; };
const lists = (v, slot) => v.calls.filter((c) => c.op === "list" && (!slot || c.slot === slot)).length;

test("R2-P1 Repro A: an unbound optional slot spends no retries; a later rate limit on the bound slot is still retried", async () => {
  let limited = false;
  const v = await run("critical_dates", { live: true, answer: (slot, input) => (slot === "tasks" ? { ok: false, code: "unavailable" } : limited ? ((limited = false), { ok: false, code: "rate_limited", retryAfterMs: 300 }) : undefined) });
  assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill");
  const after = lists(v);
  await wait(3200);
  assert.equal(lists(v), after, "0 spurious re-reads while tasks is unbound");
  limited = true;
  for (const cb of v.subs.dates) cb({ seq: 2, kind: "invalidate" });
  await settle();
  const t0 = lists(v, "dates");
  await wait(1500); await settle();
  assert.ok(lists(v, "dates") > t0, "the rate-limited read is tried again");
  assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill");
});

test("R2-P1 Repro B: installed unbound, then bound, a first read that fails once is retried and flips live", async () => {
  let isBound = false, failOnce = true;
  const v = await run("comps", { live: true, answer: () => (!isBound ? { ok: false, code: "unavailable" } : failOnce ? ((failOnce = false), { ok: false, code: "unavailable" }) : undefined) });
  assert.equal($(v.document, "rv-src-m").textContent, "Preview");
  isBound = true; // the member binds the slot
  for (const cb of v.subs.comps) cb({ seq: 1, kind: "reset" });
  await settle();
  assert.equal($(v.document, "rv-src-m").textContent, "Preview", "the first read after binding failed");
  await wait(2300); await settle();
  assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", "retried and live");
});

test("R2-P2 Repro C: a bound optional slot answering in 1.6 s is shown once it lands", async () => {
  const tasks = itemsOf(V.critical_dates.sample).tasks;
  const v = await run("critical_dates", { live: true, answer: (slot, input) => (slot === "tasks" ? new Promise((r) => setTimeout(() => r(pageOf(tasks, input)), 1600)) : undefined) });
  await wait(1700); await settle();
  assert.equal($(v.document, "rv-src-m").textContent, "Kept in Pill", "live without waiting for tasks");
  assert.ok(!$(v.document, "rv-insp").textContent.includes("Confirm deadline and prepare"), "no task yet");
  await wait(4500); await settle();
  assert.ok($(v.document, "rv-insp").textContent.includes("Confirm deadline and prepare"), "the task row once tasks lands");
});

test("Step 4b minors: the main Discuss toasts a synchronous throw; no brief carries context; a late live switch selects the decision", async () => {
  const v = await run("rent_roll");
  v.pill.discuss = () => { throw new Error("refused"); };
  buttonIn($(v.document, "rv-insp").querySelector(".u-insp-acts"), "Discuss").click(); await settle();
  assert.ok(v.toasts.includes("A discussion could not open from here"));
  const b = await run("critical_dates");
  for (const r of rowsShown(b.document).slice(0, 4)) { r.click(); await settle(2); buttonIn($(b.document, "rv-insp").querySelector(".u-insp-acts"), "Discuss").click(); await settle(2); }
  assert.ok(b.briefs.length >= 4 && b.briefs.every((x) => !("context" in x)));
  const late = await run("comps", { live: true, delay: 3000, page: 100 });
  await wait(3500); await settle();
  assert.equal($(late.document, "rv-src-m").textContent, "Kept in Pill");
  assert.equal(rowsShown(late.document).find((r) => r.getAttribute("aria-selected") === "true")?.getAttribute("data-id"), "c-07", "the decision row, not row 0");
});

/* ---- Craft polish: what the eye checks hold to ---- */
test("polish: the inspector follows the selection when a tab moves it", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const v = await run(slug), d = v.document;
    for (const k of $(d, "rv-kpis").querySelectorAll(".rv-kpi").map((_, i) => i)) {
      $(d, "rv-kpis").querySelectorAll(".rv-kpi")[k].click(); await settle(2);
      const on = rowsShown(d).find((r) => r.getAttribute("aria-selected") === "true");
      if (!on) continue;
      const code = $(d, "rv-insp").querySelector(".rv-pid").textContent;
      assert.ok(on.getAttribute("aria-label").includes(code), `${slug}: ${code} beside "${on.getAttribute("aria-label")}"`);
    }
  }
});

test("polish: a row says its facts whole to a reader, its figures under named columns", async () => {
  const rr = await run("rent_roll"), at = (v, id) => rowsShown(v.document).find((r) => r.getAttribute("data-id") === id);
  assert.equal(at(rr, "hc-4b").getAttribute("aria-label"), "HC-4B, R. Okafor, signed $1,550.00, billed $1,500.00, received $1,500.00, Underbilled $50");
  assert.equal(at(rr, "hc-1a").getAttribute("aria-label"), "HC-1A, D. Mensah, signed $1,395.00, billed $1,395.00, received $1,395.00, Matched");
  assert.match($(rr.document, "rv-rows").querySelector(".rv-head").textContent, /^UnitSignedBilledReceivedException$/);
  // Each building's heading sums its own rows.
  const sums = $(rr.document, "rv-rows").querySelectorAll(".rv-group").map((g) => g.querySelectorAll(".rv-c").map((c) => c.textContent));
  assert.deepEqual(sums[0], ["16,185.00", "16,135.00", "15,910.00"]);
  assert.deepEqual(sums.at(-1), ["", "", "1,180.00"], "an unallocated receipt is nobody's rent");
  const cd = await run("critical_dates");
  assert.equal(at(cd, "cd-104").getAttribute("aria-label"), "Renewal option notice, CD-104, Linden Row Suite 3, Lease \u00a74.2, opens Oct 2, 2026, deadline Dec 31, 2026, 10 days left, Conflict");
  const cp = await run("comps");
  assert.match(at(cp, "c-07").getAttribute("aria-label"), /raw \$273\.17\/sf, adjusted \$233\.17\/sf, outlier$/);
  // No row is without its columns' cells, or the whole of its width.
  for (const v of [rr, cd, cp, await run("repairs_turns")]) for (const r of rowsShown(v.document)) {
    const n = r.children.filter((c) => /\brv-(?:c|tr)\b/.test(c.className)).length, want = $(v.document, "rv-rows").querySelector(".rv-head").children.length - 1;
    assert.ok(n === want || (n === 0 && r.getAttribute("data-whole")), `${r.getAttribute("data-id")}: ${n} cells of ${want}`);
  }
});

test("polish: one receipt that settles a unit is offered beside Discuss, and matching it is one write", async () => {
  const v = await run("rent_roll", { live: true });
  rowsShown(v.document).find((r) => r.getAttribute("data-id") === "mp-2").click(); await settle(2);
  buttonIn($(v.document, "rv-insp").querySelector(".u-insp-acts"), "Match RCPT-1203-1").click(); await settle();
  assert.equal(v.writes.length, 1);
  assert.deepEqual([v.writes[0].input.id, v.writes[0].input.cells.alloc_receipt], ["mp-2", "je-0130"]);
});

/* ---- Step 4 of the polish (review #50035) ---- */
/** The sample's subject and scenarios with `n` live comps of their own prices, in three sets. */
const manyComps = (n) => {
  const all = itemsOf(V.comps.sample).comps, base = all.filter((x) => x.cells.kind === "comp");
  const comps = Array.from({ length: n }, (_, i) => { const b = base[i % base.length]; return { ...b, id: `g-${i}`, cells: { ...b.cells, code: `G-${i}`, price_minor: b.cells.price_minor + ((i * 7919) % 900000) } }; });
  return { comps: [...all.filter((x) => x.cells.kind !== "comp"), ...comps] };
};

test("#50035 P1: Comps works its scale and outliers out once a drawing, so 500 comps switch tabs in well under 100 ms", async () => {
  // Counted in the page's own script: a drawing's work never grows with its rows.
  const names = ["outliers", "scaleOf", "stats"];
  const counted = names.reduce((s, k) => { const at = new RegExp(`(var ${k} = function \\([^)]*\\) \\{)`); assert.match(s, at); return s.replace(at, `$1 pill.probe.${k}++;`); }, scriptOf(V.comps.html));
  const perSwitch = async (n) => {
    const made = makePill({ live: true, page: 100, items: manyComps(n) });
    made.pill.probe = Object.fromEntries(names.map((k) => [k, 0]));
    const v = await runView(vm, counted, made);
    const rent = $(v.document, "rv-kpis").querySelectorAll(".rv-kpi").findIndex((k) => /Leased rents/.test(k.textContent));
    for (const k of names) made.pill.probe[k] = 0;
    $(v.document, "rv-kpis").querySelectorAll(".rv-kpi")[rent].click();
    assert.ok(rowsShown(v.document).length > 0, `${n}: rents listed`);
    return { ...made.pill.probe };
  };
  const few = await perSwitch(28), many = await perSwitch(500);
  assert.deepEqual(many, few, "the same work for 28 comps and for 500");
  assert.equal(many.scaleOf, 1, "one scale for the one set listed");
  assert.ok(many.outliers <= 3, `outliers worked out ${many.outliers} times`);

  const v = await run("comps", { live: true, page: 100, items: manyComps(500) });
  const took = [];
  for (let i = 0; i < 6; i++) { const t = performance.now(); $(v.document, "rv-kpis").querySelectorAll(".rv-kpi")[i % 2 ? 0 : 2].click(); took.push(performance.now() - t); }
  assert.ok(Math.min(...took) < 100, `a tab switch of 500 comps: ${took.map((t) => t.toFixed(0)).join(", ")} ms`);
});

test("#50035 P1: an outlier is still 15% off the median of the rest, whatever the set's size, ties or side", async () => {
  const made = makePill({ live: true, page: 100, items: manyComps(40) });
  await runView(vm, scriptOf(V.comps.html).replace("var remember = function", "pill.outliers = outliers;\nvar remember = function"), made);
  const median = (a) => { const s = [...a].sort((x, y) => x - y), h = Math.floor(s.length / 2); return !s.length ? 0 : s.length % 2 ? s[h] : (s[h - 1] + s[h]) / 2; };
  /** The rule as it reads: each comp against the median of every other included one of its set. */
  const plain = (rows) => rows.filter((r) => r.included && r.c.event !== "asking")
    .map((r) => { const rest = median(rows.filter((x) => x !== r && x.included && x.c.event === r.c.event).map((x) => x.adjusted)); return { id: r.id, rest, pct: rest ? (r.adjusted / rest - 1) * 100 : 0 }; })
    .filter((o) => o.rest && Math.abs(o.pct) >= 15).sort((a, b) => Math.abs(b.pct) - Math.abs(a.pct));
  let seed = 7; const next = (n) => (seed = (seed * 48271) % 2147483647) % n;
  let found = 0;
  for (let round = 0; round < 300; round++) {
    const rows = Array.from({ length: round % 24 }, (_, i) => ({ id: `r${i}`, included: next(8) > 0, adjusted: 150 + next(12) * 10, c: { event: ["closed", "leased", "asking"][next(3)] } }));
    const got = made.pill.outliers({ rows }).map((o) => ({ id: o.r.id, rest: o.rest, pct: o.pct }));
    assert.equal(JSON.stringify(got), JSON.stringify(plain(rows)), `round ${round}`);
    found += got.length;
  }
  assert.ok(found > 300, `${found} outliers compared`);
});

test("#50035 minor: Repairs says what is committed only against what it knows", async () => {
  const it = itemsOf(V.repairs_turns.sample);
  const said = async (drop) => {
    const records = it.records.map((r) => (r.cells.kind === "order" && r.cells.order === "wo-311" ? { ...r, cells: Object.fromEntries(Object.entries(r.cells).filter(([k]) => !drop.includes(k))) } : r));
    const v = await run("repairs_turns", { live: true, items: { ...it, records } });
    rowsShown(v.document).find((x) => x.getAttribute("data-id") === "wo-311").click(); await settle(2);
    return $(v.document, "rv-insp").textContent;
  };
  assert.match(await said([]), /Committed\$2,840\.00 of \$3,500\.00 cap/);
  assert.doesNotMatch(await said(["committed_minor", "cap_minor"]), /Committed|\u2014 of/);
  assert.match(await said(["cap_minor"]), /Committed\$2,840\.00(?! of)/);
});
