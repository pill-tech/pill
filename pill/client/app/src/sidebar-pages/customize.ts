// A View's settings: the block in its page that says which it has (`<script type="application/json"
// id="pill-customize">`), read as the hub reads it (`pill/crates/hub/src/sidebar_page_customize.rs`): the same rules in
// the same order and the same words. The lint's rule `customize` refuses a block that is not well formed; what was
// chosen for a setting is the record's to keep and the hub's to hold to the block. The `customize` cases of
// test/fixtures/sidebar-pages-lint.json hold the two readings alike.
//
// And what the app does with them: which of the values kept on the View's row hold for a version (`chosen`, as the hub's
// `Block::chosen`), and the block's text with those in it (`textWith`), put in the page as its frame is made
// (`sandbox.ts` `withValues`) and sent to it as one changes.

import { attrsOf, startTags } from "./tags";

/** The `id` of the block's element. */
export const BLOCK_ID = "pill-customize";
/** The block's opening tag, to the letter: no other spelling of it is taken. */
export const BLOCK_OPEN = '<script type="application/json" id="pill-customize">';
/** What closes it, to the letter. Nothing between holds a `<`. */
export const BLOCK_CLOSE = "</script>";
/** The most a block holds between its tags, in bytes. */
export const BLOCK_MOST = 16 * 1024;
/** The most settings a View has. */
export const CONTROLS_MOST = 12;
/** The longest label of a setting, and the longest unit, in characters. */
export const LABEL_MOST = 40;
/** The most options a setting writes out. */
export const OPTIONS_MOST = 24;
/** The longest value or label of an option, in characters. */
export const OPTION_MOST = 80;
/** The most a `set` read from data (`from`) holds. */
export const FROM_MOST = 100;
/** The deepest a block nests, as the hub's JSON reader has it. */
const DEPTH_MOST = 127;

/** Every key a setting may have. */
const CONTROL_KEYS: readonly string[] = ["at", "default", "from", "id", "label", "max", "min", "options", "order", "type", "unit", "was"];
/** The panel's groups, in its order. */
const PLACES: readonly unknown[] = ["show", "layout", "badge"];
/** What only some types have. */
const ONLY_ON: readonly (readonly [string, readonly string[]])[] = [["options", ["choice", "set"]], ["from", ["choice", "set"]], ["order", ["set"]], ["min", ["number"]], ["max", ["number"]], ["unit", ["number"]]];

/** A setting's id, and a contract slot's name: the same words. */
const ID = /^[a-z][a-z0-9_]{0,31}$/;
/** A dataset's name. */
const DATASET = /^[a-z0-9_-]{1,40}$/;
/** Control characters and line separators: none is in text of one line. */
// eslint-disable-next-line no-control-regex
const NOT_ONE_LINE = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/;
/** Half a character: the hub's JSON reader takes none. */
const HALF = /[\ud800-\udfff]/u;

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
const has = (of: Obj, key: string) => Object.prototype.hasOwnProperty.call(of, key);
const isId = (v: unknown): v is string => typeof v === "string" && ID.test(v);
/** Its length in characters, as the hub counts them. */
const chars = (s: string) => Array.from(s).length;

/** Text of 1 to `most` characters on one line, not all spaces. */
const line = (v: unknown, most: number): v is string => typeof v === "string" && !/^[ \t\n\f\r]*$/.test(v) && chars(v) <= most && !NOT_ONE_LINE.test(v);

/** Whether the hub's reader takes what `JSON.parse` read: no number past a double, no half character, not too deep. */
function sound(v: unknown, depth = 0): boolean {
  if (typeof v === "number") return Number.isFinite(v);
  if (typeof v === "string") return !HALF.test(v);
  if (typeof v !== "object" || v === null) return true;
  if (depth >= DEPTH_MOST) return false;
  return Array.isArray(v) ? v.every((x) => sound(x, depth + 1)) : Object.entries(v).every(([k, x]) => !HALF.test(k) && sound(x, depth + 1));
}

/** The first key of `of` that is none of `known`, in order of its letters. */
const stranger = (of: Obj, known: readonly string[]): string | undefined => Object.keys(of).filter((k) => !known.includes(k)).sort()[0];

/** What a value of a `choice` or a `set` may be: one of those written out (their values), or any short text of the View's data. */
type Options = readonly string[] | "data";
const oneOf = (options: Options, v: unknown): v is string => typeof v === "string" && (options === "data" ? chars(v) <= OPTION_MOST : options.includes(v));

