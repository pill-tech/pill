// Customer Support & Success built-in Views (`itm_01MACVZNBXJR8HYCGFM3M825KY`, wiki `niches/views-pass3-group-b`,
// `niches/customer-support`): Customer Issues, Account Review, Escalations and Answer Gaps, each a stock View package
// under `pill/crates/hub/stock_views/customer_support/<slug>/` (manifest.json, index.html, sample.json).
//
// Held here: each manifest's closed schema (spec 2, kit 2, project scope, frozen F2 contracts with a project_store
// fallback, an approved icon); each bundle passing the kit's lint with nothing found and carrying its sample.json
// inline, verbatim; the shared runtime identical in all four; the sample data adding up; and each bundle run end to end
// on a small DOM: every row drawn, every inspector opened and every action in it pressed, nothing drawn as undefined,
// NaN or null, each `pill.discuss` brief inside the bridge's caps and each CSV square.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { HEvent, SAMPLE_NOW, runBundle } from "./stock-view-harness.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../../../crates/hub/stock_views/customer_support");
const CONTRACTS_RS = resolve(HERE, "../../../crates/proto/src/view_contracts.rs");
const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");
const { DISCUSS_MOST, CONTRACT_SLOT } = await load("sidebar-pages/types");

const VIEWS = {
  customer_issues: { title: "Customer Issues", nouns: "issues", contracts: ["storage.table@1", "work.items@1", "comms.inbox@1"] },
  account_review: { title: "Account Review", nouns: "accounts", contracts: ["storage.table@1", "crm.pipeline@1"] },
  escalations: { title: "Escalations", nouns: "escalations", contracts: ["storage.table@1", "comms.inbox@1", "work.items@1"] },
  answer_gaps: { title: "Answer Gaps", nouns: "topics", contracts: ["storage.table@1"] },
};
const KEYS = ["spec", "template_id", "template_version", "niche", "title", "icon", "scope", "layout", "kit", "contracts", "workflow_id", "summary"];
const SLOT_KEYS = ["slot", "contract", "mode", "optional", "fallback"];
/** The shared slots each View joins (read only once its own table is live). */
const JOINED = { customer_issues: ["work_items", "reports"], account_review: ["accounts"], escalations: ["cases", "tasks"], answer_gaps: [] };

const read = (slug, file) => readFileSync(join(ROOT, slug, file), "utf8");
const pkg = (slug) => ({ manifest: JSON.parse(read(slug, "manifest.json")), html: read(slug, "index.html"), sample: JSON.parse(read(slug, "sample.json")) });
const scriptOf = (html) => {
  const all = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  assert.equal(all.length, 1, "one inline script");
  return all[0][1];
};

/** The frozen F2 catalog as the hub declares it: each contract, and whether it offers a write. */
const catalog = (() => {
  const rs = readFileSync(CONTRACTS_RS, "utf8");
  const body = rs.slice(rs.indexOf("pub static STARTER_CONTRACTS"), rs.indexOf("];", rs.indexOf("pub static STARTER_CONTRACTS")));
  const out = new Map();
  for (const m of body.matchAll(/contract: "([a-z.]+@\d+)"[\s\S]*?ops: &\[([^\]]*)\]/g)) out.set(m[1], /write\(/.test(m[2]));
  return out;
})();

test("the niche holds exactly its four Views, each a manifest, a bundle, its sample and its settings' ids", () => {
  assert.deepEqual(readdirSync(ROOT).sort(), Object.keys(VIEWS).sort());
  for (const slug of Object.keys(VIEWS)) assert.deepEqual(readdirSync(join(ROOT, slug)).sort(), ["customize.ids.json", "index.html", "manifest.json", "sample.json"], slug);
  assert.equal(catalog.size, 8, "the frozen catalog reads as eight majors");
});

test("each manifest is the closed spec-2 shape: project scope, kit 3, frozen contracts falling back to the project store", () => {
  const ids = new Set();
  for (const [slug, want] of Object.entries(VIEWS)) {
    const { manifest: m } = pkg(slug);
    assert.deepEqual(Object.keys(m), KEYS, `${slug}: keys, in order`);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 3);
    assert.equal(m.template_id, `customer_support.${slug}`);
    // A changed bundle is a new version, or a View already made of it is never offered the change.
    assert.equal(m.template_version, "2.0.0");
    assert.equal(m.niche, "customer_support");
    assert.equal(m.title, want.title);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout), `${slug}: layout`);
    assert.ok(ICON_NAMES.includes(m.icon), `${slug}: icon ${m.icon} is an approved View icon`);
    assert.match(m.workflow_id, /^customer_support\.[a-z_]+$/);
    assert.ok(typeof m.summary === "string" && m.summary.length >= 40 && m.summary.length <= 160 && !m.summary.includes("\n"), `${slug}: summary is one line of at most 160 characters, as the hub holds it`);
    assert.ok(!ids.has(m.template_id));
    ids.add(m.template_id);
    assert.deepEqual(m.contracts.map((c) => c.contract), want.contracts, `${slug}: contracts`);
    const slots = new Set();
    m.contracts.forEach((c, i) => {
      assert.deepEqual(Object.keys(c), SLOT_KEYS, `${slug} slot ${i}: keys`);
      assert.match(c.slot, CONTRACT_SLOT);
      assert.ok(!slots.has(c.slot), `${slug}: slot ${c.slot} once`);
      slots.add(c.slot);
      assert.ok(catalog.has(c.contract), `${slug}: ${c.contract} is a frozen F2 contract`);
      assert.ok(c.mode === "read_only" || c.mode === "read_write");
      if (c.mode === "read_write") assert.ok(catalog.get(c.contract), `${slug}: ${c.contract} offers a write for read_write`);
      assert.equal(c.fallback, "project_store");
      assert.equal(c.optional, i > 0, `${slug}: the View's own slot is required, the joins optional`);
      if (i === 0) assert.deepEqual([c.contract, c.mode], ["storage.table@1", "read_write"], `${slug}: its own table (kept per View) decides live`);
      else assert.equal(c.mode, "read_only", `${slug}: a shared slot is only joined`);
    });
  }
});

test("each bundle passes the kit's lint with nothing found, and holds none of the banned marks", () => {
  for (const slug of Object.keys(VIEWS)) {
    const { html } = pkg(slug);
    assert.deepEqual(lintPage(html, { kit: 3 }), [], slug);
    assert.match(html, /^<script type="application\/json" id="pill-customize">[^<]*<\/script>\n<main class="u-page u-wb sk cs" id="cs" data-layout="full" data-view="customer_support\.[a-z_]+">/);
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|position:\s*fixed|\d+d?vh\b|orange/i, slug);
    assert.doesNotMatch(html, /border-radius:\s*50%/, `${slug}: no round marks (no status dots)`);
    assert.doesNotThrow(() => new vm.Script(scriptOf(html)), slug);
  }
});

test("each bundle carries its sample.json between the sample markers, verbatim, and bakes in no record id", () => {
  for (const slug of Object.keys(VIEWS)) {
    const { html, sample } = pkg(slug);
    const m = /^var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;$/m.exec(scriptOf(html));
    assert.ok(m, `${slug}: var SAMPLE = /*sample:begin*/…/*sample:end*/;`);
    assert.deepEqual(JSON.parse(m[1]), sample, `${slug}: inline sample is sample.json`);
    assert.doesNotMatch(html, /\b(thr|out|prj|itm|spg|del)_[0-9A-HJKMNP-TV-Z]{20,}/, `${slug}: no record id`);
    assert.ok(sample.links && sample.links.discussion && sample.links.outcome, `${slug}: links named by title`);
    assert.match(scriptOf(html), /pill\.call\("record\.rows", q\)/, `${slug}: links found by title`);
  }
});

