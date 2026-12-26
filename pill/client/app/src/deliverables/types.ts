// The Deliverable Layer's wire shapes as the client reads them: a mirror of the hub's JSON for `pill-proto`'s
// `deliverable.rs` (DL-1C), field for field and snake_case as serde writes it. Optional fields are the ones serde
// leaves out (`skip_serializing_if`); nothing here invents a field the hub does not send.
//
// Three rules the client keeps that the wire alone does not say:
//   - Integers the hub caps at 2^53 - 1 (`byte_size`, `Time` microseconds, frame indices) are safe JS numbers; any
//     larger value is refused here rather than silently rounded.
//   - `mtime_ns` is opaque: a decimal string (or a bigint) to show or pass back, never a JS number and never compared
//     to tell which version is newer. Freshness is `revision_id`, `sha256` or the strong ETag.
//   - Links the hub stores on a deliverable (`Provider.url`) are opened only when `isSafeProviderUrl` says so.

/** 2^53 - 1: the largest integer a JS number holds exactly (the hub's `JS_MAX_SAFE_INT`). */
export const JS_MAX_SAFE_INT = 9_007_199_254_740_991;

export type DeliverableId = string;
export type DeliverableRevisionId = string;
export type DeliverableNoteId = string;
export type ThreadId = string;
export type ProjectId = string;
/** Milliseconds since the epoch. */
export type Millis = number;
/** The hub's row revision (`Revision(u64)`, transparent). */
export type RowRevision = number;

/** Who did something (`rows.rs` `Actor`). */
export type Actor =
  | { kind: "member"; member: string }
  | { kind: "thread"; thread: ThreadId }
  | { kind: "routine"; routine: string }
  | { kind: "outside"; name: string }
  | { kind: "hub" };

/** One string per actor, for comparing and keying. */
export function actorKey(a: Actor | null | undefined): string {
  if (!a) return "";
  switch (a.kind) {
    case "member":
      return `member:${a.member}`;
    case "thread":
      return `thread:${a.thread}`;
    case "routine":
      return `routine:${a.routine}`;
    case "outside":
      return `outside:${a.name}`;
    case "hub":
      return "hub";
  }
}

export function sameActor(a: Actor | null | undefined, b: Actor | null | undefined): boolean {
  return !!a && !!b && actorKey(a) === actorKey(b);
}

// ------------------------------------------------------------------------------------------------------ deliverable

export type DeliverableScope = "owner" | "work";

export type DeliverableSource =
  | { kind: "node"; node: string; place?: string; path: string }
  | { kind: "artifact"; attachment: string }
  | { kind: "provider"; provider: string; external_id: string; url?: string };

export interface DeliverableRecord {
  id: DeliverableId;
  project?: ProjectId;
  scope: DeliverableScope;
  thread?: ThreadId;
  outcome?: string;
  name: string;
  media_type: string;
  source: DeliverableSource;
  head_revision?: DeliverableRevisionId;
  revision_count: number;
  external_version?: string;
  archived: boolean;
  /** What it is (NI-W7): left out, a Deliverable; `working_asset` is a render's sub-asset, kept off the Deliverables
   * menu until the agent promotes it (`deliverable.promote`). */
  role?: DeliverableRole;
  /** The Deliverable a working asset was made for. */
  parent_deliverable?: DeliverableId;
  /** The render that made it (the hub's, never shown). */
  render_job_id?: string;
  created_at: Millis;
  updated_at: Millis;
  created_by: Actor;
  rev: RowRevision;
  created_rev: RowRevision;
  /**
   * What the thread a list was read for wrote of this file (`deliverables.list { thread }`'s `thread_revisions`),
   * set on the record by `listDeliverables`; never sent to the hub, and absent from an older hub's list.
   */
  thread_revision?: ThreadDeliverableRevision;
}

/** A thread's newest revision of a file, as `deliverables.list { thread }` says it. */
export interface ThreadDeliverableRevisionLatest {
  id: DeliverableRevisionId;
  seq: number;
  state: RevisionState;
  created_at: Millis;
  summary: string;
  /** Its change set's headline, when it has one. */
  headline?: string;
  /** The revisions it was made from (a proposal's base, for its stale check). */
  parents?: DeliverableRevisionId[];
  resolved_at?: Millis;
  superseded_by?: DeliverableRevisionId;
}

/**
 * What one thread wrote of a file: its newest revision, when its first was made, how many, and whether another thread
 * wrote one after it (`other_thread_later`: that thread's card stays on its own revision). A person's edit never
 * counts as another thread's.
 */
export interface ThreadDeliverableRevision {
  latest: ThreadDeliverableRevisionLatest;
  earliest_at: Millis;
  count: number;
  other_thread_later: boolean;
}

/** A deliverable's role: a Deliverable (the default, left out on the wire) or a Working asset. */
export type DeliverableRole = "final_deliverable" | "working_asset";

export type RevisionState = "committed" | "proposed" | "rejected" | "superseded";

/** Where a revision's bytes are. List reads send an inline patch as `{ kind: "inline_patch" }` with no body. */
export type RevisionContentRef =
  | { kind: "attachment"; attachment: string }
  | { kind: "node_snapshot"; node: string; path: string; snapshot_id?: string }
  | { kind: "inline_patch"; patch_json?: string };

export interface ChangeSetSummary {
  headline: string;
  changed_count: number;
  conflict_count: number;
  /** Whole reads only; list reads send `selector_count` instead. */
  selectors?: DeliverableSelector[];
  selector_count?: number;
}

