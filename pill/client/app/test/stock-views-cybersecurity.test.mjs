// The cybersecurity niche's remaining Built-In Views (`itm_01MACVY2S0K48M70Y0VRPCBJ8Q`): `Coverage` and `Asset Inventory`,
// each a stock View package under `crates/hub/stock_views/cybersecurity/<slug>/` (manifest.json, index.html, sample.json;
// Step 0 spec on waves/active #45166, wiki `niches/views-pass3-group-b` and `niches/cybersecurity/views`).
//
// Held here: each manifest's closed schema, an approved icon and only frozen F2 contract majors; each bundle passing the
// kit's publish rules (`lintPage`, the same ids as the hub's `sidebar_page_lint::RULES`) and the six Direction A
// house rules beside them, drawn as their sibling `Findings` is; and each sample.json realistic, adding up, and the very data the bundle embeds.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { HEvent, runBundle } from "./stock-view-harness.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const NICHE = resolve(here, "../../../crates/hub/stock_views/cybersecurity");
const PROTO = resolve(here, "../../../crates/proto/src/view_contracts.rs");
const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");
const { BUNDLE_MOST } = await load("sidebar-pages/cache");

/** The eight frozen F2 majors, in the catalog's order; read back from proto so the two cannot drift apart. */
const FROZEN = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const MANIFEST_KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
const SLOT_KEYS = ["contract", "fallback", "mode", "optional", "slot"];

/** What each view in this niche must be, as the Step 0 spec names it; `kit` 3 (wiki `stock-views-kit-3-retrofit`) at 2.0.0. */
const VIEWS = {
  coverage: { title: "Coverage", contracts: ["security.findings@1", "storage.table@1"], prefix: "cv", kit: 3 },
  asset_inventory: { title: "Asset Inventory", contracts: ["storage.table@1", "security.findings@1"], prefix: "ai", kit: 2 },
};

const read = (slug, file) => readFileSync(join(NICHE, slug, file), "utf8");
const json = (slug, file) => JSON.parse(read(slug, file));
/** The sample a bundle carries between its marks, for the preview it draws without a bound slot. */
const embedded = (html) => {
  const m = /\/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\//.exec(html);
  assert.ok(m, "the bundle embeds its sample between /*sample:begin*/ and /*sample:end*/");
  return JSON.parse(m[1]);
};
/** The bundle's own CSS, one rule per selector list. */
const rulesOf = (html) => {
  const css = (/<style>([\s\S]*?)<\/style>/.exec(html) ?? [, ""])[1].replace(/\/\*[\s\S]*?\*\//g, "");
  return [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ sel: m[1].trim(), body: m[2] }));
};
const ruleFor = (html, sel) => rulesOf(html).filter((r) => r.sel.split(",").map((s) => s.trim()).includes(sel));

/** Every border a bundle draws, as `[selector, property, value]`. */
const bordersOf = (html) =>
  rulesOf(html).flatMap((r) => [...r.body.matchAll(/(?:^|;)\s*(border(?:-(?:top|bottom|left|right|inline-start|inline-end|block-start|block-end))?)\s*:\s*([^;]*)/g)].map((b) => [r.sel, b[1], b[2].trim()]));
/**
 * The only lines a bundle may draw, as `Findings` draws them: horizontal hairlines (under the summary, the decision
 * strip, the tabs and the phone's bar, and between the ledger's rows), the 2px ink underline of a chosen summary, and
 * the 2px start rule of a callout. Never a box.
 */
const BORDER_OK = (p, [sel, prop, value]) => {
  const all = (re) => sel.split(",").every((one) => re.test(one.trim()));
  return (
    /^(0|none)$/.test(value) ||
    (prop === "border-bottom" && value === "1px solid var(--u-rule)" && all(new RegExp(`^\\.${p}-(top|attn)$|^\\.${p}-tool \\.u-filterbar-tabs$|\\.${p}-pbar$`))) ||
    (prop === "border-top" && value === "1px solid var(--u-rule)" && all(/^\.cv-mx (tbody|tfoot) (th|td)$/)) ||
    (prop === "border-bottom" && value === "2px solid transparent" && sel === `.${p}-kpi`) ||
    (prop === "border-inline-start" && value === "2px solid color-mix(in srgb, var(--u-text-2) 55%, var(--u-rule))" && sel === `.${p}-call`)
  );
};

