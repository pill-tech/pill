// The Product Management & User Research stock Views (`itm_01MACW026DFWEA4W5SWD9Y693Q`, wiki `niches/views-pass3-group-a`,
// `niches/product-management`): Research Evidence, Feedback Themes and Journey Map, each a package of its own under
// `pill/crates/hub/stock_views/product_management/<slug>/` (waves/active #45218).
//
// Held, for each: its manifest's closed keys and values (starter contracts only, `project_store`, a page icon); its
// sample inlined word for word between the sample markers; the kit's lint (every shared rule) on its bundle; its
// contract calls naming only its own slots and only the writes its modes allow; no record id baked in; and its sample
// adding up (counts from rows, consent honoured). Then, in the real app on a real hub, each View published, mounted,
// read and worked: Research Evidence's claim-by-interview matrix, a recode that settles a dispute and its undo;
// Feedback Themes' one-account spike; Journey Map's two-segment board and its stage without evidence.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openApp, evalInSession } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const NICHE = resolve(HERE, "../../../crates/hub/stock_views/product_management");
const STARTER = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
/** Each starter contract's one write (proto `view_contracts::STARTER_CONTRACTS`). */
const WRITE = { "work.items@1": "set_state", "crm.pipeline@1": "move", "security.findings@1": "triage", "storage.table@1": "patch", "storage.kv@1": "put", "media.assets@1": "rename", "comms.inbox@1": "mark_read" };
const KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];