test("each bundle reads and writes only its declared slots, through pill.contract.call, and hands off with pill.discuss", () => {
  for (const slug of Object.keys(VIEWS)) {
    const { html, manifest } = pkg(slug);
    const s = scriptOf(html);
    const slots = manifest.contracts.map((c) => c.slot);
    const main = /\bslot: "([a-z_]+)"/.exec(s)?.[1];
    assert.equal(main, slots[0], `${slug}: lists its first slot`);
    for (const m of s.matchAll(/pill\.contract\.call\("([a-z_]+)"/g)) assert.ok(slots.includes(m[1]), `${slug}: ${m[1]} is declared`);
    assert.match(s, /pill\.contract\.call\(slot, "list", input\)/);
    assert.match(s, /readAll\(V\.slot\)\.then/, `${slug}: its own slot is read first`);
    assert.match(s, /\{ limit: 100, cursor: cursor \} : \{ limit: 100 \}/);
    assert.doesNotMatch(s, /limit: (?!100\b)\d+/, `${slug}: no list above 100`);
    assert.match(s, /pill\.discuss\(briefOf\(V\.brief\(r\)\)\)/, `${slug}: every brief clipped to the bridge's caps`);
    const writes = [...s.matchAll(/(?:\bop: |writeRow\("[a-z_]+", [^,]+, [^,]+, )"([a-z_]+)"/g)].map((m) => m[1]);
    for (const m of s.matchAll(/writeRow\("([a-z_]+)"/g)) assert.ok(slots.includes(m[1]), `${slug}: writes ${m[1]}, a declared slot`);
    for (const op of writes) assert.ok(["set_state", "patch"].includes(op), `${slug}: ${op}`);
    assert.match(s, /writeRow\(V\.slot, write\.id \|\| r\.id, write\.rev \|\| r\.rev, "patch", \{ cells: write\.cells \}/, `${slug}: actions patch cells on its own table`);
    assert.equal(manifest.contracts[0].mode, "read_write", `${slug}: writes need read_write`);
  }
});

test("the four Views share one runtime, word for word", () => {
  const core = Object.keys(VIEWS).map((slug) => {
    const s = scriptOf(pkg(slug).html);
    const at = s.indexOf("/* ---- the runtime every support View shares");
    assert.ok(at > 0, slug);
    return s.slice(at);
  });
  for (const c of core.slice(1)) assert.equal(c, core[0]);
  // Their style too, up to what a View adds of its own (its clocks, the matrix, or an ink), said last.
  const css = Object.keys(VIEWS).map((slug) => /<style>([\s\S]*?)<\/style>/.exec(pkg(slug).html)[1].split(/\n\/\* (?:Its clocks|Answer Gaps' own|Customer Issues' own)|\n$/)[0]);
  for (const c of css.slice(1)) assert.equal(c, css[0]);
});

test("the sample data adds up to what each View's summary strip says", () => {
  const ci = pkg("customer_issues").sample.rows;
  assert.equal(ci.length, 9);
  assert.equal(ci.reduce((n, r) => n + r.customers.length, 0), 28, "28 reports");
  const owed = ci.flatMap((r) => (r.state === "Fix shipped" ? r.customers.filter((c) => !c.updated) : []));
  assert.equal(owed.length, 5, "5 customers owed an update");
  assert.equal(ci.filter((r) => r.state === "Fix shipped").every((r) => r.shipped && r.release), true);
  assert.equal(new Set(ci.flatMap((r) => r.customers.map((c) => c.case))).size, 28, "each case once");

  const ar = pkg("account_review").sample;
  const today = Date.parse(`${ar.as_of}T00:00:00Z`) / 864e5;
  const days = (r) => (r.notice ? Date.parse(`${r.notice}T00:00:00Z`) / 864e5 - today : null);
  assert.equal(ar.rows.length, 10);
  assert.equal(ar.rows.filter((r) => days(r) !== null && days(r) >= 0 && days(r) <= 30).length, 4, "4 notices within 30 days");
  assert.equal(ar.rows.flatMap((r) => r.milestones.filter((m) => m.state === "Missed")).length, 2, "2 missed milestones");
  assert.ok(ar.rows.every((r) => !r.notice || r.renewal > r.notice), "notice before renewal");

  const es = pkg("escalations").sample.rows;
  assert.equal(es.length, 11);
  assert.equal(es.filter((r) => r.stage === "Awaiting acceptance").length, 4);
  assert.ok(es.filter((r) => r.stage === "Awaiting acceptance").every((r) => r.proposed && !r.accepted_at), "awaiting: proposed, not accepted");
  assert.ok(es.filter((r) => r.stage !== "Awaiting acceptance").every((r) => r.accepted_at && !r.proposed), "accepted: no open proposal");
  assert.ok(es.filter((r) => r.clock === "Paused").every((r) => r.stage === "Waiting externally" && r.waiting_on && r.deadline_at === null), "a paused clock runs no deadline");

  const ag = pkg("answer_gaps").sample;
  const state = (r, c) => (!c.answer ? (c.cases > 0 ? "Missing" : "No cases") : !c.reviewed ? "Unreviewed" : c.base !== r.current ? "Outdated" : "Current");
  assert.equal(ag.rows.length, 8);
  assert.ok(ag.rows.every((r) => r.cells.map((c) => c.loc).join() === ag.locales.join()), "one cell per language, in order");
  const cells = ag.rows.flatMap((r) => r.cells.map((c) => [state(r, c), c.cases]));
  assert.equal(cells.filter(([s]) => s === "Missing").length, 6);
  assert.equal(cells.filter(([s]) => s === "Outdated").length, 6);
  assert.equal(cells.filter(([s]) => s === "Missing" || s === "Outdated" || s === "Unreviewed").reduce((n, [, c]) => n + c, 0), 81, "81 cases on gaps");
});

/** What the kit stand-ins of a run were asked, by its document: Answer Gaps' phone list is the kit's own. */
const UI = new WeakMap();
const lineList = (doc) => (doc.getElementById("cs-groups")?.hidden === false ? UI.get(doc).groupedLists[0] : null);
/** The rows a View shows, by id: its own, or a grouped list's. */
const rowIds = (doc) => lineList(doc)?.groups.flatMap((g) => g.rows.map((r) => r.id)) ?? doc.getElementById("cs-list").querySelectorAll(".cs-row").map((r) => r.getAttribute("data-id"));
/** Opens a row as a person does. */
const openRow = (doc, id) => (lineList(doc) ? lineList(doc).select(id) : doc.querySelector(`.cs-row[data-id="${id}"]`).click());
/** The tab a search or a filter stands at, and one pressed. */
const tabsOf = (doc) => UI.get(doc).tabs[0];
const typed = (doc, words) => {
  const q = doc.getElementById("cs-q");
  q.value = words;
  q.dispatchEvent(new HEvent("input"));
};

/**
 * Runs a bundle at `width` against a fake `pill`; returns its document, what it handed Pill and what went wrong.
 * `slot(call)` answers each `pill.contract.call` (`{ slot, op, input, opts }`); by default every list is empty. A list
 * above 100 rows is refused as the hub refuses it (`invalid`), and said wrong.
 */
async function run(html, width, slot = () => ({ ok: true, data: { items: [], next: null }, rev: "g1" }), opts = {}) {
  const said = { briefs: [], csv: [], ready: 0, calls: [], rows: [], toasts: [], wrong: [], listeners: [], selects: [], confirms: [], menus: [], stores: [], timers: [] };
  const pill = {
    ready: () => said.ready++,
    toast: (m) => said.toasts.push(m),
    discuss: (b) => (said.briefs.push(b), Promise.resolve()),
    open: () => Promise.resolve(),
    menu: (items) => {
      const all = items.filter((i) => i !== "-");
      said.menus.push(all);
      if (all.some((i) => i.id.length > 80 || i.label.length > 80)) said.wrong.push("a menu label over 80");
      return opts.menu ? opts.menu(all) : (all.find((i) => !i.disabled && !i.checked && i.id !== "copy" && i.id !== "csv")?.id ?? null);
    },
    select: (o) => (said.selects.push(o), (o.title ?? "").length > 120 && said.wrong.push("a select title over 120"), Promise.resolve(opts.choose ? opts.choose(o) : o.options.at(-1)?.id ?? null)),
    confirm: (o) => (said.confirms.push(o), o.title.length > 120 && said.wrong.push("a confirm title over 120"), Promise.resolve(true)),
    store: {
      get: (k, o) => (said.stores.push(["get", k, o]), opts.storeGet ? opts.storeGet(k, o) : Promise.resolve(null)),
      set: (k, v, o) => (said.stores.push(["set", k, o]), JSON.stringify(v), Promise.resolve(true)),
    },
    export: { csv: (o) => (said.csv.push(o), Promise.resolve()) },
    clipboard: { write: () => Promise.resolve(true) },
    call: (name, q) => (said.rows.push([name, q.collection, q.limit]), Promise.resolve({ tool: name, read: true, answer: { rows: opts.records ? opts.records(q) : [{ id: "x1", title: "Not this one" }], next_cursor: null } })),
    contract: {
      call: (s, op, input, opts) => {
        const c = { slot: s, op, input: JSON.parse(JSON.stringify(input ?? {})), opts: JSON.parse(JSON.stringify(opts ?? {})) };
        said.calls.push(c);
        if (op === "list" && !(Number.isInteger(c.input.limit) && c.input.limit >= 1 && c.input.limit <= 100)) {
          said.wrong.push(`a list of ${c.input.limit} rows (the most is 100)`);
          return Promise.resolve({ ok: false, code: "invalid" });
        }
        return Promise.resolve(slot(c));
      },
      subscribe: (s, f) => (said.listeners.push([s, f]), () => {}),
    },
    ui: {
      timeline: (el, o) => {
        for (const ev of o.events) {
          if (!ev.id || !ev.at || !ev.title) said.wrong.push(`a history event without id, time or title: ${JSON.stringify(ev)}`);
          const li = el.ownerDocument.createElement("li");
          li.textContent = `${ev.at} ${ev.title} ${ev.detail ?? ""}`;
          el.append(li);
        }
        return { update() {} };
      },
    },
  };
  // Timers are held, never fired on their own: a test fires one (`said.timers`, each `[fn, ms]`) when it means to.
  const { doc, ui } = await runBundle(html, pill, { width, narrow: width < 860, clock: { now: () => SAMPLE_NOW, set: (fn, ms) => said.timers.push([fn, ms]), clear() {} } });
  UI.set(doc, ui);
  await new Promise((r) => setTimeout(r, 10));
  return { doc, said };
}
const settle = () => new Promise((r) => setTimeout(r, 2));
const BAD = /undefined|NaN|\bnull\b|\[object/;
const lists = (said) => said.calls.filter((c) => c.op === "list");
const writes = (said) => said.calls.filter((c) => c.op !== "list");
function briefFits(b) {
  assert.ok(b.title && b.title.length <= DISCUSS_MOST.title, `brief title: ${b.title}`);
  for (const k of ["subject", "kind", "instruction", "prompt", "context"]) if (b[k] !== undefined) assert.ok(b[k].length > 0 && b[k].length <= DISCUSS_MOST[k], `brief ${k} within ${DISCUSS_MOST[k]}`);
  assert.ok((b.facts ?? []).length <= DISCUSS_MOST.facts, "at most 12 facts");
  for (const [k, v] of b.facts ?? []) assert.ok(k && v && k.length <= DISCUSS_MOST.fact && String(v).length <= DISCUSS_MOST.fact, `fact ${k}`);
  assert.doesNotMatch(JSON.stringify(b), BAD, "a brief names nothing undefined");
}

for (const slug of Object.keys(VIEWS)) {
  for (const width of [1440, 390]) {
    test(`${slug} at ${width}px: every row, every inspector and every action draws real words`, async () => {
      const { html, sample, manifest } = pkg(slug);
      const { doc, said } = await run(html, width);
      const $ = (id) => doc.getElementById(id);
      assert.equal(said.ready, 1, "pill.ready() once");
      assert.deepEqual(lists(said).map((c) => [c.slot, c.input]), [[manifest.contracts[0].slot, { limit: 100 }]], "reads its first slot once, 100 at a time; an empty slot leaves the sample");
      assert.deepEqual(said.listeners.map((l) => l[0]), JOINED[slug].concat([]).length ? [manifest.contracts[0].slot].concat(JOINED[slug]) : [manifest.contracts[0].slot], "follows its slots even while they are empty");
      assert.deepEqual(said.rows.map((r) => r[1]).sort(), ["outcomes", "threads"], "looks for its discussion and outcome by title");
      assert.ok(said.rows.every((r) => r[0] === "record.rows" && r[2] === 100));
      assert.equal($("cs-insp").querySelector(".u-insp-links"), null, "no Linked in Pill rows when no title matches");
      assert.equal(rowIds(doc).length, sample.rows.length);
      assert.equal(tabsOf(doc).opts.tabs.length, 4);
      assert.ok($("cs-src").textContent.startsWith("Sample"), "it says it shows sample data");
      assert.equal($("cs-attn").hasAttribute("hidden"), false, "one item waits on someone");
      assert.equal($("cs-split").hasAttribute("data-stack"), width < 860);
      const briefed = new Set();
      for (const id of sample.rows.map((r) => r.id)) {
        openRow(doc, id);
        const insp = $("cs-insp");
        assert.deepEqual([$("cs-title").tagName, $("cs-title").textContent.length > 3], ["H2", true], `${id}: an h2 title`);
        assert.equal(insp.querySelectorAll(".u-btn.pri").length, 1, `${id}: one primary action`);
        assert.equal(insp.querySelectorAll(".u-btn.pri")[0].textContent, "Discuss");
        assert.equal($("cs-back").getAttribute("aria-label"), `Back to all ${VIEWS[slug].nouns}`, `${id}: the phone's way back`);
        if (width < 860) assert.equal($("cs-split").getAttribute("data-show"), "detail", `${id}: a tap opens it on its own screen`);
        const before = said.briefs.length;
        for (const b of insp.querySelectorAll("button").filter((x) => x.id !== "cs-back")) {
          b.click();
          await settle();
        }
        if (said.briefs.slice(before).some((b) => b.subject && b.subject.startsWith(id))) briefed.add(id);
        assert.doesNotMatch($("cs-insp").textContent, BAD, `${id}: inspector after every action`);
      }
      assert.deepEqual([...briefed].sort(), sample.rows.map((r) => r.id).sort(), "every sample record hands Pill a brief naming it");
      for (const t of tabsOf(doc).opts.tabs) {
        tabsOf(doc).pick(t.id);
        assert.equal(rowIds(doc).length, t.count, `${t.label}: a tab filters to as many rows as it says`);
      }
      tabsOf(doc).pick("all");
      // The figures that are no tab, in the filter's menu: each filters to its rows, and says so.
      $("cs-sort").click();
      await settle();
      const [on] = said.menus.at(-1);
      if (on.id.startsWith("f:")) assert.ok((rowIds(doc).length > 0 || on.hint === "0") && $("cs-sort").getAttribute("aria-label") === `Sort and filter: ${on.label}`, on.label);
      $("cs-csv").click();
      await settle();
      assert.doesNotMatch($("cs-list").textContent + $("cs-attn").textContent + $("cs-src").textContent, BAD);
      for (const b of said.briefs) briefFits(b);
      assert.deepEqual(writes(said), [], "sample edits never reach the slot");
      assert.ok(said.csv.length > 0, "Export CSV hands Pill rows");
      for (const c of said.csv) assert.ok(c.rows.every((r) => r.length === c.rows[0].length), `${c.filename}: square`);
      assert.deepEqual(said.wrong, []);
    });
  }
}

/* ---- live: the View's own table holds rows ---- */
const OWN = {
  customer_issues: (i) => ({ kind: "issue", ref: `ENG-${9000 + i}`, title: i === 0 ? `Checkout fails for saved cards ${"x".repeat(300)}` : `Issue ${i}`, state: "Investigating", severity: "High", area: "Billing", owner: i % 2 ? "Dana Quill" : "Ola Park", work_item: i === 0 ? "w1" : null }),
  account_review: (i) => ({ kind: "account", ref: `AC-${700 + i}`, name: `Account ${i}`, owner: i % 2 ? "Dana Quill" : "Ola Park", plan: "Business", notice: "2027-03-01", renewal: "2027-04-01", account: i === 0 ? "deal1" : null }),
  escalations: (i) => ({ kind: "handoff", case: `CS-${60000 + i}`, subject: `Case ${i}`, account: "Atlas Freight", stage: "Awaiting acceptance", from: "Tier 1", to: "Billing", owner: "Lee Varga", proposed: "Ines Moro", requested_at: "2026-12-21T08:00Z", promise_at: "2026-12-30T12:00Z", deadline_at: "2026-12-31T12:00Z", clock: "Running", message: i === 0 ? "m1" : null, task: i === 0 ? "w1" : null }),
  answer_gaps: (i) => ({ topic: `Topic ${Math.floor(i / 2)}`, topic_id: `t${Math.floor(i / 2)}`, locale: i % 2 ? "DE" : "EN", cases: 3, answer: `KB-${i}`, base: "r2", current: "r2", reviewed: i % 2 === 0 }),
};
const own = (slug, from, n) => Array.from({ length: n }, (_, k) => ({ id: `row${from + k}`, rev: "1", cells: OWN[slug](from + k) }));
/** What the shared slots hold: rows of other Views and agents, and the one each View's first row names. */
const SHARED = {
  work_items: [{ id: "w1", rev: "3", title: "Saved card checkout bug", state: "in_progress" }, { id: "w2", rev: "1", title: "Unrelated task", state: "open" }],
  reports: [{ id: "m9", rev: "1", subject: "Unrelated message", received_at: "2026-12-21T07:00:00Z", state: "unread" }],
  cases: [{ id: "m1", rev: "1", subject: "Payroll export failing", received_at: "2026-12-21T07:00:00Z", state: "unread" }],
  tasks: [{ id: "w1", rev: "3", title: "Saved card checkout bug", state: "in_progress" }],
  accounts: [{ id: "deal1", rev: "1", title: "Account 0 renewal", stage_id: "stg1", amount_minor: "1250000", currency: "EUR" }],
};
const ok = (items, next = null) => ({ ok: true, data: { items, next }, rev: "g1" });

for (const slug of Object.keys(VIEWS)) {
  test(`${slug} live: its own table, 100 rows a page on data.next, no sample, joins by named ids, sticky through failed reads`, async () => {
    const { html, sample, manifest } = pkg(slug);
    const primary = manifest.contracts[0].slot;
    let down = new Set();
    const { doc, said } = await run(html, 1440, (c) => {
      if (down.has(c.slot)) return { ok: false, code: "unavailable" };
      if (c.op !== "list") return { ok: false, code: "denied" };
      if (c.slot !== primary) return ok(SHARED[c.slot] ?? []);
      return c.input.cursor === "p2" ? ok(own(slug, 100, 6)) : ok(own(slug, 0, 100), "p2");
    });
    const $ = (id) => doc.getElementById(id);
    assert.deepEqual(lists(said).filter((c) => c.slot === primary).map((c) => c.input), [{ limit: 100 }, { limit: 100, cursor: "p2" }]);
    assert.deepEqual(lists(said).filter((c) => c.slot !== primary).map((c) => c.slot).sort(), [...JOINED[slug]].sort(), "each join read once the View is live");
    assert.equal(said.ready, 1);
    const want = slug === "answer_gaps" ? 53 : 106;
    assert.equal(rowIds(doc).length, want, "every row of both pages");
    assert.ok($("cs-src").textContent.startsWith("Live"), $("cs-src").textContent);
    const all = doc.body.textContent;
    for (const r of sample.rows) assert.ok(!all.includes(r.id), `${r.id}: no sample row in live mode`);
    assert.ok(!all.includes("As of"), "no sample date in live mode");
    assert.ok(!/Unrelated/.test(all), "a shared row no own row names is never shown");
    assert.deepEqual(said.rows, [], "no sample link titles looked up in live mode");
    assert.doesNotMatch($("cs-list").textContent + $("cs-insp").textContent + $("cs-src").textContent, BAD);
    const joinedWord = { customer_issues: /Saved card checkout bug/, account_review: /12,500 EUR/, escalations: /Saved card checkout bug/ }[slug];
    if (joinedWord) {
      openRow(doc, "row0");
      assert.match($("cs-insp").textContent, joinedWord, "the row joins the shared row it names");
    }
    // Invariant 9: a join that fails keeps its last rows; the own table failing keeps the View live with its rows.
    for (const slot of [...JOINED[slug], primary]) {
      down = new Set([slot]);
      said.listeners.find((l) => l[0] === slot)[1]({ seq: 1, kind: "invalidate" });
      await settle();
      assert.equal(rowIds(doc).length, want, `${slot} down: rows kept`);
      assert.ok($("cs-src").textContent.startsWith("Live"), `${slot} down: never back to the sample`);
      if (joinedWord) {
        openRow(doc, "row0");
        assert.match($("cs-insp").textContent, joinedWord, `${slot} down: the joined row is kept`);
      }
    }
    for (const id of rowIds(doc).slice(0, 8)) {
      openRow(doc, id);
      $("cs-insp").querySelector(".u-btn.pri").click();
      await settle();
    }
    assert.ok(said.briefs.length >= 8);
    for (const b of said.briefs) briefFits(b);
    assert.deepEqual(said.wrong, []);
  });

  test(`${slug}: shared slots full of other rows never make it live while its own table is empty`, async () => {
    const { html, sample, manifest } = pkg(slug);
    const primary = manifest.contracts[0].slot;
    const { doc, said } = await run(html, 1440, (c) => (c.slot === primary ? ok([]) : ok(SHARED[c.slot] ?? [{ id: "x", rev: "1", title: "Other" }])));
    assert.ok(doc.getElementById("cs-src").textContent.startsWith("Sample"));
    assert.equal(rowIds(doc).length, sample.rows.length);
    assert.deepEqual(lists(said).map((c) => c.slot), [primary], "no shared slot read while the View shows its sample");
    // A shared slot's event re-reads only the own table; still the sample.
    for (const l of said.listeners.filter((x) => x[0] !== primary)) l[1]({ seq: 2, kind: "invalidate" });
    await settle();
    assert.ok(doc.getElementById("cs-src").textContent.startsWith("Sample"));
    assert.deepEqual([...new Set(lists(said).map((c) => c.slot))], [primary]);
  });
}

test("customer_issues live writes: a patch of the row's own cells, a fresh key each time, its read revision; taken only when ok", async () => {
  const { html } = pkg("customer_issues");
  const answers = [];
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(own("customer_issues", 0, 3)) : ok([])) : answers.shift()));
  const $ = (id) => doc.getElementById(id);
  const stateBtn = () => $("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent.startsWith("State"));
  openRow(doc, "row0");
  assert.deepEqual($("cs-acts").querySelectorAll(".u-btn").map((b) => b.textContent), ["Discuss", "Assign", "State"]);
  answers.push({ ok: true, data: null, rev: "2" });
  stateBtn().click();
  await settle();
  let w = writes(said);
  assert.equal(w.length, 1);
  assert.deepEqual([w[0].slot, w[0].op], ["issues", "patch"], "its own table, patched");
  assert.deepEqual(w[0].input, { id: "row0", cells: { state: "Fix in progress" } });
  assert.equal(w[0].opts.expectedRev, "1");
  assert.ok(w[0].opts.key && w[0].opts.key !== "row0" && !w[0].opts.key.includes("@"), "a fresh key, never the row's id");
  assert.match($("cs-insp").textContent, /Moved to Fix in progress/);
  const listsBefore = lists(said).length;
  answers.push({ ok: false, code: "conflict" });
  stateBtn().click();
  await settle();
  w = writes(said);
  assert.equal(w.length, 2);
  assert.equal(w[1].opts.expectedRev, "2", "the revision the last write answered");
  assert.notEqual(w[1].opts.key, w[0].opts.key, "a new key per intent");
  assert.ok(lists(said).length > listsBefore, "a conflict re-reads through the one reload");
  assert.ok(said.toasts.some((t) => /changed elsewhere/.test(t)));
  answers.push({ ok: false, code: "unknown_outcome" });
  openRow(doc, "row1");
  stateBtn().click();
  await settle();
  assert.ok(said.toasts.includes("May have saved \u00b7 reloading"));
  assert.ok(!said.toasts.some((t) => /not changed|not saved/.test(t)));
  answers.push({ ok: false, code: "denied" });
  openRow(doc, "row2");
  stateBtn().click();
  await settle();
  assert.ok(said.toasts.some((t) => /not changed/.test(t)));
  assert.ok(!said.toasts.some((t) => /not allowed/.test(t)), "a Cancel is not called a refusal");
  assert.doesNotMatch($("cs-insp").textContent, /Moved to/);
  assert.equal(new Set(writes(said).map((x) => x.opts.key)).size, writes(said).length, "every key once");
  for (const x of writes(said)) for (const v of Object.values(x.input.cells)) assert.ok(v === null || ["string", "number", "boolean"].includes(typeof v), "scalar cells only");
  assert.deepEqual(said.wrong, []);
});

test("customer_issues live: marking a customer told patches that report's own row at its revision", async () => {
  const { html } = pkg("customer_issues");
  const rows = [
    { id: "i1", rev: "4", cells: { kind: "issue", ref: "ENG-77", title: "Export cut short", state: "Fix shipped", shipped: "2026-12-20", release: "5.1.0", severity: "High", area: "Reports", owner: "Ola Park" } },
    { id: "rp1", rev: "2", cells: { kind: "report", issue: "i1", case: "CS-1", account: "Harbor Dental Group", channel: "Email", reported: "Dec 18", updated: false } },
  ];
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(rows) : ok([])) : { ok: true, data: null, rev: "3" }));
  const $ = (id) => doc.getElementById(id);
  openRow(doc, "i1");
  assert.match($("cs-insp").textContent, /Update owed/);
  $("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === "Mark updated").click();
  await settle();
  const w = writes(said);
  assert.equal(w.length, 1);
  assert.equal(w[0].input.id, "rp1");
  assert.equal(w[0].opts.expectedRev, "2");
  assert.equal(w[0].input.cells.updated, true);
  assert.match(w[0].input.cells.update_at, /^\d{4}-\d{2}-\d{2}$/, "a real date, never Just now");
  assert.doesNotMatch($("cs-insp").textContent, /Update owed/);
  assert.deepEqual(said.wrong, []);
});

test("answer_gaps live: marking a language reviewed patches its own row with scalar cells", async () => {
  const { html } = pkg("answer_gaps");
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? ok(own("answer_gaps", 0, 4)) : { ok: true, data: null, rev: "2" }));
  const $ = (id) => doc.getElementById(id);
  openRow(doc, "t0");
  const mark = $("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === "Mark reviewed");
  assert.ok(mark, "the unreviewed German row offers Mark reviewed");
  mark.click();
  await settle();
  const w = writes(said);
  assert.equal(w.length, 1);
  assert.deepEqual([w[0].slot, w[0].op], ["answers", "patch"]);
  assert.deepEqual(w[0].input, { id: "row1", cells: { reviewed: true } });
  assert.equal(w[0].opts.expectedRev, "1");
  assert.ok(w[0].opts.key && w[0].opts.key !== "row1");
  assert.match($("cs-insp").textContent, /German marked reviewed/);
  assert.deepEqual(said.wrong, []);
});