/** The options of a `choice` or a `set`: `options` written out, or `from` data, one of the two. */
function optionsOf(of: Obj): { options: Options } | { why: string } {
  if (has(of, "options") === has(of, "from")) return { why: "`options` or `from`, one of them" };
  if (has(of, "from")) {
    const from = of.from;
    const source = isObj(from) && Object.keys(from).length === 2 && (has(from, "slot") ? isId(from.slot) : typeof from.dataset === "string" && DATASET.test(from.dataset));
    return source && line(from.field, OPTION_MOST) ? { options: "data" } : { why: "`from` is {slot, field} or {dataset, field}" };
  }
  const pairs = of.options;
  if (!Array.isArray(pairs) || pairs.length < 1 || pairs.length > OPTIONS_MOST) return { why: `1 to ${OPTIONS_MOST} \`options\`` };
  const values: string[] = [];
  for (const pair of pairs as unknown[]) {
    if (!Array.isArray(pair) || pair.length !== 2 || !line(pair[0], OPTION_MOST) || !line(pair[1], OPTION_MOST)) return { why: "an option is [value, label], both text" };
    if (values.includes(pair[0])) return { why: "an option's value twice" };
    values.push(pair[0]);
  }
  return { options: values };
}

/** The `n`th setting's first problem, or null. `taken`: every id and earlier id of the settings before it. */
function controlProblem(said: unknown, n: number, taken: Set<string>): string | null {
  if (!isObj(said)) return `control ${n}: not an object`;
  if (!has(said, "id") || !isId(said.id)) return `control ${n}: \`id\` is not [a-z][a-z0-9_]{0,31}`;
  const id = said.id;
  const why = (w: string) => `${id}: ${w}`;
  if (taken.has(id)) return why("an `id` twice");
  taken.add(id);
  const key = stranger(said, CONTROL_KEYS);
  if (key !== undefined) return why(`no key \`${key}\``);
  if (has(said, "was")) {
    if (!Array.isArray(said.was)) return why("`was` lists earlier ids");
    for (const name of said.was as unknown[]) {
      if (!isId(name)) return why("`was` lists earlier ids");
      if (taken.has(name)) return why(`\`was\` names \`${name}\`, an id taken`);
      taken.add(name);
    }
  }
  if (!PLACES.includes(said.at)) return why("`at` is show, layout or badge");
  if (!line(said.label, LABEL_MOST)) return why(`\`label\` is 1 to ${LABEL_MOST} characters`);
  const type = said.type;
  let takes: (v: unknown) => boolean;
  if (type === "choice" || type === "set") {
    const read = optionsOf(said);
    if ("why" in read) return why(read.why);
    const { options } = read;
    takes =
      type === "choice"
        ? (v) => oneOf(options, v)
        : (v) => Array.isArray(v) && v.length <= FROM_MOST && v.every((x) => x !== "" && oneOf(options, x)) && new Set(v).size === v.length;
  } else if (type === "toggle") takes = (v) => typeof v === "boolean";
  else if (type === "number") {
    for (const bound of ["min", "max"]) if (has(said, bound) && typeof said[bound] !== "number") return why(`\`${bound}\` is a number`);
    const min = (said.min as number | undefined) ?? -Infinity;
    const max = (said.max as number | undefined) ?? Infinity;
    if (min > max) return why("`min` is over `max`");
    if (has(said, "unit") && !line(said.unit, LABEL_MOST)) return why(`\`unit\` is 1 to ${LABEL_MOST} characters`);
    takes = (v) => typeof v === "number" && v >= min && v <= max;
  } else if (type === "text") takes = (v) => typeof v === "string";
  else return why("`type` is choice, set, toggle, number or text");
  for (const [k, on] of ONLY_ON) if (has(said, k) && !on.includes(type)) return why(`no \`${k}\` on a ${type}`);
  if (has(said, "order") && typeof said.order !== "boolean") return why("`order` is true or false");
  if (!has(said, "default")) return why("no `default`");
  return takes(said.default) ? null : why("`default` is no value of it");
}

/** A block's problems: one of the block's own, else the first of each setting that has any, in their order. */
export function blockProblems(text: string): string[] {
  const bytes = new TextEncoder().encode(text).length;
  if (bytes > BLOCK_MOST) return [`${bytes} bytes, over ${BLOCK_MOST}`];
  let block: unknown;
  try {
    block = JSON.parse(text);
  } catch {
    return ["not JSON"];
  }
  if (!sound(block)) return ["not JSON"];
  if (!isObj(block)) return ["not an object"];
  const key = stranger(block, ["controls", "live", "v"]);
  if (key !== undefined) return [`no key \`${key}\` in a block`];
  if (!has(block, "v") || block.v !== 1) return ["`v` is 1"];
  if (has(block, "live") && typeof block.live !== "boolean") return ["`live` is true or false"];
  if (!has(block, "controls") || !Array.isArray(block.controls)) return ["`controls` is a list"];
  const controls = block.controls as unknown[];
  if (controls.length > CONTROLS_MOST) return [`${controls.length} controls, over ${CONTROLS_MOST}`];
  const taken = new Set<string>();
  return controls.map((said, i) => controlProblem(said, i + 1, taken)).filter((why) => why !== null);
}

/** The block whose opening tag is at `at` in a page: what is between its tags, or why it is no block. */
export function blockAt(html: string, at: number): { text: string } | { why: string } {
  if (!html.startsWith(BLOCK_OPEN, at)) return { why: "not the block's own tag" };
  // The first `<` after it closes it: anything else is in the block.
  const from = at + BLOCK_OPEN.length;
  const end = html.indexOf("<", from);
  if (end < 0) return { why: "the block is not closed" };
  return html.startsWith(BLOCK_CLOSE, end) ? { text: html.slice(from, end) } : { why: "`<` inside the block" };
}