export interface DeliverableRevisionRecord {
  id: DeliverableRevisionId;
  deliverable: DeliverableId;
  /** 1, 2, 3… per deliverable. */
  seq: number;
  parents?: DeliverableRevisionId[];
  state: RevisionState;
  content_ref: RevisionContentRef;
  sha256: string;
  /** At most 2^53 - 1. */
  byte_size: number;
  actor: Actor;
  summary: string;
  change_set_summary?: ChangeSetSummary;
  created_at: Millis;
  resolved_at?: Millis;
  resolved_by?: Actor;
  superseded_by?: DeliverableRevisionId;
  /** Set by list reads, which leave the patch body out. */
  has_inline_patch?: boolean;
  rev: RowRevision;
  created_rev: RowRevision;
}

// --------------------------------------------------------------------------------------------------------- selector

/** A rectangle in a page's, slide's or frame's own coordinates, each in [0, 1]. */
export interface NormalizedRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * Where a note is anchored: the hub's `DeliverableSelector`, tagged by `kind`. Indices are as the hub keeps them:
 * `slide_index` and `page_index` count from 0, `start_line`/`end_line` from 1, `Time` is in microseconds.
 */
export type DeliverableSelector =
  | { kind: "cells"; sheet_id?: string; sheet_name: string; range: string; value_quote?: string }
  | { kind: "text"; block_id?: string; exact: string; prefix?: string; suffix?: string; utf16_start?: number; utf16_end?: number }
  | { kind: "slide"; slide_id?: string; slide_index: number; shape_id?: string; rect?: NormalizedRect }
  | { kind: "page"; page_index: number; rect?: NormalizedRect; text_quote?: string }
  | { kind: "time"; start_us: number; end_us?: number; track_id?: string; frame_index?: number }
  | { kind: "geometry"; x: number; y: number; w: number; h: number; label?: string }
  | { kind: "model"; mesh_path?: string; world_pos: [number, number, number]; normal?: [number, number, number]; camera?: [number, number, number, number, number, number] }
  | { kind: "dom"; css_selector: string; xpath?: string; text_quote?: string }
  | { kind: "code"; path?: string; start_line: number; end_line: number; snippet_hash?: string }
  | { kind: "record"; table: string; primary_key: string; column?: string }
  | { kind: "whole" };

export const SELECTOR_KINDS = ["cells", "text", "slide", "page", "time", "geometry", "model", "dom", "code", "record", "whole"] as const;
export type SelectorKind = (typeof SELECTOR_KINDS)[number];

/** The hub's caps on selector text (`deliverable.rs`), counted in code points as the hub counts. */
const QUOTE_MOST = 4000; // SELECTOR_QUOTE_MOST
const CONTEXT_MOST = 500; // SELECTOR_CONTEXT_MOST: a text anchor's prefix and suffix
export const NAME_MOST = 256; // SELECTOR_NAME_MOST
const DOM_MOST = 2000; // SELECTOR_DOM_MOST: CSS selectors and XPaths
const KEY_MOST = 1024; // SELECTOR_KEY_MOST: a record's primary key
const PATH_MOST = 4096; // DELIVERABLE_PATH_MOST: code and mesh paths
/** What a float may be off by at an edge (the hub's `EDGE`). */
const EDGE = 1e-9;

const codePoints = (s: string) => [...s].length;
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const isUint = (v: unknown, most = JS_MAX_SAFE_INT): v is number => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= most;
const U32_MAX = 4_294_967_295;
const isUnit = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v >= 0 && v <= 1;
const isFiniteNum = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

/**
 * The hub's `bounded`: text, no NUL, at most `most` code points, and not blank unless `mayBeEmpty`. `what` names the
 * field in the refusal.
 */
function bounded(v: unknown, key: string, most: number, mayBeEmpty: boolean): string | null {
  if (typeof v !== "string") return `\`${key}\` is text`;
  if (v.includes("\u0000")) return `\`${key}\` holds a NUL character`;
  if (!mayBeEmpty && v.trim() === "") return `\`${key}\` cannot be empty`;
  if (codePoints(v) > most) return `\`${key}\` is at most ${most} characters`;
  return null;
}

/** The hub's `bounded_opt`: absent, or text that is not blank. */
function optString(o: Record<string, unknown>, key: string, most: number): string | null {
  return o[key] === undefined ? null : bounded(o[key], key, most, false);
}

function reqString(o: Record<string, unknown>, key: string, most: number): string | null {
  return bounded(o[key], key, most, false);
}

function regionError(x: unknown, y: unknown, w: unknown, h: unknown): string | null {
  if (![x, y, w, h].every(isUnit)) return "a region's `x`, `y`, `w` and `h` are in [0, 1]";
  if ((x as number) + (w as number) > 1 + EDGE || (y as number) + (h as number) > 1 + EDGE) return "a region stays inside [0, 1]";
  return null;
}

function rectError(v: unknown): string | null {
  if (v === undefined) return null;
  if (!isObj(v)) return "`rect` is a region";
  return onlyKeys(v, ["x", "y", "w", "h"], false) ?? regionError(v.x, v.y, v.w, v.h);
}

function onlyKeys(o: Record<string, unknown>, keys: readonly string[], tagged = true): string | null {
  for (const k of Object.keys(o)) if (!(tagged && k === "kind") && !keys.includes(k)) return `unexpected field \`${k}\``;
  return null;
}

