// The Design, Creative & 3D/CAD stock Views (wiki `niches/views-pass3-group-a`, `niches/design-creative`;
// `itm_01MACW02X37T3RRYP3FQSBNN0E`): Asset Licences, Asset Shelf, Component States and Assembly Variants, each a
// package under `crates/hub/stock_views/design_creative/<slug>/` (manifest.json, index.html, sample.json).
//
// Held here: each manifest's closed keys and frozen contracts, each bundle passing the kit's lint with its embedded
// sample equal to sample.json, the sample's own story (what each View exists to surface), and each bundle run on a
// small stand-in page against a `pill` that holds the bridge's rules: a list asks at most 100 rows and pages on
// `next`; a write names its row's `id` and a fresh key at the row's `rev`. On it each View draws its sample, goes live
// on its slots' rows with nothing of the sample left, stays live, keeps its own decisions apart from live rows, says
// Partial when it stops paging, and every Discuss brief it builds fits the bridge.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { SAMPLE_NOW, SampleDate, runBundle } from "./stock-view-harness.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const PILL = resolve(HERE, "../../..");
const DIR = join(PILL, "crates/hub/stock_views/design_creative");
const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

const VIEWS = {
  asset_licences: { title: "Asset Licences", icon: "file-text", slots: [["register", "storage.table@1", "read_only"]] },
  asset_shelf: { title: "Asset Shelf", icon: "folder", slots: [["assets", "media.assets@1", "read_only"], ["packs", "storage.kv@1", "read_write"]] },
  component_states: { title: "Component States", icon: "layout-dashboard", slots: [["coverage", "storage.table@1", "read_only"]] },
  assembly_variants: { title: "Assembly Variants", icon: "layers", slots: [["bom", "storage.table@1", "read_only"]] },
};
const KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
/** The frozen starter majors, read from the proto's own catalog. */
const STARTER = [...readFileSync(join(PILL, "crates/proto/src/view_contracts.rs"), "utf8").split("pub static STARTER_CONTRACTS")[1].split("];")[0].matchAll(/contract: "([a-z.]+@\d+)"/g)].map((m) => m[1]);
/** The bridge's limits on a `pill.discuss` brief (sidebar-pages/types.ts `DISCUSS_MOST`), but for `context`: Pill never
 * carries it (views/discuss.ts), so a View says what matters in its facts and instruction, where the member reads it. */
const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };

const read = (slug, file) => readFileSync(join(DIR, slug, file), "utf8");
const pkg = (slug) => ({ manifest: JSON.parse(read(slug, "manifest.json")), html: read(slug, "index.html"), sample: JSON.parse(read(slug, "sample.json")) });
const scriptOf = (html) => {
  const all = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  assert.equal(all.length, 1, "one script");
  return all[0][1];
};
/** What a View adds to the shared sheet and script, which have a test of their own (stock-views-kit3-shared.test.mjs). */
const ownOf = (html) => html.replace(/\/\*sheet:begin\*\/[\s\S]*\/\*sheet:end\*\//, "").replace(/\/\*parts:begin\*\/[\s\S]*\/\*parts:end\*\//, "");
const embedded = (html) => {
  const m = /var SAMPLE = \/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\/;/.exec(html);
  assert.ok(m, "SAMPLE between its markers");
  return JSON.parse(m[1]);
};

test("the catalog the manifests are checked against is the frozen eight", () => {
  assert.deepEqual(STARTER, ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"]);
});

for (const [slug, want] of Object.entries(VIEWS)) {
  test(`${slug}: the manifest has exactly its closed keys, a starter contract per slot and the Project store to fall back to`, () => {
    const { manifest: m } = pkg(slug);
    assert.deepEqual(Object.keys(m).sort(), KEYS);
    // A changed bundle is a new version, or a View already made of it is never offered the change.
    assert.deepEqual([m.spec, m.kit, m.template_version, m.niche, m.scope, m.layout], [2, 3, "2.0.0", "design_creative", "project", "full"]);
    assert.equal(m.template_id, `design_creative.${slug}`);
    assert.equal(m.title, want.title);
    assert.equal(m.icon, want.icon);
    assert.ok(ICON_NAMES.includes(m.icon), `${m.icon} is a kit icon`);
    assert.match(m.workflow_id, /^design_creative\.[a-z][a-z0-9_]*$/);
    assert.ok(m.summary.length > 0 && m.summary.length <= 200 && !m.summary.includes("\n"), "one line");
    assert.deepEqual(m.contracts.map((c) => [c.slot, c.contract, c.mode]), want.slots);
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), ["contract", "fallback", "mode", "optional", "slot"]);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(STARTER.includes(c.contract), `${c.contract} is frozen`);
      assert.equal(c.fallback, "project_store");
      assert.equal(c.optional, true);
    }
  });

  test(`${slug}: the bundle passes the kit's lint, carries sample.json as it is and reads its own slots`, () => {
    const { manifest, html, sample } = pkg(slug);
    assert.deepEqual(lintPage(html, { kit: 3 }), []);
    assert.match(html, /^<script type="application\/json" id="pill-customize">[^<]*<\/script>\n<main class="u-page u-wb sk dv [a-z]+" id="dv" data-layout="full">[\s\S]*<\/main>\n<style>[\s\S]*<\/script>\n?$/, "its settings, one <main>, then its style and script");
    assert.deepEqual(embedded(html), sample);
    const js = scriptOf(html);
    new vm.Script(js, { filename: `${slug}/index.html` });
    const slots = JSON.parse(/var SLOTS = (\[[^\]]*\])[,;]/.exec(js)[1]);
    assert.deepEqual(slots.slice().sort(), manifest.contracts.map((c) => c.slot).sort());
    for (const call of ["pill.contract.call(", "pill.contract.subscribe(", "pill.discuss(", "pill.ready()", "pill.store.set(", "pill.call(\"record.rows\""]) assert.ok(js.includes(call), call);
    assert.ok(!js.includes("pill.data.list("), "links through record.rows, never pill.data");
    assert.ok(!/limit: (?:[2-9]\d\d|1\d[1-9]|10[1-9])/.test(js), "no list asks more than 100");
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|\/\/[a-z]|position:\s*fixed|\d+d?vh\b|navigator\.clipboard/i);
    assert.doesNotMatch(html, /\b(?:thr|prj|out|itm|del|spg|ask|nod)_[0-9A-HJKMNP-TV-Z]{20,}/, "no record ids baked in");
    assert.doesNotMatch(ownOf(html), /[{;]\s*border:\s*1px solid/, "rows, tiles and cards are separated by tone, never a 1px box");
    assert.ok(Buffer.byteLength(html) < 96 * 1024, "well under the bundle limit");
  });

  test(`${slug}: a state is a word and an icon in its tone, never a badge; no ring, shadow, side rule or typed sign of its own`, () => {
    const own = ownOf(read(slug, "index.html"));
    const css = /<style>([\s\S]*?)<\/style>/.exec(own)[1];
    assert.doesNotMatch(css, /--u-(?:fault|warn|info|merged|ok)\b/, "a tone is said by data-tone, never by a rule of its own");
    assert.doesNotMatch(css, /box-shadow|border-inline-start:\s*2px|border:\s*1px/);
    assert.doesNotMatch(own, /\\u2039|\\u203a|\\u25be|\\u22ef|[\u2039\u203a\u25be\u22ef]/, "a sign is an icon");
  });
}

const days = (a, b) => Math.round((Date.parse(a) - Date.parse(b)) / 864e5);