/* ---- Step 4 regressions (Review 1 #47205, audit #47359) ---- */
const SAMPLE_PEOPLE = ["R. Okafor", "M. Lindqvist", "A. Haddad", "J. Moreno", "C. Dubois", "S. Patel", "D. Ibrahim", "K. Osei", "M. Ferreira"];

for (const [slug, label, slot] of [["customer_issues", "Assign", "issues"], ["account_review", "Owner", "review"]]) {
  test(`${slug} live: ${label} offers only the owners the live rows name, never the sample's people`, async () => {
    const { html } = pkg(slug);
    const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === slot ? ok(own(slug, 0, 3)) : ok([])) : { ok: true, data: null, rev: "2" }));
    openRow(doc, "row0");
    doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === label).click();
    await settle();
    const offered = JSON.parse(JSON.stringify(said.selects.at(-1).options.map((o) => o.label)));
    assert.deepEqual(offered, ["Dana Quill"], "the other live owner, nobody else");
    for (const p of SAMPLE_PEOPLE) assert.ok(!JSON.stringify(said.selects).includes(p) && !JSON.stringify(writes(said)).includes(p), `${p} never offered or written`);
    assert.deepEqual(writes(said).map((w) => w.input), [{ id: "row0", cells: { owner: "Dana Quill" } }]);
  });
  test(`${slug} live: with no owner named anywhere, ${label} is not offered`, async () => {
    const { html } = pkg(slug);
    const rows = own(slug, 0, 2).map((r) => ({ ...r, cells: { ...r.cells, owner: undefined } }));
    const { doc } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === slot ? ok(rows) : ok([])) : null));
    openRow(doc, "row0");
    assert.ok(!doc.getElementById("cs-insp").querySelectorAll(".u-btn").some((b) => b.textContent === label));
  });
}