/** The hub's `is_a1_range` columns: one to three letters, at most `XFD` (16384); what follows, or null. */
function a1Column(part: string): string | null {
  const p = part.startsWith("$") ? part.slice(1) : part;
  const m = /^[A-Za-z]{1,3}/.exec(p);
  if (!m) return null;
  let n = 0;
  for (const c of m[0].toUpperCase()) n = n * 26 + (c.charCodeAt(0) - 64);
  return n <= 16_384 ? p.slice(m[0].length) : null;
}

/** Rows 1 to 1048576, at most seven digits. */
function a1Row(part: string): boolean {
  const p = part.startsWith("$") ? part.slice(1) : part;
  return /^[0-9]{1,7}$/.test(p) && Number(p) >= 1 && Number(p) <= 1_048_576;
}

/**
 * Whether `range` is a sheet range in A1 notation as the hub reads it: a cell (`C14`), a rectangle (`C14:F18`), whole
 * columns (`B:D`) or whole rows (`3:5`), each corner optionally fixed with `$`; columns to `XFD`, rows to 1048576.
 */
export function isA1Range(range: unknown): range is string {
  if (typeof range !== "string" || range.length > 64) return false;
  const r = range.trim();
  const cell = (p: string) => {
    const rest = a1Column(p);
    return rest !== null && a1Row(rest);
  };
  const wholeColumn = (p: string) => a1Column(p) === "";
  const colon = r.indexOf(":");
  if (colon < 0) return cell(r);
  const from = r.slice(0, colon);
  const to = r.slice(colon + 1);
  return (cell(from) && cell(to)) || (wholeColumn(from) && wholeColumn(to)) || (a1Row(from) && a1Row(to));
}

export type SelectorCheck = { ok: true; selector: DeliverableSelector } | { ok: false; error: string };

/**
 * Checks a selector the way the hub's `DeliverableSelector::check` (DL-1C) does, rule for rule, before it is sent:
 * unknown kinds and fields, NUL characters, blank optional text, the per-field caps (quotes 4000, text context 500,
 * names 256, DOM 2000, record keys 1024, paths 4096), A1 ranges to `XFD1048576`, inverted or half ranges, regions
 * outside [0, 1], the zero normal, integers past 2^53 - 1.
 */
export function validateSelector(value: unknown): SelectorCheck {
  const fail = (error: string): SelectorCheck => ({ ok: false, error });
  if (!isObj(value)) return fail("a selector is an object with a `kind`");
  const o = value;
  const kind = o.kind;
  if (typeof kind !== "string" || !(SELECTOR_KINDS as readonly string[]).includes(kind)) return fail(`unknown selector kind ${JSON.stringify(kind)}`);
  let err: string | null = null;
  switch (kind as SelectorKind) {
    case "cells":
      err =
        onlyKeys(o, ["sheet_id", "sheet_name", "range", "value_quote"]) ??
        optString(o, "sheet_id", NAME_MOST) ??
        reqString(o, "sheet_name", NAME_MOST) ??
        (isA1Range(o.range) ? null : "`range` is an A1 cell or range (columns to XFD, rows to 1048576)") ??
        optString(o, "value_quote", QUOTE_MOST);
      break;
    case "text": {
      err =
        onlyKeys(o, ["block_id", "exact", "prefix", "suffix", "utf16_start", "utf16_end"]) ??
        optString(o, "block_id", NAME_MOST) ??
        reqString(o, "exact", QUOTE_MOST) ??
        (o.prefix === undefined ? null : bounded(o.prefix, "prefix", CONTEXT_MOST, true)) ??
        (o.suffix === undefined ? null : bounded(o.suffix, "suffix", CONTEXT_MOST, true));
      if (err) break;
      const s = o.utf16_start;
      const e = o.utf16_end;
      if (s !== undefined && !isUint(s, U32_MAX)) err = "`utf16_start` is a non-negative integer";
      else if (e !== undefined && !isUint(e, U32_MAX)) err = "`utf16_end` is a non-negative integer";
      else if ((s === undefined) !== (e === undefined)) err = "a text range gives both `utf16_start` and `utf16_end`, or neither";
      else if (s !== undefined && e !== undefined) {
        if ((e as number) < (s as number)) err = "`utf16_end` is at or after `utf16_start`";
        // JS `.length` counts UTF-16 code units, the same units the hub's invariant uses.
        else if ((e as number) - (s as number) !== (o.exact as string).length) err = "`utf16_end - utf16_start` is the length of `exact` in UTF-16 units";
      }
      break;
    }
    case "slide":
      err =
        onlyKeys(o, ["slide_id", "slide_index", "shape_id", "rect"]) ??
        optString(o, "slide_id", NAME_MOST) ??
        (isUint(o.slide_index, U32_MAX) ? null : "`slide_index` is a 0-based non-negative integer") ??
        optString(o, "shape_id", NAME_MOST) ??
        rectError(o.rect);
      break;
    case "page":
      err =
        onlyKeys(o, ["page_index", "rect", "text_quote"]) ??
        (isUint(o.page_index, U32_MAX) ? null : "`page_index` is a 0-based non-negative integer") ??
        rectError(o.rect) ??
        optString(o, "text_quote", QUOTE_MOST);
      break;
    case "time": {
      err = onlyKeys(o, ["start_us", "end_us", "track_id", "frame_index"]);
      if (err) break;
      if (!isUint(o.start_us)) err = `\`start_us\` is a whole number of microseconds, at most ${JS_MAX_SAFE_INT}`;
      else if (o.end_us !== undefined && !isUint(o.end_us)) err = `\`end_us\` is a whole number of microseconds, at most ${JS_MAX_SAFE_INT}`;
      else if (o.end_us !== undefined && (o.end_us as number) < (o.start_us as number)) err = "`end_us` is at or after `start_us`";
      else if (o.frame_index !== undefined && !isUint(o.frame_index)) err = `\`frame_index\` is at most ${JS_MAX_SAFE_INT}`;
      else err = optString(o, "track_id", NAME_MOST);
      break;
    }
    case "geometry":
      err = onlyKeys(o, ["x", "y", "w", "h", "label"]) ?? regionError(o.x, o.y, o.w, o.h) ?? optString(o, "label", NAME_MOST);
      break;
    case "model": {
      err = onlyKeys(o, ["mesh_path", "world_pos", "normal", "camera"]) ?? optString(o, "mesh_path", PATH_MOST);
      if (err) break;
      const vec = (v: unknown, n: number) => Array.isArray(v) && v.length === n && v.every(isFiniteNum);
      if (!vec(o.world_pos, 3)) err = "`world_pos` is three finite numbers";
      else if (o.normal !== undefined && !vec(o.normal, 3)) err = "`normal` is three finite numbers";
      else if (o.normal !== undefined && (o.normal as number[]).every((n) => n === 0)) err = "`normal` is not the zero vector";
      else if (o.camera !== undefined && !vec(o.camera, 6)) err = "`camera` is six finite numbers";
      break;
    }
    case "dom":
      err = onlyKeys(o, ["css_selector", "xpath", "text_quote"]) ?? reqString(o, "css_selector", DOM_MOST) ?? optString(o, "xpath", DOM_MOST) ?? optString(o, "text_quote", QUOTE_MOST);
      break;
    case "code":
      err =
        onlyKeys(o, ["path", "start_line", "end_line", "snippet_hash"]) ??
        optString(o, "path", PATH_MOST) ??
        (isUint(o.start_line, U32_MAX) && (o.start_line as number) >= 1 ? null : "`start_line` counts from 1") ??
        (isUint(o.end_line, U32_MAX) ? null : "`end_line` is a line number") ??
        ((o.end_line as number) >= (o.start_line as number) ? null : "`end_line` is at or after `start_line`") ??
        optString(o, "snippet_hash", NAME_MOST);
      break;
    case "record":
      err = onlyKeys(o, ["table", "primary_key", "column"]) ?? reqString(o, "table", NAME_MOST) ?? reqString(o, "primary_key", KEY_MOST) ?? optString(o, "column", NAME_MOST);
      break;
    case "whole":
      err = onlyKeys(o, []);
      break;
  }
  return err ? fail(err) : { ok: true, selector: o as unknown as DeliverableSelector };
}