test("asset_licences: 18 outside assets; uses outside a grant, missing proof and an ended grant each surface", () => {
  const { sample: s } = pkg("asset_licences");
  assert.equal(s.licences.length, 18);
  assert.equal(new Set(s.licences.map((r) => r.id)).size, 18);
  const covers = (r, u) => (r.territory.includes("Global") || r.territory.includes(u.market)) && r.media.includes(u.medium);
  const outside = s.licences.filter((r) => r.grant && r.uses.some((u) => !covers(r, u))).map((r) => r.id).sort();
  assert.deepEqual(outside, ["AL-004", "AL-008", "AL-009"], "US social on an EU/UK grant, print on web-only and editorial grants");
  assert.deepEqual(s.licences.filter((r) => !r.proof).map((r) => r.id).sort(), ["AL-011", "AL-012", "AL-017"]);
  assert.deepEqual(s.licences.filter((r) => r.expires && days(r.expires, s.today) < 0).map((r) => r.id), ["AL-002"]);
  assert.deepEqual(s.licences.filter((r) => !r.grant).map((r) => r.id), ["AL-017"], "a use with no grant is not a conflict, it is no grant");
});

test("asset_shelf: 240 files in 18 families, 3 grants ended; the saved pack's one blocked slot and one staged swap", () => {
  const { sample: s } = pkg("asset_shelf");
  assert.equal(s.families.length, 18);
  assert.equal(s.families.reduce((n, f) => n + f.formats.length * f.langs.length + 1, 0), 240);
  const expired = Object.entries(s.grants).filter(([, g]) => g.state === "expired").map(([k]) => k).sort();
  assert.deepEqual(expired, ["GR-2172", "GR-2188", "GR-2214"]);
  for (const g of expired) assert.ok(days(s.grants[g].ends, s.today) < 0, `${g} ended before today`);
  const fam = (id) => s.families.find((f) => f.id === id);
  const [p] = s.packs;
  assert.equal(p.slots.length, 12);
  for (const [, f, format, lang] of p.slots) assert.ok(fam(f).formats.some((x) => x.f === format) && fam(f).langs.includes(lang), `${f} has ${format} ${lang}`);
  const blocked = p.slots.filter(([, f]) => s.grants[fam(f).grant]?.state === "expired").map(([n]) => n);
  assert.deepEqual(blocked, ["Story loop FR"]);
  assert.deepEqual(Object.keys(p.staged), ["Feed 1:1 EN"]);
  assert.notEqual(p.staged["Feed 1:1 EN"][0], p.slots.find(([n]) => n === "Feed 1:1 EN")[1], "the swap changes the family");
});

test("component_states: 8 components across 2 themes and 3 sizes; absent, outdated and omitted kept apart, each omission with its reason", () => {
  const { sample: s } = pkg("component_states");
  const combos = s.components.reduce((n, c) => n + c.states.length, 0) * s.themes.length * s.sizes.length;
  assert.equal(combos, 222);
  const vals = Object.values(s.cells);
  assert.equal(vals.filter((v) => v === "absent").length, 8);
  assert.equal(vals.filter((v) => /^r\d+$/.test(v)).length, 7);
  assert.equal(vals.filter((v) => v.startsWith("omit:")).length, 18);
  for (const [k, v] of Object.entries(s.cells)) {
    const [code, state, theme, size] = k.split("|");
    const c = s.components.find((x) => x.code === code);
    assert.ok(c && c.states.includes(state) && s.themes.includes(theme) && s.sizes.includes(size), k);
    if (/^r\d+$/.test(v)) assert.ok(+v.slice(1) < +c.rev.slice(1), `${k} is older than ${c.rev}`);
    if (v.startsWith("omit:")) assert.ok(v.length > 5, `${k} says why`);
  }
  assert.equal(s.cells["BTN|Focus|Dark|Phone"], "absent", "the forgotten dark focus state, apart from the intentional touch omissions");
});

test("assembly_variants: the old connector still in one build although the receptacle counts match; do-not-fit apart from missing", () => {
  const { sample: s } = pkg("assembly_variants");
  const [a, b] = s.configs.map((c) => c.id);
  const fitted = (cfg, part) => s.rows.filter((r) => r.path.includes("/") && r[cfg]?.fit && r[cfg].part.startsWith(part)).reduce((n, r) => n + r[cfg].qty, 0);
  assert.equal(fitted(a, "CN-USBC"), fitted(b, "CN-USBC"), "USB-C receptacles: same count in both builds");
  const j1 = s.rows.find((r) => r.path === "A300/J1");
  assert.deepEqual([j1[a].part, j1[b].part], ["CN-USBC-0418", "CN-USBC-0412"]);
  const subs = s.rows.filter((r) => r[a] && r[b] && r[a].part !== r[b].part);
  assert.deepEqual(subs.map((r) => [r.path, r.note ?? null]), [["A100/LBL", "Regional"], ["A300/J1", null], ["A400/PSU", "Regional"]]);
  assert.deepEqual(s.rows.filter((r) => !r[a] || !r[b]).map((r) => r.path), ["A200/U7"], "missing: a row absent from one list");
  assert.deepEqual(s.rows.filter((r) => r[a] && r[b] && r[a].fit !== r[b].fit).map((r) => r.path), ["A200/J4", "A500/QSG-FR"], "excluded: listed, do not fit");
});

// ---- each bundle on a stand-in page ----

const plain = (v) => JSON.parse(JSON.stringify(v));
const settle = async (n = 8) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const LINK_TITLES = { threads: ["Spring campaign rights audit", "ui-kit 4.2 state coverage", "TH-200 rev C build check"], outcomes: ["Spring EMEA launch kit", "Design system 4.2 release", "TH-200 rev C pilot build"] };

/**
 * Runs a bundle's script on a stand-in page with a `pill` that holds the bridge's rules and answers each slot from
 * `live` (its rows, paged 100 at a time) or, left out, with none. `writes` answers each write in turn.
 */
