// Metered media and 3D renders (NI-W7), as data: tested with no page. A render a thread started through an
// integration (Runway, ElevenLabs, Replicate, Blender) is the hub's, never the record's (`media_renders.list`); a card
// in the thread and a row in its background group say how it stands in structured tokens, never in sentences: its
// stage, `64% · Frame 16/24 · 1m 12s · ~40s left`, its cost (`$0.80–$1.20`, `120 credits`, `Local GPU`) and what it
// makes, a Deliverable or a Working asset. A render whose cost asks first waits in Pre-flight for Approve or Cancel;
// a working asset is kept off the Deliverables menu until the agent promotes it (`deliverable_promote`).

import type { StepsPast, TrayItem } from "./blocks";
import { plainWords, toolFailureWords } from "../shell/refusals";
import { bareToolId } from "./toolId";
import { t } from "../i18n/t";
import type { Key } from "../i18n/types";
import "../i18n/catalogs/en/shell";
import "../i18n/catalogs/en/thread";
import "../i18n/catalogs/en/threadBoot";

export type MediaProvider = "runway" | "elevenlabs" | "replicate" | "blender";
export type MediaRenderState = "awaiting_approval" | "queued" | "running" | "succeeded" | "failed" | "canceled" | "timed_out";
export type DeliverableRole = "final_deliverable" | "working_asset";
export type MediaRenderStage = "queued" | "allocating" | "rendering" | "encoding" | "uploading" | "complete";

export interface MediaRenderProgress {
  stage: MediaRenderStage | string;
  percent?: number | null;
  frame_current?: number | null;
  frame_total?: number | null;
  elapsed_ms?: number | null;
  eta_s?: number | null;
}

export interface CostFigure {
  label: string;
  value: string;
}

export interface MediaCostEstimate {
  provider: MediaProvider | string;
  operation: string;
  model?: string | null;
  batch_count: number;
  duration_s?: number | null;
  frame_count?: number | null;
  character_count?: number | null;
  credits_est?: number | null;
  usd_min?: number | null;
  usd_max?: number | null;
  currency?: string;
  billing_unit?: "credits" | "chars" | "gpu-sec" | "local-gpu" | string;
  duration_est_s?: number | null;
  local_compute?: boolean;
  requires_confirmation?: boolean;
  confirmation_reasons?: string[];
  quote_source?: "provider_live" | "catalog_model" | "local_estimate" | string;
  warnings?: string[];
  ask_figures?: CostFigure[];
}

export interface MediaRenderJob {
  id: string;
  project?: string | null;
  thread?: string | null;
  provider: MediaProvider | string;
  operation: string;
  model?: string | null;
  label: string;
  profile?: string | null;
  state: MediaRenderState;
  output_role: DeliverableRole;
  parent_deliverable?: string | null;
  deliverable_id?: string | null;
  deliverable_name?: string | null;
  media_type?: string | null;
  external_task_id?: string | null;
  cost_estimate?: MediaCostEstimate | null;
  actual_credits?: number | null;
  actual_usd?: number | null;
  progress?: MediaRenderProgress | null;
  error?: string | null;
  /** Who said yes to a pre-flight's cost: the member from its card, or the agent (`approved: true`). */
  approved_by?: "member" | "agent" | string | null;
  approved_at?: number | null;
  created_at: number;
  updated_at: number;
  finished_at?: number | null;
}

/** The hub's read of a thread's renders, newest first. */
export const LIST_READ = "media_renders.list";
/** The hub's own commands a card sends (never the record's). */
export const APPROVE_COMMAND = "media_render.approve";
export const CANCEL_COMMAND = "media_render.cancel";

/** How often a thread's renders are read again while one of them is still under way, at first. */
export const POLL_MS = 2_000;
/** The waits between reads while nothing moves (or a read fails): longer each time, reset by any change or press. */
export const POLL_STEPS: readonly number[] = [2_000, 4_000, 8_000, 15_000, 30_000];

/** The next wait: back to the first when something moved, else the next step up (30s at most). */
export function nextDelay(prev: number, moved: boolean): number {
  if (moved) return POLL_STEPS[0]!;
  const at = POLL_STEPS.findIndex((ms) => ms > prev);
  return at < 0 ? POLL_STEPS[POLL_STEPS.length - 1]! : POLL_STEPS[at]!;
}
/** How many of a thread's renders are read: the newest first. */
export const READ_MOST = 20;
/** A tray row's `block` for a render, so the group's press scrolls to its card. */
export const RENDER_BLOCK_PREFIX = "render:";