/** What a kit 3 View adds to the shared sheet, which has a test of its own (stock-views-kit3-shared.test.mjs). */
const ownOf = (html) => html.replace(/\/\*sheet:begin\*\/[\s\S]*\/\*sheet:end\*\//, "").replace(/\/\*parts:begin\*\/[\s\S]*\/\*parts:end\*\//, "");
/** The six Direction A house rules (beside the kit's own): each returns what it found wrong, or nothing. */
const HOUSE = {
  // Achromatic: no status dots, no orange, no accent or brand hue; the fault hue is a word or a 2px edge, never a fill.
  achromatic: (html) => [
    ...rulesOf(html).filter((r) => /dot\b/.test(r.sel) || /border-radius:\s*50%/.test(r.body)).map((r) => `dot ${r.sel}`),
    // Only an edge may take it: every selector a `::before`, its `width: 2px` said in that very rule.
    ...rulesOf(html)
      .filter((r) => /background(?:-color)?:[^;]*--u-(fault|ok)/.test(r.body) && !(r.sel.split(",").every((s) => s.trim().endsWith("::before")) && /(^|;)\s*width:\s*2px\s*(;|$)/.test(r.body)))
      .map((r) => `filled with a signal hue ${r.sel}`),
    ...(html.match(/orange|--u-accent|--u-brand|hsla?\(\s*(1[5-9]|2\d|3\d)\b/gi) ?? []),
  ],
  "tabular-numerals": (html, p) => (/font-variant-numeric:\s*tabular-nums/.test(html) && /"u-num"/.test(html) ? [] : [`${p}: no tabular figures`]),
  "touch-targets": (html, p) => {
    const bad = [];
    if (!ruleFor(html, `.${p}-kpi`).some((r) => /min-height:\s*var\(--u-tap\)/.test(r.body))) bad.push(`.${p}-kpi`);
    if (!ruleFor(html, `.${p}-row`).some((r) => Number((/min-height:\s*(\d+)px/.exec(r.body) ?? [, 0])[1]) >= 44)) bad.push(`.${p}-row under 44px`);
    if (p === "cv" && !ruleFor(html, ".cv-cell").some((r) => Number((/min-height:\s*(\d+)px/.exec(r.body) ?? [, 0])[1]) >= 44)) bad.push(".cv-cell under 44px");
    return bad;
  },
  // Owner rule (pill geometry, flat tone steps): controls are pills, tiles 12-16px, no box outline, dashed line or ring.
  // A summary is words over an ink underline and a state is a word alone, as in Findings: neither is a filled pill.
  "pill-geometry": (html, p) => {
    const bad = bordersOf(html).filter((b) => !BORDER_OK(p, b)).map((b) => `${b[0]} { ${b[1]}: ${b[2]} }`);
    for (const r of rulesOf(html)) {
      for (const m of r.body.matchAll(/border-radius:\s*([^;]+)/g)) if (!/^(var\(--u-r-pill\)|999px|12px|16px)$/.test(m[1].trim())) bad.push(`${r.sel} radius ${m[1].trim()}`);
      if (/inset\s+0\s+0\s+0|dashed|box-shadow/.test(r.body)) bad.push(`${r.sel} ring, dash or shadow`);
    }
    for (const sel of [`.${p}-mode`, `.${p}-tool .u-filterbar-q > .u-input`]) if (!ruleFor(html, sel).some((r) => /border-radius:\s*var\(--u-r-pill\)/.test(r.body))) bad.push(`${sel} is not a pill`);
    if (!ruleFor(html, `.${p}-tool .u-filterbar-q > .u-input`).some((r) => /(^|;)\s*border:\s*0/.test(r.body))) bad.push("the search box is outlined");
    for (const r of rulesOf(html)) if (new RegExp(`\\.${p}-tok\\b`).test(r.sel) && /background/.test(r.body)) bad.push(`${r.sel} is filled`);
    return bad;
  },
  // The kit's minimal side panel: its helpers, one primary Discuss beside ghost actions, a start-rule callout.
  "minimal-inspector": (html, p) => {
    const bad = [];
    if (!html.includes(`class="u-split-detail u-insp ${p}-insp"`)) bad.push("the inspector is not .u-insp");
    for (const k of ["u-insp-head", "u-insp-meta", "u-insp-title", "u-insp-acts", "u-insp-sec", "u-insp-sec-h", "u-insp-lab", "u-insp-kv", "u-insp-links", "u-insp-link"]) if (!html.includes(`"${k}"`)) bad.push(`no .${k}`);
    for (const r of ruleFor(html, `.${p}-call`)) if (/(^|;)\s*background:/.test(r.body)) bad.push(`.${p}-call is filled`);
    const pri = html.match(/button\("[^"]*", "pri"/g) ?? [];
    if (pri.length !== 2 || !pri.every((b) => b.startsWith('button("Discuss"'))) bad.push(`primary buttons: ${pri.join(", ")}`);
    const acts = html.match(/(acts|foot)\.append\([^\n]*/g) ?? [];
    for (const a of acts) if (a.includes('"pri"') && a.includes('"soft"')) bad.push(`a filled action beside Discuss: ${a.slice(0, 80)}`);
    const plain = html.match(/button\("[^"]*", ""/g) ?? [];
    if (plain.length) bad.push(`buttons neither soft, quiet nor primary: ${plain.join(", ")}`);
    return bad;
  },
  // Native to Pill, on the stock View convention (waves/active #45218, #45811).
  "native-handoff": (html) =>
    ["pill.discuss(", "pill.ready()", "pill.ui.splitPane(", "pill.ui.filterBar(", "pill.contract.call(", "pill.contract.subscribe(", "PAGE_MOST = 100", "d.next", '"record.rows"', "crypto.getRandomValues", 'scope: "member"', "May have saved \\u00b7 reloading"]
      .filter((x) => !html.includes(x))
      .concat(/key: c\.id|key: a\.id|key: id\b/.test(html) ? ["a write keyed by the row id"] : [])
      .concat(/limit: (?!PAGE_MOST)\d+/.test(html) ? ["a list limit other than PAGE_MOST"] : []),
};

/** The same six for a View on kit 3, where the kit's bars, tabs, cells and sections are what is drawn. */
const HOUSE3 = {
  // No 2px edge any more: the fault's hue is an icon, a word, or a cell's tint.
  achromatic: (html) => HOUSE.achromatic(ownOf(html)).concat(rulesOf(ownOf(html)).filter((r) => /--u-(fault|ok)\b/.test(r.body)).map((r) => `a signal hue of its own ${r.sel}`)),
  "tabular-numerals": HOUSE["tabular-numerals"],
  // Every control is the kit's, a finger high; a cell or a row is never made lower than the sheet's.
  "touch-targets": (html) =>
    [".sk-cell", ".sk-row"].filter((sel) => !ruleFor(html, sel).some((r) => /min-height:\s*var\(--_wrow\)/.test(r.body))).map((sel) => `${sel} under a row's height`).concat(rulesOf(ownOf(html)).filter((r) => /(?:^|;)\s*(?:min-|max-)?height:/.test(r.body) && !/min-height:\s*0\b/.test(r.body)).map((r) => `a height of its own ${r.sel}`)),
  "pill-geometry": (html) => bordersOf(ownOf(html)).filter(([, , value]) => !/^(0|none)$/.test(value)).map((b) => b.join(" ")).concat(rulesOf(ownOf(html)).filter((r) => /border-radius|inset\s+0\s+0\s+0|dashed|box-shadow/.test(r.body)).map((r) => `${r.sel} radius, ring, dash or shadow`)),
  "minimal-inspector": (html, p) => {
    const bad = [];
    const own = ownOf(html);
    for (const k of ["u-bar-back", "u-bar-t", "u-acts", "u-pane-body", "sk-dl", "u-insp-links", "u-insp-link"]) if (!new RegExp(`"[^"]*\\b${k}\\b[^"]*"`).test(own)) bad.push(`no .${k}`);
    for (const k of ["skCall(", "skSec(", "skAttn("]) if (!own.includes(k)) bad.push(`no ${k}`);
    if (!own.includes(`<section class="u-split-detail u-pane" id="${p}-insp"`)) bad.push("the detail is not a pane");
    const pri = own.match(/skButton\("[^"]*", "pri"/g) ?? [];
    if (pri.length !== 1 || !pri[0].startsWith('skButton("Discuss"')) bad.push(`primary buttons: ${pri.join(", ")}`);
    const typed = own.match(/\\u203a|\\u2039|\\u25be|\\u22ef|[\u203a\u2039\u25be\u22ef]/g) ?? [];
    if (typed.length) bad.push(`a sign typed, not an icon: ${typed.join(" ")}`);
    return bad;
  },
  "native-handoff": (html, p) => HOUSE["native-handoff"](html, p).filter((x) => x !== "pill.ui.filterBar(").concat(["pill.ui.tabs(", "pill.ui.groupedList(", "skMenu("].filter((x) => !html.includes(x))),
};

test("the niche's two new views are each a manifest, an index.html and a sample.json (kit 3: its settings' ids too)", () => {
  for (const slug of Object.keys(VIEWS)) assert.deepEqual(readdirSync(join(NICHE, slug)).sort(), [...(VIEWS[slug].kit === 3 ? ["customize.ids.json"] : []), "index.html", "manifest.json", "sample.json"], slug);
});

test("the frozen F2 majors here are proto's starter catalog, in its order", () => {
  const rs = readFileSync(PROTO, "utf8");
  const start = rs.indexOf("pub static STARTER_CONTRACTS");
  assert.ok(start > 0, "STARTER_CONTRACTS in view_contracts.rs");
  const block = rs.slice(start, rs.indexOf("];", start));
  assert.deepEqual([...block.matchAll(/contract:\s*"([^"]+)"/g)].map((m) => m[1]), FROZEN);
});

for (const [slug, want] of Object.entries(VIEWS)) {
  test(`${slug}: its manifest is the closed spec 2 schema, an approved icon and frozen contracts`, () => {
    const m = json(slug, "manifest.json");
    assert.deepEqual(Object.keys(m).sort(), MANIFEST_KEYS, "no key more or less");
    assert.equal(m.spec, 2);
    assert.equal(m.kit, want.kit);
    if (m.kit === 3) assert.equal(m.template_version, "2.0.0");
    assert.equal(m.template_id, `cybersecurity.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+$/);
    assert.match(m.template_version, /^\d+\.\d+\.\d+$/);
    assert.equal(m.niche, "cybersecurity");
    assert.equal(m.title, want.title);
    assert.equal(m.scope, "project");
    assert.ok(["wide", "reading", "full"].includes(m.layout), m.layout);
    assert.ok(ICON_NAMES.includes(m.icon), `${m.icon} is one of the kit's approved icons (${ICON_NAMES.join(", ")})`);
    assert.match(m.workflow_id, /^cybersecurity\.[a-z_]+$/);
    assert.ok(typeof m.summary === "string" && m.summary.length > 0 && m.summary.length <= 120);
    assert.deepEqual(m.contracts.map((c) => c.contract), want.contracts);
    const slots = new Set();
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), SLOT_KEYS, c.slot);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,39}$/);
      assert.ok(!slots.has(c.slot), `slot ${c.slot} once`);
      slots.add(c.slot);
      assert.ok(FROZEN.includes(c.contract), `${c.contract} is a frozen F2 major`);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store", "a project View falls back to its project store, said outright");
    }
    // The primary slot (the one the View writes) is required; findings are read only, and optional.
    assert.deepEqual(m.contracts.filter((c) => !c.optional).map((c) => [c.contract, c.mode]), [["storage.table@1", "read_write"]]);
    assert.deepEqual(m.contracts.filter((c) => c.optional).map((c) => [c.contract, c.mode]), [["security.findings@1", "read_only"]]);
    // Every slot the bundle calls is one the manifest declares.
    const called = [...read(slug, "index.html").matchAll(/(?:listAll|call|follow)\("([a-z_]+)"/g)].map((x) => x[1]);
    assert.ok(called.length >= 2);
    for (const s of called) assert.ok(slots.has(s), `the bundle calls slot ${s}`);
  });

  test(`${slug}: the bundle passes the kit's publish rules, held to its own slots, and Direction A's 6`, () => {
    const html = read(slug, "index.html");
    const declaredSlots = json(slug, "manifest.json").contracts.map((c) => c.slot);
    assert.deepEqual(lintPage(html, { declaredSlots, kit: want.kit }), [], "0 FAIL on the kit's publish rules");
    const house = want.kit === 3 ? HOUSE3 : HOUSE;
    assert.deepEqual(Object.keys(house), Object.keys(HOUSE));
    const found = Object.fromEntries(Object.entries(house).map(([id, rule]) => [id, rule(html, want.prefix)]));
    assert.deepEqual(found, Object.fromEntries(Object.keys(HOUSE).map((id) => [id, []])), "0 FAIL on the house rules");
    assert.equal(Object.keys(HOUSE).length, 6);
    assert.ok(Buffer.byteLength(html) < BUNDLE_MOST);
    if (want.kit === 3) assert.match(html, /^<script type="application\/json" id="pill-customize">[^<]*<\/script>\n<main class="u-page u-wb sk [a-z]+" id="[a-z]+" data-layout="full">/, "its settings, then one u-page main, its layout the manifest's");
    else assert.match(html, /^<main class="u-page [a-z]+" id="[a-z]+" data-layout="full">/, "one u-page main, its layout the manifest's");
    assert.match(html, want.kit === 3 ? /<\/main>\n<style>[\s\S]*<\/script>\n?$/ : /<\/script>\n<\/main>\n?$/, "its style and script inside the main; on kit 3, after it");
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|https?:|\b\d+(d|s|l)?vh\b|position:\s*fixed/i);
  });

  test(`${slug}: sample.json is the data the bundle embeds, and nothing in it is a placeholder`, () => {
    const sample = json(slug, "sample.json");
    assert.deepEqual(embedded(read(slug, "index.html")), sample);
    const text = read(slug, "sample.json");
    assert.doesNotMatch(text, /lorem|ipsum|acme|john doe|jane doe|user \d|example\.(com|org)|https?:|todo|xxx/i);
    assert.doesNotMatch(text, /\p{Extended_Pictographic}/u);
  });
}

/* ---- the storage.table@1 cells rule (proto `FieldKind::Cells`) and the bridge's discuss caps (types.ts `DISCUSS_MOST`) ---- */

const CELL_NAME = /^[a-z][a-z0-9_]{0,31}$/;
/** What a cells object breaks of the rule: at most 64 names of that shape, each text ≤ 4 KiB, a number, a bool or null. */
const cellsBreak = (cells) => {
  const bad = [];
  if (!cells || typeof cells !== "object" || Array.isArray(cells)) return ["not an object"];
  const keys = Object.keys(cells);
  if (keys.length > 64) bad.push(`${keys.length} cells`);
  for (const k of keys) {
    const v = cells[k];
    if (!CELL_NAME.test(k)) bad.push(`name ${k}`);
    const ok = v === null || typeof v === "boolean" || (typeof v === "number" && Number.isFinite(v)) || (typeof v === "string" && Buffer.byteLength(v) <= 4096);
    if (!ok) bad.push(`${k} is ${Array.isArray(v) ? "a list" : typeof v}`);
  }
  return bad;
};
// `context` is left out on purpose: the host never carries it (`views/discuss.ts`), so a View says what matters in sight.
const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200 };
/** What a brief breaks of the bridge's checks (`bridge.ts` "discuss"): it refuses, never cuts. */
const briefBreak = (b) => {
  const bad = [];
  const line = (k, v, most) => { if (typeof v !== "string" || !v.trim() || v.length > most || /[\n\r]/.test(v)) bad.push(`${k} ${JSON.stringify(v)}`); };
  for (const k of Object.keys(b)) if (!(k in DISCUSS_MOST)) bad.push(`key ${k}`);
  line("title", b.title, DISCUSS_MOST.title);
  if (b.subject !== undefined) line("subject", b.subject, DISCUSS_MOST.subject);
  if (b.kind !== undefined) line("kind", b.kind, DISCUSS_MOST.kind);
  if (b.prompt !== undefined) line("prompt", b.prompt, DISCUSS_MOST.prompt);
  if (b.facts !== undefined) {
    if (!Array.isArray(b.facts) || b.facts.length > DISCUSS_MOST.facts) bad.push("facts");
    else for (const f of b.facts) if (!Array.isArray(f) || f.length !== 2) bad.push("a fact"); else { line("fact label", f[0], DISCUSS_MOST.fact); line("fact value", f[1], DISCUSS_MOST.fact); }
  }
  for (const k of ["instruction"]) if (b[k] !== undefined && (typeof b[k] !== "string" || !b[k].trim() || b[k].length > DISCUSS_MOST[k])) bad.push(k);
  return bad;
};

test("the no-fill guard refuses a signal hue anywhere but a 2px edge said in its own rule", () => {
  const found = (css) => HOUSE.achromatic(`<style>${css}</style>`).length;
  assert.equal(found(".x::before { width: 2px; background: var(--u-fault); }"), 0);
  for (const css of [".x { background: var(--u-fault); }", ".x::before { inset: 0; background: var(--u-fault); }", ".x::before { width: 24px; background: var(--u-fault); }", ".x, .y::before { width: 2px; background: var(--u-fault); }"]) assert.equal(found(css), 1, css);
});

test("coverage: 24 flat rows over 6 targets x 4 checks; Expired is derived from an ISO expiry, never stored", () => {
  const s = json("coverage", "sample.json");
  const cells = s.rows.map((r) => ({ id: r.id, ...r.cells }));
  for (const r of s.rows) assert.deepEqual(cellsBreak(r.cells), [], r.id);
  assert.equal(new Set(cells.map((c) => c.id)).size, 24, "ids are unique");
  assert.equal(new Set(cells.map((c) => `${c.target}|${c.lens}`)).size, 24, "one row per target and check");
  assert.equal(new Set(cells.map((c) => c.target)).size, 6);
  assert.equal(new Set(cells.map((c) => c.lens)).size, s.lenses.length);
  const iso = /^\d{4}-\d{2}-\d{2}$/;
  const eff = (c) => (c.state === "Verified" && c.expires && c.expires < s.as_of ? "Expired" : c.state);
  for (const c of cells) {
    assert.ok(["Verified", "Gap", "Pending", "Deferred", "N/A"].includes(c.state), `${c.id}: ${c.state} is a stored state`);
    for (const k of ["observed", "expires"]) if (c[k] !== undefined && c[k] !== null) assert.match(c[k], iso, `${c.id}.${k}`);
    if (c.state === "N/A") assert.ok(c.reason && c.owner === null && c.proof === null, `${c.id}: not applicable says why`);
    else assert.ok(s.owners.includes(c.owner), `${c.id}: owner ${c.owner}`);
    if (c.state === "Verified" || c.state === "Pending") assert.match(c.proof, /^rcpt-[a-z]+-[0-9a-f]{4}$/, c.id);
    if (c.state === "Gap") assert.equal(c.proof, null, `${c.id}: a gap has no proof`);
    if (c.state === "Deferred") assert.equal(c.deferred_to, s.scope.next_pass, c.id);
  }
  const by = (st) => cells.filter((c) => eff(c) === st).length;
  assert.deepEqual([cells.filter((c) => c.state !== "N/A").length, by("Verified"), by("Gap"), by("Expired"), by("Pending"), by("Deferred"), by("N/A")], [21, 14, 3, 1, 1, 2, 3]);
  const expired = cells.find((c) => eff(c) === "Expired");
  assert.ok(expired.task_title && expired.finding_id && s.history[expired.id].length >= 3, "the expired receipt has its child task, finding and history");
  for (const [id, hs] of Object.entries(s.history)) for (const h of hs) assert.match(h.at, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/, id);
  assert.ok(s.history["COV-12"].some((h) => /Reassigned/.test(h.title)), "a deferral reassigned through its history");
});

test("asset inventory: 18 flat rows across two ISO-dated snapshots, each change class honest about which side it holds", () => {
  const s = json("asset_inventory", "sample.json");
  for (const r of s.rows) assert.deepEqual(cellsBreak(r.cells), [], r.id);
  const rows = s.rows.map((r) => ({ id: r.id, ...r.cells }));
  const side = (a, p) => (a[`${p}_alias`] || a[`${p}_version`] ? true : false);
  const by = (ch) => rows.filter((a) => a.change === ch);
  assert.equal(rows.length, 18);
  assert.equal(new Set(rows.map((a) => a.id)).size, 18);
  assert.equal(new Set(rows.map((a) => a.key)).size, 18, "stable keys are unique");
  assert.deepEqual(["New", "Changed", "Unobserved", "Unmatched", "Unchanged"].map((c) => by(c).length), [3, 6, 2, 2, 5]);
  assert.match(s.review.previous, /^\d{4}-\d{2}-\d{2}$/);
  assert.match(s.review.current, /^\d{4}-\d{2}-\d{2}$/);
  for (const a of by("New")) assert.ok(!side(a, "before") && side(a, "after"), `${a.key}: in the second snapshot alone`);
  for (const a of by("Unobserved")) assert.ok(side(a, "before") && !side(a, "after") && a.last_seen === s.review.previous, `${a.key}: in the first snapshot alone`);
  for (const a of by("Unmatched")) assert.ok(a.before_alias !== a.after_alias && a.match_evidence, `${a.key}: two aliases, unconfirmed`);
  for (const a of by("Changed")) assert.ok(["alias", "version", "owner"].some((k) => a[`before_${k}`] !== a[`after_${k}`]), `${a.key}: something changed`);
  for (const a of by("Unchanged")) for (const k of ["alias", "version", "owner"]) assert.equal(a[`before_${k}`], a[`after_${k}`], `${a.key}.${k}`);
  for (const a of rows) {
    assert.equal(a.reviewed, false);
    assert.ok(a.owner === null || s.owners.includes(a.owner), `${a.key}: owner ${a.owner}`);
    for (const f of String(a.finding_ids).split(/\s+/).filter(Boolean)) assert.ok(s.findings.some((x) => x.id === f), `${a.key}: finding ${f}`);
  }
  assert.equal(rows.filter((a) => a.owner === null).length, 1, "one asset with no owner");
  assert.ok(s.review.partial, "the partial export is said, so a missing row stays unconfirmed");
});

/* ---- the bundles, run: a small DOM, the host's `pill` held to the bridge's rules, each View's own script ---- */

const SEL_PART = /^([a-z0-9-]+)?((?:#[a-zA-Z0-9_-]+|\.[a-zA-Z0-9_-]+|\[[a-z-]+(?:="[^"]*")?\])*)$/;
const compound = (src) => {
  const m = SEL_PART.exec(src.trim());
  if (!m) throw new Error(`selector ${src}`);
  const classes = [...(m[2] || "").matchAll(/\.([a-zA-Z0-9_-]+)/g)].map((x) => x[1]);
  const attrs = [...(m[2] || "").matchAll(/\[([a-z-]+)(?:="([^"]*)")?\]/g)].map((x) => [x[1], x[2]]);
  for (const x of (m[2] || "").matchAll(/#([a-zA-Z0-9_-]+)/g)) attrs.push(["id", x[1]]);
  return (el) => el.tagName && (!m[1] || el.tagName.toLowerCase() === m[1]) && classes.every((c) => el.classList.contains(c)) && attrs.every(([k, v]) => el.hasAttribute(k) && (v === undefined || el.getAttribute(k) === v));
};
const matcher = (sel) => {
  const alts = sel.split(",").map((one) => one.trim().split(/\s+(?![^[]*\])/).map(compound));
  return (el) =>
    alts.some((parts) => {
      if (!parts.at(-1)(el)) return false;
      let at = el.parentElement;
      for (let i = parts.length - 2; i >= 0; i--) {
        while (at && !parts[i](at)) at = at.parentElement;
        if (!at) return false;
        at = at.parentElement;
      }
      return true;
    });
};
class Node {
  constructor(doc, tag, text) {
    this.ownerDocument = doc;
    this.tagName = tag ? tag.toUpperCase() : null;
    this.attrs = new Map();
    this.children = [];
    this.parentElement = null;
    this._text = text ?? "";
    this.listeners = {};
    this.style = { props: {}, setProperty(k, v) { this.props[k] = v; } };
    this.tabIndex = -1;
    this.clientWidth = doc ? doc.width : 0;
    const cls = new Set();
    this.classList = { add: (...c) => c.forEach((x) => cls.add(x)), remove: (c) => cls.delete(c), contains: (c) => cls.has(c) };
    Object.defineProperty(this, "className", { get: () => [...cls].join(" "), set: (v) => (cls.clear(), String(v).split(/\s+/).filter(Boolean).forEach((x) => cls.add(x))) });
  }
  setAttribute(k, v) { this.attrs.set(k, String(v)); }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  hasAttribute(k) { return this.attrs.has(k); }
  removeAttribute(k) { this.attrs.delete(k); }
  get id() { return this.getAttribute("id") || ""; }
  append(...nodes) { for (const n of nodes) { if (n.parentElement) n.parentElement.children = n.parentElement.children.filter((c) => c !== n); n.parentElement = this; this.children.push(n); } }
  set textContent(v) { this.children = []; this._text = String(v); }
  get textContent() { return this._text + this.children.map((c) => c.textContent).join(""); }
  addEventListener(t, fn) { (this.listeners[t] ||= []).push(fn); }
  dispatch(e) { for (let at = this; at; at = at.parentElement) { e.currentTarget = at; for (const fn of at.listeners[e.type] || []) fn(e); if (e.stopped) break; } if (!e.stopped) for (const fn of this.ownerDocument.listeners[e.type] || []) fn(e); }
  click() { this.dispatch({ type: "click", target: this, stopPropagation() { this.stopped = true; }, preventDefault() {} }); }
  key(k) { const e = { type: "keydown", key: k, target: this, stopPropagation() { this.stopped = true; }, preventDefault() { this.prevented = true; } }; this.dispatch(e); return e; }
  focus() { this.ownerDocument.activeElement = this; }
  scrollIntoView() {}
  scrollTo() {}
  closest(sel) { const m = matcher(sel); for (let at = this; at; at = at.parentElement) if (m(at)) return at; return null; }
  querySelectorAll(sel) { const m = matcher(sel), out = []; const walk = (n) => n.children.forEach((c) => { if (c.tagName && m(c)) out.push(c); walk(c); }); walk(this); return out; }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
}
class Doc {
  constructor(width) { this.width = width; this.listeners = {}; this.documentElement = new Node(this, "html"); this.body = new Node(this, "body"); this.documentElement.append(this.body); this.activeElement = this.body; }
  createElement(tag) { return new Node(this, tag); }
  createTextNode(text) { return new Node(this, null, text); }
  addEventListener(t, fn) { (this.listeners[t] ||= []).push(fn); }
  getElementById(id) { return this.documentElement.querySelectorAll(`[id="${id}"]`)[0] ?? null; }
  querySelector(sel) { return this.documentElement.querySelector(sel); }
}
/** The bundle's markup (its style and script left out) built into `doc`. */
const build = (doc, html) => {
  const markup = html.replace(/<style>[\s\S]*?<\/style>/, "").replace(/<script>[\s\S]*?<\/script>/, "");
  const stack = [doc.body];
  for (const m of markup.matchAll(/<(\/?)([a-z0-9-]+)([^>]*)>|([^<]+)/g)) {
    if (m[4]) { if (m[4].trim()) stack.at(-1).append(doc.createTextNode(m[4])); continue; }
    if (m[1]) { stack.pop(); continue; }
    const n = doc.createElement(m[2]);
    for (const a of m[3].matchAll(/([a-z-]+)="([^"]*)"/g)) a[1] === "class" ? (n.className = a[2]) : n.setAttribute(a[1], a[2]);
    stack.at(-1).append(n);
    stack.push(n);
  }
};
const settle = async (n = 8) => { for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0)); };

/**
 * One View running: its markup, its own script in a fresh context, and a host whose contract slots answer as
 * `slots[slot](op, input, opts)` says (a `list` above 100 rows is refused `invalid`, as proto's `check_list` does).
 */
/** A kit 3 View run on the shared harness (its own markup), its list as wide as the frame leaves it. */
const runKit3 = async (slug, pill, width) => {
  const Elem = Object.getPrototypeOf((await runBundle("", {})).doc.body);
  if (!("clientWidth" in Elem)) Object.defineProperty(Elem, "clientWidth", { get() { return this.ownerDocument.defaultView.innerWidth < 600 ? 358 : 900; } });
  const clock = { now: () => Date.now(), set: (f, ms) => setTimeout(f, ms), clear: clearTimeout };
  const got = await runBundle(read(slug, "index.html"), pill, { width, narrow: width < 900, clock });
  got.win.crypto = globalThis.crypto;
  return got;
};

const run = async (slug, { width = 1440, slots = {}, select = [], menu = [], confirm = true, rows = {} } = {}) => {
  const html = read(slug, "index.html");
  const kit3 = VIEWS[slug].kit === 3;
  let doc = new Doc(width < 600 ? 358 : 900);
  if (!kit3) build(doc, html);
  const seen = { calls: [], briefs: [], toasts: [], opened: [], stored: [], ready: 0, subscribed: [], selectAsked: [], listeners: {} };
  const answer = (slot, op, input, opts) => {
    seen.calls.push({ slot, op, input: structuredClone(input), opts: structuredClone(opts ?? {}) });
    if (op !== "list") {
      const f = slots[slot];
      const r = f ? f(op, input, opts) : { ok: false, code: "unsupported" };
      // The slot's feed says its rows changed: the View lists again, as the hub's `invalidate` makes it.
      if (r && r.ok) setTimeout(() => (seen.listeners[slot] || []).forEach((cb) => cb({ seq: 1, kind: "invalidate" })), 0);
      return r;
    }
    if (op === "list" && !(input.limit >= 1 && input.limit <= 100)) return { ok: false, code: "invalid" };
    const f = slots[slot];
    return f ? f(op, input, opts) : { ok: true, data: { items: [], next: null }, rev: null };
  };
  const stub = (cls) => (el, o) => { el.setAttribute("data-ui", cls); return { update() {}, show(v) { el.setAttribute("data-show", v); }, destroy() {} }; };
  const pill = {
    ready: () => { seen.ready++; },
    toast: (t) => seen.toasts.push(t),
    discuss: (b) => { seen.briefs.push(structuredClone(b)); const bad = briefBreak(b); return bad.length ? Promise.reject(new Error(bad.join("; "))) : Promise.resolve(true); },
    select: (o) => { seen.selectAsked.push(o); return Promise.resolve(select.shift() ?? null); },
    menu: (items) => Promise.resolve(menu.shift() ?? null),
    confirm: () => Promise.resolve(confirm),
    open: (t) => { seen.opened.push(t); return Promise.resolve(true); },
    call: (tool, args) => Promise.resolve(tool === "record.rows" ? { tool, read: true, answer: { rows: rows[args.collection] ?? [], next_cursor: null } } : null),
    store: { get: (k, o) => Promise.resolve(null), set: (k, v, o) => { seen.stored.push({ k, o }); return Promise.resolve(true); } },
    export: { csv: () => Promise.resolve(true) },
    clipboard: { write: () => Promise.resolve(true) },
    contract: { call: (slot, op, input, opts) => Promise.resolve(answer(slot, op, input, opts)), subscribe: (slot, cb) => { seen.subscribed.push(slot); (seen.listeners[slot] ||= []).push(cb); return () => {}; } },
    ui: {
      splitPane: (el, o) => { if (width < o.stack) el.setAttribute("data-stack", ""); el.setAttribute("data-show", "list"); return { show(v) { el.setAttribute("data-show", v); }, update() {} }; },
      filterBar: (el, o) => { seen.filter = o; return { update(u) { if (u.active) seen.active = u.active; } }; },
      timeline: (el, o) => { el.textContent = o.events.map((e) => `${e.at} ${e.title}`).join("\n"); seen.events = o.events; },
    },
  };
  let ui = null;
  if (kit3) {
    pill.ui = { timeline: pill.ui.timeline };
    ({ doc, ui } = await runKit3(slug, pill, width));
    // A search and a tab, as a person makes them.
    seen.filter = { onChange({ query, tab }) { const q = doc.querySelector(".u-bar-q input"); q.value = query; q.dispatchEvent(new HEvent("input")); if (tab !== ui.tabs[0].active) ui.tabs[0].pick(tab); } };
  }
  const ctx = { document: doc, pill, innerWidth: width, innerHeight: 900, setTimeout, clearTimeout, crypto: globalThis.crypto, Uint8Array, Promise, JSON, CSS: { escape: (s) => String(s) }, addEventListener() {}, console };
  ctx.window = ctx;
  const vm = await import("node:vm");
  if (!kit3) vm.runInNewContext(/<script>([\s\S]*)<\/script>/.exec(html)[1], ctx, { filename: `${slug}/index.html` });
  await settle();
  const $ = (sel) => doc.querySelector(sel);
  const $$ = (sel) => doc.documentElement.querySelectorAll(sel);
  const btn = (scope, label) => doc.querySelector(scope).querySelectorAll("button").find((b) => b.textContent.trim().startsWith(label));
  return { doc, seen, ui, $, $$, btn, settle };
};
/** A bound slot of `rows` (`{ id, rev, cells }`), paged 100 at a time with an opaque cursor, as the hub pages. */
/**
 * A bound storage.table@1 slot of `rows` (`{ id, rev, cells }`, changed in place), paged 100 at a time with an opaque
 * cursor, as the hub pages. `patch` is the store's compare-and-set merge: a null cell removes it, a left-out one stays,
 * `expectedRev: "0"` makes a row not there yet. `extra.patch` may answer first (a refusal, a lost answer); when it says
 * ok, the merge still happens.
 */
const paged = (rows, extra = {}) => (op, input, opts) => {
  if (op === "list") {
    const from = input.cursor ? Number(input.cursor.slice(1)) : 0;
    const page = rows.slice(from, from + input.limit);
    return { ok: true, data: { items: page.map((r) => structuredClone(r)), next: from + input.limit < rows.length ? `c${from + input.limit}` : null }, rev: null };
  }
  if (op !== "patch") return { ok: false, code: "unsupported" };
  const said = extra.patch ? extra.patch(input, opts) : null;
  if (said && !said.ok) return said;
  let row = rows.find((r) => r.id === input.id);
  if (!row) {
    if (opts.expectedRev !== "0") return { ok: false, code: "conflict" };
    row = { id: input.id, rev: "0", cells: {} };
    rows.push(row);
  } else if (opts.expectedRev !== row.rev) return { ok: false, code: "conflict" };
  for (const [k, v] of Object.entries(input.cells)) if (v === null) delete row.cells[k]; else row.cells[k] = v;
  row.rev = String(Number(row.rev) + 1);
  return { ok: true, data: null, rev: row.rev };
};

test("coverage, run: the sample at once, ready once, every list at most 100, subscribed, the member's own store", async () => {
  const v = await run("coverage");
  assert.equal(v.seen.ready, 1);
  assert.equal(v.$("#cv-mode").textContent, "Sample", "an empty bound slot keeps the sample, said");
  assert.ok(v.seen.calls.filter((c) => c.op === "list").every((c) => c.input.limit === 100));
  assert.deepEqual(v.seen.subscribed.sort(), ["coverage", "findings"]);
  assert.equal(v.$$(".cv-cell").length, 24);
  assert.equal(v.$$('.cv-cell[aria-disabled="true"]').length, 3, "N/A cells say they are not actionable");
  assert.equal(v.$('.cv-cell[data-id="COV-01"]').getAttribute("data-state"), "Expired", "derived from a past expiry");
  assert.ok(!v.$("#cv-attn").hasAttribute("role"), "buttons sit outside the status region");
  assert.equal(v.$("#cv-attn").querySelectorAll('[role="status"] button').length, 0);
  v.$('.cv-cell[data-id="COV-04"]').click();
  v.btn("#cv-insp .u-acts", "Assign").click();
  await v.settle();
  // The sample answers here alone: the bound slot never sees a write.
  assert.ok(!v.seen.calls.some((c) => c.op === "patch"));
});

test("coverage, run: every one of the 21 checks opens a Discuss brief the bridge takes", async () => {
  const v = await run("coverage");
  const ids = v.$$(".cv-cell").filter((b) => b.getAttribute("data-state") !== "N/A").map((b) => b.getAttribute("data-id"));
  assert.equal(ids.length, 21);
  for (const id of ids) {
    v.$(`.cv-cell[data-id="${id}"]`).click();
    v.btn("#cv-insp .u-acts", "Discuss").click();
  }
  await v.settle();
  assert.equal(v.seen.briefs.length, 21);
  for (const b of v.seen.briefs) { assert.deepEqual(briefBreak(b), [], b.subject); assert.ok(!("context" in b), b.subject); }
  assert.ok(v.seen.briefs.every((b) => b.facts.every((f) => f[1] !== "undefined" && f[1] !== "null")));
  assert.equal(v.seen.toasts.filter((t) => /could not open/.test(t)).length, 0);
});

test("coverage, run: every row and column says its verified of required, and they foot to the headline", async () => {
  const v = await run("coverage");
  const read2 = (el) => el.textContent.split("/").map(Number);
  const add = (list) => list.reduce(([a, b], [c, d]) => [a + c, b + d], [0, 0]);
  const rows = v.$$(".cv-mx tbody .cv-n").map(read2);
  const foot = v.$$(".cv-mx tfoot .u-num").map(read2);
  assert.equal(rows.length, 6);
  assert.equal(foot.length, 5, "four checks and the whole");
  assert.deepEqual(add(rows), [14, 21]);
  assert.deepEqual(add(foot.slice(0, 4)), [14, 21]);
  assert.deepEqual(foot[4], [14, 21]);
  assert.match(v.$("#cv-scope").textContent, /^14 of 21 verified/, "the headline's own");
});

test("coverage, run: a check with no events has no empty History, and each day is said as Pill says it", async () => {
  const v = await run("coverage");
  v.$('.cv-cell[data-id="COV-06"]').click();
  assert.ok(!v.$("#cv-insp").textContent.includes("History"));
  v.$('.cv-cell[data-id="COV-02"]').click();
  const said = v.$("#cv-insp").textContent;
  assert.ok(said.includes("History") && said.includes("Dec 18") && said.includes("Jan 17, 2027"), said);
  assert.doesNotMatch(said, /\d{4}-\d{2}-\d{2}/, "no ISO day in sight");
});

test("coverage, run: a check's linked finding is a fact the member sees, never a hidden context", async () => {
  const v = await run("coverage");
  v.$('.cv-cell[data-id="COV-01"]').click();
  v.btn("#cv-insp .u-acts", "Discuss").click();
  await v.settle();
  const b = v.seen.briefs[0];
  assert.deepEqual(b.facts.find((f) => f[0] === "Finding"), ["Finding", "FND-014 \u00b7 OpenSSL X.509 name-constraint bypass"]);
  assert.ok(!("context" in b));
});

const liveCoverage = (n) =>
  Array.from({ length: n }, (_, i) => {
    const s = json("coverage", "sample.json").rows[i % 24];
    return { id: `cov-${i}`, rev: "1", cells: { ...s.cells, target: `${s.cells.target}-${Math.floor(i / 24)}`, owner: s.cells.owner ? `Owner ${i % 3}` : null, pass: "Release 9", next_pass: "Release 10" } };
  });

test("coverage, live: pages of 100 followed to the end, rows not sample, owners from the rows, the inspector following the selection", async () => {
  const rows = liveCoverage(120);
  const v = await run("coverage", { slots: { coverage: paged(rows) } });
  const lists = v.seen.calls.filter((c) => c.slot === "coverage" && c.op === "list");
  assert.deepEqual(lists.slice(-2).map((c) => c.input), [{ limit: 100 }, { limit: 100, cursor: "c100" }]);
  assert.equal(v.$("#cv-mode").textContent, "", "live, not sample");
  const required = rows.filter((r) => r.cells.state !== "N/A").length;
  assert.match(v.$("#cv-scope").textContent, new RegExp(`of ${required} verified`), "the denominator counts every page");
  assert.ok(!/M\. Chen|Gateway 2\.14/.test(v.$("#cv-insp").textContent + v.$("#cv-scope").textContent), "no sample persona or scope in live mode");
  v.seen.filter.onChange({ query: "", tab: "pending" });
  const sel = v.$$('.cv-cell[aria-current="true"]')[0].getAttribute("data-id");
  assert.equal(rows.find((r) => r.id === sel).cells.state, "Pending");
  assert.ok(v.$("#cv-insp").textContent.includes(rows.find((r) => r.id === sel).cells.target), "the inspector shows the newly selected check");
  v.btn("#cv-insp .u-acts", "Assign").click();
  await v.settle();
  assert.deepEqual(JSON.parse(JSON.stringify(v.seen.selectAsked[0].options.map((o) => o.id))), ["Owner 0", "Owner 1", "Owner 2"]);
});

test("coverage, live: a write names its row and revision under a fresh key; conflict and unknown_outcome reload, keeping the selection", async () => {
  const rows = liveCoverage(24);
  const answers = [{ ok: true, data: null, rev: "2" }, { ok: false, code: "conflict" }, { ok: false, code: "unknown_outcome" }, { ok: false, code: "denied" }];
  const v = await run("coverage", { slots: { coverage: paged(rows, { patch: () => answers.shift() }) }, select: ["Owner 1", "Owner 2", "Owner 0", "Owner 0", "Owner 2"] });
  const pending = rows.find((r) => r.cells.state === "Pending");
  v.$(`.cv-cell[data-id="${pending.id}"]`).click();
  const assign = async () => { v.btn("#cv-insp .u-acts", "Assign").click(); await v.settle(); };
  await assign(); // ok
  await assign(); // conflict
  await assign(); // unknown_outcome
  const patches = v.seen.calls.filter((c) => c.op === "patch");
  assert.equal(patches.length, 3);
  for (const p of patches) {
    assert.equal(p.input.id, pending.id, "the row id travels in the input");
    assert.deepEqual(cellsBreak(p.input.cells), [], "the cells a write sends keep the cells rule");
    assert.match(p.opts.key, /^[0-9a-f]{32}$/, "16 random bytes");
    assert.notEqual(p.opts.key, pending.id);
  }
  assert.equal(new Set(patches.map((p) => p.opts.key)).size, 3, "a fresh key per intent");
  assert.equal(patches[0].opts.expectedRev, "1");
  assert.equal(patches[1].opts.expectedRev, "2", "the revision the last write answered");
  assert.ok(v.seen.toasts.includes("Changed elsewhere \u00b7 reloaded"));
  assert.ok(v.seen.toasts.includes("May have saved \u00b7 reloading"));
  assert.equal(v.$$('.cv-cell[aria-current="true"]')[0].getAttribute("data-id"), pending.id, "selection kept across reloads");
  // The same change again after unknown_outcome reuses its key; a different one gets a new key.
  answers.unshift({ ok: false, code: "unknown_outcome" });
  await assign();
  const again = v.seen.calls.filter((c) => c.op === "patch").at(-1);
  assert.equal(again.opts.key === patches[2].opts.key, again.input.cells.owner === patches[2].input.cells.owner);
  await assign(); // denied
  assert.ok(v.seen.toasts.includes("Not changed"));
  assert.ok(!v.seen.events.some((e) => e.title === "Assigned to Owner 2"), "a refused or unconfirmed write appends no history");
});

test("coverage, live: verify needs a current receipt; reopen goes to Pending or Gap, never Expired", async () => {
  const rows = liveCoverage(24);
  const v = await run("coverage", { slots: { coverage: paged(rows) }, menu: ["accept", "reopen", "reject"] });
  const pending = rows.find((r) => r.cells.state === "Pending");
  v.$(`.cv-cell[data-id="${pending.id}"]`).click();
  v.btn("#cv-insp .u-acts", "Disposition").click();
  await v.settle();
  const accept = v.seen.calls.filter((c) => c.op === "patch").at(-1);
  assert.equal(accept.input.cells.state, "Verified");
  v.btn("#cv-insp .u-acts", "Disposition").click();
  await v.settle();
  const reopen = v.seen.calls.filter((c) => c.op === "patch").at(-1);
  assert.ok(["Pending", "Gap"].includes(reopen.input.cells.state), reopen.input.cells.state);
  v.btn("#cv-insp .u-acts", "Disposition").click();
  await v.settle();
  const reject = v.seen.calls.filter((c) => c.op === "patch").at(-1);
  assert.equal(reject.input.cells.state, "Gap");
  assert.equal(reject.input.cells.proof, null, "a cleared cell is sent as null, so the merge clears it");
  assert.equal(reject.input.cells.expires, null);
  assert.ok(!("proof" in rows.find((r) => r.id === pending.id).cells), "the stored row lost its proof");
  assert.equal(v.$(`.cv-cell[data-id="${pending.id}"]`).getAttribute("data-state"), "Gap", "re-listed after the write");
  const gap = rows.find((r) => r.cells.state === "Gap");
  v.$(`.cv-cell[data-id="${gap.id}"]`).click();
  assert.ok(!v.$("#cv-insp").textContent.includes("Mark verified"), "a gap cannot be marked verified here");
});

test("asset inventory, run: every one of the 18 assets opens a Discuss brief the bridge takes, New and Unobserved too", async () => {
  const v = await run("asset_inventory");
  assert.equal(v.seen.ready, 1);
  assert.equal(v.$("#ai-mode").textContent, "Sample");
  v.seen.filter.onChange({ query: "", tab: "all" });
  const ids = v.$$(".ai-row").map((r) => r.getAttribute("data-id"));
  assert.equal(ids.length, 18);
  for (const id of ids) {
    v.$(`.ai-row[data-id="${id}"]`).click();
    v.btn("#ai-insp .u-insp-acts", "Discuss").click();
  }
  await v.settle();
  assert.equal(v.seen.briefs.length, 18);
  for (const b of v.seen.briefs) { assert.deepEqual(briefBreak(b), [], b.subject); assert.ok(!("context" in b), b.subject); }
  assert.equal(v.seen.toasts.filter((t) => /could not open/.test(t)).length, 0);
});

test("asset inventory, run: an unobserved asset offers only Confirm retired, and stays in Unobserved once reviewed elsewhere", async () => {
  const v = await run("asset_inventory");
  v.seen.filter.onChange({ query: "", tab: "unobserved" });
  const id = v.$$(".ai-row")[0].getAttribute("data-id");
  v.$(`.ai-row[data-id="${id}"]`).click();
  const words = v.$("#ai-insp").querySelectorAll("button").map((b) => b.textContent.trim());
  assert.ok(words.includes("Confirm retired"));
  assert.ok(!words.some((w) => /reviewed/i.test(w)), words.join(", "));
});

const liveInventory = () => json("asset_inventory", "sample.json").rows.map((r, i) => ({ id: `ast-${i}`, rev: "3", cells: { ...r.cells, owner: r.cells.owner ? `Team ${i % 2}` : null, previous_date: "2027-01-01", current_date: "2027-02-01" } }));

test("asset inventory, run: a changed row says what moved: its version, its owner, or the alias in question", async () => {
  let v = await run("asset_inventory");
  const said = (key) => v.$$(".ai-row").find((r) => r.textContent.includes(key)).querySelector(".ai-ver").textContent;
  assert.equal(said("api-gateway"), "2.13.4 \u2192 2.14.0-rc2");
  assert.equal(said("edge-gw-01"), "nginx 1.27.2 \u2192 1.27.3", "what both versions start with is said once");
  assert.equal(said("build-cache"), "J. Reyes \u2192 D. Park", "the version is the same: the owner moved");
  assert.equal(said("payments-worker-3"), "pay-worker-legacy \u2192 payments-worker-3");
  assert.equal(said("ledger-db"), "PostgreSQL 16.4", "one snapshot alone holds it");
  // Its key is in Details, not only in the meta line a phone hides.
  v.$('.ai-row[data-id="AST-101"]').click();
  assert.ok(v.$("#ai-insp").querySelectorAll(".u-insp-kv").some((l) => l.textContent.startsWith("Keyapi-gateway")));
  // Live, a version may be a number (storage.table@1): said the same, the list whole, and a write keeps it a number.
  const rows = liveInventory();
  const cells = (key) => rows.find((r) => r.cells.key === key).cells;
  Object.assign(cells("api-gateway"), { before_version: 14, after_version: 15 });
  Object.assign(cells("edge-gw-01"), { before_version: "PostgreSQL 14", after_version: 15 });
  Object.assign(cells("payments-worker-3"), { before_version: 4 });
  const since = rows.filter((r) => r.cells.change !== "Unchanged").length;
  v = await run("asset_inventory", { slots: { inventory: paged(rows) } });
  assert.equal(v.$$(".ai-row").length, since, "no row empties the list");
  assert.equal(said("api-gateway"), "14 \u2192 15");
  assert.equal(said("edge-gw-01"), "PostgreSQL 14 \u2192 15");
  v.$$(".ai-row").find((r) => r.textContent.includes("payments-worker-3")).click();
  v.btn("#ai-insp .ai-call", "Keep separate").click();
  await v.settle();
  assert.strictEqual(v.seen.calls.find((c) => c.op === "patch").input.cells.before_version, 4, "the earlier row keeps its source's own type");
});

test("asset inventory, live: Keep separate makes the earlier alias's row at its source (expectedRev 0, new id), then patches this one", async () => {
  const rows = liveInventory();
  const v = await run("asset_inventory", { slots: { inventory: paged(rows) } });
  assert.equal(v.$("#ai-mode").textContent, "");
  assert.ok(!/P\. Nair|CMDB/.test(v.$("#ai-snap").textContent + v.$("#ai-insp").textContent), "no sample persona or source in live mode");
  const um = rows.find((r) => r.cells.change === "Unmatched");
  const was = structuredClone(um.cells);
  v.$(`.ai-row[data-id="${um.id}"]`).click();
  v.btn("#ai-insp .ai-call", "Keep separate").click();
  await v.settle();
  const patches = v.seen.calls.filter((c) => c.op === "patch");
  assert.equal(patches.length, 2);
  const [made, kept] = patches;
  assert.equal(made.opts.expectedRev, "0");
  assert.notEqual(made.input.id, um.id);
  assert.equal(made.input.cells.before_alias, was.before_alias);
  assert.equal(made.input.cells.change, "Unobserved");
  assert.equal(made.input.cells.split_from, um.id);
  assert.equal(kept.input.id, um.id);
  assert.equal(kept.opts.expectedRev, "3");
  assert.equal(kept.input.cells.change, "New");
  assert.equal(kept.input.cells.before_alias, null, "the earlier side is cleared as null, so the merge clears it");
  assert.equal(made.input.id, `${um.id}-p`, "the split row's id is made from the asset's own");
  const stored = rows.find((r) => r.id === um.id).cells;
  assert.ok(!("before_alias" in stored) && !("before_version" in stored) && !("match_evidence" in stored), JSON.stringify(stored));
  for (const p of patches) { assert.deepEqual(cellsBreak(p.input.cells), []); assert.match(p.opts.key, /^[0-9a-f]{32}$/); assert.notEqual(p.opts.key, p.input.id); }
});

test("asset inventory, live: 250 rows read in three pages of at most 100", async () => {
  const base = liveInventory();
  const rows = Array.from({ length: 250 }, (_, i) => ({ ...base[i % 18], id: `ast-${i}`, cells: { ...base[i % 18].cells, key: `${base[i % 18].cells.key}-${i}` } }));
  const v = await run("asset_inventory", { slots: { inventory: paged(rows) } });
  const lists = v.seen.calls.filter((c) => c.slot === "inventory" && c.op === "list");
  assert.deepEqual(lists.slice(-3).map((c) => c.input), [{ limit: 100 }, { limit: 100, cursor: "c100" }, { limit: 100, cursor: "c200" }]);
  assert.match(v.$("#ai-kpis").textContent, /^250Assets/);
});

test("both, run: Linked in Pill finds the discussion and outcome by title through record.rows (no id baked in) and opens them", async () => {
  const rows = { threads: [{ id: "thr_A", title: "Other" }, { id: "thr_B", title: "Gateway release triage" }], outcomes: [{ id: "out_C", title: "Signed artifacts live" }] };
  for (const [slug, p] of [["coverage", "cv"], ["asset_inventory", "ai"]]) {
    const v = await run(slug, { rows });
    const insp = v.$(`#${p}-insp`);
    assert.ok(insp.textContent.includes("Linked in Pill"), slug);
    insp.querySelectorAll("button").find((b) => b.textContent.startsWith("DiscussionGateway release triage")).click();
    insp.querySelectorAll("button").find((b) => b.textContent.startsWith("OutcomeSigned artifacts live")).click();
    await v.settle();
    assert.deepEqual(JSON.parse(JSON.stringify(v.seen.opened)), [{ kind: "thread", id: "thr_B" }, { kind: "outcome", id: "out_C" }], slug);
    assert.ok(!read(slug, "index.html").includes("thr_B") && !/"(thr|out)_[0-9A-Z]{26}"/.test(read(slug, "index.html")), "no record id in the bundle");
  }
});

test("asset inventory, live: a half-done Keep separate retried makes no second split row", async () => {
  const rows = liveInventory();
  const um = rows.find((r) => r.cells.change === "Unmatched");
  let refuse = 1;
  const v = await run("asset_inventory", { slots: { inventory: paged(rows, { patch: (input) => (input.id === um.id && refuse-- > 0 ? { ok: false, code: "rate_limited" } : null) }) } });
  v.$(`.ai-row[data-id="${um.id}"]`).click();
  v.btn("#ai-insp .ai-call", "Keep separate").click();
  await v.settle();
  assert.equal(rows.filter((r) => r.cells.split_from === um.id).length, 1, "the split row was made");
  assert.equal(rows.find((r) => r.id === um.id).cells.change, "Unmatched", "the asset itself was not changed");
  v.$(`.ai-row[data-id="${um.id}"]`).click();
  v.btn("#ai-insp .ai-call", "Keep separate").click();
  await v.settle();
  const creates = v.seen.calls.filter((c) => c.op === "patch" && c.opts.expectedRev === "0");
  assert.equal(creates.length, 1, "made once");
  assert.equal(rows.filter((r) => r.cells.split_from === um.id).length, 1);
  assert.equal(rows.find((r) => r.id === um.id).cells.change, "New");
  assert.ok(v.seen.toasts.includes("Busy: try again shortly"));
});

test("coverage, live: a pass may be a number (storage.table@1): the ledger is whole and says it", async () => {
  const rows = liveCoverage(24);
  for (const r of rows) { r.cells.next_pass = 2.15; if (r.cells.deferred_to) r.cells.deferred_to = 2.15; }
  const v = await run("coverage", { slots: { coverage: paged(rows) } });
  assert.equal(v.$$(".cv-cell").length, 24);
  const deferred = rows.find((r) => r.cells.state === "Deferred");
  assert.match(v.$(`.cv-cell[data-id="${deferred.id}"]`).textContent, /^DeferredTo 2\.15$/);
  v.$(`.cv-cell[data-id="${rows.find((r) => r.cells.state === "Gap").id}"]`).click();
  assert.ok(v.btn("#cv-insp .sk-call", "Defer to 2.15"));
  v.btn("#cv-insp .sk-call", "Defer to 2.15").click();
  await v.settle();
  assert.strictEqual(v.seen.calls.find((c) => c.op === "patch").input.cells.deferred_to, 2.15, "written as its source typed it");
});

test("coverage, live: an expiry that is not an ISO date is unknown, never compared as text", async () => {
  const rows = liveCoverage(24);
  const odd = rows.find((r) => r.cells.state === "Verified");
  odd.cells.expires = "2000/01/05"; // sorts before any ISO day as text
  const v = await run("coverage", { slots: { coverage: paged(rows) } });
  assert.equal(v.$(`.cv-cell[data-id="${odd.id}"]`).getAttribute("data-state"), "Verified");
});

test("coverage, run: a refusal is said plainly, and denied never claims the source is read only", async () => {
  const html = read("coverage", "index.html") + read("asset_inventory", "index.html");
  assert.match(html, /denied: "Not changed"/);
  assert.match(html, /unsupported: "Not saved: source is read only"/);
  assert.match(read("coverage", "index.html"), /#cv-list\[data-mode="matrix"\] > \.u-pane-body \{ display: flex; flex-direction: column; overflow: hidden; \}\n\.cv-mxw \{ flex: 1 1 auto; min-height: 0; overflow: auto;/, "the matrix frame is a bounded flex child, so it scrolls");
});

/* ---- Coverage on kit 3: a matrix, and on a phone a list ---- */

test("coverage, kit 3: each check's first line names the review; Details has its state only where no callout does", async () => {
  const v = await run("coverage");
  const said = (id) => {
    v.$(`.sk-cell[data-id="${id}"]`).click();
    const facts = Object.fromEntries(v.$$("#cv-body .u-isec")[0].querySelectorAll("dt").map((d, i) => [d.textContent, v.$$("#cv-body .u-isec")[0].querySelectorAll("dd")[i].textContent]));
    return [v.$("#cv-body .sk-lead").textContent, facts.State ?? null, facts.Pass];
  };
  assert.deepEqual(said("COV-01"), ["COV-01 \u00b7 Gateway 2.14 release review \u00b7 r7", null, "Release 2.14"], "expired: its callout says so");
  assert.deepEqual(said("COV-02").slice(1), ["Verified", "Release 2.14"]);
  // Over the list a phone leaves the review out, and keeps the count and the time.
  assert.match(v.$("#cv-scope").textContent, /^14 of 21 verified \u00b7 Gateway 2\.14 release review \u00b7 r7 \u00b7 As of /);
  assert.deepEqual(v.$$("#cv-scope .cv-of").map((s) => s.textContent), ["Gateway 2.14 release review", "r7"]);
  assert.match(read("coverage", "index.html"), /@container u-page \(max-width: 480px\) \{ #cv-scope > \.sk-f:has\(> \.cv-of\) \{ display: none; \} \}/);
});

test("coverage, kit 3: Back on one pane goes to the cell it came from; `d` is of the row lit, before the list has told of it", async () => {
  const v = await run("coverage", { width: 834 });
  v.$('.sk-cell[data-id="COV-06"]').click();
  v.$("#cv-back").focus();
  v.ui.splitPanes[0].opts.onBack();
  await v.settle();
  assert.equal(v.doc.activeElement.getAttribute("data-id"), "COV-06");
  const phone = await run("coverage", { width: 390 });
  const lit = phone.doc.createElement("div");
  for (const [k, val] of [["class", "u-wrow"], ["data-key", "COV-06"], ["aria-selected", "true"]]) lit.setAttribute(k, val);
  phone.$("#cv-rows").append(lit);
  lit.dispatchEvent(new HEvent("keydown", { key: "d" }));
  assert.match(phone.seen.briefs[0].subject, /^COV-06/);
});

test("coverage, kit 3: only what needs a look is tinted, with its icon; the chosen cell says so; a filter leaves the rest in place, quiet", async () => {
  const v = await run("coverage");
  const cells = () => v.$$(".sk-cell").map((c) => ({ id: c.getAttribute("data-id"), state: c.getAttribute("data-state"), tone: c.getAttribute("data-tone"), fine: c.hasAttribute("data-fine"), dim: c.hasAttribute("data-dim"), icon: c.querySelector("pill-icon")?.getAttribute("name") ?? null }));
  const said = {};
  for (const c of cells()) said[c.state] = [c.icon, c.tone, c.fine];
  assert.deepEqual(said, { Expired: ["alert-circle", "fault", false], Gap: ["alert-circle", "fault", false], Pending: ["clock", "info", false], Verified: ["check", "muted", true], Deferred: ["skip", "muted", true], "N/A": [null, null, true] });
  assert.deepEqual(cells().filter((c) => !c.fine).length, 5);
  assert.deepEqual(v.$$('.sk-cell[aria-current="true"]').map((c) => c.getAttribute("data-id")), ["COV-01"]);
  v.seen.filter.onChange({ query: "", tab: "gaps" });
  const kept = cells().filter((c) => c.state !== "N/A");
  assert.deepEqual(kept.filter((c) => !c.dim).map((c) => c.id), ["COV-01", "COV-06", "COV-14", "COV-17"]);
  assert.ok(kept.filter((c) => c.dim).every((c) => c.fine), "no tint on what does not match");
  // Over a third in need of a look: the icon alone says it.
  const rows = liveCoverage(24);
  for (const r of rows.slice(0, 12)) Object.assign(r.cells, { state: "Gap", proof: null, observed: null, expires: null });
  const loud = await run("coverage", { slots: { coverage: paged(rows) } });
  assert.ok(loud.$$(".sk-cell").every((c) => c.hasAttribute("data-fine")));
  assert.ok(loud.$$('.sk-cell[data-state="Gap"]').every((c) => c.querySelector("pill-icon").getAttribute("data-tone") === "fault"));
});

test("coverage, kit 3: on a phone each target is a group that says its verified of required, each check a row", async () => {
  const v = await run("coverage", { width: 390 });
  const [list] = v.ui.groupedLists;
  const plain = (x) => JSON.parse(JSON.stringify(x));
  assert.deepEqual([v.$("#cv-matrix").hidden, v.$("#cv-rows").hidden, v.$$(".sk-cell").length], [true, false, 0]);
  assert.deepEqual(plain(list.groups.map((g) => [g.label, g.count, g.rows.length])), [["gateway-api \u00b7 2/4 verified", false, 4], ["orders-svc \u00b7 3/4 verified", false, 4], ["billing-xml \u00b7 2/3 verified", false, 3], ["ingest-worker \u00b7 3/4 verified", false, 4], ["web-console \u00b7 2/4 verified", false, 4], ["edge-tls \u00b7 2/2 verified", false, 2]]);
  const row = (id) => plain(list.groups.flatMap((g) => g.rows).find((r) => r.id === id));
  assert.deepEqual(row("COV-01"), { id: "COV-01", title: "Dependency audit", icon: { name: "alert-circle", tone: "fault", label: "Expired" }, meta: [{ text: "Expired", tone: "fault" }, "Lapsed Dec 12", "M. Chen"] });
  assert.deepEqual(row("COV-06").meta, [{ text: "No proof", tone: "fault" }, "M. Chen", ""], "its owner once");
  list.select("COV-06");
  assert.equal(v.$("#cv-split").getAttribute("data-show"), "detail");
  assert.equal(v.$("#cv-title").textContent, "orders-svc Static analysis");
  // Its third action hides at 350px and under, so the menu has it too.
  v.$("#cv-more").click();
  await v.settle();
  assert.deepEqual(plain(v.ui.menus.at(-1).items.map((i) => i.label ?? i)), ["Copy summary", "Export this check", "-", "Disposition"]);
});

test("coverage, kit 3: Disposition opens under its button with all five, what cannot be done now disabled", async () => {
  const v = await run("coverage");
  const offered = async (id) => {
    v.$(`.sk-cell[data-id="${id}"]`).click();
    const button = v.btn("#cv-insp .u-acts", "Disposition");
    button.click();
    await v.settle();
    const { items, anchor } = v.ui.menus.at(-1);
    assert.equal(anchor, button);
    assert.deepEqual(items.map((i) => i.label), ["Accept proof", "Reject proof", "Open task", "Defer to 2.15", "Reopen"]);
    return items.filter((i) => !i.disabled).map((i) => i.id);
  };
  assert.deepEqual(await offered("COV-04"), ["accept", "reject", "defer"], "pending");
  assert.deepEqual(await offered("COV-06"), ["defer"], "no proof");
  assert.deepEqual(await offered("COV-12"), ["reopen"], "deferred");
  assert.deepEqual(await offered("COV-02"), ["defer", "reopen"], "verified");
});

test("coverage, kit 3: it opens on the member's tab, and History may be left out, Details never", async () => {
  const html = read("coverage", "index.html").replace('{"v":1,', '{"v":1,"values":{"start":"gaps","sections":[]},');
  const { doc, ui } = await runBundle(html, { ready() {}, toast() {}, store: { get: async () => null, set: async () => null } });
  assert.equal(ui.tabs[0].active, "gaps");
  assert.deepEqual(doc.querySelectorAll("#cv-body .u-isec-t").map((t) => t.textContent), ["Details", "Linked in Pill"]);
});