async function mount(slug, { live = {}, writes = [], stored = {}, failLists = () => false, answer = null, menuPick = null, width = 1440, values = null } = {}) {
  let { html } = pkg(slug);
  if (values) html = html.replace('{"v":1,', `{"v":1,"values":${JSON.stringify(values)},`);
  const said = [];
  const briefs = [];
  const lists = [];
  const puts = [];
  const feeds = {};
  const ok = (v) => Promise.resolve(v);
  const pill = {
    ui: { timeline: (el, o) => (assert.ok(o.label && Array.isArray(o.events) && o.events.length), { update() {} }), diffViewer: (el, o) => (assert.ok(o.before.text && o.after.text), { changes: () => 1 }) },
    contract: {
      call(slot, op, input = {}, opts = {}) {
        if (op === "list") {
          lists.push({ slot, input });
          if (!Number.isInteger(input.limit) || input.limit < 1 || input.limit > 100) return ok({ ok: false, code: "invalid" });
          if (failLists(slot)) return ok({ ok: false, code: "unavailable" });
          const said = answer?.(slot, lists.length);
          if (said) return ok(said);
          const rows = live[slot] ?? [];
          const from = input.cursor ? Number(input.cursor) : 0;
          const items = rows.slice(from, from + input.limit);
          const next = from + input.limit < rows.length ? String(from + input.limit) : null;
          return ok({ ok: true, data: { items, next }, rev: "g1" });
        }
        puts.push({ slot, op, input, opts });
        return ok(writes.shift() ?? { ok: true, data: null, rev: "9" });
      },
      subscribe(slot, cb) {
        feeds[slot] = cb;
        return () => {};
      },
    },
    store: { get: (k) => (said.push(["store.get", k]), ok(stored[k] ? { value: stored[k], rev: 1 } : null)), set: (k, v) => (said.push(["store.set", k, plain(v)]), (stored[k] = plain(v)), ok({ rev: 1 })) },
    call(tool, args) {
      said.push(["call", tool, args.collection]);
      assert.equal(tool, "record.rows");
      assert.deepEqual(plain(args.fields), ["id", "title"]);
      assert.ok(args.limit <= 100);
      const rows = (LINK_TITLES[args.collection] ?? []).map((title, i) => ({ id: `${args.collection}-${i}`, title }));
      return ok({ tool: "record.rows", read: true, answer: { rows, next_cursor: null } });
    },
    data: { list: () => assert.fail("links read through record.rows") },
    discuss: (b) => (briefs.push(b), ok(true)),
    menu: (items) => ok(menuPick ? menuPick(items) : (items.find((i) => i !== "-" && !i.disabled)?.id ?? null)),
    select: (o) => ok(o.options[0].id),
    confirm: () => ok(true),
    toast: (t) => said.push(["toast", t]),
    open: (t) => (said.push(["open", t.kind, t.id]), ok(true)),
    export: { csv: (o) => (said.push(["csv", o.filename, o.rows.length]), ok(true)) },
    clipboard: { write: (t) => (assert.equal(typeof t, "string"), said.push(["copy", t]), ok(true)) },
    ready: () => said.push(["ready"]),
  };
  // Time passes by itself here: a retry is waited for.
  const clock = { now: () => SAMPLE_NOW, set: (fn, ms) => setTimeout(fn, ms), clear: clearTimeout };
  const { doc, ui } = await runBundle(html, pill, { width, narrow: width < (slug === "component_states" ? 1000 : 860), clock });
  await settle();
  /** The tabs over the list, each its count and its word: the summary strip that said the same is gone. */
  const tabs = () => ui.tabs.find((t) => t.el.id === "dv-tabs").opts.tabs.map((t) => `${t.count}${t.label}`).join("");
  return { doc, ui, said, briefs, lists, puts, feeds, tabs, $: (id) => doc.getElementById(id), toasts: () => said.filter((s) => s[0] === "toast").map((s) => s[1]) };
}

/** A row or a tile by its id, whatever is in it. */
const rowOf = (el, id) => el.querySelectorAll("[data-id]").find((n) => n.getAttribute("data-id") === id) ?? null;
const fitsBridge = (b) => {
  assert.deepEqual(Object.keys(b).filter((k) => !(k in DISCUSS_MOST)), [], "only a brief's fields");
  for (const k of ["title", "subject", "kind", "instruction", "prompt"]) if (b[k] !== undefined) assert.ok(typeof b[k] === "string" && b[k].length >= 1 && b[k].length <= DISCUSS_MOST[k], `${k}: ${b[k]?.length}`);
  assert.ok(Array.isArray(b.facts) && b.facts.length <= DISCUSS_MOST.facts);
  for (const [label, value] of b.facts) assert.ok(label.length >= 1 && label.length <= DISCUSS_MOST.fact && value.length >= 1 && value.length <= DISCUSS_MOST.fact, `${label}: ${value}`);
  assert.doesNotMatch(JSON.stringify(b), /undefined|null|NaN/);
};
const clickAll = async ($) => {
  const body = $("dv-rows");
  for (const id of body.querySelectorAll("[data-id]").map((n) => n.getAttribute("data-id"))) {
    const row = rowOf(body, id);
    if (!row) continue;
    row.click();
    assert.ok($("dv-title").textContent, `${id} opens`);
    for (const b of $("dv-insp").querySelectorAll("button")) if (!b.disabled) b.click();
    await settle(3);
  }
  for (const b of [...$("dv-attn").querySelectorAll("button"), $("dv-csv")]) b.click();
  await settle(3);
};

const FIRST = {
  asset_licences: { sel: "AL-004", attn: /^Outside grant · AL-004Spring social set · US Social/, kpis: "18All3No proof2Expiry3Outside grant", tabs: "Outside grant" },
  asset_shelf: { sel: "pack", attn: /^Expired grant · FAM-05Story loop FR · Tide pattern loop · GR-2214 ended Nov 30/, kpis: "18All8In pack3Blocked2Unknown" },
  component_states: { sel: "Button|Focus", attn: /^Absent · Button · FocusDark Phone · required · no proof/, kpis: "204All8Absent7Outdated18Omitted" },
  assembly_variants: { sel: "A300/J1", attn: /^Substitution · A300\/J1USB-C receptacle · TH-200 EU CN-USBC-0418 A · TH-200 US CN-USBC-0412 B/, kpis: "28All8Differences3Substitutions2Excluded" },
};

for (const [slug, first] of Object.entries(FIRST)) {
  test(`${slug}: unbound it draws its sample, says ready once, lists each slot at 100 and opens on the decision waiting`, async () => {
    const { said, lists, feeds, $, doc, tabs } = await mount(slug);
    const { manifest } = pkg(slug);
    assert.equal(said.filter((s) => s[0] === "ready").length, 1);
    assert.deepEqual(lists.map((l) => [l.slot, l.input.limit, l.input.cursor ?? null]).sort(), manifest.contracts.map((c) => [c.slot, 100, null]).sort());
    assert.deepEqual(Object.keys(feeds).sort(), manifest.contracts.map((c) => c.slot).sort(), "each slot followed, empty or not");
    assert.ok(said.some((s) => s[0] === "store.get"));
    assert.deepEqual(said.filter((s) => s[0] === "call").map((s) => s[2]).sort(), ["outcomes", "threads"], "links found by title through record.rows");
    assert.equal(tabs(), first.kpis);
    assert.match($("dv-attn").textContent, first.attn);
    assert.equal($("dv-rows").querySelector('[aria-selected="true"], [aria-current="true"]')?.getAttribute("data-id"), first.sel);
    assert.match($("dv-src").textContent, /^Sample/, "the sample says so until a slot answers");
    const insp = $("dv-insp");
    assert.ok($("dv-title").textContent && $("dv-sign").querySelector("pill-icon").getAttribute("label"), "its bar: the state's icon, said, and its name");
    assert.equal($("dv-more").parentElement.children.at(-1), $("dv-more"), "More sits at the end of the bar");
    const acts = $("dv-acts").children;
    assert.equal(acts[0].textContent, "Discuss");
    assert.ok(acts[0].className.split(" ").includes("pri"), "one primary: Discuss");
    assert.ok(acts.slice(1).every((b) => b.tagName === "DIV" || /\bquiet\b/.test(b.className)), "the rest are quiet, but for the pack's split button");
    assert.equal(insp.querySelectorAll(".u-btn.pri").length, 1, "one primary");
    assert.equal(doc.querySelectorAll(".u-btn.pri").length, 1);
    assert.equal(doc.querySelectorAll("h1").length, 0);
  });

  test(`${slug}: every row opens, every action runs, and every Discuss brief fits the bridge and says it is a sample`, async () => {
    const { $, briefs, said, toasts } = await mount(slug);
    await clickAll($);
    assert.ok(briefs.length > 0, "Discuss opens a brief");
    for (const b of briefs) {
      fitsBridge(b);
      assert.match(b.title, /^\[Sample\] /);
    }
    assert.ok(said.some((s) => s[0] === "csv" && s[2] > 1), "an export with rows");
    assert.ok(!toasts().some((t) => /undefined|NaN|Copy did not work/.test(t)), toasts().join(" | "));
    const sets = said.filter((s) => s[0] === "store.set");
    for (const [, , v] of sets) for (const events of Object.values(v.log ?? {})) {
      assert.ok(events.length <= 20, "a bounded log");
      for (const e of events) assert.match(e.at, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/, "a real time, never Just now");
    }
  });
}

