// Code Mode (wiki architecture/harness-code-mode): a harness's tool calls batched in one local script (Pi's and
// OpenCode's `codemode` / `execute`, Claude Code's `REPL` + `Poll`, Codex's `exec`). The node keeps the script's own call
// as one action and says what ran inside it beside it: the inner tools (`inner_tools`), a compact trace of each inner
// call (`inner_calls`, and the fuller `code_mode_calls` on its detail) and the entities the inner calls made
// (`created_entities`). Read here as plain data, tested with no page; drawn by Thread.tsx.

import { bareToolId, readCategory, readVisibility } from "./actionLanguage";
import type { ActionCategory, ActionVisibility } from "./actionLanguage";
import { readRowHint } from "./rowHint";
import type { RowHint } from "./rowHint";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";

/**
 * The tool ids that are always a script's own call (`is_code_mode_tool` in pill-proto, mirrored). Codex's `exec` is
 * not among them: it is Pill's canonical shell tool id too, so it is a script's only where the call says so
 * (`isCodeModeCall`).
 */
export const CODE_MODE_TOOLS: ReadonlySet<string> = new Set(["codemode", "execute", "REPL", "repl", "Poll", "code_mode"]);

/** Whether a call is always a Code Mode script's own, by its tool id, the Pill server's prefixes taken off. */
export function isCodeModeTool(toolId: string | null | undefined): boolean {
  const bare = bareToolId(toolId);
  return !!bare && CODE_MODE_TOOLS.has(bare);
}

/**
 * Whether a call is a Code Mode script's (`is_code_mode_call` in pill-proto, mirrored): one of CODE_MODE_TOOLS, or an
 * `exec` that carries a script (`code`, `script` or `source` in what it was given) or inner calls the node traced. A
 * shell `exec` (its `command`) never is.
 */
export function isCodeModeCall(toolId: string | null | undefined, facts?: { input?: unknown; innerTools?: readonly unknown[]; innerCalls?: readonly unknown[] } | null): boolean {
  if (isCodeModeTool(toolId)) return true;
  if (bareToolId(toolId) !== "exec" || !facts) return false;
  if (facts.innerTools?.length || facts.innerCalls?.length) return true;
  const call = rec(facts.input);
  const inner = call && (call.kind === "mcp" || call.kind === "unknown") ? rec(call.input) : null;
  return !!codeModeSource(inner ?? call);
}

/** One call a script made, as the action's entry says it: enough to draw its line in the trace. */
export interface CodeModeStep {
  id: string;
  toolId: string;
  label: string;
  category?: ActionCategory;
  /** True: it returned; false: it failed; unset: it still runs. */
  ok?: boolean;
  durationMs?: number;
  /** The one file it read or wrote, when it named one. */
  path?: string;
  /** Whether it is the harness's own plumbing (`internal`), as for any action. */
  visibility?: ActionVisibility;
  /** The integration it used (`github`, a custom plugin's id): its icon. */
  integration?: string;
  /** What its folded line says beside its words, as a direct call's does. */
  rowHint?: RowHint;
  /** The entities this call made (`itm_…`), when the node read them from it. */
  createdEntities?: string[];
  /** When it started (ms), when the node said so. */
  startedAt?: number;
  /** The pictures it returned (a screenshot): each a file its machine keeps. */
  images?: string[];
}

/** An integration's id as an entry or a trace step says it: one plain word of at most 128 characters, else none. */
export function readIntegration(v: unknown): string | undefined {
  if (typeof v !== "string") return undefined;
  const id = v.trim();
  return id && id.length <= 128 && /^[A-Za-z0-9][\w.-]*$/.test(id) ? id : undefined;
}

/** One call a script made, as the action's detail keeps it: its line, and what it was given and returned. */
export interface CodeModeCall extends CodeModeStep {
  input?: unknown;
  output?: string;
  error?: string;
}

/**
 * What the node says of a call its script never said the end of (CM-1 `CODE_MODE_UNSETTLED`, `entries.rs` `settle_open`):
 * the script ended (a timeout, a throw) while the call was on its way. Never the reason itself: the script's is.
 */
export const CODE_MODE_UNSETTLED = "its script ended before this step said how it went";

/** Whether a call's error says only that its script ended first (or says nothing). */
export const unsettledError = (error: string | undefined): boolean => {
  const e = (error ?? "").trim().replace(/[.\s]+$/, "").toLowerCase();
  return !e || e === CODE_MODE_UNSETTLED;
};

