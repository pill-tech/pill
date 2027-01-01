// The Legal & Compliance stock Views (wiki `niches/views-pass3-group-c`, `niches/legal`; `itm_01MACW1362F9FRHPGA8EPBFJX2`):
// Review Grid, Contract Register and Redline Decisions, each a package under pill/crates/hub/stock_views/legal/<slug>/
// (manifest.json, index.html, sample.json). Each manifest holds to the closed Step 0 schema, each bundle passes the
// publish lint and reads its slots through `pill.contract.call`, falling back to the sample it carries inline (the
// same JSON as its sample.json), and each sample is valid rows of the contracts its manifest names and adds up.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { SAMPLE_NOW, runBundle } from "./stock-view-harness.mjs";
import { load } from "./ts.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES, KIT_ICON_NAMES } = await load("sidebar-pages/icons");

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/stock_views/legal");
const VIEWS = {
  review_grid: { title: "Review Grid", slots: [["answers", "storage.table@1"], ["tasks", "work.items@1"]] },
  contract_register: { title: "Contract Register", slots: [["register", "storage.table@1"]] },
  redline_decisions: { title: "Redline Decisions", slots: [["clauses", "storage.table@1"], ["tasks", "work.items@1"]] },
};
/** The frozen F2 majors (`proto::view_contracts::STARTER_CONTRACTS`). */
const CATALOG = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
const SLOT = /^[a-z][a-z0-9_]{0,31}$/;
/** Each View's own row kinds: each View's storage.table@1 is its own (#45811-1); kinds partition one slot (Contract Register's agreements and obligations). */
const KINDS = { review_grid: ["legal_review_answer"], contract_register: ["legal_agreement", "legal_obligation"], redline_decisions: ["legal_redline_clause"] };
const WORK_STATES = ["open", "in_progress", "blocked", "done"];

const read = (slug, file) => readFileSync(join(ROOT, slug, file), "utf8");
const pkg = (slug) => ({ manifest: JSON.parse(read(slug, "manifest.json")), html: read(slug, "index.html"), sample: JSON.parse(read(slug, "sample.json")) });
const inline = (html) => {
  const m = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html);
  assert.ok(m, "the bundle carries its sample between /*sample:begin*/ and /*sample:end*/");
  return JSON.parse(m[1]);
};
const cellsOf = (sample, slot) => sample.slots[slot].items.map((r) => ({ id: r.id, ...r.cells }));
/** What a View adds to the shared sheet and script, which have a test of their own (stock-views-kit3-shared.test.mjs). */
const ownOf = (html) => html.replace(/\/\*sheet:begin\*\/[\s\S]*\/\*sheet:end\*\//, "").replace(/\/\*parts:begin\*\/[\s\S]*\/\*parts:end\*\//, "");
const DAY = 86_400_000;
const utc = (iso) => Date.parse(`${iso}T00:00:00Z`);

test("legal: exactly the three packages, each manifest, bundle and sample alone", () => {
  assert.deepEqual(readdirSync(ROOT).sort(), Object.keys(VIEWS).sort());
  for (const slug of Object.keys(VIEWS)) assert.deepEqual(readdirSync(join(ROOT, slug)).sort(), ["customize.ids.json", "index.html", "manifest.json", "sample.json"], slug);
});

test("legal: each manifest holds to the closed Step 0 schema, on a project's sidebar, with frozen contracts and a kit icon", () => {
  for (const [slug, want] of Object.entries(VIEWS)) {
    const { manifest: m } = pkg(slug);
    assert.deepEqual(Object.keys(m).sort(), [...KEYS].sort(), `${slug}: closed keys`);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 3);
    assert.equal(m.template_version, "2.0.0");
    assert.equal(m.template_id, `legal.${slug}`);
    assert.match(m.template_version, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/);
    assert.equal(m.niche, "legal");
    assert.equal(m.title, want.title);
    assert.ok(ICON_NAMES.includes(m.icon), `${slug}: icon ${m.icon} is one of the kit's`);
    assert.equal(m.scope, "project");
    assert.equal(m.layout, "full");
    assert.match(m.workflow_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.ok(typeof m.summary === "string" && m.summary.length > 0 && m.summary.length <= 200);
    assert.deepEqual(m.contracts.map((c) => [c.slot, c.contract]), want.slots, `${slug}: slots`);
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), ["contract", "fallback", "mode", "optional", "slot"]);
      assert.match(c.slot, SLOT);
      assert.ok(CATALOG.includes(c.contract), `${c.contract} is a frozen major`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(c.fallback, "project_store");
      assert.equal(typeof c.optional, "boolean");
    }
    assert.equal(m.contracts[0].optional, false, "the main slot is required");
    assert.equal(m.contracts[0].mode, "read_write", "the main slot keeps the member's decisions");
  }
});