test("Linked in Pill: the discussion and outcome found by title open by the ids record.rows gave", async () => {
  const { $, said } = await mount("asset_licences");
  const links = $("dv-insp").querySelectorAll(".u-insp-link");
  assert.deepEqual(links.map((l) => l.textContent), ["DiscussionSpring campaign rights audit", "OutcomeSpring EMEA launch kit"]);
  links[1].click();
  await settle(2);
  assert.deepEqual(said.find((s) => s[0] === "open"), ["open", "outcome", "outcomes-0"]);
});

const today = new SampleDate().toISOString().slice(0, 10);
const shift = (days) => new Date(SAMPLE_NOW + days * 864e5).toISOString().slice(0, 10);
const tableRow = (id, cells, rev = "1") => ({ id, rev, cells });

test("asset_licences live: only the register's rows, the real date, no sample register, history or provenance", async () => {
  const register = [
    tableRow("r1", { ref: "LIC-1", asset: "Studio portrait", kind: "Photo", licensor: "K. Ito", licence: "Custom grant", grant: "G-1", territory: "EU", media: "Web", expires: shift(-2), proof: "g1.pdf", uses: "Autumn site|EU|Web;Autumn social|US|Social" }),
    tableRow("r2", { ref: "LIC-2", asset: "Brand font", kind: "Font", licensor: "Type Co", licence: "Web only", grant: "G-2", territory: "Global", media: "Web", expires: shift(200), proof: null, uses: "Autumn site|Global|Web" }),
    tableRow("r3", { ref: "junk", kind: "Photo" }),
  ];
  const { $, briefs, tabs } = await mount("asset_licences", { live: { register } });
  const all = $("dv").textContent;
  assert.match($("dv-src").textContent, /^Live · 2 rows/);
  assert.equal(tabs(), "2All1No proof1Expiry1Outside grant");
  for (const sampleOnly of ["r31", "rights/asset-register.csv", "Harbour at dawn", "AL-0", "Sample"]) assert.ok(!all.includes(sampleOnly), `no ${sampleOnly} when live`);
  assert.match($("dv-attn").textContent, /^Outside grant · LIC-1Autumn social · US Social/);
  assert.ok($("dv-rows").textContent.includes(`Ended ${["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][Number(shift(-2).slice(5, 7)) - 1]}`), "expiry counted from today");
  assert.ok(!$("dv-insp").textContent.includes("History"), "no sample history");
  assert.equal($("dv-insp").querySelectorAll(".u-insp-link").length, 0, "the sample's link titles stay in the sample");
  rowOf($("dv-rows"), "LIC-2").click();
  const credit = $("dv-insp").querySelectorAll("button").filter((b) => b.textContent === "Copy credit");
  assert.equal(credit.length, 1, "one bar, at the foot on a phone");
  assert.ok(credit.every((b) => b.disabled), "no credit, no copy");
  $("dv-insp").querySelector(".u-acts .pri").click();
  await settle(2);
  fitsBridge(briefs.at(-1));
  assert.doesNotMatch(briefs.at(-1).title, /Sample/);
});

test("asset_licences: pages on next 100 at a time, and says Partial when it stops at its page cap", async () => {
  const rows = (n) => Array.from({ length: n }, (_, i) => tableRow(`r${i}`, { ref: `L-${i}`, asset: `Asset ${i}`, grant: "G", territory: "Global", media: "Web", proof: "p.pdf" }));
  const some = await mount("asset_licences", { live: { register: rows(250) } });
  assert.deepEqual(some.lists.map((l) => l.input.cursor ?? null), [null, "100", "200"]);
  assert.equal(some.tabs().slice(0, 6), "250All");
  assert.ok(!some.$("dv-src").textContent.includes("Partial"));
  const many = await mount("asset_licences", { live: { register: rows(1050) } });
  assert.equal(many.lists.length, 10, "ten pages at most");
  assert.ok(many.lists.every((l) => l.input.limit === 100));
  assert.match(many.$("dv-src").textContent, /^PartialLive · 1000 rows/);
});

test("live stays live: a reload that fails keeps the live rows, and a store snapshot never overrides them", async () => {
  let fail = false;
  const register = [tableRow("r1", { ref: "LIC-1", asset: "Studio portrait", grant: "G-1", territory: "Global", media: "Web", proof: "p.pdf" })];
  const stored = { asset_licences_v2: { requested: { "LIC-1": "2026-01-02T03:04:05.000Z" }, licences: [{ id: "AL-004", asset: "Old snapshot" }], log: {} } };
  const { $, feeds } = await mount("asset_licences", { live: { register }, stored, failLists: () => fail });
  assert.match($("dv-src").textContent, /^Live/);
  assert.ok(!$("dv").textContent.includes("Old snapshot"));
  fail = true;
  feeds.register({ seq: 2, kind: "invalidate" });
  await settle();
  assert.match($("dv-src").textContent, /^Live/, "not back to the sample");
  assert.ok($("dv-rows").textContent.includes("Studio portrait"));
});

test("asset_shelf live: families from its own kv rows, joined to the project's assets only by the ids they name", async () => {
  const assets = [
    { id: "a1", rev: "1", title: "Coast film · 16:9 · EN", mime: "video/mp4", preview_ref: null },
    { id: "a2", rev: "1", title: "Coast film · 9:16 · EN", mime: "video/mp4", preview_ref: null },
    { id: "a3", rev: "1", title: "Coast film · 9:16 · FR", mime: "video/mp4", preview_ref: null },
    { id: "a4", rev: "1", title: "Night market · 9:16 · FR", mime: "image/jpeg", preview_ref: null },
    { id: "a5", rev: "1", title: "Logo", mime: "image/svg+xml", preview_ref: null },
    { id: "x9", rev: "1", title: "Someone else's View · 1:1 · EN", mime: "image/png", preview_ref: null },
  ];
  const packs = [
    { id: "k1", rev: "1", key: "grant:G-7", value: { state: "ok", ends: shift(100) } },
    { id: "k2", rev: "1", key: "grant:G-8", value: { state: "expired", ends: shift(-10) } },
    { id: "k3", rev: "1", key: "family:Coast film", value: { grant: "G-7", kind: "Footage", assets: ["a1", "a2", "a3"] } },
    { id: "k4", rev: "1", key: "family:Night market", value: { grant: "G-8", assets: ["a4"] } },
    { id: "k6", rev: "1", key: "family:Logo", value: { assets: ["a5", "gone"] } },
    { id: "k5", rev: "4", key: "pack:autumn", value: { name: "Autumn social", rev: 2, saved: shift(-1), slots: [["Story FR", "Night market", "9:16", "FR"], ["Feed EN", "Coast film", "16:9", "EN"]] } },
  ];
  const { $, tabs } = await mount("asset_shelf", { live: { assets, packs } });
  const all = $("dv").textContent;
  for (const sampleOnly of ["240 files", "FAM-", "EMEA Spring", "shelf/", "r58", "Sample", "Someone else"]) assert.ok(!all.includes(sampleOnly), `no ${sampleOnly} when live`);
  assert.equal(tabs(), "3All2In pack1Blocked1Unknown");
  assert.match($("dv-src").textContent, /^Live · 5 files/);
  assert.match($("dv-attn").textContent, /^Expired grant · Story FRStory FR · Night market · G-8 ended/);
  const coast = rowOf($("dv-rows"), "Coast film");
  assert.ok(coast.textContent.includes("3 files"));
  const th = coast.querySelector(".sh-th");
  assert.equal(th.getAttribute("data-shape"), "wide");
  assert.equal(th.style.aspectRatio, "16 / 9");
  assert.match(th.style.width, /^min\(80%, calc\(var\(--sh-h\) \* 1\.778\)\)$/, "a landscape frame sized by its width");
});