/** The most steps a trace draws: the node keeps the first 32 on the entry, and counts the rest (`inner_past`). */
export const STEPS_MOST = 32;
/** The most pictures one script's entry names (`CODE_MODE_IMAGES_KEPT` in pill-proto). */
export const IMAGES_MOST = 12;

const str = (v: unknown): string => (typeof v === "string" ? v.trim() : "");
const rec = (v: unknown): Record<string, unknown> | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : undefined);

/**
 * An inner tool's canonical id: the Pill server's prefixes taken off as everywhere (`mcp__pill__item_file`), and a
 * script's own namespaces too (`tools.pill.item_file`, `pill__item_file`, `tools.item_file`).
 */
export function innerToolId(raw: unknown): string {
  const t = str(raw)
    .replace(/^tools\.pill\./, "")
    .replace(/^pill__/, "")
    .replace(/^tools\./, "");
  return bareToolId(t);
}

/** The inner tools as the entry says them: each once, in order, canonical; none, an empty list. */
export function readInnerTools(v: unknown): string[] {
  if (!Array.isArray(v)) return [];
  const out: string[] = [];
  for (const x of v) {
    const id = innerToolId(x);
    if (id && !out.includes(id)) out.push(id);
  }
  return out;
}

/** One step, from the wire's camelCase (`toolId`, `durationMs`) or the node's snake_case (`tool_id`, `duration_ms`). */
function readStep(v: unknown, i: number): CodeModeStep | null {
  const o = rec(v);
  if (!o) return null;
  const toolId = innerToolId(o.toolId ?? o.tool_id ?? o.tool ?? o.name);
  const label = str(o.label) || toolId;
  if (!label) return null;
  const step: CodeModeStep = { id: str(o.id) || `s${i}`, toolId, label };
  const category = readCategory(o.category);
  if (category) step.category = category;
  if (typeof o.ok === "boolean") step.ok = o.ok;
  const took = num(o.durationMs ?? o.duration_ms);
  if (took !== undefined) step.durationMs = took;
  const path = str(o.path);
  if (path) step.path = path;
  const visibility = readVisibility(o.visibility);
  if (visibility) step.visibility = visibility;
  const integration = readIntegration(o.integration);
  if (integration) step.integration = integration;
  const rowHint = readRowHint(o.rowHint ?? o.row_hint);
  if (rowHint) step.rowHint = rowHint;
  const made = readCreatedEntities(o.createdEntities ?? o.created_entities);
  if (made.length) step.createdEntities = made;
  const startedAt = num(o.startedAt ?? o.started_at);
  if (startedAt !== undefined) step.startedAt = startedAt;
  const images = readImages(o.images);
  if (images.length) step.images = images;
  return step;
}

/** A picture's file as a node names its own copy: an absolute path to a raster picture, never another host's. */
const PICTURE_PATH = /^(?:\/(?![\\/])|[a-z]:[\\/]).*\.(?:png|jpe?g|gif|webp)$/i;

/** Whether a path climbs out of a folder it names (`..`, between either slash): the engine never names its copy so. */
const climbs = (path: string): boolean => path.split(/[\\/]/).includes("..");

/** The pictures an entry or a step says it returned (`images`): each once, in order, at most IMAGES_MOST. */
export function readImages(v: unknown): string[] {
  if (!Array.isArray(v)) return [];
  const out: string[] = [];
  for (const x of v) {
    if (out.length >= IMAGES_MOST) break;
    if (typeof x === "string" && x.length <= 1024 && PICTURE_PATH.test(x) && !climbs(x) && !out.includes(x)) out.push(x);
  }
  return out;
}

/**
 * A picture's file as a source `LocalImage` reads: escaped, so a space or a `%` in its folder is read as written. A
 * Windows machine's `C:\…` is said with forward slashes, which it reads alike: a drive is told by the `/` after it.
 */
export const pictureSrc = (path: string): string =>
  encodeURIComponent(/^[a-z]:[\\/]/i.test(path) ? path.replace(/\\/g, "/") : path).replace(/%2F/gi, "/").replace(/^([a-z])%3A/i, "$1:");

/** What each picture of a line is called: the line's words when it is the only one, else its place among them. */
export const pictureName = (words: string, at: number, of: number): string => (of > 1 ? t("thread.code.pictureOf", { n: String(at + 1), of: String(of) }) : words);

/**
 * What a line's pictures are called together: the line's words, which a place among them ("Picture 1 of 2") leaves out.
 * One alone has those words itself, so it is no group.
 */