test("legal: each bundle passes the publish lint, names only kit icons and bakes in no record id", () => {
  for (const slug of Object.keys(VIEWS)) {
    const { html } = pkg(slug);
    assert.deepEqual(lintPage(html, { kit: 3 }), [], slug);
    assert.ok(Buffer.byteLength(html) < 256 * 1024, `${slug}: a light bundle`);
    assert.ok(!/<h1\b/i.test(html), `${slug}: no h1`);
    for (const [, name] of html.matchAll(/skIcon\("([a-z-]+)"/g)) assert.ok(KIT_ICON_NAMES.includes(name), `${slug}: icon ${name}`);
    for (const [, name] of html.matchAll(/\{ icon: "([a-z-]+)"/g)) assert.ok(KIT_ICON_NAMES.includes(name), `${slug}: button icon ${name}`);
    assert.ok(!/\b(thr|out|prj|itm|spg|ask|del)_[0-9A-HJKMNP-TV-Z]{26}\b/.test(html), `${slug}: no record id`);
    assert.ok(!/[.-]dot\b|border-radius:\s*50%/.test(ownOf(html)), `${slug}: no status dots`);
  }
});

test("legal: each bundle reads every slot through pill.contract, keeps its sample inline, opens a discussion and says it is ready", () => {
  for (const [slug, want] of Object.entries(VIEWS)) {
    const { html, sample } = pkg(slug);
    assert.deepEqual(inline(html), sample, `${slug}: the inline sample is sample.json`);
    assert.match(html, /var input = \{ limit: 100 \}; if \(cursor\) input\.cursor = cursor;/, `${slug}: lists 100 at a time (the hub's most), following next`);
    assert.match(html, /pill\.contract\.call\(slot, "list", input\)/);
    assert.match(html, /key: freshKey\(\), expectedRev: r\.rev/, `${slug}: a fresh idempotency key per write`);
    for (const kind of KINDS[slug]) assert.ok(html.includes(`"${kind}"`), `${slug}: keeps to its own rows (${kind})`);
    assert.ok(html.includes(`var SLOTS = ${JSON.stringify(want.slots.map(([s]) => s)).replace(/,/g, ", ")};`), `${slug}: reads every slot it declares, the main one first`);
    assert.match(html, /return write\(SLOTS\[0\], r, "patch", \{ cells: to \}\)/, `${slug}: writes its main slot by patch`);
    assert.match(html, /pill\.discuss\(briefOf\(brief\)\)/, `${slug}: every brief clipped to DISCUSS_MOST`);
    assert.match(html, /Not legal advice|not legal advice/, `${slug}: the brief says counsel reviews`);
    assert.match(html, /pill\.ready\(\)/);
    assert.match(html, /pill\.call\("record\.rows", args\)/, `${slug}: linked discussion and outcome by title, id and title alone`);
    assert.match(html, /class="u-ib u-bar-back" id="[a-z]+-back" aria-label="Back to all [a-z]+"><pill-icon name="chevron-left">/, `${slug}: the phone's back is an icon that says where it goes`);
    assert.doesNotMatch(ownOf(html), /\\u2039|\\u203a|\\u25be|\\u22ef|[\u2039\u203a\u25be\u22ef]/, `${slug}: no sign is typed`);
  }
});

test("legal: every sample is valid rows of its slots' contracts", () => {
  for (const [slug, want] of Object.entries(VIEWS)) {
    const { sample } = pkg(slug);
    assert.match(sample.as_of, /^\d{4}-\d{2}-\d{2}$/);
    assert.deepEqual(Object.keys(sample.slots).sort(), want.slots.map(([s]) => s).sort());
    for (const [slot, contract] of want.slots) {
      const items = sample.slots[slot].items;
      assert.ok(items.length > 0, `${slug}.${slot}: rows`);
      assert.equal(new Set(items.map((r) => r.id)).size, items.length, `${slug}.${slot}: unique ids`);
      for (const r of items) {
        assert.ok(typeof r.id === "string" && r.id && typeof r.rev === "string", `${slug}.${slot}: id and rev`);
        if (contract === "storage.table@1") {
          assert.deepEqual(Object.keys(r).sort(), ["cells", "id", "rev"]);
          assert.ok(KINDS[slug].includes(r.cells.kind), `${r.id}: one of ${slug}'s kinds`);
          const cells = Object.entries(r.cells);
          assert.ok(cells.length <= 64, `${r.id}: at most 64 cells`);
          for (const [name, v] of cells) {
            assert.match(name, SLOT, `${r.id}: cell ${name}`);
            assert.ok(v === null || ["boolean", "number"].includes(typeof v) || (typeof v === "string" && Buffer.byteLength(v) <= 4096), `${r.id}.${name}: a scalar`);
          }
        } else {
          assert.deepEqual(Object.keys(r).sort(), ["id", "rev", "state", "title"]);
          assert.ok(r.title.length >= 1 && r.title.length <= 512);
          assert.ok(WORK_STATES.includes(r.state), `${r.id}: ${r.state}`);
        }
      }
    }
  }
});

test("review grid: a full matrix of cited answers; conflicts cite two passages, gaps cite where was searched", () => {
  const s = pkg("review_grid").sample;
  const a = cellsOf(s, "answers");
  const docs = [...new Set(a.map((c) => c.doc))], qs = [...new Set(a.map((c) => c.question))];
  assert.equal(a.length, docs.length * qs.length, "one answer per document and question");
  for (const d of docs) assert.deepEqual(a.filter((c) => c.doc === d).map((c) => c.q).sort(), qs.map((_, i) => i + 1));
  const tasks = new Set(s.slots.tasks.items.map((t) => t.id));
  for (const c of a) {
    assert.ok(["verified", "unverified", "not_found", "conflict"].includes(c.state), c.id);
    assert.ok(c.locator, `${c.id}: a locator`);
    if (c.state === "not_found") assert.equal(c.answer, "", `${c.id}: no answer invented`);
    else assert.ok(c.answer && c.quote, `${c.id}: an answer and its passage`);
    if (c.state === "verified") assert.ok(c.reviewer && c.checked, `${c.id}: who verified, when`);
    else assert.equal(c.reviewer, "", `${c.id}: unverified has no reviewer`);
    if (c.state === "conflict") assert.ok(c.alt_quote && c.alt_locator, `${c.id}: the other passage`);
    if (c.task) assert.ok(tasks.has(c.task), `${c.id}: task ${c.task}`);
  }
  const n = (st) => a.filter((c) => c.state === st).length;
  assert.deepEqual([a.length, n("verified"), n("unverified") + n("not_found") + n("conflict"), n("conflict")], [36, 21, 15, 2], "All · Verified · To verify · Conflicts");
});

test("contract register: each notice date is its term end less its notice days; obligations belong to an agreement", () => {
  const s = pkg("contract_register").sample;
  const rows = cellsOf(s, "register");
  const agr = rows.filter((r) => r.kind === "legal_agreement"), obl = rows.filter((r) => r.kind === "legal_obligation");
  assert.equal(agr.length + obl.length, rows.length);
  const ids = new Set(agr.map((r) => r.id));
  for (const a of agr) {
    assert.ok(a.law && a.owner && a.zone && a.term_end && a.executed, a.id);
    assert.ok(["proposed", "confirmed", "none"].includes(a.date_state), a.id);
    if (a.notice_days > 0) {
      assert.equal((utc(a.term_end) - utc(a.notice_on)) / DAY, a.notice_days, `${a.id}: ${a.term_end} − ${a.notice_days} days = ${a.notice_on}`);
      assert.notEqual(a.date_state, "none");
    } else assert.equal(a.notice_on, "", `${a.id}: no notice date`);
    if (a.date_state === "confirmed") assert.ok(a.confirmed_by, `${a.id}: who confirmed`);
    if (a.reopened) assert.ok(a.date_state === "proposed" && a.prior_notice_on && a.prior_notice_on !== a.notice_on, `${a.id}: a reopened date is proposed again`);
  }
  for (const o of obl) {
    assert.ok(ids.has(o.agreement), `${o.id}: ${o.agreement}`);
    assert.ok(o.quote && o.locator && o.due, o.id);
    assert.ok(["Due", "Done", "Proposed", "Overdue"].includes(o.state), o.id);
    if (o.state === "Done") assert.ok(o.proof, `${o.id}: done has proof`);
    if (o.state === "Overdue") assert.ok(utc(o.due) < utc(s.as_of), `${o.id}: overdue is past`);
  }
  const asOf = utc(s.as_of);
  const upcoming = agr.filter((a) => a.notice_on && utc(a.notice_on) >= asOf && utc(a.notice_on) - asOf <= 90 * DAY).length;
  assert.deepEqual([agr.length, upcoming, agr.filter((a) => a.date_state === "proposed").length, agr.filter((a) => a.reopened).length], [8, 4, 3, 1], "All · Upcoming · To confirm · Reopened");
});

test("redline decisions: reopened clauses name a changed clause they depend on and the decision they reopen", () => {
  const s = pkg("redline_decisions").sample;
  const c = cellsOf(s, "clauses");
  const by = new Map(c.map((x) => [x.clause, x]));
  const tasks = new Set(s.slots.tasks.items.map((t) => t.id));
  for (const x of c) {
    assert.ok(["open", "reopened", "accepted", "rejected", "fallback"].includes(x.disposition), x.id);
    assert.ok(x.position && x.fallback && x.ask && x.ours, `${x.id}: positions and our text`);
    if (x.depends) assert.ok(by.has(x.depends) && by.get(x.depends).changed, `${x.id}: depends on a changed clause`);
    if (x.disposition === "reopened") assert.ok(x.depends && x.prior && !x.changed && x.ours === x.theirs, `${x.id}: text unchanged, reopened by its dependency`);
    if (x.missing) assert.equal(x.theirs, "", `${x.id}: missing in the new draft`);
    if (x.task) assert.ok(tasks.has(x.task), `${x.id}: task ${x.task}`);
  }
  const n = (f) => c.filter(f).length;
  assert.deepEqual([c.length, n((x) => x.disposition === "open"), n((x) => x.disposition === "reopened"), n((x) => ["accepted", "rejected", "fallback"].includes(x.disposition))], [9, 4, 2, 3], "All · Open · Reopened · Decided");
  assert.ok(s.rounds.from && s.rounds.to && s.rounds.received);
});

/* ======== Behaviour: the bundles' scripts run for real, held to the live-contract rules (waves/active #45811) ======== */

/** What a brief may hold. Never a `context`: the app drops it, so every word is one the member sees. */
const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };
const LIST_MOST = 100;
const flush = async (n = 12) => { for (let i = 0; i < n; i++) await new Promise((r) => setImmediate(r)); };

/* ---------------- a scripted `pill` ---------------- */
async function mount(slug, { width = 1440, slots = {}, writes = [], records = {}, holdCalls = false } = {}) {
  const html = read(slug, "index.html");
  const h = { calls: [], toasts: [], briefs: [], confirms: [], timelines: [], diffs: [], selects: [], selectPick: null, held: [], holdCalls, ready: 0, subs: {}, slots, writes, refused: [], timers: [], records, menuPick: null, stored: {} };
  const answer = (slot, op, input, opts) => {
    h.calls.push({ slot, op, input, opts });
    if (op === "list") {
      if (!(input.limit >= 1 && input.limit <= LIST_MOST)) { h.refused.push(input.limit); return { ok: false, code: "invalid" }; }
      const s = h.slots[slot];
      if (!s) return { ok: false, code: "unavailable" };
      if (s.fail) return { ok: false, code: s.fail };
      if (s.failOnce) { const code = s.failOnce; delete s.failOnce; return { ok: false, code }; }
      const at = Number(input.cursor || 0), items = s.items.slice(at, at + input.limit);
      return { ok: true, data: { items, next: at + input.limit < s.items.length ? String(at + input.limit) : null }, rev: "g1" };
    }
    const out = h.writes.shift() || { ok: true, data: { rev: "2" }, rev: "g1" };
    const row = out.ok && h.slots[slot] && h.slots[slot].items.find((r) => r.id === input.id);
    if (row) { for (const [k, v] of Object.entries(input.cells || {})) { if (v === null) delete row.cells[k]; else row.cells[k] = v; } row.rev = String(Number(row.rev) + 1); }
    return out;
  };
  const pill = {
    ui: {
      timeline(el, o) { h.timelines.push(o); return { update() {}, destroy() {} }; },
      /* one changed row, as the kit draws a clause of one line against another */
      diffViewer(host, o) {
        h.diffs.push(o);
        const make = (cls, ...kids) => { const e = host.ownerDocument.createElement("div"); e.className = cls; e.append(...kids); return e; };
        const row = make("u-diff-row", make("u-diff-a", make("u-diff-line", o.before.text)), make("u-diff-b", make("u-diff-line", o.after.text)));
        row.setAttribute("data-kind", "change");
        host.append(row);
        return { update() {}, destroy() {} };
      },
    },
    contract: { call: (...a) => Promise.resolve(answer(...a)), subscribe(slot, fn) { h.subs[slot] = fn; return () => {}; } },
    store: { get: () => Promise.resolve(null), set: (k, v, o) => { h.stored[k + (o && o.scope ? `@${o.scope}` : "")] = JSON.stringify(v); return Promise.resolve(true); } },
    discuss(b) { h.briefs.push(b); return Promise.resolve(); },
    confirm: (o) => { h.confirms.push(o); return Promise.resolve(true); }, menu: () => Promise.resolve(h.menuPick), select: (o) => { h.selects.push(o); return Promise.resolve(h.selectPick); },
    toast(t) { h.toasts.push(t); }, ready() { h.ready++; },
    call: (name, args) => { const out = { tool: name, read: true, answer: { rows: (h.records[args && args.collection] || []).map((r) => ({ ...r })), next_cursor: null } }; return h.holdCalls ? new Promise((go) => h.held.push(() => go(out))) : Promise.resolve(out); },
    open: () => Promise.resolve(), export: { csv: () => Promise.resolve() }, clipboard: { write: () => Promise.resolve(true) },
  };
  // Long waits (the View's retries) are the test's to end; the rest pass by themselves.
  const clock = { now: () => SAMPLE_NOW, set: (fn, ms) => (ms >= 1000 ? (h.timers.push({ fn, ms }), 0) : setTimeout(fn, ms)), clear: clearTimeout };
  const { doc, ui } = await runBundle(html, pill, { width, narrow: width < (slug === "review_grid" ? 1060 : 860), clock });
  Object.assign(h, { doc, ui });
  /** Redline Decisions is a grouped list the kit draws; the other two draw their own rows and cells. */
  const list = ui.groupedLists[0];
  h.rows = () => list.groups.flatMap((g) => g.rows);
  h.row = (id) => (list ? h.rows().find((r) => r.id === id) : doc.querySelectorAll("[data-id]").find((e) => e.getAttribute("data-id") === id));
  Object.defineProperty(h, "bar", { get: () => ui.tabs.find((t) => /^(rg|cr|rd)-tabs$/.test(t.el.id)).opts });
  h.ids = () => (list ? h.rows().map((r) => r.id) : doc.querySelectorAll("[data-id]").map((e) => e.getAttribute("data-id")));
  h.text = (id) => doc.getElementById(id).textContent;
  h.pick = (id) => (list ? list.select(id) : h.row(id).click());
  /** Runs the long timers that waited `ms` (the View's retry backoff), as if that time passed. */
  h.after = async (ms) => { const due = h.timers.filter((t) => t.ms === ms); h.timers = h.timers.filter((t) => t.ms !== ms); due.forEach((t) => t.fn()); await flush(30); };
  /** A button by its words or its label, anywhere in the inspector. */
  h.btn = (label, root = h.doc.body) => root.querySelectorAll("button").find((x) => x.textContent.trim() === label || x.getAttribute("aria-label") === label) || null;
  h.patches = () => h.calls.filter((c) => c.op === "patch");
  h.act = (label) => {
    const b = doc.querySelectorAll(".u-btn").find((x) => x.textContent.trim() === label && x.parentElement && x.parentElement.classList.contains("u-acts"));
    assert.ok(b, `a ${label} action`);
    b.click();
  };
  return h;
}
const liveOf = (slug, slot, n = 1, mapId = (id, i) => `${id}-${i}`) => {
  const items = JSON.parse(read(slug, "sample.json")).slots[slot].items;
  const out = [];
  for (let i = 0; i < n; i++) for (const r of items) out.push(n === 1 ? JSON.parse(JSON.stringify(r)) : { ...JSON.parse(JSON.stringify(r)), id: mapId(r.id, i) });
  return out;
};
/** Over the list a live View's first word is Live; the sample's is a chip. */
const saysLive = (h) => { const src = h.doc.querySelector(".sk-src"); return /^Live \u00b7 /.test(src.textContent) && !src.querySelector(".u-chip"); };
const checkBrief = (b, at) => {
  assert.ok(typeof b.title === "string" && b.title.length >= 1 && b.title.length <= DISCUSS_MOST.title, `${at}: title`);
  for (const k of ["subject", "kind", "instruction", "prompt"]) if (k in b) assert.ok(typeof b[k] === "string" && b[k].length >= 1 && b[k].length <= DISCUSS_MOST[k], `${at}: ${k} ${b[k]?.length}`);
  assert.ok(Array.isArray(b.facts) && b.facts.length >= 1 && b.facts.length <= DISCUSS_MOST.facts, `${at}: facts`);
  for (const [k, v] of b.facts) assert.ok(k && v && k.length <= DISCUSS_MOST.fact && String(v).length <= DISCUSS_MOST.fact, `${at}: fact ${k}=${v}`);
  assert.match(b.instruction, /not legal advice/i, `${at}: says counsel reviews`);
  assert.deepEqual(Object.keys(b).filter((k) => !(k in DISCUSS_MOST)), [], `${at}: only the bridge's keys`);
};

const RUNS = {
  review_grid: { slot: "answers", rows: 36, tabs: [36, 15, 2, 21], matter: "Vendor MSA portfolio" },
  contract_register: { slot: "register", rows: 8, tabs: [8, 4, 3, 1], matter: "Executed vendor contracts" },
  redline_decisions: { slot: "clauses", rows: 9, tabs: [9, 4, 2, 3], matter: "Corvid Analytics SaaS agreement" },
};

for (const [slug, v] of Object.entries(RUNS)) {
  test(`${slug}: with no slot bound it draws its sample, says so, counts its tabs and says it is ready`, async () => {
    const h = await mount(slug);
    await flush();
    assert.equal(h.ready, 1);
    assert.equal(h.ids().length, v.rows);
    assert.deepEqual(Array.from(h.bar.tabs, (t) => t.count), v.tabs);
    assert.ok(h.doc.body.textContent.includes(v.matter));
    assert.ok(h.doc.body.textContent.includes("Sample"));
    assert.deepEqual(h.refused, [], "never asks over 100 rows");
    assert.ok(h.calls.filter((c) => c.op === "list").every((c) => c.input.limit === LIST_MOST));
  });

  test(`${slug}: every sample record's Discuss brief fits DISCUSS_MOST and is never sent`, async () => {
    const h = await mount(slug);
    await flush();
    for (const id of h.ids()) { h.pick(id); h.act("Discuss"); }
    await flush();
    assert.equal(h.briefs.length, v.rows);
    h.briefs.forEach((b, i) => checkBrief(b, `${slug} #${i}`));
  });

  test(`${slug}: a bound slot is read 100 at a time through next, drawn live with nothing of the sample, and stays live`, async () => {
    const n = slug === "review_grid" ? 4 : 13;
    const items = liveOf(slug, v.slot, n, slug === "review_grid" ? (id, i) => `${id}-${i}` : (id, i) => `${id}-${i}`);
    if (slug === "review_grid") items.forEach((r, k) => { r.cells.doc = `${r.cells.doc}-${Math.floor(k / 36)}`; });
    if (slug === "contract_register") items.forEach((r, k) => { if (r.cells.agreement) r.cells.agreement = `${r.cells.agreement}-${Math.floor(k / 22)}`; });
    const h = await mount(slug, { slots: { [v.slot]: { items } } });
    await flush(30);
    const lists = h.calls.filter((c) => c.op === "list" && c.slot === v.slot);
    assert.equal(lists.length, Math.ceil(items.length / LIST_MOST), "one read per page");
    assert.deepEqual(lists.map((c) => c.input.cursor ?? null), [null, ...lists.slice(1).map((_, i) => String((i + 1) * LIST_MOST))]);
    assert.deepEqual(h.refused, []);
    const words = h.doc.body.textContent;
    assert.ok(saysLive(h) && !words.includes("Sample"), "says it is live");
    assert.ok(!words.includes(v.matter), "no sample heading in live mode");
    const drawn = h.ids().length;
    assert.ok(drawn > v.rows, `${drawn} live rows drawn`);
    // A reload that fails never brings the sample back.
    h.slots[v.slot].fail = "unavailable";
    h.subs[v.slot]();
    await flush(30);
    assert.equal(h.ids().length, drawn);
    assert.ok(saysLive(h));
  });
}

test("contract register: a live write names its row's id with a fresh key and revision, and says only what happened", async () => {
  const items = liveOf("contract_register", "register");
  const writes = [{ ok: false, code: "denied" }, { ok: false, code: "unknown_outcome" }, { ok: false, code: "conflict" }, { ok: true, data: { rev: "7" } }];
  const h = await mount("contract_register", { slots: { register: { items } }, writes });
  await flush(20);
  const lists = () => h.calls.filter((c) => c.op === "list").length;
  const row = () => h.doc.querySelectorAll("[data-id]").find((e) => e.getAttribute("data-id") === "AGR-104");
  h.pick("AGR-104");
  const keys = [];
  for (const [said, reloads] of [["Not allowed", false], ["May have saved \u00b7 reloading", true], ["Changed elsewhere \u00b7 reloaded", true]]) {
    const before = lists();
    h.toasts.length = 0;
    h.act("Confirm date");
    await flush(20);
    const w = h.calls.filter((c) => c.op === "patch").at(-1);
    assert.equal(w.slot, "register");
    assert.equal(w.input.id, "AGR-104");
    assert.equal(w.input.cells.date_state, "confirmed");
    assert.equal(w.input.cells.confirmed_by, null, "clears an earlier person, never credits them or a made-up one");
    assert.equal(w.opts.expectedRev, "1");
    assert.ok(w.opts.key && w.opts.key !== "AGR-104" && !w.opts.key.includes("AGR-104"), "a fresh key, never the row's id");
    keys.push(w.opts.key);
    assert.deepEqual(h.toasts, [said]);
    assert.equal(lists() > before, reloads, `${said}: reloads`);
    h.pick("AGR-104");
    assert.ok(h.doc.getElementById("cr-insp").textContent.includes("Proposed"), `${said}: the date stays proposed`);
  }
  h.toasts.length = 0;
  h.act("Confirm date");
  await flush(20);
  assert.deepEqual(h.toasts, ["AGR-104 \u00b7 16 Mar 2027 confirmed"]);
  assert.equal(new Set(keys.concat(h.calls.filter((c) => c.op === "patch").at(-1).opts.key)).size, 4, "every write its own key");
  assert.ok(row());
});

test("contract register: the notice date is its trigger less its notice days, in words and arithmetic", async () => {
  const h = await mount("contract_register");
  await flush();
  h.pick("AGR-104");
  const words = h.text("cr-insp");
  assert.ok(words.includes("14 Jul 2027 \u2212 120 days = 16 Mar 2027"), "the arithmetic");
  assert.ok(words.includes("Europe/London") && words.includes("120 days before term end"));
  assert.ok(words.includes("Notice date reopened") && words.includes("16 Mar 2026"), "the amendment reopened it");
});

test("review grid: a conflict shows both passages and a person says which governs; a phone opens on its question", async () => {
  const h = await mount("review_grid");
  await flush();
  const insp = h.text("rg-insp");
  assert.ok(insp.includes("Liability cap") && insp.includes("\u00a79.2 \u00b7 p.12") && insp.includes("DPA \u00a77.4 \u00b7 p.6"), "the conflict opens first, both passages cited");
  const phone = await mount("review_grid", { width: 390 });
  await flush();
  assert.ok(phone.text("rg-body").includes("Liability cap"), "the phone shows the conflict's question");
  assert.equal(phone.ids().length, 6, "one answer per document");
});

test("redline decisions: a clause whose text did not change is reopened by the definition it depends on", async () => {
  const h = await mount("redline_decisions");
  await flush();
  h.pick("cl_02");
  const words = h.text("rd-insp");
  assert.ok(words.includes("Reopened by \u00a71.4") && words.includes("This textUnchanged") && words.includes("Earlier decisionAccepted"));
  h.pick("cl_01");
  assert.ok(h.text("rd-insp").includes("Clauses that depend on \u00a71.4"));
});

/* ---------------- Step 4: every write, each read's failure, and the sample → live turn ---------------- */
const live = (slug, slot) => ({ [slot]: { items: liveOf(slug, slot) } });
const insp = (h, id) => h.doc.getElementById(id).textContent;

test("review grid: Governs writes the chosen passage's own reading, keeps the other as overruled, and Withdraw brings the conflict back", async () => {
  const h = await mount("review_grid", { slots: { ...live("review_grid", "answers"), tasks: { items: liveOf("review_grid", "tasks") } } });
  await flush(20);
  h.pick("ans_14");
  h.btn("\u00a79.2 \u00b7 p.12 governs").click();
  await flush(20);
  let w = h.patches().at(-1);
  assert.equal(w.input.id, "ans_14");
  assert.deepEqual(JSON.parse(JSON.stringify(Object.fromEntries(Object.entries(w.input.cells).filter(([k]) => k !== "checked")))), { state: "verified", reviewer: null, governs: "primary", conflict_answer: "12 months' fees \u00b7 data uncapped", answer: "12 months' fees, save cl. 9.4" });
  assert.match(w.input.cells.checked, /^\d{4}-\d{2}-\d{2}$/);
  assert.ok(!("alt_quote" in w.input.cells) && !("alt_locator" in w.input.cells), "the other passage stays on the record");
  assert.match(h.confirms.at(-1).body, /Answer: 12 months' fees, save cl\. 9\.4/, "the person sees the answer they verify");
  assert.ok(insp(h, "rg-insp").includes("Overruled \u00b7 DPA \u00a77.4 \u00b7 p.6"));
  h.menuPick = "undo";
  h.btn("More for MSA-0421").click();
  await flush(20);
  w = h.patches().at(-1);
  assert.deepEqual(JSON.parse(JSON.stringify(w.input.cells)), { checked: null, reviewer: null, state: "conflict", governs: null, answer: "12 months' fees \u00b7 data uncapped", conflict_answer: null });
  assert.ok(insp(h, "rg-insp").includes("Conflict"));
  // The other passage governs: its own reading, never the first passage's words.
  h.pick("ans_35");
  h.btn("\u00a725.4 \u00b7 p.31 governs").click();
  await flush(20);
  w = h.patches().at(-1);
  assert.equal(w.input.cells.governs, "alt");
  assert.equal(w.input.cells.answer, "Free to an asset purchaser");
  assert.ok(insp(h, "rg-insp").includes("Overruled \u00b7 \u00a725.2 \u00b7 p.31"));
});

test("review grid: Verify and a confirmed absence write as a person did them, and Withdraw restores what was there", async () => {
  const h = await mount("review_grid", { slots: live("review_grid", "answers") });
  await flush(20);
  h.pick("ans_04");
  h.act("Verify");
  await flush(20);
  let w = h.patches().at(-1);
  assert.equal(w.input.cells.state, "verified");
  assert.equal(w.input.cells.reviewer, null, "no made-up name in live mode");
  h.pick("ans_10");
  h.act("Confirm not found");
  await flush(20);
  w = h.patches().at(-1);
  assert.equal(w.input.cells.absent, true);
  assert.equal(w.input.cells.answer, "None");
  h.menuPick = "undo";
  h.btn("More for MSA-0418").click();
  await flush(20);
  w = h.patches().at(-1);
  assert.equal(w.input.cells.state, "not_found", "a withdrawn absence is not found again");
  assert.equal(w.input.cells.answer, "");
});

test("redline decisions: Decide writes the disposition; a moved clause offers only Match and Discuss until matched", async () => {
  const h = await mount("redline_decisions", { slots: live("redline_decisions", "clauses") });
  await flush(20);
  h.pick("cl_03");
  h.menuPick = "accepted";
  h.act("Decide");
  await flush(20);
  let w = h.patches().at(-1);
  assert.equal(w.input.id, "cl_03");
  assert.equal(w.input.cells.disposition, "accepted");
  assert.equal(w.input.cells.decided_by, null);
  h.pick("cl_09");
  const acts = h.doc.querySelectorAll(".u-acts")[0];
  assert.deepEqual(acts.children.map((b) => b.textContent.trim()), ["Discuss", "Match"]);
  assert.equal(h.btn("Decide"), null, "no Decide anywhere for an unmatched clause");
  h.act("Match");
  await flush(20);
  w = h.patches().at(-1);
  assert.deepEqual(JSON.parse(JSON.stringify(w.input.cells)), { missing: false, matched: "Sch. 3 \u00b62" });
  assert.ok(h.btn("Decide"), "Decide once matched");
});

test("redline decisions: Decide's chevron is an icon, its menu opens under it with today's decision checked, and choosing it again writes nothing", async () => {
  const h = await mount("redline_decisions", { slots: live("redline_decisions", "clauses") });
  await flush(20);
  h.pick("cl_03");
  const decide = h.btn("Decide");
  assert.deepEqual([decide.querySelector("pill-icon").getAttribute("name"), decide.getAttribute("aria-haspopup")], ["chevron-down", "menu"]);
  h.menuPick = "open";
  h.act("Decide");
  await flush(20);
  const { items, anchor } = h.ui.menus.at(-1);
  assert.equal(anchor, decide);
  assert.deepEqual(items.map((i) => (i === "-" ? i : [i.id, i.checked])), [["accepted", false], ["fallback", false], ["rejected", false], "-", ["open", true]]);
  assert.equal(h.patches().length, 0);
});

test("invariant 9: a passing tasks failure keeps the live tasks drawn and is retried after 1 s; a reset, unbound slot clears them", async () => {
  const h = await mount("review_grid", { slots: { ...live("review_grid", "answers"), tasks: { items: liveOf("review_grid", "tasks") } } });
  await flush(20);
  h.pick("ans_14");
  const task = "Confirm Larkspur data breach carve-out with counsel";
  assert.ok(insp(h, "rg-insp").includes(task));
  h.slots.tasks.failOnce = "unavailable";
  h.subs.answers();
  await flush(30);
  assert.ok(insp(h, "rg-insp").includes(task), "kept through a passing failure");
  assert.deepEqual(h.timers.filter((t) => t.ms < 2500).map((t) => t.ms), [1000], "retried after 1 s");
  await h.after(1000);
  assert.ok(insp(h, "rg-insp").includes(task));
  h.slots.tasks.fail = "unavailable";
  h.subs.tasks({ seq: 2, kind: "reset" });
  await flush(30);
  assert.ok(!insp(h, "rg-insp").includes(task), "a reset tasks slot that now answers unavailable (unbound) shows none");
});

test("invariant 9: a required slot that fails at first is retried 1, 2 and 4 s later and goes live when it answers", async () => {
  const h = await mount("contract_register", { slots: { register: { items: liveOf("contract_register", "register"), fail: "unavailable" } } });
  await flush(20);
  assert.ok(h.doc.body.textContent.includes("Sample"));
  assert.deepEqual(h.timers.filter((t) => t.ms < 2500).map((t) => t.ms), [1000]);
  await h.after(1000);
  assert.deepEqual(h.timers.filter((t) => t.ms < 2500).map((t) => t.ms), [2000], "backs off");
  delete h.slots.register.fail;
  await h.after(2000);
  assert.ok(saysLive(h), "live once it answers");
  assert.deepEqual(h.timers.filter((t) => t.ms < 2500), [], "no more retries");
});

test("sample \u2192 live: the sample's linked discussion and outcome never reach live rows", async () => {
  const records = { threads: [{ id: "thr_1", title: "Vendor MSA renewal review" }], outcomes: [{ id: "out_1", title: "Q1 vendor renewals signed" }] };
  for (const [slug, slot, id] of [["review_grid", "answers", "ans_14"], ["contract_register", "register", "AGR-104"], ["redline_decisions", "clauses", "cl_01"]]) {
    const h = await mount(slug, { records, slots: {} });
    await flush(20);
    const box = { review_grid: "rg-insp", contract_register: "cr-insp", redline_decisions: "rd-insp" }[slug];
    h.pick(id);
    assert.ok(insp(h, box).includes("Vendor MSA renewal review"), `${slug}: sample links`);
    h.slots[slot] = { items: liveOf(slug, slot) };
    h.subs[slot]();
    await flush(30);
    h.pick(id);
    assert.ok(saysLive(h), `${slug}: live`);
    assert.ok(!insp(h, box).includes("Vendor MSA renewal review") && !insp(h, box).includes("Q1 vendor renewals signed"), `${slug}: no sample links live`);
  }
});

test("contract register: the notice date is computed; a stored date one day off reads Mismatch and is confirmed as computed", async () => {
  const items = liveOf("contract_register", "register");
  items.find((r) => r.id === "AGR-101").cells.notice_on = "2026-12-01";
  items.find((r) => r.id === "OBL-08").cells.due = "2000-01-15";
  const h = await mount("contract_register", { slots: { register: { items } } });
  await flush(20);
  h.pick("AGR-101");
  const words = insp(h, "cr-insp");
  assert.ok(words.includes("28 Feb 2027 \u2212 90 days = 30 Nov 2026"), "the arithmetic, computed");
  assert.ok(words.includes("Mismatch") && words.includes("Stored 1 Dec 2026"));
  h.pick("AGR-109");
  assert.ok(insp(h, "cr-insp").includes("Overdue"), "an obligation past due reads Overdue");
  // A reopened date can be confirmed once, from the action bar; the callout only says why.
  h.pick("AGR-104");
  assert.equal(h.btn("Confirm 16 Mar 2027"), null);
  assert.equal(h.doc.getElementById("cr-insp").querySelectorAll(".u-btn").filter((b) => /^Confirm/.test(b.textContent.trim())).length, 1, "one Confirm, on a phone too: its foot is the same bar");
});

test("contract register: confirming an amended agreement with no renewal leaves it performing, its old term gone", async () => {
  const items = liveOf("contract_register", "register");
  Object.assign(items.find((r) => r.id === "AGR-104").cells, { renewal: "None" });
  items.find((r) => r.id === "AGR-101").cells.notice_on = "2026-12-01";
  const h = await mount("contract_register", { slots: { register: { items } } });
  await flush(20);
  h.pick("AGR-104");
  h.act("Confirm date");
  await flush(20);
  let w = h.patches().at(-1);
  assert.equal(w.input.cells.state, "Performing");
  assert.equal(w.input.cells.prior_term_end, null);
  assert.equal(w.input.cells.notice_on, "2027-03-16");
  h.pick("AGR-101");
  h.selectPick = "2026-11-30";
  h.act("Confirm date");
  await flush(20);
  w = h.patches().at(-1);
  assert.deepEqual(Array.from(h.selects.at(-1).options, (o) => o.id), ["2026-11-30", "2026-12-01"], "the earlier first");
  assert.match(h.confirms.at(-1).body, /Mismatch: stored 1 Dec 2026, computed 30 Nov 2026/);
  assert.equal(w.input.cells.notice_on, "2026-11-30", "the date the person picked");
  assert.ok(h.confirms.every((c) => c.body.length <= 1000 && c.title.length <= 120));
});

test("a preview's edits stay with the member, apart from the live View's History", async () => {
  const h = await mount("redline_decisions");
  await flush(20);
  h.pick("cl_03");
  h.menuPick = "rejected";
  h.act("Decide");
  await flush(20);
  assert.deepEqual(Object.keys(h.stored), ["legal_redline_decisions_v1_preview@member"]);
  assert.ok(h.stored["legal_redline_decisions_v1_preview@member"].length <= 48 * 1024);
});

/* ---------------- Step 4b (Review 2 #46748) ---------------- */
test("contract register: a stored date earlier than the computed one is the one listed, and Confirm asks which, never overwriting it", async () => {
  const items = liveOf("contract_register", "register");
  Object.assign(items.find((r) => r.id === "AGR-101").cells, { notice_on: "2026-11-28", notice_rule: "Three months before term end" });
  const h = await mount("contract_register", { slots: { register: { items } } });
  await flush(20);
  const row = h.doc.querySelectorAll("[data-id]").find((e) => e.getAttribute("data-id") === "AGR-101");
  assert.ok(row.textContent.includes("28 Nov 2026"), "listed by the earlier, stored date");
  h.pick("AGR-101");
  assert.ok(insp(h, "cr-insp").includes("Stored 28 Nov 2026 \u00b7 Computed 30 Nov 2026"));
  h.selectPick = null;
  h.act("Confirm date");
  await flush(20);
  assert.equal(h.patches().length, 0, "no choice, nothing written");
  const sel = h.selects.at(-1);
  assert.deepEqual(Array.from(sel.options, (o) => [o.id, o.label]), [["2026-11-28", "28 Nov 2026 \u00b7 stored"], ["2026-11-30", "30 Nov 2026 \u00b7 computed (90 days)"]]);
  h.selectPick = "2026-11-28";
  h.act("Confirm date");
  await flush(20);
  assert.equal(h.patches().at(-1).input.cells.notice_on, "2026-11-28", "the stored date kept when picked");
});

test("invariant 9: the sample's tasks never reach live rows when the tasks slot is unbound (unavailable)", async () => {
  const h = await mount("review_grid", { slots: {} });
  await flush(20);
  h.pick("ans_14");
  const task = "Confirm Larkspur data breach carve-out with counsel";
  assert.ok(insp(h, "rg-insp").includes(task), "the sample's task in preview");
  h.slots.answers = { items: liveOf("review_grid", "answers") };
  h.subs.answers();
  await flush(30);
  h.pick("ans_14");
  assert.ok(saysLive(h));
  assert.ok(!insp(h, "rg-insp").includes(task), "no sample task live");
  const rd = await mount("redline_decisions", { slots: {} });
  await flush(20);
  rd.slots.clauses = { items: liveOf("redline_decisions", "clauses") };
  rd.subs.clauses();
  await flush(30);
  rd.pick("cl_01");
  assert.ok(!insp(rd, "rd-insp").includes("Counsel review of \u00a71.4 definition change"));
});

test("sample links that answer late never land on live rows", async () => {
  const records = { threads: [{ id: "thr_1", title: "Vendor MSA renewal review" }], outcomes: [{ id: "out_1", title: "Q1 vendor renewals signed" }] };
  const h = await mount("contract_register", { records, slots: { register: { items: liveOf("contract_register", "register"), fail: "unavailable" } }, holdCalls: true });
  await flush(20);
  assert.ok(h.held.length > 0, "the sample's link lookups are still out");
  delete h.slots.register.fail;
  await h.after(1000);
  assert.ok(saysLive(h));
  h.held.splice(0).forEach((go) => go());
  await flush(30);
  h.pick("AGR-104");
  assert.ok(!insp(h, "cr-insp").includes("Vendor MSA renewal review"), "a late sample answer is dropped");
});

test("review grid: a passage with no reading of its own cannot be said to govern; one Verified line in History", async () => {
  const items = liveOf("review_grid", "answers");
  const c = items.find((r) => r.id === "ans_14").cells;
  delete c.quote_answer; delete c.alt_answer;
  const h = await mount("review_grid", { slots: { answers: { items } } });
  await flush(20);
  h.pick("ans_14");
  assert.ok(h.btn("\u00a79.2 \u00b7 p.12 governs").disabled && h.btn("DPA \u00a77.4 \u00b7 p.6 governs").disabled);
  h.pick("ans_04");
  h.act("Verify");
  await flush(30);
  h.pick("ans_04");
  assert.deepEqual(Array.from(h.timelines.at(-1).events, (e) => e.title).filter((t) => /^Verified/.test(t)), ["Verified"], "one Verified line in History");
});

/* ---------------- The craft pass: state in words, a real redline, a date basis, nothing hidden in a brief ---------------- */
test("legal: a state is a word and an icon, never a badge: no View fills, rings or shadows one of its own, nor draws a rule beside a callout", () => {
  for (const slug of Object.keys(VIEWS)) {
    const css = /<style>([\s\S]*)<\/style>/.exec(ownOf(read(slug, "index.html")))[1];
    assert.ok(!/--u-(fault|warn|info|merged|ok)\b/.test(css), `${slug}: a tone is said by data-tone, never by a rule of its own`);
    assert.ok(!/box-shadow|border-inline-start:\s*2px|(?:^|[;{\s])border:\s*1px/.test(css), `${slug}: no ring, shadow or side rule`);
  }
});

/** Each state's tone and icon, as the retrofit's blueprint has them: red is a date passed, a text gone or two that disagree. */
test("legal, kit 3: what is behind is amber, what is broken red, what waits blue; each with its icon and its word", async () => {
  const items = liveOf("contract_register", "register");
  const cr = await mount("contract_register");
  await flush();
  const at = (id) => { const row = cr.row(id), i = row.querySelector("pill-icon"); return [row.querySelector(".sk-w").textContent, i.getAttribute("data-tone"), i.getAttribute("name"), i.getAttribute("label")]; };
  assert.deepEqual(at("AGR-104"), ["Reopened", "warn", "alert-triangle", "Reopened"]);
  assert.deepEqual(at("AGR-109"), ["In 4 days", "warn", "clock", "In 4 days"]);
  assert.deepEqual(at("AGR-112"), ["To confirm", "info", "eye", "To confirm"]);
  assert.deepEqual(at("AGR-101"), ["Window closed", "muted", "minus-circle", "Window closed"]);
  // A date passed with something still to confirm is red: 1 Mar 2020 is behind any day this runs on.
  Object.assign(items.find((r) => r.id === "AGR-112").cells, { term_end: "2020-03-31", notice_on: "2020-03-01" });
  const live = await mount("contract_register", { slots: { register: { items } } });
  await flush(20);
  assert.equal(live.row("AGR-112").querySelector("pill-icon").getAttribute("data-tone"), "fault");
  const rd = await mount("redline_decisions");
  await flush();
  const sign = (id) => { const { icon } = rd.row(id); return [icon.label, icon.tone, icon.name]; };
  assert.deepEqual([sign("cl_02"), sign("cl_01"), sign("cl_04"), sign("cl_09")], [["Reopened", "warn", "alert-triangle"], ["Open", "info", "clock"], ["Deleted", "fault", "alert-circle"], ["Match needed", "fault", "alert-circle"]]);
  assert.deepEqual(JSON.parse(JSON.stringify(rd.ui.groupedLists[0].groups.map((g) => [g.label, g.rows.length]))), [["Reopened", 2], ["Open", 4], ["Decided", 3]]);
});

test("review grid, kit 3: a conflict alone is tinted; Back on one pane goes to the cell it came from; its filters leave the rest in place, quiet", async () => {
  const h = await mount("review_grid", { width: 834 });
  await flush();
  const tinted = h.doc.querySelectorAll(".rg-cell").filter((c) => !c.hasAttribute("data-fine"));
  assert.deepEqual(tinted.map((c) => [c.getAttribute("data-state"), c.getAttribute("data-tone")]), [["conflict", "fault"], ["conflict", "fault"]]);
  h.pick("ans_04");
  h.doc.getElementById("rg-back").focus();
  h.ui.splitPanes[0].opts.onBack();
  await flush();
  assert.equal(h.doc.activeElement.getAttribute("data-id"), "ans_04");
  h.ui.tabs[0].pick("verified");
  assert.equal(h.ids().length, 36);
  assert.ok(h.doc.querySelectorAll('.rg-cell[data-state="unverified"]').every((c) => c.hasAttribute("data-dim") && c.hasAttribute("data-fine")));
});

test("legal, kit 3: each opens on the member's tab, and a section left out of its settings is not drawn", async () => {
  const none = { ready() {}, toast() {}, store: { get: async () => null, set: async () => null } };
  for (const [slug, start, gone, box] of [["review_grid", "conflict", "Details", "rg-insp"], ["contract_register", "reopened", "Terms", "cr-insp"], ["redline_decisions", "reopened", "Positions", "rd-insp"]]) {
    const { doc, ui } = await runBundle(read(slug, "index.html").replace('{"v":1,', `{"v":1,"values":{"start":"${start}","sections":[]},`), none);
    await flush(30);
    assert.equal(ui.tabs.find((t) => /^(rg|cr|rd)-tabs$/.test(t.el.id)).active, start, slug);
    const heads = doc.getElementById(box).querySelectorAll(".u-isec-t").map((t) => t.textContent);
    assert.ok(heads.length > 0 && !heads.includes(gone), `${slug}: ${heads}`);
  }
});

test("review grid: a verified answer carries no word, an absence says Not found once, only a conflict is loud", async () => {
  const h = await mount("review_grid");
  await flush();
  const cell = (id) => h.doc.querySelectorAll("[data-id]").find((e) => e.getAttribute("data-id") === id);
  assert.equal(cell("ans_03").textContent, "12 months90 days' notice", "each clause its own line, no word once verified");
  assert.match(cell("ans_03").getAttribute("aria-label"), /12 months \u00b7 90 days' notice, Verified$/, "read out whole, with its state");
  assert.equal(cell("ans_10").textContent, "Not found");
  assert.equal(cell("ans_04").querySelectorAll(".rg-tok").map((t) => t.textContent).join(), "Unverified");
  assert.equal(cell("ans_14").querySelectorAll(".rg-tok").map((t) => t.getAttribute("data-tok")).join(), "conflict");
  assert.equal(h.doc.querySelectorAll('.rg-tok[data-tok="conflict"]').length, 2);
});

test("redline decisions: the words that went are struck, the words that came in underlined, and no text is lost", async () => {
  const h = await mount("redline_decisions");
  await flush();
  const marks = (id, tag) => { h.pick(id); return h.doc.getElementById("rd-insp").querySelectorAll(tag).map((e) => e.textContent); };
  assert.deepEqual([marks("cl_03", "del"), marks("cl_03", "ins")], [["twelve (12)"], ["six (6)"]]);
  assert.deepEqual([marks("cl_01", "del"), marks("cl_01", "ins")], [[",", "and any data derived from it"], ["and marked as confidential,"]]);
  h.pick("cl_01");
  assert.deepEqual(h.doc.getElementById("rd-insp").querySelectorAll(".rd-pt").map((e) => e.textContent), [","], "a lone comma is said by its ink: struck, it would read as a semicolon");
  for (const r of pkg("redline_decisions").sample.slots.clauses.items.filter((x) => x.cells.changed)) {
    h.pick(r.id);
    const lines = h.doc.getElementById("rd-insp").querySelectorAll(".u-diff-line").map((e) => e.textContent);
    assert.deepEqual(lines, [r.cells.ours, r.cells.theirs], `${r.id}: both drafts whole`);
  }
  // A deleted clause has no new line to draw, and its heading says which it is.
  h.pick("cl_04");
  assert.ok(h.doc.getElementById("rd-insp").querySelector(".u-diff-b").hasAttribute("data-blank"));
  assert.equal(h.diffs.at(-1).after.label, "v4 \u00b7 deleted");
  h.pick("cl_09");
  assert.equal(h.diffs.at(-1).after.label, "v4 \u00b7 not found");
});

test("contract register: confirming the stored date settles the Mismatch until the term, the days or the date change", async () => {
  const items = liveOf("contract_register", "register");
  const cells = items.find((r) => r.id === "AGR-101").cells;
  Object.assign(cells, { notice_on: "2026-11-28", notice_rule: "Three months before term end" });
  const h = await mount("contract_register", { slots: { register: { items } } });
  await flush(20);
  const row = () => h.doc.querySelectorAll("[data-id]").find((e) => e.getAttribute("data-id") === "AGR-101").textContent;
  const reread = async () => { h.subs.register(); await flush(30); h.pick("AGR-101"); };
  h.pick("AGR-101");
  assert.ok(row().includes("Mismatch"));
  h.selectPick = "2026-11-28";
  h.act("Confirm date");
  await flush(20);
  const to = h.patches().at(-1).input.cells;
  assert.equal(to.date_basis, "stored");
  await reread();
  assert.ok(!row().includes("Mismatch") && row().includes("28 Nov 2026"), "the date they chose, no fault word");
  const words = insp(h, "cr-insp");
  assert.ok(words.includes("Confirmed \u00b7 stored date") && words.includes("Stored 28 Nov 2026 \u00b7 Computed 30 Nov 2026"), "still says the two differ");
  assert.equal(h.btn("Confirm date"), null, "nothing left to confirm");
  for (const [k, v, was] of [["term_end", "2027-03-31", "2027-02-28"], ["notice_days", 60, 90], ["notice_on", "2026-11-27", "2026-11-28"]]) {
    cells[k] = v;
    await reread();
    assert.ok(row().includes("Mismatch"), `${k} changed: asked again`);
    cells[k] = was;
    await reread();
    assert.ok(!row().includes("Mismatch"), `${k} back: settled`);
  }
  // The computed date chosen instead is recorded as such.
  Object.assign(cells, { notice_on: "2026-11-27" });
  await reread();
  h.selectPick = "2026-11-30";
  h.act("Confirm date");
  await flush(20);
  assert.equal(h.patches().at(-1).input.cells.date_basis, "computed");
});

test("legal: what a brief carries is in the words the member sees: the passages, both drafts, what is still owed", async () => {
  const said = async (slug, id) => { const h = await mount(slug); await flush(); h.pick(id); h.act("Discuss"); await flush(); return h.briefs.at(-1).instruction; };
  const grid = await said("review_grid", "ans_14");
  assert.ok(grid.includes("\u00a79.2 \u00b7 p.12: \u201c") && grid.includes("DPA \u00a77.4 \u00b7 p.6: \u201c"));
  const line = await said("redline_decisions", "cl_03");
  assert.ok(line.includes("v3 \u00a78.2: Each party's liability") && line.includes("the six (6) months"));
  assert.ok((await said("redline_decisions", "cl_04")).endsWith("v4 \u00a78.3: no text"));
  const reg = await said("contract_register", "AGR-101");
  assert.ok(reg.includes("Still owed:\nAnnual service credit report \u00b7 Northbeam \u00b7 due 31 Jan 2027 \u00b7 Sch. 3 \u00b65"));
  assert.ok(!reg.includes("Q3 volume forecast"), "a done obligation is not owed");
});

test("legal: a redraw nobody asked for leaves the keyboard where it was, on the same row or control", async () => {
  // The focused node, looked for from the body down: a node a redraw dropped still names its old parent here.
  const held = (h) => h.doc.body.querySelectorAll("[data-id], button").includes(h.doc.activeElement);
  for (const [slug, id, box] of [["review_grid", "ans_14", "rg-insp"], ["contract_register", "AGR-104", "cr-insp"], ["redline_decisions", "cl_01", "rd-insp"]]) {
    for (const where of ["row", "control"]) {
      const h = await mount(slug);
      await flush(30);
      h.pick(id);
      // Redline's rows are the kit's own list, which keeps the keyboard over an update (its own test holds that).
      if (where === "row" && slug === "redline_decisions") continue;
      const find = () => (where === "row" ? h.row(id) : h.doc.getElementById(box).querySelectorAll(".u-btn").at(-1));
      const was = find();
      was.focus();
      assert.ok(h.timers.some((t) => t.ms === 1000), `${slug}: the unbound slot is read again after 1 s`);
      await h.after(1000);
      assert.notEqual(find(), was, `${slug} ${where}: drawn again`);
      assert.ok(held(h) && h.doc.activeElement === find(), `${slug} ${where}: still focused`);
    }
  }
  // An obligation opened from the keyboard keeps it; a control its own action takes away hands it to the row.
  const h = await mount("contract_register");
  await flush(30);
  h.pick("AGR-104");
  const ob = () => h.doc.getElementById("cr-insp").querySelectorAll(".cr-ob")[0];
  ob().focus();
  ob().click();
  assert.ok(ob().getAttribute("aria-expanded") === "true" && h.doc.activeElement === ob());
  const confirm = h.doc.querySelectorAll(".u-acts")[0].querySelectorAll(".u-btn")[1];
  assert.equal(confirm.textContent, "Confirm date");
  confirm.focus();
  confirm.click();
  await flush(30);
  assert.equal(h.btn("Confirm date"), null);
  assert.equal(h.doc.activeElement.getAttribute("data-id"), "AGR-104");
  assert.ok(held(h));
});

test("legal: a live cell may be a number or a boolean: every View still draws its rows and opens each one", async () => {
  for (const [slug, slot, ids, box] of [["review_grid", "answers", ["ans_04", "ans_14"], "rg-insp"], ["contract_register", "register", ["AGR-101", "AGR-104"], "cr-insp"], ["redline_decisions", "clauses", ["cl_01", "cl_02"], "rd-insp"]]) {
    for (const id of ids) for (const v of [72, true, null]) {
      const cells = liveOf(slug, slot).find((r) => r.id === id).cells;
      // `kind` says whose row it is and `q` which column it sits in: addresses, not words.
      for (const k of Object.keys(cells).filter((x) => x !== "kind" && x !== "q")) {
        const items = liveOf(slug, slot);
        items.find((r) => r.id === id).cells[k] = v;
        const h = await mount(slug, { slots: { [slot]: { items } } });
        await flush(20);
        const at = `${slug} ${id}.${k} = ${v}`;
        assert.ok(saysLive(h) && h.ids().includes(id), `${at}: drawn live`);
        h.pick(id);
        assert.ok(h.doc.getElementById(box).querySelectorAll(".u-acts").length, `${at}: opens`);
        h.act("Discuss");
      }
    }
  }
  const items = liveOf("review_grid", "answers");
  items.find((r) => r.id === "ans_06").cells.answer = 72;
  const h = await mount("review_grid", { slots: { answers: { items } } });
  await flush(20);
  assert.equal(h.doc.querySelectorAll("[data-id]").find((e) => e.getAttribute("data-id") === "ans_06").textContent, "72");
});

test("legal: what left Details is still said: the version on a phone, the passage that governs, a date still to confirm", async () => {
  const phone = await mount("review_grid", { width: 390 });
  await flush();
  phone.pick("ans_14");
  assert.match(phone.doc.querySelector(".sk-lead").textContent, /^MSA-0421 v4 \u00b7 /, "the detail's first line carries the version, on a phone too");
  const items = liveOf("review_grid", "answers");
  Object.assign(items.find((r) => r.id === "ans_14").cells, { state: "verified", governs: "alt", alt_quote: null });
  const h = await mount("review_grid", { slots: { answers: { items } } });
  await flush(20);
  h.pick("ans_14");
  assert.equal(h.doc.querySelectorAll(".rg-searched")[0].textContent, "DPA \u00a77.4 \u00b7 p.6", "the governing passage, never the overruled one");
  const reg = liveOf("contract_register", "register");
  Object.assign(reg.find((r) => r.id === "AGR-112").cells, { notice_days: 0, notice_on: "", date_state: "proposed" });
  const cr = await mount("contract_register", { slots: { register: { items: reg } } });
  await flush(20);
  cr.pick("AGR-112");
  assert.equal(cr.doc.querySelectorAll(".cr-big")[0].textContent, "No noticeTo confirm");
  cr.pick("AGR-118");
  assert.equal(cr.doc.querySelectorAll(".cr-big")[0].textContent, "No renewal", "said once");
});