/** `0:01.250` / `1:02:03.000` from microseconds. */
export function formatMicros(us: number): string {
  const ms = Math.floor(us / 1000);
  const h = Math.floor(ms / 3_600_000);
  const m = Math.floor((ms % 3_600_000) / 60_000);
  const s = Math.floor((ms % 60_000) / 1000);
  const frac = String(ms % 1000).padStart(3, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}.${frac}` : `${m}:${ss}.${frac}`;
}

/** A share from 0 to 1 as people read it: `42%`. */
export const pctWord = (v: number) => `${Math.round(Math.min(1, Math.max(0, Number.isFinite(v) ? v : 0)) * 100)}%`;

/** Whether a region is all of its picture. */
export const isWholeRegion = (r: NormalizedRect): boolean => r.x <= 0 && r.y <= 0 && r.w >= 1 && r.h >= 1;

/**
 * A region of a picture as a scannable token (never a sentence): `Whole image`, `Pin (42%, 68%)` for a point, or
 * `Box (35%, 61% · 29%×6%)` for a box, from its left, top, width and height.
 */
export function regionToken(r: NormalizedRect): string {
  if (isWholeRegion(r)) return "Whole image";
  if (!(r.w > 0) && !(r.h > 0)) return `Pin (${pctWord(r.x)}, ${pctWord(r.y)})`;
  return `Box (${pctWord(r.x)}, ${pctWord(r.y)} · ${pctWord(r.w)}×${pctWord(r.h)})`;
}

const clip = (s: string, n = 48) => (codePoints(s) > n ? `${[...s].slice(0, n - 1).join("")}…` : s);

/**
 * `describeSelector` in two parts, for a row that lets the name give way and never the place on it (the Notes rail):
 * what the note is on, and, for a picture's region, its token (`Box (35%, 61% · 29%×6%)`, `Pin (42%, 68%)`, `Whole
 * image`), else none. A picture with no name is its token alone.
 */
export function describeSelectorParts(s: DeliverableSelector): { name: string; token: string } {
  if (s.kind !== "geometry") return { name: describeSelector(s), token: "" };
  return { name: clip(s.label?.trim() ?? "", 64), token: regionToken(s) };
}

/** A sheet name as a formula writes it: quoted when it is not a plain word. */
export function sheetRef(name: string): string {
  return /^[A-Za-z_][A-Za-z0-9_.]*$/.test(name) ? name : `'${name.replace(/'/g, "''")}'`;
}