test("retries: per slot; a join that never answered spends nothing; the own table retries, its budget reset by a clean read", async () => {
  const { html } = pkg("customer_issues");
  let ownDown = false;
  const { said } = await run(html, 1440, (c) => (c.slot === "issues" ? (ownDown ? { ok: false, code: "unavailable" } : ok(own("customer_issues", 0, 2))) : { ok: false, code: "unavailable" }));
  const retries = () => said.timers.filter((t) => t[1] !== 1500);
  assert.deepEqual(retries(), [], "unbound joins answering unavailable schedule no retry");
  ownDown = true;
  said.listeners.find((l) => l[0] === "issues")[1]({ seq: 1, kind: "invalidate" });
  await settle();
  assert.deepEqual(retries().map((t) => t[1]), [1000], "the own table retries after 1 s");
  retries()[0][0]();
  await settle();
  assert.deepEqual(retries().map((t) => t[1]), [1000, 2000], "then 2 s");
  ownDown = false;
  retries()[1][0]();
  await settle();
  ownDown = true;
  said.listeners.find((l) => l[0] === "issues")[1]({ seq: 2, kind: "invalidate" });
  await settle();
  assert.equal(retries().at(-1)[1], 1000, "a clean read reset the budget");
});

test("customer_issues live: Mark all updated patches each report by its own row, and stops at the first not taken", async () => {
  const { html } = pkg("customer_issues");
  const rows = [
    { id: "i1", rev: "4", cells: { kind: "issue", ref: "ENG-77", title: "Export cut short", state: "Fix shipped" } },
    { id: "rp1", rev: "2", cells: { kind: "report", issue: "i1", updated: false } },
    { id: "rp2", rev: "5", cells: { kind: "report", issue: "i1", updated: false } },
    { id: "rp3", rev: "1", cells: { kind: "report", issue: "i1", updated: false } },
  ];
  const answers = [{ ok: true, data: null, rev: "3" }, { ok: false, code: "denied" }, { ok: true, data: null, rev: "9" }];
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(rows) : ok([])) : answers.shift()));
  openRow(doc, "i1");
  doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === "Mark all updated").click();
  for (let k = 0; k < 6; k++) await settle();
  assert.deepEqual(writes(said).map((w) => [w.input.id, w.opts.expectedRev]), [["rp1", "2"], ["rp2", "5"]], "by row id, each at its own revision; the Cancel stops the rest");
  assert.equal(said.confirms.length, 0, "live: the host's own sheet confirms, the View asks nothing more");
  assert.ok(said.toasts.some((t) => /not changed/.test(t)));
  assert.doesNotMatch(doc.getElementById("cs-insp").textContent, BAD);
});