const ACTIVE: ReadonlySet<string> = new Set(["awaiting_approval", "queued", "running"]);

/** Whether a render is still under way, or waits on the member: it is polled, and it stands in the background group. */
export const isActive = (j: Pick<MediaRenderJob, "state">): boolean => ACTIVE.has(j.state);

/** Each provider in one word, with the icon its card and its row carry. */
export const PROVIDER: Readonly<Record<MediaProvider, { word: string; icon: string }>> = {
  runway: { word: "Runway", icon: "i-play" },
  elevenlabs: { word: "ElevenLabs", icon: "i-speak" },
  replicate: { word: "Replicate", icon: "i-image" },
  blender: { word: "Blender", icon: "i-mesh" },
};

export function providerOf(p: string | null | undefined): { word: string; icon: string } {
  const known = PROVIDER[(p ?? "") as MediaProvider];
  if (known) return known;
  const w = String(p ?? "").trim();
  return { word: w ? w[0]!.toUpperCase() + w.slice(1) : t("thread.media.render"), icon: "i-layers" };
}

/** What a render makes, in the locked words. */
export const ROLE_WORD = { final_deliverable: "thread.media.deliverable", working_asset: "thread.media.workingAsset" } as const satisfies Record<DeliverableRole, Key>;
export const roleWord = (r: DeliverableRole | string | null | undefined): string => t(r === "working_asset" ? ROLE_WORD.working_asset : ROLE_WORD.final_deliverable);

/** A running render's stage, in one word. */
export const STAGE_WORD = {
  queued: "thread.media.queued",
  allocating: "thread.media.allocating",
  rendering: "thread.media.rendering",
  encoding: "thread.media.encoding",
  uploading: "thread.media.uploading",
  complete: "thread.media.finishing",
} as const satisfies Record<MediaRenderStage, Key>;

export type ChipTone = "wait" | "live" | "done" | "bad" | "quiet";

/** The card's one state chip: Pre-flight while it waits on the member, the stage while it runs, then how it ended. */
export function stateChip(j: Pick<MediaRenderJob, "state" | "progress">): { word: string; tone: ChipTone } {
  switch (j.state) {
    case "awaiting_approval":
      return { word: t("thread.media.preflight"), tone: "wait" };
    case "queued":
      return { word: t("thread.media.queued"), tone: "live" };
    case "running":
      return { word: t(STAGE_WORD[String(j.progress?.stage ?? "") as MediaRenderStage] ?? "thread.media.running"), tone: "live" };
    case "succeeded":
      return { word: t("thread.media.done"), tone: "done" };
    case "failed":
      return { word: t("thread.media.failed"), tone: "bad" };
    case "canceled":
      return { word: t("thread.media.canceled"), tone: "quiet" };
    case "timed_out":
      return { word: t("thread.media.timedOut"), tone: "bad" };
  }
  return { word: t("thread.media.running"), tone: "live" };
}