/**
 * The words a person reads for an anchor: the selection chip, a note's place, a tray row. Indices show as people
 * count (slide 1 is `slide_index` 0).
 */
export function describeSelector(s: DeliverableSelector): string {
  switch (s.kind) {
    case "cells":
      return `${sheetRef(s.sheet_name)}!${s.range.toUpperCase()}`;
    case "text":
      return s.exact ? `“${clip(s.exact)}”` : "Text";
    case "slide":
      return s.shape_id ? `Slide ${s.slide_index + 1}, shape` : `Slide ${s.slide_index + 1}`;
    case "page":
      return s.rect ? `Page ${s.page_index + 1}, region` : `Page ${s.page_index + 1}`;
    case "time":
      return s.end_us !== undefined && s.end_us !== s.start_us ? `${formatMicros(s.start_us)} to ${formatMicros(s.end_us)}` : formatMicros(s.start_us);
    case "geometry": {
      // Where on the picture, always: a note on a picture inside a document names that picture, and never reads as
      // a bare region or the whole document.
      const { name, token } = describeSelectorParts(s);
      return name ? `${clip(name, 32)} · ${token}` : token;
    }
    case "model":
      return s.mesh_path ? clip(s.mesh_path) : "Point on model";
    case "dom":
      return s.text_quote ? `“${clip(s.text_quote)}”` : clip(s.css_selector);
    case "code": {
      const where = s.path ? `${clip(s.path, 32)} ` : "";
      return s.end_line > s.start_line ? `${where}lines ${s.start_line} to ${s.end_line}` : `${where}line ${s.start_line}`;
    }
    case "record":
      return s.column ? `${s.table} ${clip(s.primary_key, 24)}, ${s.column}` : `${s.table} ${clip(s.primary_key, 24)}`;
    case "whole":
      return "Whole file";
  }
}

/** A stable key per anchor (same place, same key), for markers and grouping. */
export function selectorKey(s: DeliverableSelector): string {
  switch (s.kind) {
    case "cells":
      return `cells:${s.sheet_name}!${s.range.toUpperCase().replace(/\$/g, "")}`;
    case "text":
      return `text:${s.block_id ?? ""}:${s.utf16_start ?? ""}:${s.exact}`;
    case "slide":
      return `slide:${s.slide_id ?? s.slide_index}:${s.shape_id ?? ""}`;
    case "page":
      return `page:${s.page_index}:${s.rect ? `${s.rect.x},${s.rect.y},${s.rect.w},${s.rect.h}` : ""}`;
    case "time":
      return `time:${s.track_id ?? ""}:${s.start_us}:${s.end_us ?? ""}`;
    case "geometry":
      return `geometry:${s.label ?? ""}:${s.x},${s.y},${s.w},${s.h}`;
    case "model":
      return `model:${s.mesh_path ?? ""}:${s.world_pos.join(",")}`;
    case "dom":
      return `dom:${s.css_selector}`;
    case "code":
      return `code:${s.path ?? ""}:${s.start_line}-${s.end_line}`;
    case "record":
      return `record:${s.table}:${s.primary_key}:${s.column ?? ""}`;
    case "whole":
      return "whole";
  }
}

// ------------------------------------------------------------------------------------------------------------ notes

export type NoteStatus = "open" | "resolved";
export type NoteBatchState = "draft" | "sent";
export type AnchorRemapState = "exact" | "mapped" | "ambiguous" | "orphaned";

/** A file a note or a reply carries, as the hub kept it (`stored`, in the order of `files`). */
export interface NoteStoredFile {
  id: string;
  name: string;
  mime: string;
  size: number;
}

/** What a note or a reply may point at (`refs` on `note_add` / `note_update`): its kind on the wire and its id. */
export type NoteRefKind = "thread" | "project" | "outcome" | "item" | "ask" | "page" | "routine" | "wiki" | "board_post" | "notice";

/** A reference as a note or a reply sends it. */
export interface NoteRefArg {
  kind: NoteRefKind;
  id: string;
}

/** A reference as the hub resolved it on a note or a reply. */
export interface NoteResolvedRef {
  kind: string;
  id: string;
  title: string;
  project?: string;
  project_name?: string;
  read_with?: string[];
  inline?: unknown;
}

/** What a note or a reply carries besides its words (each left out when empty). */
export interface NoteAttachedFields {
  /** Attachment ids (`att_…`), in order. */
  files?: string[];
  /** What the hub kept of each of `files` (hub-filled, never sent). */
  stored?: NoteStoredFile[];
  refs?: NoteResolvedRef[];
}

export interface DeliverableNoteReply extends NoteAttachedFields {
  author: Actor;
  body: string;
  at: Millis;
  /** Said aloud and written down by dictation: the rail marks it "Dictated" (left out when typed). */
  voice?: boolean;
}

export interface DeliverableNoteRecord extends NoteAttachedFields {
  id: DeliverableNoteId;
  deliverable: DeliverableId;
  /** The revision the note was anchored on. */
  revision: DeliverableRevisionId;
  selector: DeliverableSelector;
  body: string;
  author: Actor;
  /** Its body was dictated: its wake tells the thread "(dictated)", the rail marks it (left out when typed). */
  voice?: boolean;
  status: NoteStatus;
  batch_state: NoteBatchState;
  remap_state: AnchorRemapState;
  remapped_revision?: DeliverableRevisionId;
  remapped_selector?: DeliverableSelector;
  thread?: ThreadId;
  sent_at?: Millis;
  /** Left out by reads of more than 10 notes; `reply_count` then says how many there are. */
  replies?: DeliverableNoteReply[];
  reply_count?: number;
  created_at: Millis;
  updated_at: Millis;
  resolved_at?: Millis;
  resolved_by?: Actor;
  rev: RowRevision;
  created_rev: RowRevision;
}