test("answer_gaps live: Mark reviewed patches the unreviewed row by its id, whatever its locale cell says", async () => {
  const { html } = pkg("answer_gaps");
  const rows = [
    { id: "a1", rev: "3", cells: { topic: "Refunds", answer: "KB-1", reviewed: true, cases: 2 } },
    { id: "a2", rev: "7", cells: { topic: "Refunds", answer: "KB-1-x", reviewed: false, cases: 1 } },
  ];
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? ok(rows) : { ok: true, data: null, rev: "8" }));
  openRow(doc, "Refunds");
  doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === "Mark reviewed").click();
  await settle();
  assert.deepEqual(writes(said).map((w) => [w.input.id, w.opts.expectedRev, w.input.cells]), [["a2", "7", { reviewed: true }]]);
});

test("answer_gaps live: Flag for review stops at the first write not taken", async () => {
  const { html } = pkg("answer_gaps");
  const rows = ["DE", "FR", "ES"].map((l, i) => ({ id: `x${i}`, rev: "1", cells: { topic: "Refunds", locale: l, answer: `KB-${l}`, base: "r1", current: "r2", reviewed: true, cases: 1 } }));
  const answers = [{ ok: false, code: "denied" }];
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? ok(rows) : answers.shift() ?? { ok: true, data: null, rev: "2" }));
  openRow(doc, "Refunds");
  doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === "Flag for review").click();
  for (let k = 0; k < 4; k++) await settle();
  assert.equal(writes(said).length, 1);
  assert.match(doc.getElementById("cs-insp").textContent, /Spanish/, "a locale outside the sample's four has its own name");
});

const SPARSE = {
  customer_issues: [{ id: "i1", rev: "1", cells: { kind: "issue", state: "Fix shipped" } }, { id: "r1", rev: "1", cells: { kind: "report", issue: "i1" } }],
  account_review: [{ id: "a1", rev: "1", cells: { kind: "account", notice: "2026-12-30" } }, { id: "m1", rev: "1", cells: { kind: "milestone", account_row: "a1", state: "Missed" } }],
  escalations: [{ id: "h1", rev: "1", cells: { kind: "handoff", stage: "Awaiting acceptance", promise_at: "2020-01-01T00:00:00Z" } }],
  answer_gaps: [{ id: "g1", rev: "1", cells: { topic: "Refunds", locale: "es", answer: "KB-9", base: "r1", current: "r2", reviewed: true } }, { id: "g2", rev: "1", cells: { topic: "Refunds", locale: "xx-zz", cases: 3 } }],
};
for (const slug of Object.keys(VIEWS)) {
  test(`${slug} live with sparse cells: every line, strip and brief in real words`, async () => {
    const { html, manifest } = pkg(slug);
    const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === manifest.contracts[0].slot ? ok(SPARSE[slug]) : ok([])) : null));
    const $ = (id) => doc.getElementById(id);
    assert.ok($("cs-src").textContent.startsWith("Live"));
    for (const id of rowIds(doc)) {
      openRow(doc, id);
      $("cs-insp").querySelector(".u-btn.pri").click();
      await settle();
      assert.doesNotMatch($("cs-insp").textContent, BAD, "inspector");
    }
    const strip = $("cs-attn").textContent + $("cs-list").textContent + $("cs-src").textContent;
    assert.doesNotMatch(strip, BAD, "strip, rows, source, figures");
    assert.doesNotMatch(strip + $("cs-insp").textContent, /\d{3,}d \d+h ago|Revised (?![A-Z0-9])|Version (?![A-Za-z0-9])|due null|to null/, "no garbage spans, no dangling labels");
    for (const b of said.briefs) {
      briefFits(b);
      assert.equal(b.context, undefined, "no context: facts carry it (#46684)");
    }
    if (slug === "answer_gaps") assert.ok(said.briefs.some((b) => (b.facts ?? []).some(([k]) => k === "Spanish")), "Spanish named in the brief");
  });
}