const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** A span in its two largest units: `40s`, `1m 12s`, `1h 5m`; `0s` for nothing. */
export function fmtSpan(ms: number | null | undefined): string {
  const total = Math.max(0, Math.round((num(ms) ?? 0) / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return m > 0 ? t("threadBoot.media.spanHm", { h: String(h), m: String(m) }) : t("threadBoot.media.spanH", { h: String(h) });
  if (m > 0) return s > 0 ? t("thread.media.spanMs", { m: String(m), s: String(s) }) : t("threadBoot.media.spanM", { m: String(m) });
  return t("thread.media.spanS", { s: String(s) });
}

/** How far a render is, 0 to 100: its own percent, else its frames; none when neither is said. */
export function percentOf(p: MediaRenderProgress | null | undefined): number | null {
  if (!p) return null;
  const pc = num(p.percent);
  if (pc !== null) return Math.max(0, Math.min(100, Math.round(pc)));
  const cur = num(p.frame_current);
  const all = num(p.frame_total);
  if (cur !== null && all !== null && all > 0) return Math.max(0, Math.min(100, Math.round((cur / all) * 100)));
  if (p.stage === "complete") return 100;
  return null;
}

/** The progress readout's tokens: `64%`, `Frame 16/24`, `1m 12s`, `~40s left`, each only when it is known. */
export function progressParts(p: MediaRenderProgress | null | undefined): string[] {
  if (!p) return [];
  const out: string[] = [];
  const pc = percentOf(p);
  if (pc !== null) out.push(`${pc}%`);
  const cur = num(p.frame_current);
  const all = num(p.frame_total);
  if (cur !== null && all !== null && all > 0) out.push(t("thread.media.frame", { n: String(Math.min(cur, all)), all: String(all) }));
  const el = num(p.elapsed_ms);
  if (el !== null && el > 0) out.push(fmtSpan(el));
  const eta = num(p.eta_s);
  if (eta !== null && eta > 0 && p.stage !== "complete") out.push(t("thread.media.left", { time: fmtSpan(eta * 1000) }));
  return out;
}

/** `64% · Frame 16/24 · 1m 12s · ~40s left`. */
export const progressLine = (p: MediaRenderProgress | null | undefined): string => progressParts(p).join(" · ");

/** Dollars as a card says them: `$0.80`, `$12`, `$1,240`. */
export function money(v: number): string {
  const abs = Math.abs(v);
  const digits = abs >= 100 ? 0 : 2;
  return `$${abs.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })}`;
}

/** `$0.80–$1.20`, or one amount when both ends are the same. */
export function usdRange(min: number | null | undefined, max: number | null | undefined): string {
  const lo = num(min);
  const hi = num(max);
  if (lo === null && hi === null) return "";
  if (lo === null || hi === null || money(lo) === money(hi)) return money((hi ?? lo)!);
  return `${money(Math.min(lo, hi))}–${money(Math.max(lo, hi))}`;
}

const credits = (n: number): string => (Math.round(n) === 1 ? t("thread.media.credits.one") : t("thread.media.credits.many", { n: Math.round(n).toLocaleString("en-US") }));

/** What an estimate costs, in one token: its dollars, else its credits, else `Local GPU` for a render on a local machine. */
export function estimateToken(e: MediaCostEstimate | null | undefined): string {
  if (!e) return "";
  const usd = usdRange(e.usd_min, e.usd_max);
  if (usd) return usd;
  const c = num(e.credits_est);
  if (c !== null) return credits(c);
  if (e.local_compute || e.billing_unit === "local-gpu") return t("thread.media.localGpu");
  return "";
}

/** A render's cost token: what it spent once that is known, else what it is estimated to cost. */
export function costToken(j: Pick<MediaRenderJob, "actual_usd" | "actual_credits" | "cost_estimate">): string {
  const usd = num(j.actual_usd);
  if (usd !== null) return money(usd);
  const c = num(j.actual_credits);
  if (c !== null) return credits(c);
  return estimateToken(j.cost_estimate);
}

/** What a render spent, for an ended card: its dollars, else its credits, else nothing (`$0.00` is said too). */
export function spentToken(j: Pick<MediaRenderJob, "actual_usd" | "actual_credits">): string {
  const usd = num(j.actual_usd);
  if (usd !== null) return money(usd);
  const c = num(j.actual_credits);
  return c !== null ? credits(c) : "";
}

/** The units a batch counts, by provider. */
const BATCH_UNIT = {
  runway: ["thread.media.clips.one", "thread.media.clips.many"],
  elevenlabs: ["thread.media.takes.one", "thread.media.takes.many"],
  replicate: ["thread.media.outputs.one", "thread.media.outputs.many"],
  blender: ["thread.media.rendersOf.one", "thread.media.rendersOf.many"],
} as const satisfies Record<MediaProvider, readonly [Key, Key]>;
const ITEMS = ["thread.media.items.one", "thread.media.items.many"] as const satisfies readonly [Key, Key];

/** The ledger's own rows, each by its English name: the hub's figures (`ask_figures`) are told apart from them by it. */
const LEDGER_SAYS = {
  Estimate: "thread.media.estimate",
  Batch: "thread.media.batch",
  Frames: "thread.media.frames",
  Characters: "thread.media.characters",
  Length: "thread.media.length",
  "Est. time": "thread.media.estTime",
  Output: "thread.media.output",
} as const satisfies Record<string, Key>;

export interface LedgerRow {
  k: string;
  v: string;
}

/**
 * A pre-flight's ledger, one key and one value a row: Estimate, Batch, Frames, Characters, Length, Est. time, Output,
 * then the figures the estimate itself gives (`ask_figures`). A row with nothing to say is left out.
 */
export function ledger(j: Pick<MediaRenderJob, "provider" | "cost_estimate" | "output_role">): LedgerRow[] {
  const e = j.cost_estimate ?? null;
  const rows: LedgerRow[] = [];
  const named = new Set<string>();
  const add = (name: keyof typeof LEDGER_SAYS, v: string) => {
    named.add(name);
    rows.push({ k: t(LEDGER_SAYS[name]), v });
  };
  const est = estimateToken(e);
  const c = num(e?.credits_est);
  const usd = usdRange(e?.usd_min, e?.usd_max);
  add("Estimate", est ? (usd && c !== null ? `${usd} · ${credits(c)}` : est) : t("thread.media.notQuoted"));
  const n = Math.max(1, Math.round(num(e?.batch_count) ?? 1));
  const [one, many] = BATCH_UNIT[String(j.provider) as MediaProvider] ?? ITEMS;
  add("Batch", n === 1 ? t(one) : t(many, { n: String(n) }));
  const frames = num(e?.frame_count);
  if (frames !== null && frames > 0) add("Frames", Math.round(frames).toLocaleString("en-US"));
  const chars = num(e?.character_count);
  if (chars !== null && chars > 0) add("Characters", Math.round(chars).toLocaleString("en-US"));
  const len = num(e?.duration_s);
  if (len !== null && len > 0) add("Length", fmtSpan(len * 1000));
  const time = num(e?.duration_est_s);
  if (time !== null && time > 0) add("Est. time", t("thread.media.about", { time: fmtSpan(time * 1000) }));
  add("Output", roleWord(j.output_role));
  for (const f of e?.ask_figures ?? []) {
    const k = cleanText(f?.label, 32);
    const v = cleanText(f?.value, 48);
    if (!k || !v || named.has(k)) continue;
    named.add(k);
    rows.push({ k, v });
  }
  return rows;
}

/** A raw id (`rnd_…`, `del_…`, `dlv_…`, any record id) is never said on a screen. */
const RAW_ID = /\b[a-z]{2,5}_[0-9A-HJKMNP-TV-Z]{26}\b/g;

/** A slash of an address: as it is, escaped (`\/`), or as its code (`\u002F`), as JSON may write it. */
const SLASH = String.raw`(?:\\*\/|\\+u002f)`;
/** What may stand between an address's first slash and its query: brackets, escapes and a whole `<name>` are its own. */
const IN_PATH = String.raw`(?:[^\s"'\`<>?#,;=\\]|\\+(?:\/|u[0-9a-f]{4})|<[\w.-]{1,64}>)*`;
/** A query or fragment of named values, to its end; a bracket, quote or full stop after it is the sentence's. */
const NAMED_VALUES = String.raw`[?#][^\s=]*=(?:\S*[^\s)\].,;:!?"'\`}>])?`;

/**
 * An address of any scheme (`https://…`, `wss://…`, `s3://…`), said as `a link` on a screen: a provider's output link is
 * long and may be signed. Its slashes may be escaped (`SLASH`). Its code marks go with it; a bracket, quote or full stop
 * after it is the sentence's.
 */
const LINKISH = new RegExp(String.raw`(\`?)[a-z][a-z0-9+.-]{0,31}:${SLASH}${SLASH}\S*[^\s)\].,;:!?"'\`}>]\1`, "gi");
/**
 * An address with no scheme that carries a query or a fragment of named values (`storage.googleapis.com/b/o?sig=…`,
 * `//cdn.example.com/out.png?token=…`), a link too: whatever the values are called, one may be its signature. A bare host
 * (`api.replicate.com`) is not, and a path on a machine, or a word inside one, is a file. Past its first slash a bracket
 * is the path's (`cdn.example.com/a(1).mp4?sig=…`); before it, the sentence's.
 */
const QUERYISH = new RegExp(
  String.raw`(\`?)(?<![\w.]|[/\\][^\s"'\`(),;=]*)(?:(?<!~)${SLASH}${SLASH})?(?=[^\s"'\`()<>?#,;=\\]*(?:\\*[./]|\\+u002f))[\w[][^\s"'\`()<>?#,;=\\/]*(?:${SLASH}${IN_PATH})?${NAMED_VALUES}\1`,
  "gi",
);
/** A path on a machine with named values after it: a file whole, brackets and all (`/srv/a(1)/b.png?sig=…`). */
const QUERIED_PATH = new RegExp(
  String.raw`(^|[\s("'\`=])(?:(?:~|\.{1,2})?${SLASH}|[a-z]:\\)(?:[^\s"'\`<>?#,;=]|<[\w.-]{1,64}>)*${NAMED_VALUES}`,
  "gi",
);
/** A path on a machine (`/Users/…`, `~/…`, `./…`, `C:\\…`), said as `a file` on a screen. */
const PATHISH = /(^|[\s("'`=])((?:~|\.{1,2})?\/[^\s,;)"'`]+|[A-Za-z]:\\[^\s,;)"'`]+)/g;
/** A provider's version hash (Replicate's 64 hex, a git sha): never said. */
const HASHISH = /:?\b[0-9a-f]{32,64}\b/gi;
/** A command, read or field name of Pill's (`media_render.approve`, `output_file_path`) in code marks or bare. */
const NAMEISH = /`[^`]*`|\b(?:media_renders?|deliverables?|integrations?)[._][a-z_.]+\b/g;

/** Text with its web addresses said as `a link`, its paths as `a file`, and its version hashes taken out. */
export function scrubPaths(text: string | null | undefined): string {
  return String(text ?? "")
    .replace(LINKISH, "a link")
    .replace(QUERYISH, "a link")
    .replace(QUERIED_PATH, "$1a file")
    .replace(PATHISH, "$1a file")
    .replace(HASHISH, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** Text with links, paths, hashes and Pill's own command and field names taken out (a hub token's tail). */
export function scrub(text: string | null | undefined): string {
  return scrubPaths(String(text ?? "").replace(NAMEISH, ""))
    .replace(/\(\s*\)/g, "")
    .replace(/\s+([:;,.)])/g, "$1")
    .replace(/(?:\s*·)+\s*$/, "")
    .replace(/\s{2,}/g, " ")
    .trim();
}

/** Text a hub or a provider gave, as a token: one line, no raw ids, cut at `most` characters. */
export function cleanText(text: string | null | undefined, most = 80): string {
  const t = String(text ?? "")
    .replace(RAW_ID, "")
    .replace(/\s*\(\s*\)/g, "")
    .replace(/\s+/g, " ")
    .replace(/\s+([:;,.])/g, "$1")
    .trim();
  return t.length > most ? `${t.slice(0, most - 1).trimEnd()}…` : t;
}

/** A pre-flight's warnings, each one short token. */
export const warningsOf = (j: Pick<MediaRenderJob, "cost_estimate">): string[] => (j.cost_estimate?.warnings ?? []).map((w) => cleanText(w, 64)).filter(Boolean);

/**
 * A machine's own timeout, whole (`ba timed out after 300s`; its program's path reads `a file`, an address `a link`), as the
 * hub reads it (`node_timed_out`). A provider's own words of a timeout (`invalid --timeout value`) are its error, never this.
 */
const TIMED_OUT = /^(?:a file|a link|\S+) timed out after \d+s$/i;
/** Words `plainWords` reads as the hub being out of reach: in a render's error they are the provider's. */
const SAYS_TIMEOUT = /timed? ?out/i;
/** What a render whose time ran out says. */
export const timedOutToken = (): string => t("thread.media.timedOutNotRetried");

/** The hub's own status tokens on a render that ended, said as they are (after their paths and names are scrubbed). */
const HUB_TOKEN = /^(Tracking stopped|Output not registered|Interrupted|Timed out|Not started|Not run|Not registered)\b/;
/**
 * What the hub puts between an error a render's thread gave and its own why (`clip 3 failed · Output not registered · …`):
 * the one token it says after another's words. Any other found there is a provider's (`Exit 1 · Interrupted …`).
 */
const NOT_REGISTERED_AFTER = " · Output not registered · ";
/** How much of what the thread said is kept before the hub's why, so the why is never cut off the line. */
const THREAD_SAID_MOST = 64;

/** What a render's thread said, before the hub's why: its plain words, else nothing (never `Provider error`, or the hub out of reach). */
function threadSaid(text: string): string {
  const said = plainWords(cleanText(scrubPaths(text), 400), "");
  return said === t("shell.refusal.hub") ? "" : cleanText(said, THREAD_SAID_MOST);
}

/**
 * A render's error, as one short token: the hub's own token as it is (`Tracking stopped · provider run may finish`,
 * `Output not registered · …`, `Interrupted · not retried`), a provider's reason when it is plain words, else
 * `Provider error`. A thread's own error before the hub's token is said before it when it is plain words. Never a raw id, a web address, a path, a version hash or one of Pill's command or field names.
 */
export function errorToken(j: Pick<MediaRenderJob, "error"> & Partial<Pick<MediaRenderJob, "state">>): string {
  const at = j.state === "timed_out" ? -1 : (j.error ?? "").indexOf(NOT_REGISTERED_AFTER);
  if (at > 0) {
    // Each read on its own, before either is cut.
    const why = cleanText(scrub(j.error!.slice(at + " · ".length)), 400);
    return cleanText([threadSaid(j.error!.slice(0, at)), why].filter(Boolean).join(" · "), 160);
  }
  // Pill's names are left in for plainWords to see: a sentence that carries them is said as the fallback.
  const raw = cleanText(scrubPaths(j.error), 400);
  // A render whose time ran out says so, whatever words its machine used.
  if (j.state === "timed_out" || TIMED_OUT.test(raw)) return timedOutToken();
  if (!raw) return "";
  if (HUB_TOKEN.test(raw)) return cleanText(scrub(raw), 160);
  const other = t("thread.media.providerError");
  // plainWords would read a provider's `timeout` as the hub being out of reach: its words are kept as a tool's own.
  const said = SAYS_TIMEOUT.test(raw) ? toolFailureWords(raw.replace(/^timed out\b/i, "Provider timed out"), other) : plainWords(raw, other);
  return cleanText(said, 160);
}

/** A refused press, as the member reads it: the hub's sentence when it is plain words, else `fallback`. */
export const refusalWords = (reason: unknown, fallback = t("thread.media.refused")): string => cleanText(plainWords(scrubPaths(typeof reason === "string" ? reason : reason instanceof Error ? reason.message : ""), fallback), 120);

/** Whether the agent said yes to a pre-flight's cost itself (`approved: true`), not the member. */
export const agentApproved = (j: Pick<MediaRenderJob, "approved_by">): boolean => j.approved_by === "agent";

/** Which card a render draws. */
export type CardKind = "preflight" | "live" | "asset" | "final" | "ended";

export function cardKind(j: Pick<MediaRenderJob, "state" | "output_role">): CardKind {
  switch (j.state) {
    case "awaiting_approval":
      return "preflight";
    case "queued":
    case "running":
      return "live";
    case "succeeded":
      return j.output_role === "working_asset" ? "asset" : "final";
    default:
      return "ended";
  }
}

/** The model and the operation, as the card's quiet second line: `gen4_turbo · Image to video`. */
export function modelLine(j: Pick<MediaRenderJob, "model" | "operation">): string {
  const op = cleanText(j.operation, 40).replace(/[_-]+/g, " ").trim();
  const opWord = op ? op[0]!.toUpperCase() + op.slice(1) : "";
  return [cleanText(scrub(j.model).replace(/:+$/, ""), 40), opWord].filter(Boolean).join(" · ");
}

/** What a card calls its render: its label, else what it makes, else its provider's render. */
export const nameOf = (j: Pick<MediaRenderJob, "label" | "deliverable_name" | "provider">): string => cleanText(j.label, 120) || cleanText(j.deliverable_name, 120) || t("thread.media.renderBy", { provider: providerOf(j.provider).word });

export interface Planned {
  command: string;
  args: Record<string, unknown>;
}

/** Approve on a pre-flight: the hub runs it. Only a render that waits on the member. */
export const planApprove = (j: Pick<MediaRenderJob, "id" | "state">): Planned | null => (j.state === "awaiting_approval" ? { command: APPROVE_COMMAND, args: { render: j.id } } : null);

/** Cancel on a render still under way, or one that waits on the member. */
export const planCancel = (j: Pick<MediaRenderJob, "id" | "state">): Planned | null => (isActive(j) ? { command: CANCEL_COMMAND, args: { render: j.id } } : null);

/** Whether a deliverable is a working asset (a row with no role is a Deliverable). */
export const isWorkingAsset = (d: { role?: string | null } | null | undefined): boolean => d?.role === "working_asset";

/**
 * A thread's renders in the background group: those under way and those waiting on the member, each one row that
 * scrolls to its card. A pre-flight says it waits on the member; a running one says its stage and how far it is.
 */
export function renderTrayItems(renders: readonly MediaRenderJob[]): TrayItem[] {
  const out: TrayItem[] = [];
  for (const j of renders) {
    if (!isActive(j)) continue;
    const prov = providerOf(j.provider);
    const pc = percentOf(j.progress);
    const how = j.state === "awaiting_approval" ? t("thread.media.preflight") : pc !== null ? `${pc}%` : stateChip(j).word;
    out.push({
      key: `rnd:${j.id}`,
      kind: "render",
      icon: prov.icon,
      name: nameOf(j),
      who: `${prov.word} · ${how}`,
      state: j.state === "awaiting_approval" ? "open" : j.state === "queued" ? "queued" : "running",
      at: j.created_at,
      block: `${RENDER_BLOCK_PREFIX}${j.id}`,
    });
  }
  return out;
}

/** A thread's renders in the order the flow draws them: the oldest first. */
export const threadOrder = (renders: readonly MediaRenderJob[]): MediaRenderJob[] => [...renders].sort((a, b) => a.created_at - b.created_at || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));

// What a card draws from, beside its time: a render read back reconciled (a promoted deliverable) may keep its time.
const same = (a: MediaRenderJob, b: MediaRenderJob) =>
  a === b || (a.id === b.id && a.updated_at === b.updated_at && a.state === b.state && a.output_role === b.output_role && a.deliverable_id === b.deliverable_id && a.error === b.error && a.approved_by === b.approved_by);

/** A list read again, kept as the one before while nothing in it changed: no card draws again for nothing. */
export function keepRenders(was: readonly MediaRenderJob[], next: readonly MediaRenderJob[]): readonly MediaRenderJob[] {
  return was.length === next.length && was.every((j, i) => same(j, next[i]!)) ? was : next;
}

/** When the next read goes: soon while a render is under way (`wait`, backed off while nothing moves), else only when something moves. */
export const nextReadIn = (renders: readonly MediaRenderJob[], wait: number = POLL_MS): number | null => (renders.some(isActive) ? wait : null);

/**
 * The newest renders and those still under way, as one list (each once, the later of the two reads): a pre-flight that
 * waits on the member never drops out of the newest page.
 */
export function mergeRenders(recent: readonly MediaRenderJob[], active: readonly MediaRenderJob[]): MediaRenderJob[] {
  const by = new Map<string, MediaRenderJob>();
  for (const j of [...recent, ...active]) {
    const was = by.get(j.id);
    if (!was || j.updated_at >= was.updated_at) by.set(j.id, j);
  }
  return threadOrder([...by.values()]);
}

/** Whether anything in a list moved since the one before: a render come or gone, or one updated. */
export function moved(was: readonly MediaRenderJob[], next: readonly MediaRenderJob[]): boolean {
  if (was.length !== next.length) return true;
  const at = new Map(was.map((j) => [j.id, j]));
  return next.some((j) => {
    const w = at.get(j.id);
    return !w || !same(w, j);
  });
}

/**
 * The calls of a turn that start, move or stop a render, or make its working asset a Deliverable (its card then reads
 * so), by tool id: a thread reads its renders again as one returns.
 */
const RENDER_TOOL = /(^|[\s:_.])(media_render_(start|update|cancel)|deliverable_promote)$/;
export function touchesRender(item: { kind: string; toolId?: string; text?: string }): boolean {
  return item.kind === "action" && !!item.toolId && RENDER_TOOL.test(item.toolId);
}

/**
 * How many of an action's render calls have settled: its own once it returned, and a Code Mode script's inner ones as
 * each returns (`settledWrites`, for renders), so a render's card turns while the script, or its turn, still runs. The
 * line of a script's steps past its trace counts them all where the script called a render tool (`past`).
 */
export function settledRenders(item: { kind: string; state?: string; toolId?: string; innerTools?: readonly string[]; innerCalls?: ReadonlyArray<{ toolId: string; ok?: boolean }>; past?: StepsPast }): number {
  if (item.kind !== "action") return 0;
  const isRender = (id: string) => RENDER_TOOL.test(bareToolId(id));
  if (item.past) return item.past.tools.some(isRender) ? item.past.settled : 0;
  const calls = item.innerCalls?.filter((c) => isRender(c.toolId)) ?? [];
  if (!touchesRender(item) && !calls.length && !item.innerTools?.some(isRender)) return 0;
  return calls.filter((c) => c.ok !== undefined).length + (item.state !== "running" ? 1 : 0);
}
