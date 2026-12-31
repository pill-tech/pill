// The settings a stock View says it has (wiki `architecture/sidebar-pages/customizable-and-editable-views/
// settings-contract`): one JSON block, `<script type="application/json" id="pill-customize">`, first in its
// `index.html`, read by the shared `skPrefs` (fixtures/stock-kit3/parts.js).
//
// Every package that carries a block, or once did, is found by itself: a View that gains one needs no change here.
// Held of each: the block's shape and limits; unique ids and valid defaults; every setting read by the View's own
// script; from 2.0.0, no id ever shipped lost without a `was`; and each `choice` opened at each of its options with
// no throw. The checks are held to made-up Views below, as they must also catch what no package does today.
//
// `customize.ids.json`, beside `index.html`, is the list of every id the View ever shipped (`["start", "sort"]`), only
// ever added to. A renamed setting keeps its old id there, and in its control's `was`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { lex } from "../tools/list-unit-tests.mjs";
import { runBundle } from "./stock-view-harness.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const STOCK = resolve(HERE, "../../../crates/hub/stock_views");
const PARTS = readFileSync(resolve(HERE, "fixtures/stock-kit3/parts.js"), "utf8");

const OPEN = '<script type="application/json" id="pill-customize">';
const CLOSE = "</script>";
/** A block's tag however it is written, so one written wrong is found and refused, never passed over. */
const ANY_TAG = /<script\b[^>]*\bpill-?custom[^>]*>/gi;
const ID = /^[a-z][a-z0-9_]{0,31}$/;
const MOST = { bytes: 16 * 1024, controls: 12, label: 40, options: 24 };
const PLACES = ["show", "layout", "badge"];
/** The keys a block and a control may say, and no other: `values` is Pill's to write, never a package's to ship. */
const BLOCK_KEYS = ["v", "live", "controls"];
const CONTROL_KEYS = ["id", "at", "type", "label", "options", "from", "order", "default", "was", "unit", "min", "max"];

const isObj = (v) => !!v && typeof v === "object" && !Array.isArray(v);
const isText = (v) => typeof v === "string" && v.trim() !== "";
const unique = (list) => new Set(list).size === list.length;
const othersIn = (o, keys) => Object.keys(o).filter((k) => !keys.includes(k));

/* ---- the checks: each answers what is wrong, in words, or nothing ---- */

/** Each type's rule for its `default`: null when it holds, else what it should be. `values`: its options', if it has any. */
const DEFAULTS = {
  choice: (d, _c, values) => (values?.includes(d) ? null : "one of its options"),
  set: (d, _c, values) => (Array.isArray(d) && d.every((v) => typeof v === "string") && unique(d) && (!values || d.every((v) => values.includes(v))) ? null : "a list of its options, each once"),
  toggle: (d) => (typeof d === "boolean" ? null : "true or false"),
  number: (d, c) => (Number.isFinite(d) && d >= (c.min ?? -Infinity) && d <= (c.max ?? Infinity) ? null : "a number from its min to its max"),
  text: (d) => (typeof d === "string" ? null : "text"),
};

function optionsProblem(options) {
  if (!Array.isArray(options) || !options.length || options.length > MOST.options) return `options are 1 to ${MOST.options} [value, label] pairs`;
  if (!options.every((o) => Array.isArray(o) && o.length === 2 && o.every(isText))) return "each option is a [value, label] pair of texts";
  return unique(options.map((o) => o[0])) ? null : "two options have one value";
}

function fromProblem(from) {
  const keys = isObj(from) ? Object.keys(from).sort().join() : "";
  return (keys === "field,slot" || keys === "dataset,field") && Object.values(from).every(isText) ? null : "from is { slot, field } or { dataset, field }";
}