/** The badge a note's anchor shows: where its place is now. */
export type NoteAnchorBadge = "exact" | "relocated" | "unresolved" | "resolved";

export const NOTE_BADGE_WORDS: Record<NoteAnchorBadge, string> = {
  exact: "Exact",
  relocated: "Relocated",
  // "Not in this rev" (Hive Round 5, `#11519`): the word "place" is kept from labels, as Place is a locked noun. The
  // key stays `unresolved`; the wire's states stay `ambiguous` and `orphaned`.
  unresolved: "Not in this rev",
  resolved: "Resolved",
};

/** Resolved wins; then the remap: `mapped` reads as relocated, `ambiguous` and `orphaned` as unresolved. */
export function noteAnchorBadge(note: Pick<DeliverableNoteRecord, "status" | "remap_state">): NoteAnchorBadge {
  if (note.status === "resolved") return "resolved";
  switch (note.remap_state) {
    case "exact":
      return "exact";
    case "mapped":
      return "relocated";
    default:
      return "unresolved";
  }
}

/** Where a note points on the revision being viewed: its remapped anchor when the hub moved it, else its own. */
export function noteSelectorFor(note: Pick<DeliverableNoteRecord, "selector" | "remapped_revision" | "remapped_selector">, viewing: DeliverableRevisionId | undefined): DeliverableSelector {
  if (viewing && note.remapped_revision === viewing && note.remapped_selector) return note.remapped_selector;
  return note.selector;
}

/**
 * Whether the hub says a note's place is not in the revision viewed: `ambiguous` or `orphaned`, on any revision but the
 * one it was written on (there its place is its own). The rail strikes its place through (`noteRow`); no canvas marks it.
 */
export function notePlaceLost(note: { revision?: DeliverableRevisionId; remap_state?: AnchorRemapState }, viewing: DeliverableRevisionId | undefined): boolean {
  return !!viewing && viewing !== note.revision && (note.remap_state === "ambiguous" || note.remap_state === "orphaned");
}

// ------------------------------------------------------------------------------------------------------ pins & asks

export interface DeliverableRefBlock {
  deliverable: DeliverableId;
  revision?: DeliverableRevisionId;
  compare_from?: DeliverableRevisionId;
  title?: string;
  summary?: string;
}

export type PinSubject = { kind: "notice"; notice: string } | { kind: "ask"; ask: string };

/**
 * One pinned deliverable as `deliverables.pins` reads it (`PinnedDeliverable`: the ref flattened in, plus what the
 * read works out). `moved_by` is who made the current head, so a reviewer's own in-ask edit is told apart from
 * someone else moving the file. `proposed_count` is filled in by callers that joined `deliverables.get`.
 */
export interface DeliverablePinRecord extends DeliverableRefBlock {
  name: string;
  media_type: string;
  head_revision?: DeliverableRevisionId;
  moved_by?: Actor;
  pinned_state?: RevisionState;
  is_stale: boolean;
  proposed_count?: number;
}

/** `deliverables.get`. */
export interface DeliverableDetail {
  deliverable: DeliverableRecord;
  head: DeliverableRevisionRecord | null;
  /** The newest proposals (at most 20); `proposed_count` is how many there are. */
  proposed: DeliverableRevisionRecord[];
  proposed_count: number;
  notes: { open: number; resolved: number; drafts: number };
  /**
   * The reader's own held edits still to be returned (`#19158` P2-7), worked out by the hub: their held saves, newest at
   * or under the head, back to the first revision that is not one. Null when none; absent from an older hub.
   */
  held_edits?: HeldEditsRecord | null;
}

/** A person's held edits still to be returned, as the hub says them (`HeldEdits`). */
export interface HeldEditsRecord {
  from: DeliverableRevisionId;
  from_seq: number;
  to: DeliverableRevisionId;
  to_seq: number;
  /** Each held save, oldest first. */
  revisions: DeliverableRevisionId[];
}

export type PinFreshness = {
  stale: boolean;
  /** A committed pin moved by the viewer's own edit: their change, said as such, not a reason to hold an approval. */
  movedByMe: boolean;
  /** A proposal whose base is no longer the head: the hub refuses to accept it, whoever moved the head. */
  blocksAccept: boolean;
  /** Plain words for the banner, or "" when fresh. */
  words: string;
};

/**
 * What a pin's staleness means for the person looking (Hive ruling `#10613`, P1-3):
 *   - a stale committed pin moved by the viewer's own edit is their change ("Includes your edits");
 *   - a stale proposed pin can no longer be accepted, whoever moved the head (the viewer's own commit included: the
 *     proposal does not contain it);
 *   - anything else stale is someone else's change.
 */