test("escalations live: a promise written with an offset is read at its true UTC time", async () => {
  const { html } = pkg("escalations");
  const rows = [{ id: "h1", rev: "1", cells: { kind: "handoff", case: "CS-1", subject: "Login loop", stage: "Accepted", promise_at: "2030-01-02T18:00:00+04:00" } }];
  const { doc } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "handoffs" ? ok(rows) : ok([])) : null));
  openRow(doc, "h1");
  assert.match(doc.getElementById("cs-insp").textContent, /Jan 2 14:00 UTC/);
  assert.match(doc.getElementById("cs-src").textContent, /Times in UTC/);
});

test("escalations: Record acceptance once, in the transfer's callout; a stage change never writes a guessed waiting_on", async () => {
  const { html } = pkg("escalations");
  const { doc } = await run(html, 1440);
  openRow(doc, "CS-48190");
  const insp = doc.getElementById("cs-insp");
  assert.deepEqual(doc.getElementById("cs-acts").querySelectorAll(".u-btn").map((b) => b.textContent), ["Discuss", "Stage"]);
  assert.equal(insp.querySelectorAll(".u-btn").filter((b) => b.textContent === "Record acceptance").length, 1);
  const rows = [{ id: "h1", rev: "1", cells: { kind: "handoff", case: "CS-1", subject: "x", stage: "Accepted" } }];
  const live = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "handoffs" ? ok(rows) : ok([])) : { ok: true, data: null, rev: "2" }));
  openRow(live.doc, "h1");
  live.doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent.startsWith("Stage")).click();
  await settle();
  assert.deepEqual(writes(live.said)[0].input.cells, { stage: "Waiting externally", clock: "Paused" });
});

test("sample edits are kept in the member's own store, and not at all when it is refused", async () => {
  const { html } = pkg("customer_issues");
  const a = await run(html, 1440);
  a.doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent === "Assign").click();
  await settle();
  assert.deepEqual(JSON.parse(JSON.stringify(a.said.stores.map((x) => [x[0], x[2]]))), [["get", { scope: "member" }], ["set", { scope: "member" }]]);
  const b = await run(html, 1440, undefined, { storeGet: () => Promise.reject(new Error("refused")) });
  b.doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((x) => x.textContent === "Assign").click();
  await settle();
  assert.deepEqual(b.said.stores.map((x) => x[0]), ["get"], "never falls back to the page's shared store");
  assert.equal(b.said.ready, 1);
});

test("a cell naming `constructor` or `__proto__` breaks nothing, and the View still says ready", async () => {
  const { html } = pkg("customer_issues");
  const rows = [{ id: "i1", rev: "1", cells: { kind: "issue", title: "A" } }, { id: "r1", rev: "1", cells: { kind: "report", issue: "constructor" } }, { id: "r2", rev: "1", cells: { kind: "report", issue: "__proto__" } }];
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(rows) : ok([])) : null));
  assert.equal(said.ready, 1);
  assert.equal(rowIds(doc).length, 1);
});

test("a summary figure that is not a tab keeps filtering while the search is used, the bar on All", async () => {
  const { html } = pkg("customer_issues");
  const { doc, said } = await run(html, 1440);
  const $ = (id) => doc.getElementById(id);
  $("cs-sort").click();
  await settle();
  assert.deepEqual([said.menus[0][0].label, said.menus[0][0].hint], ["Fix shipped", "3"], "the figure stands in the filter's menu");
  assert.equal(tabsOf(doc).active, "all");
  assert.equal(rowIds(doc).length, 3);
  typed(doc, "e");
  typed(doc, "");
  assert.equal(rowIds(doc).length, 3, "typing in the search keeps the figure's filter");
  tabsOf(doc).pick("closed");
  assert.equal(rowIds(doc).length, 2, "choosing a tab replaces it");
});

test("a filter that hides the selected row moves the inspector with the selection", async () => {
  const { html } = pkg("customer_issues");
  const { doc, said } = await run(html, 1440);
  tabsOf(doc).pick("closed");
  const sel = doc.getElementById("cs-rows").querySelector('.cs-row[aria-selected="true"]');
  assert.equal(doc.getElementById("cs-title").textContent, sel.querySelector(".sk-t").textContent);
});

test("live: a row naming its discussion by title links to it once found", async () => {
  const { html } = pkg("customer_issues");
  const rows = [{ id: "i1", rev: "1", cells: { kind: "issue", title: "A", discussion: "Weekly support sync" } }];
  const { doc } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(rows) : ok([])) : null), { records: (q) => (q.collection === "threads" ? [{ id: "thr_x", title: "Weekly support sync" }] : []) });
  await settle();
  openRow(doc, "i1");
  assert.match(doc.getElementById("cs-insp").textContent, /Linked in Pill.*Weekly support sync/);
});

test("the fault colour is on a state's icon and its word, never on a figure's, a date's or a person's", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const { doc } = await run(pkg(slug).html, 1440);
    const said = doc.body.querySelectorAll('[data-tone="fault"]').filter((e) => e.tagName !== "PILL-ICON" && !e.matches(".sk-cell"));
    for (const w of said) assert.match(w.textContent.trim(), /^(?:\d+ (?:missed|owed)|Missed|Missing|Blocked|(?:\d+d )?(?:\d+h )?\d+m late)$/, `${slug}: "${w.textContent}"`);
    assert.match(pkg(slug).html, /\.cs-n\[data-tone\] \{ color: var\(--_ink\); \}/);
  }
});

test("callout lists keep each id whole", async () => {
  const { doc } = await run(pkg("customer_issues").html, 1440);
  const dd = doc.getElementById("cs-body").querySelector(".sk-call").querySelectorAll("dd")[1];
  assert.deepEqual(dd.querySelectorAll(".cs-nw").map((x) => x.textContent), ["CS-20931", "CS-20947", "CS-20988", "CS-21019"]);
  assert.equal(dd.textContent, "CS-20931, CS-20947, CS-20988, CS-21019");
  for (const slug of Object.keys(VIEWS)) {
    assert.match(pkg(slug).html, /\.cs-nw \{ white-space: nowrap; \}/);
  }
});

/* ---- Step 4b regressions (Review 2 #47915) ---- */
test("escalations: a time with no zone is UTC for every viewer, and a loose string is no time", async () => {
  const { html } = pkg("escalations");
  const rows = [
    { id: "h1", rev: "1", cells: { kind: "handoff", case: "CS-1", subject: "Zone-less", stage: "Accepted", promise_at: "2030-01-02T18:00" } },
    { id: "h2", rev: "1", cells: { kind: "handoff", case: "CS-2", subject: "Loose", stage: "Accepted", promise_at: "Jan 2 18:00" } },
  ];
  const tz = process.env.TZ;
  try {
    for (const zone of ["UTC", "Asia/Dubai", "America/New_York"]) {
      process.env.TZ = zone;
      const { doc } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "handoffs" ? ok(rows) : ok([])) : null));
      openRow(doc, "h1");
      assert.match(doc.getElementById("cs-insp").textContent, /Jan 2 18:00 UTC/, `${zone}: the same time`);
      openRow(doc, "h2");
      const t = doc.getElementById("cs-insp").textContent;
      assert.match(t, /Next promised updateNone/, `${zone}: a loose string is no time`);
      assert.doesNotMatch(t, /\d{3,}d \d+h|late/, `${zone}: never a garbage span`);
    }
  } finally {
    if (tz === undefined) delete process.env.TZ;
    else process.env.TZ = tz;
  }
});

test("live Linked in Pill: each collection read once into one index, however many titles; a failed read is retried next load", async () => {
  const { html } = pkg("customer_issues");
  const rows = Array.from({ length: 150 }, (_, i) => ({ id: `i${i}`, rev: "1", cells: { kind: "issue", title: `Issue ${i}`, discussion: `Thread ${i}`, outcome: `Outcome ${i}` } }));
  let fail = true;
  const { doc, said } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(rows) : ok([])) : null), {
    records: (q) => {
      if (fail && q.collection === "outcomes") throw new Error("down");
      return q.collection === "threads" ? rows.map((_, i) => ({ id: `thr_${i}`, title: `Thread ${i}` })) : rows.map((_, i) => ({ id: `out_${i}`, title: `Outcome ${i}` }));
    },
  });
  for (let k = 0; k < 4; k++) await settle();
  assert.ok(said.rows.length <= 10, `${said.rows.length} record.rows reads for 300 titles`);
  assert.deepEqual([...new Set(said.rows.map((r) => r[1]))].sort(), ["outcomes", "threads"]);
  openRow(doc, "i7");
  assert.match(doc.getElementById("cs-insp").textContent, /Thread 7/);
  assert.doesNotMatch(doc.getElementById("cs-insp").textContent, /Outcome 7/, "the failed outcomes read links nothing yet");
  fail = false;
  said.listeners.find((l) => l[0] === "issues")[1]({ seq: 1, kind: "invalidate" });
  for (let k = 0; k < 4; k++) await settle();
  openRow(doc, "i7");
  assert.match(doc.getElementById("cs-insp").textContent, /Outcome 7/, "retried on the next load");
  assert.ok(said.rows.length <= 20);
});