function controlProblems(c) {
  if (!isObj(c)) return ["a control is an object"];
  const out = [];
  if (typeof c.id !== "string" || !ID.test(c.id)) out.push(`id ${JSON.stringify(c.id)} is not ${ID.source}`);
  for (const k of othersIn(c, CONTROL_KEYS)) out.push(`${k} is no key of a control`);
  if (!PLACES.includes(c.at)) out.push(`at is one of ${PLACES.join(", ")}`);
  if (!isText(c.label) || c.label.length > MOST.label) out.push(`label is 1 to ${MOST.label} characters`);
  if (c.was !== undefined && !(Array.isArray(c.was) && c.was.every((w) => typeof w === "string" && ID.test(w)))) out.push("was is a list of earlier ids");
  for (const k of ["min", "max"]) if (c[k] !== undefined && !Number.isFinite(c[k])) out.push(`${k} is a number`);
  if (c.order !== undefined && typeof c.order !== "boolean") out.push("order is true or false");
  if (c.unit !== undefined && !isText(c.unit)) out.push("unit is text");
  const options = c.options === undefined ? null : optionsProblem(c.options);
  if (options) out.push(options);
  const from = c.from === undefined ? null : fromProblem(c.from);
  if (from) out.push(from);
  if (!Object.hasOwn(DEFAULTS, c.type)) out.push(`type is one of ${Object.keys(DEFAULTS).join(", ")}`);
  else if (c.type === "set" && c.options === undefined && c.from === undefined) out.push("a set needs options or from");
  else if (!options) {
    const want = DEFAULTS[c.type](c.default, c, c.options?.map((o) => o[0]));
    if (want) out.push(`default is ${want}`);
  }
  return out.map((why) => `${typeof c.id === "string" ? c.id : "?"}: ${why}`);
}

/** The bundle's settings block: null with none, else its `text`, where that starts (`at`), its JSON, and what is wrong. */
function blockOf(html) {
  const tags = [...html.matchAll(ANY_TAG)];
  if (!tags.length) return null;
  const [tag] = tags;
  const at = tag.index + tag[0].length;
  const end = html.indexOf(CLOSE, at);
  const text = html.slice(at, end < 0 ? html.length : end);
  const problems = [];
  if (tags.length > 1) problems.push("one block, not more");
  if (tag[0] !== OPEN) problems.push(`its tag is exactly ${OPEN}`);
  if (html.slice(0, tag.index).trim()) problems.push("the block is the first thing in the file, before the markup and the script");
  if (end < 0) problems.push("the block is not closed");
  if (text.includes("<")) problems.push("no `<` inside the block");
  if (Buffer.byteLength(text) > MOST.bytes) problems.push(`the block is over ${MOST.bytes} bytes`);
  let json = null;
  try {
    const said = JSON.parse(text);
    if (isObj(said)) json = said;
    else problems.push("the block is an object");
  } catch (e) {
    problems.push(`the block is not JSON: ${e.message}`);
  }
  return { text, at, json, problems };
}

/** The bundle's own script, its comments and strings dropped: a setting only named there is not read. */
const codeOf = (html) => lex(/<script>([\s\S]*?)<\/script>/.exec(html)?.[1] ?? "").code;