export function pinFreshness(
  pin: Pick<DeliverablePinRecord, "is_stale" | "moved_by" | "pinned_state">,
  me: Actor | null | undefined,
  opts: { delivered?: boolean } = {},
): PinFreshness {
  if (!pin.is_stale) return { stale: false, movedByMe: false, blocksAccept: false, words: "" };
  // A delivered pin (a notice's, DELIVERABLES_UNIFIED_SPEC 11.5; section 18, gap 5): a cue and a way to compare. Nothing
  // waits on a notice, so it never blocks anything.
  if (opts.delivered) return { stale: true, movedByMe: false, blocksAccept: false, words: "The file changed since this was delivered" };
  const mine = sameActor(pin.moved_by, me);
  if (pin.pinned_state === "proposed") {
    return { stale: true, movedByMe: false, blocksAccept: true, words: mine ? "You changed the file since this was proposed" : "The file changed since this was proposed" };
  }
  if (pin.pinned_state === "committed" && mine) return { stale: true, movedByMe: true, blocksAccept: false, words: "Includes your edits" };
  return { stale: true, movedByMe: false, blocksAccept: false, words: "The file changed since this was pinned" };
}

// ----------------------------------------------------------------------------------------------- commands (client)

/** The hub commands the surface sends, by name. */
export const DELIVERABLE_COMMANDS = {
  noteAdd: "deliverable.note_add",
  noteUpdate: "deliverable.note_update",
  noteDiscard: "deliverable.note_discard",
  noteSendBatch: "deliverable.note_send_batch",
  resolveProposal: "deliverable.resolve_proposal",
} as const;
export type DeliverableCommandName = (typeof DELIVERABLE_COMMANDS)[keyof typeof DELIVERABLE_COMMANDS];

export interface NoteAddArgs {
  deliverable: DeliverableId;
  revision?: DeliverableRevisionId;
  selector: DeliverableSelector;
  body: string;
  send?: boolean;
  thread?: ThreadId;
  /** The body was spoken into the field (the app's mic); sent only when true. */
  voice?: boolean;
  /** Files uploaded first (`attachment.upload`), by id; sent only when there are some (`body` may then be ""). */
  files?: string[];
  /** What the note points at; sent only when there is something. */
  refs?: NoteRefArg[];
}

export interface NoteUpdateArgs {
  note: DeliverableNoteId;
  body?: string;
  status?: NoteStatus;
  reply?: string;
  /** The `body` or `reply` given was spoken; sent only when true (a new `body` without it goes unmarked). */
  voice?: boolean;
  /**
   * A reply's files, or a draft's whole new list of them (replacing what it had; `[]` clears them). Left out: a reply
   * carries none, a draft keeps its own. Never `stored`: the hub fills that.
   */
  files?: string[];
  /** As `files`, for references. */
  refs?: NoteRefArg[];
}

export interface NoteDiscardArgs {
  note: DeliverableNoteId;
}

export interface NoteSendBatchArgs {
  deliverable: DeliverableId;
  notes?: DeliverableNoteId[];
  thread?: ThreadId;
  /**
   * The member's edits since this committed revision go with the batch ("Send updates to thread"): the thread is told
   * of them and the notes in one wake. With it, `notes` may be empty.
   */
  edits_from?: DeliverableRevisionId;
  /** The steer words typed with Send: told in the same one wake, whole (of any length). */
  text?: string;
  /**
   * The member's queued replies on sent notes, in the same batch (`NoteBatchReply`): with them, `notes` may be empty
   * (a reply-only send). A reply with `reopen` opens its resolved note again in the same event.
   */
  replies?: NoteBatchReplyArgs[];
}

/** One queued reply a batch carries (`NoteBatchReply` on the wire). */
export interface NoteBatchReplyArgs {
  note: DeliverableNoteId;
  body: string;
  /** Its words were dictated (the app's mic). */
  voice?: boolean;
  /** The note is resolved: the reply opens it again. */
  reopen?: boolean;
  /** Kept files the reply carries (`att_…`), as a reply's own: its words may then be blank. */
  files?: string[];
  /** Pill records the reply names, by kind and id. */
  refs?: NoteRefArg[];
}

export type ProposalDecision = "accept" | "reject" | "supersede";

export interface ResolveProposalArgs {
  revision: DeliverableRevisionId;
  decision: ProposalDecision;
  superseded_by?: DeliverableRevisionId;
}

/** `deliverable.note_send_batch`'s answer (`NoteBatch`). */
export interface NoteBatch {
  deliverable: DeliverableId;
  thread?: ThreadId;
  head_revision?: DeliverableRevisionId;
  notes: DeliverableNoteId[];
  by_kind: Record<string, number>;
  summary: string;
}

/**
 * Why a note's or a reply's words can't go, or null: never for their length (a note is as long as its author makes it).
 * `attached`: it carries a file or a reference, so it may go with no words at all (the hub keeps its body "").
 */
export function noteBodyError(body: string, attached = false): string | null {
  if (body.trim() === "") return attached ? null : "Write something first";
  return null;
}

// --------------------------------------------------------------------------------------------- links and versions

/**
 * Whether a stored provider link may be opened: an absolute `http:` or `https:` address with a host, and nothing a
 * browser would run (`javascript:`, `data:`, `file:`, `blob:`, `vbscript:`…), no credentials, no whitespace or
 * control characters. The same rule as the hub's web-address check.
 */