test("asset_shelf: project assets alone never make it live; only its own kv rows do", async () => {
  const { $ } = await mount("asset_shelf", { live: { assets: [{ id: "x9", rev: "1", title: "Someone else's View · 1:1 · EN", mime: "image/png" }] } });
  assert.match($("dv-src").textContent, /^Sample240 files/);
});

const SHELF_LIVE = () => ({
  assets: [
    { id: "a1", rev: "1", title: "Coast film · 9:16 · FR", mime: "video/mp4" },
    { id: "a2", rev: "1", title: "Night market · 9:16 · FR", mime: "image/jpeg" },
  ],
  packs: [
    { id: "k1", rev: "1", key: "grant:G-7", value: { state: "ok", ends: null } },
    { id: "k2", rev: "1", key: "family:Coast film", value: { grant: "G-7", assets: ["a1"] } },
    { id: "k3", rev: "1", key: "family:Night market", value: { grant: "G-7", assets: ["a2"] } },
    { id: "pk-row", rev: "4", key: "pack:autumn", value: { name: "Autumn social", rev: 2, slots: [["Story FR", "Night market", "9:16", "FR"]] } },
  ],
});
const stageAndSave = async (m, family, next) => {
  rowOf(m.$("dv-rows"), `${family}`).click();
  m.$("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Use 9:16 FR in Autumn social").click();
  await settle(2);
  rowOf(m.$("dv-rows"), "pack").click();
  const save = m.ui.splitButtons.at(-1).opts;
  assert.deepEqual([save.label, save.disabled], [`Save rev ${next}`, false]);
  save.onPress();
  await settle();
};

test("asset_shelf: a pack put names its row's id, a fresh key each time and the row's own rev", async () => {
  const m = await mount("asset_shelf", { live: SHELF_LIVE(), writes: [{ ok: true, data: null, rev: "5" }, { ok: true, data: null, rev: "6" }] });
  await stageAndSave(m, "Coast film", 3);
  assert.equal(m.puts.length, 1);
  const [put] = m.puts;
  assert.equal(put.slot, "packs");
  assert.equal(put.op, "put");
  assert.deepEqual(plain(Object.keys(put.input).sort()), ["id", "key", "value"]);
  assert.equal(put.input.id, "pk-row");
  assert.equal(put.input.key, "pack:autumn");
  assert.deepEqual(plain(put.input.value.slots), [["Story FR", "Coast film", "9:16", "FR"]]);
  assert.equal(put.opts.expectedRev, "4", "the store row's rev, not the pack's own counter");
  assert.notEqual(put.opts.key, put.input.id);
  assert.ok(m.toasts().includes("Autumn social · rev 3 saved"));
  await stageAndSave(m, "Night market", 4);
  assert.equal(m.puts.length, 2);
  assert.notEqual(m.puts[1].opts.key, put.opts.key, "a fresh key per write");
  assert.equal(m.puts[1].opts.expectedRev, "5", "the rev the last write answered");
});

for (const [answer, toast, relists] of [
  [{ ok: false, code: "conflict" }, "Autumn social · changed elsewhere · reloading", true],
  [{ ok: false, code: "unknown_outcome" }, "May have saved · reloading", true],
  [{ ok: false, code: "denied" }, "Autumn social · not saved · denied", false],
]) {
  test(`asset_shelf: a pack put answered ${answer.code} says so, keeps the staged pack and ${relists ? "reloads" : "does not reload"}`, async () => {
    const m = await mount("asset_shelf", { live: SHELF_LIVE(), writes: [answer] });
    const before = m.lists.length;
    await stageAndSave(m, "Coast film", 3);
    assert.deepEqual(m.toasts().filter((t) => /Autumn social|May have saved/.test(t)).slice(-1), [toast]);
    assert.ok(!m.toasts().some((t) => /saved$/.test(t) && !/May have/.test(t)), "never claims it saved");
    assert.equal(m.lists.length > before, relists);
    assert.match(m.$("dv-rows").querySelector(".sh-tray").textContent, /^Autumn socialRev 2 · 1 slot · 1 change/, "still rev 2, the staged swap still there after any reload");
  });
}

test("component_states live: components and states from coverage rows; a combination with no row is absent, never current", async () => {
  const coverage = [
    tableRow("c1", { component: "Card", state: "Default", theme: "Light", size: "Desktop", status: "current", rev: "r3", component_rev: "r3", proof_ref: "del_card_r3" }),
    tableRow("c2", { component: "Card", state: "Default", theme: "Dark", size: "Desktop", status: "outdated", rev: "r1", component_rev: "r3" }),
    tableRow("c3", { component: "Card", state: "Hover", theme: "Light", size: "Phone", status: "omit", note: "No hover on touch" }),
  ];
  const { $, said, tabs } = await mount("component_states", { live: { coverage } });
  const all = $("dv").textContent;
  for (const sampleOnly of ["ui-kit 4.2", "Button", "Text field", "design/component-states.csv", "Sample"]) assert.ok(!all.includes(sampleOnly), `no ${sampleOnly} when live`);
  assert.equal(tabs(), "7All5Absent1Outdated1Omitted", "2 states x (2 themes x 2 sizes): one current, one outdated, one omitted, five absent");
  rowOf($("dv-rows"), "Card|Default").click();
  $("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Open proof Light Desktop").click();
  await settle(2);
  assert.deepEqual(said.find((s) => s[0] === "open"), ["open", "deliverable", "del_card_r3"]);
});

test("component_states: an omission is this View's own decision, kept over live rows and never a snapshot of them", async () => {
  const coverage = [tableRow("c1", { component: "Card", state: "Focus", theme: "Dark", size: "Phone", status: "absent" })];
  const m = await mount("component_states", { live: { coverage } });
  m.$("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Mark Dark Phone omitted").click();
  await settle();
  const set = m.said.filter((s) => s[0] === "store.set").at(-1);
  assert.deepEqual(plain(Object.keys(set[2]).sort()), ["log", "omits"], "decisions and a log, never the rows");
  assert.equal(set[1], "component_states_v2", "live decisions under the live key");
  assert.deepEqual(plain(set[2].omits), { "Card|Focus|Dark|Phone": { omit: "No hover on touch" } });
  assert.equal(m.tabs(), "0All0Absent0Outdated1Omitted");
});