export const picturesName = (words: string, of: number): string | undefined => (of > 1 ? words : undefined);

/** How many steps the script took past those its entry says (`inner_past`): a whole number, else 0. */
export const readInnerPast = (v: unknown): number => (typeof v === "number" && Number.isSafeInteger(v) && v > 0 ? v : 0);

/** The trace as the entry says it (`inner_calls`): each readable step, at most STEPS_MOST. */
export function readInnerCalls(v: unknown): CodeModeStep[] {
  if (!Array.isArray(v)) return [];
  const out: CodeModeStep[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < v.length && out.length < STEPS_MOST; i++) {
    const s = readStep(v[i], i);
    if (s) out.push(once(s, seen));
  }
  return out;
}

/**
 * A step under an id no step before it holds (`a`, then `a~2`, `a~3`): a keyed list and the DOM ids drawn from it never
 * see two alike. Both readers name the same steps alike, so the entry's and the detail's still match by id.
 */
function once<T extends CodeModeStep>(step: T, seen: Set<string>): T {
  let id = step.id;
  for (let n = 2; seen.has(id); n++) id = `${step.id}~${n}`;
  seen.add(id);
  step.id = id;
  return step;
}

/** The fuller trace as the detail keeps it (`code_mode_calls`): each step with what it was given and returned. */
export function readCodeModeCalls(v: unknown): CodeModeCall[] {
  if (!Array.isArray(v)) return [];
  const out: CodeModeCall[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < v.length && out.length < STEPS_MOST; i++) {
    const s = readStep(v[i], i);
    if (!s) continue;
    const o = v[i] as Record<string, unknown>;
    const call: CodeModeCall = s;
    if (o.input !== undefined && o.input !== null) call.input = o.input;
    const output = typeof o.output === "string" ? o.output : o.output !== undefined && o.output !== null ? JSON.stringify(o.output, null, 2) : "";
    if (output.trim()) call.output = output;
    const error = str(o.error);
    if (error) call.error = error;
    out.push(once(call, seen));
  }
  return out;
}

const ENTITY = /^(?:out|itm|thr|pag|ask|prj|wk|rtn|bpo)_[0-9A-HJKMNP-TV-Z]{26}$/;

/** The entities the script's calls made, as the entry says them: each a whole id, once. */
export function readCreatedEntities(v: unknown): string[] {
  if (!Array.isArray(v)) return [];
  const out: string[] = [];
  for (const x of v) {
    const id = str(x);
    if (ENTITY.test(id) && !out.includes(id)) out.push(id);
  }
  return out;
}

/** The keys a script is given by, in order: `code` (Pi, OpenCode, Codex), `script`, `source`. */
export const SCRIPT_KEYS = ["code", "script", "source"] as const;

/** A script's source from what its call was given, else "". */
export function codeModeSource(input: unknown): string {
  const o = rec(input);
  if (!o) return "";
  for (const k of SCRIPT_KEYS) if (typeof o[k] === "string" && (o[k] as string).trim()) return o[k] as string;
  return "";
}

/** The most lines of a script drawn before "Show all N lines". */
export const SCRIPT_LINES = 10;

/** A script cut to its first SCRIPT_LINES lines while folded. */
export function scriptClip(source: string, open: boolean, most = SCRIPT_LINES): { text: string; lines: number; cut: boolean } {
  const text = source.replace(/\s+$/, "");
  const lines = text.split("\n");
  if (open || lines.length <= most) return { text, lines: lines.length, cut: false };
  return { text: lines.slice(0, most).join("\n"), lines: lines.length, cut: true };
}

/** A harness's wrapper round a script's output: its head (`Script completed` / `Script failed`, the wall time, `Output:`). */
const WRAPPER_HEAD = /^\s*Script (?:completed|failed)[ \t]*(?:\r?\n|$)(?:[ \t]*Wall time[^\r\n]*(?:\r?\n|$))?(?:[ \t]*Output:[ \t]*(?:\r?\n|$))?/i;
/** A part marker between a script's outputs (`==> text 1/2 <==`). */
const PART_MARK = /^==> [a-z]+ \d+\/\d+ <==[ \t]*(?:\r?\n|$)/gim;

/** What a script returned without its harness's wrapper: its own output alone. */
export function stripScriptWrapper(text: string): string {
  if (!text) return text;
  const out = text.replace(WRAPPER_HEAD, "").replace(PART_MARK, "");
  return out.replace(/(?:\r?\n){3,}/g, "\n\n").replace(/^(?:\r?\n)+/, "");
}