test("live: with one owner on every row, Assign is not offered (nobody else to pick)", async () => {
  const { html } = pkg("customer_issues");
  const rows = own("customer_issues", 0, 3).map((r) => ({ ...r, cells: { ...r.cells, owner: "Ola Park" } }));
  const { doc } = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "issues" ? ok(rows) : ok([])) : null));
  openRow(doc, "row0");
  assert.ok(!doc.getElementById("cs-insp").querySelectorAll(".u-btn").some((b) => b.textContent === "Assign"));
});

test("briefs that must cut say so: gap languages first then +N more; a long owed list ends +N more", async () => {
  const ag = pkg("answer_gaps").html;
  const locs = ["EN", "DE", "FR", "JA", "IT", "PT", "NL", "SV", "DA", "NO", "FI", "PL", "CS", "TR"];
  const rows = locs.map((l, i) => ({ id: `g${i}`, rev: "1", cells: { topic: "Refunds", locale: l, answer: i < 12 ? `KB-${l}` : null, base: "r2", current: "r2", reviewed: true, cases: 2 } }));
  const a = await run(ag, 1440, (c) => (c.op === "list" ? ok(rows) : null));
  openRow(a.doc, "Refunds");
  a.doc.getElementById("cs-insp").querySelector(".u-btn.pri").click();
  await settle();
  const b = a.said.briefs.at(-1);
  briefFits(b);
  const keys = b.facts.map((f) => f[0]);
  assert.ok(keys.includes("Czech") && keys.includes("Turkish"), "the two missing languages are kept");
  assert.match(b.facts.at(-1)[1], /^\+\d+ more, 0 with gaps$/);
  const ci = pkg("customer_issues").html;
  const many = [{ id: "i1", rev: "1", cells: { kind: "issue", ref: "ENG-9", title: "Long owed list", state: "Fix shipped" } }].concat(Array.from({ length: 30 }, (_, i) => ({ id: `r${i}`, rev: "1", cells: { kind: "report", issue: "i1", case: `CS-${10000 + i}`, account: `Account number ${i}` } })));
  const c = await run(ci, 1440, (q) => (q.op === "list" ? (q.slot === "issues" ? ok(many) : ok([])) : null));
  openRow(c.doc, "i1");
  c.doc.getElementById("cs-insp").querySelector(".u-btn.pri").click();
  await settle();
  const owedFact = c.said.briefs.at(-1).facts.find((f) => f[0] === "Owed an update")[1];
  assert.match(owedFact, /, \+\d+ more$/);
  assert.ok(owedFact.length <= 160);
});

test("escalations and account review: the latest note and evidence are the newest by time when times are ISO", async () => {
  const es = pkg("escalations").html;
  const rows = [{ id: "h1", rev: "1", cells: { kind: "handoff", case: "CS-1", subject: "x", stage: "Accepted" } }, { id: "n1", rev: "1", cells: { kind: "note", handoff: "h1", at: "2030-01-03T10:00Z", title: "Newest" } }, { id: "n2", rev: "1", cells: { kind: "note", handoff: "h1", at: "2030-01-01T10:00Z", title: "Oldest" } }];
  const e = await run(es, 1440, (c) => (c.op === "list" ? (c.slot === "handoffs" ? ok(rows) : ok([])) : null));
  openRow(e.doc, "h1");
  e.doc.getElementById("cs-insp").querySelector(".u-btn.pri").click();
  await settle();
  assert.match(e.said.briefs.at(-1).facts.find((f) => f[0] === "Latest note")[1], /Newest/);
  const ar = pkg("account_review").html;
  const acc = [{ id: "a1", rev: "1", cells: { kind: "account", name: "A" } }, { id: "e1", rev: "1", cells: { kind: "evidence", account_row: "a1", at: "2030-01-01", title: "Older" } }, { id: "e2", rev: "1", cells: { kind: "evidence", account_row: "a1", at: "2030-02-01", title: "Newer" } }];
  const r = await run(ar, 1440, (c) => (c.op === "list" ? (c.slot === "review" ? ok(acc) : ok([])) : null));
  openRow(r.doc, "a1");
  r.doc.getElementById("cs-insp").querySelector(".u-btn.pri").click();
  await settle();
  assert.match(r.said.briefs.at(-1).facts.find((f) => f[0] === "Latest evidence")[1], /Newer/);
});

/* ---- calm actions, columns, clocks ---- */
test("one filled action an inspector; every other control is words, and search has no outline", async () => {
  for (const slug of Object.keys(VIEWS)) {
    const { html, sample } = pkg(slug);
    const { doc } = await run(html, 1440);
    for (const id of sample.rows.map((r) => r.id)) {
      openRow(doc, id);
      for (const b of doc.body.querySelectorAll(".u-btn").filter((x) => !x.matches(".pri"))) assert.ok(b.matches(".quiet") || b.closest(".sk-acts"), `${slug} ${id}: "${b.textContent}" is quiet, or a section's own soft one`);
    }
    assert.doesNotMatch(html, /\.u-input/, `${slug}: the search is the kit's own, a tone step with no line`);
    assert.doesNotMatch(html, /border-inline-start:|border-left:/, `${slug}: no side bar on the strip or a callout`);
  }
});

test("columns: every row stands under the register's heads; more languages than fit fall back to the row's own words", async () => {
  const heads = { customer_issues: ["Reports", "Release", "State"], account_review: ["Open cases", "On record", "Notice"], escalations: ["Owner", "Next update", "Deadline"], answer_gaps: ["EN", "DE", "FR", "JA"] };
  for (const slug of Object.keys(VIEWS)) {
    const { doc } = await run(pkg(slug).html, 1440);
    const matrix = slug === "answer_gaps";
    const said = matrix ? doc.getElementById("cs-mx").querySelectorAll("thead th") : doc.getElementById("cs-heads").querySelectorAll(".sk-wide");
    assert.deepEqual(said.map((h) => h.textContent), matrix ? ["Topic", ...heads[slug]] : heads[slug]);
    for (const r of doc.getElementById("cs-list").querySelectorAll(".cs-row")) {
      const cells = r.querySelectorAll(matrix ? ".sk-cell" : ".cs-cell");
      assert.equal(cells.length, heads[slug].length, `${slug}: a cell a head`);
      for (const c of cells) assert.ok(c.getAttribute("aria-label"), `${slug}: "${c.textContent}" says what it is`);
      if (!matrix) assert.ok(r.querySelector(".cs-side").textContent, `${slug}: a narrow list's words are there too`);
    }
  }
  const rows = ["EN", "DE", "FR", "JA", "IT", "PT"].map((l, i) => ({ id: `g${i}`, rev: "1", cells: { topic: "Refunds", locale: l, cases: 2 } }));
  const { doc } = await run(pkg("answer_gaps").html, 1440, (c) => (c.op === "list" ? ok(rows) : null));
  assert.equal(doc.getElementById("cs-list").getAttribute("data-mode"), "list");
  assert.equal(doc.getElementById("cs-mx").querySelectorAll(".sk-cell").length, 0);
  assert.equal(UI.get(doc).groupedLists[0].groups[0].rows[0].meta[0].text, "6 missing");
});

test("customer_issues: the heading says who is told, once; each row's action names its customer", async () => {
  const { doc } = await run(pkg("customer_issues").html, 1440);
  const insp = doc.getElementById("cs-insp");
  const labels = () => insp.querySelectorAll(".u-isec-h").map((h) => h.textContent);
  assert.deepEqual(labels().slice(0, 2), ["Not told4", "Told2"]);
  const marks = insp.querySelectorAll(".u-btn").filter((b) => b.textContent === "Mark updated");
  assert.deepEqual(marks.map((b) => b.getAttribute("aria-label")), ["Harbor Dental Group", "Fieldstone Logistics", "Brightwater Schools", "Orchard Health"].map((n) => `Mark updated: ${n}`));
  assert.equal(insp.querySelectorAll('[data-tone="fault"]').length, 2, "one fault in the detail: its sign, and the callout's");
  marks[0].click();
  await settle();
  assert.deepEqual(labels().slice(0, 2), ["Not told3", "Told3"]);
  openRow(doc, "ENG-1475");
  assert.equal((insp.textContent.match(/Waiting on fix/g) ?? []).length, 1, "said for the list, not on every row");
});