test("assembly_variants live: the two lists by their own names and files; Trace names a part", async () => {
  const row = (id, path, config, part, more = {}) => tableRow(id, { path, config, part, rev: "A", qty: 1, fit: true, description: path, config_name: config === "base" ? "Hub Base" : "Hub Pro", config_rev: "B", config_file: `bom/${config}.csv`, ...more });
  const bom = [row("1", "P1", "base", "X-1"), row("2", "P1", "pro", "X-1"), row("3", "P1/J1", "base", "CN-NEW"), row("4", "P1/J1", "pro", "CN-OLD"), row("5", "P1/J2", "base", "CN-NEW"), row("6", "P1/J2", "pro", "CN-NEW"), row("7", "P1/D1", "pro", "LED", { fit: false })];
  const { $ } = await mount("assembly_variants", { live: { bom } });
  const all = $("dv").textContent;
  for (const sampleOnly of ["TH-200", "bom/th200", "A300", "Sample"]) assert.ok(!all.includes(sampleOnly), `no ${sampleOnly} when live`);
  assert.match($("dv-src").textContent, /^Live · bom\/base\.csv · bom\/pro\.csv/);
  assert.equal($("dv-rows").querySelector('[aria-selected="true"]')?.getAttribute("data-id"), "P1/J1");
  const trace = $("dv-insp").querySelectorAll("button").find((b) => /^Trace /.test(b.textContent));
  assert.equal(trace.textContent, "Trace CN-OLD");
  assert.match($("dv-insp").textContent, /Same part elsewhereCN-NEWP1\/J2Hub Base ×1 · Hub Pro ×1/, "each list labelled with its part");
});

test("assembly_variants: the summary strip and the tabs count the same things in both modes", async () => {
  const { $, tabs, ui } = await mount("assembly_variants");
  assert.equal(tabs(), "28All8Differences3Substitutions2Excluded");
  ui.tabs.find((t) => t.el.id === "dv-mode").pick("flat");
  await settle(2);
  const flatKpis = tabs();
  assert.match(flatKpis, /^\d+All\d+Differences\d+Substitutions\d+Excluded$/);
  const n = Number(/^(\d+)All/.exec(flatKpis)[1]);
  assert.equal($("dv-rows").querySelectorAll('[role="option"]').length, n, "All counts the rows it shows");
});

test("asset_shelf: a swap is staged into the pack's manifest, and an ended grant's variant is never used", async () => {
  const { $, said } = await mount("asset_shelf");
  const body = $("dv-rows");
  rowOf(body, "FAM-05").click();
  const insp = $("dv-insp");
  assert.match(insp.textContent, /Expired grantGR-2214EndedNov 30In packStory loop FR/);
  assert.equal(insp.querySelectorAll("button").filter((b) => b.textContent === "Use").length, 0, "no Use on an ended grant");
  rowOf(body, "FAM-14").click();
  const use = $("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Use 9:16 FR in EMEA Spring · Retail");
  use.click();
  await settle(2);
  assert.ok(said.some((s) => s[0] === "toast" && s[1] === "Story loop FR · City night timelapse"));
  rowOf(body, "pack").click();
  assert.match($("dv-insp").textContent, /Changes since rev 32 changes/);
  assert.doesNotMatch($("dv-insp").textContent, /Blocked1 slot/, "the blocked slot is replaced");
  const th = rowOf(body, "FAM-14").querySelector(".sh-th");
  assert.equal(th.getAttribute("data-shape"), "wide", "16:9 keeps its landscape frame");
});

test("assembly_variants: Trace moves to the flattened parts and finds the old connector in one build only", async () => {
  const { $ } = await mount("assembly_variants");
  assert.match($("dv-insp").textContent, /Same part elsewhereCN-USBC-0418A200\/J3TH-200 EU ×1 · TH-200 US ×1/, "the newer connector's other occurrence, labelled, never the row itself");
  const trace = $("dv-insp").querySelectorAll("button").find((b) => b.textContent === "Trace CN-USBC-0412");
  trace.click();
  await settle(2);
  assert.equal($("dv-rows").querySelector('[aria-selected="true"]')?.getAttribute("data-id"), "P:CN-USBC-0412");
  assert.match($("dv-insp").textContent, /Only in one buildCN-USBC-0412TH-200 EUNone fittedTH-200 US×1 fitted/);
  assert.match($("dv-insp").textContent, /Occurrences1A300\/J1/);
});

test("component_states: an absent combination can be marked omitted with its reason, and required again", async () => {
  const { $, tabs } = await mount("component_states");
  $("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Mark Dark Phone omitted").click();
  await settle(3);
  assert.equal(tabs(), "203All7Absent7Outdated19Omitted");
  $("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Require Dark Phone").click();
  await settle(3);
  assert.equal(tabs(), "204All8Absent7Outdated18Omitted");
});

test("a decision made in this session survives the live reloads that follow it", async () => {
  const register = [tableRow("r1", { ref: "LIC-1", asset: "Studio portrait", licensor: "K. Ito", grant: "G-1", territory: "Global", media: "Web", proof: null })];
  const lic = await mount("asset_licences", { live: { register } });
  lic.$("dv-insp").querySelectorAll("button").find((b) => b.textContent === "Log proof request").click();
  await settle();
  assert.match(lic.$("dv-insp").textContent, /Requested/);
  lic.feeds.register({ seq: 2, kind: "invalidate" });
  await settle();
  assert.match(lic.$("dv-insp").textContent, /Requested/, "still requested after a reload");
  assert.ok(!lic.$("dv-insp").querySelectorAll("button").some((b) => b.textContent === "Log proof request"));

  const coverage = [tableRow("c1", { component: "Card", state: "Focus", theme: "Dark", size: "Phone", status: "absent" })];
  const cs = await mount("component_states", { live: { coverage } });
  cs.$("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Mark Dark Phone omitted").click();
  await settle();
  cs.feeds.coverage({ seq: 2, kind: "invalidate" });
  await settle();
  assert.equal(cs.tabs(), "0All0Absent0Outdated1Omitted", "still omitted after a reload");
});

test("component_states: an omission stays on its component when the live rows come back in another order", async () => {
  const rows = [
    tableRow("a", { component: "Tab", state: "Hover", theme: "Dark", size: "Phone", status: "absent" }),
    tableRow("b", { component: "Table", state: "Hover", theme: "Dark", size: "Phone", status: "absent" }),
  ];
  const live = { coverage: rows.slice() };
  const m = await mount("component_states", { live });
  rowOf(m.$("dv-rows"), "Tab|Hover").click();
  m.$("dv-insp").querySelectorAll("button").find((b) => b.getAttribute("aria-label") === "Mark Dark Phone omitted").click();
  await settle();
  live.coverage = [rows[1], rows[0]];
  m.feeds.coverage({ seq: 2, kind: "reset" });
  await settle();
  rowOf(m.$("dv-rows"), "Tab|Hover").click();
  assert.match(m.$("dv-insp").textContent, /Dark PhoneOmitted/);
  rowOf(m.$("dv-rows"), "Table|Hover").click();
  assert.match(m.$("dv-insp").textContent, /Dark PhoneAbsent/);
});

test("sample mode keeps its decisions apart from the live ones, and dropping the sample's staged swap sticks", async () => {
  const stored = {};
  const a = await mount("asset_shelf", { stored });
  rowOf(a.$("dv-rows"), "pack").click();
  a.ui.splitButtons.at(-1).opts.onChoose("drop");
  await settle();
  assert.ok(!("asset_shelf_v2" in stored), "nothing written under the live key in sample mode");
  assert.deepEqual(stored.asset_shelf_v2_sample.staged, { "PK-1": {} });
  const b = await mount("asset_shelf", { stored });
  assert.match(b.$("dv-rows").querySelector(".sh-tray").textContent, /^EMEA Spring · RetailRev 3 · 12 slots · 1 blocked$/, "no change re-added");
  const live = await mount("asset_shelf", { stored, live: SHELF_LIVE() });
  assert.match(live.$("dv-rows").querySelector(".sh-tray").textContent, /^Autumn socialRev 2 · 1 slot$/, "sample decisions never reach live packs");
});

