// The Marketing & Growth niche's stock Built-In Views (`itm_01MACVZVXHC77HJY2BGZ4RCF08`, wiki `niches/views-pass3-group-a`,
// `niches/marketing`): `marketing.publishing_calendar`, `marketing.creative_matrix` and `marketing.search_map`, each a
// package under `pill/crates/hub/stock_views/marketing/<slug>/` (manifest.json, index.html, sample.json; waves/active
// #45218). Held here: each manifest's closed keys and values, its sample embedded word for word, the kit's lint, the
// sample's own arithmetic, and what each View does with it, run in a small stand-in DOM with a stub `pill` (the Kit 2
// helpers stubbed to what the bundles ask of them), so the numbers on screen are the ones the spec names.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { SampleDate } from "./stock-view-harness.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/marketing");
const SLUGS = ["publishing_calendar", "creative_matrix", "search_map"];
const pkg = (slug) => {
  const dir = join(ROOT, slug);
  return { slug, manifest: JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8")), html: readFileSync(join(dir, "index.html"), "utf8"), sampleText: readFileSync(join(dir, "sample.json"), "utf8") };
};
const PKGS = Object.fromEntries(SLUGS.map((s) => [s, pkg(s)]));
const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

/** `build.rs`'s closed keys, and the frozen starter catalog (`pill_proto::view_contracts::STARTER_CONTRACTS`). */
const KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
const SLOT_KEYS = ["contract", "fallback", "mode", "optional", "slot"];
const STARTER = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const WANT = {
  publishing_calendar: { title: "Publishing Calendar", contracts: ["storage.table@1", "work.items@1"] },
  creative_matrix: { title: "Creative Matrix", contracts: ["media.assets@1", "storage.table@1"] },
  search_map: { title: "Search Map", contracts: ["storage.table@1"] },
};
const DOTTED = /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/;
const embedded = (html) => {
  const m = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html);
  assert.ok(m, "the bundle embeds its sample between the markers");
  return JSON.parse(m[1]);
};