/** One setting, as its block has it. */
export interface Control {
  id: string;
  at: "show" | "layout" | "badge";
  type: "choice" | "set" | "toggle" | "number" | "text";
  label: string;
  default: unknown;
  options?: ReadonlyArray<readonly [string, string]>;
  from?: { slot: string; field: string } | { dataset: string; field: string };
  order?: boolean;
  min?: number;
  max?: number;
  unit?: string;
  was?: readonly string[];
}

/** A page's settings: where the block's text stands in it, whether the page hears a change of them, and each. */
export interface Block {
  from: number;
  to: number;
  live: boolean;
  controls: readonly Control[];
}

/**
 * Where the settings block's tag stands, by its tag, never its words: a comment, a script or a value that holds the same
 * words is no block. Null for a page the hub takes no change for (`customize_text`): with two elements of the block's `id`,
 * or a script before it; and for one whose browser reads what the hub found as no tag.
 */
function blockTag(html: string): number | null {
  let at: number | null = null;
  let scriptSeen = false;
  for (const t of startTags(html, true)) {
    if (attrsOf(html, t.nameEnd, t.end).find((a) => a.name === "id")?.value === BLOCK_ID) {
      if (at !== null || scriptSeen) return null;
      at = t.at;
    }
    scriptSeen ||= t.name === "script";
  }
  if (at === null) return null;
  for (const t of startTags(html)) if (t.at >= at) return t.at === at ? at : null;
  return null;
}

/** The settings a page has; null for one with none, or whose block is not well formed. */
export function blockOf(html: string): Block | null {
  // Most pages have none: told with no pass over them.
  if (!html.includes(BLOCK_OPEN)) return null;
  const at = blockTag(html);
  if (at === null) return null;
  const read = blockAt(html, at);
  if ("why" in read || blockProblems(read.text).length) return null;
  const said = JSON.parse(read.text) as { live?: boolean; controls: Control[] };
  const from = at + BLOCK_OPEN.length;
  return { from, to: from + read.text.length, live: said.live === true, controls: said.controls };
}

/** Whether `value` is one the setting takes, as the hub holds a change to it. */
export function takes(c: Control, value: unknown): boolean {
  const options: Options = c.options ? c.options.map(([v]) => v) : "data";
  if (c.type === "choice") return oneOf(options, value);
  if (c.type === "set") return Array.isArray(value) && value.length <= FROM_MOST && value.every((x) => x !== "" && oneOf(options, x)) && new Set(value).size === value.length;
  if (c.type === "toggle") return typeof value === "boolean";
  if (c.type === "number") return typeof value === "number" && Number.isFinite(value) && value >= (c.min ?? -Infinity) && value <= (c.max ?? Infinity);
  return typeof value === "string";
}

/** What a View's row keeps for its settings: values by id, and (a hub that says it) the revision each id was last changed at. */
export interface Kept {
  values: Readonly<Record<string, unknown>>;
  revs?: Readonly<Record<string, number>>;
}

/**
 * What of `kept` holds for these settings, by their ids now. One kept under several of a setting's ids, chosen on versions
 * that called it otherwise, is as it was chosen last (`revs`); of two as old, its own id's, then its earlier ones as listed.
 * Put back last, it is at its default, whatever older is kept. One not here is at its default: nothing was chosen, or what
 * was is no value of it any more. A `set` that lost some of its options keeps the others. The hub's `Block::chosen` reads
 * it alike.
 */
export function chosen(controls: readonly Control[], { values, revs = {} }: Kept): Record<string, unknown> {
  const out: Array<[string, unknown]> = [];
  for (const c of controls) {
    let last: { rev: number; there: boolean; value: unknown } | undefined;
    for (const name of [c.id, ...(c.was ?? [])]) {
      const there = has(values, name);
      if (!there && !has(revs, name)) continue;
      const rev = has(revs, name) ? revs[name]! : 0;
      if (!last || rev > last.rev || (rev === last.rev && !last.there)) last = { rev, there, value: there ? values[name] : undefined };
    }
    if (!last?.there) continue;
    const { value } = last;
    if (takes(c, value)) out.push([c.id, value]);
    else if (c.type === "set" && c.options && Array.isArray(value)) {
      const left = value.filter((x) => c.options!.some(([v]) => v === x));
      if (left.length && takes(c, left)) out.push([c.id, left]);
    }
  }
  // Each its own key, whatever its name: `constructor` is a fine id.
  return Object.fromEntries(out);
}

/**
 * The block's text with what is chosen in it. No `<` in any of it, the block's own words included: JSON's `\u003c` in a
 * label is a `<` once read, and would end the script it is written back into.
 */
export function textWith(block: Block, kept: Kept): string {
  return JSON.stringify({ v: 1, ...(block.live ? { live: true } : {}), controls: block.controls, values: chosen(block.controls, kept) }).replace(/</g, "\\u003c");
}