const pkg = (slug) => {
  const dir = join(NICHE, slug);
  return { slug, manifest: JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8")), html: readFileSync(join(dir, "index.html"), "utf8"), sample: JSON.parse(readFileSync(join(dir, "sample.json"), "utf8")) };
};
const VIEWS = {
  research_evidence: { title: "Research Evidence", icon: "book-open", contracts: [{ slot: "passages", contract: "storage.table@1", mode: "read_only", optional: false, fallback: "project_store" }] },
  feedback_themes: { title: "Feedback Themes", icon: "tag", contracts: [{ slot: "feedback", contract: "storage.table@1", mode: "read_only", optional: false, fallback: "project_store" }, { slot: "work", contract: "work.items@1", mode: "read_only", optional: true, fallback: "project_store" }] },
  journey_map: { title: "Journey Map", icon: "compass", contracts: [{ slot: "observations", contract: "storage.table@1", mode: "read_write", optional: false, fallback: "project_store" }] },
};

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

for (const [slug, want] of Object.entries(VIEWS)) {
  test(`${slug}: its manifest is closed and names only starter contracts, its own niche and a page icon`, () => {
    const { manifest: m } = pkg(slug);
    assert.deepEqual(Object.keys(m).sort(), KEYS);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 2);
    assert.equal(m.template_id, `product_management.${slug}`);
    // A changed bundle is a new version, or a View already made of it is never offered the change.
    assert.equal(m.template_version, "1.0.1");
    assert.equal(m.niche, "product_management");
    assert.equal(m.title, want.title);
    assert.ok(m.title.length <= 24, "a sidebar label holds at most 24 characters");
    assert.equal(m.icon, want.icon);
    assert.ok(ICON_NAMES.includes(m.icon), `${m.icon} is a page icon`);
    assert.equal(m.scope, "project");
    assert.equal(m.layout, "full");
    assert.deepEqual(m.contracts, want.contracts);
    for (const c of m.contracts) {
      assert.ok(STARTER.includes(c.contract), `${c.contract} is a starter contract`);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.equal(c.fallback, "project_store");
    }
    assert.match(m.workflow_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.ok(m.summary === m.summary.trim() && !m.summary.includes("\n") && m.summary.length <= 160, "one line of at most 160 characters");
  });

  test(`${slug}: its sample is sample.json word for word, inlined between the markers`, () => {
    const { html, sample } = pkg(slug);
    const found = [...html.matchAll(/\/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\//g)];
    assert.equal(found.length, 1, "one sample, once");
    assert.doesNotMatch(found[0][1], /</, "every < inside the script escaped");
    assert.deepEqual(JSON.parse(found[0][1]), sample);
  });

  test(`${slug}: the bundle passes the kit's lint and the craft floor (no h1, shadow, gradient, raw colour, fixed, vh)`, () => {
    const { html } = pkg(slug);
    assert.deepEqual(lintPage(html), []);
    assert.doesNotMatch(html, /<h1|box-shadow:(?!\s*none)|gradient\(|#[0-9a-f]{3,8}\b|position:\s*fixed|\b100d?vh\b|https?:/i);
    assert.match(html, /^<main class="u-page [a-z]+" id="[a-z]+" data-layout="full">/);
    assert.equal((html.match(/<script>/g) ?? []).length, 1, "one script");
    assert.equal((html.match(/<style>/g) ?? []).length, 1, "one style");
  });

  test(`${slug}: it pages its own slots by its own kinds, writes only what its modes allow, and bakes in no record id`, () => {
    const { html, manifest } = pkg(slug);
    const slots = Object.fromEntries(manifest.contracts.map((c) => [c.slot, c]));
    // Every slot is followed (subscribed, then read through readAll): 100 rows a page (VIEW_CONTRACT_LIST_MOST), following
    // `next` up to a cap.
    for (const slot of Object.keys(slots)) assert.match(html, new RegExp(`follow\\("${slot}", `), `${slot} is followed`);
    assert.equal([...html.matchAll(/follow\("([a-z_]+)", /g)].filter((m) => !slots[m[1]]).length, 0, "no undeclared slot is read");
    assert.match(html, /readAll\(slot\)\.then/);
    assert.match(html, /pill\.contract\.subscribe\(slot, /);
    assert.match(html, /var PAGE = 100, PAGES = 10;/);
    assert.match(html, /pill\.contract\.call\(slot, "list", cursor \? \{ limit: PAGE, cursor: cursor \} : \{ limit: PAGE \}\)/);
    assert.match(html, /res\.data\.next/);
    // Rows are this View's own kinds on a namespace other Views share; the store's id and rev win over any cell.
    assert.match(html, new RegExp(`var KIND_PREFIX = "${slug}\\.";`));
    assert.match(html, /Object\.assign\(\{\}, r && r\.cells, \{ id: r && r\.id, rev: r && r\.rev \}\)/);
    // Writes: only on a read_write slot, its contract's one write, the row's id in the input, a fresh key, compare-and-set.
    const writes = [...html.matchAll(/pill\.contract\.call\("([a-z_]+)", "([a-z_]+)", \{ id: [^}]*\} \}, \{ key: ([^,}]+), expectedRev: [^}]+\}\)/g)];
    assert.equal(writes.length, [...html.matchAll(/pill\.contract\.call\("/g)].length, "every literal contract call is such a write");
    for (const [, slot, op, key] of writes) {
      assert.equal(slots[slot]?.mode, "read_write", `${slot}.${op} writes only on a read_write slot`);
      assert.equal(op, WRITE[slots[slot].contract]);
      assert.equal(key.trim(), "freshKey()");
    }
    for (const c of manifest.contracts) if (c.mode === "read_write") assert.ok(writes.some((w) => w[1] === c.slot), `${c.slot} is read_write and written`);
    assert.doesNotMatch(html, /\b(thr|out|prj|spg|itm|del|ask)_[0-9A-HJKMNP-TV-Z]{26}\b/);
    // Linked in Pill: exact titles through record.rows, never a loose pattern over pill.data.
    assert.doesNotMatch(html, /pill\.data\.list/);
    assert.match(html, /pill\.call\("record\.rows", args\)/);
    assert.match(html, /String\(r\.title \|\| r\.name \|\| ""\) === title/);
    // Discuss is clipped to DISCUSS_MOST before it leaves the View; nothing undoes on a bare key.
    assert.match(html, /var MOST = \{ title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 \};/);
    // A brief says all it carries: `context` never reaches Hive (views/discuss.ts), so no View writes one.
    assert.doesNotMatch(html.replace(/\/\*sample:begin\*\/[\s\S]*?\/\*sample:end\*\//, ""), /\bcontext\b/);
    assert.equal([...html.matchAll(/pill\.discuss\(/g)].length, [...html.matchAll(/pill\.discuss\(briefOf\(/g)].length);
    assert.doesNotMatch(html, /e\.key === "z"/);
    assert.match(html, /pill\.ready\(\)/);
    assert.match(html, /pill\.ui\.splitPane\(/);
    assert.match(html, /"\\u2039 (All claims|All themes|All observations)"/);
  });

  test(`${slug}: every sample row is scalar cells a storage.table@1 row can hold`, () => {
    const { sample } = pkg(slug);
    const lists = { research_evidence: ["claims", "interviews", "passages"], feedback_themes: ["themes", "items"], journey_map: ["stages", "lanes", "segments", "interviews", "observations"] }[slug];
    for (const key of lists) {
      for (const row of sample[key]) {
        assert.ok(Object.keys(row).length <= 64, `${key} ${row.id}: at most 64 cells`);
        for (const [k, v] of Object.entries(row)) {
          assert.match(k, /^[a-z][a-z0-9_]{0,31}$/, `${key} ${row.id}: cell ${k}`);
          assert.ok(v === null || ["string", "number", "boolean"].includes(typeof v), `${key} ${row.id}.${k} is a scalar`);
        }
      }
    }
  });
}

test("research_evidence: claims, interviews and passages agree; a withdrawn interview carries nothing", () => {
  const { sample: s } = pkg("research_evidence");
  const claims = new Set(s.claims.map((c) => c.id));
  const ivs = new Map(s.interviews.map((i) => [i.id, i]));
  const pids = new Set();
  for (const p of s.passages) {
    assert.ok(claims.has(p.claim), `${p.id} names a claim`);
    assert.ok(ivs.has(p.interview), `${p.id} names an interview`);
    assert.notEqual(ivs.get(p.interview).consent, "withdrawn", `${p.id} is not from a withdrawn interview`);
    assert.ok(["supports", "challenges"].includes(p.stance));
    assert.ok(!pids.has(p.id), `${p.id} once`);
    pids.add(p.id);
  }
  const withdrawn = s.interviews.filter((i) => i.consent === "withdrawn");
  assert.equal(withdrawn.length, 1);
  assert.equal(withdrawn[0].alias, "Withdrawn", "a withdrawn interview keeps no name");
  // Standing, as the View works it out: disputed when some interview challenges and another supports.
  const kind = (c) => {
    const ps = s.passages.filter((p) => p.claim === c);
    const sup = new Set(ps.filter((p) => p.stance === "supports").map((p) => p.interview));
    const ch = new Set(ps.filter((p) => p.stance === "challenges").map((p) => p.interview));
    if (sup.size && ch.size) return "disputed";
    return new Set([...sup, ...ch]).size <= 1 ? "thin" : "consistent";
  };
  assert.deepEqual(s.claims.map((c) => kind(c.id)), ["disputed", "consistent", "disputed", "consistent", "consistent", "thin", "disputed"]);
  assert.deepEqual([...new Set(s.passages.filter((p) => p.claim === "C1" && p.stance === "challenges").map((p) => p.interview))], ["I05", "I06"], "the wave 1 finding's challengers");
  assert.equal(s.passages.length, 18);
});

test("feedback_themes: item rows add up once deduplicated: 175 items in the window, 117 before, 13 accounts, 32 unattributed", () => {
  const { sample: s } = pkg("feedback_themes");
  const themes = new Set(s.themes.map((t) => t.id));
  const seen = new Set();
  let dups = 0;
  const cur = {}, prior = {}, accounts = new Set(), sources = {};
  let unattributed = 0;
  for (const x of s.items) {
    assert.ok(themes.has(x.theme), `${x.id} names a theme`);
    if (seen.has(x.ref)) { dups++; continue; }
    seen.add(x.ref);
    if (x.date >= "2026-11-19" && x.date <= "2026-12-18") {
      cur[x.theme] = (cur[x.theme] ?? 0) + 1;
      sources[x.source] = (sources[x.source] ?? 0) + 1;
      if (x.account) accounts.add(x.account); else unattributed++;
    } else if (x.date >= "2026-10-20" && x.date <= "2026-11-18") prior[x.theme] = (prior[x.theme] ?? 0) + 1;
    else assert.fail(`${x.id} is dated ${x.date}, outside both windows`);
  }
  assert.equal(dups, 5, "an overlapping export repeats five refs");
  assert.deepEqual(cur, { "invite-expiry": 38, "csv-import-timeouts": 41, "invite-roles": 24, "guest-sso": 15, "mobile-install-wall": 19, "pdf-export-tables": 11, "duplicate-notifications": 7, "dark-mode-tables": 6, "invite-spam": 9, "invalid-invite-page": 5 });
  assert.deepEqual(prior, { "invite-expiry": 21, "csv-import-timeouts": 9, "invite-roles": 17, "guest-sso": 15, "mobile-install-wall": 11, "pdf-export-tables": 18, "duplicate-notifications": 14, "dark-mode-tables": 6, "invite-spam": 4, "invalid-invite-page": 2 });
  assert.equal(accounts.size, 13);
  assert.equal(unattributed, 32);
  assert.deepEqual(sources, { Support: 107, "In-app": 55, Sales: 13 });
  // The one-account spike: Northwind sends 33 of csv-import-timeouts' 41.
  const nw = s.items.filter((x, i, all) => all.findIndex((y) => y.ref === x.ref) === i && x.theme === "csv-import-timeouts" && x.date >= "2026-11-19" && x.account === "Northwind").length;
  assert.equal(nw, 33);
  for (const w of s.work) assert.ok(["open", "in_progress", "blocked", "done"].includes(w.state));
});

test("journey_map: every observation sits on a known stage, lane and segment from its own interview; one stage has no evidence", () => {
  const { sample: s } = pkg("journey_map");
  const st = new Set(s.stages.map((x) => x.id));
  const ln = new Set(s.lanes.map((x) => x.id));
  const sg = new Set(s.segments.map((x) => x.id));
  const ivs = new Map(s.interviews.map((i) => [i.id, i]));
  for (const o of s.observations) {
    assert.ok(st.has(o.stage) && ln.has(o.lane) && sg.has(o.segment), `${o.id} is placed`);
    const iv = ivs.get(o.source);
    assert.ok(iv, `${o.id} names its interview`);
    assert.equal(iv.segment, o.segment, `${o.id} is its interview's segment`);
    assert.notEqual(iv.consent, "withdrawn", `${o.id} is not from a withdrawn interview`);
  }
  const gaps = [];
  for (const x of s.stages) for (const g of s.segments) if (!s.observations.some((o) => o.stage === x.id && o.segment === g.id)) gaps.push(`${x.id}/${g.id}`);
  assert.deepEqual(gaps, ["S5/email"]);
});

test("in the real app: each View publishes, mounts, says ready and works from its sample", async (t) => {
  const app = await openApp({ width: 1440, height: 900, realistic: true, signal: t.signal });
  try {
    const hub = app.hub;
    const project = rows(hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(hub, "project")[0]?.id;
    const go = (screen) => app.run(`(__pill.go({ project: ${JSON.stringify(project)}, screen: ${JSON.stringify(screen)} }), true)`);
    const inFrame = async (expression) => {
      const { targetInfos } = await app.cdp("Target.getTargets", {});
      const t = targetInfos.find((x) => x.type === "iframe" && /\/sandbox\/frame\.html/.test(x.url));
      if (!t) return { error: "no View frame" };
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
      try {
        const value = await evalInSession(app.cdp, sessionId, expression).catch((e) => (e?.exceptionDetails ? { error: JSON.stringify(e.exceptionDetails).slice(0, 300) } : Promise.reject(e)));
        return value ?? { error: "null" };
      } finally {
        await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
      }
    };
    const settle = () => new Promise((r) => setTimeout(r, 500));
    const open = async (slug) => {
      const { manifest: m, html } = pkg(slug);
      const s = slug.replace(/_/g, "-");
      if (!rows(hub, "sidebar_page").some((v) => v.project === project && v.slug === s)) cmd(hub, "sidebar_page.upsert", { project, slug: s, title: m.title, icon: m.icon, layout: m.layout, html, contracts: m.contracts });
      await go({ kind: "none" });
      await go({ kind: "view", slug: s });
      await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000);
      await settle();
      await settle();
    };
    const tabs = `[...document.querySelectorAll(".u-filterbar-tab")].map((t) => t.textContent.replace(/\\s+/g, " ").trim())`;

    await open("research_evidence");
    let f = await inFrame(`(() => ({ rows: document.querySelectorAll(".re-mx tbody tr").length, ivs: [...document.querySelectorAll(".re-ivh .re-ivid")].map((e) => e.textContent), title: document.querySelector(".u-insp-title")?.textContent, current: document.querySelector('.re-cell[aria-current="true"]')?.getAttribute("aria-label"), call: !!document.querySelector(".re-call"), tabs: ${tabs}, overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth }))()`);
    assert.equal(f.rows, 7, JSON.stringify(f));
    assert.deepEqual(f.ivs, ["I01", "I02", "I03", "I04", "I05", "I06"], "the withdrawn interview is no column");
    assert.equal(f.title, "Expired invite links are why invitees never join");
    assert.match(f.current, /^C1 with I05/);
    assert.equal(f.call, true, "the challenged finding waits on a decision");
    assert.ok(f.tabs.some((t) => /^Disputed\s*3$/.test(t)), JSON.stringify(f.tabs));
    assert.ok(f.overflow <= 0, "no sideways overflow");
    // Recode I04's challenge to C3 as support: C3 is no longer disputed; Undo brings it back.
    f = await inFrame(`(async () => { document.querySelector('.re-cell[data-c="C3"][data-i="I04"]').click(); await new Promise((r) => setTimeout(r, 200));
      const b = [...document.querySelectorAll(".re-p .u-seg button")].find((x) => x.textContent === "Supports"); b.click(); await new Promise((r) => setTimeout(r, 200));
      const after = { cell: document.querySelector('.re-cell[data-c="C3"][data-i="I04"]').textContent, tabs: ${tabs} };
      [...document.querySelectorAll(".u-insp-acts .u-btn")].find((x) => x.textContent === "Undo").click(); await new Promise((r) => setTimeout(r, 200));
      return { after, undone: { cell: document.querySelector('.re-cell[data-c="C3"][data-i="I04"]').textContent, tabs: ${tabs} } }; })()`);
    assert.equal(f.after.cell, "+1", JSON.stringify(f));
    assert.ok(f.after.tabs.some((t) => /^Disputed\s*2$/.test(t)), JSON.stringify(f));
    assert.equal(f.undone.cell, "\u22121");
    assert.ok(f.undone.tabs.some((t) => /^Disputed\s*3$/.test(t)), JSON.stringify(f));

    await open("feedback_themes");
    f = await inFrame(`(() => ({ rows: [...document.querySelectorAll(".ft-row")].map((r) => r.getAttribute("data-id")), title: document.querySelector(".u-insp-title")?.textContent, call: document.querySelector(".ft-call-h")?.textContent, tabs: ${tabs}, top: document.getElementById("ft-name").textContent + " " + document.getElementById("ft-toks").textContent, overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth }))()`);
    assert.equal(f.rows.length, 10, JSON.stringify(f));
    assert.equal(f.rows[0], "csv-import-timeouts", "sorted by change, the spike first");
    assert.equal(f.title, "Bulk CSV import times out");
    assert.equal(f.call, "Single-account spike \u00b7 80%");
    assert.ok(f.tabs.some((t) => /^One account\s*1$/.test(t)), JSON.stringify(f.tabs));
    assert.match(f.top, /175 items/);
    assert.match(f.top, /13 known accounts/);
    assert.match(f.top, /5 duplicates removed/);
    assert.match(f.top, /^Nov 19/);
    assert.ok(f.overflow <= 0, "no sideways overflow");
    f = await inFrame(`(async () => { document.querySelector('.ft-row[data-id="invite-expiry"]').click(); await new Promise((r) => setTimeout(r, 200)); return { title: document.querySelector(".u-insp-title")?.textContent, call: !!document.querySelector(".ft-call") }; })()`);
    assert.deepEqual(f, { title: "Invite links expire before people join", call: false });

    await open("journey_map");
    f = await inFrame(`(() => ({ rows: document.querySelectorAll(".jm-board tbody tr").length, stages: [...document.querySelectorAll(".jm-st")].map((e) => e.textContent), gaps: document.querySelectorAll(".jm-gap").length, title: document.querySelector(".u-insp-title")?.textContent, top: document.getElementById("jm-toks").textContent, overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth }))()`);
    assert.equal(f.rows, 6, "three lanes, two segments each");
    assert.deepEqual(f.stages, ["Get the invite", "Open the link", "Sign in", "Land in the workspace", "First task"]);
    assert.equal(f.gaps, 3, "First task, for email sign-in, in each lane");
    assert.equal(f.title, "Link has expired and the page offers no next step");
    assert.match(f.top, /1 stage without evidence/);
    assert.ok(f.overflow <= 0, "no sideways overflow");
    f = await inFrame(`(async () => { [...document.querySelectorAll("#jm-segs button")].find((b) => b.textContent === "SSO").click(); await new Promise((r) => setTimeout(r, 200));
      const sso = { rows: document.querySelectorAll(".jm-board tbody tr").length, gaps: document.querySelectorAll(".jm-gap").length };
      [...document.querySelectorAll("#jm-segs button")].find((b) => b.textContent === "Compare").click(); await new Promise((r) => setTimeout(r, 200));
      document.querySelector(".jm-gap").click(); await new Promise((r) => setTimeout(r, 200));
      return { sso, title: document.querySelector(".u-insp-title")?.textContent }; })()`);
    assert.deepEqual(f, { sso: { rows: 3, gaps: 0 }, title: "No evidence for Email sign-in at First task" });
  } finally {
    await app.close();
  }
});

// ---- The bound-slot path, in a real browser: each bundle mounted on a stub `pill` that answers its slot with
// `{ ok, data: { items: [{ id, rev, cells }], next } }` pages of scalar cells (other Views' kinds mixed in, as the
// shared `default` namespace holds them), and records every call the View makes.

const STUB = `
window.__calls = []; window.__briefs = []; window.__subs = {}; window.__revs = window.__revs || {};
window.__emit = (slot) => (window.__subs[slot] || []).forEach((f) => f({ seq: 1, kind: "invalidate" }));
const rec = (n, a) => window.__calls.push([n, JSON.parse(JSON.stringify(a === undefined ? null : a))]);
const key = (k, o) => ((o && o.scope) || "page") + "|" + k;
window.pill = {
  ready() { window.__ready = true; },
  ui: {
    splitPane(el, o) { el.classList.add("u-split"); if (innerWidth < (o.stack || 0)) el.setAttribute("data-stack", ""); el.setAttribute("data-show", o.show || "list"); return { show(v) { el.setAttribute("data-show", v); }, update() {} }; },
    filterBar(el, o) {
      let cur = Object.assign({}, o);
      const draw = () => { el.textContent = ""; const tabs = document.createElement("div"); tabs.className = "u-filterbar-tabs"; (cur.tabs || []).forEach((t) => { const b = document.createElement("button"); b.className = "u-filterbar-tab"; b.textContent = t.label + " " + t.count; b.addEventListener("click", () => o.onChange({ query: "", tab: t.id })); tabs.append(b); }); el.append(tabs); };
      draw();
      return { update(u) { cur = Object.assign(cur, u); draw(); } };
    },
  },
  contract: {
    call(slot, op, input, opts) {
      rec("contract", { slot, op, input, opts });
      if (op === "list") {
        if (!(input.limit >= 1 && input.limit <= 100)) return { ok: false, code: "invalid" };
        const all = window.__rows[slot];
        if (!all) return { ok: false, code: "unavailable" };
        const f = window.__answers.fail;
        if (f && f.slot === slot && (input.cursor || null) === f.cursor && f.times > 0) { f.times--; return { ok: false, code: f.code }; }
        if (window.__answers.infinite === slot) return { ok: true, data: { items: all.slice(0, input.limit), next: "again" }, rev: null };
        const at = input.cursor ? +input.cursor : 0;
        return { ok: true, data: { items: all.slice(at, at + input.limit), next: at + input.limit < all.length ? String(at + input.limit) : null }, rev: null };
      }
      return (window.__answers.write || []).shift() || { ok: true, data: {}, rev: "r" + (window.__calls.length) };
    },
    subscribe(slot, emit) { rec("subscribe", slot); (window.__subs[slot] = window.__subs[slot] || []).push(emit); return () => {}; },
  },
  store: {
    // As the bridge and hub answer it: get { key, value, entry_rev (0: not set), rev (the hub's, never a CAS token) };
    // set refuses a non-integer expectedRev (bad_args) and a stale one (the reducer's words), and answers { entry_rev }.
    get(k, o) { rec("store.get", { k, o }); const at = key(k, o); const v = window.__stores[at]; return { key: k, value: v === undefined ? null : v, entry_rev: window.__revs[at] || 0, rev: 98765 }; },
    set(k, v, o) {
      rec("store.set", { k, v, o });
      const at = key(k, o);
      const bad = (code, msg) => { const e = new Error(msg); e.code = code; return Promise.reject(e); };
      if (window.__answers.refuseSet) return bad(window.__answers.refuseSet, "refused");
      if (o && o.expectedRev !== undefined && !(typeof o.expectedRev === "number" && Number.isInteger(o.expectedRev) && o.expectedRev >= 0)) return bad("bad_args", "expectedRev as a revision number");
      const now = window.__revs[at] || 0;
      if (o && o.expectedRev !== undefined && o.expectedRev !== now) return bad("rejected", "the key '" + k + "' is at revision " + now + ", not " + o.expectedRev + ": read it again");
      window.__stores[at] = JSON.parse(JSON.stringify(v));
      window.__revs[at] = now + 1;
      return { kind: "sidebar_page_store", page: "spg", key: k, entry_rev: now + 1, scope: (o && o.scope) || "page" };
    },
  },
  call(tool, args) { rec("call", { tool, args }); return tool === "record.rows" ? { tool, read: true, answer: { rows: window.__records[args.collection] || [], next_cursor: null } } : null; },
  data: { list() { rec("data.list", null); return []; } },
  discuss(b) { window.__briefs.push(b); return true; },
  toast(m) { rec("toast", m); },
  menu(items) { rec("menu", items); return window.__answers.menu === undefined ? null : window.__answers.menu; },
  select(o) { rec("select", o); return (window.__answers.select || []).shift() || null; },
  confirm(o) { rec("confirm", o); return true; },
  open(t) { rec("open", t); },
  export: { csv(o) { rec("csv", o); } },
  clipboard: { write() { return true; } },
};`;

/** A `{ id, rev, cells }` row of the shared table. */
const row = (id, cells, rev = "r1") => ({ id, rev, cells });
/** Rows of other Views (and an unprefixed kind) to fill a page first, so this View's rows come on the next. */
const foreign = (n) => Array.from({ length: n }, (_, i) => row(`zz${String(i).padStart(3, "0")}`, { kind: i % 3 ? "sales.deal" : i % 2 ? "claim" : "legal.clause", title: "Not mine", theme: "x", stage: "x", lane: "x", segment: "x", claim: "L1", interview: "A1", source: "i1" }));

async function mount(browser, slug, { rows = {}, records = {}, answers = {}, stores = {}, revs = {}, width = 1440, height = 900 }) {
  const page = await browser.newPage({ viewport: { width, height } });
  const seed = `window.__rows = ${JSON.stringify(rows)}; window.__records = ${JSON.stringify(records)}; window.__answers = ${JSON.stringify(answers)}; window.__stores = ${JSON.stringify(stores)}; window.__revs = ${JSON.stringify(revs)};`;
  const { html } = pkg(slug);
  await page.setContent(`<!doctype html><html><head><meta charset="utf-8"></head><body><script>${seed}${STUB}</script>${html}</body></html>`);
  await page.waitForFunction(() => window.__ready === true, null, { timeout: 10_000 });
  await page.waitForTimeout(300);
  return page;
}
const calls = (page, name) => page.evaluate((n) => window.__calls.filter((c) => c[0] === n).map((c) => c[1]), name);
const capped = (b) => {
  assert.ok(b.title.length <= 120, `title ${b.title.length}`);
  assert.ok(!b.subject || b.subject.length <= 120);
  assert.ok(!b.kind || b.kind.length <= 40);
  assert.ok(!b.facts || b.facts.length <= 12, `facts ${b.facts?.length}`);
  for (const [k, v] of b.facts ?? []) assert.ok(k.length <= 160 && v.length <= 160, `fact ${k} ${v.length}`);
  assert.ok(!b.instruction || b.instruction.length <= 1000);
  assert.ok(!b.prompt || b.prompt.length <= 200);
  assert.equal(b.context, undefined, "nothing in a brief is hidden from the member");
};

test("live path: each View reads its bound rows through pages, by its own kinds, with no sample metadata, writes with a fresh key and its rev, and keeps Discuss in its caps", async () => {
  const { launchBrowser } = await import("./playwright-launch.mjs");
  const browser = await launchBrowser();
  try {
    // ---- Research Evidence ----
    const long = "Pricing page copy makes the annual plan look like a monthly charge ".repeat(5);
    const reRows = [
      ...foreign(120),
      row("st1", { kind: "research_evidence.study", name: "Pricing study", wave: 3, updated: "Jan 30", discussion: "Pricing research", outcome: "" }),
      row("L1", { kind: "research_evidence.claim", title: "Annual pricing confuses trial users", theme: "Pricing" }),
      row("L2", { kind: "research_evidence.claim", title: long, theme: "Pricing", finding: long }),
      row("A1", { kind: "research_evidence.interview", alias: "Ines", role: "Trial user", wave: 3, date: "Jan 20", anchor: "time", consent: "analysis" }),
      row("A2", { kind: "research_evidence.interview", alias: "Withheld", role: "Trial user", wave: 3, date: "Jan 21", anchor: "time", consent: "withdrawn" }),
      row("A3", { kind: "research_evidence.interview", alias: "Ravi", role: "Admin", wave: 3, date: "Jan 22", anchor: "time", consent: "analysis" }),
      // A cell named id or rev never stands in for the store's own.
      row("pA1", { kind: "research_evidence.passage", id: "fake", rev: "0", claim: "L1", interview: "A1", stance: "supports", anchor: "01:00", quote: "It read like twelve charges." }, "r7"),
      row("pA3", { kind: "research_evidence.passage", claim: "L1", interview: "A3", stance: "challenges", anchor: "02:00", quote: "Our finance team read it right away." }),
      row("pA2", { kind: "research_evidence.passage", claim: "L1", interview: "A2", stance: "supports", anchor: "03:00", quote: "WITHDRAWN-QUOTE" }),
      row("pA9", { kind: "research_evidence.passage", claim: "L1", interview: "A9", stance: "supports", anchor: "04:00", quote: "MISSING-INTERVIEW-QUOTE" }),
      ...Array.from({ length: 60 }, (_, i) => row(`pL2${i}`, { kind: "research_evidence.passage", claim: "L2", interview: i % 2 ? "A1" : "A3", stance: i % 3 ? "supports" : "challenges", anchor: `0${i % 9}:00`, quote: long })),
    ];
    let page = await mount(browser, "research_evidence", { rows: { passages: reRows }, records: { threads: [{ id: "thr-near", title: "Pricing research notes" }, { id: "thr-exact", title: "Pricing research" }], outcomes: [] } });
    let lists = (await calls(page, "contract")).filter((c) => c.op === "list");
    assert.equal(reRows.length, 190);
    assert.deepEqual(lists.map((c) => c.input), [{ limit: 100 }, { limit: 100, cursor: "100" }], "every page, by its cursor");
    let f = await page.evaluate(() => ({ claims: [...document.querySelectorAll(".re-mx tbody tr")].map((r) => r.getAttribute("data-id")), ivs: [...document.querySelectorAll(".re-ivh .re-ivid")].map((e) => e.textContent), text: document.body.innerText }));
    assert.deepEqual(f.claims, ["L1", "L2"], "only this View's claims");
    assert.deepEqual(f.ivs, ["A1", "A3"], "no column for a withdrawn interview");
    assert.doesNotMatch(f.text, /Invite recovery|Dec 18|Not mine|WITHDRAWN-QUOTE|MISSING-INTERVIEW-QUOTE/, "no sample metadata, no other View's rows, no withdrawn or orphaned evidence");
    assert.match(f.text, /Pricing study/);
    // A private recode: the member's store alone, keyed by the store's row id; Undo saves the shared stance back.
    await page.click('.re-cell[data-c="L1"][data-i="A1"]');
    await page.click('.re-p .u-seg button:has-text("Challenges")');
    await page.click('.u-insp-acts .u-btn:has-text("Undo")');
    const sets = (await calls(page, "store.set")).filter((c) => c.k === "research_evidence_v2:live");
    assert.equal(sets.length, 2, "saved after every change");
    assert.deepEqual(sets.map((c) => [c.o, c.v.codes]), [[{ scope: "member" }, { pA1: "challenges" }], [{ scope: "member" }, {}]]);
    assert.equal((await calls(page, "contract")).filter((c) => c.op !== "list").length, 0, "the shared rows are never written");
    // Linked in Pill by exact title; Discuss on a long claim stays within every cap.
    const link = await page.evaluate(() => [...document.querySelectorAll(".u-insp-link")].map((b) => [...b.children].map((c) => c.textContent)));
    assert.deepEqual(link, [["Discussion", "Pricing research", "\u203a"]], "the exact title, not the near one");
    await page.click('.re-mx tbody tr[data-id="L2"] th');
    await page.click('.u-insp-acts .u-btn:has-text("Discuss")');
    let briefs = await page.evaluate(() => window.__briefs);
    assert.equal(briefs.length, 1);
    capped(briefs[0]);
    assert.deepEqual(briefs[0].facts.slice(-1), [["More", "56 not listed"]], "a long list of passages names what it left out");
    assert.equal(briefs[0].facts.filter(([k]) => / (supports|challenges)$/.test(k)).length, 4);
    await page.close();

    // ---- Feedback Themes ----
    const day = (d) => `2027-01-${String(d).padStart(2, "0")}`;
    const ftRows = [
      ...foreign(110),
      row("view", { kind: "feedback_themes.view", discussion: "", outcome: "Exports" }),
      row("exports", { kind: "feedback_themes.theme", code: "E1", title: "Exports fail on large files ".repeat(8), work: "Stream exports", work_ids: "w1" }),
      ...Array.from({ length: 12 }, (_, i) => row(`i${i}`, { kind: "feedback_themes.item", theme: "exports", account: i < 8 ? "Acme" : i < 10 ? "Beta" : null, source: i % 2 ? "Support" : "In-app", ref: `R-${i}`, date: day(30 - i), text: i < 2 ? "Export stops at 50k rows." : "" })),
      row("dup", { kind: "feedback_themes.item", theme: "exports", account: "Acme", source: "Support", ref: "R-0", date: day(30), text: "" }),
      ...Array.from({ length: 4 }, (_, i) => row(`p${i}`, { kind: "feedback_themes.item", theme: "exports", account: "Acme", source: "Support", ref: `P-${i}`, date: `2026-12-${String(20 - i).padStart(2, "0")}`, text: "" })),
      ...Array.from({ length: 3 }, (_, i) => row(`b${i}`, { kind: "feedback_themes.item", theme: "billing-dates", account: "Beta", source: "Sales", ref: `B-${i}`, date: day(25), text: "" })),
    ];
    // Two work items share a title: the theme names its own by id.
    page = await mount(browser, "feedback_themes", { rows: { feedback: ftRows, work: [{ id: "w2", rev: "1", title: "Stream exports", state: "done" }, { id: "w1", rev: "1", title: "Stream exports", state: "in_progress" }] }, records: { outcomes: [{ id: "out-exact", title: "Exports" }] }, answers: { select: ["billing-dates"] }, stores: { "page|feedback_themes_v2:live": { ops: [] } }, revs: { "page|feedback_themes_v2:live": 7 } });
    f = await page.evaluate(() => ({ rows: [...document.querySelectorAll(".ft-row")].map((r) => r.getAttribute("data-id")), name: document.getElementById("ft-name").textContent, toks: document.getElementById("ft-toks").textContent, call: document.querySelector(".ft-call-h")?.textContent, work: document.querySelector(".ft-work")?.innerText, text: document.body.innerText }));
    assert.deepEqual(f.rows, ["exports", "billing-dates"], "themes by their stable keys, from item rows");
    assert.equal(f.name, "Jan 1 \u2013 Jan 30", "the window from the rows' own dates");
    assert.match(f.toks, /15 items/);
    assert.match(f.toks, /2 known accounts/);
    assert.match(f.toks, /2 unattributed/);
    assert.match(f.toks, /1 duplicate removed/);
    assert.doesNotMatch(f.text, /Nov 19|Dec 18|Northwind|Not mine/, "no sample metadata, no other View's rows");
    assert.equal(f.call, "Single-account spike \u00b7 67%");
    assert.match(f.work, /Stream exports\s*In progress/);
    await page.click('.u-insp-acts .u-btn:has-text("Discuss")');
    briefs = await page.evaluate(() => window.__briefs);
    capped(briefs[0]);
    await page.click('.u-insp-acts .u-btn:has-text("Merge")');
    await page.waitForTimeout(200);
    const opSets = (await calls(page, "store.set")).filter((c) => c.k === "feedback_themes_v2:live");
    assert.deepEqual(opSets.map((c) => c.v.ops), [[{ kind: "merge", from: "exports", into: "billing-dates" }]], "kept by theme key");
    assert.deepEqual(opSets[0].o, { expectedRev: 7 }, "the team's ops are written by compare-and-set on the key's entry_rev");
    assert.deepEqual(await page.evaluate(() => window.__stores["page|feedback_themes_v2:live"]), { ops: [{ kind: "merge", from: "exports", into: "billing-dates" }] }, "the Merge is kept");
    f = await page.evaluate(() => [...document.querySelectorAll(".ft-row")].map((r) => r.getAttribute("data-id")));
    assert.deepEqual(f, ["billing-dates"]);
    assert.equal((await calls(page, "contract")).filter((c) => c.op !== "list").length, 0, "grouping never writes the shared rows");
    await page.close();
    // A slot that never stops paging: ten pages, then the View says it shows only the first of them.
    page = await mount(browser, "feedback_themes", { rows: { feedback: ftRows.slice(110) }, answers: { infinite: "feedback" } });
    assert.equal((await calls(page, "contract")).filter((c) => c.slot === "feedback" && c.op === "list").length, 10);
    // The stub answers the same 22 rows a page: ten pages read, and the View says how many rows that really was.
    assert.match(await page.evaluate(() => document.getElementById("ft-toks").textContent), /220 rows shown, more not read/);
    await page.close();
    // Someone else's Merge lands first: this one loses the race, reads theirs, and adds its own once.
    const SK = "page|feedback_themes_v2:sample";
    const theirs = { kind: "merge", from: "invite-spam", into: "invite-roles" };
    page = await mount(browser, "feedback_themes", { stores: { [SK]: { ops: [] } }, revs: { [SK]: 3 }, answers: { select: ["invite-expiry"] } });
    await page.evaluate(([k, t]) => { window.__stores[k] = { ops: [t] }; window.__revs[k] = 4; }, [SK, theirs]);
    await page.click('.u-insp-acts .u-btn:has-text("Merge")');
    await page.waitForTimeout(1200);
    let sk = (await calls(page, "store.set")).filter((c) => c.k === "feedback_themes_v2:sample");
    assert.deepEqual(sk.map((c) => c.o.expectedRev), [3, 4], "one lost write, then one on what is kept now");
    assert.deepEqual(await page.evaluate((k) => window.__stores[k], SK), { ops: [theirs, { kind: "merge", from: "csv-import-timeouts", into: "invite-expiry" }] });
    await page.close();
    // A refusal that is no conflict is said once and never retried.
    page = await mount(browser, "feedback_themes", { stores: { [SK]: { ops: [] } }, revs: { [SK]: 3 }, answers: { select: ["invite-expiry"], refuseSet: "bad_args" } });
    const gets = (await calls(page, "store.get")).length;
    await page.click('.u-insp-acts .u-btn:has-text("Merge")');
    await page.waitForTimeout(1500);
    sk = (await calls(page, "store.set")).filter((c) => c.k === "feedback_themes_v2:sample");
    assert.equal(sk.length, 1, "no loop on a refusal");
    assert.equal((await calls(page, "store.get")).length, gets, "and no reading again");
    assert.equal((await calls(page, "toast")).filter((t) => t === "Grouping not saved").length, 1);
    await page.close();

    // ---- Journey Map ----
    const jmRows = [
      ...foreign(105),
      row("jr", { kind: "journey_map.journey", name: "Checkout" }),
      row("s1", { kind: "journey_map.stage", name: "Cart", order: 1 }),
      row("s2", { kind: "journey_map.stage", name: "Pay", order: 2 }),
      row("i1", { kind: "journey_map.interview", alias: "Ola", role: "Buyer", segment: "web", consent: "analysis" }),
      row("i2", { kind: "journey_map.interview", alias: "Withheld", role: "Buyer", segment: "web", consent: "withdrawn" }),
      row("o1", { kind: "journey_map.observation", stage: "s1", lane: "doing", segment: "web", text: "Adds a second plan to compare", source: "i1", anchor: "01:10" }),
      row("o2", { kind: "journey_map.observation", stage: "s2", lane: "stuck", segment: "app", text: "Card form rejects a valid postcode ".repeat(10), source: "i1", anchor: "02:10" }),
      row("o3", { kind: "journey_map.observation", stage: "s1", lane: "doing", segment: "web", text: "WITHDRAWN-OBS", source: "i2", anchor: "03:10" }),
      row("o4", { kind: "journey_map.observation", stage: "s2", lane: "stuck", segment: "web", text: "ORPHAN-OBS", source: "i9", anchor: "04:10" }),
      row("o5", { kind: "journey_map.observation", stage: "ghost-stage", lane: "ghost-lane", segment: "ghost-seg", text: "GHOST-OBS", source: "i2", anchor: "05:10" }),
    ];
    page = await mount(browser, "journey_map", { rows: { observations: jmRows }, answers: { select: ["s2", "stuck", "s1", "s2", "s2"], write: [{ ok: true, data: {}, rev: "r2" }, { ok: true, data: {}, rev: "r3" }, { ok: true, data: {}, rev: "r4" }, { ok: false, code: "conflict" }, { ok: false, code: "unknown_outcome" }, { ok: false, code: "denied" }] } });
    f = await page.evaluate(() => ({ obs: [...document.querySelectorAll(".jm-ob")].map((b) => b.getAttribute("data-id")).sort(), stages: [...document.querySelectorAll(".jm-st")].map((e) => e.textContent), lanes: document.querySelectorAll(".jm-board tbody tr").length, name: document.getElementById("jm-name").textContent, text: document.body.innerText }));
    assert.deepEqual(f.obs, ["o1", "o2"], "withdrawn and unknown interviews hide their observations (fail closed)");
    assert.deepEqual(f.stages, ["Cart", "Pay"]);
    assert.equal(f.lanes, 4, "lanes and segments from the live rows: 2 lanes x 2 segments");
    assert.equal(f.name, "Checkout");
    assert.doesNotMatch(f.text, /Joining from an invite|Email sign-in|WITHDRAWN-OBS|ORPHAN-OBS|GHOST|Not mine/, "a hidden observation names no stage, lane or segment either");
    // Keyboard: Enter on an observation selects it and keeps focus on it.
    await page.focus('.jm-ob[data-id="o1"]');
    await page.keyboard.press("Enter");
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-id")), "o1");
    // Two moves: the row's id in the input, a fresh key each time, the rev each write answered.
    await page.click('.u-insp-acts .u-btn:has-text("Stage")');
    await page.waitForTimeout(150);
    await page.click('.u-insp-acts .u-btn:has-text("Lane")');
    await page.waitForTimeout(150);
    let writes = (await calls(page, "contract")).filter((c) => c.op !== "list");
    assert.deepEqual(writes.map((w) => [w.slot, w.op, w.input, w.opts.expectedRev]), [["observations", "patch", { id: "o1", cells: { stage: "s2", lane: "doing" } }, "r1"], ["observations", "patch", { id: "o1", cells: { stage: "s2", lane: "stuck" } }, "r2"]]);
    assert.ok(writes.every((w) => w.opts.key && w.opts.key !== "o1"));
    assert.notEqual(writes[0].opts.key, writes[1].opts.key);
    assert.deepEqual((await calls(page, "toast")).slice(0, 2), ["o1 \u00b7 Pay \u00b7 doing", "o1 \u00b7 Pay \u00b7 stuck"], "said once each write answered ok");
    // The View's own write makes its slot change: the reload keeps Undo, which then writes against the row as reloaded.
    await page.evaluate(() => { const r = window.__rows.observations.find((x) => x.id === "o1"); window.__o1 = JSON.parse(JSON.stringify(r)); r.rev = "r3"; r.cells.stage = "s2"; r.cells.lane = "stuck"; window.__emit("observations"); });
    await page.waitForTimeout(400);
    await page.evaluate(() => { window.__answers.menu = "undo"; });
    await page.click('.u-insp-acts .u-btn[aria-label^="More for"]');
    await page.waitForTimeout(300);
    await page.evaluate(() => { window.__answers.menu = null; const i = window.__rows.observations.findIndex((x) => x.id === "o1"); window.__rows.observations[i] = window.__o1; });
    writes = (await calls(page, "contract")).filter((c) => c.op !== "list");
    assert.deepEqual([writes[2].input, writes[2].opts.expectedRev], [{ id: "o1", cells: { stage: "s2", lane: "doing" } }, "r3"], "Undo survives the reload a write sets off");
    // A conflict and an unknown outcome read the rows again rather than guessing; a refusal says so.
    const listCount = async () => (await calls(page, "contract")).filter((c) => c.op === "list").length;
    for (const [code, said] of [["conflict", "Changed elsewhere \u00b7 reloading"], ["unknown_outcome", "May have saved \u00b7 reloading"]]) {
      const before = await listCount();
      await page.click('.u-insp-acts .u-btn:has-text("Stage")');
      await page.waitForTimeout(300);
      assert.ok((await listCount()) > before, `reloaded after ${code}`);
      assert.equal((await calls(page, "toast")).at(-1), said);
    }
    const beforeDenied = await listCount();
    await page.click('.u-insp-acts .u-btn:has-text("Stage")');
    await page.waitForTimeout(300);
    assert.equal((await calls(page, "toast")).at(-1), "Not allowed here");
    assert.equal(await listCount(), beforeDenied, "a refusal is not a reason to reload");
    assert.ok(!(await calls(page, "toast")).some((t) => /not saved/i.test(t)), "no outcome is called unsaved");
    // The segment shown is the member's own; Discuss stays in its caps.
    await page.click('#jm-segs button:has-text("web")');
    assert.deepEqual((await calls(page, "store.set")).filter((c) => c.k === "journey_map_v2:seg").map((c) => [c.o, c.v]), [[{ scope: "member" }, { seg: "web" }]]);
    await page.click('#jm-segs button:has-text("Compare")');
    await page.click('.jm-ob[data-id="o2"]');
    await page.click('.u-insp-acts .u-btn:has-text("Discuss")');
    briefs = await page.evaluate(() => window.__briefs);
    capped(briefs[briefs.length - 1]);
    await page.close();
    // No live interview rows: the View stays on its sample rather than judging consent against nothing.
    page = await mount(browser, "journey_map", { rows: { observations: jmRows.filter((r) => r.cells.kind !== "journey_map.interview") } });
    assert.equal(await page.evaluate(() => document.getElementById("jm-name").textContent), "Joining from an invite");
    await page.close();

    // ---- Subscriptions and sticky live mode: empty at first (the sample), live on the slot's word, live through a
    // failed read and through an emptied slot.
    page = await mount(browser, "research_evidence", { rows: { passages: foreign(5) } });
    assert.ok((await calls(page, "subscribe")).includes("passages"), "the slot is followed even while it holds none of this View's rows");
    const words = () => page.evaluate(() => document.body.innerText);
    assert.match(await words(), /Invite recovery/);
    await page.evaluate((r) => { window.__rows.passages = r; window.__emit("passages"); }, reRows);
    await page.waitForTimeout(400);
    assert.match(await words(), /Pricing study/);
    await page.evaluate(() => { delete window.__rows.passages; window.__emit("passages"); });
    await page.waitForTimeout(400);
    assert.match(await words(), /Pricing study/, "a failed read keeps the live rows");
    // A read that fails on its second page is a failed read: the live rows stay whole, and it is tried again.
    await page.evaluate((r) => { window.__rows.passages = r; }, reRows);
    await page.waitForTimeout(1500);
    const linksBefore = (await calls(page, "call")).filter((c) => c.tool === "record.rows").length;
    const secondPages = async () => (await calls(page, "contract")).filter((c) => c.op === "list" && c.input.cursor === "100").length;
    const before2 = await secondPages();
    await page.evaluate(() => { window.__answers.fail = { slot: "passages", cursor: "100", code: "unavailable", times: 1 }; window.__emit("passages"); });
    await page.waitForTimeout(1500);
    const kept = await page.evaluate(() => ({ claims: [...document.querySelectorAll(".re-mx tbody tr")].map((r) => r.getAttribute("data-id")), toks: document.getElementById("re-toks").textContent }));
    assert.deepEqual(kept.claims, ["L1", "L2"], "never part of the rows");
    assert.doesNotMatch(kept.toks, /rows shown/, "a failed page is not a cap");
    assert.ok((await secondPages()) >= before2 + 2, "the cut-off read is tried again");
    assert.equal((await calls(page, "call")).filter((c) => c.tool === "record.rows").length, linksBefore, "the same titles are not looked up again");
    await page.evaluate((r) => { window.__rows.passages = r; window.__emit("passages"); }, foreign(5));
    await page.waitForTimeout(400);
    const emptied = await page.evaluate(() => ({ rows: document.querySelectorAll(".re-mx tbody tr").length, text: document.body.innerText }));
    assert.equal(emptied.rows, 0);
    assert.doesNotMatch(emptied.text, /Invite recovery|Pricing study/, "an emptied slot shows empty, never the sample again");
    await page.close();

    // ---- Each View keeps to the room it has: more interviews or stages than fit read as rows, never as columns that
    // break words or run into each other; and what is picked stays marked in whichever is drawn.
    const many = (n, f) => Array.from({ length: n }, (_, i) => f(i));
    page = await mount(browser, "research_evidence", { rows: { passages: [
      row("L1", { kind: "research_evidence.claim", title: "Annual pricing confuses trial users" }), row("L2", { kind: "research_evidence.claim", title: "Seats are bought late" }),
      ...many(30, (i) => row(`A${i}`, { kind: "research_evidence.interview", alias: `P${i}`, role: "Trial user", wave: 1, date: "Jan 20", anchor: "time", consent: "analysis" })),
      row("p1", { kind: "research_evidence.passage", claim: "L1", interview: "A3", stance: "supports", anchor: "01:00", quote: "It read like twelve charges." }),
      row("p2", { kind: "research_evidence.passage", claim: "L2", interview: "A4", stance: "challenges", anchor: "02:00", quote: "We bought ours up front." }),
    ] } });
    await page.click('.re-row[data-id="L2"]');
    f = await page.evaluate(() => ({ matrix: document.querySelectorAll(".re-mx").length, on: [...document.querySelectorAll('.re-row[aria-selected="true"]')].map((r) => r.getAttribute("data-id")), title: document.querySelector(".u-insp-title").textContent }));
    assert.deepEqual(f, { matrix: 0, on: ["L2"], title: "Seats are bought late" }, "thirty interviews: claims as rows, the picked one marked");
    await page.close();
    page = await mount(browser, "journey_map", { rows: { observations: [
      ...many(14, (i) => row(`s${i}`, { kind: "journey_map.stage", name: `Stage ${i}`, order: i })),
      row("i1", { kind: "journey_map.interview", alias: "Ola", role: "Buyer", segment: "web", consent: "analysis" }),
      ...many(14, (i) => row(`o${i}`, { kind: "journey_map.observation", stage: `s${i}`, lane: "doing", segment: "web", text: `Seen ${i}`, source: "i1", anchor: "01:10" })),
    ] } });
    await page.click('.jm-orow[data-id="o9"]');
    f = await page.evaluate(() => ({ board: document.querySelectorAll(".jm-board").length, stages: document.querySelectorAll(".jm-stage").length, on: [...document.querySelectorAll('.jm-orow[aria-selected="true"]')].map((r) => r.getAttribute("data-id")), title: document.querySelector(".u-insp-title").textContent }));
    assert.deepEqual(f, { board: 0, stages: 14, on: ["o9"], title: "Seen 9" }, "fourteen stages: one after another, the picked observation marked");
    await page.close();
    // On a phone the claim opened is the one marked when the list comes back.
    page = await mount(browser, "research_evidence", { width: 390, height: 844 });
    await page.evaluate(() => { document.querySelector('.re-row[data-id="C7"]').click(); [...document.querySelectorAll(".re-pbar .u-btn")][0].click(); });
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('.re-row[aria-selected="true"]')].map((r) => r.getAttribute("data-id"))), ["C7"]);
    await page.close();

    // ---- Every sample record's Discuss brief within DISCUSS_MOST.
    const sampleBriefs = async (slug, pick, act) => {
      const pg = await mount(browser, slug, {});
      const n = await pg.evaluate((sel) => document.querySelectorAll(sel).length, pick);
      for (let i = 0; i < n; i++) {
        await pg.evaluate(([sel, at]) => document.querySelectorAll(sel)[at].click(), [pick, i]);
        await pg.click(`.u-insp-acts .u-btn:has-text("${act}")`);
      }
      const all = await pg.evaluate(() => window.__briefs);
      await pg.close();
      return { n, all };
    };
    for (const [slug, pick, act, want] of [["research_evidence", ".re-mx tbody th", "Discuss", 7], ["feedback_themes", ".ft-row", "Discuss", 10], ["journey_map", ".jm-ob", "Discuss", 18], ["journey_map", ".jm-gap", "Discuss gap", 3]]) {
      const { n, all } = await sampleBriefs(slug, pick, act);
      assert.equal(n, want, `${slug} ${pick}`);
      assert.equal(all.length, n, `${slug}: a brief for each`);
      for (const b of all) capped(b);
      // What the brief asks about is in it, as facts: each claim's passages, each theme's examples, and what else was
      // seen at an observation's or a gap's stage. The sample's all fit.
      const { sample: s } = pkg(slug);
      const said = (b) => b.facts.map(([, v]) => v);
      if (slug === "research_evidence") for (const [i, c] of s.claims.entries()) {
        const ps = s.passages.filter((p) => p.claim === c.id);
        for (const p of ps) assert.ok(said(all[i]).includes(p.quote), `${c.id} says ${p.id}`);
        const stances = all[i].facts.map(([k]) => / (supports|challenges)$/.exec(k)?.[1]).filter(Boolean);
        assert.deepEqual(stances, [...ps.map((p) => p.stance)].sort(), `${c.id}: what challenges it first`);
      }
      if (slug === "feedback_themes") assert.ok(all.every((b) => b.facts.some(([k]) => /^[SFN]-\d+ · /.test(k))), "each theme says its examples");
      if (pick === ".jm-gap") for (const b of all) for (const o of s.observations.filter((x) => x.stage === "S5")) assert.ok(said(b).includes(o.text), `the gap says ${o.id}`);
    }
  } finally {
    await browser.close();
  }
});