test("asset_shelf: each pack keeps its own history", async () => {
  const live = SHELF_LIVE();
  live.packs.push({ id: "pk-2", rev: "1", key: "pack:winter", value: { name: "Winter social", rev: 1, slots: [["Story FR", "Night market", "9:16", "FR"]] } });
  const m = await mount("asset_shelf", { live });
  await stageAndSave(m, "Coast film", 3);
  const set = m.said.filter((s) => s[0] === "store.set").at(-1)[2];
  assert.deepEqual(Object.keys(set.log).sort(), ["pack:autumn"]);
});

test("a refused first read is retried after its wait, without waiting for a slot event", async () => {
  const register = [tableRow("r1", { ref: "LIC-1", asset: "Studio portrait", grant: "G-1", territory: "Global", media: "Web", proof: "p.pdf" })];
  const m = await mount("asset_licences", { live: { register }, answer: (slot, n) => (n === 1 ? { ok: false, code: "rate_limited", retryAfterMs: 300 } : null) });
  assert.match(m.$("dv-src").textContent, /^Sample/);
  await new Promise((r) => setTimeout(r, 400));
  await settle();
  assert.match(m.$("dv-src").textContent, /^Live/);
  assert.equal(m.lists.length, 2);
});

test("live, a slot whose read fails keeps its last rows while the others refresh", async () => {
  const live = SHELF_LIVE();
  let fail = false;
  const m = await mount("asset_shelf", { live, failLists: (slot) => fail && slot === "assets" });
  assert.ok(rowOf(m.$("dv-rows"), "Coast film").textContent.includes("1 file"));
  fail = true;
  live.packs.push({ id: "k9", rev: "1", key: "family:Dune", value: { assets: [] } });
  m.feeds.packs({ seq: 2, kind: "invalidate" });
  await settle();
  assert.ok(rowOf(m.$("dv-rows"), "Coast film").textContent.includes("1 file"), "assets kept from the last good read");
  assert.ok(rowOf(m.$("dv-rows"), "Dune"), "the kv rows refreshed");
});

// ---- what each View draws that a list cannot ----

test("asset_licences: the grant map puts each use on its territory and medium, and a use past the grant's edge has no tile", async () => {
  const { $ } = await mount("asset_licences");
  const cells = () => Object.fromEntries($("dv-insp").querySelectorAll(".al-map td[data-k]").map((c) => [c.getAttribute("aria-label").split(",")[0], [c.getAttribute("data-k"), c.textContent]]));
  assert.deepEqual(cells(), { "EU Web": ["used", "1 use"], "EU Social": ["granted", "Granted"], "UK Web": ["granted", "Granted"], "UK Social": ["used", "1 use"], "US Social": ["outside", "Outside"] }, "AL-004: US social sits past an EU and UK grant");
  rowOf($("dv-rows"), "AL-002").click();
  assert.match($("dv-insp").textContent, /Grant mapEnded Nov 30/);
  assert.match($("dv-insp").textContent, /Spring launch filmGlobal · BroadcastGrant ended/, "inside the grant, but past its end: not covered");
  rowOf($("dv-rows"), "AL-017").click();
  assert.equal($("dv-insp").querySelector(".al-map"), null, "no grant, no map");
  assert.match($("dv-insp").textContent, /No grantGrantNone on fileProofNot requested/);
  const groups = $("dv-rows").querySelectorAll('[role="group"]').map((g) => [g.getAttribute("aria-label"), g.querySelectorAll('[role="option"]').length]);
  assert.deepEqual(groups, [["To settle, 8", 8], ["Clear, 10", 10]], "what needs settling first");
});

test("asset_shelf: a family stands as its formats at their own proportions, in ink where the pack uses them; the tray shows the pack's slots", async () => {
  const { $ } = await mount("asset_shelf");
  const frames = (id) => rowOf($("dv-rows"), `${id}`).querySelectorAll(".sh-well .sh-th").map((f) => [f.style.aspectRatio, f.hasAttribute("data-in")]);
  assert.deepEqual(frames("FAM-18"), [["1920 / 1080", false], ["1080 / 1920", true], ["1080 / 1080", true], ["1080 / 1350", false]], "the pack takes its 9:16 and 1:1");
  assert.equal($("dv-rows").querySelector('[data-id="FAM-16"] .sh-n').textContent, "+3", "four stand, the rest counted");
  assert.deepEqual(rowOf($("dv-rows"), "FAM-16").querySelectorAll(".sh-l").map((l) => l.textContent), ["1:1", "4:5", "9:16", "16:9"], "each named on its frame");
  const tray = $("dv-rows").querySelector(".sh-tray-f").children;
  assert.equal(tray.length, 12);
  assert.deepEqual(tray.map((f) => f.getAttribute("data-in")).filter(Boolean), ["staged", "blocked"]);
  rowOf($("dv-rows"), "FAM-14").click();
  assert.equal($("dv-insp").querySelectorAll(".sh-map td[data-k]").length, 12, "3 formats by 4 languages, a cell a file");
});

test("asset_shelf: the pack's brief says its staged swap, its blocked slot and its manifest where the member reads them", async () => {
  const { $, briefs } = await mount("asset_shelf");
  $("dv-insp").querySelector(".u-acts .pri").click();
  await settle(2);
  const b = briefs.at(-1);
  fitsBridge(b);
  const facts = Object.fromEntries(plain(b.facts));
  assert.equal(facts.Staged, "Feed 1:1 EN now Hands with lamp, was Kitchen table, morning");
  assert.equal(facts.Blocked, "Story loop FR, Tide pattern loop, GR-2214 ended Nov 30");
  assert.equal(b.instruction.split("\n").length, 13, "a lead, then one line a slot");
  assert.match(b.instruction, /\nFeed 1:1 EN: Hands with lamp 1:1 EN, GR-2234\n/);
});

test("component_states: a current proof is its screen, a gap says its word, and the sample's history is on its state", async () => {
  const { $ } = await mount("component_states");
  const cells = (id) => rowOf($("dv-rows"), `${id}`).querySelectorAll(".cs-c").map((c) => c.textContent);
  assert.deepEqual(cells("Button|Focus"), ["", "", "", "", "", "Absent"]);
  const screens = rowOf($("dv-rows"), "Button|Focus").querySelectorAll(".cs-c .cs-dev span").map((d) => [d.getAttribute("data-t"), d.getAttribute("data-z")].join(" "));
  assert.deepEqual(screens, ["Light Desktop", "Light Tablet", "Light Phone", "Dark Desktop", "Dark Tablet"], "five screens and a gap");
  assert.deepEqual(cells("Button|Loading"), ["", "r11", "", "", "", ""]);
  assert.deepEqual(cells("Button|Hover"), ["", "Omitted", "Omitted", "", "Omitted", "Omitted"]);
  assert.equal(rowOf($("dv-rows"), "Button|Focus").querySelectorAll(".cs-c").at(-1).title, "Dark Phone, required, no proof", "said in full");
  assert.match($("dv-insp").textContent, /History/, "Button Focus carries the sample's history");
});