/** `code` without what `skPrefs.follow(…)` is given: that runs on a change alone, never as the View opens. */
function withoutFollow(code) {
  let out = "";
  let from = 0;
  for (const m of code.matchAll(/skPrefs\s*\.\s*follow\s*\(/g)) {
    if (m.index < from) continue;
    out += code.slice(from, m.index);
    from = m.index + m[0].length;
    for (let deep = 1; deep && from < code.length; from++) deep += code[from] === "(" ? 1 : code[from] === ")" ? -1 : 0;
  }
  return out + code.slice(from);
}

/**
 * Whether a script reads a setting other than on a change: `skPrefs.now.<id>`, or `<name>.<id>` of a name given
 * `skPrefs.now` (`var p = skPrefs.now`), or of the first parameter of a function called with it (`apply(skPrefs.now)`).
 * One read in `follow` alone is not: the View would open on its default whatever the member chose.
 */
function reads(script, id) {
  const code = withoutFollow(script);
  const esc = (name) => name.replaceAll("$", "\\$");
  const names = [...code.matchAll(/([\w$]+)\s*=\s*skPrefs\s*\.\s*now\b(?!\s*[.[(])/g)].map((m) => m[1]);
  for (const [, fn] of code.matchAll(/(?<![\w$.])([\w$]+)\s*\(\s*skPrefs\s*\.\s*now\s*[,)]/g)) {
    const own = new RegExp(`(?<![\\w$.])(?:function\\s+${esc(fn)}\\s*\\(\\s*([\\w$]+)|${esc(fn)}\\s*=\\s*(?:function\\b\\s*[\\w$]*\\s*\\(\\s*([\\w$]+)|\\(?\\s*([\\w$]+)\\s*(?:,[^()]*)?\\)?\\s*=>))`, "g");
    for (const m of code.matchAll(own)) names.push(m[1] ?? m[2] ?? m[3]);
  }
  // Never a call: `rows.sort(` reads no setting called `sort`.
  return ["skPrefs\\s*\\.\\s*now", ...names.map(esc)].some((n) => new RegExp(`(?<![\\w$.])${n}\\s*\\.\\s*${id}(?![\\w$])(?!\\s*\\()`).test(code));
}

/** What is wrong with a View's settings; `version`: its `template_version`, `shipped`: its `customize.ids.json`, if any. */
function customizeProblems(html, { version = "1.0.0", shipped } = {}) {
  const block = blockOf(html);
  const out = [...(block?.problems ?? [])];
  const controls = block?.json?.controls;
  if (block?.json) {
    for (const k of othersIn(block.json, BLOCK_KEYS)) out.push(`${k} is no key of the block`);
    if (block.json.v !== 1) out.push("v is 1");
    if (block.json.live !== undefined && typeof block.json.live !== "boolean") out.push("live is true or false");
    if (!Array.isArray(controls)) out.push("controls is a list");
    else {
      if (controls.length > MOST.controls) out.push(`${controls.length} controls, over ${MOST.controls}`);
      out.push(...controls.flatMap(controlProblems));
    }
  }
  const active = Array.isArray(controls) ? controls.filter((c) => isObj(c) && typeof c.id === "string" && ID.test(c.id)) : [];
  const ids = active.map((c) => c.id);
  const was = active.flatMap((c) => (Array.isArray(c.was) ? c.was : []));
  if (!unique([...ids, ...was])) out.push("two controls share an id");
  const code = codeOf(html);
  for (const id of new Set(ids)) if (!reads(code, id)) out.push(`${id}: the View never reads it as it opens (skPrefs.now.${id})`);
  if (block?.json?.live === true && !/skPrefs\s*\.\s*follow\s*\(/.test(code)) out.push("live, but the View never calls skPrefs.follow");

  if (Number(version.split(".")[0]) >= 2) {
    if (shipped === undefined) out.push("customize.ids.json is missing");
    else if (!Array.isArray(shipped) || !shipped.every((id) => typeof id === "string" && ID.test(id)) || !unique(shipped)) out.push("customize.ids.json is a list of ids, each once");
    else {
      for (const id of shipped) if (!ids.includes(id) && !was.includes(id)) out.push(`${id}: shipped before, now neither a control nor in a control's was`);
      for (const id of ids) if (!shipped.includes(id)) out.push(`${id}: not in customize.ids.json`);
    }
  }
  return out;
}

/* ---- each choice, opened at each option ---- */

// What a View calls as it opens that the harness's DOM has none of.
const { doc: bare } = await runBundle("", {});
const addMissing = (proto, more) => {
  for (const [k, d] of Object.entries(Object.getOwnPropertyDescriptors(more))) if (!(k in proto)) Object.defineProperty(proto, k, d);
};
addMissing(Object.getPrototypeOf(bare.body), {
  get parentNode() {
    return this.parentElement;
  },
  insertBefore(node, before) {
    const kids = this.childNodes.filter((c) => c !== node);
    const at = before ? kids.indexOf(before) : kids.length;
    if (at < 0) throw new Error("insertBefore: not a child of this element");
    this.append(node, ...kids.slice(at));
    return node;
  },
  replaceChildren(...nodes) {
    this.textContent = "";
    this.append(...nodes);
  },
});
addMissing(Object.getPrototypeOf(bare), {
  createElementNS(_ns, tag) {
    return this.createElement(tag);
  },
});

/** A `pill` that answers every read with nothing and every question with no: a View on it shows its own sample. */
const quietPill = () => ({
  ready() {},
  toast() {},
  saved() {},
  dirty() {},
  open: async () => null,
  discuss: async () => null,
  confirm: async () => false,
  select: async () => null,
  clipboard: { write: async () => true },
  export: { csv: async () => null },
  call: async (tool) => ({ tool, read: true, answer: { rows: [], next_cursor: null } }),
  data: { list: async () => [] },
  store: { get: async () => null, set: async () => null, subscribe: () => () => {} },
  contract: {
    subscribe: () => () => {},
    call: async (_slot, op) => (op === "list" ? { ok: true, data: { items: [], next: null }, rev: "g1" } : { ok: false, code: "denied" }),
  },
});

/** The bundle as Pill opens it for a member who chose `values`: they are written into its block. */
function withValues(html, values) {
  const { text, at, json } = blockOf(html);
  return html.slice(0, at) + JSON.stringify({ ...json, values }).replaceAll("<", "\\u003c") + html.slice(at + text.length);
}

/** Opens the View at every option of every `choice`. Answers how many times it opened, and what threw. */
async function openAtEach(html) {
  const problems = [];
  let opened = 0;
  for (const c of blockOf(html).json.controls.filter((k) => k.type === "choice"))
    for (const [value] of c.options) {
      try {
        await runBundle(withValues(html, { [c.id]: value }), quietPill());
        opened++;
      } catch (e) {
        problems.push(`${c.id} at ${JSON.stringify(value)}: ${e.message}`);
      }
    }
  return { opened, problems };
}

/* ---- the packages ---- */

const folders = (at) => readdirSync(at, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name);
const packages = folders(STOCK).flatMap((niche) =>
  folders(join(STOCK, niche)).map((slug) => {
    const dir = join(STOCK, niche, slug);
    const ids = join(dir, "customize.ids.json");
    return {
      id: `${niche}.${slug}`,
      version: JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8")).template_version,
      html: readFileSync(join(dir, "index.html"), "utf8"),
      shipped: existsSync(ids) ? JSON.parse(readFileSync(ids, "utf8")) : undefined,
    };
  }),
);

test("every stock View is looked at", () => {
  assert.ok(packages.length >= 56, `${packages.length} packages under ${STOCK}`);
});

for (const p of packages.filter((k) => blockOf(k.html) || k.shipped !== undefined))
  test(`${p.id}: its settings hold, and it opens at each option of each choice`, async () => {
    assert.deepEqual(customizeProblems(p.html, p), []);
    assert.deepEqual((await openAtEach(p.html)).problems, []);
  });

/* ---- the checks themselves, on made-up Views ---- */

const START = { id: "start", at: "show", type: "choice", label: "Opens on", options: [["all", "All"], ["proof", "Needs proof"]], default: "all" };
const EACH = [
  START,
  { id: "owners", at: "show", type: "set", label: "Owners", from: { slot: "matrix", field: "owner" }, default: [] },
  { id: "columns", at: "layout", type: "set", order: true, label: "Columns", options: [["checks", "Checks"], ["rollback", "Rollback"]], default: ["checks", "rollback"] },
  { id: "stale_days", at: "show", type: "number", label: "Stale after", unit: "days", min: 1, max: 90, default: 14 },
  { id: "dense", at: "layout", type: "toggle", label: "Compact rows", default: false },
  { id: "badge", at: "badge", type: "text", label: "Badge", default: "" },
];
const blockText = (controls, more = {}) => `${OPEN}\n${JSON.stringify({ v: 1, controls, ...more })}\n${CLOSE}\n`;
const readAll = (controls) => controls.map((c) => `use(skPrefs.now.${c?.id});`).join("\n");
/** A View with `controls`, whose `script` reads each unless said. */
const view = (controls, { script = readAll(controls), block = blockText(controls) } = {}) => `${block}<main class="u-page sk" id="v"></main>\n<script>\n${PARTS}\nvar use = function (v) { document.getElementById("v").append(String(v)); };\n${script}\n</script>`;
const changed = (more) => view([{ ...START, ...more }]);

test("a View with one setting of each type holds, and a bundle with no block has nothing to hold", () => {
  assert.deepEqual(customizeProblems(view(EACH)), []);
  assert.deepEqual(customizeProblems(view(EACH, { script: `${readAll(EACH)}\nskPrefs.follow(function (p) { use(p.start); });`, block: blockText(EACH, { live: true }) })), []);
  assert.deepEqual(customizeProblems(view([], { block: "" })), [], "the shared parts name the block, and are not one");
});

const many = (n) => Array.from({ length: n }, (_, i) => ({ ...START, id: `c${i}` }));
const BAD = [
  ["an id with a capital", view([{ ...START, id: "Start" }]), /Start: id "Start" is not/],
  ["an id over 32 characters", view([{ ...START, id: "a".repeat(33) }]), /is not \^/],
  ["the same id twice", view([START, START]), /two controls share an id/],
  ["an id that another control had", view([START, { ...START, id: "first", was: ["start"] }]), /two controls share an id/],
  ["a place that is not one", changed({ at: "top" }), /start: at is one of/],
  ["a type that is not one", changed({ type: "date" }), /start: type is one of/],
  ["a type every object has", changed({ type: "constructor" }), /start: type is one of/],
  ["no label", changed({ label: " " }), /start: label is 1 to 40/],
  ["a label of 41", changed({ label: "x".repeat(41) }), /start: label is 1 to 40/],
  ["no default", changed({ default: undefined }), /start: default is one of its options/],
  ["a choice's default not an option", changed({ default: "gone" }), /start: default is one of its options/],
  ["a choice with no options", changed({ options: undefined }), /start: default is one of its options/],
  ["a set's default not an option", changed({ type: "set", default: ["gone"] }), /start: default is a list of its options/],
  ["a set's default twice", changed({ type: "set", default: ["all", "all"] }), /start: default is a list of its options/],
  ["a set of nothing", changed({ type: "set", options: undefined, default: [] }), /start: a set needs options or from/],
  ["a toggle's default as text", changed({ type: "toggle", default: "true" }), /start: default is true or false/],
  ["a number past its max", changed({ type: "number", min: 1, max: 5, default: 6 }), /start: default is a number from/],
  ["a number under its min", changed({ type: "number", min: 1, max: 5, default: 0 }), /start: default is a number from/],
  ["a text's default as a number", changed({ type: "text", default: 3 }), /start: default is text/],
  ["25 options", changed({ options: Array.from({ length: 25 }, (_, i) => [i ? `o${i}` : "all", "One"]) }), /start: options are 1 to 24/],
  ["an option with no label", changed({ options: [["all"]] }), /start: each option is a \[value, label\] pair/],
  ["one value for two options", changed({ options: [["all", "All"], ["all", "Every"]] }), /start: two options have one value/],
  ["a from with no field", changed({ type: "set", options: undefined, from: { slot: "matrix" }, default: [] }), /start: from is/],
  ["a was that is not a list", changed({ was: "first" }), /start: was is a list/],
  ["13 controls", view(many(13)), /13 controls, over 12/],
  ["another version", view([START], { block: blockText([START], { v: 2 }) }), /^v is 1$/],
  ["controls that are not a list", view([], { block: blockText({}) }), /controls is a list/],
  ["a saved value shipped in the block", view([START], { block: blockText([START], { values: { start: "proof" } }) }), /^values is no key of the block$/],
  ["a control's key that is not one", changed({ help: "Which tab" }), /start: help is no key of a control/],
  ["an order that is text", changed({ order: "yes" }), /start: order is true or false/],
  ["a unit that is a number", changed({ unit: 7 }), /start: unit is text/],
  ["live as text", view([START], { block: blockText([START], { live: "true" }) }), /^live is true or false$/],
  ["a block that is null", view([], { block: `${OPEN}null${CLOSE}` }), /^the block is an object$/],
  ["a `<` in the block", changed({ label: "Under <5 days" }), /no `<` inside/],
  ["a block over 16 KiB", changed({ options: [["all", "é".repeat(8 * 1024)]] }), /over 16384 bytes/],
  ["a block that is not JSON", view([], { block: `${OPEN}{"v":1,}${CLOSE}` }), /the block is not JSON/],
  ["a block after the markup", `<p>Work</p>${view([START])}`, /first thing in the file/],
  ["two blocks", blockText([START]) + view([START]), /one block, not more/],
  ["a tag written another way", view([START]).replace(OPEN, '<script id="pill-customize" type="application/json">'), /its tag is exactly/],
  ["a tag whose id is spelt another way", view([START]).replace(OPEN, OPEN.replace("customize", "customise")), /its tag is exactly/],
  ["a setting never read", view([START], { script: "" }), /start: the View never reads it as it opens/],
  ["one only named in a comment and a string", view([START], { script: '/* skPrefs.now.start */ use("skPrefs.now.start");' }), /start: the View never reads it as it opens/],
  ["a list sorted, its `sort` never read", view([{ ...START, id: "sort" }], { script: "var p = skPrefs.now; [2, 1].sort(); use([p].sort());" }), /sort: the View never reads it as it opens/],
  ["live, and no one listens", view([START], { block: blockText([START], { live: true }) }), /never calls skPrefs\.follow/],
];
for (const [what, html, why] of BAD)
  test(`refused: ${what}`, () => {
    const said = customizeProblems(html);
    assert.equal(said.length, 1, JSON.stringify(said));
    assert.match(said[0], why);
  });

test("the most a View may have still holds: 12 controls, 24 options, a label of 40", () => {
  assert.deepEqual(customizeProblems(view(many(12))), []);
  assert.deepEqual(customizeProblems(changed({ label: "x".repeat(40), options: Array.from({ length: 24 }, (_, i) => [i ? `o${i}` : "all", "One"]) })), []);
});

const TAB = "var tab; var paint = function () { use(tab); };";
test("a setting counts as read by its own name, through one given skPrefs.now, or in a function called with it", () => {
  for (const script of [
    "var p = skPrefs.now; use(p.start);",
    `${TAB} tab = skPrefs.now.start; paint(); skPrefs.follow(function (p) { tab = p.start; paint(); });`,
    `${TAB} function apply(p) { tab = p.start; } apply(skPrefs.now); skPrefs.follow(function (p) { apply(p); paint(); });`,
    `${TAB} var apply = function (p) { tab = p.start; paint(); }; apply(skPrefs.now); skPrefs.follow(apply);`,
    `${TAB} const apply = (p) => { tab = p.start; paint(); }; skPrefs.follow(apply); apply(skPrefs.now);`,
    `${TAB} const apply = p => { tab = p.start; }; apply(skPrefs.now);`,
  ])
    assert.deepEqual(customizeProblems(view([START], { script })), [], script);
});

test("a setting read on a change alone is refused: the View opens on its default, whatever the member chose", async () => {
  for (const script of [
    "skPrefs.follow(function (p) { use(p.start); });",
    "skPrefs.follow((p) => use(p.start));",
    "skPrefs.follow(p => use(p.start));",
    "skPrefs.follow(function () { use(skPrefs.now.start); });",
    "var apply = function (p) { use(p.start); }; skPrefs.follow(apply);",
    "var apply = function (p) { use(p.start); }; skPrefs.follow(function () { apply(skPrefs.now); });",
  ]) {
    const html = view([START], { script });
    assert.deepEqual(customizeProblems(html), ["start: the View never reads it as it opens (skPrefs.now.start)"], script);
    const { doc } = await runBundle(withValues(html, { start: "proof" }), quietPill());
    assert.equal(doc.getElementById("v").textContent, "", script);
  }
});

test("from 2.0.0 an id once shipped stays: as a control, or in the was of the one it became", () => {
  const at2 = (controls, shipped) => customizeProblems(view(controls), { version: "2.0.0", shipped });
  const renamed = { ...START, id: "opens_on", was: ["start"] };
  assert.deepEqual(at2([START], ["start"]), []);
  assert.deepEqual(at2([renamed], ["start", "opens_on"]), [], "renamed, with its was");
  assert.deepEqual(at2([{ ...renamed, was: undefined }], ["start", "opens_on"]), ["start: shipped before, now neither a control nor in a control's was"]);
  assert.deepEqual(at2([START], ["start", "sort"]), ["sort: shipped before, now neither a control nor in a control's was"]);
  assert.deepEqual(at2([START], []), ["start: not in customize.ids.json"], "or its loss later would go unseen");
  assert.deepEqual(at2([START], undefined), ["customize.ids.json is missing"]);
  assert.deepEqual(at2([START], { start: 1 }), ["customize.ids.json is a list of ids, each once"]);
  assert.deepEqual(customizeProblems(view([], { block: "" }), { version: "2.1.0", shipped: ["start"] }), ["start: shipped before, now neither a control nor in a control's was"], "the whole block gone");
  assert.deepEqual(customizeProblems(view([START]), { version: "1.9.0" }), [], "before 2.0.0 there is no list to keep");
});

test("each choice is opened at each option, by the value the shared reader answers", async () => {
  const opens = (script) => openAtEach(view([START, EACH[4]], { script }));
  assert.deepEqual(await opens("use(skPrefs.now.start);"), { opened: 2, problems: [] });
  assert.deepEqual(await opens('if (skPrefs.now.start === "proof") throw new Error("no such tab");'), { opened: 1, problems: ['start at "proof": no such tab'] });
  const { text } = await runBundle(withValues(view([START]), { start: "a < b" }), quietPill());
  assert.match(text(), /a < b$/, "a value may hold what the block may not");
});