export function isSafeProviderUrl(url: unknown): url is string {
  if (typeof url !== "string" || url.length === 0 || url.length > 2048) return false;
  // Whitespace or control characters anywhere: browsers strip some of them, which is how `java\tscript:` slips by.
  if (/[\u0000-\u0020\u007f-\u00a0\u1680\u2000-\u200f\u2028\u2029\u202f\u205f\u3000\ufeff]/.test(url)) return false;
  if (!/^https?:\/\//i.test(url)) return false;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
  if (!parsed.hostname || parsed.username || parsed.password) return false;
  return true;
}

/**
 * A `blob:` address as `URL.createObjectURL` makes one: its origin (`https://app.example`, an app shell's own
 * `capacitor://localhost` or `tauri://localhost`, or WebKit's opaque `null`) and a UUID. No credentials, no port on a
 * shell's `localhost`, no other host for a shell scheme.
 */
const BLOB_URL = /^blob:(https?:\/\/[^\s/@]+|(?:capacitor|tauri):\/\/localhost|null)\/[0-9a-f-]{36}$/i;

/** The app shells' schemes: WHATWG gives their URLs an opaque origin (`"null"`); the shell serves only `localhost`. */
const SHELL_SCHEMES: ReadonlySet<string> = new Set(["capacitor:", "tauri:"]);

/**
 * The origins a `blob:` address this page made may name: its own web origin; on an app shell's `localhost`
 * (`capacitor://localhost` on iOS and iPadOS, `tauri://localhost` on macOS and Linux) that and `null`, which WebKit
 * names a custom scheme's blobs with; `null` on an opaque page. Never another page's.
 */
function ownBlobOrigins(loc: { origin?: string; protocol?: string; host?: string; href?: string }): Set<string> {
  const out = new Set<string>();
  let { protocol, host } = loc;
  if (protocol === undefined || host === undefined) {
    for (const at of [loc.href, loc.origin]) {
      if (!at || at === "null") continue;
      try {
        const u = new URL(at);
        protocol = u.protocol;
        host = u.host;
        break;
      } catch {
        // Not an address: nothing learnt from it.
      }
    }
  }
  if (loc.origin === "null") out.add("null");
  else if (loc.origin && (protocol === "http:" || protocol === "https:")) out.add(loc.origin);
  if (protocol && SHELL_SCHEMES.has(protocol) && host === "localhost") {
    out.add(`${protocol}//localhost`);
    out.add("null");
  }
  return out;
}

/**
 * Whether a file address the host handed the surface may be put in a link or fetched: a same-origin path
 * (`/files/stream/<ticket>`), an `http(s)` address, or a `blob:` address this page made. Never a scheme that runs.
 */
export function isSafeFileUrl(url: unknown): url is string {
  if (typeof url !== "string" || url.length === 0 || url.length > 4096) return false;
  if (/[\u0000-\u001f\u007f]/.test(url)) return false;
  if (url.startsWith("/") && !url.startsWith("//")) return true;
  // Bytes held on this device (`localBytes.ts`): a `blob:` address the page itself made, never one of another origin.
  const blob = BLOB_URL.exec(url);
  if (blob) return typeof location === "undefined" || ownBlobOrigins(location).has(blob[1]!);
  return isSafeProviderUrl(url);
}

/** `mtime_ns` as the hub sends it: opaque. A decimal string or a bigint, never a JS number. */
export type MtimeNs = string | bigint;

/**
 * `mtime_ns` as text to show or send back, or null when it is not one. A JS number is refused: past 2^53 it has
 * already lost digits, so it could name a different time than the file's.
 */
export function mtimeNsText(value: unknown): string | null {
  if (typeof value === "bigint") return value >= 0n ? value.toString() : null;
  if (typeof value === "string" && /^(?:0|[1-9][0-9]{0,24})$/.test(value)) return value;
  return null;
}

/** What says which bytes a file holds. `mtime_ns` is carried, never used to compare. */
export interface FileVersion {
  revision_id?: DeliverableRevisionId;
  sha256?: string;
  /** `"sha256:<hex>"`, as `/files/stream` sends it in `ETag`. */
  strong_etag?: string;
  size?: number;
  mtime_ns?: MtimeNs;
}

const SHA256 = /^[0-9a-f]{64}$/;

/** The sha256 a strong ETag names, or null (weak or other ETags name nothing comparable). */
export function etagSha256(etag: string | undefined): string | null {
  if (!etag) return null;
  const m = /^"sha256:([0-9a-fA-F]{64})"$/.exec(etag.trim());
  return m ? m[1]!.toLowerCase() : null;
}

/**
 * Whether two versions hold the same bytes: by revision id, else by sha256 (from the field or a strong ETag). Null
 * when neither says (then the caller asks the hub). Times are never compared: a clock can step back.
 */
export function sameVersion(a: FileVersion, b: FileVersion): boolean | null {
  if (a.revision_id && b.revision_id) return a.revision_id === b.revision_id;
  const ha = a.sha256 && SHA256.test(a.sha256.toLowerCase()) ? a.sha256.toLowerCase() : etagSha256(a.strong_etag);
  const hb = b.sha256 && SHA256.test(b.sha256.toLowerCase()) ? b.sha256.toLowerCase() : etagSha256(b.strong_etag);
  if (ha && hb) return ha === hb;
  return null;
}

/** A byte count a person reads: `12 KB`, `3.4 MB`. Refuses unsafe integers rather than showing a rounded size. */
export function formatBytes(n: number): string {
  if (!isUint(n)) return "";
  if (n < 1000) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1000;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return `${v >= 10 ? Math.round(v) : Math.round(v * 10) / 10} ${units[i]}`;
}