test("assembly_variants: where the builds agree a row holds one value; where they differ it splits, only the difference in ink", async () => {
  const { $ } = await mount("assembly_variants");
  const row = (id) => rowOf($("dv-rows"), `${id}`);
  assert.equal(row("A200/J3").querySelectorAll(".av-c").length, 1);
  assert.ok(row("A200/J3").querySelector(".av-c").hasAttribute("data-same"));
  const split = row("A300/J1").querySelectorAll(".av-c");
  assert.deepEqual(split.map((c) => c.querySelector(".av-pn").textContent), ["CN-USBC-0418", "CN-USBC-0412"]);
  assert.deepEqual(split.map((c) => c.querySelectorAll("b").map((x) => x.textContent)), [["0418", "Rev A"], ["0412", "Rev B"]]);
  assert.deepEqual(row("A200/C1-C18").querySelectorAll("b").map((x) => x.textContent), ["×18", "×16"], "the same part, only its count differs");
  assert.match(row("A200/U7").textContent, /Not listed.*Missing$/);
  assert.match(row("A200").textContent, /3 differ$/, "an assembly says how many of its parts differ");
});

test("assembly_variants: flattened, a part in one build alone keeps its occurrence's word; a part number opens where it is used", async () => {
  const { $ } = await mount("assembly_variants");
  const link = $("dv-insp").querySelectorAll(".av-link").find((b) => b.textContent === "CN-USBC-0418");
  assert.equal(link.getAttribute("aria-label"), "Trace CN-USBC-0418");
  link.click();
  await settle(2);
  assert.equal($("dv-rows").querySelector('[aria-selected="true"]')?.getAttribute("data-id"), "P:CN-USBC-0418");
  const said = (part) => { const t = rowOf($("dv-rows"), `P:${part}`).querySelector(".sk-w"); return [t.textContent, t.getAttribute("data-tone")]; };
  assert.deepEqual(said("LBL-CE-01"), ["Regional", null], "an explained regional part is calm");
  assert.deepEqual(said("CN-USBC-0412"), ["Substitution", "warn"]);
  assert.deepEqual(said("IC-FEM-2401"), ["Missing", "fault"]);
});

// ---- a table cell may be a number (view_contracts.rs, FieldKind::Cells): read as its digits, never as missing ----

test("asset_licences live: numeric ref, grant, proof, credit and territory are read, never as No grant or No proof", async () => {
  const register = [
    tableRow("r1", { ref: 4711, asset: "Studio portrait", licensor: 88, licence: "Buyout", grant: 2214, territory: 49, media: "Web", proof: 0, credit: 7, uses: "Autumn site|49|Web" }),
    tableRow("r2", { ref: "LIC-2", asset: "Brand font", territory: "Global", media: "Web", uses: "Autumn site|Global|Web" }),
  ];
  const { $, tabs } = await mount("asset_licences", { live: { register } });
  assert.equal(tabs(), "2All1No proof0Expiry0Outside grant", "only the row with none is without proof");
  assert.match(rowOf($("dv-rows"), "4711").textContent, /Clear$/, "nothing to settle, under its own ref");
  rowOf($("dv-rows"), "4711").click();
  assert.match($("dv-insp").textContent, /4711 · Asset · 88.*Grant2214.*Territory49MediaWebProof0Credit7/);
  assert.equal($("dv-insp").querySelector(".al-map td[data-k]").getAttribute("aria-label"), "49 Web, granted, 1 use");
  assert.match(rowOf($("dv-rows"), "LIC-2").textContent, /No grantNo proof$/, "an empty cell is still missing");
});

test("component_states live: numeric state, rev and component_rev keep their row and their revision", async () => {
  const coverage = [
    tableRow("c1", { component: "Error page", state: 404, theme: "Light", size: "Desktop", status: "current", rev: 14, component_rev: 14 }),
    tableRow("c2", { component: "Error page", state: 404, theme: "Dark", size: "Desktop", status: "outdated", rev: 11, component_rev: 14 }),
  ];
  const { $, tabs } = await mount("component_states", { live: { coverage } });
  assert.equal(tabs(), "2All0Absent1Outdated0Omitted");
  assert.equal($("dv-rows").querySelector(".cs-gh").textContent, "Error page141 of 2");
  assert.deepEqual(rowOf($("dv-rows"), "Error page|404").querySelectorAll(".cs-c").map((c) => [c.textContent, c.title]), [["", "Light Desktop, current 14"], ["11", "Dark Desktop, outdated, proof 11"]]);
  assert.match($("dv-insp").textContent, /1 outdated proofcurrent 14Dark DesktopProof 11/);
});

test("assembly_variants live: numeric revisions that differ are a difference, and a numeric part is listed", async () => {
  const row = (id, path, config, part, rev) => tableRow(id, { path, config, part, rev, qty: 1, fit: true, description: `Part ${path}` });
  const bom = [row("1", "P1/A", 1, "BRK-9", 2), row("2", "P1/A", 2, "BRK-9", 3), row("3", "P1/B", 1, 10452, 0), row("4", "P1/B", 2, 10452, 0), row("5", 200, 1, 10452, 1), row("6", 200, 2, 10453, 1)];
  const { $, tabs } = await mount("assembly_variants", { live: { bom } });
  const cells = (id) => rowOf($("dv-rows"), `${id}`).querySelectorAll(".av-c").map((c) => c.children.filter((x) => x.className !== "av-lab").map((x) => x.textContent).join(" "));
  assert.equal(tabs(), "3All2Differences1Substitutions0Excluded");
  assert.deepEqual(cells("P1/A"), ["BRK-9 Rev 2 ×1", "BRK-9 Rev 3 ×1"], "rev 2 against rev 3, never the same");
  assert.match(rowOf($("dv-rows"), "P1/A").textContent, /Revision$/);
  assert.deepEqual(cells("P1/B"), ["10452 Rev 0 ×1"], "the same part in both, revision 0 read as 0");
  assert.deepEqual(cells("200"), ["10452 Rev 1 ×1", "10453 Rev 1 ×1"]);
  $("dv-insp").querySelectorAll(".av-link").find((b) => b.textContent === "10452").click();
  await settle(2);
  assert.equal($("dv-rows").querySelector('[aria-selected="true"]')?.getAttribute("data-id"), "P:10452");
});

test("asset_shelf live: a numeric grant finds its row; a family with none says no grant, once", async () => {
  const live = SHELF_LIVE();
  live.packs[0] = { id: "k1", rev: "1", key: "grant:9", value: { state: "ok", ends: null } };
  live.packs[1].value.grant = 9;
  delete live.packs[2].value.grant;
  const { $, briefs, tabs } = await mount("asset_shelf", { live });
  assert.equal(tabs(), "2All1In pack0Blocked1Unknown");
  assert.equal(rowOf($("dv-rows"), "Coast film").getAttribute("data-grant"), "ok");
  assert.match($("dv-insp").textContent, /Blocked1 slotStory FRNight market, no grantShow Night market/);
  $("dv-insp").querySelector(".u-acts .pri").click();
  rowOf($("dv-rows"), "Night market").click();
  $("dv-insp").querySelector(".u-acts .pri").click();
  await settle(2);
  const [pack, family] = briefs.slice(-2);
  [pack, family].forEach(fitsBridge);
  assert.equal(Object.fromEntries(plain(pack.facts)).Blocked, "Story FR, Night market, no grant");
  assert.equal(Object.fromEntries(plain(family.facts)).Grant, "None");
  assert.match(family.instruction, /^Help me replace Night market in Autumn social: it has no grant on file\. Suggest/);
});