for (const slug of SLUGS) {
  const p = PKGS[slug];
  test(`${slug}: its manifest holds exactly the closed keys, a project View of the marketing niche on the starter catalog`, () => {
    const m = p.manifest;
    assert.deepEqual(Object.keys(m).sort(), KEYS);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.niche, "marketing");
    assert.equal(m.template_id, `marketing.${slug}`);
    // A changed bundle is a new version, or a View already made of it is never offered the change.
    assert.equal(m.template_version, slug === "search_map" ? "1.0.0" : "1.0.1");
    assert.equal(m.title, WANT[slug].title);
    assert.ok(m.title.length <= 24, "a sidebar label holds 24 characters");
    assert.ok(ICON_NAMES.includes(m.icon), `icon ${m.icon} is a page icon`);
    assert.equal(m.scope, "project");
    assert.ok(["reading", "wide", "full"].includes(m.layout));
    assert.match(m.workflow_id, DOTTED);
    assert.ok(m.workflow_id.startsWith("marketing."));
    assert.ok(m.summary.length > 0 && m.summary.length <= 160 && !/\n/.test(m.summary), "one line, 160 characters at most");
    assert.deepEqual(m.contracts.map((c) => c.contract), WANT[slug].contracts);
    const slots = new Set();
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), SLOT_KEYS);
      assert.ok(STARTER.includes(c.contract), `${c.contract} is a starter contract`);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(!slots.has(c.slot), "each slot once");
      slots.add(c.slot);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store");
    }
  });

  test(`${slug}: its bundle embeds sample.json word for word and passes the kit's lint`, () => {
    assert.deepEqual(embedded(p.html), JSON.parse(p.sampleText));
    assert.deepEqual(lintPage(p.html), []);
    assert.doesNotMatch(p.html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|position:\s*fixed|\d+d?vh\b/i);
    assert.equal((p.html.match(/<script>/g) ?? []).length, 1, "one script");
    assert.ok(p.html.startsWith(`<main class="u-page `), "a page of the kit");
    assert.match(p.html, /pill\.ready\(\)/);
    assert.match(p.html, /pill\.discuss\(/);
  });

  test(`${slug}: it pages every declared slot at 100 rows, writes only read_write slots, and keeps no made-up times`, () => {
    const declared = new Map(p.manifest.contracts.map((c) => [c.slot, c.mode]));
    const listed = [...p.html.matchAll(/listAll\("([a-z_]+)"\)/g)].map((x) => x[1]);
    for (const [slot] of declared) assert.ok(listed.includes(slot), `lists ${slot}`);
    for (const slot of listed) assert.ok(declared.has(slot), `lists only declared slots (${slot})`);
    const writes = [...p.html.matchAll(/pill\.contract\.call\("([a-z_]+)", "([a-z_]+)"/g)].map((x) => [x[1], x[2]]);
    for (const [slot, op] of writes) {
      assert.ok(declared.has(slot), `calls only declared slots (${slot})`);
      assert.notEqual(op, "list", "lists go through the pager");
      assert.equal(declared.get(slot), "read_write", `${slot}.${op} writes a read_write slot`);
    }
    assert.match(p.html, /var input = \{ limit: 100 \}; if \(cursor\) input\.cursor = cursor;/, "100 rows a page, then data.next");
    assert.match(p.html, /crypto\.getRandomValues/, "a fresh random key per write");
    assert.doesNotMatch(p.html, /"Just now"|pill\.data\.list/);
  });
}

test("publishing_calendar: 28 stories, 4 undated, Launch 4.2's 9 linked with offsets from its anchor, one fixed slot and two scheduled posts", () => {
  const s = JSON.parse(PKGS.publishing_calendar.sampleText);
  const st = s.stories;
  assert.equal(st.length, 28);
  assert.equal(st.filter((x) => !x.date).length, 4);
  const launch = st.filter((x) => x.group === "launch-42");
  assert.equal(launch.length, 9);
  const day = (d) => Date.parse(`${d}T00:00:00Z`) / 86400000;
  for (const x of launch) assert.equal(day(x.date) - day(s.groups[0].anchor), x.offset, `${x.id} sits at its offset`);
  assert.equal(launch.filter((x) => x.fixed).length, 1);
  assert.equal(st.filter((x) => x.remote?.state === "Scheduled").length, 2);
  assert.equal(st.filter((x) => x.proof.state !== "Approved").length, 3);
  assert.equal(st.filter((x) => x.date && x.rights_until && x.date > x.rights_until).length, 1, "one expired right");
  assert.equal(s.external.length, 1, "the confirmed outside date is kept apart");
  assert.equal(new Set(st.map((x) => x.id)).size, 28);
});

test("creative_matrix: the file count equals the required count, yet three required crops are missing and five predate their master", () => {
  const s = JSON.parse(PKGS.creative_matrix.sampleText);
  const required = s.concepts.length * s.placements.length * s.locales.length - s.not_required.length;
  assert.equal(s.assets.length, 57);
  assert.equal(required, 57);
  const key = (a) => `${a.concept}|${a.placement}|${a.locale}`;
  const have = new Set(s.assets.map(key));
  const missing = [];
  for (const c of s.concepts) for (const p of s.placements) for (const l of s.locales) { const k = `${c.id}|${p.id}|${l}`; if (!s.not_required.includes(k) && !have.has(k)) missing.push(k); }
  assert.deepEqual(missing.sort(), ["CM-A|feed|fr", "CM-B|display|fr", "CM-D|story|de"]);
  const master = Object.fromEntries(s.concepts.map((c) => [c.id, c.master]));
  assert.equal(s.assets.filter((a) => a.from !== master[a.concept]).length, 5);
});

test("search_map: each query's clicks are the sum of its pages', a missing observation is null and no address leaves the site", () => {
  const s = JSON.parse(PKGS.search_map.sampleText);
  assert.equal(s.groups.length, 10);
  for (const g of s.groups) for (const q of g.queries) {
    assert.equal(Object.values(q.urls).reduce((a, b) => a + b, 0), q.clicks[s.period], q.query);
    for (const u of Object.keys(q.urls)) assert.ok(u.startsWith("/"), `${u} is a path`);
    for (const v of Object.values(q.clicks)) assert.ok(v === null || (Number.isInteger(v) && v >= 0));
  }
  assert.ok(s.groups.some((g) => g.queries.some((q) => q.clicks["2026-10"] === null)), "a gap stays a gap");
  assert.equal(s.groups.filter((g) => !g.page).length, 1);
});


/* ---- the Views at work, in a small stand-in DOM ---- */

class Ev { constructor(type, init = {}) { Object.assign(this, init); this.type = type; this.defaultPrevented = false; } preventDefault() { this.defaultPrevented = true; } stopPropagation() { this.stopped = true; } }
const parseSel = (sel) => sel.split(",").map((alt) => alt.replace(/>/g, " ").trim().split(/\s+/).map((part) => {
  const m = { tag: null, cls: [], attrs: [] };
  const re = /([a-zA-Z][\w-]*)|\.([\w-]+)|\[([\w-]+)(?:="((?:[^"\\]|\\.)*)")?\]/g;
  let x;
  while ((x = re.exec(part))) { if (x[1]) m.tag = x[1].toLowerCase(); else if (x[2]) m.cls.push(x[2]); else m.attrs.push([x[3], x[4] === undefined ? undefined : x[4].replace(/\\(.)/g, "$1")]); }
  return m;
}));
const hit = (e, m) => (!m.tag || e.tag === m.tag) && m.cls.every((c) => e.classList.contains(c)) && m.attrs.every(([k, v]) => e.hasAttribute(k) && (v === undefined || e.getAttribute(k) === v));
const within = (e, chain) => { if (!hit(e, chain.at(-1))) return false; let i = chain.length - 2; let n = e.parentNode; while (i >= 0 && n) { if (n.tag && hit(n, chain[i])) i--; n = n.parentNode; } return i < 0; };
class Node0 {
  constructor(doc) { this.doc = doc; this.parentNode = null; this.children = []; this.on = {}; }
  addEventListener(t, f) { (this.on[t] = this.on[t] || []).push(f); }
  removeEventListener() {}
  dispatchEvent(e) { e.target = e.target || this; for (let n = this; n && !e.stopped; n = n.parentNode) (n.on[e.type] || []).forEach((f) => f(e)); return true; }
}
class Text extends Node0 { constructor(doc, t) { super(doc); this.data = String(t); } get textContent() { return this.data; } }
class El extends Node0 {
  constructor(doc, tag) {
    super(doc);
    this.tag = tag.toLowerCase(); this.attrs = {}; this.className = ""; this.style = {}; this.value = ""; this.tabIndex = -1; this.type = ""; this.title = "";
    const me = this;
    this.classList = { contains: (c) => me.className.split(/\s+/).includes(c), add: (c) => { if (!me.classList.contains(c)) me.className = `${me.className} ${c}`.trim(); }, remove: (c) => { me.className = me.className.split(/\s+/).filter((x) => x !== c).join(" "); } };
  }
  get id() { return this.attrs.id || ""; }
  setAttribute(k, v) { if (k === "class") this.className = String(v); else this.attrs[k] = String(v); }
  getAttribute(k) { return k === "class" ? this.className : k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  removeAttribute(k) { delete this.attrs[k]; }
  append(...ns) { for (let n of ns) { if (typeof n === "string") n = new Text(this.doc, n); n.parentNode?.children.splice(n.parentNode.children.indexOf(n), 1); n.parentNode = this; this.children.push(n); } }
  insertBefore(n, ref) { n.parentNode?.children.splice(n.parentNode.children.indexOf(n), 1); n.parentNode = this; const i = this.children.indexOf(ref); this.children.splice(i < 0 ? this.children.length : i, 0, n); return n; }
  remove() { this.parentNode?.children.splice(this.parentNode.children.indexOf(this), 1); this.parentNode = null; }
  get lastChild() { return this.children.at(-1) ?? null; }
  get childElementCount() { return this.children.filter((c) => c instanceof El).length; }
  get textContent() { return this.children.map((c) => c.textContent).join(""); }
  set textContent(v) { for (const c of this.children) c.parentNode = null; this.children = []; if (v) this.append(String(v)); }
  all() { const out = []; const walk = (n) => n.children.forEach((c) => { if (c instanceof El) { out.push(c); walk(c); } }); walk(this); return out; }
  querySelectorAll(sel) { const alts = parseSel(sel); return this.all().filter((e) => alts.some((a) => within(e, a))); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  closest(sel) { const alts = parseSel(sel); for (let n = this; n?.tag; n = n.parentNode) if (alts.some((a) => within(n, a))) return n; return null; }
  focus() {}
  scrollIntoView() {}
  scrollTo() {}
  click() { this.dispatchEvent(new Ev("click")); }
}

const THREADS = [{ id: "thr_1", title: "Launch 4.2 plan" }, { id: "thr_2", title: "Spring creative review" }, { id: "thr_3", title: "Search remap · November" }, { id: "thr_4", title: "Live plan review" }];
const OUTCOMES = [{ id: "out_1", title: "Spring release live" }];

/**
 * Mounts a bundle at a frame width: its <main> parsed, its one script run with a stub `pill`. `source[slot]` fills a
 * slot: an array (pages of 2 rows, `data.next` between them) or a function of the list input answering a result.
 * A list over 100 rows is refused `invalid`, as the bridge does. `answer` is what every write is told.
 */
async function mount(slug, width = 1440, source = {}, opts = {}) {
  const html = PKGS[slug].html;
  const doc = { keys: [] };
  doc.createElement = (t) => new El(doc, t);
  doc.createTextNode = (t) => new Text(doc, t);
  doc.body = new El(doc, "body");
  doc.getElementById = (id) => doc.body.all().find((e) => e.id === id) ?? null;
  doc.querySelectorAll = (s) => doc.body.querySelectorAll(s);
  doc.querySelector = (s) => doc.body.querySelector(s);
  doc.addEventListener = (t, f) => { if (t === "keydown") doc.keys.push(f); };
  let at = doc.body;
  for (const m of html.slice(0, html.indexOf("<style>")).matchAll(/<(\/?)([a-z0-9]+)([^>]*)>|([^<]+)/gi)) {
    if (m[4]) { at.append(m[4]); continue; }
    if (m[1]) { at = at.parentNode ?? doc.body; continue; }
    const e = doc.createElement(m[2]);
    for (const a of m[3].matchAll(/([\w-]+)(?:="([^"]*)")?/g)) e.setAttribute(a[1], a[2] ?? "");
    at.append(e);
    at = e;
  }
  const said = { ready: 0, toasts: [], briefs: [], writes: [], csv: [], lists: [], refused: 0, busy: 0, bad: [], selects: [], confirms: [], scopes: [] };
  const answer = { select: null, menu: null, confirm: true, write: () => ({ ok: true, data: null, rev: `rev-${said.writes.length}` }) };
  /* As the bridge holds them (bridge.ts): text of 1..most characters, else the call is refused. */
  const fits = (v, most) => typeof v === "string" && v.length > 0 && v.length <= most;
  const refuse = (what) => { said.bad.push(what); return Promise.reject(new Error(`bad_args: ${what}`)); };
  const busySlots = new Set();
  const subs = {};
  const handle = (el, o) => ({ update: (n) => Object.assign(o, n), focus() {}, destroy() {}, show: (v) => el.setAttribute("data-show", v) });
  const needLabel = (o) => { if (!o.label) throw new Error("pill.ui: a label"); };
  const store = {};
  const list = (slot, input) => {
    said.lists.push([slot, input]);
    if (!input || !(input.limit >= 1 && input.limit <= 100)) { said.refused++; return { ok: false, code: "invalid" }; }
    const s = source[slot];
    if (typeof s === "function") return s(input);
    if (!Array.isArray(s)) return { ok: false, code: "unavailable" };
    const from = input.cursor ? Number(input.cursor) : 0;
    const items = s.slice(from, from + Math.min(2, input.limit));
    return { ok: true, data: { items, next: from + 2 < s.length ? String(from + 2) : null }, rev: null };
  };
  const pill = {
    ui: {
      filterBar: (el, o) => { needLabel(o); return handle(el, o); },
      splitPane: (el, o) => { needLabel(o); if (width < (o.stack ?? 0)) el.setAttribute("data-stack", ""); return handle(el, o); },
      timeline: (el, o) => { needLabel(o); for (const e of o.events) assert.ok(e.id && e.at && e.title, "a timeline event has its id, time and words"); el.textContent = o.events.map((e) => `${e.at} ${e.title}`).join("\n"); return handle(el, o); },
    },
    ready: () => { said.ready++; },
    toast: (t) => { if (!fits(t, 200)) return refuse("toast"); said.toasts.push(t); return Promise.resolve(true); },
    discuss: (b) => { said.briefs.push(b); return Promise.resolve(true); },
    open: () => Promise.resolve(true),
    call: (tool, args) => Promise.resolve(tool === "record.rows" ? { tool, read: true, answer: { rows: args.collection === "threads" ? THREADS : OUTCOMES, next_cursor: null } } : null),
    select: (o) => {
      if ((o.title !== undefined && !fits(o.title, 120)) || !Array.isArray(o.options) || o.options.some((x) => !fits(x.id, 200) || !fits(x.label, 200))) return refuse("select");
      said.selects.push(o);
      return Promise.resolve(answer.select);
    },
    // A disabled item can't be chosen: the menu answers nothing for it, as the app's menu does.
    menu: (items) => (items.some((x) => !fits(x.id, 80) || !fits(x.label, 80)) ? refuse("menu") : Promise.resolve(items.some((x) => x.id === answer.menu && !x.disabled) ? answer.menu : null)),
    confirm: (o) => {
      if (!fits(o.title, 120) || (o.body !== undefined && !fits(o.body, 1000)) || (o.confirm !== undefined && !fits(o.confirm, 40))) return refuse("confirm");
      said.confirms.push(o);
      return Promise.resolve(answer.confirm);
    },
    store: {
      get: (k, o) => { said.scopes.push(o && o.scope); return Promise.resolve(store[k] ? { value: store[k] } : null); },
      set: (k, v, o) => { said.scopes.push(o && o.scope); store[k] = v; return Promise.resolve(true); },
    },
    contract: {
      call: (slot, op, input, opts) => {
        if (op === "list") return Promise.resolve(list(slot, input));
        // One write a slot at once (bridge.ts): another while one is under way is told to wait.
        if (busySlots.has(slot)) { said.busy++; return Promise.resolve({ ok: false, code: "rate_limited", retryAfterMs: 5 }); }
        busySlots.add(slot);
        said.writes.push([slot, op, input, opts]);
        return new Promise((r) => setTimeout(() => { busySlots.delete(slot); r(answer.write(slot, op, input, opts)); }, 1));
      },
      subscribe: (slot, fn) => { (subs[slot] = subs[slot] || []).push(fn); return () => {}; },
    },
    export: { csv: (o) => { said.csv.push(o.rows.length); return Promise.resolve(true); } },
    clipboard: { write: () => Promise.resolve(true) },
  };
  const js = html.slice(html.indexOf("<script>") + 8, html.lastIndexOf("</script>"));
  // Its retry timers never hold the test run open.
  const scale = opts.scale ?? 1;
  const timer = (f, ms) => { const t = setTimeout(f, Math.round((ms || 0) * scale)); if (t && t.unref) t.unref(); return t; };
  new Function("document", "pill", "innerWidth", "addEventListener", "setTimeout", "Date", js)(doc, pill, width, () => {}, timer, SampleDate);
  const tick = () => new Promise((r) => setTimeout(r, 5));
  for (let i = 0; i < 4; i++) await tick();
  const text = (sel) => doc.querySelectorAll(sel).map((e) => e.textContent);
  const click = (sel, i = 0) => { const e = doc.querySelectorAll(sel)[i]; assert.ok(e, `no ${sel}[${i}]`); e.click(); };
  const key = (k) => doc.keys.forEach((f) => f(new Ev("keydown", { key: k, target: doc.body })));
  const settle = async () => { for (let i = 0; i < 10; i++) await tick(); };
  const fire = async (slot, kind = "invalidate") => { (subs[slot] || []).forEach((f) => f({ seq: 1, kind })); await settle(); };
  return { doc, said, answer, store, subs, text, click, key, tick, settle, fire };
}

const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 };
const briefFits = (b) => {
  assert.ok(b.title && b.facts.length && b.instruction, "a brief names its subject, facts and ask");
  for (const k of ["title", "subject", "kind", "instruction", "prompt", "context"]) if (b[k] !== undefined) assert.ok(String(b[k]).length > 0 && String(b[k]).length <= DISCUSS_MOST[k], `${k} fits`);
  assert.ok(b.facts.length <= DISCUSS_MOST.facts);
  for (const [l, v] of b.facts) assert.ok(String(l).length <= DISCUSS_MOST.fact && String(v).length <= DISCUSS_MOST.fact && String(v).length > 0, `fact ${l} fits`);
  assert.doesNotMatch(JSON.stringify(b), /\b(thr|out|prj|itm)_[0-9A-Z]{6,}/, "no record id in a brief");
};
/** A storage.table@1 write: the row's id in the input, scalar cells only, a fresh key that is never the id, and its rev. */
const tableWrite = ([, op, input, opts]) => {
  assert.equal(op, "patch");
  assert.ok(input.id, "the row's id in the input");
  const keys = Object.keys(input.cells);
  assert.ok(keys.length && keys.length <= 64);
  for (const k of keys) {
    assert.match(k, /^[a-z][a-z0-9_]{0,31}$/);
    const v = input.cells[k];
    assert.ok(v === null || typeof v === "number" || typeof v === "boolean" || (typeof v === "string" && v.length <= 4096), `cell ${k} is a scalar`);
  }
  assert.match(opts.key, /^w[0-9a-f]{24}$/, "a fresh random key");
  assert.notEqual(opts.key, input.id);
  assert.ok(typeof opts.expectedRev === "string" && opts.expectedRev.length, "its rev, or 0 for a new row");
};

test("publishing_calendar: a launch slipping three days moves 8 stories, keeps the fixed slot and the embargo, flags 2 scheduled posts and 1 new clash, and applies to the plan alone", async () => {
  const v = await mount("publishing_calendar");
  assert.equal(v.said.ready, 1);
  assert.deepEqual(v.text(".pc-kpi"), ["28Stories", "4Undated", "4In clashes", "3Proofs open"]);
  assert.equal(v.text(".u-insp-title")[0], "Launch 4.2 announcement");
  assert.equal(v.doc.querySelectorAll(".pc-day").length, 35, "five weeks of January, Monday first");
  assert.equal(v.doc.querySelectorAll(".u-insp-link").length, 2, "its discussion and outcome, found by title through record.rows");
  v.click(".pc-slip .u-seg > button", 2);
  await v.tick();
  assert.equal(v.text(".pc-slip-out")[0], "8 move1 fixed slot stays2 scheduler dates to review1 new clashPartner embargo lifts · 19 Jan 16:00 · stays");
  assert.match(v.text(".pc-iss")[0], /^Preview19 Jan → 22 JanClashPC-17 Customer story: Rotterdam port/);
  assert.equal(v.doc.querySelectorAll(".pc-chip[data-ghost]").length, 8, "each moving story leaves its old place outlined");
  v.click(".pc-slip-go .u-btn", 0);
  briefFits(v.said.briefs.at(-1));
  assert.equal(v.said.briefs.at(-1).kind, "Plan change");
  v.click(".pc-slip-go .u-btn", 1);
  await v.settle();
  assert.equal(v.said.toasts.at(-1), "Launch 4.2 · 8 stories moved");
  assert.equal(v.text(".pc-slip-a")[0], "Launch 22 Jan · CET");
  assert.equal(v.said.writes.length, 0, "the sample plan is kept here, never written to a slot");
  const kept = v.store.publishing_calendar_v1;
  assert.equal(kept.plan["PC-12"].date, "2027-01-22");
  assert.equal(kept.plan["PC-15"].date, "2027-01-21", "the fixed slot stays");
  assert.match(kept.log["PC-12"][0].at, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}/, "a real ISO time");
  v.doc.querySelector('.pc-chip[data-id="PC-13"]').click();
  await v.tick();
  assert.match(v.text(".pc-iss")[0], /SchedulerStill 19 Jan 16:05/, "the scheduler keeps its own date until someone changes it there");
});

test("publishing_calendar: every sample story's Discuss brief fits the bridge's caps; a phone shows the agenda with its undated tray", async () => {
  const v = await mount("publishing_calendar");
  const ids = JSON.parse(PKGS.publishing_calendar.sampleText).stories.map((s) => s.id);
  for (const id of ids) {
    v.doc.querySelector(`[data-id="${id}"]`).click();
    await v.tick();
    const before = v.said.briefs.length;
    v.key("d");
    assert.equal(v.said.briefs.length, before + 1, `${id} opens a brief`);
    briefFits(v.said.briefs.at(-1));
  }
  const phone = await mount("publishing_calendar", 390);
  assert.equal(phone.doc.querySelectorAll(".pc-day").length, 0);
  assert.equal(phone.doc.querySelectorAll('.u-split-list [role="option"]').length, 28);
  assert.equal(phone.text(".pc-date b").at(-1), "Undated");
});

const PLAN = [
  { id: "row-1", rev: "r-1", cells: { title: "Spring teaser", channel: "Blog", locales: "en fr", date: "2027-03-02", time: "09:00", zone: "UTC", group: "spring", group_title: "Spring launch", offset: -1, stage: "Ready", owner: "R. Okafor", discussion: "Live plan review", proof_item: "w-9" } },
  { id: "row-2", rev: "r-2", cells: { title: "Spring launch post", channel: "Blog", locales: "en", date: "2027-03-03", time: "16:00", group: "spring", group_title: "Spring launch", offset: 0, stage: "Draft", remote_date: "2027-03-03", remote_time: "16:00", remote_state: "Scheduled" } },
  { id: "row-3", rev: "r-3", cells: { title: "Spring recap", channel: "Blog", locales: "en", date: "2027-03-03", time: "18:00", stage: "Draft" } },
  { id: "row-4", rev: "r-4", cells: { kind: "external", title: "Partner keynote", date: "2027-03-03", time: "15:00", source: "Partner agreement", group: "spring" } },
];

test("publishing_calendar: a plan in its slot is read page by page at 100 rows, replaces the sample whole, and joins only the proofs it names", async () => {
  const v = await mount("publishing_calendar", 1440, { plan: PLAN, proofs: [{ id: "w-9", title: "Teaser proof", state: "open" }, { id: "w-1", title: "Unrelated task", state: "open" }] });
  assert.equal(v.said.refused, 0, "never asks for more than 100 rows");
  assert.deepEqual(v.said.lists.filter(([s]) => s === "plan").map(([, i]) => [i.limit, i.cursor ?? null]), [[100, null], [100, "2"]]);
  assert.equal(v.doc.getElementById("pc-src-w").textContent, "Connected plan · 3 stories · UTC");
  assert.deepEqual(v.text(".pc-kpi"), ["3Stories", "0Undated", "2In clashes", "1Proofs open"]);
  assert.equal(v.text(".pc-slip-a")[0], "Launch 3 Mar · UTC", "the group and its anchor come from the plan's own rows");
  assert.equal(v.text(".pc-month")[0], "March 2027");
  const words = v.doc.body.textContent;
  for (const sample of ["Spring release", "PC-", "Launch 4.2", "CET", "Partner embargo"]) assert.ok(!words.includes(sample), `no "${sample}" from the sample`);
  assert.ok(words.includes("Partner keynote"), "outside dates are the plan's own");
  assert.equal(v.text(".u-insp-title")[0], "Spring teaser");
  assert.equal(v.doc.querySelectorAll(".u-insp-link").length, 1, "its discussion, found by the title its rows name");
  assert.match(v.text(".u-insp-sec")[v.text(".u-insp-sec").length - 1], /No changes yet/, "no invented history");
});

test("publishing_calendar: a write names its row with a fresh key and rev, is said only once taken, and a conflict, a lost answer or a refusal reads again", async () => {
  const v = await mount("publishing_calendar", 1440, { plan: PLAN, proofs: [] });
  v.answer.menu = "In review";
  v.click(".u-insp-acts .u-btn", 2);
  await v.settle();
  tableWrite(v.said.writes.at(-1));
  assert.deepEqual([v.said.writes.at(-1)[0], v.said.writes.at(-1)[2].id, v.said.writes.at(-1)[2].cells, v.said.writes.at(-1)[3].expectedRev], ["plan", "row-1", { stage: "In review" }, "r-1"]);
  assert.equal(v.said.toasts.at(-1), "row-1 · In review");
  assert.match(v.doc.body.textContent, /Stage set to In review/);
  const keys = new Set(v.said.writes.map((w) => w[3].key));
  for (const [code, toast] of [["conflict", "Changed elsewhere · reloading"], ["unknown_outcome", "May have saved · reloading"], ["denied", "Not saved · No access"]]) {
    v.answer.write = () => ({ ok: false, code });
    const lists = v.said.lists.length;
    v.answer.menu = "Draft";
    v.click(".u-insp-acts .u-btn", 2);
    await v.settle();
    assert.equal(v.said.toasts.at(-1), toast, code);
    assert.ok(v.said.lists.length > lists, `${code}: the plan is read again`);
    assert.doesNotMatch(v.doc.body.textContent, /Stage set to Draft/, `${code}: nothing logged`);
    keys.add(v.said.writes.at(-1)[3].key);
  }
  assert.equal(keys.size, 4, "every write its own key");
});

test("publishing_calendar: once live, a failed or throttled reload never falls back to the sample", async () => {
  let rows = PLAN;
  const plan = (input) => (rows ? { ok: true, data: { items: rows.slice(Number(input.cursor || 0), Number(input.cursor || 0) + 100), next: null }, rev: null } : { ok: false, code: "unavailable" });
  const v = await mount("publishing_calendar", 1440, { plan, proofs: [] });
  assert.equal(v.doc.getElementById("pc-src-w").textContent, "Connected plan · 3 stories · UTC");
  rows = null;
  await v.fire("plan");
  assert.equal(v.doc.getElementById("pc-src-w").textContent, "Connected plan · 3 stories · UTC");
  assert.ok(!v.doc.body.textContent.includes("Launch 4.2"));
});

test("creative_matrix: 57 files against 57 required still leaves the French square missing; assigning a file and checking a crop update the counts", async () => {
  const v = await mount("creative_matrix");
  assert.deepEqual(v.text(".cm-kpi"), ["57Files", "57Required", "3Missing", "5To recheck"]);
  assert.match(v.text(".cm-attn")[0], /^Master changedCM-AOffline anywhere · r4 → r5 · 5 crops older/);
  assert.equal(v.doc.querySelectorAll("button.cm-slot").length, 60);
  assert.equal(v.doc.querySelector('button.cm-slot[data-key="CM-A|feed|fr"]').getAttribute("data-state"), "missing");
  assert.equal(v.text(".cm-issue-h span")[0], "Required crop missing");
  v.click(".cm-attn-a .u-btn", 1);
  briefFits(v.said.briefs.at(-1));
  v.answer.select = "AS-001";
  v.click(".u-insp-acts .u-btn", 1);
  await v.settle();
  assert.deepEqual(v.text(".cm-kpi"), ["58Files", "57Required", "2Missing", "5To recheck"]);
  assert.equal(v.store.creative_matrix_v1.assigned.length, 1, "kept in the View's store while no source fills its slots");
  assert.equal(v.said.writes.length, 0, "nothing written to a slot no source fills");
  v.doc.querySelector('button.cm-slot[data-key="CM-A|story|en"]').click();
  v.click(".cm-iss-a .u-btn", 0);
  await v.settle();
  assert.deepEqual(v.text(".cm-kpi"), ["58Files", "57Required", "2Missing", "4To recheck"]);
  const phone = await mount("creative_matrix", 390);
  assert.equal(phone.doc.querySelectorAll("table").length, 0);
  assert.equal(phone.doc.querySelectorAll('.u-split-list [role="option"]').length, 20, "a row per concept and placement");
});

test("creative_matrix: every sample slot's Discuss brief fits the bridge's caps", async () => {
  const v = await mount("creative_matrix");
  const keys = v.doc.querySelectorAll("button.cm-slot").map((b) => b.getAttribute("data-key"));
  assert.equal(keys.length, 60);
  for (const k of keys) {
    v.doc.querySelector(`button.cm-slot[data-key="${k}"]`).click();
    const before = v.said.briefs.length;
    v.key("d");
    assert.equal(v.said.briefs.length, before + 1, `${k} opens a brief`);
    briefFits(v.said.briefs.at(-1));
  }
});

const SLOTS = [
  { id: "s-1", rev: "1", cells: { concept: "c1", concept_title: "Winter sale", master: "m3", master_prev: "m2", audience: "Shoppers", headline: "Half off", placement: "sq", placement_title: "Square", ratio: "1:1", size: "1080×1080", locale: "en", required: true, files: "a-1", from: "m2", proof: "Round 1" } },
  { id: "s-2", rev: "1", cells: { concept: "c1", concept_title: "Winter sale", master: "m3", placement: "sq", placement_title: "Square", ratio: "1:1", size: "1080×1080", locale: "nl", required: true, files: "", proof: "Round 1" } },
  { id: "s-3", rev: "1", cells: { concept: "c1", concept_title: "Winter sale", master: "m3", placement: "sq", placement_title: "Square", ratio: "1:1", size: "1080×1080", locale: "de", required: false, files: "" } },
];
const ASSETS = [{ id: "a-1", title: "winter_sq_en.png", mime: "image/png" }, { id: "a-9", title: "someone_elses.png", mime: "image/png" }];

test("creative_matrix: its slots read live make the matrix whole (no sample concepts), shared files count only where a slot names them, and writes are scalar", async () => {
  const v = await mount("creative_matrix", 1440, { slots: SLOTS, assets: ASSETS });
  assert.equal(v.said.refused, 0);
  assert.equal(v.doc.getElementById("cm-src-w").textContent, "Connected · 1 concept · 1 placement");
  assert.deepEqual(v.text(".cm-kpi"), ["1Files", "2Required", "1Missing", "1To recheck"]);
  for (const sample of ["Offline anywhere", "Spring release", "CM-A", "Feed square"]) assert.ok(!v.doc.body.textContent.includes(sample), `no "${sample}" from the sample`);
  assert.equal(v.doc.querySelector('button.cm-slot[data-key="c1|sq|de"]').getAttribute("data-state"), "off");
  v.doc.querySelector('button.cm-slot[data-key="c1|sq|en"]').click();
  v.click(".cm-iss-a .u-btn", 0);
  await v.settle();
  tableWrite(v.said.writes.at(-1));
  assert.deepEqual([v.said.writes.at(-1)[0], v.said.writes.at(-1)[2].id, v.said.writes.at(-1)[2].cells, v.said.writes.at(-1)[3].expectedRev], ["slots", "s-1", { checked: "a-1@m3" }, "1"]);
  assert.deepEqual(v.text(".cm-kpi"), ["1Files", "2Required", "1Missing", "0To recheck"]);
  v.doc.querySelector('button.cm-slot[data-key="c1|sq|de"]').click();
  v.answer.menu = "on";
  v.click(".u-insp-acts .u-btn", 2);
  await v.settle();
  tableWrite(v.said.writes.at(-1));
  assert.deepEqual([v.said.writes.at(-1)[2].id, v.said.writes.at(-1)[2].cells, v.said.writes.at(-1)[3].expectedRev], ["s-3", { required: true }, "1"]);
  v.answer.write = () => ({ ok: false, code: "unknown_outcome" });
  v.doc.querySelector('button.cm-slot[data-key="c1|sq|nl"]').click();
  v.answer.menu = "off";
  v.click(".u-insp-acts .u-btn", 2);
  await v.settle();
  assert.equal(v.said.toasts.at(-1), "May have saved · reloading");
  assert.doesNotMatch(v.doc.body.textContent, /Marked not required/);
});

test("search_map: competing pages lead, gaps compare like for like, pasted rows land and a page is chosen, never redirected", async () => {
  const v = await mount("search_map");
  assert.deepEqual(v.text(".sm-kpi"), ["10Intent groups", "5Competing", "1Unmapped", "3Falling"]);
  assert.equal(v.doc.getElementById("sm-src-w").textContent, "Notes site · Search export · Nov 2026 · 7,420 clicks");
  assert.deepEqual(v.text(".sm-row .sm-rt").slice(0, 2), ["Markdown notes", "Switch from another app"]);
  assert.equal(v.text(".sm-urls")[0], "/switch1,80072%/blog/evernote-alternatives70028%");
  assert.match(v.text(".sm-call-h")[0], /Investigate · no redirect/);
  v.doc.querySelector('[data-id="SM-03"]').click();
  await v.tick();
  assert.match(v.text(".sm-q")[0], /tarif notes équipe40——/, "a query unseen last month compares as a gap, not a zero");
  assert.equal(v.text(".u-insp-sec-h")[0], "Queries1 of 2 compared");
  v.click(".sm-src .u-seg > button", 1);
  await v.tick();
  assert.deepEqual(v.text(".sm-kpi"), ["10Intent groups", "5Competing", "1Unmapped", "0Falling"]);
  v.click(".sm-opts .u-btn", 0);
  v.doc.querySelector(".sm-paste textarea").value = "markdown notes app\ten\t2026-11\t/features/editor\t15\nneue abfrage,de,2026-11,/de/neu,12\nnot a row";
  v.click(".sm-paste-a .u-btn", 0);
  await v.settle();
  assert.equal(v.said.toasts.at(-1), "2 rows added · 1 skipped (line 3: needs query, locale, period, page, clicks)");
  assert.deepEqual(v.text(".sm-kpi"), ["11Intent groups", "5Competing", "2Unmapped", "0Falling"]);
  v.answer.select = "p0";
  v.doc.querySelector('[data-id="SM-07"]').click();
  await v.tick();
  v.click(".sm-call-a .u-btn", 0);
  await v.settle();
  assert.equal(v.text(".sm-page")[0], "/features/editor");
  assert.equal(v.said.writes.length, 0, "the sample is kept here, never written to a slot");
  assert.doesNotMatch(PKGS.search_map.html, /redirect\(|location\./, "nothing redirects");
  v.click(".sm-opts .u-seg > button", 1);
  await v.tick();
  assert.equal(v.text(".sm-row .sm-rt")[0], "/switch");
});

test("search_map: every sample group's Discuss brief fits the bridge's caps", async () => {
  const v = await mount("search_map");
  for (const g of JSON.parse(PKGS.search_map.sampleText).groups) {
    v.doc.querySelector(`[data-id="${g.id}"]`).click();
    await v.tick();
    const before = v.said.briefs.length;
    v.key("d");
    assert.equal(v.said.briefs.length, before + 1, `${g.id} opens a brief`);
    briefFits(v.said.briefs.at(-1));
  }
});

const OBS = [
  { id: "o-1", rev: "1", cells: { query: "crm for agencies", locale: "en", period: "2026-12", page: "/agencies", clicks: 120, intent: "Agencies", group: "agencies", intended: "/agencies" } },
  { id: "o-2", rev: "1", cells: { query: "crm for agencies", locale: "en", period: "2026-12", page: "/blog/agency-crm", clicks: 40, intent: "Agencies", group: "agencies", intended: "/agencies" } },
  { id: "o-3", rev: "2", cells: { query: "crm for agencies", locale: "en", period: "2026-11", page: "/agencies", clicks: 200, intent: "Agencies", group: "agencies", intended: "/agencies" } },
];

test("search_map: observations read live are grouped by intent; pages count the current period only; Set page writes each row in turn and pasted rows are named by what they are", async () => {
  const v = await mount("search_map", 1440, { observations: OBS });
  assert.equal(v.said.refused, 0);
  assert.deepEqual(v.said.lists.map(([, i]) => i.cursor ?? null), [null, "2"]);
  assert.equal(v.doc.getElementById("sm-src-w").textContent, "Connected source · Dec 2026 · 160 clicks");
  assert.deepEqual(v.text(".sm-kpi"), ["1Intent groups", "1Competing", "0Unmapped", "1Falling"]);
  for (const sample of ["Notes site", "Nov 2025", "Switch from another app", "SM-0", "Search export"]) assert.ok(!v.doc.body.textContent.includes(sample), `no "${sample}" from the sample`);
  assert.equal(v.text(".sm-urls")[0], "/agencies12075%/blog/agency-crm4025%", "P1-3: December's clicks only, shares of December");
  assert.match(v.doc.body.textContent, /SourceConnected source/, "P2-5: live provenance");
  assert.equal(v.doc.querySelectorAll(".u-insp-acts .u-btn").length, 1, "Set page is offered once: in the callout, not the header");
  v.answer.select = "p1";
  v.click(".sm-call-a .u-btn", 1);
  await v.settle();
  const opts = v.said.selects.at(-1).options;
  assert.deepEqual(opts.map((o) => o.id), ["p0", "p1", "none"], "P1-2: no empty option id");
  const set = v.said.writes.slice(-3);
  set.forEach(tableWrite);
  assert.deepEqual(set.map((w) => [w[2].id, w[2].cells.intended, w[3].expectedRev]), [["o-1", "/blog/agency-crm", "1"], ["o-2", "/blog/agency-crm", "1"], ["o-3", "/blog/agency-crm", "2"]]);
  assert.equal(v.said.busy, 0, "P1-1: one write at a time");
  assert.equal(v.text(".sm-page")[0], "/blog/agency-crm");
  v.answer.select = "none";
  v.click(".sm-call-a .u-btn", 1);
  await v.settle();
  assert.deepEqual(v.said.writes.slice(-3).map((w) => w[2].cells.intended), [null, null, null], "No intended page");
  v.click(".sm-opts .u-btn", 0);
  v.doc.querySelector(".sm-paste textarea").value = "crm for agencies\ten\t2026-12\t/agencies\t5\nCRM pour agences,fr-CA,2026-12,/fr/agences,3";
  v.click(".sm-paste-a .u-btn", 0);
  await v.settle();
  const made = v.said.writes.slice(-2);
  made.forEach(tableWrite);
  assert.ok(made.every((w) => w[3].expectedRev === "0" && /^obs-[0-9a-f]{16}$/.test(w[2].id)), "new rows named by what they are");
  assert.equal(made[1][2].cells.locale, "fr-ca", "a regional locale is read");
  v.click(".sm-opts .u-btn", 0);
  v.doc.querySelector(".sm-paste textarea").value = "crm for agencies\ten\t2026-12\thttps://example.test/agencies\t5";
  v.click(".sm-paste-a .u-btn", 0);
  await v.settle();
  assert.equal(v.said.writes.at(-1)[2].id, made[0][2].id, "the same row pasted again (whole address or path) lands on the same id");
  v.answer.write = () => ({ ok: false, code: "conflict" });
  v.answer.select = "p1";
  v.click(".sm-call-a .u-btn", 1);
  await v.settle();
  assert.equal(v.said.toasts.at(-1), "Changed elsewhere · reloading");
  assert.equal(v.text(".sm-page")[0], "/agencies", "after a conflict it shows what the source holds");
  assert.doesNotMatch(v.doc.body.textContent, /Intended page set to \/blog\/agency-crm[\s\S]*Intended page set to \/blog/, "a refused write is never logged");
  assert.deepEqual(v.said.bad, [], "every call within the bridge's caps");
});

/* ---- Step 4 regressions (Review 1 #46424, Step 3 #46442) ---- */

const TWO = [
  { id: "a-1", rev: "1", cells: { title: "Spring teaser", channel: "Blog", locales: "en", date: "2027-03-01", time: "09:00", group: "spring", group_title: "Spring launch", offset: -2, stage: "Ready" } },
  { id: "a-2", rev: "1", cells: { title: "Spring launch", channel: "Blog", locales: "en", date: "2027-03-03", time: "10:00", group: "spring", group_title: "Spring launch", offset: 0, stage: "Ready" } },
  { id: "a-3", rev: "1", cells: { title: "Spring recap", channel: "X", locales: "en", date: "2027-03-05", time: "11:00", group: "spring", group_title: "Spring launch", offset: 2, stage: "Draft" } },
  { id: "b-1", rev: "1", cells: { title: "Summer teaser", channel: "Blog", locales: "de", date: "2027-03-10", time: "09:00", group: "summer", group_title: "Summer launch", offset: -1, stage: "Ready" } },
  { id: "b-2", rev: "1", cells: { title: "Summer launch", channel: "Blog", locales: "de", date: "2027-03-11", time: "10:00", group: "summer", group_title: "Summer launch", offset: 0, stage: "Draft" } },
];

test("P1-1/P1-5 publishing_calendar: a slip moves one chosen launch, writing its stories one at a time; a refusal part-way says how many landed", async () => {
  const v = await mount("publishing_calendar", 1440, { plan: TWO });
  assert.equal(v.text(".pc-slip-pick")[0], "Spring launch ▾", "two launches: a picker");
  v.click(".pc-slip .u-seg > button", 1);
  await v.tick();
  assert.equal(v.text(".pc-slip-out")[0].slice(0, 6), "3 move");
  v.click(".pc-slip-go .u-btn", 1);
  await v.settle();
  assert.match(v.said.confirms.at(-1).body, /^3 stories move/);
  assert.deepEqual(v.said.writes.map((w) => w[2].id), ["a-1", "a-2", "a-3"], "only the chosen launch, in turn");
  v.said.writes.forEach(tableWrite);
  assert.equal(v.said.busy, 0, "never two writes at once");
  assert.equal(v.said.toasts.at(-1), "Spring launch · 3 stories moved");
  v.answer.select = "g1";
  v.click(".pc-slip-pick");
  await v.settle();
  assert.equal(v.text(".pc-slip-pick")[0], "Summer launch ▾");
  v.click(".pc-slip .u-seg > button", 1);
  await v.tick();
  let n = 0;
  v.answer.write = () => (++n === 2 ? { ok: false, code: "denied" } : { ok: true, rev: "r" });
  const before = v.said.writes.length;
  v.click(".pc-slip-go .u-btn", 1);
  await v.settle();
  assert.deepEqual(v.said.writes.slice(before).map((w) => w[2].id), ["b-1", "b-2"], "stops at the refusal");
  assert.equal(v.said.toasts.at(-1), "1 of 2 saved · No access");
  assert.deepEqual(v.said.bad, []);
});

test("P1-4 publishing_calendar: a malformed date is read as undated and said so; the month stays a real month and the grid ends", async () => {
  const rows = PLAN.concat([{ id: "row-9", rev: "1", cells: { title: "Bad date", channel: "Blog", locales: "en", date: "01/19/2027", stage: "Draft" } }]);
  const v = await mount("publishing_calendar", 1440, { plan: rows, proofs: [] });
  assert.equal(v.text(".pc-month")[0], "March 2027");
  assert.ok(v.doc.querySelectorAll(".pc-day").length <= 42);
  assert.match(v.text(".pc-tray")[0], /Bad dateBlogEN.*Date not read/);
  v.doc.querySelector('[data-id="row-9"]').click();
  await v.tick();
  assert.match(v.text(".pc-iss")[0], /DateNot read · 01\/19\/2027/);
  for (let i = 0; i < 40; i++) v.key("j");
  assert.match(v.text(".pc-month")[0], /^[A-Z][a-z]+ \d{4}$/);
});

test("P2-1 publishing_calendar: an unavailable first read is tried again with backoff; a failed proof read keeps the last good proofs", async () => {
  let plans = 0, proofs = 0;
  const plan = (input) => (++plans === 1 ? { ok: false, code: "unavailable" } : { ok: true, data: { items: PLAN.slice(Number(input.cursor || 0), Number(input.cursor || 0) + 100), next: null }, rev: null });
  const proof = () => (++proofs === 1 ? { ok: true, data: { items: [{ id: "w-9", title: "Teaser proof", state: "open" }], next: null } } : { ok: false, code: "unavailable" });
  const v = await mount("publishing_calendar", 1440, { plan, proofs: proof });
  assert.match(v.doc.getElementById("pc-src-w").textContent, /^Spring release/, "still the sample after one refusal");
  await new Promise((r) => setTimeout(r, 650));
  await v.settle();
  assert.equal(v.doc.getElementById("pc-src-w").textContent, "Connected plan · 3 stories · UTC", "tried again and went live");
  assert.equal(v.text(".pc-kpi")[3], "1Proofs open");
  await v.fire("plan");
  assert.equal(v.text(".pc-kpi")[3], "1Proofs open", "the last good proofs are kept");
});

test("P2-3/P2-4 publishing_calendar: a group without offsets never throws or reads 'day null'; a proof without a state is not a fact", async () => {
  const rows = [
    { id: "g-1", rev: "1", cells: { title: "Loose post", channel: "Blog", locales: "en", date: "2027-04-02", time: "09:00", group: "loose", group_title: "Loose group", stage: "Draft" } },
    { id: "g-2", rev: "1", cells: { title: "Other post", channel: "X", locales: "en", date: "2027-04-03", time: "10:00", group: "loose", group_title: "Loose group", stage: "Draft", proof_rev: "r2" } },
  ];
  const v = await mount("publishing_calendar", 1440, { plan: rows });
  assert.ok(!v.doc.body.textContent.includes("null"));
  assert.match(v.doc.body.textContent, /GroupLoose group/);
  assert.equal(v.text(".pc-kpi")[3], "0Proofs open", "no proof state, not counted as open");
  assert.match(v.doc.body.textContent, /Proof—/, "and not shown as approved");
  v.doc.getElementById("pc-csv").click();
  assert.equal(v.said.csv.at(-1), 3);
  v.click(".u-insp-acts .u-btn", 1);
  await v.tick();
  v.doc.querySelector(".pc-move input").value = "2027-04-09";
  v.click(".pc-move-a .u-btn", 0);
  await v.settle();
  assert.deepEqual(v.said.writes.at(-1)[2].cells, { date: "2027-04-09", time: "09:00" }, "moves the one story: no offsets to keep");
});

test("P2-2/P2-4 creative_matrix: a check holds only for the master it was made against; a crop with no origin is not current", async () => {
  const slots = [
    { id: "s-1", rev: "1", cells: { concept: "c1", concept_title: "Winter sale", master: "m4", master_prev: "m3", placement: "sq", placement_title: "Square", ratio: "1:1", locale: "en", required: true, files: "a-1", from: "m2", checked: "a-1@m3" } },
    { id: "s-2", rev: "1", cells: { concept: "c1", concept_title: "Winter sale", master: "m4", placement: "sq", placement_title: "Square", ratio: "1:1", locale: "fr", required: true, files: "a-2" } },
  ];
  const v = await mount("creative_matrix", 1440, { slots, assets: ASSETS });
  assert.equal(v.doc.querySelector('button.cm-slot[data-key="c1|sq|en"]').getAttribute("data-state"), "recheck", "checked against m3, master is m4");
  assert.equal(v.doc.querySelector('button.cm-slot[data-key="c1|sq|fr"]').getAttribute("data-state"), "untracked");
  assert.deepEqual(v.text(".cm-kpi"), ["2Files", "2Required", "0Missing", "1To recheck"]);
  assert.equal(v.doc.querySelector('.cm-kpi[data-kpi="none"]') !== null, true, "no fault colour on a zero");
  v.doc.querySelector('button.cm-slot[data-key="c1|sq|en"]').click();
  v.click(".cm-iss-a .u-btn", 0);
  await v.settle();
  assert.deepEqual(v.said.writes.at(-1)[2].cells, { checked: "a-1@m4" }, "the new check names the new master");
});

test("P2-3/P2-7 creative_matrix: no 'null' for a first master; Assign offers the project's files", async () => {
  const v = await mount("creative_matrix", 1440, { slots: SLOTS.map((r) => (r.id === "s-1" ? { ...r, cells: { ...r.cells, master_prev: undefined } } : r)), assets: ASSETS });
  assert.ok(!v.doc.body.textContent.includes("null"));
  v.doc.querySelector('button.cm-slot[data-key="c1|sq|nl"]').click();
  v.answer.select = "a-9";
  v.click(".u-insp-acts .u-btn", 1);
  await v.settle();
  assert.ok(v.said.selects.at(-1).options.some((o) => o.id === "a-9" && /Project file/.test(o.label)), "a project file is offered");
  const w = v.said.writes.at(-1);
  tableWrite(w);
  assert.deepEqual([w[2].id, w[2].cells], ["s-2", { files: "a-9", untracked: "a-9" }], "the row's own origin is left alone (Minor 9)");
  assert.match(v.doc.body.textContent, /Not tracked/, "its origin is not known");
  assert.deepEqual(v.said.bad, []);
});

test("Minors: words in toasts, member-scoped sample edits, the paste box at the kit's size, rings only for the keyboard, pills for controls", async () => {
  for (const slug of SLUGS) {
    const html = PKGS[slug].html;
    assert.doesNotMatch(html, /toast\("[^"]*(rate_limited|unknown_outcome|denied)/, `${slug}: no raw codes in toasts`);
    assert.doesNotMatch(html, /Promise\.all\(writes|Promise\.all\(changes/, `${slug}: no batch of writes at once`);
    assert.match(html, /\{ scope: "member" \}/, `${slug}: sample edits are the member's`);
  }
  assert.doesNotMatch(PKGS.search_map.html, /\.sm-paste textarea \{[^}]*\d+px\/\d+px/, "P2-6: the paste box keeps the kit's type on a phone");
  assert.doesNotMatch(PKGS.creative_matrix.html, /\.cm-slot\[aria-pressed="true"\] \{[^}]*outline/, "selection is a tone step");
  assert.match(PKGS.publishing_calendar.html, /\.pc-chip \{[^}]*border-radius: var\(--u-r-pill\)[^}]*white-space: nowrap/, "calendar events are one-line pills");
  const v = await mount("search_map");
  const heads = v.text(".sm-head span span");
  assert.equal(heads[1], "vs Oct");
  v.click(".sm-src .u-seg > button", 1);
  await v.tick();
  assert.equal(v.text(".sm-head span span")[1], "vs Nov ’25", "the year where the month repeats");
  assert.equal(v.doc.querySelectorAll(".sm-src .u-seg > button").length, 2, "the two comparisons that mean something");
  v.doc.querySelector('[data-id="SM-05"]').click();
  await v.tick();
  v.key("d");
  assert.match(v.said.briefs.at(-1).instruction, /investigate why \/blog\/evernote-alternatives also/, "competitors leave the intended page out");
});

/* ---- Step 4b regressions (Review 2 #47150) ---- */

test("P2-A creative_matrix: a project file of unknown origin can be marked current, from the State menu and the side panel", async () => {
  const v = await mount("creative_matrix", 1440, { slots: SLOTS, assets: ASSETS });
  v.doc.querySelector('button.cm-slot[data-key="c1|sq|nl"]').click();
  v.answer.select = "a-9";
  v.click(".u-insp-acts .u-btn", 1);
  await v.settle();
  assert.equal(v.doc.querySelector('button.cm-slot[data-key="c1|sq|nl"]').getAttribute("data-state"), "untracked");
  assert.equal(v.text(".cm-issue-h span")[0], "Origin not tracked");
  assert.deepEqual(v.text(".cm-iss-a .u-btn"), ["Mark current"]);
  v.answer.menu = "current";
  v.click(".u-insp-acts .u-btn", 2);
  await v.settle();
  const w = v.said.writes.at(-1);
  tableWrite(w);
  assert.deepEqual([w[2].id, w[2].cells], ["s-2", { checked: "a-9@m3" }]);
  assert.equal(v.doc.querySelector('button.cm-slot[data-key="c1|sq|nl"]').getAttribute("data-state"), "current");
});

test("P2-B all three: a read that times out and answers late never overwrites a newer read (newest wins)", async () => {
  const late = (rows, ms) => new Promise((r) => setTimeout(() => r({ ok: true, data: { items: rows, next: null }, rev: null }), ms));
  const cases = [
    ["publishing_calendar", "plan", (t) => [{ id: "r-1", rev: t, cells: { title: t === "1" ? "Old title" : "New title", channel: "Blog", locales: "en", date: "2027-03-02", time: "09:00", stage: "Ready" } }], null],
    ["creative_matrix", "slots", (t) => [{ id: "s-1", rev: t, cells: { concept: "c1", concept_title: t === "1" ? "Old title" : "New title", master: "m1", placement: "sq", locale: "en", required: true } }], null],
    ["search_map", "observations", (t) => [{ id: "o-1", rev: t, cells: { query: "q", locale: "en", period: "2026-12", page: "/a", clicks: 1, intent: t === "1" ? "Old title" : "New title", group: "g" } }], null],
  ];
  for (const [slug, slot, rows] of cases) {
    let n = 0;
    // Read 1 answers after 400 ms, past the View's timeout (15 s scaled to 150 ms); its retry answers at once.
    const source = { [slot]: () => (++n === 1 ? late(rows("1"), 400) : { ok: true, data: { items: rows("2"), next: null }, rev: null }) };
    const v = await mount(slug, 1440, source, { scale: 0.01 });
    await new Promise((r) => setTimeout(r, 700));
    await v.settle();
    assert.ok(n >= 2, `${slug}: retried after the timeout`);
    assert.ok(v.doc.body.textContent.includes("New title"), `${slug}: the newer read is shown`);
    assert.ok(!v.doc.body.textContent.includes("Old title"), `${slug}: the late read is dropped`);
  }
});

test("Step 4b minors: real days only, any non-approved proof is open, picker ids by position, encoded masters, selection on untracked, Keep read back, one Set page on a phone, repeated paste rows collapse", async () => {
  // M4 / M5
  const rows = [
    { id: "m-1", rev: "1", cells: { title: "Impossible day", channel: "Blog", locales: "en", date: "2027-02-30", stage: "Draft", proof_rev: "r1", proof_state: "In review" } },
    { id: "m-2", rev: "1", cells: { title: "Real day", channel: "Blog", locales: "en", date: "2027-02-27", stage: "Draft", proof_rev: "r1", proof_state: "approved" } },
  ];
  const c = await mount("publishing_calendar", 1440, { plan: rows });
  assert.match(c.text(".pc-tray")[0], /Impossible day.*Date not read/);
  assert.equal(c.text(".pc-kpi")[3], "1Proofs open", "In review counts as open; approved (any case) does not");
  assert.doesNotMatch(PKGS.publishing_calendar.html, /hashId/, "M10");
  // M8: a master with a space still matches its check
  const slots = [{ id: "s-1", rev: "1", cells: { concept: "c1", master: "v2 final", placement: "sq", locale: "en", required: true, files: "a-1", from: "v1", checked: "a-1@v2%20final" } }];
  const m = await mount("creative_matrix", 1440, { slots, assets: ASSETS });
  assert.equal(m.doc.querySelector('button.cm-slot[data-key="c1|sq|en"]').getAttribute("data-state"), "current");
  // M7
  const css = PKGS.creative_matrix.html;
  assert.ok(css.indexOf('.cm-slot[data-state="untracked"] {') < css.indexOf('.cm-slot[aria-pressed="true"] {'), "selection wins over untracked");
  // M3: Keep read back
  const kept = OBS.map((r) => ({ ...r, cells: { ...r.cells, kept: true } }));
  const s = await mount("search_map", 1440, { observations: kept });
  assert.match(s.text(".sm-call-a")[0], /^Kept · investigating/);
  // M1: the phone foot leaves Set page to the callout
  const p = await mount("search_map", 390);
  p.doc.querySelector('[data-id="SM-05"]').click();
  await p.tick();
  assert.deepEqual(p.text(".sm-pfoot .u-btn"), ["Discuss"]);
  // M2: the same observation twice in one paste is one write
  const v = await mount("search_map", 1440, { observations: OBS });
  v.click(".sm-opts .u-btn", 0);
  v.doc.querySelector(".sm-paste textarea").value = "crm for agencies\ten\t2026-12\t/agencies\t5\ncrm for agencies\ten\t2026-12\t/agencies\t7";
  const before = v.said.writes.length;
  v.click(".sm-paste-a .u-btn", 0);
  await v.settle();
  assert.equal(v.said.writes.length - before, 1);
  assert.equal(v.said.writes.at(-1)[2].cells.clicks, 7, "the last one wins");
  assert.ok(!v.said.toasts.some((t) => /Changed elsewhere/.test(t)));
});

/* ---- Craft polish (ask_01MADJ846Y9DZ05FVBJ1D3JMN2): what the three Views say, and how loudly ---- */

test("Polish all three: a Discuss brief hides nothing: no `context`, and what it carried is read in its facts or instruction", async () => {
  for (const slug of SLUGS) assert.doesNotMatch(PKGS[slug].html, /\bcontext:|brief\.context/, `${slug}: no context`);
  const sm = await mount("search_map");
  sm.key("d");
  const map = sm.said.briefs.at(-1);
  briefFits(map);
  assert.deepEqual(map.facts.find(([k]) => k === "evernote alternative"), ["evernote alternative", "Nov 2026 1,980 · Oct 2026 2,210 · −10%"], "each query with both its periods");
  assert.ok(map.facts.some(([k]) => k === "import evernote notes"));
  const cm = await mount("creative_matrix");
  cm.click(".cm-attn-a .u-btn", 1);
  const master = cm.said.briefs.at(-1);
  briefFits(master);
  assert.equal(master.facts.filter(([, v]) => /\(from r4\)$/.test(v)).length, 5, "each older crop by its slot and file");
  const pc = await mount("publishing_calendar");
  pc.click(".pc-slip .u-seg > button", 2);
  await pc.tick();
  pc.click(".pc-slip-go .u-btn", 0);
  const slip = pc.said.briefs.at(-1);
  briefFits(slip);
  assert.equal((slip.instruction.split("Moves: ")[1].match(/PC-\d+ \d+ Jan → \d+ Jan/g) ?? []).length, 8, "all eight moves, by story");
});

test("Polish search_map: ordinary changes stay in ink and grey; the fault colour waits for a quarter lost or no intended page; a row says what lands elsewhere", async () => {
  const v = await mount("search_map");
  const dirs = v.doc.querySelectorAll(".sm-row .sm-d").map((e) => [e.textContent, e.getAttribute("data-dir")]);
  assert.deepEqual(dirs.filter(([, d]) => d === "down").map(([t]) => t).sort(), ["−11%", "−7%", "−8%"], "the three the Falling count names");
  assert.equal(dirs.filter(([, d]) => d === "drop").length, 0, "nothing in the sample fell by a quarter");
  assert.equal(dirs.find(([t]) => t === "−4%")[1], "level");
  const rule = (sel) => new RegExp(`${sel.replace(/[.[\]"=]/g, "\\$&")} \\{[^}]*--u-fault`);
  assert.match(PKGS.search_map.html, rule('.sm-d[data-dir="drop"]'));
  assert.doesNotMatch(PKGS.search_map.html, rule('.sm-d[data-dir="down"]'));
  assert.equal(v.text('.sm-row[data-id="SM-05"] .sm-tok b')[0], "28%");
  assert.equal(v.text('.sm-row[data-id="SM-02"] .sm-tok b')[0], "0%", "a real zero reads as one");
  assert.equal(v.text('.sm-row[data-id="SM-07"] .sm-tok')[0], "Unmapped");
  const now = [["q", "2026-12", 60], ["q", "2026-11", 100]].map(([query, period, clicks], i) => ({ id: `d-${i}`, rev: "1", cells: { query, locale: "en", period, page: "/a", clicks, intent: "A", group: "a", intended: "/a" } }));
  const live = await mount("search_map", 1440, { observations: now });
  await live.settle();
  assert.equal(live.doc.querySelector(".sm-row .sm-d").getAttribute("data-dir"), "drop", "−40% is one");
});

test("Polish publishing_calendar: the launch stands on its day and a previewed slip moves it; only a clash or ended rights take the fault colour", async () => {
  const v = await mount("publishing_calendar");
  const at = (day) => v.doc.querySelectorAll(`.pc-day[data-day="${day}"] .pc-anchor`).map((e) => [e.textContent, e.hasAttribute("data-ghost")]);
  assert.deepEqual(at("2027-01-19"), [["Launch", false]]);
  v.click(".pc-slip .u-seg > button", 2);
  await v.tick();
  assert.deepEqual(at("2027-01-19"), [["Launch", true]], "its old day, struck");
  assert.deepEqual(at("2027-01-22"), [["Launch", false]]);
  assert.deepEqual(v.doc.querySelectorAll(".pc-slip-out [data-warn]").map((e) => e.textContent), ["1 new clash"], "a scheduler date to review is not a fault");
  assert.deepEqual(v.doc.querySelectorAll(".pc-iss dt[data-fault]").map((e) => e.textContent), ["Clash"]);
});

test("Polish creative_matrix: each concept counts what is current in a column of its own, short ones marked; one Discuss in the inspector", async () => {
  const v = await mount("creative_matrix");
  const cells = v.doc.querySelectorAll("td.cm-cn");
  assert.equal(cells.length, 5);
  for (const c of cells) { const [have, need] = c.textContent.split("/").map(Number); assert.equal(c.hasAttribute("data-short"), have < need, c.textContent); }
  assert.equal(cells.reduce((n, c) => n + Number(c.textContent.split("/")[1]), 0), 57, "the parts add up to Required");
  assert.equal(cells.reduce((n, c) => n + Number(c.textContent.split("/")[0]), 0), 57 - 3 - 5, "and to what is neither missing nor older");
  v.doc.querySelector('button.cm-slot[data-key="CM-A|story|en"]').click();
  assert.deepEqual(v.text(".cm-iss-a .u-btn"), ["Mark current"]);
  assert.equal(v.doc.querySelectorAll(".u-insp-head .u-btn.pri").length, 1);
});

test("Polish all three: focus is a tone step (the kit draws no ring), figures are tabular, no edge is thicker than a hairline, search is a borderless pill", () => {
  for (const slug of SLUGS) {
    const css = PKGS[slug].html.slice(PKGS[slug].html.indexOf("<style>"), PKGS[slug].html.indexOf("</style>"));
    assert.doesNotMatch(css, /outline: \d/, `${slug}: an outline here never shows, so none is asked for`);
    assert.match(css, /:focus-visible[^{]*\{[^}]*background:/, `${slug}: focus shows`);
    assert.match(css, /\.u-page\.(sm|pc|cm), \.u-page\.\1 \* \{ font-variant-numeric: tabular-nums; \}/, `${slug}: tabular figures survive every \`font\` shorthand`);
    assert.doesNotMatch(css, /border-inline-start: [2-9]px/, `${slug}: no accent edges`);
    assert.match(css, /\.u-filterbar-q > \.u-input \{[^}]*border-color: transparent;[^}]*border-radius: var\(--u-r-pill\);[^}]*background: var\(--u-panel\)/, `${slug}: search`);
  }
  // Header and rows share one set of columns in px: `ch` differs with the type size, and digits then never line up.
  assert.match(PKGS.search_map.html, /\.sm-rc, \.sm-head > span:last-child \{[^}]*grid-template-columns: 52px 58px 88px/);
});

test("Polish: a narrow day gives its line to the title; thumbnails say the whole headline and their state in words; no empty crop under a missing one", async () => {
  assert.match(PKGS.publishing_calendar.html, /@container \(max-width: 149px\) \{\s*\.pc-chip \{[^}]*\}\s*\.pc-chip > \.pc-ct, \.pc-ext > \.pc-ct \{ display: none; \}/);
  const pc = await mount("publishing_calendar");
  assert.match(pc.doc.querySelector('.pc-chip[data-id="PC-16"]').title, /^10:00 Deep dive: offline sync · Blog · Clash$/, "the time, the whole title and the clash are said on the chip");
  assert.match(pc.doc.querySelector('.pc-chip[data-id="PC-16"]').getAttribute("aria-label"), /10:00.* · clash$/);
  const v = await mount("creative_matrix");
  const labs = () => v.text(".cm-insp .u-insp-lab");
  assert.ok(!labs().includes("Crop"), "CM-A square FR is missing: no crop drawn");
  assert.deepEqual(v.text(".cm-key span").filter((t) => t !== "EN"), ["ENCurrent", "ENRecheck", "ENMissing", "ENNot required", "ENNot required, file kept"], "every mark on the matrix, and no other");
  v.click(".cm-opts .u-seg > button", 5); // Thumbnails, after All · EN · FR · DE and Gaps
  await v.tick();
  assert.ok(v.doc.getElementById("cm-key").hasAttribute("hidden"));
  assert.equal(v.text(".cm-frame i")[0], "Work where the signal ends");
  assert.ok(v.text(".cm-tcap").includes("EN r4Recheck"));
  v.doc.querySelector('.cm-thumb[data-key="CM-A|story|en"]').click();
  assert.ok(labs().includes("Crop"));
});