test("escalations: a passed deadline reads late, never as time left; a long fraction of a second is still a time", async () => {
  const rows = [{ id: "h1", rev: "1", cells: { kind: "handoff", case: "CS-1", subject: "x", stage: "Accepted", promise_at: "2020-01-02T18:00:00.123456+00:00", deadline_at: "2020-01-02T19:00Z" } }];
  const { doc } = await run(pkg("escalations").html, 1440, (c) => (c.op === "list" ? (c.slot === "handoffs" ? ok(rows) : ok([])) : null));
  openRow(doc, "h1");
  const figs = doc.getElementById("cs-insp").querySelector(".cs-clocks").children.map((f) => f.textContent);
  assert.match(figs[0], /^Next promised update\d+d \d+h lateJan 2 18:00 UTC$/);
  assert.match(figs[1], /^Service deadline\d+d \d+h lateJan 2 19:00 UTC$/);
});

test("escalations: a paused clock says Paused, never late or time left, whatever deadline it keeps", async () => {
  const { html } = pkg("escalations");
  const seen = (doc, id) => {
    openRow(doc, id);
    const fig = doc.getElementById("cs-insp").querySelector(".cs-clocks").children[1];
    const cell = doc.querySelector(`.cs-row[data-id="${id}"]`).querySelectorAll(".cs-cell")[2];
    for (const x of [fig, cell]) assert.equal(x.querySelector("[data-tone]"), null, `${id}: no hue on a paused clock`);
    return [fig.textContent, cell.textContent, cell.getAttribute("aria-label")];
  };
  const rows = [{ id: "h1", rev: "1", cells: { kind: "handoff", case: "CS-1", subject: "x", stage: "Waiting externally", clock: "Paused", deadline_at: "2020-01-02T19:00Z" } }];
  const live = await run(html, 1440, (c) => (c.op === "list" ? (c.slot === "handoffs" ? ok(rows) : ok([])) : null));
  assert.deepEqual(seen(live.doc, "h1"), ["Service deadlinePausedJan 2 19:00 UTC", "PausedJan 2 19:00", "Service deadline: paused, Jan 2 19:00 UTC"]);
  // The View's own Stage action pauses the clock and keeps the deadline: the running case it moves reads Paused too.
  const { doc } = await run(html, 1440);
  openRow(doc, "CS-48203");
  doc.getElementById("cs-insp").querySelectorAll(".u-btn").find((b) => b.textContent.startsWith("Stage")).click();
  await settle();
  assert.deepEqual(seen(doc, "CS-48203").slice(0, 2), ["Service deadlinePaused17:00 UTC", "Paused17:00"]);
  // With no deadline kept, as in the sample: Paused alone.
  assert.deepEqual(seen(doc, "CS-48098").slice(0, 2), ["Service deadlinePaused", "Paused"]);
});

/* ---- on kit 3 ---- */

const signsOf = (doc) => Object.fromEntries(doc.getElementById("cs-rows").querySelectorAll(".cs-row").map((r) => { const i = r.querySelector("pill-icon"); return [r.getAttribute("data-id"), `${i.getAttribute("name")} ${i.getAttribute("data-tone")}`]; }));

test("kit 3: a row's icon is its state; missing data is never a hue; a fix shipped with a customer owed is still a fault", async () => {
  const accounts = signsOf((await run(pkg("account_review").html, 1440)).doc);
  assert.equal(accounts["ACC-104"], "alert-circle fault", "a missed milestone");
  assert.equal(accounts["ACC-117"], "alert-triangle warn", "a recorded concern");
  assert.equal(accounts["ACC-156"], "minus-circle muted", "missing data");
  const slim = (await run(pkg("account_review").html, 390)).doc.getElementById("cs-rows").querySelectorAll(".sk-m .u-tone");
  assert.deepEqual([...new Set(slim.map((f) => `${f.textContent.replace(/^\d+ /, "")} ${f.getAttribute("data-tone")}`))].sort(), ["Concern warn", "No data null", "missed fault"], "a phone's facts are in the same tones");
  const issues = signsOf((await run(pkg("customer_issues").html, 1440)).doc);
  assert.deepEqual([issues["ENG-1482"], issues["ENG-1475"]], ["alert-circle fault", "clock info"]);
  assert.deepEqual([...new Set(Object.values(issues))].sort(), ["alert-circle fault", "check muted", "check-circle merged", "clock info", "eye info"]);
  const cases = signsOf((await run(pkg("escalations").html, 1440)).doc);
  assert.deepEqual([cases["CS-48190"], cases["CS-48098"]], ["alert-circle fault", "pause muted"], "late; and a paused clock");
});

test("answer_gaps, kit 3: a press or an arrow chooses a topic's language; over a third tinted, the icon alone says it; Back is to that cell", async () => {
  const { doc } = await run(pkg("answer_gaps").html, 1440);
  assert.equal(doc.getElementById("cs-rows").hasAttribute("role"), false, "no empty listbox beside the matrix");
  const cells = () => doc.getElementById("cs-mx").querySelectorAll(".sk-cell");
  const now = () => cells().filter((c) => c.getAttribute("aria-current") === "true").map((c) => [c.closest(".cs-row").getAttribute("data-id"), c.getAttribute("data-col")]);
  assert.deepEqual(now(), [["TOP-07", "DE"]], "its first gap");
  assert.ok(cells().every((c) => c.hasAttribute("data-fine")), "a third of them would be tinted: none is");
  assert.ok(cells().filter((c) => c.hasAttribute("data-gap")).every((c) => c.querySelector("pill-icon") && /missing|outdated|unreviewed/.test(c.getAttribute("aria-label"))));
  const cell = cells().find((c) => c.getAttribute("data-col") === "FR" && c.closest(".cs-row").getAttribute("data-id") === "TOP-03");
  cell.click();
  assert.deepEqual(now(), [["TOP-03", "FR"]]);
  cell.dispatchEvent(new HEvent("keydown", { key: "ArrowRight" }));
  assert.deepEqual(now(), [["TOP-03", "JA"]]);
  assert.equal(doc.activeElement.getAttribute("data-col"), "JA", "the keyboard goes with it");
  const tablet = await run(pkg("answer_gaps").html, 834);
  UI.get(tablet.doc).splitPanes[0].opts.onBack();
  await settle();
  assert.equal(tablet.doc.activeElement.getAttribute("aria-current"), "true");
});

test("kit 3: it opens on the member's tab and sort; a section they left out is not drawn; a change to one leaves the filter set here", async () => {
  const { html } = pkg("escalations");
  const chosen = html.replace('{"v":1,', '{"v":1,"values":{"start":"accepted","sort":"deadline","sections":["history"]},');
  const { doc } = await run(chosen, 1440);
  assert.equal(tabsOf(doc).active, "accepted");
  assert.equal(doc.getElementById("cs-rows").querySelectorAll(".sk-gh").length, 0, "one stage: no groups");
  const sections = () => doc.getElementById("cs-body").querySelectorAll(".u-isec").map((s) => s.getAttribute("aria-label"));
  assert.ok(!sections().includes("Details") && sections().includes("Handoff notes"));
  tabsOf(doc).pick("external");
  const block = doc.getElementById("pill-customize");
  block.textContent = JSON.stringify({ ...JSON.parse(block.textContent), values: { start: "accepted", sort: "deadline", sections: ["details", "history"] } });
  doc.dispatchEvent(new HEvent("pill:customize"));
  assert.equal(tabsOf(doc).active, "external", "the tab pressed here stays");
  assert.ok(sections().includes("Details"));
});

test("kit 3: a menu opens under its button, the current choice checked; with one pane the third action is in the menu too", async () => {
  const { doc, said } = await run(pkg("customer_issues").html, 390, undefined, { menu: () => null });
  openRow(doc, "ENG-1482");
  const buttons = doc.getElementById("cs-acts").children;
  assert.deepEqual(buttons.map((b) => b.textContent), ["Discuss", "Assign", "State"]);
  buttons[2].click();
  await settle();
  assert.equal(UI.get(doc).menus.at(-1).anchor, buttons[2]);
  assert.deepEqual(said.menus.at(-1).filter((i) => i.checked).map((i) => i.label), ["Fix shipped"]);
  assert.deepEqual(UI.get(doc).menus.at(-1).items.slice(-2).map((i) => (i === "-" ? i : [i.label, !!i.danger])), ["-", ["Closed", true]], "closing stands apart, as the danger it is");
  doc.getElementById("cs-more").click();
  await settle();
  assert.ok(said.menus.at(-1).some((i) => i.label === "State"));
});
